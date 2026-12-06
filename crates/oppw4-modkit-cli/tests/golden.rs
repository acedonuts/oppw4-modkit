//! Byte-for-byte checks against mods built by the earlier Python builders.
//!
//! Needs two paths that are not in this repository:
//!   OPPW4_LINKDATA_A   a vanilla LINKDATA_A.BIN
//!   OPPW4_GOLDEN_DIR   one folder per mod id (luffy_oni_gear4/, mihawk_level2/, ...) with the expected files
//! Without them each test prints why it was skipped and passes.

use std::{env, fs, path::PathBuf};

use oppw4_modkit::{
    build::{build, BuildConfig, Layout},
    container::LinkData,
    recipe::Recipe,
};

fn fixture(id: &str) -> Recipe {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .join("tests/fixtures")
        .join(format!("{id}.toml"));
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

/// The Python builds name the plugin `moveset_patcher`; map only the plugin-name positions so
/// payloads still compare byte for byte.
fn as_old_plugin_name(name: &str, bytes: &[u8]) -> Vec<u8> {
    if name != "mod.lua" && name != "mod.toml" {
        return bytes.to_vec();
    }
    let text = String::from_utf8(bytes.to_vec()).unwrap();
    text.replace(
        "local oppw4_modkit = require(\"oppw4_modkit\")",
        "local moveset_patcher = require(\"moveset_patcher\")",
    )
    .replace("require(\"oppw4_modkit\")", "require(\"moveset_patcher\")")
    .replace("oppw4_modkit.moveset_file(", "moveset_patcher.moveset_file(")
    .replace("oppw4_modkit.moveset(", "moveset_patcher.moveset(")
    .replace("plugins = [\"oppw4_modkit\"]", "plugins = [\"moveset_patcher\"]")
    .into_bytes()
}

fn is_mod_file(name: &str) -> bool {
    name.ends_with(".lua") || name.ends_with(".bin") || name == "mod.toml"
}

fn check_single(id: &str, fixture_id: &str) {
    let Some((linkdata, golden)) = inputs(id) else {
        return;
    };
    let dir = golden.join(id);
    if !dir.is_dir() {
        eprintln!("{id}: skipped, {} does not exist", dir.display());
        return;
    }
    let config = BuildConfig {
        layout: Layout::Single,
        shared_id: "unused".to_string(),
    };
    let result = build(&linkdata, &[fixture(fixture_id)], &config).unwrap();
    let built = &result.mods[0];
    let mut expected: Vec<String> = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| entry.unwrap().file_name().into_string().unwrap())
        .filter(|name| is_mod_file(name))
        .collect();
    expected.sort();
    let mut names: Vec<String> = built.files.iter().map(|(name, _)| name.clone()).collect();
    names.sort();
    assert_eq!(names, expected, "{id}: file list");
    for (name, bytes) in &built.files {
        let want = fs::read(dir.join(name)).unwrap();
        assert!(
            as_old_plugin_name(name, bytes) == want,
            "{id}/{name}: differs from {}",
            dir.join(name).display()
        );
    }
}

#[test]
fn luffy_oni_gear4_matches_python_build() {
    // the luffy_oni_gear4 golden is the coin build: fixture luffy_oni_gear4_coins.toml
    check_single("luffy_oni_gear4", "luffy_oni_gear4_coins");
}

#[test]
fn mihawk_level2_matches_python_build() {
    check_single("mihawk_level2", "mihawk_level2");
}

#[test]
fn split_layout_carries_the_same_payloads() {
    let Some((linkdata, golden)) = inputs("split") else {
        return;
    };
    // the luffy_oni_gear4 golden is the coin build: fixture luffy_oni_gear4_coins.toml
    let luffy = golden.join("luffy_oni_gear4");
    let config = BuildConfig {
        layout: Layout::Split,
        shared_id: "oppw4_shared_tables".to_string(),
    };
    let result = build(
        &linkdata,
        &[fixture("mihawk_level2"), fixture("luffy_oni_gear4_coins")],
        &config,
    )
    .unwrap();
    let ids: Vec<&str> = result
        .mods
        .iter()
        .map(|module| module.id.as_str())
        .collect();
    assert_eq!(
        ids,
        vec!["luffy_oni_gear4", "mihawk_level2", "oppw4_shared_tables"]
    );
    for module in &result.mods {
        for (name, bytes) in &module.files {
            let golden_file = match module.id.as_str() {
                "oppw4_shared_tables" if name.starts_with("entry") => luffy.join(name),
                "luffy_oni_gear4" if name != "mod.lua" => luffy.join(name),
                "mihawk_level2" => golden.join("mihawk_level2").join(name),
                _ => continue,
            };
            if golden_file.exists() {
                assert!(
                    as_old_plugin_name(name, bytes) == fs::read(&golden_file).unwrap(),
                    "{}/{name}",
                    module.id
                );
            }
        }
    }
}

#[test]
fn luffy_refuses_a_recipe_that_puts_another_row_into_scythe() {
    let Some((linkdata, _)) = inputs("conflict") else {
        return;
    };
    let other = Recipe::parse(
        "[mod]\nid = \"scythe_other\"\nname = \"x\"\ncreator = \"t\"\n\n[shared]\nregister_on = [\"luffy_oni\"]\n\n[[shared.skill_copy]]\nfrom = 5\nto = 1664\n",
    )
    .unwrap();
    let config = BuildConfig {
        layout: Layout::Split,
        shared_id: "oppw4_shared_tables".to_string(),
    };
    let error = build(&linkdata, &[fixture("luffy_oni_gear4"), other], &config).unwrap_err();
    assert!(error.starts_with("conflict in entry 0"), "{error}");
    assert!(
        error.contains("row 1664 <- row 3") && error.contains("row 1664 <- row 5"),
        "{error}"
    );
}
