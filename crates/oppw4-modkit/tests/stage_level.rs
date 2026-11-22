//! `[[setting]]` and `[[shared.stage_level]]`: settings read from text, entry 6 level rows written.
//!
//! The archive tests need OPPW4_LINKDATA_A, a vanilla LINKDATA_A.BIN; without it they print why
//! they were skipped and pass.

use std::{env, path::PathBuf};

use oppw4_modkit::{
    build::{apply, build, entry_crc, BuildConfig, Layout},
    container::LinkData,
    recipe::Recipe,
};

const HEAD: &str = "[mod]\nid = \"levels\"\nname = \"Levels\"\ncreator = \"test\"\n\n";

const SETTING: &str = "[[setting]]\nname = \"level\"\nlabel = \"Enemy level\"\ndefault = 20\nmin = 1\nmax = 30\n\n";

fn recipe(body: &str) -> Result<Recipe, String> {
    Recipe::parse(&format!("{HEAD}{body}"))
}

fn levels(missions: &str) -> String {
    format!("{SETTING}[[shared.stage_level]]\n{missions}\nlevel = {{ setting = \"level\" }}\n")
}

fn vanilla(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A").map(PathBuf::from) {
        Some(path) => Some(LinkData::open(&path).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A");
            None
        }
    }
}

fn pinned(linkdata: &LinkData, mut recipe: Recipe) -> Recipe {
    recipe.vanilla.insert("6".to_string(), entry_crc(&linkdata.entry(6).unwrap()));
    recipe
}

fn mission_rows(entry: &[u8], mission: usize) -> Vec<u16> {
    let at = 0x78 + mission * 0xdc + 0x5c;
    (0..4).map(|level| u16::from_le_bytes([entry[at + level * 2], entry[at + level * 2 + 1]])).collect()
}

#[test]
fn settings_start_at_their_defaults() {
    let recipe = recipe(&levels("missions = [1]")).unwrap();
    assert_eq!(recipe.settings["level"], 20);
    let text = recipe.settings_text();
    assert!(text.contains("# Enemy level\n# 1 to 30, default 20\nlevel = 20\n"), "{text}");
}

#[test]
fn a_settings_file_value_in_range_is_taken() {
    for value in [1, 20, 30] {
        let mut recipe = recipe(&levels("missions = [1]")).unwrap();
        assert!(recipe.apply_settings(&format!("level = {value}\n")).is_empty());
        assert_eq!(recipe.settings["level"], value);
        assert_eq!(recipe.shared.stage_level.len(), 1);
    }
}

#[test]
fn a_bad_settings_value_skips_the_edits_that_use_it() {
    for text in ["level = 0\n", "level = 31\n", "level = \"twenty\"\n", "level = 20.5\n", "level = = 3\n"] {
        let mut recipe = recipe(&levels("missions = [1]")).unwrap();
        let problems = recipe.apply_settings(text);
        assert!(problems.iter().any(|line| line.starts_with("skipped 1 stage_level")), "{text}: {problems:?}");
        assert!(recipe.changes_nothing(), "{text}");
    }
}

#[test]
fn a_missing_value_keeps_the_default_and_an_unknown_one_is_reported() {
    let mut recipe = recipe(&levels("missions = [1]")).unwrap();
    let problems = recipe.apply_settings("other = 3\n");
    assert_eq!(problems, vec!["settings.toml: other is not a setting of this mod".to_string()]);
    assert_eq!(recipe.settings["level"], 20);
    assert!(!recipe.changes_nothing());
}

#[test]
fn recipes_that_could_write_a_level_outside_1_to_30_are_refused() {
    let wide = "[[setting]]\nname = \"level\"\ndefault = 20\nmin = 1\nmax = 31\n\n[[shared.stage_level]]\nmissions = [1]\nlevel = { setting = \"level\" }\n";
    assert!(recipe(wide).unwrap_err().contains("must stay from 1 to 30"));
    assert!(recipe("[[shared.stage_level]]\nmissions = [1]\nlevel = 0\n").unwrap_err().contains("must stay from 1 to 30"));
    assert!(recipe("[[shared.stage_level]]\nmissions = [1]\nlevel = { setting = \"nope\" }\n")
        .unwrap_err()
        .contains("no [[setting]] named \"nope\""));
    assert!(recipe(&levels("missions = \"some\"")).unwrap_err().contains("write \"all\" or a list"));
    assert!(recipe(&levels("missions = [250]")).unwrap_err().contains("mission 250 is out of range"));
    assert!(recipe(&levels("pages = [61]")).unwrap_err().contains("page 61 is out of range"));
    assert!(recipe(&levels("missions = [1]\nskip = [2]")).unwrap_err().contains("skip goes with"));
    let default_out = "[[setting]]\nname = \"level\"\ndefault = 40\nmin = 1\nmax = 30\n\n[[shared.stage_level]]\nmissions = [1]\nlevel = 5\n";
    assert!(recipe(default_out).unwrap_err().contains("default 40 is not from min 1 to max 30"));
}

#[test]
fn stage_level_builds_only_with_patch() {
    let Some(linkdata) = vanilla("stage_level_builds_only_with_patch") else {
        return;
    };
    let recipe = recipe(&levels("missions = [1]")).unwrap();
    for layout in [Layout::Single, Layout::Rows, Layout::Split] {
        let error = build(&linkdata, &[recipe.clone()], &BuildConfig { layout, shared_id: "unused".to_string() })
            .err()
            .unwrap();
        assert!(error.contains("build this recipe with --patch"), "{layout:?}: {error}");
    }
    let built = build(&linkdata, &[recipe], &BuildConfig { layout: Layout::Patch, shared_id: "unused".to_string() })
        .unwrap();
    let edits = &built.mods[0].files.iter().find(|(name, _)| name == "edits.toml").unwrap().1;
    let edits = String::from_utf8(edits.clone()).unwrap();
    assert!(edits.contains("[[setting]]") && edits.contains("\n6 = 0x"), "{edits}");
}

#[test]
fn stage_level_writes_level_minus_one_on_all_four_difficulties() {
    let Some(linkdata) = vanilla("stage_level_writes_level_minus_one") else {
        return;
    };
    let base = linkdata.entry(6).unwrap();
    for (value, row) in [(1, 0u16), (20, 19), (30, 29)] {
        let mut recipe = pinned(&linkdata, recipe(&levels("missions = \"all\"\nskip = [0, 36]\npages = \"all\"")).unwrap());
        assert!(recipe.apply_settings(&format!("level = {value}\n")).is_empty());
        let applied = apply(&linkdata, &[recipe]);
        assert!(applied.refused.is_empty(), "{:?}", applied.refused);
        let entry = &applied.entries[&6];
        assert_eq!(entry.len(), base.len());
        assert_eq!(mission_rows(entry, 1), vec![row; 4]);
        assert_eq!(mission_rows(entry, 249), vec![row; 4]);
        assert_eq!(mission_rows(entry, 0), mission_rows(&base, 0), "skipped mission 0 changed");
        assert_eq!(mission_rows(entry, 36), mission_rows(&base, 36), "skipped mission 36 changed");
        let page_start = base.len() - 61 * 0x58;
        for page in 0..61 {
            let record = page_start + page * 0x58;
            let used = u16::from_le_bytes([base[record + 0x30], base[record + 0x31]]) != 0xffff;
            for level in 0..4 {
                let at = record + 0x32 + level * 2;
                let got = u16::from_le_bytes([entry[at], entry[at + 1]]);
                let was = u16::from_le_bytes([base[at], base[at + 1]]);
                assert_eq!(got, if used { row } else { was }, "page {page} level {level}");
            }
        }
    }
}

#[test]
fn a_stage_level_built_into_a_patch_mod_refuses_a_different_entry_6() {
    let Some(linkdata) = vanilla("stage_level_refuses_a_different_entry_6") else {
        return;
    };
    let mut recipe = recipe(&levels("missions = [1]")).unwrap();
    recipe.vanilla.insert("6".to_string(), entry_crc(&linkdata.entry(6).unwrap()) ^ 1);
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused[0].1.contains("entry 6 is 0x"), "{:?}", applied.refused);
}

const KEEP: &str = "[[setting]]\nname = \"keep_higher\"\nlabel = \"Keep higher\"\ndefault = false\n\n";

fn keep_levels(missions: &str) -> String {
    format!("{SETTING}{KEEP}[[shared.stage_level]]\n{missions}\nlevel = {{ setting = \"level\" }}\nkeep_higher = {{ setting = \"keep_higher\" }}\n")
}

#[test]
fn a_bool_setting_reads_true_or_false() {
    let mut recipe = recipe(&keep_levels("missions = [1]")).unwrap();
    assert_eq!(recipe.settings["keep_higher"], 0);
    assert!(recipe.settings_text().contains("# Keep higher\n# true or false, default false\nkeep_higher = false\n"));
    assert!(recipe.apply_settings("keep_higher = true\n").is_empty());
    assert_eq!(recipe.settings["keep_higher"], 1);
    let mut bad = self::recipe(&keep_levels("missions = [1]")).unwrap();
    let problems = bad.apply_settings("keep_higher = 1\n");
    assert!(problems.iter().any(|line| line.contains("is not true or false")), "{problems:?}");
    assert!(bad.shared.stage_level.is_empty());
}

#[test]
fn bool_and_number_settings_are_not_mixed() {
    assert!(recipe(&format!("{KEEP}[[shared.stage_level]]\nmissions = [1]\nlevel = {{ setting = \"keep_higher\" }}\n"))
        .unwrap_err()
        .contains("true/false, not a number"));
    assert!(recipe(&format!("{SETTING}[[shared.stage_level]]\nmissions = [1]\nlevel = 5\nkeep_higher = {{ setting = \"level\" }}\n"))
        .unwrap_err()
        .contains("a number, not true/false"));
    assert!(recipe("[[setting]]\nname = \"k\"\ndefault = true\nmin = 0\nmax = 1\n").unwrap_err().contains("takes no min or max"));
    assert!(recipe("[[setting]]\nname = \"n\"\ndefault = 3\n").unwrap_err().contains("needs min and max"));
}

#[test]
fn keep_higher_leaves_rows_above_the_level() {
    let Some(linkdata) = vanilla("keep_higher_leaves_rows_above_the_level") else {
        return;
    };
    let base = linkdata.entry(6).unwrap();
    for keep in [false, true] {
        let mut recipe = pinned(&linkdata, recipe(&keep_levels("missions = \"all\"\nskip = [0, 36]\npages = \"all\"")).unwrap());
        assert!(recipe.apply_settings(&format!("level = 20\nkeep_higher = {keep}\n")).is_empty());
        let applied = apply(&linkdata, &[recipe]);
        assert!(applied.refused.is_empty(), "{:?}", applied.refused);
        let entry = &applied.entries[&6];
        for mission in 1..250 {
            if mission == 36 {
                continue;
            }
            let want: Vec<u16> =
                mission_rows(&base, mission).iter().map(|&was| if keep && was > 19 { was } else { 19 }).collect();
            assert_eq!(mission_rows(entry, mission), want, "mission {mission} keep {keep}");
        }
        assert_eq!(mission_rows(entry, 0), mission_rows(&base, 0));
    }
}

const FLAG: &str = "[[setting]]\nname = \"keep_higher\"\ndefault = false\n\n";

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| word.to_string()).collect()
}

#[test]
fn launch_options_pick_mod_word_then_bare_word_then_environment() {
    let mut recipe = recipe(&format!("{FLAG}{}", levels("missions = [1]"))).unwrap();
    let env = |name: &str| match name {
        "level" => Some("3".to_string()),
        "keep_higher" => Some("true".to_string()),
        _ => None,
    };
    let lines = recipe.apply_launch_overrides("levels", &words(&["levels.level=12", "level=25", "-x"]), env);
    assert_eq!(recipe.settings["level"], 12);
    assert_eq!(recipe.settings["keep_higher"], 1);
    assert!(lines.contains(&"level=12 from launch options (command line)".to_string()), "{lines:?}");
    assert!(lines.contains(&"keep_higher=true from launch options (environment)".to_string()), "{lines:?}");

    let mut recipe = recipe_levels();
    recipe.apply_launch_overrides("levels", &words(&["level=25", "other.level=2"]), |_| Some("3".into()));
    assert_eq!(recipe.settings["level"], 25);

    let mut recipe = recipe_levels();
    recipe.apply_launch_overrides("levels", &[], |_| Some("3".into()));
    assert_eq!(recipe.settings["level"], 3);
}

fn recipe_levels() -> Recipe {
    recipe(&levels("missions = [1]")).unwrap()
}

#[test]
fn a_bad_launch_value_is_logged_and_the_file_value_kept() {
    let mut recipe = recipe(&format!("{FLAG}{}", levels("missions = [1]"))).unwrap();
    assert!(recipe.apply_settings("level = 7\n").is_empty());
    let lines = recipe.apply_launch_overrides("levels", &words(&["level=31", "keep_higher=maybe", "nolevel=3"]), |_| None);
    assert_eq!(recipe.settings["level"], 7);
    assert_eq!(recipe.settings["keep_higher"], 0);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("is not true or false") || lines[1].contains("is not true or false"), "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("level = 31 is not a whole number from 1 to 30")), "{lines:?}");
    assert!(!recipe.changes_nothing());
}
