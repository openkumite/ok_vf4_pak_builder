//! Four fighters at once, each for itself or two against two: OpenKumite's own mode, the original fights are of two.
//!
//! Every fighter faces one enemy, its target, and the original's rules for two decide what happens between them. Two
//! that face each other share one `Fight`. Whoever faces somebody busy with another gets a `Fight` of its own with that
//! fighter as it stands, and only its hit goes over to the real one, which then turns on it.

use super::*;
use crate::rules::cpu::Cpu;
use crate::rules::sound::Contact;

pub const SEATS: usize = 4;
const ROUND_SECONDS: i32 = 60;
/// Another enemy must be this much nearer to become the target.
const NEARER: f32 = 0.75;
/// Two standing fighters who do not face each other keep this far apart.
const ROOM: f32 = 0.7;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Rule {
    Free,
    /// Seats 0 and 1 against 2 and 3.
    Teams,
}

impl Rule {
    pub fn team(self, seat: usize) -> usize {
        match self {
            Self::Free => seat,
            Self::Teams => seat / 2,
        }
    }
}

/// The setup of every two of four fighters.
pub struct Party(Vec<Setup>);

impl Party {
    /// `first`: seats 0 and 1; the others with their scripts.
    pub fn new(first: Setup, others: [Data; 2], scripts: [Script; 2]) -> Self {
        let [a, b] = first.fighters.clone();
        let [sa, sb] = first.scripts.clone();
        let ([c, d], [sc, sd]) = (others.map(Arc::new), scripts.map(Arc::new));
        let (data, scripts) = ([a, b, c, d], [sa, sb, sc, sd]);
        let pair = |i: usize, t: usize| Setup { fighters: [i, t].map(|k| data[k].clone()), scripts: [i, t].map(|k| scripts[k].clone()), ..first.clone() };
        Self((0..SEATS * SEATS).map(|k| pair(k / SEATS, k % SEATS)).collect())
    }

    pub fn pair(&self, i: usize, t: usize) -> &Setup {
        &self.0[i * SEATS + t]
    }

    pub fn data(&self, i: usize) -> &Data {
        &self.pair(i, i).fighters[0]
    }

    pub fn stage(&self) -> &Stage {
        &self.0[0].stage
    }
}

/// What a `Fight` keeps from frame to frame about its two together, as one of them sees it.
#[derive(Clone, Copy, Debug)]
struct Link {
    hs: i32,
    dir_push: Vec3,
    dist: f32,
}

/// The match: everything that changes, `Clone` (a rollback's snapshot).
#[derive(Clone, Debug)]
pub struct Melee {
    pub rule: Rule,
    pub f: [Fighter; SEATS],
    pub target: [usize; SEATS],
    link: [Link; SEATS],
    contact_pose: [Option<Box<Fighter>>; SEATS],
    pub cpu: [Option<Cpu>; SEATS],
    /// Rounds won by each team.
    pub wins: [u32; SEATS],
    pub phase: Phase,
    pub pt: i32,
    pub time: i32,
    pub round: u32,
    /// The team that won the round, and how (`Fight::judge`'s numbers).
    pub winner: Option<usize>,
    pub verdict: usize,
    pub frame: u64,
    seed: u32,
    /// The screen's right.
    pub dir: Vec3,
    /// This step's contacts with the seats of their two.
    pub contacts: Vec<([usize; 2], Contact)>,
    broken: [bool; 24],
    pub intro: Option<Intro>,
}

/// The four enter as in fights of two: after the flight over the arena seats 0 and 1, then 2 and 3.
#[derive(Clone, Debug)]
pub struct Intro {
    /// The first of the two seats.
    pub seat: usize,
    pub fight: Box<Fight>,
    skipped: bool,
}

impl Melee {
    pub fn new(s: &Party, rule: Rule, cpu: [Option<Cpu>; SEATS], seed: u32) -> Self {
        let link = Link { hs: 0, dir_push: Vec3::Z, dist: START_GAP };
        let mut m = Self {
            rule,
            f: std::array::from_fn(Fighter::new),
            target: [2, 3, 0, 1],
            link: [link; SEATS],
            contact_pose: Default::default(),
            cpu,
            wins: [0; SEATS],
            phase: Phase::Ready,
            pt: 0,
            time: 0,
            round: 1,
            winner: None,
            verdict: 0,
            frame: 0,
            seed,
            dir: Vec3::X,
            contacts: Vec::new(),
            broken: [false; 24],
            intro: None,
        };
        m.reset_round(s);
        m
    }

    /// Begin with the flight and everybody's entrance (`Fight::enter`).
    pub fn enter(&mut self, s: &Party, seed: u32) {
        self.enter_pair(s, 0, seed);
    }

    fn enter_pair(&mut self, s: &Party, seat: usize, seed: u32) {
        let pair = s.pair(seat, seat + 1);
        let mut fight = Box::new(Fight::new(pair));
        fight.enter_after(pair, [true; 2], seed, seat == 0);
        self.intro = fight.entrance.is_some().then_some(Intro { seat, fight, skipped: false });
    }

    /// The start button ends the entrances.
    pub fn skip(&mut self) {
        if let Some(intro) = &mut self.intro {
            intro.skipped = true;
            if let Some(e) = &mut intro.fight.entrance {
                e.skip();
            }
        }
    }

    /// The seat entering, alone in the picture.
    pub fn entering(&self) -> Option<usize> {
        let intro = self.intro.as_ref()?;
        Some(intro.seat + intro.fight.entrance.as_ref()?.entering()?.0)
    }

    fn intro_step(&mut self, s: &Party, mut intro: Intro, pads: [Buttons; SEATS]) {
        let seat = intro.seat;
        intro.fight.step(s.pair(seat, seat + 1), [pads[seat], pads[seat + 1]]);
        self.frame += 1;
        if intro.fight.entrance.is_some() {
            self.f[seat..seat + 2].clone_from_slice(&intro.fight.f);
            self.intro = Some(intro);
            return;
        }
        if seat == 0 && !intro.skipped {
            self.enter_pair(s, 2, intro.fight.seed);
        }
        if self.intro.is_none() {
            self.reset_round(s);
        }
    }

    fn reset_round(&mut self, s: &Party) {
        self.target = [2, 3, 0, 1];
        self.dir = Vec3::X;
        self.contact_pose = Default::default();
        self.broken = [false; 24];
        // (each two that begin face to face as far apart as two alone)
        for i in 0..2 {
            let mut pair = Fight::new(s.pair(i, i + 2));
            for (k, mut f) in std::mem::replace(&mut pair.f, [Fighter::new(0), Fighter::new(1)]).into_iter().enumerate() {
                let seat = i + 2 * k;
                f.pos.z = if i == 0 { 1.1 } else { -1.1 };
                (f.side, f.wins, f.drinks) = (seat, self.wins[self.rule.team(seat)], self.f[seat].drinks);
                self.f[seat] = f;
            }
        }
        for i in 0..SEATS {
            self.face(i, self.target[i]);
        }
        (self.phase, self.pt, self.time, self.winner) = (Phase::Ready, 0, ROUND_SECONDS * FPS, None);
    }

    /// Whether fighter `i` can still fight in this round.
    pub fn alive(&self, i: usize) -> bool {
        self.f[i].hp > 0 && !self.f[i].out
    }

    pub fn fence_broken(&self, position: Vec3) -> bool {
        self.broken[fence_segment(position)]
    }

    fn enemies(&self, i: usize, t: usize) -> bool {
        self.rule.team(i) != self.rule.team(t)
    }

    fn mutual(&self, i: usize) -> bool {
        self.target[self.target[i]] == i
    }

    fn gap(&self, i: usize, t: usize) -> Vec3 {
        (self.f[i].pos - self.f[t].pos) * Vec3::new(1.0, 0.0, 1.0)
    }

    fn face(&mut self, i: usize, t: usize) {
        self.target[i] = t;
        let d = self.gap(i, t);
        self.link[i] = Link { hs: 0, dir_push: d.normalize_or(Vec3::Z), dist: d.length() };
    }

    /// Its motion is another fighter's: a throw's victim plays the thrower's.
    fn borrowed(&self, s: &Party, i: usize) -> bool {
        let name = &self.f[i].mot.name;
        s.data(i).bank.get(name).or_else(|| s.pair(i, i).common.bank.get(name)).is_none()
    }

    /// In a throw, which nobody else can reach into.
    fn held(&self, s: &Party, i: usize) -> bool {
        let thrown = |k: usize| self.f[k].state == State::Thrown || self.borrowed(s, k);
        let t = self.target[i];
        // (one knocked out keeps the throw's last pose: it is over for the thrower)
        thrown(i) || self.mutual(i) && thrown(t) && (self.alive(t) || self.f[i].state == State::Throw)
    }

    /// The nearest enemy left, the present one while no other is clearly nearer.
    fn nearest(&self, i: usize) -> usize {
        let now = self.target[i];
        let far = |t: usize| self.gap(i, t).length() * if t == now { NEARER } else { 1.0 };
        (0..SEATS).filter(|&t| self.enemies(i, t) && self.alive(t)).min_by(|&a, &b| far(a).total_cmp(&far(b))).unwrap_or(now)
    }

    /// The `Fight` of seats `i` and `t` as they stand.
    fn fight(&self, i: usize, t: usize, role: Role) -> Fight {
        let link = self.link[i];
        Fight {
            f: [self.f[i].clone(), self.f[t].clone()],
            foreign_head: None,
            contact_pose: [self.contact_pose[i].clone(), self.contact_pose[t].clone()],
            phase: self.phase,
            pt: self.pt,
            time: self.time,
            round_time: ROUND_SECONDS * FPS,
            round: self.round,
            winner: None,
            entrance: None,
            frame: self.frame,
            training: false,
            hs: link.hs,
            seed: self.seed ^ i as u32,
            dir: self.dir,
            dir_push: link.dir_push,
            dist: link.dist,
            log: Vec::new(),
            contacts: Vec::new(),
            broken: self.broken,
            role,
        }
    }

    /// Fighter `i` (the first) and its target, to look at.
    pub fn view(&self, i: usize) -> Fight {
        self.fight(i, self.target[i], Role::Pair)
    }

    /// One 60 Hz step.
    pub fn step(&mut self, s: &Party, mut pads: [Buttons; SEATS]) {
        self.contacts.clear();
        if let Some(intro) = self.intro.take() {
            self.intro_step(s, intro, pads);
            return;
        }
        for i in 0..SEATS {
            // (a choice waits until the fighter is free to turn)
            if self.phase == Phase::Fight && self.f[i].state.free() && self.alive(i) && !self.held(s, i) {
                let t = self.nearest(i);
                if t != self.target[i] {
                    self.face(i, t);
                }
            }
        }
        for i in 0..SEATS {
            if let Some(mut cpu) = self.cpu[i].take() {
                let fight = self.view(i);
                // (one that struck on at a fallen enemy would never be free to turn to the next)
                pads[i] = if self.alive(i) && (self.alive(self.target[i]) || self.f[i].state == State::Down) {
                    Buttons::of_cpu(cpu.pad(&fight.seen(s.pair(i, self.target[i]), 0)), fight.toward_right(0))
                } else {
                    Buttons::default()
                };
                self.cpu[i] = Some(cpu);
            }
        }
        // everybody's step from the same frame
        let mut played = Vec::new();
        for i in 0..SEATS {
            let t = self.target[i];
            let role = if self.mutual(i) { Role::Pair } else { Role::Lens };
            if role == Role::Pair && t < i {
                continue;
            }
            let mut fight = self.fight(i, t, role);
            if role == Role::Lens && (self.held(s, t) || !self.alive(t)) {
                // (`out`: neither struck nor pushed)
                fight.f[1].out = true;
            }
            fight.step_driver(s.pair(i, t), [pads[i], pads[t]], false);
            played.push(([i, t], role, fight));
        }
        self.frame += 1;
        let hp = self.f.each_ref().map(|f| f.hp);
        let mut struck = [false; SEATS];
        let mut blows = Vec::new();
        for ([i, t], role, mut fight) in played {
            for (all, new) in self.broken.iter_mut().zip(fight.broken) {
                *all |= new;
            }
            let hurt = [0, 1].map(|k| fight.contacts.iter().any(|c| c.actor != k) || fight.f[k].state == State::Thrown);
            self.contacts.extend(fight.contacts.drain(..).map(|c| ([i, t], c)));
            let [a, b] = fight.f;
            let [pose_a, pose_b] = fight.contact_pose;
            let link = Link { hs: fight.hs, dir_push: fight.dir_push, dist: fight.dist };
            (self.link[i], self.contact_pose[i]) = (link, pose_a);
            let back = Link { dir_push: -link.dir_push, ..link };
            if role == Role::Pair {
                (struck[i], struck[t]) = (hurt[0] || b.state == State::Thrown, hurt[1] || a.state == State::Thrown);
                (self.link[t], self.contact_pose[t]) = (back, pose_b);
                self.f[t] = b;
            } else if !b.out && (hurt[1] || b.caught.is_some() || b.deflected.is_some()) {
                // (`out`, one in a throw is only looked at: its copy must not come back)
                blows.push(([i, t], b, pose_b, back));
            }
            self.f[i] = a;
        }
        for ([i, t], b, pose, back) in blows {
            if struck[t] {
                // shortcut: of two blows in one frame the second only hurts, and never knocks out; give it its own
                // reaction when players notice
                let damage = hp[t] - b.hp;
                self.f[t].hp = (self.f[t].hp - damage.max(0)).max(self.f[t].hp.min(1));
                continue;
            }
            struck[t] = true;
            (self.f[t], self.contact_pose[t], self.target[t], self.link[t]) = (b, pose, i, back);
        }
        self.keep_apart(s);
        self.turn_screen();
        self.judge(s);
    }

    /// Two who do not face each other do not stand in one place either.
    fn keep_apart(&mut self, s: &Party) {
        for i in 0..SEATS {
            for t in i + 1..SEATS {
                let stands = |k: usize| self.alive(k) && !self.f[k].air && !self.held(s, k) && !matches!(self.f[k].state, State::Falling | State::Landed | State::Down | State::Rising);
                let d = self.gap(i, t);
                if self.target[i] == t || self.target[t] == i || !stands(i) || !stands(t) || d.length() >= ROOM {
                    continue;
                }
                let push = d.normalize_or(Vec3::Z) * (ROOM - d.length()) * 0.25;
                for (k, push) in [(i, push), (t, -push)] {
                    let f = &mut self.f[k];
                    f.pos += push;
                    for centre in &mut f.cur {
                        *centre += push;
                    }
                }
            }
        }
    }

    /// The screen's right eases to the line those left stand along.
    fn turn_screen(&mut self) {
        let left: Vec<Vec3> = (0..SEATS).filter(|&i| self.alive(i)).map(|i| self.f[i].pos).collect();
        let mid = left.iter().sum::<Vec3>() / left.len().max(1) as f32;
        let (mut across, mut both) = (0.0, 0.0);
        for d in left.iter().map(|p| *p - mid) {
            across += d.x * d.x - d.z * d.z;
            both += 2.0 * d.x * d.z;
        }
        // (four in a square have no such line)
        let clear = sqrtf(across * across + both * both) / left.iter().map(|p| (*p - mid).length_squared()).sum::<f32>().max(1e-3);
        let angle = atan2f(both, across) / 2.0;
        let axis = Vec3::new(cosf(angle), 0.0, sinf(angle));
        let axis = if axis.dot(self.dir) < 0.0 { -axis } else { axis };
        self.dir = (self.dir + (axis - self.dir) * 0.04 * clear).normalize_or(self.dir);
    }

    /// The fighters the camera follows: those standing, at a match's end the winners.
    pub fn shown(&self) -> impl Iterator<Item = usize> + '_ {
        let shown = |i: usize| match self.phase {
            Phase::Ko | Phase::Over if self.pt >= 150 || self.phase == Phase::Over => self.winner.is_none_or(|w| self.won(w, i)),
            _ => self.alive(i),
        };
        let any = (0..SEATS).any(shown);
        (0..SEATS).filter(move |&i| !any || shown(i))
    }

    /// The ends of what the camera has to show, left and right.
    pub fn span(&self) -> [Vec3; 2] {
        let seen: Vec<Vec3> = self.shown().map(|i| self.f[i].pos).collect();
        let away = self.dir.cross(Vec3::Y);
        let range = |axis: Vec3| seen.iter().map(|p| p.dot(axis)).fold((f32::MAX, f32::MIN), |(lo, hi), v| (lo.min(v), hi.max(v)));
        let ((x0, x1), (z0, z1)) = (range(self.dir), range(away));
        let mid = self.dir * (x0 + x1) * 0.5 + away * (z0 + z1) * 0.5 + Vec3::Y * self.f[0].pos.y;
        // (one nearer to the camera needs it further back)
        let half = self.dir * ((x1 - x0) * 0.5 + (z1 - z0) * 0.35);
        [mid - half, mid + half]
    }

    /// Whether fighter `i` stands for the winning team `w`.
    fn won(&self, w: usize, i: usize) -> bool {
        self.rule.team(i) == w && self.alive(i)
    }

    fn judge(&mut self, s: &Party) {
        self.pt += 1;
        match self.phase {
            Phase::Ready if self.pt >= READY => (self.phase, self.pt) = (Phase::Fight, 0),
            Phase::Fight => {
                self.time = (self.time - 1).max(0);
                let teams = || (0..SEATS).filter(|&t| (0..SEATS).any(|i| self.rule.team(i) == t));
                let left: Vec<usize> = teams().filter(|&t| (0..SEATS).any(|i| self.rule.team(i) == t && self.alive(i))).collect();
                let health = |t: usize| (0..SEATS).filter(|&i| self.rule.team(i) == t && self.alive(i)).map(|i| self.f[i].hp).sum::<i32>();
                let winner = if left.len() <= 1 {
                    left.first().copied()
                } else if self.time == 0 {
                    let best = left.iter().map(|&t| health(t)).max();
                    let mut best = left.iter().filter(|&&t| Some(health(t)) == best);
                    best.next().filter(|_| best.next().is_none()).copied()
                } else {
                    return;
                };
                let unhurt = winner.is_some_and(|w| (0..SEATS).all(|i| self.rule.team(i) != w || self.f[i].hp == MAX_HP));
                self.verdict = match winner {
                    None => 0,
                    Some(_) if self.time == 0 => 3,
                    Some(_) if unhurt => 2,
                    Some(_) => 1,
                };
                if let Some(w) = winner {
                    self.wins[w] += 1;
                    for i in (0..SEATS).filter(|&i| self.rule.team(i) == w) {
                        self.f[i].wins = self.wins[w];
                    }
                }
                (self.winner, self.phase, self.pt) = (winner, Phase::Ko, 0);
            }
            Phase::Ko => {
                if self.pt == 150 {
                    self.seed = self.seed.wrapping_add(self.frame as u32);
                    for i in 0..SEATS {
                        if self.winner.is_some_and(|w| self.won(w, i)) {
                            let mut fight = self.view(i);
                            fight.win_pose(s.pair(i, self.target[i]), 0);
                            let [f, _] = fight.f;
                            self.f[i] = f;
                        }
                    }
                }
                // (the first of the winners is the one filmed)
                let posed = self.f.iter().find(|f| f.state == State::Win).map(|f| f.mot.f >= f.mot.len as f32);
                if posed.unwrap_or(self.pt >= 330) {
                    if self.wins.iter().any(|&w| w >= WINS) {
                        (self.phase, self.pt) = (Phase::Over, 0);
                    } else {
                        self.round += 1;
                        self.reset_round(s);
                    }
                }
            }
            _ => {}
        }
    }

    /// The state hash of the match, as `Fight::hash`.
    pub fn hash(&self) -> u64 {
        let pairs = [0, 2].map(|i| self.fight(i, i + 1, Role::Pair).hash());
        let targets = self.target.iter().fold(0, |h, &t| h << 2 | t as u64);
        let intro = self.intro.as_ref().map_or(0, |i| i.fight.hash());
        intro ^ pairs[0] ^ pairs[1].rotate_left(23) ^ targets.rotate_left(47) ^ u64::from(self.dir.x.to_bits())
    }
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)] // tests: a failure stops them
    use super::*;
    use std::path::Path;

    fn party() -> Option<Party> {
        party_at("ARE")
    }

    fn party_at(stage: &str) -> Option<Party> {
        let root = std::env::var_os("OK_VF4_ASSETS")?;
        let root = Path::new(&root);
        let (m, common) = (vf4::manifest(root).unwrap(), Common::load(root).unwrap());
        let fighters = ["AKI", "SAR", "LAU", "WOL"].map(|f| Data::load(root, &m, &common, f, 0).unwrap());
        Some(vf4::party_of(root, &m, common, fighters, stage).unwrap())
    }

    fn begun(s: &Party, rule: Rule) -> Melee {
        let mut m = Melee::new(s, rule, Default::default(), 1);
        for _ in 0..READY {
            m.step(s, [Buttons::default(); 4]);
        }
        assert_eq!(m.phase, Phase::Fight);
        m
    }

    #[test]
    fn a_fighter_turns_on_the_nearest_enemy_and_never_on_its_partner() {
        let Some(s) = party() else { return };
        for (rule, expected) in [(Rule::Teams, 3), (Rule::Free, 1)] {
            let mut m = begun(&s, rule);
            m.f[1].pos = m.f[0].pos + Vec3::new(0.0, 0.0, -0.9);
            m.f[2].pos = m.f[0].pos + Vec3::new(4.0, 0.0, 0.0);
            m.f[3].pos = m.f[0].pos + Vec3::new(1.5, 0.0, 0.0);
            m.step(&s, [Buttons::default(); 4]);
            assert_eq!(m.target[0], expected, "{rule:?}");
        }
    }

    /// One knocked out by a throw keeps lying as the throw left it: the thrower goes on to the next all the same.
    #[test]
    fn a_thrower_turns_from_the_fallen_to_the_next() {
        let Some(s) = party() else { return };
        let mut m = begun(&s, Rule::Free);
        assert_eq!((m.target[0], m.target[2]), (2, 0));
        (m.f[2].hp, m.f[2].state) = (0, State::Thrown);
        m.step(&s, [Buttons::default(); 4]);
        assert!(m.alive(m.target[0]));
    }

    #[test]
    fn all_four_enter_after_one_flight() {
        let Some(s) = party() else { return };
        let none = [Buttons::default(); SEATS];
        let mut m = Melee::new(&s, Rule::Teams, Default::default(), 1);
        m.enter(&s, 7);
        let mut seen = Vec::new();
        while m.intro.is_some() {
            seen.extend(m.entering());
            m.step(&s, none);
            assert!(m.frame < 3000 && (m.phase, m.pt) == (Phase::Ready, 0));
        }
        seen.dedup();
        assert!(seen[..2].iter().all(|&i| i < 2), "{seen:?}");
        seen.sort_unstable();
        assert_eq!(seen, [0, 1, 2, 3]);
        m.enter(&s, 7);
        m.skip();
        let from = m.frame;
        while m.intro.is_some() {
            m.step(&s, none);
        }
        assert!(m.frame - from < 30, "Start ends them all");
    }

    /// Whoever is struck from the side while facing another is hurt once and turns on the striker.
    #[test]
    fn a_blow_from_the_side_lands() {
        let Some(s) = party() else { return };
        let mut m = begun(&s, Rule::Teams);
        // 2 faces 1; 0 comes up behind 2 and jabs.
        m.f[1].pos = Vec3::new(-1.5, m.f[1].pos.y, 0.0);
        m.f[2].pos = Vec3::new(0.0, m.f[2].pos.y, 0.0);
        m.f[0].pos = Vec3::new(0.0, m.f[0].pos.y, 0.8);
        m.f[3].pos = Vec3::new(4.0, m.f[3].pos.y, 0.0);
        m.face(0, 2);
        m.face(2, 1);
        m.face(1, 2);
        m.f[0].yaw = m.f[0].facing_to(m.f[2].pos);
        // (busy, so that it keeps its target)
        m.f[2].state = State::Hitstun;
        m.f[2].stun = 40;
        let jab = Buttons { p: true, ..Default::default() };
        let mut hits = 0;
        for t in 0..30 {
            m.step(&s, [if t == 0 { jab } else { Buttons::default() }, Buttons::default(), Buttons::default(), Buttons::default()]);
            hits += m.contacts.iter().filter(|(seats, _)| *seats == [0, 2]).count();
            assert_eq!(m.f[1].hp, MAX_HP);
        }
        assert_eq!(hits, 1);
        assert!(m.f[2].hp < MAX_HP);
        assert_eq!(m.target[2], 0);
    }

    #[test]
    fn a_round_goes_to_the_last_team_and_the_match_to_two_rounds() {
        let Some(s) = party() else { return };
        let mut m = begun(&s, Rule::Teams);
        for round in 1..=2 {
            assert_eq!(m.round, round);
            m.f[2].hp = 0;
            m.step(&s, [Buttons::default(); 4]);
            assert_eq!(m.phase, Phase::Fight, "one of the two is left");
            m.f[3].hp = 0;
            m.step(&s, [Buttons::default(); 4]);
            assert_eq!((m.phase, m.winner, m.wins[0]), (Phase::Ko, Some(0), round));
            for _ in 0..1500 {
                m.step(&s, [Buttons::default(); 4]);
                if m.phase == Phase::Fight || m.phase == Phase::Over {
                    break;
                }
            }
        }
        assert_eq!(m.phase, Phase::Over);
    }

    /// Four computers' players to the end, twice the same; nobody leaves the ring's surroundings or stays in a throw.
    #[test]
    fn a_match_of_four_plays_to_its_end() {
        let Some(s) = party() else { return };
        let root = std::env::var_os("OK_VF4_ASSETS").unwrap();
        let ai: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(&root).join("gameplay/cpu_ai.json")).unwrap()).unwrap();
        for rule in [Rule::Free, Rule::Teams] {
            let play = || {
                let cpu = std::array::from_fn(|i| Cpu::new(&ai, s.data(i).char_id, i as u32 + 1));
                let mut m = Melee::new(&s, rule, cpu, 7);
                let (mut outside, mut thrown, mut longest) = (0, [0; 4], 0);
                let mut sums = Vec::new();
                while m.phase != Phase::Over && m.frame < 40_000 {
                    m.step(&s, [Buttons::default(); 4]);
                    sums.push(m.hash());
                    outside += m.contacts.iter().filter(|(seats, _)| m.target[seats[1]] != seats[0]).count();
                    for i in 0..4 {
                        assert!(m.f[i].pos.is_finite() && m.f[i].pos.length() < 40.0, "{i} at {}", m.f[i].pos);
                        thrown[i] = if m.f[i].state == State::Thrown { thrown[i] + 1 } else { 0 };
                        longest = longest.max(thrown[i]);
                    }
                }
                println!("{rule:?}: {} frames, wins {:?}, hits from outside {outside}, longest throw {longest}", m.frame, m.wins);
                assert_eq!(m.phase, Phase::Over);
                assert!(longest < 600, "stuck in a throw");
                sums
            };
            assert!(play() == play(), "the same match twice");
        }
    }

    /// So it does in every arena a match can be in, where one may also fall from the ring.
    #[test]
    fn a_match_of_four_ends_in_every_arena() {
        let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
        let ai: serde_json::Value = serde_json::from_slice(&std::fs::read(Path::new(&root).join("gameplay/cpu_ai.json")).unwrap()).unwrap();
        let play = |(k, stage): (usize, &str)| {
            let s = party_at(stage).unwrap();
            let mut m = Melee::new(&s, if k % 2 == 0 { Rule::Free } else { Rule::Teams }, std::array::from_fn(|i| Cpu::new(&ai, s.data(i).char_id, i as u32 + 1)), 7);
            let (mut fell, mut dead, mut lost) = ([false; 4], [0; 4], [0; 4]);
            while m.phase != Phase::Over && m.frame < 40_000 {
                m.step(&s, [Buttons::default(); 4]);
                for i in 0..4 {
                    fell[i] |= m.f[i].out;
                    let f = &m.f[i];
                    dead[i] = if f.hp <= 0 && !f.out { dead[i] + 1 } else { 0 };
                    assert!(dead[i] < 180 || !f.state.free(), "{stage}: {i} stands knocked out");
                    // (a throw or a combo may first come to its end)
                    lost[i] = if m.phase == Phase::Fight && m.alive(i) && !m.alive(m.target[i]) { lost[i] + 1 } else { 0 };
                    assert!(lost[i] < 300, "{stage}: {i} stays with the fallen");
                }
            }
            println!("{stage}: {} frames, wins {:?}, fell {fell:?}", m.frame, m.wins);
            assert_eq!(m.phase, Phase::Over, "{stage}");
        };
        let play = &play;
        std::thread::scope(|scope| vf4::menu::ARENAS.into_iter().enumerate().for_each(|one| drop(scope.spawn(move || play(one)))));
    }
}
