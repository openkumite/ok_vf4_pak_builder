//! What a step of the fight sounds like (gameplay/sounds.json, audio/se.json; PCSX2-measured by vf4conv12).

use super::{character_voice, Setup};
use crate::rules::fight::{Fighter, Phase};
use crate::rules::sound::{contact_cues, Contact, Source};
use ok_pak_assets::sound::Sound;
use std::path::{Path, PathBuf};

/// The motion a fighter was in before the step.
pub struct Heard(String, f32);

impl Heard {
    pub fn of(f: &Fighter) -> Self {
        Self(f.mot.name.clone(), f.mot.f)
    }
}

/// Effects, then the voices to stop, then those to start.
pub fn order(s: &Sound) -> u8 {
    match s.voice {
        None => 0,
        Some(_) if s.file.as_os_str().is_empty() => 1,
        Some(_) => 2,
    }
}

pub struct Bank<'a> {
    pub root: &'a Path,
    pub ids: &'a serde_json::Value,
    pub se: &'a serde_json::Value,
}

impl Bank<'_> {
    /// The sound file of bank `bank`'s Sesq set / sequence.
    pub fn file(&self, bank: &str, set: i64, seq: i64) -> Option<PathBuf> {
        self.se["banks"][bank]["sequences"][format!("{set}_{seq}")].as_str().map(|f| self.root.join(f))
    }

    fn effect(&self, bank: &str, set: i64, seq: i64) -> Option<Sound> {
        self.file(bank, set, seq).map(|file| Sound { file, volume: 1.0, speed: 1.0, voice: None, loop_at: None })
    }

    fn resolve(&self, id: i64) -> Option<(i64, i64)> {
        let e = if id < 3201 { &self.ids["ids"][id as usize] } else { &self.ids["added"][(id - 3201) as usize] };
        let (a, b) = (e[0].as_i64()?, e[1].as_i64()?);
        (0..0x7ffd).contains(&a).then_some((a, b))
    }

    /// The voice of the fighter on `seat` (the 1P's and the 2P's lines in turn), on a channel of its own.
    fn voice(&self, character: usize, seat: usize, code: i32) -> Option<Sound> {
        let mut voice = character_voice(self.root, self.ids, self.se, character, seat % 2, code)?;
        voice.voice = Some(48 + seat as u8);
        Some(voice)
    }

    /// The announcer on se_system (port 0) at the round's intro (set 1 sequences 1, 1 + the round, 11, 12) and its end.
    pub fn round(&self, (phase, pt): (Phase, i32), (now, at): (Phase, i32), round: u32, judge: usize) -> Vec<Sound> {
        let mut want = Vec::new();
        if now == Phase::Ready {
            // (game_round_disp 0x22b650: at 120 and 60 of its 150 frames)
            want.extend([(1, 1), (30, 1 + i64::from(round)), (90, 11)].into_iter().filter(|&(t, _)| pt < t && at >= t).map(|(_, seq)| seq));
        }
        if phase == Phase::Ready && now == Phase::Fight {
            want.push(12);
        }
        if phase == Phase::Fight && now == Phase::Ko {
            // game_judge_init 0x22a224: table 0x54b7e0, sound IDs
            // 950, 955, 951, 960, 948 -> SE_SYSTEM 1:13..17.
            want.push(13 + judge as i64);
        }
        want.into_iter().filter_map(|seq| self.effect("SE_SYSTEM", 1, seq)).collect()
    }

    /// The `sound` events of fighter `i`'s motion on `seat` (snd_req_rob_act's port 1, se_fd: sounds.json `ids`) as its
    /// frame passes them, and its voice.
    pub fn motion(&self, out: &mut Vec<Sound>, setup: &Setup, f: &Fighter, (i, seat): (usize, usize), before: &Heard) {
        let m = &f.mot;
        let from = if m.name == before.0 { before.1 } else { -1.0 };
        let Some(info) = setup.info(i, &m.name) else { return };
        for e in info.timeline.iter().filter(|e| (e.frame as f32) > from && e.frame as f32 <= m.f) {
            match e.kind.as_str() {
                "sound2" => out.extend(self.voice(setup.fighters[i].char_id, seat, e.id)),
                "sound" if e.id >= 0 => out.extend(self.resolve(i64::from(e.id)).and_then(|(set, seq)| self.effect("SE_FD", set, seq))),
                _ => {}
            }
        }
    }

    /// Hit, guard and deflection cues use the contact result and authored
    /// overrides. Wall/landing sound coverage remain open.
    pub fn contact(&self, out: &mut Vec<Sound>, setup: &Setup, event: &Contact, seats: [usize; 2]) {
        let Some(motion) = setup.info(event.actor, &event.motion) else { return };
        let characters = [0, 1].map(|i| setup.fighters[i].char_id);
        for cue in contact_cues(event, motion, characters, self.ids) {
            let bank = match cue.source {
                Source::Voice(side) => {
                    out.extend(self.voice(characters[side], seats[side], cue.id));
                    continue;
                }
                Source::VoiceStop(side) => {
                    out.push(Sound { file: Default::default(), volume: 1.0, speed: 1.0, voice: Some(48 + seats[side] as u8), loop_at: None });
                    continue;
                }
                Source::Shared => Some("SE_FD".to_string()),
                Source::Character(side) => self.ids["characters"][characters[side]]["se_bank"]
                    .as_u64()
                    .and_then(|b| self.ids["sound_file"][b as usize][0].as_str())
                    .and_then(|p| Path::new(p).file_stem())
                    .and_then(|p| p.to_str())
                    .map(str::to_uppercase),
            };
            out.extend(bank.zip(self.resolve(i64::from(cue.id))).and_then(|(bank, (set, seq))| self.effect(&bank, set, seq)));
        }
    }
}
