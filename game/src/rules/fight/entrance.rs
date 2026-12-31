//! What Evolution shows before a fight: a flight over the arena (`game_stage_disp` 0x22c110), then the fighters'
//! entrances one after the other, each alone in the picture (`game_appose_disp` 0x22bc00).
use super::*;

/// The flight's frames (s_ctrl_timer in game_stage_init 0x22c3c0) and those of the white that ends it.
const FLIGHT: i32 = 240;
const WHITE: i32 = 16;
/// screen_unmask_start 0x1eb570: the picture comes out of black.
const BLACK: i32 = 24;

/// The entrances that do not go with every opponent (0x4a7fc0): character, entrance, the opponents' bits, flags.
const CLASHES: [(usize, usize, u32, u8); 11] =
    [(1, 2, 0x40, 5), (2, 0, 0x342e, 4), (2, 1, 0, 2), (3, 2, 8, 4), (5, 0, 4, 4), (5, 2, 0xffff_27ff, 4), (6, 2, 2, 4), (8, 0, 0xcbdd, 4), (8, 2, 0x3463, 4), (9, 0, 0, 2), (9, 1, 0, 2)];
/// Its opponent's entrance has to follow.
const FIRST: u8 = 1;
/// It answers the opponent's entrance.
const ANSWER: u8 = 2;
/// The next entrance to try by the ones already refused, one of two (0x4a83f0).
const OTHERS: [[usize; 2]; 8] = [[0, 0], [1, 2], [1, 0], [2, 2], [0, 1], [1, 1], [0, 0], [1, 1]];

#[derive(Clone, Debug)]
pub struct Entrance {
    /// The camera over the arena, until its flight ends.
    flight: Option<usize>,
    who: [bool; 2],
    /// Each fighter's entrance when no button chooses it.
    picks: [usize; 2],
    /// Who enters with which of the three entrances, the next one last; chosen when the flight is over.
    order: Vec<(usize, usize)>,
    /// Frames of this flight or entrance.
    t: i32,
    skipped: bool,
    /// The first entrance comes out of the flight's white.
    white: bool,
}

impl Entrance {
    /// The camera flying over the arena and its frame.
    pub fn flight(&self) -> Option<(usize, f32)> {
        self.flight.map(|n| (n, self.t as f32))
    }

    /// The fighter entering and the entrance.
    pub fn entering(&self) -> Option<(usize, usize)> {
        self.order.last().copied().filter(|_| self.flight.is_none())
    }

    /// The start button (check_skip_button 0x23e0e0) ends the flight, and with it the entrances.
    pub fn skip(&mut self) {
        if self.flight.is_some() {
            self.t = self.t.max(FLIGHT);
        }
        self.skipped = true;
    }

    /// How far the picture is covered by black and by white, 0..1.
    pub fn cover(&self) -> (f32, f32) {
        if self.flight.is_some() {
            ((1.0 - self.t as f32 / BLACK as f32).max(0.0), ((self.t - FLIGHT) as f32 / WHITE as f32).clamp(0.0, 1.0))
        } else {
            (0.0, if self.white { (1.0 - self.t as f32 / WHITE as f32).max(0.0) } else { 0.0 })
        }
    }
}

impl Fight {
    /// Begin with the flight and the entrances of `who` (in Arcade the winner of the last fight does not enter
    /// again). Without the pack's data for them the round begins at once.
    pub fn enter(&mut self, s: &Setup, who: [bool; 2], seed: u32) {
        self.enter_after(s, who, seed, true);
    }

    /// `flight`: over the arena first.
    pub(super) fn enter_after(&mut self, s: &Setup, who: [bool; 2], seed: u32, flight: bool) {
        self.seed = seed;
        let picks = [0, 1].map(|_| (self.rand() * 3.0) as usize % 3);
        let flight = s.stage.flights.get((self.rand() * 4.0) as usize % 4).copied().filter(|&n| flight && s.cameras.has_flight(n));
        self.entrance = Some(Entrance { flight, who, picks, order: Vec::new(), t: 0, skipped: false, white: flight.is_some() });
        if flight.is_none() {
            self.choose_entrances(s, [Buttons::default(); 2]);
        }
    }

    /// rob_appear_pose_init 0x2c5b70: a held G, P or K chooses the fighter's entrance.
    fn choose_entrances(&mut self, s: &Setup, pads: [Buttons; 2]) {
        let Some(Entrance { who, mut picks, .. }) = self.entrance else { return };
        for (pick, pad) in picks.iter_mut().zip(pads) {
            *pick = [pad.g, pad.p, pad.k].iter().position(|held| *held).unwrap_or(*pick);
        }
        let mut tried = [0; 2];
        // game_champion's entrance is first (rob_pose_check_double 0x2c4cf0)
        let mut order = [0, 1];
        if who == [true; 2] {
            for i in 0..2 {
                self.fit_entrance(s, i, 0, &mut picks, &mut tried);
            }
            let flags = [0, 1].map(|i| clash(s, i, picks[i]).map_or(0, |c| c.1));
            if flags[0] & FIRST != 0 {
                if flags[1] & FIRST != 0 {
                    self.fit_entrance(s, 1, FIRST, &mut picks, &mut tried);
                }
            } else if flags[1] & FIRST != 0 {
                order = [1, 0];
            } else if flags[0] & ANSWER != 0 {
                if flags[1] & ANSWER != 0 {
                    self.fit_entrance(s, 0, ANSWER, &mut picks, &mut tried);
                } else {
                    order = [1, 0];
                }
            }
        } else if let Some(i) = who.iter().position(|w| *w) {
            self.fit_entrance(s, i, ANSWER, &mut picks, &mut tried);
        }
        let known = |i: usize| s.cameras.intros.get(s.fighters[i].char_id).and_then(|p| p.get(picks[i])).is_some_and(|p| s.name_of(i, p.motion).is_some_and(|n| s.motion(i, n).is_some()));
        let order: Vec<_> = order.into_iter().rev().filter(|&i| who[i] && known(i)).map(|i| (i, picks[i])).collect();
        if order.is_empty() {
            self.entrance = None;
        } else if let Some(e) = &mut self.entrance {
            e.order = order;
        }
        self.begin_entrance(s);
    }

    /// rob_pose_check_double_sub 0x2c4b10: change fighter `i`'s entrance while it does not go with the opponent or
    /// has one of the flags `refused`.
    fn fit_entrance(&mut self, s: &Setup, i: usize, refused: u8, picks: &mut [usize; 2], tried: &mut [usize; 2]) {
        let opponent = 1_u32 << s.fighters[1 - i].char_id;
        while tried[i] != 7
            && let Some((opponents, flags)) = clash(s, i, picks[i])
        {
            tried[i] |= 1 << picks[i];
            if opponents & opponent == 0 && flags & refused == 0 {
                break;
            }
            picks[i] = OTHERS[tried[i]][usize::from(self.rand() >= 0.5)];
        }
    }

    /// Put the entering fighter in place (rob_ap_normal_func_init 0x2c5760).
    fn begin_entrance(&mut self, s: &Setup) {
        let Some((i, pick)) = self.entrance.as_ref().and_then(Entrance::entering) else { return };
        let character = s.fighters[i].char_id;
        let Some(name) = s.cameras.intros.get(character).and_then(|p| p.get(pick)).and_then(|p| s.name_of(i, p.motion)).map(str::to_string) else { return };
        self.f[i].stance = (i == 1) != s.cameras.intro_turned(character, pick);
        self.play(s, i, &name, false, End::None, Some(State::Win));
        self.build(s, i);
    }

    pub(super) fn entrance_step(&mut self, s: &Setup, pads: [Buttons; 2]) {
        self.contact_pose = [None, None];
        self.contacts.clear();
        self.frame += 1;
        let entering = self.entrance.as_ref().and_then(Entrance::entering);
        if let Some((i, _)) = entering {
            self.tick(s, i, None);
            self.build(s, i);
            self.step_secondary(s, 2);
        }
        let Some(e) = &mut self.entrance else { return };
        e.t += 1;
        let over = match entering {
            Some((i, _)) => e.skipped || self.f[i].mot.f >= self.f[i].mot.len as f32,
            None => e.t >= FLIGHT + WHITE,
        };
        if !over {
            return;
        }
        e.flight = None;
        e.t = 0;
        if e.skipped {
            self.entrance = None;
        } else if entering.is_none() {
            self.choose_entrances(s, pads);
        } else {
            e.order.pop();
            e.white = false;
            if e.order.is_empty() {
                self.entrance = None;
            } else {
                self.begin_entrance(s);
            }
        }
        if self.entrance.is_none() {
            self.reset_round(s);
        }
    }
}

/// The opponents and flags of fighter `i`'s entrance `pick`.
fn clash(s: &Setup, i: usize, pick: usize) -> Option<(u32, u8)> {
    CLASHES.iter().find(|c| (c.0, c.1) == (s.fighters[i].char_id, pick)).map(|c| (c.2, c.3))
}
