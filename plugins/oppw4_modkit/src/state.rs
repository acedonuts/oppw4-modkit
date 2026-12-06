use std::{
    collections::BTreeMap,
    fs,
    path::{Path, PathBuf},
    sync::{Mutex, OnceLock},
};

use oppw4_modkit::{build, container::LinkData, recipe::Recipe};

use crate::{constants::LINKDATA_A_NAME, costumes, effect_bounds, hex, linkdata, log};

pub(crate) const LEGACY_ENTRY_OWNER: &str = "legacy entry file";

static STATE: OnceLock<Mutex<ProviderState>> = OnceLock::new();

pub(crate) fn initialize(game_root: PathBuf, mods_root: PathBuf) -> Result<(), String> {
    let base_path = game_root.join("LINKDATA").join("CMN").join(LINKDATA_A_NAME);
    let mut state = ProviderState::new(base_path);
    state.load_legacy_entry_patches(&mods_root)?;
    STATE
        .set(Mutex::new(state))
        .map_err(|_| "moveset state already initialized".to_string())
}

pub(crate) fn with_mut<T>(action: impl FnOnce(&mut ProviderState) -> T) -> Option<T> {
    let state = STATE.get()?;
    let mut guard = state.lock().ok()?;
    Some(action(&mut guard))
}

pub(crate) struct ProviderState {
    base_path: PathBuf,
    edits: BTreeMap<usize, Vec<u8>>,
    edit_owners: BTreeMap<usize, String>,
    recipes: Vec<Recipe>,
    file: Option<VirtualFile>,
    costume_grants: Vec<(u16, usize)>,
}

impl ProviderState {
    fn new(base_path: PathBuf) -> Self {
        Self {
            base_path,
            edits: BTreeMap::new(),
            edit_owners: BTreeMap::new(),
            recipes: Vec::new(),
            file: None,
            costume_grants: Vec::new(),
        }
    }

    /// Returns a warning when the entry already held a whole payload from a different owner.
    pub(crate) fn set_entry_patch(
        &mut self,
        entry: usize,
        payload: Vec<u8>,
        owner: &str,
    ) -> Option<String> {
        self.edits.insert(entry, payload);
        self.file = None;
        let earlier = self.edit_owners.insert(entry, owner.to_string())?;
        (earlier != owner).then(|| {
            format!("moveset entry {entry} replaced whole by {owner} over {earlier}; {owner} is used")
        })
    }

    /// Queues a recipe for the next build; a recipe with the same mod id replaces the earlier one.
    pub(crate) fn queue_recipe(&mut self, recipe: Recipe) -> usize {
        self.recipes.retain(|queued| queued.info.id != recipe.info.id);
        self.recipes.push(recipe);
        self.file = None;
        self.recipes.len()
    }

    #[cfg(test)]
    pub(crate) fn set_base_path(&mut self, path: PathBuf) {
        self.base_path = path;
        self.file = None;
    }

    #[cfg(test)]
    pub(crate) fn costume_grants(&self) -> &[(u16, usize)] {
        &self.costume_grants
    }

    pub(crate) fn edit_count(&self) -> usize {
        self.edits.len()
    }

    pub(crate) fn open(&mut self) -> Result<Option<u64>, String> {
        if self.edits.is_empty() && self.recipes.is_empty() {
            return Ok(None);
        }
        self.ensure_file()?;
        Ok(self.file.as_mut().map(VirtualFile::open))
    }

    /// Builds the served file now; false when no edit is queued and the provider passes the file through.
    pub(crate) fn prepare(&mut self) -> Result<bool, String> {
        if self.edits.is_empty() && self.recipes.is_empty() {
            return Ok(false);
        }
        self.ensure_file()?;
        Ok(true)
    }

    pub(crate) fn read(
        &mut self,
        handle: u64,
        buffer: *mut u8,
        bytes_to_read: u32,
        requested_offset: i64,
        out_bytes_read: *mut u32,
    ) -> i32 {
        let Some(file) = self.file.as_mut() else {
            return 0;
        };
        file.read(
            handle,
            buffer,
            bytes_to_read,
            requested_offset,
            out_bytes_read,
        )
    }

    pub(crate) fn close(&mut self, handle: u64) -> i32 {
        self.file
            .as_mut()
            .and_then(|file| file.positions.remove(&handle))
            .map(|_| 1)
            .unwrap_or(0)
    }

    pub(crate) fn size(&mut self, out_size: *mut u64) -> i32 {
        let Some(file) = self.file.as_ref() else {
            return 0;
        };
        unsafe {
            *out_size = file.bytes.len() as u64;
        }
        1
    }

    pub(crate) fn seek(
        &mut self,
        handle: u64,
        distance: i64,
        move_method: u32,
        out_position: *mut u64,
    ) -> i32 {
        let Some(file) = self.file.as_mut() else {
            return 0;
        };
        file.seek(handle, distance, move_method, out_position)
    }

    fn ensure_file(&mut self) -> Result<(), String> {
        if self.file.is_some() {
            return Ok(());
        }
        let base = fs::read(&self.base_path).map_err(|error| {
            format!(
                "base read failed path={} error={error}",
                self.base_path.display()
            )
        })?;
        let patched = if self.recipes.is_empty() {
            linkdata::rebuild_raw_with_edits(&base, &self.edits)?
        } else {
            let base = LinkData::from_bytes(base)?;
            let edits = self.with_recipe_edits(&base);
            costumes::set_grants(self.costume_grants.clone());
            linkdata::rebuild_raw_with_edits(base.as_bytes(), &edits)?
        };
        effect_bounds::on_served(&patched);
        self.file = Some(VirtualFile::new(patched));
        Ok(())
    }

    fn with_recipe_edits(&mut self, base: &LinkData) -> BTreeMap<usize, Vec<u8>> {
        let mut usable = Vec::new();
        for recipe in &self.recipes {
            let replaced: Vec<String> = recipe
                .entries_written()
                .into_iter()
                .filter(|entry| self.edits.contains_key(entry))
                .map(|entry| entry.to_string())
                .collect();
            if replaced.is_empty() {
                usable.push(recipe.clone());
            } else {
                log::write_global(format!(
                    "moveset edits refused recipe={} reason=entries {} are replaced whole by another mod",
                    recipe.info.id,
                    replaced.join(",")
                ));
            }
        }
        let applied = build::apply(base, &usable);
        for line in build::log_lines(&applied) {
            log::write_global(format!("moveset edits {line}"));
        }
        for grant in &applied.costumes {
            log::write_global(format!(
                "moveset costumes applied {}: {}",
                grant.recipe, grant.line
            ));
        }
        self.costume_grants = applied
            .costumes
            .iter()
            .map(|grant| (grant.category, grant.slot))
            .collect();
        let mut edits = self.edits.clone();
        for (entry, payload) in applied.entries {
            log::write_global(format!(
                "moveset edits entry={entry} bytes={}",
                payload.len()
            ));
            edits.insert(entry, payload);
        }
        edits
    }

    fn load_legacy_entry_patches(&mut self, mods_root: &Path) -> Result<(), String> {
        let patch_root = mods_root.join("LINKDATA_A");
        let Ok(entries) = fs::read_dir(&patch_root) else {
            return Ok(());
        };
        for entry in entries.flatten() {
            let path = entry.path();
            if !path.is_file() {
                continue;
            }
            let Some(index) = patch_entry_index(&path) else {
                continue;
            };
            if let Some(warning) =
                self.set_entry_patch(index, hex::read_payload(&path)?, LEGACY_ENTRY_OWNER)
            {
                log::write_global(warning);
            }
        }
        Ok(())
    }
}

fn patch_entry_index(path: &Path) -> Option<usize> {
    let stem = path.file_stem()?.to_string_lossy();
    let raw = stem
        .strip_prefix("entry_")
        .or_else(|| stem.strip_prefix("entry-"))
        .unwrap_or(&stem);
    raw.parse::<usize>().ok()
}

pub(crate) struct VirtualFile {
    bytes: Vec<u8>,
    next_handle: u64,
    positions: BTreeMap<u64, usize>,
    read_log: bool,
}

impl VirtualFile {
    fn new(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            next_handle: 1,
            positions: BTreeMap::new(),
            read_log: std::env::var_os("OPPW4_MODKIT_READ_LOG").is_some(),
        }
    }

    /// The entries whose payload overlaps `start..end`, as (first, count).
    fn entries_in(&self, start: usize, end: usize) -> (Option<usize>, usize) {
        let u32_at = |offset: usize| {
            self.bytes
                .get(offset..offset + 4)
                .map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]]) as usize)
        };
        let count = u32_at(4).unwrap_or(0);
        let mut first = None;
        let mut hits = 0;
        for index in 0..count {
            let record = 0x10 + index * 0x10;
            let (Some(data), Some(span)) = (u32_at(record), u32_at(record + 8)) else {
                break;
            };
            let data = data << 8;
            if data < end && start < data + span {
                first.get_or_insert(index);
                hits += 1;
            }
        }
        (first, hits)
    }

    fn open(&mut self) -> u64 {
        let handle = self.next_handle;
        self.next_handle += 1;
        self.positions.insert(handle, 0);
        handle
    }

    fn read(
        &mut self,
        handle: u64,
        buffer: *mut u8,
        bytes_to_read: u32,
        requested_offset: i64,
        out_bytes_read: *mut u32,
    ) -> i32 {
        if buffer.is_null() {
            return -1;
        }
        let Some(position) = self.positions.get_mut(&handle) else {
            return 0;
        };
        if requested_offset >= 0 {
            *position = requested_offset as usize;
        }
        let start = (*position).min(self.bytes.len());
        let end = (start + bytes_to_read as usize).min(self.bytes.len());
        let read = end.saturating_sub(start);
        unsafe {
            std::ptr::copy_nonoverlapping(self.bytes[start..end].as_ptr(), buffer, read);
            if !out_bytes_read.is_null() {
                *out_bytes_read = read as u32;
            }
        }
        *position = end;
        if self.read_log {
            let (first, hits) = self.entries_in(start, end);
            let first = first.map_or_else(|| "none".to_string(), |index| index.to_string());
            log::write_global(format!(
                "read handle={handle} offset=0x{start:x} bytes={read} first_entry={first} entries={hits}"
            ));
        }
        1
    }

    fn seek(
        &mut self,
        handle: u64,
        distance: i64,
        move_method: u32,
        out_position: *mut u64,
    ) -> i32 {
        let Some(position) = self.positions.get_mut(&handle) else {
            return 0;
        };
        let base = match move_method {
            0 => 0i64,
            1 => *position as i64,
            2 => self.bytes.len() as i64,
            _ => return 0,
        };
        let new_position = base.saturating_add(distance);
        if new_position < 0 {
            return 0;
        }
        *position = new_position as usize;
        unsafe {
            if !out_position.is_null() {
                *out_position = *position as u64;
            }
        }
        1
    }
}

#[cfg(test)]
mod tests {
    use std::env;

    use super::*;

    fn served(state: &mut ProviderState) -> LinkData {
        let handle = state.open().unwrap().unwrap();
        let mut size = 0u64;
        assert_eq!(state.size(&mut size), 1);
        let mut bytes = vec![0u8; size as usize];
        let mut read = 0u32;
        assert_eq!(
            state.read(handle, bytes.as_mut_ptr(), size as u32, 0, &mut read),
            1
        );
        assert_eq!(read as u64, size);
        LinkData::from_bytes(bytes).unwrap()
    }

    fn vanilla_only(test: &str) -> Option<PathBuf> {
        let path = env::var_os("OPPW4_LINKDATA_A").map(PathBuf::from);
        if path.is_none() {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A");
        }
        path
    }

    fn rows_recipe(id: &str, body: &str) -> Recipe {
        Recipe::parse(&format!(
            "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n{body}"
        ))
        .unwrap()
    }

    fn words_at(bytes: &[u8], at: usize, count: usize) -> Vec<u32> {
        bytes[at..at + count * 4]
            .chunks(4)
            .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
            .collect()
    }

    fn replace(table: usize, key: u32, word: usize, was: u32, set: u32) -> String {
        format!(
            "[[row]]\ntable = {table}\nop = \"replace\"\nkey = {{ w0 = 0x{key:x} }}\nwas = {{ w{word} = 0x{was:x} }}\nset = {{ w{word} = 0x{set:x} }}\n"
        )
    }

    #[test]
    fn row_patches_merge_by_word_the_later_mod_wins_and_stale_rows_are_refused() {
        let Some(path) = vanilla_only("row_patches_merge") else {
            return;
        };
        let vanilla = LinkData::open(&path).unwrap();
        let hits = vanilla.entry(64).unwrap();
        let row = words_at(&hits, 16 + 96, 24);
        let (key, power, w2) = (row[0], row[1], row[2]);
        let mut state = ProviderState::new(path.clone());
        state.queue_recipe(rows_recipe("a_power", &replace(64, key, 1, power, power + 7)));
        state.queue_recipe(rows_recipe("b_other_word", &replace(64, key, 2, w2, w2 ^ 1)));
        state.queue_recipe(rows_recipe("c_same_word", &replace(64, key, 1, power, power + 9)));
        state.queue_recipe(rows_recipe("d_stale", &replace(64, key, 1, power + 1, 3)));
        let patched = served(&mut state);
        let got = words_at(&patched.entry(64).unwrap(), 16 + 96, 3);
        assert_eq!(got, vec![key, power + 9, w2 ^ 1]);
        let applied = build::apply(&vanilla, &state.recipes);
        let refused: Vec<&str> = applied.refused.iter().map(|(id, _)| id.as_str()).collect();
        assert_eq!(refused, vec!["d_stale"]);
        assert_eq!(applied.applied, vec!["a_power", "b_other_word", "c_same_word", "d_stale"]);
        let note = format!(
            "later wins: c_same_word overrides a_power in table 64 key {{w0=0x{key:x}}} w1: 0x{:x} -> 0x{:x}",
            power + 7,
            power + 9
        );
        assert!(applied.rows.contains(&note), "{:?}", applied.rows);
        assert_eq!(
            applied.refused[0].1,
            format!(
                "table 64 key {{w0=0x{key:x}}} w1: expected 0x{:x}, found 0x{power:x}; refused edits: table 64 replace key {{w0=0x{key:x}}}",
                power + 1
            )
        );
        assert_eq!(patched.len(), vanilla.len());
        for entry in [0, 17, 59, 60, 63, 67, 68, 234] {
            assert!(patched.entry(entry).unwrap() == vanilla.entry(entry).unwrap(), "untouched entry {entry}");
        }
    }

    #[test]
    fn row_adds_keep_sort_order_and_group_adds_follow_their_group() {
        let Some(path) = vanilla_only("row_adds") else {
            return;
        };
        let vanilla = LinkData::open(&path).unwrap();
        let attacks = vanilla.entry(59).unwrap();
        let mut row59 = words_at(&attacks, 16, 48);
        row59[0] = 0x0100_0001;
        let launches = vanilla.entry(60).unwrap();
        let first60 = words_at(&launches, 16, 12);
        let mut row60 = first60.clone();
        row60[1] = 0x77;
        let list = |row: &[u32]| row.iter().map(|w| format!("0x{w:x}")).collect::<Vec<_>>().join(", ");
        let body = format!(
            "[[row]]\ntable = 59\nop = \"add\"\nkey = {{ w0 = 0x{:x} }}\nrow = [{}]\n\n\
             [[row]]\ntable = 60\nop = \"add\"\nkey = {{ w0 = 0x{:x}, w1 = 0x77 }}\nrow = [{}]\n",
            row59[0],
            list(&row59),
            row60[0],
            list(&row60)
        );
        let mut state = ProviderState::new(path.clone());
        state.queue_recipe(rows_recipe("adds", &body));
        let patched = served(&mut state);
        let e59 = patched.entry(59).unwrap();
        let n59 = u32::from_le_bytes(e59[..4].try_into().unwrap()) as usize;
        assert_eq!(n59, u32::from_le_bytes(attacks[..4].try_into().unwrap()) as usize + 1);
        let keys: Vec<u32> = (0..n59).map(|i| words_at(&e59, 16 + i * 192, 1)[0]).collect();
        assert!(keys.windows(2).all(|pair| pair[0] < pair[1]));
        assert!(keys.contains(&0x0100_0001));
        let e60 = patched.entry(60).unwrap();
        let group: Vec<Vec<u32>> = (0..)
            .map(|i| words_at(&e60, 16 + i * 48, 12))
            .take_while(|row| row[0] == first60[0])
            .collect();
        assert_eq!(group.last().unwrap(), &row60);
        assert_eq!(e60.len(), launches.len() + 48);
    }

    #[test]
    fn whole_entry_replaced_by_a_different_mod_warns_and_the_later_payload_is_kept() {
        let mut state = ProviderState::new(PathBuf::new());
        assert_eq!(state.set_entry_patch(78, vec![1], LEGACY_ENTRY_OWNER), None);
        assert_eq!(
            state.set_entry_patch(78, vec![2], "other_mod"),
            Some("moveset entry 78 replaced whole by other_mod over legacy entry file; other_mod is used".to_string())
        );
        assert_eq!(state.edits.get(&78), Some(&vec![2]));
    }

    #[test]
    fn whole_entry_registered_twice_by_the_same_mod_does_not_warn() {
        let mut state = ProviderState::new(PathBuf::new());
        assert_eq!(state.set_entry_patch(78, vec![1], "other_mod"), None);
        assert_eq!(state.set_entry_patch(78, vec![2], "other_mod"), None);
        assert_eq!(state.set_entry_patch(79, vec![3], "zoro"), None);
        assert_eq!(state.edits.get(&78), Some(&vec![2]));
    }

    #[test]
    fn row_patch_to_an_entry_replaced_whole_is_refused() {
        let Some(path) = vanilla_only("row_replaced_whole") else {
            return;
        };
        let vanilla = LinkData::open(&path).unwrap();
        let row = words_at(&vanilla.entry(64).unwrap(), 16, 2);
        let mut state = ProviderState::new(path);
        state.set_entry_patch(64, vec![1, 2, 3, 4], "whole");
        state.queue_recipe(rows_recipe("power", &replace(64, row[0], 1, row[1], row[1] + 1)));
        let patched = served(&mut state);
        assert_eq!(patched.entry(64).unwrap(), vec![1, 2, 3, 4]);
    }

    fn skill41_recipe(test: &str) -> Option<String> {
        let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/oppw4-modkit/tests/fixtures/skill41_captains_wisdom.toml");
        match fs::read_to_string(&path) {
            Ok(text) => Some(text),
            Err(error) => {
                eprintln!(
                    "{test}: skipped, could not read {}: {error}",
                    path.display()
                );
                None
            }
        }
    }

    #[test]
    fn stage_level_setting_30_serves_row_29_for_mission_131_only() {
        let Some(path) = vanilla_only("stage_level_setting") else {
            return;
        };
        let vanilla = LinkData::open(&path).unwrap();
        let vanilla6 = vanilla.entry(6).unwrap();
        let mut recipe = rows_recipe(
            "levels",
            "[[setting]]\nname = \"level\"\ndefault = 20\nmin = 1\nmax = 30\n\n[[shared.stage_level]]\nmissions = [131]\nlevel = { setting = \"level\" }\n",
        );
        recipe.vanilla.insert("6".to_string(), build::entry_crc(&vanilla6));
        assert!(recipe.apply_settings("level = 30\n").is_empty());
        let mut state = ProviderState::new(path);
        state.queue_recipe(recipe);
        let new6 = served(&mut state).entry(6).unwrap();
        let at = 0x78 + 131 * 0xdc + 0x5c;
        let changed: Vec<usize> = (0..new6.len()).filter(|&i| new6[i] != vanilla6[i]).collect();
        let want: Vec<usize> = (0..4).map(|level| at + level * 2).collect();
        assert_eq!(changed, want, "only the four level bytes of mission 131 may change");
        for level in 0..4 {
            assert_eq!(&new6[at + level * 2..at + level * 2 + 2], &[29, 0]);
        }
    }

    #[test]
    fn stage_level_difficulties_serve_only_columns_1_and_3_of_mission_131() {
        let Some(path) = vanilla_only("stage_level_difficulties") else {
            return;
        };
        let vanilla = LinkData::open(&path).unwrap();
        let vanilla6 = vanilla.entry(6).unwrap();
        let mut recipe = rows_recipe(
            "levels",
            "[[setting]]\nname = \"level\"\ndefault = 20\nmin = 1\nmax = 30\n\n[[shared.stage_level]]\nmissions = [131]\ndifficulties = [1, 3]\nlevel = { setting = \"level\" }\n",
        );
        recipe.vanilla.insert("6".to_string(), build::entry_crc(&vanilla6));
        assert!(recipe.apply_settings("level = 30\n").is_empty());
        let mut state = ProviderState::new(path);
        state.queue_recipe(recipe);
        let new6 = served(&mut state).entry(6).unwrap();
        let at = 0x78 + 131 * 0xdc + 0x5c;
        let changed: Vec<usize> = (0..new6.len()).filter(|&i| new6[i] != vanilla6[i]).collect();
        let allowed: Vec<usize> = [1, 3].iter().flat_map(|level| [at + level * 2, at + level * 2 + 1]).collect();
        assert!(changed.iter().all(|i| allowed.contains(i)), "only columns 1 and 3 of mission 131 may change: {changed:?}");
        for level in [1, 3] {
            assert_eq!(&new6[at + level * 2..at + level * 2 + 2], &[29, 0]);
        }
        for level in [0, 2] {
            assert_eq!(&new6[at + level * 2..at + level * 2 + 2], &vanilla6[at + level * 2..at + level * 2 + 2]);
        }
    }

    #[test]
    fn effect_set_sets_entry_50_payload_offset_1730_to_999() {
        let Some(path) = vanilla_only("effect_set_entry_50") else {
            return;
        };
        let Some(text) = skill41_recipe("effect_set_entry_50") else {
            return;
        };
        const AT: usize = 0x1730;
        let vanilla = LinkData::open(&path).unwrap();
        let vanilla50 = vanilla.entry(50).unwrap();
        assert_eq!(
            &vanilla50[AT..AT + 2],
            &[0xa6, 0x00],
            "vanilla a0 of skill 41 is not 166"
        );
        let mut state = ProviderState::new(path);
        let mut recipe = Recipe::parse(&text).unwrap();
        for entry in recipe.entries_read() {
            let crc = build::entry_crc(&vanilla.entry(entry).unwrap());
            recipe.vanilla.insert(entry.to_string(), crc);
        }
        state.queue_recipe(recipe);
        let patched = served(&mut state);
        assert_eq!(patched.len(), vanilla.len());
        let new50 = patched.entry(50).unwrap();
        assert_eq!(new50.len(), vanilla50.len());
        let changed: Vec<usize> = (0..new50.len())
            .filter(|&at| new50[at] != vanilla50[at])
            .collect();
        assert_eq!(changed, vec![AT, AT + 1], "only a0 of entry 50 may change");
        assert_eq!(&new50[AT..AT + 2], &[0xe7, 0x03], "a0 is not 999");
        for entry in [0, 17, 19, 60, 63, 64, 67] {
            assert_eq!(
                patched.entry(entry).unwrap(),
                vanilla.entry(entry).unwrap(),
                "untouched entry {entry}"
            );
        }
        let applied = build::apply(&vanilla, &state.recipes);
        assert!(applied.refused.is_empty(), "{:?}", applied.refused);
        let new50 = applied.entries.get(&50).unwrap();
        assert_eq!(&new50[AT..AT + 2], &[0xe7, 0x03], "build::apply a0 is not 999");
        assert!(!applied.entries.contains_key(&19));
    }

    #[test]
    fn costume_add_writes_entry_3_and_lists_the_grants() {
        let Some(path) = vanilla_only("costume_add_entry_3") else {
            return;
        };
        let fixture = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../crates/oppw4-modkit/tests/fixtures/brook_costume_add.toml");
        let text = fs::read_to_string(&fixture)
            .unwrap_or_else(|error| panic!("cannot read {}: {error}", fixture.display()));
        let vanilla = LinkData::open(&path).unwrap();
        let mut recipe = Recipe::parse(&text).unwrap();
        for entry in recipe.entries_read() {
            let crc = build::entry_crc(&vanilla.entry(entry).unwrap());
            recipe.vanilla.insert(entry.to_string(), crc);
        }
        assert_eq!(recipe.vanilla_crc(3), Some(0xf08e37cb));
        let mut state = ProviderState::new(path);
        state.queue_recipe(recipe);
        let patched = served(&mut state);
        let old = vanilla.entry(3).unwrap();
        let new = patched.entry(3).unwrap();
        assert_eq!(new.len(), old.len());
        let changed: Vec<(usize, u8)> = (0..new.len())
            .filter(|&at| new[at] != old[at])
            .map(|at| (at, new[at]))
            .collect();
        assert_eq!(
            changed,
            vec![
                (0xfc6, 0x1d),
                (0xfc7, 0x00),
                (0xfc8, 0x1d),
                (0xfc9, 0x00),
                (0xfca, 0x9c),
                (0xfcb, 0x01),
                (0xfe4, 0x04),
                (0xdf16, 0x08),
                (0xdf17, 0x00),
                (0xdf1a, 0x08),
                (0xdf1b, 0x00),
                (0xdf1c, 0x08),
                (0xdf1d, 0x00),
                (0xdf28, 0x05),
            ]
        );
        assert_eq!(state.costume_grants(), &[(59, 1), (59, 2), (59, 3)]);
        for entry in [0, 17, 40, 67] {
            assert_eq!(patched.entry(entry).unwrap(), vanilla.entry(entry).unwrap(), "untouched entry {entry}");
        }
    }
}
