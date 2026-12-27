//! Without a window: speed, a picture of what the game shows, and signs that it runs.
use crate::{machine::Console, zip::Library, ppu::{Screen, FINE, H, W}};
use std::{collections::HashSet, time::Instant};

/// Start now and then, then right with a few buttons.
fn demo(f: u32) -> u16 {
    // Held at power-on, a button can open a hidden test program.
    if f < 64 { 0 } else if f % 128 < 6 { 0x1000 } else if f % 64 >= 40 && f % 64 < 46 { if f % 128 < 64 { 0x8000 } else { 0x80 } } else if f > 1200 { 0x100 | if f % 50 < 20 { 0x8080 } else { 0x4000 } } else { 0 }
}

/// --many: lines "pictures<tab>image.bmp<tab>game" from the standard input, one answer for each.
pub fn many() {
    for l in std::io::stdin().lines().map_while(Result::ok) {
        if let [n, image, game] = l.split('\t').collect::<Vec<_>>()[..] { run(&[game.into(), n.into(), image.into()]); }
    }
}

/// --bench <game> [pictures] [image.bmp] [dots] [filter]
pub fn run(a: &[String]) -> i32 {
    let Some(path) = a.first() else { return 2 };
    let n: u32 = a.get(1).and_then(|n| n.parse().ok()).unwrap_or(3600);
    let title = std::path::Path::new(path).file_stem().unwrap_or_default().to_string_lossy().into_owned();
    let t = Instant::now();
    let mut c = match open(path) { Ok(c) => c, Err(e) => { println!("{title}\tREFUSE\t{e}"); return 1; } };
    let load = t.elapsed();
    c.first_time();
    // Dots of the mode 7, then filter of the window: "-" as the image to go without.
    if let Some(n) = a.get(3).and_then(|n| n.parse().ok()) { c.screen.look = crate::ppu::Look { fine: n, no_limit: true, soft: true }; }
    let (kind, mut filter) = (a.get(4).and_then(|n| n.parse().ok()), crate::filter::Filter::default());
    let mut best = (0, vec![]);
    let (mut seen, mut loud, mut ms, mut waits) = (HashSet::new(), 0, 0.0, 0);
    // Some games restart whenever a button is pressed: those that show nothing are left alone the second time.
    for quiet in [false, true] {
        if quiet { c.reset(); }
        let mut time = std::time::Duration::ZERO;
        for f in 0..n {
            c.input.pads[0] = if quiet { 0 } else { demo(f) };
            let t = Instant::now();
            c.frame();
            if let Some(kind) = kind { let h = c.ppu.height(); filter.apply(kind, &c.screen.source(h), (1920, 1080)); }
            time += t.elapsed();
            waits = if asks_sound(&mut c) { waits + 1 } else { 0 };
            if f % 30 == 29 {
                let some = || c.screen.dots.iter().step_by(61);
                seen.insert(some().fold(0u64, |h, &d| (h ^ d as u64).wrapping_mul(0x100_0000_01B3)));
                loud += c.sound().iter().any(|s| s[0].unsigned_abs() > 300) as u32;
                let colors = some().collect::<HashSet<_>>().len();
                if colors >= best.0 { best = (colors, if a.len() > 2 { bmp(&c.screen) } else { vec![] }); }
            }
        }
        ms = time.as_secs_f64() * 1000.0;
        if best.0 > 2 && seen.len() > 1 { break; }
    }
    if let Some(p) = a.get(2).filter(|p| *p != "-") { let _ = std::fs::write(p, &best.1); }
    println!("{title}\tOK\tvitesse={:.0} couleurs={} scenes={} son={loud} blocs={} avance={} attente={waits} chargement={:.1} key={:08x} puce={}", n as f64 * 1000.0 / ms, best.0, seen.len(), c.jit.count, c.ahead, load.as_secs_f64() * 1000.0, c.cpu.key, c.chips.kind);
    0
}

/// Is the console at an instruction that looks at the sound side, or just after one? For long, it means that they lost each other.
fn asks_sound(c: &mut Console) -> bool {
    let pc = c.cpu.key & 0xFF_FFFF;
    let mut at = |k: u32| { let a = pc & 0xFF_0000 | pc.wrapping_add(k) & 0xFFFF; if c.map.rd[a as usize >> 13] != 0 { c.peek(a) } else { 0 } };
    [1, 0u32.wrapping_sub(2), 0u32.wrapping_sub(3)].iter().any(|&k| (0x40..0x44).contains(&at(k)) && at(k.wrapping_add(1)) == 0x21)
}

/// The picture, one row out of `FINE`.
pub fn bmp(s: &Screen) -> Vec<u8> {
    let (w, h) = (W as u32, 224u32);
    let mut o = b"BM".to_vec();
    for v in [54 + w * h * 4, 0, 54, 40, w, h, 1 | 32 << 16, 0, w * h * 4, 0, 0, 0, 0] { o.extend(v.to_le_bytes()); }
    for y in (0..h as usize).rev() { let k = s.scale[y].0 as usize; for x in 0..W { o.extend(s.dots[y * FINE * W * FINE + x * k].to_le_bytes()); } }
    let _ = H;
    o
}

/// --list <folder>: every game, as `open` takes it.
pub fn list(dir: &str) {
    use crate::zip::Place::*;
    for g in Library::scan(std::path::Path::new(dir)).games { match &g.place { File(p) => println!("{}", p.display()), Packed { archive, .. } => println!("{}/{}", archive.display(), g.name) } }
}

/// --same <folder> <folder>: are the games of the first one, byte for byte, in the second one too?
pub fn same(a: &[String]) {
    let [one, two] = [0, 1].map(|k| Library::scan(std::path::Path::new(&a[k])));
    let (next, found) = (std::sync::atomic::AtomicUsize::new(0), std::sync::Mutex::new([0; 3]));
    std::thread::scope(|s| for _ in 0..8 { s.spawn(|| while let Some(g) = one.games.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
        let other = two.games.iter().find(|o| o.name == g.name).map(|o| o.place.read());
        let k = match other { None => 1, Some(o) => if o.is_ok() && o == g.place.read() { 0 } else { 2 } };
        if k > 0 { println!("{}\t{}", ["", "absent", "different"][k], g.name); }
        found.lock().unwrap()[k] += 1;
    }); });
    let [same, absent, different] = *found.lock().unwrap();
    println!("identiques {same}, absents {absent}, differents {different}");
}

/// --trace <game> <picture> <instructions>: each instruction run from the start of a picture, as the game sees it.
pub fn trace(a: &[String]) {
    let n = |k: usize| a.get(k).and_then(|n| n.parse().ok()).unwrap_or(100u32);
    let mut c = open(&a[0]).expect("jeu");
    for f in 0..n(1) { c.input.pads[0] = demo(f); c.frame(); }
    println!("v{} enable {:02x} pages {:?}", c.io.v, c.io.enable, &c.ppu.raw[..8]);
    let mut shown = false;
    for _ in 0..n(2) {
        if c.io.v == 100 && !shown { shown = true; for t in c.transfers() { println!("hdma {:02x?} {:02x?}", &t[..8], &t[8..]); } println!("{:02x?} couleurs {:04x?}", c.ppu.raw, &c.ppu.cg[..32]); if let Some(to) = a.get(3) { let _ = std::fs::write(to, [&c.mem[..], &c.ppu.vram[..]].concat()); } }
        let (r, pc) = (c.cpu, c.cpu.key & 0xFF_FFFF);
        let code: Vec<String> = (0..4).map(|k| if c.map.rd[pc as usize >> 13] != 0 { format!("{:02x}", c.peek(pc + k)) } else { "--".into() }).collect();
        println!("{:08x} {} a{:04x} x{:04x} y{:04x} s{:04x} d{:04x} db{:02x} p{:02x} v{} spc {}", r.key, code.join(" "), r.a, r.x, r.y, r.s, r.d, r.db >> 16, r.p(r.key), c.io.v, c.spc.state());
        c.step();
    }
}
/// A game by its path; inside an archive, the name of the game follows that of the archive.
pub fn open(path: &str) -> Result<Console, String> {
    let p = std::path::Path::new(path);
    // Names inside an archive hold dots of their own.
    let title = if p.is_file() { p.file_stem() } else { p.file_name() }.unwrap_or_default().to_string_lossy();
    let dir = p.parent().unwrap_or(p);
    let place = if p.is_file() { crate::zip::Place::File(p.into()) } else {
        let games = library(dir).games;
        games.iter().find(|g| g.name == title).ok_or("JEU ABSENT")?.place.clone()
    };
    // Programs of the chips: looked for beside the game, only if one is needed.
    Console::new(place.read()?, &title, &|n| library(if dir.is_file() { dir.parent()? } else { dir }).part(n))
}
/// The folder last looked into is kept.
fn library(dir: &std::path::Path) -> Library {
    static LAST: std::sync::Mutex<Option<(std::path::PathBuf, Library)>> = std::sync::Mutex::new(None);
    let mut l = LAST.lock().unwrap();
    if l.as_ref().is_none_or(|l| l.0 != dir) { *l = Some((dir.into(), Library::scan(dir))); }
    l.as_ref().unwrap().1.clone()
}

/// --states <game> [pictures]: does the game go on the same way after a saved state, and with pictures played ahead?
pub fn states(a: &[String]) -> i32 {
    let n: u32 = a.get(1).and_then(|n| n.parse().ok()).unwrap_or(1500);
    let mut c = match open(&a[0]) { Ok(c) => c, Err(e) => { println!("REFUSE\t{}\t{e}", a[0]); return 1; } };
    for f in 0..n { c.input.pads[0] = demo(f); c.frame(); }
    let kept = c.save();
    let go = |c: &mut Console, ahead: bool| (0..300).fold(0u64, |h, f| {
        c.input.pads[0] = demo(n + f);
        c.frame();
        let h = bmp(&c.screen)[54..].iter().step_by(13).map(|&d| d as u64).chain(c.sound().iter().map(|s| s[0] as u16 as u64)).fold(h, |h, d| (h ^ d).wrapping_mul(0x100_0000_01B3));
        if ahead { let mut now = vec![]; c.put(&mut now); for _ in 0..2 { c.frame(); } c.take(&now); }
        h
    });
    let first = go(&mut c, false);
    let loaded = c.load(&kept).is_ok() && go(&mut c, false) == first;
    let ahead = c.load(&kept).is_ok() && go(&mut c, true) == first;
    // In a new console, as when the program starts again.
    let mut d = open(&a[0]).unwrap();
    let fresh = d.load(&kept).is_ok() && go(&mut d, false) == first;
    println!("{}\t{}\tetat={loaded} avance={ahead} nouveau={fresh} taille={}", if loaded && ahead && fresh { "OK" } else { "DIFFERENT" }, c.title, kept.len());
    0
}

/// --film <game> <folder> <first> <every> <how many> [quiet]: pictures along the way.
pub fn film(a: &[String]) {
    let n = |k: usize| a.get(k).and_then(|n| n.parse().ok()).unwrap_or(60u32);
    let mut c = open(&a[0]).expect("jeu");
    c.first_time();
    let _ = std::fs::create_dir_all(&a[1]);
    for f in 0..n(2) + n(3) * n(4) {
        if a.get(5).is_some_and(|x| x == "reset") && (f == n(2) || f == n(2) + 200) { c.reset(); }
        c.input.pads[0] = if a.len() > 5 && a[5] != "reset" { 0 } else { demo(f) };
        c.frame();
        if f >= n(2) && (f - n(2)) % n(3) == 0 { let _ = std::fs::write(format!("{}/{f:05}.bmp", a[1]), bmp(&c.screen)); }
    }
}
