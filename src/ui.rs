//! Launcher, pause menu and settings, in the colours of the Super Famicom.
//! Nothing here depends on Windows, so that every screen can be drawn and tested anywhere.
use crate::lang::{self, tr, trf};
use crate::{cheats::Cheat, filter::{blend, forces, share, names, Source}, mods, pause::{Board, Wish}, shop::{wrap, Shop}, zip::Entry};
use std::{collections::HashMap, path::{Path, PathBuf}};

pub const W: usize = 428;
pub const H: usize = 240;
/// Dots of the screen for each one of the menus: words stay large, covers stay sharp.
pub const D: usize = 3;
pub const PW: usize = W * D;
pub const PH: usize = H * D;
pub type Screen = [u32; PW * PH];
/// Too large for the stack.
pub fn blank() -> Box<Screen> { vec![0; PW * PH].into_boxed_slice().try_into().unwrap() }
/// From places of the menus to dots.
pub fn dots(place: [i32; 4]) -> [i32; 4] { place.map(|v| v * D as i32) }

pub const BLACK: u32 = 0x0B0A12;
pub const WHITE: u32 = 0xFFFFFF;
pub const NIGHT: u32 = 0x2A2540;
pub const RED: u32 = 0xC8283C;
pub const PALE: u32 = 0xD6D2E6;
pub const LILAC: u32 = 0x9A8FD0;
pub const GREY: u32 = 0xA8A6B8;
/// The four buttons.
pub const BUTTON: [u32; 4] = [0xE03848, 0xF0C030, 0x3078D8, 0x30A860];
const GOLD: u32 = BUTTON[1];

pub const STAR: u8 = 97;
#[rustfmt::skip]
static FONT: [u64; 67] = [
    0,0x183C3C1818001800,0x6C6C480000000000,0x6CFE6C6CFE6C0000,0x107CD07C16FC1000,0xC6CC183066C60000,0x386C3876DCCC7600,0x1818300000000000,
    0x0C18303030180C00,0x30180C0C0C183000,0x00663CFF3C660000,0x0018187E18180000,0x0000000000181830,0x0000007E00000000,0x0000000000181800,0x060C183060C08000,
    0x384CC6C6C6643800,0x1838181818187E00,0x7CC60E3C78E0FE00,0x7E0C183C06C67C00,0x1C3C6CCCFE0C0C00,0xFCC0FC0606C67C00,0x3C60C0FCC6C67C00,0xFEC60C1830303000,
    0x7CC6C67CC6C67C00,0x7CC6C67E060C7800,0x0018180018180000,0x0018180018183000,0x0C18306030180C00,0x00007E007E000000,0x6030180C18306000,0x7CC60C1818001800,
    0x7CC6DEDEDEC07C00,0x386CC6C6FEC6C600,0xFCC6C6FCC6C6FC00,0x3C66C0C0C0663C00,0xF8CCC6C6C6CCF800,0xFEC0C0FCC0C0FE00,0xFEC0C0FCC0C0C000,0x3E60C0CEC6663E00,
    0xC6C6C6FEC6C6C600,0x7E18181818187E00,0x1E060606C6C67C00,0xC6CCD8F0F8DCCE00,0x6060606060607E00,0xC6EEFEFED6C6C600,0xC6E6F6FEDECEC600,0x7CC6C6C6C6C67C00,
    0xFCC6C6C6FCC0C000,0x7CC6C6C6DECC7A00,0xFCC6C6CEF8DCCE00,0x78CCC07C06C67C00,0x7E18181818181800,0xC6C6C6C6C6C67C00,0xC6C6C6EE7C381000,0xC6C6D6FEFEEEC600,
    0xC6EE7C387CEEC600,0x6666663C18181800,0xFE0E1C3870E0FE00,0x3C30303030303C00,0xC06030180C060200,0x3C0C0C0C0C0C3C00,0x10386CC600000000,0x00000000000000FE,
    0x4060707870604000,0x1038FE7C386C4400,0x02060CD870200000,
];

/// In a picture `wide` dots wide.
fn fill(s: &mut [u32], wide: usize, x: i32, y: i32, w: i32, h: i32, c: u32) {
    let (from, to) = (x.clamp(0, wide as i32) as usize, (x + w).clamp(0, wide as i32) as usize);
    if from < to { for row in s.chunks_exact_mut(wide).take((y + h).max(0) as usize).skip(y.max(0) as usize) { row[from..to].fill(c); } }
}
pub fn rect(s: &mut Screen, x: i32, y: i32, w: i32, h: i32, c: u32) { let [x, y, w, h] = dots([x, y, w, h]); fill(s, PW, x, y, w, h, c); }
fn letter(s: &mut [u32], wide: usize, x: i32, y: i32, g: u8, c: u32, size: i32) {
    let bits = FONT[(g as usize).wrapping_sub(32).min(66)];
    for k in 0..64 { if bits >> (63 - k) & 1 != 0 { fill(s, wide, x + k % 8 * size, y + k / 8 * size, size, size, c); } }
}
pub fn glyph(s: &mut Screen, x: i32, y: i32, g: u8, c: u32, size: i32) { let d = D as i32; letter(s, PW, x * d, y * d, g, c, size * d); }
/// A picture among the menus.
pub fn put(s: &mut Screen, place: [i32; 4], from: &[u32], fw: usize) { paste(s, PW, dots(place), from, fw); }
/// A picture `from`, `fw` dots wide, at any size and place: the same dots when the size is the same.
pub fn paste(s: &mut [u32], wide: usize, [x, y, w, h]: [i32; 4], from: &[u32], fw: usize) {
    if w <= 0 || h <= 0 || fw == 0 || from.len() < fw { return; }
    let fh = from.len() / fw;
    // Two points for each dot, both ways: smooth enough when it shrinks.
    let two = |k: i32, n: i32, of: usize| [1, 3].map(|q| (k as usize * 4 + q) * of / (n as usize * 4));
    let columns: Vec<[usize; 2]> = (x.max(0)..(x + w).min(wide as i32)).map(|i| two(i - x, w, fw)).collect();
    let half = |a: u32, b: u32| (a & b) + ((a ^ b) >> 1 & 0x7F7F7F);
    let (top, end) = (y.max(0) as usize, (y + h).clamp(0, (s.len() / wide) as i32) as usize);
    if top >= end || columns.is_empty() { return; }
    share(&mut s[top * wide..end * wide], wide, |first, part| for (j, row) in part.chunks_exact_mut(wide).enumerate() {
        let [a, b] = two((top + first + j) as i32 - y, h, fh).map(|r| &from[r * fw..][..fw]);
        let row = &mut row[x.max(0) as usize..];
        if x == 0 && w as usize == fw && std::ptr::eq(a, b) { row[..fw].copy_from_slice(a); continue; }
        for (o, &[l, r]) in row.iter_mut().zip(&columns) { *o = half(half(a[l], a[r]), half(b[l], b[r])); }
    });
}
crate::ppu::wide! { fn tint(dots: &mut [u32], c: u32, n: u32) { for d in dots.iter_mut() { *d = blend(*d, c, n); } } }
/// Part of a menu, darker: 256 for black.
pub fn dim(s: &mut Screen, place: [i32; 4], n: u32) {
    let [x, y, w, h] = dots(place);
    if n > 0 { for row in s.chunks_exact_mut(PW).skip(y as usize).take(h as usize) { tint(&mut row[x as usize..(x + w) as usize], 0, n); } }
}
/// Upper case without accents, like most cartridges.
pub fn fold(c: char) -> u8 {
    match c {
        'à' | 'â' | 'ä' | 'á' | 'ã' | 'å' | 'À' | 'Â' | 'Ä' | 'Á' | 'Ã' | 'Å' => b'A', 'é' | 'è' | 'ê' | 'ë' | 'É' | 'È' | 'Ê' | 'Ë' => b'E', 'î' | 'ï' | 'í' | 'ì' | 'Î' | 'Ï' | 'Í' => b'I',
        'ô' | 'ö' | 'ō' | 'ó' | 'ò' | 'õ' | 'ø' | 'Ô' | 'Ö' | 'Ó' | 'Õ' | 'Ø' => b'O', 'ù' | 'û' | 'ü' | 'ū' | 'ú' | 'Ù' | 'Û' | 'Ü' | 'Ú' => b'U', 'ç' | 'Ç' => b'C', 'ñ' | 'Ñ' => b'N',
        '’' | '‘' | '`' => b'\'', '“' | '”' | '«' | '»' => b'"', '~' | '–' | '—' | '•' => b'-', '…' => b'.', '\u{A0}' => b' ',
        ' '..='z' => c.to_ascii_uppercase() as u8, _ => b'?',
    }
}
pub fn text(s: &mut Screen, x: i32, y: i32, t: &str, c: u32) { for (i, ch) in t.chars().enumerate() { glyph(s, x + i as i32 * 8, y, fold(ch), c, 1); } }
/// At most `n` characters; a selected line that is too long slides.
pub fn fitted(t: &str, n: usize, slide: Option<u32>) -> String {
    let len = t.chars().count();
    if len <= n { return t.into(); }
    let Some(tick) = slide else { return t.chars().take(n - 1).chain(['.']).collect() };
    let turn = len - n + 8;
    t.chars().skip((tick as usize / 10 % turn).saturating_sub(4).min(len - n)).take(n).collect()
}
/// Black window with the double border of role-playing games.
pub fn window(s: &mut Screen, x: i32, y: i32, w: i32, h: i32) {
    rect(s, x + 1, y, w - 2, h, PALE);
    rect(s, x, y + 1, w, h - 2, PALE);
    rect(s, x + 2, y + 1, w - 4, h - 2, BLACK);
    rect(s, x + 1, y + 2, w - 2, h - 4, BLACK);
    rect(s, x + 3, y + 3, w - 6, h - 6, LILAC);
    rect(s, x + 4, y + 4, w - 8, h - 8, BLACK);
}

#[derive(Default, Clone)]
pub struct Input {
    pub up: bool, pub down: bool, pub left: bool, pub right: bool, pub ok: bool, pub back: bool, pub menu: bool,
    pub page_up: bool, pub page_down: bool, pub erase: bool,
    /// F1: opens and closes the menu.
    pub toggle: bool,
    pub text: String,
    /// Where the mouse went, in 640ths of the height of the picture; its left button, then its right one.
    pub mouse: Option<(f32, f32)>, pub click: bool, pub away: bool,
    /// Last key pressed, as a Windows virtual key.
    pub key: Option<u16>,
    /// Last button pressed on a pad, by its number in `PHYSICAL`.
    pub pad: Option<u8>,
}

/// Buttons in the order of `machine::Input::pads`, from the highest bit down.
pub fn buttons() -> [&'static str; 12] { ["B", "Y", "Select", "Start", tr("Haut", "Up"), tr("Bas", "Down"), tr("Gauche", "Left"), tr("Droite", "Right"), "A", "X", "L", "R"] }
/// Those of a pad of today, named as on an Xbox one.
pub fn physical() -> [&'static str; 16] { [tr("Haut", "Up"), tr("Bas", "Down"), tr("Gauche", "Left"), tr("Droite", "Right"), "Start", "Select", tr("Stick gauche", "Left stick"), tr("Stick droit", "Right stick"), "LB", "RB", tr("Gâchette gauche", "Left trigger"), tr("Gâchette droite", "Right trigger"), "A", "B", "X", "Y"] }
/// The one that usually plays each button of the console: at the same place under the thumb.
pub const USUAL: [u8; 12] = [12, 14, 5, 4, 0, 1, 2, 3, 13, 15, 8, 9];
/// Buttons of the console that can be moved: all but the arrows.
pub const MOVED: [usize; 8] = [0, 1, 8, 9, 10, 11, 2, 3];
pub type Keys = [u16; 12];
/// Places on the keyboard, whatever is printed on the keys: the four buttons keep their shape. A second player has the middle.
pub const PLACES: [Keys; 2] = [[0x2C, 0x1E, 0x2A, 0x1C, 0x148, 0x150, 0x14B, 0x14D, 0x2D, 0x1F, 0x10, 0x11], [0x22, 0x14, 0x30, 0x31, 0x17, 0x25, 0x24, 0x26, 0x23, 0x15, 0x06, 0x07]];

/// The usual keys on the keyboard of this PC, once known: letters move from one country to another.
pub static USUAL_KEYS: std::sync::OnceLock<[Keys; 2]> = std::sync::OnceLock::new();
/// The key of a button.
pub fn own_key(c: &Config, player: usize, b: usize) -> String { key_name(if c.keys[player][b] != 0 { c.keys[player][b] } else { USUAL_KEYS.get().map_or(0, |k| k[player][b]) }) }
fn key_name(k: u16) -> String {
    match k {
        0x30..=0x39 | 0x41..=0x5A => (k as u8 as char).to_string(),
        0x60..=0x69 => trf!("Pavé {}", "Numpad {}", k - 0x60), 0x70..=0x7B => format!("F{}", k - 0x6F),
        0 => tr("D'origine", "Default").into(), 0x0D => tr("Entrée", "Enter").into(), 0x10 => tr("Maj", "Shift").into(), 0x11 => "Ctrl".into(), 0x12 => "Alt".into(), 0x20 => tr("Espace", "Space").into(), 0x09 => "Tab".into(), 0x08 => tr("Retour", "Backspace").into(),
        0x25 => tr("Gauche", "Left").into(), 0x26 => tr("Haut", "Up").into(), 0x27 => tr("Droite", "Right").into(), 0x28 => tr("Bas", "Down").into(),
        _ => trf!("Touche {k}", "Key {k}"),
    }
}

/// Choices of the settings: what they say, and what they do.
pub const HD: [u8; 3] = [1, 2, 4];
pub fn hd() -> [&'static str; 3] { [tr("D'origine", "Default"), "×2", "×4"] }
pub fn ahead() -> [&'static str; 4] { [tr("D'origine", "Default"), tr("1 image plus tôt", "1 frame earlier"), tr("2 images plus tôt", "2 frames earlier"), tr("3 images plus tôt", "3 frames earlier")] }
pub fn plugs() -> [&'static str; 6] { [tr("Automatique", "Automatic"), tr("Manettes", "Pads"), tr("Souris", "Mouse"), tr("4-5 joueurs", "4-5 players"), "Super Scope", "Justifier"] }

/// Speeds of fast forward, and how far a stick must go, in hundredths.
pub const FAST: [u32; 3] = [2, 4, 8];
pub const DEAD: [u8; 5] = [15, 25, 37, 50, 65];

/// An achievement won that the server does not know yet: player, number, hash of the game, and when.
#[derive(Clone, PartialEq, Debug)]
pub struct Waiting { pub user: String, pub id: u32, pub hash: String, pub when: u64 }

/// What a game may have of its own.
#[derive(Clone, PartialEq, Debug)]
pub struct Tune {
    /// Numbers in `filter::names`, `HD`, `plugs`; pictures played ahead.
    pub filter: u8, pub hd: u8, pub ahead: u8, pub plug: u8,
    /// Without the limits of the console: sprites on a line, speed of the processor.
    pub sprites: bool, pub fast: bool,
    /// Transparencies on 8 bits.
    pub soft: bool,
    /// Number in `filter::forces`; dots all of the same size, even if the picture gets smaller.
    pub force: u8, pub exact: bool,
    /// For both players: 0 for the usual button, or one more than its number in `physical`; then those that fire by themselves, as in `machine::Input::pads`.
    pub pads: [[u8; 12]; 2], pub turbo: [u16; 2],
}
impl Default for Tune { fn default() -> Tune { Tune { filter: 0, hd: 2, ahead: 0, plug: 0, sprites: true, fast: false, soft: true, force: 2, exact: false, pads: [[0; 12]; 2], turbo: [0; 2] } } }
impl Tune {
    fn set(&mut self, k: &str, v: &str) {
        let below = |n: usize, or: u8| v.parse().ok().filter(|&f: &u8| (f as usize) < n).unwrap_or(or);
        fn all<T: std::str::FromStr + Copy, const N: usize>(v: &str, good: impl Fn(T) -> bool, to: &mut [T; N]) {
            let l: Vec<T> = v.split(',').filter_map(|n| n.parse().ok()).filter(|&n| good(n)).collect();
            if let Ok(l) = l.try_into() { *to = l; }
        }
        match k {
            "filtre" => self.filter = below(names().len(), 0),
            "mode7" => self.hd = below(HD.len(), 2),
            "avance" => self.ahead = below(ahead().len(), 0),
            "branche" => self.plug = below(plugs().len(), 0),
            "sprites" => self.sprites = v == "1",
            "rapide" => self.fast = v == "1",
            "doux" => self.soft = v == "1",
            "lissage" => self.force = below(forces().len(), 2),
            "entiers" => self.exact = v == "1",
            "manette1" => all(v, |n| n <= 16, &mut self.pads[0]),
            "manette2" => all(v, |n| n <= 16, &mut self.pads[1]),
            "tir" => all(v, |_| true, &mut self.turbo),
            _ => {}
        }
    }
    fn write(&self, end: &str) -> String {
        fn all<T: ToString>(l: &[T]) -> String { l.iter().map(T::to_string).collect::<Vec<_>>().join(",") }
        [("filtre", self.filter.to_string()), ("mode7", self.hd.to_string()), ("avance", self.ahead.to_string()), ("branche", self.plug.to_string()), ("sprites", (self.sprites as u8).to_string()), ("rapide", (self.fast as u8).to_string()), ("doux", (self.soft as u8).to_string()), ("lissage", self.force.to_string()), ("entiers", (self.exact as u8).to_string()),
            ("manette1", all(&self.pads[0])), ("manette2", all(&self.pads[1])), ("tir", all(&self.turbo))].map(|(k, v)| format!("{k}={v}{end}")).concat()
    }
    /// The button of a pad that plays button `k` of the console, as a bit.
    pub fn plays(&self, player: usize, k: usize) -> u16 { 1 << match self.pads[player.min(1)][k] { 0 => USUAL[k], n => n - 1 } }
}

#[derive(Clone, PartialEq, Debug)]
pub struct Config {
    pub dir: PathBuf, pub full: bool,
    /// In use now; then those of every game while one plays with its own; then the games that have their own.
    pub tune: Tune, common: Option<Tune>, own: Vec<(String, Tune)>,
    /// The one being played.
    pub game: String,
    /// 0 to 10.
    pub volume: u8,
    /// Pictures follow the screen; covers from the Internet; games go on where they were left; texts in English.
    pub sync: bool, pub covers: bool, pub auto: bool, pub english: bool,
    /// Numbers in `FAST` and `DEAD`; the game stops while another window is in front.
    pub speed: u8, pub dead: u8, pub rest: bool,
    /// Of both players; 0 for the usual one.
    pub keys: [Keys; 2],
    pub favorites: Vec<String>, pub recents: Vec<String>,
    /// `game|patch` for each patch that is on.
    pub mods: Vec<String>,
    pub cheats: Vec<Cheat>,
    /// RetroAchievements: the token stands for the password, which is never kept.
    pub user: String, pub token: String, pub waiting: Vec<Waiting>,
    /// Not written: name and password to try, what the server said, and whether to show the folder of the pictures taken.
    pub ask: Option<(String, String)>, pub said: String, pub show: bool,
}
impl Default for Config {
    fn default() -> Config {
        Config { dir: PathBuf::new(), full: true, tune: Tune::default(), common: None, own: vec![], game: String::new(), volume: 10, sync: true, covers: true, auto: true, english: lang::usual(), speed: 1, dead: 2, rest: true, keys: [[0; 12]; 2], favorites: vec![], recents: vec![], mods: vec![], cheats: vec![],
            user: String::new(), token: String::new(), waiting: vec![], ask: None, said: String::new(), show: false }
    }
}
impl Config {
    pub fn read(t: &str) -> Config {
        let mut c = Config::default();
        for (k, v) in t.lines().filter_map(|l| l.split_once('=')) {
            match k {
                "dossier" => c.dir = v.into(),
                "plein_ecran" => c.full = v == "1",
                "volume" => c.volume = v.parse().ok().filter(|&n| n < 11).unwrap_or(10),
                "synchro" => c.sync = v == "1",
                "jaquettes" => c.covers = v == "1",
                "reprise" => c.auto = v == "1",
                "avance_rapide" => c.speed = v.parse().ok().filter(|&n: &u8| (n as usize) < FAST.len()).unwrap_or(1),
                "stick" => c.dead = v.parse().ok().filter(|&n: &u8| (n as usize) < DEAD.len()).unwrap_or(2),
                "pause" => c.rest = v == "1",
                "langue" => c.english = v == "en",
                "touches" | "touches2" => {
                    let list: Vec<u16> = v.split(' ').filter_map(|k| k.parse().ok()).collect();
                    if let Ok(list) = list.try_into() { c.keys[(k == "touches2") as usize] = list; }
                }
                "favori" => c.favorites.push(v.into()),
                "recent" => c.recents.push(v.into()),
                "mod" => c.mods.push(v.into()),
                "code" => if let [on, game, line] = v.splitn(3, '|').collect::<Vec<_>>()[..] { c.cheats.push(Cheat { on: on == "1", game: game.into(), line: line.into() }); },
                "propre" => if let Some((game, l)) = v.split_once('|') {
                    let mut t = Tune::default();
                    for (k, v) in l.split(' ').filter_map(|l| l.split_once('=')) { t.set(k, v); }
                    c.own.push((game.into(), t));
                },
                "compte" => c.user = v.into(),
                "jeton" => c.token = v.into(),
                // Names of players hold no space.
                "attente" => if let [user, id, hash, when] = v.split(' ').collect::<Vec<_>>()[..] {
                    if let (Ok(id), Ok(when)) = (id.parse(), when.parse()) { c.waiting.push(Waiting { user: user.into(), id, hash: hash.into(), when }); }
                },
                // What is plugged in is only kept for a game.
                "branche" => {}
                _ => c.tune.set(k, v),
            }
        }
        c
    }
    pub fn write(&self) -> String {
        let keys = self.keys.map(|k| k.map(|k| k.to_string()).join(" "));
        let mut t = format!("dossier={}\nplein_ecran={}\nvolume={}\nsynchro={}\njaquettes={}\nreprise={}\nlangue={}\ntouches={}\ntouches2={}\ncompte={}\njeton={}\n", self.dir.display(), self.full as u8, self.volume, self.sync as u8, self.covers as u8, self.auto as u8, if self.english { "en" } else { "fr" }, keys[0], keys[1], self.user, self.token);
        t += &format!("avance_rapide={}\nstick={}\npause={}\n", self.speed, self.dead, self.rest as u8);
        t += &self.common.as_ref().unwrap_or(&self.tune).write("\n");
        for (game, own) in &self.own { let own = if self.own() && *game == self.game { &self.tune } else { own }; t += &format!("propre={game}|{}\n", own.write(" ").trim_end()); }
        for f in &self.favorites { t += &format!("favori={f}\n"); }
        for r in &self.recents { t += &format!("recent={r}\n"); }
        for m in &self.mods { t += &format!("mod={m}\n"); }
        for c in &self.cheats { t += &format!("code={}|{}|{}\n", c.on as u8, c.game, c.line); }
        for w in &self.waiting { t += &format!("attente={} {} {} {}\n", w.user, w.id, w.hash, w.when); }
        t
    }
    /// A game starts, with its own settings if it has some.
    pub fn enter(&mut self, game: &str) {
        self.leave();
        self.game = game.into();
        self.tune.plug = 0;
        if let Some(o) = self.own.iter().find(|o| o.0 == game) { self.common = Some(std::mem::replace(&mut self.tune, o.1.clone())); }
    }
    pub fn leave(&mut self) {
        if let Some(t) = self.common.take() { let own = std::mem::replace(&mut self.tune, t); if let Some(o) = self.own.iter_mut().find(|o| o.0 == self.game) { o.1 = own; } }
        self.game.clear();
    }
    pub fn own(&self) -> bool { self.common.is_some() }
    /// The game being played gets its own settings, from those in use, or goes back to those of every game.
    pub fn turn_own(&mut self) {
        match self.common.take() {
            Some(t) => { self.tune = t; self.own.retain(|o| o.0 != self.game); }
            None => { self.common = Some(self.tune.clone()); self.own.push((self.game.clone(), self.tune.clone())); }
        }
    }
}

pub fn step(at: usize, n: usize, i: &Input) -> usize {
    if n == 0 { return 0; }
    if i.down { (at + 1) % n } else if i.up { (at + n - 1) % n } else { at }
}

/// Writes a message at the bottom left of a finished picture, `w` dots wide.
pub fn stamp(dots: &mut [u32], w: usize, t: &str) {
    let h = (dots.len() / w) as i32;
    let size = (h / H as i32).max(1);
    fill(dots, w, 8 * size, h - 20 * size, (t.chars().count() as i32 * 8 + 4) * size, 12 * size, BLACK);
    for (k, c) in t.chars().enumerate() { letter(dots, w, (10 + k as i32 * 8) * size, h - 18 * size, fold(c), WHITE, size); }
}

/// Pictures by name: achievements, covers, mods. Width, then dots; none when they cannot be had.
pub type Pictures = HashMap<String, Option<(usize, Vec<u32>)>>;
/// An achievement just won: slides in at the top, stays, and leaves.
pub struct Toast { pub title: String, pub text: String, pub badge: String, pub at: u32 }
impl Toast {
    const MOVE: u32 = 20;
    const STAY: u32 = 240;
    pub fn new(title: String, text: String, badge: String) -> Toast { Toast { title, text, badge, at: 0 } }
    /// Over a finished picture, `w` dots wide; false once it is over.
    pub fn draw(&mut self, dots: &mut [u32], w: usize, badges: &Pictures) -> bool {
        let (wide, size) = (w as i32, (dots.len() as i32 / w as i32 / 240).max(1));
        // On a narrow window the end of the words goes.
        let n = (((wide / size - 60) / 8).max(4) as usize).min(self.title.chars().count().max(self.text.chars().count()).clamp(16, 38));
        let (tw, th) = ((n as i32 * 8 + 48) * size, 40 * size);
        let shown = slow(self.at + 1, Self::MOVE) - slow(self.at.saturating_sub(Self::MOVE + Self::STAY), Self::MOVE);
        let (x, y) = ((wide - tw) / 2, (shown * (th + 8 * size) as f32) as i32 - th);
        fill(dots, w, x - size, y - size, tw + 2 * size, th + 2 * size, GOLD);
        fill(dots, w, x, y, tw, th, BLACK);
        match badges.get(&self.badge) {
            // It turns twice on itself.
            Some(Some((bw, b))) => { let bs = ((32 * size) as f32 * (slow(self.at.saturating_sub(Self::MOVE / 2), 50) * std::f32::consts::TAU).cos().abs()) as i32; paste(dots, w, [x + 20 * size - bs / 2, y + 4 * size, bs, 32 * size], b, *bw); }
            _ => letter(dots, w, x + 8 * size, y + 8 * size, STAR, GOLD, 3 * size),
        }
        for (t, dy, c) in [(&self.title, 9, GOLD), (&self.text, 23, WHITE)] {
            for (k, ch) in fitted(t, n, Some(self.at)).chars().enumerate() { letter(dots, w, x + (42 + k as i32 * 8) * size, y + dy * size, fold(ch), c, size); }
        }
        // A light crosses it, and stars fly out of the badge.
        let gleam = x + (self.at as i32 - Self::MOVE as i32) * 9 * size;
        let tall = (dots.len() / w) as i32;
        for j in (-y).max(0)..th.min(tall - y) {
            let row = (y + j) as usize * w;
            let at = |v: i32| row + v.clamp(x.max(0), (x + tw).min(wide)) as usize;
            for c in &mut dots[at(gleam - j)..at(gleam - j + 14 * size)] { *c = blend(*c, WHITE, 90); }
        }
        let t = slow(self.at.saturating_sub(Self::MOVE), 45);
        if t > 0.0 && t < 0.98 {
            for k in 0..12 {
                let (sin, cos) = (k as f32 * std::f32::consts::TAU / 12.0).sin_cos();
                let far = t * (if k % 2 == 0 { 70 } else { 46 } * size) as f32;
                letter(dots, w, x + 16 * size + (cos * far) as i32, y + 16 * size + (sin * far) as i32, STAR, if k % 2 == 0 { GOLD } else { WHITE }, size);
            }
        }
        self.at += 1;
        self.at < 2 * Self::MOVE + Self::STAY
    }
}

/// Places for saved states, each with the colour of a button.
pub const SLOTS: usize = 6;
/// The picture kept with a state.
pub const SHOT: (usize, usize) = (112, 84);
pub struct Slot { pub shot: Vec<u32>, /** Seconds since then. */ pub age: u64 }
pub type Slots = [Option<Slot>; SLOTS];

/// From 0 to 1, slower and slower.
pub fn slow(at: u32, n: u32) -> f32 { let t = 1.0 - (at as f32 / n as f32).min(1.0); 1.0 - t * t * t }
pub fn between(a: [i32; 4], b: [i32; 4], t: f32) -> [i32; 4] { std::array::from_fn(|k| a[k] + ((b[k] - a[k]) as f32 * t).round() as i32) }

/// Over the game: the picture shrinks into a card when a state is saved, and grows out of it when it comes back.
/// Each picture comes with its width.
pub struct Effect { save: bool, slot: usize, before: (Vec<u32>, usize), after: (Vec<u32>, usize), at: u32 }
impl Effect {
    /// Pictures for the card to move, for it to be read, and to leave.
    const MOVE: u32 = 24;
    const STAY: u32 = 80;
    const LEAVE: u32 = 14;
    pub fn saved(slot: usize, shot: (Vec<u32>, usize)) -> Effect { Effect { save: true, slot, before: (vec![], 0), after: shot, at: 0 } }
    /// From the picture that is left to the one of the state.
    pub fn loaded(slot: usize, mut before: (Vec<u32>, usize), after: (Vec<u32>, usize)) -> Effect { tint(&mut before.0, 0, 128); Effect { save: false, slot, before, after, at: 0 } }
    /// The game waits until its picture is there.
    pub fn holds(&self) -> bool { !self.save && self.at < Self::MOVE }
    /// Over a finished picture, `w` dots wide; false once it is over.
    pub fn draw(&mut self, dots: &mut [u32], w: usize) -> bool {
        let (wide, h) = (w as i32, (dots.len() / w) as i32);
        let size = (h / H as i32).max(1);
        let color = BUTTON[self.slot % 4];
        // The name goes below the card.
        let name = trf!("ETAT {} {}", "STATE {} {}", self.slot + 1, if self.save { tr("SAUVE", "SAVED") } else { tr("CHARGE", "LOADED") });
        let cw = (name.len() as i32 * 8 + 12) * size;
        let (bar, ch) = (16 * size, cw * h / wide);
        let away = slow((self.at + 1).saturating_sub(Self::MOVE + Self::STAY), Self::LEAVE);
        let x = wide - cw - 8 * size + (away * (cw + 12 * size) as f32) as i32;
        let (full, card) = ([0, 0, wide, h], [x, h - ch - bar - 8 * size, cw, ch]);
        let t = slow(self.at, Self::MOVE);
        let place = if self.save { between(full, card, t) } else { between(card, full, t * t) };
        if self.holds() {
            paste(dots, w, full, &self.before.0, self.before.1);
        }
        if self.save || self.holds() {
            let [x, y, cw, ch] = place;
            let edge = 2 * size;
            fill(dots, w, x - edge, y - edge, cw + 2 * edge, ch + 2 * edge, color);
            paste(dots, w, place, &self.after.0, self.after.1);
        }
        if !self.holds() && self.at >= Self::MOVE * 2 / 3 {
            let (x, y) = (card[0] - 2 * size, h - bar - 8 * size);
            fill(dots, w, x, y, cw + 4 * size, bar, color);
            fill(dots, w, x + 2 * size, y + 2 * size, cw, bar - 4 * size, BLACK);
            for (k, c) in name.chars().enumerate() { letter(dots, w, x + (8 + k as i32 * 8) * size, y + 4 * size, fold(c), WHITE, size); }
        }
        // A single soft flash.
        let flash = if self.save { 8u32.saturating_sub(self.at) * 14 } else { 0 };
        if flash > 0 { share(dots, w, |_, part| tint(part, WHITE, flash)); }
        self.at += 1;
        self.at < Self::MOVE + Self::STAY + Self::LEAVE
    }
}

/// Two notes going up, for an achievement, `rate` samples a second.
pub fn chime(rate: u32) -> Vec<[i16; 2]> {
    let n = rate / 5;
    (0..n).map(|k| {
        let first = k < n / 3;
        let t = (if first { k } else { k - n / 3 }) as f32 / rate as f32;
        let v = (t * if first { 784.0 } else { 1175.0 } * std::f32::consts::TAU).sin() * (-t * 22.0).exp() * 5000.0;
        [v as i16; 2]
    }).collect()
}
/// What is behind the menu, on a picture `wide` dots wide.
pub fn behind(s: &mut [u32], wide: usize, place: [i32; 4], (dots, w): &(Vec<u32>, usize)) { s.fill(0); paste(s, wide, place, dots, *w); }
/// The picture of a game among the menus, in its usual shape.
pub fn picture(s: &mut Screen, from: &Source, (x, y, w, h): (usize, usize, usize, usize)) {
    // Lines of the mode 7 may be finer than the others.
    let k = from.scale.iter().take(from.h).map(|l| l.0).max().unwrap_or(1).min(2) as usize;
    let (fw, fh) = (from.w * k, from.h * k);
    let d: Vec<u32> = (0..fw * fh).map(|i| { from.small(i % fw, i / fw, fw, fh) }).collect();
    put(s, [x, y, w, h].map(|v| v as i32), &d, fw);
}

/// Keys and what they do, written `KEY:WORDS`, two spaces between them: each key is drawn as one.
pub fn keys(s: &mut Screen, mut x: i32, y: i32, t: &str, c: u32) {
    for part in t.split("  ") {
        let words = match part.split_once(':') {
            Some((key, words)) if !key.contains(' ') => {
                let w = key.chars().count() as i32 * 8 + 5;
                rect(s, x, y - 3, w, 13, LILAC);
                rect(s, x, y - 3, w, 11, PALE);
                text(s, x + 3, y - 1, key, BLACK);
                x += w + 4;
                words
            }
            _ => part,
        };
        text(s, x, y, words, c);
        x += words.chars().count() as i32 * 8 + 10;
    }
}
/// Window in the middle, above the keys.
pub fn menu(s: &mut Screen, title: &str, lines: &[(String, String)], at: usize, tick: u32) {
    const WIDE: i32 = 296;
    let step = if lines.len() > 10 { 12 } else { 15 };
    let h = 32 + lines.len() as i32 * step;
    let (x, y) = ((W as i32 - WIDE) / 2, ((200 - h) / 2).max(2));
    window(s, x, y, WIDE, h);
    rect(s, x + 4, y + 4, WIDE - 8, 15, LILAC);
    let title = fitted(title, 34, Some(tick));
    text(s, W as i32 / 2 - title.chars().count() as i32 * 4, y + 8, &title, BLACK);
    let top = y + 24;
    if at < lines.len() { rect(s, x + 6, top + at as i32 * step, WIDE - 12, step, RED); }
    for (k, (name, value)) in lines.iter().enumerate() {
        let (ly, on) = (top + k as i32 * step + (step - 8) / 2, k == at);
        text(s, x + 14, ly, name, if on { WHITE } else { GREY });
        text(s, x + WIDE - 14 - value.chars().count() as i32 * 8, ly, value, if on { WHITE } else { PALE });
    }
}

/// Moves among `n` things on lines of `wide`.
fn walk(at: usize, n: usize, wide: usize, i: &Input) -> usize {
    let last = n.saturating_sub(1);
    if i.right { (at + 1).min(last) } else if i.left { at.saturating_sub(1) }
    else if i.down { if at + wide <= last { at + wide } else if at / wide < last / wide { last } else { at } }
    else if i.up { if at >= wide { at - wide } else { at } } else { at }
}
/// First line to show for the selected one to be in the middle of three.
fn first(at: usize, n: usize, wide: usize) -> usize { (at / wide).saturating_sub(1).min(n.div_ceil(wide).saturating_sub(3)) }

pub struct Game {
    pub entry: Entry,
    /// Only known for the selected game.
    pub state: Kept,
}
/// What a game can go on from: a state saved by the player, or the moment it was left.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kept { Nothing, State, Left }
#[derive(Clone, Copy)]
enum Action { Play, Resume, Star, Mods }

enum View { List, Mods(Box<Shop>), Actions(usize), Settings(Board), Folder { path: PathBuf, list: Vec<String>, at: usize } }
#[derive(PartialEq, Debug)]
/// `Play`: from its saved state or not.
pub enum Order { Nothing, Play(Entry, bool), Rescan, Quit }

fn tabs() -> [&'static str; 3] { [tr("TOUS", "ALL"), tr("FAVORIS", "FAVORITES"), tr("RECENTS", "RECENT")] }
const ROWS: usize = 15;
const NAME: usize = 22;
/// Covers side by side.
const COLUMNS: usize = 3;

pub struct Launcher {
    pub cfg: Config, pub games: Vec<Game>,
    /// Games of the current tab that match the search.
    shown: Vec<usize>, at: usize, tab: usize, search: String,
    view: View, pub status: String, pub tick: u32,
    /// Ticks since the selection last moved.
    pub still: u32,
    /// Folder of the mods.
    pub mods: PathBuf,
    /// First line of covers shown, on its way.
    slide: f32,
    /// Background, on its way to the colour of the chosen cover.
    tint: std::cell::Cell<u32>,
}

fn folders(p: &Path) -> Vec<String> {
    // Without a parent: the drives.
    #[cfg(not(windows))]
    if p.as_os_str().is_empty() { return crate::linux::drives(); }
    if p.as_os_str().is_empty() { return ('A'..='Z').map(|d| format!("{d}:\\")).filter(|d| Path::new(d).is_dir()).collect(); }
    let mut l: Vec<String> = std::fs::read_dir(p).into_iter().flatten().flatten().filter(|e| e.path().is_dir()).map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| cfg!(windows) || !n.starts_with('.')).collect();
    l.sort_by_key(|n| n.to_lowercase());
    l.insert(0, "..".into());
    l.insert(0, tr("CHOISIR CE DOSSIER", "CHOOSE THIS FOLDER").into());
    l
}

impl Launcher {
    pub fn new(cfg: Config, games: Vec<Game>) -> Launcher {
        let mut l = Launcher { cfg, games, shown: vec![], at: 0, tab: 0, search: String::new(), view: View::List, status: String::new(), tick: 0, still: 0, mods: PathBuf::new(), slide: 0.0, tint: NIGHT.into() };
        l.filter();
        if l.games.is_empty() { l.browse(); }
        l
    }
    fn browse(&mut self) {
        let path = if self.cfg.dir.is_dir() { self.cfg.dir.clone() } else { PathBuf::new() };
        self.view = View::Folder { list: folders(&path), path, at: 0 };
    }
    pub fn filter(&mut self) {
        let words: Vec<String> = self.search.to_lowercase().split_whitespace().map(String::from).collect();
        let keep = |g: &Game| {
            let name = g.entry.name.to_lowercase();
            words.iter().all(|w| name.contains(w)) && match self.tab { 1 => self.cfg.favorites.contains(&g.entry.name), 2 => self.cfg.recents.contains(&g.entry.name), _ => true }
        };
        self.shown = (0..self.games.len()).filter(|&i| keep(&self.games[i])).collect();
        if self.tab == 2 { let r = &self.cfg.recents; let g = &self.games; self.shown.sort_by_key(|&i| r.iter().position(|n| *n == g[i].entry.name)); }
        self.at = self.at.min(self.shown.len().saturating_sub(1));
        self.still = 0;
    }
    pub fn selected(&self) -> Option<&Game> { self.shown.get(self.at).map(|&i| &self.games[i]) }
    pub fn selected_mut(&mut self) -> Option<&mut Game> { self.shown.get(self.at).map(|&i| &mut self.games[i]) }
    /// What can be done with a game.
    fn actions(&self, g: &Game) -> Vec<(Action, &'static str)> {
        let mut l = match g.state {
            Kept::Nothing => vec![(Action::Play, tr("JOUER", "PLAY"))],
            Kept::State => vec![(Action::Play, tr("JOUER", "PLAY")), (Action::Resume, tr("REPRENDRE L'ETAT", "RESUME STATE"))],
            Kept::Left => vec![(Action::Resume, tr("REPRENDRE", "RESUME")), (Action::Play, tr("JOUER DU DEBUT", "PLAY FROM START"))],
        };
        l.push((Action::Mods, "MODS"));
        l.push((Action::Star, if self.cfg.favorites.contains(&g.entry.name) { tr("PLUS FAVORI", "NOT A FAVORITE") } else { tr("FAVORI", "FAVORITE") }));
        l
    }
    /// Pictures to look for: the covers on the screen and just below, once the player stops there.
    pub fn wanted(&self) -> Vec<String> {
        if !self.cfg.covers || self.still < 8 { return vec![]; }
        self.shown.iter().skip(first(self.at, self.shown.len(), COLUMNS) * COLUMNS).take(4 * COLUMNS).map(|&g| cover(&self.games[g])).collect()
    }

    /// The page of the mods, when it is open, and the marks it changes.
    pub fn shop(&mut self) -> Option<(&mut Shop, &mut Vec<String>)> { if let View::Mods(m) = &mut self.view { Some((m, &mut self.cfg.mods)) } else { None } }

    pub fn update(&mut self, i: &Input) -> Order {
        self.tick = self.tick.wrapping_add(1);
        self.still = self.still.saturating_add(1);
        self.slide += (first(self.at, self.shown.len(), COLUMNS) as f32 - self.slide) * 0.25;
        match &mut self.view {
            View::Mods(m) => if m.update(i, &mut self.cfg.mods) { self.view = View::List; self.still = 0; },
            View::Settings(b) => match b.update(i, &mut self.cfg) { Wish::Nothing => {} Wish::Close => self.view = View::List, Wish::Folder => self.browse() },
            View::Folder { path, list, at } => {
                let n = list.len();
                if i.back { self.view = View::List; if self.games.is_empty() { return Order::Quit; } return Order::Nothing; }
                if i.page_down { *at = (*at + 10).min(n.saturating_sub(1)); } else if i.page_up { *at = at.saturating_sub(10); } else { *at = step(*at, n, i); }
                if i.ok && n > 0 {
                    let drives = path.as_os_str().is_empty();
                    match (*at, drives) {
                        (0, false) => { self.cfg.dir = path.clone(); self.view = View::List; return Order::Rescan; }
                        (1, false) => *path = path.parent().map(PathBuf::from).unwrap_or_default(),
                        _ => *path = path.join(&list[*at]),
                    }
                    *list = folders(path);
                    *at = 0;
                }
            }
            View::Actions(k) => {
                let k = *k;
                let Some(g) = self.selected() else { self.view = View::List; return Order::Nothing };
                let list = self.actions(g);
                let (name, entry) = (g.entry.name.clone(), g.entry.clone());
                self.view = if i.back || i.ok { View::List } else { View::Actions(step(k, list.len(), i)) };
                if i.ok {
                    let action = list[k.min(list.len() - 1)].0;
                    match action {
                        Action::Play | Action::Resume => {
                            self.cfg.recents.retain(|n| *n != name);
                            self.cfg.recents.insert(0, name);
                            self.cfg.recents.truncate(30);
                            return Order::Play(entry, matches!(action, Action::Resume));
                        }
                        Action::Mods => self.view = View::Mods(Box::new(Shop::new(entry, &self.mods))),
                        Action::Star => {
                            if self.cfg.favorites.contains(&name) { self.cfg.favorites.retain(|n| *n != name); } else { self.cfg.favorites.push(name); }
                            self.filter();
                        }
                    }
                }
            }
            View::List => {
                let (at, tab) = (self.at, self.tab);
                let last = self.shown.len().saturating_sub(1);
                if i.menu || i.toggle { self.view = View::Settings(Board::launcher(&self.cfg, i.pad.is_some())); return Order::Nothing; }
                if i.back { if self.search.is_empty() { return Order::Quit; } self.search.clear(); self.filter(); }
                if i.erase { self.search.pop(); self.filter(); }
                if !i.text.is_empty() { self.search += &i.text; self.at = 0; self.filter(); }
                // Covers go both ways: the tabs then have the keys of the pages.
                let grid = self.cfg.covers;
                let (next, last_tab) = if grid { (i.page_down, i.page_up) } else { (i.right, i.left) };
                if next { self.tab = (self.tab + 1) % tabs().len(); } else if last_tab { self.tab = (self.tab + tabs().len() - 1) % tabs().len(); }
                if self.tab != tab { (self.at, self.slide) = (0, 0.0); self.filter(); return Order::Nothing; }
                self.at = if grid { walk(self.at, last + 1, COLUMNS, i) } else if i.page_down { (self.at + ROWS).min(last) } else if i.page_up { self.at.saturating_sub(ROWS) } else { step(self.at, last + 1, i) };
                if self.at != at { self.still = 0; }
                if i.ok && !self.shown.is_empty() { self.view = View::Actions(0); }
            }
        }
        Order::Nothing
    }

    /// The settings, drawn over the rest at the size of the window.
    pub fn board(&self) -> Option<&Board> { if let View::Settings(b) = &self.view { Some(b) } else { None } }

    /// `preview`: the selected game being played, or why it cannot be.
    /// `art`: covers, by name.
    pub fn draw(&self, s: &mut Screen, preview: Result<&Source, &str>, art: &Pictures) {
        if let View::Mods(m) = &self.view { return m.draw(s, &self.cfg.mods); }
        let w = W as i32;
        let picture_of = |g: &Game| if self.cfg.covers { art.get(&cover(g)).and_then(|p| p.as_ref()) } else { None };
        // A few dots are enough to tell its colour.
        let goal = self.selected().and_then(&picture_of).map_or(NIGHT, |(_, d)| {
            let l: Vec<u32> = d.iter().step_by(97).copied().collect();
            let mean = (0..3).fold(0, |c, k| c | (l.iter().map(|d| d >> (k * 8) & 255).sum::<u32>() / l.len().max(1) as u32) << (k * 8));
            blend(NIGHT, mean, 80)
        });
        let near = |a: u32, b: u32| { let (a, b) = (a as i32, b as i32); (a + (b - a).signum() * ((b - a).abs() + 7) / 8) as u32 };
        let night = (0..3).fold(0, |c, k| c | near(self.tint.get() >> (k * 8) & 255, goal >> (k * 8) & 255) << (k * 8));
        self.tint.set(night);
        rect(s, 0, 0, w, H as i32, night);
        if self.cfg.covers { self.covers(s, &picture_of); rect(s, 0, 0, w, 44, night); rect(s, 0, 212, w, 28, night); }
        rect(s, 0, 0, w, 22, PALE);
        rect(s, 0, 22, w, 2, LILAC);
        for (k, c) in "SNES RECOMP".chars().enumerate() { glyph(s, 9 + k as i32 * 16, 4, c as u8, GREY, 2); glyph(s, 8 + k as i32 * 16, 3, c as u8, if k < 4 { BUTTON[k] } else { NIGHT }, 2); }
        let count = trf!("{} JEUX", "{} GAMES", self.shown.len());
        text(s, w - 8 - count.len() as i32 * 8, 8, &count, NIGHT);
        let mut x = 8;
        for (k, t) in tabs().iter().enumerate() {
            let width = t.len() as i32 * 8 + 8;
            if k == self.tab { rect(s, x, 28, width, 12, LILAC); }
            text(s, x + 4, 30, t, if k == self.tab { BLACK } else { PALE });
            x += width + 6;
        }
        if !self.cfg.covers {
            window(s, 4, 44, 198, 168);
            let top = self.at.saturating_sub(ROWS / 2).min(self.shown.len().saturating_sub(ROWS));
            for (row, &g) in self.shown.iter().skip(top).take(ROWS).enumerate() {
                let (g, y, on) = (&self.games[g], 52 + row as i32 * 10, top + row == self.at);
                if on { rect(s, 9, y - 1, 188, 10, RED); }
                text(s, 11, y, &fitted(&g.entry.name, NAME, on.then_some(self.still)), if on { WHITE } else { GREY });
                if self.cfg.favorites.contains(&g.entry.name) { glyph(s, 188, y, STAR, GOLD, 1); }
            }
        }
        if self.shown.is_empty() { text(s, 20, 120, tr("AUCUN JEU ICI", "NO GAMES HERE"), GREY); }
        window(s, 205, 44, 220, 126);
        match preview {
            Ok(p) => { let w = p.w * 118 * 8 / p.h / 7; picture(s, p, (315 - w / 2, 48, w, 118)); }
            // Its cover until it plays.
            Err("...") if self.selected().is_some_and(|g| picture_of(g).is_some()) => if let Some(p) = self.selected().and_then(&picture_of) { framed(s, dots([211, 50, 208, 114]), p, None); },
            Err(why) => for (k, l) in why.lines().enumerate() { text(s, 315 - l.chars().count() as i32 * 4, 98 + k as i32 * 12, l, GREY); },
        }
        if let Some(g) = self.selected() {
            text(s, 208, 176, &fitted(&g.entry.name, 26, Some(self.still)), WHITE);
            let mods = mods::active(&self.mods, &self.cfg.mods, &g.entry.name).len();
            let about = [match g.state { Kept::Nothing => "", Kept::State => tr("ETAT SAUVE", "SAVED STATE"), Kept::Left => tr("PARTIE EN COURS", "GAME STARTED") }.to_string(), match mods { 0 => String::new(), 1 => tr("1 MOD", "1 MOD").into(), n => format!("{n} MODS") }];
            text(s, 208, 190, &about.iter().filter(|a| !a.is_empty()).cloned().collect::<Vec<_>>().join("  "), LILAC);
        }
        text(s, 208, 204, &trf!("CHERCHER: {}{}", "SEARCH: {}{}", fitted(&self.search, 15, None), if self.tick / 20 % 2 == 0 { "_" } else { "" }), PALE);
        rect(s, 0, 216, w, 24, BLACK);
        rect(s, 0, 216, w, 1, LILAC);
        let help = match &self.view {
            View::Settings(_) => "",
            View::List if self.cfg.covers => tr("ENTREE:JOUER  F1:REGLAGES  PAGE:ONGLET  OU TAPEZ", "ENTER:PLAY  F1:SETTINGS  PAGE:TAB  OR JUST TYPE"),
            View::List => tr("ENTREE:JOUER  F1:REGLAGES  LETTRES:CHERCHER", "ENTER:PLAY  F1:SETTINGS  LETTERS:SEARCH"),
            _ => tr("ENTREE:CHOISIR  ECHAP:RETOUR", "ENTER:CHOOSE  ESC:BACK"),
        };
        if self.status.is_empty() { keys(s, 8, 225, help, PALE); } else { text(s, 8, 225, &fitted(&self.status, 51, Some(self.tick)), GOLD); }
        match &self.view {
            View::List | View::Mods(_) | View::Settings(_) => {}
            View::Actions(k) => {
                let Some(g) = self.selected() else { return };
                window(s, 44, 58, 340, 124);
                match picture_of(g) { Some(p) => framed(s, dots([54, 68, 140, 104]), p, None), None => cartridge(s, dots([62, 74, 124, 92]), &g.entry.name) }
                for (n, l) in wrap(&g.entry.name, 21).iter().take(3).enumerate() { text(s, 206, 70 + n as i32 * 11, l, LILAC); }
                for (n, (_, l)) in self.actions(g).iter().enumerate() {
                    let (y, on) = (108 + n as i32 * 16, n == *k);
                    if on { rect(s, 202, y - 4, 174, 15, RED); }
                    text(s, 210, y, l, if on { WHITE } else { PALE });
                }
            }
            View::Folder { path, list, at } => {
                let from = at.saturating_sub(4).min(list.len().saturating_sub(10));
                let lines: Vec<_> = list.iter().skip(from).take(10).map(|l| (fitted(l, 25, None), String::new())).collect();
                let title = if path.as_os_str().is_empty() { tr("OU SONT VOS JEUX ?", "WHERE ARE YOUR GAMES?").into() } else { path.to_string_lossy() };
                menu(s, &title, &lines, at - from, self.tick);
            }
        }
    }
    /// The games by their covers; the selected one last, as it covers its neighbours.
    fn covers<'a>(&self, s: &mut Screen, picture_of: &dyn Fn(&Game) -> Option<&'a (usize, Vec<u32>)>) {
        const D: i32 = self::D as i32;
        let from = self.slide.floor() as usize * COLUMNS;
        for k in (from..(from + 4 * COLUMNS).min(self.shown.len())).filter(|&k| k != self.at).chain((!self.shown.is_empty()).then_some(self.at)) {
            let (g, on) = (&self.games[self.shown[k]], k == self.at);
            let grow = if on { 1.0 + 0.12 * slow(self.still, 12) } else { 1.0 };
            let (cx, cy) = ((4 + (k % COLUMNS) as i32 * 66 + 32) * D, 73 * D + (((k / COLUMNS) as f32 - self.slide) * 55.0 * D as f32) as i32);
            let (tw, th) = ((60.0 * D as f32 * grow) as i32, (49.0 * D as f32 * grow) as i32);
            // Its edge breathes.
            let edge = on.then(|| blend(RED, WHITE, (64.0 + 64.0 * (self.tick as f32 * 0.08).sin()) as u32));
            let place = [cx - tw / 2, cy - th / 2, tw, th];
            match picture_of(g) {
                Some(p) => framed(s, place, p, edge),
                None => { if let Some(c) = edge { fill(s, PW, place[0] - 4, place[1] - 4, tw + 8, th + 8, c); } cartridge(s, place, &g.entry.name); }
            }
            if self.cfg.favorites.contains(&g.entry.name) { letter(s, PW, place[0] + tw - 18, place[1] + 2, STAR, BLACK, 2); letter(s, PW, place[0] + tw - 20, place[1], STAR, GOLD, 2); }
        }
        // Where the list is.
        let lines = self.shown.len().div_ceil(COLUMNS) as i32;
        if lines > 3 { let h = (166 * 3 / lines).max(6); rect(s, 202, 45, 1, 166, BLACK); rect(s, 202, 45 + ((166 - h) as f32 * self.slide / (lines - 3) as f32) as i32, 1, h, LILAC); }
    }
}
/// Its name among the pictures.
fn cover(g: &Game) -> String { format!("0/{}", g.entry.name) }
/// A game without a cover: its cartridge. In dots.
fn cartridge(s: &mut Screen, [x, y, w, h]: [i32; 4], name: &str) {
    fill(s, PW, x, y, w, h, 0x8C8A98);
    fill(s, PW, x, y, w, 4, 0xB8B6C4);
    for k in [w / 12, w - w / 12 - 6] { fill(s, PW, x + k, y + 4, 6, h - 4, 0x6C6A78); }
    let (lx, ly, lw, lh) = (x + w / 7, y + h / 7, w - 2 * (w / 7), h - h / 4);
    fill(s, PW, lx, ly, lw, lh, 0x1C1A28);
    for (k, &c) in BUTTON.iter().enumerate() { fill(s, PW, lx + k as i32 * lw / 4, ly + lh - 6, lw / 4, 6, c); }
    let lines = wrap(name.split(" (").next().unwrap_or(name), (lw as usize / 16).max(1));
    let n = lines.len().min((lh as usize).saturating_sub(10) / 18);
    let top = ly + (lh - 6 - n as i32 * 18) / 2;
    for (k, l) in lines.iter().take(n).enumerate() {
        let left = lx + (lw - l.chars().count() as i32 * 16) / 2;
        for (i, c) in l.chars().enumerate() { letter(s, PW, left + i as i32 * 16, top + k as i32 * 18, fold(c), PALE, 2); }
    }
}
/// A picture as large as its place allows, over its shadow. In dots.
fn framed(s: &mut Screen, [x, y, w, h]: [i32; 4], (pw, d): &(usize, Vec<u32>), edge: Option<u32>) {
    let (pw, ph) = (*pw as i32, (d.len() / pw) as i32);
    let (fw, fh) = if pw * h > ph * w { (w, (ph * w / pw).max(1)) } else { ((pw * h / ph).max(1), h) };
    let (x, y) = (x + (w - fw) / 2, y + (h - fh) / 2);
    fill(s, PW, x + 5, y + 6, fw, fh, 0x15121F);
    if let Some(c) = edge { fill(s, PW, x - 4, y - 4, fw + 8, fh + 8, c); }
    paste(s, PW, [x, y, fw, fh], d, pw as usize);
}

#[cfg(test)]
mod tests {
    use super::*;
    fn press(l: &mut Launcher, f: impl Fn(&mut Input)) -> Order { let mut i = Input::default(); f(&mut i); l.update(&i) }
    fn entry(n: &str) -> Entry { Entry { name: n.into(), place: crate::zip::Place::File(format!("{n}.sfc").into()) } }
    fn launcher() -> Launcher {
        let g = |n: &str| Game { entry: entry(n), state: Kept::Nothing };
        Launcher::new(Config { covers: false, ..Config::default() }, vec![g("Contra"), g("Mega Man"), g("Mega Man 2"), g("Zelda")])
    }

    #[test]
    fn search_then_play() {
        let mut l = launcher();
        press(&mut l, |i| i.text = "man meg".into());
        assert_eq!(l.shown, [1, 2]);
        press(&mut l, |i| i.down = true);
        press(&mut l, |i| i.ok = true);
        assert_eq!(press(&mut l, |i| i.ok = true), Order::Play(entry("Mega Man 2"), false));
        assert_eq!(l.cfg.recents, ["Mega Man 2"]);
        // A saved state adds a line below.
        l.selected_mut().unwrap().state = Kept::State;
        press(&mut l, |i| i.ok = true); press(&mut l, |i| i.down = true);
        assert_eq!(press(&mut l, |i| i.ok = true), Order::Play(entry("Mega Man 2"), true));
        // Escape clears the search before leaving.
        assert_eq!(press(&mut l, |i| i.back = true), Order::Nothing);
        assert_eq!((l.shown.len(), press(&mut l, |i| i.back = true)), (4, Order::Quit));
    }

    #[test]
    fn favorites_and_tabs() {
        let mut l = launcher();
        for _ in 0..2 { press(&mut l, |i| i.ok = true); press(&mut l, |i| i.up = true); press(&mut l, |i| i.ok = true); press(&mut l, |i| i.down = true); }
        assert_eq!(l.cfg.favorites, ["Contra", "Mega Man"]);
        press(&mut l, |i| i.right = true);
        assert_eq!(l.shown, [0, 1]);
        press(&mut l, |i| i.left = true);
        press(&mut l, |i| i.left = true);
        assert_eq!((l.shown.len(), l.tab), (0, 2));
    }

    #[test]
    fn settings_that_are_gone_are_left_aside() {
        let c = Config::read("large=1\ncouches=0,1,2,0,2\nfiltre=2\npropre=Zelda|large=1 filtre=1 couches=2,2,2,2,2\n");
        assert_eq!(c, Config::read("filtre=2\npropre=Zelda|filtre=1\n"));
        assert!(c.tune.filter == 2 && !c.write().contains("large") && !c.write().contains("couches"));
    }

    #[test]
    fn a_game_has_its_own_settings() {
        let mut c = Config::default();
        c.tune.filter = 1;
        c.enter("Zelda");
        c.turn_own();
        (c.tune.filter, c.tune.plug, c.tune.turbo[1]) = (2, 1, 0x80);
        assert_eq!((c.tune.filter, c.tune.plug, c.tune.turbo), (2, 1, [0, 0x80]));
        // Written in the middle of the game, then after it.
        let read = Config::read(&c.write());
        c.leave();
        assert_eq!(read, c);
        assert_eq!((c.tune.filter, c.tune.plug), (1, 0));
        c.enter("Contra");
        assert!(!c.own() && c.tune.filter == 1);
        c.enter("Zelda");
        assert!(c.own() && c.tune.filter == 2 && c.tune.plug == 1);
        c.turn_own();
        c.leave();
        assert!(c.own.is_empty() && c.tune.filter == 1);
    }

    #[test]
    fn the_same_key_opens_and_closes_the_settings() {
        let mut l = launcher();
        press(&mut l, |i| i.toggle = true);
        assert!(l.board().is_some());
        l.board().unwrap().draw(&mut [0; 64 * 36], 64, &l.cfg);
        press(&mut l, |i| i.toggle = true);
        assert!(l.board().is_none());
        // Twelve buttons, each its own.
        assert_eq!((0..12).fold(0, |b, k| b | Tune::default().plays(1, k)).count_ones(), 12);
    }

    #[test]
    fn covers_go_both_ways() {
        let g = |n: usize| Game { entry: entry(&format!("Jeu {n:02}")), state: Kept::Nothing };
        let mut l = Launcher::new(Config::default(), (0..11).map(g).collect());
        press(&mut l, |i| i.down = true); press(&mut l, |i| i.right = true);
        assert_eq!((l.at, l.wanted().len()), (4, 0));
        for _ in 0..60 { press(&mut l, |_| {}); }
        assert_eq!((l.wanted().len(), l.wanted()[0].as_str(), l.slide.round()), (11, "0/Jeu 00", 0.0));
        for _ in 0..5 { press(&mut l, |i| i.down = true); }
        for _ in 0..60 { press(&mut l, |_| {}); }
        assert_eq!((l.at, l.slide.round(), l.wanted()[0].as_str()), (10, 1.0, "0/Jeu 03"));
        press(&mut l, |i| i.page_down = true);
        assert_eq!((l.tab, l.at, l.shown.len()), (1, 0, 0));
    }

    #[test]
    fn effects_end_on_the_game() {
        // Small, usual and large windows, then one resized in the middle.
        for (w, h) in [(1, 1), (256, 224), (960, 720), (2560, 1440)] {
            let (old, new) = (vec![0x202020; w * h], (0..(w * h) as u32).collect::<Vec<_>>());
            let mut e = Effect::loaded(1, (old.clone(), w), (new.clone(), w));
            let mut last = vec![];
            while e.holds() { last = old.clone(); assert!(e.draw(&mut last, w)); }
            // Nearly full when the game goes on, and no trace once it is over.
            assert!(last.iter().zip(&new).filter(|(a, b)| a == b).count() * 10 >= w * h * 8 || w < 100, "{w}");
            let mut n = 0;
            while e.draw(&mut vec![0; 64 * 48], 64) { n += 1; assert!(n < 200); }
            let mut e = Effect::saved(0, (new, w));
            assert!(!e.holds());
            while e.draw(&mut last, w) {}
            let mut same = old.clone();
            paste(&mut same, w, [0, 0, w as i32, h as i32], &last, w);
            assert!(same == last);
        }
    }

    #[test]
    fn every_screen_can_be_drawn() {
        let mut s = blank();
        let mut l = launcher();
        l.games[0].entry.name = "Une très longue ligne ~ qui dépasse largement [!] 日本".into();
        for k in 0..400 {
            let i = Input { ok: k % 7 == 0, down: k % 3 == 0, menu: k % 41 == 0, back: k % 23 == 0, right: k % 11 == 0, ..Default::default() };
            l.update(&i);
            l.cfg.covers = k > 200;
            l.draw(&mut s, Err("PAS\nD'APERCU"), &Pictures::from([("0/Contra".into(), Some((2, vec![0x123456; 6]))), ("0/Zelda".into(), None)]));
        }
        assert!(s.contains(&NIGHT) && s.contains(&WHITE));
    }
}
