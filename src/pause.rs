//! What the player can do and change, as lines of the menu: over a game with F1, and in the launcher.
use crate::{cheats::{self, Cheat}, filter::{forces, names}, lang::{self, tr, trf}, menu::{Act, Clock, Info, Is, Keys, Menu, Page, Prize, Row, Shot}, ra::Book,
    ui::{ahead, buttons, hd, own_key, physical, plugs, Config, Input, Pictures, Slots, Tune, DEAD, FAST, MOVED, SHOT}};

/// A setting.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Set { Full, Volume, Filter, Force, Exact, Hd, Soft, Sprites, Sync, Fast, Speed, Rest, Ahead, Plug, Dead, Auto, Covers, Language, Reset, Own }
impl Set {
    fn name(self) -> &'static str {
        match self {
            Set::Full => tr("Plein écran", "Full screen"), Set::Volume => "Volume", Set::Filter => tr("Filtre", "Filter"), Set::Force => tr("Force du lissage", "Smoothing strength"), Set::Exact => tr("Pixels tous identiques", "Equal pixels"),
            Set::Speed => tr("Avance rapide", "Fast forward"), Set::Rest => tr("Pause hors fenêtre", "Pause in background"), Set::Dead => tr("Zone morte du stick", "Stick dead zone"), Set::Hd => tr("Mode 7 plus fin", "Finer mode 7"), Set::Soft => tr("Transparences adoucies", "Smoother transparency"),
            Set::Sprites => tr("Sprites sans clignoter", "No sprite flicker"), Set::Sync => tr("Image calée sur l'écran", "Sync to the screen"), Set::Fast => tr("Sans ralentissements", "No slowdowns"), Set::Ahead => tr("Réponse des boutons", "Button response"), Set::Plug => tr("Branché sur la console", "Plugged into the console"),
            Set::Auto => tr("Reprendre où j'ai quitté", "Resume where I left"), Set::Covers => tr("Jaquettes (Internet)", "Covers (Internet)"), Set::Language => "Langue / Language", Set::Reset => tr("Réglages d'origine", "Default settings"), Set::Own => tr("Réglages à part pour ce jeu", "Own settings for this game"),
        }
    }
    /// What it does.
    fn about(self) -> &'static str {
        match self {
            Set::Full => tr("Un jeu s'ouvre toujours en plein écran. F11 change aussi.", "A game always opens in full screen. F11 changes it too."),
            Set::Volume => tr("Son du jeu.", "Sound of the game."),
            Set::Filter => tr("L'aspect de l'image. Le jeu à droite montre le résultat.", "How the picture looks. The game on the right shows the result."),
            Set::Force => tr("Ne sert qu'avec le filtre lissé. Moins fort, les petites lettres restent plus lisibles.", "Only for the smooth filter. When lighter, small letters stay easier to read."),
            Set::Exact => tr("Chaque pixel du jeu a la même taille. L'image peut être plus petite.", "Every pixel of the game has the same size. The picture may be smaller."),
            Set::Speed => tr("Vitesse quand on tient Tab ou la gâchette droite.", "Speed while Tab or the right trigger is held."),
            Set::Rest => tr("Le jeu s'arrête quand vous passez à une autre fenêtre.", "The game stops when you go to another window."),
            Set::Dead => tr("Augmentez si le personnage avance tout seul.", "Raise it if the character moves by itself."),
            Set::Hd => tr("Sols et cartes en perspective plus fins (F-Zero, Mario Kart).", "Finer grounds and maps in perspective (F-Zero, Mario Kart)."),
            Set::Soft => tr("Plus de nuances que sur la console.", "More shades than on the console."),
            Set::Sprites => tr("Les personnages ne clignotent plus quand ils sont nombreux.", "Characters no longer flicker when there are many."),
            Set::Sync => tr("Défilements plus réguliers, sans coupure dans l'image.", "Smoother scrolling, without tearing."),
            Set::Fast => tr("Donne plus de temps au jeu quand il ralentit.", "Gives the game more time when it slows down."),
            Set::Ahead => tr("Montre plus tôt l'effet des boutons. Demande un PC plus rapide.", "Shows the effect of the buttons earlier. Needs a faster PC."),
            Set::Plug => tr("Manettes, souris ou pistolet. Automatique convient à presque tous les jeux.", "Pads, mouse or light gun. Automatic suits nearly every game."),
            Set::Auto => tr("Garde la partie quand vous quittez, et propose de la reprendre.", "Keeps the game when you leave, and offers to continue it."),
            Set::Covers => tr("Cherche les jaquettes sur Internet d'après le nom du jeu.", "Looks for covers on the Internet by the name of the game."),
            Set::Language => tr("Langue des menus.", "Language of the menus."),
            Set::Reset => tr("Remet tout comme au départ, sauf les touches, le dossier et le compte.", "Puts everything back, except the keys, the folder and the account."),
            Set::Own => tr("Les réglages d'image, de fluidité et de manettes ne valent plus que pour ce jeu.", "The picture, smoothness and pad settings are for this game only."),
        }
    }
    fn switch(self, c: &mut Config) -> Option<&mut bool> { Some(match self { Set::Full => &mut c.full, Set::Soft => &mut c.tune.soft, Set::Sprites => &mut c.tune.sprites, Set::Sync => &mut c.sync, Set::Fast => &mut c.tune.fast, Set::Auto => &mut c.auto, Set::Exact => &mut c.tune.exact, Set::Rest => &mut c.rest, Set::Covers => &mut c.covers, _ => return None }) }
    /// Where a choice is kept, and what it can be.
    fn choice(self, c: &mut Config) -> Option<(&mut u8, Vec<String>)> {
        let words = |l: &[&str]| l.iter().map(|w| w.to_string()).collect();
        let t = &mut c.tune;
        Some(match self {
            Set::Filter => (&mut t.filter, words(&names())), Set::Force => (&mut t.force, words(&forces().map(|f| f.0))), Set::Hd => (&mut t.hd, words(&hd())), Set::Ahead => (&mut t.ahead, words(&ahead())), Set::Plug => (&mut t.plug, words(&plugs())),
            Set::Speed => (&mut c.speed, FAST.map(|n| format!("×{n}")).into()), Set::Dead => (&mut c.dead, DEAD.map(|n| format!("{n} %")).into()), _ => return None,
        })
    }
    fn is(self, c: &Config) -> Is {
        if self == Set::Own { return Is::Switch(c.own()); }
        let (mut c, mut usual) = (c.clone(), Config::default());
        if let Some(&mut on) = self.switch(&mut c) { return Is::Switch(on); }
        if let (Some((&mut at, words)), Some((&mut first, _))) = (self.choice(&mut c), self.choice(&mut usual)) { return Is::Choice(words[at as usize].clone(), at != first); }
        match self { Set::Volume => Is::Level(c.volume), Set::Language => Is::Choice(tr("Français", "English").into(), false), _ => Is::Button(String::new()) }
    }
    fn change(self, c: &mut Config, back: bool) {
        if let Some(on) = self.switch(c) { *on = !*on; }
        else if let Some((at, words)) = self.choice(c) { let n = words.len(); *at = ((*at as usize + if back { n - 1 } else { 1 }) % n) as u8; }
        else if self == Set::Own { c.turn_own(); }
        else if self == Set::Language { c.english = !c.english; lang::set(c.english); }
        // The keys stay: they have their own line for that.
        else if self == Set::Reset { let d = Config::default(); (c.volume, c.sync, c.auto, c.speed, c.dead, c.rest) = (d.volume, d.sync, d.auto, d.speed, d.dead, d.rest); c.tune = Tune { pads: c.tune.pads, turbo: c.tune.turbo, ..d.tune }; }
    }
}

/// What a line of the menu does.
#[derive(Clone, Copy, PartialEq, Debug)]
enum Line { Words, Set(Set), Looks, /** Of the console, by its number: on the keyboard, on a pad, and by itself. */ Button(usize), Job(usize), Turbo(usize), Keys, Shots, Folder, Cheat(usize), Code, Name, Add, User, Pass, Connect, Leave }
/// Filters of the three pictures.
const LOOKS: [u8; 3] = [0, 1, 2];
/// The other keys, on the keyboard and on the pad.
fn help() -> [[&'static str; 3]; 10] {
    [["Menu", tr("F1 ou Échap", "F1 or Esc"), "Select + Start"], [tr("Plein écran", "Full screen"), "F11", ""], [tr("Sauver l'état", "Save state"), "F5", ""], [tr("Charger l'état", "Load state"), "F7", ""], [tr("Changer de place", "Next slot"), "F6", ""],
    [tr("Avance rapide", "Fast forward"), tr("Tenir Tab", "Hold Tab"), tr("Gâchette droite", "Right trigger")], [tr("Revenir en arrière", "Rewind"), tr("Tenir Retour", "Hold Backspace"), tr("Gâchette gauche", "Left trigger")],
    [tr("Ralenti", "Slow motion"), "F8", ""], [tr("Image par image", "Frame by frame"), "F9", ""], [tr("Photo de l'écran", "Screenshot"), "F12", ""]]
}

/// The menu and what is being typed in it.
pub struct Board {
    menu: Menu,
    /// The key of this line is about to be pressed, for a player.
    waiting: Option<(Line, usize)>,
    /// Name and password of the account; a code and its name.
    user: String, pass: String, code: String, name: String, wrong: bool,
}
/// What the launcher has to do.
#[derive(PartialEq, Debug)]
pub enum Wish { Nothing, Close, Folder }
impl Board {
    fn new(pages: &[Page], game: bool, c: &Config, pad: bool) -> Board { Board { menu: Menu::new(pages, game, pad), waiting: None, user: c.user.clone(), pass: String::new(), code: String::new(), name: String::new(), wrong: false } }
    /// The settings of the launcher.
    pub fn launcher(c: &Config, pad: bool) -> Board { Board::new(&[Page::Resume, Page::General, Page::Picture, Page::Smooth, Page::Sound, Page::Controls, Page::Success], false, c, pad) }

    /// The lines of the page.
    fn lines(&self, c: &Config) -> Vec<(Line, Row)> {
        let set = |s: Set| (Line::Set(s), Row::new(s.name(), s.is(c), s.about()));
        let title = |t: &str| (Line::Words, Row::new(t, Is::Title, ""));
        let texts = |l: &[&str]| l.iter().map(|w| w.to_string()).collect::<Vec<_>>();
        use Set::*;
        match self.menu.page() {
            Page::Picture => {
                let cards = [[tr("Pixels nets", "Sharp pixels"), tr("Comme les données", "As the data"), tr("du jeu", "of the game")], [tr("Lissé", "Smooth"), tr("Contours arrondis", "Rounded edges"), "xBR"], [tr("Télé", "Television"), tr("Lignes et halo", "Lines and glow"), tr("d'un tube", "of a tube")]];
                let mut l = vec![(Line::Looks, Row::new("", Is::Cards(cards.map(|c| c.map(String::from)), LOOKS.iter().position(|&f| f == c.tune.filter)), Filter.about()))];
                l.extend([Filter, Force, Full, Exact, Hd, Soft, Sprites].map(set));
                if !c.game.is_empty() { l.extend([Own, Reset, Language].map(set)); }
                l
            }
            Page::Smooth => [Sync, Ahead, Fast, Speed, Rest, Auto].map(set).into(),
            Page::Sound => vec![set(Volume)],
            Page::Controls => {
                let press = |line: Line, who: usize, name: String| if self.waiting == Some((line, who)) { tr("Appuyez…", "Press…").into() } else { name };
                let heads = |a: &str, b: &str| (Line::Words, Row::new("", Is::Heads(texts(&[a, b])), ""));
                let two = |line: Line, name: &str, is: &dyn Fn(usize) -> String, about: &str| (line, Row::new(name, Is::Cells([0, 1].map(|who| press(line, who, is(who))).into()), about));
                // What is plugged in is only kept for a game.
                let mut l = if c.game.is_empty() { vec![] } else { vec![set(Plug)] };
                l.push(heads(tr("Clavier, joueur 1", "Keyboard, player 1"), tr("Clavier, joueur 2", "Keyboard, player 2")));
                l.extend([4, 5, 6, 7].into_iter().chain(MOVED).map(|b| two(Line::Button(b), buttons()[b], &|who| own_key(c, who, b), tr("Entrée, puis la touche voulue. Échap annule, Retour arrière remet celle d'origine.", "Enter, then the key you want. Esc cancels, Backspace puts back the usual one."))));
                l.push(heads(tr("Manette 1", "Pad 1"), tr("Manette 2", "Pad 2")));
                l.extend(MOVED.map(|b| two(Line::Job(b), buttons()[b], &|who| physical()[c.tune.plays(who, b).trailing_zeros() as usize].into(), tr("Entrée, puis le bouton voulu. Échap annule, Retour arrière remet celui d'origine.", "Enter, then the button you want. Esc cancels, Backspace puts back the usual one."))));
                l.push(heads(tr("Tir auto, joueur 1", "Autofire, player 1"), tr("Tir auto, joueur 2", "Autofire, player 2")));
                l.extend(MOVED[..6].iter().map(|&b| two(Line::Turbo(b), buttons()[b], &|who| if c.tune.turbo[who] & 0x8000 >> b != 0 { tr("Oui", "Yes") } else { tr("Non", "No") }.into(), tr("Répète le bouton tant qu'il est tenu.", "Fires again and again while the button is held."))));
                l.push(set(Dead));
                l.push((Line::Keys, Row::new(tr("Remettre les touches d'origine", "Default keys"), Is::Button(String::new()), tr("Celles du clavier et des manettes, pour les deux joueurs.", "Those of the keyboard and of the pads, for both players."))));
                l.push(title(tr("Pendant le jeu", "During the game")));
                l.push(heads(tr("Clavier", "Keyboard"), tr("Manette", "Pad")));
                l.extend(help().map(|[name, key, pad]| (Line::Words, Row::new(name, Is::Show(texts(&[key, pad])), ""))));
                l.push((Line::Shots, Row::new(tr("Photos de l'écran", "Screenshots"), Is::Button(tr("Ouvrir le dossier", "Open the folder").into()), tr("Le dossier des photos prises avec F12.", "The folder of the pictures taken with F12."))));
                l
            }
            Page::Codes => {
                let mut rows: Vec<_> = c.cheats.iter().enumerate().filter(|(_, l)| l.game == c.game).map(|(k, l)| (Line::Cheat(k), Row::new(l.label(), Is::Switch(l.on), trf!("Code : {}", "Code: {}", l.line)))).collect();
                let shapes = tr("Pro Action Replay : 7E0DBE05. Game Genie, avec son tiret : C222-D4DD. Plusieurs ensemble : 7E0DBE05+7E0DBF09.", "Pro Action Replay: 7E0DBE05. Game Genie, with its dash: C222-D4DD. Several together: 7E0DBE05+7E0DBF09.");
                rows.push(title(if self.wrong { tr("Ce code n'est pas valable", "This code is not valid") } else { tr("Nouveau code", "New code") }));
                rows.push((Line::Code, Row::new("Code", Is::Field(self.code.clone()), shapes)));
                rows.push((Line::Name, Row::new(tr("Nom", "Name"), Is::Field(self.name.clone()), tr("Ce que fait le code, pour vous y retrouver.", "What the code does, to find it again."))));
                rows.push((Line::Add, Row::new(tr("Ajouter ce code", "Add this code"), Is::Button(String::new()), tr("Il est gardé pour ce jeu. Certains n'agissent qu'après avoir redémarré.", "It is kept for this game. Some only work after a restart."))));
                rows
            }
            Page::Success => {
                let about = tr("Les succès de RetroAchievements se gagnent en mode normal (softcore). Le mot de passe n'est pas conservé.", "The achievements of RetroAchievements are won in softcore mode. The password is not kept.");
                let mut l = if c.token.is_empty() { vec![title(tr("Votre compte RetroAchievements", "Your RetroAchievements account")), (Line::User, Row::new(tr("Nom", "Name"), Is::Field(self.user.clone()), about)), (Line::Pass, Row::new(tr("Mot de passe", "Password"), Is::Field("•".repeat(self.pass.chars().count())), about)), (Line::Connect, Row::new(tr("Se connecter", "Log in"), Is::Button(String::new()), about))] }
                    else { vec![(Line::Leave, Row::new(tr("Se déconnecter", "Log out"), Is::Button(c.user.clone()), about))] };
                if !c.said.is_empty() { l.push(title(&c.said)); }
                l
            }
            Page::General => {
                let mut l = vec![(Line::Folder, Row::new(tr("Dossier des jeux", "Games folder"), Is::Button(c.dir.file_name().unwrap_or(c.dir.as_os_str()).to_string_lossy().into()), c.dir.to_string_lossy()))];
                l.extend([Language, Covers, Reset].map(set));
                l
            }
            _ => vec![],
        }
    }
    /// True if the key or the button that was waited for came, or anything else was done with it.
    fn wait(&mut self, i: &Input, c: &mut Config) -> bool {
        let Some((line, who)) = self.waiting else { return false };
        match (i.key, i.pad, line) {
            (Some(0x1B), ..) => self.waiting = None,
            // F1 stays the key of the menu.
            (Some(k), _, Line::Button(b)) if k != 0x70 => { c.keys[who][b] = k; self.waiting = None; }
            (_, Some(b), Line::Job(k)) => { c.tune.pads[who][k] = b + 1; self.waiting = None; }
            _ => {}
        }
        true
    }
    /// Does what the menu asks for, unless it is not for the settings; true if the launcher has to look for games.
    fn apply(&mut self, act: Act, what: &[Line], c: &mut Config) -> bool {
        let line = |k: usize| what.get(k).copied().unwrap_or(Line::Words);
        match act {
            Act::Change(k, back) => match line(k) {
                Line::Set(s) => s.change(c, back),
                Line::Keys => (c.keys, c.tune.pads, c.tune.turbo) = Default::default(),
                Line::Shots => c.show = true,
                Line::Cheat(k) => c.cheats[k].on ^= true,
                Line::Add => {
                    self.wrong = cheats::read(&self.code).is_none();
                    if !self.wrong { c.cheats.push(Cheat { on: true, game: c.game.clone(), line: format!("{} {}", std::mem::take(&mut self.code).to_uppercase(), std::mem::take(&mut self.name).trim()).trim().into() }); }
                }
                Line::Connect => c.said = if self.user.trim().is_empty() || self.pass.is_empty() { tr("Nom et mot de passe, s'il vous plaît", "Name and password, please") } else { c.ask = Some((self.user.trim().into(), std::mem::take(&mut self.pass))); tr("Connexion…", "Connecting…") }.into(),
                Line::Leave => { c.token.clear(); c.said.clear(); }
                Line::Folder => return true,
                _ => {}
            },
            Act::Pick(_, k) => c.tune.filter = LOOKS[k],
            Act::Level(_, v) => c.volume = v,
            Act::Cell(k, who) => if let Line::Turbo(b) = line(k) { c.tune.turbo[who] ^= 0x8000 >> b; } else { self.waiting = Some((line(k), who)); },
            Act::Type(k, text, erase) => {
                let (field, most) = match line(k) { Line::Code => (&mut self.code, CODE), Line::Name => (&mut self.name, 40), Line::User => (&mut self.user, 64), Line::Pass => (&mut self.pass, 64), _ => return false };
                if erase { field.pop(); }
                let room = most - field.chars().count().min(most);
                field.extend(text.chars().filter(|c| most != CODE || !c.is_whitespace()).take(room));
            }
            Act::Delete(k, who) => match line(k) { Line::Cheat(k) => { c.cheats.remove(k); } Line::Button(b) => c.keys[who][b] = 0, Line::Job(k) => c.tune.pads[who][k] = 0, Line::Turbo(b) => c.tune.turbo[who] &= !(0x8000 >> b), _ => {} },
            _ => {}
        }
        false
    }
    /// One picture of the settings of the launcher.
    pub fn update(&mut self, i: &Input, c: &mut Config) -> Wish {
        let waited = self.wait(i, c);
        if i.toggle && !waited { return Wish::Close; }
        let (what, rows): (Vec<_>, _) = self.lines(c).into_iter().unzip();
        let act = self.menu.update(&keys(i, waited), &Info { rows, ..Info::default() });
        if act == Act::Close { Wish::Close } else if self.apply(act, &what, c) { Wish::Folder } else { Wish::Nothing }
    }
    pub fn moves(&self) -> bool { self.waiting.is_some() || self.menu.moves() }
    pub fn draw(&self, dots: &mut [u32], wide: usize, c: &Config) {
        let rows = self.lines(c).into_iter().map(|l| l.1).collect();
        self.menu.draw(dots, wide, &Info { title: "SNES Recomp", rows, ..Info::default() });
    }
}
/// Longest code that can be typed.
const CODE: usize = 200;
/// For the menu. `waited`: they were for a button to choose.
fn keys(i: &Input, waited: bool) -> Keys {
    if waited { return Keys { key: i.key.is_some(), pad: i.pad.is_some(), ..Keys::default() }; }
    let delete = i.key == Some(0x2E);
    // Letters are typed with the arrows still free; the mouse comes in 640ths of the height of the picture.
    Keys { up: i.up, down: i.down, left: i.left, right: i.right, ok: i.ok, back: i.back || i.away, page_up: i.page_up, page_down: i.page_down, erase: i.erase, delete, tab: i.menu, text: i.text.clone(), key: i.key.is_some(), pad: i.pad.is_some(), mouse: i.mouse, click: i.click }
}

#[derive(PartialEq, Debug)]
pub enum Choice { Stay, Resume, Save(usize), Load(usize), Reset, Quit }
/// Menu shown over a paused game.
pub struct Pause { board: Board, game: Game }
/// Its saved states, its name, and its cover among the pictures.
struct Game { slots: Slots, title: String, cover: String }
impl Game {
    fn info<'a>(&'a self, page: Page, rows: Vec<Row>, c: &Config, (book, art): (&'a Book, &'a Pictures), clock: &Clock) -> Info<'a> {
        let picture = |name: &str| art.get(name).and_then(|p| p.as_ref());
        let shots = self.slots.iter().map(|s| s.as_ref().map(|s| Shot { dots: &s.shot, wide: SHOT.0, age: s.age })).collect();
        let prizes = if page != Page::Success || c.token.is_empty() { vec![] } else {
            book.list.iter().map(|t| Prize { title: &t.title, text: &t.text, points: t.points, got: t.got, badge: picture(&t.badge), known: t.trigger.is_some(), far: t.trigger.as_ref().and_then(|t| t.measured).map(|(n, of)| (n as u64, of as u64)) }).collect()
        };
        Info { title: &self.title, cover: picture(&self.cover), played: Some(clock.told()), rows, shots, prizes, won: (!book.list.is_empty()).then(|| (book.got(), book.list.len())), kept: c.auto }
    }
}
impl Pause {
    /// `slot`: the last place used. `pad`: opened with one.
    pub fn new(title: String, cover: String, slots: Slots, slot: usize, c: &Config, pad: bool) -> Pause {
        let mut board = Board::new(&[Page::Resume, Page::States, Page::Picture, Page::Smooth, Page::Sound, Page::Controls, Page::Codes, Page::Success, Page::Restart, Page::Quit], true, c, pad);
        board.menu.last = slot;
        Pause { board, game: Game { slots, title, cover } }
    }
    pub fn update(&mut self, i: &Input, c: &mut Config, seen: (&Book, &Pictures), clock: &Clock) -> Choice {
        let waited = self.board.wait(i, c);
        // From anywhere, straight back to the game.
        if i.toggle && !waited { return Choice::Resume; }
        let (what, rows): (Vec<_>, _) = self.board.lines(c).into_iter().unzip();
        let info = self.game.info(self.board.menu.page(), rows, c, seen, clock);
        let act = self.board.menu.update(&keys(i, waited), &info);
        match act {
            Act::Close => Choice::Resume, Act::Save(k) => Choice::Save(k), Act::Load(k) => Choice::Load(k), Act::Restart => Choice::Reset, Act::Quit => Choice::Quit,
            act => { self.board.apply(act, &what, c); Choice::Stay }
        }
    }
    /// Pictures to look for: the badges on the screen and just below.
    pub fn wanted(&self, c: &Config, book: &Book) -> Vec<String> {
        let rows: Vec<Row> = self.board.lines(c).into_iter().map(|l| l.1).collect();
        let seen = self.board.menu.seen(&rows);
        [&self.game.cover].into_iter().chain(book.list.iter().skip(seen.start).take(seen.len()).map(|t| &t.badge)).filter(|n| !n.is_empty()).cloned().collect()
    }
    pub fn moves(&self) -> bool { self.board.moves() }
    /// Over the picture of the game, `wide` dots wide.
    pub fn draw(&self, dots: &mut [u32], wide: usize, c: &Config, seen: (&Book, &Pictures), clock: &Clock) {
        let rows = self.board.lines(c).into_iter().map(|l| l.1).collect();
        self.board.menu.draw(dots, wide, &self.game.info(self.board.menu.page(), rows, c, seen, clock));
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{ra::Trophy, ui::{Slot, Waiting}};
    struct Player { p: Pause, c: Config, b: Book }
    impl Player {
        fn new(slots: Slots) -> Player { let mut c = Config::default(); c.enter("JEU"); Player { p: Pause::new("Jeu".into(), String::new(), slots, 0, &c, false), c, b: Book::default() } }
        fn act(&mut self, f: impl Fn(&mut Input)) -> Choice {
            let mut i = Input::default(); f(&mut i);
            let (art, clock) = (Pictures::new(), Clock::default());
            let r = self.p.update(&i, &mut self.c, (&self.b, &art), &clock);
            self.p.draw(&mut vec![0; 160 * 90], 160, &self.c, (&self.b, &art), &clock);
            r
        }
        fn open(&mut self, page: Page) { while self.p.board.menu.page() != page { self.act(|i| i.down = true); } self.act(|i| i.ok = true); }
        fn to(&mut self, line: Line) { let k = self.p.board.lines(&self.c).iter().position(|l| l.0 == line).unwrap(); while self.p.board.menu.row() != k { self.act(|i| i.down = true); } }
        fn pages(&self) -> Vec<Page> { vec![Page::States, Page::Picture, Page::Smooth, Page::Sound, Page::Controls, Page::Codes, Page::Success] }
    }

    #[test]
    fn settings_survive_a_restart() {
        let mut p = Player::new(Default::default());
        p.c.dir = "C:\\Jeux = SNES".into();
        p.open(Page::Picture);
        p.act(|i| i.left = true);
        p.to(Line::Set(Set::Full)); p.act(|i| i.ok = true);
        assert!(p.c.tune.filter == 2 && !p.c.full);
        p.act(|i| i.back = true); p.open(Page::Sound); p.act(|i| i.left = true);
        p.act(|i| i.back = true); p.open(Page::Controls);
        // B = Q for the first player, S for the second; F1 stays the key of the menu, and Escape leaves the key as it was.
        p.to(Line::Button(0));
        p.act(|i| i.ok = true); p.act(|i| i.key = Some(0x51));
        p.act(|i| i.ok = true); assert_eq!(p.act(|i| (i.key, i.toggle) = (Some(0x70), true)), Choice::Stay); p.act(|i| (i.key, i.back) = (Some(0x1B), true));
        p.act(|i| i.right = true); p.act(|i| i.ok = true); p.act(|i| i.key = Some(0x53));
        assert!(p.c.volume == 9 && p.c.keys[0][0] == 0x51 && p.c.keys[1][0] == 0x53 && p.c.keys.iter().flatten().filter(|&&k| k != 0).count() == 2);
        p.act(|i| i.erase = true);
        assert_eq!(p.c.keys[1][0], 0);
        // Pads: B is now the right trigger, and nothing else happens; START is up.
        p.act(|i| i.left = true);
        p.to(Line::Job(0)); p.act(|i| i.ok = true); p.act(|i| (i.back, i.pad) = (true, Some(11)));
        p.to(Line::Job(3)); p.act(|i| i.ok = true); p.act(|i| i.pad = Some(0));
        // A fires by itself for the second player.
        p.to(Line::Turbo(8)); p.act(|i| i.right = true); p.act(|i| i.ok = true);
        assert_eq!((p.c.tune.plays(0, 0), p.c.tune.plays(0, 3), p.c.tune.plays(0, 1), p.c.tune.turbo), (0x800, 1, 0x4000, [0, 0x80]));
        // Connecting: the password goes to the server only.
        p.act(|i| i.back = true); p.open(Page::Success);
        p.act(|i| i.text = "Moi".into()); p.act(|i| i.ok = true); p.act(|i| i.text = "s=c rets".into()); p.act(|i| i.erase = true); p.act(|i| i.ok = true); p.act(|i| i.ok = true);
        assert!(p.c.ask == Some(("Moi".into(), "s=c ret".into())) && !p.c.write().contains("s=c ret"));
        p.act(|i| i.back = true);
        assert_eq!(p.act(|i| i.back = true), Choice::Resume);
        let mut c = p.c;
        c.leave();
        (c.ask, c.said, c.user, c.token) = (None, String::new(), "Moi".into(), "abc".into());
        c.waiting.push(Waiting { user: "Moi".into(), id: 7, hash: "d41d".into(), when: 5 });
        c.mods.push("Jeu (USA)|Un mod/a = b.ips".into());
        assert_eq!(Config::read(&c.write()), c);
        // Everything but the keys and the account goes back as it was.
        Set::Reset.change(&mut c, false);
        assert!(c.tune.filter == 0 && c.volume == 10 && c.token == "abc" && c.keys[0][0] == 0x51 && c.tune.plays(0, 0) == 0x800);
    }

    #[test]
    fn the_new_settings_are_kept_and_old_files_still_load() {
        // A file of before: nothing changes for the player.
        let c = Config::read("volume=7\nfiltre=3\nrapide=1\n");
        assert_eq!((c.tune.force, c.tune.exact, c.speed, c.dead, c.rest, c.tune.filter, c.tune.fast), (2, false, 1, 2, true, 3, true));
        let mut p = Player::new(Default::default());
        p.open(Page::Picture);
        p.to(Line::Set(Set::Own)); p.act(|i| i.ok = true);
        p.to(Line::Set(Set::Force)); p.act(|i| i.ok = true);
        p.to(Line::Set(Set::Exact)); p.act(|i| i.ok = true);
        p.to(Line::Set(Set::Filter)); p.act(|i| i.left = true);
        p.act(|i| i.back = true); p.open(Page::Smooth);
        for s in [Set::Speed, Set::Rest] { p.to(Line::Set(s)); p.act(|i| i.ok = true); }
        p.act(|i| i.back = true); p.open(Page::Controls);
        p.to(Line::Set(Set::Dead)); p.act(|i| i.ok = true);
        let mut c = Config::read(&p.c.write());
        assert_eq!((c.speed, c.dead, c.rest, c.tune.force, c.tune.exact), (2, 3, false, 2, false));
        // The picture is this game's own; the rest is for every game.
        c.enter("JEU");
        assert_eq!((c.tune.force, c.tune.exact, c.tune.filter), (0, true, 4));
        Set::Reset.change(&mut c, false);
        assert_eq!((c.speed, c.dead, c.rest, c.tune.force, c.tune.exact, c.tune.filter), (1, 2, true, 2, false, 0));
    }

    #[test]
    fn every_setting_has_a_line_that_changes_it() {
        for english in [false, true] {
            lang::set(english);
            let mut p = Player::new(Default::default());
            p.c.english = english;
            for page in p.pages() {
                p.act(|i| i.back = true);
                p.open(page);
                for (k, (line, row)) in p.p.board.lines(&p.c).into_iter().enumerate() {
                    if let Line::Set(s) = line {
                        assert!(!row.name.is_empty() && !row.about.is_empty());
                        let mut first = p.c.clone();
                        first.volume = 5;
                        let mut c = first.clone();
                        let act = if let Is::Level(v) = row.is { Act::Level(k, v / 3) } else { Act::Change(k, false) };
                        p.p.board.apply(act, &vec![line; k + 1], &mut c);
                        assert!(c != first, "{s:?}");
                        lang::set(english);
                    }
                }
            }
        }
    }

    #[test]
    fn f1_leaves_from_any_page_and_the_game_is_not_lost_at_once() {
        let mut p = Player::new(Default::default());
        for page in p.pages() { p.open(page); assert_eq!(p.act(|i| i.toggle = true), Choice::Resume); p.act(|i| i.back = true); }
        p.open(Page::Restart);
        assert_eq!(p.act(|i| i.ok = true), Choice::Reset);
        p.open(Page::Quit);
        assert_eq!(p.act(|i| i.ok = true), Choice::Quit);
        // In the launcher, the folder is for the launcher.
        let mut b = Board::launcher(&p.c, false);
        let mut act = |f: fn(&mut Input)| { let mut i = Input::default(); f(&mut i); b.update(&i, &mut p.c) };
        act(|i| i.down = true); act(|i| i.ok = true);
        assert_eq!((act(|i| i.ok = true), act(|i| i.toggle = true)), (Wish::Folder, Wish::Close));
    }

    #[test]
    fn a_state_goes_to_its_place() {
        let slot = || Some(Slot { shot: vec![0x123456; SHOT.0 * SHOT.1], age: 90 });
        let mut p = Player::new([slot(), None, slot(), None, None, None]);
        p.open(Page::States);
        assert_eq!(p.p.board.menu.shot(), Some(0));
        p.act(|i| i.right = true);
        // Nothing to load in the second place: it can only be filled.
        assert_eq!((p.p.board.menu.shot(), p.act(|i| i.ok = true)), (Some(1), Choice::Save(1)));
        p.act(|i| i.right = true); p.act(|i| i.ok = true);
        assert_eq!(p.act(|i| i.ok = true), Choice::Load(2));
        p.act(|i| i.right = true);
        assert_eq!(p.act(|i| i.ok = true), Choice::Save(2));
        // The badges in sight, after the cover.
        (p.p.game.cover, p.c.token) = ("0/Jeu".into(), "abc".into());
        p.b = Book { game: 1, title: "Jeu".into(), icon: "Images/1".into(), list: (0..30).map(|n| Trophy { id: n, title: format!("Succès {n}"), text: "Une description plutôt longue".into(), points: 5, badge: "1".into(), got: n % 3 == 0, trigger: None }).collect() };
        p.act(|i| i.back = true); p.act(|i| i.back = true);
        p.open(Page::Success);
        for _ in 0..40 { p.act(|i| i.down = true); }
        assert_eq!(p.p.wanted(&p.c, &p.b)[..2], ["0/Jeu", "1"]);
    }

    #[test]
    fn a_code_is_typed_then_deleted() {
        let mut p = Player::new(Default::default());
        p.c.cheats.push(Cheat { on: true, game: "AUTRE".into(), line: "7E000001".into() });
        p.open(Page::Codes);
        // A wrong one is not added.
        p.to(Line::Code); p.act(|i| i.text = "7e0dbe".into()); p.to(Line::Add); p.act(|i| i.ok = true);
        assert_eq!(p.c.cheats.len(), 1);
        p.to(Line::Code); p.act(|i| i.text = " 02".into()); p.act(|i| i.ok = true); p.act(|i| i.text = "Vies".into()); p.act(|i| i.ok = true); p.act(|i| i.ok = true);
        assert_eq!((p.c.cheats.len(), p.c.cheats[1].label(), cheats::active(&p.c.cheats, "JEU")), (2, "Vies", vec![(0x7E_0DBE, 2)]));
        p.to(Line::Cheat(1)); p.act(|i| i.ok = true);
        assert!(!p.c.cheats[1].on);
        p.act(|i| i.key = Some(0x2E));
        assert_eq!((p.c.cheats.len(), p.c.cheats[0].game.as_str()), (1, "AUTRE"));
    }
}
