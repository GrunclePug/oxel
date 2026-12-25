//! One column of soil under a plate, without a world around it. For
//! experiments on how soil carries and shears, at the paper's own plate size.
use terrain_soil::native::{BULK_DENSITY, Layer, Strength};

pub const GRAVEL: usize = 0;
pub const SAND: usize = 1;
pub const DIRT: usize = 2;
pub const MUD: usize = 3;
/// kg/m³ of quartz grains.
const GRAIN: f64 = 2650.;

/// A bed of one mineral, 0.6 m deep before it is packed. Compaction goes from 0,
/// loose, to 1, as dense as traffic makes it. Moisture is the filled share of
/// the pores.
pub fn bed(mineral: usize, compaction: f64, moisture: f64) -> Layer {
    let mut soil = [0.; 4];
    soil[mineral] = 0.6;
    Layer {
        soil,
        compaction,
        moisture,
        ..Layer::default()
    }
}

/// The compaction that gives this dry density in kg/m³, as far as the engine goes.
pub fn compaction(mineral: usize, density: f64) -> f64 {
    let [loose, dense] = [0., 1.].map(|c| bed(mineral, c, 0.).density());
    ((1. - loose / density) / (1. - loose / dense)).clamp(0., 1.)
}

/// The filled share of the pores at a water content in kg per kg of dry soil.
pub fn moisture(density: f64, water: f64) -> f64 {
    (water * density / 1000. / (1. - density / GRAIN)).min(1.)
}

/// Loose density in kg/m³.
pub fn loose(mineral: usize) -> f64 {
    BULK_DENSITY[mineral]
}

pub fn strength(bed: &Layer, pressure: f64, width: f64) -> Strength {
    bed.strength(pressure, width)
}

/// Pressure in Pa that sinks a plate of this width this deep, both in m.
pub fn pressure(bed: &Layer, width: f64, depth: f64) -> f64 {
    let (mut low, mut high) = (0., 1e8);
    for _ in 0..80 {
        let middle = 0.5 * (low + high);
        if strength(bed, middle, width).sinkage < depth {
            low = middle;
        } else {
            high = middle;
        }
    }
    high
}

/// Shear stress in Pa that the bed gives under this normal stress.
pub fn shear(bed: &Layer, normal: f64, width: f64) -> f64 {
    strength(bed, normal, width).shear_pa
}
