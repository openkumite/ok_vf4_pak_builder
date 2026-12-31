//! Native secondary-bone simulation using the retail osage chain definitions.
//! Fixed 60 Hz, separate from combat collision; snapshots include its state.
use super::data::Joint;
use anyhow::{ensure, Context as _, Result};
use glam::{Mat4, Vec3};
use serde::Deserialize;

#[derive(Deserialize)]
struct Root {
    joint: String,
    position: [f32; 3],
    angles: [i16; 3],
}
#[derive(Deserialize)]
struct JointData {
    joint: String,
    length: f32,
    pull: f32,
    drag: f32,
    gravity: f32,
    limits: [i16; 2],
    rest_angles: [i16; 2],
    colliders: Vec<ColliderData>,
}
#[derive(Deserialize)]
struct ColliderData {
    shape: String,
    joint: String,
    position: [f32; 3],
    radius: f32,
    from: f32,
    to: f32,
}
#[derive(Deserialize)]
struct ChainData {
    root: Root,
    joints: Vec<JointData>,
}
pub struct Link {
    pub joint: usize,
    pub length: f32,
    pull: f32,
    drag: f32,
    gravity: f32,
    limits: [i16; 2],
    rest_angles: [i16; 2],
    colliders: Vec<Collider>,
}
/// A ball, or a round-ended cylinder along `axis`, on a joint: a link's end stays out of it.
struct Collider {
    joint: usize,
    from: Vec3,
    axis: Vec3,
    radius: f32,
}
impl Collider {
    /// Whether the link from `parent` to `p` runs through the shape, its ends on opposite sides.
    fn pierced(&self, posed: &[Mat4], p: Vec3, parent: Vec3) -> bool {
        let Some(m) = posed.get(self.joint) else { return false };
        let (from, axis) = (m.transform_point3(self.from), m.transform_vector3(self.axis));
        let along = |q: Vec3| (q - from).dot(axis) / axis.length_squared().max(1e-9);
        let side = |q: Vec3| q - from - axis * along(q).clamp(0.0, 1.0);
        let (a, b) = (side(parent), side(p));
        let near = a + (b - a) * (a.dot(a - b) / (b - a).length_squared().max(1e-9)).clamp(0.0, 1.0);
        a.dot(b) < 0.0 && near.length() < self.radius && (self.axis == Vec3::ZERO || (0.0..=1.0).contains(&along(p)))
    }
    fn push(&self, posed: &[Mat4], p: &mut Vec3, away: Vec3) {
        let Some(m) = posed.get(self.joint) else { return };
        let (from, axis) = (m.transform_point3(self.from), m.transform_vector3(self.axis));
        let along = (*p - from).dot(axis) / axis.length_squared().max(1e-9);
        let centre = from + axis * along.clamp(0.0, 1.0);
        let side = *p - centre;
        if side.length_squared() < self.radius * self.radius {
            *p = centre + side.normalize_or(away) * self.radius;
        }
    }
}
pub struct Chain {
    pub root: usize,
    pub offset: Mat4,
    pub links: Vec<Link>,
}
#[derive(Default)]
pub struct Rig {
    pub chains: Vec<Chain>,
    gravity: f32,
}
impl Rig {
    pub fn load(root: &std::path::Path, code: &str, joints: &[Joint]) -> Result<Self> {
        let file = root.join("gameplay/secondary.json");
        if !kumite_fs::exists(&file) {
            return Ok(Self::default());
        }
        let value: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&file)?)?;
        ensure!(value["format"] == "vf4evo_secondary", "unknown secondary motion format");
        let data = value["costumes"].get(code).with_context(|| format!("no hair and cloth for costume {code}"))?;
        let data: Vec<ChainData> = serde_json::from_value(data.clone())?;
        ensure!(data.len() <= 64, "too many secondary chains");
        let mut chains = Vec::new();
        for chain in data {
            let Some(root) = joints.iter().position(|j| j.name == chain.root.joint) else { continue };
            ensure!(chain.root.position.iter().all(|v| v.is_finite() && v.abs() < 10.0), "invalid secondary root");
            let a = chain.root.angles.map(|v| v as f32 * std::f32::consts::TAU / 65536.0);
            let offset = Mat4::from_translation(chain.root.position.into()) * Mat4::from_rotation_z(a[2]) * Mat4::from_rotation_y(a[1]) * Mat4::from_rotation_x(a[0]);
            let mut links = Vec::new();
            for link in chain.joints {
                let Some(joint) = joints.iter().position(|j| j.name == link.joint) else {
                    links.clear();
                    break;
                };
                ensure!(
                    link.length.is_finite()
                        && (0.001..2.0).contains(&link.length)
                        && link.pull.is_finite()
                        && link.pull.abs() < 1024.0
                        && [link.drag, link.gravity].iter().all(|v| v.is_finite() && v.abs() < 10.0),
                    "invalid secondary link"
                );
                ensure!((0..=3).contains(&link.limits[0]) && link.limits[1] >= 0, "invalid secondary axis constraint");
                let mut colliders = Vec::new();
                for c in link.colliders {
                    ensure!(c.position.iter().chain([&c.radius, &c.from, &c.to]).all(|v| v.is_finite() && v.abs() < 10.0), "invalid secondary collider");
                    let along = match c.shape.as_str() {
                        "ball" => Vec3::ZERO,
                        "x" => Vec3::X,
                        "y" => Vec3::Y,
                        "z" => Vec3::Z,
                        other => anyhow::bail!("unknown secondary collider {other}"),
                    };
                    let Some(joint) = joints.iter().position(|j| j.name == c.joint) else { continue };
                    colliders.push(Collider { joint, from: Vec3::from(c.position) + along * c.from, axis: along * (c.to - c.from), radius: c.radius });
                }
                links.push(Link { joint, length: link.length, pull: link.pull, drag: link.drag.max(0.0), gravity: link.gravity, limits: link.limits, rest_angles: link.rest_angles, colliders });
            }
            if !links.is_empty() {
                chains.push(Chain { root, offset, links });
            }
        }
        let gravity = value["gravity"].as_f64().unwrap_or(0.003) as f32;
        ensure!(gravity.is_finite() && (0.0..0.1).contains(&gravity), "invalid secondary gravity");
        Ok(Self { chains, gravity })
    }
}
#[derive(Clone, Debug, Default)]
struct ChainState {
    tips: Vec<Vec3>,
    velocity: Vec<Vec3>,
    worlds: Vec<Mat4>,
    anchor: Vec3,
}
#[derive(Clone, Debug, Default)]
pub struct State {
    chains: Vec<ChainState>,
    frame: Option<u64>,
}
impl State {
    pub fn step(&mut self, rig: &Rig, posed: &[Mat4], floor: f32, frame: u64) {
        if self.frame == Some(frame) {
            return;
        }
        let discontinuity = self.frame.is_some_and(|old| frame != old + 1);
        self.frame = Some(frame);
        self.chains.resize_with(rig.chains.len(), ChainState::default);
        for (data, state) in rig.chains.iter().zip(&mut self.chains) {
            let root = posed[data.root] * data.offset;
            let anchor = root.w_axis.truncate();
            let reset = discontinuity || state.tips.len() != data.links.len() || state.anchor.distance_squared(anchor) > 4.0;
            if reset {
                state.tips.clear();
                let mut p = anchor;
                for link in &data.links {
                    let [y, z] = link.rest_angles.map(short_angle);
                    p += root.transform_vector3((Mat4::from_rotation_z(z) * Mat4::from_rotation_y(y)).x_axis.truncate()) * link.length;
                    state.tips.push(p);
                }
                state.velocity = vec![Vec3::ZERO; data.links.len()];
                state.worlds = vec![Mat4::IDENTITY; data.links.len()];
            }
            // The damping below works against the body, not the air: a stance's bounce must not build up into swings.
            let carried = if reset { Vec3::ZERO } else { anchor - state.anchor };
            state.anchor = anchor;
            let before = state.tips.clone();
            for (i, link) in data.links.iter().enumerate() {
                state.tips[i] += state.velocity[i] + root.x_axis.truncate() * link.pull;
            }
            // Bounded position constraints keep links together through kicks,
            // knockdowns and throws. The anchor never leaves the authored body joint.
            for _ in 0..6 {
                let mut parent = anchor;
                for (i, link) in data.links.iter().enumerate() {
                    let p = &mut state.tips[i];
                    *p = parent + (*p - parent).normalize_or(root.x_axis.truncate()) * link.length;
                    for c in &link.colliders {
                        let away = (*p - parent).normalize_or(Vec3::Y);
                        // (ends alone would let a lock hang through the head and across the face)
                        if c.pierced(posed, *p, parent) {
                            let middle = (*p + parent) * 0.5;
                            let mut out = middle;
                            c.push(posed, &mut out, away);
                            *p += (out - middle) * 0.5;
                        }
                        c.push(posed, p, away);
                    }
                    p.y = p.y.max(floor + 0.005);
                    parent = *p;
                }
                // Shared chain tension also corrects the parent when a distal
                // contact pulls it away; the subsequent forward pass pins its root.
                for i in (1..data.links.len()).rev() {
                    let delta = state.tips[i] - state.tips[i - 1];
                    state.tips[i - 1] = state.tips[i] - delta.normalize_or(root.x_axis.truncate()) * data.links[i].length;
                }
            }
            let mut parent = anchor;
            let mut basis = root;
            for (i, link) in data.links.iter().enumerate() {
                let local = basis.inverse().transform_vector3(state.tips[i] - parent);
                basis *= axis_rotation(local, link.limits);
                let direction = basis.x_axis.truncate().normalize_or(Vec3::X);
                // Exact link lengths take precedence over an impossible contact
                // (e.g. a short attached link starting inside a body sphere).
                state.tips[i] = parent + direction * link.length;
                basis.w_axis = parent.extend(1.0);
                state.worlds[i] = basis;
                // PBD correction is not physical momentum: without numerical
                // damping zero-drag source links keep whipping after the
                // body stops. Keep authored stiffness
                // and limits; bound velocity relative to each segment's length.
                state.velocity[i] = (carried + (state.tips[i] - before[i] - carried) / (1.0 + link.drag + 0.18)).clamp_length_max((link.length * 0.35).min(0.15));
                state.velocity[i].y -= rig.gravity + link.gravity;
                parent = state.tips[i];
            }
        }
    }
    pub fn apply(&self, rig: &Rig, posed: &mut [Mat4]) {
        for (data, state) in rig.chains.iter().zip(&self.chains) {
            for (link, world) in data.links.iter().zip(&state.worlds) {
                posed[link.joint] = *world;
            }
        }
    }
}

fn short_angle(value: i16) -> f32 {
    value as f32 * std::f32::consts::TAU / 65536.0
}
// make_axis_matrix3 (0x2b55e0): the first short selects the rotation
// axes/order; the second clamps both angles, with zero meaning unrestricted.
fn axis_rotation(local: Vec3, limits: [i16; 2]) -> Mat4 {
    let clamp = |a: f32| if limits[1] > 0 { a.clamp(-short_angle(limits[1]), short_angle(limits[1])) } else { a };
    let yaw = clamp((-local.z).atan2(local.x));
    let pitch = clamp(local.y.atan2(local.x.hypot(local.z)));
    match limits[0] {
        1 => Mat4::from_rotation_z(clamp(local.y.atan2(local.x))) * Mat4::from_rotation_y(clamp((-local.z).atan2(local.x.hypot(local.y)))),
        2 => Mat4::from_rotation_y(yaw),
        3 => Mat4::from_rotation_z(clamp(local.y.atan2(local.x))),
        _ => Mat4::from_rotation_y(yaw) * Mat4::from_rotation_z(pitch),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn hair_and_cloth_settle_after_the_body_stops() {
        for (links, pull) in [(8, 0.018), (2, 0.0)] {
            settles(links, pull);
        }
    }
    fn settles(links: usize, pull: f32) {
        let rig = Rig {
            chains: vec![Chain {
                root: 0,
                offset: Mat4::from_rotation_z(0.6),
                links: (1..=links)
                    .map(|joint| Link { joint, length: 0.085, pull: (pull - joint as f32 * 0.002).max(0.0), drag: 0.0, gravity: 0.0, limits: [0, 0], rest_angles: [0, 0], colliders: Vec::new() })
                    .collect(),
            }],
            gravity: f32::from_bits(0x3b443e72),
        };
        let mut state = State::default();
        let mut pose = vec![Mat4::IDENTITY; 9];
        let mut previous = Vec3::ZERO;
        let mut residual = 0.0f32;
        let mut moving = 0.0f32;
        for frame in 0..480 {
            let x = if frame < 120 { (frame as f32 * 0.12).sin() * 0.2 } else { 0.0 };
            pose[0] = Mat4::from_translation(Vec3::new(x, 2.0, 0.0));
            state.step(&rig, &pose, 0.0, frame);
            let tip = state.chains[0].tips[links - 1];
            if (30..120).contains(&frame) {
                moving = moving.max(tip.distance(previous));
            }
            if frame >= 360 {
                residual = residual.max(tip.distance(previous));
            }
            previous = tip;
        }
        eprintln!("{links} links: moving={moving}, settled={residual}");
        assert!(moving > 0.002, "it must retain visible motion");
        assert!(residual < 0.002, "a still body must not leave it whipping: {residual}");
    }

    #[test]
    fn authored_axis_constraints_preserve_rotation_order_and_limits() {
        let local = Vec3::new(0.2, 0.7, -0.6);
        for mode in 0..4 {
            let matrix = axis_rotation(local, [mode, 2048]);
            let d = matrix.x_axis.truncate();
            assert!((matrix.determinant() - 1.0).abs() < 0.00001);
            assert!(d.x > 0.96);
            if mode == 2 {
                assert!(d.y.abs() < 0.00001);
            }
            if mode == 3 {
                assert!(d.z.abs() < 0.00001);
            }
        }
        for mode in [0, 1] {
            assert!(axis_rotation(local, [mode, 0]).x_axis.truncate().abs_diff_eq(local.normalize(), 0.00001));
        }
    }

    #[test]
    fn a_link_stays_out_of_its_own_shapes() {
        // (a cord behind the hips: hanging, it would end inside both the waist's cylinder and the ball below it)
        let shape = |from: Vec3, axis: Vec3, radius: f32| Collider { joint: 0, from, axis, radius };
        let link = |joint| Link {
            joint,
            length: 0.11,
            pull: 0.,
            drag: 0.,
            gravity: 0.,
            limits: [0, 0],
            rest_angles: [0, 0],
            colliders: vec![shape(Vec3::Y * -0.3, Vec3::Y * 1.3, 0.18), shape(Vec3::Y * -0.2, Vec3::ZERO, 0.27)],
        };
        let offset = Mat4::from_translation(Vec3::new(0.0, -0.12, 0.18)) * Mat4::from_rotation_z(-std::f32::consts::FRAC_PI_2);
        let rig = Rig { chains: vec![Chain { root: 0, offset, links: vec![link(1), link(2)] }], gravity: 0.003 };
        let mut state = State::default();
        let hips = Vec3::Y * 1.1;
        for frame in 0..120 {
            state.step(&rig, &[Mat4::from_translation(hips)], 0., frame);
        }
        let tip = state.chains[0].tips[1] - hips;
        assert!(tip.distance(Vec3::Y * -0.2) > 0.265 && tip.y < -0.12, "{tip}");
    }

    /// Vanessa, whose locks hang from inside the shape of her head, turns round while she enters.
    #[test]
    fn long_hair_stays_out_of_the_face() {
        let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
        let s = crate::rules::setup(std::path::Path::new(&root), ["BLK", "LAU"], "TRA1").unwrap();
        let joint = |n: &str| s.fighters[0].joints.iter().position(|j| j.name == n).unwrap();
        let (head, locks) = (joint("j_kubi"), [10, 13, 16, 19, 22].map(|k| [0, 1, 2].map(|i| joint(&format!("j_ex_{}", k + i)))));
        let (mut across, mut all) = (0, 0);
        for seed in 1..=6 {
            let mut fight = crate::rules::fight::Fight::new(&s);
            fight.enter(&s, [true, false], seed);
            while fight.entrance.is_some() {
                fight.step(&s, [Default::default(); 2]);
                let pose = s.pose(0, &fight.f[0]);
                let face = pose[head].inverse();
                let hit = |p: Vec3| (0.05..0.25).contains(&p.x) && p.y.abs() < 0.08 && (-0.02..0.13).contains(&p.z);
                across += usize::from(locks.iter().flatten().any(|&k| [0.03, 0.08, 0.13, 0.18].iter().any(|&x| hit(face.transform_point3(pose[k].transform_point3(Vec3::X * x))))));
                all += 1;
            }
        }
        assert!(all > 1000 && across * 50 < all, "{across} of {all}");
    }

    #[test]
    fn chains_keep_lengths_anchor_and_snapshot_state() {
        let rig = Rig {
            chains: vec![Chain {
                root: 0,
                offset: Mat4::IDENTITY,
                links: (1..=8).map(|joint| Link { joint, length: 0.1, pull: 0.003, drag: 0.08, gravity: 0.0, limits: [0, 0], rest_angles: [0, 0], colliders: Vec::new() }).collect(),
            }],
            gravity: 0.003,
        };
        let mut state = State::default();
        let mut pose = vec![Mat4::IDENTITY; 9];
        let mut max_lag = 0.0f32;
        for frame in 0..1200 {
            let anchor = Vec3::new((frame as f32 * 0.04).sin() * 0.4, 2.0, 0.0);
            pose[0] = Mat4::from_translation(anchor);
            state.step(&rig, &pose, 0.0, frame);
            let points = &state.chains[0].tips;
            let mut parent = anchor;
            for p in points {
                assert!(p.is_finite());
                assert!((p.distance(parent) - 0.1).abs() < 0.00001);
                parent = *p;
            }
            max_lag = max_lag.max((points[7].x - anchor.x - 0.8).abs());
            assert!(state.chains[0].worlds[0].w_axis.truncate().abs_diff_eq(anchor, 0.00001));
        }
        assert!(max_lag > 0.05);
        let frozen = state.chains[0].tips.clone();
        state.step(&rig, &pose, 0.0, 1199);
        assert_eq!(state.chains[0].tips, frozen, "repeated rendering must not advance dynamics");
        let mut restored = state.clone();
        state.step(&rig, &pose, 0.0, 1200);
        restored.step(&rig, &pose, 0.0, 1200);
        assert_eq!(state.chains[0].tips, restored.chains[0].tips);
        pose[0] = Mat4::from_translation(Vec3::new(100.0, 2.0, 0.0));
        state.step(&rig, &pose, 0.0, 1201);
        assert!(state.chains[0].tips.iter().all(|p| p.distance(Vec3::new(100.0, 2.0, 0.0)) <= 0.801));
    }
}
