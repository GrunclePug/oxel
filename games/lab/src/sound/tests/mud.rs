//! Isolate ground contacts in the live mixer, using a walker and a pickup
//! in the actual terrain solver. The microphone moves with the source.
use super::*;
use oxel_audio::{
    SAMPLE_RATE,
    live::impacts::{Cursor, Event, Material, MudAction},
    wav,
};
use oxel_ground::Column;
use oxel_walker::{Intent, Person};
use std::path::PathBuf;

fn clay(ground: &str) -> Column {
    let firm = ground == "firm";
    let flooded = ground == "flooded";
    Column {
        soil: [0., 0., 0., if firm { 0.06 } else { 0.22 }],
        compaction: if firm { 0.96 } else { 0.25 },
        moisture: if firm {
            0.38
        } else if flooded {
            1.
        } else {
            0.87
        },
        water_level: flooded.then_some(0.014),
        ..Default::default()
    }
}

fn mix() -> Mix {
    Mix {
        volume: 0.45,
        speed: 1.,
        level: true,
        ..Default::default()
    }
}

fn send(folder: &std::path::Path, name: &str, pcm: &[f32]) {
    assert!(pcm.iter().any(|s| s.abs() > 0.0001), "{name}");
    assert!(pcm.iter().all(|s| s.is_finite() && s.abs() < 1.), "{name}");
    wav::write(&folder.join(format!("{name}.wav")), pcm).unwrap();
}

#[test]
#[ignore = "writes four walks and four drives to OXEL_LISTEN"]
fn walking_and_driving_through_mud() {
    let folder = PathBuf::from(std::env::var_os("OXEL_LISTEN").expect("output directory"));
    let rate = SAMPLE_RATE as usize;
    oxel_machine_sound::prepare_recordings();
    for ground in ["firm", "sticky", "flooded", "run"] {
        let run = ground == "run";
        let mut world = Domain::new_box(
            move |_| clay(ground),
            [[-1.4, -2.], [1.4, if run { 36. } else { 13. }]],
        );
        let mut who = Person::new(Location::ZERO, 0.);
        let mut contacts = Contacts::default();
        let mut pcm = vec![0.; 2 * rate * 7];
        let (mut tx, mut play) = Playback::new(Traffic::<0>::default());
        let mut last = who.soles();
        for (i, out) in pcm.chunks_mut(2 * rate / 60).enumerate() {
            let t = i as f64 / 60.;
            who.intent = Intent {
                go: if (0.25..5.65).contains(&t) {
                    [0., 1.]
                } else {
                    [0.; 2]
                },
                run,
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
            for (old, foot) in last.into_iter().zip(who.soles()) {
                if old.down != foot.down {
                    let a = if old.down { old } else { foot };
                    let s = world.sample(a.at);
                    println!(
                        "{ground} {t:.3} {} {:?} moist {:.2} water {:.4} sunk {:.4} area {:.4} load {:.0} slip {:.3}",
                        if foot.down { "seat" } else { "pull" },
                        s.dominant(),
                        s.moisture,
                        s.water,
                        a.sunk,
                        a.area,
                        DVec3::from(a.push).length(),
                        a.slip
                    );
                }
            }
            last = who.soles();
            let tick = Tick {
                events: contacts.events,
                sound: Sound {
                    weather: 0.,
                    ..Default::default()
                },
                ..Default::default()
            };
            tx.write((tick, mix()));
            play.fill(out);
        }
        assert!(who.books().steps >= 4);
        send(&folder, &format!("mud-{ground}"), &pcm);
    }
    for ground in ["firm", "sticky", "flooded", "leaving"] {
        let mut world = Domain::new_with_pickup(move |[_, z]: [f64; 2]| {
            if ground == "leaving" && z.abs() > 4. {
                Column {
                    asphalt: 1.,
                    ..Default::default()
                }
            } else {
                clay(ground)
            }
        });
        let mut pcm = vec![0.; 2 * rate * 7];
        let (mut tx, mut play) = Playback::new(Traffic::<1>::default());
        let (mut full, mut engine) = Playback::new(Traffic::<1>::default());
        let mut mixed = vec![0.; pcm.len()];
        let mut deepest = 0_f32;
        let path = Path::new(
            &Listener::default(),
            DVec3::new(1.4, -0.9, -1.),
            DVec3::ZERO,
            false,
        );
        for (i, out) in pcm.chunks_mut(2 * rate / 60).enumerate() {
            let t = i as f64 / 60.;
            world.step(
                1. / 60.,
                oxel_ground::Controls {
                    throttle: if (0.25..5.2).contains(&t) { 0.75 } else { 0. },
                    brake: t >= 5.2,
                    ..Default::default()
                },
            );
            let v = world.pickup().unwrap();
            let mut machine = Machine::vehicle(path, v);
            water::patches(&world, world.pose().position, v, &mut machine);
            for f in &machine.feet {
                if f.material == 4 && f.load > 0. {
                    deepest = deepest.max(f.water);
                }
            }
            let w = &v.wheels[0];
            if i % 30 == 0 {
                println!(
                    "tyre {ground} {t:.1} speed {:.3} material {} wet {:.2} sunk {:.4} load {:.1} speed {:.1} slip {:.1}",
                    v.speed(),
                    w.material,
                    w.moisture,
                    w.sinkage,
                    w.normal_load,
                    machine.road.speed,
                    machine.road.slip
                );
            }
            let tick = Tick {
                machines: [machine],
                sound: Sound {
                    weather: 0.,
                    engine: 0.,
                    ..Default::default()
                },
                ..Default::default()
            };
            tx.write((tick, mix()));
            play.fill(out);
            let mut audible = tick;
            audible.sound.engine = 1.;
            full.write((audible, mix()));
            engine.fill(&mut mixed[i * out.len()..(i + 1) * out.len()]);
        }
        println!("tyre {ground} deepest loaded water {deepest:.4} m");
        if ground == "flooded" {
            assert!(deepest > 0.005);
        }
        send(&folder, &format!("tyre-{ground}"), &pcm);
        send(&folder, &format!("pickup-{ground}"), &mixed);
    }
}

#[test]
fn releasing_a_stuck_sole_sounds_once() {
    let path = Path::new(&Listener::default(), -DVec3::Y, DVec3::ZERO, false);
    for hz in [30, 60, 144] {
        let mut world = Domain::new_box(|_| clay("sticky"), [[-1.4, -2.], [1.4, 8.]]);
        let mut who = Person::new(Location::ZERO, 0.);
        let mut contacts = Contacts::default();
        let mut cursor = Cursor::default();
        let mut old = who.soles();
        let mut lifts = 0;
        for i in 0..hz * 3 {
            who.intent.go = if (hz / 4..5 * hz / 2).contains(&i) {
                [0., 1.]
            } else {
                [0.; 2]
            };
            let at = who.at();
            world.step_among(
                1. / f64::from(hz),
                Default::default(),
                Some(at),
                &mut [&mut who],
            );
            contacts.boots(&world, &who, |_, _| path);
            let mut leaving = 0;
            for (prev, foot) in old.into_iter().zip(who.soles()) {
                if prev.down && !foot.down {
                    leaving += 1;
                }
            }
            old = who.soles();
            let audible = contacts
                .events
                .read(&mut cursor)
                .1
                .filter(|(_, _, e)| matches!(e,Event::Mud(m) if m.action==MudAction::Pull))
                .count();
            assert_eq!(audible, leaving, "{hz} Hz, tick {i}");
            lifts += leaving;
            contacts.boots(&world, &who, |_, _| path);
            assert_eq!(contacts.events.read(&mut cursor).1.count(), 0);
        }
        assert!(lifts >= 3);
    }
}

/// Send just the loaded shape through the sound path. Ignore the initial
/// vertical impact so it cannot pass for the subsequent horizontal slide.
#[test]
fn a_sliding_crate_keeps_sounding_after_the_impact() {
    let report = super::listening::report();
    let mut world = Domain::new_box(|_| clay("sticky"), [[-2., -2.], [2., 10.]]);
    let bodies = Bodies::join(&mut world);
    let key = bodies.add(
        &mut world,
        Solid::new(Shape::cuboid([0.48, 0.3, 0.55]), 400.),
        Pose::at(Location::new(0., 0.17, 0.)),
    );
    let mut contacts = Contacts::default();
    let tick = Tick::default();
    let path = Path::new(
        &Listener::default(),
        DVec3::new(1., -1., 1.),
        DVec3::ZERO,
        false,
    );
    let mut cursor = Cursor::default();
    let mut heard = 0;
    let mut outside = Vec::new();
    let mut pcm = vec![0.; 2 * SAMPLE_RATE as usize * 4];
    let (mut tx, mut play) = Playback::new(Traffic::<0>::default());
    for (i, out) in pcm.chunks_mut(1600).enumerate() {
        let at = bodies.pose(&world, key).unwrap().at;
        if i == 60 {
            bodies.push(&mut world, key, at, [0., 0., 490.]);
        }
        world.step_empty(1. / 60., at);
        contacts.collect(&world, None, &report, &tick, |_, _| path);
        let count = contacts.events.read(&mut cursor).1.count();
        if count > 0 {
            let (_, c) = world.sliding_contact().expect("a sliding contact");
            println!(
                "crate at {i} load {:.0}, slip {:.3} m/s, width {:.3}",
                c.normal_load,
                c.slip_speed.hypot(c.lateral_speed),
                c.width
            );
        }
        // Log through to the end so the capture also shows any false
        // scrape during the initial drop or once the crate has stopped.
        if (60..200).contains(&i) {
            heard += count;
        } else if count > 0 {
            outside.push(i);
        }
        tx.write((
            Tick {
                events: contacts.events,
                sound: Sound {
                    weather: 0.,
                    ..Default::default()
                },
                ..Default::default()
            },
            mix(),
        ));
        play.fill(out);
    }
    let travelled = bodies
        .pose(&world, key)
        .unwrap()
        .at
        .relative_to(Location::ZERO)[2];
    println!("crate slid {travelled} m, {heard} scrapes");
    if let Some(folder) = std::env::var_os("OXEL_LISTEN") {
        wav::write(&PathBuf::from(folder).join("crate-slide.wav"), &pcm).unwrap();
    }
    assert!(
        outside.is_empty(),
        "scrapes outside the slide at {outside:?}"
    );
    assert!(travelled > 0.3);
    assert!(heard >= 2);
    assert!(pcm[96_000..].iter().any(|s| s.abs() > 0.0001));
}

/// The road solver hands in a fallen bike's fairing without a wheel number.
/// Its mark may be hidden while the local ground still takes the force.
#[test]
fn a_fairing_scrapes_by_distance_with_prints_hidden() {
    use oxel_ground::systems::ground::Contact;
    let report = super::listening::report();
    let path = Path::new(&Listener::default(), -DVec3::Y, DVec3::ZERO, false);
    let mut totals = Vec::new();
    for hz in [30, 60, 144] {
        let mut contacts = Contacts::default();
        let mut cursor = Cursor::default();
        let mut world = Domain::new_box(|_| clay("sticky"), [[-1., -1.], [1., 6.]]);
        world.set_imprints_enabled(false);
        let mut total = 0;
        let dt = 1. / f64::from(hz);
        for i in 0..3 * hz {
            let moving = (hz / 2..hz * 5 / 2).contains(&i);
            let speed = if moving { 1.8 } else { 0. };
            let z = (f64::from(i) * dt - 0.5).clamp(0., 2.) * 1.8;
            let at = Location::new(0., 0., z);
            world.step_with(dt, at, |ground, origin, h| {
                ground.apply(Contact {
                    point: at.relative_to(origin),
                    normal: [0., 1., 0.],
                    forward: [0., 0., 1.],
                    length: 0.30,
                    width: 0.16,
                    normal_load: 700.,
                    pressure: 700. / 0.048,
                    impulse: [0., -700. * h, 130. * h],
                    slip_speed: speed,
                    hub_speed: speed,
                    sinkage: 0.021,
                    dt: h,
                    ..Default::default()
                })
            });
            contacts.collect(&world, None, &report, &Tick::default(), |_, _| path);
            let count = contacts.events.read(&mut cursor).1.count();
            if !moving {
                assert_eq!(count, 0);
            }
            total += count;
        }
        totals.push(total);
    }
    assert!(totals.iter().all(|n| (10..=12).contains(n)), "{totals:?}");
}

#[test]
fn a_fallen_walker_scrapes_the_ground_only_during_the_slide() {
    let report = super::listening::report();
    let path = Path::new(&Listener::default(), -DVec3::Y, DVec3::ZERO, false);
    let mut world = Domain::new_box(|_| clay("sticky"), [[-2., -2.], [2., 12.]]);
    let mut who = Person::new(Location::ZERO, 0.);
    who.release(
        Location::new(0., 0.5, 0.),
        0.,
        [0., -0.5, 5.],
        glam::DQuat::from_rotation_x(1.56).to_array(),
        [0.; 3],
    );
    let mut contacts = Contacts::default();
    let mut cursor = Cursor::default();
    let mut skids = 0;
    for i in 0..120 {
        let at = who.at();
        world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut who]);
        contacts.collect(&world, None, &report, &Tick::default(), |_, _| path);
        let count = contacts.events.read(&mut cursor).1.count();
        if i < 5 {
            assert_eq!(count, 0);
        }
        skids += count;
    }
    assert!(skids >= 2, "{skids} skid sounds");
}

#[test]
fn a_toppled_bike_has_scrapes_without_its_tyres() {
    use oxel_ground::{Ground, Guest, Road};
    use oxel_vehicle::{Vehicle, fleet, rigid::Lent};
    struct Bike(Vehicle, Location);
    impl Guest for Bike {
        fn at(&self) -> Location {
            self.1.translated(self.0.position)
        }
        fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
            unreachable!("the motorcycle takes the road")
        }
        fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
            self.0.translate(self.1.relative_to(origin));
            self.1 = origin;
            self.0.step(
                dt,
                oxel_vehicle::Controls {
                    engine_off: true,
                    ..Default::default()
                },
                &mut Lent(road),
            );
        }
    }

    let report = super::listening::report();
    let mut world = Domain::new_box(|_| clay("sticky"), [[-3., -3.], [3., 12.]]);
    let mut bike = Bike(Vehicle::new(fleet::motorcycle()), Location::ZERO);
    bike.0.first = 8;
    bike.0.position = [0., 0.46, 0.];
    bike.0.velocity = [0., 0., 6.];
    bike.0.orientation = glam::DQuat::from_rotation_z(1.45).to_array();
    bike.0.sync_wheels();
    let mut contacts = Contacts::default();
    let path = Path::new(&Listener::default(), -DVec3::Y, DVec3::ZERO, false);
    let mut cursor = Cursor::default();
    let mut skids = 0;
    let mut landed = false;
    for _ in 0..120 {
        world.step_among(
            1. / 60.,
            Default::default(),
            Some(bike.at()),
            &mut [&mut bike],
        );
        landed |= bike.0.chassis_grounded;
        // Leave the machine out of the mixer. Only the body can sound.
        contacts.collect(&world, None, &report, &Tick::default(), |_, _| path);
        skids += contacts.events.read(&mut cursor).1.count();
    }
    assert!(
        landed && skids >= 2,
        "body grounded {landed}, {skids} scrapes"
    );
}

/// Dry planks above a bed of mud: each step knocks on wood, and nothing sucks.
#[test]
fn a_deck_over_mud_sounds_like_planks() {
    let mut world = Domain::new_box(|_| clay("sticky"), [[-2., -2.], [2., 10.]]);
    let floor = Location::new(0., world.sample(Location::ZERO).height + 0.4, 0.);
    let mut who = Person::new(floor, 0.);
    who.decks = vec![oxel_walker::Deck {
        at: floor,
        boxes: vec![[[-2., -0.2, -2.], [2., 0., 10.]]],
        ..Default::default()
    }];
    let mut contacts = Contacts::default();
    let mut cursor = Cursor::default();
    let path = Path::new(&Listener::default(), DVec3::ZERO, DVec3::ZERO, false);
    let mut steps = 0;
    for _ in 0..4 * 60 {
        who.intent.go = [0., 1.];
        let at = who.at();
        world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut who]);
        contacts.boots(&world, &who, |_, _| path);
        for (_, _, event) in contacts.events.read(&mut cursor).1 {
            match event {
                Event::Step {
                    surface, wetness, ..
                } => {
                    assert_eq!((surface, wetness), (Material::Wood, 0.));
                    steps += 1;
                }
                _ => panic!("more than a step on dry planks"),
            }
        }
    }
    assert!(
        steps >= 4 && who.soles().iter().any(|s| s.deck),
        "{steps} steps"
    );
}
