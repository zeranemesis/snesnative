//! 65816 to x86-64. The same translator serves the console and the SA-1 chip, which only differ by their memory and clock.
use crate::{asm::*, jit::Jit};
use std::mem::offset_of;

/// Mode, in the top byte of a key; the rest is the address. FAST: banks $80 and up answer faster.
pub const M: u32 = 1 << 24; pub const X8: u32 = 2 << 24; pub const E: u32 = 4 << 24; pub const D: u32 = 8 << 24; pub const FAST: u32 = 16 << 24;

/// Registers. N is bit 15 of `nv`, Z means `zv` is zero; `dlc` is the clocks lost when D is not aligned.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Cpu {
    pub cyc: u64, pub next: u64, pub key: u32, pub db: u32,
    pub a: u16, pub x: u16, pub y: u16, pub s: u16, pub d: u16, pub nv: u16, pub zv: u16,
    pub c: u8, pub v: u8, pub i: u8, pub dlc: u8,
    /// Interrupt line, and 1 after WAI, 2 after STP.
    pub line: u8, pub wait: u8, pub nmi: u8,
    /// A long transfer went past an event: one more instruction runs before any interrupt.
    pub late: u8,
    /// Clocks of an internal cycle.
    pub io: u8,
    /// The address being read came in three bytes: its bank was the last thing on the bus.
    pub far: u8,
    /// Waiting loop being run, and when its last turn ended.
    pub spin: u32, pub spin_at: u64,
    /// Last awakening by an interrupt that is refused: place, time, and when something was due.
    pub doze: [u64; 3],
}
const CYC: i32 = offset_of!(Cpu, cyc) as i32; const NEXT: i32 = offset_of!(Cpu, next) as i32; const KEY: i32 = offset_of!(Cpu, key) as i32; const DB: i32 = offset_of!(Cpu, db) as i32;
const A: i32 = offset_of!(Cpu, a) as i32; const X: i32 = offset_of!(Cpu, x) as i32; const Y: i32 = offset_of!(Cpu, y) as i32; const SP: i32 = offset_of!(Cpu, s) as i32; const DP: i32 = offset_of!(Cpu, d) as i32;
const NV: i32 = offset_of!(Cpu, nv) as i32; const ZV: i32 = offset_of!(Cpu, zv) as i32; const CF: i32 = offset_of!(Cpu, c) as i32; const VF: i32 = offset_of!(Cpu, v) as i32; const IF: i32 = offset_of!(Cpu, i) as i32;
const FAR: i32 = offset_of!(Cpu, far) as i32; const SPIN: i32 = offset_of!(Cpu, spin) as i32;
const DLC: i32 = offset_of!(Cpu, dlc) as i32; const LINE: i32 = offset_of!(Cpu, line) as i32; const WAIT: i32 = offset_of!(Cpu, wait) as i32;

pub const KEY_AT: i32 = KEY; pub const CYC_AT: i32 = CYC;

impl Cpu {
    /// P as pushed on the stack, for the mode in `key`.
    pub fn p(&self, key: u32) -> u8 {
        let e = key & E != 0;
        (self.nv >> 8) as u8 & 0x80 | self.v << 6 | ((e || key & M != 0) as u8) << 5 | ((e || key & X8 != 0) as u8) << 4 | ((key & D != 0) as u8) << 3 | self.i << 2 | ((self.zv == 0) as u8) << 1 | self.c
    }
    /// Sets the flags, and gives the mode they imply.
    pub fn set_p(&mut self, p: u8, key: u32) -> u32 {
        self.nv = (p as u16) << 8; self.zv = (p & 2 == 0) as u16; self.v = p >> 6 & 1; self.i = p >> 2 & 1; self.c = p & 1;
        if self.i == 0 && self.line != 0 { self.next = 0; }
        let mut m = key & (E | FAST);
        if p & 0x20 != 0 || m & E != 0 { m |= M; }
        if p & 0x10 != 0 || m & E != 0 { m |= X8; self.x &= 255; self.y &= 255; }
        if p & 8 != 0 { m |= D; }
        m
    }
}

extern "win64" fn get_p(c: &mut Cpu, key: u32) -> u32 { c.p(key) as u32 }
extern "win64" fn set_p(c: &mut Cpu, key: u32, p: u32) -> u32 { c.set_p(p as u8, key) }
/// Exchanges C and E; gives the new mode.
extern "win64" fn xce(c: &mut Cpu, key: u32) -> u32 {
    let (e, was) = (c.c != 0, key & E != 0);
    c.c = was as u8;
    if !e { return key & !E & 0xFF00_0000; }
    c.x &= 255; c.y &= 255; c.s = 0x100 | c.s & 255;
    key & 0xFF00_0000 | E | M | X8
}
/// Decimal addition or subtraction (`op` bit 0), 8 or 16 bits (bit 1).
extern "win64" fn decimal(c: &mut Cpu, op: u32, val: u32) {
    let (digits, sub) = (if op & 2 != 0 { 4 } else { 2 }, op & 1 != 0);
    let bits = digits * 4;
    let mask = (1i32 << bits) - 1;
    let (a, v) = (c.a as i32 & mask, if sub { !(val as i32) & mask } else { val as i32 & mask });
    let mut carry = c.c as i32;
    let mut r = 0;
    for k in 0..digits {
        let at = k * 4;
        let mut t = (a >> at & 15) + (v >> at & 15) + carry;
        if k == digits - 1 {
            let raw = r | t << at;
            c.v = (!(a ^ v) & (a ^ raw) & 1 << (bits - 1) != 0) as u8;
        }
        if sub { if t <= 15 { t -= 6; } }
        else if t > 9 { t += 6; }
        carry = (t > 15) as i32;
        r |= (t & 15) << at;
    }
    c.c = carry as u8;
    c.a = c.a & !(mask as u16) | r as u16;
    c.nv = (r << (16 - bits)) as u16;
    c.zv = r as u16;
}

/// What a waiting loop reads: through D, through DB, from a chip (address above).
const VIA_D: u32 = 1; const VIA_DB: u32 = 2; const CHIP: u32 = 4; const OWN: u32 = 8; const WORD: u32 = 16;
/// A loop that only reads made one more turn. Nothing it reads can change before `next`: all the turns that fit before are counted at once.
extern "win64" fn idle(m: *mut crate::machine::Machine, c: *mut Cpu, key: u32, what: u32) {
    unsafe {
        let (now, turn) = ((*c).cyc, (*c).cyc - (*c).spin_at);
        let again = (*c).spin == key && turn > 0;
        ((*c).spin, (*c).spin_at) = (key, now);
        if !again || now + turn >= (*c).next { return; }
        let (d, bank) = ((*c).d, (*c).db >> 16);
        if what & VIA_D != 0 && !if what & OWN != 0 { d < 0x700 || (0x3000..0x3700).contains(&d) } else { d < 0x1F00 } { return; }
        if what & VIA_DB != 0 && bank & 0x40 != 0 && (bank >> 1 != 0x3F || what & (OWN | CHIP) != 0) { return; }
        let until = if what & CHIP != 0 { crate::chips::ahead(&mut *m, what >> 8, what & WORD != 0, (*c).next) } else { (*c).next };
        if until > now { (*c).cyc += (until - now - 1) / turn * turn; }
        (*c).spin_at = (*c).cyc;
    }
}
/// Whether an instruction can be part of a waiting loop: what it reads. `loaded`: A comes from this turn.
fn waits(own: bool, op: u8, n: u32, w: u8, loaded: &mut bool, sign: &mut bool) -> Option<u32> {
    // Its other bits do change: only a branch on bit 7 may follow.
    if *sign { return None; }
    if matches!(op, 0x25 | 0x2D | 0x29) && !*loaded { return None; }
    if matches!(op, 0xA5 | 0xAD | 0xAF | 0xA9) { *loaded = true; }
    match op {
        0xEA | 0xC9 | 0xE0 | 0xC0 | 0x29 | 0x89 | 0xA9 | 0xA2 | 0xA0 => Some(0),
        0xA5 | 0xA6 | 0xA4 | 0xC5 | 0xE4 | 0xC4 | 0x24 | 0x25 => Some(VIA_D),
        0xAD | 0xAE | 0xAC | 0xCD | 0xEC | 0xCC | 0x2C | 0x2D => match n {
            0..=0x7FE => Some(VIA_DB),
            0x3000..=0x37FE | 0x6000..=0x7FFE if own => Some(VIA_DB),
            0x2300 if own && w == 1 => Some(VIA_DB),
            0x7FF..=0x1FFE if !own => Some(VIA_DB),
            // Bit 7 only changes with the line.
            0x4210 | 0x4212 if !own && w == 1 && matches!(op, 0xAD | 0x2C) => { *sign = true; Some(VIA_DB) }
            0x2300 | 0x3000..=0x37FE if !own => Some(VIA_DB | CHIP | n << 8 | if w == 2 { WORD } else { 0 }),
            _ => None,
        },
        0xAF | 0xCF if !own && (n >> 17 == 0x3F || n & 0x40_0000 == 0 && n & 0xFFFF < 0x1FFF) => Some(0),
        _ => None,
    }
}

/// Shared routines, and what the translator must know of the machine.
#[derive(Clone, Copy)]
pub struct Bus { rd8: usize, rd16: usize, wr8: usize, wr16: usize, pub io: u32,
    /// For the SA-1.
    own: bool }

/// Memory map, one entry for each 8K: a host address less that of the page, or 0 when Rust must answer; then clocks per byte.
#[repr(C)]
pub struct Map { pub rd: [usize; 2048], pub wr: [usize; 2048], pub speed: [u8; 2048] }

pub type Read = extern "win64" fn(*mut crate::machine::Machine, u32) -> u32;
pub type Write = extern "win64" fn(*mut crate::machine::Machine, u32, u32);
/// `changed` gets the host address of a marked byte that was just written.
pub type Changed = extern "win64" fn(*mut crate::machine::Machine, usize);

impl Bus {
    pub fn new(j: &mut Jit, io: u32, read: Read, write: Write, changed: Changed) -> Bus {
        const WR: i32 = 2048 * 8; const SPEED: i32 = 2048 * 16;
        let marks = crate::jit::MARKS as i32;
        // On entry the stack is 8 bytes off.
        let far = |a: &mut Asm, f: usize| {
            a.st(8, At(RBX, CYC), R12); a.mov(8, RCX, RBP); a.alui(SUB, 8, R(RSP), 40); a.call_far(f); a.alui(ADD, 8, R(RSP), 40); a.ld(8, R12, At(RBX, CYC));
        };
        // Address in ESI, kept; result in EAX.
        let rd8 = j.shared(|a| {
            a.mov(4, RCX, RSI); a.sh(SHR, 4, R(RCX), 13);
            a.ld(1, RDX, Ix(R13, RCX, 0, SPEED)); a.alu(ADD, 8, R12, R(RDX));
            a.ld(8, RAX, Ix(R13, RCX, 3, 0)); a.test(8, RAX, RAX);
            let slow = a.jcc(Z);
            a.ld(1, RAX, Ix(RAX, RSI, 0, 0)); a.ret();
            a.land(slow);
            a.mov(4, RDX, RSI); far(a, read as usize); a.ld(1, RAX, R(RAX)); a.ret();
        });
        let rd16 = j.shared(|a| {
            a.lea(4, RCX, At(RSI, 1)); a.testi(4, R(RCX), 0x1FFF);
            let split = a.jcc(Z);
            a.sh(SHR, 4, R(RCX), 13);
            a.ld(8, RAX, Ix(R13, RCX, 3, 0)); a.test(8, RAX, RAX);
            let slow = a.jcc(Z);
            a.ld(1, RDX, Ix(R13, RCX, 0, SPEED)); a.lea(8, R12, Ix(R12, RDX, 1, 0));
            a.ld(2, RAX, Ix(RAX, RSI, 0, 0)); a.ret();
            a.land(split); a.land(slow);
            a.push(RSI); a.alui(SUB, 8, R(RSP), 16);
            a.call_to(rd8); a.st(4, At(RSP, 0), RAX);
            a.alui(ADD, 4, R(RSI), 1); a.alui(AND, 4, R(RSI), 0xFF_FFFF);
            a.call_to(rd8); a.sh(SHL, 4, R(RAX), 8); a.alu(OR, 4, RAX, At(RSP, 0));
            a.alui(ADD, 8, R(RSP), 16); a.pop(RSI); a.ret();
        });
        // Address in ESI and value in EDI, both kept.
        let wr8 = j.shared(|a| {
            a.mov(4, RCX, RSI); a.sh(SHR, 4, R(RCX), 13);
            a.ld(1, RDX, Ix(R13, RCX, 0, SPEED)); a.alu(ADD, 8, R12, R(RDX));
            a.ld(8, RAX, Ix(R13, RCX, 3, WR)); a.test(8, RAX, RAX);
            let slow = a.jcc(Z);
            a.st(1, Ix(RAX, RSI, 0, 0), RDI); a.alui(CMP, 1, Ix(RAX, RSI, 0, marks), 0);
            let code = a.jcc(NZ);
            a.ret();
            a.land(code);
            a.lea(8, RDX, Ix(RAX, RSI, 0, 0)); far(a, changed as usize); a.ret();
            a.land(slow);
            a.mov(4, RDX, RSI); a.ld(1, R8, R(RDI)); far(a, write as usize); a.ret();
        });
        let wr16 = j.shared(|a| {
            a.lea(4, RCX, At(RSI, 1)); a.testi(4, R(RCX), 0x1FFF);
            let split = a.jcc(Z);
            a.sh(SHR, 4, R(RCX), 13);
            a.ld(8, RAX, Ix(R13, RCX, 3, WR)); a.test(8, RAX, RAX);
            let slow = a.jcc(Z);
            a.alui(CMP, 2, Ix(RAX, RSI, 0, marks), 0);
            let code = a.jcc(NZ);
            a.ld(1, RDX, Ix(R13, RCX, 0, SPEED)); a.lea(8, R12, Ix(R12, RDX, 1, 0));
            a.st(2, Ix(RAX, RSI, 0, 0), RDI); a.ret();
            a.land(split); a.land(slow); a.land(code);
            a.push(RSI); a.push(RDI); a.alui(SUB, 8, R(RSP), 8);
            a.call_to(wr8);
            a.alui(ADD, 4, R(RSI), 1); a.alui(AND, 4, R(RSI), 0xFF_FFFF); a.sh(SHR, 4, R(RDI), 8);
            a.call_to(wr8);
            a.alui(ADD, 8, R(RSP), 8); a.pop(RDI); a.pop(RSI); a.ret();
        });
        Bus { rd8, rd16, wr8, wr16, io, own: io == 2 }
    }
}

struct Tr<'a> {
    a: &'a mut Asm, j: &'a mut Jit, b: Bus,
    /// Mode in force, address of the instruction, and of the next one.
    mode: u32, nx: u32,
    /// Code that can follow, for the exploration.
    out: &'a mut Vec<u32>,
}

/// What an instruction does with its operand.
#[derive(Clone, Copy, PartialEq)]
enum Use { Load, Store, Both }

impl Tr<'_> {
    fn cost(&mut self, n: u32) { if n > 0 { self.a.alui(ADD, 8, R(R12), n); } }
    fn w(&self) -> u8 { if self.mode & M != 0 { 1 } else { 2 } }
    fn wx(&self) -> u8 { if self.mode & X8 != 0 { 1 } else { 2 } }
    /// N and Z from `r`, which is kept unless it is ECX.
    fn nz(&mut self, w: u8, r: u8) {
        if w == 1 { self.a.mov(4, RCX, r); self.a.sh(SHL, 4, R(RCX), 8); self.a.st(2, At(RBX, NV), RCX); self.a.st(2, At(RBX, ZV), RCX); }
        else { self.a.st(2, At(RBX, NV), r); self.a.st(2, At(RBX, ZV), r); }
    }
    fn read(&mut self, w: u8) { let f = if w == 1 { self.b.rd8 } else { self.b.rd16 }; self.a.call_to(f); }
    /// Writes EDI at ESI.
    fn write(&mut self, w: u8) { let f = if w == 1 { self.b.wr8 } else { self.b.wr16 }; self.a.call_to(f); }
    fn push(&mut self, w: u8) {
        self.a.ld(2, RSI, At(RBX, SP));
        if w == 2 { self.a.alui(SUB, 4, R(RSI), 1); self.a.ld(2, RSI, R(RSI)); }
        self.write(w);
        self.a.alui(SUB, if self.mode & E != 0 { 1 } else { 2 }, At(RBX, SP), w as u32);
    }
    /// Into EAX.
    fn pull(&mut self, w: u8) {
        self.a.ld(2, RSI, At(RBX, SP));
        self.a.alui(ADD, if self.mode & E != 0 { 1 } else { 2 }, R(RSI), 1);
        self.a.alui(ADD, if self.mode & E != 0 { 1 } else { 2 }, At(RBX, SP), w as u32);
        self.a.ld(2, RSI, R(RSI));
        self.read(w);
    }
    fn call(&mut self, f: usize, key: u32) { self.a.mov(8, RCX, RBX); self.a.movi(RDX, key); self.a.call_far(f); }
    fn link(&mut self, pc: u32) { let k = pc & 0xFF_FFFF | self.mode; self.out.push(k); self.j.link(self.a, KEY, k); }
    /// To the address in EAX, bank included.
    fn far(&mut self) { let (m, i) = (self.mode, self.j.indirect); self.a.alui(OR, 4, R(RAX), m); self.a.jmp_to(i); }
    fn kick(&mut self) { self.a.sti(8, At(RBX, NEXT), 0); }

    /// D + `n`, plus a register: address in ESI.
    fn direct(&mut self, n: u32, index: Option<i32>) {
        self.a.ld(1, RDX, At(RBX, DLC)); self.a.alu(ADD, 8, R12, R(RDX));
        self.a.ld(2, RSI, At(RBX, DP));
        if let Some(r) = index { self.cost(self.b.io); self.a.ld(2, RCX, At(RBX, r)); self.a.lea(4, RSI, Ix(RSI, RCX, 0, n as i32)); self.a.ld(2, RSI, R(RSI)); }
        else if n > 0 { self.a.lea(4, RSI, At(RSI, n as i32)); self.a.ld(2, RSI, R(RSI)); }
    }
    fn stack(&mut self, n: u32) { self.cost(self.b.io); self.a.ld(2, RSI, At(RBX, SP)); self.a.lea(4, RSI, At(RSI, n as i32)); self.a.ld(2, RSI, R(RSI)); }
    /// ESI = data bank : EAX.
    fn data(&mut self) { self.a.ld(4, RSI, At(RBX, DB)); self.a.alu(ADD, 4, RSI, R(RAX)); }
    /// ESI += a register, with the clock lost by stores and page crossings.
    fn index(&mut self, r: i32, u: Use, free: bool) {
        self.a.ld(2, RCX, At(RBX, r));
        if !free {
            if u != Use::Load || self.mode & X8 == 0 { self.cost(self.b.io); }
            else {
                self.a.ld(1, RDX, R(RSI)); self.a.alu(ADD, 4, RDX, R(RCX)); self.a.sh(SHR, 4, R(RDX), 8);
                let io = self.b.io;
                self.a.lea(4, RDX, Ix(RDX, RDX, if io > 2 { 1 } else { 0 }, 0)); if io > 3 { self.a.alu(ADD, 4, RDX, R(RDX)); }
                self.a.alu(ADD, 8, R12, R(RDX));
            }
        }
        self.a.alu(ADD, 4, RSI, R(RCX)); self.a.alui(AND, 4, R(RSI), 0xFF_FFFF);
    }
    fn long_pointer(&mut self) {
        self.read(2); self.a.mov(4, RDI, RAX);
        self.a.alui(ADD, 4, R(RSI), 2); self.a.ld(2, RSI, R(RSI));
        self.read(1); self.a.sh(SHL, 4, R(RAX), 16); self.a.alu(OR, 4, RAX, R(RDI)); self.a.mov(4, RSI, RAX);
    }
    /// Operand address of the regular opcodes, in ESI.
    fn address(&mut self, op: u8, n: u32, u: Use) {
        match op & 0x1F {
            0x01 => { self.direct(n, Some(X)); self.read(2); self.data(); }
            0x03 => self.stack(n),
            0x04..=0x06 => self.direct(n, None),
            0x07 => { self.direct(n, None); self.long_pointer(); }
            0x0C..=0x0E => { self.a.movi(RAX, n); self.data(); }
            0x0F => self.a.movi(RSI, n),
            0x11 => { self.direct(n, None); self.read(2); self.data(); self.index(Y, u, false); }
            0x12 => { self.direct(n, None); self.read(2); self.data(); }
            0x13 => { self.stack(n); self.cost(self.b.io); self.read(2); self.data(); self.index(Y, u, true); }
            0x14..=0x16 => self.direct(n, Some(X)),
            0x17 => { self.direct(n, None); self.long_pointer(); self.index(Y, u, true); }
            0x19 => { self.a.movi(RAX, n); self.data(); self.index(Y, u, false); }
            0x1C..=0x1E => { self.a.movi(RAX, n); self.data(); self.index(X, u, false); }
            _ => { self.a.movi(RSI, n); self.index(X, u, true); }
        }
    }

    /// A op EAX.
    fn math(&mut self, op: u8) {
        let w = self.w();
        let sub = op == 7;
        match op {
            0..=2 => { self.a.alum([OR, AND, XOR][op as usize], w, At(RBX, A), RAX); self.a.ld(2, RAX, At(RBX, A)); self.nz(w, RAX); }
            3 | 7 if self.mode & D != 0 => { self.a.mov(4, R8, RAX); self.call(decimal as *const () as usize, sub as u32 | (w == 2) as u32 * 2); }
            3 | 7 => {
                self.a.ld(w, RDX, At(RBX, A));
                // The carry goes into the host's own.
                if sub { self.a.alui(CMP, 1, At(RBX, CF), 1); } else { self.a.ld(1, RCX, At(RBX, CF)); self.a.alui(ADD, 1, R(RCX), 255); }
                self.a.alu(if sub { SBB } else { ADC }, w, RDX, R(RAX));
                self.a.set(if sub { NC } else { C }, At(RBX, CF)); self.a.set(O, At(RBX, VF));
                self.a.st(w, At(RBX, A), RDX); self.nz(w, RDX);
            }
            5 => { self.a.st(w, At(RBX, A), RAX); self.nz(w, RAX); }
            _ => self.compare(w, A),
        }
    }
    fn compare(&mut self, w: u8, r: i32) {
        self.a.ld(w, RDX, At(RBX, r)); self.a.alu(SUB, w, RDX, R(RAX)); self.a.set(NC, At(RBX, CF)); self.nz(w, RDX);
    }
    /// ASL ROL LSR ROR, 6 = DEC, 7 = INC, on EAX.
    fn shift(&mut self, op: u8, w: u8) {
        match op {
            6 => self.a.alui(SUB, w, R(RAX), 1), 7 => self.a.alui(ADD, w, R(RAX), 1),
            _ => {
                if op & 1 != 0 { self.a.ld(1, RCX, At(RBX, CF)); self.a.alui(ADD, 1, R(RCX), 255); }
                self.a.sh([SHL, RCL, SHR, RCR][op as usize], w, R(RAX), 1);
                self.a.set(C, At(RBX, CF));
            }
        }
        self.nz(w, RAX);
    }
    fn load(&mut self, r: i32, w: u8) { self.a.st(if r == A { w } else { 2 }, At(RBX, r), RAX); self.nz(w, RAX); }
    /// `wait`: the loop this closes only waits.
    fn turn(&mut self, to: u32, wait: Option<u32>) {
        let Some(what) = wait else { return };
        let own = if self.b.own { OWN } else { 0 };
        self.a.st(8, At(RBX, CYC), R12); self.a.mov(8, RCX, RBP); self.a.mov(8, RDX, RBX); self.a.movi(R8, to | self.mode); self.a.movi(R9, what | own);
        self.a.call_far(idle as *const () as usize); self.a.ld(8, R12, At(RBX, CYC));
    }
    fn branch(&mut self, op: u8, to: u32, wait: Option<u32>) {
        let (rm, w, v, cc) = match op >> 6 { 0 => (At(RBX, NV + 1), 1, 0x80, NZ), 1 => (At(RBX, VF), 1, 1, NZ), 2 => (At(RBX, CF), 1, 1, NZ), _ => (At(RBX, ZV), 2, 0xFFFF, Z) };
        self.a.testi(w, rm, v);
        // Bit 5: taken when the flag is set.
        let skip = self.a.jcc(if op & 0x20 != 0 { cc ^ 1 } else { cc });
        self.cost(self.b.io + if self.mode & E != 0 && (to ^ self.nx) & 0xFF00 != 0 { self.b.io } else { 0 });
        self.turn(to, wait);
        self.link(to);
        self.a.land(skip);
        if wait.is_some() { self.a.sti(4, At(RBX, SPIN), 0); }
    }
}

pub const fn length(op: u8, mode: u32) -> u32 {
    let (m, x) = (mode & M != 0, mode & X8 != 0);
    match op {
        0x09 | 0x29 | 0x49 | 0x69 | 0x89 | 0xA9 | 0xC9 | 0xE9 => if m { 2 } else { 3 },
        0xA0 | 0xA2 | 0xC0 | 0xE0 => if x { 2 } else { 3 },
        0x00 | 0x02 | 0x42 | 0xC2 | 0xE2 => 2,
        0x20 | 0xF4 | 0x62 | 0x82 | 0x44 | 0x54 => 3,
        0x22 | 0x5C => 4,
        0x40 | 0x60 => 1,
        _ => match op & 0x1F {
            0x0C..=0x0E | 0x19 | 0x1C..=0x1E => 3,
            0x0F | 0x1F => 4,
            0x08 | 0x0A | 0x0B | 0x18 | 0x1A | 0x1B => 1,
            _ => 2,
        },
    }
}

/// Longest block, in instructions.
const LONG: usize = 48;

/// Translates from `key` on. `fetch`: byte at an address; `speed`: clocks of a byte of code there. Gives the bytes covered;
/// `out` receives the keys that may follow. `ram`: the page can be written, so blocks stay short.
pub fn translate(b: Bus, j: &mut Jit, a: &mut Asm, key: u32, fetch: &dyn Fn(u32) -> u8, speed: u32, out: &mut Vec<u32>, once: bool) -> u32 {
    let bank = key & 0xFF_0000;
    let mut t = Tr { a, j, b, mode: key & 0xFF00_0000, nx: 0, out };
    let mut pc = key & 0xFFFF;
    let mut stubs: Vec<(usize, u32)> = vec![];
    // Carry left by the instruction just before, when known.
    let mut carry = None;
    let mut open = true;
    let mut len = 0;
    // What the block has read so far, if it could be the turn of a waiting loop.
    let (mut wait, mut loaded, mut sign) = (Some(0), false, false);
    for count in 0.. {
        if count == LONG || count > 0 && (once || (pc ^ key) & 0xE000 != 0) { break; }
        t.a.alu(CMP, 8, R12, At(RBX, NEXT));
        stubs.push((t.a.jcc(NC), bank | pc | t.mode));
        let op = fetch(bank | pc);
        let l = length(op, t.mode);
        let n = (1..l).fold(0, |n, k| n | (fetch(bank | (pc + k) & 0xFFFF) as u32) << (k * 8 - 8));
        let here = pc;
        pc = (pc + l) & 0xFFFF;
        len += l;
        t.nx = bank | pc;
        let (io, w, wx) = (b.io, t.w(), t.wx());
        t.a.alui(ADD, 8, R(R12), speed * l + match op {
            0x0A | 0x2A | 0x4A | 0x6A | 0x1A | 0x3A | 0x88 | 0xCA | 0xC8 | 0xE8 | 0x18 | 0x38 | 0x58 | 0x78 | 0xB8 | 0xD8 | 0xF8 | 0xFB | 0xEA | 0xC2 | 0xE2 | 0x8A | 0x98 | 0xA8 | 0xAA | 0x9A | 0xBA | 0x9B | 0xBB | 0x1B | 0x3B | 0x5B | 0x7B
            | 0x08 | 0x48 | 0x5A | 0xDA | 0x0B | 0x4B | 0x8B | 0x62 | 0x20 | 0xFC | 0x22 | 0x7C | 0x82 | 0x80 => io,
            0xEB | 0x28 | 0x68 | 0x7A | 0xFA | 0x2B | 0xAB | 0x6B | 0x40 | 0x44 | 0x54 | 0xCB | 0xDB => 2 * io,
            0x60 => 3 * io, _ => 0 });
        let mut new_carry = None;
        let rel = |n: u32| bank | pc.wrapping_add(n as u8 as i8 as u32) & 0xFFFF;
        match op {
            0xEA | 0x42 => {}
            0x18 => { t.a.sti(1, At(RBX, CF), 0); new_carry = Some(false); }
            0x38 => { t.a.sti(1, At(RBX, CF), 1); new_carry = Some(true); }
            0xB8 => t.a.sti(1, At(RBX, VF), 0),
            0x78 => t.a.sti(1, At(RBX, IF), 1),
            0xD8 => t.mode &= !D, 0xF8 => t.mode |= D,
            0x58 | 0xC2 | 0xE2 => {
                let (n, set) = if op == 0x58 { (4, 0) } else { (n, (op == 0xE2) as u32) };
                if n & 1 != 0 { t.a.sti(1, At(RBX, CF), set); }
                if n & 2 != 0 { t.a.sti(2, At(RBX, ZV), 1 - set); }
                if n & 0x40 != 0 { t.a.sti(1, At(RBX, VF), set); }
                if n & 0x80 != 0 { t.a.sti(2, At(RBX, NV), set << 15); }
                if n & 4 != 0 {
                    t.a.sti(1, At(RBX, IF), set);
                    if set == 0 { t.a.alui(CMP, 1, At(RBX, LINE), 0); let no = t.a.jcc(Z); t.kick(); t.a.land(no); }
                }
                let bits = (n >> 5 & 1) * M | (n >> 4 & 1) * X8 | (n >> 3 & 1) * D;
                if set == 0 { t.mode &= !(bits & if t.mode & E != 0 { D } else { !0 }); }
                else {
                    if bits & X8 & !t.mode != 0 { t.a.sti(1, At(RBX, X + 1), 0); t.a.sti(1, At(RBX, Y + 1), 0); }
                    t.mode |= bits;
                }
            }
            0xFB => match carry {
                Some(c) if (t.mode & E != 0) == c => {}
                Some(false) => { t.a.sti(1, At(RBX, CF), 1); t.mode &= !E; }
                _ => { let m = t.mode; t.call(xce as *const () as usize, m); t.a.alui(OR, 4, R(RAX), bank | pc); let i = t.j.indirect; t.a.jmp_to(i); open = false; }
            },
            // Transfers.
            0xAA | 0xA8 | 0xBA | 0x9B | 0xBB => {
                let (from, to) = match op { 0xAA => (A, X), 0xA8 => (A, Y), 0xBA => (SP, X), 0x9B => (X, Y), _ => (Y, X) };
                t.a.ld(wx, RAX, At(RBX, from)); t.load(to, wx);
            }
            0x8A | 0x98 => { t.a.ld(w, RAX, At(RBX, if op == 0x8A { X } else { Y })); t.load(A, w); }
            0x9A | 0x1B => {
                t.a.ld(2, RAX, At(RBX, if op == 0x9A { X } else { A }));
                t.a.st(if t.mode & E != 0 { 1 } else { 2 }, At(RBX, SP), RAX);
            }
            0x3B | 0x7B => { t.a.ld(2, RAX, At(RBX, if op == 0x3B { SP } else { DP })); t.a.st(2, At(RBX, A), RAX); t.nz(2, RAX); }
            0x5B | 0x2B => {
                if op == 0x5B { t.a.ld(2, RAX, At(RBX, A)); } else { t.pull(2); }
                t.a.st(2, At(RBX, DP), RAX); t.nz(2, RAX);
                t.a.alu(XOR, 4, RCX, R(RCX)); t.a.test(1, RAX, RAX); t.a.set(NZ, R(RCX)); t.a.un(3, 4, R(RCX)); t.a.alui(AND, 4, R(RCX), io); t.a.st(1, At(RBX, DLC), RCX);
            }
            0xEB => { t.a.ld(2, RAX, At(RBX, A)); t.a.sh(ROL, 2, R(RAX), 8); t.a.st(2, At(RBX, A), RAX); t.nz(1, RAX); }
            0x1A | 0x3A | 0x0A | 0x2A | 0x4A | 0x6A => {
                t.a.ld(w, RAX, At(RBX, A));
                t.shift(match op { 0x1A => 7, 0x3A => 6, _ => op >> 5 }, w);
                t.a.st(w, At(RBX, A), RAX);
            }
            0x88 | 0xCA | 0xC8 | 0xE8 => {
                let r = if matches!(op, 0x88 | 0xC8) { Y } else { X };
                t.a.ld(2, RAX, At(RBX, r)); t.a.alui(if matches!(op, 0x88 | 0xCA) { SUB } else { ADD }, wx, R(RAX), 1); t.load(r, wx);
            }
            // Stack.
            0x08 => { let m = t.mode; t.call(get_p as *const () as usize, m); t.a.mov(4, RDI, RAX); t.push(1); }
            0x48 | 0x5A | 0xDA | 0x0B => {
                let (r, w) = match op { 0x48 => (A, w), 0x5A => (Y, wx), 0xDA => (X, wx), _ => (DP, 2) };
                t.a.ld(2, RDI, At(RBX, r)); t.push(w);
            }
            0x4B => { t.a.movi(RDI, bank >> 16); t.push(1); }
            0x8B => { t.a.ld(1, RDI, At(RBX, DB + 2)); t.push(1); }
            0xAB => { t.pull(1); t.nz(1, RAX); t.a.sh(SHL, 4, R(RAX), 16); t.a.st(4, At(RBX, DB), RAX); }
            0x68 => { t.pull(w); t.load(A, w); }
            0x7A | 0xFA => { t.pull(wx); t.load(if op == 0x7A { Y } else { X }, wx); }
            0xF4 => { t.a.movi(RDI, n); t.push(2); }
            0x62 => { t.a.movi(RDI, (pc + n) & 0xFFFF); t.push(2); }
            0xD4 => { t.direct(n, None); t.read(2); t.a.mov(4, RDI, RAX); t.push(2); }
            0x28 => {
                t.pull(1); t.a.mov(4, R8, RAX);
                let m = t.mode;
                t.call(set_p as *const () as usize, m);
                t.a.alui(OR, 4, R(RAX), bank | pc);
                // Most of the time the mode is the one of the matching PHP.
                t.out.push(bank | pc | m);
                let i = t.j.indirect; t.a.jmp_to(i);
                open = false;
            }
            // Jumps.
            0x10 | 0x30 | 0x50 | 0x70 | 0x90 | 0xB0 | 0xD0 | 0xF0 => { let to = rel(n); t.branch(op, to, wait.filter(|_| to | t.mode == key && (!sign || op & 0xDF == 0x10))); wait = None; }
            0x80 => { let to = rel(n); if to | t.mode == key && count == 0 { t.turn(to, wait); } t.link(to); open = false; }
            0x82 => { t.link(bank | (pc + n) & 0xFFFF); open = false; }
            0x4C => { t.link(bank | n); open = false; }
            0x5C => { t.link(n); open = false; }
            0x20 => { t.a.movi(RDI, (pc + 0xFFFF) & 0xFFFF); t.push(2); t.link(bank | n); open = false; t.out.push(bank | pc | t.mode); }
            0x22 => {
                t.a.movi(RDI, bank >> 16); t.push(1); t.a.movi(RDI, (pc + 0xFFFF) & 0xFFFF); t.push(2);
                t.link(n); open = false; t.out.push(bank | pc | t.mode);
            }
            0x60 => { t.pull(2); t.a.alui(ADD, 2, R(RAX), 1); t.a.ld(2, RAX, R(RAX)); t.a.alui(OR, 4, R(RAX), bank); t.far(); open = false; }
            0x6B => {
                t.pull(2); t.a.alui(ADD, 2, R(RAX), 1); t.a.ld(2, RDI, R(RAX));
                t.pull(1); t.a.sh(SHL, 4, R(RAX), 16); t.a.alu(OR, 4, RAX, R(RDI)); t.far(); open = false;
            }
            0x40 => {
                t.pull(1); t.a.mov(4, R8, RAX);
                let m = t.mode;
                t.call(set_p as *const () as usize, m); t.a.mov(4, R14, RAX);
                t.pull(2);
                if m & E != 0 { t.a.alui(OR, 4, R(RAX), bank); } else { t.a.mov(4, RDI, RAX); t.pull(1); t.a.sh(SHL, 4, R(RAX), 16); t.a.alu(OR, 4, RAX, R(RDI)); }
                t.a.alu(OR, 4, RAX, R(R14));
                let i = t.j.indirect; t.a.jmp_to(i);
                open = false;
            }
            0x6C => { t.a.movi(RSI, n); t.read(2); t.a.alui(OR, 4, R(RAX), bank); t.far(); open = false; }
            0xDC => { t.a.movi(RSI, n); t.long_pointer(); t.far(); open = false; }
            0x7C | 0xFC => {
                if op == 0xFC { t.a.movi(RDI, (pc + 0xFFFF) & 0xFFFF); t.push(2); t.out.push(bank | pc | t.mode); }
                t.a.ld(2, RSI, At(RBX, X)); t.a.lea(4, RSI, At(RSI, n as i32)); t.a.ld(2, RSI, R(RSI)); t.a.alui(OR, 4, R(RSI), bank);
                t.read(2); t.a.alui(OR, 4, R(RAX), bank); t.far(); open = false;
                table(bank, n, t.mode, fetch, t.out);
            }
            // Block moves: one byte at a time, so that interrupts still pass.
            0x44 | 0x54 => {
                let (to, from) = ((n & 255) << 16, (n >> 8) << 16);
                t.a.sti(4, At(RBX, DB), to);
                t.a.ld(2, RSI, At(RBX, X)); t.a.alui(OR, 4, R(RSI), from);
                // The bank read comes last in the instruction: it is what an empty place gives back.
                t.a.sti(1, At(RBX, FAR), 1); t.read(1); t.a.sti(1, At(RBX, FAR), 0); t.a.mov(4, RDI, RAX);
                t.a.ld(2, RSI, At(RBX, Y)); t.a.alui(OR, 4, R(RSI), to); t.write(1);
                for r in [X, Y] { t.a.alui(if op == 0x54 { ADD } else { SUB }, wx, At(RBX, r), 1); }
                t.a.alui(SUB, 2, At(RBX, A), 1);
                let done = t.a.jcc(C);
                t.j.link(t.a, KEY, bank | here | t.mode);
                t.a.land(done);
            }
            0x00 | 0x02 => {
                if t.mode & E == 0 { t.a.movi(RDI, bank >> 16); t.push(1); }
                t.a.movi(RDI, pc); t.push(2);
                let m = t.mode;
                t.call(get_p as *const () as usize, m); t.a.mov(4, RDI, RAX); t.push(1);
                t.a.sti(1, At(RBX, IF), 1);
                t.mode &= !D;
                t.a.movi(RSI, match (op, m & E != 0) { (0, false) => 0xFFE6, (0, true) => 0xFFFE, (_, false) => 0xFFE4, _ => 0xFFF4 });
                t.read(2); t.far(); open = false;
            }
            0xCB | 0xDB => {
                t.a.sti(1, At(RBX, WAIT), if op == 0xCB { 1 } else { 2 });
                let leave = t.j.leave; t.a.call_to(leave); t.a.d(bank | pc | t.mode);
                t.out.push(bank | pc | t.mode);
                open = false;
            }
            // Index registers.
            0xA0 | 0xA2 => { t.a.movi(RAX, n); t.load(if op == 0xA0 { Y } else { X }, wx); }
            0xC0 | 0xE0 => { t.a.movi(RAX, n); t.compare(wx, if op == 0xC0 { Y } else { X }); }
            0xA4 | 0xAC | 0xB4 | 0xBC => { t.address(op, n, Use::Load); t.read(wx); t.load(Y, wx); }
            0xA6 | 0xAE => { t.address(op, n, Use::Load); t.read(wx); t.load(X, wx); }
            0xB6 => { t.direct(n, Some(Y)); t.read(wx); t.load(X, wx); }
            0xBE => { t.a.movi(RAX, n); t.data(); t.index(Y, Use::Load, false); t.read(wx); t.load(X, wx); }
            0xC4 | 0xCC | 0xE4 | 0xEC => { t.address(op, n, Use::Load); t.read(wx); t.compare(wx, if op < 0xE0 { Y } else { X }); }
            0x84 | 0x8C | 0x94 | 0x86 | 0x8E | 0x96 => {
                if op == 0x96 { t.direct(n, Some(Y)); } else { t.address(op, n, Use::Store); }
                t.a.ld(2, RDI, At(RBX, if op & 2 == 0 { Y } else { X })); t.write(wx);
            }
            0x64 | 0x74 | 0x9C | 0x9E => { t.address(match op { 0x64 => 4, 0x74 => 0x14, 0x9C => 0xC, _ => 0x1C }, n, Use::Store); t.a.movi(RDI, 0); t.write(w); }
            // Bits.
            0x89 => { t.a.movi(RAX, n); t.a.alu(AND, w, RAX, At(RBX, A)); t.a.ld(w, RAX, R(RAX)); t.a.st(2, At(RBX, ZV), RAX); }
            0x24 | 0x2C | 0x34 | 0x3C => {
                t.address(op, n, Use::Load); t.read(w);
                t.a.mov(4, RCX, RAX); if w == 1 { t.a.sh(SHL, 4, R(RCX), 8); }
                t.a.st(2, At(RBX, NV), RCX); t.a.sh(SHR, 4, R(RCX), 14); t.a.alui(AND, 4, R(RCX), 1); t.a.st(1, At(RBX, VF), RCX);
                t.a.alu(AND, w, RAX, At(RBX, A)); t.a.ld(w, RAX, R(RAX)); t.a.st(2, At(RBX, ZV), RAX);
            }
            0x04 | 0x0C | 0x14 | 0x1C => {
                t.address(if op & 8 == 0 { 4 } else { 0xC }, n, Use::Both); t.read(w); t.cost(io);
                t.a.mov(4, RDI, RAX); t.a.ld(w, RCX, At(RBX, A));
                t.a.mov(4, RDX, RAX); t.a.alu(AND, 4, RDX, R(RCX)); t.a.st(2, At(RBX, ZV), RDX);
                if op & 0x10 == 0 { t.a.alu(OR, 4, RDI, R(RCX)); } else { t.a.un(2, 4, R(RCX)); t.a.alu(AND, 4, RDI, R(RCX)); }
                t.write(w);
            }
            // Read, modify, write.
            _ if op & 7 == 6 => {
                t.address(op, n, Use::Both); t.read(w); t.cost(io); t.shift(op >> 5, w);
                t.a.mov(4, RDI, RAX); t.write(w);
            }
            // The regular ones, on A.
            _ => {
                if op & 0x1F == 9 { t.a.movi(RAX, n); t.math(op >> 5); }
                else if op >> 5 == 4 { t.address(op, n, Use::Store); t.a.ld(2, RDI, At(RBX, A)); t.write(w); }
                else {
                    let far = matches!(op & 0x1F, 7 | 0xF | 0x17 | 0x1F);
                    t.address(op, n, Use::Load);
                    if far { t.a.sti(1, At(RBX, FAR), 1); }
                    t.read(w);
                    if far { t.a.sti(1, At(RBX, FAR), 0); }
                    t.math(op >> 5);
                }
            }
        }
        wait = wait.and_then(|r| waits(t.b.own, op, n, if op & 3 == 1 || op & 0xF == 0xD || op == 0x2C { w } else { wx }, &mut loaded, &mut sign).and_then(|s| if r & s & CHIP != 0 && (r ^ s) >> 8 != 0 { None } else { Some(r | s) }));
        carry = new_carry;
        if !open { break; }
    }
    if open { t.link(bank | pc); }
    let leave = t.j.leave;
    for (from, key) in stubs { t.a.land(from); t.a.call_to(leave); t.a.d(key); }
    len
}

/// Entries of a jump table that look like code.
fn table(bank: u32, at: u32, mode: u32, fetch: &dyn Fn(u32) -> u8, out: &mut Vec<u32>) {
    if at < 0x8000 { return; }
    let mut end = 0x1_0000;
    for k in 0..128 {
        let e = at + k * 2;
        if e + 1 >= end { return; }
        let to = fetch(bank | e) as u32 | (fetch(bank | e + 1) as u32) << 8;
        if to < 0x8000 || matches!(fetch(bank | to), 0 | 2 | 0x42 | 0xDB | 0xFF) { return; }
        if to > at { end = end.min(to); }
        out.push(bank | to | mode);
    }
}

#[test]
fn decimal_mode() {
    let run = |a, v, carry, op| { let mut c = Cpu { a, c: carry, ..Cpu::default() }; decimal(&mut c, op, v); (c.a, c.c) };
    assert_eq!(run(0x1299, 0x01, 0, 0), (0x1200, 1));
    assert_eq!(run(0x1299, 0x0901, 1, 2), (0x2201, 0));
    assert_eq!(run(0x0010, 0x01, 1, 1), (0x0009, 1));
    assert_eq!(run(0x1000, 0x2000, 1, 3), (0x9000, 0));
}
