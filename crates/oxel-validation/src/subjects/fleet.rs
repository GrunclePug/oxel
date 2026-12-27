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
        "fleet/rough-start-map-60",
        "Divide ProvingGround rough start map: 12 motorcycle rides of 14 s across 12 headings at 60% throttle",
        rough_start_map_60,
    )
    .slow(),
    Rig::new(
        "fleet/rough-start-map-30",
        "Divide ProvingGround rough start map: 12 motorcycle rides of 14 s across 12 headings at 30% throttle",
        rough_start_map_30,
    )
    .slow(),
    Rig::new(
        "fleet/rough-start-map-cars",
        "Divide ProvingGround rough start map: 14 s runs at 60% throttle for buggy, rally car and six-wheeler",
        rough_start_map_cars,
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

/// Per-ride telemetry on the Divide ProvingGround rough start map so stuck
/// rides can be classified by what a rider sees (fallen over, buried wheel,
/// bellied on a crest, or no drive).
#[derive(Clone, Copy, Debug)]
struct RideOutcome {
    dist: f64,
    fell: bool,
    front_sink_max: f64,
    rear_sink_max: f64,
    chassis_ground_s: f64,
    rear_load_end: f64,
    rear_rim_end: f64,
    end_speed: f64,
    #[cfg(test)]
    fell_at: Option<f64>,
    #[cfg(test)]
    max_speed: f64,
    #[cfg(test)]
    rear_torque_end: f64,
    #[cfg(test)]
    rear_tract_end: f64,
    #[cfg(test)]
    rear_grounded_frac: f64,
    #[cfg(test)]
    rpm_end: f64,
    #[cfg(test)]
    gear_end: i32,
    #[cfg(test)]
    eased_end: f64,
    #[cfg(test)]
    material_end: u32,
    #[cfg(test)]
    lean_max_deg: f64,
}

impl RideOutcome {
    /// Classify a ride into what a rider sees.
    fn cause(&self) -> &'static str {
        if self.fell {
            "fallen over"
        } else if self.dist > 10. {
            "clear"
        } else if self.rear_sink_max >= 0.08 || self.front_sink_max >= 0.08 {
            "buried wheel"
        } else if self.chassis_ground_s >= 2.0 && self.rear_load_end < 400. {
            "bellied on crest"
        } else {
            "no drive"
        }
    }

    fn cause_code(&self) -> f64 {
        match self.cause() {
            "clear" => 0.,
            "fallen over" => 1.,
            "buried wheel" => 2.,
            "bellied on crest" => 3.,
            _ => 4.,
        }
    }
}

/// 12 rough start-map sites and headings around the Divide ProvingGround spawn.
const ROUGH_PLACES: [(f64, f64, f64); 12] = [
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

/// Run one 14 s ride on the Divide ProvingGround start map from `(dx, dz)` off
/// the map spawn at `heading` and `throttle`, with straight + left/right S-bends.
fn ride_start_map(
    build: Arc<Build>,
    dx: f64,
    dz: f64,
    heading: f64,
    throttle: f64,
    dt: f64,
) -> RideOutcome {
    let map = Divide::new(Scenario::ProvingGround, 42);
    let start = Location::new(dx, 0., -4. + dz);
    let mut world = Domain::new_empty(map);
    let four_wd = build.rider.is_none();
    let mut guest = GuestVehicle::spawn(build, &world, start, heading);
    let steps = (14. / dt).round() as usize;
    let tail_start = (11. / dt).round() as usize;
    let mut fell = false;
    let mut front_sink_max = 0_f64;
    let mut rear_sink_max = 0_f64;
    let mut chassis_ground_s = 0_f64;
    let mut tail_n = 0_f64;
    let mut end_speed = 0_f64;
    let mut rear_rim_end = 0_f64;
    let mut rear_load_end = 0_f64;
    #[cfg(test)]
    let mut fell_at = None;
    #[cfg(test)]
    let mut max_speed = 0_f64;
    #[cfg(test)]
    let mut lean_max_deg = 0_f64;
    #[cfg(test)]
    let mut rear_torque_end = 0_f64;
    #[cfg(test)]
    let mut rear_tract_end = 0_f64;
    #[cfg(test)]
    let mut rear_grounded_n = 0_f64;
    #[cfg(test)]
    let mut rpm_end = 0_f64;
    #[cfg(test)]
    let mut eased_end = 0_f64;
    #[cfg(test)]
    let mut material_end = 0_u32;
    #[cfg(test)]
    let mut gear_end = 0_i32;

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
        let v = &guest.vehicle;
        let spd = ahead(v);
        #[cfg(test)]
        {
            max_speed = max_speed.max(spd);
            lean_max_deg = lean_max_deg.max(v.lean()[0].abs().to_degrees());
        }
        if t >= 1. && v.chassis_grounded {
            chassis_ground_s += dt;
        }
        let rear_idx = v.wheels.len() - 1;
        let front = &v.wheels[0];
        let rear = &v.wheels[rear_idx];
        front_sink_max = front_sink_max.max(front.sinkage);
        rear_sink_max = rear_sink_max.max(rear.sinkage);
        #[cfg(test)]
        {
            material_end = rear.material;
            gear_end = v.power.drive.gear;
        }

        if k >= tail_start {
            tail_n += 1.;
            end_speed += spd;
            rear_rim_end += rear.omega * rear.mount.tyre.radius;
            rear_load_end += rear.normal_load;
            #[cfg(test)]
            {
                rear_torque_end += rear.torque;
                rear_tract_end += rear.tractive_force;
                if rear.grounded {
                    rear_grounded_n += 1.;
                }
                rpm_end += v.power.drive.crank * 30. / std::f64::consts::PI;
                eased_end += v.feels.eased;
            }
        }

        if !v.is_sound() || v.fallen || v.up()[1] < 0.35 {
            fell = true;
            #[cfg(test)]
            {
                fell_at = Some(t);
            }
            break;
        }
    }
    let delta = guest.location().relative_to(start);
    let div = tail_n.max(1.);
    RideOutcome {
        dist: delta[0].hypot(delta[2]),
        fell,
        front_sink_max,
        rear_sink_max,
        chassis_ground_s,
        rear_load_end: rear_load_end / div,
        rear_rim_end: rear_rim_end / div,
        end_speed: end_speed / div,
        #[cfg(test)]
        fell_at,
        #[cfg(test)]
        max_speed,
        #[cfg(test)]
        rear_torque_end: rear_torque_end / div,
        #[cfg(test)]
        rear_tract_end: rear_tract_end / div,
        #[cfg(test)]
        rear_grounded_frac: rear_grounded_n / div,
        #[cfg(test)]
        rpm_end: rpm_end / div,
        #[cfg(test)]
        gear_end,
        #[cfg(test)]
        eased_end: eased_end / div,
        #[cfg(test)]
        material_end,
        #[cfg(test)]
        lean_max_deg,
    }
}

/// Run the 12 Divide rough-start-map motorcycle rides at one throttle setting on 4 OS threads.
fn run_motorcycle_batch(throttle: f64, dt: f64) -> Vec<(usize, RideOutcome)> {
    let bike = fleet::motorcycle();
    let jobs: Vec<(usize, f64, f64, f64)> = ROUGH_PLACES
        .iter()
        .enumerate()
        .map(|(site, &(x, z, yaw))| (site, x, z, yaw))
        .collect();
    // Use OS threads rather than nested Rayon so Domain's internal worker pool never deadlocks.
    let next = AtomicUsize::new(0);
    let out = Mutex::new(Vec::with_capacity(jobs.len()));
    thread::scope(|s| {
        for _ in 0..4 {
            s.spawn(|| {
                while let Some(&(site, x, z, yaw)) = jobs.get(next.fetch_add(1, Ordering::Relaxed))
                {
                    let outcome = ride_start_map(bike.clone(), x, z, yaw, throttle, dt);
                    out.lock()
                        .expect("ride collector mutex poisoned")
                        .push((site, outcome));
                }
            });
        }
    });
    let mut results = out.into_inner().expect("ride collector mutex poisoned");
    results.sort_by_key(|(site, _)| *site);
    results
}

fn judge_motorcycle_batch(bench: &mut Bench, throttle: f64, pct: u32) {
    let dt = tick();
    let results = run_motorcycle_batch(throttle, dt);
    let mut distances: Vec<f64> = results.iter().map(|(_, r)| r.dist).collect();
    let falls = results.iter().filter(|(_, r)| r.fell).count();
    let over_10m = results.iter().filter(|(_, r)| r.dist > 10.).count();
    distances.sort_by(f64::total_cmp);
    let median = 0.5 * (distances[5] + distances[6]);

    bench
        .within(
            &format!("motorcycle falls out of 12 rides at {pct}% throttle on Divide start map"),
            "falls",
            falls as f64,
            0. ..=1.,
        )
        .gap(
            "oxel-vehicle: motorcycle falls on 3 of 12 rough start-map rides (pre-slice-2 tyres and low-speed traction)",
        );
    bench
        .within(
            &format!("motorcycle median distance in 14 s at {pct}% throttle"),
            "m",
            median,
            25. ..=140.,
        )
        .gap("oxel-vehicle: motorcycle stalls or digs in on rough ProvingGround crests");
    bench
        .within(
            &format!("motorcycle rides reaching beyond 10 m at {pct}% throttle (of 12)"),
            "rides",
            over_10m as f64,
            10. ..=12.,
        )
        .gap("oxel-vehicle: most motorcycle rides stall within 10 m on rough ProvingGround crests");
    bench.curve(
        &format!("motorcycle 14 s distance by site, {pct}% throttle"),
        ["site", "distance m"],
        results.iter().map(|&(site, r)| [site as f64, r.dist]),
    );
    bench.curve(
        &format!("motorcycle max wheel sinkage by site, {pct}% throttle"),
        ["site", "sinkage m"],
        results
            .iter()
            .map(|&(site, r)| [site as f64, r.front_sink_max.max(r.rear_sink_max)]),
    );
    bench.curve(
        &format!("motorcycle stuck cause code by site (0=clear,1=fell,2=buried,3=bellied,4=no-drive), {pct}% throttle"),
        ["site", "cause"],
        results
            .iter()
            .map(|&(site, r)| [site as f64, r.cause_code()]),
    );
    bench.curve(
        &format!("motorcycle tail rear-rim vs forward speed by site, {pct}% throttle"),
        ["forward m/s", "rear rim m/s"],
        results.iter().map(|&(_, r)| [r.end_speed, r.rear_rim_end]),
    );
}

fn rough_start_map_60(bench: &mut Bench) {
    judge_motorcycle_batch(bench, 0.6, 60);
}

fn rough_start_map_30(bench: &mut Bench) {
    judge_motorcycle_batch(bench, 0.3, 30);
}

fn rough_start_map_cars(bench: &mut Bench) {
    let dt = tick();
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
                let outcome = ride_start_map(build, 6., 0., 0., 0.6, dt);
                others.lock().expect("other vehicles mutex poisoned").push((
                    name,
                    outcome.dist,
                    outcome.fell,
                ));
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

#[cfg(test)]
mod tests {
    use super::*;

    /// Run all 24 motorcycle rides and print a per-ride diagnostic table of
    /// what a rider sees on each stuck ride.
    #[test]
    #[ignore = "slow 24-ride diagnostic (~6 min); run with --ignored --nocapture"]
    fn diagnose_motorcycle_24() {
        let dt = tick();
        println!(
            "{:<4} {:>4} {:>6} {:>4} {:>5} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>6} {:>5} {:>4} {:>5} {:>4} {:<16}",
            "site",
            "gas%",
            "dist",
            "fell",
            "at_s",
            "vmax",
            "vend",
            "fsink",
            "rsink",
            "ch_s",
            "rim_v",
            "trq",
            "tract",
            "rload",
            "rgrd",
            "rpm",
            "ease",
            "cause"
        );
        for (throttle, pct) in [(0.6, 60_u32), (0.3, 30_u32)] {
            for (site, r) in run_motorcycle_batch(throttle, dt) {
                let at_s = r
                    .fell_at
                    .map_or_else(|| "-".to_string(), |t| format!("{t:.1}"));
                println!(
                    "{site:<4} {pct:>4} {:>6.2} {:>4} {at_s:>5} {:>6.2} {:>6.2} {:>6.3} {:>6.3} {:>6.2} {:>6.2} {:>6.1} {:>6.0} {:>5.0} {:>4.2} {:>5.0} {:>4.2} {:<16} mat={} g={} lean={:.0}",
                    r.dist,
                    if r.fell { "Y" } else { "N" },
                    r.max_speed,
                    r.end_speed,
                    r.front_sink_max,
                    r.rear_sink_max,
                    r.chassis_ground_s,
                    r.rear_rim_end,
                    r.rear_torque_end,
                    r.rear_tract_end,
                    r.rear_load_end,
                    r.rear_grounded_frac,
                    r.rpm_end,
                    r.eased_end,
                    r.cause(),
                    r.material_end,
                    r.gear_end,
                    r.lean_max_deg,
                );
            }
        }
    }
}
