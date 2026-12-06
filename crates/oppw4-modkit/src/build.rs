//! Recipes -> mods.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt, fs,
    path::Path,
};

use flate2::Crc;

use crate::{
    container::{read_u32, uint_bytes, LinkData},
    lua::{self, HexPart, MovesetPart},
    merge::{Clash, MergedEntry},
    moveset::Moveset,
    rows::{self, Need, RowMod, RowPatch},
    recipe::{word_index, LuaStyle, MovesetRecipe, NodeRef, Recipe},
    shapes,
    stage_script::{self, Block, Script, ScriptRecord},
    tables::{
        self, category_flags, costume_count_offset, costume_list_offset, variant_flags,
        variant_flags_offset, CostumeRow, COSTUMES_ENTRY, COSTUME_LIST_LEN, COSTUME_MENU_SLOTS,
        MAX_CATEGORY, effect_row_offset, find_attack_row, find_field, find_growth_node, find_hit_row,
        skill19_effect_row, skill19_row_offset, skill_row_offset, cell_offset, Field, FormGroups,
        KeyedRows, ATTACKS_ENTRY, ATTACKS_START, ATTACK_ROW_SIZE, EFFECT_ENTRY, EFFECT_FIELDS,
        FORM_GROUPS_ENTRY, GROWTH_COPY_FIELDS, GROWTH_ENTRY, GROWTH_FIELDS, GROWTH_NODES_START,
        GROWTH_NODE_SIZE, HITS_ENTRY, HIT_ROW_SIZE, LAUNCHES_ENTRY, CHILD_ENTRIES, LINKED_ENTRIES,
        SKILL19_ENTRY, SKILL19_FIELDS, SKILLS_ENTRY, SKILL_COPY_KEEP, SKILL_FIELDS,
        SKILL_ROW_SIZE, QUEST_ENTRY, stage_level_offsets,
    },
};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Layout {
    /// One mod per recipe's moveset, plus one shared mod.
    Split,
    /// One recipe, one self-contained mod.
    Single,
    /// One mod per recipe that ships only its edits; the patcher applies them at load.
    Patch,
    /// One mod per recipe: its moveset entry plus its shared-table edits as `[[row]]` patches.
    Rows,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum BuildError {
    /// The recipe fails on its own.
    Recipe { id: String, message: String },
    /// Two recipes whose edits cannot both apply.
    Conflict { ids: [String; 2], message: String },
    Other(String),
}

impl fmt::Display for BuildError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Recipe { message, .. } | Self::Conflict { message, .. } | Self::Other(message) => {
                f.write_str(message)
            }
        }
    }
}

fn recipe_error(id: &str) -> impl Fn(String) -> BuildError + '_ {
    move |message| BuildError::Recipe {
        id: id.to_string(),
        message,
    }
}

pub fn entry_crc(bytes: &[u8]) -> u32 {
    let mut crc = Crc::new();
    crc.update(bytes);
    crc.sum()
}

#[derive(Debug, Default)]
pub struct Applied {
    pub entries: BTreeMap<usize, Vec<u8>>,
    pub applied: Vec<String>,
    pub refused: Vec<(String, String)>,
    pub report: Vec<String>,
    /// One line per recipe whose `[[row]]` patches were applied.
    pub rows: Vec<String>,
    /// Every `[[shared.costume_add]]` block of the applied recipes.
    pub costumes: Vec<CostumeGrant>,
    /// Per applied recipe: one line per edit written.
    pub written: BTreeMap<String, Vec<String>>,
    /// Per applied recipe: the entries it changes.
    pub touched: BTreeMap<String, BTreeSet<usize>>,
    /// Every later-wins override, `later wins: <id> overrides ...`.
    pub overrides: Vec<String>,
}

/// The load log of one `apply`: per mod in id order, every edit written, every refusal, every
/// later-wins override, then a summary line.
pub fn log_lines(applied: &Applied) -> Vec<String> {
    let mut ids: BTreeSet<&str> = applied.applied.iter().map(String::as_str).collect();
    ids.extend(applied.refused.iter().map(|(id, _)| id.as_str()));
    let mut lines = Vec::new();
    for id in ids {
        let (proved, written): (Vec<&String>, Vec<&String>) = applied
            .written
            .get(id)
            .map_or(&[][..], Vec::as_slice)
            .iter()
            .partition(|line| line.contains(" read back "));
        for line in &written {
            lines.push(format!("{id}: written {line}"));
        }
        for line in &proved {
            lines.push(format!("{id}: proved {line}"));
        }
        let refused: Vec<&str> = applied
            .refused
            .iter()
            .filter(|(owner, _)| owner == id)
            .map(|(_, reason)| reason.as_str())
            .collect();
        for reason in &refused {
            lines.push(format!("{id}: refused {reason}"));
        }
        let prefix = format!("later wins: {id} overrides ");
        let overrides: Vec<&String> = applied.overrides.iter().filter(|note| note.starts_with(&prefix)).collect();
        for note in &overrides {
            lines.push(format!("{id}: {note}"));
        }
        let touched = match applied.touched.get(id) {
            Some(entries) if !entries.is_empty() => {
                entries.iter().map(|entry| entry.to_string()).collect::<Vec<_>>().join(",")
            }
            _ => String::from("none"),
        };
        lines.push(format!(
            "{id}: summary written={} refused={} overridden={} entries={touched}",
            written.len(),
            refused.len(),
            overrides.len()
        ));
    }
    lines
}

fn legacy_written(recipe: &Recipe) -> Vec<String> {
    let mut lines = Vec::new();
    for moveset in recipe.movesets() {
        lines.push(format!(
            "entry {} [moveset] copy_records={} copy_move={} add_record={} set={} delete={}",
            moveset.entry,
            moveset.copy_records.len(),
            moveset.copy_move.len(),
            moveset.add_record.len(),
            moveset.set.len(),
            moveset.delete.len()
        ));
    }
    let movesets: BTreeSet<usize> = recipe.movesets().map(|moveset| moveset.entry).collect();
    for entry in shared_writes(recipe) {
        if !movesets.contains(&entry) {
            lines.push(format!("entry {entry} [shared]"));
        }
    }
    lines
}

/// One applied `[[shared.costume_add]]` block.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostumeGrant {
    pub recipe: String,
    pub actor: u32,
    pub category: u16,
    pub slot: usize,
    pub line: String,
}

/// One recipe's row patches, kept mutable so a clash can refuse only the edits to one table.
struct PatchMod<'a> {
    recipe: &'a Recipe,
    rows: Vec<RowPatch>,
    needs: Vec<Need>,
    /// Tables whose row edits were refused; they stay out of `touched`.
    refused_tables: BTreeSet<usize>,
}

impl PatchMod<'_> {
    fn id(&self) -> &str {
        self.recipe.info.id.as_str()
    }
}

/// The table a row refusal names, when it names one: `table 64 ...`, `conflict table 64 ...`.
fn refused_table(reason: &str) -> Option<usize> {
    for marker in ["table ", "entry "] {
        let Some(at) = reason.find(marker) else {
            continue;
        };
        let digits: String = reason[at + marker.len()..]
            .chars()
            .take_while(char::is_ascii_digit)
            .collect();
        if let Ok(table) = digits.parse() {
            return Some(table);
        }
    }
    None
}

fn key_text(key: &BTreeMap<String, u32>) -> String {
    let parts: Vec<String> = key
        .iter()
        .map(|(name, value)| format!("{name}=0x{value:x}"))
        .collect();
    format!("{{{}}}", parts.join(","))
}

/// The refused edits, as the load log should name them.
fn edit_lines(rows: &[RowPatch]) -> String {
    rows.iter()
        .map(|row| format!("table {} {} key {}", row.table, shapes::op_name(row.op), key_text(&row.key)))
        .collect::<Vec<_>>()
        .join(", ")
}

/// Load-time build: refuses recipes one by one instead of failing the whole set.
///
/// A `[shared]` edit applies to the table first, then the row patches of every mod apply on top of
/// it, so one mod's row patches and another mod's `[shared]` edit on one table both land. Where a
/// shared edit and a row patch set one word differently, the later mod by id wins. A clash that
/// cannot combine refuses only that mod's edits to that table.
pub fn apply(linkdata: &LinkData, recipes: &[Recipe]) -> Applied {
    let mut applied = Applied::default();
    let mut crcs: BTreeMap<usize, Result<u32, String>> = BTreeMap::new();
    let mut mods: Vec<PatchMod> = Vec::new();
    for recipe in recipes {
        match check_vanilla(linkdata, recipe, &mut crcs) {
            Ok(()) => mods.push(PatchMod {
                recipe,
                rows: recipe.row.clone(),
                needs: recipe.need.clone(),
                refused_tables: BTreeSet::new(),
            }),
            Err(reason) => applied.refused.push((recipe.info.id.clone(), reason)),
        }
    }
    mods.sort_by(|a, b| a.id().cmp(b.id()));
    'outer: loop {
        let refs: Vec<&Recipe> = mods.iter().map(|module| module.recipe).collect();
        let legacy = apply_legacy(linkdata, &refs);
        if !legacy.refused.is_empty() {
            let refused: BTreeSet<String> = legacy.refused.iter().map(|(id, _)| id.clone()).collect();
            mods.retain(|module| !refused.contains(module.id()));
            applied.refused.extend(legacy.refused);
            continue 'outer;
        }
        let shared = rows::SharedBase {
            entries: legacy.entries.clone(),
            claims: legacy.claims.clone(),
        };
        let row_mods: Vec<RowMod> = mods
            .iter()
            .filter(|module| !module.rows.is_empty() || !module.needs.is_empty())
            .map(|module| RowMod {
                id: module.id(),
                rows: &module.rows,
                needs: &module.needs,
            })
            .collect();
        let rows = rows::apply_merged_on(linkdata, &row_mods, &shared);
        if let Some((id, reason)) = rows.refused.first().cloned() {
            let mut changed = false;
            if let Some(module) = mods.iter_mut().find(|module| module.id() == id) {
                let mut refused: Vec<String> = Vec::new();
                if let Some(table) = refused_table(&reason) {
                    let dropped: Vec<RowPatch> =
                        module.rows.iter().filter(|row| row.table == table).cloned().collect();
                    if !dropped.is_empty() {
                        module.rows.retain(|row| row.table != table);
                        module.refused_tables.insert(table);
                        refused.push(edit_lines(&dropped));
                    }
                    let needs: Vec<usize> = module
                        .needs
                        .iter()
                        .filter(|need| need.table == table)
                        .map(|need| need.table)
                        .collect();
                    if !needs.is_empty() {
                        module.needs.retain(|need| need.table != table);
                        refused.push(format!("need table {table}"));
                    }
                }
                if refused.is_empty() && !module.rows.is_empty() {
                    let dropped = std::mem::take(&mut module.rows);
                    for row in &dropped {
                        module.refused_tables.insert(row.table);
                    }
                    refused.push(edit_lines(&dropped));
                }
                if !refused.is_empty() {
                    applied
                        .refused
                        .push((id.clone(), format!("{reason}; refused edits: {}", refused.join(", "))));
                    changed = true;
                }
            }
            if !changed {
                // A refusal that names no edit this mod owns: the mod's row patches go whole.
                debug_assert!(mods.iter().any(|module| module.id() == id));
                mods.retain(|module| module.id() != id);
                applied.refused.push((id, reason));
            }
            continue 'outer;
        }
        applied.entries = legacy.entries;
        applied.report = legacy.report;
        applied.costumes = legacy.costumes;
        let notes: Vec<String> = rows.notes.iter().chain(&legacy.notes).cloned().collect();
        for (entry, bytes) in rows.entries {
            applied.entries.insert(entry, bytes);
        }
        for (id, entry, map) in &rows.repoints {
            let payload = match applied.entries.get(entry) {
                Some(bytes) => Ok(bytes.clone()),
                None => linkdata.entry(*entry),
            };
            match payload.and_then(|payload| rows::repoint_moveset(&payload, map)) {
                Ok(bytes) => {
                    applied.entries.insert(*entry, bytes);
                }
                Err(reason) => {
                    applied.refused.push((id.clone(), format!("repoint entry {entry}: {reason}")));
                    mods.retain(|module| module.id() != id);
                    continue 'outer;
                }
            }
        }
        for (id, entries, copies) in &rows.copies {
            let list: Vec<String> = entries.iter().map(|entry| entry.to_string()).collect();
            let pairs: Vec<String> = copies
                .iter()
                .map(|copy| format!("{}:0x{:x}->0x{:x}", copy.table, copy.from, copy.to))
                .collect();
            applied.rows.push(format!("split recipe={id} for={} copies={}", list.join(","), pairs.join(" ")));
        }
        for (id, tables, count) in rows.applied {
            let tables: Vec<String> = tables.iter().map(|table| table.to_string()).collect();
            applied
                .rows
                .push(format!("recipe={id} tables={} rows={count}", tables.join(",")));
        }
        applied.overrides = notes.iter().filter(|note| note.starts_with("later wins: ")).cloned().collect();
        applied.rows.extend(notes);
        applied.applied = mods.iter().map(|module| module.id().to_string()).collect();
        let mut row_lines: BTreeMap<String, Vec<String>> = rows.written.into_iter().collect();
        for module in &mods {
            let id = module.id().to_string();
            let mut lines = legacy_written(module.recipe);
            lines.extend(row_lines.remove(&id).unwrap_or_default());
            applied.written.insert(id.clone(), lines);
            let mut touched = module.recipe.entries_written();
            for table in &module.refused_tables {
                touched.remove(table);
            }
            applied.touched.insert(id, touched);
        }
        return applied;
    }
}

fn shared_writes(recipe: &Recipe) -> BTreeSet<usize> {
    let mut entries = recipe.entries_read();
    for moveset in recipe.movesets() {
        for source in moveset.sources() {
            entries.remove(&source);
        }
    }
    entries
}

struct Legacy {
    entries: BTreeMap<usize, Vec<u8>>,
    /// Per entry: byte offset -> the shared edit that wrote it.
    claims: BTreeMap<usize, BTreeMap<usize, rows::SharedByte>>,
    refused: Vec<(String, String)>,
    report: Vec<String>,
    costumes: Vec<CostumeGrant>,
    notes: Vec<String>,
}

fn apply_legacy(linkdata: &LinkData, recipes: &[&Recipe]) -> Legacy {
    let mut legacy = Legacy {
        entries: BTreeMap::new(),
        claims: BTreeMap::new(),
        refused: Vec::new(),
        report: Vec::new(),
        costumes: Vec::new(),
        notes: Vec::new(),
    };
    let mut remaining: Vec<&Recipe> = recipes.to_vec();
    while !remaining.is_empty() {
        let refuse: BTreeSet<String> = match build_parts(linkdata, &remaining, true, true) {
            Ok(built) => {
                legacy.report = built.report;
                legacy.notes = built.notes;
                for moveset in built
                    .movesets
                    .into_values()
                    .chain(built.extra_movesets.into_iter().map(|(_, built)| built))
                {
                    legacy.entries.insert(moveset.entry, moveset.bin);
                }
                legacy.costumes = built.shared.costumes.clone();
                legacy.claims = built.shared.claims.clone();
                for (entry, bytes) in built.shared.entries() {
                    legacy.entries.insert(entry, bytes);
                }
                break;
            }
            Err(BuildError::Recipe { id, message }) => {
                legacy.refused.push((id.clone(), message));
                BTreeSet::from([id])
            }
            Err(BuildError::Conflict { ids: [_, later], message }) => {
                legacy.refused.push((later.clone(), message));
                BTreeSet::from([later])
            }
            Err(BuildError::Other(message)) => {
                for recipe in &remaining {
                    legacy
                        .refused
                        .push((recipe.info.id.clone(), message.clone()));
                }
                break;
            }
        };
        remaining.retain(|recipe| !refuse.contains(&recipe.info.id));
    }
    legacy
}

fn check_vanilla(
    linkdata: &LinkData,
    recipe: &Recipe,
    crcs: &mut BTreeMap<usize, Result<u32, String>>,
) -> Result<(), String> {
    for entry in recipe.entries_read() {
        let Some(expected) = recipe.vanilla_crc(entry) else {
            return Err(format!(
                "no [vanilla] CRC for entry {entry}; build the mod with oppw4-modkit build --patch"
            ));
        };
        let actual = crcs
            .entry(entry)
            .or_insert_with(|| linkdata.entry(entry).map(|bytes| entry_crc(&bytes)))
            .clone()?;
        if actual != expected {
            return Err(format!(
                "entry {entry} is 0x{actual:08x} in this game, the mod was made for 0x{expected:08x} (a different game build)"
            ));
        }
    }
    let tables = recipe.row_tables().into_iter().chain(recipe.need.iter().map(|need| need.table));
    for entry in tables.collect::<BTreeSet<usize>>() {
        let Some(expected) = recipe.vanilla_crc(entry) else {
            continue;
        };
        let actual = crcs
            .entry(entry)
            .or_insert_with(|| linkdata.entry(entry).map(|bytes| entry_crc(&bytes)))
            .clone()?;
        if actual != expected {
            return Err(format!(
                "entry {entry} is 0x{actual:08x} in this game, the mod was made for 0x{expected:08x} (a different game build)"
            ));
        }
    }
    Ok(())
}

/// The recipe's text with a `[vanilla]` table holding the CRC of every entry it reads.
pub fn pinned_source(linkdata: &LinkData, recipe: &Recipe) -> Result<String, BuildError> {
    let id = recipe.info.id.as_str();
    let mut block = String::from(
        "\n# CRC32 of each vanilla entry these edits read; the patcher refuses the mod if one differs.\n[vanilla]\n",
    );
    let mut pinned = recipe.entries_read();
    pinned.extend(recipe.row_tables());
    pinned.extend(recipe.need.iter().map(|need| need.table));
    pinned.extend(recipe.row.iter().filter_map(|row| row.copy_of.as_ref().map(|copy| copy.table)));
    for entry in pinned {
        let actual = entry_crc(&linkdata.entry(entry).map_err(recipe_error(id))?);
        match recipe.vanilla_crc(entry) {
            Some(pinned) if pinned != actual => {
                return Err(BuildError::Recipe {
                    id: id.to_string(),
                    message: format!(
                        "{id}: [vanilla] entry {entry} is 0x{pinned:08x}, this archive has 0x{actual:08x}"
                    ),
                })
            }
            None if !recipe.vanilla.is_empty() => {
                return Err(BuildError::Recipe {
                    id: id.to_string(),
                    message: format!("{id}: [vanilla] has no CRC for entry {entry}"),
                })
            }
            _ => block.push_str(&format!("{entry} = 0x{actual:08x}\n")),
        }
    }
    if !recipe.vanilla.is_empty() {
        return Ok(recipe.source.clone());
    }
    let mut text = recipe.source.clone();
    if !text.ends_with('\n') {
        text.push('\n');
    }
    text.push_str(&block);
    Recipe::parse(&text).map_err(|error| BuildError::Recipe {
        id: id.to_string(),
        message: format!("{id}: pinned recipe does not parse: {error}"),
    })?;
    Ok(text)
}

pub struct BuildConfig {
    pub layout: Layout,
    pub shared_id: String,
}

#[derive(Debug)]
pub struct ModFiles {
    pub id: String,
    pub files: Vec<(String, Vec<u8>)>,
}

#[derive(Debug)]
pub struct BuildResult {
    pub mods: Vec<ModFiles>,
    pub report: Vec<String>,
}

impl BuildResult {
    pub fn write(&self, out_dir: &Path) -> Result<(), String> {
        for module in &self.mods {
            let dir = out_dir.join(&module.id);
            fs::create_dir_all(&dir)
                .map_err(|error| format!("failed to create {}: {error}", dir.display()))?;
            for (name, bytes) in &module.files {
                let path = dir.join(name);
                fs::write(&path, bytes)
                    .map_err(|error| format!("failed to write {}: {error}", path.display()))?;
            }
        }
        Ok(())
    }
}

struct BuiltMoveset {
    entry: usize,
    lua: String,
    bin: Vec<u8>,
}

struct Shared {
    entry67: Option<Vec<u8>>,
    entry0: Option<Vec<u8>>,
    entry17: Option<Vec<u8>>,
    entry19: Option<Vec<u8>>,
    entry50: Option<Vec<u8>>,
    entry59: Option<Vec<u8>>,
    linked: BTreeMap<usize, Vec<u8>>,
    entry64: Option<Vec<u8>>,
    cells: BTreeMap<usize, Vec<u8>>,
    scripts: BTreeMap<usize, Vec<u8>>,
    entry3: Option<Vec<u8>>,
    costumes: Vec<CostumeGrant>,
    /// Per entry: byte offset -> the shared edit that wrote it, for the row patches' later-wins.
    claims: BTreeMap<usize, BTreeMap<usize, rows::SharedByte>>,
}

impl Shared {
    fn entries(self) -> Vec<(usize, Vec<u8>)> {
        [
            (FORM_GROUPS_ENTRY, self.entry67),
            (SKILLS_ENTRY, self.entry0),
            (GROWTH_ENTRY, self.entry17),
            (SKILL19_ENTRY, self.entry19),
            (EFFECT_ENTRY, self.entry50),
            (ATTACKS_ENTRY, self.entry59),
            (HITS_ENTRY, self.entry64),
            (COSTUMES_ENTRY, self.entry3),
        ]
        .into_iter()
        .filter_map(|(entry, bytes)| bytes.map(|bytes| (entry, bytes)))
        .chain(self.linked)
        .chain(self.cells)
        .chain(self.scripts)
        .collect()
    }
}

struct Built<'a> {
    movesets: BTreeMap<&'a str, BuiltMoveset>,
    extra_movesets: Vec<(&'a str, BuiltMoveset)>,
    shared: Shared,
    report: Vec<String>,
    notes: Vec<String>,
}

/// `merge` merges shared-table edits as `apply` does; `merge_movesets` replays every recipe's
/// moveset ops onto one entry instead of refusing two recipes on one moveset.
fn build_parts<'a>(
    linkdata: &LinkData,
    sorted: &[&'a Recipe],
    merge: bool,
    merge_movesets: bool,
) -> Result<Built<'a>, BuildError> {
    for pair in sorted.windows(2) {
        if pair[0].info.id == pair[1].info.id {
            return Err(BuildError::Conflict {
                ids: [pair[0].info.id.clone(), pair[1].info.id.clone()],
                message: format!("two recipes have mod id {:?}", pair[0].info.id),
            });
        }
    }
    let mut report = Vec::new();
    let mut notes = Vec::new();
    let mut owners: BTreeMap<usize, &str> = BTreeMap::new();
    let mut merged: BTreeMap<usize, MergedEntry> = BTreeMap::new();
    let mut movesets: BTreeMap<&str, BuiltMoveset> = BTreeMap::new();
    let mut extra_movesets = Vec::new();
    for recipe in sorted {
        let id = recipe.info.id.as_str();
        for (index, spec) in recipe.movesets().enumerate() {
            if merge_movesets {
                let built = build_moveset(linkdata, id, spec, &mut report).map_err(recipe_error(id))?;
                if !merged.contains_key(&spec.entry) {
                    let vanilla = Moveset::parse(&linkdata.entry(spec.entry).map_err(recipe_error(id))?)
                        .map_err(|error| recipe_error(id)(format!("{id}: moveset entry {}: {error}", spec.entry)))?;
                    merged.insert(spec.entry, MergedEntry::new(spec.entry, vanilla));
                }
                replay_moveset(linkdata, merged.get_mut(&spec.entry).unwrap(), id, spec, &mut report, &mut notes)?;
                if index == 0 {
                    movesets.insert(id, built);
                } else {
                    extra_movesets.push((id, built));
                }
                continue;
            }
            if let Some(other) = owners.insert(spec.entry, id) {
                return Err(BuildError::Conflict {
                    ids: [other.to_string(), recipe.info.id.clone()],
                    message: format!(
                        "recipes {other} and {id} both replace moveset entry {}; the loader keeps only one",
                        spec.entry
                    ),
                });
            }
            let built = build_moveset(linkdata, id, spec, &mut report).map_err(recipe_error(id))?;
            if index == 0 {
                movesets.insert(id, built);
            } else {
                extra_movesets.push((id, built));
            }
        }
    }
    for built in movesets.values_mut().chain(extra_movesets.iter_mut().map(|(_, built)| built)) {
        if let Some(entry) = merged.get(&built.entry) {
            built.bin = entry.moveset.to_binary();
            built.lua = entry.moveset.to_lua(entry.entry).map_err(BuildError::Other)?;
        }
    }
    let shared = build_shared(linkdata, sorted, &mut report, merge, &mut notes)?;
    Ok(Built {
        movesets,
        extra_movesets,
        shared,
        report,
        notes,
    })
}

/// The moveset payloads `recipe` builds, by entry.
pub fn built_movesets(linkdata: &LinkData, recipe: &Recipe) -> Result<Vec<(usize, Vec<u8>)>, String> {
    let mut report = Vec::new();
    recipe
        .movesets()
        .map(|spec| Ok((spec.entry, build_moveset(linkdata, &recipe.info.id, spec, &mut report)?.bin)))
        .collect()
}

fn replay_moveset(
    linkdata: &LinkData,
    merged: &mut MergedEntry,
    id: &str,
    spec: &MovesetRecipe,
    report: &mut Vec<String>,
    notes: &mut Vec<String>,
) -> Result<(), BuildError> {
    let entry = spec.entry;
    let clash = |what: String| {
        move |clash: Clash| match clash.earlier {
            Some(earlier) => BuildError::Conflict {
                message: format!(
                    "conflict in entry {entry}: {id} {what} cannot go on top of {earlier}: {}; {earlier} stays applied",
                    clash.message
                ),
                ids: [earlier, id.to_string()],
            },
            None => BuildError::Recipe {
                id: id.to_string(),
                message: format!("{id}: moveset entry {entry}: {what}: {}", clash.message),
            },
        }
    };
    let fail = recipe_error(id);
    let source = |from: usize| {
        Moveset::parse(&linkdata.entry(from).map_err(recipe_error(id))?)
            .map_err(|error| fail(format!("{id}: source entry {from}: {error}")))
    };
    for copy in &spec.copy_records {
        let from = source(copy.from_entry)?;
        let what = format!("copy_records from entry {}", copy.from_entry);
        merged
            .insert(id, &what, |moveset| moveset.copy_records(&from, &copy.keys).map(|_| ()), report)
            .map_err(clash(what.clone()))?;
    }
    for copy in &spec.copy_move {
        let from = source(copy.from_entry.unwrap_or(entry))?;
        let context = |error: String| fail(format!("{id}: moveset entry {entry}: {error}"));
        let skip = copy
            .skip
            .iter()
            .map(|filter| Ok((filter.section, word_matches(&filter.matches)?)))
            .collect::<Result<Vec<_>, String>>()
            .map_err(context)?;
        let set = copy
            .set
            .iter()
            .map(|set| Ok((set.section, word_matches(&set.matches)?, word_values(&set.set)?)))
            .collect::<Result<Vec<_>, String>>()
            .map_err(context)?;
        let what = format!("copy_move 0x{:x} -> 0x{:x}", copy.from, copy.to);
        merged
            .insert(
                id,
                &what,
                |moveset| moveset.copy_move(&from, copy.from, copy.to, copy.head, &skip, &set).map(|_| ()),
                report,
            )
            .map_err(clash(what.clone()))?;
    }
    for add in &spec.add_record {
        let what = format!("add_record s{} {}", add.section, words_text(&add.words));
        merged
            .insert(id, &what, |moveset| moveset.add_record(add.section, &add.words, add.append), report)
            .map_err(clash(what.clone()))?;
    }
    for set in &spec.set {
        let context = |error: String| fail(format!("{id}: moveset entry {entry}: {error}"));
        let matches = word_matches(&set.matches).map_err(context)?;
        let values = word_values(&set.set).map_err(context)?;
        merged
            .set(id, set.section, &matches, &values, notes)
            .map_err(clash(format!("set s{}", set.section)))?;
    }
    for delete in &spec.delete {
        let context = |error: String| fail(format!("{id}: moveset entry {entry}: {error}"));
        let matches = word_matches(&delete.matches).map_err(context)?;
        merged
            .delete(id, delete.section, &matches, notes)
            .map_err(clash(format!("delete s{}", delete.section)))?;
    }
    Ok(())
}

fn check_new_ids(linkdata: &LinkData, recipes: &[&Recipe]) -> Result<(), String> {
    let mut wanted: BTreeMap<u32, Vec<String>> = BTreeMap::new();
    for recipe in recipes {
        for spec in recipe.movesets() {
            for copy in &spec.copy_move {
                wanted
                    .entry(copy.to)
                    .or_default()
                    .push(recipe.info.id.clone());
            }
        }
        for copy in &recipe.shared.row_copy {
            wanted
                .entry(copy.to)
                .or_default()
                .push(recipe.info.id.clone());
        }
    }
    if wanted.is_empty() {
        return Ok(());
    }
    let ids: Vec<u32> = wanted.keys().copied().collect();
    let uses = crate::ids::find_uses(linkdata, &ids)?;
    for (id, places) in uses {
        if !places.is_empty() {
            return Err(format!(
                "{}: new id 0x{id:x} is already used in the vanilla archive: {}",
                wanted[&id].join(", "),
                places.join("; ")
            ));
        }
    }
    Ok(())
}

/// A `[[row]]` patch and a `[shared]` edit never write one entry, in one recipe or across the set.
fn check_row_claims(sorted: &[&Recipe]) -> Result<(), String> {
    for recipe in sorted {
        let id = recipe.info.id.as_str();
        for table in recipe.row_tables() {
            for writer in sorted {
                if !shared_writes(writer).contains(&table) {
                    continue;
                }
                let writer = writer.info.id.as_str();
                return Err(if writer == id {
                    format!("{id}: row patches to entry {table} that its own [shared] edit also rebuilds")
                } else {
                    format!("conflict entry {table}: {id} patches its rows and a [shared] edit of {writer} rebuilds it")
                });
            }
        }
    }
    Ok(())
}

/// Each recipe's `[[row]]` and `[[need]]` blocks pass the checks `apply` runs on them at load.
fn check_row_patches(linkdata: &LinkData, sorted: &[&Recipe]) -> Result<(), String> {
    for recipe in sorted {
        if recipe.row.is_empty() && recipe.need.is_empty() {
            continue;
        }
        let id = recipe.info.id.as_str();
        let module = RowMod { id, rows: &recipe.row, needs: &recipe.need };
        if let Some((_, reason)) = rows::apply_merged(linkdata, &[module]).refused.first() {
            return Err(format!("{id}: {reason}"));
        }
    }
    Ok(())
}

/// Builds with blocks switched by `when` at the settings' defaults. A recipe whose `when` names
/// a setting is also checked with every true/false such setting on (number settings stay at their
/// defaults, so a comparison is judged there), and its files pin the entries of every block. A conflict that only happens with settings on together is a warning in the report:
/// the patcher refuses the mod at load if the user turns them all on.
pub fn build(
    linkdata: &LinkData,
    recipes: &[Recipe],
    config: &BuildConfig,
) -> Result<BuildResult, String> {
    let defaults: Vec<Recipe> = recipes.iter().map(|recipe| recipe.switched(false)).collect();
    if config.layout != Layout::Patch || !recipes.iter().any(Recipe::has_setting_when) {
        return build_switched(linkdata, &defaults, config);
    }
    build_switched(linkdata, &defaults, config)?;
    let every_on = |error: String| format!("with every when setting on: {error}");
    let mut on: Vec<Recipe> = recipes.iter().map(Recipe::every_when_on).collect();
    let mut warnings = Vec::new();
    let report = loop {
        match check_patch(linkdata, &on) {
            Ok(report) => break report,
            Err(BuildError::Conflict { ids, message }) => {
                let involved = conflict_settings(linkdata, &on, &ids, &message);
                let Some((index, name)) = involved.first().cloned() else {
                    return Err(every_on(message));
                };
                let names = involved
                    .iter()
                    .map(|(index, name)| format!("{}.{name}", on[*index].info.id))
                    .collect::<Vec<_>>()
                    .join(", ");
                warnings.push(format!(
                    "warning: with every when setting on: {message}; settings involved: {names}; the patcher refuses the mod at load when these are on together"
                ));
                on[index].settings.insert(name, 0);
            }
            Err(error) => return Err(every_on(error.to_string())),
        }
    };
    let full: Vec<Recipe> = recipes.iter().map(|recipe| recipe.switched(true)).collect();
    let mut sorted: Vec<&Recipe> = full.iter().collect();
    sorted.sort_by(|a, b| a.info.id.cmp(&b.info.id));
    let mut result = patch_mods(linkdata, &sorted, report).map_err(|error| every_on(error.to_string()))?;
    result.report.extend(warnings);
    Ok(result)
}

/// The checks and report of a `--patch` build of `recipes` switched at their current settings.
fn check_patch(linkdata: &LinkData, recipes: &[Recipe]) -> Result<Vec<String>, BuildError> {
    let switched: Vec<Recipe> = recipes.iter().map(|recipe| recipe.switched(false)).collect();
    let sorted = sorted_checked(linkdata, &switched).map_err(BuildError::Other)?;
    Ok(build_parts(linkdata, &sorted, false, true)?.report)
}

/// The `(recipe index, setting)` pairs that are on and whose turning off makes `message` go away.
fn conflict_settings(linkdata: &LinkData, on: &[Recipe], ids: &[String; 2], message: &str) -> Vec<(usize, String)> {
    let mut involved = Vec::new();
    for (index, recipe) in on.iter().enumerate() {
        if !ids.contains(&recipe.info.id) {
            continue;
        }
        for name in recipe.when_bool_settings() {
            if recipe.settings.get(&name).map_or(true, |value| *value == 0) {
                continue;
            }
            let mut probe = on.to_vec();
            probe[index].settings.insert(name.clone(), 0);
            let same = matches!(check_patch(linkdata, &probe), Err(BuildError::Conflict { message: other, .. }) if other == message);
            if !same {
                involved.push((index, name));
            }
        }
    }
    involved
}

fn sorted_checked<'a>(linkdata: &LinkData, recipes: &'a [Recipe]) -> Result<Vec<&'a Recipe>, String> {
    if recipes.is_empty() {
        return Err("no recipes given".to_string());
    }
    let mut sorted: Vec<&Recipe> = recipes.iter().collect();
    sorted.sort_by(|a, b| a.info.id.cmp(&b.info.id));
    check_new_ids(linkdata, &sorted)?;
    check_row_claims(&sorted)?;
    check_row_patches(linkdata, &sorted)?;
    Ok(sorted)
}

fn build_switched(
    linkdata: &LinkData,
    recipes: &[Recipe],
    config: &BuildConfig,
) -> Result<BuildResult, String> {
    let sorted = sorted_checked(linkdata, recipes)?;
    if config.layout == Layout::Patch {
        return build_patch(linkdata, &sorted).map_err(|error| error.to_string());
    }
    if let Some(recipe) = sorted
        .iter()
        .find(|recipe| {
            !recipe.setting.is_empty()
                || !recipe.shared.stage_level.is_empty()
                || !recipe.shared.script_block.is_empty()
                || !recipe.shared.script_set.is_empty()
        })
    {
        return Err(format!(
            "{}: [[setting]], [[shared.stage_level]], [[shared.script_block]] and [[shared.script_set]] are read at load; build this recipe with --patch",
            recipe.info.id
        ));
    }
    if config.layout == Layout::Single && sorted.len() != 1 {
        return Err(format!("--single builds one recipe, got {}", sorted.len()));
    }
    if config.layout == Layout::Split
        && sorted
            .iter()
            .any(|recipe| recipe.info.id == config.shared_id)
    {
        return Err(format!(
            "a recipe uses the shared mod's id {:?}",
            config.shared_id
        ));
    }

    let Built {
        movesets,
        extra_movesets,
        shared,
        mut report,
        ..
    } = build_parts(linkdata, &sorted, false, false).map_err(|error| error.to_string())?;
    let row_edits = if config.layout == Layout::Rows {
        recipe_rows(linkdata, &sorted).map_err(|error| error.to_string())?
    } else {
        BTreeMap::new()
    };
    let hex: Vec<(usize, &'static str, String)> = [
        (FORM_GROUPS_ENTRY, "groups", &shared.entry67),
        (SKILLS_ENTRY, "skills", &shared.entry0),
        (GROWTH_ENTRY, "growth", &shared.entry17),
        (SKILL19_ENTRY, "skill19", &shared.entry19),
        (EFFECT_ENTRY, "effects", &shared.entry50),
        (ATTACKS_ENTRY, "attacks", &shared.entry59),
        (LAUNCHES_ENTRY, "launches", &shared.linked.get(&LAUNCHES_ENTRY).cloned()),
        (61, "linked61", &shared.linked.get(&61).cloned()),
        (62, "linked62", &shared.linked.get(&62).cloned()),
        (63, "linked63", &shared.linked.get(&63).cloned()),
        (HITS_ENTRY, "hits", &shared.entry64),
        (COSTUMES_ENTRY, "costumes", &shared.entry3),
    ]
    .into_iter()
    .filter_map(|(entry, var, bytes)| bytes.as_ref().map(|bytes| (entry, var, lua::to_hex(bytes))))
    .collect();
    let cell_hex: Vec<(usize, String, String)> = shared
        .cells
        .iter()
        .map(|(&entry, bytes)| (entry, format!("entry{entry}"), lua::to_hex(bytes)))
        .collect();
    let hex_parts: Vec<HexPart> = hex
        .iter()
        .map(|(entry, var, hex)| HexPart {
            entry: *entry,
            var,
            hex,
        })
        .chain(cell_hex.iter().map(|(entry, var, hex)| HexPart {
            entry: *entry,
            var: var.as_str(),
            hex,
        }))
        .collect();
    let mut hex_files: Vec<(String, Vec<u8>)> = hex
        .iter()
        .map(|(entry, _, hex)| {
            (
                format!("entry{entry}.lua"),
                format!("return \"{hex}\"\n").into_bytes(),
            )
        })
        .chain(cell_hex.iter().map(|(entry, _, hex)| {
            (
                format!("entry{entry}.lua"),
                format!("return \"{hex}\"\n").into_bytes(),
            )
        }))
        .collect();
    hex_files.sort_by_key(|(name, _)| entry_sort_key(name));

    let extra_hex: Vec<(&str, usize, String, String)> = extra_movesets
        .iter()
        .map(|(id, built)| (*id, built.entry, format!("moveset{}", built.entry), lua::to_hex(&built.bin)))
        .collect();
    let extras_of = |id: &str| -> (Vec<HexPart>, Vec<(String, Vec<u8>)>) {
        let rows: Vec<&(&str, usize, String, String)> =
            extra_hex.iter().filter(|(owner, ..)| *owner == id).collect();
        let parts = rows
            .iter()
            .map(|(_, entry, var, hex)| HexPart { entry: *entry, var, hex })
            .collect();
        let files = extra_movesets
            .iter()
            .filter(|(owner, _)| *owner == id)
            .flat_map(|(_, built)| {
                [
                    (format!("entry{}.lua", built.entry), built.lua.clone().into_bytes()),
                    (format!("entry{}.bin", built.entry), built.bin.clone()),
                ]
            })
            .collect();
        (parts, files)
    };
    let mut mods = Vec::new();
    match config.layout {
        Layout::Patch => unreachable!("patch layout returns before the hex payloads are built"),
        Layout::Single => {
            let recipe = sorted[0];
            let id = recipe.info.id.as_str();
            let register_on = &recipe.shared.register_on;
            if recipe.info.lua == LuaStyle::Direct
                && !hex_parts.is_empty()
                && register_on.len() != 1
            {
                return Err("lua = \"direct\" registers shared tables on exactly one character (shared.register_on)".to_string());
            }
            let mut files = Vec::new();
            let moveset = movesets.get(id);
            let file_name = format!("{id}.lua");
            let part = moveset.map(|built| MovesetPart {
                entry: built.entry,
                file: &file_name,
                register_on: &recipe.moveset.as_ref().unwrap().register_on,
            });
            let (extra_parts, extra_files) = extras_of(id);
            let mut text = lua::mod_lua(recipe.info.lua, id, part.as_ref(), &hex_parts, register_on);
            if let Some(spec) = &recipe.moveset {
                text.push_str(&lua::extra_movesets_lua(recipe.info.lua, id, &extra_parts, &spec.register_on));
            }
            files.push(("mod.lua".to_string(), text.into_bytes()));
            files.push((
                "mod.toml".to_string(),
                lua::mod_toml(id, &recipe.info.name, &recipe.info.creator).into_bytes(),
            ));
            if let Some(built) = moveset {
                files.push((file_name.clone(), built.lua.clone().into_bytes()));
                files.push((format!("{id}.bin"), built.bin.clone()));
            }
            files.extend(extra_files);
            files.extend(hex_files);
            mods.push(ModFiles {
                id: id.to_string(),
                files,
            });
        }
        Layout::Split | Layout::Rows => {
            for recipe in &sorted {
                let id = recipe.info.id.as_str();
                let edits = row_edits.get(id);
                let Some(built) = movesets.get(id) else {
                    if let Some(edits) = edits {
                        mods.push(ModFiles {
                            id: id.to_string(),
                            files: vec![
                                ("mod.lua".to_string(), lua::patch_lua(id).into_bytes()),
                                (
                                    "mod.toml".to_string(),
                                    lua::mod_toml(id, &recipe.info.name, &recipe.info.creator).into_bytes(),
                                ),
                                (lua::PATCH_FILE.to_string(), edits.clone().into_bytes()),
                            ],
                        });
                        continue;
                    }
                    report.push(format!(
                        "{id}: no moveset, so no character mod; its edits are in {}",
                        config.shared_id
                    ));
                    continue;
                };
                let file_name = format!("{id}.lua");
                let part = MovesetPart {
                    entry: built.entry,
                    file: &file_name,
                    register_on: &recipe.moveset.as_ref().unwrap().register_on,
                };
                let (extra_parts, extra_files) = extras_of(id);
                let register_on = &recipe.moveset.as_ref().unwrap().register_on;
                let mut text = lua::mod_lua(recipe.info.lua, id, Some(&part), &[], &[]);
                text.push_str(&lua::extra_movesets_lua(recipe.info.lua, id, &extra_parts, register_on));
                if edits.is_some() {
                    text.push('\n');
                    text.push_str(&lua::patch_lua(id));
                }
                let mut files = vec![
                    (
                        "mod.lua".to_string(),
                        text.into_bytes(),
                    ),
                    (
                        "mod.toml".to_string(),
                        lua::mod_toml(id, &recipe.info.name, &recipe.info.creator).into_bytes(),
                    ),
                    (file_name.clone(), built.lua.clone().into_bytes()),
                    (format!("{id}.bin"), built.bin.clone()),
                ];
                files.extend(extra_files);
                if let Some(edits) = edits {
                    files.push((lua::PATCH_FILE.to_string(), edits.clone().into_bytes()));
                }
                mods.push(ModFiles {
                    id: id.to_string(),
                    files,
                });
            }
            if config.layout == Layout::Split && !hex_parts.is_empty() {
                let contributors: Vec<&Recipe> = sorted
                    .iter()
                    .copied()
                    .filter(|recipe| !recipe.shared.is_empty())
                    .collect();
                let mut register_on: Vec<String> = Vec::new();
                for recipe in &contributors {
                    for name in &recipe.shared.register_on {
                        if !register_on.contains(name) {
                            register_on.push(name.clone());
                        }
                    }
                }
                let mut creators: Vec<&str> = Vec::new();
                for recipe in &contributors {
                    if !creators.contains(&recipe.info.creator.as_str()) {
                        creators.push(&recipe.info.creator);
                    }
                }
                let entries = hex
                    .iter()
                    .map(|(entry, _, _)| entry)
                    .chain(cell_hex.iter().map(|(entry, _, _)| entry))
                    .map(|entry| entry.to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                let ids = contributors
                    .iter()
                    .map(|recipe| recipe.info.id.as_str())
                    .collect::<Vec<_>>()
                    .join(", ");
                let name = format!("Shared LINKDATA tables (entries {entries}) for {ids}");
                let id = config.shared_id.as_str();
                let mut files = vec![
                    (
                        "mod.lua".to_string(),
                        lua::mod_lua(LuaStyle::Probe, id, None, &hex_parts, &register_on)
                            .into_bytes(),
                    ),
                    (
                        "mod.toml".to_string(),
                        lua::mod_toml(id, &name, &creators.join(", ")).into_bytes(),
                    ),
                ];
                files.extend(hex_files);
                mods.push(ModFiles {
                    id: id.to_string(),
                    files,
                });
            }
        }
    }
    Ok(BuildResult { mods, report })
}

fn recipe_rows<'a>(
    linkdata: &LinkData,
    sorted: &[&'a Recipe],
) -> Result<BTreeMap<&'a str, String>, BuildError> {
    let mut out = BTreeMap::new();
    let mut parsed = Vec::new();
    for recipe in sorted {
        let id = recipe.info.id.as_str();
        if !recipe.row.is_empty() || !recipe.need.is_empty() {
            return Err(BuildError::Recipe {
                id: id.to_string(),
                message: format!("{id}: [[row]] and [[need]] in a recipe are not built yet; ship them in the mod's {} as written", lua::PATCH_FILE),
            });
        }
        if recipe.shared.is_empty() {
            continue;
        }
        if !recipe.shared.costume_add.is_empty() {
            return Err(BuildError::Recipe {
                id: id.to_string(),
                message: format!("{id}: [[shared.costume_add]] is not built as [[row]] patches; build it with --patch"),
            });
        }
        let shared = build_shared(linkdata, &[recipe], &mut Vec::new(), false, &mut Vec::new())?;
        let mut text = format!(
            "[mod]\nid = \"{}\"\nname = \"{}\"\ncreator = \"{}\"\n",
            toml_text(id),
            toml_text(&recipe.info.name),
            toml_text(&recipe.info.creator)
        );
        for (entry, bytes) in shared.entries() {
            let base = linkdata.entry(entry).map_err(recipe_error(id))?;
            text.push_str(
                &rows::diff_toml(entry, &base, &bytes)
                    .map_err(|error| BuildError::Recipe { id: id.to_string(), message: format!("{id}: {error}") })?,
            );
        }
        parsed.push(Recipe::parse(&text).map_err(|error| BuildError::Recipe {
            id: id.to_string(),
            message: format!("{id}: generated rows do not parse: {error}"),
        })?);
        out.insert(id, text);
    }
    let mods: Vec<RowMod> = parsed
        .iter()
        .map(|recipe| RowMod { id: &recipe.info.id, rows: &recipe.row, needs: &recipe.need })
        .collect();
    let applied = rows::apply(linkdata, &mods);
    if let Some((id, reason)) = applied.refused.first() {
        return Err(BuildError::Recipe { id: id.clone(), message: format!("{id}: {reason}") });
    }
    Ok(out)
}

fn toml_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn build_patch(linkdata: &LinkData, sorted: &[&Recipe]) -> Result<BuildResult, BuildError> {
    let Built { report, .. } = build_parts(linkdata, sorted, false, true)?;
    patch_mods(linkdata, sorted, report)
}

fn patch_mods(linkdata: &LinkData, sorted: &[&Recipe], mut report: Vec<String>) -> Result<BuildResult, BuildError> {
    let mut mods = Vec::new();
    for recipe in sorted {
        let id = recipe.info.id.as_str();
        let entries = recipe
            .entries_read()
            .iter()
            .map(|entry| entry.to_string())
            .collect::<Vec<_>>()
            .join(", ");
        report.push(format!("{id}: edits only, reads vanilla entries {entries}"));
        mods.push(ModFiles {
            id: id.to_string(),
            files: vec![
                ("mod.lua".to_string(), lua::patch_lua(id).into_bytes()),
                (
                    "mod.toml".to_string(),
                    lua::mod_toml(id, &recipe.info.name, &recipe.info.creator).into_bytes(),
                ),
                (
                    lua::PATCH_FILE.to_string(),
                    pinned_source(linkdata, recipe)?.into_bytes(),
                ),
            ],
        });
    }
    Ok(BuildResult { mods, report })
}

fn entry_sort_key(name: &str) -> usize {
    name.trim_start_matches("entry")
        .trim_end_matches(".lua")
        .parse()
        .unwrap_or(usize::MAX)
}

fn word_matches(
    matches: &BTreeMap<String, crate::recipe::OneOrMany>,
) -> Result<crate::moveset::Matches, String> {
    let mut out = BTreeMap::new();
    for (name, values) in matches {
        out.insert(word_index(name)?, values.values());
    }
    Ok(out)
}

fn word_values(values: &BTreeMap<String, u32>) -> Result<BTreeMap<usize, u32>, String> {
    let mut out = BTreeMap::new();
    for (name, &value) in values {
        out.insert(word_index(name)?, value);
    }
    Ok(out)
}

fn build_moveset(
    linkdata: &LinkData,
    id: &str,
    spec: &MovesetRecipe,
    report: &mut Vec<String>,
) -> Result<BuiltMoveset, String> {
    let context = |error: String| format!("{id}: moveset entry {}: {error}", spec.entry);
    let mut moveset = Moveset::parse(&linkdata.entry(spec.entry)?).map_err(context)?;
    for copy in &spec.copy_records {
        let source = Moveset::parse(&linkdata.entry(copy.from_entry)?)
            .map_err(|error| format!("{id}: source entry {}: {error}", copy.from_entry))?;
        for line in moveset.copy_records(&source, &copy.keys).map_err(context)? {
            report.push(format!(
                "{id}: entry {} {line} from entry {}",
                spec.entry, copy.from_entry
            ));
        }
    }
    for copy in &spec.copy_move {
        let source_entry = copy.from_entry.unwrap_or(spec.entry);
        let source = Moveset::parse(&linkdata.entry(source_entry)?)
            .map_err(|error| format!("{id}: source entry {source_entry}: {error}"))?;
        let skip = copy
            .skip
            .iter()
            .map(|filter| Ok((filter.section, word_matches(&filter.matches)?)))
            .collect::<Result<Vec<_>, String>>()
            .map_err(context)?;
        let set = copy
            .set
            .iter()
            .map(|set| Ok((set.section, word_matches(&set.matches)?, word_values(&set.set)?)))
            .collect::<Result<Vec<_>, String>>()
            .map_err(context)?;
        let lines = moveset
            .copy_move(&source, copy.from, copy.to, copy.head, &skip, &set)
            .map_err(context)?;
        report.push(format!(
            "{id}: entry {}: move 0x{:x} copied as 0x{:x} from entry {source_entry}: {}",
            spec.entry,
            copy.from,
            copy.to,
            lines.join(", ")
        ));
    }
    for add in &spec.add_record {
        moveset
            .add_record(add.section, &add.words, add.append)
            .map_err(context)?;
        report.push(format!(
            "{id}: entry {} s{}: added {}",
            spec.entry,
            add.section,
            words_text(&add.words)
        ));
    }
    for set in &spec.set {
        let matches = word_matches(&set.matches).map_err(context)?;
        let values = word_values(&set.set).map_err(context)?;
        let changed = moveset
            .set_words(set.section, &matches, &values)
            .map_err(context)?;
        report.push(format!(
            "{id}: entry {} s{}: {} records changed",
            spec.entry,
            set.section,
            changed.len()
        ));
        for (old, new) in changed {
            report.push(format!("    {} -> {}", words_text(&old), words_text(&new)));
        }
    }
    for delete in &spec.delete {
        let matches = word_matches(&delete.matches).map_err(context)?;
        let deleted = moveset
            .delete_records(delete.section, &matches)
            .map_err(context)?;
        report.push(format!(
            "{id}: entry {} s{}: {} records deleted",
            spec.entry,
            delete.section,
            deleted.len()
        ));
        for words in deleted {
            report.push(format!("    {}", words_text(&words)));
        }
    }
    Ok(BuiltMoveset {
        entry: spec.entry,
        lua: moveset.to_lua(spec.entry).map_err(context)?,
        bin: moveset.to_binary(),
    })
}

fn words_text(words: &[u32]) -> String {
    words
        .iter()
        .map(|word| format!("{word:x}"))
        .collect::<Vec<_>>()
        .join(" ")
}

struct Claim {
    value: u8,
    recipe: String,
    what: String,
}

#[derive(Default)]
struct Claims {
    bytes: BTreeMap<usize, Claim>,
    edits: Vec<String>,
    merge: bool,
    notes: Vec<String>,
}

impl Claims {
    fn claim(
        &mut self,
        entry: usize,
        offset: usize,
        bytes: &[u8],
        recipe: &str,
        what: String,
    ) -> Result<(), BuildError> {
        let mut overridden: Vec<(String, String)> = Vec::new();
        for (index, &value) in bytes.iter().enumerate() {
            let at = offset + index;
            if let Some(existing) = self.bytes.get(&at) {
                if existing.value != value && self.merge && existing.recipe != recipe {
                    let earlier = (existing.recipe.clone(), existing.what.clone());
                    if !overridden.contains(&earlier) {
                        overridden.push(earlier);
                    }
                    self.bytes.insert(at, Claim { value, recipe: recipe.to_string(), what: what.clone() });
                    continue;
                }
                if existing.value != value {
                    return Err(BuildError::Conflict {
                        ids: [existing.recipe.clone(), recipe.to_string()],
                        message: format!(
                            "conflict in entry {entry} at byte 0x{at:x}: {} ({}) writes 0x{:02x}, {recipe} ({what}) writes 0x{value:02x}",
                            existing.recipe, existing.what, existing.value
                        ),
                    });
                }
                if self.merge && existing.recipe != recipe {
                    // Same value, later writer: a row patch cannot tell it was the earlier one.
                    self.bytes.insert(
                        at,
                        Claim {
                            value: existing.value,
                            recipe: recipe.to_string(),
                            what: what.clone(),
                        },
                    );
                }
                continue;
            }
            self.bytes.insert(
                at,
                Claim {
                    value,
                    recipe: recipe.to_string(),
                    what: what.clone(),
                },
            );
        }
        for (earlier, earlier_what) in overridden {
            self.notes.push(format!(
                "later wins: {recipe} overrides {earlier} in entry {entry} at byte 0x{offset:x}: {earlier_what} -> {what}"
            ));
        }
        Ok(())
    }

    fn apply(&self, vanilla: &[u8]) -> Option<Vec<u8>> {
        if self.bytes.is_empty() {
            return None;
        }
        let mut out = vanilla.to_vec();
        for (&at, claim) in &self.bytes {
            out[at] = claim.value;
        }
        Some(out)
    }
}

/// The stage-script byte edits of one entry, keyed by block, record kind, record index and byte offset.
#[derive(Default)]
struct ScriptClaims {
    bytes: BTreeMap<(usize, ScriptRecord, usize, usize), Claim>,
    merge: bool,
    notes: Vec<String>,
}

impl ScriptClaims {
    fn claim(
        &mut self,
        entry: usize,
        place: (usize, ScriptRecord, usize),
        offset: usize,
        bytes: &[u8],
        recipe: &str,
        what: String,
    ) -> Result<(), BuildError> {
        let (block, record, index) = place;
        let mut overridden: Vec<(String, String)> = Vec::new();
        for (step, &value) in bytes.iter().enumerate() {
            let at = offset + step;
            let key = (block, record, index, at);
            let existing = self.bytes.get(&key).map(|claim| (claim.value, claim.recipe.clone(), claim.what.clone()));
            match existing {
                Some((earlier_value, _, _)) if earlier_value == value => {}
                Some((earlier_value, earlier, earlier_what)) => {
                    if self.merge && earlier != recipe {
                        if !overridden.iter().any(|(owner, _)| *owner == earlier) {
                            overridden.push((earlier, earlier_what));
                        }
                        self.bytes.insert(key, Claim { value, recipe: recipe.to_string(), what: what.clone() });
                    } else {
                        return Err(BuildError::Conflict {
                            ids: [earlier.clone(), recipe.to_string()],
                            message: format!(
                                "conflict in entry {entry} block {block} {} {index} offset {at}: {earlier} ({earlier_what}) writes 0x{earlier_value:02x}, {recipe} ({what}) writes 0x{value:02x}",
                                record.name()
                            ),
                        });
                    }
                }
                None => {
                    self.bytes.insert(key, Claim { value, recipe: recipe.to_string(), what: what.clone() });
                }
            }
        }
        for (earlier, earlier_what) in overridden {
            self.notes.push(format!(
                "later wins: {recipe} overrides {earlier} in entry {entry} block {block} {} {index} offset {offset}: {earlier_what} -> {what}",
                record.name()
            ));
        }
        Ok(())
    }

    fn apply(&self, script: &mut Script) {
        for (&(block, record, index, at), claim) in &self.bytes {
            script.blocks[block].records_mut(record)[index][at] = claim.value;
        }
    }
}

/// The decoded vanilla stage script of `entry`, read once per build.
fn vanilla_script(linkdata: &LinkData, cache: &mut BTreeMap<usize, Script>, entry: usize) -> Result<Script, String> {
    if let Some(script) = cache.get(&entry) {
        return Ok(script.clone());
    }
    let script = stage_script::decode(&linkdata.entry(entry)?)?;
    cache.insert(entry, script.clone());
    Ok(script)
}

struct BitClaim {
    set: bool,
    recipe: String,
    what: String,
}

#[derive(Default)]
struct BitClaims {
    bits: BTreeMap<(usize, u32), BitClaim>,
    edits: Vec<String>,
    merge: bool,
    notes: Vec<String>,
}

impl BitClaims {
    fn claim(
        &mut self,
        entry: usize,
        word_offset: usize,
        bit: u32,
        set: bool,
        recipe: &str,
        what: &str,
    ) -> Result<(), BuildError> {
        let verb = |set: bool| if set { "sets" } else { "clears" };
        if let Some(existing) = self.bits.get(&(word_offset, bit)) {
            if existing.set != set && self.merge && existing.recipe != recipe {
                self.notes.push(format!(
                    "later wins: {recipe} overrides {} in entry {entry} at byte 0x{word_offset:x} bit {bit}: {} ({}) {} it, {recipe} ({what}) {} it",
                    existing.recipe,
                    existing.recipe,
                    existing.what,
                    verb(existing.set),
                    verb(set)
                ));
                self.bits.insert(
                    (word_offset, bit),
                    BitClaim { set, recipe: recipe.to_string(), what: what.to_string() },
                );
                return Ok(());
            }
            if existing.set != set {
                return Err(BuildError::Conflict {
                    ids: [existing.recipe.clone(), recipe.to_string()],
                    message: format!(
                        "conflict in entry {entry} at byte 0x{word_offset:x} bit {bit}: {} ({}) {} it, {recipe} ({what}) {} it",
                        existing.recipe,
                        existing.what,
                        verb(existing.set),
                        verb(set)
                    ),
                });
            }
            if self.merge && existing.recipe != recipe {
                // Same bit value, later writer: a row patch cannot tell it was the earlier one.
                self.bits.insert(
                    (word_offset, bit),
                    BitClaim {
                        set,
                        recipe: recipe.to_string(),
                        what: what.to_string(),
                    },
                );
            }
            return Ok(());
        }
        self.bits.insert(
            (word_offset, bit),
            BitClaim {
                set,
                recipe: recipe.to_string(),
                what: what.to_string(),
            },
        );
        Ok(())
    }

    fn apply(&self, vanilla: &[u8]) -> Option<Vec<u8>> {
        if self.bits.is_empty() {
            return None;
        }
        let mut out = vanilla.to_vec();
        for (&(at, bit), claim) in &self.bits {
            let word = u32::from_le_bytes(out[at..at + 4].try_into().unwrap());
            let word = if claim.set {
                word | 1 << bit
            } else {
                word & !(1 << bit)
            };
            out[at..at + 4].copy_from_slice(&word.to_le_bytes());
        }
        Some(out)
    }
}

fn bit_list(bits: &[u32]) -> String {
    bits.iter()
        .map(|bit| bit.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

fn build_shared(
    linkdata: &LinkData,
    recipes: &[&Recipe],
    report: &mut Vec<String>,
    merge: bool,
    notes: &mut Vec<String>,
) -> Result<Shared, BuildError> {
    let needs = |test: &dyn Fn(&Recipe) -> bool| recipes.iter().any(|recipe| test(recipe));
    let skills = if needs(&|r| !r.shared.skill_copy.is_empty() || !r.shared.skill_set.is_empty()) {
        Some(linkdata.entry(SKILLS_ENTRY).map_err(BuildError::Other)?)
    } else {
        None
    };
    let growth = if needs(&|r| !r.shared.growth_copy.is_empty() || !r.shared.growth_set.is_empty())
    {
        let bytes = linkdata.entry(GROWTH_ENTRY).map_err(BuildError::Other)?;
        tables::check_growth(&bytes).map_err(BuildError::Other)?;
        Some(bytes)
    } else {
        None
    };
    let skill19 = if needs(&|r| {
        !r.shared.skill_row_set.is_empty() || r.shared.effect_set.iter().any(|set| set.skill.is_some())
    }) {
        let bytes = linkdata.entry(SKILL19_ENTRY).map_err(BuildError::Other)?;
        tables::check_skill19(&bytes).map_err(BuildError::Other)?;
        Some(bytes)
    } else {
        None
    };
    let effects = if needs(&|r| !r.shared.effect_set.is_empty()) {
        let bytes = linkdata.entry(EFFECT_ENTRY).map_err(BuildError::Other)?;
        tables::check_effect(&bytes).map_err(BuildError::Other)?;
        Some(bytes)
    } else {
        None
    };
    let copies_into = |entry: usize| move |r: &Recipe| r.shared.row_copy.iter().any(|c| c.entry == entry);
    let adds_into = |entry: usize| move |r: &Recipe| r.shared.row_add.iter().any(|a| a.entry == entry);
    let hits = if needs(&|r| {
        !r.shared.hit_bits.is_empty() || copies_into(HITS_ENTRY)(r) || adds_into(HITS_ENTRY)(r)
    }) {
        Some(linkdata.entry(HITS_ENTRY).map_err(BuildError::Other)?)
    } else {
        None
    };
    let attacks = if needs(&|r| {
        !r.shared.attack_set.is_empty() || copies_into(ATTACKS_ENTRY)(r) || adds_into(ATTACKS_ENTRY)(r)
    }) {
        Some(linkdata.entry(ATTACKS_ENTRY).map_err(BuildError::Other)?)
    } else {
        None
    };
    let mut linked_vanilla: BTreeMap<usize, Option<Vec<u8>>> = BTreeMap::new();
    for entry in LINKED_ENTRIES {
        let wanted = needs(&|r: &Recipe| {
            r.shared.row_copy.iter().any(|c| {
                c.entry == entry || (c.children && CHILD_ENTRIES.contains(&entry))
            }) || adds_into(entry)(r)
        });
        linked_vanilla.insert(
            entry,
            if wanted { Some(linkdata.entry(entry).map_err(BuildError::Other)?) } else { None },
        );
    }
    let groups = if needs(&|r| !r.shared.form_group.is_empty()) {
        Some(linkdata.entry(FORM_GROUPS_ENTRY).map_err(BuildError::Other)?)
    } else {
        None
    };
    let costumes_vanilla = if needs(&|r| !r.shared.costume_add.is_empty()) {
        let bytes = linkdata.entry(COSTUMES_ENTRY).map_err(BuildError::Other)?;
        tables::check_costumes(&bytes).map_err(BuildError::Other)?;
        Some(bytes)
    } else {
        None
    };
    let mut costume_claims = Claims { merge, ..Claims::default() };
    let mut costumes: Vec<CostumeGrant> = Vec::new();
    let mut costume_lists: BTreeMap<u32, (String, [u16; COSTUME_LIST_LEN])> = BTreeMap::new();
    let mut cells_vanilla: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    for entry in recipes
        .iter()
        .flat_map(|recipe| recipe.shared.cell_set.iter().map(|set| set.entry))
    {
        if !cells_vanilla.contains_key(&entry) {
            cells_vanilla.insert(entry, linkdata.entry(entry).map_err(BuildError::Other)?);
        }
    }
    if needs(&|r| !r.shared.stage_level.is_empty()) {
        cells_vanilla.insert(QUEST_ENTRY, linkdata.entry(QUEST_ENTRY).map_err(BuildError::Other)?);
    }

    let mut skill_claims = Claims { merge, ..Claims::default() };
    let mut growth_claims = Claims { merge, ..Claims::default() };
    let mut skill19_claims = Claims { merge, ..Claims::default() };
    let mut effect_claims = Claims { merge, ..Claims::default() };
    let mut hit_claims = BitClaims { merge, ..BitClaims::default() };
    let mut attack_claims = Claims { merge, ..Claims::default() };
    let mut cell_claims: BTreeMap<usize, Claims> = BTreeMap::new();
    let mut script_cache: BTreeMap<usize, Script> = BTreeMap::new();
    let mut script_claims: BTreeMap<usize, ScriptClaims> = BTreeMap::new();
    let mut script_appends: BTreeMap<usize, Vec<Block>> = BTreeMap::new();
    let mut merged_groups = groups.as_deref().map(FormGroups::parse).transpose().map_err(BuildError::Other)?;
    let mut added_rows: BTreeMap<(usize, u32), (String, Vec<Vec<u8>>)> = BTreeMap::new();
    let mut row_adds: Vec<(String, usize, Vec<u8>)> = Vec::new();

    for recipe in recipes {
        let id = recipe.info.id.as_str();
        let fail = recipe_error(id);
        let shared = &recipe.shared;
        if let Some(skills) = &skills {
            for copy in &shared.skill_copy {
                let keep: Vec<String> = copy.keep.clone().unwrap_or_else(|| {
                    SKILL_COPY_KEEP
                        .iter()
                        .map(|name| name.to_string())
                        .collect()
                });
                let keep: Vec<Field> = keep
                    .iter()
                    .map(|name| find_field(SKILL_FIELDS, name, "entry 0"))
                    .collect::<Result<_, _>>()
                    .map_err(|error| fail(format!("{id}: {error}")))?;
                let src = skill_row_offset(skills, copy.from)
                    .map_err(|error| fail(format!("{id}: {error}")))?;
                let dst =
                    skill_row_offset(skills, copy.to).map_err(|error| fail(format!("{id}: {error}")))?;
                let what = format!("row {} <- row {}", copy.to, copy.from);
                for byte in 0..SKILL_ROW_SIZE {
                    if keep
                        .iter()
                        .any(|field| (field.offset..field.offset + field.width).contains(&byte))
                    {
                        continue;
                    }
                    skill_claims.claim(
                        SKILLS_ENTRY,
                        dst + byte,
                        &skills[src + byte..src + byte + 1],
                        id,
                        what.clone(),
                    )?;
                }
                skill_claims.edits.push(format!("{id}: entry 0 {what}"));
            }
            for set in &shared.skill_set {
                let base =
                    skill_row_offset(skills, set.row).map_err(|error| fail(format!("{id}: {error}")))?;
                for (name, &value) in &set.set {
                    let field = find_field(SKILL_FIELDS, name, "entry 0")
                        .map_err(|error| fail(format!("{id}: {error}")))?;
                    let bytes = uint_bytes(value, field.width)
                        .map_err(|error| fail(format!("{id}: row {} {name}: {error}", set.row)))?;
                    let what = format!("row {} {name} = {value}", set.row);
                    skill_claims.claim(
                        SKILLS_ENTRY,
                        base + field.offset,
                        &bytes,
                        id,
                        what.clone(),
                    )?;
                    skill_claims.edits.push(format!("{id}: entry 0 {what}"));
                }
            }
        }
        if let Some(growth) = &growth {
            let node = |at: NodeRef| {
                find_growth_node(growth, at.map, at.skill_row)
                    .map_err(|error| fail(format!("{id}: {error}")))
            };
            for copy in &shared.growth_copy {
                let names: Vec<String> = copy.fields.clone().unwrap_or_else(|| {
                    GROWTH_COPY_FIELDS
                        .iter()
                        .map(|name| name.to_string())
                        .collect()
                });
                let src = node(copy.from)?;
                let dst = node(copy.to)?;
                let what = format!(
                    "map {} row {} {} <- map {} row {}",
                    copy.to.map,
                    copy.to.skill_row,
                    names.join("+"),
                    copy.from.map,
                    copy.from.skill_row
                );
                for name in &names {
                    let field = find_field(GROWTH_FIELDS, name, "entry 17")
                        .map_err(|error| fail(format!("{id}: {error}")))?;
                    let bytes = &growth[src + field.offset..src + field.offset + field.width];
                    growth_claims.claim(
                        GROWTH_ENTRY,
                        dst + field.offset,
                        bytes,
                        id,
                        what.clone(),
                    )?;
                }
                growth_claims
                    .edits
                    .push(format!("{id}: entry 17 {what} (node {})", node_number(dst)));
            }
            for set in &shared.growth_set {
                let base = node(set.node)?;
                for (name, &value) in &set.set {
                    let field = find_field(GROWTH_FIELDS, name, "entry 17")
                        .map_err(|error| fail(format!("{id}: {error}")))?;
                    let bytes = uint_bytes(value, field.width)
                        .map_err(|error| fail(format!("{id}: {name}: {error}")))?;
                    let what = format!(
                        "map {} row {} {name} = {value}",
                        set.node.map, set.node.skill_row
                    );
                    growth_claims.claim(
                        GROWTH_ENTRY,
                        base + field.offset,
                        &bytes,
                        id,
                        what.clone(),
                    )?;
                    growth_claims.edits.push(format!(
                        "{id}: entry 17 {what} (node {})",
                        node_number(base)
                    ));
                }
            }
        }
        if let Some(skill19) = &skill19 {
            for set in &shared.skill_row_set {
                let base = skill19_row_offset(skill19, set.skill)
                    .map_err(|error| fail(format!("{id}: {error}")))?;
                for (name, &value) in &set.set {
                    let field = find_field(SKILL19_FIELDS, name, "entry 19")
                        .map_err(|error| fail(format!("{id}: {error}")))?;
                    let bytes = uint_bytes(value, field.width).map_err(|error| {
                        fail(format!("{id}: entry 19 skill {} {name}: {error}", set.skill))
                    })?;
                    let what = format!("skill {} {name} = {value}", set.skill);
                    skill19_claims.claim(
                        SKILL19_ENTRY,
                        base + field.offset,
                        &bytes,
                        id,
                        what.clone(),
                    )?;
                    skill19_claims.edits.push(format!("{id}: entry 19 {what}"));
                }
            }
        }
        if let Some(effects) = &effects {
            for set in &shared.effect_set {
                let row = match (set.row, set.skill) {
                    (Some(row), None) => row,
                    (None, Some(skill)) => {
                        let skill19 = skill19.as_deref().ok_or_else(|| {
                            fail(format!(
                                "{id}: entry 50 row for skill {skill}: entry 19 was not read"
                            ))
                        })?;
                        match skill19_effect_row(skill19, skill) {
                            Ok(Some(row)) => row as u32,
                            Ok(None) => {
                                return Err(fail(format!(
                                    "{id}: entry 50: skill {skill} has no effect row; its entry 19 effect word is 0xffff"
                                )))
                            }
                            Err(error) => return Err(fail(format!("{id}: {error}"))),
                        }
                    }
                    (Some(_), Some(_)) => {
                        return Err(fail(format!(
                            "{id}: shared.effect_set takes row or skill, not both"
                        )))
                    }
                    (None, None) => {
                        return Err(fail(format!("{id}: shared.effect_set needs row or skill")))
                    }
                };
                let base = effect_row_offset(effects, row)
                    .map_err(|error| fail(format!("{id}: {error}")))?;
                for (name, &value) in &set.set {
                    let field = find_field(EFFECT_FIELDS, name, "entry 50")
                        .map_err(|error| fail(format!("{id}: {error}")))?;
                    let bytes = uint_bytes(value, field.width).map_err(|error| {
                        fail(format!("{id}: entry 50 row {row} {name}: {error}"))
                    })?;
                    let what = format!("row {row} {name} = {value}");
                    effect_claims.claim(
                        EFFECT_ENTRY,
                        base + field.offset,
                        &bytes,
                        id,
                        what.clone(),
                    )?;
                    effect_claims.edits.push(format!("{id}: entry 50 {what}"));
                }
            }
        }
        if let Some(hits) = &hits {
            for edit in &shared.hit_bits {
                let base =
                    find_hit_row(hits, edit.move_id).map_err(|error| fail(format!("{id}: {error}")))?;
                if edit.word == 0 || edit.word >= HIT_ROW_SIZE / 4 {
                    return Err(fail(format!(
                        "{id}: entry 64 move 0x{:x}: word {} is not 1..{}; word 0 is the move id",
                        edit.move_id,
                        edit.word,
                        HIT_ROW_SIZE / 4 - 1
                    )));
                }
                if edit.set.is_empty() && edit.clear.is_empty() {
                    return Err(fail(format!(
                        "{id}: entry 64 move 0x{:x} word {}: no bits to set or clear",
                        edit.move_id, edit.word
                    )));
                }
                let mut what = format!("move 0x{:x} word {}", edit.move_id, edit.word);
                if !edit.set.is_empty() {
                    what.push_str(&format!(" set {}", bit_list(&edit.set)));
                }
                if !edit.clear.is_empty() {
                    what.push_str(&format!(" clear {}", bit_list(&edit.clear)));
                }
                let at = base + edit.word * 4;
                for (bits, set) in [(&edit.set, true), (&edit.clear, false)] {
                    for &bit in bits {
                        if bit >= 32 {
                            return Err(fail(format!("{id}: entry 64 {what}: bit {bit} is not 0..31")));
                        }
                        if set && edit.clear.contains(&bit) {
                            return Err(fail(format!(
                                "{id}: entry 64 {what}: bit {bit} is both set and cleared"
                            )));
                        }
                        hit_claims.claim(HITS_ENTRY, at, bit, set, id, &what)?;
                    }
                }
                hit_claims.edits.push(format!(
                    "{id}: entry 64 {what} (row {})",
                    (base - tables::HITS_START) / HIT_ROW_SIZE
                ));
            }
        }
        if let Some(attacks) = &attacks {
            for edit in &shared.attack_set {
                let base = find_attack_row(attacks, edit.attack)
                    .map_err(|error| fail(format!("{id}: {error}")))?;
                if edit.set.is_empty() {
                    return Err(fail(format!(
                        "{id}: entry 59 attack 0x{:x}: no words to set",
                        edit.attack
                    )));
                }
                for (name, &value) in &edit.set {
                    let word = word_index(name).map_err(|error| fail(format!("{id}: {error}")))?;
                    if word == 0 || word >= ATTACK_ROW_SIZE / 4 {
                        return Err(fail(format!(
                            "{id}: entry 59 attack 0x{:x}: word {word} is not 1..{}; word 0 is the attack id",
                            edit.attack,
                            ATTACK_ROW_SIZE / 4 - 1
                        )));
                    }
                    let what = format!("attack 0x{:x} w{word} = 0x{value:x}", edit.attack);
                    attack_claims.claim(
                        ATTACKS_ENTRY,
                        base + word * 4,
                        &value.to_le_bytes(),
                        id,
                        what.clone(),
                    )?;
                    attack_claims.edits.push(format!(
                        "{id}: entry 59 {what} (row {})",
                        (base - ATTACKS_START) / ATTACK_ROW_SIZE
                    ));
                }
            }
        }
        for copy in &shared.row_copy {
            if copy.children && copy.entry != ATTACKS_ENTRY {
                return Err(fail(format!(
                    "{id}: entry {} 0x{:x}: children = true is for entry 59 copies",
                    copy.entry, copy.to
                )));
            }
            let mut jobs = vec![(copy.entry, true)];
            if copy.children {
                jobs.extend(CHILD_ENTRIES.iter().map(|&entry| (entry, false)));
            }
            for (entry, main) in jobs {
            let vanilla = match entry {
                ATTACKS_ENTRY => &attacks,
                HITS_ENTRY => &hits,
                other => &linked_vanilla[&other],
            };
            let table = KeyedRows::parse(entry, vanilla.as_deref().unwrap())
                .map_err(|error| fail(format!("{id}: {error}")))?;
            let what = format!("entry {entry} 0x{:x} <- 0x{:x}", copy.to, copy.from);
            let source = table.rows_for(copy.from);
            let grouped = CHILD_ENTRIES.contains(&entry);
            if !main && source.is_empty() {
                continue;
            }
            if source.is_empty() || (!grouped && source.len() != 1) {
                return Err(fail(format!(
                    "{id}: {what}: {} rows for 0x{:x}, expected {}",
                    source.len(),
                    copy.from,
                    if grouped { "at least 1" } else { "1" }
                )));
            }
            if !table.rows_for(copy.to).is_empty() {
                return Err(fail(format!(
                    "{id}: {what}: entry {entry} already has rows for 0x{:x}",
                    copy.to
                )));
            }
            let words = if main {
                word_values(&copy.set).map_err(|error| fail(format!("{id}: {error}")))?
            } else {
                BTreeMap::new()
            };
            for &word in words.keys() {
                if word == 0 || word >= table.row_size / 4 {
                    return Err(fail(format!(
                        "{id}: {what}: word {word} is not 1..{}; word 0 is the key",
                        table.row_size / 4 - 1
                    )));
                }
            }
            let rows: Vec<Vec<u8>> = source
                .into_iter()
                .map(|row| {
                    let mut row = row.clone();
                    row[..4].copy_from_slice(&copy.to.to_le_bytes());
                    for (&word, &value) in &words {
                        row[word * 4..word * 4 + 4].copy_from_slice(&value.to_le_bytes());
                    }
                    row
                })
                .collect();
            match added_rows.get(&(entry, copy.to)) {
                Some((owner, _)) if owner == id => {
                    return Err(fail(format!("{id}: {what}: 0x{:x} is added twice", copy.to)))
                }
                Some((owner, existing)) if *existing != rows => {
                    return Err(BuildError::Conflict {
                        ids: [owner.clone(), id.to_string()],
                        message: format!(
                            "conflict in entry {entry}: {owner} and {id} add different rows for 0x{:x}",
                            copy.to
                        ),
                    })
                }
                Some(_) => report.push(format!("{id}: {what}: same rows as another recipe, merged")),
                None => {
                    report.push(format!("{id}: {what}: +{} rows", rows.len()));
                    added_rows.insert((entry, copy.to), (id.to_string(), rows));
                }
            }
            }
        }
        for add in &shared.row_add {
            let row: Vec<u8> = add.words.iter().flat_map(|word| word.to_le_bytes()).collect();
            let key = KeyedRows::key(&row);
            match row_adds
                .iter()
                .find(|(_, entry, existing)| *entry == add.entry && *existing == row)
            {
                Some((owner, ..)) if owner == id => {
                    return Err(fail(format!(
                        "{id}: entry {} row 0x{key:x} is added twice",
                        add.entry
                    )))
                }
                Some((owner, ..)) => report.push(format!(
                    "{id}: entry {} row 0x{key:x}: same row as {owner}, merged",
                    add.entry
                )),
                None => {
                    report.push(format!("{id}: entry {} row 0x{key:x}: +1 row", add.entry));
                    row_adds.push((id.to_string(), add.entry, row));
                }
            }
        }
        if let Some(merged) = &mut merged_groups {
            for add in &shared.form_group {
                let added = merged
                    .add(add.group, add.actor)
                    .map_err(|error| fail(format!("{id}: {error}")))?;
                report.push(format!(
                    "{id}: entry 67 group {} actor 0x{:x} {}",
                    add.group,
                    add.actor,
                    if added { "added" } else { "already present" }
                ));
            }
        }
        for set in &shared.cell_set {
            let vanilla = &cells_vanilla[&set.entry];
            let at = cell_offset(set.entry, vanilla, set.row, set.field, set.width)
                .map_err(|error| fail(format!("{id}: {error}")))?;
            let bytes = uint_bytes(set.value, set.width).map_err(|error| {
                fail(format!(
                    "{id}: entry {} row {} field 0x{:x}: {error}",
                    set.entry, set.row, set.field
                ))
            })?;
            let what = format!(
                "row {} field 0x{:x} width {} = {}",
                set.row, set.field, set.width, set.value
            );
            let claims = cell_claims.entry(set.entry).or_insert_with(|| Claims { merge, ..Claims::default() });
            claims.claim(set.entry, at, &bytes, id, what.clone())?;
            claims
                .edits
                .push(format!("{id}: entry {} {what}", set.entry));
        }
        for set in &shared.stage_level {
            let level = recipe.value(&set.level).map_err(|error| fail(format!("{id}: {error}")))?;
            if !(1..=tables::MAX_STAGE_LEVEL).contains(&level) {
                return Err(fail(format!(
                    "{id}: stage_level level {level} is not from 1 to {}",
                    tables::MAX_STAGE_LEVEL
                )));
            }
            let row = (level - 1) as u16;
            let difficulties = set.difficulty_set();
            let (offsets, pages) = stage_level_offsets(
                &cells_vanilla[&QUEST_ENTRY],
                &set.mission_set(),
                set.page_set().as_ref(),
                &difficulties,
            )
            .map_err(|error| fail(format!("{id}: {error}")))?;
            let what = format!(
                "stage level {level} (row {row}): {} missions, {pages} pages, {}",
                set.mission_set().len(),
                if difficulties.len() == tables::DIFFICULTIES {
                    "4 difficulties".to_string()
                } else {
                    format!("difficulties {:?}", difficulties.iter().collect::<Vec<_>>())
                }
            );
            let claims = cell_claims.entry(QUEST_ENTRY).or_insert_with(|| Claims { merge, ..Claims::default() });
            for at in offsets {
                claims.claim(QUEST_ENTRY, at, &row.to_le_bytes(), id, what.clone())?;
            }
            claims.edits.push(format!("{id}: entry {QUEST_ENTRY} {what}"));
        }
        for block in &shared.script_block {
            let label = format!("shared.script_block entry {} key {}", block.entry, block.key);
            vanilla_script(linkdata, &mut script_cache, block.entry)
                .map_err(|error| fail(format!("{id}: {label}: {error}")))?;
            let appended = stage_script::block_from_text(block.parent, block.key, block.flags, &block.conditions, &block.effects)
                .map_err(|error| fail(format!("{id}: {label}: {error}")))?;
            report.push(format!(
                "{id}: entry {} +1 block key {} ({} conditions, {} effects)",
                block.entry,
                block.key,
                appended.conditions.len(),
                appended.effects.len()
            ));
            script_appends.entry(block.entry).or_default().push(appended);
        }
        for set in &shared.script_set {
            let label = format!(
                "shared.script_set entry {} block {} {} {}",
                set.entry,
                set.block,
                set.record.name(),
                set.index
            );
            let vanilla = vanilla_script(linkdata, &mut script_cache, set.entry)
                .map_err(|error| fail(format!("{id}: {label}: {error}")))?;
            let Some(block) = vanilla.blocks.get(set.block) else {
                return Err(fail(format!(
                    "{id}: {label}: block {} is out of range; the vanilla entry has {} blocks",
                    set.block,
                    vanilla.blocks.len()
                )));
            };
            let records = block.records(set.record);
            let Some(record) = records.get(set.index) else {
                return Err(fail(format!(
                    "{id}: {label}: index {} is out of range; the block has {} {}s",
                    set.index,
                    records.len(),
                    set.record.name()
                )));
            };
            let found = stage_script::field(record, set.offset, set.width);
            if found != set.from {
                return Err(fail(format!(
                    "{id}: {label} offset {}: the vanilla value is 0x{found:x}, from is 0x{:x}",
                    set.offset, set.from
                )));
            }
            let bytes = uint_bytes(set.value, set.width)
                .map_err(|error| fail(format!("{id}: {label}: {error}")))?;
            let what = format!(
                "block {} {} {} offset {} width {} = {}",
                set.block,
                set.record.name(),
                set.index,
                set.offset,
                set.width,
                set.value
            );
            let claims = script_claims
                .entry(set.entry)
                .or_insert_with(|| ScriptClaims { merge, ..ScriptClaims::default() });
            claims.claim(set.entry, (set.block, set.record, set.index), set.offset, &bytes, id, what.clone())?;
            report.push(format!("{id}: entry {} {what}", set.entry));
        }
        if let Some(vanilla) = &costumes_vanilla {
            build_costumes(vanilla, recipe, &mut costume_claims, &mut costume_lists, &mut costumes, report)?;
        }
    }
    report.extend(skill_claims.edits.iter().cloned());
    report.extend(growth_claims.edits.iter().cloned());
    report.extend(skill19_claims.edits.iter().cloned());
    report.extend(effect_claims.edits.iter().cloned());
    report.extend(hit_claims.edits.iter().cloned());
    report.extend(attack_claims.edits.iter().cloned());
    report.extend(cell_claims.values().flat_map(|claims| claims.edits.iter().cloned()));
    report.extend(costume_claims.edits.iter().cloned());
    for claims in [&skill_claims, &growth_claims, &skill19_claims, &effect_claims, &attack_claims, &costume_claims]
        .into_iter()
        .chain(cell_claims.values())
    {
        notes.extend(claims.notes.iter().cloned());
    }
    for claims in script_claims.values() {
        notes.extend(claims.notes.iter().cloned());
    }
    notes.extend(hit_claims.notes.iter().cloned());
    let entry3 = costumes_vanilla
        .as_deref()
        .and_then(|vanilla| costume_claims.apply(vanilla));

    let mut cells: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    for (&entry, claims) in &cell_claims {
        if let Some(bytes) = claims.apply(&cells_vanilla[&entry]) {
            cells.insert(entry, bytes);
        }
    }

    let mut scripts: BTreeMap<usize, Vec<u8>> = BTreeMap::new();
    let script_entries: BTreeSet<usize> = script_claims.keys().chain(script_appends.keys()).copied().collect();
    for entry in script_entries {
        let mut script = vanilla_script(linkdata, &mut script_cache, entry).map_err(BuildError::Other)?;
        if let Some(claims) = script_claims.get(&entry) {
            claims.apply(&mut script);
        }
        if let Some(blocks) = script_appends.remove(&entry) {
            script.blocks.extend(blocks);
        }
        scripts.insert(entry, stage_script::encode(&script));
    }

    let entry0 = skills
        .as_deref()
        .and_then(|vanilla| skill_claims.apply(vanilla));
    let entry17 = growth
        .as_deref()
        .and_then(|vanilla| growth_claims.apply(vanilla));
    let entry19 = skill19
        .as_deref()
        .and_then(|vanilla| skill19_claims.apply(vanilla));
    let entry50 = effects
        .as_deref()
        .and_then(|vanilla| effect_claims.apply(vanilla));
    let entry59 = attacks
        .as_deref()
        .and_then(|vanilla| attack_claims.apply(vanilla));
    let entry64 = hits
        .as_deref()
        .and_then(|vanilla| hit_claims.apply(vanilla));
    let mut added_children: BTreeSet<(usize, u32)> = added_rows.keys().copied().collect();
    added_children.extend(
        row_adds
            .iter()
            .map(|(_, entry, row)| (*entry, KeyedRows::key(row))),
    );
    let added_attacks: BTreeSet<u32> = added_children
        .iter()
        .filter(|(entry, _)| *entry == ATTACKS_ENTRY)
        .map(|(_, key)| *key)
        .collect();
    for &(entry, to) in &added_children {
        if CHILD_ENTRIES.contains(&entry) && !added_attacks.contains(&to) {
            let in_vanilla = KeyedRows::parse(ATTACKS_ENTRY, &linkdata.entry(ATTACKS_ENTRY).map_err(BuildError::Other)?)
                .map(|table| !table.rows_for(to).is_empty())
                .unwrap_or(false);
            if !in_vanilla {
                report.push(format!(
                    "warning: entry {entry} rows for 0x{to:x} have no entry 59 row; the game reads entries 60-62 per entry 59 row (0x1415e0220)"
                ));
            }
        }
    }
    let mut grow = |entry: usize, claimed: Option<Vec<u8>>, vanilla: &Option<Vec<u8>>| -> Result<Option<Vec<u8>>, BuildError> {
        let mut adds = added_rows
            .iter()
            .filter(|((table, _), _)| *table == entry)
            .peekable();
        let whole: Vec<&(String, usize, Vec<u8>)> = row_adds
            .iter()
            .filter(|(_, table, _)| *table == entry)
            .collect();
        if adds.peek().is_none() && whole.is_empty() {
            return Ok(claimed);
        }
        let base = claimed.unwrap_or_else(|| vanilla.clone().unwrap());
        let mut table = KeyedRows::parse(entry, &base).map_err(BuildError::Other)?;
        let before = table.rows.len();
        let mut seen: Vec<(&str, u32)> = Vec::new();
        let collide = |seen: &Vec<(&str, u32)>, owner: &str, key: u32, error: String| {
            match seen.iter().find(|(other, at)| *at == key && *other != owner) {
                Some((other, _)) => {
                    let (earlier, later) = if *other < owner { (*other, owner) } else { (owner, *other) };
                    BuildError::Conflict {
                        ids: [earlier.to_string(), later.to_string()],
                        message: format!(
                            "conflict in entry {entry}: {earlier} and {later} add different rows for 0x{key:x}: {error}; {earlier} stays applied"
                        ),
                    }
                }
                None => recipe_error(owner)(error),
            }
        };
        for ((_, key), (owner, rows)) in adds {
            table.insert(rows.clone()).map_err(|error| collide(&seen, owner, *key, error))?;
            seen.push((owner, *key));
        }
        for (owner, _, row) in whole {
            let key = KeyedRows::key(row);
            table.add_row(row.clone()).map_err(|error| collide(&seen, owner, key, error))?;
            seen.push((owner, key));
        }
        report.push(format!("entry {entry}: {before} -> {} rows", table.rows.len()));
        Ok(Some(table.to_bytes()))
    };
    let entry59 = grow(ATTACKS_ENTRY, entry59, &attacks)?;
    let mut linked = BTreeMap::new();
    for (&entry, vanilla) in &linked_vanilla {
        if let Some(bytes) = grow(entry, None, vanilla)? {
            linked.insert(entry, bytes);
        }
    }
    let entry64 = grow(HITS_ENTRY, entry64, &hits)?;
    let entry67 = merged_groups.map(|merged| merged.to_bytes());
    for (entry, new, old) in [
        (0, &entry0, &skills),
        (17, &entry17, &growth),
        (19, &entry19, &skill19),
        (50, &entry50, &effects),
        (59, &entry59, &attacks),
        (64, &entry64, &hits),
    ] {
        if let (Some(new), Some(old)) = (new, old) {
            if new.len() != old.len() {
                continue;
            }
            let differ = old.iter().zip(new).filter(|(a, b)| a != b).count();
            report.push(format!(
                "entry {entry}: {} bytes, {differ} differ from vanilla",
                new.len()
            ));
        }
    }
    if let (Some(new), Some(old)) = (&entry67, &groups) {
        report.push(format!("entry 67: {} -> {} bytes", old.len(), new.len()));
    }
    for (&entry, old) in &cells_vanilla {
        if let Some(new) = cells.get(&entry) {
            if new.len() == old.len() {
                let differ = old.iter().zip(new).filter(|(a, b)| a != b).count();
                report.push(format!(
                    "entry {entry}: {} bytes, {differ} differ from vanilla",
                    new.len()
                ));
            }
        }
    }
    let mut claims: BTreeMap<usize, BTreeMap<usize, rows::SharedByte>> = BTreeMap::new();
    let mut add = |entry: usize, at: usize, value: u8, recipe: &str, what: &str| {
        claims.entry(entry).or_default().insert(
            at,
            rows::SharedByte {
                value,
                owner: recipe.to_string(),
                what: what.to_string(),
            },
        );
    };
    for (entry, table) in [
        (SKILLS_ENTRY, &skill_claims),
        (GROWTH_ENTRY, &growth_claims),
        (SKILL19_ENTRY, &skill19_claims),
        (EFFECT_ENTRY, &effect_claims),
        (ATTACKS_ENTRY, &attack_claims),
        (COSTUMES_ENTRY, &costume_claims),
    ] {
        for (&at, claim) in &table.bytes {
            add(entry, at, claim.value, &claim.recipe, &claim.what);
        }
    }
    for (&entry, table) in &cell_claims {
        for (&at, claim) in &table.bytes {
            add(entry, at, claim.value, &claim.recipe, &claim.what);
        }
    }
    if let Some(bytes) = &hits {
        for (&(at, bit), claim) in &hit_claims.bits {
            let offset = at + (bit / 8) as usize;
            if let Some(&value) = bytes.get(offset) {
                add(HITS_ENTRY, offset, value, &claim.recipe, &claim.what);
            }
        }
    }
    // `grow` adds rows to 59 and 64, which moves the rows these claims name.
    if let (Some(old), Some(new)) = (&attacks, &entry59) {
        remap_claims(
            claims.entry(ATTACKS_ENTRY).or_default(),
            old,
            new,
            ATTACKS_START,
            ATTACK_ROW_SIZE,
        );
    }
    if let (Some(old), Some(new)) = (&hits, &entry64) {
        remap_claims(
            claims.entry(HITS_ENTRY).or_default(),
            old,
            new,
            tables::HITS_START,
            HIT_ROW_SIZE,
        );
    }
    Ok(Shared {
        entry67,
        entry0,
        entry17,
        entry19,
        entry50,
        entry59,
        linked,
        entry64,
        cells,
        scripts,
        entry3,
        costumes,
        claims,
    })
}

/// Rewrites claim offsets from the vanilla rows to the rows `grow` produced, by row key.
fn remap_claims(
    claims: &mut BTreeMap<usize, rows::SharedByte>,
    old: &[u8],
    new: &[u8],
    start: usize,
    row_size: usize,
) {
    let index = |bytes: &[u8]| -> BTreeMap<u32, usize> {
        let rows = bytes.len().saturating_sub(start) / row_size;
        (0..rows)
            .filter_map(|row| {
                read_u32(bytes, start + row * row_size)
                    .ok()
                    .map(|key| (key, row))
            })
            .collect()
    };
    let before = index(old);
    let after = index(new);
    let mut moved = BTreeMap::new();
    for (&at, claim) in claims.iter() {
        let row = at.saturating_sub(start) / row_size;
        let key = before.iter().find(|(_, &found)| found == row).map(|(key, _)| *key);
        let Some(at_new) = key
            .and_then(|key| after.get(&key).copied())
            .map(|row| start + row * row_size + (at - start) % row_size)
        else {
            continue;
        };
        moved.insert(at_new, claim.clone());
    }
    *claims = moved;
}

fn build_costumes(
    vanilla: &[u8],
    recipe: &Recipe,
    claims: &mut Claims,
    lists: &mut BTreeMap<u32, (String, [u16; COSTUME_LIST_LEN])>,
    grants: &mut Vec<CostumeGrant>,
    report: &mut Vec<String>,
) -> Result<(), BuildError> {
    let id = recipe.info.id.as_str();
    let fail = recipe_error(id);
    let adds = &recipe.shared.costume_add;
    if adds.is_empty() {
        return Ok(());
    }
    let mut rows: BTreeMap<u32, (CostumeRow, CostumeRow)> = BTreeMap::new();
    let mut flags: BTreeMap<u32, u8> = BTreeMap::new();
    let mut fields: BTreeMap<(u32, usize), (&str, u16)> = BTreeMap::new();
    for add in adds {
        let actor = add.actor;
        if !rows.contains_key(&actor) {
            let row = CostumeRow::read(vanilla, actor).map_err(|error| fail(format!("{id}: {error}")))?;
            if row.category > MAX_CATEGORY {
                return Err(fail(format!(
                    "{id}: costume_add actor {actor}: its category {} is above 0x{MAX_CATEGORY:x}, so the game never unlocks a slot for it",
                    row.category
                )));
            }
            if usize::from(row.count) > row.filled() {
                return Err(fail(format!(
                    "{id}: costume_add actor {actor}: its count {} is more than its {} filled list positions; the count is the next row's +0x04, so it is not rewritten",
                    row.count,
                    row.filled()
                )));
            }
            let category_flags =
                category_flags(vanilla, row.category).map_err(|error| fail(format!("{id}: {error}")))?;
            if row.prompt_off != 0 || category_flags & 1 == 0 {
                report.push(format!(
                    "warning: {id}: entry 3 actor {actor} is skipped by the costume prompt (row +0x3c {}, category {} flags 0x{category_flags:x}); the costume is listed but the prompt may not offer it",
                    row.prompt_off, row.category
                ));
            }
            rows.insert(actor, (row.clone(), row));
        }
        let (_, row) = rows.get_mut(&actor).unwrap();
        let listed = row
            .list
            .iter()
            .position(|&value| u32::from(value) == add.variant);
        let slot = match add.slot {
            Some(slot) => {
                if row.list[slot] != 0xffff {
                    return Err(fail(format!(
                        "{id}: costume_add actor {actor} slot {slot} already holds variant {}; costume_add only fills empty positions",
                        row.list[slot]
                    )));
                }
                slot
            }
            None => {
                if let Some(at) = listed {
                    return Err(fail(format!(
                        "{id}: costume_add actor {actor} already lists variant {} at slot {at}; a second copy needs an explicit slot",
                        add.variant
                    )));
                }
                let Some(slot) = row.list.iter().position(|&value| value == 0xffff) else {
                    return Err(fail(format!(
                        "{id}: costume_add actor {actor}: the list's {COSTUME_LIST_LEN} positions are full"
                    )));
                };
                if slot >= COSTUME_MENU_SLOTS {
                    return Err(fail(format!(
                        "{id}: costume_add actor {actor} variant {}: the first empty slot is {slot}, and the costume menu shows slots 0 to {} only",
                        add.variant,
                        COSTUME_MENU_SLOTS - 1
                    )));
                }
                slot
            }
        };
        row.list[slot] = add.variant as u16;
        row.count = row.filled() as u16;
        let old = match flags.get(&add.variant) {
            Some(&old) => old,
            None => variant_flags(vanilla, add.variant).map_err(|error| fail(format!("{id}: {error}")))?,
        };
        flags.insert(add.variant, old | add.flags);
        for (name, at, value) in add.record_fields() {
            if let Some(&(_, set)) = fields.get(&(add.variant, at)) {
                if set != value {
                    return Err(fail(format!(
                        "{id}: costume_add variant {} {name} is set to {set} and to {value}",
                        add.variant
                    )));
                }
            }
            fields.insert((add.variant, at), (name, value));
        }
        let mut line = format!(
            "entry 3 actor {actor} variant {} slot {slot} flags 0x{:02x} count {}",
            add.variant, add.flags, row.count
        );
        for (name, _, value) in add.record_fields() {
            line.push_str(&format!(" {name} {value}"));
        }
        if let Some(at) = listed {
            line.push_str(&format!(", already at slot {at}"));
        }
        report.push(format!("{id}: {line}"));
        grants.push(CostumeGrant {
            recipe: id.to_string(),
            actor,
            category: row.category,
            slot,
            line,
        });
    }
    for (actor, (before, after)) in &rows {
        match lists.get(actor) {
            Some((other, list)) if *list != after.list => {
                return Err(BuildError::Conflict {
                    ids: [other.clone(), id.to_string()],
                    message: format!(
                        "conflict in entry 3 actor {actor}: {other} and {id} leave its costume list different; one count cannot cover both"
                    ),
                })
            }
            Some(_) => {}
            None => {
                lists.insert(*actor, (id.to_string(), after.list));
            }
        }
        for slot in 0..COSTUME_LIST_LEN {
            if before.list[slot] != after.list[slot] {
                claims.claim(
                    COSTUMES_ENTRY,
                    costume_list_offset(*actor, slot),
                    &after.list[slot].to_le_bytes(),
                    id,
                    format!("actor {actor} slot {slot} = variant {}", after.list[slot]),
                )?;
            }
        }
        claims.claim(
            COSTUMES_ENTRY,
            costume_count_offset(*actor),
            &after.count.to_le_bytes(),
            id,
            format!("actor {actor} count = {}", after.count),
        )?;
    }
    for (&(variant, at), &(name, value)) in &fields {
        claims.claim(
            COSTUMES_ENTRY,
            tables::variant_field_offset(variant, at),
            &value.to_le_bytes(),
            id,
            format!("variant {variant} {name} = {value}"),
        )?;
    }
    for (&variant, &value) in &flags {
        claims.claim(
            COSTUMES_ENTRY,
            variant_flags_offset(variant),
            &[value],
            id,
            format!("variant {variant} flags = 0x{value:02x}"),
        )?;
    }
    Ok(())
}

fn node_number(offset: usize) -> usize {
    (offset - GROWTH_NODES_START) / GROWTH_NODE_SIZE
}
