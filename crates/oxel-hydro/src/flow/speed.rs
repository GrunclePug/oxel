//! What each part of a step costs, as the best of many tries.
use super::kernel::{Faces, Field};
use super::lift::Waves;
use super::*;
use std::hint::black_box;
use std::time::Instant;

pub fn sea(chunks: i128) -> Flow {
    let mut flow = Flow::new(0.14, Time(0));
    for z in 0..chunks {
        for x in 0..chunks {
            let water = |i: usize| {
                let [a, b] = [
                    (i % 16) as f64 + 16. * x as f64,
                    (i / 16) as f64 + 16. * z as f64,
                ];
                let (bed, depth) = (
                    -1. + 0.1 * (0.3 * a).sin(),
                    1. + 0.05 * (0.2 * a + 0.1 * b).sin(),
                );
                Water {
                    bed,
                    depth,
                    rough: 1e-3,
                    ..Water::default()
                }
            };
            flow.set(
                Place {
                    level: 0,
                    key: [x, z],
                },
                (0..CELLS).map(|i| (i, Some(water(i)))),
            );
        }
    }
    flow.advance(Time(0).ticks(1), &Alone);
    flow
}
fn best(name: &str, tries: usize, cells: usize, mut work: impl FnMut()) {
    let least = (0..tries)
        .map(|_| {
            let t = Instant::now();
            work();
            t.elapsed().as_nanos()
        })
        .min()
        .unwrap();
    eprintln!("{name:22} {:6.1} ns per cell", least as f64 / cells as f64);
}

#[test]
#[ignore = "timing"]
fn time_each_part() {
    let mut flow = sea(6);
    let me = flow.chunks[14].as_deref().unwrap();
    let (mut field, mut slits) = (Field::default(), vec![]);
    let (mut faces, mut lean) = (
        Box::new([Faces::default(), Faces::default()]),
        [[0.; CELLS]; 2],
    );
    let run = flow.kernel;
    best("ask", 20000, CELLS, || {
        me.ask(
            &flow.ties[14],
            &flow.chunks,
            black_box(&mut field),
            &mut slits,
        )
    });
    best("kernel", 20000, CELLS, || {
        (run.faces)(
            black_box(&field),
            0.14,
            0.002,
            &mut [],
            &mut faces,
            &mut lean,
        )
    });
    let mut w = Box::new(Waves::default());
    w.field = field.clone();
    let old = Swell::new(&me.rows.depth, Time(0));
    best("begin", 20000, CELLS, || {
        (run.begin)(black_box(&mut w), &old, 0.002, true, 0.14)
    });
    best("again", 20000, CELLS, || (run.again)(black_box(&mut w)));
    best("act", 20000, CELLS, || (run.act)(black_box(&mut w), 1e-9));
    best("add", 20000, CELLS, || {
        (run.add)(&field, black_box(&w.pull), 0.14, &mut faces)
    });
    let time = [1.; FACES];
    best("scale", 20000, CELLS, || {
        black_box(&mut faces)
            .iter_mut()
            .for_each(|f| f.scale(&time))
    });
    let world = World {
        cell: 0.14,
        chunks: &flow.chunks,
        ties: &flow.ties,
        kernel: run,
        waves: false,
        brakes: true,
    };
    let mut turn = Turn::default();
    turn.begin(14, true, None);
    turn.out.links.resize(flow.ties[14].links.len(), 0.002);
    turn.dt = 0.002;
    best("work", 20000, CELLS, || {
        black_box(&mut turn).work(&world, None)
    });
    best("collect", 20000, CELLS, || {
        black_box(&mut turn).collect(&world, |_| None)
    });
    turn.volume = [1e-9; CELLS];
    let mut wet = Chunk::new(me.place);
    (0..CELLS).for_each(|i| wet.put(i, Some(me.water(i))));
    best("take", 20000, CELLS, || {
        black_box(&mut wet).take(&mut turn, run, 1., 0.002, true)
    });
    best("pace", 20000, CELLS, || {
        black_box(black_box(&wet).pace(0.14, run));
    });
    let before = flow.done.cells;
    flow.advance(Time(0).ticks(5), &Alone);
    let cells = (flow.done.cells - before) as usize;
    best("all of a step", 300, cells, || {
        let to = flow.now().ticks(4);
        flow.advance(to, &Alone);
    });
    for (deep, name) in [
        (0.1, "waves, 1 round"),
        (0.35, "waves, 3 rounds"),
        (1., "waves, most rounds"),
    ] {
        let mut flow = sea(6);
        flow.waves = true;
        for z in 0..6 {
            for x in 0..6 {
                flow.change(
                    Place {
                        level: 0,
                        key: [x, z],
                    },
                    |_, w| w.depth *= deep,
                );
            }
        }
        let mut on = || {
            let (to, before) = (flow.now.ticks(4), flow.done.cells);
            flow.advance(to, &Alone);
            (flow.done.cells - before) as usize
        };
        on();
        let cells = on();
        best(name, 200, cells, || {
            on();
        });
    }
}
