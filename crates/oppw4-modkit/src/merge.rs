//! Load-time replay of several recipes' moveset edits onto one copy of an entry, in mod id order.

use std::collections::BTreeMap;

use crate::moveset::{key_word, record_words, set_word, word, Matches, Moveset, RECORD_SIZES, SECTION_COUNT};

#[derive(Clone, Debug)]
struct Origin {
    words: Vec<u32>,
    added_by: Vec<String>,
    owners: BTreeMap<usize, String>,
}

impl Origin {
    fn sees(&self, id: &str) -> bool {
        self.added_by.is_empty() || self.added_by.iter().any(|owner| owner == id)
    }

    fn other_owner(&self, id: &str) -> Option<&String> {
        self.added_by.iter().find(|owner| *owner != id)
    }
}

/// An edit that cannot go on top of the earlier recipes' result.
pub(crate) struct Clash {
    pub earlier: Option<String>,
    pub message: String,
}

pub(crate) struct MergedEntry {
    pub entry: usize,
    pub moveset: Moveset,
    vanilla: Moveset,
    origins: Vec<Vec<Origin>>,
    editors: Vec<String>,
}

fn records(moveset: &Moveset, section: usize) -> Vec<Vec<u8>> {
    if RECORD_SIZES[section] == 0 {
        return Vec::new();
    }
    moveset.table(section).map(|table| table.records).unwrap_or_default()
}

fn section_key(section: usize) -> usize {
    if section == 0 {
        1
    } else {
        key_word(section)
    }
}

impl MergedEntry {
    pub fn new(entry: usize, vanilla: Moveset) -> Self {
        let origins = (0..SECTION_COUNT)
            .map(|section| {
                records(&vanilla, section)
                    .iter()
                    .map(|record| Origin {
                        words: record_words(record),
                        added_by: Vec::new(),
                        owners: BTreeMap::new(),
                    })
                    .collect()
            })
            .collect();
        Self {
            entry,
            moveset: vanilla.clone(),
            vanilla,
            origins,
            editors: Vec::new(),
        }
    }

    fn last_editor(&self, id: &str) -> Option<String> {
        self.editors.iter().rev().find(|editor| *editor != id).cloned()
    }

    fn note_editor(&mut self, id: &str) {
        if self.editors.last().map(String::as_str) != Some(id) {
            self.editors.push(id.to_string());
        }
    }

    /// Runs an op that only inserts records (`copy_records`, `copy_move`, `add_record`).
    pub fn insert(
        &mut self,
        id: &str,
        what: &str,
        op: impl Fn(&mut Moveset) -> Result<(), String>,
        report: &mut Vec<String>,
    ) -> Result<(), Clash> {
        let before = self.moveset.clone();
        match op(&mut self.moveset) {
            Ok(()) => {
                self.align(&before, id);
                self.note_editor(id);
                Ok(())
            }
            Err(error) => {
                self.moveset = before;
                let mut fresh = self.vanilla.clone();
                if let Err(alone) = op(&mut fresh) {
                    return Err(Clash { earlier: self.last_editor(id), message: alone });
                }
                let mut earlier: Vec<String> = Vec::new();
                let mut covered = true;
                let mut shared: Vec<(usize, usize)> = Vec::new();
                for section in 0..SECTION_COUNT {
                    let mut base = records(&self.vanilla, section);
                    let mut added = Vec::new();
                    for record in records(&fresh, section) {
                        match base.iter().position(|old| *old == record) {
                            Some(at) => {
                                base.remove(at);
                            }
                            None => added.push(record),
                        }
                    }
                    let key = section_key(section);
                    for record in &added {
                        let words = record_words(record);
                        let mut found = false;
                        for (at, origin) in self.origins[section].iter().enumerate() {
                            let Some(owner) = origin.other_owner(id) else {
                                continue;
                            };
                            if origin.words[key] == words[key] && !earlier.contains(owner) {
                                earlier.push(owner.clone());
                            }
                            if !found && origin.words == words && !shared.contains(&(section, at)) {
                                found = true;
                                shared.push((section, at));
                            }
                        }
                        covered &= found;
                    }
                }
                if covered {
                    for (section, at) in shared {
                        self.origins[section][at].added_by.push(id.to_string());
                    }
                    self.note_editor(id);
                    report.push(format!(
                        "{id}: entry {} {what}: same records as {}, merged",
                        self.entry,
                        if earlier.is_empty() { "an earlier mod".to_string() } else { earlier.join(", ") }
                    ));
                    Ok(())
                } else {
                    Err(Clash {
                        earlier: earlier.into_iter().next().or_else(|| self.last_editor(id)),
                        message: error,
                    })
                }
            }
        }
    }

    fn align(&mut self, before: &Moveset, id: &str) {
        for section in 0..SECTION_COUNT {
            let old = records(before, section);
            let new = records(&self.moveset, section);
            if old.len() == new.len() {
                continue;
            }
            let mut origins = Vec::with_capacity(new.len());
            let mut at = 0;
            for record in &new {
                if at < old.len() && *record == old[at] {
                    origins.push(self.origins[section][at].clone());
                    at += 1;
                } else {
                    origins.push(Origin {
                        words: record_words(record),
                        added_by: vec![id.to_string()],
                        owners: BTreeMap::new(),
                    });
                }
            }
            self.origins[section] = origins;
        }
    }

    /// `[[moveset.set]]` on the merged copy.
    pub fn set(
        &mut self,
        id: &str,
        section: usize,
        matches: &Matches,
        values: &BTreeMap<usize, u32>,
        notes: &mut Vec<String>,
    ) -> Result<(), Clash> {
        let mut table = self
            .moveset
            .table(section)
            .map_err(|message| Clash { earlier: self.last_editor(id), message })?;
        let mut matched = 0;
        for (at, record) in table.records.iter_mut().enumerate() {
            let origin = &mut self.origins[section][at];
            if !origin.sees(id) {
                continue;
            }
            let mut view = origin.words.clone();
            for (&index, owner) in &origin.owners {
                if owner == id {
                    view[index] = word(record, index);
                }
            }
            if !matches.iter().all(|(&index, allowed)| allowed.contains(&view[index])) {
                continue;
            }
            matched += 1;
            for (&index, &value) in values {
                let current = word(record, index);
                if current != value {
                    if let Some(owner) = origin.owners.get(&index).filter(|owner| *owner != id) {
                        notes.push(format!(
                            "later wins: {id} overrides {owner} in entry {} s{section} record {at} (key 0x{:x}) w{index}: 0x{current:x} -> 0x{value:x}",
                            self.entry,
                            word(record, section_key(section))
                        ));
                    }
                    set_word(record, index, value);
                }
                origin.owners.insert(index, id.to_string());
            }
        }
        if matched == 0 {
            return Err(Clash {
                earlier: self.last_editor(id),
                message: format!("section {section}: no record matches on top of the earlier mods"),
            });
        }
        self.moveset.set_table(section, table);
        self.note_editor(id);
        Ok(())
    }

    /// `[[moveset.delete]]` on the merged copy: removes the matching records this mod can see.
    pub fn delete(&mut self, id: &str, section: usize, matches: &Matches, notes: &mut Vec<String>) -> Result<(), Clash> {
        let earlier = self.last_editor(id);
        if matches.is_empty() {
            return Err(Clash { earlier: None, message: format!("section {section}: delete needs a where") });
        }
        let mut table = self
            .moveset
            .table(section)
            .map_err(|message| Clash { earlier: earlier.clone(), message })?;
        let words_per_record = RECORD_SIZES[section] / 4;
        if let Some(index) = matches.keys().find(|&&index| index >= words_per_record) {
            return Err(Clash {
                earlier: None,
                message: format!("section {section} has {words_per_record} words per record, w{index} is out of range"),
            });
        }
        let mut records = Vec::new();
        let mut origins = Vec::new();
        let mut deleted = 0;
        for (record, origin) in table.records.drain(..).zip(self.origins[section].drain(..)) {
            let mut view = origin.words.clone();
            for (&index, owner) in &origin.owners {
                if owner == id {
                    view[index] = word(&record, index);
                }
            }
            if origin.sees(id) && matches.iter().all(|(&index, allowed)| allowed.contains(&view[index])) {
                deleted += 1;
                for (&index, owner) in origin.owners.iter().filter(|(_, owner)| *owner != id) {
                    notes.push(format!(
                        "later wins: {id} deletes entry {} s{section} record (key 0x{:x}) whose w{index} {owner} set",
                        self.entry,
                        word(&record, section_key(section))
                    ));
                }
                continue;
            }
            records.push(record);
            origins.push(origin);
        }
        table.records = records;
        self.origins[section] = origins;
        if deleted == 0 {
            return Err(Clash {
                earlier,
                message: format!("section {section}: no record matches on top of the earlier mods"),
            });
        }
        self.moveset.set_table(section, table);
        self.note_editor(id);
        Ok(())
    }
}
