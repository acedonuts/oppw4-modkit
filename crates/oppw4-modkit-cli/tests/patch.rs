//! Patch layout: the entries `apply` produces from a mod's edits and the vanilla archive must be
//! byte-identical to the payloads the full-copy mods ship today.
//!
//! Needs OPPW4_LINKDATA_A and OPPW4_GOLDEN_DIR like tests/golden.rs; without them each test
//! prints why it was skipped and passes.

use std::{collections::BTreeMap, env, fs, path::PathBuf};

use oppw4_modkit::{
    build::{apply, build, BuildConfig, Layout},
    container::LinkData,
    lua::PATCH_FILE,
    recipe::Recipe,
};

fn fixture(name: &str) -> Recipe {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{name}.toml"));
    Recipe::load(&path).unwrap()
}

fn inputs(test: &str) -> Option<(LinkData, PathBuf)> {
    match (
        env::var_os("OPPW4_LINKDATA_A"),
        env::var_os("OPPW4_GOLDEN_DIR"),
    ) {
        (Some(linkdata), Some(golden)) => Some((
            LinkData::open(&PathBuf::from(linkdata)).unwrap(),
            PathBuf::from(golden),
        )),
        _ => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A and OPPW4_GOLDEN_DIR to run it");
            None
        }
    }
}

/// The recipe as the patch layout ships it: its own text plus the pinned `[vanilla]` CRCs.
fn shipped(linkdata: &LinkData, recipe: Recipe) -> Recipe {
    let config = BuildConfig {
        layout: Layout::Patch,
        shared_id: "unused".to_string(),
    };
    let result = build(linkdata, &[recipe], &config).unwrap();
    let files = &result.mods[0].files;
    let names: Vec<&str> = files.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["mod.lua", "mod.toml", PATCH_FILE]);
    let text = String::from_utf8(files[2].1.clone()).unwrap();
    Recipe::parse(&text).unwrap()
}

/// Entry payloads the golden mod folder ships: `<id>.bin` for its moveset, `entryN.lua` hex for
/// the shared tables.
fn golden_entries(dir: &PathBuf, moveset_entry: Option<usize>) -> BTreeMap<usize, Vec<u8>> {
    let mut entries = BTreeMap::new();
    for item in fs::read_dir(dir).unwrap() {
        let name = item.unwrap().file_name().into_string().unwrap();
        if let Some(number) = name
            .strip_prefix("entry")
            .and_then(|rest| rest.strip_suffix(".lua"))
        {
            let text = fs::read_to_string(dir.join(&name)).unwrap();
            let hex = text
                .trim()
                .strip_prefix("return \"")
                .and_then(|rest| rest.strip_suffix('"'))
                .unwrap();
            let bytes = (0..hex.len())
                .step_by(2)
                .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
                .collect();
            entries.insert(number.parse().unwrap(), bytes);
        } else if name.ends_with(".bin") {
            entries.insert(moveset_entry.unwrap(), fs::read(dir.join(&name)).unwrap());
        }
    }
    entries
}

fn check_patch(fixture_name: &str, golden_name: &str, moveset_entry: Option<usize>) {
    let Some((linkdata, golden)) = inputs(fixture_name) else {
        return;
    };
    let dir = golden.join(golden_name);
    if !dir.is_dir() {
        eprintln!("{fixture_name}: skipped, {} does not exist", dir.display());
        return;
    }
    let recipe = shipped(&linkdata, fixture(fixture_name));
    let id = recipe.info.id.clone();
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, [id]);
    let want = golden_entries(&dir, moveset_entry);
    assert_eq!(
        applied.entries.keys().collect::<Vec<_>>(),
        want.keys().collect::<Vec<_>>(),
        "{fixture_name}: entries"
    );
    for (entry, bytes) in &want {
        assert!(
            applied.entries[entry] == *bytes,
            "{fixture_name}: entry {entry} differs from {}",
            dir.display()
        );
    }
}

#[test]
fn luffy_oni_gear4_with_coins_patch_matches_installed_mod() {
    // the luffy_oni_gear4 golden is the coin build: fixture luffy_oni_gear4_coins.toml
    check_patch("luffy_oni_gear4_coins", "luffy_oni_gear4", Some(234));
}

#[test]
fn mihawk_level2_patch_matches_python_build() {
    check_patch("mihawk_level2", "mihawk_level2", Some(82));
}

#[test]
fn refuses_a_mod_made_for_another_game_build_and_keeps_the_rest() {
    let Some((linkdata, _)) = inputs("wrong_crc") else {
        return;
    };
    let luffy = shipped(&linkdata, fixture("luffy_oni_gear4_coins"));
    let mut mihawk = shipped(&linkdata, fixture("mihawk_level2"));
    *mihawk.vanilla.get_mut("82").unwrap() ^= 1;
    let applied = apply(&linkdata, &[luffy, mihawk]);
    assert_eq!(applied.applied, ["luffy_oni_gear4"]);
    assert_eq!(applied.refused.len(), 1);
    assert_eq!(applied.refused[0].0, "mihawk_level2");
    assert!(
        applied.refused[0].1.contains("a different game build"),
        "{}",
        applied.refused[0].1
    );
    assert!(!applied.entries.contains_key(&82));
    assert!(applied.entries.contains_key(&234));
}

#[test]
fn refuses_a_mod_without_vanilla_crcs() {
    let Some((linkdata, _)) = inputs("no_crc") else {
        return;
    };
    let applied = apply(&linkdata, &[fixture("mihawk_level2")]);
    assert!(applied.applied.is_empty());
    assert!(
        applied.refused[0].1.contains("no [vanilla] CRC for entry 82"),
        "{}",
        applied.refused[0].1
    );
    assert!(applied.entries.is_empty());
}

/// Rows layout: the `[[row]]` patches in each mod's edits.toml, applied at load on the vanilla
/// archive, must give the same shared tables as the full-copy mods.
fn check_rows(fixture_names: &[&str], golden_names: &[&str]) {
    let Some((linkdata, golden)) = inputs("rows_layout") else {
        return;
    };
    let recipes: Vec<Recipe> = fixture_names.iter().map(|name| fixture(name)).collect();
    let config = BuildConfig {
        layout: Layout::Rows,
        shared_id: "unused".to_string(),
    };
    let result = build(&linkdata, &recipes, &config).unwrap();
    assert!(result.mods.iter().all(|module| module.id != "unused"));
    let shipped: Vec<Recipe> = result
        .mods
        .iter()
        .filter_map(|module| module.files.iter().find(|(name, _)| name == PATCH_FILE))
        .map(|(_, bytes)| Recipe::parse(std::str::from_utf8(bytes).unwrap()).unwrap())
        .collect();
    let applied = apply(&linkdata, &shipped);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let mut want = BTreeMap::new();
    for name in golden_names {
        let entries = golden_entries(&golden.join(name), Some(usize::MAX));
        want.extend(entries.into_iter().filter(|(entry, _)| *entry != usize::MAX));
    }
    assert_eq!(
        applied.entries.keys().collect::<Vec<_>>(),
        want.keys().collect::<Vec<_>>()
    );
    for (entry, bytes) in &want {
        assert!(applied.entries[entry] == *bytes, "entry {entry} differs");
    }
}

#[test]
fn rows_layout_gear4_matches_installed_mod() {
    // the luffy_oni_gear4 golden is the coin build: fixture luffy_oni_gear4_coins.toml
    check_rows(&["luffy_oni_gear4_coins"], &["luffy_oni_gear4"]);
}
