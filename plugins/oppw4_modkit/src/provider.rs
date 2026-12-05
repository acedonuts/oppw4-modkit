use std::{
    ffi::{c_char, c_void, CStr},
    path::Path,
};

use plugin_sdk::{cstring_lossy, HostApi, Oppw4FileProvider, PluginError};

use crate::{constants::*, log, state};

pub(crate) fn register(host: HostApi<'_>) -> i32 {
    let plugin_id = cstring_lossy(PLUGIN_ID);
    let provider = Oppw4FileProvider {
        plugin_id: plugin_id.as_ptr(),
        provider_context: std::ptr::null_mut(),
        open_path: Some(provider_open_path),
        read: Some(provider_read),
        close: Some(provider_close),
        size: Some(provider_size),
        file_time: None,
        seek: Some(provider_seek),
        patch_read: None,
    };
    let result = match host.files().register_provider(&provider) {
        Ok(()) => 0,
        Err(PluginError::HostCallFailed { code, .. }) => code,
        Err(_) => -1,
    };
    log::write(
        host,
        format!("moveset_patcher file provider result={result}"),
    );
    result
}

pub(crate) unsafe extern "system" fn provider_open_path(
    _context: *mut c_void,
    path_utf8: *const c_char,
    out_handle: *mut u64,
) -> i32 {
    if path_utf8.is_null() || out_handle.is_null() {
        return -1;
    }
    let path = CStr::from_ptr(path_utf8).to_string_lossy();
    if !is_linkdata_a_path(&path) {
        return 0;
    }
    match state::with_mut(|state| state.open()) {
        Some(Ok(Some(handle))) => {
            log::write_global(format!(
                "moveset_patcher virtual LINKDATA_A opened path={path} handle={handle}"
            ));
            *out_handle = handle;
            1
        }
        Some(Ok(None)) => {
            log::write_global(format!(
                "moveset_patcher LINKDATA_A pass-through no patches path={path}"
            ));
            0
        }
        Some(Err(error)) => {
            log::write_global(format!(
                "moveset_patcher LINKDATA_A virtual open failed path={path} error={error}"
            ));
            0
        }
        None => 0,
    }
}

pub(crate) unsafe extern "system" fn provider_read(
    _context: *mut c_void,
    handle: u64,
    buffer: *mut u8,
    bytes_to_read: u32,
    requested_offset: i64,
    out_bytes_read: *mut u32,
) -> i32 {
    state::with_mut(|state| {
        state.read(
            handle,
            buffer,
            bytes_to_read,
            requested_offset,
            out_bytes_read,
        )
    })
    .unwrap_or(0)
}

pub(crate) unsafe extern "system" fn provider_close(_context: *mut c_void, handle: u64) -> i32 {
    state::with_mut(|state| state.close(handle)).unwrap_or(0)
}

pub(crate) unsafe extern "system" fn provider_size(
    _context: *mut c_void,
    _handle: u64,
    out_size: *mut u64,
) -> i32 {
    if out_size.is_null() {
        return -1;
    }
    state::with_mut(|state| state.size(out_size)).unwrap_or(0)
}

pub(crate) unsafe extern "system" fn provider_seek(
    _context: *mut c_void,
    handle: u64,
    distance: i64,
    move_method: u32,
    out_position: *mut u64,
) -> i32 {
    state::with_mut(|state| state.seek(handle, distance, move_method, out_position)).unwrap_or(0)
}

fn is_linkdata_a_path(path: &str) -> bool {
    Path::new(path)
        .file_name()
        .and_then(|name| name.to_str())
        .is_some_and(|name| name.eq_ignore_ascii_case(LINKDATA_A_NAME))
}

#[cfg(test)]
mod tests {
    use std::{env, ffi::CString, fs};

    use oppw4_modkit::container::{LinkData, LINKDATA_MAGIC};

    use super::*;
    use crate::skin::{
        ffi as skin,
        patching::{ReplacementMode, ReplacementSource, VirtualReplacement},
    };

    fn archive(payloads: &[&[u8]]) -> Vec<u8> {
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
        bytes
    }

    type ReadFn =
        unsafe extern "system" fn(*mut std::ffi::c_void, u64, *mut u8, u32, i64, *mut u32) -> i32;

    unsafe fn read_at(read_fn: ReadFn, handle: u64, offset: i64, len: u32) -> Vec<u8> {
        let mut bytes = vec![0u8; len as usize];
        let mut read = 0u32;
        assert_eq!(
            read_fn(
                std::ptr::null_mut(),
                handle,
                bytes.as_mut_ptr(),
                len,
                offset,
                &mut read
            ),
            1,
            "handle={handle:#x}"
        );
        bytes.truncate(read as usize);
        bytes
    }

    #[test]
    fn moveset_and_skin_providers_interleaved_read_their_own_bytes() {
        let root = env::temp_dir().join(format!("oppw4_modkit_interleave_{}", std::process::id()));
        let cmn = root.join("game").join("LINKDATA").join("CMN");
        fs::create_dir_all(&cmn).unwrap();
        fs::create_dir_all(root.join("mods")).unwrap();
        let big: Vec<u8> = (0..0x90000u32).map(|i| (i * 7) as u8).collect();
        let mut payloads: Vec<&[u8]> = vec![b"zero", b"vanilla", &big];
        payloads.resize(248, b"filler");
        fs::write(cmn.join(LINKDATA_A_NAME), archive(&payloads)).unwrap();
        state::initialize(root.join("game"), root.join("mods")).ok();
        state::with_mut(|state| {
            state.set_base_path(cmn.join(LINKDATA_A_NAME));
            state.set_entry_patch(1, b"patched".to_vec(), "test")
        })
        .unwrap();
        let files: Vec<(String, Vec<u8>)> = [
            ("0xf9a6d8eb.g1e", 0x5da0usize, 1u8),
            ("0xd32c1e04.g1e", 0xa480, 2),
            ("0x2ff0acf8.ktid", 0x300, 3),
            ("0x87140aff.ktid", 0x340, 4),
        ]
        .iter()
        .map(|(name, len, seed)| {
            (
                name.to_string(),
                (0..*len)
                    .map(|i| (i as u8).wrapping_mul(*seed).wrapping_add(*seed))
                    .collect(),
            )
        })
        .collect();
        let replacements = files
            .iter()
            .enumerate()
            .map(|(index, (name, bytes))| {
                let asset = root.join(name);
                fs::write(&asset, bytes).unwrap();
                VirtualReplacement {
                    archive_name: "RRPreview".to_string(),
                    file_name: name.clone(),
                    source: ReplacementSource::File(asset),
                    mode: ReplacementMode::Virtual,
                    mod_size: None,
                    hash: 0x1000 + index as u32,
                    rdb_block_offset: 0,
                    original_data_offset: 0,
                    original_bin_offset: None,
                    original_bin_size: None,
                    virtual_bin_offset: None,
                    rdb_tail_offset: None,
                    original_tail: None,
                    virtual_prefix: None,
                    template_block: None,
                }
            })
            .collect();
        assert!(skin::install_replacements(replacements));
        unsafe {
            let context = std::ptr::null_mut();
            let path = CString::new("S:/game/LINKDATA/CMN/LINKDATA_A.BIN").unwrap();
            let mut linkdata = 0u64;
            assert_eq!(provider_open_path(context, path.as_ptr(), &mut linkdata), 1);
            let mut size = 0u64;
            assert_eq!(provider_size(context, linkdata, &mut size), 1);
            let mut whole = vec![0u8; size as usize];
            let mut read = 0u32;
            assert_eq!(
                provider_read(
                    context,
                    linkdata,
                    whole.as_mut_ptr(),
                    size as u32,
                    0,
                    &mut read
                ),
                1
            );
            assert_eq!(
                LinkData::from_bytes(whole.clone())
                    .unwrap()
                    .entry(1)
                    .unwrap(),
                b"patched"
            );
            let mut handles = Vec::new();
            for (step, (name, bytes)) in files.iter().enumerate() {
                let path = CString::new(format!("S:/game/RRPreview/{name}")).unwrap();
                let mut handle = 0u64;
                assert_eq!(
                    provider_open_path(context, path.as_ptr(), &mut handle),
                    0,
                    "{name}"
                );
                assert_eq!(
                    skin::provider_open_path(context, path.as_ptr(), &mut handle),
                    1,
                    "{name}"
                );
                let offset = ((step * 0x40000) % whole.len()) as i64;
                assert_eq!(
                    read_at(provider_read, linkdata, offset, 0x40000),
                    whole[offset as usize..(offset as usize + 0x40000).min(whole.len())]
                );
                let mut file_size = 0u64;
                assert_eq!(skin::provider_size(context, handle, &mut file_size), 1);
                assert_eq!(file_size as usize, bytes.len(), "{name}");
                assert_eq!(
                    read_at(skin::provider_read, handle, 0, 0x40000),
                    *bytes,
                    "{name}"
                );
                assert_eq!(
                    read_at(provider_read, linkdata, 0, 0x80000),
                    whole[..0x80000.min(whole.len())]
                );
                assert_eq!(
                    read_at(skin::provider_read, handle, 0x10, 0x80000),
                    bytes[0x10..],
                    "{name}"
                );
                handles.push(handle);
            }
            for ((name, bytes), handle) in files.iter().zip(&handles) {
                let mut position = 0u64;
                assert_eq!(
                    skin::provider_seek(context, *handle, 0, 0, &mut position),
                    1,
                    "{name}"
                );
                assert_eq!(
                    read_at(skin::provider_read, *handle, -1, 0x80000),
                    *bytes,
                    "{name}"
                );
                assert_eq!(skin::provider_close(context, *handle), 1, "{name}");
            }
            assert_eq!(
                read_at(provider_read, linkdata, 0, 0x40000),
                whole[..0x40000.min(whole.len())]
            );
            assert_eq!(provider_close(context, linkdata), 1);
        }
    }
}
