//! What once went wrong in a flight, so that it does not come back.
use glam::{DQuat, DVec3};
use oxel_space::*;
use oxel_systems::Time;
use std::sync::Arc;

const TICK: f64 = 1. / 60.;
const IDLE: Controls = Controls {
    turn: DVec3::ZERO,
    shift: DVec3::ZERO,
};

fn sky() -> Arc<Sky> {
    let sky = Sky::solar().with_relief("Moon", Rough::moon());
    Arc::new(sky.with_relief("Earth", Rough::earth()))
}
fn up() -> DVec3 {
    DVec3::new(0.3, 0.1, 0.8).normalize()
}
fn standing(sky: &Arc<Sky>, planet: &str, design: Design) -> Flight {
    let globe = &sky
        .planet(sky.find(planet).expect("the sky has the planet"))
        .globe;
    let up = direction(28.5, -80.6);
    let place = globe.owner_at(up).place(globe.shape.point(up, 0.));
    Flight::standing(sky.clone(), Arc::new(design), Time(0), place, 0.3)
}
/// A lander upright so high over the land, m, that climbs and goes sideways with so many
/// m/s and has this share of its main fuel.
fn over(sky: &Arc<Sky>, planet: &str, [height, climb, along]: [f64; 3], share: f64) -> Flight {
    let about = sky.find(planet).expect("the sky has the planet");
    let k = sky.planet(about);
    let ground = k.land(up(), 0., 0.);
    let fixed = k.shape().point(up(), ground + height);
    let side = up().cross(DVec3::Z).normalize();
    let (p, v) = k.to_free(k.turn(Time(0), 0.), fixed, up() * climb + side * along);
    let mut f = Flight::flying(
        sky.clone(),
        Arc::new(Design::lander()),
        Time(0),
        Free { about, p, v },
    );
    f.ship.at.q = DQuat::from_rotation_arc(DVec3::Y, p.normalize());
    for k in &mut f.ship.stores[..2] {
        k.liquid *= share;
    }
    f
}
/// N of a set now.
fn thrust(f: &Flight, set: Set) -> f64 {
    let all = f.ship.motors.iter().filter(|m| m.set == set);
    all.map(|m| m.engine.jet.thrust).sum()
}
/// Lands by itself. Returns what happened, and the worst thrust of the large engines, as a
/// share of all they have, while they pushed neither up nor against the speed.
fn land(f: &mut Flight, seconds: f64) -> (Vec<News>, f64, bool) {
    let (mut worlds, mut hand) = (Worlds::new(f.sky.clone()), Auto::land());
    let (mut news, mut worst, end) = (vec![], 0_f64, f.time.seconds() + seconds);
    while !hand.done() && f.time.seconds() < end {
        let hands = hand.fly(f);
        news.extend(f.advance(&mut worlds, &hands, TICK));
        let i = f.instruments();
        let off = |way: DVec3| i.push.angle_between(way).to_degrees();
        // The pumps run on for a moment while it turns.
        if off(i.up) > 60. && off(-i.ahead) > 60. {
            worst = worst.max(thrust(f, Set::Main) / 1e6);
        }
    }
    let done = hand.done();
    for _ in 0..240 {
        news.extend(f.advance(&mut worlds, &IDLE, TICK));
    }
    (news, worst, done)
}
fn hard(news: &[News]) -> bool {
    news.iter().any(|n| {
        matches!(n, News::Lost(_)) || matches!(n, News::Touched { down, .. } if *down > 2.5)
    })
}

fn lands_from(states: &[[f64; 3]]) {
    let sky = sky();
    for &state in states {
        let mut f = over(&sky, "Moon", state, 0.3);
        let (news, worst, done) = land(&mut f, 400.);
        assert!(
            done && !hard(&news),
            "{state:?}: {news:?} {:?}",
            f.instruments()
        );
        assert!(
            worst < 0.5,
            "{state:?}: {worst} of its thrust pushed it aside"
        );
    }
}
/// It pointed its nose against the climb, at the ground, and fell with its engines off.
#[test]
fn a_climbing_ship_lands_without_turning_over() {
    lands_from(&[[200., 10., 60.], [600., 30., 0.], [1200., 25., 150.]]);
}
#[test]
fn a_low_ship_that_goes_sideways_lands() {
    lands_from(&[[120., 0., 40.], [200., -5., 80.], [150., -15., 5.]]);
}
#[test]
fn small_engines_land_a_ship_whose_large_ones_are_dry() {
    let sky = sky();
    for state in [[3000., -30., 20.], [400., 5., 0.]] {
        let mut f = over(&sky, "Moon", state, 0.);
        let (news, _, done) = land(&mut f, 600.);
        assert!(
            done && !hard(&news),
            "{state:?}: {news:?} {:?}",
            f.instruments()
        );
        assert_eq!(thrust(&f, Set::Main), 0.);
    }
}
/// Somebody lets go of the booster long before it is empty.
#[test]
fn a_launch_goes_on_after_an_early_cut() {
    let sky = sky();
    let mut f = standing(&sky, "Earth", Design::on_booster());
    let (mut worlds, mut hand) = (Worlds::new(sky.clone()), Auto::launch(1.5, 180e3));
    for frame in 0..60 * 32 {
        if frame == 60 * 28 {
            f.stage();
        }
        let hands = hand.fly(&mut f);
        f.advance(&mut worlds, &hands, TICK);
    }
    assert_eq!(hand.phase(), "Orbit");
    assert_eq!(
        f.ship.stages(),
        1,
        "the cover on its roof has to stay in thick air"
    );
    assert!(thrust(&f, Set::Main) > 0.8e6, "{} N", thrust(&f, Set::Main));
}
#[test]
fn an_autopilot_ends_when_there_is_nothing_left_to_do() {
    let sky = sky();
    // No large engines on the way to an orbit.
    let mut f = over(&sky, "Moon", [30e3, 0., 1000.], 1.);
    for m in f.ship.motors.iter().filter(|m| m.set == Set::Main) {
        f.ship.has[m.part] = false;
    }
    let mut hand = Auto::launch(0., 60e3);
    for _ in 0..10 {
        let hands = hand.fly(&mut f);
        f.tick(&hands, None, TICK);
    }
    assert!(hand.done() && f.pilot.power == Power::Off);
    // A ship that stands already.
    let mut f = standing(&sky, "Moon", Design::lander());
    let mut worlds = Worlds::new(sky.clone());
    for _ in 0..60 * 8 {
        f.advance(&mut worlds, &IDLE, TICK);
    }
    assert!(f.ship.asleep);
    let mut hand = Auto::land();
    hand.fly(&mut f);
    assert!(hand.done() && f.ship.asleep);
    // One that swims.
    let mut f = afloat(&sky);
    let (news, _, done) = land(&mut f, 120.);
    assert!(
        done && f.ship.afloat && f.pilot.power == Power::Off,
        "{news:?}"
    );
}
/// Just over a deep sea.
fn afloat(sky: &Arc<Sky>) -> Flight {
    let about = sky.find("Earth").expect("the sky has Earth");
    let k = sky.planet(about);
    let deep = |up: &DVec3| {
        k.relief
            .as_ref()
            .expect("Earth has land")
            .column(*up)
            .height
            < -300.
    };
    let up = (0..360)
        .map(|d| direction(5., f64::from(d)))
        .find(deep)
        .expect("a sea");
    let (p, v) = k.to_free(k.turn(Time(0), 0.), k.shape().point(up, 12.), DVec3::ZERO);
    let design = Arc::new(Design::lander());
    let mut f = Flight::flying(sky.clone(), design, Time(0), Free { about, p, v });
    f.ship.at.q = DQuat::from_rotation_arc(DVec3::Y, p.normalize());
    for k in &mut f.ship.stores[..2] {
        k.liquid *= 0.05;
    }
    f
}

/// It leant against its own feet and slid off to the side before it had left them.
#[test]
fn a_ship_leaves_the_ground_straight_up() {
    let sky = sky();
    for (planet, power) in [
        ("Moon", Power::Climb(3.)),
        ("Moon", Power::Share(Set::Main, 0.5)),
        ("Earth", Power::Share(Set::Main, 1.)),
    ] {
        let mut design = Design::lander();
        for s in &mut design.stores[..2] {
            s.begins = 0.15;
        }
        let mut f = standing(&sky, planet, design);
        let mut worlds = Worlds::new(sky.clone());
        for _ in 0..120 {
            f.advance(&mut worlds, &IDLE, TICK);
        }
        let start = f.pose().place;
        (f.nose, f.pilot.power) = (Nose::Hover, power);
        let (mut stood, mut slid, mut aside) = (0, 0_f64, 0_f64);
        for _ in 0..60 * 20 {
            let held = f.ship.legs.iter().filter(|l| l.load > 0.).count() > 1;
            let held = held && f.instruments().climb < 0.15;
            f.advance(&mut worlds, &IDLE, TICK);
            let [x, _, z] = f.pose().place.relative_to(start);
            aside = aside.max(x.hypot(z));
            if held {
                (stood, slid) = (stood + 1, x.hypot(z));
                for m in &f.ship.motors {
                    assert!(m.aim == [0.; 2] && (m.set != Set::Jets || m.order == 0.));
                }
            }
            if f.instruments().height > 10. {
                break;
            }
        }
        assert!(f.instruments().height > 10., "it stays on the {planet}");
        assert!(
            stood > 5 && slid < 0.05,
            "it slid {slid} m on the {planet} with {power:?}"
        );
        assert!(
            aside < 2.2,
            "{aside} m aside on the {planet} with {power:?}"
        );
    }
}

/// Speeds up and stops in a hover, light and with full tanks. It took 7 to 8 s for each.
#[test]
fn a_hover_answers_the_stick() {
    let sky = sky();
    for (planet, share, creep, soon) in [
        ("Earth", 0.15, 10., 5.),
        ("Moon", 0.32, 3., 7.),
        ("Moon", 1., 3., 7.),
    ] {
        let mut f = over(&sky, planet, [400., 0., 0.], share);
        (f.nose, f.pilot.power, f.pilot.creep) = (Nose::Hover, Power::Climb(0.), creep);
        let (mut got, mut stopped, mut fastest, mut late) = (f64::NAN, f64::NAN, 0_f64, 0_f64);
        for frame in 0..60 * 45 {
            let t = f64::from(frame) * TICK;
            let ahead = f64::from(u8::from((5. ..22.).contains(&t)));
            let hands = Controls {
                turn: DVec3::X * ahead,
                ..IDLE
            };
            f.tick(&hands, None, TICK);
            let speed = f.instruments().over[1];
            fastest = fastest.max(speed);
            if got.is_nan() && speed > 0.9 * creep {
                got = t - 5.;
            }
            if t > 22. && stopped.is_nan() && speed.abs() < 0.1 * creep {
                stopped = t - 22.;
            }
            if t > 36. {
                late = late.max(speed.abs());
            }
        }
        let what = format!("{planet} {share}: {got} s, {stopped} s, {fastest} m/s, {late} m/s");
        assert!(got < soon && stopped < soon, "{what}");
        // Full tanks must not make it rock.
        assert!(fastest < 1.15 * creep && late < 0.4, "{what}");
    }
}

/// Let go of the stick, it leans back to stop and then hangs upright. It swung over to the
/// other side by 2 degrees on the Earth and 4 on the Moon.
#[test]
fn a_hover_does_not_swing_back_when_it_has_stopped() {
    let sky = sky();
    for (planet, share, hold, most) in [
        ("Earth", 0.15, 3., 1.2),
        ("Moon", 0.32, 17., 2.4),
        ("Moon", 1., 17., 2.4),
    ] {
        let mut f = over(&sky, planet, [400., 0., 0.], share);
        (f.nose, f.pilot.power, f.pilot.creep) = (Nose::Hover, Power::Climb(0.), 10.);
        let mut leans = vec![];
        for frame in 0..60 * 90 {
            let t = f64::from(frame) * TICK;
            let hands = Controls {
                turn: DVec3::X * f64::from(u8::from((8. ..8. + hold).contains(&t))),
                ..IDLE
            };
            f.tick(&hands, None, TICK);
            let up = f.instruments().up;
            if t > 8. + hold {
                leans.push(-up.z.atan2(up.y).to_degrees());
            }
        }
        // How it hangs in the end, with the engines under its middle.
        let last = &leans[leans.len() - 60 * 15..];
        let rest = last.iter().sum::<f64>() / last.len() as f64;
        let (at, back) = leans
            .iter()
            .enumerate()
            .min_by(|a, b| a.1.total_cmp(b.1))
            .expect("it flew on");
        let over = leans[at..].iter().copied().fold(f64::MIN, f64::max) - rest;
        assert!(
            rest - back > 5. && over < most,
            "{planet} {share}: {over} degrees after {}",
            rest - back
        );
    }
}

/// From two of its large engines to all four. It fell to 0.8 of its weight and then rose
/// to 1.5 of it.
#[test]
fn four_engines_take_over_from_two_without_a_jerk() {
    let sky = sky();
    let mut f = over(&sky, "Earth", [2000., 0., 0.], 0.12);
    (f.nose, f.pilot.power) = (Nose::Hover, Power::Climb(0.));
    let lit = |f: &Flight| {
        let main = f.ship.motors.iter().filter(|m| m.set == Set::Main);
        main.filter(|m| m.order > 0.).count()
    };
    let load = |f: &Flight| thrust(f, Set::Main) / f.ship.weighed.mass / 9.8;
    for _ in 0..60 * 8 {
        f.tick(&IDLE, None, TICK);
    }
    assert_eq!(
        lit(&f),
        2,
        "two are enough for {} t",
        f.ship.weighed.mass / 1e3
    );
    // To climb it has to push half as much again, which two cannot.
    f.pilot.power = Power::Climb(6.);
    let (before, mut low, mut high, mut four) = (load(&f), f64::MAX, 0_f64, 0);
    for _ in 0..60 * 2 {
        f.tick(&IDLE, None, TICK);
        four += usize::from(lit(&f) == 4);
        (low, high) = (low.min(load(&f)), high.max(load(&f)));
    }
    assert!(four > 60, "it never lit the others");
    assert!(low > 0.98 * before, "it sank from {before} to {low} g");
    assert!((1.2..1.52).contains(&high), "{high} g");
}

/// With all its jets gone it still has wheels.
#[test]
fn wheels_turn_a_ship_that_lost_its_jets() {
    let sky = sky();
    let mut f = over(&sky, "Moon", [90e3, 0., 1600.], 0.05);
    for (i, p) in f.ship.design.clone().parts.iter().enumerate() {
        if p.name == "jets" || p.name == "jet" {
            f.ship.has[i] = false;
        }
    }
    let q = f.ship.at.q;
    let hands = Controls {
        turn: DVec3::Y,
        ..IDLE
    };
    for _ in 0..60 * 60 {
        f.tick(&hands, None, TICK);
    }
    let turned = q.angle_between(f.ship.at.q).to_degrees();
    assert!(
        turned > 3. && f.ship.wheels.length() > 100.,
        "{turned} degrees"
    );
}

/// Small corrections give as much at any step.
#[test]
fn short_pushes_of_the_jets_do_the_same_at_any_step() {
    let mut given = vec![];
    for rate in [15., 60., 144., 240.] {
        let dt = 1. / rate;
        let mut ship = Ship::new(Arc::new(Design::lander()));
        // No wheels, that would do it all.
        let wheels = |p: &Part| matches!(p.kind, Kind::Wheels { .. });
        let at = ship.design.parts.iter().position(wheels).expect("wheels");
        ship.has[at] = false;
        let mut pilot = Pilot::default();
        let sense = Sense {
            up: DVec3::Y,
            weight: 0.,
            v: DVec3::ZERO,
            outside: 0.,
            stands: false,
            clear: 1e6,
        };
        // A stick that is hardly pushed, which jets at a tenth of their thrust overdo.
        let hands = Controls {
            shift: DVec3::Y * 0.08,
            ..IDLE
        };
        let around = Around {
            pull: &|_| DVec3::ZERO,
            spin: DVec3::ZERO,
            air: VACUUM,
            nose: 0.,
            wind: DVec3::ZERO,
        };
        for _ in 0..(30. * rate) as usize {
            pilot.steer(&mut ship, &hands, &sense, dt);
            ship.tick(&around, None, dt);
        }
        given.push(ship.at.v.dot(ship.at.q * DVec3::Y) * ship.weighed.mass);
    }
    let (low, high) = given
        .iter()
        .fold((f64::MAX, 0_f64), |(a, b), g| (a.min(*g), b.max(*g)));
    assert!(
        low > 0. && high / low < 1.06,
        "N s at 15, 60, 144 and 240 Hz: {given:?}"
    );
}

/// What is let go never comes closer again: the booster goes back, and the cover ahead.
#[test]
fn stages_part_for_good() {
    let around = Around {
        pull: &|_| DVec3::ZERO,
        spin: DVec3::ZERO,
        air: VACUUM,
        nose: 0.,
        wind: DVec3::ZERO,
    };
    for burns in [false, true] {
        let mut s = Ship::new(Arc::new(Design::on_booster()));
        for m in s.motors.iter_mut().filter(|m| m.set == Set::Booster) {
            m.order = if burns { 1. } else { 0. };
        }
        for _ in 0..180 {
            s.tick(&around, None, TICK);
        }
        // Nobody steers here.
        s.at.w = DVec3::ZERO;
        let mass = s.weighed.mass;
        let mut booster = s.drop_stage().expect("a booster");
        assert!((s.weighed.mass + booster.weighed.mass - mass).abs() < 1e-6 * mass);
        let mut cover = s.drop_stage().expect("a cover");
        let ahead = s.at.q * DVec3::Y;
        let gaps = |s: &Ship, booster: &Ship, cover: &Ship| {
            [s.at.p - booster.at.p, cover.at.p - s.at.p].map(|way| way.dot(ahead))
        };
        let first = gaps(&s, &booster, &cover);
        assert!(first[0] > 0. && first[1] > 0.);
        let mut last = first;
        for _ in 0..120 {
            for k in [&mut s, &mut booster, &mut cover] {
                k.tick(&around, None, TICK);
            }
            let now = gaps(&s, &booster, &cover);
            assert!(
                now[0] > last[0] && now[1] > last[1],
                "{last:?} became {now:?}"
            );
            last = now;
        }
        assert!(
            last[0] - first[0] > 3. && last[1] - first[1] > 3.,
            "{first:?} {last:?}"
        );
    }
}

/// Legs start and stop gently, all the way in three seconds at any step.
#[test]
fn legs_move_gently() {
    let around = Around {
        pull: &|_| DVec3::ZERO,
        spin: DVec3::ZERO,
        air: VACUUM,
        nose: 0.,
        wind: DVec3::ZERO,
    };
    for rate in [30., 60., 240.] {
        let mut s = Ship::new(Arc::new(Design::lander()));
        s.legs.iter_mut().for_each(|l| l.want = 0.);
        let mut path = vec![1.];
        while s.legs[0].out > 0. {
            s.tick(&around, None, 1. / rate);
            path.push(s.legs[0].out);
        }
        let took = (path.len() - 1) as f64 / rate;
        assert!((took - 3.).abs() < 2.5 / rate, "{took} s");
        assert!((path[path.len() / 2] - 0.5).abs() < 0.03);
        let speed = |w: &[f64]| (w[0] - w[1]) * rate;
        let (first, last) = (speed(&path[..2]), speed(&path[path.len() - 2..]));
        assert!(first < 0.05 && last < 0.05, "{first} and {last} at {rate}");
    }
}
/// It woke and fell asleep for ever, and said each time that it had landed.
#[test]
fn a_ship_that_stands_sleeps_on_when_told_to_fold_its_legs() {
    let sky = sky();
    let mut f = standing(&sky, "Moon", Design::lander());
    let mut worlds = Worlds::new(sky.clone());
    let mut wait = |f: &mut Flight, seconds: usize| -> usize {
        let mut landed = 0;
        for _ in 0..60 * seconds {
            let news = f.advance(&mut worlds, &IDLE, TICK);
            landed += news.iter().filter(|n| **n == News::Landed).count();
        }
        landed
    };
    assert_eq!(wait(&mut f, 8), 1);
    f.legs(false);
    assert_eq!(wait(&mut f, 8), 0);
    assert!(f.ship.asleep && f.ship.legs.iter().all(|l| l.out == 1.));
    // An order still wakes it, and off the ground they fold.
    (f.nose, f.pilot.power) = (Nose::Hover, Power::Climb(3.));
    wait(&mut f, 10);
    assert!(f.instruments().height > 5. && f.ship.legs.iter().all(|l| l.out == 0.));
}
/// After a sleep it does not turn back to where its nose was before it came down.
#[test]
fn a_ship_forgets_in_its_sleep_how_it_was_held() {
    let sky = sky();
    let mut f = standing(&sky, "Moon", Design::lander());
    let mut worlds = Worlds::new(sky.clone());
    // Off the ground it holds a heading, and somebody turns it by hand as it stands.
    f.tick(&IDLE, None, TICK);
    for _ in 0..60 * 8 {
        f.advance(&mut worlds, &IDLE, TICK);
    }
    assert!(f.ship.asleep);
    f.ship.at.q = DQuat::from_rotation_y(1.) * f.ship.at.q;
    f.advance(&mut worlds, &IDLE, TICK);
    let q = f.ship.at.q;
    f.pilot.power = Power::Share(Set::Main, 0.3);
    for _ in 0..60 * 6 {
        f.advance(&mut worlds, &IDLE, TICK);
    }
    let turned = q.angle_between(f.ship.at.q).to_degrees();
    assert!(
        f.instruments().height > 5. && turned < 5.,
        "{turned} degrees"
    );
}
#[test]
fn a_ship_that_stands_feels_its_weight_at_once() {
    let sky = sky();
    for (planet, g) in [("Earth", 1.), ("Moon", 0.165)] {
        let f = standing(&sky, planet, Design::lander());
        let load = f.instruments().load;
        assert!(
            (load / g - 1.).abs() < 0.01 && f.ship.felt.y > 0.,
            "{load} g"
        );
    }
}
/// Half of the tanks take half of the liquid, from a depot and from the pumps.
#[test]
fn what_is_left_of_a_store_is_not_overfilled() {
    let sky = sky();
    let mut f = over(&sky, "Moon", [90e3, 0., 1600.], 1.);
    for name in ["oxygen tank", "oxygen bottle"] {
        let at = f
            .ship
            .design
            .parts
            .iter()
            .position(|p| p.name == name)
            .expect("a tank");
        f.ship.cut(at).expect("a tank");
    }
    f.refill();
    let full = |i: usize| f.ship.design.stores[i].full;
    let (large, small) = (0.75 * full(0), 0.5 * full(2));
    assert!((f.ship.stores[0].liquid - large).abs() < 1.);
    assert!((f.ship.stores[2].liquid - small).abs() < 1.);
    for _ in 0..600 {
        f.tick(&IDLE, None, TICK);
    }
    assert!(f.ship.stores[2].liquid <= small + 1.);
    for k in &f.ship.stores {
        assert!(k.p() < 1.5 * k.vent, "{} Pa", k.p());
    }
}
/// What a full lander has for the way from a low orbit to the ground of the Moon.
#[test]
fn the_reserve_counts_all_stages() {
    let ship = Ship::new(Arc::new(Design::lander()));
    let all = ship.reserve();
    assert!((6231. ..7500.).contains(&all), "{all} m/s");
    // With its booster it gets to an orbit with something to spare.
    let mut stack = Ship::new(Arc::new(Design::on_booster()));
    let whole = stack.reserve();
    assert!((9300. ..13e3).contains(&whole), "{whole} m/s");
    // Without fuel below, what is above is worth the same.
    for k in &mut stack.stores[4..] {
        k.liquid = 0.;
    }
    let around = Around {
        pull: &|_| DVec3::ZERO,
        spin: DVec3::ZERO,
        air: VACUUM,
        nose: 0.,
        wind: DVec3::ZERO,
    };
    stack.tick(&around, None, TICK);
    let above = stack.reserve();
    stack.drop_stage().expect("a booster");
    assert!((above / stack.reserve() - 1.).abs() < 0.01, "{above}");
}
/// The markers jumped by 450 m/s in a climb, before the air pressed hardest.
#[test]
fn speed_counts_against_the_ground_through_the_thick_air() {
    let sky = sky();
    for (height, against) in [
        (12e3, Against::Ground),
        (30e3, Against::Ground),
        (40e3, Against::Orbit),
    ] {
        let f = over(&sky, "Earth", [height, 100., 0.], 0.5);
        assert_eq!(f.counted_against(), against, "{height} m up");
    }
}
/// The defaults are what was flown, and whoever changes them changes the flight.
#[test]
fn numbers_can_be_tuned() {
    let mut pilot = Pilot::default();
    assert_eq!(pilot.params, SpaceParams::default().pilot);
    assert_eq!((pilot.params.fastest, pilot.creep), (FASTEST, CREEP));
    pilot.params.fastest *= 0.5;
    let sky = sky();
    let mut turned = vec![];
    for params in [PilotParams::default(), pilot.params] {
        let mut f = over(&sky, "Moon", [90e3, 0., 1600.], 0.1);
        f.pilot.params = params;
        for _ in 0..60 * 10 {
            let hands = Controls {
                turn: DVec3::Y,
                ..IDLE
            };
            f.tick(&hands, None, TICK);
        }
        turned.push(f.ship.at.w.length());
    }
    assert!((turned[1] / turned[0] - 0.5).abs() < 0.05, "{turned:?}");

    // A player reads what each number is, and none goes by its place in a pair.
    let mut tuned = oxel_systems::params::Tuned::new(SpaceParams::default());
    let mut board = oxel_systems::params::Board::default();
    board.read(&mut tuned);
    assert!(board.rows.len() >= 30, "only {} rows", board.rows.len());
    let astray: Vec<_> = board.astray().map(|r| r.path.clone()).collect();
    assert!(astray.is_empty(), "defaults outside range: {astray:?}");
    let last = |r: &oxel_systems::params::Row| r.path.rsplit('/').next().map(str::to_owned);
    let bare = board.rows.iter().filter_map(last);
    let bare: Vec<_> = bare.filter(|n| n.parse::<f64>().is_ok()).collect();
    assert!(bare.is_empty(), "{bare:?} say nothing");
    assert_eq!(AutoParams::default().better, 1_f64.to_radians());
}
/// The marks that heat leaves stay when the skin has cooled down.
#[test]
fn a_ship_remembers_how_hot_its_skin_was() {
    let mut s = Ship::new(Arc::new(Design::lander()));
    assert_eq!(s.peak_skin, 290.);
    let column = AirColumn::earth();
    let high = 60e3;
    let fly = |s: &mut Ship, fast: f64, air: oxel_systems::Air, seconds: usize| {
        let around = Around {
            pull: &|_| DVec3::ZERO,
            spin: DVec3::ZERO,
            air,
            nose: column.nose,
            wind: DVec3::ZERO,
        };
        let mut most: f64 = 0.;
        for _ in 0..60 * seconds {
            (s.at.v, s.at.w) = (DVec3::NEG_Y * fast, DVec3::ZERO);
            s.tick(&around, None, TICK);
            most = s.hot.iter().copied().fold(most, f64::max);
        }
        most
    };
    let most = fly(&mut s, 5000., column.at(high), 20);
    assert!(most > 500. && s.peak_skin == most, "{most} K");
    let later = fly(&mut s, 0., VACUUM, 600);
    let now = s.hot.iter().copied().fold(0., f64::max);
    assert!(now < 0.8 * most && later <= most && s.peak_skin == most);
}

#[test]
fn parts_tuning_changes_thrust_mass_fuel_legs_and_drag_live() {
    let base = Design::lander();
    let mut s = Ship::new(Arc::new(base.clone()));
    let foot_before = s.place(DVec3::ZERO);
    let thrust_before = s.strength(Set::Main, 0.)[0];
    let dry_mass = |ship: &Ship| -> f64 { ship.design.parts.iter().map(|part| part.mass).sum() };
    let dry_before = dry_mass(&s);
    let fill_before = s.stores[0].liquid / s.stores[0].volume;
    let ullage_before = s.stores[0].gas / s.stores[0].volume;
    let reserve_before = s.reserve();

    let mut p = PartsParams::default();
    p.main_thrust *= 2.;
    p.dry_mass = 0.5;
    p.main_fuel *= 2.;
    p.leg_strength = 330e3;
    p.drag = 0.5;
    s.retune(&base, p);

    assert!(
        (s.strength(Set::Main, 0.)[0] / thrust_before - 2.).abs() < 1e-6,
        "main thrust should double live"
    );
    assert!(
        (dry_mass(&s) / dry_before - 0.5).abs() < 1e-6,
        "dry mass should halve live"
    );
    assert!(
        (s.place(DVec3::ZERO) - foot_before).length() < 1e-9,
        "retuning mass must not teleport the hull"
    );
    assert!(
        (s.stores[0].liquid / s.stores[0].volume - fill_before).abs() < 1e-6
            && (s.stores[0].gas / s.stores[0].volume - ullage_before).abs() < 1e-6,
        "scaling tank capacity must preserve fill fraction and ullage density"
    );
    assert!(
        s.reserve() > reserve_before + 1000.,
        "more fuel and half dry mass must increase delta-v reserve"
    );
    let leg_force = s
        .design
        .parts
        .iter()
        .find_map(|part| match part.kind {
            Kind::Leg(st) => Some(st.force),
            _ => None,
        })
        .expect("lander has legs");
    assert_eq!(leg_force, 330e3);

    // Drag multiplier halves aerodynamic force at the same airspeed.
    let air = AirColumn::earth().at(10e3);
    let around = Around {
        pull: &|_| DVec3::ZERO,
        spin: DVec3::ZERO,
        air,
        nose: AirColumn::earth().nose,
        wind: DVec3::ZERO,
    };
    let mut ref_ship = Ship::new(Arc::new(base.clone()));
    ref_ship.at.v = DVec3::Y * 300.;
    ref_ship.tick(&around, None, TICK);
    let mut half_drag = Ship::new(Arc::new(base.clone()));
    half_drag.retune(
        &base,
        PartsParams {
            drag: 0.5,
            ..PartsParams::default()
        },
    );
    half_drag.at.v = DVec3::Y * 300.;
    half_drag.tick(&around, None, TICK);
    assert!(
        (half_drag.blown[0].length() / ref_ship.blown[0].length() - 0.5).abs() < 1e-6,
        "half drag should halve aerodynamic push"
    );

    // Booster thrust and fuel scale on the two-stage rocket as well.
    let rocket_base = Design::on_booster();
    let mut r = Ship::new(Arc::new(rocket_base.clone()));
    let boost_before = r.strength(Set::Booster, 0.)[0];
    let mut rp = PartsParams::default();
    rp.booster_thrust *= 2.;
    rp.booster_fuel *= 1.5;
    r.retune(&rocket_base, rp);
    assert!((r.strength(Set::Booster, 0.)[0] / boost_before - 2.).abs() < 1e-6);
    assert!((r.stores[4].liquid / (249e3 * 1.5) - 1.).abs() < 1e-6);
}

#[test]
fn no_parts_parameter_breaks_a_flight() {
    use oxel_systems::params::{Board, Order, Tuned, Value};

    let mut probe = Tuned::new(SpaceParams::default());
    let mut board = Board::default();
    board.read(&mut probe);
    let parts_rows: Vec<_> = board
        .rows
        .into_iter()
        .filter(|r| r.path.starts_with("parts/"))
        .collect();
    assert!(
        parts_rows.len() >= 12,
        "expected all parts rows, got {}",
        parts_rows.len()
    );

    let around = Around {
        pull: &|_| DVec3::NEG_Y * 9.81,
        spin: DVec3::ZERO,
        air: AirColumn::earth().at(0.),
        nose: AirColumn::earth().nose,
        wind: DVec3::ZERO,
    };
    let designs = [Design::lander(), Design::on_booster()];
    for row in &parts_rows {
        let [low, high] = row.spec.range;
        for end in [low, high] {
            let mut tuned = Tuned::new(SpaceParams::default());
            let faults = Order::Set(row.path.clone(), Value::Number(end)).obey(&mut tuned);
            assert!(faults.is_empty(), "{} = {end}: {faults:?}", row.path);
            for base in &designs {
                let mut s = Ship::new(Arc::new(base.clone()));
                s.retune(base, tuned.parts);
                let set = if s.motors.iter().any(|m| m.set == Set::Booster) {
                    Set::Booster
                } else {
                    Set::Main
                };
                for m in &mut s.motors {
                    if m.set == set {
                        m.order = 0.8;
                    }
                }
                for _ in 0..30 {
                    s.tick(&around, None, TICK);
                }
                assert!(
                    s.at.p.is_finite()
                        && s.at.v.is_finite()
                        && s.at.q.is_finite()
                        && s.weighed.mass.is_finite()
                        && s.weighed.mass > 0.,
                    "{} = {end} broke {}",
                    row.path,
                    base.name
                );
            }
        }
    }
}

#[test]
fn go_on_preserves_pull_and_rotated_slept_pull() {
    let sky = sky();
    let mut from = standing(&sky, "Earth", Design::lander());
    from.pull = 0.17;
    from.ship.asleep = true;
    let mut next = standing(&sky, "Earth", Design::lander());
    let turn = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
    let moved = Motion {
        q: turn * from.ship.at.q,
        ..from.ship.at
    };
    next.go_on(&from, moved);
    assert!((next.pull - 0.17).abs() < 1e-12);
    assert!(next.ship.asleep);
}
