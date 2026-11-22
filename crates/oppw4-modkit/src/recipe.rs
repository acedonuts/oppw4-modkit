use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde::Deserialize;

use crate::rows::{Need, RowPatch};

use crate::tables::{
    cell_layout, cell_in_row, character_actor, keyed_row_size, ATTACKS_ENTRY, CHILD_ENTRIES,
    COSTUMES_ENTRY, COSTUME_LIST_LEN, COSTUME_MENU_SLOTS, EFFECT_ENTRY, EFFECT_ROWS,
    FORM_GROUPS_ENTRY, GROWTH_ENTRY, HITS_ENTRY, MAX_ACTOR, MAX_STAGE_LEVEL, MISSION_COUNT,
    PAGE_COUNT, QUEST_ENTRY, SKILL19_ENTRY, SKILL19_ROWS, SKILLS_ENTRY, VARIANT_COUNT,
    VARIANT_EXISTS, VARIANT_OFFERED,
};

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Recipe {
    #[serde(rename = "mod")]
    pub info: ModInfo,
    pub moveset: Option<MovesetRecipe>,
    /// More moveset entries changed by the same recipe.
    #[serde(default)]
    pub extra_moveset: Vec<MovesetRecipe>,
    #[serde(default)]
    pub shared: SharedRecipe,
    /// CRC32 of each vanilla entry the recipe reads, keyed by entry number.
    #[serde(default)]
    pub vanilla: BTreeMap<String, u32>,
    /// Row patches on the shared tables.
    #[serde(default)]
    pub row: Vec<RowPatch>,
    /// Base rows the mod reads but does not write.
    #[serde(default)]
    pub need: Vec<Need>,
    /// Values the user sets in the mod's settings file; read at boot.
    #[serde(default)]
    pub setting: Vec<Setting>,
    /// Each setting's current value: its default until `apply_settings` reads the file.
    /// A true/false setting is held as 1 or 0.
    #[serde(skip)]
    pub settings: BTreeMap<String, i64>,
    #[serde(skip)]
    pub source: String,
}

/// The settings file of a mod, next to its edits file.
pub const SETTINGS_FILE: &str = "settings.toml";

/// One `[[setting]]`: an integer from `min` to `max`, or true/false when `default` is a bool
/// (no `min` or `max` then).
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Setting {
    pub name: String,
    /// One line for the settings file.
    #[serde(default)]
    pub label: String,
    pub default: SettingDefault,
    pub min: Option<i64>,
    pub max: Option<i64>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(untagged)]
pub enum SettingDefault {
    Bool(bool),
    Int(i64),
}

impl Setting {
    pub fn is_bool(&self) -> bool {
        matches!(self.default, SettingDefault::Bool(_))
    }

    fn default_value(&self) -> i64 {
        match self.default {
            SettingDefault::Bool(on) => on as i64,
            SettingDefault::Int(number) => number,
        }
    }

    fn check(&self, value: &toml::Value) -> Result<i64, String> {
        let name = &self.name;
        if self.is_bool() {
            return value.as_bool().map(|on| on as i64).ok_or_else(|| format!("{name} = {value} is not true or false"));
        }
        let (min, max) = self.range();
        match value.as_integer() {
            Some(number) if (min..=max).contains(&number) => Ok(number),
            _ => Err(format!("{name} = {value} is not a whole number from {min} to {max}")),
        }
    }

    fn range(&self) -> (i64, i64) {
        if self.is_bool() {
            (0, 1)
        } else {
            (self.min.unwrap_or(i64::MIN), self.max.unwrap_or(i64::MAX))
        }
    }
}

/// A number written in the recipe, or `{ setting = "name" }` for a setting's value.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Fixed(i64),
    Setting(SettingRef),
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SettingRef {
    pub setting: String,
}

impl Value {
    fn setting(&self) -> Option<&str> {
        match self {
            Self::Fixed(_) => None,
            Self::Setting(by) => Some(&by.setting),
        }
    }
}

/// `true`, `false`, or `{ setting = "name" }` for a true/false setting's value.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Flag {
    Fixed(bool),
    Setting(SettingRef),
}

impl Flag {
    fn setting(&self) -> Option<&str> {
        match self {
            Self::Fixed(_) => None,
            Self::Setting(by) => Some(&by.setting),
        }
    }
}

/// `"all"` or a list of numbers.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum Select {
    Word(String),
    List(Vec<u32>),
}

impl Default for Select {
    fn default() -> Self {
        Self::List(Vec::new())
    }
}

impl Select {
    pub fn is_all(&self) -> bool {
        matches!(self, Self::Word(_))
    }

    fn is_empty(&self) -> bool {
        matches!(self, Self::List(list) if list.is_empty())
    }
}

/// Entry 6: set the enemy level of missions and pages on all four difficulties.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageLevel {
    /// `"all"` or mission ids.
    #[serde(default)]
    pub missions: Select,
    /// Missions left alone with `missions = "all"`.
    #[serde(default)]
    pub skip: Vec<u32>,
    /// `"all"` (every page a mission uses) or page numbers.
    #[serde(default)]
    pub pages: Select,
    /// Shown level, 1 to 30; the row written is one less.
    pub level: Value,
    /// When true, a row whose vanilla value is above `level - 1` keeps its vanilla value.
    #[serde(default)]
    pub keep_higher: Option<Flag>,
}

impl StageLevel {
    pub fn mission_set(&self) -> BTreeSet<u32> {
        match &self.missions {
            Select::Word(_) => (0..MISSION_COUNT).filter(|mission| !self.skip.contains(mission)).collect(),
            Select::List(list) => list.iter().copied().collect(),
        }
    }

    /// `None` for every page a mission uses.
    pub fn page_set(&self) -> Option<BTreeSet<u32>> {
        match &self.pages {
            Select::Word(_) => None,
            Select::List(list) => Some(list.iter().copied().collect()),
        }
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ModInfo {
    pub id: String,
    pub name: String,
    pub creator: String,
    #[serde(default)]
    pub lua: LuaStyle,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum LuaStyle {
    #[default]
    Direct,
    Probe,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct MovesetRecipe {
    pub entry: usize,
    #[serde(default)]
    pub register_on: Vec<String>,
    #[serde(default)]
    pub copy_records: Vec<CopyRecords>,
    #[serde(default)]
    pub copy_move: Vec<CopyMove>,
    #[serde(default)]
    pub add_record: Vec<AddRecord>,
    #[serde(default)]
    pub set: Vec<SetWords>,
}

impl MovesetRecipe {
    /// Entries this moveset reads: itself and every copy source.
    pub fn sources(&self) -> BTreeSet<usize> {
        let mut entries = BTreeSet::from([self.entry]);
        entries.extend(self.copy_records.iter().map(|copy| copy.from_entry));
        entries.extend(self.copy_move.iter().filter_map(|copy| copy.from_entry));
        entries
    }
}

/// Copy every record of move `from` under the new move id `to`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyMove {
    pub from: u32,
    pub to: u32,
    /// Source moveset; the moveset being built when left out.
    pub from_entry: Option<usize>,
    /// Also rewrite section 1 word 13 (the head move id) where it is `from`.
    #[serde(default)]
    pub head: bool,
    /// Copied records to leave out.
    #[serde(default)]
    pub skip: Vec<RecordFilter>,
    /// Word changes on the copied records only.
    #[serde(default)]
    pub set: Vec<SetWords>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordFilter {
    pub section: usize,
    #[serde(rename = "where")]
    pub matches: BTreeMap<String, OneOrMany>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AddRecord {
    pub section: usize,
    pub words: Vec<u32>,
    #[serde(default)]
    pub append: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyRecords {
    pub from_entry: usize,
    pub keys: Vec<u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWords {
    pub section: usize,
    #[serde(rename = "where")]
    pub matches: BTreeMap<String, OneOrMany>,
    pub set: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum OneOrMany {
    One(u32),
    Many(Vec<u32>),
}

impl OneOrMany {
    pub fn values(&self) -> Vec<u32> {
        match self {
            Self::One(value) => vec![*value],
            Self::Many(values) => values.clone(),
        }
    }
}

#[derive(Clone, Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SharedRecipe {
    #[serde(default)]
    pub register_on: Vec<String>,
    #[serde(default)]
    pub form_group: Vec<FormGroupAdd>,
    #[serde(default)]
    pub skill_copy: Vec<SkillCopy>,
    #[serde(default)]
    pub skill_set: Vec<SkillSet>,
    #[serde(default)]
    pub growth_copy: Vec<GrowthCopy>,
    #[serde(default)]
    pub growth_set: Vec<GrowthSet>,
    #[serde(default)]
    pub skill_row_set: Vec<SkillRowSet>,
    #[serde(default)]
    pub effect_set: Vec<EffectSet>,
    #[serde(default)]
    pub hit_bits: Vec<HitBits>,
    #[serde(default)]
    pub attack_set: Vec<AttackSet>,
    #[serde(default)]
    pub row_copy: Vec<RowCopy>,
    #[serde(default)]
    pub row_add: Vec<RowAdd>,
    #[serde(default)]
    pub cell_set: Vec<CellSet>,
    #[serde(default)]
    pub costume_add: Vec<CostumeAdd>,
    #[serde(default)]
    pub stage_level: Vec<StageLevel>,
}

impl SharedRecipe {
    pub fn is_empty(&self) -> bool {
        self.form_group.is_empty()
            && self.skill_copy.is_empty()
            && self.skill_set.is_empty()
            && self.growth_copy.is_empty()
            && self.growth_set.is_empty()
            && self.skill_row_set.is_empty()
            && self.effect_set.is_empty()
            && self.hit_bits.is_empty()
            && self.attack_set.is_empty()
            && self.row_copy.is_empty()
            && self.row_add.is_empty()
            && self.cell_set.is_empty()
            && self.costume_add.is_empty()
            && self.stage_level.is_empty()
    }

    /// Edits that a character's Lua registration carries; entry 6 is not one.
    fn needs_register_on(&self) -> bool {
        !Self { stage_level: Vec::new(), ..self.clone() }.is_empty()
    }
}

/// Entries 59 to 64: add rows keyed `to`, copied from the vanilla rows keyed `from`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowCopy {
    pub entry: usize,
    pub from: u32,
    pub to: u32,
    #[serde(default)]
    pub set: BTreeMap<String, u32>,
    /// Entry 59 only: also copy the attack's rows in entries 60, 61 and 62 under `to`.
    #[serde(default)]
    pub children: bool,
}

/// Entries 59 to 64: add one whole row written in the recipe.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowAdd {
    pub entry: usize,
    pub words: Vec<u32>,
}

/// A fixed-row table: set one value at a byte offset in one row.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellSet {
    pub entry: usize,
    pub row: u32,
    /// Byte offset in the row.
    pub field: usize,
    pub width: usize,
    pub value: u32,
}

/// Entry 3: put `variant` in `actor`'s costume list and OR `flags` into the variant's record.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CostumeAdd {
    pub actor: u32,
    /// A guard only: refused when the character map names another actor.
    #[serde(default)]
    pub character: Option<String>,
    pub variant: u32,
    /// The list position; the first empty one when left out.
    #[serde(default)]
    pub slot: Option<usize>,
    #[serde(default = "default_costume_flags")]
    pub flags: u8,
    /// Optional `u16` writes into the variant's record.
    #[serde(default)]
    pub rec02: Option<u16>,
    #[serde(default)]
    pub rec04: Option<u16>,
    #[serde(default)]
    pub preview: Option<u16>,
    #[serde(default)]
    pub rec08: Option<u16>,
}

impl CostumeAdd {
    /// The record fields this block sets, as `(name, offset in the record, value)`.
    pub fn record_fields(&self) -> Vec<(&'static str, usize, u16)> {
        [self.rec02, self.rec04, self.preview, self.rec08]
            .into_iter()
            .zip(crate::tables::VARIANT_U16_FIELDS)
            .filter_map(|(value, (name, at))| value.map(|value| (name, at, value)))
            .collect()
    }
}

fn default_costume_flags() -> u8 {
    VARIANT_EXISTS | VARIANT_OFFERED
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct FormGroupAdd {
    pub group: u32,
    pub actor: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillCopy {
    pub from: usize,
    pub to: usize,
    pub keep: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillSet {
    pub row: usize,
    pub set: BTreeMap<String, u32>,
}

#[derive(Clone, Copy, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct NodeRef {
    pub map: u32,
    pub skill_row: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrowthCopy {
    pub from: NodeRef,
    pub to: NodeRef,
    pub fields: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrowthSet {
    pub node: NodeRef,
    pub set: BTreeMap<String, u32>,
}

/// Entry 19: set named fields of one skill's row.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillRowSet {
    pub skill: u32,
    pub set: BTreeMap<String, u32>,
}

/// Entry 50: set named cells of one effect row.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSet {
    #[serde(default)]
    pub row: Option<u32>,
    #[serde(default)]
    pub skill: Option<u32>,
    pub set: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitBits {
    #[serde(rename = "move")]
    pub move_id: u32,
    pub word: usize,
    #[serde(default)]
    pub set: Vec<u32>,
    #[serde(default)]
    pub clear: Vec<u32>,
}

/// Entry 59: set whole words of the row whose word 0 is `attack`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AttackSet {
    pub attack: u32,
    pub set: BTreeMap<String, u32>,
}

impl Recipe {
    pub fn load(path: &Path) -> Result<Self, String> {
        let text = fs::read_to_string(path)
            .map_err(|error| format!("failed to read recipe {}: {error}", path.display()))?;
        Self::parse(&text).map_err(|error| format!("{}: {error}", path.display()))
    }

    pub fn parse(text: &str) -> Result<Self, String> {
        let mut recipe: Self = toml::from_str(text).map_err(|error| error.to_string())?;
        recipe.validate()?;
        recipe.settings = recipe.setting.iter().map(|setting| (setting.name.clone(), setting.default_value())).collect();
        recipe.source = text.to_string();
        Ok(recipe)
    }

    pub fn entries_read(&self) -> BTreeSet<usize> {
        let mut entries = BTreeSet::new();
        for moveset in self.movesets() {
            entries.extend(moveset.sources());
        }
        let shared = &self.shared;
        if !shared.skill_copy.is_empty() || !shared.skill_set.is_empty() {
            entries.insert(SKILLS_ENTRY);
        }
        if !shared.growth_copy.is_empty() || !shared.growth_set.is_empty() {
            entries.insert(GROWTH_ENTRY);
        }
        if !shared.skill_row_set.is_empty()
            || shared.effect_set.iter().any(|set| set.skill.is_some())
        {
            entries.insert(SKILL19_ENTRY);
        }
        if !shared.effect_set.is_empty() {
            entries.insert(EFFECT_ENTRY);
        }
        if !shared.hit_bits.is_empty() {
            entries.insert(HITS_ENTRY);
        }
        if !shared.attack_set.is_empty() {
            entries.insert(ATTACKS_ENTRY);
        }
        if !shared.form_group.is_empty() {
            entries.insert(FORM_GROUPS_ENTRY);
        }
        for copy in &shared.row_copy {
            entries.insert(copy.entry);
            if copy.children {
                entries.extend(CHILD_ENTRIES);
            }
        }
        entries.extend(shared.row_add.iter().map(|add| add.entry));
        entries.extend(shared.cell_set.iter().map(|set| set.entry));
        if !shared.costume_add.is_empty() {
            entries.insert(COSTUMES_ENTRY);
        }
        if !shared.stage_level.is_empty() {
            entries.insert(QUEST_ENTRY);
        }
        entries
    }

    /// Tables the recipe's `[[row]]` patches write.
    pub fn row_tables(&self) -> BTreeSet<usize> {
        self.row.iter().map(|row| row.table).collect()
    }

    /// Entries the recipe changes: its movesets and the shared tables it edits, not copy sources.
    pub fn entries_written(&self) -> BTreeSet<usize> {
        let mut entries = self.entries_read();
        let written: BTreeSet<usize> = self.movesets().map(|moveset| moveset.entry).collect();
        for moveset in self.movesets() {
            for source in moveset.sources() {
                if !written.contains(&source) {
                    entries.remove(&source);
                }
            }
        }
        entries.extend(self.row_tables());
        entries.extend(self.row.iter().flat_map(|row| row.for_entries.iter().map(|entry| *entry as usize)));
        entries
    }

    /// `[moveset]` first, then each `[[extra_moveset]]`.
    pub fn movesets(&self) -> impl Iterator<Item = &MovesetRecipe> {
        self.moveset.iter().chain(&self.extra_moveset)
    }

    pub fn vanilla_crc(&self, entry: usize) -> Option<u32> {
        self.vanilla.get(&entry.to_string()).copied()
    }

    /// The number a `Value` stands for, with settings at their current values.
    pub fn value(&self, value: &Value) -> Result<i64, String> {
        match value {
            Value::Fixed(number) => Ok(*number),
            Value::Setting(by) => self
                .settings
                .get(&by.setting)
                .copied()
                .ok_or_else(|| format!("no [[setting]] named {:?}", by.setting)),
        }
    }

    /// The bool a `Flag` stands for, with settings at their current values; `None` is false.
    pub fn flag(&self, flag: Option<&Flag>) -> Result<bool, String> {
        match flag {
            None | Some(Flag::Fixed(false)) => Ok(false),
            Some(Flag::Fixed(true)) => Ok(true),
            Some(Flag::Setting(by)) => self
                .settings
                .get(&by.setting)
                .map(|value| *value != 0)
                .ok_or_else(|| format!("no [[setting]] named {:?}", by.setting)),
        }
    }

    /// The settings file text with every setting at its current value.
    pub fn settings_text(&self) -> String {
        let mut text = format!(
            "# Settings for {}. Change a value, save, and relaunch the game.\n",
            self.info.name
        );
        for setting in &self.setting {
            text.push('\n');
            if !setting.label.is_empty() {
                text.push_str(&format!("# {}\n", setting.label));
            }
            let value = self.settings[&setting.name];
            if setting.is_bool() {
                text.push_str(&format!(
                    "# true or false, default {}\n{} = {}\n",
                    setting.default_value() != 0,
                    setting.name,
                    value != 0
                ));
            } else {
                let (min, max) = setting.range();
                text.push_str(&format!(
                    "# {min} to {max}, default {}\n{} = {value}\n",
                    setting.default_value(),
                    setting.name
                ));
            }
        }
        text
    }

    /// Reads a settings file. A value that is missing keeps its default. A value that is not
    /// an integer from `min` to `max` is a problem: the edits that use it are skipped and the
    /// rest of the recipe stays. Returns one line per problem.
    pub fn apply_settings(&mut self, text: &str) -> Vec<String> {
        let mut problems = Vec::new();
        let mut bad: BTreeSet<String> = BTreeSet::new();
        match toml::from_str::<toml::Table>(text) {
            Err(error) => {
                problems.push(format!("{SETTINGS_FILE} does not parse: {error}"));
                bad.extend(self.setting.iter().map(|setting| setting.name.clone()));
            }
            Ok(table) => {
                for (name, value) in &table {
                    let Some(setting) = self.setting.iter().find(|setting| &setting.name == name) else {
                        problems.push(format!("{SETTINGS_FILE}: {name} is not a setting of this mod"));
                        continue;
                    };
                    match setting.check(value) {
                        Ok(number) => {
                            self.settings.insert(name.clone(), number);
                        }
                        Err(problem) => {
                            problems.push(format!("{SETTINGS_FILE}: {problem}"));
                            bad.insert(name.clone());
                        }
                    }
                }
            }
        }
        if !bad.is_empty() {
            let before = self.shared.stage_level.len();
            self.shared
                .stage_level
                .retain(|set| {
                    let uses = |name: Option<&str>| name.map_or(false, |name| bad.contains(name));
                    !uses(set.level.setting()) && !uses(set.keep_higher.as_ref().and_then(Flag::setting))
                });
            let skipped = before - self.shared.stage_level.len();
            if skipped > 0 {
                problems.push(format!("skipped {skipped} stage_level edit(s) that use a bad setting"));
            }
        }
        problems
    }

    /// Applies launch options on top of the settings file, for this launch only. `args` are the
    /// command-line words after the exe: `mod_id.name=value` for this mod, or `name=value` for
    /// every mod with that setting. `env` looks up an environment variable named like a setting.
    /// Precedence: `mod_id.name=` words, then `name=` words, then the environment; a later word
    /// beats an earlier one. A bad value is logged and the current value kept. Words that name no
    /// setting are ignored. Returns the lines to log.
    pub fn apply_launch_overrides(
        &mut self,
        mod_id: &str,
        args: &[String],
        env: impl Fn(&str) -> Option<String>,
    ) -> Vec<String> {
        let mut lines = Vec::new();
        for setting in &self.setting {
            let name = &setting.name;
            let qualified = format!("{mod_id}.{name}=");
            let bare = format!("{name}=");
            let word = |prefix: &str| {
                args.iter().rev().find_map(|arg| arg.strip_prefix(prefix).map(str::to_string))
            };
            let found = word(&qualified)
                .map(|text| (text, "command line"))
                .or_else(|| word(&bare).map(|text| (text, "command line")))
                .or_else(|| env(name).map(|text| (text, "environment")));
            let Some((text, source)) = found else { continue };
            let value = text
                .trim()
                .parse::<i64>()
                .map(toml::Value::Integer)
                .or_else(|_| text.trim().parse::<bool>().map(toml::Value::Boolean))
                .unwrap_or_else(|_| toml::Value::String(text.clone()));
            match setting.check(&value) {
                Ok(number) => {
                    self.settings.insert(name.clone(), number);
                    lines.push(format!("{name}={} from launch options ({source})", text.trim()));
                }
                Err(problem) => {
                    lines.push(format!("launch options ({source}): {problem}, ignored"));
                }
            }
        }
        lines
    }

    /// True when nothing is left to apply.
    pub fn changes_nothing(&self) -> bool {
        self.moveset.is_none() && self.shared.is_empty() && self.row.is_empty()
    }

    fn check_settings(&self) -> Result<(), String> {
        let mut names = BTreeSet::new();
        for setting in &self.setting {
            let name = &setting.name;
            if name.is_empty() || !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
                return Err(format!("setting name {name:?} must be letters, digits or _"));
            }
            if !names.insert(name.as_str()) {
                return Err(format!("setting {name} is listed twice"));
            }
            match (setting.default, setting.min, setting.max) {
                (SettingDefault::Bool(_), None, None) => {}
                (SettingDefault::Bool(_), _, _) => {
                    return Err(format!("setting {name}: a true/false setting takes no min or max"));
                }
                (SettingDefault::Int(default), Some(min), Some(max)) => {
                    if !(min <= default && default <= max) {
                        return Err(format!("setting {name}: default {default} is not from min {min} to max {max}"));
                    }
                }
                (SettingDefault::Int(_), _, _) => {
                    return Err(format!("setting {name}: a number setting needs min and max"));
                }
            }
        }
        let setting = |name: &str| self.setting.iter().find(|setting| setting.name == name);
        for set in &self.shared.stage_level {
            let (low, high) = match &set.level {
                Value::Fixed(level) => (*level, *level),
                Value::Setting(by) => {
                    let found = setting(&by.setting)
                        .ok_or_else(|| format!("shared.stage_level level: no [[setting]] named {:?}", by.setting))?;
                    if found.is_bool() {
                        return Err(format!("shared.stage_level level: setting {} is true/false, not a number", by.setting));
                    }
                    found.range()
                }
            };
            if low < 1 || high > MAX_STAGE_LEVEL {
                return Err(format!(
                    "shared.stage_level level must stay from 1 to {MAX_STAGE_LEVEL} (row 30 is the game's 9999 sentinel); this one can be {low} to {high}"
                ));
            }
            if let Some(Flag::Setting(by)) = &set.keep_higher {
                let found = setting(&by.setting)
                    .ok_or_else(|| format!("shared.stage_level keep_higher: no [[setting]] named {:?}", by.setting))?;
                if !found.is_bool() {
                    return Err(format!("shared.stage_level keep_higher: setting {} is a number, not true/false", by.setting));
                }
            }
            for (field, select) in [("missions", &set.missions), ("pages", &set.pages)] {
                if let Select::Word(word) = select {
                    if word != "all" {
                        return Err(format!("shared.stage_level {field} = {word:?}: write \"all\" or a list"));
                    }
                }
            }
            if set.missions.is_empty() && set.pages.is_empty() {
                return Err("shared.stage_level names no missions and no pages".to_string());
            }
            if !set.skip.is_empty() && !set.missions.is_all() {
                return Err("shared.stage_level skip goes with missions = \"all\"".to_string());
            }
            if let Some(mission) = set.mission_set().into_iter().chain(set.skip.iter().copied()).find(|m| *m >= MISSION_COUNT) {
                return Err(format!("shared.stage_level mission {mission} is out of range; missions are 0..{}", MISSION_COUNT - 1));
            }
            if let Some(page) = set.page_set().unwrap_or_default().into_iter().find(|p| *p >= PAGE_COUNT) {
                return Err(format!("shared.stage_level page {page} is out of range; pages are 0..{}", PAGE_COUNT - 1));
            }
        }
        Ok(())
    }

    fn validate(&self) -> Result<(), String> {
        let id = &self.info.id;
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("mod id {id:?} must be letters, digits, _ or -"));
        }
        self.check_settings()?;
        if let Some(moveset) = &self.moveset {
            if moveset.register_on.is_empty() {
                return Err("moveset.register_on needs at least one character name".to_string());
            }
            if self.info.lua == LuaStyle::Direct && moveset.register_on.len() != 1 {
                return Err("lua = \"direct\" registers on exactly one character; use lua = \"probe\" to try several".to_string());
            }
        }
        if !self.extra_moveset.is_empty() && self.moveset.is_none() {
            return Err("[[extra_moveset]] needs a [moveset]".to_string());
        }
        let mut seen = BTreeSet::new();
        for moveset in self.movesets() {
            if !seen.insert(moveset.entry) {
                return Err(format!("moveset entry {} is listed twice", moveset.entry));
            }
        }
        for copy in &self.shared.row_copy {
            if !(ATTACKS_ENTRY..=HITS_ENTRY).contains(&copy.entry) {
                return Err(format!(
                    "shared.row_copy entry {} is not 59 to 64",
                    copy.entry
                ));
            }
        }
        for add in &self.shared.row_add {
            let Some(size) = keyed_row_size(add.entry) else {
                return Err(format!(
                    "shared.row_add entry {} is not 59 to 64",
                    add.entry
                ));
            };
            let words = size / 4;
            if add.words.len() != words {
                return Err(format!(
                    "shared.row_add entry {} needs {words} words (its rows are {size} bytes), got {}",
                    add.entry,
                    add.words.len()
                ));
            }
        }
        for set in &self.shared.cell_set {
            cell_entry_layout(set.entry)?;
            cell_in_row(set.entry, set.row, set.field, set.width)
                .map_err(|error| format!("shared.cell_set {error}"))?;
            if set.width < 4 && set.value >> (set.width * 8) != 0 {
                return Err(format!(
                    "shared.cell_set entry {} row {} field 0x{:x}: value 0x{:x} does not fit in {} bytes",
                    set.entry, set.row, set.field, set.value, set.width
                ));
            }
        }
        let mut costume_slots = BTreeSet::new();
        for add in &self.shared.costume_add {
            check_costume_add(add)?;
            if let Some(slot) = add.slot {
                if !costume_slots.insert((add.actor, slot)) {
                    return Err(format!(
                        "shared.costume_add actor {} slot {slot} is named twice; one slot holds one variant",
                        add.actor
                    ));
                }
            }
        }
        for set in &self.shared.skill_row_set {
            if set.skill as usize >= SKILL19_ROWS {
                return Err(format!(
                    "shared.skill_row_set skill {} is out of range; skills are 0..{}",
                    set.skill,
                    SKILL19_ROWS - 1
                ));
            }
        }
        for set in &self.shared.effect_set {
            let row = match (set.row, set.skill) {
                (Some(row), None) => row,
                (None, Some(skill)) => {
                    if skill as usize >= SKILL19_ROWS {
                        return Err(format!(
                            "shared.effect_set skill {} is out of range; skills are 0..{}",
                            skill,
                            SKILL19_ROWS - 1
                        ));
                    }
                    continue;
                }
                (Some(_), Some(_)) => {
                    return Err("shared.effect_set takes row or skill, not both".to_string())
                }
                (None, None) => {
                    return Err("shared.effect_set needs row or skill".to_string())
                }
            };
            if row as usize >= EFFECT_ROWS {
                return Err(format!(
                    "shared.effect_set row {row} is out of range; rows are 0..{}",
                    EFFECT_ROWS - 1
                ));
            }
        }
        if self.moveset.is_none() && self.shared.is_empty() && self.row.is_empty() {
            return Err(
                "recipe changes nothing: no [moveset], no shared-table edits and no [[row]]".to_string(),
            );
        }
        if self.shared.needs_register_on() && self.shared.register_on.is_empty() {
            return Err("shared-table edits need shared.register_on".to_string());
        }
        for key in self.vanilla.keys() {
            if key.parse::<usize>().is_err() {
                return Err(format!("[vanilla] key {key:?} is not an entry number"));
            }
        }
        Ok(())
    }
}

fn check_costume_add(add: &CostumeAdd) -> Result<(), String> {
    let actor = add.actor;
    if actor > MAX_ACTOR {
        return Err(format!(
            "shared.costume_add actor {actor} is out of range; actors are 0..{MAX_ACTOR}"
        ));
    }
    if let Some(name) = &add.character {
        match character_actor(name) {
            Some(known) if known == actor => {}
            Some(known) => {
                return Err(format!(
                    "shared.costume_add actor {actor}: character {name:?} is actor {known}"
                ))
            }
            None => {
                return Err(format!(
                    "shared.costume_add actor {actor}: character {name:?} is not in the character map"
                ))
            }
        }
    }
    if add.variant >= VARIANT_COUNT {
        return Err(format!(
            "shared.costume_add actor {actor} variant {} is out of range; variants are 0..{}",
            add.variant,
            VARIANT_COUNT - 1
        ));
    }
    if let Some(slot) = add.slot {
        if slot >= COSTUME_LIST_LEN {
            return Err(format!(
                "shared.costume_add actor {actor} slot {slot} is past the list's {COSTUME_LIST_LEN} positions"
            ));
        }
        if slot >= COSTUME_MENU_SLOTS {
            return Err(format!(
                "shared.costume_add actor {actor} slot {slot}: the costume menu shows slots 0 to {} only",
                COSTUME_MENU_SLOTS - 1
            ));
        }
    }
    let needed = VARIANT_EXISTS | VARIANT_OFFERED;
    if add.flags & needed != needed {
        return Err(format!(
            "shared.costume_add actor {actor} variant {} flags 0x{:02x} needs bits 0 and 2 (0x{needed:02x})",
            add.variant, add.flags
        ));
    }
    Ok(())
}

/// `w3` -> 3.
pub fn word_index(name: &str) -> Result<usize, String> {
    name.strip_prefix('w')
        .and_then(|digits| digits.parse::<usize>().ok())
        .ok_or_else(|| format!("{name:?} is not a word name; use w0, w1, ..."))
}

fn cell_entry_layout(entry: usize) -> Result<crate::tables::CellLayout, String> {
    if let Some(layout) = cell_layout(entry) {
        return Ok(layout);
    }
    if (68..=267).contains(&entry) {
        return Err(format!(
            "shared.cell_set entry {entry} is a moveset (entries 68 to 267); cell_set writes fixed-row tables"
        ));
    }
    let owner = match entry {
        SKILLS_ENTRY => Some("[[shared.skill_set]] and [[shared.skill_copy]]"),
        GROWTH_ENTRY => Some("[[shared.growth_set]] and [[shared.growth_copy]]"),
        SKILL19_ENTRY => Some("[[shared.skill_row_set]]"),
        EFFECT_ENTRY => Some("[[shared.effect_set]]"),
        ATTACKS_ENTRY..=HITS_ENTRY => Some("[[shared.row_copy]] and [[shared.row_add]]"),
        FORM_GROUPS_ENTRY => Some("[[shared.form_group]]"),
        _ => None,
    };
    match owner {
        Some(owner) => Err(format!(
            "shared.cell_set entry {entry} is written by {owner}; cell_set knows entry 40"
        )),
        None => Err(format!(
            "shared.cell_set entry {entry} is not a fixed-row table cell_set knows (entry 40)"
        )),
    }
}
