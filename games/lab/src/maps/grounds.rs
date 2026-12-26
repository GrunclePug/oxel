//! A field with one strip for each kind of ground, side by side: what a wheel does on
//! one and on the next, within a minute. Each strip fills a trough in smooth rock, so
//! the water of the wet ones stays in them. All but the flooded one lie flush.
use super::{
    Pole,
    noise::{hills, mix, smooth},
    strips::{self, beyond, crags, land, strip},
};
use oxel_ground::{Column, Domain, Location};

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
}
