//! A raft with a square sail. The wind pulls the cloth, the cloth its yard, the
//! mast the raft, and the raft the water. What the wind gave has to arrive in
//! the water, and the raft goes as fast as both let it.

use crate::{Bench, tick, ticks};
use glam::DVec3 as V;
use oxel_ground::{CELL, Domain, Location, Wind};
use oxel_validation_scenes::sail::*;

/// N s along the wind in all water.
fn current(world: &Domain) -> f64 {
    let half = POND.map(|p| (p / CELL) as i32);
    let cells = (-half[0]..half[0]).flat_map(|i| {
        (-half[1]..half[1]).map(move |j| [i, j].map(|k| (f64::from(k) + 0.5) * CELL))
    });
    let one = |[x, z]: [f64; 2]| {
        let s = world.sample(Location::new(x, 0., z));
        s.liquid * s.flow[1]
    };
    1e3 * CELL * CELL * cells.map(one).sum::<f64>()
}
/// The first seconds in the wind, in which no wave comes to a wall that could push
/// back. N s along the wind: from the air to the sail and from the sail to the
/// raft, and what sail, raft and water have at last.
fn sets_off(density: f64) -> ([f64; 2], [f64; 3]) {
    let (mut world, mut it) = Sailing::new(0.);
    // Water with waves too low to feel rests, and a millimetre of level at its edge
    // holds a tenth of this pull. The balance asks what all of the pond got.
    world.set_restless(true);
    it.sail.air.density = density as f32;
    (0..ticks(1.)).for_each(|_| it.step(&mut world, tick()));
    let has = |it: &Sailing, world: &Domain| {
        let w = &it.sail.weave;
        let sail: f64 = (0..w.len())
            .filter(|k| w.light[*k] > 0.)
            .map(|k| f64::from(w.speed.get(k).z / w.light[k]))
            .sum();
        [sail, MASS * it.state(world).2[2], current(world)]
    };
    let before = has(&it, &world);
    world.set_wind(WIND);
    let (mut air, mut pull) = (0., 0.);
    for _ in 0..ticks(FIRST) {
        it.step(&mut world, tick());
        (air, pull) = (air + it.given[0].z, pull + it.given[1].z);
    }
    let after = has(&it, &world);
    ([air, pull], [0, 1, 2].map(|k| after[k] - before[k]))
}
const FIRST: f64 = 2.5;
pub fn raft_under_sail(bench: &mut Bench) {
    // The wind also pushes the raft itself. So the same again with a sail that it
    // does not feel.
    let (sailing, bare) = rayon::join(|| sets_off(AIR), || sets_off(0.));
    let ([air, pull], [sail, raft, water]) = sailing;
    let ([_, slack], [_, bare_raft, bare_water]) = bare;
    bench
        .near(
            "sail: what the raft got and it has, over what the wind gave",
            "1",
            (pull + sail) / air,
            1.,
            0.02,
        )
        .must();
    let hull = bare_raft + bare_water - slack;
    bench
        .near(
            "raft and water: what they have, over what the sail gave",
            "1",
            (raft + water - hull) / pull,
            1.,
            0.05,
        )
        .must();
    // It drags some water along and makes a wave, but most is still its own.
    bench
        .within(
            "part of that in the water",
            "1",
            water / (raft + water),
            0. ..=0.6,
        )
        .must();

    let (mut world, mut it) = Sailing::new(-8.);
    world.set_wind(WIND);
    let (mut time, mut curve) = (0., vec![]);
    let mut goes_on = |it: &mut Sailing, world: &mut Domain| {
        it.step(world, tick());
        time += tick();
        let v = it.state(world).2[2];
        curve.push([time, v]);
        v
    };
    (0..ticks(8.)).for_each(|_| _ = goes_on(&mut it, &mut world));
    // Means over the next seconds, in N, m/s, N m and radians.
    let [
        mut pull,
        mut shadow,
        mut front,
        mut goes,
        mut turns,
        mut leans,
    ] = [0.; 6];
    let count = ticks(5.);
    let part = 1. / f64::from(count);
    let slows = |v: f64| 0.5 * 1e3 * v * v.abs() * 2. * RAFT[0] * DRAUGHT;
    for _ in 0..count {
        let v = goes_on(&mut it, &mut world);
        let [_, push, twist] = it.given.map(|g| g / tick());
        goes += v * part;
        pull += push.z * part;
        shadow += it.head * part;
        front += slows(v) * part;
        // The water holds it back half of its draught below its middle.
        turns += (twist.x + push.z * 0.5 * DRAUGHT) * part;
        leans += -(it.state(&world).1 * V::Z).y * part;
    }
    // From a flat plate to half of a hollow ball that is open to the wind.
    bench
        .within(
            "sail: drag over the head of the wind on its shadow",
            "1",
            pull / shadow,
            1.1..=1.5,
        )
        .gap("each point drags by its own slope, so a deep belly catches too little");
    // A block six times as long as it is thick, with its image in the surface.
    let push = pull + hull / FIRST * (1. - goes / it.blows).powi(2);
    bench
        .near(
            "raft: drag over the head of the water before it",
            "1",
            push / front,
            0.95,
            0.3,
        )
        .gap("the drag law gives 1.2 and the push of the cells comes on top");
    // Its long water line rights it.
    let rights = MASS * G * ((2. * RAFT[2]).powi(2) / (12. * DRAUGHT) - 0.5 * DRAUGHT);
    bench
        .near(
            "raft: how far its bow is down, over what the pull up there does",
            "1",
            leans / (turns / rights),
            1.,
            0.15,
        )
        .must();

    // The wind stops. Then the same drag slows it down, and water that goes along
    // makes it heavier.
    world.set_wind(Wind { speed: 0., ..WIND });
    let from = it.state(&world).2[2];
    let (mut lost, mut v) = (0., from);
    for _ in 0..ticks(4.) {
        v = goes_on(&mut it, &mut world);
        lost += push / front * slows(v) * tick() - it.given[1].z;
    }
    bench
        .within(
            "raft in calm air: mass that the drag slows down, over its own",
            "1",
            lost / (from - v) / MASS,
            1. ..=1.6,
        )
        .must();
    bench.curve("speed", ["s", "m/s"], curve);
}
