//! Row patches on the shared tables (`[[row]]` and `[[need]]` in a mod's edits file).

use std::collections::{BTreeMap, BTreeSet};

use serde::Deserialize;

use crate::{
    container::{read_u32, LinkData},
    recipe::word_index,
    tables::{
        EFFECT_ROW_SIZE, EFFECT_ROWS, EFFECT_START, GROWTH_NODES_START, GROWTH_NODE_COUNT,
        GROWTH_NODE_SIZE, SKILL19_ROW_SIZE, SKILL19_ROWS, SKILL19_START, SKILL_ROWS, SKILL_ROW_SIZE,
        TYPE_ROW_SIZE, TYPES_START,
    },
};

#[derive(Clone, Copy, Debug, Deserialize, PartialEq, Eq)]
#[serde(rename_all = "lowercase")]
pub enum Op {
    Replace,
    Add,
    Delete,
}

#[derive(Clone, Debug, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct RowPatch {
    pub table: usize,
    pub op: Op,
    pub key: BTreeMap<String, u32>,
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

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Kind {
    /// 59, 63, 64: unique sorted word 0.
    Unique,
    /// 60, 61, 62: groups by word 0.
    Group,
    /// 67: unique (word 0, word 1); an add goes after its group's last row.
    Pair,
    /// 3360: the row index is the key; replace or append.
    Indexed,
    /// 0 and 17: word 0 equals the row position; replace only.
    Fixed,
    /// 19 and 50: the row index is the key with an explicit row count.
    Position,
}

#[derive(Clone, Copy, Debug)]
struct Layout {
    kind: Kind,
    row_size: usize,
    start: usize,
}

impl Layout {
    fn words(&self) -> usize {
        self.row_size / 4
    }

    fn key_words(&self) -> &'static [usize] {
        match self.kind {
            Kind::Unique | Kind::Group | Kind::Fixed => &[0],
            Kind::Pair => &[0, 1],
            Kind::Indexed | Kind::Position => &[],
        }
    }
}

/// The tables row patches can name.
pub const ROW_TABLES: [usize; 13] = [0, 17, 19, 40, 50, 59, 60, 61, 62, 63, 64, 67, 3360];

fn layout(table: usize) -> Result<Layout, String> {
    let (kind, row_size, start) = match table {
        0 => (Kind::Fixed, SKILL_ROW_SIZE, 0),
        17 => (Kind::Fixed, GROWTH_NODE_SIZE, GROWTH_NODES_START),
        19 => (Kind::Position, SKILL19_ROW_SIZE, SKILL19_START),
        40 => (Kind::Position, TYPE_ROW_SIZE, TYPES_START),
        50 => (Kind::Position, EFFECT_ROW_SIZE, EFFECT_START),
        59 => (Kind::Unique, 192, 16),
        60 => (Kind::Group, 48, 16),
        61 | 62 => (Kind::Group, 16, 16),
        63 => (Kind::Unique, 48, 16),
        64 => (Kind::Unique, 96, 16),
        67 => (Kind::Pair, 16, 16),
        3360 => (Kind::Indexed, 64, 16),
        _ => {
            return Err(format!(
                "table {table} takes no row patches (supported: 0, 17, 19, 40, 50, 59-64, 67, 3360)"
            ))
        }
    };
    Ok(Layout {
        kind,
        row_size,
        start,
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
        let count = match (table, layout.kind) {
            (0, _) => (bytes.len() / SKILL_ROW_SIZE).min(SKILL_ROWS),
            (17, _) => GROWTH_NODE_COUNT,
            (19, _) => SKILL19_ROWS,
            (50, _) => EFFECT_ROWS,
            _ => {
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
        if layout.kind == Kind::Fixed {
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

    fn to_bytes(&self, table: usize) -> Vec<u8> {
        let mut out = self.head.clone();
        if !matches!(table, 0 | 17 | 19 | 50) {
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
        match self.layout.kind {
            Kind::Pair => (row[0], row[1]),
            _ => (row[0], 0),
        }
    }

    fn resolve(&self, table: usize, key: &BTreeMap<String, u32>) -> Result<usize, String> {
        let want = |names: &[&str]| -> Result<Vec<u32>, String> {
            for name in key.keys() {
                if !names.contains(&name.as_str()) {
                    return Err(format!(
                        "table {table}: key field {name:?} is not one of {}",
                        names.join(", ")
                    ));
                }
            }
            Ok(names
                .iter()
                .map(|name| key.get(*name).copied())
                .collect::<Option<Vec<u32>>>()
                .unwrap_or_default())
        };
        let shown = show_key(key);
        let found = match self.layout.kind {
            Kind::Unique | Kind::Fixed => {
                let w = want(&["w0"])?;
                let w0 = *w.first().ok_or_else(|| format!("table {table}: key needs w0"))?;
                self.rows.iter().position(|row| row[0] == w0)
            }
            Kind::Pair => {
                let w = want(&["w0", "w1"])?;
                if w.len() != 2 {
                    return Err(format!("table {table}: key needs w0 and w1"));
                }
                self.rows.iter().position(|row| row[0] == w[0] && row[1] == w[1])
            }
            Kind::Position => {
                for name in key.keys() {
                    if name != "row" {
                        return Err(format!("table {table}: key field {name:?} is not row"));
                    }
                }
                let Some(row) = key.get("row").copied() else {
                    return Err(format!("table {table}: key needs row"));
                };
                ((row as usize) < self.rows.len()).then_some(row as usize)
            }
            Kind::Group => {
                for name in key.keys() {
                    if !["w0", "w1", "n"].contains(&name.as_str()) {
                        return Err(format!("table {table}: key field {name:?} is not one of w0, w1, n"));
                    }
                }
                let (Some(w0), Some(w1)) = (key.get("w0"), key.get("w1")) else {
                    return Err(format!("table {table}: key needs w0 and w1"));
                };
                let n = key.get("n").copied().unwrap_or(0) as usize;
                self.rows
                    .iter()
                    .enumerate()
                    .filter(|(_, row)| row[0] == *w0 && row[1] == *w1)
                    .nth(n)
                    .map(|(at, _)| at)
            }
            Kind::Indexed => {
                let w = want(&["row"])?;
                let at = *w.first().ok_or_else(|| format!("table {table}: key needs row"))? as usize;
                (at < self.rows.len()).then_some(at)
            }
        };
        found.ok_or_else(|| format!("table {table} key {shown}: no such row in the base"))
    }
}

fn show_key(key: &BTreeMap<String, u32>) -> String {
    let parts: Vec<String> = key.iter().map(|(k, v)| format!("{k}=0x{v:x}")).collect();
    format!("{{{}}}", parts.join(","))
}

fn words_of(table: usize, layout: &Layout, values: &BTreeMap<String, u32>) -> Result<BTreeMap<usize, u32>, String> {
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
    deletes: BTreeSet<(usize, usize)>,
    keyed_adds: BTreeMap<(usize, (u32, u32)), Vec<u32>>,
    group_adds: Vec<(usize, Vec<u32>)>,
    tables: BTreeSet<usize>,
    rows: usize,
}

fn check_mod(
    base: &mut BTreeMap<usize, Result<Table, String>>,
    linkdata: &LinkData,
    rows: &[RowPatch],
    needs: &[Need],
) -> Result<Checked, String> {
    let mut checked = Checked::default();
    let mut load = |table: usize| -> Result<Table, String> {
        base.entry(table)
            .or_insert_with(|| linkdata.entry(table).and_then(|bytes| Table::parse(table, &bytes)))
            .clone()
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
        let table = load(t)?;
        let layout = table.layout;
        let key = show_key(&patch.key);
        checked.tables.insert(t);
        checked.rows += 1;
        match patch.op {
            Op::Replace => {
                let at = table.resolve(t, &patch.key)?;
                let row = &table.rows[at];
                if let Some(want) = &patch.was_row {
                    if want != row {
                        let word = (0..row.len().max(want.len()))
                            .find(|&w| want.get(w) != row.get(w))
                            .unwrap_or(0);
                        return Err(format!(
                            "table {t} key {key} w{word}: expected 0x{:x}, found 0x{:x} (was_row)",
                            want.get(word).copied().unwrap_or(0),
                            row.get(word).copied().unwrap_or(0)
                        ));
                    }
                }
                let was = words_of(t, &layout, &patch.was)?;
                for (word, value) in &was {
                    if row[*word] != *value {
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
                    if let Some(old) = checked.words.insert((t, at, word), value) {
                        if old != value {
                            return Err(format!("table {t} key {key} w{word}: set twice in this mod"));
                        }
                    }
                }
            }
            Op::Delete => {
                if matches!(layout.kind, Kind::Fixed | Kind::Indexed | Kind::Position) {
                    return Err(format!("table {t} takes no deletes"));
                }
                let at = table.resolve(t, &patch.key)?;
                let Some(want) = &patch.row else {
                    return Err(format!("table {t} key {key}: delete needs the base row"));
                };
                if *want != table.rows[at] {
                    return Err(format!("table {t} key {key}: delete row differs from the base"));
                }
                checked.deletes.insert((t, at));
            }
            Op::Add => {
                let Some(row) = &patch.row else {
                    return Err(format!("table {t} key {key}: add needs row"));
                };
                if row.len() != layout.words() {
                    return Err(format!(
                        "table {t} key {key}: add row has {} words, the table's rows have {}",
                        row.len(),
                        layout.words()
                    ));
                }
                match layout.kind {
                    Kind::Fixed | Kind::Position => {
                        return Err(format!("table {t} takes replaces only"))
                    }
                    Kind::Indexed => {
                        let Some(&at) = patch.key.get("row") else {
                            return Err(format!("table {t}: add key needs row"));
                        };
                        if patch.key.len() != 1 {
                            return Err(format!("table {t}: add key is only row"));
                        }
                        if at as usize != table.rows.len() {
                            return Err(format!(
                                "table {t} key {key}: rows are appended at row = {}",
                                table.rows.len()
                            ));
                        }
                        insert_keyed(&mut checked, t, (at, 0), row, &key)?;
                    }
                    Kind::Unique | Kind::Pair | Kind::Group => {
                        for (name, value) in &patch.key {
                            let word = word_index(name)
                                .map_err(|error| format!("table {t} add key: {error}"))?;
                            if row.get(word) != Some(value) {
                                return Err(format!("table {t} key {key}: row w{word} is not the key"));
                            }
                        }
                        let needed: &[&str] = if layout.kind == Kind::Unique { &["w0"] } else { &["w0", "w1"] };
                        if needed.iter().any(|name| !patch.key.contains_key(*name)) {
                            return Err(format!("table {t}: add key needs {}", needed.join(" and ")));
                        }
                        if layout.kind == Kind::Group {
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
    for &(t, at) in &checked.deletes {
        if checked.words.keys().any(|&(wt, wa, _)| wt == t && wa == at) {
            return Err(format!("table {t} row {at}: replaced and deleted by this mod"));
        }
    }
    Ok(checked)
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
}

/// Checks, merges and rebuilds.
pub fn apply(linkdata: &LinkData, mods: &[RowMod]) -> RowsApplied {
    apply_mode(linkdata, mods, false)
}

/// As `apply`, but a later mod's word or delete wins.
pub fn apply_merged(linkdata: &LinkData, mods: &[RowMod]) -> RowsApplied {
    apply_mode(linkdata, mods, true)
}

fn apply_mode(linkdata: &LinkData, mods: &[RowMod], merge: bool) -> RowsApplied {
    let mut out = RowsApplied::default();
    let mut sorted: Vec<&RowMod> = mods.iter().collect();
    sorted.sort_by(|a, b| a.id.cmp(b.id));
    let mut base: BTreeMap<usize, Result<Table, String>> = BTreeMap::new();
    let mut words: BTreeMap<(usize, usize, usize), (u32, &str)> = BTreeMap::new();
    let mut deletes: BTreeMap<(usize, usize), &str> = BTreeMap::new();
    let mut keyed: BTreeMap<(usize, (u32, u32)), (Vec<u32>, &str)> = BTreeMap::new();
    let mut groups: Vec<(usize, Vec<u32>)> = Vec::new();
    let mut split_base = SplitBase {
        linkdata,
        movesets: BTreeMap::new(),
        used: None,
    };
    let mut repointed: BTreeMap<(usize, u32), &str> = BTreeMap::new();
    let mut copy_groups: BTreeMap<(usize, u32), &str> = BTreeMap::new();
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
        let checked = match check_mod(&mut base, linkdata, rows, module.needs) {
            Ok(checked) => checked,
            Err(reason) => {
                out.refused.push((module.id.to_string(), reason));
                continue;
            }
        };
        let settled = if merge {
            settle(&checked, &base, &mut words, &mut deletes, &keyed, module.id)
        } else {
            clash(&checked, &base, &words, &deletes, &keyed).map(|()| Vec::new())
        };
        match settled {
            Ok(notes) => out.notes.extend(notes),
            Err(reason) => {
                out.refused.push((module.id.to_string(), reason));
                continue;
            }
        }
        for (claim, value) in &checked.words {
            words.insert(*claim, (*value, module.id));
        }
        for row in &checked.deletes {
            deletes.insert(*row, module.id);
        }
        for (claim, row) in &checked.keyed_adds {
            keyed.insert(*claim, (row.clone(), module.id));
        }
        groups.extend(checked.group_adds.iter().cloned());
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
            out.applied.push((
                module.id.to_string(),
                checked.tables.iter().copied().collect(),
                checked.rows,
            ));
        }
    }
    let mut touched: BTreeSet<usize> = BTreeSet::new();
    touched.extend(words.keys().map(|(t, _, _)| *t));
    touched.extend(deletes.keys().map(|(t, _)| *t));
    touched.extend(keyed.keys().map(|(t, _)| *t));
    touched.extend(groups.iter().map(|(t, _)| *t));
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
        for (_, row) in groups.iter().filter(|(gt, _)| *gt == t) {
            let at = match rows.iter().rposition(|existing| existing[0] == row[0]) {
                Some(last) => last + 1,
                None => rows
                    .iter()
                    .position(|existing| existing[0] > row[0])
                    .unwrap_or(rows.len()),
            };
            rows.insert(at, row.clone());
        }
        for (&(_, sort), (row, _)) in keyed.range((t, (0, 0))..(t + 1, (0, 0))) {
            let at = if table.layout.kind == Kind::Indexed {
                rows.len()
            } else if let Some(last) = (table.layout.kind == Kind::Pair)
                .then(|| rows.iter().rposition(|existing| existing[0] == row[0]))
                .flatten()
            {
                last + 1
            } else {
                rows.iter()
                    .position(|existing| table.sort_key(existing) > sort)
                    .unwrap_or(rows.len())
            };
            rows.insert(at, row.clone());
        }
        table.rows = rows;
        out.entries.insert(t, table.to_bytes(t));
    }
    out
}

fn describe_row(base: &BTreeMap<usize, Result<Table, String>>, t: usize, at: usize) -> String {
    match base.get(&t) {
        Some(Ok(table)) => match table.layout.kind {
            Kind::Indexed => format!("row=0x{at:x}"),
            Kind::Position => format!("row {at}"),
            Kind::Pair => format!("w0=0x{:x},w1=0x{:x}", table.rows[at][0], table.rows[at][1]),
            Kind::Group => format!("w0=0x{:x},w1=0x{:x},row {at}", table.rows[at][0], table.rows[at][1]),
            _ => format!("w0=0x{:x}", table.rows[at][0]),
        },
        _ => format!("row {at}"),
    }
}

fn settle<'a>(
    checked: &Checked,
    base: &BTreeMap<usize, Result<Table, String>>,
    words: &mut BTreeMap<(usize, usize, usize), (u32, &'a str)>,
    deletes: &mut BTreeMap<(usize, usize), &'a str>,
    keyed: &BTreeMap<(usize, (u32, u32)), (Vec<u32>, &'a str)>,
    id: &str,
) -> Result<Vec<String>, String> {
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
    for (&(t, at, word), &value) in &checked.words {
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
    Ok(notes)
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
    match old.layout.kind {
        Kind::Fixed | Kind::Indexed | Kind::Position => {
            let fixed = matches!(old.layout.kind, Kind::Fixed | Kind::Position);
            if new.rows.len() < old.rows.len() || (fixed && new.rows.len() != old.rows.len()) {
                return Err(format!("table {table}: rows were removed or added; it takes replaces only"));
            }
            for (at, before) in old.rows.iter().enumerate() {
                let key = if old.layout.kind == Kind::Fixed { format!("w0 = 0x{at:x}") } else { format!("row = 0x{at:x}") };
                replace(key, before, &new.rows[at], false);
            }
            if new.rows.len() > old.rows.len() + 1 {
                return Err(format!("table {table}: more than one appended row"));
            }
            for (at, row) in new.rows.iter().enumerate().skip(old.rows.len()) {
                add(format!("row = 0x{at:x}"), row);
            }
        }
        Kind::Unique | Kind::Pair => {
            let key_of = |row: &[u32]| old.sort_key(row);
            let show = |row: &[u32]| match old.layout.kind {
                Kind::Pair => format!("w0 = 0x{:x}, w1 = 0x{:x}", row[0], row[1]),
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
        Kind::Group => {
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
            .or_insert_with(|| split_base.linkdata.entry(t).and_then(|bytes| Table::parse(t, &bytes)))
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
