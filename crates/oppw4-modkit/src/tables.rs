//! The shared tables in LINKDATA_A.

use std::collections::BTreeSet;

use crate::container::{read_u32, read_uint};

pub const SKILLS_ENTRY: usize = 0;
pub const GROWTH_ENTRY: usize = 17;
/// The equippable passives; row n is skill n.
pub const SKILL19_ENTRY: usize = 19;
/// The values a skill's levels add.
pub const EFFECT_ENTRY: usize = 50;
pub const ATTACKS_ENTRY: usize = 59;
pub const HITS_ENTRY: usize = 64;
pub const FORM_GROUPS_ENTRY: usize = 67;
/// The character types.
pub const TYPES_ENTRY: usize = 40;
pub const TYPES_START: usize = 0x10;
pub const TYPE_ROW_SIZE: usize = 0x90;
pub const TYPES_ROWS: usize = 200;

#[derive(Clone, Copy, Debug)]
pub struct Field {
    pub name: &'static str,
    pub offset: usize,
    pub width: usize,
}

const fn field(name: &'static str, offset: usize, width: usize) -> Field {
    Field {
        name,
        offset,
        width,
    }
}

pub const SKILL_ROW_SIZE: usize = 0x2c;
pub const SKILL_ROWS: usize = 0x834;
pub const SKILL_FIELDS: &[Field] = &[
    field("index", 0x00, 4),
    field("charge", 0x04, 4),
    field("name_id", 0x08, 4),
    field("slot_index", 0x0c, 2),
    field("owner", 0x0e, 2),
    field("owner2", 0x10, 2),
    field("mode", 0x12, 2),
    field("g24", 0x14, 2),
    field("g26", 0x16, 2),
    field("kind", 0x18, 2),
    field("g2a", 0x1a, 2),
    field("g2c", 0x1c, 2),
    field("g2e", 0x1e, 2),
    field("g30", 0x20, 2),
    field("form", 0x22, 2),
    field("g34", 0x24, 2),
    field("g36", 0x26, 2),
    field("g38", 0x28, 2),
    field("g3a", 0x2a, 2),
];
pub const SKILL_COPY_KEEP: &[&str] = &["index", "slot_index", "owner"];

pub const SKILL19_START: usize = 0x00;
pub const SKILL19_ROW_SIZE: usize = 0x74;
pub const SKILL19_ROWS: usize = 101;
pub const SKILL19_FIELDS: &[Field] = &[
    field("id", 0x00, 2),
    field("effect", 0x06, 2),
    field("slot_cost", 0x09, 1),
    field("gate", 0x0b, 1),
];

pub const EFFECT_START: usize = 0x10;
pub const EFFECT_ROW_SIZE: usize = 0x20;
pub const EFFECT_ROWS: usize = 250;
pub const EFFECT_FIELDS: &[Field] = &[
    field("a0", 0x00, 2),
    field("a1", 0x02, 2),
    field("a2", 0x04, 2),
    field("a3", 0x06, 2),
    field("a4", 0x08, 2),
    field("b0", 0x10, 2),
    field("b1", 0x12, 2),
    field("b2", 0x14, 2),
    field("b3", 0x16, 2),
    field("b4", 0x18, 2),
];

pub const GROWTH_NODES_START: usize = 0xa0c;
pub const GROWTH_NODE_SIZE: usize = 60;
pub const GROWTH_NODE_COUNT: usize = 7191;
pub const GROWTH_FIELDS: &[Field] = &[
    field("id", 0x00, 4),
    field("map", 0x04, 4),
    field("index", 0x08, 4),
    field("stat", 0x0c, 4),
    field("skill_row", 0x10, 4),
    field("support", 0x14, 4),
    field("n18", 0x18, 4),
    field("n1c", 0x1c, 4),
    field("n20", 0x20, 4),
    field("n24", 0x24, 4),
    field("x", 0x28, 4),
    field("y", 0x2c, 4),
    field("n30", 0x30, 4),
    field("links", 0x34, 4),
    field("b38", 0x38, 1),
    field("cap", 0x39, 1),
    field("n3a", 0x3a, 2),
];
pub const GROWTH_COPY_FIELDS: &[&str] = &["b38", "cap"];

pub const FORM_GROUP_ROW_SIZE: usize = 16;

/// Entry 64: a row count, 12 more header bytes, then 96-byte rows.
pub const HITS_START: usize = 16;
pub const HIT_ROW_SIZE: usize = 96;

/// A fixed-row table: a header, then `rows` rows of `stride` bytes.
#[derive(Clone, Copy, Debug)]
pub struct CellLayout {
    pub header: usize,
    pub stride: usize,
    pub rows: usize,
}

pub fn cell_layout(entry: usize) -> Option<CellLayout> {
    match entry {
        TYPES_ENTRY => Some(CellLayout {
            header: TYPES_START,
            stride: TYPE_ROW_SIZE,
            rows: TYPES_ROWS,
        }),
        _ => None,
    }
}

/// Checks `row`, `field` and `width` against the entry's layout.
pub fn cell_in_row(
    entry: usize,
    row: u32,
    field: usize,
    width: usize,
) -> Result<(CellLayout, usize), String> {
    let layout = cell_layout(entry)
        .ok_or_else(|| format!("entry {entry} is not a fixed-row table this tool knows"))?;
    if !matches!(width, 1 | 2 | 4) {
        return Err(format!("entry {entry} width {width} is not 1, 2 or 4"));
    }
    if row as usize >= layout.rows {
        return Err(format!(
            "entry {entry} row {row} is out of range; rows are 0..{}",
            layout.rows - 1
        ));
    }
    if field
        .checked_add(width)
        .map_or(true, |end| end > layout.stride)
    {
        return Err(format!(
            "entry {entry} field 0x{field:x} width {width} is past the row's 0x{:x} bytes",
            layout.stride
        ));
    }
    Ok((layout, field))
}

/// Offset of `width` bytes at `field` in `row` of a fixed-row entry.
pub fn cell_offset(
    entry: usize,
    bytes: &[u8],
    row: u32,
    field: usize,
    width: usize,
) -> Result<usize, String> {
    let (layout, at) = cell_in_row(entry, row, field, width)?;
    let want = layout.header + layout.rows * layout.stride;
    if bytes.len() < want {
        return Err(format!(
            "entry {entry} is {} bytes, shorter than its header plus {} rows of 0x{:x} bytes ({want})",
            bytes.len(),
            layout.rows,
            layout.stride
        ));
    }
    Ok(layout.header + row as usize * layout.stride + at)
}

/// Entry 6: one record per mission, then the page records that close the entry.
pub const QUEST_ENTRY: usize = 6;
pub const MISSION_START: usize = 0x78;
pub const MISSION_RECORD_SIZE: usize = 0xdc;
pub const MISSION_COUNT: u32 = 250;
/// One `u16` level row per difficulty, Easy to Super Hard.
pub const MISSION_LEVELS_AT: usize = 0x5c;
pub const PAGE_COUNT: u32 = 61;
pub const PAGE_RECORD_SIZE: usize = 0x58;
/// `0xffff` marks a page no mission uses.
pub const PAGE_MISSION_AT: usize = 0x30;
pub const PAGE_LEVELS_AT: usize = 0x32;
pub const DIFFICULTIES: usize = 4;
/// Shown level is row + 1; row 30 is a 9999 sentinel, so levels stop at 30.
pub const MAX_STAGE_LEVEL: i64 = 30;

pub fn quest_page_start(bytes: &[u8]) -> Result<usize, String> {
    let missions_end = MISSION_START + MISSION_COUNT as usize * MISSION_RECORD_SIZE;
    let pages = PAGE_COUNT as usize * PAGE_RECORD_SIZE;
    match bytes.len().checked_sub(pages) {
        Some(start) if start >= missions_end => Ok(start),
        _ => Err(format!(
            "entry {QUEST_ENTRY} is {} bytes, too short for {MISSION_COUNT} mission records and {PAGE_COUNT} page records",
            bytes.len()
        )),
    }
}

/// Offsets of the four level `u16`s of each mission, then of each page, and the page count.
/// `pages` of `None` means every page a mission uses.
pub fn stage_level_offsets(
    bytes: &[u8],
    missions: &BTreeSet<u32>,
    pages: Option<&BTreeSet<u32>>,
    difficulties: &BTreeSet<u32>,
) -> Result<(Vec<usize>, usize), String> {
    let page_start = quest_page_start(bytes)?;
    let mut offsets = Vec::new();
    for &mission in missions {
        if mission >= MISSION_COUNT {
            return Err(format!("mission {mission} is out of range; missions are 0..{}", MISSION_COUNT - 1));
        }
        let base = MISSION_START + mission as usize * MISSION_RECORD_SIZE + MISSION_LEVELS_AT;
        offsets.extend(difficulties.iter().filter(|&&d| (d as usize) < DIFFICULTIES).map(|&d| base + d as usize * 2));
    }
    let mut page_count = 0;
    for page in 0..PAGE_COUNT {
        let record = page_start + page as usize * PAGE_RECORD_SIZE;
        let at = record + PAGE_MISSION_AT;
        let wanted = match pages {
            Some(list) => list.contains(&page),
            None => u16::from_le_bytes([bytes[at], bytes[at + 1]]) != 0xffff,
        };
        if wanted {
            page_count += 1;
            let base = record + PAGE_LEVELS_AT;
            offsets.extend(difficulties.iter().filter(|&&d| (d as usize) < DIFFICULTIES).map(|&d| base + d as usize * 2));
        }
    }
    Ok((offsets, page_count))
}

/// Entry 3: actor rows, the category records and the costume (variant) records.
pub const COSTUMES_ENTRY: usize = 3;
pub const ACTOR_ROW_SIZE: usize = 0x44;
pub const MAX_ACTOR: u32 = 0x2d8;
/// The costume list of `actor`; `0xffff` is an empty position.
pub const COSTUME_LIST_START: usize = 0x18;
pub const COSTUME_LIST_LEN: usize = 14;
/// Only list positions 0 to 3 reach the costume menu.
pub const COSTUME_MENU_SLOTS: usize = 4;
/// The list's entry count.
pub const COSTUME_COUNT_AT: usize = 0x38;
/// The actor's category.
pub const ACTOR_CATEGORY_AT: usize = 0x06;
/// Non-zero rows are skipped by the costume prompt.
pub const ACTOR_PROMPT_OFF_AT: usize = 0x3c;
pub const MAX_CATEGORY: u16 = 0x67;
/// Category record flags `u16`; bit 0 lets the prompt use the row.
pub const CATEGORY_FLAGS_START: usize = 0xc684;
pub const CATEGORY_RECORD_SIZE: usize = 0x34;
pub const VARIANTS_START: usize = 0xdb74;
pub const VARIANT_RECORD_SIZE: usize = 0x20;
pub const VARIANT_COUNT: u32 = 0x2c0;
pub const VARIANT_FLAGS_AT: usize = 0x14;
/// The record's `u16` fields a `costume_add` block may set.
pub const VARIANT_U16_FIELDS: [(&str, usize); 4] =
    [("rec02", 0x02), ("rec04", 0x04), ("preview", 0x06), ("rec08", 0x08)];

pub fn variant_field_offset(variant: u32, field: usize) -> usize {
    VARIANTS_START + variant as usize * VARIANT_RECORD_SIZE + field
}
/// Variant flag bit 0: the variant exists.
pub const VARIANT_EXISTS: u8 = 0x01;
pub const VARIANT_OFFERED: u8 = 0x04;

/// The playable actor rows and their names.
pub const CHARACTER_NAMES: &[(u32, &str)] = &[
    (0, "Luffy"), (1, "Zoro"), (3, "Usopp"), (4, "Sanji"), (9, "Ace"), (10, "Hancock"),
    (11, "Jimbei"), (12, "Whitebeard"), (13, "Buggy"), (14, "Mihawk"), (15, "Crocodile"),
    (16, "Teach"), (18, "Kizaru"), (19, "Aokiji"), (20, "Akainu"), (23, "Smoker"), (24, "Marco"),
    (26, "Law"), (27, "Doflamingo"), (28, "Tashigi"), (30, "Fujitora"), (31, "Sabo"),
    (32, "Lucci"), (35, "Ivankov"), (36, "Shanks"), (37, "Bartolomeo"), (38, "Cavendish"),
    (40, "Carrot"), (41, "Reiju"), (42, "Ichiji"), (43, "Niji"), (44, "Yonji"), (45, "Bege"),
    (46, "Big Mom"), (47, "Katakuri"), (48, "Kaido"), (49, "Kid"), (50, "Hawkins"),
    (51, "Luffy (New World)"), (52, "Zoro (New World)"), (53, "Nami (New World)"),
    (54, "Usopp (New World)"), (55, "Sanji (New World)"), (56, "Chopper (New World)"),
    (57, "Robin (New World)"), (58, "Franky (New World)"), (59, "Brook (New World)"),
    (60, "Smoothie"), (61, "Cracker"), (62, "Judge"), (63, "Drake"), (64, "Killer"),
    (65, "Urouge"), (66, "Okiku"), (67, "Kin'emon"), (68, "Oden"),
    (69, "Luffy (Onigashima Battle)"), (70, "Kaido (Onigashima Battle)"), (71, "Yamato"),
    (72, "Uta (Film: Red)"), (73, "Shanks (Film: Red)"), (74, "Koby (Film: Red)"), (75, "Roger"),
    (76, "Garp (Hero of the Marines)"), (77, "Rayleigh (Roger Pirates First Mate)"),
    (78, "Lucci (CP0)"), (79, "Bonney"), (80, "S-Snake"), (81, "Eneru"), (82, "Z"), (83, "King"),
];

pub fn character_actor(name: &str) -> Option<u32> {
    CHARACTER_NAMES
        .iter()
        .find(|(_, known)| *known == name)
        .map(|(actor, _)| *actor)
}

pub fn costume_list_offset(actor: u32, slot: usize) -> usize {
    actor as usize * ACTOR_ROW_SIZE + COSTUME_LIST_START + 2 * slot
}

pub fn costume_count_offset(actor: u32) -> usize {
    actor as usize * ACTOR_ROW_SIZE + COSTUME_COUNT_AT
}

pub fn variant_flags_offset(variant: u32) -> usize {
    VARIANTS_START + variant as usize * VARIANT_RECORD_SIZE + VARIANT_FLAGS_AT
}

/// One actor's costume row read from entry 3.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct CostumeRow {
    pub actor: u32,
    pub list: [u16; COSTUME_LIST_LEN],
    pub count: u16,
    pub category: u16,
    pub prompt_off: u16,
}

impl CostumeRow {
    pub fn read(entry: &[u8], actor: u32) -> Result<Self, String> {
        check_costumes(entry)?;
        if actor > MAX_ACTOR {
            return Err(format!("actor {actor} is out of range; actors are 0..{MAX_ACTOR}"));
        }
        let base = actor as usize * ACTOR_ROW_SIZE;
        let mut list = [0xffffu16; COSTUME_LIST_LEN];
        for (slot, value) in list.iter_mut().enumerate() {
            *value = read_uint(entry, costume_list_offset(actor, slot), 2)? as u16;
        }
        Ok(Self {
            actor,
            list,
            count: read_uint(entry, costume_count_offset(actor), 2)? as u16,
            category: read_uint(entry, base + ACTOR_CATEGORY_AT, 2)? as u16,
            prompt_off: read_uint(entry, base + ACTOR_PROMPT_OFF_AT, 2)? as u16,
        })
    }

    /// Non-empty positions.
    pub fn filled(&self) -> usize {
        self.list.iter().filter(|&&value| value != 0xffff).count()
    }
}

pub fn category_flags(entry: &[u8], category: u16) -> Result<u16, String> {
    if category > MAX_CATEGORY {
        return Err(format!("category {category} is above 0x{MAX_CATEGORY:x}"));
    }
    Ok(read_uint(entry, CATEGORY_FLAGS_START + category as usize * CATEGORY_RECORD_SIZE, 2)? as u16)
}

pub fn variant_flags(entry: &[u8], variant: u32) -> Result<u8, String> {
    if variant >= VARIANT_COUNT {
        return Err(format!("variant {variant} is above 0x{:x}", VARIANT_COUNT - 1));
    }
    Ok(read_uint(entry, variant_flags_offset(variant), 1)? as u8)
}

pub fn check_costumes(entry: &[u8]) -> Result<(), String> {
    let want = VARIANTS_START + VARIANT_COUNT as usize * VARIANT_RECORD_SIZE;
    if entry.len() < want {
        return Err(format!(
            "entry 3 is {} bytes, shorter than its 0x{:x} costume records end ({want})",
            entry.len(),
            VARIANT_COUNT
        ));
    }
    Ok(())
}

pub fn find_hit_row(entry: &[u8], move_id: u32) -> Result<usize, String> {
    let rows = read_u32(entry, 0)? as usize;
    if HITS_START + rows * HIT_ROW_SIZE > entry.len() {
        return Err(format!(
            "entry 64 says {rows} rows but has {} bytes",
            entry.len()
        ));
    }
    let hits: Vec<usize> = (0..rows)
        .map(|row| HITS_START + row * HIT_ROW_SIZE)
        .filter(|&base| read_u32(entry, base).ok() == Some(move_id))
        .collect();
    match hits.as_slice() {
        [base] => Ok(*base),
        _ => Err(format!(
            "entry 64: {} rows for move 0x{move_id:x}, expected 1",
            hits.len()
        )),
    }
}

/// Entry 59: a row count, 12 more header bytes, then 192-byte rows.
pub const ATTACKS_START: usize = 16;
pub const ATTACK_ROW_SIZE: usize = 192;

pub fn find_attack_row(entry: &[u8], attack_id: u32) -> Result<usize, String> {
    let rows = read_u32(entry, 0)? as usize;
    if ATTACKS_START + rows * ATTACK_ROW_SIZE > entry.len() {
        return Err(format!(
            "entry 59 says {rows} rows but has {} bytes",
            entry.len()
        ));
    }
    let hits: Vec<usize> = (0..rows)
        .map(|row| ATTACKS_START + row * ATTACK_ROW_SIZE)
        .filter(|&base| read_u32(entry, base).ok() == Some(attack_id))
        .collect();
    match hits.as_slice() {
        [base] => Ok(*base),
        _ => Err(format!(
            "entry 59: {} rows for attack 0x{attack_id:x}, expected 1",
            hits.len()
        )),
    }
}

/// Entry 60: a row count, 12 more header bytes, then 48-byte rows `{attack, index, ...}`.
pub const LAUNCHES_ENTRY: usize = 60;
pub const LAUNCH_ROW_SIZE: usize = 48;

/// Entries 60, 61 and 62 hold rows keyed by an entry 59 attack id.
pub const CHILD_ENTRIES: [usize; 3] = [60, 61, 62];
/// Entries 60 to 63.
pub const LINKED_ENTRIES: [usize; 4] = [60, 61, 62, 63];

pub fn keyed_row_size(entry: usize) -> Option<usize> {
    match entry {
        ATTACKS_ENTRY => Some(ATTACK_ROW_SIZE),
        LAUNCHES_ENTRY => Some(LAUNCH_ROW_SIZE),
        61 | 62 => Some(16),
        63 => Some(48),
        HITS_ENTRY => Some(HIT_ROW_SIZE),
        _ => None,
    }
}

/// Entries 59 to 64: 16-byte header whose first word is the row count, then rows sorted by word 0.
pub struct KeyedRows {
    pub entry: usize,
    pub row_size: usize,
    pub head: Vec<u8>,
    pub rows: Vec<Vec<u8>>,
}

impl KeyedRows {
    pub fn parse(entry: usize, bytes: &[u8]) -> Result<Self, String> {
        let row_size =
            keyed_row_size(entry).ok_or_else(|| format!("entry {entry} is not 59 to 64"))?;
        let count = read_u32(bytes, 0)? as usize;
        if 16 + count * row_size != bytes.len() {
            return Err(format!(
                "entry {entry} says {count} rows of {row_size} bytes but has {} bytes",
                bytes.len()
            ));
        }
        Ok(Self {
            entry,
            row_size,
            head: bytes[..16].to_vec(),
            rows: bytes[16..].chunks(row_size).map(<[u8]>::to_vec).collect(),
        })
    }

    pub fn key(row: &[u8]) -> u32 {
        u32::from_le_bytes(row[..4].try_into().unwrap())
    }

    /// The rows keyed `key`, in table order.
    pub fn rows_for(&self, key: u32) -> Vec<&Vec<u8>> {
        self.rows.iter().filter(|row| Self::key(row) == key).collect()
    }

    /// Inserts `rows` (all keyed alike, a key the table lacks) before the first larger key.
    pub fn insert(&mut self, rows: Vec<Vec<u8>>) -> Result<(), String> {
        let Some(first) = rows.first() else {
            return Ok(());
        };
        let key = Self::key(first);
        if rows.iter().any(|row| Self::key(row) != key || row.len() != self.row_size) {
            return Err(format!("entry {}: rows to add differ in key or size", self.entry));
        }
        if self.rows.iter().any(|row| Self::key(row) == key) {
            return Err(format!("entry {} already has rows for 0x{key:x}", self.entry));
        }
        let at = self
            .rows
            .iter()
            .position(|row| Self::key(row) > key)
            .unwrap_or(self.rows.len());
        self.rows.splice(at..at, rows);
        Ok(())
    }

    /// Inserts one whole row.
    pub fn add_row(&mut self, row: Vec<u8>) -> Result<(), String> {
        if row.len() != self.row_size {
            return Err(format!(
                "entry {}: row is {} bytes, expected {}",
                self.entry,
                row.len(),
                self.row_size
            ));
        }
        let key = Self::key(&row);
        if matches!(self.entry, 60 | 61 | 62) {
            if self.entry == 60
                && self
                    .rows
                    .iter()
                    .any(|old| Self::key(old) == key && old[4..8] == row[4..8])
            {
                let index = u32::from_le_bytes(row[4..8].try_into().unwrap());
                return Err(format!(
                    "entry 60 already has a row for 0x{key:x} with index {index}"
                ));
            }
            let at = self
                .rows
                .iter()
                .rposition(|old| Self::key(old) == key)
                .map(|at| at + 1)
                .or_else(|| self.rows.iter().position(|old| Self::key(old) > key))
                .unwrap_or(self.rows.len());
            self.rows.insert(at, row);
            return Ok(());
        }
        if self.rows.iter().any(|old| Self::key(old) == key) {
            return Err(format!(
                "entry {} already has a row for 0x{key:x}",
                self.entry
            ));
        }
        let at = self
            .rows
            .iter()
            .position(|old| Self::key(old) > key)
            .unwrap_or(self.rows.len());
        self.rows.insert(at, row);
        Ok(())
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.head.clone();
        out[..4].copy_from_slice(&(self.rows.len() as u32).to_le_bytes());
        for row in &self.rows {
            out.extend_from_slice(row);
        }
        out
    }
}

pub fn find_field(fields: &[Field], name: &str, table: &str) -> Result<Field, String> {
    fields
        .iter()
        .copied()
        .find(|field| field.name == name)
        .ok_or_else(|| {
            let names = fields
                .iter()
                .map(|field| field.name)
                .collect::<Vec<_>>()
                .join(", ");
            format!("{table} has no field {name:?} (fields: {names})")
        })
}

pub fn slot_for_index(slot_index: u32) -> Option<u32> {
    match slot_index {
        0..=24 => Some(310 + slot_index),
        25..=49 => Some(410 + slot_index - 25),
        _ => None,
    }
}

pub fn skill_row_count(entry: &[u8]) -> usize {
    (entry.len() / SKILL_ROW_SIZE).min(SKILL_ROWS)
}

pub fn skill_row_offset(entry: &[u8], row: usize) -> Result<usize, String> {
    if row >= skill_row_count(entry) {
        return Err(format!(
            "entry 0 has {} rows, row {row} is out of range",
            skill_row_count(entry)
        ));
    }
    Ok(row * SKILL_ROW_SIZE)
}

pub fn check_skill19(entry: &[u8]) -> Result<(), String> {
    let want = SKILL19_ROWS * SKILL19_ROW_SIZE;
    if entry.len() < SKILL19_START + want {
        return Err(format!(
            "entry 19 is {} bytes, shorter than its {SKILL19_ROWS} rows of 0x{SKILL19_ROW_SIZE:x} bytes ({want})",
            entry.len()
        ));
    }
    Ok(())
}

pub fn skill19_row_offset(entry: &[u8], skill: u32) -> Result<usize, String> {
    check_skill19(entry)?;
    if skill as usize >= SKILL19_ROWS {
        return Err(format!(
            "entry 19: skill {skill} is out of range; the table has skills 0..{}",
            SKILL19_ROWS - 1
        ));
    }
    Ok(SKILL19_START + skill as usize * SKILL19_ROW_SIZE)
}

/// The entry 50 row a skill's `effect` word names; `None` when the word is `0xffff`.
pub fn skill19_effect_row(skill19: &[u8], skill: u32) -> Result<Option<usize>, String> {
    let base = skill19_row_offset(skill19, skill)?;
    let effect = find_field(SKILL19_FIELDS, "effect", "entry 19")?;
    let word = read_field(skill19, base, effect)?;
    if word == 0xffff {
        return Ok(None);
    }
    if word as usize >= EFFECT_ROWS {
        return Err(format!(
            "entry 19: skill {skill} names effect row {word}, past entry 50's {EFFECT_ROWS} rows"
        ));
    }
    Ok(Some(word as usize))
}

pub fn check_effect(entry: &[u8]) -> Result<(), String> {
    let want = EFFECT_START + EFFECT_ROWS * EFFECT_ROW_SIZE;
    if entry.len() < want {
        return Err(format!(
            "entry 50 is {} bytes, shorter than its header plus {EFFECT_ROWS} rows of 0x{EFFECT_ROW_SIZE:x} bytes ({want})",
            entry.len()
        ));
    }
    Ok(())
}

pub fn effect_row_offset(entry: &[u8], row: u32) -> Result<usize, String> {
    check_effect(entry)?;
    if row as usize >= EFFECT_ROWS {
        return Err(format!(
            "entry 50: row {row} is out of range; the table has rows 0..{}",
            EFFECT_ROWS - 1
        ));
    }
    Ok(EFFECT_START + row as usize * EFFECT_ROW_SIZE)
}

pub fn check_growth(entry: &[u8]) -> Result<(), String> {
    for node in 0..GROWTH_NODE_COUNT {
        let offset = GROWTH_NODES_START + node * GROWTH_NODE_SIZE;
        if read_u32(entry, offset)? as usize != node {
            return Err(format!(
                "entry 17: node id at 0x{offset:x} is not {node}; layout differs from the one this tool knows"
            ));
        }
    }
    Ok(())
}

pub fn growth_node_offsets(entry: &[u8]) -> impl Iterator<Item = usize> + '_ {
    (0..GROWTH_NODE_COUNT)
        .map(|node| GROWTH_NODES_START + node * GROWTH_NODE_SIZE)
        .filter(move |offset| offset + GROWTH_NODE_SIZE <= entry.len())
}

/// The one node on growth map `map` that holds entry 0 row `skill_row`.
pub fn find_growth_node(entry: &[u8], map: u32, skill_row: u32) -> Result<usize, String> {
    let hits: Vec<usize> = growth_node_offsets(entry)
        .filter(|&offset| {
            read_u32(entry, offset + 4) == Ok(map)
                && read_u32(entry, offset + 0x10) == Ok(skill_row)
        })
        .collect();
    match hits.as_slice() {
        [offset] => Ok(*offset),
        _ => Err(format!(
            "growth map {map} skill row {skill_row}: {} nodes, want 1",
            hits.len()
        )),
    }
}

pub fn read_field(bytes: &[u8], base: usize, field: Field) -> Result<u32, String> {
    read_uint(bytes, base + field.offset, field.width)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct FormGroupRow {
    pub group: u32,
    pub actor: u32,
    pub w2: u32,
    pub w3: u32,
}

pub struct FormGroups {
    pub head_rest: [u32; 3],
    pub rows: Vec<FormGroupRow>,
}

impl FormGroups {
    pub fn parse(entry: &[u8]) -> Result<Self, String> {
        let count = read_u32(entry, 0)? as usize;
        let mut rows = Vec::with_capacity(count);
        for index in 0..count {
            let base = FORM_GROUP_ROW_SIZE + index * FORM_GROUP_ROW_SIZE;
            rows.push(FormGroupRow {
                group: read_u32(entry, base)?,
                actor: read_u32(entry, base + 4)?,
                w2: read_u32(entry, base + 8)?,
                w3: read_u32(entry, base + 12)?,
            });
        }
        Ok(Self {
            head_rest: [
                read_u32(entry, 4)?,
                read_u32(entry, 8)?,
                read_u32(entry, 12)?,
            ],
            rows,
        })
    }

    /// Adds `{group, actor, 0, 0}` after the group's last row.
    pub fn add(&mut self, group: u32, actor: u32) -> Result<bool, String> {
        let row = FormGroupRow {
            group,
            actor,
            w2: 0,
            w3: 0,
        };
        if self.rows.contains(&row) {
            return Ok(false);
        }
        let last = self
            .rows
            .iter()
            .rposition(|existing| existing.group == group)
            .ok_or_else(|| format!("group {group} is not in entry 67"))?;
        self.rows.insert(last + 1, row);
        Ok(true)
    }

    pub fn to_bytes(&self) -> Vec<u8> {
        let mut out = Vec::with_capacity(FORM_GROUP_ROW_SIZE * (self.rows.len() + 1));
        out.extend_from_slice(&(self.rows.len() as u32).to_le_bytes());
        for value in self.head_rest {
            out.extend_from_slice(&value.to_le_bytes());
        }
        for row in &self.rows {
            for value in [row.group, row.actor, row.w2, row.w3] {
                out.extend_from_slice(&value.to_le_bytes());
            }
        }
        out
    }
}
