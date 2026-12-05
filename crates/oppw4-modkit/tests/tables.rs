//! Every table in `src/gamedata/tables.toml` against its fixture in `tests/tables/<entry>.toml`; skipped without OPPW4_LINKDATA_A.

use std::{env, fs, path::PathBuf};

use oppw4_modkit::{
    build::{apply, build, BuildConfig, Layout},
    container::LinkData,
    gamedata::table::{self, Kind},
    recipe::Recipe,
    rows::{self, Op},
};
use toml::Value;

struct Fixture {
    name: String,
    expect: String,
    doc: toml::Table,
}

fn fixtures() -> Vec<Fixture> {
    let dir = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/tables");
    let mut out = Vec::new();
    for item in fs::read_dir(&dir).unwrap() {
        let path = item.unwrap().path();
        let name = path.file_stem().unwrap().to_string_lossy().into_owned();
        if path.extension().map_or(true, |ext| ext != "toml") || name.parse::<usize>().is_err() {
            continue;
        }
        let mut doc: toml::Table = fs::read_to_string(&path).unwrap().parse().unwrap();
        let expect = match doc.remove("expect_sha256") {
            Some(Value::String(text)) => text,
            _ => panic!("{name}.toml: no expect_sha256"),
        };
        out.push(Fixture { name, expect, doc });
    }
    out.sort_by_key(|fixture| fixture.name.parse::<usize>().unwrap());
    out
}

fn recipe(doc: &toml::Table) -> Recipe {
    Recipe::parse(&toml::to_string(doc).unwrap()).unwrap()
}

fn first_row(doc: &mut toml::Table) -> &mut toml::Table {
    doc.get_mut("row").unwrap().as_array_mut().unwrap()[0]
        .as_table_mut()
        .unwrap()
}

fn refusal(linkdata: &LinkData, doc: &toml::Table) -> String {
    let applied = apply(linkdata, &[recipe(doc)]);
    let written: usize = applied.written.values().map(Vec::len).sum();
    assert_eq!(written, 0, "written: {:?}", applied.written);
    applied.refused.first().map(|(_, reason)| reason.clone()).unwrap_or_default()
}

#[test]
fn every_table_matches_its_fixture() {
    let Some(path) = env::var_os("OPPW4_LINKDATA_A") else {
        eprintln!("tables: skipped, set OPPW4_LINKDATA_A to run it");
        return;
    };
    let linkdata = LinkData::open(&PathBuf::from(path)).unwrap();
    let fixtures = fixtures();
    let named: Vec<usize> = fixtures.iter().map(|f| f.name.parse().unwrap()).collect();
    for entry in &named {
        assert!(table::spec(*entry).is_some(), "tests/tables/{entry}.toml names no table in tables.toml");
    }
    let mut firsts: Vec<usize> = table::specs().iter().map(|spec| spec.first).collect();
    firsts.dedup();
    let covered: Vec<usize> = named.iter().map(|entry| table::spec(*entry).unwrap().first).collect();
    assert_eq!(firsts, covered, "every [[table]] block in tables.toml needs one tests/tables/<entry>.toml");
    for fixture in &fixtures {
        let entry: usize = fixture.name.parse().unwrap();
        let spec = table::spec(entry).unwrap();
        let vanilla = linkdata.entry(entry).unwrap();

        let written = rows::round_trip(entry, &vanilla).unwrap();
        assert!(written == vanilla, "table {entry}: parse and write with no edits changed the bytes");
        if let Kind::Blocks { .. } = spec.kind {
            let blocks = u32::from_le_bytes(vanilla[..4].try_into().unwrap());
            eprintln!("tables: table {entry}: {blocks} {} round-trip identical", spec.kind_name());
        }

        let applied = apply(&linkdata, &[recipe(&fixture.doc)]);
        assert!(applied.refused.is_empty(), "table {entry}: {:?}", applied.refused);
        let digest = sha256_hex(&applied.entries[&entry]);
        assert_eq!(digest, fixture.expect, "table {entry}: applied entry differs from expect_sha256");

        for op in [Op::Replace, Op::Add, Op::Delete, Op::NameSet, Op::NameAdd, Op::SlotAdd] {
            if spec.allows(op) {
                continue;
            }
            let mut doc = fixture.doc.clone();
            let name = match op {
                Op::Replace => "replace",
                Op::Add => "add",
                Op::Delete => "delete",
                Op::NameSet => "name_set",
                Op::NameAdd => "name_add",
                Op::SlotAdd => "slot_add",
            };
            first_row(&mut doc).insert("op".into(), Value::String(name.into()));
            let reason = refusal(&linkdata, &doc);
            assert!(reason.contains(&format!("table {entry} takes")), "table {entry} op {name}: {reason}");
        }

        let mut doc = fixture.doc.clone();
        let stray = if spec.key_fields().iter().any(|field| field == "w0") { "row" } else { "w0" };
        let key = first_row(&mut doc).get_mut("key").unwrap().as_table_mut().unwrap();
        key.insert(stray.into(), Value::Integer(0));
        let reason = refusal(&linkdata, &doc);
        assert!(reason.contains(&format!("key field \"{stray}\"")), "table {entry} key {stray}: {reason}");

        let outside = (1..).find(|n| !table::entries().contains(n)).unwrap();
        let mut doc = fixture.doc.clone();
        for row in doc.get_mut("row").unwrap().as_array_mut().unwrap() {
            row.as_table_mut().unwrap().insert("table".into(), Value::Integer(outside as i64));
        }
        let reason = refusal(&linkdata, &doc);
        assert!(
            reason.starts_with(&format!("table {outside} takes no row patches (supported: {})", table::entries_text())),
            "table {entry} moved to {outside}: {reason}"
        );

        let mut doc = fixture.doc.clone();
        let crcs = doc.get_mut("vanilla").unwrap().as_table_mut().unwrap();
        let crc = crcs.get_mut(&fixture.name).unwrap();
        *crc = Value::Integer(crc.as_integer().unwrap() ^ 1);
        let reason = refusal(&linkdata, &doc);
        assert!(reason.contains("(a different game build)"), "table {entry} wrong CRC: {reason}");
    }
    eprintln!("tables: {} fixtures checked", fixtures.len());
}

fn sha256_hex(data: &[u8]) -> String {
    const K: [u32; 64] = [
        0x428a2f98, 0x71374491, 0xb5c0fbcf, 0xe9b5dba5, 0x3956c25b, 0x59f111f1, 0x923f82a4, 0xab1c5ed5,
        0xd807aa98, 0x12835b01, 0x243185be, 0x550c7dc3, 0x72be5d74, 0x80deb1fe, 0x9bdc06a7, 0xc19bf174,
        0xe49b69c1, 0xefbe4786, 0x0fc19dc6, 0x240ca1cc, 0x2de92c6f, 0x4a7484aa, 0x5cb0a9dc, 0x76f988da,
        0x983e5152, 0xa831c66d, 0xb00327c8, 0xbf597fc7, 0xc6e00bf3, 0xd5a79147, 0x06ca6351, 0x14292967,
        0x27b70a85, 0x2e1b2138, 0x4d2c6dfc, 0x53380d13, 0x650a7354, 0x766a0abb, 0x81c2c92e, 0x92722c85,
        0xa2bfe8a1, 0xa81a664b, 0xc24b8b70, 0xc76c51a3, 0xd192e819, 0xd6990624, 0xf40e3585, 0x106aa070,
        0x19a4c116, 0x1e376c08, 0x2748774c, 0x34b0bcb5, 0x391c0cb3, 0x4ed8aa4a, 0x5b9cca4f, 0x682e6ff3,
        0x748f82ee, 0x78a5636f, 0x84c87814, 0x8cc70208, 0x90befffa, 0xa4506ceb, 0xbef9a3f7, 0xc67178f2,
    ];
    let mut h: [u32; 8] = [
        0x6a09e667, 0xbb67ae85, 0x3c6ef372, 0xa54ff53a, 0x510e527f, 0x9b05688c, 0x1f83d9ab, 0x5be0cd19,
    ];
    let mut message = data.to_vec();
    message.push(0x80);
    while message.len() % 64 != 56 {
        message.push(0);
    }
    message.extend_from_slice(&((data.len() as u64) * 8).to_be_bytes());
    for block in message.chunks(64) {
        let mut w = [0u32; 64];
        for i in 0..16 {
            w[i] = u32::from_be_bytes(block[i * 4..i * 4 + 4].try_into().unwrap());
        }
        for i in 16..64 {
            let s0 = w[i - 15].rotate_right(7) ^ w[i - 15].rotate_right(18) ^ (w[i - 15] >> 3);
            let s1 = w[i - 2].rotate_right(17) ^ w[i - 2].rotate_right(19) ^ (w[i - 2] >> 10);
            w[i] = w[i - 16].wrapping_add(s0).wrapping_add(w[i - 7]).wrapping_add(s1);
        }
        let mut v = h;
        for i in 0..64 {
            let s1 = v[4].rotate_right(6) ^ v[4].rotate_right(11) ^ v[4].rotate_right(25);
            let ch = (v[4] & v[5]) ^ (!v[4] & v[6]);
            let t1 = v[7].wrapping_add(s1).wrapping_add(ch).wrapping_add(K[i]).wrapping_add(w[i]);
            let s0 = v[0].rotate_right(2) ^ v[0].rotate_right(13) ^ v[0].rotate_right(22);
            let maj = (v[0] & v[1]) ^ (v[0] & v[2]) ^ (v[1] & v[2]);
            let t2 = s0.wrapping_add(maj);
            v = [t1.wrapping_add(t2), v[0], v[1], v[2], v[3].wrapping_add(t1), v[4], v[5], v[6]];
        }
        for (a, b) in h.iter_mut().zip(v) {
            *a = a.wrapping_add(b);
        }
    }
    h.iter().map(|word| format!("{word:08x}")).collect()
}

#[test]
fn sha256_matches_known_digests() {
    assert_eq!(sha256_hex(b""), "e3b0c44298fc1c149afbf4c8996fb92427ae41e4649b934ca495991b7852b855");
    assert_eq!(sha256_hex(b"abc"), "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad");
}

#[test]
fn entry_39_adds_from_two_mods_append_in_mod_id_order() {
    let Some(path) = env::var_os("OPPW4_LINKDATA_A") else {
        eprintln!("entry 39 two mods: skipped, set OPPW4_LINKDATA_A to run it");
        return;
    };
    let linkdata = LinkData::open(&PathBuf::from(path)).unwrap();
    let text = fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/tables/39.toml")).unwrap();
    let mut first: toml::Table = text.parse().unwrap();
    first.remove("expect_sha256");
    let mut second = first.clone();
    first["mod"].as_table_mut().unwrap().insert("id".into(), Value::String("b_mod".into()));
    second["mod"].as_table_mut().unwrap().insert("id".into(), Value::String("a_mod".into()));
    second.get_mut("row").unwrap().as_array_mut().unwrap().truncate(1);
    let applied = apply(&linkdata, &[recipe(&first), recipe(&second)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let out = &applied.entries[&39];
    let vanilla = linkdata.entry(39).unwrap();
    assert_eq!(u32::from_le_bytes(out[..4].try_into().unwrap()), 430);
    assert!(out[..vanilla.len()][4..] == vanilla[4..]);
    let row = |i: usize| u32::from_le_bytes(out[vanilla.len() + i * 48 + 4..][..4].try_into().unwrap());
    assert_eq!((row(0), row(1), row(2)), (0x2908, 0x2908, 0x2c8d));
}

fn linkdata_or_skip(test: &str) -> Option<LinkData> {
    match env::var_os("OPPW4_LINKDATA_A") {
        Some(path) => Some(LinkData::open(&PathBuf::from(path)).unwrap()),
        None => {
            eprintln!("{test}: skipped, set OPPW4_LINKDATA_A to run it");
            None
        }
    }
}

fn fixture_doc(entry: usize) -> toml::Table {
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join(format!("tests/tables/{entry}.toml"));
    let mut doc: toml::Table = fs::read_to_string(path).unwrap().parse().unwrap();
    doc.remove("expect_sha256");
    doc
}

fn with_id(mut doc: toml::Table, id: &str) -> toml::Table {
    doc["mod"].as_table_mut().unwrap().insert("id".into(), Value::String(id.into()));
    doc
}

#[test]
fn block_ops_on_the_wrong_kind_are_refused() {
    let Some(linkdata) = linkdata_or_skip("block refusals") else {
        return;
    };
    let mut on_rows = fixture_doc(40);
    let row = first_row(&mut on_rows);
    row.insert("op".into(), Value::String("name_set".into()));
    let reason = refusal(&linkdata, &on_rows);
    eprintln!("name_set on rows table 40: {reason}");
    assert!(reason.contains("table 40 takes no name_set"), "{reason}");

    let mut on_raw = fixture_doc(54);
    let row = first_row(&mut on_raw);
    row.insert("op".into(), Value::String("name_set".into()));
    row.remove("bytes");
    row.insert("index".into(), Value::Integer(0));
    row.insert("name".into(), Value::String("x".into()));
    let reason = refusal(&linkdata, &on_raw);
    eprintln!("name_set on slot record table 54: {reason}");
    assert!(reason.contains("table 54 takes no name_set; it is a slot record blocks table"), "{reason}");

    let mut bytes_on_rows = fixture_doc(40);
    first_row(&mut bytes_on_rows).insert("bytes".into(), Value::String("00".into()));
    let reason = refusal(&linkdata, &bytes_on_rows);
    eprintln!("bytes on rows table 40: {reason}");
    assert!(reason.contains("not part of a rows table patch"), "{reason}");

    let mut part_on_rows = fixture_doc(40);
    first_row(&mut part_on_rows)["key"].as_table_mut().unwrap().insert("part".into(), Value::String("actors".into()));
    let reason = refusal(&linkdata, &part_on_rows);
    eprintln!("part on rows table 40: {reason}");
    assert!(reason.contains("key field \"part\""), "{reason}");

    let mut no_part = fixture_doc(3);
    first_row(&mut no_part)["key"].as_table_mut().unwrap().insert("part".into(), Value::String("missing".into()));
    let reason = refusal(&linkdata, &no_part);
    eprintln!("unknown part on table 3: {reason}");
    assert!(reason.contains("part \"missing\" is not one of actors"), "{reason}");
}

#[test]
fn block_name_and_part_claims_merge_like_rows() {
    let Some(linkdata) = linkdata_or_skip("block merging") else {
        return;
    };
    for (entry, field, other) in [
        (33, "name", Value::String("CE1ResourceAnimationModel［other］".into())),
        (54, "bytes", Value::String("00112233".into())),
        (3, "set", Value::Table(toml::Table::from_iter([("w0".to_string(), Value::Integer(0x138a))]))),
    ] {
        let first = with_id(fixture_doc(entry), "a_first");
        let mut second = with_id(fixture_doc(entry), "b_second");
        first_row(&mut second).insert(field.into(), other.clone());
        let recipes = [recipe(&first), recipe(&second)];

        let mods: Vec<rows::RowMod> = recipes
            .iter()
            .map(|r| rows::RowMod { id: &r.info.id, rows: &r.row, needs: &r.need })
            .collect();
        let strict = rows::apply(&linkdata, &mods);
        let reason = &strict.refused.first().unwrap_or_else(|| panic!("table {entry}: no conflict")).1;
        eprintln!("table {entry} conflict: {reason}");
        assert!(reason.starts_with(&format!("conflict table {entry} ")), "{reason}");

        let merged = apply(&linkdata, &recipes);
        assert!(merged.refused.is_empty(), "table {entry}: {:?}", merged.refused);
        let note = merged.rows.iter().find(|line| line.starts_with("later wins")).unwrap_or_else(|| panic!("table {entry}: no later-wins note"));
        eprintln!("table {entry} merged: {note}");
        let alone = apply(&linkdata, &[recipe(&second)]);
        assert_eq!(merged.entries[&entry], alone.entries[&entry], "table {entry}: the later mod does not win");

        let same = with_id(fixture_doc(entry), "b_same");
        let both = apply(&linkdata, &[recipe(&first), recipe(&same)]);
        assert!(both.refused.is_empty() && !both.rows.iter().any(|l| l.starts_with("later wins")), "table {entry}: equal claims clash");
    }
}

#[test]
fn a_row_on_entry_3_and_a_costume_add_apply_together() {
    let Some(linkdata) = linkdata_or_skip("entry 3 claim") else {
        return;
    };
    let path = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/fixtures/brook_costume_add.toml");
    let costume = format!("{}\n[vanilla]\n3 = 0xf08e37cb\n", fs::read_to_string(path).unwrap());
    let costume = Recipe::parse(&costume).unwrap();
    let row = recipe(&with_id(fixture_doc(3), "table_3"));

    // The costume add applies to entry 3 first, then the row patch lands on top of it.
    let applied = apply(&linkdata, &[costume.clone(), row.clone()]);
    eprintln!("load, two mods: {:?}", applied.refused);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, ["brook_costume_add", "table_3"]);
    let together = applied.entries[&3].clone();

    let costume_alone = apply(&linkdata, &[costume.clone()]);
    assert!(costume_alone.refused.is_empty(), "{:?}", costume_alone.refused);
    let after_costume = costume_alone.entries[&3].clone();
    assert!(together != after_costume, "the row patch did not land on the costume add");

    // Both edits land: the added costume rows are untouched and the patched actors row holds its new value.
    let costume_rows = |bytes: &[u8]| -> Vec<u32> {
        (0..704)
            .map(|row| {
                let at = 56180 + row * 32;
                u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
            })
            .collect()
    };
    assert_eq!(costume_rows(&together), costume_rows(&after_costume), "the row patch changed a costume row");
    assert_eq!(
        u32::from_le_bytes(together[0..4].try_into().unwrap()),
        0x1389,
        "the actors row the row patch replaces"
    );

    // One mod holding both edits combines them the same way.
    let mut both = costume.source.clone();
    let row_text = fs::read_to_string(PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/tables/3.toml")).unwrap();
    both.push_str(&row_text[row_text.find("[[row]]").unwrap()..]);
    let both_recipe = Recipe::parse(&both).unwrap();
    let applied = apply(&linkdata, &[both_recipe.clone()]);
    eprintln!("load, one mod: {:?}", applied.refused);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, ["brook_costume_add"]);
    assert_eq!(applied.entries[&3], together);

    for layout in [Layout::Patch, Layout::Split, Layout::Single] {
        let config = BuildConfig { layout, shared_id: "shared".into() };
        if layout != Layout::Single {
            let error = build(&linkdata, &[costume.clone(), row.clone()], &config).unwrap_err();
            eprintln!("build {layout:?}, two mods: {error}");
            assert!(error.contains("conflict entry 3: table_3 patches its rows"), "{error}");
        }
        let error = build(&linkdata, &[both_recipe.clone()], &config).unwrap_err();
        eprintln!("build {layout:?}, one mod: {error}");
        assert!(error.contains("row patches to entry 3 that its own [shared] edit also rebuilds"), "{error}");
    }
}
