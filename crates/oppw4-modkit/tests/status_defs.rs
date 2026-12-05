//! Entry 56 (status definitions) row patches against the real archive: a replace of one threshold float and an
//! add that copies a row to the end.

use std::{env, path::PathBuf};

use oppw4_modkit::{build::{apply, entry_crc}, container::LinkData, recipe::Recipe, rows};

const HEADER: usize = 16;
const ROW: usize = 48;

fn vanilla(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

fn word(bytes: &[u8], offset: usize) -> u32 {
    u32::from_le_bytes(bytes[offset..offset + 4].try_into().unwrap())
}

#[test]
fn row_10_threshold_set_and_copied_to_row_24() {
    let Some(linkdata) = vanilla("status_defs") else { return };
    let base = linkdata.entry(56).unwrap();
    assert_eq!(rows::round_trip(56, &base).unwrap(), base, "parse and write with no edits changed the bytes");
    assert_eq!(word(&base, 0), 24);
    assert_eq!(base.len(), HEADER + 24 * ROW);
    let crc = entry_crc(&base);

    let recipe = Recipe::parse(&format!(
        r#"[mod]
id = "status_defs"
name = "status_defs"
creator = "test"

[vanilla]
56 = 0x{crc:08x}

[[row]]
table = 56
op = "replace"
key = {{ w0 = 10 }}
was = {{ w8 = 0x40400000 }}
set = {{ w8 = 0x40c00000 }}

[[row]]
table = 56
op = "add"
key = {{ w0 = 24 }}
copy_of = {{ table = 56, key = {{ w0 = 10 }} }}
set = {{ w0 = 24, w9 = 0x41000000 }}
"#
    ))
    .unwrap();
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let out = &applied.entries[&56];

    assert_eq!(out.len(), HEADER + 25 * ROW);
    assert_eq!(word(out, 0), 25, "header row count");
    assert_eq!(out[4..HEADER], base[4..HEADER]);

    let row10 = HEADER + 10 * ROW;
    assert_eq!(word(out, row10 + 0x20), 0x40c0_0000, "row 10 threshold 1");
    let mut expect10 = base[row10..row10 + ROW].to_vec();
    expect10[0x20..0x24].copy_from_slice(&0x40c0_0000u32.to_le_bytes());
    assert_eq!(out[row10..row10 + ROW], expect10[..]);

    let mut rest = out.to_vec();
    rest[row10..row10 + ROW].copy_from_slice(&base[row10..row10 + ROW]);
    assert_eq!(rest[HEADER..HEADER + 24 * ROW], base[HEADER..], "rows other than 10 unchanged");

    let row24 = HEADER + 24 * ROW;
    let copy = &out[row24..row24 + ROW];
    assert_eq!(word(copy, 0), 24);
    assert_eq!(word(copy, 0x24), 0x4100_0000);
    let mut expect24 = base[row10..row10 + ROW].to_vec();
    expect24[0..4].copy_from_slice(&24u32.to_le_bytes());
    expect24[0x24..0x28].copy_from_slice(&0x4100_0000u32.to_le_bytes());
    assert_eq!(copy, &expect24[..], "row 24 is vanilla row 10 with w0 and w9 set (the copy is of the base row)");

    assert_eq!(rows::round_trip(56, out).unwrap(), *out, "the patched entry round-trips");
}
