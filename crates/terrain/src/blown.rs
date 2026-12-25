//! What the wind asks of the [`Land`], tile by tile: what lies on top of each
//! cell, and what it takes from there or lays down.
use crate::{
    atlas::{Atlas, CellMask, Key, SIDE},
    cargo::deposit_snow,
    ground::GroundCell,
    Domain, Land, Particle, CELL,
};
use terrain_soil::native::BULK_DENSITY;
use terrain_vehicle::Cargo;

const CELLS: usize = SIDE * SIDE;
/// Which of the four minerals is sand.
const SAND: usize = 1;
/// Less than this is a dusting that covers nothing, kg/m² and m.
const DUSTING: f64 = 0.05;
const PUDDLE: f64 = 2e-3;
/// What the wind makes steeper than this may slide, 35 degrees. The laws of snow
/// and soil decide whether it does.
const STEEP: f64 = 0.7;
/// Snow that the wind has just laid down, kg/m³. It is what the mean density of
/// drifts, 522 - 304/(1.485 Y) (1 - exp(-1.485 Y)) for Y metres (Tabler 2003, eq.
/// 3.13), comes to at the top.
const LAID: f64 = 218.;

/// One cell as the wind finds it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Cover {
    /// Elevation of snow, ground or water, m.
    pub top: f64,
    pub what: Covering,
}
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Covering {
    /// Rock, asphalt, ice, gravel, dirt or mud.
    #[default]
    Firm,
    Water,
    /// kg/m² and kg/m³. Wet snow has started to melt or got rain.
    Snow {
        ice: f64,
        density: f64,
        celsius: f64,
        wet: bool,
    },
    /// kg/m² of loose sand, and the share of its pores that water fills.
    Sand {
        dry: f64,
        moisture: f64,
    },
}

impl Land {
    /// What lies on a tile, wherever the pickup and the camera are.
    pub fn covers(&self, tile: Key, covers: &mut [Cover; CELLS]) {
        let map = &self.0.map;
        let patch = map.ids.get(&tile).map(|&k| &map.patches[k]);
        if let Some(t) = patch.filter(|t| t.active && t.level == 0) {
            for (i, (cover, cell)) in covers.iter_mut().zip(&t.data).enumerate() {
                *cover = map.lies(cell, cell_of(tile, i));
            }
            return;
        }
        for (i, cover) in covers.iter_mut().enumerate() {
            *cover = self.cover(cell_of(tile, i));
        }
    }
    /// The same for one cell.
    pub fn cover(&self, cell: Key) -> Cover {
        self.0.map.lies_at(cell)
    }
    /// Share of the land that drops have hit and that is not dry again.
    pub fn rained(&self) -> f64 {
        self.0.map.damp.spots
    }
    /// Elevation of the cells of a tile before anything happened to it, m.
    pub fn untouched(&self, tile: Key) -> [f64; CELLS] {
        let cells = self.0.map.site.tile(tile);
        std::array::from_fn(|i| cells[i].env.water.bed)
    }
    /// Tiles that changed after a tick of [`Self::serial`], and with `since` 0 all
    /// that ever did.
    pub fn changed(&self, since: u64) -> Vec<Key> {
        let map = &self.0.map;
        let near = map
            .patches
            .iter()
            .filter(|t| t.altered && t.stamp > since)
            .map(|t| t.key);
        let far = (since == 0)
            .then(|| map.dormant.keys())
            .into_iter()
            .flatten();
        let mut all: Vec<_> = near.chain(far).collect();
        all.sort_unstable();
        all
    }
    /// The last tick that changed this tile, or 0.
    pub fn stamped(&self, tile: Key) -> u64 {
        let map = &self.0.map;
        map.ids.get(&tile).map_or(0, |&i| map.patches[i].stamp)
    }
    /// The corners of a closed box in cells, the high one beyond it.
    pub fn walls(&self) -> Option<[Key; 2]> {
        self.0.map.site.walls()
    }
    /// Lay grains down on each cell of a tile, or take them, in kg/m² of snow and
    /// of sand. Snow comes at so many degrees. Nothing is taken that is not
    /// there. You get what the ground really gave and took.
    pub fn settle(&mut self, tile: Key, came: [&[f64; CELLS]; 2], celsius: f64) -> [f64; 2] {
        let map = &mut self.0.map;
        let there = map
            .ids
            .get(&tile)
            .is_some_and(|&i| map.patches[i].active && map.patches[i].level == 0);
        let k = map.ensure(tile, 0);
        let (serial, now) = (map.serial, map.now);
        let t = &mut map.patches[k];
        let mut edited = CellMask::default();
        let old: [f64; CELLS] = std::array::from_fn(|i| t.data[i].env.water.bed);
        let area = CELL * CELL;
        let mut booked = [0.; 2];
        for i in 0..CELLS {
            let [snow, sand] = [came[0][i], came[1][i]];
            if snow == 0. && sand == 0. {
                continue;
            }
            edited.mark(i);
            let cell = &mut t.data[i];
            if snow > 0. {
                deposit_snow(
                    cell,
                    &Cargo {
                        snow_kg: snow * area,
                        snow_density: LAID,
                        snow_temperature: celsius,
                        ..Default::default()
                    },
                    area,
                    [0.; 2],
                    now,
                );
                booked[0] += snow * area;
            } else if snow < 0. {
                booked[0] -= take_snow(cell, -snow) * area;
            }
            if sand > 0. {
                let mut volume = [0.; 4];
                volume[SAND] = sand * area / BULK_DENSITY[SAND];
                cell.layer.deposit_moist(volume, area, [0.; 2], [0.; 3], 0.);
                booked[1] += sand * area;
            } else if sand < 0. {
                let depth = (-sand / BULK_DENSITY[SAND]).min(cell.layer.soil[SAND]);
                let mut gone = [0.; 4];
                gone[SAND] = depth;
                cell.layer.lose(gone);
                booked[1] -= depth * BULK_DENSITY[SAND] * area;
            }
            cell.sync();
        }
        if !edited.any() {
            return booked;
        }
        t.touch_cells(serial, edited);
        // Only what the wind itself made steep starts to move.
        let new: [f64; CELLS] = std::array::from_fn(|i| t.data[i].env.water.bed);
        let mut slides = false;
        for i in 0..CELLS {
            for j in [
                (i % SIDE < SIDE - 1).then_some(i + 1),
                (i / SIDE < SIDE - 1).then_some(i + SIDE),
            ]
            .into_iter()
            .flatten()
            {
                let (drop, was) = ((new[i] - new[j]).abs(), (old[i] - old[j]).abs());
                if drop > STEEP * CELL && drop > was + 1e-4 {
                    for c in [i, j] {
                        if t.data[c].env.snow_swe > 0. {
                            t.disturb_snow(c)
                        } else {
                            t.disturb(c)
                        }
                    }
                    slides = true;
                }
            }
        }
        if slides {
            t.awake = t.awake.max(1.);
        }
        // A far tile goes back to where it was.
        map.replan |= slides || !there;
        booked
    }
}

impl Atlas {
    fn lies_at(&self, cell: Key) -> Cover {
        self.lies(&self.full(cell), cell)
    }
    /// Grains that a drop has just hit stick together, long before the ground below is
    /// wet. So sand holds cell by cell as drops cover the land, in the same order for
    /// whoever asks.
    fn lies(&self, c: &GroundCell, cell: Key) -> Cover {
        let cover = lying(c);
        let sand = matches!(cover.what, Covering::Sand { .. });
        if sand && self.damp.sticks(cell) {
            Cover {
                what: Covering::Firm,
                ..cover
            }
        } else {
            cover
        }
    }
}

impl Domain {
    /// What lies on a cell between two ticks, while [`Self::ground`] holds a stand-in.
    ///
    /// ```
    /// use terrain::{Brush, Column, Domain, Location, Tool};
    ///
    /// let mut world = Domain::new_empty(|_: [f64; 2]| Column { soil: [0., 0.5, 0., 0.], ..Column::default() });
    /// let (at, before) = (Location::new(0.1, 0., 0.1), world.cover([0, 0]).top);
    /// world.brush(at, Brush { tool: Tool::Excavate, ..Brush::default() }, 0.5);
    /// world.step_empty(0.1, at);
    /// assert!(world.cover([0, 0]).top < before - 0.01);
    /// ```
    pub fn cover(&self, cell: [i128; 2]) -> Cover {
        self.bed.map.lies_at(cell)
    }
    /// Add to what [`Self::particles`] shows until the next tick begins. It is a
    /// picture alone: nothing lands, and nothing weighs anything.
    pub fn show(&mut self, particles: impl IntoIterator<Item = Particle>) {
        self.bed.debris.particles.extend(particles);
    }
}

fn cell_of(tile: Key, i: usize) -> Key {
    [
        tile[0] * SIDE as i128 + (i % SIDE) as i128,
        tile[1] * SIDE as i128 + (i / SIDE) as i128,
    ]
}
fn lying(c: &GroundCell) -> Cover {
    let (e, l) = (&c.env, &c.layer);
    let bed = e.water.bed;
    if e.water.depth > PUDDLE {
        return Cover {
            top: bed + e.water.depth,
            what: Covering::Water,
        };
    }
    let ice = 1000. * e.snow_swe;
    let what = if ice > DUSTING {
        Covering::Snow {
            ice,
            density: c.density(),
            celsius: e.snow_temp_c,
            wet: e.snow_liquid > 0.005 * e.snow_swe,
        }
    } else if l.soil[SAND] > 0.5 * l.soil.iter().sum::<f64>() && c.asphalt <= 0.5 {
        Covering::Sand {
            dry: l.soil[SAND] * BULK_DENSITY[SAND],
            moisture: l.moisture,
        }
    } else {
        Covering::Firm
    };
    Cover { top: bed, what }
}
/// Dry snow that leaves a cell, in kg/m². Melt water stays.
fn take_snow(cell: &mut GroundCell, kg: f64) -> f64 {
    1000. * cell.lift_snow(kg / (1000. * cell.env.snow_swe))
}
