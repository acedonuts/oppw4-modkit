//! Two blocks may set one row word to different values only when their `when`s can never both hold.
//!
//! The archive test needs OPPW4_LINKDATA_A, a vanilla LINKDATA_A.BIN; without it it prints why it was
//! skipped and passes.

use std::{env, path::PathBuf};

use oppw4_modkit::{
    container::LinkData,
    recipe::{Recipe, When},
    rows::{apply_merged, RowMod},
};

const HEAD: &str = "[mod]\nid = \"levels\"\nname = \"Levels\"\ncreator = \"test\"\n\n\
[[setting]]\nname = \"level\"\ndefault = 3\nmin = 1\nmax = 3\n\n\
[[setting]]\nname = \"rise\"\ndefault = true\n\n\
[[setting]]\nname = \"other\"\ndefault = true\n\n";

fn row(when: &str, value: u32) -> String {
    format!(
        "[[row]]\ntable = 20\nop = \"replace\"\nkey = {{ part = \"missions\", row = 40 }}\nwas = {{ w0 = 1250 }}\nset = {{ w0 = {value} }}\nwhen = {when}\n\n"
    )
}

fn when(text: &str) -> When {
    #[derive(serde::Deserialize)]
    struct Holder {
        when: When,
    }
    toml::from_str::<Holder>(&format!("when = {text}")).unwrap().when
}

fn excludes(a: &str, b: &str) -> bool {
    When::excludes(Some(&when(a)), Some(&when(b)))
}

#[test]
fn disjoint_ranges_and_opposite_switches_exclude() {
    let one = r#"[{ setting = "level", at_least = 1 }, { setting = "level", at_most = 1 }]"#;
    let two = r#"[{ setting = "level", at_least = 2 }, { setting = "level", at_most = 2 }]"#;
    assert!(excludes(one, two));
    assert!(excludes(r#"{ setting = "level", below = 2 }"#, r#"{ setting = "level", at_least = 2 }"#));
    assert!(excludes(r#"{ setting = "level", at_most = 2 }"#, r#"{ setting = "level", above = 2 }"#));
    assert!(excludes(r#"{ setting = "rise" }"#, r#"{ setting = "rise", is = false }"#));
    assert!(excludes("false", r#"{ setting = "rise" }"#));
}

#[test]
fn overlapping_or_unrelated_conditions_do_not_exclude() {
    assert!(!excludes(r#"{ setting = "level", at_most = 2 }"#, r#"{ setting = "level", at_least = 2 }"#));
    assert!(!excludes(r#"{ setting = "rise" }"#, r#"{ setting = "other", is = false }"#));
    assert!(!excludes(r#"{ setting = "rise" }"#, r#"{ setting = "rise", is = true }"#));
    assert!(!excludes("true", r#"{ setting = "rise" }"#));
    assert!(!When::excludes(None, Some(&when(r#"{ setting = "rise" }"#))));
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

fn refusal(linkdata: &LinkData, body: &str) -> Option<String> {
    let recipe = Recipe::parse(&format!("{HEAD}{body}")).unwrap();
    let module = RowMod { id: &recipe.info.id, rows: &recipe.row, needs: &recipe.need };
    apply_merged(linkdata, &[module]).refused.first().map(|(_, reason)| reason.clone())
}

#[test]
fn one_word_takes_a_value_per_exclusive_block() {
    let Some(linkdata) = linkdata("one_word_takes_a_value_per_exclusive_block") else { return };
    let one = r#"[{ setting = "level", at_least = 1 }, { setting = "level", at_most = 1 }]"#;
    let two = r#"[{ setting = "level", at_least = 2 }, { setting = "level", at_most = 2 }]"#;
    assert_eq!(refusal(&linkdata, &format!("{}{}", row(one, 1251), row(two, 1252))), None);
    let clash = refusal(&linkdata, &format!("{}{}", row(r#"{ setting = "level", at_most = 2 }"#, 1251), row(two, 1252)));
    assert!(clash.is_some_and(|reason| reason.contains("set twice in this mod")));
}
