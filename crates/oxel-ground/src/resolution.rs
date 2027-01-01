//! Simulation demand on the horizontal tile lattice. A zone tests the tile
//! centre at its authored elevation, so changing pitch cannot move the boundary.
mod table;
use crate::{
    CELL, Location,
    atlas::{Key, SIDE, TILE, add, tile},
    site::Site,
};
pub use table::{Reach, Resolution, ResolutionShape, ResolutionZone};

/// Bound both the number of tests per tile and the entire additional
/// working set. Unpinned regions are only visited near existing centres.
const MAX_ZONES: usize = 64;
const MAX_PINNED: i128 = 1024;

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Coverage {
    pub table: Resolution,
    pub zones: Vec<ResolutionZone>,
    pub driver_y: f64,
    pub focus_y: f64,
    /// In the same order as the atlas's additional centres. Stored separately
    /// so checkpoints written before height limits can retain their tile keys.
    pub heights: Vec<f64>,
}

fn radius(zone: &ResolutionZone) -> Key {
    let [x, _, z] = zone.shape.half_widths();
    [x, z].map(|d| (d / TILE).ceil() as i128)
}

impl Coverage {
    pub fn accepts(zones: &[ResolutionZone]) -> bool {
        if zones.len() > MAX_ZONES {
            return false;
        }
        let mut budget = MAX_PINNED;
        for zone in zones {
            let p = zone.centre;
            if !zone.table.valid()
                || p.chart != 0
                || !(0.0..CELL).contains(&p.local[0])
                || !(0.0..CELL).contains(&p.local[2])
                || !p.local[1].is_finite()
                || !zone
                    .shape
                    .half_widths()
                    .iter()
                    .all(|d| d.is_finite() && *d > 0.)
            {
                return false;
            }
            if zone.pin {
                let [x, z] = radius(zone);
                if x > MAX_PINNED
                    || z > MAX_PINNED
                    || p.cell
                        .iter()
                        .any(|&k| k.unsigned_abs() > i128::MAX as u128 / 2)
                {
                    return false;
                }
                budget -= (2 * x + 1) * (2 * z + 1);
                if budget < 0 {
                    return false;
                }
            }
        }
        true
    }

    pub fn valid(&self, centres: usize) -> bool {
        self.table.valid()
            && Self::accepts(&self.zones)
            && self.heights.len() == centres
            && self.heights.iter().all(|h| h.is_finite())
            && self.driver_y.is_finite()
            && self.focus_y.is_finite()
    }

    pub fn uses_height(&self) -> bool {
        self.table.uses_height() || self.zones.iter().any(|z| z.table.uses_height())
    }

    pub fn extent(&self) -> Key {
        self.zones.iter().fold(self.table.extent(), |[x, z], zone| {
            let [u, v] = zone.table.extent();
            [x.max(u), z.max(v)]
        })
    }

    fn at(&self, site: &Site, key: Key) -> (&Resolution, f64, bool) {
        if self.zones.is_empty() && !self.table.uses_height() {
            return (&self.table, 0., false);
        }
        let cell = key.map(|k| k * SIDE as i128 + SIDE as i128 / 2);
        // A distant zone should not sample the local generator on every
        // replan. Ask for the vertical coordinate only after a horizontal hit.
        let elevation = std::cell::OnceCell::new();
        let height = || *elevation.get_or_init(|| site.initial(cell).layer.height());
        for zone in self.zones.iter().rev() {
            let p = zone.centre;
            let delta = |i: usize| cell[i].saturating_sub(p.cell[i]) as f64 * CELL - p.local[2 * i];
            let [x, z] = [delta(0), delta(1)];
            let [east, _, north] = zone.shape.half_widths();
            if x.abs() <= east
                && z.abs() <= north
                && zone.shape.contains([x, height() - p.local[1], z])
            {
                return (&zone.table, height(), zone.pin);
            }
        }
        let y = if self.table.uses_height() {
            height()
        } else {
            0.
        };
        (&self.table, y, false)
    }

    /// Every tile that could come into reach around `c`, whatever its height.
    pub fn window(&self, c: Key) -> impl Iterator<Item = Key> + use<> {
        let [east, north] = self.extent();
        (-north..=north).flat_map(move |z| (-east..=east).map(move |x| add(c, x, z)))
    }

    /// The level of one tile of that window, if it is in reach.
    pub fn level(&self, site: &Site, c: Key, y: f64, key: Key) -> Option<usize> {
        let (table, height, _) = self.at(site, key);
        let [x, z] = [0, 1].map(|k| (key[k] - c[k]) as f64 * TILE);
        Some(table.step([x, height - y, z])?.ilog2() as usize)
    }

    pub fn around(&self, site: &Site, c: Key, y: f64, set: &mut impl FnMut(Key, usize)) {
        for key in self.window(c) {
            if let Some(level) = self.level(site, c, y, key) {
                set(key, level);
            }
        }
    }

    pub fn pins(&self, site: &Site, set: &mut impl FnMut(Key, usize)) {
        for zone in self.zones.iter().filter(|z| z.pin) {
            let c = tile(zone.centre.cell);
            let [east, north] = radius(zone);
            for z in -north..=north {
                for x in -east..=east {
                    let key = add(c, x, z);
                    if self.at(site, key).2 {
                        set(key, 0);
                    }
                }
            }
        }
    }
}

pub(crate) fn height(p: Location) -> f64 {
    if p.local[1].is_finite() {
        p.local[1]
    } else {
        0.
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain, atlas::local};

    #[test]
    fn live_eight_to_one_seam_keeps_fine_edits_and_all_stocks() {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
        let p = Location::at_cell(32, 0);
        let mut cell = world.physics_cell(p.cell);
        cell.layer.soil = [0.01, 0.02, 0.03, 0.04];
        cell.env.water.depth = 0.25;
        cell.env.snow_swe = 0.03;
        cell.env.snow_depth = 0.12;
        cell.sync();
        let map = &mut world.bed.map;
        let t = &mut map.patches[map.ids[&tile(p.cell)]];
        t.data[local(p.cell)] = cell;
        t.touch_cell(map.serial, local(p.cell));
        let before = world.inventory();
        assert!(before.water_equivalent_m3() > 0.);
        let mut table = world.resolution();
        table.fine.x = TILE;
        table.half.x = TILE;
        table.quarter.x = TILE;
        for adaptive in [true, false, true, false] {
            table.adaptive = adaptive;
            assert!(world.set_resolution(table));
            let step = if adaptive { 8. } else { 1. };
            assert_eq!(world.active_pitch(p), Some(step * CELL));
            assert_eq!(world.active_pitch(Location::at_cell(31, 0)), Some(CELL));
            assert_eq!(world.physics_cell(p.cell), cell);
            assert_eq!(world.inventory(), before);
        }
    }
}
