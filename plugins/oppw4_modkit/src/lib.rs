use plugin_sdk::{plugin_abi_from_raw, HostApi, Oppw4PluginApi};

mod constants;
mod costumes;
mod crash;
mod effect_bounds;
mod entry_trigger;
mod hex;
mod linkdata;
mod log;
mod lua;
mod parts_toggle;
mod payload;
mod provider;
mod skin;
mod state;
mod swapwalk;

#[no_mangle]
pub unsafe extern "system" fn oppw4_plugin_init(api: *const Oppw4PluginApi) -> i32 {
    let api = match plugin_abi_from_raw(api) {
        Ok(api) => api,
        Err(error) => return error.code(),
    };
    let host = HostApi::from(api);
    let moveset = match initialize(host) {
        Ok(()) => 0,
        Err(error) => {
            log::write(host, format!("oppw4_modkit init failed: {error}"));
            -1
        }
    };
    let skin = skin::initialize(host.abi());
    if moveset != 0 {
        moveset
    } else {
        skin.min(0)
    }
}

fn initialize(host: HostApi<'_>) -> Result<(), String> {
    log::init(host);
    let game_root = host
        .paths()
        .game_root()
        .ok_or_else(|| "missing game root".to_string())?;
    let mods_root = host
        .paths()
        .mods_root()
        .ok_or_else(|| "missing mods root".to_string())?;
    state::initialize(game_root, mods_root.clone())?;
    let edits = state::with_mut(|state| state.edit_count()).unwrap_or(0);
    log::write(
        host,
        format!("oppw4_modkit initialized legacy_entry_patches={edits}"),
    );
    provider::register(host);
    crash::install(host);
    costumes::install(host);
    swapwalk::install(host);
    parts_toggle::install(host, &mods_root);
    lua::register(host);
    entry_trigger::install(host);
    Ok(())
}

#[cfg(test)]
mod tests {
    use std::{
        ffi::{c_void, CStr},
        sync::Mutex,
    };

    use mlua::Lua;
    use plugin_sdk::{null_api, HostApi, Oppw4LuaModule, Oppw4LuaRegisterFn};

    use super::{lua, skin};

    struct Registered {
        plugin_id: String,
        module_name: String,
        context: usize,
        register: Oppw4LuaRegisterFn,
    }

    static REGISTERED: Mutex<Vec<Registered>> = Mutex::new(Vec::new());

    unsafe extern "system" fn capture(_host: *mut c_void, module: *const Oppw4LuaModule) -> i32 {
        let module = &*module;
        REGISTERED.lock().unwrap().push(Registered {
            plugin_id: CStr::from_ptr(module.plugin_id).to_str().unwrap().to_string(),
            module_name: CStr::from_ptr(module.module_name).to_str().unwrap().to_string(),
            context: module.module_context as usize,
            register: module.register.unwrap(),
        });
        0
    }

    #[test]
    fn plugin_registers_a_module_under_each_id() {
        let mut api = null_api();
        api.register_lua_module = Some(capture);
        lua::register(HostApi::from(&api));
        skin::lua::register(&api);

        let registered = REGISTERED.lock().unwrap();
        let ids: Vec<&str> = registered.iter().map(|m| m.plugin_id.as_str()).collect();
        assert_eq!(ids, ["oppw4_modkit", "moveset_patcher", "skin_patcher"]);
        for module in registered.iter() {
            assert_eq!(module.module_name, module.plugin_id);
            let lua = Lua::new();
            lua_api::install_runtime(&lua).expect("runtime");
            let result = unsafe {
                (module.register)(
                    module.context as *mut c_void,
                    (&lua as *const Lua).cast_mut().cast(),
                )
            };
            assert_eq!(result, 0, "{}", module.plugin_id);
            let id: String = lua
                .load(format!("return require(\"{}\").id", module.module_name))
                .eval()
                .expect("require");
            assert_eq!(id, module.plugin_id);
        }
    }
}
