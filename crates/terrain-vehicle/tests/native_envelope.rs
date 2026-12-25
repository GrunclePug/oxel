//! Grounded contacts. The probes exercise the public driver, without any
//! privileged access to its gap function.
use terrain_systems::ground::{Ground, Surface};
use terrain_systems::math::*;
use terrain_vehicle::rigid::{GRAVITY, HALF_TRACK, HALF_WHEELBASE, RADIUS, STATIC_TRAVEL};
use terrain_vehicle::{Controls, Road, Vehicle};
struct Step {
    n: Vec3,
    h: f64,
}
impl Ground for Step {
    fn sample(&self, x: f64, z: f64) -> Surface {
        Surface {
            height: if x * self.n[0] + z * self.n[2] >= 0. {
                self.h
            } else {
                0.
            },
            ..Default::default()
        }
    }
}
impl Road for Step {}
#[test]
fn sidewall_graze_cannot_use_the_whole_kerb_as_spring_displacement() {
    let mut g = Step { n: X, h: 0.25 };
    let mut v = Vehicle::spawn(-HALF_TRACK - 0.173, 0., 0., &g);
    for _ in 0..120 {
        v.step(1. / 240., Controls::default(), &mut g);
    }
    v.velocity[0] = 2.;
    let start = v.center_of_mass()[1];
    let mut caught = false;
    for i in 0..120 {
        v.step(1. / 240., Controls::default(), &mut g);
        let lift = v.center_of_mass()[1] - start;
        let energy_per_kg = GRAVITY * lift + 0.5 * v.speed().powi(2);
        assert!(
            energy_per_kg < 2.02 && lift < 0.03 && v.velocity[1] < 0.25,
            "step {i} rise {lift} velocity {:?}",
            v.velocity
        );
        caught |= v.wheels.iter().any(|w| w.grounded && w.normal[0] < -0.75);
    }
    assert!(caught);
}
#[test]
fn tall_corner_is_found_at_all_headings_even_with_the_hub_above_the_drop() {
    let mut g = Step { n: Z, h: 0.42 };
    for distance in [0.40, 0.425, 0.43, 0.437, 0.439] {
        let y = g.h + (RADIUS * RADIUS - distance * distance).sqrt();
        for d in [-0.0005, 0.0005] {
            let mut v = Vehicle {
                position: [0., STATIC_TRAVEL + y + d, -distance - HALF_WHEELBASE],
                ..Default::default()
            };
            v.step(1e-6, Controls::default(), &mut g);
            assert_eq!(v.wheels[0].grounded, d < 0., "{distance} {d}");
        }
    }
    g.h = 0.70;
    let mut v = Vehicle {
        position: [0., STATIC_TRAVEL + 0.9, -0.20 - HALF_WHEELBASE],
        ..Default::default()
    };
    v.step(1e-6, Controls::default(), &mut g);
    assert!(v.wheels[0].grounded);
    for (angle, steer, expected) in [
        (0., 0.56, 0.4207),
        (std::f64::consts::FRAC_PI_4, 0., 0.3936),
    ] {
        g.n = [angle.sin(), 0., angle.cos()];
        g.h = 0.3;
        for d in [-0.002, 0.002] {
            let mut v = Vehicle {
                position: sub(
                    [HALF_TRACK, STATIC_TRAVEL + 0.45, -HALF_WHEELBASE],
                    scale(g.n, expected + d),
                ),
                ..Default::default()
            };
            v.wheels[0].steer = steer;
            v.step(
                1e-6,
                Controls {
                    steer: steer / 0.56,
                    ..Default::default()
                },
                &mut g,
            );
            assert_eq!(v.wheels[0].grounded, d < 0., "{angle} {steer} d={d}");
        }
    }
}
struct Crest;
impl Ground for Crest {
    fn sample(&self, _: f64, z: f64) -> Surface {
        let height = 0.25 * (-(z / 0.15).powi(2)).exp();
        Surface {
            height,
            normal: unit_or([0., 1., 2. * z * height / 0.15f64.powi(2)], Y),
            ..Default::default()
        }
    }
}
impl Road for Crest {}
#[test]
fn smooth_crest_matches_a_dense_euclidean_clearance_scan() {
    for sample in -42..=42 {
        let z = sample as f64 * 0.01;
        let mut g = Crest;
        let mut v = Vehicle {
            position: [0., 0.54 + STATIC_TRAVEL, z - HALF_WHEELBASE],
            ..Default::default()
        };
        v.step(1e-6, Controls::default(), &mut g);
        let gap = (-880..=880)
            .map(|k| {
                let dz = k as f64 * 0.0005;
                dz.hypot(0.54 - g.height(0., z + dz)) - RADIUS
            })
            .fold(f64::INFINITY, f64::min);
        assert!(
            (v.wheels[0].deflection - (-gap).max(0.)).abs() < 0.001,
            "{z}: {gap} {:?}",
            v.wheels[0]
        );
    }
}
#[test]
fn buried_roof_does_not_launch_the_vehicle() {
    let mut g = Step { h: 0., n: X };
    let mut v = Vehicle {
        position: [0., 1.40, 0.],
        orientation: turn(Z, std::f64::consts::PI),
        ..Default::default()
    };
    v.step(1. / 240., Controls::default(), &mut g);
    assert!(v.speed() < 0.1, "{:?}", v.velocity);
}
#[test]
fn alloy_rim_does_not_sink_into_hard_ground() {
    for angle in [0., 0.18, 0.44, 0.84, 1.03, 1.55] {
        for height in [4., 6., 10.] {
            let mut g = Step { h: 0., n: X };
            let mut v = Vehicle {
                position: [0., height, 0.],
                orientation: turn(Z, angle),
                ..Default::default()
            };
            let mut min = f64::INFINITY;
            for _ in 0..500 {
                v.step(1. / 240., Controls::default(), &mut g);
                for w in &v.wheels {
                    let a = rotate(w.orientation, X)[1].abs();
                    let r = (1. - a * a).max(0.).sqrt();
                    let rim =
                        (0.2649 * r).hypot(0.0013 * a) + (0.0006383083 * r).hypot(0.1459212897 * a);
                    min = min.min(w.position[1] - rim);
                }
            }
            assert!(
                min > -0.005,
                "{angle} rad {height}m minimum clearance {min} m"
            );
        }
    }
}

struct Bank {
    width: f64,
    smooth: bool,
}
impl Ground for Bank {
    fn sample(&self, x: f64, _: f64) -> Surface {
        let t = x / self.width;
        let (height, slope) = if self.smooth {
            (
                0.125 * (1. + t.tanh()),
                0.125 * (1. - t.tanh().powi(2)) / self.width,
            )
        } else {
            (
                0.25 * t.clamp(0., 1.),
                if t > 0. && t < 1. {
                    0.25 / self.width
                } else {
                    0.
                },
            )
        };
        Surface {
            height,
            normal: unit_or([-slope, 1., 0.], Y),
            material: 1,
            ..Surface::default()
        }
    }
    fn strength(
        &self,
        _: f64,
        _: f64,
        _: f64,
        _: f64,
    ) -> Option<terrain_systems::ground::Strength> {
        Some(Default::default())
    }
}
impl Road for Bank {}
fn mechanical(v: &Vehicle) -> f64 {
    use terrain_vehicle::rigid::{INERTIA, SPRUNG_MASS};
    let wb = inverse(v.orientation, v.angular_velocity);
    let mut e = SPRUNG_MASS * dot(v.velocity, v.velocity);
    for k in 0..3 {
        e += INERTIA[k] * wb[k].powi(2);
    }
    for w in &v.wheels {
        e += w.mass() * dot(w.velocity, w.velocity)
            + w.inertia() * w.omega.powi(2)
            + 2. * terrain_vehicle::rigid::spring_energy(w.travel);
    }
    e / 2. + v.mass() * GRAVITY * v.center_of_mass()[1]
}

#[test]
fn a_frictionless_bank_redirects_the_truck_without_launching_it() {
    for (width, smooth) in [
        (0.02, false),
        (0.1, false),
        (0.2, false),
        (0.05, true),
        (0.1, true),
    ] {
        let mut g = Bank { width, smooth };
        let start = if smooth { -0.17 - 4. * width } else { -0.173 };
        let mut v = Vehicle::spawn(start - HALF_TRACK, 0., 0., &g);
        for _ in 0..120 {
            v.step(1. / 240., Default::default(), &mut g);
        }
        v.velocity[0] = 2.;
        v.sync_wheels();
        // The four tyres initially store 156 J altogether at rest.
        // Even if they unload completely this is all the energy available.
        let initial = mechanical(&v)
            + v.wheels
                .iter()
                .map(|w| 0.5 * 210000. * w.deflection.powi(2))
                .sum::<f64>();
        for k in 0..240 {
            v.step(1. / 240., Default::default(), &mut g);
            let gain = mechanical(&v) - initial;
            assert!(
                gain < 1.,
                "width {width}, smooth {smooth}, step {k}, excess {gain} J"
            );
        }
    }
}

#[test]
fn an_exposed_corner_and_a_graded_ledge_have_no_missing_wedges() {
    struct Edge {
        corner: bool,
        grade: f64,
        width: f64,
    }
    impl Ground for Edge {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let h = if self.corner {
                if x >= 0. && z >= 0. {
                    0.35
                } else {
                    0.
                }
            } else if self.width > 0. {
                0.42 * (z / self.width).clamp(0., 1.)
            } else if z >= 0. {
                0.42
            } else {
                0.
            };
            Surface {
                height: h + self.grade * z,
                normal: unit_or([0., 1., -self.grade], Y),
                ..Surface::default()
            }
        }
    }
    impl Road for Edge {}
    for (x, z, grade, width, corner) in [
        (-0.15_f64, -0.05_f64, 0., 0., true),
        (-0.1, -0.1, 0., 0., true),
        (-0.1, -0.43, 0.0175, 0., false),
        (-0.1, -0.42, 0., 0.01, false),
    ] {
        // The point of the corner is axially off centre. Obtain the
        // tread radius there by intersecting the support half-planes.
        let height = if corner {
            let r = (0..=10000)
                .map(|i| {
                    let t = i as f64 * 0.001;
                    0.420_f64.hypot(0.007 * t) + 0.020_f64.hypot(0.163 * t) - t * x.abs()
                })
                .fold(f64::INFINITY, f64::min);
            0.35 + (r * r - z * z).sqrt()
        } else {
            0.42 + (RADIUS.powi(2) - (z - width).powi(2)).sqrt()
        };
        let mut g = Edge {
            corner,
            grade,
            width,
        };
        for d in [-0.003, 0.003] {
            let mut v = Vehicle {
                position: [
                    x + HALF_TRACK,
                    height + STATIC_TRAVEL + d,
                    z - HALF_WHEELBASE,
                ],
                ..Vehicle::default()
            };
            v.step(1e-6, Default::default(), &mut g);
            assert_eq!(v.wheels[0].grounded, d < 0., "{x} {z} {d}");
        }
    }
}

#[test]
fn a_wheel_on_its_side_sees_a_narrow_berm_between_hub_and_tread() {
    struct Berm;
    impl Ground for Berm {
        fn sample(&self, x: f64, _: f64) -> Surface {
            let u = (x - 0.25) / 0.05;
            let h = 0.2 * (-u * u).exp();
            Surface {
                height: h,
                normal: unit_or([2. * u * h / 0.05, 1., 0.], Y),
                ..Default::default()
            }
        }
    }
    impl Road for Berm {}
    let mut v = Vehicle {
        orientation: turn(Z, std::f64::consts::FRAC_PI_2),
        ..Default::default()
    };
    v.sync_wheels();
    v.position[0] -= v.wheels[0].position[0];
    v.position[1] += 0.36 - v.wheels[0].position[1];
    let mut buried = v.clone();
    buried.position[1] -= 0.11;
    buried.step(1e-7, Default::default(), &mut Berm);
    assert!(buried.wheels[0].grounded && buried.wheels[0].normal_load.is_finite());
    v.step(1e-7, Default::default(), &mut Berm);
    assert!(
        v.wheels[0].grounded && v.wheels[0].normal[1] > 0.95,
        "{:?}",
        v.wheels[0].normal
    );
}

#[test]
fn two_patches_report_shear_in_the_loaded_tangent_frame() {
    #[derive(Default)]
    struct Kerb(Vec<terrain_systems::ground::Contact>);
    impl Ground for Kerb {
        fn sample(&self, _: f64, z: f64) -> Surface {
            Surface {
                height: if z >= 0. { 0.25 } else { 0. },
                ..Default::default()
            }
        }
        fn apply(&mut self, c: terrain_systems::ground::Contact) {
            if c.wheel == Some(0) {
                self.0.push(c);
            }
        }
    }
    impl Road for Kerb {}
    let mut g = Kerb::default();
    let mut v = Vehicle::spawn(0., -HALF_WHEELBASE - 0.5, 0., &g);
    for _ in 0..120 {
        v.step(1. / 240., Default::default(), &mut g);
    }
    v.velocity[2] = 2.;
    for w in &mut v.wheels {
        w.omega = 2. / (RADIUS - w.deflection);
    }
    let mut overlaps = 0;
    for _ in 0..90 {
        g.0.clear();
        v.step(1. / 240., Default::default(), &mut g);
        if g.0.len() != 2 {
            continue;
        }
        overlaps += 1;
        let w = &v.wheels[0];
        let c =
            g.0.iter()
                .max_by(|x, y| x.normal_load.total_cmp(&y.normal_load))
                .unwrap();
        let tangent = g.0.iter().fold([0.; 3], |s, q| {
            add(
                s,
                sub(
                    scale(q.normal, dot(q.impulse, q.normal) / q.dt),
                    scale(q.impulse, 1. / q.dt),
                ),
            )
        });
        assert_eq!(w.normal, c.normal);
        // The load lies in the middle of what bears, hardly beside the witness.
        assert!(dot(sub(w.point, c.point), c.forward).abs() < 1e-12);
        assert!(norm(sub(w.point, c.point)) < 1e-3);
        assert_eq!(w.pressure, c.pressure);
        assert!((w.normal_load - g.0.iter().map(|q| q.normal_load).sum::<f64>()).abs() < 1e-8);
        assert!((w.tractive_force - dot(tangent, c.forward)).abs() < 1e-8);
        assert!((w.lateral_force - dot(tangent, cross(c.normal, c.forward))).abs() < 1e-8);
    }
    assert!(overlaps > 0);
}

#[test]
fn lateral_contact_with_a_corner_starts_before_the_hub_crosses_it() {
    struct Corner;
    impl Ground for Corner {
        fn sample(&self, x: f64, z: f64) -> Surface {
            Surface {
                height: if x >= 0. && z >= 0. { 0.35 } else { 0. },
                ..Default::default()
            }
        }
    }
    impl Road for Corner {}
    let mut g = Corner;
    let mut v = Vehicle::spawn(-HALF_TRACK - 0.10, -HALF_WHEELBASE - 0.60, 0., &g);
    for _ in 0..120 {
        v.step(1. / 240., Default::default(), &mut g);
    }
    v.velocity[2] = 2.;
    for w in &mut v.wheels {
        w.omega = 2. / (RADIUS - w.deflection);
    }
    let mut reached = false;
    for _ in 0..90 {
        v.step(1. / 240., Default::default(), &mut g);
        let w = &v.wheels[1];
        if w.normal_load > 5000. {
            assert!(w.position[2] < -0.36, "{:?}", w.position);
            reached = true;
            break;
        }
    }
    assert!(reached);
}

#[test]
fn both_loaded_surfaces_follow_the_local_frame_and_expire_on_separation() {
    use terrain_vehicle::PatchPlane;
    let mut g = Step { n: Z, h: 0.25 };
    let mut v = Vehicle::spawn(0., -HALF_WHEELBASE - 0.42, 0., &g);
    v.velocity[2] = 2.;
    for _ in 0..40 {
        v.step(1. / 240., Controls::default(), &mut g);
        let w = v.wheels[0];
        let [a, b] = w.patches;
        if b.load == 0. {
            continue;
        }
        assert!(a.load >= b.load && b.load > 0.);
        assert_eq!(a.load + b.load, w.normal_load);
        assert_eq!(a.point, w.point);
        assert_eq!(a.normal, w.normal);
        assert_eq!(a.compression, w.deflection);
        assert!(dot(a.normal, b.normal) < 0.6);
        for p in w.patches {
            assert!((norm(p.normal) - 1.).abs() < 1e-12);
            assert!((norm(p.forward) - 1.).abs() < 1e-12);
            assert!(dot(p.normal, p.forward).abs() < 1e-12);
            assert!(p.width > 0. && p.length > 0.);
            let height = if p.normal[1] > 0.95 { 0. } else { g.h };
            assert!((p.point[1] - height).abs() < 1e-6, "{p:?}");
        }
        let delta = [24., 4., -12.];
        v.translate(delta);
        for (new, old) in v.wheels[0].patches.into_iter().zip(w.patches) {
            assert_eq!(
                new,
                PatchPlane {
                    point: add(old.point, delta),
                    ..old
                }
            );
        }
        let mut towed = v.clone();
        towed.relocate(0., -5., 0., &g);
        assert!(towed
            .wheels
            .iter()
            .all(|w| w.patches == [PatchPlane::default(); 2]));
        v.step(1. / 240., Controls::default(), &mut g);
        assert!(v
            .wheels
            .iter()
            .all(|w| w.patches == [PatchPlane::default(); 2]));
        return;
    }
    panic!("missing floor and edge support");
}
