//! Values visible at the scale of a tyre. The server's terrain solver and
//! exact checkpoint never read these rounded values.
use oxel_ground::{GroundCell, Location};
use serde::{Deserialize, Serialize};
pub type Key = [i128; 2];
pub type Cell = (Key, Option<Surface>);

/// Half-width, in 16-cell tiles. Only the server chooses the centre.
const REACH: i128 = 5;
pub fn tile(key: Key) -> Key {
    key.map(|n| n.div_euclid(16))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Window {
    pub centre: Key,
    pub root: oxel_chunks::Digest,
}
impl Window {
    pub fn new(at: Location, root: oxel_chunks::Digest) -> Self {
        Self {
            centre: tile(at.cell),
            root,
        }
    }
    pub fn contains(&self, key: Key) -> bool {
        key.into_iter()
            .zip(self.centre)
            .all(|(x, y)| x.abs_diff(y) <= REACH as u128)
    }
    pub fn corners(&self) -> [Key; 2] {
        [-REACH, REACH].map(|d| self.centre.map(|x| x + d))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Surface {
    bed: i32,
    water: i32,
    snow: i32,
    rut: i32,
    pressed: i16,
    wet: i16,
}

// Round the difference from the unedited generator. A uniformly sloped
// beach must not turn into a staircase just because a wheel passed.
const UNITS_PER_METRE: f64 = 500.;
const LEVELS: f64 = 32.;
/// Unrounded generator values used to project a cell. A host needs only
/// these six numbers when a wheel or wave returns to the same cell.
#[derive(Clone, Copy)]
pub(crate) struct Base {
    height: f64,
    water: f64,
    snow: f64,
    rut: f64,
    compaction: f64,
    moisture: f64,
}

impl Base {
    pub fn read(cell: &GroundCell) -> Self {
        Self {
            height: cell.layer.height(),
            water: cell.env.water.depth,
            snow: cell.env.snow_depth,
            rut: cell.layer.rut,
            compaction: cell.layer.compaction,
            moisture: cell.layer.moisture,
        }
    }

    pub fn difference(self, cell: &GroundCell) -> Option<Surface> {
        let mm = |d: f64| (d * UNITS_PER_METRE).round() as i32;
        let fraction = |d: f64| (d * LEVELS).round() as i16;
        let p = Surface {
            bed: mm(cell.layer.height() - self.height),
            water: mm(cell.env.water.depth - self.water),
            snow: mm(cell.env.snow_depth - self.snow),
            rut: mm(cell.layer.rut - self.rut),
            pressed: fraction(cell.layer.compaction - self.compaction),
            wet: fraction(cell.layer.moisture - self.moisture),
        };
        (p.bed != 0 || p.water != 0 || p.snow != 0 || p.rut != 0 || p.pressed != 0 || p.wet != 0)
            .then_some(p)
    }
}

impl Surface {
    pub fn between(base: &GroundCell, cell: &GroundCell) -> Option<Self> {
        Base::read(base).difference(cell)
    }

    pub fn apply(self, mut base: GroundCell) -> GroundCell {
        let layer = &mut base.layer;
        let height = layer.height() + f64::from(self.bed) / UNITS_PER_METRE;
        layer.compaction = (layer.compaction + f64::from(self.pressed) / LEVELS).clamp(0., 1.);
        layer.moisture = (layer.moisture + f64::from(self.wet) / LEVELS).clamp(0., 1.);
        layer.rut += f64::from(self.rut) / UNITS_PER_METRE;
        let depth = layer.depth();
        if depth > 0. {
            let share = (height - layer.bed).max(0.) / depth;
            layer.soil = layer.soil.map(|v| v * share);
        }
        layer.bed = height - layer.depth();
        base.env.water.depth =
            (base.env.water.depth + f64::from(self.water) / UNITS_PER_METRE).max(0.);
        base.env.snow_depth =
            (base.env.snow_depth + f64::from(self.snow) / UNITS_PER_METRE).max(0.);
        base.sync();
        base
    }
}

// Consecutive samples usually share one coordinate, even far from the
// origin. Store the gaps together and compress the value stream separately.
pub(crate) mod deltas {
    use super::*;
    use serde::{Deserializer, Serializer};

    pub fn serialize<S: Serializer>(cells: &[Cell], s: S) -> Result<S::Ok, S::Error> {
        let mut last = [0_i128; 2];
        let mut gaps = Vec::with_capacity(cells.len());
        let mut values = Vec::with_capacity(cells.len());
        for &(key, value) in cells {
            gaps.push([key[0].wrapping_sub(last[0]), key[1].wrapping_sub(last[1])]);
            values.push(value);
            last = key;
        }
        (gaps, values).serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Vec<Cell>, D::Error> {
        let (gaps, values): (Vec<Key>, Vec<Option<Surface>>) = Deserialize::deserialize(d)?;
        if gaps.len() != values.len() {
            return Err(serde::de::Error::custom("missing ground sample"));
        }
        let mut last = [0_i128; 2];
        Ok(gaps
            .into_iter()
            .zip(values)
            .map(|(gap, v)| {
                last = [last[0].wrapping_add(gap[0]), last[1].wrapping_add(gap[1])];
                (last, v)
            })
            .collect())
    }
}
