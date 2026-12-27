//! What some cartridges add to the console.
use crate::lang::trf;
use crate::{arm::{self, Arm}, board::{self, Board}, cx4::{self, Cx4}, gsu::{self, Gsu}, machine::{Header, Kind, Machine, CHIP}, nec::{self, Nec}, sa1::{self, Sa1}, special::{self, Obc, Rtc, Spc7110}};

pub const NEC: u8 = 1; pub const ST: u8 = 2; pub const SA1: u8 = 3; pub const GSU: u8 = 4; pub const CX4: u8 = 5; pub const OBC1: u8 = 6; pub const SRTC: u8 = 7; pub const SDD1: u8 = 8; pub const SPC7110: u8 = 9; pub const ST018: u8 = 10;

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Chips { pub kind: u8, pub nec: Nec, pub sa1: Sa1, pub gsu: Gsu, pub cx4: Cx4, pub obc: Obc, pub rtc: Rtc, pub sdd1: [u8; 8], pub spc7110: Spc7110, pub board: Board, pub arm: Arm }
/// Their translators.
#[derive(Default)]
pub struct Cores { pub nec: Option<nec::Core>, pub nec_code: Vec<u32>, pub sa1: Option<sa1::Core>, pub gsu: Option<gsu::Core>, pub cx4: Option<cx4::Core>, pub arm: Option<arm::Core>,
    /// Bytes a transfer finds already decompressed.
    pub feed: Vec<u8> }

pub fn plug(m: &mut Machine, h: &Header, firmware: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<(), String> {
    let title = String::from_utf8_lossy(m.rom.get(h.at..h.at + 21).unwrap_or(&[])).to_uppercase();
    let need = |names: &[&str]| names.iter().find_map(|n| firmware(n)).ok_or_else(|| trf!("IL MANQUE LE PROGRAMME DE LA PUCE\n{}.BIN\nA COTE DU JEU", "THE PROGRAM OF THE CHIP IS MISSING\n{}.BIN\nBESIDE THE GAME", names[0]));
    let nec = |m: &mut Machine, kind, names: &[&str]| -> Result<(), String> { m.chips.kind = kind; let c = nec::plug(m, &need(names)?)?; m.cores.nec = Some(c); Ok(()) };
    if h.mode & 0x2F == 0x23 && h.chip >> 4 == 3 { m.chips.kind = SA1; sa1::plug(m); return Ok(()); }
    if h.mode & 0x2F == 0x20 && h.chip >> 4 == 1 && h.chip & 15 >= 3 {
        // Its RAM is told by the longer header; the first games have the short one, and 32K.
        let n = if m.rom.get(h.at + 0x1A) == Some(&0x33) { m.rom.get(h.at.wrapping_sub(3)).copied().unwrap_or(5) } else { 5 };
        m.ram_size = if h.ram == board::BIG { h.ram } else { 1024 << n.clamp(5, 7) };
        m.battery = matches!(h.chip, 0x15 | 0x1A);
        m.chips.kind = GSU;
        gsu::plug(m);
        return Ok(());
    }
    match (h.chip >> 4, h.chip & 15) {
        (0, 3..=5) => nec(m, NEC, if title.starts_with("DUNGEON MASTER") { &["DSP2"] } else if title.starts_with("SD") && title.contains("GX") || title.contains("GUNDAM") { &["DSP3"] }
            else if title.starts_with("TOP GEAR 3000") || title.contains("PLANETS CHAMP") { &["DSP4"] } else if title.starts_with("PILOTWINGS") || title.starts_with("BALLZ") && h.mode == 0x21 { &["DSP1", "DSP1 B"] } else { &["DSP1 B", "DSP1"] }),
        (15, 3..=6) if h.sub == 1 => nec(m, ST, if title.contains("2DAN") || title.contains("MORITA") { &["ST011"] } else { &["ST010"] }),
        (15, 3..=6) if h.sub == 2 => { m.chips.kind = ST018; let p = need(&["ST018"])?; arm::plug(m, &p) }
        (15, 3) if h.sub == 0x10 => { m.chips.kind = CX4; let p = need(&["CX4"])?; cx4::plug(m, &p) }
        (15, 5 | 9) if h.mode & 0x2F == 0x2A => { m.chips.kind = SPC7110; Ok(()) }
        (2, 3..) => { m.chips.kind = OBC1; m.ram_size = 0x2000; Ok(()) }
        (4, 3..) => { m.chips.kind = SDD1; Ok(()) }
        (5, 3..) => { m.chips.kind = SRTC; Ok(()) }
        _ => Ok(()),
    }
}
/// `ran`: how long the console was on.
pub fn reset(m: &mut Machine, ran: u64) {
    let (kind, old) = (m.chips.kind, m.chips.spc7110);
    let board = Board::new(m.chips.board.kind);
    m.chips = Chips { kind, board, sdd1: [0, 0, 0, 0, 0, 1, 2, 3], ..Chips::default() };
    m.chips.spc7110.keep_clock(&old, ran);
    if m.cores.nec.is_some() { nec::start(m); }
    if kind == ST018 { arm::start(m); }
    forget(m);
}

/// The cartridge changed: what was translated from it is forgotten.
pub fn forget(m: &mut Machine) { if let Some(c) = &mut m.cores.sa1 { c.jit.flush(); } gsu::reset(m); cx4::reset(m); }

// ---- Saved states ----
/// What the translated code of a chip relies on besides memory.
pub fn shape(m: &Machine) -> [u8; 8] { match m.chips.kind { SA1 => m.chips.sa1.shape(), GSU => gsu::shape(m), _ => [0; 8] } }
/// `old`: the shape before the console went back.
pub fn restored(m: &mut Machine, old: [u8; 8]) {
    let new = shape(m);
    m.cores.feed.clear();
    if let Some(c) = &mut m.cores.sa1 { if old != new { c.jit.forget(|_| true); } }
    gsu::restored(m, old, new);
}
/// Added to states kept in files: numbers given by this program while it runs.
pub const EXTRA: usize = 6;
pub fn extra(m: &Machine) -> [u8; EXTRA] { gsu::extra(m) }
pub fn set_extra(m: &mut Machine, d: &[u8]) { gsu::set_extra(m, d); }
/// Kept by the battery beside the cartridge RAM.
pub fn kept(m: &Machine) -> Vec<u8> {
    match m.chips.kind { ST => m.chips.nec.ram.iter().flat_map(|w| w.to_le_bytes()).collect(), SPC7110 => m.chips.spc7110.clock_kept(m.cpu.cyc), _ => vec![] }
}
pub fn set_kept(m: &mut Machine, d: &[u8]) {
    match m.chips.kind { ST => for (w, b) in m.chips.nec.ram.iter_mut().zip(d.chunks_exact(2)) { *w = u16::from_le_bytes([b[0], b[1]]); }, SPC7110 => { let cyc = m.cpu.cyc; m.chips.spc7110.set_clock_kept(d, cyc) } _ => {} }
}

/// Takes the pages of the chip out of the plain map.
pub fn map(m: &mut Machine) {
    match m.chips.kind { SA1 => return sa1::map(m), GSU => return gsu::map(m), SPC7110 => return special::spc_map(m), SDD1 => return sdd1_map(m), _ => {} }
    let small = m.rom.len() <= 0x10_0000;
    for bank in 0..256usize {
        for at in (0..0x10000usize).step_by(0x2000) {
            let b = bank & 0x7F;
            let mine = match m.chips.kind {
                NEC if m.kind == Kind::Hi => b < 0x20 && at == 0x6000,
                NEC if small => (0x20..0x40).contains(&b) && at >= 0x8000,
                NEC => (0x60..0x70).contains(&b) && at < 0x8000,
                ST => (0x60..0x70).contains(&b) && at < 0x8000,
                CX4 | OBC1 => bank & 0x40 == 0 && at == 0x6000,
                _ => false,
            };
            if mine { m.page_none(bank, at); }
        }
    }
}
pub fn read(m: &mut Machine, at: u32) -> Option<u8> {
    if m.chips.board.kind != 0 { return board::read(m, at); }
    match m.chips.kind {
        SA1 => sa1::snes_read(m, at),
        GSU => gsu::read(m, at),
        CX4 => cx4::read(m, at),
        ST018 => arm::read(m, at),
        OBC1 if at & 0x40_E000 == 0x6000 => Some(special::obc_read(m, at as usize)),
        SRTC if at & 0x40_FFFF == 0x2800 => Some(special::rtc_read(&mut m.chips.rtc)),
        SDD1 if at & 0x40_FFF8 == 0x4800 => Some(m.chips.sdd1[at as usize & 7]),
        // A whole bank gives the bytes one after the other, for transfers.
        SPC7110 => special::spc_read(m, if at >> 16 == 0x50 { 0x4800 } else if at & 0x40_0000 == 0 { at as usize & 0xFFFF } else { 0 }),
        NEC if at & 0xFFFF >= 0x6000 || at & 0x40_0000 != 0 => Some(if status(m, at) { nec::status(m) } else { nec::read(m) }),
        ST if at & 0x78_0000 == 0x60_0000 => Some(if at & 1 != 0 { nec::status(m) } else { nec::read(m) }),
        ST if at & 0x78_0000 == 0x68_0000 => { nec::catch_up(m); let w = m.chips.nec.ram[at as usize >> 1 & 0x7FF]; Some(if at & 1 != 0 { w >> 8 } else { w } as u8) }
        _ => None,
    }
}
/// Data or status, by address.
fn status(m: &Machine, at: u32) -> bool { if m.kind == Kind::Hi { at & 0x1000 != 0 } else { at & 0x4000 != 0 } }
pub fn write(m: &mut Machine, at: u32, v: u8) {
    if m.chips.board.kind != 0 { return board::write(m, at, v); }
    match m.chips.kind {
        SA1 => sa1::snes_write(m, at, v),
        GSU => gsu::write(m, at, v),
        CX4 => cx4::write(m, at, v),
        ST018 => arm::write(m, at, v),
        OBC1 if at & 0x40_E000 == 0x6000 => special::obc_write(m, at as usize, v),
        SRTC if at & 0x40_FFFF == 0x2801 => special::rtc_write(&mut m.chips.rtc, v),
        SDD1 if at & 0x40_FFF8 == 0x4800 => {
            let k = at as usize & 7;
            if std::mem::replace(&mut m.chips.sdd1[k], v) != v && k > 3 { m.remap(); m.jit.forget(move |key| if key & 0x40_0000 != 0 { key >> 20 & 3 == k as u32 & 3 } else { key & 0x20_8000 == 0x20_8000 }); m.cpu.next = 0; }
        }
        SPC7110 if at & 0x40_0000 == 0 => if special::spc_write(m, at as usize & 0xFFFF, v) { m.remap(); m.jit.forget(|key| key >> 20 & 3 != 0 || key & 0xE000 == 0x6000); m.cpu.next = 0; },
        NEC if at & 0xFFFF >= 0x6000 || at & 0x40_0000 != 0 => if !status(m, at) { nec::write(m, v); },
        ST if at & 0x78_0001 == 0x60_0000 => nec::write(m, v),
        ST if at & 0x78_0000 == 0x68_0000 => {
            nec::catch_up(m);
            let w = &mut m.chips.nec.ram[at as usize >> 1 & 0x7FF];
            *w = if at & 1 != 0 { *w & 255 | (v as u16) << 8 } else { *w & 0xFF00 | v as u16 };
        }
        _ => {}
    }
}
fn sdd1_map(m: &mut Machine) {
    let r = m.chips.sdd1;
    for bank in 0..256usize {
        for at in (0..0x10000usize).step_by(0x2000) {
            if bank >= 0xC0 { m.page_rom(bank, at, ((r[4 + (bank >> 4 & 3)] & 15) as usize) << 20 | (bank & 15) << 16 | at); }
            else if bank & 0x40 == 0 && at >= 0x8000 {
                let twice = bank & 0x20 != 0 && r[if bank & 0x80 != 0 { 7 } else { 5 }] & 0x80 != 0;
                m.page_rom(bank, at, (bank & if twice { 0x1F } else { 0x3F }) << 15 | at & 0x7FFF);
            }
            else if (0x40..0x70).contains(&bank) { m.page_none(bank, at); }
        }
    }
}
/// A transfer of channel `k` starts.
pub fn transfer(m: &mut Machine, k: usize, at: u32, n: u32, fixed: bool) {
    if m.chips.kind != SDD1 || !fixed || m.chips.sdd1[0] & m.chips.sdd1[1] & 1 << k == 0 { return; }
    m.chips.sdd1[1] &= !(1 << k);
    let (r, rom) = (m.chips.sdd1, &m.rom);
    let read = |d: u32| { let a = at.wrapping_add(d); rom[crate::machine::mirror(((r[4 + (a >> 20 & 3) as usize] & 15) as usize) << 20 | a as usize & 0xF_FFFF, rom.len())] };
    m.cores.feed = special::sdd1(&read, n as usize);
}
/// The console waits for register `at` to change: the chip works alone up to `to`, or until it may have changed it. Gives that time.
pub fn ahead(m: &mut Machine, at: u32, word: bool, to: u64) -> u64 {
    match m.chips.kind { SA1 => sa1::ahead(m, at, to), GSU if at == 0x3030 && !word => gsu::ahead(m, to), _ => 0 }
}
pub fn events(m: &mut Machine) { match m.chips.kind { ST => nec::catch_up(m), SA1 => sa1::catch_up(m), GSU => gsu::catch_up(m), CX4 => cx4::catch_up(m), ST018 => arm::catch_up(m), _ => {} } }
/// The clock of the console is about to go back by `n`: the chips work until now, and theirs goes back too.
pub fn back(m: &mut Machine, n: u64) {
    events(m);
    match m.chips.kind { ST => m.chips.nec.back(n), SA1 => m.chips.sa1.back(n), GSU => m.chips.gsu.back(n), CX4 => m.chips.cx4.back(n), ST018 => m.chips.arm.back(n), _ => {} }
}
pub fn vector(m: &mut Machine, at: u32) -> Option<u32> { match m.chips.kind { SA1 => sa1::vector(m, at), GSU => gsu::vector(m, at), _ => None } }
pub fn rewritten(m: &mut Machine, at: usize) { if let Some(c) = &mut m.cores.sa1 { if c.jit.changed(at as u32) { m.chips.sa1.cpu.next = 0; } } gsu::rewritten(m, at); }
/// Code in a small memory of a chip, which has no page of its own: its place.
pub fn code(m: &Machine, pc: usize) -> Option<usize> { if m.chips.kind == SA1 && pc & 0x40_F800 == 0x3000 { Some(CHIP + (pc & 0x7FF)) } else { None } }
