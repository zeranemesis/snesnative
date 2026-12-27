//! ST018 (Hayazashi Nidan Morita Shougi 2): an ARM of the third version, with its program and its tables inside.
use crate::lang::tr;
use crate::{asm::*, jit::Jit, machine::{Machine, CHIP}};
use std::mem::offset_of;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Arm {
    cyc: u64, next: u64, key: u32, r: [u32; 16],
    n: u8, z: u8, c: u8, v: u8, mode: u8,
    /// What each side sent to the other, and whether it is still to be read.
    here: u8, there: u8, here_full: u8, there_full: u8,
    signal: u8, ready: u8, held: u8,
}
pub struct Core { jit: Jit, rom: Box<[u8]>, get: [usize; 2], put: [usize; 2] }
const RAM: usize = CHIP;
const PROGRAM: usize = 0x20000;
const TABLES: usize = 0x8000;
/// How long the chip takes to start.
const START: u64 = 65536;
macro_rules! at { ($f:ident) => { At(RBX, offset_of!(Arm, $f) as i32) } }
const KEY: i32 = offset_of!(Arm, key) as i32;
fn r(n: u32) -> Rm { At(RBX, offset_of!(Arm, r) as i32 + (n & 15) as i32 * 4) }
// Conditions of the host: sign, below or equal.
const S: u8 = 8; const BE: u8 = 6;

pub fn plug(m: &mut Machine, data: &[u8]) -> Result<(), String> {
    if data.len() < PROGRAM + TABLES { return Err(tr("PROGRAMME DE LA PUCE TROP COURT", "CHIP PROGRAM TOO SHORT").into()); }
    let rom: Box<[u8]> = data[..PROGRAM + TABLES].into();
    let mut jit = Jit::new(&raw mut m.chips.arm as usize, m as *mut Machine as usize, rom.as_ptr() as usize, KEY, offset_of!(Arm, cyc) as i32, 0);
    // Address in EDX, value given in EAX or taken from R8. Its RAM and its tables at once, the rest by Rust.
    let mut get = |w: u8| jit.shared(|a| {
        for (top, mask, base, disp) in [(7, 0x3FFF, RBP, RAM as i32), (5, TABLES as u32 - 1, R13, PROGRAM as i32), (0, PROGRAM as u32 - 1, R13, 0)] {
            a.mov(4, RCX, RDX); a.sh(SHR, 4, R(RCX), 29); a.alui(CMP, 4, R(RCX), top); let no = a.jcc(NZ);
            a.mov(4, RAX, RDX); a.alui(AND, 4, R(RAX), mask & !(w as u32 - 1)); a.ld(w, RAX, Ix(base, RAX, 0, disp));
            // A word read from the middle comes turned round.
            if w == 4 { a.mov(4, RCX, RDX); a.sh(SHL, 4, R(RCX), 3); a.shc(ROR, 4, R(RAX)); }
            a.ret(); a.land(no);
        }
        a.alui(SUB, 8, R(RSP), 40); a.mov(8, RCX, RBP); a.call_far(port_read as *const () as usize); a.alui(ADD, 8, R(RSP), 40); a.ret();
    });
    let get = [get(4), get(1)];
    let mut put = |w: u8| jit.shared(|a| {
        a.mov(4, RCX, RDX); a.sh(SHR, 4, R(RCX), 29); a.alui(CMP, 4, R(RCX), 7); let no = a.jcc(NZ);
        a.alui(AND, 4, R(RDX), 0x3FFF & !(w as u32 - 1)); a.st(w, Ix(RBP, RDX, 0, RAM as i32), R8); a.ret(); a.land(no);
        a.alui(SUB, 8, R(RSP), 40); a.mov(8, RCX, RBP); a.call_far(port_write as *const () as usize); a.alui(ADD, 8, R(RSP), 40); a.ret();
    });
    let put = [put(4), put(1)];
    m.cores.arm = Some(Core { jit, rom, get, put });
    Ok(())
}
/// Starts the program from its beginning.
pub fn start(m: &mut Machine) { m.chips.arm = Arm { cyc: m.cpu.cyc + START, mode: 0xD3, ..Arm::default() }; }

fn status(c: &Arm) -> u8 { c.ready << 7 | c.here_full << 3 | c.signal << 2 | c.there_full }
extern "win64" fn port_read(m: *mut Machine, at: u32) -> u32 {
    let c = unsafe { &mut (*m).chips.arm };
    match (at >> 29, at & 0x3F) {
        (2, 0x10) if c.here_full != 0 => { c.here_full = 0; c.here as u32 }
        (2, 0x20) => status(c) as u32,
        (3, _) => 0x4040_4001,
        _ => 0,
    }
}
extern "win64" fn port_write(m: *mut Machine, at: u32, v: u32) {
    let c = unsafe { &mut (*m).chips.arm };
    match (at >> 29, at & 0x3F) { (2, 0) => { c.there = v as u8; c.there_full = 1; } (2, 0x10) => c.signal = 1, _ => {} }
}
pub fn read(m: &mut Machine, at: u32) -> Option<u8> {
    if at & 0x40_FF00 != 0x3800 { return None; }
    catch_up(m);
    let c = &mut m.chips.arm;
    Some(match at & 6 {
        0 if c.there_full != 0 => { c.there_full = 0; c.there }
        2 => { c.signal = 0; 0 }
        4 => status(c),
        _ => 0,
    })
}
pub fn write(m: &mut Machine, at: u32, v: u8) {
    if at & 0x40_FF00 != 0x3800 { return; }
    catch_up(m);
    let c = &mut m.chips.arm;
    match at & 6 {
        2 => { c.here = v; c.here_full = 1; }
        4 => { let old = c.held; if (old | v & 1) != 0 { start(m); } m.chips.arm.held = v & 1; }
        _ => {}
    }
}
impl Arm { pub fn back(&mut self, n: u64) { self.cyc = self.cyc.saturating_sub(n); } }
pub fn catch_up(m: &mut Machine) {
    if m.chips.arm.held != 0 { return; }
    let to = m.cpu.cyc;
    let m: *mut Machine = m;
    unsafe {
        let c = &raw mut (*m).chips.arm;
        while (*c).cyc < to {
            (*c).ready = 1;
            (*c).next = to;
            let key = (*c).key;
            let mem = &raw mut (*m).mem as *mut u8;
            let core = (*m).cores.arm.as_mut().unwrap_unchecked() as *mut Core;
            let (rom, get, put) = (&(*core).rom, (*core).get, (*core).put);
            (*core).jit.run(key, mem, |j, a| (None, translate(rom, get, put, j, a, key)));
        }
    }
}

extern "win64" fn psr_read(c: *const Arm) -> u32 { let c = unsafe { &*c }; (c.n as u32) << 31 | (c.z as u32) << 30 | (c.c as u32) << 29 | (c.v as u32) << 28 | c.mode as u32 }
/// `op`: which parts change.
extern "win64" fn psr_write(c: *mut Arm, v: u32, op: u32) {
    let c = unsafe { &mut *c };
    if op & 0x8_0000 != 0 { [c.n, c.z, c.c, c.v] = [31, 30, 29, 28].map(|k| (v >> k & 1) as u8); }
    if op & 0x1_0000 != 0 { c.mode = v as u8; }
}
/// Shift by a register: the value, and the carry in bit 32.
extern "win64" fn shift(v: u32, n: u32, kind: u32, carry: u32) -> u64 {
    let n = n & 255;
    if n == 0 { return v as u64 | (carry as u64) << 32; }
    let (x, c) = match kind {
        0 => (((v as u64) << n.min(33)) as u32, n <= 32 && v as u64 >> (32 - n) & 1 != 0),
        1 => ((v as u64 >> n.min(33)) as u32, v as u64 >> (n - 1).min(63) & 1 != 0),
        2 => ((v as i32 as i64 >> n.min(32)) as u32, v as i32 as i64 >> (n - 1).min(63) & 1 != 0),
        _ => { let x = v.rotate_right(n & 31); (x, x >> 31 != 0) }
    };
    x as u64 | (c as u64) << 32
}

struct Tr<'a> { a: &'a mut Asm, j: &'a mut Jit, pc: u32, cost: u32 }
impl Tr<'_> {
    /// Register `n` into `to`; `ahead`: how far the program counter is.
    fn get(&mut self, to: u8, n: u32, ahead: u32) { if n & 15 == 15 { self.a.movi(to, self.pc + ahead); } else { self.a.ld(4, to, r(n)); } }
    fn pay(&mut self) { self.a.alui(ADD, 8, R(R12), self.cost); }
    fn jump(&mut self, to: u32) { self.pay(); self.j.link(self.a, KEY, to & (PROGRAM as u32 - 1)); }
    /// Goes to EAX.
    fn far(&mut self) { self.a.alui(AND, 4, R(RAX), PROGRAM as u32 - 4); self.pay(); let i = self.j.indirect; self.a.jmp_to(i); }
    /// EAX is negative, or zero.
    fn nz(&mut self) { self.a.test(4, RAX, RAX); self.a.set(S, at!(n)); self.a.set(Z, at!(z)); }
    /// The second operand in ECX, and the carry of the shift where `carry` is set.
    fn operand(&mut self, op: u32, carry: bool) {
        let (kind, n) = (op >> 5 & 3, (op >> 7 & 31) as u8);
        if op & 0x10 != 0 {
            self.get(RCX, op, 12); self.a.ld(4, RDX, r(op >> 8)); self.a.movi(R8, kind); self.a.ld(1, R9, at!(c));
            self.a.call_far(shift as *const () as usize);
            self.a.mov(4, RCX, RAX);
            if carry { self.a.sh(SHR, 8, R(RAX), 32); self.a.st(1, at!(c), RAX); }
            return;
        }
        self.get(RCX, op, 8);
        match (kind, n) {
            (0, 0) => return,
            (0, _) => self.a.sh(SHL, 4, R(RCX), n),
            // By none means by 32.
            (1, 0) => { self.a.sh(SHL, 4, R(RCX), 1); if carry { self.a.set(C, at!(c)); } return self.a.movi(RCX, 0); }
            (2, 0) => { self.a.sh(SAR, 4, R(RCX), 31); if carry { self.a.test(4, RCX, RCX); self.a.set(S, at!(c)); } return; }
            // Through the carry.
            (3, 0) => { self.a.ld(1, RDX, at!(c)); self.a.alui(ADD, 1, R(RDX), 255); self.a.sh(RCR, 4, R(RCX), 1); }
            (1, _) => self.a.sh(SHR, 4, R(RCX), n), (2, _) => self.a.sh(SAR, 4, R(RCX), n), _ => self.a.sh(ROR, 4, R(RCX), n),
        }
        if carry { self.a.set(C, at!(c)); }
    }
    /// Tests condition `c`: the jump taken when it is false.
    fn unless(&mut self, c: u32) -> usize {
        let a = &mut self.a;
        let not = match c >> 1 {
            0 => { a.alui(CMP, 1, at!(z), 0); Z } 1 => { a.alui(CMP, 1, at!(c), 0); Z } 2 => { a.alui(CMP, 1, at!(n), 0); Z } 3 => { a.alui(CMP, 1, at!(v), 0); Z }
            4 => { a.ld(1, RAX, at!(c)); a.alu(CMP, 1, RAX, at!(z)); BE }
            5 => { a.ld(1, RAX, at!(n)); a.alu(CMP, 1, RAX, at!(v)); NZ }
            _ => { a.ld(1, RAX, at!(n)); a.alu(XOR, 1, RAX, at!(v)); a.alu(OR, 1, RAX, at!(z)); NZ }
        };
        a.jcc(not ^ (c & 1) as u8)
    }
}

fn translate(rom: &[u8], get: [usize; 2], put: [usize; 2], j: &mut Jit, a: &mut Asm, key: u32) -> u32 {
    let word = |at: u32| { let k = at as usize & (PROGRAM - 4); u32::from_le_bytes([rom[k], rom[k + 1], rom[k + 2], rom[k + 3]]) };
    let mut t = Tr { a, j, pc: key, cost: 0 };
    t.a.alu(CMP, 8, R12, at!(next));
    let leave = t.j.leave;
    let go = t.a.jcc(C); t.a.call_to(leave); t.a.d(key); t.a.land(go);
    for count in 1.. {
        let op = word(t.pc);
        t.cost += 1;
        let no = if op >> 28 < 14 { Some(t.unless(op >> 28)) } else { None };
        // Whether what follows is never reached.
        let mut end = false;
        let (rn, rd, s) = (op >> 16 & 15, op >> 12 & 15, op & 0x10_0000 != 0);
        match op >> 25 & 7 {
            _ if op >> 28 == 15 => {}
            0 if op & 0x0FC0_00F0 == 0x90 => {
                t.cost += 8;
                t.a.ld(4, RAX, r(op)); t.a.imul(4, RAX, r(op >> 8));
                if op & 0x20_0000 != 0 { t.a.alu(ADD, 4, RAX, r(rd)); }
                t.a.st(4, r(rn), RAX);
                if s { t.nz(); }
            }
            0 if op & 0x0FB0_0FF0 == 0x0100_0090 => {
                // Exchange with the memory.
                t.cost += 3;
                let b = (op >> 22 & 1) as usize;
                t.a.ld(4, RDX, r(rn)); t.a.call_to(get[b]); t.a.mov(4, RSI, RAX);
                t.a.ld(4, RDX, r(rn)); t.a.ld(4, R8, r(op)); t.a.call_to(put[b]); t.a.st(4, r(rd), RSI);
            }
            0 | 1 if op & 0x0190_0000 == 0x0100_0000 => {
                // Flags and mode. The copy that an interrupt keeps does not exist here: there are none.
                if op & 0x20_0000 == 0 { t.a.mov(8, RCX, RBX); t.a.call_far(psr_read as *const () as usize); t.a.st(4, r(rd), RAX); }
                else if op & 0x40_0000 == 0 {
                    if op & 0x200_0000 != 0 { t.a.movi(RDX, (op & 255).rotate_right(op >> 7 & 30)); } else { t.a.ld(4, RDX, r(op)); }
                    t.a.mov(8, RCX, RBX); t.a.movi(R8, op); t.a.call_far(psr_write as *const () as usize);
                }
            }
            k @ (0 | 1) => {
                let what = op >> 21 & 15;
                let logic = matches!(what, 0 | 1 | 8 | 9 | 12..=15);
                if k == 1 {
                    let (n, v) = (op >> 7 & 30, (op & 255).rotate_right(op >> 7 & 30));
                    t.a.movi(RCX, v);
                    if s && logic && n != 0 { t.a.sti(1, at!(c), v >> 31); }
                } else { t.operand(op, s && logic); }
                if !matches!(what, 13 | 15) { t.get(RAX, rn, if k == 0 && op & 0x10 != 0 { 12 } else { 8 }); }
                // The other way round.
                if matches!(what, 3 | 7) { t.a.mov(4, RDX, RAX); t.a.mov(4, RAX, RCX); t.a.mov(4, RCX, RDX); }
                let mut borrow = false;
                match what {
                    0 | 8 => t.a.alu(AND, 4, RAX, R(RCX)), 1 | 9 => t.a.alu(XOR, 4, RAX, R(RCX)), 12 => t.a.alu(OR, 4, RAX, R(RCX)),
                    13 => t.a.mov(4, RAX, RCX), 14 => { t.a.un(2, 4, R(RCX)); t.a.alu(AND, 4, RAX, R(RCX)); } 15 => { t.a.mov(4, RAX, RCX); t.a.un(2, 4, R(RAX)); }
                    4 | 11 => t.a.alu(ADD, 4, RAX, R(RCX)),
                    5 => { t.a.ld(1, RDX, at!(c)); t.a.alui(ADD, 1, R(RDX), 255); t.a.alu(ADC, 4, RAX, R(RCX)); }
                    2 | 3 | 10 => { borrow = true; t.a.alu(SUB, 4, RAX, R(RCX)); }
                    _ => { borrow = true; t.a.alui(CMP, 1, at!(c), 1); t.a.alu(SBB, 4, RAX, R(RCX)); }
                }
                if s && rd != 15 || s && what >> 2 == 2 {
                    if !logic { t.a.set(if borrow { NC } else { C }, at!(c)); t.a.set(O, at!(v)); }
                    t.nz();
                }
                if what >> 2 != 2 {
                    if rd == 15 { t.cost += 2; t.far(); end = true; } else { t.a.st(4, r(rd), RAX); }
                }
            }
            k @ (2 | 3) if k == 2 || op & 0x10 == 0 => {
                t.cost += 1 + s as u32;
                let (pre, up, b, back) = (op >> 24 & 1 != 0, op >> 23 & 1 != 0, (op >> 22 & 1) as usize, op >> 21 & 1 != 0);
                let off = op & 0xFFF;
                if k == 2 && rn == 15 && pre && s && b == 0 && rd != 15 {
                    // A number kept beside the program.
                    let at = if up { t.pc + 8 + off } else { t.pc + 8 - off };
                    t.a.sti(4, r(rd), word(at).rotate_right(at % 4 * 8));
                } else {
                    if k == 3 { t.operand(op, false); } else { t.a.movi(RCX, off); }
                    t.get(RDX, rn, 8);
                    t.a.mov(4, RSI, RDX);
                    t.a.alu(if up { ADD } else { SUB }, 4, RSI, R(RCX));
                    if pre { t.a.mov(4, RDX, RSI); }
                    let back = (back || !pre) && rn != 15;
                    if s {
                        if back { t.a.st(4, r(rn), RSI); }
                        t.a.call_to(get[b]);
                        if rd == 15 { t.cost += 2; t.far(); end = true; } else { t.a.st(4, r(rd), RAX); }
                    } else {
                        t.get(R8, rd, 12);
                        t.a.call_to(put[b]);
                        if back { t.a.st(4, r(rn), RSI); }
                    }
                }
            }
            4 => {
                let (pre, up, n) = (op >> 24 & 1 != 0, op >> 23 & 1 != 0, (op & 0xFFFF).count_ones());
                t.cost += n + s as u32;
                t.a.ld(4, RSI, r(rn));
                let new = if up { n * 4 } else { (n * 4).wrapping_neg() };
                let first = match (up, pre) { (true, false) => 0, (true, true) => 4, (false, true) => new, _ => new.wrapping_add(4) } as i32;
                let after = |t: &mut Tr| if op & 0x20_0000 != 0 { t.a.lea(4, RAX, At(RSI, new as i32)); t.a.st(4, r(rn), RAX); };
                if s { after(&mut t); }
                for (k, reg) in (0..16).filter(|k| op >> k & 1 != 0).enumerate() {
                    if !s { t.get(R8, reg, 12); }
                    t.a.lea(4, RDX, At(RSI, first + k as i32 * 4));
                    t.a.call_to(if s { get[0] } else { put[0] });
                    if s && reg == 15 { t.cost += 2; t.far(); end = true; } else if s { t.a.st(4, r(reg), RAX); }
                }
                if !s { after(&mut t); }
            }
            5 => {
                t.cost += 2;
                if op >> 24 & 1 != 0 { t.a.sti(4, r(14), t.pc + 4); }
                let to = t.pc.wrapping_add(8).wrapping_add(((op << 8) as i32 >> 6) as u32);
                t.jump(to);
                end = true;
            }
            // Coprocessors, calls to a system: the program has none.
            _ => {}
        }
        if let Some(no) = no { t.a.land(no); }
        t.pc += 4;
        if end && no.is_none() { return count * 4; }
        if count == 64 { let k = t.pc; t.jump(k); return count * 4; }
    }
    0
}

#[test]
fn shifts() {
    assert_eq!(shift(0x8000_0001, 1, 0, 0), 1 << 32 | 2);
    assert_eq!(shift(1, 32, 0, 0), 1 << 32);
    assert_eq!(shift(1, 33, 0, 1), 0);
    assert_eq!(shift(0x8000_0000, 32, 1, 0), 1 << 32);
    assert_eq!(shift(0x8000_0000, 200, 2, 0), 1 << 32 | 0xFFFF_FFFF);
    assert_eq!(shift(3, 1, 3, 0), 1 << 32 | 0x8000_0001);
    assert_eq!(shift(5, 0x100, 2, 1), 1 << 32 | 5);
}
