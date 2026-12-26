//! Online: the room (its table is the host's: `party.rs`), and a match's rollback.
//!
//! A guest sends its keys to the host, who sends the whole table to all after each change ([`LobbyMsg::Start`] carries
//! it, with the match's number). Each match has a rollback session of its own.
use crate::party::Table;
use crate::rules::fight::Buttons;
use anyhow::Result;
use kumite_net::driver::{apply_with, NetAddr, NetPlay, Requests};
use kumite_net::link::{Link, LinkSocket};
use kumite_net::{LobbyMsg, Member, Token};
use kumite_sdk::Key;
use ok_pak_common::input::Pad;
use std::cell::RefCell;
use std::rc::Rc;

const KEYS: [Key; 9] = [Key::Up, Key::Down, Key::Left, Key::Right, Key::Start, Key::Button(0), Key::Button(1), Key::Button(2), Key::Button(3)];
/// The keys a guest's poll may bring: a flood is dropped.
const MOST_KEYS: usize = 32;

pub struct Room {
    link: Rc<RefCell<Link>>,
    /// None: a guest not seated yet.
    pub table: Option<Table>,
    /// The match's number, each session's own.
    matches: u32,
    /// The host: who has loaded this match.
    loaded: Vec<Token>,
    all_loaded: bool,
}

impl Room {
    /// `table`: the host's.
    pub fn new(link: Link, table: Option<Table>) -> Self {
        let mut room = Self { link: Rc::new(RefCell::new(link)), table, matches: 0, loaded: Vec::new(), all_loaded: false };
        let (me, name) = (room.me(), room.link.borrow().name.clone());
        if let Some(t) = &mut room.table {
            t.sit(me, &name);
        }
        room
    }

    pub fn me(&self) -> Token {
        self.link.borrow().token
    }

    pub fn host(&self) -> bool {
        self.link.borrow().host
    }

    /// The host's table to everyone.
    fn tell(&mut self) {
        let Some(t) = &self.table else { return };
        let members = self.members(t);
        let Ok(setup) = serde_json::to_string(t) else { return };
        let mut link = self.link.borrow_mut();
        link.send(None, LobbyMsg::Room { members, seed: 0, next: 0 });
        link.send(None, LobbyMsg::Start { setup, seed: t.playing.unwrap_or(0), session: self.matches });
    }

    /// (the host first)
    fn members(&self, t: &Table) -> Vec<Member> {
        let me = self.me();
        let mut all: Vec<Member> = t.seats.iter().filter_map(|s| Some(Member { token: s.owner?, name: s.name.clone(), locals: 1 })).collect();
        all.sort_by_key(|m| m.token != me);
        all
    }

    /// This computer's player's key.
    pub fn key(&mut self, key: Key) -> bool {
        let me = self.me();
        if self.host() {
            let changed = self.table.as_mut().is_some_and(|t| t.key(me, key));
            if changed {
                self.tell();
            }
            return changed;
        }
        let to = self.link.borrow().host_token();
        if let (Some(to), Some(key)) = (to, KEYS.iter().position(|&k| k == key)) {
            self.link.borrow_mut().send(Some(to), LobbyMsg::Key { player: 0, key: key as u8 });
        }
        false
    }

    /// The host starts a match, or goes back to the table.
    pub fn play(&mut self, seed: Option<u32>) {
        let Some(t) = &mut self.table else { return };
        if seed.is_some() {
            t.playing = seed;
            self.matches = self.matches.wrapping_add(1);
            self.loaded.clear();
            self.all_loaded = false;
        } else {
            t.again();
        }
        self.tell();
    }

    pub fn matches(&self) -> u32 {
        self.matches
    }

    /// Each tick: what the others said. An error: the room is over here, and why.
    pub fn poll(&mut self) -> Result<(), String> {
        let host = self.host();
        let (said, gone, failed) = {
            let mut link = self.link.borrow_mut();
            (link.take(), link.take_gone(), link.failed.clone())
        };
        if let Some(why) = failed {
            return Err(why);
        }
        let mut keys = 0;
        let mut changed = false;
        for (from, said) in said {
            // (what only the host says is taken from the host alone: every guest reaches every other)
            let by_host = !host && Some(from) == self.link.borrow().host_token();
            match said {
                LobbyMsg::Hello { name, token, .. } if host => {
                    let Some(t) = &mut self.table else { continue };
                    if t.sit(token, &crate::party::name_of(&name)) {
                        changed = true;
                    } else if t.seat_of(token).is_none() {
                        let why = if t.playing.is_some() { "A MATCH IS ON" } else { "THE ROOM IS FULL" };
                        self.link.borrow_mut().refuse_peer(token, why);
                    }
                }
                LobbyMsg::Key { key, .. } if host => {
                    keys += 1;
                    if let (Some(t), Some(&key)) = (self.table.as_mut().filter(|_| keys <= MOST_KEYS), KEYS.get(usize::from(key))) {
                        changed |= t.key(from, key);
                    }
                }
                LobbyMsg::Ready { session } if host && session == self.matches => self.note_loaded(from),
                LobbyMsg::Room { members, .. } if by_host => self.link.borrow_mut().know(&members),
                LobbyMsg::Start { setup, session, .. } if by_host => {
                    let table = serde_json::from_str::<Table>(&setup).ok().filter(Table::valid).ok_or("THE HOST'S ROOM IS NOT VALID")?;
                    if session != self.matches {
                        (self.matches, self.all_loaded) = (session, false);
                    }
                    self.table = Some(table);
                }
                LobbyMsg::AllReady { session } if by_host && session == self.matches => self.all_loaded = true,
                // (0: this computer's own link, of the host's version or files)
                LobbyMsg::Refused(why) if by_host || from == 0 && !host => return Err(why),
                LobbyMsg::Bye if by_host => return Err("THE HOST LEFT".into()),
                LobbyMsg::Bye if host => changed |= self.gone(from),
                _ => {}
            }
        }
        for token in gone {
            if host {
                changed |= self.gone(token);
            } else if self.link.borrow().host_token().is_none() {
                return Err("THE HOST LEFT".into());
            }
        }
        if changed {
            self.tell();
        }
        Ok(())
    }

    /// The host: a guest has left. A match they were in is over.
    fn gone(&mut self, token: Token) -> bool {
        self.link.borrow_mut().forget(token);
        let Some(t) = self.table.as_mut().filter(|t| t.seat_of(token).is_some()) else { return false };
        if t.playing.is_some() {
            t.again();
        }
        t.leave(token);
        true
    }

    fn note_loaded(&mut self, token: Token) {
        self.loaded.push(token);
        if !self.all_loaded && self.table.as_ref().is_some_and(|t| t.owners().iter().all(|o| self.loaded.contains(o))) {
            self.all_loaded = true;
            self.link.borrow_mut().send(None, LobbyMsg::AllReady { session: self.matches });
        }
    }

    /// The match's session, once it is loaded here.
    pub fn session<G: Clone + 'static>(&mut self) -> Result<Net<G>> {
        let me = self.me();
        let owners = self.table.as_ref().map(Table::owners).unwrap_or_default();
        let players: Vec<Option<NetAddr>> = owners.iter().enumerate().map(|(i, &o)| (o != me).then_some(NetAddr::Seat(i as u8))).collect();
        self.link.borrow_mut().seats = owners;
        let net = Net(NetPlay::p2p(LinkSocket::open(self.link.clone(), self.matches), &players)?);
        let host = self.link.borrow().host_token();
        if self.host() {
            self.note_loaded(me);
        } else if let Some(to) = host {
            self.link.borrow_mut().send(Some(to), LobbyMsg::Ready { session: self.matches });
        }
        Ok(net)
    }

    pub fn all_loaded(&self) -> bool {
        self.all_loaded
    }

    /// What it waits for before anyone sits.
    pub fn meeting(&self) -> &'static str {
        if self.link.borrow().host_token().is_some() {
            "WAITING FOR A SEAT"
        } else {
            "LOOKING FOR THE HOST"
        }
    }
}

impl Drop for Room {
    fn drop(&mut self) {
        self.link.borrow_mut().send(None, LobbyMsg::Bye);
    }
}

/// (`start`: skips the entrances)
pub fn packed(b: Buttons, start: bool) -> Pad {
    Pad { up: b.up, down: b.down, left: b.left, right: b.right, buttons: u8::from(b.g) | u8::from(b.p) << 1 | u8::from(b.k) << 2, start }
}

fn buttons(p: Pad) -> Buttons {
    Buttons { left: p.left, right: p.right, up: p.up, down: p.down, g: p.buttons & 1 != 0, p: p.buttons & 2 != 0, k: p.buttons & 4 != 0 }
}

/// A match's rollback session over its whole state `G`.
pub struct Net<G: 'static>(pub NetPlay<G>);

impl<G: Clone + 'static> Net<G> {
    /// What a tick asked for: every frame `step` must run (the players' pads in their seats' order, and whether one
    /// pressed Start), after going back where a guess was wrong.
    pub fn run(&mut self, game: &mut G, asked: Requests<G>, hash: fn(&G) -> u64, step: &mut dyn FnMut(&mut G, &[Buttons], bool)) {
        let restore = |g: &mut G, kept: G| {
            *g = kept;
            true
        };
        let mut frame = |g: &mut G, pads: &[Pad]| {
            let start = pads.iter().any(|p| p.start);
            step(g, &pads.iter().map(|&p| buttons(p)).collect::<Vec<_>>(), start);
        };
        apply_with(&mut self.0, game, asked, |g| (g.clone(), hash(g)), restore, &mut frame);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::party::{Mode, DECIDED};
    use crate::rules::fight::melee::{Melee, Party, Rule, SEATS};
    use crate::rules::fight::{Fight, Phase};
    use crate::rules::{self as vf4, cpu::Cpu};
    use kumite_net::driver::Request;
    use std::cell::Cell;

    /// The packets on their way: when each arrives (a tick), from whom, to whom.
    type Wire = Rc<RefCell<Vec<(u32, u8, u8, ggrs::Message)>>>;

    /// Each packet takes 2 to 7 ticks: they overtake each other.
    struct Pipe {
        me: u8,
        wire: Wire,
        now: Rc<Cell<u32>>,
        rng: u32,
    }

    impl ggrs::NonBlockingSocket<NetAddr> for Pipe {
        fn send_to(&mut self, msg: &ggrs::Message, addr: &NetAddr) {
            if let NetAddr::Seat(to) = *addr {
                self.rng = self.rng.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                self.wire.borrow_mut().push((self.now.get() + 2 + (self.rng >> 24) % 6, self.me, to, msg.clone()));
            }
        }
        fn receive_all_messages(&mut self) -> Vec<(NetAddr, ggrs::Message)> {
            let mut wire = self.wire.borrow_mut();
            let (due, later): (Vec<_>, Vec<_>) = std::mem::take(&mut *wire).into_iter().partition(|m| m.2 == self.me && m.0 <= self.now.get());
            *wire = later;
            due.into_iter().map(|m| (NetAddr::Seat(m.1), m.3)).collect()
        }
    }

    /// Another pad every 7 ticks, walking at the others now and then: the guesses miss.
    fn pad(player: u32, tick: u32) -> Pad {
        let mut x = (tick / 7).wrapping_mul(0x9E37_79B9) ^ (player + 1).wrapping_mul(0x85EB_CA6B);
        x = (x ^ x >> 15).wrapping_mul(0x2C1B_3C6D);
        x ^= x >> 13;
        let b = |k: u32| x >> k & 1 != 0;
        Pad { up: b(3) && b(4) && b(5), down: b(5) && b(6), left: b(7) && b(1), right: b(8) && !b(7), buttons: (x >> 9) as u8 & 7, start: x >> 20 == 0 }
    }

    /// `game` on `n` computers for `frames`: the same on all of them at every frame once the guesses are put right.
    fn alike<G: Clone + 'static>(game: G, n: u8, frames: usize, hash: fn(&G) -> u64, step: &dyn Fn(&mut G, &[Buttons], bool)) -> G {
        let (wire, now): (Wire, Rc<Cell<u32>>) = Default::default();
        let mut all: Vec<(Net<G>, G, Vec<u64>)> = (0..n)
            .map(|me| {
                let players: Vec<_> = (0..n).map(|p| (p != me).then_some(NetAddr::Seat(p))).collect();
                let mut net = NetPlay::p2p(Pipe { me, wire: wire.clone(), now: now.clone(), rng: u32::from(me) + 1 }, &players).unwrap();
                net.peers_loading = false;
                (Net(net), game.clone(), Vec::new())
            })
            .collect();
        let mut back = 0;
        for tick in 0..frames as u32 * 4 {
            now.set(tick);
            for (me, (net, g, sums)) in all.iter_mut().enumerate() {
                for r in net.0.tick(&[pad(me as u32, tick)]) {
                    back += usize::from(matches!(r, Request::LoadGameState { .. }));
                    let plays = matches!(r, Request::AdvanceFrame { .. });
                    net.run(g, vec![r], hash, &mut |g, pads, start| step(g, pads, start));
                    if plays {
                        let f = net.0.frame() as usize;
                        sums.resize(sums.len().max(f), 0);
                        sums[f - 1] = hash(g);
                    }
                }
                assert!(net.0.gone.is_none() && !net.0.status.starts_with("DESYNC"), "computer {me}: {}", net.0.status);
            }
            if all.iter().all(|a| a.2.len() >= frames + 12) {
                break;
            }
        }
        assert!(back > 100, "only {back} times back");
        for a in &all {
            assert!(a.2.len() >= frames, "only {} frames", a.2.len());
            assert_eq!((0..frames).find(|&f| a.2[f] != all[0].2[f]), None, "the first frame that differs");
        }
        all.swap_remove(0).1
    }

    fn party() -> Option<Party> {
        let root = std::env::var_os("OK_VF4_ASSETS")?;
        let root = std::path::Path::new(&root);
        let (m, common) = (vf4::manifest(root).unwrap(), vf4::data::Common::load(root).unwrap());
        let fighters = ["AKI", "SHN", "LAU", "PAI"].map(|f| vf4::data::Fighter::load(root, &m, &common, f, 0).unwrap());
        Some(vf4::party_of(root, &m, common, fighters, "ARE").unwrap())
    }

    #[test]
    fn a_fight_of_two_online_is_the_same_on_both_computers() {
        let Some(party) = party() else { return };
        let setup = party.pair(0, 2).clone();
        let mut fight = Fight::new(&setup);
        fight.enter(&setup, [true; 2], 77);
        let end = alike(fight, 2, 1800, Fight::hash, &|f, pads, start| {
            if let Some(e) = f.entrance.as_mut().filter(|_| start) {
                e.skip();
            }
            f.step(&setup, [pads[0], pads[1]]);
        });
        assert!(end.entrance.is_none() && (end.round > 1 || end.f.iter().any(|f| f.hp < 200)), "nobody was hit");
    }

    #[test]
    fn a_match_of_four_online_is_the_same_on_every_computer() {
        let Some(party) = party() else { return };
        let ai = serde_json::from_slice(&std::fs::read(std::path::Path::new(&std::env::var_os("OK_VF4_ASSETS").unwrap()).join("gameplay/cpu_ai.json")).unwrap()).unwrap();
        let mut cpu: [Option<Cpu>; SEATS] = Default::default();
        cpu[3] = Cpu::new(&ai, party.data(3).char_id, 9);
        let melee = Melee::new(&party, Rule::Free, cpu, 5);
        let end = alike(melee, 3, 1800, Melee::hash, &|m, pads, _| {
            if m.phase != Phase::Over {
                m.step(&party, [pads[0], pads[1], pads[2], Buttons::default()]);
            }
        });
        assert!(end.f.iter().any(|f| f.hp < 200), "nobody was hit");
    }

    /// Every room polled until `done`.
    fn until(rooms: &mut [Room], done: impl Fn(&[Room]) -> bool) {
        let start = std::time::Instant::now();
        while !done(rooms) {
            assert!(start.elapsed().as_secs() < 5, "the rooms never agreed");
            for r in rooms.iter_mut() {
                r.poll().unwrap();
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }

    #[test]
    fn a_rooms_players_choose_play_and_leave_together() {
        let port = std::net::UdpSocket::bind("127.0.0.1:0").unwrap().local_addr().unwrap().port();
        let mut n = 0;
        let table = Table::new(Mode::Teams, 2, || {
            n += 1;
            n
        });
        let mut rooms = vec![Room::new(kumite_net::direct::host(port, "HOST", 1).unwrap(), Some(table))];
        for name in ["one", "TWO"] {
            let room = Room::new(kumite_net::direct::join(&format!("127.0.0.1:{port}"), name, 1).unwrap(), None);
            assert_eq!(room.meeting(), "LOOKING FOR THE HOST");
            room.link.borrow_mut().ask_host();
            rooms.push(room);
            until(&mut rooms, |r| r.iter().all(|x| x.table.as_ref().is_some_and(|t| t.owners().len() == r.len())));
        }
        let alike = |r: &[Room]| r.iter().all(|x| x.table == r[0].table);
        assert!(alike(&rooms));
        let table = |r: &Room| r.table.clone().unwrap();
        assert_eq!(table(&rooms[1]).seats.iter().map(|s| s.name.as_str()).collect::<Vec<_>>(), ["HOST", "TWO", "ONE", ""]);
        // a guest moves its own cursor only, and all decide
        let slot = table(&rooms[0]).seats[2].slot;
        rooms[1].key(Key::Right);
        until(&mut rooms, |r| alike(r) && table(&r[0]).seats[2].slot != slot);
        rooms.iter_mut().for_each(|r| {
            r.key(Key::Start);
        });
        until(&mut rooms, |r| alike(r) && table(&r[2]).decided(2));
        rooms[1].play(Some(4)); // (a guest cannot: its word is not the host's)
        rooms[0].play(Some(9));
        until(&mut rooms, |r| alike(r) && r.iter().all(|r| r.matches() == 1 && table(r).playing == Some(9)));
        // loaded one after the other: only then the clocks run; then the rollback's packets meet
        let mut nets: Vec<Net<u32>> = Vec::new();
        for room in &mut rooms {
            assert!(!room.all_loaded());
            nets.push(room.session().unwrap());
        }
        until(&mut rooms, |r| r.iter().all(Room::all_loaded));
        let mut games = [0u32; 3];
        let start = std::time::Instant::now();
        while games.iter().any(|&g| g < 60) {
            assert!(start.elapsed().as_secs() < 5, "{games:?}");
            for ((net, game), room) in nets.iter_mut().zip(&mut games).zip(&mut rooms) {
                room.poll().unwrap();
                net.0.peers_loading = false;
                let asked = net.0.tick(&[Pad::default()]);
                net.run(game, asked, |g| u64::from(*g), &mut |g, pads, _| *g += pads.len() as u32 / 3);
            }
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
        // a guest leaves in the match: the others are back at the table, its seat the computer's
        nets.clear();
        rooms.pop();
        until(&mut rooms, |r| alike(r) && table(&r[1]).playing.is_none() && table(&r[1]).owners().len() == 2);
        assert!(!table(&rooms[1]).decided(1) && DECIDED > 0);
        // the host leaves: the room is over
        rooms.remove(0);
        let start = std::time::Instant::now();
        while rooms[0].poll() != Err("THE HOST LEFT".into()) {
            assert!(start.elapsed().as_secs() < 5);
            std::thread::sleep(std::time::Duration::from_millis(3));
        }
    }
}
