//! Row patches on the shared tables (`[[row]]` and `[[need]]` in a mod's edits file).

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::recipe::When;

use crate::{
    container::{read_u32, LinkData},
    gamedata::table::{self, AddAt, Count, Key, Kind, TableSpec},
    recipe::word_index,
    shapes::{self, Shape, Slot, Value},
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Replace,
    Add,
    Delete,
    #[serde(rename = "name_set")]
    NameSet,
    /// Appends one name to a names block; `index` is the number the name gets.
    #[serde(rename = "name_add")]
    NameAdd,
    /// Appends one part name to a slot record (entry 54).
    #[serde(rename = "slot_add")]
    SlotAdd,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum KeyValue {
    Number(u32),
    Text(String),
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct RawRowPatch {
    table: usize,
    op: Op,
    key: BTreeMap<String, KeyValue>,
    #[serde(default)]
    was: BTreeMap<String, u32>,
    #[serde(default)]
    set: BTreeMap<String, u32>,
    row: Option<Vec<u32>>,
    was_row: Option<Vec<u32>>,
    #[serde(default)]
    seen_in: Vec<String>,
    #[serde(default)]
    also_used_by: Vec<u32>,
    #[serde(default, rename = "for")]
    for_entries: Vec<u32>,
    #[serde(default)]
    reason: Option<String>,
    bytes: Option<String>,
    index: Option<u32>,
    name: Option<String>,
    #[serde(default)]
    when: Option<When>,
    copy_of: Option<CopyOf>,
}

/// The base row an add copies: a row of a rows table, named by that table's key.
#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct CopyOf {
    pub table: usize,
    pub key: BTreeMap<String, u32>,
}

impl TryFrom<RawRowPatch> for RowPatch {
    type Error = String;

    fn try_from(raw: RawRowPatch) -> Result<Self, String> {
        let mut key = BTreeMap::new();
        let mut part = None;
        for (name, value) in raw.key {
            match (name.as_str(), value) {
                ("part", KeyValue::Text(text)) => part = Some(text),
                (_, KeyValue::Number(number)) => {
                    key.insert(name, number);
                }
                (_, KeyValue::Text(text)) => {
                    return Err(format!("table {}: key {name} = {text:?} is not a number; only part takes a name", raw.table))
                }
            }
        }
        Ok(Self {
            table: raw.table,
            op: raw.op,
            key,
            part,
            was: raw.was,
            set: raw.set,
            row: raw.row,
            was_row: raw.was_row,
            seen_in: raw.seen_in,
            also_used_by: raw.also_used_by,
            for_entries: raw.for_entries,
            reason: raw.reason,
            bytes: raw.bytes,
            index: raw.index,
            name: raw.name,
            when: raw.when,
            copy_of: raw.copy_of,
        })
    }
}

#[derive(Clone, Debug, Deserialize)]
#[serde(try_from = "RawRowPatch")]
pub struct RowPatch {
    pub table: usize,
    pub op: Op,
    #[serde(default)]
    pub key: BTreeMap<String, u32>,
    /// The part a `parts` table's key names.
    pub part: Option<String>,
    #[serde(default)]
    pub was: BTreeMap<String, u32>,
    #[serde(default)]
    pub set: BTreeMap<String, u32>,
    pub row: Option<Vec<u32>>,
    pub was_row: Option<Vec<u32>>,
    #[serde(default)]
    pub seen_in: Vec<String>,
    #[serde(default)]
    pub also_used_by: Vec<u32>,
    /// The movesets a split-on-write copy is for.
    #[serde(default, rename = "for")]
    pub for_entries: Vec<u32>,
    #[serde(default)]
    pub reason: Option<String>,
    /// A raw block's new bytes, as hex.
    pub bytes: Option<String>,
    /// The name a `name_set` replaces.
    pub index: Option<u32>,
    pub name: Option<String>,
    /// Applied unless this is false; see [`crate::recipe::When`] for the setting forms.
    pub when: Option<When>,
    /// An add whose row is a copy of this base row, with `set` applied to the copy.
    pub copy_of: Option<CopyOf>,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Need {
    pub table: usize,
    pub key: BTreeMap<String, u32>,
    #[serde(default)]
    pub was: BTreeMap<String, u32>,
    pub row: Option<Vec<u32>>,
    #[serde(default)]
    pub strict: bool,
}

/// The tables row patches can name: the entries in `gamedata/tables.toml`.
pub fn row_tables() -> &'static [usize] {
    table::entries()
}

type Layout = &'static TableSpec;

fn layout(table: usize) -> Result<Layout, String> {
    table::spec(table).ok_or_else(|| {
        format!(
            "table {table} takes no row patches (supported: {})",
            table::entries_text()
        )
    })
}

#[derive(Clone, Debug)]
struct Table {
    layout: Layout,
    head: Vec<u8>,
    rows: Vec<Vec<u32>>,
    tail: Vec<u8>,
}

impl Table {
    fn parse(table: usize, bytes: &[u8]) -> Result<Self, String> {
        let layout = layout(table)?;
        if layout.kind != Kind::Rows {
            return Err(format!("table {table} is a {} table, not rows; [[need]] and row diffs name rows tables only", layout.kind_name()));
        }
        if layout.start > bytes.len() {
            return Err(format!("table {table} is shorter than its {} header bytes", layout.start));
        }
        let count = match layout.count {
            Count::Fixed(count) => count,
            Count::ToEnd => (bytes.len() - layout.start) / layout.row_size,
            Count::UpTo(most) => ((bytes.len() - layout.start) / layout.row_size).min(most),
            Count::Word0 => {
                let count = read_u32(bytes, 0)? as usize;
                if layout.start + count * layout.row_size != bytes.len() {
                    return Err(format!(
                        "table {table} says {count} rows of {} bytes but has {} bytes",
                        layout.row_size,
                        bytes.len()
                    ));
                }
                count
            }
        };
        let end = layout.start + count * layout.row_size;
        if end > bytes.len() {
            return Err(format!("table {table} is shorter than its {count} rows"));
        }
        let rows: Vec<Vec<u32>> = bytes[layout.start..end]
            .chunks(layout.row_size)
            .map(|row| {
                row.chunks(4)
                    .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
                    .collect()
            })
            .collect();
        if layout.w0_is_row {
            if let Some(at) = rows.iter().enumerate().position(|(i, row)| row[0] as usize != i) {
                return Err(format!(
                    "table {table}: row {at} has word 0 = {}, not its position; layout differs from the one this tool knows",
                    rows[at][0]
                ));
            }
        }
        Ok(Self {
            layout,
            head: bytes[..layout.start].to_vec(),
            rows,
            tail: bytes[end..].to_vec(),
        })
    }

    fn to_bytes(&self) -> Vec<u8> {
        let mut out = self.head.clone();
        if self.layout.count == Count::Word0 {
            out[..4].copy_from_slice(&(self.rows.len() as u32).to_le_bytes());
        }
        for row in &self.rows {
            for word in row {
                out.extend_from_slice(&word.to_le_bytes());
            }
        }
        out.extend_from_slice(&self.tail);
        out
    }

    fn sort_key(&self, row: &[u32]) -> (u32, u32) {
        match &self.layout.key {
            Key::Words(words) if words.len() == 2 => (row[words[0]], row[words[1]]),
            _ => (row[0], 0),
        }
    }

    fn resolve(&self, table: usize, key: &BTreeMap<String, u32>) -> Result<usize, String> {
        let shown = show_key(key);
        let allowed = |names: &[&str]| -> Result<(), String> {
            match key.keys().find(|name| !names.contains(&name.as_str())) {
                Some(name) => Err(format!(
                    "table {table}: key field {name:?} is not one of {}",
                    names.join(", ")
                )),
                None => Ok(()),
            }
        };
        let found = match &self.layout.key {
            Key::Words(words) if words.is_empty() => {
                return Err(format!("table {table} has no key; it takes adds only"))
            }
            Key::Words(words) => {
                let names: Vec<String> = words.iter().map(|w| format!("w{w}")).collect();
                let names: Vec<&str> = names.iter().map(String::as_str).collect();
                allowed(&names)?;
                let Some(want) = names.iter().map(|name| key.get(*name).copied()).collect::<Option<Vec<u32>>>() else {
                    return Err(format!("table {table}: key needs {}", names.join(" and ")));
                };
                self.rows
                    .iter()
                    .position(|row| words.iter().zip(&want).all(|(&w, &v)| row[w] == v))
            }
            Key::Row => {
                allowed(&["row"])?;
                let Some(row) = key.get("row").copied() else {
                    return Err(format!("table {table}: key needs row"));
                };
                ((row as usize) < self.rows.len()).then_some(row as usize)
            }
            Key::Group { group, by } => {
                let (g, b) = (format!("w{group}"), format!("w{by}"));
                allowed(&[&g, &b, "n"])?;
                let (Some(gv), Some(bv)) = (key.get(&g), key.get(&b)) else {
                    return Err(format!("table {table}: key needs {g} and {b}"));
                };
                let n = key.get("n").copied().unwrap_or(0) as usize;
                self.rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row[*group] == *gv && row[*by] == *bv)
                    .nth(n)
                    .map(|(at, _)| at)
            }
        };
        found.ok_or_else(|| format!("table {table} key {shown}: no such row in the base"))
    }
}

/// Parses a table payload and writes it back with no edits; name blocks are rebuilt from their names.
pub fn round_trip(table: usize, bytes: &[u8]) -> Result<Vec<u8>, String> {
    let spec = layout(table)?;
    if spec.kind == Kind::Rows {
        Table::parse(table, bytes).map(|table| table.to_bytes())
    } else {
        Shape::parse(spec, bytes).map(|shape| shape.to_bytes())
    }
}

fn show_key(key: &BTreeMap<String, u32>) -> String {
    let parts: Vec<String> = key.iter().map(|(k, v)| format!("{k}=0x{v:x}")).collect();
    format!("{{{}}}", parts.join(","))
}

fn words_of(table: usize, layout: &TableSpec, values: &BTreeMap<String, u32>) -> Result<BTreeMap<usize, u32>, String> {
    let mut out = BTreeMap::new();
    for (name, value) in values {
        let word = word_index(name)?;
        if word >= layout.words() {
            return Err(format!("table {table}: {name} is past the row's {} words", layout.words()));
        }
        out.insert(word, *value);
    }
    Ok(out)
}

#[derive(Default)]
struct Checked {
    words: BTreeMap<(usize, usize, usize), u32>,
    /// Every value set on a word, with its block's `when`; two values may share a word only when
    /// their `when`s exclude each other ([`When::excludes`]). `words` keeps the first value.
    word_whens: BTreeMap<(usize, usize, usize), Vec<(u32, Option<When>)>>,
    deletes: BTreeSet<(usize, usize)>,
    keyed_adds: BTreeMap<(usize, (u32, u32)), Vec<u32>>,
    group_adds: Vec<(usize, Vec<u32>)>,
    end_adds: Vec<(usize, Vec<u32>)>,
    tables: BTreeSet<usize>,
    rows: usize,
    slots: Vec<(usize, Slot, Value)>,
    /// Every value set on a slot, with its block's `when`, as `word_whens` for row words.
    slot_whens: Vec<(usize, Slot, Value, Option<When>)>,
    written: Vec<Written>,
}

struct Written {
    table: usize,
    op: Op,
    place: String,
    added: Option<Vec<u32>>,
}

fn check_mod(
    base: &mut BTreeMap<usize, Result<Table, String>>,
    shaped: &mut BTreeMap<usize, Result<Shape, String>>,
    linkdata: &LinkData,
    shared: &SharedBase,
    id: &str,
    rows: &[RowPatch],
    needs: &[Need],
) -> Result<Checked, String> {
    let mut checked = Checked::default();
    let mut load = |table: usize| -> Result<Table, String> {
        base.entry(table)
            .or_insert_with(|| match shared.entries.get(&table) {
                Some(bytes) => Table::parse(table, bytes),
                None => linkdata.entry(table).and_then(|bytes| Table::parse(table, &bytes)),
            })
            .clone()
    };
    // A word a shared edit changed is accepted if vanilla holds what the mod expected; `settle` resolves the clash by mod id.
    let mut vanilla: BTreeMap<usize, Result<Table, String>> = BTreeMap::new();
    let mut contested = |t: usize, at: usize, word: usize, expected: u32| -> bool {
        let Ok(spec) = layout(t) else {
            return false;
        };
        let offset = spec.start + at * spec.row_size + word * 4;
        let Some((claim, current)) = shared_word(shared, t, offset) else {
            return false;
        };
        if claim.owner == id || current == expected {
            return false;
        }
        vanilla
            .entry(t)
            .or_insert_with(|| linkdata.entry(t).and_then(|bytes| Table::parse(t, &bytes)))
            .as_ref()
            .ok()
            .and_then(|table| table.rows.get(at).and_then(|row| row.get(word).copied()))
            == Some(expected)
    };
    for need in needs {
        let table = load(need.table)?;
        let at = table.resolve(need.table, &need.key)?;
        let row = &table.rows[at];
        for (word, value) in words_of(need.table, &table.layout, &need.was)? {
            if row[word] != value {
                return Err(format!(
                    "need table {} key {} w{word}: expected 0x{value:x}, found 0x{:x}",
                    need.table,
                    show_key(&need.key),
                    row[word]
                ));
            }
        }
        if let Some(want) = &need.row {
            if want != row {
                return Err(format!(
                    "need table {} key {}: row differs from the base",
                    need.table,
                    show_key(&need.key)
                ));
            }
        }
    }
    for patch in rows {
        let t = patch.table;
        let layout = layout(t)?;
        if !layout.allows(patch.op) {
            let refusal = match patch.op {
                Op::Delete => format!("table {t} takes no deletes"),
                Op::Add if layout.allows(Op::Replace) => format!("table {t} takes replaces only"),
                op => format!("table {t} takes no {}", shapes::op_name(op)),
            };
            return Err(match &layout.kind {
                Kind::Rows if matches!(patch.op, Op::NameSet | Op::NameAdd) => {
                    format!("{refusal}; it is a rows table, and {} works on name blocks", shapes::op_name(patch.op))
                }
                Kind::Rows => refusal,
                Kind::Blocks { .. } => format!("{refusal}; it is a {} table, edited with {}", layout.kind_name(), shapes::op_name(layout.ops[0])),
                Kind::Parts(_) => format!("{refusal}; it is a parts table, edited with replace by {{ part, row }}"),
            });
        }
        checked.tables.insert(t);
        checked.rows += 1;
        if layout.kind != Kind::Rows {
            let shape = shaped
                .entry(t)
                .or_insert_with(|| match shared.entries.get(&t) {
                    Some(bytes) => Shape::parse(layout, bytes),
                    None => linkdata.entry(t).and_then(|bytes| Shape::parse(layout, &bytes)),
                })
                .clone()?;
            let mut found = shape.check(patch)?;
            if patch.op == Op::SlotAdd {
                slot_add_in_mod(&shape, patch, &checked.slots, &mut found)?;
            }
            checked.written.push(Written {
                table: t,
                op: patch.op,
                place: found.iter().map(|(slot, _)| shapes::describe(layout, slot)).collect::<Vec<_>>().join(", "),
                added: None,
            });
            for (slot, value) in found {
                if checked.slot_whens.iter().any(|(st, s, old, when)| {
                    *st == t && *s == slot && *old != value && !When::excludes(when.as_ref(), patch.when.as_ref())
                }) {
                    return Err(format!("table {t} {}: set twice in this mod", shapes::describe(layout, &slot)));
                }
                checked.slot_whens.push((t, slot.clone(), value.clone(), patch.when.clone()));
                if checked.slots.iter().any(|(st, s, _)| *st == t && *s == slot) {
                    continue;
                }
                checked.slots.push((t, slot, value));
            }
            continue;
        }
        if patch.part.is_some() || patch.bytes.is_some() || patch.index.is_some() || patch.name.is_some() {
            let field = if patch.part.is_some() { "key field \"part\" is" } else { "bytes, index and name are" };
            return Err(format!("table {t}: {field} not part of a rows table patch"));
        }
        let table = load(t)?;
        let key = show_key(&patch.key);
        match patch.op {
            Op::NameSet | Op::NameAdd | Op::SlotAdd => unreachable!("rows tables never allow name_set, name_add or slot_add"),
            Op::Replace => {
                let at = table.resolve(t, &patch.key)?;
                checked.written.push(Written { table: t, op: patch.op, place: format!("key {key} row {at}"), added: None });
                let row = &table.rows[at];
                if let Some(want) = &patch.was_row {
                    for word in 0..row.len().max(want.len()) {
                        let expected = want.get(word).copied().unwrap_or(0);
                        let found = row.get(word).copied().unwrap_or(0);
                        if found != expected && !contested(t, at, word, expected) {
                            return Err(format!(
                                "table {t} key {key} w{word}: expected 0x{expected:x}, found 0x{found:x} (was_row)"
                            ));
                        }
                    }
                }
                let was = words_of(t, &layout, &patch.was)?;
                for (word, value) in &was {
                    if row[*word] != *value && !contested(t, at, *word, *value) {
                        return Err(format!(
                            "table {t} key {key} w{word}: expected 0x{value:x}, found 0x{:x}",
                            row[*word]
                        ));
                    }
                }
                let set = words_of(t, &layout, &patch.set)?;
                if set.is_empty() {
                    return Err(format!("table {t} key {key}: replace sets no words"));
                }
                for (word, value) in set {
                    if layout.key_words().contains(&word) {
                        return Err(format!("table {t} key {key}: w{word} is the key and cannot be replaced"));
                    }
                    if !was.contains_key(&word) && patch.was_row.is_none() {
                        return Err(format!("table {t} key {key}: w{word} is set without its was value"));
                    }
                    let seen = checked.word_whens.entry((t, at, word)).or_default();
                    if seen.iter().any(|(old, when)| *old != value && !When::excludes(when.as_ref(), patch.when.as_ref())) {
                        return Err(format!("table {t} key {key} w{word}: set twice in this mod"));
                    }
                    seen.push((value, patch.when.clone()));
                    checked.words.entry((t, at, word)).or_insert(value);
                }
            }
            Op::Delete => {
                let at = table.resolve(t, &patch.key)?;
                let Some(want) = &patch.row else {
                    return Err(format!("table {t} key {key}: delete needs the base row"));
                };
                if *want != table.rows[at] {
                    return Err(format!("table {t} key {key}: delete row differs from the base"));
                }
                checked.deletes.insert((t, at));
                checked.written.push(Written { table: t, op: patch.op, place: format!("key {key} row {at}"), added: None });
            }
            Op::Add => {
                let copied;
                let row = match (&patch.row, &patch.copy_of) {
                    (Some(_), Some(_)) => {
                        return Err(format!("table {t} key {key}: add takes row or copy_of, not both"))
                    }
                    (Some(row), None) => row,
                    (None, Some(copy)) => {
                        let source = load(copy.table)?;
                        let at = source.resolve(copy.table, &copy.key)?;
                        let mut row = source.rows[at].clone();
                        for (word, value) in words_of(t, layout, &patch.set)? {
                            row[word] = value;
                        }
                        copied = row;
                        &copied
                    }
                    (None, None) => return Err(format!("table {t} key {key}: add needs row or copy_of")),
                };
                if patch.copy_of.is_none() && !patch.set.is_empty() {
                    return Err(format!("table {t} key {key}: an add's set is applied to a copy_of row only"));
                }
                if row.len() != layout.words() {
                    return Err(format!(
                        "table {t} key {key}: add row has {} words, the table's rows have {}",
                        row.len(),
                        layout.words()
                    ));
                }
                checked.written.push(Written { table: t, op: patch.op, place: format!("key {key}"), added: Some(row.clone()) });
                match &layout.key {
                    Key::Row => {
                        let Some(&at) = patch.key.get("row") else {
                            return Err(format!("table {t}: add key needs row"));
                        };
                        if patch.key.len() != 1 {
                            return Err(format!("table {t}: add key is only row"));
                        }
                        if (at as usize) < table.rows.len() {
                            return Err(format!(
                                "table {t} key {key}: rows are appended from row = {}",
                                table.rows.len()
                            ));
                        }
                        insert_keyed(&mut checked, t, (at, 0), row, &key)?;
                    }
                    Key::Words(words) if words.is_empty() => {
                        if let Some(name) = patch.key.keys().next() {
                            return Err(format!("table {t}: key field {name:?} is not allowed; the table has no key"));
                        }
                        checked.end_adds.push((t, row.clone()));
                    }
                    Key::Words(_) | Key::Group { .. } => {
                        for (name, value) in &patch.key {
                            let word = word_index(name)
                                .map_err(|error| format!("table {t} add key: {error}"))?;
                            if row.get(word) != Some(value) {
                                return Err(format!("table {t} key {key}: row w{word} is not the key"));
                            }
                        }
                        let needed: Vec<String> = match &layout.key {
                            Key::Group { group, by } => vec![format!("w{group}"), format!("w{by}")],
                            _ => layout.key_words().iter().map(|w| format!("w{w}")).collect(),
                        };
                        if needed.iter().any(|name| !patch.key.contains_key(name)) {
                            return Err(format!("table {t}: add key needs {}", needed.join(" and ")));
                        }
                        if matches!(layout.key, Key::Group { .. }) {
                            checked.group_adds.push((t, row.clone()));
                        } else {
                            let sort = table.sort_key(row);
                            if table.rows.iter().any(|existing| table.sort_key(existing) == sort) {
                                return Err(format!("table {t} key {key}: the base already has this key"));
                            }
                            insert_keyed(&mut checked, t, sort, row, &key)?;
                        }
                    }
                }
            }
        }
    }
    check_mask_rows(&checked, shaped, linkdata, shared)?;
    let mut added: BTreeMap<(usize, usize), Vec<usize>> = BTreeMap::new();
    for (t, slot, _) in &checked.slots {
        if let Slot::NameAdd { block, index } = slot {
            added.entry((*t, *block)).or_default().push(*index);
        }
    }
    for ((t, block), mut indexes) in added {
        indexes.sort_unstable();
        let have = match shaped.get(&t) {
            Some(Ok(shape)) => shape.names(block).map_or(0, <[Vec<u8>]>::len),
            _ => 0,
        };
        if let Some((want, at)) = (have..).zip(&indexes).find(|(want, at)| want != *at) {
            return Err(format!(
                "table {t} key {{block={block}}}: names are appended at index = {want} in order with no gap; this mod adds index = {at}"
            ));
        }
    }
    for &(t, at) in &checked.deletes {
        if checked.words.keys().any(|&(wt, wa, _)| wt == t && wa == at) {
            return Err(format!("table {t} row {at}: replaced and deleted by this mod"));
        }
    }
    for t in &checked.tables {
        let Ok(table) = load(*t) else { continue };
        if table.layout.key != Key::Row {
            continue;
        }
        let appended: Vec<usize> = checked
            .keyed_adds
            .range((*t, (0, 0))..(*t + 1, (0, 0)))
            .map(|(&(_, (at, _)), _)| at as usize)
            .collect();
        if let Some(gap) = (table.rows.len()..).zip(&appended).find(|(want, at)| want != *at) {
            return Err(format!(
                "table {t}: rows are appended at row = {} in order with no gap; this mod adds row = {}",
                gap.0, gap.1
            ));
        }
    }
    Ok(checked)
}

/// A second `slot_add` on one record in the same mod: an auto-picked slot moves past the slots this
/// mod already added, and the record stays within the 64-bit mask.
fn slot_add_in_mod(
    shape: &Shape,
    patch: &RowPatch,
    earlier: &[(usize, Slot, Value)],
    found: &mut [(Slot, Value)],
) -> Result<(), String> {
    let t = patch.table;
    let [(Slot::SlotAdd { block, index }, Value::Name(name))] = found else {
        return Ok(());
    };
    let block = *block;
    let ours: Vec<(u32, &Vec<u8>)> = earlier
        .iter()
        .filter_map(|(st, slot, value)| match (slot, value) {
            (Slot::SlotAdd { block: b, index }, Value::Name(n)) if *st == t && *b == block => Some((*index, n)),
            _ => None,
        })
        .collect();
    if ours.iter().any(|(_, n)| *n == name) {
        return Err(format!("table {t} key {{block={block}}}: part {:?} is added twice in this mod", String::from_utf8_lossy(name)));
    }
    let record = shape.slot_record(block)?;
    if record.slots.len() + ours.len() >= shapes::MAX_SLOTS as usize {
        return Err(format!("table {t} key {{block={block}}}: more than {} slots with this mod's adds", shapes::MAX_SLOTS));
    }
    if ours.iter().any(|(i, _)| i == index) {
        if patch.index.is_some() {
            return Err(format!("table {t} key {{block={block}}}: slot {index} is added twice in this mod"));
        }
        *index = (0..shapes::MAX_SLOTS)
            .find(|slot| !record.slots.contains(slot) && !ours.iter().any(|(i, _)| i == slot))
            .ok_or_else(|| format!("table {t} key {{block={block}}}: no free slot below {}", shapes::MAX_SLOTS))?;
    }
    Ok(())
}

/// The slot record an entry-52 row reads, with this mod's `slot_add`s on it.
fn mod_record(
    checked: &Checked,
    shaped: &mut BTreeMap<usize, Result<Shape, String>>,
    linkdata: &LinkData,
    shared: &SharedBase,
    model: usize,
) -> Result<shapes::SlotRecord, String> {
    let spec = layout(54)?;
    let shape = shaped
        .entry(54)
        .or_insert_with(|| match shared.entries.get(&54) {
            Some(bytes) => Shape::parse(spec, bytes),
            None => linkdata.entry(54).and_then(|bytes| Shape::parse(spec, &bytes)),
        })
        .clone()?;
    if model >= shape.block_count() {
        return Err(format!("table 52: model {model} has no entry-54 record (the table has {})", shape.block_count()));
    }
    let mut record = shape.slot_record(model)?;
    for (t, slot, value) in &checked.slots {
        if let (54, Slot::SlotAdd { block, index }, Value::Name(name)) = (*t, slot, value) {
            if *block == model {
                record.slots.push(*index);
                record.names.push(name.clone());
            }
        }
    }
    Ok(record)
}

/// Entry-52 rows a mod adds or replaces name a model with an entry-54 record, and set or clear
/// only slots that record has.
fn check_mask_rows(
    checked: &Checked,
    shaped: &mut BTreeMap<usize, Result<Shape, String>>,
    linkdata: &LinkData,
    shared: &SharedBase,
) -> Result<(), String> {
    for (t, slot, _) in &checked.slots {
        if let Slot::SlotAdd { block, .. } = slot {
            if checked.slots.iter().any(|(bt, other, _)| bt == t && *other == Slot::Block(*block)) {
                return Err(format!("table {t} key {{block={block}}}: replaced and given a slot_add by this mod"));
            }
        }
    }
    let added = checked
        .keyed_adds
        .iter()
        .filter(|((t, _), _)| *t == 52)
        .map(|(_, row)| row.clone());
    for row in added {
        let (model, id) = (row[0], row[1]);
        let record = mod_record(checked, shaped, linkdata, shared, model as usize)?;
        for (what, lo, hi) in [("set", row[2], row[3]), ("clear", row[4], row[5])] {
            let mask = u64::from(lo) | (u64::from(hi) << 32);
            if let Some(bit) = (0..64).find(|bit| mask & (1u64 << bit) != 0 && !record.slots.contains(bit)) {
                return Err(format!(
                    "table 52 key {{w0=0x{model:x},w1=0x{id:x}}}: {what} mask 0x{mask:x} has bit {bit}, which model {model}'s entry-54 record has no slot for"
                ));
            }
        }
    }
    Ok(())
}

fn insert_keyed(checked: &mut Checked, t: usize, sort: (u32, u32), row: &[u32], key: &str) -> Result<(), String> {
    if let Some(old) = checked.keyed_adds.insert((t, sort), row.to_vec()) {
        if old != row {
            return Err(format!("table {t} key {key}: added twice in this mod"));
        }
    }
    Ok(())
}

pub struct RowMod<'a> {
    pub id: &'a str,
    pub rows: &'a [RowPatch],
    pub needs: &'a [Need],
}

/// One byte a `[shared]` edit wrote, and the mod that wrote it.
#[derive(Clone, Debug)]
pub struct SharedByte {
    pub value: u8,
    pub owner: String,
    pub what: String,
}

/// The `[shared]` edits applied to vanilla, which the row patches then apply on top of.
#[derive(Default)]
pub struct SharedBase {
    /// The entries the shared edits rebuilt.
    pub entries: BTreeMap<usize, Vec<u8>>,
    /// Per entry: byte offset -> the shared edit that wrote it.
    pub claims: BTreeMap<usize, BTreeMap<usize, SharedByte>>,
}

#[derive(Debug, Default)]
pub struct RowsApplied {
    /// Rebuilt tables, only those a surviving row touches.
    pub entries: BTreeMap<usize, Vec<u8>>,
    /// Per applied mod: moveset entry -> section 2/3 word 2 values to rewrite.
    pub repoints: Vec<(String, usize, BTreeMap<u32, u32>)>,
    /// Per applied mod: the `for` entries and the rows copied for them.
    pub copies: Vec<(String, Vec<u32>, Vec<Copied>)>,
    /// (mod id, tables, row count).
    pub applied: Vec<(String, Vec<usize>, usize)>,
    pub refused: Vec<(String, String)>,
    /// One line per claim a later mod took over from an earlier one.
    pub notes: Vec<String>,
    /// Per applied mod: one line per edit written, with the row it resolved to or was added at.
    pub written: Vec<(String, Vec<String>)>,
}

/// Checks, merges and rebuilds.
pub fn apply(linkdata: &LinkData, mods: &[RowMod]) -> RowsApplied {
    apply_mode(linkdata, mods, false, &SharedBase::default())
}

/// As `apply`, but a later mod's word or delete wins.
pub fn apply_merged(linkdata: &LinkData, mods: &[RowMod]) -> RowsApplied {
    apply_mode(linkdata, mods, true, &SharedBase::default())
}

/// As `apply_merged`, on top of the `[shared]` edits; the later mod by id wins where both set one word.
pub fn apply_merged_on(linkdata: &LinkData, mods: &[RowMod], shared: &SharedBase) -> RowsApplied {
    apply_mode(linkdata, mods, true, shared)
}

fn apply_mode(
    linkdata: &LinkData,
    mods: &[RowMod],
    merge: bool,
    shared: &SharedBase,
) -> RowsApplied {
    let mut out = RowsApplied::default();
    let mut sorted: Vec<&RowMod> = mods.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(b.id));
    let mut base: BTreeMap<usize, Result<Table, String>> = BTreeMap::new();
    let mut shaped: BTreeMap<usize, Result<Shape, String>> = BTreeMap::new();
    let mut slots: BTreeMap<(usize, Slot), (Value, &str)> = BTreeMap::new();
    let mut words: BTreeMap<(usize, usize, usize), (u32, &str)> = BTreeMap::new();
    let mut deletes: BTreeMap<(usize, usize), &str> = BTreeMap::new();
    let mut keyed: BTreeMap<(usize, (u32, u32)), (Vec<u32>, &str)> = BTreeMap::new();
    let mut groups: Vec<(usize, Vec<u32>)> = Vec::new();
    let mut ends: Vec<(usize, Vec<u32>)> = Vec::new();
    let mut split_base = SplitBase {
        linkdata,
        shared,
        movesets: BTreeMap::new(),
        used: None,
    };
    let mut repointed: BTreeMap<(usize, u32), &str> = BTreeMap::new();
    let mut copy_groups: BTreeMap<(usize, u32), &str> = BTreeMap::new();
    let mut written: Vec<(String, Vec<Written>)> = Vec::new();
    for module in sorted {
        let split = if module.rows.iter().any(|row| !row.for_entries.is_empty()) {
            match split_rows(&mut base, &mut split_base, module.id, module.rows) {
                Ok(split) => Some(split),
                Err(reason) => {
                    out.refused.push((module.id.to_string(), reason));
                    continue;
                }
            }
        } else {
            None
        };
        let rows = split.as_ref().map_or(module.rows, |split| split.rows.as_slice());
        if let Some(split) = &split {
            let clash = split
                .repoints
                .iter()
                .flat_map(|(entry, map)| map.keys().map(move |key| (*entry, *key)))
                .find_map(|claim| repointed.get(&claim).map(|owner| (claim, *owner)))
                .map(|((entry, key), owner)| {
                    format!("conflict entry {entry}: this mod and {owner} both copy attack 0x{key:x} for it")
                })
                .or_else(|| {
                    split
                        .rows
                        .iter()
                        .filter(|row| matches!(row.table, 60 | 61 | 62) && row.key["w0"] >= COPY_KEYS_FROM)
                        .find_map(|row| copy_groups.get(&(row.table, row.key["w0"])).map(|owner| (row, *owner)))
                        .map(|(row, owner)| {
                            format!("conflict table {} key {{w0=0x{:x}}}: {owner} already copied rows under it", row.table, row.key["w0"])
                        })
                });
            if let Some(reason) = clash {
                out.refused.push((module.id.to_string(), reason));
                continue;
            }
        }
        let mut checked = match check_mod(&mut base, &mut shaped, linkdata, shared, module.id, rows, module.needs) {
            Ok(checked) => checked,
            Err(reason) => {
                out.refused.push((module.id.to_string(), reason));
                continue;
            }
        };
        if merge && !shared.claims.is_empty() {
            out.notes.extend(keep_later_slots(&mut checked.slots, shared, module.id));
        }
        match shapes::settle(&checked.slots, &slots, module.id, merge) {
            Ok(notes) => out.notes.extend(notes),
            Err(reason) => {
                out.refused.push((module.id.to_string(), reason));
                continue;
            }
        }
        let settled = if merge {
            settle(&checked, &base, shared, &mut words, &mut deletes, &keyed, module.id)
        } else {
            clash(&checked, &base, &words, &deletes, &keyed).map(|()| (Vec::new(), BTreeSet::new()))
        };
        let dropped = match settled {
            Ok((notes, dropped)) => {
                out.notes.extend(notes);
                dropped
            }
            Err(reason) => {
                out.refused.push((module.id.to_string(), reason));
                continue;
            }
        };
        for (claim, value) in &checked.words {
            if dropped.contains(claim) {
                continue;
            }
            words.insert(*claim, (*value, module.id));
        }
        for row in &checked.deletes {
            deletes.insert(*row, module.id);
        }
        for (t, slot, value) in &checked.slots {
            slots.insert((*t, slot.clone()), (value.clone(), module.id));
        }
        for (claim, row) in &checked.keyed_adds {
            keyed.insert(*claim, (row.clone(), module.id));
        }
        groups.extend(checked.group_adds.iter().cloned());
        ends.extend(checked.end_adds.iter().cloned());
        if let Some(split) = split {
            for (entry, map) in split.repoints {
                for key in map.keys() {
                    repointed.insert((entry, *key), module.id);
                }
                out.repoints.push((module.id.to_string(), entry, map));
            }
            for row in &split.rows {
                if matches!(row.table, 60 | 61 | 62) && row.key["w0"] >= COPY_KEYS_FROM {
                    copy_groups.insert((row.table, row.key["w0"]), module.id);
                }
            }
            for (entries, copies) in split.copies {
                out.copies.push((module.id.to_string(), entries, copies));
            }
        }
        if checked.rows > 0 {
            written.push((module.id.to_string(), checked.written));
            out.applied.push((
                module.id.to_string(),
                checked.tables.iter().copied().collect(),
                checked.rows,
            ));
        }
    }
    let mut reshaped: BTreeMap<usize, Shape> = BTreeMap::new();
    for ((t, slot), (value, _)) in &slots {
        let Some(Ok(shape)) = shaped.get(t) else {
            continue;
        };
        reshaped.entry(*t).or_insert_with(|| shape.clone()).set(slot, value);
    }
    let mut finals: BTreeMap<usize, Vec<Vec<u32>>> = BTreeMap::new();
    for (t, shape) in reshaped {
        out.entries.insert(t, shape.to_bytes());
    }
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    touched.extend(words.keys().map(|(t, _, _)| *t));
    touched.extend(deletes.keys().map(|(t, _)| *t));
    touched.extend(keyed.keys().map(|(t, _)| *t));
    touched.extend(groups.iter().map(|(t, _)| *t));
    touched.extend(ends.iter().map(|(t, _)| *t));
    for t in touched {
        let Some(Ok(table)) = base.get(&t) else {
            continue;
        };
        let mut table = table.clone();
        for (&(_, at, word), &(value, _)) in words.range((t, 0, 0)..(t + 1, 0, 0)) {
            table.rows[at][word] = value;
        }
        let mut rows: Vec<Vec<u32>> = table
            .rows
            .iter()
            .enumerate()
            .filter(|(at, _)| !deletes.contains_key(&(t, *at)))
            .map(|(_, row)| row.clone())
            .collect();
        let group = match table.layout.key {
            Key::Group { group, .. } => group,
            _ => 0,
        };
        for (_, row) in groups.iter().filter(|(gt, _)| *gt == t) {
            let at = match rows.iter().rposition(|existing| existing[group] == row[group]) {
                Some(last) => last + 1,
                None => rows
                    .iter()
                    .position(|existing| existing[group] > row[group])
                    .unwrap_or(rows.len()),
            };
            rows.insert(at, row.clone());
        }
        for (&(_, sort), (row, _)) in keyed.range((t, (0, 0))..(t + 1, (0, 0))) {
            let at = if table.layout.key == Key::Row || table.layout.add_at == AddAt::End {
                rows.len()
            } else if let Some(last) = (table.layout.key_words().len() == 2)
                .then(|| rows.iter().rposition(|existing| existing[0] == row[0]))
                .flatten()
            {
                if table.layout.add_at == AddAt::Key {
                    let first = rows.iter().position(|existing| existing[0] == row[0]).unwrap_or(last);
                    first + rows[first..=last].iter().position(|existing| existing[1] > row[1]).unwrap_or(last + 1 - first)
                } else {
                    last + 1
                }
            } else {
                rows.iter()
                    .position(|existing| table.sort_key(existing) > sort)
                    .unwrap_or(rows.len())
            };
            rows.insert(at, row.clone());
        }
        rows.extend(ends.iter().filter(|(et, _)| *et == t).map(|(_, row)| row.clone()));
        table.rows = rows;
        out.entries.insert(t, table.to_bytes());
        finals.insert(t, table.rows);
    }
    let mut proofs: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for ((t, slot), (value, owner)) in &slots {
        let (Slot::NameAdd { block, index }, Value::Name(name)) = (slot, value) else {
            continue;
        };
        let shown = String::from_utf8_lossy(name);
        let found = out
            .entries
            .get(t)
            .ok_or_else(|| format!("table {t} was not rebuilt"))
            .and_then(|bytes| Shape::parse(layout(*t)?, bytes))
            .map(|shape| shape.names(*block).map(<[Vec<u8>]>::to_vec).unwrap_or_default());
        match found {
            Ok(names) if names.get(*index) == Some(name) => proofs.entry(owner.to_string()).or_default().push(format!(
                "table {t} read back key {{block={block}}}: {} names, name {index} (0x{index:x}) is {shown:?}",
                names.len()
            )),
            Ok(_) => out.refused.push((owner.to_string(), format!("table {t} read back key {{block={block}}}: name {index} is not {shown:?}"))),
            Err(reason) => out.refused.push((owner.to_string(), format!("table {t} read back: {reason}"))),
        }
    }
    for ((t, slot), (value, owner)) in &slots {
        let (Slot::SlotAdd { block, index }, Value::Name(name)) = (slot, value) else {
            continue;
        };
        let shown = String::from_utf8_lossy(name);
        let found = out
            .entries
            .get(t)
            .ok_or_else(|| format!("table {t} was not rebuilt"))
            .and_then(|bytes| Shape::parse(layout(*t)?, bytes))
            .and_then(|shape| shape.slot_record(*block));
        match found {
            Ok(record) => match record.names.iter().position(|have| have == name) {
                Some(at) if record.slots[at] == *index => proofs.entry(owner.to_string()).or_default().push(format!(
                    "table {t} read back key {{block={block}}}: {} slots, part {shown:?} at slot {index} (bit 0x{:x}), hash31 0x{:08x}",
                    record.slots.len(),
                    1u64 << index,
                    hash31(name)
                )),
                _ => out.refused.push((owner.to_string(), format!("table {t} read back key {{block={block}}}: part {shown:?} is not at slot {index}"))),
            },
            Err(reason) => out.refused.push((owner.to_string(), format!("table {t} read back: {reason}"))),
        }
    }
    for ((t, sort), (row, owner)) in &keyed {
        if *t != 52 {
            continue;
        }
        let group: Vec<&Vec<u32>> = finals.get(t).map_or(Vec::new(), |rows| rows.iter().filter(|r| r[0] == sort.0).collect());
        let present = group.iter().any(|r| *r == row);
        let sorted = group.windows(2).all(|pair| pair[0][1] < pair[1][1]);
        let mask = |lo: u32, hi: u32| u64::from(lo) | (u64::from(hi) << 32);
        if present && sorted {
            proofs.entry(owner.to_string()).or_default().push(format!(
                "table 52 read back model {}: {} rows sorted by id, id {} set=0x{:016x} clear=0x{:016x}",
                sort.0,
                group.len(),
                sort.1,
                mask(row[2], row[3]),
                mask(row[4], row[5])
            ));
        } else {
            out.refused.push((owner.to_string(), format!("table 52 read back model {}: row id {} present={present}, group sorted={sorted}", sort.0, sort.1)));
        }
    }
    for (id, edits) in written {
        let lines = edits
            .into_iter()
            .map(|edit| {
                let at = edit.added.as_ref().map_or(String::new(), |row| {
                    match finals.get(&edit.table).and_then(|rows| rows.iter().position(|existing| existing == row)) {
                        Some(at) => format!(" row {at}"),
                        None => " (row not in the result)".to_string(),
                    }
                });
                format!("table {} {} {}{at}", edit.table, shapes::op_name(edit.op), edit.place)
            })
            .collect();
        let mut lines: Vec<String> = lines;
        lines.extend(proofs.remove(&id).unwrap_or_default());
        out.written.push((id, lines));
    }
    out
}

/// The part-name hash the game takes of an entry-54 name at load (0x1415e1270).
pub fn hash31(name: &[u8]) -> u32 {
    let mut hash = 0u32;
    let mut multiplier = 1u32;
    for &byte in name {
        multiplier = multiplier.wrapping_mul(0x1f);
        hash = hash.wrapping_add((byte as i8 as i32 as u32).wrapping_mul(multiplier));
    }
    hash
}

fn describe_row(base: &BTreeMap<usize, Result<Table, String>>, t: usize, at: usize) -> String {
    match base.get(&t) {
        Some(Ok(table)) => match &table.layout.key {
            Key::Row if table.layout.allows(Op::Add) => format!("row=0x{at:x}"),
            Key::Row => format!("row {at}"),
            Key::Words(words) if words.len() == 2 => {
                format!("w0=0x{:x},w1=0x{:x}", table.rows[at][words[0]], table.rows[at][words[1]])
            }
            Key::Group { group, by } => {
                format!("w{group}=0x{:x},w{by}=0x{:x},row {at}", table.rows[at][*group], table.rows[at][*by])
            }
            _ => format!("w0=0x{:x}", table.rows[at][0]),
        },
        _ => format!("row {at}"),
    }
}

/// The shared edit that wrote the four bytes at `offset`, with the value they hold now.
fn shared_word<'a>(shared: &'a SharedBase, t: usize, offset: usize) -> Option<(&'a SharedByte, u32)> {
    let claims = shared.claims.get(&t)?;
    let claim = (offset..offset + 4)
        .filter_map(|at| claims.get(&at))
        .max_by(|a, b| a.owner.cmp(&b.owner))?;
    let bytes = shared.entries.get(&t)?;
    let word = u32::from_le_bytes(bytes.get(offset..offset + 4)?.try_into().ok()?);
    Some((claim, word))
}

/// The last shared edit that wrote a byte anywhere in `start..start + len`.
fn shared_run<'a>(shared: &'a SharedBase, t: usize, start: usize, len: usize) -> Option<&'a SharedByte> {
    let claims = shared.claims.get(&t)?;
    (start..start + len)
        .filter_map(|at| claims.get(&at))
        .max_by(|a, b| a.owner.cmp(&b.owner))
}

/// The byte offset a parts-table slot names, where a shared edit can be compared with it.
fn slot_offset(t: usize, slot: &Slot) -> Option<usize> {
    let spec = layout(t).ok()?;
    match (slot, &spec.kind) {
        (Slot::Word { part, row, word }, Kind::Parts(parts)) => {
            let part = parts.get(*part)?;
            (*row < part.count).then(|| part.start + row * part.row_size + 4 * word)
        }
        _ => None,
    }
}

/// Drops the slots a later shared edit sets differently, and notes both directions.
fn keep_later_slots(slots: &mut Vec<(usize, Slot, Value)>, shared: &SharedBase, id: &str) -> Vec<String> {
    let mut notes = Vec::new();
    slots.retain(|(t, slot, value)| {
        let Value::Word(set) = value else {
            return true;
        };
        let Some(offset) = slot_offset(*t, slot) else {
            return true;
        };
        let Some((claim, current)) = shared_word(shared, *t, offset) else {
            return true;
        };
        if claim.owner == id || *set == current {
            return true;
        }
        let which = layout(*t).map_or(String::new(), |spec| shapes::describe(spec, slot));
        if claim.owner.as_str() > id {
            notes.push(format!(
                "later wins: {} overrides {id} in entry {t} at byte 0x{offset:x}: {which} = 0x{set:x} -> {}",
                claim.owner, claim.what
            ));
            return false;
        }
        notes.push(format!(
            "later wins: {id} overrides {} in entry {t} at byte 0x{offset:x}: {} -> {which} = 0x{set:x}",
            claim.owner, claim.what
        ));
        true
    });
    notes
}

fn settle<'a>(
    checked: &Checked,
    base: &BTreeMap<usize, Result<Table, String>>,
    shared: &SharedBase,
    words: &mut BTreeMap<(usize, usize, usize), (u32, &'a str)>,
    deletes: &mut BTreeMap<(usize, usize), &'a str>,
    keyed: &BTreeMap<(usize, (u32, u32)), (Vec<u32>, &'a str)>,
    id: &str,
) -> Result<(Vec<String>, BTreeSet<(usize, usize, usize)>), String> {
    for (claim, row) in &checked.keyed_adds {
        if let Some((other, owner)) = keyed.get(claim) {
            if other != row {
                return Err(format!(
                    "conflict table {} key {{w0=0x{:x}}}: {owner} and {id} add different rows; {owner} stays applied",
                    claim.0, claim.1 .0
                ));
            }
        }
    }
    let mut notes = Vec::new();
    let mut dropped: BTreeSet<(usize, usize, usize)> = BTreeSet::new();
    for (&(t, at, word), &value) in &checked.words {
        let offset = base
            .get(&t)
            .and_then(|table| table.as_ref().ok())
            .map(|table| table.layout.start + at * table.layout.row_size + word * 4);
        if let Some(offset) = offset {
            if let Some((claim, current)) = shared_word(shared, t, offset) {
                if claim.owner != id && current != value {
                    if claim.owner.as_str() > id {
                        notes.push(format!(
                            "later wins: {} overrides {id} in entry {t} at byte 0x{offset:x}: w{word} = 0x{value:x} -> {}",
                            claim.owner, claim.what
                        ));
                        dropped.insert((t, at, word));
                        continue;
                    }
                    notes.push(format!(
                        "later wins: {id} overrides {} in entry {t} at byte 0x{offset:x}: {} -> w{word} = 0x{value:x}",
                        claim.owner, claim.what
                    ));
                }
            }
        }
        if let Some(&(other, owner)) = words.get(&(t, at, word)) {
            if other != value && owner != id {
                notes.push(format!(
                    "later wins: {id} overrides {owner} in table {t} key {{{}}} w{word}: 0x{other:x} -> 0x{value:x}",
                    describe_row(base, t, at)
                ));
            }
        }
        if let Some(owner) = deletes.remove(&(t, at)) {
            notes.push(format!(
                "later wins: {id} overrides {owner} in table {t} key {{{}}}: {owner} deletes the row, {id} replaces w{word}, so the row stays",
                describe_row(base, t, at)
            ));
        }
    }
    for &(t, at) in &checked.deletes {
        if let Some(table) = base.get(&t).and_then(|table| table.as_ref().ok()) {
            let start = table.layout.start + at * table.layout.row_size;
            if let Some(claim) = shared_run(shared, t, start, table.layout.row_size) {
                return Err(format!(
                    "conflict table {t} key {{{}}}: {id} deletes a row that a [shared] edit of {} writes ({})",
                    describe_row(base, t, at),
                    claim.owner,
                    claim.what
                ));
            }
        }
        let replaced: Vec<(usize, &str)> = words
            .range((t, at, 0)..(t, at + 1, 0))
            .map(|(&(_, _, word), &(_, owner))| (word, owner))
            .collect();
        for (word, owner) in replaced {
            words.remove(&(t, at, word));
            notes.push(format!(
                "later wins: {id} overrides {owner} in table {t} key {{{}}}: {owner} replaces w{word}, {id} deletes the row",
                describe_row(base, t, at)
            ));
        }
    }
    Ok((notes, dropped))
}

fn clash(
    checked: &Checked,
    base: &BTreeMap<usize, Result<Table, String>>,
    words: &BTreeMap<(usize, usize, usize), (u32, &str)>,
    deletes: &BTreeMap<(usize, usize), &str>,
    keyed: &BTreeMap<(usize, (u32, u32)), (Vec<u32>, &str)>,
) -> Result<(), String> {
    let describe = |t: usize, at: usize| describe_row(base, t, at);
    for (&(t, at, word), &value) in &checked.words {
        if let Some(&(other, owner)) = words.get(&(t, at, word)) {
            if other != value {
                return Err(format!(
                    "conflict table {t} key {{{}}} w{word}: this mod sets 0x{value:x}, {owner} sets 0x{other:x}",
                    describe(t, at)
                ));
            }
        }
        if let Some(owner) = deletes.get(&(t, at)) {
            return Err(format!(
                "conflict table {t} key {{{}}}: this mod replaces w{word}, {owner} deletes the row",
                describe(t, at)
            ));
        }
    }
    for &(t, at) in &checked.deletes {
        if let Some((_, &(_, owner))) = words.range((t, at, 0)..(t, at + 1, 0)).next() {
            return Err(format!(
                "conflict table {t} key {{{}}}: this mod deletes the row, {owner} replaces it",
                describe(t, at)
            ));
        }
    }
    for (claim, row) in &checked.keyed_adds {
        if let Some((other, owner)) = keyed.get(claim) {
            if other != row {
                return Err(format!(
                    "conflict table {} key {{w0=0x{:x}}}: this mod and {owner} add different rows",
                    claim.0, claim.1 .0
                ));
            }
        }
    }
    Ok(())
}

/// `[[row]]` blocks that turn `base` into `modded` for one table.
pub fn diff_toml(table: usize, base: &[u8], modded: &[u8]) -> Result<String, String> {
    let old = Table::parse(table, base)?;
    let new = Table::parse(table, modded)?;
    if old.head[4.min(old.head.len())..] != new.head[4.min(new.head.len())..] || old.tail != new.tail {
        return Err(format!("table {table}: bytes outside the rows changed; a row patch cannot carry that"));
    }
    let hex = |values: &[u32]| values.iter().map(|v| format!("0x{v:x}")).collect::<Vec<_>>().join(", ");
    let pairs = |pairs: &[(usize, u32)]| {
        pairs.iter().map(|(w, v)| format!("w{w} = 0x{v:x}")).collect::<Vec<_>>().join(", ")
    };
    let mut out = String::new();
    let mut replace = |key: String, before: &[u32], after: &[u32], was_row: bool| {
        let changed: Vec<usize> = (0..before.len()).filter(|&w| before[w] != after[w]).collect();
        if changed.is_empty() {
            return;
        }
        let was: Vec<(usize, u32)> = changed.iter().map(|&w| (w, before[w])).collect();
        let set: Vec<(usize, u32)> = changed.iter().map(|&w| (w, after[w])).collect();
        out.push_str(&format!(
            "\n[[row]]\ntable = {table}\nop = \"replace\"\nkey = {{ {key} }}\nwas = {{ {} }}\nset = {{ {} }}\n",
            pairs(&was),
            pairs(&set)
        ));
        if was_row {
            out.push_str(&format!("was_row = [{}]\n", hex(before)));
        }
    };
    let mut dels = String::new();
    let mut adds = String::new();
    let mut add = |key: String, row: &[u32]| {
        adds.push_str(&format!(
            "\n[[row]]\ntable = {table}\nop = \"add\"\nkey = {{ {key} }}\nrow = [{}]\n",
            hex(row)
        ));
    };
    let by_position = old.layout.key == Key::Row || old.layout.w0_is_row;
    match &old.layout.key {
        _ if by_position => {
            let fixed = !old.layout.allows(Op::Add);
            if new.rows.len() < old.rows.len() || (fixed && new.rows.len() != old.rows.len()) {
                return Err(format!("table {table}: rows were removed or added; it takes replaces only"));
            }
            for (at, before) in old.rows.iter().enumerate() {
                let key = if old.layout.w0_is_row { format!("w0 = 0x{at:x}") } else { format!("row = 0x{at:x}") };
                replace(key, before, &new.rows[at], false);
            }
            if new.rows.len() > old.rows.len() + 1 {
                return Err(format!("table {table}: more than one appended row"));
            }
            for (at, row) in new.rows.iter().enumerate().skip(old.rows.len()) {
                add(format!("row = 0x{at:x}"), row);
            }
        }
        Key::Words(words) if !words.is_empty() => {
            let key_of = |row: &[u32]| old.sort_key(row);
            let show = |row: &[u32]| match words.len() {
                2 => format!("w0 = 0x{:x}, w1 = 0x{:x}", row[0], row[1]),
                _ => format!("w0 = 0x{:x}", row[0]),
            };
            let after: BTreeMap<(u32, u32), &Vec<u32>> = new.rows.iter().map(|row| (key_of(row), row)).collect();
            let before: BTreeMap<(u32, u32), &Vec<u32>> = old.rows.iter().map(|row| (key_of(row), row)).collect();
            for row in &old.rows {
                match after.get(&key_of(row)) {
                    Some(changed) => replace(show(row), row, changed, false),
                    None => dels.push_str(&format!(
                        "\n[[row]]\ntable = {table}\nop = \"delete\"\nkey = {{ {} }}\nrow = [{}]\n",
                        show(row),
                        hex(row)
                    )),
                }
            }
            for row in &new.rows {
                if !before.contains_key(&key_of(row)) {
                    add(show(row), row);
                }
            }
        }
        Key::Words(_) if old.layout.allows(Op::Add) => {
            if new.rows.len() < old.rows.len() || new.rows[..old.rows.len()] != old.rows[..] {
                return Err(format!(
                    "table {table}: base rows were changed or removed; a table with no key takes appended rows only"
                ));
            }
            for row in &new.rows[old.rows.len()..] {
                add(String::new(), row);
            }
        }
        Key::Words(_) | Key::Row => {
            return Err(format!("table {table}: a table with no key cannot be diffed into row patches yet"));
        }
        Key::Group { .. } => {
            let group = |rows: &[Vec<u32>]| {
                let mut groups: BTreeMap<u32, Vec<Vec<u32>>> = BTreeMap::new();
                for row in rows {
                    groups.entry(row[0]).or_default().push(row.clone());
                }
                groups
            };
            let (old_groups, new_groups) = (group(&old.rows), group(&new.rows));
            for (w0, before) in &old_groups {
                let after = new_groups.get(w0).cloned().unwrap_or_default();
                if after.len() < before.len() {
                    return Err(format!("table {table}: rows of group 0x{w0:x} were removed"));
                }
                for (at, row) in before.iter().enumerate() {
                    let n = before[..at].iter().filter(|r| r[1] == row[1]).count();
                    if after[at][1] != row[1] {
                        return Err(format!("table {table}: word 1 of a group 0x{w0:x} row changed"));
                    }
                    replace(format!("w0 = 0x{w0:x}, w1 = 0x{:x}, n = {n}", row[1]), row, &after[at], true);
                }
                for row in &after[before.len()..] {
                    add(format!("w0 = 0x{w0:x}, w1 = 0x{:x}", row[1]), row);
                }
            }
            for (w0, rows) in &new_groups {
                if !old_groups.contains_key(w0) {
                    for row in rows {
                        add(format!("w0 = 0x{w0:x}, w1 = 0x{:x}", row[1]), row);
                    }
                }
            }
        }
    }
    out.push_str(&dels);
    out.push_str(&adds);
    Ok(out)
}

/// Copies start here; every vanilla key of 59-64 is below it.
pub const COPY_KEYS_FROM: u32 = 0x0100_0000;

/// One row of the chain of a split-on-write copy: (table, vanilla key) -> copy key.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Copied {
    pub table: usize,
    pub from: u32,
    pub to: u32,
}

#[derive(Default)]
struct Split {
    rows: Vec<RowPatch>,
    repoints: BTreeMap<usize, BTreeMap<u32, u32>>,
    copies: Vec<(Vec<u32>, Vec<Copied>)>,
}

pub fn fnv1a(text: &str) -> u32 {
    let mut hash: u32 = 0x811c_9dc5;
    for byte in text.bytes() {
        hash ^= byte as u32;
        hash = hash.wrapping_mul(0x0100_0193);
    }
    hash
}

/// First key of a mod's copy range.
pub fn copy_range_start(id: &str) -> u32 {
    COPY_KEYS_FROM + ((fnv1a(id) % 0x1_0000) << 8)
}

struct SplitBase<'a> {
    linkdata: &'a LinkData,
    shared: &'a SharedBase,
    movesets: BTreeMap<usize, Result<Vec<u32>, String>>,
    used: Option<Result<std::collections::HashSet<u32>, String>>,
}

impl SplitBase<'_> {
    fn fired(&mut self, entry: usize) -> Result<Vec<u32>, String> {
        let linkdata = self.linkdata;
        self.movesets
            .entry(entry)
            .or_insert_with(|| {
                if !(crate::ids::FIRST_MOVESET..=crate::ids::LAST_MOVESET).contains(&entry) {
                    return Err(format!("for entry {entry} is not a moveset entry (68-267)"));
                }
                let moveset = crate::moveset::Moveset::parse(&linkdata.entry(entry)?)
                    .map_err(|error| format!("moveset entry {entry}: {error}"))?;
                let mut fired = Vec::new();
                for section in [2, 3] {
                    for record in moveset.table(section)?.records {
                        fired.push(crate::moveset::word(&record, 2));
                    }
                }
                Ok(fired)
            })
            .clone()
    }

    fn used(&mut self) -> Result<&std::collections::HashSet<u32>, String> {
        let linkdata = self.linkdata;
        self.used
            .get_or_insert_with(|| crate::ids::used_ids(linkdata))
            .as_ref()
            .map_err(Clone::clone)
    }
}

const CHAIN_TABLES: [usize; 6] = [59, 60, 61, 62, 63, 64];

fn chain(tables: &BTreeMap<usize, Table>, root: u32, out: &mut BTreeSet<(usize, u32)>) {
    let Some(row) = tables[&59].rows.iter().find(|row| row[0] == root) else {
        return;
    };
    if !out.insert((59, root)) {
        return;
    }
    let (w8, w9) = (row[8], row[9]);
    for t in [60, 61, 62] {
        if tables[&t].rows.iter().any(|row| row[0] == root) {
            out.insert((t, root));
        }
    }
    let linked = if w9 == u32::MAX { root } else { w9 };
    if tables[&63].rows.iter().any(|row| row[0] == linked) {
        out.insert((63, linked));
    }
    let hit = if w8 == u32::MAX { root } else { w8 };
    if tables[&64].rows.iter().any(|row| row[0] == hit) {
        out.insert((64, hit));
    }
    let children: Vec<u32> = tables[&60]
        .rows
        .iter()
        .filter(|row| row[0] == root)
        .map(|row| row[3])
        .collect();
    for child in children {
        chain(tables, child, out);
    }
}

fn split_rows(
    base: &mut BTreeMap<usize, Result<Table, String>>,
    split_base: &mut SplitBase,
    id: &str,
    rows: &[RowPatch],
) -> Result<Split, String> {
    let mut tables = BTreeMap::new();
    for t in CHAIN_TABLES {
        let table = base
            .entry(t)
            .or_insert_with(|| match split_base.shared.entries.get(&t) {
                Some(bytes) => Table::parse(t, bytes),
                None => split_base.linkdata.entry(t).and_then(|bytes| Table::parse(t, &bytes)),
            })
            .clone()?;
        tables.insert(t, table);
    }
    let mut by_for: BTreeMap<Vec<u32>, Vec<&RowPatch>> = BTreeMap::new();
    for row in rows.iter().filter(|row| !row.for_entries.is_empty()) {
        let mut entries = row.for_entries.clone();
        entries.sort_unstable();
        entries.dedup();
        by_for.entry(entries).or_default().push(row);
    }
    let mut split = Split::default();
    let mut next = copy_range_start(id);
    let mut taken: BTreeSet<u32> = BTreeSet::new();
    for (entries, patches) in by_for {
        let mut fired: BTreeSet<u32> = BTreeSet::new();
        for &entry in &entries {
            fired.extend(split_base.fired(entry as usize)?);
        }
        let roots: Vec<u32> = fired
            .iter()
            .copied()
            .filter(|key| tables[&59].rows.iter().any(|row| row[0] == *key))
            .collect();
        let mut chains: BTreeMap<u32, BTreeSet<(usize, u32)>> = BTreeMap::new();
        for &root in &roots {
            let mut members = BTreeSet::new();
            chain(&tables, root, &mut members);
            chains.insert(root, members);
        }
        let mut members: BTreeSet<(usize, u32)> = BTreeSet::new();
        let mut targets = Vec::new();
        for patch in &patches {
            let t = patch.table;
            let key = show_key(&patch.key);
            if patch.op != Op::Replace {
                return Err(format!("table {t} key {key}: a row with `for` must be a replace"));
            }
            if !CHAIN_TABLES.contains(&t) {
                return Err(format!("table {t} key {key}: `for` copies rows of 59-64 only"));
            }
            let table = &tables[&t];
            let at = table.resolve(t, &patch.key)?;
            let row = &table.rows[at];
            for (word, value) in words_of(t, &table.layout, &patch.was)? {
                if row[word] != value {
                    return Err(format!(
                        "table {t} key {key} w{word}: expected 0x{value:x}, found 0x{:x}",
                        row[word]
                    ));
                }
            }
            if let Some(want) = &patch.was_row {
                if want != row {
                    return Err(format!("table {t} key {key}: was_row differs from the base"));
                }
            }
            let set = words_of(t, &table.layout, &patch.set)?;
            if set.is_empty() {
                return Err(format!("table {t} key {key}: replace sets no words"));
            }
            for word in set.keys() {
                if *word == 0 {
                    return Err(format!("table {t} key {key}: w0 is the key and cannot be replaced"));
                }
                if !patch.was.contains_key(&format!("w{word}")) && patch.was_row.is_none() {
                    return Err(format!("table {t} key {key}: w{word} is set without its was value"));
                }
            }
            let reached: Vec<&BTreeSet<(usize, u32)>> = chains
                .values()
                .filter(|members| members.contains(&(t, row[0])))
                .collect();
            if reached.is_empty() {
                return Err(format!(
                    "table {t} key {key}: no section 2 or 3 row of entries {:?} fires an attack that reaches it",
                    entries
                ));
            }
            for found in reached {
                members.extend(found.iter().copied());
            }
            let place = if matches!(t, 60 | 61 | 62) {
                table.rows[..at].iter().filter(|r| r[0] == row[0]).count()
            } else {
                0
            };
            targets.push((t, row[0], place, set));
        }
        let mut new_key: BTreeMap<(usize, u32), u32> = BTreeMap::new();
        let mut alloc = |split_base: &mut SplitBase| -> Result<u32, String> {
            let used = split_base.used()?;
            while used.contains(&next) || taken.contains(&next) {
                next = next.checked_add(1).ok_or("ran out of copy keys")?;
            }
            taken.insert(next);
            Ok(next)
        };
        for &(t, k) in &members {
            let link = if t == 64 { 8 } else { 9 };
            let same_key = matches!(t, 63 | 64)
                && tables[&59].rows.iter().any(|row| row[0] == k && row[link] == u32::MAX)
                && new_key.contains_key(&(59, k));
            if same_key {
                new_key.insert((t, k), new_key[&(59, k)]);
            } else if matches!(t, 59 | 63 | 64) {
                new_key.insert((t, k), alloc(split_base)?);
            }
        }
        let k59 = |k: u32| new_key.get(&(59, k)).copied();
        let mut copies = Vec::new();
        for &(t, k) in &members {
            let to = if matches!(t, 63 | 64) { new_key[&(t, k)] } else { k59(k).unwrap() };
            copies.push(Copied { table: t, from: k, to });
            let mut generated: Vec<Vec<u32>> = tables[&t]
                .rows
                .iter()
                .filter(|row| row[0] == k)
                .cloned()
                .collect();
            for row in &mut generated {
                row[0] = to;
                match t {
                    59 => {
                        if let Some(&n) = new_key.get(&(64, row[8])) {
                            row[8] = n;
                        }
                        if let Some(&n) = new_key.get(&(63, row[9])) {
                            row[9] = n;
                        }
                    }
                    60 => {
                        if let Some(n) = k59(row[3]) {
                            row[3] = n;
                        }
                    }
                    _ => {}
                }
            }
            for &(tt, tk, place, ref set) in &targets {
                if tt == t && tk == k {
                    for (word, value) in set {
                        generated[place][*word] = *value;
                    }
                }
            }
            for row in generated {
                let mut key = BTreeMap::from([("w0".to_string(), row[0])]);
                if matches!(t, 60 | 61 | 62) {
                    key.insert("w1".to_string(), row[1]);
                }
                split.rows.push(RowPatch {
                    table: t,
                    op: Op::Add,
                    key,
                    was: BTreeMap::new(),
                    set: BTreeMap::new(),
                    row: Some(row),
                    was_row: None,
                    seen_in: Vec::new(),
                    also_used_by: Vec::new(),
                    for_entries: Vec::new(),
                    reason: None,
                    part: None,
                    bytes: None,
                    index: None,
                    name: None,
                    when: None,
                    copy_of: None,
                });
            }
        }
        for &entry in &entries {
            let fired = split_base.fired(entry as usize)?;
            let repoint = split.repoints.entry(entry as usize).or_default();
            for value in fired {
                if let Some(n) = k59(value) {
                    if let Some(old) = repoint.insert(value, n) {
                        if old != n {
                            return Err(format!(
                                "entry {entry}: attack 0x{value:x} is copied twice for it by this mod"
                            ));
                        }
                    }
                }
            }
        }
        split.copies.push((entries, copies));
    }
    split
        .rows
        .extend(rows.iter().filter(|row| row.for_entries.is_empty()).cloned());
    Ok(split)
}

/// Section 2 and 3 word 2 rewrites in a moveset payload.
pub fn repoint_moveset(payload: &[u8], map: &BTreeMap<u32, u32>) -> Result<Vec<u8>, String> {
    let mut moveset = crate::moveset::Moveset::parse(payload)?;
    for section in [2, 3] {
        let mut table = moveset.table(section)?;
        for record in &mut table.records {
            let value = crate::moveset::word(record, 2);
            if let Some(&to) = map.get(&value) {
                crate::moveset::set_word(record, 2, to);
            }
        }
        moveset.set_table(section, table);
    }
    Ok(moveset.to_binary())
}
