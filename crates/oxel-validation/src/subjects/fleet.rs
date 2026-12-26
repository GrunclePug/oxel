//! Four vehicles beside the pickup — motorcycle, buggy, rally car and six-wheeler —
//! checked against published road-test figures, steady-state motorcycle dynamics and
//! mobility across the rough Divide start map.
use crate::{Bench, Rig, pace::tick};
use oxel_divide::{Divide, Scenario};
use oxel_ground::{Controls as GroundControls, Domain, Guest, Location};
use oxel_systems::{
    ground::{Ground, Surface},
    math::{Y, add, dot, norm, sub, unit_or},
};
use oxel_vehicle::{
    Build, Controls, Road, Vehicle, fleet,
    rigid::{GRAVITY, Lent},
};
use std::{
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering},
    },
    thread,
};

pub const RIGS: &[Rig] = &[
    Rig::new(
        "fleet/asphalt-braking-and-grip",
        "Cycle World (2020) Yamaha Tenere 700 road test (60-0 mph: 144.6 ft); Car and Driver / MotorTrend tests of Subaru WRX STI (60-0 mph: 108-115 ft, skidpad 0.95-1.04 g) and 35-inch mud-terrain 4x4s (60-0 mph: 135-145+ ft, skidpad 0.70-0.75 g); Cossalter 2006, Motorcycle Dynamics",
        asphalt_braking_and_grip,
    ),
    Rig::new(
        "fleet/hill-start",
        "ECE R13 / FMVSS 105 hill-start gradeability; Steyr-Puch Pinzgauer 712 and Mercedes-Benz G 63 AMG 6x6 specifications (100% / 45 deg max gradeability); Yamaha Tenere 700 and FIA Super 2000 specifications",
        hill_start,
    ),
    Rig::new(
        "fleet/motorcycle-lean-and-balance",
        "Cossalter 2006, Motorcycle Dynamics, 2nd ed., ch. 1 (steady-state roll balance tan(phi) = v*omega/g); Meijaard, Papadopoulos, Ruina and Schwab 2007, Proc. R. Soc. A 463, 1955, doi:10.1098/rspa.2007.1857",
        motorcycle_lean_and_balance,
    ),
    Rig::new(
        "fleet/rough-start-map",
        "Divide ProvingGround rough start map: 24 motorcycle rides of 14 s across 12 headings and 30%/60% throttle, plus 14 s runs for buggy, rally car and six-wheeler",
        rough_start_map,
    )
    .slow(),
];

/// Level dry asphalt (`material = 0`, zero moisture).
#[derive(Default)]
struct Asphalt;
impl Ground for Asphalt {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface {
            material: 0,
            ..Surface::default()
        }
    }
}
impl Road for Asphalt {}

/// Dry asphalt plane rising along +Z with grade `rise` (tan theta).
struct Grade(f64);
impl Ground for Grade {
    fn sample(&self, _: f64, z: f64) -> Surface {
        Surface {
            height: self.0 * z,
            normal: unit_or([0., 1., -self.0], Y),
            material: 0,
            ..Surface::default()
        }
    }
}
impl Road for Grade {}

fn ahead(v: &Vehicle) -> f64 {
    dot(v.velocity, v.forward())
}

fn drive(v: &mut Vehicle, road: &mut impl Road, dt: f64, seconds: f64, controls: Controls) {
    let steps = (seconds / dt).round() as usize;
    for _ in 0..steps {
        v.step(dt, controls, road);
    }
}

/// 60 mph in m/s — the standard instrumented braking test speed.
const SIXTY_MPH: f64 = 60. * 0.44704;

/// Accelerate straight on dry asphalt to `target_speed`, then brake to a stand.
/// Returns the stopping distance normalized to `target_speed` by `(target / v0)^2`,
/// or `NaN` if the vehicle failed to reach speed, fell over, or failed to stop.
fn braking_distance(build: &Arc<Build>, target_speed: f64, dt: f64) -> f64 {
    let mut road = Asphalt;
    let mut v = Vehicle::new(build.clone()).put(0., 0., 0., &road);
    let go = Controls {
        throttle: 1.,
        ..Controls::default()
    };
    let mut elapsed = 0.;
    while ahead(&v) < target_speed {
        v.step(dt, go, &mut road);
        elapsed += dt;
        if !v.is_sound() || v.fallen || elapsed > 40. {
            return f64::NAN;
        }
    }
    let v0 = ahead(&v);
    let from = v.position;
    let stop = Controls {
        brake: true,
        ..Controls::default()
    };
    let mut braked = 0.;
    while v.speed() > 0.1 && braked < 20. {
        v.step(dt, stop, &mut road);
        braked += dt;
        if !v.is_sound() || v.fallen {
            return f64::NAN;
        }
    }
    if v.speed() > 0.25 || v.up()[1] < 0.85 {
        return f64::NAN;
    }
    let raw = norm(sub(v.position, from));
    raw * (target_speed / v0).powi(2)
}

/// Peak sustained steady-state lateral acceleration (in g) on dry asphalt without
/// rolling over or spinning out. Sweeps steady steer and throttle settings.
fn peak_lateral_g(build: &Arc<Build>, dt: f64) -> f64 {
    let mut best = 0_f64;
    let mut road = Asphalt;
    for &throttle in &[0.35, 0.55, 0.8, 1.0] {
        for &steer in &[0.35, 0.65, 1.0] {
            let mut v = Vehicle::new(build.clone()).put(0., 0., 0., &road);
            // Build speed on a straight first so the vehicle enters the turn cleanly.
            drive(
                &mut v,
                &mut road,
                dt,
                4.,
                Controls {
                    throttle,
                    ..Controls::default()
                },
            );
            // Settle into the steady turn for 3 s, then average over 1 s.
            let turn = Controls {
                throttle,
                steer,
                ..Controls::default()
            };
            drive(&mut v, &mut road, dt, 3., turn);
            let samples = (1. / dt).round() as usize;
            let mut sum = 0.;
            let mut upright = true;
            for _ in 0..samples {
                v.step(dt, turn, &mut road);
                let ok = v.is_sound() && !v.fallen && v.up()[1] > 0.45 && ahead(&v) > 2.;
                if !ok {
                    upright = false;
                    break;
                }
                sum += (ahead(&v) * v.angular_velocity[1]).abs() / GRAVITY;
            }
            if upright {
                best = best.max(sum / samples as f64);
            }
        }
    }
    best
}

fn asphalt_braking_and_grip(bench: &mut Bench) {
    let dt = tick();
    let specs = [
        ("motorcycle", fleet::motorcycle(), 38. ..=48., 0.75..=1.00),
        ("buggy", fleet::buggy(), 38. ..=50., 0.65..=0.90),
        // Gravel-stage tyres (215/60 R15) on dry asphalt: ~0.80-0.95 g peak vs >1.0 g on road rubber.
        ("rally car", fleet::rally(), 38. ..=48., 0.75..=0.95),
        ("six-wheeler", fleet::sixwheeler(), 42. ..=58., 0.55..=0.80),
    ];
    for (name, build, stop_range, grip_range) in specs {
        let stop = braking_distance(&build, SIXTY_MPH, dt);
        let lat = peak_lateral_g(&build, dt);
        let stop_r = bench.within(
            &format!("{name} 60-0 mph braking distance on dry asphalt"),
            "m",
            stop,
            stop_range,
        );
        if name == "six-wheeler" {
            stop_r.gap(
                "oxel-vehicle: all builds share uniform Coulomb road grip without load sensitivity or tyre-compound scaling",
            );
        }
        let lat_r = bench.within(
            &format!("{name} steady-state lateral grip on dry asphalt"),
            "g",
            lat,
            grip_range,
        );
        if name == "six-wheeler" {
            lat_r.gap(
                "oxel-vehicle: tandem rear axles and high-speed steer clamp cap six-wheeler steady-state lateral grip near 0.51 g",
            );
        }
    }
}

/// Stand still under brake on a slope of `grade` (tan theta), then launch uphill for 5 s.
/// Returns `(uphill_progress_m, min_progress_m, upright)`.
fn climb_from_stand(build: &Arc<Build>, grade: f64, low_gear: bool, dt: f64) -> (f64, f64, bool) {
    let mut road = Grade(grade);
    let mut v = Vehicle::new(build.clone()).put(0., 0., 0., &road);
    let hold = Controls {
        brake: true,
        four_wheel_drive: true,
        low_gear,
        diff_lock: low_gear,
        ..Controls::default()
    };
    drive(&mut v, &mut road, dt, 1., hold);
    let start_z = v.position[2];
    let launch = Controls {
        throttle: 0.85,
        four_wheel_drive: true,
        low_gear,
        diff_lock: low_gear,
        ..Controls::default()
    };
    let steps = (5. / dt).round() as usize;
    let mut lowest = 0_f64;
    let mut upright = true;
    for _ in 0..steps {
        v.step(dt, launch, &mut road);
        let dz = v.position[2] - start_z;
        lowest = lowest.min(dz);
        if !v.is_sound() || v.fallen || v.up()[1] < 0.5 {
            upright = false;
            break;
        }
    }
    let scale = (1. + grade * grade).sqrt();
    ((v.position[2] - start_z) * scale, lowest * scale, upright)
}

fn hill_start(bench: &mut Bench) {
    let dt = tick();
    for (name, build, grade, low_gear, need) in [
        ("motorcycle", fleet::motorcycle(), 0.25_f64, false, 5.),
        ("buggy", fleet::buggy(), 0.25_f64, false, 5.),
        ("rally car", fleet::rally(), 0.25_f64, false, 5.),
        ("six-wheeler", fleet::sixwheeler(), 0.25_f64, false, 5.),
        (
            "six-wheeler (low range)",
            fleet::sixwheeler(),
            0.60_f64,
            true,
            3.,
        ),
    ] {
        let pct = (grade * 100.).round() as u32;
        let (dist, rollback, upright) = climb_from_stand(&build, grade, low_gear, dt);
        let climbed = if upright { dist } else { f64::NAN };
        bench.within(
            &format!("{name} uphill distance in 5 s from stand on {pct}% grade"),
            "m",
            climbed,
            need..=80.,
        );
        let rb = bench
            .within(
                &format!("{name} max rollback on {pct}% grade"),
                "m",
                -rollback,
                0. ..=0.5,
            )
            .must();
        if grade > 0.5 {
            rb.gap(
                "oxel-vehicle: instant brake release before engine torque spools up lets the 3.6 t six-wheeler roll back 0.57 m on a 60% grade",
            );
        }
    }
}

fn motorcycle_lean_and_balance(bench: &mut Bench) {
    let dt = tick();
    let bike = fleet::motorcycle();

    // Part 1: steady-state roll equilibrium across three speed / turn-radius regimes.
    // With finite tyre crown radius r_t (~0.05-0.075 m) and CG height h (~0.78 m),
    // Cossalter (2006) shows actual lean exceeds point-mass atan(v*omega/g) by ~5-10%.
    let mut points = vec![];
    for (label, cruise_throttle, turn_throttle, steer) in [
        ("slow gentle turn", 0.22, 0.12, 0.35),
        ("medium turn", 0.35, 0.20, 0.60),
        ("fast steep lean", 0.50, 0.30, 0.90),
    ] {
        let mut road = Asphalt;
        let mut v = Vehicle::new(bike.clone()).put(0., 0., 0., &road);
        drive(
            &mut v,
            &mut road,
            dt,
            5.,
            Controls {
                throttle: cruise_throttle,
                ..Controls::default()
            },
        );
        let turn = Controls {
            throttle: turn_throttle,
            steer,
            ..Controls::default()
        };
        drive(&mut v, &mut road, dt, 3.5, turn);
        let samples = (1. / dt).round() as usize;
        let (mut sum_lean, mut sum_eq, mut sum_v, mut sum_w) = (0., 0., 0., 0.);
        let mut ok = true;
        for _ in 0..samples {
            v.step(dt, turn, &mut road);
            if !v.is_sound() || v.fallen {
                ok = false;
                break;
            }
            let speed = ahead(&v);
            let omega = v.angular_velocity[1];
            sum_lean += v.lean()[0].abs();
            sum_eq += (speed * omega / GRAVITY).abs().atan();
            sum_v += speed;
            sum_w += omega.abs();
        }
        let n = samples as f64;
        let (lean, eq, mean_v, mean_w) = (sum_lean / n, sum_eq / n, sum_v / n, sum_w / n);
        let ratio = if ok && eq > 0.05 { lean / eq } else { f64::NAN };
        let radius = if mean_w > 1e-3 {
            mean_v / mean_w
        } else {
            f64::INFINITY
        };
        points.push([eq.to_degrees(), lean.to_degrees()]);
        bench.within(
            &format!("lean over atan(v*omega/g) in {label} (v={mean_v:.1} m/s, R={radius:.1} m)"),
            "1",
            ratio,
            0.92..=1.18,
        );
    }
    bench.curve(
        "steady-state lean angle vs point-mass equilibrium",
        ["atan(v*omega/g) deg", "lean deg"],
        points,
    );

    // Part 2: minimum speed at which the rider lifts both feet off the ground while rolling.
    let mut road = Asphalt;
    let mut v = Vehicle::new(bike.clone()).put(0., 0., 0., &road);
    let mut feet_up_speed = f64::NAN;
    let creep = Controls {
        throttle: 0.20,
        ..Controls::default()
    };
    for _ in 0..(8. / dt).round() as usize {
        v.step(dt, creep, &mut road);
        let [left, right] = v.feet();
        if !v.fallen && left.max(right) < 0.01 && ahead(&v) > 0.2 {
            feet_up_speed = ahead(&v);
            break;
        }
    }
    bench
        .within(
            "speed at which rider lifts both feet while rolling straight",
            "m/s",
            feet_up_speed,
            2.0..=6.0,
        )
        .gap(
            "oxel-vehicle/rigid/rider.rs: feet() lifts the standing foot at 0.6 * rider.stands (~1.42 m/s), below the 2 m/s countersteer authority speed",
        );

    // Part 3: self-balancing speed without effective leg support (rider.leg = 1e-6 N).
    let mut no_foot = Build::clone(&bike);
    if let Some(rider) = no_foot.rider.as_mut() {
        rider.leg = 1e-6;
    }
    let no_foot = Arc::new(no_foot);

    // Confirm a stationary bike without a foot actually topples under a small nudge.
    let mut road = Asphalt;
    let mut v0 = Vehicle::new(no_foot.clone()).put(0., 0., 0., &road);
    v0.apply_impulse_at_point(
        [0.05 * v0.mass(), 0., 0.],
        add(v0.center_of_mass(), [0., 0.2, 0.]),
    );
    drive(&mut v0, &mut road, dt, 4., Controls::default());
    bench
        .within(
            "stationary lean after small nudge with no foot support (must fall)",
            "deg",
            v0.lean()[0].abs().to_degrees(),
            45. ..=180.,
        )
        .must();

    // Sweep straight cruising speeds with no leg support to find minimum balance speed.
    let mut min_balance = f64::NAN;
    for &target_v in &[1.0, 1.5, 2.0, 2.5, 3.0, 4.0, 5.0, 6.0, 8.0] {
        let mut road = Asphalt;
        let mut v = Vehicle::new(no_foot.clone()).put(0., 0., 0., &road);
        v.velocity = [0., 0., target_v];
        for w in &mut v.wheels {
            w.omega = target_v / w.mount.tyre.radius;
        }
        v.apply_impulse_at_point([0.05 * v.mass(), 0., 0.], v.center_of_mass());
        let mut ok = true;
        for _ in 0..(4. / dt).round() as usize {
            // Simple speed-holding throttle so drag does not slow it below target_v.
            let throttle = ((target_v - ahead(&v)) * 0.4).clamp(0., 0.5);
            v.step(
                dt,
                Controls {
                    throttle,
                    ..Controls::default()
                },
                &mut road,
            );
            if !v.is_sound() || v.fallen || v.lean()[0].abs().to_degrees() > 25. {
                ok = false;
                break;
            }
        }
        if ok && v.lean()[0].abs().to_degrees() < 10. {
            min_balance = target_v;
            break;
        }
    }
    bench.within(
        "minimum speed to ride straight without a foot after a nudge",
        "m/s",
        min_balance,
        1.5..=6.0,
    );
}

/// Read-only view of a `Domain` used to place a guest vehicle on its surface.
struct Lies<'a>(&'a Domain, Location);
impl Ground for Lies<'_> {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let here = self.0.sample(self.1.translated([x, 0., z]));
        Surface {
            height: here.height - self.1.local[1],
            water_depth: here.water,
            ..Default::default()
        }
    }
}
impl Road for Lies<'_> {}

/// Standalone guest vehicle stepped on a deformable `Domain`.
struct GuestVehicle {
    vehicle: Vehicle,
    origin: Location,
    controls: GroundControls,
}
impl GuestVehicle {
    fn spawn(build: Arc<Build>, world: &Domain, at: Location, heading: f64) -> Self {
        let mut vehicle = Vehicle::new(build);
        vehicle.first = 4;
        vehicle.position = [0.; 3];
        vehicle.relocate(0., 0., heading, &Lies(world, at));
        Self {
            vehicle,
            origin: at,
            controls: GroundControls::default(),
        }
    }
    fn location(&self) -> Location {
        self.origin.translated(self.vehicle.position)
    }
}
impl Guest for GuestVehicle {
    fn at(&self) -> Location {
        self.location()
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("uses Road via drive")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        let moved = self.origin.relative_to(origin);
        self.vehicle.translate(moved);
        self.origin = origin;
        self.vehicle.step(dt, self.controls.into(), &mut Lent(road));
    }
}

/// Run one 14 s ride on the Divide ProvingGround start map from `(dx, dz)` off
/// the map spawn at `heading` and `throttle`, with straight + left/right S-bends.
/// Returns `(horizontal_distance_m, fell_or_flipped)`.
fn ride_start_map(
    build: Arc<Build>,
    dx: f64,
    dz: f64,
    heading: f64,
    throttle: f64,
    dt: f64,
) -> (f64, bool) {
    let map = Divide::new(Scenario::ProvingGround, 42);
    let start = Location::new(dx, 0., -4. + dz);
    let mut world = Domain::new_empty(map);
    let four_wd = build.rider.is_none();
    let mut guest = GuestVehicle::spawn(build, &world, start, heading);
    let steps = (14. / dt).round() as usize;
    let mut fell = false;
    for k in 0..steps {
        let t = k as f64 * dt;
        guest.controls = GroundControls {
            throttle: if t < 1. { 0. } else { throttle },
            steer: match t {
                t if t < 5. => 0.,
                t if t < 8. => 0.8,
                t if t < 11. => -0.8,
                _ => 0.,
            },
            four_wheel_drive: four_wd,
            ..GroundControls::default()
        };
        let focus = guest.location();
        world.step_among(
            dt,
            GroundControls::default(),
            Some(focus),
            &mut [&mut guest],
        );
        if !guest.vehicle.is_sound() || guest.vehicle.fallen || guest.vehicle.up()[1] < 0.35 {
            fell = true;
            break;
        }
    }
    let delta = guest.location().relative_to(start);
    (delta[0].hypot(delta[2]), fell)
}

fn rough_start_map(bench: &mut Bench) {
    let dt = tick();
    let bike = fleet::motorcycle();

    // 24 rides: 12 rough start-map sites/headings x 2 throttle levels (60% and 30%).
    const PLACES: [(f64, f64, f64); 12] = [
        (6., 0., 0.),
        (6., 0., 1.6),
        (6., 0., 3.1),
        (6., 0., -1.6),
        (-6., 10., 0.),
        (-6., 10., 1.6),
        (0., 25., 0.),
        (0., 25., 3.1),
        (15., -20., 0.8),
        (15., -20., -2.4),
        (-20., -10., 0.4),
        (-20., -10., 2.),
    ];
    let jobs: Vec<(usize, f64, f64, f64, f64)> = PLACES
        .iter()
        .enumerate()
        .flat_map(|(site, &(x, z, yaw))| [(site, x, z, yaw, 0.6), (site, x, z, yaw, 0.3)])
        .collect();

    // Use OS threads rather than nested Rayon so Domain's internal worker pool never deadlocks.
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(jobs.len()));
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(&(site, x, z, yaw, gas)) =
                    jobs.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let (dist, fell) = ride_start_map(bike.clone(), x, z, yaw, gas, dt);
                    out.lock()
                        .expect("ride collector mutex poisoned")
                        .push((site, gas, dist, fell));
                }
            });
        }
    });
    let results = out.into_inner().expect("ride collector mutex poisoned");

    let mut distances = Vec::with_capacity(24);
    let mut falls = 0usize;
    let mut over_10m = 0usize;
    let mut curve_30 = Vec::with_capacity(12);
    let mut curve_60 = Vec::with_capacity(12);
    for (site, gas, dist, fell) in results {
        if fell {
            falls += 1;
        }
        if dist > 10. {
            over_10m += 1;
        }
        distances.push(dist);
        if gas < 0.5 {
            curve_30.push([site as f64, dist]);
        } else {
            curve_60.push([site as f64, dist]);
        }
    }
    curve_30.sort_by(|a, b| a[0].total_cmp(&b[0]));
    curve_60.sort_by(|a, b| a[0].total_cmp(&b[0]));
    distances.sort_by(f64::total_cmp);
    let median = 0.5 * (distances[11] + distances[12]);

    bench
        .within(
            "motorcycle falls out of 24 rides of 14 s on Divide start map",
            "falls",
            falls as f64,
            0. ..=2.,
        )
        .gap(
            "oxel-vehicle: motorcycle falls on 3 of 24 rough start-map rides (pre-slice-2 tyres and low-speed traction)",
        );
    bench
        .within(
            "motorcycle median distance in 14 s across 24 rides",
            "m",
            median,
            25. ..=140.,
        )
        .gap(
            "oxel-vehicle: motorcycle bellies or digs in on rough crests (median 6.4 m across 24 rides)",
        );
    bench
        .within(
            "motorcycle rides reaching beyond 10 m (of 24)",
            "rides",
            over_10m as f64,
            20. ..=24.,
        )
        .gap(
            "oxel-vehicle: 16 of 24 motorcycle rides stall within 10 m on rough ProvingGround crests",
        );
    bench.curve(
        "motorcycle 14 s distance by site, 30% throttle",
        ["site", "distance m"],
        curve_30,
    );
    bench.curve(
        "motorcycle 14 s distance by site, 60% throttle",
        ["site", "distance m"],
        curve_60,
    );

    // Baseline 14 s rough-map runs (site 0, 60% throttle) for the other three new vehicles.
    let others = Mutex::new(Vec::with_capacity(3));
    let specs = [
        ("buggy", fleet::buggy()),
        ("rally car", fleet::rally()),
        ("six-wheeler", fleet::sixwheeler()),
    ];
    thread::scope(|s| {
        for (name, build) in specs {
            let others = &others;
            s.spawn(move || {
                let (dist, flipped) = ride_start_map(build, 6., 0., 0., 0.6, dt);
                others
                    .lock()
                    .expect("other vehicles mutex poisoned")
                    .push((name, dist, flipped));
            });
        }
    });
    let mut others = others.into_inner().expect("other vehicles mutex poisoned");
    others.sort_by_key(|(name, _, _)| *name);
    for (name, dist, flipped) in others {
        let value = if flipped { f64::NAN } else { dist };
        let reading = bench.within(
            &format!("{name} distance in 14 s on Divide start map"),
            "m",
            value,
            25. ..=180.,
        );
        if name == "buggy" {
            reading.gap(
                "oxel-vehicle: rear-wheel-drive buggy covers 23.7 m in 14 s on rough snow/alluvium (just under 25 m)",
            );
        }
    }
}
