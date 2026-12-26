//! What must hold for a flight from one kind of axes to another and back.
use glam::{DQuat, DVec3};
use oxel_space::*;
use oxel_systems::{Location, Time};
use std::sync::Arc;

fn sky() -> Arc<Sky> {
    Arc::new(Sky::solar().with_relief("Moon", Rough::moon()))
}
/// A light lander at rest on the Moon.
fn standing(sky: &Arc<Sky>) -> Flight {
    let planet = sky.find("Moon").expect("the sky has a Moon");
    let globe = &sky.planet(planet).globe;
    let up = DVec3::new(0.3, 0.1, 0.8).normalize();
    let mut f = Flight::standing(
        sky.clone(),
        Arc::new(Design::lander()),
        Time(0),
        globe.owner_at(up).place(globe.shape.point(up, 0.)),
        0.4,
    );
    for k in &mut f.ship.stores[..2] {
        k.liquid *= 0.05;
    }
    f
}
fn wait(f: &mut Flight, worlds: &mut Worlds, seconds: f64, span: f64) -> Vec<News> {
    let end = f.time.seconds() + seconds;
    let mut news = vec![];
    while f.time.seconds() < end {
        news.extend(f.advance(worlds, &Controls::default(), span));
    }
    news
}
/// Depth of the ground below the feet, m.
fn prints(worlds: &mut Worlds, feet: &[Location]) -> Vec<f64> {
    let mut deep = vec![];
    worlds
        .at(feet[0])
        .step_with(1. / 60., feet[0].on(0), |ground, origin, _| {
            deep.extend(feet.iter().map(|foot| {
                let [x, _, z] = foot.on(0).relative_to(origin);
                ground.rut(x, z)
            }));
        });
    deep
}

#[test]
fn a_ship_that_sleeps_costs_nothing_and_its_prints_stay() {
    let (sky, mut worlds) = (sky(), Worlds::new(sky()));
    let mut f = standing(&sky);
    let news = wait(&mut f, &mut worlds, 20., 1. / 60.);
    assert!(f.ship.asleep && news.contains(&News::Landed), "{news:?}");
    let Bubble::Ground { stand, .. } = f.bubble() else {
        panic!("it left the ground")
    };
    let feet: Vec<Location> = f
        .ship
        .legs
        .iter()
        .map(|l| stand.place(f.ship.place(f.ship.foot(l))))
        .collect();
    let before = prints(&mut worlds, &feet);
    assert!(
        before.iter().all(|d| (0.001..0.2).contains(d)),
        "{before:?}"
    );

    // A year of sleep moves nothing.
    let at = f.ship.at;
    f.warp = 1e5;
    wait(&mut f, &mut worlds, 365. * 86400., 1. / 60.);
    assert_eq!(f.ship.at, at);

    // Up, away to the side beyond the simulated ground, and back.
    f.warp = 1.;
    f.legs(false);
    (f.nose, f.pilot.power) = (Nose::Hover, Power::Climb(4.));
    wait(&mut f, &mut worlds, 12., 1. / 60.);
    let start = f.pose().place;
    let over = Controls {
        turn: DVec3::X,
        ..Controls::default()
    };
    f.pilot.power = Power::Climb(0.);
    for _ in 0..60 * 40 {
        f.advance(&mut worlds, &over, 1. / 60.);
    }
    let [x, _, z] = f.pose().place.relative_to(start);
    assert!(x.hypot(z) > 40., "it went {} m", x.hypot(z));
    let far = f.floor().unwrap_or(f.pose().place);
    worlds.at(far).step_empty(1. / 60., far.on(0));
    let after = prints(&mut worlds, &feet);
    for (a, b) in before.iter().zip(&after) {
        assert!(
            (a - b).abs() < 0.02 && *b > 0.5 * a,
            "{before:?} became {after:?}"
        );
    }
}

/// It woke up, and it was reported as landed again.
#[test]
fn a_ship_that_goes_on_in_another_sky_sleeps_on() {
    let mut worlds = Worlds::new(sky());
    let mut f = standing(&sky());
    wait(&mut f, &mut worlds, 20., 1. / 60.);
    let Bubble::Ground { stand, .. } = f.bubble() else {
        panic!("it left the ground")
    };
    // Its axes lie elsewhere there and look another way.
    let place = stand.anchor.translated([400., 0., -300.]);
    let mut next = Flight::standing(sky(), Arc::new(Design::lander()), f.time, place, 1.);
    let Bubble::Ground { stand: to, .. } = next.bubble() else {
        panic!("it stands on the ground")
    };
    let (p, v, q, w) = stand.hand_over(&to, f.ship.at.p, f.ship.at.v, f.ship.at.q, f.ship.at.w);
    next.go_on(&f, Motion { p, v, q, w });
    assert!((next.instruments().height - f.instruments().height).abs() < 0.01);
    let at = next.ship.at;
    let news = wait(&mut next, &mut worlds, 5., 1. / 60.);
    assert!(next.ship.asleep && news.is_empty(), "{news:?}");
    assert_eq!(next.ship.at, at);
}

/// Up from the ground into the axes of the sky and down again. Place and speed
/// go on as if there was one kind of axes.
#[test]
fn nobody_feels_a_change_of_axes() {
    for rate in [30., 60., 144.] {
        let (sky, mut worlds) = (sky(), Worlds::new(sky()));
        let mut f = standing(&sky);
        f.ship.stores[..2].iter_mut().for_each(|k| k.liquid *= 3.);
        let span = 1. / rate;
        f.pilot.power = Power::Share(Set::Main, 0.3);
        let (mut last, mut worst, mut usual, mut changes) = (None, 0_f64, 0_f64, 0);
        let mut free = false;
        for i in 0..(200. * rate) as usize {
            f.advance(&mut worlds, &Controls::default(), span);
            if f.instruments().climb > 100. {
                f.pilot.power = Power::Off;
            }
            let (s, felt) = (f.free(), f.ship.felt.length());
            let now = matches!(f.bubble(), Bubble::Free { .. });
            if let Some((p, v)) = last {
                // What the mean speed does not explain.
                let miss: DVec3 = s.p - p - (s.v + v) * (0.5 * span);
                let changed = now != free;
                changes += usize::from(changed);
                if changed {
                    worst = worst.max(miss.length())
                } else if felt < 0.01 {
                    usual = usual.max(miss.length())
                }
            }
            (last, free) = (Some((s.p, s.v)), now);
            if changes == 2 || i > 100 && f.ship.asleep {
                break;
            }
        }
        assert_eq!(changes, 2, "it did not go up and down");
        assert!(
            worst < 1e-6 + 2. * usual,
            "{worst} m at a change of axes, {usual} m on other steps, {rate} a second"
        );
    }
}

/// Hills that remember how closely anybody looked at them.
struct Watched(Rough, Arc<std::sync::Mutex<f64>>);
impl Relief for Watched {
    fn column(&self, up: DVec3) -> oxel_ground::Column {
        *self.1.lock().expect("no holder of the lock panicked") = 0.;
        self.0.column(up)
    }
    fn height(&self, up: DVec3, detail: f64) -> f64 {
        let mut finest = self.1.lock().expect("no holder of the lock panicked");
        *finest = finest.min(detail);
        self.0.height(up, detail)
    }
    fn highest(&self) -> f64 {
        self.0.highest()
    }
    fn colour(&self, up: DVec3) -> [f32; 3] {
        self.0.colour(up)
    }
}

/// A planet from a seed works out its hills where somebody looks. From an orbit
/// that cost 13 s a frame.
#[test]
fn nobody_asks_for_small_hills_from_an_orbit() {
    let finest = Arc::new(std::sync::Mutex::new(f64::INFINITY));
    let sky = Arc::new(Sky::solar().with_relief("Moon", Watched(Rough::moon(), finest.clone())));
    let moon = sky.find("Moon").unwrap();
    let planet = sky.planet(moon);
    let r = planet.shape().radius + 120e3;
    let at = Free {
        about: moon,
        p: DVec3::X * r,
        v: DVec3::Y * (planet.gm / r).sqrt(),
    };
    let mut f = Flight::flying(sky.clone(), Arc::new(Design::lander()), Time(0), at);
    for i in 0..600 {
        // Coasting and under power.
        f.pilot.power = if i < 300 {
            Power::Off
        } else {
            Power::Share(Set::Landing, 1.)
        };
        f.steps(&Controls::default(), 1. / 60., |_, _, _| {
            panic!("no ground is near")
        });
    }
    let finest = *finest.lock().unwrap();
    assert!(
        (8e3..20e3).contains(&finest),
        "it asked for waves of {finest} m"
    );
}

/// It asks for waves of a hundredth of its height, 20 km from here.
#[test]
fn a_ship_two_thousand_kilometres_up_sees_the_land() {
    let sky = sky();
    let moon = sky.find("Moon").unwrap();
    let planet = sky.planet(moon);
    let r = planet.shape().radius + 2e6;
    let at = Free {
        about: moon,
        p: DVec3::X * r,
        v: DVec3::Y * (planet.gm / r).sqrt(),
    };
    let mut f = Flight::flying(sky.clone(), Arc::new(Design::lander()), Time(0), at);
    f.steps(&Controls::default(), 1. / 60., |_, _, _| {
        panic!("no ground is near")
    });
    assert!((f.instruments().height - 2e6).abs() < 20e3);
}

#[test]
fn a_wreck_in_the_sea_sinks_out_of_the_game() {
    let sky = Arc::new(Sky::solar().with_relief("Earth", Rough::earth()));
    let mut worlds = Worlds::new(sky.clone());
    let earth = sky.find("Earth").unwrap();
    let planet = sky.planet(earth);
    let deep = |up: DVec3| planet.relief.as_ref().unwrap().column(up).height < -300.;
    let up = (0..360)
        .map(|k| direction(5., f64::from(k)))
        .find(|up| deep(*up))
        .expect("a deep sea");
    let turn = planet.turn(Time(0), 0.);
    let (p, v) = planet.to_free(turn, planet.shape().point(up, 900.), up * -190.);
    let mut f = Flight::flying(
        sky.clone(),
        Arc::new(Design::lander()),
        Time(0),
        Free { about: earth, p, v },
    );
    // Nothing closed is left that could carry it.
    let open = |p: &Part| matches!(p.kind, Kind::Tank { .. } | Kind::Cabin { .. });
    for (has, _) in f
        .ship
        .has
        .iter_mut()
        .zip(&Design::lander().parts)
        .filter(|(_, p)| open(p))
    {
        *has = false;
    }
    let mut news = vec![];
    let mut slow: f64 = 0.;
    for _ in 0..180 * 60 {
        let start = std::time::Instant::now();
        news.extend(f.advance(&mut worlds, &Controls::default(), 1. / 60.));
        slow = slow.max(start.elapsed().as_secs_f64());
    }
    assert!(f.sunk() && news.contains(&News::Sank), "{news:?}");
    assert!(
        f.others().is_empty(),
        "{} pieces are left",
        f.others().len()
    );
    assert!(slow < 1., "a tick took {slow:.2} s");
}

/// Whatever runs into a ship knows it by its middle of mass and by what a push does
/// to it there.
#[test]
fn a_blow_on_a_ship_does_what_its_body_says() {
    let sky = sky();
    let [mut hit, mut other] = [0; 2].map(|_| standing(&sky));
    // Without ground both only fall. They are weighed in the first tick, as somebody has
    // emptied their tanks.
    let fall = |all: [&mut Flight; 2]| {
        for f in all {
            f.tick(&Controls::default(), None, 1e-3);
        }
    };
    fall([&mut hit, &mut other]);
    let six = [3e3, -1e3, 5e3, 2e4, -1e4, 4e3];
    let body = hit.body_of(&hit.ship);
    hit.shove(0, six);
    fall([&mut hit, &mut other]);
    let [a, b] = [&hit, &other].map(|f| f.body_of(&f.ship).twist);
    for (i, row) in body.mobility.iter().enumerate() {
        let says: f64 = row.iter().zip(six).map(|(m, j)| m * j).sum();
        assert!(
            (a[i] - b[i] - says).abs() < 0.01 * says.abs(),
            "{} and not {says} along {i}",
            a[i] - b[i]
        );
    }
}

/// A plain that leans by 9 degrees, with a level place 40 m wide in it, 45 m to the
/// side of where the ship comes down.
struct Hillside(DVec3);
impl Relief for Hillside {
    fn column(&self, up: DVec3) -> oxel_ground::Column {
        const RADIUS: f64 = 1737.4e3;
        let [x, z] = [
            DVec3::Y.cross(self.0).normalize(),
            self.0.cross(DVec3::Y.cross(self.0)).normalize(),
        ]
        .map(|way| way.dot(up) * RADIUS);
        let leans = |x: f64| x * 9_f64.to_radians().tan();
        let height = if (x - 45.).hypot(z) < 20. {
            leans(45.)
        } else {
            leans(x.clamp(-500., 500.))
        };
        oxel_ground::Column {
            height,
            soil: [0., 0., 0., 0.],
            hardness: 1.,
            joints: 0.,
            moisture: 0.,
            ..oxel_ground::Column::default()
        }
    }
    fn highest(&self) -> f64 {
        100.
    }
    fn colour(&self, _: DVec3) -> [f32; 3] {
        [0.2; 3]
    }
}

/// It does not stand askew where something flat is in reach.
#[test]
fn a_ship_that_lands_by_itself_takes_flatter_ground() {
    let up = DVec3::new(0.3, 0.1, 0.8).normalize();
    let sky = Arc::new(Sky::solar().with_relief("Moon", Hillside(up)));
    let (mut f, mut worlds) = (standing(&sky), Worlds::new(sky.clone()));
    f.legs(true);
    (f.nose, f.pilot.power) = (Nose::Hover, Power::Climb(8.));
    wait(&mut f, &mut worlds, 15., 1. / 60.);
    assert!(f.instruments().height > 80., "{:?}", f.instruments());
    let (mut hand, end) = (Auto::land(), f.time.seconds() + 300.);
    while !hand.done() && f.time.seconds() < end {
        let hands = hand.fly(&mut f);
        f.advance(&mut worlds, &hands, 1. / 60.);
    }
    let leans = f.instruments().up.y.clamp(-1., 1.).acos().to_degrees();
    assert!(
        hand.done() && leans < 2.,
        "it stands {leans} degrees askew: {:?}",
        f.instruments()
    );
}

/// Too low for a course, and without air: it falls with full tanks when somebody tells it
/// to land. It stands still over its place, and not a foot breaks off.
#[test]
fn a_ship_that_falls_low_over_the_moon_is_caught() {
    let sky = sky();
    let moon = sky.find("Moon").unwrap();
    let planet = sky.planet(moon);
    let up = DVec3::new(0.3, 0.1, 0.8).normalize();
    let ground = planet.land(up, 0., 0.);
    for (height, fast) in [(300., 40.), (500., 60.), (900., 80.)] {
        let turn = planet.turn(Time(0), 0.);
        let (p, v) = planet.to_free(turn, planet.shape().point(up, ground + height), up * -fast);
        let mut f = Flight::flying(
            sky.clone(),
            Arc::new(Design::lander()),
            Time(0),
            Free { about: moon, p, v },
        );
        f.ship.at.q = DQuat::from_rotation_arc(DVec3::Y, p.normalize());
        let (mut worlds, mut hand, mut news) = (Worlds::new(sky.clone()), Auto::land(), vec![]);
        let mut rocks: f64 = 0.;
        while !hand.done() && f.time.seconds() < 200. {
            let hands = hand.fly(&mut f);
            news.extend(f.advance(&mut worlds, &hands, 1. / 60.));
            let i = f.instruments();
            if (0.5..15.).contains(&i.height) {
                rocks = rocks.max(i.up.y.clamp(-1., 1.).acos().to_degrees());
            }
        }
        news.extend(wait(&mut f, &mut worlds, 3., 1. / 60.));
        let hits = |n: &News| {
            matches!(n, News::Touched { down, .. } if *down > 2.) || matches!(n, News::Lost(_))
        };
        assert!(
            hand.done() && !news.iter().any(hits),
            "from {height} m at {fast} m/s: {news:?}"
        );
        assert!(rocks < 8., "it rocks by {rocks} degrees");
    }
}
