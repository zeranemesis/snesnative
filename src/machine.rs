//! The console around its processors: memory map, registers, transfers, and the clock that drives everything.
use crate::lang::tr;
use crate::{asm::Asm, board, chips::{self, Chips}, cpu::{self, Bus, Cpu, Map}, jit::Jit, msu::Msu, ppu::{Ppu, Screen}, spc::{self, Spc}};
use std::alloc::{alloc_zeroed, dealloc, handle_alloc_error, Layout};

// Places in `mem`.
pub const SRAM: usize = 0x20000;
pub const SRAM_SIZE: usize = 0x40000;
/// Small memories of the chips.
pub const CHIP: usize = 0x60000;
pub const ARAM: usize = 0x70000;
const MEM: usize = 0x80000;

const LINE: u64 = 1364;
/// Clock, within a line, of the end of its picture, where registers fed line by line change.
const EDGE: u64 = 1104;
const NEVER: u64 = u64::MAX;

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct Channel { regs: [u8; 16], on: u8, send: u8 }
impl Channel {
    fn word(&self, at: usize) -> u16 { self.regs[at] as u16 | (self.regs[at + 1] as u16) << 8 }
    fn set(&mut self, at: usize, v: u16) { self.regs[at] = v as u8; self.regs[at + 1] = (v >> 8) as u8; }
    /// Takes an address and moves it forward, within its bank.
    fn next(&mut self, at: usize) -> u32 { let v = self.word(at); self.set(at, v.wrapping_add(1)); v as u32 }
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct Io {
    pub frame: u64, pub line_at: u64, pub v: u16,
    /// Next step of the picture, and whether it is the end of a line; next interrupt of the timer.
    ev_at: u64, edge: u8, irq_at: u64,
    pub enable: u8, port: u8, htime: u16, vtime: u16, pub memsel: u8,
    mul: u8, div: u16, quotient: u16, product: u16,
    nmi: u8, irq: u8, hdma: u8, dma: [Channel; 8],
    wram_at: u32, pads_at: u64, joy: [u16; 4], shift: [u32; 2], strobe: u8,
    pub pal: u8, pub mouse_speed: u8,
    /// Which of two chained guns answers: they take turns.
    gun: u8,
}

/// What the player does: buttons of each pad (B Y Select Start, arrows, A X L R from bit 15 down), mouse and light gun.
#[derive(Clone, Copy, Default)]
pub struct Input { pub pads: [u16; 5], pub mouse: (i32, i32), pub aim: (i32, i32), pub buttons: u8 }
/// Plugged in each port.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Device { Pad, Mouse, Tap, Scope, Justifier, Rifle, Nothing }

#[repr(C)]
pub struct Machine {
    /// Everything the processors can write and run: work RAM, cartridge RAM, sound RAM.
    pub mem: [u8; MEM],
    /// Must follow `mem`: where code was translated from.
    pub marks: [u8; MEM],
    pub cpu: Cpu, pub spc: Spc, pub ppu: Ppu, pub io: Io, pub chips: Chips,
    // Below: nothing that a saved state holds.
    pub map: Map,
    /// Cartridge RAM smaller than a page: its place plus one.
    small: [u32; 2048],
    pub rom: Vec<u8>, pub ram_size: usize, pub battery: bool, pub kind: Kind,
    pub jit: Jit, pub bus: Bus, pub spc_core: spc::Core, pub cores: chips::Cores,
    pub screen: Screen, pub input: Input, pub ports: [Device; 2],
    /// Blocks translated before the game started.
    pub ahead: usize,
    /// Without slowdowns: before each vertical blank the processor gets the time of a whole picture more, while the rest of the console waits.
    pub extra: bool,
    /// That time while it runs, 0 otherwise: never between two pictures.
    held: u64,
    /// Times the game looked at the sound side meanwhile, and whether that made it end early.
    asked: u8, spent: bool,
    /// When it last wrote there.
    told: u64,
    pub title: String, pub msu: Msu,
    /// Cheat codes: places of the cartridge with their other byte, and bytes put in memory before each picture.
    pub patches: Vec<(usize, u8)>, pub pokes: Vec<(u32, u8)>,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind { Lo, Hi, ExHi, ExLo }

/// A machine in memory that never moves: the native code holds its addresses.
pub struct Console(*mut Machine);
unsafe impl Send for Console {}
impl std::ops::Deref for Console { type Target = Machine; fn deref(&self) -> &Machine { unsafe { &*self.0 } } }
impl std::ops::DerefMut for Console { fn deref_mut(&mut self) -> &mut Machine { unsafe { &mut *self.0 } } }
impl Drop for Console { fn drop(&mut self) { unsafe { std::ptr::drop_in_place(self.0); dealloc(self.0 as *mut u8, Layout::new::<Machine>()); } } }

pub struct Header { pub at: usize, pub kind: Kind, pub mode: u8, pub chip: u8, pub sub: u8, pub ram: usize, pub pal: bool }

/// The most likely header among the possible places.
pub fn header(rom: &[u8]) -> Header {
    let places = [(0x7FC0, Kind::Lo), (0xFFC0, Kind::Hi), (0x40_FFC0, Kind::ExHi), (0x40_7FC0, Kind::ExLo)];
    let score = |at: usize, kind: Kind| -> i32 {
        let Some(h) = rom.get(at..at + 0x40) else { return -99 };
        let mut s = 0;
        let (c, k) = (u16::from_le_bytes([h[0x1C], h[0x1D]]), u16::from_le_bytes([h[0x1E], h[0x1F]]));
        if c ^ k == 0xFFFF && c != 0 && k != 0 { s += 8; }
        let m = h[0x15] & !0x10;
        s += match (kind, m) { (Kind::Lo, 0x20 | 0x22 | 0x23) | (Kind::Hi, 0x21 | 0x2A) => 3, (Kind::ExHi, 0x25) => 9, (Kind::ExLo, 0x22 | 0x20) => 4, _ => 0 };
        let start = u16::from_le_bytes([h[0x3C], h[0x3D]]) as usize;
        if start < 0x8000 { s -= 8; } else {
            match rom[at & !0x7FFF | start & 0x7FFF] {
                0x78 | 0x18 | 0x38 | 0x9C | 0x4C | 0x5C => s += 6, 0xC2 | 0xE2 | 0xAD | 0xA9 | 0xA2 | 0xA0 | 0x20 | 0x22 | 0xEA | 0xD8 => s += 3,
                0x00 | 0xFF | 0xCC | 0x02 | 0xDB | 0x42 | 0x40 | 0x60 | 0x6B => s -= 8, _ => {}
            }
        }
        s + h[..21].iter().filter(|c| (32..127).contains(*c)).count() as i32 / 10 - matches!(kind, Kind::ExHi | Kind::ExLo) as i32
    };
    let (at, kind) = places.into_iter().rev().max_by_key(|&(a, k)| score(a, k)).unwrap();
    let h = |k: usize| rom.get(at + k).copied().unwrap_or(0);
    let valid = score(at, kind) >= 8;
    // A size that means nothing, on a cartridge that says it has some: the smallest.
    let ram = if !valid || h(0x18) == 0 { 0 } else if h(0x18) > 9 { if matches!(h(0x16), 1 | 2 | 4 | 5) { 0x800 } else { 0 } } else { 1024usize << h(0x18) };
    Header { at, kind, mode: h(0x15), chip: if valid { h(0x16) } else { 0 }, sub: if at > 0 { rom.get(at - 1).copied().unwrap_or(0) } else { 0 }, ram: ram.min(SRAM_SIZE), pal: valid && matches!(h(0x19), 2..=12) }
}
/// Where address `a` falls in a ROM of any size: the largest power of two first, the rest repeats after it.
pub fn mirror(mut a: usize, size: usize) -> usize {
    if size == 0 { return 0; }
    let mut base = 0;
    let (mut size, mut mask) = (size, size.next_power_of_two().max(a.next_power_of_two()));
    while a >= size {
        while a & mask == 0 { mask >>= 1; }
        a -= mask;
        if size > mask { size -= mask; base += mask; }
        mask >>= 1;
    }
    base + a
}

extern "win64" fn read_slow(m: *mut Machine, at: u32) -> u32 { unsafe { (*m).read(at) as u32 } }
extern "win64" fn write_slow(m: *mut Machine, at: u32, v: u32) { unsafe { (*m).write(at, v as u8) } }
/// A marked byte was just written.
pub extern "win64" fn changed(m: *mut Machine, host: usize) { unsafe { (*m).rewritten(host - &raw const (*m).mem as usize); } }

impl Console {
    /// `firmware` finds the program of a chip by its name.
    pub fn new(mut rom: Vec<u8>, title: &str, firmware: &dyn Fn(&str) -> Option<Vec<u8>>) -> Result<Console, String> {
        // Copiers used to add 512 bytes in front.
        if rom.len() % 1024 == 512 { rom.drain(..512); }
        if rom.len() < 0x2000 { return Err(tr("FICHIER TROP PETIT", "FILE TOO SMALL").into()); }
        let mut h = header(&rom);
        let board = board::known(title, &mut rom, &mut h);
        rom.resize(rom.len().next_multiple_of(0x2000), 0xFF);
        // Smaller than the space of a bank: repeated, so that a page is always whole.
        unsafe {
            let layout = Layout::new::<Machine>();
            let p = alloc_zeroed(layout) as *mut Machine;
            if p.is_null() { handle_alloc_error(layout); }
            let state = &raw mut (*p).cpu as usize;
            let mut jit = Jit::new(state, p as usize, &raw mut (*p).map as usize, cpu::KEY_AT, cpu::CYC_AT, 1);
            let bus = Bus::new(&mut jit, 6, read_slow, write_slow, changed);
            (&raw mut (*p).jit).write(jit);
            (&raw mut (*p).bus).write(bus);
            (&raw mut (*p).spc_core).write(spc::Core::new(p));
            (&raw mut (*p).cores).write(chips::Cores::default());
            (&raw mut (*p).screen).write(Screen::new());
            (&raw mut (*p).rom).write(rom);
            (&raw mut (*p).title).write(title.into());
            (&raw mut (*p).msu).write(Msu::default());
            (&raw mut (*p).patches).write(vec![]);
            (&raw mut (*p).pokes).write(vec![]);
            (&raw mut (*p).ports).write([Device::Pad; 2]);
            (&raw mut (*p).kind).write(h.kind);
            (&raw mut (*p).ppu).write(Ppu::new());
            (&raw mut (*p).spc).write(Spc::new());
            let mut c = Console(p);
            let m = &mut *c;
            m.ram_size = h.ram;
            m.battery = matches!(h.chip & 15, 2 | 5 | 6 | 9 | 10) && h.ram > 0;
            // The header knows the country, and so do file names when it does not.
            let european = ["(Europe", "(PAL", "(Germany", "(France", "(Spain", "(Italy", "(Sweden", "(Australia", "(Netherlands", "(Scandinavia"].iter().any(|k| title.contains(k)) && !title.contains("USA") && !title.contains("NTSC");
            m.io.pal = (h.pal && !title.contains("(USA)") && !title.contains("NTSC") || european) as u8;
            // These only start on the console of the other region.
            if title == "ClayFighter (USA) (Beta 2)" { m.io.pal = 1; } else if title == "Kick Off 3 - European Challenge (Europe) (Beta 3)" || title.starts_with("Kevin Keegan's Player Manager (Europe) (Beta") || title.starts_with("Maru's Quest") || title.starts_with("Mario's Super Picross") { m.io.pal = 0; }
            // This one stops when it finds an ordinary pad there.
            if title.starts_with("Ganso Pachinko Ou") { m.ports[1] = Device::Nothing; }
            // Games written on other machines, which take empty memory for granted.
            let empty = title.starts_with("Cute Angela") || title == "Astrohawk (World) (Beta) (Unl)" || title == "Star Fox 2 (Japan) (Beta 1)";
            m.mem[..SRAM].fill(if empty { 0 } else { 0x55 });
            m.chips.board.kind = board;
            m.mem[SRAM..CHIP].fill(0xFF);
            chips::plug(m, &h, firmware)?;
            m.reset();
            Ok(c)
        }
    }
}

impl Machine {
    /// The reset button. Memory stays.
    pub fn reset(&mut self) {
        let pal = self.io.pal;
        (self.held, self.spent) = (0, false);
        self.io = Io { pal, port: 0xFF, irq_at: NEVER, ev_at: EDGE, ..Io::default() };
        for c in &mut self.io.dma { c.regs = [0xFF; 16]; }
        self.ppu = Ppu::new();
        self.ppu.pal = pal;
        self.spc = Spc::new();
        self.mem[ARAM..].fill(0);
        let ran = self.cpu.cyc;
        self.cpu = Cpu { s: 0x1FF, i: 1, zv: 1, io: 6, ..Cpu::default() };
        chips::reset(self, ran);
        self.remap();
        let start = self.peek(0xFFFC) as u32 | (self.peek(0xFFFD) as u32) << 8;
        self.cpu.key = start | cpu::E | cpu::M | cpu::X8;
        self.jit.flush();
        self.spc_core.jit.flush();
        self.marks.fill(0);
        self.explore();
    }

    // ---- Memory map ----
    fn page(&mut self, bank: usize, at: usize, rd: usize, wr: usize, small: u32) {
        let p = bank << 3 | at >> 13;
        let base = p << 13;
        self.map.rd[p] = if rd == 0 { 0 } else { rd.wrapping_sub(base) };
        self.map.wr[p] = if wr == 0 { 0 } else { wr.wrapping_sub(base) };
        self.small[p] = small;
    }
    pub fn page_rom(&mut self, bank: usize, at: usize, from: usize) {
        let o = mirror(from & !0x1FFF, self.rom.len());
        let host = self.rom.as_ptr() as usize + o;
        self.page(bank, at, host, 0, 0);
    }
    /// `size`: of the memory, which repeats.
    pub fn page_ram(&mut self, bank: usize, at: usize, base: usize, from: usize, size: usize) {
        if size == 0 { return self.page(bank, at, 0, 0, 0); }
        if size < 0x2000 { return self.page(bank, at, 0, 0, (base + (from & (size - 1) & !0x1FFF)) as u32 + 1); }
        let host = self.mem.as_ptr() as usize + base + (from & (size - 1) & !0x1FFF);
        self.page(bank, at, host, host, 0);
    }
    pub fn page_none(&mut self, bank: usize, at: usize) { self.page(bank, at, 0, 0, 0); }

    pub fn remap(&mut self) {
        let size = self.ram_size;
        // The two cartridges with a slot for a memory pack cross their banks.
        let slot = self.kind == Kind::Lo && self.rom.len() == 0x30_0000 && self.rom[0x7FB2] == b'Z' && self.rom[0x7FB0..0x7FB2] != [0, 0];
        for bank in 0..256usize {
            let low = bank & 0x40 == 0;
            for at in (0..0x10000usize).step_by(0x2000) {
                let p = bank << 3 | at >> 13;
                let fast = if bank >= 0x80 && self.io.memsel & 1 != 0 { 6 } else { 8 };
                self.map.speed[p] = (match (low, at) { (true, 0x2000 | 0x4000) => 6, (true, 0 | 0x6000) => 8, _ => fast }) as u8;
                if matches!(bank, 0x7E | 0x7F) { self.page_ram(bank, at, 0, (bank & 1) << 16 | at, 0x20000); continue; }
                if low && at == 0 { self.page_ram(bank, 0, 0, 0, 0x20000); continue; }
                if low && at < 0x6000 { self.page_none(bank, at); continue; }
                let half = (bank & 0x7F) << 15 | at & 0x7FFF;
                let full = (bank & 0x3F) << 16 | at;
                match self.kind {
                    Kind::Lo if slot && bank >= 0x80 && (low && at >= 0x8000 || !low && bank < 0xF0) => {
                        if low { self.page_rom(bank, at, (if bank & 0x20 == 0 { 0x20_0000 } else { 0x10_0000 }) + (half & 0xF_FFFF)); } else { self.page_none(bank, at); }
                    }
                    Kind::Lo | Kind::ExLo => {
                        if at >= 0x8000 || !low && (bank & 0x7F < 0x70 || size == 0) { self.page_rom(bank, at, if self.kind == Kind::ExLo && bank < 0x80 { half + 0x40_0000 } else { half }); }
                        else if !low { self.page_ram(bank, at, SRAM, (bank & 15) << 15 | at, size); }
                        else { self.page_none(bank, at); }
                    }
                    Kind::Hi | Kind::ExHi => {
                        if low && at < 0x8000 { if bank & 0x20 != 0 || self.kind == Kind::ExHi { self.page_ram(bank, at, SRAM, (bank & 0x1F) << 13, size); } else { self.page_none(bank, at); } }
                        else { self.page_rom(bank, at, if self.kind == Kind::ExHi && bank < 0x80 { full + 0x40_0000 } else { full }); }
                    }
                }
            }
        }
        chips::map(self);
        board::map(self);
    }

    /// A byte as the processor would read it, without waiting. Registers do react.
    pub fn peek(&mut self, at: u32) -> u8 {
        let p = self.map.rd[at as usize >> 13];
        if p != 0 { unsafe { *(p.wrapping_add(at as usize) as *const u8) } } else { self.read(at) }
    }
    pub fn poke(&mut self, at: u32, v: u8) {
        let p = self.map.wr[at as usize >> 13];
        if p == 0 { return self.write(at, v); }
        self.store(p.wrapping_add(at as usize).wrapping_sub(self.mem.as_ptr() as usize), v);
    }
    /// Writes in `mem`, where code may have come from.
    pub fn store(&mut self, at: usize, v: u8) {
        self.mem[at] = v;
        if self.marks[at] != 0 { self.rewritten(at); }
    }
    pub fn rewritten(&mut self, at: usize) {
        if self.marks[at] & 1 != 0 && self.jit.changed(at as u32) { self.cpu.next = 0; }
        if self.marks[at] & 16 != 0 { crate::sa1::told(self); }
        if self.marks[at] & 10 != 0 { chips::rewritten(self, at); }
        if self.marks[at] & 4 != 0 { self.spc_core.jit.changed(at as u32); self.spc.kick(); }
        self.marks[at] = 0;
    }

    // ---- Registers ----
    fn sound_time(&self) -> u64 { (if self.held != 0 { self.io.line_at + LINE - self.held } else { self.cpu.cyc }) * 128_000 / if self.io.pal != 0 { 2_660_171 } else { 2_684_659 } }
    fn sync_sound(&mut self) { let t = self.sound_time(); unsafe { spc::run(self, t); } }
    fn dot(&self) -> i32 { (self.cpu.cyc.saturating_sub(self.io.line_at) / 4) as i32 }

    fn read(&mut self, at: u32) -> u8 {
        let (bank, a) = (at >> 16, at & 0xFFFF);
        let small = self.small[at as usize >> 13];
        if small != 0 { return self.mem[small as usize - 1 + (at as usize & (self.ram_size - 1) & 0x1FFF)]; }
        // The last byte seen on the bus is most often the end of the instruction.
        let open = (if self.cpu.far != 0 { bank } else { a >> 8 }) as u8;
        if bank & 0x40 != 0 || a >= 0x6000 { return chips::read(self, at).unwrap_or(open); }
        // What falls due during the instruction shows at once, though an interrupt waits for its end.
        if matches!(a, 0x4210..=0x4212 | 0x2137 | 0x213C..=0x213F) && self.cpu.cyc >= self.io.ev_at.min(self.io.irq_at) { self.events(); self.cpu.next = 0; }
        match a {
            0x2000..=0x2007 => self.msu.read(a).unwrap_or(open),
            0x2137 => { if self.io.port & 0x80 != 0 { let (h, v) = (self.dot().min(340) as u16, self.io.v); self.ppu.latch(h, v); } open }
            0x2100..=0x213F => self.ppu.read_on(a as u8, open, &mut self.screen),
            0x2140..=0x217F => { self.heard(1); self.sync_sound(); self.spc.sent(a as usize & 3, self.sound_time()) }
            0x2180 => { let v = self.mem[self.io.wram_at as usize]; self.io.wram_at = (self.io.wram_at + 1) & 0x1FFFF; v }
            0x4016 | 0x4017 => { self.cpu.cyc += 6; self.serial(a as usize & 1) }
            0x4210 => { let v = self.io.nmi << 7 | open & 0x70 | 2; self.io.nmi = 0; v }
            0x4211 => { let v = self.io.irq << 7 | open & 0x7F; self.io.irq = 0; self.cpu.line &= !1; v }
            0x4212 => {
                let h = self.cpu.cyc - self.io.line_at.min(self.cpu.cyc);
                ((self.io.v > self.ppu.height()) as u8) << 7 | ((h < 4 || h >= 1096) as u8) << 6 | open & 0x3E | (self.io.enable & 1 != 0 && self.cpu.cyc < self.io.pads_at) as u8
            }
            0x4213 => self.io.port,
            0x4214 => self.io.quotient as u8, 0x4215 => (self.io.quotient >> 8) as u8, 0x4216 => self.io.product as u8, 0x4217 => (self.io.product >> 8) as u8,
            0x4218..=0x421F => { let k = a as usize - 0x4218; (self.io.joy[k / 2] >> (k % 2 * 8)) as u8 }
            0x4300..=0x437F => self.io.dma[a as usize >> 4 & 7].regs[a as usize & 15],
            _ => chips::read(self, at).unwrap_or(open),
        }
    }

    fn write(&mut self, at: u32, v: u8) {
        let (bank, a) = (at >> 16, at & 0xFFFF);
        let small = self.small[at as usize >> 13];
        if small != 0 { return self.store(small as usize - 1 + (at as usize & (self.ram_size - 1) & 0x1FFF), v); }
        if bank & 0x40 != 0 || a >= 0x6000 { return chips::write(self, at, v); }
        match a {
            0x2100..=0x213F => self.ppu_write(a as u8, v),
            0x2140..=0x217F => { self.heard(5); self.told = self.cpu.cyc; let now = self.sound_time();
                // The sound side reads its ports in the last cycle of an instruction: one that has just begun sees this.
                unsafe { spc::run(self, now.saturating_sub(1)); }
                self.spc.receive(a as usize & 3, v, now);
            }
            0x2000..=0x2007 => self.msu.write(a, v),
            0x2180 => { let w = self.io.wram_at as usize; self.store(w, v); self.io.wram_at = (self.io.wram_at + 1) & 0x1FFFF; }
            0x2181..=0x2183 => { let k = (a - 0x2181) * 8; self.io.wram_at = (self.io.wram_at & !(255 << k) | (v as u32) << k) & 0x1FFFF; }
            0x4016 => {
                self.cpu.cyc += 6;
                if self.io.strobe != 0 && v & 1 == 0 { self.latch_pads(); }
                self.io.strobe = v & 1;
            }
            0x4200 => {
                let old = std::mem::replace(&mut self.io.enable, v);
                if v & !old & 0x80 != 0 && self.io.nmi != 0 { self.cpu.nmi = 2; self.cpu.next = 0; }
                if v & 0x30 == 0 { self.io.irq = 0; self.cpu.line &= !1; }
                if (v ^ old) & 0x30 != 0 { self.plan_irq(); }
            }
            0x4201 => {
                if self.io.port & !v & 0x80 != 0 { let (h, v) = (self.dot().min(340) as u16, self.io.v); self.ppu.latch(h, v); }
                self.io.port = v;
            }
            0x4202 => self.io.mul = v,
            0x4203 => { self.io.product = self.io.mul as u16 * v as u16; self.io.quotient = v as u16; }
            0x4204 => self.io.div = self.io.div & 0xFF00 | v as u16,
            0x4205 => self.io.div = self.io.div & 255 | (v as u16) << 8,
            0x4206 => { let d = self.io.div; (self.io.quotient, self.io.product) = if v == 0 { (0xFFFF, d) } else { (d / v as u16, d % v as u16) }; }
            0x4207..=0x420A => {
                let t = if a < 0x4209 { &mut self.io.htime } else { &mut self.io.vtime };
                let old = *t;
                *t = if a & 1 != 0 { *t & 0x100 | v as u16 } else { *t & 255 | (v as u16 & 1) << 8 };
                if *t != old { self.plan_irq(); }
            }
            0x420B => { if v != 0 { self.dma(v); } }
            0x420C => self.io.hdma = v,
            0x420D => if (v ^ self.io.memsel) & 1 != 0 {
                self.io.memsel = v & 1;
                let s = if v & 1 != 0 { 6 } else { 8 };
                for p in 0x80 << 3..0x800 { if p & 0x200 != 0 || p & 4 != 0 { self.map.speed[p] = s; } }
                self.cpu.next = 0;
            },
            0x4300..=0x437F => self.io.dma[a as usize >> 4 & 7].regs[a as usize & 15] = v,
            _ => chips::write(self, at, v),
        }
    }

    fn ppu_write(&mut self, r: u8, v: u8) {
        // Registers that change nothing on screen, or that already hold this value, do not cut the line.
        if self.io.v > 0 && self.io.v <= self.ppu.height() && !matches!(r, 0x02..=0x04 | 0x15..=0x17 | 0x21) && (matches!(r, 0x0D..=0x14 | 0x18..=0x22 | 0x32) || self.ppu.raw[r as usize] != v) {
            let x = self.dot() - 22;
            if x > 0 { self.ppu.touch(x, &mut self.screen); }
        }
        self.ppu.write_on(r, v, &mut self.screen);
    }

    // ---- Controllers ----
    fn latch_pads(&mut self) { self.io.shift = [0; 2]; self.io.gun ^= 1; }
    /// Whether a light gun looks at the screen. The other button of the Justifier fires beside it, which reloads.
    fn sees(&self) -> bool { match self.ports[1] { Device::Scope | Device::Rifle => true, Device::Justifier => self.io.gun == 0 && self.input.buttons & 0x40 == 0, _ => false } }
    /// Bit `n` sent by port `p` since the last latch.
    fn bit(&mut self, p: usize, n: u32) -> u8 {
        let pad = |b: u16| if n < 16 { (b >> (15 - n) & 1) as u8 } else { 1 };
        match self.ports[p] {
            Device::Pad => pad(self.input.pads[p]),
            Device::Nothing => 0,
            Device::Tap => {
                // The other half is chosen by the programmable output.
                let k = if self.io.port & 0x80 != 0 { 1 } else { 3 };
                pad(self.input.pads[k]) | pad(self.input.pads[k + 1]) << 1
            }
            Device::Mouse => {
                let axis = |v: i32| ((v < 0) as u32) << 7 | v.unsigned_abs().min(127);
                let w = 1u32 << 16 | (self.input.buttons as u32 & 3) << 22 | (self.io.mouse_speed as u32) << 20;
                let w = w | axis(self.input.mouse.1) << 8 | axis(self.input.mouse.0);
                if n < 32 { ((w & 0xFF_FFFF) >> (31 - n) & 1) as u8 } else { 1 }
            }
            Device::Scope => {
                // Fire, cursor, turbo, pause, 0, 0, off screen, noise, then ones.
                let out = !(0..256).contains(&self.input.aim.0) || !(0..240).contains(&self.input.aim.1);
                if n < 8 { ((self.input.buttons & 0xF0 | (out as u8) << 1) >> (7 - n)) & 1 } else { 1 }
            }
            Device::Justifier => {
                // Its name, triggers of both guns, their start buttons, the gun that sees the screen now.
                let b = self.input.buttons as u32;
                let w = 0x000E_5500 | ((b & 0xC0 != 0) as u32) << 7 | ((b & 0x30 != 0) as u32) << 5 | (self.io.gun as u32) << 3;
                if n < 32 { (w >> (31 - n) & 1) as u8 } else { 1 }
            }
            Device::Rifle => (self.input.buttons & 0xC0 != 0) as u8,
        }
    }
    fn serial(&mut self, p: usize) -> u8 {
        let fixed = if p == 1 { 0x1C } else { 0 };
        if self.io.strobe != 0 {
            // A latched mouse changes its speed when read; a multitap answers with its presence.
            return match self.ports[p] { Device::Mouse => { self.io.mouse_speed = (self.io.mouse_speed + 1) % 3; 0 } Device::Tap => 2 | fixed, _ => self.bit(p, 0) | fixed };
        }
        let n = self.io.shift[p];
        self.io.shift[p] = n.saturating_add(1);
        self.bit(p, n) | fixed
    }
    fn auto_read(&mut self) {
        self.latch_pads();
        for p in 0..2 {
            let mut w = [0u16; 2];
            for n in 0..16 { let b = self.bit(p, n); w[0] = w[0] << 1 | b as u16 & 1; w[1] = w[1] << 1 | b as u16 >> 1; }
            self.io.shift[p] = 16;
            self.io.joy[p] = w[0];
            self.io.joy[p + 2] = w[1];
        }
    }

    // ---- Transfers ----
    /// Transfers start on a multiple of 8 clocks and give the processor back after a whole number of its cycles.
    fn pause(&mut self, clocks: u64) {
        let n = 8 - self.cpu.cyc % 8 + clocks;
        let cycle = if self.cpu.key & cpu::FAST != 0 && self.cpu.key & 0x80_0000 != 0 { 6 } else { 8 };
        self.cpu.cyc += n + cycle - n % cycle;
    }
    fn dma(&mut self, channels: u8) {
        let mut clocks = 8;
        for k in 0..8 {
            if channels >> k & 1 == 0 { continue; }
            let c = self.io.dma[k];
            let (control, to) = (c.regs[0], c.regs[1]);
            let (mut at, bank) = (c.word(2), (c.regs[4] as u32) << 16);
            let step = match control >> 3 & 3 { 0 => 1u16, 2 => 0xFFFF, _ => 0 };
            let n = if c.word(5) == 0 { 0x10000 } else { c.word(5) as u32 };
            chips::transfer(self, k, bank | at as u32, n, control & 8 != 0);
            for i in 0..n {
                let b = to.wrapping_add(PATTERN[control as usize & 7][i as usize & 3]);
                match self.cores.feed.get(i as usize) {
                    Some(&v) => if b < 0x40 { self.ppu_write(b, v); } else { self.write(0x2100 | b as u32, v); },
                    None => self.move_byte(bank | at as u32, b, control & 0x80 != 0),
                }
                at = at.wrapping_add(step);
            }
            self.cores.feed.clear();
            let c = &mut self.io.dma[k];
            c.set(2, at);
            c.set(5, 0);
            clocks += 8 + n as u64 * 8;
        }
        self.pause(clocks);
        if self.cpu.cyc >= self.io.ev_at.min(self.io.irq_at) { self.cpu.late = 1; }
    }
    /// One byte between the two buses.
    #[inline]
    fn move_byte(&mut self, a: u32, b: u8, back: bool) {
        // Registers of the console cannot be reached from this side.
        let closed = a & 0x40_0000 == 0 && matches!(a & 0xFFFF, 0x2100..=0x21FF | 0x4000..=0x43FF);
        if back {
            let v = self.read(0x2100 | b as u32);
            if !closed { self.poke(a, v); }
        } else {
            let v = if closed { 0 } else { self.peek(a) };
            // RAM to RAM does not work.
            if b == 0x80 && (a >> 17 == 0x3F || a & 0x40_E000 == 0) { return; }
            if b < 0x40 { self.ppu_write(b, v); } else { self.write(0x2100 | b as u32, v); }
        }
    }
    fn hdma_line(&mut self, k: usize) {
        let bank = (self.io.dma[k].regs[4] as u32) << 16;
        let at = self.io.dma[k].next(8);
        let n = self.peek(bank | at);
        let c = &mut self.io.dma[k];
        c.regs[10] = n;
        c.send = 1;
        if c.regs[0] & 0x40 != 0 {
            let (lo, hi) = (self.io.dma[k].next(8), self.io.dma[k].next(8));
            let w = self.peek(bank | lo) as u16 | (self.peek(bank | hi) as u16) << 8;
            self.io.dma[k].set(5, w);
        }
        if n == 0 { self.io.dma[k].on = 0; }
    }
    fn hdma_start(&mut self) {
        for k in 0..8 {
            self.io.dma[k].on = 1;
            self.io.dma[k].send = 0;
            if self.io.hdma >> k & 1 == 0 { continue; }
            let w = self.io.dma[k].word(2);
            self.io.dma[k].set(8, w);
            self.hdma_line(k);
            self.cpu.cyc += 16;
        }
    }
    fn hdma_run(&mut self) {
        if self.io.hdma == 0 { return; }
        let mut clocks = 8;
        for k in 0..8 {
            if self.io.hdma >> k & 1 == 0 || self.io.dma[k].on == 0 { continue; }
            let control = self.io.dma[k].regs[0];
            clocks += 8;
            if self.io.dma[k].send != 0 {
                for i in 0..[1, 2, 2, 4, 4, 4, 2, 4][control as usize & 7] {
                    let c = &mut self.io.dma[k];
                    let a = if control & 0x40 != 0 { (c.regs[7] as u32) << 16 | c.next(5) } else { (c.regs[4] as u32) << 16 | c.next(8) };
                    let b = c.regs[1].wrapping_add(PATTERN[control as usize & 7][i]);
                    self.move_byte(a, b, control & 0x80 != 0);
                    clocks += 8;
                }
            }
            let c = &mut self.io.dma[k];
            // Games write this counter to start in the middle of a picture.
            c.regs[10] = c.regs[10].wrapping_sub(1);
            c.send = c.regs[10] >> 7;
            if c.regs[10] & 127 == 0 { self.hdma_line(k); }
        }
        self.pause(clocks);
    }

    // ---- Time ----
    fn lines(&self) -> u16 { if self.io.pal != 0 { 312 } else { 262 } }
    /// One line of every other picture is a dot shorter, unless interlaced.
    fn line(&self) -> u64 { if self.io.v == 240 && self.ppu.field != 0 && self.io.pal == 0 && self.ppu.raw[0x33] & 1 == 0 { LINE - 4 } else { LINE } }
    fn plan_irq(&mut self) {
        let io = &self.io;
        // Time held comes after the end of the line.
        let (mode, now) = (io.enable >> 4 & 3, if self.held != 0 { io.line_at + LINE } else { self.cpu.cyc });
        let lines = self.lines();
        self.io.irq_at = if mode == 0 || mode & 1 != 0 && io.htime > 339 || mode & 2 != 0 && io.vtime >= lines { NEVER } else {
            let at = io.line_at + if mode & 1 != 0 { io.htime as u64 * 4 + 14 } else { 10 };
            if mode == 1 { if at > now { at } else { at + LINE } }
            else { let at = at + ((io.vtime + lines - io.v) % lines) as u64 * LINE; if at > now { at } else { at + lines as u64 * LINE } }
        };
        self.cpu.next = 0;
    }
    /// Not while a game loads, without interrupts, nor soon after it told the sound side something: it may count on the time that takes.
    fn ready(&self) -> bool { self.io.enable & 0xB0 != 0 && self.cpu.cyc.wrapping_sub(self.told) > 100 * LINE }
    /// The picture is drawn: everything else is put off, so that the game finishes its work in time.
    fn hold(&mut self) {
        // Never twice as long: a loop that waits for one exact moment would miss it every time.
        let n = self.lines() as u64 * LINE - self.io.frame as u64 % 16 * 38;
        (self.held, self.asked) = (n, 0);
        self.io.line_at += n;
        self.io.ev_at += n;
        self.io.irq_at = self.io.irq_at.saturating_add(n);
    }
    /// The clocks go back by as much: nothing else saw that time pass.
    fn release(&mut self) {
        let n = std::mem::take(&mut self.held);
        self.io.line_at -= n;
        let gone = self.cpu.cyc.saturating_sub(self.io.line_at + LINE).min(n);
        chips::back(self, gone);
        self.cpu.cyc -= gone;
        self.io.ev_at -= n;
        if self.io.irq_at != NEVER { self.io.irq_at -= n; }
    }
    /// The sound side does not move meanwhile: a game that waits for it would believe it broken.
    fn heard(&mut self, looks: u8) {
        if self.held == 0 { return; }
        self.asked += looks;
        if self.asked > 4 { self.release(); self.spent = true; self.cpu.next = 0; }
    }
    /// Everything due by now, then the time of what comes next.
    fn events(&mut self) {
        self.cpu.spin = 0;
        let mut now = self.cpu.cyc;
        while self.cpu.cyc >= self.io.ev_at {
            if self.io.edge != 0 && self.io.v == self.ppu.height() {
                if self.held != 0 { self.release(); now = self.cpu.cyc; }
                else if self.extra && !self.spent && self.ready() { self.hold(); break; }
                self.spent = false;
            }
            if self.io.edge == 0 {
                let visible = self.io.v <= self.ppu.height();
                // The light gun sees the beam pass.
                if self.sees() && self.io.port & 0x80 != 0 && self.io.v as i32 == self.input.aim.1 + 1 && (0..256).contains(&self.input.aim.0) { self.ppu.latch(self.input.aim.0 as u16 + 24, self.io.v); }
                if visible && self.io.v > 0 { self.ppu.finish_line(&mut self.screen); }
                if visible { self.hdma_run(); }
                self.io.edge = 1;
                self.io.ev_at = self.io.line_at + self.line();
            } else {
                self.io.line_at += self.line();
                self.io.edge = 0;
                self.io.ev_at = self.io.line_at + EDGE;
                self.io.v += 1;
                // Memory refresh stops the processor on every line.
                self.cpu.cyc += 40;
                if self.io.v == self.lines() {
                    self.io.v = 0;
                    self.io.nmi = 0;
                    self.ppu.field ^= 1;
                    self.ppu.new_frame(&mut self.screen);
                    self.hdma_start();
                }
                let v = self.io.v;
                self.ppu.line = if v <= self.ppu.height() { v } else { 0 };
                self.ppu.done = 0;
                if v == self.ppu.height() + 1 {
                    self.ppu.vblank();
                    self.io.nmi = 1;
                    // Noticed before the last cycle of an instruction, or after the next one.
                    if self.io.enable & 0x80 != 0 { self.cpu.nmi = if self.cpu.wait == 0 && now < self.io.line_at + 10 { 2 } else { 1 }; }
                    if self.io.enable & 1 != 0 { self.auto_read(); self.io.pads_at = self.io.line_at + 4224; }
                    self.sync_sound();
                    self.io.frame += 1;
                }
            }
        }
        if now >= self.io.irq_at {
            self.io.irq = 1;
            self.cpu.line |= 1;
            self.io.irq_at = NEVER;
            self.plan_irq();
        }
        self.cpu.next = self.io.ev_at.min(self.io.irq_at);
        chips::events(self);
    }

    /// A refused interrupt wakes WAI at once: with a branch back to it, nothing but these two runs until the next event.
    fn doze(&mut self) {
        let (key, now, next) = (self.cpu.key, self.cpu.cyc, self.cpu.next);
        let [was, at, due] = std::mem::replace(&mut self.cpu.doze, [key as u64, now, next]);
        // Nothing was due during the last turn: all are as long.
        if was != key as u64 || due <= now || now <= at || next <= now { return; }
        let pc = |k: u32| key & 0xFF_0000 | key.wrapping_add(k) & 0xFFFF;
        if [self.peek(pc(0xFFFF)), self.peek(pc(0)), self.peek(pc(1))] == [0xCB, 0x80, 0xFD] { self.cpu.cyc += (next - now - 1) / (now - at) * (now - at); }
    }
    fn push(&mut self, v: u8) {
        let s = self.cpu.s;
        self.poke(s as u32, v);
        self.cpu.s = if self.cpu.key & cpu::E != 0 { 0x100 | s.wrapping_sub(1) & 255 } else { s.wrapping_sub(1) };
    }
    fn interrupt(&mut self, native: u32, old: u32) {
        let key = self.cpu.key;
        let e = key & cpu::E != 0;
        if !e { self.push((key >> 16) as u8); }
        self.push((key >> 8) as u8);
        self.push(key as u8);
        let p = self.cpu.p(key) & if e { !0x10 } else { !0 };
        self.push(p);
        self.cpu.i = 1;
        self.cpu.spin = 0;
        let at = if e { old } else { native };
        let to = chips::vector(self, at).unwrap_or_else(|| self.peek(at) as u32 | (self.peek(at + 1) as u32) << 8);
        self.cpu.key = to | key & (cpu::E | cpu::M | cpu::X8 | cpu::FAST);
        self.cpu.cyc += if e { 54 } else { 62 };
    }

    /// Translates everything reachable from the vectors before the game starts.
    fn explore(&mut self) {
        let mut todo = vec![self.cpu.key];
        let mut modes = vec![0];
        if self.map.speed.len() > 0 && self.rom.get(self.header_mode()).is_some_and(|m| m & 0x10 != 0) { modes.push(cpu::FAST); }
        for at in [0xFFEA, 0xFFEE, 0xFFE6, 0xFFE4] {
            let to = self.peek(at) as u32 | (self.peek(at + 1) as u32) << 8;
            if to >= 0x8000 { for &f in &modes { for w in [0, cpu::M | cpu::X8] { todo.push(to | w | f); } } }
        }
        if modes.len() > 1 { todo.push(self.cpu.key | cpu::FAST); }
        let before = self.jit.count;
        let m: *mut Machine = self;
        // Tables guess wrong now and then: the limit keeps a bad guess from filling the memory.
        while let Some(key) = todo.pop() {
            if self.jit.count - before > 30_000 { break; }
            let page = self.map.rd[(key & 0xFF_FFFF) as usize >> 13];
            let host = page.wrapping_add((key & 0xFF_FFFF) as usize);
            let rom = self.rom.as_ptr_range();
            if page == 0 || !(rom.start as usize..rom.end as usize).contains(&host) || self.jit.known(key) { continue; }
            unsafe { let mem = &raw mut (*m).mem as *mut u8; (*m).jit.get(key, mem, |j, a| (*m).translate(j, a, key, &mut todo)); }
        }
        self.ahead = self.jit.count - before;
    }
    fn header_mode(&self) -> usize { match self.kind { Kind::Lo => 0x7FD5, Kind::Hi => 0xFFD5, Kind::ExHi => 0x40_FFD5, Kind::ExLo => 0x40_7FD5 } }

    /// The block at `key`: its place in `mem`, if it is there, and its length.
    unsafe fn translate(&mut self, j: &mut Jit, a: &mut Asm, key: u32, out: &mut Vec<u32>) -> (Option<u32>, u32) {
        let pc = (key & 0xFF_FFFF) as usize;
        let page = self.map.rd[pc >> 13];
        let place = page.wrapping_add(pc).wrapping_sub(self.mem.as_ptr() as usize);
        let speed = if key & cpu::FAST != 0 && pc >= 0x80_0000 && (pc & 0x40_0000 != 0 || pc & 0x8000 != 0) { 6 } else if pc & 0x40_0000 == 0 && (0x2000..0x6000).contains(&(pc & 0xFFFF)) { 6 } else { 8 };
        let m: *mut Machine = self;
        let small = if page == 0 { chips::code(self, pc) } else { None };
        let len = cpu::translate(self.bus, j, a, key, &|at| (*m).peek(at), speed, out, page == 0 && small.is_none());
        (if page != 0 && place < MEM { Some(place as u32) } else { small.map(|p| p as u32) }, len)
    }
}

const PATTERN: [[u8; 4]; 8] = [[0, 0, 0, 0], [0, 1, 0, 1], [0, 0, 0, 0], [0, 0, 1, 1], [0, 1, 2, 3], [0, 1, 0, 1], [0, 0, 0, 0], [0, 0, 1, 1]];

impl Console {
    /// Runs to the next vertical blank.
    pub fn frame(&mut self) {
        self.spc.dsp.n = 0;
        for k in 0..self.pokes.len() { let (at, v) = self.pokes[k]; self.poke(at, v); }
        let f = self.io.frame;
        let mut out = vec![];
        while self.io.frame == f { unsafe { run(self.0, u64::MAX, &mut out); } }
        // A long transfer may already have reached the first lines of the next picture: nothing may be left to others when the console is put aside or goes back.
        let m = &mut **self;
        m.ppu.settle(&mut m.screen);
    }
    /// Cartridges with the SPC7110 test themselves the first time, wait for a button, then for the switch: factories did that.
    pub fn first_time(&mut self) {
        if self.chips.kind != chips::SPC7110 { return; }
        self.screen.skip = true;
        // They ask for A or for B: each in turn, as only the right one is remembered.
        for round in 0..8 {
            let before = self.kept();
            for f in 0..600 { self.input.pads[0] = if f % 64 > 55 { if round & 1 == 0 { 0x80 } else { 0x8000 } } else { 0 }; self.frame(); }
            let at = self.cpu.key & 0xFF_FFFF;
            // Stopped for good: a branch to itself.
            let over = [self.peek(at), self.peek(at + 1)] == [0x80, 0xFE];
            if !over { self.mem[SRAM..CHIP].fill(0xFF); self.set_kept(&before); }
            self.reset();
            if !over { break; }
        }
        self.screen.skip = false;
    }
    /// A single instruction, for investigations.
    pub fn step(&mut self) { let to = self.cpu.cyc + 1; unsafe { run(self.0, to, &mut vec![]); } }
    /// Channels fed line by line, with the start of their tables: for investigations.
    pub fn transfers(&mut self) -> Vec<Vec<u8>> {
        let on = self.io.hdma;
        (0..8).filter(|k| on >> k & 1 != 0).map(|k| {
            let c = self.io.dma[k];
            let at = (c.regs[4] as u32) << 16 | c.word(2) as u32;
            [&c.regs[..5], &[c.regs[7], 0, 0]].concat().into_iter().chain((0..48).map(|n| self.peek(at + n))).collect()
        }).collect()
    }
    /// A byte as RetroAchievements numbers them: the memory of the console, that of the cartridge, then that inside the SA-1.
    pub fn seen(&self, at: u32) -> u8 {
        let at = at as usize;
        match at { 0..SRAM => self.mem[at], SRAM..0xA_0000 if at - SRAM < self.ram_size => self.mem[at], 0xA_0000..0xA_0800 => self.mem[CHIP + at - 0xA_0000], _ => 0 }
    }
    /// Sound of the last picture, 32000 samples per second.
    pub fn sound(&self) -> &[[i16; 2]] { &self.spc.dsp.pcm[..self.spc.dsp.n as usize] }
    /// Adds the music of the MSU-1 to it.
    pub fn music(&mut self) { let m = &mut **self; m.msu.mix(&mut m.spc.dsp.pcm[..m.spc.dsp.n as usize]); }
}

/// What is due, then native code until the next event, or `limit`.
/// Raw pointers throughout: the native code changes the machine behind the compiler's back.
unsafe fn run(m: *mut Machine, limit: u64, out: &mut Vec<u32>) {
    let f = (*m).io.frame;
    (*m).events();
    if (*m).io.frame != f { return; }
    let c = &mut (*m).cpu;
    let (mut limit, mut dozing) = (limit, false);
    // Enabled while it was already waiting: one more instruction runs first.
    if c.nmi == 2 || c.late != 0 { (c.nmi, c.late) = (c.nmi.min(1), 0); limit = limit.min(c.cyc + 1); }
    else if c.nmi != 0 { c.nmi = 0; c.wait = 0; (*m).interrupt(0xFFEA, 0xFFFA); }
    else if c.line != 0 { dozing = c.wait == 1 && c.i != 0; c.wait &= 2; if c.i == 0 { (*m).interrupt(0xFFEE, 0xFFFE); } }
    if (*m).cpu.wait != 0 { (*m).cpu.cyc = (*m).cpu.cyc.max((*m).cpu.next); return; }
    (*m).cpu.next = (*m).cpu.next.min(limit);
    if dozing { (*m).doze(); }
    while (*m).cpu.cyc < (*m).cpu.next {
        let fast = if (*m).io.memsel != 0 { cpu::FAST } else { 0 };
        let key = (*m).cpu.key & !cpu::FAST | fast;
        let mem = &raw mut (*m).mem as *mut u8;
        out.clear();
        (*m).jit.run(key, mem, |j, a| (*m).translate(j, a, key, out));
        if (*m).map.rd[(key & 0xFF_FFFF) as usize >> 13] == 0 && chips::code(&*m, (key & 0xFF_FFFF) as usize).is_none() { (*m).jit.drop_key(key); }
        if (*m).cpu.wait != 0 { break; }
    }
}

#[test]
fn odd_sizes_repeat() {
    assert_eq!(mirror(0x18_0000, 0x18_0000), 0x10_0000);
    assert_eq!(mirror(0x1C_1234, 0x18_0000), 0x14_1234);
    assert_eq!(mirror(0x20_0005, 0x10_0000), 5);
    assert_eq!(mirror(0x30_0000, 0x28_0000), 0x20_0000);
    assert_eq!(mirror(0x7_0000, 0x10_0000), 0x7_0000);
}
#[test]
fn time_added_stays_unseen() {
    // The game counts turns of a loop in memory, and its vertical blanks: both go on, only the first one faster.
    let mut rom = vec![0xFFu8; 0x8000];
    rom[..19].copy_from_slice(&[0x78, 0xA9, 0x80, 0x8D, 0x00, 0x42, 0xE6, 0x10, 0xD0, 0xFC, 0xE6, 0x11, 0xD0, 0xF8, 0xE6, 0x12, 0x80, 0xF4, 0xEA]);
    rom[0x100..0x106].copy_from_slice(&[0xE6, 0x20, 0xAD, 0x10, 0x42, 0x40]);
    for (at, to) in [(0x7FFA, 0x8100u16), (0x7FFC, 0x8000), (0x7FFE, 0x8100), (0x7FEA, 0x8100)] { rom[at..at + 2].copy_from_slice(&to.to_le_bytes()); }
    let run = |extra: bool| {
        let mut c = Console::new(rom.clone(), "ESSAI", &|_| None).unwrap();
        c.extra = extra;
        let mut heard = 0;
        for _ in 0..60 { c.frame(); heard += c.sound().len(); assert_eq!(c.held, 0); }
        ((c.mem[0x10] as u32 | (c.mem[0x11] as u32) << 8 | (c.mem[0x12] as u32) << 16) - 0x55_5555, c.mem[0x20], heard, c.cpu.cyc / 1000)
    };
    let (one, two) = (run(false), run(true));
    assert_eq!((one.1, one.2, one.3), (two.1, two.2, two.3));
    assert!(two.0 * 10 > one.0 * 19 && two.0 * 10 < one.0 * 22, "{one:?} {two:?}");
}
#[test]
fn guns_answer() {
    let mut c = Console::new(vec![0xEA; 0x8000], "ESSAI", &|_| None).unwrap();
    c.ports = [Device::Pad, Device::Justifier];
    c.input.aim = (100, 100);
    c.input.buttons = 0x80;
    let read = |c: &mut Console| (0..32).fold(0u32, |w, n| w << 1 | c.bit(1, n) as u32);
    c.latch_pads();
    let (one, sees) = (read(&mut c), c.sees());
    c.latch_pads();
    // The two guns take turns, and only the first one is there.
    assert_eq!((one, sees, read(&mut c), c.sees()), (0x000E_5588, false, 0x000E_5580, true));
    // Beside the screen: the trigger is down, and nothing is seen.
    c.input.buttons = 0x40;
    assert_eq!((read(&mut c), c.sees()), (0x000E_5580, false));
}
