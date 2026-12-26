//! The fight as Evolution's CPU opponent reads it (`cpu::Seen`): the original's fighter fields from ours.
use super::*;
use vf4::cpu::{Body, Seen};

fn angle16(a: f32) -> i16 {
    ((a / TAU * 65536.0).round() as i32) as i16
}

impl Fight {
    /// What fighter `i`, the CPU, sees this frame.
    pub fn seen(&self, s: &Setup, i: usize) -> Seen {
        let (mut me, mut op) = (self.body(s, i), self.body(s, 1 - i));
        me.advantage = self.advantage(s, i);
        op.advantage = -me.advantage;
        Seen {
            me,
            op,
            timer: self.frame as i32,
            time: self.time,
            time_start: self.round_time,
            no_throw: self.hs,
            floor: s.stage.floor_y,
            op_plays: self.f[1 - i].vm.pressed(),
            fighting: self.phase == Phase::Fight,
        }
    }

    /// F+0x20: the motion's flags as its timeline and the frame leave them.
    fn state_bits(&self, s: &Setup, i: usize) -> u32 {
        let f = &self.f[i];
        let Some(m) = s.info(i, &f.mot.name) else { return 0 };
        let frame = f.mot.f as i32;
        let mut bits = m.flags_at(frame) & !0x4000;
        // (free: a reaction when its lock is over, an evade after its first part, the rest at their recovery's end)
        let free = match m.flags {
            fl if fl & 0x8200 != 0 => f.stun == 0,
            fl if fl & 0x0400_4000 == 0x0400_0000 => m.hit_end.is_some_and(|e| frame >= e),
            _ => frame >= f.recovery.or(m.recovery_end).unwrap_or(f.mot.len),
        };
        if free {
            bits &= !1;
        }
        if f.attack_active(s, i) {
            bits |= 0x4000;
        }
        if !self.airborne_body(s, i) {
            bits &= !0x40;
        }
        bits
    }

    fn body(&self, s: &Setup, i: usize) -> Body {
        let (f, o) = (&self.f[i], &self.f[1 - i]);
        let Some(m) = s.info(i, &f.mot.name) else { return Body::default() };
        let frame = f.mot.f as i32;
        let attack = m.attack.unwrap_or_default();
        let (facing, toward) = (f.yaw + f.motion_exit_turn(s, i), f.facing_to(o.pos));
        let hips = s.hips(i, f);
        // (the raw distances, F+0x144: a broken fence still counts)
        let rays = s.stage.wall_probes(hips, facing, &[false; 24]).map(|p| p.distance);
        Body {
            chara: s.fighters[i].char_id as i32,
            motion: m.id as u16,
            frame,
            facing: angle16(facing),
            toward: angle16(toward),
            hp: f.hp,
            lock: f.stun,
            body: if f.air { 8 } else { 0 } | if f.crouch { 0x10 } else { 0 },
            state: self.state_bits(s, i),
            special: m.flags_a_at(frame),
            throw: m.flags_b_at(frame),
            attack_flags: attack.attr.into(),
            phase: if matches!(f.state, State::Down | State::Rising) { 9 } else { 0 },
            height: hips.y,
            screen_x: hips.dot(self.screen_right()),
            tech: self.tech_bits(s, i).into(),
            edge: [rays[1], rays[2], rays[3]],
            advantage: 0,
            back: !(-0x4800..=0x4800).contains(&i32::from(angle16(toward - facing))),
            throwable: self.standing_throw_eligibility(s, i),
            dist: self.dist,
            combo: f.combo,
            kind: attack.hit_level,
            hit_start: m.hit_start.unwrap_or(1),
            hit_end: m.hit_end.filter(|&e| e > 0).unwrap_or(f.mot.len),
            recovery_end: f.recovery.or(m.recovery_end).unwrap_or(f.mot.len),
            stance: if f.mot.mirror { 0x10 } else { 0 } | if f.state == State::Throw { 0x2000 } else { 0 },
            motion_flags: m.flags,
            attack: attack.flags,
            reversal: m.kaesare.map_or(0, |k| k.0),
            result: (f.contact_age == 0).then_some(f.hit_kind),
            last_motion: f.last_motion as u16,
        }
    }

    /// F+0x172, `rob_info_ctrl` 0x20e910: how many frames later than the other `i` is free of a hit or a guard.
    fn advantage(&self, s: &Setup, i: usize) -> i32 {
        const REACTION: u32 = 0x2100_8200;
        let bits = [0, 1].map(|k| self.state_bits(s, k));
        if (bits[0] | bits[1]) & REACTION == 0 || bits[0] & bits[1] & 1 == 0 {
            return 0;
        }
        let v = usize::from(bits[0] & REACTION == 0);
        let left = |k: usize| {
            let f = &self.f[k];
            let (m, frame) = (s.info(k, &f.mot.name), f.mot.f as i32);
            let end = m.and_then(|m| m.hit_end).unwrap_or(f.mot.len) - frame;
            let rest = if end > 0 { end.max(f.stun) } else { f.stun };
            match m {
                Some(m) if k != v && m.flags & 0x4000 != 0 => {
                    let start = m.hit_start.unwrap_or(1);
                    if frame < start {
                        start - frame
                    } else {
                        f.recovery.or(m.recovery_end).unwrap_or(f.mot.len) - frame
                    }
                }
                _ => rest,
            }
        };
        let later = left(v) - left(1 - v);
        if i == v {
            later
        } else {
            -later
        }
    }
}
