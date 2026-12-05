//! Crash reports for faults inside OPPW4.exe, written to `<plugin>/logs/crash-<time>.txt`.

use std::{
    ffi::c_void,
    fmt::{self, Write as _},
    path::Path,
    sync::{
        atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering},
        OnceLock,
    },
    thread,
    time::Duration,
};

use plugin_sdk::{HostApi, OwnedHostApi};

use crate::log;

pub(crate) const MOVE_FROM_OWNER: usize = 0xdc;
const ACTOR_FROM_OWNER: isize = -0x6eb80;
const COMP_FROM_ACTOR: usize = 0x2d8;
const SLOT_SIZE: usize = 0xe8;
const SLOT_RECORD: usize = 0x10;
const SLOTS: usize = 3;
const HELD_RVA: usize = 0x1eb807c;
const PAD_HISTORY_MS: u64 = 5000;
const SAMPLE_MS: u64 = 8;
const RING: usize = 1024;
const STACK_SCAN_BYTES: usize = 0x800;
const STACK_HITS: usize = 24;
const REPORT_SIZE: usize = 16 * 1024;

const EXCEPTION_CONTINUE_SEARCH: i32 = 0;
const FATAL_CODES: [(u32, &str); 7] = [
    (0xc000_0005, "ACCESS_VIOLATION"),
    (0xc000_0006, "IN_PAGE_ERROR"),
    (0xc000_001d, "ILLEGAL_INSTRUCTION"),
    (0xc000_008c, "ARRAY_BOUNDS_EXCEEDED"),
    (0xc000_0094, "INT_DIVIDE_BY_ZERO"),
    (0xc000_0096, "PRIV_INSTRUCTION"),
    (0xc000_00fd, "STACK_OVERFLOW"),
];
const REGISTERS: [(&str, usize); 17] = [
    ("rax", 0x78), ("rcx", 0x80), ("rdx", 0x88), ("rbx", 0x90), ("rsp", 0x98), ("rbp", 0xa0), ("rsi", 0xa8),
    ("rdi", 0xb0), ("r8", 0xb8), ("r9", 0xc0), ("r10", 0xc8), ("r11", 0xd0), ("r12", 0xd8), ("r13", 0xe0),
    ("r14", 0xe8), ("r15", 0xf0), ("rip", 0xf8),
];
const CONTEXT_EFLAGS: usize = 0x44;

static BASE: AtomicUsize = AtomicUsize::new(0);
static IMAGE_SIZE: AtomicUsize = AtomicUsize::new(0);
static OWNER: AtomicUsize = AtomicUsize::new(0);
static CHARACTER: AtomicU64 = AtomicU64::new(u64::MAX);
static PAD: [AtomicU64; RING] = [const { AtomicU64::new(0) }; RING];
static PAD_NEXT: AtomicUsize = AtomicUsize::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);
static LOG_DIR: OnceLock<Vec<u16>> = OnceLock::new();
static mut REPORT: [u8; REPORT_SIZE] = [0; REPORT_SIZE];

#[repr(C)]
struct MemoryBasicInformation {
    base_address: usize,
    allocation_base: usize,
    allocation_protect: u32,
    partition_id: u16,
    region_size: usize,
    state: u32,
    protect: u32,
    kind: u32,
}

#[repr(C)]
#[derive(Default)]
struct SystemTime {
    year: u16,
    month: u16,
    day_of_week: u16,
    day: u16,
    hour: u16,
    minute: u16,
    second: u16,
    milliseconds: u16,
}

#[repr(C)]
struct ExceptionPointers {
    record: *const u8,
    context: *const u8,
}

extern "system" {
    fn VirtualQuery(address: *const c_void, buffer: *mut MemoryBasicInformation, length: usize) -> usize;
    fn AddVectoredExceptionHandler(first: u32, handler: unsafe extern "system" fn(*mut ExceptionPointers) -> i32) -> *mut c_void;
    fn GetTickCount64() -> u64;
    fn GetLocalTime(time: *mut SystemTime);
    fn CreateFileW(name: *const u16, access: u32, share: u32, security: *mut c_void, disposition: u32, flags: u32, template: *mut c_void) -> *mut c_void;
    fn WriteFile(file: *mut c_void, buffer: *const u8, len: u32, written: *mut u32, overlapped: *mut c_void) -> i32;
    fn CloseHandle(handle: *mut c_void) -> i32;
}

pub(crate) fn module_base() -> usize {
    BASE.load(Ordering::Relaxed)
}

pub(crate) fn readable(address: usize, len: usize) -> bool {
    if address < 0x10000 || address.checked_add(len).is_none() {
        return false;
    }
    let mut info = std::mem::MaybeUninit::<MemoryBasicInformation>::zeroed();
    let got = unsafe { VirtualQuery(address as *const c_void, info.as_mut_ptr(), std::mem::size_of::<MemoryBasicInformation>()) };
    if got == 0 {
        return false;
    }
    let info = unsafe { info.assume_init() };
    const MEM_COMMIT: u32 = 0x1000;
    const NOACCESS: u32 = 0x01;
    const GUARD: u32 = 0x100;
    info.state == MEM_COMMIT
        && info.protect & (NOACCESS | GUARD) == 0
        && info.protect != 0
        && address + len <= info.base_address + info.region_size
}

pub(crate) fn read_u32(address: usize) -> Option<u32> {
    readable(address, 4).then(|| unsafe { ptr_read::<u32>(address) })
}

pub(crate) fn read_u64(address: usize) -> Option<u64> {
    readable(address, 8).then(|| unsafe { ptr_read::<u64>(address) })
}

unsafe fn ptr_read<T: Copy>(address: usize) -> T {
    std::ptr::read_volatile(address as *const T)
}

pub(crate) fn player_move() -> Option<u32> {
    let owner = OWNER.load(Ordering::Relaxed);
    (owner != 0).then(|| read_u32(owner + MOVE_FROM_OWNER)).flatten()
}

fn slot_ids(owner: usize) -> [Option<u32>; SLOTS] {
    let mut out = [None; SLOTS];
    if owner == 0 {
        return out;
    }
    let Some(comp) = read_u64(owner.wrapping_add_signed(ACTOR_FROM_OWNER) + COMP_FROM_ACTOR) else {
        return out;
    };
    for (index, slot) in out.iter_mut().enumerate() {
        let record = read_u64(comp as usize + index * SLOT_SIZE + SLOT_RECORD);
        *slot = record.and_then(|record| read_u32(record as usize));
    }
    out
}

pub(crate) fn install(host: HostApi<'_>) {
    let message = match try_install(host) {
        Ok(()) => "crash reporter: installed".to_string(),
        Err(reason) => format!("crash reporter: skipped reason={reason}"),
    };
    log::write(host, message);
}

fn try_install(host: HostApi<'_>) -> Result<(), String> {
    let base = host.memory().module_base().map_err(|error| format!("module base unavailable: {error}"))?;
    let size = read_u32(base + 0x3c)
        .and_then(|nt| read_u32(base + nt as usize + 0x50))
        .ok_or_else(|| "pe header unreadable".to_string())?;
    BASE.store(base, Ordering::Relaxed);
    IMAGE_SIZE.store(size as usize, Ordering::Relaxed);
    let root = host.paths().plugin_root().ok_or_else(|| "missing plugin root".to_string())?;
    let logs = root.join("logs");
    let _ = std::fs::create_dir_all(&logs);
    let _ = LOG_DIR.set(wide_dir(&logs));
    let owned = OwnedHostApi::new(*host.abi());
    thread::Builder::new()
        .name("oppw4_modkit_pad".to_string())
        .spawn(move || sample(owned))
        .map_err(|error| format!("sampler thread failed: {error}"))?;
    let handle = unsafe { AddVectoredExceptionHandler(1, handler) };
    if handle.is_null() {
        return Err("AddVectoredExceptionHandler failed".to_string());
    }
    Ok(())
}

fn wide_dir(dir: &Path) -> Vec<u16> {
    let mut text = dir.to_string_lossy().replace('/', "\\");
    if !text.ends_with('\\') {
        text.push('\\');
    }
    text.encode_utf16().collect()
}

fn sample(host: OwnedHostApi) {
    let base = BASE.load(Ordering::Relaxed);
    let mut last = None;
    loop {
        if let Ok(active) = host.as_ref().game().active_character() {
            OWNER.store(active.fx_owner, Ordering::Relaxed);
            CHARACTER.store(u64::from(active.runtime_id) << 16 | u64::from(active.alt_id), Ordering::Relaxed);
        }
        let mask = read_u32(base + HELD_RVA);
        if mask.is_some() && mask != last {
            last = mask;
            push_pad(unsafe { GetTickCount64() }, mask.unwrap_or(0));
        }
        thread::sleep(Duration::from_millis(SAMPLE_MS));
    }
}

fn push_pad(tick: u64, mask: u32) {
    let at = PAD_NEXT.fetch_add(1, Ordering::Relaxed) % RING;
    PAD[at].store((tick & 0xffff_ffff) << 32 | u64::from(mask), Ordering::Relaxed);
}

struct Buffer<'a> {
    bytes: &'a mut [u8],
    len: usize,
}

impl fmt::Write for Buffer<'_> {
    fn write_str(&mut self, text: &str) -> fmt::Result {
        let room = self.bytes.len() - self.len;
        let take = text.len().min(room);
        self.bytes[self.len..self.len + take].copy_from_slice(&text.as_bytes()[..take]);
        self.len += take;
        Ok(())
    }
}

fn opt(value: Option<u32>) -> OptHex {
    OptHex(value)
}

struct OptHex(Option<u32>);

impl fmt::Display for OptHex {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.0 {
            Some(value) => write!(f, "0x{value:x}"),
            None => f.write_str("-"),
        }
    }
}

unsafe extern "system" fn handler(info: *mut ExceptionPointers) -> i32 {
    if info.is_null() || (*info).record.is_null() || (*info).context.is_null() {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let record = (*info).record;
    let code = ptr_read::<u32>(record as usize);
    let address = ptr_read::<usize>(record as usize + 0x10);
    let Some(&(_, name)) = FATAL_CODES.iter().find(|(c, _)| *c == code) else {
        return EXCEPTION_CONTINUE_SEARCH;
    };
    let base = BASE.load(Ordering::Relaxed);
    let size = IMAGE_SIZE.load(Ordering::Relaxed);
    if base == 0 || !(base..base + size).contains(&address) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    if BUSY.swap(true, Ordering::AcqRel) {
        return EXCEPTION_CONTINUE_SEARCH;
    }
    let buffer = &mut *std::ptr::addr_of_mut!(REPORT);
    let mut out = Buffer { bytes: buffer, len: 0 };
    let mut time = SystemTime::default();
    GetLocalTime(&mut time);
    write_report(&mut out, record, (*info).context, code, name, address, base, size, &time);
    let len = out.len;
    write_file(&buffer[..len], &time);
    BUSY.store(false, Ordering::Release);
    EXCEPTION_CONTINUE_SEARCH
}

#[allow(clippy::too_many_arguments)]
unsafe fn write_report(
    out: &mut Buffer<'_>,
    record: *const u8,
    context: *const u8,
    code: u32,
    name: &str,
    address: usize,
    base: usize,
    size: usize,
    time: &SystemTime,
) {
    let _ = writeln!(
        out,
        "oppw4_modkit crash report {:04}-{:02}-{:02} {:02}:{:02}:{:02}.{:03}",
        time.year, time.month, time.day, time.hour, time.minute, time.second, time.milliseconds
    );
    let _ = writeln!(out, "code=0x{code:08x} {name}");
    let _ = writeln!(out, "address=OPPW4.exe+0x{:x} (0x{address:x}) base=0x{base:x}", address - base);
    let params = ptr_read::<u32>(record as usize + 0x18);
    if (code == 0xc000_0005 || code == 0xc000_0006) && params >= 2 {
        let kind = ptr_read::<usize>(record as usize + 0x20);
        let target = ptr_read::<usize>(record as usize + 0x28);
        let access = match kind {
            0 => "read",
            1 => "write",
            8 => "execute",
            _ => "unknown",
        };
        let _ = writeln!(out, "access={access} target=0x{target:x}");
    }
    let _ = writeln!(out, "\nregisters:");
    for (reg, offset) in REGISTERS {
        let value = ptr_read::<usize>(context as usize + offset);
        let _ = write!(out, "{reg:>4}=0x{value:016x}");
        if (base..base + size).contains(&value) {
            let _ = write!(out, " OPPW4.exe+0x{:x}", value - base);
        }
        let _ = writeln!(out);
    }
    let _ = writeln!(out, "eflags=0x{:08x}", ptr_read::<u32>(context as usize + CONTEXT_EFLAGS));

    let rsp = ptr_read::<usize>(context as usize + 0x98);
    let _ = writeln!(out, "\nstack scan (qwords from rsp that point into OPPW4.exe):");
    let mut hits = 0;
    let mut at = rsp;
    while at < rsp + STACK_SCAN_BYTES && hits < STACK_HITS {
        let Some(value) = read_u64(at) else { break };
        let value = value as usize;
        if (base + 0x1000..base + size).contains(&value) {
            let _ = writeln!(out, "  [rsp+0x{:03x}] OPPW4.exe+0x{:x}", at - rsp, value - base);
            hits += 1;
        }
        at += 8;
    }

    let owner = OWNER.load(Ordering::Relaxed);
    let character = CHARACTER.load(Ordering::Relaxed);
    let _ = writeln!(out, "\nplayer:");
    let _ = writeln!(out, "owner=0x{owner:x} move={}", opt(player_move()));
    if character != u64::MAX {
        let _ = writeln!(out, "runtime={} alt={}", (character >> 16) & 0xffff, character & 0xffff);
    }
    let slots = slot_ids(owner);
    let _ = writeln!(out, "slots={},{},{}", opt(slots[0]), opt(slots[1]), opt(slots[2]));
    let _ = writeln!(out, "held_now={}", opt(read_u32(base + HELD_RVA)));

    let now = GetTickCount64() & 0xffff_ffff;
    let next = PAD_NEXT.load(Ordering::Relaxed);
    let _ = writeln!(out, "\npad held mask changes, last {} ms (ms before crash, mask):", PAD_HISTORY_MS);
    let count = next.min(RING);
    for back in (1..=count).rev() {
        let entry = PAD[(next - back) % RING].load(Ordering::Relaxed);
        let tick = entry >> 32;
        let age = now.wrapping_sub(tick) & 0xffff_ffff;
        if age <= PAD_HISTORY_MS {
            let _ = writeln!(out, "  -{age:>5} 0x{:08x}", entry & 0xffff_ffff);
        }
    }
}

unsafe fn write_file(bytes: &[u8], time: &SystemTime) {
    let Some(dir) = LOG_DIR.get() else { return };
    let mut name = [0u16; 1024];
    let mut stamp = [0u8; 64];
    let mut stamp_out = Buffer { bytes: &mut stamp, len: 0 };
    let _ = write!(
        stamp_out,
        "crash-{:04}{:02}{:02}-{:02}{:02}{:02}-{:03}.txt",
        time.year, time.month, time.day, time.hour, time.minute, time.second, time.milliseconds
    );
    let stamp_len = stamp_out.len;
    if dir.len() + stamp_len + 1 > name.len() {
        return;
    }
    name[..dir.len()].copy_from_slice(dir);
    for (index, byte) in stamp[..stamp_len].iter().enumerate() {
        name[dir.len() + index] = u16::from(*byte);
    }
    const GENERIC_WRITE: u32 = 0x4000_0000;
    const CREATE_ALWAYS: u32 = 2;
    const FILE_ATTRIBUTE_NORMAL: u32 = 0x80;
    let file = CreateFileW(name.as_ptr(), GENERIC_WRITE, 1, std::ptr::null_mut(), CREATE_ALWAYS, FILE_ATTRIBUTE_NORMAL, std::ptr::null_mut());
    if file.is_null() || file as isize == -1 {
        return;
    }
    let mut written = 0u32;
    WriteFile(file, bytes.as_ptr(), bytes.len() as u32, &mut written, std::ptr::null_mut());
    CloseHandle(file);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_buffer_truncates_instead_of_failing() {
        let mut bytes = [0u8; 8];
        let mut out = Buffer { bytes: &mut bytes, len: 0 };
        let _ = write!(out, "0123456789");
        assert_eq!(out.len, 8);
        assert_eq!(&bytes, b"01234567");
    }

    #[test]
    fn the_pad_ring_packs_tick_and_mask() {
        push_pad(0x1_2345_6789, 0xabcd);
        let at = (PAD_NEXT.load(Ordering::Relaxed) - 1) % RING;
        let entry = PAD[at].load(Ordering::Relaxed);
        assert_eq!(entry >> 32, 0x2345_6789);
        assert_eq!(entry & 0xffff_ffff, 0xabcd);
    }
}
