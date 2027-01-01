//! The active set is the union of simulation centres, observers and disturbed sites.
use crate::archive::{Archive, Track};
use crate::shared::Shared;
use crate::{
    CELL, Location, TerrainSample,
    ground::{GroundCell, Residual, compress},
    resolution::{Coverage, height},
    site::Site,
    surface::{Corner, falls, level_between},
    view::Look,
};
use oxel_systems::GRAVITY;
use std::collections::BTreeMap;
use std::sync::{Arc, Mutex};
mod climate;
mod keys;
pub(crate) mod leaf;
mod places;
mod roads;
pub(crate) mod rubble;
mod snapshot;
#[cfg_attr(not(feature = "store"), path = "atlas/memory.rs")]
pub(crate) mod store;
mod water;
pub(crate) mod weathering;
pub(crate) use keys::KeyMap;
use places::Places;
use rubble::Rubble;
pub(crate) use weathering::{Kept, Known, Lying, Since, Weathering};
pub type Key = [i128; 2];
pub const SIDE: usize = 16;
pub const TILE: f64 = 16. * CELL;
/// Radius of the physical support around a driver, in tiles.
const REACH: i128 = 9;
pub fn tile(c: Key) -> Key {
    [c[0] >> 4, c[1] >> 4]
}
pub fn add(k: Key, x: i128, z: i128) -> Key {
    [k[0] + x, k[1] + z]
}
pub fn distance(a: Key, b: Key) -> i128 {
    (a[0] - b[0]).abs().max((a[1] - b[1]).abs())
}
pub fn local(c: Key) -> usize {
    (c[0] & 15) as usize + ((c[1] & 15) as usize) * 16
}

/// Membership in one tile on the physical 16 by 16 lattice.
#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CellMask([u64; SIDE * SIDE / 64]);
/// The L0 cells of a sub-volume runoff front. Only a support mask,
/// with all liquid inventory in the columns.
pub(crate) type Film = CellMask;
impl CellMask {
    pub const ALL: Self = Self([u64::MAX; SIDE * SIDE / 64]);
    pub fn mark(&mut self, i: usize) {
        self.0[i / 64] |= 1 << (i % 64);
    }
    /// All fine cells under cell `i` of a tile at `level`.
    pub fn mark_block(&mut self, i: usize, level: usize) {
        let (n, side) = (SIDE >> level, 1 << level);
        let start = (i % n) * side + SIDE * (i / n) * side;
        for z in 0..side {
            for x in 0..side {
                self.mark(start + SIDE * z + x);
            }
        }
    }
    /// The cells in row `z` of a tile, the lowest bit first.
    #[inline]
    pub fn row(self, z: usize) -> u16 {
        (self.0[z / 4] >> (16 * (z % 4))) as u16
    }
    /// Does a full-resolution sheet have a marked cell along this side?
    #[inline]
    pub fn reaches(self, axis: usize, high: bool) -> bool {
        let last = if high { SIDE - 1 } else { 0 };
        if axis == 1 {
            self.row(last) != 0
        } else {
            self.0.into_iter().any(|word| word & (COLUMN << last) != 0)
        }
    }
    pub fn contains(self, i: usize) -> bool {
        self.0[i / 64] & (1 << (i % 64)) != 0
    }
    pub fn clear(&mut self, i: usize) {
        self.0[i / 64] &= !(1 << (i % 64));
    }
    #[inline]
    pub fn any(self) -> bool {
        self.0 != [0; SIDE * SIDE / 64]
    }
    pub fn all(self) -> bool {
        self == Self::ALL
    }
    pub fn meets(self, other: Self) -> bool {
        self.0.iter().zip(other.0).any(|(a, b)| a & b != 0)
    }
    pub fn leave(&mut self, other: Self) {
        for (dst, src) in self.0.iter_mut().zip(other.0) {
            *dst &= !src;
        }
    }
    pub fn extend(&mut self, other: Self) {
        for (dst, src) in self.0.iter_mut().zip(other.0) {
            *dst |= src;
        }
    }
    /// The cells for which a list says yes.
    pub fn of(list: &[bool]) -> Self {
        let mut mask = Self::default();
        for (word, part) in mask.0.iter_mut().zip(list.chunks(64)) {
            for (j, &yes) in part.iter().enumerate() {
                *word |= u64::from(yes) << j;
            }
        }
        mask
    }
    /// The first cells, as many.
    pub fn first(count: usize) -> Self {
        Self(std::array::from_fn(|k| {
            match count.saturating_sub(64 * k) {
                0 => 0,
                n if n < 64 => (1 << n) - 1,
                _ => u64::MAX,
            }
        }))
    }
    pub fn and(self, other: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] & other.0[k]))
    }
    pub fn or(self, other: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] | other.0[k]))
    }
    pub fn without(self, other: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] & !other.0[k]))
    }
    /// In a tile at full resolution, the cells whose next one along X is in here.
    pub fn west(self) -> Self {
        Self(self.0.map(|w| (w & !COLUMN) >> 1))
    }
    /// The cells right after one in here along X.
    pub fn east(self) -> Self {
        Self(self.0.map(|w| (w & !(COLUMN << (SIDE - 1))) << 1))
    }
    /// The same along Z.
    pub fn north(self) -> Self {
        Self(std::array::from_fn(|k| {
            self.0[k] >> SIDE | self.0.get(k + 1).map_or(0, |w| w << (64 - SIDE))
        }))
    }
    pub fn south(self) -> Self {
        Self(std::array::from_fn(|k| {
            self.0[k] << SIDE | k.checked_sub(1).map_or(0, |k| self.0[k] >> (64 - SIDE))
        }))
    }
    pub fn iter(self) -> impl Iterator<Item = usize> {
        self.0.into_iter().enumerate().flat_map(|(k, mut word)| {
            std::iter::from_fn(move || {
                if word == 0 {
                    return None;
                }
                let i = word.trailing_zeros() as usize;
                word &= word - 1;
                Some(64 * k + i)
            })
        })
    }
}
/// The first cell of each row in a word of a mask.
const COLUMN: u64 = 0x0001_0001_0001_0001;

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct Patch {
    pub baseline: crate::Inventory,
    #[cfg(feature = "store")]
    #[serde(skip)]
    original: crate::site::beds::Bed,
    /// Undisturbed level of a fully flooded, initially horizontal pool.
    pub pool: Option<f64>,
    pub key: Key,
    pub level: usize,
    pub data: Shared<Vec<GroundCell>>,
    /// CoW handle to the freshly generated 256-cell base tile so retirement
    /// (`Archive::encode_with`) does not regenerate `site.tile(key)`.
    #[serde(skip)]
    pub(crate) untouched: Option<Shared<Vec<GroundCell>>>,
    /// Monotonic in-memory identity assigned whenever a patch is created or loaded.
    #[serde(skip)]
    pub(crate) born: u64,
    pub stamp: u64,
    pub active: bool,
    pub awake: f64,
    pub altered: bool,
    // Independent of the solver's news and the renderer's single revision.
    // A session may send one picture after several physics steps.
    #[serde(skip)]
    pub(crate) unsent: CellMask,
    pub near: bool,
    pub soil_active: bool,
    pub wet: bool,
    /// How many times higher than beside somebody a wave must be to keep the water
    /// here computed, see [`crate::dynamics::faded`]. The camera does not count.
    pub far: f64,
    /// Seconds for which nothing has pushed on the water here enough to show.
    pub coasts: f64,
    /// The immersion pass borrowed columns here. Independent of wetness:
    /// infiltration or freezing can consume all liquid before the next pass.
    pub contacted: bool,
    /// Whether what stands in the water here has moved so far that the water has to give
    /// way, and how much each cell held back when it last did, with the level of that [m].
    pub jostled: bool,
    pub moored: Vec<[f64; 2]>,
    /// A changing pack has a separate enthalpy clock. It need not be
    /// flowing or keep a mechanical halo to continue exchanging heat.
    /// The same holds of a film that soaks in.
    pub thermal: bool,
    /// Sensible heat exchange refines an existing stencil without
    /// requiring a hydraulic graph when its other sources have left.
    pub conducting: bool,
    /// Melt needs open faces even on a film whose discharge is below
    /// the propagating-wave threshold.
    pub draining: bool,
    /// A melt front and its receiving faces retain their original
    /// pitch until moving runoff has drained or entered an established pool.
    pub film: Film,
    /// Fine receivers fed by a mobile film in the current hydraulic pass.
    #[serde(skip)]
    pub(crate) fed_film: Film,
    /// Real inward runoff since the last source pass, including a front
    /// whose opposite incident momenta cancel within this volume.
    pub received_drain: bool,
    /// A real injection or contact with the water keeps its numerical
    /// neighbourhood while that disturbance is still propagating.
    pub forcing_site: bool,
    /// Propagation distance [m] since the last direct wheel or parcel impulse.
    /// None for generated terrain and after the wake crosses the outer guard.
    pub wake: Option<f64>,
    /// Mechanical disturbance is a set of physical cells. A contact on one
    /// side of the patch does not release every deposit on its other side.
    pub released: Vec<bool>,
    /// A new local load may need a fine receiver even while the rest
    /// of this tile is already sliding.
    new_rim: bool,
    pub rubble: Rubble,
    /// How far each column has moved since anybody asked whether it stands [m].
    pub slid: Vec<f64>,
    /// Water in the ground still sinks or flows, or something was cut open.
    pub seeping: bool,
    /// Cells at rest still remember the load that passed over them. Nothing
    /// moves or shows while that fades, so it needs no faces and no neighbours.
    pub fading: bool,
    /// Snow and minerals can arrest independently on the same column.
    pub snow_active: bool,
    pub snow_released: Vec<bool>,
    /// Distance travelled by an incident characteristic through the outer
    /// guard patch. Until it has crossed, another guard cannot be activated.
    pub front: f64,
    /// Seconds since anything in here moved that somebody could see or feel. A
    /// new tile starts at 0, so that what it brings along can show itself.
    pub calm: f64,
    /// Seconds since water in here ran as fast as in a wave that shows.
    pub still: f64,
    /// Level [m] at which the water in here came to rest. None if it has not run since.
    pub mark: Option<f64>,
    /// Height [m] of the wave that all would make which fell in here since the water
    /// last woke, if it had come at once and everywhere, and by how much frost and soil
    /// changed its level.
    pub fell: f64,
    /// Whether the water in here runs in this tick.
    pub runs: bool,
    pub first: usize,
    /// Height [m] that bodies take up in each column, as long as they stand in it.
    /// No soil flows in there. Empty where there are none.
    pub(crate) stands: Vec<f32>,
    /// Its own step in the water solver.
    pub(crate) pace: crate::dynamics::Pace,
    finer: Shared<Vec<Residual>>,
    pub shapes: Shared<Vec<Arc<oxel_hydro::Relief>>>,
    /// The last change that a picture shows, of water or of anything else.
    shows: Revision,
    /// Cells whose place finer ones take, in a tile at full resolution.
    pub covered: CellMask,
    /// Something moves in a leaf over this tile.
    pub hosts: bool,
    /// How finely a leaf splits the cells under it. None for a tile.
    pub split: Option<leaf::Split>,
    /// The cells above a leaf as they were when both sides last agreed.
    pub above: Vec<GroundCell>,
    /// Cells of a leaf that changed since.
    pub dirty: CellMask,
    /// How often anything in it changed.
    pub edits: u64,
    /// Edits on a host tile caused by one of its leaves' own writebacks.
    /// Sibling leaves cover disjoint cells and need not re-scan for these.
    #[serde(skip)]
    pub(crate) leaf_edits: u64,
    /// The same when all numbers in it were last found to be numbers, see [`crate::mend`].
    pub(crate) sound: Option<u64>,
    /// Cells that changed for everybody to see since the leaves over this tile
    /// were last brought up to date.
    pub news: CellMask,
    /// The same of its tile, when a leaf last took over what changed there.
    pub heard: u64,
    /// Host direct-edit count (`edits - leaf_edits`) last synced into this leaf.
    #[serde(skip)]
    pub(crate) heard_direct: u64,
    pub(crate) fresh: Fresh,
    /// Cells that may remember a load. All others do not.
    pub loads: CellMask,
    /// What the banks know of the shape of this ground.
    pub(crate) lay: Option<Box<crate::dynamics::Lay>>,
    /// The last change that was more than moving water.
    solid: Revision,
    /// What share of its look the soil of a cell has changed at most since a
    /// picture was told, and where. Silt settles by less in a tick than anybody
    /// can see.
    unseen: (f64, CellMask),
    /// How far its water has run by itself since then, in the least steps that show, and
    /// where.
    unseen_water: (f64, CellMask),
    /// What this ground was restored from. If nobody touches it, it goes back
    /// to that, bit for bit.
    pub saved: Option<Arc<Archive>>,
    /// Until when it knows the weather, if there is any.
    pub(crate) sky: Option<Since>,
}

/// Cells that changed since somebody last looked, for each who keeps what follows from
/// them: the slides the loads, and the banks the heights.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
pub(crate) struct Fresh {
    pub loads: CellMask,
    pub heights: CellMask,
}
impl Fresh {
    pub const ALL: Self = Self {
        loads: CellMask::ALL,
        heights: CellMask::ALL,
    };
    /// The soil or the snow of these cells changed.
    fn mark(&mut self, cells: CellMask) {
        self.loads.extend(cells);
        self.heights.extend(cells);
    }
}

/// When something last changed, and in which fine cells. The first number is the
/// revision before that. None means a change of unknown extent.
#[derive(Clone, Copy, Default, PartialEq, serde::Serialize, serde::Deserialize)]
struct Revision {
    stamp: u64,
    source: Option<(u64, CellMask)>,
}
impl Revision {
    fn mark(&mut self, epoch: u64, cells: CellMask) {
        if self.stamp != epoch {
            *self = Self {
                stamp: epoch,
                source: Some((self.stamp, cells)),
            };
        } else if let Some((_, old)) = &mut self.source {
            old.extend(cells);
        }
    }
}

impl Patch {
    pub fn new(key: Key, site: &Site, level: usize) -> Self {
        Self::of(key, site, site.tile(key), level)
    }
    fn of(key: Key, site: &Site, cells: Vec<GroundCell>, level: usize) -> Self {
        let mut t = Self::blank(key, cells);
        #[cfg(feature = "store")]
        t.original.keep(site, &t.data);
        t.baseline = crate::Inventory::from_cells(&t.data, CELL * CELL);
        t.seeping = !site.standing_water(key);
        if !t.seeping && t.wet {
            let level = t.data[0].env.head();
            t.pool = t
                .data
                .iter()
                .all(|c| {
                    c.env.water.depth > crate::dynamics::FILM
                        && (c.env.head() - level).abs() < 1e-9
                        && c.env.water.vx == 0.
                        && c.env.water.vz == 0.
                })
                .then_some(level);
        }
        t.adapt(level);
        if t.level == 0 {
            t.untouched = Some(t.data.clone());
        }
        t
    }
    fn blank(key: Key, data: Vec<GroundCell>) -> Self {
        static NEXT_PATCH_ID: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
        let born = NEXT_PATCH_ID.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let data = Shared::from(data);
        let wet = data.iter().any(|s| s.env.water.depth > 0.);
        Self {
            key,
            baseline: Default::default(),
            #[cfg(feature = "store")]
            original: Default::default(),
            pool: None,
            level: 0,
            data,
            untouched: None,
            born,
            stamp: 0,
            shows: Default::default(),
            active: true,
            awake: 0.,
            altered: false,
            unsent: CellMask::default(),
            near: true,
            far: 1.,
            coasts: 0.,
            thermal: false,
            conducting: false,
            draining: false,
            film: Film::default(),
            fed_film: Film::default(),
            received_drain: false,
            soil_active: false,
            snow_active: false,
            snow_released: vec![false; 256],
            contacted: false,
            jostled: false,
            moored: Vec::new(),
            forcing_site: false,
            wake: None,
            released: vec![false; 256],
            new_rim: false,
            rubble: Rubble::new(256),
            slid: vec![0.; 256],
            fading: false,
            seeping: false,
            wet,
            first: 0,
            pace: Default::default(),
            front: 0.,
            calm: 0.,
            still: f64::INFINITY,
            mark: None,
            fell: 0.,
            runs: true,
            finer: Default::default(),
            shapes: Default::default(),
            covered: Default::default(),
            hosts: false,
            split: None,
            above: Vec::new(),
            dirty: Default::default(),
            edits: 0,
            leaf_edits: 0,
            sound: None,
            news: Default::default(),
            heard: 0,
            heard_direct: 0,
            fresh: Fresh::ALL,
            loads: Default::default(),
            lay: None,
            sky: None,
            stands: Vec::new(),
            solid: Default::default(),
            unseen: Default::default(),
            unseen_water: Default::default(),
            saved: None,
        }
    }
    #[inline]
    pub(crate) fn direct_edits(&self) -> u64 {
        self.edits - self.leaf_edits
    }

    /// On re-entry, inspect the same fine ice support in both the archive
    /// and the observer cache. A film can already exist under the ice:
    /// its first warm hydraulic step precedes the first melt source pass.
    fn restart_pack(&mut self, heating: bool) {
        if !self.wet {
            return;
        }
        // An already active ring can contain the very same wet snow as a
        // freshly decoded archive. Test coincident stocks on the original
        // support, never the product of two unrelated coarse means.
        let mut film = Film::default();
        for i in 0..SIDE * SIDE {
            let parent = ((i / SIDE) >> self.level) * self.n() + ((i % SIDE) >> self.level);
            let mean = &self.data[parent].env;
            if mean.water.depth == 0. {
                continue;
            }
            let c = self.fine(i);
            let e = &c.env;
            let h = e.water.depth;
            // The first hot flux also moves any thin puddle in the same
            // coarse volume. Do not combine its water with dry siblings
            // before the source is evaluated, even for a delayed thaw.
            if h <= 0. || (!heating && e.snow_swe == 0.) {
                continue;
            }
            if e.snow_swe > 0. {
                self.draining = true;
            }
            if h <= e.snow_swe + e.snow_liquid || crate::dynamics::below_wave_scale(h) {
                self.draining = true;
                film.mark(i);
            }
        }
        self.film.extend(film);
    }
    fn load(
        key: Key,
        site: &Site,
        level: usize,
        cold: Option<Arc<Archive>>,
        age: climate::Interval,
        weather: Option<&Weathering>,
        active: bool,
    ) -> Self {
        Self::load_with_base(key, site, level, (cold, None), age, weather, active)
    }
    fn load_with_base(
        key: Key,
        site: &Site,
        level: usize,
        (mut cold, base): (Option<Arc<Archive>>, Option<Vec<GroundCell>>),
        age: climate::Interval,
        weather: Option<&Weathering>,
        active: bool,
    ) -> Self {
        if let Some(w) = weather {
            let tracks = cold.as_mut().and_then(Archive::take_tracks);
            let cells = site.lying_tile(key);
            let since = w.since(&cells);
            let mut t = Self::of(key, site, cells.into_iter().map(|(c, _)| c).collect(), 0);
            if level > 0 {
                t.untouched = None;
            }
            t.sky = Some(match cold {
                Some(a) => {
                    a.clone().restore(&mut t);
                    age.apply(&mut t);
                    since.kept(a.sky.as_deref(), a.cells())
                }
                None => since,
            });
            if active || tracks.is_some() {
                w.join(&mut t);
            }
            if let Some(tracks) = tracks {
                for (i, c) in t.data.iter_mut().enumerate() {
                    tracks[Track::index(i)].apply(c);
                }
            }
            t.adapt(level);
            return t;
        }
        if let Some(a) = cold {
            let mut t = match base {
                Some(cells) => Self::of(key, site, cells, 0),
                None => Self::new(key, site, 0),
            };
            if level > 0 {
                t.untouched = None;
            }
            a.restore(&mut t);
            t.seeping = t.data.iter().any(|c| c.env.pore_water > 0.);
            age.apply(&mut t);
            t.adapt(level);
            t
        } else {
            Self::new(key, site, level)
        }
    }
    pub fn n(&self) -> usize {
        SIDE >> self.level
    }
    /// Level of the water in solver cell `i`. A large cell at a shore is only partly
    /// under water, which then stands higher than its mean depth over the mean bed.
    pub fn stage(&self, i: usize) -> f64 {
        let e = &self.data[i].env;
        match self.shapes.last() {
            Some(shape) if e.displacement == 0. => e.water.bed + shape.level(i, e.water.depth),
            _ => e.head(),
        }
    }
    pub fn spacing(&self) -> f64 {
        self.split
            .map_or(CELL * (1 << self.level) as f64, |s| s.pitch())
    }
    pub fn area(&self) -> f64 {
        self.spacing().powi(2)
    }
    pub fn index(&self, c: Key) -> usize {
        (((c[1] & 15) as usize >> self.level) * self.n()) + ((c[0] & 15) as usize >> self.level)
    }
    pub fn point(&self, i: usize) -> Location {
        if let Some(s) = self.split {
            return s.centre([
                (self.key[0] << 4) + (i % SIDE) as i128,
                (self.key[1] << 4) + (i / SIDE) as i128,
            ]);
        }
        // A wide cell has an even number of fine cells on a side.
        // Only a finest cell has its centre between lattice lines.
        let n = self.n();
        let step = 1_usize << self.level;
        let at = |tile, k| tile * 16 + (k * step + step / 2) as i128;
        let half = if self.level == 0 { CELL / 2. } else { 0. };
        Location {
            cell: [at(self.key[0], i % n), at(self.key[1], i / n)],
            local: [half, 0., half],
            ..Location::ZERO
        }
    }
    pub fn adapt(&mut self, level: usize) {
        if level == self.level {
            return;
        }
        self.stands.clear();
        self.fresh = Fresh::ALL;
        self.pace.stir(CellMask::ALL);
        if level > self.level {
            self.forget_loads();
        }
        let remap = |old: &[bool], moving: bool| {
            let mut mask = vec![false; (SIDE >> level).pow(2)];
            if moving {
                for j in 0..SIDE {
                    for i in 0..SIDE {
                        mask[(j >> level) * (SIDE >> level) + (i >> level)] |=
                            old[(j >> self.level) * self.n() + (i >> self.level)];
                    }
                }
            }
            mask
        };
        let snow = remap(&self.snow_released, self.snow_active);
        self.released = remap(&self.released, self.soil_active);
        let (n, m) = (SIDE >> level, self.n());
        let old = std::mem::replace(&mut self.slid, vec![0.; n * n]);
        let from = self.level;
        let all_pairs = (0..SIDE * SIDE).map(|k| {
            let (i, j) = (k % SIDE, k / SIDE);
            [
                (j >> from) * m + (i >> from),
                (j >> level) * n + (i >> level),
            ]
        });
        if old.iter().any(|&v| v > 0.) {
            for [a, b] in all_pairs.clone() {
                self.slid[b] = self.slid[b].max(old[a]);
            }
        }
        let pairs = all_pairs.clone().filter(|_| self.soil_active);
        let mut rubble = self.rubble.at_level(n * n, pairs);
        rubble.grows_from(&self.rubble, all_pairs);
        self.rubble = rubble;
        self.snow_released = snow;
        while self.level < level {
            let coarser = Shared::from(compress(&self.data, self.n() / 2));
            let bed = |c: &[GroundCell], i: usize| c[i].env.water.bed;
            let below = self.shapes.last().map(|s| &**s);
            let shape = oxel_hydro::Relief::reduce(
                self.n() / 2,
                |k| bed(&self.data, k),
                |i| bed(&coarser, i),
                below,
            );
            self.shapes.push(Arc::new(shape));
            self.finer.push(Residual {
                mean: coarser.clone(),
                pixels: std::mem::replace(&mut self.data, coarser),
            });
            self.level += 1;
        }
        while self.level > level {
            let finer = self.finer.pop().expect("finer columns for each level");
            let shape = self.shapes.pop().expect("a shape for each level");
            self.data = finer.promote(&self.data, self.n(), &shape);
            self.level -= 1;
        }
        if !self.runs && self.pool.is_some() && self.altered {
            self.coast();
        }
        if !self.altered {
            self.untouched = (self.level == 0 && self.sky.as_ref().is_none_or(Since::is_raw))
                .then(|| self.data.clone());
        }
    }
    /// Whether `untouched` holds a separate 256-cell heap copy beyond `data` and `finer`.
    #[cfg(test)]
    pub(crate) fn untouched_copy(&self) -> bool {
        let Some(u) = &self.untouched else {
            return false;
        };
        let ptr = u.as_ptr();
        ptr != self.data.as_ptr() && self.finer.first().is_none_or(|r| ptr != r.pixels.as_ptr())
    }
    /// Only ground out of the vehicle's reach is coarsened or put away. A load
    /// is gone long before anything can press there again.
    pub fn forget_loads(&mut self) {
        if std::mem::take(&mut self.fading) {
            for c in &mut self.data {
                c.layer.confinement = 0.;
            }
        }
    }
    pub fn disturb(&mut self, i: usize) {
        if self.pool.is_some() && !self.released[i] && self.level == 0 {
            self.new_rim |= [i % SIDE, i / SIDE]
                .into_iter()
                .any(|x| !(2..SIDE - 2).contains(&x));
        }
        self.released[i] = true;
        if self.level == 0 {
            self.fresh.loads.mark(i);
            self.fresh.heights.mark(i);
        }
        self.seeping = true;
        self.soil_active = true;
        if self.data[i].env.snow_swe > 0. {
            self.disturb_snow(i);
        }
    }
    pub fn transform(
        &mut self,
        i: usize,
        mut f: impl FnMut(&mut GroundCell, usize) -> bool,
    ) -> bool {
        let n = self.n();
        Residual::transform(
            &mut self.data[i],
            i,
            n,
            &mut self.finer,
            &mut self.shapes,
            &mut f,
        )
    }
    pub fn disturb_snow(&mut self, i: usize) {
        self.snow_released[i] = true;
        self.snow_active = true;
    }
    /// Water moved in the ground. Only a change of pool size can show.
    pub fn soak(&mut self, epoch: u64) {
        self.pace.holds = None;
        self.alter(epoch);
        self.edits += 1;
        self.comes(epoch);
    }
    /// Its cells but for those whose place finer ones take.
    pub fn own(&self) -> CellMask {
        CellMask::first(self.data.len()).without(self.covered)
    }
    /// Whether the water in here has nothing left to do by itself. If none of the
    /// tiles beside it moves either, it stops.
    pub fn rests(&self) -> bool {
        self.calm >= Self::AWAKE && self.awake <= 0. && !self.jostled && !self.draining
    }
    /// A wheel settling into sand still disturbs the ground on each
    /// pass. Only keep solving faces if the water itself responds.
    /// Moving treads and new discharges retain their explicit wakes.
    pub(crate) fn water_rests(&self) -> bool {
        self.calm >= Self::AWAKE
            && (self.awake <= 0.
                || self.pace.trail.free && self.wake.is_none() && !self.forcing_site)
            && !self.jostled
            && !self.draining
    }
    /// Whether what stands in cell `i` is another one than the water there last gave way
    /// to, by more than a wave that anybody could see.
    pub fn gives_way(&self, i: usize) -> bool {
        let [held, level] = Self::holds_back(&self.data[i].env);
        let Some(&[was, before]) = self.moored.get(i) else {
            return held > 0.;
        };
        let least = crate::dynamics::STRIKES * self.far;
        let change = (held - was).abs();
        if self.pace.trail.free && held.min(was) > 0. {
            // A stationary body can displace up to one column area
            // times the rise in incident level. A change beyond that
            // envelope is motion of the body itself.
            change > least + (level - before).abs()
        } else {
            change > least || held.min(was) > 0. && (level - before).abs() > least
        }
    }
    fn holds_back(c: &oxel_hydro::Column) -> [f64; 2] {
        [c.displacement, c.displacement_level_m.unwrap_or(0.)]
    }
    /// See whether the water has to give way to something, and take down what it is. The
    /// pickup wades anew in every tick, which wakes the water around it anyway.
    pub fn moor(&mut self) {
        self.jostled = if self.contacted {
            (0..self.data.len()).any(|i| self.gives_way(i))
        } else {
            !self.moored.is_empty()
        };
        if self.jostled {
            self.moored.clear();
            if self.contacted {
                let held = self.data.iter().map(|c| Self::holds_back(&c.env));
                self.moored.extend(held);
            }
        }
    }
    /// The bed takes what is left of the speed. Depth stays to the last bit.
    pub fn stop(&mut self) -> bool {
        if !self
            .data
            .iter()
            .any(|c| c.env.water.vx != 0. || c.env.water.vz != 0.)
        {
            return false;
        }
        for w in self.data.iter_mut().map(|c| &mut c.env.water) {
            (w.vx, w.vz) = (0., 0.);
        }
        true
    }
    /// How long a tile stays awake after its last wave [s].
    pub const AWAKE: f64 = 1.;
    /// Keep support for a localized fluid impulse even after both foci leave.
    /// Coarsen successive rings only as its characteristic travels outward.
    pub fn wake_water(&mut self) -> bool {
        let replan = self.awake <= 0. || self.wake.is_none_or(|s| s >= TILE * 0.5);
        self.wake = Some(0.);
        self.awake = Self::AWAKE;
        self.front = TILE;
        replan
    }
    /// The water in here moves on by itself, in cells as wide as other waves get.
    /// Says whether the plan has to know.
    pub fn rouse(&mut self) -> bool {
        (self.front, self.fell) = (TILE, 0.);
        self.pace.stirs = Default::default();
        std::mem::replace(&mut self.awake, Self::AWAKE) <= 0.
    }
    /// `volume` [m³] fell into the water of solver cell `i` with a momentum over
    /// the density of water of `push` [m⁴/s], or something else gave it that much.
    /// This wakes the tile only for a wave that shows: one that stands out in this
    /// cell, or one from all that fell since, over the whole tile. What makes less
    /// stays where it is until the tile has its turn. `silt` [m³] came with it. Says
    /// whether the plan has to know.
    pub fn take_in(&mut self, epoch: u64, i: usize, volume: f64, silt: f64, push: f64) -> bool {
        self.wet = true;
        let holds = self.pace.holds;
        self.splash(epoch, i);
        // Whatever runs already shows its waves by itself.
        if self.awake > 0. {
            return false;
        }
        let depth = self.data[i].env.water.depth;
        if depth > 0. {
            self.fell += (volume + push / (GRAVITY * depth).sqrt()) / (TILE * TILE);
        }
        let least = crate::dynamics::STRIKES * self.far;
        if self.fell > least || crate::dynamics::stands_out(self, i) > least {
            return self.rouse();
        }
        self.pace.holds = holds.map(|h| h.with(volume, silt));
        false
    }
    pub fn touch_cells(&mut self, epoch: u64, edited: CellMask) {
        if self.split.is_some() {
            self.dirty.extend(edited);
        }
        self.solid.mark(epoch, edited);
        self.fresh.mark(edited);
        self.touch_water(epoch, edited);
    }
    /// The water in these cells moved, and the look of their soil changed by no
    /// more than the share `by`. A picture hears of that once it adds up to
    /// something.
    pub fn touch_silt(&mut self, epoch: u64, edited: CellMask, by: f64) {
        /// Half a step of an 8 bit colour.
        const SHOWS: f64 = 1. / 512.;
        if by > 0. {
            self.fresh.mark(edited);
            self.unseen.0 += by;
            self.unseen.1.extend(edited);
            if self.unseen.0 > SHOWS || tells_all() {
                let (_, cells) = std::mem::take(&mut self.unseen);
                self.solid.mark(epoch, cells);
                return self.touch_water(epoch, cells);
            }
        }
        self.touch_water(epoch, edited);
    }
    /// Only the free water in these cells moved: its depth, its speed and what it
    /// carries. A picture then leaves soil and snow as it has them.
    pub fn touch_water(&mut self, epoch: u64, edited: CellMask) {
        self.shows.mark(epoch, edited);
        self.unseen_water.1.leave(edited);
        self.runs_on(epoch, edited);
    }
    /// The water in these cells ran on by itself, by so many of the least steps
    /// that show, see [`crate::view::steps`]. A picture hears of that once it adds
    /// up to one.
    pub fn run_water(&mut self, epoch: u64, edited: CellMask, by: f64) {
        self.unseen_water.0 += by;
        self.unseen_water.1.extend(edited);
        if self.unseen_water.0 > 1. || tells_all() {
            let (_, cells) = std::mem::take(&mut self.unseen_water);
            self.shows.mark(epoch, cells);
        }
        self.runs_on(epoch, edited);
    }
    pub(crate) fn alter(&mut self, epoch: u64) {
        // Even a change below the display threshold switches every pool
        // from the authored fine water to the solver's pitch (Patch::pool).
        if !self.altered && self.level > 0 && self.wet {
            self.shows.mark(epoch, CellMask::ALL);
        }
        self.altered = true;
    }
    fn runs_on(&mut self, epoch: u64, edited: CellMask) {
        self.stamp = epoch;
        self.unsent.extend(edited);
        self.news.extend(edited);
        self.edits += 1;
        self.pace.stir(edited);
        self.alter(epoch);
    }
    /// What it kept of its finer cells may have been spoilt as well. That comes back
    /// from the authored ground, for the cells that hold no numbers.
    pub fn cure_finer(&mut self, authored: &Self) {
        for (mine, new) in self.finer.iter_mut().zip(authored.finer.iter()) {
            for (all, new) in [(&mut mine.pixels, &new.pixels), (&mut mine.mean, &new.mean)] {
                if all.iter().all(GroundCell::is_sound) {
                    continue;
                }
                for (c, n) in all.iter_mut().zip(new.iter()).filter(|c| !c.0.is_sound()) {
                    *c = *n;
                }
            }
        }
    }
    /// These cells are as they were, but a picture shows them otherwise now.
    pub fn look_again(&mut self, epoch: u64, cells: CellMask) {
        self.unsent.extend(cells);
        self.solid.mark(epoch, cells);
        self.shows.mark(epoch, cells);
        self.stamp = epoch;
    }
    /// It holds the same ground up to rounding, in other cells or for the first time.
    /// Nobody sees that, so only a test hears of it.
    fn comes(&mut self, epoch: u64) {
        if tells_all() {
            self.look_again(epoch, CellMask::ALL);
        }
    }
    /// When anything but its free water last changed.
    pub(crate) fn worked(&self) -> u64 {
        self.solid.stamp
    }
    /// When what it shows last changed.
    #[cfg(test)]
    pub(crate) fn shown(&self) -> u64 {
        self.shows.stamp
    }
    /// Someone brought it here as it last was at this revision.
    pub(crate) fn since(&mut self, stamp: u64) {
        self.unsent = CellMask::ALL;
        (self.stamp, self.shows) = (
            stamp,
            Revision {
                stamp,
                source: None,
            },
        );
    }
    /// Only solver cell `i` changed.
    pub fn touch_cell(&mut self, epoch: u64, i: usize) {
        let mut edited = CellMask::default();
        edited.mark_block(i, self.level);
        self.touch_cells(epoch, edited);
    }
    /// Only the free water in solver cell `i` moved.
    pub fn stir_cell(&mut self, epoch: u64, i: usize) {
        let mut edited = CellMask::default();
        edited.mark_block(i, self.level);
        self.touch_water(epoch, edited);
    }
    /// Something came to rest on solver cell `i`, or left it. The solver looks at
    /// the whole tile again, a picture at this cell.
    pub fn strew(&mut self, epoch: u64, i: usize) {
        self.touch_cell(epoch, i);
        self.news = CellMask::ALL;
        self.pace.stir(CellMask::ALL);
    }
    /// Something fell into the water of solver cell `i`. The solver looks at the
    /// whole tile again, a picture at the water of this cell.
    pub fn splash(&mut self, epoch: u64, i: usize) {
        self.stir_cell(epoch, i);
        self.news = CellMask::ALL;
        self.pace.stir(CellMask::ALL);
    }
    /// Anything in the tile may have changed. Say which cells did where you can:
    /// the mesh then looks at those alone.
    pub fn touch(&mut self, epoch: u64) {
        self.since(epoch);
        self.news = CellMask::ALL;
        self.fresh = Fresh::ALL;
        self.edits += 1;
        self.solid = Revision {
            stamp: epoch,
            source: None,
        };
        (self.unseen, self.unseen_water) = Default::default();
        self.pace.stir(CellMask::ALL);
        self.altered = true;
    }
    /// What it kept of its finer cells, from the finest up. Each level holds these
    /// cells and what they made together when they were joined.
    pub(crate) fn kept(&self) -> &[Residual] {
        &self.finer
    }
    /// True when a cloned read-only worker patch was never modified relative to `base`.
    pub(crate) fn is_unchanged_from(&self, base: &Self) -> bool {
        Shared::ptr_eq(&self.data, &base.data)
            && self.born == base.born
            && self.edits == base.edits
            && self.leaf_edits == base.leaf_edits
            && self.heard == base.heard
            && self.heard_direct == base.heard_direct
            && self.loads == base.loads
            && self.above == base.above
            && self.contacted == base.contacted
            && self.awake.to_bits() == base.awake.to_bits()
            && self.wake.map(f64::to_bits) == base.wake.map(f64::to_bits)
            && self.wet == base.wet
            && self.stamp == base.stamp
            && self.shows == base.shows
            && self.solid == base.solid
            && self.dirty == base.dirty
            && self.covered == base.covered
            && self.hosts == base.hosts
            && self.jostled == base.jostled
            && self.altered == base.altered
            && self.soil_active == base.soil_active
            && self.snow_active == base.snow_active
            && self.seeping == base.seeping
            && self.forcing_site == base.forcing_site
            && self.front.to_bits() == base.front.to_bits()
            && self.calm.to_bits() == base.calm.to_bits()
            && self.fell.to_bits() == base.fell.to_bits()
            && self.new_rim == base.new_rim
            && self.news == base.news
            && self.unsent == base.unsent
            && self.released == base.released
            && self.snow_released == base.snow_released
            && self.fresh.loads == base.fresh.loads
            && self.fresh.heights == base.fresh.heights
            && self.stands.len() == base.stands.len()
            && self
                .stands
                .iter()
                .zip(&base.stands)
                .all(|(a, b)| a.to_bits() == b.to_bits())
            && self.slid.len() == base.slid.len()
            && self
                .slid
                .iter()
                .zip(&base.slid)
                .all(|(a, b)| a.to_bits() == b.to_bits())
            && self.moored.len() == base.moored.len()
            && self
                .moored
                .iter()
                .zip(&base.moored)
                .all(|(a, b)| a[0].to_bits() == b[0].to_bits() && a[1].to_bits() == b[1].to_bits())
            && self.rubble.eq_bits(&base.rubble)
    }
    /// One fine cell with everything it holds, for a solver. A picture reads only
    /// the numbers it shows, see [`crate::view`].
    pub fn fine(&self, i: usize) -> GroundCell {
        if self.level == 0 {
            return self.data[i];
        }
        if !self.altered {
            return self.finer[0].pixels[i];
        }
        let at = |level: usize| ((i / SIDE) >> level) * (SIDE >> level) + ((i % SIDE) >> level);
        let mut parent = at(self.level);
        let mut now = &self.data[parent];
        let mut own;
        for level in (0..self.level).rev() {
            let (child, tier) = (at(level), &self.finer[level]);
            let n = SIDE >> (level + 1);
            now = if now == &tier.mean[parent] {
                &tier.pixels[child]
            } else {
                own = tier.group(parent, n, now, &self.shapes[level])
                    [child % 2 + child / (2 * n) % 2 * 2];
                &own
            };
            parent = child;
        }
        *now
    }
}

/// Whether pictures hear of every change at once, also of those that nobody can see:
/// waves too small to show, a tile that comes, goes or gets larger cells and holds the
/// same ground up to rounding, land that a tile knows until another moment of the
/// weather. A test needs that to compare a picture with one that is made anew.
#[cfg(test)]
pub(crate) static TELL_ALL: std::sync::atomic::AtomicBool =
    std::sync::atomic::AtomicBool::new(false);
#[cfg(test)]
thread_local! {
    /// How often all that a picture knows of a place was mixed on this thread.
    pub(crate) static BLENDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}
#[inline]
fn tells_all() -> bool {
    #[cfg(test)]
    return TELL_ALL.load(std::sync::atomic::Ordering::Relaxed);
    #[cfg(not(test))]
    false
}

/// Which tiles will be there, at which level, and whether physics runs in them
/// or somebody only looks.
struct Plan {
    /// For each tile in memory.
    known: Vec<Option<(usize, bool)>>,
    /// For all others, in the order in which they are loaded.
    new: BTreeMap<Key, Option<(usize, bool)>>,
}
impl Plan {
    fn new(tiles: usize) -> Self {
        Self {
            known: vec![None; tiles],
            new: BTreeMap::new(),
        }
    }
    #[inline]
    fn entry(&mut self, ids: &KeyMap<usize>, k: Key) -> &mut Option<(usize, bool)> {
        match ids.get(&k) {
            Some(&i) => &mut self.known[i],
            None => self.new.entry(k).or_default(),
        }
    }
}
pub struct Atlas {
    store: Option<store::Store>,
    /// Portable checkpoints keep the same rule after losing their file handle.
    exact_retirement: bool,
    pub(crate) parked: crate::parked::Parked,
    climate: climate::Clock,
    pub(crate) dormant: Places<Arc<Archive>>,
    /// Compressed snow still relative to this reading of the sky.
    snow_tracks: std::collections::BTreeSet<Key>,
    pub(crate) drifts: Places<water::Drift>,
    pub stamps: Mutex<Shared<StampIndex>>,
    /// Tiles put away since the last look at `stamps`, with their revisions.
    retired: Mutex<KeyMap<u64>>,
    // Only a session draining cell edits subscribes to changes off the sheet.
    pub(crate) unsent_tiles: Option<std::collections::BTreeSet<Key>>,
    /// A renderer that missed more changes than fit must refresh its grid.
    pub(crate) reset_before: u64,
    /// The cells of tiles as they were given to the archive.
    #[cfg(test)]
    pub given: KeyMap<Vec<GroundCell>>,
    pub site: Site,
    pub patches: Vec<Patch>,
    pub ids: Shared<KeyMap<usize>>,
    pub serial: u64,
    pub geometry: u64,
    pub refreshed: usize,
    /// Time of this tick in s, for what ages while it rests.
    pub now: f64,
    pub driver: Key,
    /// The last tiles it was in, the present one first. They only tell which ground to work
    /// out ahead, so no save needs them.
    trail: [Option<Key>; 5],
    /// Time of the last crossing of a tile by the main simulation centre.
    travelling: Option<f64>,
    pub(crate) pickup: bool,
    pub(crate) resolution: Coverage,
    /// Scratch for non-square demand. Never used to choose load order.
    footprint: KeyMap<()>,
    /// Extra places with the same support as the primary simulation centre.
    pub(crate) centres: Vec<Key>,
    /// Read-only caches, independent of the physical graph.
    observers: Vec<Key>,
    /// Another place that runs in full, for whatever the player is in.
    pub focus: Option<Key>,
    /// Whether the tide of [`crate::Geology::inlet`] runs.
    pub tide: bool,
    pub replan: bool,
    /// All water steps together and none rests: what a rig judges the rest against.
    pub restless: bool,
    pub water: crate::WaterSettings,
    pub water_reach: Option<f64>,
    /// The sea that the water goes on into.
    pub sea: Option<crate::Sea>,
    /// Tiles that bodies of other crates move on, see [`crate::Land::hold`].
    pub held: Vec<Key>,
    /// Ground under guests, independent of the holds of rigid bodies.
    pub(crate) guests: Vec<Key>,
    roads: roads::Roads,
    /// The same for those that the ground meets by their skin.
    pub(crate) dug: Vec<Key>,
    /// The vehicles, each of which holds back its own water.
    pub(crate) holders: Vec<crate::pressure::Holder>,
    /// Water that bodies of other crates hold back.
    pub floats: crate::pressure::Floats,
    /// What was displaced before the world opened, and nobody has claimed since.
    pub kept: crate::pressure::Kept,
    /// What stands in the water for good, by cell. See [`crate::Land::build`].
    pub built: KeyMap<crate::around::Built>,
    /// Water that comes back to these cells as soon as they are in memory, m.
    pub owed: Vec<(Key, f64)>,
    /// Display-only fine prints. Never read by the simulation.
    pub imprints: crate::imprint::Imprints,
    /// Finer cells over some of the tiles at full resolution, see [`leaf`].
    pub split: leaf::Split,
    pub leaves: Vec<Patch>,
    pub leaf_ids: Shared<KeyMap<usize>>,
    /// Goes up whenever a leaf comes or goes.
    pub weave: u64,
    /// What leaves that were put away still show.
    pub reliefs: leaf::Reliefs,
    pub(crate) weather: Option<Weathering>,
    /// What rain has just done to the top of all land.
    pub(crate) damp: crate::falling::Damp,
    /// Its stations count on. Without a sky the weather comes by hand again.
    pub(crate) under_sky: bool,
    /// Soil, pore and snow parameters synced from `Domain::set_soil_params`.
    pub(crate) soil: oxel_soil::SoilParams,
    /// Set when a bounded worker map observes a tile lookup or edit outside its slice.
    pub(crate) outside: Option<std::sync::atomic::AtomicBool>,
}
impl Atlas {
    /// Resident patches holding a separate `untouched` copy: `[altered, unaltered]`.
    #[cfg(test)]
    pub(crate) fn untouched_copies(&self) -> [usize; 2] {
        let (mut altered, mut unaltered) = (0, 0);
        for p in &self.patches {
            if p.untouched_copy() {
                if p.altered {
                    altered += 1;
                } else {
                    unaltered += 1;
                }
            }
        }
        [altered, unaltered]
    }
    pub fn new(site: Site) -> Self {
        Self {
            site,
            store: None,
            exact_retirement: false,
            parked: Default::default(),
            climate: Default::default(),
            dormant: Default::default(),
            snow_tracks: Default::default(),
            drifts: Default::default(),
            stamps: Default::default(),
            retired: Default::default(),
            unsent_tiles: None,
            reset_before: 0,
            #[cfg(test)]
            given: Default::default(),
            patches: Vec::new(),
            ids: Default::default(),
            serial: 1,
            geometry: 0,
            refreshed: 0,
            now: 0.,
            driver: [0; 2],
            trail: [None; 5],
            travelling: Some(0.),
            pickup: false,
            resolution: Coverage::default(),
            footprint: KeyMap::default(),
            observers: Vec::new(),
            centres: Vec::new(),
            focus: None,
            replan: true,
            restless: false,
            water: Default::default(),
            water_reach: None,
            sea: None,
            held: Vec::new(),
            guests: Vec::new(),
            roads: Default::default(),
            dug: Vec::new(),
            holders: vec![],
            floats: Default::default(),
            kept: Default::default(),
            built: Default::default(),
            owed: Vec::new(),
            tide: false,
            imprints: Default::default(),
            split: leaf::Split::GROUND,
            leaves: Vec::new(),
            leaf_ids: Default::default(),
            weave: 0,
            reliefs: Default::default(),
            weather: None,
            damp: Default::default(),
            under_sky: false,
            soil: Default::default(),
            outside: None,
        }
    }
    pub(crate) fn bound(&mut self) {
        self.outside = Some(std::sync::atomic::AtomicBool::new(false));
    }
    #[inline]
    pub(crate) fn note_outside(&self) {
        if let Some(flag) = &self.outside {
            flag.store(true, std::sync::atomic::Ordering::Relaxed);
        }
    }
    #[inline]
    pub(crate) fn is_outside(&self) -> bool {
        self.outside
            .as_ref()
            .is_some_and(|flag| flag.load(std::sync::atomic::Ordering::Relaxed))
    }
    #[inline]
    pub fn index(&self, c: Key) -> Option<(usize, usize)> {
        let t = self.road_index(tile(c))?;
        Some((t, self.patches[t].index(c)))
    }
    /// A distant wheel changes the packing without launching soil or snow.
    /// Leave the solver's support and the observer's cache where they are.
    pub(crate) fn track(&mut self, c: Key, change: Track) {
        if self.outside.is_some() {
            self.note_outside();
            return;
        }
        let key = tile(c);
        // Store-backed columns must change on the sheet that the writer
        // publishes. A separate dormant record would hide a saved edit
        // while driving, then disappear on the next checkpoint.
        if self.climate.held(key) {
            // The new load changes both the depth and the space available
            // for melt. Finish the old interval before compressing it.
            self.ensure(key, 0);
            self.replan = true;
        } else if self.exact_retirement && !self.ids.contains_key(&key) {
            self.ensure(key, Track::LEVEL);
            self.replan = true;
        }
        if let Some((t, i)) = self.index(c) {
            let patch = &mut self.patches[t];
            if !patch.active
                && let Some(w) = &self.weather
            {
                w.join_if_due(patch);
            }
            let side = 1 << Track::LEVEL.saturating_sub(patch.level);
            let n = patch.n();
            let first = i % n / side * side + i / n / side * side * n;
            let mut edited = CellMask::default();
            let data = &mut patch.data;
            for z in 0..side {
                for x in 0..side {
                    let j = first + x + n * z;
                    change.apply(&mut data[j]);
                    edited.mark_block(j, patch.level);
                }
            }
            patch.touch_cells(self.serial, edited);
        } else {
            if change.snow > 0. && self.weather.is_some() {
                self.snow_tracks.insert(key);
            }
            let archive = self.dormant.at(key, Default::default);
            Arc::make_mut(archive).track(local(c), change, self.serial);
            if let Some(keys) = &mut self.unsent_tiles {
                keys.insert(key);
            }
            self.retired
                .get_mut()
                .expect("the stamp lock is sound")
                .insert(key, self.serial);
        }
    }
    pub fn full(&self, c: Key) -> GroundCell {
        self.full_in(self.weather.as_ref(), c)
    }
    /// The same under other weather, where nobody works on the ground.
    pub(crate) fn full_in(&self, weather: Option<&Weathering>, c: Key) -> GroundCell {
        self.full_from(weather, c, None)
    }
    pub(crate) fn full_from(
        &self,
        weather: Option<&Weathering>,
        c: Key,
        originals: Option<&crate::site::Originals>,
    ) -> GroundCell {
        let key = tile(c);
        let s = match self.ids.get(&key) {
            Some(&k) if self.patches[k].active => return self.patches[k].fine(local(c)),
            _ if self.outside.is_some() => {
                self.note_outside();
                return GroundCell::default();
            }
            _ if let Some(w) = weather => w.read(self, c, originals),
            Some(&k) => self.patches[k].fine(local(c)),
            None => {
                let saved = self.archived(key);
                if let Some(cell) = saved.as_ref().and_then(|a| a.exact_point(local(c))) {
                    cell
                } else {
                    let virgin = self.site.initial_with(c, originals);
                    return self.archived_cell(c, virgin, saved.as_deref());
                }
            }
        };
        self.at_rest(key, s, weather.is_none())
    }
    /// Read a column outside the active window without a weather sheet.
    /// Whole-tile readers share the same archive and generated slopes.
    pub(crate) fn archived_cell(
        &self,
        c: Key,
        virgin: GroundCell,
        saved: Option<&Archive>,
    ) -> GroundCell {
        let mut cell = virgin;
        if let Some(a) = saved {
            cell = self.stored_column(a, c, cell);
            a.apply_track(&mut cell, local(c));
        }
        self.at_rest(tile(c), cell, true)
    }
    fn at_rest(&self, key: Key, mut s: GroundCell, use_clock: bool) -> GroundCell {
        if let Some(drift) = self.drifts.get(&key) {
            drift.apply(&mut s, self.now);
        }
        if use_clock && s.env.snow_swe > 0. {
            self.climate.interval(key).advance(&mut s);
        }
        s
    }
    fn stored_column(&self, a: &Archive, c: Key, raw: GroundCell) -> GroundCell {
        let mut cell = raw;
        a.restore_cell(&mut cell, local(c));
        #[cfg(feature = "store")]
        if a.exact.as_ref().is_some_and(|e| e.data.len() == 4)
            && let Some(store) = &self.store
        {
            store.surface(c, raw.env.water.bed, &mut cell);
        }
        cell
    }
    /// Read a few numbers of a cell. It is copied only where it does not lie there as it is.
    pub(crate) fn read<T>(&self, c: Key, numbers: impl FnOnce(&GroundCell) -> T) -> T {
        match self.ids.get(&tile(c)).map(|&k| &self.patches[k]) {
            Some(t) if t.active && t.level == 0 => numbers(&t.data[local(c)]),
            _ => numbers(&self.full(c)),
        }
    }
    fn mark_wake(&mut self, t: &mut Patch) {
        // A portable checkpoint keeps exact retirement even when it is
        // restored without a disk. Give both worlds the same mesh revision.
        if self.exact_retirement && t.altered {
            t.look_again(self.serial, CellMask::ALL);
        }
        // The reader tracks the initial weather pass independently of
        // whether this atlas preserves exact or rounded sleeping sheets.
        #[cfg(feature = "store")]
        if t.active
            && t.sky.is_some()
            && let Some(store) = &mut self.store
        {
            store.joined_weather(t.key);
        }
    }

    pub fn ensure(&mut self, id: Key, lev: usize) -> usize {
        if self.outside.is_some() {
            if let Some(&i) = self.ids.get(&id)
                && self.patches[i].active
                && self.patches[i].level == lev
            {
                return i;
            }
            self.note_outside();
            return 0;
        }
        if let Some(&i) = self.ids.get(&id) {
            let t = &mut self.patches[i];
            if t.level != lev || !t.active {
                if !t.active {
                    self.climate.resume(id).apply(t);
                    if let Some(w) = &self.weather {
                        w.join(t);
                        #[cfg(feature = "store")]
                        if let Some(store) = &mut self.store {
                            store.joined_weather(t.key);
                        }
                    }
                }
                if !t.active {
                    t.pace = Default::default();
                }
                t.adapt(lev);
                if let Some(drift) = self.drifts.remove(&id) {
                    drift.resume(t, self.now, self.serial);
                }
                t.active = true;
                t.comes(self.serial);
                self.geometry += 1;
                self.refreshed += t.data.len();
            }
            return i;
        }
        let cold = self.wake_tile(id);
        let mut t = Patch::load(
            id,
            &self.site,
            lev,
            cold,
            self.climate.resume(id),
            self.weather.as_ref(),
            true,
        );
        if let Some(drift) = self.drifts.remove(&id) {
            drift.resume(&mut t, self.now, self.serial);
        }
        self.mark_wake(&mut t);
        t.comes(self.serial);
        self.refreshed += t.data.len();
        self.geometry += 1;
        let i = self.patches.len();
        self.ids.insert(id, i);
        self.patches.push(t);
        i
    }
    /// A changed air temperature can start a new phase transition after
    /// an altered pack has equilibrated. Treat cached and archived patches
    /// identically, leaving unvisited, infinite terrain unallocated.
    pub fn temperature_changed(&mut self, heating: bool) {
        for t in &mut self.patches {
            if t.altered
                && t.data
                    .iter()
                    .any(|c| c.env.snow_swe > 0. || c.env.snow_liquid > 0.)
            {
                if !t.active {
                    self.climate.resume(t.key).apply(t);
                }
                t.restart_pack(heating);
                t.thermal = true;
                self.replan = true;
            }
        }
        let cold: Vec<_> = self
            .sleeping_keys()
            .into_iter()
            .filter(|&k| self.archived(k).is_some_and(|a| a.has_snow))
            .collect();
        for k in cold {
            let i = self.ensure(k, 0);
            self.patches[i].restart_pack(heating);
            self.patches[i].thermal = true;
            self.replan = true;
        }
    }
    /// End an interval of constant weather. Sleeping dry packs are evaluated under the
    /// weather that they slept in. Ticks may get longer or shorter meanwhile.
    pub fn begin_climate(&mut self, f: oxel_hydro::Forcing) {
        let air = climate::Air::new(f);
        if self.climate.changed(air) {
            // Install the new weather before activation can retire a tile.
            self.temperature_changed(air.heating());
            self.climate.begin(air);
        }
    }
    pub fn end_climate(&mut self, f: oxel_hydro::Forcing, dt: f64) {
        self.replan |= self.climate.record(climate::Air::new(f), dt, self.driver);
    }
    pub(crate) fn retained_melt_m3(&self) -> f64 {
        self.climate.melt_m3()
    }
    pub fn thaws_next(f: oxel_hydro::Forcing, dt: f64, c: &GroundCell) -> bool {
        climate::Air::new(f).next_thaws(c, dt)
    }
    pub fn edit(&mut self, at: Location, radius: f64) {
        let c = tile(at.cell);
        let r = (radius / TILE).ceil() as i128;
        for z in -r..=r {
            for x in -r..=r {
                let id = add(c, x, z);
                let i = self.ensure(id, 0);
                let t = &mut self.patches[i];
                t.awake = 3.;
                t.forcing_site |= id == c;
                t.front = TILE;
            }
        }
        self.replan = true;
    }
    /// A closed box starts at the finest pitch unless a reach is set. It
    /// starts in motion, so that what cannot stand falls on the first step.
    fn fill_box(&mut self) {
        let Some([low, high]) = self.site.corners() else {
            return;
        };
        let first = tile(low.cell);
        let last = tile(high.cell);
        if self.ids.contains_key(&first) {
            return;
        }
        for z in first[1]..=last[1] {
            for x in first[0]..=last[0] {
                self.ensure([x, z], 0);
            }
        }
        if self.site.is_fine() {
            self.split_all();
        }
        let inside = |t: &Patch, i: usize| {
            let p = t.point(i);
            let ([x, _, z], [u, _, v]) = (p.relative_to(low), high.relative_to(p));
            [x, z, u, v].iter().all(|&d| d > 0.)
        };
        for t in self.patches.iter_mut().chain(&mut self.leaves) {
            for c in 0..SIDE * SIDE {
                // What the box leaves over of its outer tiles has no faces.
                if t.covered.contains(c) || !inside(t, c) {
                    continue;
                }
                if t.data[c].layer.loose_depth() > 0. {
                    t.disturb(c);
                } else if t.data[c].env.snow_swe > 0. {
                    t.disturb_snow(c);
                }
            }
            t.forcing_site = true;
            t.seeping = true;
            t.front = TILE;
            t.awake = 3.;
        }
    }
    /// Canonical tile order keeps the plan independent of client order and
    /// moving within the same tile does not invalidate it.
    fn replace(keys: &mut Vec<Key>, locations: &[Location]) -> bool {
        if keys
            .iter()
            .copied()
            .eq(locations.iter().map(|p| tile(p.cell)))
        {
            return false;
        }
        let mut next: Vec<_> = locations.iter().map(|p| tile(p.cell)).collect();
        next.sort_unstable();
        next.dedup();
        if next == *keys {
            return false;
        }
        *keys = next;
        true
    }
    pub fn set_observers(&mut self, locations: &[Location]) {
        self.replan |= Self::replace(&mut self.observers, locations);
    }
    pub fn set_focus(&mut self, focus: Option<Location>) {
        let key = focus.map(|p| tile(p.cell));
        let y = focus.map_or(0., height);
        self.replan |=
            self.focus != key || (self.resolution.focus_y != y && self.resolution.uses_height());
        self.focus = key;
        self.resolution.focus_y = y;
    }
    pub fn set_centres(&mut self, locations: &[Location]) {
        let points = locations.iter().map(|&p| (tile(p.cell), height(p)));
        if self
            .centres
            .iter()
            .copied()
            .zip(self.resolution.heights.iter().copied())
            .eq(points.clone())
        {
            return;
        }
        let mut next: Vec<_> = points.collect();
        next.sort_unstable_by(|a, b| a.0.cmp(&b.0).then_with(|| a.1.total_cmp(&b.1)));
        next.dedup();
        let (keys, heights): (Vec<_>, Vec<_>) = next.into_iter().unzip();
        self.replan |= self.centres != keys
            || (heights != self.resolution.heights && self.resolution.uses_height());
        self.centres = keys;
        self.resolution.heights = heights;
    }
    #[cfg(test)]
    pub fn activate(&mut self, centre: Location, observer: Location) {
        self.set_observers(&[observer]);
        self.activate_around(centre);
    }
    /// An outgoing wave is still felt at the truck if it reflects from
    /// a change of pitch. Give it a return journey across the supported
    /// water before narrowing that support, and at least one full swing.
    pub(crate) fn pass_wake(&mut self, gravity: f64) {
        let Some(at) = self.travelling else { return };
        let elapsed = self.now - at;
        if elapsed < 2. * self.water.turn_s {
            return;
        }
        if let Some(&k) = self.ids.get(&self.driver) {
            let t = &self.patches[k];
            // The surface need not have started level. A falling pile
            // sends a ring through the same water as a passing wheel.
            let depth = t.data.iter().map(|c| c.env.water.depth).sum::<f64>() / t.data.len() as f64;
            if depth > crate::dynamics::FILM
                && elapsed * (gravity * depth).sqrt() < 2. * REACH as f64 * TILE
            {
                return;
            }
        }
        self.travelling = None;
        self.replan = true;
    }
    pub fn activate_around(&mut self, centre: Location) {
        #[cfg(feature = "store")]
        if self.store.is_some() {
            let start = std::time::Instant::now();
            let previous = self.driver;
            self.finish_reads();
            self.activate_tiles(centre);
            if self.driver != previous {
                self.store.as_mut().expect("attached").ahead(
                    previous,
                    self.driver,
                    &self.ids,
                    self.resolution.extent(),
                );
            }
            self.store
                .as_mut()
                .expect("attached")
                .record_activation(start.elapsed());
            return;
        }
        self.activate_tiles(centre);
    }
    /// Have the ground worked out that comes into reach if the driver goes on like this for as
    /// many tiles as it remembers.
    fn look_ahead(&mut self, a: Key, y: f64) {
        self.trail.rotate_right(1);
        self.trail[0] = Some(a);
        // Whoever is put somewhere else comes from nowhere.
        if self.trail[1].is_some_and(|last| distance(last, a) > 3) {
            self.trail = [None; 5];
            self.trail[0] = Some(a);
        }
        let Some(from) = self.trail[4] else { return };
        if self.site.walls().is_some() {
            return;
        }
        let Some(place) = crate::workers::Ahead::place() else {
            return;
        };
        let there = [0, 1].map(|k| 2 * a[k] - from[k]);
        let mut keys: Vec<_> = self
            .resolution
            .window(there)
            .filter(|key| !self.ids.contains_key(key) && self.site.is_new(*key))
            .collect();
        if keys.is_empty() {
            return;
        }
        let site = self.site.clone();
        let reach = self.resolution.clone();
        place.work(move || {
            // A limited reach up or down asks for the height of every tile. No tick does that here.
            keys.retain(|&key| reach.level(&site, there, y, key).is_some());
            keys.sort_unstable_by_key(|&key| (distance(key, a), key));
            for key in keys.into_iter().filter(|&key| site.is_new(key)) {
                site.tile(key);
            }
        });
    }
    fn activate_tiles(&mut self, centre: Location) {
        let a = tile(centre.cell);
        let moved = self.driver != a;
        let y = height(centre);
        self.replan |= self.resolution.driver_y != y && self.resolution.uses_height();
        self.resolution.driver_y = y;
        if moved {
            self.travelling = Some(self.now);
        }
        if !moved
            && !self.replan
            && (self.travelling.is_some() || !self.patches.iter().any(|t| t.new_rim))
        {
            #[cfg(feature = "store")]
            self.drain_deferred();
            return;
        }
        self.driver = a;
        if moved {
            self.look_ahead(a, y);
        }
        self.replan = false;
        while let Some(k) = self.climate.due() {
            let i = self.ensure(k, 0);
            self.patches[i].restart_pack(true);
            self.patches[i].thermal = true;
        }
        if self.site.walls().is_some() {
            self.fill_box();
            self.fit_box();
            return;
        }
        let mut plan = Plan::new(self.patches.len());
        let ids = &self.ids;
        let mut set = |k: Key, level: usize| {
            let entry = plan.entry(ids, k).get_or_insert((level, true));
            entry.0 = level.min(entry.0);
        };
        for &(k, level) in self.site.awake() {
            set(k, level);
        }
        if let Some(inlet) = self.site.inlet().filter(|_| self.tide) {
            // Its support remains integrated on a fixed stencil even if both foci
            // are elsewhere.
            let [first, last] = inlet.rows;
            for z in first - 2..=last + 2 {
                for x in inlet.column - 2..=inlet.column + 2 {
                    set([x, z], usize::from(inlet.beyond([x, z]) > 1));
                }
            }
        }
        for t in &mut self.patches {
            t.new_rim = false;
            if t.awake <= 0. && !t.soil_active && !t.snow_active && !t.hosts {
                t.forcing_site = false;
                t.wake = None;
            }
        }
        let sources = self
            .patches
            .iter()
            .filter(|t| t.forcing_site && t.key != a)
            .map(|t| t.key);
        // Record an irregular footprint only for custom tables. A camera
        // never counts towards wave travel or the choice of physical pitch.
        let policy = &self.resolution;
        let custom = policy.table != crate::Resolution::default() || !policy.zones.is_empty();
        self.footprint.clear();
        {
            let mut demand = |key, level| {
                set(key, level);
                if custom {
                    self.footprint.insert(key, ());
                }
            };
            policy.pins(&self.site, &mut demand);
            for (c, y) in std::iter::once((a, y))
                .chain(self.focus.map(|c| (c, policy.focus_y)))
                .chain(
                    self.centres
                        .iter()
                        .copied()
                        .zip(policy.heights.iter().copied()),
                )
            {
                // On the default table a smooth water wake can widen
                // after its return journey. Explicit rows still win.
                let receding = !custom
                    && c == a
                    && self.travelling.is_none()
                    && !self.restless
                    && !self.site.is_fine();
                policy.around(&self.site, c, y, &mut |key, requested| {
                    let r = distance(key, c);
                    let level = if receding
                        && r > 1
                        && let Some(&i) = ids.get(&key)
                        && let t = &self.patches[i]
                        && t.can_widen()
                        && t.altered
                        && t.active
                        && t.data
                            .iter()
                            .all(|c| c.env.water.depth > crate::dynamics::FILM)
                    {
                        water::pitch(r, TILE, t.level, if t.pace.smooth { 3 } else { 2 })
                    } else {
                        requested
                    };
                    demand(key, level);
                });
            }
        }
        for c in sources {
            policy.around(&self.site, c, 0., &mut set);
        }
        // A table can shrink to one tile or end below a flying centre.
        // Keep a pickup's contact stencil independent of that choice.
        if self.pickup && custom {
            for z in -2..=2 {
                for x in -2..=2 {
                    set(add(a, x, z), 0);
                }
            }
        }
        for &c in self.held.iter().chain(&self.dug).chain(&self.guests) {
            for z in -1..=1 {
                for x in -1..=1 {
                    set(add(c, x, z), 0);
                }
            }
        }
        for t in &self.patches {
            let solid = t.soil_active || t.snow_active || t.hosts;
            if t.awake <= 0. && !solid && !t.draining {
                // The donor may sleep before an incoming pulse has
                // crossed its guard. Keep the receiver itself until the
                // wave clock reaches the next face or the pulse dies.
                // Requesting neighbours here would outrun the front.
                if t.active
                    && t.altered
                    && t.wet
                    && t.front > 0.
                    && t.front < TILE
                    && !t.water_rests()
                {
                    set(t.key, t.level);
                }
                continue;
            }
            if let Some(travel) = t.wake {
                let age = (travel * 2. / TILE).floor() as i128;
                let radius = 5 - age;
                if radius >= 0 {
                    for z in -radius..=radius {
                        for x in -radius..=radius {
                            let r = x.abs().max(z.abs()) + age;
                            set(
                                add(t.key, x, z),
                                if r <= 1 {
                                    0
                                } else if r <= 3 {
                                    1
                                } else {
                                    2
                                },
                            );
                        }
                    }
                }
            }
            let fine = solid || t.film.any();
            // Waves get the cells that their shape needs, wherever anybody looks.
            let waves = if t.pace.smooth && !self.restless {
                3
            } else {
                2
            };
            let l = if fine { 0 } else { waves };
            set(t.key, l);
            // Resolve the receiving face before material reaches it. Reserving
            // neighbours neither creates mass nor releases their static cover.
            // A stationary wheel can keep releasing the very same
            // handful of grains. Reserve two faces ahead of their
            // actual edge, including the transverse face at a corner.
            let local = self.travelling.is_none()
                && !self.restless
                && t.pool.is_some()
                && t.level == 0
                && t.soil_active
                && !t.hosts
                && !t.snow_active
                && !t.film.any();
            for x in -1..=1 {
                for z in -1..=1 {
                    if x == 0 && z == 0 {
                        continue;
                    }
                    // Water that nobody is close to runs on in wider cells. Loose
                    // ground and melt keep their face at every distance.
                    let close =
                        t.far == 1. || t.soil_active || t.snow_active || t.draining || t.film.any();
                    let receiver = fine && close && (!local || t.reaches(x, z));
                    if receiver || x == 0 || z == 0 {
                        set(add(t.key, x, z), if receiver { 0 } else { waves });
                    }
                }
            }
        }
        // Wait until all the mechanical faces, bodies, edits and receiving
        // neighbours have a place. Only a pack wanted by heat alone can
        // leave the graph, and only until the first possible discharge.
        for (t, want) in self.patches.iter().zip(&mut plan.known) {
            if t.thermal {
                #[cfg(feature = "store")]
                let complete = self
                    .store
                    .as_ref()
                    .is_none_or(|s| s.physical_complete(t.key));
                #[cfg(not(feature = "store"))]
                let complete = true;
                if want.is_none()
                    && complete
                    && !self.restless
                    && self.weather.is_none()
                    && self.climate.hold(t)
                {
                    continue;
                }
                let (l, _) = want.get_or_insert((2, true));
                *l = (*l).min(2);
            }
            if let Some((l, _)) = want.as_mut().filter(|_| t.conducting) {
                *l = (*l).min(2);
            }
        }
        // At a moving site the observer samples the physical solution through
        // its fine residuals. Never change the flux graph or replace its chosen
        // pitch as a side effect of panning. Contact, edits and parcel arrivals
        // promote a prefetched tile to physical support before any solver pass.
        for &b in self.observers.iter().filter(|&&b| b != a) {
            for z in -REACH..=REACH {
                for x in -REACH..=REACH {
                    // Cache canonical fine columns. An inactive tile has neither a
                    // solver pitch nor a history of restriction chosen by the camera.
                    let key = add(b, x, z);
                    // Retained snow already has a full-resolution sheet in
                    // memory. A camera must not reset or round its clock.
                    if !self.climate.held(key) {
                        plan.entry(ids, key).get_or_insert((0, false));
                    }
                }
            }
        }
        // Discard clean stand-ins that have left the window. A dirty
        // one must keep its changes until the reader restores its detail.
        #[cfg(feature = "store")]
        if let Some(store) = &mut self.store {
            store.retain_reads(|k, read| {
                let Some(&i) = self.ids.get(k) else {
                    // Detached print-only read waiting to merge saved texels at `due`.
                    return !read.is_physical() && self.imprints.dirty(*k);
                };
                let t = &mut self.patches[i];
                if !read.is_physical() {
                    // A print-only read already has exact generated terrain.
                    // Never let an unaltered tile pin or alter physics activation;
                    // only pin a tile that would retire with physical edits so it
                    // does not overwrite its saved scuff before the scuff arrives.
                    let stops_water = t.wet
                        && t.rests()
                        && t.data
                            .iter()
                            .any(|c| c.env.water.vx != 0. || c.env.water.vz != 0.);
                    if t.altered || read.dirty(t) || stops_water {
                        let wanted = plan.known[i].get_or_insert((t.level, t.active));
                        wanted.1 |= t.active;
                        return true;
                    }
                    return plan.known[i].is_some_and(|(_, active)| active || !t.active)
                        || self.imprints.dirty(*k);
                }
                // Until the old relief arrives, the current leaf carries
                // changes relative to the preview. Do not flatten it.
                if t.covered.any() {
                    plan.known[i] = Some((0, true));
                    return true;
                }
                if !read.dirty(t)
                    && !self.imprints.dirty(*k)
                    && plan.known[i].is_none_or(|(_, active)| t.active && !active)
                {
                    t.altered = false;
                    return false;
                }
                let wanted = plan.known[i].get_or_insert((t.level, t.active));
                wanted.1 |= t.active;
                true
            });
        }
        // A project may request a wider fine-water reach. Contact, a
        // steep front or a site can already have asked for finer cells.
        if let Some(reach) = self.water_reach {
            for (t, want) in self.patches.iter().zip(&mut plan.known) {
                if let Some((level, true)) = want
                    && t.wet
                {
                    *level = (*level).min(water::pitch(self.away(t.key), reach, t.level, 3));
                }
            }
        }
        // Finer cells need the full resolution under them.
        self.retire_leaves(|tile| plan.known[tile] == Some((0, true)));
        // Only the hot working set participates in the next pressure, flow
        // and vehicle passes. Remap ids after swaps before attaching face arrays.
        if self.store.is_some() {
            let old = self.retired.get_mut().expect("retired tiles");
            if old.len() >= MAX_CHANGES {
                old.clear();
                self.reset_before = self.serial;
            }
        }
        // The loop already visits every retained patch. Keep just the
        // altered slots so saving need not walk the whole hot window again.
        #[cfg(feature = "store")]
        let mut candidates = self
            .store
            .as_mut()
            .map(|s| std::mem::take(&mut s.candidates));
        let mut retired = Vec::new();
        let mut i = 0;
        while i < self.patches.len() {
            let key = self.patches[i].key;
            // Leave the physical graph through exactly one path. Even when the
            // observer retains a tile, retire the solver state and restore just
            // its physical columns below. This expires front travel, contact
            // masks and hull occupancy in the same way as an actual eviction.
            if plan.known[i].is_some_and(|(_, active)| active || !self.patches[i].active) {
                #[cfg(feature = "store")]
                if let Some(slots) = &mut candidates
                    && self.patches[i].altered
                {
                    slots.push(i);
                }
                i += 1;
                continue;
            }
            let mut t = self.patches.swap_remove(i);
            // One that somebody still looks at comes back from what is stored of it.
            if let Some(want) = plan.known.swap_remove(i) {
                plan.new.insert(key, Some(want));
            }
            if t.active
                && t.altered
                && t.pool.is_some()
                && (t.pace.trail.free || !t.runs)
                && let Some(drift) = water::Drift::of(&t, self.now)
            {
                self.drifts.insert(key, drift);
            }
            // A cancelled preview must never retire over the exact sheet,
            // even if a wave in its coarse cells is coming to rest.
            if (t.altered || !self.stored(key)) && t.rests() && t.stop() {
                t.touch(self.serial);
            }
            self.ids.remove(&key);
            if i < self.patches.len() {
                self.ids.insert(self.patches[i].key, i);
            }
            self.geometry += 1;
            if tells_all() {
                self.retired
                    .get_mut()
                    .expect("no holder of the lock panicked")
                    .insert(key, self.serial);
            }
            if t.altered {
                retired.push((t, None));
            }
        }
        let site = &self.site;
        // Ground is rounded here, for the observer as well. Someone may already
        // have drawn this moment, so what changes belongs to the next one.
        let (next, now, soil) = (self.serial + 1, self.now, self.soil);
        #[cfg(test)]
        if self.store.is_none() {
            self.given.extend(retired.iter_mut().map(|(t, _)| {
                // Waves go on in the finer cells, see `ground::refill`.
                t.adapt(0);
                (t.key, (0..SIDE * SIDE).map(|i| t.fine(i)).collect())
            }));
        }
        let exact = self.exact_retirement;
        #[cfg(feature = "store")]
        let saving = (self.store.is_some() && !retired.is_empty()).then(std::time::Instant::now);
        let climate = &self.climate;
        crate::workers::each(&mut retired, 2, |_, (t, archive)| {
            // The heat ledger refers to these precise subcell masses and
            // volumes until the first spill. Rounding could move it earlier.
            let held = climate.held(t.key);
            if held && !exact {
                // It melts on from here, so whoever knows it as it was has to look again.
                t.stamp = next;
            }
            *archive = if exact || held {
                Some(Archive::exact(t))
            } else {
                Archive::encode_with(t, site, next, now, &soil)
            }
        });
        let mut sleeping = Vec::with_capacity(retired.len());
        for (t, a) in retired {
            if let Some(keys) = &mut self.unsent_tiles {
                keys.insert(t.key);
            }
            let last = self
                .retired
                .get_mut()
                .expect("no holder of the lock panicked")
                .entry(t.key)
                .or_default();
            // The distant footprint switches from live to stored detail.
            let stamp = if self.store.is_some() {
                self.serial
            } else {
                t.stamp
            };
            *last = stamp.max(*last);
            if let Some(a) = a {
                if t.active && a.has_snow && !self.climate.held(t.key) {
                    self.climate.retire(&t);
                }
                sleeping.push((t.key, a));
            } else if let (Some(w), Some(s)) = (&mut self.weather, &t.sky) {
                w.lost += s.gave;
            }
        }
        #[cfg(feature = "store")]
        if let (Some(start), Some(store)) = (saving, &mut self.store) {
            store.record_retirement(start.elapsed());
        }
        #[cfg(feature = "store")]
        {
            self.save_tiles(sleeping, moved, candidates.iter().flatten().copied());
            if let (Some(store), Some(mut slots)) = (&mut self.store, candidates) {
                slots.clear();
                store.candidates = slots;
            }
        }
        #[cfg(not(feature = "store"))]
        self.sleep_tiles(sleeping, moved);
        let Plan { known, new } = plan;
        let known: Vec<_> = known
            .into_iter()
            .map(|w| w.expect("the others have just left"))
            .collect();
        for (t, &(l, active)) in self.patches.iter_mut().zip(&known) {
            let was = t.active;
            if t.active != active {
                if active {
                    self.climate.resume(t.key).apply(t);
                    if let Some(w) = &self.weather {
                        w.join(t);
                        #[cfg(feature = "store")]
                        if let Some(store) = &mut self.store {
                            store.joined_weather(t.key);
                        }
                    }
                }
                t.active = active;
                t.pace = Default::default();
                self.geometry += 1;
            }
            if t.level != l || t.active != was {
                t.comes(self.serial);
            }
            if t.level != l {
                self.geometry += 1;
                self.refreshed += (SIDE >> l).pow(2);
            }
        }
        struct FreshTile {
            key: Key,
            level: usize,
            active: bool,
            cold: Option<Arc<Archive>>,
            preview: Option<store::PreviewPage>,
            initial: Option<Arc<Archive>>,
            age: climate::Interval,
            patch: Option<Patch>,
        }
        let mut items = Vec::new();
        for (key, want) in new {
            let Some((level, active)) = want else {
                continue;
            };
            let age = if active {
                self.climate.resume(key)
            } else {
                climate::Interval::default()
            };
            let (cold, preview) = self.wake_tile_plan(key);
            items.push(FreshTile {
                key,
                level,
                active,
                cold,
                preview,
                initial: None,
                age,
                patch: None,
            });
        }
        let serial = self.serial;
        crate::workers::each(&mut self.patches, 16, |i, t| {
            if t.level != known[i].0 {
                t.adapt(known[i].0);
                if t.altered && t.wet {
                    t.shows.mark(serial, CellMask::ALL);
                }
            }
        });
        let site = &self.site;
        let weather = self.weather.as_ref();
        crate::workers::each(&mut items, 2, |_, item| {
            let (cold, base) = if let Some(page) = item.preview.as_ref() {
                let (archive, base) = store::preview_page(page, site, item.key);
                item.initial = Some(archive.clone());
                (Some(archive), Some(base))
            } else {
                (item.cold.take(), None)
            };
            item.patch = Some(Patch::load_with_base(
                item.key,
                site,
                item.level,
                (cold, base),
                item.age,
                weather,
                item.active,
            ));
        });
        for item in items {
            if let Some(initial) = item.initial {
                self.finish_preview_wake(item.key, initial);
            }
            let (key, active) = (item.key, item.active);
            let mut t = item.patch.expect("every fresh tile was loaded");
            if let Some(reach) = self.water_reach
                && active
                && t.wet
            {
                let level = water::pitch(self.away(key), reach, t.level, t.level);
                if level < t.level {
                    t.adapt(level);
                }
            }
            t.active = active;
            if t.altered && t.wet && t.level > 0 {
                t.shows.mark(serial, CellMask::ALL);
            }
            self.mark_wake(&mut t);
            t.comes(serial);
            self.refreshed += t.data.len();
            self.geometry += 1;
            self.ids.insert(key, self.patches.len());
            self.patches.push(t);
        }
        for t in &mut self.patches {
            let away = std::iter::once(a)
                .chain(self.focus)
                .chain(self.centres.iter().copied())
                .map(|c| distance(t.key, c))
                .min()
                .unwrap_or(0);
            let driven = if custom {
                self.footprint.contains_key(&t.key)
            } else {
                away <= REACH
            };
            let far = crate::dynamics::faded(away as f64 * TILE);
            // Ripples that its leaves passed over from afar count once somebody comes closer.
            if far.log2().floor() < t.far.log2().floor() {
                t.news = CellMask::ALL;
            }
            t.far = far;
            let near = driven || self.observers.iter().any(|&b| distance(t.key, b) <= 9);
            // Travel of an incident wave is a physical time integral. A camera
            // crossing cannot restart it while a guard is approaching release.
            t.near = near;
            if t.active
                && !self.drifts.is_empty()
                && let Some(drift) = self.drifts.remove(&t.key)
            {
                drift.resume(t, self.now, self.serial);
            }
            if t.forcing_site || driven {
                t.front = TILE;
            }
        }
        #[cfg(feature = "store")]
        {
            self.retry_returns();
            self.finish_opening();
        }
    }
}

/// Lower left of the four cell centres around a point. Once in the cell,
/// the shift can only cross one boundary. Keep the rounding of Location.
pub(crate) fn lower(mut p: Location) -> Location {
    let original = p;
    for k in 0..2 {
        let d = p.local[2 * k] - 0.5 * CELL;
        if !(-0.5 * CELL..0.5 * CELL).contains(&d) {
            // Locations supplied by a host can be outside the usual range.
            return original.translated([-0.5 * CELL, 0., -0.5 * CELL]);
        }
        p.cell[k] -= i128::from(d < 0.);
        p.local[2 * k] = if d < 0. {
            (d + CELL).min(CELL.next_down())
        } else {
            d
        };
    }
    p
}

/// Tile keys of the four bilinear cells surrounding `p`.
pub(crate) fn sample_tiles(p: Location) -> [Key; 4] {
    let a = lower(p);
    std::array::from_fn(|i| tile(add(a.cell, (i & 1) as i128, (i >> 1) as i128)))
}

/// Complete revision key for [`Atlas::height`] at one world point.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct HeightState {
    weather_clock: Option<u64>,
    corners: [CornerState; 4],
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CornerState {
    Live {
        born: u64,
        active: bool,
        level: u8,
        stamp: u64,
        edits: u64,
    },
    Retired {
        dormant_ptr: usize,
        dormant_stamp: u64,
        dormant_tracks: u64,
    },
}

/// Bilinear reconstruction at the same body-anchored cell centres used by
/// contacts, particles and probes. No render camera enters the interpolation.
impl Atlas {
    /// Contact geometry uses exactly the same four bed samples and operation
    /// order as sample(). An interior fine stencil needs only one patch lookup.
    pub fn height(&self, p: Location) -> f64 {
        self.bilinear(p, |c| c.env.water.bed)
    }
    /// Cache token covering every cell in the inclusive rectangle `[lo, hi]`, or `None` when
    /// it spans more than two tiles on an axis or any touched tile has active drift or sleeping
    /// snow/climate intervals.
    pub(crate) fn height_state(&self, lo: Key, hi: Key) -> Option<HeightState> {
        let (tlo, thi) = (tile(lo), tile(hi));
        if !(0..=1).contains(&(thi[0] - tlo[0])) || !(0..=1).contains(&(thi[1] - tlo[1])) {
            return None;
        }
        let weather_clock = self.weather.as_ref().map(Weathering::clock_bits);
        let state_of = |key: Key| -> Option<CornerState> {
            if self.drifts.get(&key).is_some() || self.climate.sleeping(key) {
                return None;
            }
            Some(if let Some(&t) = self.ids.get(&key) {
                let patch = &self.patches[t];
                CornerState::Live {
                    born: patch.born,
                    active: patch.active,
                    level: patch.level as u8,
                    stamp: patch.stamp,
                    edits: patch.edits,
                }
            } else if let Some(archive) = self.dormant.get(&key) {
                CornerState::Retired {
                    dormant_ptr: Arc::as_ptr(archive) as usize,
                    dormant_stamp: archive.stamp,
                    dormant_tracks: archive.track_edits,
                }
            } else {
                CornerState::Retired {
                    dormant_ptr: 0,
                    dormant_stamp: 0,
                    dormant_tracks: 0,
                }
            })
        };
        let c00 = state_of([tlo[0], tlo[1]])?;
        let c10 = if thi[0] == tlo[0] {
            c00
        } else {
            state_of([thi[0], tlo[1]])?
        };
        let c01 = if thi[1] == tlo[1] {
            c00
        } else {
            state_of([tlo[0], thi[1]])?
        };
        let c11 = if thi == tlo {
            c00
        } else if thi[0] == tlo[0] {
            c01
        } else if thi[1] == tlo[1] {
            c10
        } else {
            state_of([thi[0], thi[1]])?
        };
        Some(HeightState {
            weather_clock,
            corners: [c00, c10, c01, c11],
        })
    }
    pub fn rut(&self, p: Location) -> f64 {
        self.bilinear(p, |c| c.layer.rut)
    }
    pub(crate) fn bilinear(&self, p: Location, channel: impl Fn(&GroundCell) -> f64) -> f64 {
        self.bilinear_in(self.weather.as_ref(), p, channel)
    }
    /// The same under other weather, where nobody works on the ground.
    pub(crate) fn bilinear_in(
        &self,
        weather: Option<&Weathering>,
        p: Location,
        channel: impl Fn(&GroundCell) -> f64,
    ) -> f64 {
        self.mix(weather, p, None, |c, _| channel(c))
    }
    /// The same, and it tells `channel` whether a cell lies in the map or was made up for this.
    /// Only `loaded` may pass a load. Within one look the weather and
    /// channel must stay fixed, since the cache keys only on cell and load.
    pub(crate) fn mix(
        &self,
        weather: Option<&Weathering>,
        p: Location,
        load: Option<[f64; 2]>,
        channel: impl Fn(&GroundCell, bool) -> f64,
    ) -> f64 {
        let a = lower(p);
        let x = a.local[0] / CELL;
        let z = a.local[2] / CELL;
        let h = |i: usize| {
            let c = add(a.cell, (i & 1) as i128, (i >> 1) as i128);
            match self.index(c).map(|(t, i)| (&self.patches[t], i)) {
                Some((t, i)) if t.active && t.level == 0 => channel(&t.data[i], true),
                _ => channel(&self.full_in(weather, c), false),
            }
        };
        let gather = || match self.road_index(tile(a.cell)).map(|i| &self.patches[i]) {
            Some(t)
                if t.level == 0
                    && (t.active || weather.is_none())
                    && (a.cell[0] & 15) < 15
                    && (a.cell[1] & 15) < 15 =>
            {
                let i = local(a.cell);
                [0, 1, SIDE, SIDE + 1].map(|j| channel(&t.data[i + j], true))
            }
            _ => std::array::from_fn(h),
        };
        let values = match load {
            Some(load) => crate::sunk::quad(a.cell, load, gather),
            None => gather(),
        };
        let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
        values.into_iter().zip(weights).map(|(h, w)| h * w).sum()
    }
    /// The bilinear reconstruction has two one-sided derivatives at a cell
    /// centre. Use their mean there, including across physical tile boundaries.
    fn center(&self, p: Location) -> TerrainSample {
        let c = p.cell;
        let q = local(c);
        let patch = self
            .ids
            .get(&tile(c))
            .map(|&i| &self.patches[i])
            .filter(|t| t.active || self.weather.is_none());
        let mut s = match patch {
            Some(t) if t.active => t.fine(q).surface(),
            _ => self.full(c).surface(),
        };
        s.phase = p.phase();
        let heads = |a: &GroundCell| {
            [
                a.env.water.bed,
                a.env.head(),
                -a.layer.travel[0],
                a.layer.height() - a.layer.travel[1],
                -a.layer.travel[2],
            ]
        };
        let neighbor = |dx: i128, dz: i128| {
            if let Some(t) = patch {
                let x = (c[0] & 15) + dx;
                let z = (c[1] & 15) + dz;
                if (0..16).contains(&x) && (0..16).contains(&z) {
                    return heads(&t.fine((z * 16 + x) as usize));
                }
            }
            heads(&self.full(add(c, dx, dz)))
        };
        let (w, e, n, b) = (
            neighbor(-1, 0),
            neighbor(1, 0),
            neighbor(0, -1),
            neighbor(0, 1),
        );
        s.normal = {
            let x = w[0] - e[0];
            let z = n[0] - b[0];
            let y = 2. * CELL;
            let inv = 1. / (x * x + y * y + z * z).sqrt();
            [x * inv, y * inv, z * inv]
        };
        let corner = |[bed, level, ..]: [f64; 5]| {
            let depth = (level - bed).max(0.);
            (Corner { bed, level, depth }, CELL)
        };
        let here = Corner {
            bed: s.height,
            level: s.height + s.water,
            depth: s.water,
        };
        let slope = |before, after| falls(&here, [before, after].map(corner));
        use oxel_systems::math::{cross, unit_or};
        let up = [0., 1., 0.];
        s.water_normal = if s.water > 0. {
            unit_or([slope(w, e), 1., slope(n, b)], up)
        } else {
            up
        };
        let dx = [2. * CELL + e[2] - w[2], e[3] - w[3], e[4] - w[4]];
        let dz = [b[2] - n[2], b[3] - n[3], 2. * CELL + b[4] - n[4]];
        s.label_normal = unit_or(cross(dz, dx), s.normal);
        s
    }
    fn face_normal(h: [f64; 4], [x, z]: [f64; 2], pitch: f64) -> [f64; 3] {
        let nx = ((1. - z) * (h[0] - h[1]) + z * (h[2] - h[3])) / pitch;
        let nz = ((1. - x) * (h[0] - h[2]) + x * (h[1] - h[3])) / pitch;
        let inv = 1. / (nx * nx + nz * nz + 1.).sqrt();
        [nx * inv, inv, nz * inv]
    }

    /// The chassis can slide on snow but does not use tyre grip,
    /// water flux, mineral fractions or the material coordinates.
    pub(crate) fn chassis(&self, p: Location) -> (f64, [f64; 3], f64) {
        if p.local[0] == CELL * 0.5 && p.local[2] == CELL * 0.5 {
            let s = self.center(p);
            return (s.height, s.normal, s.snow);
        }
        self.between_cells(p, |v, [x, z]| {
            let h = v.map(|s| s.env.water.bed);
            let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
            let mix = |a: [f64; 4]| a.into_iter().zip(weights).map(|(value, w)| value * w).sum();
            (
                mix(h),
                Self::face_normal(h, [x, z], CELL),
                mix(v.map(|s| s.env.snow_depth)),
            )
        })
    }

    /// On the active lattice, bilinear interpolation never exceeds
    /// the highest corner. Loose cover can only give way downwards.
    pub(crate) fn in_air(&self, p: Location, reach: f64) -> bool {
        if !(0. ..=TILE).contains(&reach) {
            return false;
        }
        let bottom = p.local[1] - reach;
        let [lo, hi] = [-reach, reach].map(|d| lower(p.translated([d, 0., d])).cell);
        for z in lo[1]..=hi[1] + 1 {
            for x in lo[0]..=hi[0] + 1 {
                #[cfg(feature = "work")]
                oxel_vehicle::work::AIR_CORNERS.add(1);
                let Some((t, i)) = self.index([x, z]) else {
                    return false;
                };
                let tile = &self.patches[t];
                if !tile.active || tile.level != 0 || tile.data[i].env.water.bed >= bottom {
                    return false;
                }
            }
        }
        true
    }

    pub fn sample(&self, p: Location) -> TerrainSample {
        if p.local[0] == CELL * 0.5 && p.local[2] == CELL * 0.5 {
            return self.center(p);
        }
        self.between_cells(p, |v, at| Self::blend(p, v, [0.; 4], at, CELL))
    }
    /// Surface and loaded height from the same four columns. Use the solver
    /// pitch where it is uniform. At a change of pitch the common lattice
    /// keeps the slope continuous across the join.
    pub(crate) fn coarse(
        &self,
        p: Location,
        mut loaded: impl FnMut(&GroundCell) -> [f64; 2],
    ) -> (TerrainSample, f64, f64) {
        // A known, unedited plane needs no interpolation. Never infer
        // this from a few equal samples. The generator must promise it,
        // and all four corners must still see the same tile history.
        if let Some(base) = self.site.repeated()
            && self.weather.is_none()
            && self.outside.is_none()
            && base.env.water.depth == 0.
        {
            let first = lower(p).cell;
            let id = tile(first);
            if id == tile(add(first, 1, 1))
                && !self.ids.contains_key(&id)
                && self.archived(id).is_none()
            {
                let mut cell = *base;
                if cell.env.snow_swe > 0. {
                    self.climate.interval(id).advance(&mut cell);
                }
                let [height, work] = loaded(&cell);
                return (cell.surface(), height, work);
            }
        }
        let mut read = |v: [&GroundCell; 4], [x, z]: [f64; 2], pitch: f64| {
            let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
            let mut height = 0.;
            let mut work = 0.;
            for (s, w) in v.into_iter().zip(weights) {
                let [h, j] = loaded(s);
                height += h * w;
                work += j * w;
            }
            (Self::blend(p, v, [0.; 4], [x, z], pitch), height, work)
        };
        if let Some((t, _)) = self.index(p.cell) {
            let t = &self.patches[t];
            let stride = 1_i128 << t.level;
            let pitch = t.spacing();
            let a = p.translated([-0.5 * pitch, 0., -0.5 * pitch]);
            let indices = [(0, 0), (stride, 0), (0, stride), (stride, stride)].map(|(x, z)| {
                let (k, i) = self.index(add(a.cell, x, z))?;
                let other = &self.patches[k];
                (other.active && other.level == t.level).then(|| &other.data[i])
            });
            if let [Some(a0), Some(a1), Some(a2), Some(a3)] = indices {
                let at = [0, 1]
                    .map(|k| ((a.cell[k] & (stride - 1)) as f64 * CELL + a.local[2 * k]) / pitch);
                return read([a0, a1, a2, a3], at, pitch);
            }
        }
        self.between_cells(p, |v, at| read(v, at, CELL))
    }
    /// The same surface as sample, without the normals, material or transport
    /// properties. Airborne matter needs only the two vertical distances.
    pub(crate) fn bed_and_water(&self, p: Location) -> (f64, f64) {
        if p.local[0] == CELL * 0.5 && p.local[2] == CELL * 0.5 {
            let s = self.center(p);
            return (s.height, s.water);
        }
        self.between_cells(p, |v, [x, z]| {
            let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
            let bed = v
                .iter()
                .zip(weights)
                .map(|(s, w)| s.env.water.bed * w)
                .sum();
            (
                bed,
                level_between(&Self::corners(v, [0.; 4]), weights, CELL).0,
            )
        })
    }
    fn between_cells<T>(
        &self,
        p: Location,
        blend: impl FnOnce([&GroundCell; 4], [f64; 2]) -> T,
    ) -> T {
        let a = lower(p);
        let x = a.local[0] / CELL;
        let z = a.local[2] / CELL;
        match self.road_index(tile(a.cell)).map(|i| &self.patches[i]) {
            Some(t)
                if t.active && t.level == 0 && (a.cell[0] & 15) < 15 && (a.cell[1] & 15) < 15 =>
            {
                let i = local(a.cell);
                blend([0, 1, SIDE, SIDE + 1].map(|j| &t.data[i + j]), [x, z])
            }
            _ => {
                let v = [
                    a.cell,
                    add(a.cell, 1, 0),
                    add(a.cell, 0, 1),
                    add(a.cell, 1, 1),
                ]
                .map(|c| self.full(c));
                blend(v.each_ref(), [x, z])
            }
        }
    }
    /// Whether the print of a shape lies at a place or right beside it. A picture
    /// shows the cells of 0.14 m there: the print has everything that is finer, and
    /// adds up to the shape only with the ground that it was measured from.
    pub fn shaped(&self, p: Location) -> bool {
        if self.imprints.is_empty() {
            return false;
        }
        let from = |v: f64| if v == 0. { -1 } else { 0 };
        (from(p.local[2])..=0)
            .any(|z| (from(p.local[0])..=0).any(|x| self.imprints.is_shaped(add(p.cell, x, z))))
    }
    /// The same with the finer cells, where there are any and a picture has them.
    pub fn look(&self, p: Location) -> TerrainSample {
        let finest = if self.shaped(p) {
            None
        } else {
            self.finest(p, |v, rise, at, pitch| Self::blend(p, v, rise, at, pitch))
        };
        let known = Look {
            originals: None,
            map: self,
            weather: self.weather.as_ref(),
        }
        .known(tile(p.cell), None);
        TerrainSample {
            weather: known.map_or(0., |k| k.at(local(p.cell))),
            ..finest.unwrap_or_else(|| self.sample(p))
        }
    }
    /// The height of [`Self::look`] with how deep the water is, both to the last bit. All the
    /// rest takes several times as long, and who looks along a line does not need it.
    pub fn surface(&self, p: Location) -> [f64; 2] {
        let level = |v: [&GroundCell; 4], rise, [x, z]: [f64; 2], pitch| {
            let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
            let mut height = 0.;
            for (s, w) in v.into_iter().zip(weights) {
                height += s.env.water.bed * w;
            }
            let (water, _) = level_between(&Self::corners(v, rise), weights, pitch);
            [height, water]
        };
        if !self.shaped(p)
            && let Some(found) = self.finest(p, level)
        {
            return found;
        }
        if p.local[0] == CELL * 0.5 && p.local[2] == CELL * 0.5 {
            let s = self.center(p);
            return [s.height, s.water];
        }
        self.between_cells(p, |v, at| level(v, [0.; 4], at, CELL))
    }
    /// What `blend` makes of four finer cells, by how much each was lifted, the place between
    /// them and their pitch. None where no cell around is finer.
    fn finest<T>(
        &self,
        p: Location,
        blend: impl FnOnce([&GroundCell; 4], [f64; 4], [f64; 2], f64) -> T,
    ) -> Option<T> {
        if self.leaves.is_empty() && self.reliefs.is_empty() {
            return None;
        }
        #[derive(Clone, Copy)]
        enum Shape {
            Leaf(usize),
            Record,
            Coarse,
        }
        let pitch = self.split.pitch();
        let a = p.translated([-pitch * 0.5, 0., -pitch * 0.5]);
        let k = self.split.at(a);
        let near = [k, add(k, 1, 0), add(k, 0, 1), add(k, 1, 1)];
        let shape = |leaf: Key| match self.leaf_ids.get(&leaf) {
            Some(&i) => Shape::Leaf(i),
            None if self.reliefs.contains_key(&leaf) => Shape::Record,
            None => Shape::Coarse,
        };
        let leaf = near.map(|k| k.map(|v| v >> 4));
        let mut shapes = [shape(leaf[0]); 4];
        if leaf[0] != leaf[3] {
            (1..4).for_each(|i| shapes[i] = shape(leaf[i]));
        }
        if shapes.iter().all(|s| matches!(s, Shape::Coarse)) {
            return None;
        }
        let mut v = [GroundCell::default(); 4];
        // Their shapes were put away.
        self.unfold_four(near, shapes.map(|s| matches!(s, Shape::Record)), &mut v);
        let mut rise = [0.; 4];
        for i in 0..4 {
            match shapes[i] {
                Shape::Leaf(l) => v[i] = self.leaf_cell(l, local(near[i])),
                Shape::Record => {}
                Shape::Coarse => {
                    // Just beside a leaf the coarse surface goes on where it is.
                    let mut c = self.full(self.split.cell(near[i]));
                    rise[i] = self.height(self.split.centre(near[i])) - c.env.water.bed;
                    c.layer.bed += rise[i];
                    c.env.water.bed += rise[i];
                    v[i] = c;
                }
            }
        }
        let [x, _, z] =
            a.relative_to(
                self.split
                    .centre(k)
                    .translated([-pitch * 0.5, 0., -pitch * 0.5]),
            );
        Some(blend(v.each_ref(), rise, [x / pitch, z / pitch], pitch))
    }
    /// `rise` is by how much the ground of a cell was lifted to go on beside a leaf. Its
    /// water stays where it is.
    fn corners(v: [&GroundCell; 4], rise: [f64; 4]) -> [Corner; 4] {
        std::array::from_fn(|k| {
            let s = v[k];
            let (depth, level) = (s.env.water.depth + s.env.displacement, s.env.head());
            Corner {
                bed: s.env.water.bed,
                level: level - rise[k],
                depth: if level - depth < level { depth } else { 0. },
            }
        })
    }
    fn blend(
        p: Location,
        v: [&GroundCell; 4],
        rise: [f64; 4],
        [x, z]: [f64; 2],
        pitch: f64,
    ) -> TerrainSample {
        #[cfg(test)]
        BLENDS.with(|n| n.set(n.get() + 1));
        let mut q = TerrainSample {
            phase: p.phase(),
            ..Default::default()
        };
        let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
        let mut mx = 0.;
        let mut mz = 0.;
        let mut liquid = 0.;
        for (s, w) in v.into_iter().zip(weights) {
            let l = &s.layer;
            let e = &s.env;
            q.height += e.water.bed * w;
            q.bedrock += l.bed * w;
            liquid += e.water.depth * w;
            mx += e.water.depth * w * e.water.vx;
            mz += e.water.depth * w * e.water.vz;
            q.snow += e.snow_depth * w;
            q.snow_swe += e.snow_swe * w;
            q.asphalt += s.asphalt * w;
            (0..4).for_each(|k| q.turf[k] += w * s.turf[k]);
            q.crowns += w * s.crowns;
            for (dst, property) in q.substrate.iter_mut().zip(s.substrate) {
                *dst += w * property;
            }
            q.compaction += l.compaction * w;
            q.firmness += l.firmness * w;
            q.rut += l.rut * w;
            q.passes += l.passes * w;
            q.overburden += l.depth() * w;
            q.moisture += l.moisture * w;
            for i in 0..4 {
                q.soil[i] += l.soil[i] * w;
                q.sediment[i] += e.water.cargo[i] * w;
            }
            for i in 0..3 {
                q.transport[i] += l.travel[i] * w;
            }
            for i in 0..2 {
                q.snow_transport[i] += s.snow_drift[i] * w;
            }
        }
        let sum = q.soil.iter().sum::<f64>();
        q.material = if sum > 1e-12 {
            q.soil.map(|n| n / sum)
        } else {
            [1., 0., 0., 0.]
        };
        q.snow_density = Self::snow_density(q.snow, q.snow_swe);
        q.liquid = liquid;
        if liquid > 0. {
            q.flow = [mx / liquid, mz / liquid];
            q.sediment = q.sediment.map(|a| a / liquid);
        }
        let normal = |h| Self::face_normal(h, [x, z], pitch);
        q.normal = normal(v.map(|s| s.env.water.bed));
        let corners = Self::corners(v, rise);
        let (water, tops) = level_between(&corners, weights, pitch);
        q.water = water;
        q.water_normal = normal(tops);
        use oxel_systems::math::{cross, unit_or};
        let labels = v.map(|c| {
            [
                -c.layer.travel[0],
                c.layer.height() - c.layer.travel[1],
                -c.layer.travel[2],
            ]
        });
        let mut dx: [f64; 3] = std::array::from_fn(|i| {
            (1. - z) * (labels[1][i] - labels[0][i]) + z * (labels[3][i] - labels[2][i])
        });
        let mut dz: [f64; 3] = std::array::from_fn(|i| {
            (1. - x) * (labels[2][i] - labels[0][i]) + x * (labels[3][i] - labels[1][i])
        });
        dx[0] += pitch;
        dz[2] += pitch;
        q.label_normal = unit_or(cross(dz, dx), q.normal);
        q
    }
    /// Effective snowpack bulk density (kg/m³), falling back to fresh powder density when dry.
    fn snow_density(snow: f64, snow_swe: f64) -> f64 {
        if snow > 0. {
            1000. * snow_swe / snow
        } else {
            150.
        }
    }
    /// Lightweight surface sample for vehicle contact queries, bit-exact to
    /// [`Self::sample`] for all fields of [`oxel_systems::ground::Surface`].
    pub(crate) fn surface_sample(&self, p: Location) -> oxel_systems::ground::Surface {
        if p.local[0] == CELL * 0.5 && p.local[2] == CELL * 0.5 {
            let s = self.center(p);
            return oxel_systems::ground::Surface {
                height: s.height,
                normal: s.normal,
                material: s.dominant() as u32,
                moisture: s.moisture,
                compaction: s.compaction,
                soil_depth: s.overburden,
                snow_depth: s.snow,
                snow_density: s.snow_density,
                water_depth: s.water,
                water_velocity: s.flow,
            };
        }
        self.between_cells(p, |v, [x, z]| {
            let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
            let (mut height, mut liquid, mut mx, mut mz) = (0., 0., 0., 0.);
            let (mut snow, mut snow_swe, mut asphalt) = (0., 0., 0.);
            let (mut compaction, mut overburden, mut moisture) = (0., 0., 0.);
            let mut soil = [0.; 4];
            for (s, w) in v.into_iter().zip(weights) {
                let (l, e) = (&s.layer, &s.env);
                height += e.water.bed * w;
                liquid += e.water.depth * w;
                mx += e.water.depth * w * e.water.vx;
                mz += e.water.depth * w * e.water.vz;
                snow += e.snow_depth * w;
                snow_swe += e.snow_swe * w;
                asphalt += s.asphalt * w;
                compaction += l.compaction * w;
                overburden += l.depth() * w;
                moisture += l.moisture * w;
                for i in 0..4 {
                    soil[i] += l.soil[i] * w;
                }
            }
            let sum = soil.iter().sum::<f64>();
            let material = if sum > 1e-12 {
                soil.map(|n| n / sum)
            } else {
                [1., 0., 0., 0.]
            };
            let dominant = TerrainSample {
                snow,
                asphalt,
                overburden,
                material,
                ..Default::default()
            }
            .dominant();
            let snow_density = Self::snow_density(snow, snow_swe);
            let flow = if liquid > 0. {
                [mx / liquid, mz / liquid]
            } else {
                [0.; 2]
            };
            let normal = Self::face_normal(v.map(|s| s.env.water.bed), [x, z], CELL);
            let water = level_between(&Self::corners(v, [0.; 4]), weights, CELL).0;
            oxel_systems::ground::Surface {
                height,
                normal,
                material: dominant as u32,
                moisture,
                compaction,
                soil_depth: overburden,
                snow_depth: snow,
                snow_density,
                water_depth: water,
                water_velocity: flow,
            }
        })
    }
    /// Lightweight soil sample for bearing-plate and strength queries, bit-exact
    /// to [`Self::sample`].
    pub(crate) fn soil_sample(&self, p: Location) -> Option<(oxel_soil::Layer, [f64; 2])> {
        if p.local[0] == CELL * 0.5 && p.local[2] == CELL * 0.5 {
            let s = self.center(p);
            if matches!(
                s.dominant(),
                crate::Material::Asphalt | crate::Material::Snow
            ) {
                return None;
            }
            return Some((
                oxel_soil::Layer {
                    bed: s.bedrock,
                    soil: s.soil,
                    moisture: s.moisture,
                    compaction: s.compaction,
                    firmness: s.firmness,
                    rut: s.rut,
                    passes: s.passes,
                    ..Default::default()
                },
                s.substrate,
            ));
        }
        self.between_cells(p, |v, [x, z]| {
            let weights = [(1. - x) * (1. - z), x * (1. - z), (1. - x) * z, x * z];
            let (mut snow, mut asphalt, mut overburden) = (0., 0., 0.);
            let (mut bedrock, mut moisture, mut compaction, mut firmness, mut rut, mut passes) =
                (0., 0., 0., 0., 0., 0.);
            let mut soil = [0.; 4];
            let mut substrate = [0.; 2];
            for (s, w) in v.into_iter().zip(weights) {
                let l = &s.layer;
                bedrock += l.bed * w;
                snow += s.env.snow_depth * w;
                asphalt += s.asphalt * w;
                for (dst, property) in substrate.iter_mut().zip(s.substrate) {
                    *dst += w * property;
                }
                compaction += l.compaction * w;
                firmness += l.firmness * w;
                rut += l.rut * w;
                passes += l.passes * w;
                overburden += l.depth() * w;
                moisture += l.moisture * w;
                for i in 0..4 {
                    soil[i] += l.soil[i] * w;
                }
            }
            let sum = soil.iter().sum::<f64>();
            let material = if sum > 1e-12 {
                soil.map(|n| n / sum)
            } else {
                [1., 0., 0., 0.]
            };
            let dominant = TerrainSample {
                snow,
                asphalt,
                overburden,
                material,
                ..Default::default()
            }
            .dominant();
            if matches!(dominant, crate::Material::Asphalt | crate::Material::Snow) {
                return None;
            }
            Some((
                oxel_soil::Layer {
                    bed: bedrock,
                    soil,
                    moisture,
                    compaction,
                    firmness,
                    rut,
                    passes,
                    ..Default::default()
                },
                substrate,
            ))
        })
    }
}

/// When something last changed, for pictures. Each level of a [`Pyramid`] holds the
/// latest of the four squares below, so that whoever looks for what is new finds it
/// without asking all the others.
#[derive(Clone, Default)]
pub(crate) struct StampIndex {
    pub(crate) reset_before: u64,
    pub(crate) stored: bool,
    /// Tiles left by the last trim. A single large revision stays together.
    kept: usize,
    last: u64,
    all: Pyramid,
    /// Without what only moved water.
    solid: Pyramid,
    land: weathering::Paint,
}
#[derive(Clone, Default)]
struct Pyramid {
    levels: [Places<u64>; 18],
    cells: Places<Shared<[u64; SIDE * SIDE]>>,
}
const MAX_CHANGES: usize = 1024;
impl StampIndex {
    /// A tile that changed long ago.
    #[cfg(test)]
    pub fn remember(&mut self, key: Key, serial: u64) {
        for side in [&mut self.all, &mut self.solid] {
            side.cells.at(key, || Shared::from([serial; SIDE * SIDE]));
            side.record(key, serial);
        }
    }
    /// Serial of the world that it describes.
    pub fn serial(&self) -> u64 {
        self.last
    }
    pub fn refresh(&mut self, map: &Atlas) {
        if self.last < map.reset_before {
            // Retirements were lost before any picture collected them.
            *self = Self {
                reset_before: map.reset_before,
                last: map.reset_before,
                ..Self::default()
            };
        }
        self.stored = map.store.is_some();
        let tiles = &self.all.levels[0];
        if self.stored && tiles.len() >= MAX_CHANGES.max(self.kept + MAX_CHANGES / 2) {
            // Keep the latest half-window, including every tile of the
            // boundary revision. Each observer can still ask for the exact
            // changes since its own last look at each level.
            let mut stamps: Vec<_> = tiles.values().copied().collect();
            let at = stamps.len() - MAX_CHANGES / 2;
            let first = *stamps.select_nth_unstable(at).1;
            self.reset_before = self.reset_before.max(first.saturating_sub(1));
            for side in [&mut self.all, &mut self.solid] {
                side.keep_after(self.reset_before);
            }
            self.kept = self.all.levels[0].len();
        }
        if let Some(w) = &map.weather {
            self.land = w.paint;
        }
        for (key, stamp) in map
            .retired
            .lock()
            .expect("no holder of the lock panicked")
            .drain()
        {
            for side in [&mut self.all, &mut self.solid] {
                side.cells.remove(&key);
                side.record(key, stamp);
            }
        }
        if self.last == map.serial {
            return;
        }
        for t in &map.patches {
            if t.shows.stamp <= self.last {
                continue;
            }
            self.all.note(t, t.shows, self.last);
            if t.solid.stamp > self.last {
                self.solid.note(t, t.solid, self.last);
            }
        }
        self.last = map.serial;
    }
    /// Whether no tile has ever changed so many metres around.
    pub fn untouched(&self, p: Location, r: f64) -> bool {
        !self.stored && !tells_all() && self.all.touched(p, r) == 0
    }
    /// Take from another one what concerns land without tiles.
    pub fn follow(&mut self, other: &Self) {
        (self.land, self.last) = (other.land, other.last);
    }
    /// All tiles from the first corner to the last that changed after a revision.
    pub fn changed(&self, first: Key, last: Key, since: u64, found: &mut Vec<Changed>) {
        found.clear();
        let top = (0..self.all.levels.len() - 1)
            .find(|k| (0..2).all(|a| (last[a] >> k) - (first[a] >> k) <= 1));
        let top = top.unwrap_or(self.all.levels.len() - 1);
        let mut put = |key, shows| {
            found.push(Changed {
                key,
                shows,
                solid: self.solid.levels[0].get(&key).copied().unwrap_or(0),
            })
        };
        self.all.search(
            top,
            [first, last],
            [first, last].map(|k| k.map(|v| v >> top)),
            since,
            &mut put,
        );
    }
    /// The cells of a tile that show something else since a revision, and those of them
    /// where that is more than water.
    pub fn cells(&self, key: Key, since: u64) -> [CellMask; 2] {
        [&self.all, &self.solid].map(|side| side.after(key, since))
    }
    /// When weather last painted blocks of land, see [`weathering::Paint`].
    pub fn paint(&self) -> (&weathering::Paint, u64) {
        (&self.land, self.last)
    }
}
/// A tile that has changed: when it last did, and when that was more than water.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Changed {
    pub key: Key,
    pub shows: u64,
    pub solid: u64,
}
impl Pyramid {
    fn keep_after(&mut self, since: u64) {
        let old = std::mem::take(self);
        for (key, &stamp) in old.levels[0].iter().filter(|(_, s)| **s > since) {
            self.record(key, stamp);
            if let Some(cells) = old.cells.get(&key) {
                self.cells.insert(key, cells.clone());
            }
        }
    }

    fn note(&mut self, t: &Patch, change: Revision, last: u64) {
        // Most changes name their exact fine support. A skipped frame
        // or a change without it falls back to the whole-patch revision.
        // A solver cell at any pitch names every fine cell under it.
        if let Some((prev, mask)) = change.source.filter(|(_, mask)| !mask.all()) {
            // A tile restored to its initial state needs no archive,
            // but its last revision is still part of the mesh history.
            let levels = &self.levels;
            let times: &mut [u64; SIDE * SIDE] = self.cells.at(t.key, || {
                let base = prev.max(levels[0].get(&t.key).copied().unwrap_or(0));
                Shared::from([base; SIDE * SIDE])
            });
            if prev > last {
                times.fill(prev);
            }
            for (q, mut bits) in mask.0.into_iter().enumerate() {
                while bits != 0 {
                    times[64 * q + bits.trailing_zeros() as usize] = change.stamp;
                    bits &= bits - 1;
                }
            }
        } else if self.cells.get(&t.key).is_some() {
            // The memory stays, because the next change may be a small one.
            self.cells.at(t.key, || unreachable!()).fill(change.stamp);
        }
        self.record(t.key, change.stamp);
    }
    fn record(&mut self, mut key: Key, revision: u64) {
        for layer in &mut self.levels {
            if layer.get(&key).is_some_and(|&last| last >= revision) {
                break;
            }
            layer.insert(key, revision);
            key = key.map(|s| s >> 1);
        }
    }
    /// Find the tiles between two corners that changed after `since`, in the squares of
    /// a level from the first to the last.
    fn search(
        &self,
        level: usize,
        within: [Key; 2],
        [lo, hi]: [Key; 2],
        since: u64,
        put: &mut impl FnMut(Key, u64),
    ) {
        let layer = &self.levels[level];
        for z in lo[1]..=hi[1] {
            for x in lo[0]..=hi[0] {
                let Some(&last) = layer.get(&[x, z]).filter(|&&last| last > since) else {
                    continue;
                };
                let Some(below) = level.checked_sub(1) else {
                    put([x, z], last);
                    continue;
                };
                let first = [0, 1].map(|a| ([x, z][a] << 1).max(within[0][a] >> below));
                let end = [0, 1].map(|a| (([x, z][a] << 1) + 1).min(within[1][a] >> below));
                self.search(below, within, [first, end], since, put);
            }
        }
    }
    fn after(&self, key: Key, since: u64) -> CellMask {
        let Some(times) = self.cells.get(&key) else {
            return if self.levels[0].get(&key).is_some_and(|&last| last > since) {
                CellMask::ALL
            } else {
                CellMask::default()
            };
        };
        let word = |q: usize| {
            (0..64).fold(0, |bits, i| {
                bits | u64::from(times[64 * q + i] > since) << i
            })
        };
        CellMask(std::array::from_fn(word))
    }
    fn touched(&self, p: Location, r: f64) -> u64 {
        let level = (((r / TILE) as usize).max(1).ilog2() as usize).min(self.levels.len() - 1);
        let layer = &self.levels[level];
        if layer.is_empty() {
            return 0;
        }
        let [lo, hi] =
            [-r - CELL, r + CELL].map(|d| tile(p.translated([d, 0., d]).cell).map(|i| i >> level));
        let mut max = 0;
        for x in lo[0]..=hi[0] {
            for z in lo[1]..=hi[1] {
                if let Some(&s) = layer.get(&[x, z]) {
                    max = max.max(s);
                }
            }
        }
        max
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn lower_centre_rounds_like_a_translation() {
        let half = CELL * 0.5;
        let values = [
            0.,
            f64::MIN_POSITIVE,
            half.next_down(),
            half,
            half.next_up(),
            CELL.next_down(),
            CELL,
            3.1,
            -0.15,
        ];
        for x in values {
            for z in values {
                let mut at = Location::at_cell(-(1 << 87), 1 << 91);
                at.local = [x, 11., z];
                let was = at.translated([-half, 0., -half]);
                assert_eq!(lower(at), was);
                assert_eq!(
                    lower(at).local.map(f64::to_bits),
                    was.local.map(f64::to_bits)
                );
            }
        }
    }

    use super::*;
    use crate::divide::Scenario;

    /// Hills under a reach that ends two metres above and below, and how often the thread of
    /// the tick and all threads asked for their ground.
    #[cfg(not(target_arch = "wasm32"))]
    fn hills_in_a_low_reach() -> (Atlas, impl Fn() -> [usize; 2]) {
        use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
        let asked = std::sync::Arc::new([0; 2].map(AtomicUsize::new));
        let count = asked.clone();
        let tick = std::thread::current().id();
        let site = Site::new(std::sync::Arc::new(move |[x, z]: [f64; 2]| {
            let own = std::thread::current().id() == tick;
            count[0].fetch_add(usize::from(own), Relaxed);
            count[1].fetch_add(1, Relaxed);
            crate::Column {
                height: 4. * (0.2 * x).sin() * (0.3 * z).cos(),
                ..Default::default()
            }
        }));
        let mut map = Atlas::new(site);
        let table = &mut map.resolution.table;
        for reach in [
            &mut table.fine,
            &mut table.half,
            &mut table.quarter,
            &mut table.eighth,
        ] {
            (reach.above, reach.below) = (2., 2.);
        }
        (map, move || [0, 1].map(|k| asked[k].load(Relaxed)))
    }

    /// The tick asked for 361 heights to find out what a scout could do.
    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn a_scout_asks_for_the_heights_ahead_itself() {
        if crate::workers::pool().is_none() {
            return;
        }
        let _turn = crate::workers::in_turn();
        let (mut map, asked) = hills_in_a_low_reach();
        let before = asked();
        for x in 0..5 {
            map.look_ahead([x, 0], 0.);
        }
        crate::workers::caught_up();
        let after = asked();
        assert_eq!(after[0] - before[0], 0, "heights that the tick asked for");
        assert!(after[1] > before[1]);
        // The same tiles are ready as if the tick had looked for them.
        let mut reached = std::collections::HashSet::new();
        map.resolution.around(&map.site, [8, 0], 0., &mut |key, _| {
            reached.insert(key);
        });
        let all = map.resolution.window([8, 0]).count();
        assert!((1..all).contains(&reached.len()), "{} tiles", reached.len());
        for key in map.resolution.window([8, 0]) {
            assert_eq!(map.site.is_new(key), !reached.contains(&key), "{key:?}");
        }
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn nobody_asks_for_heights_ahead_while_the_scout_has_no_room() {
        let _turn = crate::workers::in_turn();
        let (mut map, asked) = hills_in_a_low_reach();
        let places = [(); 2].map(|()| crate::workers::Ahead::place());
        if places.iter().any(Option::is_none) {
            return;
        }
        let before = asked();
        for x in 0..5 {
            map.look_ahead([x, 0], 0.);
        }
        crate::workers::caught_up();
        assert_eq!(asked(), before);
    }

    #[test]
    fn several_observers_and_centres_need_no_pickup() {
        let mut world = crate::Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let [a, b] = [-1200, 1200].map(|x| Location::at_cell(x, 300));
        world.set_observers(&[b, a, a]);
        let keys = [a, b].map(|at| tile(at.cell));
        assert_eq!(world.bed.map.observers, keys);
        let ids = keys.map(|key| world.bed.map.ids[&key]);
        world.set_observers(&[a, b]);
        assert_eq!(keys.map(|key| world.bed.map.ids[&key]), ids);
        for p in [a, b] {
            assert_eq!(world.active_pitch(p), None);
        }
        world.set_centres(&[b, a, b]);
        world.follow();
        world.step_empty(1. / 60., Location::ZERO);
        for p in [a, b, Location::ZERO] {
            assert_eq!(world.active_pitch(p), Some(CELL));
        }
        world.set_observers(&[a, b]);
        world.set_centres(&[]);
        for p in [a, b] {
            assert_eq!(world.active_pitch(p), None);
        }
        world.follow();
        assert!(keys.iter().all(|key| !world.bed.map.ids.contains_key(key)));
    }

    #[test]
    fn flight_reads_the_same_bed_and_water_even_at_seams() {
        let mut world = crate::Domain::new_empty(|[x, z]: [f64; 2]| crate::Column {
            height: (x + z).sin() * 0.1,
            water_level: Some(0.),
            ..Default::default()
        });
        world.step_empty(1. / 60., Location::ZERO);
        let map = &world.bed.map;
        for x in [-500, -64, -1, 0, 15, 16, 63, 115, 160] {
            for f in [0., 0.5, 0.93] {
                let p = Location::at_cell(x, -1).translated([f * CELL, 0., f * CELL]);
                let s = map.sample(p);
                assert_eq!(map.bed_and_water(p), (s.height, s.water));
            }
        }
    }

    /// The latest change that shows in the cells so many metres around the middle of a
    /// cell, and in those beside it.
    fn observe(map: &Atlas, p: Location, r: f64) -> u64 {
        let mut index = map.stamps.lock().unwrap();
        index.refresh(map);
        let h = ((r / CELL).ceil() as i128).max(1);
        let cells = (-h..=h).flat_map(|z| (-h..=h).map(move |x| add(p.cell, x, z)));
        let after = |since: u64| {
            cells.clone().any(|c| {
                let [all, solid] = index.cells(tile(c), since);
                assert!(all.contains(local(c)) || !solid.contains(local(c)));
                let [first, last] = [-1, 1].map(|d| tile(add(c, 16 * d, 16 * d)));
                let mut found = Vec::new();
                index.changed(first, last, since, &mut found);
                assert_eq!(
                    found.iter().any(|t| t.key == tile(c) && t.solid > since),
                    solid.any()
                );
                solid.contains(local(c))
            })
        };
        (0..=map.serial).find(|&since| !after(since)).unwrap()
    }

    #[test]
    fn revisiting_a_restored_virgin_cell_preserves_skipped_revision() {
        let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let point = Location::at_cell(-15, -62).translated([0.5 * CELL, 0., 0.5 * CELL]);
        let key = tile(point.cell);
        let slot = local(point.cell);
        let a = m.ensure(key, 0);
        let initial = m.patches[a].data[slot];
        m.serial += 1;
        m.patches[a].data[slot].env.snow_swe = 0.02;
        m.patches[a].touch(m.serial);
        assert_eq!(observe(&m, point, 0.), m.serial);
        // Undo the change while the previous mesh is still in use. With
        // no physical residual left an archive is intentionally omitted.
        m.serial += 1;
        m.patches[a].data[slot] = initial;
        m.patches[a].touch(m.serial);
        let restored = m.serial;
        let far = Location::at_cell(1 << 90, -(1 << 90));
        m.activate(far, far);
        assert!(!m.dormant.contains_key(&key));
        assert!(!m.ids.contains_key(&key));
        let b = m.ensure(key, 0);
        m.serial += 1;
        let mut mask = Film::default();
        mask.mark(255);
        m.patches[b].data[255].env.snow_swe = 0.031;
        m.patches[b].touch_cells(m.serial, mask);
        assert_eq!(
            observe(&m, point, 0.),
            restored,
            "skipped restoration was forgotten"
        );
    }

    #[test]
    fn sparse_source_revisions_cover_seams_mixed_updates_and_skipped_frames() {
        for s in [0, 1i128 << 91, -(1i128 << 97)] {
            let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
            let key = [s - 1, -s - 1];
            let t = m.ensure(key, 0);
            let p = |i: i128, j: i128| {
                Location::at_cell(16 * s + i, -16 * s + j).translated([CELL * 0.5, 0., CELL * 0.5])
            };
            let mut mark = Film::default();
            mark.mark(255);
            m.serial += 1;
            m.patches[t].touch_cells(m.serial, mark);
            for (x, z, r, hit) in [
                (-1, -1, 0., true),
                (-1, 0, 0., true),
                (0, -1, 0., true),
                (0, 0, 1., true),
                (1, 1, 1., false),
                (1, 1, 2., true),
                (-5, -5, 4., true),
                (4, 3, 4., false),
                (-12, -12, 0., false),
            ] {
                assert_eq!(
                    observe(&m, p(x, z), r * CELL),
                    if hit { m.serial } else { 0 }
                );
            }
            m.serial += 1;
            m.patches[t].touch_cells(m.serial, mark);
            let mut other = Film::default();
            other.mark(0);
            m.patches[t].touch_cells(m.serial, other);
            assert_eq!(observe(&m, p(-16, -16), 0.), m.serial);
            assert_eq!(observe(&m, p(-1, -1), 0.), m.serial);
            m.serial += 1;
            m.patches[t].touch(m.serial);
            m.patches[t].touch_cells(m.serial, mark);
            assert_eq!(observe(&m, p(-8, -8), 0.), m.serial);
            m.serial += 1;
            m.patches[t].touch_cells(m.serial, mark);
            m.serial += 1;
            m.patches[t].touch_cells(m.serial, other);
            assert_eq!(observe(&m, p(-1, -1), 0.), m.serial - 1);
            assert_eq!(observe(&m, p(-16, -16), 0.), m.serial);
        }
    }
    #[test]
    fn tyre_height_matches_render_bed_and_full_contact_bitwise() {
        let mut m = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        for k in [0, 1 << 87, -(1 << 95)] {
            for l in 0..4 {
                m.ensure([k + l as i128, k], l);
                for i in [-1, 0, 3, 15, 16] {
                    for j in [0, 1, 15] {
                        for f in [0., 0.05, 0.5, 0.99] {
                            let p = Location::at_cell(16 * (k + l as i128) + i, 16 * k + j)
                                .translated([f * CELL, 0., (1. - f) * CELL]);
                            let s = m.sample(p);
                            assert_eq!(m.height(p), s.height, "{p:?}");
                            assert_eq!(m.chassis(p), (s.height, s.normal, s.snow), "{p:?}");
                        }
                    }
                }
            }
        }
    }

    /// A tile gets finer cells while waves run through it that were elsewhere when it
    /// grew coarse. Neither those nor the wide cells may show in the water.
    #[test]
    fn finer_cells_begin_with_the_waves_of_the_wide_ones() {
        let wave = |i: usize, phase: f64| {
            let [x, z] = [i % 16, i / 16].map(|v| (v as f64 + 0.5) * CELL);
            0.05 * (0.9 * x + 0.4 * z + phase).sin()
        };
        for level in 1..=2 {
            let mut t = Patch::new([0, 0], &Site::divide(Scenario::Rollover, 42), 0);
            let still = |i: usize| -0.8 + 0.08 * ((3 * i) as f64).sin();
            for (i, c) in t.data.iter_mut().enumerate() {
                *c = GroundCell::default();
                c.layer.bed = still(i);
                c.sync();
                c.env.water.depth = wave(i, 0.) - still(i);
                c.env.water.vx = 3. * wave(i, 0.);
            }
            t.adapt(level);
            let (n, side) = (t.n(), 1 << level);
            for (j, c) in t.data.iter_mut().enumerate() {
                let under = (0..side * side)
                    .map(|k| (j / n * side + k / side) * SIDE + j % n * side + k % side);
                let mean = under.map(|i| wave(i, 2.)).sum::<f64>() / (side * side) as f64;
                c.env.water.depth = mean - c.env.water.bed;
                c.env.water.vx = 3. * mean;
            }
            let had: f64 = t.data.iter().map(|c| c.env.water.depth).sum::<f64>() * t.area();
            t.touch(5);
            t.adapt(0);
            let has: f64 = t.data.iter().map(|c| c.env.water.depth).sum::<f64>() * t.area();
            assert!((has - had).abs() < 1e-12, "{had} m³ of water became {has}");
            let mut off = [0_f64; 2];
            for (i, c) in t.data.iter().enumerate() {
                off[0] = off[0].max((c.env.head() - wave(i, 2.)).abs());
                off[1] = off[1].max((c.env.water.vx - 3. * wave(i, 2.)).abs());
            }
            println!("level {level}: {:.2} mm, {:.4} m/s", 1e3 * off[0], off[1]);
            // Of waves 50 mm high and 6.4 m long. The mean over a wide cell alone misses
            // 2 mm of them at level 2.
            assert!(
                off[0] < [1e-3, 4.5e-3][level - 1] && off[1] < [3e-3, 13.5e-3][level - 1],
                "from level {level} the water is {} m and {} m/s off",
                off[0],
                off[1]
            );
        }
    }

    #[test]
    fn a_new_pool_fills_the_retained_channel_below_the_floodplain() {
        for level in [2, 3] {
            let mut t = Patch::new([0, 0], &Site::divide(Scenario::Rollover, 42), 0);
            for (i, c) in t.data.iter_mut().enumerate() {
                *c = GroundCell::default();
                let x = i % 16;
                let z = i / 16;
                c.layer.bed = match (x, z) {
                    (0, 0..=1) => 0.,
                    (1, 0..=1) => 2.055,
                    _ => 0.595,
                };
                c.sync();
            }
            t.adapt(level);
            t.touch(5);
            let w = &mut t.data[0].env.water;
            w.depth = 0.482 / (1 << (2 * level)) as f64;
            w.vx = 0.76;
            w.vz = -0.32;
            w.cargo[8] = 0.04 * w.depth;
            for lev in (0..=level).rev() {
                t.adapt(lev);
                let mut total = [0.; 4];
                for i in 0..256 {
                    let w = t.fine(i).env.water;
                    let expected = if i == 0 || i == 16 { 0.241 } else { 0. };
                    assert!(
                        (w.depth - expected).abs() < 1e-12,
                        "initial L{level}, L{lev}, index {i}: {} vs {expected}",
                        w.depth
                    );
                    for (s, x) in
                        total
                            .iter_mut()
                            .zip([w.depth, w.depth * w.vx, w.depth * w.vz, w.cargo[8]])
                    {
                        *s += x;
                    }
                }
                for (q, x) in total.into_iter().zip([1., 0.76, -0.32, 0.04]) {
                    assert!((q - 0.482 * x).abs() < 1e-12);
                }
            }
        }
    }
    #[test]
    fn dormant_cache_has_exactly_the_same_state_as_a_cold_restore() {
        let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let driver = Location::at_cell(1 << 96, -(1 << 97));
        let p = Location::ZERO;
        m.activate(p, p);
        let i = m.ids[&[0, 0]];
        let t = &mut m.patches[i];
        t.contacted = true;
        t.data[0].env.displacement = 0.03;
        t.data[0].env.displacement_level_m = Some(1.1);
        t.data[0].env.previous_displacement = 0.04;
        t.data[0].env.water.depth = 0.12;
        t.data[0].env.water.cargo[4] = 0.002;
        t.touch(55);
        m.activate(driver, p);
        let r = &m.patches[m.ids[&[0, 0]]];
        assert!(!r.active && !r.contacted && !r.forcing_site && r.wake.is_none());
        assert_eq!(r.front, 0.);
        assert_eq!(r.data[0].env.displacement, 0.);
        assert_eq!(r.data[0].env.previous_displacement, 0.);
        assert_eq!(r.data[0].env.displacement_level_m, None);
        assert_eq!(r.data[0].env.water.depth, 0.12);
        assert_eq!(r.data[0].env.water.cargo[4], 0.002);
        let canonical = r.data.clone();
        m.activate(driver, driver);
        m.activate(driver, p);
        assert_eq!(m.patches[m.ids[&[0, 0]]].data, canonical);
    }

    #[test]
    fn an_archived_pack_and_a_display_only_pack_both_resume_on_warming() {
        for watched in [false, true] {
            let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
            let p = Location::ZERO;
            let driver = Location::at_cell(1 << 80, -(1 << 80));
            m.activate(p, p);
            let t = &mut m.patches[m.ids[&[0, 0]]];
            t.data[0].env.snow_swe = 0.031;
            t.data[0].env.snow_depth = 0.20;
            t.data[0].sync();
            t.touch(3);
            let camera = if watched { p } else { driver };
            m.activate(driver, camera);
            assert_eq!(m.dormant.contains_key(&[0, 0]), !watched);
            m.temperature_changed(true);
            m.activate(driver, camera);
            let patch = &m.patches[m.ids[&[0, 0]]];
            assert!(patch.active && patch.thermal);
            assert_eq!(patch.front, 0.);
            assert_eq!(patch.fine(0).env.snow_swe, 0.031);
        }
    }

    #[test]
    fn moving_the_camera_preserves_characteristic_travel() {
        let mut m = Atlas::new(Site::divide(Scenario::Rollover, 42));
        let driver = Location::at_cell(1 << 96, -(1 << 97));
        m.activate(driver, Location::ZERO);
        m.edit(Location::ZERO, 0.7);
        let k = [2, 6];
        let i = m.ids[&k];
        m.patches[i].front = 0.75 * TILE;
        m.activate(driver, Location::at_cell(-(1 << 98), 1 << 103));
        let t = &m.patches[m.ids[&k]];
        assert!(!t.near);
        assert_eq!(t.front, 0.75 * TILE);
    }

    #[test]
    fn a_remote_moving_bed_retains_its_face_stencil() {
        let mut m = Atlas::new(Site::divide(Scenario::QuarryDig, 42));
        let c = [-(1_i128 << 77) - 1, (1_i128 << 78) + 1];
        let i = m.ensure(c, 0);
        m.patches[i].awake = 1.;
        m.patches[i].disturb(15);
        m.activate(Location::default(), Location::at_cell(400, -500));
        for (x, z) in [(0, 0), (-1, 0), (1, 0), (0, -1), (0, 1)] {
            let t = &m.patches[m.ids[&add(c, x, z)]];
            assert_eq!(t.level, 0, "first receiving face ({x},{z}) was coarsened");
            assert_eq!(
                t.soil_active,
                (x, z) == (0, 0),
                "reserving a face must not create motion"
            );
        }
    }
}

#[cfg(test)]
mod storage_tests {
    use super::*;
    use crate::divide::Scenario;
    #[test]
    fn a_long_observer_traverse_does_not_retain_virgin_sites() {
        let mut m = Atlas::new(Site::divide(Scenario::QuarryDig, 42));
        let far = Location::at_cell(1 << 87, -(1 << 77));
        for turn in [0, 1, 2, 3] {
            m.activate(
                Location::ZERO,
                far.translated([150. * turn as f64, 0., -90. * turn as f64]),
            );
            assert_eq!(
                m.patches.len(),
                722,
                "unmodified regions retained at hop {turn}"
            );
            assert_eq!(m.ids.len(), 722);
        }
    }
    #[test]
    fn a_fully_evicted_cell_retains_all_stocks_and_phase() {
        let mut m = Atlas::new(Site::divide(Scenario::ProvingGround, 42));
        let p = Location::at_cell(-(1 << 92) + 6, (1 << 83) - 8);
        m.activate(Location::ZERO, p);
        let (k, i) = m.index(p.cell).unwrap();
        let c = &mut m.patches[k].data[i];
        c.layer.soil = [0.23, 0.12, 0.31, 0.21];
        c.layer.travel = [0.21, 0.31, -0.12];
        c.layer.passes = 11.;
        c.env.snow_depth = 0.03;
        c.env.snow_swe = 0.01;
        c.env.snow_bond = 5.;
        c.env.snow_rested_s = 234.;
        c.env.water.depth = 0.24;
        c.env.water.vx = 0.7;
        c.env.water.vz = -0.1;
        c.env.pore_water = 0.014;
        c.env.snow_liquid = 1e-5;
        c.env.water.cargo = std::array::from_fn(|i| f64::from_bits(i as u64 + 1));
        c.sync();
        let correct = *c;
        m.patches[k].touch(m.serial);
        let mut stored = None;
        for _ in 0..3 {
            m.activate(Location::ZERO, Location::ZERO);
            assert!(
                m.index(p.cell).is_none(),
                "location retained an active slot"
            );
            let c = m.full(p.cell);
            crate::archive::assert_near(&correct, &c, p.cell);
            assert_eq!(*stored.get_or_insert(c), c, "archived body address");
            m.activate(Location::ZERO, p);
            assert_eq!(m.full(p.cell), c, "refined body address");
        }
    }
}

#[cfg(test)]
mod liquid_tests {
    use crate::divide::Scenario;
    use crate::{
        CELL, Location, Mesh,
        atlas::{local, tile},
    };
    #[test]
    fn submerged_volume_and_bank_extrapolation_never_enter_liquid_support() {
        let mut w = crate::divide::open(Scenario::Rollover, 42);
        let map = &mut w.bed.map;
        map.serial += 1;
        for i in -2..=2 {
            for j in -2..=2 {
                let id = map.ensure(tile([i, j]), 0);
                let t = &mut map.patches[id];
                let c = &mut t.data[local([i, j])];
                c.env.water.depth = if i < 0 { 0.01 } else { 0. };
                c.env.water.cargo[2] = c.env.water.depth * 0.3;
                c.env.displacement = if i < 0 { 0.04 } else { 0. };
                // Lower than the water beside it, so that this runs on to there.
                c.layer.bed = if i < 0 { 0. } else { 0.03 };
                c.layer.soil = [0.; 4];
                c.sync();
                t.touch(map.serial);
            }
        }
        let left = w.sample(Location::new(-0.5 * CELL, 0., 0.5 * CELL));
        let mid = w.sample(Location::new(0., 0., 0.5 * CELL));
        assert_eq!((left.liquid, left.water), (0.01, 0.05));
        assert_eq!((mid.liquid, mid.water), (0.005, 0.025));
        assert!((mid.sediment[2] - 0.3).abs() < 1e-12);
        let mut m = Mesh::default();
        w.mesh(Location::ZERO, 6., 0, &mut m);
        let [x, _, z] = Location::new(0.5 * CELL, 0., 0.5 * CELL).relative_to(m.anchor);
        let v = m
            .shown()
            .into_iter()
            .find(|v| v.position[0] == x as f32 && v.position[2] == z as f32)
            .unwrap();
        assert!(v.water < 0.);
        assert_eq!((v.liquid, v.sediment), (0., [0.; 4]));
    }
}
