//! `[[shared.cell_set]]` against the real archive.

use std::{env, fs, path::PathBuf};

use moveset_tool::{
    build::{apply, build, entry_crc, BuildResult, BuildConfig, Layout},
    container::LinkData,
    recipe::Recipe,
    tables::{TYPE_ROW_SIZE, TYPES_ENTRY, TYPES_START},
};

fn vanilla(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

fn recipe(id: &str, value: u32) -> Recipe {
    Recipe::parse(&format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"hancock\"]\n\n[[shared.cell_set]]\nentry = 40\nrow = 10\nfield = 0x5e\nwidth = 2\nvalue = {value}\n"
    ))
    .unwrap()
}

fn build_one(linkdata: &LinkData, recipes: &[Recipe], layout: Layout) -> Result<BuildResult, String> {
    build(
        linkdata,
        recipes,
        &BuildConfig {
            layout,
            shared_id: "unused".to_string(),
        },
    )
}

fn shipped_edits(linkdata: &LinkData, recipe: &Recipe, layout: Layout) -> Recipe {
    let built = build_one(linkdata, std::slice::from_ref(recipe), layout).unwrap();
    let module = built
        .mods
        .iter()
        .find(|module| module.id == recipe.info.id)
        .unwrap();
    let edits = module
        .files
        .iter()
        .find(|(name, _)| name == "edits.toml")
        .unwrap_or_else(|| panic!("{layout:?}: {} ships no edits.toml", recipe.info.id))
        .1
        .clone();
    let mut shipped = Recipe::parse(std::str::from_utf8(&edits).unwrap()).unwrap();
    for entry in shipped.entries_read() {
        let crc = entry_crc(&linkdata.entry(entry).unwrap());
        shipped.vanilla.insert(entry.to_string(), crc);
    }
    shipped
}

fn shipped_entry(built: &BuildResult, id: &str, entry: usize) -> Vec<u8> {
    let module = built
        .mods
        .iter()
        .find(|module| module.id == id)
        .unwrap_or_else(|| panic!("{id} is not in the build"));
    let name = format!("entry{entry}.lua");
    let text = module
        .files
        .iter()
        .find(|(file, _)| *file == name)
        .unwrap_or_else(|| panic!("{id} ships no {name}"))
        .1
        .clone();
    let text = std::str::from_utf8(&text).unwrap();
    let hex = text
        .trim()
        .strip_prefix("return \"")
        .and_then(|rest| rest.strip_suffix('"'))
        .unwrap_or_else(|| panic!("{id}/{name} is not a hex string: {text:?}"));
    hex.as_bytes()
        .chunks(2)
        .map(|pair| u8::from_str_radix(std::str::from_utf8(pair).unwrap(), 16).unwrap())
        .collect()
}

fn differing_outside(old: &[u8], new: &[u8], cell: std::ops::Range<usize>) -> Vec<usize> {
    assert_eq!(old.len(), new.len(), "the rebuilt entry changed length");
    (0..old.len())
        .filter(|&at| !cell.contains(&at) && old[at] != new[at])
        .collect()
}

fn differing(old: &[u8], new: &[u8]) -> Vec<usize> {
    differing_outside(old, new, 0..0)
}

#[test]
fn entry_40_row_10_type_is_power_in_every_layout() {
    let test = "entry_40_row_10_type_is_power_in_every_layout";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let base = linkdata.entry(TYPES_ENTRY).unwrap();
    assert_eq!(base.len(), TYPES_START + 200 * TYPE_ROW_SIZE);
    let at = TYPES_START + 10 * TYPE_ROW_SIZE + 0x5e;
    assert_eq!(at, 0x60e, "Hancock's type is at entry 40 offset 0x60e");
    assert_eq!(&base[at..at + 2], &[2, 0], "vanilla Hancock is Technique");

    let recipe = recipe("hancock_type", 0);
    let built = build_one(&linkdata, std::slice::from_ref(&recipe), Layout::Single).unwrap();
    let single = shipped_entry(&built, "hancock_type", TYPES_ENTRY);
    assert_eq!(differing_outside(&base, &single, at..at + 2), Vec::<usize>::new());
    assert_eq!(&single[at..at + 2], &[0, 0], "the type is not Power");

    for layout in [Layout::Patch, Layout::Rows] {
        let shipped = shipped_edits(&linkdata, &recipe, layout);
        let applied = apply(&linkdata, &[shipped]);
        assert!(applied.refused.is_empty(), "{layout:?}: {:?}", applied.refused);
        assert_eq!(
            applied.entries.keys().copied().collect::<Vec<_>>(),
            vec![TYPES_ENTRY],
            "{layout:?}: only entry 40 changes"
        );
        let bytes = &applied.entries[&TYPES_ENTRY];
        assert_eq!(
            differing_outside(&base, bytes, at..at + 2),
            Vec::<usize>::new(),
            "{layout:?}: bytes outside the cell changed"
        );
        assert_eq!(&bytes[at..at + 2], &[0, 0], "{layout:?}: the type is not Power");
        assert_eq!(bytes, &single, "{layout:?}: the shipped payload differs from --single");
    }
}

#[test]
fn the_entry_40_payload_matches_the_hand_built_report() {
    let test = "the_entry_40_payload_matches_the_hand_built_report";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let base = linkdata.entry(TYPES_ENTRY).unwrap();
    let Some(path) = env::var_os("OPPW4_ENTRY40_BIN").map(PathBuf::from) else {
        eprintln!("{test}: skipped, set OPPW4_ENTRY40_BIN to run it");
        return;
    };
    let report = match fs::read(&path) {
        Ok(report) => report,
        Err(error) => {
            eprintln!("{test}: skipped, cannot read {}: {error}", path.display());
            return;
        }
    };
    assert_eq!(report.len(), base.len());
    assert_eq!(
        differing(&base, &report),
        [0x60e],
        "the report changes more than Hancock's type byte"
    );

    let recipe = recipe("hancock_type", 0);
    let built = build_one(&linkdata, std::slice::from_ref(&recipe), Layout::Single).unwrap();
    let single = shipped_entry(&built, "hancock_type", TYPES_ENTRY);
    assert_eq!(single, report, "the built entry 40 payload is not the hand-built one");
}

#[test]
fn two_recipes_writing_one_cell_with_different_values_conflict() {
    let test = "two_recipes_writing_one_cell_with_different_values_conflict";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let recipes = [recipe("a", 0), recipe("b", 2)];
    let error = build_one(&linkdata, &recipes, Layout::Rows).unwrap_err();
    for expected in ["conflict in entry 40 at byte 0x60e", "a (row 10", "b (row 10"] {
        assert!(error.contains(expected), "{expected:?} is not in {error:?}");
    }
}

#[test]
fn two_recipes_writing_one_cell_with_the_same_value_merge() {
    let test = "two_recipes_writing_one_cell_with_the_same_value_merge";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let recipes = [recipe("a", 0), recipe("b", 0)];
    let built = build_one(&linkdata, &recipes, Layout::Patch).unwrap();
    let shipped: Vec<Recipe> = built
        .mods
        .iter()
        .map(|module| {
            let mut recipe = Recipe::parse(
                std::str::from_utf8(
                    &module
                        .files
                        .iter()
                        .find(|(name, _)| name == "edits.toml")
                        .unwrap()
                        .1,
                )
                .unwrap(),
            )
            .unwrap();
            for entry in recipe.entries_read() {
                let crc = entry_crc(&linkdata.entry(entry).unwrap());
                recipe.vanilla.insert(entry.to_string(), crc);
            }
            recipe
        })
        .collect();
    assert_eq!(shipped.len(), 2);
    let applied = apply(&linkdata, &shipped);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let base = linkdata.entry(TYPES_ENTRY).unwrap();
    let bytes = applied.entries.get(&TYPES_ENTRY).expect("no entry 40 payload");
    assert_eq!(&base[0x60e..0x610], &[2, 0]);
    assert_eq!(&bytes[0x60e..0x610], &[0, 0]);
    assert_eq!(differing(&base, bytes), [0x60e]);
}

#[test]
fn a_cell_out_of_its_layout_is_refused() {
    let cases = [
        (
            "entry = 40\nrow = 200\nfield = 0x5e\nwidth = 2\nvalue = 0\n",
            "shared.cell_set entry 40 row 200 is out of range; rows are 0..199",
        ),
        (
            "entry = 40\nrow = 10\nfield = 0x8f\nwidth = 2\nvalue = 0\n",
            "shared.cell_set entry 40 field 0x8f width 2 is past the row's 0x90 bytes",
        ),
        (
            "entry = 40\nrow = 10\nfield = 0x5e\nwidth = 3\nvalue = 0\n",
            "shared.cell_set entry 40 width 3 is not 1, 2 or 4",
        ),
        (
            "entry = 40\nrow = 10\nfield = 0x5e\nwidth = 2\nvalue = 0x10000\n",
            "value 0x10000 does not fit in 2 bytes",
        ),
        (
            "entry = 68\nrow = 0\nfield = 0\nwidth = 2\nvalue = 0\n",
            "shared.cell_set entry 68 is a moveset (entries 68 to 267)",
        ),
        (
            "entry = 19\nrow = 0\nfield = 0\nwidth = 2\nvalue = 0\n",
            "shared.cell_set entry 19 is written by [[shared.skill_row_set]]",
        ),
        (
            "entry = 41\nrow = 0\nfield = 0\nwidth = 2\nvalue = 0\n",
            "shared.cell_set entry 41 is not a fixed-row table cell_set knows (entry 40)",
        ),
    ];
    for (block, expected) in cases {
        let text = format!(
            "[mod]\nid = \"a\"\nname = \"a\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"x\"]\n\n[[shared.cell_set]]\n{block}"
        );
        let error = Recipe::parse(&text).unwrap_err();
        assert!(error.contains(expected), "{expected:?} is not in {error:?}");
    }
}
