use oppw4_modkit::{
    build::{build, BuildConfig, BuildResult, Layout},
    container::LinkData,
    recipe::Recipe,
    tables::{
        FormGroups, EFFECT_ROW_SIZE, EFFECT_ROWS, EFFECT_START, GROWTH_NODES_START,
        GROWTH_NODE_COUNT, GROWTH_NODE_SIZE, SKILL19_ROW_SIZE, SKILL19_ROWS, SKILL_ROW_SIZE,
    },
};

const SKILL_ROWS: usize = 40;

fn put(bytes: &mut [u8], offset: usize, value: u32) {
    bytes[offset..offset + 4].copy_from_slice(&value.to_le_bytes());
}

fn skills() -> Vec<u8> {
    let mut bytes = vec![0u8; SKILL_ROWS * SKILL_ROW_SIZE];
    for row in 0..SKILL_ROWS {
        let base = row * SKILL_ROW_SIZE;
        put(&mut bytes, base, row as u32);
        put(&mut bytes, base + 4, 100 + row as u32);
        put(&mut bytes, base + 8, 1000 + row as u32);
        bytes[base + 0x0c] = row as u8;
        bytes[base + 0x0e] = 0x33;
    }
    bytes
}

fn growth() -> Vec<u8> {
    let mut bytes = vec![0xffu8; GROWTH_NODES_START + GROWTH_NODE_COUNT * GROWTH_NODE_SIZE];
    for node in 0..GROWTH_NODE_COUNT {
        put(
            &mut bytes,
            GROWTH_NODES_START + node * GROWTH_NODE_SIZE,
            node as u32,
        );
    }
    for (node, map, row, cap) in [(0, 1, 3, 3u8), (1, 1, 4, 3), (2, 61, 30, 2), (3, 61, 31, 2)] {
        let base = GROWTH_NODES_START + node * GROWTH_NODE_SIZE;
        put(&mut bytes, base + 4, map);
        put(&mut bytes, base + 0x10, row);
        bytes[base + 0x38] = cap - 2;
        bytes[base + 0x39] = cap;
    }
    bytes
}

fn groups() -> Vec<u8> {
    let rows: [[u32; 4]; 3] = [[500, 1, 0, 0], [713, 0x45, 0, 0], [800, 2, 0, 0]];
    let mut bytes = Vec::new();
    for value in [rows.len() as u32, 7, 8, 9] {
        bytes.extend_from_slice(&value.to_le_bytes());
    }
    for row in rows {
        for value in row {
            bytes.extend_from_slice(&value.to_le_bytes());
        }
    }
    bytes
}

const HIT_MOVES: [u32; 3] = [0x100, 0x4c90, 0x4c9a];

fn hits() -> Vec<u8> {
    let mut bytes = vec![0u8; 16 + HIT_MOVES.len() * 96];
    put(&mut bytes, 0, HIT_MOVES.len() as u32);
    for (row, id) in HIT_MOVES.iter().enumerate() {
        let base = 16 + row * 96;
        put(&mut bytes, base, *id);
        put(&mut bytes, base + 20 * 4, 0x8);
    }
    bytes
}

const ATTACK_IDS: [u32; 2] = [0x48bd, 0x48c7];

fn attacks() -> Vec<u8> {
    let mut bytes = vec![0u8; 16 + ATTACK_IDS.len() * 192];
    put(&mut bytes, 0, ATTACK_IDS.len() as u32);
    for (row, id) in ATTACK_IDS.iter().enumerate() {
        let base = 16 + row * 192;
        put(&mut bytes, base, *id);
        put(&mut bytes, base + 10 * 4, 0x3f80_0000);
    }
    bytes
}

const LAUNCHES: [[u32; 3]; 3] = [[0x48bd, 0, 0x700], [0x48bd, 1, 0x701], [0x48c7, 0, 0x702]];

fn launches() -> Vec<u8> {
    let mut bytes = vec![0u8; 16 + LAUNCHES.len() * 48];
    put(&mut bytes, 0, LAUNCHES.len() as u32);
    for (row, [attack, index, launched]) in LAUNCHES.iter().enumerate() {
        let base = 16 + row * 48;
        put(&mut bytes, base, *attack);
        put(&mut bytes, base + 4, *index);
        put(&mut bytes, base + 12, *launched);
    }
    bytes
}

fn skill19() -> Vec<u8> {
    let mut bytes = vec![0u8; SKILL19_ROWS * SKILL19_ROW_SIZE];
    for row in 0..SKILL19_ROWS {
        let base = row * SKILL19_ROW_SIZE;
        let id = if row == 100 { 0 } else { row as u16 };
        for at in [0, 2, 4] {
            bytes[base + at..base + at + 2].copy_from_slice(&id.to_le_bytes());
        }
        let effect = if row == 7 || row == 9 { 0xffff } else { 140 + row as u16 };
        bytes[base + 6..base + 8].copy_from_slice(&effect.to_le_bytes());
        bytes[base + 8] = 4;
        bytes[base + 9] = 2;
        bytes[base + 10] = 1;
        bytes[base + 11] = if effect == 0xffff { 0xff } else { 1 };
    }
    bytes
}

fn effects() -> Vec<u8> {
    let mut bytes = Vec::new();
    bytes.extend_from_slice(&(EFFECT_ROWS as u32).to_le_bytes());
    bytes.extend_from_slice(&[0u8; 12]);
    for row in 0..EFFECT_ROWS {
        for cell in 0..5 {
            bytes.extend_from_slice(&((row * 10) as u16 + cell as u16).to_le_bytes());
        }
        bytes.extend_from_slice(&[0u8; 6]);
        for cell in 0..5 {
            bytes.extend_from_slice(&((row * 10) as u16 + 5 + cell as u16).to_le_bytes());
        }
        bytes.extend_from_slice(&[0u8; 6]);
    }
    bytes
}

fn moveset(extra_key: u32) -> Vec<u8> {
    let sizes = oppw4_modkit::moveset::RECORD_SIZES;
    let mut sections = Vec::new();
    for (index, size) in sizes.iter().enumerate() {
        let mut section = Vec::new();
        let records: Vec<u32> = if *size == 0 {
            vec![]
        } else {
            vec![0x10, 0x20 + extra_key, 0x30]
        };
        for value in [records.len() as u32, 0, 0, 0] {
            section.extend_from_slice(&value.to_le_bytes());
        }
        for key in records {
            let mut record = vec![0u8; *size];
            let key_at = if index == 4 { 4 } else { 0 };
            record[key_at..key_at + 4].copy_from_slice(&key.to_le_bytes());
            if index == 1 {
                record[52..56].copy_from_slice(&key.to_le_bytes());
            }
            section.extend_from_slice(&record);
        }
        sections.push(section);
    }
    let mut out = Vec::new();
    let mut position = 4 + 4 * sections.len() + 4;
    out.extend_from_slice(&(sections.len() as u32).to_le_bytes());
    for section in &sections {
        out.extend_from_slice(&(position as u32).to_le_bytes());
        position += section.len();
    }
    out.extend_from_slice(&0u32.to_le_bytes());
    for section in &sections {
        out.extend_from_slice(section);
    }
    out
}

fn archive() -> LinkData {
    let mut payloads = vec![Vec::new(); 70];
    payloads[0] = skills();
    payloads[17] = growth();
    payloads[19] = skill19();
    payloads[50] = effects();
    payloads[59] = attacks();
    payloads[60] = launches();
    payloads[61] = words(&[1, 0, 0, 0, 0x48c7, 0, 0x3d57, 0]);
    payloads[62] = words(&[3, 0, 0, 0, 0x600, 0, 0x105, 0, 0x48bd, 0, 0x67, 0, 0x48bd, 1, 0xa4, 0]);
    let mut e63 = words(&[1, 0, 0, 0, 0x900]);
    e63.resize(16 + 48, 0);
    payloads[63] = e63;
    payloads[64] = hits();
    payloads[67] = groups();
    payloads[68] = moveset(0);
    payloads[69] = moveset(1);
    let table_end = 0x10 + payloads.len() * 0x10;
    let mut bytes = vec![0u8; table_end.next_multiple_of(0x100)];
    put(&mut bytes, 0, oppw4_modkit::container::LINKDATA_MAGIC);
    put(&mut bytes, 4, payloads.len() as u32);
    for (index, payload) in payloads.iter().enumerate() {
        let offset = bytes.len();
        let entry = 0x10 + index * 0x10;
        put(&mut bytes, entry, (offset / 0x100) as u32);
        put(&mut bytes, entry + 8, payload.len() as u32);
        bytes.extend_from_slice(payload);
        bytes.resize(bytes.len().next_multiple_of(0x100), 0);
    }
    LinkData::from_bytes(bytes).unwrap()
}

fn words(values: &[u32]) -> Vec<u8> {
    values.iter().flat_map(|value| value.to_le_bytes()).collect()
}

fn recipe(text: &str) -> Recipe {
    Recipe::parse(text).unwrap()
}

fn split(recipes: &[Recipe]) -> Result<BuildResult, String> {
    build(
        &archive(),
        recipes,
        &BuildConfig {
            layout: Layout::Split,
            shared_id: "shared".to_string(),
        },
    )
}

fn shared_recipe(id: &str, body: &str) -> Recipe {
    recipe(&format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"luffy_oni\"]\n\n{body}"
    ))
}

fn file<'a>(result: &'a BuildResult, id: &str, name: &str) -> &'a [u8] {
    let module = result.mods.iter().find(|module| module.id == id).unwrap();
    &module
        .files
        .iter()
        .find(|(file, _)| file == name)
        .unwrap()
        .1
}

fn hex_payload(lua: &[u8]) -> Vec<u8> {
    let text = std::str::from_utf8(lua).unwrap();
    let hex = text
        .strip_prefix("return \"")
        .unwrap()
        .strip_suffix("\"\n")
        .unwrap();
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).unwrap())
        .collect()
}

#[test]
fn refuses_two_recipes_copying_different_rows_into_one_row() {
    let a = shared_recipe("a", "[[shared.skill_copy]]\nfrom = 3\nto = 30\n");
    let b = shared_recipe("b", "[[shared.skill_copy]]\nfrom = 5\nto = 30\n");
    let error = split(&[a, b]).unwrap_err();
    assert!(error.starts_with("conflict in entry 0"), "{error}");
    assert!(
        error.contains("a (row 30 <- row 3)") && error.contains("b (row 30 <- row 5)"),
        "{error}"
    );
}

#[test]
fn refuses_a_set_that_overlaps_another_recipes_copy() {
    let a = shared_recipe("a", "[[shared.skill_copy]]\nfrom = 3\nto = 30\n");
    let b = shared_recipe(
        "b",
        "[[shared.skill_set]]\nrow = 30\nset = { charge = 999 }\n",
    );
    assert!(split(&[a, b]).unwrap_err().contains("conflict in entry 0"));
}

#[test]
fn refuses_conflicting_growth_caps() {
    let a = shared_recipe(
        "a",
        "[[shared.growth_set]]\nnode = { map = 61, skill_row = 30 }\nset = { cap = 3 }\n",
    );
    let b = shared_recipe(
        "b",
        "[[shared.growth_set]]\nnode = { map = 61, skill_row = 30 }\nset = { cap = 4 }\n",
    );
    assert!(split(&[a, b]).unwrap_err().contains("conflict in entry 17"));
}

#[test]
fn refuses_two_recipes_replacing_one_moveset() {
    let body = "[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.set]]\nsection = 0\nwhere = { w0 = 0x10 }\nset = { w3 = 1 }\n";
    let a = recipe(&format!(
        "[mod]\nid = \"a\"\nname = \"a\"\ncreator = \"t\"\n\n{body}"
    ));
    let b = recipe(&format!(
        "[mod]\nid = \"b\"\nname = \"b\"\ncreator = \"t\"\n\n{body}"
    ));
    assert!(split(&[a, b])
        .unwrap_err()
        .contains("both replace moveset entry 69"));
}

#[test]
fn merges_identical_and_disjoint_edits() {
    let a = shared_recipe(
        "a",
        "[[shared.skill_copy]]\nfrom = 3\nto = 30\n\n[[shared.form_group]]\ngroup = 713\nactor = 0x22e\n",
    );
    let b = shared_recipe(
        "b",
        "[[shared.skill_copy]]\nfrom = 3\nto = 30\n\n[[shared.skill_set]]\nrow = 31\nset = { charge = 7 }\n\n[[shared.form_group]]\ngroup = 713\nactor = 0x22e\n\n[[shared.form_group]]\ngroup = 500\nactor = 9\n",
    );
    let result = split(&[b, a]).unwrap();
    assert_eq!(result.mods.len(), 1, "no movesets, so only the shared mod");
    let vanilla = skills();
    let merged = hex_payload(file(&result, "shared", "entry0.lua"));
    let row =
        |bytes: &[u8], row: usize| bytes[row * SKILL_ROW_SIZE..(row + 1) * SKILL_ROW_SIZE].to_vec();
    let mut expected = row(&vanilla, 3);
    expected[0..4].copy_from_slice(&30u32.to_le_bytes());
    expected[0x0c] = 30;
    assert_eq!(
        row(&merged, 30),
        expected,
        "index, slot index and owner kept, the rest copied"
    );
    assert_eq!(
        u32::from_le_bytes(merged[31 * SKILL_ROW_SIZE + 4..][..4].try_into().unwrap()),
        7
    );
    let groups = FormGroups::parse(&hex_payload(file(&result, "shared", "entry67.lua"))).unwrap();
    let rows: Vec<(u32, u32)> = groups
        .rows
        .iter()
        .map(|row| (row.group, row.actor))
        .collect();
    assert_eq!(
        rows,
        vec![(500, 1), (500, 9), (713, 0x45), (713, 0x22e), (800, 2)]
    );
    assert_eq!(groups.head_rest, [7, 8, 9]);
    assert!(file(&result, "shared", "mod.toml").starts_with(b"[mod]\nid = \"shared\"\n"));
    assert!(
        result.mods[0]
            .files
            .iter()
            .all(|(name, _)| name != "entry17.lua"),
        "entry 17 untouched, not shipped"
    );
}

#[test]
fn growth_copy_moves_cap_bytes_only() {
    let a = shared_recipe("a", "[[shared.growth_copy]]\nfrom = { map = 1, skill_row = 4 }\nto = { map = 61, skill_row = 30 }\n");
    let result = split(&[a]).unwrap();
    let vanilla = growth();
    let merged = hex_payload(file(&result, "shared", "entry17.lua"));
    let node2 = GROWTH_NODES_START + 2 * GROWTH_NODE_SIZE;
    assert_eq!(&merged[node2 + 0x38..node2 + 0x3a], &[1, 3]);
    let differ: Vec<usize> = (0..vanilla.len())
        .filter(|&at| vanilla[at] != merged[at])
        .collect();
    assert_eq!(differ, vec![node2 + 0x38, node2 + 0x39]);
}

#[test]
fn moveset_copy_and_set_in_split_layout() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"luffy\"]\n\n[[moveset.copy_records]]\nfrom_entry = 68\nkeys = [0x20]\n\n[[moveset.set]]\nsection = 0\nwhere = { w0 = [0x10, 0x30] }\nset = { w3 = 0x99 }\n\n[shared]\nregister_on = [\"luffy_oni\"]\n\n[[shared.form_group]]\ngroup = 713\nactor = 1\n",
    );
    let result = split(&[a]).unwrap();
    let ids: Vec<&str> = result
        .mods
        .iter()
        .map(|module| module.id.as_str())
        .collect();
    assert_eq!(ids, vec!["a", "shared"]);
    let lua = std::str::from_utf8(file(&result, "a", "mod.lua")).unwrap();
    assert_eq!(
        lua,
        "local oppw4_modkit = require(\"oppw4_modkit\")\n\nlocal moveset = oppw4_modkit.moveset_file(\"a.lua\")\n\ncharacter.find(\"luffy\"):replace_movesets(moveset)\n"
    );
    let shared_lua = std::str::from_utf8(file(&result, "shared", "mod.lua")).unwrap();
    assert!(shared_lua.contains("register(\"entry 67\", { \"luffy_oni\" }, {"));
    assert!(!shared_lua.contains("entry 0\""));
    let moveset = oppw4_modkit::moveset::Moveset::parse(file(&result, "a", "a.bin")).unwrap();
    let s1 = moveset.table(1).unwrap();
    let keys: Vec<u32> = s1
        .records
        .iter()
        .map(|r| oppw4_modkit::moveset::word(r, 0))
        .collect();
    assert_eq!(
        keys,
        vec![0x10, 0x20, 0x21, 0x30],
        "entry 68's 0x20 inserted in key order"
    );
    let s0 = moveset.table(0).unwrap();
    let linked: Vec<u32> = s0
        .records
        .iter()
        .map(|r| oppw4_modkit::moveset::word(r, 3))
        .collect();
    assert_eq!(linked, vec![0x99, 0, 0x99]);
    assert!(
        moveset.table(7).unwrap().records.len() == 3,
        "unkeyed section 7 not copied into"
    );
}

#[test]
fn refuses_copy_of_keys_already_present() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.copy_records]]\nfrom_entry = 68\nkeys = [0x10]\n",
    );
    assert!(split(&[a])
        .unwrap_err()
        .contains("already has records for 0x10"));
}

#[test]
fn appends_a_record_to_a_key_that_has_rows() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.add_record]]\nsection = 3\nwords = [0x10, 1, 0x99, 0, 1, 0, 0, 0]\nappend = true\n",
    );
    let result = split(&[a]).unwrap();
    let moveset = oppw4_modkit::moveset::Moveset::parse(file(&result, "a", "a.bin")).unwrap();
    let s3 = moveset.table(3).unwrap();
    let rows: Vec<(u32, u32, u32)> = s3
        .records
        .iter()
        .map(|r| {
            (
                oppw4_modkit::moveset::word(r, 0),
                oppw4_modkit::moveset::word(r, 1),
                oppw4_modkit::moveset::word(r, 2),
            )
        })
        .collect();
    assert_eq!(
        rows,
        vec![(0x10, 0, 0), (0x10, 1, 0x99), (0x21, 0, 0), (0x30, 0, 0)],
        "appended after the key's last row"
    );
}

#[test]
fn refuses_an_appended_record_whose_index_is_taken() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.add_record]]\nsection = 3\nwords = [0x10, 0, 0x99, 0, 1, 0, 0, 0]\nappend = true\n",
    );
    assert!(split(&[a]).unwrap_err().contains("with word 1 = 0x0"));
}

#[test]
fn refuses_an_added_record_for_a_present_key_without_append() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.add_record]]\nsection = 3\nwords = [0x10, 1, 0x99, 0, 1, 0, 0, 0]\n",
    );
    assert!(split(&[a]).unwrap_err().contains("already has records for 0x10"));
}

#[test]
fn refuses_a_set_that_matches_nothing() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.set]]\nsection = 12\nwhere = { w6 = 0x264 }\nset = { w6 = 0x262 }\n",
    );
    assert!(split(&[a]).unwrap_err().contains("no record matches"));
}

#[test]
fn rejects_unknown_recipe_keys_and_fields() {
    assert!(Recipe::parse("[mod]\nid = \"a\"\nname = \"a\"\ncreator = \"t\"\ntypo = 1\n").is_err());
    let a = shared_recipe("a", "[[shared.skill_set]]\nrow = 3\nset = { chrage = 1 }\n");
    assert!(split(&[a]).unwrap_err().contains("no field \"chrage\""));
}

fn hit_word(bytes: &[u8], row: usize, word: usize) -> u32 {
    let at = 16 + row * 96 + word * 4;
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[test]
fn hit_bits_from_two_recipes_merge() {
    let a = shared_recipe(
        "a",
        "[[shared.hit_bits]]\nmove = 0x4c90\nword = 20\nset = [21]\n",
    );
    let b = shared_recipe(
        "b",
        "[[shared.hit_bits]]\nmove = 0x4c90\nword = 20\nset = [5, 21]\n\n[[shared.hit_bits]]\nmove = 0x4c9a\nword = 20\nclear = [3]\n",
    );
    let result = split(&[b, a]).unwrap();
    let vanilla = hits();
    let merged = hex_payload(file(&result, "shared", "entry64.lua"));
    assert_eq!(hit_word(&merged, 1, 20), 0x200028);
    assert_eq!(hit_word(&merged, 2, 20), 0);
    let differ: Vec<usize> = (0..vanilla.len())
        .filter(|&at| vanilla[at] != merged[at])
        .collect();
    assert_eq!(differ, vec![16 + 96 + 80, 16 + 96 + 82, 16 + 192 + 80]);
    let lua = std::str::from_utf8(file(&result, "shared", "mod.lua")).unwrap();
    assert!(lua.contains("local hits = \""), "{lua}");
    assert!(
        lua.contains("register(\"entry 64\", { \"luffy_oni\" }, {"),
        "{lua}"
    );
}

#[test]
fn refuses_a_hit_bit_one_recipe_sets_and_another_clears() {
    let a = shared_recipe(
        "a",
        "[[shared.hit_bits]]\nmove = 0x4c90\nword = 20\nset = [21]\n",
    );
    let b = shared_recipe(
        "b",
        "[[shared.hit_bits]]\nmove = 0x4c90\nword = 20\nclear = [21]\n",
    );
    let error = split(&[a, b]).unwrap_err();
    assert!(
        error.starts_with("conflict in entry 64 at byte 0xc0 bit 21: a (move 0x4c90 word 20 set 21) sets it, b (move 0x4c90 word 20 clear 21) clears it"),
        "{error}"
    );
}

#[test]
fn refuses_bad_hit_bit_edits() {
    for (body, message) in [
        (
            "move = 0x9999\nword = 20\nset = [21]",
            "0 rows for move 0x9999",
        ),
        ("move = 0x4c90\nword = 0\nset = [21]", "word 0 is not 1..23"),
        (
            "move = 0x4c90\nword = 24\nset = [21]",
            "word 24 is not 1..23",
        ),
        (
            "move = 0x4c90\nword = 20\nset = [32]",
            "bit 32 is not 0..31",
        ),
        ("move = 0x4c90\nword = 20", "no bits to set or clear"),
        (
            "move = 0x4c90\nword = 20\nset = [3]\nclear = [3]",
            "bit 3 is both set and cleared",
        ),
    ] {
        let a = shared_recipe("a", &format!("[[shared.hit_bits]]\n{body}\n"));
        let error = split(&[a]).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
}

fn attack_word(bytes: &[u8], row: usize, word: usize) -> u32 {
    let at = 16 + row * 192 + word * 4;
    u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap())
}

#[test]
fn attack_sets_from_two_recipes_merge() {
    let a = shared_recipe(
        "a",
        "[[shared.attack_set]]\nattack = 0x48bd\nset = { w10 = 0x3fa00000 }\n",
    );
    let b = shared_recipe(
        "b",
        "[[shared.attack_set]]\nattack = 0x48bd\nset = { w10 = 0x3fa00000 }\n\n[[shared.attack_set]]\nattack = 0x48c7\nset = { w10 = 0x40000000, w4 = 6 }\n",
    );
    let result = split(&[b, a]).unwrap();
    let vanilla = attacks();
    let merged = hex_payload(file(&result, "shared", "entry59.lua"));
    assert_eq!(merged.len(), vanilla.len());
    assert_eq!(attack_word(&merged, 0, 10), 0x3fa0_0000);
    assert_eq!(attack_word(&merged, 1, 10), 0x4000_0000);
    assert_eq!(attack_word(&merged, 1, 4), 6);
    for (row, word) in [(0, 0), (1, 0)] {
        assert_eq!(attack_word(&merged, row, word), attack_word(&vanilla, row, word));
    }
    let lua = std::str::from_utf8(file(&result, "shared", "mod.lua")).unwrap();
    assert!(lua.contains("local attacks = \""), "{lua}");
    assert!(lua.contains("register(\"entry 59\", { \"luffy_oni\" }, {"), "{lua}");
}

#[test]
fn refuses_two_recipes_setting_one_attack_word_differently() {
    let a = shared_recipe(
        "a",
        "[[shared.attack_set]]\nattack = 0x48bd\nset = { w10 = 0x3fa00000 }\n",
    );
    let b = shared_recipe(
        "b",
        "[[shared.attack_set]]\nattack = 0x48bd\nset = { w10 = 0x40000000 }\n",
    );
    let error = split(&[a, b]).unwrap_err();
    assert!(
        error.starts_with("conflict in entry 59 at byte 0x3a: a (attack 0x48bd w10 = 0x3fa00000) writes 0xa0, b (attack 0x48bd w10 = 0x40000000) writes 0x00"),
        "{error}"
    );
}

#[test]
fn refuses_bad_attack_sets() {
    for (body, message) in [
        ("attack = 0x9999\nset = { w10 = 1 }", "0 rows for attack 0x9999"),
        ("attack = 0x48bd\nset = { w0 = 1 }", "word 0 is not 1..47"),
        ("attack = 0x48bd\nset = { w48 = 1 }", "word 48 is not 1..47"),
        ("attack = 0x48bd\nset = {}", "no words to set"),
        ("attack = 0x48bd\nset = { f10 = 1 }", "is not a word name"),
    ] {
        let a = shared_recipe("a", &format!("[[shared.attack_set]]\n{body}\n"));
        let error = split(&[a]).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn patch_apply_gives_the_same_entry_59_as_a_full_build() {
    let text = "[mod]\nid = \"k\"\nname = \"k\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.set]]\nsection = 5\nwhere = { w0 = 0x21 }\nset = { w5 = 0x3f99999a }\n\n[shared]\nregister_on = [\"x\"]\n\n[[shared.attack_set]]\nattack = 0x48c7\nset = { w10 = 0x3fa00000 }\n";
    let linkdata = archive();
    let full = split(&[recipe(text)]).unwrap();
    let patch = build(
        &linkdata,
        &[recipe(text)],
        &BuildConfig {
            layout: Layout::Patch,
            shared_id: "shared".to_string(),
        },
    )
    .unwrap();
    let edits = std::str::from_utf8(file(&patch, "k", "edits.toml")).unwrap();
    assert!(edits.contains("59 = 0x"), "{edits}");
    let applied = oppw4_modkit::build::apply(&linkdata, &[Recipe::parse(edits).unwrap()]);
    assert_eq!(applied.applied, vec!["k".to_string()], "{:?}", applied.refused);
    assert_eq!(
        applied.entries[&59],
        hex_payload(file(&full, "shared", "entry59.lua"))
    );
    assert_eq!(applied.entries[&69], file(&full, "k", "k.bin"));
}

fn keyed(entry: usize, bytes: &[u8]) -> oppw4_modkit::tables::KeyedRows {
    oppw4_modkit::tables::KeyedRows::parse(entry, bytes).unwrap()
}

fn keys_of(table: &oppw4_modkit::tables::KeyedRows) -> Vec<u32> {
    table
        .rows
        .iter()
        .map(|row| oppw4_modkit::tables::KeyedRows::key(row))
        .collect()
}

fn row_word(row: &[u8], word: usize) -> u32 {
    u32::from_le_bytes(row[word * 4..word * 4 + 4].try_into().unwrap())
}

fn pinned(text: &str) -> Recipe {
    let linkdata = archive();
    let mut out = format!("{text}\n[vanilla]\n");
    for entry in recipe(text).entries_read() {
        let crc = oppw4_modkit::build::entry_crc(&linkdata.entry(entry).unwrap());
        out.push_str(&format!("{entry} = 0x{crc:08x}\n"));
    }
    recipe(&out)
}

fn apply_one(text: &str) -> oppw4_modkit::build::Applied {
    oppw4_modkit::build::apply(&archive(), &[pinned(text)])
}

fn moveset_recipe(id: &str, entry: usize, body: &str) -> String {
    format!(
        "[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"t\"\n\n[moveset]\nentry = {entry}\nregister_on = [\"x\"]\n\n{body}"
    )
}

#[test]
fn row_copy_adds_an_entry_59_row_in_key_order() {
    let a = shared_recipe(
        "a",
        "[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x48c0\nset = { w10 = 0x40000000 }\n",
    );
    let result = split(&[a]).unwrap();
    assert!(result.report.iter().any(|line| line == "entry 59: 2 -> 3 rows"), "{:?}", result.report);
    let bytes = hex_payload(file(&result, "shared", "entry59.lua"));
    let table = keyed(59, &bytes);
    assert_eq!(keys_of(&table), vec![0x48bd, 0x48c0, 0x48c7]);
    assert_eq!(row_word(&bytes, 0), 3, "header count");
    assert_eq!(bytes.len(), 16 + 3 * 192);
    let (source, copy) = (&table.rows[0], &table.rows[1]);
    assert_eq!(row_word(copy, 10), 0x40000000);
    assert_eq!(row_word(source, 10), 0x3f80_0000, "source row unchanged");
    for word in (1..48).filter(|&word| word != 10) {
        assert_eq!(row_word(copy, word), row_word(source, word), "w{word}");
    }
}

#[test]
fn row_copy_and_attack_set_in_one_build() {
    let a = shared_recipe(
        "a",
        "[[shared.attack_set]]\nattack = 0x48c7\nset = { w10 = 0x3fa00000 }\n\n[[shared.row_copy]]\nentry = 59\nfrom = 0x48c7\nto = 0x48d0\n",
    );
    let bytes = hex_payload(file(&split(&[a]).unwrap(), "shared", "entry59.lua"));
    let table = keyed(59, &bytes);
    assert_eq!(keys_of(&table), vec![0x48bd, 0x48c7, 0x48d0]);
    assert_eq!(row_word(&table.rows[1], 10), 0x3fa00000, "set lands on the vanilla row");
    assert_eq!(row_word(&table.rows[2], 10), 0x3f80_0000, "the copy is taken from vanilla");
}

#[test]
fn row_copy_takes_every_entry_60_row_of_an_attack_in_order() {
    let a = shared_recipe(
        "a",
        "[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x48c0\n\n[[shared.row_copy]]\nentry = 60\nfrom = 0x48bd\nto = 0x48c0\nset = { w3 = 0x705 }\n",
    );
    let result = split(&[a]).unwrap();
    assert!(!result.report.iter().any(|line| line.starts_with("warning")), "{:?}", result.report);
    let bytes = hex_payload(file(&result, "shared", "entry60.lua"));
    let table = keyed(60, &bytes);
    assert_eq!(keys_of(&table), vec![0x48bd, 0x48bd, 0x48c0, 0x48c0, 0x48c7]);
    let index: Vec<u32> = table.rows.iter().map(|row| row_word(row, 1)).collect();
    assert_eq!(index, vec![0, 1, 0, 1, 0]);
    let launched: Vec<u32> = table.rows.iter().map(|row| row_word(row, 3)).collect();
    assert_eq!(launched, vec![0x700, 0x701, 0x705, 0x705, 0x702]);
    assert_eq!(row_word(&bytes, 0), 5);
}

#[test]
fn row_copy_into_entry_60_warns_without_an_entry_59_row() {
    let a = shared_recipe("a", "[[shared.row_copy]]\nentry = 60\nfrom = 0x48bd\nto = 0x48c0\n");
    let result = split(&[a]).unwrap();
    assert!(
        result.report.iter().any(|line| line.starts_with("warning: entry 60 rows for 0x48c0")),
        "{:?}",
        result.report
    );
}

#[test]
fn row_copy_adds_an_entry_64_row_and_keeps_bit_edits() {
    let a = shared_recipe(
        "a",
        "[[shared.hit_bits]]\nmove = 0x4c90\nword = 20\nset = [21]\n\n[[shared.row_copy]]\nentry = 64\nfrom = 0x4c90\nto = 0x4c95\nset = { w1 = 99 }\n",
    );
    let bytes = hex_payload(file(&split(&[a]).unwrap(), "shared", "entry64.lua"));
    let table = keyed(64, &bytes);
    assert_eq!(keys_of(&table), vec![0x100, 0x4c90, 0x4c95, 0x4c9a]);
    assert_eq!(row_word(&table.rows[1], 20), 0x8 | 1 << 21);
    assert_eq!(row_word(&table.rows[2], 20), 0x8, "copied from vanilla");
    assert_eq!(row_word(&table.rows[2], 1), 99);
}

#[test]
fn refuses_bad_row_copies() {
    for (body, message) in [
        ("entry = 59\nfrom = 0x9999\nto = 0x48c0", "0 rows for 0x9999"),
        ("entry = 59\nfrom = 0x48bd\nto = 0x48c0\nset = { w0 = 1 }", "word 0 is not 1..47"),
        ("entry = 64\nfrom = 0x4c90\nto = 0x4c95\nset = { w24 = 1 }", "word 24 is not 1..23"),
        ("entry = 60\nfrom = 0x48bd\nto = 0x48c0\nset = { f3 = 1 }", "is not a word name"),
    ] {
        let a = shared_recipe("a", &format!("[[shared.row_copy]]\n{body}\n"));
        let error = split(&[a]).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
    let error = Recipe::parse(
        "[mod]\nid = \"a\"\nname = \"a\"\ncreator = \"t\"\n[shared]\nregister_on = [\"x\"]\n[[shared.row_copy]]\nentry = 65\nfrom = 1\nto = 2\n",
    )
    .unwrap_err();
    assert!(error.contains("entry 65 is not 59 to 64"), "{error}");
}

#[test]
fn refuses_a_row_copy_onto_a_key_the_table_has() {
    let text = "[mod]\nid = \"a\"\nname = \"a\"\ncreator = \"t\"\n\n[shared]\nregister_on = [\"x\"]\n\n[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x48c7\n";
    let error = split(&[recipe(text)]).unwrap_err();
    assert!(error.contains("new id 0x48c7 is already used") && error.contains("entry 59 row 1"), "{error}");
    let applied = apply_one(text);
    assert!(applied.applied.is_empty());
    assert!(applied.refused[0].1.contains("entry 59 already has rows for 0x48c7"), "{:?}", applied.refused);
}

#[test]
fn refuses_a_new_id_any_moveset_uses() {
    let a = shared_recipe("a", "[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x30\n");
    let error = split(&[a]).unwrap_err();
    assert!(error.contains("new id 0x30 is already used") && error.contains("entry 68 s1"), "{error}");
}

#[test]
fn two_recipes_adding_one_key() {
    let row = |id: &str, w10: u32| {
        shared_recipe(
            id,
            &format!("[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x48c0\nset = {{ w10 = {w10} }}\n"),
        )
    };
    let error = split(&[row("a", 1), row("b", 2)]).unwrap_err();
    assert!(error.contains("conflict in entry 59: a and b add different rows for 0x48c0"), "{error}");
    let result = split(&[row("a", 1), row("b", 1)]).unwrap();
    let table = keyed(59, &hex_payload(file(&result, "shared", "entry59.lua")));
    assert_eq!(keys_of(&table), vec![0x48bd, 0x48c0, 0x48c7], "same rows merged into one");
    let twice = shared_recipe(
        "a",
        "[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x48c0\n\n[[shared.row_copy]]\nentry = 59\nfrom = 0x48c7\nto = 0x48c0\n",
    );
    assert!(split(&[twice]).unwrap_err().contains("0x48c0 is added twice"));
}

fn keys(moveset: &oppw4_modkit::moveset::Moveset, section: usize) -> Vec<u32> {
    let key = oppw4_modkit::moveset::key_word(section);
    moveset
        .table(section)
        .unwrap()
        .records
        .iter()
        .map(|record| oppw4_modkit::moveset::word(record, key))
        .collect()
}

#[test]
fn copy_move_adds_the_move_under_a_new_id() {
    let text = moveset_recipe(
        "a",
        69,
        "[[moveset.copy_move]]\nfrom = 0x10\nto = 0x15\nhead = true\nskip = [{ section = 2, where = { w0 = 0x15 } }]\nset = [{ section = 3, where = { w1 = 0 }, set = { w2 = 0x77 } }]\n\n[[moveset.copy_move]]\nfrom_entry = 68\nfrom = 0x20\nto = 0x25\n",
    );
    let result = split(&[recipe(&text)]).unwrap();
    let moveset = oppw4_modkit::moveset::Moveset::parse(file(&result, "a", "a.bin")).unwrap();
    for section in [1, 3, 4, 5, 6, 9, 12, 13, 14, 15, 16, 17] {
        assert_eq!(keys(&moveset, section), vec![0x10, 0x15, 0x21, 0x25, 0x30], "s{section}");
    }
    assert_eq!(keys(&moveset, 2), vec![0x10, 0x21, 0x25, 0x30], "s2 copy skipped");
    assert_eq!(keys(&moveset, 7), vec![0x10, 0x21, 0x30], "unkeyed section untouched");
    let s1 = moveset.table(1).unwrap();
    let w13: Vec<u32> = s1.records.iter().map(|r| oppw4_modkit::moveset::word(r, 13)).collect();
    assert_eq!(w13, vec![0x10, 0x15, 0x21, 0x20, 0x30], "head rewritten only where asked");
    let s3 = moveset.table(3).unwrap();
    let w2: Vec<u32> = s3.records.iter().map(|r| oppw4_modkit::moveset::word(r, 2)).collect();
    assert_eq!(w2, vec![0, 0x77, 0, 0, 0], "set reaches the copied record only");
    assert!(result.report.iter().any(|line| line.contains("move 0x10 copied as 0x15 from entry 69")));
}

#[test]
fn refuses_bad_move_copies() {
    for (body, message) in [
        ("from = 0x99\nto = 0x15", "move 0x99 has no records to copy"),
        ("from = 0x10\nto = 0x15\nskip = [{ section = 3, where = { w1 = 5 } }]", "skip: section 3: no copied record matches"),
        ("from = 0x10\nto = 0x15\nset = [{ section = 3, where = { w1 = 5 }, set = { w2 = 1 } }]", "set: section 3: no copied record matches"),
        ("from = 0x10\nto = 0x15\nset = [{ section = 4, where = { w0 = 0 }, set = { w1 = 1 } }]", "w1 is the key"),
        ("from = 0x10\nto = 0x15\nskip = [{ section = 0, where = { w0 = 0 } }]", "section 0 is not copied with a move"),
        ("from = 0x10\nto = 0x15\nset = [{ section = 4, where = { w4 = 0 }, set = { w2 = 1 } }]", "w4 is out of range"),
    ] {
        let text = moveset_recipe("a", 69, &format!("[[moveset.copy_move]]\n{body}\n"));
        let error = split(&[recipe(&text)]).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn refuses_a_move_copy_onto_a_move_the_moveset_has() {
    let text = moveset_recipe("a", 69, "[[moveset.copy_move]]\nfrom = 0x10\nto = 0x21\n");
    let error = split(&[recipe(&text)]).unwrap_err();
    assert!(error.contains("new id 0x21 is already used") && error.contains("entry 69"), "{error}");
    let applied = apply_one(&text);
    assert!(applied.applied.is_empty());
    assert!(applied.refused[0].1.contains("move 0x21 already has records"), "{:?}", applied.refused);
}

#[test]
fn extra_moveset_copies_one_move_into_two_movesets() {
    let text = moveset_recipe(
        "r",
        69,
        "[[moveset.copy_move]]\nfrom = 0x10\nto = 0x15\n\n[[extra_moveset]]\nentry = 68\n\n[[extra_moveset.copy_move]]\nfrom = 0x10\nto = 0x15\n\n[shared]\nregister_on = [\"x\"]\n\n[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x15\n",
    );
    let linkdata = archive();
    let patch = build(
        &linkdata,
        &[recipe(&text)],
        &BuildConfig {
            layout: Layout::Patch,
            shared_id: "shared".to_string(),
        },
    )
    .unwrap();
    let edits = std::str::from_utf8(file(&patch, "r", "edits.toml")).unwrap();
    for entry in [59, 68, 69] {
        assert!(edits.contains(&format!("{entry} = 0x")), "{entry}: {edits}");
    }
    let applied = oppw4_modkit::build::apply(&linkdata, &[Recipe::parse(edits).unwrap()]);
    assert_eq!(applied.applied, vec!["r".to_string()], "{:?}", applied.refused);
    for entry in [68, 69] {
        let moveset = oppw4_modkit::moveset::Moveset::parse(&applied.entries[&entry]).unwrap();
        assert!(keys(&moveset, 3).contains(&0x15), "entry {entry}");
    }
    assert_eq!(keys_of(&keyed(59, &applied.entries[&59])), vec![0x15, 0x48bd, 0x48c7]);
    assert_eq!(
        Recipe::parse(edits).unwrap().entries_written(),
        [59, 68, 69].into_iter().collect()
    );
}

#[test]
fn refuses_one_moveset_entry_listed_twice() {
    let text = moveset_recipe("r", 69, "[[extra_moveset]]\nentry = 69\n");
    assert!(Recipe::parse(&text).unwrap_err().contains("moveset entry 69 is listed twice"));
}

#[test]
fn keyed_rows_insert_keeps_order_and_refuses_a_present_key() {
    let mut table = keyed(64, &hits());
    let row = |key: u32| {
        let mut row = vec![0u8; 96];
        row[..4].copy_from_slice(&key.to_le_bytes());
        row
    };
    table.insert(vec![row(0x50)]).unwrap();
    table.insert(vec![row(0x9000)]).unwrap();
    assert_eq!(keys_of(&table), vec![0x50, 0x100, 0x4c90, 0x4c9a, 0x9000]);
    assert!(table.insert(vec![row(0x4c90)]).unwrap_err().contains("already has rows for 0x4c90"));
    assert_eq!(row_word(&table.to_bytes(), 0), 5);
}

#[test]
fn refuses_a_new_id_that_has_rows_in_entry_62() {
    let a = shared_recipe("a", "[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x600\n");
    let error = split(&[a]).unwrap_err();
    assert!(error.contains("new id 0x600 is already used") && error.contains("entry 62 row 0"), "{error}");
}

#[test]
fn children_copies_the_attacks_rows_in_entries_60_to_62() {
    let a = shared_recipe(
        "a",
        "[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x48c0\nset = { w10 = 0x40000000 }\nchildren = true\n",
    );
    let result = split(&[a]).unwrap();
    assert!(!result.report.iter().any(|line| line.starts_with("warning")), "{:?}", result.report);
    let e60 = keyed(60, &hex_payload(file(&result, "shared", "entry60.lua")));
    assert_eq!(keys_of(&e60), vec![0x48bd, 0x48bd, 0x48c0, 0x48c0, 0x48c7]);
    let e62 = keyed(62, &hex_payload(file(&result, "shared", "entry62.lua")));
    assert_eq!(keys_of(&e62), vec![0x600, 0x48bd, 0x48bd, 0x48c0, 0x48c0]);
    let w2: Vec<u32> = e62.rows.iter().map(|row| row_word(row, 2)).collect();
    assert_eq!(w2, vec![0x105, 0x67, 0xa4, 0x67, 0xa4], "rows copied in order, set not applied");
    assert!(
        result.mods.iter().all(|module| module.files.iter().all(|(name, _)| name != "entry61.lua")),
        "0x48bd has no entry 61 rows, so entry 61 is not shipped"
    );
    let lua = std::str::from_utf8(file(&result, "shared", "mod.lua")).unwrap();
    assert!(lua.contains("target_entry = 62"), "entry 62 registered");
}

#[test]
fn row_copy_into_entries_61_and_63() {
    let a = shared_recipe(
        "a",
        "[[shared.row_copy]]\nentry = 61\nfrom = 0x48c7\nto = 0x48c8\n\n[[shared.row_copy]]\nentry = 63\nfrom = 0x900\nto = 0x8ff\nset = { w1 = 7 }\n",
    );
    let result = split(&[a]).unwrap();
    let e61 = keyed(61, &hex_payload(file(&result, "shared", "entry61.lua")));
    assert_eq!(keys_of(&e61), vec![0x48c7, 0x48c8]);
    let e63 = keyed(63, &hex_payload(file(&result, "shared", "entry63.lua")));
    assert_eq!(keys_of(&e63), vec![0x8ff, 0x900]);
    assert_eq!(row_word(&e63.rows[0], 1), 7);
    assert!(result.report.iter().any(|line| line.starts_with("warning: entry 61 rows for 0x48c8")));
}

#[test]
fn refuses_children_outside_entry_59() {
    let a = shared_recipe("a", "[[shared.row_copy]]\nentry = 64\nfrom = 0x4c90\nto = 0x4c95\nchildren = true\n");
    assert!(split(&[a]).unwrap_err().contains("children = true is for entry 59 copies"));
}

#[test]
fn extra_moveset_ships_as_a_full_entry_in_the_split_layout() {
    let text = moveset_recipe(
        "r",
        69,
        "[[moveset.copy_move]]\nfrom = 0x10\nto = 0x15\n\n[[extra_moveset]]\nentry = 68\n\n[[extra_moveset.copy_move]]\nfrom = 0x10\nto = 0x15\n",
    );
    let result = split(&[recipe(&text)]).unwrap();
    let lua = std::str::from_utf8(file(&result, "r", "mod.lua")).unwrap();
    assert!(lua.contains("oppw4_modkit.moveset_file(\"r.lua\")"), "{lua}");
    assert!(
        lua.contains("character.find(\"x\"):replace_movesets(oppw4_modkit.moveset({ payload_hex = moveset68, target_entry = 68 }))"),
        "{lua}"
    );
    let moveset = oppw4_modkit::moveset::Moveset::parse(file(&result, "r", "entry68.bin")).unwrap();
    assert_eq!(keys(&moveset, 3), vec![0x10, 0x15, 0x20, 0x30]);
    let applied = apply_one(&text);
    assert_eq!(applied.entries[&68], file(&result, "r", "entry68.bin"), "same bytes as the patch path");
    assert_eq!(applied.entries[&69], file(&result, "r", "r.bin"));
    let probe = text.replace("creator = \"t\"", "creator = \"t\"\nlua = \"probe\"");
    let result = split(&[recipe(&probe)]).unwrap();
    let lua = std::str::from_utf8(file(&result, "r", "mod.lua")).unwrap();
    assert!(lua.contains("register(\"entry 68\", { \"x\" }") && lua.contains("target_entry = 68"), "{lua}");
}

#[test]
fn adds_a_section_0_record_in_slot_order() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.add_record]]\nsection = 0\nwords = [0x15, 0x5, 0, 0x15]\n",
    );
    let result = split(&[a]).unwrap();
    let moveset = oppw4_modkit::moveset::Moveset::parse(file(&result, "a", "a.bin")).unwrap();
    let slots: Vec<(u32, u32)> = moveset
        .table(0)
        .unwrap()
        .records
        .iter()
        .map(|r| (oppw4_modkit::moveset::word(r, 0), oppw4_modkit::moveset::word(r, 1)))
        .collect();
    assert_eq!(slots, vec![(0x10, 0), (0x21, 0), (0x30, 0), (0x15, 5)], "placed by slot, word 1");
}

fn s7_recipe(words: &str) -> Recipe {
    recipe(&format!(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.add_record]]\nsection = 7\nwords = [{words}]\n"
    ))
}

#[test]
fn adds_a_section_7_row_grouped_by_its_target_slot() {
    let result = split(&[s7_recipe("0x15, 0, 0, 7, 0x33, 0, 0, 0, 0, 0, 0, 1, 0, 0, 0, 0")]).unwrap();
    let moveset = oppw4_modkit::moveset::Moveset::parse(file(&result, "a", "a.bin")).unwrap();
    let rows: Vec<(u32, u32, u32)> = moveset
        .table(7)
        .unwrap()
        .records
        .iter()
        .map(|r| {
            let w = |i| oppw4_modkit::moveset::word(r, i);
            (w(0), w(3), w(11))
        })
        .collect();
    assert_eq!(rows, vec![(0x10, 0, 0), (0x21, 0, 0), (0x30, 0, 0), (0x15, 7, 1)], "after the last row with word 2 <= 0");
}

#[test]
fn refuses_a_section_7_row_whose_word_0_is_taken() {
    let err = split(&[s7_recipe("0x10, 0, 0, 7, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0")]).unwrap_err();
    assert!(err.contains("already has a row 0x10"), "{err}");
}

#[test]
fn refuses_a_section_0_record_for_a_slot_already_there() {
    let a = recipe(
        "[mod]\nid = \"a\"\nname = \"A\"\ncreator = \"t\"\n\n[moveset]\nentry = 69\nregister_on = [\"x\"]\n\n[[moveset.add_record]]\nsection = 0\nwords = [0x15, 0, 0, 0x15]\n",
    );
    assert!(split(&[a]).unwrap_err().contains("already has records for 0x0"));
}

fn u16_at(bytes: &[u8], at: usize) -> u16 {
    u16::from_le_bytes(bytes[at..at + 2].try_into().unwrap())
}

fn changed(old: &[u8], new: &[u8]) -> Vec<usize> {
    assert_eq!(old.len(), new.len());
    (0..old.len()).filter(|&at| old[at] != new[at]).collect()
}

#[test]
fn skill_row_and_effect_sets_land_on_their_cells() {
    let a = shared_recipe(
        "a",
        "[[shared.skill_row_set]]\nskill = 41\nset = { slot_cost = 3 }\n\n[[shared.effect_set]]\nskill = 41\nset = { a0 = 999 }\n",
    );
    let b = shared_recipe("b", "[[shared.effect_set]]\nrow = 0\nset = { b4 = 7 }\n");
    let result = split(&[a, b]).unwrap();
    let rows = hex_payload(file(&result, "shared", "entry19.lua"));
    let values = hex_payload(file(&result, "shared", "entry50.lua"));
    let a0 = EFFECT_START + 181 * EFFECT_ROW_SIZE;
    assert_eq!(u16_at(&values, a0), 999);
    assert_eq!(u16_at(&values, EFFECT_START + 0x18), 7);
    let cost = 41 * SKILL19_ROW_SIZE + 0x09;
    assert_eq!(rows[cost], 3);
    assert_eq!(changed(&skill19(), &rows), vec![cost]);
    assert_eq!(
        changed(&effects(), &values),
        vec![EFFECT_START + 0x18, a0, a0 + 1]
    );
}

#[test]
fn refuses_two_recipes_setting_one_effect_cell_differently() {
    let a = shared_recipe("a", "[[shared.effect_set]]\nskill = 41\nset = { a0 = 999 }\n");
    let b = shared_recipe("b", "[[shared.effect_set]]\nskill = 41\nset = { a0 = 1000 }\n");
    let error = split(&[a, b]).unwrap_err();
    assert!(
        error.starts_with(
            "conflict in entry 50 at byte 0x16b0: a (row 181 a0 = 999) writes 0xe7, b (row 181 a0 = 1000) writes 0xe8"
        ),
        "{error}"
    );
    let a = shared_recipe("a", "[[shared.skill_row_set]]\nskill = 41\nset = { slot_cost = 3 }\n");
    let b = shared_recipe("b", "[[shared.skill_row_set]]\nskill = 41\nset = { slot_cost = 4 }\n");
    let error = split(&[a, b]).unwrap_err();
    assert!(error.starts_with("conflict in entry 19 at byte 0x129d:"), "{error}");
}

#[test]
fn refuses_out_of_range_skill_row_and_effect_keys() {
    for (body, message) in [
        (
            "[[shared.skill_row_set]]\nskill = 101\nset = { gate = 1 }",
            "shared.skill_row_set skill 101 is out of range",
        ),
        (
            "[[shared.effect_set]]\nskill = 101\nset = { a0 = 1 }",
            "shared.effect_set skill 101 is out of range",
        ),
        (
            "[[shared.effect_set]]\nrow = 250\nset = { a0 = 1 }",
            "shared.effect_set row 250 is out of range",
        ),
        (
            "[[shared.effect_set]]\nrow = 1\nskill = 41\nset = { a0 = 1 }",
            "takes row or skill, not both",
        ),
        (
            "[[shared.effect_set]]\nset = { a0 = 1 }",
            "needs row or skill",
        ),
    ] {
        let text = format!(
            "[mod]\nid = \"a\"\nname = \"a\"\ncreator = \"t\"\n\n[shared]\nregister_on = [\"x\"]\n\n{body}\n"
        );
        let error = Recipe::parse(&text).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn refuses_bad_skill_row_and_effect_sets() {
    for (body, message) in [
        (
            "[[shared.skill_row_set]]\nskill = 5\nset = { level = 1 }",
            "entry 19 has no field \"level\"",
        ),
        (
            "[[shared.skill_row_set]]\nskill = 5\nset = { gate = 300 }",
            "does not fit in 1 bytes",
        ),
        (
            "[[shared.effect_set]]\nrow = 1\nset = { a5 = 1 }",
            "entry 50 has no field \"a5\"",
        ),
        (
            "[[shared.effect_set]]\nrow = 1\nset = { a0 = 0x10000 }",
            "does not fit in 2 bytes",
        ),
        (
            "[[shared.effect_set]]\nskill = 7\nset = { a0 = 1 }",
            "skill 7 has no effect row; its entry 19 effect word is 0xffff",
        ),
    ] {
        let a = shared_recipe("a", &format!("{body}\n"));
        let error = split(&[a]).unwrap_err();
        assert!(error.contains(message), "{body}: {error}");
    }
}

#[test]
fn skill_row_and_effect_rows_apply_the_same_as_a_full_build() {
    let text = "[mod]\nid = \"k\"\nname = \"k\"\ncreator = \"t\"\n\n[shared]\nregister_on = [\"x\"]\n\n[[shared.skill_row_set]]\nskill = 41\nset = { slot_cost = 3 }\n\n[[shared.effect_set]]\nskill = 41\nset = { a0 = 999 }\n";
    let linkdata = archive();
    let full = split(&[recipe(text)]).unwrap();
    let rows = build(
        &linkdata,
        &[recipe(text)],
        &BuildConfig {
            layout: Layout::Rows,
            shared_id: "shared".to_string(),
        },
    )
    .unwrap();
    let edits = std::str::from_utf8(file(&rows, "k", "edits.toml")).unwrap();
    assert!(edits.contains("table = 19"), "{edits}");
    assert!(edits.contains("table = 50"), "{edits}");
    assert!(edits.contains("key = { row = 0x29 }"), "{edits}");
    assert!(edits.contains("key = { row = 0xb5 }"), "{edits}");
    let mut shipped = Recipe::parse(edits).unwrap();
    for entry in shipped.entries_read() {
        let crc = oppw4_modkit::build::entry_crc(&linkdata.entry(entry).unwrap());
        shipped.vanilla.insert(entry.to_string(), crc);
    }
    let applied = oppw4_modkit::build::apply(&linkdata, &[shipped]);
    assert_eq!(applied.applied, vec!["k".to_string()], "{:?}", applied.refused);
    assert_eq!(
        applied.entries[&19],
        hex_payload(file(&full, "shared", "entry19.lua"))
    );
    assert_eq!(
        applied.entries[&50],
        hex_payload(file(&full, "shared", "entry50.lua"))
    );
}

fn apply_all(texts: &[String]) -> oppw4_modkit::build::Applied {
    let recipes: Vec<Recipe> = texts.iter().map(|text| pinned(text)).collect();
    oppw4_modkit::build::apply(&archive(), &recipes)
}

fn shared_text(id: &str, body: &str) -> String {
    format!("[mod]\nid = \"{id}\"\nname = \"{id}\"\ncreator = \"test\"\n\n[shared]\nregister_on = [\"x\"]\n\n{body}")
}

fn later_wins(applied: &oppw4_modkit::build::Applied) -> Vec<&str> {
    applied
        .rows
        .iter()
        .filter(|line| line.starts_with("later wins:"))
        .map(String::as_str)
        .collect()
}

#[test]
fn two_mods_editing_different_records_of_one_moveset_both_apply_in_order() {
    let a = moveset_recipe("a", 69, "[[moveset.set]]\nsection = 3\nwhere = { w0 = 0x10 }\nset = { w2 = 0x5 }\n");
    let b = moveset_recipe(
        "b",
        69,
        "[[moveset.add_record]]\nsection = 3\nwords = [0x40, 0, 0xa2a, 0, 1, 0, 0, 0]\n\n[[moveset.set]]\nsection = 3\nwhere = { w0 = 0x30 }\nset = { w3 = 0x6 }\n",
    );
    let both = moveset_recipe(
        "c",
        69,
        "[[moveset.add_record]]\nsection = 3\nwords = [0x40, 0, 0xa2a, 0, 1, 0, 0, 0]\n\n[[moveset.set]]\nsection = 3\nwhere = { w0 = 0x10 }\nset = { w2 = 0x5 }\n\n[[moveset.set]]\nsection = 3\nwhere = { w0 = 0x30 }\nset = { w3 = 0x6 }\n",
    );
    let applied = apply_all(&[b, a]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, vec!["a", "b"]);
    assert!(later_wins(&applied).is_empty(), "{:?}", applied.rows);
    let in_order = apply_all(&[both]);
    assert!(applied.entries[&69] == in_order.entries[&69]);
    let moveset = oppw4_modkit::moveset::Moveset::parse(&applied.entries[&69]).unwrap();
    assert_eq!(keys(&moveset, 3), vec![0x10, 0x21, 0x30, 0x40]);
}

#[test]
fn same_moveset_word_set_differently_the_later_mod_wins() {
    let a = moveset_recipe("a", 69, "[[moveset.set]]\nsection = 12\nwhere = { w0 = 0x10 }\nset = { w6 = 0x7 }\n");
    let b = moveset_recipe("b", 69, "[[moveset.set]]\nsection = 12\nwhere = { w0 = 0x10, w6 = 0 }\nset = { w6 = 0x9, w7 = 0x1 }\n");
    let applied = apply_all(&[a, b.clone()]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, vec!["a", "b"]);
    assert_eq!(
        later_wins(&applied),
        vec!["later wins: b overrides a in entry 69 s12 record 0 (key 0x10) w6: 0x7 -> 0x9"]
    );
    let alone = apply_all(&[b]);
    assert!(applied.entries[&69] == alone.entries[&69]);
}

#[test]
fn moves_copied_under_one_new_id_merge_when_equal_and_switch_off_the_later_mod_when_not() {
    let copy = |id: &str, from: u32| moveset_recipe(id, 69, &format!("[[moveset.copy_move]]\nfrom = 0x{from:x}\nto = 0x15\n"));
    let same = apply_all(&[copy("a", 0x10), copy("b", 0x10)]);
    assert!(same.refused.is_empty(), "{:?}", same.refused);
    assert!(same.entries[&69] == apply_all(&[copy("a", 0x10)]).entries[&69]);
    assert!(same.report.iter().any(|line| line.contains("same records as a, merged")), "{:?}", same.report);
    let different = apply_all(&[copy("b", 0x30), copy("a", 0x10)]);
    assert_eq!(different.applied, vec!["a"]);
    assert_eq!(different.refused.len(), 1);
    let (id, reason) = &different.refused[0];
    assert_eq!(id, "b");
    assert!(reason.contains("conflict in entry 69: b copy_move 0x30 -> 0x15 cannot go on top of a"), "{reason}");
    assert!(reason.contains("a stays applied"), "{reason}");
    assert!(different.entries[&69] == apply_all(&[copy("a", 0x10)]).entries[&69]);
}

#[test]
fn shared_bytes_and_bits_set_differently_the_later_mod_wins() {
    let attack = |id: &str, value: u32| shared_text(id, &format!("[[shared.attack_set]]\nattack = 0x48c7\nset = {{ w10 = 0x{value:x} }}\n"));
    let bits = |id: &str, verb: &str| shared_text(id, &format!("[[shared.hit_bits]]\nmove = 0x4c90\nword = 20\n{verb} = [3]\n"));
    let applied = apply_all(&[attack("b", 0x40000000), attack("a", 0x3fa00000), bits("c", "set"), bits("d", "clear")]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert_eq!(applied.applied, vec!["a", "b", "c", "d"]);
    let table = keyed(59, &applied.entries[&59]);
    assert_eq!(row_word(&table.rows[1], 10), 0x40000000);
    let hits = keyed(64, &applied.entries[&64]);
    assert_eq!(row_word(&hits.rows[1], 20), 0x0);
    let lines = later_wins(&applied);
    assert_eq!(lines.len(), 2, "{lines:?}");
    assert!(lines[0].starts_with("later wins: b overrides a in entry 59 at byte 0x"), "{lines:?}");
    assert!(lines[0].ends_with("attack 0x48c7 w10 = 0x3fa00000 -> attack 0x48c7 w10 = 0x40000000"), "{lines:?}");
    assert!(lines[1].starts_with("later wins: d overrides c in entry 64 at byte 0x") && lines[1].contains("bit 3"), "{lines:?}");
}

#[test]
fn different_rows_copied_under_one_new_id_switch_off_the_later_mod_only() {
    let row = |id: &str, w10: u32| {
        shared_text(id, &format!("[[shared.row_copy]]\nentry = 59\nfrom = 0x48bd\nto = 0x48c0\nset = {{ w10 = {w10} }}\n"))
    };
    let applied = apply_all(&[row("b", 2), row("a", 1)]);
    assert_eq!(applied.applied, vec!["a"]);
    assert_eq!(applied.refused.len(), 1);
    assert_eq!(applied.refused[0].0, "b");
    assert!(applied.refused[0].1.contains("a and b add different rows for 0x48c0"), "{:?}", applied.refused);
    let table = keyed(59, &applied.entries[&59]);
    assert_eq!(keys_of(&table), vec![0x48bd, 0x48c0, 0x48c7]);
    assert_eq!(row_word(&table.rows[1], 10), 1);
}

#[test]
fn a_shared_copy_counts_as_added_by_both_mods_for_their_own_sets() {
    let copy = "[[moveset.copy_move]]\nfrom = 0x10\nto = 0x15\n";
    let with_set = format!("{copy}\n[[moveset.set]]\nsection = 3\nwhere = {{ w0 = 0x15 }}\nset = {{ w2 = 0x7 }}\n");
    let applied = apply_all(&[moveset_recipe("a", 69, copy), moveset_recipe("b", 69, &with_set)]);
    assert!(applied.refused.is_empty(), "{:?}", applied.refused);
    assert!(applied.entries[&69] == apply_all(&[moveset_recipe("b", 69, &with_set)]).entries[&69]);
    let twice = apply_all(&[moveset_recipe("a", 69, &with_set), moveset_recipe("b", 69, &with_set)]);
    assert!(twice.refused.is_empty(), "{:?}", twice.refused);
    assert!(twice.entries[&69] == apply_all(&[moveset_recipe("a", 69, &with_set)]).entries[&69]);
    assert!(later_wins(&twice).is_empty(), "{:?}", twice.rows);
}

#[test]
fn a_mod_refused_during_the_shared_build_never_refuses_another_mods_rows() {
    // "h" is off for its own bad [shared] edit, so it must not be why m's row patch on table 64 is refused.
    let broken = shared_text("h", "[[shared.hit_bits]]\nmove = 0x999\nword = 20\nset = [5]\n");
    let row = "[mod]\nid = \"m\"\nname = \"m\"\ncreator = \"test\"\n\n[[row]]\ntable = 64\nop = \"replace\"\nkey = { w0 = 0x4c90 }\nwas = { w1 = 0 }\nset = { w1 = 5 }\n".to_string();
    let applied = apply_all(&[broken, row]);
    assert_eq!(applied.applied, ["m"]);
    assert_eq!(
        applied.refused.iter().map(|(id, _)| id.as_str()).collect::<Vec<_>>(),
        ["h"]
    );
    assert!(applied.refused[0].1.contains("0 rows for move 0x999"), "{:?}", applied.refused);
    let hits = &applied.entries[&64];
    assert_eq!(u32::from_le_bytes(hits[16 + 96 + 4..16 + 96 + 8].try_into().unwrap()), 5);
    assert_eq!(u32::from_le_bytes(hits[16 + 96 + 80..16 + 96 + 84].try_into().unwrap()), 0x8);
}

#[test]
fn a_row_patch_and_a_shared_edit_of_one_table_apply_together() {
    // entry 64 row 0x4c90 is row 1; its w20 is 0x8 and its w1 is 0 in the test archive.
    let base = 16 + 96;
    let bits = |id: &str| shared_text(id, "[[shared.hit_bits]]\nmove = 0x4c90\nword = 20\nset = [5]\n");
    let row = |was: &str, set: &str| {
        format!("[mod]\nid = \"m\"\nname = \"m\"\ncreator = \"test\"\n\n[[row]]\ntable = 64\nop = \"replace\"\nkey = {{ w0 = 0x4c90 }}\nwas = {{ {was} }}\nset = {{ {set} }}\n")
    };
    let word = |bytes: &[u8], at: usize| u32::from_le_bytes(bytes[at..at + 4].try_into().unwrap());

    // Different words: the shared bit applies first and the row patch lands on top of it.
    let apart = apply_all(&[bits("a"), row("w1 = 0", "w1 = 5")]);
    assert!(apart.refused.is_empty(), "{:?}", apart.refused);
    assert_eq!(apart.applied, ["a", "m"]);
    assert_eq!(word(&apart.entries[&64], base + 4), 5);
    assert_eq!(word(&apart.entries[&64], base + 20 * 4), 0x8 | 0x20);
    assert!(later_wins(&apart).is_empty(), "{:?}", later_wins(&apart));

    // Same word, different values: the later mod by id wins, whichever side it is on.
    let early = apply_all(&[bits("a"), row("w20 = 0x8", "w20 = 0x2")]);
    assert!(early.refused.is_empty(), "{:?}", early.refused);
    assert_eq!(early.applied, ["a", "m"]);
    assert_eq!(word(&early.entries[&64], base + 20 * 4), 0x2);
    assert_eq!(
        later_wins(&early),
        [format!("later wins: m overrides a in entry 64 at byte 0x{:x}: move 0x4c90 word 20 set 5 -> w20 = 0x2", base + 20 * 4)]
    );

    let late = apply_all(&[bits("z"), row("w20 = 0x8", "w20 = 0x2")]);
    assert!(late.refused.is_empty(), "{:?}", late.refused);
    assert_eq!(late.applied, ["m", "z"]);
    assert_eq!(word(&late.entries[&64], base + 20 * 4), 0x8 | 0x20);
    assert_eq!(
        later_wins(&late),
        [format!("later wins: z overrides m in entry 64 at byte 0x{:x}: w20 = 0x2 -> move 0x4c90 word 20 set 5", base + 20 * 4)]
    );

    // Two shared edits setting one bit, then a row patch of that word: the last shared writer wins.
    let both = apply_all(&[bits("a"), bits("z"), row("w20 = 0x8", "w20 = 0x2")]);
    assert!(both.refused.is_empty(), "{:?}", both.refused);
    assert_eq!(both.applied, ["a", "m", "z"]);
    assert_eq!(word(&both.entries[&64], base + 20 * 4), 0x8 | 0x20);
    assert_eq!(
        later_wins(&both),
        [format!("later wins: z overrides m in entry 64 at byte 0x{:x}: w20 = 0x2 -> move 0x4c90 word 20 set 5", base + 20 * 4)]
    );
}

#[test]
fn a_block_switched_off_by_when_writes_nothing_and_does_not_conflict() {
    let a = shared_recipe("a", "[[shared.effect_set]]\nskill = 41\nset = { a0 = 999 }\n");
    let b = shared_recipe("b", "[[shared.effect_set]]\nskill = 41\nset = { a0 = 1000 }\nwhen = false\n");
    assert!(b.shared.effect_set.is_empty());
    let built = split(&[a.clone(), b]).unwrap();
    let alone = split(&[a]).unwrap();
    assert_eq!(file(&built, "shared", "entry50.lua"), file(&alone, "shared", "entry50.lua"));
}

#[test]
fn a_patch_build_checks_when_blocks_at_their_defaults_and_all_on() {
    let patch = |recipes: &[Recipe]| {
        build(&archive(), recipes, &BuildConfig { layout: Layout::Patch, shared_id: "shared".to_string() })
    };
    let setting = "[[setting]]\nname = \"on\"\ndefault = false\n\n";
    let a = shared_recipe("a", "[[shared.effect_set]]\nskill = 41\nset = { a0 = 999 }\n");
    let b = shared_recipe(
        "b",
        &format!("{setting}[[shared.effect_set]]\nskill = 41\nset = {{ a0 = 1000 }}\nwhen = {{ setting = \"on\" }}\n"),
    );
    let warned = patch(&[a.clone(), b]).unwrap();
    let warnings: Vec<&String> = warned.report.iter().filter(|line| line.starts_with("warning:")).collect();
    assert_eq!(warnings.len(), 1, "{:?}", warned.report);
    assert!(
        warnings[0].starts_with("warning: with every when setting on: conflict in entry 50")
            && warnings[0].contains("settings involved: b.on;"),
        "{}",
        warnings[0]
    );
    let edits = String::from_utf8(file(&warned, "b", "edits.toml").to_vec()).unwrap();
    assert!(edits.contains("\n50 = 0x"), "{edits}");
    let c = shared_recipe("c", &format!("{setting}[[shared.effect_set]]\nskill = 42\nset = {{ a0 = 5 }}\nwhen = {{ setting = \"on\" }}\n"));
    let built = patch(&[a, c]).unwrap();
    let edits = String::from_utf8(file(&built, "c", "edits.toml").to_vec()).unwrap();
    assert!(edits.contains("when = { setting = \"on\" }") && edits.contains("\n50 = 0x"), "{edits}");
}

#[test]
fn either_or_when_blocks_build_and_are_refused_only_when_both_are_on_at_load() {
    let either = shared_recipe(
        "either",
        "[[setting]]\nname = \"alt_a\"\ndefault = false\n\n[[setting]]\nname = \"alt_b\"\ndefault = false\n\n\
         [[shared.effect_set]]\nskill = 41\nset = { a0 = 999 }\nwhen = { setting = \"alt_a\" }\n\n\
         [[shared.effect_set]]\nskill = 41\nset = { a0 = 1000 }\nwhen = { setting = \"alt_b\" }\n",
    );
    let built = build(&archive(), &[either], &BuildConfig { layout: Layout::Patch, shared_id: "shared".to_string() })
        .unwrap();
    let warning = built.report.iter().find(|line| line.starts_with("warning:")).expect("a conflict warning");
    assert!(warning.contains("alt_a") && warning.contains("alt_b"), "{warning}");
    let edits = String::from_utf8(file(&built, "either", "edits.toml").to_vec()).unwrap();
    let load = |settings: &str| {
        let mut recipe = Recipe::parse(&edits).unwrap();
        assert!(recipe.apply_settings(settings).is_empty());
        recipe.switch_off();
        oppw4_modkit::build::apply(&archive(), &[recipe])
    };
    let a = load("alt_a = true\n");
    assert_eq!(a.applied, ["either"], "{:?}", a.refused);
    let b = load("alt_b = true\n");
    assert_eq!(b.applied, ["either"], "{:?}", b.refused);
    assert_ne!(a.entries[&50], b.entries[&50]);
    let both = load("alt_a = true\nalt_b = true\n");
    assert!(both.applied.is_empty(), "{:?}", both.applied);
    assert_eq!(both.refused.len(), 1, "{:?}", both.refused);
}

fn patch(recipes: &[Recipe]) -> Result<BuildResult, String> {
    build(
        &archive(),
        recipes,
        &BuildConfig {
            layout: Layout::Patch,
            shared_id: "shared".to_string(),
        },
    )
}

#[test]
fn patch_merges_two_recipes_on_one_moveset_as_apply_does() {
    let a = moveset_recipe("a", 69, "[[moveset.set]]\nsection = 0\nwhere = { w0 = 0x10 }\nset = { w3 = 1 }\n");
    let b = moveset_recipe("b", 69, "[[moveset.set]]\nsection = 5\nwhere = { w0 = 0x21 }\nset = { w5 = 0x3f99999a }\n");
    let built = patch(&[recipe(&a), recipe(&b)]).unwrap();
    let edits: Vec<Recipe> = ["a", "b"]
        .iter()
        .map(|id| Recipe::parse(std::str::from_utf8(file(&built, id, "edits.toml")).unwrap()).unwrap())
        .collect();
    let linkdata = archive();
    let from_edits = oppw4_modkit::build::apply(&linkdata, &edits);
    let from_recipes = oppw4_modkit::build::apply(&linkdata, &[pinned(&a), pinned(&b)]);
    assert_eq!(from_edits.applied, vec!["a".to_string(), "b".to_string()], "{:?}", from_edits.refused);
    assert_eq!(from_recipes.applied, from_edits.applied, "{:?}", from_recipes.refused);
    assert_ne!(from_edits.entries[&69], linkdata.entry(69).unwrap());
    assert_eq!(from_edits.entries[&69], from_recipes.entries[&69]);
}

#[test]
fn patch_refuses_clashing_moveset_ops_naming_both_recipes() {
    let a = moveset_recipe("a", 69, "[[moveset.delete]]\nsection = 0\nwhere = { w0 = 0x10 }\n");
    let b = moveset_recipe("b", 69, "[[moveset.set]]\nsection = 0\nwhere = { w0 = 0x10 }\nset = { w3 = 2 }\n");
    let error = patch(&[recipe(&a), recipe(&b)]).unwrap_err();
    assert!(error.contains("conflict in entry 69"), "{error}");
    assert!(error.contains(" a ") && error.contains(" b "), "{error}");
}

#[test]
fn rows_layout_refuses_two_recipes_on_one_moveset() {
    let body = "[[moveset.set]]\nsection = 0\nwhere = { w0 = 0x10 }\nset = { w3 = 1 }\n";
    let error = build(
        &archive(),
        &[recipe(&moveset_recipe("a", 69, body)), recipe(&moveset_recipe("b", 69, body))],
        &BuildConfig {
            layout: Layout::Rows,
            shared_id: "shared".to_string(),
        },
    )
    .unwrap_err();
    assert!(error.contains("both replace moveset entry 69"), "{error}");
}
