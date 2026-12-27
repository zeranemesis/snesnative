//! RetroAchievements over the network, on a thread of its own: the game never waits for the server.
//! Only the "softcore" mode is claimed: saved states and going back in time are allowed there.
use crate::lang::{tr, trf};
use crate::{machine::Console, ra::{md5, Book}, ui::{Config, Toast, Waiting}, web::{ask, escape, Json}};
use std::{collections::VecDeque, sync::mpsc::{channel, Receiver, Sender}, time::{Duration, Instant, SystemTime, UNIX_EPOCH}};

const HOST: &str = "retroachievements.org";

/// A request to the server; what it refuses says why.
fn request(fields: &[(&str, &str)]) -> Result<Json, String> {
    let body = fields.iter().map(|(k, v)| format!("{k}={}", escape(v))).collect::<Vec<_>>().join("&");
    let answer = ask(HOST, "/dorequest.php", Some(&body), 32 << 20, &|_| {}).map_err(|_| tr("SERVEUR INJOIGNABLE", "SERVER CANNOT BE REACHED"))?.1;
    let j = Json::read(&String::from_utf8_lossy(&answer)).ok_or(tr("REPONSE ILLISIBLE", "ANSWER CANNOT BE READ"))?;
    if j.at("Success") == &Json::Yes(true) { return Ok(j); }
    Err(match j.at("Error").text() { "" => tr("REFUSE PAR LE SERVEUR", "REFUSED BY THE SERVER").into(), e => e.into() })
}

enum Job {
    Login(String, String),
    /// `turn` tells the answer of this game from the one before.
    Open { turn: u32, user: String, token: String, hash: String },
    Award(Waiting, String),
    Ping { user: String, token: String, game: u32, hash: String },
}
enum News { Login(Result<(String, String), String>), Open(u32, Result<(Book, String), String>), Awarded(Waiting) }

fn now() -> u64 { SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| d.as_secs()) }
fn open(user: &str, token: &str, hash: String) -> Result<(Book, String), String> {
    let game = request(&[("r", "gameid"), ("m", &hash)])?.at("GameID").number();
    if game == 0 { return Err(tr("JEU SANS SUCCES CONNUS", "NO KNOWN ACHIEVEMENTS FOR THIS GAME").into()); }
    let game = game.to_string();
    let who = [("u", user), ("t", token), ("g", &game)];
    let patch = request(&[&[("r", "patch")][..], &who].concat())?;
    let session = request(&[&[("r", "startsession")][..], &who, &[("h", "0"), ("m", &hash)]].concat())?;
    Ok((Book::read(&patch, &session), hash))
}
fn work(jobs: Receiver<Job>, news: Sender<News>) {
    for job in jobs {
        let n = match job {
            Job::Login(user, pass) => News::Login(request(&[("r", "login2"), ("u", &user), ("p", &pass)]).map(|j| (if j.at("User").text().is_empty() { user } else { j.at("User").text().into() }, j.at("Token").text().into()))),
            Job::Open { turn, user, token, hash } => News::Open(turn, open(&user, &token, hash)),
            Job::Award(w, token) => {
                let (id, late) = (w.id.to_string(), now().saturating_sub(w.when).to_string());
                let mut f = vec![("r", "awardachievement"), ("u", &w.user), ("t", &token), ("a", &id), ("h", "0"), ("m", &w.hash)];
                let mut proof = format!("{id}{}0", w.user);
                if late != "0" { f.push(("o", &late)); proof += &format!("{id}{late}"); }
                let proof = md5(proof.as_bytes());
                f.push(("v", &proof));
                // Kept for later unless the server has it.
                match request(&f) { Err(e) if !e.starts_with("User already has") => continue, _ => News::Awarded(w) }
            }
            Job::Ping { user, token, game, hash } => { let _ = request(&[("r", "ping"), ("u", &user), ("t", &token), ("g", &game.to_string()), ("h", "0"), ("x", &hash)]); continue; }
        };
        if news.send(n).is_err() { return; }
    }
}

pub struct Ra { to: Sender<Job>, from: Receiver<News>, turn: u32, hash: String, pub book: Book, pub toasts: VecDeque<Toast>, beat: Instant }
impl Ra {
    pub fn start() -> Ra {
        let ((to, jobs), (news, from)) = (channel(), channel());
        std::thread::spawn(move || work(jobs, news));
        Ra { to, from, turn: 0, hash: String::new(), book: Book::default(), toasts: VecDeque::new(), beat: Instant::now() }
    }
    fn send(&self, j: Job) { let _ = self.to.send(j); }
    /// A game starts, known by its hash.
    pub fn open(&mut self, cfg: &Config, game: &str) {
        self.close();
        if !cfg.token.is_empty() { self.send(Job::Open { turn: self.turn, user: cfg.user.clone(), token: cfg.token.clone(), hash: game.into() }); self.retry(cfg); }
    }
    pub fn close(&mut self) { self.turn += 1; self.book = Book::default(); self.toasts.clear(); }
    fn retry(&mut self, cfg: &Config) { self.beat = Instant::now(); for w in cfg.waiting.iter().filter(|w| w.user == cfg.user) { self.send(Job::Award(w.clone(), cfg.token.clone())); } }
    /// Once for each picture shown: what the player asks, and what came back. Something to say, now and then.
    /// `game`: the one being played, for a player who connects in the middle of it.
    pub fn poll(&mut self, cfg: &mut Config, game: Option<&str>) -> Option<String> {
        if let Some((user, pass)) = cfg.ask.take() { self.send(Job::Login(user, pass)); }
        if cfg.token.is_empty() && self.book.game != 0 { self.close(); }
        // Every two minutes: still playing, and what the server missed.
        if self.book.game != 0 && self.beat.elapsed() > Duration::from_secs(120) {
            self.send(Job::Ping { user: cfg.user.clone(), token: cfg.token.clone(), game: self.book.game, hash: self.hash.clone() });
            self.retry(cfg);
        }
        let mut say = None;
        while let Ok(n) = self.from.try_recv() {
            match n {
                News::Login(Ok((user, token))) => { (cfg.user, cfg.token, cfg.said) = (user, token, tr("Connecté", "Connected").into()); if let Some(g) = game { self.open(cfg, g); } }
                News::Login(Err(why)) => cfg.said = why,
                News::Open(turn, r) if turn == self.turn => match r {
                    Ok((book, hash)) => { self.toasts.push_back(Toast::new(book.title.clone(), trf!("{} SUCCES SUR {}", "{} OF {} ACHIEVEMENTS", book.got(), book.list.len()), book.icon.clone())); (self.book, self.hash) = (book, hash); }
                    Err(why) => say = Some(format!("RETROACHIEVEMENTS: {why}")),
                },
                News::Open(..) => {}
                News::Awarded(w) => cfg.waiting.retain(|o| *o != w),
            }
        }
        say
    }
    /// After each picture of the game; true if an achievement was won.
    pub fn frame(&mut self, c: &Console, cfg: &mut Config) -> bool {
        let won = self.book.frame(|at| c.seen(at));
        for &k in &won {
            let t = &self.book.list[k];
            let (title, text, badge, id) = (t.title.clone(), t.text.clone(), t.badge.clone(), t.id);
            self.toasts.push_back(Toast::new(title, text, badge));
            let w = Waiting { user: cfg.user.clone(), id, hash: self.hash.clone(), when: now() };
            cfg.waiting.push(w.clone());
            self.send(Job::Award(w, cfg.token.clone()));
        }
        !won.is_empty()
    }
}
