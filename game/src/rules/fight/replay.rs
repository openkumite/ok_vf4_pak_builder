//! The original's fights played again with their pads: where ours goes another way (a tool: `VF4_REPLAY` lists files).
#![allow(clippy::unwrap_used)]

use super::*;

const CODES: [&str; 16] = ["AKI", "SAR", "LAU", "SHN", "JEF", "PAI", "JAK", "KAG", "LIO", "WOL", "AOI", "BOZ", "BLK", "DUR", "JDK", "MUE"];

#[derive(Clone, Debug)]
struct Row {
    pad: u32,
    chara: usize,
    motion: u32,
    frame: i32,
    hp: i32,
    lock: i32,
    yaw: f32,
    hips: Vec3,
    state: u32,
    stance: bool,
    wall_wait: i32,
}

fn row(t: &str) -> Row {
    let w: Vec<&str> = t.split_whitespace().collect();
    let n = |k: usize| w[k].parse::<i32>().unwrap();
    let g = |k: usize| w[k].parse::<f32>().unwrap();
    Row {
        pad: n(0) as u32,
        chara: n(1) as usize,
        motion: n(2) as u32,
        frame: n(3),
        hp: n(4),
        lock: n(5),
        yaw: -(n(6) as f32) / 65536.0 * TAU,
        hips: Vec3::new(g(7), g(8), g(9)),
        state: u32::from_str_radix(w[11], 16).unwrap(),
        stance: n(13) & 8 != 0,
        wall_wait: n(14),
    }
}

fn pads(p: u32) -> Buttons {
    let b = |bit| p & bit != 0;
    Buttons { g: b(1), p: b(2), k: b(4), right: b(0x10), left: b(0x20), down: b(0x40), up: b(0x80) }
}

/// The walks: basic rows 3 and 4 of a stance.
fn walks(s: &Setup, i: usize, motion: u32) -> bool {
    s.name_of(i, motion).is_some_and(|n| n.ends_with("_WALKF") || n.ends_with("_WALKB"))
}

#[test]
#[ignore = "a tool: needs recorded fights"]
fn replay() {
    let root = std::env::var_os("OK_VF4_ASSETS").unwrap();
    let stages: serde_json::Value = serde_json::from_slice(&std::fs::read(std::path::Path::new(&root).join("gameplay/stages.json")).unwrap()).unwrap();
    for file in std::env::var("VF4_REPLAY").unwrap().split(',') {
        let text = std::fs::read_to_string(file).unwrap();
        let rows: Vec<(usize, u32, usize, [Row; 2])> = text
            .lines()
            .map(|l| {
                let p: Vec<&str> = l.split('|').collect();
                let h: Vec<&str> = p[0].split_whitespace().collect();
                (h[0].parse().unwrap(), u32::from_str_radix(h[1], 16).unwrap(), h[2].parse().unwrap(), [row(p[1]), row(p[2])])
            })
            .collect();
        let r0 = &rows[0];
        let code = stages["stages"][r0.2]["code"].as_str().unwrap();
        let s = vf4::setup(std::path::Path::new(&root), [CODES[r0.3[0].chara], CODES[r0.3[1].chara]], code).unwrap();
        let mut fight = Fight::new(&s);
        let mut live: Option<usize> = None;
        let mut held_off: Option<String> = None;
        let mut trail: Vec<String> = Vec::new();
        let name = |i: usize, id: u32| s.name_of(i, id).unwrap_or("?").to_string();
        let (mut frames, mut same, mut segments, mut bad) = (0, 0, 0, 0);
        for (at, (t, status, _, r)) in rows.iter().enumerate() {
            fight.step(&s, [pads(r[0].pad), pads(r[1].pad)]);
            let quiet = at >= 3 && rows[at - 3..=at].iter().all(|q| q.1 & 0x7f == 5 && [0, 1].iter().all(|&i| q.3[i].pad & 7 == r[i].pad & 7));
            let free = quiet && r.iter().enumerate().all(|(i, r)| r.lock == 0 && (r.state & 0x5010 == 0x1010 || walks(&s, i, r.motion)));
            if status & 0x7f != 5 {
                live = None;
            } else if live.is_none() && free {
                let vms = [0, 1].map(|i| fight.f[i].vm.clone());
                fight = Fight::new(&s);
                fight.place(&s, 2.0);
                for (i, mut vm) in vms.into_iter().enumerate() {
                    if let Some(n) = s.name_of(i, r[i].motion).map(str::to_string) {
                        let st = if walks(&s, i, r[i].motion) { State::Walk } else { State::Stand };
                        fight.play(&s, i, &n, true, End::None, Some(st));
                    }
                    let f = &mut fight.f[i];
                    vm.forget();
                    f.vm = vm;
                    f.mot.f = r[i].frame as f32;
                    f.mot.blend = None;
                    f.pos = Vec3::new(r[i].hips.x, s.stage.floor_y, r[i].hips.z);
                    f.yaw = r[i].yaw;
                    f.hp = if r0.2 == 7 { 201 } else { r[i].hp };
                    f.stance = r[i].stance;
                    f.wall_wait = r[i].wall_wait;
                }
                fight.dir = (fight.f[1].pos - fight.f[0].pos).normalize_or(Vec3::X);
                fight.dist = (fight.f[1].pos - fight.f[0].pos).length();
                live = Some(*t);
                held_off = None;
                segments += 1;
                continue;
            }
            let Some(from) = live else { continue };
            frames += 1;
            let one = |i: usize| {
                let (f, r) = (&fight.f[i], &r[i]);
                format!(
                    "{:x} {}@{} l{} {:.3},{:.3},{:.3} y{:.3} | {}@{} l{} {:.3},{:.3},{:.3} y{:.3}",
                    r.pad,
                    name(i, r.motion),
                    r.frame,
                    r.lock,
                    r.hips.x,
                    r.hips.y,
                    r.hips.z,
                    r.yaw,
                    f.mot.name,
                    f.mot.f,
                    f.stun,
                    f.pos.x,
                    s.hips(i, f).y,
                    f.pos.z,
                    f.yaw
                )
            };
            trail.push(format!("      {t} {}\n          {}", one(0), one(1)));
            let mut diff = Vec::new();
            for i in 0..2 {
                let f = &fight.f[i];
                let id = s.info(i, &f.mot.name).map_or(0, |m| m.id);
                let idle = r[i].state & 0x1010 == 0x1010 && f.state.free();
                if !idle && (id != r[i].motion || (f.mot.f as i32 - r[i].frame).abs() > 1) {
                    diff.push(format!("{i}: motion {}@{} ours {}@{} {:?}", name(i, r[i].motion), r[i].frame, f.mot.name, f.mot.f, f.state));
                }
                if f.hp != r[i].hp && r0.2 != 7 {
                    diff.push(format!("{i}: hp {} ours {}", r[i].hp, f.hp));
                }
                if r[i].lock > 1 && (f.stun - r[i].lock).abs() > 1 {
                    diff.push(format!("{i}: lock {} ours {}", r[i].lock, f.stun));
                }
                if f.stance != r[i].stance && f.mot.f as i32 == r[i].frame {
                    diff.push(format!("{i}: stance {} ours {}", r[i].stance, f.stance));
                }
                let d = Vec3::new(f.pos.x - r[i].hips.x, 0.0, f.pos.z - r[i].hips.z).length();
                if d > 0.12 {
                    diff.push(format!("{i}: place {:.2} {:.2} ours {:.2} {:.2}", r[i].hips.x, r[i].hips.z, f.pos.x, f.pos.z));
                }
                let turn = wrap(f.yaw - r[i].yaw).abs();
                if turn > 0.2 {
                    diff.push(format!("{i}: yaw {:.2} ours {:.2}", r[i].yaw, f.yaw));
                }
            }
            if std::env::var_os("SPH").is_some() {
                for (i, f) in fight.f.iter().enumerate() {
                    println!("SPH {t} {i} {} {} {:?}", f.mot.name, f.mot.f, (0..26).map(|k| (f.cur[k].x - f.pos.x, f.cur[k].y, f.cur[k].z - f.pos.z, f.r[k])).collect::<Vec<_>>());
                }
            }
            // each frame from the original's place: what is left is the rules' own, and each motion's own error
            if std::env::var_os("SNAP").is_some() && diff.is_empty() {
                for (i, r) in r.iter().enumerate() {
                    let f = &mut fight.f[i];
                    let id = s.info(i, &f.mot.name).map_or(0, |m| m.id);
                    if id != r.motion || f.mot.f as i32 != r.frame {
                        continue;
                    }
                    let d = Vec3::new(r.hips.x - f.pos.x, 0.0, r.hips.z - f.pos.z);
                    println!(
                        "ERR {} {t} {i} {} {} {:.4} {:.4} {:?} {:.4} {:.4} b{:?}",
                        file.rsplit('/').next().unwrap(),
                        f.mot.name,
                        f.mot.f,
                        d.length(),
                        wrap(r.yaw - f.yaw),
                        f.state,
                        d.x,
                        d.z,
                        f.mot.blend.as_ref().map(|b| b.w)
                    );
                    f.pos += d;
                    f.yaw += wrap(r.yaw - f.yaw);
                    for c in &mut f.cur {
                        *c += d;
                    }
                }
                fight.dist = (fight.f[1].pos - fight.f[0].pos).length();
            }
            // (a reaction starts one frame earlier in ours: its frame 0 is the hit's)
            if diff.is_empty() || fight.f.iter().any(|f| f.mot.f == 0.0) && held_off.is_some() {
                same += usize::from(diff.is_empty());
                if diff.is_empty() {
                    held_off = None;
                }
                continue;
            }
            // (a hit shows one frame earlier in ours)
            let Some(first) = held_off.take() else {
                held_off = Some(diff.join("; "));
                continue;
            };
            live = None;
            if t - from < 12 {
                continue;
            }
            bad += 1;
            let hist = |i: usize| {
                let mut v: Vec<String> = Vec::new();
                for q in rows[at.saturating_sub(40)..=at].iter() {
                    let e = &q.3[i];
                    if v.is_empty() || e.frame <= 1 {
                        v.push(format!("{}:{}", q.0, name(i, e.motion)));
                    }
                }
                v.join(" ")
            };
            let held = |i: usize| rows[at.saturating_sub(16)..=at].iter().map(|q| format!("{:x}", q.3[i].pad)).collect::<Vec<_>>().join(",");
            println!("DIFF {} {t} (from {from}, {} vs {}) {}\n    after {first}", file.rsplit('/').next().unwrap(), CODES[r[0].chara], CODES[r[1].chara], diff.join("; "));
            for i in 0..2 {
                println!("    {i} {} | pads {} | dist {:.2}", hist(i), held(i), (r[0].hips - r[1].hips).length());
            }
            for line in &trail[trail.len().saturating_sub(std::env::var("TRAIL").map_or(26, |v| v.parse().unwrap()))..] {
                println!("    {line}");
            }
            println!("    ours {:?} {:?} yaw {:.2} {:.2} | PS2 {:?} {:?} yaw {:.2} {:.2}", fight.f[0].pos, fight.f[1].pos, fight.f[0].yaw, fight.f[1].yaw, r[0].hips, r[1].hips, r[0].yaw, r[1].yaw);
        }
        println!("SUM {file}: {same} of {frames} frames, {bad} of {segments} pieces go another way");
    }
}
