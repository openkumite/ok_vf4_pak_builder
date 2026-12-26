//! The Great Wall's moving scenery (EVOEF_BAN): waving flags, and on Evolution's stage the rain, its rings on the
//! wet floor, its splashes on the walls and the fighters' own.
use super::*;
use crate::rules::rain::{Rain, UV};
use crate::rules::splash::{self, Points, Splashes};

const WAVES: u32 = 64;
const RAIN: u32 = 64;
const RINGS: std::ops::Range<u32> = 65..81;
const SPLASHES: std::ops::Range<u32> = 81..111;
const SPRAY: std::ops::Range<u32> = 127..143;
/// `gc_rain_color` 0x4b8960, 0x80 = 1.
const RAIN_COLOUR: [f32; 4] = [0.5, 0.5, 0.5, 26.0 / 128.0];

pub(super) struct GreatWall {
    flags: Option<Flags>,
    weather: Option<Weather>,
    clock: usize,
}

struct Flags {
    /// Each flag's place and its phase.
    places: Vec<(Mat4, usize)>,
    waves: Vec<Vec<Vec3>>,
    vertices: Vec<StaticVertex>,
    mesh: StaticMesh,
}

struct Weather {
    rain: Rain,
    vertices: Vec<StaticVertex>,
    falling: StaticMesh,
    rings: Vec<StaticMesh>,
    splashes: Vec<StaticMesh>,
    spray: Spray,
}

/// The fighters' splashes: toes' bursts of white triangles, bodies' pictures.
struct Spray {
    water: Splashes,
    shapes: Vec<Vec<[Vec3; 3]>>,
    bursts: StaticMesh,
    pictures: Vec<[StaticVertex; 4]>,
    bodies: StaticMesh,
}
/// Every toe's trail and four more; the bodies' four.
const BURSTS: usize = 44;
const BODIES: usize = 4;

impl GreatWall {
    pub fn load(r: &Renderer, root: &Path, code: &str, floor: f32, training: bool) -> Result<Option<Self>> {
        if !matches!(code, "BAN" | "BAN_OLD") {
            return Ok(None);
        }
        let model = Model::from_glb(&kumite_fs::read(&root.join("stages/effects/evoef_ban.glb"))?)?;
        let table: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join("gameplay/dynamic_lights.json"))?)?;
        let flags = Flags::load(r, &model, &table["great_wall"][code], training)?;
        if flags.is_none() {
            crate::note!("VF4 pack has no Great Wall flags. Convert the disc again to see them.");
        }
        let weather = if code == "BAN" { Weather::load(r, &model, floor)? } else { None };
        Ok(Some(Self { flags, weather, clock: 0 }))
    }

    pub fn step(&mut self) {
        self.clock += 1;
        if let Some(weather) = &mut self.weather {
            weather.rain.step();
        }
    }

    /// After the fight's step: where its fighters touch the wet floor.
    pub fn touch(&mut self, setup: &Setup, fight: &Fight) {
        if let Some(weather) = &mut self.weather {
            weather.spray.water.step([0, 1].map(|i| points(setup, fight, i)));
        }
    }

    pub fn update(&mut self, r: &Renderer, eye: Vec3, target: Vec3) {
        if let Some(flags) = &mut self.flags {
            flags.wave(self.clock);
            r.update_mesh(&mut flags.mesh, &flags.vertices);
        }
        if let Some(weather) = &mut self.weather {
            for (v, p) in weather.vertices.iter_mut().zip(weather.rain.corners(eye, target)) {
                v.pos = p.to_array();
            }
            r.update_mesh(&mut weather.falling, &weather.vertices);
            weather.spray.update(r, eye, target);
        }
    }

    /// The rings, which the floor's tiles with their puddles go over (`disp_stage` 0x2915d4).
    pub fn under_floor(&self) -> impl Iterator<Item = &StaticMesh> {
        // (`efc_rain_ctrl` 0x2eb480: half a picture a frame)
        self.weather.iter().filter_map(|w| w.rings.get(self.clock / 2 % w.rings.len().max(1)))
    }

    pub fn meshes(&self) -> impl Iterator<Item = &StaticMesh> {
        let weather = self.weather.iter().flat_map(|w| w.splashes.get(self.clock % w.splashes.len().max(1)).into_iter().chain([&w.spray.bursts, &w.spray.bodies, &w.falling]));
        self.flags.iter().map(|f| &f.mesh).chain(weather)
    }
}

impl Flags {
    fn load(r: &Renderer, model: &Model, table: &serde_json::Value, training: bool) -> Result<Option<Self>> {
        #[derive(serde::Deserialize)]
        struct Flag {
            yaw: i16,
            scale: f32,
            position: [f32; 3],
        }
        #[derive(serde::Deserialize)]
        struct Table {
            count: usize,
            flags: Vec<Flag>,
        }
        if table.is_null() {
            return Ok(None);
        }
        let table: Table = serde_json::from_value(table.clone())?;
        let shapes: Vec<_> = (0..WAVES).filter_map(|g| model.parts.iter().find(|p| p.display == Some(g))).collect();
        let Some(&first) = shapes.first() else { return Ok(None) };
        anyhow::ensure!(shapes.len() == WAVES as usize && shapes.iter().all(|p| p.vertices.len() == first.vertices.len()), "the flag's shapes differ");
        let count = if training { table.flags.len() } else { table.count };
        // (`efc_ban_flag_init` 0x275450 draws each flag's first shape by chance)
        let mut random = 1u32;
        let places: Vec<_> = table
            .flags
            .iter()
            .take(count)
            .map(|f| {
                random = random.wrapping_mul(0x41c6_4e6d).wrapping_add(0x3039);
                let turn = Mat4::from_rotation_y(f32::from(f.yaw) * std::f32::consts::TAU / 65536.0);
                (Mat4::from_translation(Vec3::from(f.position)) * turn * Mat4::from_scale(Vec3::splat(f.scale)), (random >> 16) as usize)
            })
            .collect();
        let vertices: Vec<_> = places
            .iter()
            .flat_map(|_| first.vertices.iter().zip(&first.colors))
            .map(|(v, c)| StaticVertex { pos: v.pos, uv: v.uv, color: *c, cell: [0.0; 4], normal: [0.0, 0.0, 0.0, 16.0] })
            .collect();
        let indices: Vec<u32> = (0..places.len()).flat_map(|i| first.indices.iter().map(move |k| k + (i * first.vertices.len()) as u32)).collect();
        let mesh = r.dynamic_mesh(&vertices, &indices, texture(r, first));
        let waves = shapes.iter().map(|p| p.vertices.iter().map(|v| Vec3::from(v.pos)).collect()).collect();
        Ok(Some(Self { places, waves, vertices, mesh }))
    }

    fn wave(&mut self, clock: usize) {
        for ((place, phase), flag) in self.places.iter().zip(self.vertices.chunks_mut(self.waves[0].len())) {
            for (v, p) in flag.iter_mut().zip(&self.waves[(phase + clock) % self.waves.len()]) {
                v.pos = place.transform_point3(*p).to_array();
            }
        }
    }
}

impl Weather {
    fn load(r: &Renderer, model: &Model, floor: f32) -> Result<Option<Self>> {
        let Some(drop) = model.parts.iter().find(|p| p.display == Some(RAIN)) else { return Ok(None) };
        let rain = Rain::default();
        let vertices: Vec<_> =
            rain.corners(Vec3::ZERO, Vec3::NEG_Z).zip(UV.into_iter().cycle()).map(|(p, uv)| StaticVertex { pos: p.to_array(), uv, color: RAIN_COLOUR, cell: [0.0; 4], normal: [0.0; 4] }).collect();
        let falling = r.dynamic_mesh(&vertices, &(0..vertices.len() as u32).collect::<Vec<_>>(), texture(r, drop)).blended(14);
        // (`efcRippleDisp` 0x2e7fe0: just under the tiles)
        let rings = RINGS.map(|g| group(r, model, g, floor - 0.005)).collect::<Option<Vec<_>>>().unwrap_or_default();
        let splashes = SPLASHES.map(|g| group(r, model, g, 0.0)).collect::<Option<Vec<_>>>().unwrap_or_default();
        let Some(spray) = Spray::load(r, model) else { return Ok(None) };
        Ok(Some(Self { rain, vertices, falling, rings, splashes, spray }))
    }
}

impl Spray {
    fn load(r: &Renderer, model: &Model) -> Option<Self> {
        let parts = SPRAY.map(|g| model.parts.iter().find(|p| p.display == Some(g))).collect::<Option<Vec<_>>>()?;
        let pictures = parts
            .iter()
            .map(|p| {
                let corner = |i: usize| Some(StaticVertex { pos: p.vertices.get(i)?.pos, uv: p.vertices[i].uv, color: *p.colors.get(i)?, cell: [0.0; 4], normal: [0.0; 4] });
                Some([corner(0)?, corner(1)?, corner(2)?, corner(3)?])
            })
            .collect::<Option<Vec<_>>>()?;
        let quad = &parts.first()?.indices;
        let indices: Vec<u32> = (0..BODIES as u32).flat_map(|k| quad.iter().map(move |i| i + 4 * k)).collect();
        let bodies = r.dynamic_mesh(&[NOTHING; 4 * BODIES], &indices, texture(r, parts.first()?)).blended(14);
        let corners = 3 * splash::TRIANGLES * BURSTS;
        let bursts = r.dynamic_mesh(&vec![NOTHING; corners], &(0..corners as u32).collect::<Vec<_>>(), r.texture(1, 1, &[255; 4])).blended(14);
        Some(Self { water: Splashes::default(), shapes: splash::shapes(), bursts, pictures, bodies })
    }

    /// `GSDisp` 0x2e9e30: 0.2 nearer the eye, turned by its yaw; the bodies' pictures 0.2 higher, facing it.
    fn update(&mut self, r: &Renderer, eye: Vec3, target: Vec3) {
        let ahead = (target - eye).normalize_or(Vec3::NEG_Z);
        let right = ahead.cross(Vec3::Y).normalize_or(Vec3::X);
        let up = right.cross(ahead);
        let nearer = |at: Vec3| (eye - at).normalize_or_zero().with_y(0.0) * 0.2;
        let mut vertices = Vec::with_capacity(3 * splash::TRIANGLES * BURSTS);
        for s in self.water.bursts().take(BURSTS) {
            let at = if s.shape < 3 { s.at } else { s.at + nearer(s.at) };
            let level = right.cross(Vec3::Y);
            let color = [1.125, 1.125, 1.125, splash::alpha(s.age)];
            let frame = self.shapes[s.shape].chunks(splash::TRIANGLES).nth(s.age).unwrap_or_default();
            vertices.extend(frame.iter().flatten().map(|c| StaticVertex { pos: (at + right * c.x + Vec3::Y * c.y + level * c.z).to_array(), color, ..NOTHING }));
        }
        vertices.resize(3 * splash::TRIANGLES * BURSTS, NOTHING);
        r.update_mesh(&mut self.bursts, &vertices);
        let mut vertices = Vec::with_capacity(4 * BODIES);
        for s in self.water.bodies().take(BODIES) {
            let at = s.at + nearer(s.at) + Vec3::Y * 0.2;
            vertices.extend(self.pictures[s.age / 2 % self.pictures.len()].map(|v| StaticVertex { pos: (at + right * v.pos[0] + up * v.pos[1]).to_array(), ..v }));
        }
        vertices.resize(4 * BODIES, NOTHING);
        r.update_mesh(&mut self.bodies, &vertices);
    }
}

const NOTHING: StaticVertex = StaticVertex { pos: [0.0; 3], uv: [0.0; 2], color: [0.0; 4], cell: [0.0; 4], normal: [0.0; 4] };

fn points(setup: &Setup, fight: &Fight, side: usize) -> Points {
    let (f, data) = (&fight.f[side], &setup.fighters[side]);
    let pose = setup.pose(side, f);
    let joint = |name: &str| data.joints.iter().position(|j| j.name == name).and_then(|j| pose.get(j));
    let far = Vec3::splat(1000.0);
    Points {
        toes: ["k_toe_r", "k_toe_l"].map(|name| joint(name).map_or(far, |m| m.w_axis.truncate())),
        body: splash::BODY.map(|k| data.spheres.get(k).and_then(|s| Some((joint(&s.joint)?.transform_point3(Vec3::from(s.offset)), s.radius))).unwrap_or((far, 0.0))),
        down: matches!(f.state, vf4::fight::State::Down | vf4::fight::State::Rising),
    }
}

/// An effect group's many small objects of one picture as one mesh.
fn group(r: &Renderer, model: &Model, group: u32, y: f32) -> Option<StaticMesh> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let parts = || model.parts.iter().filter(|p| p.display == Some(group));
    for p in parts() {
        let first = vertices.len() as u32;
        indices.extend(p.indices.iter().map(|i| i + first));
        vertices.extend(p.vertices.iter().zip(&p.colors).map(|(v, c)| StaticVertex { pos: [v.pos[0], v.pos[1] + y, v.pos[2]], uv: v.uv, color: *c, cell: [0.0; 4], normal: [0.0, 0.0, 0.0, 16.0] }));
    }
    Some(r.static_mesh(&vertices, &indices, texture(r, parts().next()?)).blended(3))
}
