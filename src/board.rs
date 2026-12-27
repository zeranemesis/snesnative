//! Cartridges built like no other: locks of pirate copies, several games chosen by a register, and files without a usable header.
use crate::{machine::{Header, Kind, Machine, SRAM}, nec};

/// Locks: a byte written comes back with its bits moved; four fixed bytes; a counter.
const SWAP: u8 = 1; const FIXED: u8 = 2; const COUNT: u8 = 3;
/// Several games: contests, where a menu starts each one, and a Korean collection.
const CAMPUS: u8 = 4; const POWERFEST: u8 = 5; const COLLECTION: u8 = 6;
/// Battery RAM where the games of the other kind have it.
const SIDE_RAM: u8 = 7;

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Board { pub kind: u8, select: u8, down: u8, shift: u8, since: u64, held: u8 }
impl Board { pub fn new(kind: u8) -> Board { Board { kind, select: 0, down: 0, shift: 0, since: 0, held: 0 } } }
impl Default for Board { fn default() -> Board { Board::new(0) } }

/// RAM of the prototypes whose header forgets to tell it.
pub const BIG: usize = 0x1_0000;
/// Length of a contest, in seconds.
const CONTEST: u64 = 360;

/// Puts right what the file itself does not tell. Gives the kind of board.
pub fn known(title: &str, rom: &mut Vec<u8>, h: &mut Header) -> u8 {
    let is = |l: &[&str]| l.iter().any(|n| title.starts_with(n));
    // Without a header, chips are not announced.
    if is(&["DSP1 Tech Demo"]) { (h.mode, h.chip) = (0x20, 3); }
    if is(&["SA1 Demonstration Program"]) { (h.kind, h.mode, h.chip, h.ram) = (Kind::Lo, 0x23, 0x34, 0x2000); }
    // Its first page waits for interrupts it never asked for: a loop of two seconds instead.
    if is(&["Attack of the PETSCII Robots (World) (Demo)"]) {
        if let Some(k) = rom.windows(7).position(|w| w == [0xA2, 0xD0, 2, 0xCB, 0xCA, 0xD0, 0xFC]) { rom.splice(k..k + 7, [0xCA, 0xD0, 0xFD, 0x3A, 0xD0, 0xFA, 0xEA]); }
    }
    if is(&["Star Fox 2 ("]) { h.ram = BIG; }
    // An accessory: what is there looks like a decompression chip.
    if is(&["Pro Action Replay"]) { h.chip = 0; }
    // The halves of this one were read in the wrong order.
    if is(&["Cassette Kensaki"]) && rom.len() == 0x10_0000 && rom[0x7FFC..0x7FFE] == [0; 2] { rom.rotate_left(0x8_0000); *h = crate::machine::header(rom); }
    // Made for a development station: its calls to the monitor, which is not there, come back at once.
    if is(&["Porky Pig's Haunted Holiday (USA) (Beta 2) (Subgames)"]) { for k in [0x7FF0, 0x7FF4] { if rom[k] == 0x5C { rom[k] = 0x40; } } }
    // Half banks laid out for the other map: put back in the order the program expects.
    if is(&["Pop'n TwinBee (Japan) (Beta 1)"]) && rom.len() == 0x10_0000 && h.kind == Kind::Hi {
        *rom = (0..32).map(|k| if k < 16 { 2 * k + 1 } else { 2 * k - 32 }).flat_map(|k| rom[k << 15..(k + 1) << 15].to_vec()).collect();
        *h = Header { kind: Kind::Lo, ..crate::machine::header(rom) };
    }
    if is(&["Gamars Puzzle"]) { h.ram = 0x2000; return SIDE_RAM; }
    if is(&["Nintendo Campus Challenge 1992", "Nintendo Challenge"]) && rom.len() == 0x1C_0000 { (h.kind, h.chip, h.ram) = (Kind::Lo, 5, 0x2000); return CAMPUS; }
    if is(&["PowerFest 94"]) && rom.len() == 0x24_0000 { (h.kind, h.chip, h.ram) = (Kind::Lo, 5, 0x2000); return POWERFEST; }
    if is(&["Super 20 Hab"]) { return COLLECTION; }
    if !title.contains("(Pirate)") { return 0; }
    // Every half bank is there twice: made for the map with whole banks.
    if rom.len() == 0x80_0000 && rom[..0x8000] == rom[0x8000..0x1_0000] { h.kind = Kind::Hi; }
    if is(&["Aladdin 2000", "Digimon Adventure", "King of Fighters", "Marvel Super Heroes vs", "Picachu", "Pokemon", "Soul Edge vs Samurai", "X-Men vs"]) { return SWAP; }
    // What its first lock answers is not known: the game goes on as if it had. The next ones are like the others.
    if is(&["Bug's Life"]) { if rom[0x4B2E..0x4B30] == [0xD0, 5] { rom[0x4B2E..0x4B30].fill(0xEA); } return SWAP; }
    if is(&["Soul Blade", "Dragon Ball Z - Final Bout", "Hercules"]) { return FIXED; }
    if is(&["Street Fighter EX Plus Alpha", "Tekken 2"]) { return COUNT; }
    0
}

/// Pages of the board, over the plain map.
pub fn map(m: &mut Machine) {
    let (kind, select) = (m.chips.board.kind, m.chips.board.select as usize);
    if kind == 0 { return; }
    for bank in 0..256usize {
        if matches!(bank, 0x7E | 0x7F) { continue; }
        let low = bank & 0x40 == 0;
        for at in (0..0x10000usize).step_by(0x2000) {
            if low && at < 0x6000 { continue; }
            let (b, half) = (bank & 0x7F, at & 0x7FFF);
            match kind {
                // The lock is wherever the game is not.
                SWAP => if bank >= 0x80 || !low && m.rom.len() <= 0x20_0000 { m.page_none(bank, at); } else if select & 0xC0 == 0x80 && at >= 0x8000 { m.page_rom(bank, at, (select & 0x3F) << 15 | half); },
                FIXED | COUNT => if bank >= 0x80 && at >= 0x8000 { m.page_none(bank, at); },
                SIDE_RAM => if low && at == 0x6000 && bank & 0x20 != 0 { m.page_ram(bank, at, SRAM, 0, 0x2000); },
                COLLECTION => if at >= 0x8000 { m.page_rom(bank, at, (select & 0x1F) + if select & 0xC0 == 0x80 { 0 } else { b } << 15 | half); },
                CAMPUS => {
                    let base = match select { 9 => 0x4_0000, 5 => 0xC_0000, 3 => 0x14_0000, _ => 0 };
                    if at < 0x8000 { if b == 0x70 { m.page_ram(bank, at, SRAM, 0, 0x2000); } else { m.page_none(bank, at); } }
                    else if bank >= 0x80 || base == 0 { m.page_rom(bank, at, (b & 7) << 15 | half); }
                    else if base == 0x14_0000 && low && bank >= 0x20 { m.page_none(bank, at); }
                    else { m.page_rom(bank, at, base + ((b & 15) << 15 | half)); }
                }
                _ => {
                    let (base, size, whole) = match select { 9 => (0x4_0000, 0x8_0000, false), 0xC => (0xC_0000, 0x8_0000, true), 0xA => (0x14_0000, 0x10_0000, false), _ => (0, 0x4_0000, false) };
                    if !low { m.page_rom(bank, at, base + (((bank & 0x3F) << 16 | at) & (size - 1))); }
                    else if at == 0x6000 { if bank & 0x20 != 0 { m.page_ram(bank, at, SRAM, 0, 0x2000); } else { m.page_none(bank, at); } }
                    else if bank & 0x20 != 0 { m.page_rom(bank, at, (bank & 7) << 15 | half); }
                    else { m.page_rom(bank, at, base + (if whole { (bank & 0x1F) << 16 | at } else { (bank & 0x1F) << 15 | half } & (size - 1))); }
                }
            }
        }
    }
}
fn swapped(v: u8) -> u8 { [5, 4, 3, 2, 1, 7, 6, 0].iter().enumerate().fold(0, |o, (k, &from)| o | (v >> from & 1) << k) }

/// Bit 1: the contest is over.
fn state(m: &Machine) -> u8 { let b = &m.chips.board; ((b.since != 0 && m.io.frame - b.since >= CONTEST * 60) as u8) << 1 }

pub fn read(m: &mut Machine, at: u32) -> Option<u8> {
    let (bank, a) = (at as usize >> 16, at as usize & 0xFFFF);
    match m.chips.board.kind {
        SWAP if bank >= 0x40 => Some(swapped(m.chips.board.held)),
        FIXED if bank >= 0x80 && bank < 0xC0 && a >= 0x8000 => Some([0x55, 0x0F, 0xAA, 0xF0][a & 3]),
        COUNT if bank >= 0x80 && bank < 0xC0 && a & 0xF800 == 0x8000 => count(m, a),
        CAMPUS if bank == 0xC0 => Some(state(m)),
        CAMPUS if (0x20..0x40).contains(&bank) && a >= 0x8000 => Some(if a & 0x4000 != 0 { nec::status(m) } else { nec::read(m) }),
        POWERFEST if bank == 0x10 && a & 0xE000 == 0x6000 => Some(state(m)),
        POWERFEST if bank & 0x7F < 0x10 && a & 0xE000 == 0x6000 => Some(if a & 0x1000 != 0 { nec::status(m) } else { nec::read(m) }),
        _ => None,
    }
}
/// A game written for the lock finds the number it left there moved by one, or doubled, or halved.
fn count(m: &mut Machine, a: usize) -> Option<u8> {
    let b = &mut m.chips.board;
    let n = b.held & 15;
    match a >> 8 & 7 {
        0 => { (b.held, b.down, b.shift) = (0, 0, 0); }
        1 => return Some(match (b.shift, b.down) { (0, 0) => n + 1, (0, _) => n.wrapping_sub(1), (_, 0) => n << 1, _ => n >> 1 }),
        k @ 2..=5 => b.held |= 1 << (k - 2),
        6 => b.down = 1,
        _ => b.shift = 1,
    }
    None
}
pub fn write(m: &mut Machine, at: u32, v: u8) {
    let (bank, a) = (at as usize >> 16, at as usize & 0xFFFF);
    match m.chips.board.kind {
        // One of them shows the same piece in every bank for a while.
        SWAP if bank >= 0xC0 => select(m, v),
        SWAP => m.chips.board.held = v,
        COUNT if bank >= 0x80 && bank < 0xC0 && a & 0xF800 == 0x8000 => { count(m, a); }
        COLLECTION if a >= 0x8000 => select(m, v & 0xDF),
        CAMPUS if bank == 0xE0 => select(m, v),
        CAMPUS if (0x20..0x40).contains(&bank) && a >= 0x8000 => if a & 0x4000 == 0 { nec::write(m, v) },
        POWERFEST if bank == 0x20 && a & 0xE000 == 0x6000 => select(m, v),
        POWERFEST if bank & 0x7F < 0x10 && a & 0xE000 == 0x6000 => if a & 0x1000 == 0 { nec::write(m, v) },
        _ => {}
    }
}
fn select(m: &mut Machine, v: u8) {
    let b = &mut m.chips.board;
    b.select = v;
    if v == 9 { b.since = m.io.frame.max(1); }
    m.remap();
    m.jit.forget(|_| true);
    m.cpu.next = 0;
}

#[test]
fn locks_and_pieces() {
    let mut rom: Vec<u8> = (0..0x2_0000usize).map(|k| (k >> 15) as u8).collect();
    rom[0x7FFC..0x7FFE].copy_from_slice(&[0, 0x80]);
    let new = |title| crate::machine::Console::new(rom.clone(), title, &|_| None).unwrap();
    let mut c = new("King of Fighters (Pirate)");
    for (v, back) in [(0x28, 5), (2, 0x10), (0xFF, 0xFF), (1, 0x80)] { c.poke(0x88_8C89, v); assert_eq!(c.peek(0x80_8B8A), back); }
    c.poke(0xC0_8000, 0x82);
    let d = c.save();
    assert_eq!((c.peek(0x00_9000), c.peek(0x01_9000)), (2, 2));
    c.poke(0xC0_8000, 0);
    assert_eq!((c.peek(0x00_9000), c.peek(0x01_9000)), (0, 1));
    c.load(&d).unwrap();
    assert_eq!(c.peek(0x01_9000), 2);
    let mut c = new("Tekken 2 (Pirate)");
    let mut go = |l: &[u32]| l.iter().map(|a| c.peek(0x80_8000 | a << 8)).last().unwrap();
    assert_eq!([go(&[0, 2, 3, 1]), go(&[0, 4, 6, 1]), go(&[0, 3, 7, 1]), go(&[0, 3, 7, 6, 1])], [4, 3, 4, 1]);
}
