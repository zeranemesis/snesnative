//! S-DSP: eight voices, echo and noise, one stereo sample at a time.
use std::sync::OnceLock;

#[repr(C)]
#[derive(Clone, Copy)]
struct Voice {
    /// Decoded samples: twelve, of which the oldest four are being heard.
    buf: [i32; 12], at: u8,
    /// Current block, and how many of its samples are decoded.
    block: u16, offset: u8,
    pitch: u32, env: i32, hidden: i32, stage: u8, delay: u8, out: i32,
}
const RELEASE: u8 = 0; const ATTACK: u8 = 1; const DECAY: u8 = 2; const SUSTAIN: u8 = 3;

/// Samples kept for one picture: 32000 per second, 50 pictures.
pub const ROOM: usize = 2048;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Dsp {
    pub regs: [u8; 128], v: [Voice; 8],
    counter: u32, noise: u32, kon: u8, even: u8, echo_at: u16, echo_len: u16, fir: [[i32; 8]; 2], fir_at: u8,
    pub pcm: [[i16; 2]; ROOM], pub n: u32,
}

/// Samples between two steps, and the place in the cycle of each rate.
const RATE: [u16; 32] = [0, 2048, 1536, 1280, 1024, 768, 640, 512, 384, 320, 256, 192, 160, 128, 96, 80, 64, 48, 40, 32, 24, 20, 16, 12, 10, 8, 6, 5, 4, 3, 2, 1];
const PHASE: [u16; 32] = [0, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 536, 0, 1040, 0, 0];

/// The console's smoothing curve, rebuilt from its formula.
fn gauss() -> &'static [i32; 512] {
    static T: OnceLock<[i32; 512]> = OnceLock::new();
    T.get_or_init(|| {
        let mut t = [0f64; 512];
        let pi = std::f64::consts::PI;
        for n in 0..512 {
            let k = 0.5 + n as f64;
            let (s, a, b) = ((pi * k * 1.28 / 1024.0).sin(), ((pi * k * 2.0 / 1023.0).cos() - 1.0) * 0.5, ((pi * k * 4.0 / 1023.0).cos() - 1.0) * 0.08);
            t[511 - n] = s * (a + b + 1.0) / k;
        }
        let mut out = [0; 512];
        for p in 0..128 {
            let four = [p, p + 256, 511 - p, 255 - p];
            let scale = 2048.0 / four.iter().map(|&i| t[i]).sum::<f64>();
            for i in four { out[i] = (t[i] * scale + 0.5) as i32; }
        }
        out
    })
}
fn clamp(v: i32) -> i32 { v.clamp(-32768, 32767) }

impl Dsp {
    pub fn new() -> Dsp {
        let v = Voice { buf: [0; 12], at: 0, block: 0, offset: 0, pitch: 0, env: 0, hidden: 0, stage: RELEASE, delay: 0, out: 0 };
        let mut regs = [0; 128];
        regs[0x6C] = 0xE0;
        Dsp { regs, v: [v; 8], counter: 0, noise: 0x4000, kon: 0, even: 0, echo_at: 0, echo_len: 0, fir: [[0; 8]; 2], fir_at: 0, pcm: [[0; 2]; ROOM], n: 0 }
    }
    pub fn write(&mut self, at: u8, v: u8) {
        self.regs[at as usize] = v;
        match at { 0x4C => self.kon = v, 0x7C => self.regs[0x7C] = 0, _ => {} }
    }
    /// True when something of this rate moves on.
    fn step(&self, rate: u8) -> bool { let r = rate as usize; r != 0 && (self.counter + PHASE[r] as u32) % RATE[r] as u32 == 0 }

    fn envelope(&mut self, i: usize) {
        let r = i * 16;
        let (a0, a1, gain) = (self.regs[r + 5], self.regs[r + 6], self.regs[r + 7]);
        let mut e = self.v[i].env;
        if self.v[i].stage == RELEASE { self.v[i].env = (e - 8).max(0); return; }
        let rate;
        if a0 & 0x80 != 0 {
            match self.v[i].stage {
                ATTACK => { rate = (a0 & 15) * 2 + 1; e += if rate < 31 { 32 } else { 1024 }; }
                s => { e -= 1; e -= e >> 8; rate = if s == DECAY { (a0 >> 4 & 7) * 2 + 16 } else { a1 & 31 }; }
            }
        } else {
            rate = gain & 31;
            match gain >> 5 {
                0..=3 => { rate_direct(&mut self.v[i], gain); return; }
                4 => e -= 32, 5 => { e -= 1; e -= e >> 8; }
                6 => e += 32, _ => e += if self.v[i].hidden >= 0x600 { 8 } else { 32 },
            }
        }
        let limit = if a0 & 0x80 != 0 { a1 >> 5 } else { gain >> 5 } as i32;
        if self.v[i].stage == DECAY && e >> 8 == limit { self.v[i].stage = SUSTAIN; }
        self.v[i].hidden = e;
        if !(0..=0x7FF).contains(&e) { e = e.clamp(0, 0x7FF); if self.v[i].stage == ATTACK { self.v[i].stage = DECAY; } }
        if self.step(rate) { self.v[i].env = e; }
    }

    fn decode(&mut self, i: usize, ram: &[u8; 0x10000]) {
        let v = &mut self.v[i];
        let head = ram[v.block as usize];
        let (shift, filter) = (head >> 4, head >> 2 & 3);
        for k in 0..4 {
            let b = ram[v.block.wrapping_add(1 + (v.offset + k) as u16 / 2) as usize];
            let n = if k & 1 == 0 { b as i8 >> 4 } else { (b << 4) as i8 >> 4 } as i32;
            let mut s = if shift > 12 { (n >> 3) << 11 } else { n << shift >> 1 };
            let p = |back: usize| v.buf[(v.at as usize + 12 - back) % 12];
            let (p1, p2) = (p(1), p(2) >> 1);
            match filter {
                1 => s += (p1 >> 1) + (-p1 >> 5),
                2 => s += p1 - p2 + (p2 >> 4) + (p1 * -3 >> 6),
                3 => s += p1 - p2 + (p1 * -13 >> 7) + (p2 * 3 >> 4),
                _ => {}
            }
            v.buf[v.at as usize] = (clamp(s) * 2) as i16 as i32;
            v.at = (v.at + 1) % 12;
        }
        v.offset += 4;
    }

    /// One sample of the eight voices, then the echo.
    pub fn sample(&mut self, ram: &mut [u8; 0x10000]) {
        self.counter = if self.counter == 0 { 30719 } else { self.counter - 1 };
        let table = gauss();
        let (pmon, non, eon, flg) = (self.regs[0x2D], self.regs[0x3D], self.regs[0x4D], self.regs[0x6C]);
        // Keys are read every other sample.
        self.even ^= 1;
        let (kon, koff) = if self.even != 0 { (std::mem::take(&mut self.kon), self.regs[0x5C]) } else { (0, 0) };
        if self.step(flg & 31) { self.noise = self.noise >> 1 | ((self.noise ^ self.noise >> 1) & 1) << 14; }
        let (mut main, mut echo) = ([0i32; 2], [0i32; 2]);
        let mut before = 0;
        for i in 0..8 {
            let (r, bit) = (i * 16, 1u8 << i);
            let dir = (self.regs[0x5D] as u16) << 8;
            let entry = dir.wrapping_add(self.regs[r + 4] as u16 * 4);
            let word = |ram: &[u8; 0x10000], a: u16| ram[a as usize] as u16 | (ram[a.wrapping_add(1) as usize] as u16) << 8;
            let mut pitch = (self.regs[r + 2] as i32 | (self.regs[r + 3] as i32 & 0x3F) << 8).max(0);
            if pmon & bit != 0 && i > 0 { pitch += (before >> 5) * pitch >> 10; }
            if self.v[i].delay > 0 {
                if self.v[i].delay == 5 { let v = &mut self.v[i]; v.block = word(ram, entry); v.offset = 0; v.at = 0; v.buf = [0; 12]; self.regs[0x7C] &= !bit; }
                let v = &mut self.v[i];
                (v.env, v.hidden) = (0, 0);
                v.delay -= 1;
                v.pitch = if v.delay & 3 != 0 { 0x4000 } else { 0 };
                pitch = 0;
            }
            // Four samples around the current place.
            let v = &self.v[i];
            let mut out = 0;
            if v.env != 0 {
                out = if non & bit != 0 { (self.noise << 1) as i16 as i32 } else {
                    let (f, at) = ((v.pitch >> 4 & 255) as usize, (v.pitch >> 12) as usize + v.at as usize);
                    let s = |k: usize| v.buf[(at + k) % 12];
                    let t = (table[255 - f] * s(0) >> 11) + (table[511 - f] * s(1) >> 11) + (table[256 + f] * s(2) >> 11);
                    clamp(t as i16 as i32 + (table[f] * s(3) >> 11)) & !1
                };
                out = (out * v.env >> 11) & !1;
            }
            self.regs[r + 8] = (v.env >> 4) as u8;
            self.regs[r + 9] = (out >> 8) as u8;
            before = out;
            for c in 0..2 {
                let a = out * self.regs[r + c] as i8 as i32 >> 7;
                main[c] = clamp(main[c] + a);
                if eon & bit != 0 { echo[c] = clamp(echo[c] + a); }
            }
            let head = ram[self.v[i].block as usize];
            if flg & 0x80 != 0 || head & 3 == 1 { self.v[i].stage = RELEASE; self.v[i].env = 0; }
            if koff & bit != 0 { self.v[i].stage = RELEASE; }
            if kon & bit != 0 { self.v[i].delay = 5; self.v[i].stage = ATTACK; }
            if self.v[i].delay == 0 { self.envelope(i); }
            let due = self.v[i].pitch >= 0x4000;
            self.v[i].pitch = ((self.v[i].pitch & 0x3FFF) as i32 + pitch).clamp(0, 0x7FFF) as u32;
            if due {
                if self.v[i].offset >= 16 {
                    let v = &mut self.v[i];
                    v.block = v.block.wrapping_add(9);
                    if head & 1 != 0 { v.block = word(ram, entry.wrapping_add(2)); if v.delay == 0 { self.regs[0x7C] |= bit; } }
                    self.v[i].offset = 0;
                }
                self.decode(i, ram);
            }
        }
        // Echo: eight taps, then feedback into memory.
        let at = ((self.regs[0x6D] as u16) << 8).wrapping_add(self.echo_at);
        self.fir_at = (self.fir_at + 1) & 7;
        let mut wet = [0; 2];
        for c in 0..2 {
            let a = at.wrapping_add(c as u16 * 2);
            self.fir[c][self.fir_at as usize] = i16::from_le_bytes([ram[a as usize], ram[a.wrapping_add(1) as usize]]) as i32 >> 1;
            let tap = |k: usize| self.fir[c][(self.fir_at as usize + 1 + k) & 7] * self.regs[0x0F + k * 16] as i8 as i32 >> 6;
            wet[c] = clamp(((0..7).map(tap).sum::<i32>() as i16 as i32) + tap(7) as i16 as i32) & !1;
        }
        if flg & 0x20 == 0 {
            for c in 0..2 {
                let a = at.wrapping_add(c as u16 * 2);
                let e = clamp(echo[c] + (wet[c] * self.regs[0x0D] as i8 as i32 >> 7) as i16 as i32) & !1;
                let e = (e as i16).to_le_bytes();
                ram[a as usize] = e[0]; ram[a.wrapping_add(1) as usize] = e[1];
            }
        }
        if self.echo_at == 0 { self.echo_len = (self.regs[0x7D] as u16 & 15) << 11; }
        self.echo_at += 4;
        if self.echo_at >= self.echo_len { self.echo_at = 0; }
        let mut o = [0i16; 2];
        for c in 0..2 {
            let m = main[c] * self.regs[0x0C + c * 16] as i8 as i32 >> 7;
            let e = wet[c] * self.regs[0x2C + c * 16] as i8 as i32 >> 7;
            o[c] = if flg & 0x40 != 0 { 0 } else { clamp(m as i16 as i32 + e as i16 as i32) as i16 };
        }
        if (self.n as usize) < ROOM { self.pcm[self.n as usize] = o; self.n += 1; }
    }
}
fn rate_direct(v: &mut Voice, gain: u8) { v.env = (gain as i32 & 127) << 4; v.hidden = v.env; if v.stage == ATTACK && v.env > 0x7FF { v.stage = DECAY; } }
