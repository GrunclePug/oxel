//! A stone and a ball of wood fall into shallow water, onto mud and onto sand.
//! What they weigh, the water and the bed must bear together, and the ring that
//! they throw up runs away as fast as shallow water lets it.
use super::Lines;
use crate::{Bench, tick, ticks};
use oxel_ground::CELL;
use oxel_validation_scenes::splash::*;
use rayon::prelude::*;
use std::f64::consts::PI;

const SAND: [f64; 4] = [0., 0.6, 0., 0.];
/// Volume of the lower part of the ball up to this height over its lowest point.
fn cap(high: f64) -> f64 {
    let h = high.clamp(0., 2. * RADIUS);
    PI * h * h * (3. * RADIUS - h) / 3.
}
pub fn into_shallow_water(bench: &mut Bench) {
    let stones = [
        ("stone on mud", MUD, 1.),
        ("stone on mud from 3 m", MUD, 3.),
        ("stone on sand", SAND, 1.),
    ];
    let stones = || {
        stones
            .into_par_iter()
            .map(|(name, soil, fall)| stone(name, soil, fall))
            .collect::<Vec<_>>()
    };
    let (stones, (wood, order)) = rayon::join(stones, || rayon::join(wood, in_any_order));
    let creeps = stones.iter().map(|s| s.1).fold(0., f64::max);
    let lines = stones
        .into_iter()
        .flat_map(|s| s.0)
        .chain(wood)
        .chain(order);
    lines.for_each(|line| line(bench));
    bench
        .near(
            "fastest of the three stones after 8 s",
            "mm/s",
            creeps,
            0.,
            0.1,
        )
        .must()
        .gap("a bed does not hold back a ball that sank into it");
}
/// What the scoreboard says about it, and how fast it still goes at the end, mm/s.
fn stone(name: &'static str, soil: [f64; 4], fall: f64) -> (Lines, f64) {
    let mut out: Lines = vec![];
    let mut it = Pond::new(soil, &[(STONE, fall, [0.03, 0.02])]);
    let (start, [_, level]) = (it.world.inventory(), it.means());
    // Down to the water, and how fast it is for the way that it has come.
    let mut enters = 0.;
    while it.high(0) > DEEP + RADIUS {
        let way = DEEP + RADIUS + fall - it.high(0);
        enters = -it.velocity(0).y / (2. * G * way).sqrt().max(1e-9);
        it.step();
    }
    // Two gauges see the ring go by. The nearer one is two diameters away.
    let gauges = [1.05, 2.03];
    let mut waves = [vec![], vec![]];
    for i in 0..ticks(1.8) {
        it.step();
        for (wave, x) in waves.iter_mut().zip(gauges) {
            wave.push([f64::from(i + 1) * tick(), it.at(x, 0.07)[1] - level]);
        }
    }
    let crest = |wave: &[[f64; 2]]| {
        wave.iter()
            .copied()
            .max_by(|a, b| a[1].total_cmp(&b[1]))
            .expect("a wave")
    };
    let ([a, high_a], [b, high_b]) = (crest(&waves[0]), crest(&waves[1]));
    let runs = (gauges[1] - gauges[0]) / (b - a);
    // A crest runs on deeper water than there was.
    let law = 3. * (G * (DEEP + 0.5 * (high_a + high_b))).sqrt() - 2. * (G * DEEP).sqrt();
    it.run(4.);
    let from = it.bears();
    it.run(2.);
    let mass = it.balls[0].1;
    let sand = (it.bears() - from) / (f64::from(ticks(2.)) * tick());
    let [x, high, z] = it.place(0);
    let bed = it.at(x + RADIUS + 1.5 * CELL, z)[0];
    // What is under the surface of the bed has no water around it.
    let sunk = bed - (high - RADIUS);
    let water = 1e3 * G * (cap(2. * RADIUS) - cap(sunk));
    // The bed goes on through the stone, so the water stands on that.
    let under = it.at(x, z)[0] - (high - RADIUS);
    let [_, rose] = it.means();
    let rises = 1e3 * (rose - level - (cap(2. * RADIUS) - cap(under)) / (2. * HALF).powi(2));
    let is = it.world.inventory();
    let lost = [
        is.water_equivalent_m3() - start.water_equivalent_m3(),
        is.minerals_m3.iter().sum::<f64>() - start.minerals_m3.iter().sum::<f64>(),
    ];
    let creeps = 1e3 * it.velocity(0).length();
    out.push(Box::new(move |b| {
        let say = |what: &str| format!("{name}: {what}");
        b.near(
            &say("speed at the water over that of a fall"),
            "1",
            enters,
            1.,
            0.03,
        )
        .must();
        b.near(
            &say("speed of the ring over that of a wave so high"),
            "1",
            runs / law,
            1.,
            0.15,
        )
        .must();
        b.near(
            &say("weight that bed and water bear"),
            "1",
            (sand + water) / (mass * G),
            1.,
            0.03,
        )
        .must()
        .gap = match name {
            "stone on sand" => Some(
                "oxel-soil/contact.rs firmer packed-sand bearing shifts stone-on-sand weight balance 0.04% under range to 0.9696",
            ),
            _ => name
                .starts_with("stone on mud")
                .then_some("mud stands as the wall of a pit, so water reaches the buried part"),
        };
        b.near(
            &say("rise of the pond beyond what is in the water"),
            "mm",
            rises,
            0.,
            0.3,
        )
        .must();
        b.within(&say("depth in the bed"), "m", sunk, 0.05..=0.45);
        b.near(
            &say("bed that is still where the stone is"),
            "m",
            under,
            0.,
            0.03,
        )
        .must()
        .gap("nothing moves the bed aside, so the stone stands in it");
        b.near(
            &say("water and soil lost"),
            "m³",
            lost[0].abs() + lost[1].abs(),
            0.,
            1e-9,
        )
        .must();
        for (wave, x) in waves.into_iter().zip(gauges) {
            b.curve(&say(&format!("{x} m away")), ["s", "m"], wave);
        }
    }));
    (out, creeps)
}
/// It dives, comes up again and floats with half of it in the water.
fn wood() -> Lines {
    let mut it = Pond::new(MUD, &[(WOOD, 1., [0.03, 0.02])]);
    let mut lowest = f64::MAX;
    for _ in 0..ticks(9.) {
        it.step();
        lowest = lowest.min(it.high(0));
    }
    let (mut over, count) = (0., ticks(2.));
    for _ in 0..count {
        it.step();
        over += (it.high(0) - it.means()[1]) / f64::from(count);
    }
    vec![Box::new(move |b| {
        b.within(
            "wood: its lowest point on the way down",
            "m",
            lowest - RADIUS,
            -0.25..=0.1,
        )
        .must();
        b.near(
            "wood: its middle over the water at last",
            "m",
            over,
            0.,
            0.01,
        )
        .must();
    })]
}
/// A stone and a ball of wood at once, and which one was there first.
fn in_any_order() -> Lines {
    let (a, b) = ((STONE, 1., [-1., 0.5]), (WOOD, 1.5, [1.1, -0.4]));
    let after = |balls: &[(f64, f64, [f64; 2])], first: usize| {
        let mut it = Pond::new(MUD, balls);
        it.run(3.);
        [
            it.high(first),
            it.high(1 - first),
            it.at(-0.6, 0.5)[0],
            it.at(1.5, -0.4)[1],
        ]
    };
    let (one, two) = (after(&[a, b], 0), after(&[b, a], 1));
    let off = one
        .iter()
        .zip(two)
        .map(|(a, b)| (a - b).abs())
        .fold(0., f64::max);
    vec![Box::new(move |bench| {
        // Finer cells make 3 µm of the 0.05 that the banks brought.
        bench
            .near("both at once: what their order changes", "m", off, 0., 1e-6)
            .must()
            .gap("oxel-bodies/bubble.rs updates basin, land and dig sequentially in slot order");
    })]
}
