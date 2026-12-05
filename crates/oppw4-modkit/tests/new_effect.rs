//! A new effect resource: one entry-32 name, one entry-3359 row and one entry-3360 row, on the real archive.

use std::{env, path::PathBuf};

use oppw4_modkit::{build::apply, container::LinkData, recipe::Recipe};

const NAME: &str = "CE1Effect［0110_HNC_H1_ARROW］";

fn vanilla(test: &str) -> Option<LinkData> {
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

fn recipe(index: u32) -> Recipe {
    Recipe::parse(&format!(
        r#"[mod]
id = "new_effect"
name = "new effect"
creator = "test"

[[row]]
table = 32
op = "name_add"
key = {{ block = 2 }}
index = 0x{index:x}
name = "{NAME}"

[[row]]
table = 3359
op = "add"
key = {{ row = 0x91e }}
row = [0x91e, 0x97485e9b, 0x18c041, 0x0]

[[row]]
table = 3360
op = "add"
key = {{ row = 0x5f22 }}
row = [0xffff091e, 0x0, 0x3f800000, 0x0, 0x0, 0x0, 0x0, 0x0, 0x0, 0x3f800000, 0x3f800000, 0x3f800000, 0xbf800000, 0xbf800000, 0xbf800000, 0x0]
"#
    ))
    .unwrap()
}

/// The names of one block of entry 32.
fn names(entry: &[u8], block: usize) -> Vec<Vec<u8>> {
    let base = u32_at(entry, 4 + 4 * block) as usize;
    let n = u32_at(entry, base) as usize;
    (0..n)
        .map(|i| {
            let offset = u32_at(entry, base + 4 + 8 * i) as usize;
            let length = u32_at(entry, base + 8 + 8 * i) as usize;
            entry[base + offset..base + offset + length - 1].to_vec()
        })
        .collect()
}

#[test]
fn a_new_name_and_its_3359_and_3360_rows_read_back() {
    let Some(linkdata) = vanilla("a_new_name_and_its_3359_and_3360_rows_read_back") else {
        return;
    };
    let applied = apply(&linkdata, &[recipe(0x91e)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);

    let old = linkdata.entry(32).unwrap();
    let new = &applied.entries[&32];
    let blocks = u32_at(&old, 0) as usize;
    assert_eq!(u32_at(new, 0) as usize, blocks);
    let growth = new.len() - old.len();
    let (base2, base3) = (u32_at(&old, 12) as usize, u32_at(&old, 16) as usize);
    let last = base2 + 4 + 8 * (0x91e - 1);
    let pool_end = u32_at(&old, last) as usize + u32_at(&old, last + 4) as usize;
    let want = (pool_end + 8 + NAME.len() + 1).next_multiple_of(16) - (base3 - base2);
    assert_eq!(growth, want, "section 2 growth: 8 for the pair, the name and its NUL, padding to 16");
    for block in 0..blocks {
        let (was, now) = (u32_at(&old, 4 + 4 * block), u32_at(new, 4 + 4 * block));
        let shift = if block > 2 { growth as u32 } else { 0 };
        assert_eq!(now, was + shift, "block {block} base");
        let (was_names, now_names) = (names(&old, block), names(new, block));
        if block == 2 {
            assert_eq!(was_names.len(), 0x91e);
            assert_eq!(now_names.len(), 0x91f);
            assert_eq!(now_names[..0x91e], was_names[..]);
            assert_eq!(now_names[0x91e], NAME.as_bytes());
        } else {
            assert_eq!(now_names, was_names, "block {block} names");
        }
    }
    assert_eq!(new[0x40..base2], old[0x40..base2], "bytes from block 0 to section 2");
    assert_eq!(new[base3 + growth..], old[base3..], "bytes from section 3 on");

    for (entry, rows, size, row) in [
        (3359usize, 0x91eusize, 16usize, vec![0x91eu32, 0x97485e9b, 0x18c041, 0]),
        (3360, 0x5f22, 64, {
            let mut row = vec![0xffff091e, 0, 0x3f800000, 0, 0, 0, 0, 0, 0, 0x3f800000, 0x3f800000, 0x3f800000];
            row.extend([0xbf800000, 0xbf800000, 0xbf800000, 0]);
            row
        }),
    ] {
        let old = linkdata.entry(entry).unwrap();
        let new = &applied.entries[&entry];
        assert_eq!(u32_at(&old, 0) as usize, rows, "entry {entry} vanilla count");
        assert_eq!(u32_at(new, 0) as usize, rows + 1, "entry {entry} count");
        let end = 16 + rows * size;
        assert_eq!(new[4..end], old[4..end], "entry {entry} old rows");
        let added: Vec<u32> = (0..size / 4).map(|w| u32_at(new, end + 4 * w)).collect();
        assert_eq!(added, row, "entry {entry} new row");
        assert_eq!(new[end + size..], old[end..], "entry {entry} tail");
    }
}

#[test]
fn a_name_add_below_or_past_the_next_index_is_refused() {
    let Some(linkdata) = vanilla("a_name_add_below_or_past_the_next_index_is_refused") else {
        return;
    };
    for (index, says) in [(0x91d, "names are appended from index = 2334"), (0x91f, "appended at index = 2334 in order with no gap")] {
        let applied = apply(&linkdata, &[recipe(index)]);
        let reason = applied.refused.first().map(|(_, reason)| reason.clone()).unwrap_or_default();
        assert!(reason.contains(says), "index 0x{index:x}: {reason}");
    }
}

#[test]
fn a_3364_display_name_appends_with_its_pair_and_reads_back() {
    let Some(linkdata) = vanilla("a_3364_display_name_appends_with_its_pair_and_reads_back") else {
        return;
    };
    const DISPLAY: &str = "CE1ResourceEffect［HNC_H1_ARROW_MOVE］";
    let recipe = Recipe::parse(&format!(
        r#"[mod]
id = "new_effect_display"
name = "new effect display"
creator = "test"

[[row]]
table = 3364
op = "name_add"
key = {{ block = 0 }}
index = 0x5f22
name = "{DISPLAY}"
"#
    ))
    .unwrap();
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let old = linkdata.entry(3364).unwrap();
    let new = &applied.entries[&3364];
    let n = u32_at(&old, 0) as usize;
    assert_eq!(n, 0x5f22, "vanilla 3364 count");
    assert_eq!(u32_at(new, 0) as usize, n + 1);
    assert_eq!(new.len(), old.len() + 8 + DISPLAY.len() + 1, "one pair, the name and its NUL, no padding");
    for i in 0..n {
        assert_eq!(u32_at(new, 4 + 8 * i), u32_at(&old, 4 + 8 * i) + 8, "name {i} offset moves by the new pair");
        assert_eq!(u32_at(new, 8 + 8 * i), u32_at(&old, 8 + 8 * i), "name {i} length");
    }
    assert_eq!(u32_at(new, 4 + 8 * n) as usize, old.len() + 8);
    assert_eq!(u32_at(new, 8 + 8 * n) as usize, DISPLAY.len() + 1);
    assert_eq!(new[4 + 8 * (n + 1)..old.len() + 8], old[4 + 8 * n..], "the old names, byte for byte");
    assert_eq!(&new[old.len() + 8..new.len() - 1], DISPLAY.as_bytes());
    assert_eq!(new[new.len() - 1], 0);
}
