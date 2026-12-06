//! Full-entry mod -> edits-only (patch layout) mod. Reads the payloads a full-entry mod hands the
//! oppw4_modkit plugin (a `moveset_file` Lua table, `payload_hex` strings in `mod.lua`, and the `[[row]]`
//! blocks of an `edits.toml` it already patches), expresses each changed entry with the existing
//! recipe ops and row patches, and proves the result: `build::apply` on the emitted `edits.toml`
//! must give every entry the original mod gives, byte for byte.
//!
//! Only ops the library's `build::apply` accepts are emitted: `copy_records`, `add_record` outside
//! section 10, and `set`.

use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};

use oppw4_modkit::{
    build::{apply, pinned_source},
    container::LinkData,
    lua::{self, PATCH_FILE},
    moveset::{copies_records, key_word, record_words, Moveset, RECORD_SIZES, SECTION_COUNT},
    recipe::Recipe,
    gamedata::table,
    rows::{self, RowMod},
};

const MOVESET_ENTRIES: std::ops::RangeInclusive<usize> = 68..=267;

// ---------------------------------------------------------------- Lua literals

#[derive(Clone, Debug, PartialEq)]
enum Value {
    Int(i64),
    Float(f64),
    Str(String),
    Table(LuaTable),
}

#[derive(Clone, Debug, Default, PartialEq)]
struct LuaTable {
    array: Vec<Value>,
    fields: BTreeMap<String, Value>,
}

#[derive(Clone, Debug, PartialEq)]
enum Token {
    Open,
    Close,
    Sep,
    Eq,
    Minus,
    Ident(String),
    Number(String),
    Str(String),
}

fn tokens(text: &str) -> Result<Vec<Token>, String> {
    let bytes = text.as_bytes();
    let mut out = Vec::new();
    let mut at = 0;
    while at < bytes.len() {
        let c = bytes[at];
        match c {
            b' ' | b'\t' | b'\r' | b'\n' => at += 1,
            b'-' if bytes.get(at + 1) == Some(&b'-') => {
                if text[at + 2..].starts_with("[[") {
                    let end = text[at..].find("]]").ok_or("unclosed --[[ comment")?;
                    at += end + 2;
                } else {
                    at = text[at..].find('\n').map_or(bytes.len(), |end| at + end);
                }
            }
            b'-' => {
                out.push(Token::Minus);
                at += 1;
            }
            b'{' => {
                out.push(Token::Open);
                at += 1;
            }
            b'}' => {
                out.push(Token::Close);
                at += 1;
            }
            b',' | b';' => {
                out.push(Token::Sep);
                at += 1;
            }
            b'=' => {
                out.push(Token::Eq);
                at += 1;
            }
            b'"' | b'\'' => {
                let end = text[at + 1..].find(c as char).ok_or("unclosed string")?;
                let body = &text[at + 1..at + 1 + end];
                if body.contains('\\') {
                    return Err("escapes in Lua strings are not supported".to_string());
                }
                out.push(Token::Str(body.to_string()));
                at += end + 2;
            }
            b'0'..=b'9' | b'.' => {
                let start = at;
                while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'.') {
                    at += 1;
                }
                out.push(Token::Number(text[start..at].to_string()));
            }
            c if c.is_ascii_alphabetic() || c == b'_' => {
                let start = at;
                while at < bytes.len() && (bytes[at].is_ascii_alphanumeric() || bytes[at] == b'_') {
                    at += 1;
                }
                out.push(Token::Ident(text[start..at].to_string()));
            }
            _ => {
                return Err(format!(
                    "unsupported character {:?} at byte {at}; only a literal table is read",
                    c as char
                ))
            }
        }
    }
    Ok(out)
}

fn number(text: &str, negative: bool) -> Result<Value, String> {
    let lower = text.to_ascii_lowercase();
    let value = if let Some(hex) = lower.strip_prefix("0x") {
        let mut acc: u64 = 0;
        if hex.is_empty() || hex.contains('.') || hex.contains('p') {
            return Err(format!("unsupported number {text}"));
        }
        for digit in hex.chars() {
            let d = digit
                .to_digit(16)
                .ok_or_else(|| format!("bad number {text}"))?;
            acc = acc.wrapping_mul(16).wrapping_add(d as u64);
        }
        Value::Int(acc as i64)
    } else if let Ok(int) = lower.parse::<i64>() {
        Value::Int(int)
    } else {
        Value::Float(
            lower
                .parse::<f64>()
                .map_err(|_| format!("bad number {text}"))?,
        )
    };
    Ok(match (value, negative) {
        (Value::Int(int), true) => Value::Int(int.wrapping_neg()),
        (Value::Float(float), true) => Value::Float(-float),
        (value, _) => value,
    })
}

struct Parser {
    tokens: Vec<Token>,
    at: usize,
}

impl Parser {
    fn peek(&self) -> Option<&Token> {
        self.tokens.get(self.at)
    }

    fn next(&mut self) -> Option<Token> {
        let token = self.tokens.get(self.at).cloned();
        self.at += 1;
        token
    }

    fn value(&mut self) -> Result<Value, String> {
        match self.next() {
            Some(Token::Open) => self.table().map(Value::Table),
            Some(Token::Str(text)) => Ok(Value::Str(text)),
            Some(Token::Number(text)) => number(&text, false),
            Some(Token::Minus) => match self.next() {
                Some(Token::Number(text)) => number(&text, true),
                other => Err(format!("expected a number after '-', got {other:?}")),
            },
            other => Err(format!("expected a value, got {other:?}")),
        }
    }

    fn table(&mut self) -> Result<LuaTable, String> {
        let mut table = LuaTable::default();
        loop {
            match self.peek() {
                Some(Token::Close) => {
                    self.at += 1;
                    return Ok(table);
                }
                Some(Token::Ident(name)) if self.tokens.get(self.at + 1) == Some(&Token::Eq) => {
                    let name = name.clone();
                    self.at += 2;
                    let value = self.value()?;
                    table.fields.insert(name, value);
                }
                Some(_) => {
                    let value = self.value()?;
                    table.array.push(value);
                }
                None => return Err("unclosed table".to_string()),
            }
            match self.next() {
                Some(Token::Sep) => {}
                Some(Token::Close) => return Ok(table),
                other => return Err(format!("expected ',' or '}}', got {other:?}")),
            }
        }
    }
}

fn parse_lua_literal(text: &str) -> Result<Value, String> {
    let mut parser = Parser {
        tokens: tokens(text)?,
        at: 0,
    };
    if parser.peek() == Some(&Token::Ident("return".to_string())) {
        parser.at += 1;
    }
    let value = parser.value()?;
    if parser.at != parser.tokens.len() {
        return Err("text after the returned value".to_string());
    }
    Ok(value)
}

// ------------------------------------------------- payload, as oppw4_modkit builds it

fn parse_word_text(text: &str) -> Result<u32, String> {
    let trimmed = text.trim();
    match trimmed
        .strip_prefix("0x")
        .or_else(|| trimmed.strip_prefix("0X"))
    {
        Some(hex) => u32::from_str_radix(hex, 16).map_err(|error| error.to_string()),
        None => trimmed.parse::<u32>().map_err(|error| error.to_string()),
    }
}

fn lua_word(value: &Value) -> Result<u32, String> {
    match value {
        Value::Int(int) if (0..=u32::MAX as i64).contains(int) => Ok(*int as u32),
        Value::Int(int) if (i32::MIN as i64..=i32::MAX as i64).contains(int) => {
            Ok((*int as i32) as u32)
        }
        Value::Float(float) if float.is_finite() && *float >= 0.0 && *float <= u32::MAX as f64 => {
            Ok(*float as u32)
        }
        Value::Str(text) => parse_word_text(text),
        Value::Table(table) => {
            if let Some(Value::Str(hex)) = table.fields.get("hex") {
                return parse_word_text(hex);
            }
            if let Some(value) = table.fields.get("u32") {
                if let Value::Int(int) = value {
                    if (0..=u32::MAX as i64).contains(int) {
                        return Ok(*int as u32);
                    }
                }
            }
            if let Some(Value::Int(int)) = table.fields.get("i32") {
                if (i32::MIN as i64..=i32::MAX as i64).contains(int) {
                    return Ok((*int as i32) as u32);
                }
            }
            if let Some(value) = table.fields.get("f32") {
                let float = match value {
                    Value::Int(int) => *int as f32,
                    Value::Float(float) => *float as f32,
                    _ => f32::NAN,
                };
                if float.is_finite() {
                    return Ok(float.to_bits());
                }
            }
            Err("Lua word object expects hex, u32, i32, or f32".to_string())
        }
        other => Err(format!("u32 word expected, got {other:?}")),
    }
}

fn words_bytes(values: &[Value]) -> Result<Vec<u8>, String> {
    let mut bytes = Vec::with_capacity(values.len() * 4);
    for value in values {
        bytes.extend_from_slice(&lua_word(value)?.to_le_bytes());
    }
    Ok(bytes)
}

fn int_field(table: &LuaTable, name: &str) -> Result<Option<i64>, String> {
    match table.fields.get(name) {
        None => Ok(None),
        Some(Value::Int(int)) => Ok(Some(*int)),
        Some(Value::Float(float)) if float.fract() == 0.0 => Ok(Some(*float as i64)),
        Some(other) => Err(format!("{name} must be an integer, got {other:?}")),
    }
}

/// The payload bytes moveset_patcher builds from a moveset Lua table (`payload.rs`
/// `from_lua_table` and `build_from_sections` at standalone `28e3c17`), and its `entry` field.
pub fn payload_from_lua(text: &str) -> Result<(Vec<u8>, Option<usize>), String> {
    let Value::Table(table) = parse_lua_literal(text)? else {
        return Err("the file does not return a table".to_string());
    };
    let entry = int_field(&table, "entry")?.map(|entry| entry as usize);
    if table.fields.contains_key("payload") {
        return Err("a raw `payload` string is not supported".to_string());
    }
    if let Some(Value::Str(hex)) = table.fields.get("payload_hex") {
        return Ok((parse_hex(hex)?, entry));
    }
    let Some(Value::Table(sections)) = table.fields.get("sections") else {
        return Err("moveset payload expects payload, payload_hex, or sections".to_string());
    };
    let count = int_field(&table, "section_count")?.unwrap_or(18);
    if count <= 0 || count > 1024 {
        return Err("invalid moveset section_count".to_string());
    }
    let count = count as usize;
    let mut section_bytes = vec![Vec::new(); count];
    for section in &sections.array {
        let Value::Table(section) = section else {
            return Err("a section is not a table".to_string());
        };
        let index = int_field(section, "index")?.ok_or("section without index")? as usize;
        if index >= count {
            return Err(format!("section index {index} >= section_count {count}"));
        }
        section_bytes[index] = if let Some(Value::Table(words)) = section.fields.get("words") {
            words_bytes(&words.array)?
        } else {
            let size =
                int_field(section, "record_size")?.ok_or("section without record_size")? as usize;
            if size % 4 != 0 {
                return Err("record_size must be a u32 multiple".to_string());
            }
            let Some(Value::Table(records)) = section.fields.get("records") else {
                return Err(format!("section {index} has no records"));
            };
            let single_raw = records.array.len() == 1;
            let mut bytes = Vec::new();
            for record in &records.array {
                let Value::Table(record) = record else {
                    return Err(format!("section {index}: a record is not a table"));
                };
                let mut record = words_bytes(&record.array)?;
                if size != 0 && record.len() != size && !single_raw {
                    return Err(format!(
                        "section {index}: record size mismatch expected={size} actual={}",
                        record.len()
                    ));
                }
                bytes.append(&mut record);
            }
            bytes
        };
    }
    let header = (4 + count * 4 + 4).next_multiple_of(0x10);
    let mut out = vec![0u8; header];
    out[..4].copy_from_slice(&(count as u32).to_le_bytes());
    for (index, bytes) in section_bytes.iter().enumerate() {
        let at = out.len() as u32;
        out[4 + index * 4..8 + index * 4].copy_from_slice(&at.to_le_bytes());
        out.extend_from_slice(bytes);
        while out.len() % 0x10 != 0 {
            out.push(0);
        }
    }
    Ok((out, entry))
}

/// moveset_patcher's hex reader (`hex.rs` `parse_payload` at `28e3c17`).
pub fn parse_hex(text: &str) -> Result<Vec<u8>, String> {
    let mut hex = String::new();
    for line in text.lines() {
        for ch in line.split('#').next().unwrap_or_default().chars() {
            if ch.is_ascii_hexdigit() {
                hex.push(ch);
            } else if !(ch.is_whitespace() || matches!(ch, ',' | ':' | ';' | '_' | '-')) {
                return Err(format!("invalid hex character: {ch:?}"));
            }
        }
    }
    if hex.len() % 2 != 0 {
        return Err("odd hex length".to_string());
    }
    (0..hex.len())
        .step_by(2)
        .map(|at| u8::from_str_radix(&hex[at..at + 2], 16).map_err(|error| error.to_string()))
        .collect()
}

// ---------------------------------------------------------------- the input mod

/// What a full-entry mod hands the patcher.
#[derive(Clone, Debug, Default)]
pub struct FullMod {
    pub id: String,
    pub name: String,
    pub creator: String,
    /// The input's `mod.toml`, kept as written.
    pub mod_toml: Option<String>,
    pub register_on: Vec<String>,
    /// (entry, payload bytes) of the moveset it replaces.
    pub moveset: Option<(usize, Vec<u8>)>,
    /// Whole shared tables it replaces, by entry.
    pub tables: BTreeMap<usize, Vec<u8>>,
    /// The `[[row]]` / `[[need]]` text of an `edits.toml` it already patches, from the first block on.
    pub rows_text: Option<String>,
    /// Files of the input folder that the converted mod does not carry.
    pub left_out: Vec<String>,
    pub notes: Vec<String>,
}

fn string_locals(text: &str) -> BTreeMap<String, String> {
    let mut out = BTreeMap::new();
    for line in text.lines() {
        let Some(rest) = line.trim_start().strip_prefix("local ") else {
            continue;
        };
        let Some((name, value)) = rest.split_once('=') else {
            continue;
        };
        let name = name.trim();
        let value = value.trim();
        if !name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_') {
            continue;
        }
        if let Some(body) = value.strip_prefix('"').and_then(|v| v.strip_suffix('"')) {
            out.insert(name.to_string(), body.to_string());
        }
    }
    out
}

/// The argument right after `call(` on one line: a string literal or a local's name.
fn first_argument(after: &str, locals: &BTreeMap<String, String>) -> Option<String> {
    let after = after.trim_start();
    if let Some(rest) = after.strip_prefix('"') {
        return rest.split_once('"').map(|(body, _)| body.to_string());
    }
    let name: String = after
        .chars()
        .take_while(|c| c.is_ascii_alphanumeric() || *c == '_')
        .collect();
    locals.get(&name).cloned()
}

fn number_after(text: &str, key: &str) -> Option<usize> {
    let at = text.find(key)?;
    let rest = text[at + key.len()..]
        .trim_start()
        .strip_prefix('=')?
        .trim_start();
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok()
}

fn quoted_names(text: &str) -> Vec<String> {
    text.split('"')
        .enumerate()
        .filter(|(index, _)| index % 2 == 1)
        .map(|(_, name)| name.to_string())
        .collect()
}

fn is_name(text: &str) -> bool {
    !text.is_empty() && text.chars().all(|c| c.is_ascii_alphanumeric() || c == '_')
}

fn read_text(path: &Path) -> Result<String, String> {
    fs::read_to_string(path).map_err(|error| format!("failed to read {}: {error}", path.display()))
}

impl FullMod {
    /// Reads a full-entry mod folder. `entry` overrides the moveset payload's `entry` field.
    pub fn load(dir: &Path, entry: Option<usize>, register_on: &[String]) -> Result<Self, String> {
        let lua_text = read_text(&dir.join("mod.lua"))?;
        let mut module = FullMod::default();
        let mut used: BTreeSet<String> = BTreeSet::from(["mod.lua".to_string()]);
        if let Ok(text) = fs::read_to_string(dir.join("mod.toml")) {
            used.insert("mod.toml".to_string());
            let parsed: toml::Value =
                toml::from_str(&text).map_err(|error| format!("mod.toml: {error}"))?;
            let field = |name: &str| {
                parsed
                    .get("mod")
                    .and_then(|info| info.get(name))
                    .and_then(toml::Value::as_str)
                    .unwrap_or_default()
                    .to_string()
            };
            module.id = field("id");
            module.name = field("name");
            module.creator = field("creator");
            module.mod_toml = Some(text);
        }
        if module.id.is_empty() {
            module.id = dir
                .file_name()
                .and_then(|name| name.to_str())
                .unwrap_or("converted")
                .to_string();
        }
        let locals = string_locals(&lua_text);

        let mut moveset_files: BTreeMap<String, BTreeSet<usize>> = BTreeMap::new();
        for line in lua_text.lines() {
            let mut rest = line;
            while let Some(at) = rest.find("moveset_file(") {
                rest = &rest[at + "moveset_file(".len()..];
                let Some(file) = first_argument(rest, &locals) else {
                    return Err(format!(
                        "mod.lua: cannot resolve the file in {:?}",
                        line.trim()
                    ));
                };
                let targets = moveset_files.entry(file).or_default();
                let call = rest.split(')').next().unwrap_or_default();
                if let Some(target) = number_after(call, "target_entry") {
                    targets.insert(target);
                } else if let Some((_, number)) = call.rsplit_once(',') {
                    if let Ok(target) = number.trim().trim_end_matches('}').trim().parse() {
                        targets.insert(target);
                    }
                }
            }
            for (at, _) in line.match_indices("payload_file") {
                let Some(rest) = line[at + "payload_file".len()..]
                    .trim_start()
                    .strip_prefix('=')
                else {
                    continue;
                };
                let file = first_argument(rest, &locals).ok_or_else(|| {
                    format!("mod.lua: cannot resolve payload_file in {:?}", line.trim())
                })?;
                let targets = moveset_files.entry(file).or_default();
                if let Some(target) = number_after(line, "target_entry") {
                    targets.insert(target);
                }
            }
        }
        if moveset_files.len() > 1 {
            return Err(format!(
                "mod.lua registers {} moveset files ({}); convert handles one",
                moveset_files.len(),
                moveset_files.keys().cloned().collect::<Vec<_>>().join(", ")
            ));
        }
        if let Some((file, targets)) = moveset_files.into_iter().next() {
            used.insert(file.clone());
            let (bytes, payload_entry) = payload_from_lua(&read_text(&dir.join(&file))?)
                .map_err(|error| format!("{file}: {error}"))?;
            let target = targets.iter().next().copied();
            if targets.len() > 1 {
                return Err(format!("mod.lua registers {file} for entries {targets:?}"));
            }
            let chosen = entry
                .or(payload_entry)
                .or(target)
                .ok_or_else(|| format!("{file} names no entry; pass --entry N"))?;
            if let Some(target) = target {
                if target != chosen {
                    module.notes.push(format!(
                        "mod.lua registers {file} with target_entry {target}, converting it as entry {chosen}"
                    ));
                }
            }
            let bin = Path::new(&file).with_extension("bin");
            let bin_name = bin.to_string_lossy().to_string();
            if let Ok(bin_bytes) = fs::read(dir.join(&bin)) {
                used.insert(bin_name.clone());
                if bin_bytes != bytes {
                    module.notes.push(format!(
                        "{bin_name} differs from the payload built from {file} ({} vs {} bytes); the patcher reads {file}",
                        bin_bytes.len(),
                        bytes.len()
                    ));
                }
            }
            module.moveset = Some((chosen, bytes));
        }

        for line in lua_text.lines() {
            let Some(rest) = line.match_indices("payload_hex").find_map(|(at, _)| {
                line[at + "payload_hex".len()..]
                    .trim_start()
                    .strip_prefix('=')
            }) else {
                continue;
            };
            let Some(hex) = first_argument(rest, &locals) else {
                return Err(format!(
                    "mod.lua: cannot resolve payload_hex in {:?}",
                    line.trim()
                ));
            };
            let Some(target) = number_after(line, "target_entry") else {
                return Err(format!(
                    "mod.lua: payload_hex without target_entry in {:?}",
                    line.trim()
                ));
            };
            let bytes =
                parse_hex(&hex).map_err(|error| format!("mod.lua entry {target}: {error}"))?;
            if let Some(previous) = module.tables.get(&target) {
                if *previous != bytes {
                    return Err(format!(
                        "mod.lua registers two different payloads for entry {target}"
                    ));
                }
            }
            module.tables.insert(target, bytes);
        }
        for (&table, bytes) in &module.tables {
            let name = format!("entry{table}.lua");
            if let Ok(text) = fs::read_to_string(dir.join(&name)) {
                used.insert(name.clone());
                let hex = text
                    .trim()
                    .strip_prefix("return")
                    .map(str::trim)
                    .and_then(|rest| rest.strip_prefix('"'))
                    .and_then(|rest| rest.strip_suffix('"'))
                    .map(parse_hex);
                if hex != Some(Ok(bytes.clone())) {
                    module.notes.push(format!(
                        "{name} differs from the entry {table} hex in mod.lua; the patcher reads mod.lua"
                    ));
                }
            }
        }

        for line in lua_text.lines() {
            let Some(at) = line.find(".patch(") else {
                continue;
            };
            let Some(file) = first_argument(&line[at + ".patch(".len()..], &locals) else {
                return Err(format!(
                    "mod.lua: cannot resolve the file in {:?}",
                    line.trim()
                ));
            };
            if module.rows_text.is_some() {
                return Err("mod.lua calls patch() twice".to_string());
            }
            used.insert(file.clone());
            let text = read_text(&dir.join(&file))?;
            let recipe = Recipe::parse(&text).map_err(|error| format!("{file}: {error}"))?;
            if recipe.moveset.is_some()
                || !recipe.shared.is_empty()
                || !recipe.extra_moveset.is_empty()
            {
                return Err(format!(
                    "{file} already holds recipe edits; it is an edits mod, not a full-entry mod"
                ));
            }
            let start = text
                .lines()
                .scan(0usize, |offset, line| {
                    let at = *offset;
                    *offset += line.len() + 1;
                    Some((at, line))
                })
                .find(|(_, line)| {
                    let line = line.trim();
                    line == "[[row]]" || line == "[[need]]"
                })
                .map(|(at, _)| at);
            if let Some(start) = start {
                let body = &text[start..];
                if let Some(other) = body
                    .lines()
                    .map(str::trim)
                    .find(|line| line.starts_with('[') && *line != "[[row]]" && *line != "[[need]]")
                {
                    if !other.starts_with("[vanilla]") {
                        return Err(format!(
                            "{file}: table {other} after the row blocks is not carried"
                        ));
                    }
                }
                let body = body.split("\n[vanilla]").next().unwrap_or(body);
                module.rows_text = Some(body.trim_end().to_string() + "\n");
            }
        }

        module.register_on = register_on.to_vec();
        if module.register_on.is_empty() {
            for line in lua_text.lines() {
                let mut rest = line;
                while let Some(at) = rest.find("character.find(") {
                    rest = &rest[at + "character.find(".len()..];
                    if let Some(name) = rest.strip_prefix('"').and_then(|r| r.split_once('"')) {
                        if is_name(name.0) && !module.register_on.contains(&name.0.to_string()) {
                            module.register_on.push(name.0.to_string());
                        }
                    }
                }
            }
        }
        if module.register_on.is_empty() {
            if let Some((entry, _)) = &module.moveset {
                let label = format!("register(\"entry {entry}\"");
                if let Some(line) = lua_text.lines().find(|line| line.contains(&label)) {
                    let rest = &line[line.find(&label).unwrap() + label.len()..];
                    if let Some(list) = rest.split_once('{').and_then(|(_, r)| r.split_once('}')) {
                        module.register_on = quoted_names(list.0)
                            .into_iter()
                            .filter(|name| is_name(name))
                            .collect();
                    }
                }
            }
        }
        module.register_on.truncate(1);

        let mut files = Vec::new();
        collect_files(dir, dir, &mut files)?;
        module.left_out = files
            .into_iter()
            .filter(|name| !used.contains(name))
            .collect();
        Ok(module)
    }
}

fn collect_files(root: &Path, dir: &Path, out: &mut Vec<String>) -> Result<(), String> {
    let mut items: Vec<PathBuf> = fs::read_dir(dir)
        .map_err(|error| format!("failed to list {}: {error}", dir.display()))?
        .filter_map(|item| item.ok().map(|item| item.path()))
        .collect();
    items.sort();
    for path in items {
        if path.is_dir() {
            collect_files(root, &path, out)?;
        } else if let Ok(name) = path.strip_prefix(root) {
            out.push(name.to_string_lossy().to_string());
        }
    }
    Ok(())
}

// ---------------------------------------------------------------- moveset diff

#[derive(Clone, Debug, Default)]
pub struct SectionDiff {
    pub section: usize,
    pub vanilla: usize,
    pub modded: usize,
    pub added: Vec<usize>,
    pub deleted: Vec<usize>,
    pub changed: Vec<(usize, usize)>,
    /// Vanilla records that were deleted from one place and appear unchanged at another.
    pub moved: Vec<(usize, usize)>,
    /// Bytes outside the records (head words 1-3, tail, or a section without fixed records).
    pub outside: Option<String>,
    /// The common-subsequence pairing had deletes, so records were paired by position (or by key)
    /// instead: the mod rewrote them in place, key words included.
    pub in_place: bool,
}

impl SectionDiff {
    pub fn is_empty(&self) -> bool {
        self.added.is_empty()
            && self.deleted.is_empty()
            && self.changed.is_empty()
            && self.moved.is_empty()
            && self.outside.is_none()
    }
}

type Words = Vec<u32>;

fn table_words(
    moveset: &Moveset,
    section: usize,
) -> Result<(Vec<u8>, Vec<Words>, Vec<u8>), String> {
    let table = moveset.table(section)?;
    Ok((
        table.head,
        table
            .records
            .iter()
            .map(|record| record_words(record))
            .collect(),
        table.tail,
    ))
}

fn pair_key(section: usize) -> usize {
    if section == 0 {
        1
    } else {
        key_word(section)
    }
}

/// Pairs each vanilla record with a mod record, in order: identical records first (longest
/// common subsequence), then records with the same key inside each gap, then the rest by position.
fn align(section: usize, old: &[Words], new: &[Words]) -> Result<Vec<Option<usize>>, String> {
    let mut pairs = vec![None; old.len()];
    let prefix = old.iter().zip(new).take_while(|(a, b)| a == b).count();
    let max_suffix = old.len().min(new.len()) - prefix;
    let suffix = old
        .iter()
        .rev()
        .zip(new.iter().rev())
        .take(max_suffix)
        .take_while(|(a, b)| a == b)
        .count();
    for (index, pair) in pairs.iter_mut().enumerate().take(prefix) {
        *pair = Some(index);
    }
    for back in 0..suffix {
        pairs[old.len() - 1 - back] = Some(new.len() - 1 - back);
    }
    let a = &old[prefix..old.len() - suffix];
    let b = &new[prefix..new.len() - suffix];
    let (n, m) = (a.len(), b.len());
    if n > 0 && m > 0 {
        if (n + 1) * (m + 1) > 80_000_000 {
            return Err(format!(
                "section {section}: {n} x {m} differing records are too many to align"
            ));
        }
        let width = m + 1;
        let mut lcs = vec![0u32; (n + 1) * width];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                lcs[i * width + j] = if a[i] == b[j] {
                    lcs[(i + 1) * width + j + 1] + 1
                } else {
                    lcs[(i + 1) * width + j].max(lcs[i * width + j + 1])
                };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if a[i] == b[j] {
                pairs[prefix + i] = Some(prefix + j);
                i += 1;
                j += 1;
            } else if lcs[(i + 1) * width + j] >= lcs[i * width + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    let key = pair_key(section);
    let gaps = |pairs: &[Option<usize>]| {
        let mut out = Vec::new();
        let (mut last_old, mut last_new) = (0usize, 0usize);
        for (index, pair) in pairs.iter().enumerate() {
            if let Some(partner) = pair {
                if index > last_old || *partner > last_new {
                    out.push((last_old..index, last_new..*partner));
                }
                last_old = index + 1;
                last_new = partner + 1;
            }
        }
        if last_old < old.len() || last_new < new.len() {
            out.push((last_old..old.len(), last_new..new.len()));
        }
        out
    };
    for (old_range, new_range) in gaps(&pairs) {
        let mut next = new_range.start;
        for index in old_range {
            if let Some(found) = (next..new_range.end).find(|&j| new[j][key] == old[index][key]) {
                pairs[index] = Some(found);
                next = found + 1;
            }
        }
    }
    for (old_range, new_range) in gaps(&pairs) {
        for (index, partner) in old_range.zip(new_range) {
            pairs[index] = Some(partner);
        }
    }
    Ok(pairs)
}

/// A pairing with no deleted record, for a section the mod changed in place (key words included):
/// every vanilla record by position when the counts match, else each vanilla record with the next
/// mod record of the same key, the skipped ones added.
fn pair_in_place(section: usize, old: &[Words], new: &[Words]) -> Option<Vec<Option<usize>>> {
    if old.len() == new.len() {
        return Some((0..old.len()).map(Some).collect());
    }
    let key = pair_key(section);
    let mut pairs = Vec::with_capacity(old.len());
    let mut next = 0;
    for record in old {
        let found = (next..new.len()).find(|&j| new[j][key] == record[key])?;
        pairs.push(Some(found));
        next = found + 1;
    }
    Some(pairs)
}

/// What changed in each section of a moveset, against vanilla.
pub fn diff_moveset(vanilla: &Moveset, modded: &Moveset) -> Result<Vec<SectionDiff>, String> {
    let mut out = Vec::new();
    for section in 0..SECTION_COUNT {
        let mut diff = SectionDiff {
            section,
            ..SectionDiff::default()
        };
        if RECORD_SIZES[section] == 0 {
            if vanilla.sections[section] != modded.sections[section] {
                diff.outside = Some(format!(
                    "section {section} has no fixed records and its bytes differ ({} vs {} bytes)",
                    vanilla.sections[section].len(),
                    modded.sections[section].len()
                ));
            }
            out.push(diff);
            continue;
        }
        let (old_head, old, old_tail) = table_words(vanilla, section)?;
        let (new_head, new, new_tail) = match table_words(modded, section) {
            Ok(table) => table,
            Err(error) => {
                diff.outside = Some(format!("the mod's {error}"));
                out.push(diff);
                continue;
            }
        };
        diff.vanilla = old.len();
        diff.modded = new.len();
        if old_head[4..] != new_head[4..] {
            diff.outside = Some(format!("section {section}: header words 1-3 differ"));
        } else if old_tail != new_tail {
            diff.outside = Some(format!(
                "section {section}: the {} bytes after the records differ from vanilla's {}",
                new_tail.len(),
                old_tail.len()
            ));
        }
        let mut pairs = align(section, &old, &new)?;
        let unpaired_new = new.len() - pairs.iter().flatten().count();
        if pairs.contains(&None) && unpaired_new > new.len().saturating_sub(old.len()) {
            if let Some(in_place) = pair_in_place(section, &old, &new) {
                pairs = in_place;
                diff.in_place = true;
            }
        }
        let paired: BTreeSet<usize> = pairs.iter().flatten().copied().collect();
        let mut added: Vec<usize> = (0..new.len()).filter(|j| !paired.contains(j)).collect();
        for (index, pair) in pairs.iter().enumerate() {
            match pair {
                Some(partner) if old[index] != new[*partner] => {
                    diff.changed.push((index, *partner))
                }
                Some(_) => {}
                None => {
                    if let Some(at) = added.iter().position(|&j| new[j] == old[index]) {
                        diff.moved.push((index, added.remove(at)));
                    } else {
                        diff.deleted.push(index);
                    }
                }
            }
        }
        diff.added = added;
        out.push(diff);
    }
    Ok(out)
}

// ---------------------------------------------------------------- emit

/// One reason a change cannot be written with the existing ops.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Refusal {
    pub entry: usize,
    pub section: Option<usize>,
    pub record: Option<usize>,
    pub reason: String,
}

impl std::fmt::Display for Refusal {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "entry {}", self.entry)?;
        if let Some(section) = self.section {
            write!(f, " section {section}")?;
        }
        if let Some(record) = self.record {
            write!(f, " record {record}")?;
        }
        write!(f, ": {}", self.reason)
    }
}

#[derive(Clone, Debug, Default)]
struct MovesetOps {
    copy_records: Vec<(usize, Vec<u32>)>,
    add_record: Vec<(usize, Words, bool)>,
    set: Vec<(usize, BTreeMap<usize, u32>, BTreeMap<usize, u32>)>,
}

fn hex_words(words: &[u32]) -> String {
    words
        .iter()
        .map(|word| format!("0x{word:x}"))
        .collect::<Vec<_>>()
        .join(", ")
}

fn short(words: &[u32]) -> String {
    let shown: Vec<String> = words
        .iter()
        .take(4)
        .map(|word| format!("0x{word:x}"))
        .collect();
    if words.len() > 4 {
        format!("[{}, ...]", shown.join(", "))
    } else {
        format!("[{}]", shown.join(", "))
    }
}

/// Sections `add_record` writes (`Moveset::add_record`): sections 0 and 7 and the sections
/// `copy_records` goes through. Section 10 is refused.
fn add_allowed(section: usize) -> bool {
    section < SECTION_COUNT && (section == 0 || section == 7 || copies_records(section))
}

struct Sources<'a> {
    linkdata: &'a LinkData,
    parsed: BTreeMap<usize, Option<Moveset>>,
}

impl Sources<'_> {
    fn get(&mut self, entry: usize) -> Option<&Moveset> {
        let linkdata = self.linkdata;
        self.parsed
            .entry(entry)
            .or_insert_with(|| {
                linkdata
                    .entry(entry)
                    .ok()
                    .and_then(|bytes| Moveset::parse(&bytes).ok())
            })
            .as_ref()
    }
}

fn emit_moveset(
    linkdata: &LinkData,
    entry: usize,
    vanilla: &Moveset,
    modded: &Moveset,
    diffs: &[SectionDiff],
) -> Result<MovesetOps, Vec<Refusal>> {
    let refuse = |section: usize, record: Option<usize>, reason: String| Refusal {
        entry,
        section: Some(section),
        record,
        reason,
    };
    let mut refusals = Vec::new();
    let mut new_tables: Vec<Vec<Words>> = vec![Vec::new(); SECTION_COUNT];
    for diff in diffs {
        let section = diff.section;
        if let Some(outside) = &diff.outside {
            refusals.push(refuse(
                section,
                None,
                format!("{outside}; no op writes bytes outside the records"),
            ));
        }
        for &index in &diff.deleted {
            refusals.push(refuse(
                section,
                Some(index),
                "deleted; convert emits no delete".to_string(),
            ));
        }
        for &(index, to) in &diff.moved {
            refusals.push(refuse(
                section,
                Some(index),
                format!("moved to position {to}; no op moves a record"),
            ));
        }
        if RECORD_SIZES[section] != 0 && diff.outside.is_none() {
            new_tables[section] = match table_words(modded, section) {
                Ok((_, records, _)) => records,
                Err(error) => {
                    refusals.push(refuse(section, None, error));
                    continue;
                }
            };
        }
        if !diff.added.is_empty() && !add_allowed(section) {
            for &index in &diff.added {
                refusals.push(refuse(
                    section,
                    Some(index),
                    format!(
                        "added {}; add_record takes no records in section {section}",
                        short(&new_tables[section][index])
                    ),
                ));
            }
        }
    }
    if !refusals.is_empty() {
        return Err(refusals);
    }

    let mut ops = MovesetOps::default();
    let added: BTreeMap<usize, Vec<usize>> = diffs
        .iter()
        .filter(|diff| !diff.added.is_empty())
        .map(|diff| (diff.section, diff.added.clone()))
        .collect();
    let mut taken: BTreeSet<(usize, usize)> = BTreeSet::new();

    let copy_sections: Vec<usize> = (0..SECTION_COUNT).filter(|&s| copies_records(s)).collect();
    let mut keys: BTreeSet<u32> = BTreeSet::new();
    for (&section, rows) in &added {
        if copies_records(section) {
            keys.extend(
                rows.iter()
                    .map(|&j| new_tables[section][j][key_word(section)]),
            );
        }
    }
    let vanilla_has = |key: u32| vanilla.has_key(key).map(|s| !s.is_empty()).unwrap_or(true);
    let mut sources = Sources {
        linkdata,
        parsed: BTreeMap::new(),
    };
    let mut copies: BTreeMap<usize, Vec<u32>> = BTreeMap::new();
    for key in keys.into_iter().filter(|&key| !vanilla_has(key)) {
        let wanted: BTreeMap<usize, Vec<(usize, &Words)>> = copy_sections
            .iter()
            .map(|&section| {
                let rows = added.get(&section).map_or(Vec::new(), |rows| {
                    rows.iter()
                        .filter(|&&j| new_tables[section][j][key_word(section)] == key)
                        .map(|&j| (j, &new_tables[section][j]))
                        .collect()
                });
                (section, rows)
            })
            .collect();
        let mut found = None;
        for source in MOVESET_ENTRIES.filter(|&e| e != entry) {
            let Some(moveset) = sources.get(source) else {
                continue;
            };
            let matches = copy_sections.iter().all(|&section| {
                let Ok(table) = moveset.table(section) else {
                    return false;
                };
                let theirs: Vec<Words> = table
                    .records
                    .iter()
                    .filter(|record| oppw4_modkit::moveset::word(record, key_word(section)) == key)
                    .map(|record| record_words(record))
                    .collect();
                let ours: Vec<&Words> = wanted[&section].iter().map(|(_, words)| *words).collect();
                theirs.len() == ours.len() && theirs.iter().zip(&ours).all(|(a, b)| a == *b)
            });
            if matches && wanted.values().any(|rows| !rows.is_empty()) {
                found = Some(source);
                break;
            }
        }
        if let Some(source) = found {
            copies.entry(source).or_default().push(key);
            for (&section, rows) in &wanted {
                taken.extend(rows.iter().map(|(j, _)| (section, *j)));
            }
        }
    }
    ops.copy_records = copies.into_iter().collect();

    let mut state = vanilla.clone();
    for (source, keys) in &ops.copy_records {
        let Some(from) = sources.get(*source).cloned() else {
            continue;
        };
        if let Err(error) = state.copy_records(&from, keys) {
            return Err(vec![Refusal {
                entry,
                section: None,
                record: None,
                reason: format!("copy_records from entry {source}: {error}"),
            }]);
        }
    }
    for (&section, rows) in &added {
        let key = if section == 0 { 1 } else { key_word(section) };
        for &j in rows {
            if taken.contains(&(section, j)) {
                continue;
            }
            let words = new_tables[section][j].clone();
            let present: Vec<Words> = match state.table(section) {
                Ok(table) => table
                    .records
                    .iter()
                    .map(|record| record_words(record))
                    .filter(|record| record[key] == words[key])
                    .collect(),
                Err(error) => {
                    refusals.push(refuse(section, Some(j), error));
                    continue;
                }
            };
            let append = !present.is_empty();
            if append {
                if key != 0 {
                    refusals.push(refuse(
                        section,
                        Some(j),
                        format!(
                            "added {} under key w{key} = 0x{:x}, which the section already has; add_record appends only on word 0 keys",
                            short(&words),
                            words[key]
                        ),
                    ));
                    continue;
                }
                if present.iter().any(|record| record[1] == words[1]) {
                    refusals.push(refuse(
                        section,
                        Some(j),
                        format!(
                            "added {} shares key 0x{:x} and word 1 = 0x{:x} with a record already there; add_record refuses that",
                            short(&words),
                            words[0],
                            words[1]
                        ),
                    ));
                    continue;
                }
            }
            if let Err(error) = state.add_record(section, &words, append) {
                refusals.push(refuse(section, Some(j), format!("add_record: {error}")));
                continue;
            }
            ops.add_record.push((section, words, append));
        }
    }
    if !refusals.is_empty() {
        return Err(refusals);
    }

    for section in 0..SECTION_COUNT {
        if RECORD_SIZES[section] == 0 {
            continue;
        }
        let mut current: Vec<Words> = match state.table(section) {
            Ok(table) => table
                .records
                .iter()
                .map(|record| record_words(record))
                .collect(),
            Err(error) => {
                refusals.push(refuse(section, None, error));
                continue;
            }
        };
        let target = &new_tables[section];
        if current.len() != target.len() {
            refusals.push(refuse(
                section,
                None,
                format!(
                    "after the adds the section has {} records, the mod {}",
                    current.len(),
                    target.len()
                ),
            ));
            continue;
        }
        let mut groups: Vec<(Words, Words, Vec<usize>)> = Vec::new();
        let mut by_old: BTreeMap<Words, usize> = BTreeMap::new();
        for (at, (have, want)) in current.iter().zip(target).enumerate() {
            if have == want {
                continue;
            }
            match by_old.get(have) {
                Some(&group) if groups[group].1 == *want => groups[group].2.push(at),
                Some(&group) => {
                    refusals.push(refuse(
                        section,
                        Some(at),
                        format!(
                            "identical records {} become {} at record {} and {} here; a set cannot tell them apart",
                            short(have),
                            short(&groups[group].1),
                            groups[group].2[0],
                            short(want)
                        ),
                    ));
                }
                None => {
                    by_old.insert(have.clone(), groups.len());
                    groups.push((have.clone(), want.clone(), vec![at]));
                }
            }
        }
        let mut pending = groups;
        let mut ordered = Vec::new();
        while !pending.is_empty() {
            let ready = (0..pending.len()).find(|&index| {
                !pending
                    .iter()
                    .enumerate()
                    .any(|(other, group)| other != index && group.0 == pending[index].1)
            });
            match ready {
                Some(index) => ordered.push(pending.remove(index)),
                None => {
                    let (old, new, targets) = &pending[0];
                    refusals.push(refuse(
                        section,
                        Some(targets[0]),
                        format!(
                            "{} -> {} is part of a cycle of {} changes that trade words (a swap); each set would also hit the record the previous one made",
                            short(old),
                            short(new),
                            pending.len()
                        ),
                    ));
                    break;
                }
            }
        }
        for (old, new, targets) in ordered {
            let wanted: BTreeSet<usize> = targets.iter().copied().collect();
            let key = pair_key(section);
            let mut matches: BTreeMap<usize, u32> = BTreeMap::from([(key, old[key])]);
            let hits = |matches: &BTreeMap<usize, u32>, current: &[Words]| -> BTreeSet<usize> {
                (0..current.len())
                    .filter(|&at| matches.iter().all(|(&w, &v)| current[at][w] == v))
                    .collect()
            };
            let mut hit = hits(&matches, &current);
            while hit != wanted {
                let best = (0..old.len())
                    .filter(|w| !matches.contains_key(w))
                    .map(|w| {
                        let left = hit.iter().filter(|&&at| current[at][w] == old[w]).count();
                        (left, w)
                    })
                    .min();
                match best {
                    Some((left, w)) if left < hit.len() => {
                        matches.insert(w, old[w]);
                        hit = hits(&matches, &current);
                    }
                    _ => break,
                }
            }
            if hit != wanted {
                let other = hit.difference(&wanted).next().copied().unwrap_or(0);
                refusals.push(refuse(
                    section,
                    Some(targets[0]),
                    format!(
                        "{} -> {}: record {other} has the same words and must stay (identical records); no set matches only the intended records",
                        short(&old),
                        short(&new)
                    ),
                ));
                continue;
            }
            let values: BTreeMap<usize, u32> = (0..old.len())
                .filter(|&w| old[w] != new[w])
                .map(|w| (w, new[w]))
                .collect();
            for &at in &targets {
                current[at] = new.clone();
            }
            ops.set.push((section, matches, values));
        }
    }
    if !refusals.is_empty() {
        return Err(refusals);
    }
    Ok(ops)
}

fn ops_toml(entry: usize, register_on: &[String], ops: &MovesetOps) -> String {
    let names = register_on
        .iter()
        .map(|name| format!("\"{}\"", toml_text(name)))
        .collect::<Vec<_>>()
        .join(", ");
    let mut out = format!("\n[moveset]\nentry = {entry}\nregister_on = [{names}]\n");
    for (source, keys) in &ops.copy_records {
        out.push_str(&format!(
            "\n[[moveset.copy_records]]\nfrom_entry = {source}\nkeys = [{}]\n",
            hex_words(keys)
        ));
    }
    for (section, words, append) in &ops.add_record {
        out.push_str(&format!(
            "\n[[moveset.add_record]]\nsection = {section}\nwords = [{}]\n",
            hex_words(words)
        ));
        if *append {
            out.push_str("append = true\n");
        }
    }
    let pairs = |map: &BTreeMap<usize, u32>| {
        map.iter()
            .map(|(w, v)| format!("w{w} = 0x{v:x}"))
            .collect::<Vec<_>>()
            .join(", ")
    };
    for (section, matches, values) in &ops.set {
        out.push_str(&format!(
            "\n[[moveset.set]]\nsection = {section}\nwhere = {{ {} }}\nset = {{ {} }}\n",
            pairs(matches),
            pairs(values)
        ));
    }
    out
}

fn toml_text(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

// ---------------------------------------------------------------- the whole conversion

#[derive(Debug, Default)]
pub struct Conversion {
    /// Report lines: per section added / deleted / changed / moved, per table rows.
    pub report: Vec<String>,
    pub refusals: Vec<Refusal>,
    /// The emitted `edits.toml`, when every change is expressible.
    pub edits: Option<String>,
    /// Entries the original mod gives, after its own row patches.
    pub expected: BTreeMap<usize, Vec<u8>>,
    /// Lines of the byte compare, when it ran.
    pub proof: Vec<String>,
    /// The first entry and offset `apply` gets wrong, if any.
    pub mismatch: Option<String>,
}

/// The entries the original mod gives: its moveset and table payloads, then its own row patches
/// applied to vanilla.
pub fn expected_entries(
    linkdata: &LinkData,
    module: &FullMod,
) -> Result<BTreeMap<usize, Vec<u8>>, String> {
    let mut out = module.tables.clone();
    if let Some((entry, bytes)) = &module.moveset {
        out.insert(*entry, bytes.clone());
    }
    if let Some(text) = &module.rows_text {
        let recipe = rows_recipe(module, text)?;
        let applied = rows::apply(
            linkdata,
            &[RowMod {
                id: &recipe.info.id,
                rows: &recipe.row,
                needs: &recipe.need,
            }],
        );
        if let Some((_, reason)) = applied.refused.first() {
            return Err(format!(
                "the input's own row patches do not apply to this archive: {reason}"
            ));
        }
        if !applied.repoints.is_empty() {
            return Err("the input's row patches split rows for a moveset (`for`); convert does not carry those".to_string());
        }
        for (entry, bytes) in applied.entries {
            if out.contains_key(&entry) {
                return Err(format!(
                    "entry {entry} is both replaced whole and row-patched by the input"
                ));
            }
            out.insert(entry, bytes);
        }
    }
    Ok(out)
}

fn header(module: &FullMod) -> String {
    format!(
        "[mod]\nid = \"{}\"\nname = \"{}\"\ncreator = \"{}\"\n",
        toml_text(&module.id),
        toml_text(&module.name),
        toml_text(&module.creator)
    )
}

fn rows_recipe(module: &FullMod, text: &str) -> Result<Recipe, String> {
    Recipe::parse(&format!("{}\n{text}", header(module)))
        .map_err(|error| format!("row patches: {error}"))
}

/// Converts one mod. Emits an `edits.toml` only when every change is expressible, and then
/// proves it with `apply`.
pub fn convert(linkdata: &LinkData, module: &FullMod) -> Result<Conversion, String> {
    let mut out = Conversion {
        expected: expected_entries(linkdata, module)?,
        ..Conversion::default()
    };
    let mut body = String::new();

    if let Some((entry, bytes)) = &module.moveset {
        let entry = *entry;
        if !MOVESET_ENTRIES.contains(&entry) {
            return Err(format!("entry {entry} is not a moveset entry (68-267)"));
        }
        let modded =
            Moveset::parse(bytes).map_err(|error| format!("mod entry {entry}: {error}"))?;
        let base = linkdata.entry(entry)?;
        let vanilla =
            Moveset::parse(&base).map_err(|error| format!("vanilla entry {entry}: {error}"))?;
        out.report.push(format!(
            "entry {entry}: moveset, mod {} bytes, vanilla {} bytes",
            bytes.len(),
            base.len()
        ));
        if modded.to_binary() != *bytes {
            out.refusals.push(Refusal {
                entry,
                section: None,
                record: None,
                reason: "the payload's section layout is not the one apply writes (sections out of order or unpadded)".to_string(),
            });
        }
        let diffs = diff_moveset(&vanilla, &modded)?;
        let mut any = false;
        for diff in &diffs {
            if diff.is_empty() {
                continue;
            }
            any = true;
            out.report.push(format!(
                "  s{:<2} records {} -> {}: added {}, deleted {}, changed {}, moved {}{}{}",
                diff.section,
                diff.vanilla,
                diff.modded,
                diff.added.len(),
                diff.deleted.len(),
                diff.changed.len(),
                diff.moved.len(),
                if diff.in_place {
                    " (paired by position: rewritten in place, key words included)"
                } else {
                    ""
                },
                diff.outside
                    .as_ref()
                    .map_or(String::new(), |text| format!("; {text}"))
            ));
        }
        if !any {
            out.report
                .push("  no record differs from vanilla".to_string());
        } else if out.refusals.is_empty() {
            match emit_moveset(linkdata, entry, &vanilla, &modded, &diffs) {
                Ok(ops) => {
                    out.report.push(format!(
                        "  ops: {} copy_records ({} keys), {} add_record, {} set",
                        ops.copy_records.len(),
                        ops.copy_records
                            .iter()
                            .map(|(_, keys)| keys.len())
                            .sum::<usize>(),
                        ops.add_record.len(),
                        ops.set.len()
                    ));
                    body.push_str(&ops_toml(entry, &module.register_on, &ops));
                }
                Err(refusals) => out.refusals.extend(refusals),
            }
        }
    }

    for (&table, bytes) in &module.tables {
        let base = linkdata.entry(table)?;
        if *bytes == base {
            out.report
                .push(format!("entry {table}: same as vanilla, left out"));
            continue;
        }
        if !rows::row_tables().contains(&table) {
            out.refusals.push(Refusal {
                entry: table,
                section: None,
                record: None,
                reason: format!("entry {table} takes no row patches (supported: {})", table::entries_text()),
            });
            continue;
        }
        match rows::diff_toml(table, &base, bytes) {
            Ok(text) => {
                out.report.push(format!(
                    "entry {table}: table, mod {} bytes, {} row patches",
                    bytes.len(),
                    text.matches("[[row]]").count()
                ));
                body.push_str(&text);
            }
            Err(error) => out.refusals.push(Refusal {
                entry: table,
                section: None,
                record: None,
                reason: error,
            }),
        }
    }

    if let Some(text) = &module.rows_text {
        out.report.push(format!(
            "row patches carried from the input: {}",
            text.matches("[[row]]").count()
        ));
        body.push('\n');
        body.push_str(text);
    }
    for note in &module.notes {
        out.report.push(format!("note: {note}"));
    }
    if !module.left_out.is_empty() {
        out.report.push(format!(
            "not carried ({} files): {}",
            module.left_out.len(),
            module.left_out.join(", ")
        ));
    }
    if !out.refusals.is_empty() {
        return Ok(out);
    }
    if body.trim().is_empty() {
        out.refusals.push(Refusal {
            entry: 0,
            section: None,
            record: None,
            reason: "the mod changes nothing against this archive".to_string(),
        });
        return Ok(out);
    }
    if module.moveset.is_some() && module.register_on.is_empty() && body.contains("[moveset]") {
        return Err("no character name found in mod.lua; pass --register-on name".to_string());
    }

    let draft = format!("{}{body}", header(module));
    let recipe = Recipe::parse(&draft)
        .map_err(|error| format!("emitted edits.toml does not parse: {error}"))?;
    let edits = pinned_source(linkdata, &recipe).map_err(|error| error.to_string())?;
    let recipe = Recipe::parse(&edits)
        .map_err(|error| format!("emitted edits.toml does not parse: {error}"))?;
    let (proof, mismatch) = prove(linkdata, &recipe, &out.expected);
    out.proof = proof;
    out.mismatch = mismatch;
    out.edits = Some(edits);
    Ok(out)
}

/// Applies `recipe` to vanilla with `build::apply` and compares every entry it produces with
/// `expected`, both ways; an entry one side lacks is taken as vanilla.
pub fn prove(
    linkdata: &LinkData,
    recipe: &Recipe,
    expected: &BTreeMap<usize, Vec<u8>>,
) -> (Vec<String>, Option<String>) {
    let applied = apply(linkdata, std::slice::from_ref(recipe));
    if let Some((id, reason)) = applied.refused.first() {
        return (Vec::new(), Some(format!("apply refused {id}: {reason}")));
    }
    if applied.applied != [recipe.info.id.clone()] {
        return (
            Vec::new(),
            Some(format!("apply applied {:?}", applied.applied)),
        );
    }
    compare_entries(linkdata, &applied.entries, expected)
}

/// Compares two entry sets byte for byte; an entry one side lacks is taken as vanilla.
pub fn compare_entries(
    linkdata: &LinkData,
    produced: &BTreeMap<usize, Vec<u8>>,
    expected: &BTreeMap<usize, Vec<u8>>,
) -> (Vec<String>, Option<String>) {
    let mut lines = Vec::new();
    let entries: BTreeSet<usize> = produced.keys().chain(expected.keys()).copied().collect();
    for entry in entries {
        let vanilla = || linkdata.entry(entry).unwrap_or_default();
        let have = produced.get(&entry).cloned().unwrap_or_else(vanilla);
        let want = expected.get(&entry).cloned().unwrap_or_else(vanilla);
        if have != want {
            let offset = have
                .iter()
                .zip(&want)
                .position(|(a, b)| a != b)
                .unwrap_or(have.len().min(want.len()));
            return (
                lines,
                Some(format!(
                    "entry {entry} differs at offset 0x{offset:x} (apply gives {} bytes, the mod {})",
                    have.len(),
                    want.len()
                )),
            );
        }
        lines.push(format!("entry {entry}: identical, {} bytes", have.len()));
    }
    (lines, None)
}

/// The converted mod's files: `mod.toml` (the input's, else a new one), `mod.lua` and `edits.toml`.
pub fn mod_files(module: &FullMod, edits: &str) -> Vec<(String, Vec<u8>)> {
    let toml = module
        .mod_toml
        .clone()
        .unwrap_or_else(|| lua::mod_toml(&module.id, &module.name, &module.creator));
    vec![
        (
            "mod.lua".to_string(),
            lua::patch_lua(&module.id).into_bytes(),
        ),
        ("mod.toml".to_string(), toml.into_bytes()),
        (PATCH_FILE.to_string(), edits.as_bytes().to_vec()),
    ]
}
