//! Values visible at the scale of a tyre. The server's terrain solver and
//! exact checkpoint never read these rounded values.
use oxel_ground::{GroundCell, Location};
use serde::{Deserialize, Serialize};
pub type Key = [i128; 2];
pub type Cell = (Key, Option<Surface>);

/// Half-width, in 16-cell tiles. Only the server chooses the centre.
const REACH: i128 = 12;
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
const MM: f64 = 1000.;
const LEVELS: f64 = 64.;
impl Surface {
    pub fn between(base: &GroundCell, cell: &GroundCell) -> Option<Self> {
        let mm = |d: f64| (d * MM).round() as i32;
        let fraction = |d: f64| (d * LEVELS).round() as i16;
        let p = Self {
            bed: mm(cell.layer.height() - base.layer.height()),
            water: mm(cell.env.water.depth - base.env.water.depth),
            snow: mm(cell.env.snow_depth - base.env.snow_depth),
            rut: mm(cell.layer.rut - base.layer.rut),
            pressed: fraction(cell.layer.compaction - base.layer.compaction),
            wet: fraction(cell.layer.moisture - base.layer.moisture),
        };
        (p.bed != 0 || p.water != 0 || p.snow != 0 || p.rut != 0 || p.pressed != 0 || p.wet != 0)
            .then_some(p)
    }
    pub fn apply(self, mut base: GroundCell) -> GroundCell {
        let layer = &mut base.layer;
        let height = layer.height() + f64::from(self.bed) / MM;
        layer.compaction = (layer.compaction + f64::from(self.pressed) / LEVELS).clamp(0., 1.);
        layer.moisture = (layer.moisture + f64::from(self.wet) / LEVELS).clamp(0., 1.);
        layer.rut += f64::from(self.rut) / MM;
        let depth = layer.depth();
        if depth > 0. {
            let share = (height - layer.bed).max(0.) / depth;
            layer.soil = layer.soil.map(|v| v * share);
        }
        layer.bed = height - layer.depth();
        base.env.water.depth = (base.env.water.depth + f64::from(self.water) / MM).max(0.);
        base.env.snow_depth = (base.env.snow_depth + f64::from(self.snow) / MM).max(0.);
        base.sync();
        base
    }
}
