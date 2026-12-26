//! The flight and the entrances before a fight, from the pack (`OK_VF4_ASSETS`: unset, skipped).
#![allow(clippy::unwrap_used, clippy::panic)]

use vf4_pak::rules as vf4;
use vf4_pak::rules::fight::{Buttons, Fight, Phase, Setup, START_GAP};

const NONE: [Buttons; 2] = [Buttons { left: false, right: false, up: false, down: false, g: false, p: false, k: false }; 2];

fn setup(dirs: [&str; 2]) -> Option<Setup> {
    let root = std::env::var_os("OK_VF4_ASSETS")?;
    Some(vf4::setup(std::path::Path::new(&root), dirs, "ARE").unwrap())
}

/// Frames until the first round's announcement.
fn play(f: &mut Fight, s: &Setup) -> usize {
    let mut frames = 0;
    while f.entrance.is_some() {
        f.step(s, NONE);
        frames += 1;
    }
    frames
}

#[test]
fn a_fight_begins_with_the_flight_and_both_entrances() {
    let Some(s) = setup(["AKI", "LAU"]) else { return };
    let mut f = Fight::new(&s);
    f.enter(&s, [true; 2], 7);
    let flown = s.stage.flights.iter().any(|&n| s.cameras.has_flight(n));
    let mut seen = Vec::new();
    let mut frames = 0;
    while let Some(e) = &f.entrance {
        let shot = match (e.flight(), e.entering()) {
            (Some((n, t)), None) => s.cameras.flight(n, t),
            (None, Some((i, pick))) => {
                if seen.last() != Some(&i) {
                    seen.push(i);
                }
                assert!(f.f[i].mot.name.contains("_TOJYO_"), "{}", f.f[i].mot.name);
                s.cameras.intro(s.fighters[i].char_id, pick, f.f[i].mot.f, s.model_transform(i, &f.f[i]), f.f[i].mot.mirror, &s.stage)
            }
            other => panic!("{other:?}"),
        };
        let (eye, target, _, fov) = shot.unwrap();
        assert!(eye.is_finite() && target.is_finite() && (1.0..170.0).contains(&fov) && (eye - target).length() > 0.1);
        assert_eq!((f.phase, f.pt), (Phase::Ready, 0));
        f.step(&s, NONE);
        frames += 1;
        assert!(frames < 2000);
    }
    assert_eq!(seen, [0, 1]);
    // the flight's 240 frames and its white, then two entrances of about three seconds
    assert!((300..700).contains(&(frames - if flown { 256 } else { 0 })), "{frames}");
    assert_eq!((f.phase, f.pt, f.round), (Phase::Ready, 0, 1));
    assert!((f.f[0].pos.x + START_GAP / 2.0).abs() < 1e-5 && (f.f[1].pos.x - START_GAP / 2.0).abs() < 1e-5);
    assert!(f.f.iter().all(|f| !f.stance && !f.mot.name.contains("_TOJYO_")));
}

#[test]
fn start_skips_the_flight_and_the_entrances() {
    let Some(s) = setup(["AKI", "LAU"]) else { return };
    let mut f = Fight::new(&s);
    f.enter(&s, [true; 2], 7);
    f.step(&s, NONE);
    let flying = f.entrance.as_ref().unwrap().flight().is_some();
    f.entrance.as_mut().unwrap().skip();
    // (the white still closes over the flight)
    assert_eq!(play(&mut f, &s), if flying { 16 } else { 1 });
    f.enter(&s, [false, true], 7);
    while f.entrance.as_ref().unwrap().entering().is_none() {
        f.step(&s, NONE);
    }
    // only the new opponent enters
    assert_eq!(f.entrance.as_ref().unwrap().entering().unwrap().0, 1);
    f.entrance.as_mut().unwrap().skip();
    assert_eq!(play(&mut f, &s), 1);
}

#[test]
fn entrances_go_with_the_opponent() {
    // Sarah's third is not for Jacky; Wolf's first two only answer an opponent's
    for (dirs, side, refused) in [(["SAR", "JAK"], 0, &[2][..]), (["WOL", "LAU"], 0, &[0, 1]), (["LAU", "WOL"], 1, &[0, 1])] {
        let Some(s) = setup(dirs) else { return };
        let mut first = std::collections::BTreeSet::new();
        for seed in 0..200 {
            let mut f = Fight::new(&s);
            f.enter(&s, [true; 2], seed);
            while f.entrance.as_ref().unwrap().entering().is_none() {
                f.step(&s, NONE);
            }
            first.insert(f.entrance.as_ref().unwrap().entering().unwrap());
        }
        assert!(first.iter().all(|(i, pick)| *i != side || !refused.contains(pick)), "{dirs:?} {first:?}");
        assert!(first.len() > 1, "{first:?}");
    }
}

#[test]
fn a_held_button_chooses_the_entrance() {
    let Some(s) = setup(["SHN", "AKI"]) else { return };
    if !s.stage.flights.iter().any(|&n| s.cameras.has_flight(n)) {
        return;
    }
    let held = [Buttons { g: true, ..NONE[0] }, Buttons { p: true, ..NONE[0] }, Buttons { k: true, ..NONE[0] }];
    for (pick, name) in ["SHUN_TOJYO_A", "SHUN_TOJYO_B", "SHUN_TOJYO_C"].into_iter().enumerate() {
        for seed in 0..5 {
            let mut f = Fight::new(&s);
            f.enter(&s, [true; 2], seed);
            while f.entrance.as_ref().unwrap().entering().is_none() {
                f.step(&s, [held[pick], NONE[0]]);
            }
            assert_eq!(f.entrance.as_ref().unwrap().entering(), Some((0, pick)));
            assert_eq!(f.f[0].mot.name, name);
        }
    }
}
