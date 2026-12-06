use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::Path,
};

use serde::Deserialize;

use crate::rows::{Need, RowPatch};
use crate::stage_script::{self, ScriptRecord, SCRIPT_ENTRIES};

use crate::tables::{
    cell_layout, cell_in_row, character_actor, keyed_row_size, ATTACKS_ENTRY, CHILD_ENTRIES,
    COSTUMES_ENTRY, COSTUME_LIST_LEN, COSTUME_MENU_SLOTS, EFFECT_ENTRY, EFFECT_ROWS,
    FORM_GROUPS_ENTRY, GROWTH_ENTRY, HITS_ENTRY, DIFFICULTIES, MAX_ACTOR, MAX_STAGE_LEVEL, MISSION_COUNT,
    PAGE_COUNT, QUEST_ENTRY, SKILL19_ENTRY, SKILL19_ROWS, SKILLS_ENTRY, VARIANT_COUNT,
    VARIANT_EXISTS, VARIANT_OFFERED,
};
use crate::container::uint_bytes;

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
            return bool_value(value).ok_or_else(|| format!("{name} = {value} is not true/false, on/off or 1/0"));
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

/// A true/false setting's value: `true`/`false`, `on`/`off` or `1`/`0`, as a boolean, an integer or a
/// string (case-insensitive). 1 is on.
fn bool_value(value: &toml::Value) -> Option<i64> {
    match value {
        toml::Value::Boolean(on) => Some(*on as i64),
        toml::Value::Integer(number @ (0 | 1)) => Some(*number),
        toml::Value::String(text) => match text.trim().to_ascii_lowercase().as_str() {
            "true" | "on" | "1" => Some(1),
            "false" | "off" | "0" => Some(0),
            _ => None,
        },
        _ => None,
    }
}

/// Settings file text with a bare `on`/`off` value (not valid TOML) quoted, so `name = on` parses.
fn quote_bare_on_off(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    for line in text.split_inclusive('\n') {
        let (body, end) = match line.strip_suffix('\n') {
            Some(body) => (body, "\n"),
            None => (line, ""),
        };
        let fixed = body.split_once('=').and_then(|(name, rest)| {
            let (value, comment) = match rest.split_once('#') {
                Some((value, comment)) => (value, Some(comment)),
                None => (rest, None),
            };
            let word = value.trim();
            let name = name.trim();
            let is_name = !name.is_empty() && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
            (is_name && (word.eq_ignore_ascii_case("on") || word.eq_ignore_ascii_case("off"))).then(|| {
                let comment = comment.map(|c| format!(" #{c}")).unwrap_or_default();
                format!("{name} = \"{word}\"{comment}")
            })
        });
        out.push_str(fixed.as_deref().unwrap_or(body));
        out.push_str(end);
    }
    out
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

/// A block's `when`: `true`, `false`, one condition, or a list of conditions that must all hold.
#[derive(Clone, Debug, Deserialize)]
#[serde(untagged)]
pub enum When {
    Fixed(bool),
    One(Condition),
    All(Vec<Condition>),
}

/// `{ setting = "name" }` holds when a true/false setting is true, and `{ setting = "name", is = false }`
/// when it is false. On a number setting, one of `above`, `at_least`, `below` or `at_most` compares
/// its value: `{ setting = "level", above = 12 }`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Condition {
    pub setting: String,
    pub above: Option<i64>,
    pub at_least: Option<i64>,
    pub below: Option<i64>,
    pub at_most: Option<i64>,
    pub is: Option<bool>,
}

impl Condition {
    fn comparisons(&self) -> Vec<(&'static str, i64)> {
        [("above", self.above), ("at_least", self.at_least), ("below", self.below), ("at_most", self.at_most)]
            .into_iter()
            .filter_map(|(word, bound)| bound.map(|bound| (word, bound)))
            .collect()
    }

    fn holds(&self, value: i64) -> bool {
        match self.comparisons().first() {
            None => (value != 0) == self.is.unwrap_or(true),
            Some(&("above", bound)) => value > bound,
            Some(&("at_least", bound)) => value >= bound,
            Some(&("below", bound)) => value < bound,
            Some(&(_, bound)) => value <= bound,
        }
    }

    fn describe(&self, value: i64) -> String {
        match self.comparisons().first() {
            None => format!("setting {} is {}", self.setting, !self.is.unwrap_or(true)),
            Some((word, bound)) => format!("setting {} = {value} is not {} {bound}", self.setting, word.replace('_', " ")),
        }
    }
}

impl When {
    pub fn conditions(&self) -> &[Condition] {
        match self {
            Self::Fixed(_) => &[],
            Self::One(condition) => std::slice::from_ref(condition),
            Self::All(list) => list,
        }
    }

    /// True when no settings let both `a` and `b` hold: one is `false`, or on some setting their
    /// conditions together leave no value (disjoint number ranges, or `is = true` against `is = false`).
    /// A missing `when` always holds.
    pub fn excludes(a: Option<&When>, b: Option<&When>) -> bool {
        let (Some(a), Some(b)) = (a, b) else { return false };
        if matches!(a, Self::Fixed(false)) || matches!(b, Self::Fixed(false)) {
            return true;
        }
        let all: Vec<&Condition> = a.conditions().iter().chain(b.conditions()).collect();
        let mut names: Vec<&str> = all.iter().map(|condition| condition.setting.as_str()).collect();
        names.sort_unstable();
        names.dedup();
        names.into_iter().any(|name| {
            let mut low = i64::MIN;
            let mut high = i64::MAX;
            let mut flag: Option<bool> = None;
            for condition in all.iter().filter(|condition| condition.setting == name) {
                match condition.comparisons().first() {
                    None => {
                        let want = condition.is.unwrap_or(true);
                        if flag.is_some_and(|seen| seen != want) {
                            return true;
                        }
                        flag = Some(want);
                    }
                    Some(&("above", bound)) => low = low.max(bound.saturating_add(1)),
                    Some(&("at_least", bound)) => low = low.max(bound),
                    Some(&("below", bound)) => high = high.min(bound.saturating_sub(1)),
                    Some(&(_, bound)) => high = high.min(bound),
                }
            }
            low > high
        })
    }

    /// The first condition that fails with `settings`, or `None` when the block applies.
    /// A setting missing from `settings` counts as 0.
    fn failing<'a>(&'a self, settings: &BTreeMap<String, i64>) -> Option<Result<&'a Condition, ()>> {
        if let Self::Fixed(on) = self {
            return (!on).then_some(Err(()));
        }
        self.conditions()
            .iter()
            .find(|condition| !condition.holds(settings.get(&condition.setting).copied().unwrap_or(0)))
            .map(Ok)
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

/// Entry 6: set the enemy level of missions and pages on some or all of the four difficulties.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct StageLevel {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
    /// Difficulty columns 0 to 3 to write; all four when left out.
    #[serde(default)]
    pub difficulties: Option<Vec<u32>>,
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

    pub fn difficulty_set(&self) -> BTreeSet<u32> {
        match &self.difficulties {
            None => (0..DIFFICULTIES as u32).collect(),
            Some(list) => list.iter().copied().collect(),
        }
    }
}

/// `[[shared.script_block]]`: append one block to a stage-script entry, after the entry's own blocks.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptBlock {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    /// Stage-script entry, 2426 to 2625.
    pub entry: usize,
    pub parent: u32,
    pub key: u32,
    /// The block's two flag bytes.
    pub flags: [u8; 2],
    /// Each a 32-byte record as 64 hex digits.
    #[serde(default)]
    pub conditions: Vec<String>,
    /// Each a 32-byte record as 64 hex digits.
    #[serde(default)]
    pub effects: Vec<String>,
}

/// `[[shared.script_set]]`: set one field of one record of a block the vanilla entry already has.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScriptSet {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    /// Stage-script entry, 2426 to 2625.
    pub entry: usize,
    /// Index of a block the vanilla entry already has.
    pub block: usize,
    /// `"effect"` or `"condition"`.
    pub record: ScriptRecord,
    /// The record's index in that block.
    pub index: usize,
    /// Byte offset in the 32-byte record, 2 to 31.
    pub offset: usize,
    /// 1, 2 or 4 bytes, little-endian.
    pub width: usize,
    /// The vanilla value; refused when the vanilla field differs.
    pub from: u32,
    pub value: u32,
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
    #[serde(default)]
    pub delete: Vec<RecordDelete>,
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
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub section: usize,
    pub words: Vec<u32>,
    #[serde(default)]
    pub append: bool,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyRecords {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub from_entry: usize,
    pub keys: Vec<u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SetWords {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub section: usize,
    #[serde(rename = "where")]
    pub matches: BTreeMap<String, OneOrMany>,
    pub set: BTreeMap<String, u32>,
}

/// Remove every record of `section` that matches `where`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RecordDelete {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub section: usize,
    #[serde(rename = "where")]
    pub matches: BTreeMap<String, OneOrMany>,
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
    #[serde(default)]
    pub script_block: Vec<ScriptBlock>,
    #[serde(default)]
    pub script_set: Vec<ScriptSet>,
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
            && self.script_block.is_empty()
            && self.script_set.is_empty()
    }

    /// Edits that a character's Lua registration carries; entry 6 and the stage-script entries are not.
    fn needs_register_on(&self) -> bool {
        !Self {
            stage_level: Vec::new(),
            script_block: Vec::new(),
            script_set: Vec::new(),
            ..self.clone()
        }
        .is_empty()
    }
}

/// Entries 59 to 64: add rows keyed `to`, copied from the vanilla rows keyed `from`.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowCopy {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub entry: usize,
    pub words: Vec<u32>,
}

/// A fixed-row table: set one value at a byte offset in one row.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CellSet {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub group: u32,
    pub actor: u32,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillCopy {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub from: usize,
    pub to: usize,
    pub keep: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillSet {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub from: NodeRef,
    pub to: NodeRef,
    pub fields: Option<Vec<String>>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GrowthSet {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub node: NodeRef,
    pub set: BTreeMap<String, u32>,
}

/// Entry 19: set named fields of one skill's row.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SkillRowSet {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    pub skill: u32,
    pub set: BTreeMap<String, u32>,
}

/// Entry 50: set named cells of one effect row.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct EffectSet {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
    #[serde(default)]
    pub row: Option<u32>,
    #[serde(default)]
    pub skill: Option<u32>,
    pub set: BTreeMap<String, u32>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct HitBits {
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
    /// Applied unless this is false; see [`When`] for the setting forms.
    #[serde(default)]
    pub when: Option<When>,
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
        recipe.retain_blocks(|_, when| !matches!(when, Some(When::Fixed(false))));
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
        entries.extend(shared.script_block.iter().map(|block| block.entry));
        entries.extend(shared.script_set.iter().map(|set| set.entry));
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
                    "# true or false (also on/off, 1/0), default {}\n{} = {}\n",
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
    /// an integer from `min` to `max` is a problem: the setting keeps its default. A file that
    /// does not parse leaves every setting at its default. Returns one line per problem.
    pub fn apply_settings(&mut self, text: &str) -> Vec<String> {
        let mut problems = Vec::new();
        match toml::from_str::<toml::Table>(&quote_bare_on_off(text)) {
            Err(error) => {
                problems.push(format!("{SETTINGS_FILE} does not parse, using every setting's default: {error}"));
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
                            let default = match setting.default {
                                SettingDefault::Bool(on) => on.to_string(),
                                SettingDefault::Int(number) => number.to_string(),
                            };
                            problems.push(format!("{SETTINGS_FILE}: {problem}, using the default {default}"));
                        }
                    }
                }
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

    /// Keeps the edit blocks for which `keep(kind, when)` is true.
    fn retain_blocks(&mut self, mut keep: impl FnMut(&str, Option<&When>) -> bool) {
        macro_rules! retain {
            ($list:expr, $kind:expr) => {
                $list.retain(|block| keep($kind, block.when.as_ref()))
            };
        }
        let shared = &mut self.shared;
        retain!(shared.form_group, "shared.form_group");
        retain!(shared.skill_copy, "shared.skill_copy");
        retain!(shared.skill_set, "shared.skill_set");
        retain!(shared.growth_copy, "shared.growth_copy");
        retain!(shared.growth_set, "shared.growth_set");
        retain!(shared.skill_row_set, "shared.skill_row_set");
        retain!(shared.effect_set, "shared.effect_set");
        retain!(shared.hit_bits, "shared.hit_bits");
        retain!(shared.attack_set, "shared.attack_set");
        retain!(shared.row_copy, "shared.row_copy");
        retain!(shared.row_add, "shared.row_add");
        retain!(shared.cell_set, "shared.cell_set");
        retain!(shared.costume_add, "shared.costume_add");
        retain!(shared.stage_level, "shared.stage_level");
        retain!(shared.script_block, "shared.script_block");
        retain!(shared.script_set, "shared.script_set");
        retain!(self.row, "row");
        for moveset in self.moveset.iter_mut().chain(self.extra_moveset.iter_mut()) {
            retain!(moveset.copy_records, "copy_records");
            retain!(moveset.copy_move, "copy_move");
            retain!(moveset.add_record, "add_record");
            retain!(moveset.set, "set");
            retain!(moveset.delete, "delete");
            for copy in &mut moveset.copy_move {
                retain!(copy.set, "copy_move.set");
            }
        }
    }

    /// Every `when` that names a setting, with its block kind.
    pub(crate) fn when_settings(&self) -> Vec<(String, String)> {
        let mut found = Vec::new();
        self.clone().retain_blocks(|kind, when| {
            for condition in when.map_or(&[][..], When::conditions) {
                found.push((kind.to_string(), condition.setting.clone()));
            }
            true
        });
        found
    }

    /// True when a block's `when` names a setting, so the recipe is read at load.
    pub fn has_setting_when(&self) -> bool {
        !self.when_settings().is_empty()
    }

    /// Leaves out every block whose `when` is false with settings at their current values.
    /// Returns one line per block left out by a setting.
    pub fn switch_off(&mut self) -> Vec<String> {
        let settings = self.settings.clone();
        let mut lines = Vec::new();
        self.retain_blocks(|kind, when| match when.and_then(|when| when.failing(&settings)) {
            None => true,
            Some(Err(())) => false,
            Some(Ok(condition)) => {
                let value = settings.get(&condition.setting).copied().unwrap_or(0);
                lines.push(format!("{kind} block switched off: when {}", condition.describe(value)));
                false
            }
        });
        lines
    }

    /// A copy with blocks switched by `when` at the current settings, or, with `every_block`,
    /// every block kept (the blocks a patch mod's files pin).
    pub fn switched(&self, every_block: bool) -> Self {
        let mut recipe = self.clone();
        if !every_block {
            recipe.switch_off();
        }
        recipe
    }

    /// A copy with every true/false setting a `when` names turned on, blocks not yet switched.
    /// Number settings keep their values, so a comparison is judged at the value it has.
    pub(crate) fn every_when_on(&self) -> Self {
        let mut recipe = self.clone();
        for name in self.when_bool_settings() {
            recipe.settings.insert(name, 1);
        }
        recipe
    }

    /// The true/false settings a `when` names.
    pub(crate) fn when_bool_settings(&self) -> BTreeSet<String> {
        self.when_settings()
            .into_iter()
            .map(|(_, name)| name)
            .filter(|name| self.setting.iter().any(|setting| &setting.name == name && setting.is_bool()))
            .collect()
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
        let mut whens = Vec::new();
        self.clone().retain_blocks(|kind, when| {
            whens.extend(when.cloned().map(|when| (kind.to_string(), when)));
            true
        });
        for (kind, when) in whens {
            if matches!(&when, When::All(list) if list.is_empty()) {
                return Err(format!("{kind} when = []: list at least one condition, or write true"));
            }
            for condition in when.conditions() {
                let name = &condition.setting;
                let found = setting(name).ok_or_else(|| format!("{kind} when: no [[setting]] named {name:?}"))?;
                if condition.is.is_some() {
                    if !found.is_bool() {
                        return Err(format!("{kind} when: setting {name} is a number; is goes with a true/false setting"));
                    }
                    if !condition.comparisons().is_empty() {
                        return Err(format!("{kind} when: setting {name}: is does not go with above, at_least, below or at_most"));
                    }
                }
                match condition.comparisons().as_slice() {
                    [] if !found.is_bool() => {
                        return Err(format!(
                            "{kind} when: setting {name} is a number; compare it with above, at_least, below or at_most"
                        ));
                    }
                    [] => {}
                    [(word, _)] if found.is_bool() => {
                        return Err(format!("{kind} when: setting {name} is true/false; {word} compares a number setting"));
                    }
                    [_] => {}
                    _ => {
                        return Err(format!(
                            "{kind} when: setting {name} takes one of above, at_least, below or at_most; list two conditions for a range"
                        ));
                    }
                }
            }
        }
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
            if let Some(list) = &set.difficulties {
                if list.is_empty() {
                    return Err("shared.stage_level difficulties = []: list at least one of 0 to 3, or leave it out for all four".to_string());
                }
                if let Some(bad) = list.iter().find(|d| **d >= DIFFICULTIES as u32) {
                    return Err(format!("shared.stage_level difficulty {bad} is out of range; difficulties are 0 to 3"));
                }
                if list.len() != set.difficulty_set().len() {
                    return Err("shared.stage_level difficulties lists a column twice".to_string());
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
        for block in &self.shared.script_block {
            let label = format!("shared.script_block key {}", block.key);
            check_script_entry(&label, block.entry)?;
            stage_script::block_from_text(block.parent, block.key, block.flags, &block.conditions, &block.effects)
                .map_err(|error| format!("{label}: {error}"))?;
        }
        for set in &self.shared.script_set {
            let label = format!("shared.script_set block {} {} {}", set.block, set.record.name(), set.index);
            check_script_entry(&label, set.entry)?;
            if !(2..=31).contains(&set.offset) {
                return Err(format!("{label}: offset {} is out of range; offsets are 2 to 31", set.offset));
            }
            if !matches!(set.width, 1 | 2 | 4) {
                return Err(format!("{label}: width {} must be 1, 2 or 4", set.width));
            }
            if set.offset + set.width > stage_script::RECORD_SIZE {
                return Err(format!("{label}: offset {} with width {} runs past the 32-byte record", set.offset, set.width));
            }
            uint_bytes(set.from, set.width).map_err(|error| format!("{label}: from {error}"))?;
            uint_bytes(set.value, set.width).map_err(|error| format!("{label}: value {error}"))?;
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

fn check_script_entry(label: &str, entry: usize) -> Result<(), String> {
    if SCRIPT_ENTRIES.contains(&entry) {
        return Ok(());
    }
    Err(format!(
        "{label}: entry {entry} is outside {}..{}",
        SCRIPT_ENTRIES.start(),
        SCRIPT_ENTRIES.end()
    ))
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
