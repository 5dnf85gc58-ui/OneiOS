// SPDX-License-Identifier: MIT
//! ARMv8.0 software `SIGILL` emulation for non-PAC hosts (ARMv8.3 Pointer Authentication in software-no-PAC mode,
//! ARMv8.1 LSE atomics, and ARMv8.3 RCpc `LDAPR`).
//!
//! Inactive (`is_active() == false`) on hosts that provide hardware Pointer Authentication (`XH_FEATURE_PAC`, e.g.
//! Galaxy S24 Ultra / SM8650) under the default `non-pac-emu=auto`, adding zero overhead to the hot path.
//!
//! Instruction encodings follow the Arm Architecture Reference Manual for A-profile (C4.1, C6.2) and the MIT-licensed
//! decoders/semantics in `external/iOSPlus10` (`tools/op10tool/src/a64.rs` and `2960-laurel-lse-emulation.patch`):
//! - PAC stripping uses a canonical 48-bit VA layout (bit 55 = 0 zero-extends bits 63:48; bit 55 = 1 sign-extends
//!   bits 63:48).
//! - EL0 LSE and `LDAPR` apply TBI0 (top-byte ignore, bits 63:56 cleared while preserving bit 55 so upper-half
//!   addresses remain out of bounds), check natural alignment before accessing memory, and leave all registers and PC
//!   untouched on fault.

use crate::config::NonPacEmu;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

static ACTIVE: AtomicBool = AtomicBool::new(false);
static PAC_COUNT: AtomicU64 = AtomicU64::new(0);
static LSE_COUNT: AtomicU64 = AtomicU64::new(0);
static RCPC_COUNT: AtomicU64 = AtomicU64::new(0);
static FAULT_COUNT: AtomicU64 = AtomicU64::new(0);

/// Returns whether non-PAC ARMv8.0 software `SIGILL` emulation is active for this session.
#[inline]
pub fn is_active() -> bool {
    ACTIVE.load(Ordering::Relaxed)
}

/// Sets whether non-PAC ARMv8.0 software `SIGILL` emulation is active.
pub fn set_active(active: bool) {
    ACTIVE.store(active, Ordering::Relaxed);
}

/// Resolves whether software emulation should be active given the `non-pac-emu` switch and hardware PAC support.
#[inline]
pub const fn resolve_active(mode: NonPacEmu, has_hw_pac: bool) -> bool {
    match mode {
        NonPacEmu::Auto => !has_hw_pac,
        NonPacEmu::Off => false,
        NonPacEmu::On => true,
    }
}

/// Cumulative counts of emulated traps and emulation-side memory faults.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Stats {
    pub pac: u64,
    pub lse: u64,
    pub rcpc: u64,
    pub faults: u64,
}

impl Stats {
    #[inline]
    pub const fn total_emulated(self) -> u64 {
        self.pac + self.lse + self.rcpc
    }

    #[inline]
    pub const fn any(self) -> bool {
        self.pac != 0 || self.lse != 0 || self.rcpc != 0 || self.faults != 0
    }
}

/// Reads the current cumulative emulation counters.
pub fn stats() -> Stats {
    Stats {
        pac: PAC_COUNT.load(Ordering::Relaxed),
        lse: LSE_COUNT.load(Ordering::Relaxed),
        rcpc: RCPC_COUNT.load(Ordering::Relaxed),
        faults: FAULT_COUNT.load(Ordering::Relaxed),
    }
}

/// Formats a concise lasting summary line for `s`, or `None` when nothing has been emulated or faulted.
pub fn format_summary_for(s: Stats) -> Option<String> {
    if !s.any() {
        return None;
    }
    Some(format!(
        "non-pac-emu: emulated {} traps (pac {}, lse {}, rcpc {}, faults {})",
        s.total_emulated(),
        s.pac,
        s.lse,
        s.rcpc,
        s.faults
    ))
}

/// Formats the cumulative summary line from the global atomic counters, or `None` when no trap was emulated.
pub fn format_summary() -> Option<String> {
    format_summary_for(stats())
}

/// Formats a periodic delta summary line over `seconds`, or `None` if no counter moved.
pub fn format_delta(now: Stats, before: Stats, seconds: u64) -> Option<String> {
    let pac = now.pac.saturating_sub(before.pac);
    let lse = now.lse.saturating_sub(before.lse);
    let rcpc = now.rcpc.saturating_sub(before.rcpc);
    let faults = now.faults.saturating_sub(before.faults);
    if pac == 0 && lse == 0 && rcpc == 0 && faults == 0 {
        return None;
    }
    Some(format!(
        "non-pac-emu: {seconds} s: +{} emulated (+{pac} pac, +{lse} lse, +{rcpc} rcpc, +{faults} faults; total {})",
        pac + lse + rcpc,
        now.total_emulated()
    ))
}

/// Register view shared by kernel (`xh_core::regs::Regs`) and user (`xnuhost_abi::XhUserState`) trap frames.
pub struct TrapRegs<'a> {
    pub x: &'a mut [u64; 31],
    pub sp: &'a mut u64,
    pub pc: &'a mut u64,
}

impl<'a> TrapRegs<'a> {
    #[inline]
    pub fn from_kernel(r: &'a mut xh_core::regs::Regs) -> Self {
        Self { x: &mut r.x, sp: &mut r.sp, pc: &mut r.pc }
    }

    #[inline]
    pub fn from_user(s: &'a mut xnuhost_abi::XhUserState) -> Self {
        Self { x: &mut s.x, sp: &mut s.sp, pc: &mut s.pc }
    }

    /// Register `n` where 31 is `XZR` (reads 0).
    #[inline]
    pub fn get_zr(&self, n: u32) -> u64 {
        self.x.get(n as usize).copied().unwrap_or(0)
    }

    /// Sets register `n` where 31 is `XZR` (writes are ignored).
    #[inline]
    pub fn set_zr(&mut self, n: u32, val: u64) {
        if let Some(slot) = self.x.get_mut(n as usize) {
            *slot = val;
        }
    }

    /// Register `n` where 31 is `SP`.
    #[inline]
    pub fn get_sp(&self, n: u32) -> u64 {
        if n == 31 {
            *self.sp
        } else {
            self.x.get(n as usize).copied().unwrap_or(0)
        }
    }

    /// Sets register `n` where 31 is `SP`.
    #[inline]
    pub fn set_sp(&mut self, n: u32, val: u64) {
        if n == 31 {
            *self.sp = val;
        } else if let Some(slot) = self.x.get_mut(n as usize) {
            *slot = val;
        }
    }
}

/// Why an emulated memory access failed.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MemFaultKind {
    /// Address did not satisfy natural alignment for LSE / `LDAPR`.
    Align,
    /// Address was unmapped, unwritable, or outside the allowed address space.
    Fault,
}

/// Fault returned by [`MemoryOps`] or pre-access checks; all guest registers and PC remain unmodified.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MemFault {
    pub kind: MemFaultKind,
    pub va: u64,
}

/// Instruction family handled by [`emulate_insn`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmuClass {
    Pac,
    Lse,
    Rcpc,
}

/// Outcome of emulating a single AArch64 instruction.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EmuResult {
    Handled(EmuClass),
    Fault(MemFault),
    Unhandled,
}

/// Address-space rules for TBI0 and bounds checking.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum AddrMode {
    /// Kernel context inside `xnuhost`.
    Kernel,
    /// User iOS task process (`va_limit` = stub region base; 0 disables upper bound check in unit tests).
    User { va_limit: u64 },
}

/// Memory abstraction allowing 100% of instruction decode and execution to be unit-tested on the host.
pub trait MemoryOps {
    fn read_u8(&mut self, addr: u64) -> Result<u8, MemFault>;
    fn read_u16(&mut self, addr: u64) -> Result<u16, MemFault>;
    fn read_u32(&mut self, addr: u64) -> Result<u32, MemFault>;
    fn read_u64(&mut self, addr: u64) -> Result<u64, MemFault>;
    fn write_u8(&mut self, addr: u64, val: u8) -> Result<(), MemFault>;
    fn write_u16(&mut self, addr: u64, val: u16) -> Result<(), MemFault>;
    fn write_u32(&mut self, addr: u64, val: u32) -> Result<(), MemFault>;
    fn write_u64(&mut self, addr: u64, val: u64) -> Result<(), MemFault>;

    fn cas_u8(&mut self, addr: u64, expected: u8, new: u8) -> Result<u8, MemFault> {
        let old = self.read_u8(addr)?;
        if old == expected {
            self.write_u8(addr, new)?;
        }
        Ok(old)
    }

    fn cas_u16(&mut self, addr: u64, expected: u16, new: u16) -> Result<u16, MemFault> {
        let old = self.read_u16(addr)?;
        if old == expected {
            self.write_u16(addr, new)?;
        }
        Ok(old)
    }

    fn cas_u32(&mut self, addr: u64, expected: u32, new: u32) -> Result<u32, MemFault> {
        let old = self.read_u32(addr)?;
        if old == expected {
            self.write_u32(addr, new)?;
        }
        Ok(old)
    }

    fn cas_u64(&mut self, addr: u64, expected: u64, new: u64) -> Result<u64, MemFault> {
        let old = self.read_u64(addr)?;
        if old == expected {
            self.write_u64(addr, new)?;
        }
        Ok(old)
    }

    fn rmw_u8(&mut self, addr: u64, op: impl Fn(u8) -> u8) -> Result<u8, MemFault> {
        loop {
            let old = self.read_u8(addr)?;
            let new = op(old);
            if self.cas_u8(addr, old, new)? == old {
                return Ok(old);
            }
        }
    }

    fn rmw_u16(&mut self, addr: u64, op: impl Fn(u16) -> u16) -> Result<u16, MemFault> {
        loop {
            let old = self.read_u16(addr)?;
            let new = op(old);
            if self.cas_u16(addr, old, new)? == old {
                return Ok(old);
            }
        }
    }

    fn rmw_u32(&mut self, addr: u64, op: impl Fn(u32) -> u32) -> Result<u32, MemFault> {
        loop {
            let old = self.read_u32(addr)?;
            let new = op(old);
            if self.cas_u32(addr, old, new)? == old {
                return Ok(old);
            }
        }
    }

    fn rmw_u64(&mut self, addr: u64, op: impl Fn(u64) -> u64) -> Result<u64, MemFault> {
        loop {
            let old = self.read_u64(addr)?;
            let new = op(old);
            if self.cas_u64(addr, old, new)? == old {
                return Ok(old);
            }
        }
    }
}

/// Strips ARMv8.3 PAC signature bits using canonical 48-bit VA extension from bit 55:
/// bit 55 == 0 (lower/user VA) clears bits 63:48; bit 55 == 1 (upper/kernel VA) sets bits 63:48.
#[inline]
pub const fn strip_pac(va: u64) -> u64 {
    if (va & (1u64 << 55)) != 0 {
        va | 0xffff_0000_0000_0000
    } else {
        va & 0x0000_ffff_ffff_ffff
    }
}

/// Applies ARMv8.0 EL0 TBI0 (top-byte ignore): clears bits 63:56 while leaving bit 55 intact so upper-half addresses
/// stay out of bounds for EL0.
#[inline]
pub const fn strip_tbi0(va: u64) -> u64 {
    va & 0x00ff_ffff_ffff_ffff
}

/// Resolves an effective address for a memory access of `bytes` width.
/// If `require_align` is true, natural alignment is checked BEFORE any bounds check or memory access.
fn prepare_addr(va: u64, bytes: u64, require_align: bool, mode: AddrMode) -> Result<u64, MemFault> {
    let addr = match mode {
        AddrMode::User { .. } => strip_tbi0(va),
        AddrMode::Kernel => va,
    };
    if require_align && (addr & (bytes - 1)) != 0 {
        return Err(MemFault { kind: MemFaultKind::Align, va });
    }
    if let AddrMode::User { va_limit } = mode {
        if (addr & (1u64 << 55)) != 0 {
            return Err(MemFault { kind: MemFaultKind::Fault, va });
        }
        if va_limit != 0 && (addr >= va_limit || addr.checked_add(bytes).is_none_or(|end| end > va_limit)) {
            return Err(MemFault { kind: MemFaultKind::Fault, va });
        }
    }
    Ok(addr)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum AtomicAluOp {
    Add,
    Clr,
    Eor,
    Set,
    Smax,
    Smin,
    Umax,
    Umin,
    Swp,
}

#[inline]
fn alu_u8(op: AtomicAluOp, old: u8, arg: u8) -> u8 {
    match op {
        AtomicAluOp::Add => old.wrapping_add(arg),
        AtomicAluOp::Clr => old & !arg,
        AtomicAluOp::Eor => old ^ arg,
        AtomicAluOp::Set => old | arg,
        AtomicAluOp::Smax => (old as i8).max(arg as i8) as u8,
        AtomicAluOp::Smin => (old as i8).min(arg as i8) as u8,
        AtomicAluOp::Umax => old.max(arg),
        AtomicAluOp::Umin => old.min(arg),
        AtomicAluOp::Swp => arg,
    }
}

#[inline]
fn alu_u16(op: AtomicAluOp, old: u16, arg: u16) -> u16 {
    match op {
        AtomicAluOp::Add => old.wrapping_add(arg),
        AtomicAluOp::Clr => old & !arg,
        AtomicAluOp::Eor => old ^ arg,
        AtomicAluOp::Set => old | arg,
        AtomicAluOp::Smax => (old as i16).max(arg as i16) as u16,
        AtomicAluOp::Smin => (old as i16).min(arg as i16) as u16,
        AtomicAluOp::Umax => old.max(arg),
        AtomicAluOp::Umin => old.min(arg),
        AtomicAluOp::Swp => arg,
    }
}

#[inline]
fn alu_u32(op: AtomicAluOp, old: u32, arg: u32) -> u32 {
    match op {
        AtomicAluOp::Add => old.wrapping_add(arg),
        AtomicAluOp::Clr => old & !arg,
        AtomicAluOp::Eor => old ^ arg,
        AtomicAluOp::Set => old | arg,
        AtomicAluOp::Smax => (old as i32).max(arg as i32) as u32,
        AtomicAluOp::Smin => (old as i32).min(arg as i32) as u32,
        AtomicAluOp::Umax => old.max(arg),
        AtomicAluOp::Umin => old.min(arg),
        AtomicAluOp::Swp => arg,
    }
}

#[inline]
fn alu_u64(op: AtomicAluOp, old: u64, arg: u64) -> u64 {
    match op {
        AtomicAluOp::Add => old.wrapping_add(arg),
        AtomicAluOp::Clr => old & !arg,
        AtomicAluOp::Eor => old ^ arg,
        AtomicAluOp::Set => old | arg,
        AtomicAluOp::Smax => (old as i64).max(arg as i64) as u64,
        AtomicAluOp::Smin => (old as i64).min(arg as i64) as u64,
        AtomicAluOp::Umax => old.max(arg),
        AtomicAluOp::Umin => old.min(arg),
        AtomicAluOp::Swp => arg,
    }
}

/// Pure decoder and executor for ARMv8.3 PAC, ARMv8.1 LSE atomics, and ARMv8.3 RCpc `LDAPR`.
/// Does not modify global counters; call [`emulate_and_record`] from runtime paths.
pub fn emulate_insn(regs: &mut TrapRegs<'_>, mem: &mut impl MemoryOps, mode: AddrMode, insn: u32) -> EmuResult {
    // 1. Hint-space PAC instructions: 11010101 00000011 0010 imm7 11111
    if insn & 0xffff_f01f == 0xd503_201f {
        let imm = (insn >> 5) & 0x7f;
        match imm {
            // pacia1716, pacib1716, paciaz, paciasp, pacibz, pacibsp: software no-PAC mode leaves value clean
            8 | 10 | 24 | 25 | 26 | 27 => {
                *regs.pc = regs.pc.wrapping_add(4);
                return EmuResult::Handled(EmuClass::Pac);
            }
            // xpaclri, autiaz, autiasp, autibz, autibsp: strip PAC bits from x30
            7 | 28 | 29 | 30 | 31 => {
                regs.x[30] = strip_pac(regs.x[30]);
                *regs.pc = regs.pc.wrapping_add(4);
                return EmuResult::Handled(EmuClass::Pac);
            }
            // autia1716, autib1716: strip PAC bits from x17
            12 | 14 => {
                regs.x[17] = strip_pac(regs.x[17]);
                *regs.pc = regs.pc.wrapping_add(4);
                return EmuResult::Handled(EmuClass::Pac);
            }
            _ => return EmuResult::Unhandled,
        }
    }

    // 2. Data-processing (1 source) PAC instructions: 0xdac1_0000
    //    opcode 0..=7:  pacia, pacib, pacda, pacdb, autia, autib, autda, autdb
    //    opcode 8..=17: paciza, pacizb, pacdza, pacdzb, autiza, autizb, autdza, autdzb, xpaci, xpacd (Rn == 31)
    if insn & 0xffff_0000 == 0xdac1_0000 {
        let opcode = (insn >> 10) & 0x3f;
        let rn = (insn >> 5) & 31;
        let rd = insn & 31;
        if opcode <= 17 && (opcode < 8 || rn == 31) {
            let stripped = strip_pac(regs.get_zr(rd));
            regs.set_zr(rd, stripped);
            *regs.pc = regs.pc.wrapping_add(4);
            return EmuResult::Handled(EmuClass::Pac);
        }
        return EmuResult::Unhandled;
    }

    // 3. PACGA Xd, Xn, Xm: 10011010 110 Rm 001100 Rn Rd -> Xd = 0
    if insn & 0xffe0_fc00 == 0x9ac0_3000 {
        let rd = insn & 31;
        regs.set_zr(rd, 0);
        *regs.pc = regs.pc.wrapping_add(4);
        return EmuResult::Handled(EmuClass::Pac);
    }

    // 4. Authenticated branches & returns:
    //    retaa (0xd65f_0bff), retab (0xd65f_0fff)
    //    braaz (0xd61f_081f), brabz (0xd61f_0c1f), blraaz (0xd63f_081f), blrabz (0xd63f_0c1f)
    //    braa  (0xd71f_0800), brab  (0xd71f_0c00), blraa  (0xd73f_0800), blrab  (0xd73f_0c00)
    if insn == 0xd65f_0bff || insn == 0xd65f_0fff {
        *regs.pc = strip_pac(regs.x[30]);
        return EmuResult::Handled(EmuClass::Pac);
    }
    if insn & 0xffff_f81f == 0xd61f_081f || insn & 0xffff_f800 == 0xd71f_0800 {
        let rn = (insn >> 5) & 31;
        *regs.pc = strip_pac(regs.get_zr(rn));
        return EmuResult::Handled(EmuClass::Pac);
    }
    if insn & 0xffff_f81f == 0xd63f_081f || insn & 0xffff_f800 == 0xd73f_0800 {
        let rn = (insn >> 5) & 31;
        let target = strip_pac(regs.get_zr(rn));
        regs.x[30] = regs.pc.wrapping_add(4);
        *regs.pc = target;
        return EmuResult::Handled(EmuClass::Pac);
    }

    // 5. Authenticated loads: LDRAA / LDRAB Xt, [Xn, #simm]!
    //    11111000 M S 1 imm9 W 1 Rn Rt  (mask 0xff20_0400 == 0xf820_0400)
    if insn & 0xff20_0400 == 0xf820_0400 {
        let s = (insn >> 22) & 1;
        let imm9 = (insn >> 12) & 0x1ff;
        let raw10 = (s << 9) | imm9;
        let simm10 = ((raw10 as i32) << 22) >> 22;
        let offset = (simm10 as i64) * 8;
        let writeback = (insn & (1 << 11)) != 0;
        let rn = (insn >> 5) & 31;
        let rt = insn & 31;
        let base = strip_pac(regs.get_sp(rn));
        let eff_va = base.wrapping_add(offset as u64);
        let addr = match prepare_addr(eff_va, 8, false, mode) {
            Ok(a) => a,
            Err(f) => return EmuResult::Fault(f),
        };
        let val = match mem.read_u64(addr) {
            Ok(v) => v,
            Err(mut f) => {
                f.va = eff_va;
                return EmuResult::Fault(f);
            }
        };
        if writeback {
            regs.set_sp(rn, eff_va);
        }
        regs.set_zr(rt, val);
        *regs.pc = regs.pc.wrapping_add(4);
        return EmuResult::Handled(EmuClass::Pac);
    }

    // 6. ARMv8.1 LSE Compare-and-Swap: CASB / CASH / CAS (and A/L/AL variants)
    //    size 001000 1 L 1 Rs o0 11111 Rn Rt  (mask 0x3fa0_7c00 == 0x08a0_7c00)
    if insn & 0x3fa0_7c00 == 0x08a0_7c00 {
        let size = (insn >> 30) & 3;
        let rs = (insn >> 16) & 31;
        let rn = (insn >> 5) & 31;
        let rt = insn & 31;
        let va = regs.get_sp(rn);
        let bytes = 1u64 << size;
        let addr = match prepare_addr(va, bytes, true, mode) {
            Ok(a) => a,
            Err(f) => return EmuResult::Fault(f),
        };
        let cmp = regs.get_zr(rs);
        let new = regs.get_zr(rt);
        let old = match size {
            0 => mem.cas_u8(addr, cmp as u8, new as u8).map(u64::from),
            1 => mem.cas_u16(addr, cmp as u16, new as u16).map(u64::from),
            2 => mem.cas_u32(addr, cmp as u32, new as u32).map(u64::from),
            _ => mem.cas_u64(addr, cmp, new),
        };
        let old = match old {
            Ok(v) => v,
            Err(mut f) => {
                f.va = va;
                return EmuResult::Fault(f);
            }
        };
        regs.set_zr(rs, old);
        *regs.pc = regs.pc.wrapping_add(4);
        return EmuResult::Handled(EmuClass::Lse);
    }

    // 7. ARMv8.1 LSE Compare-and-Swap Pair: CASP / CASPA / CASPL / CASPAL
    //    0 sz 001000 0 L 1 Rs o0 11111 Rn Rt  (mask 0xbfa0_7c00 == 0x0820_7c00; Rs and Rt even)
    if insn & 0xbfa0_7c00 == 0x0820_7c00 {
        let is_64 = (insn & (1 << 30)) != 0;
        let rs = (insn >> 16) & 31;
        let rn = (insn >> 5) & 31;
        let rt = insn & 31;
        if (rs & 1) != 0 || (rt & 1) != 0 {
            return EmuResult::Unhandled;
        }
        let va = regs.get_sp(rn);
        let bytes = if is_64 { 16u64 } else { 8u64 };
        let addr = match prepare_addr(va, bytes, true, mode) {
            Ok(a) => a,
            Err(f) => return EmuResult::Fault(f),
        };
        if !is_64 {
            let cmp = u64::from(regs.get_zr(rs) as u32) | (u64::from(regs.get_zr(rs + 1) as u32) << 32);
            let new = u64::from(regs.get_zr(rt) as u32) | (u64::from(regs.get_zr(rt + 1) as u32) << 32);
            let old = match mem.cas_u64(addr, cmp, new) {
                Ok(v) => v,
                Err(mut f) => {
                    f.va = va;
                    return EmuResult::Fault(f);
                }
            };
            regs.set_zr(rs, u64::from(old as u32));
            regs.set_zr(rs + 1, u64::from((old >> 32) as u32));
        } else {
            let cmp0 = regs.get_zr(rs);
            let cmp1 = regs.get_zr(rs + 1);
            let new0 = regs.get_zr(rt);
            let new1 = regs.get_zr(rt + 1);
            let old0 = match mem.read_u64(addr) {
                Ok(v) => v,
                Err(mut f) => {
                    f.va = va;
                    return EmuResult::Fault(f);
                }
            };
            let old1 = match mem.read_u64(addr + 8) {
                Ok(v) => v,
                Err(mut f) => {
                    f.va = va;
                    return EmuResult::Fault(f);
                }
            };
            if old0 == cmp0 && old1 == cmp1 {
                if let Err(mut f) = mem.write_u64(addr, new0) {
                    f.va = va;
                    return EmuResult::Fault(f);
                }
                if let Err(mut f) = mem.write_u64(addr + 8, new1) {
                    f.va = va;
                    return EmuResult::Fault(f);
                }
            }
            regs.set_zr(rs, old0);
            regs.set_zr(rs + 1, old1);
        }
        *regs.pc = regs.pc.wrapping_add(4);
        return EmuResult::Handled(EmuClass::Lse);
    }

    // 8. ARMv8.3 RCpc Load-Acquire: LDAPR / LDAPRB / LDAPRH
    //    size 111000 1 0 1 11111 1 100 00 Rn Rt (opc == 4, o3 == 1, Rs == 31, (A, R) == (1, 0))
    if insn & 0x3fff_fc00 == 0x38bf_c000 {
        let size = (insn >> 30) & 3;
        let rn = (insn >> 5) & 31;
        let rt = insn & 31;
        let va = regs.get_sp(rn);
        let bytes = 1u64 << size;
        let addr = match prepare_addr(va, bytes, true, mode) {
            Ok(a) => a,
            Err(f) => return EmuResult::Fault(f),
        };
        let val = match size {
            0 => mem.read_u8(addr).map(u64::from),
            1 => mem.read_u16(addr).map(u64::from),
            2 => mem.read_u32(addr).map(u64::from),
            _ => mem.read_u64(addr),
        };
        let val = match val {
            Ok(v) => v,
            Err(mut f) => {
                f.va = va;
                return EmuResult::Fault(f);
            }
        };
        regs.set_zr(rt, val);
        *regs.pc = regs.pc.wrapping_add(4);
        return EmuResult::Handled(EmuClass::Rcpc);
    }

    // 9. ARMv8.1 LSE Atomic Memory Operations: LDADD/LDCLR/LDEOR/LDSET/LDSMAX/LDSMIN/LDUMAX/LDUMIN/SWP
    //    size 111000 A R 1 Rs o3 opc 00 Rn Rt  (mask 0x3f20_0c00 == 0x3820_0000)
    if insn & 0x3f20_0c00 == 0x3820_0000 {
        let op = match (insn >> 12) & 0xf {
            0 => AtomicAluOp::Add,
            1 => AtomicAluOp::Clr,
            2 => AtomicAluOp::Eor,
            3 => AtomicAluOp::Set,
            4 => AtomicAluOp::Smax,
            5 => AtomicAluOp::Smin,
            6 => AtomicAluOp::Umax,
            7 => AtomicAluOp::Umin,
            8 => AtomicAluOp::Swp,
            _ => return EmuResult::Unhandled,
        };
        let size = (insn >> 30) & 3;
        let rs = (insn >> 16) & 31;
        let rn = (insn >> 5) & 31;
        let rt = insn & 31;
        let va = regs.get_sp(rn);
        let bytes = 1u64 << size;
        let addr = match prepare_addr(va, bytes, true, mode) {
            Ok(a) => a,
            Err(f) => return EmuResult::Fault(f),
        };
        let arg = regs.get_zr(rs);
        let old = match size {
            0 => mem.rmw_u8(addr, |old| alu_u8(op, old, arg as u8)).map(u64::from),
            1 => mem.rmw_u16(addr, |old| alu_u16(op, old, arg as u16)).map(u64::from),
            2 => mem.rmw_u32(addr, |old| alu_u32(op, old, arg as u32)).map(u64::from),
            _ => mem.rmw_u64(addr, |old| alu_u64(op, old, arg)),
        };
        let old = match old {
            Ok(v) => v,
            Err(mut f) => {
                f.va = va;
                return EmuResult::Fault(f);
            }
        };
        regs.set_zr(rt, old);
        *regs.pc = regs.pc.wrapping_add(4);
        return EmuResult::Handled(EmuClass::Lse);
    }

    EmuResult::Unhandled
}

/// Emulates `insn` and updates the global atomic telemetry counters.
pub fn emulate_and_record(regs: &mut TrapRegs<'_>, mem: &mut impl MemoryOps, mode: AddrMode, insn: u32) -> EmuResult {
    let res = emulate_insn(regs, mem, mode, insn);
    match res {
        EmuResult::Handled(EmuClass::Pac) => {
            PAC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        EmuResult::Handled(EmuClass::Lse) => {
            LSE_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        EmuResult::Handled(EmuClass::Rcpc) => {
            RCPC_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        EmuResult::Fault(_) => {
            FAULT_COUNT.fetch_add(1, Ordering::Relaxed);
        }
        EmuResult::Unhandled => {}
    }
    res
}

// ---- Concrete runtime MemoryOps backends (kernel RAM/KVA + remote user task process) -------------------------------

fn process_vm_read_exact(pid: i32, addr: u64, buf: &mut [u8]) -> Result<(), MemFault> {
    if pid <= 0 {
        return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
    }
    let local = libc::iovec { iov_base: buf.as_mut_ptr() as *mut libc::c_void, iov_len: buf.len() };
    let remote = libc::iovec { iov_base: addr as usize as *mut libc::c_void, iov_len: buf.len() };
    // SAFETY: local is a valid writable slice of buf.len() bytes; the Linux kernel validates remote safely (EFAULT).
    let n = unsafe { libc::process_vm_readv(pid, &local, 1, &remote, 1, 0) };
    if n == buf.len() as isize {
        Ok(())
    } else {
        Err(MemFault { kind: MemFaultKind::Fault, va: addr })
    }
}

fn process_vm_write_exact(pid: i32, addr: u64, buf: &[u8]) -> Result<(), MemFault> {
    if pid <= 0 {
        return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
    }
    let local = libc::iovec { iov_base: buf.as_ptr() as *mut libc::c_void, iov_len: buf.len() };
    let remote = libc::iovec { iov_base: addr as usize as *mut libc::c_void, iov_len: buf.len() };
    // SAFETY: local is a valid readable slice of buf.len() bytes; the Linux kernel validates remote safely (EFAULT).
    let n = unsafe { libc::process_vm_writev(pid, &local, 1, &remote, 1, 0) };
    if n == buf.len() as isize {
        Ok(())
    } else {
        Err(MemFault { kind: MemFaultKind::Fault, va: addr })
    }
}

/// Kernel-mode memory backend: uses direct hardware atomics (ARMv8.0 LL/SC via Rust `AtomicU*`) inside the always-
/// mapped guest RAM window, rejects the `PROT_NONE` I/O aperture, and falls back to crash-safe `process_vm_readv`/
/// `process_vm_writev` on `getpid()` for KVA or stack addresses so an unmapped page never faults inside SIGILL.
struct KernelMem {
    ram_lo: u64,
    ram_hi: u64,
    io_lo: u64,
    io_hi: u64,
    pid: i32,
}

impl KernelMem {
    fn current() -> Self {
        let m = crate::mem::state();
        let ram_lo = m.host as u64;
        let ram_hi = if ram_lo != 0 { ram_lo.saturating_add(m.size) } else { 0 };
        let io_lo = m.io_host as u64;
        let io_hi = if io_lo != 0 { io_lo.saturating_add(m.io_size) } else { 0 };
        // SAFETY: getpid has no preconditions.
        let pid = unsafe { libc::getpid() };
        Self { ram_lo, ram_hi, io_lo, io_hi, pid }
    }

    #[inline]
    fn in_ram(&self, addr: u64, len: u64) -> bool {
        self.ram_lo != 0 && addr >= self.ram_lo && addr.checked_add(len).is_some_and(|end| end <= self.ram_hi)
    }

    #[inline]
    fn in_io(&self, addr: u64, len: u64) -> bool {
        self.io_lo != 0 && addr < self.io_hi && addr.checked_add(len).is_some_and(|end| end > self.io_lo)
    }
}

impl MemoryOps for KernelMem {
    fn read_u8(&mut self, addr: u64) -> Result<u8, MemFault> {
        if self.in_ram(addr, 1) {
            // SAFETY: address lies within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU8) };
            return Ok(a.load(Ordering::Acquire));
        }
        if self.in_io(addr, 1) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let mut b = [0u8; 1];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(b[0])
    }

    fn read_u16(&mut self, addr: u64) -> Result<u16, MemFault> {
        if self.in_ram(addr, 2) {
            if addr & 1 == 0 {
                // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
                let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU16) };
                return Ok(a.load(Ordering::Acquire));
            }
            // SAFETY: unaligned address within the permanently mapped RWX guest RAM window.
            return Ok(unsafe { (addr as usize as *const u16).read_unaligned() });
        }
        if self.in_io(addr, 2) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let mut b = [0u8; 2];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(u16::from_ne_bytes(b))
    }

    fn read_u32(&mut self, addr: u64) -> Result<u32, MemFault> {
        if self.in_ram(addr, 4) {
            if addr & 3 == 0 {
                // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
                let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU32) };
                return Ok(a.load(Ordering::Acquire));
            }
            // SAFETY: unaligned address within the permanently mapped RWX guest RAM window.
            return Ok(unsafe { (addr as usize as *const u32).read_unaligned() });
        }
        if self.in_io(addr, 4) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let mut b = [0u8; 4];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(u32::from_ne_bytes(b))
    }

    fn read_u64(&mut self, addr: u64) -> Result<u64, MemFault> {
        if self.in_ram(addr, 8) {
            if addr & 7 == 0 {
                // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
                let a = unsafe { &*(addr as usize as *const AtomicU64) };
                return Ok(a.load(Ordering::Acquire));
            }
            // SAFETY: unaligned address within the permanently mapped RWX guest RAM window.
            return Ok(unsafe { (addr as usize as *const u64).read_unaligned() });
        }
        if self.in_io(addr, 8) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let mut b = [0u8; 8];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(u64::from_ne_bytes(b))
    }

    fn write_u8(&mut self, addr: u64, val: u8) -> Result<(), MemFault> {
        if self.in_ram(addr, 1) {
            // SAFETY: address lies within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU8) };
            a.store(val, Ordering::Release);
            return Ok(());
        }
        if self.in_io(addr, 1) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        process_vm_write_exact(self.pid, addr, &[val])
    }

    fn write_u16(&mut self, addr: u64, val: u16) -> Result<(), MemFault> {
        if self.in_ram(addr, 2) && (addr & 1) == 0 {
            // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU16) };
            a.store(val, Ordering::Release);
            return Ok(());
        }
        if self.in_io(addr, 2) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        process_vm_write_exact(self.pid, addr, &val.to_ne_bytes())
    }

    fn write_u32(&mut self, addr: u64, val: u32) -> Result<(), MemFault> {
        if self.in_ram(addr, 4) && (addr & 3) == 0 {
            // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU32) };
            a.store(val, Ordering::Release);
            return Ok(());
        }
        if self.in_io(addr, 4) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        process_vm_write_exact(self.pid, addr, &val.to_ne_bytes())
    }

    fn write_u64(&mut self, addr: u64, val: u64) -> Result<(), MemFault> {
        if self.in_ram(addr, 8) && (addr & 7) == 0 {
            // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const AtomicU64) };
            a.store(val, Ordering::Release);
            return Ok(());
        }
        if self.in_io(addr, 8) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        process_vm_write_exact(self.pid, addr, &val.to_ne_bytes())
    }

    fn cas_u8(&mut self, addr: u64, expected: u8, new: u8) -> Result<u8, MemFault> {
        if self.in_ram(addr, 1) {
            // SAFETY: address lies within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU8) };
            return Ok(match a.compare_exchange(expected, new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(v) | Err(v) => v,
            });
        }
        if self.in_io(addr, 1) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let old = self.read_u8(addr)?;
        if old == expected {
            self.write_u8(addr, new)?;
        }
        Ok(old)
    }

    fn cas_u16(&mut self, addr: u64, expected: u16, new: u16) -> Result<u16, MemFault> {
        if self.in_ram(addr, 2) && (addr & 1) == 0 {
            // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU16) };
            return Ok(match a.compare_exchange(expected, new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(v) | Err(v) => v,
            });
        }
        if self.in_io(addr, 2) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let old = self.read_u16(addr)?;
        if old == expected {
            self.write_u16(addr, new)?;
        }
        Ok(old)
    }

    fn cas_u32(&mut self, addr: u64, expected: u32, new: u32) -> Result<u32, MemFault> {
        if self.in_ram(addr, 4) && (addr & 3) == 0 {
            // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const std::sync::atomic::AtomicU32) };
            return Ok(match a.compare_exchange(expected, new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(v) | Err(v) => v,
            });
        }
        if self.in_io(addr, 4) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let old = self.read_u32(addr)?;
        if old == expected {
            self.write_u32(addr, new)?;
        }
        Ok(old)
    }

    fn cas_u64(&mut self, addr: u64, expected: u64, new: u64) -> Result<u64, MemFault> {
        if self.in_ram(addr, 8) && (addr & 7) == 0 {
            // SAFETY: aligned address within the permanently mapped RWX guest RAM window.
            let a = unsafe { &*(addr as usize as *const AtomicU64) };
            return Ok(match a.compare_exchange(expected, new, Ordering::AcqRel, Ordering::Acquire) {
                Ok(v) | Err(v) => v,
            });
        }
        if self.in_io(addr, 8) {
            return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
        }
        let old = self.read_u64(addr)?;
        if old == expected {
            self.write_u64(addr, new)?;
        }
        Ok(old)
    }
}

/// User-mode iOS task memory backend using `process_vm_readv`/`process_vm_writev` (same idiom as `task.rs`).
struct UserMem {
    pid: i32,
}

impl MemoryOps for UserMem {
    fn read_u8(&mut self, addr: u64) -> Result<u8, MemFault> {
        let mut b = [0u8; 1];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(b[0])
    }

    fn read_u16(&mut self, addr: u64) -> Result<u16, MemFault> {
        let mut b = [0u8; 2];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(u16::from_ne_bytes(b))
    }

    fn read_u32(&mut self, addr: u64) -> Result<u32, MemFault> {
        let mut b = [0u8; 4];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(u32::from_ne_bytes(b))
    }

    fn read_u64(&mut self, addr: u64) -> Result<u64, MemFault> {
        let mut b = [0u8; 8];
        process_vm_read_exact(self.pid, addr, &mut b)?;
        Ok(u64::from_ne_bytes(b))
    }

    fn write_u8(&mut self, addr: u64, val: u8) -> Result<(), MemFault> {
        process_vm_write_exact(self.pid, addr, &[val])
    }

    fn write_u16(&mut self, addr: u64, val: u16) -> Result<(), MemFault> {
        process_vm_write_exact(self.pid, addr, &val.to_ne_bytes())
    }

    fn write_u32(&mut self, addr: u64, val: u32) -> Result<(), MemFault> {
        process_vm_write_exact(self.pid, addr, &val.to_ne_bytes())
    }

    fn write_u64(&mut self, addr: u64, val: u64) -> Result<(), MemFault> {
        process_vm_write_exact(self.pid, addr, &val.to_ne_bytes())
    }

    fn rmw_u8(&mut self, addr: u64, op: impl Fn(u8) -> u8) -> Result<u8, MemFault> {
        let old = self.read_u8(addr)?;
        self.write_u8(addr, op(old))?;
        Ok(old)
    }

    fn rmw_u16(&mut self, addr: u64, op: impl Fn(u16) -> u16) -> Result<u16, MemFault> {
        let old = self.read_u16(addr)?;
        self.write_u16(addr, op(old))?;
        Ok(old)
    }

    fn rmw_u32(&mut self, addr: u64, op: impl Fn(u32) -> u32) -> Result<u32, MemFault> {
        let old = self.read_u32(addr)?;
        self.write_u32(addr, op(old))?;
        Ok(old)
    }

    fn rmw_u64(&mut self, addr: u64, op: impl Fn(u64) -> u64) -> Result<u64, MemFault> {
        let old = self.read_u64(addr)?;
        self.write_u64(addr, op(old))?;
        Ok(old)
    }
}

/// Emulates a kernel-mode `SIGILL` instruction when `sysreg::emulate` did not handle it.
/// Returns `true` if handled (registers and PC updated); `false` on unhandled or memory fault.
pub fn emulate_kernel(regs: &mut xh_core::regs::Regs, insn: u32) -> bool {
    let mut view = TrapRegs::from_kernel(regs);
    let mut mem = KernelMem::current();
    matches!(emulate_and_record(&mut view, &mut mem, AddrMode::Kernel, insn), EmuResult::Handled(_))
}

/// Emulates a user-mode `XH_TRAP_ILLEGAL` instruction from iOS task `pid` (bounded below `va_limit`).
/// On [`EmuResult::Handled`], `state` has updated registers and PC; on fault or unhandled, `state` is untouched.
pub fn emulate_user(pid: i32, va_limit: u64, state: &mut xnuhost_abi::XhUserState, insn: u32) -> EmuResult {
    let mut view = TrapRegs::from_user(state);
    let mut mem = UserMem { pid };
    emulate_and_record(&mut view, &mut mem, AddrMode::User { va_limit }, insn)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    /// Sparse byte-addressed mock memory with optional read-only ranges for fault testing.
    struct MockMem {
        pages: BTreeMap<u64, [u8; 4096]>,
        ro_pages: Vec<u64>,
    }

    impl MockMem {
        fn new() -> Self {
            Self { pages: BTreeMap::new(), ro_pages: Vec::new() }
        }

        fn map_page(&mut self, base: u64) {
            self.pages.entry(base & !0xfff).or_insert([0u8; 4096]);
        }

        fn map_ro_page(&mut self, base: u64) {
            let page = base & !0xfff;
            self.map_page(page);
            self.ro_pages.push(page);
        }

        fn put_bytes(&mut self, addr: u64, data: &[u8]) {
            for (i, &b) in data.iter().enumerate() {
                let a = addr + i as u64;
                let page = self.pages.entry(a & !0xfff).or_insert([0u8; 4096]);
                page[(a & 0xfff) as usize] = b;
            }
        }

        fn read_bytes(&self, addr: u64, out: &mut [u8]) -> Result<(), MemFault> {
            for (i, slot) in out.iter_mut().enumerate() {
                let a = addr + i as u64;
                let Some(page) = self.pages.get(&(a & !0xfff)) else {
                    return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
                };
                *slot = page[(a & 0xfff) as usize];
            }
            Ok(())
        }

        fn write_bytes(&mut self, addr: u64, data: &[u8]) -> Result<(), MemFault> {
            for i in 0..data.len() {
                let p = (addr + i as u64) & !0xfff;
                if !self.pages.contains_key(&p) || self.ro_pages.contains(&p) {
                    return Err(MemFault { kind: MemFaultKind::Fault, va: addr });
                }
            }
            for (i, &b) in data.iter().enumerate() {
                let a = addr + i as u64;
                let page = self.pages.get_mut(&(a & !0xfff)).unwrap();
                page[(a & 0xfff) as usize] = b;
            }
            Ok(())
        }
    }

    impl MemoryOps for MockMem {
        fn read_u8(&mut self, addr: u64) -> Result<u8, MemFault> {
            let mut b = [0u8; 1];
            self.read_bytes(addr, &mut b)?;
            Ok(b[0])
        }
        fn read_u16(&mut self, addr: u64) -> Result<u16, MemFault> {
            let mut b = [0u8; 2];
            self.read_bytes(addr, &mut b)?;
            Ok(u16::from_le_bytes(b))
        }
        fn read_u32(&mut self, addr: u64) -> Result<u32, MemFault> {
            let mut b = [0u8; 4];
            self.read_bytes(addr, &mut b)?;
            Ok(u32::from_le_bytes(b))
        }
        fn read_u64(&mut self, addr: u64) -> Result<u64, MemFault> {
            let mut b = [0u8; 8];
            self.read_bytes(addr, &mut b)?;
            Ok(u64::from_le_bytes(b))
        }
        fn write_u8(&mut self, addr: u64, val: u8) -> Result<(), MemFault> {
            self.write_bytes(addr, &[val])
        }
        fn write_u16(&mut self, addr: u64, val: u16) -> Result<(), MemFault> {
            self.write_bytes(addr, &val.to_le_bytes())
        }
        fn write_u32(&mut self, addr: u64, val: u32) -> Result<(), MemFault> {
            self.write_bytes(addr, &val.to_le_bytes())
        }
        fn write_u64(&mut self, addr: u64, val: u64) -> Result<(), MemFault> {
            self.write_bytes(addr, &val.to_le_bytes())
        }
    }

    fn enc_cas(size: u32, acq: bool, rel: bool, rs: u32, rn: u32, rt: u32) -> u32 {
        (size << 30) | 0x08a0_7c00 | ((acq as u32) << 22) | (rs << 16) | ((rel as u32) << 15) | (rn << 5) | rt
    }

    fn enc_casp(is_64: bool, acq: bool, rel: bool, rs: u32, rn: u32, rt: u32) -> u32 {
        ((is_64 as u32) << 30) | 0x0820_7c00 | ((acq as u32) << 22) | (rs << 16) | ((rel as u32) << 15) | (rn << 5) | rt
    }

    fn enc_lse(size: u32, acq: bool, rel: bool, op4: u32, rs: u32, rn: u32, rt: u32) -> u32 {
        (size << 30)
            | 0x3820_0000
            | ((acq as u32) << 23)
            | ((rel as u32) << 22)
            | (rs << 16)
            | (op4 << 12)
            | (rn << 5)
            | rt
    }

    fn enc_ldapr(size: u32, rn: u32, rt: u32) -> u32 {
        (size << 30) | 0x38bf_c000 | (rn << 5) | rt
    }

    fn enc_ldra(key_b: bool, writeback: bool, simm10_words: i32, rn: u32, rt: u32) -> u32 {
        let raw = (simm10_words as u32) & 0x3ff;
        let s = (raw >> 9) & 1;
        let imm9 = raw & 0x1ff;
        0xf820_0400 | ((key_b as u32) << 23) | (s << 22) | (imm9 << 12) | ((writeback as u32) << 11) | (rn << 5) | rt
    }

    #[test]
    fn strip_pac_and_tbi0_canonical_va() {
        // User VA (bit 55 = 0): PAC bits in 63:48 cleared.
        assert_eq!(strip_pac(0x5a3f_0001_8040_1234), 0x0000_0001_8040_1234);
        assert_eq!(strip_pac(0x0000_7fff_1234_5678), 0x0000_7fff_1234_5678);
        // Kernel VA (bit 55 = 1): sign-extended to 0xffff_....
        assert_eq!(strip_pac(0x2a80_8000_1234_5678), 0xffff_8000_1234_5678);
        assert_eq!(strip_pac(0xffff_fe00_0700_4000), 0xffff_fe00_0700_4000);
        // TBI0 strips bits 63:56 only; bit 55 stays so upper-half VA remains invalid at EL0.
        assert_eq!(strip_tbi0(0xab00_0001_2345_6789), 0x0000_0001_2345_6789);
        assert_eq!(strip_tbi0(0xff80_0001_2345_6789), 0x0080_0001_2345_6789);
    }

    #[test]
    fn pac_hints_dp1_pacga_and_branches() {
        let mut mem = MockMem::new();
        let mode = AddrMode::User { va_limit: 0x7e_0000_0000 };

        // Hint-space PAC instructions
        let mut r = xh_core::regs::Regs { pc: 0x1000, ..Default::default() };
        r.x[30] = 0x5a3f_0001_0000_2000;
        r.x[17] = 0x7105_0001_0000_3000;
        for insn in [0xd503_233f, 0xd503_237f, 0xd503_231f, 0xd503_235f, 0xd503_211f, 0xd503_215f] {
            let before_pc = r.pc;
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Pac)
            );
            assert_eq!(r.pc, before_pc + 4);
        }
        // autiasp / autibsp / autiaz / autibz / xpaclri strip x30; autia1716 / autib1716 strip x17
        for insn in [0xd503_20ff, 0xd503_239f, 0xd503_23bf, 0xd503_23df, 0xd503_23ff] {
            r.x[30] = 0x4211_0001_0000_2000;
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Pac)
            );
            assert_eq!(r.x[30], 0x0000_0001_0000_2000);
        }
        for insn in [0xd503_219f, 0xd503_21df] {
            r.x[17] = 0x4211_0001_0000_3000;
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Pac)
            );
            assert_eq!(r.x[17], 0x0000_0001_0000_3000);
        }
        // Regular NOP (hint #0) is NOT handled as PAC
        assert_eq!(emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, 0xd503_201f), EmuResult::Unhandled);

        // DP1 PAC: all 18 valid opcodes (pacia..xpacd)
        for opcode in 0..=17u32 {
            let rn = if opcode >= 8 { 31 } else { 5 };
            let insn = 0xdac1_0000 | (opcode << 10) | (rn << 5) | 3;
            r.x[3] = 0x7a21_0001_8000_0040;
            let pc0 = r.pc;
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Pac)
            );
            assert_eq!(r.x[3], 0x0000_0001_8000_0040);
            assert_eq!(r.pc, pc0 + 4);
        }
        // Unallocated DP1 (opcode >= 8 with rn != 31, or opcode == 18)
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, 0xdac1_0000 | (16 << 10) | (1 << 5) | 3),
            EmuResult::Unhandled
        );
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, 0xdac1_0000 | (18 << 10) | (31 << 5) | 3),
            EmuResult::Unhandled
        );

        // PACGA x4, x5, x6 -> x4 = 0
        r.x[4] = 0xdead_beef;
        let pc0 = r.pc;
        let pacga = 0x9ac0_3000 | (6 << 16) | (5 << 5) | 4;
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, pacga),
            EmuResult::Handled(EmuClass::Pac)
        );
        assert_eq!(r.x[4], 0);
        assert_eq!(r.pc, pc0 + 4);

        // RETAA / RETAB
        for ret in [0xd65f_0bff, 0xd65f_0fff] {
            r.pc = 0x2000;
            r.x[30] = 0x3b12_0001_8000_4444;
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, ret),
                EmuResult::Handled(EmuClass::Pac)
            );
            assert_eq!(r.pc, 0x0000_0001_8000_4444);
        }
        // ERETAA / ERETAB stay unhandled
        assert_eq!(emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, 0xd69f_0bff), EmuResult::Unhandled);
        assert_eq!(emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, 0xd69f_0fff), EmuResult::Unhandled);

        // BRAAZ / BRABZ / BRAA / BRAB
        for insn in
            [0xd61f_081f | (9 << 5), 0xd61f_0c1f | (9 << 5), 0xd71f_0800 | (9 << 5) | 10, 0xd71f_0c00 | (9 << 5) | 10]
        {
            r.pc = 0x3000;
            r.x[9] = 0x197f_0001_9000_0080;
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Pac)
            );
            assert_eq!(r.pc, 0x0000_0001_9000_0080);
        }

        // BLRAAZ / BLRABZ / BLRAA / BLRAB (including rn == 30 so target is read before x30 = pc + 4!)
        for insn in [
            0xd63f_081f | (30 << 5),
            0xd63f_0c1f | (30 << 5),
            0xd73f_0800 | (30 << 5) | 16,
            0xd73f_0c00 | (30 << 5) | 16,
        ] {
            r.pc = 0x4000;
            r.x[30] = 0x6c20_0001_a000_0100;
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Pac)
            );
            assert_eq!(r.pc, 0x0000_0001_a000_0100);
            assert_eq!(r.x[30], 0x4004);
        }
    }

    #[test]
    fn pac_ldraa_ldrab_offsets_writeback_and_fault() {
        let mut mem = MockMem::new();
        mem.map_page(0x1_0000_4000);
        mem.put_bytes(0x1_0000_4020, &0x1122_3344_5566_7788u64.to_le_bytes());
        mem.put_bytes(0x1_0000_4008, &0xaabb_ccdd_eeff_0011u64.to_le_bytes());
        let mode = AddrMode::User { va_limit: 0x7e_0000_0000 };

        // ldraa x2, [x1, #16]! (positive offset + writeback, signed base pointer)
        let mut r = xh_core::regs::Regs { pc: 0x5000, ..Default::default() };
        r.x[1] = 0x5a00_0001_0000_4010;
        let insn = enc_ldra(false, true, 2, 1, 2); // +2 * 8 = +16
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
            EmuResult::Handled(EmuClass::Pac)
        );
        assert_eq!(r.x[2], 0x1122_3344_5566_7788);
        assert_eq!(r.x[1], 0x0000_0001_0000_4020);
        assert_eq!(r.pc, 0x5004);

        // ldrab x3, [x1, #-24] (negative offset, no writeback)
        r.x[1] = 0x7100_0001_0000_4020;
        let insn = enc_ldra(true, false, -3, 1, 3); // -3 * 8 = -24 -> 0x4008
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
            EmuResult::Handled(EmuClass::Pac)
        );
        assert_eq!(r.x[3], 0xaabb_ccdd_eeff_0011);
        assert_eq!(r.x[1], 0x7100_0001_0000_4020); // unchanged
        assert_eq!(r.pc, 0x5008);

        // ldrab x4, [sp, #-8]! with SP base and writeback
        r.sp = 0x3300_0001_0000_4010;
        let insn = enc_ldra(true, true, -1, 31, 4);
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
            EmuResult::Handled(EmuClass::Pac)
        );
        assert_eq!(r.x[4], 0xaabb_ccdd_eeff_0011);
        assert_eq!(r.sp, 0x0000_0001_0000_4008);

        // Unmapped fault on writeback LDRAA leaves base, dest, and PC completely untouched!
        let mut r = xh_core::regs::Regs { pc: 0x6000, ..Default::default() };
        r.x[1] = 0x5a00_0002_0000_0000;
        r.x[2] = 0xfeed_face;
        let insn = enc_ldra(false, true, 4, 1, 2);
        let res = emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn);
        assert_eq!(res, EmuResult::Fault(MemFault { kind: MemFaultKind::Fault, va: 0x2_0000_0020 }));
        assert_eq!(r.x[1], 0x5a00_0002_0000_0000);
        assert_eq!(r.x[2], 0xfeed_face);
        assert_eq!(r.pc, 0x6000);
    }

    #[test]
    fn lse_cas_casp_swp_and_all_alu_ops_all_sizes() {
        let mut mem = MockMem::new();
        let base = 0x1_0000_8000u64;
        mem.map_page(base);
        let mode = AddrMode::User { va_limit: 0x7e_0000_0000 };

        // CAS across 8/16/32/64-bit: match updates memory, mismatch preserves memory and returns old in Rs
        for size in 0..=3u32 {
            let mask = if size == 3 { u64::MAX } else { (1u64 << (8 << size)) - 1 };
            let init = 0x1234_5678_9abc_def0u64 & mask;
            let want = 0xfedc_ba98_7654_3210u64 & mask;
            let addr = base + u64::from(size) * 16;
            mem.put_bytes(addr, &init.to_le_bytes()[..(1 << size)]);

            // Mismatch (with TBI0 top byte set on Rn!)
            let mut r = xh_core::regs::Regs { pc: 0x100, ..Default::default() };
            r.x[0] = (init ^ 1) | !mask; // upper bits ignored for sub-64
            r.x[1] = want;
            r.x[2] = 0xaa00_0000_0000_0000 | addr;
            let insn = enc_cas(size, true, true, 0, 2, 1);
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Lse)
            );
            assert_eq!(r.x[0], init, "CAS mismatch returns zero-extended old (size {size})");
            assert_eq!(r.pc, 0x104);

            // Match (r.x[0] now holds `init`)
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Lse)
            );
            assert_eq!(r.x[0], init);
            let stored = match size {
                0 => u64::from(mem.read_u8(addr).unwrap()),
                1 => u64::from(mem.read_u16(addr).unwrap()),
                2 => u64::from(mem.read_u32(addr).unwrap()),
                _ => mem.read_u64(addr).unwrap(),
            };
            assert_eq!(stored, want, "CAS match wrote new value (size {size})");
        }

        // CASP 32-bit pair and 64-bit pair
        mem.put_bytes(base + 0x100, &0x0000_0002_0000_0001u64.to_le_bytes());
        let mut r = xh_core::regs::Regs { pc: 0x200, ..Default::default() };
        (r.x[0], r.x[1], r.x[2], r.x[3], r.x[4]) = (1, 2, 10, 20, base + 0x100);
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, enc_casp(false, true, true, 0, 4, 2)),
            EmuResult::Handled(EmuClass::Lse)
        );
        assert_eq!((r.x[0], r.x[1]), (1, 2));
        assert_eq!(mem.read_u64(base + 0x100).unwrap(), 0x0000_0014_0000_000a);

        mem.put_bytes(base + 0x120, &0x1111u64.to_le_bytes());
        mem.put_bytes(base + 0x128, &0x2222u64.to_le_bytes());
        (r.x[0], r.x[1], r.x[2], r.x[3], r.x[4]) = (0x1111, 0x2222, 0x3333, 0x4444, base + 0x120);
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, enc_casp(true, false, false, 0, 4, 2)),
            EmuResult::Handled(EmuClass::Lse)
        );
        assert_eq!((mem.read_u64(base + 0x120).unwrap(), mem.read_u64(base + 0x128).unwrap()), (0x3333, 0x4444));
        // Odd Rs in CASP is unallocated
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, enc_casp(true, false, false, 1, 4, 2)),
            EmuResult::Unhandled
        );

        // SWP + LDADD / LDCLR / LDEOR / LDSET / LDSMAX / LDSMIN / LDUMAX / LDUMIN across 8/16/32/64-bit
        // Including the exact LDUMIN edge case from laurel 2960 (mem < arg must keep mem, NOT always store arg!).
        let cases: &[(u32, u64, u64, u64, u64, u64, u64)] = &[
            // (op4, init, arg, exp8, exp16, exp32, exp64)
            (0, 0x0000_0000_0000_00fe, 5, 0x03, 0x0103, 0x0103, 0x0103), // LDADD
            (1, 0x00ff_00ff_00ff_00ff, 0x0f, 0xf0, 0x00f0, 0x00ff_00f0, 0x00ff_00ff_00ff_00f0), // LDCLR
            (2, 0x55aa_55aa_55aa_55aa, 0xff, 0x55, 0x5555, 0x55aa_5555, 0x55aa_55aa_55aa_5555), // LDEOR
            (3, 0x0000_0000_0000_0010, 0x05, 0x15, 0x0015, 0x0015, 0x0015), // LDSET
            // LDSMAX: init = -1 (0xff..ff), arg = 1 -> signed max is 1
            (4, u64::MAX, 1, 1, 1, 1, 1),
            // LDSMIN: init = -1 (0xff..ff), arg = 1 -> signed min is -1 (0xff / 0xffff / 0xffff_ffff / u64::MAX)
            (5, u64::MAX, 1, 0xff, 0xffff, 0xffff_ffff, u64::MAX),
            // LDUMAX: init = 2, arg = 0xff..ff -> unsigned max is 0xff..ff
            (6, 2, u64::MAX, 0xff, 0xffff, 0xffff_ffff, u64::MAX),
            // LDUMIN (laurel 2960 regression): init = 2 < arg = 10 -> MUST keep 2 (not store 10)!
            (7, 2, 10, 2, 2, 2, 2),
            // LDUMIN: init = 10 > arg = 2 -> stores 2
            (7, 10, 2, 2, 2, 2, 2),
            // SWP
            (8, 0x1122_3344_5566_7788, 0x99aa_bbcc_ddee_ff00, 0x00, 0xff00, 0xddee_ff00, 0x99aa_bbcc_ddee_ff00),
        ];
        for &(op4, init, arg, e8, e16, e32, e64) in cases {
            for (size, expected) in [(0u32, e8), (1, e16), (2, e32), (3, e64)] {
                let addr = base + 0x200;
                let bytes = 1usize << size;
                let mask = if size == 3 { u64::MAX } else { (1u64 << (8 << size)) - 1 };
                mem.put_bytes(addr, &init.to_le_bytes()[..bytes]);
                let mut r = xh_core::regs::Regs { pc: 0x300, ..Default::default() };
                r.x[1] = arg;
                r.x[2] = 0x5500_0000_0000_0000 | addr; // TBI0 tag in top byte
                r.x[3] = 0xdead_beef_dead_beef;
                let insn = enc_lse(size, true, true, op4, 1, 2, 3);
                assert_eq!(
                    emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                    EmuResult::Handled(EmuClass::Lse),
                    "op4={op4} size={size}"
                );
                assert_eq!(r.x[3], init & mask, "old value returned zero-extended (op4={op4} size={size})");
                assert_eq!(r.pc, 0x304);
                let got = match size {
                    0 => u64::from(mem.read_u8(addr).unwrap()),
                    1 => u64::from(mem.read_u16(addr).unwrap()),
                    2 => u64::from(mem.read_u32(addr).unwrap()),
                    _ => mem.read_u64(addr).unwrap(),
                };
                assert_eq!(got, expected, "stored value (op4={op4} size={size})");
            }
        }

        // STADD (LDADD with Rt == 31) discards old value and updates memory
        mem.put_bytes(base + 0x300, &40u64.to_le_bytes());
        let mut r = xh_core::regs::Regs { pc: 0x400, ..Default::default() };
        r.x[1] = 2;
        r.sp = base + 0x300; // also test Rn == 31 (SP)!
        let stadd = enc_lse(3, false, true, 0, 1, 31, 31);
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, stadd),
            EmuResult::Handled(EmuClass::Lse)
        );
        assert_eq!(mem.read_u64(base + 0x300).unwrap(), 42);
        assert_eq!(r.pc, 0x404);
    }

    #[test]
    fn rcpc_ldapr_valid_and_invalid_encodings() {
        let mut mem = MockMem::new();
        let base = 0x1_0000_9000u64;
        mem.map_page(base);
        mem.put_bytes(base, &0x0123_4567_89ab_cdefu64.to_le_bytes());
        let mode = AddrMode::User { va_limit: 0x7e_0000_0000 };

        for (size, expect) in [(0u32, 0xefu64), (1, 0xcdef), (2, 0x89ab_cdef), (3, 0x0123_4567_89ab_cdef)] {
            let mut r = xh_core::regs::Regs { pc: 0x700, ..Default::default() };
            r.x[1] = 0x9900_0000_0000_0000 | base; // TBI0 top byte ignored
            r.x[0] = u64::MAX;
            let insn = enc_ldapr(size, 1, 0);
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, insn),
                EmuResult::Handled(EmuClass::Rcpc)
            );
            assert_eq!(r.x[0], expect);
            assert_eq!(r.pc, 0x704);
        }

        // Invalid (A, R) combinations (0,0), (0,1), (1,1) and Rs != 31 must stay Unhandled!
        let mut r = xh_core::regs::Regs { pc: 0x700, ..Default::default() };
        r.x[1] = base;
        for bad in [
            0xb83f_c020u32, // (A,R) = (0,0)
            0xb87f_c020,    // (A,R) = (0,1)
            0xb8ff_c020,    // (A,R) = (1,1)
            0xb8be_c020,    // Rs = 30 != 31
        ] {
            assert_eq!(
                emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, bad),
                EmuResult::Unhandled,
                "{bad:#x}"
            );
            assert_eq!(r.pc, 0x700);
        }
    }

    #[test]
    fn alignment_bounds_and_unmapped_faults_leave_state_untouched() {
        let mut mem = MockMem::new();
        let base = 0x1_0000_a000u64;
        mem.map_ro_page(base);
        let mode = AddrMode::User { va_limit: 0x7e_0000_0000 };

        // 1. Unaligned 64-bit LDADD: Align fault BEFORE memory access (even on unmapped address!)
        let mut r = xh_core::regs::Regs { pc: 0x800, ..Default::default() };
        r.x[1] = 1;
        r.x[2] = 0xab00_0000_dead_beef; // unaligned & unmapped, TBI0 tag set
        r.x[3] = 0x5555;
        let ldadd_x = enc_lse(3, false, false, 0, 1, 2, 3);
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, ldadd_x),
            EmuResult::Fault(MemFault { kind: MemFaultKind::Align, va: 0xab00_0000_dead_beef })
        );
        assert_eq!((r.pc, r.x[3]), (0x800, 0x5555));

        // 2. Unaligned 32-bit LDAPR: Align fault
        r.x[2] = base + 2;
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, enc_ldapr(2, 2, 3)),
            EmuResult::Fault(MemFault { kind: MemFaultKind::Align, va: base + 2 })
        );
        assert_eq!((r.pc, r.x[3]), (0x800, 0x5555));

        // 3. Upper-half address (bit 55 set) in EL0: Fault (never reaches memory)
        r.x[2] = 0xffff_8000_0000_0000;
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, enc_ldapr(3, 2, 3)),
            EmuResult::Fault(MemFault { kind: MemFaultKind::Fault, va: 0xffff_8000_0000_0000 })
        );
        assert_eq!((r.pc, r.x[3]), (0x800, 0x5555));

        // 4. Address past va_limit (stub region) in EL0: Fault
        r.x[2] = 0x7e_0000_0000;
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, enc_ldapr(3, 2, 3)),
            EmuResult::Fault(MemFault { kind: MemFaultKind::Fault, va: 0x7e_0000_0000 })
        );

        // 5. Write to read-only page via LDADD: Fault, registers & PC untouched
        r.x[2] = base;
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, ldadd_x),
            EmuResult::Fault(MemFault { kind: MemFaultKind::Fault, va: base })
        );
        assert_eq!((r.pc, r.x[3]), (0x800, 0x5555));

        // 6. Read of unmapped page via LDAPR: Fault, registers & PC untouched
        r.x[2] = base + 0x4000;
        assert_eq!(
            emulate_insn(&mut TrapRegs::from_kernel(&mut r), &mut mem, mode, enc_ldapr(3, 2, 3)),
            EmuResult::Fault(MemFault { kind: MemFaultKind::Fault, va: base + 0x4000 })
        );
        assert_eq!((r.pc, r.x[3]), (0x800, 0x5555));
    }

    #[test]
    fn resolve_active_and_summary_formatting() {
        // S24 Ultra (has_hw_pac = true): Auto is OFF (zero overhead), On forces ON, Off is OFF.
        assert!(!resolve_active(NonPacEmu::Auto, true));
        assert!(!resolve_active(NonPacEmu::Off, true));
        assert!(resolve_active(NonPacEmu::On, true));
        // Non-PAC host (has_hw_pac = false): Auto is ON, On is ON, Off is OFF.
        assert!(resolve_active(NonPacEmu::Auto, false));
        assert!(!resolve_active(NonPacEmu::Off, false));
        assert!(resolve_active(NonPacEmu::On, false));

        assert_eq!(format_summary_for(Stats::default()), None);
        let s = Stats { pac: 12, lse: 34, rcpc: 5, faults: 1 };
        assert_eq!(
            format_summary_for(s).as_deref(),
            Some("non-pac-emu: emulated 51 traps (pac 12, lse 34, rcpc 5, faults 1)")
        );
        assert_eq!(format_delta(s, s, 60), None);
        let s2 = Stats { pac: 15, lse: 40, rcpc: 5, faults: 2 };
        assert_eq!(
            format_delta(s2, s, 60).as_deref(),
            Some("non-pac-emu: 60 s: +9 emulated (+3 pac, +6 lse, +0 rcpc, +1 faults; total 60)")
        );
    }
}
