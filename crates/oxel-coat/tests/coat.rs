//! What motion, rain, frost and air do to what sticks to a thing.
use oxel_coat::{shapes::Mesh, *};
use oxel_systems::{
    math::{X, Z, turn},
    params::{Board, Order, Tuned, Value},
};
use std::sync::Arc;

fn surface(mesh: &Mesh, pitch: f64) -> Arc<Surface> {
    Arc::new(Surface::new(&mesh.corners, &mesh.triangles, pitch))
}
fn plate() -> Arc<Surface> {
    surface(&Mesh::block([0.4, 0.01, 0.4], 0.1), 0.01)
}
fn drum() -> Arc<Surface> {
    surface(&Mesh::drum(0.33, 0.2, 0.02), 0.01)
}
fn total(gone: &[Piece]) -> [u64; STUFFS] {
    let mut all = [0; STUFFS];
    for p in gone {
        for (sum, s) in all.iter_mut().zip(p.steps) {
            *sum += u64::from(s);
        }
    }
    all
}
/// Mud with so many kg of water for each kg of soil.
fn muddy(coat: &mut Coat, kg: f32, water: f32, there: impl Fn([f32; 3]) -> bool + Copy) {
    coat.spread(Stuff::Mud, kg / (1. + water), 0.6, there);
    coat.spread(Stuff::Water, kg * water / (1. + water), 1., there);
}
/// No air that dries anything.
const DAMP: Air = Air {
    wind: [0.; 3],
    celsius: 15.,
    humidity: 1.,
    sun: Sunshine::NONE,
    clouds: &[],
};

/// What flies off and what stays add up to what was there, to the last step of
/// weight, while everything moves at once.
#[test]
fn nothing_gets_lost() {
    let mut coat = Coat::new(drum(), Base::RUBBER);
    muddy(&mut coat, 12., 0.5, |p| p[1] > 0.);
    coat.spread(Stuff::Gravel, 3., 0.6, |p| p[2] > 0.1);
    coat.spread(Stuff::Sand, 2., 0.6, |p| p[0] > 0.);
    coat.spread(Stuff::Snow, 4., 0.3, |p| p[1] < -0.1);
    coat.spread(Stuff::Water, 1., 1., |p| p[2] < 0.);
    let laid = coat.steps();
    let mut gone = vec![];
    for i in 0..120 {
        let spin = [0.6 * f64::from(i), 0., 0.];
        let motion = Motion {
            spin,
            twist: [36., 0., 0.],
            ..Motion::default()
        };
        coat.step(&motion, &DAMP, 1. / 60., &mut gone);
        let left = coat.steps();
        let away = total(&gone);
        for k in 0..4 {
            assert_eq!(left[k] + away[k], laid[k], "material {k} after step {i}");
        }
        // Snow melts and water freezes, but both stay water.
        let water = |all: &[u64]| all[4..].iter().sum::<u64>();
        let dry = coat.dried();
        assert_eq!(
            water(&left) + water(&away) + dry,
            water(&laid),
            "water after step {i}"
        );
    }
    let away = gone.iter().map(Piece::kg).sum::<f64>();
    assert!(away > 0.5 * laid.iter().sum::<u64>() as f64 * coat.surface().unit());
}

/// Ice from water, and water from ice.
#[test]
fn frost_keeps_the_weight() {
    let mut coat = Coat::new(plate(), Base::PAINT);
    coat.spread(Stuff::Water, 0.08, 1., |p| p[1] > 0.004);
    let laid: u64 = coat.steps().iter().sum();
    let mut gone = vec![];
    for (celsius, stuff) in [(-10., Stuff::Ice), (15., Stuff::Water)] {
        let air = Air {
            celsius,
            wind: [5., 0., 0.],
            ..DAMP
        };
        (0..60 * 60).for_each(|_| coat.step(&Motion::default(), &air, 0.25, &mut gone));
        let all = coat.steps();
        let away = total(&gone).iter().sum::<u64>();
        assert_eq!(
            all.iter().sum::<u64>() + coat.dried() + away,
            laid,
            "at {celsius} °C"
        );
        assert_eq!(
            all[stuff as usize],
            all.iter().sum::<u64>(),
            "at {celsius} °C"
        );
        assert!(all[stuff as usize] > laid / 2);
    }
}

/// Each piece leaves with the velocity of the place where it was: from the rim, and from
/// the sides, where mud slides off before it gets there.
#[test]
fn what_leaves_goes_on_as_it_went() {
    let mut coat = Coat::new(drum(), Base::RUBBER);
    muddy(&mut coat, 10., 0.5, |_| true);
    let motion = Motion {
        at: [5., 1., 2.],
        velocity: [0., 0., 7.],
        spin: [70., 0., 0.],
        ..Motion::default()
    };
    let mut gone = vec![];
    coat.step(&motion, &DAMP, 1. / 60., &mut gone);
    assert!(gone.len() > 20);
    for p in &gone {
        let arm: [f64; 3] =
            std::array::from_fn(|k| p.at[k] - motion.at[k] - motion.velocity[k] * p.when);
        let far = arm[1].hypot(arm[2]);
        let from_side = arm[0].abs() > 0.09;
        assert!(far < 0.34 && (from_side || far > 0.3), "{arm:?}");
        assert!((p.velocity[1] + 70. * arm[2]).abs() < 1e-6);
        assert!((p.velocity[2] - 7. - 70. * arm[1]).abs() < 1e-6);
    }
}

/// A coat weighs, and more on one side makes a wheel run out of true.
#[test]
fn a_coat_has_mass_and_inertia() {
    let mut coat = Coat::new(drum(), Base::RUBBER);
    muddy(&mut coat, 10., 0.4, |p| p[1].hypot(p[2]) > 0.3285);
    let load = coat.load();
    let area = std::f64::consts::TAU * 0.33 * 0.2;
    assert!((load.kg / (10. * area) - 1.).abs() < 0.03, "{} kg", load.kg);
    assert!((load.kg - coat.kg()).abs() < 1e-9);
    assert!((load.inertia()[0] / (load.kg * 0.33 * 0.33) - 1.).abs() < 0.02);
    assert!(load.first.iter().all(|m| m.abs() < 1e-3 * load.kg));
    muddy(&mut coat, 10., 0.4, |p| p[1] > 0.2);
    assert!(coat.load().first[1] > 0.1 * coat.load().kg * 0.33);
}

/// How long the steps are does not change what is left.
#[test]
fn steps_do_not_matter() {
    let left = |rate: f64, speed: f64, slope: f64| {
        let shape = if speed > 0. { drum() } else { plate() };
        let mut coat = Coat::new(shape, Base::PAINT);
        muddy(&mut coat, 8., 0.5, |_| true);
        coat.spread(Stuff::Water, 0.6, 1., |_| true);
        let motion = Motion {
            spin: [speed, 0., 0.],
            turn: turn(X, slope),
            ..Motion::default()
        };
        let steps = rate as usize;
        (0..steps).for_each(|_| coat.step(&motion, &DAMP, 1. / rate, &mut vec![]));
        coat.by_stuff()
    };
    for (speed, slope) in [(0., 0.6), (15., 0.), (40., 0.)] {
        let [fine, coarse] = [240., 15.].map(|rate| left(rate, speed, slope));
        for k in [Stuff::Mud, Stuff::Water] {
            let [a, b] = [fine, coarse].map(|kg| kg[k as usize]);
            let middle = left(60., speed, slope)[k as usize];
            println!("{speed} rad/s, {slope}: {k:?} {a:.4}, {middle:.4} and {b:.4} kg");
            assert!(
                (a / b - 1.).abs() < 0.05,
                "{speed} rad/s: {a} and {b} kg of {k:?}"
            );
        }
    }
}

/// Water runs down a plate and drips off its lowest edge, and a dry one drips nothing.
#[test]
fn only_what_is_wet_drips() {
    let motion = Motion {
        turn: turn(Z, 0.5),
        ..Motion::default()
    };
    let mut coat = Coat::new(plate(), Base::PAINT);
    let mut gone = vec![];
    (0..60).for_each(|_| coat.step(&motion, &DAMP, 1. / 60., &mut gone));
    assert!(gone.is_empty());
    assert_eq!(coat.stats().coated, 0);

    coat.spread(Stuff::Water, 1., 1., |p| p[1] > 0.004);
    let laid = coat.kg();
    (0..600).for_each(|_| coat.step(&motion, &DAMP, 1. / 60., &mut gone));
    let dripped: f64 = gone.iter().map(Piece::kg).sum();
    println!("{dripped} of {laid} kg dripped");
    assert!(dripped > 0.5 * laid && dripped < 0.97 * laid);
    // The low edge is towards -X.
    let near = gone
        .iter()
        .filter(|p| p.at[0] < -0.13)
        .map(Piece::kg)
        .sum::<f64>();
    assert!(
        near > 0.9 * dripped,
        "{near} of {dripped} kg from the low edge"
    );
}

#[test]
fn a_settled_coat_takes_no_steps() {
    let mut coat = Coat::new(plate(), Base::PAINT);
    coat.spread(Stuff::Mud, 1., 0.6, |p| p[1] > 0.004);
    let motion = Motion::default();
    let mut gone = vec![];
    for _ in 0..60 {
        coat.step(&motion, &DAMP, 1. / 60., &mut gone);
    }
    assert!(coat.stats().coated > 0);
    for _ in 0..60 {
        coat.step(&motion, &DAMP, 1. / 60., &mut gone);
        assert_eq!(coat.stats().rounds, 0);
    }
}

/// What holds still costs nothing, however much of it there is.
#[test]
fn still_tiles_sleep() {
    let mut coat = Coat::new(drum(), Base::RUBBER);
    muddy(&mut coat, 6., 0.33, |_| true);
    let motion = Motion {
        spin: [10., 0., 0.],
        ..Motion::default()
    };
    let mut gone = vec![];
    (0..30).for_each(|_| coat.step(&motion, &DAMP, 1. / 60., &mut gone));
    let mut awake = 0;
    for _ in 0..60 {
        coat.step(&motion, &DAMP, 1. / 60., &mut gone);
        awake += coat.stats().awake;
    }
    let coated = coat.stats().coated;
    println!("{awake} tile steps of {}", 60 * coated);
    assert!(
        coated > 100 && awake < 60 * coated / 20,
        "{awake} of {}",
        60 * coated
    );
}

/// A clean drum rolls over a muddy plate and then over a clean one: it takes mud up,
/// lays it down again, less with every turn, and no gram gets lost on the way.
#[test]
fn mud_goes_from_plate_to_drum_and_on() {
    let road = |z: f32| surface(&Mesh::block([0.3, 0.02, z], 0.1), 0.02);
    let mut field = Coat::new(road(2.4), Base::STEEL);
    let mut clean = Coat::new(road(8.4), Base::STEEL);
    let mut wheel = Coat::new(drum(), Base::RUBBER);
    muddy(&mut field, 6., 0.45, |p| p[1] > 0.009);
    let laid = field.kg();
    let (radius, speed, dt) = (0.33, 2., 1. / 60.);
    let mut way = 0.;
    let mut after = 0.;
    let mut gone = vec![];
    while way < 10.4 {
        // The field ends where the road begins.
        let on_field = way < 2.2;
        let at = |z: f64| Motion {
            at: [0., -0.01, z],
            ..Motion::default()
        };
        let rolls = Motion {
            at: [0., radius, way],
            velocity: [0., 0., speed],
            spin: [speed / radius, 0., 0.],
            turn: turn(X, way / radius),
            ..Motion::default()
        };
        let patch = Patch {
            at: [0., 0., way],
            velocity: rolls.velocity,
            normal: [0., 1., 0.],
            reach: 0.1,
        };
        let (other, place) = if on_field {
            (&mut field, at(1.2))
        } else {
            (&mut clean, at(2.4 + 4.2))
        };
        touch((&mut wheel, &rolls), (other, &place), &patch, dt);
        wheel.step(&rolls, &DAMP, dt, &mut gone);
        if on_field {
            after = wheel.kg();
        }
        way += speed * dt;
    }
    let left = wheel.kg();
    let thrown: f64 = gone.iter().map(Piece::kg).sum();
    let sum = field.kg() + clean.kg() + left + thrown;
    println!(
        "{laid:.3} kg laid, {after:.3} on the drum, then {left:.3}, {:.3} on the road, {thrown:.3} thrown",
        clean.kg()
    );
    assert!((sum / laid - 1.).abs() < 1e-9, "{sum} of {laid} kg");
    assert!(after > 0.05 * laid && left < 0.35 * after && clean.kg() > 0.4 * after);
    // Prints fade along the road.
    let along = |from: f32| {
        let s = clean.surface();
        let there = s
            .spots
            .iter()
            .enumerate()
            .filter(|(_, t)| t.area > 0. && (from..from + 2.07).contains(&(t.at[2] + 4.2)));
        there
            .map(|(i, t)| clean.stock(i as u32).mass() * t.area)
            .sum::<f32>()
    };
    let prints = [0., 2.07, 4.14].map(along);
    println!("kg in the prints of each turn: {prints:?}");
    assert!(prints[0] > 1.3 * prints[1] && prints[1] > 1.1 * prints[2] && prints[2] > 0.);
}

/// Whatever somebody turns to either end of its range, nothing gets lost and what is
/// left weighs something.
#[test]
fn no_parameter_breaks_it() {
    fn drive<T>(tuned: &mut Tuned<T>, both: impl Fn(&T) -> (Base, Habits))
    where
        Tuned<T>: oxel_systems::params::Params,
        T: oxel_systems::params::Part + Clone,
    {
        let mut board = Board::default();
        board.read(tuned);
        assert!(board.rows.len() > 3 && board.astray().next().is_none());
        for row in &board.rows {
            let values: Vec<Value<String>> = match row.now {
                Value::Switch(_) => vec![Value::Switch(false), Value::Switch(true)],
                _ => row.spec.range.into_iter().map(Value::Number).collect(),
            };
            for val in values {
                assert!(
                    Order::Set(row.path.clone(), val.clone())
                        .obey(tuned)
                        .is_empty()
                );
                let mut coat = Coat::new(drum(), Base::PAINT);
                muddy(&mut coat, 8., 0.4, |p| p[1] > 0.);
                coat.spread(Stuff::Snow, 3., 0.3, |p| p[1] < 0.);
                coat.spread(Stuff::Dirt, 0.1, 0.5, |_| true);
                let laid: u64 = coat.steps().iter().sum();
                let (base, habits) = both(tuned);
                coat.tune(&base, &habits);
                let mut gone = vec![];
                for (celsius, speed) in [(-10., 4.), (20., 30.)] {
                    let air = Air { celsius, ..DAMP };
                    let motion = Motion {
                        spin: [speed, 0., 0.],
                        ..Motion::default()
                    };
                    (0..20).for_each(|_| coat.step(&motion, &air, 1. / 30., &mut gone));
                }
                let left: u64 = coat.steps().iter().sum::<u64>() + coat.dried();
                assert_eq!(
                    left + total(&gone).iter().sum::<u64>(),
                    laid,
                    "{} at {val:?}",
                    row.path
                );
                let load = coat.load();
                assert!(load.kg.is_finite() && load.inertia()[0] >= 0.);
                assert!(gone.iter().all(|p| p.wide.is_finite() && p.wide > 0.));
            }
            assert!(Order::Reset(row.path.clone()).obey(tuned).is_empty());
        }
    }
    drive(&mut Tuned::new(Habits::default()), |h| (Base::PAINT, *h));
    drive(&mut Tuned::new(Base::default()), |b| {
        (*b, Habits::default())
    });
}

/// Mud that sticks better stays longer, and mud that is weak leaves less behind.
#[test]
fn parameters_do_what_they_say() {
    let left = |habits: Habits| {
        let mut coat = Coat::new(drum(), Base::RUBBER);
        muddy(&mut coat, 8., 0.4, |_| true);
        coat.tune(&Base::RUBBER, &habits);
        let motion = Motion {
            spin: [30., 0., 0.],
            ..Motion::default()
        };
        (0..120).for_each(|_| coat.step(&motion, &DAMP, 1. / 60., &mut vec![]));
        coat.kg()
    };
    let made = left(Habits::default());
    let weak = left(Habits {
        firm: 0.2,
        ..Habits::default()
    });
    let slips = left(Habits {
        sticks: 0.,
        dust: 0.,
        ..Habits::default()
    });
    println!("{made:.3} kg stay, {weak:.3} of weak mud, {slips:.4} of mud that does not stick");
    assert!(weak < 0.5 * made && slips < 0.02 * made);
}

/// What holds and sleeps on the moon runs and falls off as soon as the pull is that of
/// Earth, and what is left sleeps again.
#[test]
fn a_change_of_gravity_wakes_what_sleeps() {
    let mut coat = Coat::new(plate(), Base::PAINT);
    // Bears some 80 Pa, and gets 22 on the moon and 130 on Earth.
    muddy(&mut coat, 14., 0.65, |p| p[1] > 0.004 && p[0] < 0.);
    // Drops. A film that is joined would drain on the moon too, only slower.
    coat.spread(Stuff::Water, 0.02, 1., |p| p[0] > 0.);
    let laid = coat.steps().iter().sum::<u64>();
    let mut gone = vec![];
    let mut spend = |pull: f64, seconds: usize| {
        let motion = Motion {
            turn: turn(X, 1.2),
            pull: [0., -pull, 0.],
            ..Motion::default()
        };
        let mut awake = 0;
        for i in 0..60 * seconds {
            coat.step(&motion, &DAMP, 1. / 60., &mut gone);
            awake += if i >= 60 * (seconds - 1) {
                coat.stats().awake
            } else {
                0
            };
        }
        let left = coat.steps().iter().sum::<u64>();
        assert_eq!(left + total(&gone).iter().sum::<u64>() + coat.dried(), laid);
        let share = awake as f64 / (60 * coat.stats().coated.max(1)) as f64;
        println!(
            "{pull} m/s²: {:.2} % left, {share:.3} of it awake",
            1e2 * left as f64 / laid as f64
        );
        (left as f64 / laid as f64, share)
    };
    let moon = spend(1.62, 20);
    assert!(moon.0 > 0.97 && moon.1 < 0.02, "{moon:?}");
    let earth = spend(9.81, 120);
    assert!(earth.0 < 0.9 * moon.0 && earth.1 < 0.1, "{earth:?}");
}

/// A single-step jolt at 60 Hz reaches every tile equally instead of leaving a checkerboard
/// of tiles that waited for their turn.
#[test]
fn a_brief_jolt_shakes_all_tiles_equally() {
    let mut coat = Coat::new(plate(), Base::PAINT);
    muddy(&mut coat, 12., 0.55, |p| p[1] > 0.004);
    let calm = Motion::default();
    let mut gone = vec![];
    // Let the tiles settle and sleep at 60 Hz (every = 2 with default looks = 30 Hz).
    (0..120).for_each(|_| coat.step(&calm, &DAMP, 1. / 60., &mut gone));
    // One sharp outward jolt for a single step, then calm again.
    let jolt = Motion {
        pull: [0., 400., 0.],
        ..Motion::default()
    };
    coat.step(&jolt, &DAMP, 1. / 60., &mut gone);
    coat.step(&calm, &DAMP, 1. / 60., &mut gone);
    let surface = coat.surface();
    let mut parity = [0f64; 2];
    let mut area = [0f64; 2];
    for (i, spot) in surface.spots.iter().enumerate() {
        if spot.area > 0. && spot.out[1] > 0.9 {
            let p = (i / TEXELS) % 2;
            parity[p] += f64::from(coat.stock(i as u32).mass() * spot.area);
            area[p] += f64::from(spot.area);
        }
    }
    let [even, odd] = [0, 1].map(|p| parity[p] / area[p].max(1e-9));
    assert!(
        even < 2. && odd < 2. && (even - odd).abs() < 0.5,
        "even {even:.3} kg/m², odd {odd:.3} kg/m²"
    );
}

/// A dry stationary coat with nothing incoming sleeps whole and does zero work until
/// motion, rain or new matter arrives.
#[test]
fn a_still_dry_coat_sleeps_without_work() {
    let mut coat = Coat::new(plate(), Base::PAINT);
    coat.spread(Stuff::Dirt, 0.05, 0.5, |p| p[1] > 0.004);
    let calm = Motion::default();
    let air = Air::default();
    let mut gone = vec![];
    // Let initial weather equilibrium and tile sleep settle.
    for _ in 0..180 {
        coat.step(&calm, &air, 1. / 60., &mut gone);
    }
    assert!(coat.is_calm(&calm, &air, 1. / 60.));
    assert!(!coat.may_parallel(&calm, &air, 1. / 60.));
    let mut rounds = 0;
    for _ in 0..600 {
        coat.step(&calm, &air, 1. / 60., &mut gone);
        rounds += coat.stats().rounds;
    }
    assert_eq!(rounds, 0, "still dry coat woke up {rounds} times");
    // A jolt or rain wakes it at once.
    let jolt = Motion {
        pull: [0., 400., 0.],
        ..calm
    };
    assert!(!coat.is_calm(&jolt, &air, 1. / 60.));
    let rain = [Cloud::rain(20., [0.; 3], 9.81)];
    let wet = Air {
        clouds: &rain,
        ..air
    };
    assert!(!coat.is_calm(&calm, &wet, 1. / 60.));
    assert!(!Settings::OFF.on && Settings::default().on);
}

/// Exhaust soot clings strongly and resists washing; reentry heat marks weigh nothing,
/// never wash off, and clear on repair.
#[test]
fn soot_clings_and_heat_marks_persist() {
    let mut coat = Coat::new(plate(), Base::STEEL);
    coat.spread(Stuff::Soot, 0.005, 0.25, |p| p[1] > 0.004);
    let soot_laid = coat.by_stuff()[Stuff::Soot as usize];
    assert!(soot_laid > 0.);
    // Light wind and tilt keep soot in place.
    let motion = Motion {
        turn: turn(X, 1.2),
        ..Motion::default()
    };
    let windy = Air {
        wind: [10., 0., 0.],
        ..DAMP
    };
    let mut gone = vec![];
    for _ in 0..120 {
        coat.step(&motion, &windy, 1. / 60., &mut gone);
    }
    let soot_after = coat.by_stuff()[Stuff::Soot as usize];
    assert!(
        soot_after > 0.9 * soot_laid,
        "soot blew off: {soot_after} of {soot_laid}"
    );
    // Heat marks weigh nothing, only grow on hot faces, survive rain, and clear on repair.
    let mut hull = Coat::new(plate(), Base::STEEL);
    hull.sear(|_, out| if out[1] > 0.5 { 1400. } else { 400. }, 10.);
    assert_eq!(hull.kg(), 0., "heat marks add no mass");
    let top_spot = hull
        .surface()
        .spots
        .iter()
        .position(|s| s.area > 0. && s.out[1] > 0.9)
        .unwrap() as u32;
    let bot_spot = hull
        .surface()
        .spots
        .iter()
        .position(|s| s.area > 0. && s.out[1] < -0.9)
        .unwrap() as u32;
    let hot = hull.sear_at(top_spot);
    assert!(hot > 0.3, "top should be seared: {hot}");
    assert_eq!(hull.sear_at(bot_spot), 0., "cool side stays pristine");
    // Heavy rain does not wash away heat marks.
    let rain = [Cloud::rain(60., [0.; 3], 9.81)];
    let storm = Air {
        clouds: &rain,
        ..DAMP
    };
    for _ in 0..120 {
        hull.step(&motion, &storm, 1. / 60., &mut gone);
    }
    assert_eq!(hull.sear_at(top_spot), hot);
    hull.clean_sear();
    assert_eq!(hull.sear_at(top_spot), 0.);
    // Repeated 60 Hz ticks accumulate thermal marks smoothly instead of rounding to zero.
    for _ in 0..60 {
        hull.sear(|_, out| if out[1] > 0.5 { 1400. } else { 400. }, 1. / 60.);
    }
    let after_1s = hull.sear_at(top_spot);
    assert!(
        after_1s > 0.05,
        "60 Hz reentry ticks must accumulate sear: {after_1s}"
    );
}

/// A dried-out tile whose weathering deadline reached infinity wakes up again when new
/// water lands or when the air temperature changes, and a dusted coat sleeps again once
/// pending doses drain.
#[test]
fn dried_tile_wakes_on_new_water_and_dusted_coat_sleeps() {
    let mut coat = Coat::new(plate(), Base::PAINT);
    coat.spread(Stuff::Dirt, 0.05, 0.5, |p| p[1] > 0.004);
    let calm = Motion::default();
    let dry_air = Air {
        humidity: 0.2,
        ..Air::default()
    };
    let mut gone = vec![];
    for _ in 0..240 {
        coat.step(&calm, &dry_air, 1. / 60., &mut gone);
    }
    assert!(coat.is_calm(&calm, &dry_air, 1. / 60.));
    // Wet the sleeping tile again and verify water actually evaporates rather than freezing forever.
    coat.spread(Stuff::Water, 0.08, 1., |p| p[1] > 0.004);
    let water_before = coat.by_stuff()[Stuff::Water as usize];
    for _ in 0..2400 {
        coat.step(&calm, &dry_air, 1. / 60., &mut gone);
    }
    let water_after = coat.by_stuff()[Stuff::Water as usize];
    assert!(
        water_after < 0.98 * water_before,
        "newly wetted dry tile must resume drying: before={water_before:.5}, after={water_after:.5}"
    );
    // Dust settling drains its doses vector and returns to whole-coat sleep.
    let mut dusted = Coat::new(plate(), Base::PAINT);
    let puff = oxel_coat::Puff {
        at: [0., 0.1, 0.],
        sigma: 0.5,
        wind: [0.; 3],
        kg: [0., 0., 0.02, 0., 0., 0., 0., 0.],
    };
    oxel_coat::settle(&mut dusted, &calm, &puff, [0.1, 0.1, 0.1]);
    for _ in 0..600 {
        dusted.step(&calm, &dry_air, 1. / 60., &mut gone);
    }
    assert!(
        dusted.is_calm(&calm, &dry_air, 1. / 60.),
        "dusted coat should return to whole-coat sleep once doses drain"
    );
}

/// Texels pressed in ground contact cannot shed into the air while still under the tyre;
/// once contact clears, the same pull tears off the excess by rate.
#[test]
fn grounded_texels_do_not_shed_until_contact_clears() {
    struct FlatBed(f64);
    impl oxel_coat::Bed for FlatBed {
        fn under(&self, at: [f64; 3]) -> Option<oxel_coat::Under> {
            Some(oxel_coat::Under {
                ground: self.0 - at[1],
                water: -10.,
                flow: [0.; 3],
                murk: [0.; 4],
            })
        }
        fn top(&self, _: [f64; 3], deep: f32) -> (oxel_coat::Stock, f32) {
            let mut kg = [0.; STUFFS];
            kg[Stuff::Snow as usize] = 350. * deep;
            (
                oxel_coat::Stock {
                    kg,
                    soil: 0.,
                    snow: deep,
                    set: 0.,
                },
                -5.,
            )
        }
        fn take(&mut self, _: [f64; 3], want: [f64; STUFFS]) -> [f64; STUFFS] {
            want
        }
        fn give(&mut self, _: [f64; 3], _: [f64; 3], _: [f64; STUFFS]) {}
    }
    let mut coat = Coat::new(plate(), Base::RUBBER);
    // Coat the underside (-Y face) heavily so outward pull exceeds adhesion.
    coat.spread(Stuff::Snow, 12.0, 0.4, |p| p[1] < -0.004);
    let motion = Motion {
        at: [0., 0., 0.],
        pull: [0., -200., 0.],
        ..Motion::default()
    };
    let air = Air {
        celsius: -5.,
        ..Air::default()
    };
    // Press the underside into the ground (ground height above bottom face at y = -0.005).
    let mut buried = FlatBed(0.0);
    oxel_coat::dip(&mut coat, &motion, &mut buried, 1. / 60.);
    let mut gone = vec![];
    for _ in 0..10 {
        coat.step(&motion, &air, 1. / 60., &mut gone);
    }
    assert!(
        gone.is_empty(),
        "grounded texels must not shed while pressed in contact: shed {} pieces",
        gone.len()
    );
    // Lift clear of the ground and confirm the same pull sheds pieces immediately.
    let mut clear = FlatBed(-1.0);
    let lifted = Motion {
        at: [0., 0.2, 0.],
        pull: [0., -200., 0.],
        ..Motion::default()
    };
    oxel_coat::dip(&mut coat, &lifted, &mut clear, 1. / 60.);
    coat.spread(Stuff::Snow, 12.0, 0.4, |p| p[1] < -0.004);
    for _ in 0..20 {
        coat.step(&lifted, &air, 1. / 60., &mut gone);
    }
    assert!(
        !gone.is_empty(),
        "texels should shed once they clear ground contact"
    );
}

/// Compare the same film in still air, in a breeze and on both sides
/// of a panel under overhead sun. The underside is in its own shadow.
#[test]
fn sun_and_wind_dry_a_film_where_they_reach_it() {
    let mesh = surface(&Mesh::block([0.4, 0.01, 0.4], 0.1), 0.02);
    let after = |beam, speed| {
        let mut c = Coat::new(mesh.clone(), Base::PAINT);
        c.spread(Stuff::Water, 0.03, 1., |p| p[1].abs() > 0.004);
        let air = Air {
            humidity: 0.6,
            sun: Sunshine {
                beam,
                ..Sunshine::NONE
            },
            wind: [speed, 0., 0.],
            ..DAMP
        };
        let mut gone = vec![];
        for _ in 0..480 {
            c.step(&Motion::default(), &air, 0.25, &mut gone);
        }
        assert!(gone.is_empty());
        [1., -1.].map(|sign| {
            let mut area = 0.;
            let mut kg = 0.;
            for (k, s) in mesh.spots.iter().enumerate() {
                if sign * s.out[1] > 0.95 && s.at[0].abs().max(s.at[2].abs()) < 0.15 {
                    kg += s.area * c.stock(k as u32).kg[Stuff::Water as usize];
                    area += s.area;
                }
            }
            1000. * kg / area
        })
    };
    let still = after(0., 0.);
    let wind = after(0., 4.);
    let sun = after(700., 0.);
    println!("remaining g/m² on top, below after 120s still {still:?} breeze {wind:?} sun {sun:?}");
    assert!(wind[0] < still[0] - 2.);
    assert!(sun[0] < sun[1] - 3.);
    assert!((sun[1] - still[1]).abs() < 1.5);
}

#[test]
fn the_thin_edge_of_a_wet_patch_recedes_first() {
    let mesh = surface(&Mesh::block([0.5, 0.02, 0.5], 0.1), 0.01);
    let mut c = Coat::new(mesh.clone(), Base::PAINT);
    c.spread(Stuff::Water, 0.012, 1., |[x, y, z]| {
        y > 0.009 && x.abs().max(z.abs()) < 0.13
    });
    let mut gone = vec![];
    for _ in 0..360 {
        c.step(
            &Motion::default(),
            &Air {
                humidity: 0.2,
                ..DAMP
            },
            0.25,
            &mut gone,
        );
    }
    let mut kg = [0.; 2];
    let mut area = [0.; 2];
    for (i, s) in mesh.spots.iter().enumerate() {
        let r = s.at[0].abs().max(s.at[2].abs());
        if s.out[1] > 0.99 && r < 0.13 {
            let slot = usize::from(r > 0.12);
            kg[slot] += c.stock(i as u32).kg[Stuff::Water as usize] * s.area;
            area[slot] += s.area;
        }
    }
    let [middle, edge] = [0, 1].map(|i| 1e3 * kg[i] / area[i]);
    println!("centre {middle:.3} rim {edge:.3} g/m²");
    assert!(edge < 0.88 * middle);
}

/// A trace of free water on damp paint or dirt is held by the contact
/// line. It cannot wet a new row arbitrarily far down an upright door.
#[test]
fn a_damp_door_holds_pinned_water_in_place() {
    for dirt in [0., 0.09] {
        let mesh = surface(&Mesh::block([0.24, 0.4, 0.02], 0.1), 0.01);
        let mut c = Coat::new(mesh.clone(), Base::PAINT);
        c.spread(Stuff::Dirt, dirt, 0.5, |p| p[2] > 0.009);
        c.spread(Stuff::Water, 0.024 + 0.5 * dirt, 1., |p| {
            p[2] > 0.009 && p[1] > 0.
        });
        let before = c.steps()[Stuff::Water as usize];
        let mut gone = vec![];
        for _ in 0..240 {
            c.step(&Motion::default(), &DAMP, 1. / 60., &mut gone);
        }
        let over: f32 = mesh
            .spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.at[1] < 0.)
            .map(|(i, s)| s.area * c.stock(i as u32).kg[Stuff::Water as usize])
            .sum();
        println!("dirt {dirt} dampness below the wet line {over} kg");
        assert_eq!(before, c.steps()[Stuff::Water as usize]);
        assert_eq!(over, 0.);
        assert!(gone.iter().all(|part| part.of(Stuff::Water) == 0.));
    }
}

#[test]
fn an_upright_window_sheds_its_excess_in_seconds() {
    let mesh = surface(&Mesh::block([0.32, 0.36, 0.01], 0.1), 0.02);
    let mut left = vec![];
    for rate in [30, 60, 144] {
        let mut c = Coat::new(mesh.clone(), Base::GLASS);
        c.spread(Stuff::Water, 0.4, 1., |p| p[2] > 0.004);
        let kg = c.kg();
        let mut gone = vec![];
        for _ in 0..8 * rate {
            c.step(&Motion::default(), &DAMP, 1. / f64::from(rate), &mut gone);
        }
        let shed: f64 = gone.iter().map(Piece::kg).sum();
        let low: f64 = gone.iter().filter(|s| s.at[1] < -0.14).map(Piece::kg).sum();
        println!(
            "{rate} Hz window shed {:.1}%, from low edge {:.1}%, held {:.1} g/m²",
            100. * shed / kg,
            100. * low / shed,
            1e3 * c.kg() / (0.32 * 0.36)
        );
        assert!((kg - shed - c.kg()).abs() < 1e-12);
        left.push(c.kg() / kg);
        assert!(shed > 0.75 * kg && low > 0.9 * shed);
    }
    assert!(left.iter().all(|x| (x - left[0]).abs() < 0.025));
}

#[test]
fn warmth_from_below_reaches_the_nearest_panel_first() {
    let mesh = surface(&Mesh::block([0.8, 0.02, 0.4], 0.1), 0.02);
    let mut c = Coat::new(mesh.clone(), Base::PAINT);
    c.spread(Stuff::Water, 0.025, 1., |p| p[1] > 0.009);
    c.heat(Some(Heater {
        at: [0.2, -0.03, 0.],
        radius: 0.28,
        flux: 580.,
    }));
    let mut gone = vec![];
    for _ in 0..600 {
        c.step(
            &Motion::default(),
            &Air {
                humidity: 0.65,
                ..DAMP
            },
            0.25,
            &mut gone,
        );
    }
    let [hot, cold] = [0.2, -0.2].map(|x| {
        let mut kg = 0.;
        let mut area = 0.;
        for (i, s) in mesh.spots.iter().enumerate() {
            if s.out[1] > 0.9 && (s.at[0] - x).hypot(s.at[2]) < 0.09 {
                kg += s.area * c.stock(i as u32).kg[Stuff::Water as usize];
                area += s.area;
            }
        }
        1e3 * kg / area
    });
    println!("above the engine {hot:.3}, far from the engine {cold:.3} g/m²");
    assert!(hot + 3. < cold);
    assert!(gone.is_empty());
}

/// An initially parked film must wake when a gust shears it sideways.
#[test]
fn a_crosswind_wakes_parked_drops() {
    let mesh = plate();
    let mut c = Coat::new(mesh.clone(), Base::PAINT);
    let air = DAMP;
    c.spread(Stuff::Water, 0.16, 1., |p| {
        p[1] > 0.004 && p[0].abs() < 0.05
    });
    let mut gone = vec![];
    let mass = c.kg();
    for _ in 0..60 {
        c.step(&Motion::default(), &air, 1. / 60., &mut gone);
    }
    let downwind = |c: &Coat| {
        mesh.spots
            .iter()
            .enumerate()
            .filter(|(_, s)| s.at[0] > 0.07)
            .map(|(i, s)| s.area * c.stock(i as u32).kg[Stuff::Water as usize])
            .sum::<f32>()
    };
    assert!(downwind(&c) < 1e-6);
    let air = Air {
        wind: [25., 0., 0.],
        ..air
    };
    for _ in 0..30 {
        c.step(&Motion::default(), &air, 1. / 60., &mut gone);
    }
    let moved = f64::from(downwind(&c)) + gone.iter().map(Piece::kg).sum::<f64>();
    println!("crosswind moved {:.1}% of the water", 100. * moved / mass);
    assert!(moved > 0.25 * mass);
}

/// Reading the load in between successive additions and removals
/// must give the same sum as starting afresh from the remainder.
#[test]
fn the_load_follows_only_the_mass_that_changed() {
    let mesh = plate();
    let mut coat = Coat::new(mesh.clone(), Base::PAINT);
    let mut control = Coat::new(mesh.clone(), Base::PAINT);
    let spots: Vec<_> = mesh
        .spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.area > 0.)
        .map(|(i, _)| i as u32)
        .step_by(11)
        .collect();
    for &spot in &spots {
        coat.put(spot, Stuff::Water, 401, 1.);
        coat.put(spot, Stuff::Dirt, 588, 0.4);
        control.put(spot, Stuff::Water, 250, 1.);
        control.put(spot, Stuff::Dirt, 588, 0.4);
    }
    assert!((coat.load().kg - coat.kg()).abs() < 1e-10);
    for &spot in &spots {
        assert_eq!(coat.take(spot, Stuff::Water, 151), 151);
        assert!((coat.load().kg - coat.kg()).abs() < 1e-10);
    }
    let a = coat.load();
    let b = control.load();
    assert!((a.kg - b.kg).abs() < 1e-10);
    for (x, y) in a.inertia().into_iter().zip(b.inertia()) {
        assert!((x - y).abs() < 1e-10);
    }
}

/// A thick, wet underbody deposit leaves clods along the first stretch
/// of a road. A parked plate and the thin adhering stain do not do so.
#[test]
fn wet_clods_come_off_by_distance_and_leave_a_smear() {
    let mut clean = Coat::new(plate(), Base::PAINT);
    clean.rolling(true);
    muddy(&mut clean, 4., 0.3, |p| p[1] < -0.004);
    let start = clean.steps();
    let mud = Stuff::Mud as usize;
    let mut gone = vec![];
    for _ in 0..300 {
        clean.step(&Motion::default(), &DAMP, 1. / 30., &mut gone);
    }
    assert!(gone.is_empty());
    assert_eq!(clean.steps(), start);
    let mut ratios = vec![];
    for (hz, speed) in [(30, 10.), (60, 10.), (144, 10.), (60, 5.)] {
        let mut coat = clean.clone();
        let m = Motion {
            velocity: [0., 0., speed],
            ..Motion::default()
        };
        let mut gone = vec![];
        let n = (150. * f64::from(hz) / speed) as usize;
        for _ in 0..n {
            coat.step(&m, &DAMP, 1. / f64::from(hz), &mut gone);
        }
        let left = coat.steps();
        let released = total(&gone);
        assert_eq!(start, std::array::from_fn(|k| left[k] + released[k]));
        let share = left[mud] as f64 / start[mud] as f64;
        println!("{hz} Hz, {speed} m/s, {share:.3} left after 150 m");
        assert!((0.05..0.45).contains(&share));
        ratios.push(share);
    }
    let min = ratios.iter().copied().fold(1., f64::min);
    let max = ratios.iter().copied().fold(0., f64::max);
    assert!(max - min < 0.1, "{ratios:?}");
}

/// Even at the minimum `looks` rate (5 Hz, where `1.5 * span > SLOW[0]`),
/// a settled tile whose `holds > 0` must still reach `Still` and sleep.
#[test]
fn low_looks_still_lets_settled_coat_sleep() {
    let mut coat = Coat::new(plate(), Base::PAINT);
    coat.tune(
        &Base::PAINT,
        &Habits {
            looks: 5.,
            ..Habits::default()
        },
    );
    coat.spread(Stuff::Dirt, 0.05, 0.5, |p| p[1] > 0.004);
    let calm = Motion::default();
    let air = Air::default();
    let mut gone = vec![];
    for _ in 0..180 {
        coat.step(&calm, &air, 1. / 60., &mut gone);
    }
    assert!(coat.stats().coated > 0);
    assert!(coat.is_calm(&calm, &air, 1. / 60.));
    for _ in 0..60 {
        coat.step(&calm, &air, 1. / 60., &mut gone);
        assert_eq!(coat.stats().rounds, 0);
    }
}

/// Fresh water added after a dry seared coat slept for 60 s must only pay
/// evaporation for the single step since it landed, not the prior sleep.
#[test]
fn fresh_water_does_not_pay_for_prior_sleep() {
    let mesh = surface(&Mesh::block([0.4, 0.04, 0.4], 0.1), 0.02);
    let mut coat = Coat::new(mesh.clone(), Base::PAINT);
    // Sear only one face so the coat has a phase-free tile and sleeps whole,
    // while another tile on the opposite side stays bare.
    coat.sear(|p, _| if p[0] < -0.15 { 1400. } else { 300. }, 2.);
    let calm = Motion::default();
    let air = Air {
        celsius: 15.,
        humidity: 0.5,
        wind: [10., 0., 0.],
        ..Air::default()
    };
    let mut gone = vec![];
    for _ in 0..120 {
        coat.step(&calm, &air, 1. / 60., &mut gone);
    }
    assert!(coat.is_calm(&calm, &air, 1. / 60.));
    for _ in 0..3600 {
        coat.step(&calm, &air, 1. / 60., &mut gone);
    }
    let bare_spot = mesh
        .spots
        .iter()
        .enumerate()
        .find(|&(i, s)| s.area > 0. && s.at[0] > 0.15 && !coat.has_tile((i / TEXELS) as u32))
        .expect("a bare tile on the opposite side")
        .0 as u32;
    let target_units =
        (0.010 * f64::from(mesh.spots[bare_spot as usize].area) / mesh.unit()).round() as u64;
    let added = coat.wet_pinned(bare_spot, target_units);
    assert!(added > 0);
    let before = coat.water(bare_spot);
    coat.step(&calm, &air, 1. / 60., &mut gone);
    let after = coat.water(bare_spot);
    assert!(
        after > 0.95 * before,
        "fresh 10 g/m² film lost {:.2} g/m² in one 1/60 s step (before={:.4}, after={:.4})",
        (before - after) * 1e3,
        before * 1e3,
        after * 1e3,
    );
}

/// Breaking a mud clod on the same step that excess free water drips must
/// compute the clod's bound water share from the pre-drip bound stock.
#[test]
fn breaking_and_dripping_clod_keeps_its_bound_water_share() {
    let surf = surface(&Mesh::block([0.08, 0.02, 0.08], 0.04), 0.02);
    let air = Air {
        humidity: 1.,
        ..Air::default()
    };
    let pull = Motion {
        pull: [0., -2000., 0.],
        ..Motion::default()
    };
    let run = |water_kg_m2: f32| {
        let mut coat = Coat::new(surf.clone(), Base::PAINT);
        coat.spread(Stuff::Mud, 2., 0.5, |p| p[1] < 0.);
        coat.spread(Stuff::Water, water_kg_m2, 1., |p| p[1] < 0.);
        let mut gone = Vec::new();
        // 30 Hz (every == 1) guarantees the single bottom tile runs on step 1.
        coat.step(&pull, &air, 1. / 30., &mut gone);
        let mut drip_water = 0u64;
        let mut clod_water = 0u64;
        let mut clod_mud = 0u64;
        for p in gone {
            let mud = u64::from(p.steps[Stuff::Mud as usize]);
            let water = u64::from(p.steps[Stuff::Water as usize]);
            if mud > 0 {
                clod_mud += mud;
                clod_water += water;
            } else {
                drip_water += water;
            }
        }
        (drip_water, clod_water, clod_mud)
    };
    // 1.585 kg/m² sits right at the 2 kg/m² mud bound pore capacity (no free drip);
    // 2.30 kg/m² adds ~0.71 kg/m² of free water that drips on the same step the clod breaks.
    let (no_drip_w, ref_w, ref_m) = run(1.585);
    let (drip_w, got_w, got_m) = run(2.30);
    assert_eq!(no_drip_w, 0, "reference run must not drip");
    assert!(drip_w > 0, "wet run must drip free water on the same step");
    assert!(ref_m > 0 && got_m > 0, "both runs must break mud clods");
    let ref_ratio = ref_w as f64 / ref_m as f64;
    let got_ratio = got_w as f64 / got_m as f64;
    assert!(
        got_ratio >= 0.98 * ref_ratio,
        "clod bound-water share dropped from {ref_ratio:.4} to {got_ratio:.4} while dripping"
    );
}

/// Changing habits.beads via tune must clear cached beaded bits immediately.
#[test]
fn tune_clears_beaded_so_wet_pinned_reaches_higher_film() {
    let surf = surface(&Mesh::block([0.2, 0.04, 0.2], 0.04), 0.02);
    let mut coat = Coat::new(surf.clone(), Base::PAINT);
    let spot = surf
        .spots
        .iter()
        .position(|s| s.area > 0. && s.out[1] > 0.99)
        .expect("top spot") as u32;
    assert!(coat.wet_pinned(spot, 100_000) > 0);
    assert!(coat.is_spot_beaded(spot));
    let before = coat.water(spot);
    let mut habits = *coat.habits();
    habits.beads *= 2.;
    coat.tune(&Base::PAINT, &habits);
    let added = coat.wet_pinned(spot, 100_000);
    assert!(
        added > 0 && coat.water(spot) > 1.8 * before,
        "stale beaded bit blocked wet_pinned after doubling habits.beads (before={before}, after={}, added={added})",
        coat.water(spot),
    );
}

/// Saving a coat mid-sleep and loading it must not charge fresh water added
/// to a sibling spot on the same tile for the prior sleep interval.
#[test]
fn saved_sleeping_coat_does_not_charge_fresh_water_after_load() {
    let surf = surface(&Mesh::block([0.2, 0.04, 0.2], 0.04), 0.02);
    let mut coat = Coat::new(surf.clone(), Base::PAINT);
    let (s0, s1) = (0..surf.tiles())
        .find_map(|place| {
            let mut it = (0..TEXELS)
                .map(|i| place * TEXELS + i)
                .filter(|&k| surf.spots[k].area > 0. && surf.spots[k].out[1] > 0.99);
            Some((it.next()? as u32, it.next()? as u32))
        })
        .expect("two spots on one top tile");
    let dt = 1. / 60.;
    let calm = Motion::default();
    let air = Air {
        celsius: 15.,
        humidity: 0.5,
        wind: [10., 0., 0.],
        ..Air::default()
    };
    let units0 = (0.040 * f64::from(surf.spots[s0 as usize].area) / surf.unit()).round() as u32;
    assert_eq!(coat.put(s0, Stuff::Water, units0, 1.), 0);
    // How long it sleeps at a stretch depends on when it last looked at its water.
    let mut gone = Vec::new();
    let mut slept = 0.;
    for _ in 0..1200 {
        slept = if coat.is_calm(&calm, &air, dt) {
            slept + dt
        } else {
            0.
        };
        coat.step(&calm, &air, dt, &mut gone);
        if slept >= 0.5 {
            break;
        }
    }
    assert!(slept >= 0.5, "it never slept for half a second");
    let bytes = oxel_coat::state::encode(&coat).expect("encode sleeping coat");
    let mut loaded = oxel_coat::state::decode(&bytes, surf.clone(), Base::PAINT).expect("decode");
    let fresh = (0.001 * f64::from(surf.spots[s1 as usize].area) / surf.unit()).round() as u32;
    assert_eq!(loaded.put(s1, Stuff::Water, fresh, 1.), 0);
    // The one that went on without a save got the same water after the same sleep.
    assert_eq!(coat.put(s1, Stuff::Water, fresh, 1.), 0);
    // A tile dries for all the time since it last looked. Take that time from the landing.
    let step = surf.unit() / f64::from(surf.spots[s1 as usize].area);
    let mut dries = |coat: &mut Coat| {
        let full = coat.water(s1);
        let frames = (1..=300).find(|_| {
            coat.step(&calm, &air, dt, &mut gone);
            coat.water(s1) < full
        });
        let frames = frames.expect("it dries within five seconds");
        f64::from(full - coat.water(s1)) / step / f64::from(frames)
    };
    let [here, there] = [dries(&mut coat), dries(&mut loaded)];
    println!("steps of water a frame: {here:.3} without a save, {there:.3} with one");
    assert!(
        there < 1.1 * here,
        "it dries {there:.3} steps a frame after a save, {here:.3} without one"
    );
}

/// Seconds until a tenth is left of so many kg/m² of water on a painted block, on the texels
/// that look one way.
fn dries_in(kg: f32, motion: &Motion, air: &Air, side: impl Fn([f32; 3]) -> bool) -> f64 {
    let block = surface(&Mesh::block([0.4, 0.4, 0.4], 0.05), 0.05);
    let mut coat = Coat::new(block.clone(), Base::PAINT);
    let there: Vec<u32> = (0..block.spots.len())
        .filter(|&i| block.spots[i].area > 0. && side(block.spots[i].out))
        .map(|i| i as u32)
        .collect();
    let area = |i: u32| f64::from(block.spots[i as usize].area);
    for &i in &there {
        coat.put(
            i,
            Stuff::Water,
            (f64::from(kg) * area(i) / block.unit()) as u32,
            1.,
        );
    }
    let wet = |coat: &Coat| -> f64 {
        there
            .iter()
            .map(|&i| f64::from(coat.water(i)) * area(i))
            .sum()
    };
    let (full, dt) = (wet(&coat), 0.5);
    let left = (1..40_000).find(|_| {
        coat.step(motion, air, dt, &mut vec![]);
        wet(&coat) < 0.1 * full
    });
    dt * f64::from(left.expect("it dries within hours"))
}

/// No clock says when a thing is dry. That follows from how much water sticks to it, from the
/// air that gets there and from the sun on that side.
#[test]
fn a_side_dries_by_its_water_its_air_and_its_sun() {
    let still = Motion::default();
    let shade = Air {
        celsius: 16.,
        ..Air::default()
    };
    let ahead = |out: [f32; 3]| out[0] > 0.9;
    let behind = |out: [f32; 3]| out[0] < -0.9;
    let along = |out: [f32; 3]| out[2] > 0.9;
    let on_top = |out: [f32; 3]| out[1] > 0.9;
    // So little that nothing runs or blows off.
    let kg = 0.012;
    let calm = dries_in(kg, &still, &shade, along);
    // A little less than half as long, since the paint cools down only as it dries.
    let half = dries_in(0.5 * kg, &still, &shade, along);
    assert!(
        (0.3..0.6).contains(&(half / calm)),
        "half of it takes {half} s, not {calm} s"
    );

    let drive = Motion {
        velocity: [14., 0., 0.],
        ..Motion::default()
    };
    let [front, side, back] = [
        dries_in(kg, &drive, &shade, ahead),
        dries_in(kg, &drive, &shade, along),
        dries_in(kg, &drive, &shade, behind),
    ];
    assert!(
        side < 0.2 * calm,
        "{side} s at 50 km/h and {calm} s at rest"
    );
    assert!(
        (0.8..1.25).contains(&(front / side)),
        "{front} s ahead, {side} s beside"
    );
    assert!(back > 1.5 * side, "{back} s in the lee, {side} s beside");

    let noon = Air {
        sun: Sunshine {
            toward: [0.6, 0.8, 0.],
            beam: 900.,
        },
        ..shade
    };
    let [sunny, dark] = [
        dries_in(kg, &still, &noon, on_top),
        dries_in(kg, &still, &noon, behind),
    ];
    // Paint takes up 430 W/m² of the sun on this side, and a kilogram needs 2.46 MJ. Some of
    // the heat goes into the paint and back into the air.
    let takes = 900. * 0.8 * f64::from(Base::PAINT.takes);
    let least = 0.9 * f64::from(kg) * 2.46e6 / takes;
    assert!(
        (least..5. * least).contains(&sunny) && sunny < 0.25 * calm,
        "{sunny} s in the sun, {least} s by its heat alone, {calm} s in the shade"
    );
    assert!(
        (0.7..1.1).contains(&(dark / calm)),
        "{dark} s on the side in the shade, not {calm} s"
    );
    println!(
        "{kg} kg/m²: {calm} s at rest, {front} {side} {back} s at 50 km/h, {sunny} s in the sun"
    );
}

/// A ledge stands in the wind on a flat top, in the middle of a patch. Behind it a film stays
/// longer than ahead of it. The whole patch dried as fast as its best place.
#[test]
fn a_film_stays_longer_behind_a_ledge_in_the_same_patch() {
    // With the ledge at `x`: the surface, and the spots ahead of it and behind it that lie in
    // one patch.
    let with_ledge = |x: f32| {
        let mut mesh = Mesh::block([0.8, 0.2, 0.8], 0.05);
        let ledge = Mesh::block([0.04, 0.3, 0.8], 0.05);
        let first = mesh.corners.len() as u32;
        let up = |p: [f32; 3]| [p[0] + x, p[1] + 0.25, p[2]];
        mesh.corners.extend(ledge.corners.into_iter().map(up));
        mesh.normals.extend(ledge.normals);
        let after = |t: [u32; 3]| t.map(|i| i + first);
        mesh.triangles
            .extend(ledge.triangles.into_iter().map(after));
        let block = surface(&mesh, 0.05);
        let beside = |from: f32, to: f32| -> Vec<usize> {
            let there = |i: &usize| {
                let s = &block.spots[*i];
                s.area > 0.
                    && s.out[1] > 0.9
                    && (s.at[1] - 0.1).abs() < 0.02
                    && s.at[2].abs() < 0.3
                    && (from..to).contains(&(s.at[0] - x))
            };
            (0..block.spots.len()).filter(there).collect()
        };
        let [ahead, behind] = [beside(0.04, 0.2), beside(-0.2, -0.04)];
        let patches = |spots: &[usize]| spots.iter().map(|i| i / TEXELS).collect::<Vec<_>>();
        let [a, b] = [patches(&ahead), patches(&behind)];
        let both = |spots: Vec<usize>| -> Vec<usize> {
            let shared = |i: &usize| a.contains(&(i / TEXELS)) && b.contains(&(i / TEXELS));
            spots.into_iter().filter(shared).collect()
        };
        let sides = [both(ahead), both(behind)];
        sides.iter().all(|s| s.len() > 3).then_some((block, sides))
    };
    let places = (-6..=6).map(|k| 0.04 * k as f32);
    let (block, [ahead, behind]) = places
        .filter_map(with_ledge)
        .max_by_key(|(_, [a, b])| a.len().min(b.len()))
        .expect("a patch with the ledge in it");

    let mut coat = Coat::new(block.clone(), Base::PAINT);
    for &i in ahead.iter().chain(&behind) {
        let water = 0.012 * f64::from(block.spots[i].area) / block.unit();
        coat.put(i as u32, Stuff::Water, water as u32, 1.);
    }
    let drive = Motion {
        velocity: [14., 0., 0.],
        ..Motion::default()
    };
    let mean = |coat: &Coat, spots: &[usize]| {
        spots.iter().map(|&i| coat.water(i as u32)).sum::<f32>() / spots.len() as f32
    };
    let full = mean(&coat, &ahead);
    let dries = (0..4000).any(|_| {
        coat.step(&drive, &Air::default(), 0.25, &mut vec![]);
        mean(&coat, &ahead) < 0.4 * full
    });
    let [left, lee] = [mean(&coat, &ahead), mean(&coat, &behind)];
    assert!(dries, "{left} of {full} kg/m² are left ahead of the ledge");
    assert!(
        lee > 0.55 * full && lee < 1.01 * full,
        "{lee} kg/m² behind the ledge, {left} ahead of it, {full} at first"
    );
}

/// A dusty side in the shade has nothing left to do. When the object turns it into the sun, it
/// begins to warm up then. It took all the time in the shade for time in the sun, and was as
/// hot at once as if it had stood there for half an hour. That showed on whatever does not
/// sleep as a whole, here for something in the air that weighs nothing.
#[test]
fn a_side_that_turns_into_the_sun_warms_from_then_on() {
    let block = surface(&Mesh::block([0.4, 0.4, 0.4], 0.05), 0.05);
    let there: Vec<u32> = (0..block.spots.len())
        .filter(|&i| block.spots[i].area > 0. && block.spots[i].out[0] > 0.9)
        .map(|i| i as u32)
        .collect();
    let dust = [Cloud {
        stuff: Stuff::Dirt,
        density: 0.,
        velocity: [0.; 3],
        piece: 0.,
    }];
    let noon = Air {
        celsius: 16.,
        sun: Sunshine {
            toward: [1., 0., 0.],
            beam: 900.,
        },
        clouds: &dust,
        ..Air::default()
    };
    let into = Motion::default();
    let away = Motion {
        turn: turn([0., 1., 0.], std::f64::consts::PI),
        ..Motion::default()
    };
    // So many seconds in the shade, then so many in the sun. How long half of a film takes that
    // falls on the dust then.
    let dries = |shade: i32, sun: i32| {
        let mut coat = Coat::new(block.clone(), Base::PAINT);
        let mut gone = vec![];
        let put = |coat: &mut Coat, stuff, kg: f64| {
            for &i in &there {
                let steps = kg * f64::from(block.spots[i as usize].area) / block.unit();
                coat.put(i, stuff, steps as u32, 1.);
            }
        };
        put(&mut coat, Stuff::Dirt, 0.03);
        for (motion, seconds) in [(&away, shade), (&into, sun)] {
            (0..seconds).for_each(|_| coat.step(motion, &noon, 1., &mut gone));
        }
        put(&mut coat, Stuff::Water, 0.012);
        let wet = |coat: &Coat| -> f32 { there.iter().map(|&i| coat.water(i)).sum() };
        let full = wet(&coat);
        let ticks = (1..20_000).find(|_| {
            coat.step(&into, &noon, 0.25, &mut gone);
            wet(&coat) < 0.5 * full
        });
        0.25 * f64::from(ticks.expect("it dries"))
    };
    let [turned, new, long] = [dries(1800, 5), dries(0, 5), dries(0, 1800)];
    assert!(
        new > 1.1 * long,
        "half of a film takes {new} s on a cold side and {long} s on a warm one"
    );
    assert!(
        (0.95..1.05).contains(&(turned / new)),
        "it takes {turned} s on a side that just turned into the sun, {new} s on a cold one"
    );
}

/// A dusty block sleeps. It turns by five degrees, which moves none of the dust. The sun comes
/// from elsewhere then for its sides, so it has to look, and without a sun it sleeps on.
#[test]
fn a_sleeping_coat_notices_that_it_turned_in_the_sun() {
    let block = surface(&Mesh::block([0.4, 0.4, 0.4], 0.05), 0.05);
    for (beam, sleeps) in [(900., false), (0., true)] {
        let air = Air {
            sun: Sunshine {
                toward: [0., 0.6, 0.8],
                beam,
            },
            ..Air::default()
        };
        let mut coat = Coat::new(block.clone(), Base::PAINT);
        for i in (0..block.spots.len()).filter(|&i| block.spots[i].out[1] > 0.9) {
            let steps = 0.02 * f64::from(block.spots[i].area) / block.unit();
            coat.put(i as u32, Stuff::Dirt, steps as u32, 1.);
        }
        let at = |degrees: f64| Motion {
            turn: turn([0., 1., 0.], degrees.to_radians()),
            ..Motion::default()
        };
        for _ in 0..3600 {
            coat.step(&at(0.), &air, 1., &mut vec![]);
        }
        assert!(coat.is_calm(&at(0.), &air, 0.1), "it does not sleep");
        assert!(coat.is_calm(&at(1.), &air, 0.1), "one degree wakes it");
        assert_eq!(
            coat.is_calm(&at(5.), &air, 0.1),
            sleeps,
            "five degrees in a sun of {beam} W/m²"
        );
    }
}

/// tune(), heat(), and wet_pinned() must settle prior sleep under the old
/// settings before changing drying rate, heater, or computing a top-up.
#[test]
fn tune_heat_and_wet_pinned_settle_sleep_before_acting() {
    let surf = surface(&Mesh::block([0.2, 0.04, 0.2], 0.04), 0.02);
    let spot = surf
        .spots
        .iter()
        .position(|s| s.area > 0. && s.out[1] > 0.99)
        .expect("top spot") as u32;
    let dt = 1. / 60.;
    let calm = Motion::default();
    let air = Air {
        celsius: 15.,
        humidity: 0.5,
        wind: [10., 0., 0.],
        ..Air::default()
    };
    let area = f64::from(surf.spots[spot as usize].area);
    let unit = surf.unit();
    let per = (unit / area) as f32;

    // A: raising habits.dries from 0 to 100 after sleeping 1 s must not backdate drying.
    let mut coat_a = Coat::new(surf.clone(), Base::PAINT);
    let mut no_dry = *coat_a.habits();
    no_dry.dries = 0.;
    coat_a.tune(&Base::PAINT, &no_dry);
    let ten_g = (0.010 * area / unit).round() as u32;
    assert_eq!(coat_a.put(spot, Stuff::Water, ten_g, 1.), 0);
    let mut gone = Vec::new();
    for _ in 0..180 {
        coat_a.step(&calm, &air, dt, &mut gone);
        if coat_a.is_calm(&calm, &air, dt) {
            break;
        }
    }
    assert!(coat_a.is_calm(&calm, &air, dt));
    for _ in 0..60 {
        coat_a.step(&calm, &air, dt, &mut gone);
    }
    let before_a = coat_a.water(spot);
    let mut fast_dry = no_dry;
    fast_dry.dries = 100.;
    coat_a.tune(&Base::PAINT, &fast_dry);
    let after_a = coat_a.water(spot);
    assert!(
        after_a > 0.95 * before_a,
        "tune(dries 0->100) backdated drying during sleep: before={:.3}, after={:.3} g/m²",
        before_a * 1e3,
        after_a * 1e3,
    );

    // B: turning on a hot heater after sleeping must not backdate heated evaporation.
    let mut coat_b = Coat::new(surf.clone(), Base::PAINT);
    let mut coat_b_ref = Coat::new(surf.clone(), Base::PAINT);
    let fifty_g = (0.050 * area / unit).round() as u32;
    assert_eq!(coat_b.put(spot, Stuff::Water, fifty_g, 1.), 0);
    assert_eq!(coat_b_ref.put(spot, Stuff::Water, fifty_g, 1.), 0);
    for _ in 0..180 {
        coat_b.step(&calm, &air, dt, &mut gone);
        coat_b_ref.step(&calm, &air, dt, &mut gone);
        if coat_b.is_calm(&calm, &air, dt) {
            break;
        }
    }
    assert!(coat_b.is_calm(&calm, &air, dt));
    for _ in 0..60 {
        if !coat_b.is_calm(&calm, &air, dt) {
            break;
        }
        coat_b.step(&calm, &air, dt, &mut gone);
        coat_b_ref.step(&calm, &air, dt, &mut gone);
    }
    let at = surf.spots[spot as usize].at;
    let hot = Some(Heater {
        at,
        radius: 1.,
        flux: 5000.,
    });
    coat_b.heat(hot);
    // Wake reference coat BEFORE installing the heater so both share identical post-wake heater.
    coat_b_ref.put(spot, Stuff::Water, 1, 1.);
    coat_b_ref.take(spot, Stuff::Water, 1);
    coat_b_ref.heat(hot);
    for _ in 0..10 {
        coat_b.step(&calm, &air, dt, &mut gone);
        coat_b_ref.step(&calm, &air, dt, &mut gone);
    }
    assert_eq!(
        coat_b.dried(),
        coat_b_ref.dried(),
        "heat() backdated heater warmth onto prior unheated sleep (dried {} vs {})",
        coat_b.dried(),
        coat_b_ref.dried(),
    );

    // C: wet_pinned top-up after sleeping must compute shortfall after settling sleep drying.
    let mut coat_c = Coat::new(surf.clone(), Base::PAINT);
    let init = (0.010 * area / unit).round() as u32;
    assert_eq!(coat_c.put(spot, Stuff::Water, init, 1.), 0);
    for _ in 0..180 {
        coat_c.step(&calm, &air, dt, &mut gone);
        if coat_c.is_calm(&calm, &air, dt) {
            break;
        }
    }
    assert!(coat_c.is_calm(&calm, &air, dt));
    for _ in 0..60 {
        if !coat_c.is_calm(&calm, &air, dt) {
            break;
        }
        coat_c.step(&calm, &air, dt, &mut gone);
    }
    let holds = Base::PAINT.beads * coat_c.habits().beads * surf.uneven[spot as usize];
    let added = coat_c.wet_pinned(spot, 100_000);
    assert!(added > 0 && coat_c.is_spot_beaded(spot));
    let actual = coat_c.water(spot);
    assert!(
        actual >= holds - 1.5 * per,
        "wet_pinned marked beaded short of holds after sleep: actual={:.4}, holds={:.4} g/m² (short by {:.1} steps)",
        actual * 1e3,
        holds * 1e3,
        (holds - actual) / per,
    );
}
