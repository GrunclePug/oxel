//! Something that floats or stands still lets the water around it come to rest.
use oxel_ground::{
    Afloat, CELL, Column, Domain, Location,
    systems::{Io, Next, Span, Step},
};
use std::sync::{Arc, Mutex};

const DT: f64 = 1. / 60.;
const DRAUGHT: f64 = 0.3;

/// What the block does, and what the water did to it in the last tick.
#[derive(Default)]
struct Block {
    /// The first of its columns along X. It moves there at the next tick.
    goes: Option<i128>,
    lies: bool,
    /// How much deeper than its draught it lies [m].
    sinks: f64,
    /// N s along X.
    push: f64,
    /// Pushes the water beside it once by so many N s.
    stirs: Option<f64>,
}
/// Depth of the pond [m], and how much lower the water stands behind the block where that
/// is a dam.
const DEEP: f64 = 0.6;
const LOWER: f64 = 0.3;

/// A pond with a block in it, 6 x 6 cells wide. As a dam it stands on the bed of a channel
/// as wide as itself, with less water behind it.
fn pond(level: f64, dam: bool) -> (Domain, Arc<Mutex<Block>>) {
    let mut world = Domain::new_empty(move |[x, z]: [f64; 2]| {
        let (walls, behind) = (dam && z.abs() > 3. * CELL, dam && x > 0.);
        Column {
            height: level + if walls { 1. } else { -DEEP },
            water_level: Some(level - if behind { LOWER } else { 0. }),
            ..Column::default()
        }
    });
    let block = Arc::new(Mutex::new(Block::default()));
    let (ground, mine) = (world.ground(), block.clone());
    world.graph_mut().add("block", Step::new(0), |w| {
        w.rank(Domain::MEET);
        let ground = w.writes(&ground);
        move |io: &Io, _: Span| {
            let (mut land, mut block) =
                (io.write(&ground), mine.lock().expect("no tick has failed"));
            let waves = land.waves();
            block.push = waves
                .iter()
                .filter(|((_, axis), _)| *axis == 0)
                .map(|w| w.1)
                .sum();
            if let Some(first) = block.goes.take() {
                let mut cells = vec![];
                for x in first..first + 6 {
                    for z in -3..3 {
                        cells.push(Afloat {
                            cell: [x, z],
                            depth: if dam { DEEP } else { DRAUGHT + block.sinks },
                            level,
                        });
                    }
                }
                // As if it had always been there, so that it makes no wave.
                if !block.lies {
                    for f in &cells {
                        land.drain(f.cell, f.depth);
                    }
                }
                block.lies = true;
                land.float(cells);
            }
            if let Some(push) = block.stirs.take() {
                land.stir([4, 4], [push, 0.]);
            }
            Next::Again
        }
    });
    (world, block)
}
/// Ticks until the water has nothing left to do, and the push on the block before.
fn settles(world: &mut Domain, block: &Mutex<Block>) -> (usize, f64) {
    let mut push = 0.;
    for tick in 0..3600 {
        world.step_empty(DT, Location::ZERO);
        let d = world.diagnostics();
        if tick > 5 && d.dynamic_tiles == 0 && d.substeps == 0 {
            return (tick, push);
        }
        push = block.lock().expect("no tick has failed").push;
    }
    panic!(
        "the water does not rest within a minute: {:?}",
        world.unrest()
    );
}

#[test]
fn a_block_that_lies_still_lets_the_pond_rest() {
    for dam in [false, true] {
        let (mut world, block) = pond(0., dam);
        block.lock().expect("no tick has failed").goes = Some(-3);
        let (ticks, before) = settles(&mut world, &block);
        println!("dam {dam}: rests after {ticks} ticks, pushed by {before} N s");
        let less = DEEP - LOWER;
        let holds = 0.5 * 1000. * 9.81 * (DEEP * DEEP - less * less) * 6. * CELL * DT;
        let holds = if dam { holds } else { 0. };
        assert!(
            (before - holds).abs() < 0.02 * holds + 0.01,
            "it is pushed by {before} N s and not by {holds}"
        );
        // The water still holds it up as before, at any length of the ticks.
        for dt in [DT, 0.5 * DT, 1. / 24.] {
            world.step_empty(dt, Location::ZERO);
            world.step_empty(dt, Location::ZERO);
            let push = block.lock().expect("no tick has failed").push;
            let wanted = before * dt / DT;
            assert!(
                (push - wanted).abs() < 1e-6 * holds + 0.01,
                "at rest it pushes by {push} N s in {dt} s and not by {wanted}"
            );
        }
        if dam {
            continue;
        }
        // What nobody could see does not wake it, and what one feels does.
        for (sinks, wakes) in [(2e-4, false), (4e-3, true)] {
            {
                let mut block = block.lock().expect("no tick has failed");
                (block.sinks, block.goes) = (sinks, Some(-3));
            }
            (0..3).for_each(|_| world.step_empty(DT, Location::ZERO));
            assert_eq!(
                world.diagnostics().dynamic_tiles > 0,
                wakes,
                "sinks by {sinks} m"
            );
        }
    }
}

/// Water that nobody has touched rests at any height. Once it took the smallest ripple
/// that came in for a change of its level, if that was not 0 m, and all of a lake woke.
#[test]
fn a_lake_in_the_hills_rests_like_one_at_the_sea() {
    let [low, high] = [0., 2.].map(|level| {
        let (mut world, block) = pond(level, false);
        let at = Location::new(0., level, 0.);
        (0..120).for_each(|_| world.step_empty(DT, at));
        block.lock().expect("no tick has failed").stirs = Some(0.2);
        let mut awake = 0;
        for _ in 0..240 {
            world.step_empty(DT, at);
            awake += world.diagnostics().dynamic_tiles;
        }
        println!("at {level} m {awake} tiles ran in four seconds");
        awake
    });
    assert!(low > 0, "nothing woke at all");
    assert!(
        10 * high <= 11 * low,
        "{high} tiles ran in four seconds at 2 m, and {low} at 0 m"
    );
}
