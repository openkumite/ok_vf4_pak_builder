//! What moves over the city's roofs (`efc_nyc_light_ctrl` 0x27ea30, `_disp` 0x27de80): the buildings' lamps, the ring's
//! two red ones, and two helicopters whose search lights look for something.
use super::*;
use crate::rules::data::{Bank, Motion};
use std::f32::consts::PI;

/// The lamps by how they swell (`buil_guide_lump_a01`..`a04`; the fourth stay as they are), and the big red ones (`b01`).
const LAMPS: [&[[f32; 3]]; 4] = [
    &[
        [116.69, 10.26, 5.22],
        [106.07, 52.33, -83.11],
        [-274.58, 107.99, -23.08],
        [17.03, 55.53, 215.17],
        [-61.9, 29.91, -143.86],
        [-184.78, -6.09, 12.5],
        [-184.78, -6.09, 56.5],
        [-49.4, 29.91, -182.99],
        [-49.37, 29.91, -143.81],
        [85.4, 52.33, -116.46],
        [85.63, 52.33, -83.55],
        [123.25, 10.26, 29.95],
        [-274.58, 59.91, -23.08],
        [-252.42, 59.91, -61.59],
        [-252.42, 107.99, -61.59],
    ],
    &[
        [-217.66, 24.75, 4.71],
        [-221.83, 24.75, 28.35],
        [119.57, 17.84, 38.15],
        [-217.66, 66.91, 4.71],
        [-221.82, 66.91, 28.33],
        [130.76, 25.4, -68.32],
        [132.35, 41.55, -66.04],
        [124.37, 25.4, -44.02],
        [126.95, 41.55, -45.27],
        [119.26, 47.6, 38.5],
        [147.94, 17.84, 30.57],
    ],
    &[
        [226.0, 61.35, -12.6],
        [189.6, 107.89, -134.5],
        [-176.1, 107.58, 182.43],
        [-165.28, 107.58, 226.52],
        [-165.91, 107.58, 182.39],
        [-255.28, 33.79, -100.91],
        [-255.9, 33.79, -90.79],
        [189.6, 107.89, -91.23],
        [189.6, 59.75, -134.5],
        [226.0, 61.35, 10.7],
        [189.6, 59.75, -91.23],
        [228.3, 17.24, -40.05],
        [26.12, -2.67, -166.0],
        [26.12, 38.57, -166.0],
        [228.3, 17.24, -28.81],
    ],
    &[
        [-232.94, 66.91, -14.3],
        [-27.85, 61.53, 189.14],
        [170.9, 14.15, -97.73],
        [170.9, 14.15, -33.0],
        [-65.28, 17.41, -268.0],
        [140.23, 27.55, -39.5],
        [167.78, 80.07, -290.52],
        [167.63, 80.07, -241.86],
    ],
];
/// How far on the first three are in their three seconds.
const AHEAD: [u32; 3] = [0, 120, 45];
const RED: [[f32; 3]; 4] = [[6.88, 51.15, -418.9], [35.88, 51.15, -439.9], [-97.12, 51.15, -568.9], [-68.12, 51.15, -588.9]];

/// A flight is this long, then goes on from its frame 300 (the way in).
const FLIGHT: f32 = 1800.;
const ROUND: f32 = FLIGHT - 300.;

pub(super) struct City {
    /// both helicopters, then where each one's light looks
    flights: Vec<Motion>,
}

impl City {
    pub fn load(root: &Path, random: &mut Random) -> Result<Self> {
        let mut bank = Bank::load(root, "EP")?;
        let way = random.below(4) + 1;
        let names = ["HELI01", "HELI02", "HELISPOT01", "HELISPOT02"].map(|name| format!("{name}_0{way}"));
        let flights = names.iter().filter_map(|name| Some(bank.motions.swap_remove(bank.motions.iter().position(|m| m.name == *name)?))).collect();
        Ok(Self { flights })
    }

    pub fn puts(&self, clock: u32, old: bool, facing: &impl Fn(Vec3) -> Mat4, puts: &mut Vec<(u32, Mat4)>) {
        let lamp = |at: [f32; 3], scale: f32| facing(Vec3::from(at)) * Mat4::from_scale(Vec3::splat(scale));
        for (k, lamps) in LAMPS.iter().enumerate() {
            let scale = AHEAD.get(k).map_or(1., |ahead| swell(clock + ahead));
            puts.extend(lamps.iter().map(|&at| (0, lamp(at, scale))));
        }
        puts.extend(RED.iter().map(|&at| (1, lamp(at, 1.))));
        let (side, scale) = beacon(clock);
        let z = if old { 6. } else { 4. } * side;
        puts.extend([[6., 5.7, z], [-6., 5.7, -z]].map(|at| (if clock & 3 < 2 { 69 } else { 70 }, lamp(at, scale))));
        if let [first, second, spots @ ..] = &self.flights[..] {
            let frame = |start: u32| {
                let f = (start + clock) as f32;
                if f < FLIGHT {
                    f
                } else {
                    300. + (f - FLIGHT) % ROUND
                }
            };
            for (flight, start, spot) in [(first, 1, spots.first()), (second, 1500, spots.get(1))] {
                // (both lights go by the first one's frame, as in the game)
                let target = spot.map_or(Vec3::ZERO, |spot| at(spot, frame(1)).w_axis.truncate());
                helicopter(at(flight, frame(start)), target, clock, puts);
            }
        }
    }
}

/// Up for a second, a second there, down for a second (`nyc_glump_scale_*`).
fn swell(clock: u32) -> f32 {
    let t = (clock % 180) as f32;
    (t / 60.).min((180. - t) / 60.).min(1.)
}

/// The red lamps of two opposite corners: which two, and how bright (the light's own curve, two swells of 48 frames).
fn beacon(clock: u32) -> (f32, f32) {
    let t = (clock % 193) as f32 + 1.;
    let (side, top) = if t > 97. { (1., 146.) } else { (-1., 49.) };
    let near = (1. - (t - top).abs() / 48.).clamp(0., 1.);
    (side, 1.2 * near * near * (3. - 2. * near))
}

/// `mot_calc_stgefc_sub` 0x2a5540: a stage's motion is in tenths.
fn at(flight: &Motion, frame: f32) -> Mat4 {
    let [x, y, z, rx, ry, rz] = [0, 1, 2, 3, 4, 5].map(|axis| flight.ch.nodes.first().and_then(|n| n[axis].as_deref()).map_or(0., |keys| ok_vf4_converter::rig::eval_keys(keys, frame)));
    Mat4::from_translation(Vec3::new(x, y, z) * 0.1) * Mat4::from_rotation_z(rz) * Mat4::from_rotation_y(ry) * Mat4::from_rotation_x(rx)
}

/// `heli_put` 0x27e630.
fn helicopter(place: Mat4, target: Vec3, clock: u32, puts: &mut Vec<(u32, Mat4)>) {
    let shift = |y: f32, z: f32| Mat4::from_translation(Vec3::new(0., y, z));
    let turned = place * Mat4::from_rotation_y(PI);
    let body = place * shift(2.35, 0.25) * Mat4::from_rotation_y(PI);
    // (two of three frames turn further: the blades flicker)
    let blades = |step: u32| radians((step * clock + 0x2000 * (clock - clock / 3)).wrapping_neg() as i16);
    puts.push((71, body));
    puts.push((72, place * shift(2.35, 0.25) * Mat4::from_rotation_y(blades(0x20b6))));
    puts.push((76, place * shift(2.77, 14.3) * Mat4::from_rotation_x(blades(0x216c))));
    let to = (turned * shift(-2.55, 7.65)).inverse().transform_point3(target);
    let turret = turned * shift(-1.65, 7.65) * Mat4::from_rotation_y(to.x.atan2(to.z));
    let lamp = turret * shift(-0.9, 0.) * Mat4::from_rotation_x(-to.y.atan2(to.x.hypot(to.z)));
    let length = 0.6 * (target.distance(place.w_axis.truncate()) / 32.).min(1.);
    puts.extend([(73, turret), (75, lamp), (74, lamp * Mat4::from_scale(Vec3::new(1., 1., length)))]);
    // its own lamps, flat to the world's axes
    let mut blink = |group: u32, y: f32, z: f32, scale: [f32; 3]| puts.push((group, Mat4::from_translation(place.transform_point3(Vec3::new(0., y, z))) * Mat4::from_scale(scale.into())));
    let beat = clock % 90;
    if beat % 60 < 4 {
        blink(0, 2.85, 14.05, [2., 1., 1.]);
    }
    match beat {
        30..=32 => blink(1, -1.95, 4.75, [1., 0.3, 1.]),
        43..=45 => blink(1, -1.95, 4.75, [0.5, 0.15, 0.5]),
        _ => {}
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lamps_swell_and_a_light_points_at_its_target() {
        assert_eq!([0, 30, 90, 150, 180].map(swell), [0., 0.5, 1., 0.5, 0.]);
        assert!((beacon(48).1 - 1.2).abs() < 1e-5 && beacon(48).0 == -1. && beacon(145).0 == 1. && beacon(0).1 < 1e-5);
        let (place, target) = (Mat4::from_translation(Vec3::new(20., 60., -90.)) * Mat4::from_rotation_y(0.7), Vec3::new(-5., 4., 3.));
        let mut puts = Vec::new();
        helicopter(place, target, 7, &mut puts);
        let lamp = puts.iter().find(|p| p.0 == 75).unwrap().1;
        let to = lamp.inverse().transform_point3(target).normalize();
        assert!(to.z > 0.9999, "{to}");
    }
}
