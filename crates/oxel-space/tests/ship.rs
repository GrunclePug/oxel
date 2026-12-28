//! What must hold for any ship: nothing comes from nothing.
use glam::{DMat3, DQuat, DVec3};
use oxel_ground::Location;
use oxel_space::*;
use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use std::sync::Arc;

const DT: f64 = 1. / 60.;

fn space<'a>(pull: &'a dyn Fn(DVec3) -> DVec3) -> Around<'a> {
    Around {
        pull,
        spin: DVec3::ZERO,
        air: VACUUM,
        nose: 0.,
        wind: DVec3::ZERO,
    }
}
fn still(_: DVec3) -> DVec3 {
    DVec3::ZERO
}
fn spin(s: &Ship) -> DVec3 {
    let r = DMat3::from_quat(s.at.q);
    r * s.weighed.inertia * r.transpose() * s.at.w + s.at.q * s.wheels
}

#[test]
fn a_tumbling_ship_keeps_its_spin_and_its_energy() {
    let mut s = Ship::new(Arc::new(Design::on_booster()));
    s.at.w = DVec3::new(0.02, 0.9, 0.3);
    s.wheels = DVec3::new(3000., -2000., 1000.);
    let (l, e) = (spin(&s), 0.5 * s.at.w.dot(spin(&s) - s.at.q * s.wheels));
    for _ in 0..60 * 300 {
        s.tick(&space(&still), None, DT);
    }
    let (l2, e2) = (spin(&s), 0.5 * s.at.w.dot(spin(&s) - s.at.q * s.wheels));
    assert!((l2 - l).length() < 1e-6 * l.length(), "{l} became {l2}");
    assert!((e2 / e - 1.).abs() < 5e-3, "{e} J became {e2}");
}

#[test]
fn a_ship_that_breaks_keeps_mass_momentum_and_spin() {
    let mut s = Ship::new(Arc::new(Design::on_booster()));
    for k in &mut s.stores {
        k.liquid *= 0.37;
    }
    s.at.v = DVec3::new(100., 20., -3.);
    s.at.w = DVec3::new(0.2, -0.1, 0.4);
    s.tick(&space(&still), None, DT);
    let sum = |all: &[&Ship]| {
        let mass: f64 = all.iter().map(|s| s.weighed.mass).sum();
        let push: DVec3 = all.iter().map(|s| s.at.v * s.weighed.mass).sum();
        (
            mass,
            push,
            all.iter()
                .map(|s| spin(s) + s.at.p.cross(s.at.v * s.weighed.mass))
                .sum::<DVec3>(),
        )
    };
    let a = sum(&[&s]);
    let other = s.drop_stage().expect("it has a booster");
    let b = sum(&[&s, &other]);
    assert!(
        (a.0 - b.0).abs() < 1e-6 && (a.1 - b.1).length() < 1e-4 * a.1.length().sqrt(),
        "{a:?} became {b:?}"
    );
    assert!(
        (a.2 - b.2).length() < 1e-9 * a.2.length(),
        "{a:?} became {b:?}"
    );
    assert!(s.weighed.mass < 70e3 && other.weighed.mass > 130e3);
}

#[test]
fn an_engine_gives_what_its_fuel_is_worth() {
    let mut s = Ship::new(Arc::new(Design::lander()));
    let (before, m0) = (s.weighed.mass, s.weighed.mass);
    for m in s.motors.iter_mut().filter(|m| m.set == Set::Main) {
        m.order = 1.;
    }
    let mut push = 0.;
    for _ in 0..60 * 60 {
        s.tick(&space(&still), None, DT);
        push += s.thrust() * DT;
        // Nobody steers, and its middle is not quite over the engines.
        (s.at.q, s.at.w) = (DQuat::IDENTITY, DVec3::ZERO);
    }
    // Nothing is lost on the way out of the tanks.
    assert!(
        (s.weighed.mass + s.gone - before).abs() < 1e-6,
        "{} kg are missing",
        before - s.weighed.mass - s.gone
    );
    let impulse = push / s.gone / 9.80665;
    assert!((impulse / 364. - 1.).abs() < 0.01, "{impulse} s");
    let ideal = impulse * 9.80665 * (m0 / s.weighed.mass).ln();
    assert!(
        (s.at.v.length() / ideal - 1.).abs() < 2e-3,
        "{} m/s of {ideal}",
        s.at.v.length()
    );
}

/// Flat ground of one hardness that remembers what pressed on it.
struct Flat {
    shear: Option<f64>,
    took: DVec3,
}
impl Ground for Flat {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
    fn height(&self, _: f64, _: f64) -> f64 {
        0.
    }
    fn strength(&self, _: f64, _: f64, _: f64, _: f64) -> Option<Strength> {
        self.shear.map(|shear_pa| Strength {
            shear_pa,
            ..Strength::default()
        })
    }
    fn apply(&mut self, c: Contact) {
        self.took += DVec3::from_array(c.impulse);
    }
}
/// A flat world is a globe too large to notice.
fn plain() -> Stand {
    let globe = Globe::new(
        0,
        Shape {
            radius: 6.4e9,
            flat: 0.,
        },
    );
    let pad = globe.place(DVec3::new(0.6, 0.5, 0.62).normalize() * 6.4e9);
    let mut at = pad;
    at.local[1] = 0.;
    Stand::new(globe.chart(pad.chart), at)
}

#[test]
fn a_drop_ends_at_rest_and_the_ground_took_what_the_ship_lost() {
    let stand = plain();
    for (down, along, left) in [(1.2, 0.6, 0.25), (3.05, 1.2, 0.02)] {
        let mut s = Ship::new(Arc::new(Design::lander()));
        for (k, share) in s.stores.iter_mut().zip([0.045, 0.045, 0.5, 0.5]) {
            k.liquid *= share;
        }
        s.tick(&space(&still), None, DT);
        s.put(DVec3::ZERO, DVec3::Y * 0.2, DQuat::IDENTITY);
        s.at.v = DVec3::new(along, -down, 0.);
        let start = s.at.v * s.weighed.mass;
        let mass = s.weighed.mass;
        let mut flat = Flat {
            shear: None,
            took: DVec3::ZERO,
        };
        let origin: Location = stand.anchor.on(0);
        let weight = |_: DVec3| DVec3::NEG_Y * 1.62;
        let (mut events, mut time) = (vec![], 0.);
        while !s.asleep && time < 20. {
            let mut feet = Footing {
                ground: &mut flat,
                stand,
                origin,
            };
            events.extend(s.tick(&space(&weight), Some(&mut feet), DT));
            time += DT;
        }
        assert!(s.asleep, "still moving after 20 s: {:?}", s.at);
        // It took the weight for as long as it lasted, and the speed.
        let owed = start + DVec3::NEG_Y * 1.62 * mass * time;
        assert!(
            (flat.took - owed).length() < 2e-3 * owed.length(),
            "{} instead of {owed}",
            flat.took
        );
        assert!(
            !events.iter().any(|e| matches!(e, Event::Torn { .. })),
            "{events:?}"
        );
        let spare = s.legs.iter().map(|l| 0.6 - l.spent).fold(1., f64::min);
        assert!(spare > left, "{spare} m of stroke left after {down} m/s");
        // Upright, and it lies as still as a stone.
        assert!((s.at.q * DVec3::Y).y > 0.999);
        let place = s.at;
        for _ in 0..600 {
            let mut feet = Footing {
                ground: &mut flat,
                stand,
                origin,
            };
            assert!(s.tick(&space(&weight), Some(&mut feet), DT).is_empty());
        }
        assert_eq!(s.at, place);
    }
}

/// Water so deep, m, without waves, that remembers what it was pushed.
struct Sea {
    deep: f64,
    got: DVec3,
}
impl Sea {
    fn new(deep: f64) -> Self {
        Self {
            deep,
            got: DVec3::ZERO,
        }
    }
}
impl Ground for Sea {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -self.deep,
            water_depth: self.deep,
            ..Surface::default()
        }
    }
    fn stir(&mut self, _: [f64; 3], impulse: [f64; 3]) -> [f64; 3] {
        self.got += DVec3::from_array(impulse);
        impulse
    }
}
/// A light lander in the axes of a stand, its feet or its bottom at a height, m.
fn light(own: f64, height: f64) -> Ship {
    let mut s = Ship::new(Arc::new(Design::lander()));
    for k in &mut s.stores[..2] {
        k.liquid *= 0.05;
    }
    s.tick(&space(&still), None, DT);
    s.put(DVec3::Y * own, DVec3::Y * height, DQuat::IDENTITY);
    s
}
/// One step above that ground, where `g` m/s² pull down.
fn step(s: &mut Ship, ground: &mut dyn Ground, stand: Stand, g: f64, dt: f64) -> Vec<Event> {
    let mut feet = Footing {
        ground,
        stand,
        origin: stand.anchor.on(0),
    };
    s.tick(&space(&|_| DVec3::NEG_Y * g), Some(&mut feet), dt)
}
/// The time to fall from a height is the root of 2 h / g.
#[test]
fn a_drop_takes_as_long_as_gravity_says() {
    let stand = plain();
    for g in [1.62, 9.81] {
        let mut s = light(0., 0.);
        let low = s.legs.iter().map(|l| s.foot(l).y).fold(1., f64::min);
        s.put(DVec3::Y * low, DVec3::Y * 20., DQuat::IDENTITY);
        let mut flat = Flat {
            shear: None,
            took: DVec3::ZERO,
        };
        let mut time = 0.;
        while !s.lies() && time < 10. {
            step(&mut s, &mut flat, stand, g, DT);
            time += DT;
        }
        let law = (40. / g).sqrt();
        assert!((time - law).abs() < 0.05, "{time} s and not {law}");
    }
}
/// What floats goes as deep at any gravity, and bobs as slowly as the root of it says.
#[test]
fn a_ship_swims_as_deep_on_the_moon_and_bobs_more_slowly() {
    let stand = plain();
    let swims = [0.49, 1.62, 9.81, 49.].map(|g| {
        let (mut s, mut sea) = (light(1., -1.5), Sea::new(50.));
        let mut time = 0.;
        while !s.asleep && time < 3000. {
            step(&mut s, &mut sea, stand, g, DT);
            assert!(s.at.p.is_finite() && s.at.v.length() < 20., "at {g} m/s²");
            time += DT;
        }
        assert!(s.asleep && s.afloat, "it does not come to rest at {g} m/s²");
        let low = s.at.p.y;
        // From half a metre too deep, half a period from one turn to the next.
        s.at.p.y -= 0.5;
        s.wake();
        let (mut turns, mut last, mut now) = (vec![], 0., 0.);
        while turns.len() < 2 && now < 100. {
            step(&mut s, &mut sea, stand, g, DT / 4.);
            now += DT / 4.;
            if now > DT && s.at.v.y * last < 0. {
                turns.push(now);
            }
            last = s.at.v.y;
        }
        assert_eq!(turns.len(), 2, "it does not bob at {g} m/s²");
        (g, low, turns[1] - turns[0])
    });
    let (_, low, period) = swims[2];
    for (g, l, p) in swims {
        assert!((l - low).abs() < 0.05, "{swims:?}");
        let law = (9.81 / g).sqrt();
        assert!((p / period / law - 1.).abs() < 0.05, "{swims:?}");
    }
}
/// A piece that broke off sleeps and wakes like a ship, on the ground and in water.
#[test]
fn another_weight_wakes_whoever_sleeps() {
    let stand = plain();
    let mut flat = Flat {
        shear: None,
        took: DVec3::ZERO,
    };
    let (mut sea, mut lies, mut swims) = (Sea::new(50.), light(0., 0.), light(1., -1.5));
    let low = lies.legs.iter().map(|l| lies.foot(l).y).fold(1., f64::min);
    lies.put(DVec3::Y * low, DVec3::Y * 0.01, DQuat::IDENTITY);
    let mut before = 9.81;
    for g in [9.81, 0.17 * 9.81, 9.81] {
        for (s, ground) in [
            (&mut lies, &mut flat as &mut dyn Ground),
            (&mut swims, &mut sea),
        ] {
            if s.asleep {
                // The same weight wakes nobody.
                step(s, ground, stand, before, DT);
                assert!(s.asleep);
                step(s, ground, stand, g, DT);
                assert!(!s.asleep || g == before, "it sleeps on at {g} m/s²");
            }
            let mut time = 0.;
            while !s.asleep && time < 1500. {
                step(s, ground, stand, g, DT);
                time += DT;
            }
            assert!(s.asleep && (s.felt.length() / g - 1.).abs() < 0.03);
        }
        before = g;
    }
}
/// Falls into the sea with this speed and goes on for some seconds. Returns the
/// ship and all that it had to say.
fn splash(v: DVec3, seconds: f64, dt: f64, sea: &mut Sea) -> (Ship, Vec<Event>) {
    let stand = plain();
    let mut s = Ship::new(Arc::new(Design::lander()));
    for k in &mut s.stores[..2] {
        k.liquid *= 0.05;
    }
    s.put(DVec3::Y, DVec3::Y * 0.2, DQuat::from_rotation_x(0.02));
    s.at.v = v;
    let mut events = vec![];
    for _ in 0..(seconds / dt).round() as usize {
        let mut feet = Footing {
            ground: sea,
            stand,
            origin: stand.anchor.on(0),
        };
        events.extend(s.tick(&space(&|_| DVec3::Y * -9.8), Some(&mut feet), dt));
    }
    (s, events)
}

#[test]
fn a_ship_that_comes_down_in_the_sea_floats_and_comes_to_rest() {
    let mut lows = vec![];
    for rate in [30., 60., 144.] {
        // Once its flat bottom of 64 m² is wet, half the water that goes along with
        // a disc shares its momentum, and what its weight adds in 0.2 s.
        let (s, events) = splash(DVec3::Y * -3., 0.2, 1. / rate, &mut Sea::new(50.));
        let along = 4. / 3. * 1000. * (64. / std::f64::consts::PI).powf(1.5);
        let ideal = (3. + 9.8 * 0.2) * s.weighed.mass / (s.weighed.mass + along);
        assert!(
            (-s.at.v.y / ideal - 1.).abs() < 0.15,
            "{} m/s of {ideal} at {rate} steps a second",
            -s.at.v.y
        );
        assert!(matches!(events[..], [Event::Touched { .. }]), "{events:?}");

        let mut sea = Sea::new(50.);
        let (s, events) = splash(DVec3::new(2., -3., 0.), 900., 1. / rate, &mut sea);
        assert!(
            s.asleep && s.afloat && matches!(events[..], [Event::Touched { .. }, Event::Rests]),
            "{events:?}"
        );
        // The six large tanks stand 0.72 m over the bottom and carry it.
        let low = -s.place(DVec3::Y).y;
        let ideal = 0.72 + s.weighed.mass / 1000. / (6. * std::f64::consts::PI * 1.44);
        assert!((low - ideal).abs() < 0.12, "{low} m deep and not {ideal}");
        assert!((s.at.q * DVec3::Y).y > 0.999);
        // The sea has what the ship lost but for the last 3 cm/s, and its currents
        // got none of it.
        let owed = 2. * s.weighed.mass;
        assert!(
            (0.98..1.0).contains(&(s.deep.x / owed)),
            "{} N s of {owed}",
            s.deep.x
        );
        assert_eq!(sea.got, DVec3::ZERO);
        lows.push(low);
    }
    assert!(lows.iter().all(|l| (l - lows[0]).abs() < 0.01), "{lows:?}");
}
