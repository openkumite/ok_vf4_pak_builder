//! Tech rolls: P+K+G as a fall lands gets up at once.
use super::*;

/// F+0x120's bits (bit 0, a fall that can be teched, is `Move::tech`).
const ASKED: u8 = 2;
const DOWN: u8 = 4;
const OPEN: u8 = 0x20;

impl Fight {
    /// F+0x120: what fighter `i`'s fall allows, 0 when its motion has no tech roll.
    pub(super) fn tech_bits(&self, s: &Setup, i: usize) -> u8 {
        let f = &self.f[i];
        if s.info(i, &f.mot.name).is_some_and(|m| m.tech.is_some()) {
            f.tech | 1
        } else {
            0
        }
    }

    /// Whether fighter `i` is in a tech roll and not free yet.
    pub(super) fn techs(&self, i: usize) -> bool {
        self.f[i].state == State::Move && self.f[i].mot.name.starts_with("VFX_UKM_")
    }

    /// `rob_info_sub` 0x20e4d8: the window, after each frame.
    pub(super) fn tech_window(&mut self, s: &Setup, i: usize) {
        let Some((m, [land, last])) = s.info(i, &self.f[i].mot.name).and_then(|m| Some((m, m.tech?))) else { return };
        let (left, frame) = (self.landing_frames(s, i), self.f[i].mot.f as i32);
        let (takeoff, land_frame) = (m.air.map_or(1, |a| a.takeoff), m.land_frame(self.f[i].mot.len));
        let f = &mut self.f[i];
        if frame < takeoff {
            return;
        }
        if f.tech & ASKED == 0 {
            f.tech &= !OPEN;
            let open = if land >= 0 { left <= land } else { frame - land_frame + land >= 0 };
            if f.landed || (open && frame <= last) {
                f.tech |= OPEN;
            }
        }
        if f.landed || left <= 0 {
            f.tech |= DOWN;
        }
    }

    /// `rct_sub_ukemi` 0x1f3340 and `act_rc_ukemi` 0x206e70: whether fighter `i` techs on this frame.
    pub(super) fn tech_roll(&mut self, s: &Setup, i: usize) -> bool {
        let bits = self.tech_bits(s, i);
        if self.techs(i) {
            self.f[i].vm.forget();
        }
        let f = &self.f[i];
        let Some(m) = s.info(i, &f.mot.name) else { return false };
        if bits == 0 || f.hp <= 0 || f.out || self.phase != Phase::Fight || m.flags_at(f.mot.f as i32) & 0x1_0000 != 0 {
            return false;
        }
        if bits & ASKED == 0 && (f.vm.trigger & 7 != 7 || bits & OPEN == 0) {
            return false;
        }
        if bits & DOWN == 0 {
            self.f[i].tech |= ASKED;
            return false;
        }
        // (the table 0x56b560: up and down roll to a side of the screen, the rest straight back)
        let toward = f.facing_to(self.f[1 - i].pos);
        let back = !(-0x4800..=0x4800).contains(&((wrap(toward - f.yaw - f.motion_exit_turn(s, i)) / TAU * 65536.0) as i32));
        let base = if back { wrap(toward + PI) } else { toward };
        let leftward = ((self.f[1 - i].pos - f.pos).dot(self.screen_right()) < 0.0) != back;
        let side = match f.pad {
            p if p & pad::U != 0 => Some(false),
            p if p & pad::D != 0 => Some(true),
            _ => None,
        };
        let face_down = m.flags & 0x80_0000 != 0;
        let motion = match (side.map(|down| down ^ leftward ^ f.stance), face_down) {
            (None, false) => "VFX_UKM_AOMUKE_FR",
            (Some(false), false) => "VFX_UKM_AOMUKE_L",
            (Some(true), false) => "VFX_UKM_AOMUKE_R",
            (None, true) => "VFX_UKM_UTUBUSE_BK",
            (Some(false), true) => "VFX_UKM_UTUBUSE_R",
            (Some(true), true) => "VFX_UKM_UTUBUSE_L",
        };
        let entry = s.info(i, motion).map_or(0.0, |m| if m.flags & 0x40_0000 != 0 { -f32::from(m.entry_turn.unwrap_or(i16::MIN)) / 65536.0 * TAU } else { 0.0 });
        let entry = if f.stance { -entry } else { entry };
        if !self.play(s, i, motion, false, End::Recover, Some(State::Move)) {
            return false;
        }
        let f = &mut self.f[i];
        f.turn_in_place(wrap(base + entry - f.yaw));
        f.pos.y = s.stage.floor_y;
        (f.vel, f.air, f.landed, f.crouch) = (Vec3::ZERO, false, false, false);
        (f.stun, f.combo, f.combo_damage, f.ex, f.launch, f.request) = (0, 0, 0, 0.0, None, None);
        f.down_after_landing = None;
        f.vm.motion_started();
        self.hs = self.hs.max(s.info(i, motion).and_then(|m| m.recovery_end).unwrap_or(0) + 2);
        true
    }
}
