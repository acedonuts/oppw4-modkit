use oppw4_modkit::{
    build::{apply, build, entry_crc, log_lines, BuildConfig, Layout},
    container::{LinkData, LINKDATA_MAGIC},
    recipe::Recipe,
    tables::{GROWTH_NODES_START, GROWTH_NODE_COUNT, GROWTH_NODE_SIZE, SKILL_ROW_SIZE},
};

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn table(row_words: usize, rows: &[&[u32]]) -> Vec<u8> {
    let mut out = words(&[rows.len() as u32, 0, 0, 0]);
    for row in rows {
        let mut full = row.to_vec();
        full.resize(row_words, 0);
        out.extend(words(&full));
    }
    out
}

fn archive() -> LinkData {
    let mut payloads = vec![Vec::new(); 3361];
    let mut skills = Vec::new();
    for row in 0..8u32 {
        let mut full = vec![row, 100 + row];
        full.resize(SKILL_ROW_SIZE / 4, 0);
        skills.extend(words(&full));
    }
    skills.extend([0xee; 12]);
    payloads[0] = skills;
    let mut growth = vec![0xffu8; GROWTH_NODES_START + GROWTH_NODE_COUNT * GROWTH_NODE_SIZE];
    for node in 0..GROWTH_NODE_COUNT {
        let at = GROWTH_NODES_START + node * GROWTH_NODE_SIZE;
        growth[at..at + 4].copy_from_slice(&(node as u32).to_le_bytes());
    }
    payloads[17] = growth;
    payloads[59] = table(48, &[&[0x10, 1, 2], &[0x20, 3, 4], &[0x30, 5, 6]]);
    payloads[60] = table(12, &[&[0x10, 0, 7], &[0x10, 1, 8], &[0x30, 0, 9]]);
    payloads[61] = table(4, &[&[0x10, 0, 7], &[0x30, 0, 9]]);
    payloads[62] = table(4, &[&[0x10, 0, 7], &[0x10, 0, 8], &[0x30, 0, 9]]);
    payloads[63] = table(12, &[&[0x900, 1]]);
    payloads[64] = table(24, &[&[0x100, 15], &[0x200, 50], &[0x300, 80]]);
    payloads[67] = table(4, &[&[1, 10], &[1, 20], &[2, 10]]);
    payloads[3360] = table(16, &[&[0xffff, 0, 0x3f80_0000], &[0x1ffff, 0, 0x3f80_0000]]);
    payloads[278] = table(24, &[&[0, 0xc, 0x80], &[0, 0xc, 0x100]]);
    payloads[569] = table(24, &[&[0, 0xc, 1], &[0x4000_0000, 0xd, 0x1f], &[0x4000_0000, 0xd, 3]]);
    let table_end = 0x10 + payloads.len() * 0x10;
    let mut bytes = vec![0u8; table_end.next_multiple_of(0x100)];
    bytes[0..4].copy_from_slice(&LINKDATA_MAGIC.to_le_bytes());
    bytes[4..8].copy_from_slice(&(payloads.len() as u32).to_le_bytes());
    for (index, payload) in payloads.iter().enumerate() {
        let offset = bytes.len();
        let entry = 0x10 + index * 0x10;
        bytes[entry..entry + 4].copy_from_slice(&((offset / 0x100) as u32).to_le_bytes());
        bytes[entry + 8..entry + 12].copy_from_slice(&(payload.len() as u32).to_le_bytes());
        bytes.extend_from_slice(payload);
        bytes.resize(bytes.len().next_multiple_of(0x100), 0);
    }
    LinkData::from_bytes(bytes).unwrap()
}

fn rows_mod(id: &str, body: &str) -> Recipe {
    Recipe::parse(&format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n{body}"
    ))
    .unwrap()
}

fn row(bytes: &[u8], start: usize, size: usize, index: usize) -> Vec<u32> {
    bytes[start + index * size..start + (index + 1) * size]
        .chunks(4)
        .map(|word| u32::from_le_bytes(word.try_into().unwrap()))
        .collect()
}

fn count(bytes: &[u8]) -> u32 {
    u32::from_le_bytes(bytes[..4].try_into().unwrap())
}

fn refused_ids(applied: &oppw4_modkit::build::Applied) -> Vec<&str> {
    applied.refused.iter().map(|(id, _)| id.as_str()).collect()
}

const POWER_A: &str = r#"[[row]]
table = 64
op = "replace"
key = { w0 = 0x200 }
was = { w1 = 50 }
set = { w1 = 99 }
"#;

#[test]
fn two_mods_replacing_different_words_of_one_row_both_land() {
    let linkdata = archive();
    let other = r#"[[row]]
table = 64
op = "replace"
key = { w0 = 0x200 }
was = { w2 = 0 }
set = { w2 = 7 }
seen_in = ["entry 73 section 1 row 1 word 0"]
also_used_by = [69]
"#;
    let applied = apply(&linkdata, &[rows_mod("a", POWER_A), rows_mod("b", other)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let hits = &applied.entries[&64];
    assert_eq!(&row(hits, 16, 96, 1)[..3], &[0x200, 99, 7]);
    assert_eq!(row(hits, 16, 96, 0), row(&linkdata.entry(64).unwrap(), 16, 96, 0));
    assert_eq!(applied.entries.keys().copied().collect::<Vec<_>>(), vec![64]);
    assert_eq!(applied.rows.len(), 2);
}

#[test]
fn same_word_different_values_the_later_mod_wins_and_both_apply() {
    let linkdata = archive();
    let clashing = POWER_A.replace("set = { w1 = 99 }", "set = { w1 = 77 }");
    let third = POWER_A.replace("0x200", "0x300").replace("w1 = 50", "w1 = 80");
    let applied = apply(
        &linkdata,
        &[rows_mod("b", &clashing), rows_mod("c", &third), rows_mod("a", POWER_A)],
    );
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, vec!["a", "b", "c"]);
    let hits = &applied.entries[&64];
    assert_eq!(row(hits, 16, 96, 1)[1], 77);
    assert_eq!(row(hits, 16, 96, 2)[1], 99);
    assert!(
        applied.rows.contains(&"later wins: b overrides a in table 64 key {w0=0x200} w1: 0x63 -> 0x4d".to_string()),
        "{:?}",
        applied.rows
    );
}

#[test]
fn same_word_same_value_is_one_write() {
    let applied = apply(&archive(), &[rows_mod("a", POWER_A), rows_mod("b", POWER_A)]);
    assert!(applied.refused.is_empty());
    assert_eq!(row(&applied.entries[&64], 16, 96, 1)[1], 99);
}

#[test]
fn was_mismatch_refuses_the_whole_mod_and_names_the_word() {
    let linkdata = archive();
    let body = format!(
        "{}\n{}",
        POWER_A.replace("0x200", "0x100").replace("w1 = 50", "w1 = 15"),
        POWER_A.replace("w1 = 50", "w1 = 51")
    );
    let applied = apply(&linkdata, &[rows_mod("a", &body)]);
    assert_eq!(refused_ids(&applied), vec!["a"]);
    assert_eq!(
        applied.refused[0].1,
        "table 64 key {w0=0x200} w1: expected 0x33, found 0x32; refused edits: table 64 replace key {w0=0x100}, table 64 replace key {w0=0x200}"
    );
    assert_eq!(applied.applied, vec!["a"], "only that table's edits are refused");
    assert!(applied.written["a"].is_empty());
    assert!(applied.entries.is_empty());
}

#[test]
fn need_mismatch_refuses_the_mod() {
    let body = format!("{POWER_A}\n[[need]]\ntable = 59\nkey = {{ w0 = 0x20 }}\nwas = {{ w1 = 4 }}\n");
    let applied = apply(&archive(), &[rows_mod("a", &body)]);
    assert_eq!(refused_ids(&applied), vec!["a"]);
    assert!(applied.refused[0].1.starts_with("need table 59 key {w0=0x20} w1: expected 0x4, found 0x3"));
}

#[test]
fn add_is_inserted_in_key_order_and_the_count_rewritten() {
    let linkdata = archive();
    let body = r#"[[row]]
table = 59
op = "add"
key = { w0 = 0x01000025 }
row = [0x01000025, 9, 9, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]

[[row]]
table = 59
op = "add"
key = { w0 = 0x5 }
row = [0x5, 1, 1, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
"#;
    let applied = apply(&linkdata, &[rows_mod("a", body)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let attacks = &applied.entries[&59];
    assert_eq!(count(attacks), 5);
    assert_eq!(attacks.len(), 16 + 5 * 192);
    let keys: Vec<u32> = (0..5).map(|i| row(attacks, 16, 192, i)[0]).collect();
    assert_eq!(keys, vec![0x5, 0x10, 0x20, 0x30, 0x01000025]);
    assert_eq!(row(attacks, 16, 192, 4)[1], 9);
}

#[test]
fn add_of_a_key_the_base_has_is_refused() {
    let body = "[[row]]\ntable = 63\nop = \"add\"\nkey = { w0 = 0x900 }\nrow = [0x900, 2, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]\n";
    let applied = apply(&archive(), &[rows_mod("a", body)]);
    assert_eq!(refused_ids(&applied), vec!["a"]);
}

#[test]
fn group_adds_go_after_the_group_or_at_the_sorted_place() {
    let linkdata = archive();
    let mut row60 = vec![0x10u32, 1, 0xaa];
    row60.resize(12, 0);
    let list = |row: &[u32]| row.iter().map(|w| format!("0x{w:x}")).collect::<Vec<_>>().join(", ");
    let a = format!(
        "[[row]]\ntable = 60\nop = \"add\"\nkey = {{ w0 = 0x10, w1 = 0x1 }}\nrow = [{}]\n\n\
         [[row]]\ntable = 61\nop = \"add\"\nkey = {{ w0 = 0x20, w1 = 0x0 }}\nrow = [0x20, 0x0, 0xbb, 0x0]\n\n\
         [[row]]\ntable = 62\nop = \"add\"\nkey = {{ w0 = 0x10, w1 = 0x0 }}\nrow = [0x10, 0x0, 0xcc, 0x0]\n",
        list(&row60)
    );
    let b = "[[row]]\ntable = 62\nop = \"add\"\nkey = { w0 = 0x10, w1 = 0x0 }\nrow = [0x10, 0x0, 0xdd, 0x0]\n\n\
             [[row]]\ntable = 62\nop = \"replace\"\nkey = { w0 = 0x10, w1 = 0x0, n = 1 }\nwas_row = [0x10, 0x0, 0x8, 0x0]\nset = { w2 = 0x88 }\n";
    let applied = apply(&linkdata, &[rows_mod("b", b), rows_mod("a", &a)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let launches = &applied.entries[&60];
    assert_eq!(count(launches), 4);
    let w: Vec<(u32, u32, u32)> = (0..4).map(|i| { let r = row(launches, 16, 48, i); (r[0], r[1], r[2]) }).collect();
    assert_eq!(w, vec![(0x10, 0, 7), (0x10, 1, 8), (0x10, 1, 0xaa), (0x30, 0, 9)]);
    let e61: Vec<u32> = (0..3).map(|i| row(&applied.entries[&61], 16, 16, i)[2]).collect();
    assert_eq!(e61, vec![7, 0xbb, 9]);
    let e62: Vec<u32> = (0..5).map(|i| row(&applied.entries[&62], 16, 16, i)[2]).collect();
    assert_eq!(e62, vec![7, 0x88, 0xcc, 0xdd, 9]);
}

#[test]
fn group_replace_with_a_stale_was_row_is_refused() {
    let body = "[[row]]\ntable = 62\nop = \"replace\"\nkey = { w0 = 0x10, w1 = 0x0, n = 1 }\nwas_row = [0x10, 0x0, 0x7, 0x0]\nset = { w2 = 0x88 }\n";
    let applied = apply(&archive(), &[rows_mod("a", body)]);
    assert_eq!(
        applied.refused[0].1,
        "table 62 key {n=0x1,w0=0x10,w1=0x0} w2: expected 0x7, found 0x8 (was_row); refused edits: table 62 replace key {n=0x1,w0=0x10,w1=0x0}"
    );
}

const DELETE_200: &str = "[[row]]\ntable = 64\nop = \"delete\"\nkey = { w0 = 0x200 }\nrow = [0x200, 50, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]\n";

#[test]
fn a_later_delete_wins_over_a_replace_of_the_same_row() {
    let applied = apply(&archive(), &[rows_mod("a", POWER_A), rows_mod("b", DELETE_200)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let hits = &applied.entries[&64];
    assert_eq!(count(hits), 2);
    assert!(!(0..2).any(|i| row(hits, 16, 96, i)[0] == 0x200));
    assert!(
        applied.rows.contains(&"later wins: b overrides a in table 64 key {w0=0x200}: a replaces w1, b deletes the row".to_string()),
        "{:?}",
        applied.rows
    );
    let alone = apply(&archive(), &[rows_mod("b", DELETE_200)]);
    assert!(alone.refused.is_empty());
    assert_eq!(alone.entries[&64], applied.entries[&64]);
}

#[test]
fn a_later_replace_wins_over_a_delete_of_the_same_row() {
    let applied = apply(&archive(), &[rows_mod("a", DELETE_200), rows_mod("b", POWER_A)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let hits = &applied.entries[&64];
    assert_eq!(count(hits), 3);
    assert_eq!(&row(hits, 16, 96, 1)[..2], &[0x200, 99]);
    assert!(
        applied.rows.contains(&"later wins: b overrides a in table 64 key {w0=0x200}: a deletes the row, b replaces w1, so the row stays".to_string()),
        "{:?}",
        applied.rows
    );
}

#[test]
fn different_rows_added_under_one_key_refuse_only_the_later_mods_table_edits() {
    let add = |w1: u32| {
        format!("[[row]]\ntable = 63\nop = \"add\"\nkey = {{ w0 = 0x950 }}\nrow = [0x950, {w1}, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]\n")
    };
    let applied = apply(&archive(), &[rows_mod("b", &add(2)), rows_mod("a", &add(1)), rows_mod("c", POWER_A)]);
    assert_eq!(refused_ids(&applied), vec!["b"]);
    let reason = &applied.refused[0].1;
    assert!(reason.contains("a and b add different rows") && reason.contains("a stays applied"), "{reason}");
    assert!(reason.contains("refused edits: table 63 add key {w0=0x950}"), "{reason}");
    assert_eq!(applied.applied, vec!["a", "b", "c"], "b keeps its other edits and is not switched off");
    let e63 = &applied.entries[&63];
    assert_eq!(count(e63), 2);
    assert_eq!(&row(e63, 16, 48, 1)[..2], &[0x950, 1]);
}

#[test]
fn form_groups_effects_skills_and_growth() {
    let linkdata = archive();
    let body = r#"[[row]]
table = 67
op = "add"
key = { w0 = 1, w1 = 15 }
row = [1, 15, 0, 0]

[[row]]
table = 67
op = "add"
key = { w0 = 3, w1 = 1 }
row = [3, 1, 0, 0]

[[row]]
table = 3360
op = "replace"
key = { row = 1 }
was = { w2 = 0x3f800000 }
set = { w2 = 0x41800000 }

[[row]]
table = 3360
op = "add"
key = { row = 2 }
row = [0x2ffff, 0, 0x3f800000, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]

[[row]]
table = 0
op = "replace"
key = { w0 = 3 }
was = { w1 = 103 }
set = { w1 = 5 }

[[row]]
table = 17
op = "replace"
key = { w0 = 7190 }
was = { w1 = 0xffffffff }
set = { w1 = 4 }
"#;
    let applied = apply(&linkdata, &[rows_mod("a", body)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let groups: Vec<(u32, u32)> = (0..5).map(|i| { let r = row(&applied.entries[&67], 16, 16, i); (r[0], r[1]) }).collect();
    assert_eq!(groups, vec![(1, 10), (1, 20), (1, 15), (2, 10), (3, 1)]);
    let effects = &applied.entries[&3360];
    assert_eq!(count(effects), 3);
    assert_eq!(row(effects, 16, 64, 1)[2], 0x4180_0000);
    assert_eq!(row(effects, 16, 64, 2)[0], 0x2ffff);
    let skills = &applied.entries[&0];
    assert_eq!(skills.len(), linkdata.entry(0).unwrap().len());
    assert_eq!(row(skills, 0, SKILL_ROW_SIZE, 3)[1], 5);
    assert_eq!(&skills[skills.len() - 12..], &[0xee; 12]);
    let growth = &applied.entries[&17];
    assert_eq!(row(growth, GROWTH_NODES_START, GROWTH_NODE_SIZE, 7190)[1], 4);
    assert_eq!(growth.len(), linkdata.entry(17).unwrap().len());
}

#[test]
fn unsupported_tables_and_ops_are_refused() {
    let name = "[[row]]\ntable = 31\nop = \"replace\"\nkey = { w0 = 1 }\nwas = { w1 = 0 }\nset = { w1 = 1 }\n";
    let applied = apply(&archive(), &[rows_mod("a", name)]);
    assert!(applied.refused[0].1.starts_with("table 31 takes no row patches"));
    let add0 = "[[row]]\ntable = 0\nop = \"add\"\nkey = { w0 = 8 }\nrow = [8, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]\n";
    let applied = apply(&archive(), &[rows_mod("a", add0)]);
    assert_eq!(
        applied.refused[0].1,
        "table 0 takes replaces only; refused edits: table 0 add key {w0=0x8}"
    );
}

#[test]
fn split_tables_output_parses() {
    let text = "# comment\n[mod]\nid = \"chopper\"\nname = \"c\"\ncreator = \"t\"\n\n[[row]]\ntable = 59\nop = \"replace\"\nkey = { w0 = 0x1ab9 }\nwas = { w13 = 0x41f00000, w44 = 0x0 }\nset = { w13 = 0x41800000, w44 = 0x10 }\nseen_in = [\"entry 73 section 1 row 273 word 0\"]\nalso_used_by = [69]\n";
    let recipe = Recipe::parse(text).unwrap();
    assert_eq!(recipe.row.len(), 1);
    assert_eq!(recipe.row_tables().into_iter().collect::<Vec<_>>(), vec![59]);
    assert!(recipe.entries_read().is_empty());
}

fn build_error(body: &str) -> String {
    let config = BuildConfig { layout: Layout::Patch, shared_id: "shared".to_string() };
    match build(&archive(), &[rows_mod("a", body)], &config) {
        Ok(_) => panic!("built: {body}"),
        Err(error) => error,
    }
}

#[test]
fn build_refuses_a_table_not_in_the_spec() {
    let error = build_error("[[row]]\ntable = 999\nop = \"add\"\nkey = {}\nrow = [1]\n");
    assert!(error.starts_with("a: table 999 takes no row patches (supported: "), "{error}");
}

#[test]
fn build_refuses_an_op_the_spec_does_not_allow() {
    let error = build_error("[[row]]\ntable = 39\nop = \"replace\"\nkey = {}\nset = { w1 = 1 }\n");
    assert_eq!(error, "a: table 39 takes no replace");
}

#[test]
fn build_refuses_a_key_field_the_spec_does_not_allow() {
    let error = build_error("[[row]]\ntable = 64\nop = \"replace\"\nkey = { w3 = 0x200 }\nwas = { w1 = 50 }\nset = { w1 = 99 }\n");
    assert_eq!(error, "a: table 64: key field \"w3\" is not one of w0");
}

#[test]
fn build_refuses_a_blocks_or_parts_op_on_a_rows_table() {
    let error = build_error("[[row]]\ntable = 64\nop = \"name_set\"\nkey = {}\nindex = 0\nname = \"x\"\n");
    assert_eq!(error, "a: table 64 takes no name_set; it is a rows table, and name_set works on name blocks");
    let error = build_error("[[row]]\ntable = 64\nop = \"replace\"\nkey = { part = \"head\" }\nwas = { w1 = 50 }\nset = { w1 = 99 }\n");
    assert_eq!(error, "a: table 64: key field \"part\" is not part of a rows table patch");
}

#[test]
fn build_refuses_a_need_that_does_not_match() {
    let error = build_error(&format!("{POWER_A}\n[[need]]\ntable = 64\nkey = {{ w0 = 0x300 }}\nwas = {{ w1 = 81 }}\n"));
    assert_eq!(error, "a: need table 64 key {w0=0x300} w1: expected 0x51, found 0x50");
}

#[test]
fn build_pins_every_row_and_need_table() {
    let linkdata = archive();
    let body = format!("{POWER_A}\n[[need]]\ntable = 59\nkey = {{ w0 = 0x20 }}\n");
    let config = BuildConfig { layout: Layout::Patch, shared_id: "shared".to_string() };
    let result = build(&linkdata, &[rows_mod("a", &body)], &config).unwrap();
    let edits = &result.mods[0].files.iter().find(|(name, _)| name == "edits.toml").unwrap().1;
    let text = String::from_utf8(edits.clone()).unwrap();
    for entry in [59, 64] {
        let pin = format!("{entry} = 0x{:08x}\n", entry_crc(&linkdata.entry(entry).unwrap()));
        assert!(text.contains(&pin), "{text}");
    }
}

#[test]
fn the_log_lists_written_refused_and_overridden_edits_per_mod() {
    let clashing = POWER_A.replace("set = { w1 = 99 }", "set = { w1 = 77 }");
    let stale = POWER_A.replace("0x200", "0x300").replace("w1 = 50", "w1 = 81");
    let applied = apply(&archive(), &[rows_mod("c", &stale), rows_mod("b", &clashing), rows_mod("a", POWER_A)]);
    assert_eq!(
        log_lines(&applied),
        vec![
            "a: written table 64 replace key {w0=0x200} row 1",
            "a: summary written=1 refused=0 overridden=0 entries=64",
            "b: written table 64 replace key {w0=0x200} row 1",
            "b: later wins: b overrides a in table 64 key {w0=0x200} w1: 0x63 -> 0x4d",
            "b: summary written=1 refused=0 overridden=1 entries=64",
            "c: refused table 64 key {w0=0x300} w1: expected 0x51, found 0x50; refused edits: table 64 replace key {w0=0x300}",
            "c: summary written=0 refused=1 overridden=0 entries=none",
        ]
    );
}

const TYPE_ROWS_COPY: &str = r#"[[row]]
table = 278
op = "add"
key = { row = 2 }
copy_of = { table = 569, key = { row = 1 } }

[[row]]
table = 278
op = "add"
key = { row = 3 }
copy_of = { table = 569, key = { row = 2 } }
set = { w19 = 10 }
"#;

#[test]
fn type_rows_take_copied_rows_appended_in_order() {
    let linkdata = archive();
    let applied = apply(&linkdata, &[rows_mod("a", TYPE_ROWS_COPY)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    let target = &applied.entries[&278];
    let roger = linkdata.entry(569).unwrap();
    let vanilla = linkdata.entry(278).unwrap();
    assert_eq!(count(target), 4);
    assert_eq!(&target[16..16 + 2 * 96], &vanilla[16..16 + 2 * 96]);
    assert_eq!(row(target, 16, 96, 2), row(&roger, 16, 96, 1));
    let mut changed = row(&roger, 16, 96, 2);
    changed[19] = 10;
    assert_eq!(row(target, 16, 96, 3), changed);
    assert!(!applied.entries.contains_key(&569));
}

#[test]
fn type_row_adds_out_of_order_or_mixed_are_refused() {
    let linkdata = archive();
    let reason = |body: &str| {
        let applied = apply(&linkdata, &[rows_mod("a", body)]);
        applied.refused.first().map(|(_, reason)| reason.clone()).unwrap_or_default()
    };
    let gap = "[[row]]\ntable = 278\nop = \"add\"\nkey = { row = 3 }\ncopy_of = { table = 569, key = { row = 1 } }\n";
    assert!(reason(gap).contains("rows are appended at row = 2 in order with no gap; this mod adds row = 3"), "{}", reason(gap));
    let inside = "[[row]]\ntable = 278\nop = \"add\"\nkey = { row = 1 }\ncopy_of = { table = 569, key = { row = 1 } }\n";
    assert!(reason(inside).contains("rows are appended from row = 2"), "{}", reason(inside));
    let both = format!("[[row]]\ntable = 278\nop = \"add\"\nkey = {{ row = 2 }}\ncopy_of = {{ table = 569, key = {{ row = 1 }} }}\nrow = [{}]\n", vec!["0"; 24].join(", "));
    assert!(reason(&both).contains("add takes row or copy_of, not both"), "{}", reason(&both));
    let set_alone = format!("[[row]]\ntable = 278\nop = \"add\"\nkey = {{ row = 2 }}\nrow = [{}]\nset = {{ w1 = 1 }}\n", vec!["0"; 24].join(", "));
    assert!(reason(&set_alone).contains("an add's set is applied to a copy_of row only"), "{}", reason(&set_alone));
    let missing = "[[row]]\ntable = 278\nop = \"add\"\nkey = { row = 2 }\ncopy_of = { table = 569, key = { row = 9 } }\n";
    assert!(reason(missing).contains("table 569 key {row=0x9}: no such row in the base"), "{}", reason(missing));
}

#[test]
fn a_patch_build_pins_the_copy_source() {
    let config = BuildConfig { layout: Layout::Patch, shared_id: "shared".to_string() };
    let linkdata = archive();
    let built = build(&linkdata, &[rows_mod("a", TYPE_ROWS_COPY)], &config).unwrap();
    let edits = built.mods[0].files.iter().find(|(name, _)| name == "edits.toml").unwrap();
    let text = String::from_utf8(edits.1.clone()).unwrap();
    assert!(text.contains(&format!("569 = 0x{:08x}", entry_crc(&linkdata.entry(569).unwrap()))), "{text}");
    assert!(text.contains(&format!("278 = 0x{:08x}", entry_crc(&linkdata.entry(278).unwrap()))), "{text}");
}
