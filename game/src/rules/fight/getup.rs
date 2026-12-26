//! Getting up: tech rolls (P+K+G as a fall lands) and the rises from the ground.
use super::*;

/// F+0x120's bits (bit 0, a fall that can be teched, is `Move::tech`).
const ASKED: u8 = 2;
const DOWN: u8 = 4;
const OPEN: u8 = 0x20;

// the basic motions' rows (`rct_sub_rise`'s request); the row after each is for lying face down
const IN_PLACE: usize = 45;
const SIDE_UP: usize = 51;
const SIDE_DOWN: usize = 53;
const KICK: usize = 84;
const LOW_KICK: usize = 88;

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

    /// F+0x1d0 & 1: its back is to the opponent.
    fn lies_away(&self, s: &Setup, i: usize) -> bool {
        let f = &self.f[i];
        let off = wrap(f.facing_to(self.f[1 - i].pos) - f.yaw - f.motion_exit_turn(s, i));
        !(-0x4800..=0x4800).contains(&((off / TAU * 65536.0) as i32))
    }

    /// Whether the motions named left and right change places: up is the left of who faces right.
    fn mirrored_side(&self, s: &Setup, i: usize) -> bool {
        let leftward = (self.f[1 - i].pos - self.f[i].pos).dot(self.screen_right()) < 0.0;
        leftward ^ self.lies_away(s, i) ^ self.f[i].stance
    }

    /// `rct_sub_rise` 0x1f3760: any press gets up as soon as the lock allows and shortens it; which one says how.
    pub(super) fn rise_press(&mut self, s: &Setup, i: usize) {
        let away = self.lies_away(s, i);
        let f = &mut self.f[i];
        let new = f.vm.trigger;
        if f.state != State::Down || new == 0 {
            return;
        }
        f.mash += 1;
        let row = f.rise.unwrap_or(IN_PLACE);
        f.rise = Some(if new & pad::P != 0 {
            if row == IN_PLACE {
                55
            } else {
                row
            }
        } else if new & pad::K != 0 {
            if f.pad & pad::D != 0 {
                LOW_KICK
            } else {
                KICK
            }
        } else if new & pad::G != 0 && f.pad & (pad::U | pad::D) != 0 {
            if f.pad & pad::D != 0 {
                SIDE_DOWN
            } else {
                SIDE_UP
            }
        } else if new & pad::G != 0 && f.pad & pad::F != 0 {
            IN_PLACE
        } else if new & pad::G != 0 && f.pad & pad::B != 0 {
            if away {
                47
            } else {
                49
            }
        } else {
            row
        });
    }

    /// `act_rc_rise` 0x207c10: lies until the lock is over, or mashed away, then until a press or 40 frames.
    pub(super) fn down_tick(&mut self, s: &Setup, i: usize) {
        let f = &mut self.f[i];
        if f.state != State::Down || f.hp <= 0 || f.down_hold {
            return;
        }
        f.stun = (f.stun - 1).max(0);
        if f.stun > 0 && 2 * f.mash < f.stun {
            return;
        }
        f.stun = 0;
        f.down_t += 1;
        if (f.rise.is_none() && f.down_t < 40) || self.phase != Phase::Fight {
            return;
        }
        let f = &self.f[i];
        let face_down = usize::from(s.info(i, &f.mot.name).is_some_and(|m| m.flags & 0x80_0000 != 0));
        let row = match f.rise.unwrap_or(IN_PLACE) {
            row @ (SIDE_UP | SIDE_DOWN) => {
                if (row == SIDE_DOWN) ^ self.mirrored_side(s, i) {
                    SIDE_DOWN
                } else {
                    SIDE_UP
                }
            }
            row @ (KICK | LOW_KICK) => row + if self.lies_away(s, i) { 2 } else { 0 },
            row => row,
        };
        let Some(name) = s.basic(i, f.style, row + face_down).or_else(|| s.basic(i, f.style, IN_PLACE + face_down)).map(str::to_string) else {
            return self.stance(s, i);
        };
        let attack = self.move_state(s, i, &name) == Some(State::Attack);
        // (it rises facing the way it lies: PCSX2, Lau thrown by Akira rises backing away from him)
        if attack {
            self.play(s, i, &name, false, End::Recover, Some(State::Attack));
        } else {
            self.play(s, i, &name, false, End::Stance, Some(State::Rising));
        }
        self.hs = self.hs.max(s.info(i, &name).and_then(|m| if attack { m.hit_end } else { m.recovery_end }).unwrap_or(0));
    }

    /// `com_rc_rise` 0x208060: a rise's branch to a kick or to a crouch (`VFX_RISECANCEL_SY`).
    pub(super) fn rise_branch(&mut self, s: &Setup, i: usize, word: u32) -> Option<String> {
        let n = word & 0xffff;
        if word & 0x2_0000 == 0 {
            return s.name_of(i, n).map(str::to_string);
        }
        if s.info(1 - i, &self.f[1 - i].mot.name).is_none_or(|m| m.flags_at(self.f[1 - i].mot.f as i32) & 0x2104_0e00 == 0) {
            self.hs = 0;
        }
        s.basic(i, self.f[i].style, n as usize + usize::from(self.lies_away(s, i))).map(str::to_string)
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
        let base = if self.lies_away(s, i) { wrap(toward + PI) } else { toward };
        let side = match f.pad {
            p if p & pad::U != 0 => Some(false),
            p if p & pad::D != 0 => Some(true),
            _ => None,
        };
        let face_down = m.flags & 0x80_0000 != 0;
        let motion = match (side.map(|down| down ^ self.mirrored_side(s, i)), face_down) {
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
