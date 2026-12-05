//! Builds the served LINKDATA at OPPW4.exe's entry point, so effect_bounds patches before the game's system init.
//!
//! The loader runs every plugin init and every ready Lua mod inside DINPUT8.dll's DllMain, which the exe imports
//! statically, so the entry point is the first moment all mods have queued their edits and no game code has run.
//! A rel32 jump at the entry goes to a cave that calls `at_entry`; `at_entry` puts the entry bytes back and the cave
//! returns to the entry.

use std::{ptr, sync::OnceLock};

use plugin_sdk::HostApi;

use crate::{costumes::allocate_near, log, state};

pub(crate) const ENTRY_BYTES: [u8; 5] = [0x48, 0x83, 0xec, 0x28, 0xe8];

static ENTRY: OnceLock<usize> = OnceLock::new();

unsafe extern "system" fn at_entry() {
    let Some(host) = log::host() else {
        return;
    };
    if let Some(&entry) = ENTRY.get() {
        if let Err(error) = host.memory().write(entry, &ENTRY_BYTES) {
            log::write_global(format!("effect bounds: entry restore failed: {error}"));
        }
    }
    match state::with_mut(|state| state.prepare()) {
        Some(Ok(true)) => {}
        Some(Ok(false)) => log::write_global("effect bounds: entry reached, no LINKDATA edits queued"),
        Some(Err(error)) => log::write_global(format!("effect bounds: entry build failed: {error}")),
        None => log::write_global("effect bounds: entry reached, provider state missing"),
    }
}

pub(crate) fn install(host: HostApi<'_>) {
    let message = match try_install(host) {
        Ok(entry) => format!("effect bounds: entry trigger installed at 0x{entry:x}"),
        Err(reason) => format!("effect bounds: entry trigger skipped reason={reason}; patching waits for the first LINKDATA open"),
    };
    log::write(host, message);
}

fn read_u32(host: HostApi<'_>, address: usize) -> Result<u32, String> {
    let mut raw = [0u8; 4];
    host.memory().read(address, &mut raw).map_err(|error| format!("read at 0x{address:x} failed: {error}"))?;
    Ok(u32::from_le_bytes(raw))
}

fn try_install(host: HostApi<'_>) -> Result<usize, String> {
    let base = host.memory().module_base().map_err(|error| format!("module base unavailable: {error}"))?;
    let pe = base + read_u32(host, base + 0x3c)? as usize;
    let entry = base + read_u32(host, pe + 0x28)? as usize;
    let mut bytes = [0u8; ENTRY_BYTES.len()];
    host.memory().read(entry, &mut bytes).map_err(|error| format!("entry read failed: {error}"))?;
    if bytes != ENTRY_BYTES {
        return Err(format!("entry bytes differ at 0x{entry:x}"));
    }
    let cave = unsafe { allocate_near(entry, 0x1000) }.ok_or_else(|| "no cave within 2 GiB of the entry".to_string())?;
    let code = cave_code(cave, entry, at_entry as *const () as usize)?;
    unsafe { ptr::copy_nonoverlapping(code.as_ptr(), cave as *mut u8, code.len()) };
    ENTRY.set(entry).map_err(|_| "entry trigger already installed".to_string())?;
    let mut patch = [0u8; ENTRY_BYTES.len()];
    asm::write_rel32_jump(&mut patch, entry, 5, cave)?;
    host.memory().write(entry, &patch).map_err(|error| format!("entry write failed: {error}"))?;
    Ok(entry)
}

pub(crate) fn cave_code(cave: usize, entry: usize, detour: usize) -> Result<Vec<u8>, String> {
    let mut code = vec![0x51, 0x52, 0x48, 0x83, 0xec, 0x28, 0x48, 0xb8];
    code.extend_from_slice(&(detour as u64).to_le_bytes());
    code.extend_from_slice(&[0xff, 0xd0, 0x48, 0x83, 0xc4, 0x28, 0x5a, 0x59]);
    let back = asm::emit_jmp(&mut code);
    asm::patch_rel32_vec(&mut code, cave, back, entry)?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_cave_keeps_rcx_rdx_and_alignment_and_returns_to_the_entry() {
        let cave = 0x1_3fff_0000usize;
        let entry = 0x1_410d_8ed8usize;
        let code = cave_code(cave, entry, 0x1122_3344_5566_7788).unwrap();
        assert_eq!(&code[..8], &[0x51, 0x52, 0x48, 0x83, 0xec, 0x28, 0x48, 0xb8]);
        assert_eq!(u64::from_le_bytes(code[8..16].try_into().unwrap()), 0x1122_3344_5566_7788);
        assert_eq!(&code[16..24], &[0xff, 0xd0, 0x48, 0x83, 0xc4, 0x28, 0x5a, 0x59]);
        assert_eq!(code[24], 0xe9);
        let rel = i32::from_le_bytes(code[25..29].try_into().unwrap()) as isize;
        assert_eq!((cave + 29) as isize + rel, entry as isize);
        assert_eq!(code.len(), 29);
    }

    #[test]
    fn the_entry_bytes_match_the_vanilla_exe() {
        let Some(path) = std::env::var_os("OPPW4_EXE") else {
            eprintln!("the_entry_bytes_match_the_vanilla_exe: skipped, set OPPW4_EXE to run it");
            return;
        };
        let exe = std::fs::read(path).unwrap();
        let u32_at = |at: usize| u32::from_le_bytes(exe[at..at + 4].try_into().unwrap()) as usize;
        let pe = u32_at(0x3c);
        let entry_rva = u32_at(pe + 0x28);
        assert_eq!(entry_rva, 0x10d8ed8);
        let sections = u16::from_le_bytes(exe[pe + 6..pe + 8].try_into().unwrap()) as usize;
        let table = pe + 0x18 + u16::from_le_bytes(exe[pe + 0x14..pe + 0x16].try_into().unwrap()) as usize;
        let at = (0..sections)
            .find_map(|i| {
                let h = table + i * 0x28;
                let (size, va, raw) = (u32_at(h + 8), u32_at(h + 12), u32_at(h + 20));
                (entry_rva >= va && entry_rva < va + size).then(|| raw + entry_rva - va)
            })
            .unwrap();
        assert_eq!(&exe[at..at + 5], &ENTRY_BYTES);
    }
}
