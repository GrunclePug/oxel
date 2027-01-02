//! Rough-bed mixing layer, JFM doi:10.1017/jfm.2026.12237, R07_R23.
//! Table 1 and filled red circles in fig. 4, read to about 0.02.
//! The comparison is for the two outer streams, clear of the mixing
//! layer. As in eq. 3.1, the common head gradient cancels from the
//! difference of squared speeds at equal downstream distance.
use super::{Alone, Bench, Flow, Ladder, Place, SIDE, Time, Water, tick};

const OBSERVED: [[f64; 2]; 8] = [
    [0., 1.],
    [0.16, 0.90],
    [0.41, 0.66],
    [0.65, 0.50],
    [0.85, 0.43],
    [1.34, 0.26],
    [1.77, 0.15],
    [2.19, 0.07],
];
const U: [f64; 2] = [0.164, 0.421];
const DEPTH: f64 = (0.048 + 0.0485) / 2.;
const CF: f64 = (0.0121 + 0.0118) / 2.;

// Follow a column of each ambient stream, sampling by distance
// rather than time. Equivalent sand roughness ks from section 2.
fn outer(speed: f64) -> Vec<f64> {
    let mut flow = Flow::new(0.14, Time(0));
    flow.endless(SIDE as i128);
    let place = Place {
        level: 0,
        key: [0, 0],
    };
    let water = Water {
        bed: -DEPTH,
        depth: DEPTH,
        rough: 0.0035 / 30.,
        speed: [0., speed],
        ..Water::default()
    };
    flow.set(place, (0..SIDE).map(|j| (j * SIDE, Some(water))));
    let ladder = Ladder::new(tick(), Time(0));
    flow.follow(ladder);
    let (mut x, mut u) = (0., speed);
    let mut profile = vec![u];
    for _ in 0..crate::ticks(150.) {
        flow.advance(ladder.after(flow.now(), 1), &Alone);
        let next = flow.get(place, 0).expect("outer stream").speed[1];
        x += 0.5 * (u + next) * tick();
        u = next;
        if x * CF / DEPTH >= OBSERVED[profile.len()][0] {
            profile.push(u);
            if profile.len() == OBSERVED.len() {
                break;
            }
        }
    }
    profile
}

pub(super) fn rough(bench: &mut Bench) {
    let [slow, fast] = U.map(outer);
    let mut curve = vec![];
    for (i, &[x, measured]) in OBSERVED.iter().enumerate() {
        let ratio = (fast[i].powi(2) - slow[i].powi(2)) / (U[1].powi(2) - U[0].powi(2));
        curve.push([x, ratio]);
        if i > 0 {
            bench
                .near(
                    &format!("squared speed contrast at x* = {x}"),
                    "1",
                    ratio,
                    measured,
                    0.08,
                )
                .assumed();
        }
    }
    bench.curve("rough bed", ["x cf/h", "contrast"], curve);
    bench.curve("measured", ["x cf/h", "contrast"], OBSERVED);
}
