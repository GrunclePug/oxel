//! A coconut palm, which the generator lacks: a slender stem that bows a
//! little and one tuft of fronds, old ones hanging and young ones upright.
use crate::{
    V3, add, scale,
    wood::{Cluster, Limb, Shape},
};

/// Golden angle, by which each frond is turned from the one before it.
const TURN: f64 = 2.399_963;
const PIECES: usize = 10;

/// `out` of a frond is the way it leaves the stem. It arches from there.
pub fn grow(height: f64, variant: usize) -> Shape {
    let old = (height / 9.).min(1.);
    let radius = 3.2;
    let crown = 4.6f64.min(0.9 * height);
    let head = 1. - 0.45 * crown / height;
    let bow = [0.16, -0.22][variant] * (height / 18.).min(1.);
    let stem = |y: f64| -> V3 {
        // Leaves the foot aslant, straightens and stands under its crown.
        let t = y / head;
        [
            bow * (t * (1. - t).powi(2)) * 6.75,
            y,
            0.3 * bow * t * (1. - t),
        ]
    };
    let mut limbs: Vec<Limb> = (0..PIECES)
        .map(|i| {
            let y = |i: usize| head * i as f64 / PIECES as f64;
            Limb {
                parent: i.saturating_sub(1),
                order: 0,
                from: stem(y(i)),
                to: stem(y(i + 1)),
                radius: [0.5, 0.5],
            }
        })
        .collect();
    let count = (14. + 12. * old) as usize + variant;
    let clusters = (0..count)
        .map(|i| {
            let age = (i as f64 + 0.5) / count as f64;
            let round = i as f64 * TURN + variant as f64;
            // Those of a young palm rise from the ground and hang less.
            let lift = 1.35 - (0.75 + old) * age.powf(0.9);
            let out = [
                lift.cos() * round.cos(),
                lift.sin(),
                lift.cos() * round.sin(),
            ];
            let size = 1.12 + 0.13 * ((i * 7) % 5) as f64 / 4.;
            // The stalk of a frond, for whoever breaks it off.
            let reach = scale(out, 0.5 * size);
            limbs.push(Limb {
                parent: PIECES - 1,
                order: 1,
                from: stem(head),
                to: add(stem(head), [reach[0], reach[1] * radius / height, reach[2]]),
                radius: [0.1, 0.05],
            });
            Cluster {
                limb: limbs.len() - 1,
                at: stem(head),
                out,
                size,
            }
        })
        .collect();
    Shape {
        height,
        base: 1. - crown / height,
        radius,
        dbh: 0.3,
        limbs,
        clusters,
    }
}
