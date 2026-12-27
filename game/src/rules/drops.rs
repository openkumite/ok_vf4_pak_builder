//! The water a foot or a body throws up in the wave stage's pool (`splash_coli_chk` 0x28b240, `set_splash_grd_splash`
//! 0x28ab20, `set_splash_air_splash` 0x28a770, `splash_act` 0x28aef0).
use super::wildlife::Random;
use glam::Vec3;

/// The water's top, its bed, half the pool.
pub const SURFACE: f32 = 4.3;
const BED: f32 = 4.;
const HALF: f32 = 4.;
const MOST: usize = 120;
/// A drop's pictures, the last frame first.
pub const PICTURES: u32 = 30;

struct Drop {
    at: Vec3,
    speed: Vec3,
    life: f32,
}

#[derive(Clone, Copy, Default)]
struct Ball {
    last: Option<Vec3>,
    wet: bool,
    /// where it was before it went in or out, and how long ago
    from: Vec3,
    frames: u32,
    /// how much it stirred the water while in it
    stir: f32,
}

pub struct Drops {
    drops: Vec<Drop>,
    balls: [[Ball; 3]; super::MAX_PLAYERS],
    random: Random,
}
impl Default for Drops {
    fn default() -> Self {
        Self { drops: Vec::new(), balls: Default::default(), random: Random(1) }
    }
}

impl Drops {
    pub fn step(&mut self) {
        for d in &mut self.drops {
            d.speed.y = (d.speed.y - 0.0018).max(-0.006);
            d.at += d.speed;
            d.life -= 0.7;
        }
        self.drops.retain(|d| d.life >= 0. && d.at.y >= BED);
    }

    /// A fighter's feet and hips this frame.
    pub fn touch(&mut self, seat: usize, points: [Vec3; 3]) {
        for (k, at) in points.into_iter().enumerate() {
            let ball = &mut self.balls[seat][k];
            let wet = at.y < SURFACE && at.x.abs() < HALF && at.z.abs() < HALF;
            // (a new fight, a new round: no splash)
            let Some(last) = ball.last.replace(at).filter(|last| last.distance(at) < 1.) else {
                (ball.wet, ball.frames) = (wet, 10);
                continue;
            };
            if wet != ball.wet {
                (ball.wet, ball.from, ball.frames) = (wet, last, 0);
                continue;
            }
            ball.frames = (ball.frames + 1).min(300);
            let way = at - ball.from;
            let ball = *ball;
            if ball.frames > 2 {
                if wet {
                    self.balls[seat][k].stir = (3.33 * (last.distance(at) - 0.1)).clamp(0., 1.);
                }
            } else if wet {
                self.fall_in(at, way);
            } else if k < 2 {
                self.come_out(ball.from, way, if ball.frames == 1 { ball.stir } else { 1. });
            }
        }
    }

    fn add(&mut self, at: Vec3, speed: Vec3, life: f32) {
        if self.drops.len() < MOST {
            self.drops.push(Drop { at, speed, life: life.min((PICTURES - 1) as f32) });
        }
    }

    fn fall_in(&mut self, at: Vec3, way: Vec3) {
        let up = way.clamp_length_max(0.05).y.abs().max(0.005);
        let fast = way.length().max(0.05);
        for _ in 0..6 {
            let r = self.random.draw();
            let part = |shift: i32| (r >> shift & 255) as f32;
            let (sin, cos) = ((r & 15) as f32 * std::f32::consts::TAU / 16.).sin_cos();
            let out = fast * (0.1 + 0.0035294 * part(4));
            let speed = Vec3::new(cos * out, up, sin * out);
            self.add(at.with_y(SURFACE) + speed * (0.5 + 0.00196 * part(6)), speed, 20. + 0.05 * part(7));
        }
    }

    fn come_out(&mut self, from: Vec3, way: Vec3, stir: f32) {
        let mut slow = way.clamp_length_max(0.05);
        slow.y = slow.y.abs();
        for _ in 0..(10. * stir) as usize {
            let r = self.random.draw();
            let part = |shift: i32| (r >> shift & 255) as f32;
            let speed = slow * Vec3::new(0.2 + 0.0031372 * part(2), 0.2 + 0.0031372 * part(4), 0.2 + 0.0031372 * part(6));
            self.add(from + way * (0.0019607 * part(0)), speed, 20. + 0.05 * part(0));
        }
    }

    /// Where the drops are, and which picture each shows.
    pub fn pictures(&self) -> impl Iterator<Item = (Vec3, u32)> + '_ {
        self.drops.iter().map(|d| (d.at, PICTURES - 1 - d.life as u32))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_foot_splashes_going_in_and_coming_out_and_the_water_settles() {
        let mut drops = Drops::default();
        let dry = Vec3::new(0., 5., 0.);
        let mut most = 0;
        for y in [4.6, 4.5, 4.4, 4.25, 4.1, 4.05, 4.05, 4.05, 4.1, 4.4, 4.6, 4.8] {
            drops.step();
            drops.touch(0, [Vec3::new(1., y, 1.), dry, dry]);
            most = most.max(drops.pictures().count());
        }
        assert!(most >= 12, "{most}");
        for _ in 0..100 {
            assert!(drops.pictures().all(|(at, picture)| at.is_finite() && picture < PICTURES));
            drops.step();
        }
        assert_eq!(drops.pictures().count(), 0);
        drops.touch(1, [Vec3::new(9., 4.1, 0.); 3]);
        drops.touch(1, [Vec3::new(9., 4.05, 0.); 3]);
        assert_eq!(drops.pictures().count(), 0, "outside the pool");
    }
}
