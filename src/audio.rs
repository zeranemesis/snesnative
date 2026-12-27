//! Sound with little delay, straight to the mixer of Windows (WASAPI). When it cannot be had, `win.rs` uses the older way.
use std::{ffi::c_void, ptr::null, sync::{atomic::{AtomicBool, Ordering::Relaxed}, Arc, Weak}, time::Duration};

type Ptr = *const c_void;
/// Function `n` of an object of Windows, called with it.
macro_rules! com { ($o:expr, $n:literal $(, $a:expr => $t:ty)*) => {{ let o: Ptr = $o; let f: unsafe extern "system" fn(Ptr $(, $t)*) -> i32 = std::mem::transmute(*(*(o as *const *const Ptr)).add($n)); f(o $(, $a)*) }} }
#[repr(C)]
struct Guid(u32, u16, u16, [u8; 8]);
static MAKER: Guid = Guid(0xBCDE0395, 0xE52F, 0x467C, [0x8E, 0x3D, 0xC4, 0x57, 0x92, 0x91, 0x69, 0x2E]);
static LIST: Guid = Guid(0xA95664D2, 0x9614, 0x4F35, [0xA7, 0x46, 0xDE, 0x8D, 0xB6, 0x36, 0x17, 0xE6]);
static CLIENT: Guid = Guid(0x1CB9AD4C, 0xDBFA, 0x4C32, [0xB1, 0x78, 0xC2, 0xF5, 0x68, 0xA7, 0x03, 0xB2]);
static OUTPUT: Guid = Guid(0xF294ACFC, 0x3146, 0x4483, [0xA7, 0xBF, 0xAD, 0xDC, 0xA7, 0xC2, 0x60, 0xE2]);
#[repr(C)]
struct Format { tag: u16, channels: u16, rate: u32, bytes: u32, align: u16, bits: u16, extra: u16 }

#[cfg_attr(windows, link(name = "ole32"))]
extern "system" {
    fn CoInitializeEx(p: Ptr, how: u32) -> i32;
    fn CoCreateInstance(class: *const Guid, outer: Ptr, place: u32, id: *const Guid, out: *mut Ptr) -> i32;
    fn CoTaskMemFree(p: Ptr);
}

/// An object let go of at the end.
struct Com(Ptr);
impl Drop for Com { fn drop(&mut self) { if !self.0.is_null() { unsafe { com!(self.0, 2); } } } }

/// Samples kept waiting once a picture was given: that one, those that Windows takes at once (a hundredth of a second), and enough for a picture that the
/// screen missed. More on a PC that proves uneven.
const AIM: u32 = 1800; const MORE: u32 = 200; const MOST: u32 = 2400;
/// Those of a picture.
const ONE: u32 = 533;
/// Pictures during which everything starts: what runs dry then says nothing of the PC either.
const START: u32 = 60;
/// `other`: Windows prefers another output now.
pub struct Short { out: Com, client: Com, other: Arc<AtomicBool>, room: u32, aim: u32, idle: bool, full: bool,
    /// Pictures heard since it was opened, up to `START`.
    young: u32,
    /// To measure, once started: how many times nothing was left, how many pictures were cut, and the least that was left.
    pub dry: u32, pub cuts: u32, pub least: u32 }

unsafe fn outputs() -> Option<Com> { let mut l = null(); if CoCreateInstance(&MAKER, null(), 1, &LIST, &mut l) < 0 || l.is_null() { None } else { Some(Com(l)) } }
/// Headphones come and go: looks now and then at the output Windows prefers, away from the game, which may not wait for the answer.
fn watch(name: Vec<u16>, other: Weak<AtomicBool>) {
    unsafe { CoInitializeEx(null(), 0); }
    loop {
        std::thread::sleep(Duration::from_millis(1500));
        // The sound was closed.
        let Some(other) = other.upgrade() else { return };
        if unsafe { outputs().and_then(|l| usual(&l)) }.is_none_or(|u| u.1 != name) { other.store(true, Relaxed); return; }
    }
}

/// The output Windows prefers, and its name.
unsafe fn usual(list: &Com) -> Option<(Com, Vec<u16>)> {
    let mut d = null();
    if com!(list.0, 4, 0 => u32, 0 => u32, &mut d => *mut Ptr) < 0 || d.is_null() { return None; }
    let d = Com(d);
    let mut id: *const u16 = null();
    if com!(d.0, 5, &mut id => *mut *const u16) < 0 || id.is_null() { return None; }
    let name = (0..).map(|k| *id.add(k)).take_while(|&c| c != 0).collect();
    CoTaskMemFree(id.cast());
    Some((d, name))
}

impl Short {
    pub unsafe fn open(rate: u32) -> Option<Short> {
        CoInitializeEx(null(), 0);
        let (device, name) = usual(&outputs()?)?;
        let mut client = null();
        if com!(device.0, 3, &CLIENT => *const Guid, 1 => u32, null() => Ptr, &mut client => *mut Ptr) < 0 || client.is_null() { return None; }
        let client = Com(client);
        let f = Format { tag: 1, channels: 2, rate, bytes: rate * 4, align: 4, bits: 16, extra: 0 };
        // Shared with the other programs, converted by Windows; a tenth of a second at most, in tenths of microseconds.
        if com!(client.0, 3, 0 => u32, 0x8800_0000 => u32, 1_000_000 => i64, 0 => i64, &f => *const Format, null() => Ptr) < 0 { return None; }
        let (mut room, mut out) = (0, null());
        if com!(client.0, 4, &mut room => *mut u32) < 0 || room < MOST + 667 || com!(client.0, 14, &OUTPUT => *const Guid, &mut out => *mut Ptr) < 0 || out.is_null() { return None; }
        let s = Short { out: Com(out), client, other: Arc::default(), room, aim: AIM, idle: true, full: false, young: 0, dry: 0, cuts: 0, least: u32::MAX };
        s.give(AIM - ONE, |_| [0; 2]);
        if com!(s.client.0, 10) < 0 { return None; }
        let other = Arc::downgrade(&s.other);
        std::thread::spawn(move || watch(name, other));
        Some(s)
    }
    unsafe fn waiting(&self) -> Option<u32> { let mut n = 0; if com!(self.client.0, 6, &mut n => *mut u32) < 0 { None } else { Some(n) } }
    unsafe fn give(&self, n: u32, f: impl Fn(usize) -> [i16; 2]) -> bool {
        let mut to: *mut [i16; 2] = std::ptr::null_mut();
        if n == 0 { return true; }
        if com!(self.out.0, 3, n => u32, &mut to => *mut *mut [i16; 2]) < 0 || to.is_null() { return false; }
        for k in 0..n as usize { to.add(k).write_unaligned(f(k)); }
        com!(self.out.0, 4, n => u32, 0 => u32) >= 0
    }
    /// The game stopped on purpose: what runs dry then says nothing of the PC.
    pub fn rest(&mut self) { self.idle = true; }
    /// False once the output is gone, or another one is preferred: to be opened again.
    pub unsafe fn play(&mut self, pcm: &[[i16; 2]], volume: u8) -> bool {
        if self.other.load(Relaxed) { return false; }
        let Some(mut left) = self.waiting() else { return false };
        self.young = (self.young + 1).min(START);
        let counts = !self.idle && self.young == START;
        if counts { self.least = self.least.min(left); }
        // Nothing left playing: some silence ahead, so that small delays stay inaudible.
        if left == 0 {
            if counts { self.aim = (self.aim + MORE).min(MOST); self.dry += 1; }
            if !self.give(self.aim - ONE, |_| [0; 2]) { return false; }
            left = self.aim - ONE;
        }
        self.idle = false;
        // Far too much waits, as when the output slept: one clean cut, rather than a late sound or many small cuts.
        self.full = left > if self.full { self.aim - 400 } else { self.aim + 667 };
        if self.full { self.cuts += counts as u32; return true; }
        let n = (pcm.len() as u32).min(self.room.saturating_sub(left));
        self.give(n, |k| pcm[k].map(|s| (s as i32 * volume as i32 / 10) as i16))
    }
    /// From -1, nearly nothing waits, to 1, too much does, once `more` samples are given.
    pub unsafe fn ahead(&self, more: u32) -> f64 { self.waiting().map_or(0.0, |n| (((n + more) as f64 - self.aim as f64) / 400.0).clamp(-1.0, 1.0)) }
}

#[cfg_attr(windows, link(name = "kernel32"))]
extern "system" { fn LoadLibraryA(name: *const u8) -> Ptr; fn GetProcAddress(m: Ptr, name: *const u8) -> Ptr; }
/// While a game is played, Windows serves this thread before the ordinary work of other programs, and does not slow it down to save power.
pub struct First(Ptr);
impl First {
    pub unsafe fn take() -> First {
        let find = |dll: &std::ffi::CStr, name: &std::ffi::CStr| { let m = LoadLibraryA(dll.as_ptr().cast()); if m.is_null() { m } else { GetProcAddress(m, name.as_ptr().cast()) } };
        // Windows 10 does not know the second bit: the speed, then the fineness of the timers.
        let f = find(c"kernel32.dll", c"SetProcessInformation");
        if !f.is_null() {
            let f: unsafe extern "system" fn(isize, u32, *const [u32; 3], u32) -> i32 = std::mem::transmute(f);
            if f(-1, 4, &[1, 5, 0], 12) == 0 { f(-1, 4, &[1, 1, 0], 12); }
        }
        let f = find(c"avrt.dll", c"AvSetMmThreadCharacteristicsA");
        if f.is_null() { return First(null()); }
        let f: unsafe extern "system" fn(*const u8, *mut u32) -> Ptr = std::mem::transmute(f);
        First(f(c"Games".as_ptr().cast(), &mut 0))
    }
}
impl Drop for First {
    fn drop(&mut self) {
        if self.0.is_null() { return; }
        unsafe {
            let f = GetProcAddress(LoadLibraryA(c"avrt.dll".as_ptr().cast()), c"AvRevertMmThreadCharacteristics".as_ptr().cast());
            if !f.is_null() { let f: unsafe extern "system" fn(Ptr) -> i32 = std::mem::transmute(f); f(self.0); }
        }
    }
}

/// The screen misses pictures, on a busy PC: the music goes on. Windows takes a hundredth of a second at once, at moments of its own.
#[test]
fn sound_outlasts_missed_pictures() {
    use crate::win::{late, longer, CATCH};
    let (own, real, aim) = (1.0 / 60.0988, 1.0 / 60.0, AIM as f64);
    // One in a row, three, then every other picture for a whole second.
    for missed in [1, 3, 60] {
        for start in 0..10 {
            let (mut waits, mut now, mut taken) = (aim, 0.0, start as f64 * 0.001);
            let ahead = |waits: f64| ((waits - aim) / 400.0).clamp(-1.0, 1.0);
            for k in 1..20_000 {
                now += if k > 300 && k % 240 < missed { 2.0 * real } else { real };
                while taken < now { waits -= 320.0; taken += 0.010; assert!(waits > 0.0, "{missed} {k}: {waits}"); }
                for _ in 0..=CATCH {
                    waits += 32000.0 * own * longer(own, real, ahead(waits + 32000.0 * own));
                    if !late(ahead(waits)) { break; }
                }
                assert!(waits < aim + 667.0);
            }
        }
    }
}
