//! `when` comparing a number setting, and a list of conditions that must all hold.
//!
//! The archive tests need OPPW4_LINKDATA_A, a vanilla LINKDATA_A.BIN; without it they print why
//! they were skipped and pass.

use std::{env, path::PathBuf};

use oppw4_modkit::{
    build::{apply, build, BuildConfig, Layout},
    container::LinkData,
    lua::PATCH_FILE,
    recipe::Recipe,
};

const HEAD: &str = "[mod]\nid = \"rewards\"\nname = \"Rewards\"\ncreator = \"test\"\n\n\
[[setting]]\nname = \"level\"\ndefault = 20\nmin = 1\nmax = 30\n\n\
[[setting]]\nname = \"extra\"\ndefault = false\n\n";

fn row(when: &str, value: u32) -> String {
    format!(
        "[[row]]\ntable = 20\nop = \"replace\"\nkey = {{ part = \"missions\", row = 40 }}\nwas = {{ w0 = 1250 }}\nset = {{ w0 = {value} }}\nwhen = {when}\n\n"
    )
}

fn parse(body: &str) -> Result<Recipe, String> {
    Recipe::parse(&format!("{HEAD}{body}"))
}

fn kept(when: &str, settings: &str) -> bool {
    let mut recipe = parse(&row(when, 1251)).unwrap();
    assert!(recipe.apply_settings(settings).is_empty());
    recipe.switch_off();
    recipe.row.len() == 1
}

#[test]
fn each_comparison_holds_by_its_word() {
    for (when, level, on) in [
        ("{ setting = \"level\", above = 12 }", 12, false),
        ("{ setting = \"level\", above = 12 }", 13, true),
        ("{ setting = \"level\", at_least = 12 }", 11, false),
        ("{ setting = \"level\", at_least = 12 }", 12, true),
        ("{ setting = \"level\", below = 12 }", 12, false),
        ("{ setting = \"level\", below = 12 }", 11, true),
        ("{ setting = \"level\", at_most = 12 }", 13, false),
        ("{ setting = \"level\", at_most = 12 }", 12, true),
    ] {
        assert_eq!(kept(when, &format!("level = {level}\n")), on, "{when} at {level}");
    }
}

#[test]
fn is_tests_a_true_false_setting_either_way() {
    for (when, settings, on) in [
        ("{ setting = \"extra\", is = false }", "", true),
        ("{ setting = \"extra\", is = false }", "extra = true\n", false),
        ("{ setting = \"extra\", is = true }", "", false),
        ("{ setting = \"extra\", is = true }", "extra = true\n", true),
        ("{ setting = \"extra\" }", "extra = true\n", true),
        ("[{ setting = \"extra\", is = false }, { setting = \"level\", at_most = 12 }]", "level = 12\n", true),
        ("[{ setting = \"extra\", is = false }, { setting = \"level\", at_most = 12 }]", "level = 13\n", false),
        ("[{ setting = \"extra\", is = false }, { setting = \"level\", at_most = 12 }]", "extra = true\nlevel = 12\n", false),
    ] {
        assert_eq!(kept(when, settings), on, "{when} with {settings:?}");
    }
    let mut recipe = parse(&row("{ setting = \"extra\", is = false }", 1251)).unwrap();
    assert!(recipe.apply_settings("extra = true\n").is_empty());
    assert_eq!(recipe.switch_off(), vec!["row block switched off: when setting extra is true".to_string()]);
}

#[test]
fn a_bad_value_keeps_the_default_for_an_is_false_block() {
    let mut recipe = parse(&row("{ setting = \"extra\", is = false }", 1251)).unwrap();
    let problems = recipe.apply_settings("extra = 3\n");
    assert_eq!(problems, vec!["settings.toml: extra = 3 is not true/false, on/off or 1/0, using the default false".to_string()]);
    assert_eq!(recipe.settings["extra"], 0);
    assert!(recipe.switch_off().is_empty());
    assert_eq!(recipe.row.len(), 1);
}

#[test]
fn a_list_holds_only_when_every_condition_does() {
    let when = "[{ setting = \"level\", above = 10 }, { setting = \"level\", at_most = 20 }, { setting = \"extra\" }]";
    assert!(!kept(when, ""), "extra is false by default");
    assert!(kept(when, "extra = true\n"));
    assert!(!kept(when, "extra = true\nlevel = 10\n"));
    assert!(kept(when, "extra = true\nlevel = 11\n"));
    assert!(!kept(when, "extra = true\nlevel = 21\n"));
}

#[test]
fn a_switched_off_comparison_says_why() {
    let mut recipe = parse(&row("[{ setting = \"extra\" }, { setting = \"level\", above = 25 }]", 1251)).unwrap();
    assert!(recipe.apply_settings("extra = true\n").is_empty());
    assert_eq!(recipe.switch_off(), vec!["row block switched off: when setting level = 20 is not above 25".to_string()]);
}

#[test]
fn launch_options_feed_a_comparison() {
    let mut recipe = parse(&row("{ setting = \"level\", above = 25 }", 1251)).unwrap();
    recipe.apply_launch_overrides("rewards", &["rewards.level=26".to_string()], |_| None);
    assert!(recipe.switch_off().is_empty());
    assert_eq!(recipe.row.len(), 1);
}

#[test]
fn a_bad_value_in_a_list_keeps_the_default() {
    let mut recipe = parse(&row("[{ setting = \"extra\" }, { setting = \"level\", above = 1 }]", 1251)).unwrap();
    let problems = recipe.apply_settings("extra = true\nlevel = 99\n");
    assert_eq!(problems, vec!["settings.toml: level = 99 is not a whole number from 1 to 30, using the default 20".to_string()]);
    assert_eq!(recipe.settings["level"], 20);
    assert!(recipe.switch_off().is_empty());
    assert_eq!(recipe.row.len(), 1);
}

#[test]
fn bad_conditions_are_refused_at_parse() {
    for (when, says) in [
        ("{ setting = \"extra\", above = 0 }", "when: setting extra is true/false; above compares a number setting"),
        ("{ setting = \"level\" }", "when: setting level is a number; compare it with above, at_least, below or at_most"),
        ("[{ setting = \"nope\", above = 1 }]", "when: no [[setting]] named \"nope\""),
        ("{ setting = \"level\", above = 1, below = 9 }", "takes one of above, at_least, below or at_most"),
        ("[]", "when = []: list at least one condition, or write true"),
        ("{ setting = \"level\", is = false }", "when: setting level is a number; is goes with a true/false setting"),
        ("{ setting = \"level\", is = true, above = 3 }", "when: setting level is a number; is goes with a true/false setting"),
        ("{ setting = \"extra\", is = false, above = 0 }", "is does not go with above, at_least, below or at_most"),
    ] {
        let error = parse(&row(when, 1251)).unwrap_err();
        assert!(error.contains(says), "{when}: {error}");
    }
    assert!(parse(&row("{ setting = \"level\", over = 1 }", 1251)).is_err());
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

fn shipped(linkdata: &LinkData, body: &str) -> (Recipe, Vec<String>) {
    let config = BuildConfig { layout: Layout::Patch, shared_id: "unused".to_string() };
    let result = build(linkdata, &[parse(body).unwrap()], &config).unwrap();
    let files = &result.mods[0].files;
    assert_eq!(files[2].0, PATCH_FILE);
    (Recipe::parse(&String::from_utf8(files[2].1.clone()).unwrap()).unwrap(), result.report)
}

fn base(linkdata: &LinkData, recipe: &Recipe, settings: &str) -> u32 {
    let mut recipe = recipe.clone();
    assert!(recipe.apply_settings(settings).is_empty());
    recipe.switch_off();
    let applied = apply(linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    match applied.entries.get(&20) {
        Some(bytes) => u32::from_le_bytes(bytes[40 * 0x30..40 * 0x30 + 4].try_into().unwrap()),
        None => 1250,
    }
}

#[test]
fn exclusive_ranges_on_one_row_build_and_apply_by_level() {
    let Some(linkdata) = linkdata("exclusive_ranges_on_one_row_build_and_apply_by_level") else {
        return;
    };
    let body = format!(
        "{}{}",
        row("{ setting = \"level\", at_most = 25 }", 1300),
        row("{ setting = \"level\", above = 25 }", 1400)
    );
    let (edits, report) = shipped(&linkdata, &body);
    assert!(!report.iter().any(|line| line.starts_with("warning:")), "{report:?}");
    assert!(edits.vanilla_crc(20).is_some(), "entry 20 pinned");
    assert_eq!(base(&linkdata, &edits, ""), 1300);
    assert_eq!(base(&linkdata, &edits, "level = 25\n"), 1300);
    assert_eq!(base(&linkdata, &edits, "level = 26\n"), 1400);
}

#[test]
fn a_block_off_at_the_defaults_is_still_pinned_and_applies_when_raised() {
    let Some(linkdata) = linkdata("a_block_off_at_the_defaults_is_still_pinned_and_applies_when_raised") else {
        return;
    };
    let (edits, _) = shipped(&linkdata, &row("[{ setting = \"level\", above = 25 }, { setting = \"extra\" }]", 1500));
    assert!(edits.vanilla_crc(20).is_some(), "entry 20 pinned though the row is off at the defaults");
    assert_eq!(base(&linkdata, &edits, ""), 1250);
    assert_eq!(base(&linkdata, &edits, "level = 30\n"), 1250);
    assert_eq!(base(&linkdata, &edits, "level = 30\nextra = true\n"), 1500);
}
