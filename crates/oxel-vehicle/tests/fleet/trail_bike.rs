//! Rider inputs and support on the same road, through the complete wheel solver.
use super::*;
use oxel_vehicle::{DrivingHelp, TyreKind};

const RATES: [i32; 3] = [30, 60, 144];

fn rolling(road: &impl Road, speed: f64) -> Vehicle {
    let mut bike = stands(&fleet::motorcycle(), road);
    bike.velocity = scale(Z, speed);
    for w in &mut bike.wheels {
        w.omega = speed / (w.mount.tyre.radius - w.deflection);
    }
    bike.sync_wheels();
    bike
}

#[test]
fn a_free_machine_has_no_rider_to_hold_it() {
    for hz in RATES {
        for side in [-1., 1.] {
            let dt = 1. / f64::from(hz);
            let mut road = Plain::default();
            let mut bike = rolling(&road, 0.);
            drive(&mut bike, &mut road, dt, 1., brake());
            let empty = Controls {
                engine_off: true,
                ..go(0., 0.)
            };
            let push = side * 0.1 * bike.mass();
            bike.apply_impulse_at_point([push, 0., 0.], add(bike.position, [0., 0.2, 0.]));
            for _ in 0..4 * hz {
                bike.step(dt, empty, &mut road);
                assert_eq!(bike.feet(), [0.; 2]);
                assert_eq!(bike.feels.swing, 0.);
                assert!((bike.mass() - 204.).abs() < 1e-6);
            }
            assert!(
                bike.chassis_grounded && bike.up()[1] < 0.5 && bike.fallen,
                "{hz} Hz: {:?}, {:?}",
                bike.up(),
                bike.feels
            );
            drive(&mut bike, &mut road, dt, 2., empty);
            assert!(bike.chassis_grounded && bike.up()[1] < 0.5);
        }
    }
}

#[test]
fn one_clutch_and_throttle_for_keys_pad_and_a_second_press() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut road = Plain::default();
        let mut initial = rolling(&road, 0.);
        drive(&mut initial, &mut road, dt, 1., brake());
        drive(&mut initial, &mut road, dt, 0.08, go(1., 0.));
        drive(&mut initial, &mut road, dt, 0.08, go(0., 0.));
        let launch = |help, keys| {
            let mut bike = initial.clone();
            let gas = Controls {
                help,
                keys,
                ..go(1., 0.)
            };
            drive(&mut bike, &mut Plain::default(), dt, 2., gas);
            (bike.position, bike.velocity, bike.wheels)
        };
        let keys = launch(DrivingHelp::Full, true);
        // A fresh pedal history used to select a different controller.
        initial.pedal = Default::default();
        for help in [DrivingHelp::Off, DrivingHelp::Some, DrivingHelp::Full] {
            let mut bike = initial.clone();
            drive(
                &mut bike,
                &mut road,
                dt,
                2.,
                Controls { help, ..go(1., 0.) },
            );
            assert_eq!(keys.0, bike.position, "{hz} Hz, {help:?}");
            assert_eq!(keys.1, bike.velocity);
            assert_eq!(keys.2, bike.wheels);
        }
    }
}

#[test]
fn the_twin_pulls_from_the_first_metre_to_a_hundred() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut road = Plain::default();
        let mut bike = rolling(&road, 0.);
        drive(&mut bike, &mut road, dt, 1., brake());
        let mut shifted = false;
        let mut time = 0.;
        while ahead(&bike) < 100. / 3.6 && time < 7. {
            bike.step(
                dt,
                Controls {
                    keys: true,
                    tyre: TyreKind::AllTerrain,
                    ..go(1., 0.)
                },
                &mut road,
            );
            time += dt;
            if (time - 1.).abs() < dt * 0.5 {
                assert_eq!(bike.power.drive.gear, 1);
                assert!(
                    ahead(&bike) > 4.9,
                    "{hz} Hz: {:.1} km/h after 1 s",
                    ahead(&bike) * 3.6
                );
            }
            if bike.power.drive.gear == 2 && !shifted {
                assert!(
                    (15.0..20.).contains(&ahead(&bike)),
                    "first ends at {} m/s",
                    ahead(&bike)
                );
                shifted = true;
            }
            assert!(bike.up()[1] > 0.93 && !bike.fallen);
        }
        assert!(
            shifted && (4.0..5.35).contains(&time),
            "{hz} Hz: 0 to 100 km/h in {time:.2} s"
        );
    }
}

#[test]
fn a_firm_bar_press_rolls_in_and_changes_sides() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        for material in [0, 1, 3] {
            let mut road = Plain {
                material,
                ..Plain::default()
            };
            let mut bike = rolling(&road, 15.);
            let mut rates = [0_f64; 2];
            let mut banks = [0.; 2];
            for i in 0..4 * hz {
                let t = f64::from(i) * dt;
                let side = if t < 0.5 {
                    0.
                } else if t < 2.5 {
                    1.
                } else {
                    -1.
                };
                let gas = (0.4 + 0.3 * (15. - ahead(&bike))).clamp(0., 1.);
                bike.step(
                    dt,
                    Controls {
                        tyre: TyreKind::AllTerrain,
                        ..go(gas, side)
                    },
                    &mut road,
                );
                let [bank, rate] = bike.lean().map(f64::to_degrees);
                assert!(
                    bike.feet() == [0.; 2] && !bike.fallen && !bike.chassis_grounded,
                    "{hz} Hz, material {material}, {t:.3} s at {bank:.2}°"
                );
                let k = usize::from(t >= 2.5);
                rates[k] = rates[k].max(side * rate);
                if i + 1 == hz || i + 1 == 3 * hz {
                    banks[k] = side * bank;
                }
            }
            let [first, second] = rates;
            let road_turn = first > 55. && second > 85. && banks[0] > 24. && banks[1] > 0.;
            let trail_turn = first > 30. && second > 42. && banks[0] > 12. && banks[1] > 0.;
            assert!(
                if material == 0 { road_turn } else { trail_turn },
                "{hz} Hz, material {material}: {rates:?} °/s, {banks:?}°"
            );
        }
    }
}

#[test]
fn the_rider_takes_both_feet_out_of_a_slide() {
    for hz in RATES {
        let mut road = Plain {
            material: 4,
            moisture: 0.85,
            ..Plain::default()
        };
        let mut bike = rolling(&road, 6.);
        bike.velocity = [4., 0., 4.5];
        bike.orientation = turn(Z, -0.35);
        bike.sync_wheels();
        for _ in 0..hz {
            bike.step(1. / f64::from(hz), go(1., 0.), &mut road);
            if bike.speed() > 3. {
                assert_eq!(bike.feet(), [0.; 2], "{hz} Hz, {:?} m/s", bike.velocity);
            }
        }
    }
}

#[test]
fn the_stand_bears_weight_only_where_its_shoe_finds_ground() {
    use oxel_systems::ground::{Strength, Underside};
    struct Verge {
        depth: f64,
        load: f64,
        marks: usize,
    }
    impl Ground for Verge {
        fn sample(&self, x: f64, _: f64) -> Surface {
            Surface {
                soil_depth: if x > 0.2 { self.depth } else { 0. },
                ..Surface::default()
            }
        }
        fn strength(&self, x: f64, _: f64, p: f64, _: f64) -> Option<Strength> {
            (x > 0.2).then_some(Strength {
                sinkage: (p / 250_000. * self.depth).min(self.depth),
                ..Strength::default()
            })
        }
        fn apply_shape(&mut self, c: Contact, _: &Underside) {
            if c.wheel == Some(6) {
                self.load += c.normal_load * c.dt;
                self.marks += 1;
            }
        }
    }
    impl Road for Verge {}
    for hz in RATES {
        for depth in [0., 0.02, 0.45] {
            let dt = 1. / f64::from(hz);
            let mut road = Verge {
                depth,
                load: 0.,
                marks: 0,
            };
            let mut b = rolling(&Plain::default(), 0.);
            for _ in 0..hz {
                b.step(dt, brake(), &mut road);
            }
            b.side_stand(true);
            for k in 0..hz {
                b.step(dt, brake(), &mut road);
                if k < hz / 5 {
                    assert!(b.stand_shoe().is_none());
                }
            }
            assert!(b.stand_shoe().is_some());
            let empty = Controls {
                engine_off: true,
                ..brake()
            };
            for _ in 0..hz * 5 {
                b.step(dt, empty, &mut road);
            }
            let angle = b.lean()[0].to_degrees();
            let shoe = b.stand_shoe().unwrap();
            assert!(
                road.marks > 0 && road.load > 1.,
                "{hz} Hz at {depth} m: shoe {shoe:?}, lean {angle}"
            );
            if depth == 0.45 {
                assert!(
                    b.chassis_grounded && b.fallen,
                    "{hz} Hz: shoe {shoe:?}, lean {angle}"
                );
            } else {
                assert!(
                    !b.chassis_grounded && !b.fallen && (5. ..24.).contains(&angle),
                    "{hz} Hz at {depth} m: shoe {shoe:?}, lean {angle}"
                );
                assert!(
                    b.stand_load() > 100. && shoe[1].abs() <= depth + 0.002,
                    "{hz} Hz at {depth} m: shoe {shoe:?}, {} N",
                    b.stand_load()
                );
                b.side_stand(false);
                for _ in 0..hz * 3 {
                    b.step(dt, empty, &mut road);
                }
                assert!(b.fallen && b.stand_load() == 0.);
            }
        }
    }
}

#[test]
fn the_body_moves_against_the_bike_without_steering_it_in_air() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut road = Plain::default();
        let mut bike = rolling(&road, 15.);
        bike.air.pressure = 0.;
        bike.translate([0., 15., 0.]);
        let from = bike.center_of_mass();
        let (linear, spin) = bike.momenta();
        let mut stroke = 0.0_f64;
        for i in 0..hz {
            let gas = go(0., if i < hz / 2 { 1. } else { -1. });
            bike.step(dt, gas, &mut road);
            let t = f64::from(i + 1) * dt;
            let (p, l) = bike.momenta();
            let gravity = [0., -GRAVITY, 0.];
            let momentum = add(linear, scale(gravity, t * bike.mass()));
            let centre = add(
                from,
                add(scale(linear, t / bike.mass()), scale(gravity, 0.5 * t * t)),
            );
            assert!(
                norm(sub(momentum, p)) < 1e-6,
                "{p:?} instead of {momentum:?}"
            );
            assert!(norm(sub(l, spin)) < 1e-6, "{l:?} instead of {spin:?}");
            assert!(
                norm(sub(bike.center_of_mass(), centre)) < 1e-7,
                "{:?} instead of {centre:?}",
                bike.center_of_mass()
            );
            stroke = stroke.max(bike.stance.as_ref().unwrap().rider_offset()[0].abs());
        }
        assert!((0.02..0.16).contains(&stroke), "body stroke {stroke} m");
    }
}

#[test]
fn set_a_foot_uphill_before_turning_on_a_bank() {
    for hz in RATES {
        for grade in [0.12_f64, -0.12, 0.18, -0.18] {
            let side = -grade.signum();
            let uphill = usize::from(side < 0.);
            let dt = 1. / f64::from(hz);
            let mut road = Slope(grade);
            let mut bike = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
            for _ in 0..hz {
                bike.step(dt, brake(), &mut road);
            }
            let mut out = 0_f64;
            for i in 0..3 * hz {
                let throttle = if 2 * i < hz { 0. } else { 0.45 };
                bike.step(dt, go(throttle, side * 0.75), &mut road);
                if 2 * i <= hz && bike.feels.soles[uphill].is_some() {
                    out = out.max(bike.feet()[uphill]);
                }
                assert!(
                    !bike.chassis_grounded && !bike.fallen,
                    "{hz} Hz, grade {grade}, {i}: {:?} at {:?}",
                    bike.lean(),
                    bike.position
                );
            }
            assert!(
                out > 0.95 && side * bike.yaw() > 0.2 && ahead(&bike) > 1.,
                "{hz} Hz, grade {grade}, foot {out}, {} rad at {} m/s",
                bike.yaw(),
                ahead(&bike)
            );
        }
    }
}

#[test]
fn paddling_alternates_grounded_and_swinging_boots() {
    for hz in RATES {
        for gas in [-1., 0.12] {
            let dt = 1. / f64::from(hz);
            let mut road = Plain::default();
            let mut bike = rolling(&road, 0.);
            drive(&mut bike, &mut road, dt, 1., brake());
            let mut steps = [0; 2];
            let mut ground = [0.; 2];
            let mut support = [None; 2];
            let mut clear = [false; 2];
            for k in 0..3 * hz {
                bike.step(dt, go(gas, 0.), &mut road);
                if k < hz / 3 {
                    continue;
                }
                for i in 0..2 {
                    let Some(sole) = bike.feels.soles[i] else {
                        continue;
                    };
                    let at = add(bike.position, rotate(bike.orientation, sole));
                    if bike.feet()[i] < 0.99 {
                        continue;
                    }
                    if at[1] > 0.024 {
                        clear[i] = true;
                        support[i] = None;
                    } else if at[1] < 0.005 {
                        if clear[i] {
                            steps[i] += 1;
                            clear[i] = false;
                        }
                        if let Some(last) = support[i]
                            && norm(sub(at, last)) < 0.2 * dt
                        {
                            ground[i] += dt;
                        }
                        support[i] = Some(at);
                    }
                }
            }
            assert!(
                steps.into_iter().all(|n| n >= 2) && ground.into_iter().all(|t| t > 0.25),
                "{hz} Hz at {gas} pedal: {steps:?} steps and {ground:?} s planted"
            );
            assert!(gas.signum() * bike.position[2] > 0.6 && !bike.fallen);
            if gas < 0. {
                assert_eq!(bike.power.drive.gear, 0);
            }
        }
    }
}

#[test]
fn no_support_over_a_missing_heel_or_collapsed_snow() {
    #[derive(Default)]
    struct Verge {
        trench: Option<Contact>,
        snow: bool,
        contact: Vec<Contact>,
        shoe: Option<Vec3>,
    }

    impl Ground for Verge {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let verge = x.abs() > 0.16;
            let cut = self.trench.is_some_and(|heel| {
                let offset = sub([x, heel.point[1], z], heel.point);
                let along = dot(offset, heel.forward);
                let cross = offset[0] * heel.forward[2] - offset[2] * heel.forward[0];
                along.abs() < 0.5 * heel.length + 0.015 && cross.abs() < 0.5 * heel.width + 0.015
            });
            Surface {
                height: if cut {
                    -0.45
                } else if verge && !self.snow {
                    0.12
                } else {
                    0.
                },
                snow_depth: if self.snow && x > 0.20 { 0.45 } else { 0. },
                ..Surface::default()
            }
        }

        fn loaded(&self, x: f64, z: f64, pressure: f64, _: f64) -> f64 {
            let bed = self.sample(x, z);
            bed.height - if pressure > 0. { bed.snow_depth } else { 0. }
        }

        fn apply(&mut self, contact: Contact) {
            self.contact.push(contact);
        }
    }

    impl Road for Verge {
        fn turns(&mut self, bike: &Vehicle, _: f64) {
            self.shoe = bike.stand_shoe();
        }
    }

    let held = Controls {
        tyre: TyreKind::OffRoad,
        ..brake()
    };
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut road = Verge::default();
        let mut bike = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
        bike.air.pressure = 0.;
        for _ in 0..2 * hz {
            road.contact.clear();
            bike.step(dt, held, &mut road);
        }
        let heel = road
            .contact
            .iter()
            .copied()
            .find(|c| matches!(c.wheel, Some(2 | 4)) && c.normal_load > 10.)
            .expect("standing boot has a loaded heel on the uncut bank");
        road.trench = Some(heel);
        road.contact.clear();
        bike.step(dt, held, &mut road);
        for c in road.contact.iter().filter(|c| c.wheel == heel.wheel) {
            assert!(
                c.normal_load <= 10. || c.point[1] <= road.height(c.point[0], c.point[2]) + 0.03,
                "{hz} Hz, heel bears over a 0.45 m opening: {c:?}"
            );
        }

        let mut road = Verge {
            snow: true,
            ..Verge::default()
        };
        let mut bike = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
        bike.air.pressure = 0.;
        for tick in 0..2 * hz {
            if tick == hz {
                bike.side_stand(true);
            }
            bike.step(dt, held, &mut road);
        }
        assert!(bike.stand_shoe().is_some());
        let empty = Controls {
            engine_off: true,
            ..held
        };
        for _ in 0..3 * hz {
            road.contact.clear();
            bike.step(dt, empty, &mut road);
            for patch in road.contact.iter().filter(|c| c.wheel == Some(6)) {
                let [x, y, z] = road.shoe.expect("stand extended");
                let floor = road.loaded(x, z, patch.pressure, patch.width);
                assert!(
                    patch.normal_load < 10. || y - floor < 0.15,
                    "{hz} Hz, shoe bore {} N at {y} m above a bed at {floor} m",
                    patch.normal_load
                );
            }
        }
        assert!(bike.fallen, "{hz} Hz, could not sink through the cover");
    }
}

#[test]
fn a_locked_stand_is_not_enough_to_step_off_a_rolling_bike() {
    for hz in RATES {
        let mut road = Plain::default();
        let mut b = rolling(&road, 0.);
        let dt = 1. / f64::from(hz);
        drive(&mut b, &mut road, dt, 1., brake());
        b.side_stand(true);
        drive(&mut b, &mut road, dt, 1., brake());
        assert!(b.can_dismount() && b.stand_shoe().is_some());
        // A locked hinge cannot tell a rider whether the tyres are still
        // sliding on a slope. Apply a short downhill shove after it locks.
        b.apply_impulse_at_point(scale(Z, 0.45 * b.mass()), b.center_of_mass());
        assert!(b.speed() > 0.2 && !b.can_dismount());
        // Nor sideways, on ice for instance. The frame alone may tip.
        let mut slides = b.clone();
        slides.velocity = [0.5, 0., 0.];
        slides.angular_velocity = [0.; 3];
        assert!(slides.stand_load() > 0. && !slides.can_dismount());
        drive(&mut b, &mut road, dt, 1., brake());
        assert!(b.can_dismount());
    }
}

#[test]
fn a_sliding_motorcycle_ploughs_with_its_guards_and_footrests() {
    use oxel_systems::ground::{Strength, Underside};
    #[derive(Default)]
    struct Clay {
        cut: f64,
        work: f64,
        widths: Vec<f64>,
    }
    impl Ground for Clay {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                material: 4,
                moisture: 0.8,
                soil_depth: 0.26,
                ..Default::default()
            }
        }
        fn strength(&self, _: f64, _: f64, p: f64, _: f64) -> Option<Strength> {
            Some(Strength {
                sinkage: (0.065 * (p / 1e5).sqrt()).min(0.26),
                shear_pa: p * 0.2,
                ..Strength::default()
            })
        }
        fn apply_shape(&mut self, c: Contact, _: &Underside) {
            if c.wheel.is_some() || c.work <= 0. {
                return;
            }
            let movement = add(
                scale(c.forward, c.slip_speed),
                scale(cross(c.normal, c.forward), c.lateral_speed),
            );
            assert!(
                dot(movement, c.impulse) >= -1e-5,
                "load travels with its leading edge"
            );
            self.cut += c.dt * c.width * c.sinkage * norm(movement);
            self.work += c.work;
            if !self.widths.contains(&c.width) {
                self.widths.push(c.width);
            }
        }
    }
    impl Road for Clay {}
    for hz in RATES {
        let mut bed = Clay::default();
        let mut v = rolling(&Plain::default(), 9.);
        v.orientation = turn(Z, -1.3);
        v.position[1] = 0.65;
        v.velocity = [2., 0., 9.];
        v.angular_velocity = [0., 0., -1.2];
        v.sync_wheels();
        let input = Controls {
            engine_off: true,
            ..Default::default()
        };
        for _ in 0..hz {
            v.step(1. / f64::from(hz), input, &mut bed);
        }
        assert!(
            bed.cut > 0.005 && bed.widths.len() >= 2 && bed.work > 1000.,
            "{hz} Hz, {} m³, {} J, {:?} m",
            bed.cut,
            bed.work,
            bed.widths
        );
    }
}

#[test]
fn a_loose_motorcycle_has_nobody_to_hold_the_brake() {
    for hz in RATES {
        let mut a = rolling(&Plain::default(), 8.);
        let mut b = a.clone();
        let dt = 1. / f64::from(hz);
        let mut road = Plain::default();
        for _ in 0..hz / 2 {
            let loose = Controls {
                engine_off: true,
                ..Default::default()
            };
            a.step(dt, loose, &mut road);
            b.step(
                dt,
                Controls {
                    brake: true,
                    ..loose
                },
                &mut road,
            );
            assert!(norm(sub(a.velocity, b.velocity)) < 1e-8);
            assert!(norm(sub(a.angular_velocity, b.angular_velocity)) < 1e-8);
        }
        assert!(b.velocity[2] > 7.);
    }
}

#[test]
fn a_released_rider_and_the_machine_share_the_impact_impulse() {
    for hz in RATES {
        let mut road = Plain::default();
        let mut b = rolling(&road, 11.);
        drive(&mut b, &mut road, 1. / f64::from(hz), 0.15, go(0.35, 0.4));
        let depart = b.rider_velocity();
        b.apply_impulse_at_point([175., 23., -1400.], add(b.position, [0., -0.65, 0.72]));
        let about = |b: &Vehicle| {
            let (p, l) = b.momenta();
            (p, add(l, cross(sub(b.center_of_mass(), b.position), p)))
        };
        let (before, spin) = about(&b);
        let mass = b.mass();
        let whole = scale(sub(b.center_of_mass(), b.position), mass);
        b.eject_rider(depart);
        let rider = mass - b.mass();
        assert!((rider - 80.).abs() < 1e-7);
        let first = sub(whole, scale(sub(b.center_of_mass(), b.position), b.mass()));
        let (after, left) = about(&b);
        assert!(norm(sub(before, add(after, scale(depart, rider)))) < 1e-6);
        assert!(norm(sub(spin, add(left, cross(first, depart)))) < 1e-6);
        assert_eq!(b.feet(), [0.; 2]);
        assert!(b.stand_shoe().is_none());
    }
}

#[test]
fn the_rider_takes_the_weight_across_before_stepping_off() {
    for hz in RATES {
        // Down to the stand by 10%, level, and up to it.
        for (side, rise) in [(-1., 0.), (0., 0.), (1., 0.), (0., -0.1), (0., 0.1)] {
            let mut road = Bank([rise, 0.]);
            let mut bike = rolling(&road, 0.);
            let dt = 1. / f64::from(hz);
            let mut took = 0;
            // Ask as soon as we mount, or after resting on either boot.
            if side != 0. {
                drive(
                    &mut bike,
                    &mut road,
                    dt,
                    1.25,
                    Controls {
                        steer: side,
                        ..brake()
                    },
                );
                assert!(bike.lean()[0] * side > 0.);
            }
            for _ in 0..hz * 3 {
                bike.side_stand(true);
                bike.step(dt, brake(), &mut road);
                took += 1;
                if bike.can_dismount() {
                    break;
                }
            }
            let took = f64::from(took) * dt;
            // Where the ground falls to that side the stand bears only at 18 degrees.
            let most = if rise < 0. { 2.2 } else { 1.2 };
            assert!(
                bike.can_dismount() && bike.stand_shoe().is_some() && took < most,
                "{hz} Hz side {side} rise {rise} after {took} s, velocity {:?} lean {:?}",
                bike.velocity,
                bike.lean()
            );
            let when = bike.lean().map(f64::to_degrees);
            bike.release_rider();
            drive(
                &mut bike,
                &mut road,
                dt,
                3.,
                Controls {
                    engine_off: true,
                    ..brake()
                },
            );
            assert!(
                bike.stand_load() > 100. && !bike.fallen,
                "{hz} Hz side {side} rise {rise}, released at {when:?}°, now {:?}° on {} N",
                bike.lean().map(f64::to_degrees),
                bike.stand_load()
            );
        }
    }
}

/// Rock that rises by so much for each metre along X and Z.
struct Bank([f64; 2]);
impl Ground for Bank {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let [across, along] = self.0;
        Surface {
            height: across * x + along * z,
            normal: unit_or([-across, 1., -along], Y),
            ..Surface::default()
        }
    }
}
impl Road for Bank {}

/// Somebody stopped on their way up a bank that is too steep for the stand. They could neither
/// get off nor ride on.
#[test]
fn a_rider_steps_off_on_a_bank_too_steep_for_the_stand() {
    for hz in RATES {
        let mut road = Bank([0., 0.6]);
        let mut bike = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
        let mut left = false;
        for _ in 0..hz * 4 {
            bike.side_stand(true);
            bike.step(1. / f64::from(hz), brake(), &mut road);
            left |= bike.can_dismount();
        }
        assert!(
            left,
            "{hz} Hz: up {:?}, {} m/s, stand {}",
            bike.up(),
            bike.speed(),
            bike.stand_travel()
        );
    }
}

/// A bike that an older save left upright, or that a map puts down, has no rider to tip it onto
/// its stand. Across a slope it fell to the other side.
#[test]
fn a_bike_that_was_parked_rests_on_its_stand_across_a_slope() {
    for hz in RATES {
        for rise in [-0.05, 0., 0.1] {
            let mut road = Bank([rise, 0.]);
            let mut bike = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
            bike.release_rider();
            bike.rest_on_stand();
            let empty = Controls {
                engine_off: true,
                ..brake()
            };
            for _ in 0..hz * 5 {
                bike.step(1. / f64::from(hz), empty, &mut road);
            }
            assert!(
                !bike.fallen && bike.stand_load() > 100. && bike.speed() < 0.02,
                "{hz} Hz, rises by {rise}: lean {:?}, {} N on the stand",
                bike.lean(),
                bike.stand_load()
            );
        }
    }
}

/// Somebody gets on a parked bike and off again before the stand has begun to move. It folded
/// under the empty bike, which fell on them.
#[test]
fn whoever_gets_off_at_once_leaves_the_stand_down() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        for rides in [0, 1, hz / 10, hz / 2] {
            let mut road = Plain::default();
            let mut bike = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
            bike.rest_on_stand();
            for _ in 0..rides {
                bike.side_stand(false);
                bike.step(dt, brake(), &mut road);
            }
            bike.side_stand(false);
            assert!(!bike.can_dismount(), "{hz} Hz, {rides}: the stand folds");
            let mut waits = 0;
            while !bike.can_dismount() {
                bike.side_stand(true);
                bike.step(dt, brake(), &mut road);
                waits += 1;
                assert!(waits < 2 * hz, "{hz} Hz, {rides}: cannot get off");
            }
            bike.release_rider();
            let empty = Controls {
                engine_off: true,
                ..brake()
            };
            for _ in 0..hz * 3 {
                bike.step(dt, empty, &mut road);
            }
            assert!(
                !bike.fallen && bike.stand_load() > 100.,
                "{hz} Hz, {rides}: lean {:?}, {} N on the stand",
                bike.lean(),
                bike.stand_load()
            );
        }
    }
}

/// Whoever parks leaves it in gear. That holds the rear wheel, and no hand is on the lever of
/// the front one.
#[test]
fn a_parked_bike_holds_its_rear_wheel_alone() {
    for hz in RATES {
        let dt = 1. / f64::from(hz);
        let mut road = Plain::default();
        let mut bike = Vehicle::new(fleet::motorcycle()).put(0., 0., 0., &road);
        bike.release_rider();
        bike.rest_on_stand();
        let empty = Controls {
            engine_off: true,
            ..brake()
        };
        for _ in 0..hz * 3 {
            bike.step(dt, empty, &mut road);
        }
        assert!(!bike.fallen);
        let from = [0, 1].map(|k: usize| bike.wheels[k].spin);
        // Somebody pushes it along by the saddle.
        for _ in 0..hz / 2 {
            let at = bike.center_of_mass();
            let push = 0.6 * bike.mass() * GRAVITY * dt;
            bike.apply_impulse_at_point([0., 0., push], at);
            bike.step(dt, empty, &mut road);
        }
        let turned = [0, 1].map(|k: usize| (bike.wheels[k].spin - from[k]).abs());
        assert!(
            turned[0] > 0.3 && turned[1] < 0.05 * turned[0],
            "{hz} Hz: the wheels turned by {turned:?} rad"
        );
    }
}
