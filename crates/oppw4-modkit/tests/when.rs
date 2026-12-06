//! `when` on edit blocks: accepted on every block kind, refused with a bad setting.

use oppw4_modkit::{recipe::Recipe, tables::keyed_row_size};

fn every_block(when: &str) -> String {
    let words = vec!["0"; keyed_row_size(59).unwrap() / 4].join(", ");
    format!(
        r#"[mod]
id = "switch"
name = "Switch"
creator = "test"

[[setting]]
name = "on"
default = false

[[setting]]
name = "level"
default = 5
min = 1
max = 30

[moveset]
entry = 100
register_on = ["luffy"]

[[moveset.copy_records]]
from_entry = 101
keys = [1]
when = {when}

[[moveset.copy_move]]
from = 1
to = 2
when = {when}

[[moveset.copy_move.set]]
section = 1
where = {{ w0 = 1 }}
set = {{ w1 = 2 }}
when = {when}

[[moveset.add_record]]
section = 1
words = [1]
when = {when}

[[moveset.set]]
section = 1
where = {{ w0 = 1 }}
set = {{ w1 = 2 }}
when = {when}

[shared]
register_on = ["luffy"]

[[shared.form_group]]
group = 1
actor = 1
when = {when}

[[shared.skill_copy]]
from = 1
to = 2
when = {when}

[[shared.skill_set]]
row = 1
set = {{ a = 1 }}
when = {when}

[[shared.growth_copy]]
from = {{ map = 1, skill_row = 1 }}
to = {{ map = 1, skill_row = 2 }}
when = {when}

[[shared.growth_set]]
node = {{ map = 1, skill_row = 1 }}
set = {{ a = 1 }}
when = {when}

[[shared.skill_row_set]]
skill = 1
set = {{ a = 1 }}
when = {when}

[[shared.effect_set]]
row = 1
set = {{ a = 1 }}
when = {when}

[[shared.hit_bits]]
move = 1
word = 1
set = [1]
when = {when}

[[shared.attack_set]]
attack = 1
set = {{ w1 = 1 }}
when = {when}

[[shared.row_copy]]
entry = 59
from = 1
to = 2
when = {when}

[[shared.row_add]]
entry = 59
words = [{words}]
when = {when}

[[shared.cell_set]]
entry = 40
row = 0
field = 0
width = 1
value = 1
when = {when}

[[shared.costume_add]]
actor = 1
variant = 1
when = {when}

[[shared.stage_level]]
missions = [1]
level = {{ setting = "level" }}
when = {when}

[[row]]
table = 59
op = "replace"
key = {{ w0 = 1 }}
set = {{ w1 = 1 }}
when = {when}
"#
    )
}

const BLOCKS: usize = 20;

fn counts(recipe: &Recipe) -> usize {
    let shared = &recipe.shared;
    let moveset = recipe.moveset.as_ref().unwrap();
    shared.form_group.len()
        + shared.skill_copy.len()
        + shared.skill_set.len()
        + shared.growth_copy.len()
        + shared.growth_set.len()
        + shared.skill_row_set.len()
        + shared.effect_set.len()
        + shared.hit_bits.len()
        + shared.attack_set.len()
        + shared.row_copy.len()
        + shared.row_add.len()
        + shared.cell_set.len()
        + shared.costume_add.len()
        + shared.stage_level.len()
        + recipe.row.len()
        + moveset.copy_records.len()
        + moveset.copy_move.len()
        + moveset.copy_move.iter().map(|copy| copy.set.len()).sum::<usize>()
        + moveset.add_record.len()
        + moveset.set.len()
}

#[test]
fn every_block_kind_takes_when() {
    let on = Recipe::parse(&every_block("true")).unwrap();
    assert_eq!(counts(&on), BLOCKS);
    assert!(!on.has_setting_when());

    let off = Recipe::parse(&every_block("false")).unwrap();
    assert_eq!(counts(&off), 0);

    let mut by_setting = Recipe::parse(&every_block("{ setting = \"on\" }")).unwrap();
    assert!(by_setting.has_setting_when());
    assert_eq!(counts(&by_setting), BLOCKS);
    assert_eq!(counts(&by_setting.switched(true)), BLOCKS);
    let lines = by_setting.clone().switch_off();
    assert_eq!(lines.len(), BLOCKS - 1, "copy_move.set goes with its copy_move: {lines:?}");
    assert!(lines.iter().all(|line| line.ends_with("block switched off: when setting on is false")), "{lines:?}");
    assert!(lines.contains(&"shared.stage_level block switched off: when setting on is false".to_string()));

    assert!(by_setting.apply_settings("on = true\n").is_empty());
    assert!(by_setting.switch_off().is_empty());
    assert_eq!(counts(&by_setting), BLOCKS);
}

#[test]
fn absent_when_means_applied() {
    let recipe = Recipe::parse(&every_block("true").replace("when = true\n", "")).unwrap();
    assert_eq!(counts(&recipe.switched(false)), BLOCKS);
}

#[test]
fn a_launch_option_switches_a_block_on() {
    let mut recipe = Recipe::parse(&every_block("{ setting = \"on\" }")).unwrap();
    recipe.apply_launch_overrides("switch", &["on=true".to_string()], |_| None);
    assert!(recipe.switch_off().is_empty());
}

#[test]
fn a_bad_when_setting_value_keeps_its_default() {
    let mut recipe = Recipe::parse(&every_block("{ setting = \"on\" }")).unwrap();
    let problems = recipe.apply_settings("on = 3\n");
    assert_eq!(problems, vec!["settings.toml: on = 3 is not true/false, on/off or 1/0, using the default false".to_string()]);
    assert_eq!(recipe.settings["on"], 0);
    assert_eq!(counts(&recipe), BLOCKS);
}

#[test]
fn when_naming_an_unknown_or_number_setting_is_refused() {
    let error = Recipe::parse(&every_block("{ setting = \"nope\" }")).unwrap_err();
    assert!(error.contains("when: no [[setting]] named \"nope\""), "{error}");
    let error = Recipe::parse(&every_block("{ setting = \"level\" }")).unwrap_err();
    assert!(error.contains("when: setting level is a number; compare it with above, at_least, below or at_most"), "{error}");
    let error = Recipe::parse(&every_block("3")).unwrap_err();
    assert!(!error.is_empty());
}

#[test]
fn a_copy_move_set_switches_off_inside_a_copy_move_that_stays() {
    let text = every_block("true").replacen(
        "set = { w1 = 2 }\nwhen = true",
        "set = { w1 = 2 }\nwhen = { setting = \"on\" }",
        1,
    );
    let mut recipe = Recipe::parse(&text).unwrap();
    assert_eq!(recipe.switch_off(), vec!["copy_move.set block switched off: when setting on is false".to_string()]);
    let moveset = recipe.moveset.as_ref().unwrap();
    assert_eq!(moveset.copy_move.len(), 1);
    assert!(moveset.copy_move[0].set.is_empty());
    assert_eq!(moveset.set.len(), 1);
}
