//! Split on write on the vanilla archive.

use std::{collections::BTreeSet, env, path::PathBuf};

use moveset_tool::{
    build::{apply, Applied},
    container::LinkData,
    moveset::{word, Moveset},
    recipe::Recipe,
    rows::{copy_range_start, COPY_KEYS_FROM},
};

fn vanilla(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A");
            None
        }
    }
}

fn row59(linkdata: &LinkData, key: u32) -> Vec<u32> {
    let bytes = linkdata.entry(59).unwrap();
    bytes[16..]
        .chunks(192)
        .map(|row| row.chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect::<Vec<u32>>())
        .find(|row| row[0] == key)
        .unwrap()
}

fn rows_of(bytes: &[u8], size: usize) -> Vec<Vec<u32>> {
    bytes[16..]
        .chunks(size)
        .map(|row| row.chunks(4).map(|w| u32::from_le_bytes(w.try_into().unwrap())).collect())
        .collect()
}

fn split_mod(id: &str, key: u32, word: usize, was: u32, set: u32, entries: &[usize]) -> Recipe {
    let list: Vec<String> = entries.iter().map(|e| e.to_string()).collect();
    Recipe::parse(&format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[[row]]\ntable = 59\nop = \"replace\"\nkey = {{ w0 = 0x{key:x} }}\nfor = [{}]\nwas = {{ w{word} = 0x{was:x} }}\nset = {{ w{word} = 0x{set:x} }}\n",
        list.join(", ")
    ))
    .unwrap()
}

fn fired(bytes: &[u8]) -> Vec<u32> {
    let moveset = Moveset::parse(bytes).unwrap();
    let mut out = Vec::new();
    for section in [2, 3] {
        for record in moveset.table(section).unwrap().records {
            out.push(word(&record, 2));
        }
    }
    out
}

fn copied(applied: &Applied, id: &str) -> Vec<(usize, u32, u32)> {
    let line = applied
        .rows
        .iter()
        .find(|line| line.starts_with(&format!("split recipe={id} ")))
        .unwrap();
    line.split("copies=")
        .nth(1)
        .unwrap()
        .split(' ')
        .map(|pair| {
            let (table, rest) = pair.split_once(':').unwrap();
            let (from, to) = rest.split_once("->").unwrap();
            let hex = |text: &str| u32::from_str_radix(text.trim_start_matches("0x"), 16).unwrap();
            (table.parse().unwrap(), hex(from), hex(to))
        })
        .collect()
}

#[test]
fn one_row_with_no_chain_is_copied_for_mihawk_only() {
    let Some(linkdata) = vanilla("one_row") else { return };
    let row = row59(&linkdata, 0x13c);
    assert_eq!((row[8], row[9]), (0xffff_ffff, 0xffff_ffff));
    let applied = apply(&linkdata, &[split_mod("mihawk_split", 0x13c, 10, row[10], row[10] ^ 0x10_0000, &[82])]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let copies = copied(&applied, "mihawk_split");
    assert_eq!(copies.len(), 1);
    let (table, from, to) = copies[0];
    assert_eq!((table, from), (59, 0x13c));
    assert!(to >= copy_range_start("mihawk_split") && to >= COPY_KEYS_FROM);
    let rows = rows_of(&applied.entries[&59], 192);
    assert_eq!(rows.len(), rows_of(&linkdata.entry(59).unwrap(), 192).len() + 1);
    let copy = rows.iter().find(|r| r[0] == to).unwrap();
    assert_eq!(copy[10], row[10] ^ 0x10_0000);
    assert_eq!(&copy[1..10], &row[1..10]);
    assert_eq!(rows.iter().find(|r| r[0] == 0x13c).unwrap(), &row);
    assert!(rows.windows(2).all(|pair| pair[0][0] < pair[1][0]));
    let mihawk = fired(&applied.entries[&82]);
    assert!(!mihawk.contains(&0x13c) && mihawk.contains(&to));
    assert!(!applied.entries.contains_key(&221));
    assert!(!fired(&linkdata.entry(221).unwrap()).contains(&0x13c));
    let keys: BTreeSet<usize> = applied.entries.keys().copied().collect();
    assert_eq!(keys, BTreeSet::from([59, 82]));
}

#[test]
fn chained_copy_for_sabo_takes_the_twelve_keys_of_design_11() {
    let Some(linkdata) = vanilla("chained") else { return };
    let row = row59(&linkdata, 0x6b6c);
    let applied = apply(&linkdata, &[split_mod("sabo_split", 0x6b6c, 13, row[13], 0x4180_0000, &[94])]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let copies = copied(&applied, "sabo_split");
    let got: BTreeSet<(usize, u32)> = copies.iter().map(|(t, f, _)| (*t, *f)).collect();
    let want: BTreeSet<(usize, u32)> = [
        (59, 0x6b6c), (59, 0x6b9e), (59, 0x15f), (60, 0x6b6c), (60, 0x6b9e), (61, 0x6b9e), (62, 0x6b9e),
        (63, 0x2e), (63, 0x6b73), (63, 0x6b75), (64, 0x51), (64, 0x6b73),
    ]
    .into_iter()
    .collect();
    assert_eq!(got, want);
    let new = |table: usize, from: u32| copies.iter().find(|c| c.0 == table && c.1 == from).unwrap().2;
    let e59 = rows_of(&applied.entries[&59], 192);
    let root = e59.iter().find(|r| r[0] == new(59, 0x6b6c)).unwrap();
    assert_eq!(root[13], 0x4180_0000);
    let child = e59.iter().find(|r| r[0] == new(59, 0x6b9e)).unwrap();
    assert_eq!(child[8], new(64, 0x6b73));
    assert_eq!(root[8], new(64, row[8]));
    assert_eq!(root[9], new(63, row[9]));
    let e60 = rows_of(&applied.entries[&60], 48);
    for r in e60.iter().filter(|r| r[0] >= COPY_KEYS_FROM) {
        assert!(r[3] < COPY_KEYS_FROM || copies.iter().any(|c| c.0 == 59 && c.2 == r[3]));
        assert!(!copies.iter().any(|c| c.0 == 59 && c.1 == r[3]), "60 word 3 still names a vanilla chain row");
    }
    let e62 = rows_of(&applied.entries[&62], 16);
    let vanilla62: Vec<Vec<u32>> = rows_of(&linkdata.entry(62).unwrap(), 16).into_iter().filter(|r| r[0] == 0x6b9e).collect();
    let copy62: Vec<Vec<u32>> = e62.iter().filter(|r| r[0] == new(59, 0x6b9e)).cloned().collect();
    assert_eq!(copy62.len(), vanilla62.len());
    assert!(copy62.iter().zip(&vanilla62).all(|(c, v)| c[1..] == v[1..]));
    assert!(!fired(&applied.entries[&94]).contains(&0x6b6c));
    assert!(!applied.entries.contains_key(&91));
}

#[test]
fn two_mods_copying_one_row_for_two_characters_both_apply() {
    let Some(linkdata) = vanilla("two_mods") else { return };
    let row = row59(&linkdata, 0x6b6c);
    let a = split_mod("doffy_split", 0x6b6c, 13, row[13], 0x4180_0000, &[91]);
    let b = split_mod("sabo_split", 0x6b6c, 13, row[13], 0x4200_0000, &[94]);
    let applied = apply(&linkdata, &[b, a]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let (ca, cb) = (copied(&applied, "doffy_split"), copied(&applied, "sabo_split"));
    let root = |c: &Vec<(usize, u32, u32)>| c.iter().find(|x| x.0 == 59 && x.1 == 0x6b6c).unwrap().2;
    assert_ne!(root(&ca), root(&cb));
    let e59 = rows_of(&applied.entries[&59], 192);
    assert_eq!(e59.iter().find(|r| r[0] == 0x6b6c).unwrap(), &row);
    assert_eq!(e59.iter().find(|r| r[0] == root(&ca)).unwrap()[13], 0x4180_0000);
    assert_eq!(e59.iter().find(|r| r[0] == root(&cb)).unwrap()[13], 0x4200_0000);
    assert!(fired(&applied.entries[&91]).contains(&root(&ca)));
    assert!(fired(&applied.entries[&94]).contains(&root(&cb)));
    let vanilla_rows = rows_of(&linkdata.entry(59).unwrap(), 192).len();
    assert_eq!(e59.len(), vanilla_rows + 6);
}

#[test]
fn two_mods_copying_one_row_for_the_same_character_conflict() {
    let Some(linkdata) = vanilla("same_character") else { return };
    let row = row59(&linkdata, 0x6b6c);
    let a = split_mod("a_sabo", 0x6b6c, 13, row[13], 0x4180_0000, &[94]);
    let b = split_mod("b_sabo", 0x6b6c, 13, row[13], 0x4200_0000, &[94]);
    let applied = apply(&linkdata, &[a, b]);
    assert_eq!(applied.refused.len(), 1);
    assert_eq!(applied.refused[0].0, "b_sabo");
}

#[test]
fn rebuild_is_byte_identical() {
    let Some(linkdata) = vanilla("determinism") else { return };
    let row = row59(&linkdata, 0x6b6c);
    let make = || {
        vec![
            split_mod("sabo_split", 0x6b6c, 13, row[13], 0x4180_0000, &[94]),
            split_mod("doffy_split", 0x6b6c, 13, row[13], 0x4180_0000, &[91]),
        ]
    };
    let first = apply(&linkdata, &make());
    let mut reversed = make();
    reversed.reverse();
    let second = apply(&linkdata, &reversed);
    assert_eq!(first.entries, second.entries);
    assert_eq!(first.rows, second.rows);
}

#[test]
fn a_character_with_several_movesets_is_repointed_in_each() {
    let Some(linkdata) = vanilla("luffy_forms") else { return };
    let forms = [68usize, 145, 208, 209];
    let fired_by: Vec<Vec<u32>> = forms.iter().map(|e| fired(&linkdata.entry(*e).unwrap())).collect();
    let keys59: BTreeSet<u32> = rows_of(&linkdata.entry(59).unwrap(), 192).iter().map(|r| r[0]).collect();
    let key = fired_by[0]
        .iter()
        .copied()
        .filter(|k| keys59.contains(k))
        .find(|k| fired_by.iter().filter(|f| f.contains(k)).count() >= 2)
        .expect("a 59 key fired by two Luffy (New World) movesets");
    let row = row59(&linkdata, key);
    let applied = apply(&linkdata, &[split_mod("luffy_split", key, 1, row[1], row[1] ^ 1, &forms)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let new = copied(&applied, "luffy_split").iter().find(|c| c.0 == 59 && c.1 == key).unwrap().2;
    for (entry, before) in forms.iter().zip(&fired_by) {
        if before.contains(&key) {
            let after = fired(&applied.entries[entry]);
            assert!(!after.contains(&key) && after.contains(&new), "entry {entry}");
        }
    }
}

#[test]
fn a_row_the_character_never_fires_is_refused() {
    let Some(linkdata) = vanilla("not_fired") else { return };
    let row = row59(&linkdata, 0x6b6c);
    let applied = apply(&linkdata, &[split_mod("wrong", 0x6b6c, 13, row[13], 0x4180_0000, &[82])]);
    assert_eq!(applied.refused.len(), 1);
    assert!(applied.refused[0].1.contains("no section 2 or 3 row of entries [82]"), "{}", applied.refused[0].1);
}

#[test]
fn a_hit_row_keyed_like_its_attack_is_copied_under_the_attack_copy_key() {
    let Some(linkdata) = vanilla("robin_hit") else { return };
    let row = row59(&linkdata, 0x1dd3);
    assert_eq!(row[8], u32::MAX);
    let hits = rows_of(&linkdata.entry(64).unwrap(), 96);
    let hit = hits.iter().find(|r| r[0] == 0x1dd3).unwrap();
    let recipe = Recipe::parse(&format!(
        "[mod]\nid = \"robin_split\"\nname = \"r\"\ncreator = \"t\"\n\n[[row]]\ntable = 64\nop = \"replace\"\nkey = {{ w0 = 0x1dd3 }}\nfor = [74]\nwas = {{ w1 = 0x{:x} }}\nset = {{ w1 = 0x22 }}\n",
        hit[1]
    ))
    .unwrap();
    let applied = apply(&linkdata, &[recipe]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let copies = copied(&applied, "robin_split");
    let key = copies.iter().find(|c| c.0 == 59 && c.1 == 0x1dd3).unwrap().2;
    assert_eq!(copies.iter().find(|c| c.0 == 64 && c.1 == 0x1dd3).unwrap().2, key);
    assert_eq!(copies.iter().find(|c| c.0 == 63 && c.1 == 0x1dd3).unwrap().2, key);
    let new_hits = rows_of(&applied.entries[&64], 96);
    assert_eq!(new_hits.iter().find(|r| r[0] == key).unwrap()[1], 0x22);
    assert_eq!(new_hits.iter().find(|r| r[0] == 0x1dd3).unwrap(), hit);
    assert!(fired(&applied.entries[&74]).contains(&key));
}
