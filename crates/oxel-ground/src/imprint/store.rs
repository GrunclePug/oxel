//! Where prints are kept: 512 bytes for each cell that something touched,
//! grouped by the tiles of the atlas.
#[cfg(feature = "store")]
pub(in crate::imprint) mod display;
#[cfg(feature = "store")]
pub(crate) mod packed;
use super::held::{Held, Host, Rest, Veil};
use super::stamp::Places;
use crate::shared::Shared;
use crate::{
    Location,
    atlas::{Atlas, CellMask, Key, Patch, SIDE, local, tile},
    ground::GroundCell,
};
use std::collections::BTreeMap;

/// Texels per cell side. A tile of 16 × 16 cells holds 256 × 256 texels.
pub const IMPRINT_TEXELS: usize = 16;
const EDGE: usize = SIDE * IMPRINT_TEXELS;
pub(super) const AREA: usize = EDGE * EDGE;
const CELLS: usize = SIDE * SIDE;
const TEXELS: usize = IMPRINT_TEXELS * IMPRINT_TEXELS;
/// Cells with prints before the oldest tiles go. About 72 MB, which is some
/// 2 km of track.
pub(super) const CAPACITY: usize = 1 << 17;
const REMOVED_LIMIT: usize = 1 << 16;
/// Seconds between two looks at a print whose ground was touched, that moves or
/// has water running over it, or that only closes.
const TOUCHED_S: f64 = 0.1;
const MOVING_S: f64 = 0.5;
const CLOSING_S: f64 = 5.;
/// Rain (m) between two looks at all prints around.
const SHOWER_M: f64 = 2e-4;
/// A print that is younger than this many seconds still shifts with what
/// presses beside it.
const FRESH_S: f64 = 0.5;

/// One point of a print: its height against the smooth surface of the cell in
/// steps of a quarter millimetre, and how strongly the ground was worked.
#[derive(Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Texel(u16);

impl Texel {
    /// Metres per step, and how many steps deep a print can be. It can rise by
    /// 64 mm and is up to 448 mm deep, as a boot goes into snow.
    pub const STEP: f32 = 0.25e-3;
    const DEEP: i32 = 1792;
    const MARKS: f32 = 31.;

    /// `mark` goes from 0 to 1.
    pub fn new(height: f32, mark: f32) -> Self {
        let steps = height / Self::STEP;
        // The nearest one. A rounding of the library is a call.
        let up = ((steps + 0.5_f32.copysign(steps)) as i32).clamp(-Self::DEEP, 2047 - Self::DEEP)
            + Self::DEEP;
        // The bits of level ground are zero, so that an empty texel is one too.
        let up = (up ^ Self::DEEP) as u16;
        Self(up << 5 | (mark.clamp(0., 1.) * Self::MARKS + 0.5) as u16)
    }
    /// Metres above the smooth surface, below zero where it was pressed in.
    pub fn height(self) -> f32 {
        (i32::from(self.0 >> 5 ^ Self::DEEP as u16) - Self::DEEP) as f32 * Self::STEP
    }
    /// How strongly the ground was worked, 0 to 1.
    pub fn mark(self) -> f32 {
        f32::from(self.0 & 31) / Self::MARKS
    }
    fn scaled(self, height: f32, mark: f32) -> Self {
        Self::new(self.height() * height, self.mark() * mark)
    }
}
impl std::fmt::Debug for Texel {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "[{} mm, {}]", 1e3 * self.height(), self.mark())
    }
}

/// The print in one cell, in one material.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Cell {
    pub held: Held,
    /// Position in the tile, row by row.
    at: u8,
    pub veil: Veil,
    /// When it was last pressed, seconds.
    pressed: f64,
    /// Revisions of the last change of the shape and of the veil.
    stamp: u64,
    veiled: u64,
    /// How deep and how high the shape goes, in steps of [`SPAN_M`].
    span: [u8; 2],
    #[serde(with = "oxel_hydro::flow::snapshot::array")]
    pub texels: [Texel; TEXELS],
    /// It is what a shape left, measured from the cell of 0.14 m.
    pub shape: bool,
    #[serde(skip)]
    pending_floor: bool,
}

impl Cell {
    /// The shares of its height and of its marks that a new print finds.
    fn shares(&self) -> [f32; 2] {
        [
            self.veil.strength() as f32 / 255.,
            f32::from(self.veil.mark) / 255.,
        ]
    }
    /// Repair shape marks that older saves let through their supporting bed.
    fn recover_shape(&mut self) {
        self.pending_floor = self.shape;
        if self.shape {
            let floor = -self.held.recorded_depth();
            for texel in &mut self.texels {
                if texel.height() < floor - 0.5 * Texel::STEP {
                    *texel = Texel::new(floor, texel.mark());
                }
            }
        }
        self.measure();
    }

    /// Trim a legacy rigid shape once its actual packed bed is resident.
    /// Round toward the surface so the stored quarter-millimetre texels
    /// cannot extend below the bed after quantization.
    fn packed_floor(&self, ground: &GroundCell) -> Option<f32> {
        if !self.shape {
            return None;
        }
        let depth = self.held.host.press_depth(ground);
        if f64::from(self.span[0]) * f64::from(SPAN_M) <= depth {
            return None;
        }
        let step = f64::from(Texel::STEP);
        let floor = (-(depth / step).floor() * step) as f32;
        self.texels
            .iter()
            .any(|texel| texel.height() < floor)
            .then_some(floor)
    }

    fn trim_floor(&mut self, floor: f32, next: u64) {
        for t in &mut self.texels {
            if t.height() < floor {
                *t = Texel::new(floor, t.mark());
            }
        }
        self.stamp = next;
        self.measure();
    }

    fn measure(&mut self) {
        let ends = self
            .texels
            .iter()
            .map(|t| t.height())
            .fold([0_f32; 2], |[a, b], h| [a.max(-h), b.max(h)]);
        self.span = ends.map(|h| (h / SPAN_M).ceil() as u8);
    }
}
/// Metres per step of a span.
pub(super) const SPAN_M: f32 = 2e-3;

/// One slot for each cell and host. Zero is empty, else one more than the
/// place in `cells`.
type Slots = [[u16; CELLS]; 2];

fn empty_slots() -> Box<Slots> {
    Box::new([[0; CELLS]; 2])
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct Tile {
    pub cells: Shared<Vec<Cell>>,
    #[serde(skip, default = "empty_slots")]
    slots: Box<Slots>,
    /// Cells where the print in the snow shows, not the one in the ground.
    front: [u64; 4],
    /// Revision of the last change of anything one can see.
    pub stamp: u64,
    /// The same for a shape that went away or came to the front.
    turned: u64,
    /// Time and total rain when it was last looked at.
    time: f64,
    rained: f64,
    // Keep the band's clock stable across dry checks, even if ground
    // activity asks for a new snapshot of this unchanged print.
    #[cfg(feature = "store")]
    #[serde(skip)]
    saved_at: [f64; 2],
    /// Serial of the atlas at the last pass that found its ground resident.
    seen: u64,
    /// Cells where shapes lay when the atlas was last told.
    shapes: CellMask,
    #[serde(skip)]
    pending_floor: bool,
}

impl Tile {
    fn new(time: f64, rained: f64) -> Self {
        Self {
            cells: Shared::default(),
            slots: empty_slots(),
            front: [0; 4],
            stamp: 0,
            turned: 0,
            time,
            rained,
            #[cfg(feature = "store")]
            saved_at: [time, rained],
            seen: 0,
            shapes: CellMask::default(),
            pending_floor: false,
        }
    }
    fn is_shaped(&self, at: usize) -> bool {
        [Host::Ground, Host::Snow]
            .into_iter()
            .any(|h| self.find(h, at).is_some_and(|c| c.shape))
    }
    fn find(&self, host: Host, at: usize) -> Option<&Cell> {
        (self.slots[host as usize][at] as usize)
            .checked_sub(1)
            .map(|i| &self.cells[i])
    }
    fn is_front(&self, c: &Cell) -> bool {
        let at = usize::from(c.at);
        (self.front[at / 64] >> (at % 64) & 1 == 1) == (c.held.host == Host::Snow)
    }
    /// The cell to print into, with today's surface as its own. What an older
    /// print still shows there stays where the new one does not reach.
    fn press(&mut self, at: usize, ground: &GroundCell, time: f64, next: u64) -> &mut Cell {
        let held = Held::new(ground);
        if held.host == Host::Ground {
            // Hardly any snow is left, and this goes through it.
            if let Some(i) = usize::from(self.slots[Host::Snow as usize][at]).checked_sub(1) {
                self.drop_cell(i, next);
            }
        }
        let slot = &mut self.slots[held.host as usize][at];
        if *slot == 0 {
            // Tiles fill cell by cell, so doubling would waste half of it.
            if self.cells.len() == self.cells.capacity() {
                self.cells.reserve_exact(16);
            }
            self.cells.push(Cell {
                held,
                at: at as u8,
                veil: Veil::NONE,
                pressed: time,
                stamp: next,
                veiled: next,
                span: [0; 2],
                texels: [Texel::default(); TEXELS],
                shape: false,
                pending_floor: false,
            });
            *slot = self.cells.len() as u16;
        }
        let i = usize::from(*slot) - 1;
        let cell = &mut self.cells[i];
        if cell.veil != Veil::NONE {
            let [height, mark] = cell.shares();
            for t in &mut cell.texels {
                *t = t.scaled(height, mark);
            }
            (cell.veil, cell.veiled, cell.stamp) = (Veil::NONE, next, next);
        }
        (cell.held, cell.pressed) = (held, time);
        self.turn(at, next);
        &mut self.cells[i]
    }
    /// Decide again which print shows in a cell.
    fn turn(&mut self, at: usize, next: u64) {
        let [ground, snow] =
            [Host::Ground, Host::Snow].map(|h| self.find(h, at).map(|c| c.veil.strength()));
        let up = snow.is_some_and(|s| ground.is_none_or(|g| s >= g));
        let (word, bit) = (&mut self.front[at / 64], 1 << (at % 64));
        if (*word & bit != 0) != up {
            *word ^= bit;
            self.turned = next;
            self.stamp = next;
        }
    }
    /// Let all prints follow the ground of `patch` until now, a time and the rain so far.
    /// `near` tells who is there, and how far away.
    fn follow(
        &mut self,
        map: &Atlas,
        key: Key,
        patch: &Patch,
        [time, rained]: [f64; 2],
        near: impl Iterator<Item = (Location, f64)>,
        next: u64,
    ) -> (Rest, bool) {
        let corner = Location::at_cell(key[0] * SIDE as i128, key[1] * SIDE as i128);
        let near: Vec<[f64; 3]> = near
            .map(|(p, r)| (corner.relative_to(p), r))
            .map(|([x, _, z], r)| [x, z, r])
            .collect();
        let (seconds, rain) = (time - self.time, rained - self.rained);
        (self.time, self.rained) = (time, rained);
        let mut rest = Rest::Still;
        // A sheltered print did not take this rain. Advance its clock
        // too, or uncovering it before the next look lets the rain in.
        let mut changed = rain > 0.;
        let check_floor = std::mem::take(&mut self.pending_floor);
        let mut i = 0;
        // A dry look must not detach the whole array from its writer.
        while let Some(cell) = self.cells.get(i) {
            let mut held = cell.held;
            let at = usize::from(cell.at);
            // A sleeping tile leaves its melting to whoever asks.
            let ground = if patch.active {
                patch.fine(at)
            } else {
                map.full([
                    corner.cell[0] + (at % SIDE) as i128,
                    corner.cell[1] + (at / SIDE) as i128,
                ])
            };
            if check_floor && cell.pending_floor {
                let floor = cell.packed_floor(&ground);
                let cell = &mut self.cells[i];
                cell.pending_floor = false;
                if let Some(floor) = floor {
                    cell.trim_floor(floor, next);
                    self.stamp = next;
                    changed = true;
                }
            }
            let cell = &self.cells[i];
            if time - cell.pressed < FRESH_S {
                let [x, z] = [at % SIDE, at / SIDE].map(|v| (v as f64 + 0.5) * crate::CELL);
                // What a tyre moves while it is still there is its print.
                if near.iter().any(|&[dx, dz, r]| (dx + x).hypot(dz + z) < r) {
                    held.settle_on(&ground);
                    rest = Rest::Moving;
                }
            }
            let deep = f64::from(cell.span[0]) * f64::from(SPAN_M);
            let (veil, moves) = held.follow(&ground, seconds, rain, deep);
            if moves < rest {
                rest = moves;
            }
            if held.is_gone() {
                changed = true;
                self.drop_cell(i, next);
                continue;
            }
            if held != cell.held || veil != cell.veil {
                changed = true;
                let cell = &mut self.cells[i];
                cell.held = held;
                if veil != cell.veil {
                    (cell.veil, cell.veiled) = (veil, next);
                    self.stamp = next;
                    self.turn(at, next);
                }
            }
            i += 1;
        }
        (rest, changed)
    }
    fn drop_cell(&mut self, i: usize, next: u64) {
        let gone = self.cells.swap_remove(i);
        self.slots[gone.held.host as usize][usize::from(gone.at)] = 0;
        if let Some(c) = self.cells.get(i) {
            self.slots[c.held.host as usize][usize::from(c.at)] = i as u16 + 1;
        }
        (self.stamp, self.turned) = (next, next);
        self.turn(gone.at.into(), next);
    }
    /// Take the slots after the cells were written from elsewhere.
    fn index(&mut self) {
        *self.slots = [[0; CELLS]; 2];
        for (i, c) in self.cells.iter().enumerate() {
            self.slots[c.held.host as usize][usize::from(c.at)] = i as u16 + 1;
        }
    }
}

/// Sparse prints, keyed like the atlas: tile `[x, z]` covers cells
/// 16x..16x+15 by 16z..16z+15.
#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(super) struct Store {
    #[serde(deserialize_with = "indexed")]
    pub tiles: BTreeMap<Key, Tile>,
    pub removed: BTreeMap<Key, u64>,
    /// Cells in all tiles.
    pub held: usize,
    /// Revision of the latest change anywhere.
    pub last: u64,
    /// Tiles to look at again, and when. Everything else rests.
    due: BTreeMap<Key, f64>,
    /// All rain so far, and at the last look at everything (m).
    rained: f64,
    looked: f64,
    /// Geometry of the atlas at the last pass over all resident ground, and
    /// the serial of that pass.
    geometry: u64,
    passed: u64,
    /// Where shapes lay in tiles that went away since the atlas was last told.
    bared: Vec<(Key, CellMask)>,
    // The slot has its own lifetime. Keep it out of portable checkpoints.
    #[cfg(feature = "store")]
    #[serde(skip)]
    attached: bool,
    #[cfg(feature = "store")]
    #[serde(skip)]
    dirty: std::collections::BTreeSet<Key>,
    #[cfg(feature = "store")]
    #[serde(skip)]
    origin: [f64; 2],
    #[cfg(feature = "store")]
    #[serde(skip)]
    now: f64,
}

fn indexed<'de, D: serde::Deserializer<'de>>(d: D) -> Result<BTreeMap<Key, Tile>, D::Error> {
    use serde::{Deserialize, de::Error};
    let mut tiles = BTreeMap::<Key, Tile>::deserialize(d)?;
    for tile in tiles.values_mut() {
        if tile.cells.len() > 2 * CELLS {
            return Err(D::Error::custom("too many prints in one tile"));
        }
        tile.index();
        if tile.slots.iter().flatten().filter(|&&s| s != 0).count() != tile.cells.len() {
            return Err(D::Error::custom("duplicate print in one layer"));
        }
        for cell in &mut tile.cells {
            cell.recover_shape();
            tile.pending_floor |= cell.pending_floor;
        }
    }
    Ok(tiles)
}

impl Store {
    pub fn clear(&mut self, next: u64) {
        for (k, _) in std::mem::take(&mut self.tiles) {
            self.removed.insert(k, next);
        }
        self.due.clear();
        self.held = 0;
        self.prune();
    }
    /// Print into the uppermost material of a cell. `write` says whether it
    /// changed anything.
    pub fn press(
        &mut self,
        cell: Key,
        ground: &GroundCell,
        time: f64,
        next: u64,
        write: impl FnOnce(&mut Cell) -> bool,
    ) {
        let key = tile(cell);
        #[cfg(feature = "store")]
        if self.attached {
            self.dirty.insert(key);
        }
        let tile = self
            .tiles
            .entry(key)
            .or_insert_with(|| Tile::new(time, self.rained));
        let before = tile.cells.len();
        let print = tile.press(local(cell), ground, time, next);
        if write(print) {
            print.stamp = next;
            print.measure();
        }
        if print.stamp == next {
            tile.stamp = next;
        }
        // Pressing through the last snow can change the front layer
        // even if the ground underneath already has this shape.
        self.last = self.last.max(tile.stamp);
        self.held += tile.cells.len();
        self.held -= before;
        self.removed.remove(&key);
    }
    /// Whether the print of a shape lies in a cell.
    pub fn is_shaped(&self, cell: Key) -> bool {
        self.tiles
            .get(&tile(cell))
            .is_some_and(|t| t.is_shaped(local(cell)))
    }
    /// The cells in which such a print appeared or went away in the round `next`,
    /// by tile.
    pub fn reshape(&mut self, next: u64) -> Vec<(Key, CellMask)> {
        let mut out = std::mem::take(&mut self.bared);
        for (&key, t) in self.tiles.iter_mut().filter(|(_, t)| t.stamp == next) {
            let (mut now, mut turned) = (CellMask::default(), CellMask::default());
            for at in 0..CELLS {
                let shaped = t.is_shaped(at);
                if shaped {
                    now.mark(at);
                }
                if shaped != t.shapes.contains(at) {
                    turned.mark(at);
                }
            }
            t.shapes = now;
            if turned.any() {
                out.push((key, turned));
            }
        }
        out
    }
    /// Make room by forgetting the tiles that changed least recently.
    pub fn evict(&mut self, capacity: usize, next: u64, _map: &Atlas) {
        while self.held > capacity {
            let oldest = self
                .tiles
                .iter()
                .filter(|(_, t)| t.stamp < next)
                .filter(|(_key, _)| {
                    // A resident or unsaved tile cannot be reread yet.
                    #[cfg(feature = "store")]
                    if self.attached {
                        return !_map.ids.contains_key(*_key) && !self.dirty.contains(*_key);
                    }
                    true
                })
                .min_by_key(|(k, t)| (t.stamp, **k));
            let Some(key) = oldest.map(|(k, _)| *k) else {
                return;
            };
            self.remove(key, next);
        }
    }
    fn remove(&mut self, key: Key, next: u64) {
        if let Some(t) = self.tiles.remove(&key) {
            self.held -= t.cells.len();
            if t.shapes.any() {
                self.bared.push((key, t.shapes));
            }
        }
        self.due.remove(&key);
        self.removed.insert(key, next);
        self.last = next;
        self.prune();
    }
    fn prune(&mut self) {
        if self.removed.len() <= REMOVED_LIMIT {
            return;
        }
        let mut revisions: Vec<u64> = self.removed.values().copied().collect();
        revisions.sort_unstable();
        let cut = revisions[revisions.len() - REMOVED_LIMIT / 2];
        self.removed.retain(|_, r| *r >= cut);
    }

    /// Let prints follow the ground that was touched, moves, or came back.
    /// `near` are places that something presses on now, with their radius, and `places` tells
    /// which of them reach a tile.
    pub fn follow(
        &mut self,
        map: &Atlas,
        time: f64,
        rain: f64,
        near: &[(Location, f64)],
        places: &Places,
        next: u64,
    ) {
        #[cfg(feature = "store")]
        {
            self.now = time;
        }
        self.rained += rain;
        if self.tiles.is_empty() {
            return;
        }
        for p in &map.patches {
            if let Some(t) = self.tiles.get(&p.key) {
                if t.pending_floor {
                    soon(&mut self.due, p.key, time);
                    continue;
                }
                if p.stamp + 1 < map.serial {
                    continue;
                }
                // Water that only runs over a print washes it off slowly.
                let wait = if p.worked() + 1 >= map.serial {
                    TOUCHED_S
                } else {
                    MOVING_S
                };
                soon(&mut self.due, p.key, t.time + wait);
            }
        }
        // Ground that was away may have melted or been worked on meanwhile.
        if std::mem::replace(&mut self.geometry, map.geometry) != map.geometry {
            for p in &map.patches {
                if let Some(t) = self.tiles.get_mut(&p.key)
                    && std::mem::replace(&mut t.seen, map.serial) != self.passed
                {
                    soon(&mut self.due, p.key, time);
                }
            }
            self.passed = map.serial;
        }
        if self.rained - self.looked > SHOWER_M {
            self.looked = self.rained;
            for p in map
                .patches
                .iter()
                .filter(|p| self.tiles.contains_key(&p.key))
            {
                // Not all in the same tick.
                let turn = (p.key[0] * 7 + p.key[1] * 13).rem_euclid(64);
                soon(&mut self.due, p.key, time + turn as f64 / 64.);
            }
        }
        let now: Vec<Key> = self
            .due
            .iter()
            .filter(|(_, at)| **at <= time)
            .map(|(k, _)| *k)
            .collect();
        for key in &now {
            self.due.remove(key);
        }
        // Each tile follows its own ground, so many can do it at once.
        let rained = self.rained;
        let mut jobs: Vec<_> = (self.tiles.iter_mut())
            .filter(|(key, _)| now.binary_search(key).is_ok())
            .filter_map(|(&key, tile)| {
                Some((
                    key,
                    *map.ids.get(&key)?,
                    tile.cells.len(),
                    tile,
                    (Rest::Still, false),
                ))
            })
            .collect();
        crate::workers::each(&mut jobs, 1, |_, (key, patch, _, tile, rest)| {
            let near = places.within(*key).map(|i| near[i]);
            *rest = tile.follow(map, *key, &map.patches[*patch], [time, rained], near, next);
        });
        let ends: Vec<_> = (jobs.into_iter())
            .map(|(key, _, before, tile, rest)| {
                (
                    key,
                    before - tile.cells.len(),
                    tile.cells.is_empty(),
                    tile.stamp,
                    rest,
                )
            })
            .collect();
        for (key, gone, empty, stamp, (rest, _changed)) in ends {
            #[cfg(feature = "store")]
            if self.attached && _changed {
                self.dirty.insert(key);
            }
            self.held -= gone;
            self.last = self.last.max(stamp);
            let again = match rest {
                Rest::Moving => MOVING_S,
                Rest::Closing => CLOSING_S,
                Rest::Still => f64::INFINITY,
            };
            if empty {
                self.remove(key, next);
            } else if again.is_finite() {
                self.due.insert(key, time + again);
            }
        }
    }
    pub fn bytes(&self) -> usize {
        self.tiles
            .values()
            .map(|t| {
                t.cells.capacity() * size_of::<Cell>() + size_of::<Slots>() + size_of::<Tile>()
            })
            .sum()
    }
    #[cfg(test)]
    pub fn waiting(&self) -> usize {
        self.due.len()
    }
    #[cfg(test)]
    pub fn looked(&self) -> Vec<f64> {
        self.tiles.values().map(|t| t.time).collect()
    }
}

fn soon(due: &mut BTreeMap<Key, f64>, key: Key, at: f64) {
    due.entry(key).and_modify(|d| *d = d.min(at)).or_insert(at);
}

/// The tiles that changed in some [`Imprints`](super::Imprints), for a copy on
/// another thread.
#[derive(Default)]
pub struct ImprintPatch {
    pub(super) owner: u64,
    pub(super) revision: u64,
    tiles: Vec<(Key, Option<TilePatch>)>,
}
/// Sparse endpoints only for the cells pressed during the newest tick.
/// Render revisions are local to the copy. The sender still uses solver revisions.
#[derive(Default)]
pub(crate) struct MovingPrints {
    changes: Vec<(Key, usize, [[Texel; TEXELS]; 2])>,
    blend: f32,
}
impl MovingPrints {
    pub fn apply(&mut self, prints: &mut super::Imprints, mut patch: ImprintPatch, blend: bool) {
        self.sample(prints, 1.);
        self.changes.clear();
        self.blend = 1.;
        let same = prints.owner == patch.owner;
        let revision = prints
            .revision
            .wrapping_add(u64::from(!patch.tiles.is_empty() || !same));
        patch.revision = revision;
        for (key, update) in &mut patch.tiles {
            let Some(tile) = update else {
                continue;
            };
            tile.stamp = revision;
            // The copy has its own clock. Keep its last full refresh while
            // the old cells still occupy the same slots and face the camera.
            // A new cell or another press carries its own stamp below.
            let old = prints
                .store
                .tiles
                .get(key)
                .filter(|old| same && old.front == tile.front && tile.keeps(old));
            tile.turned = old.map_or(revision, |t| t.turned);
            let mut kept = tile.kept.iter().enumerate();
            for c in &mut tile.cells {
                c.stamp = revision;
                if !same || !blend {
                    continue;
                }
                let old = prints
                    .store
                    .tiles
                    .get(key)
                    .and_then(|t| t.find(c.held.host, usize::from(c.at)));
                let start = old.map_or([Texel::default(); TEXELS], |p| p.texels);
                if start == c.texels {
                    continue;
                }
                let (i, _) = kept
                    .find(|&(_, k)| *k == (c.at, c.held.host))
                    .expect("a changed cell is kept");
                self.changes.push((*key, i, [start, c.texels]));
            }
        }
        prints.apply(patch);
    }
    pub fn sample(&mut self, prints: &mut super::Imprints, t: f32) {
        if self.changes.is_empty() || self.blend == t {
            return;
        }
        self.blend = t;
        prints.revision = prints.revision.wrapping_add(1);
        for (key, i, [a, b]) in &self.changes {
            let tile = prints
                .store
                .tiles
                .get_mut(key)
                .expect("kept until the next patch");
            let c = &mut tile.cells[*i];
            let mix = |x: f32, y: f32| x + (y - x) * t;
            c.texels = if t == 1. {
                *b
            } else {
                std::array::from_fn(|i| {
                    Texel::new(
                        mix(a[i].height(), b[i].height()),
                        mix(a[i].mark(), b[i].mark()),
                    )
                })
            };
            c.measure();
            c.stamp = prints.revision;
            tile.stamp = prints.revision;
        }
    }
}
struct TilePatch {
    stamp: u64,
    turned: u64,
    front: [u64; 4],
    /// Cells that still hold a print, in the order of the original.
    kept: Vec<(u8, Host)>,
    /// Those of them with a new shape, and new veils of others.
    cells: Vec<Cell>,
    veils: Vec<(u16, Veil)>,
}
impl TilePatch {
    /// All old cells keep their slots. New prints, if any, follow them.
    fn keeps(&self, old: &Tile) -> bool {
        self.kept
            .iter()
            .copied()
            .take(old.cells.len())
            .eq(old.cells.iter().map(|c| (c.at, c.held.host)))
    }
}

impl Store {
    fn changed(&self, since: u64) -> impl Iterator<Item = Key> + '_ {
        let gone = self.removed.iter().filter(move |(_, r)| **r > since);
        self.tiles
            .iter()
            .filter(move |(_, t)| t.stamp > since)
            .map(|(k, _)| *k)
            .chain(gone.map(|(k, _)| *k))
    }
    pub fn changed_since(&self, revision: u64) -> impl Iterator<Item = Key> + '_ {
        self.changed(revision)
    }
    pub fn patch(&self, owner: u64, revision: u64, known: u64) -> ImprintPatch {
        let tiles = self.changed(known).map(|key| {
            let patch = self.tiles.get(&key).map(|t| {
                // A replacement can share cells with an older clock.
                // A change of face already needs the whole texture.
                let known = if t.turned > known { 0 } else { known };
                let veiled = |c: &Cell| c.stamp <= known && c.veiled > known;
                TilePatch {
                    stamp: t.stamp,
                    turned: t.turned,
                    front: t.front,
                    kept: t.cells.iter().map(|c| (c.at, c.held.host)).collect(),
                    cells: t
                        .cells
                        .iter()
                        .filter(|c| c.stamp > known)
                        .cloned()
                        .collect(),
                    veils: (0u16..)
                        .zip(&t.cells)
                        .filter(|(_, c)| veiled(c))
                        .map(|(i, c)| (i, c.veil))
                        .collect(),
                }
            });
            (key, patch)
        });
        ImprintPatch {
            owner,
            revision,
            tiles: tiles.collect(),
        }
    }
    pub fn apply(&mut self, patch: ImprintPatch) {
        for (key, new) in patch.tiles {
            let Some(new) = new else {
                self.held -= self.tiles.remove(&key).map_or(0, |t| t.cells.len());
                continue;
            };
            let tile = self.tiles.entry(key).or_insert_with(|| Tile::new(0., 0.));
            self.held -= tile.cells.len();
            if new.keeps(tile) {
                for cell in new.cells {
                    let slot = &mut tile.slots[cell.held.host as usize][usize::from(cell.at)];
                    if *slot == 0 {
                        tile.cells.push(cell);
                        *slot = tile.cells.len() as u16;
                    } else {
                        tile.cells[usize::from(*slot) - 1] = cell;
                    }
                }
                debug_assert_eq!(tile.cells.len(), new.kept.len());
            } else {
                let mut fresh = new.cells.into_iter().peekable();
                let mut old: Vec<Option<Cell>> = std::mem::take(&mut *tile.cells)
                    .into_iter()
                    .map(Some)
                    .collect();
                tile.cells = Vec::with_capacity(new.kept.len()).into();
                for (at, host) in new.kept {
                    let mine = |c: &Cell| (c.at, c.held.host) == (at, host);
                    let cell = fresh.next_if(mine).or_else(|| {
                        let slot = usize::from(tile.slots[host as usize][usize::from(at)]);
                        old[slot - 1].take()
                    });
                    tile.cells
                        .push(cell.expect("a patch holds what the copy lacks"));
                }
                tile.index();
            }
            for (i, veil) in new.veils {
                (
                    tile.cells[usize::from(i)].veil,
                    tile.cells[usize::from(i)].veiled,
                ) = (veil, new.stamp);
            }
            (tile.stamp, tile.turned, tile.front) = (new.stamp, new.turned, new.front);
            self.held += tile.cells.len();
        }
    }

    /// The shapes that show, without what lies on them.
    pub fn read(&self, tile: Key, out: &mut [Texel]) -> bool {
        assert_eq!(out.len(), AREA, "an imprint tile has {AREA} texels");
        out.fill(Texel::default());
        let Some(t) = self.tiles.get(&tile) else {
            return false;
        };
        for c in t.cells.iter().filter(|c| t.is_front(c)) {
            let at = usize::from(c.at);
            let first = (at / SIDE * EDGE + at % SIDE) * IMPRINT_TEXELS;
            for (row, texels) in c.texels.as_chunks::<IMPRINT_TEXELS>().0.iter().enumerate() {
                out[first + row * EDGE..][..IMPRINT_TEXELS].copy_from_slice(texels);
            }
        }
        true
    }
    pub fn reshaped(&self, tile: Key, since: u64) -> Option<[usize; 4]> {
        let t = self.tiles.get(&tile)?;
        if t.turned > since {
            return Some([0, 0, SIDE, SIDE]);
        }
        let cells = t
            .cells
            .iter()
            .filter(|c| c.stamp > since)
            .map(|c| usize::from(c.at));
        cells.fold(None, |r, at| {
            let (x, z) = (at % SIDE, at / SIDE);
            let [x0, z0, x1, z1] = r.unwrap_or([x, z, x, z]);
            Some([x0.min(x), z0.min(z), x1.max(x + 1), z1.max(z + 1)])
        })
    }
    /// The print that shows in a cell.
    fn shown(&self, cell: Key) -> Option<&Cell> {
        let t = self.tiles.get(&tile(cell))?;
        [Host::Snow, Host::Ground]
            .iter()
            .find_map(|&h| t.find(h, local(cell)).filter(|c| t.is_front(c)))
    }
    pub fn sigma(&self, cell: Key) -> f64 {
        self.shown(cell).map_or(0., |c| c.veil.sigma())
    }
    /// The shape that shows at a texel of the whole world.
    pub fn texel(&self, at: Key) -> Texel {
        const N: i128 = IMPRINT_TEXELS as i128;
        let i = (at[1].rem_euclid(N) * N + at[0].rem_euclid(N)) as usize;
        self.shown(at.map(|t| t.div_euclid(N)))
            .map_or(Texel::default(), |c| c.texels[i])
    }
    /// The print that something would press on in a cell, and what shares of its
    /// height and marks are left to see.
    pub fn below(&self, cell: Key, ground: &GroundCell) -> Option<(&[Texel; TEXELS], [f32; 2])> {
        let c = self
            .tiles
            .get(&tile(cell))?
            .find(Held::new(ground).host, local(cell))?;
        Some((&c.texels, c.shares()))
    }
    /// How each cell's print shows, as `[relief, blur, mark, snow]`. A cell
    /// without one takes the mean of those beside it, so that whoever blends
    /// between cells sees no edge around a track.
    pub fn veil(&self, tile: Key, out: &mut [[u8; 4]]) {
        assert_eq!(out.len(), CELLS, "a tile has {CELLS} cells");
        // The fifth lane counts.
        let wide = self.around(tile, |c| {
            let snow = if c.held.host == Host::Snow { 255 } else { 0 };
            let Veil {
                relief, blur, mark, ..
            } = c.veil;
            [relief.into(), blur.into(), mark.into(), snow, 1]
        });
        for (at, out) in out.iter_mut().enumerate() {
            let own = wide[(at / SIDE + 1) * WIDE + at % SIDE + 1];
            let add = |a: [u32; 5], b: [u32; 5]| std::array::from_fn(|k| a[k] + b[k]);
            let [relief, blur, mark, snow, n] = if own[4] > 0 {
                own
            } else {
                beside(&wide, at, add)
            };
            *out = [relief, blur, mark, snow].map(|s| ((s + n / 2) / n.max(1)) as u8);
        }
    }
    /// How deep and how high the prints in and beside each cell go.
    pub fn span(&self, tile: Key, out: &mut [[u8; 2]]) {
        assert_eq!(out.len(), CELLS, "a tile has {CELLS} cells");
        let wide = self.around(tile, |c| c.span);
        for (at, out) in out.iter_mut().enumerate() {
            *out = beside(&wide, at, |a, b| [a[0].max(b[0]), a[1].max(b[1])]);
        }
    }
    /// Something about the print that shows in each cell of a tile and of one
    /// more row all around it.
    fn around<T: Copy + Default>(&self, tile: Key, what: impl Fn(&Cell) -> T) -> [T; WIDE * WIDE] {
        let mut wide = [T::default(); WIDE * WIDE];
        for (dz, dx) in (-1..=1).flat_map(|dz| (-1..=1).map(move |dx| (dz, dx))) {
            let Some(t) = self.tiles.get(&[tile[0] + dx, tile[1] + dz]) else {
                continue;
            };
            for c in t.cells.iter().filter(|c| t.is_front(c)) {
                let at = usize::from(c.at);
                let [x, z] = [(at % SIDE, dx), (at / SIDE, dz)]
                    .map(|(i, d)| i as i128 + d * SIDE as i128 + 1);
                if (0..WIDE as i128).contains(&x) && (0..WIDE as i128).contains(&z) {
                    wide[z as usize * WIDE + x as usize] = what(c);
                }
            }
        }
        wide
    }
}

const WIDE: usize = SIDE + 2;
/// A cell of a tile and those around it, taken together.
fn beside<T: Copy + Default>(wide: &[T; WIDE * WIDE], at: usize, join: impl Fn(T, T) -> T) -> T {
    let middle = (at / SIDE + 1) * WIDE + at % SIDE + 1;
    let rows = [middle - WIDE, middle, middle + WIDE];
    rows.into_iter()
        .flat_map(|row| wide[row - 1..=row + 1].iter().copied())
        .fold(T::default(), join)
}

#[test]
fn a_print_keeps_time_with_the_wheel() {
    use super::Imprints;
    let mut marks = MovingPrints::default();
    let mut shown = Imprints::default();
    let mut original = Store::default();
    let travel = (15. * crate::systems::TICK) as f32;
    original.press([0, 0], &GroundCell::default(), 0., 1, |c| {
        c.texels[0] = Texel::new(-travel, 1.);
        true
    });
    let patch = original.patch(shown.owner, 1, 0);
    marks.apply(&mut shown, patch, true);
    for t in [0., 0.25, 0.5, 0.75, 1.] {
        marks.sample(&mut shown, t);
        let gap = shown.store.texel([0, 0]).height() + t * travel;
        assert!(gap.abs() <= Texel::STEP * 0.5, "{t}: {gap} m");
    }
}

#[test]
fn a_live_print_sends_only_its_changed_cells() {
    let mut marks = MovingPrints::default();
    let mut shown = super::Imprints::default();
    let mut original = Store::default();
    let key = [0, 0];
    let press = |store: &mut Store, cell, next| {
        store.press(cell, &GroundCell::default(), 0., next, |c| {
            c.texels[3] = Texel::new(-0.02 * next as f32, 1.);
            true
        });
    };
    let mut apply = |shown: &mut super::Imprints, store: &Store, n| {
        let old = shown.revision();
        marks.apply(shown, store.patch(shown.owner, n, n - 1), true);
        marks.sample(shown, 1.);
        shown.reshaped(key, old)
    };
    press(&mut original, [1, 1], 1);
    apply(&mut shown, &original, 1);
    press(&mut original, [7, 3], 2);
    assert_eq!(apply(&mut shown, &original, 2), Some([7, 3, 8, 4]));
    let tile = original.tiles.get_mut(&key).expect("two prints");
    tile.cells[0].veil.mark = 128;
    tile.cells[0].veiled = 3;
    tile.stamp = 3;
    let cells = shown.store.tiles[&key].cells.as_ptr();
    assert_eq!(apply(&mut shown, &original, 3), None);
    assert_eq!(shown.store.tiles[&key].cells.as_ptr(), cells);
    assert_eq!(shown.store.tiles[&key].cells[0].veil.mark, 128);
    // A vanished shape has no cell left to report its own change.
    original
        .tiles
        .get_mut(&key)
        .expect("two prints")
        .drop_cell(0, 4);
    assert_eq!(apply(&mut shown, &original, 4), Some([0, 0, SIDE, SIDE]));
}
