//! DSP-1 to 4, ST010 and ST011: signal processors by NEC. Their whole program is known, so all of it is translated at once.
use crate::lang::tr;
use crate::{asm::*, jit::Jit, machine::Machine};
use std::mem::offset_of;

/// Flags of one accumulator, a byte each.
#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Flags { c: u8, z: u8, s0: u8, s1: u8, ov0: u8, ov1: u8 }
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Nec {
    cyc: u64, next: u64, key: u32,
    a: u16, b: u16, tr: u16, trb: u16, k: u16, l: u16, m: u16, n: u16, dp: u16, rp: u16, dr: u16, sr: u16, so: u16,
    f: [Flags; 2], sp: u32, stack: [u32; 16],
    pub ram: [u16; 2048],
    /// Master clock reached by the ST chips, which work on their own.
    seen: u64,
}
impl Default for Nec { fn default() -> Nec { unsafe { std::mem::zeroed() } } }
const RQM: u32 = 0x8000; const DRS: u16 = 0x1000; const DRC: u16 = 0x400;

macro_rules! at { ($f:ident) => { At(RBX, offset_of!(Nec, $f) as i32) } }
const RAM: i32 = offset_of!(Nec, ram) as i32;

pub struct Core { jit: Jit, big: bool }

/// Program then constants, as dumped.
pub fn plug(m: &mut Machine, data: &[u8]) -> Result<Core, String> {
    let big = data.len() >= 0xD000;
    if data.len() < 0x2000 { return Err(tr("PROGRAMME DE LA PUCE TROP COURT", "CHIP PROGRAM TOO SHORT").into()); }
    let (words, split) = if big { (0x4000usize, 0xC000) } else { (0x800, 0x1800) };
    let code: Vec<u32> = data[..split].chunks_exact(3).map(|b| b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16).collect();
    let table: &'static [u16] = Box::leak(data[split..].chunks_exact(2).map(|b| u16::from_le_bytes([b[0], b[1]])).collect::<Box<[u16]>>());
    let state = &raw mut m.chips.nec as usize;
    let mut jit = Jit::new(state, m as *mut Machine as usize, table.as_ptr() as usize, offset_of!(Nec, key) as i32, offset_of!(Nec, cyc) as i32, 0);
    let mem = m.mem.as_mut_ptr();
    // Every place a jump can lead to: all of them, returns included.
    let mut todo = vec![0u32];
    for (pc, &op) in code.iter().enumerate() {
        if op >> 22 == 2 { let bank = if big { pc as u32 & 0x2000 | (op & 3) << 11 } else { 0 }; todo.push(target(op, bank, big)); if (op >> 13 & 0x1FF) & 0x140 == 0x140 { todo.push(pc as u32 + 1); } }
    }
    // Interrupts and computed jumps are not used by the known programs; `run` translates whatever else is met.
    for key in todo { if (key as usize) < words && !jit.known(key) { unsafe { jit.get(key, mem, |j, a| (None, translate(&code, table.len(), big, j, a, key))); } } }
    m.cores.nec_code = code;
    Ok(Core { jit, big })
}
fn target(op: u32, bank: u32, big: bool) -> u32 {
    let na = op >> 2 & 0x7FF;
    let t = bank | na;
    if !big { return na; }
    match op >> 13 & 0x1FF { 0x100 | 0x140 => t & !0x2000, 0x101 | 0x141 => t | 0x2000, _ => t }
}

/// Runs until the chip waits for the console, or for `limit` instructions.
unsafe fn run(m: *mut Machine, limit: u64) {
    let n = &raw mut (*m).chips.nec;
    (*n).next = (*n).cyc + limit;
    while (*n).cyc < (*n).next {
        let key = (*n).key;
        let core = (*m).cores.nec.as_mut().unwrap_unchecked() as *mut Core;
        let (mem, code) = ((*m).mem.as_mut_ptr(), &raw const (*m).cores.nec_code);
        let big = (*core).big;
        (*core).jit.run(key, mem, |j, a| (None, translate(&*code, if big { 2048 } else { 1024 }, big, j, a, key)));
    }
}
pub fn start(m: &mut Machine) {
    m.chips.nec = Nec::default();
    if m.cores.nec.as_ref().is_some_and(|c| !c.big) { unsafe { run(m, 100_000); } }
}
impl Nec { pub fn back(&mut self, n: u64) { self.seen = self.seen.saturating_sub(n); } }
/// The ST chips compute while the console does something else.
pub fn catch_up(m: &mut Machine) {
    if !m.cores.nec.as_ref().is_some_and(|c| c.big) { return; }
    let gone = m.cpu.cyc.saturating_sub(m.chips.nec.seen) / 2;
    if gone > 0 { m.chips.nec.seen = m.cpu.cyc; unsafe { run(m, gone.min(200_000)); } }
}
fn answer(m: &mut Machine) { if m.cores.nec.as_ref().is_some_and(|c| !c.big) { unsafe { run(m, 200_000); } } }

pub fn status(m: &mut Machine) -> u8 { catch_up(m); (m.chips.nec.sr >> 8) as u8 }
pub fn read(m: &mut Machine) -> u8 {
    catch_up(m);
    let n = &mut m.chips.nec;
    let v = if n.sr & DRC != 0 { n.sr &= !(RQM as u16); n.dr as u8 }
        else if n.sr & DRS == 0 { n.sr |= DRS; return n.dr as u8; } else { n.sr &= !(DRS | RQM as u16); (n.dr >> 8) as u8 };
    answer(m);
    v
}
pub fn write(m: &mut Machine, v: u8) {
    catch_up(m);
    let n = &mut m.chips.nec;
    if n.sr & DRC != 0 { n.sr &= !(RQM as u16); n.dr = n.dr & 0xFF00 | v as u16; }
    else if n.sr & DRS == 0 { n.sr |= DRS; n.dr = n.dr & 0xFF00 | v as u16; return; }
    else { n.sr &= !(DRS | RQM as u16); n.dr = n.dr & 0xFF | (v as u16) << 8; }
    answer(m);
}

struct Tr<'a> { a: &'a mut Asm, j: &'a mut Jit, big: bool, consts: usize, moved: bool }
impl Tr<'_> {
    fn dp(&mut self, extra: u32) { let big = self.big; self.a.ld(2, RAX, at!(dp)); if extra != 0 { self.a.alui(OR, 4, R(RAX), extra); } self.a.alui(AND, 4, R(RAX), if big { 0x7FF } else { 0xFF }); }
    fn rom(&mut self, to: u8) { let n = self.consts as u32; self.a.ld(2, RAX, at!(rp)); self.a.alui(AND, 4, R(RAX), n - 1); self.a.ld(2, to, Ix(R13, RAX, 1, 0)); }
    /// The internal bus, in R8.
    fn source(&mut self, s: u32) {
        let from = match s {
            0 => at!(trb), 1 => at!(a), 2 => at!(b), 3 => at!(tr), 4 => at!(dp), 5 => at!(rp),
            6 => { self.rom(R8); return; }
            7 => { let s1 = (offset_of!(Nec, f) + offset_of!(Flags, s1)) as i32; self.a.ld(1, RAX, At(RBX, s1)); self.a.movi(R8, 0x8000); self.a.alu(SUB, 4, R8, R(RAX)); return; }
            8 | 9 => { self.a.ld(2, R8, at!(dr)); if s == 8 { self.a.alui(OR, 4, at!(sr), RQM); } return; }
            10 => at!(sr), 13 => at!(k), 14 => at!(l),
            15 => { self.dp(0); self.a.ld(2, R8, Ix(RBX, RAX, 1, RAM)); return; }
            _ => { self.a.movi(R8, 0); return; }
        };
        self.a.ld(2, R8, from);
    }
    /// Stores R8.
    fn store(&mut self, d: u32) {
        let to = match d {
            1 => at!(a), 2 => at!(b), 3 => at!(tr), 4 => { let big = self.big; self.a.alui(AND, 4, R(R8), if big { 0x7FF } else { 0xFF }); at!(dp) }
            5 => { let n = self.consts as u32; self.a.alui(AND, 4, R(R8), n - 1); at!(rp) }
            6 => { self.a.alui(OR, 4, at!(sr), RQM); at!(dr) }
            // Only some bits of the status are its own to write.
            7 => { self.a.alui(AND, 4, R(R8), 0x6F83); self.a.alui(AND, 2, at!(sr), 0x907C); self.a.alum(OR, 2, at!(sr), R8); return; }
            8 | 9 => at!(so),
            10 | 13 => { self.moved = true; if d == 10 { at!(k) } else { at!(l) } }
            11 => { self.moved = true; self.a.st(2, at!(k), R8); self.rom(RCX); self.a.st(2, at!(l), RCX); return; }
            12 => { self.moved = true; self.a.st(2, at!(l), R8); self.dp(0x40); self.a.ld(2, RCX, Ix(RBX, RAX, 1, RAM)); self.a.st(2, at!(k), RCX); return; }
            14 => at!(trb),
            15 => { self.dp(0); self.a.st(2, Ix(RBX, RAX, 1, RAM), R8); return; }
            _ => return,
        };
        self.a.st(2, to, R8);
    }
    fn alu(&mut self, op: u32, p: u32, second: bool) {
        let f = |k: usize, o: usize| At(RBX, (offset_of!(Nec, f) + k * size_of::<Flags>() + o) as i32);
        let me = second as usize;
        let (c, z, s0, s1, ov0, ov1) = (f(me, 0), f(me, 1), f(me, 2), f(me, 3), f(me, 4), f(me, 5));
        // Q in EDX, P in ECX, result in R9.
        match p { 0 => { self.dp(0); self.a.ld(2, RCX, Ix(RBX, RAX, 1, RAM)); } 1 => self.a.mov(4, RCX, R8), 2 => self.a.ld(2, RCX, at!(m)), _ => self.a.ld(2, RCX, at!(n)) }
        let acc = if second { at!(b) } else { at!(a) };
        self.a.ld(2, RDX, acc);
        self.a.mov(4, R9, RDX);
        let other = f(1 - me, 0);
        let mut carry = true;
        match op {
            1..=3 => self.a.alu([OR, AND, XOR][op as usize - 1], 4, R9, R(RCX)),
            4..=9 => {
                if op > 7 { self.a.movi(RCX, 1); }
                if op == 6 || op == 7 { self.a.alui(CMP, 1, other, 1); self.a.set(NC, R(RAX)); self.a.ld(1, RAX, R(RAX)); }
                self.a.alu(if op & 1 != 0 { ADD } else { SUB }, 4, R9, R(RCX));
                if op == 6 || op == 7 { self.a.alu(if op & 1 != 0 { ADD } else { SUB }, 4, R9, R(RAX)); }
                self.a.ld(2, R9, R(R9));
                self.a.alu(CMP, 4, R9, R(RDX)); self.a.set(if op & 1 != 0 { C } else { 7 }, c);
                // Overflow: the signs of Q and P agree (or not, when subtracting) and that of the result differs from Q.
                self.a.alu(XOR, 4, RCX, R(RDX)); if op & 1 != 0 { self.a.un(2, 4, R(RCX)); }
                self.a.mov(4, RAX, R9); self.a.alu(XOR, 4, RAX, R(RDX)); self.a.alu(AND, 4, RAX, R(RCX));
                self.a.testi(4, R(RAX), 0x8000); self.a.set(NZ, ov0);
                let no = self.a.jcc(Z);
                self.a.testi(4, R(R9), 0x8000); self.a.set(Z, R(RAX)); self.a.alu(XOR, 1, RAX, ov1); self.a.st(1, s1, RAX);
                self.a.alui(XOR, 1, ov1, 1);
                self.a.land(no);
                carry = false;
            }
            10 => self.a.un(2, 4, R(R9)),
            11 => { self.a.mov(4, RAX, RDX); self.a.alui(AND, 4, R(RAX), 0x8000); self.a.sh(SHR, 4, R(R9), 1); self.a.alu(OR, 4, R9, R(RAX)); self.a.alui(AND, 4, R(RDX), 1); self.a.st(1, c, RDX); }
            12 => { self.a.ld(1, RAX, other); self.a.lea(4, R9, Ix(RAX, RDX, 1, 0)); self.a.sh(SHR, 4, R(RDX), 15); self.a.st(1, c, RDX); }
            13 => { self.a.sh(SHL, 4, R(R9), 2); self.a.alui(OR, 4, R(R9), 3); }
            14 => { self.a.sh(SHL, 4, R(R9), 4); self.a.alui(OR, 4, R(R9), 15); }
            _ => self.a.sh(ROL, 2, R(R9), 8),
        }
        if carry { if !matches!(op, 11 | 12) { self.a.sti(1, c, 0); } self.a.sti(1, ov0, 0); self.a.sti(1, ov1, 0); }
        self.a.st(2, acc, R9);
        self.a.ld(2, R9, R(R9));
        self.a.test(4, R9, R9); self.a.set(Z, z);
        self.a.sh(SHR, 4, R(R9), 15); self.a.st(1, s0, R9);
        // Until an overflow, the second sign follows the first.
        if carry { self.a.st(1, s1, R9); } else { self.a.alui(CMP, 1, ov1, 0); let no = self.a.jcc(NZ); self.a.alui(CMP, 1, ov0, 0); let no2 = self.a.jcc(NZ); self.a.st(1, s1, R9); self.a.land(no); self.a.land(no2); }
    }
    fn product(&mut self) {
        if !std::mem::take(&mut self.moved) { return; }
        self.a.lds(2, RAX, at!(k)); self.a.lds(2, RCX, at!(l)); self.a.imul(4, RAX, R(RCX));
        self.a.lea(4, RCX, Ix(RAX, RAX, 0, 0)); self.a.st(2, at!(n), RCX); self.a.sh(SAR, 4, R(RAX), 15); self.a.st(2, at!(m), RAX);
    }
}

fn translate(code: &[u32], consts: usize, big: bool, j: &mut Jit, a: &mut Asm, key: u32) -> u32 {
    const KEY: i32 = offset_of!(Nec, key) as i32;
    let mask = code.len() as u32 - 1;
    let mut t = Tr { a, j, big, consts, moved: false };
    t.a.alu(CMP, 8, R12, at!(next));
    let leave = t.j.leave;
    let go = t.a.jcc(C);
    t.a.call_to(leave); t.a.d(key);
    t.a.land(go);
    let from = t.a.buf.len();
    t.a.alui(ADD, 8, R(R12), 0x100); // patched below with the number of instructions
    let mut pc = key;
    for n in 1.. {
        let op = code[(pc & mask) as usize];
        let here = pc;
        pc = (pc + 1) & mask;
        let mut open = n < 64;
        match op >> 22 {
            0 | 1 => {
                let (alu, dst) = (op >> 16 & 15, op & 15);
                t.source(op >> 4 & 15);
                if alu != 0 { t.a.mov(4, R10, R8); t.alu(alu, op >> 20 & 3, op & 0x8000 != 0); t.a.mov(4, R8, R10); }
                t.store(dst);
                if dst != 4 {
                    let (low, high) = (op >> 13 & 3, op >> 9 & 15);
                    if low != 0 {
                        t.a.ld(2, RAX, at!(dp)); t.a.mov(4, RCX, RAX); t.a.alui(AND, 4, R(RAX), 0xFFF0);
                        match low { 1 => t.a.alui(ADD, 4, R(RCX), 1), 2 => t.a.alui(SUB, 4, R(RCX), 1), _ => t.a.movi(RCX, 0) }
                        t.a.alui(AND, 4, R(RCX), 15); t.a.alu(OR, 4, RAX, R(RCX)); t.a.st(2, at!(dp), RAX);
                    }
                    if high != 0 { t.a.alui(XOR, 2, at!(dp), high << 4); }
                }
                if op & 0x100 != 0 && dst != 5 { t.a.alui(SUB, 2, at!(rp), 1); }
                t.product();
                if op >> 22 == 1 {
                    t.a.alui(SUB, 4, at!(sp), 1); t.a.ld(4, RAX, at!(sp)); t.a.alui(AND, 4, R(RAX), 15); t.a.ld(4, RAX, Ix(RBX, RAX, 2, offset_of!(Nec, stack) as i32));
                    let i = t.j.indirect; t.a.jmp_to(i);
                    finish(&mut t, from, n, None, KEY);
                    return n;
                }
            }
            2 => {
                let to = target(op, if big { here & 0x2000 | (op & 3) << 11 } else { 0 }, big);
                let how = op >> 13 & 0x1FF;
                let f = |k: usize, o: usize| At(RBX, (offset_of!(Nec, f) + k * size_of::<Flags>() + o) as i32);
                match how {
                    0 => { t.a.ld(2, RAX, at!(so)); t.a.alui(AND, 4, R(RAX), mask); let i = t.j.indirect; t.a.jmp_to(i); finish(&mut t, from, n, None, KEY); return n; }
                    0x080..=0x0AE => {
                        // Carry, zero, overflows, signs; for A then B; clear then set.
                        let place = [0, 1, 4, 5, 2, 3][(how as usize - 0x80) >> 3];
                        t.a.alui(CMP, 1, f(how as usize >> 2 & 1, place), 0);
                        let skip = t.a.jcc(if how & 2 != 0 { Z } else { NZ });
                        t.j.link(t.a, KEY, to); t.a.land(skip);
                    }
                    0x0B0..=0x0B3 => {
                        t.a.ld(2, RAX, at!(dp)); t.a.alui(AND, 4, R(RAX), 15); t.a.alui(CMP, 4, R(RAX), if how & 2 != 0 { 15 } else { 0 });
                        let skip = t.a.jcc(if how & 1 != 0 { Z } else { NZ });
                        t.j.link(t.a, KEY, to); t.a.land(skip);
                    }
                    0x0BC | 0x0BE => {
                        t.a.testi(2, at!(sr), RQM);
                        let skip = t.a.jcc(if how == 0xBE { Z } else { NZ });
                        // Waiting for the console: nothing more can happen until it answers.
                        if to == here { t.a.sti(8, at!(next), 0); t.a.call_to(leave); t.a.d(here); } else { t.j.link(t.a, KEY, to); }
                        t.a.land(skip);
                    }
                    0x100 | 0x101 | 0x140 | 0x141 => {
                        if how & 0x40 != 0 {
                            t.a.ld(4, RAX, at!(sp)); t.a.alui(AND, 4, R(RAX), 15); t.a.sti(4, Ix(RBX, RAX, 2, offset_of!(Nec, stack) as i32), pc); t.a.alui(ADD, 4, at!(sp), 1);
                        }
                        pc = to;
                        open = false;
                    }
                    // Serial lines, connected to nothing.
                    0x0B4 | 0x0B8 => { pc = to; open = false; }
                    _ => {}
                }
            }
            _ => { t.a.movi(R8, op >> 6 & 0xFFFF); t.store(op & 15); t.product(); }
        }
        if !open { finish(&mut t, from, n, Some(pc), KEY); return n; }
    }
    0
}
fn finish(t: &mut Tr, from: usize, n: u32, next: Option<u32>, key: i32) {
    t.a.buf[from + 3..from + 7].copy_from_slice(&n.to_le_bytes());
    if let Some(pc) = next { t.j.link(t.a, key, pc); }
}
