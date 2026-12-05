//! Entry 54 `slot_add` and entry 52 `add`: a part name with its slot, and a mask row that draws it.
//! Needs OPPW4_LINKDATA_A, a vanilla LINKDATA_A.BIN; without it each test prints why it was skipped and passes.

use std::{env, path::PathBuf};

use oppw4_modkit::{build::apply, container::LinkData, recipe::Recipe, rows::hash31};

const EDITS: &str = r#"
[mod]
id = "part_visibility"
name = "part visibility"
creator = "test"

[[row]]
table = 54
op = "slot_add"
key = { block = 10 }
name = "P_Leg_Haki"

[[row]]
table = 52
op = "add"
key = { w0 = 10, w1 = 32 }
copy_of = { table = 52, key = { w0 = 10, w1 = 0 } }
set = { w1 = 32, w2 = 0x44f }
"#;

fn linkdata_or_skip(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

fn u32_at(bytes: &[u8], at: usize) -> u32 {
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

fn refusal(linkdata: &LinkData, text: &str) -> String {
    let applied = apply(linkdata, &[Recipe::parse(text).unwrap()]);
    applied.refused.first().map(|(_, reason)| reason.clone()).unwrap_or_default()
}

#[test]
fn hash31_matches_the_reader() {
    assert_eq!(hash31(b"P_Leg_Haki"), 0xe8a8acb7);
}

#[test]
fn slot_and_mask_row_apply_and_read_back() {
    let Some(linkdata) = linkdata_or_skip("part visibility") else {
        return;
    };
    let applied = apply(&linkdata, &[Recipe::parse(EDITS).unwrap()]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let lines = &applied.written["part_visibility"];
    assert!(lines.iter().any(|l| l.contains("read back key {block=10}: 11 slots, part \"P_Leg_Haki\" at slot 10")), "{lines:?}");
    assert!(lines.iter().any(|l| l.contains("read back model 10: 67 rows sorted by id, id 32 set=0x000000000000044f")), "{lines:?}");

    let e54 = &applied.entries[&54];
    let vanilla54 = linkdata.entry(54).unwrap();
    assert_eq!(u32_at(e54, 0), u32_at(&vanilla54, 0));
    let record = u32_at(e54, 4 + 4 * 10) as usize;
    assert_eq!(u32_at(e54, record + 0x10), 11);
    assert_eq!(u32_at(e54, record + 0x20 + 4 * 10), 10);
    let next = u32_at(e54, 4 + 4 * 11) as usize;
    assert_eq!(&e54[next..], &vanilla54[u32_at(&vanilla54, 4 + 4 * 11) as usize..], "records after 10 moved but unchanged");

    let e52 = &applied.entries[&52];
    let rows: Vec<(u32, u32)> = (0..u32_at(e52, 0) as usize).map(|i| (u32_at(e52, 0x10 + 32 * i), u32_at(e52, 0x14 + 32 * i))).collect();
    assert!(rows.windows(2).all(|pair| pair[0] < pair[1]), "entry 52 not sorted by (model, id)");
    let at = rows.iter().position(|row| *row == (10, 32)).unwrap();
    assert_eq!((rows[at - 1], rows[at + 1]), ((10, 31), (10, 50)));
}

#[test]
fn bad_slot_and_mask_edits_are_refused() {
    let Some(linkdata) = linkdata_or_skip("part visibility refusals") else {
        return;
    };
    let cases = [
        (EDITS.replace("name = \"P_Leg_Haki\"", "name = \"P_Heart\""), "already has part \"P_Heart\""),
        (EDITS.replace("name = \"P_Leg_Haki\"", "name = \"P_Leg_Haki\"\nindex = 3"), "slot 3 is already used"),
        (EDITS.replace("name = \"P_Leg_Haki\"", "name = \"P_Leg_Haki\"\nindex = 64"), "past the 64-bit mask"),
        (EDITS.replace("block = 10", "block = 9999"), "the base has 848 blocks"),
        (EDITS.replace("w1 = 32", "w1 = 31"), "the base already has this key"),
        (EDITS.replace("w2 = 0x44f", "w2 = 0x84f"), "bit 11, which model 10's entry-54 record has no slot for"),
        (EDITS.replace("w0 = 10, w1 = 32 }\ncopy_of", "w0 = 9999, w1 = 32 }\ncopy_of").replace("set = { w1 = 32", "set = { w0 = 9999, w1 = 32"), "model 9999 has no entry-54 record"),
    ];
    for (text, want) in cases {
        let reason = refusal(&linkdata, &text);
        eprintln!("{want}: {reason}");
        assert!(reason.contains(want), "want {want:?}, got {reason:?}");
    }
}
