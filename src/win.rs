//! Minimal Win32 front end: no dependency, and nothing written to the disk but settings and saved games.
use crate::lang::{tr, trf};
use crate::ui::{self, Config, Game, Input, Kept, Launcher, Order, Screen, Tune};
use crate::{art::Art, audio::Short, cheats, crash, filter::{Filter, Source}, late::Late, machine::{Console, Device}, menu::Clock, mods, msu::Msu, net::Ra, pause::{Choice, Pause}, ra::md5, screen, state::Rewind, web::Web, zip::{Entry, Library, Place}};
use std::io::Write as _;
use std::{ffi::c_void, mem::size_of, path::{Path, PathBuf}, ptr::null, time::{Duration, Instant}};

const RATE: u32 = 32000;
/// Most samples in a picture.
const ROOM: usize = 1024;

type Ptr = *const c_void;
#[repr(C)]
struct WndClass { style: u32, proc: extern "system" fn(Ptr, u32, usize, isize) -> isize, cls: i32, wnd: i32, inst: Ptr, icon: Ptr, cursor: Ptr, brush: Ptr, menu: *const u16, name: *const u16 }
#[repr(C)]
#[derive(Clone, Copy)]
struct Msg { hwnd: Ptr, msg: u32, w: usize, l: isize, time: u32, x: i32, y: i32 }
#[repr(C)]
struct Dib { size: u32, w: i32, h: i32, planes: u16, bits: u16, comp: u32, image: u32, xp: i32, yp: i32, used: u32, important: u32 }

#[cfg_attr(windows, link(name = "user32"))]
extern "system" {
    fn RegisterClassW(c: *const WndClass) -> u16;
    fn CreateWindowExW(ex: u32, class: *const u16, title: *const u16, style: u32, x: i32, y: i32, w: i32, h: i32, parent: Ptr, menu: Ptr, inst: Ptr, p: Ptr) -> Ptr;
    fn DefWindowProcW(h: Ptr, m: u32, w: usize, l: isize) -> isize;
    fn PostQuitMessage(c: i32);
    fn PeekMessageW(m: *mut Msg, h: Ptr, a: u32, b: u32, r: u32) -> i32;
    fn DispatchMessageW(m: *const Msg) -> isize;
    fn TranslateMessage(m: *const Msg) -> i32;
    fn DestroyWindow(h: Ptr) -> i32;
    fn SetWindowLongW(h: Ptr, i: i32, v: i32) -> i32;
    fn SetWindowPos(h: Ptr, after: Ptr, x: i32, y: i32, w: i32, h: i32, flags: u32) -> i32;
    fn GetWindowRect(h: Ptr, r: *mut [i32; 4]) -> i32;
    fn MonitorFromWindow(h: Ptr, flags: u32) -> Ptr;
    fn GetMonitorInfoW(m: Ptr, i: *mut Monitor) -> i32;
    fn GetClientRect(h: Ptr, r: *mut [i32; 4]) -> i32;
    fn GetDC(h: Ptr) -> Ptr;
    fn ReleaseDC(h: Ptr, dc: Ptr) -> i32;
    fn GetAsyncKeyState(k: i32) -> i16;
    fn GetCursorPos(p: *mut [i32; 2]) -> i32;
    fn ScreenToClient(h: Ptr, p: *mut [i32; 2]) -> i32;
    fn GetForegroundWindow() -> Ptr;
    fn LoadCursorW(i: Ptr, n: Ptr) -> Ptr;
    fn SetClassLongPtrW(h: Ptr, i: i32, v: Ptr) -> Ptr;
    fn SetProcessDPIAware() -> i32;
    fn MessageBoxW(h: Ptr, text: *const u16, title: *const u16, kind: u32) -> i32;
    fn MapVirtualKeyW(code: u32, how: u32) -> u32;
}
#[cfg_attr(windows, link(name = "gdi32"))]
extern "system" {
    fn GetStockObject(k: i32) -> Ptr;
    fn StretchDIBits(dc: Ptr, x: i32, y: i32, w: i32, h: i32, sx: i32, sy: i32, sw: i32, sh: i32, bits: Ptr, info: *const Dib, usage: u32, rop: u32) -> i32;
    fn SetStretchBltMode(dc: Ptr, m: i32) -> i32;
    fn PatBlt(dc: Ptr, x: i32, y: i32, w: i32, h: i32, rop: u32) -> i32;
}
#[cfg_attr(windows, link(name = "winmm"))]
extern "system" {
    fn timeBeginPeriod(ms: u32) -> u32;
    fn joyGetPosEx(id: u32, s: *mut Stick) -> u32;
    fn waveOutOpen(h: *mut Ptr, dev: u32, f: *const WaveFormat, cb: usize, inst: usize, flags: u32) -> u32;
    fn waveOutPrepareHeader(h: Ptr, b: *mut WaveHdr, size: u32) -> u32;
    fn waveOutReset(h: Ptr) -> u32;
    fn waveOutClose(h: Ptr) -> u32;
    fn waveOutWrite(h: Ptr, b: *mut WaveHdr, size: u32) -> u32;
}
#[cfg_attr(windows, link(name = "shell32"))]
extern "system" { fn ShellExecuteW(h: Ptr, what: *const u16, file: *const u16, args: *const u16, dir: *const u16, show: i32) -> Ptr; }
#[cfg_attr(windows, link(name = "kernel32"))]
extern "system" {
    fn LoadLibraryA(name: *const u8) -> Ptr;
    fn GetProcAddress(m: Ptr, name: *const u8) -> Ptr;
}
/// The name is only given to those who ask for it by the size.
#[repr(C)]
struct Monitor { size: u32, full: [i32; 4], work: [i32; 4], flags: u32, name: [u16; 32] }
unsafe fn monitor(window: Ptr) -> Monitor { let mut m: Monitor = std::mem::zeroed(); m.size = size_of::<Monitor>() as u32; GetMonitorInfoW(MonitorFromWindow(window, 2), &mut m); m }

#[repr(C)]
struct WaveFormat { tag: u16, channels: u16, rate: u32, bytes: u32, align: u16, bits: u16, extra: u16 }
#[repr(C)]
struct WaveHdr { data: *const [i16; 2], len: u32, recorded: u32, user: usize, flags: u32, loops: u32, next: Ptr, reserved: usize }

const BUFFERS: usize = 8;
/// The older way: a queue of buffers; stays silent when the PC has no output.
struct Wave { out: Ptr, hdr: Box<[WaveHdr; BUFFERS]>, pcm: Box<[[[i16; 2]; ROOM]; BUFFERS]>, turn: usize }

impl Wave {
    unsafe fn open() -> Wave {
        let pcm = Box::new([[[0; 2]; ROOM]; BUFFERS]);
        let hdr = Box::new(std::array::from_fn(|i| WaveHdr { data: pcm[i].as_ptr(), len: (ROOM * 4) as u32, recorded: 0, user: 0, flags: 0, loops: 0, next: null(), reserved: 0 }));
        let mut s = Wave { out: null(), hdr, pcm, turn: 0 };
        let f = WaveFormat { tag: 1, channels: 2, rate: RATE, bytes: RATE * 4, align: 4, bits: 16, extra: 0 };
        if waveOutOpen(&mut s.out, u32::MAX, &f, 0, 0, 0) != 0 { s.out = null(); return s; }
        for h in s.hdr.iter_mut() { waveOutPrepareHeader(s.out, h, size_of::<WaveHdr>() as u32); }
        s
    }
    /// Buffers that wait or play: the driver changes the flags on its side.
    unsafe fn queued(&self) -> usize { self.hdr.iter().filter(|h| std::ptr::read_volatile(&h.flags) & 16 != 0).count() }
    unsafe fn play(&mut self, pcm: &[[i16; 2]], volume: u8) {
        if self.out.is_null() || pcm.is_empty() { return; }
        // Nothing left playing: put some silence ahead so that small delays stay inaudible.
        let silence = if self.queued() == 0 { 2 } else { 0 };
        for k in 0..=silence {
            let i = self.turn;
            if std::ptr::read_volatile(&self.hdr[i].flags) & 16 != 0 { return; }
            if k < silence { self.pcm[i] = [[0; 2]; ROOM]; } else { for (o, s) in self.pcm[i].iter_mut().zip(pcm) { *o = s.map(|s| (s as i32 * volume as i32 / 10) as i16); } }
            self.hdr[i].len = pcm.len().min(ROOM) as u32 * 4;
            waveOutWrite(self.out, &mut self.hdr[i], size_of::<WaveHdr>() as u32);
            self.turn = (i + 1) % BUFFERS;
        }
    }
}

/// The driver must let go of the buffers before they are freed.
impl Drop for Wave { fn drop(&mut self) { if !self.out.is_null() { unsafe { waveOutReset(self.out); waveOutClose(self.out); } } } }

/// With little delay if Windows can; tried again now and then once it failed.
struct Sound { short: Option<Short>, wave: Option<Wave>, again: u32,
    /// Where the last picture ended between two samples; its last one; and what is ready to be played.
    at: f64, last: [i16; 2], ready: Vec<[i16; 2]> }
impl Sound {
    fn new() -> Sound { Sound { short: None, wave: None, again: 0, at: 0.0, last: [0; 2], ready: vec![] } }
    fn bend(&mut self, pcm: &[[i16; 2]], longer: f64) {
        self.ready.clear();
        let Some(&end) = pcm.last() else { return };
        while self.at < pcm.len() as f64 {
            let (k, part) = (self.at as usize, self.at.fract() as f32);
            let (a, b) = (if k == 0 { self.last } else { pcm[k - 1] }, pcm[k]);
            self.ready.push([0, 1].map(|c| (a[c] as f32 + (b[c] as f32 - a[c] as f32) * part) as i16));
            self.at += 1.0 / longer;
        }
        self.at -= pcm.len() as f64;
        self.last = end;
    }
    unsafe fn play(&mut self, pcm: &[[i16; 2]], volume: u8) {
        if pcm.is_empty() { return; }
        if self.short.is_none() && self.again == 0 { self.short = Short::open(RATE); self.again = 600; }
        self.again = self.again.saturating_sub(1);
        if let Some(s) = &mut self.short {
            self.wave = None;
            if s.play(pcm, volume) { return; }
            (self.short, self.again) = (None, 0);
            return;
        }
        self.wave.get_or_insert_with(|| Wave::open()).play(pcm, volume);
    }
    /// The game stopped on purpose.
    fn rest(&mut self) { if let Some(s) = &mut self.short { s.rest(); } }
    /// From -1, nearly nothing waits, to 1, too much does, once `more` samples are given.
    unsafe fn ahead(&self, more: usize) -> f64 {
        #[cfg(windows)]
        if let Some(s) = &self.short { return s.ahead(more as u32); }
        #[cfg(not(windows))]
        if let (Some(s), _) = (&self.short, more) { return s.ahead(); }
        match self.wave.as_ref().map_or(0, |w| w.queued()) { 0 | 3 | 4 => 0.0, 1 | 2 => -1.0, _ => 1.0 }
    }
}
/// How much longer the sound is made when pictures of `own` seconds last `real`: it fills just that, a hair more or less as `Sound::ahead` asks.
pub fn longer(own: f64, real: f64, ahead: f64) -> f64 { real / own * (1.0 - 0.005 * ahead) }
/// Pictures of the game that one of the screen may make up for, and whether so little sound waits that one is needed.
pub const CATCH: u32 = 3;
pub fn late(ahead: f64) -> bool { ahead <= -1.0 }

#[repr(C)]
#[derive(Default)]
struct PadState { packet: u32, buttons: u16, triggers: [u8; 2], lx: i16, ly: i16, rx: i16, ry: i16 }
/// Any other controller, as Windows has always seen them.
#[repr(C)]
#[derive(Default)]
struct Stick { size: u32, flags: u32, x: u32, y: u32, z: u32, r: u32, u: u32, v: u32, buttons: u32, number: u32, hat: u32, spare: [u32; 2] }
type ReadPad = unsafe extern "system" fn(u32, *mut PadState) -> u32;
/// Buttons as `machine::Input::pads` wants them.
const B: u16 = 0x8000; const SELECT: u16 = 0x2000; const START: u16 = 0x1000; const UP: u16 = 0x800; const DOWN: u16 = 0x400; const LEFT: u16 = 0x200; const RIGHT: u16 = 0x100;
const A: u16 = 0x80; const L: u16 = 0x20; const R: u16 = 0x10;
/// Those of a pad of today, by the bits of XInput; the triggers take the two that are free.
const PAD_START: u16 = 0x10; const PAD_SELECT: u16 = 0x20; const PULL_LEFT: u16 = 0x400; const PULL_RIGHT: u16 = 0x800;
/// Xbox-compatible pads, looked up at run time so that the program starts without the DLL, then the others.
struct Pad { read: Option<ReadPad>, wait: [u32; 8], now: [u16; 4], here: usize, /** See `dead`. */ dead: (i32, i32) }

/// How far a stick must go, out of 32768, for Xbox pads and for the others: the usual choice keeps the measure of each.
const fn dead(choice: u8) -> (i32, i32) {
    if choice == 2 { return (12000, 0x4000); }
    let d = ui::DEAD[choice as usize] as i32 * 32768 / 100;
    (d, d)
}
const _: () = assert!(matches!(dead(2), (12000, 0x4000)) && matches!(dead(3), (0x4000, 0x4000)));

impl Pad {
    unsafe fn open() -> Pad {
        let m = LoadLibraryA(b"xinput9_1_0.dll\0".as_ptr());
        let f = if m.is_null() { null() } else { GetProcAddress(m, b"XInputGetState\0".as_ptr()) };
        Pad { read: if f.is_null() { None } else { Some(std::mem::transmute::<Ptr, ReadPad>(f)) }, wait: [0; 8], now: [0; 4], here: 0, dead: dead(2) }
    }
    /// Once for each picture: the pads that answer, in order, whatever their numbers.
    unsafe fn poll(&mut self) {
        self.now = [0; 4];
        let mut n = 0;
        let (near, far) = self.dead;
        for id in 0..8 {
            // Asking for an absent pad is slow: retry every two seconds.
            if self.wait[id] > 0 { self.wait[id] -= 1; continue; }
            if n == 4 { break; }
            // Windows also lists Xbox pads among the others: those only count when there is none.
            if id >= 4 && n > 0 && self.wait[..4].contains(&0) { break; }
            self.now[n] = if id < 4 {
                let mut s = PadState::default();
                if !self.read.is_some_and(|read| read(id as u32, &mut s) == 0) { self.wait[id] = 120; continue; }
                let axis = |v: i16, lo: u16, hi: u16| if (v as i32) < -near { lo } else if v as i32 > near { hi } else { 0 };
                let pull = |t: u8, b: u16| if t > 100 { b } else { 0 };
                s.buttons & 0xF3FF | axis(s.lx, 4, 8) | axis(s.ly, 2, 1) | pull(s.triggers[0], PULL_LEFT) | pull(s.triggers[1], PULL_RIGHT)
            } else {
                let mut s = Stick { size: size_of::<Stick>() as u32, flags: 0xFF, ..Stick::default() };
                if joyGetPosEx(id as u32 - 4, &mut s) != 0 { self.wait[id] = 120; continue; }
                let axis = |v: u32, lo: u16, hi: u16| if (v as i32) < 0x8000 - far { lo } else if v as i32 > 0x8000 + far { hi } else { 0 };
                let hat = if s.hat > 35900 { 0 } else { [1, 9, 8, 10, 2, 6, 4, 5][(s.hat as usize + 2250) / 4500 % 8] };
                // In the order of most of these pads: left, bottom, right and top buttons, shoulders, triggers, select, start, sticks.
                [0x4000, 0x1000, 0x2000, 0x8000, 0x100, 0x200, PULL_LEFT, PULL_RIGHT, PAD_SELECT, PAD_START, 0x40, 0x80].iter().enumerate().fold(hat, |b, (k, bit)| if s.buttons >> k & 1 != 0 { b | bit } else { b }) | axis(s.x, 4, 8) | axis(s.y, 1, 2)
            };
            n += 1;
        }
        self.here = n;
    }
}

/// Buttons of the console that a pad holds down.
fn played(down: u16, tune: &Tune, player: usize) -> u16 { (0..12).filter(|&k| down & tune.plays(player, k) != 0).fold(0, |b, k| b | 0x8000 >> k) }

extern "system" fn proc(h: Ptr, m: u32, w: usize, l: isize) -> isize {
    if m == 2 { unsafe { PostQuitMessage(0) }; return 0; } // WM_DESTROY
    unsafe { DefWindowProcW(h, m, w, l) }
}

/// Where a picture goes in the window: as large as possible, without changing its shape by more than a hundredth or so.
const fn fit(cw: i32, ch: i32, (a, b): (i32, i32)) -> (i32, i32, i32, i32) {
    let (w, h) = if cw * b > ch * a { (ch * a / b, ch) } else { (cw, cw * b / a) };
    if (cw - w) * 50 < cw && (ch - h) * 50 < ch { return (0, 0, cw, ch); }
    ((cw - w) / 2, (ch - h) / 2, w, h)
}
/// The same with dots of a whole number of dots of the screen, square: smaller, unless it falls right. The shape is that of `shape`.
const fn exact(cw: i32, ch: i32, (a, b): (i32, i32)) -> (i32, i32, i32, i32) {
    let (w, h) = (a / 8, b / 7);
    let (i, j) = (cw / w, ch / h);
    let k = if i < j { i } else { j };
    if k == 0 { return fit(cw, ch, (a, b)); }
    ((cw - w * k) / 2, (ch - h * k) / 2, w * k, h * k)
}
/// Dots of the console were a little wide: 8 for 7 lines.
const fn shape(w: usize, h: usize) -> (i32, i32) { (w as i32 * 8, h as i32 * 7) }
/// Shape of the menus.
const MENUS: (i32, i32) = (16, 9);
const _: () = {
    assert!(matches!(fit(1920, 1080, shape(256, 224)), (255, 0, 1410, 1080)));
    assert!(matches!(fit(600, 1200, (16, 9)), (0, 431, 600, 337)));
    assert!(matches!(exact(1920, 1080, shape(256, 224)), (448, 92, 1024, 896)) && matches!(exact(200, 768, shape(256, 224)), (0, _, 200, _)));
};

/// The only folder ever written to: settings, saved games.
pub fn config_path() -> PathBuf {
    match std::env::var_os("APPDATA") { Some(d) => Path::new(&d).join("snes-recomp").join("reglages.txt"), None => "snes-recomp.txt".into() }
}
fn read_config() -> Config { Config::read(&std::fs::read_to_string(config_path()).unwrap_or_default()) }
fn write_config(c: &Config) {
    let p = config_path();
    if let Err(e) = write_whole(&p, c.write().as_bytes()) { eprintln!("Reglages non enregistres ({}): {e}", p.display()); }
}

/// Replaces a file in one go: a crash or a power cut leaves the old one or the new one, never half of it.
pub fn write_whole(path: &Path, data: &[u8]) -> std::io::Result<()> {
    if let Some(d) = path.parent() { std::fs::create_dir_all(d)?; }
    let mut new = path.as_os_str().to_owned();
    new.push(format!(".{}.tmp", std::process::id()));
    let write = || { let mut f = std::fs::File::create(&new)?; f.write_all(data)?; f.sync_all()?; drop(f); std::fs::rename(&new, path) };
    write().inspect_err(|_| { let _ = std::fs::remove_file(&new); })
}

/// Memory kept by the battery of the cartridge, written while playing by a thread of its own.
struct Battery { path: PathBuf, last: Vec<u8>, job: Option<std::thread::JoinHandle<std::io::Result<()>>>, on: bool }
impl Battery {
    /// `on` stays false when a save exists but cannot be read: it must not be replaced.
    fn open(c: &mut Console, path: PathBuf, beside: Option<PathBuf>) -> Battery {
        let none = |e: &std::io::Error| e.kind() == std::io::ErrorKind::NotFound;
        // The save of another program, beside the game, is taken over the first time.
        let read = std::fs::read(&path).or_else(|e| match &beside { Some(b) if none(&e) => std::fs::read(b), _ => Err(e) });
        if c.battery && read.as_ref().is_err_and(none) { c.first_time(); }
        let on = !c.battery || match read { Ok(d) => { c.set_kept(&d); true } Err(e) => none(&e) };
        Battery { path, last: c.kept(), job: None, on }
    }
    /// Writes the memory if it changed; false if the previous writing failed.
    fn keep(&mut self, c: &Console) -> bool {
        let done = self.job.take().is_none_or(|j| matches!(j.join(), Ok(Ok(()))));
        if !done { self.last.clear(); }
        if !self.on || !c.battery { return done; }
        let now = c.kept();
        if self.last != now {
            self.last = now;
            let (path, data) = (self.path.clone(), self.last.clone());
            self.job = Some(std::thread::spawn(move || write_whole(&path, &data)));
        }
        done
    }
}

fn mods_path() -> PathBuf { config_path().with_file_name("mods") }
/// Shows a folder, made if needed.
pub fn explore(dir: &Path) {
    let _ = std::fs::create_dir_all(dir);
    let wide = |s: &std::ffi::OsStr| { #[cfg(windows)] use std::os::windows::ffi::OsStrExt; #[cfg(not(windows))] use crate::linux::OsStrExt; s.encode_wide().chain([0]).collect::<Vec<u16>>() };
    unsafe { ShellExecuteW(null(), wide("explore".as_ref()).as_ptr(), wide(dir.as_os_str()).as_ptr(), null(), null(), 1); }
}
fn save_path(title: &str, kind: &str) -> PathBuf { config_path().with_file_name("sauvegardes").join(format!("{title}.{kind}")) }
/// After those of the player, the place of the moment the game was left.
const HERE: usize = ui::SLOTS;
/// The file of a state: the first place has the plain name.
fn state_path(title: &str, slot: usize) -> PathBuf { save_path(title, &match slot { 0 => "etat".into(), HERE => "reprise.etat".into(), k => format!("{}.etat", k + 1) }) }
/// The place of the last state saved.
fn latest(title: &str) -> Option<usize> {
    (0..ui::SLOTS).filter_map(|k| Some((std::fs::metadata(state_path(title, k)).ok()?.modified().ok()?, k))).max().map(|l| l.1)
}
/// What the game can go on from. A saved game written after the moment it was left is worth more: another program made it.
fn kept(title: &str) -> Kept {
    let when = |p: PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    if when(state_path(title, HERE)).is_some_and(|t| when(save_path(title, "srm")).is_none_or(|s| t >= s)) { Kept::Left } else if latest(title).is_some() { Kept::State } else { Kept::Nothing }
}
/// The place to go on from.
fn resumed(title: &str) -> Option<usize> { if kept(title) == Kept::Left { Some(HERE) } else { latest(title) } }
/// Pictures of the screen taken by the player.
fn shots_path() -> PathBuf { config_path().with_file_name("captures") }
/// A state, then its picture.
fn read_state(title: &str, slot: usize) -> std::io::Result<(Vec<u8>, Vec<u32>)> {
    let mut d = std::fs::read(state_path(title, slot))?;
    let shot = d.split_off(d.len().saturating_sub(ui::SHOT.0 * ui::SHOT.1 * 3)).chunks_exact(3).map(|c| u32::from_le_bytes([c[0], c[1], c[2], 0])).collect();
    Ok((d, shot))
}
fn slots(title: &str) -> ui::Slots {
    std::array::from_fn(|k| {
        let age = std::fs::metadata(state_path(title, k)).ok()?.modified().ok()?.elapsed().unwrap_or_default().as_secs();
        let shot = read_state(title, k).ok()?.1;
        (shot.len() == ui::SHOT.0 * ui::SHOT.1).then_some(ui::Slot { shot, age })
    })
}

struct Window { hwnd: Ptr, dib: Dib, filter: Filter, kind: u8, sound: Sound, pad: Pad, due: Instant, full: bool,
    /// Without Direct3D, none: the old way of Windows. When to try again after the graphics card went away; a picture read back from it.
    screen: Option<screen::Screen>, again: Option<Instant>, back: Vec<u32>,
    /// Time between two pictures; how many times the screen shows each, 0 when a timer decides; until when it must; and when the buttons are read.
    period: Duration, every: u32, pace: screen::Pace, free: Option<Instant>, sync: bool, late: Late,
    /// Pictures shown, and those a second of the screen.
    beat: u32, rate: u32,
    /// To measure: pictures left, and when each one went; the game is given the rate of the screen, whatever it is; filters by Direct3D even without a card.
    test: Option<(u32, Vec<Instant>)>, fake: bool, force: bool,
    /// Small sounds of the program, over the game; buttons of the pads that were down.
    voice: Vec<[i16; 2]>, down: u16, ra: Ra, art: Art,
    place: [i32; 4], input: Input, held: u16, repeat: u32, keys: [ui::Keys; 2], point: [i32; 2], cross: bool,
    /// Where the mouse was last, in the window.
    cursor: [i32; 2],
    /// Message shown over the picture, and for how many more.
    note: (String, u32),
    /// A state being saved or loaded.
    effect: Option<ui::Effect>,
    /// See `Tune::exact`.
    whole: bool,
    /// To measure: pictures of the game made unshown, after late ones.
    caught: u32 }

impl Window {
    unsafe fn open(title: &str) -> Window {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        let (class, name) = (wide("snes-recomp"), wide(title));
        let dib = Dib { size: 40, w: 0, h: 0, planes: 1, bits: 32, comp: 0, image: 0, xp: 0, yp: 0, used: 0, important: 0 };
        SetProcessDPIAware();
        timeBeginPeriod(1);
        RegisterClassW(&WndClass { style: 3, proc, cls: 0, wnd: 0, inst: null(), icon: null(), cursor: LoadCursorW(null(), 32512 as Ptr), brush: GetStockObject(4), menu: null(), name: class.as_ptr() });
        let hwnd = CreateWindowExW(0, class.as_ptr(), name.as_ptr(), 0x10CF_0000, 100, 100, 1296, 760, null(), null(), null(), null());
        assert!(!hwnd.is_null(), "fenetre refusee par Windows");
        let screen = screen::Screen::open(hwnd);
        Window { hwnd, dib, filter: Filter::default(), kind: 0, sound: Sound::new(), pad: Pad::open(), due: Instant::now(), full: false, screen, again: None, back: vec![], period: TICK, every: 0, pace: screen::Pace::new(TICK.as_secs_f64()), free: None, sync: true, late: Late::new(), beat: 0, rate: 0, test: None, fake: false, force: false, voice: vec![], down: 0, ra: Ra::start(), art: Art::start(config_path().with_file_name("images")), place: [0; 4], input: Input::default(), held: 0, repeat: 0, keys: [[0; 12]; 2], point: [0; 2], cross: false, cursor: [-1; 2], note: (String::new(), 0), effect: None, whole: false, caught: 0 }
    }

    /// Reads messages into `input`; false once the window is closed.
    unsafe fn poll(&mut self, cfg: &mut Config) -> bool {
        if let Some((left, all)) = &mut self.test { all.push(Instant::now()); if *left == 0 { return false; } *left -= 1; }
        self.input = Input::default();
        let mut m: Msg = std::mem::zeroed();
        while PeekMessageW(&mut m, null(), 0, 0, 1) != 0 {
            let i = &mut self.input;
            match m.msg {
                0x12 => return false, // WM_QUIT
                0x100 | 0x104 => { // WM_KEYDOWN, WM_SYSKEYDOWN
                    // Bit 30: the key was already down.
                    if m.l & 1 << 30 == 0 { i.key = Some(m.w as u16); }
                    match m.w {
                        0x26 => i.up = true, 0x28 => i.down = true, 0x25 => i.left = true, 0x27 => i.right = true,
                        0x0D if m.msg == 0x104 => cfg.full = !cfg.full, // Alt+Enter
                        0x0D => i.ok |= m.l & 1 << 30 == 0, 0x1B => i.back |= m.l & 1 << 30 == 0,
                        0x7A => cfg.full = !cfg.full, // F11
                        0x09 => i.menu = true, 0x70 => i.toggle |= m.l & 1 << 30 == 0, 0x21 => i.page_up = true, 0x22 => i.page_down = true, 0x08 => i.erase = true,
                        _ => {}
                    }
                }
                // The mouse in the menus. Windows also says that it moved when it did not.
                0x200 | 0x201 | 0x204 => {
                    let at = [m.l as i16 as i32, (m.l >> 16) as i16 as i32];
                    if m.msg != 0x200 || at != self.cursor {
                        let mut rc = [0; 4];
                        GetClientRect(self.hwnd, &mut rc);
                        let (x, y, _, h) = fit(rc[2].max(1), rc[3].max(1), MENUS);
                        if h > 0 { i.mouse = Some([at[0] - x, at[1] - y].map(|v| v as f32 * 640.0 / h as f32).into()); }
                    }
                    self.cursor = at;
                    i.click |= m.msg == 0x201; i.away |= m.msg == 0x204;
                }
                0x20A => if (m.w >> 16) as i16 > 0 { i.up = true } else { i.down = true }, // the wheel
                0x102 => if let Some(c) = char::from_u32(m.w as u32) { if !c.is_control() { i.text.push(c); } },
                _ => {}
            }
            TranslateMessage(&m);
            DispatchMessageW(&m);
        }
        if cfg.full != self.full { self.set_full(cfg.full); }
        let _ = ui::USUAL_KEYS.set(ui::PLACES.map(|k| k.map(|p| usual(p))));
        // Keys left as they were follow their place on this keyboard.
        for (p, keys) in self.keys.iter_mut().enumerate() { for (k, o) in keys.iter_mut().enumerate() { *o = if cfg.keys[p][k] != 0 { cfg.keys[p][k] } else { usual(ui::PLACES[p][k]) }; } }
        self.pad.dead = dead(cfg.dead);
        self.pad.poll();
        // A button just pressed, for the page that moves them.
        let down = if self.front() { self.pad.now.iter().fold(0, |a, b| a | b) } else { 0 };
        let new = down & !std::mem::replace(&mut self.down, down);
        self.input.pad = (new != 0).then(|| new.trailing_zeros() as u8);
        self.dress(cfg);
        self.sync = cfg.sync;
        if std::mem::take(&mut cfg.show) { explore(&shots_path()); }
        true
    }

    /// How the settings want the picture of the games.
    fn dress(&mut self, cfg: &Config) { (self.kind, self.whole, self.filter.force) = (cfg.tune.filter, cfg.tune.exact, crate::filter::forces()[cfg.tune.force as usize].1); }
    /// Where a picture goes in a window of this size; the menus are never cut to whole dots.
    fn view(&mut self, cw: i32, ch: i32, shape: (i32, i32)) -> (i32, i32, i32, i32) {
        self.filter.whole = self.whole && shape != MENUS;
        if self.filter.whole { exact(cw, ch, shape) } else { fit(cw, ch, shape) }
    }

    fn say(&mut self, t: &str) { self.note = (t.into(), 90); }

    unsafe fn front(&self) -> bool { GetForegroundWindow() == self.hwnd }
    /// Buttons of a player, from the keyboard and the pad. `beat`: when those that fire by themselves are released.
    unsafe fn buttons(&mut self, player: usize, tune: &Tune, beat: bool) -> u16 {
        if !self.front() { return 0; }
        let mut b = played(self.pad.now.get(player).copied().unwrap_or(0), tune, player);
        if let Some(keys) = self.keys.get(player) { for (i, &k) in keys.iter().enumerate() { if GetAsyncKeyState(k as i32) < 0 { b |= 0x8000 >> i; } } }
        // Opposite directions at once crash some games.
        for both in [UP | DOWN, LEFT | RIGHT] { if b & both == both { b &= !both; } }
        if beat { b &= !tune.turbo[player.min(1)]; }
        b
    }

    /// The pad drives the menus too, repeating while a direction is held.
    unsafe fn pad_input(&mut self) {
        let b = if self.front() { played(self.pad.now[0], &Tune::default(), 0) } else { 0 };
        self.repeat = if b != 0 && b == self.held { self.repeat + 1 } else { 0 };
        let new = b & !self.held | if self.repeat > 20 && self.repeat % 4 == 0 { b & 0xF00 } else { 0 };
        self.held = b;
        let i = &mut self.input;
        i.ok |= new & (A | START) != 0; i.back |= new & B != 0; i.menu |= new & SELECT != 0; i.page_up |= new & L != 0; i.page_down |= new & R != 0;
        i.up |= new & UP != 0; i.down |= new & DOWN != 0; i.left |= new & LEFT != 0; i.right |= new & RIGHT != 0;
    }

    unsafe fn set_full(&mut self, on: bool) {
        self.full = on;
        if on {
            GetWindowRect(self.hwnd, &mut self.place);
            let m = monitor(self.hwnd);
            SetWindowLongW(self.hwnd, -16, 0x9000_0000u32 as i32);
            SetWindowPos(self.hwnd, null(), m.full[0], m.full[1], m.full[2] - m.full[0], m.full[3] - m.full[1], 0x20);
        } else {
            let p = self.place;
            SetWindowLongW(self.hwnd, -16, 0x10CF_0000);
            SetWindowPos(self.hwnd, null(), p[0], p[1], p[2] - p[0], p[3] - p[1], 0x20);
        }
    }

    /// The filter on the graphics card, at the size of the window: false if there is none, or for what the processor does better.
    unsafe fn paint(&mut self, s: &Source, to: (usize, usize)) -> bool {
        let Some(screen) = self.screen.as_mut().filter(|s| s.graphics || self.force) else { return false };
        let kind = (self.kind, self.filter.force);
        self.filter.plain(self.kind, s, to.1).is_some_and(|(dots, size)| screen.draw(kind, dots, size, (s.w, s.h), to))
    }
    /// The picture as it is shown, and its width.
    unsafe fn shot(&mut self, s: &Source, shape: (i32, i32)) -> (Vec<u32>, usize) {
        let mut rc = [0; 4];
        GetClientRect(self.hwnd, &mut rc);
        let (_, _, w, h) = self.view(rc[2].max(1), rc[3].max(1), shape);
        self.through(s, (w.max(1) as usize, h.max(1) as usize))
    }
    /// The same at another size.
    unsafe fn through(&mut self, s: &Source, to: (usize, usize)) -> (Vec<u32>, usize) {
        let mut dots = vec![];
        if self.paint(s, to) && self.screen.as_mut().is_some_and(|s| s.read(&mut dots)) { return (dots, to.0); }
        let (w, _, dots) = self.filter.apply(self.kind, s, to);
        (dots.to_vec(), w)
    }
    /// `period`: how long the picture should last, or none for as short as possible.
    unsafe fn show(&mut self, s: &Source, shape: (i32, i32), period: Option<Duration>) {
        let mut rc = [0; 4];
        GetClientRect(self.hwnd, &mut rc);
        let (cw, ch) = (rc[2], rc[3]);
        self.every = 0;
        let (x, y, w, h) = self.view(cw, ch, shape);
        if cw <= 0 || ch <= 0 || w <= 0 || h <= 0 { return; }
        let to = (w as usize, h as usize);
        let over = self.note.1 > 0 || self.effect.is_some() || !self.ra.toasts.is_empty();
        // What is laid over the picture is drawn here: then it comes back from the card.
        let mut back = std::mem::take(&mut self.back);
        let card = self.paint(s, to) && (!over || self.screen.as_mut().is_some_and(|s| s.read(&mut back)));
        let (pw, ph, dots) = if card { (to.0, to.1, &mut back[..]) } else { self.filter.apply(self.kind, s, to) };
        if self.note.1 > 0 { ui::stamp(dots, pw, &self.note.0); self.note.1 -= 1; }
        if self.effect.as_mut().is_some_and(|e| !e.draw(dots, pw)) { self.effect = None; }
        if self.ra.toasts.front_mut().is_some_and(|t| !t.draw(dots, pw, &self.art.map)) { self.ra.toasts.pop_front(); }
        // The window may go to another screen at any time: asked now and then.
        self.beat = self.beat.wrapping_add(1);
        if self.beat % 64 == 1 { self.rate = screen::rate(&monitor(self.hwnd).name); }
        let now = Instant::now();
        if self.free.is_some_and(|t| t < now) { self.free = None; }
        if let Some(p) = period { self.period = if self.fake && self.rate > 0 { Duration::from_secs_f64(1.0 / self.rate as f64) } else { p }; }
        let every = if period.is_some() && self.sync && self.free.is_none() { screen::every(self.rate, 1.0 / self.period.as_secs_f64()) } else { 0 };
        if self.again.is_some_and(|t| t < now) { self.screen = screen::Screen::open(self.hwnd); self.again = self.screen.is_none().then(|| now + Duration::from_secs(2)); }
        if let Some(s) = &mut self.screen {
            if s.show((cw, ch), &screen::Shown { place: (x, y, w, h), size: (pw, ph), dots: (over || !card).then_some(&dots[..]) }, every) { self.every = every; } else { (self.screen, self.again) = (None, Some(now)); }
        } else {
            (self.dib.w, self.dib.h) = (pw as i32, -(ph as i32));
            let dc = GetDC(self.hwnd);
            SetStretchBltMode(dc, 3);
            StretchDIBits(dc, x, y, w, h, 0, 0, pw as i32, ph as i32, dots.as_ptr().cast(), &self.dib, 0, 0x00CC_0020);
            for (bx, by, bw, bh) in [(0, 0, x, ch), (x + w, 0, cw - x - w, ch), (0, 0, cw, y), (0, y + h, cw, ch - y - h)] {
                if bw > 0 && bh > 0 { PatBlt(dc, bx, by, bw, bh, 0x42); }
            }
            ReleaseDC(self.hwnd, dc);
        }
        self.late.made(Instant::now());
        if over { self.filter.again(); }
        self.back = back;
    }
    /// The size at which the menu is drawn: that of its place in the window, or 1080 lines, stretched on larger ones.
    unsafe fn room(&self) -> (usize, usize) {
        let mut rc = [0; 4];
        GetClientRect(self.hwnd, &mut rc);
        let (_, _, w, h) = fit(rc[2].max(1), rc[3].max(1), MENUS);
        if h > 1080 { (1920, 1080) } else { (w.max(1) as usize, h.max(1) as usize) }
    }
    /// Menus stay sharp, whatever the filter of the games: a picture `wide` dots wide.
    unsafe fn menus(&mut self, dots: &[u32], wide: usize) {
        self.kind = 0;
        let h = dots.len() / wide;
        self.show(&Source { dots, stride: wide, sub: 0, w: wide, h, scale: &vec![(1, 1); h] }, MENUS, Some(TICK));
        self.wait(TICK);
    }
    /// Sound of a picture of the game, and what the program adds to it.
    unsafe fn hear(&mut self, pcm: &[[i16; 2]], volume: u8) {
let own = self.period.as_secs_f64();
        let longer = if self.every > 0 { longer(own, self.pace.real, self.sound.ahead(pcm.len())) } else { 1.0 };
        self.sound.bend(pcm, longer);
        let n = self.voice.len().min(self.sound.ready.len());
        for (o, v) in self.sound.ready.iter_mut().zip(self.voice.drain(..n)) { for k in 0..2 { o[k] = o[k].saturating_add(v[k]); } }
        let ready = std::mem::take(&mut self.sound.ready);
        self.sound.play(&ready, volume);
        self.sound.ready = ready;
    }
    /// The game is stopped: only what the program adds.
    unsafe fn hush(&mut self, volume: u8) { if !self.voice.is_empty() { self.hear(&[[0; 2]; RATE as usize / 60], volume); } }

    /// Where the mouse points in a picture `w` dots wide, how far it moved, and its three buttons.
    unsafe fn mouse(&mut self, w: i32, h: i32) -> ((i32, i32), (i32, i32), [bool; 3]) {
        let (mut p, mut rc) = ([0; 2], [0; 4]);
        GetCursorPos(&mut p);
        ScreenToClient(self.hwnd, &mut p);
        GetClientRect(self.hwnd, &mut rc);
        let (x, y, pw, ph) = self.view(rc[2].max(1), rc[3].max(1), shape(w as usize, h as usize));
        let part = |v: i32, n: i32| 2.0 * v as f32 / n.max(1) as f32 - 1.0;
        let (u, v) = self.filter.under(part(p[0] - x, pw), part(p[1] - y, ph));
        let at = [((u + 1.0) * w as f32 / 2.0).floor() as i32, ((v + 1.0) * h as f32 / 2.0).floor() as i32];
        let old = std::mem::replace(&mut self.point, at);
        ((at[0] - (w - 256) / 2, at[1]), (at[0] - old[0], at[1] - old[1]), [1, 2, 4].map(|k| self.front() && GetAsyncKeyState(k) < 0))
    }
    /// The pointer becomes a sight for the light guns.
    unsafe fn sight(&mut self, on: bool) {
        if std::mem::replace(&mut self.cross, on) != on { SetClassLongPtrW(self.hwnd, -12, LoadCursorW(null(), if on { 32515 } else { 32512 } as Ptr)); }
    }
    /// Until the next picture: when the screen is ready for it, or `period` after the last one.
    fn wait(&mut self, period: Duration) {
        if self.every > 0 {
            if let Some(s) = &self.screen { unsafe { s.wait(); } }
            let now = Instant::now();
            self.late.came((now - self.due).as_secs_f64() / self.period.as_secs_f64(), self.every);
            self.due = now;
            // Not held back: a timer for a while.
            if !self.pace.beat(self.period.as_secs_f64()) { (self.free, self.pace) = (Some(self.due + Duration::from_secs(2)), screen::Pace::new(TICK.as_secs_f64())); }
            return;
        }
        self.due += period;
        match self.due.checked_duration_since(Instant::now()) {
            Some(d) => std::thread::sleep(d),
            None => self.due = Instant::now(),
        }
    }
    /// Then until the last moment to read the buttons, if the screen sets the pace: see `Late`.
    fn linger(&mut self) {
        let held = self.every > 0 && self.free.is_none() && self.screen.as_ref().is_some_and(|s| s.tells());
        if held { std::thread::sleep((self.due + self.late.rest(self.period.as_secs_f64())).saturating_duration_since(Instant::now())); }
        self.late.reads(held);
    }
}
/// The key at a place of the keyboard; beyond 0x100, those of the arrows.
unsafe fn usual(place: u16) -> u16 { match place { 0x148 => 0x26, 0x150 => 0x28, 0x14B => 0x25, 0x14D => 0x27, p => MapVirtualKeyW(p as u32, 1) as u16 } }

const TICK: Duration = Duration::from_nanos(16_639_267); // 60.0988 Hz
const TICK_PAL: Duration = Duration::from_nanos(19_997_194); // 50.007 Hz

/// A game, changed by its mods.
fn read(e: &Entry, on: &[String]) -> Result<Vec<u8>, String> {
    let dir = mods_path().join(&e.name);
    mods::apply(e.place.read()?, &mods::read(&dir, on)?).map_err(|(k, why)| format!("{}\n{why}", mods::label(&on[k])))
}
/// Ready to start, translated in memory.
fn open(e: &Entry, l: &Library, rom: Vec<u8>) -> Result<Console, String> {
    let (Place::File(p) | Place::Packed { archive: p, .. }) = &e.place;
    // The program of a chip may also be beside the game, or in the folder of the launcher.
    let other = |d: &Path, n: &str| if d.as_os_str().is_empty() { None } else { Library::scan(d).part(n) };
    let mut c = Console::new(rom, &e.name, &|n| l.part(n).or_else(|| other(p.parent()?, n)).or_else(|| other(&read_config().dir, n)))?;
    c.msu = Msu::open(p.with_file_name(&e.name));
    Ok(c)
}
/// Its name for RetroAchievements, without what copiers put in front.
fn hash(rom: &[u8]) -> String { md5(if rom.len() % 0x2000 == 512 { &rom[512..] } else { rom }) }

/// What to plug in: the choice of the player, or what the game cannot do without.
fn plug(c: &mut Console, choice: u8, pads: usize) {
    let is = |l: &[&str]| l.iter().any(|n| c.title.starts_with(n));
    c.ports = match choice {
        2 => [Device::Mouse, Device::Pad], 3 => [Device::Pad, Device::Tap], 4 => [Device::Pad, Device::Scope], 5 => [Device::Pad, Device::Justifier], 1 => [Device::Pad; 2],
        _ if is(&["Ganso Pachinko Ou"]) => [Device::Pad, Device::Nothing],
        _ if is(&["Mario Paint", "Mario to Wario", "Mario & Wario"]) => [Device::Mouse, Device::Pad],
        _ if is(&["Super Scope 6", "Nintendo Scope 6", "Battle Clash", "Space Bazooka", "Metal Combat", "Yoshi's Safari", "Yoshi no Road Hunting", "Bazooka Blitzkrieg", "Destructive", "X-Zone"]) => [Device::Pad, Device::Scope],
        // These play with a pad as well: the second one keeps its place.
        _ if pads < 2 && is(&["T2 - The Arcade Game", "Operation Thunderbolt"]) => [Device::Pad, Device::Scope],
        _ if is(&["Lethal Enforcers"]) => [Device::Pad, Device::Justifier],
        _ if is(&["MACS "]) => [Device::Pad, Device::Rifle],
        _ if pads > 2 => [Device::Pad, Device::Tap],
        _ => [Device::Pad; 2],
    };
}

/// Plays until the user leaves; false if the window was closed.
/// `resume`: the state to go on from.
unsafe fn play(w: &mut Window, cfg: &mut Config, c: &mut Console, e: &Entry, on: &[String], hash: &str, resume: Option<usize>) -> bool {
    let title = &mods::title(&e.name, on);
    // A game always opens on the whole screen.
    cfg.full = true;
    cfg.enter(&e.name);
    w.ra.open(cfg, hash);
    crash::playing(title, &c.cpu.key);
    #[cfg(windows)]
    let _first = crate::audio::First::take();
    let mut battery = Battery::open(c, save_path(title, "srm"), if let (Place::File(p), true) = (&e.place, *title == e.name) { Some(p.with_extension("srm")) } else { None });
    if !battery.on { w.say(tr("SAUVEGARDE ILLISIBLE, NON REMPLACEE", "SAVE CANNOT BE READ, NOT REPLACED")); }
    let (mut past, mut count, mut now) = (Rewind::default(), 0u32, vec![]);
    // The place that F5 and F7 use: the last one saved, loaded or chosen.
    let mut slot = latest(title).unwrap_or(0);
    let shot = |w: &mut Window, c: &Console| { let s = c.screen.source(c.ppu.height()); w.shot(&s, shape(s.w, s.h)) };
    let state = |c: &mut Console| {
        let mut d = c.save();
        let s = c.screen.source(c.ppu.height());
        for j in 0..ui::SHOT.1 { for i in 0..ui::SHOT.0 { d.extend(&s.small(i, j, ui::SHOT.0, ui::SHOT.1).to_le_bytes()[..3]); } }
        d
    };
    let save = |w: &mut Window, c: &mut Console, slot: usize| {
        if write_whole(&state_path(title, slot), &state(c)).is_err() { return w.say(tr("ETAT NON SAUVE", "STATE NOT SAVED")); }
        w.effect = Some(ui::Effect::saved(slot, shot(w, c)));
        w.voice = crate::menu::saved(RATE);
    };
    let load = |w: &mut Window, c: &mut Console, slot: usize| {
        let before = shot(w, c);
        match read_state(title, slot).map(|d| c.load(&d.0)) {
            Ok(Ok(())) if slot == HERE => { w.ra.book.restart(); w.voice = crate::menu::loaded(RATE); w.say(tr("REPRISE DE LA PARTIE", "GAME RESUMED")); }
            Ok(Ok(())) => {
                w.ra.book.restart();
                // Its picture is only known once it is played: then back to the state.
                let mut now = vec![];
                c.put(&mut now);
                c.screen.skip = false;
                c.frame();
                w.effect = Some(ui::Effect::loaded(slot, before, shot(w, c)));
                w.voice = crate::menu::loaded(RATE);
                c.take(&now);
            }
            Ok(Err(why)) => w.say(why),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => w.say(tr("AUCUN ETAT SAUVE", "NO SAVED STATE")),
            Err(_) => w.say(tr("ETAT ILLISIBLE", "STATE CANNOT BE READ")),
        }
    };
    let look = |cfg: &Config| crate::ppu::Look { fine: ui::HD[cfg.tune.hd as usize], no_limit: cfg.tune.sprites, soft: cfg.tune.soft };
    w.effect = None;
    c.screen.look = look(cfg);
    c.cheat(&cheats::active(&cfg.cheats, &e.name));
    if let Some(k) = resume { load(w, c, k); }
    let mut pause: Option<Pause> = None;
    // The game behind the menu, and the settings that made it.
    let mut behind = (None, vec![]);
    let (mut screen, mut clock) = (vec![], Clock::default());
    let (mut tick, mut combo) = (0u32, false);
    // Buttons still down since a menu: not for the game until they are released.
    let mut stale = 0xFFFF;
    // Pictures shown for each one played, and whether the player asks for them one by one.
    let (mut slow, mut single) = (1u32, false);
    // Pictures in a row with the window in front: it may lose its place for an instant while it takes the whole screen.
    let mut fronted = 0u32;
    // Times the buttons went to the game: those that repeat are down two times in four, in slow motion too.
    let mut given = 0u32;
    w.due = Instant::now();
    let open = loop {
        if !w.poll(cfg) { break false; }
        tick = tick.wrapping_add(1);
        // Every five seconds.
        if tick % 300 == 0 && !battery.keep(c) { w.say(tr("SAUVEGARDE IMPOSSIBLE", "CANNOT SAVE")); }
        if let Some(t) = w.ra.poll(cfg, Some(hash)) { w.say(&t); }
        let mut wanted: Vec<String> = w.ra.toasts.iter().map(|t| t.badge.clone()).collect();
        if let Some(p) = &pause { wanted.extend(p.wanted(cfg, &w.ra.book)); }
        w.art.poll(wanted);
        let height = c.ppu.height();
        if let Some(p) = &mut pause {
            stale = 0xFFFF;
            w.pad_input();
            let choice = p.update(&w.input, cfg, (&w.ra.book, &w.art.map), &clock);
            let (wide, high) = w.room();
            // The same picture with other settings: played once more, then taken back.
            let new = look(cfg);
            if c.screen.look != new { c.screen.look = new; c.put(&mut now); c.screen.skip = false; c.frame(); c.take(&now); behind.0 = None; }
            let size = Some((cfg.tune.filter, cfg.tune.force, cfg.tune.exact, (wide, high)));
            let new = behind.0 != size;
            if new {
                let from = c.screen.source(height);
                w.dress(cfg);
                let (x, y, gw, gh) = w.view(wide as i32, high as i32, shape(from.w, from.h));
                let shot = w.through(&from, (gw.max(1) as usize, gh.max(1) as usize));
                behind = (size, vec![0; wide * high]);
                ui::behind(&mut behind.1, wide, [x, y, gw, gh], &shot);
            }
            if new || p.moves() {
                screen.clone_from(&behind.1);
                p.draw(&mut screen, wide, cfg, (&w.ra.book, &w.art.map), &clock);
            }
            w.menus(&screen, wide);
            w.hush(cfg.volume);
            // The menus took the filter off.
            w.dress(cfg);
            match choice {
                Choice::Stay => {}
                Choice::Resume => pause = None,
                Choice::Save(k) => { slot = k; save(w, c, k); pause = None; }
                Choice::Load(k) => { slot = k; load(w, c, k); pause = None; }
                Choice::Reset => { c.reset(); w.ra.book.restart(); pause = None; }
                Choice::Quit => break true,
            }
            if pause.is_none() { write_config(cfg); c.cheat(&cheats::active(&cfg.cheats, &e.name)); }
            continue;
        }
        // Keys the game uses are left to it.
        let used = w.keys;
        let free = |k: u16| !used.iter().flatten().any(|&u| u == k);
        let period = if c.io.pal != 0 { TICK_PAL } else { TICK };
        match w.input.key {
            Some(0x74) if free(0x74) => save(w, c, slot), Some(0x76) if free(0x76) => load(w, c, slot),
            Some(0x7B) if free(0x7B) => {
                let (dots, wide) = shot(w, c);
                let when = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis());
                let path = shots_path().join(format!("{title} {when}.png"));
                std::thread::spawn(move || write_whole(&path, &crate::png::write(&dots, wide)));
                w.say(tr("PHOTO PRISE", "SCREENSHOT TAKEN"));
            }
            _ => {}
        }
        // F6: the next place. F8: slower, then as usual; F9: one picture more.
        let mut one = false;
        match w.input.key {
            Some(0x75) if free(0x75) => {
                slot = (slot + 1) % ui::SLOTS;
                w.say(&trf!("EMPLACEMENT {}: {}", "SLOT {}: {}", slot + 1, if state_path(title, slot).is_file() { tr("OCCUPÉ", "USED") } else { tr("VIDE", "EMPTY") }));
            }
            Some(0x77) if free(0x77) => { slow = if single || slow >= 4 { 1 } else { slow * 2 }; single = false; w.note = if slow > 1 { (trf!("RALENTI X1/{slow}", "SLOW MOTION X1/{slow}"), 60) } else { (String::new(), 0) }; }
            Some(0x78) if free(0x78) => { if !single { w.note = (tr("F9: SUIVANTE  F8: REPRENDRE", "F9: NEXT  F8: RESUME").into(), 120); } (single, one) = (true, true); }
            _ => {}
        }
        if w.effect.as_ref().is_some_and(|e| e.holds()) {
            let s = c.screen.source(height);
            w.show(&s, shape(s.w, s.h), Some(period));
            w.wait(period);
            continue;
        }
        let beat = given / 2 % 2 != 0;
        let b = w.buttons(0, &cfg.tune, beat);
        stale &= w.buttons(0, &cfg.tune, false);
        // Backspace or the left trigger goes back in time, Tab or the right one runs faster.
        let front = w.front();
        let held = |k: u16, pull: bool| front && (pull || free(k) && GetAsyncKeyState(k as i32) < 0);
        // Unless the game has them.
        let pull = |b: u16| w.pad.now[0] & b != 0 && (0..12).all(|k| cfg.tune.plays(0, k) != b);
        let (back, fast) = (held(0x08, pull(PULL_LEFT)), held(0x09, pull(PULL_RIGHT)));
        // Escape, or Select and Start together on the pad.
        let both = w.pad.now[0] & (PAD_SELECT | PAD_START) == PAD_SELECT | PAD_START;
        // So does another window coming in front, if asked for.
        let left = fronted >= 60 && !front && cfg.rest;
        fronted = if front { fronted.saturating_add(1) } else { 0 };
        if left || w.input.back || w.input.toggle && free(0x70) || both && !combo { w.held = played(w.pad.now[0], &Tune::default(), 0); w.effect = None; w.sight(false); w.note.1 = 0; behind.0 = None; clock.rest(); w.voice = crate::menu::opening(RATE); pause = Some(Pause::new(title.clone(), if cfg.covers { format!("0/{}", e.name) } else { String::new() }, slots(title), slot, cfg, both)); }
        combo = both;
        if !back && !fast && (single && !one || !single && tick % slow != 0) {
            w.show(&c.screen.source(height), shape(c.screen.source(height).w, height as usize), Some(period));
            w.hush(cfg.volume);
            w.wait(period);
            continue;
        }
        plug(c, cfg.tune.plug, w.pad.here);
        w.sight(matches!(c.ports[1], Device::Scope | Device::Justifier | Device::Rifle));
        c.input.pads = [b & !stale, w.buttons(1, &cfg.tune, beat), w.buttons(2, &cfg.tune, beat), w.buttons(3, &cfg.tune, beat), 0];
        given = given.wrapping_add(1);
        if c.ports != [Device::Pad; 2] {
            let (at, moved, [left, right, middle]) = w.mouse(c.screen.source(height).w as i32, height as i32);
            c.input.aim = at;
            c.input.mouse = moved;
            // Mouse: left, right. Gun: fire, cursor, turbo, pause.
            c.input.buttons = left as u8 | (right as u8) << 1 | (left as u8) << 7 | (right as u8) << 6 | (middle as u8) << 5 | ((b & START != 0) as u8) << 4;
        }
        c.extra = cfg.tune.fast;
        c.screen.look = look(cfg);
        // Three times faster than it was played.
        if back && tick % 2 == 0 { past.back(c); w.ra.book.restart(); }
        let times = if fast && !back { ui::FAST[cfg.speed as usize] } else { 1 };
        // Playing ahead would show what a rewind just left.
        let ahead = if fast || back { 0 } else { cfg.tune.ahead };
        // The screen took some pictures late: the game makes up for them, unshown, or the music would run out. Not on a PC too slow for that.
        let (mut left, mut more) = (times, if fast || back || single || slow > 1 { 0 } else { CATCH });
        while left > 0 {
            left -= 1;
            c.screen.skip = left > 0 || ahead > 0;
            let from = Instant::now();
            c.frame();
            let quick = from.elapsed() < period / 4;
            count += 1;
            if !back && w.ra.frame(c, cfg) { w.voice = ui::chime(RATE); write_config(cfg); }
            if !back && count % Rewind::EVERY == 0 { past.push(c); }
            // In slow motion the music goes on, unheard: the game may wait for its end.
            if fast || back { w.sound.rest(); continue; }
            c.music();
            if !single && slow == 1 { w.hear(c.sound(), cfg.volume); }
            if more > 0 && quick && late(w.sound.ahead(0)) { (left, more, w.caught) = (1, more - 1, w.caught + 1); c.input.mouse = Default::default(); }
        }
        // The game answers some pictures late: that much is played ahead, shown, then taken back.
        if ahead > 0 {
            c.put(&mut now);
            for k in 1..=ahead { c.screen.skip = k < ahead; c.frame(); }
        }
        w.show(&c.screen.source(height), shape(c.screen.source(height).w, height as usize), if fast { None } else { Some(period) });
        clock.beat();
        if ahead > 0 { c.take(&now); }
        // The sound card has its own clock: follow it, so that its queue never runs dry nor overflows.
        w.wait(if fast { period } else { period.mul_f64(1.0 + 0.005 * w.sound.ahead(0).clamp(-1.0, 1.0)) });
        if !fast { w.linger(); }
    };
    c.screen.skip = false;
    w.effect = None;
    w.sight(false);
    // The second call waits for the first, and tries again if it failed.
    battery.keep(c);
    if !battery.keep(c) && !battery.keep(c) { eprintln!("Sauvegarde impossible ({})", battery.path.display()); }
    // After the saved game: it is the newest of the two. Not for a game only looked at.
    if cfg.auto && count > 300 && w.test.is_none() { let _ = write_whole(&state_path(title, HERE), &state(c)); }
    crash::idle();
    w.voice.clear();
    w.ra.close();
    cfg.leave();
    if w.test.is_none() { write_config(cfg); }
    open
}

/// A game given by its path, or dropped on the program: played at once.
pub fn direct(path: &Path) {
    if let Err(why) = start(&std::path::absolute(path).unwrap_or(path.into())) {
        let wide = |s: &str| s.encode_utf16().chain([0]).collect::<Vec<u16>>();
        unsafe { MessageBoxW(null(), wide(&why).as_ptr(), wide("SNES RECOMP").as_ptr(), 0x30); }
    }
}
fn start(path: &Path) -> Result<(), String> {
    let archive = path.extension().is_some_and(|e| e.eq_ignore_ascii_case("zip"));
    if !path.exists() { return Err(trf!("FICHIER ABSENT\n{}", "FILE NOT FOUND\n{}", path.display())); }
    if path.is_dir() { launcher(Some(path)); return Ok(()); }
    let l = if archive { Library::scan(path) } else { Library::default() };
    // Several games: to be chosen.
    if l.games.len() > 1 { launcher(Some(path)); return Ok(()); }
    let e = &if archive { l.games.first().ok_or(tr("AUCUN JEU ICI", "NO GAMES HERE"))?.clone() } else { Entry { name: path.file_stem().unwrap_or_default().to_string_lossy().into(), place: Place::File(path.into()) } };
    let mut cfg = read_config();
    crate::lang::set(cfg.english);
    let on = mods::active(&mods_path(), &cfg.mods, &e.name);
    let rom = read(e, &on)?;
    let hash = hash(&rom);
    let mut c = open(e, &l, rom)?;
    let title = mods::title(&e.name, &on);
    let from = if cfg.auto && kept(&title) == Kept::Left { Some(HERE) } else { None };
    unsafe {
        let mut w = Window::open(&e.name);
        play(&mut w, &mut cfg, &mut c, e, &on, &hash, from);
        DestroyWindow(w.hwnd);
    }
    Ok(())
}

/// --window <game> [pictures] [filter] [sync] [card] [tot]: as it is played, on the screen; then how regular the pictures were. `sync`: at the rate of the screen,
/// to try the synchronisation anywhere; `card`: the filters of the graphics card without one.
pub fn measure(a: &[String]) {
    let path = Path::new(&a[0]);
    let e = Entry { name: path.file_stem().unwrap_or_default().to_string_lossy().into(), place: Place::File(path.into()) };
    let mut c = match crate::bench::open(&a[0]) { Ok(c) => c, Err(why) => return println!("REFUSE {why}") };
    let (mut cfg, number) = (read_config(), |k: usize| a.get(k).and_then(|n| n.parse::<u32>().ok()));
    let has = |t: &str| a.iter().any(|a| a == t);
    unsafe {
        let mut w = Window::open(&e.name);
        (w.test, w.fake, w.force) = (Some((number(1).unwrap_or(600), vec![])), has("sync"), has("card"));
        w.late.off = has("tot");
        if let Some(f) = number(2) { cfg.tune.filter = f.min(crate::filter::names().len() as u32 - 1) as u8; }
        // Nothing stops the game while it is measured.
        cfg.rest = false;
        play(&mut w, &mut cfg, &mut c, &e, &[], "", None);
        // The first second starts everything.
        let all: Vec<f64> = w.test.take().map_or(vec![], |t| t.1).windows(2).skip(60).map(|t| (t[1] - t[0]).as_secs_f64() * 1000.0).collect();
        let mean = all.iter().sum::<f64>() / all.len().max(1) as f64;
        let off = |by: f64| all.iter().filter(|t| (*t - mean).abs() > by).count();
        #[cfg(windows)]
        let gaps = w.sound.short.as_ref().map_or(String::new(), |s| format!(" manques_son={} coupes_son={} reste_son={}", s.dry, s.cuts, s.least));
        #[cfg(not(windows))]
        let gaps = "";
        println!("image={} ecran={} par_image={} moyenne={mean:.2} pire={:.2} ecarts_1ms={} ecarts_5ms={} sur={} filtre_carte={} son={}{gaps} rattrapees={} {}", match &w.screen { Some(s) if s.graphics => "direct3d", Some(_) => "direct3d_processeur", None => "gdi" }, w.rate, w.every, all.iter().fold(0.0, |a, &b| b.max(a)), off(1.0), off(5.0), all.len(), w.screen.as_ref().is_some_and(|s| s.graphics || w.force), match (&w.sound.short, &w.sound.wave) { (Some(_), _) => "court", (_, Some(_)) => "ancien", _ => "aucun" }, w.caught, w.late);
        DestroyWindow(w.hwnd);
    }
}

/// `dir`: a folder or an archive to look into, instead of the usual one.
pub fn launcher(dir: Option<&Path>) {
    let fell = crash::recent();
    let mut cfg = read_config();
    crate::lang::set(cfg.english);
    if let Some(d) = dir { cfg.dir = std::path::absolute(d).unwrap_or(d.into()); }
    let games = |l: &Library| l.games.iter().map(|g| Game { entry: g.clone(), state: Kept::Nothing }).collect::<Vec<_>>();
    let mut library = if cfg.dir.as_os_str().is_empty() { Library::default() } else { Library::scan(&cfg.dir) };
    let mut l = Launcher::new(cfg, games(&library));
    l.mods = mods_path();
    if fell { l.status = trf!("ARRET ANORMAL LA DERNIERE FOIS, RACONTE DANS {}", "THE LAST RUN CRASHED: SEE {}", crash::path().display()); }
    let on = |l: &Launcher, e: &Entry| mods::active(&l.mods, &l.cfg.mods, &e.name);
    // One for each visit of the page of the mods: late answers do not reach the next game.
    let mut web = None;
    unsafe {
        let mut w = Window::open("SNES RECOMP");
        let mut screen: Box<Screen> = ui::blank();
        let mut preview: Option<(Entry, Result<Console, String>)> = None;
        let mut going_on = false;
        // The settings are drawn on the launcher as it was when they opened, at the size of the window.
        let (mut under, mut over): ((Option<(usize, usize)>, Vec<u32>), Vec<u32>) = ((None, vec![]), vec![]);
        while w.poll(&mut l.cfg) {
            w.pad_input();
            let input = std::mem::take(&mut w.input);
            match l.update(&input) {
                Order::Nothing => {}
                Order::Quit => break,
                Order::Rescan => { library = Library::scan(&l.cfg.dir); l.games = games(&library); l.filter(); l.status.clear(); write_config(&l.cfg); }
                Order::Play(e, resume) => {
                    preview = None;
                    write_config(&l.cfg);
                    let on = on(&l, &e);
                    let from = if resume { resumed(&mods::title(&e.name, &on)) } else { None };
                    match read(&e, &on).and_then(|rom| { let hash = hash(&rom); Ok((open(&e, &library, rom)?, hash)) }) {
                        Ok((mut c, hash)) => if !play(&mut w, &mut l.cfg, &mut c, &e, &on, &hash, from) { break; },
                        Err(why) => l.status = why.replace('\n', " "),
                    }
                    w.due = Instant::now();
                    l.filter();
                }
            }
            // The account, once connected, is kept at once.
            let token = l.cfg.token.clone();
            w.ra.poll(&mut l.cfg, None);
            if l.cfg.token != token { write_config(&l.cfg); }
            w.art.poll(l.wanted());
            if let Some((m, marks)) = l.shop() {
                let web = web.get_or_insert_with(Web::new);
                while let Ok(g) = web.got.try_recv() { m.answer(g, marks); }
                for a in m.asks.drain(..) { web.ask(a); }
                m.draw(&mut screen, marks);
                w.menus(&screen[..], ui::PW);
                preview = None;
                continue;
            }
            web = None;
            if l.still % 30 == 0 {
                let title = l.selected().map(|g| mods::title(&g.entry.name, &on(&l, &g.entry)));
                if let (Some(t), Some(g)) = (title, l.selected_mut()) { g.state = kept(&t); }
            }
            // Half a second on the same game starts its preview.
            let chosen = l.selected().map(|g| &g.entry);
            if preview.as_ref().map(|p| &p.0) != chosen { preview = None; }
            if let (None, Some(e), true) = (&preview, chosen, l.still > 30) {
                let on = on(&l, e);
                let mut c = read(e, &on).and_then(|rom| open(e, &library, rom));
                let title = mods::title(&e.name, &on);
                // Where the player left, if there is a state.
                going_on = c.as_mut().is_ok_and(|c| resumed(&title).is_some_and(|k| read_state(&title, k).is_ok_and(|d| c.load(&d.0).is_ok())));
                preview = Some((e.clone(), c));
            }
            let tick = l.still;
            let shown = match &mut preview {
                Some((_, Ok(c))) => { c.input.pads[0] = if tick % 128 < 4 && tick > 200 && !going_on { START } else { 0 }; c.frame(); let h = c.ppu.height(); Ok(c.screen.source(h)) }
                Some((_, Err(why))) => Err(why.as_str()),
                None => Err("..."),
            };
            // The settings come over the launcher as it was.
            let size = w.room();
            if l.board().is_none() || under.0 != Some(size) { l.draw(&mut screen, shown.as_ref().map_err(|e| *e), &w.art.map); }
            if let Some(b) = l.board() {
                let new = under.0 != Some(size);
                if new { under = (Some(size), vec![0; size.0 * size.1]); ui::behind(&mut under.1, size.0, [0, 0, size.0 as i32, size.1 as i32], &(screen.to_vec(), ui::PW)); }
                if new || b.moves() { over.clone_from(&under.1); b.draw(&mut over, size.0, &l.cfg); }
                w.menus(&over, size.0);
            } else { under.0 = None; w.menus(&screen[..], ui::PW); }
        }
        write_config(&l.cfg);
        DestroyWindow(w.hwnd);
    }
}

#[test]
fn sound_follows_the_screen() {
    let mut s = Sound::new();
    let (mut n, mut all) = (0, vec![]);
    for f in 0..100 {
        let pcm: Vec<_> = (0..533).map(|k| [((f * 533 + k) as f32 * 0.05).sin() * 9000.0; 2].map(|v| v as i16)).collect();
        s.bend(&pcm, 1.005);
        n += s.ready.len();
        all.extend(s.ready.iter().map(|v| v[0] as i32));
    }
    // Longer by the right amount, and without a step anywhere.
    assert!((n as i32 - 53566).abs() < 3 && all.windows(2).all(|w| (w[0] - w[1]).abs() < 460), "{n}");
}

/// Slowest and fastest screens that set the pace: what waits neither runs dry nor grows.
#[test]
fn sound_lasts_on_any_screen() {
    let own = TICK.as_secs_f64();
    for hertz in [59.94, 60.0, 60.9] {
        assert_eq!(screen::every(60, 1.0 / own), 1);
        let mut waits = 1000.0f64;
        for _ in 0..36_000 {
            // Samples made, less those heard during a picture of the screen.
            waits += 32000.0 * (own * longer(own, 1.0 / hertz, ((waits - 1000.0) / 400.0).clamp(-1.0, 1.0)) - 1.0 / hertz);
            assert!((900.0..1100.0).contains(&waits), "{hertz}: {waits}");
        }
    }
}
