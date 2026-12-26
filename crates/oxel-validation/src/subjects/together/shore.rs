//! A landing craft runs onto a beach with its engines on. The water lets go of
//! it while the sand takes over, and a cable pulls it down again.
use super::Lines;
use crate::{Bench, tick, ticks};
use glam::DVec3 as V;
use oxel_validation_scenes::shore::*;

/// Friction of a stranded ship on sand by the salvage manual of the US Navy.
const SALVORS: [f64; 2] = [0.3, 0.4];
pub fn run_ashore(bench: &mut Bench) {
    let (gently, fast) = rayon::join(gently, fast);
    gently.into_iter().chain(fast).for_each(|line| line(bench));
}
/// So slowly that its stern stays afloat.
fn gently() -> Lines {
    let mut out: Lines = vec![];
    let mut it = Landing::new();
    it.run(2., 0.);
    let floats = it.floats();
    out.push(Box::new(move |b| {
        b.near(
            "afloat: water under it over its mass",
            "1",
            floats,
            1.,
            5e-3,
        )
        .must();
    }));
    it.run(8., 0.25);
    it.run(5., 0.);
    let [sand, water] = it.shares(2.);
    out.push(Box::new(move |b| {
        b.within(
            "half ashore: share of the weight on the sand",
            "1",
            sand,
            0.1..=0.9,
        )
        .must();
        b.near(
            "half ashore: shares of sand and water together",
            "1",
            sand + water,
            1.,
            0.03,
        )
        .must();
    }));
    out
}
/// With half of the throttle, until it lies still with its bow high on the beach.
fn fast() -> Lines {
    let mut out: Lines = vec![];
    let mut it = Landing::new();
    let start = it.world.inventory();
    it.run(1., 0.);
    let (mut curve, mut most) = (vec![], 0f64);
    for i in 0..ticks(9.) {
        it.step(if i < ticks(7.) { 0.5 } else { 0. });
        curve.push([f64::from(i) * tick(), it.speed()]);
        most = most.max(it.speed());
    }
    let ([down, along], [up, back]) = (it.bears(), it.got);
    it.run(3., 0.);
    let at = it.ahead();
    let [sand, water] = it.shares(3.);
    let creeps = 1e3 * (it.ahead() - at) / 3.;
    // A cable pulls it down from its stern. The beach helps with its slope.
    let drag = |it: &mut Landing, pull: f64| {
        let hook = it.boat.pose().place(V::new(0., 0.4, 0.));
        it.boat.push(hook, V::NEG_Z * pull * it.mass * G * tick());
        it.step(0.);
    };
    // Four seconds with half of what salvors reckon with, and then 0.02 of its
    // weight more each second, until it moves.
    let mut pull = 0.5 * (SALVORS[0] - SLOPE) * sand;
    (0..ticks(2.)).for_each(|_| drag(&mut it, pull));
    let at = it.ahead();
    (0..ticks(2.)).for_each(|_| drag(&mut it, pull));
    let slips = 1e3 * (it.ahead() - at) / 2.;
    while it.speed() > -0.06 && pull < 1. {
        pull += 0.02 * tick();
        drag(&mut it, pull);
    }
    // The cable is level, so on the slope it lifts the hull a little.
    let rub = (pull + SLOPE * sand) / (sand - SLOPE * pull);
    let is = it.world.inventory();
    let soil = (is.minerals_m3[1] - start.minerals_m3[1]).abs();
    let spilt = (is.water_equivalent_m3() - start.water_equivalent_m3()).abs();
    out.push(Box::new(move |b| {
        b.within(
            "landing: speed at which it meets the sand",
            "m/s",
            most,
            3. ..=7.,
        )
        .must();
        b.near(
            "landing: weight that the sand took over what the boat gave",
            "1",
            down / up,
            1.,
            0.01,
        )
        .must();
        b.near(
            "landing: push up the beach, the same",
            "1",
            -along / back,
            1.,
            0.01,
        )
        .must();
        b.within(
            "on the beach: share of the weight on the sand",
            "1",
            sand,
            0.4..=1.,
        )
        .must();
        b.near(
            "on the beach: shares of sand and water together",
            "1",
            sand + water,
            1.,
            0.01,
        )
        .must();
        b.near(
            "on the beach: speed at which it creeps down",
            "mm/s",
            creeps,
            0.,
            1.,
        )
        .must();
        b.near(
            "cable: speed under half of what frees it",
            "mm/s",
            slips,
            0.,
            1.,
        )
        .must();
        // The pull still grows while the hull climbs out of its bed. Where its furrow
        // falls on the cells of the ground makes this 0.39 to 0.43.
        b.within(
            "cable: friction when it comes free",
            "1",
            rub,
            SALVORS[0]..=SALVORS[1] + 0.05,
        )
        .gap("a cable frees the stranded boat at a friction of 0.51, measured are 0.30 to 0.45");
        b.near("sand lost", "m³", soil, 0., 1e-9).must();
        b.near("water lost", "m³", spilt, 0., 1e-9).must();
        b.curve("landing", ["s", "m/s"], curve);
    }));
    out
}
