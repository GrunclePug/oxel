//! Undisturbed ground of a project, as its columns come to rest.
use crate::ground::GroundCell;
use crate::{CELL, Geology, Location, atlas::Key, geology::Inlet};
use std::sync::{Arc, OnceLock};
mod made;
mod originals;
pub(crate) use originals::Originals;
#[cfg(feature = "store")]
pub(crate) mod beds;

#[derive(Clone)]
pub struct Site {
    geology: Arc<dyn Geology>,
    #[cfg(feature = "store")]
    pub(crate) beds: Option<beds::Budget>,
    repeated: Option<Arc<OnceLock<GroundCell>>>,
    made: Arc<made::Made>,
    /// Asked once, see [`Geology::awake`] and [`Geology::inlet`].
    awake: Arc<[(Key, usize)]>,
    inlet: Option<Inlet>,
    /// Authored supply in m/s. Some(0) receives precipitation alone.
    supplies: Arc<crate::atlas::KeyMap<f64>>,
    /// The lowest and the highest corner of a closed box.
    walls: Option<[Location; 2]>,
    /// Whether all of the box has finer cells.
    fine: bool,
    /// Air at the start, asked once so that every column agrees on it.
    air_c: f64,
    /// Open-water fetch (m) for wind-driven waves.
    fetch_m: f64,
}

pub(crate) fn smooth(low: f64, high: f64, value: f64) -> f64 {
    let t = ((value - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}
fn rise(near: impl Fn(i128, i128) -> f64) -> [f32; 2] {
    [near(1, 0) - near(-1, 0), near(0, 1) - near(0, -1)].map(|d| (d / (2. * CELL)) as f32)
}
impl Site {
    pub fn new(geology: Arc<dyn Geology>) -> Self {
        let air_c = geology.temperature();
        assert!(air_c.is_finite(), "the air temperature is not finite");
        let mut awake = geology.awake();
        let mut supplies = crate::atlas::KeyMap::default();
        for c in geology.catchments() {
            assert!(c.spring_m3_s.is_finite() && c.spring_m3_s >= 0.);
            let rate = c.spring_m3_s / crate::atlas::TILE.powi(2);
            assert!(
                supplies.insert(c.tile, rate).is_none(),
                "duplicate catchment tile"
            );
            awake.push((c.tile, 3));
        }
        assert!(
            awake.iter().all(|(_, level)| *level < 4),
            "a tile starts with cells of more than 8 times 14 cm"
        );
        let fetch_m = geology.fetch().max(0.);
        Self {
            awake: awake.into(),
            #[cfg(feature = "store")]
            beds: None,
            supplies: Arc::new(supplies),
            repeated: geology.repeats().then(Default::default),
            made: Arc::default(),
            inlet: geology.inlet(),
            geology,
            walls: None,
            fine: false,
            air_c,
            fetch_m,
        }
    }
    /// The same ground, cut off by walls. It starts as authored, however steep.
    pub fn within(self, walls: [Location; 2], fine: bool) -> Self {
        let [x, _, z] = walls[1].relative_to(walls[0]);
        assert!(x > 0. && z > 0., "the box {walls:?} holds no cell");
        let fetch_m = self.fetch_m.min(x.hypot(z));
        Self {
            walls: Some(walls),
            fine,
            fetch_m,
            // Slopes that would slide stay as authored inside of walls.
            made: Arc::default(),
            ..self
        }
    }
    /// Whether both have their land from the same source.
    pub fn same(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.geology, &other.geology)
    }
    /// The corners of a closed box.
    pub fn corners(&self) -> Option<[Location; 2]> {
        self.walls
    }
    /// The same in cells, the high one beyond it.
    pub fn walls(&self) -> Option<[Key; 2]> {
        self.walls.map(|[low, high]| {
            let past = |k: usize| high.cell[k] + i128::from(high.local[2 * k] > 0.);
            [low.cell, [past(0), past(1)]]
        })
    }
    /// Whether the ground starts with finer cells everywhere.
    pub fn is_fine(&self) -> bool {
        self.fine
    }
    /// Undisturbed ground of a project at any place in a box.
    pub fn place(&self, at: Location) -> GroundCell {
        let column = self.geology.place(at);
        assert!(
            column.is_finite(),
            "the ground at {at:?} is not finite: {column:?}"
        );
        column.cell(self.air_c)
    }
    pub fn spawn(&self) -> Location {
        self.geology.spawn()
    }
    pub fn temperature(&self) -> f64 {
        self.air_c
    }
    pub fn fetch(&self) -> f64 {
        self.fetch_m
    }
    /// Undisturbed geology column at one cell (single lookup, no neighbour slope check).
    pub(crate) fn column(&self, c: Key) -> crate::Column {
        self.geology.column(c)
    }
    pub fn standing_water(&self, key: Key) -> bool {
        self.geology.still_water(key)
    }
    /// Whether nothing happens on a tile before something comes near.
    pub fn rests(&self, key: Key) -> bool {
        !self.geology.works(key)
    }
    pub fn awake(&self) -> &[(Key, usize)] {
        &self.awake
    }
    pub(crate) fn supply(&self, key: Key) -> Option<f64> {
        self.supplies.get(&key).copied()
    }
    pub fn inlet(&self) -> Option<Inlet> {
        self.inlet
    }
    /// Raw ground at one cell, and the slope that the land there surely stays below.
    fn ground(&self, c: Key) -> (GroundCell, f64) {
        let (cell, steepest) = self.geology.ground(c, self.air_c);
        let total = cell.layer.height()
            + cell.layer.moisture
            + cell.env.snow_depth
            + cell.env.pore_water
            + cell.env.water.depth;
        assert!(
            total.is_finite() && !steepest.is_nan(),
            "the ground at cell {c:?} is not finite: {cell:?}"
        );
        (cell, steepest)
    }
    /// Undisturbed ground at one cell. The base solid altitude is independent
    /// of soil packing and snow cover.
    pub fn initial(&self, c: [i128; 2]) -> GroundCell {
        self.initial_with(c, None)
    }
    pub(crate) fn initial_with(&self, c: Key, originals: Option<&Originals>) -> GroundCell {
        self.repeated()
            .copied()
            .unwrap_or_else(|| self.generate(c, originals))
    }
    /// The generator alone can promise a repeated starting column.
    /// Keep it separate from weather, stored changes and live patches.
    pub(crate) fn repeated(&self) -> Option<&GroundCell> {
        self.repeated
            .as_ref()
            .map(|cell| cell.get_or_init(|| self.generate([0, 0], None)))
    }
    #[inline]
    fn original(&self, c: Key, kept: Option<&Originals>) -> (GroundCell, f64) {
        kept.map_or_else(|| self.ground(c), |columns| columns.ground(self, c))
    }
    #[inline]
    fn height(&self, c: Key, kept: Option<&Originals>) -> f64 {
        kept.map_or_else(
            || self.ground(c).0.layer.height(),
            |columns| columns.height(self, c),
        )
    }
    fn generate(&self, c: Key, kept: Option<&Originals>) -> GroundCell {
        if kept.is_none()
            && let Some(cells) = self.made.get(crate::atlas::tile(c))
        {
            return cells[crate::atlas::local(c)];
        }
        let [x, z] = c;
        self.settled(c, self.original(c, kept), |dx, dz| {
            self.height([x + dx, z + dz], kept)
        })
    }
    /// The same, and how much its ground rises for each metre towards +X and +Z.
    pub fn lying(&self, c: [i128; 2]) -> (GroundCell, [f32; 2]) {
        self.lying_with(c, None)
    }
    pub(crate) fn lying_with(&self, c: Key, kept: Option<&Originals>) -> (GroundCell, [f32; 2]) {
        let near = [[1, 0], [-1, 0], [0, 1], [0, -1]]
            .map(|[dx, dz]| self.height([c[0] + dx, c[1] + dz], kept));
        let of = |dx: i128, dz: i128| near[usize::from(dx == 0) * 2 + usize::from(dx + dz < 0)];
        (self.settled(c, self.original(c, kept), of), rise(of))
    }
    /// The same for the 256 cells of a tile, row by row.
    pub fn tile(&self, key: [i128; 2]) -> Vec<GroundCell> {
        const SIDE: usize = crate::atlas::SIDE;
        if let Some(&cell) = self.repeated() {
            return vec![cell; SIDE * SIDE];
        }
        if let Some(cells) = self.made.get(key) {
            return cells.to_vec();
        }
        let cells = self.work_out(key);
        self.made.put(key, &cells);
        cells
    }
    /// Let go of the tiles that it worked out. Who counts how often the generator is asked
    /// does this first, or the answer is 0 for whatever somebody has asked for already.
    #[cfg(test)]
    pub(crate) fn forget(&self) {
        self.made.clear();
    }
    /// Whether [`Self::tile`] has to work out this one.
    pub(crate) fn is_new(&self, key: Key) -> bool {
        self.repeated.is_none() && !self.made.has(key)
    }
    fn work_out(&self, key: Key) -> Vec<GroundCell> {
        const SIDE: usize = crate::atlas::SIDE;
        let corner = key.map(|k| k * SIDE as i128);
        let raw: Vec<_> = (0..SIDE * SIDE)
            .map(|i| {
                self.ground([
                    corner[0] + (i % SIDE) as i128,
                    corner[1] + (i / SIDE) as i128,
                ])
            })
            .collect();
        // Evaluate border halo heights only when an edge cell exceeds its
        // repose slope bound, avoiding 68 unused ground calls per gentle tile.
        let mut halo = [None; 4 * SIDE];
        let mut halo_height = |x: i128, z: i128| -> f64 {
            let slot = if z < 0 {
                x as usize
            } else if z >= SIDE as i128 {
                SIDE + x as usize
            } else if x < 0 {
                2 * SIDE + z as usize
            } else {
                3 * SIDE + z as usize
            };
            *halo[slot]
                .get_or_insert_with(|| self.ground([corner[0] + x, corner[1] + z]).0.layer.height())
        };
        (0..SIDE * SIDE)
            .map(|i| {
                let (x, z) = ((i % SIDE) as i128, (i / SIDE) as i128);
                let cell = [corner[0] + x, corner[1] + z];
                self.settled(cell, raw[i], |dx, dz| {
                    let (nx, nz) = (x + dx, z + dz);
                    if (0..SIDE as i128).contains(&nx) && (0..SIDE as i128).contains(&nz) {
                        raw[nz as usize * SIDE + nx as usize].0.layer.height()
                    } else {
                        halo_height(nx, nz)
                    }
                })
            })
            .collect()
    }
    pub fn lying_tile(&self, key: [i128; 2]) -> Vec<(GroundCell, [f32; 2])> {
        const SIDE: usize = crate::atlas::SIDE;
        const WIDE: usize = SIDE + 2;
        let corner = key.map(|k| k * SIDE as i128 - 1);
        let wide: Vec<_> = (0..WIDE * WIDE)
            .map(|i| {
                self.ground([
                    corner[0] + (i % WIDE) as i128,
                    corner[1] + (i / WIDE) as i128,
                ])
            })
            .collect();
        (0..SIDE * SIDE)
            .map(|i| {
                let j = (i / SIDE + 1) * WIDE + i % SIDE + 1;
                let near = |dx: i128, dz: i128| {
                    wide[(j as i128 + dx + dz * WIDE as i128) as usize]
                        .0
                        .layer
                        .height()
                };
                (
                    self.settled(
                        [
                            corner[0] + (j % WIDE) as i128,
                            corner[1] + (j / WIDE) as i128,
                        ],
                        wide[j],
                        near,
                    ),
                    rise(near),
                )
            })
            .collect()
    }
    /// Loose material cannot have come to rest on a slope steeper than its
    /// own. It would all slide at the first touch. Such a face is firm ground
    /// at the same height, with whatever thin cover can still hold on.
    fn settled(
        &self,
        c: [i128; 2],
        (raw, steepest): (GroundCell, f64),
        mut near: impl FnMut(i128, i128) -> f64,
    ) -> GroundCell {
        let cell = self.geology.flood(c, raw);
        if self.walls.is_some() || raw.layer.loose_depth() <= 0. && raw.env.snow_depth <= 0. {
            return cell;
        }
        let height = raw.layer.height();
        let limit = if raw.layer.loose_depth() > 0. {
            cell.layer
                .rest_slope()
                .min(cell.profile().strata().steepest())
        } else {
            f64::INFINITY
        };
        let snow_limit = if raw.env.snow_depth > 0. {
            crate::dynamics::snow_rest_slope(&cell)
        } else {
            f64::INFINITY
        };
        if steepest <= 0.75 * limit.min(snow_limit) {
            return cell;
        }
        let mut rise = |dx, dz| (near(dx, dz) - height).abs();
        let e = rise(1, 0).max(rise(-1, 0));
        let n = rise(0, 1).max(rise(0, -1));
        let slope = e.hypot(n) / CELL;
        let share = |limit: f64| 1. - smooth(0.75 * limit, limit, slope);
        let [soil, snow] =
            [limit, snow_limit].map(|limit| if limit.is_finite() { share(limit) } else { 1. });
        if soil == 1. && snow == 1. {
            return cell;
        }
        let mut firm = raw;
        firm.layer.soil = raw.layer.soil.map(|d| d * soil);
        firm.layer.bed = height - firm.layer.depth();
        firm.env.snow_depth *= snow;
        firm.env.snow_swe *= snow;
        // Rock has no pores to keep the water of the soil it replaces.
        firm.env.pore_water *= soil;
        firm.sync();
        self.geology.flood(c, firm)
    }
}

#[cfg(test)]
impl Site {
    pub fn divide(scenario: crate::divide::Scenario, seed: u32) -> Self {
        Self::new(Arc::new(crate::divide::Divide::new(scenario, seed)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Brush, Column, Controls, Tool, divide::Scenario};

    /// The step in which a driver came to a new row of tiles worked out all of their ground.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_driver_finds_the_ground_ahead_worked_out() {
        if crate::workers::pool().is_none() {
            return;
        }
        let _turn = crate::workers::in_turn();
        let site = Site::divide(crate::divide::Scenario::ProvingGround, 42);
        let mut map = crate::atlas::Atlas::new(site.clone());
        for i in 0..16 {
            let next = [i, i / 2];
            let mut missing = 0;
            map.resolution.around(&site, next, 0., &mut |key, _| {
                missing += usize::from(!map.ids.contains_key(&key) && site.is_new(key));
            });
            // The fifth move tells the direction and predicts the ground of the ninth.
            assert!(i < 9 || missing == 0, "{missing} new tiles at {next:?}");
            map.activate_around(Location::at_cell(16 * next[0], 16 * next[1]));
            crate::workers::caught_up();
        }
    }

    /// Waking a tile worked out the same ground for its plan, its preview and its load.
    #[test]
    fn the_ground_of_a_tile_is_worked_out_once() {
        use std::sync::atomic::Ordering::Relaxed;
        let made = |site: &Site| site.made.worked_out.load(Relaxed);
        let site = Site::divide(crate::divide::Scenario::ProvingGround, 42);
        let key = [5, -3];
        assert!(site.is_new(key));
        let first = site.tile(key);
        assert!(!site.is_new(key));
        assert_eq!(first, site.clone().tile(key));
        assert_eq!(first, site.work_out(key));
        assert_eq!(made(&site), 1);
        let fresh = Site::divide(crate::divide::Scenario::ProvingGround, 42);
        for (i, cell) in first.iter().enumerate() {
            let at = crate::atlas::add(key.map(|k| k * 16), i as i128 % 16, i as i128 / 16);
            assert_eq!(site.initial(at), *cell);
            assert_eq!(fresh.initial(at), *cell);
        }
        // Walls let steep ground stand, so nothing from outside of them holds inside.
        let walls = [Location::ZERO, Location::new(9., 0., 9.)];
        assert!(site.clone().within(walls, false).is_new(key));
        for i in 0..1000 {
            site.tile([i, 0]);
        }
        assert!(site.is_new(key), "it keeps every tile for ever");
    }

    #[test]
    fn neighbouring_samples_share_their_original_slopes() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        let calls = Arc::new(AtomicUsize::new(0));
        let count = calls.clone();
        let site = Site::new(Arc::new(move |[x, z]: [f64; 2]| {
            count.fetch_add(1, Relaxed);
            Column {
                height: x * x + 0.3 * z,
                soil: [0., 0.5, 0., 0.],
                ..Column::default()
            }
        }));
        let at = [[0, 0], [0, -1], [-1, 0], [1, 0], [0, 1]];
        let start = calls.load(Relaxed);
        let originals = super::Originals::new([0, 0], 5.);
        let sample = at.map(|key| site.initial_with(key, Some(&originals)));
        let work = calls.load(Relaxed) - start;
        // Each slope uses its own column and its four neighbours. These
        // five crosses together cover a diamond of thirteen columns.
        assert!(work <= 13, "made {work} columns for five slopes");
        for (key, cell) in at.into_iter().zip(sample) {
            assert_eq!(cell, site.lying(key).0);
        }
    }

    /// Cells whose loose cover lies steeper than it can rest, in tiles
    /// scattered over the land. Every cell counts, on its steepest side.
    fn unstable(site: &Site) -> usize {
        const N: usize = 16;
        let mut found = 0;
        for tz in -16..16 {
            for tx in -16..16 {
                let tile = site.tile([3 * tx, 3 * tz]);
                let height = |i: usize| tile[i].layer.height();
                for z in 1..N - 1 {
                    for x in 1..N - 1 {
                        let i = z * N + x;
                        let rise = |j: usize| (height(j) - height(i)).abs();
                        let slope = rise(i + 1)
                            .max(rise(i - 1))
                            .hypot(rise(i + N).max(rise(i - N)))
                            / CELL;
                        found += usize::from(
                            tile[i].layer.loose_depth() > 0.01
                                && slope > tile[i].layer.rest_slope() * 1.001,
                        );
                    }
                }
            }
        }
        found
    }

    #[test]
    fn nothing_loose_starts_on_a_slope_it_would_slide_down() {
        for scenario in [
            Scenario::ProvingGround,
            Scenario::MudBog,
            Scenario::QuarryDig,
            Scenario::DamBreak,
            Scenario::Rollover,
        ] {
            assert_eq!(unstable(&Site::divide(scenario, 42)), 0, "{scenario:?}");
        }
        let ridge = |[x, _]: [f64; 2]| Column {
            height: 2. * (x * 0.9).sin(),
            soil: [0., 0.5, 0.2, 0.],
            ..Default::default()
        };
        let site = Site::new(Arc::new(ridge));
        assert_eq!(unstable(&site), 0);
        // Only the soil gives way. The land keeps its shape and its flats.
        let crest = [(std::f64::consts::FRAC_PI_2 / 0.9 / CELL) as i128, 0];
        assert!((site.initial(crest).layer.height() - 2.).abs() < 0.01);
        assert!(site.initial(crest).layer.loose_depth() > 0.6);
    }

    #[test]
    fn ground_that_says_how_steep_it_is_is_asked_once() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        let asked = Arc::new(AtomicUsize::new(0));
        let hill = |steepest: f64| {
            let asked = asked.clone();
            Site::new(Arc::new(move |[x, _]: [f64; 2]| {
                asked.fetch_add(1, Relaxed);
                Column {
                    height: 0.2 * x,
                    soil: [0., 0.5, 0., 0.],
                    steepest,
                    ..Default::default()
                }
            }))
        };
        let looked = hill(f64::INFINITY).initial([3, 4]);
        assert_eq!(asked.swap(0, Relaxed), 5);
        assert_eq!(hill(0.21).initial([3, 4]), looked);
        assert_eq!(asked.swap(0, Relaxed), 1);
        // Too steep to tell without a look.
        hill(0.9).initial([3, 4]);
        assert_eq!(asked.swap(0, Relaxed), 5);
    }

    #[test]
    fn a_step_sheds_no_soil_whichever_way_it_faces() {
        for side in [[1., 0.], [-1., 0.], [0., 1.], [0., -1.]] {
            let step = move |[x, z]: [f64; 2]| Column {
                height: if x * side[0] + z * side[1] > 5. {
                    1.
                } else {
                    0.
                },
                soil: [0., 0.5, 0., 0.],
                ..Default::default()
            };
            assert_eq!(unstable(&Site::new(Arc::new(step))), 0, "{side:?}");
        }
    }

    #[test]
    fn snow_lies_on_ground_without_soil() {
        let bare = |[x, _]: [f64; 2]| Column {
            height: 0.1 * x.max(0.),
            snow_depth: 0.3,
            ..Default::default()
        };
        let site = Site::new(Arc::new(bare));
        for x in [-8, -1, 0, 8] {
            let c = site.initial([x, 0]);
            let height = bare([(x as f64 + 0.5) * CELL, 0.]).height;
            assert!(
                (c.layer.height() - height).abs() < 1e-12 && c.env.snow_depth == 0.3,
                "cell {x}: {c:?}"
            );
        }
    }

    #[test]
    fn a_steep_wet_bank_holds_no_more_water_than_its_pores() {
        let bank = |[x, _]: [f64; 2]| Column {
            height: 1.2 * x.clamp(-2., 2.),
            soil: [0., 1., 0., 0.],
            water_level: Some(3.),
            ..Default::default()
        };
        let site = Site::new(Arc::new(bank));
        for x in -20..20 {
            let e = site.initial([x, 0]).env;
            assert!(
                e.pore_water <= e.pore_capacity() * (1. + 1e-9),
                "cell {x}: {} m in {} m of pores",
                e.pore_water,
                e.pore_capacity()
            );
        }
        assert!(site.initial([0, 0]).layer.loose_depth() < 0.1);
    }

    #[test]
    fn a_road_over_soil_is_firm() {
        let site = Site::new(Arc::new(|_: [f64; 2]| Column {
            height: 1.,
            asphalt: 1.,
            soil: [0., 0.4, 0.2, 0.],
            ..Default::default()
        }));
        let cell = site.initial([3, 4]);
        assert_eq!(
            (
                cell.layer.loose_depth(),
                cell.layer.height(),
                cell.substrate
            ),
            (0., 1., [1., 0.])
        );
    }

    #[test]
    fn a_tile_and_its_single_cells_agree() {
        for key in [[-3, 1], [0, 0], [7, -9]] {
            let site = Site::divide(Scenario::MudBog, 42);
            for (i, cell) in site.tile(key).into_iter().enumerate() {
                let c = [
                    key[0] * 16 + (i % 16) as i128,
                    key[1] * 16 + (i / 16) as i128,
                ];
                assert_eq!(cell, site.initial(c), "{c:?}");
            }
        }
    }

    #[test]
    fn site_tile_skips_unused_halo_cells_on_gentle_ground() {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};

        struct Counted(Arc<AtomicUsize>);
        impl Geology for Counted {
            fn column(&self, cell: [i128; 2]) -> Column {
                let [x, z] = cell.map(|c| (c as f64 + 0.5) * CELL);
                Column {
                    height: 0.02 * x + 0.01 * z,
                    soil: [0., 0.4, 0.1, 0.],
                    ..Column::default()
                }
            }
            fn ground(&self, cell: [i128; 2], air_c: f64) -> (GroundCell, f64) {
                self.0.fetch_add(1, Relaxed);
                let col = self.column(cell);
                (col.cell(air_c), 0.05)
            }
        }

        let calls = Arc::new(AtomicUsize::new(0));
        let site = Site::new(Arc::new(Counted(calls.clone())));
        let fast = site.tile([2, -3]);
        assert_eq!(
            calls.load(Relaxed),
            crate::atlas::SIDE * crate::atlas::SIDE,
            "gentle tile must not evaluate 68 unused border halo cells"
        );
        let full: Vec<_> = site
            .lying_tile([2, -3])
            .into_iter()
            .map(|(c, _)| c)
            .collect();
        assert_eq!(fast, full);

        // Steep road/creek tiles on Divide must still match lying_tile bit-for-bit.
        let divide = Site::divide(Scenario::ProvingGround, 42);
        for key in [[0, 0], [0, 7], [-5, 10], [8, 8]] {
            let a = divide.tile(key);
            let b: Vec<_> = divide.lying_tile(key).into_iter().map(|(c, _)| c).collect();
            assert_eq!(a, b, "tile {key:?} diverged from lying_tile");
        }
    }

    #[test]
    fn a_pit_goes_on_below_the_soil() {
        let mut d = crate::divide::open(Scenario::ProvingGround, 42);
        let at = Location::new(6., 0., 10.);
        let start = d.sample(at);
        for _ in 0..300 {
            d.brush(
                at,
                Brush {
                    tool: Tool::Excavate,
                    ..Default::default()
                },
                1. / 60.,
            );
            d.step(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        let depth = start.height - d.sample(at).height;
        assert!(
            depth > 1.2 && start.overburden < 0.6,
            "{depth} m deep in {} m of soil",
            start.overburden
        );
        assert!(d.diagnostics().edit_rock_m3 < -0.5);
    }
}
