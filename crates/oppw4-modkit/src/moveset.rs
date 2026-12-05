use std::collections::BTreeMap;

use crate::container::read_u32;

pub const SECTION_COUNT: usize = 18;
pub const RECORD_SIZES: [usize; SECTION_COUNT] = [
    16, 96, 32, 32, 16, 64, 32, 64, 0, 64, 48, 0, 48, 32, 32, 16, 16, 16,
];
const FOUR_WIDE: [usize; 5] = [0, 4, 15, 16, 17];
const UNKEYED: [usize; 2] = [7, 10];
const TABLE_HEAD: usize = 16;

pub fn key_word(section: usize) -> usize {
    if section == 4 {
        1
    } else {
        0
    }
}

pub fn copies_records(section: usize) -> bool {
    section != 0 && RECORD_SIZES[section] != 0 && !UNKEYED.contains(&section)
}

/// A record's words before and after an edit.
pub type Change = (Vec<u32>, Vec<u32>);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Moveset {
    pub sections: Vec<Vec<u8>>,
}

#[derive(Clone, Debug)]
pub struct Table {
    pub head: Vec<u8>,
    pub records: Vec<Vec<u8>>,
    pub tail: Vec<u8>,
}

impl Table {
    pub fn into_bytes(self) -> Vec<u8> {
        let mut head = self.head;
        head[..4].copy_from_slice(&(self.records.len() as u32).to_le_bytes());
        let mut out = head;
        for record in self.records {
            out.extend_from_slice(&record);
        }
        out.extend_from_slice(&self.tail);
        out
    }
}

pub fn word(record: &[u8], index: usize) -> u32 {
    u32::from_le_bytes(record[index * 4..index * 4 + 4].try_into().unwrap())
}

pub fn set_word(record: &mut [u8], index: usize, value: u32) {
    record[index * 4..index * 4 + 4].copy_from_slice(&value.to_le_bytes());
}

impl Moveset {
    pub fn parse(payload: &[u8]) -> Result<Self, String> {
        let count = read_u32(payload, 0)? as usize;
        if count != SECTION_COUNT {
            return Err(format!("not an 18-section moveset: section count {count}"));
        }
        let mut offsets = Vec::with_capacity(count);
        for index in 0..count {
            let offset = read_u32(payload, 4 + index * 4)? as usize;
            if offset > payload.len() {
                return Err(format!(
                    "section {index} offset out of bounds: 0x{offset:x}"
                ));
            }
            offsets.push(offset);
        }
        let sections = offsets
            .iter()
            .map(|&start| {
                let end = offsets
                    .iter()
                    .copied()
                    .filter(|offset| *offset > start)
                    .min()
                    .unwrap_or(payload.len());
                payload[start..end].to_vec()
            })
            .collect();
        Ok(Self { sections })
    }

    pub fn table(&self, section: usize) -> Result<Table, String> {
        let size = RECORD_SIZES[section];
        if size == 0 {
            return Err(format!("section {section} has no fixed record size"));
        }
        let raw = &self.sections[section];
        let count = read_u32(raw, 0)? as usize;
        let body_end = TABLE_HEAD + count * size;
        if raw.len() < body_end {
            return Err(format!(
                "section {section}: {count} records of {size} bytes do not fit in {} bytes",
                raw.len()
            ));
        }
        Ok(Table {
            head: raw[..TABLE_HEAD].to_vec(),
            records: raw[TABLE_HEAD..body_end]
                .chunks(size)
                .map(<[u8]>::to_vec)
                .collect(),
            tail: raw[body_end..].to_vec(),
        })
    }

    pub fn set_table(&mut self, section: usize, table: Table) {
        self.sections[section] = table.into_bytes();
    }

    pub fn to_lua(&self, entry: usize) -> Result<String, String> {
        let last = self.sections.len() - 1;
        let mut out = String::new();
        out.push_str("return {\n");
        out.push_str(&format!("  entry = {entry},\n"));
        out.push_str(&format!("  section_count = {},\n", self.sections.len()));
        out.push_str("  sections = {\n");
        for (index, raw) in self.sections.iter().enumerate() {
            if raw.len() % 4 != 0 {
                return Err(format!("section {index} is not a whole number of words"));
            }
            let words: Vec<u32> = raw
                .chunks(4)
                .map(|chunk| u32::from_le_bytes(chunk.try_into().unwrap()))
                .collect();
            out.push_str(&format!(
                "    {{ index = {index}, record_size = {}, records = {{\n",
                RECORD_SIZES[index]
            ));
            let width = if FOUR_WIDE.contains(&index) || RECORD_SIZES[index] == 0 {
                4
            } else {
                words.len().max(1)
            };
            let rows: Vec<&[u32]> = words.chunks(width).collect();
            for (row_index, row) in rows.iter().enumerate() {
                let body = row
                    .iter()
                    .map(|word| format!("0x{word:08x}"))
                    .collect::<Vec<_>>()
                    .join(", ");
                let sep = if row_index + 1 < rows.len() { "," } else { "" };
                out.push_str(&format!("      {{ {body} }}{sep}\n"));
            }
            out.push_str(if index < last {
                "    } },\n"
            } else {
                "    } }\n"
            });
        }
        out.push_str("  },\n}\n");
        Ok(out)
    }

    pub fn to_binary(&self) -> Vec<u8> {
        let count = self.sections.len();
        let mut position = 4 + 4 * count + 4;
        let mut out = Vec::new();
        out.extend_from_slice(&(count as u32).to_le_bytes());
        for section in &self.sections {
            out.extend_from_slice(&(position as u32).to_le_bytes());
            position += section.len();
        }
        out.extend_from_slice(&0u32.to_le_bytes());
        for section in &self.sections {
            out.extend_from_slice(section);
        }
        out
    }

    /// Copies every record keyed by one of `keys` from `source` into the action-keyed sections.
    pub fn copy_records(&mut self, source: &Moveset, keys: &[u32]) -> Result<Vec<String>, String> {
        let mut report = Vec::new();
        for section in 0..SECTION_COUNT {
            if !copies_records(section) {
                continue;
            }
            let key = key_word(section);
            let mut table = self.table(section)?;
            let present: Vec<u32> = table
                .records
                .iter()
                .map(|record| word(record, key))
                .filter(|value| keys.contains(value))
                .collect();
            if !present.is_empty() {
                return Err(format!(
                    "section {section} already has records for {}",
                    hex_list(&present)
                ));
            }
            let added: Vec<Vec<u8>> = source
                .table(section)?
                .records
                .into_iter()
                .filter(|record| keys.contains(&word(record, key)))
                .collect();
            if added.is_empty() {
                continue;
            }
            for record in &added {
                let value = word(record, key);
                let last_same = table
                    .records
                    .iter()
                    .rposition(|existing| word(existing, key) == value);
                let position = match last_same {
                    Some(position) => position + 1,
                    None => table
                        .records
                        .iter()
                        .position(|existing| word(existing, key) > value)
                        .unwrap_or(table.records.len()),
                };
                table.records.insert(position, record.clone());
            }
            if !table
                .records
                .windows(2)
                .all(|pair| word(&pair[0], key) <= word(&pair[1], key))
            {
                return Err(format!("section {section} is not sorted after the copy"));
            }
            report.push(format!("s{section} +{} records", added.len()));
            self.set_table(section, table);
        }
        Ok(report)
    }

    /// Inserts one new record into a keyed section, before the first record with a larger key.
    pub fn add_record(&mut self, section: usize, words: &[u32], append: bool) -> Result<(), String> {
        if section == 7 {
            return self.add_link_record(words, append);
        }
        let slot_table = section == 0;
        if section >= SECTION_COUNT || !(copies_records(section) || slot_table) {
            return Err(format!("section {section} does not take added records"));
        }
        if slot_table && append {
            return Err("section 0 does not take appended records".to_string());
        }
        let words_per_record = RECORD_SIZES[section] / 4;
        if words.len() != words_per_record {
            return Err(format!(
                "section {section} records have {words_per_record} words, got {}",
                words.len()
            ));
        }
        let key = if slot_table { 1 } else { key_word(section) };
        let value = words[key];
        let mut table = self.table(section)?;
        let has_key = table.records.iter().any(|record| word(record, key) == value);
        if has_key && !append {
            return Err(format!(
                "section {section} already has records for 0x{value:x}"
            ));
        }
        if append {
            if key != 0 {
                return Err(format!("section {section} does not take appended records"));
            }
            if table
                .records
                .iter()
                .any(|record| word(record, 0) == value && word(record, 1) == words[1])
            {
                return Err(format!(
                    "section {section} already has a record for 0x{value:x} with word 1 = 0x{:x}",
                    words[1]
                ));
            }
        }
        let record: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        let position = table
            .records
            .iter()
            .position(|existing| word(existing, key) > value)
            .unwrap_or(table.records.len());
        table.records.insert(position, record);
        self.set_table(section, table);
        Ok(())
    }

    /// Inserts one section 7 row after the last row whose word 2 (target slot) is not larger; word 0 must be unused.
    fn add_link_record(&mut self, words: &[u32], append: bool) -> Result<(), String> {
        if append {
            return Err("section 7 does not take appended records".to_string());
        }
        let words_per_record = RECORD_SIZES[7] / 4;
        if words.len() != words_per_record {
            return Err(format!(
                "section 7 records have {words_per_record} words, got {}",
                words.len()
            ));
        }
        let mut table = self.table(7)?;
        if table.records.iter().any(|record| word(record, 0) == words[0]) {
            return Err(format!("section 7 already has a row 0x{:x}", words[0]));
        }
        let record: Vec<u8> = words.iter().flat_map(|word| word.to_le_bytes()).collect();
        let position = table
            .records
            .iter()
            .rposition(|existing| word(existing, 2) <= words[2])
            .map_or(0, |position| position + 1);
        table.records.insert(position, record);
        self.set_table(7, table);
        Ok(())
    }

    /// Sets words on every record of `section` whose words match all of `matches`.
    pub fn set_words(
        &mut self,
        section: usize,
        matches: &BTreeMap<usize, Vec<u32>>,
        values: &BTreeMap<usize, u32>,
    ) -> Result<Vec<Change>, String> {
        let words_per_record = RECORD_SIZES[section] / 4;
        for &index in matches.keys().chain(values.keys()) {
            if index >= words_per_record {
                return Err(format!(
                    "section {section} has {words_per_record} words per record, w{index} is out of range"
                ));
            }
        }
        let mut table = self.table(section)?;
        let mut changed = Vec::new();
        let mut matched = 0;
        for record in &mut table.records {
            if !matches
                .iter()
                .all(|(&index, allowed)| allowed.contains(&word(record, index)))
            {
                continue;
            }
            matched += 1;
            let old = record_words(record);
            for (&index, &value) in values {
                set_word(record, index, value);
            }
            let new = record_words(record);
            if new != old {
                changed.push((old, new));
            }
        }
        if matched == 0 {
            return Err(format!(
                "section {section}: no record matches {}",
                describe_matches(matches)
            ));
        }
        self.set_table(section, table);
        Ok(changed)
    }

    /// Removes every record of `section` whose words match all of `matches`; returns their words.
    pub fn delete_records(&mut self, section: usize, matches: &Matches) -> Result<Vec<Vec<u32>>, String> {
        if section >= SECTION_COUNT {
            return Err(format!("section {section} does not exist"));
        }
        if matches.is_empty() {
            return Err(format!("section {section}: delete needs a where"));
        }
        let words_per_record = RECORD_SIZES[section] / 4;
        if let Some(index) = matches.keys().find(|&&index| index >= words_per_record) {
            return Err(format!(
                "section {section} has {words_per_record} words per record, w{index} is out of range"
            ));
        }
        let mut table = self.table(section)?;
        let mut deleted = Vec::new();
        table.records.retain(|record| {
            let hit = matches_all(record, matches);
            if hit {
                deleted.push(record_words(record));
            }
            !hit
        });
        if deleted.is_empty() {
            return Err(format!(
                "section {section}: no record matches {}",
                describe_matches(matches)
            ));
        }
        self.set_table(section, table);
        Ok(deleted)
    }

    pub fn has_key(&self, key_value: u32) -> Result<Vec<usize>, String> {
        let mut sections = Vec::new();
        for section in (0..SECTION_COUNT).filter(|&section| copies_records(section)) {
            let key = key_word(section);
            if self
                .table(section)?
                .records
                .iter()
                .any(|record| word(record, key) == key_value)
            {
                sections.push(section);
            }
        }
        Ok(sections)
    }

    /// Copies every record keyed `from` in `source` under the key `to`.
    pub fn copy_move(
        &mut self,
        source: &Moveset,
        from: u32,
        to: u32,
        head: bool,
        skip: &[(usize, Matches)],
        set: &[(usize, Matches, BTreeMap<usize, u32>)],
    ) -> Result<Vec<String>, String> {
        let taken = self.has_key(to)?;
        if !taken.is_empty() {
            return Err(format!(
                "move 0x{to:x} already has records in sections {taken:?}"
            ));
        }
        for (section, matches) in skip {
            check_words(*section, matches.keys())?;
        }
        for (section, matches, values) in set {
            check_words(*section, matches.keys().chain(values.keys()))?;
            if values.contains_key(&key_word(*section)) {
                return Err(format!(
                    "section {section}: w{} is the key; it is already 0x{to:x}",
                    key_word(*section)
                ));
            }
        }
        let mut skip_hits = vec![0usize; skip.len()];
        let mut set_hits = vec![0usize; set.len()];
        let mut report = Vec::new();
        let mut copied_any = false;
        for section in 0..SECTION_COUNT {
            if !copies_records(section) {
                continue;
            }
            let key = key_word(section);
            let mut added = Vec::new();
            for mut record in source.table(section)?.records {
                if word(&record, key) != from {
                    continue;
                }
                copied_any = true;
                set_word(&mut record, key, to);
                if head && section == 1 && word(&record, 13) == from {
                    set_word(&mut record, 13, to);
                }
                let mut skipped = false;
                for (index, (filter_section, matches)) in skip.iter().enumerate() {
                    if *filter_section == section && matches_all(&record, matches) {
                        skip_hits[index] += 1;
                        skipped = true;
                    }
                }
                if skipped {
                    continue;
                }
                for (index, (set_section, matches, values)) in set.iter().enumerate() {
                    if *set_section == section && matches_all(&record, matches) {
                        set_hits[index] += 1;
                        for (&at, &value) in values {
                            set_word(&mut record, at, value);
                        }
                    }
                }
                added.push(record);
            }
            if added.is_empty() {
                continue;
            }
            let mut table = self.table(section)?;
            let at = table
                .records
                .iter()
                .position(|existing| word(existing, key) > to)
                .unwrap_or(table.records.len());
            let count = added.len();
            table.records.splice(at..at, added);
            if !table
                .records
                .windows(2)
                .all(|pair| word(&pair[0], key) <= word(&pair[1], key))
            {
                return Err(format!("section {section} is not sorted after the copy"));
            }
            report.push(format!("s{section} +{count} records"));
            self.set_table(section, table);
        }
        if !copied_any {
            return Err(format!("move 0x{from:x} has no records to copy"));
        }
        for (index, (section, matches)) in skip.iter().enumerate() {
            if skip_hits[index] == 0 {
                return Err(format!(
                    "skip: section {section}: no copied record matches {}",
                    describe_matches(matches)
                ));
            }
        }
        for (index, (section, matches, _)) in set.iter().enumerate() {
            if set_hits[index] == 0 {
                return Err(format!(
                    "set: section {section}: no copied record matches {}",
                    describe_matches(matches)
                ));
            }
        }
        Ok(report)
    }
}

/// Word index -> allowed values.
pub type Matches = BTreeMap<usize, Vec<u32>>;

fn matches_all(record: &[u8], matches: &Matches) -> bool {
    matches
        .iter()
        .all(|(&index, allowed)| allowed.contains(&word(record, index)))
}

fn check_words<'a>(section: usize, indices: impl Iterator<Item = &'a usize>) -> Result<(), String> {
    if section >= SECTION_COUNT || !copies_records(section) {
        return Err(format!("section {section} is not copied with a move"));
    }
    let words_per_record = RECORD_SIZES[section] / 4;
    for &index in indices {
        if index >= words_per_record {
            return Err(format!(
                "section {section} has {words_per_record} words per record, w{index} is out of range"
            ));
        }
    }
    Ok(())
}

pub fn record_words(record: &[u8]) -> Vec<u32> {
    (0..record.len() / 4)
        .map(|index| word(record, index))
        .collect()
}

fn hex_list(values: &[u32]) -> String {
    values
        .iter()
        .map(|value| format!("0x{value:x}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn describe_matches(matches: &BTreeMap<usize, Vec<u32>>) -> String {
    matches
        .iter()
        .map(|(index, allowed)| format!("w{index} in [{}]", hex_list(allowed)))
        .collect::<Vec<_>>()
        .join(", ")
}
