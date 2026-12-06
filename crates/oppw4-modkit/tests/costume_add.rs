//! `[[shared.costume_add]]` against the real archive.

use std::{env, path::PathBuf};

use oppw4_modkit::{
    build::{apply, build, entry_crc, BuildConfig, BuildResult, Layout},
    container::LinkData,
    recipe::Recipe,
    tables::{
        costume_count_offset, costume_list_offset, variant_field_offset, variant_flags_offset, COSTUMES_ENTRY,
    },
};

const VANILLA_ENTRY3_CRC: u32 = 0xf08e37cb;

fn vanilla(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

fn fixture() -> Recipe {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/brook_costume_add.toml");
    Recipe::load(&path).unwrap()
}

fn recipe(id: &str, blocks: &str) -> Result<Recipe, String> {
    Recipe::parse(&format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"x\"]\n\n{blocks}"
    ))
}

fn block(fields: &str) -> String {
    format!("[[shared.costume_add]]\n{fields}\n")
}

fn build_with(linkdata: &LinkData, recipes: &[Recipe], layout: Layout) -> Result<BuildResult, String> {
    build(
        linkdata,
        recipes,
        &BuildConfig {
            layout,
            shared_id: "shared_tables".to_string(),
        },
    )
}

fn file<'a>(built: &'a BuildResult, id: &str, name: &str) -> &'a [u8] {
    &built
        .mods
        .iter()
        .find(|module| module.id == id)
        .unwrap_or_else(|| panic!("{id} is not in the build"))
        .files
        .iter()
        .find(|(file, _)| file == name)
        .unwrap_or_else(|| panic!("{id} ships no {name}"))
        .1
}

fn expected_writes(base: &[u8], recipe: &Recipe) -> Vec<(usize, u8)> {
    let mut entry = base.to_vec();
    for add in &recipe.shared.costume_add {
        let slot = add.slot.unwrap();
        let at = costume_list_offset(add.actor, slot);
        entry[at..at + 2].copy_from_slice(&(add.variant as u16).to_le_bytes());
        let filled = (0..14)
            .filter(|&slot| {
                let at = costume_list_offset(add.actor, slot);
                entry[at..at + 2] != [0xff, 0xff]
            })
            .count() as u16;
        let at = costume_count_offset(add.actor);
        entry[at..at + 2].copy_from_slice(&filled.to_le_bytes());
        entry[variant_flags_offset(add.variant)] |= add.flags;
        for (_, field, value) in add.record_fields() {
            let at = variant_field_offset(add.variant, field);
            entry[at..at + 2].copy_from_slice(&value.to_le_bytes());
        }
    }
    (0..base.len())
        .filter(|&at| base[at] != entry[at])
        .map(|at| (at, entry[at]))
        .collect()
}

#[test]
fn brook_fixture_changes_exactly_the_bytes_its_blocks_imply() {
    let test = "brook_fixture_changes_exactly_the_bytes_its_blocks_imply";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let base = linkdata.entry(COSTUMES_ENTRY).unwrap();
    assert_eq!(base.len(), 96_260);
    assert_eq!(entry_crc(&base), VANILLA_ENTRY3_CRC);
    assert_eq!(&base[0xfc4..0xfcc], &[0x9c, 0x01, 0xff, 0xff, 0xff, 0xff, 0xff, 0xff]);
    assert_eq!(&base[0xfe4..0xfe6], &[0x01, 0x00]);
    assert_eq!(base[0xdf28], 0x01);

    let recipe = fixture();
    let expected = expected_writes(&base, &recipe);
    assert_eq!(
        expected,
        vec![
            (0xfc6, 0x1d),
            (0xfc7, 0x00),
            (0xfc8, 0x1d),
            (0xfc9, 0x00),
            (0xfca, 0x9c),
            (0xfcb, 0x01),
            (0xfe4, 0x04),
            (0xdf16, 0x08),
            (0xdf17, 0x00),
            (0xdf1a, 0x08),
            (0xdf1b, 0x00),
            (0xdf1c, 0x08),
            (0xdf1d, 0x00),
            (0xdf28, 0x05),
        ],
        "the recipe's own arithmetic"
    );

    let built = build_with(&linkdata, std::slice::from_ref(&recipe), Layout::Patch).unwrap();
    for line in [
        "brook_costume_add: entry 3 actor 59 variant 29 slot 1 flags 0x05 count 2 rec02 8 preview 8 rec08 8",
        "brook_costume_add: entry 3 actor 59 variant 29 slot 2 flags 0x05 count 3, already at slot 1",
        "brook_costume_add: entry 3 actor 59 variant 412 slot 3 flags 0x05 count 4, already at slot 0",
    ] {
        assert!(built.report.iter().any(|report| report == line), "{line:?} is not in {:?}", built.report);
    }
    let edits = std::str::from_utf8(file(&built, "brook_costume_add", "edits.toml")).unwrap();
    assert!(edits.contains("[vanilla]\n3 = 0xf08e37cb\n"), "{edits}");
    let shipped = Recipe::parse(edits).unwrap();
    assert_eq!(shipped.vanilla_crc(COSTUMES_ENTRY), Some(VANILLA_ENTRY3_CRC));
    assert_eq!(shipped.entries_written().into_iter().collect::<Vec<_>>(), vec![COSTUMES_ENTRY]);

    let applied = apply(&linkdata, &[shipped]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, vec!["brook_costume_add".to_string()]);
    assert_eq!(applied.entries.keys().copied().collect::<Vec<_>>(), vec![COSTUMES_ENTRY]);
    let served = &applied.entries[&COSTUMES_ENTRY];
    assert_eq!(served.len(), base.len());
    let changed: Vec<(usize, u8)> = (0..base.len())
        .filter(|&at| base[at] != served[at])
        .map(|at| (at, served[at]))
        .collect();
    assert_eq!(changed, expected);
    let grants: Vec<(u16, usize)> = applied.costumes.iter().map(|grant| (grant.category, grant.slot)).collect();
    assert_eq!(grants, vec![(59, 1), (59, 2), (59, 3)]);

    let single = build_with(&linkdata, std::slice::from_ref(&recipe), Layout::Single).unwrap();
    let text = std::str::from_utf8(file(&single, "brook_costume_add", "entry3.lua")).unwrap();
    let hex = text.trim().strip_prefix("return \"").and_then(|rest| rest.strip_suffix('"')).unwrap();
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect();
    assert_eq!(&bytes, served, "--single ships another entry 3 than --patch applies");
}

#[test]
fn the_default_layout_refuses_costume_add() {
    let test = "the_default_layout_refuses_costume_add";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let error = build_with(&linkdata, &[fixture()], Layout::Rows).unwrap_err();
    assert!(error.contains("is not built as [[row]] patches"), "{error}");
}

#[test]
fn parse_refusals() {
    let cases = [
        ("actor = 59\nvariant = 0x2c0\nslot = 1", "variant 704 is out of range; variants are 0..703"),
        ("actor = 59\nvariant = 29\nslot = 14", "slot 14 is past the list's 14 positions"),
        ("actor = 59\nvariant = 29\nslot = 4", "slot 4: the costume menu shows slots 0 to 3 only"),
        ("actor = 59\nvariant = 29\nslot = 1\nflags = 0x01", "flags 0x01 needs bits 0 and 2"),
        ("actor = 59\nvariant = 29\nslot = 1\nflags = 0x04", "flags 0x04 needs bits 0 and 2"),
        ("actor = 0x2d9\nvariant = 29", "actor 729 is out of range"),
        (
            "actor = 59\ncharacter = \"Brook\"\nvariant = 29",
            "character \"Brook\" is not in the character map",
        ),
        (
            "actor = 59\ncharacter = \"Sanji (New World)\"\nvariant = 29",
            "character \"Sanji (New World)\" is actor 55",
        ),
    ];
    for (fields, expected) in cases {
        let error = recipe("a", &block(fields)).unwrap_err();
        assert!(error.contains(expected), "{expected:?} is not in {error:?}");
    }
    let twice = format!(
        "{}{}",
        block("actor = 59\nvariant = 29\nslot = 1"),
        block("actor = 59\nvariant = 412\nslot = 1")
    );
    let error = recipe("a", &twice).unwrap_err();
    assert!(error.contains("actor 59 slot 1 is named twice"), "{error}");
    let fine = recipe("a", &block("actor = 59\ncharacter = \"Brook (New World)\"\nvariant = 29")).unwrap();
    assert_eq!(fine.shared.costume_add[0].flags, 0x05);
    assert_eq!(fine.entries_read().into_iter().collect::<Vec<_>>(), vec![COSTUMES_ENTRY]);
}

#[test]
fn archive_refusals() {
    let test = "archive_refusals";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let cases = [
        ("actor = 59\nvariant = 412", "already lists variant 412 at slot 0; a second copy needs an explicit slot"),
        ("actor = 59\nvariant = 29\nslot = 0", "slot 0 already holds variant 412"),
        ("actor = 0\nvariant = 29", "the first empty slot is 7, and the costume menu shows slots 0 to 3 only"),
        ("actor = 500\nvariant = 29\nslot = 1", "its count 16 is more than its 14 filled list positions"),
        ("actor = 21\nvariant = 29\nslot = 0", "its category 65535 is above 0x67"),
    ];
    for (fields, expected) in cases {
        let error = build_with(&linkdata, &[recipe("a", &block(fields)).unwrap()], Layout::Patch).unwrap_err();
        assert!(error.contains(expected), "{expected:?} is not in {error:?}");
    }
}

#[test]
fn two_recipes_disagreeing_on_one_flag_byte_conflict() {
    let test = "two_recipes_disagreeing_on_one_flag_byte_conflict";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let recipes = [
        recipe("a", &block("actor = 59\nvariant = 29\nslot = 1")).unwrap(),
        recipe("b", &block("actor = 8\nvariant = 29\nslot = 1\nflags = 0x07")).unwrap(),
    ];
    let error = build_with(&linkdata, &recipes, Layout::Patch).unwrap_err();
    for expected in ["conflict in entry 3 at byte 0xdf28", "a (variant 29 flags = 0x05)", "b (variant 29 flags = 0x07)"] {
        assert!(error.contains(expected), "{expected:?} is not in {error:?}");
    }
}

#[test]
fn two_recipes_writing_the_same_costume_merge_and_a_switched_off_row_warns() {
    let test = "two_recipes_writing_the_same_costume_merge_and_a_switched_off_row_warns";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let same = block("actor = 59\nvariant = 29\nslot = 1");
    let recipes = [recipe("a", &same).unwrap(), recipe("b", &same).unwrap()];
    build_with(&linkdata, &recipes, Layout::Patch).unwrap();

    let built = build_with(
        &linkdata,
        &[recipe("a", &block("actor = 8\nvariant = 412\nslot = 1")).unwrap()],
        Layout::Patch,
    )
    .unwrap();
    assert!(
        built.report.iter().any(|line| line.starts_with("warning: a: entry 3 actor 8 is skipped by the costume prompt (row +0x3c 1, category 8 flags 0x8000)")),
        "{:?}",
        built.report
    );
    let built = build_with(&linkdata, &[fixture()], Layout::Patch).unwrap();
    assert!(!built.report.iter().any(|line| line.starts_with("warning:")), "{:?}", built.report);
}

#[test]
fn two_recipes_adding_to_one_actor_differently_conflict() {
    let test = "two_recipes_adding_to_one_actor_differently_conflict";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let recipes = [
        recipe("a", &block("actor = 59\nvariant = 29\nslot = 1")).unwrap(),
        recipe("b", &block("actor = 59\nvariant = 29\nslot = 2")).unwrap(),
    ];
    let error = build_with(&linkdata, &recipes, Layout::Patch).unwrap_err();
    assert!(
        error.contains("conflict in entry 3 actor 59: a and b leave its costume list different"),
        "{error}"
    );
}

#[test]
fn at_load_a_different_costume_list_switches_off_the_later_mod_only() {
    let test = "at_load_a_different_costume_list_switches_off_the_later_mod_only";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let pin = |mut recipe: Recipe| {
        for entry in recipe.entries_read() {
            recipe.vanilla.insert(entry.to_string(), entry_crc(&linkdata.entry(entry).unwrap()));
        }
        recipe
    };
    let a = pin(recipe("a", &block("actor = 59\nvariant = 29\nslot = 1")).unwrap());
    let b = pin(recipe("b", &block("actor = 59\nvariant = 29\nslot = 2")).unwrap());
    let applied = apply(&linkdata, &[b, a.clone()]);
    assert_eq!(applied.applied, vec!["a"]);
    assert_eq!(applied.refused.len(), 1);
    assert_eq!(applied.refused[0].0, "b");
    assert!(
        applied.refused[0].1.contains("conflict in entry 3 actor 59: a and b leave its costume list different"),
        "{:?}",
        applied.refused
    );
    let alone = apply(&linkdata, &[a]);
    assert!(applied.entries[&COSTUMES_ENTRY] == alone.entries[&COSTUMES_ENTRY]);
}

#[test]
fn the_shared_mod_ships_the_same_entry_3() {
    let test = "the_shared_mod_ships_the_same_entry_3";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let recipe = fixture();
    let single = build_with(&linkdata, std::slice::from_ref(&recipe), Layout::Single).unwrap();
    let split = build_with(&linkdata, std::slice::from_ref(&recipe), Layout::Split).unwrap();
    assert_eq!(
        file(&split, "shared_tables", "entry3.lua"),
        file(&single, "brook_costume_add", "entry3.lua")
    );
}

#[test]
fn record_fields_conflict_like_flags() {
    let test = "record_fields_conflict_like_flags";
    let Some(linkdata) = vanilla(test) else {
        return;
    };
    let twice = format!(
        "{}{}",
        block("actor = 59\nvariant = 29\nslot = 1\npreview = 8"),
        block("actor = 59\nvariant = 29\nslot = 2\npreview = 9")
    );
    let error = build_with(&linkdata, &[recipe("a", &twice).unwrap()], Layout::Patch).unwrap_err();
    assert!(error.contains("variant 29 preview is set to 8 and to 9"), "{error}");
    let recipes = [
        recipe("a", &block("actor = 59\nvariant = 29\nslot = 1\nrec02 = 8")).unwrap(),
        recipe("b", &block("actor = 8\nvariant = 29\nslot = 1\nrec02 = 9")).unwrap(),
    ];
    let error = build_with(&linkdata, &recipes, Layout::Patch).unwrap_err();
    for expected in ["conflict in entry 3 at byte 0xdf16", "a (variant 29 rec02 = 8)", "b (variant 29 rec02 = 9)"] {
        assert!(error.contains(expected), "{expected:?} is not in {error:?}");
    }
    let error = recipe("a", &block("actor = 59\nvariant = 29\nrec04 = 0x10000")).unwrap_err();
    assert!(error.contains("rec04"), "{error}");
}
