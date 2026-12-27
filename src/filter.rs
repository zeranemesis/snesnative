//! From the dots of the console to the picture in the window: sharp dots, smooth edges (xBR), a tube television, flat or bent, or liquid crystals.

use crate::{lang::tr, ppu::wide};
use std::sync::{mpsc, OnceLock};

pub fn names() -> [&'static str; 5] { [tr("Pixels nets", "Sharp pixels"), tr("Lissé (xBR)", "Smooth (xBR)"), tr("Télé cathodique", "Tube TV"), tr("Télé bombée", "Bent tube TV"), tr("Écran LCD", "LCD screen")] }
/// How much xBR smooths, out of 256: small letters suffer from too much.
pub fn forces() -> [(&'static str, u32); 3] { [(tr("Léger", "Light"), 96), (tr("Moyen", "Medium"), 176), (tr("Fort", "Strong"), 256)] }
pub const SMOOTH: u8 = 1;
pub const TUBE: u8 = 2;
pub const BENT: u8 = 3;
pub const GRID: u8 = 4;

/// A picture whose lines may hold more dots than their width: line `y` starts at `y * stride`, `scale` gives its dots
/// for each column and its rows, `sub` apart.
pub struct Source<'a> { pub dots: &'a [u32], pub stride: usize, pub sub: usize, pub w: usize, pub h: usize, pub scale: &'a [(u8, u8)] }
impl Source<'_> {
    fn row(&self, y: usize, sub: usize) -> &[u32] { let a = self.scale[y].0 as usize; &self.dots[y * self.stride + sub * self.sub..][..self.w * a] }
    /// The dot at a place counted in 256ths.
    fn at(&self, x: usize, y: usize) -> u32 { let y = (y >> 8).min(self.h - 1); let a = self.scale[y].0 as usize; self.row(y, 0)[(x * a >> 8).min(self.w * a - 1)] }
    /// The same picture much smaller, or at most as large: the mean of four dots for each.
    pub fn small(&self, x: usize, y: usize, w: usize, h: usize) -> u32 {
        let (px, py) = (|k: usize| (4 * x + k) * self.w * 64 / w, |k: usize| (4 * y + k) * self.h * 64 / h);
        let two = |a: u32, b: u32| ((a ^ b) & 0xFEFEFE) / 2 + (a & b);
        two(two(self.at(px(1), py(1)), self.at(px(3), py(1))), two(self.at(px(1), py(3)), self.at(px(3), py(3))))
    }
}

/// `n` 256ths of `b` in `a`.
#[inline(always)]
pub const fn blend(a: u32, b: u32, n: u32) -> u32 {
    let (m, k) = (0xFF00FF, 256 - n);
    ((a & m) * k + (b & m) * n >> 8) & m | ((a >> 8 & m) * k + (b >> 8 & m) * n) & !m & 0xFFFFFF
}

/// A part of the work for a thread that waits for it.
pub type Job = Box<dyn FnOnce() + Send>;
/// Threads that last as long as the program: up to four pairs of hands with the caller.
pub fn helpers() -> &'static [mpsc::Sender<Job>] {
    static ALL: OnceLock<Vec<mpsc::Sender<Job>>> = OnceLock::new();
    ALL.get_or_init(|| (1..std::thread::available_parallelism().map_or(1, |n| n.get()).clamp(1, 4)).map(|_| {
        let (to, jobs) = mpsc::channel::<Job>();
        std::thread::spawn(move || for f in jobs { f(); });
        to
    }).collect())
}
/// Works on several lines at once: `f` gets a part of `out`, with the number of its first piece, `size` long.
pub fn share(out: &mut [u32], size: usize, f: impl Fn(usize, &mut [u32]) + Sync) {
    let part = (out.len() / size).div_ceil(helpers().len() + 1).max(1);
    let (done, end) = mpsc::channel();
    let mut parts = out.chunks_mut(part * size).enumerate();
    let first = parts.next();
    let mut sent = 0;
    for ((k, p), h) in parts.zip(helpers()) {
        let (f, done) = (&f, done.clone());
        let job: Box<dyn FnOnce() + Send + '_> = Box::new(move || { f(k * part, p); let _ = done.send(()); });
        // Sound: every job is waited for below, before what it borrows goes away; a panic ends the program (panic = abort).
        let job = unsafe { std::mem::transmute::<Box<dyn FnOnce() + Send + '_>, Job>(job) };
        h.send(job).expect("fil");
        sent += 1;
    }
    if let Some((_, p)) = first { f(0, p); }
    for _ in 0..sent { end.recv().expect("fil"); }
}

const PAD: usize = 2;
pub struct Filter {
    /// See `forces`.
    pub force: u32,
    /// Dots of a whole size: then made as large as the screen asks, however large.
    pub whole: bool,
    /// One dot for each column, with two more on each side; then whether each line changed.
    from: Vec<u32>, new: Vec<u32>, changed: Vec<bool>, scale: Vec<(u8, u8)>,
    /// The picture before it is fitted to the window, then after, and what they were made for.
    big: Vec<u32>, out: Vec<u32>, made: [usize; 7],
    /// Light that spreads inside the glass, one for each dot, and room to compute it.
    halo: Vec<u32>, sums: [Vec<u64>; 2],
    /// The last picture is seen through a bent glass.
    bent: bool,
}
impl Default for Filter { fn default() -> Filter { Filter { force: 256, whole: false, from: vec![], new: vec![], changed: vec![], scale: vec![], big: vec![], out: vec![], made: [0; 7], halo: vec![], sums: Default::default(), bent: false } } }

impl Filter {
    /// Something was drawn over the last picture: the next one is made whole.
    pub fn again(&mut self) { self.made = [0; 7]; }
    /// The picture alone for the graphics card, and its size: every line has as many dots as the finest one. None when the processor does better,
    /// for xBR beside finer lines. A tube shows one beam for each line of the console: its rows are mixed. `high`: lines of the window.
    pub fn plain(&mut self, kind: u8, s: &Source, high: usize) -> Option<(&[u32], (usize, usize))> {
        let (lines, tubed) = (&s.scale[..s.h], kind == TUBE || kind == BENT);
        let (a, b) = lines.iter().fold((1, 1), |m, l| (m.0.max(l.0 as usize), m.1.max(l.1 as usize)));
        if kind == SMOOTH && (a, b) != (1, 1) { return None; }
        self.made = [0; 7];
        // Too small for lines to be seen: the card draws it sharp, and flat.
        self.bent = kind == BENT && high >= 2 * s.h;
        self.new.clear();
        for (y, &(la, lb)) in lines.iter().enumerate() {
            let (la, lb) = (la as usize, lb as usize);
            let again = a / la;
            let start = self.new.len();
            if tubed {
                self.new.extend(s.row(y, 0).iter().flat_map(|&c| std::iter::repeat_n(c, again)));
                // Their mean.
                for r in 1..lb { for (o, &c) in self.new[start..].chunks_exact_mut(again).zip(s.row(y, r)) { o.fill(blend(o[0], c, 256 / (r as u32 + 1))); } }
            } else { for r in 0..b {
                let row = s.row(y, r * lb / b);
                if again == 1 { self.new.extend_from_slice(row); } else { self.new.extend(row.iter().flat_map(|&c| std::iter::repeat_n(c, again))); }
            } }
        }
        Some((&self.new, (s.w * a, if tubed { s.h } else { s.h * b })))
    }
    /// The picture at the size of the window, `to`, or as large as 1440 lines unless `whole`: its width, height, and dots.
    pub fn apply(&mut self, kind: u8, s: &Source, to: (usize, usize)) -> (usize, usize, &mut [u32]) {
        let (tw, th) = if to.1 > 1440 && !self.whole { (to.0 * 1440 / to.1, 1440) } else { (to.0.max(1), to.1.max(1)) };
        // Too small for lines to be seen.
        let tubed = |k: u8| k == TUBE || k == BENT;
        let kind = if tubed(kind) && th < 2 * s.h || kind == GRID && th < 3 * s.h { 0 } else { kind };
        let fine = |y: usize| s.scale[y] != (1, 1);
        let k = if kind == SMOOTH { 4 } else { (0..s.h).map(|y| s.scale[y].0.max(s.scale[y].1)).max().unwrap_or(1) as usize };
        let wide = s.w + 2 * PAD;
        self.new.clear();
        for y in 0..s.h + 2 * PAD {
            let y = y.saturating_sub(PAD).min(s.h - 1);
            let (row, a) = (s.row(y, 0), s.scale[y].0 as usize);
            self.new.extend([row[0]; PAD]);
            if a == 1 { self.new.extend_from_slice(row); } else { self.new.extend(row.iter().step_by(a)); }
            self.new.extend([row[row.len() - 1]; PAD]);
        }
        let made = [kind as usize, s.w, s.h, k, tw, th, self.force as usize];
        let force = self.force;
        // shortcut: the grid is laid over whole pictures, to be laid line by line if it ever costs too much.
        let all = self.made != made || kind == GRID;
        self.made = made;
        self.bent = kind == BENT;
        self.changed.clear();
        for y in 0..s.h { let near = y * wide..(y + 2 * PAD + 1) * wide; self.changed.push(all || fine(y) || self.scale[y] != s.scale[y] || self.from[near.clone()] != self.new[near]); }
        self.scale = s.scale.to_vec();
        std::mem::swap(&mut self.from, &mut self.new);
        if all { self.big.clear(); self.big.resize(s.w * k * s.h * k, 0); self.out.clear(); self.out.resize(tw * th, 0); }
        let (changed, from) = (&self.changed, &self.from);
        if changed.contains(&true) {
            share(&mut self.big, s.w * k * k, |first, part| for (y, out) in part.chunks_exact_mut(s.w * k * k).enumerate() {
                let y = first + y;
                if !changed[y] { continue; }
                if kind == SMOOTH && !fine(y) { smooth(&from[y * wide..(y + 2 * PAD + 1) * wide], wide, force, out); continue; }
                let (a, b) = (s.scale[y].0 as usize, s.scale[y].1 as usize);
                for (r, line) in out.chunks_exact_mut(s.w * k).enumerate() {
                    let row = s.row(y, r * b / k);
                    if a == k { line.copy_from_slice(row); } else { for (o, &c) in line.chunks_exact_mut(k / a).zip(row) { o.fill(c); } }
                }
            });
            if tubed(kind) {
                spread(from, (s.w, s.h), &mut self.sums, &mut self.halo);
                tube(&self.big, (s.w, s.h), k, &self.halo, changed, kind == BENT, (tw, th), &mut self.out);
            } else { fit(&self.big, (s.w * k, s.h * k), s.h, changed, (tw, th), &mut self.out); }
            if kind == GRID { grid(&mut self.out, (tw, th), (s.w, s.h)); }
        }
        (tw, th, &mut self.out)
    }
    /// What the last picture shows at a place, both from -1 to 1.
    pub fn under(&self, x: f32, y: f32) -> (f32, f32) { if self.bent { bend(x, y) } else { (x, y) } }
}

/// Stretches without steps: Windows would drop or double some lines. Large dots stay sharp, only their edges are mixed.
fn fit(from: &[u32], (w, h): (usize, usize), lines: usize, changed: &[bool], (tw, th): (usize, usize), out: &mut [u32]) {
    // Where dot `t` of `n` falls among `size`, and how far towards the next one (256ths).
    let place = |t: usize, n: usize, size: usize| {
        let p = ((2 * t + 1) * size * 128 / n).saturating_sub(128);
        let k = ((p as i32 & 255) - 128) * (n * 256 / size).max(256) as i32 / 256 + 128;
        (p >> 8, k.clamp(0, 256) as u32)
    };
    let columns: Vec<_> = (0..tw).map(|x| { let (c, k) = place(x, tw, w); (c.min(w - 1), (c + 1).min(w - 1), k) }).collect();
    share(out, tw, |first, part| {
        // Rows of the picture already stretched sideways, and which ones they are.
        let mut rows = [vec![0; tw], vec![0; tw]];
        let mut are = [usize::MAX; 2];
        let mut last = None;
        for y in 0..part.len() / tw {
            let n = first + y;
            let (r, k) = place(n, th, h);
            let (r, k, next) = if k == 256 { ((r + 1).min(h - 1), 0, 0) } else { (r, k, (r + 1).min(h - 1)) };
            if !changed[r * lines / h] && (k == 0 || !changed[next * lines / h]) { last = None; continue; }
            // The middle of large dots: the same row again.
            if k == 0 && last == Some(r) { part.copy_within((y - 1) * tw..y * tw, y * tw); continue; }
            last = (k == 0).then_some(r);
            let mut row = |r: usize, spare: usize| -> usize {
                if let Some(i) = are.iter().position(|&a| a == r) { return i; }
                let i = if are[0] == spare { 1 } else { 0 };
                sideways(&from[r * w..][..w], &columns, &mut rows[i]);
                are[i] = r;
                i
            };
            let a = row(r, next);
            let b = if k != 0 { row(next, r) } else { a };
            let to = &mut part[y * tw..][..tw];
            if k == 0 { to.copy_from_slice(&rows[a]); } else { between(&rows[a], &rows[b], k, to); }
        }
    });
}
/// Thin dark lines between the dots, as on a screen of liquid crystals.
fn grid(out: &mut [u32], (tw, th): (usize, usize), (w, h): (usize, usize)) {
    // The last column and the last row of each dot.
    let last = |t: usize, n: usize, size: usize| (t + 1) * size / n != t * size / n;
    let columns: Vec<u32> = (0..tw).map(|x| if last(x, tw, w) { 176 } else { 256 }).collect();
    share(out, tw, |first, part| for (k, row) in part.chunks_exact_mut(tw).enumerate() {
        let dim = if last(first + k, th, h) { 176 } else { 256 };
        for (o, &c) in row.iter_mut().zip(&columns) { *o = blend(0, *o, c.min(dim)); }
    });
}
wide! { fn sideways(from: &[u32], columns: &[(usize, usize, u32)], to: &mut [u32]) { for (o, &(a, b, k)) in to.iter_mut().zip(columns) { *o = if k == 0 { from[a] } else { blend(from[a], from[b], k) }; } } }
wide! { fn between(a: &[u32], b: &[u32], k: u32, to: &mut [u32]) { for ((o, &a), &b) in to.iter_mut().zip(a).zip(b) { *o = blend(a, b, k); } } }

// ---- Tube television ----
/// The glass bends the picture: its corners go further out than the middle of its sides, which stay where they are.
#[inline(always)]
fn bend(x: f32, y: f32) -> (f32, f32) { (x * (1.0 + 0.03 * y * y), y * (1.0 + 0.045 * x * x)) }
/// Steps from the middle of a line to half way to the next one.
const STEPS: usize = 16;
/// Light of a colour `c`, by the distance to the middle of the line: `c * (k0 + c * k1 / 256) / 256`, behind the stripe
/// of its own colour, then behind the others; `k1` is 16 bits higher. The beam is wider when it is stronger, and the light lost between lines and
/// stripes is given back where there is room.
fn beam() -> &'static [[u32; 2]; STEPS] {
    static ALL: OnceLock<[[u32; 2]; STEPS]> = OnceLock::new();
    ALL.get_or_init(|| {
        let mut t = [[0; 2]; STEPS];
        for (k, t) in t.iter_mut().enumerate() { for own in 0..2 {
            // Two colours give the line that passes near all of them.
            let gain = |v: f32| {
                let light = (v / 255.0).powf(2.2);
                let size = 0.2 + 0.17 * light.sqrt();
                let at = |k: usize| { let d = (k as f32 + 0.5) / (2 * STEPS) as f32; let f = |d: f32| (-d * d / (2.0 * size * size)).exp(); f(d) + f(1.0 - d) };
                let stripe = 0.45 + 0.45 * light;
                // The halo comes on top.
                let mean = 1.3 * (0..STEPS).map(at).sum::<f32>() / STEPS as f32 * (1.0 + 2.0 * stripe) / 3.0;
                (at(k) / mean * if own == 0 { 1.0 } else { stripe }).powf(1.0 / 2.2) * 256.0
            };
            let (low, high) = (gain(80.0), gain(220.0));
            let k1 = ((high - low) * 256.0 / 140.0).max(0.0);
            t[own] = (high - k1 * 220.0 / 256.0).max(0.0) as u32 | (k1 as u32) << 16;
        } }
        t
    })
}
/// The mean of what surrounds each dot, up to six dots away, an eighth as bright. `from` has `PAD` more dots on each side.
fn spread(from: &[u32], (w, h): (usize, usize), [a, b]: &mut [Vec<u64>; 2], out: &mut Vec<u32>) {
    const R: usize = 3;
    // Colours 16 bits apart: room for 49 of them, then again once divided by 16.
    fn sums(from: &[u64], (w, h): (usize, usize), to: &mut Vec<u64>) {
        let mut column: Vec<u64> = (0..w).map(|x| (0..2 * R + 1).map(|y| from[y.saturating_sub(R) * w + x]).sum()).collect();
        to.clear();
        for y in 0..h {
            let mut sum: u64 = (0..2 * R + 1).map(|x| column[x.saturating_sub(R)]).sum();
            for x in 0..w { to.push(sum); sum = sum + column[(x + R + 1).min(w - 1)] - column[x.saturating_sub(R)]; }
            let (new, old) = (&from[(y + R + 1).min(h - 1) * w..][..w], &from[y.saturating_sub(R) * w..][..w]);
            for ((c, n), o) in column.iter_mut().zip(new).zip(old) { *c = *c + n - o; }
        }
    }
    a.clear();
    for y in 0..h { a.extend(from[(y + PAD) * (w + 2 * PAD) + PAD..][..w].iter().map(|&c| (c as u64 & 0xFF0000) << 16 | (c as u64 & 0xFF00) << 8 | c as u64 & 255)); }
    sums(a, (w, h), b);
    for v in b.iter_mut() { *v = *v >> 4 & 0x0FFF_0FFF_0FFF; }
    sums(b, (w, h), a);
    out.clear();
    out.extend(a.iter().map(|&v| { let c = |at: u32| ((v >> at & 0xFFFF) * 55 >> 16) as u32; c(32) << 16 | c(16) << 8 | c(0) }));
}
#[allow(clippy::too_many_arguments)]
fn tube(from: &[u32], (w, h): (usize, usize), k: usize, halo: &[u32], changed: &[bool], bent: bool, (tw, th): (usize, usize), out: &mut [u32]) {
    // `k` is 1, 2 or 4.
    let (bw, bh, light, small) = (w * k, h * k, beam(), k.trailing_zeros());
    let across: Vec<f32> = (0..tw).map(|x| (2 * x + 1) as f32 / tw as f32 - 1.0).collect();
    // Stripes: where the light of each colour passes, as it is placed in a dot.
    let stripes: Vec<u32> = (0..tw).map(|x| 0xFF0000 >> (x % 3 * 8)).collect();
    // In 256ths of a dot of `from`.
    let scale = |v: f32, n: usize| ((v + 1.0) * (n * 128) as f32) as i32;
    // The next dot, and how far towards it: sharper than a plain mean.
    let near = |p: i32, n: usize| { let p = p - 128; let c = p >> 8; (c.clamp(0, n as i32 - 1) as usize, (c + 1).clamp(0, n as i32 - 1) as usize, (((p & 255) - 128) * 3 / 2 + 128).clamp(0, 256) as u32) };
    let step = |v: usize| ((v & 255).abs_diff(128) / (128 / STEPS)).min(STEPS - 1);
    let columns: Vec<_> = across.iter().map(|&x| near(scale(x, bw), bw)).collect();
    share(out, tw, |first, part| {
        // For each dot: colour, halo, light by its line.
        let (mut color, mut glow, mut gain) = (vec![0; tw], vec![0; tw], [vec![0; tw], vec![0; tw]]);
        let mut rows = [vec![0; tw], vec![0; tw]];
        let mut are = [usize::MAX; 2];
        let (mut u, mut v) = (vec![0i32; tw], vec![0i32; tw]);
        let mut last = usize::MAX;
        // When the glass is bent: dots around each place, and how far between them.
        let room = || vec![0u32; if bent { tw } else { 0 }];
        let (mut dots, mut aims): ([_; 4], [_; 6]) = (std::array::from_fn(|_| room()), std::array::from_fn(|_| room()));
        for (y, row) in part.chunks_exact_mut(tw).enumerate() {
            let down = (2 * (first + y) + 1) as f32 / th as f32 - 1.0;
            // Lines seen on this row, with those that light them.
            let (one, two) = (scale(down, h) >> 8, if bent { scale(bend(1.0, down).1, h) >> 8 } else { scale(down, h) >> 8 });
            let reach = |v: i32| v.clamp(0, h as i32 - 1) as usize;
            if !changed[reach(one.min(two) - 7)..=reach(one.max(two) + 7)].contains(&true) { continue; }
            if !bent {
                let p = scale(down, bh);
                let (r, next, t) = near(p, bh);
                for (want, spare) in [(r, next), (next, r)] {
                    if are.contains(&want) { continue; }
                    let i = (are[0] == spare) as usize;
                    sideways(&from[want * bw..][..bw], &columns, &mut rows[i]);
                    are[i] = want;
                }
                let at = |r: usize| &rows[(are[0] != r) as usize];
                between(at(r), at(next), t, &mut color);
                let p = p as usize / k;
                if last != p >> 8 { last = p >> 8; let halo = &halo[last * w..][..w]; for (x, g) in glow.iter_mut().enumerate() { *g = halo[x * w / tw]; } }
                for (g, v) in gain.iter_mut().zip(light[step(p)]) { g.fill(v); }
                shine(&color, &glow, &gain, &stripes, row);
                continue;
            }
            places(&across, down, bw as f32 * 128.0, bh as f32 * 128.0, &mut u, &mut v);
            let (right, low) = ((bw * 256) as i32 - 1, (bh * 256) as i32 - 1);
            let [a, b, s, r, next, t] = &mut aims;
            aim(&u, bw as i32, a, b, s);
            aim(&v, bh as i32, r, next, t);
            for x in 0..tw {
                let (r, next) = (r[x] as usize * bw, next[x] as usize * bw);
                // Sound: `aim` stays below what it is given, and `from` holds `bw * bh` dots.
                unsafe { for (d, at) in dots.iter_mut().zip([r + a[x] as usize, r + b[x] as usize, next + a[x] as usize, next + b[x] as usize]) { *d.get_unchecked_mut(x) = *from.get_unchecked(at); } }
                let (u, v) = (u[x].clamp(0, right) as usize >> small, v[x].clamp(0, low) as usize >> small);
                glow[x] = halo[(v >> 8) * w + (u >> 8)];
                let l = light[step(v)];
                (gain[0][x], gain[1][x]) = (l[0], l[1]);
            }
            four(&dots, s, t, &mut color);
            shine(&color, &glow, &gain, &stripes, row);
            // Round corners, and a border without steps: only near the sides, unless the whole row is.
            let round = 6 * 256;
            let mut edge = |x: usize| {
                let (ex, ey) = (u[x].min(right - u[x]) / k as i32, v[x].min(low - v[x]) / k as i32);
                let e = if ex < round && ey < round { round - (((round - ex).pow(2) + (round - ey).pow(2)) as f32).sqrt() as i32 } else { ex.min(ey) };
                if e < 256 { row[x] = blend(0, row[x], e.max(0) as u32); }
                ex >= round && ey >= 256
            };
            // From each side to the first dot that is well inside.
            let from_left = (0..tw).find(|&x| edge(x)).unwrap_or(tw);
            for x in (from_left..tw).rev() { if edge(x) { break; } }
        }
    });
}
wide! { fn places(across: &[f32], down: f32, sx: f32, sy: f32, u: &mut [i32], v: &mut [i32]) {
    let n = across.len();
    let (u, v) = (&mut u[..n], &mut v[..n]);
    // Counted from far on the left to stay positive. Sound: a few times the size of a picture at most.
    const FAR: f32 = 65536.0;
    for x in 0..n { let (a, b) = bend(across[x], down); unsafe { u[x] = ((a + 1.0) * sx + FAR).to_int_unchecked::<i32>() - 65536; v[x] = ((b + 1.0) * sy + FAR).to_int_unchecked::<i32>() - 65536; } }
} }
// As `near`, for a whole row.
wide! { fn aim(p: &[i32], n: i32, a: &mut [u32], b: &mut [u32], k: &mut [u32]) {
    let len = p.len();
    let (a, b, k) = (&mut a[..len], &mut b[..len], &mut k[..len]);
    for x in 0..len {
        let p = p[x] - 128;
        a[x] = (p >> 8).max(0).min(n - 1) as u32;
        b[x] = ((p >> 8) + 1).max(0).min(n - 1) as u32;
        k[x] = (((p & 255) - 128) * 3 / 2 + 128).max(0).min(256) as u32;
    }
} }
wide! { fn four(d: &[Vec<u32>; 4], s: &[u32], t: &[u32], to: &mut [u32]) {
    let n = to.len();
    let ([a, b, c, d], s, t) = (d.each_ref().map(|v| &v[..n]), &s[..n], &t[..n]);
    for x in 0..n { to[x] = blend(blend(a[x], b[x], s[x]), blend(c[x], d[x], s[x]), t[x]); }
} }
// One colour of a dot, `at` bits up.
#[inline(always)]
fn lit(color: u32, glow: u32, own: u32, other: u32, stripe: u32, at: u32) -> u32 {
    let c = color >> at & 255;
    let k = if stripe >> at & 1 != 0 { own } else { other };
    ((c * ((k & 0xFFFF) + (c * (k >> 16) >> 8)) >> 8) + (glow >> at & 255)).min(255) << at
}
wide! { fn shine(color: &[u32], glow: &[u32], gain: &[Vec<u32>; 2], stripes: &[u32], to: &mut [u32]) {
    let n = to.len();
    let (color, glow, own, other, stripes) = (&color[..n], &glow[..n], &gain[0][..n], &gain[1][..n], &stripes[..n]);
    for x in 0..n {
        let (c, g, a, b, s) = (color[x], glow[x], own[x], other[x], stripes[x]);
        to[x] = lit(c, g, a, b, s, 16) | lit(c, g, a, b, s, 8) | lit(c, g, a, b, s, 0);
    }
} }

/// The corner studied is the bottom right one; the others come from quarter turns.
const fn turned(mut x: i32, mut y: i32, mut turns: usize) -> (i32, i32) {
    while turns > 0 { (x, y) = (-y, x); turns -= 1; }
    (x, y)
}
const PLACES: [[(usize, usize); 25]; 4] = {
    let (mut t, mut i) = ([[(0, 0); 25]; 4], 0);
    while i < 100 {
        let (x, y) = turned(i % 25 % 5 - 2, i % 25 / 5 - 2, i as usize / 25);
        t[i as usize / 25][i as usize % 25] = ((x + 2) as usize, (y + 2) as usize);
        i += 1;
    }
    t
};
const CELLS: [[usize; 16]; 4] = {
    let (mut t, mut i) = ([[0; 16]; 4], 0);
    while i < 64 {
        let (x, y) = turned(i % 16 % 4 * 2 - 3, i % 16 / 4 * 2 - 3, i as usize / 16);
        t[i as usize / 16][i as usize % 16] = ((y + 3) / 2 * 4 + (x + 3) / 2) as usize;
        i += 1;
    }
    t
};
/// How different two colours look.
#[inline(always)]
fn apart(a: u32, b: u32) -> u32 {
    if a == b { return 0; }
    let d = |at: u32| (a >> at & 255) as i32 - (b >> at & 255) as i32;
    let (r, g, b) = (d(16), d(8), d(0));
    (((299 * r + 587 * g + 114 * b).abs() * 48 + (-169 * r - 331 * g + 500 * b).abs() * 7 + (500 * r - 419 * g - 81 * b).abs() * 6) / 1000) as u32
}
/// One line, four times larger, from itself and two more on each side. Hyllian's xBR: where a slanted edge passes, its
/// corner takes the colour of the other side.
fn smooth(near: &[u32], wide: usize, force: u32, out: &mut [u32]) {
    let d = apart;
    let like = |a: u32, b: u32| d(a, b) < 155;
    let w = wide - 2 * PAD;
    for x in 0..w {
        let near = &near[x..];
        let e = near[2 * wide + 2];
        let mut dots = [e; 16];
        let sides = [near[2 * wide + 3], near[3 * wide + 2], near[2 * wide + 1], near[wide + 2]].map(|c| c != e);
        for turn in 0..4 {
            if !sides[turn] || !sides[(turn + 1) % 4] { continue; }
            let p = |x: usize, y: usize| { let (x, y) = PLACES[turn][y * 5 + x]; near[y * wide + x] };
            let (b, c, dd, f, g, h, i) = (p(2, 1), p(3, 1), p(1, 2), p(3, 2), p(1, 3), p(2, 3), p(3, 3));
            let (f4, i4, h5, i5) = (p(4, 2), p(4, 3), p(2, 4), p(3, 4));
            let along = d(e, c) + d(e, g) + d(i, h5) + d(i, f4) + 4 * d(h, f);
            let across = d(h, dd) + d(h, i5) + d(f, i4) + d(f, b) + 4 * d(e, i);
            if along > across { continue; }
            let ink = if d(e, f) <= d(e, h) { f } else { h };
            let mut put = |k: usize, n: u32| { let o = &mut dots[CELLS[turn][k]]; *o = blend(*o, ink, n * force / 256); };
            let edge = along < across && (!like(f, b) && !like(h, dd) || like(e, i) && !like(f, i4) && !like(h, i5) || like(e, g) || like(e, c));
            if !edge { put(15, 128); continue; }
            let (ke, ki) = (d(f, g), d(h, c));
            let (flat, steep) = (2 * ke <= ki && e != g && dd != g, ke >= 2 * ki && e != c && b != c);
            put(15, 256);
            match (flat, steep) {
                (true, true) => for (k, n) in [(14, 256), (11, 256), (13, 192), (7, 192), (12, 64), (3, 64), (10, 64)] { put(k, n); },
                (true, false) => for (k, n) in [(14, 256), (11, 192), (13, 192), (12, 64), (10, 64)] { put(k, n); },
                (false, true) => for (k, n) in [(11, 256), (14, 192), (7, 192), (3, 64), (10, 64)] { put(k, n); },
                _ => for k in [14, 11] { put(k, 128); },
            }
        }
        for (y, four) in dots.chunks(4).enumerate() { out[y * w * 4 + x * 4..][..4].copy_from_slice(four); }
    }
}

#[test]
fn filters_keep_the_picture() {
    let (w, h) = (256, 224);
    // A white slope on black, then the same with one line of finer dots.
    let mut dots = vec![0u32; w * 4 * h * 4];
    for y in 0..h { for x in 0..y { dots[y * w * 16 + x] = 0xF8F8F8; } }
    let mut scale = vec![(1, 1); h];
    for round in 0..2 {
        for (kind, high) in [(0, 720), (SMOOTH, 720), (SMOOTH, 1080), (TUBE, 1080), (TUBE, 300), (BENT, 1080), (GRID, 1080), (0, 1600)] {
            let mut f = Filter::default();
            let s = Source { dots: &dots, stride: w * 16, sub: w * 4, w, h, scale: &scale };
            let (tw, th, out) = f.apply(kind, &s, (high * 4 / 3, high));
            assert!(out.len() == tw * th && th == high.min(1440));
            assert_eq!(out[tw - 1], 0);
            assert!(out.chunks(tw).any(|l| l[tw / 8] & 0xFF0000 > 0xF00000));
            if kind == SMOOTH { assert!(out.iter().filter(|&&c| c != 0 && c != 0xF8F8F8).count() > h); }
            // Only what changed is drawn again, with the same result.
            dots[100 * w * 16 + 200] ^= 0x4080C0;
            let s = Source { dots: &dots, stride: w * 16, sub: w * 4, w, h, scale: &scale };
            let partial = f.apply(kind, &s, (high * 4 / 3, high)).2.to_vec();
            assert!(partial == Filter::default().apply(kind, &s, (high * 4 / 3, high)).2, "{round} {kind}");
        }
        scale[50] = (4, 2);
    }
    let s = Source { dots: &dots, stride: w * 16, sub: w * 4, w, h, scale: &scale };
    assert_eq!((s.small(0, 99, 100, 100), s.small(99, 0, 100, 100)), (0xF8F8F8, 0));
}

#[test]
fn the_smoothing_the_grid_and_whole_dots() {
    let (w, h) = (256, 224);
    let dots: Vec<u32> = (0..w * h).map(|i| if i % w < i / w { 0xF8F8F8 } else { 0 }).collect();
    let s = Source { dots: &dots, stride: w, sub: 0, w, h, scale: &vec![(1, 1); h] };
    // The same object goes from one strength to the other; the lighter, the fewer grey dots are strong.
    let mut f = Filter::default();
    let [light, strong] = [0, 2].map(|k| { f.force = forces()[k].1; f.apply(SMOOTH, &s, (1024, 896)).2.to_vec() });
    let grey = |l: &[u32]| l.iter().map(|&c| { let v = c & 255; v.min(0xF8 - v.min(0xF8)) as u64 }).sum::<u64>();
    assert!(grey(&light) > 0 && grey(&light) < grey(&strong));
    assert!(strong == Filter::default().apply(SMOOTH, &s, (1024, 896)).2);
    // Liquid crystals: the last column and the last row of each dot are darker, and stay so from one picture to the next.
    let white = vec![0xF8F8F8; w * h];
    let s = Source { dots: &white, stride: w, sub: 0, w, h, scale: &vec![(1, 1); h] };
    let mut f = Filter::default();
    for _ in 0..2 {
        let out = f.apply(GRID, &s, (1024, 896)).2;
        assert!(out[0] == 0xF8F8F8 && out[3] == out[3 * 1024] && out[3] == blend(0, 0xF8F8F8, 176));
    }
    // Too small for a grid; and above 1440 lines, only whole dots keep their size.
    assert!(f.apply(GRID, &s, (256, 224)).2 == white);
    assert_eq!(f.apply(0, &s, (2304, 2016)).1, 1440);
    f.whole = true;
    let (tw, th, _) = f.apply(0, &s, (2304, 2016));
    assert_eq!((tw, th), (2304, 2016));
}

#[test]
fn finer_lines_for_the_card() {
    // Three lines of two dots: plain, then twice as fine both ways, then plain.
    let mut dots = vec![0u32; 3 * 16];
    dots[..2].copy_from_slice(&[1, 2]);
    dots[16..20].copy_from_slice(&[0x10, 0x20, 0x30, 0x40]);
    dots[24..28].copy_from_slice(&[0x30, 0x40, 0x50, 0x60]);
    dots[32..34].copy_from_slice(&[5, 6]);
    let mut s = Source { dots: &dots, stride: 16, sub: 8, w: 2, h: 3, scale: &[(1, 1), (2, 2), (1, 1)] };
    let mut f = Filter::default();
    assert_eq!(f.plain(0, &s, 99), Some((&[1, 1, 2, 2, 1, 1, 2, 2, 0x10, 0x20, 0x30, 0x40, 0x30, 0x40, 0x50, 0x60, 5, 5, 6, 6, 5, 5, 6, 6][..], (4, 6))));
    assert_eq!(f.plain(TUBE, &s, 99), Some((&[1, 1, 2, 2, 0x20, 0x30, 0x40, 0x50, 5, 5, 6, 6][..], (4, 3))));
    assert_eq!(f.under(1.0, 1.0), (1.0, 1.0));
    assert!(f.plain(BENT, &s, 6).is_some() && f.under(1.0, 1.0).0 > 1.0 && f.plain(SMOOTH, &s, 99).is_none());
    assert!(f.plain(BENT, &s, 5).is_some() && f.under(1.0, 1.0) == (1.0, 1.0));
    s.scale = &[(1, 1); 3];
    assert_eq!(f.plain(SMOOTH, &s, 99).unwrap().1, (2, 3));
}

#[test]
fn a_tube_is_as_bright() {
    let (w, h) = (256, 224);
    for v in [40u32, 128, 200, 255] {
        let dots = vec![v * 0x10101; w * h];
        let s = Source { dots: &dots, stride: w, sub: 0, w, h, scale: &vec![(1, 1); h] };
        let mut f = Filter::default();
        let out = f.apply(TUBE, &s, (1440, 1080)).2;
        let light = |c: u32| (c as f32 / 255.0).powf(2.2);
        let mean = out.iter().map(|&c| light(c >> 8 & 255)).sum::<f32>() / out.len() as f32 / light(v);
        assert!((0.8..1.15).contains(&mean), "{v} {mean}");
        assert_eq!(f.under(1.0, 1.0), (1.0, 1.0));
        f.apply(BENT, &s, (1440, 1080));
        assert!(f.under(1.0, 1.0).0 > 1.0 && f.under(1.0, 0.0) == (1.0, 0.0));
    }
}
