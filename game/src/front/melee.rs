//! The picture and sound of a match of four (`rules::fight::melee`), each fighter drawn as in a fight of two.

use super::{arg, draw_entrance, entrance_shot, film, ground_points, sounds, winner_shot, Arena, Loader, SoloBody};
use crate::gpu::{Camera, Renderer};
use crate::hud::{Hud, SEAT_COLOURS};
use crate::rules::camera::Camera as FightCamera;
use crate::rules::cpu::Cpu;
use crate::rules::fight::melee::{Melee, Party, SEATS};
use crate::rules::fight::{Buttons, Fight, Phase, State, MAX_HP};
use anyhow::{Context, Result};
use glam::Vec3;
use kumite_sdk::ui::{pos2, Align2, Color32, FontId, Painter};
use ok_pak_assets::sound::{Sound, Track};
use std::path::{Path, PathBuf};

pub struct Four {
    pub party: Party,
    pub melee: Melee,
    bodies: Vec<SoloBody>,
    arena: Arena,
    camera: Camera,
    orbit: Option<FightCamera>,
    /// How far behind the original's the camera stands.
    back: f32,
    pub music: Option<Track>,
    pub sounds: Vec<Sound>,
    sound_ids: serde_json::Value,
    se: serde_json::Value,
    root: PathBuf,
    hud: Option<Hud>,
    /// Over each fighter's head, in the world.
    marks: [Vec3; SEATS],
}

impl Four {
    pub(super) fn new(root: &Path, loader: &mut Loader) -> Result<Self> {
        let party = loader.party.take().context("no fighters loaded")?;
        let arena = loader.arena.take().context("no arena loaded")?;
        let json = |f: &str| kumite_fs::read(&root.join(f)).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()).unwrap_or_default();
        // `--humans 0,2`: the seats of players, the others are the computer's.
        let humans = arg(&loader.args, "--humans").unwrap_or_else(|| "0".into());
        let level = arg(&loader.args, "--cpu-level").map(|n| n.parse()).transpose().context("--cpu-level needs a number")?.unwrap_or(2);
        let ai = json("gameplay/cpu_ai.json");
        let mut cpu: [Option<Cpu>; SEATS] = Default::default();
        for (seat, cpu) in cpu.iter_mut().enumerate().filter(|(seat, _)| !humans.split(',').any(|h| h == seat.to_string())) {
            let mut player = Cpu::new(&ai, party.data(seat).char_id, 1 + seat as u32).context("no CPU table in cpu_ai.json")?;
            // (a rank in the middle of Arcade's)
            player.set_rank(12, 4, level)?;
            *cpu = Some(player);
        }
        let seed = arg(&loader.args, "--seed").map(|n| n.parse()).transpose().context("--seed needs a number")?.unwrap_or(1);
        let mut melee = Melee::new(&party, loader.four.context("not a match of four")?, cpu, seed);
        melee.enter(&party, seed);
        let hud = Hud::load(root, &[0, 1, 2, 3].map(|i| party.data(i).char_id), false).map(|mut h| {
            h.wide = arg(&loader.args, "--hud").as_deref() != Some("original");
            h
        });
        let mut four = Self {
            music: super::music(root, &loader.stage_code, party.data(0).char_id),
            bodies: std::mem::take(&mut loader.bodies).into_iter().map(SoloBody::new).collect(),
            camera: arena.camera,
            orbit: None,
            back: 0.0,
            sounds: Vec::new(),
            sound_ids: json("gameplay/sounds.json"),
            se: json("audio/se.json"),
            root: root.to_path_buf(),
            hud,
            marks: Default::default(),
            party,
            melee,
            arena,
        };
        four.aim(true);
        Ok(four)
    }

    pub fn step(&mut self, pads: [Buttons; SEATS]) {
        self.advance(|party, melee| melee.step(party, pads));
    }

    /// One frame of everything, the match's own by `run` (online: as many as it must).
    pub fn advance(&mut self, run: impl FnOnce(&Party, &mut Melee)) {
        let look = |m: &Melee| (m.phase, m.pt);
        let (clock, round) = (look(&self.melee), self.melee.round);
        let before = self.melee.f.each_ref().map(sounds::Heard::of);
        let first = self.melee.view(0);
        self.arena.step(self.party.pair(0, self.melee.target[0]), &first, [0, 1].map(|i| first.f[i].hp), self.melee.phase);
        run(&self.party, &mut self.melee);
        let m = &self.melee;
        let bank = sounds::Bank { root: &self.root, ids: &self.sound_ids, se: &self.se };
        self.sounds = bank.round(clock, look(m), m.round, m.verdict);
        for (i, before) in before.iter().enumerate() {
            let setup = self.party.pair(i, m.target[i]);
            bank.motion(&mut self.sounds, setup, &m.f[i], (0, i), before);
            self.bodies[i].step(setup, &m.view(i), None);
            if m.f[i].air || (m.intro.is_some() && m.entering() != Some(i)) {
                continue;
            }
            if let ([Some(right), Some(left), Some(hips)], Some(mouth)) = ground_points(setup, 0, &m.f[i]) {
                self.arena.snow_contacts(std::iter::once((i, [right, left, hips])));
                self.arena.breathe(i, mouth, m.f[i].hp as f32 / MAX_HP as f32);
            }
        }
        // shortcut: on the Great Wall's wet floor only seat 0 and its opponent splash; give `Splashes` four when it shows
        if let Some(wall) = &mut self.arena.great_wall {
            wall.touch(self.party.pair(0, m.target[0]), &m.view(0));
        }
        for (seats, event) in &m.contacts {
            bank.contact(&mut self.sounds, self.party.pair(seats[0], seats[1]), event, *seats);
        }
        self.sounds.sort_by_key(sounds::order);
        if let Some(h) = &mut self.hud {
            h.step_board(&m.into());
        }
        self.aim(self.melee.round != round || self.melee.pt == 0 && self.melee.phase == Phase::Ready);
    }

    /// The original's camera on the ends of what it has to show.
    fn aim(&mut self, snap: bool) {
        let m = &self.melee;
        let ([a, b], floor) = (m.span(), self.party.stage().floor_y);
        // (its height only follows a fighter thrown up among two)
        let hips = [floor + 1.0; 2];
        match &mut self.orbit {
            Some(c) if !snap => c.step(a, b, hips, floor, 0.1),
            c => *c = Some(FightCamera::new(a, b, hips, floor)),
        }
        let Some(c) = &self.orbit else { return };
        // Further back for one nearer to it than their line: all of each in a 4:3 picture.
        let ahead = (c.target - c.eye).normalize_or(Vec3::Z);
        let across = ahead.cross(Vec3::Y);
        let short = |i: usize| {
            let from = m.f[i].pos - c.eye;
            ((c.eye.y - floor) / 0.34).max((from.dot(across).abs() + 0.5) / 0.44) - from.dot(ahead)
        };
        let back = m.shown().map(short).fold(0.0, f32::max);
        self.back = if snap { back } else { self.back + (back - self.back) * if back > self.back { 0.1 } else { 0.03 } };
        film(&mut self.camera, (c.eye - ahead * self.back, c.target, 0.0, c.fov));
        // So far back it stands behind fences and in the houses round a ring: what is nearer than the fighters is cut.
        let mut near: Vec<Vec3> = m.shown().map(|i| m.f[i].pos.with_y(self.arena.surface)).collect();
        near.sort_by(|a, b| a.dot(ahead).total_cmp(&b.dot(ahead)));
        self.camera.cutaway = near.first().map(|&first| ([first, near.get(1).copied().unwrap_or(first)], 0.35));
        self.camera.cutaway_all = true;
        if let Some((at, shot)) = m.shown().find_map(|i| Some((m.f[i].pos, winner_shot(self.party.pair(i, m.target[i]), 0, &m.f[i])?))) {
            film(&mut self.camera, shot);
            self.camera.cutaway = Some(([at; 2], 0.35));
        }
        if let Some(intro) = &m.intro {
            if let Some(shot) = entrance_shot(self.party.pair(intro.seat, intro.seat + 1), &intro.fight) {
                film(&mut self.camera, shot);
            }
            (self.camera.cutaway, self.camera.cutaway_all) = (None, false);
        }
        // (three arenas have a light of their own for the poses)
        self.arena.camera.light = self.arena.lights[usize::from(posing(m).is_some())];
        self.camera.light = self.arena.camera.light;
        let corner = |pick: fn(Vec3, Vec3) -> Vec3| m.f.iter().map(|f| f.pos).reduce(pick).unwrap_or_default().with_y(floor);
        let around = Some([corner(Vec3::min), corner(Vec3::max)]);
        self.camera.shadow = Some(crate::gpu::Shadow { toward: -self.arena.shadow_vec.normalize_or(Vec3::NEG_Y), floor, colour: Vec3::ZERO, alpha: Some(self.arena.shadow_strength), around });
    }

    pub fn draw(&mut self, r: &mut Renderer) -> Result<()> {
        let m = &self.melee;
        // (on contact the motion that was tested is still displayed)
        let shown: Vec<Fight> = (0..SEATS)
            .map(|i| {
                let mut fight = m.view(i);
                fight.f[0] = fight.displayed(0).clone();
                fight
            })
            .collect();
        let mut models = Vec::new();
        for (i, fight) in shown.iter().enumerate().filter(|&(i, _)| posing(m).map_or(m.intro.is_none(), |alone| alone == i)) {
            let setup = self.party.pair(i, m.target[i]);
            let pose = setup.pose(0, &fight.f[0]);
            if let Some(head) = setup.fighters[0].joints.iter().position(|j| j.name == "j_kubi").and_then(|j| pose.get(j)) {
                self.marks[i] = head.w_axis.truncate() + Vec3::Y * 0.42;
            }
            let body = self.bodies[i].draw(r, setup, fight, Some(&pose))?;
            if let Some((light, shadow)) = self.arena.searchlight(&self.camera, i, setup.light_anchor(0, &fight.f[0])) {
                for model in &body {
                    r.set_model_light(model, Some(light));
                    r.set_model_shadow(model, Some(shadow));
                }
            }
            models.extend(body);
        }
        let stage = self.arena.visible(r, self.camera.eye, m.span(), |at| m.fence_broken(at));
        r.render_with(&self.camera, &[], &stage, &models, None, &[], None)?;
        Ok(())
    }

    /// `names`: who plays each seat.
    pub fn overlay(&mut self, p: &Painter, names: [String; SEATS]) {
        if let Some(e) = self.melee.intro.as_ref().and_then(|i| i.fight.entrance.as_ref()) {
            draw_entrance(p, e);
            return;
        }
        // (as in a fight of two, nothing over the winner's own shot)
        if self.melee.f.iter().any(|f| f.state == State::Win) {
            return;
        }
        let view = self.camera.projection(p.screen.width() / p.screen.height()) * self.camera.view();
        let size = p.screen.height() * 15.0 / 448.0;
        for (i, mark) in self.marks.into_iter().enumerate() {
            let at = view * mark.extend(1.0);
            if !self.melee.alive(i) || at.w <= 0.0 {
                continue;
            }
            let x = p.screen.left() + p.screen.width() * (0.5 + 0.5 * at.x / at.w);
            let y = p.screen.top() + p.screen.height() * (0.5 - 0.5 * at.y / at.w);
            for (d, colour) in [(size * 0.08, Color32::BLACK), (0.0, SEAT_COLOURS[i])] {
                p.text(pos2(x + d, y + d), Align2::CENTER_CENTER, &names[i], FontId::proportional(size), colour);
            }
        }
        if let Some(h) = &mut self.hud {
            h.draw_four(p, &self.melee);
        }
    }
}

/// The only fighter in the picture, as in a fight of two: the one entering or the first of the winners posing.
fn posing(m: &Melee) -> Option<usize> {
    m.entering().or_else(|| m.shown().find(|&i| m.f[i].state == State::Win))
}
