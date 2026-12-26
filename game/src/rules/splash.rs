//! The water toes and falling bodies throw up on the Great Wall's wet floor (`GSPtcCtrl` 0x2e99e0, `GSPtnCtrl`
//! 0x2e9140). Heights are the stage's: its floor is at 12.6.
use glam::Vec3;

/// The body spheres that splash (0x581c30): hips, chest, head, forearms and hands.
pub const BODY: [usize; 10] = [0, 1, 2, 3, 6, 7, 8, 11, 12, 13];
/// How long a toe's burst flies, and how many pictures a body's splash has (two frames each).
pub const FLIGHT: usize = 30;
pub const PICTURES: usize = 16;
const WET: f32 = 12.69;
const STEP: f32 = 12.79;

/// Where a fighter's splashing points are in a frame.
#[derive(Clone, Copy)]
pub struct Points {
    pub toes: [Vec3; 2],
    pub body: [(Vec3, f32); BODY.len()],
    pub down: bool,
}

/// One splash: a toe's trail or step (`shape`: which burst), or a body's.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Splash {
    pub at: Vec3,
    pub age: usize,
    pub shape: usize,
    drift: Vec3,
}

#[derive(Clone, Copy, Default)]
struct Toe {
    lifted: bool,
    /// frames since it left the floor: it drips for 20
    drips: usize,
    trail: [Option<Splash>; 10],
    steps: [Option<Splash>; 3],
}

#[derive(Clone, Copy, Default)]
struct Hit {
    /// it lies in the water since its splash
    wet: bool,
    splash: Option<Splash>,
}

#[derive(Default)]
pub struct Splashes {
    toes: [[Toe; 2]; 2],
    body: [[Hit; BODY.len()]; 2],
    last: Option<[Points; 2]>,
    random: u32,
}

fn age(splash: &mut Option<Splash>, life: usize) {
    if let Some(s) = splash {
        s.at += s.drift;
        s.age += 1;
        if s.age >= life {
            *splash = None;
        }
    }
}

impl Splashes {
    pub fn step(&mut self, now: [Points; 2]) {
        let last = self.last.replace(now).unwrap_or(now);
        let on_floor = |p: Vec3| p.x.abs() <= 7.0 && p.z.abs() <= 7.0;
        for side in 0..2 {
            let (now, last) = (now[side], last[side]);
            for (toe, (p, old)) in self.toes[side].iter_mut().zip(now.toes.into_iter().zip(last.toes)) {
                toe.trail.iter_mut().chain(&mut toe.steps).for_each(|s| age(s, FLIGHT));
                let speed = p.distance(old);
                if p.y <= WET {
                    (toe.lifted, toe.drips) = (false, 0);
                } else if toe.lifted && toe.drips < 20 {
                    if speed >= 0.01 {
                        self.random = self.random.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
                        // (two drips share a place: the second moves the first's burst on)
                        let place = &mut toe.trail[toe.drips / 2];
                        let drift = (p - old).normalize_or_zero() * (0.15 * speed).min(0.02);
                        *place = Some(Splash { at: p, age: place.map_or(0, |s| s.age), shape: (self.random >> 30) as usize & 1, drift });
                    }
                    toe.drips += 1;
                } else if old.y <= WET {
                    toe.lifted = true;
                }
                if p.y <= STEP
                    && old.y > STEP
                    && speed >= 0.01
                    && !now.down
                    && on_floor(p)
                    && let Some(place) = toe.steps.iter_mut().find(|s| s.is_none())
                {
                    *place = Some(Splash { at: p.with_y(12.65), age: 0, shape: if speed > 0.1 { 3 } else { 4 }, drift: Vec3::ZERO });
                }
            }
            for (hit, ((p, radius), (old, _))) in self.body[side].iter_mut().zip(now.body.into_iter().zip(last.body)) {
                age(&mut hit.splash, 2 * PICTURES);
                if p.y - radius <= WET && old.y - radius > WET && !hit.wet {
                    hit.wet = true;
                    if on_floor(p) && hit.splash.is_none() {
                        hit.splash = Some(Splash { at: p.with_y(WET), age: 0, shape: 0, drift: Vec3::ZERO });
                    }
                } else if !now.down {
                    hit.wet = false;
                }
            }
        }
    }

    /// The toes' bursts: their trails, and no more than four of the steps and body splashes together.
    pub fn bursts(&self) -> impl Iterator<Item = &Splash> {
        self.toes.iter().flatten().flat_map(|t| t.trail.iter().flatten()).chain(self.steps().take(4))
    }
    pub fn bodies(&self) -> impl Iterator<Item = &Splash> {
        self.body.iter().flatten().filter_map(|h| h.splash.as_ref()).take(4 - self.steps().count().min(4))
    }
    fn steps(&self) -> impl Iterator<Item = &Splash> {
        self.toes.iter().flatten().flat_map(|t| t.steps.iter().flatten())
    }
}

/// The triangles of the five bursts in each frame of their flight (`MakeGSPtnModel` 0x2e8b50: three for the drips;
/// `MakeGSPtnModel_FOOT` 0x2e83a0: a fast step's crown and a slow one's), and the colours' alpha by frame.
pub const TRIANGLES: usize = 42;
pub fn shapes() -> Vec<Vec<[Vec3; 3]>> {
    let mut seed = 1u32;
    let mut random = move || {
        seed = seed.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
        (seed >> 16 & 0x7fff) as f32 / 32768.0
    };
    let corners = [Vec3::new(-0.5, -0.3776, 0.0), Vec3::new(0.5, -0.3776, 0.0), Vec3::Y];
    (0..5)
        .map(|shape| {
            let mut drops: Vec<(Vec3, Vec3, f32)> = (0..TRIANGLES)
                .map(|_| {
                    let mut spread = |side: f32, low: f32, high: f32| {
                        let mut wide = || (random() - 0.5) * 2.0 * side;
                        let (x, z) = (wide(), wide());
                        Vec3::new(x, low + (high - low) * random(), z)
                    };
                    let (at, toward, speed, bias) = match shape {
                        3 => (spread(0.05, 0.0, 0.02), spread(0.04, 0.0, 0.68), 0.027, 0.588_235),
                        4 => (spread(0.05, 0.0, 0.02), spread(0.11, 0.0, 0.08), 0.016, 0.454_545),
                        _ => {
                            let at = spread(0.11, -0.08, 0.08);
                            (at, at, 0.016, 0.454_545)
                        }
                    };
                    let (pull, weight) = if shape == 3 { (0.59, 0.552_632) } else { (0.6, 0.538_461) };
                    let velocity = toward.normalize_or_zero() * speed * (random() + bias) / (1.0 + bias);
                    (at, velocity, -0.0027 * pull * (random() + weight) / (1.0 + weight))
                })
                .collect();
            let size = if shape < 3 { 0.01404 } else { 0.01584 };
            let mut frames = Vec::with_capacity(FLIGHT * TRIANGLES);
            for _ in 0..FLIGHT {
                for (at, velocity, pull) in &mut drops {
                    frames.push(corners.map(|c| *at + c * size * Vec3::from_array([(); 3].map(|()| (random() + 2.6) / 3.6))));
                    velocity.y += *pull;
                    *at += *velocity;
                }
            }
            frames
        })
        .collect()
}
pub fn alpha(age: usize) -> f32 {
    let fade = if age < 20 { 1.0 } else { 1.0 - (age - 20) as f32 / 10.0 };
    0.38 * fade * 255.0 / 128.0
}

#[cfg(test)]
mod tests {
    use super::*;

    fn standing() -> Points {
        Points { toes: [Vec3::new(0.0, 12.62, 0.0), Vec3::new(1.0, 12.62, 0.0)], body: [(Vec3::new(0.0, 13.5, 0.0), 0.1); BODY.len()], down: false }
    }

    #[test]
    fn a_lifted_toe_drips_and_its_step_splashes() {
        let mut water = Splashes::default();
        let mut p = standing();
        let both = |p| [p, standing()];
        water.step(both(p));
        assert_eq!(water.bursts().count(), 0);
        for _ in 0..6 {
            p.toes[0] += Vec3::new(0.0, 0.05, 0.02);
            water.step(both(p));
        }
        let drips = water.bursts().count();
        assert!(drips > 0 && water.bursts().all(|s| s.shape < 3));
        for _ in 0..6 {
            p.toes[0].y -= 0.05;
            water.step(both(p));
        }
        assert_eq!(water.bursts().filter(|s| s.shape == 4).count(), 1);
        for _ in 0..FLIGHT {
            water.step(both(p));
        }
        assert_eq!(water.bursts().count(), 0);
    }

    #[test]
    fn a_fallen_body_splashes_once() {
        let mut water = Splashes::default();
        let mut p = standing();
        water.step([p, standing()]);
        (p.body[0].0.y, p.down) = (12.7, true);
        water.step([p, standing()]);
        assert_eq!(water.bodies().count(), 1);
        for y in [12.9, 12.7].into_iter().cycle().take(40) {
            p.body[0].0.y = y;
            water.step([p, standing()]);
        }
        assert_eq!(water.bodies().count(), 0);
    }

    #[test]
    fn bursts_rise_and_fall_back() {
        let shapes = shapes();
        assert!(shapes.iter().all(|s| s.len() == FLIGHT * TRIANGLES));
        let height = |frame: usize| shapes[3][frame * TRIANGLES..][..TRIANGLES].iter().map(|t| t[0].y).sum::<f32>() / TRIANGLES as f32;
        assert!(height(15) > height(0) + 0.05 && height(29) < height(15));
        assert!(alpha(0) == alpha(19) && alpha(29) < 0.1);
    }
}
