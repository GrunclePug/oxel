//! A ship that is flown by the hand of [`Auto`], against what flown ships
//! needed and what people could land with. The targets live in
//! `crates/oxel-space/data/expected.json`.
use super::space::TARGETS;
use crate::{Bench, Rig, tick, ticks};
use glam::{DQuat, DVec3};
use oxel_space::{
    Around, Auto, Bubble, Controls, Design, Event, Flight, Footing, Free, Globe, Instruments, News,
    Rough, Set, Shape, Ship, Sky, Stand, VACUUM, Worlds,
};
use oxel_systems::Time;
use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use std::{f64::consts::FRAC_PI_2, sync::Arc};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "ship/up-to-an-orbit",
        "Humble, Henry and Larson 1995, Space Propulsion Analysis and Design, losses of a Saturn V",
        launch,
    ),
    Rig::new(
        "ship/down-to-the-moon",
        "NASA TN D-6850, 1972, and LPI 2013: six landings with a crew",
        land,
    ),
    Rig::new(
        "ship/enough-for-the-moon",
        "Apollo by the Numbers, NASA SP-4029, 2000, and Shaqqah and others 2022: ten pilots",
        budget,
    ),
    Rig::new(
        "ship/drop-on-its-legs",
        "NASA TN D-6850, 1972, what the legs of the lander had to take",
        drop,
    ),
];

const LUNA: f64 = 1.62;
/// Speed changes of Apollo 11 from its orbit around the Earth to the ground, m/s.
const TRIP: [f64; 4] = [3182., 889., 48., 2112.];
/// What of that is flown by hand: 104 s from a height of 150 m, m/s.
const LAST: f64 = 104. * LUNA;
/// Share of a tank that stays in it.
const STUCK: f64 = 0.02;

fn sky() -> Arc<Sky> {
    let sky = Sky::solar().with_relief("Moon", Rough::moon());
    Arc::new(sky.with_relief("Earth", Rough::earth()))
}

/// Lets a hand fly until it is done and the ship sleeps or `until` says so.
fn fly(
    f: &mut Flight,
    hand: &mut Auto,
    span: f64,
    mut look: impl FnMut(&Flight, &Instruments, &[News]) -> bool,
) -> Worlds {
    let mut worlds = Worlds::new(f.sky.clone());
    let end = f.time.seconds() + 86400.;
    while f.time.seconds() < end {
        let controls = hand.fly(f);
        let news = f.advance(&mut worlds, &controls, span);
        if look(f, &f.instruments(), &news) {
            return worlds;
        }
    }
    panic!("nothing came of it in a day");
}

/// m/s that a set of engines gives from one mass to another.
fn gives(ship: &Ship, set: Set, from: f64, to: f64) -> f64 {
    let [thrust, flow] = ship.strength(set, 0.);
    thrust / flow * (from / to).ln()
}

/// The ship as heavy as it is 150 m above the Moon, after it left an orbit
/// around the Earth with full tanks, and what it weighed there.
fn arriving() -> (Ship, f64) {
    let mut ship = Ship::new(Arc::new(Design::lander()));
    let full = ship.weighed.mass;
    let [thrust, flow] = ship.strength(Set::Main, 0.);
    let main = TRIP.iter().sum::<f64>() - LAST;
    let burnt = full * (1. - (-main * flow / thrust).exp());
    let share = 1. - burnt / ship.fuel(0..2);
    for k in &mut ship.stores[..2] {
        k.liquid *= share;
    }
    // One step in the void weighs it again.
    let around = Around {
        pull: &|_| DVec3::ZERO,
        spin: DVec3::ZERO,
        air: VACUUM,
        nose: 0.,
        wind: DVec3::ZERO,
    };
    ship.tick(&around, None, tick());
    (ship, full)
}

fn launch(bench: &mut Bench) {
    let sky = sky();
    let planet = sky.find("Earth").expect("the sky has an Earth");
    // As far north as the pads in Florida.
    let up = DVec3::new(28.5_f64.to_radians().cos(), 28.5_f64.to_radians().sin(), 0.);
    let globe = &sky.planet(planet).globe;
    let place = globe.owner_at(up).place(globe.shape.point(up, 0.));
    let sea = globe.shape.radius;
    let design = Arc::new(Design::on_booster());
    let mut f = Flight::standing(sky.clone(), design, Time(0), place, 0.);
    let mut hand = Auto::launch(FRAC_PI_2, 180e3);
    // What the engines give, whichever way they push.
    let (mut given, mut before, mut path) = (0., 0., vec![]);
    fly(&mut f, &mut hand, tick(), |f, i, _| {
        let now = f.time.seconds();
        given += f.ship.thrust() / f.ship.weighed.mass * (now - before);
        before = now;
        if path.last().is_none_or(|p: &[f64; 2]| now - p[0] > 5.) {
            path.push([now, i.altitude / 1e3]);
        }
        i.orbit.low > sea + 150e3
    });
    let i = f.instruments();
    bench.target(&TARGETS, "s-orbit", given + i.reserve);
    bench.within(
        "speed that the climb took to 180 km, a Saturn V took 9267 to 176 km",
        "m/s",
        given,
        8900.0..=9700.,
    );
    bench.within(
        "highest point of the orbit",
        "km",
        (i.orbit.high - sea) / 1e3,
        150.0..=250.,
    );
    bench.curve("climb", ["time, s", "height, km"], path);
}

/// From a round orbit 60 km up, with what is left after the way there.
fn land(bench: &mut Bench) {
    let sky = sky();
    let luna = sky.find("Moon").expect("the sky has a Moon");
    let r = sky.planet(luna).shape().radius + 60e3;
    let v = (sky.planet(luna).gm / r).sqrt();
    let at = Free {
        about: luna,
        p: DVec3::X * r,
        v: DVec3::new(0., 0.3, -0.954).normalize() * v,
    };
    let (mut touch, mut took, mut lost, mut slid, mut deep) = (vec![], vec![], 0, 0_f64, vec![]);
    for rate in [30., 60., 144.] {
        let mut f = Flight::flying(sky.clone(), Arc::new(Design::lander()), Time(0), at);
        for k in &mut f.ship.stores[..2] {
            k.liquid *= 0.32;
        }
        let (mut given, mut before) = (0., 0.);
        let parts = f.ship.has.iter().filter(|h| **h).count();
        let mut first = None;
        let mut worlds = fly(&mut f, &mut Auto::land(), 1. / rate, |f, _, news| {
            let now = f.time.seconds();
            given += f.ship.thrust() / f.ship.weighed.mass * (now - before);
            before = now;
            for n in news {
                if let News::Touched { down, along } = *n {
                    first.get_or_insert(down);
                    slid = slid.max(along);
                }
            }
            f.ship.asleep
        });
        touch.push(first.expect("the ship touched down before it slept"));
        let Bubble::Ground { stand, .. } = f.bubble() else {
            panic!("it lies on no ground")
        };
        let place = stand.place(f.ship.at.p);
        worlds
            .at(place)
            .step_with(rate.recip(), place.on(0), |ground, origin, _| {
                deep.extend(f.ship.legs.iter().map(|l| {
                    let foot = stand.place(f.ship.place(f.ship.foot(l)));
                    let [x, _, z] = foot.on(0).relative_to(origin);
                    ground.rut(x, z)
                }));
            });
        took.push(given);
        lost += parts - f.ship.has.iter().filter(|h| **h).count();
    }
    let spread = |v: &[f64]| {
        v.iter().copied().fold(f64::MIN, f64::max) - v.iter().copied().fold(f64::MAX, f64::min)
    };
    bench.target(&TARGETS, "s-touch-real", touch[1]);
    bench
        .within(
            "touchdown speed, apart at 30, 60 and 144 steps a second",
            "m/s",
            spread(&touch),
            0.0..=0.15,
        )
        .must();
    // `s-left` asks for a landing by a person and stays open.
    bench.within(
        "speed that the landing took from 60 km up, Apollo 11 took 2112 from 15 km",
        "m/s",
        took[1],
        1700.0..=2112.,
    );
    bench
        .within(
            "delta-v, apart at 30, 60 and 144 steps a second",
            "m/s",
            spread(&took),
            0.0..=60.,
        )
        .must();
    deep.sort_by(f64::total_cmp);
    bench.target(&TARGETS, "s-pad", deep[deep.len() / 2]);
    bench.within(
        "fastest slide of a pad when it touches",
        "m/s",
        slid,
        0.0..=1.22,
    );
    bench
        .within("parts lost", "1", lost as f64, 0.0..=0.)
        .must();
}

/// Full tanks in orbit around the Earth, all of the way to the ground of the Moon.
fn budget(bench: &mut Bench) {
    let ship = Ship::new(Arc::new(Design::lander()));
    let (light, full) = arriving();
    let empty = full - (1. - STUCK) * ship.fuel(0..4);
    let small = gives(&ship, Set::Landing, light.weighed.mass, empty);
    let main = TRIP.iter().sum::<f64>() - LAST;
    bench.target(&TARGETS, "s-moon", main + small);
    bench.target(&TARGETS, "s-margin", small - LAST);

    // The stick all the way to one side, from rest and with cold jets.
    let turn = |ship: &Ship| {
        let sky = sky();
        let earth = sky.find("Earth").expect("the sky has an Earth");
        let worst = [DVec3::X, DVec3::Z].map(|axis| {
            let at = Free {
                about: earth,
                p: DVec3::X * 8e6,
                v: DVec3::Y * 7e3,
            };
            let mut f = Flight::flying(sky.clone(), ship.design.clone(), Time(0), at);
            (f.ship.stores, f.ship.at.w) = (ship.stores.clone(), DVec3::ZERO);
            let controls = Controls {
                turn: axis,
                ..Controls::default()
            };
            let mut fastest = 0_f64;
            // About a tenth of a second at a time, once the valves are open.
            let bit = ticks(0.1);
            for _ in 0..10 {
                let before = f.ship.at.w;
                for _ in 0..bit {
                    f.tick(&controls, None, tick());
                }
                fastest = fastest.max((f.ship.at.w - before).length() / (f64::from(bit) * tick()));
            }
            fastest.to_degrees()
        });
        worst[0].min(worst[1])
    };
    bench.target(&TARGETS, "s-turn-full", turn(&ship));
    bench.target(&TARGETS, "s-turn-land", turn(&light));

    // It falls once all sideways energy lifts its middle over two pads.
    let feet: Vec<DVec3> = light.legs.iter().map(|l| light.foot(l)).collect();
    let tall = light.weighed.centre.y - feet[0].y;
    // Once around, in the order in which the design lists them.
    let stance = [[0, 1], [1, 3], [3, 2], [2, 0]]
        .map(|[a, b]| {
            let edge = (feet[b] - feet[a]).with_y(0.).normalize();
            let arm = (light.weighed.centre - feet[a]).with_y(0.);
            (arm - edge * arm.dot(edge)).length()
        })
        .into_iter()
        .fold(f64::INFINITY, f64::min);
    let lean = (stance / tall).atan() - 12_f64.to_radians();
    bench.target(
        &TARGETS,
        "s-tip",
        (2. * LUNA * tall.hypot(stance) * (1. - lean.cos())).sqrt(),
    );
}

/// Flat rock.
struct Rock;
impl Ground for Rock {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
    fn height(&self, _: f64, _: f64) -> f64 {
        0.
    }
    fn strength(&self, _: f64, _: f64, _: f64, _: f64) -> Option<Strength> {
        None
    }
    fn apply(&mut self, _: Contact) {}
}

/// The fastest fall that breaks nothing, on rock, 1.2 m/s sideways.
fn drop(bench: &mut Bench) {
    let globe = Globe::new(
        0,
        Shape {
            radius: 6.4e9,
            flat: 0.,
        },
    );
    let mut pad = globe.place(DVec3::new(0.6, 0.5, 0.62).normalize() * 6.4e9);
    pad.local[1] = 0.;
    let stand = Stand::new(globe.chart(pad.chart), pad);
    let weight = |_: DVec3| DVec3::NEG_Y * LUNA;
    let around = Around {
        pull: &weight,
        spin: DVec3::ZERO,
        air: VACUUM,
        nose: 0.,
        wind: DVec3::ZERO,
    };
    let holds = |down: f64, dt: f64| {
        let (mut s, _) = arriving();
        s.put(DVec3::ZERO, DVec3::Y * 0.1, DQuat::IDENTITY);
        s.at.v = DVec3::new(1.2, -down, 0.);
        let mut time = 0.;
        while !s.asleep && time < 20. {
            let mut feet = Footing {
                ground: &mut Rock,
                stand,
                origin: stand.anchor.on(0),
            };
            if s.tick(&around, Some(&mut feet), dt)
                .iter()
                .any(|e| matches!(e, Event::Torn { .. }))
            {
                return false;
            }
            time += dt;
        }
        s.asleep && (s.at.q * DVec3::Y).y > 0.99
    };
    let most = |dt: f64| {
        let (mut low, mut high) = (0.5, 12.);
        while high - low > 0.01 {
            let mid = 0.5 * (low + high);
            if holds(mid, dt) {
                low = mid
            } else {
                high = mid
            }
        }
        low
    };
    let all = [30., 60., 144., 240.].map(|rate: f64| most(1. / rate));
    bench.target(
        &TARGETS,
        "s-touch-down",
        all.iter().copied().fold(f64::MAX, f64::min),
    );
    let apart =
        all.iter().copied().fold(0., f64::max) / all.iter().copied().fold(f64::MAX, f64::min) - 1.;
    bench
        .within(
            "the same, apart at 30, 60, 144 and 240 steps a second, over it",
            "1",
            apart,
            0.0..=0.1,
        )
        .must();
}
