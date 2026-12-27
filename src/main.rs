//! snes-recomp: Super Nintendo games turned into native code in memory, then run. No emulated processor, nothing on disk.
#![cfg_attr(windows, windows_subsystem = "windows")]
#![allow(function_casts_as_integer)]
mod art; mod asm; mod arm; mod late; mod board; mod chips; mod cpu; mod cx4; mod crash; mod dsp; mod gsu; mod jit; mod lang; mod machine; mod nec; mod net; mod png; mod ppu; mod ra; mod sa1; mod spc; mod special; mod zip; mod state; mod msu; mod filter; mod ui; mod win; mod bench; mod mods; mod web; mod shop; mod cheats; mod font; mod menu; mod pause;
#[cfg(windows)] mod audio;
#[cfg(not(windows))] use linux::short as audio;
#[cfg(not(windows))] #[allow(dead_code)] mod linux;
#[cfg_attr(not(windows), path = "screen_linux.rs")] mod screen;

/// Windows would run a program it finds unimportant on its slowest cores, or stretch its waits.
fn full_speed() {
    #[cfg_attr(windows, link(name = "kernel32"))]
    extern "system" { fn GetCurrentProcess() -> isize; fn SetProcessInformation(p: isize, what: i32, d: *const [u32; 3], size: u32) -> i32; }
    // Power throttling: version 1, speed and timers under control, both off.
    unsafe { SetProcessInformation(GetCurrentProcess(), 4, &[1, 5, 0], 12); }
}

/// Everything is saved. Windows sometimes hangs while it unloads its own code for controllers: that part is skipped.
fn leave() -> ! {
    #[cfg_attr(windows, link(name = "kernel32"))]
    extern "system" { fn GetCurrentProcess() -> isize; fn TerminateProcess(p: isize, code: u32) -> i32; }
    unsafe { TerminateProcess(GetCurrentProcess(), 0); }
    std::process::exit(0)
}

fn main() {
    #[cfg(not(windows))]
    linux::start();
    full_speed();
    crash::watch();
    let args: Vec<String> = std::env::args().skip(1).collect();
    match args.first().map(String::as_str) {
        Some("--bench") => std::process::exit(bench::run(&args[1..])),
        Some("--many") => bench::many(),
        Some("--film") => bench::film(&args[1..]),
        Some("--states") => std::process::exit(bench::states(&args[1..])),
        Some("--list") if args.len() > 1 => bench::list(&args[1]),
        Some("--same") => bench::same(&args[1..]),
        Some("--trace") => bench::trace(&args[1..]),
        Some("--window") if args.len() > 1 => { win::measure(&args[1..]); leave() }
        Some(path) => { win::direct(std::path::Path::new(path)); leave() }
        None => { win::launcher(None); leave() }
    }
}
