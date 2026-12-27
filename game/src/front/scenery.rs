//! The objects of a stage's effect model that move around the ring (`eobj_put` of the `efc_*_disp` routines): birds and
//! fish, ships, flags, flames, the audience, leaves, and the dust and water fighters throw up.
use super::*;
use crate::rules::drops::{Drops, PICTURES};
use crate::rules::leaves::Leaves;
use crate::rules::wildlife::{self as wild, placed, radians, Follower, Manner, Random, Roamer};
use crate::rules::MAX_PLAYERS;
use std::collections::HashMap;

mod audience;
mod city;

/// How many frames birds and fish have, how a cluster's copies lie (tenths across and up).
const BIRD: u32 = 32;
const FISH: u32 = 40;
/// Each fish's first shape.
const FISHES: [u32; 8] = [108, 148, 188, 228, 268, 495, 535, 575];

pub(super) struct Scenery {
    groups: HashMap<u32, Vec<Shape>>,
    heaps: Vec<Heap>,
    code: String,
    floor: f32,
    clock: u32,
    random: Random,
    followers: Vec<Follower>,
    roamers: Vec<Roamer>,
    /// fish live here, else birds
    water: bool,
    clusters: Vec<Vec<(Vec3, u32)>>,
    /// a random start per object of the stage's own list
    phases: [u32; 32],
    fan: (i16, i16),
    /// the shark's and the turtle's fins, and whether they go up
    fins: [(i16, bool); 2],
    roll: i16,
    dolphin: Dolphin,
    /// the last picture's eye and what it looked at
    look: [Vec3; 2],
    bubbles: Vec<(Vec3, u32)>,
    /// footprints of dust: where, their size and age
    steps: Vec<(Vec3, f32, u32)>,
    falls: Vec<(Vec3, u32)>,
    breath: Vec<(Vec3, u32)>,
    seats: [Seat; MAX_PLAYERS],
    leaves: Option<(Leaves, Heap, Heap)>,
    drops: Option<Drops>,
    audience: Vec<audience::Person>,
    city: Option<city::City>,
    /// the old arena's sky: which of its four
    sky: usize,
}

#[derive(Clone, Copy, Default)]
struct Seat {
    last: Option<[Vec3; 3]>,
    /// two frames ago, for the leaves' wind
    earlier: Option<[Vec3; 3]>,
    seen: u32,
    wait: u32,
    /// in the air or standing: a fall may follow
    up: bool,
    breath: u32,
}

/// One part of a group, its triangles for the heap of its picture.
struct Shape {
    heap: usize,
    vertices: Vec<StaticVertex>,
}

/// What wears one picture this frame.
struct Heap {
    texture: Arc<crate::gpu::Texture>,
    blend: u8,
    vertices: Vec<StaticVertex>,
    mesh: Option<StaticMesh>,
    /// the mesh's size
    room: usize,
}

const NOTHING: StaticVertex = StaticVertex { pos: [0.0; 3], uv: [0.0; 2], color: [0.0; 4], cell: [0.0; 4], normal: [0.0; 4] };

impl Heap {
    fn new(texture: Arc<crate::gpu::Texture>, blend: u8) -> Self {
        Self { texture, blend, vertices: Vec::new(), mesh: None, room: 0 }
    }
    fn update(&mut self, r: &Renderer) {
        let used = self.vertices.len();
        if used > self.room {
            self.room = (used.next_power_of_two() / 3 + 1) * 3;
            self.mesh = None;
        }
        if self.room == 0 {
            return;
        }
        self.vertices.resize(self.room, NOTHING);
        match &mut self.mesh {
            Some(mesh) => r.update_mesh(mesh, &self.vertices),
            None => {
                let mesh = r.dynamic_mesh(&self.vertices, &(0..self.room as u32).collect::<Vec<_>>(), self.texture.clone());
                self.mesh = Some(if self.blend == 0 { mesh } else { mesh.blended(self.blend) });
            }
        }
        self.vertices.clear();
    }
}

/// The stages whose effect models this module draws, by the model.
fn model_of(code: &str) -> Option<&'static str> {
    Some(match code {
        "CAV" | "CAV_OLD" => "cav",
        "ARE" | "ARE_OLD" => "are",
        "DJO_OLD" => "djo",
        "GDN" | "GDN_OLD" => "gdn",
        "NOH" => "noh",
        "HBR" | "HBR_OLD" => "hbr",
        "CAS" | "CAS_OLD" => "cas",
        "UMI" | "UMI_OLD" => "umi",
        "SUI" | "SUI_OLD" => "sui",
        "YAM" | "YAM_OLD" => "yam",
        "NYC" | "NYC_OLD" => "nyc",
        "WAV" => "wav",
        _ => return None,
    })
}

/// The harbour's ships (`hbr_ship_param`): yaw, place.
const SHIPS: [(i16, [f32; 3]); 10] = [
    (19114, [31.93, 3.2, 15.395]),
    (-2730, [19., 3., 18.]),
    (-1456, [2.6, 3., 18.9]),
    (0, [-2.9, 3., 18.8]),
    (2730, [-13.6, 3., 19.]),
    (13653, [28., 3.2, -6.]),
    (-30037, [19., 3., -18.]),
    (-31311, [7.8, 3., -18.]),
    (-32768, [2.3, 3., -18.]),
    (30037, [-18.3, 3., -18.]),
];
/// How far a turn a ship's, or the seaplane's, heave, roll and pitch go a frame.
const SWELL: [u32; 3] = [512, 576, 448];
/// The old castle's flags: place, yaw, first shape.
const FLAGS: [([f32; 3], i16, u32); 8] = [
    ([18., 12., -2.], -2048, 0),
    ([18., 12., -5.], -2048, 4),
    ([17.5, 12., -34.5], -2048, 19),
    ([15., 12., -37.], -2048, 12),
    ([-16., 10., -31.], 0, 26),
    ([-9., 10., -31.], -2048, 44),
    ([-16., 10., -24.], -2048, 36),
    ([-9., 10., -24.], -2048, 50),
];
const TORCHES: [[f32; 3]; 9] =
    [[-9.2, 3.4, -9.2], [9.2, 3.4, -9.2], [-9.2, 3.4, 9.2], [9.2, 3.4, 9.2], [-4.84, 2.9, -15.042], [13.2, 0.5, -61.], [11.5, 0.1, -64.5], [-10.8, 1.5, -66.2], [-12.2, 1.5, -61.]];
/// The old dojo's four skies, and their fog: colour, near, far, how much at most.
type Fog = Option<([f32; 3], [f32; 3])>;
const SKIES: [(u32, Fog); 4] = [(134, Some(([0.949, 1., 1.], [30., 115., 0.3]))), (135, None), (137, Some(([1., 0., 0.], [20., 100., 0.1]))), (136, Some(([0., 0.502, 1.], [10., 15., 0.2])))];

impl Scenery {
    pub fn load(r: &Renderer, root: &Path, code: &str, floor: f32, light: Option<&crate::gpu::StageLight>) -> Result<Option<Self>> {
        let Some(name) = model_of(code) else { return Ok(None) };
        // (an old arena has its own model, in a pack converted since 2026-12-27; only that has the castle's flags)
        let first: &[&str] = match code {
            "CAS_OLD" => &["ef"],
            _ if code.ends_with("_OLD") => &["ef", "evoef"],
            _ => &["evoef"],
        };
        let Some(bytes) = first.iter().find_map(|first| kumite_fs::read(&root.join(format!("stages/effects/{first}_{name}.glb"))).ok()) else {
            crate::note!("The VF4 pack has no effects of {code}. Convert the disc again to see them.");
            return Ok(None);
        };
        let model = Model::from_glb(&bytes)?;
        let mut heaps: Vec<Heap> = Vec::new();
        let mut pictures: HashMap<(usize, u8, [u32; 4]), usize> = HashMap::new();
        let mut groups: HashMap<u32, Vec<Shape>> = HashMap::new();
        for p in &model.parts {
            let Some(group) = p.display.filter(|&g| moves(code, g)) else { continue };
            let blend = match p.blend {
                Blend::Add => 1,
                Blend::Blend => 3,
                Blend::Opaque | Blend::Cut => 0,
            };
            let key = (p.texture.as_ref().map_or(0, |t| Arc::as_ptr(t) as usize), blend, p.color.map(f32::to_bits));
            let heap = *pictures.entry(key).or_insert_with(|| {
                heaps.push(Heap::new(texture(r, p), blend));
                heaps.len() - 1
            });
            let fogged = if p.display_flags & 0x200_0000 == 0 { 16.0 } else { 0.0 };
            // shortcut: lit as the model lies, not as it turns; relight in `put` if a turning one shows it
            let corner = |&i: &u32| {
                let v = &p.vertices[i as usize];
                let color = lit_stage_color(p.colors[i as usize], Vec3::from(v.normal), p, light);
                StaticVertex { pos: v.pos, uv: v.uv, color, cell: [0.0; 4], normal: [0.0, 0.0, 0.0, fogged] }
            };
            groups.entry(group).or_default().push(Shape { heap, vertices: p.indices.iter().map(corner).collect() });
        }
        let mut random = Random((kumite_sdk::now() as u32) | 1);
        let water = name == "sui";
        let old = code.ends_with("_OLD");
        let mut followers = match name {
            // (`efc_dbg_bird_divide`: half of the birds)
            "yam" => wild::followers(wild::BIRD_INITDATA, false, 2, &mut random),
            "sui" => wild::followers(if old { wild::FISH_INITDATA_OLD } else { wild::FISH_INITDATA }, true, 1, &mut random),
            _ => Vec::new(),
        };
        if water {
            let own = if old { [wild::SAME_INITDATA_OLD, wild::TAKO_INITDATA_OLD, wild::KAME_INITDATA_OLD] } else { [wild::SAME_INITDATA, wild::TAKO_INITDATA, wild::KAME_INITDATA] };
            for (k, rows) in own.into_iter().enumerate() {
                let mut one = Follower::new(&rows[0], 0, true, &mut random);
                one.kind = OWN + k as u8;
                followers.push(one);
            }
        }
        let leaves = Leaves::new(code).and_then(|leaves| {
            let [picture, shadow] = if name == "noh" { [0, 2] } else { [110, 112] };
            let part = |g| model.parts.iter().find(|p| p.display == Some(g));
            Some((leaves, Heap::new(texture(r, part(picture)?), 3), Heap::new(texture(r, part(shadow)?), 3)))
        });
        static SKY: std::sync::atomic::AtomicUsize = std::sync::atomic::AtomicUsize::new(0);
        let sky = if code == "DJO_OLD" { SKY.fetch_add(1, std::sync::atomic::Ordering::Relaxed) % SKIES.len() } else { 0 };
        Ok(Some(Self {
            groups,
            heaps,
            floor,
            clock: 0,
            followers,
            roamers: roamers(code, &mut random),
            water,
            clusters: clusters(water, name == "umi", &mut random),
            phases: std::array::from_fn(|_| random.draw() as u32),
            fan: (0, 0x80),
            fins: [(0, true); 2],
            roll: ((random.draw() & 0x1fff) - 0x1000) as i16,
            dolphin: Dolphin::default(),
            look: [Vec3::new(0., 5., 9.), Vec3::Y * 5.],
            bubbles: Vec::new(),
            steps: Vec::new(),
            falls: Vec::new(),
            breath: Vec::new(),
            seats: Default::default(),
            leaves,
            drops: (code == "WAV").then(Drops::default),
            audience: audience::people(code, &mut random),
            city: if name == "nyc" { Some(city::City::load(root, &mut random)?) } else { None },
            random,
            sky,
            code: code.to_string(),
        }))
    }

    /// The fog that goes with the sky of this fight.
    pub fn fog(&self) -> Option<Fog> {
        (self.code == "DJO_OLD").then(|| SKIES[self.sky].1.map(|(colour, [near, far, most])| (colour, fog_range(near, far, most))))
    }

    pub fn step(&mut self) {
        self.clock += 1;
        self.followers.iter_mut().for_each(Follower::step);
        for one in &mut self.roamers {
            one.step(&mut self.random);
        }
        if let Some((leaves, ..)) = &mut self.leaves {
            leaves.step();
        }
        if let Some(drops) = &mut self.drops {
            drops.step();
        }
        for person in &mut self.audience {
            person.step(&mut self.random);
        }
        let (turn, speed) = &mut self.fan;
        *turn = turn.wrapping_sub(*speed);
        *speed = (*speed + (*turn & 0xf)).clamp(-0x200, 0x200);
        // (the shark's fins beat between -0x1000 and 0x1200, the turtle's too, slower down than up)
        for ((arm, up), [rise, sink]) in self.fins.iter_mut().zip([[0x50, 0x40], [0x40, 0x80]]) {
            *arm += if *up { rise } else { -sink };
            if *arm >= 0x1200 || *arm <= -0x1000 {
                *up = *arm < 0;
            }
        }
        if self.water {
            self.bubble();
        }
        if self.code == "SUI" {
            let hips = [0, 1].map(|k| self.seats[k].last.map(|p| p[2]));
            self.dolphin.step(self.look, hips, &mut self.random);
        }
        age(&mut self.steps, 21, |s| &mut s.2);
        age(&mut self.falls, 64, |s| &mut s.1);
        age(&mut self.breath, 42, |s| &mut s.1);
    }

    fn bubble(&mut self) {
        let every = if self.code == "SUI" { 0x40 } else { 0x10 };
        for (at, age) in &mut self.bubbles {
            at.y += 0.03;
            *age += 1;
        }
        self.bubbles.retain(|(at, _)| at.y < 16.0);
        let r = &mut self.random;
        if self.bubbles.len() < 50 && r.below(every) == 0 {
            let mut some = |range: i32, least: i32| (r.below(range) + least) as f32 * 0.1;
            let (x, z) = if some(356, 0) < 19.6 { (some(245, -55), some(80, -200)) } else { (some(50, 140), some(320, -120)) };
            self.bubbles.push((Vec3::new(x, 0.0, z), 0));
        }
    }

    /// A fighter's feet and hips, while they stand or lie on the floor.
    pub fn touch(&mut self, seat: usize, points: [Vec3; 3]) {
        let s = &mut self.seats[seat];
        // (absent since: they were in the air)
        let left = self.clock.wrapping_sub(s.seen) > 1;
        s.seen = self.clock;
        let last = if left { None } else { s.last };
        if let Some((leaves, ..)) = &mut self.leaves {
            // (`efc_leaf_ctrl` waits three seconds, then looks at one fighter a frame)
            if self.clock > 180 && self.clock as usize % 2 == seat % 2 {
                if let Some(earlier) = s.earlier.filter(|_| !left) {
                    for (from, to) in earlier.into_iter().zip(points) {
                        leaves.blow(from, to);
                    }
                }
                s.earlier = Some(points);
            }
        }
        if let Some(drops) = &mut self.drops {
            drops.touch(seat, points);
        }
        let hips = points[2].y - self.floor;
        if left || hips > 0.45 {
            s.up = true;
        } else if s.up && hips < 0.3 {
            s.up = false;
            if dust(&self.code).is_some() {
                self.falls.push((points[2].with_y(self.floor), 0));
            }
        }
        s.wait = s.wait.saturating_sub(1);
        if s.wait == 0
            && prints(&self.code).is_some()
            && let Some(last) = last
        {
            for (from, to) in last.into_iter().zip(points).take(2) {
                let moved = from.distance(to);
                if (0.0..STRIDE).contains(&(to.y - self.floor)) && moved > 0.01 && self.steps.len() < 64 {
                    self.steps.push((to.with_y(self.floor), if moved > 0.05 { 1.0 } else { 0.5 }, 0));
                    s.wait = 4;
                }
            }
        }
        s.last = Some(points);
    }

    /// A fighter's head in the cold: its breath comes the faster the less life (0..=1) is left.
    pub fn breathe(&mut self, seat: usize, mouth: Vec3, life: f32) {
        if self.code != "CAS" {
            return;
        }
        let s = &mut self.seats[seat];
        s.breath += 1;
        if s.breath >= (40.0 + 60.0 * life.clamp(0.0, 1.0)) as u32 {
            s.breath = 0;
            self.breath.push((mouth, 0));
        }
    }

    pub fn update(&mut self, r: &Renderer, eye: Vec3, target: Vec3) {
        self.look = [eye, target];
        let ahead = (target - eye).normalize_or(Vec3::NEG_Z);
        let right = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        // sprites that turn by the camera's yaw, and those that face it
        let level = |at: Vec3, scale: f32| Mat4::from_cols((right * scale).extend(0.0), (Vec3::Y * scale).extend(0.0), right.cross(Vec3::Y).extend(0.0), at.extend(1.0));
        let facing = |at: Vec3| Mat4::from_cols(right.extend(0.0), right.cross(ahead).extend(0.0), (-ahead).extend(0.0), at.extend(1.0));
        let mut puts: Vec<(u32, Mat4)> = Vec::new();
        self.fixtures(&mut puts, &level);
        self.animals(&mut puts);
        const BUBBLES: u32 = 17;
        puts.extend(self.bubbles.iter().map(|&(at, age)| {
            let k = age % (2 * BUBBLES - 2);
            (k.min(2 * BUBBLES - 2 - k), level(at, 1.0))
        }));
        if let Some(first) = prints(&self.code) {
            puts.extend(self.steps.iter().map(|&(at, scale, age)| (first + age, level(at, scale))));
        }
        if let Some(first) = dust(&self.code) {
            puts.extend(self.falls.iter().map(|&(at, age)| (first + age, level(at, 1.0))));
        }
        puts.extend(self.breath.iter().map(|&(at, age)| (131 + age / 2, facing(at))));
        if let Some(drops) = &self.drops {
            puts.extend(drops.pictures().map(|(at, picture)| (picture.min(PICTURES - 1), level(at, 1.0))));
        }
        audience::puts(&self.audience, eye, ahead, &mut puts);
        if let Some(city) = &self.city {
            city.puts(self.clock, self.code == "NYC_OLD", &facing, &mut puts);
        }
        for (group, place) in puts {
            for shape in self.groups.get(&group).into_iter().flatten() {
                self.heaps[shape.heap].vertices.extend(shape.vertices.iter().map(|v| StaticVertex { pos: place.transform_point3(Vec3::from(v.pos)).to_array(), ..*v }));
            }
        }
        if let Some((leaves, picture, shadow)) = &mut self.leaves {
            let vertex = |pos: Vec3, uv: [f32; 2]| StaticVertex { pos: pos.to_array(), uv, color: [1.0; 4], cell: [0.0; 4], normal: [0.0, 0.0, 0.0, 16.0] };
            for (corners, uv) in leaves.triangles() {
                picture.vertices.extend(corners.into_iter().zip(uv).map(|(p, uv)| vertex(p, uv)));
            }
            for (corners, level) in leaves.shadows() {
                // (`sdw_uv_tbl`: four paler and paler ones a row)
                let [u, v] = [(level % 4) as f32 * 0.25, (level / 4) as f32 * 0.5];
                shadow.vertices.extend(corners.into_iter().zip([[u, v + 0.5], [u + 0.125, v], [u + 0.25, v + 0.5]]).map(|(p, uv)| vertex(p, uv)));
            }
            shadow.update(r);
            picture.update(r);
        }
        self.heaps.iter_mut().for_each(|h| h.update(r));
    }

    pub fn meshes(&self) -> impl Iterator<Item = &StaticMesh> {
        let leaves = self.leaves.iter().flat_map(|(_, picture, shadow)| [shadow, picture]);
        // (what is seen through goes over the rest)
        let heaps = |through: bool| self.heaps.iter().filter(move |h| (h.blend != 0) == through);
        heaps(false).chain(leaves).chain(heaps(true)).filter_map(|h| h.mesh.as_ref())
    }

    /// What has its own place at the stage.
    fn fixtures(&self, puts: &mut Vec<(u32, Mat4)>, level: &impl Fn(Vec3, f32) -> Mat4) {
        let phase = |k: usize, round: u32| (self.phases[k] % round + self.clock) % round;
        // heave, roll and pitch on the water
        let afloat = |k: usize, at: [f32; 3], yaw: i16| {
            let swell = |axis: usize| radians((self.phases[3 * k % 29 + axis].wrapping_add(self.clock * SWELL[axis])) as i16).sin();
            placed(Vec3::from(at) + Vec3::Y * 0.1 * swell(0), yaw, (150.0 * swell(2)) as i16) * Mat4::from_rotation_z(radians((150.0 * swell(1)) as i16))
        };
        match self.code.as_str() {
            "CAV" | "CAV_OLD" => puts.extend((0..4).map(|k| (32 * k + (8 * k + self.clock) % 32, Mat4::IDENTITY))),
            "ARE" | "ARE_OLD" => {
                for (k, (x, z)) in [(-8., -8.), (8., -8.), (-8., 8.), (8., 8.)].into_iter().enumerate() {
                    puts.push((phase(k, 128), level(Vec3::new(x, 3.5, z), 1.0)));
                }
                if self.code == "ARE" {
                    for z in [-6.0, 6.0] {
                        puts.push((329, Mat4::from_translation(Vec3::new(-23., 7., z)) * Mat4::from_rotation_z(radians(self.fan.0))));
                    }
                }
            }
            "DJO_OLD" => {
                puts.push((SKIES[self.sky].0, Mat4::IDENTITY));
                if self.sky >= 2 {
                    puts.extend(TORCHES.iter().enumerate().map(|(k, &at)| (phase(k, 128), level(Vec3::from(at) + Vec3::Y * 2.9, 1.0))));
                }
            }
            "GDN" | "GDN_OLD" => {
                for (k, (x, z)) in [(4.7, 36.75), (4.7, 14.75), (4.7, 25.75), (6.7, 36.75), (6.7, 14.75), (6.7, 25.75)].into_iter().enumerate() {
                    puts.push((30 + phase(k, 80), Mat4::from_translation(Vec3::new(x, 11.63, z))));
                }
                puts.extend([(self.clock % 30, Mat4::IDENTITY), (113, Mat4::IDENTITY)]);
            }
            "HBR" | "HBR_OLD" => {
                puts.extend(SHIPS.iter().enumerate().map(|(k, &(yaw, at))| (k as u32, afloat(k, at, yaw))));
                let beacon = placed(Vec3::new(119.1, 20., -40.), (self.phases[31] + 182 * self.clock) as i16, 0);
                puts.extend([(13, beacon), (12, beacon)]);
                // shortcut: the world's hour, not the player's zone; read it when the engine tells it
                let minutes = (kumite_sdk::now() / 60_000 % 720) as f32;
                let clock = placed(Vec3::new(13.9, if self.code == "HBR" { 20.85 } else { 17.85 }, 53.45), i16::MIN, 0);
                let hand = |turns: f32| clock * Mat4::from_rotation_z(-turns * std::f32::consts::TAU);
                puts.extend([(11, hand(minutes / 720.)), (10, hand(minutes / 60.))]);
            }
            "CAS_OLD" => puts.extend(FLAGS.iter().map(|&(at, yaw, first)| ((first + self.clock) % 64, placed(Vec3::from(at), yaw, 0)))),
            "UMI" | "UMI_OLD" => {
                let plane = afloat(0, [-32., 1.3, 0.], 10922);
                puts.push((0, plane));
                for (at, more) in [([3.1, 4.7, 2.08], 0), ([-3.09, 4.7, 2.08], 0x40)] {
                    puts.push((1, plane * Mat4::from_translation(Vec3::from(at)) * Mat4::from_rotation_z(radians((256 * self.clock + more) as i16))));
                }
            }
            "SUI" | "SUI_OLD" => puts.push((308 + self.clock % 0x7f / 2, Mat4::IDENTITY)),
            _ => {}
        }
    }

    fn animals(&self, puts: &mut Vec<(u32, Mat4)>) {
        let first = |kind: u8| {
            if self.water {
                FISHES[usize::from(kind) % FISHES.len()]
            } else if self.code.starts_with("UMI") {
                35
            } else {
                276
            }
        };
        let pictures = if self.water { FISH } else { BIRD };
        let mut cluster = |kind: u8, size: usize, picture: f32, place: Mat4| {
            for &(off, start) in &self.clusters[size] {
                puts.push((first(kind) + (start + picture as u32) % pictures, place * Mat4::from_translation(off)));
            }
        };
        for f in self.followers.iter().filter(|f| f.kind < OWN) {
            cluster(f.kind, f.size, f.picture, placed(f.at, f.yaw, f.pitch));
        }
        for f in &self.roamers {
            cluster(f.kind, f.size, f.picture, placed(f.at, f.yaw, f.pitch));
        }
        for f in self.followers.iter().filter(|f| f.kind >= OWN) {
            let place = placed(f.at, f.yaw, f.pitch);
            let mut armed = |body: u32, arms: [u32; 2], at: Vec3, arm: i16, roll: i16| {
                let place = place * Mat4::from_rotation_z(radians(roll));
                puts.push((body, place));
                for (group, side) in arms.into_iter().zip([-1.0, 1.0]) {
                    puts.push((group, place * Mat4::from_translation(at * Vec3::new(side, 1., 1.)) * Mat4::from_rotation_z(radians(arm) * -side)));
                }
            };
            match f.kind - OWN {
                0 => armed(107, [106, 105], Vec3::new(1.1, -0.5, 5.2), self.fins[0].0, self.roll),
                1 => puts.push((372 + f.picture as u32 % 120, place)),
                _ => armed(494, [493, 492], Vec3::new(0.25, 0.055, 0.2), self.fins[1].0, 0),
            }
        }
        if self.code == "SUI" {
            puts.push(self.dolphin.put());
        }
    }
}

/// A follower of this kind and on is one of the aquarium's own creatures: the shark, the turtle, the ray.
const OWN: u8 = 100;
/// A foot this near the floor leaves dust.
// shortcut: ankles stand for the toes (0.02 there), so a flat foot counts; use the toes when `touch` gets them
const STRIDE: f32 = 0.16;

/// The first picture of a step's dust (`efc_robstep_init`, `_nyc`) and of a fall's (`efc_down_init`).
fn prints(code: &str) -> Option<u32> {
    match code {
        "YAM" | "YAM_OLD" => Some(64),
        "NYC" | "NYC_OLD" => Some(78),
        _ => None,
    }
}
fn dust(code: &str) -> Option<u32> {
    match code {
        "YAM" | "YAM_OLD" => Some(0),
        "NYC" | "NYC_OLD" => Some(5),
        "SUI_OLD" => Some(41),
        _ => None,
    }
}

/// The groups `Scenery` draws: others of the same models belong to the lights, the snow, the breaking walls.
fn moves(code: &str, g: u32) -> bool {
    match code.trim_end_matches("_OLD") {
        "CAV" | "WAV" => true,
        "ARE" => matches!(g, 0..=127 | 130..=329 | 350..=428),
        "DJO" => matches!(g, 0..=127 | 134..=137),
        "GDN" => matches!(g, 0..=109 | 113),
        "HBR" => g <= 13,
        "CAS" if code == "CAS_OLD" => g < 64,
        "CAS" => matches!(g, 131..=151),
        "UMI" => matches!(g, 0 | 1 | 35..=66),
        "SUI" => matches!(g, 0..=40 | 105..=614) || (code == "SUI_OLD" && matches!(g, 41..=104)),
        "YAM" => matches!(g, 0..=84 | 276..=307),
        "NYC" => matches!(g, 0 | 1 | 5..=76 | 78..=98),
        _ => false,
    }
}

fn age<T>(things: &mut Vec<T>, end: u32, of: impl Fn(&mut T) -> &mut u32) {
    things.retain_mut(|t| {
        *of(t) += 1;
        *of(t) < end
    });
}

/// `efc_make_multiobj`: one, a small and a big cluster, each copy at its own place and picture.
fn clusters(water: bool, gulls: bool, random: &mut Random) -> Vec<Vec<(Vec3, u32)>> {
    let sizes = if water {
        [(1, 0, 0), (3, 30, 30), (6, 30, 31)]
    } else if gulls {
        [(1, 0, 0), (4, 80, 30), (8, 100, 50)]
    } else {
        [(1, 0, 0), (4, 50, 25), (8, 80, 40)]
    };
    sizes
        .into_iter()
        .map(|(count, across, up)| {
            (0..count)
                .map(|_| {
                    let mut some = |range: i32| (random.below(range) - range / 2) as f32 * 0.1;
                    (Vec3::new(some(across), some(up), some(across)), random.draw() as u32 % 40)
                })
                .collect()
        })
        .collect()
}

/// The birds and fish that fly and swim where they like (`autobird_initdata` 0x448490, `autofish_initdata`).
fn roamers(code: &str, random: &mut Random) -> Vec<Roamer> {
    let mut all = Vec::new();
    // (its fastest turn and speed go with a bird's place among three)
    let birds = [(0.03, 0.15), (0.033, 0.2), (0.035, 0.25)].map(|(turn, speed)| Manner::Bird { turn, speed });
    let mut add = |kind: u8, count: [usize; 3], bounds: [[f32; 3]; 2], at: Option<([f32; 3], [i32; 3])>, manner: Manner| {
        for (size, n) in count.into_iter().enumerate() {
            for _ in 0..n {
                let at = at.map(|(at, spread)| Vec3::from(at) + Vec3::from(spread.map(|s| (random.below(s) - s / 2) as f32 * 0.1)));
                all.push(Roamer::new(kind, size, bounds.map(Vec3::from), at, manner, random));
            }
        }
    };
    match code {
        // (the tables' counts by `efc_dbg_bird_divide`, 2)
        "YAM" | "YAM_OLD" => {
            for kind in 1..4 {
                for manner in birds {
                    add(kind, [1, if kind == 1 { 2 } else { 0 }, 0], [[-13., 18., -30.], [13., 35., -10.]], None, manner);
                }
            }
        }
        "UMI" | "UMI_OLD" => {
            for bounds in [[[3., 10., -111.7], [41., 28., -72.5]], [[-55., 10., -55.], [-35., 23., -35.]], [[-50., 10., 30.], [-30., 23., 50.]]] {
                for (k, manner) in birds.into_iter().enumerate() {
                    add(0, [1, if k == 0 { 2 } else { 0 }, 0], bounds, None, manner);
                }
            }
        }
        "SUI" | "SUI_OLD" => {
            let old = code == "SUI_OLD";
            let (kinds, around, beyond, x) = if old { ([2, 3, 4], 6, [6, 6, 2], [10., 12.]) } else { ([5, 6, 7], 4, [2, 2, 1], [13.5, 15.]) };
            for (kind, far) in kinds.into_iter().zip(beyond) {
                add(kind, [around, 0, 0], [[-4.8, 2.5, -4.8], [4.8, 3.6, 4.8]], Some(([0., 3., 0.], [100, 10, 100])), Manner::Fish { speed: 0.01 });
                add(kind, [far, 0, 0], [[x[0], 4., -8.5], [x[1], 8., 8.5]], Some(([11., 6., 0.], [20, 30, 100])), Manner::Fish { speed: 0.015 });
            }
        }
        _ => {}
    }
    all
}

/// The aquarium's white dolphin (`efc_wdolphin_ctrl` 0x2701e0): it swims where the picture's middle meets the tank,
/// and there turns to a fighter.
/// shortcut: without its rolls after a throw (states 3 to 5); tell it the throws when an arena hears of them
struct Dolphin {
    at: Vec3,
    way: Vec3,
    speed: f32,
    height: f32,
    picture: f32,
    watching: Option<usize>,
}
impl Default for Dolphin {
    fn default() -> Self {
        Self { at: Vec3::new(14., 6., -10.), way: Vec3::Z, speed: 0.04, height: 6., picture: 0., watching: None }
    }
}

impl Dolphin {
    /// `efc_wdol_get_mark` 0x26fd50.
    fn mark(eye: Vec3, target: Vec3) -> [f32; 2] {
        let edge = |from: f32, to: f32| if from <= to { 18. } else { -18. };
        let way = target - eye;
        let (x, z) = (edge(eye.x, target.x), edge(eye.z, target.z));
        let slope = |a: f32, b: f32| a / if b.abs() < 1e-3 { 1e-3 } else { b };
        let (z_there, x_there) = (eye.z + slope(way.z, way.x) * (x - eye.x), eye.x + slope(way.x, way.z) * (z - eye.z));
        let (mut x, mut z) = if z_there.abs() <= x_there.abs() { (x, z_there) } else { (x_there, z) };
        if x < -3.5 {
            (x, z) = if z > 0. { (18., 18.) } else { (-3.5, -18.) };
        } else if z >= 17.99 {
            x = 18.;
        }
        [x, z.min(9.)]
    }

    fn step(&mut self, [eye, target]: [Vec3; 2], fighters: [Option<Vec3>; 2], random: &mut Random) {
        let [x, z] = Self::mark(eye, target);
        if random.below(180) == 0 {
            self.height = (self.at.y + random.unit() * 4. - 2.).clamp(5., 8.);
        }
        let mark = Vec3::new(x, self.height, z);
        // (`efc_wdol_adjust_pos`: around the corner of the tank, not through the ring)
        let goal = if self.at.z <= -12.5 { mark.with_z(z.min(-12.5)) } else { mark.with_x(x.max(15.)) };
        let away = (mark - self.at).with_y(0.).length_squared();
        let wanted = match self.watching.and_then(|k| fighters[k]) {
            Some(fighter) if away <= 12.25 => {
                self.speed = (self.speed - 0.001).max(0.02);
                fighter - self.at
            }
            _ => {
                self.watching = (away <= 1.44).then(|| random.below(2) as usize);
                let seen = (target - eye).normalize_or_zero().dot((self.at - eye).normalize_or_zero()) > 0.809;
                let pace = if seen || away < 64. { 0.04 } else { 0.2 };
                self.speed += (pace - self.speed).clamp(-0.001, 0.001);
                goal - self.at
            }
        }
        .normalize_or(self.way);
        let keep = if self.way.dot(wanted) < -0.924 { 0.86 } else { 0.96 };
        self.way = (self.way * keep + wanted * (1. - keep)).normalize_or(Vec3::Z);
        self.at += self.way * self.speed;
        // (`efc_wdol_forceadjust`)
        self.at.x = self.at.x.max(-5.5);
        if self.at.z < self.at.x * -12.5 / 15. {
            self.at.z = if self.at.z < -12.5 { self.at.z } else { -12.51 };
        } else if self.at.x <= 15. {
            self.at.x = 15.01;
        }
        self.picture = (self.picture + (self.speed / 0.1 * 2.5).min(3.)) % 48.;
    }

    fn put(&self) -> (u32, Mat4) {
        let k = self.picture as u32;
        let yaw = wild::angle(self.way.x.atan2(self.way.z));
        (17 + if k < 24 { k } else { 47 - k }, placed(self.at, yaw, wild::angle((-self.way.y).atan2(self.way.x.hypot(self.way.z)))))
    }
}
