# snes-recomp

Super Nintendo games recompiled to native x86-64 code, entirely in memory. A single Windows program of about 1.5 MB, nothing to install.
No game is provided.

- Double-click for the launcher, then choose the folder of your games (`.sfc`, `.smc`, `.zip`). Or drop a game on the program.
- F1 (or Esc): open and close the menu during a game, the same as in the other launchers, with the keyboard, a pad or the mouse; in the launcher, F1 opens the settings. F5 / F7: save / load state. Tab: fast forward. Backspace: rewind. F6: next slot. F8: slow motion. F9: frame by frame. F12: screenshot. F11: full screen or window.
- English or French: Settings, General, "Langue / Language". The first run follows Windows.
- Games resume where you left them. This, like every improvement, can be turned off in the settings.
- Pads: Xbox and others. Every button can be moved, with autofire, and the stick dead zone can be set. Triggers rewind and fast forward, Select + Start opens the menu.
- RetroAchievements (softcore), covers, GameBanana mods (`.ips`, `.bps`, `.ebp`, `.xdelta`, `.zspr`, also in `.zip`, `.7z`, `.rar`), cheat codes, MSU-1, light guns with the mouse.
- Picture: filters (with an LCD screen and a smoothing strength), equal pixels (whole-number scaling), HD mode 7, smoothed transparencies, no flicker, no slowdowns. Each game can have its own settings.
- Smoothness page: fast forward speed (x2, x4, x8) and "Pause in background" (on at first: the menu opens when another window comes in front).
- Some games need the program of their chip (`dsp1b.bin`, `cx4.bin`...) beside them.

Files are only kept in `%APPDATA%\snes-recomp`. If the program stops by itself, `plantage.txt` there says where.
The program is not signed: an antivirus may block it.

    cargo build --release
    cargo test --release
    python tests/essai.py target/release/snes-recomp.exe

License: GPL-3.0 or later, see [LICENSE](LICENSE). Credits and third-party notices: [LICENCES.txt](LICENCES.txt).
