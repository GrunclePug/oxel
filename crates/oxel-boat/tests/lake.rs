//! The boat on the water of a world.
use glam::DVec3;
use oxel_boat::{Boat, Controls, race::Racing};
use oxel_ground::{
    Column, Controls as Pedals, Domain, Location,
    systems::params::{Board, Kind, Order, Value},
};

const TICK: f64 = 1. / 60.;

fn sand(height: f64) -> Column {
    Column {
        height,
        soil: [0., 0.6, 0., 0.],
        water_level: Some(0.),
        moisture: 0.3,
        ..Column::default()
    }
}
/// A lake of one depth without a shore.
fn lake(depth: f64) -> Domain {
    Domain::new_empty(move |_: [f64; 2]| sand(-depth))
}
fn run(
    world: &mut Domain,
    boat: &mut Boat,
    seconds: f64,
    controls: Controls,
    mut watch: impl FnMut(&Boat),
) {
    boat.controls = controls;
    for _ in 0..(seconds / TICK).round() as usize {
        let at = boat.pose().at;
        world.step_among(TICK, Pedals::default(), Some(at), &mut [boat]);
        watch(boat);
    }
}

fn say(what: &str, boat: &Boat) {
    let (p, g) = (boat.pose(), boat.gauges());
    let [x, y, z] = p.at.relative_to(Location::ZERO);
    println!(
        "{what:>12}: at {x:7.1} {y:6.3} {z:7.1}  {:5.2} m/s  trim {:5.2}  heel {:5.2}  draught {:.3}  under keel {:.3}  {:4.0} rpm  air {:.2}  {}",
        g.speed,
        g.trim,
        g.heel,
        g.draught,
        g.clearance,
        g.rpm,
        g.air,
        if g.aground { "aground" } else { "" }
    );
}
const IDLE: Controls = Controls {
    throttle: 0.,
    wheel: 0.,
    tilt: 0.,
    off: false,
};
const AHEAD: Controls = Controls {
    throttle: 1.,
    ..IDLE
};

fn tune(boat: &mut Boat, path: &str, value: f64) {
    let order = Order::Set(path.into(), Value::Number(value));
    assert!(order.obey(boat).is_empty());
}

/// Two engines grow up to those that are sold. Then more of them hang there, each with its
/// weight, and the boat floats with them at any power.
#[test]
fn much_more_power_hangs_more_engines_of_real_size_on_it() {
    let mut last = (0, 0., 0.);
    for (total, count) in [(220e3, 2), (900e3, 2), (1.1e6, 3), (2.2e6, 5), (10e6, 6)] {
        let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
        run(&mut world, &mut boat, 1., IDLE, |_| {});
        tune(&mut boat, "hull/burden of larger engines", 1.);
        tune(&mut boat, "engine/total power", total);
        run(&mut world, &mut boat, 8., IDLE, |_| {});
        say(&format!("{:.0} kW", total / 1e3), &boat);
        let (v, g) = (&boat.vessel, boat.gauges());
        assert_eq!(v.drives.len(), count);
        // As a length, the largest one is a third more than the F150.
        assert!(v.drives.iter().all(|d| (1. ..1.4).contains(&d.size)));
        for pair in v.drives.windows(2) {
            let (apart, size) = (pair[0].pivot.x - pair[1].pivot.x, pair[0].size);
            assert!(apart > (0.486 * size).max(pair[0].prop.diameter));
        }
        let weight = v.drives.iter().map(|d| d.mount.weight).sum::<f64>();
        assert!(v.body.mass > 3239. + weight, "{} kg", v.body.mass);
        assert!(count >= last.0 && weight >= last.1 && g.draught > last.2 - 0.005);
        assert!(g.aboard < 0.02 && (0. ..5.).contains(&g.trim), "{g:?}");
        last = (count, weight, g.draught);
    }
}

/// Whatever somebody turns to its ends at once, no weight comes out of nothing, and the boat
/// lies on the water like one.
#[test]
fn engines_and_ballast_weigh_what_they_can() {
    let ends = [
        ("hull/mass without engines", [500., 20e3]),
        ("hull/ballast, ahead", [4., 9.5]),
        ("hull/centre without engines, ahead", [1., 8.]),
        ("mount/weight", [20., 2000.]),
    ];
    for total in [10e3, 2.2e6] {
        for which in 0..1usize << ends.len() {
            let mut boat = Boat::landing_craft(Location::ZERO, 0.);
            tune(&mut boat, "hull/burden of larger engines", 1.);
            tune(&mut boat, "engine/total power", total);
            let value = |i: usize| ends[i].1[(which >> i) & 1];
            (0..ends.len()).for_each(|i| tune(&mut boat, ends[i].0, value(i)));
            boat.place(Location::ZERO, 0.);
            let v = &boat.vessel;
            let engines = v.drives.iter().map(|d| d.mount.weight).sum::<f64>();
            let ballast = v.body.mass - value(0) - engines;
            assert!(
                (-1e-6..=engines).contains(&ballast),
                "{ballast} kg of ballast"
            );
            assert!((-1. ..9.5).contains(&v.centre.z), "centre at {}", v.centre);
            // No body turns harder about one axis than its mass near the others allows.
            let i = v.body.inertia;
            assert!(i.min_element() > 0. && i.y < i.x + i.z, "{i}");
        }
    }
}

/// Runs straight ahead at full throttle, in the waves that it makes itself, and then turns.
/// How far it leans into the turn and over its outer side, and how far it gets round, degrees.
fn turns(total: f64, [waiting, straight, turning]: [f64; 3], wheel: f64) -> [f64; 3] {
    let mut world = lake(6.);
    let mut boat = Racing::new(Boat::landing_craft(Location::ZERO, 0.));
    tune(&mut boat.boat, "engine/total power", total);
    let mut all = [0f64; 3];
    let mut steady = [0.; 4];
    for (seconds, throttle, wheel) in [
        (waiting, 0., wheel),
        (straight, 1., 0.),
        (turning, 1., wheel),
    ] {
        boat.boat.controls = Controls {
            throttle,
            wheel,
            ..IDLE
        };
        for i in 0..(seconds / TICK).round() as usize {
            let at = boat.boat.pose().at;
            let from = boat.boat.vessel.ahead();
            world.step_among(TICK, Pedals::default(), Some(at), &mut [&mut boat]);
            let heel = boat.boat.gauges().heel * wheel.signum();
            let to = boat.boat.vessel.ahead();
            let turned = from
                .cross(to)
                .y
                .atan2(from.x * to.x + from.z * to.z)
                .to_degrees();
            all[0] = all[0].max(-heel);
            all[1] = all[1].max(heel);
            if wheel != 0. && throttle > 0. {
                all[2] += turned * wheel.signum();
                if i as f64 * TICK >= 5. {
                    steady[0] -= heel * TICK;
                    steady[1] += turned * wheel.signum();
                    steady[2] += TICK;
                    let velocity = boat.boat.vessel.body.velocity;
                    steady[3] += velocity.x.hypot(velocity.z) * TICK;
                }
            }
        }
    }
    println!("{waiting} s idle, {straight} s ahead at {total} W: in, out, round {all:.1?}");
    if steady[2] > 0. {
        let bank = steady[0] / steady[2];
        let rate = steady[1] / steady[2];
        println!("steady bank {bank:.1}°, heading {rate:.1}°/s");
        assert!((10. ..=25.).contains(&bank));
        assert!(rate > 10.);
        if total > 1e6 {
            // At planing speed expect a circle of order ten hull lengths (see README).
            let lengths = 2. * steady[3] / steady[1].to_radians() / boat.boat.vessel.hull.length();
            assert!(
                (6. ..=15.).contains(&lengths),
                "diameter {lengths:.1} lengths"
            );
        }
    }
    all
}

/// With all the weight of its engines it bounces along, and a turn after 5.7, 5.9 or 6.9 s
/// threw it over its outer side by 25 to 46 degrees, one after 5.5 s did not.
#[test]
fn it_turns_upright_from_several_moments_of_a_bounce() {
    std::thread::scope(|s| {
        for straight in [5.5, 5.7, 5.9, 6.9] {
            s.spawn(move || {
                let [inwards, outwards, _] = turns(1.1e6, [0., straight, 4.], 0.7);
                assert!(outwards < 5. && inwards < 30.);
            });
        }
    });
}

/// Whatever somebody turns to either end of its range and back, the boat stays a boat.
#[test]
fn no_parameter_breaks_it() {
    let mut board = Board::default();
    board.read(&mut Boat::landing_craft(Location::ZERO, 0.));
    assert!(board.rows.len() > 10 && board.astray().next().is_none());
    let mut ends = vec![];
    for row in &board.rows {
        let values: Vec<Value<String>> = match (row.now, row.kind) {
            (_, Kind::Choice(names)) => {
                names.iter().map(|n| Value::Choice(n.to_string())).collect()
            }
            (Value::Switch(on), _) => vec![Value::Switch(!on)],
            _ => row.spec.range.map(Value::Number).into(),
        };
        ends.extend(values.into_iter().map(|end| (row.path.clone(), end)));
    }
    let try_one = |(path, end): &(String, Value<String>)| {
        let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
        let hard = Controls {
            wheel: 0.5,
            ..AHEAD
        };
        let set = Order::Set(path.clone(), end.clone());
        for (order, seconds) in [(set, 3.), (Order::Reset(path.clone()), 0.5)] {
            assert!(order.obey(&mut boat).is_empty());
            run(&mut world, &mut boat, seconds, hard, |_| {});
            let (p, g) = (boat.pose(), boat.gauges());
            assert!(
                p.velocity.length() < 60. && p.at.local[1].abs() < 5. && g.fuel.is_finite(),
                "after {order:?}: {p:?}"
            );
        }
    };
    let next = std::sync::atomic::AtomicUsize::new(0);
    let work = || {
        while let Some(end) = ends.get(next.fetch_add(1, std::sync::atomic::Ordering::Relaxed)) {
            try_one(end);
        }
    };
    std::thread::scope(|s| (0..4).for_each(|_| drop(s.spawn(work))));
}

/// Somebody at full speed pulls the lever all the way back. However long the ticks are,
/// the engines take hold astern and stop it within a few lengths.
#[test]
fn full_astern_stops_it_at_any_rate() {
    let ways = [15., 60., 240.].map(|rate| {
        let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
        run(&mut world, &mut boat, 10., AHEAD, |_| {});
        let from = boat.pose().at;
        boat.controls.throttle = -1.;
        let mut seconds = 0.;
        while boat.gauges().speed > 0. && seconds < 20. {
            let at = boat.pose().at;
            world.step_among(1. / rate, Pedals::default(), Some(at), &mut [&mut boat]);
            assert!(!boat.gauges().stalled, "stalled after {seconds} s");
            seconds += 1. / rate;
        }
        let way = DVec3::from(boat.pose().at.relative_to(from)).length();
        println!("{rate} ticks a second: stops in {seconds:.1} s and {way:.0} m");
        way
    });
    assert!(ways.iter().all(|w| (15. ..60.).contains(w)), "{ways:?} m");
    assert!((ways[0] / ways[2] - 1.).abs() < 0.15, "{ways:?} m");
}

/// Whoever follows the water behind the blades gets just what the boat felt.
#[test]
fn the_race_gets_all_that_the_blades_felt() {
    let mut world = lake(4.);
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    run(&mut world, &mut boat, 3., AHEAD, |_| {});
    let (mut taken, mut thrust) = (DVec3::ZERO, 0.);
    let mut turn: Vec<f64> = boat.blades().iter().map(|b| b.turn).collect();
    run(&mut world, &mut boat, 1., AHEAD, |b| {
        for (b, turn) in b.blades().iter().zip(&mut turn) {
            thrust += b.sections.iter().map(|s| s.load[0] * s.dr).sum::<f64>() * b.count as f64;
            assert!((b.turn - b.spin * TICK - *turn).abs() < 1e-9);
            *turn = b.turn;
        }
    });
    boat.controls = AHEAD;
    for _ in 0..60 {
        let at = boat.pose().at;
        world.step_among(TICK, Pedals::default(), Some(at), &mut [&mut boat]);
        taken += boat.take_race().iter().map(|r| r.1).sum::<DVec3>();
    }
    let push = 2. * boat.vessel.drives[0].thrust;
    println!(
        "{thrust} N s of thrust in a second, {taken} N s on the water in the next, {push} N now"
    );
    // The legs drag some of it along.
    assert!(
        (thrust / push - 1.).abs() < 0.15,
        "{thrust} N s, but the shafts push {push} N"
    );
    assert!(-taken.z > 0.75 * push && -taken.z < push, "{taken}");
}

/// Mean layers of foam in the first four metres behind the transom at 4 m/s, and then at
/// full throttle, for a boat whose race somebody else follows.
fn foam_at_the_stern(rate: f64) -> [f64; 2] {
    let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
    [0.35, 1.].map(|throttle| {
        for _ in 0..(10. * rate) as usize {
            boat.controls = Controls { throttle, ..IDLE };
            let at = boat.pose().at;
            world.step_among(1. / rate, Pedals::default(), Some(at), &mut [&mut boat]);
            boat.take_race();
        }
        let hub = boat.blades()[0].hub;
        let look =
            |i: u32| hub.translated([f64::from(i % 32) / 8. - 1.45, 0., -f64::from(i / 32) / 8.]);
        let layers = (0..32 * 32)
            .map(|i| f64::from(world.foam().at(look(i))[0]))
            .sum::<f64>()
            / 1024.;
        println!(
            "{rate} ticks a second, {:.1} m/s: {layers:.3} layers",
            boat.gauges().speed
        );
        layers
    })
}
/// Slow, or in short ticks, no line across the hull tears much in one of them. And at full
/// speed the water from below the hull comes out behind it all white.
#[test]
fn the_stern_leaves_foam_at_any_speed_and_rate() {
    let all = [30., 60., 240.].map(foam_at_the_stern);
    for [slow, fast] in all {
        assert!(
            (0.05..0.2).contains(&slow) && fast > 0.5,
            "{slow} and {fast} layers"
        );
        let [a, b] = all[1];
        assert!(
            (slow / a - 1.).abs() < 0.1 && (fast / b - 1.).abs() < 0.1,
            "{all:.3?}"
        );
    }
}

/// What the hull throws comes from the lake and goes back to it, over deep
/// water, over the shallows and onto the beach.
#[test]
fn spray_takes_no_water_and_adds_none() {
    let mut world = Domain::new_empty(|[_, z]: [f64; 2]| sand((z / 14. - 9.).clamp(-5., 2.)));
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    run(&mut world, &mut boat, 1., IDLE, |_| {});
    let before = world.inventory().water_equivalent_m3();
    let (mut aloft, mut off) = (0f64, 0f64);
    for _ in 0..24 {
        run(&mut world, &mut boat, 0.5, AHEAD, |_| {});
        let i = world.inventory();
        aloft = aloft.max(world.particles().iter().filter(|p| p.water).count() as f64);
        off = off.max((i.water_equivalent_m3() - before).abs());
    }
    say("beached", &boat);
    println!("{aloft} drops at once, {off:.2e} m3 astray");
    assert!(aloft > 300., "{aloft} drops at most");
    assert!(off < 1e-9, "{off} m3 of water astray");
}

/// The hull throws as much water however long the ticks are.
#[test]
fn spray_is_the_same_at_any_rate() {
    let litres = [30., 60., 240.].map(|rate| {
        let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
        boat.controls = AHEAD;
        let (mut sum, ticks) = (0., (8. * rate) as usize);
        for n in 0..ticks {
            let at = boat.pose().at;
            world.step_among(1. / rate, Pedals::default(), Some(at), &mut [&mut boat]);
            if n >= ticks / 2 {
                let water = world.particles().iter().filter(|p| p.water && !p.haze);
                sum += water.map(|p| f64::from(p.radius).powi(3)).sum::<f64>();
            }
        }
        4e3 / 3. * std::f64::consts::PI * sum / (ticks - ticks / 2) as f64
    });
    assert!(
        litres.iter().all(|d| (d / litres[1] - 1.).abs() < 0.2),
        "{litres:.1?} litres aloft"
    );
}

#[test]
fn double_power_lands_after_being_thrown_clear() {
    let (mut world, mut boat) = (lake(12.), Boat::landing_craft(Location::ZERO, 0.));
    tune(&mut boat, "engine/total power", 4.4e6);
    run(&mut world, &mut boat, 5. * TICK, IDLE, |_| {});
    run(&mut world, &mut boat, 5. - 5. * TICK, AHEAD, |b| {
        let v = &b.vessel;
        let speed = 3.6 * v.body.velocity.x.hypot(v.body.velocity.z);
        assert!(v.wet.keel > 0. || speed > 100., "airborne at {speed} km/h");
    });
    assert!(boat.vessel.speed() > 25. && boat.vessel.wet.keel > 0.);
    for _ in 0..2 {
        boat.shove(&[0., 3. * boat.vessel.mass(), 0., 0., 0., 0.]);
        run(&mut world, &mut boat, TICK, AHEAD, |_| {});
    }
    let mut clear = false;
    let mut landed = false;
    run(&mut world, &mut boat, 5., AHEAD, |b| {
        let v = &b.vessel;
        clear |= v.wet.keel == 0.;
        landed |= clear && v.wet.keel > 0.;
        assert!(v.body.velocity.length() < 60. && v.body.spin.length() < 4.);
        assert!(v.body.turn.is_normalized() && v.heel().abs() < 30.);
    });
    assert!(landed && boat.vessel.wet.keel > 0.);
    assert!(boat.vessel.speed() > 25. && boat.vessel.body.velocity.y.abs() < 2.);
}
