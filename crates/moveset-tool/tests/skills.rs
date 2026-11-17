//! Single-cell skill edits against the real archive.

use std::{collections::BTreeMap, env, path::PathBuf};

use moveset_tool::{
    build::{apply, build, entry_crc, BuildConfig, Layout},
    container::LinkData,
    recipe::Recipe,
    tables::{EFFECT_ENTRY, EFFECT_ROW_SIZE, EFFECT_START, SKILL19_ENTRY, SKILL19_ROW_SIZE},
};

fn fixture(id: &str) -> Recipe {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{id}.toml"));
    Recipe::load(&path).unwrap()
}

fn vanilla(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

fn pinned(linkdata: &LinkData, mut recipe: Recipe) -> Recipe {
    for entry in recipe.entries_read() {
        let crc = entry_crc(&linkdata.entry(entry).unwrap());
        recipe.vanilla.insert(entry.to_string(), crc);
    }
    recipe
}

fn shipped_rows(linkdata: &LinkData, recipe: &Recipe) -> Recipe {
    let built = build(
        linkdata,
        std::slice::from_ref(recipe),
        &BuildConfig {
            layout: Layout::Rows,
            shared_id: "unused".to_string(),
        },
    )
    .unwrap();
    let edits = built.mods[0]
        .files
        .iter()
        .find(|(name, _)| name == "edits.toml")
        .unwrap_or_else(|| panic!("{} ships no edits.toml", recipe.info.id))
        .1
        .clone();
    pinned(linkdata, Recipe::parse(std::str::from_utf8(&edits).unwrap()).unwrap())
}

fn applied_entries(linkdata: &LinkData, recipe: Recipe) -> BTreeMap<usize, Vec<u8>> {
    let applied = apply(linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    applied.entries
}

fn differing(old: &[u8], new: &[u8]) -> Vec<usize> {
    assert_eq!(old.len(), new.len(), "the rebuilt entry changed length");
    (0..old.len()).filter(|&at| old[at] != new[at]).collect()
}

#[test]
fn captains_wisdom_level_0_becomes_999() {
    let Some(linkdata) = vanilla("captains_wisdom_level_0_becomes_999") else {
        return;
    };
    let vanilla50 = linkdata.entry(EFFECT_ENTRY).unwrap();
    let at = EFFECT_START + 185 * EFFECT_ROW_SIZE;
    assert_eq!(at, 0x1730, "skill 41's effect row moved");
    assert_eq!(&vanilla50[at..at + 2], &[0xa6, 0x00], "vanilla a0 is not 166");

    let recipe = fixture("skill41_captains_wisdom");
    for (label, recipe) in [
        ("the recipe itself", pinned(&linkdata, recipe.clone())),
        ("the shipped edits.toml", shipped_rows(&linkdata, &recipe)),
    ] {
        let entries = applied_entries(&linkdata, recipe);
        let new = entries
            .get(&EFFECT_ENTRY)
            .unwrap_or_else(|| panic!("{label}: entry 50 was not rebuilt"));
        assert_eq!(differing(&vanilla50, new), [at, at + 1], "{label}");
        assert_eq!(&new[at..at + 2], &[0xe7, 0x03], "{label}: a0 is not 999");
        assert!(
            !entries.contains_key(&SKILL19_ENTRY),
            "{label}: entry 19 should not be rebuilt"
        );
    }
}

#[test]
fn captains_wisdom_slot_cost_is_one_cell_of_entry_19() {
    let Some(linkdata) = vanilla("captains_wisdom_slot_cost_is_one_cell_of_entry_19") else {
        return;
    };
    let vanilla19 = linkdata.entry(SKILL19_ENTRY).unwrap();
    let at = 41 * SKILL19_ROW_SIZE + 0x09;
    assert_eq!(vanilla19[at], 2, "vanilla skill 41 slot cost is not 2");

    let text = "[mod]\nid = \"skill41_slot_cost\"\nname = \"skill 41 slot cost 3\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"luffy\"]\n\n[[shared.skill_row_set]]\nskill = 41\nset = { slot_cost = 3 }\n";
    let recipe = pinned(&linkdata, Recipe::parse(text).unwrap());
    for (label, recipe) in [
        ("the recipe itself", recipe.clone()),
        ("the shipped edits.toml", shipped_rows(&linkdata, &recipe)),
    ] {
        let entries = applied_entries(&linkdata, recipe);
        let new = entries
            .get(&SKILL19_ENTRY)
            .unwrap_or_else(|| panic!("{label}: entry 19 was not rebuilt"));
        assert_eq!(differing(&vanilla19, new), [at], "{label}");
        assert_eq!(new[at], 3, "{label}: slot cost is not 3");
        assert!(
            !entries.contains_key(&EFFECT_ENTRY),
            "{label}: entry 50 should not be rebuilt"
        );
    }
}
