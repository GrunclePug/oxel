//! A field with one strip for each kind of ground, side by side: what a wheel does on
//! one and on the next, within a minute. Each strip fills a trough in smooth rock, so
//! the water of the wet ones stays in them. All but the flooded one lie flush.
use super::{
    Pole,
    noise::{hills, mix, smooth},
    strips::{self, beyond, crags, land, strip},
    things::{Strewn, Thing, kinds, strewn},
};
use oxel_ground::{Column, Domain, Location};
use std::f64::consts::FRAC_PI_2;

pub const AIR: f64 = 16.;

struct Kind {
    label: &'static str,
    /// Shares of gravel, sand, silt and clay, and how full of water its pores are.
    soil: [f64; 4],
    moisture: f64,
    packed: f64,
    /// Height of its top and level of its water, m.
    top: f64,
    water: Option<f64>,
}
/// From +X to -X. The sand is that of the coast on Divide, the mud that of its bog.
const STRIPS: [Kind; 6] = [
    Kind {
        label: "Dry dirt",
        soil: [0.06, 0.1, 0.84, 0.],
        // 1 % of its weight. At 4 % it would stick to tyres and give next to no dust.
        moisture: 0.03,
        packed: 0.4,
        top: 0.,
        water: None,
    },
    Kind {
        label: "Gravel",
        soil: [0.88, 0.1, 0.02, 0.],
        moisture: 0.05,
        packed: 0.4,
        top: 0.,
        water: None,
    },
    Kind {
        label: "Dry sand",
        soil: SAND,
        moisture: 0.02,
        packed: 0.18,
        top: 0.,
        water: None,
    },
    Kind {
        label: "Wet sand",
        soil: SAND,
        moisture: 0.7,
        packed: 0.18,
        top: 0.,
        water: Some(-0.25),
    },
    Kind {
        label: "Mud",
        soil: MUD,
        moisture: 0.85,
        packed: 0.,
        top: 0.,
        water: Some(-0.1),
    },
    Kind {
        label: "Flooded mud",
        soil: MUD,
        moisture: 1.,
        packed: 0.,
        top: -0.25,
        water: Some(-0.05),
    },
];
const SAND: [f64; 4] = [0.003, 0.969, 0.028, 0.];
const MUD: [f64; 4] = [0.04, 0.06, 0.25, 0.65];
/// Depth of the troughs, m.
const DEEP: f64 = 0.8;
/// Loose stones on the rolled ways between them, m.
const ROLLED: f64 = 0.02;

/// What the lab calls a place.
pub fn name(at: Location) -> &'static str {
    let [x, _, z] = at.relative_to(Location::ZERO);
    strip([x, z]).map_or("Rolled ground", |(i, _)| STRIPS[i].label)
}
pub fn poles() -> Vec<Pole> {
    strips::poles(|_| 0.)
}
/// Kerbs on the apron for wheel-climb tests, a rock patch beside the strips, and natural
/// rocks on the surrounding stony hills. All six strips, lanes, poles and berths stay clear.
pub fn things() -> Vec<Thing> {
    let mut all = Vec::new();
    // Cast-concrete proving-ground kerbs along the open west apron: full-width double bars
    // sunk past their vertical toe so the chamfered face starts at gravel level (~10 cm proud,
    // climbable cleanly at 20 km/h), staggered articulation kerbs, angled crossings, and a
    // taller step kerb before the rock-crawl garden.
    for z in [18., 25., 32., 39.] {
        for x in [-53.45, -50.95] {
            all.push(
                Thing::new(&kinds::WHEEL_STOP, [x, z], 0.)
                    .scaled(1.35)
                    .sunk(0.04),
            );
        }
    }
    for (x, z) in [(-53.4, 44.5), (-51.0, 47.5), (-53.4, 50.5), (-51.0, 53.5)] {
        all.push(
            Thing::new(&kinds::WHEEL_STOP, [x, z], 0.)
                .scaled(1.3)
                .sunk(0.038),
        );
    }
    for (z, yaw) in [(58.5, 0.35), (64.5, -0.35)] {
        all.push(
            Thing::new(&kinds::WHEEL_STOP, [-52.2, z], yaw)
                .scaled(1.35)
                .sunk(0.04),
        );
    }
    all.push(
        Thing::new(&kinds::WHEEL_STOP, [-52.2, 69.5], 0.)
            .scaled(1.5)
            .sunk(0.04),
    );
    // Kerbs edging the near apron behind the starting line and along the east border.
    for i in 0..6 {
        let mid = strips::middle(i);
        for side in [-1.3, 1.3] {
            all.push(Thing::new(&kinds::WHEEL_STOP, [mid + side, -2.5], 0.).scaled(1.3));
        }
    }
    for z in [30., 36., 42., 48., 54.] {
        all.push(Thing::new(&kinds::WHEEL_STOP, [46.8, z], FRAC_PI_2).scaled(1.4));
    }
    // Accent boulders at the stony foot of the hills beyond the field.
    let boulders = [&kinds::BOULDER_A, &kinds::BOULDER_B, &kinds::BOULDER_C];
    for (k, (at, across)) in [
        ([-68., 28.], 2.1),
        ([-69., 95.], 2.6),
        ([53., 48.], 2.5),
        ([54., 135.], 3.1),
        ([-12., 212.], 2.9),
        ([24., 214.], 2.4),
    ]
    .into_iter()
    .enumerate()
    {
        let kind = boulders[k % boulders.len()];
        let scale = across / (2. * kind.body().wide);
        all.push(
            Thing::new(kind, at, 1.3 * k as f64)
                .scaled(scale)
                .sunk(0.28 * kind.body().high * scale),
        );
    }
    // Interlocking rock-crawl garden on the west apron past the kerbs: wheel-height boulder
    // clusters staggered across the track with medium approach rocks wedged around them.
    for (k, (at, across)) in [
        ([-53.8, 75.5], 1.45),
        ([-52.1, 76.4], 1.30),
        ([-50.4, 77.2], 1.65),
        ([-54.8, 78.2], 1.25),
        ([-51.3, 81.5], 1.75),
        ([-49.6, 82.6], 1.40),
        ([-53.2, 83.4], 1.55),
        ([-55.0, 84.8], 1.35),
        ([-52.4, 87.8], 1.85),
        ([-50.5, 88.9], 1.50),
        ([-54.3, 89.6], 1.60),
        ([-51.8, 91.2], 1.30),
        ([-49.8, 94.5], 1.90),
        ([-51.9, 95.6], 1.55),
        ([-53.9, 96.4], 1.70),
        ([-55.4, 97.5], 1.40),
        ([-52.6, 100.8], 2.00),
        ([-50.3, 102.0], 1.60),
        ([-54.5, 102.8], 1.50),
        ([-51.6, 106.5], 1.80),
        ([-53.7, 108.0], 1.65),
        ([-49.9, 109.2], 1.45),
    ]
    .into_iter()
    .enumerate()
    {
        let kind = boulders[k % boulders.len()];
        let scale = across / (2. * kind.body().wide);
        all.push(
            Thing::new(kind, at, 1.7 * k as f64)
                .scaled(scale)
                .sunk(0.38 * kind.body().high * scale),
        );
    }
    let crawlers = [&kinds::ROCK_A, &kinds::ROCK_B, &kinds::ROCK_C];
    for (k, (at, across)) in [
        ([-52.7, 74.3], 0.90),
        ([-50.9, 75.6], 0.85),
        ([-53.4, 77.4], 1.00),
        ([-51.6, 79.6], 0.95),
        ([-54.1, 81.2], 0.88),
        ([-50.3, 84.3], 1.05),
        ([-52.6, 85.8], 0.92),
        ([-55.2, 87.3], 0.86),
        ([-50.1, 90.8], 1.00),
        ([-53.3, 92.6], 0.95),
        ([-51.1, 93.8], 0.85),
        ([-54.8, 94.9], 1.05),
        ([-50.7, 98.4], 0.95),
        ([-53.5, 99.3], 1.00),
        ([-51.3, 103.8], 0.92),
        ([-54.9, 105.2], 1.05),
        ([-52.8, 109.8], 0.95),
        ([-50.6, 111.4], 1.00),
    ]
    .into_iter()
    .enumerate()
    {
        let kind = crawlers[k % crawlers.len()];
        let scale = across / (2. * kind.body().wide);
        all.push(
            Thing::new(kind, at, 1.9 * k as f64)
                .scaled(scale)
                .sunk(0.24 * kind.body().high * scale),
        );
    }
    let rocks = strewn(kinds::ROCKS, 11, [[-170., -110.], [160., 290.]], |at| {
        let [x, z] = at;
        // A rock-crawl patch on the west apron past the kerbs.
        if (-57.5..-48.).contains(&x) && (73. ..126.).contains(&z) {
            return Some(Strewn {
                stones: 36.,
                largest: 1.1,
            });
        }
        let out = beyond(at);
        if out < 3.5 {
            return None;
        }
        let stony = smooth(0.05, 0.5, hills(at, 31., 45)).max(crags(at));
        let stones = (0.6 + 4. * stony) * smooth(3.5, 16., out);
        (stones > 0.1).then_some(Strewn {
            stones,
            largest: 1.0 + 1.8 * stony,
        })
    });
    let all_poles = poles();
    let starts: Vec<_> = super::GROUNDS.iter().flat_map(|s| s.berths).collect();
    let dist = |a: [f64; 2], b: [f64; 2]| (a[0] - b[0]).hypot(a[1] - b[1]);
    let wide = |t: &Thing| t.kind.body().wide * t.scale;
    let rocks: Vec<_> = rocks
        .into_iter()
        .filter(|rock| {
            let r = wide(rock);
            let [x, z] = rock.at;
            let gap = if (-58. ..-47.5).contains(&x) && (72. ..128.).contains(&z) {
                0.15
            } else {
                0.6
            };
            let clear_built = all.iter().all(|t| dist(t.at, rock.at) > wide(t) + r + gap);
            let clear_berths = starts.iter().all(|b| dist(b.at, rock.at) > 4. + r);
            let clear_poles = all_poles.iter().all(|p| {
                let [px, _, pz] = p.at.relative_to(Location::ZERO);
                dist([px, pz], rock.at) > 1.5 + r
            });
            let in_lanes = (-45. - r..45. + r).contains(&x) && (-1. - r..185. + r).contains(&z);
            clear_built && clear_berths && clear_poles && !in_lanes
        })
        .collect();
    all.extend(rocks);
    all
}
pub fn world(_: &super::Site, _: u32) -> Domain {
    Domain::new_with_pickup(super::Air(AIR, column))
}
fn column(at: [f64; 2]) -> Column {
    let rolled = |height, soil: [f64; 4]| Column {
        height,
        soil,
        compaction: 0.6,
        moisture: 0.1,
        hardness: 0.95,
        ..Column::default()
    };
    if let Some((i, inside)) = strip(at) {
        let kind = &STRIPS[i];
        // The troughs have banks of 1 in 3.
        let depth = mix(ROLLED, DEEP + kind.top, smooth(0., 2.4, inside));
        let height = mix(0., kind.top, smooth(0., 2.4, inside));
        return Column {
            compaction: kind.packed,
            moisture: kind.moisture,
            water_level: kind.water,
            ..rolled(height, kind.soil.map(|m| m * depth))
        };
    }
    let out = beyond(at);
    if out <= 0. {
        return rolled(0., [ROLLED, 0., 0., 0.]);
    }
    // Dirt on the hills, stony in places.
    let stony = 0.7 * smooth(0.1, 0.5, hills(at, 31., 45));
    let cover = mix(ROLLED, 0.4, smooth(0., 12., out)) * (1. - crags(at));
    Column {
        joints: 0.3,
        ..rolled(
            land(at),
            [stony, 0.1 * (1. - stony), 0.9 * (1. - stony), 0.].map(|m| m * cover),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::field::Field;

    /// Each strip is what its place in the panel says, and a field on which nobody
    /// moved stays as it was laid, water too.
    #[test]
    fn strips_are_where_their_places_say_and_rest() {
        let map = crate::maps::find("grounds").unwrap();
        for (i, kind) in STRIPS.iter().enumerate() {
            let site = map
                .sites
                .iter()
                .find(|s| s.label == kind.label)
                .expect(kind.label);
            let at = site.berths[0].at;
            assert_eq!(name(Location::new(at[0], 0., at[1] + 10.)), kind.label);
            let mut field = Field::new(map, site, 42, None);
            let world = &mut field.world;
            let places = (0..40).map(|k| {
                Location::new(
                    strips::middle(i) + f64::from(k % 5) * 1.4 - 2.8,
                    0.,
                    18. + f64::from(k),
                )
            });
            let look = |w: &Domain| {
                places
                    .clone()
                    .map(|at| {
                        let s = w.sample(at);
                        [s.height, s.water]
                    })
                    .collect::<Vec<_>>()
            };
            let before = look(world);
            for _ in 0..240 {
                world.step(
                    1. / 60.,
                    oxel_ground::Controls {
                        brake: true,
                        ..Default::default()
                    },
                );
            }
            for (k, (was, now)) in before.iter().zip(look(world)).enumerate() {
                let moved = (now[0] - was[0]).abs().max((now[1] - was[1]).abs());
                assert!(moved < 2e-3, "{} moved by {moved} m at {k}", kind.label);
            }
            assert_eq!(
                before[20][1] > 0.1,
                kind.label == "Flooded mud",
                "{}: {:?}",
                kind.label,
                before[20]
            );
        }
    }

    #[test]
    fn kerbs_and_rocks_leave_strips_lanes_and_berths_clear() {
        let all = things();
        let kerbs = all.iter().filter(|t| t.kind == &kinds::WHEEL_STOP).count();
        let rocks = all
            .iter()
            .filter(|t| kinds::ROCKS.contains(&t.kind))
            .count();
        assert!(kerbs >= 20, "only {kerbs} kerbs");
        assert!(rocks >= 100, "only {rocks} rocks");
        let all_poles = poles();
        let starts: Vec<_> = super::super::GROUNDS
            .iter()
            .flat_map(|s| s.berths)
            .collect();
        for thing in &all {
            let r = thing.kind.body().wide * thing.scale;
            let [x, z] = thing.at;
            assert!(
                strip(thing.at).is_none(),
                "{} on a strip at {:?}",
                thing.kind.name,
                thing.at
            );
            assert!(
                !((-44.5..44.5).contains(&x) && (0. ..185.).contains(&z)),
                "{} in a driving lane at {:?}",
                thing.kind.name,
                thing.at
            );
            for berth in &starts {
                let d = (berth.at[0] - x).hypot(berth.at[1] - z);
                assert!(
                    d > 3.5 + r,
                    "{} too close to {} berth ({d:.2} m)",
                    thing.kind.name,
                    berth.craft
                );
            }
            for pole in &all_poles {
                let [px, _, pz] = pole.at.relative_to(Location::ZERO);
                let d = (px - x).hypot(pz - z);
                assert!(
                    d > 1.2 + r,
                    "{} too close to pole ({d:.2} m)",
                    thing.kind.name
                );
            }
        }
    }
}
