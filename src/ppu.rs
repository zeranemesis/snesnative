//! The picture: one line at a time, or a part of one when the game changes something in the middle.
//! Other cores draw it, a band of lines each, while the game goes on: see `Band`.
//! A dot being composed is `depth << 24 | layer << 16 | colour`: the nearest one is simply the largest number.

/// The same loop twice, the second time for processors that take eight dots at once: the choice is made when it runs.
macro_rules! wide { ($(#[$m:meta])* $v:vis fn $name:ident($($a:ident: $t:ty),* $(,)?) $body:block) => {
    $(#[$m])*
    #[inline]
    $v fn $name($($a: $t),*) {
        #[inline(always)]
        fn any($($a: $t),*) $body
        #[target_feature(enable = "avx2")]
        unsafe fn eight($($a: $t),*) { any($($a),*) }
        if std::is_x86_feature_detected!("avx2") { unsafe { eight($($a),*) } } else { any($($a),*) }
    }
} }
pub(crate) use wide;

/// Columns of the console. Its dots are 8/7 as wide as tall.
pub const W: usize = 256;
pub const H: usize = 240;
/// Finest picture: four times as many dots each way.
pub const FINE: usize = 4;
type Line = [u32; W];
use crate::filter::{helpers, Job};
use std::sync::mpsc;

/// What the user chose; not part of the console.
#[derive(Clone, Copy, PartialEq)]
pub struct Look { pub fine: u8, pub no_limit: bool, /** Halved colours keep the bit that the console drops. */ pub soft: bool }

/// The finished picture. Line `y` starts at `y * FINE * W * FINE`; `scale` tells how many dots and rows it holds.
pub struct Screen { pub dots: Vec<u32>, pub scale: [(u8, u8); H], pub look: Look, pub skip: bool, pub help: bool, bands: Bands }
/// Lines left to another core: the picture chip as it was at the first one, then all that happened to it, in order.
struct Band { ppu: Ppu, log: Vec<Step> }
/// On line `line`: columns `from..to` to draw if there are any, otherwise a register written, or read when `r` has bit 7.
#[derive(Clone, Copy)]
struct Step { line: u16, from: u16, to: u16, r: u8, v: u8 }
/// The band being filled, those being drawn, those to use again.
struct Bands { open: Option<Box<Band>>, away: usize, free: Vec<Box<Band>>, back: (mpsc::Sender<Box<Band>>, mpsc::Receiver<Box<Band>>), turn: usize }
/// Lines of a band.
const BAND: u16 = 28;
/// Where a band is drawn. No two bands being drawn hold the same line.
#[derive(Clone, Copy)]
struct Canvas { dots: *mut u32, scale: *mut (u8, u8), look: Look }
unsafe impl Send for Canvas {}
impl Band {
    fn draw(&mut self, c: Canvas) {
        for &Step { line, from, to, r, v } in &self.log {
            self.ppu.line = line;
            if to > 0 { unsafe { self.ppu.draw(from as usize, to as usize, c); } } else if r & 0x80 != 0 { self.ppu.read(r & 0x7F, 0); } else { self.ppu.write(r, v); }
        }
        self.log.clear();
    }
}
impl Screen {
    pub fn new() -> Screen { Screen { dots: vec![0; W * FINE * H * FINE], scale: [(1, 1); H], look: Look { fine: 1, no_limit: false, soft: false }, skip: false, help: !helpers().is_empty(), bands: Bands { open: None, away: 0, free: vec![], back: mpsc::channel(), turn: 0 } } }
    fn canvas(&mut self) -> Canvas { Canvas { dots: self.dots.as_mut_ptr(), scale: self.scale.as_mut_ptr(), look: self.look } }
    /// The band being filled goes to another core.
    fn send(&mut self) {
        let Some(mut b) = self.bands.open.take() else { return };
        let (c, back) = (self.canvas(), self.bands.back.0.clone());
        self.bands.away += 1;
        self.bands.turn += 1;
        let job: Job = Box::new(move || { let c = c; b.draw(c); let _ = back.send(b); });
        helpers()[self.bands.turn % helpers().len()].send(job).expect("fil");
    }
    /// `h`: lines the console shows.
    pub fn source(&self, h: u16) -> crate::filter::Source<'_> { crate::filter::Source { dots: &self.dots, stride: FINE * W * FINE, sub: W * FINE, w: W, h: h as usize, scale: &self.scale } }
}
/// Those who draw still hold the dots.
impl Drop for Screen { fn drop(&mut self) { for _ in 0..self.bands.away { let _ = self.bands.back.1.recv(); } } }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Ppu {
    pub vram: [u8; 0x10000], pub cg: [u16; 256], oam: [u8; 544],
    /// Registers as written.
    pub raw: [u8; 64],
    oam_at: u16, oam_low: u8, cg_at: u8, cg_low: u8, cg_odd: u8, scroll_old: u8, m7_old: u8,
    hofs: [u16; 4], vofs: [u16; 4], m7: [i16; 4], m7_h: i16, m7_v: i16, m7_x: i16, m7_y: i16,
    pub vram_at: u16, vram_buf: [u8; 2], fixed: u16,
    /// Latched counters, and which half is read next.
    hc: u16, vc: u16, hv_odd: [u8; 2], latched: u8, over: u8, pub field: u8, pub pal: u8,
    /// Line being drawn, and the columns already done.
    pub line: u16, pub done: u16,
    mosaic_from: u16,
    /// Last value read from each of the two picture chips: it stays on the lines nothing drives.
    seen: [u8; 2],
    /// Mode 7 of the previous line, to draw what lies between.
    last7: [i32; 5],
}

/// Eight dots of a bit plane, one byte each, leftmost first in memory; then mirrored.
const PLANES: [[u64; 256]; 2] = {
    let mut t = [[0; 256]; 2];
    let mut i = 0;
    while i < 2048 {
        let (b, k) = (i / 8, i % 8);
        if b >> k & 1 != 0 { t[0][b] |= 1 << ((7 - k) * 8); t[1][b] |= 1 << (k * 8); }
        i += 1;
    }
    t
};
const SIZES: [[(i32, i32); 2]; 8] = [[(8, 8), (16, 16)], [(8, 8), (32, 32)], [(8, 8), (64, 64)], [(16, 16), (32, 32)], [(16, 16), (64, 64)], [(32, 32), (64, 64)], [(16, 32), (32, 64)], [(16, 32), (32, 32)]];
/// Depth of sprites by priority; those of the backgrounds, low then high, go between.
const SPRITE_Z: [u32; 4] = [3, 6, 9, 12];
const BACK: u32 = 0x20 << 16;

fn sign13(v: i16) -> i32 { ((v as i32) << 19) >> 19 }
/// Red and blue, then green 16 bits higher: room for a carry above each.
fn spread(c: u32) -> u32 { c & 0x7C1F | (c & 0x3E0) << 16 }
const CARRY: u32 = 0x0400_8020;
const FIELDS: u32 = 0x03E0_7C1F;

impl Ppu {
    pub fn new() -> Ppu {
        let mut p: Ppu = unsafe { std::mem::zeroed() };
        p.raw[0] = 0x80;
        p.oam_at = 0;
        p
    }
    pub fn height(&self) -> u16 { if self.raw[0x33] & 4 != 0 { 239 } else { 224 } }
    pub fn mode(&self) -> u8 { self.raw[5] & 7 }

    /// Columns of the current line, now or by another core.
    fn give(&mut self, from: usize, to: usize, s: &mut Screen) {
        if s.skip { return; }
        if !s.help { return unsafe { self.draw(from, to, s.canvas()) }; }
        if s.bands.open.is_none() {
            let mut b = s.bands.free.pop().unwrap_or_else(|| Box::new(Band { ppu: *self, log: vec![] }));
            b.ppu = *self;
            s.bands.open = Some(b);
        }
        self.note(Step { line: self.line, from: from as u16, to: to as u16, r: 0, v: 0 }, s);
        // The next band may start on the next line.
        if from == 0 && to == W && self.finer(s.look) > 1 { self.last7 = self.aim(); }
        if to == W && self.line % BAND == 0 { s.send(); }
    }
    fn note(&self, step: Step, s: &mut Screen) { if let Some(b) = &mut s.bands.open { b.log.push(step); } }
    /// All that was left to others is drawn: before the picture or what the sprites overflowed is looked at.
    pub fn settle(&mut self, s: &mut Screen) {
        if let Some(mut b) = s.bands.open.take() { b.draw(s.canvas()); self.over |= b.ppu.over; s.bands.free.push(b); }
        while s.bands.away > 0 {
            let b = s.bands.back.1.recv().expect("fil");
            s.bands.away -= 1;
            self.over |= b.ppu.over;
            s.bands.free.push(b);
        }
    }
    /// A register, for the program and for the band being filled.
    pub fn write_on(&mut self, r: u8, v: u8, s: &mut Screen) { self.note(Step { line: self.line, from: 0, to: 0, r, v }, s); self.write(r, v); }
    pub fn read_on(&mut self, r: u8, bus: u8, s: &mut Screen) -> u8 {
        // These move an address that later writes use.
        if matches!(r, 0x38..=0x3B) { self.note(Step { line: self.line, from: 0, to: 0, r: r | 0x80, v: 0 }, s); }
        if r == 0x3E { self.settle(s); }
        self.read(r, bus)
    }

    /// Everything a write can change is drawn first, up to column `x`.
    pub fn touch(&mut self, x: i32, s: &mut Screen) {
        let x = x.clamp(0, W as i32) as u16;
        if x > self.done && self.line > 0 { let from = self.done; self.done = x; self.give(from as usize, x as usize, s); }
    }
    pub fn finish_line(&mut self, s: &mut Screen) {
        if self.done < W as u16 { let from = self.done; self.done = W as u16; self.give(from as usize, W, s); }
    }

    fn oam_wrap(&self) -> usize { let a = self.oam_at as usize & 0x3FF; if a >= 0x200 { 0x200 | a & 0x1F } else { a } }
    fn vram_place(&self) -> usize {
        let a = self.vram_at;
        let a = match self.raw[0x15] >> 2 & 3 {
            1 => a & 0xFF00 | (a & 0x1F) << 3 | a >> 5 & 7,
            2 => a & 0xFE00 | (a & 0x3F) << 3 | a >> 6 & 7,
            3 => a & 0xFC00 | (a & 0x7F) << 3 | a >> 7 & 7,
            _ => a,
        };
        (a as usize & 0x7FFF) * 2
    }
    fn vram_next(&mut self, high: bool) { if (self.raw[0x15] & 0x80 != 0) == high { self.vram_at = self.vram_at.wrapping_add([1, 32, 128, 128][self.raw[0x15] as usize & 3]); } }
    fn oam_reload(&mut self) { self.oam_at = (self.raw[2] as u16 | (self.raw[3] as u16 & 1) << 8) * 2; }

    fn write(&mut self, r: u8, v: u8) {
        let old = self.raw[r as usize];
        self.raw[r as usize] = v;
        match r {
            0x02 | 0x03 => self.oam_reload(),
            0x04 => {
                let a = self.oam_wrap();
                if a >= 0x200 { self.oam[a] = v; }
                else if a & 1 == 0 { self.oam_low = v; } else { self.oam[a - 1] = self.oam_low; self.oam[a] = v; }
                self.oam_at = (self.oam_at + 1) & 0x3FF;
            }
            0x06 => if old != v { self.mosaic_from = self.line; },
            0x0D..=0x14 => {
                let k = (r - 0x0D) as usize;
                if k < 2 {
                    let w = (v as i16) << 8 | self.m7_old as i16;
                    self.m7_old = v;
                    if k == 0 { self.m7_h = w; } else { self.m7_v = w; }
                }
                let w = (v as u16) << 8;
                if k & 1 == 0 { self.hofs[k / 2] = w | self.scroll_old as u16 & !7 | self.hofs[k / 2] >> 8 & 7; } else { self.vofs[k / 2] = w | self.scroll_old as u16; }
                self.scroll_old = v;
            }
            0x16 | 0x17 => {
                self.vram_at = self.raw[0x16] as u16 | (self.raw[0x17] as u16) << 8;
                let p = self.vram_place();
                self.vram_buf = [self.vram[p], self.vram[p + 1]];
            }
            0x18 => { let p = self.vram_place(); self.vram[p] = v; self.vram_next(false); }
            0x19 => { let p = self.vram_place(); self.vram[p + 1] = v; self.vram_next(true); }
            0x1B..=0x20 => {
                let w = (v as i16) << 8 | self.m7_old as i16;
                self.m7_old = v;
                match r { 0x1F => self.m7_x = w, 0x20 => self.m7_y = w, _ => self.m7[r as usize - 0x1B] = w }
            }
            0x21 => { self.cg_at = v; self.cg_odd = 0; }
            0x22 => {
                if self.cg_odd == 0 { self.cg_low = v; } else { self.cg[self.cg_at as usize] = (v as u16 & 127) << 8 | self.cg_low as u16; self.cg_at = self.cg_at.wrapping_add(1); }
                self.cg_odd ^= 1;
            }
            0x32 => for (bit, at) in [(0x20, 0), (0x40, 5), (0x80, 10)] { if v & bit != 0 { self.fixed = self.fixed & !(31 << at) | (v as u16 & 31) << at; } },
            _ => {}
        }
    }
    pub fn latch(&mut self, h: u16, v: u16) { self.hc = h; self.vc = v; self.latched = 0x40; }
    /// `bus`: what an unconnected line would give.
    fn read(&mut self, r: u8, bus: u8) -> u8 {
        let chip = match r { 0x34..=0x3A | 0x3E => 0, 0x3B..=0x3D | 0x3F => 1, _ => return if r < 0x30 && matches!(r & 15, 4..=6 | 8..=10) { self.seen[0] } else { bus } };
        let v = self.value(r, self.seen[chip]);
        self.seen[chip] = v;
        v
    }
    fn value(&mut self, r: u8, bus: u8) -> u8 {
        match r {
            0x34..=0x36 => ((self.m7[0] as i32 * (self.m7[1] >> 8) as i32) >> ((r - 0x34) * 8)) as u8,
            0x38 => { let v = self.oam[self.oam_wrap()]; self.oam_at = (self.oam_at + 1) & 0x3FF; v }
            0x39 | 0x3A => {
                let high = r == 0x3A;
                let v = self.vram_buf[high as usize];
                if (self.raw[0x15] & 0x80 != 0) == high { let p = self.vram_place(); self.vram_buf = [self.vram[p], self.vram[p + 1]]; }
                self.vram_next(high);
                v
            }
            0x3B => {
                let c = self.cg[self.cg_at as usize];
                self.cg_odd ^= 1;
                if self.cg_odd != 0 { c as u8 } else { self.cg_at = self.cg_at.wrapping_add(1); (c >> 8) as u8 | bus & 0x80 }
            }
            0x3C | 0x3D => {
                let k = r as usize - 0x3C;
                let c = [self.hc, self.vc][k];
                self.hv_odd[k] ^= 1;
                if self.hv_odd[k] != 0 { c as u8 } else { (c >> 8) as u8 & 1 | bus & 0xFE }
            }
            0x3E => self.over | bus & 0x10 | 1,
            0x3F => { self.hv_odd = [0; 2]; let v = self.field << 7 | self.latched | bus & 0x20 | self.pal << 4 | 3; self.latched = 0; v }
            _ => bus,
        }
    }
    pub fn new_frame(&mut self, s: &mut Screen) { self.settle(s); self.over = 0; self.mosaic_from = 1; self.last7[4] = 0; }
    pub fn vblank(&mut self) { if self.raw[0] & 0x80 == 0 { self.oam_reload(); } }

    /// Windows of one layer: all ones where it is hidden.
    fn window(&self, layer: usize, mask: &mut Line) {
        let sel = [self.raw[0x23], self.raw[0x23] >> 4, self.raw[0x24], self.raw[0x24] >> 4, self.raw[0x25], self.raw[0x25] >> 4][layer] & 15;
        let logic = if layer < 4 { self.raw[0x2A] >> (layer * 2) } else { self.raw[0x2B] >> ((layer - 4) * 2) } & 3;
        let fill = |on: u8, l: u8, r: u8, out: &mut Line| {
            let (out_of, inside) = if on & 1 != 0 { (!0, 0) } else { (0, !0) };
            out.fill(out_of);
            if l <= r { out[l as usize..r as usize + 1].fill(inside); }
        };
        let (a, b) = (sel & 2 != 0, sel & 8 != 0);
        let mut other = [0; W];
        if a { fill(sel, self.raw[0x26], self.raw[0x27], mask); }
        if b { fill(sel >> 2, self.raw[0x28], self.raw[0x29], &mut other); }
        match (a, b) {
            (true, true) => for (m, o) in mask.iter_mut().zip(&other) { *m = match logic { 0 => *m | o, 1 => *m & o, 2 => *m ^ o, _ => !(*m ^ o) }; },
            (false, true) => *mask = other,
            (false, false) => mask.fill(0),
            _ => {}
        }
    }

    /// Eight dots of a row of a character, as colour numbers.
    #[inline(always)]
    fn row(&self, at: usize, bits: usize, flip: usize) -> u64 {
        let t = &PLANES[flip];
        let b = |k: usize| t[self.vram[(at + k) & 0xFFFF] as usize];
        let mut v = b(0) | b(1) << 1;
        if bits > 2 { v |= b(16) << 2 | b(17) << 3; }
        if bits > 4 { v |= b(32) << 4 | b(33) << 5 | b(48) << 6 | b(49) << 7; }
        v
    }

    /// A background of modes 0 to 6. `z`: depths of low and high priority. With `hires`, `out` holds the odd dots and `even` the others.
    #[allow(clippy::too_many_arguments)]
    fn background(&self, n: usize, bits: usize, z: [u32; 2], first: usize, lo: usize, hi: usize, out: &mut Line, mut even: Option<&mut Line>) {
        let mode = self.mode();
        let hires = even.is_some();
        let (big, sc) = (self.raw[5] >> (4 + n) & 1 != 0, self.raw[7 + n] as usize);
        let (wide, tall) = (big || hires, big);
        let chars = ((self.raw[0x0B + n / 2] >> (n % 2 * 4)) as usize & 15) << 13;
        let mosaic = if self.raw[6] >> n & 1 != 0 { (self.raw[6] >> 4) as usize + 1 } else { 1 };
        let mut line = self.line as usize;
        if mosaic > 1 { line -= (line - (self.mosaic_from as usize).min(line)) % mosaic; }
        if hires && self.raw[0x33] & 1 != 0 { line = line * 2 + self.field as usize; }
        let direct = self.raw[0x30] & 1 != 0 && bits == 8;
        let base = (sc >> 2) << 11;
        let map = |tx: usize, ty: usize| {
            let a = base + ((ty & 31) * 32 + (tx & 31)) * 2 + if tx & 32 != 0 && sc & 1 != 0 { 0x800 } else { 0 } + if ty & 32 != 0 && sc & 2 != 0 { if sc & 1 != 0 { 0x1000 } else { 0x800 } } else { 0 };
            self.vram[a & 0xFFFF] as usize | (self.vram[(a & 0xFFFF) + 1] as usize) << 8
        };
        // Offsets for each column, read from the third background.
        let shifts = matches!(mode, 2 | 4 | 6);
        let column = |k: usize, vertical: usize| {
            let sc = self.raw[9] as usize;
            let (x, y) = ((self.hofs[2] as usize >> 3) + k, (self.vofs[2] as usize >> 3) + vertical);
            let a = ((sc >> 2) << 11) + ((y & 31) * 32 + (x & 31)) * 2 + if x & 32 != 0 && sc & 1 != 0 { 0x800 } else { 0 } + if y & 32 != 0 && sc & 2 != 0 { if sc & 1 != 0 { 0x1000 } else { 0x800 } } else { 0 };
            self.vram[a & 0xFFFF] as usize | (self.vram[(a & 0xFFFF) + 1] as usize) << 8
        };
        let step = if hires { 4 } else { 8 };
        let (hofs, vofs) = (self.hofs[n] as usize & 0x3FF, self.vofs[n] as usize & 0x3FF);
        // Screen column of the first character, counted from far on the left to stay positive.
        const FAR: usize = 1024;
        let mut x = lo + FAR;
        let end = hi + FAR;
        x -= (x + hofs) % step;
        let bytes = bits * 8;
        let layer = 1u32 << (16 + n);
        let depth = [z[0] << 24 | layer, z[1] << 24 | layer];
        let mut last = (usize::MAX, 0u64);
        while x < end {
            let (mut h, mut v) = (hofs + x, vofs);
            if shifts {
                // The first column of the console's picture is never moved.
                let k = (x + (hofs & 7)).wrapping_sub(FAR) as isize >> 3;
                if k > 0 {
                    let (k, valid) = (k as usize - 1, 0x2000 << n);
                    if mode == 4 {
                        let o = column(k, 0);
                        if o & valid != 0 { if o & 0x8000 != 0 { v = o & 0x3FF; } else { h = (o & 0x3F8) + x + (hofs & 7); } }
                    } else {
                        let (o, p) = (column(k, 0), column(k, 1));
                        if o & valid != 0 { h = (o & 0x3F8) + x + (hofs & 7); }
                        if p & valid != 0 { v = p & 0x3FF; }
                    }
                }
            }
            let y = line + v;
            let (tx, ty) = (h / step, y >> 3);
            let e = map(if wide { tx >> 1 } else { tx }, if tall { ty >> 1 } else { ty });
            let (fx, fy) = (e >> 14 & 1, e >> 15 & 1);
            let mut c = e & 0x3FF;
            if wide && (tx ^ fx) & 1 != 0 { c += 1; }
            if tall && (ty ^ fy) & 1 != 0 { c += 16; }
            let at = (chars + (c & 0x3FF) * bytes + (if fy != 0 { 7 - (y & 7) } else { y & 7 }) * 2) & 0xFFFF;
            if last.0 != at << 1 | fx { last = (at << 1 | fx, self.row(at, bits, fx)); }
            let mut dots = last.1;
            if dots != 0 {
                let d = depth[e >> 13 & 1];
                let pal = if bits == 8 { 0 } else { first + ((e >> 10 & 7) << bits) };
                let color = |c: usize| if direct { (c << 2 & 0x1C | (e >> 9 & 2) | (c << 4 & 0x380) | (e >> 5 & 0x40) | (c << 7 & 0x6000) | (e & 0x1000)) as u32 } else { self.cg[(pal + c) & 255] as u32 };
                let to = x as isize - FAR as isize;
                for k in 0..8 {
                    let c = (dots & 255) as usize;
                    dots >>= 8;
                    if c == 0 { continue; }
                    let p = to + if hires { k >> 1 } else { k };
                    if p < lo as isize || p >= hi as isize { continue; }
                    match &mut even { Some(e) if k & 1 == 0 => e[p as usize] = d | color(c), _ => out[p as usize] = d | color(c) }
                }
            }
            x += step;
        }
        if mosaic > 1 { for l in [Some(&mut *out), even].into_iter().flatten() { blocks(l, lo, hi, mosaic); } }
    }

    /// How many times finer mode 7 is drawn on this line.
    fn finer(&self, look: Look) -> usize {
        if self.mode() == 7 && (self.raw[0x2C] | self.raw[0x2D]) & 3 != 0 && self.raw[0] & 0x80 == 0 && self.raw[0] & 15 != 0 { (look.fine as usize).clamp(1, FINE) } else { 1 }
    }
    /// Mode 7 on this line: where it starts, its step, and that it is there.
    fn aim(&self) -> [i32; 5] {
        let mosaic = if self.raw[6] & 1 != 0 { (self.raw[6] >> 4) as usize + 1 } else { 1 };
        let mut line = self.line as i32;
        if mosaic > 1 { line -= (line - self.mosaic_from as i32).max(0) % mosaic as i32; }
        if self.raw[0x1A] & 2 != 0 { line = 255 - line; }
        let [a, b, c, d] = self.m7.map(|v| v as i32);
        let (cx, cy, h, v) = (sign13(self.m7_x), sign13(self.m7_y), sign13(self.m7_h), sign13(self.m7_v));
        let clip = |n: i32| if n & 0x2000 != 0 { n | !1023 } else { n & 1023 };
        let (dx, dy) = (clip(h - cx), clip(v - cy));
        [(a * dx & !63) + (b * dy & !63) + (b * line & !63) + (cx << 8), (c * dx & !63) + (d * dy & !63) + (d * line & !63) + (cy << 8), a, c, 1]
    }
    /// Mode 7, `fine` dots for each console dot, `sub` rows out of `fine` between the previous line and this one.
    #[allow(clippy::too_many_arguments)]
    fn plane(&mut self, lo: usize, hi: usize, fine: usize, sub: usize, z: [u32; 2], out: &mut [u32], second: Option<&mut [u32]>) {
        let sel = self.raw[0x1A];
        let mosaic = if self.raw[6] & 1 != 0 { (self.raw[6] >> 4) as usize + 1 } else { 1 };
        let now = self.aim();
        let mut p = now;
        if fine > 1 {
            // Rows between two lines: halfway values, unless something jumped.
            let was = self.last7;
            let near = was[4] != 0 && (0..2).all(|k| (now[k] - was[k]).abs() < 0x4000) && (2..4).all(|k| (now[k] - was[k]).abs() < 0x80 + now[k].abs() / 4);
            if near { for k in 0..4 { p[k] = was[k] + (now[k] - was[k]) * (sub as i32 + 1) / fine as i32; } }
            if sub + 1 == fine { self.last7 = now; }
        }
        let shift = 8 + fine.trailing_zeros();
        let f = fine as i32;
        let (mut px, mut py, mut ex, mut ey) = (p[0] * f, p[1] * f, p[2], p[3]);
        if sel & 1 != 0 { px += ex * (256 * f - 1); py += ey * (256 * f - 1); (ex, ey) = (-ex, -ey); }
        let start = lo as i32 * f;
        px = px.wrapping_add(ex.wrapping_mul(start)); py = py.wrapping_add(ey.wrapping_mul(start));
        let direct = self.raw[0x30] & 1 != 0;
        let mut second = second;
        let (d1, d2) = (z[0] << 24 | 1 << 16, [2 << 24 | 2 << 16, z[1] << 24 | 2 << 16]);
        for o in lo * fine..hi * fine {
            let (x, y) = ((px >> shift) as u32, (py >> shift) as u32);
            px = px.wrapping_add(ex); py = py.wrapping_add(ey);
            let tile = if (x | y) & !1023 == 0 || sel < 0x80 { self.vram[(((y >> 3 & 127) * 128 + (x >> 3 & 127)) * 2) as usize & 0x7FFF] as u32 } else if sel >= 0xC0 { 0 } else { continue };
            let c = self.vram[((tile * 64 + (y & 7) * 8 + (x & 7)) * 2 + 1) as usize & 0xFFFF] as usize;
            if c != 0 { out[o] = d1 | if direct { (c << 2 & 0x1C | c << 4 & 0x380 | c << 7 & 0x6000) as u32 } else { self.cg[c] as u32 }; }
            if let Some(s) = &mut second { if c & 127 != 0 { s[o] = d2[c >> 7] | self.cg[c & 127] as u32; } }
        }
        if mosaic > 1 && fine == 1 { blocks(out, lo, hi, mosaic); }
    }

    fn sprites(&mut self, lo: usize, hi: usize, look: Look, out: &mut Line) {
        let sel = self.raw[1];
        let sizes = SIZES[sel as usize >> 5];
        let first = if self.raw[3] & 0x80 != 0 { (self.raw[2] as usize | (self.raw[3] as usize & 1) << 8) >> 1 & 127 } else { 0 };
        let mut near = [(0usize, 0i32, 0i32, 0i32); 128];
        let mut n = 0;
        let (most, widest) = if look.no_limit { (128, 1024) } else { (32, 34) };
        for k in 0..128 {
            let i = (first + k) & 127;
            let more = self.oam[512 + i / 4] >> (i % 4 * 2);
            let (w, h) = sizes[(more >> 1 & 1) as usize];
            let mut row = (self.line as i32 - 1 - self.oam[i * 4 + 1] as i32) & 255;
            if self.raw[0x33] & 2 != 0 { row = row * 2 + self.field as i32; }
            if row >= h { continue; }
            let x = self.oam[i * 4] as i32 | (more as i32 & 1) << 8;
            let x = if x >= 256 { x - 512 } else { x };
            if x + w <= 0 && x != -256 { continue; }
            if n == most { self.over |= 0x40; break; }
            near[n] = (i, x, w, if self.oam[i * 4 + 3] & 0x80 != 0 { if w == h { h - 1 - row } else { (w - 1 - (row & (w - 1))) + (row & w) } } else { row });
            n += 1;
        }
        let base = (sel as usize & 7) << 14;
        let gap = ((sel as usize >> 3 & 3) + 1) << 13;
        let mut tiles = 0;
        // The first ones are drawn last, over the others.
        for &(i, x, w, row) in near[..n].iter().rev() {
            let (c, a) = (self.oam[i * 4 + 2] as usize, self.oam[i * 4 + 3] as usize);
            let chars = base + if a & 1 != 0 { gap } else { 0 };
            let (flip, pal) = (a >> 6 & 1, 128 + (a >> 1 & 7) * 16);
            let d = SPRITE_Z[a >> 4 & 3] << 24 | if pal >= 192 { 0x10 << 16 } else { 0 };
            for k in 0..w / 8 {
                let sx = x + k * 8;
                if sx <= -8 || sx >= 256 { continue; }
                tiles += 1;
                if tiles > widest { self.over |= 0x80; return; }
                let col = if flip != 0 { w / 8 - 1 - k } else { k } as usize;
                let t = (c & 0xF0).wrapping_add(row as usize / 8 * 16) & 0xF0 | (c + col) & 15;
                let mut dots = self.row((chars + t * 32 + (row as usize & 7) * 2) & 0xFFFF, 4, flip);
                let mut p = sx;
                while dots != 0 {
                    let c = (dots & 255) as usize;
                    if c != 0 && p >= lo as i32 && p < hi as i32 { out[p as usize] = d | self.cg[pal + c] as u32; }
                    dots >>= 8;
                    p += 1;
                }
            }
        }
    }

    /// Nobody else may be drawing this line.
    unsafe fn draw(&mut self, from: usize, to: usize, s: Canvas) {
        let y = self.line as usize - 1;
        if y >= H { return; }
        const ROW: usize = FINE * W * FINE;
        let (dots, scale) = unsafe { (std::slice::from_raw_parts_mut(s.dots.add(y * ROW), ROW), &mut *s.scale.add(y)) };
        let (lo, hi) = (from, to.min(W));
        if lo >= hi { return; }
        let whole = lo == 0 && hi == W;
        if lo == 0 { *scale = (1, 1); }
        let light = self.raw[0] as u32 & 15;
        if self.raw[0] & 0x80 != 0 || light == 0 { dots[lo..hi].fill(0); return; }
        let mode = self.mode();
        let mut l = [[0u32; W]; 5];
        let (tm, ts) = (self.raw[0x2C], self.raw[0x2D]);
        let shown = tm | ts;
        let hires = matches!(mode, 5 | 6);
        // Dots of the sub screen of modes 5 and 6 fall between those of the main one.
        let mut half = if hires { Some([[0u32; W]; 2]) } else { None };
        if mode != 7 {
            let shown = shown & [15, 7, 3, 3, 3, 3, 1, 0][mode as usize];
            let list: &[(usize, usize, [u32; 2])] = match mode {
                0 => &[(0, 2, [8, 11]), (1, 2, [7, 10]), (2, 2, [2, 5]), (3, 2, [1, 4])],
                1 if self.raw[5] & 8 != 0 => &[(0, 4, [8, 11]), (1, 4, [7, 10]), (2, 2, [2, 13])],
                1 => &[(0, 4, [8, 11]), (1, 4, [7, 10]), (2, 2, [2, 5])],
                2 => &[(0, 4, [5, 11]), (1, 4, [2, 8])], 3 => &[(0, 8, [5, 11]), (1, 4, [2, 8])], 4 => &[(0, 8, [5, 11]), (1, 2, [2, 8])],
                5 => &[(0, 4, [5, 11]), (1, 2, [2, 8])], _ => &[(0, 4, [5, 11])],
            };
            for &(n, bits, z) in list {
                if shown >> n & 1 != 0 { self.background(n, bits, z, if mode == 0 { n * 32 } else { 0 }, lo, hi, &mut l[n], half.as_mut().map(|h| &mut h[n])); }
            }
        }
        if shown & 0x10 != 0 {
            self.sprites(lo, hi, s.look, &mut l[4]);
        }
        // Hidden parts, for each layer and for the colour window.
        static NONE: [Line; 6] = [[0; W]; 6];
        let mut own;
        let windowed = self.raw[0x2E] | self.raw[0x2F];
        let select = self.raw[0x30];
        let math = self.raw[0x31] as u32;
        let colored = select & 0xF0 != 0;
        let masks = if colored || windowed & shown != 0 {
            own = NONE;
            for n in 0..5 { if windowed & shown & 1 << n != 0 { self.window(n, &mut own[n]); } }
            if colored { self.window(5, &mut own[5]); }
            &own
        } else { &NONE };

        let fine = if whole { (s.look.fine as usize).clamp(1, FINE) } else { 1 };
        if mode == 7 {
            let ext = self.raw[0x33] & 0x40 != 0;
            // Mode 7 alone gets more dots: the other layers have none to give.
            let (n, fine) = if shown & 3 != 0 { (fine, fine) } else { (1, 1) };
            *scale = (fine as u8, n as u8);
            // Every layer on as many dots as the picture gets: what does not change from row to row is stretched once.
            let mut big = [[0u32; W * FINE]; 5];
            let mut hidden = [[0u32; W * FINE]; 6];
            let (a, b) = (lo * fine, hi * fine);
            if shown & 0x10 != 0 { stretch(&l[4][lo..hi], fine, &mut big[4][a..b]); }
            for n in [0, 1, 4] { if windowed & shown & 1 << n != 0 { stretch(&masks[n][lo..hi], fine, &mut hidden[n][a..b]); } }
            if colored { stretch(&masks[5][lo..hi], fine, &mut hidden[5][a..b]); }
            for sub in 0..n {
                let (b0, rest) = big.split_at_mut(1);
                if sub > 0 { b0[0][a..b].fill(0); if ext { rest[0][a..b].fill(0); } }
                if shown & 3 != 0 { self.plane(lo, hi, fine, sub, [5, 8], &mut b0[0], if ext { Some(&mut rest[0]) } else { None }); }
                let (mut main, mut under) = ([0u32; W * FINE], [0u32; W * FINE]);
                self.stack(&big, &hidden, a, b, tm, self.raw[0x2E], BACK | self.cg[0] as u32, &mut main);
                if select & 2 != 0 { self.stack(&big, &hidden, a, b, ts, self.raw[0x2F], 0, &mut under); }
                self.color(&mut main, &under, &hidden[5], a, b, select, math, s.look.soft);
                shade(&main[a..b], light, &mut dots[sub * W * FINE + a..], 1);
            }
            return;
        }
        let (mut main, mut under) = ([0u32; W], [0u32; W]);
        self.stack(&l, masks, lo, hi, tm, self.raw[0x2E], BACK | self.cg[0] as u32, &mut main);
        // Pseudo high resolution: main and sub screens side by side.
        let double = hires || self.raw[0x33] & 8 != 0;
        if double || select & 2 != 0 {
            if let Some(h) = half { l[0] = h[0]; l[1] = h[1]; }
            self.stack(&l, masks, lo, hi, ts, self.raw[0x2F], if double { self.cg[0] as u32 } else { 0 }, &mut under);
        }
        self.color(&mut main, &under, &masks[5], lo, hi, select, math, s.look.soft);
        if !double { shade(&main[lo..hi], light, &mut dots[lo..], 1); return; }
        if !whole {
            let mut a = [0; W];
            shade(&under[lo..hi], light, &mut a, 1);
            shade(&main[lo..hi], light, &mut dots[lo..], 1);
            for (o, a) in dots[lo..hi].iter_mut().zip(a) { *o = (*o & 0xFEFEFE) / 2 + (a & 0xFEFEFE) / 2; }
            return;
        }
        // Interlaced: each field fills one row out of two.
        let laced = self.raw[0x33] & 1 != 0 && hires;
        *scale = (2, 1 + laced as u8);
        let at = if laced { self.field as usize * W * FINE } else { 0 };
        shade(&under[lo..hi], light, &mut dots[at + lo * 2..], 2);
        shade(&main[lo..hi], light, &mut dots[at + lo * 2 + 1..], 2);
    }

    /// The nearest dot of the layers of one screen.
    #[allow(clippy::too_many_arguments)]
    fn stack<const N: usize>(&self, l: &[[u32; N]; 5], masks: &[[u32; N]; 6], lo: usize, hi: usize, on: u8, windowed: u8, back: u32, out: &mut [u32; N]) {
        let out = &mut out[lo..hi];
        out.fill(back);
        for n in 0..5 {
            if on >> n & 1 == 0 { continue; }
            if windowed >> n & 1 != 0 { over_masked(out, &l[n][lo..hi], &masks[n][lo..hi]); } else { over(out, &l[n][lo..hi]); }
        }
    }

    /// Colour addition and subtraction, without a branch inside the loop.
    #[allow(clippy::too_many_arguments)]
    fn color(&self, main: &mut [u32], under: &[u32], window: &[u32], lo: usize, hi: usize, select: u8, math: u32, soft: bool) {
        if math & 0x3F == 0 && select >> 6 == 0 { return; }
        mix(&mut main[lo..hi], &under[lo..hi], &window[lo..hi], select, math, self.fixed as u32, soft);
    }
}

wide! { fn over(out: &mut [u32], l: &[u32]) { for (o, &c) in out.iter_mut().zip(l) { *o = (*o).max(c); } } }
wide! { fn over_masked(out: &mut [u32], l: &[u32], mask: &[u32]) { for ((o, &c), &m) in out.iter_mut().zip(l).zip(mask) { *o = (*o).max(c & !m); } } }
wide! { fn mix(main: &mut [u32], under: &[u32], window: &[u32], select: u8, math: u32, fixed: u32, soft: bool) {
        // Outside the window, then inside. Black: never, outside, inside, always. No addition: the same.
        let region = |k: u8| (0u32.wrapping_sub((k & 1) as u32), 0u32.wrapping_sub((k >> 1 & 1) as u32));
        let (black, still) = (region(select >> 6), region(select >> 4));
        let (use_sub, sub, half) = (0u32.wrapping_sub((select >> 1 & 1) as u32), 0u32.wrapping_sub(math >> 7), 0u32.wrapping_sub(math >> 6 & 1));
        let layers = (math & 0x3F) << 16;
        // The lowest bit of each colour, dropped by a half.
        let low = if soft { 0x0020_0401 } else { 0 };
        for ((m, &u), &w) in main.iter_mut().zip(under).zip(window) {
            // `w` is all ones inside the window.
            let dark = w & black.1 | !w & black.0;
            let no = w & still.1 | !w & still.0;
            let seen = 0u32.wrapping_sub((u != 0) as u32) & use_sub;
            let b = spread(u & seen | fixed & !seen);
            let a = spread(*m & !dark);
            let halve = half & !dark & (seen | !use_sub);
            let sum = a + b;
            let over = sum & CARRY;
            let full = (sum | (over - (over >> 5))) & FIELDS;
            let sum_was = sum;
            let sum = (sum >> 1 & FIELDS) & halve | full & !halve;
            let diff = (a | CARRY) - b;
            let kept = diff & CARRY;
            let diff = diff & (kept - (kept >> 5));
            let lost = (sum_was & !sub | diff & sub) & low & halve;
            let diff = (diff >> 1 & FIELDS) & halve | diff & !halve;
            let r = diff & sub | sum & !sub;
            let on = 0u32.wrapping_sub((*m & layers != 0) as u32) & !no;
            let r = r & on | a & !on;
            let lost = lost & on;
            *m = r & 0x7C1F | r >> 16 & 0x3E0 | lost << 28 & 1 << 28 | lost << 19 & 1 << 29 | lost << 9 & 1 << 30;
        }
    }
}

fn blocks(l: &mut [u32], lo: usize, hi: usize, size: usize) {
    // Blocks are counted from the first column.
    for x in lo..hi { let back = x % size; if x >= lo + back { l[x] = l[x - back]; } }
}

/// Each dot `n` times.
fn stretch(from: &[u32], n: usize, to: &mut [u32]) { if n == 1 { to.copy_from_slice(from); } else { for (o, &c) in to.chunks_exact_mut(n).zip(from) { o.fill(c); } } }

wide! {
/// Final colours, on 8 bits, with the halves that `mix` kept; one every `step` dots.
fn shade(from: &[u32], light: u32, to: &mut [u32], step: usize) {
    let k = if light == 15 { 256 } else { light * 256 / 15 };
    let one = |c: u32| {
        let more = c >> 10 & 1 << 18 | c >> 20 & 1 << 10 | c >> 27 & 1 << 2;
        let c = (c & 31) << 19 | (c & 0x3E0) << 6 | (c >> 7 & 0xF8);
        let c = (c | c >> 5 & 0x070707) + more;
        (c & 0xFF00FF) * k >> 8 & 0xFF00FF | (c & 0xFF00) * k >> 8 & 0xFF00
    };
    if step == 1 { for (o, &c) in to.iter_mut().zip(from) { *o = one(c); } } else { for (o, &c) in to.iter_mut().step_by(step).zip(from) { *o = one(c); } }
} }

#[test]
fn colors_add_and_subtract() {
    let mut p = Ppu::new();
    let run = |p: &Ppu, a: u32, b: u32, select, math| { let (mut m, mut u) = ([0; W], [0; W]); m[60] = 1 << 24 | 1 << 16 | a; u[60] = if b == 0 { 0 } else { 1 << 24 | b }; p.color(&mut m, &u, &[0; W], 60, 61, select, math, false); m[60] };
    assert_eq!(run(&p, 0x7FFF, 0x0421, 2, 1), 0x7FFF);
    assert_eq!(run(&p, 0x0842, 0x0421, 2, 1), 0x0C63);
    assert_eq!(run(&p, 0x0842, 0x0842, 2, 0x41), 0x0842);
    assert_eq!(run(&p, 0x0842, 0x7FFF, 2, 0x81), 0);
    // Without a sub dot the fixed colour is added, and never halved.
    p.fixed = 0x0001;
    assert_eq!(run(&p, 0x0842, 0, 2, 0x41), 0x0843);
    // Halves: 1 + 2, for red and blue, then their difference; shown between two colours of the console.
    let soft = |a: u32, b: u32, math| { let (mut m, mut u, mut o) = ([0; W], [0; W], [0; 1]); (m[60], u[60]) = (1 << 24 | 1 << 16 | a, 1 << 24 | b); p.color(&mut m, &u, &[0; W], 60, 61, 2, math, true); shade(&m[60..61], 15, &mut o, 1); o[0] };
    assert_eq!((soft(0x0401, 0x0802, 0x41), soft(0x0060, 0x0020, 0x41), soft(0x0062, 0x0021, 0xC1), soft(0x7FFF, 0x7FFF, 0x41)), (0x0C000C, 0x001000, 0x040800, 0xFFFFFF));
    // Always black, then without addition.
    assert_eq!((run(&p, 0x7FFF, 0x0421, 0xC2, 1), run(&p, 0x1234, 0x0421, 0x32, 1)), (0x0421, 0x1234));
}

#[test]
fn others_draw_the_same() {
    // The same random writes and reads, drawn on the spot then by the other cores.
    let run = |help: bool, look: Look| {
        let (mut p, mut s, mut n) = (Ppu::new(), Screen::new(), 1u32);
        (s.help, s.look) = (help, look);
        let mut any = || { n ^= n << 13; n ^= n >> 17; n ^= n << 5; n };
        for b in p.vram.iter_mut() { *b = any() as u8; }
        for c in p.cg.iter_mut() { *c = any() as u16 & 0x7FFF; }
        let mut read = vec![];
        for _ in 0..24 {
            p.new_frame(&mut s);
            for (r, v) in [(0, 15), (5, any() as u8), (0x1A, any() as u8), (0x2C, 31), (0x2D, any() as u8)] { p.write_on(r, v, &mut s); }
            for line in 0..225 {
                (p.line, p.done) = (line, 0);
                for _ in 0..any() % 4 {
                    let (r, v) = (any() as u8 % 0x34, any() as u8);
                    p.touch((any() % 300) as i32, &mut s);
                    // Rarely dark, nor all at once: a picture must remain.
                    if r > 0 { p.write_on(r, v, &mut s); }
                    if v < 40 { read.push(p.read_on(0x34 + v % 12, 0, &mut s)); }
                }
                if line > 0 { p.finish_line(&mut s); }
            }
            p.line = 0;
            p.settle(&mut s);
            p.vblank();
            read.push(p.over);
        }
        (s.dots.clone(), s.scale, read, p.last7)
    };
    for look in [Look { fine: 1, no_limit: false, soft: false }, Look { fine: 4, no_limit: true, soft: true }] {
        let (a, b) = (run(false, look), run(true, look));
        assert!(a.0.iter().filter(|&&d| d != 0).count() > 10_000);
        assert!(a == b);
    }
}
