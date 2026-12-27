//! What flies and swims around Evolution's rings: birds and shoals on their paths (`efc_bird_ctrl` 0x271200,
//! `efc_fish_ctrl_sub` 0x26dcd0) and those that roam in a box (`efc_autobird_ctrl` 0x271bd0, `efc_autofish_ctrl`).
//! Angles are the game's (65536 a turn), distances metres, a step a frame.
use glam::{Mat4, Vec3};

mod tables;
pub use tables::*;

/// `efc_rand`'s generator.
#[derive(Clone, Copy)]
pub struct Random(pub u32);
impl Random {
    pub fn draw(&mut self) -> i32 {
        self.0 = self.0.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
        (self.0 >> 16 & 0x7fff) as i32
    }
    pub fn below(&mut self, n: i32) -> i32 {
        self.draw() % n.max(1)
    }
    pub fn unit(&mut self) -> f32 {
        self.draw() as f32 / 32768.0
    }
}

pub fn radians(angle: i16) -> f32 {
    f32::from(angle) * std::f32::consts::TAU / 65536.0
}
pub fn angle(radians: f32) -> i16 {
    (radians * 65536.0 / std::f32::consts::TAU) as i32 as i16
}
/// Translate, then the game's AY and AX.
pub fn placed(at: Vec3, yaw: i16, pitch: i16) -> Mat4 {
    Mat4::from_translation(at) * Mat4::from_rotation_y(radians(yaw)) * Mat4::from_rotation_x(radians(pitch))
}

/// One leg of a path. `until`: how many frames, or -2/-3 till x/z passes `limit`, -4 till the yaw passes `turned`,
/// -5/-6 go to `next` if x/z is past `limit`, -7 go to `next`, -1 the end.
pub struct Step {
    pub until: i16,
    pub yaw: i16,
    pub pitch: i16,
    pub speed: f32,
    pub beat: f32,
    pub limit: f32,
    pub turned: i16,
    pub next: usize,
}

/// A row of one kind that follows a path: how many singles, small and big clusters start where.
pub struct School {
    pub kind: u8,
    pub count: [i32; 3],
    pub at: [f32; 3],
    /// where each starts and how far beyond the path's limits it keeps, tenths
    pub spread: [i32; 3],
    pub yaw: i32,
    pub pitch: i16,
    pub tilt: i16,
    pub speed: f32,
    /// the highest and the lowest it goes
    pub heights: [f32; 2],
    /// the most its pitch corrects itself a frame
    pub turn: i16,
    pub ahead: i32,
    pub path: &'static [Step],
    pub start: usize,
    pub again: usize,
}

/// One bird, fish or cluster on its path.
pub struct Follower {
    pub kind: u8,
    pub size: usize,
    pub at: Vec3,
    pub yaw: i16,
    pub pitch: i16,
    pub picture: f32,
    row: &'static School,
    fish: bool,
    before: i16,
    correct: i16,
    speed: f32,
    offset: Vec3,
    beat: f32,
    step: usize,
    frames: i16,
    wait: i32,
}

impl Follower {
    pub fn new(row: &'static School, size: usize, fish: bool, random: &mut Random) -> Self {
        let mut offset = Vec3::from(row.spread.map(|s| random.below(s) as f32 * 0.1));
        if fish {
            offset -= Vec3::from(row.spread.map(|s| (s / 2) as f32 * 0.1));
        }
        let yaw = row.yaw as i16;
        let ahead = if row.ahead > 0 { random.below(row.ahead) as f32 * 0.1 } else { 0.0 };
        Self {
            kind: row.kind,
            size,
            at: Vec3::from(row.at) + offset + forward(yaw, row.pitch) * ahead,
            yaw,
            pitch: row.pitch,
            picture: 0.0,
            row,
            fish,
            before: yaw,
            correct: 0,
            speed: row.speed,
            offset,
            beat: if fish { 0.0 } else { random.below(20) as f32 * 0.01 },
            step: row.start,
            frames: 0,
            wait: if fish { random.below(60) } else { 0 },
        }
    }

    pub fn step(&mut self) {
        if self.wait > 0 {
            self.wait -= 1;
            return;
        }
        let step = &self.row.path[self.step];
        self.picture += step.beat + self.beat;
        self.yaw = self.yaw.wrapping_add(step.yaw);
        self.pitch = self.pitch.wrapping_add(step.pitch);
        let [high, low] = self.row.heights;
        if self.fish {
            self.speed += step.speed;
            if self.correct != 0 {
                let turn = self.correct.clamp(-self.row.turn, self.row.turn);
                self.pitch += turn;
                self.correct -= turn;
            } else if (self.pitch <= 0 && self.at.y > high) || (self.pitch >= 0 && self.at.y < low) {
                self.correct = self.pitch.saturating_mul(-2);
            }
        } else if (self.pitch < 0 && self.at.y > high + self.offset.y) || (self.pitch > 0 && self.at.y < low) {
            self.pitch = 0;
        }
        let way = forward(self.yaw, self.pitch) * if self.fish { self.speed } else { step.speed };
        self.at += way;
        let past = |way: f32, at: f32, limit: f32| if way < 0.0 { at < limit } else { at > limit };
        self.frames += 1;
        let done = match step.until {
            -2 => past(way.x, self.at.x, step.limit + self.offset.x),
            -3 => past(way.z, self.at.z, step.limit + self.offset.z),
            -4 if step.yaw > 0 => self.yaw >= step.turned && self.before < step.turned,
            -4 => self.yaw <= step.turned && self.before > step.turned,
            frames => self.frames >= frames,
        };
        self.before = self.yaw;
        if !done {
            return;
        }
        self.frames = 0;
        let mut next = self.step + 1;
        loop {
            let step = &self.row.path[next];
            next = match step.until {
                -1 => self.row.again,
                -7 => step.next,
                -5 if past(way.x, self.at.x, step.limit + self.offset.x) => step.next,
                -6 if past(way.z, self.at.z, step.limit + self.offset.z) => step.next,
                -5 | -6 => next + 1,
                _ => break,
            };
        }
        self.step = next;
    }
}

fn forward(yaw: i16, pitch: i16) -> Vec3 {
    placed(Vec3::ZERO, yaw, pitch).transform_vector3(Vec3::Z)
}

/// The followers of all rows, `thin`: every count divided by it (`efc_dbg_bird_divide` 2).
pub fn followers(rows: &'static [School], fish: bool, thin: i32, random: &mut Random) -> Vec<Follower> {
    let mut all = Vec::new();
    for row in rows {
        for (size, count) in row.count.iter().enumerate() {
            all.extend((0..count / thin).map(|_| Follower::new(row, size, fish, random)));
        }
    }
    all
}

/// The way a fish swims slower and faster by, a bird turns by.
#[derive(Clone, Copy)]
pub enum Manner {
    /// the fastest it turns, its speed
    Bird { turn: f32, speed: f32 },
    /// its speed
    Fish { speed: f32 },
}

/// One bird, fish or cluster roaming in a box.
pub struct Roamer {
    pub kind: u8,
    pub size: usize,
    pub at: Vec3,
    pub yaw: i16,
    pub pitch: i16,
    pub picture: f32,
    bounds: [Vec3; 2],
    manner: Manner,
    way: Vec3,
    wanted: Vec3,
    /// a bird's rate of turning
    rate: f32,
    timer: i32,
    turning: i32,
}

const BIRD_TURN: [f32; 2] = [0.001, 0.0005];
/// How far off its way a new one may lie: yaw, pitch.
const BIRD_SWAY: [i32; 2] = [8192, 4096];
const FISH_SWAY: [i32; 2] = [16384, 4096];

impl Roamer {
    /// `bounds`: the lowest and the highest corner.
    pub fn new(kind: u8, size: usize, bounds: [Vec3; 2], at: Option<Vec3>, manner: Manner, random: &mut Random) -> Self {
        let [low, high] = bounds;
        let sway = |random: &mut Random, range: i32| (random.below(2 * range) - range) as i16;
        let yaw = sway(random, 0x8000);
        let pitch = sway(random, 0x800);
        let way = forward(yaw, pitch);
        let at = at.unwrap_or_else(|| low + (high - low) * Vec3::new(random.unit(), random.unit(), random.unit()));
        Self { kind, size, at, yaw, pitch, picture: 0.0, bounds, manner, way, wanted: way, rate: BIRD_TURN[0], timer: 60, turning: 0 }
    }

    pub fn step(&mut self, random: &mut Random) {
        let bird = matches!(self.manner, Manner::Bird { .. });
        // (a climbing bird beats faster)
        self.picture += if bird { (1.0 - f32::from(self.pitch) / 768.0 * 0.1).max(0.0) } else { 1.0 };
        for k in 0..3 {
            let out = if self.at[k] <= self.bounds[0][k] {
                -1.0
            } else if self.at[k] >= self.bounds[1][k] {
                1.0
            } else {
                0.0
            };
            if self.wanted[k] * out > 0.0 {
                self.wanted[k] = -self.wanted[k];
                self.timer += 60;
                self.turning = 60;
            }
        }
        match self.manner {
            Manner::Bird { turn, speed } => {
                let far = self.wanted.normalize_or_zero().dot(self.way) < 0.866;
                self.rate = if far { (self.rate + BIRD_TURN[1]).min(turn) } else { (self.rate - BIRD_TURN[1]).max(BIRD_TURN[0]) };
                let side = if self.way.cross(self.wanted).y >= 0.0 { 1.0 } else { -1.0 };
                let across = Vec3::Y.cross(self.way).normalize_or_zero() * side;
                let pull = Vec3::new(across.x, 2.0 * (self.wanted.y - self.way.y), across.z).normalize_or_zero();
                self.way = (self.way + pull * self.rate).normalize_or(Vec3::Z);
                self.at += self.way * speed;
            }
            Manner::Fish { speed } => {
                if self.turning > 0 {
                    self.turning -= 1;
                    self.way = (self.way * 0.96 + self.wanted * 0.04).normalize_or(Vec3::Z);
                }
                self.at = (self.at + self.way * speed).clamp(self.bounds[0], self.bounds[1]);
            }
        }
        self.yaw = angle(self.way.x.atan2(self.way.z));
        self.pitch = angle((-self.way.y).atan2(self.way.x.hypot(self.way.z)));
        self.timer -= 1;
        if self.timer <= 0 {
            let [yaw, pitch] = if bird { BIRD_SWAY } else { FISH_SWAY };
            self.wanted = forward(self.yaw.wrapping_add((random.below(2 * yaw) - yaw) as i16), (random.below(2 * pitch) - pitch) as i16);
            self.timer = 60 + random.below(200);
            self.turning = 20;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_path_keeps_its_followers_around_the_ring() {
        let mut random = Random(1);
        for (rows, fish) in [
            (BIRD_INITDATA, false),
            (FISH_INITDATA, true),
            (FISH_INITDATA_OLD, true),
            (SAME_INITDATA, true),
            (SAME_INITDATA_OLD, true),
            (TAKO_INITDATA, true),
            (TAKO_INITDATA_OLD, true),
            (KAME_INITDATA, true),
            (KAME_INITDATA_OLD, true),
        ] {
            for (n, row) in rows.iter().enumerate() {
                let mut one = Follower::new(row, 0, fish, &mut random);
                let first = one.at;
                let mut moved = 0f32;
                for _ in 0..60 * 60 * 3 {
                    one.step();
                    moved = moved.max(one.at.distance(first));
                    assert!(one.at.x.abs() < 130. && one.at.z.abs() < 130. && (0. ..60.).contains(&one.at.y), "row {n}, fish {fish}: {}", one.at);
                }
                assert!(moved > 5., "row {n}, fish {fish}: {moved}");
            }
        }
    }

    #[test]
    fn roamers_stay_by_their_box() {
        let mut random = Random(1);
        let bounds = [Vec3::new(-13., 18., -30.), Vec3::new(13., 35., -10.)];
        for manner in [Manner::Bird { turn: 0.03, speed: 0.15 }, Manner::Bird { turn: 0.035, speed: 0.25 }, Manner::Fish { speed: 0.015 }] {
            let mut one = Roamer::new(0, 0, bounds, None, manner, &mut random);
            let first = one.at;
            for _ in 0..60 * 60 * 3 {
                one.step(&mut random);
                assert!((bounds[0] - 25.).cmple(one.at).all() && (bounds[1] + 25.).cmpge(one.at).all(), "{}", one.at);
            }
            assert!(one.at.distance(first) > 0.1);
        }
    }
}
