//! What the sky costs on this machine: ns to read where a planet is out of its stored
//! path (`o-store-time` in `data/expected.json`), and ms to work out a year of coasting
//! in a low orbit ahead of time.
//!
//! `cargo run --release -p oxel-space --example cost`
use glam::DVec3;
use oxel_space::*;
use oxel_systems::Time;
use std::{hint::black_box, sync::Arc, time::Instant};

const DAY: f64 = 86400.;
const READS: usize = 2_000_000;
/// The best of so many runs, because other work only ever makes one slower.
const RUNS: usize = 5;

fn main() {
    let sky = Arc::new(Sky::solar());
    // Spread over two years, so that no read finds the record of the one before.
    let when: Vec<Time> = (0..4096_u64)
        .map(|k| {
            let share = (k * 2_654_435_761 % 4096) as f64 / 4096.;
            Time(0).after(share * 730. * DAY)
        })
        .collect();
    let best = |mut run: Box<dyn FnMut() -> f64>| (0..RUNS).map(|_| run()).fold(f64::MAX, f64::min);
    for name in ["Earth", "Moon"] {
        let planet = sky.find(name).expect("the sky has both");
        let (sky, when) = (sky.clone(), when.clone());
        let ns = best(Box::new(move || {
            let start = Instant::now();
            for i in 0..READS {
                black_box(sky.path(planet, black_box(when[i % when.len()]), 0.));
            }
            start.elapsed().as_secs_f64() * 1e9 / READS as f64
        }));
        println!("place and speed of the {name}: {ns:.0} ns a read");
    }

    let earth = sky.find("Earth").expect("the sky has both");
    let planet = sky.planet(earth);
    let r = planet.shape().radius + 417e3;
    let tilt = 51.6_f64.to_radians();
    let at = Free {
        about: earth,
        p: DVec3::X * r,
        v: DVec3::new(0., tilt.cos(), tilt.sin()) * (planet.gm / r).sqrt(),
    };
    let year = 365. * DAY;
    let seconds = {
        let start = Instant::now();
        let mut course = Course::new(sky.clone(), Time(0), at);
        course.reach(year);
        assert!(course.end().is_none(), "it came down: {:?}", course.end());
        start.elapsed().as_secs_f64()
    };
    println!(
        "a year in low orbit, worked out ahead: {:.0} ms, {:.2} ms for each day",
        seconds * 1e3,
        seconds * 1e3 / 365.
    );
}
