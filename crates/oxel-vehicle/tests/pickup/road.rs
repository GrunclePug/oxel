use oxel_systems::ground::{Contact, Ground, Surface};
use oxel_systems::math::*;
use oxel_vehicle::rigid::GRAVITY;
use oxel_vehicle::{Controls, Road, Vehicle};
#[derive(Default)]
struct Street {
    slope: f64,
    contact_count: usize,
    body_count: usize,
    impulse: Vec3,
    moment: Vec3,
}
impl Ground for Street {
    fn sample(&self, _: f64, z: f64) -> Surface {
        Surface {
            height: self.slope * z,
            normal: unit_or([0., 1., -self.slope], Y),
            ..Surface::default()
        }
    }
    fn apply(&mut self, c: Contact) {
        assert!(c.normal_load > 0. && c.pressure > 0.);
        self.contact_count += 1;
        self.body_count += usize::from(c.wheel.is_none());
        self.impulse = add(self.impulse, c.impulse);
        self.moment = add(self.moment, add(c.moment, cross(c.point, c.impulse)));
    }
}
impl Road for Street {}
fn run(v: &mut Vehicle, g: &mut Street, controls: Controls, ticks: usize) {
    for _ in 0..ticks {
        v.step(1. / 60., controls, g);
    }
}
#[test]
fn loaded_equilibrium_driven_launch_and_braking() {
    let mut g = Street::default();
    let mut v = Vehicle::spawn(0., 0., 0., &g);
    run(&mut v, &mut g, Controls::default(), 180);
    assert!(
        v.speed() < 1e-4 && v.position[1] > 0.69 && v.position[1] < 0.71,
        "{:?} {:?}",
        v.position,
        v.velocity
    );
    let load: f64 = v.wheels.iter().map(|w| w.normal_load).sum();
    assert!((load - v.mass() * GRAVITY).abs() < 0.5, "{load}");
    assert!(g.contact_count > 200 && g.body_count == 0);
    run(
        &mut v,
        &mut g,
        Controls {
            throttle: 1.,
            ..Default::default()
        },
        120,
    );
    assert!(v.velocity[2] > 5., "{:?}", v.velocity);
    assert!(v.wheels[2].normal_load > v.wheels[0].normal_load);
    run(
        &mut v,
        &mut g,
        Controls {
            brake: true,
            ..Default::default()
        },
        180,
    );
    assert!(v.speed() < 0.2, "{:?}", v.velocity);
}
#[test]
fn gravity_rolls_an_unbraked_truck_downhill() {
    let mut g = Street {
        slope: 0.3,
        ..Default::default()
    };
    let mut v = Vehicle::spawn(0., 0., 0., &g);
    run(&mut v, &mut g, Controls::default(), 180);
    assert!(v.velocity[2] < -1., "{:?}", v.velocity);
    assert!(v.up()[2] < -0.15);
}
#[test]
fn roof_and_rollbar_hold_an_inverted_truck_until_explicit_rescue() {
    let mut g = Street::default();
    let mut v = Vehicle::spawn(0., 0., 0., &g);
    v.position[1] = 1.725;
    v.orientation = turn(Z, std::f64::consts::PI);
    run(&mut v, &mut g, Controls::default(), 300);
    assert!(
        v.up()[1] < -0.95 && v.position[1] > 1.49,
        "{:?} {:?}",
        v.up(),
        v.position
    );
    assert!(v.chassis_grounded && g.body_count > 500);
    assert!(v.wheels.iter().all(|w| !w.grounded));
    assert!(v.speed() < 0.1, "{:?}", v.velocity);
    v.rescue(&g);
    run(&mut v, &mut g, Controls::default(), 60);
    assert!(v.up()[1] > 0.99 && v.wheels.iter().all(|w| w.grounded));
}
#[test]
fn touchdown_records_the_exact_reciprocal_wrench_on_the_bed() {
    let mut g = Street::default();
    let mut v = Vehicle::spawn(0.34, -0.295, 0.3, &g);
    v.air.gas = 1e30; // It weighs nothing and holds nothing back.
    v.position[1] += 1.7;
    v.velocity = [2., -3., 5.];
    v.angular_velocity = [0.4, 1., -1.5];
    v.sync_wheels();
    let (p, l) = v.momenta();
    let mut expected_l = add(l, cross(v.center_of_mass(), p));
    let h = 1. / 240.;
    for _ in 0..480 {
        expected_l = add(
            expected_l,
            cross(
                add(
                    v.center_of_mass(),
                    scale(v.momenta().0, h / (2. * v.mass())),
                ),
                scale(DOWN, GRAVITY * h * v.mass()),
            ),
        );
        v.step(
            h,
            Controls {
                throttle: 0.7,
                steer: 0.4,
                ..Default::default()
            },
            &mut g,
        );
    }
    let (pn, ln) = v.momenta();
    let total = add(add(ln, cross(v.center_of_mass(), pn)), g.moment);
    assert!(
        norm(sub(
            add(pn, g.impulse),
            add(p, scale(DOWN, v.mass() * GRAVITY * 2.))
        )) < 1e-5
    );
    assert!(
        norm(sub(total, expected_l)) < 1e-5,
        "{:?}",
        sub(total, expected_l)
    );
    assert!(g.contact_count > 30);
}

#[test]
fn wet_angular_and_linear_exchange_use_actual_axle_and_hull_points() {
    use oxel_systems::ground::{Immersion, Reaction};
    use oxel_vehicle::Road;
    struct Fluid {
        calls: usize,
        j: Vec3,
        l: Vec3,
    }
    impl Ground for Fluid {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                height: -10.,
                water_depth: 15.,
                ..Surface::default()
            }
        }
        fn immerse(&mut self, a: Immersion) -> Reaction {
            self.calls += 1;
            assert!((dot(a.axle, a.forward)).abs() < 1e-10);
            assert!(norm(sub(cross(a.axle, a.up), a.forward)) < 1e-10);
            if a.wheel == Some(0) {
                assert!((a.omega - 9.).abs() < 1e-10);
            }
            let j = scale(a.up, 17.);
            let t = scale(a.axle, -1.3);
            self.j = add(self.j, j);
            self.l = add(self.l, add(t, cross(a.position, j)));
            Reaction {
                impulse: j,
                moment: t,
            }
        }
    }
    impl Road for Fluid {}
    let mut v = Vehicle {
        orientation: compose(turn(Y, 0.8), turn(Z, 1.8)),
        ..Vehicle::default()
    };
    v.air.gas = 1e30; // It weighs nothing and holds nothing back.
    v.wheels[0].omega = 9.;
    v.sync_wheels();
    let (p0, l0) = v.momenta();
    let center = v.center_of_mass();
    let mut wet = Fluid {
        calls: 0,
        j: [0.; 3],
        l: [0.; 3],
    };
    v.step(1. / 240., Controls::default(), &mut wet);
    let (p, l) = v.momenta();
    assert_eq!(wet.calls, 11);
    let gravity = scale(DOWN, v.mass() * GRAVITY / 240.);
    assert!(norm(sub(p, add(p0, add(wet.j, gravity)))) < 1e-7);
    let before = add(l0, cross(center, p0));
    let after = add(l, cross(v.center_of_mass(), p));
    assert!(norm(sub(after, add(before, add(wet.l, cross(center, gravity))))) < 1e-7);
}

#[test]
fn four_wheel_drive_couples_carriers_but_leaves_axles_open() {
    struct Ledge;
    impl Ground for Ledge {
        fn sample(&self, x: f64, z: f64) -> Surface {
            Surface {
                height: if z > 0. && x < 0. { -2. } else { 0. },
                ..Default::default()
            }
        }
    }
    impl Road for Ledge {}
    let mut g = Ledge;
    for locked in [false, true] {
        let mut v = Vehicle::default();
        let mut peak_difference = 0_f64;
        let mut free = 0_f64;
        for _ in 0..68 {
            v.step(
                1. / 240.,
                Controls {
                    throttle: 1.,
                    diff_lock: locked,
                    ..Default::default()
                },
                &mut g,
            );
            let omega = inverse(v.orientation, v.angular_velocity);
            let shaft = |i: usize| v.wheels[i].omega - dot(v.wheels[i].local_axle(), omega);
            let a: [f64; 4] = std::array::from_fn(shaft);
            let balance = 0.5 * (a[0] + a[1] - a[2] - a[3]);
            peak_difference = peak_difference.max(balance.abs());
            free = free.max((a[0] - a[1]).abs());
        }
        assert!(
            peak_difference < 0.01,
            "carrier mismatch {peak_difference} rad/s"
        );
        if locked {
            assert!(free < 0.01, "locked wheel mismatch {free} rad/s");
        } else {
            assert!(free > 0.1, "open differential lost relative motion");
        }
        assert!(v.velocity[2] > 0.4);
    }
}
