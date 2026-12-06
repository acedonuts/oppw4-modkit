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
fn a_bad_settings_value_keeps_the_default_and_the_edits() {
    for (text, says) in [
        ("level = 0\n", "settings.toml: level = 0 is not a whole number from 1 to 30, using the default 20"),
        ("level = 31\n", "settings.toml: level = 31 is not a whole number from 1 to 30, using the default 20"),
        ("level = \"twenty\"\n", "settings.toml: level = \"twenty\" is not a whole number from 1 to 30, using the default 20"),
        ("level = 20.5\n", "settings.toml: level = 20.5 is not a whole number from 1 to 30, using the default 20"),
        ("level = = 3\n", "settings.toml does not parse, using every setting's default: "),
    ] {
        let mut recipe = recipe(&levels("missions = [1]")).unwrap();
        let problems = recipe.apply_settings(text);
        assert_eq!(problems.len(), 1, "{text}: {problems:?}");
        assert!(problems[0].starts_with(says), "{text}: {problems:?}");
        assert_eq!(recipe.settings["level"], 20, "{text}");
        assert_eq!(recipe.shared.stage_level.len(), 1, "{text}");
        assert!(!recipe.changes_nothing(), "{text}");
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

const KEEP: &str = "[[setting]]\nname = \"toggle\"\nlabel = \"Toggle\"\ndefault = false\n\n";

fn keep_levels(missions: &str) -> String {
    format!("{SETTING}{KEEP}[[shared.stage_level]]\n{missions}\nlevel = {{ setting = \"level\" }}\nwhen = {{ setting = \"toggle\", is = false }}\n")
}

#[test]
fn a_bool_setting_reads_true_or_false() {
    let mut recipe = recipe(&keep_levels("missions = [1]")).unwrap();
    assert_eq!(recipe.settings["toggle"], 0);
    assert!(recipe.settings_text().contains("# Toggle\n# true or false (also on/off, 1/0), default false\ntoggle = false\n"));
    assert!(recipe.apply_settings("toggle = true\n").is_empty());
    assert_eq!(recipe.settings["toggle"], 1);
    let mut bad = self::recipe(&keep_levels("missions = [1]")).unwrap();
    let problems = bad.apply_settings("toggle = 2\n");
    assert_eq!(problems, vec!["settings.toml: toggle = 2 is not true/false, on/off or 1/0, using the default false".to_string()]);
    assert_eq!(bad.settings["toggle"], 0);
    assert!(bad.switch_off().is_empty());
    assert_eq!(bad.shared.stage_level.len(), 1);
}

#[test]
fn bool_and_number_settings_are_not_mixed() {
    assert!(recipe(&format!("{KEEP}[[shared.stage_level]]\nmissions = [1]\nlevel = {{ setting = \"toggle\" }}\n"))
        .unwrap_err()
        .contains("true/false, not a number"));
    assert!(recipe("[[setting]]\nname = \"k\"\ndefault = true\nmin = 0\nmax = 1\n").unwrap_err().contains("takes no min or max"));
    assert!(recipe("[[setting]]\nname = \"n\"\ndefault = 3\n").unwrap_err().contains("needs min and max"));
}

#[test]
fn bad_difficulties_are_refused() {
    for (list, says) in [
        ("[]", "difficulties = []"),
        ("[4]", "difficulty 4 is out of range"),
        ("[0, 2, 0]", "lists a column twice"),
    ] {
        let error = recipe(&format!("{SETTING}[[shared.stage_level]]\nmissions = [1]\nlevel = 5\ndifficulties = {list}\n")).unwrap_err();
        assert!(error.contains(says), "{list}: {error}");
    }
    assert!(recipe(&format!("{SETTING}[[shared.stage_level]]\nmissions = [1]\nlevel = 5\ndifficulties = [-1]\n")).is_err());
}

fn page_rows(entry: &[u8], page: usize) -> Vec<u16> {
    let start = oppw4_modkit::tables::quest_page_start(entry).unwrap();
    let at = start + page * oppw4_modkit::tables::PAGE_RECORD_SIZE + oppw4_modkit::tables::PAGE_LEVELS_AT;
    (0..4).map(|level| u16::from_le_bytes([entry[at + level * 2], entry[at + level * 2 + 1]])).collect()
}

#[test]
fn difficulties_write_only_the_columns_listed_on_missions_and_pages() {
    let Some(linkdata) = vanilla("difficulties_write_only_the_columns_listed_on_missions_and_pages") else {
        return;
    };
    let base = linkdata.entry(6).unwrap();
    for (list, columns) in [("", vec![0, 1, 2, 3]), ("difficulties = [1, 3]\n", vec![1, 3]), ("difficulties = [0]\n", vec![0])] {
        let text = format!("{SETTING}[[shared.stage_level]]\nmissions = [1, 204]\npages = [0, 60]\nlevel = 27\n{list}");
        let applied = apply(&linkdata, &[pinned(&linkdata, recipe(&text).unwrap())]);
        assert!(applied.refused.is_empty(), "{:?}", applied.refused);
        let entry = &applied.entries[&6];
        let changed: Vec<usize> = (0..entry.len()).filter(|&i| entry[i] != base[i]).collect();
        for mission in [1, 204] {
            let was = mission_rows(&base, mission);
            let want: Vec<u16> = (0..4).map(|d| if columns.contains(&d) { 26 } else { was[d] }).collect();
            assert_eq!(mission_rows(entry, mission), want, "mission {mission} {list}");
        }
        for page in [0, 60] {
            let was = page_rows(&base, page);
            let want: Vec<u16> = (0..4).map(|d| if columns.contains(&d) { 26 } else { was[d] }).collect();
            assert_eq!(page_rows(entry, page), want, "page {page} {list}");
        }
        assert!(changed.len() <= 4 * 2 * columns.len(), "{list}: {} bytes changed", changed.len());
    }
}

#[test]
fn raise_and_lower_blocks_by_when_rebuild_a_kept_value_from_settings() {
    let Some(linkdata) = vanilla("raise_and_lower_blocks_by_when_rebuild_a_kept_value_from_settings") else {
        return;
    };
    let base = linkdata.entry(6).unwrap();
    let mission = (1..250)
        .find(|&m| {
            let rows = mission_rows(&base, m);
            rows.windows(2).all(|pair| pair[0] == pair[1]) && (1..28).contains(&rows[0])
        })
        .expect("a mission with one vanilla row on all four difficulties");
    let was = mission_rows(&base, mission);
    let shown = was[0] as i64 + 1;
    let text = format!(
        "{SETTING}{KEEP}[[shared.stage_level]]\nmissions = [{mission}]\ndifficulties = [0, 1, 2, 3]\nlevel = {{ setting = \"level\" }}\nwhen = {{ setting = \"level\", above = {shown} }}\n\n\
[[shared.stage_level]]\nmissions = [{mission}]\nlevel = {{ setting = \"level\" }}\nwhen = [{{ setting = \"toggle\", is = false }}, {{ setting = \"level\", at_most = {shown} }}]\n"
    );
    for level in [shown - 1, shown, shown + 1] {
        for keep in [false, true] {
            let mut recipe = pinned(&linkdata, recipe(&text).unwrap());
            assert!(recipe.apply_settings(&format!("level = {level}\ntoggle = {keep}\n")).is_empty());
            recipe.switch_off();
            let applied = apply(&linkdata, &[recipe]);
            assert!(applied.refused.is_empty(), "{:?}", applied.refused);
            let rows = applied.entries.get(&6).map_or(was.clone(), |entry| mission_rows(entry, mission));
            let want = if keep && level <= shown { was.clone() } else { vec![(level - 1) as u16; 4] };
            assert_eq!(rows, want, "level {level} keep {keep}");
        }
    }
}

const FLAG: &str = "[[setting]]\nname = \"toggle\"\ndefault = false\n\n";

fn words(list: &[&str]) -> Vec<String> {
    list.iter().map(|word| word.to_string()).collect()
}

#[test]
fn launch_options_pick_mod_word_then_bare_word_then_environment() {
    let mut recipe = recipe(&format!("{FLAG}{}", levels("missions = [1]"))).unwrap();
    let env = |name: &str| match name {
        "level" => Some("3".to_string()),
        "toggle" => Some("true".to_string()),
        _ => None,
    };
    let lines = recipe.apply_launch_overrides("levels", &words(&["levels.level=12", "level=25", "-x"]), env);
    assert_eq!(recipe.settings["level"], 12);
    assert_eq!(recipe.settings["toggle"], 1);
    assert!(lines.contains(&"level=12 from launch options (command line)".to_string()), "{lines:?}");
    assert!(lines.contains(&"toggle=true from launch options (environment)".to_string()), "{lines:?}");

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
    let lines = recipe.apply_launch_overrides("levels", &words(&["level=31", "toggle=maybe", "nolevel=3"]), |_| None);
    assert_eq!(recipe.settings["level"], 7);
    assert_eq!(recipe.settings["toggle"], 0);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].contains("is not true/false, on/off or 1/0") || lines[1].contains("is not true/false, on/off or 1/0"), "{lines:?}");
    assert!(lines.iter().any(|line| line.contains("level = 31 is not a whole number from 1 to 30")), "{lines:?}");
    assert!(!recipe.changes_nothing());
}

const TRAINING: &str = "[[setting]]\nname = \"special_training\"\ndefault = false\n\n";

#[test]
fn a_stage_level_block_applies_by_its_when() {
    let Some(linkdata) = vanilla("a_stage_level_block_applies_by_its_when") else {
        return;
    };
    let base = linkdata.entry(6).unwrap();
    let body = |when: &str| {
        format!(
            "{SETTING}{TRAINING}[[shared.stage_level]]\nmissions = [1]\nlevel = 5\n\n[[shared.stage_level]]\nmissions = [204]\nlevel = {{ setting = \"level\" }}\nwhen = {when}\n"
        )
    };
    let run = |text: &str, settings: &str| {
        let mut recipe = pinned(&linkdata, recipe(text).unwrap());
        assert!(recipe.apply_settings(settings).is_empty());
        recipe.switch_off();
        let applied = apply(&linkdata, &[recipe]);
        assert!(applied.refused.is_empty(), "{:?}", applied.refused);
        applied.entries[&6].clone()
    };
    for (when, settings, on) in [
        ("true", "", true),
        ("false", "", false),
        ("{ setting = \"special_training\" }", "", false),
        ("{ setting = \"special_training\" }", "special_training = true\n", true),
    ] {
        let entry = run(&body(when), settings);
        assert_eq!(mission_rows(&entry, 1), vec![4; 4], "{when} {settings}");
        let want = if on { vec![19; 4] } else { mission_rows(&base, 204) };
        assert_eq!(mission_rows(&entry, 204), want, "{when} {settings}");
    }
}

#[test]
fn a_switched_off_stage_level_mod_leaves_the_other_mods_level() {
    let Some(linkdata) = vanilla("two_stage_level_mods_do_not_conflict_when_one_is_off") else {
        return;
    };
    let head = |id: &str| format!("[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n");
    let a = pinned(&linkdata, Recipe::parse(&format!("{}[[shared.stage_level]]\nmissions = [1]\nlevel = 5\n", head("a"))).unwrap());
    let b_text = |when: &str| format!("{}{TRAINING}[[shared.stage_level]]\nmissions = [1]\nlevel = 9\nwhen = {when}\n", head("b"));
    let mut b = pinned(&linkdata, Recipe::parse(&b_text("{ setting = \"special_training\" }")).unwrap());
    b.switch_off();
    let one_off = apply(&linkdata, &[a, b]);
    assert!(one_off.refused.is_empty(), "{:?}", one_off.refused);
    assert_eq!(mission_rows(&one_off.entries[&6], 1), vec![4; 4]);
}

#[test]
fn a_bool_setting_takes_on_off_and_1_0() {
    for (text, want) in [
        ("toggle = on\n", 1), ("toggle = OFF # off for now\n", 0), ("toggle = 1\n", 1), ("toggle = 0\n", 0),
        ("toggle = \"on\"\n", 1), ("toggle = \"0\"\n", 0), ("toggle = true\n", 1),
    ] {
        let mut recipe = recipe(&keep_levels("missions = [1]")).unwrap();
        recipe.settings.insert("toggle".to_string(), 1 - want);
        assert!(recipe.apply_settings(text).is_empty(), "{text}");
        assert_eq!(recipe.settings["toggle"], want, "{text}");
    }
    let mut recipe = recipe(&keep_levels("missions = [1]")).unwrap();
    assert!(recipe.apply_settings("level = 9\ntoggle = on\n").is_empty());
    assert_eq!((recipe.settings["level"], recipe.settings["toggle"]), (9, 1));
}

#[test]
fn a_launch_option_takes_on_off_and_1_0_for_a_bool_setting() {
    for (word, want) in [("toggle=on", 1), ("toggle=1", 1), ("toggle=Off", 0), ("toggle=0", 0)] {
        let mut recipe = recipe(&format!("{FLAG}{}", levels("missions = [1]"))).unwrap();
        recipe.settings.insert("toggle".to_string(), 1 - want);
        let lines = recipe.apply_launch_overrides("levels", &words(&[word]), |_| None);
        assert_eq!(recipe.settings["toggle"], want, "{word}: {lines:?}");
    }
}

