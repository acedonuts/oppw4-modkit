use plugin_sdk::{Oppw4FileProvider, Oppw4LuaModule, Oppw4PluginApi};

pub(crate) mod ffi;
mod log;
pub(crate) mod lua;
mod mods;
pub(crate) mod patching;
mod rdb_tracker;
mod runtime;

pub(crate) const LEGACY_NAME_HASH_CATALOG_ZIP: &[u8] =
    include_bytes!("../../../../resources/name_hash_catalog.zip");

pub(crate) fn initialize(api: &Oppw4PluginApi) -> i32 {
    log::initialize(api);
    log::write_line(format!(
        "skin_patcher plugin initialized legacy_hash_catalog_zip_bytes={}",
        LEGACY_NAME_HASH_CATALOG_ZIP.len()
    ));
    lua::register(api);
    runtime::initialize(api)
}

fn register_lua_module(api: &Oppw4PluginApi, module: &Oppw4LuaModule) -> i32 {
    let Some(register) = api.register_lua_module else {
        return -1;
    };
    unsafe { register(api.host_context, module) }
}

fn register_file_provider(api: &Oppw4PluginApi, provider: &Oppw4FileProvider) -> i32 {
    let Some(register) = api.register_file_provider else {
        return -1;
    };
    unsafe { register(api.host_context, provider) }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn embeds_legacy_name_hash_catalog() {
        assert!(LEGACY_NAME_HASH_CATALOG_ZIP.len() > 0x1000);
        assert_eq!(&LEGACY_NAME_HASH_CATALOG_ZIP[..2], b"PK");
    }
}
