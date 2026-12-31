//! A fight of two of Evolution's fighters on one of its stages, by VF4's rules (`crate::rules`), and its picture from
//! the converted models. Cross-fight uses the parts of it that draw one fighter or a stage.

use crate::art;
use crate::gpu::{Camera, Renderer, SkinVertex, SkinnedModel, StaticMesh, StaticVertex};
use crate::rules as vf4;
use crate::rules::fight::melee::{Party, Rule, SEATS};
use crate::rules::fight::{Buttons, Fight, Setup};
use anyhow::{Context, Result};
use glam::{Mat4, Vec3};
use kumite_sdk::ui::{pos2, Color32, Painter, Rect};
use ok_pak_assets::vf4::{Blend, Model};
use std::path::Path;
use std::sync::Arc;

mod cloth;
mod destruction;
mod dural;
mod great_wall;
mod lighting;
pub mod melee;
mod reflections;
mod scenery;
mod snow;
mod sounds;
mod thunder;

/// One drawn part of a fighter: its mesh on the fighter's bones, its hand-shape group (`hand_l_3`...).
pub struct Piece {
    pub model: SkinnedModel,
    pub group: Option<String>,
    expression: bool,
    cloth: Option<cloth::Cloth>,
    shadow_offset: Option<usize>,
    cloth_parent: Option<(usize, Vec<usize>)>,
}

/// A fighter's model: its parts, and for each skin joint the rig joint posing it and its inverse bind.
pub struct Body {
    pub pieces: Vec<Piece>,
    pub joints: Vec<(usize, Mat4)>,
    faces: Vec<Body>,
    talking: Option<TalkingFace>,
    shadow_piece: Option<usize>,
}

struct TalkingFace {
    body: Box<Body>,
    slots: Vec<usize>,
}

struct StageAnimation {
    clock: vf4::stage::TextureClock,
    frames: Vec<Arc<crate::gpu::Texture>>,
    targets: Vec<usize>,
}

struct FencePiece {
    mesh: StaticMesh,
    panels: [Vec3; 2],
    /// Bitset of visible combinations: current broken + 2 * previous broken.
    states: u8,
}

/// A stage effect's part where the stage puts it.
fn placed_vertices(part: &ok_pak_assets::vf4::Part, at: Mat4, light: Option<&crate::gpu::StageLight>, fence: bool) -> Vec<StaticVertex> {
    let flags = if fence { 32 } else { 0 } | if part.display_flags & 0x200_0000 == 0 { 16 } else { 0 };
    let vertex = |(v, c): (&ok_pak_assets::SkinVertex, &[f32; 4])| StaticVertex {
        pos: at.transform_point3(Vec3::from(v.pos)).to_array(),
        uv: v.uv,
        color: lit_stage_color(*c, at.transform_vector3(Vec3::from(v.normal)), part, light),
        cell: [0.0; 4],
        normal: [0.0, 0.0, 0.0, flags as f32],
    };
    part.vertices.iter().zip(&part.colors).map(vertex).collect()
}

/// Where the arena cage's twenty panels stand (EVOEF2_ARE's `XFENCE00`..): five a side, one side after the other.
/// By their own ends: only so do the four sides meet at the corners.
fn cage_panel(group: u32) -> Vec3 {
    let (side, k) = ((group + 3) / 5 % 4, (group + 3) % 5);
    let along = 2.0 * k as f32 - 4.0;
    let [x, z] = [[along, 5.0], [5.0, -along], [-along, -5.0], [-5.0, along]][side as usize];
    Vec3::new(x, 2.2, z)
}

/// The painted slabs over the mountain's ring: EVOEF_YAM's `TILE01_01`.. (group 85 on) by column from -x and by row
/// from -z, and their quarter turns (the game's own table, 0x5512b0).
#[rustfmt::skip]
const SLABS: [[(u32, u8); 10]; 10] = [
    [(0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
    [(0, 0), (5, 3), (8, 3), (11, 3), (0, 0), (0, 0), (7, 0), (6, 0), (5, 0), (0, 0)],
    [(0, 0), (6, 3), (9, 3), (12, 3), (0, 0), (0, 0), (10, 0), (9, 0), (8, 0), (0, 0)],
    [(0, 0), (7, 3), (10, 3), (13, 3), (0, 0), (0, 0), (13, 0), (12, 0), (11, 0), (0, 0)],
    [(0, 0), (0, 0), (0, 0), (0, 0), (1, 0), (2, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
    [(0, 0), (0, 0), (0, 0), (0, 0), (3, 0), (4, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
    [(0, 0), (11, 2), (12, 2), (13, 2), (0, 0), (0, 0), (13, 1), (10, 1), (7, 1), (0, 0)],
    [(0, 0), (8, 2), (9, 2), (10, 2), (0, 0), (0, 0), (12, 1), (9, 1), (6, 1), (0, 0)],
    [(0, 0), (5, 2), (6, 2), (7, 2), (0, 0), (0, 0), (11, 1), (8, 1), (5, 1), (0, 0)],
    [(0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0), (0, 0)],
];

/// The mountain's floor. shortcut: the slabs never break, as those under a thrown fighter do; add `efc_yam_break` when
/// its rules are known
fn stage_slabs(r: &Renderer, root: &Path, code: &str, floor: f32, light: Option<&crate::gpu::StageLight>) -> Result<Vec<StaticMesh>> {
    let path = root.join(match code {
        "YAM" => "stages/effects/evoef_yam.glb",
        "YAM_OLD" => "stages/effects/ef_yam.glb",
        _ => return Ok(Vec::new()),
    });
    if !kumite_fs::exists(&path) {
        return Ok(Vec::new());
    }
    let model = Model::from_glb(&kumite_fs::read(&path)?)?;
    // (one mesh a material)
    let mut meshes: std::collections::BTreeMap<Option<u32>, (&ok_pak_assets::vf4::Part, Vec<StaticVertex>, Vec<u32>)> = std::collections::BTreeMap::new();
    for (column, slabs) in SLABS.iter().enumerate() {
        for (row, &(slab, quarter)) in slabs.iter().enumerate() {
            let at = Mat4::from_translation(Vec3::new(column as f32 - 4.5, floor, row as f32 - 4.5)) * Mat4::from_rotation_y(f32::from(quarter) * std::f32::consts::FRAC_PI_2);
            for part in model.parts.iter().filter(|p| p.display == Some(85 + slab)) {
                let (_, vertices, indices) = meshes.entry(part.material).or_insert((part, Vec::new(), Vec::new()));
                let base = vertices.len() as u32;
                vertices.extend(placed_vertices(part, at, light, false));
                indices.extend(part.indices.iter().map(|i| base + i));
            }
        }
    }
    Ok(meshes.into_values().map(|(part, vertices, indices)| r.static_mesh(&vertices, &indices, texture(r, part))).collect())
}

fn stage_fences(r: &Renderer, root: &Path, code: &str, floor: f32, light: Option<&crate::gpu::StageLight>) -> Result<Vec<FencePiece>> {
    let cage = root.join("stages/effects/evoef2_are.glb");
    if code == "ARE" && kumite_fs::exists(&cage) {
        let model = Model::from_glb(&kumite_fs::read(&cage)?)?;
        let piece = |part: &ok_pak_assets::vf4::Part| {
            let at = cage_panel(part.display.filter(|&g| g < 20)?) + Vec3::Y * floor;
            let vertices = placed_vertices(part, Mat4::from_translation(at), light, true);
            // (it never breaks)
            Some(FencePiece { mesh: r.static_mesh(&vertices, &part.indices, texture(r, part)).blended(14), panels: [at; 2], states: 0b1111 })
        };
        return Ok(model.parts.iter().filter_map(piece).collect());
    }
    let path = root.join("gameplay/fences.json");
    if !kumite_fs::exists(&path) {
        return Ok(Vec::new());
    }
    let table: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&path)?)?;
    let stage = &table["stages"][code];
    let Some(file) = stage["file"].as_str() else { return Ok(Vec::new()) };
    let model = Model::from_glb(&kumite_fs::read(&root.join(file))?)?;
    let panels = stage["panels"].as_array().context("fence panels missing")?;
    let posts = stage["posts"].as_array().context("fence posts missing")?;
    anyhow::ensure!(panels.len() == 24 && posts.len() == 24, "invalid fence layout");
    let pos = |v: &serde_json::Value| -> Result<Vec3> {
        let p = v["position"].as_array().context("fence position missing")?;
        anyhow::ensure!(p.len() == 3, "invalid fence position");
        let mut xyz = [0.0; 3];
        for (i, c) in p.iter().enumerate() {
            xyz[i] = c.as_f64().context("invalid fence coordinate")? as f32;
            anyhow::ensure!(xyz[i].is_finite(), "nonfinite fence coordinate");
        }
        Ok(Vec3::from(xyz) + Vec3::Y * floor)
    };
    let mut out = Vec::new();
    for i in 0..24 {
        let neighbours = [pos(&panels[i])?, pos(&panels[(i + 23) % 24])?];
        // efc_fence_def_disp: a post survives until both adjoining panels
        // break. Its two remaining rail ends follow those panels separately.
        for (entry, object, states, mirrored, extra) in
            [(&panels[i], "object", 0b0101, false, false), (&posts[i], "object", 0b0111, false, false), (&posts[i], "remnant", 0b0100, false, true), (&posts[i], "remnant", 0b0010, true, false)]
        {
            let Some(group) = entry[object].as_u64().and_then(|v| u32::try_from(v).ok()) else { continue };
            let yaw = entry["yaw"].as_i64().context("fence yaw missing")? + if extra { entry["remnant_yaw"].as_i64().unwrap_or(0) } else { 0 };
            let rotation = glam::Quat::from_rotation_y(yaw as f32 * std::f32::consts::TAU / 65536.0);
            let transform = Mat4::from_scale_rotation_translation(Vec3::new(if mirrored { -1.0 } else { 1.0 }, 1.0, 1.0), rotation, pos(entry)?);
            for part in model.parts.iter().filter(|p| p.display == Some(group)) {
                // These are eobj_alphalight_put objects (0x2670a0),
                // drawn in disp_effect_fence after the fighters.
                let vertices = placed_vertices(part, transform, light, true);
                let mesh = r.static_mesh(&vertices, &part.indices, texture(r, part));
                let mesh = mesh.blended(14);
                out.push(FencePiece { mesh, panels: neighbours, states });
            }
        }
    }
    Ok(out)
}

fn stage_animations(r: &Renderer, root: &Path, record: &serde_json::Value, parts: &[&ok_pak_assets::vf4::Part]) -> Result<Vec<StageAnimation>> {
    let Some(file) = record["animation"].as_str() else { return Ok(Vec::new()) };
    let table: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join(file))?)?;
    anyhow::ensure!(table["format"] == "vf4evo_stage_textures", "unknown stage texture animation format");
    let mut out = Vec::new();
    for track in table["tracks"].as_array().context("stage animation tracks missing")? {
        let materials: Vec<u64> = track["materials"].as_array().context("stage animation materials missing")?.iter().filter_map(|v| v.as_u64()).collect();
        let files = track["frames"].as_array().context("stage animation frames missing")?;
        let speed = track["speed"].as_f64().context("stage animation speed missing")? as f32;
        // Share frames between materials with the same sampler, tint and alpha
        // behavior, just as for their static textures.
        let mut bound = vec![false; parts.len()];
        for (i, part) in parts.iter().enumerate() {
            if bound[i] || !part.material.is_some_and(|m| materials.contains(&u64::from(m))) {
                continue;
            }
            let targets: Vec<usize> = parts
                .iter()
                .enumerate()
                .filter_map(|(i, p)| {
                    (p.tiled == part.tiled && p.color == part.color && (p.blend == Blend::Opaque) == (part.blend == Blend::Opaque) && p.material.is_some_and(|m| materials.contains(&u64::from(m))))
                        .then_some(i)
                })
                .collect();
            for &target in &targets {
                bound[target] = true;
            }
            let clock = vf4::stage::TextureClock::new(files.len(), speed).context("invalid stage animation timing")?;
            let mut frames = Vec::with_capacity(files.len());
            for file in files {
                let file = file.as_str().context("stage animation frame path missing")?;
                let mut decoder = png::Decoder::new(std::io::Cursor::new(kumite_fs::read(&root.join(file))?));
                decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
                let mut reader = decoder.read_info()?;
                let mut bytes = vec![0; reader.output_buffer_size().context("stage animation image too large")?];
                let info = reader.next_frame(&mut bytes)?;
                anyhow::ensure!(info.color_type == png::ColorType::Rgba, "stage animation frame must be RGBA");
                bytes.truncate(info.buffer_size());
                frames.push(image_texture(r, part, &ok_pak_assets::Image { width: info.width, height: info.height, rgba: bytes }));
            }
            crate::note!("stage texture {}: {} frames on {} parts", track["name"], frames.len(), targets.len());
            out.push(StageAnimation { clock, frames, targets });
        }
    }
    Ok(out)
}

pub struct Scene {
    pub setup: Setup,
    pub fight: Fight,
    bodies: [Body; 2],
    stage: Vec<StaticMesh>,
    fences: Vec<FencePiece>,
    stage_animations: Vec<StageAnimation>,
    lighting: Option<lighting::Lighting>,
    water: Option<reflections::WaterSurface>,
    ripples: Option<reflections::Ripples>,
    tunnel: Option<dural::Tunnel>,
    great_wall: Option<great_wall::GreatWall>,
    scenery: Option<scenery::Scenery>,
    snow: Option<snow::Snow>,
    search_lights: Option<vf4::lighting::SearchLights>,
    /// the fighters' light in the fight and in entrances and victory poses
    lights: [Option<crate::gpu::StageLight>; 2],
    pub camera: Camera,
    pub vf4cam: Option<vf4::camera::Camera>,
    motion_camera: vf4::camera::MotionCamera,
    /// the way the fighters' shadows fall on this stage (its record's +0x3c, `set_shadow_vec` 0x2b4200)
    shadow_vec: Vec3,
    shadow_strength: f32,
    /// `--cpu`: P2 the CPU (crate::rules::cpu); `--ai 1,2`: those players
    cpu: [Option<vf4::cpu::Cpu>; 2],
    pub training: Option<vf4::training::Training>,
    pub command: Option<vf4::command::Training>,
    command_front: Option<crate::menu::Front>,
    /// Where Command Training counts down over the opponent.
    count_plate: Option<(u8, [f32; 2])>,
    /// the stage's music (stages.json's bgm; Training's by P1's character), looped from its loop point
    pub music: Option<ok_pak_assets::sound::Track>,
    /// the sound effects this step asked for (Scene::sounds; the caller plays them)
    pub sounds: Vec<ok_pak_assets::sound::Sound>,
    /// gameplay/sounds.json and audio/se.json, and the pack's root
    pub sound_ids: serde_json::Value,
    se: serde_json::Value,
    pub root: std::path::PathBuf,
    pub hud: Option<crate::hud::Hud>,
}

/// Stage `code`'s music: its stages.json bgm (`current_stgsnd` +2), the training rooms' by P1's character
/// (`chara_to_stage_bgm`; Goh's and Brad's none: the PS2 picks one of the first 13 at random, here the first), as
/// audio/music.json converted it.
pub fn music(root: &Path, code: &str, char_id: usize) -> Option<ok_pak_assets::sound::Track> {
    let json = |f: &str| kumite_fs::read(&root.join(f)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok());
    let (stages, tracks) = (json("gameplay/stages.json")?, json("audio/music.json")?);
    let stage = stages["stages"].as_array()?.iter().find(|s| s["code"] == code)?;
    let training = &stages["training_bgm_by_character"];
    let bgm = if stage["bgm"].is_null() && code.starts_with("TRA") { training.get(char_id).filter(|b| !b.is_null()).or(training.get(0))? } else { &stage["bgm"] };
    let t = &tracks["tracks"][bgm["disc"].as_str()?];
    let mut track = ok_pak_assets::sound::Track::plain(&root.join(t["file"].as_str()?), true);
    track.loop_at = t["loop_seconds"].as_f64().unwrap_or(0.0);
    Some(track)
}

pub fn stream_music(root: &Path, sounds: &serde_json::Value, id: usize, looping: bool) -> Option<ok_pak_assets::sound::Track> {
    let sound = &sounds["ids"][id];
    if sound[0].as_u64()? != 32766 {
        return None;
    }
    stream_track(root, sounds, sound[1].as_u64()? as usize, looping)
}

pub fn stream_track(root: &Path, sounds: &serde_json::Value, index: usize, looping: bool) -> Option<ok_pak_assets::sound::Track> {
    let stream = sounds["streams"][index][0].as_str()?;
    let tracks: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join("audio/music.json")).ok()?).ok()?;
    let t = &tracks["tracks"][format!("VF4STRMS/{}", stream.to_uppercase())];
    let mut track = ok_pak_assets::sound::Track::plain(&root.join(t["file"].as_str()?), looping);
    track.loop_at = t["loop_seconds"].as_f64().unwrap_or(0.0);
    Some(track)
}

/// MOTHEAD type 2 is pp_cv: category in the high byte, index in the low
/// byte (cv_req 0x2cca20). Voices use each character's bank, not SE_FD.
pub fn character_voice(root: &Path, ids: &serde_json::Value, se: &serde_json::Value, character: usize, side: usize, code: i32) -> Option<ok_pak_assets::sound::Sound> {
    let code = usize::try_from(code).ok()?;
    let category = ["attack", "throw", "win", "special", "damage", "lose", "victory", "fall", "enter", "continue"].get(code >> 8)?;
    let ch = &ids["characters"][character];
    let id = ch[if side == 0 { "voice_1p" } else { "voice_2p" }][*category][code & 255].as_u64()? as usize;
    let entry = if id < 3201 { &ids["ids"][id] } else { &ids["added"][id - 3201] };
    let (set, seq) = (entry[0].as_i64()?, entry[1].as_u64()?);
    let file = if set == 0x7ffd {
        let stream = ids["streams"][seq as usize][0].as_str()?;
        let tracks: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join("audio/music.json")).ok()?).ok()?;
        root.join(tracks["tracks"][format!("VF4STRMS/{}", stream.to_uppercase())]["file"].as_str()?)
    } else if (0..0x7ffd).contains(&set) {
        let bank = ids["sound_file"][ch["voice_bank"].as_u64()? as usize][0].as_str()?;
        let bank = Path::new(bank).file_stem()?.to_str()?.to_uppercase();
        root.join(se["banks"][bank]["sequences"][format!("{set}_{seq}")].as_str()?)
    } else {
        return None;
    };
    Some(ok_pak_assets::sound::Sound { file, volume: 1.0, speed: 1.0, voice: Some(48 + side as u8), loop_at: None })
}

/// The `arg` value of a command line option.
pub fn arg(args: &[String], name: &str) -> Option<String> {
    args.iter().position(|a| a == name).and_then(|i| args.get(i + 1)).cloned()
}

/// Where the breath leaves a head joint (`efc_cas_breath_ctrl`).
pub const MOUTH: Vec3 = Vec3::new(0.23, 0.0, -0.06);

fn texture(r: &Renderer, p: &ok_pak_assets::vf4::Part) -> Arc<crate::gpu::Texture> {
    match &p.texture {
        Some(t) => image_texture(r, p, t),
        None => r.texture(1, 1, &p.color.map(|c| (c.clamp(0.0, 1.0) * 255.0) as u8)),
    }
}

fn image_texture(r: &Renderer, p: &ok_pak_assets::vf4::Part, t: &ok_pak_assets::Image) -> Arc<crate::gpu::Texture> {
    // (an opaque material's alpha is a gloss factor for an added pass, not see-through: vf4conv's gltf.rs; the
    // material's diffuse tints its texture, bind_texture_mater_list2: Lion's vest, Akira's belt)
    let opaque = |t: &ok_pak_assets::Image| -> Vec<u8> {
        let mut rgba = t.rgba.clone();
        if p.color != [1.0; 4] {
            for px in rgba.as_chunks_mut::<4>().0 {
                for (v, c) in px.iter_mut().zip(p.color) {
                    *v = (*v as f32 * c.clamp(0.0, 1.0)).round() as u8;
                }
            }
        }
        if p.blend == Blend::Opaque {
            rgba.iter_mut().skip(3).step_by(4).for_each(|a| *a = 255);
        }
        rgba
    };
    // (always filtered, as the PS2's: sharp texels of brick and marble sparkle as the camera moves)
    match [p.tiled, p.tiled_v] {
        [true, true] => r.texture_filtered(t.width, t.height, &opaque(t)),
        axes => r.texture_addressed(t.width, t.height, &opaque(t), axes),
    }
}

/// A part's lighting for kumite_render: 5, or 6 for chrome plus a tenth of its highlight over the tint already in its
/// texture (Dural's body: 1 over 0.5), at most 4. An older engine takes any of these for plain 6.
fn lighting(p: &ok_pak_assets::vf4::Part) -> f32 {
    if p.mapping_flags & 0x0c == 0 {
        return 5.0;
    }
    // shortcut: one grey strength, a coloured highlight needs its own vertex colour
    let (shine, tint) = (p.specular.iter().sum::<f32>(), p.color[..3].iter().sum::<f32>());
    6.0 + (shine / tint.max(0.1)).min(4.0) / 10.0
}

pub fn body(r: &Renderer, model: &Model, rig: &[vf4::data::Joint], shadow: bool) -> Body {
    let joints = model.joints.iter().zip(&model.inverse_bind).map(|(name, ib)| (rig.iter().position(|j| &j.name == name).unwrap_or(0), *ib)).collect();
    let mut pieces = model
        .parts
        .iter()
        .filter(|p| !p.indices.is_empty())
        .map(|p| {
            // (lit as VF4's GL-like El3D does: kumite_render's lighting 5, the ambient by the material's own share)
            // (a two-layer cloth, object flag 0x4000: Lau's apron, Pai's cloth, each layer and its `_u` underside on one
            // plane, wound the other way; the PS2 shows each from its own side) shortcut: each layer 2 mm out to the side
            // its triangles face, not culled (kumite_render draws both sides)
            let mut out = vec![Vec3::ZERO; p.vertices.len()];
            if p.display_flags & 0x4000 != 0 {
                for t in p.indices.as_chunks::<3>().0 {
                    let [a, b, c] = t.map(|i| p.vertices.get(i as usize).map_or(Vec3::ZERO, |v| Vec3::from(v.pos)));
                    let n = (b - a).cross(c - a);
                    t.iter().for_each(|&i| out.get_mut(i as usize).into_iter().for_each(|o| *o += n));
                }
            }
            let v: Vec<SkinVertex> = p
                .vertices
                .iter()
                .zip(&out)
                .map(|(v, o)| SkinVertex {
                    pos: (Vec3::from(v.pos) + o.normalize_or_zero() * 0.002).to_array(),
                    uv: v.uv,
                    joints: v.joints,
                    weights: v.weights,
                    normal: v.normal,
                    // set_rob_alpha_mode (0x2bbe90), TEST 0x5140B:
                    // alpha >= 64/128 writes depth; lower alpha blends only.
                    look: [if p.display_flags & 0x4000 != 0 { -1.0 } else { 0.0 }, lighting(p), p.ambient, 128.0 / 255.0],
                })
                .collect();
            // (the blended parts drawn after the others)
            let from = if matches!(p.blend, Blend::Blend | Blend::Add) { 0 } else { p.indices.len() };
            Piece {
                model: r.skinned(&v, &p.indices, from, [from, from], texture(r, p)),
                group: p.group.clone(),
                expression: (p.name.starts_with("t_kao_") || p.name.starts_with("t_matuge_")),
                cloth: cloth::Cloth::new(p, &v),
                shadow_offset: None,
                cloth_parent: None,
            }
        })
        .collect::<Vec<_>>();
    let parts: Vec<_> = model.parts.iter().filter(|p| !p.indices.is_empty()).collect();
    for i in 0..pieces.len() {
        let Some(name) = parts[i].name.strip_suffix("_u") else { continue };
        if let Some(front) = parts.iter().position(|p| p.name == name) {
            let mapping = pieces[i].cloth.as_ref().zip(pieces[front].cloth.as_ref()).and_then(|(back, front)| back.mapping_from(front));
            pieces[i].cloth_parent = mapping.map(|mapping| (front, mapping));
        }
    }
    // the drop shadow (make_shadow_mesh 0x2b4d20): the body's own triangles flattened on the floor, one mesh a fighter
    // on its first piece (the renderer's shadow picture takes four models)
    let (mut sv, mut si) = (Vec::new(), Vec::new());
    for (piece, p) in pieces.iter_mut().zip(model.parts.iter().filter(|p| !p.indices.is_empty())) {
        if p.group.as_deref().is_some_and(|g| !g.ends_with("_0")) {
            continue;
        }
        let base = sv.len() as u32;
        piece.shadow_offset = Some(sv.len());
        sv.extend(p.vertices.iter().map(|v| SkinVertex { pos: v.pos, uv: v.uv, joints: v.joints, weights: v.weights, normal: v.normal, look: [0.0; 4] }));
        si.extend(p.indices.iter().map(|i| i + base));
    }
    let shadow_piece = pieces.iter().position(|p| shadow && p.group.is_none());
    if let Some(i) = shadow_piece {
        r.set_shadow(&mut pieces[i].model, &sv, &si);
    }
    Body { pieces, joints, faces: Vec::new(), talking: None, shadow_piece }
}

impl Body {
    pub fn upload(&self, r: &Renderer, worlds: &[Mat4]) {
        let bones: Vec<Mat4> = self.joints.iter().map(|(j, ib)| worlds.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib).collect();
        for p in &self.pieces {
            r.update_bones(&p.model, &bones);
            if let Some(cloth) = &p.cloth {
                cloth.upload(r, &p.model, &bones, self.shadow_piece.zip(p.shadow_offset).map(|(i, offset)| (&self.pieces[i].model, offset)));
            }
        }
    }

    fn step_cloth(&mut self, setup: &Setup, fight: &Fight, i: usize, override_pose: Option<&[Mat4]>) {
        if !self.pieces.iter().any(|p| p.cloth.is_some()) {
            return;
        }
        let pose = override_pose.map_or_else(|| setup.pose(i, fight.displayed(i)), |p| p.to_vec());
        let data = &setup.fighters[i];
        self.advance_cloth(&pose, &data.joints, &data.spheres, setup.stage.floor_y, fight.frame);
    }
    pub fn advance_cloth(&mut self, pose: &[Mat4], joints: &[vf4::data::Joint], spheres: &[vf4::data::Sphere], floor: f32, frame: u64) {
        let bones: Vec<_> = self.joints.iter().map(|(j, ib)| pose.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib).collect();
        let spheres: Vec<_> = spheres
            .iter()
            .filter_map(|s| {
                let j = joints.iter().position(|j| j.name == s.joint)?;
                Some((pose.get(j)?.transform_point3(s.offset.into()), s.radius))
            })
            .collect();
        for piece in self.pieces.iter_mut().filter(|p| p.cloth_parent.is_none()) {
            if let Some(cloth) = &mut piece.cloth {
                cloth.step(&bones, &spheres, floor, frame);
            }
        }
        for i in 0..self.pieces.len() {
            if let Some((parent, mapping)) = self.pieces[i].cloth_parent.clone() {
                let positions = self.pieces[parent].cloth.as_ref().map(|c| c.positions().to_vec());
                if let (Some(positions), Some(cloth)) = (positions, self.pieces[i].cloth.as_mut()) {
                    cloth.follow(&positions, &mapping);
                }
            }
        }
    }
}

/// Stage resources shared by standalone VF4 and the mixed-fighter renderer.
pub struct Arena {
    stage: Vec<StaticMesh>,
    fences: Vec<FencePiece>,
    stage_animations: Vec<StageAnimation>,
    lighting: Option<lighting::Lighting>,
    water: Option<reflections::WaterSurface>,
    ripples: Option<reflections::Ripples>,
    tunnel: Option<dural::Tunnel>,
    great_wall: Option<great_wall::GreatWall>,
    scenery: Option<scenery::Scenery>,
    snow: Option<snow::Snow>,
    /// The top of what is walked on: snow and sand lie over the bare floor.
    surface: f32,
    camera: Camera,
    lights: [Option<crate::gpu::StageLight>; 2],
    shadow_vec: Vec3,
    shadow_strength: f32,
}

/// How much the fighters' shadows darken the floor of `code`. The original (disp_stencil_screen 0x1e9a40) takes one
/// colour, g_shadow_col 0x46ca70, off the picture; here it is that colour's share of the floor's own brightness.
/// shortcut: a share, not a subtraction (light and dark parts of one floor differ), until the renderer can subtract
fn shadow_strength(code: &str) -> f32 {
    match code {
        "WAV" | "VIP" => 0.,
        "CAS" => 0.16,
        "DUR" | "DUR_OLD" | "EDT" | "TRA1" | "TRA2" | "TRA3" | "TRA4" | "VF1_01" | "VF1_02" => 0.21,
        "ARE_OLD" | "BAN" | "CAS_OLD" | "VF1_04" | "VF1_05" | "VF1_08" | "VF1_09" => 0.28,
        "VF1_06" | "VF1_07" => 0.37,
        "CAV_OLD" | "HBR" | "HBR_OLD" | "ROM" | "ROM_OLD" | "SUI" => 0.46,
        "BAN_OLD" | "CAV" | "GDN_OLD" | "NOH" | "NOH_OLD" | "SUI_OLD" => 0.55,
        "ARE" | "DJO_OLD" | "GDN" | "UMI" => 0.7,
        "DJO" | "NYC" | "NYC_OLD" | "UMI_OLD" | "VF1_03" | "YAM" | "YAM_OLD" => 0.9,
        _ => 0.2,
    }
}

/// The arena's light on a fighter at `centre` with the searchlight of its side, and the way to that light.
fn searched(lights: &vf4::lighting::SearchLights, mut base: crate::gpu::StageLight, camera: &Camera, side: usize, (centre, tilt): (Vec3, i16)) -> (crate::gpu::StageLight, Vec3) {
    let view = camera.eye - camera.target;
    let light = lights.fighter(side, centre, vf4::lighting::angle(view.x, view.z), tilt);
    base.ambient *= light.ambient_scale;
    base.key = light.color;
    base.toward = light.toward;
    (base, Vec3::from(lights.positions[side]) - centre)
}

pub fn read_model(path: &Path) -> Result<Model> {
    Model::from_glb(&kumite_fs::read(path).with_context(|| format!("reading {}", path.display()))?)
}

struct StageModel {
    record: serde_json::Value,
    model: Model,
}

impl StageModel {
    fn read(root: &Path, code: &str) -> Result<Self> {
        let m = vf4::manifest(root)?;
        let record = m["stages"].as_array().into_iter().flatten().find(|s| s["code"].as_str() == Some(code)).context("no such stage")?;
        let file = record["file"].as_str().context("stage model missing")?;
        Ok(Self { record: record.clone(), model: read_model(&root.join(file))? })
    }
}

/// The top of the parts that only cover the floor, a hand high at most.
fn covered(floor: f32, parts: impl Iterator<Item = impl Iterator<Item = f32>>) -> f32 {
    parts
        .map(|heights| heights.fold((f32::MAX, f32::MIN), |(low, high), y| (low.min(y), high.max(y))))
        .filter(|&(low, high)| low > floor - 0.2 && high < floor + 0.2)
        .fold(floor, |top, (_, high)| top.max(high))
}

impl Arena {
    pub fn load(r: &Renderer, root: &Path, stage_code: &str, setup: &Setup, training: bool) -> Result<Self> {
        Self::upload(r, root, stage_code, Some(setup), training, StageModel::read(root, stage_code)?)
    }

    /// The picker needs the same arena geometry, but no fighter rigs or move tables.
    pub fn preview(r: &Renderer, root: &Path, code: &str) -> Result<(Self, f32)> {
        let model = StageModel::read(root, code)?;
        let floor = model.record["floor_y"].as_f64().context("missing stage floor")? as f32;
        Ok((Self::upload(r, root, code, None, false, model)?, floor))
    }
    fn upload(r: &Renderer, root: &Path, stage_code: &str, setup: Option<&Setup>, training: bool, stage_model: StageModel) -> Result<Self> {
        let StageModel { record, model: st } = stage_model;
        let floor = if let Some(setup) = setup { setup.stage.floor_y } else { record["floor_y"].as_f64().context("missing stage floor")? as f32 };
        let stage_data: serde_json::Value = kumite_fs::read(&root.join("gameplay/stages.json")).ok().and_then(|data| serde_json::from_slice(&data).ok()).unwrap_or_default();
        let stage_rules = stage_data["stages"].as_array().and_then(|stages| stages.iter().find(|stage| stage["code"].as_str() == Some(stage_code)));
        let mode = if training { "free_training" } else { "normal" };
        let display_groups = stage_rules.and_then(|stage| stage["display_groups"][mode].as_array());
        // The VF1 light grid lives in the effect group. In the picker draw
        // its exported animated tiles directly over the dark ring.
        let preview_grid = setup.is_none() && stage_code == "VF1_03";
        let stage_parts: Vec<_> = st
            .parts
            .iter()
            .filter(|p| {
                !p.indices.is_empty()
                    && p.display.is_none_or(|g| {
                        // (BAN's group 2, the sky and hills its puddles show, comes before disp_stage's table: 0x2915cc)
                        (preview_grid && g == 1)
                            || (stage_code == "BAN" && g == 2)
                            // (what NOH's pond shows, in both modes)
                            || (stage_code == "NOH" && g == 1)
                            || display_groups.map_or_else(|| vf4::stage_draws(stage_code, g), |groups| groups.iter().any(|value| value.as_u64() == Some(u64::from(g))))
                    })
            })
            // (a pack from before the sliding mist has a placeholder picture in its place)
            .filter(|p| stage_code != "BAN" || !record["animation"].is_null() || !p.material.is_some_and(|m| m < 8))
            // NYC group 2 is the Free Training overlay (disp_stage 0x2917b0).
            .filter(|p| stage_code != "NYC" || p.display != Some(2) || training)
            // El3D_mirmap_calc_mat maps planar glass from its live scene.
            // Curved ornaments still need their original mapping path.
            .filter(|p| !(p.display_flags & 8 != 0 && p.blend == Blend::Blend) || reflections::glass_plane(p).is_some())
            // (an alpha-list object of flag 0x800 with an opaque picture, TRA1's windows and wall band: PCSX2 shows the
            // control room and the beige panels behind them, not their dark room pictures) shortcut: not drawn; find
            // the pass that gives them their run-time picture
            .filter(|p| {
                preview_grid || !(p.display_flags & 8 == 0 && p.display_flags & 0x80_0800 == 0x80_0800 && p.texture.as_ref().is_some_and(|t| t.rgba.iter().skip(3).step_by(4).all(|&a| a == 255)))
            })
            .collect();
        let light: Option<serde_json::Value> = kumite_fs::read(&root.join("gameplay/stage_light.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
        // Legacy rings with no static lighting rely on in-match effects.
        // Preserve the exported baked vertex colours in their absence.
        let scenery_light = light.as_ref().and_then(|v| stage_light(v, stage_code, "STAGE_LIGHT")).filter(|l| {
            setup.is_some() || !stage_code.ends_with("_OLD") || l.ambient != Vec3::ZERO || l.key != Vec3::ZERO || l.more.is_some_and(|lights| lights.iter().any(|(color, _)| *color != Vec3::ZERO))
        });
        let fences = stage_fences(r, root, stage_code, floor, scenery_light.as_ref())?;
        let stage_animations = stage_animations(r, root, &record, &stage_parts)?;
        let fence_group = stage_rules.and_then(|stage| stage["fence_groups"][mode].as_u64()).or_else(|| (stage_code == "NYC").then_some(0));
        let lighting = lighting::Lighting::load(r, root, stage_code, &stage_parts, scenery_light, fence_group)?;
        let mut stage: Vec<_> = stage_parts
            .iter()
            .map(|p| {
                if let Some(plane) = reflections::glass_plane(p) {
                    return reflections::glass(r, p, plane);
                }
                // disp_stage_fence's camera-position alpha light applies
                // to the exported stage group, including training-room
                // posts. Material alphaMode alone cannot identify this pass.
                let fence = fence_group.is_some_and(|group| p.display.map(u64::from) == Some(group));
                let v: Vec<StaticVertex> = p
                    .vertices
                    .iter()
                    .zip(&p.colors)
                    .map(|(v, c)| StaticVertex {
                        // (what the water shows lies exactly on the harbour's own sky and the cave's own rock: behind them)
                        pos: match stage_code {
                            "HBR" if p.display == Some(2) => v.pos.map(|x| if x.abs() > 100.0 { x * 1.01 } else { x }),
                            "CAV" | "CAV_OLD" if p.display == Some(2) => [v.pos[0] * 1.004, v.pos[1] - 0.03, v.pos[2] * 1.004],
                            _ => v.pos,
                        },
                        uv: v.uv,
                        color: lit_stage_color(*c, Vec3::from(v.normal), p, scenery_light.as_ref()),
                        cell: [0.0; 4],
                        normal: [0.0, 0.0, 0.0, (if p.display_flags & 0x200_0000 == 0 { 16 } else { 0 } | if fence { 32 } else { 0 }) as f32],
                    })
                    .collect();
                let mesh = if lighting.is_some() && p.has_normals && !p.has_colors && p.display_flags & 0x200_0000 == 0 {
                    r.dynamic_mesh(&v, &p.indices, texture(r, p))
                } else {
                    r.static_mesh(&v, &p.indices, texture(r, p))
                };
                if fence {
                    return mesh.blended(14);
                }
                match p.blend {
                    Blend::Add => mesh.blended(1),
                    Blend::Blend => mesh.blended(3),
                    Blend::Opaque | Blend::Cut => mesh,
                }
            })
            .collect();
        let tunnel = dural::Tunnel::load(r, root, stage_code)?;
        let great_wall = great_wall::GreatWall::load(r, root, stage_code, floor, training)?;
        let scenery = scenery::Scenery::load(r, root, stage_code, floor, scenery_light.as_ref())?;
        let snow = snow::Snow::load(r, root, stage_code, floor)?;
        let surface = snow.as_ref().map_or_else(|| covered(floor, stage_parts.iter().map(|p| p.vertices.iter().map(|v| v.pos[1]))), snow::Snow::surface_top);
        let reflection = reflections::receivers(r, stage_code, &stage_parts, floor);
        let water = reflections::WaterSurface::load(r, root, stage_code, floor)?;
        let reflection_height = water.as_ref().map(|w| w.height()).or_else(|| reflection.is_some().then_some(floor));
        let ripples = reflections::Ripples::load(r, stage_code, &stage_parts, scenery_light.as_ref(), &mut stage);
        stage.extend(reflection);
        stage.extend(stage_slabs(r, root, stage_code, floor, scenery_light.as_ref())?);
        for animation in &stage_animations {
            for &target in &animation.targets {
                stage[target].set_texture(animation.frames[0].clone());
            }
        }
        let mut camera = Camera::new(Vec3::ZERO, Vec3::Z, 34f32.to_radians());
        // El3D supplies byte colours to GS texture modulation and blending;
        // they are not linear-light intensities.
        camera.gamma = true;
        camera.reflection = reflection_height;
        camera.refraction = water.is_some();
        // (init_cam_etc 0x2178a0's nlPerspective: near 0.1, far 1000, PCSX2's 0x736374; NYC's sky stands 750 m away)
        // (the panoramas around VF1's rings stand 3 km away)
        camera.clip = Some((0.1, if stage_code.starts_with("VF1_") { 5000. } else { 1000. }));
        camera.light = light.as_ref().and_then(|v| rob_light(v, stage_code));
        // (three arenas have a light of their own for the poses)
        let lights = [camera.light, light.as_ref().and_then(|v| stage_light(v, stage_code, "ROB_LIGHT2")).or(camera.light)];
        camera.fog = scenery.as_ref().and_then(scenery::Scenery::fog).unwrap_or_else(|| stage_fog(stage_rules, light.as_ref(), stage_code));
        if camera.light.is_none() {
            crate::note!("no ROB_LIGHT for stage {stage_code} in gameplay/stage_light.json");
        }
        // (collision.json's stage records name the stage "TRA1 STAGE", the pack's code TRA1)
        let shadow_vec = setup
            .and_then(|s| s.common.collision["stages"].as_array())
            .into_iter()
            .flatten()
            .find(|s| s["name"].as_str().and_then(|n| n.split(' ').next()) == Some(stage_code))
            .and_then(|s| s["shadow_vec"].as_array().map(|v| Vec3::from_slice(&v.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).chain([0.0; 3]).take(3).collect::<Vec<_>>())))
            .unwrap_or(Vec3::new(1.0, -1.0, 0.2));
        Ok(Self { stage, fences, stage_animations, lighting, water, ripples, tunnel, great_wall, scenery, snow, surface, camera, lights, shadow_vec, shadow_strength: shadow_strength(stage_code) })
    }

    pub fn step(&mut self, setup: &Setup, fight: &Fight, hp: [i32; 2], phase: vf4::fight::Phase) {
        if let Some(snow) = &mut self.snow {
            snow.advance();
        }
        if let Some(wall) = &mut self.great_wall {
            wall.step();
        }
        if let Some(scenery) = &mut self.scenery {
            scenery.step();
        }
        if let Some(ripples) = &mut self.ripples {
            ripples.step();
        }
        if let Some(tunnel) = &mut self.tunnel {
            tunnel.step(hp, phase);
        }
        if let Some(water) = &mut self.water {
            water.step(setup, fight);
        }
        if let Some(lighting) = &mut self.lighting {
            lighting.step(fight, &self.camera);
        }
        self.animate_textures();
    }
    pub fn snow_contacts(&mut self, points: impl Iterator<Item = (usize, [Vec3; 3])>) {
        for (seat, contacts) in points {
            if let Some(snow) = &mut self.snow {
                for (probe, p) in contacts.into_iter().enumerate() {
                    snow.contact(seat, probe, p)
                }
            }
            if let Some(scenery) = &mut self.scenery {
                scenery.touch(seat, contacts);
            }
        }
    }
    /// A fighter's mouth, and how much life (0..=1) is left: breath shows in the cold.
    pub fn breathe(&mut self, seat: usize, mouth: Vec3, life: f32) {
        if let Some(scenery) = &mut self.scenery {
            scenery.breathe(seat, mouth, life);
        }
    }

    pub fn preview_step(&mut self) {
        if let Some(snow) = &mut self.snow {
            snow.advance();
        }
        if let Some(wall) = &mut self.great_wall {
            wall.step();
        }
        if let Some(scenery) = &mut self.scenery {
            scenery.step();
        }
        if let Some(ripples) = &mut self.ripples {
            ripples.step();
        }
        if let Some(tunnel) = &mut self.tunnel {
            tunnel.step([vf4::fight::MAX_HP; 2], vf4::fight::Phase::Ready);
        }
        self.animate_textures();
    }
    fn animate_textures(&mut self) {
        for animation in &mut self.stage_animations {
            let before = animation.clock.frame();
            animation.clock.step();
            let frame = animation.clock.frame();
            if frame != before {
                for &target in &animation.targets {
                    self.stage[target].set_texture(animation.frames[frame].clone());
                }
            }
        }
    }

    /// A fighter's own light in an arena with searchlights, and the way its shadow falls from.
    pub fn searchlight(&self, camera: &Camera, side: usize, anchor: (Vec3, i16)) -> Option<(crate::gpu::StageLight, Vec3)> {
        Some(searched(self.lighting.as_ref()?.search.as_ref()?, self.camera.light?, camera, side % 2, anchor))
    }

    pub fn camera(&self, cam: &mut Camera, pair: [Vec3; 2], floor: f32) {
        cam.gamma = self.camera.gamma;
        cam.reflection = self.camera.reflection;
        cam.refraction = self.camera.refraction;
        cam.clip = self.camera.clip;
        cam.light = self.camera.light;
        cam.fog = self.camera.fog;
        // The mixed match can face the foreground scaffolding from outside the
        // native camera paths. Keep geometry above the floor out of its view.
        // The raised banks are part of the floor. A cut at the bare stone
        // height punches holes into the snow or sand between the camera and fighters.
        cam.cutaway = Some((pair.map(|p| p.with_y(self.surface)), 0.35));
        cam.cutaway_all = true;
        cam.shadow =
            Some(crate::gpu::Shadow { toward: -self.shadow_vec.normalize_or(Vec3::NEG_Y), floor, colour: Vec3::ZERO, alpha: Some(self.shadow_strength), around: Some(pair.map(|p| p.with_y(floor))) });
    }

    pub fn meshes(&mut self, r: &Renderer, setup: &Setup, fight: &Fight, eye: Vec3) -> Vec<&StaticMesh> {
        self.visible(r, eye, [0, 1].map(|i| setup.hips(i, &fight.f[i])), |at| fight.fence_broken(at))
    }
    pub fn preview_meshes(&mut self, r: &Renderer, eye: Vec3, pair: [Vec3; 2]) -> Vec<&StaticMesh> {
        self.visible(r, eye, pair, |_| false)
    }
    fn visible(&mut self, r: &Renderer, eye: Vec3, pair: [Vec3; 2], broken: impl Fn(Vec3) -> bool) -> Vec<&StaticMesh> {
        if let Some(water) = &mut self.water {
            water.update(r);
        }
        if let Some(ripples) = &self.ripples {
            ripples.update(r, &mut self.stage);
        }
        if let Some(lighting) = &mut self.lighting {
            lighting.update(r, &mut self.stage, pair, eye);
        }
        if let Some(snow) = &mut self.snow {
            snow.update(r, eye);
        }
        if let Some(wall) = &mut self.great_wall {
            wall.update(r, eye, pair[0].midpoint(pair[1]));
        }
        if let Some(scenery) = &mut self.scenery {
            scenery.update(r, eye, pair[0].midpoint(pair[1]));
        }
        self.great_wall
            .iter()
            .flat_map(great_wall::GreatWall::under_floor)
            .chain(&self.stage)
            .chain(self.great_wall.iter().flat_map(great_wall::GreatWall::meshes))
            .chain(self.snow.iter().flat_map(snow::Snow::meshes))
            .chain(self.scenery.iter().flat_map(scenery::Scenery::meshes))
            .chain(self.tunnel.iter_mut().flat_map(|tunnel| tunnel.meshes(r)))
            .chain(self.lighting.iter().flat_map(|l| l.meshes()))
            .chain(self.water.iter().flat_map(|w| [&w.refraction, &w.mesh]))
            .chain(
                self.fences
                    .iter()
                    .filter(|p| {
                        let state = usize::from(broken(p.panels[0])) + 2 * usize::from(broken(p.panels[1]));
                        p.states & (1 << state) != 0
                    })
                    .map(|p| &p.mesh),
            )
            .collect()
    }
}

// Some costumes, including Wolf's, have more than 160 joints. Only a
// fraction actually skin vertices. Keep root slot zero for cloth and
// compact the palette before building either the mesh or its shadow.
// The renderer reserves the last uniform for its optional model matrix.
pub fn costume_model(path: &Path) -> Result<Model> {
    let mut model = read_model(path)?;
    if model.joints.len() >= crate::gpu::MAX_BONES {
        let mut used = vec![false; model.joints.len()];
        used[0] = true;
        for v in model.parts.iter().flat_map(|p| &p.vertices) {
            for (&j, w) in v.joints.iter().zip(v.weights) {
                if w > 0. {
                    *used.get_mut(j as usize).context("invalid VF4 costume joint")? = true;
                }
            }
        }
        let mut map = vec![0; used.len()];
        let mut names = Vec::new();
        let mut matrices = Vec::new();
        for (i, _) in used.iter().enumerate().filter(|(_, yes)| **yes) {
            map[i] = names.len() as u16;
            names.push(model.joints[i].clone());
            matrices.push(*model.inverse_bind.get(i).context("missing VF4 costume bind matrix")?);
        }
        anyhow::ensure!(names.len() < crate::gpu::MAX_BONES, "VF4 costume skin exceeds GPU palette");
        for v in model.parts.iter_mut().flat_map(|p| &mut p.vertices) {
            v.joints = v.joints.map(|j| map.get(j as usize).copied().unwrap_or_default());
        }
        model.joints = names;
        model.inverse_bind = matrices;
    }
    Ok(model)
}

struct FighterModels {
    main: Model,
    faces: Vec<Model>,
    talking: Option<(Model, Vec<usize>)>,
}

impl FighterModels {
    fn read(f: &vf4::data::Fighter) -> Result<Self> {
        let main = costume_model(&f.model)?;
        let mut faces = Vec::with_capacity(f.faces.len());
        for path in &f.faces {
            faces.push(path.as_deref().map(read_model).transpose()?.unwrap_or_default());
        }
        let talking = if let Some((path, rig)) = &f.talking_face {
            let face = read_model(path)?;
            let slots = face.joints.iter().map(|name| rig.slot(name).with_context(|| format!("unmapped facial joint {name}"))).collect::<Result<Vec<_>>>()?;
            Some((face, slots))
        } else {
            None
        };
        Ok(Self { main, faces, talking })
    }

    fn upload(self, r: &Renderer, f: &vf4::data::Fighter) -> Body {
        let mut b = body(r, &self.main, &f.joints, true);
        b.faces = self.faces.iter().map(|face| body(r, face, &f.joints, false)).collect();
        b.talking = self.talking.map(|(face, slots)| TalkingFace { body: Box::new(body(r, &face, &[], false)), slots });
        b
    }
}

/// The camera of `shot`: its eye, target, roll and field of view.
fn film(camera: &mut Camera, (eye, target, roll, fov): vf4::camera::Shot) {
    // nlPerspective (0x1c74f0) at 45 degrees: 534.64 pixels a unit across, 579.41 (= 240 / tan 22.5) up (PCSX2
    // state 16's matrix 0x64a180), its middle at XYOFFSET's (256, 240) (the GS packets: 1792, 1808), so 16
    // lines more above it than below; the display (DISPLAY1 0x923ad0: DW 2560, MAGH 4, DH 448) shows the 512 x
    // 448 frame 4:3 (PCSX2's picture)
    let t = 1.0 / (fov.to_radians() / 2.0).tan();
    let (across, up) = (534.64 / 579.41 * t * 240.0 / 256.0 / 0.75, t * 240.0 / 224.0);
    (camera.eye, camera.target, camera.roll) = (eye, target, roll);
    (camera.fov_y, camera.y_stretch, camera.y_shift) = (2.0 * (1.0 / across).atan(), up / across, -16.0 / 224.0);
}

/// A loaded match.
pub enum Loaded {
    Two(Box<Scene>),
    Four(Box<melee::Four>),
}

/// A fight loading in steps, so that the screen lives between them.
pub struct Loader {
    args: Vec<String>,
    codes: Vec<String>,
    /// Four fighters by this rule.
    four: Option<Rule>,
    stage_code: String,
    command_demo: Option<u16>,
    command_mode: bool,
    step: usize,
    common: Option<(serde_json::Value, vf4::data::Common)>,
    fighters: Vec<vf4::data::Fighter>,
    setup: Option<Setup>,
    party: Option<Party>,
    models: Option<FighterModels>,
    bodies: Vec<Body>,
    stage: Option<StageModel>,
    arena: Option<Arena>,
}

impl Loader {
    pub fn new(args: &[String]) -> Result<Self> {
        let command_demo = arg(args, "--command-demo").map(|id| id.parse::<u16>()).transpose().context("--command-demo needs a CMTR move number")?;
        let command_mode = args.iter().any(|a| a == "--command-training") || command_demo.is_some();
        let named = |name: &str, other: &str| arg(args, name).unwrap_or_else(|| other.into()).to_uppercase();
        let four = arg(args, "--four").map(|rule| if rule == "teams" { Rule::Teams } else { Rule::Free });
        let codes = if four.is_some() {
            named("--fighters", "AKI,SAR,LAU,WOL").split(',').map(str::to_owned).collect()
        } else {
            vec![named("--player", "AKI"), named("--opponent", if command_mode { "DUR" } else { "LAU" })]
        };
        anyhow::ensure!(codes.len() == if four.is_some() { SEATS } else { 2 }, "--fighters needs four names");
        Ok(Self {
            codes,
            four,
            stage_code: named("--stage", if command_mode { "TRA1" } else { "ARE" }),
            args: args.to_vec(),
            command_demo,
            command_mode,
            step: 0,
            common: None,
            fighters: Vec::new(),
            setup: None,
            party: None,
            models: None,
            bodies: Vec::new(),
            stage: None,
            arena: None,
        })
    }

    /// The next step; the last one gives the fight.
    pub fn step(&mut self, r: &Renderer, root: &Path) -> Result<Option<Loaded>> {
        const ORDER: &str = "the loading steps are in order";
        let n = self.codes.len();
        let models = n + 2..3 * n + 2;
        match self.step {
            0 => self.common = Some((vf4::manifest(root)?, vf4::data::Common::load(root)?)),
            k if k <= n => {
                let (manifest, common) = self.common.as_ref().context(ORDER)?;
                let costume = self.codes[..k - 1].iter().filter(|c| **c == self.codes[k - 1]).count() % 2;
                self.fighters.push(vf4::data::Fighter::load(root, manifest, common, &self.codes[k - 1], costume)?);
            }
            k if k == n + 1 => {
                let (manifest, common) = self.common.take().context(ORDER)?;
                let fighters = std::mem::take(&mut self.fighters);
                if self.four.is_some() {
                    let party = vf4::party_of(root, &manifest, common, fighters.try_into().ok().context(ORDER)?, &self.stage_code)?;
                    self.setup = Some(party.pair(0, 1).clone());
                    self.party = Some(party);
                } else {
                    self.setup = Some(vf4::setup_of(root, &manifest, common, fighters.try_into().ok().context(ORDER)?, &self.stage_code)?);
                }
            }
            k if models.contains(&k) => {
                let i = self.bodies.len();
                let fighter = match &self.party {
                    Some(party) => party.data(i),
                    None => &self.setup.as_ref().context(ORDER)?.fighters[i],
                };
                match self.models.take() {
                    None => self.models = Some(FighterModels::read(fighter)?),
                    Some(models) => self.bodies.push(models.upload(r, fighter)),
                }
            }
            k if k == models.end => self.stage = Some(StageModel::read(root, &self.stage_code)?),
            k if k == models.end + 1 => {
                let training = self.command_mode || self.args.iter().any(|a| a == "--training");
                self.arena = Some(Arena::upload(r, root, &self.stage_code, self.setup.as_ref(), training, self.stage.take().context(ORDER)?)?);
            }
            _ if self.four.is_some() => return melee::Four::new(root, self).map(|four| Some(Loaded::Four(Box::new(four)))),
            _ => return Scene::new(root, self).map(|scene| Some(Loaded::Two(Box::new(scene)))),
        }
        self.step += 1;
        Ok(None)
    }
}

/// What of a fighter marks snow and dust, the right and left foot and the hips, and where its breath comes from.
fn ground_points(setup: &Setup, i: usize, f: &vf4::fight::Fighter) -> ([Option<Vec3>; 3], Option<Vec3>) {
    let pose = setup.pose(i, f);
    let joint = |name: &str| setup.fighters[i].joints.iter().position(|j| j.name == name).and_then(|j| pose.get(j));
    (["k_asi_r", "k_asi_l", "k_kosi"].map(|name| joint(name).map(|m| m.w_axis.truncate())), joint("j_kubi").map(|head| head.transform_point3(MOUTH)))
}

/// The camera of the flight over the arena or of the fighter entering.
fn entrance_shot(setup: &Setup, fight: &Fight) -> Option<vf4::camera::Shot> {
    let entrance = fight.entrance.as_ref()?;
    if let Some((n, t)) = entrance.flight() {
        return setup.cameras.flight(n, t);
    }
    let (i, pick) = entrance.entering()?;
    let f = &fight.f[i];
    setup.cameras.intro(setup.fighters[i].char_id, pick, (f.mot.f - 1.0).max(0.0), setup.model_transform(i, f), f.mot.mirror, &setup.stage)
}

/// game_appose_disp's Console_Mask bars and the white between them, on its 480 lines.
fn draw_entrance(p: &Painter, e: &vf4::fight::Entrance) {
    let picture = art::fit(p.screen);
    let bar = |from: f32, to: f32, colour: Color32| {
        let y = |line: f32| picture.top() + picture.height() * line / 480.0;
        p.rect_filled(Rect::from_min_max(pos2(p.screen.left(), y(from)), pos2(p.screen.right(), y(to))), 0.0, colour);
    };
    let (black, white) = e.cover();
    bar(60.0, 388.0, Color32::from_rgba_unmultiplied(240, 240, 240, (white * 255.0) as u8));
    bar(0.0, 60.0, Color32::BLACK);
    bar(388.0, 480.0, Color32::BLACK);
    p.rect_filled(p.screen, 0.0, Color32::from_black_alpha((black * 255.0) as u8));
}

/// The winner's own camera while fighter `i` of `setup` poses.
fn winner_shot(setup: &Setup, i: usize, f: &vf4::fight::Fighter) -> Option<vf4::camera::Shot> {
    let motion = setup.info(i, &f.mot.name).filter(|_| f.state == vf4::fight::State::Win)?;
    setup.cameras.winner(setup.fighters[i].char_id, motion.id, (f.mot.f - 1.0).max(0.0), setup.model_transform(i, f), f.mot.mirror, &setup.stage)
}

impl Scene {
    /// The fight of a loader whose parts are all there.
    fn new(root: &Path, loader: &mut Loader) -> Result<Self> {
        let (args, stage_code) = (&loader.args, &loader.stage_code);
        let (command_demo, command_mode) = (loader.command_demo, loader.command_mode);
        let setup = loader.setup.take().context("no fighters loaded")?;
        let bodies: [Body; 2] = std::mem::take(&mut loader.bodies).try_into().ok().context("no fighters' models loaded")?;
        let Arena { stage, fences, stage_animations, lighting, water, ripples, tunnel, great_wall, scenery, snow, camera, lights, shadow_vec, shadow_strength, .. } =
            loader.arena.take().context("no arena loaded")?;
        let training = command_mode || args.iter().any(|a| a == "--training");
        let mut fight = if training { Fight::training(&setup) } else { Fight::new(&setup) };
        if let Some(seconds) = arg(args, "--round-time") {
            fight.set_round_seconds(seconds.parse()?)?;
        }
        // Diagnostic starting positions; all subsequent movement is simulated normally.
        if let Some(positions) = arg(args, "--positions") {
            let v: Vec<f32> = positions.split(',').map(str::parse).collect::<std::result::Result<_, _>>()?;
            anyhow::ensure!(v.len() == 4 && v.iter().all(|v| v.is_finite()), "--positions expects x1,z1,x2,z2");
            for i in 0..2 {
                fight.f[i].pos.x = v[i * 2];
                fight.f[i].pos.z = v[i * 2 + 1];
            }
        }
        let ai = arg(args, "--ai").unwrap_or_default();
        let mut cpu = [None, None];
        for (i, seat) in ["1", "2"].into_iter().enumerate() {
            if command_mode || !(ai.split(',').any(|s| s == seat) || i == 1 && (training || args.iter().any(|a| a == "--cpu"))) {
                continue;
            }
            let ai: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join("gameplay/cpu_ai.json")).context("reading gameplay/cpu_ai.json")?).context("cpu_ai.json: not JSON")?;
            let mut mind = vf4::cpu::Cpu::new(&ai, setup.fighters[i].char_id, i as u32).with_context(|| format!("no CPU table for P{seat} in cpu_ai.json"))?;
            if let Some(rank) = arg(args, "--cpu-rank") {
                let chapter = arg(args, "--cpu-chapter").map(|v| v.parse::<i32>()).transpose()?.unwrap_or(0);
                let level = arg(args, "--cpu-level").map(|v| v.parse()).transpose()?.unwrap_or(2);
                mind.set_rank(rank.parse()?, chapter, level)?;
            }
            cpu[i] = Some(mind);
        }
        let mut music = music(root, stage_code, setup.fighters[0].char_id);
        let hud = crate::hud::Hud::load(root, &[0, 1].map(|i| setup.fighters[i].char_id), training).map(|mut h| {
            h.wide = arg(args, "--hud").as_deref() != Some("original");
            h
        });
        let json = |f: &str| kumite_fs::read(&root.join(f)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
        let (sound_ids, se) = (json("gameplay/sounds.json"), json("audio/se.json"));
        if stage_code == "DUR" && args.iter().any(|s| s == "--slow-dural") {
            music = stream_music(root, &sound_ids, 57, true).or(music);
        }
        if se.is_null() {
            crate::note!("no audio/se.json in the pack: no sound effects");
        }
        let training = (training && !command_mode)
            .then(|| -> Result<_> {
                let mut t = vf4::training::Training::load(&json("gameplay/cpu_ai.json"))?;
                t.load_counters(&json("gameplay/cpu_ai.json"), setup.fighters[1].char_id)?;
                t.load_positions(&json("gameplay/modes.json"))?;
                t.input_display_available = json("gameplay/command_training.json")["input_display"].is_object();
                t.recording_available = json("gameplay/modes.json")["free_training"]["windows"]["record"].is_object();
                t.opponent = setup.fighters[1].char_id;
                t.files.set_keyboard(&json("gameplay/modes.json")["free_training"]["action_files"]);
                t.files.default_name = setup.fighters[1].name.to_uppercase();
                t.files.load(crate::save::Saved::load().vf4_actions);
                t.ring = stage_code.strip_prefix("TRA").and_then(|s| s.parse::<usize>().ok()).unwrap_or(1).saturating_sub(1).min(3);
                Ok(t)
            })
            .transpose()?;
        let command = command_mode
            .then(|| -> Result<_> {
                let commands = vf4::command::Commands::load(root, setup.fighters[0].char_id)?;
                anyhow::ensure!(commands.layout.is_some(), "Command Training needs a newly converted VF4 pack (command_training.json is missing)");
                anyhow::ensure!(setup.common.throws.is_some(), "Command Training needs a newly converted VF4 pack (throws.json is missing)");
                let mut training = vf4::command::Training::new(commands, setup.fighters[0].char_id);
                if let Some(bank) = vf4::command::bank(training.character)
                    && let Some(record) = crate::save::Saved::load().vf4_command.remove(bank)
                {
                    training.restore_record(record);
                }
                if let Some(id) = command_demo {
                    training.exercise = training.commands.entries.iter().position(|e| e.id == id).context("no such Command Training move for this fighter")?;
                    training.page = vf4::command::Page::List;
                    training.input(vf4::training::Input::Confirm);
                }
                Ok(training)
            })
            .transpose()?;
        let command_front = command_mode.then(|| crate::menu::Front::load(root)).transpose()?;
        let mut scene = Self {
            search_lights: vf4::lighting::SearchLights::load(root, stage_code)?,
            setup,
            fight,
            bodies,
            stage,
            fences,
            stage_animations,
            lighting,
            water,
            ripples,
            tunnel,
            great_wall,
            scenery,
            snow,
            camera,
            lights,
            vf4cam: None,
            motion_camera: Default::default(),
            shadow_vec,
            shadow_strength,
            cpu,
            training,
            command,
            command_front,
            count_plate: None,
            music,
            sounds: Vec::new(),
            sound_ids,
            se,
            root: root.to_path_buf(),
            hud,
        };
        scene.aim(true);
        Ok(scene)
    }

    pub fn step(&mut self, pads: [Buttons; 2]) {
        self.advance(pads, |setup, fight, pads| fight.step(setup, pads));
    }

    /// One frame of everything, the fight's own by `run` (online: as many as it must).
    pub fn advance(&mut self, mut pads: [Buttons; 2], run: impl FnOnce(&Setup, &mut Fight, [Buttons; 2])) {
        self.sounds.clear();
        if let Some(command) = &mut self.command {
            command.clock_tick();
        }
        if self.command.as_ref().is_some_and(|t| t.paused()) || self.training.as_mut().is_some_and(|t| !t.advance(&self.fight)) {
            return;
        }
        if let Some(snow) = &mut self.snow {
            snow.advance();
        }
        if let Some(wall) = &mut self.great_wall {
            wall.step();
        }
        if let Some(scenery) = &mut self.scenery {
            scenery.step();
        }
        if let Some(ripples) = &mut self.ripples {
            ripples.step();
        }
        if let Some(tunnel) = &mut self.tunnel {
            tunnel.step(self.fight.f.each_ref().map(|f| f.hp), self.fight.phase);
        }
        if let Some(water) = &mut self.water {
            water.step(&self.setup, &self.fight);
        }
        if let Some(lighting) = &mut self.lighting {
            lighting.step(&self.fight, &self.camera);
        }
        for animation in &mut self.stage_animations {
            let before = animation.clock.frame();
            animation.clock.step();
            let frame = animation.clock.frame();
            if frame != before {
                for &target in &animation.targets {
                    self.stage[target].set_texture(animation.frames[frame].clone());
                }
            }
        }
        let recording = self.training.as_ref().is_some_and(|t| t.recorder.mode == vf4::training_record::Mode::Recording);
        let recorded = self.training.as_mut().and_then(|t| t.recorder.pads(&self.setup, &self.fight, pads[0]));
        if let Some(recorded) = recorded {
            pads = recorded;
        } else if self.cpu.iter().any(Option::is_some) && self.training.as_ref().is_none_or(|t| t.state == 3) {
            for (i, cpu) in self.cpu.iter_mut().enumerate() {
                let Some(cpu) = cpu else { continue };
                // (against the computer only the player chooses an entrance)
                pads[i] = if self.fight.entrance.is_some() { Buttons::default() } else { Buttons::of_cpu(cpu.pad(&self.fight.seen(&self.setup, i)), self.fight.toward_right(i)) };
            }
        } else if let Some(training) = &mut self.training {
            // An explicit second-player script/pad still drives the dummy.
            if pads[1] == Buttons::default() {
                pads[1] = training.dummy(&self.setup, &self.fight);
            }
        }
        if let Some(command) = &mut self.command {
            pads = command.before(&self.setup, &mut self.fight, pads[0]);
        }
        let round = self.fight.round;
        let clock = (self.fight.phase, self.fight.pt);
        let before = [0, 1].map(|i| sounds::Heard::of(&self.fight.f[i]));
        run(&self.setup, &mut self.fight, pads);
        if let Some(wall) = &mut self.great_wall {
            wall.touch(&self.setup, &self.fight);
        }
        for i in 0..2 {
            self.bodies[i].step_cloth(&self.setup, &self.fight, i, None);
            let f = &self.fight.f[i];
            if (self.snow.is_some() || self.scenery.is_some()) && !f.air {
                let (points, mouth) = ground_points(&self.setup, i, f);
                if let Some(snow) = &mut self.snow {
                    points.iter().enumerate().filter_map(|(probe, p)| Some((probe, (*p)?))).for_each(|(probe, p)| snow.contact(i, probe, p));
                }
                if let Some(scenery) = &mut self.scenery
                    && let [Some(right), Some(left), Some(hips)] = points
                {
                    scenery.touch(i, [right, left, hips]);
                }
                if let (Some(scenery), Some(mouth)) = (&mut self.scenery, mouth) {
                    scenery.breathe(i, mouth, f.hp as f32 / vf4::fight::MAX_HP as f32);
                }
            }
        }
        if let Some(command) = &mut self.command {
            command.input_history.tick(pads[0], command.input_display, 7);
        }
        if let Some(training) = &mut self.training {
            training.input_history.tick(pads[usize::from(recording)], training.input_display, 11);
        }
        let bank = sounds::Bank { root: &self.root, ids: &self.sound_ids, se: &self.se };
        let f = &self.fight;
        self.sounds = bank.round(clock, (f.phase, f.pt), f.round, f.judge());
        for (i, before) in before.iter().enumerate() {
            bank.motion(&mut self.sounds, &self.setup, &f.f[i], (i, i), before);
        }
        for event in &f.contacts {
            bank.contact(&mut self.sounds, &self.setup, event, [0, 1]);
        }
        // A catch stops the previous attack voice before the new paired
        // motion's frame-zero voice can start on the same mixer channel.
        self.sounds.sort_by_key(sounds::order);
        if self.command.as_mut().is_some_and(|c| c.after(&self.fight.f[0].move_memory)) {
            if let Some(command) = &mut self.command
                && let (Some(bank), Some(record)) = (vf4::command::bank(command.character), command.take_record_change())
            {
                let mut save = crate::save::Saved::load();
                save.vf4_command.insert(bank.to_owned(), record);
                save.save();
            }
            // cmtrWazaCheckDisp requests 0x904. Port 9 holds Training's
            // unique bank here, not the character selector's bank.
            if let Some(path) = self.se_file("SE_PS2_UNQ_TRAINING", 1, 4) {
                self.sounds.push(ok_pak_assets::sound::Sound { file: path, volume: 1.0, speed: 1.0, voice: None, loop_at: None });
            }
        }
        if let Some(h) = &mut self.hud {
            h.step(&self.fight);
        }
        // (a new round: the camera set again)
        self.aim(self.fight.round != round || self.fight.pt == 0 && self.fight.phase == vf4::fight::Phase::Ready);
    }

    /// This frame's motions, places, camera and sounds.
    pub fn trace(&self, t: usize) -> serde_json::Value {
        // (each rig joint's world place too, by name: the PS2's joint matrices beside them)
        let f = |i: usize| {
            let displayed = self.fight.displayed(i);
            let joints: serde_json::Map<String, serde_json::Value> =
                self.setup.fighters[i].joints.iter().zip(self.setup.pose(i, displayed)).map(|(j, m)| (j.name.clone(), serde_json::json!(m.w_axis.truncate().to_array()))).collect();
            serde_json::json!({"motion": displayed.mot.name, "frame": displayed.mot.f, "hp": self.fight.f[i].hp, "damage_taken": self.fight.f[i].damage_taken, "combo": self.fight.f[i].combo, "combo_damage": self.fight.f[i].combo_damage, "pos": displayed.pos.to_array(), "yaw": displayed.yaw, "state": format!("{:?}", self.fight.f[i].state), "stance": self.fight.f[i].stance, "mirror": displayed.mot.mirror, "joints": joints})
        };
        let sounds: Vec<_> = self.sounds.iter().map(|s| serde_json::json!({"file": s.file.strip_prefix(&self.root).unwrap_or(&s.file), "volume": s.volume, "voice": s.voice})).collect();
        serde_json::json!({"t": t, "phase": format!("{:?}", self.fight.phase), "pt": self.fight.pt, "round": self.fight.round, "wins": [self.fight.f[0].wins, self.fight.f[1].wins], "f": [f(0), f(1)], "eye": self.camera.eye.to_array(), "target": self.camera.target.to_array(), "roll": self.camera.roll, "fov": self.camera.fov_y, "sounds": sounds, "stage_effects": self.lighting.as_ref().map(|l| l.status())})
    }

    /// The sound file of bank `bank`'s Sesq set / sequence (audio/se.json).
    pub fn se_file(&self, bank: &str, set: i64, seq: i64) -> Option<std::path::PathBuf> {
        sounds::Bank { root: &self.root, ids: &self.sound_ids, se: &self.se }.file(bank, set, seq)
    }

    /// The fight camera (crate::rules::camera, calc_rob_camera's normal case) onto the renderer's.
    pub fn aim(&mut self, snap: bool) {
        let snap = snap || (self.command.is_some() && self.fight.frame == 1);
        let [a, b] = [self.fight.f[0].pos, self.fight.f[1].pos];
        let floor = self.setup.stage.floor_y;
        let hips = [0, 1].map(|i| self.setup.hips(i, &self.fight.f[i]).y);
        match &mut self.vf4cam {
            Some(c) if !snap => {
                if matches!(self.fight.phase, vf4::fight::Phase::Ko | vf4::fight::Phase::Over) {
                    c.finish(Vec3::new((a.x + b.x) * 0.5, (hips[0] + hips[1]) * 0.5, (a.z + b.z) * 0.5));
                } else {
                    c.step_fight(&self.setup, &self.fight, 0.1);
                }
            }
            c => {
                let mut camera = vf4::camera::Camera::new(a, b, hips, floor);
                if let Some((eye, target)) = self.command.as_ref().and_then(|t| t.camera()) {
                    camera.reset_view(eye, target);
                }
                *c = Some(camera);
            }
        }
        self.camera.roll = 0.0;
        if snap {
            self.motion_camera = Default::default();
        }
        if let Some(c) = &mut self.vf4cam {
            let mut shot = self.motion_camera.step(&self.setup, &self.fight, c).unwrap_or((c.eye, c.target, 0.0, c.fov));
            let winner = self.fight.winner.and_then(|w| Some((self.fight.f[w].pos, winner_shot(&self.setup, w, &self.fight.f[w])?)));
            // (over a pagoda's yard it starts inside the roof)
            self.camera.cutaway = winner.map(|(at, _)| ([at; 2], 0.35));
            self.camera.cutaway_all = winner.is_some();
            if let Some((_, view)) = winner {
                shot = view;
            }
            if let Some(view) = entrance_shot(&self.setup, &self.fight) {
                shot = view;
            }
            film(&mut self.camera, shot);
            let around = [a, b].map(|p| Vec3::new(p.x, floor, p.z));
            self.camera.shadow = Some(crate::gpu::Shadow { toward: -self.shadow_vec.normalize_or(Vec3::NEG_Y), floor, colour: Vec3::ZERO, alpha: Some(self.shadow_strength), around: Some(around) });
        }
    }

    fn face_motion(&self, i: usize) -> Option<&vf4::data::Motion> {
        let id = self.setup.info(i, &self.fight.displayed(i).mot.name)?.face_motion?;
        self.setup.motion(i, self.setup.name_of(i, id)?).map(|(m, _)| m)
    }

    pub fn draw(&mut self, r: &mut Renderer) -> Result<()> {
        let mut shown = Vec::new();
        // Free Training's original settings show the stage without fighters
        // or their shadows. Keep their frozen gameplay state for resuming.
        let hide_fighters = self.training.as_ref().is_some_and(|t| t.active()) || self.fight.entrance.as_ref().is_some_and(|e| e.flight().is_some());
        self.camera.light = self.lights[usize::from(self.posing().is_some())];
        let mut count_plate = None;
        for i in 0..if hide_fighters { 0 } else { 2 } {
            let f = self.fight.displayed(i);
            let lighting = self.search_lights.as_ref().zip(self.camera.light).map(|(lights, base)| searched(lights, base, &self.camera, i, self.setup.light_anchor(i, f)));
            let mut worlds = self.setup.pose(i, f);
            let data = &self.setup.fighters[i];
            if i == 1
                && let Some(count) = self.command.as_ref().and_then(|c| c.opponent_countdown())
            {
                // lttsDispCountOnHead (0x31ffe0) projects the neck plus
                // half a metre into the 640 x 480 training viewport.
                if let Some(head) = data.joints.iter().position(|j| j.name == "j_kubi").and_then(|j| worlds.get(j)) {
                    let point = head.w_axis.truncate() + Vec3::Y * 0.5;
                    let clip = self.camera.projection(4.0 / 3.0) * self.camera.view() * point.extend(1.0);
                    if clip.w > 0.0 {
                        let x = 320.0 * (1.0 + clip.x / clip.w) - 64.0;
                        // The gameplay matrix already includes the 16-line
                        // vertical crop, so map Y into its 448 display lines.
                        let y = 224.0 * (1.0 - clip.y / clip.w);
                        count_plate = Some((count, [x.trunc(), y.trunc()]));
                    }
                }
            }
            if let Some(motion) = self.face_motion(i)
                && let Some(head) = data.joints.iter().position(|j| j.name == "j_kubi")
            {
                let skin = worlds[head] * Mat4::from_cols_array(&data.joints[head].inv_bind);
                let rotation = vf4::face::Rig::eye_rotation(&motion.ch, f.mot.f, f.mot.mirror, data.char_id, data.costume);
                for side in ["l", "r"] {
                    let eye = data.joints.iter().position(|j| j.name == format!("j_eye_{side}"));
                    let pivot = data.joints.iter().position(|j| j.name == format!("c_eye_{side}"));
                    if let (Some(eye), Some(pivot)) = (eye, pivot) {
                        let ib = Mat4::from_cols_array(&data.joints[pivot].inv_bind);
                        worlds[eye] = skin * ib.inverse() * rotation * ib * Mat4::from_cols_array(&data.joints[eye].inv_bind).inverse();
                    }
                }
            }
            let body = &self.bodies[i];
            let bones: Vec<Mat4> = body.joints.iter().map(|(j, ib)| worlds.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib).collect();
            for p in &body.pieces {
                r.update_bones(&p.model, &bones);
                if let Some(cloth) = &p.cloth {
                    cloth.upload(r, &p.model, &bones, body.shadow_piece.zip(p.shadow_offset).map(|(i, offset)| (&body.pieces[i].model, offset)));
                }
                if let Some((light, shadow)) = lighting {
                    r.set_model_light(&p.model, Some(light));
                    r.set_model_shadow(&p.model, Some(shadow));
                }
            }
            if let (Some(talking), Some((_, rig)), Some(motion)) = (&body.talking, &self.setup.fighters[i].talking_face, self.face_motion(i)) {
                let deltas = rig.deltas(&motion.ch, f.mot.f);
                let head = self.setup.fighters[i].joints.iter().position(|j| j.name == "j_kubi").context("fighter has no head joint")?;
                let skin = worlds[head] * Mat4::from_cols_array(&self.setup.fighters[i].joints[head].inv_bind);
                let bones: Vec<_> = talking.slots.iter().map(|&slot| skin * Mat4::from_translation(deltas[slot])).collect();
                for p in &talking.body.pieces {
                    r.update_bones(&p.model, &bones);
                    if let Some((light, shadow)) = lighting {
                        r.set_model_light(&p.model, Some(light));
                        r.set_model_shadow(&p.model, Some(shadow));
                    }
                }
            }
            let expression = f.face.expression();
            if let Some(face) = expression.checked_sub(1).and_then(|n| body.faces.get(n)) {
                let bones: Vec<_> = face.joints.iter().map(|(j, ib)| worlds.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib).collect();
                for p in &face.pieces {
                    r.update_bones(&p.model, &bones);
                    if let Some((light, shadow)) = lighting {
                        r.set_model_light(&p.model, Some(light));
                        r.set_model_shadow(&p.model, Some(shadow));
                    }
                }
            }
            // the hand shapes the motion holds (nodes 13, 21: 0.2 a fist .. 0 open; vf4conv's bake; swapped in the other
            // stance, rig::mirror)
            let s = self.setup.motion(i, &f.mot.name).map_or([0, 0], |(m, _)| {
                (if f.mot.mirror { [21usize, 13] } else { [13, 21] }).map(|n| {
                    let v = m.ch.nodes.get(n).and_then(|c| c[0].as_deref()).map_or(0.2, |k| ok_vf4_converter::rig::eval_keys(k, f.mot.f));
                    ((0.2 - v) / 0.2 * 7.0).round().clamp(0.0, 7.0) as usize
                })
            });
            shown.push([format!("hand_l_{}", s[0]), format!("hand_r_{}", s[1])]);
        }
        let posing = self.posing();
        let models: Vec<&SkinnedModel> = self
            .bodies
            .iter()
            .zip(&shown)
            .enumerate()
            .filter(|(i, _)| posing.is_none_or(|w| *i == w))
            .flat_map(|(i, (b, s))| {
                let face = b
                    .talking
                    .as_ref()
                    .filter(|_| self.face_motion(i).is_some())
                    .map(|t| t.body.as_ref())
                    .or_else(|| self.fight.displayed(i).face.expression().checked_sub(1).and_then(|n| b.faces.get(n)).filter(|f| !f.pieces.is_empty()));
                b.pieces.iter().filter(move |p| (!p.expression || face.is_none()) && p.group.as_ref().is_none_or(|g| s.contains(g))).chain(face.into_iter().flat_map(|f| &f.pieces)).map(|p| &p.model)
            })
            .collect();
        if let Some(water) = &mut self.water {
            water.update(r);
        }
        if let Some(ripples) = &self.ripples {
            ripples.update(r, &mut self.stage);
        }
        if let Some(lighting) = &mut self.lighting {
            lighting.update(r, &mut self.stage, [0, 1].map(|i| self.setup.hips(i, &self.fight.f[i])), self.camera.eye);
        }
        if let Some(snow) = &mut self.snow {
            snow.update(r, self.camera.eye);
        }
        if let Some(wall) = &mut self.great_wall {
            wall.update(r, self.camera.eye, self.camera.target);
        }
        if let Some(scenery) = &mut self.scenery {
            scenery.update(r, self.camera.eye, self.camera.target);
        }
        let stage: Vec<&StaticMesh> = self
            .great_wall
            .iter()
            .flat_map(great_wall::GreatWall::under_floor)
            .chain(&self.stage)
            .chain(self.great_wall.iter().flat_map(great_wall::GreatWall::meshes))
            .chain(self.snow.iter().flat_map(snow::Snow::meshes))
            .chain(self.scenery.iter().flat_map(scenery::Scenery::meshes))
            .chain(self.tunnel.iter_mut().flat_map(|tunnel| tunnel.meshes(r)))
            .chain(self.lighting.iter().flat_map(|l| l.meshes()))
            .chain(self.water.iter().flat_map(|w| [&w.refraction, &w.mesh]))
            .chain(self.fences.iter().filter_map(|p| {
                let state = usize::from(self.fight.fence_broken(p.panels[0])) + 2 * usize::from(self.fight.fence_broken(p.panels[1]));
                (p.states & (1 << state) != 0).then_some(&p.mesh)
            }))
            .collect();
        self.count_plate = count_plate;
        r.render_with(&self.camera, &[], &stage, &models, None, &[], None)?;
        Ok(())
    }

    /// The only fighter in the picture: the one entering or the winner in the victory pose.
    fn posing(&self) -> Option<usize> {
        let entering = self.fight.entrance.as_ref().and_then(|e| e.entering()).map(|(i, _)| i);
        entering.or_else(|| self.fight.winner.filter(|&w| self.fight.f[w].state == vf4::fight::State::Win))
    }

    /// The HUD over the picture, unless something covers it (`show`).
    pub fn overlay(&mut self, p: &Painter, show: bool) {
        if let Some(e) = &self.fight.entrance {
            draw_entrance(p, e);
            return;
        }
        let celebrating = self.posing().is_some();
        let Some(h) = &mut self.hud else { return };
        if show && !celebrating && self.command.is_none() {
            h.draw(p, &self.fight);
        }
        if let (Some(command), Some(front)) = (&self.command, &mut self.command_front) {
            front.draw_command(p, command, self.count_plate);
            if matches!(command.page, vf4::command::Page::Practice | vf4::command::Page::Demo) {
                h.draw_drinks(p, &(&self.fight).into(), true);
            }
        }
    }
}

/// The fighters' lights on stage `code` (`stage_light.def`'s `ROB_LIGHT: SN_<code>` block, as set_stage_light 0x28ea90
/// copies it to 0x78c4b8; PCSX2's TRA1 there equal): its ambient and its first two infinite lights, each
/// `LIGHT_INFINITE: lx ly lz r g b ...` the way it shines. el_set_light_info 0x28d770 halves the lights' colours for
/// the VU1's 128 = 1, not the ambient (PCSX2 state 16: El3D's ambient 0x924bd0 0.6, light 0 at 0x924c10 0.45): here
/// 1 = the texture's own colour, so the ambient counts double.
fn rob_light(v: &serde_json::Value, code: &str) -> Option<crate::gpu::StageLight> {
    stage_light(v, code, "ROB_LIGHT")
}

/// Scenery with painted vertex colours keeps them: STAGE_LIGHT is only for the rest (the Great Wall's block is a green
/// ambient the original never shows; PCSX2 states of CAS, NOH, ROM and SUI).
fn lit_stage_color(mut color: [f32; 4], normal: Vec3, part: &ok_pak_assets::vf4::Part, light: Option<&crate::gpu::StageLight>) -> [f32; 4] {
    if !part.has_normals || part.has_colors || part.display_flags & 0x200_0000 != 0 {
        return color;
    }
    if let Some(light) = light {
        let n = normal.normalize_or_zero();
        let diffuse = light.key * n.dot(light.toward).max(0.0) + light.more.map_or(Vec3::ZERO, |lights| lights.into_iter().map(|(color, toward)| color * n.dot(toward).max(0.0)).sum());
        let intensity = (light.ambient * part.ambient + diffuse).clamp(Vec3::ZERO, Vec3::splat(255.0 / 128.0));
        for k in 0..3 {
            color[k] *= intensity[k];
        }
    }
    color
}

fn stage_light(v: &serde_json::Value, code: &str, kind: &str) -> Option<crate::gpu::StageLight> {
    let name = format!("SN_{}", code.replace("VF1_", "VF"));
    let block = v["items"].as_array()?.iter().find(|b| b["block"] == kind && b["args"][0] == name.as_str())?;
    let rows = block["rows"].as_array()?;
    let vals = |key: &'static str| {
        rows.iter().filter(move |r| r["key"] == key).map(|r| r["values"].as_array().map(|a| a.iter().filter_map(|x| x.as_f64()).map(|x| x as f32).collect::<Vec<_>>()).unwrap_or_default())
    };
    let ambient = vals("GLOBAL_AMBIENT").next().filter(|a| a.len() >= 3).map(|a| 2.0 * Vec3::new(a[0], a[1], a[2]))?;
    let lights: Vec<(Vec3, Vec3)> = vals("LIGHT_INFINITE").filter(|l| l.len() >= 6).map(|l| (Vec3::new(l[3], l[4], l[5]), -Vec3::new(l[0], l[1], l[2]).normalize_or_zero())).collect();
    // (NYC's block has its ambient alone: no light)
    let (key, toward) = lights.first().copied().unwrap_or((Vec3::ZERO, Vec3::Y));
    let second = lights.get(1).copied().unwrap_or((Vec3::ZERO, Vec3::Y));
    let third = lights.get(2).copied().unwrap_or((Vec3::ZERO, Vec3::Y));
    Some(crate::gpu::StageLight { ambient, key, toward, material: Vec3::ONE, fill: Vec3::ZERO, pulse: None, more: Some([second, third]) })
}

/// The stage's own fog (stages.json, the record stage_fog_init 0x290240 reads) as the VU1 microcode fogs the stage
/// (PCSX2 state 16, TRA1's 0 / 80 / 0.3: VU1 qwords 630..631 = 255 - 0.9563 x depth, clamped to 178.5..255 for the
/// GS's FOG; FOGCOL the colour). A pack converted before has no such record: its STAGE_FOG block stands in.
fn stage_fog(rules: Option<&serde_json::Value>, light: Option<&serde_json::Value>, code: &str) -> Option<([f32; 3], [f32; 3])> {
    let numbers = |v: &serde_json::Value| -> Vec<f32> { v.as_array().into_iter().flatten().filter_map(|x| x.as_f64()).map(|x| x as f32).collect() };
    let f = if let Some(fog) = rules.and_then(|r| r.get("fog")) {
        let mut f = numbers(&fog["colour"]);
        f.extend(["start", "end", "density"].iter().filter_map(|k| fog[k].as_f64()).map(|x| x as f32));
        f
    } else {
        let name = format!("SN_{}", code.replace("VF1_", "VF"));
        let block = light?["items"].as_array()?.iter().find(|b| b["block"] == "STAGE_FOG" && b["args"][0] == name.as_str())?;
        numbers(&block["rows"][0]["values"])
    };
    let [r, g, b, start, end, density] = f[..] else { return None };
    (density > 0.0).then_some(([r, g, b], fog_range(start, end, density)))
}
fn fog_range(start: f32, end: f32, density: f32) -> [f32; 3] {
    let slope = 255.0 * density / (end - start).max(0.001);
    [255.0 + slope * start, -slope / 1000.0, 255.0 * (1.0 - density)]
}

/// One VF4 model for a mixed scene, using the same materials, hands and face rig.
pub struct SoloBody {
    body: Body,
    /// Hair and strings on a pose that another game gives the fighter: the fight has them on its own.
    hair: Option<vf4::secondary::State>,
    /// Goes on while the fight stands still and another game moves the fighter; a jump of the fight's frame is one here.
    frame: u64,
    seen: u64,
}
impl SoloBody {
    fn new(body: Body) -> Self {
        Self { body, hair: None, frame: 0, seen: 0 }
    }
    pub fn step(&mut self, setup: &Setup, fight: &Fight, pose: Option<&[Mat4]>) {
        self.frame += if fight.frame.wrapping_sub(self.seen) <= 1 { 1 } else { 2 };
        self.seen = fight.frame;
        let data = &setup.fighters[0];
        let own = pose.is_none().then(|| setup.pose(0, &fight.f[0]));
        let posed = pose.or(own.as_deref()).unwrap_or_default();
        if pose.is_some() {
            self.hair.get_or_insert_default().step(&data.secondary, posed, setup.stage.floor_y, self.frame);
        } else {
            self.hair = None;
        }
        self.body.advance_cloth(posed, &data.joints, &data.spheres, setup.stage.floor_y, self.frame);
    }
    pub fn load(r: &Renderer, setup: &Setup) -> Result<Self> {
        let data = &setup.fighters[0];
        Ok(Self::new(FighterModels::read(data)?.upload(r, data)))
    }
    pub fn draw<'a>(&'a self, r: &Renderer, setup: &Setup, fight: &Fight, pose: Option<&[Mat4]>) -> Result<Vec<&'a SkinnedModel>> {
        let i = 0;
        let face_motion = setup.info(0, &fight.f[0].mot.name).and_then(|m| m.face_motion).and_then(|id| setup.name_of(0, id)).and_then(|n| setup.motion(0, n)).map(|(m, _)| m);
        let f = &fight.f[0];
        let mut worlds = pose.map_or_else(|| setup.pose(i, f), |p| p.to_vec());
        let data = &setup.fighters[i];
        if let (Some(hair), Some(_)) = (&self.hair, pose) {
            hair.apply(&data.secondary, &mut worlds);
        }
        if let Some(motion) = face_motion
            && let Some(head) = data.joints.iter().position(|j| j.name == "j_kubi")
        {
            let skin = worlds[head] * Mat4::from_cols_array(&data.joints[head].inv_bind);
            let rotation = vf4::face::Rig::eye_rotation(&motion.ch, f.mot.f, f.mot.mirror, data.char_id, data.costume);
            for side in ["l", "r"] {
                let eye = data.joints.iter().position(|j| j.name == format!("j_eye_{side}"));
                let pivot = data.joints.iter().position(|j| j.name == format!("c_eye_{side}"));
                if let (Some(eye), Some(pivot)) = (eye, pivot) {
                    let ib = Mat4::from_cols_array(&data.joints[pivot].inv_bind);
                    worlds[eye] = skin * ib.inverse() * rotation * ib * Mat4::from_cols_array(&data.joints[eye].inv_bind).inverse();
                }
            }
        }
        let body = &self.body;
        body.upload(r, &worlds);
        if let (Some(talking), Some((_, rig)), Some(motion)) = (&body.talking, &setup.fighters[i].talking_face, face_motion) {
            let deltas = rig.deltas(&motion.ch, f.mot.f);
            let head = setup.fighters[i].joints.iter().position(|j| j.name == "j_kubi").context("fighter has no head joint")?;
            let skin = worlds[head] * Mat4::from_cols_array(&setup.fighters[i].joints[head].inv_bind);
            let bones: Vec<_> = talking.slots.iter().map(|&slot| skin * Mat4::from_translation(deltas[slot])).collect();
            for p in &talking.body.pieces {
                r.update_bones(&p.model, &bones);
            }
        }
        let expression = f.face.expression();
        if let Some(face) = expression.checked_sub(1).and_then(|n| body.faces.get(n)) {
            let bones: Vec<_> = face.joints.iter().map(|(j, ib)| worlds.get(*j).copied().unwrap_or(Mat4::IDENTITY) * *ib).collect();
            for p in &face.pieces {
                r.update_bones(&p.model, &bones);
            }
        }
        // the hand shapes the motion holds (nodes 13, 21: 0.2 a fist .. 0 open; vf4conv's bake; swapped in the other
        // stance, rig::mirror)
        let s = setup.motion(i, &f.mot.name).map_or([0, 0], |(m, _)| {
            (if f.mot.mirror { [21usize, 13] } else { [13, 21] }).map(|n| {
                let v = m.ch.nodes.get(n).and_then(|c| c[0].as_deref()).map_or(0.2, |k| ok_vf4_converter::rig::eval_keys(k, f.mot.f));
                ((0.2 - v) / 0.2 * 7.0).round().clamp(0.0, 7.0) as usize
            })
        });
        let shown = [format!("hand_l_{}", s[0]), format!("hand_r_{}", s[1])];
        let b = &self.body;
        let face = b
            .talking
            .as_ref()
            .filter(|_| face_motion.is_some())
            .map(|t| t.body.as_ref())
            .or_else(|| fight.f[0].face.expression().checked_sub(1).and_then(|n| b.faces.get(n)).filter(|f| !f.pieces.is_empty()));
        Ok(b.pieces
            .iter()
            .filter(|p| (!p.expression || face.is_none()) && p.group.as_ref().is_none_or(|g| shown.contains(g)))
            .chain(face.into_iter().flat_map(|f| &f.pieces))
            .map(|p| &p.model)
            .collect())
    }
}

/// Specular RGB occupies the last three LIGHT_INFINITE values. El3D's
/// material path uses a squared reflected-eye lobe (0x39d5b8..0x39d610),
/// irrespective of the authored power field used by other material paths.
fn scenery_specular(root: &Path, code: &str) -> Result<Vec<(Vec3, Vec3)>> {
    let v: serde_json::Value = serde_json::from_slice(&kumite_fs::read(&root.join("gameplay/stage_light.json"))?)?;
    let name = format!("SN_{}", code.replace("VF1_", "VF"));
    let rows = v["items"].as_array().into_iter().flatten().find(|b| b["block"] == "STAGE_LIGHT" && b["args"][0] == name).and_then(|b| b["rows"].as_array());
    Ok(rows
        .into_iter()
        .flatten()
        .filter(|r| r["key"] == "LIGHT_INFINITE")
        .filter_map(|r| {
            let values: Vec<_> = r["values"].as_array()?.iter().filter_map(|v| v.as_f64().map(|f| f as f32)).collect();
            (values.len() >= 9).then(|| (Vec3::from_slice(&values[6..9]), -Vec3::from_slice(&values[..3]).normalize_or_zero()))
        })
        .collect())
}

#[cfg(test)]
mod tests {
    #[test]
    fn a_cage_has_five_panels_a_side_and_slabs_show_four_quarters() {
        let places: Vec<_> = (0..20).map(super::cage_panel).collect();
        for (axis, other) in [(0, 2), (2, 0)] {
            for side in [-5.0, 5.0] {
                let mut along: Vec<_> = places.iter().filter(|p| p[axis] == side).map(|p| p[other]).collect();
                along.sort_by(f32::total_cmp);
                assert_eq!(along, [-4.0, -2.0, 0.0, 2.0, 4.0]);
            }
        }
        // (0..1 and 7..11 are modelled along x, 2..6 and 12..16 along z)
        assert!([0, 1, 7, 11, 17].iter().all(|&g| places[g].z.abs() == 5.0) && [2, 6, 12, 16].iter().all(|&g| places[g].x.abs() == 5.0));
        // a quarter turn takes the painted floor, but for its centre, to itself
        for (c, r) in (0..10).flat_map(|c| (0..10).map(move |r| (c, r))).filter(|&(c, r)| !(4..6).contains(&c) || !(4..6).contains(&r)) {
            let ((slab, turn), (next, turned)) = (super::SLABS[c][r], super::SLABS[r][9 - c]);
            assert!(slab == next && (slab == 0 || (turn + 1) % 4 == turned), "{c} {r}");
        }
    }
    #[test]
    fn ripples_of_sand_are_floor_and_a_fence_is_not() {
        let parts = [vec![2.6, 4.0], vec![3.93, 4.12], vec![3.95, 5.]];
        assert_eq!(super::covered(4., parts.iter().map(|p| p.iter().copied())), 4.12);
        assert_eq!(super::covered(4., [[2.6, 4.]].iter().map(|p| p.iter().copied())), 4.);
    }
    #[test]
    fn character_voice_uses_own_bank_seat_and_stream_table() {
        use serde_json::json;
        let root = std::env::temp_dir().join(format!("openkumite-voice-routing-{}", std::process::id()));
        std::fs::create_dir_all(root.join("audio")).unwrap();
        std::fs::write(root.join("audio/music.json"), json!({"tracks":{"VF4STRMS/VOICE/WIN.ADX":{"file":"audio/win.flac"}}}).to_string()).unwrap();
        let ids = json!({
            "characters":[{"voice_bank":0,"voice_1p":{"attack":[0],"win":[3201]},"voice_2p":{"attack":[1],"win":[-1]}}],
            "sound_file":[["other/vo_jdk.sp2",null]], "ids":[[0,3],[0,4]],
            "added":[[32765,0]],"streams":[["voice/win.adx"]]
        });
        let se = json!({"banks":{"VO_JDK":{"sequences":{"0_3":"audio/goh_1p.flac","0_4":"audio/goh_2p.flac"}},"SE_FD":{"sequences":{"0_3":"wrong-bank.flac"}}}});
        let voice = super::character_voice(&root, &ids, &se, 0, 0, 0).unwrap();
        assert_eq!(voice.file, root.join("audio/goh_1p.flac"));
        assert_eq!(voice.voice, Some(48));
        let voice = super::character_voice(&root, &ids, &se, 0, 1, 0).unwrap();
        assert_eq!(voice.file, root.join("audio/goh_2p.flac"));
        assert_eq!(voice.voice, Some(49));
        assert_eq!(super::character_voice(&root, &ids, &se, 0, 0, 0x200).unwrap().file, root.join("audio/win.flac"));
        assert!(super::character_voice(&root, &ids, &se, 0, 1, 0x200).is_none());
        assert!(super::character_voice(&root, &ids, &se, 0, 0, -1).is_none());
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn stage_light_leaves_painted_scenery_alone_and_chrome_shines() {
        use glam::Vec3;
        let part = |has_colors| ok_pak_assets::vf4::Part {
            material: None,
            name: String::new(),
            texture: None,
            tiled: true,
            tiled_v: true,
            color: [1.0; 4],
            ambient: 0.2,
            mapping_flags: 0,
            specular: [0.0; 3],
            has_normals: true,
            has_colors,
            blend: super::Blend::Opaque,
            vertices: Vec::new(),
            colors: Vec::new(),
            indices: Vec::new(),
            group: None,
            display: None,
            display_flags: 0,
        };
        let light = crate::gpu::StageLight { ambient: Vec3::new(0.0, 0.1, 0.1), key: Vec3::splat(1.4), toward: Vec3::Y, material: Vec3::ONE, fill: Vec3::ZERO, pulse: None, more: None };
        assert_eq!(super::lit_stage_color([0.5; 4], Vec3::Y, &part(true), Some(&light)), [0.5; 4]);
        let lit = super::lit_stage_color([1.0; 4], Vec3::Y, &part(false), Some(&light));
        assert!((Vec3::from_slice(&lit[..3]) - Vec3::new(1.4, 1.42, 1.42)).length() < 1e-6 && lit[3] == 1.0);
        // (chrome: Dural's body, and a tint of nothing held within the renderer's 5.5 to 6.5)
        let chrome = |color| ok_pak_assets::vf4::Part { mapping_flags: 4, specular: [1.0; 3], color, ..part(false) };
        assert_eq!([super::lighting(&part(false)), super::lighting(&chrome([0.5; 4])), super::lighting(&chrome([0.0; 4]))], [5.0, 6.2, 6.4]);
    }

    #[test]
    fn a_stages_own_fog_goes_before_the_old_block() {
        let old = serde_json::json!({"items": [{"block": "STAGE_FOG", "args": ["SN_YAM"], "rows": [{"values": [1.0, 1.0, 0.0, 0.0, 100.0, 0.5]}]}]});
        let own = serde_json::json!({"fog": {"colour": [0.9, 0.7, 1.0], "start": 40.0, "end": 70.0, "density": 0.2}});
        let (colour, [at_eye, _, least]) = super::stage_fog(Some(&own), Some(&old), "YAM").unwrap();
        assert_eq!(colour, [0.9, 0.7, 1.0]);
        assert!((at_eye - 323.0).abs() < 0.01 && (least - 204.0).abs() < 0.01, "{at_eye} {least}");
        assert_eq!(super::stage_fog(Some(&serde_json::json!({"fog": null})), Some(&old), "YAM"), None);
        assert_eq!(super::stage_fog(Some(&serde_json::json!({})), Some(&old), "YAM").unwrap().0, [1.0, 1.0, 0.0]);
    }

    /// TRA1's ROB_LIGHT as ok_vf4_converter writes stage_light.def: the ambient doubled, the first light's colour and
    /// the way to it, the second's; another stage's block not taken.
    #[test]
    fn a_stages_fighter_light() {
        let row = |k: &str, v: &[f64]| serde_json::json!({"key": k, "values": v});
        let v = serde_json::json!({"items": [
            {"block": "STAGE_LIGHT", "args": ["SN_TRA1"], "rows": [row("GLOBAL_AMBIENT", &[0.1, 0.1, 0.1])]},
            {"block": "ROB_LIGHT", "args": ["SN_TRA1"], "rows": [
                row("GLOBAL_AMBIENT", &[0.6, 0.6, 0.6]),
                row("LIGHT_INFINITE", &[0.5, -1.0, -0.5, 0.9, 0.9, 0.9, 0.8, 0.8, 0.8, 1.0]),
                row("LIGHT_INFINITE", &[-0.5, 1.0, 0.5, 0.58, 0.85, 1.0, 0.15, 0.25, 0.25, 1.0])]},
            {"block": "ROB_LIGHT", "args": ["SN_NYC"], "rows": [row("GLOBAL_AMBIENT", &[0.4, 0.5, 0.45])]}]});
        let l = super::rob_light(&v, "TRA1").unwrap();
        assert_eq!((l.ambient, l.key), (glam::Vec3::splat(1.2), glam::Vec3::splat(0.9)));
        assert!((l.toward - glam::Vec3::new(-0.5, 1.0, 0.5).normalize()).length() < 1e-6);
        assert_eq!(l.more.unwrap()[0].0, glam::Vec3::new(0.58, 0.85, 1.0));
        assert!(super::rob_light(&v, "ARE").is_none());
        // (an ambient alone: no light)
        assert_eq!(super::rob_light(&v, "NYC").unwrap().key, glam::Vec3::ZERO);
    }
}

#[cfg(test)]
mod loading_tests {
    use super::*;

    /// The last of the steps gives the fight.
    #[test]
    fn a_fight_loads_in_steps() -> Result<()> {
        let Some(root) = std::env::var_os("OK_VF4_ASSETS").map(std::path::PathBuf::from) else { return Ok(()) };
        let renderer = Renderer { size: [320., 180.] };
        let args = ["--player", "PAI", "--opponent", "PAI", "--stage", "ARE"].map(String::from);
        let mut loader = Loader::new(&args)?;
        let mut steps = 1;
        let scene = loop {
            match loader.step(&renderer, &root)? {
                Some(Loaded::Two(scene)) => break scene,
                Some(Loaded::Four(_)) => anyhow::bail!("two were asked for"),
                None => steps += 1,
            }
        };
        assert_eq!(steps, 11);
        // (the same fighter twice: the second one's other costume)
        assert_eq!([0, 1].map(|i| scene.setup.fighters[i].costume), [0, 1]);
        Ok(())
    }
}
