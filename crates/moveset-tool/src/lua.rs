use crate::recipe::LuaStyle;

pub struct MovesetPart<'a> {
    pub entry: usize,
    pub file: &'a str,
    pub register_on: &'a [String],
}

pub struct HexPart<'a> {
    pub entry: usize,
    pub var: &'a str,
    pub hex: &'a str,
}

const PROBE_HEADER: &str = r#"local mp = require("moveset_patcher")

local function register(label, targets, tries)
  local notes = {}
  for _, name in ipairs(targets) do
    local target = character.find(name)
    if target == nil then
      notes[#notes + 1] = "character.find(" .. name .. ") returned nil"
    else
      for _, t in ipairs(tries) do
        local ok, mv = pcall(t[2])
        if ok and mv ~= nil then
          local ok2, err2 = pcall(function() target:replace_movesets(mv) end)
          if ok2 then
            print("@ID: " .. label .. " registered on " .. name .. " via " .. t[1])
            return
          end
          notes[#notes + 1] = name .. " " .. t[1] .. " replace: " .. tostring(err2)
        else
          notes[#notes + 1] = name .. " " .. t[1] .. ": " .. tostring(mv)
        end
      end
    end
  end
  error("@ID: " .. label .. " failed | " .. table.concat(notes, " | "))
end"#;

const PROBE_MOVESET: &str = r#"local file = "@FILE"
register("entry @N", @TARGETS, {
  { "moveset_file(file, {target_entry=@N})", function() return mp.moveset_file(file, { target_entry = @N }) end },
  { "moveset_file(file, @N)", function() return mp.moveset_file(file, @N) end },
  { "moveset{payload_file, target_entry}", function() return mp.moveset({ payload_file = file, target_entry = @N }) end },
  { "moveset{id, payload_file, target_entry}", function() return mp.moveset({ id = "@ID", payload_file = file, target_entry = @N }) end },
  { "moveset(file, {target_entry=@N})", function() return mp.moveset(file, { target_entry = @N }) end },
})"#;

const PROBE_HEX: &str = r#"local @VAR = "@HEX"
register("entry @N", @TARGETS, {
  { "moveset{payload_hex, target_entry=@N}", function() return mp.moveset({ payload_hex = @VAR, target_entry = @N }) end },
  { "moveset{id, payload_hex, target_entry=@N}", function() return mp.moveset({ id = "@ID_@VAR", payload_hex = @VAR, target_entry = @N }) end },
})"#;

/// mod.lua for one mod.
pub fn mod_lua(
    style: LuaStyle,
    id: &str,
    moveset: Option<&MovesetPart>,
    hex: &[HexPart],
    hex_register_on: &[String],
) -> String {
    match style {
        LuaStyle::Probe => probe_lua(id, moveset, hex, hex_register_on),
        LuaStyle::Direct => direct_lua(moveset, hex, hex_register_on),
    }
}

fn probe_lua(
    id: &str,
    moveset: Option<&MovesetPart>,
    hex: &[HexPart],
    hex_register_on: &[String],
) -> String {
    let mut blocks = vec![PROBE_HEADER.replace("@ID", id)];
    if let Some(part) = moveset {
        blocks.push(
            PROBE_MOVESET
                .replace("@FILE", &lua_escape(part.file))
                .replace("@TARGETS", &lua_list(part.register_on))
                .replace("@ID", id)
                .replace("@N", &part.entry.to_string()),
        );
    }
    for part in hex {
        blocks.push(
            PROBE_HEX
                .replace("@HEX", part.hex)
                .replace("@TARGETS", &lua_list(hex_register_on))
                .replace("@ID", id)
                .replace("@VAR", part.var)
                .replace("@N", &part.entry.to_string()),
        );
    }
    let mut out = blocks.join("\n\n");
    out.push('\n');
    out
}

fn direct_lua(
    moveset: Option<&MovesetPart>,
    hex: &[HexPart],
    hex_register_on: &[String],
) -> String {
    let mut out = String::from("local moveset_patcher = require(\"moveset_patcher\")\n");
    if let Some(part) = moveset {
        out.push_str(&format!(
            "\nlocal moveset = moveset_patcher.moveset_file(\"{}\")\n\ncharacter.find(\"{}\"):replace_movesets(moveset)\n",
            lua_escape(part.file),
            lua_escape(&part.register_on[0]),
        ));
    }
    for part in hex {
        out.push_str(&format!(
            "\nlocal {var} = \"{hex}\"\ncharacter.find(\"{name}\"):replace_movesets(moveset_patcher.moveset({{ payload_hex = {var}, target_entry = {entry} }}))\n",
            var = part.var,
            hex = part.hex,
            name = lua_escape(&hex_register_on[0]),
            entry = part.entry,
        ));
    }
    out
}

/// Blocks for a recipe's `[[extra_moveset]]` entries, appended to its mod.lua.
pub fn extra_movesets_lua(style: LuaStyle, id: &str, parts: &[HexPart], register_on: &[String]) -> String {
    let mut out = String::new();
    for part in parts {
        match style {
            LuaStyle::Probe => {
                out.push('\n');
                out.push_str(
                    &PROBE_HEX
                        .replace("@HEX", part.hex)
                        .replace("@TARGETS", &lua_list(register_on))
                        .replace("@ID", id)
                        .replace("@VAR", part.var)
                        .replace("@N", &part.entry.to_string()),
                );
                out.push('\n');
            }
            LuaStyle::Direct => out.push_str(&format!(
                "\nlocal {var} = \"{hex}\"\ncharacter.find(\"{name}\"):replace_movesets(moveset_patcher.moveset({{ payload_hex = {var}, target_entry = {entry} }}))\n",
                var = part.var,
                hex = part.hex,
                name = lua_escape(&register_on[0]),
                entry = part.entry,
            )),
        }
    }
    out
}

pub const PATCH_FILE: &str = "edits.toml";

pub fn patch_lua(id: &str) -> String {
    let id = lua_escape(id);
    format!(
        "local mp = require(\"moveset_patcher\")\nif mp.patch == nil then\n  error(\"{id}: this moveset_patcher has no patch(); install the one built with moveset-tool's patch layout\")\nend\nmp.patch(\"{PATCH_FILE}\")\nprint(\"{id}: edits queued from {PATCH_FILE}\")\n"
    )
}

pub fn hex_lua(bytes: &[u8]) -> String {
    format!("return \"{}\"\n", to_hex(bytes))
}

pub fn to_hex(bytes: &[u8]) -> String {
    let mut out = String::with_capacity(bytes.len() * 2);
    for byte in bytes {
        out.push_str(&format!("{byte:02x}"));
    }
    out
}

pub fn mod_toml(id: &str, name: &str, creator: &str) -> String {
    format!(
        "[mod]\nid = \"{}\"\nname = \"{}\"\ncreator = \"{}\"\n\n[uses]\nplugins = [\"moveset_patcher\"]\n\n[entry]\nlua = \"mod.lua\"\n",
        toml_escape(id),
        toml_escape(name),
        toml_escape(creator),
    )
}

fn lua_list(names: &[String]) -> String {
    let quoted = names
        .iter()
        .map(|name| format!("\"{}\"", lua_escape(name)))
        .collect::<Vec<_>>()
        .join(", ");
    format!("{{ {quoted} }}")
}

fn lua_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}

fn toml_escape(text: &str) -> String {
    text.replace('\\', "\\\\").replace('"', "\\\"")
}
