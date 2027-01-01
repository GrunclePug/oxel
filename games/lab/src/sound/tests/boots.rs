//! Follow a walking person with the listener at eye height. Retain the real
//! foot and terrain reports, but isolate the contacts from wind and wildlife.
use super::*;
use oxel_audio::{
    SAMPLE_RATE,
    live::impacts::{Cursor, WadeAction},
    wav,
};
use oxel_ground::Column;
use oxel_walker::{Intent, Person};
use std::path::PathBuf;

fn on_asphalt(cm: i32, end: f64) -> Domain {
    Domain::new_box(
        move |_| Column {
            asphalt: 1.,
            hardness: 1.,
            joints: 0.,
            water_level: Some(f64::from(cm) / 100.),
            ..Default::default()
        },
        [[-1.4, -2.], [1.4, end]],
    )
}

/// Listen to each crossing in OXEL_LISTEN with the same listener and gains.
#[test]
#[ignore = "renders several walks, runs and landings with the water solver"]
fn boots_in_water() {
    let folder = PathBuf::from(std::env::var_os("OXEL_LISTEN").expect("output directory"));
    let rate = SAMPLE_RATE as usize;
    oxel_machine_sound::prepare_recordings();
    let mut texture = [0.; 2];
    for (action, cm) in [
        ("walk", 0),
        ("walk", 1),
        ("walk", 10),
        ("walk", 40),
        ("walk", 100),
        ("run", 1),
        ("run", 10),
        ("run", 40),
        ("run", 100),
        ("jump", 1),
        ("jump", 10),
        ("jump", 40),
        ("jump", 100),
    ] {
        let mut world = on_asphalt(cm, if action == "run" { 36. } else { 13. });
        let mut who = Person::new(Location::ZERO, 0.);
        let mut contacts = Contacts::default();
        let mut pcm = vec![0.; 2 * rate * 7];
        let (mut tx, mut play) = Playback::new(Traffic::<0>::default());
        for (i, out) in pcm.chunks_mut(2 * rate / 60).enumerate() {
            let t = i as f64 / 60.;
            who.intent = Intent {
                go: if (0.25..5.65).contains(&t) {
                    [0., 1.]
                } else {
                    [0.; 2]
                },
                run: action == "run",
                jump: action == "jump" && (2.0..2.5).contains(&t),
                ..Default::default()
            };
            let at = who.at();
            world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut who]);
            let eye = who.eye();
            contacts.boots(&world, &who, |point, wet| {
                Path::new(
                    &Listener::default(),
                    point.relative_to(eye).into(),
                    DVec3::ZERO,
                    wet,
                )
            });
            let tick = Tick {
                events: contacts.events,
                sound: Sound {
                    weather: 0.,
                    ..Default::default()
                },
                ..Default::default()
            };
            tx.write((
                tick,
                Mix {
                    volume: 0.45,
                    speed: 1.,
                    level: true,
                    ..Default::default()
                },
            ));
            play.fill(out);
        }
        assert!(who.books().steps >= 4);
        assert!(pcm.iter().any(|s| s.abs() > 0.002));
        assert!(pcm.iter().all(|s| s.is_finite() && s.abs() < 1.));
        if action == "walk" && matches!(cm, 1 | 40) {
            // In the steady part of a walk, measure the brightness by
            // the RMS of the first difference relative to pressure. In
            // recordings, a puddle also has sharp peaks above the wash.
            let active = &pcm[2 * rate * 4 / 5..2 * rate * 28 / 5];
            let energy = active.iter().map(|p| p * p).sum::<f32>();
            let high = active
                .windows(3)
                .map(|s| (s[2] - s[0]).powi(2))
                .sum::<f32>();
            texture[usize::from(cm == 40)] = (high / energy).sqrt();
            if cm == 1 {
                let peak = active.iter().map(|x| x.abs()).fold(0., f32::max);
                let crest = peak / (energy / active.len() as f32).sqrt();
                assert!(crest > 13., "puddle crest {crest}");
            }
        }
        wav::write(&folder.join(format!("{action}-{cm}cm.wav")), &pcm).unwrap();
    }
    let [puddle, knee] = texture;
    assert!(puddle > 1.2 * knee, "puddle {puddle}, knee {knee}");
}

/// Compare crossings with the actual stance changes. One foot may hit
/// water before it lands, including on the two-foot landing after a jump.
#[test]
fn each_water_sound_follows_its_sole_through_the_surface() {
    use oxel_audio::live::impacts::Event;
    let path = Path::new(&Listener::default(), -DVec3::Y, DVec3::ZERO, false);
    for hz in [30, 60, 144] {
        for cm in [0, 1, 10, 40, 100] {
            let mut world = on_asphalt(cm, 10.);
            let mut who = Person::new(Location::ZERO, 0.);
            let mut contacts = Contacts::default();
            let mut cursor = Cursor::default();
            let mut strides = 0;
            let mut leaves = 0;
            let (mut entries, mut beds) = (0, 0);
            let mut early = false;
            for i in 0..5 * hz {
                if (hz / 4..7 * hz / 2).contains(&i) {
                    who.intent.go = [0., 1.];
                } else {
                    who.intent.go = [0.; 2];
                }
                who.intent.jump = (2 * hz..5 * hz / 2).contains(&i);
                let at = who.at();
                world.step_among(
                    1. / f64::from(hz),
                    Default::default(),
                    Some(at),
                    &mut [&mut who],
                );
                let down = who.soles().map(|s| s.down);
                let places = std::cell::RefCell::new(Vec::new());
                contacts.boots(&world, &who, |point, wet| {
                    if !wet {
                        places.borrow_mut().push(point);
                    }
                    path
                });
                let mut expected = who.boot_water();
                let mut places = places.into_inner().into_iter();
                for (_, _, event) in contacts.events.read(&mut cursor).1 {
                    assert!(i >= hz / 4, "a standing boot");
                    match event {
                        Event::Wade(w) => {
                            let hit = expected.next().expect("a boot crossed or swept the water");
                            assert_eq!(places.next(), Some(hit.at));
                            assert!((f64::from(w.when) - hit.when).abs() < 1e-7);
                            assert!((0. ..=1. / f64::from(hz)).contains(&hit.when));
                            assert_eq!(w.normal, hit.velocity[1].abs() as f32);
                            assert!(w.depth > 0. && w.area > 0.);
                            match w.action {
                                WadeAction::Enter => {
                                    assert!(
                                        hit.motion == oxel_walker::BootMotion::Enter
                                            && hit.velocity[1] < 0.
                                    );
                                    early |= down == [false; 2] && w.spray > 0.;
                                    entries += 1;
                                }
                                WadeAction::Leave => {
                                    assert!(
                                        hit.motion == oxel_walker::BootMotion::Leave
                                            && hit.velocity[1] > 0.
                                    );
                                    leaves += 1;
                                }
                                WadeAction::Stride => {
                                    assert_eq!(hit.motion, oxel_walker::BootMotion::Stride);
                                    assert_eq!(w.spray, 0.);
                                    strides += 1;
                                }
                            }
                        }
                        Event::Step { .. } => beds += 1,
                        _ => unreachable!(),
                    }
                }
                assert!(expected.next().is_none());
                contacts.boots(&world, &who, |_, _| path);
                assert_eq!(contacts.events.read(&mut cursor).1.count(), 0, "repeat");
            }
            let steps = who.books().steps;
            assert!(steps >= 4);
            assert_eq!(beds, steps, "{hz} Hz, {cm} cm");
            println!(
                "{hz} Hz, {cm} cm, {steps} plants, {entries} entries, {leaves} exits, {strides} submerged"
            );
            match cm {
                0 => assert_eq!(entries + leaves + strides, 0),
                1 => assert!(entries >= 4 && leaves >= 4),
                10 => assert!(entries + strides >= 4),
                40 | 100 => assert!(strides >= 4),
                _ => unreachable!(),
            }
            if cm == 40 {
                assert!(
                    early,
                    "a landing should splash before reaching the bed at {hz} Hz"
                );
            }
        }
    }
}

/// At depth the air path is muffled, but the bed still matters. Observe
/// the two paths separately so a splash cannot pass as a strike.
#[test]
fn a_submerged_step_keeps_the_bed_material() {
    use oxel_audio::live::impacts::{Event, Material};
    for (asphalt, soil, bed) in [
        (1., [0.; 4], Material::Stone),
        (0., [0., 0.08, 0., 0.], Material::Sand),
    ] {
        let mut world = Domain::new_box(
            move |_| Column {
                asphalt,
                soil,
                water_level: Some(0.1),
                ..Default::default()
            },
            [[-1., -2.], [1., 5.]],
        );
        let mut who = Person::new(Location::ZERO, 0.);
        who.intent.go = [0., 1.];
        let mut contacts = Contacts::default();
        let mut cursor = Cursor::default();
        let mut beds = 0;
        let mut entries = 0;
        for _ in 0..120 {
            let at = who.at();
            world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut who]);
            contacts.boots(&world, &who, |point, wet| {
                assert_eq!(wet, point.local[1] < 0.05);
                Path::new(&Listener::default(), -DVec3::Y, DVec3::ZERO, wet)
            });
            for (_, _, event) in contacts.events.read(&mut cursor).1 {
                match event {
                    Event::Step { surface, .. } => {
                        assert_eq!(surface, bed);
                        beds += 1;
                    }
                    Event::Wade(w) if w.action != WadeAction::Leave => {
                        assert!(w.depth > 0.05);
                        entries += 1;
                    }
                    Event::Wade(_) => (),
                    _ => unreachable!(),
                }
            }
        }
        assert!(
            beds >= 2 && entries >= 2,
            "{bed:?}: {entries} entries, {beds} contacts"
        );
    }
}

/// A boot which never clears knee-deep water can make a submerged
/// stroke, but cannot start a withdrawal at the surface.
#[test]
fn a_submerged_sole_does_not_break_the_surface_on_toe_off() {
    use oxel_audio::live::impacts::Event;
    let path = Path::new(&Listener::default(), -DVec3::Y, DVec3::ZERO, false);
    let mut failures = vec![];
    for hz in [30, 60, 144] {
        let mut world = on_asphalt(40, 10.);
        let mut who = Person::new(Location::ZERO, 0.);
        let mut contacts = Contacts::default();
        let mut cursor = Cursor::default();
        let (mut lifts, mut wet) = (0, 0);
        let mut highest = 0_f64;
        for i in 0..3 * hz {
            if i == hz / 4 {
                who.intent.go = [0., 1.];
            }
            let at = who.at();
            world.step_among(
                1. / f64::from(hz),
                Default::default(),
                Some(at),
                &mut [&mut who],
            );
            contacts.boots(&world, &who, |_, _| path);
            for f in who.soles() {
                highest = highest.max(f.at.local[1]);
            }
            for (_, _, event) in contacts.events.read(&mut cursor).1 {
                if let Event::Wade(w) = event {
                    wet += 1;
                    lifts += u32::from(w.action == WadeAction::Leave);
                }
            }
        }
        println!("{hz} Hz, highest sole {highest:.4} m, {lifts} releases, {wet} water events");
        assert!(highest < 0.38 && wet > 1);
        if lifts != 0 {
            failures.push((hz, lifts));
        }
    }
    assert!(failures.is_empty(), "submerged releases {failures:?}");
}
