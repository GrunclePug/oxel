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
#[test]
fn the_lake_rests_with_the_boat_and_wakes_when_it_leaves() {
    // At 2 m the propellers stir the columns. In deeper water the boat
    // carries its wake on a separate patch.
    let (mut world, mut boat) = (lake(2.), Boat::landing_craft(Location::ZERO, 0.));
    run(&mut world, &mut boat, 10., IDLE, |_| {});
    let d = world.diagnostics();
    assert_eq!((d.dynamic_tiles, d.substeps, d.water_cells), (0, 0, 0));
    run(&mut world, &mut boat, 1., AHEAD, |_| {});
    assert!(world.diagnostics().water_cells > 0);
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

/// Someone jumps aboard at the side. The boat rocks and calms down, as deep as it
/// lay before.
#[test]
fn it_rocks_and_calms_down() {
    let mut world = lake(3.);
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    run(&mut world, &mut boat, 4., IDLE, |_| {});
    say("floats", &boat);
    assert!(boat.rests(), "the boat is still awake");
    assert_eq!(boat.pose().velocity, DVec3::ZERO);
    assert_eq!(boat.pose().spin, DVec3::ZERO);
    let settled = boat.pose();
    for _ in 0..30 {
        boat.shove(&[0.; 6]);
        run(&mut world, &mut boat, TICK, IDLE, |_| {});
        assert!(boat.rests());
        assert_eq!(boat.pose(), settled);
    }
    let (from, before) = (boat.pose(), boat.gauges());
    assert!(
        before.speed.abs() < 2e-3 && before.heel.abs() < 0.05,
        "{before:?}"
    );
    boat.push(
        from.place(DVec3::new(1.2, 0.5, 4.)),
        DVec3::new(0., -500., 0.),
    );
    assert!(!boat.rests());
    let mut most = 0f64;
    run(&mut world, &mut boat, 60., IDLE, |b| {
        most = most.max(b.gauges().heel.abs())
    });
    say("rocked", &boat);
    let (to, after) = (boat.pose(), boat.gauges());
    assert!(most > 0.3, "heels {most} degrees at most");
    assert!(
        to.velocity.length() < 0.02 && to.spin.length() < 0.03,
        "still moves with {} and {}",
        to.velocity,
        to.spin
    );
    assert!(
        (after.draught - before.draught).abs() < 4e-3,
        "{} then {} m deep",
        before.draught,
        after.draught
    );
}

fn tune(boat: &mut Boat, path: &str, value: f64) {
    let order = Order::Set(path.into(), Value::Number(value));
    assert!(order.obey(boat).is_empty());
}

/// Somebody turns the power up under way. The boat goes on from where it is, and the
/// more power it has, the harder it pulls and the faster it gets.
#[test]
fn more_power_makes_it_faster_from_where_it_is() {
    let speeds = [220e3, 440e3, 880e3].map(|power| {
        let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
        run(&mut world, &mut boat, 3., AHEAD, |_| {});
        let before = (boat.pose(), boat.gauges());
        tune(&mut boat, "engine/total power", power);
        run(&mut world, &mut boat, TICK, AHEAD, |_| {});
        let jump = boat.pose().at.relative_to(before.0.at);
        let way = DVec3::from(jump).length() - before.1.speed * TICK;
        assert!(way.abs() < 0.02, "it jumps by {way} m at {power} W");
        assert!(boat.gauges().rpm > 0.6 * before.1.rpm);
        run(&mut world, &mut boat, 5., AHEAD, |_| {});
        say(&format!("{:.0} kW", power / 1e3), &boat);
        boat.gauges().speed
    });
    assert!(
        speeds[1] > 1.15 * speeds[0] && speeds[2] > 1.15 * speeds[1],
        "{speeds:?}"
    );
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

/// Five engines take the boat to twice its speed, and somebody puts the wheel hard over.
#[test]
fn ten_times_the_power_does_not_capsize_it_in_a_turn() {
    let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
    tune(&mut boat, "engine/total power", 2.2e6);
    let place = boat.pose().at;
    boat.place(place, 0.);
    run(&mut world, &mut boat, 10., AHEAD, |_| {});
    say("straight", &boat);
    assert!(boat.gauges().speed > 28.);
    let (mut lean, from) = (0f64, boat.pose().turn);
    let hard = Controls { wheel: 1., ..AHEAD };
    run(&mut world, &mut boat, 8., hard, |b| {
        lean = lean.max(b.gauges().heel.abs());
    });
    say("turns", &boat);
    assert!(lean < 35., "leans {lean} degrees");
    let turned = from.angle_between(boat.pose().turn).to_degrees();
    assert!(turned > 60., "turned by {turned} degrees only");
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
fn turns_upright(total: f64, wheel: f64) {
    let [inwards, outwards, round] = turns(total, [0., 7., 20.], wheel);
    assert!(outwards < 5. && inwards < 30. && round > 180.);
}
#[test]
fn it_turns_upright_as_made() {
    turns_upright(220e3, 1.);
}
/// Three engines, as somebody saved them.
#[test]
fn it_turns_upright_with_a_saved_power() {
    turns_upright(1.165e6, -1.);
}
#[test]
fn it_turns_upright_with_ten_times_the_power() {
    turns_upright(2.2e6, 1.);
}

#[test]
fn it_stays_upright_when_starting_at_full_throttle_in_a_turn() {
    for (power, wheel, waiting) in [
        (2.2e6, 0.5, 0.),
        (4.4e6, 1., 0.),
        (10e6, 1., 0.),
        (10e6, 1., 1.),
    ] {
        let [inwards, outwards, round] = turns(power, [waiting, 0., 4.5], wheel);
        assert!(
            outwards <= 25. && inwards <= 25.,
            "{power} W at wheel {wheel} after waiting {waiting} s: leans {outwards:.1}° outwards, {inwards:.1}° inwards"
        );
        // Check that the easing leaves steering during the launch. The steady-turn
        // tests above measure how well the boat comes round once it is under way.
        assert!(
            round > 10.,
            "{power} W at wheel {wheel}: turns only {round:.1}°"
        );
    }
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

#[test]
fn it_planes_leans_into_a_turn_and_backs() {
    let mut world = lake(4.);
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    let mut bow = 0f64;
    run(&mut world, &mut boat, 20., AHEAD, |b| {
        bow = bow.max(b.gauges().trim)
    });
    say("planes", &boat);
    let g = boat.gauges();
    let [x, _, z] = boat.pose().at.relative_to(Location::ZERO);
    assert!(
        (14. ..20.).contains(&g.speed) && (1. ..4.5).contains(&g.trim),
        "{g:?}"
    );
    assert!(bow > g.trim + 1., "the bow never rose over the hump: {bow}");
    assert!(x.abs() < 1. && z > 180., "ran to {x}, {z}");
    let mut lean = 0f64;
    run(
        &mut world,
        &mut boat,
        5.,
        Controls { wheel: 1., ..AHEAD },
        |b| lean = lean.min(b.gauges().heel),
    );
    say("turns", &boat);
    assert!((-25. ..-5.).contains(&lean), "leans {lean} degrees");
    assert!(
        boat.pose().at.relative_to(Location::ZERO)[0] > x + 10.,
        "a positive wheel turns to port"
    );
    run(
        &mut world,
        &mut boat,
        10.,
        Controls {
            throttle: -1.,
            ..IDLE
        },
        |_| {},
    );
    say("backs", &boat);
    assert!(
        (-8. ..-1.).contains(&boat.gauges().speed),
        "{:?}",
        boat.gauges()
    );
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

/// Out of gear for a moment at full speed, the engines take the boat ahead again at once.
#[test]
fn it_goes_on_ahead_at_any_speed() {
    let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
    run(&mut world, &mut boat, 14., AHEAD, |_| {});
    run(&mut world, &mut boat, 0.5, IDLE, |_| {});
    let before = boat.gauges();
    run(&mut world, &mut boat, 2., AHEAD, |_| {});
    let g = boat.gauges();
    assert!(before.gear == 0. && g.gear == 1. && !g.stalled, "{g:?}");
    assert!(g.speed > before.speed, "{before:?}, then {g:?}");
}

/// Its centre of mass moves in a turn, and no other point of it jumps.
#[test]
fn a_shifted_load_jolts_nothing() {
    let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
    let hard = Controls { wheel: 1., ..AHEAD };
    run(&mut world, &mut boat, 8., hard, |_| {});
    let stern = |b: &Boat| {
        let p = b.pose();
        p.velocity + p.spin.cross(p.turn * -p.centre)
    };
    let (before, spin) = (stern(&boat), boat.pose().spin.length());
    tune(&mut boat, "hull/centre without engines, ahead", 5.85);
    run(&mut world, &mut boat, TICK, hard, |_| {});
    let jump = (stern(&boat) - before).length();
    assert!(spin > 0.3 && jump < 0.3, "{jump} m/s at {spin} rad/s");
}

/// Out of gear the blades only drag along, at any speed.
#[test]
fn blades_that_turn_freely_push_nothing() {
    let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
    run(&mut world, &mut boat, 10., AHEAD, |_| {});
    run(&mut world, &mut boat, 0.5, IDLE, |_| {});
    run(&mut world, &mut boat, 6., IDLE, |b| {
        for d in &b.vessel.drives {
            let push = d.thrust;
            assert!(push < 50., "{push} N out of gear: {:?}", b.gauges());
        }
    });
}

/// Water on the deck runs out through the holes at the stern, most of all under way with
/// the bow up.
#[test]
fn the_deck_drains() {
    let (mut world, mut boat) = (lake(4.), Boat::landing_craft(Location::ZERO, 0.));
    boat.vessel.wells[0].volume = 0.3;
    run(&mut world, &mut boat, 20., IDLE, |_| {});
    say("drains", &boat);
    let still = boat.vessel.wells[0].volume;
    run(&mut world, &mut boat, 15., AHEAD, |_| {});
    say("planes", &boat);
    let left = boat.vessel.wells[0].volume;
    println!("{still} m3 on deck at rest, {left} under way");
    assert!(still < 0.28 && left < 0.02, "{still}, {left} m3 on deck");
}

/// In open water nobody has to think about the engines, whatever they do with the
/// lever: the gear waits until the shaft has come down.
#[test]
fn water_alone_stalls_no_engine() {
    let mut world = lake(4.);
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    for (seconds, throttle) in [
        (12., 1.),
        (6., -1.),
        (1., 0.),
        (1., 1.),
        (2., -1.),
        (0.3, 0.),
        (3., 0.1),
        (2., -0.1),
        (8., -1.),
        (6., 1.),
        (3., 0.),
        (3., -0.2),
    ] {
        run(
            &mut world,
            &mut boat,
            seconds,
            Controls { throttle, ..IDLE },
            |b| {
                assert!(
                    !b.gauges().stalled,
                    "stalled at {throttle}: {:?}",
                    b.gauges()
                );
            },
        );
        say(&throttle.to_string(), &boat);
    }
}

/// Gently onto a beach of 1 in 8: it stops on the sand and gets off again.
#[test]
fn it_runs_aground_and_backs_off() {
    let mut world = Domain::new_box(
        |[_, z]: [f64; 2]| sand((z / 8. - 2.5).clamp(-2.5, 1.)),
        [[-7., -14.], [7., 30.]],
    );
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    run(
        &mut world,
        &mut boat,
        9.,
        Controls {
            throttle: 0.25,
            ..IDLE
        },
        |_| {},
    );
    say("lands", &boat);
    run(&mut world, &mut boat, 6., IDLE, |_| {});
    say("lies", &boat);
    let g = boat.gauges();
    let bow = boat.pose().at.relative_to(Location::ZERO)[2] + 4.8;
    assert!(g.aground && g.speed.abs() < 0.03, "{g:?}");
    assert!((14. ..24.).contains(&bow), "bow at {bow}, waterline at 20");
    run(
        &mut world,
        &mut boat,
        12.,
        Controls {
            throttle: -0.8,
            ..IDLE
        },
        |_| {},
    );
    say("backs off", &boat);
    assert!(
        !boat.gauges().aground && boat.gauges().speed < 0.05,
        "{:?}",
        boat.gauges()
    );
}

/// Slowly onto a bar that lies a hand's breadth higher than its keel: it strands
/// there, and full astern pulls it off.
#[test]
fn it_strands_on_a_bar_and_comes_off_astern() {
    let bar = |z: f64| -2. + 1.8 * (1. - ((z - 18.) / 9.).powi(2)).max(0.);
    let mut world = Domain::new_box(
        move |[_, z]: [f64; 2]| sand(bar(z)),
        [[-7., -14.], [7., 32.]],
    );
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    run(
        &mut world,
        &mut boat,
        14.,
        Controls {
            throttle: 0.25,
            ..IDLE
        },
        |_| {},
    );
    run(&mut world, &mut boat, 3., IDLE, |_| {});
    say("strands", &boat);
    let there = boat.pose().at.relative_to(Location::ZERO)[2];
    assert!(
        boat.gauges().aground && boat.gauges().speed.abs() < 0.05 && (6. ..24.).contains(&there),
        "{there} {:?}",
        boat.gauges()
    );
    run(
        &mut world,
        &mut boat,
        9.,
        Controls {
            throttle: -1.,
            ..IDLE
        },
        |_| {},
    );
    say("comes off", &boat);
    assert!(
        !boat.gauges().aground && boat.pose().at.relative_to(Location::ZERO)[2] < there - 6.,
        "{:?}",
        boat.gauges()
    );
}

/// Hard onto a beach: the sand kicks the legs up, the keel ploughs in and stops the
/// boat, and once it lies there it costs nothing. A tick may take any time.
#[test]
fn it_slides_up_a_beach_and_rests() {
    let ends = [30., 60., 120.].map(|rate| {
        let mut world = Domain::new_box(
            |[_, z]: [f64; 2]| sand((z / 8. - 2.5).clamp(-2.5, 1.)),
            [[-7., -14.], [7., 30.]],
        );
        let mut boat = Boat::landing_craft(Location::ZERO, 0.);
        let mut kick = 0f64;
        let mut rests = None;
        for i in 0..(24. * rate) as usize {
            let time = i as f64 / rate;
            boat.controls = if time < 4.5 { AHEAD } else { IDLE };
            let at = boat.pose().at;
            world.step_among(1. / rate, Pedals::default(), Some(at), &mut [&mut boat]);
            kick = kick.max(boat.vessel.drives[0].kick[0]);
            if boat.rests() && rests.is_none() {
                rests = Some(time);
            }
        }
        say(&format!("{rate} Hz"), &boat);
        println!("kicked up by {kick:.2}, at rest after {rests:.1?} s");
        assert!(kick > 0.2 && rests.is_some());
        // The ground bears its weight and nothing more.
        assert!(
            (boat.vessel.aground - 1.).abs() < 0.02,
            "{}",
            boat.vessel.aground
        );
        boat.pose().at.relative_to(Location::ZERO)
    });
    assert!((20. ..28.).contains(&ends[2][2]), "{ends:?}");
    // The sand feels the blades at one angle in each tick, and at 30 Hz the boat comes in
    // by 30 cm in one. From four starts it stopped 8 cm further than at 120 Hz on average,
    // give or take 3.
    for (at, off) in ends.iter().zip([0.15, 0.1]) {
        assert!((0..3).all(|k| (at[k] - ends[2][k]).abs() < off), "{ends:?}");
    }
}

/// Its propellers lie buried in dry sand. In gear the engines stall, whatever the
/// throttle, and out of gear they start again.
#[test]
fn blades_do_not_turn_in_sand() {
    let dry = Column {
        height: 0.,
        soil: [0., 1., 0., 0.],
        water_level: None,
        moisture: 0.1,
        ..Column::default()
    };
    let mut world = Domain::new_box(move |_: [f64; 2]| dry, [[-5., -10.], [5., 10.]]);
    let mut at = Location::ZERO;
    at.local[1] = 0.35;
    let mut boat = Boat::landing_craft(at, 0.);
    run(&mut world, &mut boat, 4., IDLE, |_| {});
    say("set down", &boat);
    for throttle in [0.2, 1., -1.] {
        run(
            &mut world,
            &mut boat,
            2.,
            Controls { throttle, ..IDLE },
            |_| {},
        );
        say(&throttle.to_string(), &boat);
        let g = boat.gauges();
        assert!(g.stalled && g.rpm < 1., "{g:?}");
        run(&mut world, &mut boat, 2., IDLE, |_| {});
        assert!(!boat.gauges().stalled, "{:?}", boat.gauges());
    }
}

/// The same drive a long way from the origin of the world, at a place that lies alike on
/// the squares of the waves. A few cells to the side, the wide cells of its waves lie
/// otherwise under the boat, and it goes the same way but for a hand's breadth or so.
#[test]
fn it_is_the_same_boat_far_away() {
    let drive = |cell: [i128; 2]| {
        let from = Location {
            chart: 0,
            cell,
            local: [0.; 3],
        };
        let mut world = lake(3.);
        let mut boat = Boat::landing_craft(from, 0.7);
        run(&mut world, &mut boat, 6., AHEAD, |_| {});
        run(
            &mut world,
            &mut boat,
            4.,
            Controls {
                wheel: -0.6,
                ..AHEAD
            },
            |_| {},
        );
        boat.pose().at.relative_to(from)
    };
    let [a, far, aside] = [[0; 2], [15 << 80, -(15 << 70)], [2, -3]].map(drive);
    assert!(
        (0..3).all(|k| (a[k] - far[k]).abs() < 1e-6),
        "{a:?} and {far:?}"
    );
    assert!(
        (0..3).all(|k| (a[k] - aside[k]).abs() < 0.2),
        "{a:?} and {aside:?}"
    );
}

/// Where the time of a tick goes at full speed, over a kilometre.
#[test]
#[ignore = "a measurement"]
fn cost() {
    let mut world = lake(4.);
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    for part in 0..6 {
        let from = std::time::Instant::now();
        run(&mut world, &mut boat, 8., AHEAD, |_| {});
        let ms = from.elapsed().as_secs_f64() * 1e3 / 480.;
        let (hot, cold, bytes) = world.residency();
        let d = world.diagnostics();
        println!(
            "{part}: {ms:.2} ms a tick, {} drops, {hot} hot tiles, {cold} cold ({} kB), {} active, {} water steps",
            world.particles().len(),
            bytes / 1024,
            d.active_tiles,
            d.substeps
        );
    }
    say("ran", &boat);
    for s in world.graph().systems() {
        println!("    {s:?}");
    }
}

/// The waves behind it, by how far. With MAP it leaves the heights there as well, in
/// lines of 361 numbers for 180 m across, one line for every half metre along.
#[test]
#[ignore = "a measurement"]
fn waves_behind_it() {
    use std::{env, fmt::Write, fs};
    for (depth, throttle, seconds) in [(4., 1., 24.), (12., 1., 24.), (12., 0.3, 60.)] {
        let mut world = lake(depth);
        let mut boat = Boat::landing_craft(Location::ZERO, 0.);
        run(
            &mut world,
            &mut boat,
            seconds,
            Controls { throttle, ..AHEAD },
            |_| {},
        );
        say("ran", &boat);
        let bow = boat.pose().at;
        let high = |x: f64, back: f64| {
            let at = bow.translated([x, 0., -back]);
            boat.wave(at) + world.swell().at(at).height
        };
        println!("{depth} m deep: {:?} squares", world.swell().len());
        for back in [10., 20., 40., 80., 120., 160., 200.] {
            let across: Vec<[f64; 2]> = (0..720)
                .map(|i| 0.125 * f64::from(i))
                .map(|x| [x, high(x, back)])
                .collect();
            let [top, low] = [1., -1.].map(|s| {
                *across
                    .iter()
                    .max_by(|a, b| (s * a[1]).total_cmp(&(s * b[1])))
                    .unwrap()
            });
            let steep = across
                .windows(2)
                .map(|w| ((w[1][1] - w[0][1]) / 0.125).abs())
                .fold(0., f64::max);
            println!(
                "  {back:4} m behind: {:6.3} m at {:5.1} m, {:6.3} m at {:5.1} m, slopes to {steep:.2}",
                top[1], top[0], low[1], low[0]
            );
        }
        if let Ok(folder) = env::var("MAP") {
            let mut text = String::new();
            for i in 0..500 {
                (0..361).for_each(|k| {
                    write!(
                        text,
                        "{:.4} ",
                        high(0.5 * f64::from(k) - 90., 0.5 * f64::from(i) - 10.)
                    )
                    .unwrap()
                });
                text.push('\n');
            }
            fs::write(format!("{folder}/{depth}-{throttle}.txt"), text).unwrap();
        }
    }
}

/// The foam behind it, by how old it is, at full speed and slowly.
#[test]
#[ignore = "a measurement"]
fn foam_behind_it() {
    for (throttle, seconds) in [(1., 24.), (0.3, 60.)] {
        let mut world = lake(6.);
        let mut boat = oxel_boat::race::Racing::new(Boat::landing_craft(Location::ZERO, 0.));
        boat.boat.controls = Controls { throttle, ..AHEAD };
        for _ in 0..(seconds / TICK).round() as usize {
            let at = boat.boat.pose().at;
            world.step_among(TICK, Pedals::default(), Some(at), &mut [&mut boat]);
        }
        let (at, speed) = (boat.boat.pose().at, boat.boat.gauges().speed);
        let [foam, air] = world.foam().sums();
        println!(
            "{speed:.2} m/s, {} tiles, {foam:.1} m2 of foam, {:.1} l of air",
            world.foam().len(),
            1e3 * air
        );
        for age in [0.3, 0.6, 1., 1.5, 2., 3., 5., 8., 12., 20., 30., 45.] {
            let back = 5. + age * speed;
            // Half a metre along, so that no gap in the lace counts for all.
            let look = |x: f64| -> [f32; 2] {
                let some = (0..8).map(|k| {
                    world
                        .foam()
                        .at(at.translated([x, 0., 0.0625 * f64::from(k) - back]))
                });
                some.fold([0.; 2], |sum, v| [sum[0] + v[0] / 8., sum[1] + v[1] / 8.])
            };
            let across: Vec<[f32; 2]> = (-160..160).map(|i| look(0.0625 * f64::from(i))).collect();
            let row = |k: usize| {
                across
                    .chunks(8)
                    .skip(12)
                    .take(16)
                    .map(|c| format!("{:5.2}", c.iter().map(|v| v[k]).sum::<f32>() / 8.))
                    .collect::<Vec<_>>()
                    .join(" ")
            };
            println!(
                "  {age:4} s, {back:5.0} m: layers {}\n                   milk {}",
                row(0),
                row(1)
            );
        }
    }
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
fn easing_the_lever_keeps_the_widest_neutral_in_gear() {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    tune(&mut boat, "engine/total power", 2.2e6);
    tune(&mut boat, "helm/neutral travel", 0.1);
    boat.place(Location::ZERO, 0.);
    let helm = boat.tuning().clone();
    boat.vessel.body.turn = glam::DQuat::from_rotation_x(-0.4);
    helm.steer(&mut boat.vessel, AHEAD, TICK);
    assert!(boat.vessel.drives.iter().all(|d| d.gear == 1.));
}

/// Fit the engines at the quay as in boat-waterline, then open the throttle.
#[test]
fn the_transom_stays_in_the_water_through_the_hump() {
    let (mut world, mut boat) = (lake(12.), Boat::landing_craft(Location::ZERO, 0.));
    tune(&mut boat, "engine/total power", 2.2e6);
    run(&mut world, &mut boat, 5. * TICK, IDLE, |_| {});
    let mut fastest = 0_f64;
    run(&mut world, &mut boat, 7., AHEAD, |b| {
        let v = &b.vessel;
        let speed = 3.6 * v.body.velocity.x.hypot(v.body.velocity.z);
        fastest = fastest.max(speed);
        if speed <= 100. {
            let draft = (v.body.turn * v.centre).y - v.body.at.y;
            assert!(draft > 0.05 && v.wet.keel > 0., "{draft} m at {speed} km/h");
        }
    });
    assert!(fastest > 100., "reached only {fastest} km/h");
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

/// Fetch-limited wind waves (`WindSea`) lift and rock a floating boat on a 320 m lake,
/// while calm water leaves it still and lets CPU wave evaluation cost nearly nothing.
#[test]
fn wind_waves_lift_and_rock_a_floating_boat() {
    let measure = |wind_mps: f64| {
        let mut world = lake(6.);
        world.set_wind(oxel_ground::Wind {
            speed: wind_mps,
            towards: 0.9,
            roughness: 0.003,
        });
        let mut boat = Boat::landing_craft(Location::ZERO, 0.);
        // Let the boat settle initially, then watch heave and roll over 4 seconds.
        run(&mut world, &mut boat, 1.0, Controls::default(), |_| {});
        let mut y_min = f64::INFINITY;
        let mut y_max = f64::NEG_INFINITY;
        let mut heel_max = 0.0_f64;
        run(&mut world, &mut boat, 4.0, Controls::default(), |b| {
            let y = b.pose().at.local[1];
            y_min = y_min.min(y);
            y_max = y_max.max(y);
            heel_max = heel_max.max(b.gauges().heel.abs());
        });
        (y_max - y_min, heel_max, world.wind_sea().active)
    };
    let (calm_heave, calm_heel, calm_active) = measure(0.);
    let (wind_heave, wind_heel, wind_active) = measure(8.);
    eprintln!(
        "calm: active={calm_active} heave={calm_heave:.5} m heel={calm_heel:.4} deg | \
         8 m/s lake: active={wind_active} heave={wind_heave:.5} m heel={wind_heel:.4} deg"
    );
    assert_eq!(calm_active, 0);
    assert!(wind_active > 0);
    assert!(
        wind_heave > calm_heave + 0.003 && wind_heel > calm_heel + 0.05,
        "boat did not respond to 8 m/s fetch-limited wind waves: heave {wind_heave:.5} vs {calm_heave:.5}, heel {wind_heel:.4} vs {calm_heel:.4}"
    );
}
