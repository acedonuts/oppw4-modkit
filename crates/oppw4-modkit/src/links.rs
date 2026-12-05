//! Link check: rows of a built moveset that point at moves, slots or condition rows the game
//! cannot resolve.

use std::{
    collections::{BTreeMap, HashSet},
    fmt,
};

use crate::{
    container::{read_u32, LinkData},
    ids::{FIRST_MOVESET, LAST_MOVESET},
    moveset::{record_words, Moveset},
};

pub const CONDITION_ENTRY: usize = 66;
const CONDITION_ROW: usize = 0x50;
const TABLE_HEAD: usize = 16;

/// The game's own "no move" id; vanilla section 0 rows play it.
pub const NO_MOVE: u32 = 0x5d7;
const NONE: u32 = 0xffff_ffff;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// A section 1 move id.
    Move,
    /// A section 1 move id or a section 0 row's w0.
    Owner,
    /// A section 0 row's w1.
    Slot,
    /// An entry 66 row id.
    Condition,
}

const LINKS: &[(usize, usize, Kind, &str)] = &[
    (0, 3, Kind::Move, "linked move"),
    (7, 2, Kind::Slot, "target slot"),
    (7, 8, Kind::Condition, "condition 1"),
    (7, 9, Kind::Condition, "condition 2"),
    (9, 0, Kind::Owner, "owner"),
    (9, 3, Kind::Move, "branch target"),
    (9, 4, Kind::Move, "current action"),
    (9, 9, Kind::Condition, "condition 1"),
    (9, 10, Kind::Condition, "condition 2"),
    (10, 2, Kind::Slot, "transfer slot"),
    (10, 6, Kind::Condition, "condition 1"),
    (10, 7, Kind::Condition, "condition 2"),
    (12, 0, Kind::Owner, "owner"),
    (12, 3, Kind::Move, "replacement"),
    (12, 4, Kind::Move, "base action"),
    (12, 6, Kind::Condition, "condition 1"),
    (12, 7, Kind::Condition, "condition 2"),
];

/// Vanilla rows whose links do not resolve, by (entry, section, w0); the game ships them, so the
/// check lets them through. Section 9 rows of entry 106 whose owner no section 0 row or move
/// carries, so the linker never attaches them; section 12 rows whose replacement and base action
/// both have no section 1 record, so the selector's null `+0x40` test skips them.
const VANILLA_UNRESOLVED: &[(usize, usize, u32)] = &[
    (106, 9, 0x9bb6),
    (106, 9, 0x9bc0),
    (217, 12, 0x1311),
    (235, 12, 0xaec2c),
    (250, 12, 0xb2656),
    (251, 12, 0xb2a98),
    (251, 12, 0xb2a99),
    (251, 12, 0xb2aca),
    (251, 12, 0xb2ad4),
    (251, 12, 0xb2ade),
    (251, 12, 0xb2adf),
    (251, 12, 0xb2ae0),
    (252, 12, 0xb2c05),
    (252, 12, 0xb2c06),
    (253, 12, 0xb2fed),
];

/// The slots vanilla section 0 rows give the "no move" link: 20 rows in entries 68, 215, 219 and 234,
/// none of them a section 7 target. A mod that puts 0x5d7 on any other slot, or on a slot a press
/// reaches, leaves the game a null action record when the slot is called.
const VANILLA_NO_MOVE_SLOTS: &[u32] = &[0x136, 0x137, 0x138, 0x13a, 0x13e, 0x13f, 0x19c, 0x19d, 0x19e, 0x19f];

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Finding {
    pub entry: usize,
    pub section: usize,
    pub row: usize,
    pub words: Vec<u32>,
    pub reason: String,
}

impl fmt::Display for Finding {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let words: Vec<String> = self.words.iter().map(|word| format!("0x{word:x}")).collect();
        write!(
            f,
            "entry {} section {} row {} [{}]: {}",
            self.entry,
            self.section,
            self.row,
            words.join(", "),
            self.reason
        )
    }
}

/// The row ids of an entry 66 payload.
pub fn condition_ids(payload: &[u8]) -> Result<HashSet<u32>, String> {
    let count = read_u32(payload, 0)? as usize;
    let end = TABLE_HEAD + count * CONDITION_ROW;
    if payload.len() < end {
        return Err(format!(
            "entry {CONDITION_ENTRY}: {count} rows of {CONDITION_ROW} bytes do not fit in {} bytes",
            payload.len()
        ));
    }
    payload[TABLE_HEAD..end]
        .chunks(CONDITION_ROW)
        .map(|row| read_u32(row, 0))
        .collect()
}

fn keys(moveset: &Moveset, section: usize, word: usize) -> Result<HashSet<u32>, String> {
    Ok(moveset
        .table(section)?
        .records
        .iter()
        .map(|record| record_words(record)[word])
        .collect())
}

/// Every unresolved link in one moveset payload.
pub fn check_moveset(
    entry: usize,
    payload: &[u8],
    conditions: &HashSet<u32>,
) -> Result<Vec<Finding>, String> {
    let moveset = Moveset::parse(payload)?;
    let moves = keys(&moveset, 1, 0)?;
    let slot_moves = keys(&moveset, 0, 0)?;
    let slots = keys(&moveset, 0, 1)?;
    let targets = keys(&moveset, 7, 2)?;
    let mut findings = Vec::new();
    for section in [0, 7, 9, 10, 12] {
        let links: Vec<_> = LINKS.iter().filter(|link| link.0 == section).collect();
        for (row, record) in moveset.table(section)?.records.iter().enumerate() {
            let words = record_words(record);
            if VANILLA_UNRESOLVED.contains(&(entry, section, words[0])) {
                continue;
            }
            let mut reasons = Vec::new();
            if section == 0 && words[3] == NO_MOVE {
                if targets.contains(&words[1]) {
                    reasons.push(format!(
                        "w3 linked move 0x{NO_MOVE:x} on slot 0x{:x}, which a section 7 row targets",
                        words[1]
                    ));
                } else if !VANILLA_NO_MOVE_SLOTS.contains(&words[1]) {
                    reasons.push(format!(
                        "w3 linked move 0x{NO_MOVE:x} on slot 0x{:x}, which vanilla never gives 0x{NO_MOVE:x}",
                        words[1]
                    ));
                }
            }
            for &&(_, word, kind, name) in &links {
                let value = words[word];
                if value == NONE {
                    continue;
                }
                // Vanilla: 29 section 12 rows name a base action with no record while their
                // replacement resolves; the swap installs the replacement.
                if section == 12 && word == 4 && moves.contains(&words[3]) {
                    continue;
                }
                let reason = match kind {
                    Kind::Move if value != NO_MOVE && !moves.contains(&value) => {
                        Some("has no section 1 record")
                    }
                    Kind::Owner if !moves.contains(&value) && !slot_moves.contains(&value) => {
                        Some("is neither a section 1 move nor a section 0 w0")
                    }
                    Kind::Slot if !slots.contains(&value) => Some("has no section 0 row (w1)"),
                    Kind::Condition if !conditions.contains(&value) => {
                        Some("has no entry 66 row")
                    }
                    _ => None,
                };
                if let Some(reason) = reason {
                    reasons.push(format!("w{word} {name} 0x{value:x} {reason}"));
                }
            }
            if !reasons.is_empty() {
                findings.push(Finding {
                    entry,
                    section,
                    row,
                    words: words.clone(),
                    reason: reasons.join("; "),
                });
            }
        }
    }
    Ok(findings)
}

/// Checks `entries` of `linkdata`, taking an entry's bytes from `payloads` when it is there.
pub fn check_entries(
    linkdata: &LinkData,
    payloads: &BTreeMap<usize, Vec<u8>>,
    entries: &[usize],
) -> Result<Vec<Finding>, String> {
    let read = |entry: usize| match payloads.get(&entry) {
        Some(bytes) => Ok(bytes.clone()),
        None => linkdata.entry(entry),
    };
    let conditions = condition_ids(&read(CONDITION_ENTRY)?)?;
    let mut findings = Vec::new();
    for &entry in entries {
        let payload = read(entry)?;
        if payload.is_empty() {
            continue;
        }
        findings.extend(
            check_moveset(entry, &payload, &conditions)
                .map_err(|error| format!("entry {entry}: {error}"))?,
        );
    }
    Ok(findings)
}

/// Every moveset entry the container holds.
pub fn moveset_entries(linkdata: &LinkData) -> Vec<usize> {
    (FIRST_MOVESET..=LAST_MOVESET.min(linkdata.len().saturating_sub(1))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::moveset::{RECORD_SIZES, SECTION_COUNT};

    fn payload(rows: &[(usize, Vec<u32>)]) -> Vec<u8> {
        let mut sections: Vec<Vec<u8>> = vec![vec![0; TABLE_HEAD]; SECTION_COUNT];
        for (section, words) in rows {
            let mut record = vec![0u8; RECORD_SIZES[*section]];
            for (index, word) in words.iter().enumerate() {
                record[index * 4..index * 4 + 4].copy_from_slice(&word.to_le_bytes());
            }
            let table = &mut sections[*section];
            let count = u32::from_le_bytes(table[..4].try_into().unwrap()) + 1;
            table[..4].copy_from_slice(&count.to_le_bytes());
            table.extend_from_slice(&record);
        }
        Moveset { sections }.to_binary()
    }

    fn base() -> Vec<(usize, Vec<u32>)> {
        vec![
            (0, vec![0x100, 0x10, 0, 0x200]),
            (0, vec![0x101, 0x137, 0, NO_MOVE]),
            (1, vec![0x200]),
            (1, vec![0x201]),
        ]
    }

    fn check(extra: &[(usize, Vec<u32>)]) -> Vec<Finding> {
        let mut rows = base();
        rows.extend_from_slice(extra);
        let conditions = HashSet::from([0x6]);
        check_moveset(68, &payload(&rows), &conditions).unwrap()
    }

    #[test]
    fn clean_rows_pass() {
        let s9 = vec![0x100, 0, 0, 0x201, 0x200, NONE, 0, 0, 0, 0x6, NONE, 0, 0, 0, 0, 0];
        let s12 = vec![0x200, 0, 0, 0x201, 0x200, 0, 0x6, NONE, 0, 0, 0, 0];
        let s7 = vec![0, 0, 0x10, 0, 0, 0, 0, 0, NONE, NONE, 0, 0, 0, 0, 0, 0];
        assert!(check(&[(9, s9), (12, s12), (7, s7)]).is_empty());
    }

    #[test]
    fn move_without_record() {
        let found = check(&[(0, vec![0x102, 0x12, 0, 0x999])]);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].section, found[0].row), (0, 2));
        assert!(found[0].reason.contains("w3 linked move 0x999 has no section 1 record"));
        let s9 = vec![0x100, 0, 0, 0x998, 0x200, NONE, 0, 0, 0, NONE, NONE, 0, 0, 0, 0, 0];
        assert!(check(&[(9, s9)])[0].reason.contains("w3 branch target 0x998"));
    }

    #[test]
    fn replacement_without_record_but_base_allowed() {
        let missing = vec![0x200, 0, 0, 0x997, 0x200, 0, NONE, NONE, 0, 0, 0, 0];
        assert!(check(&[(12, missing)])[0].reason.contains("w3 replacement 0x997"));
        let base_only = vec![0x200, 0, 0, 0x201, 0x996, 0, NONE, NONE, 0, 0, 0, 0];
        assert!(check(&[(12, base_only)]).is_empty());
    }

    #[test]
    fn owner_neither_move_nor_slot_key() {
        let s12 = vec![0x555, 0, 0, 0x201, 0x200, 0, NONE, NONE, 0, 0, 0, 0];
        let found = check(&[(12, s12)]);
        assert!(found[0].reason.contains("w0 owner 0x555 is neither"));
        let slot_key = vec![0x101, 0, 0, 0x201, 0x200, 0, NONE, NONE, 0, 0, 0, 0];
        assert!(check(&[(12, slot_key)]).is_empty());
    }

    #[test]
    fn slot_without_section_0_row() {
        let s7 = vec![0, 0, 0x44, 0, 0, 0, 0, 0, NONE, NONE, 0, 0, 0, 0, 0, 0];
        let found = check(&[(7, s7)]);
        assert_eq!(found[0].section, 7);
        assert!(found[0].reason.contains("w2 target slot 0x44 has no section 0 row"));
    }

    #[test]
    fn no_move_on_a_slot_vanilla_never_empties() {
        let found = check(&[(0, vec![0x102, 0x156, 0, NO_MOVE])]);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].section, found[0].row), (0, 2));
        assert!(found[0].reason.contains("slot 0x156, which vanilla never gives 0x5d7"));
    }

    #[test]
    fn no_move_on_a_slot_a_press_targets() {
        let s7 = vec![0, 0, 0x137, 0, 0, 0, 0, 0, NONE, NONE, 0, 0, 0, 0, 0, 0];
        let found = check(&[(7, s7)]);
        assert_eq!(found.len(), 1);
        assert_eq!((found[0].section, found[0].row), (0, 1));
        assert!(found[0].reason.contains("slot 0x137, which a section 7 row targets"));
    }

    #[test]
    fn condition_without_entry_66_row() {
        let s12 = vec![0x200, 0, 0, 0x201, 0x200, 0, 0x7, NONE, 0, 0, 0, 0];
        assert!(check(&[(12, s12)])[0].reason.contains("w6 condition 1 0x7 has no entry 66 row"));
    }

    #[test]
    fn condition_ids_read_entry_66() {
        let mut bytes = vec![0u8; TABLE_HEAD + 2 * CONDITION_ROW];
        bytes[..4].copy_from_slice(&2u32.to_le_bytes());
        bytes[TABLE_HEAD..TABLE_HEAD + 4].copy_from_slice(&0x6u32.to_le_bytes());
        bytes[TABLE_HEAD + CONDITION_ROW..TABLE_HEAD + CONDITION_ROW + 4].copy_from_slice(&0x27u32.to_le_bytes());
        assert_eq!(condition_ids(&bytes).unwrap(), HashSet::from([0x6, 0x27]));
    }

    #[test]
    fn vanilla_passes() {
        let Some(path) = std::env::var_os("OPPW4_LINKDATA_A") else {
            eprintln!("vanilla_passes: skipped, set OPPW4_LINKDATA_A to run it");
            return;
        };
        let linkdata = LinkData::open(std::path::Path::new(&path)).unwrap();
        let findings = check_entries(&linkdata, &BTreeMap::new(), &moveset_entries(&linkdata)).unwrap();
        let shown: Vec<String> = findings.iter().take(5).map(ToString::to_string).collect();
        assert!(findings.is_empty(), "{} findings: {shown:?}", findings.len());
    }
}
