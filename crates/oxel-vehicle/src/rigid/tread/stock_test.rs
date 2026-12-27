use super::*;

#[derive(Default)]
struct Catch(Vec<Cargo>);
impl Ground for Catch {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            height: -500.,
            ..Surface::default()
        }
    }
}
impl Road for Catch {
    fn exchange(&mut self, r: Cargo) -> Cargo {
        assert!(!r.take && !r.contact);
        self.0.push(r);
        r
    }
}

// A sector represents a parcel spread over one lug pair. Preload it
// without going through ground so detachment alone can be examined.
fn loaded(mass: f64, rate: f64, boost: Vec3) -> Vehicle {
    let mut v = Vehicle {
        velocity: boost,
        position: [5., 4., -2.],
        orientation: compose(turn(Z, 0.79), turn(Y, 0.3)),
        angular_velocity: [-0.4, 1., 0.3],
        ..Vehicle::default()
    };
    let mut t = v.tread(0).clone();
    t.bulk = [1680., 1590., 1410., 1280.];
    let sector = 7;
    let block = &mut t.cells[sector * PER_SECTOR..(sector + 1) * PER_SECTOR];
    for (k, c) in block.iter_mut().enumerate() {
        if k % ACROSS < ACROSS / 2 {
            c.mineral_kg[1] = mass * 2. / PER_SECTOR as f64;
            c.moisture = 0.385;
        }
    }
    let w = &mut v.wheels[0];
    w.omega = rate;
    w.steer = 0.38;
    w.spin = -0.13;
    w.travel_rate = 0.17;
    t.rebuild([true; SECTORS], 0, w);
    v.treads[0] = Some(Box::new(t));
    v.sync_wheels();
    v
}

fn kinetic(v: &Vehicle) -> f64 {
    let rel = inverse(v.orientation, v.angular_velocity);
    let mut twice = SPRUNG_MASS * dot(v.velocity, v.velocity)
        + INERTIA
            .into_iter()
            .zip(rel)
            .map(|(j, x)| j * x * x)
            .sum::<f64>();
    for (i, w) in v.wheels.iter().enumerate() {
        twice += HUB_MASS * dot(w.velocity, w.velocity) + SPIN_INERTIA * w.omega.powi(2);
        if let Some(t) = v.treads[i].as_deref() {
            let axle = rotate(w.orientation, X);
            let rot = add(
                v.angular_velocity,
                scale(axle, w.omega - dot(v.angular_velocity, axle)),
            );
            for s in &t.sectors {
                if s.mass() == 0. {
                    continue;
                }
                for (m, a) in s.phases() {
                    if m > 0. {
                        let vel = add(
                            w.velocity,
                            cross(rot, rotate(w.orientation, t.ring().arm(&a, m))),
                        );
                        twice += m * dot(vel, vel);
                    }
                }
            }
        }
    }
    0.5 * twice
}

#[test]
fn co_rotating_release_preserves_first_moment_momentum_and_energy() {
    for rate in [44., -44., 98., -98.] {
        for boost in [[0.; 3], [2., 3., 9.], [115., -84., -119.]] {
            let mut v = loaded(0.23708, rate, boost);
            let (p, l) = v.momenta();
            let cm = v.center_of_mass();
            let e = kinetic(&v);
            let before = v.wheels[0];
            let mut caught = Catch::default();
            v.exchange_stock::<4>(&mut caught, MAX_STEP);
            assert_eq!(caught.0.len(), 1);
            let r = &caught.0[0];
            let mass = r.mineral_kg.iter().sum::<f64>();
            assert!((mass - 0.23708).abs() < 1e-12);
            let axle = rotate(before.orientation, X);
            let rot = add(
                v.angular_velocity,
                scale(axle, rate - dot(v.angular_velocity, axle)),
            );
            let du = sub(r.velocity, before.velocity);
            let arm = sub(r.point, before.position);
            let j = scale(r.velocity, mass);
            let (p1, l1) = v.momenta();
            let c = v.center_of_mass();
            let first = add(scale(sub(c, cm), v.mass()), scale(sub(r.point, cm), mass));
            let dl = sub(
                add(add(l1, cross(sub(c, cm), p1)), cross(sub(r.point, cm), j)),
                l,
            );
            assert!(norm(first) < 1e-9 && norm(dl) < 1e-8 && norm(sub(add(p1, j), p)) < 1e-8);
            assert!((r.source_extent[0] - TAU * RADIUS / 28.).abs() < 1e-10);
            assert!((r.source_extent[1] - WIDTH * 0.5).abs() < 1e-10);
            assert!(norm(sub(r.source_axle, axle)) < 1e-12);
            assert!(norm(sub(r.source_tangent, scale(cross(axle, arm), 1. / RADIUS))) < 1e-11);
            assert!((r.source_omega - rate).abs() < 1e-12);
            assert!((r.source_radius - RADIUS).abs() < 1e-12);
            let de = kinetic(&v) + 0.5 * dot(j, r.velocity) - e;
            eprintln!(
                "rate={rate} dE={de:.9} J, |vhub correction|={}",
                norm(sub(v.wheels[0].velocity, before.velocity))
            );
            assert!(de.abs() < 1e-7, "unforced release dE = {de}");
            assert!(norm(sub(du, cross(rot, arm))) < 1e-9);
            assert!(norm(sub(v.wheels[0].velocity, before.velocity)) < 1e-9);
        }
    }
}

fn point_velocity(v: &Vehicle, i: usize, arm: Vec3) -> Vec3 {
    let w = &v.wheels[i];
    let a = rotate(w.orientation, X);
    let rot = add(
        v.angular_velocity,
        scale(a, w.omega - dot(a, v.angular_velocity)),
    );
    add(w.velocity, cross(rot, arm))
}

#[test]
fn eccentric_impulse_solves_the_full_inertia_without_work_error() {
    for rate in [-62., 0., 111.] {
        for i in 0..4 {
            let mut v = loaded(1.55, rate, [13., -4., 8.]);
            let arm = rotate(v.wheels[i].orientation, [-0.16, 0.19, -0.396]);
            let u = point_velocity(&v, i, arm);
            let j = [31., -7., 15.];
            let (p, l) = v.momenta();
            let delta_l = cross(sub(add(v.wheels[i].position, arm), v.center_of_mass()), j);
            let k = kinetic(&v);
            v.apply_wheel_wrench(i, j, cross(arm, j));
            let (pn, ln) = v.momenta();
            let work = 0.5 * dot(j, add(u, point_velocity(&v, i, arm)));
            let de = kinetic(&v) - k - work;
            assert!(norm(sub(sub(pn, p), j)) < 1e-9 && norm(sub(sub(ln, l), delta_l)) < 1e-9);
            assert!(de.abs() < 1e-8, "{rate}, wheel {i}, dE-work={de}");
        }
    }
}

#[test]
fn asymmetric_mass_free_drift_converges_and_respects_frame_motion() {
    fn run(n: usize, boost: Vec3) -> (f64, Vehicle) {
        let mut v = loaded(0.637, 44., boost);
        let (p, l) = v.momenta();
        let c = v.center_of_mass();
        let k = kinetic(&v);
        let mut peak = 0_f64;
        for i in 1..=n {
            let h = 0.03 / n as f64;
            v.drift(h, &mut [0.; 4], [false; 4]);
            let (p1, l1) = v.momenta();
            peak = peak.max((kinetic(&v) - k).abs());
            assert!(norm(sub(p, p1)) < 2e-8);
            assert!(norm(sub(l, l1)) < 2e-8);
            assert!(
                norm(sub(
                    sub(v.center_of_mass(), c),
                    scale(p, i as f64 * h / v.mass())
                )) < 1e-10
            );
        }
        (peak, v)
    }
    let (coarse, v) = run(16, [0.; 3]);
    let (fine, w) = run(32, [0.; 3]);
    let boost = [130., -33., 80.];
    let (_, other) = run(32, boost);
    eprintln!(
        "dE coarse={coarse} fine={fine} dw={}",
        norm(sub(v.angular_velocity, w.angular_velocity))
    );
    assert!(coarse < 0.05 && fine < 0.28 * coarse);
    assert!(norm(sub(w.angular_velocity, other.angular_velocity)) < 1e-9);
    assert!(norm(sub(sub(other.position, w.position), scale(boost, 0.03))) < 1e-9);
    assert!((w.wheels[0].omega - other.wheels[0].omega).abs() < 1e-8);
}

#[test]
fn pull_off_reports_occupied_area_and_radial_demand_before_mass_partition() {
    let mut v = loaded(0.23708, -98., [0.; 3]);
    let t = v.treads[0].as_mut().unwrap();
    let block = &mut t.cells[7 * PER_SECTOR..8 * PER_SECTOR];
    for (k, c) in block.iter_mut().enumerate() {
        if (k / ACROSS + k % ACROSS) % 2 == 1 {
            c.mineral_kg = [0.; 4];
        } else if c.mineral_kg[1] > 0. {
            c.snow_kg = 0.0001;
        }
    }
    t.rebuild([true; SECTORS], 0, &mut v.wheels[0]);
    let mut caught = Catch::default();
    v.exchange_stock::<4>(&mut caught, MAX_STEP);
    let [soil, ice] = caught.0.as_slice() else {
        panic!("expected one shedding sector with two phases")
    };
    assert!(ice.snow_kg > 0. && soil.mineral_kg[1] > 0.);
    assert_eq!(soil.snow_kg, 0.);
    assert_eq!(ice.mineral_kg, [0.; 4]);
    for r in [soil, ice] {
        let bounds = r.source_extent[0] * r.source_extent[1];
        assert!((r.source_area - 0.5 * bounds).abs() < 1e-12);
        assert!((r.source_acceleration - RADIUS * 98. * 98.).abs() < 1e-12);
        let force = (ice.snow_kg + soil.mineral_kg[1]) * r.source_acceleration;
        assert!((r.source_stress_pa * r.source_area - force).abs() < 1e-9);
    }
}

#[test]
fn steering_a_loaded_wheel_is_independent_of_the_translation_frame() {
    let run = |boost: Vec3| {
        let mut v = loaded(1.5, 0., boost);
        v.air.gas = 1e30; // It weighs nothing and holds nothing back.
        v.orientation = IDENTITY;
        v.angular_velocity = [0.; 3];
        v.wheels[0].spin = -(7.5 * TAU / 28.);
        v.wheels[0].steer = 0.;
        v.wheels[0].travel_rate = 0.;
        v.sync_wheels();
        let mut air = Catch::default();
        for _ in 0..48 {
            v.step(
                MAX_STEP,
                Controls {
                    steer: 1.,
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut air,
            );
        }
        assert!(air.0.is_empty());
        v.velocity = sub(v.velocity, boost);
        v.sync_wheels();
        v
    };
    let stationary = run([0.; 3]);
    for boost in [[0., 0., 25.], [100., -40., 80.]] {
        let moving = run(boost);
        let slip = moving.wheels[0].omega - stationary.wheels[0].omega;
        assert!(slip.abs() < 1e-9, "frame-dependent spin {slip} rad/s");
        assert!(norm(sub(moving.angular_velocity, stationary.angular_velocity)) < 1e-9);
        assert!((kinetic(&moving) - kinetic(&stationary)).abs() < 1e-8);
    }
}

#[derive(Default)]
struct Smear(Vec<Cargo>);
impl Ground for Smear {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
}
impl Road for Smear {
    fn exchange(&mut self, r: Cargo) -> Cargo {
        self.0.push(r);
        r
    }
}
fn at_contact(roll: f64, speed: f64, vy: f64) -> Vehicle {
    let mut v = loaded(1., speed / RADIUS, [0., vy, speed]);
    v.orientation = turn(Z, roll);
    v.angular_velocity = [0.; 3];
    let wheel = &mut v.wheels[0];
    wheel.spin = -(7.5 * TAU / 28.);
    wheel.steer = 0.;
    wheel.travel_rate = 0.;
    v.sync_wheels();
    let wheel = &mut v.wheels[0];
    wheel.normal = Y;
    wheel.grounded = true;
    wheel.deflection = 0.04;
    wheel.pressure = 40_000.;
    wheel.length = 0.25;
    wheel.point = add(wheel.position, scale(DOWN, RADIUS - wheel.deflection));
    v
}

#[test]
fn dry_smear_carries_the_sector_momentum_even_on_a_cambered_landing() {
    for (roll, speed, vy) in [
        (0., 25., 0.),
        (0., 10., -3.),
        (TAU / 12., 25., -2.),
        (-TAU / 12., -25., 0.),
    ] {
        let mut v = at_contact(roll, speed, vy);
        let e = kinetic(&v);
        let before = v.wheels[0];
        let mut g = Smear::default();
        v.exchange_stock::<4>(&mut g, MAX_STEP);
        let [r] = g.0.as_slice() else {
            panic!("missing contact transfer")
        };
        assert!(r.contact, "sector fired into road at camber {roll}");
        let de = kinetic(&v) + 0.5 * r.mineral_kg[1] * dot(r.velocity, r.velocity) - e;
        assert!(de.abs() < 1e-8, "recoil error {de} J");
        assert!((v.wheels[0].omega - before.omega).abs() < 1e-10);
        assert!(norm(sub(before.velocity, v.wheels[0].velocity)) < 1e-10);
    }
}
#[test]
fn sparse_cargo_has_finite_density_area_and_flex_transfer() {
    let mut snow = TreadCell::default();
    let got = Cargo {
        snow_kg: 1e-322,
        snow_density: 250.,
        ..Cargo::default()
    };
    snow.accept(&got, 1., 0.);
    assert_eq!(snow.snow_density, 250.);
    let mut grains = TreadCell {
        mineral_kg: [0.1, 0., 0., 0.],
        ..Default::default()
    };
    let mut s = Sector::default();
    grains.refresh([1680., 1590., 1410., 1280.], &mut s, 0, Tread::BIN_AREA_M2);
    assert!(s.area > 0.);
    let mut v = at_contact(0., 1e-16, 0.);
    let mut g = Smear::default();
    v.exchange_stock::<4>(&mut g, MAX_STEP);
    assert!(g.0.is_empty());
}

#[test]
fn rejected_phase_stays_at_its_own_centre_when_the_other_phase_detaches() {
    #[derive(Default)]
    struct Receiver(Vec<Cargo>);
    impl Ground for Receiver {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
    }
    impl Road for Receiver {
        fn exchange(&mut self, r: Cargo) -> Cargo {
            self.0.push(r);
            Cargo {
                mineral_kg: [0.; 4],
                ..r
            }
        }
    }
    let mut v = loaded(0.23708, 51., [2., -7., 23.]);
    let t = v.treads[0].as_mut().unwrap();
    let block = &mut t.cells[7 * PER_SECTOR..8 * PER_SECTOR];
    for (k, c) in block.iter_mut().enumerate() {
        if k % ACROSS >= ACROSS / 2 && k >= PER_SECTOR / 2 {
            c.snow_kg = 0.2 * 4. / PER_SECTOR as f64;
            c.snow_temperature = -4.;
            c.snow_density = 250.;
        }
    }
    t.rebuild([true; SECTORS], 0, &mut v.wheels[0]);
    let initial = v.wheels[0];
    let e = kinetic(&v);
    let mut g = Receiver::default();
    v.exchange_stock::<4>(&mut g, MAX_STEP);
    assert_eq!(g.0.len(), 2);
    let snow = g.0.iter().find(|r| r.snow_kg > 0.).unwrap();
    let sand = g.0.iter().find(|r| r.mineral_kg[1] > 0.).unwrap();
    let axis = rotate(initial.orientation, X);
    assert!((dot(sub(snow.point, sand.point), axis) - 0.5 * WIDTH).abs() < 1e-10);
    assert_eq!(snow.snow_temperature, -4.);
    assert!((snow.snow_density - 250.).abs() < 1e-9);
    assert!((sand.source_area - 2. * snow.source_area).abs() < 1e-12);
    assert!((snow.source_stress_pa - sand.source_stress_pa).abs() < 1e-9);
    assert!((v.wheels[0].coating_kg - 0.23708).abs() < 1e-12);
    assert!(norm(sub(v.wheels[0].position, initial.position)) < 1e-12);
    assert!((v.wheels[0].omega - initial.omega).abs() < 1e-10);
    assert!(
        (kinetic(&v) + 0.5 * snow.snow_kg * dot(snow.velocity, snow.velocity) - e).abs() < 1e-8
    );
}

#[test]
fn the_last_bin_of_a_lug_must_clear_the_contact() {
    let mut patch = Attachment::default();
    patch.accumulate(0, 1., 1., 1.);
    patch.accumulate(3 * ACROSS, 1., 1., 1.);
    let half = 2. * DTHETA;
    for phase in [-1., 5., AROUND as f64 - 1.] {
        assert!(patch.touches(phase * DTHETA, half));
    }
    for phase in [-3., 7., AROUND as f64 - 3.] {
        assert!(!patch.touches(phase * DTHETA, half));
    }
}
