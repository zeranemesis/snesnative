//! SuperFX: the RISC processor that draws polygons. Prefixes and the instruction already waiting in the pipe are known
//! when translating: they are part of the key of a block.
use crate::{asm::*, jit::{Jit, MARKS}, machine::{changed, mirror, Machine, CHIP, SRAM}};
use std::{collections::HashMap, mem::offset_of};

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Gsu {
    cyc: u64, next: u64, key: u32,
    r: [u16; 16], nv: u16, zv: u16, c: u8, v: u8,
    pbr: u8, rom: u8, ram: u8, color: u8, por: u8, scbr: u8, scmr: u8, cfgr: u8, clsr: u8, on: u8, irq: u8, dither: u8, mask: u8, buffer: u8,
    cbr: u16, last: u16,
    /// Colors that show: bit 8 stands for all of them.
    see: u16,
    /// Lines of the code cache already read, and those the console wrote.
    valid: u32, written: u32,
    /// Eight dots waiting to be written, and where.
    dots: [u8; 8], spot: u32, busy: u64,
}
impl Default for Gsu { fn default() -> Gsu { let mut g: Gsu = unsafe { std::mem::zeroed() }; (g.zv, g.see, g.spot) = (1, 15, !0); g } }
/// What is known at the start of a block, besides the address.
#[derive(Clone, Copy, Default, PartialEq, Eq, Hash)]
struct St { bank: u8, from: u8, to: u8, alt: u8, with: bool, pipe: Option<u8> }
#[derive(Default)]
struct States { all: Vec<St>, rank: HashMap<St, u16> }
impl States {
    fn key(&mut self, s: St, pc: u16) -> u32 {
        let all = &mut self.all;
        (*self.rank.entry(s).or_insert_with(|| { all.push(s); (all.len() - 1) as u16 }) as u32) << 16 | pc as u32
    }
}
pub struct Core { jit: Jit, states: States, roms: Box<[usize; 256]>, reads: usize, plots: usize, colors: usize, dirty: bool }

macro_rules! at { ($f:ident) => { At(RBX, offset_of!(Gsu, $f) as i32) } }
const KEY: i32 = offset_of!(Gsu, key) as i32;
const CYC: i32 = offset_of!(Gsu, cyc) as i32;
fn r(n: u8) -> Rm { At(RBX, (offset_of!(Gsu, r) + n as usize * 2) as i32) }

pub fn plug(m: &mut Machine) {
    let len = m.rom.len();
    let base = m.rom.as_ptr() as usize;
    let mut roms = Box::new([0; 256]);
    // Two halves for each bank: 32K of ROM twice in the first ones, 64K after.
    for (k, e) in roms.iter_mut().enumerate() { let b = k >> 1 & 0x7F; *e = base + mirror(if b < 0x40 { b << 15 } else { (b & 0x1F) << 16 | (k & 1) << 15 }, len); }
    let mut jit = Jit::new(&raw mut m.chips.gsu as usize, m as *mut Machine as usize, roms.as_ptr() as usize, KEY, CYC, 8);
    // Read as soon as R14 changes: the bank may be another one when the byte gets used.
    let reads = jit.shared(|a| {
        a.ld(1, RAX, at!(rom)); a.ld(2, RCX, r(14)); a.mov(4, RDX, RCX); a.sh(SHR, 4, R(RDX), 15); a.lea(4, RAX, Ix(RDX, RAX, 1, 0)); a.alui(AND, 4, R(RAX), 255);
        a.alui(AND, 4, R(RCX), 0x7FFF); a.ld(8, RAX, Ix(R13, RAX, 3, 0)); a.ld(1, RAX, Ix(RAX, RCX, 0, 0)); a.st(1, at!(buffer), RAX); a.ret();
    });
    let colors = jit.shared(|a| {
        a.ld(1, RAX, R(RAX)); a.ld(1, RCX, at!(color)); a.alui(AND, 4, R(RCX), 0xF0);
        a.testi(1, at!(por), 4); let no = a.jcc(Z); a.sh(SHR, 4, R(RAX), 4); a.alu(OR, 4, RAX, R(RCX)); a.st(1, at!(color), RAX); a.ret(); a.land(no);
        a.testi(1, at!(por), 8); let no = a.jcc(Z); a.alui(AND, 4, R(RAX), 15); a.alu(OR, 4, RAX, R(RCX)); a.land(no);
        a.st(1, at!(color), RAX); a.ret();
    });
    let far = |a: &mut Asm, f: usize| { a.st(8, at!(cyc), R12); a.mov(8, RCX, RBP); a.alui(SUB, 8, R(RSP), 40); a.call_far(f); a.alui(ADD, 8, R(RSP), 40); a.ld(8, R12, at!(cyc)); };
    let plots = jit.shared(|a| {
        a.ld(1, RAX, at!(color)); a.mov(4, RCX, RAX); a.alui(OR, 4, R(RCX), 0x100); a.alu(AND, 2, RCX, at!(see)); a.test(2, RCX, RCX);
        let hidden = a.jcc(Z);
        a.ld(1, RCX, r(1)); a.ld(1, RDX, r(2));
        a.alui(CMP, 1, at!(dither), 0); let plain = a.jcc(Z);
        a.mov(4, RSI, RCX); a.alu(XOR, 4, RSI, R(RDX)); a.testi(4, R(RSI), 1); let even = a.jcc(Z); a.sh(SHR, 4, R(RAX), 4); a.land(even);
        a.land(plain);
        a.mov(4, RSI, RCX); a.alui(AND, 4, R(RSI), 0xF8); a.alui(AND, 4, R(RCX), 7); a.sh(SHL, 4, R(RDX), 8); a.alu(OR, 4, RSI, R(RDX));
        a.alu(CMP, 4, RSI, at!(spot)); let same = a.jcc(Z);
        a.mov(4, RDI, RAX); a.mov(4, R14, RCX); far(a, flush as *const () as usize); a.st(4, at!(spot), RSI); a.mov(4, RAX, RDI); a.mov(4, RCX, R14);
        a.land(same);
        a.st(1, Ix(RBX, RCX, 0, offset_of!(Gsu, dots) as i32), RAX);
        a.ld(1, RDX, at!(mask)); a.bts(RDX, RCX); a.st(1, at!(mask), RDX);
        a.alui(CMP, 4, R(RDX), 255); let more = a.jcc(NZ); far(a, flush as *const () as usize); a.land(more);
        a.land(hidden);
        a.alui(ADD, 2, r(1), 1); a.ret();
    });
    m.cores.gsu = Some(Core { jit, states: States::default(), roms, reads, plots, colors, dirty: false });
}
pub fn reset(m: &mut Machine) { if let Some(c) = &mut m.cores.gsu { c.jit.flush(); } }

pub fn shape(m: &Machine) -> [u8; 8] {
    // Its small memory is compared by a sum: code the console wrote there is only looked up again when needed.
    let h = m.mem[CHIP..CHIP + 512].iter().fold(0x811C_9DC5u32, |h, &b| (h ^ b as u32).wrapping_mul(0x0100_0193)).to_le_bytes();
    [m.chips.gsu.clsr, 0, 0, 0, h[0], h[1], h[2], h[3]]
}
pub fn restored(m: &mut Machine, old: [u8; 8], new: [u8; 8]) {
    let Some(c) = &mut m.cores.gsu else { return };
    if old[0] != new[0] { c.jit.flush(); for b in &mut m.marks { *b &= !8; } }
    if old[4..] != new[4..] { c.dirty = true; }
}
/// What the number at the top of the key stands for: it changes from one session to the next.
pub fn extra(m: &Machine) -> [u8; 6] {
    let s = m.cores.gsu.as_ref().and_then(|c| c.states.all.get((m.chips.gsu.key >> 16) as usize)).copied().unwrap_or_default();
    [s.bank, s.from, s.to, s.alt | (s.with as u8) << 7, s.pipe.is_some() as u8, s.pipe.unwrap_or(0)]
}
pub fn set_extra(m: &mut Machine, d: &[u8]) {
    let Some(c) = &mut m.cores.gsu else { return };
    let s = St { bank: d[0], from: d[1] & 15, to: d[2] & 15, alt: d[3] & 0x7F, with: d[3] & 0x80 != 0, pipe: (d[4] != 0).then_some(d[5]) };
    m.chips.gsu.key = c.states.key(s, m.chips.gsu.key as u16);
}

// ---- Seen by the console ----
pub fn map(m: &mut Machine) {
    let size = m.ram_size;
    for bank in 0..256usize {
        for at in (0..0x10000usize).step_by(0x2000) {
            match bank & 0x7F {
                0x7E | 0x7F if bank < 0x80 => {}
                0x40..=0x5F => m.page_rom(bank, at, (bank & 0x1F) << 16 | at),
                0x70 | 0x71 => m.page_ram(bank, at, SRAM, (bank & 1) << 16 | at, size),
                0x60.. => m.page_none(bank, at),
                b if at >= 0x8000 => m.page_rom(bank, at, b << 15 | at & 0x7FFF),
                _ if at == 0x6000 => m.page_ram(bank, at, SRAM, 0, size),
                _ => {}
            }
        }
    }
}
/// The console finds no ROM while the chip uses it, only these.
pub fn vector(m: &Machine, at: u32) -> Option<u32> {
    if m.chips.gsu.on == 0 || m.chips.gsu.scmr & 0x10 == 0 { return None; }
    Some(0x100 | match at & 15 { 4 => 4, 10 => 8, 14 => 12, _ => 0 })
}
fn lines(m: &mut Machine) {
    if m.chips.gsu.irq != 0 && m.chips.gsu.cfgr & 0x80 == 0 { if m.cpu.line & 2 == 0 { m.cpu.line |= 2; m.cpu.next = 0; } } else { m.cpu.line &= !2; }
}
pub fn read(m: &mut Machine, at: u32) -> Option<u8> {
    let a = at as usize & 0xFFFF;
    if at & 0x40_0000 != 0 || !(0x3000..0x3500).contains(&a) { return None; }
    catch_up(m);
    let g = &mut m.chips.gsu;
    Some(match a & 0x3FF {
        k @ 0..=0x1F => (g.r[k >> 1] >> ((k & 1) * 8)) as u8,
        0x30 => ((g.zv == 0) as u8) << 1 | g.c << 2 | ((g.nv >> 15) as u8) << 3 | g.v << 4 | g.on << 5,
        0x31 => { let v = g.irq << 7; g.irq = 0; lines(m); v }
        0x34 => g.pbr, 0x36 => g.rom, 0x3B => 4, 0x3C => g.ram, 0x3E => g.cbr as u8, 0x3F => (g.cbr >> 8) as u8,
        k @ 0x100..=0x2FF => { let o = (k - 0x100 + g.cbr as usize) & 0x1FF; m.mem[CHIP + o] }
        _ => 0,
    })
}
pub fn write(m: &mut Machine, at: u32, v: u8) {
    let a = at as usize & 0xFFFF;
    if at & 0x40_0000 != 0 || !(0x3000..0x3500).contains(&a) { return; }
    catch_up(m);
    let g = &mut m.chips.gsu;
    match a & 0x3FF {
        k @ 0..=0x1F => {
            let w = &mut g.r[k >> 1];
            *w = if k & 1 != 0 { *w & 255 | (v as u16) << 8 } else { *w & 0xFF00 | v as u16 };
            if k == 0x1F { go(m); } else if k >> 1 == 14 { let (b, a) = (g.rom as usize, g.r[14] as usize); g.buffer = unsafe { *((m.cores.gsu.as_ref().unwrap().roms[b << 1 & 255 | a >> 15] + (a & 0x7FFF)) as *const u8) }; }
        }
        0x30 => {
            g.zv = (v & 2 == 0) as u16; g.c = v >> 2 & 1; g.nv = (v as u16 >> 3 & 1) << 15; g.v = v >> 4 & 1;
            if v & 0x20 == 0 { g.on = 0; g.cbr = 0; (g.valid, g.written) = (0, 0); } else if g.on == 0 { go(m); }
        }
        0x34 => { g.pbr = v & 0x7F; (g.valid, g.written) = (0, 0); }
        0x37 => { g.cfgr = v; lines(m); }
        0x38 => g.scbr = v,
        0x39 => if (g.clsr ^ v) & 1 != 0 { g.clsr = v & 1; let c = m.cores.gsu.as_mut().unwrap(); c.jit.flush(); for b in &mut m.marks { *b &= !8; } },
        0x3A => { g.scmr = v; modes(g); }
        k @ 0x100..=0x2FF => {
            let o = (k - 0x100 + g.cbr as usize) & 0x1FF;
            if o & 15 == 15 { let l = 1 << ((k - 0x100) >> 4); g.valid |= l; g.written |= l; }
            m.cores.gsu.as_mut().unwrap().dirty = true;
            m.store(CHIP + o, v);
        }
        _ => {}
    }
}
fn modes(g: &mut Gsu) {
    g.see = if g.por & 1 != 0 { 0x100 } else if g.scmr & 3 == 3 && g.por & 8 == 0 { 255 } else { 15 };
    g.dither = (g.por & 2 != 0 && g.scmr & 3 != 3) as u8;
}
fn go(m: &mut Machine) {
    let g = &mut m.chips.gsu;
    let core = m.cores.gsu.as_mut().unwrap();
    if core.states.all.len() > 60_000 { core.jit.flush(); core.states = States::default(); }
    if core.dirty { core.dirty = false; let all = &core.states.all; core.jit.forget(|k| all[(k >> 16) as usize].bank & 0x80 != 0); }
    // The first instruction waits in the pipe: a NOP.
    let bank = g.pbr | if g.written != 0 && (g.r[15].wrapping_sub(g.cbr)) < 512 { 0x80 } else { 0 };
    g.key = core.states.key(St { bank, ..St::default() }, g.r[15]);
    g.on = 1;
    g.cyc = m.cpu.cyc;
}
impl Gsu { pub fn back(&mut self, n: u64) { self.cyc = self.cyc.saturating_sub(n); self.busy = self.busy.saturating_sub(n); } }
pub fn catch_up(m: &mut Machine) { if m.chips.gsu.on != 0 { let to = m.cpu.cyc; unsafe { run(m, to); } } }
pub fn ahead(m: &mut Machine, to: u64) -> u64 {
    if m.chips.gsu.on == 0 { return to; }
    unsafe { run(m, to); }
    if m.chips.gsu.on == 0 { to.min(m.chips.gsu.cyc) } else { to }
}
unsafe fn run(m: *mut Machine, to: u64) {
    let g = &raw mut (*m).chips.gsu;
    // Without the right to use either memory, it waits.
    if (*g).scmr & 0x18 == 0 { (*g).cyc = to; }
    while (*g).on != 0 && (*g).cyc < to {
        (*g).next = to;
        let key = (*g).key;
        let mem = &raw mut (*m).mem as *mut u8;
        let core = (*m).cores.gsu.as_mut().unwrap_unchecked() as *mut Core;
        (*core).jit.run(key, mem, |j, a| translate(m, core, j, a, key));
        (*g).r[15] = (*g).key as u16;
    }
}
pub fn rewritten(m: &mut Machine, at: usize) { if let Some(c) = &mut m.cores.gsu { if c.jit.changed(at as u32) { m.chips.gsu.next = 0; } } }

// ---- Called by the blocks ----
extern "win64" fn stop(m: *mut Machine) { unsafe { flush(m); let g = &mut (*m).chips.gsu; g.on = 0; if g.cfgr & 0x80 == 0 { g.irq = 1; } lines(&mut *m); } }
extern "win64" fn mode(m: *mut Machine, v: u32) { unsafe { let g = &mut (*m).chips.gsu; g.por = v as u8; modes(g); } }
/// Far jump: the bank comes from a register. `what`: 256 + the instruction in the pipe.
extern "win64" fn far_jump(m: *mut Machine, bank: u32, pc: u32, pipe: u32) -> u32 {
    unsafe {
        let g = &mut (*m).chips.gsu;
        (g.pbr, g.cbr, g.valid, g.written) = (bank as u8 & 0x7F, pc as u16 & 0xFFF0, 0, 0);
        (*m).cores.gsu.as_mut().unwrap().states.key(St { bank: g.pbr, pipe: Some(pipe as u8), ..St::default() }, pc as u16)
    }
}
/// Planes of the bitmap, and where a row of eight dots goes.
fn row(g: &Gsu, x: usize, y: usize) -> (usize, usize) {
    let (cx, cy) = (x >> 3, y >> 3);
    let n = match if g.por & 0x10 != 0 { 3 } else { g.scmr >> 4 & 2 | g.scmr >> 2 & 1 } { 0 => cx * 16 + cy, 1 => cx * 20 + cy, 2 => cx * 24 + cy, _ => (y & 0x80) << 2 | (x & 0x80) << 1 | (y & 0x78) << 1 | (x & 0x78) >> 3 };
    let planes = [2, 4, 4, 8][g.scmr as usize & 3];
    (planes, n * planes * 8 + ((g.scbr as usize) << 10) + (y & 7) * 2)
}
extern "win64" fn flush(m: *mut Machine) {
    let m = unsafe { &mut *m };
    let g = &mut m.chips.gsu;
    if g.mask == 0 { return; }
    let (planes, at) = row(g, g.spot as usize & 0xF8, g.spot as usize >> 8);
    let (dots, mask) = (u64::from_le_bytes(g.dots), g.mask.reverse_bits());
    g.mask = 0;
    // It writes on its own, and stalls the processor only when the previous dots are not finished.
    let one = if g.clsr != 0 { 5 } else { 6 };
    g.cyc = g.cyc.max(g.busy);
    g.busy = g.cyc + planes as u64 * if mask == 255 { one } else { one * 2 };
    let limit = m.ram_size - 1;
    for p in 0..planes {
        let bits = ((dots >> p & 0x0101_0101_0101_0101).wrapping_mul(0x8040_2010_0804_0201) >> 56) as u8;
        let o = SRAM + (at + ((p >> 1) << 4) + (p & 1) & limit);
        let v = m.mem[o] & !mask | bits & mask;
        m.store(o, v);
    }
}
extern "win64" fn dot(m: *mut Machine) -> u32 {
    flush(m);
    let m = unsafe { &mut *m };
    let g = &mut m.chips.gsu;
    let (x, y) = (g.r[1] as usize & 255, g.r[2] as usize & 255);
    let (planes, at) = row(g, x, y);
    g.cyc = g.cyc.max(g.busy) + planes as u64 * 5;
    (0..planes).fold(0, |v, p| v | (m.mem[SRAM + (at + ((p >> 1) << 4) + (p & 1) & (m.ram_size - 1))] as u32 >> (7 - (x & 7)) & 1) << p)
}

// ---- Translation ----
struct Tr<'a> { a: &'a mut Asm, j: &'a mut Jit, st: St, states: *mut States, pc: u16, limit: u32, one: u32, read: u32 }
impl Tr<'_> {
    fn cost(&mut self, n: u32) { self.a.alui(ADD, 8, R(R12), n); }
    fn get(&mut self, to: u8, n: u8) { if n == 15 { self.a.movi(to, self.pc as u32); } else { self.a.ld(2, to, r(n)); } }
    fn src(&mut self, to: u8) { let n = self.st.from; self.get(to, n); }
    fn sz(&mut self) { self.a.st(2, at!(nv), RAX); self.a.st(2, at!(zv), RAX); }
    /// From a byte.
    fn sz8(&mut self) { self.a.st(2, at!(zv), RAX); self.a.mov(4, RCX, RAX); self.a.sh(SHL, 4, R(RCX), 8); self.a.st(2, at!(nv), RCX); }
    fn call(&mut self, f: usize) { self.a.st(8, at!(cyc), R12); self.a.mov(8, RCX, RBP); self.a.call_far(f); self.a.ld(8, R12, at!(cyc)); }
    fn key(&mut self, s: St, pc: u16) -> u32 { unsafe { (*self.states).key(s, pc) } }
    /// Address in RAM: SI and the bank.
    fn ram(&mut self) {
        self.a.st(2, at!(last), RSI);
        if self.limit > 0xFFFF { self.a.ld(1, RAX, at!(ram)); self.a.sh(SHL, 4, R(RAX), 16); self.a.alu(OR, 4, RSI, R(RAX)); }
        self.a.alui(AND, 4, R(RSI), self.limit);
    }
    /// Words at odd addresses have their bytes swapped.
    fn odd(&mut self, reg: u8) { self.a.testi(4, R(RSI), 1); let no = self.a.jcc(Z); self.a.sh(ROL, 2, R(reg), 8); self.a.alui(AND, 4, R(RSI), !1); self.a.land(no); }
    fn load(&mut self, w: u8) {
        self.ram();
        if w == 1 { self.a.ld(1, RAX, Ix(RBP, RSI, 0, SRAM as i32)); }
        else { self.a.mov(4, RCX, RSI); self.a.alui(AND, 4, R(RCX), !1); self.a.ld(2, RAX, Ix(RBP, RCX, 0, SRAM as i32)); self.odd(RAX); self.a.ld(2, RAX, R(RAX)); }
        self.cost(self.read * w as u32);
    }
    /// EDI at ESI.
    fn store(&mut self, w: u8) {
        self.ram();
        if w == 2 { self.odd(RDI); }
        self.a.st(w, Ix(RBP, RSI, 0, SRAM as i32), RDI);
        self.a.alui(CMP, w, Ix(RBP, RSI, 0, (SRAM + MARKS) as i32), 0);
        let no = self.a.jcc(Z);
        for k in 0..w as i32 { self.a.lea(8, RDX, Ix(RBP, RSI, 0, SRAM as i32 + k)); self.call(changed as *const () as usize); }
        self.a.land(no);
        self.cost(self.one * w as u32);
    }
}

unsafe fn translate(m: *mut Machine, core: *mut Core, j: &mut Jit, a: &mut Asm, key: u32) -> (Option<u32>, u32) {
    let states = &raw mut (*core).states;
    let st = (&(*states).all)[(key >> 16) as usize];
    let g = &(*m).chips.gsu;
    let (one, read) = if g.clsr != 0 { (1, 5) } else { (2, 6) };
    let (cbr, written, roms, limit) = (g.cbr, g.written, &raw const *(*core).roms, (*m).ram_size as u32 - 1);
    // A byte of code, and its place when it is in RAM.
    let fetch = |bank: u8, pc: u16| -> (u8, Option<usize>) {
        let off = pc.wrapping_sub(cbr);
        if bank & 0x80 != 0 && off < 512 && written >> (off >> 4) & 1 != 0 { let p = CHIP + (pc as usize & 0x1FF); return ((&(*m).mem)[p], Some(p)); }
        let b = bank as usize & 0x7F;
        if b >= 0x70 { let p = SRAM + (((b & 3) << 16 | pc as usize) & limit as usize); return ((&(*m).mem)[p], Some(p)); }
        (*(((*roms)[b << 1 | pc as usize >> 15] + (pc as usize & 0x7FFF)) as *const u8), None)
    };
    let mut t = Tr { a, j, st, states, pc: key as u16, limit, one, read };
    t.a.alu(CMP, 8, R12, at!(next));
    let leave = t.j.leave;
    let go = t.a.jcc(C); t.a.call_to(leave); t.a.d(key); t.a.land(go);
    let first = t.pc;
    // Where the cost of reading the current line of code waits for the number of its bytes.
    let mut line: Option<(usize, u16)> = None;
    let close = |a: &mut Asm, line: &mut Option<(usize, u16)>, pc: u16| if let Some((at, from)) = line.take() { let n = pc.wrapping_sub(from).max(1) as u32 * (read - one); a.buf[at - 4..at].copy_from_slice(&n.to_le_bytes()); };
    let place = fetch(st.bank, first).1;
    let mut open = true;
    let mut count = 0;
    while open {
        count += 1;
        let op = match t.st.pipe.take() {
            Some(p) => p,
            None => {
                if count > 64 || place.is_some() && t.pc != first && (t.pc & 0x1FF == 0 || fetch(t.st.bank, t.pc).1.is_none()) { break; }
                if line.is_none() || t.pc & 0xFFF0 != line.unwrap().1 & 0xFFF0 {
                    close(t.a, &mut line, t.pc);
                    t.a.ld(2, RAX, at!(cbr)); t.a.movi(RCX, t.pc as u32); t.a.alu(SUB, 2, RCX, R(RAX)); t.a.alui(CMP, 4, R(RCX), 512);
                    let out = t.a.jcc(NC);
                    t.a.sh(SHR, 4, R(RCX), 4); t.a.ld(4, RAX, at!(valid)); t.a.bts(RAX, RCX); t.a.st(4, at!(valid), RAX);
                    let hit = t.a.jcc(C);
                    t.a.land(out); t.a.alui(ADD, 8, R(R12), 0x1000);
                    line = Some((t.a.buf.len(), t.pc));
                    t.a.land(hit);
                }
                let v = fetch(t.st.bank, t.pc).0; t.pc = t.pc.wrapping_add(1); v
            }
        };
        let (st, n, alt) = (t.st, op & 15, t.st.alt);
        let arg = |t: &mut Tr| { let v = fetch(st.bank, t.pc).0; t.pc = t.pc.wrapping_add(1); v };
        t.cost(one);
        // Register written from EAX at the end, and whether prefixes stay.
        let mut dst = None;
        let mut keep = false;
        match op {
            0x00 => { t.call(stop as *const () as usize); let k = t.key(St { bank: st.bank, ..St::default() }, t.pc.wrapping_add(1)); t.a.call_to(leave); t.a.d(k); open = false; }
            0x01 => {}
            0x02 => {
                let to = t.pc & 0xFFF0;
                t.a.alui(CMP, 2, at!(cbr), to as u32); let same = t.a.jcc(Z);
                t.a.sti(2, at!(cbr), to as u32); t.a.sti(4, at!(valid), 0); t.a.sti(4, at!(written), 0);
                t.a.land(same);
                if to != cbr { t.st.bank &= 0x7F; }
            }
            0x03 => { t.src(RAX); t.a.sh(SHR, 4, R(RAX), 1); t.a.set(C, at!(c)); t.sz(); dst = Some(st.to); }
            0x04 => { t.src(RAX); t.a.ld(1, RCX, at!(c)); t.a.lea(4, RAX, Ix(RCX, RAX, 1, 0)); t.a.testi(4, R(RAX), 0x10000); t.a.set(NZ, at!(c)); t.a.ld(2, RAX, R(RAX)); t.sz(); dst = Some(st.to); }
            0x05..=0x0F => {
                keep = true;
                let e = arg(&mut t) as i8;
                let skip = match op {
                    5 => None,
                    6 | 7 => { t.a.ld(1, RAX, At(RBX, offset_of!(Gsu, nv) as i32 + 1)); t.a.sh(SHR, 4, R(RAX), 7); t.a.alu(XOR, 1, RAX, at!(v)); t.a.testi(4, R(RAX), 1); Some(t.a.jcc(if op == 6 { NZ } else { Z })) }
                    8 | 9 => { t.a.alui(CMP, 2, at!(zv), 0); Some(t.a.jcc(if op == 8 { Z } else { NZ })) }
                    10 | 11 => { t.a.testi(2, at!(nv), 0x8000); Some(t.a.jcc(if op == 10 { NZ } else { Z })) }
                    12 | 13 => { t.a.alui(CMP, 1, at!(c), 0); Some(t.a.jcc(if op == 12 { NZ } else { Z })) }
                    _ => { t.a.alui(CMP, 1, at!(v), 0); Some(t.a.jcc(if op == 14 { NZ } else { Z })) }
                };
                let k = t.key(St { pipe: Some(fetch(st.bank, t.pc).0), ..st }, t.pc.wrapping_add(e as u16));
                t.j.link(t.a, KEY, k);
                if let Some(s) = skip { t.a.land(s); } else { open = false; }
            }
            0x10..=0x1F => if st.with { t.src(RAX); dst = Some(n); } else { t.st.to = n; keep = true; },
            0x20..=0x2F => { (t.st.from, t.st.to, t.st.with) = (n, n, true); keep = true; }
            0x30..=0x3B => { t.get(RSI, n); t.src(RDI); t.store(if alt & 1 != 0 { 1 } else { 2 }); }
            0x3C => {
                t.a.ld(2, RAX, r(12)); t.a.alui(SUB, 2, R(RAX), 1); t.a.st(2, r(12), RAX); t.sz();
                t.a.test(2, RAX, RAX); let end = t.a.jcc(Z);
                let k = t.key(St { bank: st.bank, pipe: Some(fetch(st.bank, t.pc).0), ..St::default() }, 0);
                t.a.ld(2, RAX, r(13)); t.a.alui(OR, 4, R(RAX), k); let i = t.j.indirect; t.a.jmp_to(i);
                t.a.land(end);
            }
            0x3D..=0x3F => { t.st.alt |= op - 0x3C; t.st.with = false; keep = true; }
            0x40..=0x4B => { t.get(RSI, n); t.load(if alt & 1 != 0 { 1 } else { 2 }); dst = Some(st.to); }
            0x4C => if alt & 1 != 0 { t.call(dot as *const () as usize); t.sz(); dst = Some(st.to); } else { let f = (*core).plots; t.a.call_to(f); },
            0x4D => { t.src(RAX); t.a.sh(ROL, 2, R(RAX), 8); t.sz(); dst = Some(st.to); }
            0x4E => { if alt & 1 != 0 { t.src(RDX); t.call(mode as *const () as usize); } else { t.src(RAX); let f = (*core).colors; t.a.call_to(f); } }
            0x4F => { t.src(RAX); t.a.un(2, 4, R(RAX)); t.sz(); dst = Some(st.to); }
            0x50..=0x6F => {
                let sub = op >= 0x60;
                if alt & 2 != 0 && !(sub && alt == 3) { t.a.movi(RCX, n as u32); } else { t.get(RCX, n); }
                t.src(RAX);
                let carry = if sub { alt == 1 } else { alt & 1 != 0 };
                if carry && sub { t.a.alui(CMP, 1, at!(c), 1); } else if carry { t.a.ld(1, RDX, at!(c)); t.a.alui(ADD, 1, R(RDX), 255); }
                t.a.alu(match (sub, carry) { (true, true) => SBB, (true, false) => SUB, (false, true) => ADC, _ => ADD }, 2, RAX, R(RCX));
                t.a.set(if sub { NC } else { C }, at!(c)); t.a.set(O, at!(v)); t.sz();
                if !(sub && alt == 3) { dst = Some(st.to); }
            }
            0x70 => {
                t.get(RAX, 7); t.a.alui(AND, 4, R(RAX), 0xFF00); t.get(RCX, 8); t.a.sh(SHR, 4, R(RCX), 8); t.a.alu(OR, 4, RAX, R(RCX));
                t.a.testi(4, R(RAX), 0xC0C0); t.a.set(NZ, at!(v)); t.a.testi(4, R(RAX), 0xE0E0); t.a.set(NZ, at!(c));
                t.a.testi(4, R(RAX), 0x8080); t.a.set(NZ, R(RCX)); t.a.sh(SHL, 1, R(RCX), 7); t.a.st(1, At(RBX, offset_of!(Gsu, nv) as i32 + 1), RCX);
                t.a.testi(4, R(RAX), 0xF0F0); t.a.set(Z, R(RCX)); t.a.ld(1, RCX, R(RCX)); t.a.st(2, at!(zv), RCX);
                dst = Some(st.to);
            }
            0x71..=0x7F | 0xC1..=0xCF => {
                if alt & 2 != 0 { t.a.movi(RCX, n as u32); } else { t.get(RCX, n); }
                t.src(RAX);
                if op < 0x80 { if alt & 1 != 0 { t.a.un(2, 4, R(RCX)); } t.a.alu(AND, 4, RAX, R(RCX)); } else { t.a.alu(if alt & 1 != 0 { XOR } else { OR }, 4, RAX, R(RCX)); }
                t.sz(); dst = Some(st.to);
            }
            0x80..=0x8F => {
                if alt & 2 != 0 { t.a.movi(RCX, n as u32); } else { t.get(RCX, n); }
                t.src(RAX);
                if alt & 1 != 0 { t.a.ld(1, RAX, R(RAX)); t.a.ld(1, RCX, R(RCX)); } else { t.a.lds(1, RAX, R(RAX)); t.a.lds(1, RCX, R(RCX)); }
                t.a.imul(4, RAX, R(RCX)); t.sz(); t.cost(one); dst = Some(st.to);
            }
            0x90 => { t.a.ld(2, RSI, at!(last)); t.src(RDI); t.store(2); }
            0x91..=0x94 => { t.a.movi(RAX, t.pc.wrapping_add(n as u16) as u32); dst = Some(11); }
            0x95 => { t.src(RAX); t.a.lds(1, RAX, R(RAX)); t.sz(); dst = Some(st.to); }
            0x96 => {
                t.src(RAX); t.a.lds(2, RAX, R(RAX)); t.a.mov(4, RDX, RAX); t.a.sh(SAR, 4, R(RAX), 1); t.a.set(C, at!(c));
                if alt & 1 != 0 { t.a.alui(CMP, 4, R(RDX), !0); let no = t.a.jcc(NZ); t.a.movi(RAX, 0); t.a.land(no); }
                t.sz(); dst = Some(st.to);
            }
            0x97 => { t.src(RAX); t.a.ld(1, RCX, at!(c)); t.a.sh(SHL, 4, R(RCX), 15); t.a.sh(SHR, 4, R(RAX), 1); t.a.set(C, at!(c)); t.a.alu(OR, 4, RAX, R(RCX)); t.sz(); dst = Some(st.to); }
            0x98..=0x9D => if alt & 1 != 0 {
                t.get(RDX, n); t.src(R8); t.a.movi(R9, fetch(st.bank, t.pc).0 as u32); t.call(far_jump as *const () as usize); let i = t.j.indirect; t.a.jmp_to(i); open = false;
            } else { t.get(RAX, n); dst = Some(15); },
            0x9E => { t.src(RAX); t.a.ld(1, RAX, R(RAX)); t.sz8(); dst = Some(st.to); }
            0x9F => {
                t.src(RAX); t.a.lds(2, RAX, R(RAX)); t.a.lds(2, RCX, r(6)); t.a.imul(4, RAX, R(RCX));
                if alt & 1 != 0 { t.a.st(2, r(4), RAX); }
                t.a.testi(4, R(RAX), 0x8000); t.a.set(NZ, at!(c)); t.a.sh(SHR, 4, R(RAX), 16); t.sz();
                t.a.testi(1, at!(cfgr), 0x20); let quick = t.a.jcc(NZ); t.cost(4 * one); t.a.land(quick); t.cost(3 * one);
                dst = Some(st.to);
            }
            0xA0..=0xAF => {
                let v = arg(&mut t);
                match alt { 0 => { t.a.movi(RAX, v as i8 as u16 as u32); dst = Some(n); } a if a & 1 != 0 => { t.a.movi(RSI, v as u32 * 2); t.load(2); dst = Some(n); } _ => { t.a.movi(RSI, v as u32 * 2); t.get(RDI, n); t.store(2); } }
            }
            0xB0..=0xBF => if st.with { t.get(RAX, n); t.a.testi(4, R(RAX), 0x80); t.a.set(NZ, at!(v)); t.sz(); dst = Some(st.to); } else { t.st.from = n; keep = true; },
            0xC0 => { t.src(RAX); t.a.sh(SHR, 4, R(RAX), 8); t.sz8(); dst = Some(st.to); }
            0xD0..=0xDE | 0xE0..=0xEE => { t.get(RAX, n); t.a.alui(if op < 0xE0 { ADD } else { SUB }, 2, R(RAX), 1); t.sz(); dst = Some(n); }
            0xDF => match alt {
                2 => { t.src(RAX); t.a.alui(AND, 4, R(RAX), 1); t.a.st(1, at!(ram), RAX); }
                3 => { t.src(RAX); t.a.alui(AND, 4, R(RAX), 0x7F); t.a.st(1, at!(rom), RAX); }
                _ => { let g = (*core).colors; t.a.ld(1, RAX, at!(buffer)); t.a.call_to(g); t.cost(one); }
            },
            0xEF => {
                t.a.ld(1, RAX, at!(buffer)); t.cost(one);
                match alt {
                    1 => { t.src(RCX); t.a.alui(AND, 4, R(RCX), 255); t.a.sh(SHL, 4, R(RAX), 8); t.a.alu(OR, 4, RAX, R(RCX)); }
                    2 => { t.src(RCX); t.a.alui(AND, 4, R(RCX), 0xFF00); t.a.alu(OR, 4, RAX, R(RCX)); }
                    3 => t.a.lds(1, RAX, R(RAX)), _ => {}
                }
                dst = Some(st.to);
            }
            _ => {
                let v = arg(&mut t) as u32; let v = v | (arg(&mut t) as u32) << 8;
                match alt { 0 => { t.a.movi(RAX, v); dst = Some(n); } a if a & 1 != 0 => { t.a.movi(RSI, v); t.load(2); dst = Some(n); } _ => { t.a.movi(RSI, v); t.get(RDI, n); t.store(2); } }
            }
        }
        if !keep { t.st = St { bank: t.st.bank, ..St::default() }; }
        match dst {
            Some(15) => {
                let bank = t.st.bank;
                let s = St { bank, pipe: Some(fetch(bank, t.pc).0), ..St::default() };
                if op & 0xF0 == 0xF0 && alt == 0 {
                    // The target is written in the program.
                    let to = u16::from_le_bytes([fetch(bank, t.pc.wrapping_sub(2)).0, fetch(bank, t.pc.wrapping_sub(1)).0]);
                    let k = t.key(s, to); t.j.link(t.a, KEY, k);
                } else { let k = t.key(s, 0); t.a.ld(2, RAX, R(RAX)); t.a.alui(OR, 4, R(RAX), k); let i = t.j.indirect; t.a.jmp_to(i); }
                open = false;
            }
            Some(n) => { t.a.st(2, r(n), RAX); if n == 14 { let f = (*core).reads; t.a.call_to(f); } }
            None => {}
        }
    }
    close(t.a, &mut line, t.pc);
    if open { let s = t.st; let pc = t.pc; let k = t.key(s, pc); t.j.link(t.a, KEY, k); }
    (place.map(|p| p as u32), t.pc.wrapping_sub(first).max(1) as u32)
}

#[test]
fn dots_become_planes() {
    let row = u64::from_le_bytes([1, 0, 0, 0, 0, 0, 0, 1]);
    assert_eq!((row & 0x0101_0101_0101_0101).wrapping_mul(0x8040_2010_0804_0201) >> 56, 0x81);
}
