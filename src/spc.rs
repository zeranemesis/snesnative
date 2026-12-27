//! The sound processor: SPC700 to x86-64, its timers and its ports.
use crate::{asm::*, dsp::Dsp, jit::{Jit, MARKS}, machine::{Machine, ARAM}};
use std::mem::offset_of;

/// Mode in a key: direct page 1, and boot ROM visible.
const PAGE: u32 = 1 << 24; pub const BOOT: u32 = 2 << 24;

/// What the sound processor runs when it starts, until the game sent it a program. Written for this project from what games expect of it:
/// - direct page cleared, stack at $EF, then $AA and $BB in ports 0 and 1;
/// - once $CC comes in port 0: address in ports 2 and 3, and port 1 says whether bytes follow (not 0) or the program starts there (0). Port 0 is sent back;
/// - each byte comes in port 1 with its number in port 0, from 0, sent back once taken; a number further ahead starts again with an address;
/// - the program finds A, X and Y at 0, and its address at $00. Some games start again at $FFC0, others at $FFC9.
#[rustfmt::skip]
const IPL: [u8; 64] = [
    // FFC0: A = X = 0, then the stack follows X up to $EF while the page is cleared.
    0xE8,0x00, 0x5D, 0xBD, 0xAF, 0xC8,0xF0, 0xD0,0xFA,
    // FFC9: ready. FFCF: waits for $CC.
    0x8D,0xBB, 0xE8,0xAA, 0xDA,0xF4,
    0xE4,0xF4, 0x68,0xCC, 0xD0,0xFA,
    // FFD5: the address goes to $00, port 0 is sent back, and port 1 chooses.
    0xCD,0x00, 0xBA,0xF6, 0xDA,0x00, 0xE4,0xF4, 0xEB,0xF5, 0xC4,0xF4, 0xDD, 0xD0,0x03,
    0x1F,0x00,0x00,
    // FFE7: number 0 first, kept in Y.
    0xE4,0xF4, 0xD0,0xFC, 0xFD,
    // FFEC: further ahead, an address; behind, wait; otherwise the byte is taken.
    0x7E,0xF4, 0x30,0xE5, 0xD0,0xFA,
    0xE4,0xF5, 0xCB,0xF4, 0xC7,0x00, 0x3A,0x00, 0xFC, 0x2F,0xEF,
    // Not used, then where it starts.
    0x00, 0xC0,0xFF,
];
#[rustfmt::skip]
const CYCLES: [u8; 256] = [
    2,8,4,5,3,4,3,6,2,6,5,4,5,4,6,8, 2,8,4,5,4,5,5,6,5,5,6,5,2,2,4,6, 2,8,4,5,3,4,3,6,2,6,5,4,5,4,5,4, 2,8,4,5,4,5,5,6,5,5,6,5,2,2,3,8,
    2,8,4,5,3,4,3,6,2,6,4,4,5,4,6,6, 2,8,4,5,4,5,5,6,5,5,4,5,2,2,4,3, 2,8,4,5,3,4,3,6,2,6,4,4,5,4,5,5, 2,8,4,5,4,5,5,6,5,5,5,5,2,2,3,6,
    2,8,4,5,3,4,3,6,2,6,5,4,5,2,4,5, 2,8,4,5,4,5,5,6,5,5,5,5,2,2,12,5, 3,8,4,5,3,4,3,6,2,6,4,4,5,2,4,4, 2,8,4,5,4,5,5,6,5,5,5,5,2,2,3,4,
    3,8,4,5,4,5,4,7,2,5,6,4,5,2,4,9, 2,8,4,5,5,6,6,7,4,5,5,5,2,2,6,3, 2,8,4,5,3,4,3,6,2,4,5,3,4,3,4,3, 2,8,4,5,4,5,5,6,3,4,5,4,2,2,4,3,
];

/// `n` holds N in bit 7, Z means `z` is zero.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Spc {
    pub cyc: u64, next: u64, key: u32,
    a: u8, x: u8, y: u8, s: u8, n: u8, z: u8, c: u8, v: u8, h: u8, i: u8, stop: u8, control: u8,
    /// From the console, and to it.
    pub inp: [u8; 4], out: [u8; 4],
    /// What `out` held before, and when it changed: the last instruction may end after the console looks.
    was: [u8; 4], out_at: [u64; 4],
    /// When it last cleared each half of `inp`.
    clear_at: [u64; 2],
    dsp_at: u8, target: [u8; 3], count: [u8; 3], up: [u8; 3],
    /// Clock up to which each timer was counted.
    seen: [u64; 3],
    pub dsp: Dsp,
}
const CYC: i32 = offset_of!(Spc, cyc) as i32; const NEXT: i32 = offset_of!(Spc, next) as i32; const KEY: i32 = offset_of!(Spc, key) as i32;
const A: i32 = offset_of!(Spc, a) as i32; const X: i32 = offset_of!(Spc, x) as i32; const Y: i32 = offset_of!(Spc, y) as i32; const SP: i32 = offset_of!(Spc, s) as i32;
const N: i32 = offset_of!(Spc, n) as i32; const ZF: i32 = offset_of!(Spc, z) as i32; const CF: i32 = offset_of!(Spc, c) as i32; const V: i32 = offset_of!(Spc, v) as i32; const H: i32 = offset_of!(Spc, h) as i32; const I: i32 = offset_of!(Spc, i) as i32;
const STOP: i32 = offset_of!(Spc, stop) as i32;

impl Spc {
    pub fn new() -> Spc {
        Spc { cyc: 0, next: 0, key: 0xFFC0 | BOOT, a: 0, x: 0, y: 0, s: 0xEF, n: 0, z: 1, c: 0, v: 0, h: 0, i: 0, stop: 0, control: 0x80, inp: [0; 4], out: [0; 4], was: [0; 4], out_at: [0; 4], clear_at: [0; 2],
            dsp_at: 0, target: [0; 3], count: [0; 3], up: [0; 3], seen: [0; 3], dsp: Dsp::new() }
    }
    pub fn state(&self) -> String { format!("{:06x} a{:02x} x{:02x} y{:02x} in {:02x?} out {:02x?}", self.key, self.a, self.x, self.y, self.inp, self.out) }
    pub fn sent(&self, k: usize, now: u64) -> u8 { if self.out_at[k] > now { self.was[k] } else { self.out[k] } }
    /// From the console. What arrives while the instruction that clears is still running is cleared with the rest.
    pub fn receive(&mut self, k: usize, v: u8, now: u64) { if now >= self.clear_at[k >> 1] { self.inp[k] = v; } }
    /// Its code changed: it leaves the current block.
    pub fn kick(&mut self) { self.next = 0; }
    fn tick(&mut self, t: usize) {
        let shift = if t == 2 { 4 } else { 7 };
        let n = (self.cyc >> shift) - (self.seen[t] >> shift);
        self.seen[t] = self.cyc;
        if self.control >> t & 1 == 0 || n == 0 { return; }
        // A target of 0 stands for 256.
        let to = if self.target[t] == 0 { 256 } else { self.target[t] as u64 };
        let first = if self.count[t] as u64 >= to { 256 + to } else { to };
        let sum = self.count[t] as u64 + n;
        if sum < first { self.count[t] = sum as u8; return; }
        let past = sum - first;
        self.count[t] = (past % to) as u8;
        self.up[t] = (self.up[t] as u64 + 1 + past / to) as u8 & 15;
    }
    pub fn read(&mut self, at: u32) -> u8 {
        match at {
            0xF2 => self.dsp_at, 0xF3 => self.dsp.regs[self.dsp_at as usize & 127], 0xF4..=0xF7 => self.inp[at as usize - 0xF4],
            0xFD..=0xFF => { let t = at as usize - 0xFD; self.tick(t); std::mem::take(&mut self.up[t]) }
            _ => 0,
        }
    }
    fn write(&mut self, at: u32, v: u8) {
        match at {
            0xF1 => {
                for t in 0..3 { self.tick(t); if v & !self.control & 1 << t != 0 { self.count[t] = 0; self.up[t] = 0; } }
                if v & 0x10 != 0 { self.inp[..2].fill(0); self.clear_at[0] = self.cyc; }
                if v & 0x20 != 0 { self.inp[2..].fill(0); self.clear_at[1] = self.cyc; }
                if (v ^ self.control) & 0x80 != 0 { self.next = 0; }
                self.control = v;
            }
            0xF2 => self.dsp_at = v,
            0xF3 => if self.dsp_at < 128 { self.dsp.write(self.dsp_at, v); },
            0xF4..=0xF7 => { let k = at as usize - 0xF4; self.was[k] = std::mem::replace(&mut self.out[k], v); self.out_at[k] = self.cyc; }
            0xFA..=0xFC => { let t = at as usize - 0xFA; self.tick(t); self.target[t] = v; }
            _ => {}
        }
    }
    fn psw(&self, key: u32) -> u8 { self.n & 0x80 | self.v << 6 | ((key & PAGE != 0) as u8) << 5 | self.h << 3 | self.i << 2 | ((self.z == 0) as u8) << 1 | self.c }
}

extern "win64" fn far_read(m: *mut Machine, at: u32) -> u32 {
    let m = unsafe { &mut *m };
    if at >= 0xFFC0 { return if m.spc.control & 0x80 != 0 { IPL[at as usize - 0xFFC0] } else { m.mem[ARAM + at as usize] } as u32; }
    if matches!(at, 0xF8 | 0xF9) { return m.mem[ARAM + at as usize] as u32; }
    m.spc.read(at) as u32
}
extern "win64" fn far_write(m: *mut Machine, at: u32, v: u32) {
    let m = unsafe { &mut *m };
    m.mem[ARAM + at as usize] = v as u8;
    m.spc.write(at, v as u8);
}
extern "win64" fn changed(m: *mut Machine, host: usize) {
    let m = unsafe { &mut *m };
    let at = host - m.mem.as_ptr() as usize;
    if m.spc_core.jit.changed(at as u32) { m.spc.next = 0; }
    m.marks[at] = 0;
}
extern "win64" fn get_psw(s: &mut Spc, key: u32) -> u32 { s.psw(key) as u32 }
extern "win64" fn set_psw(s: &mut Spc, key: u32, p: u32) -> u32 {
    let p = p as u8;
    (s.n, s.v, s.h, s.i, s.z, s.c) = (p, p >> 6 & 1, p >> 3 & 1, p >> 2 & 1, !p & 2, p & 1);
    key & BOOT | (p as u32 & 0x20) << 19
}
/// The few instructions not worth translating in place: 0 ADDW, 1 SUBW, 2 CMPW, 3 MUL, 4 DIV, 5 DAA, 6 DAS.
extern "win64" fn long(s: &mut Spc, op: u32, val: u32) {
    let ya = (s.y as u32) << 8 | s.a as u32;
    let r = match op {
        0 => {
            let r = ya + val;
            s.c = (r > 0xFFFF) as u8; s.v = (!(ya ^ val) & (ya ^ r) & 0x8000 != 0) as u8; s.h = ((ya ^ val ^ r) & 0x1000 != 0) as u8;
            r
        }
        1 | 2 => {
            let r = ya.wrapping_sub(val);
            s.c = (ya >= val) as u8;
            if op == 1 { s.v = ((ya ^ val) & (ya ^ r) & 0x8000 != 0) as u8; s.h = ((ya ^ val ^ r) & 0x1000 == 0) as u8; }
            r
        }
        3 => { let r = s.y as u32 * s.a as u32; (s.a, s.y) = (r as u8, (r >> 8) as u8); (s.n, s.z) = (s.y, s.y); return; }
        4 => {
            let (y, x) = (s.y as u32, s.x as u32);
            s.v = (y >= x) as u8; s.h = (y & 15 >= x & 15) as u8;
            if y < x << 1 { s.a = (ya / x) as u8; s.y = (ya % x) as u8; }
            else { let t = ya - (x << 9); s.a = (255 - t / (256 - x)) as u8; s.y = (x + t % (256 - x)) as u8; }
            (s.n, s.z) = (s.a, s.a);
            return;
        }
        5 => {
            if s.c != 0 || s.a > 0x99 { s.a = s.a.wrapping_add(0x60); s.c = 1; }
            if s.h != 0 || s.a & 15 > 9 { s.a = s.a.wrapping_add(6); }
            (s.n, s.z) = (s.a, s.a);
            return;
        }
        _ => {
            if s.c == 0 || s.a > 0x99 { s.a = s.a.wrapping_sub(0x60); s.c = 0; }
            if s.h == 0 || s.a & 15 > 9 { s.a = s.a.wrapping_sub(6); }
            (s.n, s.z) = (s.a, s.a);
            return;
        }
    };
    s.n = (r >> 8) as u8; s.z = (r as u16 != 0) as u8;
    if op != 2 { (s.a, s.y) = (r as u8, (r >> 8) as u8); }
}

pub struct Core { pub jit: Jit, rd: usize, wr: usize }
impl Core {
    pub fn new(m: *mut Machine) -> Core {
        let (state, aram) = unsafe { (&raw mut (*m).spc as usize, &raw mut (*m).mem as usize + ARAM) };
        let mut jit = Jit::new(state, m as usize, aram, KEY, CYC, 4);
        let far = |a: &mut Asm, f: usize| {
            a.st(8, At(RBX, CYC), R12); a.mov(8, RCX, RBP); a.alui(SUB, 8, R(RSP), 40); a.call_far(f); a.alui(ADD, 8, R(RSP), 40);
        };
        let rd = jit.shared(|a| {
            a.lea(4, RCX, At(RSI, -0xF0)); a.alui(CMP, 4, R(RCX), 16);
            let io = a.jcc(C);
            a.alui(CMP, 4, R(RSI), 0xFFC0);
            let boot = a.jcc(NC);
            a.ld(1, RAX, Ix(R13, RSI, 0, 0)); a.ret();
            a.land(io); a.land(boot);
            a.mov(4, RDX, RSI); far(a, far_read as *const () as usize); a.ret();
        });
        let wr = jit.shared(|a| {
            a.lea(4, RCX, At(RSI, -0xF0)); a.alui(CMP, 4, R(RCX), 16);
            let io = a.jcc(C);
            a.st(1, Ix(R13, RSI, 0, 0), RDI); a.alui(CMP, 1, Ix(R13, RSI, 0, MARKS as i32), 0);
            let code = a.jcc(NZ);
            a.ret();
            a.land(code);
            a.lea(8, RDX, Ix(R13, RSI, 0, 0)); far(a, changed as *const () as usize); a.ret();
            a.land(io);
            a.mov(4, RDX, RSI); a.ld(1, R8, R(RDI)); far(a, far_write as *const () as usize); a.ret();
        });
        Core { jit, rd, wr }
    }
}

/// Runs the sound side up to `to`, in its own cycles.
/// # Safety
/// `m` must point to a live machine that nothing else borrows.
pub unsafe fn run(m: *mut Machine, to: u64) {
    while (*m).spc.cyc < to {
        // One sample every 32 cycles.
        let s = &mut (*m).spc;
        let sample = (s.cyc | 31) + 1;
        s.next = sample.min(to);
        if s.stop != 0 { s.cyc = s.next; }
        while (*m).spc.cyc < (*m).spc.next {
            let boot = if (*m).spc.control & 0x80 != 0 { BOOT } else { 0 };
            let key = (*m).spc.key & !BOOT | boot;
            let (rd, wr, mem) = ((*m).spc_core.rd, (*m).spc_core.wr, &raw mut (*m).mem as *mut u8);
            (*m).spc_core.jit.run(key, mem, |j, a| translate(rd, wr, j, a, key, mem));
        }
        if (*m).spc.cyc >= sample {
            let (s, mem) = (&mut (*m).spc, &mut (*m).mem);
            s.dsp.sample((&mut mem[ARAM..ARAM + 0x10000]).try_into().unwrap());
        }
    }
}

struct Tr<'a> { a: &'a mut Asm, j: &'a mut Jit, rd: usize, wr: usize, mode: u32 }
impl Tr<'_> {
    fn nz(&mut self, r: u8) { self.a.st(1, At(RBX, N), r); self.a.st(1, At(RBX, ZF), r); }
    /// Direct page address, known now.
    fn page(&self, n: u32) -> u32 { n & 255 | (self.mode & PAGE) >> 16 }
    /// EAX = the byte at a known address, which goes to ESI.
    fn get(&mut self, at: u32) {
        self.a.movi(RSI, at);
        if (0xF0..0x100).contains(&at) || at >= 0xFFC0 { let f = self.rd; self.a.call_to(f); } else { self.a.ld(1, RAX, At(R13, at as i32)); }
    }
    fn read(&mut self) { let f = self.rd; self.a.call_to(f); }
    /// Writes DI at ESI.
    fn write(&mut self) { let f = self.wr; self.a.call_to(f); }
    fn put(&mut self, at: u32) { self.a.movi(RSI, at); self.write(); }
    /// ESI = direct page + n + register, within the page.
    fn direct(&mut self, n: u32, r: i32) {
        self.a.ld(1, RSI, At(RBX, r)); self.a.alui(ADD, 1, R(RSI), n); self.a.ld(1, RSI, R(RSI));
        if self.mode & PAGE != 0 { self.a.alui(OR, 4, R(RSI), 256); }
    }
    fn absolute(&mut self, n: u32, r: i32) { self.a.ld(1, RSI, At(RBX, r)); self.a.lea(4, RSI, At(RSI, n as i32)); self.a.ld(2, RSI, R(RSI)); }
    /// EAX = the word at a known direct page address.
    fn word(&mut self, n: u32) {
        let (lo, hi) = (self.page(n), self.page(n + 1));
        self.get(lo); self.a.mov(4, RDI, RAX); self.get(hi); self.a.sh(SHL, 4, R(RAX), 8); self.a.alu(OR, 4, RAX, R(RDI));
    }
    /// Operand address of columns 4 to 7, in ESI.
    fn operand(&mut self, op: u8, n: u32) {
        match op & 0x1F {
            0x04 => { let p = self.page(n); self.a.movi(RSI, p); }
            0x05 => self.a.movi(RSI, n),
            0x06 => self.direct(0, X),
            0x07 => {
                self.direct(n, X); self.read(); self.a.mov(4, RDI, RAX);
                self.a.alui(ADD, 1, R(RSI), 1); self.read(); self.a.sh(SHL, 4, R(RAX), 8); self.a.alu(OR, 4, RAX, R(RDI)); self.a.mov(4, RSI, RAX);
            }
            0x14 => self.direct(n, X), 0x15 => self.absolute(n, X), 0x16 => self.absolute(n, Y),
            _ => { self.word(n); self.a.ld(1, RCX, At(RBX, Y)); self.a.alu(ADD, 4, RAX, R(RCX)); self.a.ld(2, RSI, R(RAX)); }
        }
    }
    /// OR AND EOR CMP ADC SBC: EDX op EAX, result in EDX, but for CMP.
    fn math(&mut self, op: u8) {
        match op {
            0..=2 => { self.a.alu([OR, AND, XOR][op as usize], 1, RDX, R(RAX)); self.nz(RDX); }
            3 => { self.a.mov(4, RCX, RDX); self.a.alu(SUB, 1, RCX, R(RAX)); self.a.set(NC, At(RBX, CF)); self.nz(RCX); }
            _ => {
                let sub = op == 5;
                self.a.mov(4, R8, RDX); self.a.alu(XOR, 4, R8, R(RAX));
                if sub { self.a.alui(CMP, 1, At(RBX, CF), 1); } else { self.a.ld(1, RCX, At(RBX, CF)); self.a.alui(ADD, 1, R(RCX), 255); }
                self.a.alu(if sub { SBB } else { ADC }, 1, RDX, R(RAX));
                self.a.set(if sub { NC } else { C }, At(RBX, CF)); self.a.set(O, At(RBX, V));
                self.a.alu(XOR, 4, R8, R(RDX)); self.a.sh(SHR, 4, R(R8), 4); self.a.alui(AND, 4, R(R8), 1); if sub { self.a.alui(XOR, 4, R(R8), 1); }
                self.a.st(1, At(RBX, H), R8);
                self.nz(RDX);
            }
        }
    }
    /// ASL ROL LSR ROR DEC INC on EAX.
    fn shift(&mut self, op: u8) {
        match op {
            4 => self.a.alui(SUB, 1, R(RAX), 1), 5 => self.a.alui(ADD, 1, R(RAX), 1),
            _ => {
                if op & 1 != 0 { self.a.ld(1, RCX, At(RBX, CF)); self.a.alui(ADD, 1, R(RCX), 255); }
                self.a.sh([SHL, RCL, SHR, RCR][op as usize], 1, R(RAX), 1);
                self.a.set(C, At(RBX, CF));
            }
        }
        self.nz(RAX);
    }
    fn push(&mut self) { self.a.ld(1, RSI, At(RBX, SP)); self.a.alui(OR, 4, R(RSI), 256); self.write(); self.a.alui(SUB, 1, At(RBX, SP), 1); }
    fn push_pc(&mut self, pc: u32) { self.a.movi(RDI, pc >> 8); self.push(); self.a.movi(RDI, pc & 255); self.push(); }
    fn pull(&mut self) { self.a.alui(ADD, 1, At(RBX, SP), 1); self.a.ld(1, RSI, At(RBX, SP)); self.a.ld(1, RAX, Ix(R13, RSI, 0, 256)); }
    /// EAX = address pulled from the stack.
    fn pull_pc(&mut self) { self.pull(); self.a.mov(4, RDI, RAX); self.pull(); self.a.sh(SHL, 4, R(RAX), 8); self.a.alu(OR, 4, RAX, R(RDI)); }
    fn link(&mut self, pc: u32) { let k = pc & 0xFFFF | self.mode; self.j.link(self.a, KEY, k); }
    fn far(&mut self) { let (m, i) = (self.mode, self.j.indirect); self.a.alui(OR, 4, R(RAX), m); self.a.jmp_to(i); }
    /// Leaves for `to` unless `skip`.
    fn branch(&mut self, skip: u8, to: u32) { let s = self.a.jcc(skip); self.a.alui(ADD, 8, R(R12), 2); self.link(to); self.a.land(s); }
    fn call(&mut self, f: usize, arg: u32) { self.a.mov(8, RCX, RBX); self.a.movi(RDX, arg); self.a.call_far(f); }
}

const fn length(op: u8) -> u32 {
    match (op & 15, op >> 4) {
        (0, h) => 1 + (h & 1) as u32,
        (1, _) => 1, (2, _) => 2, (3, _) => 3,
        (4, _) | (7, _) => 2, (5, _) => 3,
        (6, h) => if h & 1 == 0 { 1 } else { 3 },
        (8, h) => if h & 1 == 0 || h > 12 { 2 } else { 3 },
        (9, h) => if h == 0xC || h == 0xE { 3 } else if h > 12 { 2 } else if h & 1 == 0 { 3 } else { 1 },
        (10, h) => if h & 1 == 0 || h == 15 { 3 } else { 2 },
        (11, _) => 2,
        (12, h) => if h & 1 == 0 { 3 } else { 1 },
        (13, h) => if matches!(h, 8 | 10 | 12) { 2 } else { 1 },
        (14, h) => match h { 0 | 1 | 2 | 4 | 5 | 6 | 13 => 3, 3 | 7 | 15 => 2, _ => 1 },
        (_, h) => match h { 1 | 3 | 5 | 8 => 3, 2 | 4 => 2, _ => 1 },
    }
}

unsafe fn translate(rd: usize, wr: usize, j: &mut Jit, a: &mut Asm, key: u32, mem: *mut u8) -> (Option<u32>, u32) {
    let boot = key & BOOT != 0;
    let first = key & 0xFFFF;
    let fetch = |pc: u32| { let pc = pc & 0xFFFF; if boot && pc >= 0xFFC0 { IPL[pc as usize - 0xFFC0] } else { *mem.add(ARAM + pc as usize) } };
    let mut t = Tr { a, j, rd, wr, mode: key & 0xFF00_0000 };
    let (mut pc, mut stubs, mut open, mut len) = (first, vec![], true, 0);
    for count in 0.. {
        // The registers page and the boot ROM are never mixed with the rest.
        if count == 48 || count > 0 && (pc & 0xFFFF == 0xFFC0 || pc > 0xFFFF) { break; }
        t.a.alu(CMP, 8, R12, At(RBX, NEXT));
        stubs.push((t.a.jcc(NC), pc | t.mode));
        let op = fetch(pc);
        let l = length(op);
        let (n1, n2) = (fetch(pc + 1) as u32, fetch(pc + 2) as u32);
        let n = if l == 3 { n1 | n2 << 8 } else { n1 };
        pc += l;
        len += l;
        t.a.alui(ADD, 8, R(R12), CYCLES[op as usize] as u32);
        let rel = |n: u32| pc.wrapping_add(n as u8 as i8 as u32) & 0xFFFF;
        let (lo, hi) = (op & 15, op >> 4);
        match (lo, hi) {
            (0, 0) => {}
            (0, 2) => t.mode &= !PAGE, (0, 4) => t.mode |= PAGE,
            (0, 6) | (0, 8) => t.a.sti(1, At(RBX, CF), (hi == 8) as u32),
            (0, 10) | (0, 12) => t.a.sti(1, At(RBX, I), (hi == 10) as u32),
            (0, 14) => { t.a.sti(1, At(RBX, V), 0); t.a.sti(1, At(RBX, H), 0); }
            (0, _) => {
                let (f, bit) = [(N, 0x80), (V, 1), (CF, 1), (ZF, 0xFF)][hi as usize >> 2];
                t.a.testi(1, At(RBX, f), bit);
                // Taken when set for 3, 7, 11, 15; Z is the other way round.
                t.branch(if (hi & 2 != 0) != (f == ZF) { Z } else { NZ }, rel(n));
            }
            (1, _) => { t.push_pc(pc); let v = 0xFFDE - hi as u32 * 2; t.get(v); t.a.mov(4, RDI, RAX); t.get(v + 1); t.a.sh(SHL, 4, R(RAX), 8); t.a.alu(OR, 4, RAX, R(RDI)); t.far(); open = false; }
            (2, _) => { let p = t.page(n); t.get(p); t.a.mov(4, RDI, RAX); let b = 1 << (hi >> 1); if hi & 1 == 0 { t.a.alui(OR, 4, R(RDI), b); } else { t.a.alui(AND, 4, R(RDI), !b); } t.write(); }
            (3, _) => { let p = t.page(n1); t.get(p); t.a.testi(1, R(RAX), 1 << (hi >> 1)); t.branch(if hi & 1 == 0 { Z } else { NZ }, rel(n2)); }
            (4..=7, 12 | 13) => { t.operand(op, n); t.a.ld(1, RDI, At(RBX, A)); t.write(); }
            (4..=7, 14 | 15) => { t.operand(op, n); t.read(); t.a.st(1, At(RBX, A), RAX); t.nz(RAX); }
            (4..=7, _) | (8, 0 | 2 | 4 | 6 | 8 | 10) => {
                if lo == 8 { t.a.movi(RAX, n); } else { t.operand(op, n); t.read(); }
                t.a.ld(1, RDX, At(RBX, A)); t.math(op >> 5);
                if op >> 5 != 3 { t.a.st(1, At(RBX, A), RDX); }
            }
            (8, 12) => { t.a.movi(RAX, n); t.a.ld(1, RDX, At(RBX, X)); t.math(3); }
            (8, 13) => { t.a.ld(1, RDI, At(RBX, X)); let p = t.page(n); t.put(p); }
            (8, 14) => { t.a.movi(RAX, n); t.a.st(1, At(RBX, A), RAX); t.nz(RAX); }
            (8, 15) => { let p = t.page(n); t.get(p); t.a.st(1, At(RBX, X), RAX); t.nz(RAX); }
            (9, 12) => { t.a.ld(1, RDI, At(RBX, X)); t.put(n); }
            (9, 13) => { t.direct(n, Y); t.a.ld(1, RDI, At(RBX, X)); t.write(); }
            (9, 14) => { t.get(n); t.a.st(1, At(RBX, X), RAX); t.nz(RAX); }
            (9, 15) => { t.direct(n, Y); t.read(); t.a.st(1, At(RBX, X), RAX); t.nz(RAX); }
            // Memory with memory.
            (8 | 9, _) => {
                if hi & 1 == 0 { let p = t.page(n1); t.get(p); t.a.mov(4, RDI, RAX); let p = t.page(n2); t.get(p); }
                else if lo == 8 { let p = t.page(n2); t.get(p); t.a.movi(RDI, n1); }
                else { t.direct(0, Y); t.read(); t.a.mov(4, RDI, RAX); t.direct(0, X); t.read(); }
                t.a.mov(4, RDX, RAX); t.a.mov(4, RAX, RDI); t.math(op >> 5);
                if op >> 5 != 3 { t.a.mov(4, RDI, RDX); t.write(); }
            }
            (10, 1 | 3) => {
                t.word(n); t.a.alui(if hi == 1 { SUB } else { ADD }, 4, R(RAX), 1); t.a.ld(2, RAX, R(RAX));
                t.a.test(4, RAX, RAX); t.a.set(NZ, At(RBX, ZF));
                t.a.mov(4, RDI, RAX); t.a.sh(SHR, 4, R(RDI), 8); t.a.st(1, At(RBX, N), RDI); t.a.mov(4, R14, RAX);
                t.write(); t.a.mov(4, RDI, R14); let p = t.page(n); t.put(p);
            }
            (10, 5 | 7 | 9) => { t.word(n); t.a.mov(4, R8, RAX); t.call(long as *const () as usize, match hi { 5 => 2, 7 => 0, _ => 1 }); }
            (10, 11) => {
                t.word(n); t.a.st(1, At(RBX, A), RAX); t.a.test(4, RAX, RAX); t.a.set(NZ, At(RBX, ZF));
                t.a.sh(SHR, 4, R(RAX), 8); t.a.st(1, At(RBX, Y), RAX); t.a.st(1, At(RBX, N), RAX);
            }
            (10, 13) => { let (p, q) = (t.page(n), t.page(n + 1)); t.a.ld(1, RDI, At(RBX, A)); t.put(p); t.a.ld(1, RDI, At(RBX, Y)); t.put(q); }
            (10, 15) => { let (p, q) = (t.page(n1), t.page(n2)); t.get(p); t.a.mov(4, RDI, RAX); t.put(q); }
            (10, _) => {
                let bit = (n >> 13) as u8;
                t.get(n & 0x1FFF);
                match hi {
                    12 | 14 => {
                        t.a.mov(4, RDI, RAX);
                        if hi == 14 { t.a.alui(XOR, 4, R(RDI), 1 << bit); }
                        else { t.a.alui(AND, 4, R(RDI), !(1 << bit)); t.a.ld(1, RCX, At(RBX, CF)); t.a.sh(SHL, 4, R(RCX), bit); t.a.alu(OR, 4, RDI, R(RCX)); }
                        t.write();
                    }
                    _ => {
                        t.a.sh(SHR, 4, R(RAX), bit);
                        if hi & 2 != 0 && hi < 8 { t.a.un(2, 4, R(RAX)); }
                        t.a.alui(AND, 4, R(RAX), 1);
                        if hi == 10 { t.a.st(1, At(RBX, CF), RAX); } else { t.a.alum(match hi { 0 | 2 => OR, 4 | 6 => AND, _ => XOR }, 1, At(RBX, CF), RAX); }
                    }
                }
            }
            (11, 12) => { t.a.ld(1, RDI, At(RBX, Y)); let p = t.page(n); t.put(p); }
            (11, 13) => { t.direct(n, X); t.a.ld(1, RDI, At(RBX, Y)); t.write(); }
            (11, 14) => { let p = t.page(n); t.get(p); t.a.st(1, At(RBX, Y), RAX); t.nz(RAX); }
            (11, 15) => { t.direct(n, X); t.read(); t.a.st(1, At(RBX, Y), RAX); t.nz(RAX); }
            (12, 12) => { t.a.ld(1, RDI, At(RBX, Y)); t.put(n); }
            (12, 14) => { t.get(n); t.a.st(1, At(RBX, Y), RAX); t.nz(RAX); }
            (12, h) | (13, h @ (1 | 3)) if h & 1 != 0 => {
                let r = if lo == 13 { X } else if h > 12 { Y } else { A };
                t.a.ld(1, RAX, At(RBX, r));
                t.shift(match (lo, h) { (13, 1) | (12, 13) => 4, (13, _) | (12, 15) => 5, _ => h >> 1 });
                t.a.st(1, At(RBX, r), RAX);
            }
            (11 | 12, _) => {
                if lo == 12 { t.get(n); } else if hi & 1 == 0 { let p = t.page(n); t.get(p); } else { t.direct(n, X); t.read(); }
                t.shift(hi >> 1); t.a.mov(4, RDI, RAX); t.write();
            }
            (13, 0) => { let m = t.mode; t.call(get_psw as *const () as usize, m); t.a.mov(4, RDI, RAX); t.push(); }
            (13, 2 | 4 | 6) => { t.a.ld(1, RDI, At(RBX, [A, X, Y][hi as usize / 2 - 1])); t.push(); }
            (13, 8 | 12) => { t.a.movi(RAX, n); t.a.st(1, At(RBX, if hi == 8 { Y } else { X }), RAX); t.nz(RAX); }
            (13, 10) => { t.a.movi(RAX, n); t.a.ld(1, RDX, At(RBX, Y)); t.math(3); }
            (13, 14) => t.a.alui(XOR, 1, At(RBX, CF), 1),
            (13, 11) => { t.a.ld(1, RAX, At(RBX, X)); t.a.st(1, At(RBX, SP), RAX); }
            (13, _) => {
                let (from, to) = match hi { 5 => (A, X), 7 => (X, A), 9 => (SP, X), 13 => (Y, A), _ => (A, Y) };
                t.a.ld(1, RAX, At(RBX, from)); t.a.st(1, At(RBX, to), RAX); t.nz(RAX);
            }
            (14, 0 | 4) => {
                t.get(n); t.a.mov(4, RDI, RAX); t.a.ld(1, RDX, At(RBX, A)); t.a.mov(4, RCX, RDX); t.a.alu(SUB, 1, RCX, R(RAX)); t.nz(RCX);
                if hi == 4 { t.a.un(2, 4, R(RDX)); }
                t.a.alu(if hi == 0 { OR } else { AND }, 4, RDI, R(RDX)); t.write();
            }
            (14, 1 | 3 | 5 | 7) => { let p = if hi & 2 == 0 { n } else { t.page(n) }; t.get(p); t.a.ld(1, RDX, At(RBX, if hi < 4 { X } else { Y })); t.math(3); }
            (14, 2 | 13) => {
                if hi == 2 { let p = t.page(n1); t.get(p); } else { t.direct(n1, X); t.read(); }
                t.a.alu(CMP, 1, RAX, At(RBX, A)); t.branch(Z, rel(n2));
            }
            (14, 6) => { let p = t.page(n1); t.get(p); t.a.lea(4, RDI, At(RAX, -1)); t.write(); t.a.test(1, RDI, RDI); t.branch(Z, rel(n2)); }
            (14, 15) => { t.a.alui(SUB, 1, At(RBX, Y), 1); t.branch(Z, rel(n)); }
            (14, 8) => { t.pull(); t.a.mov(4, R8, RAX); let m = t.mode; t.call(set_psw as *const () as usize, m); t.a.alui(OR, 4, R(RAX), pc & 0xFFFF); let i = t.j.indirect; t.a.jmp_to(i); open = false; }
            (14, 10 | 12 | 14) => { t.pull(); t.a.st(1, At(RBX, [A, X, Y][hi as usize / 2 - 5]), RAX); }
            (14, 9) => t.call(long as *const () as usize, 4), (14, _) => t.call(long as *const () as usize, 6),
            (15, 12) => t.call(long as *const () as usize, 3), (15, 13) => t.call(long as *const () as usize, 5),
            (15, 0) => {
                t.push_pc(pc); let m = t.mode; t.call(get_psw as *const () as usize, m); t.a.lea(4, RDI, At(RAX, 0)); t.a.alui(OR, 4, R(RDI), 16); t.push(); t.a.sti(1, At(RBX, I), 0);
                t.get(0xFFDE); t.a.mov(4, RDI, RAX); t.get(0xFFDF); t.a.sh(SHL, 4, R(RAX), 8); t.a.alu(OR, 4, RAX, R(RDI)); t.far(); open = false;
            }
            (15, 1) => {
                t.absolute(n, X); t.read(); t.a.mov(4, RDI, RAX); t.a.alui(ADD, 2, R(RSI), 1); t.read(); t.a.sh(SHL, 4, R(RAX), 8); t.a.alu(OR, 4, RAX, R(RDI));
                t.far(); open = false;
            }
            (15, 2) => { t.link(rel(n)); open = false; }
            (15, 3) => { t.push_pc(pc); t.link(n); open = false; }
            (15, 4) => { t.push_pc(pc); t.link(0xFF00 | n); open = false; }
            (15, 5) => { t.link(n); open = false; }
            (15, 6) => { t.pull_pc(); t.far(); open = false; }
            (15, 7) => {
                t.pull(); t.a.mov(4, R8, RAX); let m = t.mode; t.call(set_psw as *const () as usize, m); t.a.mov(4, R14, RAX);
                t.pull_pc(); t.a.alu(OR, 4, RAX, R(R14)); let i = t.j.indirect; t.a.jmp_to(i); open = false;
            }
            (15, 8) => { t.a.movi(RDI, n1); let p = t.page(n2); t.put(p); }
            (15, 9) => { t.a.ld(1, RAX, At(RBX, A)); t.a.sh(ROL, 1, R(RAX), 4); t.a.st(1, At(RBX, A), RAX); t.nz(RAX); }
            (15, 10) => { t.direct(0, X); t.a.ld(1, RDI, At(RBX, A)); t.write(); t.a.alui(ADD, 1, At(RBX, X), 1); }
            (15, 11) => { t.direct(0, X); t.read(); t.a.st(1, At(RBX, A), RAX); t.nz(RAX); t.a.alui(ADD, 1, At(RBX, X), 1); }
            _ => { t.a.sti(1, At(RBX, STOP), 1); t.a.sti(8, At(RBX, NEXT), 0); t.link(pc); open = false; }
        }
        if !open { break; }
    }
    if open { t.link(pc); }
    let leave = t.j.leave;
    for (from, key) in stubs { t.a.land(from); t.a.call_to(leave); t.a.d(key & !BOOT); }
    (if boot && first >= 0xFFC0 { None } else { Some(ARAM as u32 + first) }, len.min(0x10000 - first))
}

/// Two pieces sent as games do, the first one over 256 bytes; then the program starts, goes back to the start by either way, and takes another.
#[test]
fn a_program_is_sent_and_starts() {
    let mut c = crate::machine::Console::new(vec![0xEA; 0x8000], "ESSAI", &|_| None).unwrap();
    let m: *mut Machine = &mut *c;
    // Until port 0, and port 1 if asked, say `v`.
    let until = |v: &dyn Fn([u8; 4]) -> bool| unsafe {
        let from = (*m).spc.cyc;
        while !v((*m).spc.out) { assert!((*m).spc.cyc < from + 20_000, "{}", (*m).spc.state()); run(m, (*m).spc.cyc + 1); }
    };
    let send = |k: usize, v: u8| unsafe { let now = (*m).spc.cyc; (*m).spc.receive(k, v, now); };
    let address = |at: u16, more: u8, kick: u8| { send(1, more); send(2, at as u8); send(3, (at >> 8) as u8); send(0, kick); until(&|o| o[0] == kick); };
    let bytes = |b: &[u8]| -> u8 {
        for (k, &v) in b.iter().enumerate() { send(1, v); send(0, k as u8); until(&|o| o[0] == k as u8); }
        // Never 0, and further than the next number.
        ((b.len() - 1) as u8).wrapping_add(3).max(1)
    };
    // Stays there; then, once port 1 says 9, back to $FFC0 or $FFC9.
    let program = |back: u8| [0xE4, 0xF5, 0x68, 0x09, 0xD0, 0xFA, 0x5F, back, 0xFF];
    let long: Vec<u8> = (0..700).map(|k| (k * 7 + k / 256) as u8).collect();
    for back in [0xC0, 0xC9, 0xC0] {
        until(&|o| o[..2] == [0xAA, 0xBB]);
        unsafe { assert!((*m).spc.s == 0xEF && (&(*m).mem)[ARAM + 2..ARAM + 0xF0].iter().all(|&b| b == 0)); }
        address(0x02F0, 1, 0xCC);
        let kick = bytes(&long);
        address(0x0400 + 700, 1, kick);
        let kick = bytes(&program(back));
        address(0x0400 + 700, 0, kick);
        unsafe {
            run(m, (*m).spc.cyc + 40);
            let s = &(*m).spc;
            assert!((s.key & 0xFFFF) - (0x0400 + 700) < 9 && (s.x, s.y, s.s) == (0, 0, 0xEF), "{}", s.state());
            assert_eq!((&(*m).mem)[ARAM + 0x2F0..ARAM + 0x2F0 + 700], long);
            assert_eq!((&(*m).mem)[ARAM..ARAM + 2], (0x0400u16 + 700).to_le_bytes());
        }
        send(0, 0);
        send(1, 9);
    }
}
