//! Run either side of Fridsma's marked porpoising boundaries (R-1275,
//! figures 5 to 17). The lower-trim diving boundaries are not porpoising.
//! Fridsma p. 4: inertia at fixed L/b is constant across displacements.
use glam::DVec3;
use oxel_boat::{body::Sea, data::numbers, foil::RHO, shapes::fridsma, tow::Tank};
use std::thread;

fn main() {
    println!("figure,load,beta,slender,lcg,limit,trim_limit,speed_ratio,trim,swing_deg");
    let rows = numbers(include_str!("../data/fridsma_limits.csv"));
    // A second observation window tests whether a marginal swing persists
    // after the initial acceleration from rest has died away.
    let time = if std::env::args().any(|a| a == "--long") {
        16.
    } else {
        8.
    };
    for cases in rows.chunks(4) {
        thread::scope(|scope| {
            let jobs: Vec<_> = cases
                .iter()
                .map(|r| scope.spawn(move || trial(r, time)))
                .collect();
            for job in jobs {
                for row in job.join().expect("tow finished") {
                    println!("{row}");
                }
            }
        });
    }
}

fn trial(r: &[f64], time: f64) -> Vec<String> {
    let [fig, load, beta, slender, lcg, limit, trim] = *r else {
        panic!("Fridsma limit")
    };
    let b: f64 = 0.2286;
    let length = b * slender;
    let mut tank = Tank {
        hull: fridsma(b, slender, beta, 28),
        mass: load * RHO * b.powi(3),
        centre: DVec3::new(0., 0.294 * b, length * (1. - lcg / 100.)),
        gyration: [0.25 * length * (0.608 / load).sqrt(), 0.4 * b],
        sea: Sea::default(),
        patch: Some(128),
        step: 1. / 480.,
    };
    let start = tank.rest();
    [0.9, 1., 1.1]
        .map(|ratio| {
            let speed = ratio * limit * (length / 0.3048).sqrt() * (1852. / 3600.);
            let (mut low, mut high) = (f64::INFINITY, f64::NEG_INFINITY);
            let mut total = 0.;
            let mut count = 0;
            tank.run(speed, time, &start, |t, body, _, _| {
                if t >= time - 2. {
                    let a = (body.turn * DVec3::Z).y.asin().to_degrees();
                    total += a;
                    count += 1;
                    low = low.min(a);
                    high = high.max(a);
                }
            });
            format!(
                "{fig},{load},{beta},{slender},{lcg},{limit},{trim},{ratio},{:.4},{:.4}",
                total / f64::from(count),
                high - low
            )
        })
        .to_vec()
}
