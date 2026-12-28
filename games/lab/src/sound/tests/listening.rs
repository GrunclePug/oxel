//! Headless listening checks at the same ears and through the same mixer as the window.
use super::*;
use crate::craft::{Shown, wheels};
use glam::{DQuat, Vec3};
use oxel_audio::{SAMPLE_RATE, live::Scene, occlusion::obstruction, wav};
use oxel_camera::sight::Obstacle;
use oxel_ground::{
    Column,
    systems::pieces::{Piece, Pieces},
};
use std::{f64::consts::TAU, path::PathBuf, sync::Arc};

const RATE: usize = SAMPLE_RATE as usize;

fn ears(at: Location, centre: Location) -> Ears {
    let forward = DVec3::from(centre.relative_to(at)).normalize();
    Ears {
        at,
        follows: None,
        listener: Listener {
            pos: DVec3::ZERO,
            forward,
            right: forward.cross(DVec3::Y).normalize(),
        },
        mix: Mix {
            volume: 0.45,
            speed: 1.,
            level: true,
            ..Default::default()
        },
        velocity_scale: 1.,
        sound: Sound::default(),
    }
}

fn report() -> Report {
    let options = Options::parse_from(["lab", "--map", "grounds"]);
    let mut report = Field::new(options.map, options.site().unwrap(), 42, None).state();
    report.helm = 0;
    report.woods = None;
    report
}

fn body(at: Location, turn: DQuat, pieces: Pieces) -> Obstacle {
    Obstacle {
        at,
        turn: turn.to_array(),
        pieces,
        own: false,
    }
}

fn eye(centre: Location, turn: DQuat, radius: f64, lift: f64, angle: f64) -> Ears {
    let arm = DVec3::new(angle.sin(), lift, -angle.cos()).normalize() * radius;
    ears(centre.translated((turn * arm).to_array()), centre)
}

fn cover(report: &Report, ear: &Ears, source: Location, emitter: Option<usize>) -> f32 {
    obstruction(
        &ear.listener,
        source.relative_to(ear.at).into(),
        |_, end| {
            air::blocked_over(
                report,
                emitter,
                source,
                ear.at.translated(end.to_array()),
                |_| 0.,
            )
        },
    )
}

fn road() -> [&'static Card; 6] {
    [
        &FLEET[0],
        &wheels::MOTORCYCLE,
        &wheels::BUGGY,
        &wheels::SIXWHEELER,
        &wheels::RALLY,
        &wheels::SEDAN,
    ]
}

#[test]
fn no_vehicle_screens_its_own_engine_or_tyres() {
    let mut report = report();
    let origin = Location::new(0., 1.5, 0.);
    let turn = DQuat::from_rotation_y(0.7);
    for (card, build) in road().into_iter().zip(oxel_vehicle::fleet::all()) {
        let mut shell = body(origin, turn, build.pieces());
        // The player can listen from another craft or on foot.
        for own in [true, false] {
            shell.own = own;
            // A moving chassis was published before this step.
            shell.at = if own {
                origin
            } else {
                origin.translated((turn * DVec3::NEG_Z * 0.65).to_array())
            };
            report.obstacles = Arc::from([shell.clone()]);
            for metres in [3., 7., 20.] {
                for lift in [0., 0.65] {
                    for i in 0..72 {
                        let ear = eye(origin, turn, metres, lift, TAU * i as f64 / 72.);
                        assert_eq!(
                            cover(&report, &ear, origin, Some(0)),
                            0.,
                            "{card:?} {own} {metres} {lift} {i}"
                        );
                    }
                }
            }
        }
        // A trailer, another vehicle and a wall must still interrupt a ray that
        // leaves the emitting body. The same body also shields a sound behind it.
        let ear = eye(origin, turn, 7., 0., 0.);
        let ahead = eye(origin, turn, 7., 0., TAU / 2.).at;
        assert!(cover(&report, &ear, ahead, None) > 0., "{card:?}");
        let at = origin.translated((turn * DVec3::NEG_Z * 4.5).to_array());
        for other in [
            Pieces::new([Piece::new(Shape::cuboid([1.1, 1.2, 1.5]))]),
            Pieces::new([Piece::new(Shape::cuboid([3., 2., 0.15]))]),
        ] {
            let mut screen = body(at, turn, other);
            screen.own = true;
            report.obstacles = Arc::from([shell.clone(), screen]);
            assert_eq!(cover(&report, &ear, origin, Some(0)), 1., "{card:?}");
            assert_eq!(cover(&report, &ears(ahead, origin), origin, Some(0)), 0.);
        }
    }
}

fn power(samples: &[f32]) -> f64 {
    let sum = samples.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>();
    10. * (sum / samples.len() as f64).log10()
}

// Hold one engine at the same speed and restart at the same crank angle for
// every bearing. Natural differences between firing cycles then cancel.
fn loudness(machine: Machine) -> f64 {
    let mut scene = Traffic::<1>::default();
    scene.tune(&Tick {
        machines: [machine],
        ..Default::default()
    });
    for _ in 0..RATE / 6 {
        scene.sample();
    }
    let mut sum = 0.;
    for _ in 0..RATE / 4 {
        for x in scene.sample() {
            sum += f64::from(x).powi(2);
        }
    }
    10. * (sum / (RATE / 2) as f64).log10()
}

#[test]
fn circling_an_engine_keeps_the_exhaust_a_little_stronger() {
    let world = Domain::new_with_pickup(|_: [f64; 2]| Column::default());
    let mut report = report();
    let centre = Location::new(0., 1.5, 0.);
    let turn = DQuat::from_rotation_y(0.7);
    let mut contacts = Contacts::default();

    for card in road() {
        let crafts = [(card, (card.build)())];
        let index = FLEET.iter().position(|c| c == card).unwrap();
        let Some(Source::Road(v)) = crafts[0].1.source(&world) else {
            panic!()
        };
        let axis = Machine::engine_offsets(v)[0];
        let angle = axis.x.atan2(-axis.z);
        let mut shown = Shown::new(card, centre);
        shown.turn = turn.to_array();
        shown.obstacle = Some(0);
        report.obstacles = Arc::from([body(centre, turn, v.build.pieces())]);
        report.crafts = Arc::from([shown]);
        for radius in [3., 7., 20.] {
            for lift in [0., 0.65] {
                let mut levels = [0.; 12];
                for (i, level) in levels.iter_mut().enumerate() {
                    let ear = eye(centre, turn, radius, lift, angle + TAU * i as f64 / 12.);
                    contacts.screens[index] = Default::default();
                    let (tick, _) = ear.hear(&world, &crafts, &report, None, &mut contacts);
                    let mut m = tick.machines[index];
                    m.drive.hz = v.power.make.cylinders as f32 * 20.;
                    m.drive.load = 0.55;
                    m.drive.cycle.cut = 0.;
                    m.drive.cycle.coasting = false;
                    *level = loudness(m);
                }
                let span = levels.iter().copied().fold(f64::NEG_INFINITY, f64::max)
                    - levels.iter().copied().fold(f64::INFINITY, f64::min);
                let rear = levels[0] - levels[6];
                println!(
                    "{} {radius} m lift {lift} range {span:.3} rear {rear:.3} dB {levels:.2?}",
                    card.key
                );
                assert!((0.5..3.01).contains(&rear) && span <= 3.01, "{levels:?}");
                assert!(
                    (span - rear).abs() < 0.02,
                    "loudest away from the pipe: {levels:?}"
                );
                for i in 0..12 {
                    assert!(
                        (levels[i] - levels[(i + 1) % 12]).abs() < 0.8,
                        "abrupt step: {levels:?}"
                    );
                }
            }
        }
    }
}

fn out() -> PathBuf {
    std::env::var_os("OXEL_LISTEN").unwrap().into()
}

#[test]
#[ignore = "set OXEL_LISTEN to an existing directory"]
fn a_slow_orbit_and_a_turn_in_the_wind() {
    let world = Domain::new_with_pickup(|_: [f64; 2]| Column::default());
    let mut report = report();
    let centre = Location::new(0., 1.5, 0.);
    let turn = DQuat::IDENTITY;
    let pickup = &FLEET[0];
    let crafts = [(pickup, (pickup.build)())];
    report.crafts = Arc::from([Shown::new(pickup, centre)]);
    let v = world.pickup().unwrap();
    let mut hull = body(centre, turn, v.build.pieces());
    hull.own = true;
    let wall = body(
        Location::new(4.5, 1.5, 0.),
        turn,
        Pieces::new([Piece::new(Shape::cuboid([0.18, 2., 2.5]))]),
    );
    let trailer = body(
        Location::new(0., 1.5, -4.3),
        turn,
        Pieces::new([Piece::new(Shape::cuboid([1.15, 1., 1.5]))]),
    );
    let hulls = &oxel_props::kinds::BOAT_TRAILER.body().hulls;
    let boat_trailer = body(
        Location::new(0., 0.68, -5.),
        turn,
        Pieces::new(hulls.iter().map(|hull| {
            Piece::new(Shape::Hull {
                points: hull.iter().map(|p| p.to_array()).collect(),
            })
        })),
    );
    for scene in ["wind", "orbit", "open", "trailer", "boat-trailer", "wall"] {
        report.obstacles = match scene {
            "open" => Arc::default(),
            "wall" => Arc::from([hull.clone(), wall.clone()]),
            "boat-trailer" => Arc::from([hull.clone(), boat_trailer.clone()]),
            "trailer" => Arc::from([hull.clone(), trailer.clone()]),
            _ => Arc::from([hull.clone()]),
        };
        Arc::make_mut(&mut report.crafts)[0].obstacle = (!report.obstacles.is_empty()).then_some(0);
        let mut contacts = Contacts::default();
        let (mut tx, mut playback) = Playback::new(Traffic::<1>::default());
        let mut screen = oxel_audio::occlusion::Screen::default();
        let mut pcm = vec![0.; 20 * RATE * 2];
        let mut trace = String::new();
        for (i, block) in pcm.chunks_mut(1600).enumerate() {
            let t = i as f64 / 60.;
            let angle = TAU * ((t - 2.) / 16.).clamp(0., 1.);
            let ear = eye(centre, turn, 7., 0.14, angle);
            let mut tick = Tick::<1>::default();
            if scene == "wind" {
                tick.weather.wind = Vec3::new(angle.cos() as f32, 0., angle.sin() as f32) * 16.;
            } else {
                let fraction = screen.update(t, || {
                    cover(&report, &ear, centre, report.crafts[0].obstacle)
                });
                // The world and crank are held still for the acoustic comparison.
                contacts.screens[0] = Default::default();
                contacts.screens[0].update(world.graph().now().seconds(), || fraction);
                let (live, _) = ear.hear(&world, &crafts, &report, None, &mut contacts);
                let mut machine = live.machines[0];
                machine.drive.hz = 30.;
                machine.drive.load = 0.;
                machine.drive.cycle.coasting = true;
                machine.drive.cycle.cut = 0.;
                tick.machines[0] = machine;
                trace.push_str(&format!("{t:.6} {angle:.6} {fraction:.5}\n"));
            }
            tx.write((tick, ear.mix));
            playback.fill(block);
        }
        wav::write(&out().join(format!("{scene}.wav")), &pcm).unwrap();
        if !trace.is_empty() {
            std::fs::write(out().join(format!("{scene}.txt")), trace).unwrap();
        }
        println!("{scene} {:.2} dBFS", power(&pcm));
    }
}

#[test]
fn tyres_reach_the_far_ear_and_obey_a_screen() {
    let power = |cover| {
        let mut tick = Tick::<1>::default();
        tick.sound.engine = 0.;
        let m = &mut tick.machines[0];
        m.path = Path::new(&Listener::default(), DVec3::X * 7., DVec3::ZERO, false).occluded(cover);
        m.road.weight[0] = 1.;
        m.road.speed = 14.;
        let mut traffic = Traffic::default();
        traffic.tune(&tick);
        let mut p = [0.; 2];
        for _ in 0..RATE {
            for (sum, x) in p.iter_mut().zip(traffic.sample()) {
                *sum += x * x;
            }
        }
        p
    };
    let [left, right] = power(0.);
    assert!((3. ..6.).contains(&(right / left)));
    assert!(power(1.)[1] < 0.07 * right);
}
