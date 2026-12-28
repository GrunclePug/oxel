//! The water of 16 x 16 cells and the ground below it.
use super::kernel::{
    self, CELLS, Field, Gain, Kernel, LANES, Pair, ROOM, Rows, SIDE, Slit, WALL, WIDE, own,
};
use super::lift::{Swell, Waves};
use super::ties::{From, Ties};
use super::{Body, Cargo, Cells, LONGEST, Place, REACH, SHORTEST, Turn, Water};
use crate::Standing;
use crate::relief::{Relief, SPAN};
use oxel_systems::Step;
use std::borrow::Cow;
use std::sync::Arc;

/// Water this many times as deep as the bumps under a wide cell covers them.
const COVERS: f64 = 4.;
/// Water below this depth has no long waves that a border could feed, m.
const FILM: f64 = 0.025;

/// Water that came over a border while its cell waited for its own faces, over the
/// area of the cell. Nothing waits while it is not `open`.
#[derive(serde::Serialize, serde::Deserialize)]
struct Came {
    open: bool,
    #[serde(with = "crate::flow::snapshot::array")]
    volume: [f64; CELLS],
    #[serde(with = "crate::flow::snapshot::pair")]
    push: Pair,
}

/// The state of one chunk.
///
/// Its own faces run once per step of its own, but those to a faster neighbour run
/// at the step of that one. All of them must see the same water, or each border
/// between two steps would push the way the water runs anyway, and long waves would
/// grow (Osher and Sanders 1983). So `depth` and `speed` are those of the moment
/// at which its step began, and what came since then lies beside them.
#[derive(serde::Serialize, serde::Deserialize)]
pub struct Chunk {
    pub place: Place,
    pub(super) mine: Cells,
    /// Under wide cells on rough ground `ground` has the true bed.
    pub(super) rows: Rows,
    came: Option<Box<Came>>,
    /// What drifts in the water, once anything does.
    #[serde(with = "crate::flow::snapshot::optional")]
    pub(super) cargo: Option<Box<[Cargo; CELLS]>>,
    /// Bodies that stand in the water, once any do: height over the area of a cell
    /// and the level that was read there. The bed includes them.
    #[serde(with = "crate::flow::snapshot::optional")]
    pub(super) bodies: Option<Box<[Body; CELLS]>>,
    ground: Option<Box<Ground>>,
    /// Once waves have speeds of their own here.
    pub(super) swell: Option<Box<Swell>>,
    /// Longest step that others allow it, s.
    pub(super) most: f64,
    /// Cells that changed since somebody asked.
    pub(super) moved: Cells,
}
/// The ground under wide cells.
#[derive(serde::Serialize, serde::Deserialize)]
struct Ground {
    /// For each square of 16 x 16 finest cells.
    relief: Vec<Option<Arc<Relief>>>,
    #[serde(with = "crate::flow::snapshot::array")]
    bed: [f64; CELLS],
    /// Depth that covers the bumps, see [`Field::bump`].
    #[serde(with = "crate::flow::snapshot::array")]
    bump: [f64; CELLS],
    /// Depth above which no part of a cell is dry.
    #[serde(with = "crate::flow::snapshot::array")]
    top: [f64; CELLS],
    /// How much deeper the water is at the lowest place of a cell.
    #[serde(with = "crate::flow::snapshot::array")]
    sag: [f64; CELLS],
}
impl Ground {
    /// What lies under wide cell `i` of a chunk, and which one of its cells that is.
    fn under(&self, level: u8, i: usize) -> Option<(&Relief, usize)> {
        let n = SPAN >> level;
        let [x, z] = [i % SIDE, i / SIDE];
        let relief = self.relief[((z / n) << level) | (x / n)].as_deref()?;
        Some((relief, z % n * n + x % n))
    }
    /// The bed as water of this depth sees it.
    fn seen(&self, level: u8, i: usize, depth: f64) -> f64 {
        let bed = self.bed[i];
        if !bumpy(depth, self.bump[i]) {
            return bed;
        }
        let Some((relief, k)) = self.under(level, i) else {
            return bed;
        };
        Seen::new(
            bed + relief.level(k, depth),
            depth,
            bed + relief.range(k)[0],
            bed,
        )
        .bed
    }
}
/// A cell as its neighbours see it.
#[derive(Clone, Copy, Default)]
struct Seen {
    bed: f64,
    depth: f64,
    bump: f64,
}
impl Seen {
    fn new(level: f64, depth: f64, low: f64, high: f64) -> Self {
        Self {
            bed: if depth > 0. { level - depth } else { low },
            depth,
            bump: COVERS * (high - low),
        }
    }
}
fn bumpy(depth: f64, bump: f64) -> bool {
    depth < bump
}

impl Chunk {
    pub(super) fn new(place: Place) -> Self {
        Self {
            place,
            mine: Cells::default(),
            rows: Rows::default(),
            came: None,
            cargo: None,
            bodies: None,
            ground: None,
            swell: None,
            most: LONGEST,
            moved: Cells::default(),
        }
    }
    pub(super) fn width(&self, cell: f64) -> f64 {
        cell * f64::from(1_u32 << self.place.level)
    }
    pub(super) fn put(&mut self, i: usize, water: Option<Water>) {
        let bit = 1 << (i % SIDE);
        // Who changes a cell in the middle of a step knows all of its water.
        let water = water.map(|w| self.without(i, w));
        self.mine.0[i / SIDE] &= !bit;
        let rows = &mut self.rows;
        if let Some(w) = water {
            self.mine.0[i / SIDE] |= bit;
            (rows.bed[i], rows.depth[i]) = (w.bed, w.depth);
            (rows.speed[0][i], rows.speed[1][i]) = (w.speed[0], w.speed[1]);
            (rows.rough[i], rows.dunes[i]) = (w.rough, w.dunes);
            if let Some(g) = &mut self.ground {
                g.bed[i] = w.bed;
            }
            self.mend([i]);
            return;
        }
        (
            rows.bed[i],
            rows.depth[i],
            rows.speed[0][i],
            rows.speed[1][i],
        ) = (WALL, 0., 0., 0.);
        if let Some(cargo) = &mut self.cargo {
            cargo[i] = Cargo::default();
        }
        if let Some(came) = &mut self.came {
            came.clear(i);
        }
        self.stand(i, (0., None));
        self.bodies = self.bodies.take().filter(|b| b.iter().any(|b| b.0 != 0.));
    }
    /// New water has no waves yet.
    pub(super) fn calm(&mut self, i: usize) {
        if let Some(swell) = &mut self.swell {
            swell.clear(i, self.rows.depth[i]);
        }
    }
    pub(super) fn keep(&mut self, new: &Swell) {
        match &mut self.swell {
            Some(swell) => (**swell).clone_from(new),
            None => self.swell = Some(Box::new(new.clone())),
        }
    }
    pub(super) fn load(&mut self, loads: impl IntoIterator<Item = (usize, Cargo)>) {
        let mut less = false;
        for (i, load) in loads {
            let none = load == [0.; 16];
            less |= none;
            if self.cargo.is_some() || !none {
                self.cargo.get_or_insert_with(empty)[i] = load;
            }
        }
        // Forget a load of nothing.
        if less
            && self
                .cargo
                .as_ref()
                .is_some_and(|c| c.iter().flatten().all(|v| *v == 0.))
        {
            self.cargo = None;
        }
    }
    pub(super) fn stand(&mut self, i: usize, body: Body) {
        if self.bodies.is_some() || body.0 != 0. {
            let none = || Box::new([(0., None); CELLS]);
            self.bodies.get_or_insert_with(none)[i] = body;
        }
    }
    /// A column with what stands in it.
    pub(super) fn standing(&self, i: usize) -> Standing {
        let (body, level) = self.body(i);
        Standing {
            bed: self.bed(i) - body,
            depth: self.rows.depth[i],
            body,
            level,
        }
    }
    /// `square` counts squares of 16 x 16 finest cells row by row.
    pub(super) fn lay(&mut self, square: usize, relief: Option<Arc<Relief>>) {
        let (level, wide) = (self.place.level, SPAN >> self.place.level);
        let first = (square >> level) * wide * SIDE + (square & ((1 << level) - 1)) * wide;
        let cells = (0..wide * wide).map(|k| first + k / wide * SIDE + k % wide);
        let Some(relief) = relief else {
            let Some(g) = &mut self.ground else { return };
            for i in cells {
                (g.bump[i], g.top[i], g.sag[i]) = (0., 0., 0.);
                if self.mine.has(i) {
                    self.rows.bed[i] = g.bed[i];
                }
            }
            g.relief[square] = None;
            if g.relief.iter().all(Option::is_none) {
                self.ground = None;
            }
            return;
        };
        assert!(relief.wide() == wide, "of another level");
        let bed = self.rows.bed;
        let g = self.ground.get_or_insert_with(|| {
            Box::new(Ground {
                relief: vec![None; 1 << (2 * level)],
                bed,
                bump: [0.; CELLS],
                top: [0.; CELLS],
                sag: [0.; CELLS],
            })
        });
        for (k, i) in cells.clone().enumerate() {
            let [low, high] = relief.range(k);
            g.bump[i] = COVERS * (high - low);
            (g.top[i], g.sag[i]) = (relief.top(k), relief.sag(k));
        }
        g.relief[square] = Some(relief);
        self.mend(cells);
    }

    /// Elevation of the bed with what stands on it.
    fn bed(&self, i: usize) -> f64 {
        self.ground.as_ref().map_or(self.rows.bed[i], |g| g.bed[i])
    }
    pub fn holds(&self, i: usize) -> bool {
        self.mine.has(i)
    }
    /// How white the water of a cell is, from 0 to 1, where it breaks right now.
    pub fn white(&self, i: usize) -> f32 {
        self.swell.as_ref().map_or(0., |s| s.white[i])
    }
    /// Cells that changed since somebody last asked.
    pub fn moved(&self) -> &Cells {
        &self.moved
    }
    /// The water of a cell without what came to it since its step began.
    fn without(&mut self, i: usize, w: Water) -> Water {
        let Some(came) = self.came.as_mut().filter(|c| c.open && c.at(i) != [0.; 3]) else {
            return w;
        };
        let [volume, x, z] = came.at(i);
        let depth = w.depth - volume;
        if depth <= 0. {
            came.clear(i);
            return w;
        }
        let speed =
            [(w.speed[0], x), (w.speed[1], z)].map(|(v, push)| (v * w.depth - push) / depth);
        Water { depth, speed, ..w }
    }
    /// Depth of the water that is really there.
    pub(super) fn depths(&self) -> Cow<'_, [f64; CELLS]> {
        let depth = &self.rows.depth;
        self.waiting().map_or(Cow::Borrowed(depth), |came| {
            Cow::Owned(std::array::from_fn(|i| (depth[i] + came.volume[i]).max(0.)))
        })
    }
    pub(super) fn depth(&self, i: usize) -> f64 {
        self.waiting().map_or(self.rows.depth[i], |came| {
            (self.rows.depth[i] + came.volume[i]).max(0.)
        })
    }
    pub fn water(&self, i: usize) -> Water {
        let (mut depth, mut speed) = (self.rows.depth[i], self.rows.speed.each_ref().map(|v| v[i]));
        if let Some([volume, x, z]) = self.waiting().map(|c| c.at(i)).filter(|c| *c != [0.; 3]) {
            let now = (depth + volume).max(0.);
            let wet = now >= f64::MIN_POSITIVE;
            speed = [(speed[0], x), (speed[1], z)]
                .map(|(v, push)| if wet { (v * depth + push) / now } else { 0. });
            depth = now;
        }
        Water {
            bed: self.bed(i),
            depth,
            speed,
            rough: self.rows.rough[i],
            dunes: self.rows.dunes[i],
        }
    }
    pub fn body(&self, i: usize) -> Body {
        self.bodies.as_ref().map_or((0., None), |b| b[i])
    }
    /// What drifts in a cell, over its area. None if the whole chunk is clean.
    pub fn cargo(&self, i: usize) -> Option<&Cargo> {
        self.cargo.as_ref().map(|c| &c[i])
    }
    pub fn relief(&self, square: usize) -> Option<&Arc<Relief>> {
        self.ground.as_ref()?.relief[square].as_ref()
    }
    /// What pushed the water of a cell in its last step, m/s².
    pub fn pull(&self, i: usize) -> [f64; 2] {
        self.rows.pull.each_ref().map(|v| v[i])
    }

    /// Elevation of the ground at a finest cell of this chunk.
    fn floor(&self, [x, z]: [usize; 2]) -> f64 {
        let level = self.place.level;
        let relief = self.relief(((z / SPAN) << level) | (x / SPAN));
        self.bed((z >> level) * SIDE + (x >> level))
            + relief.map_or(0., |r| r.floor(z % SPAN * SPAN + x % SPAN))
    }
    fn seen(&self, i: usize) -> Seen {
        let (bed, depth) = (self.rows.bed[i], self.rows.depth[i]);
        let bump = self.ground.as_ref().map_or(0., |g| g.bump[i]);
        Seen { bed, depth, bump }
    }
    /// A square part of a cell, with `side` finest cells along each side.
    fn part(&self, corner: [usize; 2], side: usize) -> Seen {
        let level = self.place.level;
        let i = (corner[1] >> level) * SIDE + (corner[0] >> level);
        let Some((relief, k)) = self
            .ground
            .as_ref()
            .and_then(|g| g.under(self.place.level, i))
        else {
            return self.seen(i);
        };
        let whole = self.rows.depth[i];
        let wet = whole > 0.;
        let level = self.bed(i) + relief.level(k, whole);
        let (mut low, mut high, mut depth) = (f64::INFINITY, f64::NEG_INFINITY, 0.);
        let first = corner[1] % SPAN * SPAN + corner[0] % SPAN;
        for k in 0..side * side {
            let z = self.bed(i) + relief.floor(first + k % side + k / side * SPAN);
            (low, high) = (low.min(z), high.max(z));
            depth += (level - z).max(0.);
        }
        let depth = if wet {
            depth / (side * side) as f64
        } else {
            0.
        };
        Seen::new(level, depth, low, high)
    }

    /// The longest step on which its water is stable.
    pub(super) fn pace(&self, cell: f64, kernel: Kernel) -> Step {
        let ground = self.ground.as_deref();
        let mut fastest =
            (kernel.fastest)(&self.rows.depth, &self.rows.speed, ground.map(|g| &g.sag));
        let depth = |i: usize| self.rows.depth[i];
        if let Some(came) = self.waiting() {
            // Only a net arrival can raise the depth. The cells away
            // from the shared faces have no entry on this clock.
            for (i, &v) in came.volume.iter().enumerate() {
                if v <= 0. {
                    continue;
                }
                let w = self.water(i);
                if w.depth > depth(i) {
                    fastest = fastest.max(
                        w.speed[0].abs() + w.speed[1].abs() + 2. * (kernel::G * w.depth).sqrt(),
                    );
                }
            }
        }
        // Water in the gutters of a wide cell is deeper and has less room.
        for (i, top) in ground.iter().flat_map(|g| g.top.iter().enumerate()) {
            if depth(i) > 0. && depth(i) <= *top && self.mine.has(i) {
                let speed = self.rows.speed[0][i].abs() + self.rows.speed[1][i].abs();
                let under = ground.and_then(|g| g.under(self.place.level, i));
                let (relief, k) = under.expect("it has a top");
                fastest = fastest.max(relief.wave_rate(k, depth(i), speed, 1.));
            }
        }
        Step::within(
            (REACH * self.width(cell) / fastest)
                .min(self.most)
                .max(SHORTEST),
        )
    }

    /// Lay out its water and what stands around it as the kernel wants it, and find
    /// the faces that need a closer look.
    pub(super) fn ask(
        &self,
        ties: &Ties,
        chunks: &[Option<Box<Chunk>>],
        to: &mut Field,
        slits: &mut Vec<Slit>,
    ) {
        slits.clear();
        let other = |slot: u32| {
            chunks[slot as usize]
                .as_deref()
                .expect("ties are renewed when it goes")
        };
        let ground = self.ground.as_deref();
        for r in 0..SIDE {
            let (from, at) = (
                r * SIDE..(r + 1) * SIDE,
                own(r * SIDE)..own(r * SIDE) + SIDE,
            );
            let lay = |to: &mut [f64; ROOM], row: &[f64; CELLS]| {
                to[at.clone()].copy_from_slice(&row[from.clone()]);
            };
            lay(&mut to.bed, &self.rows.bed);
            lay(&mut to.depth, &self.rows.depth);
            lay(&mut to.speed[0], &self.rows.speed[0]);
            lay(&mut to.speed[1], &self.rows.speed[1]);
            lay(&mut to.bump, ground.map_or(&[0.; CELLS], |g| &g.bump));
        }
        let mut rough = ground.is_some_and(|g| {
            let mut own = (0..CELLS).filter(|&i| self.mine.has(i));
            own.any(|i| bumpy(self.rows.depth[i], g.bump[i]))
        });
        for &at in &ties.walls {
            to.put(at.into(), [WALL, 0., 0.], [0.; 2]);
        }
        let mut stand = self.bodies.is_some();
        for fringe in &ties.fringe {
            let c = other(fringe.slot);
            stand |= c.bodies.is_some();
            let mut put = |k: usize, seen: Seen, speed: [f64; 2]| {
                rough |= bumpy(seen.depth, seen.bump);
                to.put(
                    usize::from(fringe.to) + k,
                    [seen.bed, seen.depth, seen.bump],
                    speed,
                );
            };
            let speed = |i: usize| c.rows.speed.each_ref().map(|v| v[i]);
            match fringe.from {
                From::Same(i) => {
                    for k in 0..usize::from(fringe.count) {
                        let i = usize::from(i) + k;
                        put(k, c.seen(i), speed(i));
                    }
                }
                From::Wide(i) => {
                    let part = || c.part(self.inside(c, fringe.to.into()), 1 << self.place.level);
                    let seen = if c.ground.is_none() {
                        c.seen(i.into())
                    } else {
                        part()
                    };
                    put(0, seen, speed(i.into()));
                }
                From::Fine(i, across) => {
                    let mut sum = [0.; 5];
                    let mut low = f64::INFINITY;
                    for k in under(i, across).filter(|&k| c.mine.has(k)) {
                        let (seen, speed) = (c.seen(k), speed(k));
                        let h = seen.depth;
                        low = low.min(seen.bed);
                        for (sum, v) in sum.iter_mut().zip([
                            1.,
                            h * (seen.bed + h),
                            h,
                            h * speed[0],
                            h * speed[1],
                        ]) {
                            *sum += v;
                        }
                    }
                    let [count, level, depth, x, z] = sum;
                    let mut mean = Seen::default();
                    let mut runs = [0.; 2];
                    mean.bed = low;
                    if depth > 0. {
                        mean.depth = depth / count;
                        mean.bed = level / depth - depth / count;
                        runs = [x / depth, z / depth];
                    }
                    put(0, mean, runs);
                }
            }
        }
        if rough {
            self.look(ties, chunks, to, slits);
        }
        if stand {
            self.flatten(ties, chunks, to);
        }
    }
    /// The push on a body is that of water which is level within its cells, and so
    /// are the cells beside it.
    fn flatten(&self, ties: &Ties, chunks: &[Option<Box<Chunk>>], field: &mut Field) {
        let mut flat = |at: usize| {
            let near = [
                at.checked_sub(1),
                at.checked_sub(WIDE),
                Some(at + 1),
                Some(at + WIDE),
                Some(at),
            ];
            let near = near.into_iter().flatten().filter(|k| *k < ROOM);
            near.for_each(|k| field.bump[k] = f64::INFINITY);
        };
        (0..CELLS)
            .filter(|&i| self.body(i).0 != 0.)
            .for_each(|i| flat(own(i)));
        for fringe in &ties.fringe {
            let c = chunks[fringe.slot as usize]
                .as_deref()
                .expect("it stands there");
            let stands = |i: usize| c.body(i).0 != 0.;
            for k in (0..usize::from(fringe.count)).filter(|_| c.bodies.is_some()) {
                let any = match fringe.from {
                    From::Same(i) => stands(usize::from(i) + k),
                    From::Wide(i) => stands(i.into()),
                    From::Fine(i, across) => under(i, across).any(stands),
                };
                if any {
                    flat(usize::from(fringe.to) + k);
                }
            }
        }
    }
    /// Lay the bed of wide cells on rough ground where their water sees it.
    fn mend(&mut self, cells: impl IntoIterator<Item = usize>) {
        let Some(g) = &self.ground else { return };
        for i in cells {
            if self.mine.has(i) {
                self.rows.bed[i] = g.seen(self.place.level, i, self.rows.depth[i]);
            }
        }
    }
    /// Where a cell of the field lies in another chunk with wider cells, or in this
    /// one, in finest cells.
    fn inside(&self, other: &Self, at: usize) -> [usize; 2] {
        let (me, it) = (self.place, other.place);
        let at = [at % WIDE, at / WIDE];
        [0, 1].map(|k| {
            let cell = me.key[k] * SIDE as i128 + at[k] as i128 - 2;
            ((cell << me.level) - ((it.key[k] * SIDE as i128) << it.level)) as usize
        })
    }
    /// Find the faces of wide cells that water does not cover as a whole.
    fn look(
        &self,
        ties: &Ties,
        chunks: &[Option<Box<Chunk>>],
        field: &Field,
        slits: &mut Vec<Slit>,
    ) {
        let lanes = 1_usize << self.place.level;
        assert!(lanes <= LANES);
        // Nobody owns a wall.
        let mut who: [Option<&Self>; ROOM] = [None; ROOM];
        (0..CELLS)
            .filter(|&i| self.mine.has(i))
            .for_each(|i| who[own(i)] = Some(self));
        for fringe in &ties.fringe {
            let first = usize::from(fringe.to);
            who[first..first + usize::from(fringe.count)]
                .fill(chunks[fringe.slot as usize].as_deref());
        }
        for axis in 0..2 {
            let across = [[1, 0], [0, 1]][axis];
            let along = [[0, 1], [1, 0]][axis];
            for face in 0..kernel::FACES {
                let [a, b] = kernel::around(axis, face);
                let covers = |k: usize| !bumpy(field.depth[k], field.bump[k]);
                if field.depth[a] <= 0. && field.depth[b] <= 0. || covers(a) && covers(b) {
                    continue;
                }
                // At a wall nothing gets through, however rough it is.
                let (Some(front), Some(back)) = (who[a], who[b]) else {
                    continue;
                };
                if front.place.level < self.place.level || back.place.level < self.place.level {
                    continue;
                }
                let (from, to) = (self.inside(front, a), self.inside(back, b));
                let mut slit = Slit {
                    axis: axis as u8,
                    face: face as u16,
                    lanes: lanes as u8,
                    ..Slit::default()
                };
                for (k, sill) in slit.sills[..lanes].iter_mut().enumerate() {
                    let before = [0, 1].map(|d| from[d] + across[d] * (lanes - 1) + along[d] * k);
                    let behind = [0, 1].map(|d| to[d] + along[d] * k);
                    *sill = front.floor(before).max(back.floor(behind));
                }
                slits.push(slit);
            }
        }
    }

    /// Hear from everyone around what pressure and white water they have. Whoever
    /// has nothing to say leaves what is there.
    pub(super) fn listen<'a, F: Fn(usize) -> [f32; 2]>(
        &self,
        ties: &Ties,
        chunks: &'a [Option<Box<Chunk>>],
        to: &mut Waves,
        told: impl Fn(u32) -> Option<F> + 'a,
    ) {
        for fringe in &ties.fringe {
            let Some(told) = told(fringe.slot) else {
                continue;
            };
            let at = usize::from(fringe.to);
            let mut put = |k: usize, [lift, white]: [f32; 2]| {
                (to.lift[k], to.white[k]) = (lift, white);
            };
            match fringe.from {
                From::Same(i) => (0..usize::from(fringe.count))
                    .for_each(|k| put(at + k, told(usize::from(i) + k))),
                From::Wide(i) => put(at, told(i.into())),
                From::Fine(i, across) => {
                    let c = chunks[fringe.slot as usize]
                        .as_deref()
                        .expect("it told something");
                    let (mut sum, mut count) = ([0.; 2], 0.);
                    for k in under(i, across).filter(|&k| c.mine.has(k)) {
                        let [lift, white] = told(k);
                        (sum, count) = ([sum[0] + lift, sum[1] + white], count + 1.);
                    }
                    put(at, sum.map(|v| v / count));
                }
            }
        }
    }
    fn waiting(&self) -> Option<&Came> {
        self.came.as_deref().filter(|c| c.open)
    }
    /// Whether something came to it since its step began.
    pub(super) fn waits(&self) -> bool {
        self.waiting().is_some()
    }
    /// Lay aside what comes in the middle of a step.
    pub(super) fn wait(&mut self, turn: &mut Turn, cell: f64) {
        let per = 1. / self.width(cell).powi(2);
        let none = [0.; CELLS];
        let mut came = self.came.take().unwrap_or_else(|| {
            Box::new(Came {
                open: false,
                volume: none,
                push: [none; 2],
            })
        });
        came.open = true;
        let add = |to: &mut [f64; CELLS], from: &[f64; CELLS]| {
            to.iter_mut().zip(from).for_each(|(a, b)| *a += per * b)
        };
        add(&mut came.volume, &turn.volume);
        add(&mut came.push[0], &turn.push[0]);
        add(&mut came.push[1], &turn.push[1]);
        self.came = Some(came);
        // A front that runs into a cell, or the last of its water, does not wait.
        for i in 0..CELLS {
            let more = self.came.as_ref().expect("just laid aside").volume[i];
            let h = self.rows.depth[i];
            if more != 0. && (more.abs() > 0.5 * h || h.min(h + more) < FILM) {
                let w = self.water(i);
                let rows = &mut self.rows;
                (rows.depth[i], rows.speed[0][i], rows.speed[1][i]) =
                    (w.depth, w.speed[0], w.speed[1]);
                self.came.as_mut().expect("just laid aside").clear(i);
                self.mend([i]);
            }
        }
        self.drift(turn);
    }
    /// Take what came. The bed brakes the water once per step of its own.
    pub(super) fn take(
        &mut self,
        turn: &mut Turn,
        kernel: Kernel,
        cell: f64,
        dt: f64,
        steady: bool,
    ) {
        let area = self.width(cell).powi(2);
        let per = 1. / area;
        if let Some(came) = self.came.as_mut().filter(|c| c.open) {
            let add = |to: &mut [f64; CELLS], from: &[f64; CELLS]| {
                to.iter_mut().zip(from).for_each(|(a, b)| *a += area * b)
            };
            add(&mut turn.volume, &came.volume);
            add(&mut turn.push[0], &came.push[0]);
            add(&mut turn.push[1], &came.push[1]);
            (0..CELLS)
                .filter(|&i| came.at(i) != [0.; 3])
                .for_each(|i| turn.moved.set(i));
            let none = [0.; CELLS];
            (came.open, came.volume, came.push) = (false, none, [none; 2]);
        }
        let gain = Gain {
            volume: &turn.volume,
            push: [&turn.push[0], &turn.push[1]],
            per,
            dt,
            steady,
        };
        (kernel.give)(&gain, &mut self.rows);
        self.mend(0..CELLS);
        self.drift(turn);
    }
    fn drift(&mut self, turn: &mut Turn) {
        self.moved.join(&turn.moved);
        if turn.carries {
            std::mem::swap(&mut self.cargo, &mut turn.cargo);
        }
    }
}
/// `n` x `n` cells of a chunk from the first one on.
fn under(first: u8, n: u8) -> impl Iterator<Item = usize> {
    let (first, n) = (usize::from(first), usize::from(n));
    (0..n * n).map(move |k| first + k % n + k / n * SIDE)
}

pub(super) fn empty() -> Box<[Cargo; CELLS]> {
    vec![Cargo::default(); CELLS]
        .into_boxed_slice()
        .try_into()
        .expect("so many")
}
impl Came {
    fn at(&self, i: usize) -> [f64; 3] {
        [self.volume[i], self.push[0][i], self.push[1][i]]
    }
    fn clear(&mut self, i: usize) {
        (self.volume[i], self.push[0][i], self.push[1][i]) = (0., 0., 0.);
    }
}
