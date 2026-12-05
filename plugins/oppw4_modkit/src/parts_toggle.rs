//! Show a model part only while the local player plays listed moves.
//!
//! A mod folder's `parts_toggle.toml` holds `[[parts_toggle]]` blocks of `character` (runtime id), `part` (a `.grp`
//! part name hash) and `moves` (move ids). The model-spawn call to the parts reset (call site 0x14050a653, callee
//! 0x1405096d0) is redirected so that, after the reset, every spawned model whose parts table holds a listed hash is
//! remembered and that part hidden. A worker thread reads the player's move id at owner+0xdc every 4 ms.
//!
//! The draw (0x1404fdf3d) and the visibility pass (0x1406ffd7e) take the model's parts mask from 0x14050c150, which
//! builds it from the selected parts set at +0x1d8 when there is one, else from the set +0xa0 indexes when that is
//! >= 0, and only otherwise copies the mask at +0x50. So showing a part writes +0x50 = that function's mask plus the
//! part's bit, +0xa0 = -1.0 and +0x1d8 = 0, keeping the old +0x1d8 and +0xa0; hiding clears the bit and puts them
//! back. When the game selects a set again while the part is shown, the next tick does the show again.

use std::{
    fs,
    path::Path,
    ptr,
    sync::{
        atomic::{AtomicU64, Ordering},
        Mutex, OnceLock,
    },
    thread,
    time::Duration,
};

use plugin_sdk::{HostApi, OwnedHostApi};
use serde::Deserialize;

use crate::{costumes::allocate_near, log};

const SPAWN_CALL_RVA: usize = 0x50a653;
const SPAWN_CALL_BYTES: [u8; 5] = [0xe8, 0x78, 0xf0, 0xff, 0xff];
const RESET_RVA: usize = 0x5096d0;
const LOOKUP_RVA: usize = 0x536760;
const APPLY_RVA: usize = 0x50bac0;
const CURRENT_MASK_RVA: usize = 0x50c150;
const VT_APPLY: usize = 0x178;
const SELECTED: usize = 0x1d8;
const MASK: usize = 0x50;
const FADE: usize = 0xa0;
const FLAGS: usize = 0x44;
const RESOURCE: usize = 0x148;
const MOVE_FROM_OWNER: usize = 0xdc;
const MAX_MODELS: usize = 8;
const PERIOD: Duration = Duration::from_millis(4);

#[derive(Clone, Debug, Deserialize, PartialEq)]
pub(crate) struct Toggle {
    pub character: u16,
    pub part: u32,
    pub moves: Vec<u32>,
}

#[derive(Deserialize)]
struct File {
    #[serde(default)]
    parts_toggle: Vec<Toggle>,
}

#[derive(Clone, Copy)]
struct Model {
    toggle: usize,
    model: usize,
    resource: usize,
    bit: u8,
    shown: bool,
    reasserted: bool,
    saved_set: usize,
    saved_fade: u32,
}

static HOST: OnceLock<OwnedHostApi> = OnceLock::new();
static TOGGLES: OnceLock<Vec<Toggle>> = OnceLock::new();
static MODELS: Mutex<Vec<Model>> = Mutex::new(Vec::new());
static BASE: AtomicU64 = AtomicU64::new(0);

pub(crate) fn parse(text: &str) -> Result<Vec<Toggle>, String> {
    toml::from_str::<File>(text).map(|file| file.parts_toggle).map_err(|error| error.to_string())
}

fn load(host: HostApi<'_>, mods_root: &Path) -> Vec<Toggle> {
    let mut out = Vec::new();
    let Ok(entries) = fs::read_dir(mods_root) else {
        return out;
    };
    let mut paths: Vec<_> = entries.flatten().map(|entry| entry.path().join("parts_toggle.toml")).collect();
    paths.sort();
    for path in paths.into_iter().filter(|path| path.is_file()) {
        match fs::read_to_string(&path).map_err(|error| error.to_string()).and_then(|text| parse(&text)) {
            Ok(toggles) => {
                for toggle in &toggles {
                    log::write(
                        host,
                        format!(
                            "parts_toggle config {} character={} part=0x{:08x} moves={}",
                            path.display(),
                            toggle.character,
                            toggle.part,
                            toggle.moves.iter().map(|m| format!("0x{m:x}")).collect::<Vec<_>>().join(",")
                        ),
                    );
                }
                out.extend(toggles);
            }
            Err(error) => log::write(host, format!("parts_toggle config {} refused: {error}", path.display())),
        }
    }
    out
}

pub(crate) fn install(host: HostApi<'_>, mods_root: &Path) {
    let toggles = load(host, mods_root);
    if toggles.is_empty() {
        return;
    }
    let _ = TOGGLES.set(toggles);
    let _ = HOST.set(OwnedHostApi::new(*host.abi()));
    let result = match try_install(host) {
        Ok(()) => {
            thread::spawn(watch);
            "result=installed".to_string()
        }
        Err(reason) => format!("result=skipped reason={reason}"),
    };
    log::write(host, format!("parts_toggle spawn hook rva=0x{SPAWN_CALL_RVA:x} {result}"));
}

fn try_install(host: HostApi<'_>) -> Result<(), String> {
    let base = host.memory().module_base().map_err(|error| format!("module base unavailable: {error}"))?;
    BASE.store(base as u64, Ordering::Release);
    let site = base + SPAWN_CALL_RVA;
    let mut bytes = [0u8; SPAWN_CALL_BYTES.len()];
    host.memory().read(site, &mut bytes).map_err(|error| format!("site read failed: {error}"))?;
    if bytes != SPAWN_CALL_BYTES {
        return Err("site bytes differ".to_string());
    }
    let cave = unsafe { allocate_near(site, 0x1000) }.ok_or_else(|| "no cave within 2 GiB of the site".to_string())?;
    let code = thunk(spawn_detour as *const () as usize);
    unsafe { ptr::copy_nonoverlapping(code.as_ptr(), cave as *mut u8, code.len()) };
    let mut patch = vec![0xe8u8, 0, 0, 0, 0];
    patch[1..].copy_from_slice(&asm::rel32(site, 5, cave)?.to_le_bytes());
    host.memory().write(site, &patch).map_err(|error| format!("site write failed: {error}"))
}

/// mov rax, imm64; jmp rax
fn thunk(target: usize) -> Vec<u8> {
    let mut code = vec![0x48, 0xb8];
    code.extend_from_slice(&(target as u64).to_le_bytes());
    code.extend_from_slice(&[0xff, 0xe0]);
    code
}

unsafe extern "system" fn spawn_detour(model: usize, context: usize) {
    let base = BASE.load(Ordering::Acquire) as usize;
    let reset: unsafe extern "system" fn(usize, usize) = std::mem::transmute(base + RESET_RVA);
    reset(model, context);
    if model != 0 {
        after_reset(base, model);
    }
}

unsafe fn after_reset(base: usize, model: usize) {
    let Some(toggles) = TOGGLES.get() else { return };
    let resource = *((model + RESOURCE) as *const usize);
    for (index, toggle) in toggles.iter().enumerate() {
        let Some(bit) = part_bit(base, model, toggle.part) else { continue };
        set_bit(model, bit, false);
        if let Ok(mut models) = MODELS.lock() {
            models.retain(|m| m.model != model || m.toggle != index);
            if models.len() >= MAX_MODELS {
                models.remove(0);
            }
            models.push(Model {
                toggle: index,
                model,
                resource,
                bit,
                shown: false,
                reasserted: false,
                saved_set: 0,
                saved_fade: 0xbf80_0000,
            });
        }
        log::write_global(format!(
            "parts_toggle spawn model=0x{model:x} part=0x{:08x} bit={bit} hidden",
            toggle.part
        ));
    }
}

/// The part's mask bit, found the way 0x14050bac0 finds it (0x14050bad6..0x14050bb21).
unsafe fn part_bit(base: usize, model: usize, hash: u32) -> Option<u8> {
    let mut resource = *((model + RESOURCE) as *const usize);
    if resource == 0 {
        return None;
    }
    if (*((model + FLAGS) as *const u32) >> 25) & 1 != 0 {
        let inner = *((resource + 0x20) as *const usize);
        resource = **((inner + 0x8) as *const *const usize);
    }
    let data = *((resource + 0x20) as *const usize);
    let table = *((data + 0xb0) as *const usize);
    if table == 0 {
        return None;
    }
    let lookup: unsafe extern "system" fn(usize, u32) -> *const u8 = std::mem::transmute(base + LOOKUP_RVA);
    let found = lookup(table + 0x18, hash);
    if found.is_null() {
        return None;
    }
    Some(*found)
}

unsafe fn set_bit(model: usize, bit: u8, on: bool) {
    let word = &*((model + MASK + 8 * usize::from(bit >> 6)) as *const AtomicU64);
    let mask = 1u64 << (bit & 0x3f);
    if on {
        word.fetch_or(mask, Ordering::AcqRel);
    } else {
        word.fetch_and(!mask, Ordering::AcqRel);
    }
    ptr::write_volatile((model + FADE) as *mut u32, 0xbf80_0000);
}

/// The four mask words the draw would use now (0x14050c150 with an out count of 4).
unsafe fn current_mask(base: usize, model: usize) -> [u64; 4] {
    let get: unsafe extern "system" fn(usize, usize, *mut u64, *mut u32) = std::mem::transmute(base + CURRENT_MASK_RVA);
    let mut out = [0u64; 4];
    let mut count = 4u32;
    get(model, 0, out.as_mut_ptr(), &mut count);
    out
}

fn with_bit(mut mask: [u64; 4], bit: u8) -> [u64; 4] {
    mask[usize::from(bit >> 6) & 3] |= 1u64 << (bit & 0x3f);
    mask
}

/// Mask first, then the fade, then the selected set, so a draw in between sees the old set or the new mask.
unsafe fn show(base: usize, m: &mut Model) {
    let mask = with_bit(current_mask(base, m.model), m.bit);
    for (i, word) in mask.iter().enumerate() {
        (*((m.model + MASK + 8 * i) as *const AtomicU64)).store(*word, Ordering::Release);
    }
    let fade = (m.model + FADE) as *mut u32;
    if !m.shown {
        m.saved_fade = ptr::read_volatile(fade);
    }
    ptr::write_volatile(fade, 0xbf80_0000);
    let selected = &*((m.model + SELECTED) as *const AtomicU64);
    let set = selected.swap(0, Ordering::AcqRel) as usize;
    if set != 0 {
        m.saved_set = set;
    }
}

unsafe fn hide(m: &mut Model) {
    let word = &*((m.model + MASK + 8 * usize::from(m.bit >> 6)) as *const AtomicU64);
    word.fetch_and(!(1u64 << (m.bit & 0x3f)), Ordering::AcqRel);
    ptr::write_volatile((m.model + FADE) as *mut u32, m.saved_fade);
    if m.saved_set != 0 {
        let selected = &*((m.model + SELECTED) as *const AtomicU64);
        let _ = selected.compare_exchange(0, m.saved_set as u64, Ordering::AcqRel, Ordering::Acquire);
        m.saved_set = 0;
    }
}

fn read_usize(host: HostApi<'_>, address: usize) -> Option<usize> {
    let mut bytes = [0u8; 8];
    host.memory().read(address, &mut bytes).ok()?;
    Some(usize::from_le_bytes(bytes))
}

fn read_u32(host: HostApi<'_>, address: usize) -> Option<u32> {
    let mut bytes = [0u8; 4];
    host.memory().read(address, &mut bytes).ok()?;
    Some(u32::from_le_bytes(bytes))
}

/// The model is still one the spawn hook saw: its vtable's +0x178 is still the parts apply and +0x148 unchanged.
fn alive(host: HostApi<'_>, base: usize, model: &Model) -> bool {
    let Some(vtable) = read_usize(host, model.model) else { return false };
    read_usize(host, vtable + VT_APPLY) == Some(base + APPLY_RVA)
        && read_usize(host, model.model + RESOURCE) == Some(model.resource)
}

fn watch() {
    let (Some(owned), Some(toggles)) = (HOST.get(), TOGGLES.get()) else { return };
    let host = owned.as_ref();
    let base = BASE.load(Ordering::Acquire) as usize;
    loop {
        thread::sleep(PERIOD);
        let active = host.game().active_character().ok();
        let move_id = active
            .filter(|a| a.fx_owner != 0)
            .and_then(|a| read_u32(host, a.fx_owner + MOVE_FROM_OWNER));
        let Ok(mut models) = MODELS.lock() else { continue };
        models.retain(|m| {
            let ok = alive(host, base, m);
            if !ok {
                log::write_global(format!("parts_toggle drop model=0x{:x} (no longer a parts model)", m.model));
            }
            ok
        });
        for m in models.iter_mut() {
            let toggle = &toggles[m.toggle];
            let want = active.is_some_and(|a| a.runtime_id == toggle.character)
                && move_id.is_some_and(|id| toggle.moves.contains(&id));
            if want != m.shown {
                unsafe {
                    if want {
                        show(base, m)
                    } else {
                        hide(m)
                    }
                };
                m.shown = want;
                log::write_global(format!(
                    "parts_toggle {} part=0x{:08x} model=0x{:x} bit={} move=0x{:x} runtime={} set=0x{:x}",
                    if want { "on" } else { "off" },
                    toggle.part,
                    m.model,
                    m.bit,
                    move_id.unwrap_or(0),
                    active.map_or(u16::MAX, |a| a.runtime_id),
                    if want { m.saved_set } else { read_usize(host, m.model + SELECTED).unwrap_or(0) }
                ));
            } else if let (Some(word), Some(set)) = (
                read_usize(host, m.model + MASK + 8 * usize::from(m.bit >> 6)),
                read_usize(host, m.model + SELECTED),
            ) {
                let now = (word >> (m.bit & 0x3f)) & 1 == 1;
                let changed = now != m.shown || (m.shown && set != 0);
                if changed {
                    unsafe {
                        if m.shown {
                            show(base, m)
                        } else {
                            set_bit(m.model, m.bit, false)
                        }
                    };
                    if !m.reasserted {
                        m.reasserted = true;
                        log::write_global(format!(
                            "parts_toggle reassert model=0x{:x} bit={} {} set=0x{:x} (something else changed the bit or selected a parts set; logged once per model)",
                            m.model,
                            m.bit,
                            if m.shown { "on" } else { "off" },
                            set
                        ));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn config_reads_hex_hashes_and_move_lists() {
        let toggles = parse(
            "[[parts_toggle]]\ncharacter = 10\npart = 0xb1ac1e65\nmoves = [0x2e36, 0x2e37, 0x2e38]\n",
        )
        .unwrap();
        assert_eq!(toggles, vec![Toggle { character: 10, part: 0xb1ac1e65, moves: vec![0x2e36, 0x2e37, 0x2e38] }]);
        assert!(parse("").unwrap().is_empty());
        assert!(parse("[[parts_toggle]]\ncharacter = 10\n").is_err());
    }

    #[test]
    fn thunk_is_a_movabs_and_jmp_rax() {
        let code = thunk(0x1122_3344_5566_7788);
        assert_eq!(&code[..2], &[0x48, 0xb8]);
        assert_eq!(u64::from_le_bytes(code[2..10].try_into().unwrap()), 0x1122_3344_5566_7788);
        assert_eq!(&code[10..], &[0xff, 0xe0]);
    }

    #[test]
    fn with_bit_sets_one_bit_in_the_right_word() {
        assert_eq!(with_bit([0; 4], 10), [1 << 10, 0, 0, 0]);
        assert_eq!(with_bit([1, 0, 0, 0], 70), [1, 1 << 6, 0, 0]);
    }

    #[test]
    fn hide_restores_the_fade_and_the_selected_set() {
        let mut block = vec![0u64; 0x40];
        let model = block.as_mut_ptr() as usize;
        block[MASK / 8] = 1 << 10;
        let mut m = Model {
            toggle: 0,
            model,
            resource: 0,
            bit: 10,
            shown: true,
            reasserted: false,
            saved_set: 0x1234,
            saved_fade: 0x3f80_0000,
        };
        unsafe { hide(&mut m) };
        assert_eq!(block[MASK / 8], 0);
        assert_eq!(block[FADE / 8] as u32, 0x3f80_0000);
        assert_eq!(block[SELECTED / 8], 0x1234);
        assert_eq!(m.saved_set, 0);
    }

    #[test]
    fn set_bit_touches_only_its_bit_and_writes_the_fade() {
        let mut block = vec![0u64; 0x30];
        let model = block.as_mut_ptr() as usize;
        unsafe { set_bit(model, 10, true) };
        assert_eq!(block[MASK / 8], 1 << 10);
        assert_eq!(block[FADE / 8] as u32, 0xbf80_0000);
        unsafe { set_bit(model, 70, true) };
        assert_eq!(block[MASK / 8 + 1], 1 << 6);
        unsafe { set_bit(model, 10, false) };
        assert_eq!(block[MASK / 8], 0);
    }
}
