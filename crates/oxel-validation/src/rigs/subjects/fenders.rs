//! What the wheels of the pickup throw meets its body before it meets the sky. The
//! truck stands or drives on full throttle, and nothing may come out on the other side
//! of a panel, fly over the roof as a lump or hang above the trees as a cloud.
use super::rates::{DIRT, SNOW};
use crate::{Bench, Rig};
use oxel_ground::{CELL, Column, Controls, Domain, Geology, Particle};
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};

const SOURCE: &str = "Snow must not come through the rear fender into the bed, pebbles through the tailgate, or \
     clods fly 10 m high.";
pub const RIGS: &[Rig] = &[
    Rig::new("fenders/full-throttle", SOURCE, |b| throttle(b, false)),
    Rig::new("fenders/against-a-wall", SOURCE, |b| throttle(b, true)),
];

/// The space in the bed in the frame of the body in m, a finger's width inside of its
/// walls: between the wheelhouses, over them and behind them.
const BED: [[[f64; 3]; 2]; 3] = [
    [[-0.57, 0.08, -2.12], [0.57, 0.56, -0.82]],
    [[-0.80, 0.40, -2.12], [0.80, 0.56, -0.82]],
    [[-0.80, 0.08, -2.12], [0.80, 0.56, -1.86]],
];
/// Upper edge of the bed in the same frame, m. What was higher than this fell in.
const RIM: f64 = 0.592;
/// The light bar on the roof, above the middle of the body, m.
const ROOF: f64 = 1.52;
/// A tree in the garden, m. Dust and snow behind a car rise to half of that.
const TREE: f64 = 6.;

/// Level ground, with a wall before the nose of the truck if it is to stay where it
/// is and spin its wheels.
struct Yard {
    ground: Column,
    wall: bool,
}
impl Geology for Yard {
    fn column(&self, cell: [i128; 2]) -> Column {
        let ahead = cell[1] as f64 * CELL;
        if self.wall && (3. ..5.).contains(&ahead) {
            return Column {
                height: 1.5,
                asphalt: 1.,
                snow_depth: 0.,
                soil: [0.; 4],
                ..self.ground
            };
        }
        self.ground
    }
    fn temperature(&self) -> f64 {
        if self.ground.snow_depth > 0. {
            -8.
        } else {
            12.
        }
    }
}

fn turn_back([x, y, z, w]: [f64; 4], v: [f64; 3]) -> [f64; 3] {
    let cross = |a: [f64; 3], b: [f64; 3]| {
        [
            a[1] * b[2] - a[2] * b[1],
            a[2] * b[0] - a[0] * b[2],
            a[0] * b[1] - a[1] * b[0],
        ]
    };
    let q = [-x, -y, -z];
    let t = cross(q, v).map(|c| 2. * c);
    let u = cross(q, t);
    std::array::from_fn(|k| v[k] + w * t[k] + u[k])
}

#[derive(Default)]
struct Seen {
    /// Pieces that were in the bed or reached into it without coming over its edge,
    /// those higher than the roof, and all pieces.
    bed: usize,
    roof: usize,
    all: usize,
    /// Highest piece above the ground, m.
    high: f64,
    /// How far over the roof each piece got, the highest first, m.
    peaks: Vec<f64>,
    /// Share of the covering power of the clouds that is higher than a tree, at worst.
    trees: f64,
    /// The same share of all of it that is left five seconds after the throttle closed.
    hangs: f64,
    fastest: f64,
}

fn run(ground: Column, wall: bool) -> Seen {
    const DT: f64 = 1. / 60.;
    let mut world = Domain::new_with_pickup(Yard { ground, wall });
    let mut seen = Seen::default();
    let covers = |p: &Particle| f64::from(p.radius).powi(3) / f64::from(p.drop_diameter);
    let mut most = 0_f64;
    let mut fell = HashSet::new();
    let mut peaks = HashMap::new();
    for t in 0..(15. / DT) as usize {
        let drives = (t as f64 * DT) < 10.;
        world.step(
            DT,
            Controls {
                throttle: if drives { 1. } else { 0. },
                brake: !drives,
                ..Controls::default()
            },
        );
        let pose = world.pose();
        seen.fastest = seen.fastest.max(pose.velocity[2].hypot(pose.velocity[0]));
        let (mut sum, mut above) = (0., 0.);
        for p in world.particles() {
            let height = p.position.local[1];
            if p.haze {
                sum += covers(p);
                above += if height > TREE { covers(p) } else { 0. };
                continue;
            }
            seen.all += 1;
            let reach = |side: [f32; 3], s: f64| side.map(|v| 0.5 * s * f64::from(v));
            let at = p.position.relative_to(pose.position);
            // The middle of the crowd and those of its four sides.
            let places = [
                ([0.; 3], 0.),
                (p.strip, 1.),
                (p.strip, -1.),
                (p.arc, 1.),
                (p.arc, -1.),
            ];
            let inside = places.iter().any(|(side, s)| {
                let off = reach(*side, *s);
                let b = turn_back(pose.orientation, std::array::from_fn(|k| at[k] + off[k]));
                BED.iter()
                    .any(|[lo, hi]| (0..3).all(|k| lo[k] < b[k] && b[k] < hi[k]))
            });
            // Pieces that were over the edge once may lie in the bed.
            let came = fell.contains(&p.id);
            if !came && turn_back(pose.orientation, at)[1] > RIM {
                fell.insert(p.id);
            }
            seen.bed += usize::from(inside && !came);
            seen.roof += usize::from(at[1] > ROOF);
            seen.high = seen.high.max(height);
            let peak = peaks.entry(p.id).or_insert(f64::NEG_INFINITY);
            *peak = peak.max(at[1] - ROOF);
        }
        if sum > 0. {
            most = most.max(sum);
            if drives {
                seen.trees = seen.trees.max(above / sum);
            }
            seen.hangs = above / most;
        }
    }
    seen.peaks = peaks.into_values().collect();
    seen.peaks.sort_unstable_by(|a, b| b.total_cmp(a));
    seen
}

fn throttle(bench: &mut Bench, wall: bool) {
    let all: Vec<_> = [("snow", SNOW), ("dirt", DIRT)]
        .into_par_iter()
        .map(|(name, g)| (name, run(g, wall)))
        .collect();
    for (name, s) in all {
        let over = |rank: usize| s.peaks.get(rank).copied().unwrap_or(-ROOF);
        println!(
            "{name}: {} pieces, {} came into the bed, {} over the roof, {:.1} m high, {:.1?} m over the roof, {:.0} m/s",
            s.all,
            s.bed,
            s.roof,
            s.high,
            [0, 1, 2].map(over),
            s.fastest
        );
        bench
            .within(
                &format!("{name}: share of the pieces that came through a wall into the bed"),
                "",
                s.bed as f64 / s.all.max(1) as f64,
                0.0..=0.,
            )
            .must();
        // A single pebble that leaves under the bumper 29 degrees up, as fast as wheels spin
        // against a wall, flies over a metre above the roof in one drive of twenty. Clods
        // and heaps do not: when they did, the third piece got 1.5 to 6.5 m over it.
        bench
            .within(
                &format!("{name}: the third highest piece above the roof"),
                "m",
                over(2),
                -3.0..=1.,
            )
            .must();
        bench
            .within(
                &format!("{name}: the highest piece above the roof"),
                "m",
                over(0),
                -3.0..=6.,
            )
            .must();
        bench
            .within(
                &format!("{name}: share of the pieces above the roof"),
                "",
                s.roof as f64 / s.all.max(1) as f64,
                0.0..=3e-4,
            )
            .must();
        bench
            .within(
                &format!("{name}: share of the cloud above the trees"),
                "",
                s.trees,
                0.0..=0.02,
            )
            .must();
        bench
            .within(
                &format!("{name}: the same five seconds later"),
                "",
                s.hangs,
                0.0..=0.02,
            )
            .must();
    }
}
