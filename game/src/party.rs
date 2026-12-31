//! OpenKumite's own ways to play: two against two and free for all, at this computer or online, and one against one
//! online. The table holds who sits where with which fighter; its host alone changes it, and online sends it whole to
//! the others after each change (`net.rs`).
use crate::rules::fight::melee::{Rule, SEATS};
use crate::rules::menu::{select_move, ARENAS, ROSTER};
use kumite_sdk::Key;
use serde::{Deserialize, Serialize};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum Mode {
    Duel,
    Teams,
    Free,
}

impl Mode {
    pub fn name(self) -> &'static str {
        match self {
            Self::Duel => "1 VS 1",
            Self::Teams => "2 VS 2",
            Self::Free => "FREE FOR ALL",
        }
    }

    fn seats(self) -> usize {
        if self == Self::Duel {
            2
        } else {
            SEATS
        }
    }
}

/// The computer's levels, `Cpu::set_rank`'s.
pub const LEVELS: [&str; 5] = ["VERY EASY", "EASY", "NORMAL", "HARD", "VERY HARD"];
/// How long the table shows everyone's choice before the match.
pub const DECIDED: u32 = 60;

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Seat {
    /// Whose: a computer of the room by its token, a pad of this one by its number + 1; else the computer plays it.
    pub owner: Option<u64>,
    pub name: String,
    pub slot: usize,
    pub ready: bool,
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Table {
    pub mode: Mode,
    pub level: usize,
    pub seats: Vec<Seat>,
    /// The match's seed, while there is one.
    pub playing: Option<u32>,
}

impl Table {
    pub fn new(mode: Mode, level: usize, mut random: impl FnMut() -> u32) -> Self {
        let mut seats: Vec<Seat> = Vec::new();
        while seats.len() < mode.seats() {
            let slot = random() as usize % ROSTER.len();
            if seats.iter().all(|s| s.slot != slot) {
                seats.push(Seat { owner: None, name: String::new(), slot, ready: false });
            }
        }
        Self { mode, level, seats, playing: None }
    }

    /// The players', in the seats' order.
    pub fn owners(&self) -> Vec<u64> {
        self.seats.iter().filter_map(|s| s.owner).collect()
    }

    pub fn seat_of(&self, owner: u64) -> Option<usize> {
        self.seats.iter().position(|s| s.owner == Some(owner))
    }

    /// A newcomer sits down: of teams the second player opposite the first.
    pub fn sit(&mut self, owner: u64, name: &str) -> bool {
        if self.playing.is_some() || self.seat_of(owner).is_some() {
            return false;
        }
        let order: &[usize] = if self.mode == Mode::Teams { &[0, 2, 1, 3] } else { &[0, 1, 2, 3] };
        let Some(&at) = order.iter().find(|&&i| self.seats.get(i).is_some_and(|s| s.owner.is_none())) else { return false };
        let seat = &mut self.seats[at];
        (seat.owner, seat.name, seat.ready) = (Some(owner), name.to_owned(), false);
        true
    }

    pub fn leave(&mut self, owner: u64) {
        if let Some(i) = self.seat_of(owner) {
            let seat = &mut self.seats[i];
            (seat.owner, seat.name, seat.ready) = (None, String::new(), false);
        }
    }

    /// A player's key. Directions choose the fighter, K the next seat, P or Start decides, G takes that back.
    pub fn key(&mut self, owner: u64, key: Key) -> bool {
        let Some(i) = self.seat_of(owner).filter(|_| self.playing.is_none()) else { return false };
        let before = self.clone();
        let ready = self.seats[i].ready;
        match key {
            Key::Button(0) => self.seats[i].ready = false,
            _ if ready => {}
            Key::Button(3) => {
                // (never a player who has decided)
                let n = self.seats.len();
                if let Some(to) = (1..n).map(|d| (i + d) % n).find(|&j| !self.seats[j].ready) {
                    self.seats.swap(i, to);
                }
            }
            Key::Button(_) | Key::Start => self.seats[i].ready = true,
            Key::Left => self.seats[i].slot = select_move(self.seats[i].slot, -1, 0),
            Key::Right => self.seats[i].slot = select_move(self.seats[i].slot, 1, 0),
            Key::Up | Key::Down => self.seats[i].slot = select_move(self.seats[i].slot, 0, 1),
            Key::Back => {}
        }
        *self != before
    }

    /// Everyone has decided, and they are enough.
    pub fn decided(&self, least: usize) -> bool {
        let players = self.seats.iter().filter(|s| s.owner.is_some());
        players.clone().count() >= if self.mode == Mode::Duel { 2 } else { least } && players.clone().all(|s| s.ready)
    }

    /// Back from a match: everyone decides again.
    pub fn again(&mut self) {
        self.playing = None;
        self.seats.iter_mut().for_each(|s| s.ready = false);
    }

    /// Whether a table from another computer holds only what this one's could.
    pub fn valid(&self) -> bool {
        let owners = self.owners();
        self.seats.len() == self.mode.seats()
            && self.level < LEVELS.len()
            && self.seats.iter().all(|s| s.slot < ROSTER.len() && s.name.chars().count() <= NAME)
            && (1..owners.len()).all(|i| !owners[..i].contains(&owners[i]))
            && (self.playing.is_none() || self.decided(1))
    }

    /// The match as the loader takes it.
    pub fn args(&self) -> Vec<String> {
        let codes: Vec<&str> = self.seats.iter().map(|s| ROSTER[s.slot]).collect();
        let mut args: Vec<String> = if self.mode == Mode::Duel {
            ["--player", codes[0], "--opponent", codes[1], "--vs"].map(String::from).into()
        } else {
            let humans: Vec<String> = (0..self.seats.len()).filter(|&i| self.seats[i].owner.is_some()).map(|i| i.to_string()).collect();
            let rule = if self.mode == Mode::Teams { "teams" } else { "free" };
            vec!["--four".into(), rule.into(), "--fighters".into(), codes.join(","), "--humans".into(), humans.join(","), "--cpu-level".into(), self.level.to_string()]
        };
        // (the seed, so that every computer of the room takes the same arena)
        let seed = self.playing.unwrap_or(1);
        args.extend(["--stage".into(), ARENAS[seed as usize % ARENAS.len()].into(), "--seed".into(), seed.to_string()]);
        args
    }

    /// What a player is called over their fighter's head.
    pub fn name(&self, i: usize) -> String {
        match &self.seats[i] {
            Seat { owner: None, .. } => "CPU".into(),
            s => s.name.clone(),
        }
    }

    /// Who won: of teams both of them, of a draw nobody.
    pub fn result(&self, winner: Option<usize>) -> String {
        // (the computer's fighters by their own names)
        let who = |i: usize| if self.seats[i].owner.is_none() { crate::menu::NAMES[self.seats[i].slot].into() } else { self.name(i) };
        match (winner, self.mode) {
            (None, _) => "DRAW".into(),
            (Some(w), Mode::Teams) => format!("{} + {} WIN", who(w * 2), who(w * 2 + 1)),
            (Some(w), _) => format!("{} WINS", who(w)),
        }
    }
}

impl From<Mode> for Rule {
    fn from(m: Mode) -> Self {
        if m == Mode::Teams {
            Self::Teams
        } else {
            Self::Free
        }
    }
}

/// A nickname's and a room code's longest, a server's address's.
pub const NAME: usize = 10;
const CODE: usize = 5;
const SERVER: usize = 128;
/// (no 0 / O, 1 / I: read aloud without mistakes)
const CODE_CHARS: &str = "ABCDEFGHJKLMNPQRSTUVWXYZ23456789";
const NAME_CHARS: &str = "ABCDEFGHIJKLMNOPQRSTUVWXYZ0123456789";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Play {
    Here,
    Host,
    Join,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Row {
    Play,
    Mode,
    Level,
    Room,
    Name,
    Server,
    Start,
}

/// The screen before the table: how and where to play.
#[derive(Clone, Debug)]
pub struct Setup {
    pub play: Play,
    pub mode: Mode,
    pub level: usize,
    pub room: String,
    pub name: String,
    pub server: String,
    pub row: usize,
    /// The place in the row's text, while it is edited.
    pub edit: Option<usize>,
    /// Why the last try ended.
    pub note: String,
}

#[derive(Debug, PartialEq, Eq)]
pub enum Asked {
    Nothing,
    Leave,
    Start,
}

/// `s` in the letters of `set`, at most `n`.
fn only(s: &str, set: &str, n: usize) -> String {
    s.to_uppercase().chars().filter(|&c| set.contains(c)).take(n).collect()
}

pub fn name_of(s: &str) -> String {
    Some(only(s, NAME_CHARS, NAME)).filter(|n| !n.is_empty()).unwrap_or_else(|| "PLAYER".into())
}

impl Setup {
    pub fn new(name: &str, server: &str, mut random: impl FnMut() -> u32) -> Self {
        let room = (0..CODE).map(|_| CODE_CHARS.as_bytes()[random() as usize % CODE_CHARS.len()] as char).collect();
        Self { play: Play::Here, mode: Mode::Teams, level: 2, room, name: name_of(name), server: server.into(), row: 0, edit: None, note: String::new() }
    }

    /// (a guest's mode and level are the host's)
    pub fn rows(&self) -> &'static [Row] {
        match self.play {
            Play::Here => &[Row::Play, Row::Mode, Row::Level, Row::Start],
            Play::Host => &[Row::Play, Row::Mode, Row::Level, Row::Room, Row::Name, Row::Server, Row::Start],
            Play::Join => &[Row::Play, Row::Room, Row::Name, Row::Server, Row::Start],
        }
    }

    pub fn now(&self) -> Row {
        self.rows()[self.row]
    }

    fn text(&mut self) -> Option<(&mut String, Option<&'static str>, usize)> {
        match self.now() {
            Row::Room if self.play == Play::Join => Some((&mut self.room, Some(CODE_CHARS), CODE)),
            Row::Name => Some((&mut self.name, Some(NAME_CHARS), NAME)),
            Row::Server => Some((&mut self.server, None, SERVER)),
            _ => None,
        }
    }

    pub fn typed(&mut self, c: char) {
        let Some(edit) = self.edit else { return };
        let Some((text, set, most)) = self.text() else { return };
        if c == '\u{8}' {
            if edit > 0 {
                text.remove(edit - 1);
                self.edit = Some(edit - 1);
            }
            return;
        }
        let c = if set.is_some() { c.to_ascii_uppercase() } else { c };
        if set.map_or(c.is_ascii_graphic(), |set| set.contains(c)) && text.len() < most {
            text.insert(edit, c);
            self.edit = Some(edit + 1);
        }
    }

    pub fn key(&mut self, key: Key) -> Asked {
        self.note.clear();
        let step = match key {
            Key::Left => -1,
            Key::Right => 1,
            _ => 0,
        };
        let turn = |i: usize, n: usize| (i as i32 + if step == 0 { 1 } else { step }).rem_euclid(n as i32) as usize;
        if let Some(edit) = self.edit {
            let Some((text, set, most)) = self.text() else { return Asked::Nothing };
            match key {
                Key::Start | Key::Back => self.edit = None,
                // (a pad turns the letter at the place, or adds one at the end; G deletes it)
                Key::Button(0) if edit < text.len() => {
                    text.remove(edit);
                }
                Key::Button(0) => {}
                Key::Up | Key::Down | Key::Button(_) => {
                    let set = set.unwrap_or("abcdefghijklmnopqrstuvwxyz0123456789.:/-").as_bytes();
                    if edit < text.len() {
                        let at = set.iter().position(|&c| c == text.as_bytes()[edit]).unwrap_or(0);
                        let to = (at + if matches!(key, Key::Down | Key::Button(3)) { set.len() - 1 } else { 1 }) % set.len();
                        text.replace_range(edit..=edit, &char::from(set[to]).to_string());
                    } else if text.len() < most {
                        text.push(char::from(set[0]));
                    }
                }
                Key::Left | Key::Right => self.edit = Some((edit as i32 + step).clamp(0, text.len() as i32) as usize),
            }
            return Asked::Nothing;
        }
        match key {
            Key::Back => return Asked::Leave,
            Key::Up | Key::Down => {
                let n = self.rows().len();
                self.row = (self.row + if key == Key::Up { n - 1 } else { 1 }) % n;
            }
            Key::Button(0) => return Asked::Leave,
            _ => match self.now() {
                Row::Play => {
                    let all = [Play::Here, Play::Host, Play::Join];
                    self.play = all[turn(all.iter().position(|&p| p == self.play).unwrap_or(0), 3)];
                    if self.play == Play::Here && self.mode == Mode::Duel {
                        self.mode = Mode::Teams;
                    }
                }
                Row::Mode => {
                    // (one against one at this computer is VS)
                    let all: &[Mode] = if self.play == Play::Here { &[Mode::Teams, Mode::Free] } else { &[Mode::Duel, Mode::Teams, Mode::Free] };
                    self.mode = all[turn(all.iter().position(|&m| m == self.mode).unwrap_or(0), all.len())];
                }
                Row::Level => self.level = turn(self.level, LEVELS.len()),
                Row::Start if step == 0 => {
                    if self.play != Play::Here && (self.room.len() != CODE || self.name.is_empty() || self.server.is_empty()) {
                        self.note = "Fill in the room code, your name and the server.".into();
                        return Asked::Nothing;
                    }
                    return Asked::Start;
                }
                Row::Room | Row::Name | Row::Server if step == 0 => self.edit = self.text().map(|t| t.0.len()),
                _ => {}
            },
        }
        Asked::Nothing
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn dice() -> impl FnMut() -> u32 {
        let mut n = 0;
        move || {
            n += 7;
            n
        }
    }

    #[test]
    fn players_sit_choose_and_decide() {
        let mut t = Table::new(Mode::Teams, 2, dice());
        assert!(t.sit(11, "ANN") && t.sit(22, "BOB") && !t.sit(11, "ANN"));
        assert_eq!((t.seat_of(11), t.seat_of(22)), (Some(0), Some(2)), "opposite each other");
        assert!(!t.decided(1) && t.valid());
        // K: to the same side; the computer's fighter there goes to the seat left
        assert!(t.key(22, Key::Button(3)) && t.key(22, Key::Button(3)) && t.key(22, Key::Button(3)));
        assert_eq!((t.seat_of(11), t.seat_of(22)), (Some(3), Some(1)), "past a player who has not decided: they change seats");
        assert!(t.key(11, Key::Button(3)));
        let slot = t.seats[0].slot;
        assert!(t.key(11, Key::Right) && t.seats[0].slot != slot);
        assert!(t.key(11, Key::Start) && !t.key(11, Key::Right), "decided");
        // (a player who has decided keeps the seat)
        assert!(t.key(22, Key::Button(3)));
        assert_eq!((t.seat_of(11), t.seat_of(22)), (Some(0), Some(2)));
        assert!(!t.key(33, Key::Start) && t.key(22, Key::Button(2)) && t.decided(2));
        t.playing = Some(5);
        assert!(t.valid() && !t.sit(33, "EVE") && !t.key(11, Key::Button(0)));
        let args = t.args();
        assert!(args.windows(2).any(|a| a == ["--stage", "DJO"]) && args.windows(2).any(|a| a == ["--seed", "5"]));
        assert!(args.windows(2).any(|a| a == ["--humans", "0,2"]) && args.windows(2).any(|a| a == ["--four", "teams"]));
        assert_eq!(t.result(Some(1)), format!("BOB + {} WIN", crate::menu::NAMES[t.seats[3].slot]));
        t.again();
        t.leave(22);
        assert!(!t.decided(1) && t.owners() == [11]);
    }

    #[test]
    fn a_strangers_table_is_checked() {
        let mut t = Table::new(Mode::Duel, 0, dice());
        assert!(t.sit(1, "A") && t.sit(3, "B") && !t.sit(5, "C") && t.valid());
        let bad = |f: &dyn Fn(&mut Table)| {
            let mut t = t.clone();
            f(&mut t);
            !t.valid()
        };
        assert!(bad(&|t| t.seats[0].slot = 16));
        assert!(bad(&|t| t.level = 5));
        assert!(bad(&|t| t.seats[1].owner = Some(1)));
        assert!(bad(&|t| t.mode = Mode::Free));
        assert!(bad(&|t| t.playing = Some(1)), "nobody has decided");
        assert!(bad(&|t| t.seats[0].name = "X".repeat(99)));
    }

    #[test]
    fn the_setup_edits_its_rows() {
        let mut s = Setup::new("José", "ws://a", dice());
        assert_eq!((s.name.as_str(), s.room.len()), ("JOS", 5));
        s.key(Key::Left);
        assert_eq!((s.play, s.now()), (Play::Join, Row::Play));
        s.key(Key::Down);
        s.typed('X');
        assert_eq!((s.edit, s.room.len()), (None, 5), "not opened");
        s.key(Key::Button(2));
        (0..5).for_each(|_| s.typed('\u{8}'));
        assert_eq!((s.room.as_str(), s.edit), ("", Some(0)));
        s.typed('\u{8}');
        "ab0c2345".chars().for_each(|c| s.typed(c));
        assert_eq!(s.room, "ABC23");
        s.key(Key::Left);
        s.key(Key::Button(2));
        assert_eq!(s.room, "ABC24");
        s.key(Key::Button(0));
        assert_eq!(s.room, "ABC2");
        s.key(Key::Start);
        s.key(Key::Up);
        s.key(Key::Up);
        assert_eq!(s.key(Key::Start), Asked::Nothing, "the code is short");
        assert!(!s.note.is_empty());
        s.room = "ABCDE".into();
        assert_eq!(s.key(Key::Start), Asked::Start);
        assert_eq!(s.key(Key::Back), Asked::Leave);
    }
}
