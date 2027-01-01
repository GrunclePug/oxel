//! The pressure that keeps the water together: a multigrid over the same tiles,
//! with cells twice as wide on every further level. Cells of one colour never
//! touch each other, so all of them can be solved side by side.
use crate::whitewater::{cells::*, lanes::*};

/// Passes over the coarsest level, which is only a few cells across.
const LAST: usize = 10;

/// One size of cells. The unknown is the pressure times the step over density
/// and width of the finest cell, a speed.
pub struct Level {
    tall: usize,
    /// The lowest cell in use, and the one with which a pass begins.
    low: usize,
    from: usize,
    pub map: Map,
    /// Place on the coarser level that holds each tile here.
    parent: Vec<u32>,
    pub p: Vec<f32>,
    pub r: Vec<f32>,
    /// Open share of the lower faces along x, y and z.
    pub open: [Vec<f32>; 3],
    /// Sum of all open shares of a cell, and 1 over it. The highest cell also
    /// has the surface, which gives way by `pull`.
    sum: Vec<f32>,
    inverse: Vec<f32>,
    pull: f32,
    /// Open shares of the highest cell of each column, without the surface, and the
    /// share of the surface that no body covers.
    crown: Vec<f32>,
    bare: Vec<f32>,
    /// Columns with water of their own. In the others the pressure is that of
    /// the water outside, 0.
    there: Vec<bool>,
    /// Tiles without a closed face but at the lowest cell. They need not read
    /// what is open.
    pub plain: Vec<bool>,
    /// For them: the faces above and below, the sum and 1 over it.
    column: [[f32; TALL]; 4],
    /// Tiles that `reshape` works on, by place and in their order.
    marked: Vec<bool>,
    todo: Vec<u32>,
}

struct Pass<'a> {
    near: &'a [Near],
    p: &'a Shared<f32>,
    r: &'a [f32],
    open: [&'a [f32]; 3],
    sum: &'a [f32],
    inverse: &'a [f32],
    plain: &'a [bool],
    column: &'a [[f32; TALL]; 4],
    tall: usize,
    from: usize,
    colour: usize,
}

/// Sum over the neighbours of the cells from `j` on in column `own`, each by
/// the open share of the face between.
///
/// The face below the lowest cell is always closed. So the cell read before the
/// start of a column and the one after its end never count.
// SAFETY: caller must ensure `S` target features are enabled, `j + S::N <= s.tall`, `own` and `n[0..4]` are in bounds with sentinel tiles at 0 and `map.len() - 1` so `±1` stays in bounds, and no unsynchronized concurrent writes occur to `s.p` at `n[0..4]` or `own ± 1`.
#[inline(always)]
unsafe fn around<S: Lanes, const PLAIN: bool>(
    s: &Pass<'_>,
    own: usize,
    n: &[usize; 4],
    j: usize,
) -> S::V {
    // SAFETY: pointer offsets stay within `s.p`, `s.open`, and `s.column` under caller's bounds and sentinel-tile invariants; `s.p` read freedom from data races is delegated to caller.
    unsafe {
        let tall = s.tall;
        let p = |c: usize| s.p.start().add(c * tall + j).cast_const();
        let own_p = p(own);
        let [w, e, u, d] = [
            S::load(p(n[0])),
            S::load(p(n[1])),
            S::load(p(n[2])),
            S::load(p(n[3])),
        ];
        let (under, over) = (S::load(own_p.sub(1)), S::load(own_p.add(1)));
        if PLAIN {
            let (low, high) = (
                S::load(s.column[0].as_ptr().add(j)),
                S::load(s.column[1].as_ptr().add(j)),
            );
            let side = S::add(S::add(w, e), S::add(u, d));
            S::add(side, S::add(S::mul(low, under), S::mul(high, over)))
        } else {
            let open = |k: usize, c: usize| S::load(s.open[k].as_ptr().add(c * tall + j));
            let x = S::add(S::mul(open(0, own), w), S::mul(open(0, n[1]), e));
            let z = S::add(S::mul(open(2, own), u), S::mul(open(2, n[3]), d));
            let above = S::load(s.open[1].as_ptr().add(own * tall + j + 1));
            let y = S::add(S::mul(open(1, own), under), S::mul(above, over));
            S::add(S::add(x, z), y)
        }
    }
}
const ODD: [f32; 17] = [
    1., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1.,
];

// SAFETY: caller must ensure `S` target features are enabled, `S::N` divides `s.tall - s.from`, `place` is a distinct live tile per thread, and `s.p` neighbour reads in `around` do not race with writes (note: `Level::run` runs tiles concurrently so cross-tile `s.p` reads race with neighbours' `S::store`).
#[inline(always)]
unsafe fn relax_tile<S: Lanes, const PLAIN: bool>(s: &Pass<'_>, place: u32) {
    // SAFETY: `ODD` has length 17 >= `odd + S::N`; writes target only `place`'s own columns; cross-tile `s.p` reads in `around` rely on caller's concurrency contract.
    unsafe {
        let half = S::splat(0.5);
        for i in 0..AREA {
            let own = first(place) + i;
            let n = beside(&s.near[place as usize], place, i);
            let odd = (i % SIDE + i / SIDE + s.colour) & 1;
            let mask = S::above(S::load(ODD.as_ptr().add(odd)), half);
            let mut j = s.from;
            while j < s.tall {
                let at = own * s.tall + j;
                let sum = around::<S, PLAIN>(s, own, &n, j);
                let inverse = if PLAIN {
                    S::load(s.column[3].as_ptr().add(j))
                } else {
                    S::load(s.inverse.as_ptr().add(at))
                };
                let new = S::mul(S::sub(sum, S::load(s.r.as_ptr().add(at))), inverse);
                let p = s.p.start().add(at);
                S::store(p, S::pick(mask, new, S::load(p)));
                j += S::N;
            }
        }
    }
}
// SAFETY: caller must ensure `S` target features are enabled, `S::N` divides `s.tall - s.from`, `s.p` is read-only during this call, and `out` is valid for `AREA * s.tall` `f32` writes.
#[inline(always)]
unsafe fn left_tile<S: Lanes, const PLAIN: bool>(s: &Pass<'_>, place: u32, out: *mut f32) {
    // SAFETY: `s.p` and all `Pass` slices are read-only here; `out` writes stay in `0..AREA * s.tall` when `j + S::N <= s.tall`.
    unsafe {
        for i in 0..AREA {
            let own = first(place) + i;
            let n = beside(&s.near[place as usize], place, i);
            let mut j = s.from;
            while j < s.tall {
                let at = own * s.tall + j;
                let sum = around::<S, PLAIN>(s, own, &n, j);
                let whole = if PLAIN {
                    S::load(s.column[2].as_ptr().add(j))
                } else {
                    S::load(s.sum.as_ptr().add(at))
                };
                let own = S::mul(whole, S::load(s.p.start().add(at)));
                let mut left = S::add(S::sub(S::load(s.r.as_ptr().add(at)), sum), own);
                if !PLAIN {
                    // Nothing is left where there is no water.
                    let wet = S::above(S::load(s.inverse.as_ptr().add(at)), S::splat(0.));
                    left = S::pick(wet, left, S::splat(0.));
                }
                S::store(out.add(i * s.tall + j), left);
                j += S::N;
            }
        }
    }
}
// SAFETY: same preconditions as `relax_tile`.
#[inline(always)]
unsafe fn relax_any<S: Lanes>(s: &Pass<'_>, place: u32) {
    // SAFETY: forwards caller's preconditions to `relax_tile`.
    unsafe {
        if s.plain[place as usize] {
            relax_tile::<S, true>(s, place)
        } else {
            relax_tile::<S, false>(s, place)
        }
    }
}
// SAFETY: same preconditions as `left_tile`.
#[inline(always)]
unsafe fn left_any<S: Lanes>(s: &Pass<'_>, place: u32, out: *mut f32) {
    // SAFETY: forwards caller's preconditions to `left_tile`.
    unsafe {
        if s.plain[place as usize] {
            left_tile::<S, true>(s, place, out)
        } else {
            left_tile::<S, false>(s, place, out)
        }
    }
}
wide! { fn relax(s: &Pass<'_>, place: u32) = relax_any, s.tall - s.from }
wide! { fn left(s: &Pass<'_>, place: u32, out: *mut f32) = left_any, s.tall - s.from }

impl Level {
    fn new(tall: usize, low: usize) -> Self {
        let mut level = Self {
            tall,
            low,
            from: low / 4 * 4,
            map: Map::new(),
            parent: vec![],
            p: vec![],
            r: vec![],
            open: [vec![], vec![], vec![]],
            sum: vec![],
            inverse: vec![],
            pull: 0.,
            crown: vec![],
            bare: vec![],
            there: vec![],
            plain: vec![],
            column: [[0.; TALL]; 4],
            marked: vec![],
            todo: vec![],
        };
        level.fit();
        level
    }
    fn fit(&mut self) {
        let n = self.map.len() * ROOM * self.tall;
        let all = [&mut self.p, &mut self.r, &mut self.sum, &mut self.inverse];
        for a in all.into_iter().chain(&mut self.open) {
            a.resize(n, 0.);
        }
        self.there.resize(self.map.len() * ROOM, false);
        self.crown.resize(self.map.len() * ROOM, 0.);
        self.bare.resize(self.map.len() * ROOM, 1.);
        self.marked.resize(self.map.len(), false);
        self.parent.resize(self.map.len(), STILL);
        self.plain.resize(self.map.len(), false);
    }
    fn pass<'a>(&'a self, p: &'a Shared<f32>, colour: usize) -> Pass<'a> {
        Pass {
            near: &self.map.near,
            p,
            r: &self.r,
            open: [&self.open[0], &self.open[1], &self.open[2]],
            sum: &self.sum,
            inverse: &self.inverse,
            plain: &self.plain,
            column: &self.column,
            tall: self.tall,
            from: self.from,
            colour,
        }
    }
    /// About how many ns a pass over a tile takes.
    fn nanos(&self) -> usize {
        AREA * (8 + (self.tall - self.from) / 2)
    }
    fn run(&mut self, colour: usize) {
        let mut p = std::mem::take(&mut self.p);
        {
            let p = &Shared::new(&mut p);
            let pass = self.pass(p, colour);
            each(&self.map.live, self.nanos(), |place| relax(&pass, place));
        }
        self.p = p;
    }
    /// What is left of `r` in each tile, for `take`.
    fn leave(&mut self, take: impl Fn(u32, &[f32; AREA * TALL]) + Sync + Send) {
        let mut p = std::mem::take(&mut self.p);
        {
            let p = &Shared::new(&mut p);
            let pass = self.pass(p, 0);
            each(&self.map.live, 2 * self.nanos(), |place| {
                let mut out = [0.; AREA * TALL];
                left(&pass, place, out.as_mut_ptr());
                take(place, &out);
            });
        }
        self.p = p;
    }
    /// How far the surface gives way.
    fn lid(&mut self, pull: f32) {
        if pull == self.pull {
            return;
        }
        let (tall, by) = (self.tall, pull - self.pull);
        self.pull = pull;
        for &place in &self.map.live {
            for column in first(place)..first(place) + AREA {
                let top = (column + 1) * tall - 1;
                if self.inverse[top] > 0. {
                    self.sum[top] += by * self.bare[column];
                    self.inverse[top] = 1. / self.sum[top];
                }
            }
        }
        self.set_column();
    }
    /// The same from the faces alone, so that no rounding adds up.
    fn crown(&mut self) {
        for &place in &self.map.live {
            for column in first(place)..first(place) + AREA {
                let (top, whole) = ((column + 1) * self.tall - 1, self.crown[column]);
                let pull = self.pull * self.bare[column];
                self.sum[top] = whole + if whole > 0. { pull } else { 0. };
                self.inverse[top] = if whole > 1e-6 && self.there[column] {
                    1. / self.sum[top]
                } else {
                    0.
                };
            }
        }
        self.set_column();
    }
    /// Notes the tiles at these places and beside them in `todo`.
    fn mark(&mut self, tiles: &[[i32; 2]]) {
        for &[x, z] in tiles {
            for tile in [[x, z], [x - 1, z], [x + 1, z], [x, z - 1], [x, z + 1]] {
                if let Some(place) = self.map.find(tile) {
                    self.marked[place as usize] = true;
                }
            }
        }
        self.todo = self
            .map
            .live
            .iter()
            .copied()
            .filter(|p| self.marked[*p as usize])
            .collect();
    }
    fn done(&mut self) {
        for place in &self.todo {
            self.marked[*place as usize] = false;
        }
    }
    fn set_column(&mut self) {
        for y in 0..self.tall {
            let (low, high) = (
                f32::from(u8::from(y > self.low)),
                f32::from(u8::from(y + 1 < self.tall)),
            );
            let sum = 4. + low + high + if y + 1 == self.tall { self.pull } else { 0. };
            (
                self.column[0][y],
                self.column[1][y],
                self.column[2][y],
                self.column[3][y],
            ) = (low, high, sum, 1. / sum);
        }
    }
    /// Sums up the open faces of each cell of the tiles in `todo`.
    fn add_up(&mut self) {
        let (near, tall, open, there, lowest) =
            (&self.map.near, self.tall, &self.open, &self.there, self.low);
        let (sum, inverse, plain) = (
            &Shared::new(&mut self.sum),
            &Shared::new(&mut self.inverse),
            &Shared::new(&mut self.plain),
        );
        let crown = &Shared::new(&mut self.crown);
        each(&self.todo, 4 * AREA * tall, |place| {
            let mut all = true;
            for i in 0..AREA {
                let own = first(place) + i;
                let [_, e, _, d] = beside(&near[place as usize], place, i);
                // SAFETY: `self.todo` holds distinct live `place < map.at.len()` and `i` is sequential in `0..AREA`, giving disjoint in-bounds `[own * tall..(own + 1) * tall]` slices.
                let (sum, inverse) =
                    unsafe { (sum.part(own * tall, tall), inverse.part(own * tall, tall)) };
                let at = |a: usize, c: usize| &open[a][c * tall..][..tall];
                let (west, east, north, south, low) =
                    (at(0, own), at(0, e), at(2, own), at(2, d), at(1, own));
                let mut closed = false;
                for y in 0..tall {
                    let over = if y + 1 < tall { low[y + 1] } else { 0. };
                    sum[y] = west[y] + east[y] + north[y] + south[y] + low[y] + over;
                    let full =
                        4. + f32::from(u8::from(y > lowest)) + f32::from(u8::from(y + 1 < tall));
                    closed |= sum[y] != full && y >= lowest;
                }
                all &= there[own] && !closed;
                // SAFETY: distinct `place` and sequential `i < AREA` give a disjoint in-bounds `own` slot in `crown`.
                unsafe { crown.part(own, 1)[0] = sum[tall - 1] };
                for (sum, inverse) in sum.iter().zip(inverse) {
                    *inverse = if *sum > 1e-6 && there[own] {
                        1. / sum
                    } else {
                        0.
                    };
                }
            }
            // SAFETY: each `place` in `self.todo` is distinct and `< map.at.len() < plain.len()`.
            unsafe { plain.part(place as usize, 1)[0] = all };
        });
        self.crown();
    }
}

/// All levels, the finest first. Its tiles are those of the water.
pub struct Press {
    pub levels: Vec<Level>,
    /// Rounds over all levels in each step.
    pub rounds: usize,
}
impl Press {
    /// For columns whose cells begin with `low`.
    pub fn new(low: usize) -> Self {
        assert!(
            [0, 16, 24].contains(&low),
            "vectors of any width have to fit into a column"
        );
        let levels = [32, 16, 8, 4]
            .map(|tall| Level::new(tall, low * tall / TALL))
            .into();
        Self { levels, rounds: 2 }
    }
    /// Takes over a new set of tiles, `fresh` being those that begin anew, and
    /// `moved` those whose faces have changed. Only where tiles came, went or
    /// changed, and beside them, there is something to do. `shape` gets a place, the
    /// three arrays of its faces on the finest level, and the share of each column's
    /// surface that is open.
    pub fn reshape(
        &mut self,
        map: &Map,
        fresh: &[u32],
        moved: &[u32],
        shape: impl Fn(u32, [&mut [f32]; 3], &mut [f32]) + Sync + Send,
    ) {
        const NONE: [i32; 2] = [i32::MIN; 2];
        let n = ROOM * TALL;
        // Where tiles came, went or changed.
        let mut touched: Vec<[i32; 2]> = moved.iter().map(|p| map.at[*p as usize]).collect();
        {
            let level = &mut self.levels[0];
            for &place in fresh {
                let from = first(place) * TALL;
                level.p.resize(level.p.len().max(from + n), 0.);
                level.p[from..from + n].fill(0.);
                touched.push(map.at[place as usize]);
            }
            for (place, &is) in map.at.iter().enumerate() {
                let was = level.map.at.get(place).copied().unwrap_or(NONE);
                if is != was {
                    touched.extend([is, was]);
                }
            }
            touched.retain(|t| *t != NONE);
            level.map = map.clone();
            level.fit();
            for (place, at) in map.at.iter().enumerate() {
                level.there[place * ROOM..][..AREA].fill(*at != NONE);
            }
            level.mark(&touched);
            let [x, y, z] = &mut level.open;
            let (x, y, z) = (&Shared::new(x), &Shared::new(y), &Shared::new(z));
            let bare = &Shared::new(&mut level.bare);
            each(&level.todo, 2 * AREA * TALL, |place| {
                let from = first(place) * TALL;
                // SAFETY: `level.todo` holds distinct `place < map.at.len()`, so `[from..from + n]` is disjoint per thread and within `open[0..3]`, and `[first(place)..first(place) + AREA]` within `bare` (all sized by `fit`).
                unsafe {
                    let faces = [x.part(from, n), y.part(from, n), z.part(from, n)];
                    shape(place, faces, bare.part(first(place), AREA))
                }
            });
            level.add_up();
        }
        for l in 1..self.levels.len() {
            let (fine, coarse) = self.levels.split_at_mut(l);
            let (f, c) = (&mut fine[l - 1], &mut coarse[0]);
            touched.extend(f.todo.iter().map(|p| f.map.at[*p as usize]));
            touched
                .iter_mut()
                .for_each(|t| *t = t.map(|v| v.div_euclid(2)));
            touched.sort_unstable();
            touched.dedup();
            for &[x, z] in &touched {
                let holds = [[0, 0], [1, 0], [0, 1], [1, 1]]
                    .iter()
                    .any(|k| f.map.find([2 * x + k[0], 2 * z + k[1]]).is_some());
                match c.map.find([x, z]) {
                    None if holds => _ = c.map.add([x, z]),
                    Some(place) if !holds => c.map.remove(place),
                    _ => {}
                }
            }
            for &place in &f.todo {
                let tile = f.map.at[place as usize].map(|v| v.div_euclid(2));
                f.parent[place as usize] = c.map.find(tile).expect("one for each finer tile");
            }
            f.done();
            c.fit();
            c.mark(&touched);
            let (tall, wide) = (f.tall, c.tall);
            for &place in &c.todo {
                let columns = first(place)..first(place) + ROOM;
                c.there[columns.clone()].fill(false);
                c.bare[columns.clone()].fill(1.);
                for a in c.open.iter_mut().chain([&mut c.r]) {
                    a[columns.start * wide..columns.end * wide].fill(0.);
                }
            }
            // The open share of a wide face is the mean of the four in it.
            for &place in &f.map.live {
                let up = f.parent[place as usize];
                let beyond = c.map.near[up as usize];
                if ![up, beyond[EAST], beyond[SOUTH]]
                    .iter()
                    .any(|p| c.marked[*p as usize])
                {
                    continue;
                }
                let [tx, tz] =
                    f.map.at[place as usize].map(|v| v.rem_euclid(2) as usize * SIDE / 2);
                let near = f.map.near[place as usize];
                // Columns 8 are the faces at the far rim.
                for z in 0..=SIDE {
                    for x in 0..=SIDE {
                        let (east, south) = (x == SIDE, z == SIDE);
                        if east && (south || near[EAST] != STILL) || south && near[SOUTH] != STILL {
                            continue;
                        }
                        let own = first(place)
                            + if east {
                                AREA + z
                            } else if south {
                                AREA + SIDE + x
                            } else {
                                z * SIDE + x
                            };
                        let (cx, cz) = (tx + x / 2, tz + z / 2);
                        let (tile, column) = if cx == SIDE && beyond[EAST] != STILL {
                            (beyond[EAST], cz * SIDE)
                        } else if cx == SIDE {
                            (up, AREA + cz)
                        } else if cz == SIDE && beyond[SOUTH] != STILL {
                            (beyond[SOUTH], cx)
                        } else if cz == SIDE {
                            (up, AREA + SIDE + cx)
                        } else {
                            (up, cz * SIDE + cx)
                        };
                        if !c.marked[tile as usize] {
                            continue;
                        }
                        let to = first(tile) + column;
                        let inside = !east && !south;
                        if inside && f.there[own] {
                            c.there[to] = true;
                            c.bare[to] -= 0.25 * (1. - f.bare[own]);
                        }
                        for (axis, counts) in [
                            (0, x % 2 == 0 && !south),
                            (2, z % 2 == 0 && !east),
                            (1, inside),
                        ] {
                            if !counts {
                                continue;
                            }
                            let (four, _) = f.open[axis][own * tall..][..tall].as_chunks::<2>();
                            for (to, from) in c.open[axis][to * wide..][..wide].iter_mut().zip(four)
                            {
                                *to += 0.25 * from[0];
                                // Of the faces below, only every second one is wide.
                                if axis != 1 {
                                    *to += 0.25 * from[1];
                                }
                            }
                        }
                    }
                }
            }
            // The water outside stands half a cell of the finest level behind the
            // rim, and not a wide cell away. Where that is forgotten the wide
            // levels correct too much, and between many holes the rounds run away.
            let wider = 0.5 * f32::from(1u16 << l);
            let nearer = 2. * wider / (wider + 0.5);
            for &place in &c.todo {
                let near = &c.map.near[place as usize];
                for i in 0..AREA {
                    let own = first(place) + i;
                    let [west, east, north, south] = beside(near, place, i);
                    let mut faces = [
                        (0, own, west, true),
                        (2, own, north, true),
                        (0, east, east, false),
                        (2, south, south, false),
                    ];
                    faces[2].3 = i % SIDE + 1 == SIDE && near[EAST] == STILL;
                    faces[3].3 = i / SIDE + 1 == SIDE && near[SOUTH] == STILL;
                    for (axis, face, other, counts) in faces {
                        if counts && c.there[own] != c.there[other] {
                            c.open[axis][face * wide..][..wide]
                                .iter_mut()
                                .for_each(|o| *o *= nearer);
                        }
                    }
                }
            }
            c.add_up();
        }
        self.levels.last_mut().expect("four of them").done();
    }
    /// Solves for the finest level with what is in its `r`. `give` is gravity
    /// times the square of the step over the width of a cell.
    pub fn solve(&mut self, give: f32) {
        let mut give = give;
        for l in &mut self.levels {
            l.lid(2. / (1. + 2. * give));
            give *= 0.5;
        }
        for _ in 0..self.rounds {
            self.round(0);
        }
    }
    fn round(&mut self, l: usize) {
        if l + 1 == self.levels.len() {
            for _ in 0..LAST {
                self.levels[l].run(0);
                self.levels[l].run(1);
            }
            return;
        }
        self.levels[l].run(0);
        self.levels[l].run(1);
        self.down(l);
        self.round(l + 1);
        self.up(l);
        self.levels[l].run(1);
        self.levels[l].run(0);
    }
    /// Hands what is left to the coarser level.
    fn down(&mut self, l: usize) {
        let (fine, coarse) = self.levels.split_at_mut(l + 1);
        let (f, c) = (&mut fine[l], &mut coarse[0]);
        c.p.fill(0.);
        let (tall, wide) = (f.tall, c.tall);
        let r = &Shared::new(&mut c.r);
        // Every fine tile fills columns of its own.
        let parent = std::mem::take(&mut f.parent);
        let to: Vec<usize> = f
            .map
            .at
            .iter()
            .zip(&parent)
            .map(|(at, up)| {
                let [tx, tz] = at.map(|v| v.rem_euclid(2) as usize * SIDE / 2);
                first(*up) + tz * SIDE + tx
            })
            .collect();
        f.leave(|place, left| {
            for z in 0..SIDE / 2 {
                for x in 0..SIDE / 2 {
                    let four = [0, 1, SIDE, SIDE + 1].map(|k| (2 * z * SIDE + 2 * x + k) * tall);
                    // SAFETY: distinct live fine tiles map to unique `(parent, tx, tz)` 4x4 quadrants in `c.r`, so each `(to[place] + z * SIDE + x) * wide` slice is disjoint across threads and in bounds.
                    let out = unsafe { r.part((to[place as usize] + z * SIDE + x) * wide, wide) };
                    for (y, out) in out.iter_mut().enumerate() {
                        *out = 0.5
                            * four
                                .iter()
                                .map(|c| left[c + 2 * y] + left[c + 2 * y + 1])
                                .sum::<f32>();
                    }
                }
            }
        });
        f.parent = parent;
    }
    /// Adds the answer of the coarser level, linear between its cells. Beside
    /// the bed the nearest cell counts.
    fn up(&mut self, l: usize) {
        let (fine, coarse) = self.levels.split_at_mut(l + 1);
        let (f, c) = (&mut fine[l], &coarse[0]);
        let (tall, wide, nanos) = (f.tall, c.tall, f.nanos());
        let p = &Shared::new(&mut f.p);
        let (map, parent) = (&f.map, &f.parent);
        each(&map.live, 2 * nanos, |place| {
            let [tx, tz] = map.at[place as usize].map(|v| v.rem_euclid(2) as usize * SIDE / 2);
            let up = parent[place as usize];
            for i in 0..AREA {
                let (x, z) = (i % SIDE, i / SIDE);
                let k = (tz + z / 2) * SIDE + tx + x / 2;
                let own = first(up) + k;
                let [w, e, n, s] = beside(&c.map.near[up as usize], up, k);
                let side = if x % 2 == 0 { w } else { e };
                let across = if z % 2 == 0 { n } else { s };
                let mut flat = [0f32; TALL / 2 + 2];
                for y in 0..wide {
                    let own_p = c.p[own * wide + y];
                    let of = |k: usize| {
                        if !c.there[k] || c.sum[k * wide + y] > 0. {
                            c.p[k * wide + y]
                        } else {
                            own_p
                        }
                    };
                    flat[y + 1] = 0.5 * own_p + 0.25 * (of(side) + of(across));
                }
                flat[0] = flat[1];
                flat[wide + 1] = flat[wide];
                // SAFETY: distinct live `place < f.map.at.len()` and sequential `i < AREA` give disjoint in-bounds `[(first(place) + i) * tall..]` slices of `f.p`.
                let out = unsafe { p.part((first(place) + i) * tall, tall) };
                for y in 0..wide {
                    out[2 * y] += 0.75 * flat[y + 1] + 0.25 * flat[y];
                    out[2 * y + 1] += 0.75 * flat[y + 1] + 0.25 * flat[y + 2];
                }
            }
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Any set of tiles, with holes and lonely ones, open and below a hull: each round
    /// takes most of what is left away.
    #[test]
    fn rounds_come_closer_for_any_tiles() {
        let mut seed = 1u64;
        let mut next = move || {
            seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            (seed >> 40) as u32
        };
        for case in 0..40 {
            let mut map = Map::new();
            let share = 1 + case % 5;
            for i in 0..100 {
                if next() % 6 < share {
                    map.add([i % 10 - 5, i / 10 - 5]);
                }
            }
            // A block has 32 cells or 16, so 24 is harder than any that a hull floats in.
            let all = [(0, false), (16, false), (24, false), (0, true), (16, true)];
            for (low, hull) in all {
                let mut press = Press::new(low);
                let fresh = map.live.clone();
                // It lies six cells deep and ends in the middle of wide cells.
                let roof = |place: u32, i: usize| {
                    let at = |k: usize, i: usize| map.at[place as usize][k] * 8 + i as i32;
                    let (x, z) = (at(0, i % SIDE), at(1, i / SIDE));
                    if hull && (-13..22).contains(&x) && (-31..27).contains(&z) {
                        TALL - 6
                    } else {
                        TALL
                    }
                };
                press.reshape(&map, &fresh, &[], |place, faces, bare| {
                    let near = &map.near[place as usize];
                    for (i, bare) in bare.iter_mut().enumerate() {
                        *bare = f32::from(u8::from(roof(place, i) == TALL));
                    }
                    for (k, face) in faces.into_iter().enumerate() {
                        for column in 0..ROOM {
                            let there = column < AREA
                                || column < AREA + SIDE && k == 0 && near[EAST] == STILL
                                || column >= AREA + SIDE && k == 2 && near[SOUTH] == STILL;
                            // The lower of the bodies on both sides closes a face.
                            let (own, x, z) = match column {
                                0..AREA => (column, column % SIDE, column / SIDE),
                                _ if k == 0 => ((column - AREA) * SIDE + SIDE - 1, SIDE, 0),
                                _ => ((column - AREA) % SIDE + AREA - SIDE, 0, SIDE),
                            };
                            let mut high = roof(place, own);
                            if k == 0 && x < SIDE {
                                high = high.min(match x {
                                    0 if near[WEST] == STILL => TALL,
                                    0 => roof(near[WEST], own + SIDE - 1),
                                    _ => roof(place, own - 1),
                                });
                            }
                            if k == 2 && z < SIDE {
                                high = high.min(match z {
                                    0 if near[NORTH] == STILL => TALL,
                                    0 => roof(near[NORTH], own + AREA - SIDE),
                                    _ => roof(place, own - SIDE),
                                });
                            }
                            for y in 0..TALL {
                                let water = low + usize::from(k == 1)..high;
                                face[column * TALL + y] =
                                    f32::from(u8::from(there && water.contains(&y)));
                            }
                        }
                    }
                });
                for &place in &map.live {
                    for i in 0..AREA * TALL {
                        let y = i % TALL;
                        press.levels[0].r[first(place) * TALL + i] =
                            if (low..roof(place, i / TALL)).contains(&y) {
                                (next() % 1000) as f32 / 500. - 1.
                            } else {
                                0.
                            };
                    }
                }
                for give in [0.03, 0.3] {
                    press.levels[0].p.fill(0.);
                    let norm = |press: &mut Press| {
                        let sums = std::sync::Mutex::new(vec![]);
                        press.levels[0].leave(|place, left| {
                            let sum = left.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
                            sums.lock().unwrap().push((place, sum));
                        });
                        let mut sums = sums.into_inner().unwrap();
                        sums.sort_unstable_by_key(|s| s.0);
                        sums.iter().map(|s| s.1).sum::<f64>().sqrt()
                    };
                    press.rounds = 1;
                    let mut last = f64::NAN;
                    let mut rates = vec![];
                    for _ in 0..8 {
                        press.solve(give);
                        let now = norm(&mut press);
                        rates.push(now / last);
                        last = now;
                    }
                    let worst = rates[1..].iter().copied().fold(0., f64::max);
                    assert!(
                        worst < 0.65,
                        "case {case}, {} tiles, low {low}, hull {hull}, give {give}: {rates:.2?}",
                        map.live.len()
                    );
                }
            }
        }
    }
}
