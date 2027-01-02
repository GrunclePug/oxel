//! What each part of a step costs, as the best of many tries.
use super::*;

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
