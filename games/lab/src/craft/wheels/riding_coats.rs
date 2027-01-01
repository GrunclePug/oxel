use super::*;
use crate::craft::coats::Wardrobe;
use oxel_coat::{Air, Coat, Motion, Settings, Stuff};
use oxel_ground::Column;
use oxel_walker::draw::SEGMENTS;
use std::slice::from_mut;

/// Deposits share the same load path in or out of the saddle.
#[test]
fn the_pegs_carry_the_mud_on_the_riders_boots_and_coat() {
    let mut world = Domain::new_empty(|_| Column::default());
    let mut wardrobe = Wardrobe::default();
    let settings = Settings::default();
    let mut walker = (crate::craft::person::CARD.build)();
    walker.place(&mut world, Location::ZERO, 0.);
    let mut on_foot = walker.show(&world);
    wardrobe.dress(&mut world, from_mut(&mut on_foot), &settings, None, true);
    let mut dirt = 0.;
    wardrobe.mark(&mut on_foot, |worn| {
        assert_eq!(worn.len(), SEGMENTS.len());
        for i in [0, 1, 2, 3, 7, 12] {
            let layer = worn[i].as_mut().expect("boot, shin, jacket or glove");
            layer.spread(Stuff::Mud, 2.5, 0.6, |_| true);
            layer.spread(Stuff::Water, 1., 1., |_| true);
            dirt += layer.kg();
        }
    });
    assert!(dirt > 0.3);
    walker.dressed(&mut world, &on_foot);
    let heavy = walker.walker().unwrap().mass();
    let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
    bike.place(&mut world, Location::ZERO, 0.);
    bike.steer(Some(&Helm::default()), 1. / 60.);
    let mut seated = bike.show(&world);
    wardrobe.dress(&mut world, from_mut(&mut seated), &settings, None, true);
    let mut splat = 0.;
    wardrobe.mark(&mut seated, |parts| {
        for layer in parts.iter_mut().flatten() {
            layer.spread(Stuff::Mud, 1.4, 0.55, |p| p[1] < 0.);
            splat += layer.kg();
        }
    });
    bike.dressed(&mut world, &seated);
    assert!(splat > 0.3);
    assert!((bike.with.mass() - 204. - heavy - splat).abs() < 1e-7);
    let stains = crate::craft::coats::finish(&seated);
    let mut visitor = walker.show(&world);
    wardrobe.visit(&mut visitor, stains.dismounted(), true);
    let visible = crate::craft::coats::finish(&visitor);
    assert_ne!(visible, Default::default());
    let mut dry = walker.show(&world);
    wardrobe.dress(&mut world, from_mut(&mut dry), &settings, None, true);
    walker.dressed(&mut world, &dry);
    assert!((walker.walker().unwrap().mass() - heavy).abs() < 1e-7);
}

#[test]
fn the_displayed_tread_follows_the_wheel_through_a_full_turn() {
    use glam::DQuat;
    let mut world = Domain::new_empty(|_| Column::default());
    let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
    bike.place(&mut world, Location::ZERO, 0.);
    for hz in [30, 60, 144] {
        for speed in [-120., 120.] {
            let phase = speed / f64::from(hz);
            let view = |bike: &mut Rolls, fraction: f64| {
                bike.with.wheels[0].steer = 0.22 * fraction;
                bike.with.wheels[0].spin = phase * fraction;
                bike.with.sync_wheels();
                bike.show(&world)
            };
            let before = view(&mut bike, 0.);
            let after = view(&mut bike, 1.);
            let mid = view(&mut bike, 0.5);
            let drawn = before.towards(&after, 0.5);
            let front = before.contacts[0].part;
            let actual = DQuat::from_array(drawn.parts[front].turn);
            let wanted = DQuat::from_array(mid.parts[front].turn);
            let error = actual.angle_between(wanted);
            assert!(
                error < 1e-6,
                "{hz} Hz at {speed} rad/s, tread off by {}°",
                error.to_degrees()
            );
        }
    }
}

/// Spin the muddy tyres over a dry floor. The only soil available
/// to the rest of the machine is what the two treads throw.
#[test]
fn the_front_tyre_sprays_the_fork_and_the_engine_case() {
    for hz in [30, 60, 144] {
        let dt = 1. / f64::from(hz);
        let mut world = Domain::new_empty(|_| Column::default());
        let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
        bike.place(&mut world, Location::ZERO, 0.);
        bike.steer(Some(&Helm::default()), dt);
        let mut wardrobe = Wardrobe::default();
        let settings = Settings::default();
        let mut seated = bike.show(&world);
        wardrobe.dress(&mut world, from_mut(&mut seated), &settings, Some(dt), true);
        let wheels = seated.contacts.iter().map(|c| c.part).collect::<Vec<_>>();
        let mut start = 0.;
        wardrobe.mark(&mut seated, |parts| {
            for &hub in &wheels {
                let tyre = parts[hub].as_mut().expect("wheel coat");
                let rim = tyre
                    .surface()
                    .spots
                    .iter()
                    .map(|s| s.at[1].hypot(s.at[2]))
                    .fold(0., f32::max);
                let tread = |at: [f32; 3]| at[1].hypot(at[2]) > 0.9 * rim;
                tyre.spread(Stuff::Mud, 3.6, 0.72, tread);
                tyre.spread(Stuff::Water, 1.7, 1., tread);
                start += tyre.by_stuff()[Stuff::Mud as usize];
            }
        });
        assert!(start > 0.2);
        let mut in_flight = 0;
        for k in 0..hz {
            let t = f64::from(k) * dt;
            for wheel in &mut bike.with.wheels {
                wheel.omega = 52. * (3. * t).min(1.);
                wheel.spin += wheel.omega * dt;
            }
            bike.with.sync_wheels();
            world.step_among(dt, Controls::default(), Some(bike.at()), &mut []);
            in_flight = in_flight.max(world.particles().len());
            seated = bike.show(&world);
            wardrobe.dress(&mut world, from_mut(&mut seated), &settings, Some(dt), true);
        }
        let mut mud = [0.; 13];
        wardrobe.mark(&mut seated, |parts| {
            for (k, part) in parts.iter().enumerate().take(mud.len()) {
                mud[k] = part
                    .as_ref()
                    .map_or(0., |p| p.by_stuff()[Stuff::Mud as usize]);
            }
        });
        eprintln!(
            "{hz} Hz spin {in_flight} grains, {start} kg dry on the tread at rest, {mud:?} kg left"
        );
        assert!(in_flight > 0);
        assert!(mud.iter().sum::<f64>() <= start + 1e-5);
        assert!(
            mud[5] > 0.001 && mud[0] > 0.004,
            "{hz} Hz: engine and fork missed the spray"
        );
    }
}

/// The tyre and jacket expose the same soil to very different motion.
#[test]
fn the_motorcycle_tread_throws_clods_while_the_jacket_dries() {
    let mut world = Domain::new_empty(|_| Column::default());
    let mut bike = Rolls::new(&models::MOTORCYCLE, 8);
    bike.place(&mut world, Location::ZERO, 0.);
    bike.steer(Some(&Helm::default()), 1. / 60.);
    let mut wardrobe = Wardrobe::default();
    let mut seated = bike.show(&world);
    wardrobe.dress(
        &mut world,
        from_mut(&mut seated),
        &Settings::default(),
        None,
        true,
    );
    let rear = seated.contacts.last().unwrap().part;
    let tyre = &seated.coats.as_ref().unwrap()[rear].as_ref().unwrap().cut;
    for hz in [30, 60, 144] {
        let mut wheel = Coat::new(tyre.surface.clone(), tyre.base);
        let rim = tyre
            .surface
            .spots
            .iter()
            .map(|s| s.at[1].hypot(s.at[2]))
            .fold(0., f32::max);
        let tread = |p: [f32; 3]| p[1].hypot(p[2]) > 0.91 * rim;
        wheel.spread(Stuff::Mud, 3.6, 0.6, tread);
        wheel.spread(Stuff::Water, 1.8, 1., tread);
        let start = wheel.by_stuff()[Stuff::Mud as usize];
        assert!(start > 0.05);
        let mut gone = Vec::new();
        let mut previous = 0.;
        for spin in [1., 60.] {
            for _ in 0..hz / 2 {
                let motion = Motion {
                    spin: [spin, 0., 0.],
                    ..Motion::default()
                };
                wheel.step(&motion, &Air::default(), 1. / f64::from(hz), &mut gone);
            }
            let tossed = gone.iter().map(|p| p.of(Stuff::Mud)).sum::<f64>();
            let left = wheel.by_stuff()[Stuff::Mud as usize];
            assert!((start - left - tossed).abs() < 1e-6);
            if spin > 1. {
                assert!(tossed - previous > 0.4 * start);
                assert!(
                    gone.iter()
                        .any(|p| p.of(Stuff::Mud) > 0.
                            && glam::DVec3::from(p.velocity).length() > 5.)
                );
            } else {
                assert!(tossed < 0.2 * start);
            }
            previous = tossed;
        }
    }
    let jacket = &seated.rider_coats.as_ref().unwrap()[7]
        .as_ref()
        .unwrap()
        .cut;
    let mut coat = Coat::new(jacket.surface.clone(), jacket.base);
    coat.spread(Stuff::Mud, 0.25, 0.55, |_| true);
    coat.spread(Stuff::Water, 0.12, 1., |_| true);
    let start = coat.by_stuff();
    let air = Air {
        humidity: 0.25,
        sun: oxel_coat::Sunshine {
            beam: 820.,
            ..oxel_coat::Sunshine::NONE
        },
        wind: [0., 0., -8.],
        ..Air::default()
    };
    let mut gone = Vec::new();
    for _ in 0..480 {
        coat.step(&Motion::default(), &air, 0.25, &mut gone);
    }
    let water = Stuff::Water as usize;
    let out = gone.iter().map(|p| p.of(Stuff::Water)).sum::<f64>();
    assert!(coat.by_stuff()[water] + out < start[water] * 0.98);
    assert!(coat.by_stuff()[Stuff::Mud as usize] > 0.);
}
