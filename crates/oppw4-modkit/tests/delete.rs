use std::{
    collections::{BTreeMap, HashSet},
    env,
    path::PathBuf,
};

use oppw4_modkit::{
    build::{self, entry_crc},
    container::{read_u32, LinkData},
    links::{check_moveset, condition_ids, CONDITION_ENTRY},
    moveset::{record_words, Moveset},
    recipe::Recipe,
};

const MOVESET_ENTRY: usize = 78;

fn linkdata(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

fn technique_row() -> BTreeMap<usize, Vec<u32>> {
    BTreeMap::from([(0, vec![0x2cd8]), (1, vec![0x156])])
}

fn conditions(linkdata: &LinkData) -> HashSet<u32> {
    condition_ids(&linkdata.entry(CONDITION_ENTRY).unwrap()).unwrap()
}

fn recipe(entry: usize, body: &str, linkdata: &LinkData) -> Recipe {
    let crc = entry_crc(&linkdata.entry(entry).unwrap());
    Recipe::parse(&format!(
        "[mod]\nid = \"t\"\nname = \"t\"\ncreator = \"t\"\n\n[moveset]\nentry = {entry}\nregister_on = [\"x\"]\n\n{body}\n[vanilla]\n{entry} = 0x{crc:08x}\n"
    ))
    .unwrap()
}

/// The payload with the section 0 row at `row` cut out by hand: count one lower, later offsets 16 lower.
fn cut_section0_row(payload: &[u8], row: usize) -> Vec<u8> {
    let start0 = read_u32(payload, 4).unwrap() as usize;
    let mut out = payload.to_vec();
    let at = start0 + 16 + row * 16;
    out.drain(at..at + 16);
    let count = read_u32(&out, start0).unwrap();
    out[start0..start0 + 4].copy_from_slice(&(count - 1).to_le_bytes());
    for section in 1..18 {
        let place = 4 + section * 4;
        let offset = read_u32(&out, place).unwrap();
        out[place..place + 4].copy_from_slice(&(offset - 16).to_le_bytes());
    }
    out
}

#[test]
fn delete_removes_the_row_and_nothing_else() {
    let Some(linkdata) = linkdata("delete_removes_the_row_and_nothing_else") else {
        return;
    };
    let vanilla = linkdata.entry(MOVESET_ENTRY).unwrap();
    let mut moveset = Moveset::parse(&vanilla).unwrap();
    assert_eq!(moveset.to_binary(), vanilla, "entry {MOVESET_ENTRY} does not round-trip");
    let row = moveset
        .table(0)
        .unwrap()
        .records
        .iter()
        .position(|record| record_words(record)[..2] == [0x2cd8, 0x156])
        .unwrap();
    let deleted = moveset.delete_records(0, &technique_row()).unwrap();
    assert_eq!(deleted, vec![vec![0x2cd8, 0x156, 0, 0x2cd8]]);
    let built = moveset.to_binary();
    assert_eq!(built.len(), vanilla.len() - 16);
    assert_eq!(built, cut_section0_row(&vanilla, row));
    let reparsed = Moveset::parse(&built).unwrap();
    assert!(reparsed
        .table(0)
        .unwrap()
        .records
        .iter()
        .all(|record| record_words(record)[1] != 0x156));
    let before = Moveset::parse(&vanilla).unwrap();
    for section in 1..18 {
        assert_eq!(reparsed.sections[section], before.sections[section], "section {section}");
    }
}

#[test]
fn delete_that_matches_nothing_is_refused() {
    let Some(linkdata) = linkdata("delete_that_matches_nothing_is_refused") else {
        return;
    };
    let mut moveset = Moveset::parse(&linkdata.entry(MOVESET_ENTRY).unwrap()).unwrap();
    let none = BTreeMap::from([(0, vec![0x2cd8]), (1, vec![0x157])]);
    assert!(moveset.delete_records(0, &none).unwrap_err().contains("no record matches"));
    assert!(moveset.delete_records(0, &BTreeMap::new()).is_err());
    assert!(moveset.delete_records(8, &technique_row()).is_err());
}

#[test]
fn load_time_apply_deletes_like_the_build() {
    let Some(linkdata) = linkdata("load_time_apply_deletes_like_the_build") else {
        return;
    };
    let body = "[[moveset.delete]]\nsection = 0\nwhere = { w0 = 0x2cd8, w1 = 0x156 }\n\n[[moveset.delete]]\nsection = 7\nwhere = { w0 = 0xd356 }\n";
    let recipe = recipe(MOVESET_ENTRY, body, &linkdata);
    let built = build::built_movesets(&linkdata, &recipe).unwrap();
    let applied = build::apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.entries[&MOVESET_ENTRY], built[0].1);
    let mut expected = Moveset::parse(&linkdata.entry(MOVESET_ENTRY).unwrap()).unwrap();
    expected.delete_records(0, &technique_row()).unwrap();
    expected.delete_records(7, &BTreeMap::from([(0, vec![0xd356])])).unwrap();
    assert_eq!(built[0].1, expected.to_binary());
    assert!(check_moveset(MOVESET_ENTRY, &built[0].1, &conditions(&linkdata)).unwrap().is_empty());
}

#[test]
fn load_time_apply_refuses_a_delete_that_matches_nothing() {
    let Some(linkdata) = linkdata("load_time_apply_refuses_a_delete_that_matches_nothing") else {
        return;
    };
    let body = "[[moveset.delete]]\nsection = 0\nwhere = { w0 = 0x2cd8, w1 = 0x157 }\n";
    let applied = build::apply(&linkdata, &[recipe(MOVESET_ENTRY, body, &linkdata)]);
    assert_eq!(applied.refused.len(), 1);
    assert!(!applied.entries.contains_key(&MOVESET_ENTRY));
}

#[test]
fn no_move_on_a_pressed_slot_is_a_finding() {
    let Some(linkdata) = linkdata("no_move_on_a_pressed_slot_is_a_finding") else {
        return;
    };
    let conditions = conditions(&linkdata);
    for entry in [68, 215, 219, 234, MOVESET_ENTRY] {
        let findings = check_moveset(entry, &linkdata.entry(entry).unwrap(), &conditions).unwrap();
        assert!(findings.is_empty(), "vanilla entry {entry}: {findings:?}");
    }
    let mut moveset = Moveset::parse(&linkdata.entry(MOVESET_ENTRY).unwrap()).unwrap();
    moveset
        .set_words(0, &technique_row(), &BTreeMap::from([(3, 0x5d7)]))
        .unwrap();
    let findings = check_moveset(MOVESET_ENTRY, &moveset.to_binary(), &conditions).unwrap();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].reason.contains("section 7 row targets"));

    moveset.delete_records(7, &BTreeMap::from([(0, vec![0xd356])])).unwrap();
    let findings = check_moveset(MOVESET_ENTRY, &moveset.to_binary(), &conditions).unwrap();
    assert_eq!(findings.len(), 1, "{findings:?}");
    assert!(findings[0].reason.contains("vanilla never gives"));
}
