//! When the program stops by itself: what it was doing is written beside the settings, for the fault to be found.
use std::{ffi::c_void, fmt::Write as _, path::PathBuf, sync::{atomic::{AtomicBool, AtomicPtr, Ordering::Relaxed}, Mutex}};

type Ptr = *const c_void;
#[repr(C)]
struct Fault { code: u32, flags: u32, more: Ptr, at: usize, n: u32, info: [usize; 15] }
#[cfg_attr(windows, link(name = "kernel32"))]
extern "system" {
    fn AddVectoredExceptionHandler(first: u32, f: extern "system" fn(*const (*const Fault, *const u8)) -> i32) -> Ptr;
    fn GetModuleHandleExW(flags: u32, at: usize, m: *mut usize) -> i32;
}

/// The game being played, and where its processor is.
static GAME: Mutex<String> = Mutex::new(String::new());
static KEY: AtomicPtr<u32> = AtomicPtr::new(std::ptr::null_mut());
static TOLD: AtomicBool = AtomicBool::new(false);

pub fn path() -> PathBuf { crate::win::config_path().with_file_name("plantage.txt") }
/// `key` must stay valid until `idle`.
pub fn playing(game: &str, key: *const u32) { if let Ok(mut g) = GAME.lock() { *g = game.into(); } KEY.store(key as *mut u32, Relaxed); }
pub fn idle() { KEY.store(std::ptr::null_mut(), Relaxed); if let Ok(mut g) = GAME.lock() { g.clear(); } }
/// The program stopped by itself since the settings were last written.
pub fn recent() -> bool {
    let when = |p: PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    when(path()).is_some_and(|t| when(crate::win::config_path()).is_none_or(|c| t > c))
}

fn tell(what: &str) {
    // Only the first fault matters.
    if TOLD.swap(true, Relaxed) { return; }
    let mut t = format!("snes-recomp {}\r\n", env!("CARGO_PKG_VERSION"));
    if let Ok(g) = GAME.try_lock() { let _ = write!(t, "jeu: {}\r\n", if g.is_empty() { "aucun" } else { &g }); }
    let key = KEY.load(Relaxed);
    if !key.is_null() { let _ = write!(t, "processeur du jeu: {:06X}\r\n", unsafe { key.read_volatile() } & 0xFF_FFFF); }
    t += what;
    let _ = std::fs::create_dir_all(path().with_file_name(""));
    let _ = std::fs::write(path(), t);
}

/// Called before anyone else, even for faults that others expect: only those of this program, or of the code it makes, are told.
extern "system" fn fault(e: *const (*const Fault, *const u8)) -> i32 {
    let (f, regs) = unsafe { let e = &*e; (&*e.0, e.1) };
    // Memory, unknown or forbidden instruction, division by zero, stack.
    if matches!(f.code, 0xC000_0005 | 0xC000_001D | 0xC000_0096 | 0xC000_0094 | 0xC000_00FD) {
        let (mut here, mut there) = (0, 0);
        unsafe { GetModuleHandleExW(6, fault as usize, &mut here); GetModuleHandleExW(6, f.at, &mut there); }
        if there == here || there == 0 {
            let place = if there == 0 { format!("code du jeu, {:X}", f.at) } else { format!("programme + {:X}", f.at - here) };
            let mut t = format!("erreur {:08X}, {place}\r\n", f.code);
            if f.code == 0xC000_0005 && f.n > 1 { let _ = write!(t, "{} {:X}\r\n", match f.info[0] { 0 => "lecture de", 1 => "ecriture de", _ => "execution de" }, f.info[1]); }
            for (k, name) in ["rax", "rcx", "rdx", "rbx", "rsp", "rbp", "rsi", "rdi", "r8", "r9", "r10", "r11", "r12", "r13", "r14", "r15"].iter().enumerate() {
                let _ = write!(t, "{name}={:X}{}", unsafe { regs.add(0x78 + k * 8).cast::<u64>().read_unaligned() }, if k % 4 == 3 { "\r\n" } else { " " });
            }
            tell(&t);
        }
    }
    0
}

pub fn watch() {
    let usual = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |i| { tell(&format!("{i}\r\n")); usual(i); }));
    unsafe { AddVectoredExceptionHandler(1, fault); }
}

/// Another copy of the tests falls on purpose, twice: here, then in code of its own.
#[test]
fn faults_are_told() {
    use std::process::{Command, Stdio};
    if let Ok(how) = std::env::var("SNES_RECOMP_FALL") {
        #[cfg(windows)]
        extern "system" { fn SetErrorMode(how: u32) -> u32; }
        // No window of Windows to say that it fell.
        #[cfg(windows)]
        unsafe { SetErrorMode(3); }
        watch();
        playing("Jeu tombe", &0x80_1234);
        if how == "0" { unsafe { std::hint::black_box(0x10 as *mut u8).write_volatile(1); } }
        let code = unsafe { crate::jit::executable(4096) };
        // Reads at the address 0x20: mov eax, [0x20].
        unsafe { std::ptr::copy_nonoverlapping([0x8Bu8, 0x04, 0x25, 0x20, 0, 0, 0, 0xC3].as_ptr(), code, 8); std::mem::transmute::<*mut u8, extern "system" fn() -> u32>(code)(); }
    }
    let dir = std::env::temp_dir().join(format!("snes-recomp-chute-{}", std::process::id()));
    for (how, place, what) in [("0", "programme + ", "ecriture de 10"), ("1", "code du jeu, ", "lecture de 20")] {
        let done = Command::new(std::env::current_exe().unwrap()).args(["--exact", "crash::faults_are_told"]).env("SNES_RECOMP_FALL", how).env("APPDATA", &dir).stdout(Stdio::null()).stderr(Stdio::null()).status().unwrap();
        let told = std::fs::read_to_string(dir.join("snes-recomp").join("plantage.txt")).unwrap_or_default();
        let _ = std::fs::remove_dir_all(&dir);
        assert!(!done.success() && [place, what, "jeu: Jeu tombe", "processeur du jeu: 801234", "rsp="].iter().all(|t| told.contains(t)), "{told}");
    }
}
