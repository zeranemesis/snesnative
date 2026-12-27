//! CX4 (Mega Man X2 and X3): a Hitachi HG51B whose program lies in the game itself.
use crate::lang::tr;
use crate::{asm::*, jit::Jit, machine::{Machine, CHIP}};
use std::mem::offset_of;

const NEVER: u32 = 1 << 24;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Cx4 {
    cyc: u64, next: u64, key: u32,
    a: u32, p: u32, high: u32, low: u32, mdr: u32, rom: u32, ram: u32, mar: u32, dpr: u32,
    /// N is bit 23 of `nv`, Z means `zv` is zero.
    nv: u32, zv: u32, c: u8, v: u8,
    r: [u32; 16], sp: u32, stack: [u32; 8],
    base: u32, from: u32, to: u32, count: u32, page: u32, on: u8, irq: u8, mute: u8,
    ports: [u8; 32], tmp: u32,
}
impl Default for Cx4 { fn default() -> Cx4 { let mut c: Cx4 = unsafe { std::mem::zeroed() }; c.zv = 1; c } }
/// Working memory, at the start of `CHIP`.
const RAM: usize = CHIP;

pub struct Core { jit: Jit, table: Box<[u32]> }
macro_rules! at { ($f:ident) => { At(RBX, offset_of!(Cx4, $f) as i32) } }
const KEY: i32 = offset_of!(Cx4, key) as i32;
fn r(n: u8) -> Rm { At(RBX, offset_of!(Cx4, r) as i32 + (n & 15) as i32 * 4) }

pub fn plug(m: &mut Machine, data: &[u8]) -> Result<(), String> {
    if data.len() < 3072 { return Err(tr("PROGRAMME DE LA PUCE TROP COURT", "CHIP PROGRAM TOO SHORT").into()); }
    let table: Box<[u32]> = data[..3072].chunks_exact(3).map(|b| b[0] as u32 | (b[1] as u32) << 8 | (b[2] as u32) << 16).collect();
    let jit = Jit::new(&raw mut m.chips.cx4 as usize, m as *mut Machine as usize, table.as_ptr() as usize, KEY, offset_of!(Cx4, cyc) as i32, 0);
    m.cores.cx4 = Some(Core { jit, table });
    Ok(())
}
pub fn reset(m: &mut Machine) { if let Some(c) = &mut m.cores.cx4 { c.jit.flush(); let _ = &c.table; } }

fn lines(m: &mut Machine) { if m.chips.cx4.irq != 0 { m.cpu.line |= 2; m.cpu.next = 0; } else { m.cpu.line &= !2; } }
/// What the chip reads outside: the cartridge, as the console sees it.
fn outside(m: &mut Machine, at: u32) -> u8 { if at & 0x40_E000 == 0x6000 { m.mem[RAM + (at as usize & 0xFFF)] } else if at & 0x40_8000 == 0x8000 || at >> 16 & 0x7F == 0x70 { m.peek(at) } else { 0 } }
fn put(m: &mut Machine, at: u32, v: u8) { if at & 0x40_E000 == 0x6000 { m.mem[RAM + (at as usize & 0xFFF)] = v; } else if at >> 16 & 0x7F == 0x70 { m.poke(at, v); } }

pub fn read(m: &mut Machine, at: u32) -> Option<u8> {
    if at & 0x40_E000 != 0x6000 { return None; }
    catch_up(m);
    let a = at as usize & 0xFFF;
    if a < 0xC00 { return Some(m.mem[RAM + a]); }
    if at & 0x1000 == 0 { return Some(0); }
    let c = &m.chips.cx4;
    let byte = |v: u32, k: usize| (v >> (k * 8)) as u8;
    Some(match a {
        0xF40..=0xF42 => byte(c.from, a - 0xF40), 0xF43 | 0xF44 => byte(c.count, a - 0xF43), 0xF45..=0xF47 => byte(c.to, a - 0xF45),
        0xF49..=0xF4B => byte(c.base, a - 0xF49), 0xF4D | 0xF4E => byte(c.page, a - 0xF4D), 0xF51 => c.mute,
        0xF53..=0xF5F => c.on << 6 | c.irq << 1,
        0xF60..=0xF7F => c.ports[a & 31],
        0xF80..=0xFAF | 0xFC0..=0xFEF => { let k = a & 0x3F; byte(c.r[k / 3], k % 3) }
        _ => 0,
    })
}
pub fn write(m: &mut Machine, at: u32, v: u8) {
    if at & 0x40_E000 != 0x6000 { return; }
    catch_up(m);
    let a = at as usize & 0xFFF;
    if a < 0xC00 { m.mem[RAM + a] = v; return; }
    if at & 0x1000 == 0 { return; }
    let c = &mut m.chips.cx4;
    let set = |w: &mut u32, k: usize| *w = *w & !(255 << (k * 8)) | (v as u32) << (k * 8);
    match a {
        0xF40..=0xF42 => set(&mut c.from, a - 0xF40), 0xF43 | 0xF44 => set(&mut c.count, a - 0xF43),
        0xF45..=0xF47 => {
            set(&mut c.to, a - 0xF45);
            if a == 0xF47 { let (from, to, n) = (c.from, c.to, c.count); for k in 0..n { let v = outside(m, (from + k) & 0xFF_FFFF); put(m, (to + k) & 0xFF_FFFF, v); } }
        }
        0xF49..=0xF4B => { set(&mut c.base, a - 0xF49); m.cores.cx4.as_mut().unwrap().jit.flush(); }
        0xF4D | 0xF4E => { set(&mut c.page, a - 0xF4D); c.page &= 0x7FFF; }
        0xF4F => if c.on == 0 { c.on = 1; c.key = c.page << 8 | v as u32; c.cyc = m.cpu.cyc; },
        0xF51 => { c.mute = v & 1; if v & 1 != 0 { c.irq = 0; lines(m); } }
        0xF5E => { c.irq = 0; lines(m); }
        0xF60..=0xF7F => c.ports[a & 31] = v,
        0xF80..=0xFAF | 0xFC0..=0xFEF => { let k = a & 0x3F; set(&mut c.r[k / 3], k % 3); }
        _ => {}
    }
}
impl Cx4 { pub fn back(&mut self, n: u64) { self.cyc = self.cyc.saturating_sub(n); } }
pub fn catch_up(m: &mut Machine) {
    if m.chips.cx4.on == 0 { return; }
    let to = m.cpu.cyc;
    let m: *mut Machine = m;
    unsafe {
        let c = &raw mut (*m).chips.cx4;
        while (*c).on != 0 && (*c).cyc < to {
            (*c).next = to;
            let key = (*c).key;
            let mem = &raw mut (*m).mem as *mut u8;
            let core = (*m).cores.cx4.as_mut().unwrap_unchecked() as *mut Core;
            (*core).jit.run(key, mem, |j, a| (None, translate(m, j, a, key)));
        }
    }
}

extern "win64" fn halt(m: *mut Machine) { unsafe { let c = &mut (*m).chips.cx4; c.on = 0; if c.mute == 0 { c.irq = 1; lines(&mut *m); } } }
extern "win64" fn load(m: *mut Machine) { unsafe { let v = outside(&mut *m, (*m).chips.cx4.mar); (*m).chips.cx4.mdr = v as u32; } }
extern "win64" fn save(m: *mut Machine) { unsafe { let c = (*m).chips.cx4; put(&mut *m, c.mar, c.mdr as u8); } }

struct Tr<'a> { a: &'a mut Asm, j: &'a mut Jit, pc: u32 }
impl Tr<'_> {
    fn call(&mut self, f: usize) { self.a.st(8, at!(cyc), R12); self.a.mov(8, RCX, RBP); self.a.call_far(f); self.a.ld(8, R12, at!(cyc)); }
    fn place(n: u32) -> Option<Rm> { Some(match n { 1 => at!(high), 2 => at!(low), 3 => at!(mdr), 8 => at!(rom), 0xC => at!(ram), 0x13 => at!(mar), 0x1C => at!(dpr), 0x28 => at!(p), 0x60..=0x7F => r(n as u8), _ => return None }) }
    /// Register `n` into `to`; `imm`: the number itself.
    fn get(&mut self, to: u8, n: u32, imm: bool) {
        if imm { return self.a.movi(to, n); }
        let n = n & 0x7F;
        // Reading outside: the byte comes in the data register.
        if matches!(n, 0x2E | 0x2F) { self.call(load as *const () as usize); return self.a.ld(4, to, at!(mdr)); }
        if let Some(p) = Tr::place(n) { return self.a.ld(4, to, p); }
        let v = match n {
            0x20 => self.pc & 255,
            0x50..=0x5F => [0, 0xFF_FFFF, 0xFF00, 0xFF_0000, 0xFFFF, 0xFF_FF00, 0x80_0000, 0x7F_FFFF, 0x8000, 0x7FFF, 0xFF_7FFF, 0xFF_FF7F, 0x1_0000, 0xFE_FFFF, 0x100, 0xFEFF][n as usize & 15],
            _ => 0,
        };
        self.a.movi(to, v);
    }
    /// EAX into register `n`.
    fn put(&mut self, n: u32) {
        match n & 0x7F {
            0x2E | 0x2F => self.call(save as *const () as usize),
            n => if let Some(p) = Tr::place(n) { if n == 0x28 { self.a.alui(AND, 4, R(RAX), 0x7FFF); } self.a.st(4, p, RAX); },
        }
    }
    fn nz(&mut self) { self.a.st(4, at!(nv), RAX); self.a.st(4, at!(zv), RAX); }
    /// A shifted as the opcode says, in EAX.
    fn acc(&mut self, op: u32) { self.a.ld(4, RAX, at!(a)); let s = [0, 1, 8, 16][op as usize >> 8 & 3]; if s > 0 { self.a.sh(SHL, 4, R(RAX), s); self.a.alui(AND, 4, R(RAX), 0xFF_FFFF); } }
    /// EAX op ECX, on 24 bits held at the top of 32 so that the host gives the flags.
    fn math(&mut self, sub: bool) {
        self.a.sh(SHL, 4, R(RAX), 8); self.a.sh(SHL, 4, R(RCX), 8);
        self.a.alu(if sub { SUB } else { ADD }, 4, RAX, R(RCX));
        self.a.set(if sub { NC } else { C }, at!(c)); self.a.set(O, at!(v));
        self.a.sh(SHR, 4, R(RAX), 8); self.nz();
    }
    fn jump(&mut self, key: u32) { self.j.link(self.a, KEY, key); }
}

unsafe fn translate(m: *mut Machine, j: &mut Jit, a: &mut Asm, key: u32) -> u32 {
    let base = (*m).chips.cx4.base;
    let mut t = Tr { a, j, pc: key };
    t.a.alu(CMP, 8, R12, at!(next));
    let leave = t.j.leave;
    let go = t.a.jcc(C); t.a.call_to(leave); t.a.d(key); t.a.land(go);
    let index = |a: &mut Asm| { a.alui(AND, 4, R(RCX), 0xFFF); a.alui(CMP, 4, R(RCX), 0xC00); let ok = a.jcc(C); a.alui(SUB, 4, R(RCX), 0x400); a.land(ok); };
    for count in 1.. {
        let at = (base + t.pc * 2) & 0xFF_FFFF;
        let op = outside(&mut *m, at) as u32 | (outside(&mut *m, at + 1) as u32) << 8;
        let here = t.pc;
        t.pc += 1;
        t.a.alui(ADD, 8, R(R12), 1);
        let (n, imm) = (op & 255, op & 0x400 != 0);
        let flag = |k: u32, a: &mut Asm| match k {
            // Set, then NZ is true: equal, carry, minus, overflow.
            0 => { a.alui(CMP, 4, at!(zv), 0); a.set(Z, R(RAX)); a.testi(4, R(RAX), 1); }
            1 => a.testi(1, at!(c), 1), 2 => a.testi(4, at!(nv), 0x80_0000), _ => a.testi(1, at!(v), 1),
        };
        // The page of a far jump comes from P.
        let target = here & !255 | n;
        let go_to = |t: &mut Tr| if op & 0x200 != 0 { t.a.ld(4, RAX, at!(p)); t.a.sh(SHL, 4, R(RAX), 8); t.a.alui(OR, 4, R(RAX), n); let i = t.j.indirect; t.a.jmp_to(i); } else { t.jump(target); };
        let next = t.pc;
        match op >> 10 {
            2 => { go_to(&mut t); return count; }
            3..=6 => { flag((op >> 10) - 3, t.a); let no = t.a.jcc(Z); go_to(&mut t); t.a.land(no); }
            9 => {
                flag([3, 1, 0, 2][op as usize >> 8 & 3], t.a);
                let no = t.a.jcc(if op & 1 != 0 { Z } else { NZ }); t.jump(next + 1); t.a.land(no);
            }
            10..=14 => {
                let no = if op >> 10 > 10 { flag((op >> 10) - 11, t.a); Some(t.a.jcc(Z)) } else { None };
                t.a.ld(4, RAX, at!(sp)); t.a.sti(4, Ix(RBX, RAX, 2, offset_of!(Cx4, stack) as i32), next); t.a.alui(ADD, 4, R(RAX), 1); t.a.alui(AND, 4, R(RAX), 7); t.a.st(4, at!(sp), RAX);
                go_to(&mut t);
                match no { Some(n) => t.a.land(n), None => return count }
            }
            15 => {
                t.a.ld(4, RCX, at!(sp)); t.a.alui(SUB, 4, R(RCX), 1); t.a.alui(AND, 4, R(RCX), 7); t.a.st(4, at!(sp), RCX);
                t.a.ld(4, RAX, Ix(RBX, RCX, 2, offset_of!(Cx4, stack) as i32)); let i = t.j.indirect; t.a.jmp_to(i); return count;
            }
            16 => { t.a.ld(4, RAX, at!(mar)); t.a.alui(ADD, 4, R(RAX), 1); t.a.alui(AND, 4, R(RAX), 0xFF_FFFF); t.a.st(4, at!(mar), RAX); }
            18 | 19 | 34 | 35 => { t.get(RAX, n, imm); t.a.st(4, at!(tmp), RAX); t.acc(op); t.a.mov(4, RCX, RAX); t.a.ld(4, RAX, at!(tmp)); t.math(true); if op >> 10 > 30 { t.a.st(4, at!(a), RAX); } }
            20 | 21 | 32 | 33 | 36 | 37 => { t.get(RCX, n, imm); t.a.st(4, at!(tmp), RCX); t.acc(op); t.a.ld(4, RCX, at!(tmp)); t.math(!matches!(op >> 10, 32 | 33)); if op >> 10 > 30 { t.a.st(4, at!(a), RAX); } }
            22 if op & 0x300 == 0x100 || op & 0x300 == 0x200 => { let w = (op >> 8 & 3) as u8; t.a.lds(w, RAX, at!(a)); t.a.alui(AND, 4, R(RAX), 0xFF_FFFF); t.nz(); t.a.st(4, at!(a), RAX); }
            24 | 25 => { t.get(RAX, n, imm); t.put([0, 3, 0x13, 0x28][op as usize >> 8 & 3]); if op & 0x300 == 0 { t.a.st(4, at!(a), RAX); } }
            26 | 27 | 58 | 59 if op & 0x300 != 0x300 => {
                if imm { t.a.ld(4, RCX, at!(dpr)); t.a.alui(ADD, 4, R(RCX), n); } else { t.a.ld(4, RCX, at!(a)); }
                index(t.a);
                let part = At(RBX, offset_of!(Cx4, ram) as i32 + (op >> 8 & 3) as i32);
                let place = Ix(RBP, RCX, 0, RAM as i32);
                if op & 0x8000 == 0 { t.a.ld(1, RAX, place); t.a.st(1, part, RAX); } else { t.a.ld(1, RAX, part); t.a.st(1, place, RAX); }
            }
            28 | 29 => { if imm { t.a.movi(RCX, op & 0x3FF); } else { t.a.ld(4, RCX, at!(a)); t.a.alui(AND, 4, R(RCX), 0x3FF); } t.a.ld(4, RAX, Ix(R13, RCX, 2, 0)); t.a.st(4, at!(rom), RAX); }
            31 if op & 0x200 == 0 => t.a.sti(1, At(RBX, offset_of!(Cx4, p) as i32 + (op >> 8 & 1) as i32), if op & 0x100 != 0 { n & 0x7F } else { n }),
            38 | 39 => {
                t.get(RCX, n, imm); t.a.ld(4, RAX, at!(a));
                // Signed, 24 bits by 24: both at the top of 32 bits, then of 64.
                t.a.sh(SHL, 4, R(RAX), 8); t.a.sh(SHL, 4, R(RCX), 8); t.a.movsxd(RAX, RAX); t.a.movsxd(RCX, RCX); t.a.imul(8, RAX, R(RCX)); t.a.sh(SAR, 8, R(RAX), 16);
                t.a.mov(8, RCX, RAX); t.a.alui(AND, 4, R(RAX), 0xFF_FFFF); t.a.st(4, at!(low), RAX); t.a.sh(SHR, 8, R(RCX), 24); t.a.alui(AND, 4, R(RCX), 0xFF_FFFF); t.a.st(4, at!(high), RCX);
            }
            40..=47 => {
                t.get(RCX, n, imm); t.a.st(4, at!(tmp), RCX); t.acc(op); t.a.ld(4, RCX, at!(tmp));
                match op >> 11 { 20 => { t.a.alu(XOR, 4, RAX, R(RCX)); t.a.alui(XOR, 4, R(RAX), 0xFF_FFFF); } 21 => t.a.alu(XOR, 4, RAX, R(RCX)), 22 => t.a.alu(AND, 4, RAX, R(RCX)), _ => t.a.alu(OR, 4, RAX, R(RCX)) }
                t.nz(); t.a.st(4, at!(a), RAX);
            }
            48..=55 => {
                t.get(RCX, n, imm); t.a.alui(AND, 4, R(RCX), 31);
                t.a.alui(CMP, 4, R(RCX), 25); let ok = t.a.jcc(C); t.a.movi(RCX, if op >> 11 == 25 { 23 } else { 24 }); t.a.land(ok);
                t.a.ld(4, RAX, at!(a));
                match op >> 11 {
                    24 => t.a.shc(SHR, 4, R(RAX)),
                    25 => { t.a.sh(SHL, 4, R(RAX), 8); t.a.sh(SAR, 4, R(RAX), 8); t.a.shc(SAR, 4, R(RAX)); }
                    26 => { t.a.mov(8, RDX, RAX); t.a.sh(SHL, 8, R(RDX), 24); t.a.alu(OR, 8, RAX, R(RDX)); t.a.shc(SHR, 8, R(RAX)); }
                    _ => t.a.shc(SHL, 8, R(RAX)),
                }
                t.a.alui(AND, 4, R(RAX), 0xFF_FFFF); t.nz(); t.a.st(4, at!(a), RAX);
            }
            56 if op & 0x200 == 0 => { t.a.ld(4, RAX, if op & 0x100 != 0 { at!(mdr) } else { at!(a) }); t.put(n); }
            60 => { t.a.ld(4, RAX, at!(a)); t.a.ld(4, RCX, r(n as u8)); t.a.st(4, at!(a), RCX); t.a.st(4, r(n as u8), RAX); }
            62 => for p in [at!(a), at!(p), at!(ram), at!(dpr)] { t.a.sti(4, p, 0); },
            63 => { t.call(halt as *const () as usize); t.a.call_to(leave); t.a.d(next); return count; }
            _ => {}
        }
        // At the end of a page the program goes on in the one P names.
        if t.pc & 255 == 0 { t.a.ld(4, RAX, at!(p)); t.a.sh(SHL, 4, R(RAX), 8); let i = t.j.indirect; t.a.jmp_to(i); return count; }
        if count == 64 { let k = t.pc; t.jump(k); return count; }
    }
    NEVER
}
