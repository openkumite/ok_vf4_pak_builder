//! Receivers use the arena geometry; no reflection leaks beyond its edge.
use super::*;

pub(super) fn receivers(r: &Renderer, code: &str, parts: &[&ok_pak_assets::vf4::Part], floor: f32) -> Option<StaticMesh> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    for part in parts.iter().filter(|p| code == "VIP" && p.name.starts_with("ring_surface")) {
        for tri in part.indices.as_chunks::<3>().0 {
            let corners: Vec<_> = tri.iter().map(|&i| &part.vertices[i as usize]).collect();
            // Keep the authored surface; side walls must not become mirrors.
            if corners.iter().any(|v| (v.pos[1] - floor).abs() > 0.4) {
                continue;
            }
            let a = Vec3::from(corners[1].pos) - Vec3::from(corners[0].pos);
            let b = Vec3::from(corners[2].pos) - Vec3::from(corners[0].pos);
            if a.cross(b).normalize_or_zero().y.abs() < 0.8 {
                continue;
            }
            for v in corners {
                indices.push(vertices.len() as u32);
                vertices.push(StaticVertex { pos: [v.pos[0], v.pos[1] + 0.002, v.pos[2]], uv: [0.0; 2], color: [1.0, 1.0, 1.0, 0.38], cell: [0.0; 4], normal: [0.0; 4] });
            }
        }
    }
    (!indices.is_empty()).then(|| r.static_mesh(&vertices, &indices, r.texture(1, 1, &[255; 4])).blended(16))
}

/// WAV's water is a separate 46x46 surface at y=4.3, not its y=4 pool bottom.
pub(super) struct WaterSurface {
    wave: crate::rules::water::Water,
    pub mesh: StaticMesh,
    pub refraction: StaticMesh,
    vertices: Vec<StaticVertex>,
    last: [Vec<Vec3>; 2],
}

impl WaterSurface {
    pub fn load(r: &Renderer, root: &Path, code: &str, floor: f32) -> Result<Option<Self>> {
        if code != "WAV" {
            return Ok(None);
        }
        let Some(wave) = crate::rules::water::Water::load(root)? else {
            return Ok(None);
        };
        let p = &wave.parameters;
        let mut vertices = Vec::new();
        let mut indices = Vec::new();
        for z in 0..p.size {
            for x in 0..p.size {
                vertices.push(StaticVertex {
                    pos: [p.origin + x as f32 * p.step, p.height, p.origin + z as f32 * p.step],
                    uv: [0.0; 2],
                    color: [1.0, 1.0625, 1.125, 40.0 / 128.0],
                    cell: [p.height, floor, 0.8, 1.0],
                    normal: [0.0, 1.0, 0.0, 0.0],
                });
                if x + 1 < p.size && z + 1 < p.size {
                    let i = (z * p.size + x) as u32;
                    let n = p.size as u32;
                    indices.extend([i, i + n, i + 1, i + 1, i + n, i + n + 1]);
                }
            }
        }
        let mesh = r.dynamic_mesh(&vertices, &indices, r.texture(1, 1, &[255; 4])).blended(18);
        let refraction = r.dynamic_mesh(&vertices, &indices, r.texture(1, 1, &[255; 4])).blended(17);
        Ok(Some(Self { wave, mesh, refraction, vertices, last: [Vec::new(), Vec::new()] }))
    }

    pub fn height(&self) -> f32 {
        self.wave.parameters.height
    }

    pub fn step(&mut self, setup: &Setup, fight: &Fight) {
        for side in 0..2 {
            let all = setup.pose(side, &fight.f[side]);
            let pose: Vec<_> = self
                .wave
                .parameters
                .contacts
                .iter()
                .map(|c| setup.fighters[side].joints.iter().position(|j| j.name == c.joint).and_then(|i| all.get(i)).map_or(Vec3::splat(f32::INFINITY), |m| m.w_axis.truncate()))
                .collect();
            let mut contacts = Vec::new();
            for ((p, old), contact) in pose.iter().zip(&self.last[side]).zip(&self.wave.parameters.contacts) {
                let speed = (p.x - old.x).powi(2) + (p.z - old.z).powi(2);
                if p.is_finite() && old.is_finite() && p.y < self.height() + 0.1 + contact.radius && speed >= 0.0001 {
                    contacts.push(*p);
                }
            }
            for p in contacts {
                self.wave.disturb(p.x, p.z);
            }
            self.last[side] = pose;
        }
        self.wave.step();
    }

    pub fn update(&mut self, r: &Renderer) {
        let n = self.wave.parameters.size;
        let heights = &self.wave.heights;
        let step = self.wave.parameters.step;
        for (i, vertex) in self.vertices.iter_mut().enumerate() {
            vertex.pos[1] = self.wave.parameters.height + heights[i];
            let (x, z) = (i % n, i / n);
            let dx = (heights[z * n + (x + 1).min(n - 1)] - heights[z * n + x.saturating_sub(1)]) / (step * 2.0);
            let dz = (heights[(z + 1).min(n - 1) * n + x] - heights[z.saturating_sub(1) * n + x]) / (step * 2.0);
            let normal = Vec3::new(-dx, 1.0, -dz).normalize();
            vertex.normal = [normal.x, normal.y, normal.z, 0.0];
        }
        r.update_mesh(&mut self.mesh, &self.vertices);
        r.update_mesh(&mut self.refraction, &self.vertices);
    }
}

/// What a water's surface shows bends with its ripples: the harbour's lit quay (tall painted panels under the
/// surface), and all that stands around the shrine's pond.
pub(super) struct Ripples {
    /// which of the stage's meshes, and it at rest
    panels: Vec<(usize, Vec<StaticVertex>)>,
    /// the ripples' size, of the harbour's
    size: f32,
    clock: u32,
}

/// The surface of the harbour and of the shrine's pond: what stands on it is mirrored at this height.
const SURFACE: f32 = 3.0;
/// Into how many strips a panel is cut.
const STRIPS: usize = 96;

fn mix(a: &StaticVertex, b: &StaticVertex, t: f32) -> StaticVertex {
    StaticVertex {
        pos: std::array::from_fn(|i| a.pos[i] + (b.pos[i] - a.pos[i]) * t),
        uv: std::array::from_fn(|i| a.uv[i] + (b.uv[i] - a.uv[i]) * t),
        color: std::array::from_fn(|i| a.color[i] + (b.color[i] - a.color[i]) * t),
        ..*a
    }
}

/// The triangles' parts under the surface, cut into bands of that height.
fn sunk(vertices: &[StaticVertex], indices: &[u32], surface: f32, band: f32) -> (Vec<StaticVertex>, Vec<u32>) {
    // (what is left of a polygon on one side of a height)
    let cut = |corners: &[StaticVertex], height: f32, side: f32| {
        let mut left = Vec::with_capacity(corners.len() + 1);
        for (i, a) in corners.iter().enumerate() {
            let b = &corners[(i + 1) % corners.len()];
            let (da, db) = ((a.pos[1] - height) * side, (b.pos[1] - height) * side);
            if da >= 0.0 {
                left.push(*a);
            }
            if da * db < 0.0 {
                left.push(mix(a, b, da / (da - db)));
            }
        }
        left
    };
    let (mut out, mut order) = (Vec::new(), Vec::new());
    for t in indices.as_chunks::<3>().0 {
        let corners = t.map(|i| vertices[i as usize]);
        let deep = corners.map(|v| surface - v.pos[1]);
        let (top, foot) = (deep.iter().copied().fold(f32::MAX, f32::min).max(0.0), deep.iter().copied().fold(f32::MIN, f32::max));
        if foot <= 0.0 {
            continue;
        }
        let first = (top / band) as u32;
        for k in first..((foot / band).ceil() as u32).max(first + 1) {
            let high = surface - k as f32 * band;
            let piece = cut(&cut(&corners, high, -1.0), high - band, 1.0);
            let base = out.len() as u32;
            order.extend((2..piece.len() as u32).flat_map(|i| [base, base + i - 1, base + i]));
            out.extend(piece);
        }
    }
    (out, order)
}

/// A standing panel's corners as strips from its foot to its top.
fn strips(corners: &[StaticVertex]) -> Option<Vec<StaticVertex>> {
    let mut c: [&StaticVertex; 4] = corners.iter().collect::<Vec<_>>().try_into().ok()?;
    let place = |v: &StaticVertex| [v.pos[1], v.pos[0] + v.pos[2]];
    c.sort_by(|a, b| place(a)[0].total_cmp(&place(b)[0]));
    c[..2].sort_by(|a, b| place(a)[1].total_cmp(&place(b)[1]));
    c[2..].sort_by(|a, b| place(a)[1].total_cmp(&place(b)[1]));
    Some((0..=STRIPS).map(|k| k as f32 / STRIPS as f32).flat_map(|t| [mix(c[0], c[2], t), mix(c[1], c[3], t)]).collect())
}

/// How far aside a reflection that deep is seen: not at all at the surface, the most from three metres down.
/// shortcut: bends and pace by eye after a film of the original; take its own when they are found on the disc
fn sway(deep: f32, clock: u32) -> f32 {
    let t = clock as f32 / 60.0;
    (deep / 3.0).clamp(0.0, 1.0) * (0.25 * (1.7 * deep - 4.0 * t).sin() + 0.15 * (3.1 * deep + 2.7 * t).sin())
}

impl Ripples {
    /// Takes the panels among the stage's `meshes`, which are of `parts` in their order.
    pub fn load(r: &Renderer, code: &str, parts: &[&ok_pak_assets::vf4::Part], light: Option<&crate::gpu::StageLight>, meshes: &mut [StaticMesh]) -> Option<Self> {
        let painted = |p: &ok_pak_assets::vf4::Part| -> Vec<_> {
            p.vertices
                .iter()
                .zip(&p.colors)
                .map(|(v, &c)| StaticVertex {
                    pos: v.pos,
                    uv: v.uv,
                    color: lit_stage_color(c, Vec3::from(v.normal), p, light),
                    cell: [0.0; 4],
                    normal: [0.0, 0.0, 0.0, if p.display_flags & 0x200_0000 == 0 { 16.0 } else { 0.0 }],
                })
                .collect()
        };
        if matches!(code, "NOH" | "NOH_OLD") {
            let mut panels = Vec::new();
            for (i, p) in parts.iter().enumerate() {
                let mut whole = painted(p);
                let shown = p.display == Some(1);
                // (the ripples are too small to see on the hills and the sky)
                let near = shown && whole.iter().all(|v| v.pos[0].abs().max(v.pos[2].abs()) < 50.0);
                // the rocks and posts end at the water: what is over it is cut as what is under it, upside down
                let turn = |vertices: &mut [StaticVertex]| vertices.iter_mut().for_each(|v| v.pos[1] = 2.0 * SURFACE - v.pos[1]);
                if !shown {
                    if whole.iter().all(|v| v.pos[1] >= SURFACE) {
                        continue;
                    }
                    turn(&mut whole);
                }
                let (mut rest, mut indices) = sunk(&whole, &p.indices, SURFACE, if near { 0.25 } else { 1000.0 });
                if !shown {
                    turn(&mut rest);
                }
                if indices.is_empty() {
                    // (the renderer takes no empty mesh)
                    (rest, indices) = (whole[..1].to_vec(), vec![0; 3]);
                }
                let mesh = if near { r.dynamic_mesh(&rest, &indices, texture(r, p)) } else { r.static_mesh(&rest, &indices, texture(r, p)) };
                meshes[i] = match p.blend {
                    Blend::Add => mesh.blended(1),
                    Blend::Blend => mesh.blended(3),
                    Blend::Opaque | Blend::Cut => mesh,
                };
                if near {
                    panels.push((i, rest));
                }
            }
            return Some(Self { panels, size: 0.3, clock: 0 });
        }
        if !matches!(code, "HBR" | "HBR_OLD") {
            return None;
        }
        let mut panels = Vec::new();
        for (i, p) in parts.iter().enumerate().filter(|(_, p)| p.display == Some(2) && p.blend == Blend::Blend) {
            let corners = painted(p);
            let (low, high) = corners.iter().fold((f32::MAX, f32::MIN), |(low, high), v| (low.min(v.pos[1]), high.max(v.pos[1])));
            if high - low < 10.0 {
                continue;
            }
            let Some(rest) = strips(&corners) else { continue };
            let indices: Vec<u32> = (0..STRIPS as u32).flat_map(|k| [0, 1, 2, 2, 1, 3].map(|c| 2 * k + c)).collect();
            meshes[i] = r.dynamic_mesh(&rest, &indices, texture(r, p)).blended(3);
            panels.push((i, rest));
        }
        Some(Self { panels, size: 1.0, clock: 0 })
    }

    pub fn step(&mut self) {
        self.clock += 1;
    }

    pub fn update(&self, r: &Renderer, meshes: &mut [StaticMesh]) {
        // (the pond's hundreds take turns: all of them in each frame cost half of its time)
        let turns = if self.panels.len() > 32 { 4 } else { 1 };
        for (i, rest) in self.panels.iter().skip(self.clock as usize % turns).step_by(turns) {
            let mut moved = rest.clone();
            for v in &mut moved {
                let aside = self.size * sway((SURFACE - v.pos[1]) / self.size, self.clock);
                // (along x and z alike: seen from any side)
                v.pos[0] += aside;
                v.pos[2] += aside;
            }
            r.update_mesh(&mut meshes[*i], &moved);
        }
    }
}

/// Only planar authored mirmap panes can use a planar capture. Curved
/// ornaments remain separate from this path.
pub(super) fn glass_plane(part: &ok_pak_assets::vf4::Part) -> Option<glam::Vec4> {
    if part.display_flags & 8 == 0 || part.blend != Blend::Blend {
        return None;
    }
    let tri = part.indices.as_chunks::<3>().0.iter().find_map(|t| {
        let a = Vec3::from(part.vertices[t[0] as usize].pos);
        let b = Vec3::from(part.vertices[t[1] as usize].pos);
        let c = Vec3::from(part.vertices[t[2] as usize].pos);
        let n = (b - a).cross(c - a).normalize_or_zero();
        (n.length_squared() > 0.9).then_some((a, n))
    })?;
    let mut plane = tri.1.extend(-tri.0.dot(tri.1));
    if part.vertices.iter().any(|v| plane.dot(Vec3::from(v.pos).extend(1.0)).abs() > 0.01) {
        return None;
    }
    let n = plane.truncate();
    let dominant = n.abs().max_position();
    if n[dominant] < 0.0 {
        plane = -plane;
    }
    Some(plane)
}

pub(super) fn glass(r: &Renderer, part: &ok_pak_assets::vf4::Part, plane: glam::Vec4) -> StaticMesh {
    let vertices: Vec<_> =
        part.vertices.iter().zip(&part.colors).map(|(v, c)| StaticVertex { pos: v.pos, uv: v.uv, color: *c, cell: [0.0, 0.0, 0.0, -1.0], normal: [plane.x, plane.y, plane.z, 0.0] }).collect();
    r.static_mesh(&vertices, &part.indices, r.texture(1, 1, &[255; 4])).reflecting(plane)
}

#[cfg(test)]
mod tests {
    #![allow(clippy::unwrap_used)]
    use super::*;

    #[test]
    fn a_panel_bends_under_the_surface_only() {
        // (its corners in any order)
        let corner = |x: f32, y: f32| StaticVertex { pos: [x, y, 43.0], uv: [x, y], color: [1.0; 4], cell: [0.0; 4], normal: [0.0; 4] };
        let rest = strips(&[corner(20.0, 4.0), corner(-12.0, -18.0), corner(-12.0, 4.0), corner(20.0, -18.0)]).unwrap();
        assert_eq!(rest.len(), 2 * STRIPS + 2);
        assert!(rest.iter().all(|v| v.uv == [v.pos[0], v.pos[1]]) && rest.chunks(2).all(|p| p[0].pos[0] < p[1].pos[0] && p[0].pos[1] == p[1].pos[1]));
        assert!(strips(&rest[..3]).is_none());
        assert!((0..600).all(|clock| sway(0.0, clock) == 0.0 && sway(-1.0, clock) == 0.0 && sway(8.0, clock).abs() < 0.41));
        assert!((0..60).any(|clock| (sway(8.0, clock) - sway(8.0, 0)).abs() > 0.2));
    }

    #[test]
    fn a_pond_shows_only_what_is_under_its_surface() {
        let corner = |x: f32, y: f32| StaticVertex { pos: [x, y, 0.0], uv: [x, y], color: [1.0; 4], cell: [0.0; 4], normal: [0.0; 4] };
        let area =
            |(v, i): &(Vec<StaticVertex>, Vec<u32>)| -> f32 { i.as_chunks::<3>().0.iter().map(|t| t.map(|i| Vec3::from(v[i as usize].pos))).map(|[a, b, c]| (b - a).cross(c - a).z / 2.0).sum() };
        // (four metres wide and high, half of it under the surface)
        let square = [corner(0.0, 1.0), corner(4.0, 1.0), corner(4.0, 5.0), corner(0.0, 5.0)];
        for band in [0.25, 1000.0] {
            let cut = sunk(&square, &[0, 1, 2, 0, 2, 3], SURFACE, band);
            assert!((area(&cut) - 8.0).abs() < 1e-3);
            assert!(cut.0.iter().all(|v| v.pos[1] <= SURFACE + 1e-5 && (v.uv[0] - v.pos[0]).abs() < 1e-5 && (v.uv[1] - v.pos[1]).abs() < 1e-5));
        }
        // (a flat one just where a band ends)
        assert_eq!(sunk(&[corner(0.0, 1.0), corner(1.0, 1.0), corner(0.0, 1.0)], &[0, 1, 2], SURFACE, 0.25).1.len(), 3);
        // (nothing of what is above it, all of what lies under it)
        assert!(sunk(&[corner(0.0, 3.5), corner(1.0, 3.5), corner(0.0, 4.5)], &[0, 1, 2], SURFACE, 0.25).1.is_empty());
        assert!((area(&sunk(&[corner(0.0, -3.0), corner(1.0, -3.0), corner(0.0, -2.0)], &[0, 1, 2], SURFACE, 0.25)) - 0.5).abs() < 1e-4);
    }
}
