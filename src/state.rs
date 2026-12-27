//! The console put into bytes and back: saved states, going back in time, and playing a few pictures ahead.
use crate::lang::tr;
use crate::{chips, machine::{Machine, SRAM}};
#[cfg(test)]
use crate::machine::ARAM;
use std::{collections::VecDeque, mem::offset_of};

/// Change it whenever what a state holds changes.
const FORMAT: u32 = 7;
const PIECE: usize = 64;

fn sum(d: &[u8]) -> u32 { d.iter().fold(0x811C_9DC5, |h, &b| (h ^ b as u32).wrapping_mul(0x0100_0193)) }

impl Machine {
    /// Processors, picture, sound, registers and chips: everything between the marks and the memory map.
    fn parts(&mut self) -> &mut [u8] {
        let (from, to) = (offset_of!(Machine, cpu), offset_of!(Machine, map));
        // Sound: plain numbers side by side, allocated zeroed; whoever writes there puts back what was read.
        unsafe { std::slice::from_raw_parts_mut((self as *mut Machine as *mut u8).add(from), to - from) }
    }
    /// The console between two pictures.
    pub fn put(&mut self, out: &mut Vec<u8>) {
        out.clear();
        out.extend_from_slice(&self.mem);
        out.extend_from_slice(self.parts());
    }
    /// Back to what `put` gave. Code translated from memory that differs is forgotten, the rest stays.
    pub fn take(&mut self, from: &[u8]) {
        let (mem, parts) = from.split_at(self.mem.len());
        assert_eq!(parts.len(), self.parts().len());
        for (k, new) in mem.chunks_exact(PIECE).enumerate() {
            let at = k * PIECE..(k + 1) * PIECE;
            if self.mem[at.clone()] == *new { continue; }
            if self.marks[at.clone()] == [0; PIECE] { self.mem[at].copy_from_slice(new); continue; }
            for (at, &v) in at.zip(new) { if self.mem[at] != v { self.store(at, v); } }
        }
        let old = chips::shape(self);
        self.parts().copy_from_slice(parts);
        let pages = self.map.rd;
        self.remap();
        if pages != self.map.rd { let now = self.map.rd; self.jit.forget(|k| { let p = (k & 0xFF_FFFF) as usize >> 13; pages[p] != now[p] }); }
        chips::restored(self, old);
    }
    /// Tells the game apart, whatever its cheat codes.
    fn game(&mut self) -> u32 { self.swap_cheats(); let n = sum(&self.rom); self.swap_cheats(); n }
    /// As kept in a file: format, game, contents, then the bytes without their repetitions.
    pub fn save(&mut self) -> Vec<u8> {
        let mut all = vec![];
        self.put(&mut all);
        all.extend(chips::extra(self));
        let mut out: Vec<u8> = [FORMAT, self.game(), sum(&all)].iter().flat_map(|v| v.to_le_bytes()).collect();
        pack(&all, &mut out);
        out
    }
    /// Goes back to a saved state; nothing changes if it is refused.
    pub fn load(&mut self, state: &[u8]) -> Result<(), &'static str> {
        let word = |k: usize| state.get(k * 4..k * 4 + 4).map(|b| u32::from_le_bytes([b[0], b[1], b[2], b[3]])).ok_or(tr("ETAT ILLISIBLE", "STATE CANNOT BE READ"));
        if word(0)? != FORMAT { return Err(tr("ETAT D'UNE AUTRE VERSION", "STATE OF ANOTHER VERSION")); }
        if word(1)? != self.game() { return Err(tr("ETAT D'UN AUTRE JEU", "STATE OF ANOTHER GAME")); }
        let size = self.mem.len() + self.parts().len();
        let all = unpack(&state[12..], size + chips::EXTRA).ok_or(tr("ETAT ILLISIBLE", "STATE CANNOT BE READ"))?;
        if all.len() != size + chips::EXTRA || word(2)? != sum(&all) { return Err(tr("ETAT ILLISIBLE", "STATE CANNOT BE READ")); }
        self.take(&all[..size]);
        chips::set_extra(self, &all[size..]);
        Ok(())
    }
    /// What the battery of the cartridge keeps.
    pub fn kept(&self) -> Vec<u8> { [&self.mem[SRAM..SRAM + self.ram_size], &chips::kept(self)].concat() }
    pub fn set_kept(&mut self, d: &[u8]) {
        let n = self.ram_size.min(d.len());
        for (k, &v) in d[..n].iter().enumerate() { self.store(SRAM + k, v); }
        chips::set_kept(self, &d[n..]);
    }
}

/// Lengths of what comes as it is, then of a byte repeated.
fn pack(d: &[u8], out: &mut Vec<u8>) {
    let mut at = 0;
    while at < d.len() {
        let from = at;
        while at < d.len() && at - from < 0xFFFF && !(at + 8 <= d.len() && d[at..at + 8] == [d[at]; 8]) { at += 1; }
        let v = d.get(at).copied().unwrap_or(0);
        let run = d[at..].iter().take(0xFFFF).take_while(|&&b| b == v).count();
        let run = if run < 8 { 0 } else { run };
        out.extend(((at - from) as u16).to_le_bytes());
        out.extend(&d[from..at]);
        out.extend((run as u16).to_le_bytes());
        out.push(v);
        at += run;
    }
}
fn unpack(mut d: &[u8], most: usize) -> Option<Vec<u8>> {
    let mut out = Vec::with_capacity(most);
    while !d.is_empty() {
        let n = u16::from_le_bytes([*d.first()?, *d.get(1)?]) as usize;
        out.extend(d.get(2..2 + n)?);
        let t = d.get(2 + n..5 + n)?;
        out.resize(out.len() + u16::from_le_bytes([t[0], t[1]]) as usize, t[2]);
        if out.len() > most { return None; }
        d = &d[5 + n..];
    }
    Some(out)
}

/// The last minutes of play: the latest state, and what changed from each one to the next.
#[derive(Default)]
pub struct Rewind { now: Vec<u8>, new: Vec<u8>, past: VecDeque<Vec<u8>>, size: usize }
impl Rewind {
    /// Pictures between two states.
    pub const EVERY: u32 = 6;
    /// Bytes kept.
    const ROOM: usize = 96 << 20;

    pub fn push(&mut self, m: &mut Machine) {
        m.put(&mut self.new);
        if !self.now.is_empty() {
            let mut d = vec![];
            for (i, (a, b)) in self.now.chunks(32).zip(self.new.chunks(32)).enumerate() {
                if a != b { d.extend((i as u32).to_le_bytes()); d.extend(a.iter().zip(b).map(|(a, b)| a ^ b)); }
            }
            self.size += d.len();
            self.past.push_back(d);
            while self.size > Self::ROOM { self.size -= self.past.pop_front().map_or(0, |d| d.len()); }
        }
        std::mem::swap(&mut self.now, &mut self.new);
    }
    /// One state back; stays on the oldest one.
    pub fn back(&mut self, m: &mut Machine) {
        if self.now.is_empty() { return; }
        m.take(&self.now);
        let Some(d) = self.past.pop_back() else { return };
        self.size -= d.len();
        // Only the last piece may be shorter.
        for p in d.chunks(36) {
            let at = u32::from_le_bytes([p[0], p[1], p[2], p[3]]) as usize * 32;
            for (o, x) in self.now[at..].iter_mut().zip(&p[4..]) { *o ^= x; }
        }
    }
}

#[test]
fn states_come_back() {
    // Counts in RAM, forever: SEI, then INC $10, BRA back.
    let mut rom = vec![0xEA; 0x8000];
    rom[..5].copy_from_slice(&[0x78, 0xE6, 0x10, 0x80, 0xFC]);
    rom[0x7FD5] = 0x20;
    rom[0x7FFC..0x7FFE].copy_from_slice(&[0, 0x80]);
    let mut c = crate::machine::Console::new(rom, "test", &|_| None).unwrap();
    for _ in 0..3 { c.frame(); }
    let kept = c.save();
    let run = |c: &mut crate::machine::Console| { for _ in 0..5 { c.frame(); } (c.mem[0x10], c.cpu.cyc) };
    let after = run(&mut c);
    assert!(c.load(&kept).is_ok());
    assert_eq!(run(&mut c), after);
    let mut r = Rewind::default();
    for k in 0..4 { c.store(ARAM + 77, k); r.push(&mut c); }
    for k in [3, 2, 1, 0, 0] { r.back(&mut c); assert_eq!(c.mem[ARAM + 77], k); }
    let mut bad = kept.clone();
    *bad.last_mut().unwrap() ^= 1;
    assert!(c.load(&bad).is_err() && c.load(&kept[..40]).is_err() && c.load(&[]).is_err());
    bad = kept; bad[5] ^= 1;
    assert_eq!(c.load(&bad), Err("ETAT D'UN AUTRE JEU"));
}
