//! What the sky costs, against the budgets of `data/expected.json`. Other work on
//! the machine doubles these times, so they are printed and not tested.
use oxel_sky::{
    Planet, Profile, Wind,
    ground::{Down, Ground, Soil},
    near::{LEVELS, Near},
    wind::Flow,
};
use std::{hint::black_box, time::Instant};

fn each(what: &str, budget: f64, n: u32, mut run: impl FnMut(u32)) {
    let start = Instant::now();
    (0..n).for_each(&mut run);
    let ns = start.elapsed().as_nanos() as f64 / f64::from(n);
    println!("{what:<46} {ns:>8.0} ns of {budget:.0}");
}

fn main() {
    let earth = Planet::earth();
    let profile = Profile::of(&earth).expect("the earth has air");
    each("air at any height", 100., 4_000_000, |i| {
        black_box(profile.at(f64::from(i) * 0.1));
    });
    each("a profile for a place", 1e6, 200, |i| {
        let mut air = earth.air.clone().expect("the earth has air");
        air.p += f64::from(i);
        black_box(Profile::new(&earth, &air));
    });
    let mut flow = Flow::default();
    flow.set(Wind {
        speed: 8.,
        towards: 0.6,
        roughness: 0.03,
    });
    let at = |i: u32| oxel_systems::Location {
        cell: [i128::from(i) * 7919, i128::from(i) * -104_729],
        ..Default::default()
    };
    each("wind with gusts anywhere", 200., 2_000_000, |i| {
        black_box(flow.at(at(i), 2.));
    });
    let start = profile.at(0.);
    let mut ground = Ground::soil(12, 0.01, 1.4, Soil::new(1.4e6, 0.3), 10., 290.);
    let mut near = Near::new(&LEVELS, &start, 9.8, 0.004);
    near.free = [5., 0.];
    let sky = Down {
        sun: 300.,
        glow: 300.,
        ..Down::default()
    };
    let mut surface = 290.;
    each("12 slabs under 12 levels of air", 2000., 100_000, |_| {
        let low = near.lowest(surface, 16.);
        let c = ground.step(&sky, &low, 16.);
        near.finish(&c, 16.);
        surface = c.surface;
    });
    let low = near.lowest(surface, 16.);
    let mut far = Ground::soil(3, 0.05, 3., Soil::new(1.4e6, 0.3), 100., 290.);
    each("3 slabs of a tile", 1000., 400_000, |_| {
        black_box(far.step(&sky, &low, 16.));
    });
}
