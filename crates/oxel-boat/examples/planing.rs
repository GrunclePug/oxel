//! A steady tow and a self-propelled run with the same engine mass and ballast.
//!
//! `cargo run --profile play --locked -p oxel-boat --example planing` writes CSV.
//! Append `-- --flat` to disable the boat's own waves in both trials.
//! All lengths in metres. Draught is measured at the transom keel below still water.
//! The gauge instead samples the deepest station relative to its local surface.
//! Wet length counts stations with a wet keel (0.4 m each), measured along the hull.
//! Average the final quarter of 24 s at 120 Hz. The last two columns are
//! peak-to-peak excursions over that window, to distinguish an oscillating
//! boat from a steady one. A speed controller moves only the throttle.
//!
//! D. Savitsky, Hydrodynamic Design of Planing Hulls, Marine Technology 1(4),
//! 71–95 (1964), <https://doi.org/10.5957/mt1.1964.1.4.71>. Table 2 assumes the thrust
//! and friction lines pass through the centre of gravity. The tow most nearly
//! matches this. On power the propellers, legs and air have their own moments.
//! The aft half has constant chine beam and 12–13° deadrise. Use the
//! midships section as the prism as most of the wetted run is aft.
//! The real keel starts rising at 60% of hull length, so a longer wetted keel
//! is an extrapolation of the straight run.
use glam::DVec3;
use oxel_boat::{
    Boat, Controls,
    body::{Body, Sea},
    designs::FIRST,
    foil::RHO,
    hull::Wet,
    tow::Tank,
};
use oxel_ground::{
    Location,
    systems::params::{Order, Value},
};
use std::f64::consts::TAU;

const RATE: usize = 120;
const STEP: f64 = 1. / RATE as f64;
const SECONDS: usize = 24;
const TARGETS: [f64; 3] = [40., 60., 85.];

fn launch() -> Boat {
    let mut boat = Boat::landing_craft(Location::ZERO, 0.);
    let order = Order::Set("engine/total power".into(), Value::Number(2.2e6));
    let faults = order.obey(&mut boat);
    assert!(faults.is_empty(), "{faults:?}");
    boat.place(Location::ZERO, 0.);
    boat
}

fn root(mut lo: f64, mut hi: f64, f: impl Fn(f64) -> f64) -> f64 {
    assert!(f(lo) <= 0. && f(hi) >= 0.);
    for _ in 0..52 {
        let mid = (lo + hi) * 0.5;
        if f(mid) < 0. {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    (lo + hi) * 0.5
}

fn savitsky(cv2: f64, lift: f64, lcg: f64, beam: f64, beta: f64) -> [f64; 3] {
    // Figs. 10–11. Both angles in the lift fit are in degrees.
    let flat = root(0., 1., |c| c - 0.0065 * beta * c.powf(0.6) - lift);
    // Eq. 28. Place the normal resultant under the centre of gravity.
    let lambda = root(0.01, 4., |l| {
        l * beam * (0.75 - 1. / (5.21 * cv2 / (l * l) + 2.39)) - lcg
    });
    let trim = (flat / (0.012 * lambda.sqrt() + 0.0055 * lambda.powf(2.5) / cv2)).powf(1. / 1.1);
    assert!((2.0..=15.).contains(&trim) && (0.6..=13.).contains(&cv2.sqrt()));
    // Eqs. 3–4. The mean wetted length is halfway between chine and keel.
    let angle = trim.to_radians();
    let keel = beam * (lambda + beta.to_radians().tan() / (TAU * angle.tan()));
    [keel * angle.sin(), trim, keel]
}

#[derive(Default)]
struct Run {
    sums: [f64; 5],
    range: Option<[(f64, f64); 2]>,
    count: usize,
}

impl Run {
    fn sample(&mut self, body: &Body, centre: DVec3, wet: &Wet) {
        let speed = 3.6 * body.velocity.x.hypot(body.velocity.z);
        let trim = (body.turn * DVec3::Z).y.asin().to_degrees();
        let draft = (body.turn * centre).y - body.at.y;
        for (sum, value) in self
            .sums
            .iter_mut()
            .zip([speed, draft, trim, wet.keel, wet.draught])
        {
            *sum += value;
        }
        let range = self.range.get_or_insert([(speed, speed), (trim, trim)]);
        for ((min, max), value) in range.iter_mut().zip([speed, trim]) {
            *min = min.min(value);
            *max = max.max(value);
        }
        self.count += 1;
    }
    fn print(&self, name: &str, target: f64) {
        let [speed, draft, trim, keel, gauge] = self.sums.map(|v| v / self.count as f64);
        let [dv, dt] = self.range.expect("samples").map(|(min, max)| max - min);
        println!(
            "{name},{target},{speed:.4},{draft:.5},{trim:.4},{keel:.4},{gauge:.5},{dv:.4},{dt:.4}"
        );
    }
}

fn main() {
    let flat = std::env::args().skip(1).any(|arg| arg == "--flat");
    // Table 2, p. 90. Chart readings are rounded. The equations give 2.27°.
    let [_, trim, _] = savitsky(3.18_f64.powi(2), 0.069, 29., 14., 10.);
    assert!((trim - 2.23).abs() < 0.05);
    let v = launch().vessel;
    let (mass, centre) = (v.mass(), v.centre);
    eprintln!(
        "{:.1} kg, CG {:.4} m forward, {:.4} m up",
        mass, centre.z, centre.y
    );
    let mut tank = Tank {
        hull: v.hull,
        mass,
        centre,
        gyration: [v.body.inertia.x, v.body.inertia.z].map(|i| (i / mass).sqrt()),
        sea: Sea::default(),
        patch: (!flat).then_some(128),
        step: STEP,
    };
    println!("run,target_kmh,kmh,draught_m,trim_deg,keel_m,gauge_m,speed_span_kmh,trim_span_deg");
    for target in TARGETS {
        let speed = target / 3.6;
        let cv2 = speed * speed / (v.body.gravity * FIRST.beam);
        let lift = mass * v.body.gravity / (0.5 * RHO * (speed * FIRST.beam).powi(2));
        let [draft, trim, keel] = savitsky(cv2, lift, centre.z, FIRST.beam, FIRST.deadrise[1]);
        println!("Savitsky,{target},{target},{draft:.5},{trim:.4},{keel:.4},,,");
        let mut tow = Run::default();
        tank.run(speed, SECONDS as f64, &v.body, |time, body, wet, _| {
            if time >= 0.75 * SECONDS as f64 {
                tow.sample(body, centre, wet);
            }
        });
        tow.print("tow", target);
    }
    for target in TARGETS {
        let mut boat = launch();
        let tuning = boat.tuning().clone();
        let v = &mut boat.vessel;
        if flat {
            v.patch = None;
        }
        let mut run = Run::default();
        let mut lever = 0.4;
        for i in 0..SECONDS * RATE {
            let error = target / 3.6 - v.body.velocity.x.hypot(v.body.velocity.z);
            let throttle = (lever + 0.12 * error).clamp(0.1, 1.);
            if throttle > 0.1 && throttle < 1. {
                lever += 0.06 * STEP * error;
            }
            tuning.steer(
                v,
                Controls {
                    throttle,
                    ..Controls::default()
                },
                STEP,
            );
            v.step(&Sea::default(), STEP);
            if i >= 3 * SECONDS * RATE / 4 {
                run.sample(&v.body, v.centre, &v.wet);
            }
        }
        run.print("powered", target);
    }
}
