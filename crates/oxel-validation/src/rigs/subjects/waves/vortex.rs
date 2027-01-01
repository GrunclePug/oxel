//! Detached shallow vortex, JFM doi:10.1017/jfm.2020.980, figs. 11–13.
//! Peak azimuthal mean speeds read to about 0.01 m/s from fig. 13a,
//! starting at the 0.30 m/s marker and then every 50 s.
use super::{Alone, Bench, Flow, G, Ladder, Place, SIDE, Time, Water, tick};
const OBSERVED: [[f64; 2]; 3] = [[0., 0.30], [50., 0.27], [100., 0.24]];
const CELL: f64 = 0.20;
const N: usize = 6 * SIDE;
const H: f64 = 0.55;
const R: f64 = 0.95;
const U: f64 = OBSERVED[0][1];
const A: f64 = 0.36;
pub(super) fn vortex(bench: &mut Bench) {
    let cell = CELL;
    let wall = cell * N as f64 / 2.;
    // Initialise the detached vortex, without its generating jet. The
    // reported a-profile (a = 0.31–0.43) tapers to rest near the walls.
    // Match the effective bed stress (half their friction coefficient
    // in eq. 4.6) by inverting the logarithmic law.
    let rough = H * (-1. - 0.4 / 0.005f64.sqrt()).exp();
    let mut flow = Flow::new(cell, Time(0));
    let mut pts = vec![];
    let speed =
        |r: f64| U * (r / R) * ((1. - (r / R).powf(A)) / A).exp() * ((wall - r) / 3.).clamp(0., 1.);
    for i in 0..N * N {
        let (x, z) = (i % N, i / N);
        let place = Place {
            level: 0,
            key: [(x / SIDE) as i128, (z / SIDE) as i128],
        };
        let k = x % SIDE + (z % SIDE) * SIDE;
        let [x, z] = [x, z].map(|k| cell * (k as f64 + 0.5 - N as f64 / 2.));
        let r = x.hypot(z);
        let tangent = [-z / r, x / r];
        // Balance centrifugal acceleration with the surface slope.
        let dr = (wall - r).max(0.) / 128.;
        let dip: f64 = (0..128)
            .map(|k| {
                let rr = r + dr * (f64::from(k) + 0.5);
                dr * speed(rr).powi(2) / (G * rr)
            })
            .sum();
        flow.set(
            place,
            [(
                k,
                Some(Water {
                    bed: -H,
                    depth: H - dip,
                    speed: tangent.map(|u| speed(r) * u),
                    rough,
                    ..Water::default()
                }),
            )],
        );
        pts.push((place, k, tangent, (r / cell) as usize));
    }
    let ladder = Ladder::new(tick(), Time(0));
    flow.follow(ladder);
    let mut curve = vec![];
    for sec in (0..=100).step_by(10) {
        if sec > 0 {
            for _ in 0..crate::ticks(10.) {
                flow.advance(ladder.after(flow.now(), 1), &Alone);
            }
        }
        let mut vals = [[0f64; 2]; N / 2];
        for &(p, k, t, j) in &pts {
            if let Some(bin) = vals.get_mut(j) {
                let [x, z] = flow.get(p, k).expect("wet basin").speed;
                bin[0] += x * t[0] + z * t[1];
                bin[1] += 1.;
            }
        }
        let v = vals
            .into_iter()
            .map(|[sum, count]| sum / count.max(1.))
            .fold(0., f64::max);
        curve.push([f64::from(sec), v]);
    }
    // Surface observations vs depth means in an idealised basin.
    for &[time, u] in &OBSERVED[1..] {
        bench
            .near(
                &format!("azimuthal speed after {time} s"),
                "m/s",
                curve[(time / 10.) as usize][1],
                u,
                0.1 * u,
            )
            .assumed();
    }
    bench.curve("measured", ["s", "m/s"], OBSERVED);
    bench.curve("peak", ["s", "m/s"], curve);
}
