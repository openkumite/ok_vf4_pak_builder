//! Four at this computer, and online: the setup, the table, the match and its result.
use super::{back, buttons, confirm, cue, play_sound, step, Play};
use crate::front::arg;
use crate::net::{packed, Net, Room};
use crate::party::{Asked, Mode, Setup, Table, DECIDED};
use crate::rules::fight::melee::{Melee, SEATS};
use crate::rules::fight::{Buttons, Fight, Phase};
use crate::rules::{self as vf4, pause};
use anyhow::{Context, Result};
use kumite_sdk::ui::Painter;
use kumite_sdk::{Input, Key};

/// Frames after a match's end before it is told: past what a rollback can still change.
const SETTLED: u32 = 20;
/// Frames a guest waits for the host's word after a match broke off.
const LOST: u32 = 300;

enum Online {
    Two(Net<Fight>),
    Four(Net<Melee>),
}

pub(super) struct Party {
    setup: Setup,
    /// This computer's own table; online the room has it.
    table: Option<Table>,
    room: Option<Room>,
    /// This computer's matches so far, and the one loaded or loading.
    matches: u32,
    running: Option<u32>,
    begun: bool,
    net: Option<Online>,
    /// Frames since everyone decided, since the match's end.
    decided: u32,
    over: u32,
    /// The result's chosen row.
    row: usize,
    frame: u32,
}

fn random() -> u32 {
    (kumite_sdk::random() >> 32) as u32
}

impl Party {
    fn table(&self) -> Option<&Table> {
        self.room.as_ref().map_or(self.table.as_ref(), |r| r.table.as_ref())
    }

    fn matches(&self) -> u32 {
        self.room.as_ref().map_or(self.matches, Room::matches)
    }

    /// This computer decides what is played.
    fn host(&self) -> bool {
        self.room.as_ref().is_none_or(Room::host)
    }

    fn play(&mut self, seed: Option<u32>) {
        if let Some(room) = &mut self.room {
            room.play(seed);
        } else if let Some(t) = &mut self.table {
            if seed.is_some() {
                t.playing = seed;
                self.matches += 1;
            } else {
                t.again();
            }
        }
    }

    pub(super) fn names(&self) -> [String; SEATS] {
        std::array::from_fn(|i| self.table().filter(|t| i < t.seats.len()).map(|t| t.name(i)).unwrap_or_default())
    }

    fn finished(&self) -> bool {
        self.over > if self.room.is_some() { SETTLED } else { 0 }
    }
}

impl Play {
    pub(super) fn open_party(&mut self) {
        let saved = crate::save::Saved::load();
        let set = |name: &str, saved: &str, other: &str| arg(&self.args, name).unwrap_or_else(|| if saved.is_empty() { other.into() } else { saved.into() });
        let server = kumite_sdk::preferences().server;
        let server = if server.is_empty() { kumite_net::online::DEFAULT_SIGNAL } else { &server };
        let setup = Setup::new(&set("--name", &saved.online_name, ""), &set("--signal", &saved.online_server, server), random);
        let party = Party { setup, table: None, room: None, matches: 0, running: None, begun: false, net: None, decided: 0, over: 0, row: 0, frame: 0 };
        self.party = Some(Box::new(party));
    }

    /// `--online host|join --room CODE [--mode duel|teams|free]`: into the room at once.
    pub(super) fn open_online(&mut self) -> Result<()> {
        let Some(how) = arg(&self.args, "--online") else { return Ok(()) };
        self.open_party();
        let Some(mut party) = self.party.take() else { return Ok(()) };
        party.setup.play = if how == "host" { crate::party::Play::Host } else { crate::party::Play::Join };
        party.setup.room = arg(&self.args, "--room").context("--online needs --room CODE")?.to_uppercase();
        party.setup.mode = match arg(&self.args, "--mode").as_deref() {
            Some("teams") => Mode::Teams,
            Some("free") => Mode::Free,
            _ => Mode::Duel,
        };
        self.meet(&mut party)?;
        self.party = Some(party);
        Ok(())
    }

    /// The setup's Start: to the table here, or into the room.
    fn meet(&mut self, party: &mut Party) -> Result<()> {
        use crate::party::Play as How;
        let s = &party.setup;
        let table = (s.play != How::Join).then(|| Table::new(s.mode, s.level, random));
        if s.play == How::Here {
            party.table = table;
            if let Some(t) = &mut party.table {
                t.sit(1, "1P");
            }
            kumite_sdk::share_keyboard(true);
            return Ok(());
        }
        let mut saved = crate::save::Saved::load();
        if (&saved.online_name, &saved.online_server) != (&s.name, &s.server) {
            (saved.online_name, saved.online_server) = (s.name.clone(), s.server.clone());
            saved.save();
        }
        let mut link = kumite_net::online::room_link(&s.server, &s.room, &s.name, 1, s.play == How::Host);
        // (fights stay alike only on the same disc's files and the same rules)
        link.assets = vf4::manifest(&self.root)?["fingerprint"].as_str().unwrap_or_default().to_owned();
        link.build = concat!("vf4 ", env!("CARGO_PKG_VERSION")).into();
        party.room = Some(Room::new(link, table));
        Ok(())
    }

    /// The match is over with, the menus' music goes on.
    fn drop_match(&mut self, party: &mut Party) {
        (self.loading, self.scene, self.four, self.pause) = (None, None, None, Default::default());
        (party.running, party.begun, party.net, party.over, party.row) = (None, false, None, 0, 0);
        self.open_menu();
        kumite_sdk::share_keyboard(party.room.is_none());
    }

    pub(super) fn party_tick(&mut self, input: &Input) -> Result<()> {
        let Some(mut party) = self.party.take() else { return Ok(()) };
        if self.party_frame(&mut party, input)? {
            self.party = Some(party);
        } else {
            kumite_sdk::typing(false);
            if party.running.is_some() {
                self.drop_match(&mut party);
            }
            kumite_sdk::share_keyboard(false);
        }
        Ok(())
    }

    /// False: back to the main menu.
    fn party_frame(&mut self, party: &mut Party, input: &Input) -> Result<bool> {
        party.frame = party.frame.wrapping_add(1);
        if let Some(Err(why)) = party.room.as_mut().map(Room::poll) {
            self.leave_room(party, why);
        }
        let mut pads = input.pads;
        let playing = party.table().is_some_and(|t| t.playing.is_some());
        if !playing {
            self.block(&mut pads, true);
            if party.running.is_some() {
                self.drop_match(party);
            }
            if party.table().is_some() || party.room.is_some() {
                self.table_keys(party, input);
                return Ok(true);
            }
            return self.setup_keys(party, input);
        }
        if party.running != Some(party.matches()) {
            let args = party.table().map(Table::args).unwrap_or_default();
            if party.running.is_some() {
                self.drop_match(party);
            }
            party.running = Some(party.matches());
            self.start_fight(args);
        } else if self.loading.is_none() {
            return self.party_match(party, input, pads);
        }
        Ok(true)
    }

    fn leave_room(&mut self, party: &mut Party, why: String) {
        party.room = None;
        if party.running.is_some() {
            self.drop_match(party);
        }
        party.setup.note = why;
        kumite_sdk::share_keyboard(false);
    }

    fn setup_keys(&mut self, party: &mut Party, input: &Input) -> Result<bool> {
        input.text.chars().for_each(|c| party.setup.typed(c));
        for &(_, key) in &input.keys {
            let sound = if step(key).1 != 0 { "move" } else { "confirm" };
            match party.setup.key(key) {
                Asked::Nothing => cue(self.menu.menu_sound(sound)),
                Asked::Leave => {
                    cue(self.menu.menu_sound("submenu"));
                    return Ok(false);
                }
                Asked::Start => {
                    cue(self.menu.menu_sound("confirm"));
                    self.meet(party)?;
                    break;
                }
            }
        }
        kumite_sdk::typing(party.setup.edit.is_some());
        Ok(true)
    }

    fn table_keys(&mut self, party: &mut Party, input: &Input) {
        for &(side, key) in &input.keys {
            let owner = u64::from(side) + 1;
            if let Some(room) = &mut party.room {
                if key == Key::Back {
                    self.leave_room(party, String::new());
                    return;
                }
                room.key(key);
            } else if let Some(t) = &mut party.table {
                match (t.seat_of(owner), key) {
                    // (the first player's: back to the setup)
                    (Some(_), Key::Back) if side == 0 => {
                        party.table = None;
                        kumite_sdk::share_keyboard(false);
                        return;
                    }
                    (Some(_), Key::Back) => t.leave(owner),
                    (Some(_), key) => {
                        t.key(owner, key);
                    }
                    (None, Key::Start | Key::Button(_)) => {
                        t.sit(owner, &format!("{owner}P"));
                    }
                    _ => {}
                }
            }
            cue(self.menu.menu_sound(if step(key) == (0, 0) { "selector_confirm" } else { "selector_move" }));
        }
        let least = if party.room.is_some() { 2 } else { 1 };
        party.decided = if party.table().is_some_and(|t| t.decided(least)) { party.decided + 1 } else { 0 };
        if party.decided == DECIDED && party.host() {
            party.decided = 0;
            party.play(Some(random() >> 1));
        }
    }

    fn party_match(&mut self, party: &mut Party, input: &Input, mut pads: [u16; 4]) -> Result<bool> {
        if !party.begun {
            party.begun = true;
            kumite_sdk::share_keyboard(party.room.is_none());
            if let Some(room) = &mut party.room {
                party.net = Some(if self.four.is_some() { Online::Four(room.session()?) } else { Online::Two(room.session()?) });
            }
        }
        let entering = self.scene.as_ref().is_some_and(|s| s.fight.entrance.is_some()) || self.four.as_ref().is_some_and(|f| f.melee.intro.is_some());
        let mut start = false;
        for &(_, key) in &input.keys {
            if party.finished() {
                if !party.host() {
                    if key == Key::Back {
                        return Ok(false);
                    }
                } else if step(key).1 != 0 {
                    party.row = (party.row as i32 + step(key).1).clamp(0, 2) as usize;
                } else if confirm(key) {
                    match party.row {
                        0 => party.play(Some(random() >> 1)),
                        1 => party.play(None),
                        _ => return Ok(false),
                    }
                    return Ok(true);
                }
            } else if self.pause.active() {
                let input = match key {
                    Key::Start => pause::Input::Start,
                    _ if back(key) => pause::Input::Back,
                    _ if confirm(key) => pause::Input::Confirm,
                    Key::Up | Key::Down => pause::Input::Vertical(step(key).1),
                    _ => continue,
                };
                match self.pause.input(input) {
                    Some(pause::Destination::CharacterSelect) => {
                        party.play(None);
                        return Ok(true);
                    }
                    Some(pause::Destination::MainMenu) => return Ok(false),
                    None => {}
                }
            } else if key == Key::Start && entering {
                start = true;
            } else if matches!(key, Key::Start | Key::Back) {
                self.pause.open(party.host());
            }
        }
        if input.blurred && party.room.is_none() && !party.finished() {
            self.pause.open(true);
        }
        let choosing = self.pause.active() || party.finished();
        self.block(&mut pads, choosing);
        if choosing {
            pads = [0; 4];
        }
        let Some(table) = party.table().cloned() else { return Ok(true) };
        let humans: Vec<usize> = (0..table.seats.len()).filter(|&i| table.seats[i].owner.is_some()).collect();
        let Some(online) = &mut party.net else {
            // (at this computer a pause stops the match)
            if let Some(four) = self.four.as_mut().filter(|_| !choosing) {
                if start {
                    four.melee.skip();
                }
                four.step(std::array::from_fn(|i| table.seats[i].owner.and_then(|o| pads.get(o as usize - 1)).map_or_else(Buttons::default, |&p| buttons(p))));
                four.sounds.iter().for_each(play_sound);
                party.over += u32::from(four.melee.phase == Phase::Over);
            }
            return Ok(true);
        };
        let loading = party.room.as_ref().is_some_and(|r| !r.all_loaded());
        let pad = packed(buttons(pads[0]), start);
        let (over, gone, why) = match online {
            Online::Four(net) => {
                let Some(four) = &mut self.four else { return Ok(true) };
                net.0.peers_loading = loading;
                let asked = net.0.tick(&[pad]);
                if asked.is_empty() {
                    (None, net.0.gone, &net.0.status)
                } else {
                    four.advance(|party, melee| {
                        net.run(melee, asked, Melee::hash, &mut |melee, pads, start| {
                            if melee.phase != Phase::Over {
                                if start {
                                    melee.skip();
                                }
                                let mut all = [Buttons::default(); SEATS];
                                humans.iter().zip(pads).for_each(|(&seat, &pad)| all[seat] = pad);
                                melee.step(party, all);
                            }
                        });
                    });
                    four.sounds.iter().for_each(play_sound);
                    (Some(four.melee.phase == Phase::Over), None, &net.0.status)
                }
            }
            Online::Two(net) => {
                let Some(scene) = &mut self.scene else { return Ok(true) };
                net.0.peers_loading = loading;
                let asked = net.0.tick(&[pad]);
                if asked.is_empty() {
                    (None, net.0.gone, &net.0.status)
                } else {
                    scene.advance([Buttons::default(); 2], |setup, fight, _| {
                        net.run(fight, asked, Fight::hash, &mut |fight, pads, start| {
                            if fight.phase != Phase::Over {
                                if let Some(e) = fight.entrance.as_mut().filter(|_| start) {
                                    e.skip();
                                }
                                fight.step(setup, [pads[0], pads[1]]);
                            }
                        });
                    });
                    scene.sounds.iter().for_each(play_sound);
                    (Some(scene.fight.phase == Phase::Over), None, &net.0.status)
                }
            }
        };
        match over {
            Some(true) => party.over += 1,
            Some(false) => party.over = 0,
            None => {}
        }
        if gone.is_some_and(|n| n > LOST) {
            let why = why.clone();
            if party.host() {
                party.play(None);
            } else {
                self.leave_room(party, why);
            }
        }
        Ok(true)
    }

    pub(super) fn draw_party(&mut self, p: &Painter) {
        let Some(party) = &self.party else {
            self.menu.draw_pause(p, self.pause);
            return;
        };
        let Some(table) = party.table() else {
            let waiting = party.room.as_ref().map(|r| r.meeting());
            return self.menu.draw_party_setup(p, &party.setup, waiting, party.frame);
        };
        if table.playing.is_none() {
            let me = party.room.as_ref().map(|r| (r.me(), party.setup.room.as_str()));
            return self.menu.draw_table(p, table, me, party.frame);
        }
        let winner = match (&self.scene, &self.four) {
            (Some(s), _) => s.fight.winner,
            (_, Some(f)) => f.melee.winner,
            _ => return,
        };
        if let Some(net) = &party.net {
            let status = match net {
                Online::Two(net) => &net.0.status,
                Online::Four(net) => &net.0.status,
            };
            let names = (table.mode == Mode::Duel).then(|| [table.name(0), table.name(1)]);
            self.menu.draw_online(p, status, names);
        }
        if party.finished() {
            self.menu.draw_party_result(p, &table.result(winner), party.host().then_some(party.row));
        } else {
            self.menu.draw_pause(p, self.pause);
        }
    }
}
