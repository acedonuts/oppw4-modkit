use std::{
    ffi::{c_void, CString},
    fs,
    io::Read,
    path::{Path, PathBuf},
};

use mlua::{Function, Lua, Table};
use oppw4_modkit::recipe::{Recipe, SETTINGS_FILE};
use plugin_sdk::{cstring_lossy, HostApi, Oppw4LuaModule, PluginError};

use crate::{
    constants::{MODULE_IDS, PLUGIN_ID},
    log, payload, state,
};

pub(crate) fn register(host: HostApi<'_>) {
    for name in &MODULE_IDS {
        let id = cstring_lossy(name);
        let module = module_descriptor(&id, name);
        let result = match host.lua().register_module(&module) {
            Ok(()) => 0,
            Err(PluginError::HostCallFailed { code, .. }) => code,
            Err(_) => -1,
        };
        if result != 0 {
            log::write(
                host,
                format!("{name} lua module register failed result={result}"),
            );
        }
    }
}

fn module_descriptor(id: &CString, name: &'static &'static str) -> Oppw4LuaModule {
    Oppw4LuaModule {
        plugin_id: id.as_ptr(),
        module_name: id.as_ptr(),
        module_context: (name as *const &'static str).cast_mut().cast(),
        register: Some(register_moveset_module),
    }
}

unsafe extern "system" fn register_moveset_module(context: *mut c_void, lua: *mut c_void) -> i32 {
    let Some(lua) = lua.cast::<Lua>().as_ref() else {
        return -1;
    };
    let Some(name) = context.cast::<&'static str>().as_ref() else {
        return -1;
    };
    match moveset_module(lua, name).and_then(|table| lua_api::register_module(lua, name, table)) {
        Ok(()) => 0,
        Err(_) => -2,
    }
}

fn moveset_module(lua: &Lua, name: &str) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.set("id", name)?;
    table.set("moveset", lua.create_function(moveset_definition)?)?;
    table.set("moveset_file", lua.create_function(moveset_file)?)?;
    table.set("patch", lua.create_function(patch)?)?;
    table.set(
        "__oppw4_on_import",
        lua.create_function(|lua, ()| register_character_extensions(lua))?,
    )?;
    Ok(table)
}

fn register_character_extensions(lua: &Lua) -> mlua::Result<()> {
    let register: Function = lua.globals().get("__oppw4_register_character_method")?;
    register.call::<()>((
        PLUGIN_ID,
        "replace_movesets",
        lua.create_function(replace_movesets)?,
    ))?;
    crate::skin::lua::add_character_methods(lua, PLUGIN_ID)
}

fn moveset_definition(lua: &Lua, definition: Table) -> mlua::Result<Table> {
    let (payload, file_entry) =
        if let Some(path) = definition.get::<Option<String>>("payload_file")? {
            read_payload_file(lua, Path::new(&path))?
        } else {
            (payload::from_lua_table(definition.clone())?, None)
        };

    let output = lua.create_table()?;
    if let Some(entry) = definition.get::<Option<u16>>("target_entry")? {
        output.set("target_entry", entry)?;
    }
    if let Some(entry) = definition.get::<Option<u16>>("entry")?.or(file_entry) {
        output.set("source_entry", entry)?;
    }
    output.set("payload", lua.create_string(&payload)?)?;
    Ok(output)
}

fn moveset_file(lua: &Lua, path: String) -> mlua::Result<Table> {
    let source = read_mod_text(lua, Path::new(&path))?;
    let definition = lua.load(&source).set_name(path).eval::<Table>()?;
    moveset_definition(lua, definition)
}

fn patch(lua: &Lua, path: String) -> mlua::Result<()> {
    let text = read_mod_text(lua, Path::new(&path))?;
    let mut recipe = Recipe::parse(&text)
        .map_err(|error| mlua::Error::external(format!("{path}: {error}")))?;
    let mod_id = lua
        .globals()
        .get::<Option<String>>("__oppw4_mod_id")?
        .unwrap_or_default();
    let id = recipe.info.id.clone();
    if !recipe.setting.is_empty() {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let env = |name: &str| std::env::var(name).ok();
        for line in read_settings(lua, &mut recipe, Path::new(&path), &mod_id, &args, env)? {
            log::write_global(format!("settings mod={mod_id} recipe={id}: {line}"));
        }
        for line in recipe.switch_off() {
            log::write_global(format!("settings mod={mod_id} recipe={id}: {line}"));
        }
    }
    if recipe.changes_nothing() {
        log::write_global(format!("moveset edits skipped mod={mod_id} recipe={id}: nothing left to apply"));
        return Ok(());
    }
    let queued = state::with_mut(|state| state.queue_recipe(recipe))
        .ok_or_else(|| mlua::Error::external("oppw4_modkit state is not initialized"))?;
    log::write_global(format!(
        "moveset edits queued mod={mod_id} recipe={id} file={path} queued={queued}"
    ));
    Ok(())
}

/// Reads the settings file next to the edits file into the recipe, writing it with the defaults
/// when a folder mod has none. Returns the lines to log.
fn read_settings(
    lua: &Lua,
    recipe: &mut Recipe,
    edits: &Path,
    mod_id: &str,
    args: &[String],
    env: impl Fn(&str) -> Option<String>,
) -> mlua::Result<Vec<String>> {
    let file = edits.with_file_name(SETTINGS_FILE);
    let mut lines = Vec::new();
    let text = if is_current_mod_zip(lua)? {
        match read_mod_bytes(lua, &file) {
            Ok(bytes) => Some(String::from_utf8_lossy(&bytes).into_owned()),
            Err(error) if is_zip_entry_missing(&error) => None,
            Err(error) => {
                lines.push(format!("could not read {} from the zip, using the defaults: {error}", file.display()));
                None
            }
        }
    } else {
        let full = resolve_directory_mod_file(lua, &file)?;
        if full.is_file() {
            Some(fs::read_to_string(&full).map_err(mlua::Error::external)?)
        } else {
            match fs::write(&full, recipe.settings_text()) {
                Ok(()) => lines.push(format!("wrote {} with the defaults", full.display())),
                Err(error) => lines.push(format!("could not write {}: {error}", full.display())),
            }
            None
        }
    };
    if let Some(text) = text {
        lines.extend(recipe.apply_settings(&text));
    }
    lines.extend(recipe.apply_launch_overrides(mod_id, args, env));
    let values: Vec<String> = recipe.settings.iter().map(|(name, value)| format!("{name}={value}")).collect();
    lines.push(format!("values {}", values.join(" ")));
    Ok(lines)
}

fn replace_movesets(lua: &Lua, (character, moveset): (Table, Table)) -> mlua::Result<()> {
    let entry = resolve_entry(&character, &moveset)?;
    let payload = moveset
        .get::<Option<mlua::String>>("payload")?
        .ok_or_else(|| mlua::Error::external("replace_movesets expects moveset.payload"))?;
    let character_name = character
        .get::<Option<String>>("canonical")?
        .or_else(|| character.get::<Option<String>>("name").ok().flatten())
        .unwrap_or_else(|| "unknown".to_string());
    let payload_len = payload.as_bytes().len();
    let mod_id = lua
        .globals()
        .get::<Option<String>>("__oppw4_mod_id")?
        .unwrap_or_else(|| format!("character {character_name}"));
    let warning = state::with_mut(|state| {
        state.set_entry_patch(entry as usize, payload.as_bytes().to_vec(), &mod_id)
    })
    .ok_or_else(|| mlua::Error::external("oppw4_modkit state is not initialized"))?;
    if let Some(warning) = warning {
        log::write_global(warning);
    }
    log::write_global(format!(
        "moveset patch registered character={character_name} entry={entry} bytes={payload_len} patches={}",
        state::with_mut(|state| state.edit_count()).unwrap_or(0)
    ));
    Ok(())
}

fn resolve_entry(character: &Table, moveset: &Table) -> mlua::Result<u16> {
    if let Some(entry) = moveset.get::<Option<u16>>("target_entry")? {
        return Ok(entry);
    }
    if let Some(entry) = character.get::<Option<u16>>("moveset_linkdata_entry")? {
        return Ok(entry);
    }
    let name = character
        .get::<Option<String>>("canonical")?
        .or_else(|| character.get::<Option<String>>("name").ok().flatten())
        .unwrap_or_default();
    if let Some(entry) = fallback_entry(&name) {
        return Ok(entry);
    }
    if let Some(entry) = moveset.get::<Option<u16>>("entry")? {
        return Ok(entry);
    }
    if let Some(entry) = moveset.get::<Option<u16>>("source_entry")? {
        return Ok(entry);
    }
    Err(mlua::Error::external(format!(
        "no moveset LINKDATA_A entry known for character={name}; pass target_entry = ... in moveset()"
    )))
}

fn fallback_entry(name: &str) -> Option<u16> {
    match normalize(name).as_str() {
        "garp" | "garp_yng" | "young_garp" => Some(247),
        "rayleigh" | "rayleigh_yng" | "young_rayleigh" => Some(248),
        _ => None,
    }
}

fn read_payload_file(lua: &Lua, path: &Path) -> mlua::Result<(Vec<u8>, Option<u16>)> {
    if is_current_mod_zip(lua)? {
        let bytes = read_mod_bytes(lua, path)?;
        return match path.extension().and_then(|extension| extension.to_str()) {
            Some(extension) if extension.eq_ignore_ascii_case("json") => {
                let text = String::from_utf8(bytes).map_err(mlua::Error::external)?;
                let entry = payload::json_entry(&text).map_err(mlua::Error::external)?;
                let bytes = payload::from_json_str(&text).map_err(mlua::Error::external)?;
                Ok((bytes, entry))
            }
            Some(extension) if extension.eq_ignore_ascii_case("bin") => Ok((bytes, None)),
            Some(extension)
                if extension.eq_ignore_ascii_case("txt")
                    || extension.eq_ignore_ascii_case("hex") =>
            {
                let text = String::from_utf8(bytes).map_err(mlua::Error::external)?;
                crate::hex::parse_payload(&text)
                    .map(|payload| (payload, None))
                    .map_err(mlua::Error::external)
            }
            Some(extension) => Err(mlua::Error::external(format!(
                "unsupported patch extension: {extension}"
            ))),
            None => Err(mlua::Error::external("patch missing extension")),
        };
    }
    let path = resolve_directory_mod_file(lua, path)?;
    if path
        .extension()
        .is_some_and(|extension| extension.eq_ignore_ascii_case("json"))
    {
        let text = fs::read_to_string(&path).map_err(mlua::Error::external)?;
        let entry = payload::json_entry(&text).map_err(mlua::Error::external)?;
        let bytes = payload::from_json_str(&text).map_err(mlua::Error::external)?;
        return Ok((bytes, entry));
    }
    crate::hex::read_payload(&path)
        .map(|payload| (payload, None))
        .map_err(mlua::Error::external)
}

fn read_mod_text(lua: &Lua, path: &Path) -> mlua::Result<String> {
    if is_current_mod_zip(lua)? {
        let bytes = read_mod_bytes(lua, path)?;
        return String::from_utf8(bytes).map_err(mlua::Error::external);
    }
    let path = resolve_directory_mod_file(lua, path)?;
    fs::read_to_string(path).map_err(mlua::Error::external)
}

fn read_mod_bytes(lua: &Lua, path: &Path) -> mlua::Result<Vec<u8>> {
    if !is_safe_relative_file(path) {
        return Err(mlua::Error::external(format!(
            "moveset file path must be relative to the current mod folder: {}",
            path.display()
        )));
    }
    if is_current_mod_zip(lua)? {
        let zip_path = mod_root(lua)?;
        let zip_root = current_zip_root(lua, &zip_path)?;
        return read_zip_entry(&zip_path, &zip_entry_path(&zip_root, path))
            .map_err(mlua::Error::external);
    }
    let path = resolve_directory_mod_file(lua, path)?;
    fs::read(path).map_err(mlua::Error::external)
}

fn resolve_directory_mod_file(lua: &Lua, path: &Path) -> mlua::Result<PathBuf> {
    if !is_safe_relative_file(path) {
        return Err(mlua::Error::external(format!(
            "moveset file path must be relative to the current mod folder: {}",
            path.display()
        )));
    }
    Ok(mod_root(lua)?.join(path))
}

fn mod_root(lua: &Lua) -> mlua::Result<PathBuf> {
    let root = lua
        .globals()
        .get::<Option<String>>("__oppw4_mod_root")?
        .ok_or_else(|| mlua::Error::external("missing current Lua mod root"))?;
    Ok(PathBuf::from(root))
}

fn is_current_mod_zip(lua: &Lua) -> mlua::Result<bool> {
    Ok(lua
        .globals()
        .get::<Option<bool>>("__oppw4_mod_is_zip")?
        .unwrap_or(false))
}

fn current_zip_root(lua: &Lua, zip_path: &Path) -> mlua::Result<String> {
    let set = lua
        .globals()
        .get::<Option<String>>("__oppw4_mod_zip_root")?
        .unwrap_or_default();
    if !set.is_empty() {
        return Ok(set);
    }
    Ok(detect_zip_root(zip_path).unwrap_or_default())
}

/// The loader's rule: a top-level mod.toml, else exactly one nested `<folder>/mod.toml`.
fn detect_zip_root(zip_path: &Path) -> std::io::Result<String> {
    let file = fs::File::open(zip_path)?;
    let archive = zip::ZipArchive::new(file).map_err(zip_error)?;
    let mut nested = Vec::new();
    for name in archive.file_names() {
        if name == "mod.toml" {
            return Ok(String::new());
        }
        if name.ends_with("/mod.toml") && !name.contains("../") {
            nested.push(name);
        }
    }
    match nested.as_slice() {
        [only] => Ok(only[..only.len() - "mod.toml".len()].to_string()),
        _ => Ok(String::new()),
    }
}

fn is_zip_entry_missing(error: &mlua::Error) -> bool {
    let mlua::Error::ExternalError(inner) = error else {
        return false;
    };
    inner
        .downcast_ref::<std::io::Error>()
        .and_then(|io| io.get_ref())
        .and_then(|inner| inner.downcast_ref::<zip::result::ZipError>())
        .is_some_and(|zip| matches!(zip, zip::result::ZipError::FileNotFound))
}

fn read_zip_entry(path: &Path, entry_name: &str) -> std::io::Result<Vec<u8>> {
    let file = fs::File::open(path)?;
    let mut archive = zip::ZipArchive::new(file).map_err(zip_error)?;
    let mut entry = archive.by_name(entry_name).map_err(zip_error)?;
    let mut bytes = Vec::new();
    entry.read_to_end(&mut bytes)?;
    Ok(bytes)
}

fn zip_entry_path(root: &str, entry_name: &Path) -> String {
    let entry_name = entry_name.to_string_lossy().replace('\\', "/");
    if root.is_empty() {
        entry_name
    } else {
        format!("{root}{entry_name}")
    }
}

fn zip_error(error: zip::result::ZipError) -> std::io::Error {
    std::io::Error::other(error)
}

fn is_safe_relative_file(path: &Path) -> bool {
    !path.is_absolute()
        && path.components().all(|component| {
            matches!(
                component,
                std::path::Component::Normal(_) | std::path::Component::CurDir
            )
        })
        && path.file_name().is_some()
}

fn normalize(value: &str) -> String {
    value
        .chars()
        .flat_map(char::to_lowercase)
        .map(|ch| if ch.is_ascii_alphanumeric() { ch } else { '_' })
        .collect::<String>()
        .trim_matches('_')
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    const LEVEL_RECIPE: &str = r#"
[mod]
id = "levels"
name = "Levels"
creator = "test"

[[setting]]
name = "level"
label = "Enemy level"
default = 20
min = 1
max = 30

[[shared.stage_level]]
missions = [1]
level = { setting = "level" }
"#;

    fn settings_lua(test: &str) -> (Lua, PathBuf) {
        let lua = Lua::new();
        let root = std::env::temp_dir().join(format!("oppw4-settings-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        lua.globals().set("__oppw4_mod_root", root.to_string_lossy().to_string()).expect("root global");
        lua.globals().set("__oppw4_mod_is_zip", false).expect("zip global");
        (lua, root)
    }

    #[test]
    fn a_missing_settings_file_is_written_with_the_defaults() {
        let (lua, root) = settings_lua("missing");
        let mut recipe = Recipe::parse(LEVEL_RECIPE).expect("recipe");
        let lines = read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", &[], |_| None).expect("settings");
        let written = std::fs::read_to_string(root.join(SETTINGS_FILE)).expect("written");
        assert!(written.contains("\nlevel = 20\n"), "{written}");
        assert!(lines.iter().any(|line| line.starts_with("wrote ")), "{lines:?}");
        assert_eq!(recipe.settings["level"], 20);
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn an_existing_settings_file_is_read_and_kept() {
        let (lua, root) = settings_lua("existing");
        std::fs::write(root.join(SETTINGS_FILE), "level = 30\n").expect("write");
        let mut recipe = Recipe::parse(LEVEL_RECIPE).expect("recipe");
        read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", &[], |_| None).expect("settings");
        assert_eq!(recipe.settings["level"], 30);
        assert_eq!(std::fs::read_to_string(root.join(SETTINGS_FILE)).expect("kept"), "level = 30\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn launch_options_override_the_file_for_this_launch_only() {
        let (lua, root) = settings_lua("launch");
        std::fs::write(root.join(SETTINGS_FILE), "level = 30\n").expect("write");
        let mut recipe = Recipe::parse(LEVEL_RECIPE).expect("recipe");
        let args = vec!["-windowed".to_string(), "level=25".to_string()];
        let lines = read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", &args, |_| Some("5".into()))
            .expect("settings");
        assert_eq!(recipe.settings["level"], 25);
        assert!(lines.iter().any(|line| line == "level=25 from launch options (command line)"), "{lines:?}");
        assert_eq!(lines.last().map(String::as_str), Some("values level=25"));
        assert_eq!(std::fs::read_to_string(root.join(SETTINGS_FILE)).expect("kept"), "level = 30\n");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_bad_setting_keeps_its_default_and_the_edits() {
        let (lua, root) = settings_lua("bad");
        std::fs::write(root.join(SETTINGS_FILE), "level = 31\n").expect("write");
        let mut recipe = Recipe::parse(LEVEL_RECIPE).expect("recipe");
        let lines = read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", &[], |_| None).expect("settings");
        assert!(lines.iter().any(|line| line.contains("level = 31 is not a whole number from 1 to 30, using the default 20")), "{lines:?}");
        assert_eq!(recipe.settings["level"], 20);
        assert!(!recipe.changes_nothing());
        let _ = std::fs::remove_dir_all(&root);
    }

    const SWITCH_RECIPE: &str = r#"
[mod]
id = "levels"
name = "Levels"
creator = "test"

[[setting]]
name = "special_training"
default = false

[[shared.stage_level]]
missions = [1]
level = 5

[[shared.stage_level]]
missions = [204]
level = 9
when = { setting = "special_training" }
"#;

    fn switched_at_load(test: &str, file: Option<&str>, args: &[String]) -> (Recipe, Vec<String>) {
        let (lua, root) = settings_lua(test);
        if let Some(text) = file {
            std::fs::write(root.join(SETTINGS_FILE), text).expect("write");
        }
        let mut recipe = Recipe::parse(SWITCH_RECIPE).expect("recipe");
        read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", args, |_| None).expect("settings");
        let lines = recipe.switch_off();
        let _ = std::fs::remove_dir_all(&root);
        (recipe, lines)
    }

    #[test]
    fn when_switches_a_block_off_by_default_and_on_from_settings_or_launch_options() {
        let (recipe, lines) = switched_at_load("when-default", None, &[]);
        assert_eq!(recipe.shared.stage_level.len(), 1);
        assert_eq!(lines, vec!["shared.stage_level block switched off: when setting special_training is false".to_string()]);

        let (recipe, lines) = switched_at_load("when-file", Some("special_training = true\n"), &[]);
        assert_eq!(recipe.shared.stage_level.len(), 2);
        assert!(lines.is_empty(), "{lines:?}");

        let (recipe, lines) =
            switched_at_load("when-launch", Some("special_training = false\n"), &["special_training=true".to_string()]);
        assert_eq!(recipe.shared.stage_level.len(), 2);
        assert!(lines.is_empty(), "{lines:?}");
    }

    const COMPARE_RECIPE: &str = r#"
[mod]
id = "levels"
name = "Levels"
creator = "test"

[[setting]]
name = "level"
default = 20
min = 1
max = 30

[[setting]]
name = "special_training"
default = false

[[shared.stage_level]]
missions = [1]
level = 5

[[shared.stage_level]]
missions = [204]
level = 9
when = [{ setting = "level", above = 12 }, { setting = "special_training" }]
"#;

    #[test]
    fn a_list_when_with_a_comparison_switches_at_load_from_settings_and_launch_options() {
        let run = |test: &str, file: &str, args: &[String]| {
            let (lua, root) = settings_lua(test);
            std::fs::write(root.join(SETTINGS_FILE), file).expect("write");
            let mut recipe = Recipe::parse(COMPARE_RECIPE).expect("recipe");
            read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", args, |_| None).expect("settings");
            let lines = recipe.switch_off();
            let _ = std::fs::remove_dir_all(&root);
            (recipe.shared.stage_level.len(), lines)
        };
        let (count, lines) = run("compare-off", "special_training = true\nlevel = 12\n", &[]);
        assert_eq!(count, 1);
        assert_eq!(lines, vec!["shared.stage_level block switched off: when setting level = 12 is not above 12".to_string()]);
        let (count, lines) = run("compare-on", "special_training = true\nlevel = 13\n", &[]);
        assert_eq!((count, lines.len()), (2, 0), "{lines:?}");
        let (count, lines) = run("compare-launch", "special_training = true\nlevel = 5\n", &["levels.level=30".to_string()]);
        assert_eq!((count, lines.len()), (2, 0), "{lines:?}");
        let (count, _) = run("compare-bool", "level = 30\n", &[]);
        assert_eq!(count, 1);
    }

    const IS_RECIPE: &str = r#"
[mod]
id = "levels"
name = "Levels"
creator = "test"

[[setting]]
name = "level"
default = 20
min = 1
max = 30

[[setting]]
name = "toggle"
default = true

[[shared.stage_level]]
missions = [1]
difficulties = [2, 3]
level = { setting = "level" }
when = { setting = "level", above = 12 }

[[shared.stage_level]]
missions = [1]
difficulties = [2, 3]
level = { setting = "level" }
when = [{ setting = "toggle", is = false }, { setting = "level", at_most = 12 }]
"#;

    #[test]
    fn an_is_false_when_and_difficulties_load_from_settings_and_launch_options() {
        let run = |test: &str, file: &str, args: &[String]| {
            let (lua, root) = settings_lua(test);
            std::fs::write(root.join(SETTINGS_FILE), file).expect("write");
            let mut recipe = Recipe::parse(IS_RECIPE).expect("recipe");
            let read = read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", args, |_| None).expect("settings");
            let lines = recipe.switch_off();
            let _ = std::fs::remove_dir_all(&root);
            (recipe, read, lines)
        };
        let (recipe, _, lines) = run("is-default", "level = 10\n", &[]);
        assert_eq!(recipe.shared.stage_level.len(), 0);
        assert_eq!(lines.len(), 2, "{lines:?}");
        assert!(lines.contains(&"shared.stage_level block switched off: when setting toggle is true".to_string()), "{lines:?}");
        let (recipe, _, _) = run("is-false", "level = 10\ntoggle = false\n", &[]);
        assert_eq!(recipe.shared.stage_level.len(), 1);
        assert_eq!(recipe.shared.stage_level[0].difficulty_set().into_iter().collect::<Vec<_>>(), vec![2, 3]);
        let (recipe, _, _) = run("is-launch", "level = 10\n", &["levels.toggle=false".to_string()]);
        assert_eq!(recipe.shared.stage_level.len(), 1);
        let (recipe, _, _) = run("is-raise", "level = 13\ntoggle = false\n", &[]);
        assert_eq!(recipe.shared.stage_level.len(), 1);
        assert!(recipe.shared.stage_level[0].when.as_ref().unwrap().conditions()[0].above == Some(12));
        let (recipe, read, lines) = run("is-bad", "level = 10\ntoggle = 3\n", &[]);
        assert!(read.iter().any(|line| line.contains("toggle = 3 is not true/false, on/off or 1/0, using the default true")), "{read:?}");
        assert_eq!(recipe.settings["toggle"], 1);
        assert_eq!(recipe.shared.stage_level.len(), 0);
        assert!(lines.contains(&"shared.stage_level block switched off: when setting toggle is true".to_string()), "{lines:?}");
    }

    #[test]
    fn requiring_moveset_patcher_adds_replace_method() {
        let lua = Lua::new();
        lua_api::install_runtime(&lua).expect("runtime");
        let module = moveset_module(&lua, "moveset_patcher").expect("module");
        lua_api::register_module(&lua, "moveset_patcher", module).expect("register");

        let has_method: bool = lua
            .load(
                r#"
                require("moveset_patcher")
                local garp = character.find("garp")
                return garp.replace_movesets ~= nil
            "#,
            )
            .eval()
            .expect("eval");

        assert!(has_method);
    }

    fn run_descriptor(lua: &Lua, name: &'static &'static str) {
        let id = cstring_lossy(name);
        let module = module_descriptor(&id, name);
        let plugin_id = unsafe { std::ffi::CStr::from_ptr(module.plugin_id) };
        assert_eq!(plugin_id.to_str().unwrap(), *name);
        let module_name = unsafe { std::ffi::CStr::from_ptr(module.module_name) };
        assert_eq!(module_name.to_str().unwrap(), *name);
        let register = module.register.expect("register fn");
        let result = unsafe {
            register(
                module.module_context,
                (lua as *const Lua).cast_mut().cast(),
            )
        };
        assert_eq!(result, 0, "{name}");
    }

    #[test]
    fn module_registers_under_each_id() {
        assert_eq!(MODULE_IDS, ["oppw4_modkit", "moveset_patcher"]);
        for name in &MODULE_IDS {
            let lua = Lua::new();
            lua_api::install_runtime(&lua).expect("runtime");
            run_descriptor(&lua, name);
            let (id, has_method): (String, bool) = lua
                .load(format!(
                    r#"
                    local mp = require("{name}")
                    return mp.id, character.find("garp").replace_movesets ~= nil
                "#
                ))
                .eval()
                .expect("eval");
            assert_eq!(id, *name);
            assert!(has_method, "{name}");
        }
    }

    #[test]
    fn a_mod_naming_only_oppw4_modkit_gets_the_skin_methods() {
        let lua = Lua::new();
        lua_api::install_runtime(&lua).expect("runtime");
        run_descriptor(&lua, &PLUGIN_ID);
        let has_methods: bool = lua
            .load(
                r#"
                require("oppw4_modkit")
                local law = character.find("law")
                law:replace_costume(3, "my_model.g1m")
                law:replace_portrait(2, "portrait.g1t")
                return law.replace_costume ~= nil and law.replace_portrait ~= nil
            "#,
            )
            .eval()
            .expect("eval");
        assert!(has_methods);
    }

    #[test]
    fn two_ids_load_in_one_state() {
        let lua = Lua::new();
        lua_api::install_runtime(&lua).expect("runtime");
        for name in &MODULE_IDS {
            run_descriptor(&lua, name);
        }
        let has_method: bool = lua
            .load(
                r#"
                local a = require("oppw4_modkit")
                local b = require("moveset_patcher")
                return a.patch ~= nil and b.patch ~= nil
                    and character.find("garp").replace_movesets ~= nil
            "#,
            )
            .eval()
            .expect("eval");
        assert!(has_method);
    }

    #[test]
    fn readable_section_payload_builds_definition() {
        let lua = Lua::new();
        let definition = lua
            .load(
                r#"
                return {
                    entry = 247,
                    section_count = 2,
                    sections = {
                        { index = 0, record_size = 16, records = {
                            { 1, 2, 3, 4 },
                        }},
                        { index = 1, words = { 5, 6 } },
                    },
                }
            "#,
            )
            .eval::<Table>()
            .expect("table");

        let moveset = moveset_definition(&lua, definition).expect("definition");

        assert_eq!(
            moveset.get::<u16>("source_entry").expect("source_entry"),
            247
        );
        let payload = moveset.get::<mlua::String>("payload").expect("payload");
        assert!(!payload.as_bytes().is_empty());
    }

    #[test]
    fn moveset_file_loads_readable_lua_table() {
        let lua = Lua::new();
        let root =
            std::env::temp_dir().join(format!("oppw4-moveset-readable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        std::fs::write(
            root.join("moveset.lua"),
            r#"
            return {
              entry = 247,
              section_count = 1,
              sections = {
                { index = 0, record_size = 16, records = {
                  { 1, 2, 3, 4 },
                }},
              },
            }
            "#,
        )
        .expect("write");
        lua.globals()
            .set("__oppw4_mod_root", root.to_string_lossy().to_string())
            .expect("root global");
        lua.globals()
            .set("__oppw4_mod_is_zip", false)
            .expect("zip global");

        let moveset = moveset_file(&lua, "moveset.lua".to_string()).expect("moveset file");

        assert_eq!(
            moveset.get::<u16>("source_entry").expect("source_entry"),
            247
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    fn zip_settings_lua(test: &str, entries: &[(&str, &str)], zip_root: Option<&str>) -> (Lua, PathBuf) {
        let lua = Lua::new();
        let root = std::env::temp_dir().join(format!("oppw4-zip-root-{test}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        let zip_path = root.join("mod.zip");
        write_zip(&zip_path, entries);
        lua.globals().set("__oppw4_mod_root", zip_path.to_string_lossy().to_string()).expect("root global");
        lua.globals().set("__oppw4_mod_is_zip", true).expect("zip global");
        if let Some(zip_root) = zip_root {
            lua.globals().set("__oppw4_mod_zip_root", zip_root).expect("zip root global");
        }
        (lua, root)
    }

    #[test]
    fn nested_zip_without_zip_root_global_reads_the_nested_folder() {
        let (lua, root) = zip_settings_lua(
            "nested",
            &[
                ("README.txt", "readme"),
                ("mymod/mod.toml", "id = \"mymod\""),
                ("mymod/edits.toml", "nested edits"),
                ("mymod/settings.toml", "level = 27\n"),
            ],
            None,
        );
        let mut recipe = Recipe::parse(LEVEL_RECIPE).expect("recipe");
        read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", &[], |_| None).expect("settings");
        assert_eq!(recipe.settings["level"], 27);
        assert_eq!(read_mod_bytes(&lua, Path::new("edits.toml")).expect("edits"), b"nested edits");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn flat_zip_without_zip_root_global_reads_the_top_level() {
        let (lua, root) = zip_settings_lua(
            "flat",
            &[("mod.toml", "id = \"flat\""), ("edits.toml", "flat edits"), ("settings.toml", "level = 12\n")],
            None,
        );
        let mut recipe = Recipe::parse(LEVEL_RECIPE).expect("recipe");
        read_settings(&lua, &mut recipe, Path::new("edits.toml"), "levels", &[], |_| None).expect("settings");
        assert_eq!(recipe.settings["level"], 12);
        assert_eq!(read_mod_bytes(&lua, Path::new("edits.toml")).expect("edits"), b"flat edits");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn a_set_zip_root_global_wins_over_the_detected_root() {
        let (lua, root) = zip_settings_lua(
            "explicit",
            &[
                ("mymod/mod.toml", "id = \"mymod\""),
                ("mymod/edits.toml", "detected edits"),
                ("other/edits.toml", "explicit edits"),
            ],
            Some("other/"),
        );
        assert_eq!(read_mod_bytes(&lua, Path::new("edits.toml")).expect("edits"), b"explicit edits");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn two_nested_manifests_fall_back_to_the_top_level() {
        let (lua, root) = zip_settings_lua(
            "ambiguous",
            &[
                ("a/mod.toml", "id = \"a\""),
                ("a/edits.toml", "a edits"),
                ("b/mod.toml", "id = \"b\""),
                ("edits.toml", "top edits"),
            ],
            None,
        );
        assert_eq!(read_mod_bytes(&lua, Path::new("edits.toml")).expect("edits"), b"top edits");
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn moveset_file_loads_nested_zip_payload() {
        let lua = Lua::new();
        let root =
            std::env::temp_dir().join(format!("oppw4-moveset-zip-readable-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).expect("root");
        let zip_path = root.join("okiku_moveset.zip");
        write_zip(
            &zip_path,
            &[
                (
                    "okiku_moveset/mod.lua",
                    r#"local moveset_patcher = require("moveset_patcher")"#,
                ),
                (
                    "okiku_moveset/moveset.lua",
                    r#"
                    return {
                      entry = 231,
                      section_count = 1,
                      sections = {
                        { index = 0, record_size = 16, records = {
                          { 1, 2, 3, 4 },
                        }},
                      },
                    }
                    "#,
                ),
            ],
        );
        lua.globals()
            .set("__oppw4_mod_root", zip_path.to_string_lossy().to_string())
            .expect("root global");
        lua.globals()
            .set("__oppw4_mod_zip_root", "okiku_moveset/")
            .expect("zip root global");
        lua.globals()
            .set("__oppw4_mod_is_zip", true)
            .expect("zip global");

        let moveset = moveset_file(&lua, "moveset.lua".to_string()).expect("moveset file");

        assert_eq!(
            moveset.get::<u16>("source_entry").expect("source_entry"),
            231
        );
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn moveset_file_loads_dumped_entry_when_available() {
        let path = std::env::var_os("OPPW4_MOVESET_DUMP_TEST")
            .map(PathBuf::from)
            .unwrap_or_else(|| {
                PathBuf::from(
                    r"D:\SteamLibrary\steamapps\common\OPPW4\mods\moveset_probe\entry_0069.lua",
                )
            });
        if !path.is_file() {
            return;
        }

        let lua = Lua::new();
        let root = path.parent().expect("dump parent");
        lua.globals()
            .set("__oppw4_mod_root", root.to_string_lossy().to_string())
            .expect("root global");
        lua.globals()
            .set("__oppw4_mod_is_zip", false)
            .expect("zip global");

        let moveset = moveset_file(
            &lua,
            path.file_name()
                .expect("dump filename")
                .to_string_lossy()
                .to_string(),
        )
        .expect("dumped moveset file");

        assert_eq!(
            moveset.get::<u16>("source_entry").expect("source_entry"),
            69
        );
        let payload = moveset.get::<mlua::String>("payload").expect("payload");
        assert!(!payload.as_bytes().is_empty());
    }

    #[test]
    fn replace_movesets_targets_character_entry_before_source_entry() {
        crate::state::initialize(
            PathBuf::from(r"C:\missing-game-root"),
            PathBuf::from(r"C:\missing-mods-root"),
        )
        .ok();

        let lua = Lua::new();
        let character = lua
            .load(
                r#"
                return {
                    canonical = "garp",
                    moveset_linkdata_entry = 247,
                }
                "#,
            )
            .eval::<Table>()
            .expect("character");
        let moveset = lua.create_table().expect("moveset");
        moveset.set("source_entry", 69u16).expect("source entry");
        moveset
            .set(
                "payload",
                lua.create_string([1u8, 2, 3, 4]).expect("payload"),
            )
            .expect("payload");

        replace_movesets(&lua, (character, moveset)).expect("replace");

        let edits = crate::state::with_mut(|state| state.edit_count()).unwrap_or(0);
        assert!(edits >= 1);
    }

    fn write_zip(path: &Path, entries: &[(&str, &str)]) {
        let file = std::fs::File::create(path).expect("zip file");
        let mut writer = zip::ZipWriter::new(file);
        let options = zip::write::SimpleFileOptions::default();
        for (name, text) in entries {
            writer.start_file(*name, options).expect("zip entry");
            std::io::Write::write_all(&mut writer, text.as_bytes()).expect("zip write");
        }
        writer.finish().expect("finish zip");
    }
}
