//! The costume slot grant.

use std::{ffi::c_void, ptr, sync::Mutex};

use plugin_sdk::HostApi;

use crate::{
    constants::{GRANT_SITE_BYTES, GRANT_SITE_RVA},
    log,
};

const SLOT_BYTES_AT: usize = 0x160;
const SLOT_COUNT: usize = 16;

static GRANTS: Mutex<Vec<(u16, usize)>> = Mutex::new(Vec::new());

pub(crate) fn set_grants(grants: Vec<(u16, usize)>) {
    if let Ok(mut current) = GRANTS.lock() {
        *current = grants;
    }
}

/// The slot byte the check should see.
pub(crate) unsafe fn granted_byte(
    block: *mut u8,
    category: u16,
    slot: usize,
    byte: u8,
    grants: &[(u16, usize)],
) -> u8 {
    if slot >= SLOT_COUNT || !grants.contains(&(category, slot)) {
        return byte;
    }
    *block.add(SLOT_BYTES_AT + slot) |= 1;
    byte | 1
}

unsafe extern "system" fn grant_detour(block: usize, category: u32, slot: u32, byte: u32) -> u32 {
    let byte = byte as u8;
    if block == 0 {
        return u32::from(byte);
    }
    let Ok(grants) = GRANTS.lock() else {
        return u32::from(byte);
    };
    let category = category as u16;
    let slot = slot as usize;
    let new = granted_byte(block as *mut u8, category, slot, byte, &grants);
    drop(grants);
    if new != byte && byte & 1 == 0 {
        log::write_global(format!("moveset costume grant category={category} slot={slot}"));
    }
    u32::from(new)
}

pub(crate) fn install(host: HostApi<'_>) {
    let result = match try_install(host) {
        Ok(()) => "result=installed".to_string(),
        Err(reason) => format!("result=skipped reason={reason}"),
    };
    log::write(
        host,
        format!("moveset_patcher costume grant hook rva=0x{GRANT_SITE_RVA:x} {result}"),
    );
}

fn try_install(host: HostApi<'_>) -> Result<(), String> {
    let base = host
        .memory()
        .module_base()
        .map_err(|error| format!("module base unavailable: {error}"))?;
    let site = base + GRANT_SITE_RVA;
    let mut bytes = [0u8; GRANT_SITE_BYTES.len()];
    host.memory()
        .read(site, &mut bytes)
        .map_err(|error| format!("site read failed: {error}"))?;
    if bytes != GRANT_SITE_BYTES {
        return Err("site bytes differ".to_string());
    }
    let cave = unsafe { allocate_near(site, 0x1000) }.ok_or_else(|| "no cave within 2 GiB of the site".to_string())?;
    let code = cave_code(cave, site, grant_detour as *const () as usize)?;
    unsafe { ptr::copy_nonoverlapping(code.as_ptr(), cave as *mut u8, code.len()) };
    let patch = site_patch(site, cave)?;
    host.memory()
        .write(site, &patch)
        .map_err(|error| format!("site write failed: {error}"))
}

fn site_patch(site: usize, cave: usize) -> Result<Vec<u8>, String> {
    let mut patch = vec![0x90u8; GRANT_SITE_BYTES.len()];
    asm::write_rel32_jump(&mut patch, site, 5, cave)?;
    Ok(patch)
}

fn cave_code(cave: usize, site: usize, detour: usize) -> Result<Vec<u8>, String> {
    let mut code = GRANT_SITE_BYTES.to_vec();
    code.extend_from_slice(&[0x55, 0x48, 0x89, 0xe5]);
    code.extend_from_slice(&[0x50, 0x51, 0x41, 0x50, 0x41, 0x51, 0x41, 0x52, 0x41, 0x53]);
    code.extend_from_slice(&[0x48, 0x83, 0xe4, 0xf0, 0x48, 0x81, 0xec, 0x80, 0x00, 0x00, 0x00]);
    for modrm in [0x44u8, 0x4c, 0x54, 0x5c, 0x64, 0x6c] {
        let disp = 0x20 + (modrm - 0x44) * 2;
        code.extend_from_slice(&[0xf3, 0x0f, 0x7f, modrm, 0x24, disp]);
    }
    code.extend_from_slice(&[0x41, 0x89, 0xd1, 0x41, 0x89, 0xc8, 0x44, 0x89, 0xda, 0x48, 0x89, 0xc1]);
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&(detour as u64).to_le_bytes());
    code.extend_from_slice(&[0xff, 0xd0, 0x89, 0xc2]);
    for modrm in [0x44u8, 0x4c, 0x54, 0x5c, 0x64, 0x6c] {
        let disp = 0x20 + (modrm - 0x44) * 2;
        code.extend_from_slice(&[0xf3, 0x0f, 0x6f, modrm, 0x24, disp]);
    }
    code.extend_from_slice(&[0x48, 0x8d, 0x65, 0xd0]);
    code.extend_from_slice(&[0x41, 0x5b, 0x41, 0x5a, 0x41, 0x59, 0x41, 0x58, 0x59, 0x58, 0x5d]);
    let back = asm::emit_jmp(&mut code);
    asm::patch_rel32_vec(&mut code, cave, back, site + GRANT_SITE_BYTES.len())?;
    Ok(code)
}

const MEM_COMMIT: u32 = 0x1000;
const MEM_RESERVE: u32 = 0x2000;
const PAGE_EXECUTE_READWRITE: u32 = 0x40;
const GRANULARITY: usize = 0x10000;
const SEARCH_RANGE: usize = 0x7000_0000;

extern "system" {
    fn VirtualAlloc(address: *mut c_void, size: usize, allocation_type: u32, protect: u32) -> *mut c_void;
}

pub(crate) unsafe fn allocate_near(hint: usize, len: usize) -> Option<usize> {
    let center = hint & !(GRANULARITY - 1);
    let mut distance = GRANULARITY;
    while distance <= SEARCH_RANGE {
        for address in [center.checked_sub(distance), center.checked_add(distance)].into_iter().flatten() {
            let memory = VirtualAlloc(address as *mut c_void, len, MEM_COMMIT | MEM_RESERVE, PAGE_EXECUTE_READWRITE);
            if !memory.is_null() {
                return Some(memory as usize);
            }
        }
        distance += GRANULARITY;
    }
    None
}

#[cfg(test)]
mod tests {
    use std::{env, fs, path::PathBuf};

    use super::*;

    #[test]
    fn the_detour_sets_bit_0_only_for_granted_pairs() {
        let grants = [(59, 1), (59, 2), (59, 3), (8, 4)];
        for category in [8u16, 59, 60] {
            for slot in 0..SLOT_COUNT + 2 {
                for byte in [0x00u8, 0x02, 0x08, 0x09] {
                    let mut block: Vec<u8> = (0..0xa40).map(|at| (at * 7 % 251) as u8 & 0xfe).collect();
                    let before = block.clone();
                    let new = unsafe { granted_byte(block.as_mut_ptr(), category, slot, byte, &grants) };
                    let granted = grants.contains(&(category, slot));
                    assert_eq!(new, if granted { byte | 1 } else { byte }, "{category} {slot} {byte:#x}");
                    for at in 0..block.len() {
                        let want = if granted && at == SLOT_BYTES_AT + slot { before[at] | 1 } else { before[at] };
                        assert_eq!(block[at], want, "{category} {slot} byte 0x{at:x}");
                    }
                }
            }
        }
    }

    #[test]
    fn the_cave_runs_the_read_first_and_returns_after_the_site() {
        let cave = 0x1_4000_0000usize;
        let site = 0x1_412f_541eusize;
        let code = cave_code(cave, site, 0x1122_3344_5566_7788).unwrap();
        assert_eq!(&code[..8], &GRANT_SITE_BYTES);
        let tail = &code[code.len() - 16..];
        assert_eq!(&tail[..11], &[0x41, 0x5b, 0x41, 0x5a, 0x41, 0x59, 0x41, 0x58, 0x59, 0x58, 0x5d]);
        assert_eq!(tail[11], 0xe9);
        let rel = i32::from_le_bytes(tail[12..16].try_into().unwrap()) as isize;
        assert_eq!((cave + code.len()) as isize + rel, (site + 8) as isize);
        let call = code.windows(2).position(|pair| pair == [0xff, 0xd0]).unwrap();
        assert_eq!(&code[call - 10..call - 8], &[0x48, 0xb8]);
        assert_eq!(&code[call + 2..call + 4], &[0x89, 0xc2], "the result goes to edx");
    }

    #[test]
    fn the_site_patch_is_a_rel32_jump_to_the_cave_and_three_nops() {
        let site = 0x1_412f_541eusize;
        let cave = 0x1_4000_0000usize;
        let patch = site_patch(site, cave).unwrap();
        assert_eq!(patch.len(), 8);
        assert_eq!(patch[0], 0xe9);
        let rel = i32::from_le_bytes(patch[1..5].try_into().unwrap()) as isize;
        assert_eq!((site + 5) as isize + rel, cave as isize);
        assert_eq!(&patch[5..], &[0x90, 0x90, 0x90]);
        assert!(site_patch(site, site + 0x1_0000_0000).is_err());
    }

    fn file_offset(exe: &[u8], rva: usize) -> Option<usize> {
        let pe = u32::from_le_bytes(exe[0x3c..0x40].try_into().ok()?) as usize;
        let sections = u16::from_le_bytes(exe[pe + 6..pe + 8].try_into().ok()?) as usize;
        let optional = u16::from_le_bytes(exe[pe + 20..pe + 22].try_into().ok()?) as usize;
        let table = pe + 24 + optional;
        (0..sections).find_map(|index| {
            let header = &exe[table + index * 40..table + index * 40 + 40];
            let size = u32::from_le_bytes(header[8..12].try_into().unwrap()) as usize;
            let start = u32::from_le_bytes(header[12..16].try_into().unwrap()) as usize;
            let raw = u32::from_le_bytes(header[20..24].try_into().unwrap()) as usize;
            (start..start + size).contains(&rva).then(|| raw + rva - start)
        })
    }

    #[test]
    fn the_recorded_site_bytes_match_the_exe() {
        let Some(path) = env::var_os("OPPW4_EXE").map(PathBuf::from) else {
            eprintln!("the_recorded_site_bytes_match_the_exe: skipped, set OPPW4_EXE to run it");
            return;
        };
        let Ok(exe) = fs::read(&path) else {
            eprintln!("the_recorded_site_bytes_match_the_exe: skipped, cannot read {}", path.display());
            return;
        };
        let at = file_offset(&exe, GRANT_SITE_RVA).expect("the site RVA is in no section");
        assert_eq!(&exe[at..at + GRANT_SITE_BYTES.len()], &GRANT_SITE_BYTES);
        assert_eq!(&exe[at - 25..at - 4], &[
            0x41, 0x8d, 0x43, 0x0a, 0x41, 0x8b, 0xc8, 0x48, 0x63, 0xd0, 0x48, 0x8b, 0x05, 0x3a, 0x53, 0xbc,
            0x00, 0x48, 0x8b, 0x40, 0x18,
        ][..], "lea 0xa(%r11),%eax; mov %r8d,%ecx; ... before the site");
        assert_eq!(&exe[at - 4..at], &[0x48, 0x8b, 0x04, 0xd0], "mov (%rax,%rdx,8),%rax");
        assert_eq!(&exe[at + 8..at + 17], &[0x0f, 0xb6, 0xc2, 0xd0, 0xe8, 0x0a, 0xc2, 0xa8, 0x01], "the flags are set anew after the site");
    }
}
