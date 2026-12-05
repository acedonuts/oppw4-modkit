//! Null guard for the section 12 swap walk at OPPW4.exe+0x11acacc.
//!
//! The walk reads `[[r14+0x10]+0x80]` without testing `[r14+0x10]`. When it is null the cave leaves through the
//! function's "no candidate" exit at +0x11acc43 with r12 = 0 and r13 = [rsi+8], the state the empty-list branch
//! at +0x11acb4c reaches it with.

use std::{
    ptr,
    sync::atomic::{AtomicU64, Ordering},
    time::{SystemTime, UNIX_EPOCH},
};

use plugin_sdk::HostApi;

use crate::{costumes::allocate_near, crash, log};

pub(crate) const SITE_RVA: usize = 0x11acacc;
pub(crate) const SITE_BYTES: [u8; 11] = [0x49, 0x8b, 0x46, 0x10, 0x48, 0x8b, 0x88, 0x80, 0x00, 0x00, 0x00];
pub(crate) const EXIT_RVA: usize = 0x11acc43;
pub(crate) const EXIT_BYTES: [u8; 5] = [0x48, 0x8b, 0x5c, 0x24, 0x78];
const LOG_INTERVAL_MS: u64 = 1000;

static HITS: AtomicU64 = AtomicU64::new(0);
static LAST_LOG_MS: AtomicU64 = AtomicU64::new(0);

fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_millis() as u64).unwrap_or(0)
}

unsafe extern "system" fn null_hit(r14: usize, rbp: usize) {
    let hits = HITS.fetch_add(1, Ordering::Relaxed) + 1;
    let now = now_ms();
    let last = LAST_LOG_MS.load(Ordering::Relaxed);
    if hits != 1 && now.saturating_sub(last) < LOG_INTERVAL_MS {
        return;
    }
    if LAST_LOG_MS.compare_exchange(last, now, Ordering::Relaxed, Ordering::Relaxed).is_err() {
        return;
    }
    let base = crash::module_base();
    let fmt = |value: Option<u32>| value.map_or("-".to_string(), |v| format!("0x{v:x}"));
    let walk_move = crash::read_u32(rbp.wrapping_add(crash::MOVE_FROM_OWNER));
    let player_move = crash::player_move();
    log::write_global(format!(
        "swapwalk guard: null skip time_ms={now} rip=0x{:x} r14=0x{r14:x} rbp=0x{rbp:x} rbp_move={} player_move={} hits={hits}",
        base + SITE_RVA,
        fmt(walk_move),
        fmt(player_move),
    ));
}

pub(crate) fn install(host: HostApi<'_>) {
    let message = match try_install(host) {
        Ok(()) => "swapwalk guard: installed".to_string(),
        Err(reason) => format!("swapwalk guard: skipped reason={reason}"),
    };
    log::write(host, message);
}

fn try_install(host: HostApi<'_>) -> Result<(), String> {
    let base = host
        .memory()
        .module_base()
        .map_err(|error| format!("module base unavailable: {error}"))?;
    let site = base + SITE_RVA;
    let exit = base + EXIT_RVA;
    let mut bytes = [0u8; SITE_BYTES.len()];
    host.memory().read(site, &mut bytes).map_err(|error| format!("site read failed: {error}"))?;
    if bytes != SITE_BYTES {
        return Err(format!("site bytes differ got={}", hex(&bytes)));
    }
    let mut exit_bytes = [0u8; EXIT_BYTES.len()];
    host.memory().read(exit, &mut exit_bytes).map_err(|error| format!("exit read failed: {error}"))?;
    if exit_bytes != EXIT_BYTES {
        return Err(format!("exit bytes differ got={}", hex(&exit_bytes)));
    }
    let cave = unsafe { allocate_near(site, 0x1000) }.ok_or_else(|| "no cave within 2 GiB of the site".to_string())?;
    let code = cave_code(cave, site, exit, null_hit as *const () as usize)?;
    unsafe { ptr::copy_nonoverlapping(code.as_ptr(), cave as *mut u8, code.len()) };
    let patch = site_patch(site, cave)?;
    host.memory().write(site, &patch).map_err(|error| format!("site write failed: {error}"))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

pub(crate) fn site_patch(site: usize, cave: usize) -> Result<Vec<u8>, String> {
    let mut patch = vec![0x90u8; SITE_BYTES.len()];
    asm::write_rel32_jump(&mut patch, site, 5, cave)?;
    Ok(patch)
}

pub(crate) fn cave_code(cave: usize, site: usize, exit: usize, detour: usize) -> Result<Vec<u8>, String> {
    let mut code = vec![0x49, 0x8b, 0x46, 0x10, 0x48, 0x85, 0xc0];
    let to_null = asm::emit_jz(&mut code);
    code.extend_from_slice(&SITE_BYTES[4..]);
    let back = asm::emit_jmp(&mut code);
    asm::patch_rel32_vec(&mut code, cave, back, site + SITE_BYTES.len())?;
    let null_at = cave + code.len();
    asm::patch_rel32_vec(&mut code, cave, to_null, null_at)?;
    code.extend_from_slice(&[0x55, 0x48, 0x89, 0xe5, 0x48, 0x83, 0xe4, 0xf0, 0x48, 0x83, 0xec, 0x20]);
    code.extend_from_slice(&[0x4c, 0x89, 0xf1, 0x48, 0x89, 0xea]);
    code.extend_from_slice(&[0x48, 0xb8]);
    code.extend_from_slice(&(detour as u64).to_le_bytes());
    code.extend_from_slice(&[0xff, 0xd0, 0x48, 0x89, 0xec, 0x5d]);
    code.extend_from_slice(&[0x4c, 0x8b, 0x6e, 0x08, 0x45, 0x31, 0xe4]);
    let out = asm::emit_jmp(&mut code);
    asm::patch_rel32_vec(&mut code, cave, out, exit)?;
    Ok(code)
}

#[cfg(test)]
mod tests {
    use super::*;

    const BASE: usize = 0x1_4000_0000;
    const CAVE: usize = 0x1_3fff_0000;

    fn rel_target(code: &[u8], at: usize, len: usize) -> usize {
        let rel = i32::from_le_bytes(code[at + len - 4..at + len].try_into().unwrap()) as isize;
        (CAVE as isize + (at + len) as isize + rel) as usize
    }

    #[test]
    fn the_site_patch_is_a_rel32_jump_and_six_nops() {
        let site = BASE + SITE_RVA;
        let patch = site_patch(site, CAVE).unwrap();
        assert_eq!(patch.len(), 11);
        assert_eq!(patch[0], 0xe9);
        let rel = i32::from_le_bytes(patch[1..5].try_into().unwrap()) as isize;
        assert_eq!((site + 5) as isize + rel, CAVE as isize);
        assert_eq!(&patch[5..], &[0x90; 6]);
    }

    #[test]
    fn the_cave_tests_the_pointer_and_routes_both_branches() {
        let site = BASE + SITE_RVA;
        let exit = BASE + EXIT_RVA;
        let code = cave_code(CAVE, site, exit, 0x1122_3344_5566_7788).unwrap();
        assert_eq!(&code[..7], &[0x49, 0x8b, 0x46, 0x10, 0x48, 0x85, 0xc0], "mov rax,[r14+0x10]; test rax,rax");
        assert_eq!(&code[7..9], &[0x0f, 0x84]);
        let null_at = rel_target(&code, 7, 6) - CAVE;
        assert_eq!(&code[13..20], &SITE_BYTES[4..], "mov rcx,[rax+0x80]");
        assert_eq!(code[20], 0xe9);
        assert_eq!(rel_target(&code, 20, 5), site + 11, "back to test rcx,rcx at +0x11acad7");
        assert_eq!(null_at, 25);
        assert_eq!(&code[25..37], &[0x55, 0x48, 0x89, 0xe5, 0x48, 0x83, 0xe4, 0xf0, 0x48, 0x83, 0xec, 0x20]);
        assert_eq!(&code[37..43], &[0x4c, 0x89, 0xf1, 0x48, 0x89, 0xea], "rcx=r14, rdx=rbp");
        assert_eq!(&code[43..45], &[0x48, 0xb8]);
        assert_eq!(u64::from_le_bytes(code[45..53].try_into().unwrap()), 0x1122_3344_5566_7788);
        assert_eq!(&code[53..59], &[0xff, 0xd0, 0x48, 0x89, 0xec, 0x5d]);
        assert_eq!(&code[59..66], &[0x4c, 0x8b, 0x6e, 0x08, 0x45, 0x31, 0xe4], "r13=[rsi+8]; r12d=0");
        assert_eq!(code[66], 0xe9);
        assert_eq!(code.len(), 71);
        assert_eq!(rel_target(&code, 66, 5), exit);
    }
}
