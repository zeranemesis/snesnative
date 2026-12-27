//! Page of the mods of a game: those of GameBanana, with their pictures and descriptions, and those installed.
//! It asks through `asks` and is told through `answer`: it never waits, and every screen can be drawn and tested anywhere.
use crate::lang::{tr, trf};
use crate::{mods, ui::*, web::{Ask, Card, Got, Picture, Sheet}, zip::Entry};
use std::{collections::HashMap, path::{Path, PathBuf}};

const ROWS: usize = 15;
const WIDE: usize = 22;
fn tabs() -> [&'static str; 2] { ["GAMEBANANA", tr("INSTALLES", "INSTALLED")] }
/// Where pictures go.
const FRAME: [i32; 4] = [209, 48, 212, 118];
/// Pictures for the one of an installed mod to join its tab.
const FLY: u32 = 28;

struct Open { card: Card, sheet: Option<Result<Sheet, String>>, lines: Vec<String>, top: usize, image: usize, /** Line of the files, when they are shown. */ files: Option<usize> }
/// `names`: patches being written, once it is there.
struct Fetch { names: Vec<String>, id: u64, got: usize, size: u64, card: Card, text: String, image: String }

pub struct Shop {
    game: Entry, dir: PathBuf, rom: Option<Vec<u8>>,
    tab: usize, at: [usize; 2], cards: Option<Result<Vec<Card>, String>>, open: Option<Open>, installed: Vec<String>, /** The one to remove, once confirmed. */ sure: Option<String>,
    /// Nothing while it is on its way; then when it came, how, and what it shows, if it could be read.
    pictures: HashMap<String, Option<(u32, Option<(Vec<u8>, Picture)>)>>,
    fetch: Option<Fetch>, fly: Option<(Picture, u32)>, note: (String, u32),
    tick: u32, still: u32, pub asks: Vec<Ask>,
}

/// Lines of at most `n` characters, cut between words; signs the font lacks are left out.
pub fn wrap(t: &str, n: usize) -> Vec<String> {
    let mut out: Vec<String> = vec![];
    for line in t.lines() {
        let line: String = line.chars().filter(|&c| c == '?' || fold(c) != b'?').collect();
        let mut now = String::new();
        for word in line.split_whitespace() {
            let mut word: Vec<char> = word.chars().collect();
            if !now.is_empty() && now.chars().count() + 1 + word.len() > n { out.push(std::mem::take(&mut now)); }
            if !now.is_empty() { now.push(' '); }
            while word.len() > n { let rest = word.split_off(n); out.push(word.into_iter().collect()); word = rest; }
            now.extend(word);
        }
        // One empty line at most between two others.
        if !now.is_empty() || out.last().is_some_and(|l| !l.is_empty()) { out.push(now); }
    }
    while out.last().is_some_and(|l| l.is_empty()) { out.pop(); }
    out
}
fn size(n: u64) -> String { if n < 1 << 20 { trf!("{} KO", "{} KB", n.div_ceil(1024)) } else { trf!("{} MO", "{} MB", n.div_ceil(1 << 20)) } }

impl Shop {
    pub fn new(game: Entry, root: &Path) -> Shop {
        let dir = root.join(&game.name);
        let installed = mods::list(&dir);
        let asks = vec![Ask::Cards { game: game.name.clone() }, Ask::Rom(game.place.clone())];
        Shop { game, dir, rom: None, tab: 0, at: [0; 2], cards: None, open: None, installed, sure: None, pictures: HashMap::new(), fetch: None, fly: None, note: (String::new(), 0), tick: 0, still: 0, asks }
    }
    fn say(&mut self, t: impl Into<String>) { self.note = (t.into(), 360); }
    fn card(&self) -> Option<&Card> { self.cards.as_ref()?.as_ref().ok()?.get(self.at[0]) }
    /// Name of the picture to show now.
    fn wanted(&self) -> Option<String> {
        if self.tab == 1 { return Some(mods::home(&self.dir, self.installed.get(self.at[1])?)?.join(mods::IMAGE).to_string_lossy().into()); }
        let all = |o: &Open| Some(o.sheet.as_ref()?.as_ref().ok()?.images.get(o.image)?.clone());
        // Hidden by the site: only shown on its page, which people chose to open.
        self.open.as_ref().map_or_else(|| self.card().map(|c| c.cover.clone()), |o| all(o).or(Some(o.card.cover.clone()))).filter(|n| !n.is_empty())
    }

    /// Turns a patch on, if this game takes it, and off those that change the same things.
    fn turn_on(&mut self, name: &str, marks: &mut Vec<String>) {
        if self.rom.is_none() { match self.game.place.read() { Ok(r) => self.rom = Some(r), Err(e) => return self.say(e.replace('\n', " ")) } }
        let rom = self.rom.as_ref().unwrap();
        let read = |n: &str| mods::read(&self.dir, &[n.to_string()]).map(|mut l| l.remove(0));
        let new = match read(name) { Ok(d) => d, Err(e) => return self.say(e.replace('\n', " ")) };
        if let Err((_, why)) = mods::apply(rom.clone(), std::slice::from_ref(&new)) { return self.say(why); }
        let against: Vec<String> = self.installed.iter().filter(|n| *n != name && mods::on(marks, &self.game.name, n))
            .filter(|n| !read(n).is_ok_and(|d| mods::apply(rom.clone(), &[new.clone(), d]).is_ok())).cloned().collect();
        for n in &against { mods::set(marks, &self.game.name, n, false); }
        mods::set(marks, &self.game.name, name, true);
        self.say(match against.as_slice() { [] => trf!("ACTIVE: {}", "TURNED ON: {}", mods::label(name)), [n] => trf!("ACTIVE. {} EST COUPE: ILS CHANGENT LA MEME CHOSE", "ON. {} IS TURNED OFF: THEY CHANGE THE SAME THING", mods::label(n)), l => trf!("ACTIVE. {} AUTRES COUPES: ILS CHANGENT LA MEME CHOSE", "ON. {} OTHERS TURNED OFF: THEY CHANGE THE SAME THING", l.len()) });
    }

    /// Asks for the files of a mod to be written.
    fn install(&mut self, mut f: Fetch, patches: Vec<(String, Vec<u8>)>) {
        if patches.is_empty() { return self.say(tr("AUCUN CORRECTIF POUR LA SNES DEDANS", "NO SNES PATCH INSIDE")); }
        let folder = mods::plain(&f.card.name);
        let dir = self.dir.join(&folder);
        let last = |p: &str| p.rsplit('/').next().unwrap_or(p).to_lowercase();
        let mut files = vec![];
        for (path, d) in &patches {
            // The same patch comes in two formats for EarthBound.
            let twin = path.to_lowercase().strip_suffix(".ebp").map(|p| format!("{p}.ips"));
            if twin.is_some_and(|t| patches.iter().any(|o| o.0.to_lowercase() == t)) { continue; }
            // Files of the same name are told apart by their folders.
            let mut parts = path.rsplit('/');
            let file = parts.next().unwrap_or(path);
            let several = patches.iter().filter(|o| last(&o.0) == last(path)).count() > 1;
            let (stem, kind) = file.rsplit_once('.').unwrap_or((file, ""));
            let name = format!("{}.{}", mods::plain(&match parts.next() { Some(above) if several => format!("{above} - {stem}"), _ => stem.into() }), kind.to_lowercase());
            files.push((dir.join(&name), d.clone()));
            f.names.push(format!("{folder}/{name}"));
        }
        files.push((dir.join(mods::TEXT), f.text.clone().into_bytes()));
        if let Some(Some((_, Some((raw, _))))) = self.pictures.get(&f.image) { files.push((dir.join(mods::IMAGE), raw.clone())); }
        self.asks.push(Ask::Keep(files));
        self.fetch = Some(f);
    }
    fn installed(&mut self, f: Fetch, marks: &mut Vec<String>) {
        if let Some(Some((_, Some((_, p))))) = self.pictures.get(&f.image) { self.fly = Some((p.clone(), 0)); }
        self.pictures.remove(self.dir.join(mods::plain(&f.card.name)).join(mods::IMAGE).to_string_lossy().as_ref());
        self.installed = mods::list(&self.dir);
        self.at[1] = self.installed.iter().position(|n| f.names.contains(n)).unwrap_or(0);
        let names = f.names;
        if let [only] = names.as_slice() { self.turn_on(only, marks); } else { self.open = None; self.tab = 1; self.still = 0; self.say(trf!("{} VARIANTES INSTALLEES: ACTIVEZ LA VOTRE", "{} VARIANTS INSTALLED: TURN YOURS ON", names.len())); }
    }

    pub fn answer(&mut self, g: Got, marks: &mut Vec<String>) {
        match g {
            Got::Cards(c) => self.cards = Some(c),
            Got::Sheet(id, s) => if let Some(o) = self.open.as_mut().filter(|o| o.card.id == id) {
                if let Ok(s) = &s { o.lines = wrap(&s.text, WIDE); }
                o.sheet = Some(s);
            },
            Got::Picture(name, p) => { self.pictures.insert(name, Some((self.tick, p))); }
            Got::Progress(id, n) => if let Some(f) = self.fetch.as_mut().filter(|f| f.id == id) { f.got = n; },
            Got::Rom(r) => self.rom = Some(r),
            Got::Kept(r) => if let Some(f) = self.fetch.take() { match r { Ok(()) => self.installed(f, marks), Err(e) => self.say(e) } },
            Got::Patches(id, r) => if self.fetch.as_ref().is_some_and(|f| f.id == id && f.names.is_empty()) {
                let f = self.fetch.take().unwrap();
                match r { Ok(l) => self.install(f, l), Err(e) => self.say(e) }
            },
        }
    }

    /// Starts the download of a file of the open page, unless it is known to be of no use.
    fn take(&mut self, k: usize) {
        let Some(Open { card, sheet: Some(Ok(s)), .. }) = &self.open else { return };
        let Some(f) = s.files.get(k) else { return self.say(tr("CE MOD N'A PAS DE FICHIER", "THIS MOD HAS NO FILE")) };
        if self.fetch.is_some() { return self.say(tr("UN TELECHARGEMENT EST DEJA EN COURS", "A DOWNLOAD IS ALREADY RUNNING")); }
        if let Some(Err(why)) = f.inside { return self.say(why); }
        self.asks.push(Ask::Fetch(f.id, f.name.clone()));
        self.fetch = Some(Fetch { names: vec![], id: f.id, got: 0, size: f.size, text: s.text.clone(), image: self.wanted().unwrap_or_default(), card: card.clone() });
        self.note.1 = 0;
    }

    /// True once left.
    pub fn update(&mut self, i: &Input, marks: &mut Vec<String>) -> bool {
        self.tick = self.tick.wrapping_add(1);
        self.still = self.still.saturating_add(1);
        self.note.1 = self.note.1.saturating_sub(1);
        if let Some(f) = &mut self.fly { f.1 += 1; if f.1 > FLY { self.fly = None; } }
        let mut take = None;
        if let Some(o) = &mut self.open {
            let files = match &o.sheet { Some(Ok(s)) => s.files.len(), _ => 0 };
            let images = match &o.sheet { Some(Ok(s)) => s.images.len(), _ => 0 };
            if let Some(k) = o.files {
                if i.back { o.files = None; } else if i.ok { take = Some(k); o.files = None; } else { o.files = Some(step(k, files, i)); }
            } else if i.back { self.open = None; self.still = 0; self.note.1 = 0; } else if i.ok {
                if let (Some(Ok(s)), true) = (&o.sheet, files > 1) { o.files = Some(s.files.iter().position(|f| matches!(f.inside, Some(Ok(_)))).unwrap_or(0)); } else if o.sheet.is_some() { take = Some(0); }
            } else {
                let most = o.lines.len().saturating_sub(ROWS);
                if i.down { o.top += 1; } else if i.up { o.top = o.top.saturating_sub(1); } else if i.page_down { o.top += ROWS - 1; } else if i.page_up { o.top = o.top.saturating_sub(ROWS - 1); }
                o.top = o.top.min(most);
                if images > 1 && (i.left || i.right) { o.image = (o.image + if i.right { 1 } else { images - 1 }) % images; self.still = 0; }
            }
        } else {
            if i.back { if self.sure.take().is_none() { return true; } return false; }
            if i.left || i.right { self.tab ^= 1; self.still = 0; self.sure = None; self.note.1 = 0; }
            // One more line, for the folder.
            let n = if self.tab == 1 { self.installed.len() + 1 } else { self.cards.as_ref().map_or(0, |c| c.as_ref().map_or(0, Vec::len)) };
            let at = &mut self.at[self.tab];
            let old = *at;
            if i.page_down { *at = (*at + ROWS).min(n.saturating_sub(1)); } else if i.page_up { *at = at.saturating_sub(ROWS); } else { *at = step(*at, n, i); }
            if *at != old { self.still = 0; self.sure = None; }
            if self.tab == 0 {
                if i.ok {
                    match self.card().cloned() {
                        Some(card) => { self.asks.push(Ask::Sheet(card.id)); self.open = Some(Open { card, sheet: None, lines: vec![], top: 0, image: 0, files: None }); self.still = 0; }
                        // Tried again.
                        None => if matches!(self.cards, Some(Err(_))) { self.cards = None; self.asks.push(Ask::Cards { game: self.game.name.clone() }); }
                    }
                }
            } else {
                let name = self.installed.get(self.at[1]).cloned();
                match name {
                    Some(n) if i.menu => if self.sure.as_ref() == Some(&n) {
                        self.sure = None;
                        mods::set(marks, &self.game.name, &n, false);
                        match mods::remove(&self.dir, &n) { Ok(()) => self.say(trf!("EFFACE: {}", "DELETED: {}", mods::label(&n))), Err(e) => self.say(trf!("NON EFFACE: {e}", "NOT DELETED: {e}")) }
                        self.installed = mods::list(&self.dir);
                    } else { self.sure = Some(n); self.note.1 = 0; },
                    Some(n) if i.ok => { self.sure = None; if mods::on(marks, &self.game.name, &n) { mods::set(marks, &self.game.name, &n, false); self.say(trf!("COUPE: {}", "TURNED OFF: {}", mods::label(&n))); } else { self.turn_on(&n, marks); } }
                    None if i.ok => self.asks.push(Ask::Open(self.dir.clone())),
                    _ => {}
                }
                // Patches put by hand while the page is open.
                if self.tick % 60 == 0 { self.installed = mods::list(&self.dir); self.at[1] = self.at[1].min(self.installed.len()); }
            }
        }
        if let Some(k) = take { self.take(k); }
        // A short rest on a line before its picture is asked for.
        if self.still > 8 {
            if let Some(n) = self.wanted().filter(|n| !self.pictures.contains_key(n)) {
                if self.pictures.len() > 40 { self.pictures.clear(); }
                self.pictures.insert(n.clone(), None);
                self.asks.push(if self.tab == 1 { Ask::Shown(n.into()) } else { Ask::Picture(n) });
            }
        }
        false
    }

    pub fn draw(&self, s: &mut Screen, marks: &[String]) {
        let w = W as i32;
        rect(s, 0, 0, w, H as i32, NIGHT);
        rect(s, 0, 0, w, 22, PALE);
        rect(s, 0, 22, w, 2, LILAC);
        for (k, c) in "MODS".bytes().enumerate() { glyph(s, 9 + k as i32 * 16, 4, c, GREY, 2); glyph(s, 8 + k as i32 * 16, 3, c, BUTTON[k], 2); }
        text(s, 80, 8, &fitted(&self.game.name, 42, Some(self.tick)), NIGHT);
        let (mut x, mut tab) = (8, [0; 4]);
        for (k, t) in tabs().iter().enumerate() {
            let t = if k == 1 && !self.installed.is_empty() { format!("{t} {}", self.installed.len()) } else { t.to_string() };
            let width = t.len() as i32 * 8 + 8;
            if k == self.tab { rect(s, x, 28, width, 12, LILAC); }
            text(s, x + 4, 30, &t, if k == self.tab { BLACK } else { PALE });
            tab = [x, 28, width, 12];
            x += width + 6;
        }
        window(s, 4, 44, 198, 168);
        window(s, 205, 44, 220, 126);
        self.frame(s);
        let line = |s: &mut Screen, row: usize, t: &str, on: bool, c: u32| {
            let y = 52 + row as i32 * 10;
            if on { rect(s, 9, y - 1, 188, 10, RED); }
            text(s, 11, y, t, if on { WHITE } else { c });
        };
        // What there is to say about the line: its name, then two facts.
        let mut about = [String::new(), String::new(), String::new()];
        let of = |c: &Card| [c.name.clone(), trf!("PAR {}", "BY {}", c.author), trf!("{} J'AIME  {} VUES", "{} LIKES  {} VIEWS", c.likes, c.views)];
        let help;
        if let Some(o) = &self.open {
            about = of(&o.card);
            match &o.sheet {
                None => self.busy(s, tr("LECTURE", "READING")),
                Some(Err(e)) => for (k, l) in wrap(e, WIDE).iter().enumerate() { line(s, 5 + k, l, false, GREY); },
                Some(Ok(p)) => {
                    for (row, l) in o.lines.iter().skip(o.top).take(ROWS).enumerate() { line(s, row, l, false, PALE); }
                    if o.lines.is_empty() { line(s, 7, tr("PAS DE DESCRIPTION", "NO DESCRIPTION"), false, GREY); }
                    // How far down the text is.
                    if o.lines.len() > ROWS { let h = 152 * ROWS / o.lines.len(); rect(s, 194, 52 + (152 * o.top / o.lines.len()) as i32, 2, h as i32, LILAC); }
                    if p.images.len() > 1 { let t = format!("{}/{}", o.image + 1, p.images.len()); let x = 420 - t.len() as i32 * 8; rect(s, x - 2, 156, t.len() as i32 * 8 + 3, 11, BLACK); text(s, x, 158, &t, WHITE); }
                }
            }
            help = if self.dir.join(mods::plain(&o.card.name)).is_dir() { tr("DEJA INSTALLE  ENTREE:REINSTALLER  ECHAP:RETOUR", "INSTALLED  ENTER:INSTALL AGAIN  ESC:BACK") } else { tr("ENTREE:INSTALLER  FLECHES:LIRE,IMAGES  ECHAP", "ENTER:INSTALL  ARROWS:READ,PICTURES  ESC") };
        } else if self.tab == 0 {
            match &self.cards {
                None => self.busy(s, tr("RECHERCHE", "SEARCHING")),
                Some(Err(e)) => for (k, l) in wrap(e, WIDE).iter().enumerate() { line(s, 5 + k, l, false, GREY); },
                Some(Ok(l)) => {
                    let top = self.at[0].saturating_sub(ROWS / 2).min(l.len().saturating_sub(ROWS));
                    for (row, c) in l.iter().skip(top).take(ROWS).enumerate() {
                        let on = top + row == self.at[0];
                        line(s, row, &fitted(&c.name, WIDE, on.then_some(self.still)), on, GREY);
                    }
                    if let Some(c) = self.card() { about = of(c); }
                }
            }
            help = if matches!(self.cards, Some(Err(_))) { tr("ENTREE:REESSAYER  FLECHES:INSTALLES  ECHAP:RETOUR", "ENTER:TRY AGAIN  ARROWS:INSTALLED  ESC:BACK") } else { tr("ENTREE:VOIR LE MOD  FLECHES:ONGLET  ECHAP:RETOUR", "ENTER:VIEW MOD  ARROWS:TAB  ESC:BACK") };
        } else {
            let top = self.at[1].saturating_sub(ROWS / 2).min((self.installed.len() + 1).saturating_sub(ROWS));
            let active = |n: &str| mods::on(marks, &self.game.name, n);
            for row in 0..ROWS.min(self.installed.len() + 1 - top) {
                let on = top + row == self.at[1];
                let Some(n) = self.installed.get(top + row) else { line(s, row, tr("+ OUVRIR LE DOSSIER", "+ OPEN THE FOLDER"), on, LILAC); continue };
                line(s, row, &fitted(&mods::label(n), WIDE - 2, on.then_some(self.still)), on, if active(n) { PALE } else { GREY });
                if active(n) { glyph(s, 188, 52 + row as i32 * 10, STAR, BUTTON[1], 1); }
            }
            let now = self.installed.get(self.at[1]);
            about = match now {
                Some(n) => [mods::label(n), if active(n) { tr("ACTIF", "ON") } else { tr("COUPE", "OFF") }.into(), format!("FORMAT {}", n.rsplit('.').next().unwrap_or("").to_uppercase())],
                None => [tr("AJOUTER A LA MAIN", "ADD BY HAND").into(), tr("POSEZ-Y DES FICHIERS .IPS", "PUT FILES THERE: .IPS").into(), tr(".BPS .XDELTA OU .ZSPR", ".BPS .XDELTA OR .ZSPR").into()],
            };
            help = match now { None => tr("ENTREE:OUVRIR LE DOSSIER  ECHAP:RETOUR", "ENTER:OPEN THE FOLDER  ESC:BACK"), Some(n) if active(n) => tr("ENTREE:COUPER  TAB:EFFACER  ECHAP:RETOUR", "ENTER:TURN OFF  TAB:DELETE  ESC:BACK"), _ => tr("ENTREE:ACTIVER  TAB:EFFACER  ECHAP:RETOUR", "ENTER:TURN ON  TAB:DELETE  ESC:BACK") };
        }
        for (k, (t, c)) in about.iter().zip([WHITE, LILAC, LILAC]).enumerate() { text(s, 208, 176 + k as i32 * 13, &fitted(t, 26, Some(self.still)), c); }
        rect(s, 0, 216, w, 24, BLACK);
        rect(s, 0, 216, w, 1, LILAC);
        let mut low = (help.to_string(), PALE);
        if self.note.1 > 0 { low = (self.note.0.clone(), LILAC); }
        if self.sure.is_some() { low = (tr("EFFACER CE MOD ?  TAB:OUI  ECHAP:NON", "DELETE THIS MOD?  TAB:YES  ESC:NO").into(), BUTTON[1]); }
        if let Some(Open { files: Some(k), sheet: Some(Ok(p)), .. }) = &self.open {
            let lines: Vec<_> = p.files.iter().map(|f| (fitted(&f.name, 16, None), match f.inside { None => "...".into(), Some(Ok(1)) => "1 MOD".into(), Some(Ok(n)) => format!("{n} MODS"), Some(Err(_)) => tr("NON", "NO").to_string() })).collect();
            menu(s, tr("QUEL FICHIER ?", "WHICH FILE?"), &lines, *k, self.tick);
            if let Some(f) = p.files.get(*k) { low = (match f.inside { Some(Err(why)) => why.into(), _ => format!("{}  {}", f.name, size(f.size)) }, PALE); }
        }
        if let Some(f) = &self.fetch {
            let part = (f.got as u64 * 100 / f.size.max(1)).min(100);
            rect(s, 0, 217, w * part as i32 / 100, 23, BUTTON[3]);
            low = (format!("TELECHARGEMENT {part}%  {}", f.card.name), WHITE);
        }
        if self.note.1 > 0 && self.sure.is_none() { text(s, 8, 225, &fitted(&low.0, 51, Some(self.tick)), low.1); } else { crate::ui::keys(s, 8, 225, &low.0, low.1); }
        if let Some((p, at)) = &self.fly {
            let [x, y, w, h] = between(inside(p), tab, slow(*at, FLY));
            rect(s, x - 2, y - 2, w + 4, h + 4, BUTTON[1]);
            put(s, [x, y, w, h], &p.0, p.1);
        }
    }
    /// Four lights in turn, in the window on the left.
    fn busy(&self, s: &mut Screen, t: &str) {
        text(s, 103 - t.len() as i32 * 4, 112, t, GREY);
        for (k, &c) in BUTTON.iter().enumerate() { let on = self.tick as usize / 10 % 4 == k; rect(s, 78 + k as i32 * 14, if on { 126 } else { 128 }, 8, 8, if on { c } else { NIGHT }); }
    }
    /// The picture of the line, which comes out of the dark.
    fn frame(&self, s: &mut Screen) {
        let say = |s: &mut Screen, t: &str| text(s, 315 - t.len() as i32 * 4, 104, t, GREY);
        let Some(name) = self.wanted() else {
            return say(s, if self.tab == 0 && self.card().is_none() { "" } else { tr("PAS D'IMAGE", "NO PICTURE") });
        };
        match self.pictures.get(&name) {
            Some(Some((since, Some((_, p))))) => {
                let place = inside(p);
                put(s, place, &p.0, p.1);
                dim(s, place, 256u32.saturating_sub(self.tick.wrapping_sub(*since).min(16) * 16));
            }
            Some(Some((_, None))) => say(s, tr("IMAGE ILLISIBLE", "UNREADABLE PICTURE")),
            _ => say(s, ["", ".", "..", "..."][self.tick as usize / 12 % 4]),
        }
    }
}
/// The largest place for a picture, in its own shape.
fn inside((d, pw): &Picture) -> [i32; 4] {
    let [x, y, w, h] = FRAME;
    let (pw, ph) = (*pw as i32, (d.len() / pw) as i32);
    let (nw, nh) = if w * ph > h * pw { ((h * pw / ph).max(1), h) } else { (w, (w * ph / pw).max(1)) };
    [x + (w - nw) / 2, y + (h - nh) / 2, nw, nh]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{web::File, zip::Place};

    #[test]
    fn from_the_site_to_the_game() {
        let root = std::env::temp_dir().join(format!("snes-recomp-mods-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(&root).unwrap();
        let rom = root.join("Jeu.sfc");
        std::fs::write(&rom, vec![1u8; 32768]).unwrap();
        let mut m = Shop::new(Entry { name: "Jeu".into(), place: Place::File(rom) }, &root);
        let (mut marks, mut s) = (vec![], blank());
        macro_rules! press { ($($k:ident),*) => {{ let i = Input { $($k: true,)* ..Default::default() }; let r = m.update(&i, &mut marks); m.draw(&mut s, &marks); r }} }
        press!();
        assert!(matches!(m.asks.remove(0), Ask::Cards { game } if game == "Jeu") && matches!(m.asks.remove(0), Ask::Rom(_)));
        // No network: said, then tried again.
        m.answer(Got::Cards(Err("RIEN".into())), &mut marks);
        press!(ok);
        assert!(matches!(m.asks.remove(0), Ask::Cards { .. }));
        let card = |id: u64| Card { id, name: format!("Mod: {id}"), author: "x".into(), cover: format!("image {id}"), ..Default::default() };
        m.answer(Got::Cards(Ok(vec![card(1), card(2)])), &mut marks);
        press!(down);
        for _ in 0..10 { press!(); }
        assert!(matches!(m.asks.remove(0), Ask::Picture(n) if n == "image 2") && m.asks.is_empty());
        m.answer(Got::Picture("image 2".into(), Some((b"brut".to_vec(), (vec![0x123456; 40 * 30], 40)))), &mut marks);
        press!(ok);
        assert!(matches!(m.asks.remove(0), Ask::Sheet(2)));
        // An answer for another mod does not count.
        m.answer(Got::Sheet(1, Err("autre".into())), &mut marks);
        let file = |id, inside| File { id, name: format!("{id}.zip"), size: 10, inside: Some(inside) };
        m.answer(Got::Sheet(2, Ok(Sheet { text: "Un texte.\n\nLa suite, bien plus longue.".into(), images: vec!["image 2".into()], files: vec![file(8, Err("NON")), file(9, Ok(1))] })), &mut marks);
        for _ in 0..20 { press!(); }
        assert!(s.contains(&0x123456));
        press!(ok); press!(up); press!(ok);
        assert!(m.asks.is_empty() && m.note.0 == "NON");
        // The first file of use is chosen beforehand.
        press!(ok); press!(ok);
        assert!(matches!(m.asks.remove(0), Ask::Fetch(9, _)));
        m.answer(Got::Progress(9, 5), &mut marks);
        press!();
        let patch = |at: u8, v: u8| [&b"PATCH"[..], &[0, 0, at, 0, 1, v], b"EOF"].concat();
        m.answer(Got::Patches(9, Ok(vec![("a/Un.ips".into(), patch(4, 7)), ("a/Un.ebp".into(), patch(4, 7))])), &mut marks);
        let Ask::Keep(files) = m.asks.remove(0) else { panic!() };
        m.answer(Got::Kept(crate::web::keep(&files)), &mut marks);
        for _ in 0..40 { press!(); }
        // Installed, on, with its picture and its text.
        assert_eq!(marks, ["Jeu|Mod_ 2/Un.ips"]);
        assert_eq!(std::fs::read(root.join("Jeu/Mod_ 2/image")).unwrap(), b"brut");
        assert_eq!(mods::active(&root, &marks, "Jeu"), ["Mod_ 2/Un.ips"]);
        // One put by hand that changes the same byte takes its place.
        std::fs::write(root.join("Jeu/a la main.IPS"), patch(4, 9)).unwrap();
        press!(back); press!(right);
        for _ in 0..60 { press!(); }
        press!(up); press!(ok);
        press!(down); press!(ok);
        assert_eq!(marks.len(), 1, "{marks:?}");
        let first = marks[0].clone();
        press!(down); press!(ok);
        // Removed after a second press only, with its folder.
        while m.installed.get(m.at[1]).is_none_or(|n| !n.contains('/')) { press!(down); }
        press!(menu); press!(back); press!(menu);
        assert_eq!(m.installed.len(), 2);
        press!(menu);
        assert_eq!((m.installed.len(), root.join("Jeu/Mod_ 2").exists(), first.is_empty()), (1, false, false));
        assert!(press!(back));
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn lines_of_a_text() {
        assert_eq!(wrap("un deux trois\n\n\nabcdefghijkl \u{1F600}\n", 8), ["un deux", "trois", "", "abcdefgh", "ijkl"]);
        assert_eq!((size(1), size(5 << 20)), ("1 KO".into(), "5 MO".into()));
    }
}
