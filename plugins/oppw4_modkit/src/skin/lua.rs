use std::ffi::c_void;

use mlua::{Function, Lua, Table};
use plugin_sdk::{cstring_lossy, Oppw4LuaModule, Oppw4PluginApi};

use crate::skin::log;

pub fn register(api: &Oppw4PluginApi) {
    let plugin_id = cstring_lossy("skin_patcher");
    let module_name = cstring_lossy("skin_patcher");
    let module = Oppw4LuaModule {
        plugin_id: plugin_id.as_ptr(),
        module_name: module_name.as_ptr(),
        module_context: std::ptr::null_mut(),
        register: Some(register_skin_patcher_module),
    };
    let result = super::register_lua_module(api, &module);
    if result != 0 {
        log::write_line(format!(
            "oppw4_modkit skin lua module register failed result={result}"
        ));
    }
}

unsafe extern "system" fn register_skin_patcher_module(
    _context: *mut c_void,
    lua: *mut c_void,
) -> i32 {
    let Some(lua) = lua.cast::<Lua>().as_ref() else {
        return -1;
    };
    match skin_patcher_module(lua)
        .and_then(|table| lua_api::register_module(lua, "skin_patcher", table))
    {
        Ok(()) => 0,
        Err(error) => {
            log::write_line(format!("oppw4_modkit skin lua module failed: {error}"));
            -2
        }
    }
}

fn skin_patcher_module(lua: &Lua) -> mlua::Result<Table> {
    let table = lua.create_table()?;
    table.set("id", "skin_patcher")?;
    table.set(
        "__oppw4_on_import",
        lua.create_function(|lua, ()| add_character_methods(lua, "skin_patcher"))?,
    )?;
    Ok(table)
}

/// Adds replace_costume and replace_portrait to characters, registered under `owner`.
pub(crate) fn add_character_methods(lua: &Lua, owner: &str) -> mlua::Result<()> {
    let register: Function = lua.globals().get("__oppw4_register_character_method")?;
    register.call::<()>((
        owner,
        "replace_costume",
        lua.create_function(replace_costume)?,
    ))?;
    register.call::<()>((
        owner,
        "replace_portrait",
        lua.create_function(replace_portrait)?,
    ))
}

fn replace_costume(_: &Lua, (character, slot, model): (Table, u16, String)) -> mlua::Result<()> {
    if slot == 0 {
        return Err(mlua::Error::external(
            "replace_costume slot is 1-based; use 1 for the first costume",
        ));
    }
    let name = character_name(&character)?;
    let model_id = character.get::<u16>("model_id").ok();
    log::write_line(format!(
        "lua oppw4_modkit replace_costume character={name} model_id={model_id:?} slot={slot} model={model}"
    ));
    Ok(())
}

fn replace_portrait(
    _: &Lua,
    (character, slot, portrait): (Table, u16, String),
) -> mlua::Result<()> {
    if slot == 0 {
        return Err(mlua::Error::external(
            "replace_portrait slot is 1-based; use 1 for the first portrait",
        ));
    }
    let name = character_name(&character)?;
    let model_id = character.get::<u16>("model_id").ok();
    log::write_line(format!(
        "lua oppw4_modkit replace_portrait character={name} model_id={model_id:?} slot={slot} portrait={portrait}"
    ));
    Ok(())
}

fn character_name(character: &Table) -> mlua::Result<String> {
    character
        .get::<Option<String>>("canonical")?
        .or_else(|| character.get::<Option<String>>("name").ok().flatten())
        .ok_or_else(|| mlua::Error::external("oppw4_modkit skin method called without a character"))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn requiring_skin_patcher_adds_character_methods() {
        let lua = Lua::new();
        lua_api::install_runtime(&lua).expect("runtime");
        let module = skin_patcher_module(&lua).expect("module");
        lua_api::register_module(&lua, "skin_patcher", module).expect("register");

        let ok: bool = lua
            .load(
                r#"
                require("skin_patcher")
                local law = character.find("law")
                law:replace_costume(3, "my_model.g1m")
                law:replace_portrait(2, "portrait.g1t")
                return law.replace_costume ~= nil and law.replace_portrait ~= nil
            "#,
            )
            .eval()
            .expect("eval");

        assert!(ok);
    }
}
