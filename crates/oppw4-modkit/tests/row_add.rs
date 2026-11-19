//! `[[shared.row_add]]` against the real archive.

use std::{env, path::PathBuf};

use oppw4_modkit::{
    build::{apply, build, entry_crc, BuildConfig, Layout},
    container::LinkData,
    recipe::Recipe,
    tables::KeyedRows,
};

fn vanilla(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

const LAUNCH_ROW: [u32; 12] = [
    0x2af8, 2, 0x000b_0000, 0x2b74, 0xbf80_0000, 0xbf80_0000, 0xbf80_0000, 1, 0, 0xffff_ffff,
    0x2d64, 0xffff_ffff,
];

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn recipe(id: &str, entry: usize, row: &[u32]) -> Recipe {
    let list: Vec<String> = row.iter().map(|word| format!("0x{word:x}")).collect();
    Recipe::parse(&format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"test\"]\n\n[[shared.row_add]]\nentry = {entry}\nwords = [{}]\n",
        list.join(", ")
    ))
    .unwrap()
}

fn build_one(linkdata: &LinkData, recipe: &Recipe, layout: Layout) -> Result<oppw4_modkit::build::BuildResult, String> {
    build(
        linkdata,
        std::slice::from_ref(recipe),
        &BuildConfig {
            layout,
            shared_id: "unused".to_string(),
        },
    )
}

fn shipped_edits(linkdata: &LinkData, recipe: &Recipe, layout: Layout) -> Recipe {
    let built = build_one(linkdata, recipe, layout).unwrap();
    let module = built
        .mods
        .iter()
        .find(|module| module.id == recipe.info.id)
        .unwrap();
    let edits = module
        .files
        .iter()
        .find(|(name, _)| name == "edits.toml")
        .unwrap_or_else(|| panic!("{layout:?}: {} ships no edits.toml", recipe.info.id))
        .1
        .clone();
    let mut shipped = Recipe::parse(std::str::from_utf8(&edits).unwrap()).unwrap();
    for entry in shipped.entries_read() {
        let crc = entry_crc(&linkdata.entry(entry).unwrap());
        shipped.vanilla.insert(entry.to_string(), crc);
    }
    shipped
}

fn count(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

#[test]
fn entry_60_row_under_an_existing_key_lands_after_vanilla_row_991() {
    let test = "entry_60_row_under_an_existing_key_lands_after_vanilla_row_991";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let base = linkdata.entry(60).unwrap();
    let table = KeyedRows::parse(60, &base).unwrap();
    assert_eq!(table.rows.len(), 8534);
    assert_eq!(KeyedRows::key(&table.rows[991]), 0x2af8, "vanilla row 991");
    assert_eq!(KeyedRows::key(&table.rows[992]), 0x2d6e, "the row after it");
    let recipe = recipe("a", 60, &LAUNCH_ROW);

    for layout in [Layout::Rows, Layout::Patch] {
        let shipped = shipped_edits(&linkdata, &recipe, layout);
        let applied = apply(&linkdata, &[shipped]);
        assert!(applied.refused.is_empty(), "{layout:?}: {:?}", applied.refused);
        assert_eq!(
            applied.entries.keys().copied().collect::<Vec<_>>(),
            vec![60],
            "{layout:?}: only entry 60 changes"
        );
        let bytes = &applied.entries[&60];
        assert_eq!(bytes.len(), base.len() + 48, "{layout:?}: one row more");
        assert_eq!(count(bytes), 8535, "{layout:?}: header count");
        assert_eq!(bytes[4..16], base[4..16], "{layout:?}: header bytes");
        let new = KeyedRows::parse(60, bytes).unwrap();
        assert_eq!(new.rows[..=991], table.rows[..=991], "{layout:?}: rows up to 991");
        assert_eq!(new.rows[992], words(&LAUNCH_ROW), "{layout:?}: row 992 is the new row");
        assert_eq!(new.rows[993..], table.rows[992..], "{layout:?}: rows after the new one");
    }
}

#[test]
fn a_new_key_lands_in_key_order_in_the_other_tables() {
    let test = "a_new_key_lands_in_key_order_in_the_other_tables";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let sizes = [(59usize, 48usize), (61, 4), (62, 4), (63, 12), (64, 24)];
    let mut recipes = Vec::new();
    let mut bases = Vec::new();
    let mut added = Vec::new();
    for (entry, word_count) in sizes {
        let base = linkdata.entry(entry).unwrap();
        let table = KeyedRows::parse(entry, &base).unwrap();
        let key = table
            .rows
            .iter()
            .map(|row| KeyedRows::key(row))
            .max()
            .unwrap()
            + 0x100;
        let mut row = vec![0u32; word_count];
        row[0] = key;
        recipes.push(recipe(&format!("e{entry}"), entry, &row));
        bases.push((entry, base, table.rows.len()));
        added.push((entry, words(&row)));
    }
    let built = build(
        &linkdata,
        &recipes,
        &BuildConfig {
            layout: Layout::Rows,
            shared_id: "unused".to_string(),
        },
    )
    .unwrap();
    let shipped: Vec<Recipe> = built
        .mods
        .iter()
        .map(|module| {
            let edits = module
                .files
                .iter()
                .find(|(name, _)| name == "edits.toml")
                .unwrap()
                .1
                .clone();
            let mut shipped = Recipe::parse(std::str::from_utf8(&edits).unwrap()).unwrap();
            for entry in shipped.entries_read() {
                let crc = entry_crc(&linkdata.entry(entry).unwrap());
                shipped.vanilla.insert(entry.to_string(), crc);
            }
            shipped
        })
        .collect();
    let applied = apply(&linkdata, &shipped);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    for ((entry, base, rows), (_, row)) in bases.iter().zip(&added) {
        let bytes = &applied.entries[entry];
        let size = KeyedRows::parse(*entry, bytes).unwrap().row_size;
        assert_eq!(bytes.len(), base.len() + size, "entry {entry}: one row more");
        assert_eq!(count(bytes), *rows as u32 + 1, "entry {entry}: header count");
        let table = KeyedRows::parse(*entry, bytes).unwrap();
        assert_eq!(&table.rows[..*rows], &KeyedRows::parse(*entry, base).unwrap().rows[..], "entry {entry}: vanilla rows");
        assert_eq!(table.rows[*rows], *row, "entry {entry}: the new row is last");
    }
}

#[test]
fn a_duplicate_word_0_word_1_pair_is_refused() {
    let test = "a_duplicate_word_0_word_1_pair_is_refused";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let mut row = LAUNCH_ROW;
    row[1] = 0;
    let error = build_one(&linkdata, &recipe("a", 60, &row), Layout::Rows).unwrap_err();
    assert!(
        error.contains("entry 60 already has a row for 0x2af8 with index 0"),
        "{error}"
    );
}

#[test]
fn a_wrong_length_word_list_is_refused() {
    let test = "a_wrong_length_word_list_is_refused";
    let Some(_) = vanilla(test) else {
        return;
    };
    let short = &LAUNCH_ROW[..11];
    let error = Recipe::parse(&format!(
        "[mod]\nid = \"a\"\nname = \"a\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"test\"]\n\n[[shared.row_add]]\nentry = 60\nwords = [{}]\n",
        short
            .iter()
            .map(|word| format!("0x{word:x}"))
            .collect::<Vec<_>>()
            .join(", ")
    ))
    .unwrap_err();
    assert!(
        error.contains("shared.row_add entry 60 needs 12 words (its rows are 48 bytes), got 11"),
        "{error}"
    );
}

#[test]
fn an_entry_59_row_under_an_existing_key_is_refused() {
    let test = "an_entry_59_row_under_an_existing_key_is_refused";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let attacks = KeyedRows::parse(59, &linkdata.entry(59).unwrap()).unwrap();
    let key = KeyedRows::key(&attacks.rows[0]);
    let mut row = vec![0u32; 48];
    row[0] = key;
    let error = build_one(&linkdata, &recipe("a", 59, &row), Layout::Rows).unwrap_err();
    assert!(error.contains(&format!("entry 59 already has a row for 0x{key:x}")), "{error}");
}
