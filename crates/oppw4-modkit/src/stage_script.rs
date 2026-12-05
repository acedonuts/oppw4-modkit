//! The stage-script container of entries 2426 to 2625: six sections, the last one holding the
//! script blocks. Sections 0 to 4 are kept as read; section 5 is decoded into blocks.

use std::ops::RangeInclusive;

use serde::Deserialize;

use crate::container::read_u32;

pub const SCRIPT_ENTRIES: RangeInclusive<usize> = 2426..=2625;
const SECTIONS: usize = 6;
pub const RECORD_SIZE: usize = 32;
const BLOCK_HEADER: usize = 12;

pub type Record = [u8; RECORD_SIZE];

/// Which list of a block a record is in.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum ScriptRecord {
    Effect,
    Condition,
}

impl ScriptRecord {
    pub fn name(self) -> &'static str {
        match self {
            Self::Effect => "effect",
            Self::Condition => "condition",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Block {
    pub parent: u32,
    pub key: u32,
    pub flags: [u8; 2],
    pub conditions: Vec<Record>,
    pub effects: Vec<Record>,
}

impl Block {
    pub fn records(&self, kind: ScriptRecord) -> &[Record] {
        match kind {
            ScriptRecord::Effect => &self.effects,
            ScriptRecord::Condition => &self.conditions,
        }
    }

    pub fn records_mut(&mut self, kind: ScriptRecord) -> &mut Vec<Record> {
        match kind {
            ScriptRecord::Effect => &mut self.effects,
            ScriptRecord::Condition => &mut self.conditions,
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Script {
    /// Sections 0 to 4, as read.
    head: Vec<Vec<u8>>,
    pub blocks: Vec<Block>,
}

/// A block from the text of a recipe: `parent`, `key`, `flags`, then records as 64 hex digits each.
pub fn block_from_text(
    parent: u32,
    key: u32,
    flags: [u8; 2],
    conditions: &[String],
    effects: &[String],
) -> Result<Block, String> {
    for (name, list) in [("conditions", conditions), ("effects", effects)] {
        if list.len() > 255 {
            return Err(format!("{name} has {} records; a block holds at most 255 of each kind", list.len()));
        }
    }
    Ok(Block {
        parent,
        key,
        flags,
        conditions: conditions.iter().map(|text| record(text)).collect::<Result<_, _>>()?,
        effects: effects.iter().map(|text| record(text)).collect::<Result<_, _>>()?,
    })
}

/// One record: exactly 64 hex digits.
pub fn record(text: &str) -> Result<Record, String> {
    if text.len() != 2 * RECORD_SIZE || !text.is_ascii() {
        return Err(format!("record {text:?} is not 64 hex digits"));
    }
    let mut out = [0u8; RECORD_SIZE];
    for (index, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&text[2 * index..2 * index + 2], 16)
            .map_err(|_| format!("record {text:?} is not 64 hex digits"))?;
    }
    Ok(out)
}

/// The little-endian value of `width` bytes at `offset` of a record.
pub fn field(record: &Record, offset: usize, width: usize) -> u32 {
    let mut bytes = [0u8; 4];
    bytes[..width].copy_from_slice(&record[offset..offset + width]);
    u32::from_le_bytes(bytes)
}

fn sections(data: &[u8]) -> Result<Vec<&[u8]>, String> {
    let count = read_u32(data, 0)? as usize;
    if count != SECTIONS {
        return Err(format!("section count {count}, expected {SECTIONS}"));
    }
    let mut out = Vec::new();
    let mut ranges = Vec::new();
    for index in 0..count {
        let off = read_u32(data, 4 + index * 8)? as usize;
        let size = read_u32(data, 8 + index * 8)? as usize;
        let end = off + size;
        if end > data.len() || off < 4 + count * 8 {
            return Err(format!("section {index} range 0x{off:x}..0x{end:x} is outside entry"));
        }
        ranges.push((off, end));
    }
    if ranges.last().map(|&(_, end)| end) != Some(data.len()) {
        return Err("section 5 does not end at entry end".to_string());
    }
    for (off, end) in ranges {
        out.push(&data[off..end]);
    }
    Ok(out)
}

pub fn decode(data: &[u8]) -> Result<Script, String> {
    let sections = sections(data)?;
    let raw = sections[SECTIONS - 1];
    if raw.len() < 4 {
        return Err("section 5 has no block count".to_string());
    }
    let count = read_u32(raw, 0)? as usize;
    let table_end = 4 + count * 4;
    if table_end > raw.len() {
        return Err("block offset table exceeds section 5".to_string());
    }
    let offsets: Vec<usize> = (0..count).map(|index| read_u32(raw, 4 + index * 4).map(|v| v as usize)).collect::<Result<_, _>>()?;
    let mut blocks = Vec::new();
    for (index, &start) in offsets.iter().enumerate() {
        let end = offsets.get(index + 1).copied().unwrap_or(raw.len());
        if start < table_end || end < start || end > raw.len() {
            return Err(format!("block {index} has invalid range"));
        }
        let block = &raw[start..end];
        if block.len() < BLOCK_HEADER {
            return Err(format!("block {index} is shorter than its header"));
        }
        let conditions_count = block[10] as usize;
        let effects_count = block[11] as usize;
        let expected = BLOCK_HEADER + (conditions_count + effects_count) * RECORD_SIZE;
        if block.len() != expected {
            return Err(format!("block {index}: {} unexplained bytes (expected {expected})", block.len() as isize - expected as isize));
        }
        let record_at = |at: usize| -> Record { block[at..at + RECORD_SIZE].try_into().unwrap() };
        let conditions = (0..conditions_count).map(|j| record_at(BLOCK_HEADER + j * RECORD_SIZE)).collect();
        let effects_at = BLOCK_HEADER + conditions_count * RECORD_SIZE;
        let effects = (0..effects_count).map(|j| record_at(effects_at + j * RECORD_SIZE)).collect();
        blocks.push(Block {
            parent: read_u32(block, 0)?,
            key: read_u32(block, 4)?,
            flags: [block[8], block[9]],
            conditions,
            effects,
        });
    }
    if !offsets.is_empty() && offsets[0] != table_end {
        return Err("bytes between block table and first block".to_string());
    }
    Ok(Script {
        head: sections[..SECTIONS - 1].iter().map(|section| section.to_vec()).collect(),
        blocks,
    })
}

pub fn encode(script: &Script) -> Vec<u8> {
    let mut section5 = (script.blocks.len() as u32).to_le_bytes().to_vec();
    section5.resize(4 + 4 * script.blocks.len(), 0);
    for (index, block) in script.blocks.iter().enumerate() {
        let at = section5.len() as u32;
        section5[4 + 4 * index..8 + 4 * index].copy_from_slice(&at.to_le_bytes());
        section5.extend_from_slice(&block.parent.to_le_bytes());
        section5.extend_from_slice(&block.key.to_le_bytes());
        section5.extend_from_slice(&block.flags);
        section5.push(block.conditions.len() as u8);
        section5.push(block.effects.len() as u8);
        for record in block.conditions.iter().chain(&block.effects) {
            section5.extend_from_slice(record);
        }
    }
    let mut raws: Vec<&[u8]> = script.head.iter().map(Vec::as_slice).collect();
    raws.push(&section5);
    let mut out = vec![0u8; 4 + SECTIONS * 8];
    out[..4].copy_from_slice(&(SECTIONS as u32).to_le_bytes());
    for (index, raw) in raws.iter().enumerate() {
        let off = out.len() as u32;
        out.extend_from_slice(raw);
        out[4 + index * 8..8 + index * 8].copy_from_slice(&off.to_le_bytes());
        out[8 + index * 8..12 + index * 8].copy_from_slice(&(raw.len() as u32).to_le_bytes());
    }
    out
}
