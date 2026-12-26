//! Drive the pickup over uniform beds and print what a driver would feel.
//! `cargo run --release -p oxel-ground --example drive_bench [surface filter | behave]`
//! Runs one world at a time. Keep a memory cap on long runs, e.g.
//! `systemd-run --user --scope -p MemoryMax=4G -p MemorySwapMax=0 <bench>`.
use oxel_ground::{Controls, Domain, Location, Material, TestBed, TyreKind};

const DT: f64 = 1. / 60.;

#[derive(Clone, Copy)]
struct Surface {
    name: &'static str,
    bed: TestBed,
    tyre: TyreKind,
    /// Steepest bed in degrees that stands without flowing (static repose).
    repose: f64,
}

fn surfaces() -> Vec<Surface> {
    let b = |material, depth, moisture, snow_density| TestBed {
        material,
        depth,
        moisture,
        snow_density,
        step_z: f64::INFINITY,
        ..Default::default()
    };
    vec![
        Surface {
            name: "asphalt",
            bed: b(Material::Asphalt, 0., 0., 0.),
            tyre: TyreKind::AllTerrain,
            repose: 90.,
        },
        Surface {
            name: "gravel",
            bed: b(Material::Gravel, 0.25, 0.1, 0.),
            tyre: TyreKind::AllTerrain,
            repose: 37.,
        },
        Surface {
            name: "dry sand",
            bed: b(Material::Sand, 0.6, 0.03, 0.),
            tyre: TyreKind::AllTerrain,
            repose: 30.,
        },
        Surface {
            name: "moist dirt",
            bed: b(Material::Dirt, 0.5, 0.35, 0.),
            tyre: TyreKind::AllTerrain,
            repose: 40.,
        },
        Surface {
            name: "wet mud",
            bed: b(Material::Mud, 0.8, 0.9, 0.),
            tyre: TyreKind::Mud,
            repose: 8.,
        },
        Surface {
            name: "fresh snow",
            bed: b(Material::Snow, 0.3, 0., 100.),
            tyre: TyreKind::AllTerrain,
            repose: 40.,
        },
        Surface {
            name: "packed snow",
            bed: TestBed {
                snow_bond: 1.,
                ..b(Material::Snow, 0.1, 0., 450.)
            },
            tyre: TyreKind::AllTerrain,
            repose: 40.,
        },
    ]
}

fn forward(q: [f64; 4]) -> [f64; 3] {
    let [x, y, z, w] = q;
    [
        2. * (x * z + w * y),
        2. * (y * z - w * x),
        1. - 2. * (x * x + y * y),
    ]
}
fn up(q: [f64; 4]) -> [f64; 3] {
    let [x, y, z, w] = q;
    [
        2. * (x * y - w * z),
        1. - 2. * (x * x + z * z),
        2. * (y * z + w * x),
    ]
}
fn dot(a: [f64; 3], b: [f64; 3]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
fn pos(d: &Domain) -> [f64; 3] {
    d.pose().position.relative_to(Location::ZERO)
}
fn vfwd(d: &Domain) -> f64 {
    let p = d.pose();
    dot(p.velocity, forward(p.orientation))
}

struct Car {
    d: Domain,
    c: Controls,
    t: f64,
}
impl Car {
    fn new(s: &Surface, bed: TestBed) -> Self {
        let mut car = Self {
            d: Domain::on_test_bed(bed),
            c: Controls {
                tyre: s.tyre,
                ..Default::default()
            },
            t: 0.,
        };
        car.run(1.0, |c, _| {
            c.brake = true;
            c.throttle = 0.;
        });
        car.c.brake = false;
        car.t = 0.;
        car
    }
    fn tick(&mut self) {
        self.d.step(DT, self.c);
        self.t += DT;
    }
    fn run(&mut self, secs: f64, mut f: impl FnMut(&mut Controls, &Domain)) {
        let n = (secs / DT).round() as usize;
        for _ in 0..n {
            f(&mut self.c, &self.d);
            self.tick();
        }
    }
    /// Simple cruise control toward a signed forward speed.
    fn hold(&mut self, target: f64) {
        let v = vfwd(&self.d);
        self.c.brake = false;
        self.c.throttle = (0.6 * (target - v) + 0.15 * target.signum()).clamp(-1., 1.);
    }
}

#[derive(Default, Debug, Clone)]
struct Row {
    t10: Option<f64>,
    top: f64,
    brake10: Option<f64>,
    rut1: f64,
    rut5: f64,
    berm5: f64,
    slip: f64,
    cruise: f64,
    climb: f64,
    lat_g: f64,
    coast: Option<f64>,
}

fn accel_brake(s: &Surface) -> (Option<f64>, f64, Option<f64>) {
    let mut car = Car::new(s, s.bed);
    let mut t10 = None;
    car.c.throttle = 1.;
    while car.t < 15. {
        car.tick();
        if t10.is_none() && vfwd(&car.d) >= 10. {
            t10 = Some(car.t);
        }
    }
    let top = vfwd(&car.d);
    if top < 10. {
        return (t10, top, None);
    }
    // Settle to 10 m/s, which takes more than 6 s from top speed on snow, then
    // full brakes.
    while vfwd(&car.d) > 10.5 && car.t < 45. {
        car.hold(10.);
        car.tick();
    }
    for _ in 0..(6. / DT) as usize {
        car.hold(10.);
        car.tick();
    }
    let start = pos(&car.d);
    let v0 = vfwd(&car.d);
    car.c = Controls {
        brake: true,
        throttle: 0.,
        ..car.c
    };
    for _ in 0..(20. / DT) as usize {
        car.tick();
        if vfwd(&car.d) < 0.05 {
            break;
        }
    }
    let end = pos(&car.d);
    // Scale to exactly 10 m/s with v² ∝ distance.
    let dist = (end[0] - start[0]).hypot(end[2] - start[2]) * (10. / v0).powi(2);
    (t10, top, Some(dist))
}

fn coast(s: &Surface) -> Option<f64> {
    let mut car = Car::new(s, s.bed);
    for _ in 0..(12. / DT) as usize {
        car.hold(10.);
        car.tick();
    }
    let v0 = vfwd(&car.d);
    if v0 < 9. {
        return None;
    }
    let start = pos(&car.d);
    car.c.throttle = 0.;
    for _ in 0..(90. / DT) as usize {
        car.tick();
        if vfwd(&car.d) < 0.3 {
            break;
        }
    }
    let end = pos(&car.d);
    Some((end[0] - start[0]).hypot(end[2] - start[2]) * (10. / v0).powi(2))
}

/// Mean |slip| over the four wheels while holding `v`.
fn cruise(s: &Surface, v: f64) -> (f64, f64) {
    let mut car = Car::new(s, s.bed);
    for _ in 0..(10. / DT) as usize {
        car.hold(v);
        car.tick();
    }
    let mut sum = 0.;
    let mut n = 0_f64;
    let mut speed = 0.;
    for _ in 0..(4. / DT) as usize {
        car.hold(v);
        car.tick();
        for w in car.d.pose().wheels {
            if w.grounded {
                sum += w.slip.abs();
                n += 1.;
            }
        }
        speed += vfwd(&car.d);
    }
    (sum / n.max(1.), speed / (4. / DT))
}

/// Depth below the virgin surface and berm height above it across both
/// left tracks at z, measured on the bed relative to x=±4 m.
fn rut_at(d: &Domain, z: f64) -> (f64, f64) {
    let h = |x: f64| d.sample(Location::new(x, 0., z)).height;
    let reference = 0.5 * (h(-4.) + h(4.));
    let mut low = f64::INFINITY;
    let mut high = f64::NEG_INFINITY;
    for k in 0..=60 {
        let x = -1.5 + 3. * k as f64 / 60.;
        let y = h(x) - reference;
        low = low.min(y);
        high = high.max(y);
    }
    (-low, high)
}

fn ruts(s: &Surface) -> (f64, f64, f64) {
    let mut car = Car::new(s, s.bed);
    let mut one = 0.;
    for pass in 0..5 {
        let dir = if pass % 2 == 0 { 1. } else { -1. };
        let goal = if pass % 2 == 0 { 22. } else { -2. };
        let mut guard = 0;
        while (pos(&car.d)[2] - goal) * dir < 0. && guard < (40. / DT) as usize {
            car.hold(4. * dir);
            car.tick();
            guard += 1;
        }
        car.c.throttle = 0.;
        car.c.brake = true;
        car.run(1.5, |_, _| {});
        car.c.brake = false;
        if pass == 0 {
            one = rut_at(&car.d, 10.).0;
        }
    }
    let (five, berm) = rut_at(&car.d, 10.);
    (one, five, berm)
}

fn climb(s: &Surface) -> f64 {
    let mut best = 0.;
    for deg in [5., 10., 15., 20., 25., 30., 35., 40., 45.] {
        if deg > s.repose {
            break;
        }
        let bed = TestBed {
            grade: f64::tan(f64::to_radians(deg)),
            ..s.bed
        };
        let mut car = Car::new(s, bed);
        car.c = Controls {
            throttle: 1.,
            low_gear: true,
            diff_lock: true,
            four_wheel_drive: true,
            ..car.c
        };
        let z0 = pos(&car.d)[2];
        car.run(12., |_, _| {});
        if pos(&car.d)[2] - z0 >= 8. {
            best = deg;
        } else {
            break;
        }
    }
    best
}

fn lateral(s: &Surface) -> f64 {
    let mut car = Car::new(s, s.bed);
    car.c.steer = 0.4;
    let mut best: f64 = 0.;
    let mut window = Vec::new();
    let mut target = 2.;
    let mut last = (0., 1.);
    while car.t < 30. {
        target += 0.4 * DT;
        car.hold(target);
        car.c.steer = 0.4;
        car.tick();
        let p = car.d.pose();
        // Curvature of the path. The yaw rate would count a spin as grip.
        let (x, z) = (p.velocity[0], p.velocity[2]);
        let turn = (last.1 * x - last.0 * z).atan2(last.0 * x + last.1 * z);
        last = (x, z);
        window.push(x.hypot(z) * turn.abs() / DT / 9.81);
        if window.len() > 30 {
            window.remove(0);
            best = best.max(window.iter().sum::<f64>() / window.len() as f64);
        }
        if dot(up(p.orientation), [0., 1., 0.]) < 0.5 {
            break;
        }
    }
    best
}

fn surface(name: &str) -> Surface {
    surfaces()
        .into_iter()
        .find(|s| s.name == name)
        .expect("a surface of the list")
}
fn wheel_line(d: &Domain) -> String {
    let p = d.pose();
    let w = |i: usize| p.wheels[i];
    format!(
        "loads {:.0}/{:.0}/{:.0}/{:.0} N slip {:.2}/{:.2}/{:.2}/{:.2} sink {:.3}/{:.3}/{:.3}/{:.3} m",
        w(0).load,
        w(1).load,
        w(2).load,
        w(3).load,
        w(0).slip,
        w(1).slip,
        w(2).slip,
        w(3).slip,
        w(0).sinkage,
        w(1).sinkage,
        w(2).sinkage,
        w(3).sinkage
    )
}
/// Lowest bed under the rear axle relative to the virgin bed, in metres.
fn dug(d: &Domain, z: f64, reference: f64) -> f64 {
    let mut low = f64::INFINITY;
    for k in 0..=40 {
        let x = -1.2 + 2.4 * k as f64 / 40.;
        low = low.min(d.sample(Location::new(x, 0., z)).height);
    }
    reference - low
}

fn behaviours() {
    {
        let jobs: Vec<Box<dyn FnOnce() -> String>> = vec![
            // Sustained wheelspin: rear-drive full throttle on a grade it cannot climb.
            Box::new(|| {
                let mut out = String::new();
                for (name, deg) in [("dry sand", 24.), ("wet mud", 7.), ("moist dirt", 32.)] {
                    let s = surface(name);
                    let bed = TestBed {
                        grade: f64::tan(f64::to_radians(deg)),
                        ..s.bed
                    };
                    let mut car = Car::new(&s, bed);
                    let z = pos(&car.d)[2] - 1.32;
                    let reference = car.d.sample(Location::new(4., 0., z)).height;
                    car.c = Controls {
                        throttle: 1.,
                        four_wheel_drive: false,
                        ..car.c
                    };
                    for t in [2., 4., 8.] {
                        car.run(if t == 2. { 2. } else { t / 2. }, |_, _| {});
                        out += &format!(
                            "dig {name} {deg}° 2WD t={t:.0}s: moved {:.2} m, hole {:.3} m; {}\n",
                            pos(&car.d)[2] - z - 1.32,
                            dug(&car.d, z, reference),
                            wheel_line(&car.d)
                        );
                    }
                    // Recovery: 4L, both lockers.
                    car.c = Controls {
                        throttle: 1.,
                        four_wheel_drive: true,
                        low_gear: true,
                        diff_lock: true,
                        ..car.c
                    };
                    let before = pos(&car.d)[2];
                    car.run(8., |_, _| {});
                    out += &format!(
                        "  recover 4L+locks 8 s: moved {:.2} m\n",
                        pos(&car.d)[2] - before
                    );
                }
                out
            }),
            // Flat deep mud and sand: can 2WD high range bog itself, and 4L get out?
            Box::new(|| {
                let mut out = String::new();
                for name in ["wet mud", "dry sand"] {
                    let s = surface(name);
                    let mut car = Car::new(&s, s.bed);
                    car.c = Controls {
                        throttle: 1.,
                        four_wheel_drive: false,
                        tyre: TyreKind::Highway,
                        ..car.c
                    };
                    car.run(6., |_, _| {});
                    out += &format!(
                        "flat {name} 2WD highway tyres 6 s: v {:.2} m/s z {:.1} m; {}\n",
                        vfwd(&car.d),
                        pos(&car.d)[2],
                        wheel_line(&car.d)
                    );
                }
                out
            }),
            // Rest: parked on flat and on slopes with the brake.
            Box::new(|| {
                let mut out = String::new();
                for (name, deg) in [
                    ("asphalt", 0.),
                    ("moist dirt", 0.),
                    ("wet mud", 0.),
                    ("asphalt", 20.),
                    ("moist dirt", 20.),
                    ("dry sand", 20.),
                    ("dry sand", 29.),
                    ("packed snow", 15.),
                ] {
                    let s = surface(name);
                    let bed = TestBed {
                        grade: f64::tan(f64::to_radians(deg)),
                        ..s.bed
                    };
                    let mut car = Car::new(&s, bed);
                    car.c.brake = true;
                    car.run(2., |_, _| {});
                    let p0 = pos(&car.d);
                    let mut vmax: f64 = 0.;
                    let mut wmax: f64 = 0.;
                    let mut lmax: f64 = 0.;
                    let mut lmin = f64::INFINITY;
                    for _ in 0..(10. / DT) as usize {
                        car.tick();
                        let p = car.d.pose();
                        vmax = vmax.max(p.velocity.iter().map(|v| v * v).sum::<f64>().sqrt());
                        wmax =
                            wmax.max(p.angular_velocity.iter().map(|v| v * v).sum::<f64>().sqrt());
                        let l = p.wheels[0].load;
                        lmax = lmax.max(l);
                        lmin = lmin.min(l);
                    }
                    let p1 = pos(&car.d);
                    out += &format!(
                        "park {name} {deg}°: drift {:.3} m in 10 s, |v|max {:.4} m/s |ω|max {:.4} rad/s, FL load {:.0}..{:.0} N\n",
                        ((p1[0] - p0[0]).powi(2)
                            + (p1[1] - p0[1]).powi(2)
                            + (p1[2] - p0[2]).powi(2))
                        .sqrt(),
                        vmax,
                        wmax,
                        lmin,
                        lmax
                    );
                }
                out
            }),
            // A 10 cm step and the same as a ramp, at 3 m/s.
            Box::new(|| {
                let mut out = String::new();
                for (name, step) in [("asphalt", 0.10), ("moist dirt", 0.10), ("asphalt", 0.25)] {
                    let s = surface(name);
                    let bed = TestBed {
                        step_z: 6.,
                        step,
                        ..s.bed
                    };
                    let mut car = Car::new(&s, bed);
                    let mut peak: f64 = 0.;
                    let mut vy: f64 = 0.;
                    let mut stalled = 0.;
                    let mut last = car.d.pose().velocity[1];
                    let mut jerk: f64 = 0.;
                    while car.t < 8. {
                        car.hold(3.);
                        car.tick();
                        let p = car.d.pose();
                        peak = peak.max(p.wheels.iter().map(|w| w.load).fold(0., f64::max));
                        vy = vy.max(p.velocity[1].abs());
                        jerk = jerk.max((p.velocity[1] - last).abs() / DT / 9.81);
                        last = p.velocity[1];
                        if vfwd(&car.d) < 0.5 {
                            stalled += DT;
                        }
                    }
                    out += &format!(
                        "step {name} {:.0} cm at 3 m/s: peak wheel load {:.0} N (static ~4000), peak vertical accel {:.1} g, |vy|max {:.2}, z {:.1} m, slow {:.1} s\n",
                        step * 100.,
                        peak,
                        jerk,
                        vy,
                        pos(&car.d)[2],
                        stalled
                    );
                }
                out
            }),
            // Water over firm dirt.
            Box::new(|| {
                let mut out = String::new();
                for depth in [0.3, 0.6, 1.0] {
                    let s = surface("moist dirt");
                    let bed = TestBed {
                        water: depth,
                        ..s.bed
                    };
                    let mut car = Car::new(&s, bed);
                    let dry = 4. * 4000.;
                    let rest: f64 = car.d.pose().wheels.iter().map(|w| w.load).sum();
                    car.c.throttle = 0.5;
                    car.run(8., |_, _| {});
                    let v = vfwd(&car.d);
                    let load: f64 = car.d.pose().wheels.iter().map(|w| w.load).sum();
                    out += &format!(
                        "water {depth} m: wheel load at rest {:.0}% of dry, after 8 s half throttle v {:.2} m/s, load {:.0}%\n",
                        100. * rest / dry,
                        v,
                        100. * load / dry
                    );
                }
                out
            }),
            // Upside down on sand: does the roof press into the bed?
            Box::new(|| {
                let s = surface("dry sand");
                let mut car = Car::new(&s, s.bed);
                car.d.roll_over(std::f64::consts::PI, 1.3);
                car.run(6., |_, _| {});
                let p = car.d.pose();
                let h = |x: f64, z: f64| car.d.sample(Location::new(x, 0., z)).height;
                let reference = h(4., 0.);
                let mut low = f64::INFINITY;
                for i in -10..=10 {
                    for k in -10..=10 {
                        low = low.min(h(i as f64 * 0.12, k as f64 * 0.25));
                    }
                }
                format!(
                    "roof on sand: up_y {:.2}, body y {:.2} m, deepest dent {:.3} m, |v| {:.3}\n",
                    up(p.orientation)[1],
                    pos(&car.d)[1],
                    reference - low,
                    p.velocity.iter().map(|v| v * v).sum::<f64>().sqrt()
                )
            }),
        ];
        // One world at a time: each job builds, measures and drops its own.
        for job in jobs {
            print!("{}", job());
        }
    }
}

fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default();
    if filter == "behave" {
        behaviours();
        return;
    }
    let list: Vec<Surface> = surfaces()
        .into_iter()
        .filter(|s| s.name.contains(&filter))
        .collect();
    let f = |x: Option<f64>, p: usize| x.map_or("—".into(), |v| format!("{v:.p$}"));
    println!(
        "| surface | tyre | 0→10 m/s s | v@15 s m/s | 10→0 brake m | rut 1 pass cm | rut 5 passes cm | berm cm | slip @8 m/s | climb ° | lateral g | coast 10→0 m |"
    );
    println!("|---|---|---|---|---|---|---|---|---|---|---|---|");
    // One world at a time, each dropped before the next; rows print as they finish.
    for s in &list {
        let (s, r) = {
            {
                let clock = std::time::Instant::now();
                let lap = |what: &str| {
                    eprintln!("{} {what} {:.0} s", s.name, clock.elapsed().as_secs_f64())
                };
                let (t10, top, brake10) = accel_brake(s);
                lap("accel");
                let (rut1, rut5, berm5) = ruts(s);
                lap("ruts");
                let (slip, speed) = cruise(s, 8.);
                lap("cruise");
                let climb = climb(s);
                lap("climb");
                let lat_g = lateral(s);
                lap("lateral");
                let coast = coast(s);
                lap("coast");
                let row = Row {
                    t10,
                    top,
                    brake10,
                    rut1,
                    rut5,
                    berm5,
                    slip,
                    cruise: speed,
                    climb,
                    lat_g,
                    coast,
                };
                (*s, row)
            }
        };
        println!(
            "| {} | {:?} | {} | {:.1} | {} | {:.1} | {:.1} | {:.1} | {:.3} ({:.1} m/s) | {:.0} | {:.2} | {} |",
            s.name,
            s.tyre,
            f(r.t10, 2),
            r.top,
            f(r.brake10, 1),
            100. * r.rut1,
            100. * r.rut5,
            100. * r.berm5,
            r.slip,
            r.cruise,
            r.climb,
            r.lat_g,
            f(r.coast, 0)
        );
    }
}
