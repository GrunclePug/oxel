use oxel_hydro::{Column, Immersion, Reaction, Spray, WaterDomain, WheelMemory, immerse};
use std::f64::consts::PI;

const N: usize = 24;
const DX: f64 = 0.095;
struct Pool {
    cells: Vec<Column>,
    drops: Vec<Spray>,
    capacity: usize,
}
impl Pool {
    fn new(h: f64) -> Self {
        let mut c = Column::default();
        c.water.depth = h;
        Self {
            cells: vec![c; N * N],
            drops: vec![],
            capacity: 0,
        }
    }
    fn budget(&self) -> [f64; 19] {
        let mut b = [0.; 19];
        for c in &self.cells {
            let v = c.water.depth * DX * DX;
            b[0] += v;
            b[1] += v * 1000. * c.water.vx;
            b[2] += v * 1000. * c.water.vz;
            for (i, s) in c.water.cargo.iter().enumerate() {
                b[3 + i] += s * DX * DX;
            }
        }
        for p in &self.drops {
            b[0] += p.volume;
            b[1] += p.volume * 1000. * p.velocity[0];
            b[2] += p.volume * 1000. * p.velocity[2];
            for (i, s) in p.cargo.iter().enumerate() {
                b[3 + i] += s;
            }
        }
        b
    }
    fn check(&mut self, q: Immersion, m: &mut WheelMemory) -> Reaction {
        let old = self.budget();
        let r = immerse(q, m, self);
        let new = self.budget();
        let mut residual = [0.; 19];
        residual[1] = r.impulse[0];
        residual[2] = r.impulse[2];
        for i in 0..19 {
            if i != 3 {
                assert!(
                    (new[i] - old[i] + residual[i]).abs() < 2e-10,
                    "lane {i} impulse {r:?}"
                );
            }
        }
        r
    }
}
impl WaterDomain for Pool {
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
        let id = |p: f64| {
            let f = (p / DX + N as f64 * 0.5).floor();
            (0. ..N as f64).contains(&f).then_some(f as usize)
        };
        let (i, j) = (id(x)?, id(z)?);
        Some((&mut self.cells[j * N + i], DX * DX))
    }
    fn eject(&mut self, p: Spray) -> bool {
        if self.drops.len() == self.capacity {
            false
        } else {
            self.drops.push(p);
            true
        }
    }
}
fn fixture() -> Immersion {
    Immersion {
        wheel: Some(0),
        position: [0., 0.52, 0.],
        axle: [1., 0., 0.],
        forward: [0., 0., 1.],
        up: [0., 1., 0.],
        radius: 0.44,
        width: 0.34,
        dt: 1. / 240.,
        lug_height: 0.025,
        void_fraction: 0.6,
        ..Default::default()
    }
}
#[test]
fn a_submerged_tyre_still_occupies_a_column_it_emptied() {
    let mut pool = Pool::new(0.2);
    let mut memory = WheelMemory::default();
    let mut wheel = fixture();
    wheel.position[1] = wheel.radius;
    let was = pool.check(wheel, &mut memory);
    let centre = (N + 1) * (N / 2);
    let held = pool.cells[centre].displacement;
    assert!(held > 0.);
    for c in &mut pool.cells {
        c.begin_contact();
    }
    pool.cells[centre].water.depth = 0.;
    let now = pool.check(wheel, &mut memory);
    assert!((pool.cells[centre].displacement - held).abs() < 1e-12);
    assert!((now.displaced_m3 - was.displaced_m3).abs() < 1e-12);
    assert_eq!(pool.cells[centre].water.depth, 0.);

    // Once the surrounding water recedes there is no support.
    for c in &mut pool.cells {
        c.begin_contact();
        c.water.depth = 0.;
    }
    assert_eq!(pool.check(wheel, &mut memory).displaced_m3, 0.);
}

#[test]
fn full_and_half_archimedes_at_all_roll_angles() {
    let mut q = fixture();
    for i in 0..=90 {
        let (s, c) = (i as f64 * PI / 180.).sin_cos();
        q.axle = [c, s, 0.];
        q.up = [-s, c, 0.];
        for fraction in [0.5, 1.] {
            let mut p = Pool::new(if fraction == 1. { 1.2 } else { q.position[1] });
            let r = p.check(q, &mut WheelMemory::default());
            let vol = PI * q.radius * q.radius * q.width * fraction;
            assert!(
                (r.displaced_m3 - vol).abs() < 1e-11,
                "{i} {fraction} {vol} {r:?}"
            );
            assert!((r.impulse[1] - vol * 9810. * q.dt).abs() < 1e-9);
            assert_eq!(r.impulse[2], 0.);
        }
    }
}
#[test]
fn locked_hull_signed_spin_dry_and_immersed() {
    let mut q = fixture();
    let mut m = WheelMemory::default();
    for sign in [-1., 1.] {
        q.omega = sign * 18.;
        let dry = Pool::new(0.05).check(q, &mut m);
        assert_eq!(dry, Reaction::default());
        let shallow = Pool::new(0.23).check(q, &mut m);
        assert!(shallow.moment[0] * sign < 0. && shallow.impulse[2] * sign > 0.);
        let full = Pool::new(1.).check(q, &mut m);
        assert!(full.moment[0] * sign < 0. && full.impulse[2].abs() < 1e-10);
    }
    q.wheel = None;
    q.omega = 0.;
    q.velocity = [0., 0., 3.];
    let hull = Pool::new(0.28).check(q, &mut m);
    assert!(hull.impulse[2] < 0. && hull.tread_ns == 0. && hull.entry_ns > 0.);
    // Whoever leaves the water takes none of its momentum along.
    assert!(m.momentum_ns[1] != 0.);
    Pool::new(0.05).check(q, &mut m);
    assert_eq!(m, WheelMemory::default());
}
#[test]
fn signed_turn_entry_pays_momentum_and_does_not_propulse_on_exit() {
    for hz in [60, 240, 960] {
        let mut q = fixture();
        q.dt = 1. / hz as f64;
        let mut m = WheelMemory::default();
        let mut total = 0.;
        for i in 0..2 * hz {
            let (s, c) = (PI * 0.5 * (i as f64 / hz as f64 - 1.).max(0.)).sin_cos();
            q.velocity = [s * 3., 0., c * 3.];
            q.forward = [s, 0., c];
            q.axle = [c, 0., -s];
            let mut pool = Pool::new(0.38);
            let r = pool.check(q, &mut m);
            if i >= hz {
                total += r.entry_ns;
            }
            assert!(s * r.impulse[0] + c * r.impulse[2] <= 0.);
        }
        assert!(
            total > 0.9 * m.momentum_ns[0],
            "rotating the entrained momentum was free"
        );
        for h in (0..38).rev() {
            let r = Pool::new(h as f64 * 0.01).check(q, &mut m);
            assert!(r.impulse[0] <= 0.);
        }
        assert_eq!(m, WheelMemory::default());
    }
}
#[test]
fn real_lug_water_leaves_the_grid_only_when_accepted() {
    for sign in [-1., 1.] {
        let mut q = fixture();
        q.omega = 18. * sign;
        for capacity in 0..=24 {
            let mut pool = Pool::new(0.26);
            pool.capacity = capacity;
            for c in &mut pool.cells {
                c.suspend(3, 0.0002);
            }
            let r = pool.check(q, &mut WheelMemory::default());
            assert_eq!(r.spray_m3 > 0., capacity > 0);
            assert!(pool.drops.len() <= capacity);
            for d in pool.drops {
                assert!(d.cargo[15] > 0. && d.velocity[1] > 0. && d.position[2] * sign < 0.);
            }
        }
    }
}

#[test]
fn vertical_axle_enters_continuously_through_its_width() {
    let mut q = fixture();
    q.axle = [0., 1., 0.];
    q.up = [-1., 0., 0.];
    for i in 1..100 {
        let f = i as f64 * 0.01;
        let mut pool = Pool::new(q.position[1] + q.width * (f - 0.5));
        let x = pool.check(q, &mut WheelMemory::default());
        assert!(
            (x.displaced_m3 - f * PI * q.radius * q.radius * q.width).abs() < 1e-11,
            "fraction {f} volume {}",
            x.displaced_m3
        );
    }
}
#[test]
fn body_pressure_cannot_propulse_a_pitched_or_rolling_hub() {
    for (omega, velocity) in [
        ([5., 0., 0.], [0., 0., 0.5]),
        ([0., 0., -5.], [0.5, 0., 0.]),
    ] {
        let mut q = fixture();
        q.wheel = None;
        q.angular_velocity = omega;
        q.velocity = velocity;
        let head = q.position[1];
        let r = Pool::new(head).check(q, &mut WheelMemory::default());
        let work = (0..3)
            .map(|i| omega[i] * r.moment[i] + velocity[i] * r.impulse[i])
            .sum::<f64>();
        assert!(work <= 1e-11, "work {work}");
    }
}
#[test]
fn axial_top_exit_releases_equal_signed_grooves() {
    for sign in [-1., 1.] {
        let mut q = fixture();
        q.omega = sign * 12.;
        let mut pool = Pool::new(q.position[1]);
        pool.capacity = 8;
        let x = pool.check(q, &mut WheelMemory::default());
        assert!(x.spray_m3 > 0., "signed rotation {sign}");
    }
}
#[test]
fn deposited_solid_volume_is_not_liquid_mass() {
    let mut pool = Pool::new(0.4);
    let r = pool.check(fixture(), &mut WheelMemory::default());
    let v = pool
        .cells
        .iter()
        .map(|c| c.displacement * DX * DX)
        .sum::<f64>();
    assert!((v - r.displaced_m3).abs() < 1e-12);
    for c in &mut pool.cells {
        c.begin_contact();
        assert_eq!(c.head(), c.water.bed + c.water.depth);
    }
}

#[test]
fn rolled_bank_and_vertical_skin_use_the_actual_wetted_extent() {
    let mut q = fixture();
    let (s, c) = std::f64::consts::FRAC_PI_4.sin_cos();
    q.axle = [c, s, 0.];
    q.up = [-s, c, 0.];
    for high in [false, true] {
        let mut p = Pool::new(0.);
        for (i, col) in p.cells.iter_mut().enumerate() {
            if (((i % N) as f64 + 0.5 - N as f64 * 0.5) * DX > 0.14) == high {
                col.water.depth = 0.4;
            }
        }
        let r = p.check(q, &mut WheelMemory::default());
        assert!(r.displaced_m3 > 0.);
        assert!(
            p.cells
                .iter()
                .all(|c| c.water.depth > 0. || c.displacement == 0.)
        );
    }
    q.axle = [0., 1., 0.];
    q.up = [-1., 0., 0.];
    q.omega = 18.;
    let tread = |h: f64| Pool::new(h).check(q, &mut WheelMemory::default()).tread_ns;
    let ratio = tread(0.3501) / tread(0.435);
    assert!((ratio - 0.0001 / 0.085).abs() < 1e-7, "ratio {ratio}");
    q.wheel = None;
    q.omega = 0.;
    q.velocity = [0., -2., 0.];
    let mut p = Pool::new(0.001);
    for c in &mut p.cells {
        c.water.bed = 0.52;
    }
    let r = p.check(q, &mut WheelMemory::default());
    assert!((r.buoyancy_ns - r.impulse[1]).abs() < 1e-12);
}
#[test]
fn each_wet_stripe_has_one_exit_across_slopes_and_subcells() {
    let mut q = fixture();
    q.omega = 18.;
    for (head, slope) in [(0.22, -0.05), (0.24, 0.05)] {
        for i in 0..40 {
            let mut p = Pool::new(head);
            for (k, c) in p.cells.iter_mut().enumerate() {
                c.water.depth += slope * ((k / N) as f64 - N as f64 * 0.5 + 0.5) * DX;
            }
            p.capacity = 24;
            q.position[2] = DX * i as f64 / 40.;
            p.check(q, &mut WheelMemory::default());
            assert_eq!(p.drops.len(), 24);
            for band in p.drops.as_chunks::<6>().0 {
                assert!(band[0].position[1] < band[2].position[1]);
                assert!(band[2].position[1] < band[4].position[1]);
                assert!(band.iter().all(|d| d.position[0] == band[0].position[0]));
                for pair in band.as_chunks::<2>().0 {
                    assert_eq!(pair[0].position, pair[1].position);
                    assert_eq!(pair[0].velocity, pair[1].velocity);
                    assert_eq!(pair[0].spray_interval, [0.; 2]);
                    let [fine, coarse] = oxel_hydro::tread_spectrum(q.radius * q.omega);
                    assert_eq!(pair[0].diameter, coarse.0);
                    assert_eq!(pair[1].diameter, fine.0);
                    assert!(pair[0].diameter > pair[1].diameter);
                }
            }
        }
    }
}

#[test]
fn four_mechanical_substeps_must_not_count_body_volume_as_new_liquid() {
    let mut p = Pool::new(0.28);
    let mut memory = WheelMemory::default();
    let first = p.check(fixture(), &mut memory);
    for _ in 1..4 {
        for c in &mut p.cells {
            c.begin_contact();
        }
        let next = p.check(fixture(), &mut memory);
        assert!((next.displaced_m3 - first.displaced_m3).abs() < 1e-10);
    }
}

#[test]
fn axial_entry_closes_yaw_moment_about_a_partly_wet_bank() {
    let mut q = fixture();
    q.velocity = [2., 0., 0.];
    q.wheel = None;
    let mut pool = Pool::new(0.);
    for c in &mut pool.cells[N * N / 2..] {
        c.water.depth = 0.28;
    }
    let r = pool.check(q, &mut WheelMemory::default());
    let mut yaw = r.moment[1];
    for (i, c) in pool.cells.iter().enumerate() {
        let dz = ((i / N) as f64 + 0.5 - N as f64 * 0.5) * DX;
        let dx = ((i % N) as f64 + 0.5 - N as f64 * 0.5) * DX;
        yaw += 1000. * DX * DX * c.water.depth * (dz * c.water.vx - dx * c.water.vz);
    }
    assert!(yaw.abs() < 1e-11, "yaw residual {yaw}");
}

#[test]
fn emersion_uses_liquid_and_not_our_previous_swept_solid() {
    for head in [0.52, 0.72, 0.8] {
        for shift in [0., 0.35] {
            for n in [6, 96] {
                let mut q = fixture();
                q.omega = 18.;
                q.dt = 0.1 / n as f64;
                q.position[0] = shift * DX;
                q.position[2] = shift * DX;
                let mut pool = Pool::new(head);
                pool.capacity = n * 24;
                let mut m = WheelMemory::default();
                let mut total = 0.;
                for _ in 0..n {
                    for col in &mut pool.cells {
                        col.begin_contact();
                    }
                    total += immerse(q, &mut m, &mut pool).spray_m3;
                }
                assert!(
                    pool.drops.iter().all(|p| p.position[1] >= head - 1e-6
                        && p.position[1] <= q.position[1] + q.radius
                        && pair_on_rim(q, p)),
                    "head {head} shift {shift} steps {n}"
                );
                let expected = 0.1 * open_groove_rate(q, head);
                assert_eq!(pool.drops.len(), 24 * n);
                assert!(
                    (total / expected - 1.).abs() < 1e-5,
                    "head {head}, shift {shift}, steps {n}, measured {total}, predicted {expected}"
                );
            }
        }
    }
}

#[test]
fn tilted_wheel_in_a_thin_sheet_has_finite_wetted_arc_area() {
    let mut values = Vec::new();
    for degrees in [0_f64, 5., 45., 89., 90.] {
        let mut q = fixture();
        let (s, c) = degrees.to_radians().sin_cos();
        q.axle = [c, s, 0.];
        q.up = [-s, c, 0.];
        q.omega = 18.;
        let mut pool = Pool::new(0.001);
        for c in &mut pool.cells {
            c.water.bed = q.position[1];
        }
        values.push(pool.check(q, &mut WheelMemory::default()).tread_ns);
    }
    assert!(
        values[2] > values[0] && (values[3] / values[4] - 1.).abs() < 0.03,
        "{values:?}"
    );
}

fn yaw_momentum(pool: &Pool, origin: [f64; 3]) -> f64 {
    let axis = |i: usize| (i as f64 - (N as f64 - 1.) * 0.5) * DX;
    let mut sum = 0.;
    for (i, c) in pool.cells.iter().enumerate() {
        let w = &c.water;
        sum += 1000.
            * w.depth
            * DX
            * DX
            * ((axis(i / N) - origin[2]) * w.vx - (axis(i % N) - origin[0]) * w.vz);
    }
    for p in &pool.drops {
        for node in p.flight_nodes() {
            sum += 1000.
                * node.volume
                * ((node.position[2] - origin[2]) * node.velocity[0]
                    - (node.position[0] - origin[0]) * node.velocity[2]);
        }
    }
    sum
}

#[test]
fn bank_and_spray_conserve_the_vertical_angular_momentum() {
    for vertical in [true, false] {
        for cap in [0, 8] {
            let mut q = fixture();
            q.omega = 18.;
            q.position = [0.03, 0.52, 0.03];
            let mut pool = Pool::new(if vertical { 0.6 } else { 0.28 });
            pool.capacity = cap;
            if vertical {
                q.axle = [0., 1., 0.];
                q.up = [-1., 0., 0.];
            }
            for (i, c) in pool.cells.iter_mut().enumerate() {
                if !vertical && i % N < N / 2 {
                    c.water.depth = 0.;
                }
                c.water.vx = 1.5;
            }
            let before = yaw_momentum(&pool, q.position);
            let r = pool.check(q, &mut WheelMemory::default());
            let after = yaw_momentum(&pool, q.position);
            assert!(
                (after - before + r.moment[1]).abs() < 1e-9,
                "vertical {vertical} drops {cap} balance {}",
                after - before + r.moment[1]
            );
        }
    }
}

#[test]
fn launch_recoil_includes_the_spin_couple_of_both_quadrature_nodes() {
    for spin in [-18., 18.] {
        for capacity in [1, 5, 24] {
            let mut q = fixture();
            q.axle = [0.8, 0.6, 0.];
            q.up = [-0.6, 0.8, 0.];
            q.omega = spin;
            let sealed = Pool::new(0.52).check(q, &mut WheelMemory::default());
            let mut pool = Pool::new(0.52);
            pool.capacity = capacity;
            let open = pool.check(q, &mut WheelMemory::default());
            assert_eq!(pool.drops.len(), capacity);
            let mut angular: [f64; 3] = std::array::from_fn(|i| open.moment[i] - sealed.moment[i]);
            let mut work: f64 = (0..3).map(|i| angular[i] * q.axle[i] * spin).sum();
            for s in &pool.drops {
                for drop in s.flight_nodes() {
                    let mass = 1000. * drop.volume;
                    let arm: [f64; 3] = std::array::from_fn(|i| drop.position[i] - q.position[i]);
                    let v = drop.velocity;
                    for (i, next) in angular.iter_mut().enumerate() {
                        let (j, k) = ((i + 1) % 3, (i + 2) % 3);
                        *next += mass * (arm[j] * v[k] - arm[k] * v[j]);
                        work += 0.5 * mass * v[i] * v[i];
                    }
                }
            }
            assert!(angular.into_iter().all(|v| v.abs() < 1e-11), "{angular:?}");
            assert!(work <= 0., "{work}");
        }
    }
}

#[test]
fn a_dry_leading_cap_cannot_drag_against_the_wet_receding_one() {
    let mut pool = Pool::new(0.26);
    for (i, c) in pool.cells.iter_mut().enumerate() {
        if i % N < N / 2 {
            c.water.depth = 0.;
        }
    }
    let mut q = fixture();
    q.wheel = None;
    q.velocity = [-2., 0., 0.];
    let r = pool.check(q, &mut WheelMemory::default());
    assert_eq!(r.drag_ns, 0.);
    let r = pool.check(q, &mut WheelMemory::default());
    assert_eq!(r.entry_ns, 0.);
}

#[test]
fn a_smooth_cylinder_has_no_pressure_torque_about_its_own_axle() {
    for (roll, velocity) in [0_f64, 18., 45., 87.]
        .into_iter()
        .flat_map(|r| [[0., 0., 0.5], [0.5, 0., 0.]].map(|v| (r, v)))
    {
        let mut q = fixture();
        q.wheel = None;
        let (s, c) = roll.to_radians().sin_cos();
        q.axle = [c, s, 0.];
        q.up = [-s, c, 0.];
        q.velocity = velocity;
        for spin in [0., 5.] {
            q.angular_velocity = q.axle.map(|x| x * spin);
            let mut pool = Pool::new(q.position[1]);
            let r = pool.check(q, &mut WheelMemory::default());
            let moment = r.moment[0] * c + r.moment[1] * s;
            assert!(
                moment.abs() < 1e-9,
                "roll {roll} spin {spin} moment {moment}"
            );
            if velocity[2] > 0. || roll == 0. {
                assert!(r.drag_ns > 0. && r.entry_ns > 0.);
            }
        }
    }
}

// A cylinder clear of the bed has no sealed part of the ascending
// arc. Integrate the mean head by quadrature as an independent reference.
fn pair_on_rim(q: Immersion, p: &Spray) -> bool {
    [-1., 1.].iter().all(|s| {
        let y = p.position[1] - q.position[1] + s * p.spray_spread[1];
        let z = p.position[2] - q.position[2] + s * p.spray_spread[2];
        (y.hypot(z) - q.radius).abs() < 1e-12 && z * (q.omega + q.angular_velocity[0]) <= 0.
    })
}

fn open_groove_rate(q: Immersion, head: f64) -> f64 {
    let theta = ((q.position[1] - head) / q.radius).acos();
    let spin = (q.omega + q.angular_velocity[0]).abs();
    let n = 4096;
    let mut hydraulic = 0.;
    let mut accel = 0.;
    for k in 0..n {
        let c = (theta * (k as f64 + 0.5) / n as f64).cos();
        hydraulic += 9.81 * (head - q.position[1] + q.radius * c);
        accel += spin * spin * q.radius + 9.81 * c;
    }
    // Integrate available discharge before the pocket crests. Distance
    // advanced by the open layer is limited to the full groove depth.
    let duration = (PI - theta) / spin;
    let travel = 0.5 * (spin * spin * q.radius + 9.81 * theta.cos()) * duration * duration;
    let fraction = (0..n)
        .map(|i| {
            let s = (i as f64 + 0.5) / n as f64;
            (travel * (1. - s * s) / q.lug_height).min(1.)
        })
        .sum::<f64>()
        / n as f64;
    (hydraulic / accel).min(q.lug_height) * q.width * q.void_fraction * spin * q.radius * fraction
}

#[test]
fn the_birth_interval_spans_outlet_travel_relative_to_the_moving_drop() {
    for sign in [-1., 1.] {
        let mut q = fixture();
        q.omega = 18. * sign;
        q.angular_velocity = [0.4, 0., 0.];
        q.velocity = [0., 0., 3.];
        let mut pool = Pool::new(0.52);
        pool.capacity = 24;
        let r = pool.check(q, &mut WheelMemory::default());
        assert_eq!(pool.drops.len(), 24);
        assert!(
            (r.spray_m3 / q.dt - open_groove_rate(q, 0.52)).abs() < 1e-8,
            "{} {} {:?}",
            r.spray_m3 / q.dt,
            open_groove_rate(q, 0.52),
            pool.drops
                .iter()
                .step_by(6)
                .map(|p| (p.position, p.volume))
                .collect::<Vec<_>>()
        );
        for mut d in pool.drops {
            assert_eq!(d.spray_strip, [q.width / 4., 0., 0.]);
            assert_eq!(d.emission_s, q.dt);
            for dt in [0., 1. / 60., 1. / 30.] {
                d.step(dt);
                for k in 0..3 {
                    let full = (q.velocity[k] - d.velocity[k]) * q.dt;
                    assert!((d.spray_arc[k] - full).abs() < 1e-11);
                }
            }
        }
    }
}

#[test]
fn barrel_resists_at_a_wet_rim_even_when_its_axis_is_dry() {
    let mut pool = Pool::new(0.);
    for (i, c) in pool.cells.iter_mut().enumerate() {
        if (i / N) as f64 * DX + 0.5 * DX > 0.14 + N as f64 * DX * 0.5 {
            c.water.depth = 0.35;
        }
    }
    let q = Immersion {
        velocity: [0., 0., 2.],
        wheel: None,
        ..fixture()
    };
    let r = pool.check(q, &mut WheelMemory::default());
    assert!(
        r.displaced_m3 > 0. && r.drag_ns > 0. && r.entry_ns > 0.,
        "{r:?}"
    );
    assert!((yaw_momentum(&pool, q.position) + r.moment[1]).abs() < 1e-11);
}

#[test]
fn spinning_axis_in_an_uneven_pool_cannot_extract_rest_energy() {
    for sign in [-1., 1.] {
        let mut p = Pool::new(0.52);
        for (i, c) in p.cells.iter_mut().enumerate() {
            if (i % N < N / 2) == (sign > 0.) {
                c.water.depth = 1e-6;
            }
        }
        let q = Immersion {
            wheel: None,
            velocity: [0., 0., 0.1],
            angular_velocity: [0., 10. * sign, 0.],
            axle: [0., 1., 0.],
            up: [-1., 0., 0.],
            ..fixture()
        };
        let r = p.check(q, &mut WheelMemory::default());
        let ke = p
            .cells
            .iter()
            .map(|c| {
                500. * DX * DX * c.water.depth * (c.water.vx * c.water.vx + c.water.vz * c.water.vz)
            })
            .sum::<f64>();
        let work = 0.1 * r.impulse[2] + q.angular_velocity[1] * r.moment[1];
        assert!(work + ke < 1e-13, "work={work} kinetic={ke} {r:?}");
    }
}

#[test]
fn moving_spray_cannot_draw_energy_from_grid_quantization() {
    let mut q = fixture();
    q.position = [0., 0.52, 0.02];
    q.velocity = [-5., 0., 0.];
    q.angular_velocity = [0.6, 0.8, 0.];
    let mut p = Pool::new(0.14);
    p.capacity = 100;
    for c in &mut p.cells {
        c.water.vx = -5.;
    }
    let energy = |p: &Pool| {
        p.cells
            .iter()
            .map(|c| {
                500. * DX * DX * c.water.depth * (c.water.vx * c.water.vx + c.water.vz * c.water.vz)
            })
            .sum::<f64>()
            + p.drops
                .iter()
                .map(|s| {
                    500. * s.volume
                        * s.velocity
                            .iter()
                            .chain(&s.spray_velocity_spread)
                            .map(|x| x * x)
                            .sum::<f64>()
                })
                .sum::<f64>()
    };
    let before = energy(&p);
    let yaw = yaw_momentum(&p, q.position);
    let r = p.check(q, &mut WheelMemory::default());
    let work = (0..3)
        .map(|i| q.velocity[i] * r.impulse[i] + q.angular_velocity[i] * r.moment[i])
        .sum::<f64>();
    assert!(
        energy(&p) - before + work < 1e-10,
        "energy {}",
        energy(&p) - before + work
    );
    assert!((yaw_momentum(&p, q.position) - yaw + r.moment[1]).abs() < 1e-9);
    assert!(r.spray_m3 > 0.);
}

#[test]
fn groove_picks_up_a_film_when_the_tyre_bottom_is_just_inside_the_bed() {
    let mut q = fixture();
    q.omega = 18.;
    for slope in [0., 0.02] {
        for shift in [0., 0.35, 0.60] {
            for sink in [0., 0.0001] {
                q.position = [0., q.radius + slope * shift * DX - sink, shift * DX];
                let mut p = Pool::new(0.012);
                p.capacity = 24;
                for (i, c) in p.cells.iter_mut().enumerate() {
                    c.water.bed = slope * ((i / N) as f64 + 0.5 - N as f64 * 0.5) * DX;
                }
                let r = p.check(q, &mut WheelMemory::default());
                let max = 0.012 * q.omega * q.radius * q.width * q.dt;
                assert!(
                    r.spray_m3 > 0. && r.spray_m3 < max && p.drops.len() == 24,
                    "{slope} {shift} {sink}: {r:?}"
                );
            }
        }
    }
}

#[test]
fn shallow_groove_flux_converges_in_time() {
    let run = |n: usize| {
        let mut q = fixture();
        q.position = [0., q.radius, -0.3];
        q.velocity = [0., 0., 4.];
        q.omega = 18.;
        q.dt = 0.1 / n as f64;
        let mut p = Pool::new(0.01);
        p.capacity = 24 * n;
        let mut total = 0.;
        let mut memory = WheelMemory::default();
        for _ in 0..n {
            for c in &mut p.cells {
                c.begin_contact();
            }
            total += p.check(q, &mut memory).spray_m3;
            q.position[2] += q.dt * q.velocity[2];
        }
        total
    };
    let reference = run(96);
    let a = run(6);
    let b = run(24);
    assert!(
        (a / reference - 1.).abs() < 0.1 && (b / reference - 1.).abs() < 0.04,
        "{a} {b} {reference}"
    );
}

#[test]
fn uphill_and_downhill_film_follow_the_local_bed() {
    for slope in [-0.02, 0.02] {
        for i in 0..12 {
            let z = i as f64 / 12. * DX;
            let mut pool = Pool::new(0.01);
            for (k, c) in pool.cells.iter_mut().enumerate() {
                c.water.bed = slope * ((k / N) as f64 + 0.5 - N as f64 * 0.5) * DX;
            }
            pool.capacity = 32;
            let q = Immersion {
                position: [0., 0.44 + slope * z, z],
                velocity: [0., 0., 4.],
                omega: 18.,
                ..fixture()
            };
            let r = pool.check(q, &mut WheelMemory::default());
            assert!(
                r.displaced_m3 > 0.0003
                    && r.displaced_m3 < 0.0006
                    && r.spray_m3 > 0.
                    && r.drag_ns > 0.,
                "{slope}: {r:?}"
            );
            for p in pool.drops {
                assert!(p.position[1] >= slope * p.position[2] + 0.01 - 0.0011);
                assert!(pair_on_rim(q, &p));
            }
        }
    }
}

#[test]
fn near_boundary_probes_preserve_the_cell_and_its_neighbour() {
    for z in [
        0.08,
        -0.855,
        -0.8550000000000001,
        0.2925,
        0.0175,
        -0.0175,
        0.11,
        -0.11,
    ] {
        for k in 0..25 {
            let mut p = Pool::new(0.29);
            p.capacity = 12;
            let q = Immersion {
                position: [(k as f64 - 12.) * DX * 0.5, 0.52, z],
                velocity: [0., 0., 3.],
                omega: 18.,
                ..fixture()
            };
            let r = p.check(q, &mut WheelMemory::default());
            assert!((yaw_momentum(&p, q.position) + r.moment[1]).abs() < 1e-10);
        }
    }
}

#[test]
fn strip_straddling_a_decimal_edge_has_one_owner() {
    for i in -4..=4 {
        let x = f64::from_bits(((2. * DX).to_bits() as i64 + i) as u64) + 0.0425;
        let mut p = Pool::new(0.28);
        p.capacity = 32;
        for (k, c) in p.cells.iter_mut().enumerate() {
            c.water.vx = 1.5 + 0.2 * (k % N) as f64;
            c.water.vz = -1. + 0.2 * (k / N) as f64;
        }
        let q = Immersion {
            position: [x, 0.52, x],
            velocity: [0.7, 0., 2.3],
            omega: 18.,
            ..fixture()
        };
        let before = yaw_momentum(&p, q.position);
        let r = p.check(q, &mut WheelMemory::default());
        assert!((yaw_momentum(&p, q.position) - before + r.moment[1]).abs() < 1e-9);
    }
}

#[test]
fn a_cropped_chart_with_only_the_rim_wet_still_couples() {
    struct Registered(Pool);
    impl WaterDomain for Registered {
        fn water_lattice(&self) -> Option<[f64; 3]> {
            Some([0.5 * DX, 0.5 * DX, DX])
        }
        fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)> {
            self.0.water_cell(x, z)
        }
    }
    let mut p = Pool::new(0.35);
    let q = Immersion {
        position: [0., 0.52, N as f64 * 0.5 * DX + 0.06],
        velocity: [0., 0., -2.],
        ..fixture()
    };
    let r = p.check(q, &mut WheelMemory::default());
    let reference = immerse(
        q,
        &mut WheelMemory::default(),
        &mut Registered(Pool::new(0.35)),
    );
    assert!(reference.displaced_m3 > 0. && reference.drag_ns > 0.);
    assert!((r.displaced_m3 - reference.displaced_m3).abs() < 1e-12);
    assert!((r.drag_ns - reference.drag_ns).abs() < 1e-12);
}

#[test]
fn a_coarse_or_clamped_receiver_is_debited_exactly_once() {
    struct Shared {
        cell: Column,
        area: f64,
    }
    impl WaterDomain for Shared {
        fn water_lattice(&self) -> Option<[f64; 3]> {
            Some([DX * 0.5, DX * 0.5, DX])
        }
        fn water_cell(&mut self, _: f64, _: f64) -> Option<(&mut Column, f64)> {
            Some((&mut self.cell, self.area))
        }
    }
    for area in [DX * DX, 4. * DX * DX] {
        let mut p = Shared {
            cell: Column::default(),
            area,
        };
        p.cell.water.depth = 0.28;
        let q = Immersion {
            velocity: [0.7, 0., 2.3],
            ..fixture()
        };
        let r = immerse(q, &mut WheelMemory::default(), &mut p);
        assert!(r.displaced_m3 > 0.);
        assert!((p.cell.displacement * area - r.displaced_m3).abs() < 1e-12);
        let mass = 1000. * area * p.cell.water.depth;
        assert!((p.cell.water.vx * mass + r.impulse[0]).abs() < 1e-10);
        assert!((p.cell.water.vz * mass + r.impulse[2]).abs() < 1e-10);
    }
}

#[test]
fn freely_spinning_in_the_ford_does_not_lift_full_grooves_at_rim_speed() {
    let mut q = fixture();
    q.omega = 24. / q.radius;
    let mut p = Pool::new(q.position[1]);
    p.capacity = 24;
    let r = p.check(q, &mut WheelMemory::default());
    let full = q.width * 24. * q.dt * q.void_fraction * q.lug_height;
    assert!(
        r.spray_m3 > 0. && r.spray_m3 < 0.25 * full,
        "{}",
        r.spray_m3 / full
    );
    let mut mean = 0.;
    let mut second = 0.;
    for d in p.drops {
        let w = d.volume / r.spray_m3;
        mean += w * d.velocity[1];
        second += w * (d.velocity[1].powi(2) + d.spray_velocity_spread[1].powi(2));
        assert!(pair_on_rim(q, &d));
    }
    // Independent integration in physical time and layer coordinates
    // with a constant outward acceleration at emergence. Calculate the
    // mean velocity of each exiting sheet before taking the second moment.
    let n = 2048;
    let mut mass = 0.;
    let mut one = 0.;
    let mut two = 0.;
    for i in 0..n {
        let phi = 0.5 * PI * (i as f64 + 0.5) / n as f64;
        let mut rate = 0.;
        let mut momentum = 0.;
        for j in 0..n {
            let s = (j as f64 + 0.5) / n as f64;
            let distance = 0.5 * q.radius * phi * phi * (1. - s * s);
            if distance < q.lug_height {
                let w = phi * (1. - s * s);
                rate += w;
                momentum += w * s * s;
            }
        }
        if rate > 0. {
            let v = 24. * phi.cos() * momentum / rate;
            mass += rate;
            one += rate * v;
            two += rate * v * v;
        }
    }
    assert!(
        (mean * mass / one - 1.).abs() < 0.015,
        "{mean} vs {}",
        one / mass
    );
    assert!(
        (second * mass / two - 1.).abs() < 0.03,
        "{second} vs {}",
        two / mass
    );
}

#[test]
fn a_rising_groove_releases_the_flux_mean_over_a_finite_arc() {
    let mut q = fixture();
    q.omega = 24. / q.radius;
    let mut p = Pool::new(q.position[1]);
    p.capacity = 24;
    let r = p.check(q, &mut WheelMemory::default());
    let mut early = 0.;
    for d in &p.drops {
        let dy = d.position[1] - q.position[1];
        let dz = d.position[2] - q.position[2];
        assert!(
            dy > 0. && dz < 0.,
            "release must follow the actual rising rim {dy} {dz}"
        );
        let speed = d.velocity[1].hypot(d.velocity[2]);
        assert!(speed < 24.);
        if speed < 5. {
            early += d.volume;
            // Flux weighting of s² by (1-s²) over the full open mouth
            // gives (1/3-1/5)/(1-1/3)=1/5 before the fastest layer exits.
            assert!((speed / 24. - 0.2).abs() < 0.002);
        }
    }
    assert!((0.66..0.70).contains(&(early / r.spray_m3)));
}

#[test]
fn a_small_upstream_bed_perturbation_cannot_flood_a_local_bank() {
    let mut values = vec![];
    for bump in [0., -1e-12, 1e-12] {
        let mut pool = Pool::new(0.20);
        for (k, c) in pool.cells.iter_mut().enumerate() {
            let z = ((k / N) as f64 + 0.5 - N as f64 * 0.5) * DX;
            if z > 0.48 {
                c.water.bed = bump;
                c.water.depth = 0.21;
            }
            if z.abs() < 0.4 {
                c.water.bed = 0.15;
                c.water.depth = 0.06;
            }
        }
        let q = Immersion {
            velocity: [0., 0., 2.],
            ..fixture()
        };
        let r = pool.check(q, &mut WheelMemory::default());
        values.push(r.displaced_m3);
    }
    assert!(
        values.iter().all(|x| (x - values[0]).abs() < 1e-10),
        "{values:?}"
    );
}

#[test]
fn a_resolved_wave_replaces_part_of_the_measured_pressure_drag() {
    // A bow wave and its trough inside the pressure gauges. The same
    // cylinder in the same incoming flow should see the measured total
    // resistance, including what the hydraulic solver already supplies.
    let mut q = fixture();
    q.wheel = None;
    q.velocity[2] = 2.5;
    let mut tank = Pool::new(0.5);
    let mut wave = Pool::new(0.5);
    for (i, c) in wave.cells.iter_mut().enumerate() {
        let z = DX * ((i / N) as f64 + 0.5 - N as f64 * 0.5);
        if z.abs() < 0.45 {
            c.water.depth += 0.05 * z;
        }
    }
    let a = tank.check(q, &mut WheelMemory::default());
    let b = wave.check(q, &mut WheelMemory::default());
    let mut force = 0.;
    for i in 0..wave.cells.len() - N {
        let pair = [i, i + N].map(|k| {
            let c = &wave.cells[k];
            [c.water.bed, c.water.depth, c.water.vz, c.displacement]
        });
        force += oxel_hydro::occupied_face(pair[0], pair[1]).1;
    }
    let j = force * 1000. * DX * q.dt;
    assert!(j < -0.001);
    assert!(b.drag_ns < a.drag_ns);
    assert!(
        (a.impulse[2] - b.impulse[2] - j).abs() < 1e-9,
        "{a:?} {b:?} {j}"
    );
}

#[test]
fn a_rolling_tyre_keeps_accelerating_after_crossing_a_thin_waterline() {
    for (speed, h) in [(10., 0.002), (5., 0.005)] {
        let run = |u: f64| {
            let mut p = Pool::new(h);
            let mut q = fixture();
            q.position[1] = q.radius;
            q.omega = speed / q.radius;
            q.velocity[2] = u;
            p.capacity = 24;
            p.check(q, &mut WheelMemory::default()).spray_m3
        };
        // Once a rolling tyre leaves the nadir its relative speed
        // increases. Here 0.36 U² > gR, so no water that reaches the
        // outlet before the crest runs short of work even at f=0.2.
        let free = run(0.);
        let rolling = run(speed);
        assert!(
            free > 0. && (rolling / free - 1.).abs() < 0.005,
            "{speed} m/s, rolling {rolling} vs free {free}"
        );
    }
}

#[test]
fn shallow_grooves_resolve_the_long_tail_of_angular_outflow() {
    let mut q = fixture();
    q.lug_height = 0.004;
    q.omega = 24. / q.radius;
    let mut p = Pool::new(q.position[1]);
    p.capacity = 24;
    let total = p.check(q, &mut WheelMemory::default()).spray_m3;
    let actual = p
        .drops
        .iter()
        .map(|d| d.volume * (d.velocity[2].powi(2) + d.spray_velocity_spread[2].powi(2)))
        .sum::<f64>()
        / total;
    // Integrate successive angular slices of a 4 mm groove,
    // measuring the mean velocity of each emerging sheet.
    let mut mass = 0.;
    let mut v2 = 0.;
    let n = 4096;
    for j in 0..n {
        let phi = 0.5 * PI * (j as f64 + 0.5) / n as f64;
        let mut rate = 0.;
        let mut pv = 0.;
        for i in 0..n {
            let u = (i as f64 + 0.5) / n as f64;
            if 0.5 * q.radius * phi * phi * (1. - u * u) < q.lug_height {
                let w = phi * (1. - u * u);
                pv += w * u * u;
                rate += w;
            }
        }
        if rate > 0. {
            mass += rate;
            v2 += rate * (24. * phi.sin() * pv / rate).powi(2);
        }
    }
    assert!(
        (actual * mass / v2 - 1.).abs() < 0.04,
        "{actual} vs {}",
        v2 / mass
    );
}

#[test]
fn cancellation_of_axle_spin_does_not_emit_nonfinite_tail_packets() {
    let mut q = fixture();
    q.position[1] = q.radius - 0.0005;
    q.omega = 1.;
    q.velocity = [0., 2., 0.];
    for residual in [2e-14, 1e-15, 0., -1e-14] {
        q.angular_velocity = [-1. + residual, 0., 0.];
        let mut p = Pool::new(0.002);
        p.capacity = 64;
        let out = p.check(q, &mut WheelMemory::default());
        assert!(out.moment.iter().all(|v| v.is_finite()));
        assert!(
            p.drops
                .iter()
                .all(|s| s.volume > 0.
                    && s.position.into_iter().chain(s.velocity).all(f64::is_finite))
        );
    }
}

#[test]
fn emergence_cannot_draw_from_a_trough_without_paying_for_the_lift() {
    let mut p = Pool::new(0.3);
    for (i, c) in p.cells.iter_mut().enumerate() {
        let x = (i % N) as f64 + 0.5 - 0.5 * N as f64;
        let z = (i / N) as f64 + 0.5 - 0.5 * N as f64;
        if x.abs() * DX < 0.3 && z.abs() * DX < 0.45 {
            c.water.depth = 0.02;
        }
    }
    let mut q = fixture();
    q.omega = 5.;
    p.capacity = 64;
    // Even perfect capture at the rim has only (5*0.44)²/2 J/kg
    // available. The donor is 0.28 m below the mean free surface.
    let out = p.check(q, &mut WheelMemory::default());
    assert_eq!(out.spray_m3, 0.);
}

#[test]
fn a_shared_donor_is_charged_once_for_the_whole_swept_area() {
    struct Alias(Column, Vec<Spray>);
    const STEP: f64 = 0.025;
    impl WaterDomain for Alias {
        fn water_lattice(&self) -> Option<[f64; 3]> {
            Some([0.5 * STEP, 0.5 * STEP, STEP])
        }
        fn water_cell(&mut self, _: f64, _: f64) -> Option<(&mut Column, f64)> {
            Some((&mut self.0, STEP * STEP))
        }
        fn eject(&mut self, s: Spray) -> bool {
            self.1.push(s);
            true
        }
    }
    let mut p = Alias(Column::default(), vec![]);
    p.0.water.depth = 0.003;
    p.0.water.vx = 1.5;
    p.0.water.vz = -0.8;
    p.0.suspend(2, 0.0001);
    let mut q = fixture();
    q.position = [0.02, 0.44, 0.03];
    q.omega = 120.;
    q.dt = 1. / 60.;
    let initial = p.0;
    let out = immerse(q, &mut WheelMemory::default(), &mut p);
    let a = STEP * STEP;
    let vol = p.1.iter().map(|s| s.volume).sum::<f64>();
    assert!(vol > 0.);
    assert!((vol + a * (p.0.water.depth - initial.water.depth)).abs() < 1e-16);
    let px = p.1.iter().map(|s| s.volume * s.velocity[0]).sum::<f64>()
        + a * (p.0.water.depth * p.0.water.vx - initial.water.depth * initial.water.vx);
    assert!((px * 1000. + out.impulse[0]).abs() < 1e-12);
    for j in 0..16 {
        let v = p.1.iter().map(|s| s.cargo[j]).sum::<f64>();
        assert!((v + a * (p.0.water.cargo[j] - initial.water.cargo[j])).abs() < 1e-16);
    }
}

#[test]
fn translating_up_a_grade_does_not_invert_the_emission_interval() {
    let slope = 0.15;
    let mut q = fixture();
    q.position = [0., q.radius + 0.002, 0.];
    q.omega = 18.;
    q.velocity = [0., 4. * slope, 4.];
    let launch = |t: f64| {
        let mut pool = Pool::new(0.02);
        pool.capacity = 24;
        for (k, c) in pool.cells.iter_mut().enumerate() {
            c.water.bed = slope * ((k / N) as f64 + 0.5 - 0.5 * N as f64) * DX;
        }
        let mut a = q;
        for j in 0..3 {
            a.position[j] += q.velocity[j] * t;
        }
        pool.check(a, &mut WheelMemory::default());
        pool.drops[0]
    };
    let (left, middle, right) = (launch(-0.5 * q.dt), launch(0.), launch(0.5 * q.dt));
    for j in 0..3 {
        let observed = right.position[j] - left.position[j];
        let predicted = middle.spray_arc[j] + q.dt * middle.velocity[j];
        assert!(
            (predicted - observed).abs() < 1e-4,
            "axis {j}, expected {observed}, got {predicted}"
        );
    }
}

#[test]
fn rising_arc_empties_up_to_the_first_work_limit_in_a_thin_rolling_sheet() {
    let mut q = fixture();
    q.position[1] = q.radius;
    for h in [0.005, 0.01] {
        for i in 0..=10 {
            let speed = 2. + i as f64 * 0.025;
            q.velocity[2] = speed;
            q.omega = speed / q.radius;
            let mut p = Pool::new(h);
            p.capacity = 24;
            let out = p.check(q, &mut WheelMemory::default());
            assert!(out.spray_m3 > 0., "h={h} u={speed}");
        }
    }
}

#[test]
fn emission_support_tracks_cross_grade_and_wave_motion() {
    for wave in [false, true] {
        let slope = 0.15;
        let mut q = fixture();
        q.position[1] = q.radius + if wave { 0.182 } else { 0.002 };
        q.dt = 1. / 60.;
        q.velocity = if wave {
            [0., 5.7 * slope, 5.7]
        } else {
            [5.7, 5.7 * slope, 0.]
        };
        q.omega = 18.;
        let spray = |time: f64| {
            let mut p = Pool::new(0.02);
            p.capacity = 24;
            for (i, c) in p.cells.iter_mut().enumerate() {
                let k = if wave { i / N } else { i % N };
                let rise = slope * (k as f64 + 0.5 - 0.5 * N as f64) * DX;
                if wave {
                    c.water.depth = 0.2 + rise;
                } else {
                    c.water.bed = rise;
                }
            }
            let mut req = q;
            req.position = std::array::from_fn(|i| q.position[i] + time * q.velocity[i]);
            p.check(req, &mut WheelMemory::default());
            p.drops[0]
        };
        let head = spray(-0.5 * q.dt);
        let middle = spray(0.);
        let tail = spray(0.5 * q.dt);
        for i in 0..3 {
            let predicted = middle.spray_arc[i] + q.dt * middle.velocity[i];
            let actual = tail.position[i] - head.position[i];
            assert!(
                (predicted - actual).abs() < 1e-4,
                "wave={wave}, {i} {predicted} {actual}"
            );
        }
    }
}

#[test]
fn moving_strip_on_cross_slope_does_not_turn_on_at_an_arbitrary_cell_edge() {
    let mut q = fixture();
    q.omega = 18.;
    q.velocity = [4., 0.6, 0.];
    for dt in [-0.5 * q.dt, 0., 0.5 * q.dt] {
        let x = 0.0325 + q.velocity[0] * dt;
        q.position = [x, q.radius + 0.002 + 0.15 * x, 0.];
        let mut pool = Pool::new(0.02);
        pool.capacity = 24;
        for (i, c) in pool.cells.iter_mut().enumerate() {
            c.water.bed = 0.15 * ((i % N) as f64 + 0.5 - N as f64 * 0.5) * DX;
        }
        pool.check(q, &mut WheelMemory::default());
        // Local film 20 mm. At -127.5 mm across, 19.125 mm of rise plus
        // the 2 mm tread clearance puts this strip above the sheet.
        let first = pool.drops[0].position[0] - x;
        assert!((first + 0.0425).abs() < 1e-9, "x={x}, first={first}");
    }
}

#[test]
fn birth_motion_uses_consistent_waterline_through_successive_entries() {
    let mut q = fixture();
    q.velocity = [0., 1.8, 12.];
    q.omega = 12. / q.radius;
    q.position = [0., 0.505, -0.10];
    let mut p = Pool::new(0.52);
    p.capacity = 24;
    for (i, c) in p.cells.iter_mut().enumerate() {
        let z = (i / N) as f64 + 0.5 - N as f64 * 0.5;
        c.water.depth += 0.15 * z * DX;
    }
    let mut m = WheelMemory::default();
    for step in 0..6 {
        for c in &mut p.cells {
            c.begin_contact();
        }
        p.drops.clear();
        p.check(q, &mut m);
        let a = p.drops[0];
        let dy = a.spray_arc[1] + a.velocity[1] * q.dt;
        assert!((dy - 1.8 * q.dt).abs() < 1e-4, "{step} {dy}");
        q.position[1] += 1.8 * q.dt;
        q.position[2] += 12. * q.dt;
    }
}

#[test]
fn bilinear_grade_does_not_drop_a_thin_wet_strip_or_charge_a_dry_one() {
    for (film, sz) in [(0.005, 0.), (0.02, 0.01)] {
        let mut q = fixture();
        q.omega = 18.;
        q.velocity = [4., 0.6, 0.];
        for dt in [-0.5 * q.dt, 0., 0.5 * q.dt] {
            let x = 0.0325 + q.velocity[0] * dt;
            q.position = [x, q.radius + 0.002 + 0.15 * x, 0.];
            let mut p = Pool::new(film);
            p.capacity = 24;
            for (i, c) in p.cells.iter_mut().enumerate() {
                let rise = |k: usize| (k as f64 + 0.5 - N as f64 * 0.5) * DX;
                c.water.bed = 0.15 * rise(i % N) + sz * rise(i / N);
            }
            p.check(q, &mut WheelMemory::default());
            let x0 = p.drops[0].position[0] - x;
            let first = if film < 0.01 { 0.0425 } else { -0.0425 };
            assert!((x0 - first).abs() < 1e-8, "film={film} {x0} {first}");
        }
    }
}

#[test]
fn thin_grade_spray_survives_a_dry_gauge_beyond_the_wheel() {
    let mut q = fixture();
    q.position = [0., q.radius, 0.];
    q.velocity = [0., 0.6, 4.];
    q.omega = 18.;
    let mut p = Pool::new(0.005);
    p.capacity = 24;
    for (idx, c) in p.cells.iter_mut().enumerate() {
        let z = (idx as f64 / N as f64).floor() * DX + (0.5 - N as f64 * 0.5) * DX;
        c.water.bed = 0.15 * z;
        if z > 0.55 {
            c.water.depth = 0.;
        }
    }
    let r = p.check(q, &mut WheelMemory::default());
    assert!(r.spray_m3 > 0., "{r:?}");
}

#[test]
fn thin_film_tracks_the_tilted_tread_at_the_contact_point() {
    let mut q = fixture();
    q.position = [0., q.radius, 0.];
    q.velocity = [0., 0., 4.];
    q.omega = 18.;
    let mut flat = Pool::new(0.005);
    flat.capacity = 24;
    let baseline = flat.check(q, &mut WheelMemory::default());
    for sx in [-0.15_f64, 0.15] {
        for sz in [0., 0.01] {
            let (s, c) = sx.atan().sin_cos();
            q.axle = [c, s, 0.];
            q.up = [-s, c, 0.];
            q.position = [-q.radius * s, q.radius * c, 0.];
            let mut p = Pool::new(0.005);
            p.capacity = 24;
            for (i, col) in p.cells.iter_mut().enumerate() {
                let offset = |j: usize| (j as f64 + 0.5 - N as f64 * 0.5) * DX;
                col.water.bed = sx * offset(i % N) + sz * offset(i / N);
            }
            let r = p.check(q, &mut WheelMemory::default());
            let disp = r.displaced_m3 / baseline.displaced_m3;
            let spray = r.spray_m3 / baseline.spray_m3;
            assert!(
                (disp - 1.).abs() < 0.20 && (spray - 1.).abs() < 0.35,
                "{sx} {sz}: {disp} {spray}"
            );
        }
    }
}

#[test]
fn a_local_gauge_recovers_the_stage_of_water_over_previous_occupancy() {
    let mut q = fixture();
    q.position = [0., 0.45, 0.];
    let mut p = Pool::new(0.35);
    for (idx, c) in p.cells.iter_mut().enumerate() {
        let z = ((idx / N) as f64 + 0.5 - N as f64 * 0.5) * DX;
        c.previous_displacement = 0.15;
        if z > 0.55 {
            c.water.depth = 0.;
            c.water.bed = 0.6;
        }
    }
    let r = p.check(q, &mut WheelMemory::default());
    assert!(r.displaced_m3 > 0.);
    for c in p.cells.iter().filter(|c| c.displacement > 0.) {
        assert!(
            (c.displacement_level_m.unwrap() - 0.5).abs() < 1e-13,
            "{:?}",
            c.displacement_level_m
        );
    }
}

#[test]
fn a_belly_that_gets_wet_behind_a_tyre_does_not_drain_what_the_tyre_holds_aside() {
    let mut q = fixture();
    q.position = [0., 0.45, 0.];
    q.velocity = [0., 0., 2.];
    let run = |belly: f64| {
        let mut p = Pool::new(0.5);
        for (i, c) in p.cells.iter_mut().enumerate() {
            let z = ((i / N) as f64 + 0.5 - N as f64 * 0.5) * DX;
            // The tyre itself has pushed most of the water away.
            c.previous_displacement = if z.abs() < 0.5 {
                0.35
            } else if z < 0. {
                belly
            } else {
                0.
            };
            c.water.depth -= c.previous_displacement;
        }
        p.check(q, &mut WheelMemory::default()).displaced_m3
    };
    let [dry, wet] = [0., 0.01].map(run);
    assert!(
        (wet / dry - 1.).abs() < 1e-9,
        "{dry} m³ with a dry belly, {wet} m³ with a wet one"
    );
}

#[test]
fn missing_upstream_sample_does_not_flatten_a_banked_film() {
    let (s, c) = 0.15_f64.atan().sin_cos();
    for clearance in [0., 0.006] {
        let mut q = fixture();
        q.axle = [c, s, 0.];
        q.up = [-s, c, 0.];
        q.position = [-q.radius * s, q.radius * c + clearance, 0.];
        q.velocity = [0., 0., 4.];
        q.omega = 18.;
        let run = |condition| {
            let mut p = Pool::new(0.005);
            for (i, cell) in p.cells.iter_mut().enumerate() {
                let offset = |j: usize| (j as f64 + 0.5 - N as f64 * 0.5) * DX;
                cell.water.bed = 0.15 * offset(i % N);
                if offset(i / N) > 0.55 {
                    if condition == 1 {
                        cell.water.depth = 0.;
                    }
                    if condition == 2 {
                        // A body stands in the film there.
                        cell.water.depth = 0.002;
                        cell.previous_displacement = 0.003;
                    }
                }
            }
            p.check(q, &mut WheelMemory::default())
        };
        let a = run(0);
        for c in [1, 2] {
            let b = run(c);
            assert!(
                (a.displaced_m3 - b.displaced_m3).abs() < 1e-10,
                "{a:?} {b:?}"
            );
            assert!((a.tread_ns - b.tread_ns).abs() < 1e-8);
            assert!((a.drag_ns - b.drag_ns).abs() < 1e-8);
            if clearance > 0. {
                assert_eq!(b.displaced_m3, 0.);
            }
        }
    }
}

#[test]
fn a_banked_end_cap_uses_the_waterline_at_the_plate() {
    let (s, c) = 0.15_f64.atan().sin_cos();
    let mut force = vec![];
    for k in -10..11 {
        let mut q = fixture();
        let x = k as f64 * 0.1 * DX;
        q.axle = [c, s, 0.];
        q.up = [-s, c, 0.];
        q.position = [x - q.radius * s, 0.15 * x + q.radius * c, 0.];
        q.velocity = [4. * c, 4. * s, 0.];
        let mut p = Pool::new(0.005);
        for (i, cell) in p.cells.iter_mut().enumerate() {
            cell.water.bed = 0.15 * ((i % N) as f64 + 0.5 - N as f64 * 0.5) * DX;
        }
        let r = p.check(q, &mut WheelMemory::default());
        force.push(r.drag_ns);
    }
    // The wave that it pushes up stands in cells, which moves the drag by 0.25 %.
    assert!(
        force[0] > 0. && force.iter().all(|f| (*f / force[0] - 1.).abs() < 4e-3),
        "{force:?}"
    );
}

fn grooved(q: Immersion, spin: f64, opening: &dyn Fn(usize, usize) -> f64) -> (Pool, Reaction) {
    let mut pool = Pool::new(0.52);
    pool.capacity = 500;
    let b = pool.budget();
    let t = oxel_hydro::TreadSurface {
        around: 64,
        across: 16,
        spin,
        opening,
    };
    let r = oxel_hydro::immerse_tread(q, &mut WheelMemory::default(), &mut pool, t);
    let c = pool.budget();
    for j in 0..19 {
        let recoil = match j {
            1 => r.impulse[0],
            2 => r.impulse[2],
            _ => 0.,
        };
        assert!((c[j] - b[j] + recoil).abs() < 2e-11, "lane {j} {c:?} {b:?}");
    }
    (pool, r)
}

#[test]
fn spinning_tread_uses_actual_open_grooves_and_signed_wheel_phase() {
    let mut q = fixture();
    q.omega = 12.;
    q.coverage = 1.; // The measured unfilled depth supersedes this aggregate.
    let angle = std::f64::consts::TAU / 64.;
    for sign in [1., -1.] {
        q.omega = 12. * sign;
        let crossing = PI * 0.5 * sign;
        let hole = |j, i| if j == 3 && i < 8 { q.lug_height } else { 0. };
        let (p, r) = grooved(q, crossing - 3.5 * angle, &hole);
        assert!(
            r.spray_m3 > 0.
                && p.drops
                    .iter()
                    .all(|s| s.position[0] < 0. && s.position[2] * sign < 0.)
        );
        for index in [2., 4., 25.] {
            let (_, r) = grooved(q, crossing - (index + 0.5) * angle, &hole);
            assert_eq!(r.spray_m3, 0.);
        }
        let (_, partial) = grooved(q, crossing - 4. * angle, &hole);
        assert!(
            (partial.spray_m3 / r.spray_m3 - 0.5).abs() < 1e-4,
            "{r:?} {partial:?}"
        );
    }
}

#[test]
fn a_measured_open_ring_has_no_phase_seam_or_spin_timestep_bias() {
    let mut q = fixture();
    q.omega = 36.;
    q.void_fraction = 1.;
    let mut pool = Pool::new(0.52);
    pool.capacity = 500;
    let baseline = pool.check(q, &mut WheelMemory::default());
    for phase in [0., 0.001, 0.81, 1.57, PI * 0.5, PI, 2. * PI, -2. * PI] {
        let (p, r) = grooved(q, phase, &|_, _| q.lug_height);
        assert!(r.spray_m3 > 0.);
        assert!((r.spray_m3 / baseline.spray_m3 - 1.).abs() < 1e-10);
        assert!(
            p.drops
                .iter()
                .all(|d| (d.spray_strip[0] - 0.25 * q.width).abs() < 1e-10)
        );
        let (_, blocked) = grooved(q, phase, &|_, _| 0.);
        assert_eq!(blocked.spray_m3, 0.);
    }
}

#[test]
fn a_loaded_wheel_resolves_distinct_outlet_paths_before_panel_contact() {
    // Two quadrature nodes separated by over a metre would otherwise respond
    // to a single panel intersection. Resolve cohorts at the physical pitch
    // of a tread row, preserving the complete measured distribution.
    let mut q = fixture();
    q.omega = 52.;
    q.velocity = [0., 0., 9.];
    q.lug_height = 0.018;
    let mut memory = WheelMemory::default();
    let mut bins = [false; 32];
    let mut total = 0.;
    let mut radial = 0.;
    let mut mean_v = [0.; 3];
    let mut second = 0.;
    for _ in 0..128 {
        let mut p = Pool::new(0.52);
        p.capacity = 64;
        let surface = oxel_hydro::TreadSurface {
            around: 448,
            across: 32,
            spin: 0.,
            opening: &|_, _| q.lug_height,
        };
        let r = oxel_hydro::immerse_tread(q, &mut memory, &mut p, surface);
        assert!(r.spray_m3 > 0.);
        for drop in p.drops {
            let sep = drop.spray_spread.iter().map(|x| x * x).sum::<f64>().sqrt();
            assert!(
                2. * sep < q.radius * 2. * PI / 448. + 1e-10,
                "cohort separation {sep}"
            );
            let theta = (drop.position[1] - q.position[1]).atan2(-drop.position[2]);
            bins[((theta * 64. / PI) as usize).min(31)] = true;
            for (j, v) in mean_v.iter_mut().enumerate() {
                *v += drop.volume * drop.velocity[j];
            }
            second +=
                drop.volume * (drop.velocity[1].powi(2) + drop.spray_velocity_spread[1].powi(2));
            radial += drop.volume * (drop.position[1] - q.position[1]);
            total += drop.volume;
        }
    }
    let mut ref_pool = Pool::new(0.52);
    ref_pool.capacity = 64;
    q.void_fraction = 1.;
    let reference = ref_pool.check(q, &mut WheelMemory::default());
    assert!((total / (128. * reference.spray_m3) - 1.).abs() < 1e-10);
    assert!(bins.iter().filter(|m| **m).count() >= 22, "{bins:?}");
    // Independent midpoint integral of the continuum distribution.
    let count = 200_000;
    let phase = (2. * q.lug_height / q.radius).sqrt();
    let mut expected = [0.; 4];
    let mut mass = 0.;
    for i in 0..count {
        let theta = (i as f64 + 0.5) * PI / (2. * count as f64);
        let x = theta / phase;
        let y = (1. - x.powi(-2)).max(0.).sqrt();
        let share = 2. * x * (2. / 3. - y + y.powi(3) / 3.);
        let fac = (2. / 15. - y.powi(3) / 3. + y.powi(5) / 5.) / (2. / 3. - y + y.powi(3) / 3.);
        let vy = fac * q.omega * q.radius * theta.cos();
        let vz = fac * (q.velocity[2] + q.omega * q.radius * theta.sin());
        for (a, b) in expected
            .iter_mut()
            .zip([vy, vz, vy * vy, q.radius * theta.sin()])
        {
            *a += share * b;
        }
        mass += share;
    }
    for (obs, truth) in [mean_v[1], mean_v[2], second, radial]
        .into_iter()
        .zip(expected)
    {
        assert!(
            (obs / total / (truth / mass) - 1.).abs() < 0.025,
            "{} {}",
            obs / total,
            truth / mass
        );
    }
}

/// The four contacts of a step at 15, 60 and 240 a second. Each closes by itself, and
/// over the same time they throw as much, as fast and as high.
#[test]
fn a_tread_throws_the_same_whatever_the_step() {
    let runs = [60, 240, 960].map(|rate| {
        let mut q = fixture();
        q.dt = 1. / f64::from(rate);
        q.omega = 30.;
        q.velocity = [0.4, 0., 9.];
        q.lug_height = 0.018;
        let mut memory = WheelMemory::default();
        let mut sum = [0.; 5];
        for k in 0..2 * rate {
            let mut p = Pool::new(0.52);
            p.capacity = 64;
            let surface = oxel_hydro::TreadSurface {
                around: 448,
                across: 32,
                spin: q.omega * f64::from(k) * q.dt,
                opening: &|_, i| if i % 4 < 2 { q.lug_height } else { 0. },
            };
            let before = p.budget();
            let r = oxel_hydro::immerse_tread(q, &mut memory, &mut p, surface);
            let after = p.budget();
            for (lane, recoil) in [(0, 0.), (1, r.impulse[0]), (2, r.impulse[2])] {
                let error = after[lane] - before[lane] + recoil;
                assert!(
                    error.abs() < 2e-11,
                    "lane {lane} is off by {error} at {rate} a second"
                );
            }
            for d in p.drops {
                let state = [
                    1.,
                    d.velocity[0],
                    d.velocity[1],
                    d.velocity[2],
                    d.position[1],
                ];
                for (s, v) in sum.iter_mut().zip(state) {
                    *s += d.volume * v;
                }
            }
        }
        [
            sum[0],
            sum[1] / sum[0],
            sum[2] / sum[0],
            sum[3] / sum[0],
            sum[4] / sum[0],
        ]
    });
    println!("volume, velocity and height: {runs:?}");
    for run in runs {
        assert!((run[0] / runs[1][0] - 1.).abs() < 0.01, "{runs:?}");
        for (a, b) in run.into_iter().zip(runs[1]).skip(1) {
            assert!((a - b).abs() < 0.2, "{runs:?}");
        }
    }
}

#[test]
fn an_open_tread_pocket_can_collect_the_film_between_its_lands() {
    let mut q = fixture();
    q.omega = 18.;
    q.position[1] = q.radius;
    q.void_fraction = 0.25;
    let mut measured = Pool::new(0.002);
    measured.capacity = 64;
    let mut reference = Pool::new(0.002);
    reference.capacity = 64;
    let expected = reference.check(q, &mut WheelMemory::default());
    let surface = oxel_hydro::TreadSurface {
        around: 448,
        across: 32,
        spin: 0.,
        opening: &|_, i| {
            if matches!(i % 8, 0 | 7) {
                q.lug_height
            } else {
                0.
            }
        },
    };
    let r = oxel_hydro::immerse_tread(q, &mut WheelMemory::default(), &mut measured, surface);
    assert!(expected.spray_m3 > 0.);
    assert!(
        (r.spray_m3 / expected.spray_m3 - 1.).abs() < 1e-7,
        "measured {r:?}, reference {expected:?}"
    );
}

#[test]
fn the_measured_opening_supersedes_the_aggregate_void_fraction() {
    let mut q = fixture();
    q.omega = 24.;
    q.void_fraction = 0.;
    let (_, flow) = grooved(q, 0., &|_, _| q.lug_height);
    assert!(flow.spray_m3 > 0.);
}

#[test]
fn a_banked_groove_releases_at_its_own_waterline() {
    for dir in [-1., 1.] {
        let mut q = fixture();
        q.omega = dir * 55.;
        let (s, c) = (PI / 3.).sin_cos();
        q.axle = [c, s, 0.];
        q.up = [-s, c, 0.];
        let mut p = Pool::new(0.52);
        p.capacity = 64;
        let t = oxel_hydro::TreadSurface {
            around: 448,
            across: 32,
            spin: 1.24,
            opening: &|_, i| if i % 8 == 0 { q.lug_height } else { 0. },
        };
        let mut memory = WheelMemory {
            discharge_index: 124,
            ..Default::default()
        };
        let r = oxel_hydro::immerse_tread(q, &mut memory, &mut p, t);
        assert!(r.spray_m3 > 0.);
        let h = p
            .drops
            .iter()
            .map(|s| s.position[1])
            .fold(f64::INFINITY, f64::min);
        assert!(h >= 0.52 - 2e-6, "lowest birth {h} in a 0.52 m pool");
    }
}

// One cross section with 60% void volume. A bevel leaves positive but
// nearly closed bins between the deep channels, as on a bevelled tread.
fn bevel(_: usize, i: usize) -> f64 {
    0.018 * [0.95, 0.02, 0.68, 0.75, 0.75, 0.68, 0.02, 0.95][i % 8]
}

#[test]
fn nearly_closed_lands_do_not_starve_the_deep_channels_in_a_two_mm_sheet() {
    let mut q = fixture();
    q.position[1] = q.radius;
    q.lug_height = 0.018;
    q.omega = 12. / q.radius;
    q.velocity[2] = 12.;
    let mut tank = Pool::new(0.002);
    tank.capacity = 32;
    let t = oxel_hydro::TreadSurface {
        around: 448,
        across: 32,
        spin: 0.2,
        opening: &bevel,
    };
    let r = oxel_hydro::immerse_tread(q, &mut WheelMemory::default(), &mut tank, t);
    assert!(
        r.spray_m3 > 0. && r.spray_m3 < 0.002 * q.width * q.velocity[2] * q.dt,
        "{r:?}"
    );
}

#[test]
fn a_rolling_chassis_separates_only_pockets_rising_fast_enough() {
    let mut q = fixture();
    q.omega = 4.;
    q.angular_velocity[2] = 1.5;
    q.velocity[2] = 6.;
    // Opening 4 is at x=-74.375 mm, opening 7 at -10.625 mm.
    // Local vertical velocities straddle the 25 mm Weber threshold
    // (54 mm/s), even when the strip centre is below that threshold.
    for mid_speed in [0.04, 0.064] {
        q.velocity[1] = mid_speed + 0.0425 * q.angular_velocity[2] - q.omega * q.radius;
        let flow = |bin| {
            grooved(q, 0., &|_, i| if i == bin { q.lug_height } else { 0. })
                .1
                .spray_m3
        };
        assert_eq!(flow(4), 0.);
        assert!(flow(7) > 0., "centre rise {mid_speed}");
    }
}

#[test]
fn separation_threshold_applies_to_one_pocket_regardless_of_exposure() {
    let run = |hz: usize| {
        let mut q = fixture();
        q.omega = 4.;
        q.lug_height = 0.018;
        q.dt = 1. / hz as f64;
        let mut memory = WheelMemory::default();
        let mut total = 0.;
        for step in 0..hz / 5 {
            let mut p = Pool::new(0.52);
            p.capacity = 32;
            let t = oxel_hydro::TreadSurface {
                around: 448,
                across: 32,
                spin: q.omega * (step as f64 + 0.5) * q.dt,
                opening: &|j, i| if j % 16 == 0 { bevel(j, i) } else { 0. },
            };
            total += oxel_hydro::immerse_tread(q, &mut memory, &mut p, t).spray_m3;
        }
        total
    };
    let (a, b) = (run(240), run(1920));
    assert!((a / b - 1.).abs() < 0.01, "{a} {b}");
}

#[test]
fn sampled_donors_across_a_shear_front_keep_their_own_momentum_and_cargo() {
    let mut q = fixture();
    q.void_fraction = 1.;
    q.position = [-0.035, q.radius, 0.];
    q.velocity[2] = 4.;
    q.omega = 4. / q.radius;
    q.lug_height = 0.018;
    let make = || {
        let mut p = Pool::new(0.03);
        p.capacity = 64;
        for (i, c) in p.cells.iter_mut().enumerate() {
            if i % N >= N / 2 {
                c.water.vx = 6.;
                c.suspend(2, 0.0002);
            }
        }
        p
    };
    let mut p = make();
    p.check(q, &mut WheelMemory::default());
    let px = |p: &Pool| {
        p.drops
            .iter()
            .map(|d| d.volume * d.velocity[0])
            .sum::<f64>()
    };
    let expected = [p.drops.iter().map(|d| d.volume).sum::<f64>(), px(&p)];
    let mut total = [0.; 2];
    let mut memory = WheelMemory::default();
    for _ in 0..128 {
        let mut t = make();
        let b = t.budget();
        let yaw = yaw_momentum(&t, q.position);
        let surface = oxel_hydro::TreadSurface {
            around: 448,
            across: 32,
            spin: 0.,
            opening: &|_, _| q.lug_height,
        };
        let r = oxel_hydro::immerse_tread(q, &mut memory, &mut t, surface);
        let c = t.budget();
        assert!((yaw_momentum(&t, q.position) - yaw + r.moment[1]).abs() < 1e-9);
        for i in 0..19 {
            let change = match i {
                1 => r.impulse[0],
                2 => r.impulse[2],
                _ => 0.,
            };
            assert!((c[i] - b[i] + change).abs() < 1e-10, "lane {i}");
        }
        total[0] += r.spray_m3;
        total[1] += px(&t);
    }
    for i in 0..2 {
        assert!(
            (total[i] / (128. * expected[i]) - 1.).abs() < 0.03,
            "{total:?} {expected:?}"
        );
    }
}

#[test]
fn drops_of_a_tread_have_the_measured_area_and_volume_distribution() {
    // Fig. 3.9 counts rescaled to the upper speed endpoint. One parcel leaves each strip
    // from each part of the outlet law, all of one size. Over many strokes they have the
    // area, the volume and the number that were measured.
    let mut q = fixture();
    q.omega = 18. / q.radius;
    q.lug_height = 0.018;
    q.velocity = [0., 0., 9.];
    let mut memory = WheelMemory::default();
    let mut total = 0.;
    let mut fine_volume = 0.;
    let mut number = 0.;
    let mut fine_number = 0.;
    let mut area = 0.;
    let mut diameters = std::collections::BTreeSet::new();
    let measured_mean = 0.0005484323829571659;
    let scale = 0.0003 / measured_mean;
    let d32 = 0.001729997042802883 * scale;
    for _ in 0..32 * 512 {
        let mut pool = Pool::new(0.52);
        pool.capacity = 64;
        let surface = oxel_hydro::TreadSurface {
            around: 448,
            across: 32,
            spin: 0.,
            opening: &|_, _| q.lug_height,
        };
        let result = oxel_hydro::immerse_tread(q, &mut memory, &mut pool, surface);
        assert!(result.spray_m3 > 0.);
        assert_eq!(pool.drops.len(), 8);
        for p in &pool.drops {
            assert_eq!([p.spray_spread, p.spray_velocity_spread], [[0.; 3]; 2]);
            let d = p.drop_diameter();
            diameters.insert(d.to_bits());
            let n = p.volume / d.powi(3);
            total += p.volume;
            area += p.volume / d;
            number += n;
            if d < 0.0005 * scale {
                fine_volume += p.volume;
                fine_number += n;
            }
        }
    }
    let (fv, fn_) = (fine_volume / total, fine_number / number);
    assert!((area * d32 / total - 1.).abs() < 0.005);
    assert!(
        diameters.len() >= 80,
        "only {} of 82 size bins",
        diameters.len()
    );
    assert!((fv - 0.0189).abs() < 0.001, "fine volume {fv}");
    assert!((fn_ - 0.645).abs() < 0.01, "fine count {fn_}");
}

#[test]
fn a_rod_that_sinks_has_the_drag_of_deep_water() {
    let force = |velocity: [f64; 3], deep: f64, drag: Option<f64>| {
        let q = Immersion {
            wheel: None,
            velocity,
            drag,
            ..fixture()
        };
        let r = immerse(q, &mut WheelMemory::default(), &mut Pool::new(deep));
        let shadow = 2. * q.radius * q.width;
        let lift = 9810. * PI * q.radius * q.radius * q.width * q.dt;
        [(r.impulse[1] - lift), -r.impulse[2]].map(|j| j / (500. * shadow * q.dt))
    };
    // As wide as it is long, 0.62 to 0.65. The law for a wheel in a pool has 2.9.
    let sinks = force([0., -1., 0.], 1., None)[0];
    assert!((0.6..0.7).contains(&sinks), "{sinks}");
    assert!((force([0., -1., 0.], 1., Some(0.4))[0] - 0.4).abs() < 1e-9);
    // It loses the law of the pool only once it is well under water.
    let [shallow, deep] = [1., 2.].map(|h| force([0., 0., 1.], h, None)[1]);
    assert!(shallow > 2. && deep < shallow, "{shallow} {deep}");
}
