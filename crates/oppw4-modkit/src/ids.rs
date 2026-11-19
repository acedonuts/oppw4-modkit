//! Is an id free?

use std::collections::{BTreeMap, BTreeSet, HashSet};

use crate::{
    container::{read_u32, LinkData},
    moveset::{Moveset, RECORD_SIZES, SECTION_COUNT},
};

pub const FIRST_MOVESET: usize = 68;
pub const LAST_MOVESET: usize = 267;

const GLOBAL_TABLES: [(usize, usize); 6] = [(59, 192), (60, 48), (61, 16), (62, 16), (63, 48), (64, 96)];

fn for_each_word(
    linkdata: &LinkData,
    mut visit: impl FnMut(&dyn Fn() -> String, u32),
) -> Result<(), String> {
    for (entry, row_size) in GLOBAL_TABLES {
        if entry >= linkdata.len() {
            continue;
        }
        let bytes = linkdata.entry(entry)?;
        if bytes.is_empty() {
            continue;
        }
        let count = read_u32(&bytes, 0)? as usize;
        if 16 + count * row_size != bytes.len() {
            return Err(format!(
                "entry {entry} says {count} rows of {row_size} bytes but has {} bytes",
                bytes.len()
            ));
        }
        for (index, row) in bytes[16..].chunks(row_size).enumerate() {
            let key = read_u32(row, 0)?;
            for (word, chunk) in row.chunks(4).enumerate() {
                let value = u32::from_le_bytes(chunk.try_into().unwrap());
                visit(&|| format!("entry {entry} row {index} (key 0x{key:x}) w{word}"), value);
            }
        }
    }
    for entry in FIRST_MOVESET..=LAST_MOVESET.min(linkdata.len().saturating_sub(1)) {
        let bytes = linkdata.entry(entry)?;
        if bytes.is_empty() {
            continue;
        }
        let moveset =
            Moveset::parse(&bytes).map_err(|error| format!("moveset entry {entry}: {error}"))?;
        for section in 0..SECTION_COUNT {
            if RECORD_SIZES[section] == 0 {
                continue;
            }
            for (index, record) in moveset.table(section)?.records.iter().enumerate() {
                for (word, chunk) in record.chunks(4).enumerate() {
                    let value = u32::from_le_bytes(chunk.try_into().unwrap());
                    visit(&|| format!("entry {entry} s{section} record {index} w{word}"), value);
                }
            }
        }
    }
    Ok(())
}

/// Every place each id appears; an empty list means the id is free.
pub fn find_uses(linkdata: &LinkData, ids: &[u32]) -> Result<BTreeMap<u32, Vec<String>>, String> {
    let wanted: BTreeSet<u32> = ids.iter().copied().collect();
    let mut uses: BTreeMap<u32, Vec<String>> = wanted.iter().map(|&id| (id, Vec::new())).collect();
    for_each_word(linkdata, |place, value| {
        if wanted.contains(&value) {
            uses.get_mut(&value).unwrap().push(place());
        }
    })?;
    Ok(uses)
}

/// Every value used in entries 59-64 and the moveset entries.
pub fn used_ids(linkdata: &LinkData) -> Result<HashSet<u32>, String> {
    let mut used = HashSet::new();
    for_each_word(linkdata, |_, value| {
        used.insert(value);
    })?;
    Ok(used)
}

/// The first `count` free ids from `start` upward in steps of `step`.
pub fn free_ids(linkdata: &LinkData, start: u32, count: usize, step: u32) -> Result<Vec<u32>, String> {
    if step == 0 {
        return Err("step must be at least 1".to_string());
    }
    let mut used = HashSet::new();
    for_each_word(linkdata, |_, value| {
        used.insert(value);
    })?;
    let mut free = Vec::new();
    let mut id = start;
    while free.len() < count {
        if !used.contains(&id) {
            free.push(id);
        }
        id = id
            .checked_add(step)
            .ok_or_else(|| "ran out of ids below 0xffffffff".to_string())?;
    }
    Ok(free)
}
