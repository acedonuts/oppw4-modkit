//! The row tables described in `tables.toml`.

use std::sync::OnceLock;

use serde::Deserialize;

use crate::{recipe::word_index, rows::Op};

const TABLES: &str = include_str!("tables.toml");

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Count {
    /// Word 0 of the payload holds the row count; it is rewritten on write.
    Word0,
    Fixed(usize),
    /// As many whole rows as fit after `start`, but at most this many.
    UpTo(usize),
    /// As many whole rows as fit after `start`.
    ToEnd,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Key {
    /// The named words select one row; empty means no key (add only).
    Words(Vec<usize>),
    /// The row position.
    Row,
    /// Rows sharing word `group` form a group; a row in it is named by word `by` and its n-th repeat.
    Group { group: usize, by: usize },
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddAt {
    Sorted,
    End,
    /// Sorted by both key words: an add lands inside its w0 group in w1 order.
    Key,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Block {
    /// A block is replaced whole.
    Raw,
    /// A block is `{u32 n, n x {u32 string offset from the block start, u32 length incl. NUL}, names}`.
    Names,
    /// A part-visibility record (entry 54): `{u32 flags, u32 0x10, u32 names offset, u32}`, at +0x10
    /// `{u32 n, 3 x u32 0, n x u32 slot}` padded to 16, then a names block with the same n names.
    /// Replaced whole as raw bytes, or grown by one name with `slot_add`.
    Slots,
}

/// One rows table inside a `parts` entry: `count` rows of `row_size` bytes at `start`, addressed by position.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Part {
    pub name: String,
    pub start: usize,
    pub count: usize,
    pub row_size: usize,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Kind {
    Rows,
    /// A count word, that many u32 block offsets, zero padding to `first_block`, then the blocks back to back.
    /// `first_block` 0 (kind "names" only): the whole payload is one names block, block 0, with no offset table
    /// and no zero padding after the last name (entry 3364).
    Blocks { first_block: usize, block: Block },
    /// Fixed tables at fixed offsets; bytes no part names are kept as they are.
    Parts(Vec<Part>),
}

#[derive(Clone, Debug)]
pub struct TableSpec {
    pub entry: usize,
    /// The first entry of the `[[table]]` block that described this one (`entry` unless the block has `through`).
    pub first: usize,
    pub name: String,
    pub header: usize,
    pub count: Count,
    pub start: usize,
    pub row_size: usize,
    pub key: Key,
    pub w0_is_row: bool,
    pub ops: Vec<Op>,
    pub add_at: AddAt,
    pub kind: Kind,
}

impl TableSpec {
    pub fn kind_name(&self) -> &'static str {
        match self.kind {
            Kind::Rows => "rows",
            Kind::Blocks { block: Block::Raw, .. } => "raw blocks",
            Kind::Blocks { block: Block::Names, .. } => "name blocks",
            Kind::Blocks { block: Block::Slots, .. } => "slot record blocks",
            Kind::Parts(_) => "parts",
        }
    }

    /// The fields a patch's `key` names.
    pub fn key_fields(&self) -> Vec<String> {
        match (&self.kind, &self.key) {
            (Kind::Blocks { .. }, _) => vec!["block".into()],
            (Kind::Parts(_), _) => vec!["part".into(), "row".into()],
            (Kind::Rows, Key::Row) => vec!["row".into()],
            (Kind::Rows, Key::Words(words)) => words.iter().map(|w| format!("w{w}")).collect(),
            (Kind::Rows, Key::Group { group, by }) => vec![format!("w{group}"), format!("w{by}"), "n".into()],
        }
    }

    pub fn allows(&self, op: Op) -> bool {
        self.ops.contains(&op)
    }

    pub fn words(&self) -> usize {
        self.row_size / 4
    }

    /// Words a replace may not change.
    pub fn key_words(&self) -> Vec<usize> {
        match &self.key {
            Key::Words(words) => words.clone(),
            Key::Row => Vec::new(),
            Key::Group { group, .. } => vec![*group],
        }
    }
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct File {
    table: Vec<RawTable>,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawCount {
    Name(String),
    Fixed { fixed: usize },
    UpTo { up_to: usize },
}

#[derive(Deserialize)]
#[serde(untagged)]
enum RawKey {
    Names(Vec<String>),
    Group { group: String, by: String },
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawTable {
    entry: usize,
    through: Option<usize>,
    name: String,
    #[serde(default = "rows_kind")]
    kind: String,
    header: Option<usize>,
    count: Option<RawCount>,
    start: Option<usize>,
    row_size: Option<usize>,
    key: Option<RawKey>,
    #[serde(default)]
    w0_is_row: bool,
    ops: Vec<Op>,
    add_at: Option<String>,
    first_block: Option<usize>,
    block: Option<String>,
    #[serde(default)]
    part: Vec<RawPart>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawPart {
    name: String,
    start: usize,
    count: RawCount,
    row_size: usize,
}

fn rows_kind() -> String {
    "rows".to_string()
}

fn word(entry: usize, name: &str) -> Result<usize, String> {
    word_index(name).map_err(|error| format!("table {entry}: key {error}"))
}

impl RawTable {
    fn spec(self) -> Result<TableSpec, String> {
        let entry = self.entry;
        match self.kind.as_str() {
            "rows" => {}
            "blocks" | "parts" | "names" => return self.shaped(),
            other => {
                return Err(format!(
                    "table {entry}: kind {other:?} is not \"rows\", \"blocks\", \"names\" or \"parts\""
                ))
            }
        }
        if self.first_block.is_some() || self.block.is_some() || !self.part.is_empty() {
            return Err(format!("table {entry}: first_block, block and part belong to kind \"blocks\" or \"parts\""));
        }
        let need = |field: &str| format!("table {entry}: kind \"rows\" needs {field}");
        let header = self.header.ok_or_else(|| need("header"))?;
        let row_size = self.row_size.ok_or_else(|| need("row_size"))?;
        let raw_count = self.count.ok_or_else(|| need("count"))?;
        let raw_key = self.key.ok_or_else(|| need("key"))?;
        if row_size == 0 || row_size % 4 != 0 {
            return Err(format!("table {entry}: row_size {row_size} is not a positive multiple of 4"));
        }
        if self.ops.contains(&Op::SlotAdd) {
            return Err(format!("table {entry}: slot_add is for kind \"blocks\" with block = \"slots\""));
        }
        if self.ops.contains(&Op::NameSet) || self.ops.contains(&Op::NameAdd) {
            return Err(format!("table {entry}: name_set and name_add are for kind \"blocks\" with block = \"names\""));
        }
        let count = match raw_count {
            RawCount::Name(name) if name == "word0" => Count::Word0,
            RawCount::Name(name) if name == "to_end" => Count::ToEnd,
            RawCount::Name(name) => {
                return Err(format!(
                    "table {entry}: count {name:?} is not \"word0\", \"to_end\", {{ fixed = N }} or {{ up_to = N }}"
                ))
            }
            RawCount::Fixed { fixed } => Count::Fixed(fixed),
            RawCount::UpTo { up_to } => Count::UpTo(up_to),
        };
        if count == Count::Word0 && header < 4 {
            return Err(format!("table {entry}: count \"word0\" needs a header of at least 4 bytes"));
        }
        let key = match raw_key {
            RawKey::Names(names) if names == ["row"] => Key::Row,
            RawKey::Names(names) => {
                let words = names
                    .iter()
                    .map(|name| word(entry, name))
                    .collect::<Result<Vec<usize>, String>>()?;
                if words != [0][..words.len().min(1)] && words != [0, 1] {
                    return Err(format!(
                        "table {entry}: key {names:?} is not [\"w0\"], [\"w0\", \"w1\"], [\"row\"] or []"
                    ));
                }
                Key::Words(words)
            }
            RawKey::Group { group, by } => Key::Group {
                group: word(entry, &group)?,
                by: word(entry, &by)?,
            },
        };
        let add_at = match self.add_at.as_deref() {
            None | Some("sorted") => AddAt::Sorted,
            Some("end") => AddAt::End,
            Some("key") => AddAt::Key,
            Some(other) => {
                return Err(format!("table {entry}: add_at {other:?} is not \"sorted\", \"key\" or \"end\""))
            }
        };
        if self.ops.is_empty() {
            return Err(format!("table {entry}: ops is empty"));
        }
        if key == Key::Words(Vec::new()) && self.ops != [Op::Add] {
            return Err(format!("table {entry}: a table with no key takes only add"));
        }
        let spec = TableSpec {
            entry,
            first: entry,
            name: self.name,
            header,
            count,
            start: self.start.unwrap_or(header),
            row_size,
            key,
            w0_is_row: self.w0_is_row,
            ops: self.ops,
            add_at,
            kind: Kind::Rows,
        };
        if spec.key_words().iter().any(|&w| w >= spec.words()) {
            return Err(format!("table {entry}: a key word is past the row's {} words", spec.words()));
        }
        Ok(spec)
    }
}

impl RawTable {
    fn shaped(self) -> Result<TableSpec, String> {
        let entry = self.entry;
        let kind_text = self.kind.clone();
        if self.header.is_some()
            || self.count.is_some()
            || self.start.is_some()
            || self.row_size.is_some()
            || self.key.is_some()
            || self.w0_is_row
            || self.add_at.is_some()
        {
            return Err(format!(
                "table {entry}: header, count, start, row_size, key, w0_is_row and add_at belong to kind \"rows\", not {kind_text:?}"
            ));
        }
        let (kind, ops) = if kind_text == "names" {
            if !self.part.is_empty() || self.first_block.is_some() || self.block.is_some() {
                return Err(format!("table {entry}: kind \"names\" takes no first_block, block or part"));
            }
            if self.ops.is_empty() || !self.ops.iter().all(|op| matches!(op, Op::NameSet | Op::NameAdd)) {
                return Err(format!("table {entry}: a names table of this kind takes ops = [\"name_set\"], [\"name_add\"] or both"));
            }
            (Kind::Blocks { first_block: 0, block: Block::Names }, self.ops.clone())
        } else if kind_text == "blocks" {
            if !self.part.is_empty() {
                return Err(format!("table {entry}: part belongs to kind \"parts\""));
            }
            let first_block = self.first_block.ok_or_else(|| format!("table {entry}: kind \"blocks\" needs first_block"))?;
            let (block, op) = match self.block.as_deref() {
                Some("raw") => (Block::Raw, Op::Replace),
                Some("names") => (Block::Names, Op::NameSet),
                Some("slots") => (Block::Slots, Op::SlotAdd),
                Some(other) => return Err(format!("table {entry}: block {other:?} is not \"raw\", \"names\" or \"slots\"")),
                None => return Err(format!("table {entry}: kind \"blocks\" needs block = \"raw\", \"names\" or \"slots\"")),
            };
            if block == Block::Slots {
                if first_block < 4 || first_block % 4 != 0 {
                    return Err(format!("table {entry}: first_block {first_block} is not a multiple of 4 past the count word"));
                }
                if self.ops != [Op::Replace, Op::SlotAdd] {
                    return Err(format!("table {entry}: a blocks table of block \"slots\" takes ops = [\"replace\", \"slot_add\"]"));
                }
                return Ok(TableSpec {
                    entry,
                    first: entry,
                    name: self.name,
                    header: 0,
                    count: Count::Fixed(0),
                    start: 0,
                    row_size: 0,
                    key: Key::Row,
                    w0_is_row: false,
                    ops: self.ops,
                    add_at: AddAt::End,
                    kind: Kind::Blocks { first_block, block },
                });
            }
            if first_block < 4 || first_block % 4 != 0 {
                return Err(format!("table {entry}: first_block {first_block} is not a multiple of 4 past the count word"));
            }
            if block == Block::Names && !self.ops.is_empty() && self.ops.iter().all(|op| matches!(op, Op::NameSet | Op::NameAdd)) {
                (Kind::Blocks { first_block, block }, self.ops.clone())
            } else {
                (Kind::Blocks { first_block, block }, vec![op])
            }
        } else {
            if self.first_block.is_some() || self.block.is_some() {
                return Err(format!("table {entry}: first_block and block belong to kind \"blocks\""));
            }
            if self.part.is_empty() {
                return Err(format!("table {entry}: kind \"parts\" needs at least one [[table.part]]"));
            }
            let mut parts = Vec::new();
            for raw in self.part {
                let name = raw.name;
                let RawCount::Fixed { fixed: count } = raw.count else {
                    return Err(format!("table {entry} part {name}: count is {{ fixed = N }}"));
                };
                if raw.row_size == 0 || raw.row_size % 4 != 0 {
                    return Err(format!("table {entry} part {name}: row_size {} is not a positive multiple of 4", raw.row_size));
                }
                if parts.iter().any(|part: &Part| part.name == name) {
                    return Err(format!("table {entry}: part {name} is described twice"));
                }
                if let Some(last) = parts.last() {
                    if raw.start < last.start + last.count * last.row_size {
                        return Err(format!("table {entry} part {name}: starts before part {} ends", last.name));
                    }
                }
                parts.push(Part { name, start: raw.start, count, row_size: raw.row_size });
            }
            (Kind::Parts(parts), vec![Op::Replace])
        };
        if self.ops != ops {
            let wanted = if ops == [Op::NameSet] { "[\"name_set\"], [\"name_add\"] or both" } else { "[\"replace\"]" };
            return Err(format!("table {entry}: a {kind_text} table of this kind takes ops = {wanted}"));
        }
        Ok(TableSpec {
            entry,
            first: entry,
            name: self.name,
            header: 0,
            count: Count::Fixed(0),
            start: 0,
            row_size: 0,
            key: Key::Row,
            w0_is_row: false,
            ops,
            add_at: AddAt::End,
            kind,
        })
    }
}

/// Parses a table description file.
pub fn parse(text: &str) -> Result<Vec<TableSpec>, String> {
    let file: File = toml::from_str(text).map_err(|error| format!("tables.toml: {error}"))?;
    let mut specs = Vec::new();
    for raw in file.table {
        let (entry, through) = (raw.entry, raw.through);
        let spec = raw.spec()?;
        let last = match through {
            Some(last) if last <= entry => {
                return Err(format!("table {entry}: through = {last} is not after entry"))
            }
            Some(last) => last,
            None => entry,
        };
        for each in entry..=last {
            if specs.iter().any(|other: &TableSpec| other.entry == each) {
                return Err(format!("table {each}: described twice"));
            }
            specs.push(TableSpec { entry: each, ..spec.clone() });
        }
    }
    specs.sort_by_key(|spec| spec.entry);
    Ok(specs)
}

/// Every table in `tables.toml`, sorted by entry.
pub fn specs() -> &'static [TableSpec] {
    static SPECS: OnceLock<Vec<TableSpec>> = OnceLock::new();
    SPECS.get_or_init(|| parse(TABLES).unwrap_or_else(|error| panic!("{error}")))
}

pub fn spec(entry: usize) -> Option<&'static TableSpec> {
    specs().iter().find(|spec| spec.entry == entry)
}

/// The entries in `tables.toml`, sorted.
pub fn entries() -> &'static [usize] {
    static ENTRIES: OnceLock<Vec<usize>> = OnceLock::new();
    ENTRIES.get_or_init(|| specs().iter().map(|spec| spec.entry).collect())
}

/// The entries as text, for refusal messages; a `through` block shows as `first-last`.
pub fn entries_text() -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut last_first = None;
    for spec in specs() {
        if spec.first != spec.entry && last_first == Some(spec.first) {
            let part = parts.last_mut().unwrap();
            let start = part.split('-').next().unwrap().to_string();
            *part = format!("{start}-{}", spec.entry);
        } else {
            parts.push(spec.entry.to_string());
        }
        last_first = Some(spec.first);
    }
    parts.join(", ")
}

#[cfg(test)]
mod tests {
    use super::*;

    fn one(body: &str) -> Result<TableSpec, String> {
        parse(&format!("[[table]]\n{body}")).map(|mut specs| specs.remove(0))
    }

    #[test]
    fn the_embedded_file_parses() {
        let entries = entries();
        assert!(entries.windows(2).all(|pair| pair[0] < pair[1]), "entries not sorted and unique: {entries:?}");
        assert!(!entries.is_empty(), "tables.toml lists no entries");
        let dir = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("tests/tables");
        let mut firsts: Vec<usize> = specs().iter().map(|spec| spec.first).collect();
        firsts.dedup();
        for first in firsts {
            let block: Vec<usize> = specs().iter().filter(|spec| spec.first == first).map(|spec| spec.entry).collect();
            assert!(
                block.iter().any(|entry| dir.join(format!("{entry}.toml")).exists()),
                "the tables.toml block at entry {first} has no fixture tests/tables/<entry>.toml for any of its entries"
            );
        }
    }

    #[test]
    fn blocks_take_no_rows_fields() {
        let error = one("entry = 33\nname = \"x\"\nkind = \"blocks\"\nheader = 4\nfirst_block = 16\nblock = \"raw\"\nops = [\"replace\"]\n")
            .unwrap_err();
        assert!(error.contains("belong to kind \"rows\""), "{error}");
        let error = one("entry = 33\nname = \"x\"\nkind = \"blocks\"\nfirst_block = 16\nblock = \"raw\"\nops = [\"name_set\"]\n")
            .unwrap_err();
        assert!(error.contains("takes ops = [\"replace\"]"), "{error}");
        let error = one("entry = 1\nname = \"x\"\nheader = 0\ncount = \"to_end\"\nrow_size = 4\nkey = [\"row\"]\nops = [\"name_set\"]\n")
            .unwrap_err();
        assert!(error.contains("name_add are for kind \"blocks\""), "{error}");
    }

    #[test]
    fn parts_must_not_overlap() {
        let error = one("entry = 3\nname = \"x\"\nkind = \"parts\"\nops = [\"replace\"]\n[[table.part]]\nname = \"a\"\nstart = 0\ncount = { fixed = 2 }\nrow_size = 8\n[[table.part]]\nname = \"b\"\nstart = 12\ncount = { fixed = 1 }\nrow_size = 4\n")
            .unwrap_err();
        assert!(error.contains("starts before part a ends"), "{error}");
    }

    #[test]
    fn to_end_with_no_header() {
        let spec = one("entry = 1\nname = \"x\"\nheader = 0\ncount = \"to_end\"\nrow_size = 4\nkey = [\"row\"]\nops = [\"replace\"]\n").unwrap();
        assert_eq!((spec.count, spec.start, spec.key), (Count::ToEnd, 0, Key::Row));
    }

    #[test]
    fn word0_needs_a_header() {
        let error = one("entry = 1\nname = \"x\"\nheader = 0\ncount = \"word0\"\nrow_size = 4\nkey = [\"row\"]\nops = [\"replace\"]\n").unwrap_err();
        assert!(error.contains("needs a header"), "{error}");
    }

    #[test]
    fn unknown_key_and_count_are_refused() {
        let error = one("entry = 1\nname = \"x\"\nheader = 16\ncount = \"word0\"\nrow_size = 16\nkey = [\"w2\"]\nops = [\"replace\"]\n").unwrap_err();
        assert!(error.contains("key [\"w2\"]"), "{error}");
        let error = one("entry = 1\nname = \"x\"\nheader = 16\ncount = \"rows\"\nrow_size = 16\nkey = [\"w0\"]\nops = [\"replace\"]\n").unwrap_err();
        assert!(error.contains("count \"rows\""), "{error}");
    }

    #[test]
    fn through_describes_a_run_of_entries() {
        let specs = parse("[[table]]\nentry = 10\nthrough = 12\nname = \"x\"\nheader = 16\ncount = \"word0\"\nrow_size = 16\nkey = [\"row\"]\nops = [\"replace\"]\n").unwrap();
        let entries: Vec<(usize, usize)> = specs.iter().map(|spec| (spec.entry, spec.first)).collect();
        assert_eq!(entries, vec![(10, 10), (11, 10), (12, 10)]);
        let error = parse("[[table]]\nentry = 10\nthrough = 10\nname = \"x\"\nheader = 16\ncount = \"word0\"\nrow_size = 16\nkey = [\"row\"]\nops = [\"replace\"]\n").unwrap_err();
        assert!(error.contains("through = 10 is not after entry"), "{error}");
    }

    #[test]
    fn the_type_rows_family_shows_as_one_range() {
        assert!(entries_text().contains("268-640"), "{}", entries_text());
        assert_eq!(spec(278).unwrap().first, 268);
    }
}
