//! The network, and the mods of GameBanana: what its public pages give, read by threads so that the menus never wait. Windows does the network and the pictures.
use crate::lang::{tr, trf};
use crate::zip::Place;
use std::{path::PathBuf, sync::mpsc};
#[cfg(windows)]
use std::{ffi::c_void, ptr::{null, null_mut}, sync::OnceLock};

#[cfg(windows)]
type Ptr = *mut c_void;
#[cfg(windows)]
#[link(name = "winhttp")]
extern "system" {
    fn WinHttpOpen(agent: *const u16, access: u32, proxy: *const u16, bypass: *const u16, flags: u32) -> Ptr;
    fn WinHttpSetTimeouts(h: Ptr, resolve: i32, connect: i32, send: i32, receive: i32) -> i32;
    fn WinHttpConnect(h: Ptr, host: *const u16, port: u16, r: u32) -> Ptr;
    fn WinHttpOpenRequest(h: Ptr, verb: *const u16, path: *const u16, version: *const u16, from: *const u16, accept: *const *const u16, flags: u32) -> Ptr;
    fn WinHttpSendRequest(h: Ptr, headers: *const u16, n: u32, body: Ptr, size: u32, total: u32, context: usize) -> i32;
    fn WinHttpReceiveResponse(h: Ptr, r: Ptr) -> i32;
    fn WinHttpQueryHeaders(h: Ptr, what: u32, name: *const u16, to: *mut u32, size: *mut u32, index: *mut u32) -> i32;
    fn WinHttpReadData(h: Ptr, to: *mut u8, n: u32, got: *mut u32) -> i32;
    fn WinHttpCloseHandle(h: Ptr) -> i32;
}
#[cfg(windows)]
#[link(name = "windowscodecs")]
extern "system" {
    fn WICCreateImagingFactory_Proxy(version: u32, f: *mut Ptr) -> i32;
    fn WICConvertBitmapSource(format: *const [u8; 16], from: Ptr, to: *mut Ptr) -> i32;
}
#[cfg(windows)]
#[link(name = "shlwapi")]
extern "system" { fn SHCreateMemStream(d: *const u8, n: u32) -> Ptr; }
#[cfg(windows)]
#[link(name = "ole32")]
extern "system" { fn CoInitializeEx(r: *const c_void, how: u32) -> i32; fn CoUninitialize(); }

/// A handle that is closed whatever happens.
#[cfg(windows)]
struct Handle(Ptr);
#[cfg(windows)]
impl Drop for Handle { fn drop(&mut self) { unsafe { WinHttpCloseHandle(self.0); } } }
#[cfg(windows)]
struct Session(Ptr);
#[cfg(windows)]
unsafe impl Send for Session {}
#[cfg(windows)]
unsafe impl Sync for Session {}

#[cfg(windows)]
fn wide(s: &str) -> Vec<u16> { s.encode_utf16().chain([0]).collect() }
/// Who asks, honestly: some servers refuse or limit programs they do not know.
const AGENT: &str = concat!("snes-recomp/", env!("CARGO_PKG_VERSION"));

/// What a server answers, always over TLS, of at most `most` bytes, and its code: posts `body`, or only reads. `told`: how much is there.
#[cfg(not(windows))]
pub fn ask(host: &str, path: &str, body: Option<&str>, most: usize, told: &dyn Fn(usize)) -> Result<(u32, Vec<u8>), String> {
    use crate::linux::net::Lost;
    crate::linux::net::ask(AGENT, host, path, body, most, told).map_err(|e| match e {
        Lost::Silent => trf!("PAS DE REPONSE DE {}. INTERNET EST-IL ACTIF ?", "NO ANSWER FROM {}. IS THE INTERNET ON?", host.to_uppercase()),
        Lost::Cut => tr("TELECHARGEMENT INTERROMPU", "DOWNLOAD INTERRUPTED").into(),
        Lost::TooLarge => tr("FICHIER TROP GROS", "FILE TOO LARGE").into(),
    })
}
#[cfg(windows)]
pub fn ask(host: &str, path: &str, body: Option<&str>, most: usize, told: &dyn Fn(usize)) -> Result<(u32, Vec<u8>), String> {
    static SESSION: OnceLock<Session> = OnceLock::new();
    let offline = || trf!("PAS DE REPONSE DE {}. INTERNET EST-IL ACTIF ?", "NO ANSWER FROM {}. IS THE INTERNET ON?", host.to_uppercase());
    let some = |h: Ptr| if h.is_null() { Err(offline()) } else { Ok(Handle(h)) };
    let (verb, headers, body) = (if body.is_some() { "POST" } else { "GET" }, wide("Content-Type: application/x-www-form-urlencoded"), body.unwrap_or("").as_bytes());
    unsafe {
        // With the proxy of Windows, if there is one.
        let s = SESSION.get_or_init(|| { let h = WinHttpOpen(wide(AGENT).as_ptr(), 4, null(), null(), 0); if !h.is_null() { WinHttpSetTimeouts(h, 10_000, 10_000, 15_000, 20_000); } Session(h) });
        if s.0.is_null() { return Err(offline()); }
        let c = some(WinHttpConnect(s.0, wide(host).as_ptr(), 443, 0))?;
        let r = some(WinHttpOpenRequest(c.0, wide(verb).as_ptr(), wide(path).as_ptr(), null(), null(), null(), 0x80_0000))?;
        let n = body.len() as u32;
        if WinHttpSendRequest(r.0, headers.as_ptr(), u32::MAX, body.as_ptr() as Ptr, n, n, 0) == 0 || WinHttpReceiveResponse(r.0, null_mut()) == 0 { return Err(offline()); }
        let (mut code, mut size) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, 0x2000_0013, null(), &mut code, &mut size, null_mut());
        let (mut out, mut part) = (vec![], vec![0; 65536]);
        loop {
            let mut n = 0;
            if WinHttpReadData(r.0, part.as_mut_ptr(), part.len() as u32, &mut n) == 0 { return Err(tr("TELECHARGEMENT INTERROMPU", "DOWNLOAD INTERRUPTED").into()); }
            if n == 0 { return Ok((code, out)); }
            out.extend(&part[..n as usize]);
            if out.len() > most { return Err(tr("FICHIER TROP GROS", "FILE TOO LARGE").into()); }
            told(out.len());
        }
    }
}

/// A file of GameBanana, and only from there.
fn get(url: &str, most: usize, told: &dyn Fn(usize)) -> Result<Vec<u8>, String> {
    let (host, path) = url.strip_prefix("https://").and_then(|u| u.split_once('/')).ok_or(tr("ADRESSE INCONNUE", "UNKNOWN ADDRESS"))?;
    if host != "gamebanana.com" && !host.ends_with(".gamebanana.com") || path.contains(|c: char| c.is_control() || c == ' ') { return Err(tr("ADRESSE INCONNUE", "UNKNOWN ADDRESS").into()); }
    match ask(host, &format!("/{path}"), None, most, told)? { (200, d) => Ok(d), (code, _) => Err(trf!("GAMEBANANA REFUSE (CODE {code})", "REFUSED BY GAMEBANANA (CODE {code})")) }
}

/// Dots, and how many in a line.
pub type Picture = (Vec<u32>, usize);
/// Function `k` of a Windows object.
#[cfg(windows)]
macro_rules! call { ($o:expr, $k:expr, ($($t:ty),*), $($a:expr),*) => { std::mem::transmute::<*const c_void, extern "system" fn(Ptr, $($t),*) -> i32>(*(*($o as *const *const *const c_void)).add($k))($o, $($a),*) } }
#[cfg(windows)]
struct Object(Ptr);
#[cfg(windows)]
impl Drop for Object { fn drop(&mut self) { if !self.0.is_null() { unsafe { call!(self.0, 2, (), ); } } } }

/// JPEG, PNG, WebP..., as Windows reads them, made as small as a menu needs.
pub fn picture(d: &[u8]) -> Option<Picture> {
    #[cfg(not(windows))]
    let (w, all) = crate::linux::image::read(d)?;
    #[cfg(windows)]
    unsafe fn read(d: &[u8]) -> Option<Picture> {
        /// Blue, green, red, nothing.
        const BGR: [u8; 16] = [0x24, 0xC3, 0xDD, 0x6F, 0x03, 0x4E, 0xFE, 0x4B, 0xB1, 0x85, 0x3D, 0x77, 0x76, 0x8D, 0xC9, 0x0E];
        let made = |code: i32, o: Ptr| if code < 0 || o.is_null() { None } else { Some(Object(o)) };
        let mut o = null_mut();
        let factory = made(WICCreateImagingFactory_Proxy(0x236, &mut o), o)?;
        let stream = made(0, SHCreateMemStream(d.as_ptr(), d.len() as u32))?;
        o = null_mut();
        let decoder = made(call!(factory.0, 4, (Ptr, *const c_void, u32, *mut Ptr), stream.0, null(), 0, &mut o), o)?;
        o = null_mut();
        let frame = made(call!(decoder.0, 13, (u32, *mut Ptr), 0, &mut o), o)?;
        let (mut w, mut h) = (0u32, 0u32);
        call!(frame.0, 3, (*mut u32, *mut u32), &mut w, &mut h);
        if w == 0 || h == 0 || w as u64 * h as u64 > 40_000_000 { return None; }
        o = null_mut();
        let dots = made(WICConvertBitmapSource(&BGR, frame.0, &mut o), o)?;
        let mut all = vec![0u32; w as usize * h as usize];
        if call!(dots.0, 7, (*const c_void, u32, u32, *mut u32), null(), w * 4, w * h * 4, all.as_mut_ptr()) < 0 { return None; }
        for p in &mut all { *p &= 0xFFFFFF; }
        Some((all, w as usize))
    }
    #[cfg(windows)]
    let (all, w) = unsafe {
        let ready = CoInitializeEx(null_mut::<c_void>(), 0) >= 0;
        let p = read(d);
        if ready { CoUninitialize(); }
        p?
    };
    let h = all.len() / w;
    // About what the menus show: mean of the dots of each square.
    let by = (w / 636).min(h / 354).max(1);
    if by == 1 { return Some((all, w)); }
    let (nw, nh) = (w / by, h / by);
    let mean = |x: usize, y: usize| {
        let mut s = [0; 3];
        for j in 0..by { for p in &all[(y * by + j) * w + x * by..][..by] { for (k, s) in s.iter_mut().enumerate() { *s += p >> (k * 8) & 255; } } }
        let n = (by * by) as u32;
        s[0] / n | (s[1] / n) << 8 | (s[2] / n) << 16
    };
    Some(((0..nw * nh).map(|i| mean(i % nw, i / nw)).collect(), nw))
}

/// What a page answers.
#[derive(Debug, PartialEq)]
pub enum Json { Nothing, Yes(bool), Number(f64), Text(String), List(Vec<Json>), Map(Vec<(String, Json)>) }
impl Json {
    pub fn read(t: &str) -> Option<Json> { let mut r = Reader { d: t.as_bytes(), at: 0 }; let j = r.value(0)?; r.blank(); (r.at == r.d.len()).then_some(j) }
    pub fn at(&self, k: &str) -> &Json { match self { Json::Map(m) => m.iter().find(|e| e.0 == k).map_or(&Json::Nothing, |e| &e.1), _ => &Json::Nothing } }
    pub fn all(&self) -> &[Json] { if let Json::List(l) = self { l } else { &[] } }
    pub fn text(&self) -> &str { if let Json::Text(t) = self { t } else { "" } }
    pub fn number(&self) -> u64 { match self { Json::Number(n) => *n as u64, Json::Text(t) => t.parse().unwrap_or(0), _ => 0 } }
}
struct Reader<'a> { d: &'a [u8], at: usize }
impl Reader<'_> {
    fn blank(&mut self) { while self.d.get(self.at).is_some_and(|c| c.is_ascii_whitespace()) { self.at += 1; } }
    fn sign(&mut self, c: u8) -> bool { self.blank(); let y = self.d.get(self.at) == Some(&c); self.at += y as usize; y }
    fn word(&mut self, w: &str, j: Json) -> Option<Json> { self.d.get(self.at..)?.starts_with(w.as_bytes()).then(|| { self.at += w.len(); j }) }
    fn value(&mut self, deep: u32) -> Option<Json> {
        if deep > 60 { return None; }
        self.blank();
        match self.d.get(self.at)? {
            b'{' => {
                self.at += 1;
                let mut m = vec![];
                if self.sign(b'}') { return Some(Json::Map(m)); }
                loop {
                    self.blank();
                    let k = self.string()?;
                    if !self.sign(b':') { return None; }
                    m.push((k, self.value(deep + 1)?));
                    if self.sign(b'}') { return Some(Json::Map(m)); }
                    if !self.sign(b',') { return None; }
                }
            }
            b'[' => {
                self.at += 1;
                let mut l = vec![];
                if self.sign(b']') { return Some(Json::List(l)); }
                loop {
                    l.push(self.value(deep + 1)?);
                    if self.sign(b']') { return Some(Json::List(l)); }
                    if !self.sign(b',') { return None; }
                }
            }
            b'"' => Some(Json::Text(self.string()?)),
            b't' => self.word("true", Json::Yes(true)), b'f' => self.word("false", Json::Yes(false)), b'n' => self.word("null", Json::Nothing),
            _ => {
                let from = self.at;
                while self.d.get(self.at).is_some_and(|c| c.is_ascii_digit() || b"+-.eE".contains(c)) { self.at += 1; }
                Some(Json::Number(std::str::from_utf8(&self.d[from..self.at]).ok()?.parse().ok()?))
            }
        }
    }
    fn string(&mut self) -> Option<String> {
        if self.d.get(self.at) != Some(&b'"') { return None; }
        self.at += 1;
        let mut out: Vec<u8> = vec![];
        let mut high = 0;
        loop {
            let c = *self.d.get(self.at)?;
            self.at += 1;
            match c {
                b'"' => return String::from_utf8(out).ok(),
                b'\\' => {
                    let c = *self.d.get(self.at)?;
                    self.at += 1;
                    match c {
                        b'n' => out.push(b'\n'), b't' => out.push(b' '), b'r' | b'b' | b'f' => {}
                        b'u' => {
                            let v = u32::from_str_radix(std::str::from_utf8(self.d.get(self.at..self.at + 4)?).ok()?, 16).ok()?;
                            self.at += 4;
                            // Two halves for what is beyond 16 bits.
                            let v = match v { 0xD800..=0xDBFF => { high = v; continue } 0xDC00..=0xDFFF if high != 0 => 0x10000 + ((high - 0xD800) << 10) + (v - 0xDC00), v => v };
                            high = 0;
                            out.extend(char::from_u32(v).unwrap_or('?').encode_utf8(&mut [0; 4]).as_bytes());
                        }
                        c => out.push(c),
                    }
                }
                c => out.push(c),
            }
        }
    }
}

/// The text of a page, without its tags.
pub fn plain(html: &str) -> String {
    let (mut out, mut rest) = (String::new(), html);
    while let Some(k) = rest.find(['<', '&', '\n']) {
        out += &rest[..k];
        let end = |c: char| rest[k..].find(c).map(|e| k + e);
        match rest.as_bytes()[k] {
            b'<' => {
                let Some(e) = end('>') else { rest = ""; break };
                let tag = rest[k + 1..e].to_ascii_lowercase();
                let name = tag.trim_start_matches('/').split(|c: char| !c.is_ascii_alphanumeric()).next().unwrap_or("");
                match name { "br" | "p" | "div" | "h1" | "h2" | "h3" | "h4" | "ul" | "ol" | "tr" => out.push('\n'), "li" if !tag.starts_with('/') => out += "\n- ", _ => {} }
                rest = &rest[e + 1..];
            }
            b'&' => {
                let e = end(';').filter(|e| e - k < 10);
                let c = e.and_then(|e| match &rest[k + 1..e] {
                    "nbsp" => Some(' '), "amp" => Some('&'), "lt" => Some('<'), "gt" => Some('>'), "quot" => Some('"'), "apos" | "rsquo" | "lsquo" => Some('\''),
                    n => { let n = n.strip_prefix('#')?; match n.strip_prefix('x') { Some(h) => u32::from_str_radix(h, 16), None => n.parse() }.ok().and_then(char::from_u32) }
                });
                out.push(c.unwrap_or('&'));
                rest = &rest[if c.is_some() { e.unwrap() } else { k } + 1..];
            }
            _ => { out.push(' '); rest = &rest[k + 1..]; }
        }
    }
    out + rest
}

/// Words of the name of a game, whatever the site or the collection add to it.
fn words(name: &str) -> Vec<String> {
    let name = name.split('(').next().unwrap_or("").to_lowercase();
    let l = name.split(|c: char| !c.is_alphanumeric()).filter(|w| !matches!(*w, "" | "the")).map(String::from).collect::<Vec<_>>();
    // Names of the USA at the time.
    match l.join(" ").as_str() { "final fantasy ii" => words("Final Fantasy IV"), "final fantasy iii" => words("Final Fantasy VI"), _ => l }
}
pub fn escape(t: &str) -> String { t.bytes().map(|b| if b.is_ascii_alphanumeric() { (b as char).to_string() } else { format!("%{b:02X}") }).collect() }

#[derive(Clone, Default)]
pub struct Card { pub id: u64, pub name: String, pub author: String, pub likes: u64, pub views: u64, pub cover: String }
#[derive(Clone)]
pub struct File { pub id: u64, pub name: String, pub size: u64, /** Number of patches inside, or why it cannot be used; nothing while it is not known. */ pub inside: Option<Result<usize, &'static str>> }
#[derive(Clone, Default)]
pub struct Sheet { pub text: String, pub images: Vec<String>, pub files: Vec<File> }

pub enum Ask { Cards { game: String }, Sheet(u64), Picture(String), Shown(PathBuf), Fetch(u64, String), Open(PathBuf), Rom(Place), /** Files to write: those of a mod, then its picture and text. */ Keep(Vec<(PathBuf, Vec<u8>)>) }
pub enum Got {
    Cards(Result<Vec<Card>, String>), Sheet(u64, Result<Sheet, String>),
    /// Name of the picture, how it came, and what it shows.
    Picture(String, Option<(Vec<u8>, Picture)>),
    Progress(u64, usize), Patches(u64, Result<Vec<(String, Vec<u8>)>, String>), Rom(Vec<u8>), Kept(Result<(), String>),
}

const API: &str = "https://gamebanana.com/apiv11/";
fn page(path: &str) -> Result<Json, String> {
    let d = get(&format!("{API}{path}"), 8 << 20, &|_| {})?;
    Json::read(&String::from_utf8_lossy(&d)).ok_or(tr("REPONSE DE GAMEBANANA ILLISIBLE", "UNREADABLE ANSWER FROM GAMEBANANA").into())
}
/// Address of a picture, in one of its sizes.
fn image(j: &Json, size: &str) -> Option<String> {
    let f = [size, "_sFile"].iter().map(|k| j.at(k).text()).find(|f| !f.is_empty())?;
    Some(format!("{}/{f}", j.at("_sBaseUrl").text()))
}
fn cards(game: &str) -> Result<Vec<Card>, String> {
    let name = words(game);
    let found = page(&format!("Util/Search/Results?_sModelName=Game&_sSearchString={}", escape(&name.join(" "))))?;
    let id = found.at("_aRecords").all().iter().find(|r| words(r.at("_sName").text()) == name).map(|r| r.at("_idRow").number()).ok_or(tr("CE JEU N'A PAS DE PAGE SUR GAMEBANANA", "THIS GAME HAS NO PAGE ON GAMEBANANA"))?;
    let mut l = vec![];
    // shortcut: 400 mods at most; no game of the console has 50 today.
    for n in 1..=8 {
        let p = page(&format!("Mod/Index?_nPage={n}&_nPerpage=50&_aFilters%5BGeneric_Game%5D={id}"))?;
        let some = p.at("_aRecords").all();
        l.extend(some.iter().map(|r| Card {
            id: r.at("_idRow").number(), name: r.at("_sName").text().trim().into(), author: r.at("_aSubmitter").at("_sName").text().into(), likes: r.at("_nLikeCount").number(), views: r.at("_nViewCount").number(),
            // What the site itself hides at first stays hidden.
            cover: if r.at("_sInitialVisibility").text() != "show" { String::new() } else { r.at("_aPreviewMedia").at("_aImages").all().first().and_then(|i| image(i, "_sFile530")).unwrap_or_default() },
        }));
        if some.is_empty() || *p.at("_aMetadata").at("_bIsComplete") == Json::Yes(true) { break; }
    }
    if l.is_empty() { Err(tr("AUCUN MOD POUR CE JEU SUR GAMEBANANA", "NO MOD FOR THIS GAME ON GAMEBANANA").into()) } else { Ok(l) }
}
fn sheet(id: u64) -> Result<Sheet, String> {
    let p = page(&format!("Mod/{id}?_csvProperties=_sText,_sDescription,_aFiles,_aPreviewMedia"))?;
    let (short, long) = (plain(p.at("_sDescription").text()), plain(p.at("_sText").text()));
    // Newest first, as on the site.
    let files = p.at("_aFiles").all().iter().take(8).map(|f| File { id: f.at("_idRow").number(), name: f.at("_sFile").text().into(), size: f.at("_nFilesize").number(), inside: None }).collect();
    Ok(Sheet { text: format!("{short}\n\n{long}"), images: p.at("_aPreviewMedia").at("_aImages").all().iter().filter_map(|i| image(i, "_sFile530")).collect(), files })
}
/// What a file holds, from the list the site gives.
fn inside(f: &File) -> Result<usize, &'static str> {
    if crate::mods::known(&f.name) { return Ok(1); }
    if f.size > 64 << 20 { return Err(tr("TROP GROS POUR UN MOD SNES", "TOO LARGE FOR A SNES MOD")); }
    let l = get(&format!("{API}File/{}/RawFileList", f.id), 1 << 20, &|_| {}).map_err(|_| tr("CONTENU INCONNU", "UNKNOWN CONTENTS"))?;
    let l = String::from_utf8_lossy(&l).into_owned();
    match l.lines().filter(|n| crate::mods::known(n.trim())).count() {
        0 if l.to_lowercase().contains(".sfc") || l.to_lowercase().contains(".smc") => Err(tr("JEU ENTIER, PAS UN CORRECTIF", "WHOLE GAME, NOT A PATCH")),
        0 => Err(tr("RIEN POUR LA SNES DEDANS", "NOTHING FOR THE SNES INSIDE")), n => Ok(n),
    }
}

pub fn keep(l: &[(PathBuf, Vec<u8>)]) -> Result<(), String> { l.iter().try_for_each(|(p, d)| crate::win::write_whole(p, d)).map_err(|e| trf!("MOD NON ENREGISTRE: {e}", "MOD NOT SAVED: {e}")) }

/// Where the threads bring what was asked.
pub struct Web { to: mpsc::Sender<Got>, pub got: mpsc::Receiver<Got> }
impl Web {
    pub fn new() -> Web { let (to, got) = mpsc::channel(); Web { to, got } }
    pub fn ask(&self, a: Ask) {
        let to = self.to.clone();
        std::thread::spawn(move || {
            // Nobody listens any more once the page is left: nothing to do about it.
            let tell = |g: Got| { let _ = to.send(g); };
            match a {
                Ask::Cards { game } => tell(Got::Cards(cards(&game))),
                Ask::Sheet(id) => match sheet(id) {
                    Err(e) => tell(Got::Sheet(id, Err(e))),
                    Ok(mut s) => {
                        tell(Got::Sheet(id, Ok(s.clone())));
                        for k in 0..s.files.len() { s.files[k].inside = Some(inside(&s.files[k])); tell(Got::Sheet(id, Ok(s.clone()))); }
                    }
                },
                Ask::Picture(url) => { let d = get(&url, 20 << 20, &|_| {}).ok(); let p = d.and_then(|d| { let p = picture(&d)?; Some((d, p)) }); tell(Got::Picture(url, p)) }
                Ask::Shown(path) => { let p = std::fs::read(&path).ok().and_then(|d| { let p = picture(&d)?; Some((d, p)) }); tell(Got::Picture(path.to_string_lossy().into(), p)) }
                Ask::Fetch(id, name) => {
                    let d = get(&format!("https://gamebanana.com/dl/{id}"), 64 << 20, &|n| tell(Got::Progress(id, n)));
                    tell(Got::Patches(id, d.and_then(|d| if crate::mods::known(&name) { Ok(vec![(name, d)]) } else { crate::mods::unpacked(&d).ok_or(tr("ARCHIVE ILLISIBLE", "UNREADABLE ARCHIVE").into()) })));
                }
                // If it cannot be read, that is said when a mod is turned on.
                Ask::Rom(p) => if let Ok(r) = p.read() { tell(Got::Rom(r)); },
                Ask::Keep(l) => tell(Got::Kept(keep(&l))),
                Ask::Open(dir) => crate::win::explore(&dir),
            }
        });
    }
}

#[test]
fn pages() {
    let j = Json::read(r#" {"a":[1,-2.5e1,{"b":"\u00e9\ud83d\ude00\"\n"}],"c":true,"d":null,"e":{}} "#).unwrap();
    assert_eq!((j.at("a").all()[0].number(), j.at("a").all()[2].at("b").text(), j.at("c"), j.at("x").at("y").text()), (1, "\u{e9}\u{1F600}\"\n", &Json::Yes(true), ""));
    let all = r#"{"a":[1,"b\u00e9",{"c":[true,null]}]}"#;
    assert!((0..all.len()).filter(|&n| all.is_char_boundary(n)).all(|n| Json::read(&all[..n]).is_none()) && Json::read(&"[".repeat(1000)).is_none());
    assert_eq!(plain("Bien&nbsp;fait &amp; <b>vite</b><br>Oui&#039;<ul><li>un</li></ul> & <a"), "Bien fait & vite\nOui'\n\n- un\n & ");
    assert_eq!(words("Legend of Zelda, The - A Link to the Past (USA)"), words("The Legend of Zelda: A Link to the Past"));
    assert_ne!(words("Super Mario World (USA)"), words("Super Mario World: Super Mario Advance 2"));
    // Nothing but the site, nothing but the secure way.
    for u in ["http://gamebanana.com/a", "https://gamebanana.com.evil.net/a", "https://evilgamebanana.com/a", "https://gamebanana.com"] { assert_eq!(get(u, 1, &|_| {}), Err("ADRESSE INCONNUE".into())); }
    // Not a picture; then one red dot, in a BMP.
    assert!(picture(b"rien").is_none() && picture(&[]).is_none());
    let bmp = [&b"BM"[..], &[58, 0, 0, 0, 0, 0, 0, 0, 54, 0, 0, 0, 40, 0, 0, 0, 1, 0, 0, 0, 1, 0, 0, 0, 1, 0, 24, 0], &[0; 24], &[0, 0, 255, 0]].concat();
    assert_eq!(picture(&bmp), Some((vec![0xFF0000], 1)));
}
