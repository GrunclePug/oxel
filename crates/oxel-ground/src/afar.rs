//! What undisturbed ground looks like at any place and spacing, for a picture
//! that shows more of far land than the vertices of the mesh know.
use crate::{CELL, atlas::Key, ground::GroundCell, projection::mineral, site::Site};
use std::sync::Arc;

/// Bytes of a texel in the order of [`Untouched::read`].
pub const TEXEL: usize = 16;
/// Slopes from below zero to this, both ways, fit a texel.
pub const STEEPEST: f64 = 4.;

/// The land of a world as it was before anybody came. It can be read on any thread.
#[derive(Clone)]
pub struct Untouched(Arc<Site>);

impl Untouched {
    /// Nothing for a closed box or for land that is the same everywhere.
    pub(crate) fn of(site: &Site) -> Option<Self> {
        (site.walls().is_none() && site.repeated().is_none()).then(|| Self(Arc::new(site.clone())))
    }

    /// Whether both are the same land.
    pub fn same(&self, other: &Self) -> bool {
        self.0.same(&other.0)
    }

    /// The looks of `size` texels from `low` on, row by row along Z. A texel is a square
    /// of `1 << level` cells, and `low` counts such squares.
    ///
    /// Each has 16 bytes: shares of gravel, sand and dirt in the soil and how much soil
    /// hides the rock, then grass, dry grass, moss and litter, then snow, crowns, asphalt
    /// and one that is always full, and last the rise towards +X and +Z in 16 bits each,
    /// high byte first.
    pub fn read(&self, level: u32, low: Key, size: [usize; 2], out: &mut Vec<u8>) {
        self.read_while(level, low, size, out, || true);
    }

    /// Like [`Self::read`], but stop when the reader leaves. A cancelled
    /// rectangle appends nothing.
    pub fn read_while(
        &self,
        level: u32,
        low: Key,
        size: [usize; 2],
        out: &mut Vec<u8>,
        mut wanted: impl FnMut() -> bool,
    ) -> bool {
        let [wide, deep] = size.map(|n| n + 2);
        let cell = |k: usize, i: usize| ((low[k] + i as i128 - 1) << level) + ((1 << level) >> 1);
        let across = 2. * CELL * (1_u64 << level) as f64;
        let start = out.len();
        out.reserve(size[0] * size[1] * TEXEL);
        // The centred slope only needs three rows. Keep the height and
        // packed appearance, leaving the other state of each column behind.
        let mut rows = [(); 3].map(|_| Vec::with_capacity(wide));
        for z in 0..deep {
            let [back, here, front] = &mut rows;
            front.clear();
            for x in 0..wide {
                // On a planet even one row can cross many unmade regions.
                if !wanted() {
                    out.truncate(start);
                    return false;
                }
                let c = self.0.initial([cell(0, x), cell(1, z)]);
                front.push((c.layer.height() + c.env.snow_depth, looks(&c)));
            }
            if z >= 2 {
                for x in 1..wide - 1 {
                    out.extend(here[x].1);
                    for rise in [here[x + 1].0 - here[x - 1].0, front[x].0 - back[x].0] {
                        out.extend(packed(rise / across).to_be_bytes());
                    }
                }
            }
            rows.rotate_left(1);
        }
        true
    }
}

fn packed(slope: f64) -> u16 {
    ((slope / STEEPEST).clamp(-1., 1.) * 32767. + 32768.).round() as u16
}

fn looks(cell: &GroundCell) -> [u8; 12] {
    let areas = mineral(cell.layer.soil);
    let soil = areas.iter().sum::<f64>();
    let kinds = if soil > 0. {
        areas.map(|a| a / soil)
    } else {
        // As the shader has it for bare rock.
        [0., 1., 0., 0.]
    };
    let snow = oxel_soil::snow::opacity(cell.env.snow_swe);
    let [green, dry, moss, litter] = cell.turf;
    [
        kinds[0],
        kinds[1],
        kinds[2],
        soil,
        green,
        dry,
        moss,
        litter,
        snow,
        cell.crowns,
        cell.asphalt,
        1.,
    ]
    .map(|v| (v.clamp(0., 1.) * 255.).round() as u8)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::divide::Scenario;
    use std::sync::atomic::{AtomicUsize, Ordering};

    #[test]
    fn leaving_stops_even_the_first_row_of_far_land() {
        #[derive(Default)]
        struct Count(AtomicUsize);
        impl crate::Geology for Count {
            fn column(&self, _: Key) -> crate::Column {
                self.0.fetch_add(1, Ordering::Relaxed);
                crate::Column::default()
            }
        }
        let count = Arc::new(Count::default());
        let land = Untouched::of(&Site::new(count.clone())).expect("open land");
        let mut out = vec![7];
        for limit in [3, 4096] {
            count.0.store(0, Ordering::Relaxed);
            let finished = land.read_while(9, [0, 0], [1024, 8], &mut out, || {
                count.0.load(Ordering::Relaxed) < limit
            });
            assert_eq!(count.0.load(Ordering::Relaxed), limit);
            assert!(!finished);
            assert_eq!(out, [7]);
        }
    }

    #[test]
    fn every_box_keeps_the_column_and_its_two_centred_slopes() {
        let land = Untouched::of(&Site::divide(Scenario::ProvingGround, 42)).expect("open land");
        for level in 0..10 {
            let low = [-3, 4];
            let mut rectangle = vec![99];
            land.read(level, low, [7, 5], &mut rectangle);
            let mut expected = vec![99];
            for z in low[1]..low[1] + 5 {
                for x in low[0]..low[0] + 7 {
                    let at = |x, z| {
                        let centre = |v: i128| (v << level) + ((1 << level) >> 1);
                        land.0.initial([centre(x), centre(z)])
                    };
                    let height = |x, z| {
                        let c = at(x, z);
                        c.layer.height() + c.env.snow_depth
                    };
                    expected.extend(looks(&at(x, z)));
                    for slope in [
                        height(x + 1, z) - height(x - 1, z),
                        height(x, z + 1) - height(x, z - 1),
                    ] {
                        expected.extend(
                            packed(slope / (2. * CELL * f64::from(1 << level))).to_be_bytes(),
                        );
                    }
                }
            }
            assert_eq!(rectangle, expected);
        }
    }

    #[test]
    fn neighbouring_reads_agree_and_know_the_slope() {
        let land = Untouched::of(&Site::divide(Scenario::ProvingGround, 42)).expect("open land");
        let (mut all, mut part) = (vec![], vec![]);
        for level in [0, 5] {
            all.clear();
            part.clear();
            land.read(level, [-40, 900], [32, 8], &mut all);
            land.read(level, [-24, 904], [16, 1], &mut part);
            assert_eq!(all[(4 * 32 + 16) * TEXEL..][..16 * TEXEL], part);
            let at = |i: i128| {
                let x = ((-24 + i) << level) + ((1 << level) >> 1);
                let z = (904 << level) + ((1 << level) >> 1);
                let cell = land.0.initial([x, z]);
                cell.layer.height() + cell.env.snow_depth
            };
            let rise = (at(4) - at(2)) / (2. * CELL * f64::from(1 << level));
            let told = u16::from_be_bytes([part[3 * TEXEL + 12], part[3 * TEXEL + 13]]);
            assert!((f64::from(told) - 32768.) / 32767. * STEEPEST - rise < 2e-4);
        }
    }

    #[test]
    fn closed_boxes_and_endless_plains_have_nothing_more_to_show() {
        let site = Site::divide(Scenario::ProvingGround, 42);
        let walls = [crate::Location::ZERO, crate::Location::new(3., 0., 3.)];
        assert!(Untouched::of(&site.within(walls, false)).is_none());
    }
}
