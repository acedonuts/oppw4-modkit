use std::{env, path::PathBuf};

use moveset_tool::{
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

fn linkdata(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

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

#[test]
fn refuses_a_mod_made_for_another_game_build_and_keeps_the_rest() {
    let Some(linkdata) = linkdata("wrong_crc") else {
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
    let Some(linkdata) = linkdata("no_crc") else {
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
