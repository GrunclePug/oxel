use super::*;
use std::cell::RefCell;
use std::time::Instant;

#[derive(Clone, Debug, Default)]
pub struct Stats {
    pub forecast_ms: f64,
    pub construction_ms: f64,
    pub qp_ms: f64,
    qp_construction_ms: f64,
    pub search_ms: f64,
    pub outer: usize,
    pub sweeps: usize,
    pub trials: usize,
    pub rows: usize,
    pub initial: (f64, usize, String),
    pub final_residual: (f64, usize, String),
    pub qp_max: f64,
    pub qp_last: f64,
    pub exit: String,
    pub capture: String,
    pub iterations: Vec<String>,
    pub infeasible_subproblems: usize,
    pub prefix: (f64, usize, String),
}

thread_local! {
    static STATS: RefCell<Stats> = RefCell::new(Stats::default());
    static REFERENCE: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    static CONIC: std::cell::Cell<Option<f64>> = const { std::cell::Cell::new(Some(0.000001)) };
}

pub fn use_reference(value: bool) {
    REFERENCE.set(value);
}

pub fn use_conic(value: Option<f64>) {
    CONIC.set(value);
}
pub(crate) fn conic_weight() -> Option<f64> {
    CONIC.get()
}
pub(super) fn trial_residual(value: f64) {
    STATS.with_borrow_mut(|s| s.iterations.push(format!("trial {value:.12}")));
}
pub(super) fn convex_exit(reason: &str) {
    STATS.with_borrow_mut(|s| {
        s.infeasible_subproblems += 1;
        s.iterations.push(reason.to_owned());
    });
}

pub(super) fn reference_enabled() -> bool {
    REFERENCE.get()
}

#[expect(clippy::disallowed_methods, reason = "test-only instrumentation")]
pub fn now() -> Instant {
    Instant::now()
}

pub(super) fn begin_qp() -> Instant {
    STATS.with_borrow_mut(|s| s.qp_construction_ms = 0.0);
    now()
}

pub fn reset() {
    STATS.with_borrow_mut(|s| *s = Stats::default());
}

pub fn take() -> Stats {
    STATS.with_borrow_mut(std::mem::take)
}

pub(super) fn forecast(start: Instant, p: &[[f64; DOF]], f: &[Input], old: Response) {
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    // One row for the previous response, then one for each seed and
    // forecast input. Decimal f64 strings round trip exactly.
    let mut out = String::new();
    let mut row = |values: &[f64]| {
        for value in values {
            out.push_str(&value.to_string());
            out.push(' ');
        }
        out.push('\n');
    };
    let mut values = Vec::new();
    values.extend(old.root.to_array());
    for endpoint in old.endpoints {
        values.extend(endpoint.to_array());
    }
    values.extend(old.pitch);
    values.extend(old.lateral);
    row(&values);
    for (p, f) in p.iter().zip(f) {
        let mut v = p.to_vec();
        v.extend(f.origin.to_array());
        v.extend(f.rotation.to_array());
        v.push(f.scale);
        for leg in f.legs {
            v.extend([leg.upper, leg.length, leg.flex]);
            v.extend(leg.hip);
            v.extend(leg.ankle);
            v.extend(leg.sole);
        }
        v.extend(f.weights);
        v.extend(f.heights);
        for n in f.normals {
            v.extend(n.to_array());
        }
        for t in f.tilt {
            v.extend(t.to_array());
        }
        row(&v);
    }
    STATS.with_borrow_mut(|s| {
        s.forecast_ms = ms;
        s.capture = out;
    });
}

fn worst(p: &[[f64; DOF]], inputs: &[Input], mut old: Response) -> (f64, usize, String) {
    let mut worst = (0.0_f64, 0, String::from("none"));
    for (tick, (&p, f)) in p.iter().zip(inputs).enumerate() {
        let g = response(p, f);
        for (i, value) in local(p, f, g).into_iter().enumerate() {
            if value > worst.0 {
                let name = match i {
                    0..=1 => "pelvis",
                    2..=3 => "unused-axis",
                    26..=27 => "differential-motion",
                    _ => match (i - 4) % 11 {
                        0..=1 => "flex-domain",
                        2 => "forward-knee",
                        3..=8 => "swing-limit",
                        _ => "sole-support",
                    },
                };
                worst = (value, tick, format!("{name}/{i}"));
            }
        }
        for (i, value) in edge(g, f, old).into_iter().enumerate() {
            if value > worst.0 {
                let name = match i {
                    0 => "root-motion",
                    1 | 3 => "sole-motion",
                    _ => "knee-motion",
                };
                worst = (value, tick, format!("{name}/{i}"));
            }
        }
        old = g;
    }
    worst
}

pub(super) fn initial(p: &[[f64; DOF]], f: &[Input], old: Response) {
    STATS.with_borrow_mut(|s| s.initial = worst(p, f, old));
}

pub(super) fn prefix(p: &[[f64; DOF]], f: &[Input], old: Response) {
    STATS.with_borrow_mut(|s| s.prefix = worst(p, f, old));
}

pub(super) fn constructed(start: Instant, rows: usize) {
    let elapsed = start.elapsed().as_secs_f64() * 1000.0;
    STATS.with_borrow_mut(|s| {
        s.construction_ms += elapsed;
        s.qp_construction_ms += elapsed;
        s.outer += 1;
        s.rows += rows;
    });
}

pub(super) fn qp(start: Instant, residual: f64) {
    STATS.with_borrow_mut(|s| {
        s.qp_ms += (start.elapsed().as_secs_f64() * 1000.0 - s.qp_construction_ms).max(0.0);
        s.qp_max = s.qp_max.max(residual);
        s.qp_last = residual;
        s.iterations.push(format!("{} qp {residual:.12}", s.outer));
    });
}

pub(super) fn iteration(p: &[[f64; DOF]], f: &[Input], old: Response) {
    STATS.with_borrow_mut(|s| s.iterations.push(format!("before {:?}", worst(p, f, old))));
}

pub(super) fn searched(
    start: Instant,
    largest: f64,
    rate: f64,
    accepted: bool,
    p: &[[f64; DOF]],
    f: &[Input],
    old: Response,
) {
    let ms = start.elapsed().as_secs_f64() * 1000.0;
    STATS.with_borrow_mut(|s| {
        s.search_ms += ms;
        s.iterations.push(format!(
            "step {largest:.12} rate {rate} accepted {accepted} after {:?}",
            worst(p, f, old)
        ));
    });
}

pub(super) fn sweep() {
    STATS.with_borrow_mut(|s| s.sweeps += 1);
}

pub(super) fn trial() {
    STATS.with_borrow_mut(|s| s.trials += 1);
}

pub(super) fn finish(reason: &str, p: &[[f64; DOF]], f: &[Input], old: Response) {
    STATS.with_borrow_mut(|s| {
        if s.exit.is_empty() {
            s.exit = reason.to_owned();
            s.final_residual = worst(p, f, old);
        }
    });
}

/// Reproduces a captured solver call without any physics or animation
/// sampling. The capture includes the exact previous response and seed.
pub fn replay(capture: &str) -> (Vec<[f64; DOF]>, f64) {
    let numbers: Vec<f64> = capture
        .split_whitespace()
        .map(|s| s.parse().unwrap())
        .collect();
    let mut values = numbers.into_iter();
    let mut next = || values.next().unwrap();
    let old = Response {
        root: DVec3::new(next(), next(), next()),
        endpoints: std::array::from_fn(|_| DVec3::new(next(), next(), next())),
        pitch: std::array::from_fn(|_| next()),
        lateral: std::array::from_fn(|_| next()),
    };
    let mut p = Vec::new();
    let mut inputs = Vec::new();
    for _ in 0..capture.lines().count() - 1 {
        p.push(std::array::from_fn(|_| next()));
        let origin = DVec3::new(next(), next(), next());
        let rotation = DQuat::from_array(std::array::from_fn(|_| next()));
        let scale = next();
        let legs = std::array::from_fn(|_| LegReach {
            axis: [0.0, -1.0, 0.0],
            inactive_bias: [0.0; 3],
            upper: next(),
            length: next(),
            flex: next(),
            hip: std::array::from_fn(|_| next()),
            ankle: std::array::from_fn(|_| next()),
            sole: std::array::from_fn(|_| next()),
        });
        let weights = std::array::from_fn(|_| next());
        let heights = std::array::from_fn(|_| next());
        let normals = std::array::from_fn(|_| DVec3::new(next(), next(), next()));
        let tilt = std::array::from_fn(|_| DQuat::from_array(std::array::from_fn(|_| next())));
        inputs.push(Input {
            origin,
            rotation,
            scale,
            legs,
            weights,
            heights,
            normals,
            tilt,
            geometry: std::array::from_fn(|i| LegGeometry::new(legs[i], tilt[i])),
            contacts: true,
            motion_bound: 0.026,
            metric: None,
        });
    }
    plan(p, &inputs, old, &mut 0, u32::MAX)
}
