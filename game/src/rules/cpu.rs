//! The CPU opponent, as Evolution's `enemy_ctrl_main` 0x2e55f0 plays it: every frame it notes the situation
//! (`enm_flag_set`), sets its rates (`enm_param_set`), picks one of 18 modes (`cpu_no_act_check`), and the mode starts
//! a pad sequence (`CM_*`, [pad, frames] steps) that `cpu_csw_control` plays as the CPU's pad. The sequences and
//! tables are the pack's `gameplay/cpu_ai.json`; names and field offsets below are the original's.
//! shortcut: the memory of the player's strings (`ai_memory`, AI training's `ai_type`) and Training's own checks
//! (`ent*`) are not here.

use anyhow::{ensure, Result};
use serde_json::Value;
use std::collections::HashMap;
use std::sync::Arc;

/// pad bits as the sequences hold them (the CTRL's side-relative ones): G 1, P 2, K 4, forward 0x10, back 0x20,
/// down 0x40, up 0x80
pub const G: u32 = 1;
pub const FWD: u32 = 0x10;

/// Cpu+4: what `enm_flag_set` notes of the fight.
mod f {
    pub const DOWN: u32 = 0x4;
    pub const RISING: u32 = 0x8;
    pub const TECH: u32 = 0x100;
    pub const THROWN: u32 = 0x800;
    pub const STAGGER: u32 = 0x2000;
    pub const NEAR_THROW: u32 = 0x8000;
    pub const GUARD_OK: u32 = 0x1_0000;
    /// the opponent's attack before its last active frame, and after it
    pub const OPP_ATTACK: u32 = 0x2_0000;
    pub const OPP_LATE: u32 = 0x100_0000;
    pub const OPP_THROW: u32 = 0x8_0000;
    pub const OPP_AIR: u32 = 0x10_0000;
    pub const OPP_DOWN: u32 = 0x20_0000;
    pub const OPP_BACK: u32 = 0x200_0000;
    pub const OPP_CHARGE: u32 = 0x400_0000;
    pub const OPP_HIT: u32 = 0x800_0000;
    pub const BACK: u32 = 0x1000_0000;
    /// a mode runs / the CPU may decide / its body is not free yet
    pub const MODE: u32 = 0x2000_0000;
    pub const FREE: u32 = 0x4000_0000;
    pub const BUSY: u32 = 0x8000_0000;
}

/// cpu_rate_tbl's packed fourteen-byte record, exported without dropping its
/// final two bytes. Delays map to Cpu+0x34..0x38; rates to +0x13d..0x144.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct RankParameters {
    pub delays: [i16; 3],
    pub rates: [u8; 8],
}

/// the rates' places: attack, throw, guard, dodge, throw escape, dodge wait, struggle, tech roll
const ATTACK: usize = 0;
const THROW: usize = 1;
const GUARD: usize = 2;
const DODGE: usize = 3;
const ESCAPE: usize = 4;
const DODGE_WAIT: usize = 5;
const STRUGGLE: usize = 6;
const TECH_ROLL: usize = 7;

/// One fighter as the CPU reads it (offsets in the original's fighter record).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Body {
    /// +1
    pub chara: i32,
    /// +8, +0xa
    pub motion: u16,
    pub frame: i32,
    /// +0xe, +0x1dc: facing and the direction to the other (16-bit angles)
    pub facing: i16,
    pub toward: i16,
    /// +0x10, +0x12
    pub hp: i32,
    pub lock: i32,
    /// +0x18: 8 airborne, 0x10 crouching
    pub body: u32,
    /// +0x20: the motion's flags and the state's
    pub state: u32,
    /// +0x24, +0x28, +0x30
    pub special: u32,
    pub throw: u32,
    pub attack_flags: u32,
    /// +0x63
    pub phase: i32,
    /// +0x90, +0xc8: the hips' height, the place across the screen
    pub height: f32,
    pub screen_x: f32,
    /// +0x120
    pub tech: u32,
    /// +0x148: from the ring's edge behind, and to the sides
    pub edge: [f32; 3],
    /// +0x172: frames of advantage its guard or hit left
    pub advantage: i32,
    /// +0x1d0 & 1
    pub back: bool,
    /// +0x1d4
    pub throwable: u32,
    /// +0x1e0
    pub dist: f32,
    /// +0x242
    pub combo: i32,
    /// +0x294
    pub kind: i32,
    /// +0x2d4, 0x2d6, 0x2d8
    pub hit_start: i32,
    pub hit_end: i32,
    pub recovery_end: i32,
    /// +0x306
    pub stance: u32,
    /// +0x310, +0x314, +0x31c: the motion's flags, its attack's, the reversals' class
    pub motion_flags: u32,
    pub attack: u32,
    pub reversal: u32,
    /// the last hit's record (+0x3c): its word 0x20, its result 0x94
    pub result: Option<i32>,
    /// the motion a frame ago (+0x570 -> +4)
    pub last_motion: u16,
}

/// What the CPU sees this frame.
#[derive(Clone, Copy, Debug, Default)]
pub struct Seen {
    pub me: Body,
    pub op: Body,
    /// power_on_timer
    pub timer: i32,
    /// the round's frames left, and at its start (game_timer, game_timer_org)
    pub time: i32,
    pub time_start: i32,
    /// nagerenai_timer: frames a throw is still barred
    pub no_throw: i32,
    /// stage_ptr +0x2c
    pub floor: f32,
    /// the other player pressed G, P or K this frame
    pub op_plays: bool,
    /// the round is on: nobody is down and out, the clock runs
    pub fighting: bool,
}

#[derive(Clone, Copy, Debug)]
enum Table {
    Normal,
    Low,
    Fast,
    Throw,
    CrouchThrow,
    Turn,
    Combo,
    Stagger,
    Back,
    Mid,
    Crouch,
}
const TABLES: [&str; 11] = ["nrm", "low_level", "fast", "nage", "sya_nage", "furimuki", "combo", "yoroke", "bak", "mid", "sya"];

/// The sequences and the character's tables of them.
#[derive(Debug)]
struct Book {
    seqs: Vec<Vec<(u32, u32)>>,
    named: HashMap<String, usize>,
    tables: Vec<Vec<usize>>,
    lists: HashMap<&'static str, Vec<usize>>,
    ranks: Vec<RankParameters>,
    /// cpu_rate_sub_tbl, a rate by the game's difficulty
    sub: [u8; 5],
    /// emy_land_time_tbl's window: an airborne opponent's hips this far over the floor take a combo
    juggle: (f32, f32),
}

const RISE: &str = "rise_waza_tbl";
const TECHS: &str = "ukemi_dir_tbl";
const LOW_ESCAPES: &str = "sya_nagekaeshi_dir_tbl";
const ESCAPES: &str = "nagekaeshi_dir_tbl";

/// Cpu+0xc: `cpu_mode_tbl` 0x580920's places.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
#[repr(u32)]
enum Mode {
    NoAct,
    Forward,
    Attack,
    Throw,
    Guard,
    Turn,
    Dodge,
    Struggle,
    Rise,
    Stagger,
    Reversal,
    TechRoll,
    Escape,
    Pattern,
    Revise,
    Counter,
    OppDown,
    AvoidThrow,
}

/// Cpu+0x14: idle, or a sequence to start / running.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Play {
    None,
    Idle,
    Start,
    Run,
}

#[derive(Clone, Debug)]
pub struct Cpu {
    book: Arc<Book>,
    chara: i32,
    /// cpu_chapter: the Arcade course's stage, 0 first
    chapter: i32,
    /// user_back +8: the game's difficulty
    level: usize,
    rank: usize,
    flags: u32,
    mode: Mode,
    /// Cpu+0x12c
    step: u32,
    /// Cpu+0x10: 0 lets the difficulty's own attack rate rule for a while
    mood: u32,
    play: Play,
    seq: usize,
    at: usize,
    left: u32,
    pad: u32,
    wait_attack: i32,
    wait_throw: i32,
    wait_guard: i32,
    /// Cpu+0x145: this frame's rates
    rates: [u8; 8],
    /// the other's last attacks with their distance, and those it repeats
    attacks: [(u16, f32); 16],
    repeated: [(u16, f32); 8],
    throws: [u16; 16],
    repeated_throws: [u16; 8],
    rise: u8,
    combo: bool,
    mode_timer: u32,
    mood_timer: i32,
    idle: u32,
    seed: u32,
}

/// (the first `n` and the rest one place on)
fn push<T: Copy, const N: usize>(ring: &mut [T; N], v: T) {
    ring.copy_within(0..N - 1, 1);
    ring[0] = v;
}

/// `hame_mem_check` 0x2e2a40: every entry met again later in the ring joins the memory unless it is there.
fn remember<T: Copy, const N: usize>(ring: &[T; 16], memory: &mut [T; N], id: impl Fn(&T) -> u16) {
    let repeated: Vec<T> = (0..16).filter(|&i| id(&ring[i]) != 0 && ring[i + 1..].iter().filter(|v| id(v) == id(&ring[i])).count() >= 2).map(|i| ring[i]).collect();
    for v in repeated {
        if memory.iter().all(|m| id(m) != id(&v)) {
            push(memory, v);
        }
    }
}

impl Cpu {
    /// Character `char_id`'s CPU from `cpu_ai.json`; None when it has no attack table there.
    pub fn new(cpu_ai: &Value, char_id: usize, seed: u32) -> Option<Self> {
        let o = cpu_ai["objects"].as_object()?;
        let (mut seqs, mut named) = (Vec::new(), HashMap::new());
        for (name, v) in o {
            let Some(steps) = v["steps"].as_array() else { continue };
            named.insert(name.clone(), seqs.len());
            seqs.push(steps.iter().filter_map(|p| Some((p[0].as_u64()? as u32, p[1].as_u64()? as u32))).collect());
        }
        let list = |name: &str| -> Vec<usize> {
            o.get(name).and_then(|t| t["words"].as_array()).into_iter().flatten().filter_map(Value::as_str).take_while(|n| *n != "CM_no_act").filter_map(|n| named.get(n).copied()).collect()
        };
        let tables: Vec<Vec<usize>> = TABLES.iter().map(|t| o.get(&format!("cpu_chara_{t}_tbl")).and_then(|t| t["words"].get(char_id)).and_then(Value::as_str).map(list).unwrap_or_default()).collect();
        // (12-byte entries: a word, then the window's low and high as f32 bits)
        let w = |k: usize| o.get("emy_land_time_tbl").and_then(|t| t["words"].get(char_id * 3 + k)).and_then(Value::as_u64).map(|b| f32::from_bits(b as u32));
        let juggle = (w(1).unwrap_or(1.2), w(2).unwrap_or(2.2));
        // Packs without the table used training's rank 30, checked against the live original.
        let ranks = serde_json::from_value::<Vec<Value>>(cpu_ai["rank_parameters"].clone()).unwrap_or_default();
        let ranks = ranks
            .iter()
            .map(|r| Some(RankParameters { delays: serde_json::from_value(r["delays"].clone()).ok()?, rates: serde_json::from_value(r["rates"].clone()).ok()? }))
            .collect::<Option<Vec<_>>>()
            .filter(|r| r.len() == 31);
        let ranks = ranks.unwrap_or_else(|| vec![RankParameters { delays: [1, 4, 2], rates: [232, 120, 224, 160, 112, 48, 255, 240] }; 31]);
        let lists = [RISE, TECHS, LOW_ESCAPES, ESCAPES].map(|n| (n, list(n))).into();
        if tables[Table::Normal as usize].is_empty() {
            return None;
        }
        let book = Arc::new(Book { seqs, named, tables, lists, ranks, sub: [0x14, 0x82, 0xb4, 0xdc, 0xf0], juggle });
        let rates = book.ranks[30].rates;
        Some(Self {
            book,
            chara: char_id as i32,
            chapter: 0,
            level: 2,
            rank: 30,
            flags: 0,
            mode: Mode::NoAct,
            step: 0,
            mood: 0,
            play: Play::None,
            seq: 0,
            at: 0,
            left: 0,
            pad: 0,
            wait_attack: 0,
            wait_throw: 0,
            wait_guard: 0,
            rates,
            attacks: [(0, 0.0); 16],
            repeated: [(0, 0.0); 8],
            throws: [0; 16],
            repeated_throws: [0; 8],
            rise: 0,
            combo: false,
            mode_timer: 0,
            mood_timer: 0,
            idle: 0,
            seed,
        })
    }

    /// The rank (0..=30), the Arcade course's stage and the game's difficulty (0..=4).
    pub fn set_rank(&mut self, rank: usize, chapter: i32, level: usize) -> Result<()> {
        ensure!(rank < self.book.ranks.len(), "CPU rank {rank} is not 0..=30");
        ensure!(level < self.book.sub.len(), "difficulty {level} is not 0..=4");
        (self.rank, self.chapter, self.level) = (rank, chapter.max(0), level);
        Ok(())
    }

    /// `nlRand2` 0x1c86f0's byte.
    fn rand(&mut self) -> u32 {
        self.seed = self.seed.wrapping_mul(0x343fd).wrapping_add(0x26_9ec3) & 0x7fff_ffff;
        self.seed >> 16 & 0xff
    }

    fn has(&self, bit: u32) -> bool {
        self.flags & bit != 0
    }

    fn is_idle(&self) -> bool {
        self.play == Play::Idle
    }

    fn stop(&mut self) {
        (self.play, self.pad, self.at, self.left) = (Play::Idle, 0, 0, 0);
    }

    fn start(&mut self, seq: usize) {
        (self.play, self.seq, self.pad, self.at, self.left) = (Play::Start, seq, 0, 0, 0);
    }

    fn cm(&mut self, name: &str) {
        // (a pack without the sequence stands still for a frame, CM_no_act)
        self.start(self.book.named.get(name).copied().unwrap_or(usize::MAX));
    }

    fn list(&mut self, name: &'static str, i: usize) {
        self.start(self.book.lists[name].get(i).copied().unwrap_or(usize::MAX));
    }

    /// One of the character's `t` at random.
    fn pick(&mut self, t: Table) {
        let r = self.rand() as usize;
        let table = &self.book.tables[t as usize];
        self.start(table.get(r % table.len().max(1)).copied().unwrap_or(usize::MAX));
    }

    /// The mode is over: decide again.
    fn done(&mut self) {
        self.flags |= f::FREE;
        self.set(Mode::NoAct);
    }

    fn set(&mut self, m: Mode) {
        (self.mode, self.step) = (m, 0);
    }

    fn go(&mut self, m: Mode) {
        #[cfg(test)]
        tests::STARTED.with_borrow_mut(|s| *s.entry(format!("{m:?}")).or_insert(0) += 1);
        self.flags = self.flags & !f::FREE | f::MODE;
        self.set(m);
    }

    /// This frame's pad (side-relative bits).
    pub fn pad(&mut self, v: &Seen) -> u32 {
        if !v.fighting {
            return 0;
        }
        self.watch(v);
        self.idle = if v.op_plays { 0 } else { self.idle + 1 };
        // (a player who touches nothing for eight seconds meets the strongest rank)
        let rank = if self.idle >= 480 { 30 } else { self.rank };
        let p = self.book.ranks[rank];
        self.note(v);
        if self.wait_guard != 0 {
            self.wait_guard -= 1;
        } else {
            self.flags |= f::GUARD_OK;
        }
        self.set_rates(v, rank, &p);
        let before = self.mode;
        self.decide(v, &p);
        if self.mode != before {
            self.mode_timer = 0;
        } else if self.play != Play::Run {
            self.mode_timer += 1;
        }
        if self.has(f::MODE) {
            self.act(v, &p);
        }
        self.advance();
        let pad = self.pad;
        if self.mode_timer >= 180 {
            self.done();
        }
        pad
    }

    /// `hame_buf_move` 0x2e2cd0: notes the attacks and throws that land, to know those the player repeats.
    fn watch(&mut self, v: &Seen) {
        if let Some(r) = v.op.result {
            if !(1..=5).contains(&r) || v.op.stance & 0x2000 != 0 {
                return;
            }
            push(&mut self.attacks, (v.op.motion, v.op.dist));
            remember(&self.attacks, &mut self.repeated, |v| v.0);
        }
        if v.op.state & 0x10_0000 != 0 && v.me.state & 0x20_0000 != 0 && v.op.frame == 1 {
            push(&mut self.throws, v.op.motion);
            remember(&self.throws, &mut self.repeated_throws, |v| *v);
        }
    }

    /// `enm_flag_set` 0x2e4c80
    fn note(&mut self, v: &Seen) {
        let (me, op) = (&v.me, &v.op);
        let mut s = self.flags & 0x6001_0200;
        let mut set = |on: bool, bit: u32| s |= if on { bit } else { 0 };
        let attacking = op.motion_flags & 0x4000 != 0;
        set(me.body & 8 != 0, 1);
        set(me.body & 0x80 != 0, 2);
        set(me.state & 0xc00 != 0, f::DOWN);
        set(me.state & 0x4_0000 != 0, f::RISING);
        set(me.state & 0x20 != 0, 0x10);
        set(me.state & 0x4000 != 0, 0x40);
        set(me.state & 1 == 0, 0x1000);
        set(me.state & 0x108_0000 != 0, f::STAGGER);
        set(me.tech & 0x25 == 0x25, f::TECH);
        if me.throwable & 0x107 != 0 && op.motion_flags & 0x40 == 0 {
            set(!attacking || op.hit_end < op.frame && v.no_throw < 8 && me.advantage < -7, f::NEAR_THROW);
        }
        set(op.motion != op.last_motion, f::GUARD_OK);
        if attacking {
            let late = op.state & 0xc000 != 0 || op.hit_end + 1 < op.frame;
            set(true, if late { f::OPP_LATE } else { f::OPP_ATTACK });
        }
        set(op.special & 0x100 != 0, f::OPP_CHARGE);
        let throws = op.state & 0x10_0000 != 0;
        set(throws, 0x4_0000);
        set(throws && op.frame < 0xb && me.state & 0x20_0000 != 0, f::THROWN);
        set(op.body & 8 != 0, f::OPP_AIR);
        set(op.state & 0xc00 != 0, f::OPP_DOWN);
        set(op.state & 0x20 != 0, 0x40_0000);
        set(op.back, f::OPP_BACK);
        set(me.back, f::BACK);
        set(op.state & 0x8000 != 0, f::OPP_HIT);
        let grabs = op.throw & 0x4000_0000 != 0 && op.motion_flags & 0x10_4000 == 0;
        set(grabs && !(op.hit_start - 2 < op.frame && op.hit_end - 2 < op.frame), f::OPP_THROW);
        set(me.state & 1 != 0 && me.frame < me.recovery_end - 5, f::BUSY);
        if op.motion != op.last_motion {
            s &= !0x200;
        }
        self.flags = s;
    }

    /// `enm_param_set` 0x2e4590
    fn set_rates(&mut self, v: &Seen, rank: usize, p: &RankParameters) {
        self.rates = p.rates;
        if self.chapter >= 2 {
            self.mood_timer += 1;
            if self.has(f::DOWN | f::OPP_DOWN) || self.mood_timer % 180 == 0 {
                self.mood = self.rand() % 3;
            }
            if self.mood == 0 {
                self.rates[ATTACK] = self.book.sub[self.level];
                self.wait_attack = 0;
            }
        }
        if !self.has(f::BUSY) && self.play == Play::None {
            self.play = Play::Idle;
        }
        let charge = self.has(f::OPP_CHARGE) && self.chapter >= 2;
        let behind = v.me.hp < v.op.hp && v.op.hp >= 0x65;
        let mut attack = i32::from(self.rates[ATTACK]);
        attack += if charge { 0x30 } else { 0 };
        attack += if self.has(f::OPP_LATE) { 0x20 } else { 0 };
        attack += if self.has(0x80_0090) { 0x10 } else { 0 };
        if self.combo {
            attack = 0xff;
        }
        let more = if behind { 0x20 } else { 0 };
        self.rates[ATTACK] = (attack + more).min(0xff) as u8;
        self.rates[THROW] = (i32::from(self.rates[THROW]) + more).min(0xff) as u8;
        if charge {
            self.wait_attack = 0;
        }
        let combo = rank as i32 * (v.me.combo << 3);
        self.rates[GUARD] = (i32::from(self.rates[GUARD]) + combo + more).min(0xff) as u8;
    }

    /// `cpu_mode_reset_check` 0x2dc250
    fn reset(&mut self, v: &Seen) -> bool {
        let hit = v.op.result.is_some_and(|r| r & 0x23 != 0);
        if hit && v.me.dist > 2.1 || !hit && !self.has(f::THROWN) {
            return false;
        }
        (self.wait_attack, self.wait_throw, self.wait_guard) = (0, 0, 0);
        self.set(Mode::NoAct);
        self.stop();
        if hit {
            self.flags |= f::FREE;
        }
        hit
    }

    /// `cpu_no_act_check` 0x2e2e80: which mode, when the last one is over.
    fn decide(&mut self, v: &Seen, p: &RankParameters) {
        if self.reset(v) {
            return;
        }
        let (me, op) = (&v.me, &v.op);
        let busy = self.has(f::BUSY);
        macro_rules! free {
            () => {
                self.has(f::FREE)
            };
        }
        if free!() && self.has(f::TECH) && me.motion != 0x136 && self.rand() < u32::from(self.rates[TECH_ROLL]) {
            self.go(Mode::TechRoll);
        }
        if !busy {
            if free!() && self.has(f::BACK) {
                self.go(Mode::Turn);
            }
            if free!() && !self.has(0x80) && me.dist > 2.1 {
                self.go(Mode::Forward);
            }
        }
        if free!() && (6..0x1f).contains(&me.advantage) && me.frame >= me.recovery_end - 5 {
            self.go(Mode::AvoidThrow);
        }
        if free!() {
            self.reversal_check(v);
        }
        if !busy && free!() && me.state & 0x800 != 0 && !self.has(f::RISING) {
            self.go(Mode::Rise);
        }
        if free!() && self.chapter >= 2 {
            self.pattern_check(v);
        }
        if busy {
            if free!() && me.state & 0x800 != 0 && !self.has(f::RISING) {
                self.go(Mode::Rise);
            }
            self.escape_check(v);
            if free!() {
                self.guard_check(v, p);
            }
            if free!() && self.has(f::STAGGER) && self.rand() < u32::from(self.rates[STRUGGLE]) {
                self.go(Mode::Struggle);
            }
            return;
        }
        // (the first two opponents only watch for the first seconds)
        let watches = match self.chapter {
            0 => v.time >= 0x12d,
            1 => v.time_start - v.time < 0x12c,
            _ => false,
        };
        if watches && free!() && !matches!(op.kind, 8 | 9) {
            if op.attack_flags & 4 != 0 && op.special & 0x8000 != 0 {
                self.set(Mode::NoAct);
            } else if self.has(f::OPP_ATTACK) {
                self.go(Mode::Counter);
            }
        }
        if free!() && self.has(f::OPP_CHARGE) {
            if op.hit_start - 0xc >= op.frame {
                self.go(Mode::Attack);
            } else if op.frame < op.hit_start {
                self.go(Mode::Dodge);
            }
        }
        if free!() && self.chapter >= 5 && !(op.state & 0x4_0000 != 0 && op.hit_end < op.frame) && op.state & 0x4_0800 != 0 && op.motion_flags & 0x4000 == 0 {
            self.stop();
            self.go(Mode::OppDown);
        }
        if free!() {
            self.dodge_check(v, p);
        }
        if free!() {
            self.escape_check(v);
        }
        if free!() {
            self.guard_check(v, p);
        }
        if free!() {
            self.throw_check(v, p);
        }
        if free!() && op.state & 0x100_0000 != 0 {
            self.go(Mode::Stagger);
        }
        if free!() {
            self.attack_check(v, p);
        }
        if free!() {
            self.revise_check(v);
        }
    }

    /// `cpu_kaeshi_check` 0x2e2390
    fn reversal_check(&mut self, v: &Seen) {
        let op = &v.op;
        if self.has(0x4d) || !matches!(self.chara, 0 | 5 | 7 | 9 | 10 | 12) || !self.has(f::OPP_ATTACK) || op.reversal & 0x180 != 0 {
            return;
        }
        if self.rand() < u32::from(self.rates[ESCAPE] >> 2) && v.me.dist < 1.7 && op.frame < op.hit_start && op.hit_start - op.frame < 0xd && op.frame != 1 {
            self.go(Mode::Reversal);
        }
    }

    /// `cpu_hame_check` 0x2e2690: the player repeats an attack that lands.
    fn pattern_check(&mut self, v: &Seen) {
        if self.has(f::OPP_CHARGE) || self.repeated.iter().all(|r| r.0 != v.op.motion) {
            return;
        }
        let sub = self.book.sub[self.level];
        self.mood = 4;
        (self.rates[ATTACK], self.rates[DODGE], self.rates[GUARD]) = (sub, sub >> 1, sub);
        self.wait_guard = 0;
        self.go(Mode::Pattern);
    }

    /// `cpu_nagekaeshi_check` 0x2e2500
    fn escape_check(&mut self, v: &Seen) {
        let knows = self.has(f::THROWN) && self.chapter >= 3 && self.repeated_throws.contains(&v.op.motion);
        let tries = self.has(f::THROWN) || self.has(f::OPP_THROW) && self.chapter >= 4;
        if knows || tries && self.rand() < u32::from(self.rates[ESCAPE]) {
            self.go(Mode::Escape);
        }
    }

    /// `cpu_guard_check` 0x2e20b0
    fn guard_check(&mut self, v: &Seen, p: &RankParameters) {
        if !self.has(f::GUARD_OK) || !self.has(f::OPP_ATTACK) || self.has(f::OPP_CHARGE | f::OPP_THROW) || v.me.dist > 3.0 {
            return;
        }
        if self.rand() < u32::from(self.rates[GUARD]) {
            self.go(Mode::Guard);
        } else {
            self.flags &= !f::GUARD_OK;
            self.wait_guard = p.delays[2].into();
        }
    }

    /// `cpu_nage_check` 0x2e1e90
    fn throw_check(&mut self, v: &Seen, p: &RankParameters) {
        if self.wait_throw != 0 {
            self.wait_throw -= 1;
            return;
        }
        let barred = self.has(f::BACK | f::OPP_AIR) || v.no_throw != 0 || (v.me.state | v.op.state | v.op.motion_flags) & 0x4_0000 != 0;
        if barred || !self.has(f::NEAR_THROW) && v.timer & 1 != 0 || v.me.dist > 1.5 {
            return;
        }
        if self.rand() > u32::from(self.rates[THROW]) {
            self.wait_throw = i32::from(p.delays[1]) >> 2;
        } else if self.has(f::OPP_CHARGE) {
            self.go(Mode::Attack);
        } else {
            self.wait_throw = p.delays[1].into();
            self.go(Mode::Throw);
        }
    }

    /// `cpu_yoke_check` 0x2e21e0
    fn dodge_check(&mut self, v: &Seen, p: &RankParameters) {
        if v.me.dist > 2.6 {
            return;
        }
        let wait = self.rates[DODGE_WAIT];
        self.rates[DODGE_WAIT] = wait.wrapping_sub(1);
        if wait != 0 {
            return;
        }
        let attack = self.has(f::OPP_ATTACK);
        if !attack && (v.me.edge.iter().all(|&e| e > 2.0) || v.op.state & 0x4_0c00 == 0) {
            return;
        }
        if self.rand() < u32::from(self.rates[DODGE]) {
            if attack {
                self.rates[DODGE_WAIT] = p.rates[DODGE_WAIT];
            }
            self.go(Mode::Dodge);
        }
    }

    /// `cpu_attack_check` 0x2e1cc0
    fn attack_check(&mut self, v: &Seen, p: &RankParameters) {
        let op = &v.op;
        if self.wait_attack != 0 {
            self.wait_attack -= 1;
            return;
        }
        if op.state & 0x4_0800 != 0 || v.me.dist > 2.1 || v.me.state & 0x4_0000 != 0 {
            return;
        }
        if self.rand() >= u32::from(self.rates[ATTACK]) {
            self.wait_attack = i32::from(p.delays[0]) >> 2;
        } else if op.state & 0xc0 == 0 || op.hit_end < op.frame || op.motion_flags & 0x4000 == 0 {
            self.go(Mode::Attack);
        }
    }

    /// `cpu_revise_check` 0x2e1b20: turned aside from the other.
    fn revise_check(&mut self, v: &Seen) {
        let off = i32::from(v.me.facing.wrapping_sub(v.me.toward));
        if !self.has(0x200_0080) && v.me.state & 0x4_0000 == 0 && !(-0x1553..0x1554).contains(&off) && (-0x6aa3..0x6aa4).contains(&off) {
            self.go(Mode::Revise);
        }
    }

    fn act(&mut self, v: &Seen, p: &RankParameters) {
        match self.mode {
            Mode::NoAct => self.done(),
            Mode::Forward => self.forward(v),
            Mode::Attack => self.attack(v, p),
            Mode::Throw => self.throw(v, p),
            Mode::Guard => self.guard(v, p),
            Mode::Turn => self.turn(v),
            Mode::Dodge => self.dodge(v, p),
            Mode::Struggle => {
                self.done();
                self.cm(if v.timer & 1 != 0 { "CM_F" } else { "CM_G" });
            }
            Mode::Rise => self.rise(v),
            Mode::Stagger => self.stagger(v),
            Mode::Reversal => self.reversal(v),
            Mode::TechRoll => {
                if self.has(f::TECH) {
                    self.list(TECHS, (v.timer % 3) as usize);
                } else {
                    self.done();
                    self.stop();
                }
            }
            Mode::Escape => self.escape(v),
            Mode::Pattern => self.pattern(v, p),
            Mode::Revise => {
                self.cm("CM_G");
                self.done();
            }
            Mode::Counter => self.counter(v),
            Mode::OppDown => self.opponent_down(v),
            Mode::AvoidThrow => {
                if self.is_idle() {
                    self.done();
                    self.cm("CM_SAKE_NAGENUKE");
                }
            }
        }
    }

    fn end(&mut self) {
        self.stop();
        self.done();
    }

    /// `cpu_forward_mode` 0x2dd940
    fn forward(&mut self, v: &Seen) {
        if self.step != 0 {
            if v.me.dist <= 2.1 || self.is_idle() {
                self.end();
            }
            return;
        }
        self.cm(if self.chara == 0xb && v.me.special & 0x400 != 0 { "CM_G" } else { "CM_F_F" });
        self.step = 1;
    }

    /// The character's own attacks: the easier ones for the first five opponents.
    fn own(&self) -> Table {
        if self.chapter < 5 {
            Table::Low
        } else {
            Table::Normal
        }
    }

    /// `cpu_attack_mode` 0x2dd180
    fn attack(&mut self, v: &Seen, p: &RankParameters) {
        let (me, op) = (&v.me, &v.op);
        if self.step != 0 {
            if self.is_idle() && !self.has(f::BUSY) {
                self.combo = false;
                self.end();
            }
            return;
        }
        if self.has(f::BUSY) || !self.is_idle() {
            return;
        }
        let crouched = op.body & 0x10 != 0;
        let stance = |own| {
            if crouched {
                Table::Mid
            } else if me.body & 0x10 != 0 {
                Table::Crouch
            } else {
                own
            }
        };
        let mut t = stance(self.own());
        if self.has(f::OPP_ATTACK) && !self.has(f::OPP_HIT) {
            if !self.has(f::OPP_CHARGE) || me.dist > 1.8 {
                self.dodge(v, p);
                return;
            }
            t = stance(Table::Fast);
        }
        let ahead = op.recovery_end - op.frame - me.lock;
        if self.has(f::OPP_LATE) {
            t = if ahead >= 6 {
                stance(self.own())
            } else if v.timer & 1 == 0 || me.dist > 1.5 {
                Table::Fast
            } else if crouched {
                self.own()
            } else {
                Table::Throw
            };
        } else if self.has(f::OPP_BACK) && self.rand() < 0x20 {
            t = Table::Back;
        }
        self.pick(t);
        self.wait_attack = p.delays[0].into();
        let (low, high) = (self.book.juggle.0 + v.floor, self.book.juggle.1 + v.floor);
        if self.has(f::OPP_DOWN) && op.state & 0x1000 == 0 && (low..=high).contains(&op.height) {
            self.combo = true;
            self.wait_attack = 0;
            self.pick(Table::Combo);
        }
        if op.height > high {
            self.stop();
        }
        self.step += 1;
    }

    /// `cpu_nage_mode` 0x2dca40
    fn throw(&mut self, v: &Seen, p: &RankParameters) {
        let (me, op) = (&v.me, &v.op);
        if self.step != 0 {
            if self.has(f::OPP_BACK) && op.dist <= 1.5 {
                self.end();
                self.pick(Table::Back);
            } else if self.play != Play::Run {
                self.end();
            }
            return;
        }
        if op.state & 0xc000 == 0 && (op.frame < op.recovery_end - 5 || op.hit_end >= op.frame && op.motion_flags & 0x4000 != 0) {
            return;
        }
        let crouched = op.body & 0x10 != 0;
        self.pick(if op.back && crouched {
            Table::Back
        } else if !crouched {
            Table::Throw
        } else if me.advantage < -13 || v.no_throw < 0xd && !self.has(f::OPP_ATTACK) {
            Table::CrouchThrow
        } else {
            Table::Mid
        });
        self.step += 1;
        self.wait_throw = p.delays[1].into();
    }

    /// `cpu_guard_mode` 0x2dc400
    fn guard(&mut self, v: &Seen, p: &RankParameters) {
        let op = &v.op;
        if self.chapter >= 3 && self.has(f::OPP_CHARGE) {
            if op.hit_start - 0xc >= op.frame {
                self.go(Mode::Attack);
                return;
            }
            if op.frame < op.hit_start {
                self.go(Mode::Dodge);
                return;
            }
        }
        if self.has(f::OPP_THROW) || !self.has(f::OPP_ATTACK) || !self.has(f::GUARD_OK) {
            self.done();
            return;
        }
        if op.attack_flags & 4 != 0 && op.special & 0x8000 != 0 {
            self.done();
            if v.me.dist <= 1.5 {
                self.throw(v, p)
            } else {
                self.attack(v, p)
            }
            return;
        }
        if op.hit_end < op.frame {
            self.done();
        }
        let low = match op.kind {
            1 | 7 => (v.timer % 10 == 0) == (self.chapter < 4),
            3 | 5 | 6 | 0xc => !self.rand().is_multiple_of(7),
            _ => false,
        };
        self.cm(if low { "CM_DG7" } else { "CM_G7" });
    }

    /// `cpu_furimuki_mode` 0x2ddaf0
    fn turn(&mut self, v: &Seen) {
        let op = &v.op;
        if v.me.dist < 2.1 && (!self.has(f::OPP_ATTACK) || op.hit_end - op.frame >= 0x10) && self.rand() < u32::from(self.rates[ATTACK]) {
            self.pick(Table::Turn);
            (self.mode, self.step) = (Mode::Attack, 1);
        } else {
            self.cm("CM_F");
            self.done();
        }
    }

    /// The other's string goes on: guard it instead.
    fn guard_instead(&mut self, v: &Seen, p: &RankParameters) {
        self.flags |= f::GUARD_OK;
        self.go(Mode::Guard);
        self.guard(v, p);
    }

    /// `cpu_yoke_mode` 0x2de360
    fn dodge(&mut self, v: &Seen, p: &RankParameters) {
        let (me, op) = (&v.me, &v.op);
        if self.has(f::OPP_ATTACK) {
            if !self.is_idle() {
                return;
            }
            if homing(op) {
                self.guard_instead(v, p);
            } else if op.frame < op.hit_start && me.state & 0x400_0000 == 0 {
                self.done();
                if self.rand() < 0x30 {
                    self.dodge_side(v);
                }
            } else if v.timer & 1 != 0 {
                self.done();
            }
            return;
        }
        if op.state & 0x40 != 0 {
            return;
        }
        self.done();
        let left = me.screen_x < op.screen_x;
        // near an edge: along it, or away
        let up = match me.edge.map(|e| e <= 2.0) {
            [true, false, false] => left,
            [false, false, true] => !left,
            [false, true, false] => left == (me.edge[0] <= me.edge[2]),
            [true, true, false] => left,
            [false, true, true] => !left,
            [true, _, true] => {
                match v.timer & 3 {
                    0 => self.cm("CM_YOKE_U"),
                    2 => self.cm("CM_F_F_LITTLE"),
                    3 => self.cm("CM_UFKG"),
                    _ => {}
                }
                return;
            }
            [false, false, false] => {
                if v.timer % 5 == 2 {
                    self.cm("CM_B_B");
                    return;
                }
                !left
            }
        };
        self.cm(if up { "CM_YOKE_U" } else { "CM_YOKE_D" });
    }

    /// `yoke_l_r_sub` 0x2dddb0: away from the side the attack comes from.
    fn dodge_side(&mut self, v: &Seen) {
        let (me, op) = (&v.me, &v.op);
        let agree = (me.screen_x < op.screen_x) == (op.stance & 0x10 != 0);
        let up = match op.attack & 0x300 {
            0x100 | 0x300 => !agree,
            0x200 => agree,
            _ => {
                if self.rand() % 11 < 6 {
                    self.cm(if v.timer & 1 != 0 { "CM_YOKE_U" } else { "CM_YOKE_D" });
                } else {
                    self.dodge_random(v, v.timer & 1 != 0);
                }
                return;
            }
        };
        match (v.timer % 3, up) {
            (0, _) => self.dodge_random(v, up),
            (1, true) => self.cm("CM_YOKE_U"),
            (1, false) => self.cm("CM_YOKE_D"),
            (_, true) => self.cm("CM_YOKE_U_PG"),
            (_, false) => self.cm("CM_YOKE_D_PG"),
        }
    }

    /// `yoke_random_select` 0x2e15e0
    fn dodge_random(&mut self, v: &Seen, up: bool) {
        self.cm(match (up, v.timer & 1 != 0) {
            (false, true) => "CM_D_PKG",
            (false, false) => "CM_D_WAIT_PKG",
            (true, true) => "CM_U_PKG",
            (true, false) => "CM_U_WAIT_PKG",
        });
    }

    /// `cpu_rise_mode` 0x2df2c0
    fn rise(&mut self, v: &Seen) {
        let me = &v.me;
        if me.phase != 9 && !self.has(f::DOWN) {
            self.rise = 0;
            self.done();
            return;
        }
        if matches!(self.rise, 2 | 3) && self.has(f::OPP_ATTACK) && self.is_idle() {
            if self.rise == 2 {
                let k = self.rand() & 7;
                self.rise = 3;
                self.list(RISE, k as usize);
            } else {
                self.cm(if v.timer & 1 != 0 { "CM_G7" } else { "CM_DG7" });
            }
        }
        if me.lock > 0 {
            if self.rise == 0 && me.state & 0x1000 != 0 {
                let k = self.rand() & 3;
                self.list(RISE, k as usize);
                self.rise = 1;
            } else if self.is_idle() {
                self.cm("CM_N_G");
            }
        } else if self.is_idle() && self.rise == 1 {
            let k = if me.dist < 2.1 { self.rand() as i32 & 7 } else { v.timer & 3 };
            self.rise = 2;
            self.list(RISE, k as usize);
        }
    }

    /// `cpu_yoroke_mode` 0x2df790
    fn stagger(&mut self, v: &Seen) {
        if self.step != 0 {
            if self.is_idle() {
                self.end();
            }
            return;
        }
        self.wait_attack = 0;
        if !self.is_idle() {
            return;
        }
        self.step = 1;
        if v.me.dist <= 1.8 {
            self.pick(Table::Stagger);
        } else {
            self.cm(if v.timer & 1 != 0 { "CM_F_F_LITTLE" } else { "CM_DF_DF" });
        }
    }

    /// `cpu_kaeshi_mode` 0x2dfaf0: the reversal for the attack's class.
    fn reversal(&mut self, v: &Seen) {
        let (k, op) = (v.op.reversal, &v.op);
        let is = |mask: u32| k & mask != 0;
        self.done();
        if !self.is_idle() {
            return;
        }
        let name = match self.chara {
            0 | 10 => {
                if is(0x5_0005) {
                    if !is(0x5_0000) || op.hit_start - op.frame < 0xd || v.timer & 1 == 0 || op.frame == 1 {
                        "CM_BPK"
                    } else if self.chara == 0 {
                        "CM_BPKG_FP"
                    } else {
                        "CM_BPKG"
                    }
                } else if is(0x2) {
                    if self.chara != 0 {
                        return;
                    }
                    "CM_BPKG_FP"
                } else if is(0x10) {
                    "CM_DPK"
                } else if is(0x68_0268) {
                    "CM_DBPK"
                } else {
                    return;
                }
            }
            5 if is(0x5_0005) => "CM_FPK",
            5 if is(0x68_0068) => "CM_DFPK",
            12 if is(0x5_0005) => "CM_BPK",
            9 if is(0x4_0004) => {
                if v.me.body & 0x10 != 0 {
                    "CM_DG7"
                } else {
                    "CM_BPK"
                }
            }
            9 if is(0x8_0008) => "CM_DBPK",
            7 if is(0x1_0001) => "CM_BPK",
            _ => return,
        };
        self.cm(name);
    }

    /// `cpu_nagekaeshi_mode` 0x2e0380
    fn escape(&mut self, v: &Seen) {
        let op = &v.op;
        if !self.is_idle() {
            return;
        }
        if self.has(f::OPP_THROW) {
            self.done();
            if matches!(op.chara, 1 | 7 | 9 | 12) {
                self.cm("CM_DP");
            }
            return;
        }
        if op.throw & 0x1000_0000 != 0 {
            self.list(LOW_ESCAPES, (v.timer % 10) as usize);
        } else {
            self.list(ESCAPES, (v.timer % 12) as usize);
        }
        if op.frame >= 0xb {
            self.done();
            self.stop();
        }
    }

    /// `cpu_hame_mode` 0x2e0b80: against an attack the player repeats.
    fn pattern(&mut self, v: &Seen, p: &RankParameters) {
        let (me, op) = (&v.me, &v.op);
        let left = if op.frame == 1 { 0 } else { op.hit_start - op.frame };
        self.done();
        if self.has(f::BUSY) || !self.is_idle() {
            return;
        }
        let active = op.hit_end >= op.frame;
        if self.has(f::OPP_CHARGE) && me.dist <= 1.8 || left >= 0x12 || op.state & 0xc0 != 0 || me.advantage < -9 {
            self.step = 1;
            if op.state & 0xc0 != 0 && active {
                if v.timer & 1 != 0 {
                    self.cm("CM_G10")
                } else {
                    self.dodge_side(v)
                }
                return;
            }
            let open = !self.has(f::OPP_ATTACK) && op.state & 0x40 == 0;
            self.pick(if op.body & 0x10 != 0 && open {
                Table::CrouchThrow
            } else if v.no_throw < 0xd && open {
                Table::Crouch
            } else {
                Table::Fast
            });
            return;
        }
        if !active {
            return;
        }
        self.step = 1;
        let k = self.rand() % 13;
        match k {
            0 | 1 if me.state & 0x400_0000 != 0 => self.cm("CM_DP"),
            0 | 1 if !homing(op) => self.dodge_side(v),
            5..=7 if matches!(op.kind, 1 | 7) || op.hit_start - op.frame >= 0xe => self.cm("CM_DP"),
            8 | 9 if !homing(op) => self.dodge_random(v, k == 9),
            _ => self.guard_instead(v, p),
        }
    }

    /// `cpu_mot_counter` 0x2dbaf0
    fn counter(&mut self, v: &Seen) {
        let op = &v.op;
        if v.me.state & 0x40 != 0 {
            return;
        }
        self.end();
        if v.me.dist <= 1.8 && op.motion_flags & 0x4000 != 0 && op.frame < op.hit_start && op.hit_start - 4 < op.frame && !self.has(f::BUSY) {
            self.cm("CM_P");
        }
    }

    /// `cpu_emy_down_mode` 0x2e0620
    fn opponent_down(&mut self, v: &Seen) {
        let op = &v.op;
        if !self.is_idle() {
            return;
        }
        if matches!(self.chara, 4 | 9 | 10 | 14) && op.lock >= 0x14 {
            self.cm(if self.chara != 10 && v.timer & 1 != 0 { "CM_N_DPG" } else { "CM_N_DFPG" });
        } else {
            let k = self.rand() % 5;
            self.cm(["CM_DB_DB", "CM_B_B", "CM_DF_DF"][k.min(2) as usize]);
        }
        if op.state & 0x800 == 0 {
            self.step = 1;
        }
        if self.step == 1 && (op.state & 0x4_0000 == 0 || op.frame >= op.hit_end) || op.motion_flags & 0x4000 != 0 {
            self.end();
        }
    }

    /// `cpu_csw_control` 0x2e40e0: the sequence's pad.
    fn advance(&mut self) {
        match self.play {
            Play::None | Play::Idle => return self.stop(),
            Play::Start => self.play = Play::Run,
            Play::Run if self.left != 0 => {
                self.left -= 1;
                return;
            }
            Play::Run => self.at += 1,
        }
        match self.book.seqs.get(self.seq).and_then(|s| s.get(self.at)) {
            Some(&(pad, frames)) if self.at < 0x1a && frames != 0 => (self.pad, self.left) = (pad, frames - 1),
            _ => self.stop(),
        }
    }
}

/// The attack cannot be side-stepped.
fn homing(op: &Body) -> bool {
    op.attack_flags & 8 != 0 || op.throw & 0x20 != 0
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::BTreeMap;

    thread_local!(pub static STARTED: std::cell::RefCell<BTreeMap<String, u32>> = const { std::cell::RefCell::new(BTreeMap::new()) });

    /// The place of the recorded values: the CPU's own (Cpu+4, 0xc, 0x10, 0x14, 0x18, 0x2e, 0x30, 0x32, 0x12c, 0x130,
    /// 0x134, 0x138, the rank, the eight rates), its rings, the globals, both fighters.
    const RINGS: usize = 21;
    const GLOBALS: usize = RINGS + 72;
    const ME: usize = GLOBALS + 16;
    const OP: usize = ME + 33;

    fn body(r: &[u32]) -> Body {
        let (low, high) = (|v: u32| i32::from(v as i16), |v: u32| i32::from((v >> 16) as i16));
        Body {
            chara: (r[0] >> 8 & 0xff) as i32,
            motion: r[1] as u16,
            frame: high(r[1]),
            facing: high(r[2]) as i16,
            hp: low(r[3]),
            lock: high(r[3]),
            body: r[4],
            state: r[5],
            special: r[6],
            throw: r[7],
            attack_flags: r[8] & 0xff,
            phase: i32::from((r[9] >> 24) as i8),
            height: f32::from_bits(r[10]),
            screen_x: f32::from_bits(r[11]),
            tech: r[12] & 0xff,
            edge: [13, 14, 15].map(|i| f32::from_bits(r[i])),
            advantage: high(r[16]),
            back: r[17] & 1 != 0,
            throwable: r[18],
            toward: low(r[19]) as i16,
            dist: f32::from_bits(r[20]),
            combo: high(r[21]),
            kind: i32::from(r[22] as i8),
            hit_start: low(r[23]),
            hit_end: high(r[23]),
            recovery_end: low(r[24]),
            stance: r[25] >> 16,
            motion_flags: r[26],
            attack: r[27],
            reversal: r[28],
            result: (r[29] != 0).then(|| i32::from(r[30] as i8)),
            last_motion: r[31] as u16,
        }
    }

    fn load(cpu: &mut Cpu, r: &[u32], seqs: &HashMap<u32, usize>) {
        let modes = [
            Mode::NoAct,
            Mode::Forward,
            Mode::Attack,
            Mode::Throw,
            Mode::Guard,
            Mode::Turn,
            Mode::Dodge,
            Mode::Struggle,
            Mode::Rise,
            Mode::Stagger,
            Mode::Reversal,
            Mode::TechRoll,
            Mode::Escape,
            Mode::Pattern,
            Mode::Revise,
            Mode::Counter,
            Mode::OppDown,
            Mode::AvoidThrow,
        ];
        cpu.flags = r[0];
        cpu.mode = modes[r[1] as usize];
        cpu.mood = r[2];
        cpu.play = if r[3] >> 31 != 0 {
            Play::Idle
        } else if r[3] & 0x2000_0000 != 0 {
            Play::Run
        } else {
            Play::None
        };
        cpu.seq = seqs.get(&r[4]).copied().unwrap_or(usize::MAX);
        let wait = |v: u32| i32::from(v as i16);
        (cpu.wait_attack, cpu.wait_throw, cpu.wait_guard) = (wait(r[5]), wait(r[6]), wait(r[7]));
        (cpu.step, cpu.pad, cpu.at, cpu.left) = (r[8], r[9], r[10] as usize, r[11]);
        cpu.rank = r[12] as usize;
        for i in 0..8 {
            cpu.rates[i] = r[13 + i] as u8;
        }
        let ring = |i: usize| (r[RINGS + 2 * i] as u16, f32::from_bits(r[RINGS + 2 * i + 1]));
        cpu.attacks = std::array::from_fn(ring);
        cpu.repeated = std::array::from_fn(|i| ring(16 + i));
        cpu.throws = std::array::from_fn(|i| r[RINGS + 48 + i] as u16);
        cpu.repeated_throws = std::array::from_fn(|i| r[RINGS + 64 + i] as u16);
        let g = &r[GLOBALS..];
        cpu.seed = g[0];
        cpu.combo = g[6] != 0;
        cpu.rise = g[7] as u8;
        (cpu.mood_timer, cpu.mode_timer) = (g[8] as i32, g[9]);
        (cpu.chapter, cpu.level, cpu.idle) = ((g[10] as u8).into(), (g[14] & 0xff) as usize, g[12]);
    }

    #[test]
    fn ranks_are_the_measured_ones() {
        let reference: Value = serde_json::from_str(include_str!("../../tests/vf4/evo_ps2_cpu_ranks.json")).unwrap();
        let mut ai = serde_json::json!({"objects": {
            "cpu_chara_nrm_tbl": {"words": ["cpu_x_tbl"]},
            "cpu_x_tbl": {"words": ["CM_P_K", "CM_no_act"]},
            "CM_P_K": {"steps": [[2, 1], [4, 1]]}
        }});
        let old = Cpu::new(&ai, 0, 1).unwrap();
        ai["rank_parameters"] = reference["rows"].clone();
        let mut cpu = Cpu::new(&ai, 0, 1).unwrap();
        // (a pack without the table plays every rank as training's 30)
        assert_eq!(cpu.book.ranks[30], old.book.ranks[30]);
        assert!(cpu.set_rank(30, 0, 4).is_ok());
        assert!(cpu.set_rank(31, 0, 2).is_err());
        assert!(cpu.set_rank(0, 0, 5).is_err());
    }

    /// Whole fights of the original (its own code run from saved Arcade fights, the player pressing at random):
    /// given what it saw each frame, every decision, timer, random number and pad is the same.
    #[test]
    fn decides_as_the_original() {
        let Some(root) = std::env::var_os("OK_VF4_ASSETS") else { return };
        let ai: Value = serde_json::from_slice(&std::fs::read(std::path::Path::new(&root).join("gameplay/cpu_ai.json")).unwrap()).unwrap();
        let text = include_str!("../../tests/vf4/evo_cpu.txt");
        let (mut frames, mut wrong, mut modes) = (0, 0, std::collections::BTreeMap::new());
        for fight in text.split("fight ").skip(1) {
            let (name, lines) = fight.split_once('\n').unwrap();
            let mut now = vec![0u32; OP + 33];
            let mut rows = Vec::new();
            let mut cpu: Option<Cpu> = None;
            let mut seqs = HashMap::new();
            for line in lines.lines() {
                for v in line.split(' ').filter(|v| !v.is_empty()) {
                    let (i, v) = v.split_once('=').unwrap();
                    now[usize::from_str_radix(i, 16).unwrap()] = u32::from_str_radix(v, 16).unwrap();
                }
                rows.push(now.clone());
            }
            for (n, now) in rows.iter().enumerate() {
                let (me, op) = (body(&now[ME..]), body(&now[OP..]));
                if cpu.is_none() {
                    let c = Cpu::new(&ai, me.chara as usize, 0).unwrap();
                    seqs = c.book.named.iter().map(|(n, &i)| (ai["objects"][n]["va"].as_u64().unwrap() as u32, i)).collect();
                }
                let mut want = cpu.clone().unwrap_or_else(|| Cpu::new(&ai, me.chara as usize, 0).unwrap());
                load(&mut want, now, &seqs);
                let g = &now[GLOBALS..];
                let have = cpu.get_or_insert_with(|| want.clone());
                // (other code draws from the same generator between two frames)
                let seed = have.seed;
                have.seed = want.seed;
                let show = |c: &Cpu| {
                    format!(
                        "flags {:x} {:?} step {} mood {} {:?} seq {:?} at {} left {} pad {:x} waits {} {} {} rates {:?} rise {} combo {} timers {} {} idle {} rep {:?} {:?}",
                        c.flags,
                        c.mode,
                        c.step,
                        c.mood,
                        c.play,
                        if c.play == Play::Run { c.seq } else { 0 },
                        c.at,
                        c.left,
                        c.pad,
                        c.wait_attack,
                        c.wait_throw,
                        c.wait_guard,
                        c.rates,
                        c.rise,
                        c.combo,
                        c.mood_timer,
                        c.mode_timer,
                        c.idle,
                        c.repeated,
                        c.repeated_throws
                    )
                };
                let (a, b) = (show(have), show(&want));
                if a != b {
                    wrong += 1;
                    if wrong < 8 {
                        println!("{name} {n}: seed {seed:x}/{:x}\n  have {a}\n  want {b}\n  {me:?}\n  {op:?}", want.seed);
                    }
                    *have = want.clone();
                }
                // (the rank by the course and the difficulty, `rank_diff_tbl`; 30 for a player who does nothing)
                have.rank = rows.get(n + 1).map_or(30, |r| r[12] as usize);
                *modes.entry(format!("{:?}", want.mode)).or_insert(0) += 1;
                frames += 1;
                let op_plays = rows.get(n + 1).is_some_and(|r| r[GLOBALS + 12] == 0);
                have.pad(&Seen {
                    me,
                    op,
                    timer: g[2] as i32,
                    time: g[3] as i32,
                    time_start: g[4] as i32,
                    no_throw: i32::from(g[1] as i16),
                    floor: f32::from_bits(g[15]),
                    op_plays,
                    fighting: me.hp > 0 && op.hp > 0 && g[3] as i32 > 0 && g[5] & 0x40 == 0,
                });
            }
        }
        println!("{frames} frames, {wrong} differ, {modes:?} {:?}", STARTED.take());
        assert_eq!(wrong, 0);
    }
}
