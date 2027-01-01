//! Finer cells where something touches the ground.
//!
//! A leaf has 16 × 16 cells. It covers 8 × 8 cells of a tile and splits each
//! into 2 × 2 of 70 mm, unless a world asks for finer ones. The tile is at full
//! resolution, and the leaf takes the place of the cells it covers: only the
//! finer ones exchange anything with their neighbours. The covered cell holds
//! their mean, so whoever knows cells of 0.14 m alone still reads and writes the
//! right ground.
//!
//! Two rules keep both sides equal. Whoever changes a leaf hands the change
//! up before anybody reads the cells above ([`Atlas::hand_up`]). A change of
//! a cell above is handed down before anybody uses the leaf
//! ([`Atlas::hand_down`]), and keeps the shape that the finer cells have.
use super::{Atlas, CELL, CellMask, GroundCell, Key, KeyMap, Patch, SIDE, add};
use crate::{
    Location,
    ground::{Gain, merge, spread, spread_four},
    shared::Shared,
};
use std::sync::Arc;

const N: usize = SIDE * SIDE;
/// Finer cells that a slide keeps between itself and the edge of its leaves.
const EDGE: usize = 2;
/// Moving leaves up to which a slide may resolve more. One that is larger
/// goes on in cells of 0.14 m.
const MOST_MOVING: usize = 256;
/// Slope that all loose ground holds but mud and what is under water.
const STANDS: f64 = 0.5;

/// How finely a world splits its cells: how often it halves them.
#[derive(Clone, Copy, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Split(pub u32);

/// Freeze the same ring of neighbours as the live slope. The save worker
/// can then reconstruct the smooth surface after those neighbours have left.
#[cfg(feature = "store")]
pub(super) struct Slope {
    split: Split,
    data: Shared<Vec<GroundCell>>,
    // The exact archive already keeps the host alive. Copy only samples
    // from outside it, in ring order. A retiring leaf can lack a host.
    host: Option<Shared<Vec<GroundCell>>>,
    border: Vec<GroundCell>,
}

#[cfg(feature = "store")]
impl Slope {
    pub(super) fn memory_bytes(&self) -> usize {
        std::mem::size_of::<Self>()
            + self.data.len() * std::mem::size_of::<GroundCell>()
            + self
                .host
                .as_ref()
                .map_or(0, |h| h.len() * std::mem::size_of::<GroundCell>())
            + self.border.len() * std::mem::size_of::<GroundCell>()
    }

    fn around(&self, key: Key) -> Vec<GroundCell> {
        let home = self.split.host(key);
        let mut edge = self.border.iter();
        self.split
            .ring(key)
            .map(|c| match &self.host {
                Some(data) if super::tile(c) == home => data[super::local(c)],
                _ => *edge.next().expect("one saved value per outside cell"),
            })
            .collect()
    }

    pub(super) fn relief(&self, key: Key) -> Option<Relief> {
        Relief::of(
            &self.data,
            &self.split.surface_from_ring(&self.around(key), None),
        )
    }
}

impl Split {
    fn ring(self, key: Key) -> impl Iterator<Item = Key> {
        let (first, side) = (self.first(key), self.across() + 2);
        (0..side * side).map(move |k| add(first, (k % side) as i128 - 1, (k / side) as i128 - 1))
    }

    fn surface_from_ring(self, around: &[GroundCell], shape: Option<&Relief>) -> Vec<GroundCell> {
        let side = self.across() + 2;
        let mut data = vec![GroundCell::default(); N];
        let mut fold = Fold::default();
        for k in 0..self.count() {
            let at = (k % self.across() + 1) + side * (k / self.across() + 1);
            let beside = [at - 1, at + 1, at - side, at + side].map(|j| &around[j]);
            self.unfold_in(&mut fold, shape, k, &around[at], beside);
            for (i, c) in self.below(k).zip(&fold.group) {
                data[i] = *c;
            }
        }
        data
    }

    /// Cells of 70 mm. A tyre is five of them wide. With cells of 35 mm a tick
    /// takes nearly twice as long at full throttle, and mud that a tyre presses
    /// out stands beside it as a wall 20 cm high for a moment.
    pub const GROUND: Self = Self(1);
    /// How finely a world splits its cells unless it is told. A test can
    /// compare with coarser or finer ground through `SPLIT`.
    pub fn usual() -> Self {
        #[cfg(test)]
        if let Ok(bits) = std::env::var("SPLIT") {
            return Self(bits.parse().unwrap());
        }
        Self::GROUND
    }
    /// The finest that a leaf can hold, one cell of 0.14 m as 16 × 16 of 9 mm.
    pub const FINEST: u32 = 4;

    /// Width of a finer cell in metres.
    #[inline]
    pub fn pitch(self) -> f64 {
        CELL / (1 << self.0) as f64
    }
    /// Cells along the side of a leaf.
    pub fn across(self) -> usize {
        SIDE >> self.0
    }
    /// Cells that a leaf covers.
    fn count(self) -> usize {
        self.across().pow(2)
    }
    /// The finer cell at a place.
    #[inline]
    pub fn at(self, p: Location) -> Key {
        let last = (1 << self.0) - 1;
        let sub = |v: f64| ((v / self.pitch()) as i128).min(last);
        [
            (p.cell[0] << self.0) + sub(p.local[0]),
            (p.cell[1] << self.0) + sub(p.local[2]),
        ]
    }
    /// The centre of a finer cell.
    pub fn centre(self, k: Key) -> Location {
        let half = |v: i128| ((v & ((1 << self.0) - 1)) as f64 + 0.5) * self.pitch();
        Location {
            chart: 0,
            cell: self.cell(k),
            local: [half(k[0]), 0., half(k[1])],
        }
    }
    /// The cell that a finer one lies in.
    #[inline]
    pub fn cell(self, k: Key) -> Key {
        k.map(|v| v >> self.0)
    }
    /// The leaf over a cell.
    pub fn leaf(self, cell: Key) -> Key {
        cell.map(|c| c >> (4 - self.0))
    }
    /// The first cell under a leaf.
    fn first(self, leaf: Key) -> Key {
        leaf.map(|v| v << (4 - self.0))
    }
    /// The tile of a leaf.
    pub fn host(self, leaf: Key) -> Key {
        leaf.map(|v| v >> self.0)
    }
    /// The first cell under a leaf, counted from the corner of its tile.
    pub fn corner(self, leaf: Key) -> [usize; 2] {
        leaf.map(|v| (v & ((1 << self.0) - 1)) as usize * self.across())
    }
    /// The finer cells of the `k`th covered cell, x first.
    fn below(self, k: usize) -> impl Iterator<Item = usize> + Clone {
        let side = 1 << self.0;
        let start = (k % self.across()) * side + (k / self.across()) * side * SIDE;
        (0..side * side).map(move |j| start + j % side + SIDE * (j / side))
    }
    /// The mean of the finer cells of the `k`th covered cell.
    fn mean(self, cells: &[GroundCell], k: usize) -> GroundCell {
        let mut below = self.below(k).map(|i| &cells[i]);
        if self.0 == 1 {
            return crate::ground::restrict_four(
                std::array::from_fn(|_| below.next().expect("two by two")),
                self.pitch(),
            );
        }
        merge(&below.copied().collect::<Vec<_>>(), self.pitch())
    }
    /// Change the finer cells of the `k`th covered cell as that one changed.
    fn follow(self, cells: &mut [GroundCell], k: usize, now: &GroundCell, was: &GroundCell) {
        let mut below = self.below(k);
        if self.0 == 1 {
            let four: [usize; 4] = std::array::from_fn(|_| below.next().expect("two by two"));
            let four = cells
                .get_disjoint_mut(four)
                .expect("four cells of one leaf");
            return spread_four(four, self.pitch(), now, was, Gain::Even);
        }
        let mut group: Vec<_> = below.clone().map(|i| cells[i]).collect();
        spread(&mut group, self.pitch(), now, was, Gain::Even);
        below.zip(group).for_each(|(i, c)| cells[i] = c);
    }
    /// The finer cells under the `k`th cell of a leaf, with their places in it, as this
    /// cell, those beside it (at -X, +X, -Z and +Z) and the record of the leaf have them.
    pub fn unfold(
        self,
        shape: Option<&Relief>,
        k: usize,
        cell: &GroundCell,
        beside: [&GroundCell; 4],
    ) -> impl Iterator<Item = (usize, GroundCell)> {
        let mut fold = Fold::default();
        self.unfold_in(&mut fold, shape, k, cell, beside);
        self.below(k).zip(fold.group)
    }
    /// The same into a room that serves for one square after the other.
    fn unfold_in(
        self,
        fold: &mut Fold,
        shape: Option<&Relief>,
        k: usize,
        cell: &GroundCell,
        beside: [&GroundCell; 4],
    ) {
        prolong(self, cell, beside, fold);
        let group = &mut fold.group;
        if let Some(shape) = shape {
            self.below(k)
                .zip(group.iter_mut())
                .for_each(|(i, c)| shape.press(i, c));
            let before = merge(group, self.pitch());
            spread(group, self.pitch(), cell, &before, Gain::Level);
        }
    }
    /// The covered cell over a finer one.
    pub fn over(self, cell: usize) -> usize {
        ((cell % SIDE) >> self.0) + self.across() * ((cell / SIDE) >> self.0)
    }
    /// The place of the `k`th covered cell in the tile of a leaf.
    pub fn above(self, leaf: Key, k: usize) -> usize {
        let corner = self.corner(leaf);
        corner[0] + k % self.across() + SIDE * (corner[1] + k / self.across())
    }
    /// The leaves that touch a rectangle, given by its centre, its half
    /// extents and the horizontal unit vector along the second of them.
    pub fn under(self, p: Location, half: [f64; 2], along: [f64; 2]) -> impl Iterator<Item = Key> {
        let [x, z] = along.map(f64::abs);
        let reach = [half[0] * z + half[1] * x, half[0] * x + half[1] * z];
        let [lo, hi] =
            [-1., 1.].map(|s| self.leaf(p.translated([s * reach[0], 0., s * reach[1]]).cell));
        let side = self.across() as f64 * CELL;
        let far = 0.5 * side * (x + z);
        (lo[1]..=hi[1])
            .flat_map(move |z| (lo[0]..=hi[0]).map(move |x| [x, z]))
            .filter(move |&k| {
                let first = self.first(k);
                let middle =
                    Location::at_cell(first[0], first[1]).translated([0.5 * side, 0., 0.5 * side]);
                let [dx, _, dz] = middle.relative_to(p);
                let across = dx * along[1] - dz * along[0];
                let ahead = dx * along[0] + dz * along[1];
                across.abs() < half[0] + far && ahead.abs() < half[1] + far
            })
    }
}

/// One cell of either size.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Spot {
    /// Index among the tiles, followed by the leaves.
    pub sheet: usize,
    pub cell: usize,
}

impl Patch {
    fn new_leaf(key: Key, split: Split, data: Vec<GroundCell>, above: Vec<GroundCell>) -> Self {
        let mut t = Self::blank(key, data);
        t.split = Some(split);
        t.above = above;
        t
    }
    /// Between large cells a slope that stands can have a step that does not.
    /// Wake the finer cells on both sides of each.
    fn wake_steps(&mut self, split: Split) {
        let (pitch, across) = (self.spacing(), split.across());
        let above = |i: usize| ((i % SIDE) >> split.0) + across * ((i / SIDE) >> split.0);
        for i in 0..N {
            for (j, inside) in [(i + 1, i % SIDE + 1 < SIDE), (i + SIDE, i + SIDE < N)] {
                if !inside || above(i) == above(j) {
                    continue;
                }
                let step =
                    |a: &GroundCell, b: &GroundCell| (a.env.water.bed - b.env.water.bed).abs();
                let steep = step(&self.data[i], &self.data[j]) / pitch;
                if steep < STANDS
                    || steep < 1.1 * step(&self.above[above(i)], &self.above[above(j)]) / CELL
                {
                    continue;
                }
                for i in [i, j] {
                    if self.data[i].layer.loose_depth() > 0. || self.data[i].env.snow_swe > 0. {
                        self.disturb(i);
                    }
                }
            }
        }
    }
    /// Take over what changed in the cells above, which lie in `tile`.
    fn follow(&mut self, tile: &Self, split: Split, serial: u64) {
        // What a body takes up of a cell it takes up of each part of it.
        self.stands.clear();
        if !tile.stands.is_empty() {
            self.stands.resize(self.data.len(), 0.);
            for k in 0..split.count() {
                let up = tile.stands[split.above(self.key, k)];
                split.below(k).for_each(|i| self.stands[i] = up);
            }
        }
        if self.heard == tile.edits || self.heard_direct == tile.direct_edits() {
            let quiet = !tile.moves()
                || (0..split.count()).all(|k| {
                    let j = split.above(self.key, k);
                    !tile.released[j] && !tile.snow_released[j] && tile.rubble.runs(j) == 0.
                });
            if quiet {
                self.heard = tile.edits;
                self.heard_direct = tile.direct_edits();
                return;
            }
        }
        #[cfg(test)]
        FOLLOW_SCANS.with(|c| c.set(c.get() + 1));
        let mut changed = CellMask::default();
        for k in 0..split.count() {
            let j = split.above(self.key, k);
            let now = &tile.data[j];
            let pushed = now.layer.velocity != self.above[k].layer.velocity;
            if *now != self.above[k] {
                split.follow(&mut self.data, k, now, &self.above[k]);
                split.below(k).for_each(|i| changed.mark(i));
                self.above[k] = *now;
            }
            self.follow_rubble(tile, j, pushed, split.below(k));
            if tile.released[j] {
                split.below(k).for_each(|i| self.disturb(i));
            }
            if tile.snow_released[j] {
                split.below(k).for_each(|i| self.disturb_snow(i));
            }
        }
        if changed.any() {
            self.wet = self.data.iter().any(|c| c.env.water.depth > 0.);
            let mine = self.dirty;
            self.touch_cells(serial, changed);
            self.dirty = mine;
        }
        self.heard = tile.edits;
        self.heard_direct = tile.direct_edits();
    }
    /// Take the mean of each square of its cells that changed since the last time into
    /// `above`. Tells which squares those are, and of which the mean is another now.
    fn means(&mut self, split: Split) -> Option<[CellMask; 2]> {
        let changed = std::mem::take(&mut self.dirty);
        if !changed.any() {
            return None;
        }
        let [mut hit, mut moved] = [CellMask::default(); 2];
        changed.iter().for_each(|i| hit.mark(split.over(i)));
        for k in hit.iter() {
            let mean = split.mean(&self.data, k);
            if mean != self.above[k] {
                self.above[k] = mean;
                moved.mark(k);
            }
        }
        Some([hit, moved])
    }
    /// Whether anything in it still moves.
    pub fn moves(&self) -> bool {
        self.soil_active || self.snow_active
    }
}

impl Atlas {
    /// Tiles and leaves in one row, as the graph of faces numbers them.
    #[inline]
    pub fn sheet(&self, k: usize) -> &Patch {
        self.patches
            .get(k)
            .unwrap_or_else(|| &self.leaves[k - self.patches.len()])
    }
    #[inline]
    pub fn sheet_mut(&mut self, k: usize) -> &mut Patch {
        let n = self.patches.len();
        if k < n {
            &mut self.patches[k]
        } else {
            &mut self.leaves[k - n]
        }
    }
    /// The finest cell that is there, by the address of a finer cell.
    #[inline]
    pub fn spot(&self, k: Key) -> Option<Spot> {
        if let Some(&i) = self.leaf_ids.get(&k.map(|v| v >> 4)) {
            return Some(Spot {
                sheet: self.patches.len() + i,
                cell: (k[0] & 15) as usize + SIDE * (k[1] & 15) as usize,
            });
        }
        self.index(self.split.cell(k))
            .map(|(sheet, cell)| Spot { sheet, cell })
    }
    /// The cell of this address in a grid of either pitch.
    pub fn spot_in(&self, grid: Split, k: Key) -> Option<Spot> {
        if grid.0 > 0 {
            return self.spot(k);
        }
        self.index(k).map(|(sheet, cell)| Spot { sheet, cell })
    }
    /// The finest cell at a place, ready to be changed. [`Self::close`] it.
    pub fn open(&mut self, p: Location) -> Option<Spot> {
        let spot = self.spot(self.split.at(p))?;
        if let Some(i) = spot.sheet.checked_sub(self.patches.len()) {
            self.hand_down(i);
        }
        Some(spot)
    }
    /// Show what changed in a sheet to whoever reads the cells above.
    pub fn close(&mut self, sheet: usize) {
        if let Some(i) = sheet.checked_sub(self.patches.len()) {
            self.hand_up(i);
        }
    }

    /// Resolve these leaves, side by side. Returns how many are new.
    pub fn refine(&mut self, keys: impl IntoIterator<Item = Key>) -> usize {
        let mut fresh: Vec<_> = keys
            .into_iter()
            .filter(|k| !self.leaf_ids.contains_key(k))
            // There is nothing outside the walls of a box.
            .filter(|&k| self.site.walls().is_none() || self.ids.contains_key(&self.split.host(k)))
            .map(|k| (k, None))
            .collect();
        if fresh.is_empty() || self.split.0 == 0 {
            return 0;
        }
        fresh.sort_unstable_by_key(|f| f.0);
        fresh.dedup_by_key(|f| f.0);
        for (k, _) in &fresh {
            let host = self.split.host(*k);
            let there = self
                .ids
                .get(&host)
                .is_some_and(|&t| self.patches[t].active && self.patches[t].level == 0);
            if !there {
                if self.outside.is_some() {
                    self.note_outside();
                    return 0;
                }
                self.ensure(host, 0);
                self.replan = true;
            }
        }
        let map = &*self;
        if self.outside.is_some() {
            for (key, made) in &mut fresh {
                *made = Some(map.make_leaf(*key));
            }
        } else {
            crate::workers::each(&mut fresh, 1, |_, (key, made)| {
                *made = Some(map.make_leaf(*key))
            });
        }
        let count = fresh.len();
        for (_, made) in fresh {
            self.seat(made.expect("a leaf was made for each key"));
        }
        count
    }
    /// Let a leaf take the place of the cells under it.
    fn seat(&mut self, leaf: Patch) {
        let t = self.ids[&self.split.host(leaf.key)];
        let mut shown = CellMask::default();
        for k in 0..self.split.count() {
            shown.mark(self.split.above(leaf.key, k));
        }
        self.patches[t].covered.extend(shown);
        self.patches[t].look_again(self.serial, shown);
        self.patches[t].hosts |= leaf.moves();
        self.leaf_ids.insert(leaf.key, self.leaves.len());
        self.leaves.push(leaf);
        self.weave += 1;
    }
    /// The finer cells of a place as the cells around it and the record of
    /// its shape have them.
    pub(super) fn make_leaf(&self, key: Key) -> Patch {
        let (first, across) = (self.split.first(key), self.split.across());
        let above = (0..across * across)
            .map(|k| self.full(add(first, (k % across) as i128, (k / across) as i128)))
            .collect();
        let mut leaf = Patch::new_leaf(key, self.split, self.unfold(key), above);
        leaf.stamp = self.serial;
        let host = &self.patches[self.ids[&self.split.host(key)]];
        leaf.heard = host.edits;
        leaf.heard_direct = host.direct_edits();
        // A tile of another level has other cells, and its soil has lain for long.
        if host.level == 0 {
            let cells = (0..self.split.count())
                .flat_map(|k| self.split.below(k).map(move |i| (k, i)))
                .map(|(k, i)| [self.split.above(key, k), i]);
            leaf.rubble.grows_from(&host.rubble, cells);
        }
        leaf.wake_steps(self.split);
        leaf
    }
    /// As [`Self::make_leaf`], for someone who only looks.
    pub fn unfold(&self, key: Key) -> Vec<GroundCell> {
        self.unfold_with(key, self.reliefs.get(&key).map(|r| &**r))
    }
    /// The wanted of four finer cells in a square, as [`Self::unfold`] has them. It
    /// works out the cells above those alone, one to four of the 64 of a leaf.
    pub(super) fn unfold_four(
        &self,
        near: [Key; 4],
        mut wanted: [bool; 4],
        out: &mut [GroundCell; 4],
    ) {
        let split = self.split;
        let above = near.map(|k| split.cell(k));
        let mut fold = Fold::default();
        for i in 0..4 {
            if !wanted[i] {
                continue;
            }
            let [cell, w, e, n, s] = [[0, 0], [-1, 0], [1, 0], [0, -1], [0, 1]]
                .map(|[x, z]| self.full(add(above[i], x, z)));
            let shape = self.reliefs.get(&near[i].map(|v| v >> 4));
            let k = split.over(super::local(near[i]));
            split.unfold_in(&mut fold, shape.map(|r| &**r), k, &cell, [&w, &e, &n, &s]);
            #[cfg(test)]
            UNFOLDED.with(|n| n.set(n.get() + 1));
            for j in i..4 {
                if wanted[j] && above[j] == above[i] {
                    let at = super::local(near[j]);
                    let nth = split.below(k).position(|b| b == at);
                    out[j] = fold.group[nth.expect("a finer cell lies in the one above")];
                    wanted[j] = false;
                }
            }
        }
    }
    #[cfg(feature = "store")]
    pub(super) fn snapshot_shape(&self, t: &Patch) -> Slope {
        let home = self.split.host(t.key);
        let host = self
            .ids
            .get(&home)
            .map(|&i| &self.patches[i])
            .filter(|p| p.active && p.level == 0)
            .map(|p| p.data.clone());
        let width = self.split.across();
        let mut border = Vec::with_capacity(if host.is_some() {
            4 * (width + 1)
        } else {
            (width + 2).pow(2)
        });
        for c in self.split.ring(t.key) {
            if host.is_none() || super::tile(c) != home {
                border.push(self.full(c));
            }
        }
        Slope {
            split: self.split,
            data: t.data.clone(),
            host,
            border,
        }
    }
    fn around_leaf(&self, key: Key) -> Vec<GroundCell> {
        self.split.ring(key).map(|c| self.full(c)).collect()
    }
    fn unfold_with(&self, key: Key, shape: Option<&Relief>) -> Vec<GroundCell> {
        self.split.surface_from_ring(&self.around_leaf(key), shape)
    }
    /// Give a box finer cells everywhere, with the ground of the project at
    /// each of them.
    pub(super) fn split_all(&mut self) {
        let split = self.split;
        for t in 0..self.patches.len() {
            let key = self.patches[t].key;
            for z in 0..1 << split.0 {
                for x in 0..1 << split.0 {
                    let leaf = [(key[0] << split.0) + x, (key[1] << split.0) + z];
                    let data: Vec<_> = (0..N)
                        .map(|i| {
                            [
                                (leaf[0] << 4) + (i % SIDE) as i128,
                                (leaf[1] << 4) + (i / SIDE) as i128,
                            ]
                        })
                        .map(|k| self.site.place(split.centre(k)))
                        .collect();
                    let above: Vec<_> = (0..split.count())
                        .map(|k| {
                            merge(
                                &split.below(k).map(|i| data[i]).collect::<Vec<_>>(),
                                split.pitch(),
                            )
                        })
                        .collect();
                    for (k, c) in above.iter().enumerate() {
                        self.patches[t].data[split.above(leaf, k)] = *c;
                    }
                    self.seat(Patch::new_leaf(leaf, split, data, above));
                }
            }
            let t = &mut self.patches[t];
            t.baseline = crate::Inventory::from_cells(&t.data, CELL * CELL);
        }
    }

    /// Bring the leaves up to date with what anybody could see happen to the
    /// cells above. The rest, like water that sinks in the ground, waits until
    /// something else happens there.
    pub fn hand_all_down(&mut self) {
        self.hand_most_down(|_| true);
    }
    /// The same at the end of a tick. From 40 m on a tile has its turn in every other
    /// tick, and from 80 m on in every fourth, so that ripples show a moment late there.
    /// Whoever uses a leaf before brings it up to date.
    pub fn hand_down_in_turn(&mut self) {
        let serial = self.serial;
        self.hand_most_down(|tile| {
            let every = 1 << (tile.far as u64).clamp(1, 4).ilog2();
            serial % every == (tile.key[0] + tile.key[1]).rem_euclid(i128::from(every)) as u64
        });
    }
    fn hand_most_down(&mut self, has_turn: impl Fn(&Patch) -> bool) {
        let across = 1 << self.split.0;
        let mut wanted = vec![false; self.leaves.len()];
        for tile in &mut self.patches {
            let moves = tile.moves();
            if !moves && tile.covered.any() && !has_turn(tile) {
                continue;
            }
            let news = std::mem::take(&mut tile.news);
            if !tile.covered.any() || !(moves || news.meets(tile.covered)) {
                continue;
            }
            for n in 0..across * across {
                let leaf = [
                    (tile.key[0] << self.split.0) + n % across,
                    (tile.key[1] << self.split.0) + n / across,
                ];
                let Some(&i) = self.leaf_ids.get(&leaf) else {
                    continue;
                };
                let above = &self.leaves[i].above;
                let shows = |k: usize| {
                    let j = self.split.above(leaf, k);
                    let loose = moves && (tile.released[j] || tile.snow_released[j]);
                    loose || news.contains(j) && !alike(&tile.data[j], &above[k], tile.far)
                };
                wanted[i] = (0..self.split.count()).any(shows);
            }
        }
        self.hand_these_down(&wanted);
    }
    /// Leaves that a slide may reach in this tick, up to date with the cells
    /// above: those that move, with their neighbours, and all near a tile
    /// whose own cells move. None if nothing moves.
    pub fn live(&mut self) -> Vec<usize> {
        if self.leaves.is_empty() {
            return Vec::new();
        }
        let around =
            |[x, z]: Key| (-1..=1).flat_map(move |dz| (-1..=1).map(move |dx| [x + dx, z + dz]));
        let square = |k: Key| around(k).map(|k| (k, ()));
        let hot: KeyMap<()> = self
            .patches
            .iter()
            .filter(|t| t.moves())
            .flat_map(|t| square(t.key))
            .collect();
        let near: KeyMap<()> = self
            .leaves
            .iter()
            .filter(|l| l.moves())
            .flat_map(|l| square(l.key))
            .collect();
        if near.is_empty() && hot.is_empty() {
            return Vec::new();
        }
        let reached =
            |l: &Patch| near.contains_key(&l.key) || hot.contains_key(&self.split.host(l.key));
        let mut live: Vec<_> = (0..self.leaves.len())
            .filter(|&i| reached(&self.leaves[i]))
            .collect();
        live.sort_unstable_by_key(|&i| self.leaves[i].key);
        let mut wanted = vec![false; self.leaves.len()];
        live.iter().for_each(|&i| wanted[i] = true);
        self.hand_these_down(&wanted);
        live
    }
    fn hand_these_down(&mut self, wanted: &[bool]) {
        if !wanted.contains(&true) {
            return;
        }
        let Self {
            leaves,
            patches,
            ids,
            split,
            serial,
            ..
        } = self;
        crate::workers::each(leaves, 4, |i, leaf| {
            if wanted[i] {
                leaf.follow(&patches[ids[&split.host(leaf.key)]], *split, *serial);
            }
        });
        (0..wanted.len())
            .filter(|&i| wanted[i])
            .for_each(|i| self.let_go(i));
    }
    /// Bring a leaf up to date with what happened to the cells above it.
    pub fn hand_down(&mut self, i: usize) {
        let t = self.ids[&self.split.host(self.leaves[i].key)];
        self.leaves[i].follow(&self.patches[t], self.split, self.serial);
        self.let_go(i);
    }
    /// What was released in the cells above goes on in the leaf alone.
    fn let_go(&mut self, i: usize) {
        let leaf = &self.leaves[i];
        let t = &mut self.patches[self.ids[&self.split.host(leaf.key)]];
        // A picture has shown what the leaf took over, up to rounding.
        if super::tells_all() && leaf.stamp == self.serial {
            let mut cells = CellMask::default();
            (0..self.split.count()).for_each(|k| cells.mark(self.split.above(leaf.key, k)));
            t.look_again(self.serial, cells);
        }
        if !t.moves() {
            return;
        }
        for k in 0..self.split.count() {
            let j = self.split.above(leaf.key, k);
            t.hosts |= t.released[j] || t.snow_released[j];
            (t.released[j], t.snow_released[j]) = (false, false);
            t.rubble.stop(j);
        }
        t.soil_active &= t.released.contains(&true);
        t.snow_active &= t.snow_released.contains(&true);
    }
    /// A cell of a leaf with all that happened to the cell above it. Snow melts and
    /// water sinks there, and the leaf itself takes that over in the next tick.
    pub fn leaf_cell(&self, i: usize, cell: usize) -> GroundCell {
        let (leaf, split) = (&self.leaves[i], self.split);
        let tile = &self.patches[self.ids[&split.host(leaf.key)]];
        if leaf.heard == tile.edits || leaf.heard_direct == tile.direct_edits() {
            return leaf.data[cell];
        }
        let k = split.over(cell);
        let (now, was) = (&tile.data[split.above(leaf.key, k)], &leaf.above[k]);
        if now == was {
            return leaf.data[cell];
        }
        if split.0 == 1 {
            let mut below = split.below(k);
            let idx: [usize; 4] = std::array::from_fn(|_| below.next().expect("two by two"));
            let mut group = idx.map(|j| leaf.data[j]);
            spread(&mut group, split.pitch(), now, was, Gain::Even);
            return group[idx.iter().position(|&j| j == cell).expect("under cell")];
        }
        let mut group: Vec<_> = split.below(k).map(|j| leaf.data[j]).collect();
        spread(&mut group, split.pitch(), now, was, Gain::Even);
        split
            .below(k)
            .zip(group)
            .find(|c| c.0 == cell)
            .expect("it lies under that one")
            .1
    }
    /// Give the cells above every leaf the mean of what changed in it.
    pub fn hand_all_up(&mut self) {
        if !self.leaves.iter().any(|l| l.dirty.any() || l.moves()) {
            return;
        }
        let mut means = vec![None; self.leaves.len()];
        let split = self.split;
        crate::workers::zip(&mut self.leaves, &mut means, |leaf, out| {
            *out = leaf.means(split)
        });
        for (i, means) in means.into_iter().enumerate() {
            self.take_up(i, means);
        }
    }
    /// Give the cells above a leaf the mean of what changed in it.
    pub fn hand_up(&mut self, i: usize) {
        let means = self.leaves[i].means(self.split);
        self.take_up(i, means);
    }
    fn take_up(&mut self, i: usize, means: Option<[CellMask; 2]>) {
        let (leaf, split) = (&mut self.leaves[i], self.split);
        let moves = leaf.moves();
        if means.is_none() && !moves {
            return;
        }
        let t = &mut self.patches[self.ids[&split.host(leaf.key)]];
        t.hosts |= moves;
        let Some([hit, moved]) = means else { return };
        let mut touched = CellMask::default();
        // A picture shows the shape as well, also where the mean stays.
        hit.iter()
            .for_each(|k| touched.mark(split.above(leaf.key, k)));
        for k in moved.iter() {
            let mean = leaf.above[k];
            t.data[split.above(leaf.key, k)] = mean;
            t.wet |= mean.env.water.depth > 0.;
        }
        let known = leaf.heard == t.edits || leaf.heard_direct == t.direct_edits();
        let before = t.edits;
        t.touch_cells(self.serial, touched);
        t.leaf_edits += t.edits - before;
        if known {
            leaf.heard = t.edits;
            leaf.heard_direct = t.direct_edits();
        }
        self.replan |= t.awake <= 0.;
        t.awake = t.awake.max(1.);
        // Water in the ground sinks and flows in the cells above.
        t.seeping |= std::mem::take(&mut leaf.seeping);
    }
    /// The top of a cell of a tile has come loose, down to a depth in m. Finer cells
    /// that lie there slide in its place.
    pub fn loosen(&mut self, tile: usize, cell: usize, depth: f64) {
        let t = &mut self.patches[tile];
        if !t.covered.contains(cell) {
            return t.loosen(cell, depth);
        }
        let split = self.split;
        let leaf = split.leaf(add(
            t.key.map(|k| k * SIDE as i128),
            (cell % SIDE) as i128,
            (cell / SIDE) as i128,
        ));
        let i = self.leaf_ids[&leaf];
        self.hand_down(i);
        let k = (0..split.count())
            .find(|&k| split.above(leaf, k) == cell)
            .expect("the leaf covers the cell");
        for j in split.below(k) {
            self.leaves[i].loosen(j, depth);
        }
        self.patches[tile].hosts = true;
    }
    /// The cells of its tile that have a finer one which a test holds for.
    pub fn cells_above(&self, leaf: usize, test: impl Fn(&Patch, usize) -> bool) -> CellMask {
        let (l, split) = (&self.leaves[leaf], self.split);
        let mut hit = CellMask::default();
        (0..split.count())
            .filter(|&k| split.below(k).any(|i| test(l, i)))
            .for_each(|k| hit.mark(split.above(l.key, k)));
        hit
    }
    /// Put a leaf away. Its mass is in the cells above already. What only the
    /// finer cells show stays as a record.
    fn retire_leaf(&mut self, i: usize) {
        self.hand_down(i);
        let leaf = self.leaves.swap_remove(i);
        self.leaf_ids.remove(&leaf.key);
        if i < self.leaves.len() {
            self.leaf_ids.insert(self.leaves[i].key, i);
        }
        self.weave += 1;
        let t = self.ids[&self.split.host(leaf.key)];
        let mut shown = CellMask::default();
        for k in 0..self.split.count() {
            self.patches[t].covered.clear(self.split.above(leaf.key, k));
            shown.mark(self.split.above(leaf.key, k));
        }
        self.patches[t].look_again(self.serial, shown);
        if self.patches[t].level == 0 {
            let split = self.split;
            let cells = (0..split.count())
                .flat_map(|k| split.below(k).map(move |i| (k, i)))
                .map(|(k, i)| [i, split.above(leaf.key, k)]);
            self.patches[t].rubble.grows_from(&leaf.rubble, cells);
        }
        self.reliefs.remove(&leaf.key);
        let smooth = self.unfold(leaf.key);
        if let Some(shape) = Relief::of(&leaf.data, &smooth) {
            self.reliefs.insert(leaf.key, Arc::new(shape));
        }
    }
    /// Put away the leaves of every tile that `stays` does not name.
    pub(super) fn retire_leaves(&mut self, stays: impl Fn(usize) -> bool) {
        for i in (0..self.leaves.len()).rev() {
            if !stays(self.ids[&self.split.host(self.leaves[i].key)]) {
                debug_assert!(!self.leaves[i].moves());
                self.retire_leaf(i);
            }
        }
    }
    /// Resolve the ground just ahead of a slide that is about to leave its
    /// leaf, so that it goes on at the same resolution.
    pub fn follow(&mut self) {
        let moving = self.leaves.iter().filter(|l| l.moves()).count();
        if moving == 0 || moving > MOST_MOVING {
            return;
        }
        let mut ahead = Vec::new();
        for leaf in self.leaves.iter().filter(|l| l.moves()) {
            let loose = |x: usize, z: usize| {
                let i = x + SIDE * z;
                leaf.released[i] || leaf.snow_released[i]
            };
            let near = |along: &dyn Fn(usize, usize) -> bool| {
                (0..SIDE).any(|a| (0..EDGE).any(|b| along(a, b)))
            };
            let sides = [
                ([-1, 0], near(&|a, b| loose(b, a))),
                ([1, 0], near(&|a, b| loose(SIDE - 1 - b, a))),
                ([0, -1], near(&|a, b| loose(a, b))),
                ([0, 1], near(&|a, b| loose(a, SIDE - 1 - b))),
            ];
            ahead.extend(
                sides
                    .into_iter()
                    .filter(|s| s.1)
                    .map(|([x, z], _)| add(leaf.key, x, z)),
            );
        }
        self.refine(ahead);
    }
    /// Tell each tile whether something moves in its leaves.
    pub fn count_hosts(&mut self) {
        let mut hosts = vec![false; self.patches.len()];
        for leaf in self.leaves.iter().filter(|leaf| leaf.moves()) {
            hosts[self.ids[&self.split.host(leaf.key)]] = true;
        }
        for (t, now) in self.patches.iter_mut().zip(hosts) {
            self.replan |= t.hosts != now;
            t.hosts = now;
        }
    }
}

/// Whether nobody could tell two states of a cell apart. A film is all there is
/// where it lies, so it counts by how much of it there is. Water in films never
/// rests, so it only follows after half the least change that a picture shows, see
/// [`crate::view::steps`], and after 1 µm. Whether there is any counts by itself. `far`
/// from everybody a ripple may be higher before it counts, see [`crate::dynamics::faded`].
fn alike(a: &GroundCell, b: &GroundCell, far: f64) -> bool {
    let near = |a: f64, b: f64, most: f64| (a - b).abs() < most;
    let deep = |a: f64, b: f64, most: f64| a == b || near(a, b, most.min(1e-3 * b));
    let (d, e) = (&a.env, &b.env);
    let (wet, was) = (d.water.depth, e.water.depth);
    near(d.water.bed, e.water.bed, 1e-5)
        && deep(d.snow_depth, e.snow_depth, 1e-5)
        && deep(d.snow_swe, e.snow_swe, 1e-5)
        && (wet > 0.) == (was > 0.)
        && near(wet, was, (0.05 * was).clamp(1e-6, 1e-4 * far))
        && near(d.water.vx, e.water.vx, 0.02)
        && near(d.water.vz, e.water.vz, 0.02)
        && near(a.layer.moisture, b.layer.moisture, 1e-3)
        && near(a.layer.compaction, b.layer.compaction, 0.01)
}

/// The slope of a quantity across a cell from its two neighbours, per cell.
/// It never overshoots either of them.
#[inline]
pub(crate) fn slope(before: f64, here: f64, after: f64) -> f64 {
    let (a, b) = (here - before, after - here);
    if a * b <= 0. {
        return 0.;
    }
    (2. * a.abs())
        .min(2. * b.abs())
        .min(0.5 * (a + b).abs())
        .copysign(a)
}

/// Room to work out the finer cells of one cell after the other.
#[derive(Default)]
struct Fold {
    group: Vec<GroundCell>,
    shares: Vec<[f64; 4]>,
    room: Vec<f64>,
    sorted: Vec<f64>,
}
/// The finer cells of a cell between those beside it. Surfaces continue in straight
/// lines instead of steps, and the cell keeps its mean.
fn prolong(
    split: Split,
    cell: &GroundCell,
    beside: [&GroundCell; 4],
    Fold {
        group,
        shares,
        room,
        sorted,
    }: &mut Fold,
) {
    let side = 1 << split.0;
    let tops = |c: &GroundCell| {
        let soil = c.layer.height();
        [c.layer.bed, soil, soil + c.env.snow_depth]
    };
    let here = tops(cell);
    let [w, e, n, s] = beside.map(tops);
    let grade: [[f64; 2]; 3] =
        std::array::from_fn(|l| [slope(w[l], here[l], e[l]), slope(n[l], here[l], s[l])]);
    let level =
        |c: &GroundCell| (c.env.water.depth > 0.).then_some(c.env.water.bed + c.env.water.depth);
    // Still water has one level. A dry bank beside it says nothing.
    let own = level(cell).unwrap_or(0.);
    let [w, e, n, s] = beside.map(|c| level(c).unwrap_or(own));
    let tilt = [slope(w, own, e), slope(n, own, s)];
    group.clear();
    group.resize(side * side, *cell);
    let (depth, snow) = (cell.layer.depth(), cell.env.snow_depth);
    shares.clear();
    shares.extend((0..side * side).map(|j| {
        let at = [j % side, j / side].map(|v| (v as f64 + 0.5) / side as f64 - 0.5);
        let line = |g: [f64; 2]| g[0] * at[0] + g[1] * at[1];
        let [bed, soil, top] = grade.map(line);
        [
            bed,
            (depth + soil - bed).max(0.),
            (snow + top - soil).max(0.),
            line(tilt),
        ]
    }));
    let sum = |l: usize| shares.iter().map(|s| s[l]).sum::<f64>() / shares.len() as f64;
    let (soil, pack) = (sum(1), sum(2));
    for (c, [rise, d, h, _]) in group.iter_mut().zip(shares.iter().copied()) {
        c.layer.bed += rise;
        if soil > 0. {
            let share = d / soil;
            c.layer.soil = c.layer.soil.map(|v| v * share);
            c.env.pore_water *= share;
            c.env.soak *= share;
        }
        if pack > 0. {
            let share = h / pack;
            let e = &mut c.env;
            for v in [
                &mut e.snow_depth,
                &mut e.snow_swe,
                &mut e.snow_liquid,
                &mut e.snow_pressed_m,
            ] {
                *v *= share;
            }
        }
        c.sync();
    }
    let water = cell.env.water.depth;
    if water > 0. {
        room.clear();
        room.extend(
            shares
                .iter()
                .zip(&*group)
                .map(|(s, c)| own + s[3] - c.env.water.bed),
        );
        fill(room, sorted, water);
        for (c, &mut h) in group.iter_mut().zip(room) {
            let w = &mut c.env.water;
            w.cargo = w.cargo.map(|v| v * (h / water));
            w.depth = h;
            if h == 0. {
                (w.vx, w.vz) = (0., 0.);
            }
        }
    }
}

/// Water that clings to rough ground instead of running to its lowest spots,
/// in metres.
const CLINGS: f64 = 1e-4;

/// Turn the depth of each cell below any common level into depths of the wanted mean with
/// one level, wherever there is more than a film.
fn fill(room: &mut [f64], sorted: &mut Vec<f64>, mean: f64) {
    let film = mean.min(CLINGS);
    let volume = (mean - film) * room.len() as f64;
    sorted.clear();
    sorted.extend_from_slice(room);
    sorted.sort_unstable_by(|a, b| b.total_cmp(a));
    let (mut sum, mut shift) = (0., 0.);
    for (n, r) in sorted.iter().enumerate() {
        sum += r;
        let next = (volume - sum) / (n + 1) as f64;
        if n > 0 && r + next <= 0. {
            break;
        }
        shift = next;
    }
    room.iter_mut()
        .for_each(|r| *r = film + (*r + shift).max(0.));
    let error = mean * room.len() as f64 - room.iter().sum::<f64>();
    let deepest = (0..room.len())
        .max_by(|&a, &b| room[a].total_cmp(&room[b]))
        .expect("a group has cells");
    room[deepest] = (room[deepest] + error).max(0.);
}

#[cfg(feature = "store")]
impl Atlas {
    /// A leaf reads the host cell and its four neighbours. Record the
    /// provisional slope once, before installing any part of this batch.
    pub(super) fn before_detail(&self, ready: &[Key]) -> Vec<(Key, Option<Vec<GroundCell>>)> {
        self.leaves
            .iter()
            .filter_map(|leaf| {
                let key = leaf.key;
                let affected =
                    [[0, 0], [1, 0], [-1, 0], [0, 1], [0, -1]]
                        .into_iter()
                        .any(|[x, z]| {
                            ready
                                .binary_search(&self.split.host(add(key, x, z)))
                                .is_ok()
                        });
                affected.then(|| {
                    (
                        key,
                        (leaf.altered || leaf.moves()).then(|| self.unfold(key)),
                    )
                })
            })
            .collect()
    }

    /// Follow the new parent stocks, then add only the change of slope and
    /// relief. An existing local cut keeps its deviation from the preview.
    pub(super) fn restore_detail(&mut self, key: Key, previous: Option<Vec<GroundCell>>) {
        let slot = self.leaf_ids[&key];
        let host = self.ids[&self.split.host(key)];
        if let Some(mut old) = previous {
            self.hand_down(slot);
            let new = self.unfold(key);
            let leaf = &mut self.leaves[slot];
            let mut group = Vec::new();
            for k in 0..self.split.count() {
                // Compare the two shapes at the same parent mean.
                let was = self.split.mean(&old, k);
                self.split.follow(&mut old, k, &leaf.above[k], &was);
                group.clear();
                for i in self.split.below(k) {
                    let mut cell = leaf.data[i];
                    if cell == old[i] {
                        cell = new[i];
                    } else {
                        let from = Relief::lanes(&old[i]);
                        let to = Relief::lanes(&new[i]);
                        Relief::press_by(std::array::from_fn(|j| to[j] - from[j]), &mut cell);
                    }
                    group.push(cell);
                }
                let before = merge(&group, self.split.pitch());
                spread(
                    &mut group,
                    self.split.pitch(),
                    &leaf.above[k],
                    &before,
                    Gain::Level,
                );
                for (i, cell) in self.split.below(k).zip(group.drain(..)) {
                    leaf.data[i] = cell;
                }
            }
            leaf.wet = leaf.data.iter().any(|c| c.env.water.depth > 0.);
            leaf.touch(self.serial);
        } else {
            self.leaves[slot] = self.make_leaf(key);
        }
        self.patches[host].hosts |= self.leaves[slot].moves();
        self.patches[host].look_again(self.serial, CellMask::ALL);
        self.weave += 1;
    }
}

/// What the finer cells of a leaf at rest show beyond the cells above: rock
/// that was cut, depth and packing of the soil, depth and density of the snow.
/// Everything else follows from the cells above.
#[derive(serde::Serialize, serde::Deserialize)]
pub(crate) struct Relief([Option<Lane>; 5]);

#[cfg(feature = "store")]
impl Relief {
    pub(super) fn memory_bytes(&self) -> usize {
        let lanes: usize = self
            .0
            .iter()
            .flatten()
            .map(|l| match &l.values {
                Steps::Small(_) => N * std::mem::size_of::<i8>(),
                Steps::Large(_) => N * std::mem::size_of::<i16>(),
            })
            .sum();
        std::mem::size_of::<Self>() + lanes
    }
}

/// Differences in steps of a common size.
#[derive(serde::Serialize, serde::Deserialize)]
struct Lane {
    step: f32,
    values: Steps,
}
#[derive(serde::Serialize, serde::Deserialize)]
enum Steps {
    Small(#[serde(with = "crate::checkpoint::fixed")] Box<[i8; N]>),
    Large(#[serde(with = "crate::checkpoint::fixed")] Box<[i16; N]>),
}

impl Lane {
    fn of(values: impl Iterator<Item = f64> + Clone, step: f64) -> Self {
        let most = values.clone().fold(0_f64, |m, v| m.max(v.abs()));
        let mut all = values;
        let mut next = |step: f64| (all.next().expect("a value for each cell") / step).round();
        if most <= f64::from(i8::MAX) * step {
            let values = Steps::Small(Box::new(std::array::from_fn(|_| next(step) as i8)));
            return Self {
                step: step as f32,
                values,
            };
        }
        let step = step.max(most / f64::from(i16::MAX));
        let values = Steps::Large(Box::new(std::array::from_fn(|_| next(step) as i16)));
        Self {
            step: step as f32,
            values,
        }
    }
    fn at(&self, i: usize) -> f64 {
        let n = match &self.values {
            Steps::Small(v) => f64::from(v[i]),
            Steps::Large(v) => f64::from(v[i]),
        };
        n * f64::from(self.step)
    }
}

impl Relief {
    /// Size of a step in each lane. Heights in metres, packing as a share,
    /// density in kg/m³. A difference of half a step is lost.
    const STEP: [f64; 5] = [1e-4, 1e-4, 0.01, 1e-4, 2.];

    fn lanes(c: &GroundCell) -> [f64; 5] {
        let l = &c.layer;
        [
            l.bed,
            l.loose_depth(),
            l.compaction,
            c.env.snow_depth,
            c.density(),
        ]
    }
    /// None where straight lines between the cells above show the same.
    fn of(cells: &[GroundCell], smooth: &[GroundCell]) -> Option<Self> {
        let both: Vec<_> = cells
            .iter()
            .zip(smooth)
            .map(|(a, b)| {
                let (a, b) = (Self::lanes(a), Self::lanes(b));
                std::array::from_fn::<_, 5, _>(|l| a[l] - b[l])
            })
            .collect();
        let lanes = std::array::from_fn(|l| {
            let step = Self::STEP[l];
            let shows = both.iter().any(|d| d[l].abs() > 0.5 * step);
            shows.then(|| Lane::of(both.iter().map(|d| d[l]), step))
        });
        lanes.iter().any(Option::is_some).then_some(Self(lanes))
    }
    /// Give a finer cell its own shape again.
    fn press(&self, i: usize, c: &mut GroundCell) {
        Self::press_by(
            std::array::from_fn(|l| self.0[l].as_ref().map_or(0., |v| v.at(i))),
            c,
        );
    }
    fn press_by([rock, loose, packed, snow, density]: [f64; 5], c: &mut GroundCell) {
        c.layer.bed += rock;
        // A trace that has come to lie here since has no shape of its own. Its share
        // of the old one would be endless.
        let before = c.layer.loose_depth();
        if before > 0.5 * Self::STEP[1] {
            let share = ((before + loose) / before).max(0.);
            c.layer.soil = c.layer.soil.map(|v| v * share);
            c.env.pore_water *= share;
            c.env.soak *= share;
        }
        c.layer.compaction = (c.layer.compaction + packed).clamp(0., 1.);
        let e = &mut c.env;
        if e.snow_depth > 0.5 * Self::STEP[3] && e.snow_swe > 0. {
            let old = 1000. * e.snow_swe / e.snow_depth;
            let depth = (e.snow_depth + snow).max(0.);
            let share = depth / e.snow_depth * ((old + density) / old).max(0.);
            e.snow_depth = depth;
            for v in [&mut e.snow_swe, &mut e.snow_liquid, &mut e.snow_pressed_m] {
                *v *= share;
            }
        }
        c.sync();
    }
    #[cfg(test)]
    fn bytes(&self) -> usize {
        let lane = |l: &Lane| match l.values {
            Steps::Small(_) => N,
            Steps::Large(_) => 2 * N,
        };
        size_of::<Self>() + self.0.iter().flatten().map(lane).sum::<usize>()
    }
}

/// Records by leaf.
pub(crate) type Reliefs = Shared<std::collections::BTreeMap<Key, Arc<Relief>>>;

#[cfg(test)]
thread_local! {
    static FOLLOW_SCANS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    /// Cells of 0.14 m that a look at one place has split.
    static UNFOLDED: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Contact, Domain, Material};

    fn rolling(depth: f64) -> impl Fn([f64; 2]) -> Column {
        move |[x, z]| Column {
            height: 0.3 * (0.9 * x).sin() + 0.2 * (1.3 * z).cos(),
            soil: [0.1 * depth, 0.6 * depth, 0.3 * depth, 0.],
            moisture: 0.1,
            ..Column::default()
        }
    }
    fn press(w: &mut Domain, at: Location, load: f64) {
        w.step_with(1. / 60., at, |ground, origin, dt| {
            let [x, _, z] = at.relative_to(origin);
            let bed = ground.sample(x, z);
            ground.apply(Contact {
                wheel: Some(9),
                point: [x, bed.height, z],
                normal: [0., 1., 0.],
                forward: [0.6, 0., 0.8],
                impulse: [0., -load * dt, 0.],
                normal_load: load,
                pressure: load / 0.09,
                length: 0.26,
                width: 0.34,
                hub_speed: 0.5,
                dt,
                ..Contact::default()
            });
        });
    }
    /// The sums of everything that is conserved, over the cells above and below.
    fn sums(cells: impl Iterator<Item = GroundCell>, area: f64) -> Vec<f64> {
        let mut out = vec![0.; 14];
        for c in cells {
            let (l, e) = (&c.layer, &c.env);
            let m = l.mass_per_area();
            let snow = e.snow_swe + e.snow_liquid;
            let lanes = [
                l.soil[0],
                l.soil[1],
                l.soil[2],
                l.soil[3],
                m * l.velocity[0],
                m * l.velocity[1],
                e.snow_swe,
                e.snow_depth,
                snow * e.snow_velocity[0],
                snow * e.snow_velocity[1],
                e.pore_water,
                e.water.depth,
                e.water.depth * e.water.vx,
                e.water.cargo[7],
            ];
            for (s, v) in out.iter_mut().zip(lanes) {
                *s += v * area;
            }
        }
        out
    }
    fn alike(a: &[f64], b: &[f64], what: &str) {
        for (k, (a, b)) in a.iter().zip(b).enumerate() {
            assert!(
                (a - b).abs() <= 1e-12 * a.abs().max(1e-3),
                "{what}, lane {k}: {a} became {b}"
            );
        }
    }

    #[test]
    fn a_shape_comes_back_over_what_has_become_a_trace_since() {
        // A wheel spun on snow, its leaf was put away, and later lugs and wind had
        // taken all but a trace. Then a slide asked for the finer cells again.
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.2, 0., 0.],
            snow_depth: 0.1,
            ..Column::default()
        };
        for [trace, ice] in [
            [0., 0.],
            [9e-22, 0.],
            [1e-310, 3e-311],
            [1e-12, 3e-13],
            [1e-6, 3e-7],
        ] {
            let mut w = Domain::new_empty(bed);
            let map = &mut w.bed.map;
            let leaf = map.split.leaf([3, 5]);
            map.refine([leaf]);
            let i = map.leaf_ids[&leaf];
            for (n, c) in map.leaves[i].data.iter_mut().enumerate() {
                let dent = 0.03 * (n % 3) as f64;
                c.layer.soil[1] -= dent;
                c.env.snow_depth -= dent;
                c.env.snow_swe *= 0.5 + 0.5 * (n % 2) as f64;
                c.sync();
            }
            map.leaves[i].dirty = CellMask::ALL;
            map.hand_up(i);
            map.retire_leaf(i);
            assert!(map.reliefs.contains_key(&leaf));
            let t = map.ids[&map.split.host(leaf)];
            for c in (&mut map.patches[t].data).into_iter() {
                c.layer.soil = [0., trace, 0., 0.];
                (c.env.snow_depth, c.env.snow_swe) = (trace, ice);
                c.env.snow_pressed_m = 0.;
                c.sync();
            }
            let above = sums(map.patches[t].data.iter().copied(), CELL * CELL);
            let finer = map.unfold(leaf);
            assert!(
                finer
                    .iter()
                    .all(|c| c.env.snow_swe.is_finite() && c.layer.height().is_finite()),
                "{trace:e}"
            );
            // Its 64 cells are a quarter of the tile.
            let below = sums(finer.into_iter(), map.split.pitch().powi(2));
            alike(
                &above.iter().map(|v| v / 4.).collect::<Vec<_>>(),
                &below,
                "after a trace",
            );
        }
    }

    /// Somebody who looks along a line asks for nothing but heights. They are those of a whole
    /// look to the last bit: on large cells and finer ones, on tracks that are there or were
    /// put away, in water, and where no tile is.
    #[test]
    fn a_height_alone_is_that_of_a_whole_look() {
        let wet = |[x, z]: [f64; 2]| Column {
            water_level: Some(0.05),
            ..rolling(0.5)([x, z])
        };
        let mut w = Domain::new_empty(wet);
        for i in 0..40 {
            press(&mut w, Location::new(0.03 * i as f64, 0., 0.4), 4000.);
        }
        let blends = || super::super::BLENDS.with(|n| n.get());
        let mut kinds = [0; 3];
        for away in [false, true] {
            let map = &mut w.bed.map;
            if away {
                assert!(!map.leaves.is_empty());
                while !map.leaves.is_empty() {
                    map.retire_leaf(0);
                }
                assert!(!map.reliefs.is_empty());
            }
            for n in 0..6000 {
                let [x, z] = [n % 100, n / 100].map(|v| 0.037 * f64::from(v) - 0.9);
                let mut at = Location::new(x, 1., z);
                if n % 7 == 0 {
                    (at.local[0], at.local[2]) = (0.5 * CELL, 0.5 * CELL);
                }
                if n % 11 == 0 {
                    at = at.translated([300., 0., -200.]);
                }
                let s = map.look(at);
                let before = blends();
                let [height, water] = map.surface(at);
                let centre = at.local[0] == 0.5 * CELL && at.local[2] == 0.5 * CELL;
                assert!(blends() == before || centre, "{at:?} mixed it all");
                assert_eq!(height.to_bits(), s.height.to_bits(), "{at:?}");
                assert_eq!(water.to_bits(), s.water.to_bits(), "{at:?}");
                kinds[0] += usize::from(s.water > 0.);
                kinds[1] += usize::from(map.finest(at, |_, _, _, _| ()).is_some());
                kinds[2] += usize::from(!map.ids.contains_key(&super::super::tile(at.cell)));
            }
        }
        assert!(kinds.iter().all(|&n| n > 100), "{kinds:?}");
    }

    /// Somebody who asks for one place beside an old track needs four finer cells at
    /// most, and the same numbers as if the whole leaf were unfolded.
    #[test]
    fn a_look_at_an_old_track_splits_only_the_cells_around_it() {
        let mut w = Domain::new_empty(rolling(0.5));
        let map = &mut w.bed.map;
        for bits in 1..=2 {
            map.split = Split(bits);
            // Three leaves in a corner. The fourth is coarse ground.
            let keys = [[0, 0], [1, 0], [0, 1]];
            for key in keys {
                let first = map.split.first(key);
                map.refine([key]);
                let i = map.leaf_ids[&key];
                for (n, c) in map.leaves[i].data.iter_mut().enumerate() {
                    c.layer.soil[1] -= 0.02 * ((n * 7 + first[0] as usize) % 5) as f64;
                    c.sync();
                }
                map.leaves[i].dirty = CellMask::ALL;
                map.hand_up(i);
            }
            while !map.leaves.is_empty() {
                map.retire_leaf(0);
            }
            assert!(keys.iter().all(|k| map.reliefs.contains_key(k)));
            let whole: KeyMap<_> = keys.iter().map(|&k| (k, map.unfold(k))).collect();
            let side = 2 * SIDE as i128;
            for n in 0..side * side {
                let k = [n % side, n / side];
                let near = [k, add(k, 1, 0), add(k, 0, 1), add(k, 1, 1)];
                let wanted = near.map(|k| whole.contains_key(&k.map(|v| v >> 4)));
                let mut four = [GroundCell::default(); 4];
                let before = UNFOLDED.with(|n| n.get());
                map.unfold_four(near, wanted, &mut four);
                let split = UNFOLDED.with(|n| n.get()) - before;
                let above: std::collections::BTreeSet<_> = (0..4)
                    .filter(|&i| wanted[i])
                    .map(|i| map.split.cell(near[i]))
                    .collect();
                assert_eq!(split, above.len(), "{k:?}");
                for i in (0..4).filter(|&i| wanted[i]) {
                    let leaf = near[i].map(|v| v >> 4);
                    assert_eq!(four[i], whole[&leaf][super::super::local(near[i])], "{k:?}");
                }
                // And nobody asks for more than that on the way through the door.
                let before = UNFOLDED.with(|n| n.get());
                let at = map.split.centre(k).translated([0.01, 0., 0.01]);
                map.look(at);
                assert!(UNFOLDED.with(|n| n.get()) - before <= 4, "{k:?}");
            }
            map.reliefs = Default::default();
        }
    }

    #[cfg(feature = "store")]
    #[test]
    fn a_frozen_slope_keeps_the_neighbours_of_each_leaf() {
        let mut world = Domain::new_empty(rolling(0.5));
        let map = &mut world.bed.map;
        for bits in 1..=Split::FINEST {
            map.split = Split(bits);
            for key in [[-1, -1], [0, 0], [1, 0], [1, 1]] {
                let leaf = map.make_leaf(key);
                let expected = map.around_leaf(key);
                let slope = map.snapshot_shape(&leaf);
                assert!(slope.border.len() < expected.len());
                let tile = map.ids[&map.split.host(key)];
                map.patches[tile].data[map.split.above(key, 0)].layer.bed += 1.;
                assert_eq!(slope.around(key), expected);
            }
        }
    }

    #[test]
    fn finer_cells_continue_a_slope_and_keep_the_mean() {
        for bits in 1..=Split::FINEST {
            let mut w = Domain::new_empty(rolling(0.5));
            let map = &mut w.bed.map;
            map.split = Split(bits);
            // Snow, water and motion on some of it.
            for t in &mut map.patches {
                for (i, c) in t.data.iter_mut().enumerate() {
                    c.layer.velocity = [0.1 * (i % 5) as f64, -0.2];
                    c.env.snow_depth = 0.05 * (i % 3) as f64;
                    c.env.snow_swe = 0.2 * c.env.snow_depth;
                    c.env.snow_velocity = [0.3, 0.1 * (i % 2) as f64];
                    c.env.water.depth = if i % 7 < 3 { 0.02 } else { 0. };
                    c.env.water.cargo[7] = 0.1 * c.env.water.depth;
                    c.env.water.vx = 0.4;
                    c.sync();
                }
            }
            let key = [1, -2];
            map.refine([key]);
            let leaf = &map.leaves[map.leaf_ids[&key]];
            let above = sums(leaf.above.iter().copied(), CELL * CELL);
            alike(
                &above,
                &sums(leaf.data.iter().copied(), leaf.area()),
                "refined",
            );
            // Back again.
            let i = map.leaf_ids[&key];
            let old = map.leaves[i].above.clone();
            map.leaves[i].dirty = CellMask([u64::MAX; 4]);
            map.hand_up(i);
            alike(
                &above,
                &sums(map.leaves[i].above.iter().copied(), CELL * CELL),
                "merged",
            );
            for (a, b) in old.iter().zip(&map.leaves[i].above) {
                assert!((a.layer.travel[1] - b.layer.travel[1]).abs() < 1e-12);
                assert!((a.layer.bed - b.layer.bed).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_smooth_hill_has_no_steps_at_the_borders_of_its_cells() {
        let mut w = Domain::new_empty(rolling(0.5));
        w.bed.map.split = Split(2);
        w.bed
            .map
            .refine((-4..4).flat_map(|x| (-4..4).map(move |z| [x, z])));
        let split = w.bed.map.split;
        let height = |x: i128, z: i128| {
            let s = w.bed.map.spot([x, z]).unwrap();
            w.bed.map.sheet(s.sheet).data[s.cell].layer.height()
        };
        let mut worst = 0_f64;
        for z in -40..40 {
            for x in -40..40 {
                let bend = height(x - 1, z) - 2. * height(x, z) + height(x + 1, z);
                worst = worst.max(bend.abs());
                let p = split.centre([x, z]);
                let [px, _, pz] = p.relative_to(Location::ZERO);
                let real = rolling(0.5)([px, pz]).height;
                assert!(
                    (height(x, z) - real).abs() < 2.5e-3,
                    "{} m for {real} m",
                    height(x, z)
                );
            }
        }
        assert!(
            worst < 1.5e-3,
            "a kink of {worst} m between the finer cells"
        );
    }

    #[test]
    fn a_change_above_reaches_the_finer_cells_and_keeps_their_shape() {
        let mut w = Domain::new_empty(rolling(0.5));
        let at = Location::new(0.2, 0., 0.2);
        for _ in 0..20 {
            press(&mut w, at, 4000.);
        }
        let map = &mut w.bed.map;
        let spot = map.open(at).unwrap();
        let i = spot.sheet - map.patches.len();
        let before = map.leaves[i].data.clone();
        let rut = before.iter().map(|c| c.layer.rut).fold(0., f64::max);
        assert!(rut > 0.005, "a rut of {rut} m");
        // Rain, a fall of sand and a bite of a shovel on the cells of 0.14 m.
        let (t, j) = map.index(at.cell).unwrap();
        for (k, change) in [0.03, -0.1].into_iter().enumerate() {
            map.serial += 1;
            let c = &mut map.patches[t].data[j];
            c.layer.soil[1] += change;
            c.env.pore_water += 0.001;
            c.env.water.depth += 0.002;
            c.sync();
            let now = *c;
            map.patches[t].touch_cell(k as u64, j);
            map.hand_down(i);
            let leaf = &map.leaves[i];
            let k0 = (0..16)
                .find(|&k| map.split.above(leaf.key, k) == j)
                .unwrap();
            let group: Vec<_> = map.split.below(k0).map(|i| leaf.data[i]).collect();
            alike(
                &sums(std::iter::once(now), CELL * CELL),
                &sums(group.iter().copied(), leaf.area()),
                &format!("change {k}"),
            );
            assert_eq!(leaf.above[k0], now);
            assert!(group.iter().all(|c| c.env.water.depth >= 0.));
        }
    }

    #[test]
    fn a_print_survives_being_put_away() {
        for snow in [0., 0.3] {
            let ground = move |at| Column {
                snow_depth: snow,
                snow_density: 120.,
                ..rolling(0.4)(at)
            };
            let mut w = Domain::new_empty(ground);
            let at = Location::new(0.31, 0., -0.2);
            for _ in 0..30 {
                press(&mut w, at, 4500.);
            }
            for _ in 0..240 {
                w.step_empty(1. / 60., at);
            }
            let stock = w.inventory();
            let look = |w: &Domain| -> Vec<_> {
                (0..1600)
                    .map(|i| {
                        at.translated([
                            0.035 * (i % 40) as f64 - 0.7,
                            0.,
                            0.035 * (i / 40) as f64 - 0.7,
                        ])
                    })
                    .map(|p| w.sample(p))
                    .map(|s| [s.height, s.compaction, s.snow_density])
                    .collect()
            };
            let before = look(&w);
            let keys: Vec<_> = w.bed.map.leaves.iter().map(|l| l.key).collect();
            assert!(!keys.is_empty());
            let far = Location::at_cell(1 << 70, 0);
            w.step_empty(1. / 60., far);
            let map = &w.bed.map;
            assert!(
                map.leaves.is_empty() && !map.reliefs.is_empty(),
                "{} records",
                map.reliefs.len()
            );
            let bytes = map.reliefs.values().map(|r| r.bytes()).max().unwrap();
            assert!(bytes < 3000, "a record of {bytes} bytes");
            assert!(map.patches.iter().all(|t| !t.covered.any()));
            // The mass is where it was.
            let kept = w.inventory();
            for (a, b) in stock.minerals_m3.iter().zip(kept.minerals_m3) {
                assert!((a - b).abs() < 1e-12);
            }
            w.step_empty(1. / 60., at);
            w.bed.map.refine(keys);
            for (a, b) in before.iter().zip(look(&w)) {
                assert!((a[0] - b[0]).abs() < 2.5e-3, "{} m became {} m", a[0], b[0]);
                assert!(
                    (a[1] - b[1]).abs() < 0.06 && (a[2] - b[2]).abs() < 12.,
                    "{a:?} became {b:?}"
                );
            }
            let again = w.inventory();
            for (a, b) in stock.minerals_m3.iter().zip(again.minerals_m3) {
                assert!((a - b).abs() < 1e-12);
            }
        }
    }

    #[test]
    fn a_bank_does_not_slide_in_where_a_body_stands() {
        use crate::Cells;
        let bank = |[x, _]: [f64; 2]| Column {
            height: if x < 0. { 0.25 } else { 0. },
            soil: [0., 0.5, 0., 0.],
            moisture: 0.,
            ..Column::default()
        };
        // Soil in the two columns beside the bank after a second.
        let run = |body: f32| {
            let mut w = Domain::new_box_of(Cells::Halved(1), bank, [[-1.5, -1.5], [1.5, 1.5]]);
            let map = &mut w.bed.map;
            let beside = |t: &Patch, i: usize| {
                (0. ..2. * CELL).contains(&t.point(i).relative_to(Location::ZERO)[0])
            };
            for t in &mut map.patches {
                t.stands = (0..t.data.len())
                    .map(|i| if beside(t, i) { body } else { 0. })
                    .collect();
                (0..t.data.len()).for_each(|i| t.disturb(i));
                t.awake = 1.;
            }
            for _ in 0..60 {
                w.step_empty(1. / 60., Location::ZERO);
            }
            let cells = w.bed.map.patches.iter().flat_map(|t| {
                (0..t.data.len())
                    .filter(|&i| beside(t, i))
                    .map(|i| t.data[i].layer.loose_depth())
            });
            let (sum, count) = cells.fold((0., 0.), |(s, n), h| (s + h, n + 1.));
            sum / count - 0.5
        };
        let (open, taken) = (run(0.), run(0.25));
        assert!(open > 0.03, "{open} m slid in where nobody stands");
        assert!(taken.abs() < 1e-3, "{taken} m slid in where a body stands");
    }

    /// A box with finer cells where a load presses, against one that has them
    /// everywhere.
    #[test]
    fn a_rut_does_not_know_how_much_around_it_is_fine() {
        use crate::Cells;
        for (material, moisture) in [
            (Material::Sand, 0.05),
            (Material::Dirt, 0.3),
            (Material::Snow, 0.),
        ] {
            let ground = move |_: [f64; 2]| {
                let mut c = Column {
                    height: 0.,
                    moisture,
                    ..Column::default()
                };
                match material {
                    Material::Snow => {
                        (c.snow_depth, c.snow_density, c.soil) = (0.3, 150., [0., 0., 0.1, 0.])
                    }
                    Material::Sand => c.soil = [0., 0.5, 0., 0.],
                    _ => c.soil = [0., 0., 0.5, 0.],
                }
                c
            };
            let run = |cells| {
                let mut w = Domain::new_box_of(cells, ground, [[-2.5, -2.5], [2.5, 2.5]]);
                for tick in 0..60 {
                    let z = -0.4 + 0.8 * f64::from(tick) / 60.;
                    press(&mut w, Location::new(0.03, 0., z), 4500.);
                }
                let rests = (0..1200).position(|_| {
                    w.step_empty(1. / 60., Location::ZERO);
                    !w.bed.map.leaves.iter().any(Patch::moves)
                });
                eprintln!("{material:?} rests after {rests:?} ticks");
                assert!(rests.is_some(), "{material:?} still moves");
                w
            };
            let (part, all) = (run(Cells::Touched), run(Cells::Halved(Split::GROUND.0)));
            assert!(part.bed.map.leaves.len() < all.bed.map.leaves.len() / 2);
            // The rut in snow is ten times as deep, and its banks cave in.
            let (level, apart) = if material == Material::Snow {
                (0.3, 6e-3)
            } else {
                (0., 2e-3)
            };
            let mut deepest = 0_f64;
            for i in 0..80 {
                let p = Location::new(-1.38 + 0.035 * f64::from(i), 0., 0.02);
                let (a, b) = (part.sample(p), all.sample(p));
                deepest = deepest.min(b.height - level);
                assert!(
                    (a.height - b.height).abs() < apart,
                    "{material:?} at {p:?}: {} and {} m",
                    a.height,
                    b.height
                );
            }
            assert!(deepest < -0.005, "{material:?}: a rut of {deepest} m");
        }
    }

    #[test]
    fn sibling_leaf_skips_follow_scan_after_other_leaf_hand_up() {
        let mut world = Domain::on_test_bed(crate::TestBed {
            material: Material::Dirt,
            depth: 0.4,
            ..Default::default()
        });
        let map = &mut world.bed.map;
        let (a, b) = ([0, 0], [1, 0]);
        map.refine([a, b]);
        let (ia, ib, host_idx) = (map.leaf_ids[&a], map.leaf_ids[&b], map.ids[&[0, 0]]);
        map.serial += 1;
        let serial = map.serial;
        map.leaves[ia].data[0].layer.soil[2] += 0.05;
        map.leaves[ia].data[0].sync();
        map.leaves[ia].touch_cell(serial, 0);
        map.hand_up(ia);
        if let Some(other) = (0..N).find(|&i| !map.patches[host_idx].covered.contains(i)) {
            map.patches[host_idx].disturb(other);
        }
        FOLLOW_SCANS.with(|c| c.set(0));
        map.hand_down(ib);
        assert_eq!(FOLLOW_SCANS.with(std::cell::Cell::get), 0);
        let target = map.split.above(b, 0);
        map.serial += 1;
        let serial = map.serial;
        map.patches[host_idx].data[target].layer.soil[2] += 0.04;
        map.patches[host_idx].data[target].sync();
        map.patches[host_idx].touch_cell(serial, target);
        FOLLOW_SCANS.with(|c| c.set(0));
        map.hand_down(ib);
        assert_eq!(FOLLOW_SCANS.with(std::cell::Cell::get), 1);
        let diff = map.split.mean(&map.leaves[ib].data, 0).layer.soil[2]
            - map.patches[host_idx].data[target].layer.soil[2];
        assert!(diff.abs() < 1e-12);
    }
}
