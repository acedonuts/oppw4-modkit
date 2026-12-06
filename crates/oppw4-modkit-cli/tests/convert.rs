//! `convert`: a full-entry mod becomes an edits-only mod whose `edits.toml`, applied to vanilla,
//! gives the original entries byte for byte; changes the ops cannot write are refused.

use std::{env, fs, path::PathBuf};

use oppw4_modkit::{
    build::{build, BuildConfig, Layout},
    container::LinkData,
    lua::to_hex,
    moveset::{set_word, Moveset, RECORD_SIZES},
    recipe::Recipe,
};
use oppw4_modkit_cli::convert::{convert, payload_from_lua, FullMod};

fn put(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn groups() -> Vec<u8> {
    let rows: [[u32; 4]; 3] = [[500, 1, 0, 0], [713, 0x45, 0, 0], [800, 2, 0, 0]];
    let mut bytes = Vec::new();
    for value in [rows.len() as u32, 7, 8, 9] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for row in rows {
        for value in row {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

fn effect_remap(rows: &[[u32; 12]]) -> Vec<u8> {
    let mut bytes = Vec::new();
    for value in [rows.len() as u32, 0, 0, 0] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for row in rows {
        for value in row {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

/// Every keyed section holds records 0x10, 0x20 + `extra_key` and 0x30.
fn moveset(extra_key: u32) -> Vec<u8> {
    let mut sections = Vec::new();
    for (index, size) in RECORD_SIZES.iter().enumerate() {
        let mut section = Vec::new();
        let records: Vec<u32> = if *size == 0 {
            vec![]
        } else {
            vec![0x10, 0x20 + extra_key, 0x30]
        };
        for value in [records.len() as u32, 0, 0, 0] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        for key in records {
            let mut record = vec![0u8; *size];
            let key_at = if index == 4 { 4 } else { 0 };
            record[key_at..key_at + 4].copy_from_slice(&key.to_le_bytes());
            section.extend_from_slice(&record);
        }
        sections.push(section);
    }
    Moveset { sections }.to_binary()
}

fn archive() -> LinkData {
    let mut payloads = vec![Vec::new(); 70];
    payloads[39] = effect_remap(&[[1; 12], [2; 12]]);
    payloads[67] = groups();
    payloads[68] = moveset(0);
    payloads[69] = moveset(1);
    let mut bytes = vec![0u8; (0x10 + payloads.len() * 0x10).next_multiple_of(0x100)];
    put(&mut bytes, 0, oppw4_modkit::container::LINKDATA_MAGIC);
    put(&mut bytes, 4, payloads.len() as u32);
    for (index, payload) in payloads.iter().enumerate() {
        let offset = bytes.len();
        put(&mut bytes, 0x10 + index * 0x10, (offset / 0x100) as u32);
        put(&mut bytes, 0x10 + index * 0x10 + 8, payload.len() as u32);
        bytes.extend_from_slice(payload);
        bytes.resize(bytes.len().next_multiple_of(0x100), 0);
    }
    LinkData::from_bytes(bytes).unwrap()
}

fn full_mod(moveset: Option<Vec<u8>>, tables: &[(usize, Vec<u8>)]) -> FullMod {
    FullMod {
        id: "conv".to_string(),
        name: "conv".to_string(),
        creator: "test".to_string(),
        register_on: vec!["zoro".to_string()],
        moveset: moveset.map(|bytes| (69, bytes)),
        tables: tables.iter().cloned().collect(),
        ..FullMod::default()
    }
}

/// Entry 69 with `edit` applied to section `section`'s records.
fn edited(section: usize, edit: impl FnOnce(&mut Vec<Vec<u8>>)) -> Vec<u8> {
    let mut moveset = Moveset::parse(&archive().entry(69).unwrap()).unwrap();
    let mut table = moveset.table(section).unwrap();
    edit(&mut table.records);
    moveset.set_table(section, table);
    moveset.to_binary()
}

fn record(section: usize, words: &[u32]) -> Vec<u8> {
    let mut record = vec![0u8; RECORD_SIZES[section]];
    for (at, word) in words.iter().enumerate() {
        set_word(&mut record, at, *word);
    }
    record
}

fn assert_round_trip(module: &FullMod) -> String {
    let result = convert(&archive(), module).unwrap();
    assert!(result.refusals.is_empty(), "{:?}", result.refusals);
    assert_eq!(result.mismatch, None, "{:?}", result.proof);
    let edits = result.edits.unwrap();
    Recipe::parse(&edits).unwrap();
    edits
}

#[test]
fn a_changed_record_round_trips_as_a_set() {
    let bytes = edited(2, |records| set_word(&mut records[1], 3, 0x99));
    let edits = assert_round_trip(&full_mod(Some(bytes), &[]));
    assert!(
        edits.contains("[[moveset.set]]\nsection = 2\nwhere = { w0 = 0x21 }\nset = { w3 = 0x99 }"),
        "{edits}"
    );
    assert!(edits.contains("[vanilla]\n69 = 0x"), "{edits}");
}

#[test]
fn an_added_record_round_trips_as_add_record() {
    let bytes = edited(3, |records| records.insert(2, record(3, &[0x25, 0, 0x700])));
    let edits = assert_round_trip(&full_mod(Some(bytes), &[]));
    assert!(
        edits.contains("[[moveset.add_record]]\nsection = 3\nwords = [0x25, 0x0, 0x700,"),
        "{edits}"
    );
}

#[test]
fn a_second_record_under_a_key_round_trips_as_an_append() {
    let bytes = edited(3, |records| records.insert(2, record(3, &[0x21, 1, 0x700])));
    let edits = assert_round_trip(&full_mod(Some(bytes), &[]));
    assert!(edits.contains("append = true"), "{edits}");
}

fn groups_with_row_at(at: usize) -> Vec<u8> {
    let mut table = groups();
    table[0..4].copy_from_slice(&4u32.to_le_bytes());
    let row: Vec<u8> = [713u32, 0x22e, 0, 0]
        .iter()
        .flat_map(|w| w.to_le_bytes())
        .collect();
    table.splice(at..at, row);
    table
}

#[test]
fn a_row_the_patcher_would_place_elsewhere_fails_the_proof() {
    let result = convert(&archive(), &full_mod(None, &[(67, groups_with_row_at(32))])).unwrap();
    assert!(result.refusals.is_empty(), "{:?}", result.refusals);
    assert_eq!(
        result.mismatch.as_deref(),
        Some("entry 67 differs at offset 0x24 (apply gives 80 bytes, the mod 80)")
    );
}

#[test]
fn a_shared_table_change_round_trips_as_rows_next_to_the_moveset() {
    let table = groups_with_row_at(48);
    let bytes = edited(2, |records| set_word(&mut records[0], 2, 7));
    let edits = assert_round_trip(&full_mod(Some(bytes), &[(67, table)]));
    assert!(
        edits.contains("[[row]]\ntable = 67\nop = \"add\""),
        "{edits}"
    );
    assert!(edits.contains("[moveset]"), "{edits}");
}

#[test]
fn a_deleted_record_is_refused() {
    let bytes = edited(2, |records| {
        records.remove(1);
    });
    let result = convert(&archive(), &full_mod(Some(bytes), &[])).unwrap();
    assert!(result.edits.is_none());
    let text = result
        .refusals
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("entry 69 section 2 record 1: deleted; convert emits no delete"),
        "{text}"
    );
}

#[test]
fn a_record_taking_its_changed_neighbours_words_round_trips() {
    let bytes = edited(2, |records| {
        records[0] = records[1].clone();
        set_word(&mut records[1], 3, 5);
    });
    let edits = assert_round_trip(&full_mod(Some(bytes), &[]));
    let neighbour = edits.find("set = { w3 = 0x5 }").unwrap();
    let first = edits.find("set = { w0 = 0x21 }").unwrap();
    assert!(
        neighbour < first,
        "the neighbour's set must run first: {edits}"
    );
}

#[test]
fn a_swap_is_refused() {
    let bytes = edited(2, |records| records.swap(0, 1));
    let result = convert(&archive(), &full_mod(Some(bytes), &[])).unwrap();
    assert!(result.edits.is_none());
    let text = result
        .refusals
        .iter()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join("\n");
    assert!(
        text.contains("entry 69 section 2 record 0: ")
            && text.contains("part of a cycle of 2 changes"),
        "{text}"
    );
}

#[test]
fn a_section_7_add_round_trips() {
    let bytes = edited(7, |records| {
        let at = records
            .iter()
            .rposition(|existing| u32::from_le_bytes(existing[8..12].try_into().unwrap()) == 0)
            .map_or(0, |at| at + 1);
        records.insert(at, record(7, &[0x40]));
    });
    let edits = assert_round_trip(&full_mod(Some(bytes), &[]));
    assert!(edits.contains("section = 7"), "{edits}");
}

#[test]
fn a_mod_folder_is_read_as_the_patcher_reads_it() {
    let dir = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("convert-folder");
    fs::create_dir_all(&dir).unwrap();
    let bytes = edited(5, |records| set_word(&mut records[2], 4, 0x3f80_0000));
    let lua = Moveset::parse(&bytes).unwrap().to_lua(69).unwrap();
    assert_eq!(payload_from_lua(&lua).unwrap(), (bytes.clone(), Some(69)));
    fs::write(dir.join("conv.lua"), lua).unwrap();
    let mut table = groups();
    put(&mut table, 16 + 4, 0x46);
    fs::write(
        dir.join("mod.lua"),
        format!(
            "local moveset_patcher = require(\"moveset_patcher\")\n\nlocal moveset = moveset_patcher.moveset_file(\"conv.lua\")\n\ncharacter.find(\"zoro\"):replace_movesets(moveset)\nlocal groups = \"{}\"\ncharacter.find(\"zoro\"):replace_movesets(moveset_patcher.moveset({{ payload_hex = groups, target_entry = 67 }}))\n",
            to_hex(&table)
        ),
    )
    .unwrap();
    fs::write(
        dir.join("mod.toml"),
        "[mod]\nid = \"conv\"\nname = \"Conv\"\ncreator = \"test\"\n",
    )
    .unwrap();
    let module = FullMod::load(&dir, None, &[]).unwrap();
    assert_eq!(module.register_on, ["zoro"]);
    assert_eq!(module.moveset, Some((69, bytes)));
    assert_eq!(module.tables.get(&67), Some(&table));
    let edits = assert_round_trip(&module);
    assert!(edits.contains("[[moveset.set]]\nsection = 5"), "{edits}");
    assert!(edits.contains("table = 67\nop = \"delete\""), "{edits}");
}

/// Every `--single` fixture build, converted back: either refused with a reason, or proven.
#[test]
fn single_fixture_builds_convert_or_are_refused() {
    let Some(path) = env::var_os("OPPW4_LINKDATA_A") else {
        eprintln!(
            "single_fixture_builds_convert_or_are_refused: skipped, set OPPW4_LINKDATA_A to run it"
        );
        return;
    };
    let linkdata = LinkData::open(&PathBuf::from(path)).unwrap();
    let fixtures = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures");
    let out = PathBuf::from(env!("CARGO_TARGET_TMPDIR")).join("convert-single");
    let mut names: Vec<PathBuf> = fs::read_dir(&fixtures)
        .unwrap()
        .map(|item| item.unwrap().path())
        .collect();
    names.sort();
    let mut proven = 0;
    for path in names {
        let recipe = Recipe::load(&path).unwrap();
        let id = recipe.info.id.clone();
        let config = BuildConfig {
            layout: Layout::Single,
            shared_id: "unused".to_string(),
        };
        let Ok(result) = build(&linkdata, &[recipe], &config) else {
            continue;
        };
        result.write(&out).unwrap();
        let module = FullMod::load(&out.join(&id), None, &[]).unwrap();
        let converted = convert(&linkdata, &module).unwrap();
        if converted.refusals.is_empty() {
            assert_eq!(converted.mismatch, None, "{id}: {:?}", converted.proof);
            assert!(converted.edits.is_some(), "{id}");
            proven += 1;
        } else {
            eprintln!("{id}: refused: {}", converted.refusals[0]);
        }
    }
    assert!(proven > 0, "no fixture converted");
}

#[test]
fn appended_effect_remap_rows_round_trip_as_adds() {
    let mut row = [0u32; 12];
    row[0] = 0xffff_ffff;
    row[1] = 0x2908;
    row[2] = 0x845;
    let table = effect_remap(&[[1; 12], [2; 12], row, row]);
    let edits = assert_round_trip(&full_mod(None, &[(39, table)]));
    assert_eq!(edits.matches("[[row]]\ntable = 39\nop = \"add\"").count(), 2, "{edits}");
}

#[test]
fn a_changed_effect_remap_row_is_refused() {
    let table = effect_remap(&[[1; 12], [3; 12]]);
    let result = convert(&archive(), &full_mod(None, &[(39, table)])).unwrap();
    assert!(
        result.refusals.iter().any(|refusal| refusal.to_string().contains("appended rows only")),
        "{:?}",
        result.refusals
    );
}
