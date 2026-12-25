//! The Great Wall's rain (`efc_rain_*` 0x2eb520): 80 drops falling round five points that move with the camera.
use glam::{Mat3, Quat, Vec3};

const NEAR: usize = 60;
const DROPS: usize = 80;
/// The five points in view space (0x581ca0; the view looks along -z).
const AROUND: [Vec3; 5] = [Vec3::new(0.0, 0.0, -2.5), Vec3::new(1.3, 0.0, -2.0), Vec3::new(-1.3, 0.0, -1.7), Vec3::new(1.0, 0.0, -4.0), Vec3::new(-1.0, 0.0, -4.2)];
/// A drop's triangle (0x581ce0 near, 0x581d10 far) and its picture's corners (0x581d40).
const STREAK: [(f32, f32); 2] = [(1.5, 0.0065), (0.91, 0.0078)];
pub const UV: [[f32; 2]; 3] = [[0.5, 0.0], [0.0, 0.7692], [1.0, 0.7692]];

struct Drop {
    home: Vec3,
    start: Vec3,
    weight: f32,
    shape: [Vec3; 3],
    at: Vec3,
    speed: Vec3,
}

pub struct Rain {
    drops: Vec<Drop>,
    random: u32,
}

impl Default for Rain {
    /// `DecideRainInitPos` 0x2ea640, `RainInitSub` 0x2eab60.
    fn default() -> Self {
        let mut rain = Self { drops: Vec::with_capacity(DROPS), random: 1 };
        for i in 0..DROPS {
            let near = i < NEAR;
            let (x, z, speed, weight) = if near { (1.9, (-1.3, 0.4), Vec3::new(0.0726, -1.791, -0.017), 0.7) } else { (5.1, (-5.9, -4.9), Vec3::new(0.0, -0.12, 0.0), 1.4) };
            let home = Vec3::new(rain.between(-x, x), rain.between(-3.0, 8.0), rain.between(z.0, z.1));
            let start = speed + Vec3::new(rain.between(-1.0, 1.0) * speed.x.abs() / 2.0, 0.0, rain.between(-1.0, 1.0) * speed.z.abs() / 2.0);
            let (length, width) = STREAK[usize::from(!near)];
            let turn = if near { Mat3::from_quat(Quat::from_rotation_arc(Vec3::NEG_Y, start.normalize())) } else { Mat3::IDENTITY };
            let shape = [Vec3::Y * length, Vec3::NEG_X * width, Vec3::X * width].map(|v| turn * v);
            rain.drops.push(Drop { home, start, weight, shape, at: Vec3::ZERO, speed: Vec3::ZERO });
        }
        for i in 0..DROPS {
            rain.again(i);
            rain.drops[i].at.y = 8.0 + rain.drops[i].home.y;
        }
        rain
    }
}

impl Rain {
    /// `efc_f_rand` 0x2781f0, spread over a range.
    fn between(&mut self, low: f32, high: f32) -> f32 {
        self.random = self.random.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
        low + (high - low) * (self.random >> 16 & 0x7fff) as f32 / 32768.0
    }

    fn again(&mut self, i: usize) {
        let at = Vec3::new(self.between(-0.1, 0.1), self.between(5.0, 9.0), self.between(-0.1, 0.1));
        let d = &mut self.drops[i];
        d.at = at + d.home.with_y(0.0);
        d.speed = d.start;
    }

    /// `RainCtrl` 0x2ea420.
    pub fn step(&mut self) {
        for i in 0..self.drops.len() {
            if self.drops[i].at.y <= -3.0 {
                self.again(i);
            } else {
                let d = &mut self.drops[i];
                d.speed.y -= 0.00351 * d.weight;
                d.at += d.speed;
            }
        }
    }

    /// Every drop's three corners in the world (`RainDisp` 0x2ea370: at each point, turned by the camera's yaw alone).
    pub fn corners(&self, eye: Vec3, target: Vec3) -> impl Iterator<Item = Vec3> + '_ {
        let ahead = (target - eye).normalize_or(Vec3::NEG_Z);
        let right = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        let view = Mat3::from_cols(right, right.cross(ahead), -ahead);
        let level = Mat3::from_cols(right, Vec3::Y, right.cross(Vec3::Y));
        AROUND.into_iter().flat_map(move |p| {
            let middle = eye + view * p;
            self.drops.iter().flat_map(move |d| d.shape.map(|corner| middle + level * (d.at + corner)))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn drops_fall_past_the_camera_and_start_again_above_it() {
        let mut rain = Rain::default();
        let (eye, target) = (Vec3::new(5.0, 13.5, 0.0), Vec3::new(0.0, 13.5, 0.0));
        for _ in 0..200 {
            let before: Vec<f32> = rain.drops.iter().map(|d| d.at.y).collect();
            rain.step();
            for (d, y) in rain.drops.iter().zip(before) {
                assert!(d.at.y < y || (y <= -3.0 && (5.0..=9.0).contains(&d.at.y)));
            }
        }
        let corners: Vec<Vec3> = rain.corners(eye, target).collect();
        assert_eq!(corners.len(), 5 * DROPS * 3);
        // all of it lies on the side the camera looks at, and a streak trails above its drop
        assert!(corners.iter().all(|c| c.x < eye.x + 0.6));
        assert!(corners.chunks(3).all(|t| t[0].y > t[1].y));
    }
}
