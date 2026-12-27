//! Changes to a game, made in memory when it starts: the game on the disk is never touched.
//! Below the folder of the mods, one folder for each game; in it, patches put there by hand, and a folder for each mod installed.
use crate::lang::{tr, trf};
use std::{fs, path::{Path, PathBuf}};

/// Larger than any game made with patches.
const MOST: usize = 16 << 20;
fn other() -> &'static str { tr("PREVU POUR UNE AUTRE VERSION DU JEU (SOUVENT USA)", "MADE FOR ANOTHER VERSION OF THE GAME (OFTEN USA)") }
fn broken() -> &'static str { tr("FICHIER DE MOD ABIME", "DAMAGED MOD FILE") }

pub fn known(name: &str) -> bool { name.rsplit_once('.').is_some_and(|(_, e)| ["ips", "ebp", "bps", "zspr", "xdelta", "xdelta3", "vcdiff"].iter().any(|k| e.eq_ignore_ascii_case(k))) }

pub fn crc(parts: &[&[u8]]) -> u32 {
    let table: [u32; 256] = std::array::from_fn(|i| (0..8).fold(i as u32, |c, _| if c & 1 != 0 { c >> 1 ^ 0xEDB8_8320 } else { c >> 1 }));
    !parts.iter().flat_map(|p| p.iter()).fold(!0, |c, &b| c >> 8 ^ table[(c as u8 ^ b) as usize])
}
fn big(d: &[u8], at: usize, n: usize) -> Option<usize> { Some(d.get(at..at + n)?.iter().fold(0, |v, &b| v << 8 | b as usize)) }
fn little(d: &[u8], at: usize, n: usize) -> Option<usize> { Some(d.get(at..at + n)?.iter().rev().fold(0, |v, &b| v << 8 | b as usize)) }

/// IPS, and the EarthBound kind, which adds a note at the end.
fn ips(rom: &[u8], p: &[u8]) -> Option<Vec<u8>> {
    let (mut at, mut list, mut end) = (5, vec![], 0);
    while p.get(at..at + 3)? != b"EOF" {
        let (to, mut n) = (big(p, at, 3)?, big(p, at + 3, 2)?);
        at += 5;
        // No length: one byte, repeated.
        let same = if n == 0 { n = big(p, at, 2)?; at += 3; Some(*p.get(at - 1)?) } else { at += n; None };
        list.push((to, n, same, at));
        end = end.max(to + n);
    }
    // shortcut: a patch counts the 512 bytes of copiers when it ends just after a whole number of banks, beyond the game;
    // one that ends earlier is taken as it is, until a real one is met that should not.
    let extra = if rom.len() > 0xFFFF && end > rom.len() && (end - 1) % 0x8000 < 512 { 512 } else { 0 };
    let mut out = [&vec![0; extra], rom].concat();
    const HALF: usize = 0x40_0000;
    if (0x1_0000..=HALF).contains(&rom.len()) && end - extra > HALF && rom[0xFFD5] & 0x2F == 0x21 {
        // Beyond 4 MB, the console starts from the second half: such patches expect the first bank there too.
        out.resize(extra + 0x60_0000, 0);
        out.copy_within(extra + 0x8000..extra + 0x1_0000, extra + HALF + 0x8000);
        for at in [0xFFD5, HALF + 0xFFD5] { out[extra + at] |= 4; }
    }
    out.resize(out.len().max(end), 0);
    for (to, n, same, at) in list { match same { Some(b) => out[to..to + n].fill(b), None => out[to..to + n].copy_from_slice(p.get(at - n..at)?) } }
    Some(out)
}

/// BPS says which game it wants, and what must come out.
fn bps(rom: &[u8], p: &[u8]) -> Result<Vec<u8>, &'static str> {
    let body = p.len().checked_sub(12).ok_or(broken())?;
    let sum = |at: usize| little(p, at, 4).unwrap_or(0) as u32;
    if crc(&[&p[..body + 8]]) != sum(body + 8) { return Err(broken()); }
    // As it is, or behind what the usual copiers put in front.
    let k = rom.len() >> 13;
    let copier = |n: &[u8]| { let mut h = n.to_vec(); h.resize(512, 0); h };
    let fronts = [vec![], copier(&[]), copier(&[k as u8, (k >> 8) as u8]), copier(&[k as u8, (k >> 8) as u8, 0, 0, 0, 0, 0, 0, 0xAA, 0xBB, 4])];
    let front = fronts.iter().find(|f| crc(&[f, rom]) == sum(body)).ok_or(other())?;
    let out = build(&[front, rom].concat(), &p[..body]).ok_or(broken())?;
    if crc(&[&out]) == sum(body + 4) { Ok(out) } else { Err(broken()) }
}
fn build(from: &[u8], p: &[u8]) -> Option<Vec<u8>> {
    let mut at = 4;
    let num = |at: &mut usize| -> Option<usize> {
        let (mut v, mut one) = (0usize, 1usize);
        loop {
            let b = *p.get(*at)? as usize;
            *at += 1;
            v = v.checked_add((b & 127).checked_mul(one)?)?;
            if b & 128 != 0 { return Some(v); }
            one = one.checked_shl(7).filter(|&o| o < 1 << 40)?;
            v += one;
        }
    };
    let (_, size, note) = (num(&mut at)?, num(&mut at)?, num(&mut at)?);
    if size > MOST { return None; }
    at = at.checked_add(note)?;
    let mut out = Vec::with_capacity(size);
    let mut places = [0i64; 2];
    while at < p.len() {
        let v = num(&mut at)?;
        let n = (v >> 2) + 1;
        if out.len() + n > size { return None; }
        match v & 3 {
            0 => out.extend(from.get(out.len()..out.len() + n)?),
            1 => { out.extend(p.get(at..at + n)?); at += n; }
            k => {
                let v = num(&mut at)? as i64;
                let place = &mut places[k - 2];
                *place += if v & 1 != 0 { -(v >> 1) } else { v >> 1 };
                let s = usize::try_from(*place).ok()?;
                // Within what is written, a copy may catch up with itself.
                if k == 2 { out.extend(from.get(s..s + n)?); } else { for i in s..s + n { out.push(*out.get(i)?); } }
                *place += n as i64;
            }
        }
    }
    (out.len() == size).then_some(out)
}

/// Base 128, the highest digits first.
fn digits(d: &[u8], at: &mut usize) -> Option<usize> {
    let mut v = 0usize;
    loop { let b = *d.get(*at)?; *at += 1; v = v.checked_mul(128)? | b as usize & 127; if b < 128 { return Some(v); } }
}
/// VCDIFF (RFC 3284), as xdelta writes it. The sum of what comes out tells whether the game was the right one.
fn vcdiff(rom: &[u8], p: &[u8]) -> Result<Vec<u8>, &'static str> {
    let kind = *p.get(4).ok_or(broken())?;
    if kind & 2 != 0 { return Err(broken()); }
    // As it is, or behind what copiers put in front.
    let copied = [&vec![0; 512], rom].concat();
    let mut why = broken();
    for from in [rom, &copied] { match windows(from, p) { Ok(d) => return Ok(d), Err(e) => why = if e == broken() { why } else { e } } }
    Err(why)
}
fn windows(from: &[u8], p: &[u8]) -> Result<Vec<u8>, &'static str> {
    let b = broken;
    let mut at = 5 + (p[4] & 1) as usize;
    if p[4] & 4 != 0 { let n = digits(p, &mut at).ok_or(b())?; at += n; }
    let mut out: Vec<u8> = vec![];
    while at < p.len() {
        let how = p[at];
        at += 1;
        let mut num = || digits(p, &mut at).ok_or(b());
        let (size, place) = if how & 3 != 0 { (num()?, num()?) } else { (0, 0) };
        let (_, goal) = (num()?, num()?);
        // Compressed once more: by another method each time.
        if *p.get(at).ok_or(b())? != 0 { return Err(tr("XDELTA A DOUBLE COMPRESSION: NON GERE", "XDELTA PACKED TWICE: NOT SUPPORTED")); }
        at += 1;
        let mut num = || digits(p, &mut at).ok_or(b());
        let lens = [num()?, num()?, num()?];
        let sum = if how & 4 != 0 { at += 4; Some(big(p, at - 4, 4).ok_or(b())? as u32) } else { None };
        let mut part = |n: usize| { let d = p.get(at..at.checked_add(n)?)?; at += n; Some(d) };
        let (Some(data), Some(code), Some(places)) = (part(lens[0]), part(lens[1]), part(lens[2])) else { return Err(b()) };
        if goal > MOST || out.len() + goal > MOST { return Err(b()); }
        let source = (if how & 2 != 0 { &out } else { from }).get(place..place.checked_add(size).ok_or(b())?).ok_or(other())?;
        let new = window(source, goal, data, code, places).ok_or(b())?;
        let (x, y) = new.iter().fold((1u32, 0u32), |(x, y), &c| { let x = (x + c as u32) % 65521; (x, (y + x) % 65521) });
        if sum.is_some_and(|s| s != y << 16 | x) { return Err(other()); }
        out.extend(new);
    }
    Ok(out)
}
fn window(from: &[u8], goal: usize, data: &[u8], code: &[u8], places: &[u8]) -> Option<Vec<u8>> {
    let (mut all, end) = (from.to_vec(), from.len() + goal);
    let (mut d, mut c, mut a) = (0, 0, 0);
    let (mut near, mut turn, mut same) = ([0usize; 4], 0, [0usize; 768]);
    while c < code.len() {
        let k = code[c] as usize;
        c += 1;
        // Kind, size, mode: nothing, add, run, or copy; at most two for each code of the usual table.
        let two = match k {
            0 => [(2, 0, 0), (0, 0, 0)],
            1..=18 => [(1, k - 1, 0), (0, 0, 0)],
            19..=162 => { let n = (k - 19) % 16; [(3, if n == 0 { 0 } else { n + 3 }, (k - 19) / 16), (0, 0, 0)] }
            163..=234 => { let n = k - 163; [(1, n / 3 % 4 + 1, 0), (3, n % 3 + 4, n / 12)] }
            235..=246 => { let n = k - 235; [(1, n % 4 + 1, 0), (3, 4, n / 4 + 6)] }
            _ => [(3, 4, k - 247), (1, 1, 0)],
        };
        for (kind, n, mode) in two {
            if kind == 0 { continue; }
            let n = if n == 0 { digits(code, &mut c)? } else { n };
            if n > end - all.len() { return None; }
            match kind {
                1 => { all.extend(data.get(d..d + n)?); d += n; }
                2 => { let b = *data.get(d)?; d += 1; all.resize(all.len() + n, b); }
                _ => {
                    let here = all.len();
                    let s = match mode {
                        0 => digits(places, &mut a)?, 1 => here.checked_sub(digits(places, &mut a)?)?, 2..=5 => near[mode - 2].checked_add(digits(places, &mut a)?)?,
                        _ => { a += 1; same[(mode - 6) * 256 + *places.get(a - 1)? as usize] }
                    };
                    (near[turn], same[s % 768]) = (s, s);
                    turn = (turn + 1) % 4;
                    if s >= here { return None; }
                    // A copy may catch up with itself.
                    for i in s..s + n { all.push(all[i]); }
                }
            }
        }
    }
    (all.len() == end).then(|| all.split_off(from.len()))
}

/// Another look for Link: his drawings, then his colours, then those of his gloves.
fn zspr(rom: &[u8], p: &[u8]) -> Result<Vec<u8>, &'static str> {
    if rom.len() < 1 << 20 || !rom[0x7FC0..0x7FD4].windows(5).any(|w| w == b"ZELDA") { return Err(tr("PREVU POUR ZELDA: A LINK TO THE PAST", "MADE FOR ZELDA: A LINK TO THE PAST")); }
    let part = |at: usize, n: usize, most: usize| { let (at, n) = (little(p, at, 4)?, little(p, n, 2)?); p.get(at..at + n).filter(|_| n >= most) };
    let (Some(look), Some(colors)) = (part(9, 13, 0x7000), part(15, 19, 120)) else { return Err(broken()) };
    let mut out = rom.to_vec();
    out[0x80000..0x87000].copy_from_slice(&look[..0x7000]);
    out[0xDD308..0xDD380].copy_from_slice(&colors[..120]);
    if colors.len() >= 124 { out[0xDEDF5..0xDEDF9].copy_from_slice(&colors[120..124]); }
    Ok(out)
}

fn one(rom: &[u8], p: &[u8]) -> Result<Vec<u8>, &'static str> {
    let mut out = match p {
        [b'P', b'A', b'T', b'C', b'H', ..] => ips(rom, p).ok_or(broken())?,
        [b'B', b'P', b'S', b'1', ..] => bps(rom, p)?,
        [0xD6, 0xC3, 0xC4, 0, ..] => vcdiff(rom, p)?,
        [b'Z', b'S', b'P', b'R', ..] => zspr(rom, p)?,
        _ => return Err(tr("FORMAT DE MOD INCONNU", "UNKNOWN MOD FORMAT")),
    };
    strip(&mut out);
    // Games of other consoles are larger.
    if out.len() > 12 << 20 { return Err(tr("PREVU POUR UN AUTRE JEU", "MADE FOR ANOTHER GAME")); }
    Ok(out)
}
/// Copiers used to add 512 bytes in front.
fn strip(rom: &mut Vec<u8>) { if rom.len() % 1024 == 512 { rom.drain(..512); } }

/// The game with its patches, or the number of the one that cannot be there, and why.
/// Each is made for the game alone: their changes are put together afterwards, whatever the order.
pub fn apply(mut rom: Vec<u8>, patches: &[Vec<u8>]) -> Result<Vec<u8>, (usize, &'static str)> {
    if patches.is_empty() { return Ok(rom); }
    strip(&mut rom);
    let mut out: Option<Vec<u8>> = None;
    for (k, p) in patches.iter().enumerate() {
        let new = one(&rom, p).map_err(|e| (k, e))?;
        let Some(all) = &mut out else { out = Some(new); continue };
        all.resize(all.len().max(new.len()), 0);
        for (i, (o, &n)) in all.iter_mut().zip(&new).enumerate() {
            let was = rom.get(i).copied().unwrap_or(0);
            if n == was || n == *o { continue; }
            // Every patch rewrites the header: its title and sums do not count.
            if *o != was && !matches!(i, 0x7FB0..=0x7FFF | 0xFFB0..=0xFFFF | 0x40_FFB0..=0x40_FFFF) { return Err((k, tr("EN CONFLIT AVEC UN AUTRE MOD", "CONFLICTS WITH ANOTHER MOD"))); }
            *o = n;
        }
    }
    Ok(out.unwrap_or(rom))
}

/// The `tar` of Windows, by its full path: no other program of that name, and no console window.
#[cfg(windows)]
fn tar_of_the_system() -> Option<std::process::Command> {
    let mut c = std::process::Command::new(std::path::PathBuf::from(std::env::var_os("SystemRoot")?).join("System32").join("tar.exe"));
    std::os::windows::process::CommandExt::creation_flags(&mut c, 0x0800_0000);
    Some(c)
}
#[cfg(not(windows))]
fn tar_of_the_system() -> Option<std::process::Command> { Some(crate::linux::tar()) }
/// The patches of an archive. Zips are read here; the program `tar` of Windows reads the 7z and rar, one file at a time, into memory.
pub fn unpacked(data: &[u8]) -> Option<Vec<(String, Vec<u8>)>> {
    if data.starts_with(b"PK") { return crate::zip::files(data, known); }
    use std::{io::Read, process::Stdio, sync::atomic::{AtomicU32, Ordering::Relaxed}};
    static TURN: AtomicU32 = AtomicU32::new(0);
    let file = std::env::temp_dir().join(format!("snes-recomp-{}-{}.tmp", std::process::id(), TURN.fetch_add(1, Relaxed)));
    fs::write(&file, data).ok()?;
    let tar = |args: &[&str]| -> Option<Vec<u8>> {
        let mut run = tar_of_the_system()?.arg(args[0]).arg(&file).args(&args[1..]).stdin(Stdio::null()).stdout(Stdio::piped()).stderr(Stdio::null()).spawn().ok()?;
        let mut d = vec![];
        let read = run.stdout.take()?.take(MOST as u64).read_to_end(&mut d);
        let _ = run.kill();
        let _ = run.wait();
        read.ok().map(|_| d)
    };
    let names = tar(&["-tf"]).filter(|n| !n.is_empty());
    // Names are patterns there: what could mean something else stands for any letter.
    let list = names.map(|names| String::from_utf8_lossy(&names).lines().filter(|n| known(n)).take(40).filter_map(|n| { let p: String = n.chars().map(|c| if c.is_ascii_alphanumeric() || " /._-()".contains(c) { c } else { '?' }).collect(); Some((n.replace('\\', "/"), tar(&["-xOf", "--", &p])?)) }).collect());
    let _ = fs::remove_file(&file);
    list
}

/// A name that Windows takes, and that stays in its folder.
pub fn plain(name: &str) -> String {
    let t: String = name.chars().map(|c| if c.is_control() || "<>:\"/\\|?*=".contains(c) { '_' } else { c }).take(70).collect();
    let t = t.trim_matches(|c: char| c == ' ' || c == '.');
    if t.is_empty() { "mod".into() } else { t.into() }
}
/// Patches of a game: `file` or `mod/file`.
pub fn list(dir: &Path) -> Vec<String> {
    let look = |d: &Path| fs::read_dir(d).into_iter().flatten().flatten().map(|e| (e.file_name().to_string_lossy().into_owned(), e.path())).collect::<Vec<_>>();
    let mut l = vec![];
    for (name, p) in look(dir) {
        if p.is_dir() { l.extend(look(&p).into_iter().filter(|f| known(&f.0)).map(|f| format!("{name}/{}", f.0))); } else if known(&name) { l.push(name); }
    }
    l.sort_by_key(|n| n.to_lowercase());
    l
}
/// What people read: the mod, and which of its files when it has several.
pub fn label(name: &str) -> String {
    let (m, f) = name.split_once('/').unwrap_or(("", name));
    let f = f.rsplit_once('.').map_or(f, |f| f.0);
    if m.is_empty() || m == f { f.into() } else { format!("{m}: {f}") }
}
/// Marks of the settings: `game|patch` for those that are on.
fn mark(game: &str, name: &str) -> String { format!("{game}|{name}") }
pub fn on(marks: &[String], game: &str, name: &str) -> bool { marks.contains(&mark(game, name)) }
pub fn set(marks: &mut Vec<String>, game: &str, name: &str, on: bool) { let m = mark(game, name); marks.retain(|k| *k != m); if on { marks.push(m); } }
/// Patches that are on and still there.
pub fn active(root: &Path, marks: &[String], game: &str) -> Vec<String> {
    let mut l: Vec<String> = marks.iter().filter_map(|m| m.strip_prefix(game)?.strip_prefix('|')).filter(|n| root.join(game).join(n).is_file()).map(String::from).collect();
    l.sort();
    l
}
pub fn read(dir: &Path, names: &[String]) -> Result<Vec<Vec<u8>>, String> {
    names.iter().map(|n| fs::read(dir.join(n)).map_err(|_| trf!("MOD ILLISIBLE\n{}", "UNREADABLE MOD\n{}", label(n)))).collect()
}
/// Under which name a game keeps its saves: a changed game must not write over those of the original, a changed look may.
pub fn title(game: &str, names: &[String]) -> String {
    let l: Vec<String> = names.iter().filter(|n| !n.to_ascii_lowercase().ends_with(".zspr")).map(|n| plain(&label(n))).collect();
    if l.is_empty() { return game.into(); }
    let t = format!("{game} + {}", l.join(" + "));
    if t.chars().count() <= 150 { return t; }
    // Too long for a file: cut, with a sum to tell them apart.
    format!("{}~{:08X}", t.chars().take(140).collect::<String>(), crc(&[t.as_bytes()]))
}
/// Removes a patch, and what came with its mod once nothing else is left of it.
pub fn remove(dir: &Path, name: &str) -> std::io::Result<()> {
    fs::remove_file(dir.join(name))?;
    if let Some((m, _)) = name.split_once('/') {
        let d = dir.join(m);
        if !list(dir).iter().any(|n| n.starts_with(&format!("{m}/"))) { for f in [IMAGE, TEXT] { let _ = fs::remove_file(d.join(f)); } let _ = fs::remove_dir(d); }
    }
    Ok(())
}
/// Kept beside the patches of a mod: its picture as it came, its description.
pub const IMAGE: &str = "image";
pub const TEXT: &str = "description.txt";
/// The folder of the mod a patch came with.
pub fn home(dir: &Path, name: &str) -> Option<PathBuf> { Some(dir.join(name.split_once('/')?.0)) }

#[cfg(test)]
mod tests {
    use super::*;
    fn small(d: &[(usize, &[u8])]) -> Vec<u8> { [b"PATCH".to_vec(), d.iter().flat_map(|(at, b)| [&at.to_be_bytes()[5..], &(b.len() as u16).to_be_bytes(), b].concat()).collect(), b"EOF".to_vec()].concat() }

    #[test]
    fn patches() {
        let rom: Vec<u8> = (0..65536).map(|i| (i * 7 >> 3) as u8).collect();
        let (a, b, c) = (small(&[(4, b"abc"), (70000, b"plus loin")]), small(&[(9, b"xyz")]), small(&[(5, b"??")]));
        let both = apply(rom.clone(), &[a.clone(), b.clone()]).unwrap();
        assert_eq!((&both[..4], &both[4..7], &both[7..9], &both[9..12], &both[70000..]), (&rom[..4], &b"abc"[..], &rom[7..9], &b"xyz"[..], &b"plus loin"[..]));
        assert_eq!(apply(rom.clone(), &[b.clone(), a.clone()]).unwrap(), both);
        assert_eq!(apply(rom.clone(), &[a.clone(), b, c]).unwrap_err().0, 2);
        // A patch that counts the bytes of a copier, a repeated byte, and a game that has those bytes.
        let run = [&small(&[(65536 + 512 - 9, b"fin!")])[..], b""].concat();
        assert_eq!(&apply([vec![9; 512], rom.clone()].concat(), &[run]).unwrap()[65520..], [&rom[65520..65527], b"fin!", &rom[65531..]].concat());
        assert_eq!(&apply(rom.clone(), &[b"PATCH\0\0\x02\0\0\0\x03zEOF".to_vec()]).unwrap()[..6], &[rom[0], rom[1], b'z', b'z', b'z', rom[5]]);
        // A game of the other kind made larger than 4 MB starts from its second half.
        let mut hi = rom.clone();
        hi[0xFFD5] = 0x31;
        let big = apply(hi.clone(), &[small(&[(0x40_8000, b"!"), (0x50_1000, b"!")])]).unwrap();
        assert_eq!((big.len(), big[0xFFD5], big[0x40_FFD5], big[0x40_8000]), (0x60_0000, 0x35, 0x35, b'!'));
        assert!(big[0x40_8001..0x40_FFD5] == hi[0x8001..0xFFD5]);
        // BPS: "same 4, new 2, 4 from the start of the game, 6 again from what is written".
        let mut p = [&b"BPS1"[..], &[0x80 + 8, 0x80 + 16, 0x80], &[0x80 + (3 << 2)], &[0x80 + (1 << 2 | 1)], b"hi", &[0x80 + (3 << 2 | 2), 0x80], &[0x80 + (5 << 2 | 3), 0x80 + (4 << 1)]].concat();
        let (from, to) = (b"ABCDEFGH", b"ABCDhiABCDhiABCD");
        for v in [crc(&[from]), crc(&[to])] { p.extend(v.to_le_bytes()); }
        p.extend(crc(&[&p]).to_le_bytes());
        assert_eq!(bps(from, &p).as_deref(), Ok(&to[..]));
        assert_eq!((bps(b"AUTREJEU", &p), bps(from, &p[..p.len() - 1])), (Err(other()), Err(broken())));
        // Whatever comes from outside, cut or damaged: refused, never a crash.
        for p in [&a, &p, &[&b"ZSPR"[..], &[255; 40]].concat()] {
            for n in 0..p.len() { let _ = one(&rom, &p[..n]); let mut q = p.clone(); q[n] ^= 0x5A; let _ = one(&rom, &q); let _ = build(from, &q); let _ = zspr(&vec![0; 1 << 20], &q); }
        }
    }

    /// Made by xdelta3: against this game, against it behind the 512 bytes of a copier, then packed twice.
    #[test]
    fn xdelta() {
        let bytes = |t: &str| (0..t.len() / 2).map(|k| u8::from_str_radix(&t[k * 2..][..2], 16).unwrap()).collect::<Vec<_>>();
        let rom: Vec<u8> = (0..4096u32).map(|i| (i * i >> 3) as u8).collect();
        let mut to = rom.clone();
        to[100..104].copy_from_slice(b"SNES");
        to[2000..2300].copy_from_slice(&rom[..300]);
        to[3000..3100].fill(7);
        to.extend_from_within(..200);
        let all = [bytes("d6c3c40000059064002ba1480005130988c8c40d534e455307136405138e6843822c43853c006453884833640068871881141c892c"), bytes("d6c3c40000058f5084002aa1480005130888c8c40d534e455307136405138e6813822c43853c0064138848636400680081141c8e38")];
        assert!(vcdiff(&rom, &bytes("d6c3c400050205622f2f612f0590640047a14802052f0988c8c40d534e45530713fd377a585a000000ff12d941020021010c0000008f98419c010012136405138e6843822c43853c006453884833640068871881141c892c")).is_err_and(|e| e != other() && e != broken()));
        for p in &all {
            assert!(vcdiff(&rom, p).as_ref() == Ok(&to));
            assert_eq!(vcdiff(&vec![1; 4096], p), Err(other()));
            for n in 5..p.len() { let _ = vcdiff(&rom, &p[..n]); let mut q = p.clone(); q[n] ^= 0x5A; let _ = vcdiff(&rom, &q); }
        }
    }

    /// Windows makes the archive as well.
    #[cfg(windows)]
    #[test]
    fn archives_of_windows() {
        let tar = std::path::PathBuf::from(std::env::var_os("SystemRoot").unwrap()).join("System32").join("tar.exe");
        if !tar.exists() { return; }
        let dir = std::env::temp_dir().join(format!("snes-recomp-7z-{}", std::process::id()));
        fs::create_dir_all(dir.join("Un mod")).unwrap();
        fs::write(dir.join("Un mod").join("a (1).ips"), b"PATCHEOF").unwrap();
        fs::write(dir.join("lisez.txt"), b"rien").unwrap();
        let ok = std::process::Command::new(tar).current_dir(&dir).args(["-a", "-cf", "x.7z", "Un mod", "lisez.txt"]).status().unwrap().success();
        let d = fs::read(dir.join("x.7z"));
        fs::remove_dir_all(&dir).unwrap();
        assert!(ok);
        assert_eq!(unpacked(&d.unwrap()), Some(vec![("Un mod/a (1).ips".into(), b"PATCHEOF".to_vec())]));
        assert_eq!(unpacked(b"rien du tout"), None);
    }

    #[test]
    fn a_mod_has_its_own_saves() {
        let l = |n: &[&str]| title("Zelda (USA)", &n.iter().map(|n| n.to_string()).collect::<Vec<_>>());
        assert_eq!((l(&["Fox/Fox.zspr"]).as_str(), l(&["Autre/Autre.ips"]).as_str(), l(&["M/a.bps", "b.ips"]).as_str()), ("Zelda (USA)", "Zelda (USA) + Autre", "Zelda (USA) + M_ a + b"));
        let (a, b) = ("x".repeat(200) + "1.ips", "x".repeat(200) + "2.ips");
        assert!(l(&[&a]).len() < 160 && l(&[&a, "u.ips"]) != l(&[&b, "v.ips"]));
        assert_eq!((plain("../..\\a:b?"), plain("..")), ("_.._a_b_".into(), "mod".into()));
        let mut m = vec![];
        set(&mut m, "Jeu", "a.ips", true); set(&mut m, "Jeu", "a.ips", true); set(&mut m, "Jeu 2", "b.ips", true);
        assert!(m.len() == 2 && on(&m, "Jeu", "a.ips") && !on(&m, "Jeu", "b.ips"));
    }
}
