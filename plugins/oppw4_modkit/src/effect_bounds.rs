//! Raises OPPW4.exe's hard-coded effect-table sizes to the row counts of the served LINKDATA.
//!
//! NE = entry 3360 rows, NR = max(entry 3359 rows, entry 32 section 2 rows). Objects O1-O3 grow in place and
//! their trailing fields move; O4 and O5 move their NR-sized array to the tail of a larger allocation.

use std::sync::OnceLock;

use plugin_sdk::OwnedHostApi;

use crate::{linkdata, log};

pub(crate) const VANILLA_NR: u32 = 0x91e;
pub(crate) const VANILLA_NE: u32 = 0x5f22;
#[cfg(test)]
const IMAGE_BASE: u64 = 0x1_4000_0000;
const O2_GLOBAL_RVA: usize = 0x1eba7e8;
const O3_GLOBAL_RVA: usize = 0x1eba7f8;
const O4_OWNER_GLOBAL_RVA: usize = 0x1eba740;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Counts {
    pub(crate) nr: u32,
    pub(crate) ne: u32,
}

impl Counts {
    pub(crate) const VANILLA: Counts = Counts { nr: VANILLA_NR, ne: VANILLA_NE };
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Kind {
    Check,
    AllocSize,
    LoopEnd,
    ArrayOffset,
    FieldShift,
    Sentinel,
    Dead,
}

impl Kind {
    #[cfg(test)]
    fn name(self) -> &'static str {
        match self {
            Kind::Check => "check",
            Kind::AllocSize => "alloc size",
            Kind::LoopEnd => "loop end",
            Kind::ArrayOffset => "array offset",
            Kind::FieldShift => "field shift",
            Kind::Sentinel => "sentinel",
            Kind::Dead => "dead",
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Formula {
    Nr,
    NrMinus1,
    Ne,
    NrBytes4,
    NrBytes8,
    NrBytes32,
    O1LoopA,
    O1OffB,
    O1OffC,
    O1Size,
    O2F123e8,
    O2F123f0,
    O2Size,
    O3End,
    O3Group0,
    O3Group1,
    O3Group2,
    O3Size,
    O3Memset,
    O4Array,
    O4Size,
    O5Array0,
    O5Array4,
    O5Loop,
    O5Size,
}

fn align8(value: u64) -> u64 {
    (value + 7) & !7
}

fn ceil_div(value: u64, by: u64) -> u64 {
    value.div_ceil(by)
}

impl Formula {
    pub(crate) fn eval(self, counts: Counts) -> u64 {
        let nr = u64::from(counts.nr);
        let ne = u64::from(counts.ne);
        let grown = counts.nr != VANILLA_NR;
        let o1_b = align8(4 * nr);
        let o1_c = align8(o1_b + 4 * ne);
        let o2_shift = 0x20 * (nr - u64::from(VANILLA_NR));
        let o3_g = align8(0x20 + 4 * nr);
        let o4_array = if grown { 0x7ae00 } else { 0x1d30 };
        let o5_array = if grown { 0xaa20 } else { 0x6120 };
        let o5_loop = ceil_div(8 * nr - 0x30, 0x40);
        match self {
            Formula::Nr => nr,
            Formula::NrMinus1 => nr - 1,
            Formula::Ne => ne,
            Formula::NrBytes4 => 4 * nr,
            Formula::NrBytes8 => 8 * nr,
            Formula::NrBytes32 => 0x20 * nr,
            Formula::O1LoopA => ceil_div(4 * nr - 0x38, 0x40),
            Formula::O1OffB => o1_b,
            Formula::O1OffC => o1_c,
            Formula::O1Size => o1_c + 0x468,
            Formula::O2F123e8 => 0x123e8 + o2_shift,
            Formula::O2F123f0 => 0x123f0 + o2_shift,
            Formula::O2Size => 0x123f8 + o2_shift,
            Formula::O3End => 0x20 + 4 * nr,
            Formula::O3Group0 => o3_g,
            Formula::O3Group1 => o3_g + 0x20,
            Formula::O3Group2 => o3_g + 0x40,
            Formula::O3Size => o3_g + 0x60,
            Formula::O3Memset => o3_g + 0x40,
            Formula::O4Array => o4_array,
            Formula::O4Size => {
                if grown {
                    0x7ae00 + 8 * nr
                } else {
                    0x7ae00
                }
            }
            Formula::O5Array0 => o5_array,
            Formula::O5Array4 => o5_array + 4,
            Formula::O5Loop => o5_loop,
            Formula::O5Size => {
                if grown {
                    0xaa20 + (8 * nr).max(0x40 * o5_loop + 0x30)
                } else {
                    0xaa20
                }
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn describe(self) -> &'static str {
        match self {
            Formula::Nr => "NR",
            Formula::NrMinus1 => "NR-1",
            Formula::Ne => "NE",
            Formula::NrBytes4 => "4*NR",
            Formula::NrBytes8 => "8*NR",
            Formula::NrBytes32 => "0x20*NR",
            Formula::O1LoopA => "ceil((4*NR-0x38)/0x40)",
            Formula::O1OffB => "B = align8(4*NR)",
            Formula::O1OffC => "C = align8(B+4*NE)",
            Formula::O1Size => "C+0x468",
            Formula::O2F123e8 => "0x123e8+0x20*(NR-0x91e)",
            Formula::O2F123f0 => "0x123f0+0x20*(NR-0x91e)",
            Formula::O2Size => "0x123f8+0x20*(NR-0x91e)",
            Formula::O3End => "0x20+4*NR",
            Formula::O3Group0 => "G = align8(0x20+4*NR)",
            Formula::O3Group1 => "G+0x20",
            Formula::O3Group2 => "G+0x40",
            Formula::O3Size => "G+0x60",
            Formula::O3Memset => "G+0x40 (size-0x20)",
            Formula::O4Array => "NR>0x91e ? 0x7ae00 : 0x1d30",
            Formula::O4Size => "NR>0x91e ? 0x7ae00+8*NR : 0x7ae00",
            Formula::O5Array0 => "A = NR>0x91e ? 0xaa20 : 0x6120",
            Formula::O5Array4 => "A+4",
            Formula::O5Loop => "L = ceil((8*NR-0x30)/0x40)",
            Formula::O5Size => "NR>0x91e ? 0xaa20+max(8*NR, 0x40*L+0x30) : 0xaa20",
        }
    }
}

#[derive(Debug)]
#[cfg_attr(not(test), allow(dead_code))]
pub(crate) struct Site {
    pub(crate) rva: usize,
    pub(crate) function: usize,
    pub(crate) object: &'static str,
    pub(crate) kind: Kind,
    pub(crate) bytes: &'static [u8],
    pub(crate) at: usize,
    pub(crate) width: usize,
    pub(crate) formula: Formula,
    pub(crate) text: &'static str,
}

impl Site {
    pub(crate) fn old(&self) -> u32 {
        u32::from_le_bytes(self.bytes[self.at..self.at + 4].try_into().unwrap())
    }

    fn patched(&self, value: u32) -> Vec<u8> {
        let mut bytes = self.bytes.to_vec();
        bytes[self.at..self.at + self.width].copy_from_slice(&value.to_le_bytes());
        bytes
    }
}

const fn site(
    rva: usize,
    function: usize,
    object: &'static str,
    kind: Kind,
    bytes: &'static [u8],
    at: usize,
    formula: Formula,
    text: &'static str,
) -> Site {
    Site { rva, function, object, kind, bytes, at, width: 4, formula, text }
}

pub(crate) static SITES: &[Site] = &[
    site(0x1277650, 0x1277620, "O1", Kind::AllocSize, &[0xba, 0x68, 0xa5, 0x01, 0x00], 1, Formula::O1Size, "mov edx,0x1a568"),
    site(0x1277df5, 0x1277dc0, "O1", Kind::AllocSize, &[0xba, 0x68, 0xa5, 0x01, 0x00], 1, Formula::O1Size, "mov edx,0x1a568"),
    site(0x12b2d8e, 0x12b2c30, "O1", Kind::AllocSize, &[0xba, 0x68, 0xa5, 0x01, 0x00], 1, Formula::O1Size, "mov edx,0x1a568"),
    site(0x1277672, 0x1277620, "O1", Kind::LoopEnd, &[0xb9, 0x91, 0x00, 0x00, 0x00], 1, Formula::O1LoopA, "mov ecx,0x91"),
    site(0x1277e17, 0x1277dc0, "O1", Kind::LoopEnd, &[0xb9, 0x91, 0x00, 0x00, 0x00], 1, Formula::O1LoopA, "mov ecx,0x91"),
    site(0x12b2da5, 0x12b2c30, "O1", Kind::LoopEnd, &[0xba, 0x91, 0x00, 0x00, 0x00], 1, Formula::O1LoopA, "mov edx,0x91"),
    site(0x12776c4, 0x1277620, "O1", Kind::FieldShift, &[0x48, 0x8d, 0xbe, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rdi,[rsi+0x2478]"),
    site(0x12776d4, 0x1277620, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x8e, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rcx,[rsi+0x2478]"),
    site(0x12776e0, 0x1277620, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x96, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rdx,[rsi+0x2478]"),
    site(0x1277e64, 0x1277dc0, "O1", Kind::FieldShift, &[0x48, 0x8d, 0xb5, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rsi,[rbp+0x2478]"),
    site(0x12b2df4, 0x12b2c30, "O1", Kind::FieldShift, &[0x48, 0x8d, 0xb8, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rdi,[rax+0x2478]"),
    site(0x12b2e08, 0x12b2c30, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x8d, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rcx,[rbp+0x2478]"),
    site(0x12b2e14, 0x12b2c30, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x95, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rdx,[rbp+0x2478]"),
    site(0x12776cd, 0x1277620, "O1", Kind::LoopEnd, &[0xb9, 0x22, 0x5f, 0x00, 0x00], 1, Formula::Ne, "mov ecx,0x5f22"),
    site(0x1277e70, 0x1277dc0, "O1", Kind::LoopEnd, &[0xb9, 0x22, 0x5f, 0x00, 0x00], 1, Formula::Ne, "mov ecx,0x5f22"),
    site(0x12b2dfd, 0x12b2c30, "O1", Kind::LoopEnd, &[0xb9, 0x22, 0x5f, 0x00, 0x00], 1, Formula::Ne, "mov ecx,0x5f22"),
    site(0x1277ec0, 0x1277dc0, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x85, 0x00, 0xa1, 0x01, 0x00], 3, Formula::O1OffC, "lea rax,[rbp+0x1a100]"),
    site(0x1277f1f, 0x1277dc0, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x95, 0x00, 0xa1, 0x01, 0x00], 3, Formula::O1OffC, "lea rdx,[rbp+0x1a100]"),
    site(0x1277f40, 0x1277dc0, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x95, 0x00, 0xa1, 0x01, 0x00], 3, Formula::O1OffC, "lea rdx,[rbp+0x1a100]"),
    site(0x1277f8d, 0x1277dc0, "O1", Kind::FieldShift, &[0x8b, 0xbc, 0x95, 0x00, 0xa1, 0x01, 0x00], 3, Formula::O1OffC, "mov edi,DWORD PTR [rbp+rdx*4+0x1a100]"),
    site(0x12b2e23, 0x12b2c30, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x85, 0x00, 0xa1, 0x01, 0x00], 3, Formula::O1OffC, "lea rax,[rbp+0x1a100]"),
    site(0x12b2e6d, 0x12b2c30, "O1", Kind::FieldShift, &[0x48, 0x8d, 0x95, 0x00, 0xa1, 0x01, 0x00], 3, Formula::O1OffC, "lea rdx,[rbp+0x1a100]"),
    site(0x12b2ebd, 0x12b2c30, "O1", Kind::FieldShift, &[0x44, 0x8b, 0x84, 0xbd, 0x00, 0xa1, 0x01, 0x00], 4, Formula::O1OffC, "mov r8d,DWORD PTR [rbp+rdi*4+0x1a100]"),
    site(0x1277fe0, 0x1277dc0, "O1", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x1277fe8, 0x1277dc0, "O1", Kind::Check, &[0x48, 0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rcx,0x91e"),
    site(0x12b2f12, 0x12b2c30, "O1", Kind::Sentinel, &[0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp edx,0x91e"),
    site(0x12b2f1a, 0x12b2c30, "O1", Kind::Check, &[0x48, 0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rdx,0x91e"),
    site(0x1279fbd, 0x1279ef0, "O1", Kind::Check, &[0x48, 0x81, 0xfa, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp rdx,0x5f22"),
    site(0x127a0b6, 0x127a010, "O1", Kind::Check, &[0x48, 0x81, 0xf9, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp rcx,0x5f22"),
    site(0x127a173, 0x127a100, "O1", Kind::Check, &[0x49, 0x81, 0xf8, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp r8,0x5f22"),
    site(0x127a18d, 0x127a100, "O1", Kind::Check, &[0x48, 0x81, 0xf9, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp rcx,0x5f22"),
    site(0x127a255, 0x127a200, "O1", Kind::Check, &[0x48, 0x3d, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "cmp rax,0x5f22"),
    site(0x127a268, 0x127a200, "O1", Kind::Check, &[0x48, 0x3d, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "cmp rax,0x5f22"),
    site(0x127a27b, 0x127a200, "O1", Kind::Check, &[0x49, 0x81, 0xf9, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp r9,0x5f22"),
    site(0x127a295, 0x127a200, "O1", Kind::Check, &[0x48, 0x3d, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "cmp rax,0x5f22"),
    site(0x127a2a4, 0x127a200, "O1", Kind::Check, &[0x48, 0x3d, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "cmp rax,0x5f22"),
    site(0x127a2b7, 0x127a200, "O1", Kind::Check, &[0x49, 0x81, 0xf9, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp r9,0x5f22"),
    site(0x127a3a7, 0x127a330, "O1", Kind::Check, &[0x48, 0x3d, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "cmp rax,0x5f22"),
    site(0x127a42e, 0x127a3f0, "O1", Kind::Check, &[0x48, 0x81, 0xf9, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp rcx,0x5f22"),
    site(0x127a4c0, 0x127a470, "O1", Kind::Check, &[0x49, 0x81, 0xf9, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp r9,0x5f22"),
    site(0x127a543, 0x127a470, "O1", Kind::LoopEnd, &[0x41, 0x81, 0xf8, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp r8d,0x5f22"),
    site(0x127a521, 0x127a470, "O1", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x127a529, 0x127a470, "O1", Kind::Check, &[0x48, 0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rcx,0x91e"),
    site(0x127a5ce, 0x127a590, "O1", Kind::Sentinel, &[0xb8, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov eax,0x91e"),
    site(0x127a5dd, 0x127a590, "O1", Kind::Check, &[0x48, 0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rcx,0x91e"),
    site(0x127a64f, 0x127a610, "O1", Kind::Check, &[0x48, 0x81, 0xff, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rdi,0x91e"),
    site(0x127a695, 0x127a610, "O1", Kind::Check, &[0x81, 0xfb, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ebx,0x91e"),
    site(0x127a6b5, 0x127a610, "O1", Kind::Check, &[0x48, 0x81, 0xfd, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rbp,0x91e"),
    site(0x127a732, 0x127a610, "O1", Kind::Check, &[0x41, 0x81, 0xfe, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp r14d,0x91e"),
    site(0x127a763, 0x127a610, "O1", Kind::Check, &[0x49, 0x81, 0xfe, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp r14,0x91e"),
    site(0x127a8bc, 0x127a610, "O1", Kind::Check, &[0x81, 0xfd, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ebp,0x91e"),
    site(0x15e50b8, 0x15e47a0, "O2", Kind::AllocSize, &[0xba, 0xf8, 0x23, 0x01, 0x00], 1, Formula::O2Size, "mov edx,0x123f8"),
    site(0x2b458a, 0x2b4550, "O2", Kind::AllocSize, &[0xba, 0xf8, 0x23, 0x01, 0x00], 1, Formula::O2Size, "mov edx,0x123f8"),
    site(0x2b4dba, 0x2b4d80, "O2", Kind::AllocSize, &[0xba, 0xf8, 0x23, 0x01, 0x00], 1, Formula::O2Size, "mov edx,0x123f8"),
    site(0x2b5aaa, 0x2b5a70, "O2", Kind::AllocSize, &[0xba, 0xf8, 0x23, 0x01, 0x00], 1, Formula::O2Size, "mov edx,0x123f8"),
    site(0x2b5360, 0x2b5330, "O2", Kind::AllocSize, &[0x41, 0xb8, 0xc0, 0x23, 0x01, 0x00], 2, Formula::NrBytes32, "mov r8d,0x123c0"),
    site(0x170dfe, 0x170dc0, "O2", Kind::LoopEnd, &[0x48, 0x8d, 0xb7, 0xc0, 0x23, 0x01, 0x00], 3, Formula::NrBytes32, "lea rsi,[rdi+0x123c0]"),
    site(0x2b4579, 0x2b4550, "O2", Kind::LoopEnd, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x2b45fd, 0x2b45e0, "O2", Kind::LoopEnd, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x2b462d, 0x2b4610, "O2", Kind::LoopEnd, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x2b4da9, 0x2b4d80, "O2", Kind::LoopEnd, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x2b538d, 0x2b5330, "O2", Kind::LoopEnd, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x2b5a99, 0x2b5a70, "O2", Kind::LoopEnd, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x170868, 0x170830, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x85, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rax,QWORD PTR [rbp+0x123e8]"),
    site(0x1708e2, 0x170830, "O2", Kind::FieldShift, &[0x48, 0x8b, 0xb5, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rsi,QWORD PTR [rbp+0x123e8]"),
    site(0x170901, 0x170830, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x85, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rax,QWORD PTR [rbp+0x123e8]"),
    site(0x170998, 0x170998, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x8d, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rcx,QWORD PTR [rbp+0x123e8]"),
    site(0x170b3c, 0x170af0, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x85, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rax,QWORD PTR [rbp+0x123e8]"),
    site(0x170c1e, 0x170af0, "O2", Kind::FieldShift, &[0x48, 0x8b, 0xbd, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rdi,QWORD PTR [rbp+0x123e8]"),
    site(0x170cb3, 0x170af0, "O2", Kind::FieldShift, &[0x48, 0x8b, 0xbd, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rdi,QWORD PTR [rbp+0x123e8]"),
    site(0x170d35, 0x170af0, "O2", Kind::FieldShift, &[0x48, 0x8b, 0xbd, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rdi,QWORD PTR [rbp+0x123e8]"),
    site(0x170d53, 0x170af0, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x85, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rax,QWORD PTR [rbp+0x123e8]"),
    site(0x170f98, 0x170f80, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x93, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rdx,QWORD PTR [rbx+0x123e8]"),
    site(0x170fa9, 0x170f80, "O2", Kind::FieldShift, &[0x48, 0x89, 0xbb, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov QWORD PTR [rbx+0x123e8],rdi"),
    site(0x170fb0, 0x170f80, "O2", Kind::FieldShift, &[0x48, 0x8d, 0x93, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "lea rdx,[rbx+0x123e8]"),
    site(0x171196, 0x171120, "O2", Kind::FieldShift, &[0x48, 0x89, 0x86, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov QWORD PTR [rsi+0x123e8],rax"),
    site(0x1711ac, 0x171120, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x8e, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rcx,QWORD PTR [rsi+0x123e8]"),
    site(0x171400, 0x1713a0, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x8f, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rcx,QWORD PTR [rdi+0x123e8]"),
    site(0x17159f, 0x171440, "O2", Kind::FieldShift, &[0x48, 0x8b, 0x8b, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov rcx,QWORD PTR [rbx+0x123e8]"),
    site(0x2b53a3, 0x2b5330, "O2", Kind::FieldShift, &[0x48, 0x89, 0xb7, 0xe8, 0x23, 0x01, 0x00], 3, Formula::O2F123e8, "mov QWORD PTR [rdi+0x123e8],rsi"),
    site(0x170b0d, 0x170af0, "O2", Kind::FieldShift, &[0x83, 0xb9, 0xf0, 0x23, 0x01, 0x00, 0x00], 2, Formula::O2F123f0, "cmp DWORD PTR [rcx+0x123f0],0x0"),
    site(0x170b32, 0x170af0, "O2", Kind::FieldShift, &[0xc7, 0x85, 0xf0, 0x23, 0x01, 0x00, 0x01, 0x00, 0x00, 0x00], 2, Formula::O2F123f0, "mov DWORD PTR [rbp+0x123f0],0x1"),
    site(0x170d95, 0x170af0, "O2", Kind::FieldShift, &[0x44, 0x89, 0xbd, 0xf0, 0x23, 0x01, 0x00], 3, Formula::O2F123f0, "mov DWORD PTR [rbp+0x123f0],r15d"),
    site(0x2b53aa, 0x2b5330, "O2", Kind::FieldShift, &[0x89, 0xb7, 0xf0, 0x23, 0x01, 0x00], 2, Formula::O2F123f0, "mov DWORD PTR [rdi+0x123f0],esi"),
    site(0x12a4f95, 0x12a4f88, "O3", Kind::AllocSize, &[0xba, 0xf8, 0x24, 0x00, 0x00], 1, Formula::O3Size, "mov edx,0x24f8"),
    site(0x12a4fd0, 0x12a4f88, "O3", Kind::AllocSize, &[0x41, 0xb8, 0xd8, 0x24, 0x00, 0x00], 2, Formula::O3Memset, "mov r8d,0x24d8"),
    site(0x12a41ed, 0x12a41c0, "O3", Kind::FieldShift, &[0x48, 0x8d, 0x99, 0x98, 0x24, 0x00, 0x00], 3, Formula::O3Group0, "lea rbx,[rcx+0x2498]"),
    site(0x12a43d5, 0x12a4370, "O3", Kind::FieldShift, &[0x4c, 0x8d, 0xb9, 0x98, 0x24, 0x00, 0x00], 3, Formula::O3Group0, "lea r15,[rcx+0x2498]"),
    site(0x12a4252, 0x12a41c0, "O3", Kind::FieldShift, &[0x49, 0x8d, 0x9f, 0xb8, 0x24, 0x00, 0x00], 3, Formula::O3Group1, "lea rbx,[r15+0x24b8]"),
    site(0x12a4cd8, 0x12a4cd0, "O3", Kind::FieldShift, &[0x4c, 0x8b, 0x91, 0xb8, 0x24, 0x00, 0x00], 3, Formula::O3Group1, "mov r10,QWORD PTR [rcx+0x24b8]"),
    site(0x12a430c, 0x12a41c0, "O3", Kind::FieldShift, &[0x49, 0x8d, 0x9f, 0xd8, 0x24, 0x00, 0x00], 3, Formula::O3Group2, "lea rbx,[r15+0x24d8]"),
    site(0x12a4ca0, 0x12a4ca0, "O3", Kind::FieldShift, &[0x4c, 0x8b, 0x81, 0xd8, 0x24, 0x00, 0x00], 3, Formula::O3Group2, "mov r8,QWORD PTR [rcx+0x24d8]"),
    site(0x15fb91c, 0x15fb8d2, "O3", Kind::FieldShift, &[0x48, 0x8b, 0x91, 0xd8, 0x24, 0x00, 0x00], 3, Formula::O3Group2, "mov rdx,QWORD PTR [rcx+0x24d8]"),
    site(0x12a6173, 0x12a5d50, "O3", Kind::Check, &[0x48, 0x81, 0xff, 0x98, 0x24, 0x00, 0x00], 3, Formula::O3End, "cmp rdi,0x2498"),
    site(0x12a4941, 0x12a4937, "O3", Kind::LoopEnd, &[0x48, 0x8d, 0x88, 0x78, 0x24, 0x00, 0x00], 3, Formula::NrBytes4, "lea rcx,[rax+0x2478]"),
    site(0x12a493b, 0x12a4937, "O3", Kind::LoopEnd, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x12a4a1d, 0x12a4937, "O3", Kind::Check, &[0x81, 0xf9, 0x1d, 0x09, 0x00, 0x00], 2, Formula::NrMinus1, "cmp ecx,0x91d"),
    site(0x12a4a28, 0x12a4937, "O3", Kind::Check, &[0x48, 0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rcx,0x91e"),
    site(0x12a4a3b, 0x12a4937, "O3", Kind::Check, &[0x48, 0x3d, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp rax,0x91e"),
    site(0x12a4caf, 0x12a4caf, "O3", Kind::Check, &[0xb8, 0x22, 0x5f, 0x00, 0x00], 1, Formula::Ne, "mov eax,0x5f22"),
    site(0x15fb928, 0x15fb8d2, "O3", Kind::Check, &[0xb9, 0x22, 0x5f, 0x00, 0x00], 1, Formula::Ne, "mov ecx,0x5f22"),
    site(0x12f4752, 0x12f4640, "O4", Kind::AllocSize, &[0xba, 0x00, 0xae, 0x07, 0x00], 1, Formula::O4Size, "mov edx,0x7ae00"),
    site(0xbc299, 0xbc260, "O4", Kind::AllocSize, &[0xba, 0x00, 0xae, 0x07, 0x00], 1, Formula::O4Size, "mov edx,0x7ae00"),
    site(0x12a4645, 0x12a4370, "O4", Kind::ArrayOffset, &[0x48, 0x8b, 0x84, 0xc1, 0x30, 0x1d, 0x00, 0x00], 4, Formula::O4Array, "mov rax,QWORD PTR [rcx+rax*8+0x1d30]"),
    site(0x130263c, 0x130257a, "O4", Kind::ArrayOffset, &[0x4c, 0x8b, 0x94, 0xc7, 0x30, 0x1d, 0x00, 0x00], 4, Formula::O4Array, "mov r10,QWORD PTR [rdi+rax*8+0x1d30]"),
    site(0x138c824, 0x138c7d0, "O4", Kind::ArrayOffset, &[0x48, 0x8b, 0xac, 0xc1, 0x30, 0x1d, 0x00, 0x00], 4, Formula::O4Array, "mov rbp,QWORD PTR [rcx+rax*8+0x1d30]"),
    site(0x130214f, 0x13020f0, "O4", Kind::ArrayOffset, &[0x48, 0x8d, 0x81, 0x30, 0x1d, 0x00, 0x00], 3, Formula::O4Array, "lea rax,[rcx+0x1d30]"),
    site(0x13037d6, 0x13036e0, "O4", Kind::ArrayOffset, &[0x48, 0x8d, 0x91, 0x30, 0x1d, 0x00, 0x00], 3, Formula::O4Array, "lea rdx,[rcx+0x1d30]"),
    site(0x130371b, 0x13036e0, "O4", Kind::Check, &[0xc7, 0x81, 0x28, 0x66, 0x00, 0x00, 0x1e, 0x09, 0x00, 0x00], 6, Formula::Nr, "mov DWORD PTR [rcx+0x6628],0x91e"),
    site(0x130215a, 0x13020f0, "O4", Kind::Check, &[0xc7, 0x45, 0x88, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "mov DWORD PTR [rbp-0x78],0x91e"),
    site(0x13037e9, 0x13036e0, "O4", Kind::LoopEnd, &[0x3d, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "cmp eax,0x91e"),
    site(0x12a4612, 0x12a4370, "O4", Kind::Check, &[0x81, 0xfa, 0x1d, 0x09, 0x00, 0x00], 2, Formula::NrMinus1, "cmp edx,0x91d"),
    site(0x12a4621, 0x12a4370, "O4", Kind::Sentinel, &[0xba, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov edx,0x91e"),
    site(0x12a463b, 0x12a4370, "O4", Kind::Check, &[0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp edx,0x91e"),
    site(0x1302630, 0x130257a, "O4", Kind::Check, &[0x41, 0x81, 0xfe, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp r14d,0x91e"),
    site(0x138c81d, 0x138c7d0, "O4", Kind::Check, &[0x3d, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "cmp eax,0x91e"),
    site(0x138c83e, 0x138c7d0, "O4", Kind::Check, &[0x3d, 0x1d, 0x09, 0x00, 0x00], 1, Formula::NrMinus1, "cmp eax,0x91d"),
    site(0x138c84c, 0x138c7d0, "O4", Kind::Check, &[0x48, 0x3d, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp rax,0x91e"),
    site(0x12a2da0, 0x12a2d50, "O5", Kind::AllocSize, &[0xba, 0x20, 0xaa, 0x00, 0x00], 1, Formula::O5Size, "mov edx,0xaa20"),
    site(0x12a5d00, 0x12a5ce0, "O5", Kind::AllocSize, &[0xba, 0x20, 0xaa, 0x00, 0x00], 1, Formula::O5Size, "mov edx,0xaa20"),
    site(0x763e8, 0x763d0, "O5", Kind::AllocSize, &[0xba, 0x20, 0xaa, 0x00, 0x00], 1, Formula::O5Size, "mov edx,0xaa20"),
    site(0x12a5a84, 0x12a5a84, "O5", Kind::ArrayOffset, &[0x83, 0x84, 0xce, 0x24, 0x61, 0x00, 0x00, 0xff], 3, Formula::O5Array4, "add DWORD PTR [rsi+rcx*8+0x6124],0xffffffff"),
    site(0x12a5a8c, 0x12a5a84, "O5", Kind::ArrayOffset, &[0x8b, 0x84, 0xce, 0x24, 0x61, 0x00, 0x00], 3, Formula::O5Array4, "mov eax,DWORD PTR [rsi+rcx*8+0x6124]"),
    site(0x12a5a97, 0x12a5a84, "O5", Kind::ArrayOffset, &[0x89, 0x84, 0xce, 0x24, 0x61, 0x00, 0x00], 3, Formula::O5Array4, "mov DWORD PTR [rsi+rcx*8+0x6124],eax"),
    site(0x12a6f04, 0x12a6ede, "O5", Kind::ArrayOffset, &[0x42, 0x8b, 0x8c, 0xe5, 0x24, 0x61, 0x00, 0x00], 4, Formula::O5Array4, "mov ecx,DWORD PTR [rbp+r12*8+0x6124]"),
    site(0x12a7232, 0x12a6ede, "O5", Kind::ArrayOffset, &[0x42, 0xff, 0x84, 0xe5, 0x24, 0x61, 0x00, 0x00], 4, Formula::O5Array4, "inc DWORD PTR [rbp+r12*8+0x6124]"),
    site(0x12a6f15, 0x12a6ede, "O5", Kind::ArrayOffset, &[0x42, 0x8b, 0x84, 0xe5, 0x20, 0x61, 0x00, 0x00], 4, Formula::O5Array0, "mov eax,DWORD PTR [rbp+r12*8+0x6120]"),
    site(0x12a5bf5, 0x12a5b90, "O5", Kind::ArrayOffset, &[0x48, 0x8d, 0x9f, 0x20, 0x61, 0x00, 0x00], 3, Formula::O5Array0, "lea rbx,[rdi+0x6120]"),
    site(0x12a6112, 0x12a5d50, "O5", Kind::ArrayOffset, &[0x48, 0x81, 0xc3, 0x20, 0x61, 0x00, 0x00], 3, Formula::O5Array0, "add rbx,0x6120"),
    site(0x12a5c0d, 0x12a5b90, "O5", Kind::AllocSize, &[0x41, 0xb8, 0xf0, 0x48, 0x00, 0x00], 2, Formula::NrBytes8, "mov r8d,0x48f0"),
    site(0x12a5c4d, 0x12a5b90, "O5", Kind::LoopEnd, &[0xb8, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov eax,0x91e"),
    site(0x12a612b, 0x12a5d50, "O5", Kind::LoopEnd, &[0xba, 0x23, 0x01, 0x00, 0x00], 1, Formula::O5Loop, "mov edx,0x123"),
    site(0x12a61b7, 0x12a5d50, "O5", Kind::LoopEnd, &[0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp edx,0x91e"),
    site(0x12a5a6e, 0x12a59a0, "O5", Kind::Check, &[0x48, 0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rcx,0x91e"),
    site(0x12a6ec8, 0x12a6e50, "O5", Kind::Check, &[0x49, 0x81, 0xfc, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp r12,0x91e"),
    site(0x12a60a9, 0x12a5d50, "O6", Kind::AllocSize, &[0xc7, 0x45, 0xd8, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "mov DWORD PTR [rbp-0x28],0x91e"),
    site(0x1276a9b, 0x1276970, "-", Kind::Check, &[0x05, 0x1d, 0x09, 0x00, 0x00], 1, Formula::NrMinus1, "add eax,0x91d"),
    site(0x1276ac6, 0x1276970, "-", Kind::Check, &[0xba, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov edx,0x91e"),
    site(0x1276b34, 0x1276970, "-", Kind::Check, &[0x48, 0x81, 0xff, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rdi,0x91e"),
    site(0x12a275e, 0x12a2750, "-", Kind::Check, &[0x48, 0x3d, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp rax,0x91e"),
    site(0x12a294f, 0x12a2870, "-", Kind::Sentinel, &[0xbe, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov esi,0x91e"),
    site(0x12a510f, 0x12a510f, "-", Kind::Sentinel, &[0xb8, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov eax,0x91e"),
    site(0x12a7858, 0x12a7850, "-", Kind::Check, &[0x81, 0xfb, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ebx,0x91e"),
    site(0x1332e53, 0x1332d10, "-", Kind::Check, &[0x05, 0x1d, 0x09, 0x00, 0x00], 1, Formula::NrMinus1, "add eax,0x91d"),
    site(0x1332e78, 0x1332d10, "-", Kind::Check, &[0xbd, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov ebp,0x91e"),
    site(0x1332f72, 0x1332f65, "-", Kind::Check, &[0xbd, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov ebp,0x91e"),
    site(0x1352822, 0x1352780, "-", Kind::Check, &[0x81, 0xfa, 0x1d, 0x09, 0x00, 0x00], 2, Formula::NrMinus1, "cmp edx,0x91d"),
    site(0x1352966, 0x1352870, "-", Kind::Check, &[0x81, 0xfd, 0x1d, 0x09, 0x00, 0x00], 2, Formula::NrMinus1, "cmp ebp,0x91d"),
    site(0x135319b, 0x1352d70, "-", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x1353310, 0x1352d70, "-", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x13536a6, 0x1352d70, "-", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x1353828, 0x1352d70, "-", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x13538b1, 0x1352d70, "-", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x1353941, 0x1352d70, "-", Kind::Sentinel, &[0x81, 0xf9, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp ecx,0x91e"),
    site(0x1353b83, 0x13539e0, "-", Kind::Check, &[0x41, 0x81, 0xfe, 0x1d, 0x09, 0x00, 0x00], 3, Formula::NrMinus1, "cmp r14d,0x91d"),
    site(0x1353d44, 0x1353c70, "-", Kind::Check, &[0x81, 0xfd, 0x1d, 0x09, 0x00, 0x00], 2, Formula::NrMinus1, "cmp ebp,0x91d"),
    site(0x15e61b1, 0x15e6080, "-", Kind::Check, &[0x05, 0x1d, 0x09, 0x00, 0x00], 1, Formula::NrMinus1, "add eax,0x91d"),
    site(0x15e61df, 0x15e6080, "-", Kind::Check, &[0x41, 0xbe, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r14d,0x91e"),
    site(0x15e6205, 0x15e6080, "-", Kind::Check, &[0x48, 0x81, 0xfb, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rbx,0x91e"),
    site(0x60aa7, 0x60aa0, "-", Kind::Dead, &[0x48, 0x3d, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp rax,0x91e"),
    site(0x60ada, 0x60ad0, "-", Kind::Dead, &[0xb9, 0x22, 0x5f, 0x00, 0x00], 1, Formula::Ne, "mov ecx,0x5f22"),
    site(0x611a0, 0x611a0, "-", Kind::Dead, &[0x41, 0xb8, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "mov r8d,0x5f22"),
    site(0x611c4, 0x611c0, "-", Kind::Dead, &[0x48, 0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rdx,0x91e"),
    site(0x611f0, 0x611f0, "-", Kind::Dead, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x65f97, 0x65f90, "-", Kind::Dead, &[0x49, 0x81, 0xf8, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp r8,0x91e"),
    site(0x65fc7, 0x65fc0, "-", Kind::Dead, &[0x48, 0x3d, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp rax,0x91e"),
    site(0x65ff7, 0x65ff0, "-", Kind::Dead, &[0x48, 0x3d, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "cmp rax,0x5f22"),
    site(0x66027, 0x66020, "-", Kind::Dead, &[0x49, 0x81, 0xf8, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp r8,0x5f22"),
    site(0x66057, 0x66050, "-", Kind::Dead, &[0x48, 0x3d, 0x22, 0x5f, 0x00, 0x00], 2, Formula::Ne, "cmp rax,0x5f22"),
    site(0x66134, 0x66130, "-", Kind::Dead, &[0x48, 0x81, 0xfa, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp rdx,0x5f22"),
    site(0x66164, 0x66160, "-", Kind::Dead, &[0x48, 0x81, 0xfa, 0x22, 0x5f, 0x00, 0x00], 3, Formula::Ne, "cmp rdx,0x5f22"),
    site(0x66190, 0x66190, "-", Kind::Dead, &[0xb8, 0x22, 0x5f, 0x00, 0x00], 1, Formula::Ne, "mov eax,0x5f22"),
    site(0x661a4, 0x661a0, "-", Kind::Dead, &[0x48, 0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rdx,0x91e"),
    site(0x661d0, 0x661d0, "-", Kind::Dead, &[0xb8, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov eax,0x91e"),
    site(0x76110, 0x76110, "O4", Kind::Dead, &[0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp edx,0x91e"),
    site(0x76366, 0x76360, "-", Kind::Dead, &[0xc7, 0x41, 0x08, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "mov DWORD PTR [rcx+0x8],0x91e"),
    site(0x76410, 0x76410, "-", Kind::Dead, &[0xba, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov edx,0x91e"),
    site(0x76804, 0x76800, "-", Kind::Dead, &[0x48, 0x81, 0xfa, 0x1e, 0x09, 0x00, 0x00], 3, Formula::Nr, "cmp rdx,0x91e"),
    site(0x76830, 0x76830, "-", Kind::Dead, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x7b580, 0x7b580, "-", Kind::Dead, &[0xba, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov edx,0x91e"),
    site(0x7c3b0, 0x7c3b0, "-", Kind::Dead, &[0xba, 0x1e, 0x09, 0x00, 0x00], 1, Formula::Nr, "mov edx,0x91e"),
    site(0x12bba2, 0x12bba0, "-", Kind::Dead, &[0x81, 0x39, 0x1d, 0x09, 0x00, 0x00], 2, Formula::NrMinus1, "cmp DWORD PTR [rcx],0x91d"),
    site(0x2b45cd, 0x2b45b0, "O2", Kind::Dead, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x2b4659, 0x2b4640, "O2", Kind::Dead, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x2b5aee, 0x2b5ad0, "O2", Kind::Dead, &[0x41, 0xb8, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "mov r8d,0x91e"),
    site(0x12a4e27, 0x12a4e20, "-", Kind::Dead, &[0x48, 0x3d, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp rax,0x91e"),
    site(0x12a5127, 0x12a5120, "-", Kind::Dead, &[0x48, 0x3d, 0x1e, 0x09, 0x00, 0x00], 2, Formula::Nr, "cmp rax,0x91e"),
    site(0x73890, 0x73890, "-", Kind::Dead, &[0x48, 0x8d, 0x81, 0x78, 0x24, 0x00, 0x00], 3, Formula::O1OffB, "lea rax,[rcx+0x2478]"),
    site(0x1711f0, 0x1711f0, "O2", Kind::Dead, &[0x48, 0x8d, 0x81, 0xc0, 0x23, 0x01, 0x00], 3, Formula::NrBytes32, "lea rax,[rcx+0x123c0]"),
    site(0x12a5054, 0x12a5040, "O3", Kind::Dead, &[0x41, 0xb8, 0xd8, 0x24, 0x00, 0x00], 2, Formula::O3Memset, "mov r8d,0x24d8"),
    site(0x7611a, 0x76110, "O4", Kind::Dead, &[0x48, 0x8b, 0x84, 0xc1, 0x30, 0x1d, 0x00, 0x00], 4, Formula::O4Array, "mov rax,QWORD PTR [rcx+rax*8+0x1d30]"),
];

#[derive(Debug, PartialEq, Eq)]
pub(crate) struct Write {
    pub(crate) rva: usize,
    pub(crate) old: u32,
    pub(crate) new: u32,
    pub(crate) bytes: Vec<u8>,
}

/// The writes for `counts`, or why none can be made.
pub(crate) fn plan(counts: Counts) -> Result<Vec<Write>, String> {
    if counts.nr < VANILLA_NR || counts.ne < VANILLA_NE {
        return Err(format!(
            "counts below vanilla NR=0x{:x} NE=0x{:x}",
            counts.nr, counts.ne
        ));
    }
    if counts.nr >= 0xffff {
        return Err(format!(
            "NR=0x{:x} reaches 0xffff, the empty marker of O3's u32 array and the u16 3359-row compare",
            counts.nr
        ));
    }
    if counts.ne > 0xffff {
        return Err(format!("NE=0x{:x} exceeds the u16 compare at 0x15fb92d", counts.ne));
    }
    let mut writes = Vec::new();
    for site in SITES.iter().filter(|site| site.kind != Kind::Dead) {
        let value = site.formula.eval(counts);
        let new = u32::try_from(value)
            .ok()
            .filter(|new| *new <= i32::MAX as u32)
            .ok_or_else(|| format!("rva=0x{:x} value 0x{value:x} does not fit a signed 32-bit operand", site.rva))?;
        if new != site.old() {
            writes.push(Write { rva: site.rva, old: site.old(), new, bytes: site.patched(new) });
        }
    }
    Ok(writes)
}

pub(crate) fn served_counts(bytes: &[u8]) -> Result<(u32, u32, u32), String> {
    let count_at = |payload: &[u8], at: usize, what: &str| {
        payload
            .get(at..at + 4)
            .map(|raw| u32::from_le_bytes(raw.try_into().unwrap()))
            .ok_or_else(|| format!("{what} count out of bounds at 0x{at:x}"))
    };
    let e3359 = linkdata::entry(bytes, 3359)?;
    let e3360 = linkdata::entry(bytes, 3360)?;
    let e32 = linkdata::entry(bytes, 32)?;
    let sections = count_at(&e32, 0, "entry 32 section")?;
    if sections <= 2 {
        return Err(format!("entry 32 has {sections} sections"));
    }
    let section2 = count_at(&e32, 4 + 2 * 4, "entry 32 section 2 offset")? as usize;
    Ok((
        count_at(&e3359, 0, "entry 3359")?,
        count_at(&e3360, 0, "entry 3360")?,
        count_at(&e32, section2, "entry 32 section 2")?,
    ))
}

static APPLIED: OnceLock<Counts> = OnceLock::new();

/// Called with the LINKDATA bytes the provider is about to serve.
pub(crate) fn on_served(bytes: &[u8]) {
    let (r3359, ne, r32) = match served_counts(bytes) {
        Ok(counts) => counts,
        Err(error) => {
            log::write_global(format!("effect bounds: refused reason=count read failed: {error}"));
            return;
        }
    };
    let counts = Counts { nr: r3359.max(r32), ne };
    let line = format!(
        "3359=0x{r3359:x} 32s2=0x{r32:x} NR=0x{:x} NE=0x{:x}",
        counts.nr, counts.ne
    );
    if let Some(done) = APPLIED.get() {
        if *done != counts {
            log::write_global(format!(
                "effect bounds: refused reason=already patched for NR=0x{:x} NE=0x{:x}, served counts changed to {line}",
                done.nr, done.ne
            ));
        }
        return;
    }
    if counts == Counts::VANILLA {
        log::write_global(format!("effect bounds: vanilla counts, nothing patched {line}"));
        return;
    }
    let Some(host) = log::host() else {
        return;
    };
    match apply(host, counts) {
        Ok(written) => {
            let _ = APPLIED.set(counts);
            log::write_global(format!("effect bounds: patched sites={written} {line}"));
        }
        Err(reason) => log::write_global(format!("effect bounds: refused reason={reason} {line}")),
    }
}

fn read_u64(host: &OwnedHostApi, address: usize) -> Result<u64, String> {
    let mut raw = [0u8; 8];
    host.memory()
        .read(address, &mut raw)
        .map_err(|error| format!("read at 0x{address:x} failed: {error}"))?;
    Ok(u64::from_le_bytes(raw))
}

fn objects_already_built(host: &OwnedHostApi, base: usize) -> Result<Option<&'static str>, String> {
    if read_u64(host, base + O2_GLOBAL_RVA)? != 0 {
        return Ok(Some("O2"));
    }
    if read_u64(host, base + O3_GLOBAL_RVA)? != 0 {
        return Ok(Some("O3"));
    }
    let owner = read_u64(host, base + O4_OWNER_GLOBAL_RVA)? as usize;
    if owner != 0 {
        let registry = read_u64(host, owner + 0x18)? as usize;
        if registry != 0 && read_u64(host, registry + 0x10)? != 0 {
            return Ok(Some("O4"));
        }
    }
    Ok(None)
}

fn apply(host: &OwnedHostApi, counts: Counts) -> Result<usize, String> {
    let writes = plan(counts)?;
    let base = host
        .memory()
        .module_base()
        .map_err(|error| format!("module base unavailable: {error}"))?;
    for site in SITES.iter().filter(|site| site.kind != Kind::Dead) {
        let mut bytes = vec![0u8; site.bytes.len()];
        host.memory()
            .read(base + site.rva, &mut bytes)
            .map_err(|error| format!("read at rva=0x{:x} failed: {error}", site.rva))?;
        if bytes != site.bytes {
            return Err(format!(
                "bytes differ at rva=0x{:x} want={} got={}",
                site.rva,
                hex(site.bytes),
                hex(&bytes)
            ));
        }
    }
    if let Some(object) = objects_already_built(host, base)? {
        return Err(format!("{object} is already allocated at the old size"));
    }
    for write in &writes {
        host.memory()
            .write(base + write.rva, &write.bytes)
            .map_err(|error| format!("write at rva=0x{:x} failed: {error}", write.rva))?;
        log::write_global(format!(
            "effect bounds: rva=0x{:x} old=0x{:x} new=0x{:x}",
            write.rva, write.old, write.new
        ));
    }
    Ok(writes.len())
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

#[cfg(test)]
pub(crate) fn sites_tsv() -> String {
    let mut out = String::from("rva\tfunction\tobject\tkind\toriginal instruction\tformula\tevidence\n");
    for site in SITES {
        let va = IMAGE_BASE + site.rva as u64;
        let function = IMAGE_BASE + site.function as u64;
        let listing = format!(
            "0x{va:x}: {} {}",
            site.bytes.iter().map(|b| format!("{b:02x}")).collect::<Vec<_>>().join(" "),
            site.text
        );
        let evidence = if site.kind == Kind::Dead {
            format!(
                "{listing}; not patched: function 0x{function:x} has no call/jmp/rip-relative reference and no 8-byte copy of its address in OPPW4.exe"
            )
        } else {
            listing
        };
        out.push_str(&format!(
            "0x{:x}\t0x{function:x}\t{}\t{}\t{}\t{}\t{evidence}\n",
            site.rva,
            site.object,
            site.kind.name(),
            site.text,
            site.formula.describe()
        ));
    }
    out
}

#[cfg(test)]
mod tests {
    use std::{collections::BTreeSet, env, fs};

    use super::*;

    const ONE_MORE: Counts = Counts { nr: VANILLA_NR + 1, ne: VANILLA_NE + 1 };

    #[test]
    fn every_formula_gives_the_original_operand_at_vanilla_counts() {
        for site in SITES {
            assert_eq!(site.formula.eval(Counts::VANILLA), u64::from(site.old()), "rva=0x{:x}", site.rva);
        }
        assert_eq!(plan(Counts::VANILLA).unwrap(), vec![]);
    }

    #[test]
    fn rows_are_unique_and_the_operand_lies_inside_the_instruction() {
        let mut seen = BTreeSet::new();
        for site in SITES {
            assert!(seen.insert(site.rva), "duplicate rva=0x{:x}", site.rva);
            assert_eq!(site.width, 4);
            assert!(site.at + site.width <= site.bytes.len(), "rva=0x{:x}", site.rva);
            assert!(site.text.contains(&format!("0x{:x}", site.old())), "rva=0x{:x} {}", site.rva, site.text);
        }
    }

    #[test]
    fn one_more_row_in_each_table() {
        let c = ONE_MORE;
        assert_eq!(Formula::O1OffB.eval(c), 0x2480);
        assert_eq!(Formula::O1OffC.eval(c), 0x2480 + 0x17c90);
        assert_eq!(Formula::O1Size.eval(c), 0x2480 + 0x17c90 + 0x468);
        assert_eq!(Formula::O1LoopA.eval(c), 0x92);
        assert_eq!(Formula::O2F123e8.eval(c), 0x12408);
        assert_eq!(Formula::O2F123f0.eval(c), 0x12410);
        assert_eq!(Formula::O2Size.eval(c), 0x12418);
        assert_eq!(Formula::NrBytes32.eval(c), 0x123e0);
        assert_eq!(Formula::O3End.eval(c), 0x249c);
        assert_eq!(Formula::O3Group0.eval(c), 0x24a0);
        assert_eq!(Formula::O3Size.eval(c), 0x2500);
        assert_eq!(Formula::O3Memset.eval(c), 0x24e0);
        assert_eq!(Formula::O4Array.eval(c), 0x7ae00);
        assert_eq!(Formula::O4Size.eval(c), 0x7ae00 + 0x48f8);
        assert_eq!(Formula::O5Array4.eval(c), 0xaa24);
        assert_eq!(Formula::O5Loop.eval(c), 0x124);
        assert_eq!(Formula::O5Size.eval(c), 0xaa20 + 0x4930);
        let writes = plan(c).unwrap();
        let first = writes.iter().find(|w| w.rva == 0x1279fbd).unwrap();
        assert_eq!((first.old, first.new), (0x5f22, 0x5f23));
        assert_eq!(first.bytes, [0x48, 0x81, 0xfa, 0x23, 0x5f, 0x00, 0x00]);
        assert!(writes.iter().all(|w| SITES.iter().any(|s| s.rva == w.rva && s.kind != Kind::Dead)));
    }

    #[test]
    fn only_the_grown_count_moves_its_sites() {
        let ne_only = plan(Counts { nr: VANILLA_NR, ne: VANILLA_NE + 1 }).unwrap();
        for write in &ne_only {
            let site = SITES.iter().find(|s| s.rva == write.rva).unwrap();
            assert!(
                matches!(site.formula, Formula::Ne | Formula::O1OffC | Formula::O1Size),
                "rva=0x{:x} moved with NR unchanged",
                write.rva
            );
        }
    }

    #[test]
    fn rounded_loops_stay_inside_their_allocations() {
        for nr in VANILLA_NR..VANILLA_NR + 0x50 {
            for ne in [VANILLA_NE, VANILLA_NE + 1, VANILLA_NE + 7, 0xffff] {
                let c = Counts { nr, ne };
                let o1_written = 0x40 * Formula::O1LoopA.eval(c) + 0x38;
                assert!(o1_written >= 4 * u64::from(nr));
                assert!(o1_written <= Formula::O1OffB.eval(c) + 4 * u64::from(ne));
                assert!(Formula::O1OffC.eval(c) >= Formula::O1OffB.eval(c) + 4 * u64::from(ne));
                let o5_written = 0x40 * Formula::O5Loop.eval(c) + 0x30;
                assert!(o5_written >= 8 * u64::from(nr));
                if nr != VANILLA_NR {
                    assert!(Formula::O5Array0.eval(c) + o5_written <= Formula::O5Size.eval(c));
                    assert!(Formula::O4Array.eval(c) + 8 * u64::from(nr) <= Formula::O4Size.eval(c));
                }
                assert!(Formula::O3Group0.eval(c) >= Formula::O3End.eval(c));
                assert!(Formula::O2F123e8.eval(c) >= 0x28 + 0x20 * u64::from(nr));
            }
        }
    }

    #[test]
    fn counts_out_of_range_refuse_everything() {
        assert!(plan(Counts { nr: VANILLA_NR - 1, ne: VANILLA_NE }).is_err());
        assert!(plan(Counts { nr: VANILLA_NR, ne: VANILLA_NE - 1 }).is_err());
        assert!(plan(Counts { nr: 0xffff, ne: VANILLA_NE }).is_err());
        assert!(plan(Counts { nr: VANILLA_NR, ne: 0x10000 }).is_err());
        assert!(plan(Counts { nr: 0xfffe, ne: 0xffff }).is_ok());
    }

    fn file_offset(exe: &[u8], rva: usize) -> Option<usize> {
        let u16_at = |at: usize| u16::from_le_bytes(exe[at..at + 2].try_into().unwrap()) as usize;
        let u32_at = |at: usize| u32::from_le_bytes(exe[at..at + 4].try_into().unwrap()) as usize;
        let pe = u32_at(0x3c);
        let sections = u16_at(pe + 6);
        let table = pe + 0x18 + u16_at(pe + 0x14);
        (0..sections).find_map(|i| {
            let header = table + i * 0x28;
            let (size, va, raw) = (u32_at(header + 8), u32_at(header + 12), u32_at(header + 20));
            (rva >= va && rva < va + size).then(|| raw + rva - va)
        })
    }

    #[test]
    fn every_row_matches_the_vanilla_exe() {
        let Some(path) = env::var_os("OPPW4_EXE") else {
            eprintln!("every_row_matches_the_vanilla_exe: skipped, set OPPW4_EXE to run it");
            return;
        };
        let exe = fs::read(path).unwrap();
        for site in SITES {
            let at = file_offset(&exe, site.rva).unwrap_or_else(|| panic!("rva=0x{:x} not mapped", site.rva));
            assert_eq!(&exe[at..at + site.bytes.len()], site.bytes, "rva=0x{:x}", site.rva);
        }
    }

    #[test]
    fn vanilla_linkdata_counts() {
        let Some(path) = env::var_os("OPPW4_LINKDATA_A") else {
            eprintln!("vanilla_linkdata_counts: skipped, set OPPW4_LINKDATA_A to run it");
            return;
        };
        let packed = fs::read(path).unwrap();
        let served = linkdata::rebuild_raw_with_edits(&packed, &Default::default()).unwrap();
        assert_eq!(served_counts(&served).unwrap(), (VANILLA_NR, VANILLA_NE, VANILLA_NR));
        let e32 = linkdata::entry(&served, 32).unwrap();
        assert_eq!(u32::from_le_bytes(e32[12..16].try_into().unwrap()), 0x5590);
    }

    #[test]
    fn writes_sites_tsv_when_asked() {
        let tsv = sites_tsv();
        assert_eq!(tsv.lines().count(), SITES.len() + 1);
        if let Some(path) = env::var_os("OPPW4_SITES_TSV") {
            fs::write(path, tsv).unwrap();
        }
    }
}
