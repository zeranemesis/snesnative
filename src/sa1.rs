//! SA-1: a second, faster 65816 in the cartridge, with its own transfers, timer and arithmetic.
use crate::{asm::Asm, cpu::{self, Bus, Cpu, Map}, jit::Jit, machine::{changed, mirror, Machine, CHIP, SRAM}};

const NEVER: u64 = u64::MAX;
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Sa1 {
    pub cpu: Cpu,
    /// What each side asks of the other, what it accepts, and what is pending.
    control: u8, reply: u8, snes_on: u8, snes_irq: u8, on: u8, irq: u8,
    crv: u16, cnv: u16, civ: u16, snv: u16, siv: u16,
    timer: u8, hcnt: u16, vcnt: u16, start: u64, timer_at: u64, h: u16, v: u16,
    banks: [u8; 4], snes_block: u8, block: u8,
    dma: u8, convert: u8, from: u32, to: u32, count: u16, line: u8, streaming: bool,
    two: bool, dots: [u8; 16],
    math: u8, ma: u16, mb: u16, mr: u64, over: u8,
    bits: u8, bits_at: u32, bit: u8,
    /// Set when it did something the console waits for.
    told: bool,
}
impl Default for Sa1 {
    fn default() -> Sa1 {
        let mut s: Sa1 = unsafe { std::mem::zeroed() };
        (s.control, s.timer_at, s.banks) = (0x20, NEVER, [0, 1, 2, 3]);
        s
    }
}
pub struct Core { pub jit: Jit, bus: Bus, map: Box<Map>, low: bool }

extern "win64" fn read_slow(m: *mut Machine, at: u32) -> u32 { unsafe { read(&mut *m, at) as u32 } }
extern "win64" fn write_slow(m: *mut Machine, at: u32, v: u32) { unsafe { write(&mut *m, at, v as u8) } }

pub fn plug(m: &mut Machine) {
    let map: Box<Map> = unsafe { Box::new(std::mem::zeroed()) };
    let state = &raw mut m.chips.sa1.cpu as usize;
    let mut jit = Jit::new(state, m as *mut Machine as usize, &raw const *map as usize, cpu::KEY_AT, cpu::CYC_AT, 2);
    let bus = Bus::new(&mut jit, 2, read_slow, write_slow, changed);
    m.cores.sa1 = Some(Core { jit, bus, map, low: false });
}

impl Sa1 { pub fn shape(&self) -> [u8; 8] { let b = self.banks; [b[0], b[1], b[2], b[3], self.block, 0, 0, 0] } }

/// Where a bank reads in the ROM: four blocks of 1 MB, chosen by the game.
fn place(banks: &[u8; 4], bank: usize, at: usize) -> usize {
    if bank >= 0xC0 { return ((banks[bank >> 4 & 3] & 7) as usize) << 20 | (bank & 15) << 16 | at; }
    let k = bank >> 5 & 1 | bank >> 6 & 2;
    (if banks[k] & 0x80 != 0 { (banks[k] & 7) as usize } else { k }) << 20 | (bank & 0x1F) << 15 | at & 0x7FFF
}
/// Pages of the console.
pub fn map(m: &mut Machine) {
    let (s, size) = (m.chips.sa1, m.ram_size);
    for bank in 0..256 {
        for at in (0..0x10000).step_by(0x2000) {
            match bank {
                0x7E | 0x7F => {}
                0x40..=0x4F if !s.streaming => m.page_ram(bank, at, SRAM, (bank & 15) << 16 | at, size),
                0x40..=0x7D => m.page_none(bank, at),
                0xC0.. => m.page_rom(bank, at, place(&s.banks, bank, at)),
                _ if at >= 0x8000 => m.page_rom(bank, at, place(&s.banks, bank, at)),
                _ if at == 0x6000 && !s.streaming => m.page_ram(bank, at, SRAM, (s.snes_block as usize & 31) << 13, size),
                _ if at == 0x6000 => m.page_none(bank, at),
                _ => {}
            }
        }
    }
    own_map(m);
}
fn own_map(m: &mut Machine) {
    let (s, size) = (m.chips.sa1, m.ram_size);
    let (rom, mem) = (m.rom.as_ptr() as usize, m.mem.as_ptr() as usize);
    let len = m.rom.len();
    let Some(core) = &mut m.cores.sa1 else { return };
    for bank in 0..256usize {
        for at in (0..0x10000usize).step_by(0x2000) {
            let p = bank << 3 | at >> 13;
            let ram = |n: usize| if size < 0x2000 { (0, 0, 4) } else { let h = mem + SRAM + (n & (size - 1)); (h, h, 4) };
            let (rd, wr, speed) = match bank {
                0xC0.. => (rom + mirror(place(&s.banks, bank, at), len), 0, 2),
                0x40..=0x4F => ram((bank & 15) << 16 | at),
                0x50..=0x7F => (0, 0, 4),
                _ if at >= 0x8000 => (rom + mirror(place(&s.banks, bank, at), len), 0, 2),
                _ if at == 0 => (mem + CHIP, mem + CHIP, 2),
                _ if at == 0x6000 && s.block & 0x80 == 0 => ram((s.block as usize & 31) << 13),
                _ => (0, 0, if at == 0x6000 { 4 } else { 2 }),
            };
            core.map.rd[p] = if rd == 0 { 0 } else { rd.wrapping_sub(p << 13) };
            core.map.wr[p] = if wr == 0 { 0 } else { wr.wrapping_sub(p << 13) };
            core.map.speed[p] = speed;
        }
    }
}

// ---- Memory of the chip, seen by its own processor ----
fn peek(m: &mut Machine, at: u32) -> u8 {
    let p = m.cores.sa1.as_ref().unwrap().map.rd[at as usize >> 13];
    if p != 0 { unsafe { *(p.wrapping_add(at as usize) as *const u8) } } else { read(m, at) }
}
fn poke(m: &mut Machine, at: u32, v: u8) {
    let p = m.cores.sa1.as_ref().unwrap().map.wr[at as usize >> 13];
    if p == 0 { return write(m, at, v); }
    let o = p.wrapping_add(at as usize).wrapping_sub(m.mem.as_ptr() as usize);
    m.store(o, v);
}
fn ram(m: &Machine, at: u32) -> usize { SRAM + (at as usize & m.ram_size.max(1) - 1) }
/// The same memory with an address for each dot: byte, and shift within it.
fn dot(m: &Machine, at: u32) -> (usize, u8, u8) { if m.chips.sa1.two { (ram(m, at >> 2), (at & 3) as u8 * 2, 3) } else { (ram(m, at >> 1), (at & 1) as u8 * 4, 15) } }
fn dot_at(m: &Machine, at: u32) -> Option<u32> {
    if at >> 20 == 6 { Some(at & 0xF_FFFF) } else if at & 0x40_E000 == 0x6000 && m.chips.sa1.block & 0x80 != 0 { Some((m.chips.sa1.block as u32 & 0x7F) << 13 | at & 0x1FFF) } else { None }
}
fn read(m: &mut Machine, at: u32) -> u8 {
    if let Some(d) = dot_at(m, at) { let (b, s, mask) = dot(m, d); return m.mem[b] >> s & mask; }
    if at >> 20 == 4 { return m.mem[ram(m, at)]; }
    if at & 0x40_0000 != 0 { return 0; }
    match at & 0xFFFF { 0x3000..=0x37FF => m.mem[CHIP + (at as usize & 0x7FF)], 0x2300..=0x23FF => port(m, at as u8, true), 0x6000..=0x7FFF => { let b = m.chips.sa1.block as u32; m.mem[ram(m, b << 13 | at & 0x1FFF)] } _ => 0 }
}
fn write(m: &mut Machine, at: u32, v: u8) {
    if let Some(d) = dot_at(m, at) { let (b, s, mask) = dot(m, d); let v = m.mem[b] & !(mask << s) | (v & mask) << s; return m.store(b, v); }
    if at >> 20 == 4 { let b = ram(m, at); return m.store(b, v); }
    if at & 0x40_0000 != 0 { return; }
    match at & 0xFFFF { 0x3000..=0x37FF => m.store(CHIP + (at as usize & 0x7FF), v), 0x2200..=0x22FF => set(m, at as u8, v), 0x6000..=0x7FFF => { let b = m.chips.sa1.block as u32; let b = ram(m, b << 13 | at & 0x1FFF); m.store(b, v); } _ => {} }
}

// ---- Seen by the console ----
pub fn snes_read(m: &mut Machine, at: u32) -> Option<u8> {
    let a = at & 0xFFFF;
    if at >> 20 == 4 || at & 0x40_E000 == 0x6000 { catch_up(m); return Some(tile(m, at)); }
    if at & 0x40_0000 != 0 { return None; }
    match a { 0x3000..=0x37FF => { catch_up(m); Some(m.mem[CHIP + (a as usize & 0x7FF)]) } 0x2300..=0x23FF => { catch_up(m); Some(port(m, a as u8, false)) } _ => None }
}
pub fn snes_write(m: &mut Machine, at: u32, v: u8) {
    if at & 0x40_0000 != 0 { return; }
    match at & 0xFFFF { 0x3000..=0x37FF => { catch_up(m); m.store(CHIP + (at as usize & 0x7FF), v); } 0x2200..=0x22FF => { catch_up(m); set(m, at as u8, v); } _ => {} }
}
/// Interrupt vectors replaced by the chip.
pub fn vector(m: &Machine, at: u32) -> Option<u32> {
    let s = &m.chips.sa1;
    match at { 0xFFEA | 0xFFFA if s.reply & 0x10 != 0 => Some(s.snv as u32), 0xFFEE | 0xFFFE if s.reply & 0x40 != 0 => Some(s.siv as u32), _ => None }
}

fn lines(m: &mut Machine) {
    let s = &mut m.chips.sa1;
    if s.snes_irq & s.snes_on & 0xA0 != 0 { if m.cpu.line & 2 == 0 { m.cpu.line |= 2; m.cpu.next = 0; } } else { m.cpu.line &= !2; }
    s.cpu.line = (s.irq & s.on & 0xE0 != 0) as u8;
    if s.irq & s.on & 0x10 != 0 { s.irq &= !0x10; s.cpu.nmi = 1; }
    s.cpu.next = 0;
}
fn set_byte(v: &mut u32, k: u32, b: u8) { *v = *v & !(255 << (k * 8)) | (b as u32) << (k * 8); }
fn half(v: &mut u16, k: u8, b: u8) { *v = if k & 1 != 0 { *v & 255 | (b as u16) << 8 } else { *v & 0xFF00 | b as u16 }; }

fn set(m: &mut Machine, r: u8, v: u8) {
    let s = &mut m.chips.sa1;
    match r {
        0x00 => {
            let old = std::mem::replace(&mut s.control, v);
            if v & 0x80 != 0 { s.irq |= 0x80; }
            if v & 0x10 != 0 { s.irq |= 0x10; }
            if old & !v & 0x20 != 0 {
                s.cpu = Cpu { cyc: s.cpu.cyc, s: 0x1FF, i: 1, zv: 1, io: 2, key: s.crv as u32 | cpu::E | cpu::M | cpu::X8, ..Cpu::default() };
                let key = s.cpu.key;
                explore(m, key);
            }
            lines(m);
        }
        0x01 => { s.snes_on = v; lines(m); }
        0x02 => { s.snes_irq &= !(v & 0xA0); lines(m); }
        0x03 | 0x04 => half(&mut s.crv, r - 3, v), 0x05 | 0x06 => half(&mut s.cnv, r - 5, v), 0x07 | 0x08 => half(&mut s.civ, r - 7, v),
        0x09 => { s.told = true; s.cpu.next = 0; s.reply = v; if v & 0x80 != 0 { s.snes_irq |= 0x80; } lines(m); }
        0x0A => { s.on = v; lines(m); }
        0x0B => { s.irq &= !(v & 0xF0); lines(m); }
        0x0C | 0x0D => half(&mut s.snv, r, v), 0x0E | 0x0F => half(&mut s.siv, r, v),
        0x10 => { s.timer = v; plan(s); }
        0x11 => { s.start = s.cpu.cyc; plan(s); }
        0x12 | 0x13 => { half(&mut s.hcnt, r, v); plan(s); }
        0x14 | 0x15 => { half(&mut s.vcnt, r, v); plan(s); }
        0x20..=0x23 => {
            let k = r as usize & 3;
            if s.banks[k] == v { return; }
            s.banks[k] = v;
            m.remap();
            // Code already translated from there is no longer what the banks hold.
            let gone = move |key: u32| { let b = (key >> 16 & 0xFF) as usize; if b >= 0xC0 { b >> 4 & 3 == k } else { b & 0x40 == 0 && key & 0x8000 != 0 && b >> 5 & 1 | b >> 6 & 2 == k } };
            m.jit.forget(gone);
            m.cores.sa1.as_mut().unwrap().jit.forget(gone);
            m.cpu.next = 0; m.chips.sa1.cpu.next = 0;
        }
        0x24 | 0x25 => {
            let b = if r == 0x24 { &mut s.snes_block } else { &mut s.block };
            if *b == v { return; }
            *b = v;
            if r == 0x24 {
                let size = m.ram_size;
                if !m.chips.sa1.streaming { for bank in (0..0x40).chain(0x80..0xC0) { m.page_ram(bank, 0x6000, SRAM, (v as usize & 31) << 13, size); } }
            } else {
                let host = m.mem.as_ptr() as usize + SRAM + ((v as usize & 31) << 13 & m.ram_size.max(1) - 1);
                let core = m.cores.sa1.as_mut().unwrap();
                if m.ram_size >= 0x2000 { for bank in (0..0x40).chain(0x80..0xC0usize) { let p = bank << 3 | 3; let h = if v & 0x80 != 0 { 0 } else { host.wrapping_sub(p << 13) }; core.map.rd[p] = h; core.map.wr[p] = h; } }
                if core.low { core.low = false; core.jit.forget(|k| k & 0x40_E000 == 0x6000); m.chips.sa1.cpu.next = 0; }
            }
        }
        0x30 => { s.dma = v; if v & 0x80 == 0 { s.line = 0; } }
        0x31 => { s.convert = v; if v & 0x80 != 0 && s.streaming { s.streaming = false; m.remap(); } }
        0x32..=0x34 => set_byte(&mut s.from, r as u32 - 0x32, v),
        0x35..=0x37 => {
            set_byte(&mut s.to, r as u32 - 0x35, v);
            if s.dma & 0x80 == 0 { return; }
            match (r, s.dma >> 4 & 3, s.dma & 4 != 0) {
                (0x36, 3, _) => { s.streaming = true; s.snes_irq |= 0x20; m.remap(); lines(m); }
                (0x36, 0 | 1, false) | (0x37, 0 | 1, true) => copy(m),
                _ => {}
            }
        }
        0x38 | 0x39 => half(&mut s.count, r, v),
        0x3F => s.two = v & 0x80 != 0,
        0x40..=0x4F => { s.dots[r as usize & 15] = v; if r & 7 == 7 && s.dma & 0xB0 == 0xA0 { line(m); } }
        0x50 => { s.math = v; if v & 2 != 0 { s.mr = 0; } }
        0x51 | 0x52 => half(&mut s.ma, r - 0x51, v), 0x53 => half(&mut s.mb, 0, v),
        0x54 => {
            half(&mut s.mb, 1, v);
            let (a, b) = (s.ma as i16, s.mb as i16);
            if s.math & 2 != 0 {
                let r = (s.mr as i64) + a as i64 * b as i64;
                // Sum of 40 bits, signed.
                let r40 = r << 24 >> 24;
                s.over = ((r >> 40) as u8) & 1;
                s.mr = r40 as u64 & 0xFF_FFFF_FFFF;
                s.mb = 0;
            } else if s.math & 1 != 0 {
                let d = s.mb as i32;
                s.mr = if d == 0 { 0 } else { ((a as i32).rem_euclid(d) as u64) << 16 | (a as i32).div_euclid(d) as u16 as u64 };
                (s.ma, s.mb) = (0, 0);
            } else { s.mr = (a as i32 * b as i32) as u32 as u64; s.mb = 0; }
        }
        0x58 => { s.bits = v; if v & 0x80 == 0 { skip(s); } }
        0x59..=0x5B => { set_byte(&mut s.bits_at, r as u32 - 0x59, v); s.bit = 0; }
        _ => {}
    }
}
/// Goes past the bits just used.
fn skip(s: &mut Sa1) { let n = s.bit + if s.bits & 15 == 0 { 16 } else { s.bits & 15 }; s.bits_at = (s.bits_at + (n >> 3) as u32) & 0xFF_FFFF; s.bit = n & 7; }

fn port(m: &mut Machine, r: u8, own: bool) -> u8 {
    let s = &mut m.chips.sa1;
    match r {
        0x00 => s.snes_irq & 0xA0 | s.reply & 0x5F,
        0x01 => s.irq & 0xE0 | s.control & 0x1F,
        0x02 => { if own { let (h, v) = counters(s); s.h = h / 4; s.v = v; } s.h as u8 }
        0x03 => (s.h >> 8) as u8, 0x04 => s.v as u8, 0x05 => (s.v >> 8) as u8,
        0x06..=0x0A => (s.mr >> ((r - 6) * 8)) as u8,
        0x0B => s.over << 7,
        0x0C | 0x0D => {
            let (at, bit) = (s.bits_at, s.bit);
            let w = (0..3).fold(0u32, |w, k| w | (peek(m, (at + k) & 0xFF_FFFF) as u32) << (k * 8)) >> bit;
            if r == 0x0C { return w as u8; }
            if m.chips.sa1.bits & 0x80 != 0 { skip(&mut m.chips.sa1); }
            (w >> 8) as u8
        }
        0x0E => 0x23,
        _ => 0,
    }
}

// ---- Timer ----
/// Clocks of a line, and lines.
fn shape(s: &Sa1) -> (u64, u64) { if s.timer & 0x80 != 0 { (2048, 512) } else { (1364, 262) } }
fn counters(s: &Sa1) -> (u16, u16) { let (w, h) = shape(s); let t = (s.cpu.cyc - s.start.min(s.cpu.cyc)) % (w * h); ((t % w) as u16, (t / w) as u16) }
fn plan(s: &mut Sa1) {
    let (w, h) = shape(s);
    let (x, y) = (s.hcnt as u64 * 4, s.vcnt as u64);
    let (at, every) = match s.timer & 3 { 0 => { s.timer_at = NEVER; return; } 1 => (x, w), 2 => (y * w, w * h), _ => (y * w + x, w * h) };
    if x >= w && s.timer & 1 != 0 || y >= h && s.timer & 2 != 0 { s.timer_at = NEVER; return; }
    let gone = s.cpu.cyc - s.start.min(s.cpu.cyc);
    s.timer_at = s.start + at + if gone >= at { ((gone - at) / every + 1) * every } else { 0 };
    s.cpu.next = 0;
}
impl Sa1 {
    pub fn back(&mut self, n: u64) {
        self.cpu.cyc = self.cpu.cyc.saturating_sub(n);
        self.cpu.spin = 0;
        // Any whole turn of the counters is the same.
        let (w, h) = shape(self);
        if self.start < n { self.start += (n - self.start).div_ceil(w * h) * (w * h); }
        self.start -= n;
        plan(self);
    }
}

// ---- Transfers ----
fn copy(m: &mut Machine) {
    let s = m.chips.sa1;
    for k in 0..s.count as u32 {
        let v = match s.dma & 3 { 0 => peek(m, (s.from + k) & 0xFF_FFFF), 1 => m.mem[ram(m, s.from + k)], 2 => m.mem[CHIP + ((s.from + k) as usize & 0x7FF)], _ => 0 };
        let to = if s.dma & 4 != 0 { ram(m, s.to + k) } else { CHIP + ((s.to + k) as usize & 0x7FF) };
        m.store(to, v);
    }
    let s = &mut m.chips.sa1;
    s.cpu.cyc += s.count as u64 * if s.dma & 5 != 0 { 4 } else { 2 };
    s.irq |= 0x20;
    lines(m);
}
/// A line of eight dots becomes bit planes.
fn line(m: &mut Machine) {
    let s = &mut m.chips.sa1;
    let depth = s.convert & 3;
    let planes = 2usize << (2 - depth.min(2));
    let at = (s.to as usize & 0x7FF & !((1 << (7 - depth.min(2))) - 1)) + (s.line as usize & 8) * planes + (s.line as usize & 7) * 2;
    let from = (s.line as usize & 1) << 3;
    let dots = s.dots;
    s.line = (s.line + 1) & 15;
    for p in 0..planes {
        let v = (0..8).fold(0, |v, k| v | (dots[from + k] >> p & 1) << (7 - k));
        m.store(CHIP + (at + ((p & 6) << 3) + (p & 1) & 0x7FF), v);
    }
}
/// What the console reads while bitmaps are turned into tiles on the way.
fn tile(m: &mut Machine, at: u32) -> u8 {
    let s = m.chips.sa1;
    let depth = (s.convert & 3).min(2) as usize;
    let wide = (s.convert >> 2 & 7).min(5) as usize;
    let mask = m.ram_size.max(1) - 1;
    let at = if at & 0x40_0000 == 0 { (s.snes_block as usize & 31) << 13 | at as usize & 0x1FFF } else { at as usize & 0xF_FFFF };
    let inside = at & (1 << (6 - depth)) - 1;
    if inside == 0 {
        let planes = 2usize << (2 - depth);
        let row = (8 << wide) >> depth;
        let n = (at.wrapping_sub(s.from as usize) & mask) >> (6 - depth);
        let from = s.from as usize + (n >> wide) * 8 * row + (n & (1 << wide) - 1) * planes;
        for y in 0..8 {
            let w = (0..planes).fold(0u64, |w, k| w | (m.mem[SRAM + (from + y * row + k & mask)] as u64) << (k * 8));
            for p in 0..planes {
                let v = (0..8).fold(0, |v, x| v | ((w >> (x * planes + p) & 1) as u8) << (7 - x));
                m.mem[CHIP + (s.to as usize + y * 2 + ((p & 6) << 3) + (p & 1) & 0x7FF)] = v;
            }
        }
    }
    m.mem[CHIP + (s.to as usize + inside & 0x7FF)]
}

// ---- Running ----
fn push(m: &mut Machine, v: u8) {
    let c = &mut m.chips.sa1.cpu;
    let s = c.s;
    c.s = if c.key & cpu::E != 0 { 0x100 | s.wrapping_sub(1) & 255 } else { s.wrapping_sub(1) };
    poke(m, s as u32, v);
}
fn interrupt(m: &mut Machine, to: u16) {
    let key = m.chips.sa1.cpu.key;
    let e = key & cpu::E != 0;
    if !e { push(m, (key >> 16) as u8); }
    push(m, (key >> 8) as u8);
    push(m, key as u8);
    let p = m.chips.sa1.cpu.p(key) & if e { !0x10 } else { !0 };
    push(m, p);
    let c = &mut m.chips.sa1.cpu;
    c.i = 1;
    c.spin = 0;
    c.cyc += 16;
    c.key = to as u32 | key & (cpu::E | cpu::M | cpu::X8);
}
pub fn ahead(m: &mut Machine, at: u32, to: u64) -> u64 {
    m.chips.sa1.told = false;
    if at >= 0x3000 { for k in [at, at + 1] { m.marks[CHIP + (k as usize & 0x7FF)] |= 16; } }
    unsafe { run(m, to); }
    m.chips.sa1.told = false;
    to.min(m.chips.sa1.cpu.cyc)
}
pub fn told(m: &mut Machine) { m.chips.sa1.told = true; m.chips.sa1.cpu.next = 0; }
pub fn catch_up(m: &mut Machine) { let to = m.cpu.cyc; while m.chips.sa1.cpu.cyc < to { m.chips.sa1.told = false; unsafe { run(m, to); } } }

/// Raw pointers throughout, as for the console itself.
unsafe fn run(m: *mut Machine, to: u64) {
    let s = &raw mut (*m).chips.sa1;
    let mut out = vec![];
    while (*s).cpu.cyc < to && !(*s).told {
        if (*s).cpu.cyc >= (*s).timer_at { (*s).irq |= 0x40; plan(&mut *s); lines(&mut *m); }
        // Held by the console.
        if (*s).control & 0x60 != 0 { (*s).cpu.cyc = to; (*s).cpu.spin = 0; return; }
        let c = &raw mut (*s).cpu;
        if (*c).nmi != 0 { (*c).nmi = 0; (*c).wait = 0; interrupt(&mut *m, (*s).cnv); }
        else if (*c).line != 0 { (*c).wait &= 2; if (*c).i == 0 { interrupt(&mut *m, (*s).civ); } }
        let until = to.min((*s).timer_at);
        if (*c).wait != 0 { (*c).cyc = (*c).cyc.max(until); continue; }
        (*c).next = until;
        while (*c).cyc < (*c).next {
            let key = (*c).key;
            let mem = &raw mut (*m).mem as *mut u8;
            let core = (*m).cores.sa1.as_mut().unwrap_unchecked() as *mut Core;
            out.clear();
            (*core).jit.run(key, mem, |j, a| translate(m, core, j, a, key, &mut out));
            if (*c).wait != 0 || (*s).told { break; }
        }
    }
}
unsafe fn translate(m: *mut Machine, core: *mut Core, j: &mut Jit, a: &mut Asm, key: u32, out: &mut Vec<u32>) -> (Option<u32>, u32) {
    let pc = (key & 0xFF_FFFF) as usize;
    let page = (*core).map.rd[pc >> 13];
    if pc & 0x40_E000 == 0x6000 { (*core).low = true; }
    let small = pc & 0x40_F800 == 0x3000;
    let at = if small { CHIP + (pc & 0x7FF) } else { page.wrapping_add(pc).wrapping_sub(&raw const (*m).mem as usize) };
    let len = cpu::translate((*core).bus, j, a, key, &|at| peek(&mut *m, at), (*core).map.speed[pc >> 13] as u32, out, page == 0 && !small);
    (if at < SRAM + 0x50000 && (page != 0 || small) { Some(at as u32) } else { None }, len)
}
/// Translates what can be reached from the start of its program.
fn explore(m: &mut Machine, key: u32) {
    let m: *mut Machine = m;
    let mut todo = vec![key];
    unsafe {
        let core = (*m).cores.sa1.as_mut().unwrap() as *mut Core;
        let first = (*core).jit.count;
        while let Some(key) = todo.pop() {
            if (*core).jit.count - first > 10_000 { break; }
            if key & 0x40_8000 == 0 || (*core).jit.known(key) || key >> 16 & 0x7F >= 0x70 { continue; }
            if key & 0x40_0000 != 0 && key & 0x80_0000 == 0 { continue; }
            let mem = &raw mut (*m).mem as *mut u8;
            (*core).jit.get(key, mem, |j, a| translate(m, core, j, a, key, &mut todo));
        }
        (*m).ahead += (*core).jit.count - first;
    }
}

#[test]
fn division_rounds_down() {
    // Remainders of the chip are never negative.
    assert_eq!(((-7i32).rem_euclid(3), (-7i32).div_euclid(3)), (2, -3));
}
