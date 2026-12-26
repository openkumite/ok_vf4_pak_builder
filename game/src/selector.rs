//! What moves on the character select (SLUS-20616 vfx_sel_chara_* 0x238480..0x23d7b0), in frames at 60 a second.

use core::f32::consts::PI;

/// `ChrSel_OpeningAnimationDisp_*`: until then only the lattice, the cells and the clock come in.
pub const OPENING: u32 = 40;
/// 0x7477f8, `vfx_sel_select_mode_end`: a choice is shown this long.
pub const DECIDED: u32 = 90;
/// Then the screen goes black (as filmed from the PS2 version).
pub const FADE: u32 = 24;
/// 0x7477f0: a costume fades into the other.
pub const RECOLOUR: u32 = 10;
/// 0x747808: the cursor's way to the next cell.
pub const TRAVEL: u32 = 36;

#[derive(Clone, Copy, Default)]
pub struct Side {
    /// 0x7477e8: since the character changed.
    pub t: u32,
    pub decided: Option<u32>,
    pub recolour: u32,
    pub travel: u32,
    /// Where the cursor goes, right and down.
    pub way: [f32; 2],
    /// 0x747810, the resting cursor's alpha.
    pub pulse: f32,
    rising: bool,
    costume: usize,
}

#[derive(Clone)]
pub struct Motion {
    pub opening: u32,
    pub frame: u32,
    /// `sel_roll_timer` 0x7479c0: each portrait turning about its upright and its level axis.
    pub rolls: [[u8; 2]; 16],
    pub sides: [Side; 2],
}

impl Motion {
    pub fn new() -> Self {
        Self { opening: 0, frame: 0, rolls: [[0; 2]; 16], sides: [Side { pulse: 0.7, ..Side::default() }; 2] }
    }

    /// The cell a player finds selected opens from its edge.
    pub fn arrive(&mut self, side: usize, slot: usize) {
        self.rolls[slot] = [14; 2];
        self.sides[side] = Side { pulse: 0.7, costume: self.sides[side].costume, ..Side::default() };
    }

    pub fn moved(&mut self, side: usize, slot: usize, x: i32, y: i32) {
        if self.rolls[slot] == [0; 2] {
            self.rolls[slot][usize::from(y != 0)] = 1;
        }
        let s = &mut self.sides[side];
        (s.t, s.travel, s.pulse) = (0, TRAVEL, 0.7);
        s.way = if y != 0 { [0.0, y as f32 * 40.0] } else { [x as f32 * 70.0, 0.0] };
    }

    pub fn step(&mut self, selected: [Option<usize>; 2], costumes: [usize; 2]) {
        self.frame += 1;
        if self.opening < OPENING {
            self.opening += 1;
            return;
        }
        for (cell, roll) in self.rolls.iter_mut().enumerate() {
            for r in roll {
                if (1..=28).contains(r) {
                    *r += 1;
                } else if !selected.contains(&Some(cell)) {
                    *r = 0;
                }
            }
        }
        for (s, costume) in self.sides.iter_mut().zip(costumes) {
            if s.costume != costume {
                // (a new character comes in its own costume at once)
                s.recolour = if s.t == 0 { 0 } else { RECOLOUR };
                s.costume = costume;
            } else {
                s.recolour = s.recolour.saturating_sub(1);
            }
            s.t += 1;
            s.decided = s.decided.map(|d| d + 1);
            if s.travel > 0 {
                s.travel -= 1;
                continue;
            }
            s.pulse += if s.rising { 0.012 } else { -0.012 };
            if !(0.2..0.7).contains(&s.pulse) {
                (s.pulse, s.rising) = (s.pulse.clamp(0.2, 0.7), !s.rising);
            }
        }
    }
}

/// `sel_cha_small_disp` 0x23ac50: half a turn in 28 frames, seen from the front.
pub fn turned(roll: [u8; 2]) -> [f32; 2] {
    roll.map(|r| if (1..=28).contains(&r) { (PI * f32::from(r) / 28.0).cos().abs() } else { 1.0 })
}

/// The big pictures' way in: a quarter of the rest each frame, then one point.
fn slide(from: f32, quick: u32, last: u32, frames: i32) -> f32 {
    let Ok(frames) = u32::try_from(frames) else { return from };
    if frames >= last {
        return 0.0;
    }
    (1..=frames).fold(from, |x, n| if n < quick { x - (x / 4.0).trunc() } else { (x.abs() - 1.0).max(0.0).copysign(x) })
}

/// `chara_big_a_disp` 0x23a3a0: the portrait's offset and alpha.
pub fn portrait(t: u32) -> (f32, f32) {
    let u = t as i32 - 10;
    (slide(-136.0, 16, 46, u), (u as f32 / 20.0).clamp(0.0, 1.0))
}

/// `chara_big_b_disp` 0x239f30: the standing figure's offset and alpha.
pub fn figure(t: u32) -> (f32, f32) {
    let u = t as i32 - 4;
    (slide(112.0, 12, 52, u), (u as f32 / 10.0).clamp(0.0, 1.0))
}

/// The portrait's alpha after the choice, and how far (0..1) its bright copy has grown.
pub fn chosen(decided: u32) -> (f32, f32) {
    let s = decided.min(DECIDED) as f32;
    (if s < 3.0 { 1.0 - s / 3.0 } else { ((s - 3.0) / 37.0).min(1.0) }, (s / 40.0).min(1.0))
}

/// A ring's scale and alpha.
pub fn ring((from, to): (f32, f32), (quick, slow): (u32, f32), frames: i32, last: u32) -> Option<(f32, f32)> {
    let n = u32::try_from(frames).ok().filter(|&n| n <= last)?;
    let scale = (1..=n).fold(from, |f, n| if n < quick { f + (to - f) / slow } else { f + 0.01 }.min(to));
    Some((scale, 1.0 - n as f32 / last as f32))
}

/// `calc_sel_move_*` 0x2e6180: the value between two keys, None before the first.
pub fn sampled<const N: usize>(keys: &[(f32, [f32; N])], t: f32) -> Option<[f32; N]> {
    let next = keys.iter().position(|k| k.0 > t).unwrap_or(keys.len());
    let (t0, a) = *keys.get(next.checked_sub(1)?)?;
    let Some(&(t1, b)) = keys.get(next) else { return Some(a) };
    let part = (t - t0) / (t1 - t0);
    Some(core::array::from_fn(|i| a[i] + (b[i] - a[i]) * part))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn portraits_turn_about_the_axis_of_the_move() {
        let mut m = Motion::new();
        m.opening = OPENING;
        m.moved(0, 3, 1, 0);
        m.moved(1, 9, 0, 1);
        assert_eq!((m.rolls[3], m.rolls[9]), ([1, 0], [0, 1]));
        for _ in 0..13 {
            m.step([Some(3), Some(9)], [0; 2]);
        }
        // Edge-on in the middle of the turn.
        assert!(turned(m.rolls[3])[0] < 1e-6 && turned(m.rolls[3])[1] == 1.0);
        assert!(turned(m.rolls[9])[1] < 1e-6 && turned(m.rolls[9])[0] == 1.0);
        for _ in 0..40 {
            m.step([Some(3), None], [0; 2]);
        }
        // The selected one keeps its lit face; one left behind is ready to turn again.
        assert_eq!((m.rolls[3], m.rolls[9]), ([29, 0], [0, 0]));
        assert_eq!(turned(m.rolls[3]), [1.0; 2]);
    }

    #[test]
    fn big_pictures_slide_in_from_their_own_sides() {
        assert_eq!([0, 10, 11, 12].map(|t| portrait(t).0), [-136.0, -136.0, -102.0, -77.0]);
        assert_eq!([0, 4, 5, 6].map(|t| figure(t).0), [112.0, 112.0, 84.0, 63.0]);
        assert_eq!((portrait(56), figure(56)), ((0.0, 1.0), (0.0, 1.0)));
        assert_eq!((portrait(20).1, figure(9).1), (0.5, 0.5));
    }

    #[test]
    fn a_choice_flashes_and_keys_are_linear() {
        assert_eq!([0, 3, 40, 90].map(|s| chosen(s).0), [1.0, 0.0, 1.0, 1.0]);
        assert_eq!(ring((0.5, 2.0), (18, 16.0), -1, 60), None);
        assert_eq!(ring((0.5, 2.0), (18, 16.0), 0, 60), Some((0.5, 1.0)));
        assert_eq!(ring((0.5, 2.0), (18, 16.0), 61, 60), None);
        let keys = [(0.0, [10.0]), (10.0, [20.0])];
        assert_eq!([-1.0, 0.0, 5.0, 99.0].map(|t| sampled(&keys, t)), [None, Some([10.0]), Some([15.0]), Some([20.0])]);
    }
}
