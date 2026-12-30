//! A field with one strip for each kind of ground, side by side: what a wheel does on
//! one and on the next, within a minute. Each strip fills a trough in smooth rock, so
//! the water of the wet ones stays in them. All but the flooded one lie flush.
pub mod noise;
pub mod strips;
use noise::{hills, mix, smooth};
use oxel_ground::{CELL, Column, Geology, Location};
use strips::{beyond, crags, land, strip};

pub struct Grounds;
impl Geology for Grounds {
    fn column(&self, cell: [i128; 2]) -> Column {
        column(cell.map(|c| (c as f64 + 0.5) * CELL))
    }
    fn temperature(&self) -> f64 {
        AIR
    }
}

pub const AIR: f64 = 16.;

pub struct Kind {
    pub label: &'static str,
    /// Shares of gravel, sand, silt and clay, and how full of water its pores are.
    soil: [f64; 4],
    moisture: f64,
    packed: f64,
    /// Height of its top and level of its water, m.
    top: f64,
    water: Option<f64>,
}
/// From +X to -X. The sand is that of the coast on Divide, the mud that of its bog.
pub const STRIPS: [Kind; 6] = [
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
/// How far rolled gravel from the verges spills raggedly onto dry dirt and dry sand, m.
const SPILL_MIN: f64 = 0.25;
const SPILL_MAX: f64 = 2.20;

/// What the lab calls a place.
pub fn name(at: Location) -> &'static str {
    let [x, _, z] = at.relative_to(Location::ZERO);
    strip([x, z]).map_or("Rolled ground", |(i, _)| STRIPS[i].label)
}
pub fn column(at: [f64; 2]) -> Column {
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
        let mut soil = kind.soil;
        let mut compaction = kind.packed;
        let mut moisture = kind.moisture;
        // Let the rolled gravel verge spill irregularly 1–2 m onto dry dirt and dry sand
        // in both physics and drawn soil, staying outside the ±2.8 m strip test core.
        if kind.water.is_none() && kind.soil[0] < 0.5 && inside < SPILL_MAX {
            let edge = smooth(-0.35, 0.35, hills(at, 5.2, 61) + 0.45 * hills(at, 1.9, 62));
            let reach = mix(SPILL_MIN, SPILL_MAX, edge);
            let spill = 1. - smooth(0., reach, inside);
            if spill > 0. {
                soil = [
                    mix(soil[0], 1., spill),
                    soil[1] * (1. - spill),
                    soil[2] * (1. - spill),
                    soil[3] * (1. - spill),
                ];
                compaction = mix(compaction, 0.6, spill);
                moisture = mix(moisture, 0.1, spill);
            }
        }
        return Column {
            compaction,
            moisture,
            water_level: kind.water,
            ..rolled(height, soil.map(|m| m * depth))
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
