//! Patches on the `blocks` and `parts` tables of `gamedata/tables.toml`.

use std::collections::BTreeMap;

use crate::{
    container::read_u32,
    gamedata::table::{Block, Kind, TableSpec},
    recipe::word_index,
    rows::{Op, RowPatch},
};

#[derive(Clone, Debug)]
pub(crate) enum BlockData {
    Raw(Vec<u8>),
    /// The names without their NUL.
    Names(Vec<Vec<u8>>),
}

#[derive(Clone, Debug)]
pub(crate) enum Shape {
    Blocks {
        spec: &'static TableSpec,
        first_block: usize,
        blocks: Vec<BlockData>,
    },
    Parts {
        spec: &'static TableSpec,
        bytes: Vec<u8>,
    },
}

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub(crate) enum Slot {
    Word { part: usize, row: usize, word: usize },
    Block(usize),
    Name { block: usize, index: usize },
    /// A name appended to a names block as name `index`; adds apply in index order.
    NameAdd { block: usize, index: usize },
    /// A name appended to a slot record at slot `index`; ordered after `Block`, so a whole-block
    /// replace applies first.
    SlotAdd { block: usize, index: u32 },
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) enum Value {
    Word(u32),
    Bytes(Vec<u8>),
    Name(Vec<u8>),
}

impl std::fmt::Display for Value {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            Value::Word(word) => write!(f, "0x{word:x}"),
            Value::Bytes(bytes) => write!(f, "a {}-byte block", bytes.len()),
            Value::Name(name) => write!(f, "{:?}", String::from_utf8_lossy(name)),
        }
    }
}

pub(crate) fn describe(spec: &TableSpec, slot: &Slot) -> String {
    match (slot, &spec.kind) {
        (Slot::Word { part, row, word }, Kind::Parts(parts)) => {
            format!("key {{part={},row={row}}} w{word}", parts[*part].name)
        }
        (Slot::Word { part, row, word }, _) => format!("part {part} row {row} w{word}"),
        (Slot::Block(block), _) => format!("key {{block={block}}}"),
        (Slot::Name { block, index }, _) => format!("key {{block={block}}} name {index}"),
        (Slot::NameAdd { block, index }, _) => format!("key {{block={block}}} added name {index}"),
        (Slot::SlotAdd { block, index }, _) => format!("key {{block={block}}} slot {index}"),
    }
}

fn encode_names(names: &[Vec<u8>], pad: bool) -> Vec<u8> {
    let mut out = (names.len() as u32).to_le_bytes().to_vec();
    let mut at = 4 + 8 * names.len();
    for name in names {
        out.extend_from_slice(&(at as u32).to_le_bytes());
        out.extend_from_slice(&((name.len() + 1) as u32).to_le_bytes());
        at += name.len() + 1;
    }
    for name in names {
        out.extend_from_slice(name);
        out.push(0);
    }
    if pad {
        out.resize(out.len().next_multiple_of(16), 0);
    }
    out
}

fn decode_names(table: usize, block: usize, bytes: &[u8], pad: bool) -> Result<Vec<Vec<u8>>, String> {
    let bad = |what: String| {
        format!("table {table} block {block}: {what}; layout differs from {{u32 n, n x {{offset from the block start, length incl. NUL}}, names back to back, zero padding to 16}}")
    };
    let n = read_u32(bytes, 0)? as usize;
    let pool = n
        .checked_mul(8)
        .and_then(|size| size.checked_add(4))
        .filter(|&pool| pool <= bytes.len())
        .ok_or_else(|| bad(format!("{n} names do not fit")))?;
    let mut at = pool;
    let mut names = Vec::with_capacity(n);
    for index in 0..n {
        let offset = read_u32(bytes, 4 + 8 * index)? as usize;
        let length = read_u32(bytes, 8 + 8 * index)? as usize;
        let name = bytes.get(offset..offset.saturating_add(length)).filter(|_| offset == at && length > 0);
        match name {
            Some(name) if name[length - 1] == 0 && !name[..length - 1].contains(&0) => {
                names.push(name[..length - 1].to_vec());
                at += length;
            }
            _ => return Err(bad(format!("name {index} at 0x{offset:x} length {length}"))),
        }
    }
    let padding = &bytes[at..];
    let want = if pad { at.next_multiple_of(16) - at } else { 0 };
    if padding.len() != want || padding.iter().any(|&byte| byte != 0) {
        return Err(bad(format!("{} bytes after the last name", padding.len())));
    }
    Ok(names)
}

/// The game keeps a slot mask in 64 bits.
pub(crate) const MAX_SLOTS: u32 = 64;

/// One entry-54 part-visibility record: name `i` is drawn when bit `slots[i]` of the slot mask is set.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct SlotRecord {
    pub(crate) flags: u32,
    pub(crate) word3: u32,
    pub(crate) slots: Vec<u32>,
    pub(crate) names: Vec<Vec<u8>>,
}

impl SlotRecord {
    pub(crate) fn decode(table: usize, block: usize, bytes: &[u8]) -> Result<Self, String> {
        let bad = |what: String| {
            format!("table {table} block {block}: {what}; layout differs from {{u32 flags, u32 0x10, u32 names offset, u32}}, {{u32 n, 3 x u32 0, n x u32 slot}} padded to 16, then n names")
        };
        let flags = read_u32(bytes, 0)?;
        let slots_at = read_u32(bytes, 4)? as usize;
        let names_at = read_u32(bytes, 8)? as usize;
        let word3 = read_u32(bytes, 12)?;
        if slots_at != 0x10 {
            return Err(bad(format!("slot list at 0x{slots_at:x}")));
        }
        let n = read_u32(bytes, 0x10)? as usize;
        if (0x14..0x20).step_by(4).any(|at| read_u32(bytes, at).ok() != Some(0)) {
            return Err(bad("the three words after the slot count are not zero".into()));
        }
        let end = n.checked_mul(4).and_then(|size| size.checked_add(0x20)).filter(|&end| end <= bytes.len());
        let Some(end) = end else {
            return Err(bad(format!("{n} slots do not fit")));
        };
        if names_at != end.next_multiple_of(16) || names_at > bytes.len() || bytes[end..names_at].iter().any(|&b| b != 0) {
            return Err(bad(format!("names at 0x{names_at:x}, slots end at 0x{end:x}")));
        }
        let slots = (0..n).map(|i| read_u32(bytes, 0x20 + 4 * i)).collect::<Result<Vec<u32>, String>>()?;
        let names = decode_names(table, block, &bytes[names_at..], true)?;
        if names.len() != n {
            return Err(bad(format!("{n} slots but {} names", names.len())));
        }
        Ok(Self { flags, word3, slots, names })
    }

    pub(crate) fn encode(&self) -> Vec<u8> {
        let end = 0x20 + 4 * self.slots.len();
        let names_at = end.next_multiple_of(16);
        let mut out = Vec::with_capacity(names_at + 64);
        for word in [self.flags, 0x10, names_at as u32, self.word3, self.slots.len() as u32, 0, 0, 0] {
            out.extend_from_slice(&word.to_le_bytes());
        }
        for slot in &self.slots {
            out.extend_from_slice(&slot.to_le_bytes());
        }
        out.resize(names_at, 0);
        out.extend_from_slice(&encode_names(&self.names, true));
        out
    }

    pub(crate) fn free_slot(&self) -> Option<u32> {
        (0..MAX_SLOTS).find(|slot| !self.slots.contains(slot))
    }

    pub(crate) fn check_slot(&self, table: usize, block: usize, index: u32) -> Result<(), String> {
        if index >= MAX_SLOTS {
            return Err(format!("table {table} key {{block={block}}}: slot {index} is past the {MAX_SLOTS}-bit mask"));
        }
        if self.slots.contains(&index) {
            return Err(format!("table {table} key {{block={block}}}: slot {index} is already used by the record"));
        }
        if self.slots.len() as u32 >= MAX_SLOTS {
            return Err(format!("table {table} key {{block={block}}}: the record already has {MAX_SLOTS} slots"));
        }
        Ok(())
    }
}

impl Shape {
    pub(crate) fn parse(spec: &'static TableSpec, bytes: &[u8]) -> Result<Self, String> {
        let table = spec.entry;
        match &spec.kind {
            Kind::Rows => Err(format!("table {table} is a rows table")),
            Kind::Blocks { first_block: 0, .. } => {
                let names = decode_names(table, 0, bytes, false)?;
                Ok(Shape::Blocks { spec, first_block: 0, blocks: vec![BlockData::Names(names)] })
            }
            Kind::Blocks { first_block, block } => {
                let first_block = *first_block;
                let count = read_u32(bytes, 0)? as usize;
                let offsets_end = count.saturating_mul(4).saturating_add(4);
                if offsets_end > first_block || first_block > bytes.len() {
                    return Err(format!(
                        "table {table}: {count} block offsets do not end before first_block 0x{first_block:x}"
                    ));
                }
                if bytes[offsets_end..first_block].iter().any(|&byte| byte != 0) {
                    return Err(format!("table {table}: the bytes before first_block 0x{first_block:x} are not zero padding"));
                }
                let mut offsets = Vec::with_capacity(count + 1);
                for at in 0..count {
                    offsets.push(read_u32(bytes, 4 + 4 * at)? as usize);
                }
                offsets.push(bytes.len());
                if count > 0 && offsets[0] != first_block {
                    return Err(format!(
                        "table {table}: block 0 is at 0x{:x}, the description says first_block 0x{first_block:x}",
                        offsets[0]
                    ));
                }
                if let Some(at) = offsets.windows(2).position(|pair| pair[0] > pair[1]) {
                    return Err(format!("table {table}: block {at} ends before it starts"));
                }
                let blocks = offsets
                    .windows(2)
                    .enumerate()
                    .map(|(at, pair)| {
                        let data = &bytes[pair[0]..pair[1]];
                        match block {
                            Block::Raw | Block::Slots => Ok(BlockData::Raw(data.to_vec())),
                            Block::Names => decode_names(table, at, data, true).map(BlockData::Names),
                        }
                    })
                    .collect::<Result<Vec<_>, String>>()?;
                Ok(Shape::Blocks { spec, first_block, blocks })
            }
            Kind::Parts(parts) => {
                if let Some(last) = parts.last() {
                    let end = last.start + last.count * last.row_size;
                    if end > bytes.len() {
                        return Err(format!("table {table}: part {} ends at 0x{end:x}, past the {} bytes", last.name, bytes.len()));
                    }
                }
                Ok(Shape::Parts { spec, bytes: bytes.to_vec() })
            }
        }
    }

    pub(crate) fn to_bytes(&self) -> Vec<u8> {
        match self {
            Shape::Blocks { first_block: 0, blocks, .. } => match blocks.first() {
                Some(BlockData::Names(names)) => encode_names(names, false),
                _ => unreachable!("a names-kind table holds exactly one names block"),
            },
            Shape::Blocks { first_block, blocks, .. } => {
                let encoded: Vec<Vec<u8>> = blocks
                    .iter()
                    .map(|block| match block {
                        BlockData::Raw(bytes) => bytes.clone(),
                        BlockData::Names(names) => encode_names(names, true),
                    })
                    .collect();
                let mut out = (encoded.len() as u32).to_le_bytes().to_vec();
                let mut at = *first_block;
                for block in &encoded {
                    out.extend_from_slice(&(at as u32).to_le_bytes());
                    at += block.len();
                }
                out.resize(*first_block, 0);
                for block in encoded {
                    out.extend_from_slice(&block);
                }
                out
            }
            Shape::Parts { bytes, .. } => bytes.clone(),
        }
    }

    pub(crate) fn block_count(&self) -> usize {
        match self {
            Shape::Blocks { blocks, .. } => blocks.len(),
            Shape::Parts { .. } => 0,
        }
    }

    /// Block `block` read as an entry-54 slot record.
    pub(crate) fn slot_record(&self, block: usize) -> Result<SlotRecord, String> {
        let t = self.spec().entry;
        match self {
            Shape::Blocks { blocks, .. } => match blocks.get(block) {
                Some(BlockData::Raw(bytes)) => SlotRecord::decode(t, block, bytes),
                Some(BlockData::Names(_)) => Err(format!("table {t} block {block} is a names block, not a slot record")),
                None => Err(format!("table {t} key {{block={block}}}: the base has {} blocks", blocks.len())),
            },
            Shape::Parts { .. } => Err(format!("table {t} is a parts table, not slot records")),
        }
    }

    /// How many names block `block` holds, when it is a names block.
    pub(crate) fn names(&self, block: usize) -> Option<&[Vec<u8>]> {
        match self {
            Shape::Blocks { blocks, .. } => match blocks.get(block) {
                Some(BlockData::Names(names)) => Some(names),
                _ => None,
            },
            Shape::Parts { .. } => None,
        }
    }

    pub(crate) fn spec(&self) -> &'static TableSpec {
        match self {
            Shape::Blocks { spec, .. } | Shape::Parts { spec, .. } => spec,
        }
    }

    pub(crate) fn set(&mut self, slot: &Slot, value: &Value) {
        match (self, slot, value) {
            (Shape::Blocks { blocks, .. }, Slot::Block(block), Value::Bytes(bytes)) => {
                blocks[*block] = BlockData::Raw(bytes.clone());
            }
            (Shape::Blocks { blocks, .. }, Slot::Name { block, index }, Value::Name(name)) => {
                if let BlockData::Names(names) = &mut blocks[*block] {
                    names[*index] = name.clone();
                }
            }
            (Shape::Blocks { blocks, .. }, Slot::NameAdd { block, index }, Value::Name(name)) => {
                if let BlockData::Names(names) = &mut blocks[*block] {
                    if names.len() == *index {
                        names.push(name.clone());
                    }
                }
            }
            (Shape::Blocks { blocks, .. }, Slot::SlotAdd { block, index }, Value::Name(name)) => {
                if let BlockData::Raw(bytes) = &blocks[*block] {
                    if let Ok(mut record) = SlotRecord::decode(0, *block, bytes) {
                        record.slots.push(*index);
                        record.names.push(name.clone());
                        blocks[*block] = BlockData::Raw(record.encode());
                    }
                }
            }
            (Shape::Parts { spec, bytes }, Slot::Word { part, row, word }, Value::Word(value)) => {
                if let Kind::Parts(parts) = &spec.kind {
                    let part = &parts[*part];
                    let at = part.start + row * part.row_size + 4 * word;
                    bytes[at..at + 4].copy_from_slice(&value.to_le_bytes());
                }
            }
            _ => {}
        }
    }

    /// Checks one patch against the base and returns the slots it claims.
    pub(crate) fn check(&self, patch: &RowPatch) -> Result<Vec<(Slot, Value)>, String> {
        let t = patch.table;
        let spec = self.spec();
        let fields = spec.key_fields();
        let names: Vec<&str> = fields.iter().map(String::as_str).collect();
        if let Some(name) = patch.key.keys().find(|name| !names.contains(&name.as_str())) {
            return Err(format!("table {t}: key field {name:?} is not one of {}", names.join(", ")));
        }
        if patch.part.is_some() && !names.contains(&"part") {
            return Err(format!("table {t}: key field \"part\" is not one of {}", names.join(", ")));
        }
        if patch.row.is_some() || patch.was_row.is_some() || !patch.for_entries.is_empty() || patch.copy_of.is_some() {
            return Err(format!("table {t}: row, was_row, for and copy_of are for rows tables; this is a {} table", spec.kind_name()));
        }
        let unused = |field: &str, used: bool| -> Result<(), String> {
            if used {
                Err(format!("table {t}: {field} is not part of a {} {} patch", spec.kind_name(), op_name(patch.op)))
            } else {
                Ok(())
            }
        };
        match self {
            Shape::Blocks { blocks, .. } => {
                let Some(&block) = patch.key.get("block") else {
                    return Err(format!("table {t}: key needs block"));
                };
                let block = block as usize;
                let Some(data) = blocks.get(block) else {
                    return Err(format!("table {t} key {{block={block}}}: the base has {} blocks", blocks.len()));
                };
                unused("was", !patch.was.is_empty())?;
                unused("set", !patch.set.is_empty())?;
                match (patch.op, data) {
                    (Op::Replace, BlockData::Raw(_)) => {
                        unused("index", patch.index.is_some())?;
                        unused("name", patch.name.is_some())?;
                        let Some(text) = &patch.bytes else {
                            return Err(format!("table {t} key {{block={block}}}: replace needs bytes (the new block as hex)"));
                        };
                        let bytes = hex(text).map_err(|error| format!("table {t} key {{block={block}}} bytes: {error}"))?;
                        Ok(vec![(Slot::Block(block), Value::Bytes(bytes))])
                    }
                    (Op::NameSet, BlockData::Names(names)) => {
                        unused("bytes", patch.bytes.is_some())?;
                        let (Some(index), Some(name)) = (patch.index, &patch.name) else {
                            return Err(format!("table {t} key {{block={block}}}: name_set needs index and name"));
                        };
                        let index = index as usize;
                        if index >= names.len() {
                            return Err(format!("table {t} key {{block={block}}}: index {index} is past the block's {} names", names.len()));
                        }
                        if name.contains('\0') {
                            return Err(format!("table {t} key {{block={block}}} name {index}: a name holds no NUL"));
                        }
                        Ok(vec![(Slot::Name { block, index }, Value::Name(name.as_bytes().to_vec()))])
                    }
                    (Op::NameAdd, BlockData::Names(names)) => {
                        unused("bytes", patch.bytes.is_some())?;
                        let (Some(index), Some(name)) = (patch.index, &patch.name) else {
                            return Err(format!("table {t} key {{block={block}}}: name_add needs index (the new name's number) and name"));
                        };
                        let index = index as usize;
                        if index < names.len() {
                            return Err(format!(
                                "table {t} key {{block={block}}}: names are appended from index = {}",
                                names.len()
                            ));
                        }
                        if name.is_empty() || name.contains('\0') {
                            return Err(format!("table {t} key {{block={block}}}: name_add name {name:?} is empty or holds a NUL"));
                        }
                        Ok(vec![(Slot::NameAdd { block, index }, Value::Name(name.as_bytes().to_vec()))])
                    }
                    (Op::SlotAdd, BlockData::Raw(bytes)) => {
                        unused("bytes", patch.bytes.is_some())?;
                        let Some(name) = &patch.name else {
                            return Err(format!("table {t} key {{block={block}}}: slot_add needs name (and optionally index, the slot)"));
                        };
                        if name.is_empty() || name.contains('\0') {
                            return Err(format!("table {t} key {{block={block}}}: slot_add name {name:?} is empty or holds a NUL"));
                        }
                        let record = SlotRecord::decode(t, block, bytes)?;
                        if record.names.iter().any(|have| have == name.as_bytes()) {
                            return Err(format!("table {t} key {{block={block}}}: the record already has part {name:?}"));
                        }
                        let index = match patch.index {
                            Some(index) => index,
                            None => record.free_slot().ok_or_else(|| {
                                format!("table {t} key {{block={block}}}: no free slot below {MAX_SLOTS}")
                            })?,
                        };
                        record.check_slot(t, block, index)?;
                        Ok(vec![(Slot::SlotAdd { block, index }, Value::Name(name.as_bytes().to_vec()))])
                    }
                    (op, _) => Err(format!("table {t} takes no {}; it is a {} table", op_name(op), spec.kind_name())),
                }
            }
            Shape::Parts { bytes, .. } => {
                let Kind::Parts(parts) = &spec.kind else {
                    unreachable!("a parts shape has a parts spec");
                };
                unused("bytes", patch.bytes.is_some())?;
                unused("index", patch.index.is_some())?;
                unused("name", patch.name.is_some())?;
                let (Some(part_name), Some(&row)) = (&patch.part, patch.key.get("row")) else {
                    return Err(format!("table {t}: key needs part and row"));
                };
                let Some(part) = parts.iter().position(|part| &part.name == part_name) else {
                    let known: Vec<&str> = parts.iter().map(|part| part.name.as_str()).collect();
                    return Err(format!("table {t}: part {part_name:?} is not one of {}", known.join(", ")));
                };
                let layout = &parts[part];
                let row = row as usize;
                let key = format!("{{part={part_name},row={row}}}");
                if row >= layout.count {
                    return Err(format!("table {t} key {key}: part {part_name} has {} rows", layout.count));
                }
                let words = layout.row_size / 4;
                let word_at = |name: &str| -> Result<usize, String> {
                    let word = word_index(name)?;
                    if word >= words {
                        return Err(format!("table {t}: {name} is past the row's {words} words"));
                    }
                    Ok(word)
                };
                let base = |word: usize| read_u32(bytes, layout.start + row * layout.row_size + 4 * word);
                for (name, value) in &patch.was {
                    let word = word_at(name)?;
                    let found = base(word)?;
                    if found != *value {
                        return Err(format!("table {t} key {key} w{word}: expected 0x{value:x}, found 0x{found:x}"));
                    }
                }
                if patch.set.is_empty() {
                    return Err(format!("table {t} key {key}: replace sets no words"));
                }
                let mut out = Vec::new();
                for (name, value) in &patch.set {
                    let word = word_at(name)?;
                    if !patch.was.contains_key(name) {
                        return Err(format!("table {t} key {key}: w{word} is set without its was value"));
                    }
                    out.push((Slot::Word { part, row, word }, Value::Word(*value)));
                }
                Ok(out)
            }
        }
    }
}

pub(crate) fn op_name(op: Op) -> &'static str {
    match op {
        Op::Replace => "replace",
        Op::Add => "add",
        Op::Delete => "delete",
        Op::NameSet => "name_set",
        Op::NameAdd => "name_add",
        Op::SlotAdd => "slot_add",
    }
}

fn hex(text: &str) -> Result<Vec<u8>, String> {
    let digits: Vec<u8> = text.bytes().filter(|byte| !byte.is_ascii_whitespace()).collect();
    if digits.len() % 2 != 0 {
        return Err("an odd number of hex digits".into());
    }
    digits
        .chunks(2)
        .map(|pair| {
            std::str::from_utf8(pair)
                .ok()
                .and_then(|pair| u8::from_str_radix(pair, 16).ok())
                .ok_or_else(|| format!("{:?} is not a hex byte", String::from_utf8_lossy(pair)))
        })
        .collect()
}

/// A later mod's claims taking over or conflicting with earlier ones.
pub(crate) fn settle<'a>(
    claims: &[(usize, Slot, Value)],
    owned: &BTreeMap<(usize, Slot), (Value, &'a str)>,
    id: &str,
    merge: bool,
) -> Result<Vec<String>, String> {
    let mut notes = Vec::new();
    for (t, slot, value) in claims {
        let Some((other, owner)) = owned.get(&(*t, slot.clone())) else {
            continue;
        };
        if other == value || *owner == id {
            continue;
        }
        let spec = crate::gamedata::table::spec(*t).expect("a claimed table is described");
        let at = describe(spec, slot);
        if merge {
            notes.push(format!("later wins: {id} overrides {owner} in table {t} {at}: {other} -> {value}"));
        } else {
            return Err(format!("conflict table {t} {at}: this mod sets {value}, {owner} sets {other}"));
        }
    }
    Ok(notes)
}
