//! `[[shared.script_block]]` and `[[shared.script_set]]`: stage-script entries 2426 to 2625.
//!
//! The archive tests need OPPW4_LINKDATA_A, a vanilla LINKDATA_A.BIN; without it they print why
//! they were skipped and pass.

use std::{env, fs, path::PathBuf};

use oppw4_modkit::{
    build::{apply, build, entry_crc, BuildConfig, Layout},
    container::LinkData,
    recipe::Recipe,
    stage_script::{self, Script, ScriptRecord, SCRIPT_ENTRIES},
};

const HEAD: &str = "[mod]\nid = \"script\"\nname = \"Script\"\ncreator = \"test\"\n\n";

const ON: &str = "[[setting]]\nname = \"on\"\nlabel = \"On\"\ndefault = false\n\n";

const START: &str = "ff00000000000000000000000000000000000000000000000000000000000000";

fn recipe(body: &str) -> Result<Recipe, String> {
    Recipe::parse(&format!("{HEAD}{body}"))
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

fn pinned(linkdata: &LinkData, mut recipe: Recipe, entries: &[usize]) -> Recipe {
    for &entry in entries {
        recipe.vanilla.insert(entry.to_string(), entry_crc(&linkdata.entry(entry).unwrap()));
    }
    recipe
}

fn fixture(path: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/stage_script").join(path)
}

fn section(data: &[u8], index: usize) -> &[u8] {
    let at = 4 + index * 8;
    let off = u32::from_le_bytes(data[at..at + 4].try_into().unwrap()) as usize;
    let size = u32::from_le_bytes(data[at + 4..at + 8].try_into().unwrap()) as usize;
    &data[off..off + size]
}

fn record_hex(bytes: &[u8]) -> String {
    bytes.iter().map(|byte| format!("{byte:02x}")).collect()
}

#[test]
fn every_script_entry_decodes_and_encodes_byte_identical() {
    let Some(linkdata) = vanilla("every_script_entry_decodes_and_encodes_byte_identical") else {
        return;
    };
    assert_eq!(SCRIPT_ENTRIES.count(), 200);
    for entry in SCRIPT_ENTRIES {
        let bytes = linkdata.entry(entry).unwrap();
        let script = stage_script::decode(&bytes).unwrap_or_else(|error| panic!("entry {entry}: {error}"));
        assert_eq!(stage_script::encode(&script), bytes, "entry {entry}");
    }
}

#[test]
fn an_appended_block_goes_after_the_vanilla_blocks() {
    let Some(linkdata) = vanilla("an_appended_block_goes_after_the_vanilla_blocks") else {
        return;
    };
    let text = format!(
        "{HEAD}[[shared.script_block]]\nentry = 2507\nparent = 7\nkey = 999\nflags = [0x01, 0x02]\n\
conditions = [\"{START}\"]\neffects = [\"410007000500{}\", \"410008000300{}\"]\n",
        "00".repeat(26),
        "00".repeat(26)
    );
    let recipe = pinned(&linkdata, Recipe::parse(&text).unwrap(), &[2507]);
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let base = linkdata.entry(2507).unwrap();
    let vanilla = stage_script::decode(&base).unwrap();
    let out = &applied.entries[&2507];
    let script = stage_script::decode(out).unwrap();
    assert_eq!(script.blocks.len(), vanilla.blocks.len() + 1);
    assert_eq!(script.blocks[..vanilla.blocks.len()], vanilla.blocks[..]);
    let added = script.blocks.last().unwrap();
    assert_eq!((added.parent, added.key, added.flags), (7, 999, [0x01, 0x02]));
    assert_eq!(record_hex(&added.conditions[0]), START);
    assert_eq!(record_hex(&added.effects[0]), format!("410007000500{}", "00".repeat(26)));
    assert_eq!(record_hex(&added.effects[1]), format!("410008000300{}", "00".repeat(26)));
    for index in 0..5 {
        assert_eq!(section(out, index), section(&base, index), "section {index}");
    }
}

#[test]
fn a_set_changes_one_field_of_one_vanilla_record() {
    let Some(linkdata) = vanilla("a_set_changes_one_field_of_one_vanilla_record") else {
        return;
    };
    let text = "[[shared.script_set]]\nentry = 2547\nblock = 4\nrecord = \"effect\"\nindex = 2\noffset = 4\nwidth = 2\nfrom = 3\nvalue = 5\n";
    let recipe = pinned(&linkdata, recipe(text).unwrap(), &[2547]);
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let base = linkdata.entry(2547).unwrap();
    let mut want: Script = stage_script::decode(&base).unwrap();
    assert_eq!(want.blocks[4].effects[2][4..6], [3, 0]);
    want.blocks[4].effects[2][4..6].copy_from_slice(&[5, 0]);
    let got = stage_script::decode(&applied.entries[&2547]).unwrap();
    assert_eq!(got, want);
}

#[test]
fn a_set_is_refused_when_the_vanilla_field_differs() {
    let Some(linkdata) = vanilla("a_set_is_refused_when_the_vanilla_field_differs") else {
        return;
    };
    let text = "[[shared.script_set]]\nentry = 2547\nblock = 4\nrecord = \"effect\"\nindex = 2\noffset = 4\nwidth = 2\nfrom = 0\nvalue = 5\n";
    let recipe = pinned(&linkdata, recipe(text).unwrap(), &[2547]);
    let applied = apply(&linkdata, &[recipe]);
    assert_eq!(applied.refused.len(), 1, "{:?}", applied.refused);
    let reason = &applied.refused[0].1;
    assert!(reason.contains("shared.script_set entry 2547 block 4 effect 2"), "{reason}");
    assert!(reason.contains("the vanilla value is 0x3, from is 0x0"), "{reason}");
    assert!(!applied.entries.contains_key(&2547));
}

#[test]
fn two_recipes_setting_one_byte_to_different_values_conflict() {
    let Some(linkdata) = vanilla("two_recipes_setting_one_byte_to_different_values_conflict") else {
        return;
    };
    let set = |id: &str, value: u32| {
        format!(
            "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[[shared.script_set]]\nentry = 2547\nblock = 4\n\
record = \"effect\"\nindex = 2\noffset = 4\nwidth = 2\nfrom = 3\nvalue = {value}\n"
        )
    };
    let first = Recipe::parse(&set("first", 5)).unwrap();
    let second = Recipe::parse(&set("second", 6)).unwrap();
    let error = build(
        &linkdata,
        &[first, second],
        &BuildConfig { layout: Layout::Patch, shared_id: "unused".to_string() },
    )
    .err()
    .unwrap();
    assert!(error.contains("conflict in entry 2547 block 4 effect 2 offset 4"), "{error}");
    assert!(error.contains("first (") && error.contains("second ("), "{error}");
}

#[test]
fn two_recipes_setting_one_byte_to_the_same_value_merge() {
    let Some(linkdata) = vanilla("two_recipes_setting_one_byte_to_the_same_value_merge") else {
        return;
    };
    let set = |id: &str| {
        format!(
            "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[[shared.script_set]]\nentry = 2547\nblock = 4\n\
record = \"effect\"\nindex = 2\noffset = 4\nwidth = 2\nfrom = 3\nvalue = 5\n"
        )
    };
    let recipes = [Recipe::parse(&set("first")).unwrap(), Recipe::parse(&set("second")).unwrap()];
    let built = build(&linkdata, &recipes, &BuildConfig { layout: Layout::Patch, shared_id: "unused".to_string() });
    assert!(built.is_ok(), "{:?}", built.err());
}

#[test]
fn a_block_whose_when_is_false_writes_nothing() {
    let Some(linkdata) = vanilla("a_block_whose_when_is_false_writes_nothing") else {
        return;
    };
    let base = linkdata.entry(2507).unwrap();
    let block = format!("[[shared.script_block]]\nentry = 2507\nparent = 0\nkey = 999\nflags = [0, 0]\neffects = []\n");
    let fixed = recipe(&format!("{block}when = false\n")).unwrap();
    let applied = apply(&linkdata, &[pinned(&linkdata, fixed, &[2507])]);
    assert!(applied.entries.get(&2507).map_or(true, |bytes| *bytes == base));

    let mut setting = recipe(&format!("{ON}{block}when = {{ setting = \"on\", is = true }}\n")).unwrap();
    assert_eq!(setting.switch_off().len(), 1);
    assert!(setting.shared.script_block.is_empty());
    let applied = apply(&linkdata, &[pinned(&linkdata, setting, &[2507])]);
    assert!(applied.entries.get(&2507).map_or(true, |bytes| *bytes == base));
}

#[test]
fn bad_script_edits_are_refused_naming_the_block() {
    let block = |entry: &str, record: &str| {
        format!("[[shared.script_block]]\nentry = {entry}\nparent = 0\nkey = 9\nflags = [0, 0]\neffects = [\"{record}\"]\n")
    };
    let outside = recipe(&block("2700", &"00".repeat(32))).unwrap_err();
    assert!(outside.contains("shared.script_block key 9: entry 2700 is outside 2426..2625"), "{outside}");
    let short = recipe(&block("2507", "4100")).unwrap_err();
    assert!(short.contains("shared.script_block key 9") && short.contains("is not 64 hex digits"), "{short}");
    let gap = recipe(&block("2507", &"zz".repeat(32))).unwrap_err();
    assert!(gap.contains("is not 64 hex digits"), "{gap}");
    let many = format!(
        "[[shared.script_block]]\nentry = 2507\nparent = 0\nkey = 9\nflags = [0, 0]\neffects = [{}]\n",
        vec![format!("\"{}\"", "00".repeat(32)); 256].join(", ")
    );
    assert!(recipe(&many).unwrap_err().contains("has 256 records"));
    let offset = recipe("[[shared.script_set]]\nentry = 2547\nblock = 4\nrecord = \"effect\"\nindex = 2\noffset = 1\nwidth = 2\nfrom = 0\nvalue = 0\n").unwrap_err();
    assert!(offset.contains("offset 1 is out of range"), "{offset}");
    let width = recipe("[[shared.script_set]]\nentry = 2547\nblock = 4\nrecord = \"effect\"\nindex = 2\noffset = 4\nwidth = 3\nfrom = 0\nvalue = 0\n").unwrap_err();
    assert!(width.contains("width 3 must be 1, 2 or 4"), "{width}");
    let past = recipe("[[shared.script_set]]\nentry = 2547\nblock = 4\nrecord = \"effect\"\nindex = 2\noffset = 31\nwidth = 2\nfrom = 0\nvalue = 0\n").unwrap_err();
    assert!(past.contains("runs past the 32-byte record"), "{past}");
    let Some(linkdata) = vanilla("bad_script_edits_are_refused_naming_the_block") else {
        return;
    };
    let bad_block = recipe("[[shared.script_set]]\nentry = 2547\nblock = 999\nrecord = \"effect\"\nindex = 0\noffset = 4\nwidth = 2\nfrom = 0\nvalue = 0\n").unwrap();
    let applied = apply(&linkdata, &[pinned(&linkdata, bad_block, &[2547])]);
    assert!(applied.refused[0].1.contains("block 999 is out of range; the vanilla entry has"), "{:?}", applied.refused);
    let bad_index = recipe("[[shared.script_set]]\nentry = 2547\nblock = 4\nrecord = \"condition\"\nindex = 999\noffset = 4\nwidth = 2\nfrom = 0\nvalue = 0\n").unwrap();
    let applied = apply(&linkdata, &[pinned(&linkdata, bad_index, &[2547])]);
    assert!(applied.refused[0].1.contains("index 999 is out of range"), "{:?}", applied.refused);
}

#[test]
fn hyper_level_5_reproduces_the_reference_entries_byte_for_byte() {
    let Some(linkdata) = vanilla("hyper_level_5_reproduces_the_reference_entries_byte_for_byte") else {
        return;
    };
    let text = fs::read_to_string(fixture("hyper_l5.toml")).unwrap();
    let built = build(
        &linkdata,
        &[Recipe::parse(&text).unwrap()],
        &BuildConfig { layout: Layout::Patch, shared_id: "unused".to_string() },
    )
    .unwrap();
    let edits = built.mods[0].files.iter().find(|(name, _)| name == "edits.toml").unwrap().1.clone();
    let mut recipe = Recipe::parse(&String::from_utf8(edits).unwrap()).unwrap();
    recipe.switch_off();
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    for (entry, len, crc) in [(2507, 37564, 0x8a41a658), (2547, 148908, 0x2670cbc7)] {
        let got = &applied.entries[&entry];
        assert_eq!((got.len(), entry_crc(got)), (len, crc), "entry {entry}");
    }
}
