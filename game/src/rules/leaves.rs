//! The leaves and petals of the garden and the No stage (`efc_leaf_ctrl`): they fall, lie on the floor, and the wind of
//! a passing foot or body lifts them again.
use super::wildlife::radians;
use glam::{Mat4, Vec3};

pub struct Table {
    total: usize,
    ground: usize,
    flying: usize,
    interval: usize,
    radius: f32,
    gravity: f32,
    drag: f32,
    spin: f32,
    /// the fastest a leaf is blown, and upward
    blown: [f32; 2],
    /// half the floor leaves lie on, its height, half the ring around it
    area: f32,
    floor: f32,
    ring: f32,
    corners: [Vec3; 3],
}
const LEAF: [Vec3; 3] = [Vec3::new(-0.1, -0.125, 0.), Vec3::new(0., 0.125, 0.), Vec3::new(0.1, -0.125, 0.)];
const PETAL: [Vec3; 3] = [Vec3::new(-0.04, -0.05, 0.), Vec3::new(0., 0.05, 0.), Vec3::new(0.04, -0.05, 0.)];
// shortcut: a passer-by's wind, not the stronger one of a blow (0.034, 0.044 a frame); pass the blow when a match tells
const GARDEN: Table =
    Table { total: 2600, ground: 1300, flying: 200, interval: 8, radius: 20., gravity: -0.0012, drag: 0.2, spin: 200., blown: [0.03, 0.017], area: 7.95, floor: 4.01, ring: 9., corners: PETAL };
const NOH: Table =
    Table { total: 800, ground: 800, flying: 100, interval: 15, radius: 18., gravity: -0.0018, drag: 0.15, spin: 100., blown: [0.04, 0.04], area: 7.9, floor: 4.01, ring: 12., corners: LEAF };
const OLD_GARDEN: Table =
    Table { total: 700, ground: 700, flying: 200, interval: 10, radius: 20., gravity: -0.0018, drag: 0.15, spin: 100., blown: [0.04, 0.04], area: 7., floor: 4.01, ring: 8., corners: LEAF };
/// The ground around the floor and below the ring.
const AROUND: f32 = 3.11;
const BELOW: f32 = 2.9;
const PICTURES: [[[f32; 2]; 3]; 4] = [[[0.5, 0.9], [0.75, 0.4], [1., 0.9]], [[0., 0.9], [0.25, 0.4], [0.5, 0.9]], [[0.5, 0.4], [0.75, -0.1], [1., 0.4]], [[0., 0.4], [0.25, -0.1], [0.5, 0.4]]];
const REACH: f32 = 0.49;

#[derive(Clone, Copy, PartialEq)]
enum State {
    Waiting,
    Lying,
    Settling,
    Flying,
}

struct Leaf {
    at: Vec3,
    floor: f32,
    angles: [i16; 3],
    speed: Vec3,
    spin: f32,
    least_spin: f32,
    state: State,
}

pub struct Leaves {
    table: &'static Table,
    leaves: Vec<Leaf>,
    /// how many have fallen or lie from the start
    fallen: usize,
    clock: usize,
    random: u32,
}

/// `ef_quick_rand`.
fn quick(seed: &mut u32) -> u32 {
    *seed = seed.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
    *seed >> 16
}

impl Leaves {
    pub fn new(code: &str) -> Option<Self> {
        let table = match code {
            "GDN" => &GARDEN,
            "NOH" => &NOH,
            "GDN_OLD" => &OLD_GARDEN,
            _ => return None,
        };
        let mut random = 1;
        let leaves = (0..table.total)
            .map(|i| {
                let r = quick(&mut random);
                let byte = |shift: u32| (r >> shift & 255) as f32;
                let floor = table.floor + 0.0025 * (i % 20) as f32;
                let spin = 300. + 0.35 * byte(4);
                let turned = |k: u32| r.wrapping_mul(k) as i16;
                let (at, angles) = if i < table.ground {
                    let pitch = if r & 1 == 1 { -16384 } else { 16384 };
                    (Vec3::new((byte(0) / 127.5 - 1.) * table.area, floor, (byte(8) / 127.5 - 1.) * table.area), [turned(2), pitch, turned(4)])
                } else {
                    let (sin, cos) = radians(r as i16).sin_cos();
                    let radius = byte(0) / 256. * table.radius;
                    (Vec3::new(cos * radius, 12., sin * radius), [turned(4), turned(2), turned(8)])
                };
                Leaf { at, floor, angles, speed: Vec3::ZERO, spin, least_spin: spin, state: if i < table.ground { State::Lying } else { State::Waiting } }
            })
            .collect();
        Some(Self { table, leaves, fallen: table.ground, clock: 0, random })
    }

    pub fn floor(&self) -> f32 {
        self.table.floor
    }

    pub fn step(&mut self) {
        let t = self.table;
        self.clock += 1;
        if self.clock.is_multiple_of(t.interval) && self.fallen < t.total && self.leaves.iter().filter(|l| l.state == State::Flying).count() < t.flying {
            self.leaves[self.fallen].state = State::Flying;
            self.fallen += 1;
        }
        self.leaves.iter_mut().for_each(|l| l.step(t));
    }

    /// The wind of something that moved from `from` to `to` since two frames ago.
    pub fn blow(&mut self, from: Vec3, to: Vec3) {
        let t = self.table;
        let above = from.y.min(to.y) - t.floor;
        let way = (to - from).with_y(0.);
        let speed = way.length() * (10. * (0.7 - above)).clamp(0., 1.);
        // (a teleport, a new round, is no wind)
        if above < 0. || speed < 0.1 || speed > 3. {
            return;
        }
        let power = 0.3 * WIND[((317.5 * (speed - 0.1)) as usize).min(127)];
        let way = way.normalize();
        let push = Vec3::new(way.x * power, power, way.z * power);
        for l in &mut self.leaves {
            if l.state == State::Waiting || (l.at.x - from.x).abs() > REACH || (l.at.z - from.z).abs() > REACH || 0.5 + l.floor - l.at.y < 0. {
                continue;
            }
            let off = (l.at - from).with_y(0.);
            let dist = off.length();
            let ahead = if dist > 0. { off.dot(way) / dist } else { 0. };
            if dist > REACH || ahead < 0. {
                continue;
            }
            let near = 1. - 2. * dist;
            let r = quick(&mut self.random);
            let some = |shift: u32, least: f32, step: f32| (least + step * (r >> shift & 255) as f32) * ahead * HEIGHT[((254. * dist) as usize).min(127)] * near;
            l.speed += push * Vec3::new(some(0, 0.3, 0.00274), some(4, 0.5, 0.00392), some(8, 0.3, 0.00274));
            l.speed.y = l.speed.y.min(t.blown[1]);
            l.speed = l.speed.clamp_length_max(t.blown[0]);
            l.spin = 700. + 500. * near;
            l.state = State::Flying;
        }
    }

    /// Every leaf in sight: its corners, its picture's.
    pub fn triangles(&self) -> impl Iterator<Item = ([Vec3; 3], [[f32; 2]; 3])> + '_ {
        self.leaves.iter().enumerate().filter(|(_, l)| l.state != State::Waiting).map(|(i, l)| (l.corners(self.table), PICTURES[i & 3]))
    }

    /// The shadows of those in the air over the floor: the corners, how high up (0..=5).
    pub fn shadows(&self) -> impl Iterator<Item = ([Vec3; 3], usize)> + '_ {
        let t = self.table;
        self.leaves.iter().filter(|l| l.state == State::Flying && l.at.x.abs() < t.area && l.at.z.abs() < t.area && l.at.y > t.floor).filter_map(move |l| {
            let level = ((l.at.y - t.floor) * 3.333).round() as usize;
            (level < 6).then(|| (l.corners(t).map(|c| c.with_y(t.floor + 0.05)), level))
        })
    }
}

impl Leaf {
    fn turned(&self) -> Mat4 {
        Mat4::from_rotation_y(radians(self.angles[0])) * Mat4::from_rotation_x(radians(self.angles[1]))
    }
    fn corners(&self, t: &Table) -> [Vec3; 3] {
        // (a leaf rolls in 64 steps)
        let m = Mat4::from_translation(self.at) * self.turned() * Mat4::from_rotation_z(radians((self.angles[2] as u16 >> 10 << 10) as i16));
        t.corners.map(|c| m.transform_point3(c))
    }

    fn step(&mut self, t: &Table) {
        match self.state {
            State::Waiting | State::Lying => {}
            State::Flying => {
                self.speed.y += t.gravity;
                let mut n = self.turned().transform_vector3(Vec3::Z);
                if n.y < 0. {
                    n = -n;
                }
                let fast = self.speed.length();
                self.speed -= n * (t.drag * self.speed.dot(n));
                let turn = self.spin * t.spin * fast;
                for (angle, part) in self.angles.iter_mut().zip([0.25, 1., 0.5]) {
                    *angle = angle.wrapping_add((turn * part) as i32 as i16);
                }
                self.spin = (self.spin - 1.).max(self.least_spin);
                self.at += self.speed;
                let inside = |half: f32| self.at.x.abs() < half && self.at.z.abs() < half;
                let ground = if inside(t.area) {
                    self.floor
                } else if inside(t.ring) {
                    AROUND
                } else {
                    BELOW
                };
                if self.at.y <= ground {
                    self.at.y = ground;
                    self.speed.y = 0.;
                    self.state = if ground == BELOW { State::Lying } else { State::Settling };
                }
            }
            State::Settling => {
                self.speed *= 0.5;
                self.at += self.speed;
                let quarter = |a: i16| a as u16 >> 14;
                let was = quarter(self.angles[1]);
                self.angles[1] = self.angles[1].wrapping_add([1024, -1024, 1024, -1024][usize::from(was)]);
                if quarter(self.angles[1]) != was {
                    self.angles[1] = [16384, 16384, -16384, -16384][usize::from(was)];
                    self.speed = Vec3::ZERO;
                    self.state = State::Lying;
                }
            }
        }
    }
}

/// How the wind of a step falls off with height over its origin (`hgt_efc_tbl` 0x5518e0).
const HEIGHT: [f32; 128] = [
    0., 0.027, 0.054, 0.081, 0.108, 0.134, 0.161, 0.187, 0.214, 0.24, 0.265, 0.291, 0.316, 0.341, 0.366, 0.39, 0.414, 0.437, 0.46, 0.483, 0.505, 0.526, 0.547, 0.568, 0.587, 0.607, 0.625, 0.643, 0.66,
    0.676, 0.692, 0.707, 0.721, 0.735, 0.748, 0.76, 0.772, 0.783, 0.794, 0.804, 0.814, 0.823, 0.832, 0.84, 0.847, 0.855, 0.862, 0.868, 0.874, 0.88, 0.886, 0.891, 0.896, 0.9, 0.905, 0.909, 0.913,
    0.917, 0.92, 0.924, 0.927, 0.93, 0.933, 0.936, 0.939, 0.942, 0.944, 0.947, 0.95, 0.952, 0.955, 0.957, 0.959, 0.961, 0.963, 0.965, 0.967, 0.969, 0.971, 0.972, 0.974, 0.976, 0.977, 0.979, 0.98,
    0.981, 0.983, 0.984, 0.985, 0.986, 0.987, 0.988, 0.989, 0.99, 0.991, 0.991, 0.992, 0.993, 0.993, 0.994, 0.995, 0.995, 0.996, 0.996, 0.996, 0.997, 0.997, 0.998, 0.998, 0.998, 0.998, 0.999, 0.999,
    0.999, 0.999, 0.999, 0.999, 0.999, 1., 1., 1., 1., 1., 1., 1., 1., 1., 1.,
];
/// A step's wind by its speed (`wind_pow_tbl` 0x551d30).
const WIND: [f32; 128] = [
    0., 0.002, 0.004, 0.007, 0.009, 0.011, 0.014, 0.016, 0.019, 0.022, 0.025, 0.028, 0.032, 0.035, 0.039, 0.043, 0.048, 0.052, 0.057, 0.063, 0.069, 0.075, 0.081, 0.088, 0.095, 0.103, 0.111, 0.12,
    0.129, 0.139, 0.15, 0.16, 0.172, 0.184, 0.197, 0.21, 0.224, 0.239, 0.254, 0.269, 0.285, 0.302, 0.319, 0.336, 0.354, 0.371, 0.389, 0.407, 0.425, 0.443, 0.461, 0.479, 0.497, 0.515, 0.533, 0.55,
    0.567, 0.584, 0.6, 0.616, 0.631, 0.646, 0.661, 0.675, 0.689, 0.702, 0.715, 0.727, 0.739, 0.751, 0.762, 0.773, 0.784, 0.794, 0.804, 0.814, 0.823, 0.832, 0.84, 0.849, 0.857, 0.864, 0.872, 0.879,
    0.886, 0.892, 0.898, 0.904, 0.91, 0.915, 0.921, 0.926, 0.93, 0.935, 0.939, 0.943, 0.947, 0.951, 0.954, 0.958, 0.961, 0.964, 0.966, 0.969, 0.971, 0.974, 0.976, 0.978, 0.98, 0.982, 0.983, 0.985,
    0.986, 0.988, 0.989, 0.99, 0.991, 0.992, 0.993, 0.994, 0.995, 0.996, 0.997, 0.997, 0.998, 0.999, 0.999, 1.,
];

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn leaves_fall_lie_and_fly_from_a_foot() {
        for code in ["GDN", "NOH", "GDN_OLD"] {
            let mut leaves = Leaves::new(code).unwrap();
            let lying = |l: &Leaves| l.leaves.iter().filter(|l| l.state == State::Lying).count();
            let ground = lying(&leaves);
            for _ in 0..1200 {
                leaves.step();
            }
            assert!(leaves.leaves.iter().all(|l| l.at.is_finite() && l.at.y >= BELOW));
            let fallen = lying(&leaves);
            assert!(code != "GDN" || fallen > ground, "{code}: {ground} then {fallen}");
            leaves.blow(Vec3::new(-0.6, 4.05, 0.), Vec3::new(0., 4.05, 0.));
            leaves.blow(Vec3::new(1.4, 4.05, 1.), Vec3::new(2., 4.05, 1.));
            assert!(lying(&leaves) < fallen, "{code}: no leaf flew");
            for _ in 0..1200 {
                leaves.step();
            }
            assert!(leaves.leaves.iter().all(|l| l.at.is_finite()));
        }
        assert!(Leaves::new("NYC").is_none());
    }
}
