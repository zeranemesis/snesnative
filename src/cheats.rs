//! Cheat codes: Pro Action Replay and Game Genie, as printed in magazines.
use crate::{chips, machine::{Console, Machine}};

/// One line of a player for a game: one code or several, then a name if they like.
#[derive(Clone, PartialEq, Debug)]
pub struct Cheat { pub on: bool, pub game: String, pub line: String }
impl Cheat {
    /// What the menu shows.
    pub fn label(&self) -> &str { match read(&self.line) { Some((_, name)) if !name.is_empty() => name, _ => &self.line } }
}
/// Bytes of the codes of a game that are on.
pub fn active(all: &[Cheat], game: &str) -> Vec<(u32, u8)> { all.iter().filter(|c| c.on && c.game == game).filter_map(|c| read(&c.line)).flat_map(|r| r.0).collect() }

/// Address and byte. `7E0DBE05`: Pro Action Replay. `C222-D4DD`: Game Genie, whose dash tells them apart.
fn code(t: &str) -> Option<(u32, u8)> {
    if let Some((a, b)) = t.split_once('-') {
        if (a.len(), b.len()) != (4, 4) { return None; }
        let n = t.bytes().filter(|&c| c != b'-').try_fold(0u32, |n, c| Some(n << 4 | b"DF4709156BC8A23E".iter().position(|&g| g == c.to_ascii_uppercase())? as u32))?;
        // Its letters are shuffled, and so are the bits of the address.
        let at = [(0x3C00, 10), (0x3C, 14), (0xF0_0000, -8), (3, 10), (0xC000, -6), (0xF_0000, -12), (0x3C0, -6)].iter().map(|&(m, s): &(u32, i32)| if s > 0 { (n & m) << s } else { (n & m) >> -s }).sum();
        return Some((at, (n >> 24) as u8));
    }
    let t = t.replace([':', '='], "");
    if t.len() != 8 || !t.bytes().all(|c| c.is_ascii_hexdigit()) { return None; }
    u32::from_str_radix(&t, 16).ok().map(|n| (n >> 8, n as u8))
}
/// Codes at the start of a line, separated by spaces or `+`, and the name after them.
pub fn read(line: &str) -> Option<(Vec<(u32, u8)>, &str)> {
    let (mut l, mut rest) = (vec![], line.trim());
    while let Some(c) = code(rest.split([' ', '+']).next().unwrap_or("")) {
        l.push(c);
        rest = rest.split_once([' ', '+']).map_or("", |r| r.1).trim_start_matches([' ', '+']);
    }
    if l.is_empty() { None } else { Some((l, rest)) }
}

impl Console {
    /// Puts these codes in place of those that were there.
    pub fn cheat(&mut self, codes: &[(u32, u8)]) {
        let m = &mut **self;
        m.swap_cheats();
        let before = std::mem::take(&mut m.patches);
        m.pokes.clear();
        let rom = m.rom.as_ptr() as usize;
        for &(at, v) in codes {
            let page = m.map.rd[at as usize >> 13];
            let place = page.wrapping_add(at as usize).wrapping_sub(rom);
            if page != 0 && place < m.rom.len() { m.patches.push((place, v)); }
            // Registers are left alone.
            else if at & 0x40_0000 != 0 || !(0x2000..0x6000).contains(&(at & 0xFFFF)) { m.pokes.push((at, v)); }
        }
        m.swap_cheats();
        if !before.is_empty() || !m.patches.is_empty() { m.jit.flush(); chips::forget(m); }
    }
}
impl Machine {
    /// The game with its codes becomes the original, and back.
    pub fn swap_cheats(&mut self) {
        let mut l = std::mem::take(&mut self.patches);
        for (at, v) in &mut l { std::mem::swap(&mut self.rom[*at], v); }
        // The same byte twice: undone from the last one.
        l.reverse();
        self.patches = l;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn codes_are_read() {
        // Super Mario World: lives no longer go down, `DEC $0DBE` at 00D0D8 becomes `LDA $0DBE`.
        assert_eq!(code("C222-D4DD"), Some((0xD0D8, 0xAD)));
        assert_eq!((code("c222-d4dd"), code("7E0DBE05"), code("7E0DBE:05")), (Some((0xD0D8, 0xAD)), Some((0x7E_0DBE, 5)), Some((0x7E_0DBE, 5))));
        assert_eq!(read(" 7E0DBE05+C222-D4DD  Vies infinies "), Some((vec![(0x7E_0DBE, 5), (0xD0D8, 0xAD)], "Vies infinies")));
        assert_eq!(read("7E0DBE05").map(|r| r.1), Some(""));
        for bad in ["", "VIES", "7E0DBE0", "7E0DBE055", "C222-D4D", "-", "C222-D4DG", "7E0DBEé5", "+ +", "é-é"] { assert_eq!(read(bad), None, "{bad}"); }
    }

    #[test]
    fn codes_act_and_leave() {
        // Counts in 10, writes 42 in 20 from the ROM.
        let mut rom = vec![0xFFu8; 0x8000];
        rom[..10].copy_from_slice(&[0xE6, 0x10, 0xA9, 0x42, 0x85, 0x20, 0x80, 0xF8, 0xEA, 0xEA]);
        rom[0x7FFC..0x7FFE].copy_from_slice(&[0, 0x80]);
        let mut c = Console::new(rom.clone(), "ESSAI", &|_| None).unwrap();
        c.frame();
        assert_eq!(c.mem[0x20], 0x42);
        c.cheat(&[(0x8003, 0x43), (0x8003, 0x44), (0x7E_0030, 9), (0x2100, 0)]);
        c.frame();
        assert_eq!((c.mem[0x20], c.mem[0x30], c.pokes.len()), (0x44, 9, 1));
        // A state is that of the game, with or without codes.
        let kept = c.save();
        c.cheat(&[]);
        assert_eq!(c.load(&kept), Ok(()));
        c.mem[0x30] = 0;
        c.frame();
        assert_eq!((c.mem[0x20], c.mem[0x30]), (0x42, 0));
        assert!(c.rom[..0x8000] == rom[..]);
    }
}
