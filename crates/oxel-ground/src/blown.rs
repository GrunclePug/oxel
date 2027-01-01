//! What the wind asks of the [`Land`], tile by tile: what lies on top of each
//! cell, and what it takes from there or lays down.
use crate::{
    CELL, Domain, Land, Particle,
    atlas::{Atlas, CellMask, Key, Patch, SIDE},
    cargo::deposit_snow,
    ground::GroundCell,
};
use oxel_soil::BULK_DENSITY;
use oxel_vehicle::Cargo;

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
/// Snow that drops have hit holds on from this many °C. From there on it clings together
/// and makes balls (Steinkogler and others 2015).
const THAWS: f64 = -1.;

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

/// A row of a wind sweep. On its first visit the wind also needs the
/// original elevations to tell a new obstacle from the existing slope.
pub struct WindTile {
    pub key: Key,
    pub covers: [Cover; CELLS],
    pub original: Option<[f64; CELLS]>,
}

impl WindTile {
    pub fn new(key: Key, original: bool) -> Self {
        Self {
            key,
            covers: [Cover::default(); CELLS],
            original: original.then_some([0.; CELLS]),
        }
    }
}

impl Land {
    /// Read the independent surfaces of a sweep together. The wind still
    /// moves grains and passes shelter downwind in its own order.
    pub fn wind_tiles(&self, tiles: &mut [WindTile]) {
        let map = &self.0.map;
        crate::workers::each(tiles, 1, |_, row| {
            map.wind_on(row.key, &mut row.covers, row.original.as_mut());
        });
    }
    /// What lies on a tile, wherever the pickup and the camera are.
    pub fn covers(&self, tile: Key, covers: &mut [Cover; CELLS]) {
        self.0.map.wind_on(tile, covers, None);
    }
    /// The same for one cell.
    pub fn cover(&self, cell: Key) -> Cover {
        self.0.map.lies_at(cell)
    }
    /// Share of the land that drops have hit and that is not dry again.
    pub fn rained(&self) -> f64 {
        self.0.map.damp.spots
    }
    /// Elevation of the cells of a tile before anything happened to it, m: of snow,
    /// ground or water, as [`Cover::top`] has it. The bed of a lake instead made its
    /// flat water a wall as high as the lake is deep.
    pub fn untouched(&self, tile: Key) -> [f64; CELLS] {
        let cells = self.0.map.site.tile(tile);
        std::array::from_fn(|i| lying(&cells[i]).top)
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
            .then(|| map.sleeping_keys())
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
        if came.iter().all(|kg| kg.iter().all(|&kg| kg == 0.)) {
            return [0.; 2];
        }
        let map = &mut self.0.map;
        let runs = map.ids.get(&tile).is_some_and(|&i| map.patches[i].active);
        let k = map.ensure(tile, 0);
        let (serial, now, soil) = (map.serial, map.now, map.soil);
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
                    &soil,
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
                if too_steep(drop, was) {
                    loosen(t, i);
                    loosen(t, j);
                    slides = true;
                }
            }
        }
        // The same across the border, where the tile beside this one runs in full too.
        for (axis, far) in [(0, false), (0, true), (1, false), (1, true)] {
            let mut next = tile;
            next[axis] += if far { 1 } else { -1 };
            let Some(&n) = map.ids.get(&next) else {
                continue;
            };
            if !map.patches[n].active || map.patches[n].level != 0 {
                continue;
            }
            for along in 0..SIDE {
                let cell = |at: usize| {
                    if axis == 0 {
                        along * SIDE + at
                    } else {
                        at * SIDE + along
                    }
                };
                let (i, j) = if far {
                    (cell(SIDE - 1), cell(0))
                } else {
                    (cell(0), cell(SIDE - 1))
                };
                let beside = map.patches[n].data[j].env.water.bed;
                if too_steep((new[i] - beside).abs(), (old[i] - beside).abs()) {
                    loosen(&mut map.patches[k], i);
                    loosen(&mut map.patches[n], j);
                    slides = true;
                }
            }
        }
        // A tile that nobody ran goes back to where it was. One that ran in larger cells
        // stays fine until the next plan: to take it back at once made it change twice for
        // each load.
        map.replan |= slides || !runs;
        booked
    }
}

/// Whether the wind made a face so steep that it may slide.
fn too_steep(drop: f64, was: f64) -> bool {
    drop > STEEP * CELL && drop > was + 1e-4
}
/// Ask whether a column still stands.
fn loosen(t: &mut Patch, i: usize) {
    if t.data[i].env.snow_swe > 0. {
        t.disturb_snow(i);
    } else {
        t.disturb(i);
    }
    t.awake = t.awake.max(1.);
}

impl Atlas {
    fn wind_on(&self, key: Key, covers: &mut [Cover; CELLS], original: Option<&mut [f64; CELLS]>) {
        let patch = self.ids.get(&key).map(|&k| &self.patches[k]);
        let away = patch.is_none() && self.weather.is_none();
        let saved = away.then(|| self.archived(key)).flatten();
        // A full sheet already has every column. A coarse preview or a
        // difference still needs the original ground under it.
        let exact = saved
            .as_ref()
            .and_then(|a| a.exact.as_ref())
            .filter(|e| e.data.len() == CELLS);
        let generated =
            (original.is_some() || (away && exact.is_none())).then(|| self.site.tile(key));
        if let Some(tops) = original {
            let cells = generated.as_ref().expect("requested original elevations");
            for (top, cell) in tops.iter_mut().zip(cells) {
                *top = lying(cell).top;
            }
        }
        if away {
            let base = generated
                .as_deref()
                .unwrap_or_else(|| &exact.expect("full sheet").data);
            for (i, (cover, raw)) in covers.iter_mut().zip(base).enumerate() {
                let c = cell_of(key, i);
                *cover = self.lies(&self.archived_cell(c, *raw, saved.as_deref()), c);
            }
        } else if let Some(t) = patch.filter(|t| t.active && t.level == 0) {
            for (i, (cover, cell)) in covers.iter_mut().zip(&t.data).enumerate() {
                *cover = self.lies(cell, cell_of(key, i));
            }
        } else {
            for (i, cover) in covers.iter_mut().enumerate() {
                *cover = self.lies_at(cell_of(key, i));
            }
        }
    }

    fn lies_at(&self, cell: Key) -> Cover {
        self.lies(&self.full(cell), cell)
    }
    /// Grains that a drop has just hit stick together, long before the ground below is
    /// wet. So sand holds cell by cell as drops cover the land, in the same order for
    /// whoever asks. Snow holds as well as long as it thaws, and in frost it is only
    /// harder to move, as wet snow is.
    fn lies(&self, c: &GroundCell, cell: Key) -> Cover {
        let mut cover = lying(c);
        if !matches!(cover.what, Covering::Sand { .. } | Covering::Snow { .. })
            || !self.damp.sticks(cell)
        {
            return cover;
        }
        match &mut cover.what {
            Covering::Snow { celsius, wet, .. } if *celsius < THAWS => *wet = true,
            what => *what = Covering::Firm,
        }
        cover
    }
}

impl Domain {
    /// What lies on a cell between two ticks, while [`Self::ground`] holds a stand-in.
    ///
    /// ```
    /// use oxel_ground::{Brush, Column, Domain, Location, Tool};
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Geology, Location};

    /// Snow of 10 cm in the cold on level ground, with a lake west of `x = -9`.
    struct Winter;
    impl Geology for Winter {
        fn column(&self, [x, _]: Key) -> Column {
            if x < -64 {
                return Column {
                    height: -2.,
                    water_level: Some(0.),
                    ..Column::default()
                };
            }
            Column {
                snow_depth: 0.1,
                snow_density: 200.,
                ..Column::default()
            }
        }
        fn temperature(&self) -> f64 {
            -8.
        }
    }
    fn winter() -> Domain {
        let mut world = Domain::new_empty(Winter);
        world.set_weather(0., -8., false);
        world.step_empty(1. / 60., Location::ZERO);
        world
    }
    /// Work on the land of a world between two ticks.
    fn on<T>(mut world: Domain, f: impl FnOnce(&mut Land) -> T) -> (Domain, T) {
        let mut land = Land(world.bed);
        let out = f(&mut land);
        world.bed = land.0;
        (world, out)
    }
    const NOTHING: [f64; CELLS] = [0.; CELLS];

    #[test]
    fn a_flat_lake_is_as_high_as_its_water() {
        let (_, lies) = on(winter(), |land| {
            // At the pickup, in the rings around it and far away.
            [[-5, 0], [-8, 3], [-900, 7]].map(|tile| {
                let bare = land.untouched(tile);
                let covers: [Cover; CELLS] = std::array::from_fn(|i| land.cover(cell_of(tile, i)));
                (bare, covers)
            })
        });
        for (bare, covers) in lies {
            for (bare, cover) in bare.iter().zip(covers) {
                assert_eq!(cover.what, Covering::Water);
                assert!(
                    (bare - cover.top).abs() < 1e-9 && bare.abs() < 1e-9,
                    "{bare} {cover:?}"
                );
            }
        }
    }

    #[test]
    fn a_whole_tile_and_its_single_cells_lie_alike() {
        let (_, ()) = on(winter(), |land| {
            // Snow comes to rest on the last one, which is then put away.
            let far = [300, 2];
            land.settle(far, [&[5.; CELLS], &NOTHING], -8.);
            for tile in [[0, 0], [5, 1], [40, -3], [-900, 7], far] {
                let mut covers = [Cover::default(); CELLS];
                land.covers(tile, &mut covers);
                for (i, cover) in covers.iter().enumerate() {
                    assert_eq!(*cover, land.cover(cell_of(tile, i)), "cell {i} of {tile:?}");
                }
            }
        });
    }

    #[test]
    fn wind_reads_an_archived_slope_only_once() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering::Relaxed},
        };

        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let world = Domain::new_empty(move |[x, z]: [f64; 2]| {
            count.fetch_add(1, Relaxed);
            Column {
                height: 0.2 * x + 0.3 * z,
                soil: [0., 0.5, 0., 0.],
                ..Column::default()
            }
        });
        on(world, |land| {
            let key = [26, -37];
            let mut t = Patch::new(key, &land.0.map.site, 0);
            t.data[35].env.water.depth = 0.1;
            t.touch(2);
            let saved = crate::archive::Archive::exact(&mut t);
            land.0.map.dormant.insert(key, saved);
            let mut covers = [Cover::default(); CELLS];
            calls.store(0, Relaxed);
            land.covers(key, &mut covers);
            let made = calls.load(Relaxed);
            assert_eq!(made, 0, "generated {made} columns despite an exact sheet");
            assert_eq!(covers[35].what, Covering::Water);
            for (i, cover) in covers.iter().enumerate() {
                assert_eq!(*cover, land.cover(cell_of(key, i)));
            }
            let mut rows = [WindTile::new(key, true), WindTile::new([43, -21], true)];
            calls.store(0, Relaxed);
            land.wind_tiles(&mut rows);
            let made = calls.load(Relaxed);
            // One row of neighbours on each side. No slope reads the four corners. The ground
            // of the first tile is known since the covers above.
            assert_eq!(made, SIDE * SIDE + 4 * SIDE);
            for row in rows {
                assert_eq!(row.original, Some(land.untouched(row.key)));
                for (i, cover) in row.covers.iter().enumerate() {
                    assert_eq!(*cover, land.cover(cell_of(row.key, i)));
                }
            }
        });
    }

    /// A drift that ended at the last cell of a tile stood there as a wall of 78 degrees.
    #[test]
    fn a_wall_at_the_border_of_a_tile_slides() {
        for (tile, next, place) in [
            ([0, 0], [1, 0], [SIDE - 1, 8]),
            ([0, 0], [-1, 0], [0, 8]),
            ([0, 0], [0, 1], [8, SIDE - 1]),
            ([0, 0], [0, -1], [8, 0]),
        ] {
            let [x, z] = place;
            let mut came = NOTHING;
            came[z * SIDE + x] = 140.;
            let (mut world, _) = on(winter(), |land| land.settle(tile, [&came, &NOTHING], -8.));
            let map = &world.bed.map;
            let beside = &map.patches[map.ids[&next]];
            assert!(beside.snow_active && beside.awake >= 1., "{next:?} sleeps");
            let step = [next[0] - tile[0], next[1] - tile[1]];
            let own = [x as i128, z as i128];
            let across = [own[0] + step[0], own[1] + step[1]];
            let drop = |world: &Domain| world.cover(own).top - world.cover(across).top;
            let ice = |world: &Domain| world.inventory().snow_swe_m3;
            let (wall, before) = (drop(&world), ice(&world));
            (0..240).for_each(|_| world.step_empty(1. / 60., Location::ZERO));
            let slope = drop(&world) / CELL;
            assert!(wall / CELL > 4., "{}", wall / CELL);
            // Bits of new snow stand at 50 degrees.
            assert!(slope < 1.4, "a slope of {slope} stands at {next:?}");
            assert!((ice(&world) - before).abs() < 1e-9);
            assert!(world.bed.map.patches.iter().all(|t| !t.snow_active));
        }
    }

    #[test]
    fn a_dusting_in_larger_cells_asks_for_no_new_plan() {
        let (_, ()) = on(winter(), |land| {
            let dusts = |land: &mut Land, tile| {
                land.0.map.replan = false;
                land.settle(tile, [&[0.1; CELLS], &NOTHING], -8.);
                land.0.map.replan
            };
            let map = &land.0.map;
            assert_eq!(map.patches[map.ids[&[5, 0]]].level, 1);
            assert!(!dusts(land, [5, 0]) && !dusts(land, [0, 0]));
            // Nobody runs this one, so it has to be put away again.
            assert!(dusts(land, [300, 0]));
        });
    }

    #[test]
    fn no_snow_drifts_in_warm_rain() {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            snow_depth: 0.3,
            snow_density: 100.,
            ..Column::default()
        });
        let here = |world: &Domain| [[0, 0], [7, 3], [-900, 40]].map(|c| world.cover(c).what);
        world.set_weather(0., 5., false);
        world.step_empty(1. / 60., Location::ZERO);
        let dry = here(&world);
        assert!(
            dry.iter().all(|w| matches!(w, Covering::Snow { .. })),
            "{dry:?}"
        );
        // 20 mm in an hour.
        world.set_weather(0.02 / 3600., 5., false);
        (0..300).for_each(|_| world.step_empty(1. / 15., Location::ZERO));
        assert_eq!(here(&world), [Covering::Firm; 3]);
    }

    #[test]
    fn drops_on_cold_snow_make_it_wet() {
        let mut world = winter();
        let wet = |world: &Domain| match world.cover([3, 3]).what {
            Covering::Snow { wet, .. } => wet,
            other => panic!("{other:?}"),
        };
        assert!(!wet(&world));
        world.bed.map.damp.spots = 1.;
        assert!(wet(&world));
    }
}
