//! Regression tests for local tyre support on curved/concave roads, smooth
//! approaches, diagonal/steered bevels and graded steps, rolled narrow ridges,
//! energy/momentum invariants, and slope/lateral grazing continuity.

use oxel_systems::ground::{Contact, Ground, Strength, Surface};
use oxel_systems::math::*;
use oxel_vehicle::rigid::{
    GRAVITY, HALF_TRACK, HALF_WHEELBASE, INERTIA, RADIUS, SPRUNG_MASS, STATIC_TRAVEL,
    TYRE_STIFFNESS, WIDTH,
};
use oxel_vehicle::{Controls, PatchPlane, Road, Vehicle};

const RUBBER: [(f64, f64); 2] = [(0.420, 0.007), (RADIUS - 0.420, WIDTH * 0.5 - 0.007)];
const ALLOY: [(f64, f64); 2] = [(0.2649, 0.0013), (0.0006383083, 0.1459212897)];

fn support_vec(axle: Vec3, n: Vec3, profile: [(f64, f64); 2]) -> Vec3 {
    let a = dot(axle, n);
    let radial = sub(n, scale(axle, a));
    let r2 = dot(radial, radial);
    let surf = |(r, b): (f64, f64)| {
        let den = ((b * a).powi(2) + r * r * r2).sqrt();
        scale(add(scale(axle, b * b * a), scale(radial, r * r)), -1. / den)
    };
    add(surf(profile[0]), surf(profile[1]))
}

fn exact_point_gap_ny_ge_0(c: Vec3, axle: Vec3, p: Vec3, profile: [(f64, f64); 2]) -> f64 {
    let d = sub(c, p);
    let t = dot(d, axle);
    let rad = sub(d, scale(axle, t));
    let r = if axle[2].abs() < 0.8 { Z } else { X };
    let ff = unit_or(sub(r, scale(axle, dot(axle, r))), X);
    let u = unit_or(rad, ff);
    let v = scale(axle, t.signum());
    let mut best = f64::NEG_INFINITY;
    for k in 0..=160 {
        let th = (k as f64 / 160.) * std::f64::consts::FRAC_PI_2;
        let n = add(scale(u, th.cos()), scale(v, th.sin()));
        if n[1] >= -1e-12 {
            let h_sup = -dot(support_vec(axle, n, profile), n);
            best = best.max(dot(d, n) - h_sup);
        }
    }
    let b_h = unit_or([axle[0], 0., axle[2]], X);
    let f_h = cross(b_h, Y);
    let uh = scale(f_h, dot(f_h, d).signum());
    let vh = scale(b_h, dot(b_h, d).signum());
    for k in 0..=160 {
        let th = (k as f64 / 160.) * std::f64::consts::FRAC_PI_2;
        let n = add(scale(uh, th.cos()), scale(vh, th.sin()));
        let h_sup = -dot(support_vec(axle, n, profile), n);
        best = best.max(dot(d, n) - h_sup);
    }
    best
}

fn exact_line_gap(
    c: Vec3,
    axle: Vec3,
    nx: f64,
    nz: f64,
    s0: f64,
    h_fn: impl Fn(f64, f64) -> f64,
    profile: [(f64, f64); 2],
) -> f64 {
    let (tx, tz) = (-nz, nx);
    let t_c = tx * c[0] + tz * c[2];
    (-160..=160)
        .map(|k| {
            let t = t_c + k as f64 * 0.003;
            let x = nx * s0 + tx * t;
            let z = nz * s0 + tz * t;
            exact_point_gap_ny_ge_0(c, axle, [x, h_fn(x, z), z], profile)
        })
        .fold(f64::INFINITY, f64::min)
}

fn mechanical(v: &Vehicle) -> f64 {
    let wb = inverse(v.orientation, v.angular_velocity);
    let mut e = SPRUNG_MASS * dot(v.velocity, v.velocity);
    for k in 0..3 {
        e += INERTIA[k] * wb[k].powi(2);
    }
    for w in &v.wheels {
        e += w.mass() * dot(w.velocity, w.velocity)
            + w.inertia() * w.omega.powi(2)
            + 2. * oxel_vehicle::rigid::spring_energy(w.travel);
    }
    e / 2. + v.mass() * GRAVITY * v.center_of_mass()[1]
}

fn mechanical_with_tyres(v: &Vehicle) -> f64 {
    mechanical(v)
        + v.wheels
            .iter()
            .filter(|w| w.grounded)
            .map(|w| 0.5 * TYRE_STIFFNESS * w.deflection.powi(2))
            .sum::<f64>()
}

#[derive(Default)]
struct ConcaveObstacle {
    radius: f64,
    height: f64,
    bevel: f64,
    lateral: bool,
    frictionless: bool,
    material: u32,
    soil_depth: f64,
    contacts: Vec<Contact>,
    impulse: Vec3,
    moment: Vec3,
}
impl Ground for ConcaveObstacle {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let s = if self.lateral { x } else { z };
        let road = if self.radius.is_finite() {
            0.5 * s * s / self.radius
        } else {
            0.
        };
        let d_road = if self.radius.is_finite() {
            s / self.radius
        } else {
            0.
        };
        let (obs, d_obs) = if self.bevel <= 0. {
            (if s >= 0. { self.height } else { 0. }, 0.)
        } else if s <= 0. {
            (0., 0.)
        } else if s >= self.bevel {
            (self.height, 0.)
        } else {
            (self.height * s / self.bevel, self.height / self.bevel)
        };
        let ds = d_road + d_obs;
        Surface {
            height: road + obs,
            normal: unit_or(
                if self.lateral {
                    [-ds, 1., 0.]
                } else {
                    [0., 1., -ds]
                },
                Y,
            ),
            material: if self.frictionless { 1 } else { self.material },
            soil_depth: self.soil_depth,
            ..Default::default()
        }
    }
    fn strength(&self, _: f64, _: f64, _: f64, _: f64) -> Option<Strength> {
        self.frictionless.then(Strength::default)
    }
    fn apply(&mut self, c: Contact) {
        self.impulse = add(self.impulse, c.impulse);
        self.moment = add(self.moment, add(c.moment, cross(c.point, c.impulse)));
        self.contacts.push(c);
    }
}
impl Road for ConcaveObstacle {}

#[test]
fn concave_road_and_smooth_foot_do_not_hide_frontal_or_lateral_obstacles() {
    for &(label, radius, bevel, lateral) in &[
        ("R=50km frontal step", 50_000., 0., false),
        ("R=100m frontal step", 100., 0., false),
        ("R=100m frontal 5cm bevel", 100., 0.05, false),
        ("R=100m lateral step", 100., 0., true),
        ("R=100m lateral 2cm bevel", 100., 0.02, true),
    ] {
        let mut g = ConcaveObstacle {
            radius,
            height: 0.25,
            bevel,
            lateral,
            ..Default::default()
        };
        let (x0, z0, vx, vz, wid) = if lateral {
            (-HALF_TRACK - 0.30, 0., 2.0, 0., 1usize)
        } else {
            (0., -HALF_WHEELBASE - 0.55, 0., 2.0, 0usize)
        };
        let mut v = Vehicle::spawn(x0, z0, 0., &g);
        for _ in 0..120 {
            v.step(1. / 240., Controls::default(), &mut g);
        }
        v.velocity = [vx, 0., vz];
        for w in &mut v.wheels {
            w.omega = vz / (RADIUS - w.deflection);
        }
        v.sync_wheels();

        let mut hidden_pen = 0.0_f64;
        let mut first_load = 0.0_f64;
        let mut min_alloy = f64::INFINITY;
        let mut saw_wall = false;
        for _ in 0..100 {
            g.contacts.clear();
            v.step(
                1. / 240.,
                Controls {
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            let w = v.wheels[wid];
            let a = rotate(w.orientation, X);
            let edge = if lateral {
                [bevel, g.height(bevel, w.position[2]), w.position[2]]
            } else {
                [w.position[0], g.height(w.position[0], bevel), bevel]
            };
            let g_rub = exact_point_gap_ny_ge_0(w.position, a, edge, RUBBER);
            let g_rim = exact_point_gap_ny_ge_0(w.position, a, edge, ALLOY);
            min_alloy = min_alloy.min(g_rim);
            if !saw_wall {
                if let Some(wc) = g
                    .contacts
                    .iter()
                    .find(|c| c.wheel == Some(wid) && c.normal[1] < 0.95)
                {
                    saw_wall = true;
                    first_load = wc.normal_load;
                } else if g_rub < 0. {
                    hidden_pen = hidden_pen.max(-g_rub);
                }
            }
        }
        assert!(
            saw_wall && hidden_pen < 0.008 && first_load < 6000. && min_alloy > -0.003,
            "{label}: saw_wall={saw_wall}, hidden_pen={hidden_pen:.4} m, first_load={first_load:.0} N, min_alloy={min_alloy:+.4} m"
        );
    }

    // Smooth concave-up foot on a Gaussian ridge and a tanh bank.
    struct SmoothObs {
        tanh: bool,
        w: f64,
        contacts: Vec<Contact>,
    }
    impl Ground for SmoothObs {
        fn sample(&self, _: f64, z: f64) -> Surface {
            let u = z / self.w;
            let (h, dz) = if self.tanh {
                let th = u.tanh();
                (0.125 * (1. + th), 0.125 * (1. - th * th) / self.w)
            } else {
                let h = 0.25 * (-u * u).exp();
                (h, -2. * u / self.w * h)
            };
            Surface {
                height: h,
                normal: unit_or([0., 1., -dz], Y),
                ..Default::default()
            }
        }
        fn apply(&mut self, c: Contact) {
            self.contacts.push(c);
        }
    }
    impl Road for SmoothObs {}
    for &(label, tanh, w_scale) in &[
        ("smooth ridge sig=0.08", false, 0.08),
        ("smooth tanh w=0.05", true, 0.05),
    ] {
        let mut g = SmoothObs {
            tanh,
            w: w_scale,
            contacts: vec![],
        };
        let mut v = Vehicle::spawn(0., -HALF_WHEELBASE - 0.60 - 4. * w_scale, 0., &g);
        for _ in 0..120 {
            v.step(1. / 240., Controls::default(), &mut g);
        }
        v.velocity = [0., 0., 2.0];
        for wh in &mut v.wheels {
            wh.omega = 2.0 / (RADIUS - wh.deflection);
        }
        v.sync_wheels();
        let mut hidden_pen = 0.0_f64;
        let mut first_load = 0.0_f64;
        let mut saw_wall = false;
        for _ in 0..160 {
            g.contacts.clear();
            v.step(
                1. / 240.,
                Controls {
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            let w0 = v.wheels[0];
            let a = rotate(w0.orientation, X);
            let pen = (-20..=40)
                .map(|k| {
                    let pz = -2. * w_scale + k as f64 * 0.008;
                    let py = g.height(0., pz);
                    if py > 0.02 {
                        (-exact_point_gap_ny_ge_0(w0.position, a, [w0.position[0], py, pz], RUBBER))
                            .max(0.)
                    } else {
                        0.
                    }
                })
                .fold(0.0_f64, f64::max);
            if !saw_wall {
                if let Some(wc) = g
                    .contacts
                    .iter()
                    .find(|c| c.wheel == Some(0) && c.normal[1] < 0.96)
                {
                    saw_wall = true;
                    first_load = wc.normal_load;
                } else {
                    hidden_pen = hidden_pen.max(pen);
                }
            }
        }
        assert!(
            saw_wall && hidden_pen < 0.005 && first_load < 5000.,
            "{label}: saw_wall={saw_wall}, hidden_pen={hidden_pen:.4} m, first_load={first_load:.0} N"
        );
    }
}

#[test]
fn diagonal_bevels_graded_steps_steered_kerbs_and_rolled_ridges_do_not_stall() {
    struct DiagObs {
        nx: f64,
        nz: f64,
        h: f64,
        bevel: f64,
        grade: f64,
        contacts: Vec<Contact>,
    }
    impl Ground for DiagObs {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let s = self.nx * x + self.nz * z;
            let (eh, ds) = if self.bevel <= 0. {
                (if s >= 0. { self.h } else { 0. }, 0.)
            } else if s <= 0. {
                (0., 0.)
            } else if s >= self.bevel {
                (self.h, 0.)
            } else {
                (self.h * s / self.bevel, self.h / self.bevel)
            };
            Surface {
                height: eh + self.grade * z,
                normal: unit_or([-ds * self.nx, 1., -ds * self.nz - self.grade], Y),
                ..Default::default()
            }
        }
        fn apply(&mut self, c: Contact) {
            self.contacts.push(c);
        }
    }
    impl Road for DiagObs {}

    // Static first-touch accuracy across diagonal graded steps, narrow bevels, and steered kerbs.
    for &(label, ang_deg, bevel, grade, steer) in &[
        ("45deg 1deg-graded step", 45.0_f64, 0.0, 0.0175, 0.0),
        ("45deg 1cm bevel", 45.0, 0.01, 0.0, 0.0),
        ("30deg 1cm bevel", 30.0, 0.01, 0.0, 0.0),
        ("0deg 1cm bevel steer=32", 0.0, 0.01, 0.0, 0.56),
        ("0deg 1deg-graded steer=32", 0.0, 0.0, 0.0175, 0.56),
    ] {
        let ang = ang_deg.to_radians();
        let (nx, nz) = (ang.sin(), ang.cos());
        let mut g = DiagObs {
            nx,
            nz,
            h: 0.30,
            bevel,
            grade,
            contacts: vec![],
        };
        let mut v0 = Vehicle::default();
        v0.wheels[0].steer = steer;
        v0.sync_wheels();
        let axle = rotate(v0.orientation, v0.wheels[0].local_axle());
        let (mut lo, mut hi) = (0.10, 0.55);
        for _ in 0..24 {
            let mid = 0.5 * (lo + hi);
            let g_top = exact_line_gap(
                [-nx * mid, 0.45, -nz * mid],
                axle,
                nx,
                nz,
                bevel,
                |x, z| g.height(x, z),
                RUBBER,
            );
            if g_top < 0. {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let s_true = 0.5 * (lo + hi);
        for &(delta, expect_grounded) in &[(-0.002, true), (0.002, false)] {
            let mut vt = v0.clone();
            let target = [-nx * (s_true + delta), 0.45, -nz * (s_true + delta)];
            vt.position = add(vt.position, sub(target, vt.wheels[0].position));
            vt.sync_wheels();
            vt.step(
                1e-6,
                Controls {
                    steer: steer / 0.56,
                    ..Default::default()
                },
                &mut g,
            );
            assert_eq!(
                vt.wheels[0].grounded, expect_grounded,
                "{label}: s_true={s_true:.4}, delta={delta:+.4}, grounded={}",
                vt.wheels[0].grounded
            );
        }
    }

    // Dynamic grounded drive into a 45-deg 1 cm bevel: first wall contact activates
    // before 5 mm hidden penetration with an accurate ~45-deg normal.
    let d = std::f64::consts::FRAC_1_SQRT_2;
    let mut g = DiagObs {
        nx: d,
        nz: d,
        h: 0.30,
        bevel: 0.01,
        grade: 0.,
        contacts: vec![],
    };
    let mut v = Vehicle::spawn(-HALF_TRACK - 0.60 * d, -HALF_WHEELBASE - 0.60 * d, 0., &g);
    for _ in 0..120 {
        v.step(1. / 240., Controls::default(), &mut g);
    }
    v.velocity = [2.0 * d, 0., 2.0 * d];
    for w in &mut v.wheels {
        w.omega = 2.0 * d / (RADIUS - w.deflection);
    }
    v.sync_wheels();
    let mut hidden_pen = 0.0_f64;
    let mut first_wall_n = None;
    for _ in 0..60 {
        g.contacts.clear();
        v.step(
            1. / 240.,
            Controls {
                four_wheel_drive: false,
                ..Default::default()
            },
            &mut g,
        );
        let w1 = v.wheels[1];
        let a = rotate(w1.orientation, X);
        let pen =
            (-exact_line_gap(w1.position, a, d, d, 0.01, |x, z| g.height(x, z), RUBBER)).max(0.);
        if let Some(wc) = g
            .contacts
            .iter()
            .find(|c| c.wheel == Some(1) && c.normal[1] < 0.95)
        {
            first_wall_n = Some(wc.normal);
            break;
        }
        hidden_pen = hidden_pen.max(pen);
    }
    let n = first_wall_n.expect("expected 45-deg bevel wall contact");
    assert!(
        hidden_pen < 0.005 && n[0] < -0.55 && n[2] < -0.55 && (n[0] - n[2]).abs() < 0.08,
        "45deg 1cm bevel: hidden_pen={hidden_pen:.4} m, first_wall_n={n:?}"
    );

    // Rolled 45-deg wheel over a smooth 45-deg Gaussian ridge (h=0.25, sig=0.05).
    struct DiagRidge;
    impl Ground for DiagRidge {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let s = (x + z) * std::f64::consts::FRAC_1_SQRT_2;
            let u = s / 0.05;
            let h = 0.25 * (-u * u).exp();
            let ds = -2. * u / 0.05 * h;
            Surface {
                height: h,
                normal: unit_or(
                    [
                        -ds * std::f64::consts::FRAC_1_SQRT_2,
                        1.,
                        -ds * std::f64::consts::FRAC_1_SQRT_2,
                    ],
                    Y,
                ),
                ..Default::default()
            }
        }
    }
    impl Road for DiagRidge {}
    let mut gr = DiagRidge;
    for &s_hub in &[-0.20, -0.10, 0.0, 0.08, 0.12, 0.16, 0.20] {
        let mut vr = Vehicle {
            orientation: turn(Z, std::f64::consts::FRAC_PI_4),
            ..Default::default()
        };
        vr.sync_wheels();
        vr.position = add(
            vr.position,
            sub([s_hub * d, 0.45, s_hub * d], vr.wheels[0].position),
        );
        vr.sync_wheels();
        let a = rotate(vr.orientation, vr.wheels[0].local_axle());
        let rub_pen = (-exact_line_gap(
            vr.wheels[0].position,
            a,
            d,
            d,
            0.,
            |x, z| gr.height(x, z),
            RUBBER,
        ))
        .max(0.);
        assert!(rub_pen > 0.05);
        vr.step(1e-6, Controls::default(), &mut gr);
        assert!(
            vr.wheels[0].grounded && vr.wheels[0].deflection > 0.03,
            "rolled 45deg ridge s={s_hub:+.2}: grounded={} defl={:.4} (true rub_pen={rub_pen:.4})",
            vr.wheels[0].grounded,
            vr.wheels[0].deflection
        );
    }
}

#[test]
fn curved_approach_and_diagonal_banks_preserve_energy_and_momentum() {
    // Passivity on frictionless bevels over concave approach roads (flat + R=100m).
    for &(radius, bevel) in &[
        (f64::INFINITY, 0.02),
        (f64::INFINITY, 0.10),
        (100., 0.05),
        (100., 0.10),
    ] {
        let mut g = ConcaveObstacle {
            radius,
            height: 0.25,
            bevel,
            lateral: true,
            frictionless: true,
            ..Default::default()
        };
        let mut v = Vehicle::spawn(-HALF_TRACK - 0.173, 0., 0., &g);
        for _ in 0..120 {
            v.step(1. / 240., Controls::default(), &mut g);
        }
        v.velocity[0] = 2.0;
        v.sync_wheels();
        let e0 = mechanical_with_tyres(&v);
        for k in 0..240 {
            v.step(1. / 240., Controls::default(), &mut g);
            let gain = mechanical(&v) - e0;
            assert!(
                gain < 1.0,
                "radius={radius} bevel={bevel} step={k} gain={gain:.2} J"
            );
        }
    }

    // Linear and angular momentum reciprocity across dual-contact impacts on a
    // concave bevel of 5 cm, on a road and on soil.
    for (material, soil_depth) in [(0u32, 0.), (2, 0.48)] {
        let mut g = ConcaveObstacle {
            radius: 100.,
            height: 0.25,
            bevel: 0.05,
            lateral: false,
            material,
            soil_depth,
            ..Default::default()
        };
        let mut v = Vehicle::spawn(0., -HALF_WHEELBASE - 0.55, 0., &g);
        v.air.gas = 1e30; // It weighs nothing and holds nothing back.
        for _ in 0..120 {
            v.step(1. / 240., Controls::default(), &mut g);
        }
        v.velocity = [0., 0., 2.2];
        for w in &mut v.wheels {
            w.omega = 2.2 / (RADIUS - w.deflection);
        }
        v.sync_wheels();
        g.impulse = [0.; 3];
        g.moment = [0.; 3];
        let (p0, l0) = v.momenta();
        let mut exp_l = add(l0, cross(v.center_of_mass(), p0));
        let h = 1. / 240.;
        let steps = 100;
        let mut dual_steps = 0usize;
        for _ in 0..steps {
            g.contacts.clear();
            exp_l = add(
                exp_l,
                cross(
                    add(
                        v.center_of_mass(),
                        scale(v.momenta().0, h / (2. * v.mass())),
                    ),
                    scale(DOWN, v.mass() * GRAVITY * h),
                ),
            );
            v.step(
                h,
                Controls {
                    throttle: 0.4,
                    steer: 0.25,
                    ..Default::default()
                },
                &mut g,
            );
            if g.contacts.iter().filter(|c| c.wheel == Some(0)).count() >= 2 {
                dual_steps += 1;
            }
        }
        let (pn, ln) = v.momenta();
        let p_err = norm(sub(
            add(pn, g.impulse),
            add(p0, scale(DOWN, v.mass() * GRAVITY * h * steps as f64)),
        ));
        let l_err = norm(sub(
            add(add(ln, cross(v.center_of_mass(), pn)), g.moment),
            exp_l,
        ));
        assert!(
            dual_steps > 0 && p_err < 1e-9 && l_err < 1e-8,
            "{material}: dual_steps={dual_steps}, p_err={p_err:.2e}, l_err={l_err:.2e}"
        );
    }
}

#[test]
fn slope_and_lateral_grazing_continuity() {
    // 1. A smooth concave bowl without obstacles must keep a single contact per wheel
    //    (no spurious duplicate patch inflating stiffness).
    let mut bowl = ConcaveObstacle {
        radius: 50.,
        height: 0.,
        ..Default::default()
    };
    let mut vb = Vehicle::spawn(0., -1.0, 0., &bowl);
    for _ in 0..120 {
        bowl.contacts.clear();
        vb.step(1. / 240., Controls::default(), &mut bowl);
    }
    for i in 0..4 {
        let cnt = bowl.contacts.iter().filter(|c| c.wheel == Some(i)).count();
        assert_eq!(
            cnt, 1,
            "smooth R=50m concave road wheel {i} contact count={cnt}"
        );
    }

    // 2. Smooth ramp transitions across slopes 15..35 deg: no missed contact and
    //    no phantom energy gain on frictionless ramps.
    struct Ramp {
        slope: f64,
    }
    impl Ground for Ramp {
        fn sample(&self, _: f64, z: f64) -> Surface {
            if z <= 0. {
                Surface {
                    material: 1,
                    ..Default::default()
                }
            } else {
                Surface {
                    height: self.slope * z,
                    normal: unit_or([0., 1., -self.slope], Y),
                    material: 1,
                    ..Default::default()
                }
            }
        }
        fn strength(&self, _: f64, _: f64, _: f64, _: f64) -> Option<Strength> {
            Some(Strength::default())
        }
    }
    impl Road for Ramp {}
    for &deg in &[15.0_f64, 22.0, 28.0, 35.0] {
        let mut g = Ramp {
            slope: deg.to_radians().tan(),
        };
        let mut v = Vehicle::spawn(0., -HALF_WHEELBASE - 0.45, 0., &g);
        for _ in 0..120 {
            v.step(1. / 240., Controls::default(), &mut g);
        }
        v.velocity = [0., 0., 2.5];
        for w in &mut v.wheels {
            w.omega = 2.5 / (RADIUS - w.deflection);
        }
        v.sync_wheels();
        let e0 = mechanical_with_tyres(&v);
        let mut climbed = false;
        for step in 0..120 {
            v.step(
                1. / 240.,
                Controls {
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            let gain = mechanical(&v) - e0;
            assert!(gain < 1.0, "ramp {deg}deg step {step} gain={gain:.2} J");
            if v.wheels[0].grounded && v.wheels[0].normal[2] < -0.2 {
                climbed = true;
            }
        }
        assert!(climbed, "ramp {deg}deg never engaged front wheel");
    }

    // 3. Lateral grazing along a bevel on a concave road (shallow approach angle):
    //    must engage at first touch, stay passive, avoid upward launch, and keep rim clear.
    let mut g = ConcaveObstacle {
        radius: 200.,
        height: 0.25,
        bevel: 0.02,
        lateral: true,
        frictionless: true,
        ..Default::default()
    };
    let mut v = Vehicle::spawn(-HALF_TRACK - 0.22, 0., 0., &g);
    for _ in 0..120 {
        v.step(1. / 240., Controls::default(), &mut g);
    }
    v.velocity = [0.6, 0., 3.0];
    for w in &mut v.wheels {
        w.omega = 3.0 / (RADIUS - w.deflection);
    }
    v.sync_wheels();
    let e0 = mechanical_with_tyres(&v);
    let y0 = v.center_of_mass()[1];
    let mut hidden_pen = 0.0_f64;
    let mut saw_side = false;
    let mut min_alloy = f64::INFINITY;
    for step in 0..180 {
        g.contacts.clear();
        v.step(
            1. / 240.,
            Controls {
                four_wheel_drive: false,
                ..Default::default()
            },
            &mut g,
        );
        let gain = mechanical(&v) - e0;
        let lift = v.center_of_mass()[1] - y0;
        assert!(
            gain < 1.0 && lift < 0.04,
            "lateral graze step {step}: gain={gain:.2} J, lift={lift:.4} m"
        );
        let w1 = v.wheels[1];
        let a = rotate(w1.orientation, X);
        let edge = [0.02, g.height(0.02, w1.position[2]), w1.position[2]];
        let g_rub = exact_point_gap_ny_ge_0(w1.position, a, edge, RUBBER);
        let g_rim = exact_point_gap_ny_ge_0(w1.position, a, edge, ALLOY);
        min_alloy = min_alloy.min(g_rim);
        if !saw_side {
            if g.contacts
                .iter()
                .any(|c| c.wheel == Some(1) && c.normal[0] < -0.5)
            {
                saw_side = true;
            } else if g_rub < 0. {
                hidden_pen = hidden_pen.max(-g_rub);
            }
        }
    }
    assert!(
        saw_side && hidden_pen < 0.005 && min_alloy > -0.003,
        "lateral graze: saw_side={saw_side}, hidden_pen={hidden_pen:.4} m, min_alloy={min_alloy:+.4} m"
    );
}

#[test]
fn oblique_and_steered_terrace_samples_high_side_material_and_soft_rim_clearance() {
    struct TwoMatTerrace {
        nx: f64,
        nz: f64,
        h: f64,
        contacts: Vec<Contact>,
        impulse: Vec3,
        moment: Vec3,
    }
    impl Ground for TwoMatTerrace {
        fn sample(&self, x: f64, z: f64) -> Surface {
            if self.nx * x + self.nz * z >= 0. {
                Surface {
                    height: self.h,
                    material: 2,
                    soil_depth: 0.48,
                    ..Default::default()
                }
            } else {
                Surface {
                    height: 0.,
                    material: 0,
                    soil_depth: 0.,
                    ..Default::default()
                }
            }
        }
        fn strength(&self, x: f64, z: f64, p: f64, _: f64) -> Option<Strength> {
            (self.sample(x, z).material == 2).then_some(Strength {
                shear_pa: 0.53 * p,
                shear_length: 0.03,
                sinkage: 0.06,
                rolling: 0.14,
            })
        }
        fn apply(&mut self, c: Contact) {
            self.impulse = add(self.impulse, c.impulse);
            self.moment = add(self.moment, add(c.moment, cross(c.point, c.impulse)));
            self.contacts.push(c);
        }
    }
    impl Road for TwoMatTerrace {}

    for &(label, ang_deg, steer, start_dist, speed) in &[
        ("0deg frontal steer=20deg", 0.0_f64, 0.35, 0.55, 2.5),
        ("0deg frontal steer=32deg", 0.0, 0.56, 0.55, 2.5),
        ("30deg oblique steer=0", 30.0, 0.0, 0.55, 2.5),
        ("45deg oblique steer=0", 45.0, 0.0, 0.55, 2.5),
        ("45deg oblique v=5 hard impact", 45.0, 0.0, 0.55, 5.0),
        ("60deg oblique steer=0", 60.0, 0.0, 0.55, 2.5),
        ("90deg lateral steer=0", 90.0, 0.0, 0.24, 2.5),
        ("90deg lateral steer=20deg", 90.0, 0.35, 0.55, 2.5),
    ] {
        let ang = ang_deg.to_radians();
        let (nx, nz) = (ang.sin(), ang.cos());
        let mut g = TwoMatTerrace {
            nx,
            nz,
            h: 0.25,
            contacts: vec![],
            impulse: [0.; 3],
            moment: [0.; 3],
        };
        let mut v = Vehicle {
            ..Vehicle::default()
        };
        v.air.gas = 1e30; // It weighs nothing and holds nothing back.
        v.wheels[0].steer = steer;
        v.wheels[1].steer = steer;
        v.sync_wheels();
        let cur = v.wheels[1].position;
        v.position[0] += -start_dist * nx - cur[0];
        v.position[2] += -start_dist * nz - cur[2];
        v.sync_wheels();
        for _ in 0..120 {
            v.step(
                1. / 240.,
                Controls {
                    steer: steer / 0.56,
                    ..Default::default()
                },
                &mut g,
            );
        }
        v.velocity = [speed * nx, 0., speed * nz];
        v.sync_wheels();
        g.impulse = [0.; 3];
        g.moment = [0.; 3];
        let (p0, l0) = v.momenta();
        let mut exp_l = add(l0, cross(v.center_of_mass(), p0));
        let h = 1. / 240.;
        let steps = 120;
        let mut wall_hits = 0usize;
        let mut wrong_mat = 0usize;
        let mut lost_bed = 0usize;
        let mut dual_steps = 0usize;
        let mut peak_load = 0.0_f64;
        for _ in 0..steps {
            g.contacts.clear();
            exp_l = add(
                exp_l,
                cross(
                    add(
                        v.center_of_mass(),
                        scale(v.momenta().0, h / (2. * v.mass())),
                    ),
                    scale(DOWN, v.mass() * GRAVITY * h),
                ),
            );
            v.step(
                h,
                Controls {
                    steer: steer / 0.56,
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            // Where the wheel read the ground that carries it. On the face of the wall a rounding
            // error decides which side that is, so look a micrometre into it.
            let walls = v.wheels[1]
                .patches
                .iter()
                .filter(|p| p.load > 0. && p.normal[1] < 0.95);
            let into = |p: &PatchPlane| sub(p.point, scale(p.normal, 1e-6));
            wrong_mat += walls
                .map(into)
                .filter(|p| g.sample(p[0], p[2]).material != 2)
                .count();
            let w1_cs: Vec<_> = g.contacts.iter().filter(|c| c.wheel == Some(1)).collect();
            if w1_cs.len() >= 2 {
                dual_steps += 1;
            }
            for c in w1_cs {
                if c.normal[1] < 0.95 {
                    wall_hits += 1;
                    peak_load = peak_load.max(c.normal_load);
                    // The point of a pure impact on the sidewall lies on the edge.
                    let axle = rotate(v.orientation, v.wheels[1].local_axle());
                    if dot(axle, c.normal).abs() < 0.9995 && c.target_sinkage.is_none() {
                        lost_bed += 1;
                    }
                }
            }
        }
        let (pn, ln) = v.momenta();
        let p_err = norm(sub(
            add(pn, g.impulse),
            add(p0, scale(DOWN, v.mass() * GRAVITY * h * steps as f64)),
        ));
        let l_err = norm(sub(
            add(add(ln, cross(v.center_of_mass(), pn)), g.moment),
            exp_l,
        ));
        // On a vertical wall (n[1] == 0), vertical soil_depth does not cushion
        // the 2.3 cm pure-axial sidewall; check soft-sand rim relief whenever
        // the step normal has an upward component (all oblique/steered cases).
        let soft_rim_ok = (ang_deg == 90.0 && steer == 0.0) || peak_load < 80_000.;
        assert!(
            wall_hits > 0
                && wrong_mat == 0
                && lost_bed == 0
                && dual_steps > 0
                && soft_rim_ok
                && p_err < 1e-8
                && l_err < 1e-7,
            "{label}: wall_hits={wall_hits}, wrong_mat={wrong_mat}, lost_bed={lost_bed}, dual={dual_steps}, peak_N={peak_load:.0} N, p_err={p_err:.2e}, l_err={l_err:.2e}"
        );
    }
}

#[test]
fn moderate_ramps_engage_continuously_without_duplicating_nearly_planar_stiffness() {
    struct BlendedRamp {
        nx: f64,
        nz: f64,
        slope: f64,
        blend: f64,
        frictionless: bool,
        contacts: Vec<Contact>,
    }
    impl Ground for BlendedRamp {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let s = self.nx * x + self.nz * z;
            let (h, ds) = if s <= 0. {
                (0., 0.)
            } else if self.blend > 0. && s < self.blend {
                (
                    0.5 * self.slope * s * s / self.blend,
                    self.slope * s / self.blend,
                )
            } else {
                (self.slope * (s - 0.5 * self.blend), self.slope)
            };
            Surface {
                height: h,
                normal: unit_or([-ds * self.nx, 1., -ds * self.nz], Y),
                material: if self.frictionless { 1 } else { 0 },
                ..Default::default()
            }
        }
        fn strength(&self, _: f64, _: f64, _: f64, _: f64) -> Option<Strength> {
            self.frictionless.then(Strength::default)
        }
        fn apply(&mut self, c: Contact) {
            self.contacts.push(c);
        }
    }
    impl Road for BlendedRamp {}

    // 1. Frontal moderate ramps (20..35 deg) at 3 m/s cruise: true dual contacts,
    //    low hidden penetration, and no discontinuous normal jump.
    let frontal = |deg: f64, bumper: bool| {
        let slope = deg.to_radians().tan();
        let n_ramp = unit_or([0., 1., -slope], Y);
        let mut g = BlendedRamp {
            nx: 0.,
            nz: 1.,
            slope,
            blend: 0.,
            frictionless: false,
            contacts: vec![],
        };
        let mut build = oxel_vehicle::fleet::pickup();
        if !bumper {
            // Let the tyre meet the break before the front overhang lifts it.
            std::sync::Arc::make_mut(&mut build)
                .body
                .points
                .retain(|p| p[2] <= HALF_WHEELBASE);
        }
        let mut v = Vehicle::new(build).put(0., -HALF_WHEELBASE - 0.45, 0., &g);
        for _ in 0..120 {
            v.step(1. / 240., Controls::default(), &mut g);
        }
        v.velocity = [0., 0., 3.0];
        for w in &mut v.wheels {
            w.omega = 3.0 / (RADIUS - w.deflection);
        }
        v.sync_wheels();
        let mut hidden_pen = 0.0_f64;
        let mut max_dn = 0.0_f64;
        let mut prev_n = v.wheels[0].normal_load;
        let mut dual = 0usize;
        let mut lifted = false;
        let mut reached = false;
        for _ in 0..100 {
            g.contacts.clear();
            v.step(
                1. / 240.,
                Controls {
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            let w0 = v.wheels[0];
            max_dn = max_dn.max((w0.normal_load - prev_n).abs());
            prev_n = w0.normal_load;
            let cs: Vec<_> = g.contacts.iter().filter(|c| c.wheel == Some(0)).collect();
            if cs.len() >= 2 {
                dual += 1;
            }
            let has_ramp = cs.iter().any(|c| c.normal[2] < -0.15);
            lifted |= !reached
                && cs.is_empty()
                && g.contacts
                    .iter()
                    .any(|c| c.wheel.is_none() && c.normal[2] < -0.15 && c.normal_load > 0.);
            reached |= has_ramp;
            let ramp_gap = dot(w0.position, n_ramp) - RADIUS;
            let z_touch = w0.position[2] - n_ramp[2] * RADIUS;
            if !has_ramp && ramp_gap < 0. && z_touch > 0. {
                hidden_pen = hidden_pen.max(-ramp_gap);
            }
        }
        assert!(
            reached && hidden_pen < 0.005 && max_dn < 2800.,
            "frontal ramp {deg}deg: bumper={bumper}, reached={reached}, hidden_pen={hidden_pen:.4} m, max_dN={max_dn:.1} N"
        );
        (dual, lifted)
    };
    for deg in [20., 22., 24., 25.5, 26.2, 28., 35.] {
        assert!(frontal(deg, false).0 > 0, "no dual contact at {deg}deg");
        // On the steepest approach the stock bumper can carry the axle
        // clear of the flat before the tyre lands on the ramp.
        let (dual, lifted) = frontal(deg, true);
        assert!(dual > 0 || lifted, "unsupported transition at {deg}deg");
    }

    // 2. Heavy-load braking and 2 m drop-in on 24..26.5 deg ramps: dual contacts
    //    must activate without multi-cm hidden penetration.
    for &(label, deg, vz, brake, drop_y) in &[
        ("24deg v=8 brake", 24.0_f64, 8.0, true, 0.0),
        ("25.5deg v=8 brake", 25.5, 8.0, true, 0.0),
        ("26.5deg v=8 brake", 26.5, 8.0, true, 0.0),
        ("24deg 2m drop", 24.0, 4.0, false, 2.0),
        ("25.5deg 2m drop", 25.5, 4.0, false, 2.0),
        ("26.5deg 2m drop", 26.5, 4.0, false, 2.0),
    ] {
        let slope = deg.to_radians().tan();
        let n_ramp = unit_or([0., 1., -slope], Y);
        let mut g = BlendedRamp {
            nx: 0.,
            nz: 1.,
            slope,
            blend: 0.,
            frictionless: false,
            contacts: vec![],
        };
        let mut v = if drop_y > 0. {
            let mut v = Vehicle::default();
            let t_fall = (2. * drop_y / GRAVITY).sqrt();
            v.position = [
                0.,
                STATIC_TRAVEL + RADIUS + drop_y,
                -HALF_WHEELBASE - 0.10 - vz * t_fall,
            ];
            v.velocity = [0., 0., vz];
            v.sync_wheels();
            v
        } else {
            let mut v = Vehicle::spawn(0., -HALF_WHEELBASE - 1.2, 0., &g);
            for _ in 0..120 {
                v.step(1. / 240., Controls::default(), &mut g);
            }
            v.velocity = [0., 0., vz];
            for w in &mut v.wheels {
                w.omega = vz / (RADIUS - w.deflection);
            }
            v.sync_wheels();
            v
        };
        let mut hidden_pen = 0.0_f64;
        let mut min_alloy = f64::INFINITY;
        let mut dual = 0usize;
        let steps = if drop_y > 0. { 320 } else { 120 };
        for _ in 0..steps {
            g.contacts.clear();
            v.step(
                1. / 240.,
                Controls {
                    brake,
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            let w0 = v.wheels[0];
            let cs: Vec<_> = g.contacts.iter().filter(|c| c.wheel == Some(0)).collect();
            if cs.len() >= 2 {
                dual += 1;
            }
            let has_ramp = cs.iter().any(|c| c.normal[2] < -0.15);
            let ramp_gap = dot(w0.position, n_ramp) - RADIUS;
            let z_touch = w0.position[2] - n_ramp[2] * RADIUS;
            if z_touch > 0. {
                let a = rotate(w0.orientation, X);
                let rim_h = -dot(support_vec(a, n_ramp, ALLOY), n_ramp);
                min_alloy = min_alloy.min(dot(w0.position, n_ramp) - rim_h);
                if !has_ramp && ramp_gap < 0. {
                    hidden_pen = hidden_pen.max(-ramp_gap);
                }
            }
        }
        assert!(
            dual > 0 && hidden_pen < 0.012 && min_alloy > 0.05,
            "{label}: dual={dual}, hidden_pen={hidden_pen:.4} m, min_alloy={min_alloy:+.4} m"
        );
    }

    // 3. Oblique moderate/blended ramps (45 deg heading) and steered turns:
    //    true dual contacts without seed hijacking or passive-energy violations.
    for &(label, ang_deg, deg, blend, steer) in &[
        ("45deg 25deg sharp", 45.0_f64, 25.0_f64, 0.0, 0.0),
        ("45deg 30deg sharp", 45.0, 30.0, 0.0, 0.0),
        ("45deg 35deg blend=0.10", 45.0, 35.0, 0.10, 0.0),
        ("0deg 24deg steered turn", 0.0, 24.0, 0.0, 0.4),
    ] {
        let ang = ang_deg.to_radians();
        let (nx, nz) = (ang.sin(), ang.cos());
        let slope = deg.to_radians().tan();
        let mut g = BlendedRamp {
            nx,
            nz,
            slope,
            blend,
            frictionless: true,
            contacts: vec![],
        };
        let mut v = Vehicle::default();
        v.wheels[0].steer = steer * 0.56;
        v.wheels[1].steer = steer * 0.56;
        v.sync_wheels();
        let cur = v.wheels[1].position;
        v.position[0] += -0.60 * nx - cur[0];
        v.position[2] += -0.60 * nz - cur[2];
        v.sync_wheels();
        for _ in 0..120 {
            v.step(
                1. / 240.,
                Controls {
                    steer,
                    ..Default::default()
                },
                &mut g,
            );
        }
        v.velocity = [3.0 * nx, 0., 3.0 * nz];
        for w in &mut v.wheels {
            w.omega = 3.0 * nz / (RADIUS - w.deflection);
        }
        v.sync_wheels();
        let e0 = mechanical_with_tyres(&v);
        let mut dual = 0usize;
        let mut hidden_pen = 0.0_f64;
        for step in 0..100 {
            g.contacts.clear();
            v.step(
                1. / 240.,
                Controls {
                    steer,
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            let gain = mechanical(&v) - e0;
            assert!(gain < 1.0, "{label} step {step}: energy gain={gain:.2} J");
            let w1 = v.wheels[1];
            let cs: Vec<_> = g.contacts.iter().filter(|c| c.wheel == Some(1)).collect();
            if cs.len() >= 2 {
                dual += 1;
            }
            let has_ramp = cs.iter().any(|c| c.normal[1] < 0.96);
            if !has_ramp {
                let a = rotate(w1.orientation, X);
                let n_plane = unit_or([-slope * nx, 1., -slope * nz], Y);
                let h_sup = -dot(support_vec(a, n_plane, RUBBER), n_plane);
                // Distance from wheel envelope to the ramp plane beyond the blend.
                let s_hub = nx * w1.position[0] + nz * w1.position[2];
                let d_plane = dot(w1.position, n_plane) + 0.5 * blend * slope * n_plane[1] - h_sup;
                let s_touch = s_hub - (nx * n_plane[0] + nz * n_plane[2]) * RADIUS;
                if d_plane < 0. && s_touch > blend {
                    hidden_pen = hidden_pen.max(-d_plane);
                }
            }
        }
        assert!(
            dual > 0 && hidden_pen < 0.008,
            "{label}: dual={dual}, hidden_pen={hidden_pen:.4} m"
        );
    }

    // 4. Nearly planar surfaces (shallow 3..8 deg creases, lateral 5 deg crease,
    //    and smooth R=2m..100m bowls) must NOT duplicate tyre stiffness.
    for &(label, nx, nz, deg) in &[
        ("3deg frontal crease", 0.0_f64, 1.0_f64, 3.0_f64),
        ("5deg frontal crease", 0.0, 1.0, 5.0),
        ("8deg frontal crease", 0.0, 1.0, 8.0),
        ("5deg lateral crease", 1.0, 0.0, 5.0),
    ] {
        let mut g = BlendedRamp {
            nx,
            nz,
            slope: deg.to_radians().tan(),
            blend: 0.,
            frictionless: false,
            contacts: vec![],
        };
        let mut v = Vehicle::default();
        v.sync_wheels();
        let cur = v.wheels[1].position;
        v.position[0] += -0.25 * nx - cur[0];
        v.position[2] += -0.25 * nz - cur[2];
        v.sync_wheels();
        for _ in 0..120 {
            v.step(1. / 240., Controls::default(), &mut g);
        }
        v.velocity = [1.5 * nx, 0., 1.5 * nz];
        for w in &mut v.wheels {
            w.omega = 1.5 * nz / (RADIUS - w.deflection);
        }
        v.sync_wheels();
        let mut dual = 0usize;
        for _ in 0..100 {
            g.contacts.clear();
            v.step(
                1. / 240.,
                Controls {
                    four_wheel_drive: false,
                    ..Default::default()
                },
                &mut g,
            );
            if g.contacts.iter().filter(|c| c.wheel == Some(1)).count() >= 2 {
                dual += 1;
            }
        }
        assert_eq!(
            dual, 0,
            "{label}: duplicated stiffness on nearly planar crease (dual={dual})"
        );
    }
    for &(radius, lateral) in &[
        (2.0_f64, false),
        (5.0, false),
        (10.0, false),
        (50.0, false),
        (100.0, false),
        (5.0, true),
        (50.0, true),
    ] {
        let mut bowl = ConcaveObstacle {
            radius,
            height: 0.,
            lateral,
            ..Default::default()
        };
        let z0 = if radius < 10. { 0. } else { -1.0 };
        let mut vb = Vehicle::spawn(0., z0, 0., &bowl);
        // On its wheels, though the narrowest one then reaches into its body.
        let deepest = vb.wheels.iter().map(|w| {
            let [x, y, z] = w.position;
            y - RADIUS - bowl.sample(x, z).height
        });
        let off = deepest.fold(f64::INFINITY, f64::min);
        vb.translate([0., -off, 0.]);
        for _ in 0..120 {
            bowl.contacts.clear();
            vb.step(1. / 240., Controls::default(), &mut bowl);
        }
        let mut grounded = 0usize;
        for i in 0..4 {
            let cnt = bowl.contacts.iter().filter(|c| c.wheel == Some(i)).count();
            assert!(
                cnt <= 1,
                "smooth R={radius}m lateral={lateral} concave bowl wheel {i} contact count={cnt}"
            );
            if radius >= 10. {
                assert_eq!(
                    cnt, 1,
                    "smooth R={radius}m lateral={lateral} concave bowl wheel {i} contact count={cnt}"
                );
            }
            grounded += cnt;
        }
        assert!(
            grounded >= 2,
            "smooth R={radius}m lateral={lateral} grounded={grounded}"
        );
    }
}

#[test]
fn compressed_edge_witness_stays_on_the_load_bearing_material() {
    struct Bank {
        axis: Vec3,
        grade: f64,
        material: u32,
        contacts: Vec<Contact>,
    }
    impl Ground for Bank {
        fn sample(&self, x: f64, z: f64) -> Surface {
            let high = dot(self.axis, [x, 0., z]) >= 0.;
            Surface {
                height: self.grade * z + if high { 0.25 } else { 0. },
                normal: unit_or([0., 1., -self.grade], Y),
                material: if high { self.material } else { 0 },
                soil_depth: if high { 0.48 } else { 0. },
                ..Surface::default()
            }
        }
        fn strength(&self, x: f64, z: f64, p: f64, _: f64) -> Option<Strength> {
            (self.sample(x, z).material != 0).then_some(Strength {
                shear_pa: 0.25 * p,
                shear_length: 0.03,
                sinkage: 0.08,
                rolling: 0.14,
            })
        }
        fn apply(&mut self, c: Contact) {
            if c.wheel == Some(1) && c.normal[1] < 0.95 {
                self.contacts.push(c);
            }
        }
    }
    impl Road for Bank {}
    for (degrees, speed) in [(45_f64, 4.), (60., 3.5), (60., 5.)] {
        let (x, z) = degrees.to_radians().sin_cos();
        for (material, grade) in [(2, 0.), (4, 0.), (2, 0.0175), (4, 0.0175)] {
            let mut g = Bank {
                axis: [x, 0., z],
                material,
                grade,
                contacts: Vec::new(),
            };
            let mut v = Vehicle {
                ..Vehicle::default()
            };
            v.position = [
                -0.60 * x - HALF_TRACK,
                STATIC_TRAVEL + RADIUS - 0.019 - 0.60 * z * grade,
                -0.60 * z - HALF_WHEELBASE,
            ];
            for _ in 0..120 {
                v.step(1. / 240., Controls::default(), &mut g);
            }
            v.velocity = [speed * x, speed * grade * z, speed * z];
            for _ in 0..100 {
                v.step(
                    1. / 240.,
                    Controls {
                        four_wheel_drive: false,
                        ..Default::default()
                    },
                    &mut g,
                );
                for p in v.wheels[1]
                    .patches
                    .iter()
                    .filter(|p| p.load > 0. && p.normal[1] < 0.95)
                {
                    assert_eq!(
                        g.sample(p.point[0], p.point[2]).material,
                        material,
                        "{degrees}° at {speed} grade {grade}, {p:?}"
                    );
                }
            }
            assert!(!g.contacts.is_empty());
            for c in g.contacts {
                assert!(c.target_sinkage.is_some(), "lost the bed at {:?}", c.point);
            }
        }
    }
}
