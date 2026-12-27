//! Chips without a processor: decompression (S-DD1, SPC7110), sprites (OBC1), clocks.
use crate::machine::{mirror, Machine, SRAM};

// ---- Date and time ----
/// Days since 1970 of a date.
fn days(y: i64, m: i64, d: i64) -> i64 {
    let y = y - (m <= 2) as i64;
    let (era, yoe) = (y.div_euclid(400), y.rem_euclid(400));
    era * 146_097 + yoe * 365 + yoe / 4 - yoe / 100 + (153 * (m + if m > 2 { -3 } else { 9 }) + 2) / 5 + d - 1 - 719_468
}
/// Seconds, minutes, hours, day, month, year, day of the week.
fn date(s: i64) -> [u32; 7] {
    let (z, d) = (s.div_euclid(86400) + 719_468, s.rem_euclid(86400));
    let (era, doe) = (z.div_euclid(146_097), z.rem_euclid(146_097));
    let yoe = (doe - doe / 1460 + doe / 36524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    [d % 60, d / 60 % 60, d / 3600, doy - (153 * mp + 2) / 5 + 1, month, yoe + era * 400 + (month <= 2) as i64, (z + 3).rem_euclid(7)].map(|v| v as u32)
}
/// Clock of the computer, in seconds of local time.
fn local() -> i64 {
    #[cfg_attr(windows, link(name = "kernel32"))]
    extern "system" { fn GetLocalTime(t: *mut u16); }
    let mut t = [0u16; 8];
    unsafe { GetLocalTime(t.as_mut_ptr()); }
    let t = t.map(i64::from);
    days(t[0], t[1], t[3]) * 86400 + t[4] * 3600 + t[5] * 60 + t[6]
}
fn now() -> [u32; 7] { date(local()) }
#[test]
fn dates_come_back() {
    assert_eq!(date(days(2026, 12, 22) * 86400 + 59), [59, 0, 0, 22, 12, 2026, 2]);
    for d in (0..40000).step_by(13) { let [_, _, _, day, month, year, _] = date(d * 86400); assert_eq!(days(year as i64, month as i64, day as i64), d); }
}

/// S-RTC: the time, one digit after the other.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Rtc { mode: u8, at: i8, digits: [u8; 16] }
pub fn rtc_read(r: &mut Rtc) -> u8 {
    if r.mode != 1 { return 0; }
    if r.at < 0 { r.at = 0; return 15; }
    if r.at > 12 { r.at = -1; return 15; }
    r.at += 1;
    r.digits[r.at as usize - 1]
}
pub fn rtc_write(r: &mut Rtc, v: u8) {
    match (v & 15, r.mode) {
        (13, _) => { let [s, mi, h, d, mo, y, w] = now(); r.digits[..13].copy_from_slice(&[s % 10, s / 10, mi % 10, mi / 10, h % 10, h / 10, d % 10, d / 10, mo, y % 10, y / 10 % 10, y / 100 - 10, w].map(|v| v as u8)); (r.mode, r.at) = (1, -1); }
        (14, _) => r.mode = 2,
        (15, _) => {}
        (0, 2) => (r.mode, r.at) = (3, 0),
        (_, 2) => (r.mode, r.at) = (0, -1),
        // The computer already knows the time: what the game sets is taken and forgotten.
        _ => {}
    }
}

/// OBC1: a window on a list of sprites in RAM.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Obc { at: u8, high: u8 }
fn obc_place(o: &Obc, a: usize) -> usize {
    let base = if o.high & 1 != 0 { 0x1800 } else { 0x1C00 };
    SRAM + match a { 0x1FF0..=0x1FF3 => base + ((o.at as usize & 0x7F) << 2) + (a & 3), 0x1FF4 => base + (o.at as usize >> 2 & 0x1F) + 0x200, _ => a }
}
pub fn obc_read(m: &mut Machine, a: usize) -> u8 { m.mem[obc_place(&m.chips.obc, a & 0x1FFF)] }
pub fn obc_write(m: &mut Machine, a: usize, v: u8) {
    let a = a & 0x1FFF;
    let at = obc_place(&m.chips.obc, a);
    let s = (m.chips.obc.at & 3) * 2;
    match a { 0x1FF5 => m.chips.obc.high = v, 0x1FF6 => m.chips.obc.at = v, _ => {} }
    let v = if a == 0x1FF4 { m.mem[at] & !(3 << s) | (v & 3) << s } else { v };
    m.store(at, v);
}

// ---- S-DD1 ----
/// How far to go on, for each state: length of the codes, next state after a run, after a break.
const STEPS: [[u8; 3]; 33] = [
    [0, 25, 25], [0, 2, 1], [0, 3, 1], [0, 4, 2], [0, 5, 3], [1, 6, 4], [1, 7, 5], [1, 8, 6], [1, 9, 7], [2, 10, 8], [2, 11, 9], [2, 12, 10], [2, 13, 11], [3, 14, 12], [3, 15, 13], [3, 16, 14], [3, 17, 15],
    [4, 18, 16], [4, 19, 17], [5, 20, 18], [5, 21, 19], [6, 22, 20], [6, 23, 21], [7, 24, 22], [7, 24, 23], [0, 26, 1], [1, 27, 2], [2, 28, 4], [3, 29, 8], [4, 30, 12], [5, 31, 16], [6, 32, 18], [7, 24, 22],
];
/// Decompresses `n` bytes. `read`: a byte of ROM at a distance from the start.
pub fn sdd1(read: &dyn Fn(u32) -> u8, n: usize) -> Vec<u8> {
    let head = read(0);
    let (planes, near) = (head >> 6, head >> 4 & 3);
    let (mut at, mut bit) = (0u32, 4u32);
    let mut runs = [(0u32, false); 8];
    let mut states = [(0u8, 0u8); 32];
    let mut past = [0u16; 8];
    let (mut plane, mut count) = ([1usize, 7, 3, 0][planes as usize], 0usize);
    let mut next = || -> u8 {
        match planes {
            0 => plane ^= 1,
            1 => { plane ^= 1; if count & 127 == 0 { plane = plane + 2 & 7; } }
            2 => { plane ^= 1; if count & 127 == 0 { plane ^= 2; } }
            _ => plane = count & 7,
        }
        count += 1;
        let p = past[plane];
        let c = (plane & 1) << 4 | match near { 0 => (p & 0x1C0) >> 5 | p & 1, 1 => (p & 0x180) >> 5 | p & 1, 2 => (p & 0xC0) >> 5 | p & 1, _ => (p & 0x180) >> 5 | p & 3 } as usize;
        let (state, likely) = states[c];
        let [code, run, stop] = STEPS[state as usize];
        let r = &mut runs[code as usize];
        if *r == (0, false) {
            let mut w = (read(at) as u32) << bit & 255;
            bit += 1;
            if w & 0x80 != 0 {
                w |= read(at + 1) as u32 >> (9 - bit);
                bit += code as u32;
                // The bits after the first tell the length, backwards.
                let k = code as u32;
                let v = !(w >> (7 - k)) & (1 << k) - 1;
                *r = (if k == 0 { 0 } else { v.reverse_bits() >> (32 - k) }, true);
            } else { *r = (1 << code, false); }
            if bit & 8 != 0 { at += 1; bit &= 7; }
        }
        let b = if r.0 > 0 { r.0 -= 1; 0 } else { r.1 = false; 1 };
        if *r == (0, false) {
            if b == 1 { if state < 2 { states[c].1 ^= 1; } states[c].0 = stop; } else { states[c].0 = run; }
        }
        let b = b ^ likely;
        past[plane] = p << 1 | b as u16;
        b
    };
    let mut out = Vec::with_capacity(n + 1);
    while out.len() < n {
        if planes == 3 { out.push((0..8).fold(0, |v, k| v | next() << k)); }
        else { let (mut x, mut y) = (0, 0); for k in (0..8).rev() { x |= next() << k; y |= next() << k; } out.extend([x, y]); }
    }
    out.truncate(n);
    out
}

// ---- SPC7110 ----
const MODEL: [[u8; 3]; 53] = [
    [0x5A, 1, 1], [0x25, 2, 6], [0x11, 3, 8], [0x08, 4, 10], [0x03, 5, 12], [0x01, 5, 15], [0x5A, 7, 7], [0x3F, 8, 19], [0x2C, 9, 21], [0x20, 10, 22], [0x17, 11, 23], [0x11, 12, 25], [0x0C, 13, 26], [0x09, 14, 28],
    [0x07, 15, 29], [0x05, 16, 31], [0x04, 17, 32], [0x03, 18, 34], [0x02, 5, 35], [0x5A, 20, 20], [0x48, 21, 39], [0x3A, 22, 40], [0x2E, 23, 42], [0x26, 24, 44], [0x1F, 25, 45], [0x19, 26, 46], [0x15, 27, 25],
    [0x11, 28, 26], [0x0E, 29, 26], [0x0B, 30, 27], [0x09, 31, 28], [0x08, 32, 29], [0x07, 33, 30], [0x05, 34, 31], [0x04, 35, 33], [0x04, 36, 33], [0x03, 37, 34], [0x02, 38, 35], [0x02, 5, 36], [0x58, 40, 39],
    [0x4D, 41, 47], [0x43, 42, 48], [0x3B, 43, 49], [0x34, 44, 50], [0x2E, 45, 51], [0x29, 46, 44], [0x25, 24, 45], [0x56, 48, 47], [0x4F, 49, 47], [0x47, 50, 48], [0x41, 51, 49], [0x3C, 52, 50], [0x37, 43, 51],
];
#[repr(C)]
#[derive(Clone, Copy)]
pub struct Spc7110 {
    /// Ports $4800 to $483F.
    r: [u8; 64],
    contexts: [[[u8; 2]; 15]; 5], bpp: u32, at: u32, bits: u32, range: u32, input: u32, output: u8, dots: u64, colors: u64, result: u32,
    tile: [u8; 32], out: u32, mode: u8, from: u32,
    clock: [u8; 16], clock_step: u8, clock_at: u8,
    clock_base: i64, clock_week: u32, clock_dirty: bool,
}
impl Default for Spc7110 { fn default() -> Spc7110 { let mut s: Spc7110 = unsafe { std::mem::zeroed() }; s.r[0x32] = 1; s.r[0x33] = 2; s.clock_base = local(); s } }
/// Bits in even places to the top half, in odd ones to the bottom.
fn unmix(d: u64, bits: u32) -> u64 {
    let mut d = d & (1 << bits) - 1;
    d = 0x5555_5555_5555_5555 & (d << bits | d >> 1);
    d = 0x3333_3333_3333_3333 & (d | d >> 1);
    d = 0x0F0F_0F0F_0F0F_0F0F & (d | d >> 2);
    d = 0x00FF_00FF_00FF_00FF & (d | d >> 4);
    d = 0x0000_FFFF_0000_FFFF & (d | d >> 8);
    (d | d >> 16) & 0xFFFF_FFFF
}
fn to_front(list: u64, v: u64) -> u64 {
    for n in (0..64).step_by(4) {
        if list >> n & 15 == v { let mask = (!15u64) << n; return (list & mask) | (list << 4 & !mask) | v; }
    }
    list
}
/// Address in the data half of the ROM, which starts at 1 MB.
fn place(r: &[u8; 64], len: usize, at: u32) -> Option<usize> {
    let size = r[0x34] & 3;
    if size != 3 && at & 0x40_0000 != 0 { return None; }
    Some(0x10_0000 + mirror(at as usize & (0x10_0000 << size) - 1, len.saturating_sub(0x10_0000)))
}
fn data(s: &Spc7110, rom: &[u8], at: u32) -> u8 { place(&s.r, rom.len(), at).and_then(|p| rom.get(p)).copied().unwrap_or(0) }
impl Spc7110 {
    fn word(&self, at: usize) -> u32 { self.r[at] as u32 | (self.r[at + 1] as u32) << 8 }
    fn long(&self, at: usize) -> u32 { self.word(at) | (self.r[at + 2] as u32) << 16 }
    fn next(&mut self, rom: &[u8]) -> u32 { let v = data(self, rom, self.at); self.at += 1; v as u32 }
    fn start(&mut self, rom: &[u8]) {
        if self.mode == 3 { return; }
        self.contexts = [[[0; 2]; 15]; 5];
        (self.bpp, self.at, self.bits, self.range, self.output, self.dots, self.colors) = (1 << self.mode, self.from, 8, 256, 0, 0, 0xFEDC_BA98_7654_3210);
        self.input = self.next(rom) << 8;
        self.input |= self.next(rom);
        let skip = if self.r[0x0B] & 2 != 0 { self.word(5) } else { 0 };
        for _ in 0..=skip { self.decode(rom); }
        self.r[0x0C] |= 0x80;
        self.out = 0;
    }
    /// Eight dots.
    fn decode(&mut self, rom: &[u8]) {
        let bpp = self.bpp;
        for dot in 0..8 {
            let (mut map, mut differ) = (self.colors, 0);
            if bpp > 1 {
                let (a, b, c) = if bpp == 2 { (self.dots >> 2 & 3, self.dots >> 14 & 3, self.dots >> 16 & 3) } else { (self.dots & 15, self.dots >> 28 & 15, self.dots >> 32 & 15) };
                if a != b || b != c { differ = if b == c { 1 } else if c == a { 2 } else if a == b { 3 } else { 4 }; }
                self.colors = to_front(self.colors, a);
                map = to_front(to_front(to_front(map, c), b), a);
            }
            for plane in 0..bpp {
                let bit = if bpp > 1 { 1 << plane } else { 1 << (dot & 3) };
                let past = (bit - 1) & self.output as u32;
                let set = if bpp == 1 { (dot >= 4) as usize } else if bpp == 2 || plane >= 2 && past <= 1 { differ } else { 0 };
                let at = (bit + past - 1) as usize;
                let mut c = self.contexts[set][at];
                let [chance, run, stop] = MODEL[c[0] as usize];
                let split = self.range - chance as u32 & 255;
                let rare = self.input >= split << 8;
                self.output = self.output << 1 | rare as u8 ^ c[1];
                if rare { self.range -= split; self.input -= split << 8; } else { self.range = split; }
                if self.range <= 127 { c[0] = if rare { stop } else { run }; }
                if rare && chance > 0x55 { c[1] ^= 1; }
                self.contexts[set][at] = c;
                while self.range <= 127 {
                    self.range <<= 1;
                    self.input = self.input << 1 & 0xFFFF;
                    self.bits -= 1;
                    if self.bits == 0 { self.bits = 8; self.input += self.next(rom); }
                }
            }
            let mut k = self.output as u64 & (1 << bpp) - 1;
            if bpp == 1 { k ^= self.dots >> 15 & 1; }
            self.dots = self.dots << bpp | map >> (4 * k) & 15 & (1 << bpp) - 1;
        }
        self.result = match bpp { 1 => self.dots as u32, 2 => unmix(self.dots, 16) as u32, _ => unmix(unmix(self.dots, 32), 32) as u32 };
    }
    fn byte(&mut self, rom: &[u8]) -> u8 {
        if self.r[0x0C] & 0x80 == 0 { return 0; }
        if self.out == 0 {
            for row in 0..8 {
                let v = self.result.to_le_bytes();
                match self.bpp { 1 => self.tile[row] = v[0], _ => { self.tile[row * 2] = v[0]; self.tile[row * 2 + 1] = v[1]; if self.bpp == 4 { self.tile[row * 2 + 16] = v[2]; self.tile[row * 2 + 17] = v[3]; } } }
                for _ in 0..if self.r[0x0B] & 1 != 0 { self.r[7] } else { 1 } { self.decode(rom); }
            }
        }
        let v = self.tile[self.out as usize];
        self.out = (self.out + 1) & (8 * self.bpp - 1);
        v
    }
    // Direct reading of the data, with a stride.
    fn adjust(&self) -> u32 { let a = self.word(0x14); if self.r[0x18] & 8 != 0 { a as i16 as u32 } else { a } }
    fn fetch(&mut self, rom: &[u8]) { let a = if self.r[0x18] & 2 != 0 { self.adjust() } else { 0 }; self.r[0x10] = data(self, rom, self.long(0x11).wrapping_add(a) & 0xFF_FFFF); }
    fn set_offset(&mut self, v: u32) { self.r[0x11..0x14].copy_from_slice(&v.to_le_bytes()[..3]); }
    fn step(&mut self, rom: &[u8]) {
        let mode = self.r[0x18];
        let stride = if mode & 1 != 0 { let s = self.word(0x16); if mode & 4 != 0 { s as i16 as u32 } else { s } } else { 1 };
        if mode & 16 == 0 { self.set_offset(self.long(0x11).wrapping_add(stride)); } else { let a = self.adjust().wrapping_add(stride); self.r[0x14..0x16].copy_from_slice(&a.to_le_bytes()[..2]); }
        self.fetch(rom);
    }
    fn jump(&mut self, rom: &[u8], kind: u8) { if self.r[0x18] >> 5 == kind { self.set_offset(self.long(0x11).wrapping_add(self.adjust())); self.fetch(rom); } }

    /// The battery keeps the clock going through a reset.
    pub fn keep_clock(&mut self, old: &Spc7110, cyc: u64) { self.clock = old.clock; self.clock_week = old.clock_week; self.clock_base = old.clock_base + old.elapsed(cyc); }
    /// The clock in a file: its registers, its day of the week, and how far it is from the clock of the computer.
    pub fn clock_kept(&self, cyc: u64) -> Vec<u8> { [&self.clock[..], &self.clock_week.to_le_bytes(), &(self.clock_base + self.elapsed(cyc) - local()).to_le_bytes()].concat() }
    pub fn set_clock_kept(&mut self, d: &[u8], cyc: u64) {
        let Ok(d) = <&[u8; 28]>::try_from(d) else { return };
        self.clock.copy_from_slice(&d[..16]);
        self.clock_week = u32::from_le_bytes([d[16], d[17], d[18], d[19]]) % 7;
        self.clock_base = local() + i64::from_le_bytes([d[20], d[21], d[22], d[23], d[24], d[25], d[26], d[27]]).clamp(-1 << 33, 1 << 33) - self.elapsed(cyc);
    }
    /// Seconds since `clock_base`: none while the game holds the clock.
    fn elapsed(&self, cyc: u64) -> i64 { if self.clock[15] & 3 != 0 { 0 } else { (cyc / SECOND) as i64 } }
    /// Digits of the time: it runs with the game, from the computer's time at power-on.
    fn digits(&self, cyc: u64) -> [u8; 13] {
        let [s, mi, h, d, mo, y, w] = date(self.clock_base + self.elapsed(cyc));
        [s % 10, s / 10, mi % 10, mi / 10, h % 10, h / 10, d % 10, d / 10, mo % 10, mo / 10, y % 10, y / 10 % 10, (w + self.clock_week) % 7].map(|v| v as u8)
    }
    fn clock_read(&mut self, cyc: u64) -> u8 {
        if self.clock_step != 3 { return 0; }
        let k = self.clock_at as usize & 15;
        self.clock_at = self.clock_at.wrapping_add(1);
        if k < 13 { self.digits(cyc)[k] } else { self.clock[k] & if k == 13 { 0xB } else { 15 } }
    }
    fn clock_write(&mut self, cyc: u64, v: u8) {
        let k = self.clock_at as usize & 15;
        self.clock_at = self.clock_at.wrapping_add(1);
        if k == 15 {
            self.clock_set(cyc);
            let mut t = self.clock_base + self.elapsed(cyc);
            // Bit 0 sets the seconds to zero.
            if v & 1 != 0 { t -= t.rem_euclid(60); }
            self.clock[15] = v;
            self.clock_base = t - self.elapsed(cyc);
            return;
        }
        if k < 13 && !self.clock_dirty { let d = self.digits(cyc); self.clock_dirty = true; self.clock[..13].copy_from_slice(&d); }
        self.clock[k] = v;
    }
    /// The game is done writing: the time goes on from there.
    fn clock_set(&mut self, cyc: u64) {
        if !std::mem::take(&mut self.clock_dirty) { return; }
        let c = self.clock.map(i64::from);
        let two = |k: usize| c[k] + c[k + 1] * 10;
        let day = days(if two(10) < 90 { 2000 } else { 1900 } + two(10), two(8).clamp(1, 12), two(6).max(1));
        self.clock_base = day * 86400 + two(4) * 3600 + two(2) * 60 + two(0) - self.elapsed(cyc);
        self.clock_week = (c[12] - (day + 4)).rem_euclid(7) as u32;
    }
}
/// Clocks of the console in a second.
const SECOND: u64 = 21_477_272;
pub fn spc_read(m: &mut Machine, a: usize) -> Option<u8> {
    let cyc = m.cpu.cyc;
    let (s, rom) = (&mut m.chips.spc7110, &m.rom[..]);
    Some(match a {
        0x4800 => { let n = s.word(9).wrapping_sub(1); s.r[9..11].copy_from_slice(&n.to_le_bytes()[..2]); s.byte(rom) }
        0x4810 => { let v = s.r[0x10]; s.step(rom); v }
        0x481A => { s.jump(rom, 3); 0 }
        0x4801..=0x483F => s.r[a & 63],
        0x4840 => (s.clock_step != 0) as u8, 0x4841 => s.clock_read(cyc), 0x4842 => 0x80,
        _ => return None,
    })
}
/// True when the banks changed.
pub fn spc_write(m: &mut Machine, a: usize, v: u8) -> bool {
    let cyc = m.cpu.cyc;
    let (s, rom) = (&mut m.chips.spc7110, &m.rom[..]);
    match a {
        0x4840 => { s.clock_set(cyc); s.clock_step = v & 1; return false; }
        0x4841 => {
            match s.clock_step { 1 => s.clock_step = match v { 3 => 4, 12 => 2, _ => 1 }, 2 => { s.clock_at = v & 15; s.clock_step = 3; } 4 => { s.clock_at = v & 15; s.clock_step = 5; } 5 => s.clock_write(cyc, v & 15), _ => {} }
            return false;
        }
        0x4801..=0x483F => {}
        _ => return false,
    }
    let k = a & 63;
    if matches!(k, 0x0C | 0x10 | 0x28..=0x2D | 0x2F) { return false; }
    let old = std::mem::replace(&mut s.r[k], if k == 0x18 { v & 0x7F } else { v });
    match k {
        4 => { let at = s.long(1).wrapping_add((v as u32) << 2); let b = |k| data(s, rom, at + k); let (mode, from) = (b(0), (b(1) as u32) << 16 | (b(2) as u32) << 8 | b(3) as u32); s.mode = mode & 3; s.from = from; }
        6 => { s.r[0x0C] &= 0x7F; s.start(rom); }
        0x13 | 0x18 => s.fetch(rom),
        0x14 => s.jump(rom, 1),
        0x15 => { if s.r[0x18] & 2 != 0 { s.fetch(rom); } s.jump(rom, 2); }
        0x25 => {
            let (a, b) = (s.word(0x20), s.word(0x24));
            let r = if s.r[0x2E] & 1 != 0 { (a as i16 as i32 * b as i16 as i32) as u32 } else { a * b };
            s.r[0x28..0x2C].copy_from_slice(&r.to_le_bytes());
        }
        0x27 => {
            let (a, b) = (s.word(0x20) | s.word(0x22) << 16, s.word(0x26));
            let (q, r) = if b == 0 { (0, a) } else if s.r[0x2E] & 1 != 0 { let (a, b) = (a as i32, b as i16 as i32); (a.wrapping_div(b) as u32, a.wrapping_rem(b) as u32) } else { (a / b, a % b) };
            s.r[0x28..0x2C].copy_from_slice(&q.to_le_bytes());
            s.r[0x2C..0x2E].copy_from_slice(&r.to_le_bytes()[..2]);
        }
        0x2E => s.r[0x20..0x2E].fill(0),
        0x30..=0x34 => return old != v,
        _ => {}
    }
    false
}
pub fn spc_map(m: &mut Machine) {
    let r = m.chips.spc7110.r;
    let (len, size) = (m.rom.len(), m.ram_size);
    for bank in 0..256usize {
        for at in (0..0x10000usize).step_by(0x2000) {
            if matches!(bank, 0x40..=0x7D) { m.page_none(bank, at); continue; }
            if bank & 0x40 == 0 && at < 0x8000 { if at == 0x6000 { if r[0x30] & 0x80 != 0 { m.page_ram(bank, at, SRAM, 0, size); } else { m.page_none(bank, at); } } continue; }
            if matches!(bank, 0x7E | 0x7F) { continue; }
            let low = (bank & 15) << 16 | at;
            match bank >> 4 & 3 {
                0 => m.page_rom(bank, at, low),
                k => match place(&r, len, (r[0x30 + k] as u32 & 7) << 20 | low as u32) { Some(p) => m.page_rom(bank, at, p), None => m.page_none(bank, at) },
            }
        }
    }
}

#[test]
fn front_of_the_list() {
    assert_eq!(to_front(0xFEDC_BA98_7654_3210, 3), 0xFEDC_BA98_7654_2103);
    assert_eq!((unmix(0xAAAA, 16), unmix(0x5555, 16)), (0xFF, 0xFF00));
}
