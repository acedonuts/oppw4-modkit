use std::{env, path::PathBuf};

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

fn linkdata(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

#[test]
fn luffy_refuses_a_recipe_that_puts_another_row_into_scythe() {
    let Some(linkdata) = linkdata("conflict") else {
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
