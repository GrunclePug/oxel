//! Reads what the land shows into the rows of the grid that have to know, each place
//! straight into where it stays.
use super::{
    Free, Land, Level, MAX_STRIDE, PackedSample, Reads,
    asks::{Bits, Grid, Row},
    support,
};
use crate::{
    CELL, Location,
    projection::{Optics, reads},
    view::Wet,
};

/// Into how many parts about all of it comes apart, each of them no less than so much, see
/// [`takes`]. Two that follow each other in a level hold more than one of these does, so
/// there are never more than `MOST`.
const PARTS: usize = 48;
const LEAST: usize = 200;
const MOST: usize = 2 * (PARTS + 1) + super::MAX_LEVELS;
/// So little takes no longer than to wake somebody who helps.
const FEW: usize = 300;
/// To make a cell of land that nobody has touched.
const CELL_MADE: usize = 10;

/// What somebody has found out about a row, and where that lies.
#[derive(Clone, Copy, Default)]
pub(super) struct Found {
    level: usize,
    tz: usize,
    row: Row,
}

/// At cell pitch and finer, two grids read and project a common point
/// identically. Share only a value both ask for in this very update.
/// A retained neighbour can have missed movements below the display
/// threshold, even if it was last checked at the same revision.
pub(super) struct Shared {
    level: usize,
    from: usize,
    to: usize,
    water_only: bool,
}

pub(super) fn share(levels: &mut [Level], shared: &mut Vec<Shared>) {
    // Start outside, so the source can in turn ask the finer grid.
    for level in (1..=levels[0].finer).rev() {
        let (inner, outer) = levels.split_at_mut(level);
        let (fine, coarse) = (&inner[level - 1], &mut outer[0]);
        if !fine.asks || !coarse.asks {
            continue;
        }
        let (a, b) = (fine.grid(), coarse.grid());
        let finer = |axis: usize, t: usize| {
            a.at_axis(axis, 2 * (b.origin[axis] + b.along(axis, t) as i128))
        };
        for (tz, row) in coarse.rows.iter_mut().enumerate() {
            let Some(z) = finer(1, tz) else { continue };
            let source = &fine.rows[z];
            let both = source.fresh.or(source.ground.and(source.water));
            let wet = source.fresh.or(source.water);
            for tx in row.fresh.or(row.water) {
                let Some(x) = finer(0, tx) else { continue };
                let water_only = !row.fresh.has(tx) && !row.ground.has(tx);
                let available = if row.fresh.has(tx) {
                    source.fresh
                } else if water_only {
                    wet
                } else {
                    both
                };
                if !available.has(x) {
                    continue;
                }
                row.fresh.remove(tx);
                row.ground.remove(tx);
                row.water.remove(tx);
                shared.push(Shared {
                    level,
                    from: z * a.stride + x,
                    to: tz * b.stride + tx,
                    water_only,
                });
            }
        }
    }
}

/// The finer grid has finished even the places that could wait.
pub(super) fn join(levels: &mut [Level], shared: &[Shared]) {
    for &Shared {
        level,
        from,
        to,
        water_only,
    } in shared.iter().rev()
    {
        let (inner, outer) = levels.split_at_mut(level);
        let (a, b) = (&inner[level - 1], &mut outer[0]);
        let (x, z) = (to % b.stride(), to / b.stride());
        let row = &mut b.rows[z];
        if !row.known.has(x) || b.waters[to] != a.waters[from] {
            b.waters[to] = a.waters[from];
            row.moved.add(x);
        }
        if !water_only
            && (!row.known.has(x)
                || !b.samples[to].bitwise_eq(&a.samples[from])
                || b.squares[to] != a.squares[from])
        {
            b.samples[to] = a.samples[from];
            b.squares[to] = a.squares[from];
            row.known.add(x);
            row.changed.add(x);
        }
    }
}

/// Some rows of a level, or a piece of one.
struct Part<'a> {
    grid: Grid,
    first: usize,
    asks: &'a [Row],
    /// Its columns, from which one on and all of them. More than one row has all.
    from: usize,
    columns: Bits,
    /// What it finds out about each of its rows.
    found: &'a mut [Found],
    samples: &'a mut [PackedSample],
    waters: &'a mut [Free],
    squares: &'a mut [Optics],
}
impl Part<'_> {
    /// Read all of its places that are asked for, or with `late` those that had to wait.
    fn read(&mut self, land: &impl Land, late: bool) {
        let mut eye = land.reader();
        for k in 0..self.asks.len() {
            if land.cancelled() {
                return;
            }
            let (row, columns) = (&self.asks[k], self.columns);
            if late {
                row.late
                    .and(columns)
                    .into_iter()
                    .for_each(|tx| self.begin(&mut eye, k, tx));
                continue;
            }
            for tx in row.fresh.and(columns) {
                let at = self.grid.at(tx, self.first + k);
                if land.untouched(at, support(self.grid.finer, self.grid.level).max(CELL)) {
                    self.found[k].row.late.add(tx);
                } else {
                    self.begin(&mut eye, k, tx);
                }
            }
            row.ground
                .and(columns)
                .into_iter()
                .for_each(|tx| self.ground(&mut eye, k, tx, row.water.has(tx)));
            for tx in row.around.and(columns) {
                let (at, i) = self.place(k, tx);
                let square = self.optics(&mut eye, at, i);
                if square != self.squares[i] {
                    self.squares[i] = square;
                    self.found[k].row.changed.add(tx);
                }
            }
            for tx in row.water.and(columns).without(row.ground) {
                let wet = eye.water(self.place(k, tx).0);
                self.wet(&wet, k, tx);
            }
        }
    }
    /// Where a place lies, and where in the tables.
    #[inline]
    fn place(&self, k: usize, tx: usize) -> (Location, usize) {
        (
            self.grid.at(tx, self.first + k),
            k * self.grid.stride + tx - self.from,
        )
    }
    /// Read a new place.
    fn begin(&mut self, eye: &mut impl Reads, k: usize, tx: usize) {
        let (at, i) = self.place(k, tx);
        let mut s = eye.sample(at);
        eye.distant(
            at,
            self.grid.level.saturating_sub(self.grid.finer),
            &mut s.height,
        );
        self.samples[i] = PackedSample::from_sample(&s);
        self.waters[i] = Free::of(&Wet::of(&s));
        self.squares[i] = self.optics(eye, at, i);
        self.found[k].row.known.add(tx);
        self.found[k].row.changed.add(tx);
    }
    /// Take down the free water of a place.
    #[inline]
    fn wet(&mut self, wet: &Wet, k: usize, tx: usize) {
        let (water, i) = (Free::of(wet), self.place(k, tx).1);
        if water != self.waters[i] {
            self.waters[i] = water;
            self.found[k].row.moved.add(tx);
        }
    }
    /// Read ground again that may have changed, and with `water` that as well.
    fn ground(&mut self, eye: &mut impl Reads, k: usize, tx: usize, water: bool) {
        let (at, i) = self.place(k, tx);
        let mut s = if water {
            eye.sample(at)
        } else {
            eye.ground(at)
        };
        if water {
            self.wet(&Wet::of(&s), k, tx);
        }
        eye.distant(
            at,
            self.grid.level.saturating_sub(self.grid.finer),
            &mut s.height,
        );
        let new = PackedSample::from_sample(&s);
        let mut changed = !new.bitwise_eq(&self.samples[i]);
        if changed {
            self.samples[i] = new;
        }
        let square = self.optics(eye, at, i);
        changed |= square != self.squares[i];
        self.squares[i] = square;
        if changed {
            self.found[k].row.changed.add(tx);
        }
    }
    /// How the square looks that a place has at this level.
    #[inline]
    fn optics(&self, eye: &mut impl Reads, at: Location, i: usize) -> Optics {
        let s = &self.samples[i];
        eye.project(
            at,
            self.grid.level.saturating_sub(self.grid.finer),
            [s.snow_swe, s.height],
            s.optics(),
        )
    }
}

/// About how long a row takes, in steps of 0.1 us. That is what the water of a place takes.
/// Land that nobody has touched is made cell by cell, and a far place reads what large
/// cells kept of many fine ones.
fn takes(row: &Row, late: bool, grid: &Grid) -> usize {
    let level = grid.level.saturating_sub(grid.finer);
    if late {
        return CELL_MADE * row.late.count() * (4 + reads(level).count().pow(2));
    }
    let [ground, square] = if level > 1 { [30, 15] } else { [5, 8] };
    row.water.count()
        + ground * row.ground.count()
        + square * row.around.count()
        + 3 * row.fresh.count()
}

/// The places that somebody has to read, in parts that take about as long as each other,
/// how many there are, and how long all of them take.
fn parts<'a>(
    levels: &'a mut [Level],
    mut found: &'a mut [Found],
    late: bool,
) -> ([Option<Part<'a>>; MOST], usize, usize) {
    let row = |l: &Level, tz: usize| takes(&l.rows[tz], late, &l.grid());
    let all: usize = levels
        .iter()
        .filter(|l| l.asks)
        .map(|l| (0..l.stride()).map(|tz| row(l, tz)).sum::<usize>())
        .sum();
    let most = (all / PARTS).max(LEAST);
    let (mut parts, mut cut) = ([const { None }; MOST], 0);
    for lvl in levels.iter_mut().filter(|l| l.asks) {
        let (grid, stride) = (lvl.grid(), lvl.stride());
        let times: [usize; MAX_STRIDE] =
            std::array::from_fn(|tz| if tz < stride { row(lvl, tz) } else { 0 });
        let mut tables = (
            &mut lvl.samples[..],
            &mut lvl.waters[..],
            &mut lvl.squares[..],
        );
        let mut first = 0;
        while first < stride {
            let (mut time, mut count) = (times[first], 1);
            while first + count < stride && time + times[first + count] <= most {
                time += times[first + count];
                count += 1;
            }
            // One row alone may take longer than that, when a level moves on.
            let wide = stride.div_ceil(if count > 1 { 1 } else { time / most + 1 });
            for from in (0..stride).step_by(wide) {
                let columns = wide.min(stride - from);
                let places = ..count * columns;
                let samples = tables
                    .0
                    .split_off_mut(places)
                    .expect("a sample for each place");
                let waters = tables
                    .1
                    .split_off_mut(places)
                    .expect("water for each place");
                let squares = tables
                    .2
                    .split_off_mut(places)
                    .expect("a square for each place");
                if time > 0 {
                    let found = found
                        .split_off_mut(..count)
                        .expect("room for each row and each piece of one");
                    for (tz, found) in (first..).zip(found.iter_mut()) {
                        *found = Found {
                            level: grid.level,
                            tz,
                            row: Row::default(),
                        };
                    }
                    let (asks, columns) =
                        (&lvl.rows[first..first + count], Bits::run(from, columns));
                    parts[cut] = Some(Part {
                        grid,
                        first,
                        asks,
                        from,
                        columns,
                        found,
                        samples,
                        waters,
                        squares,
                    });
                    cut += 1;
                }
            }
            first += count;
        }
    }
    (parts, cut, all)
}

/// Read what an update has asked for, with the help of others if it is enough for that.
/// `found` is room that stays from one update to the next.
pub(super) fn read(
    levels: &mut [Level],
    found: &mut Vec<Found>,
    land: &(impl Land + Sync),
    late: bool,
) {
    // Every row once, and one more for each part that a long one comes apart into.
    found.resize(
        levels.iter().map(Level::stride).sum::<usize>() + MOST,
        Found::default(),
    );
    let (mut parts, cut, all) = parts(levels, found, late);
    crate::workers::each(
        &mut parts[..cut],
        if all > FEW { 1 } else { usize::MAX },
        |_, p| {
            p.iter_mut().for_each(|p| p.read(land, late));
        },
    );
    if land.cancelled() {
        return;
    }
    let count = parts.iter().flatten().map(|p| p.found.len()).sum();
    for Found {
        level,
        tz,
        row: new,
    } in &found[..count]
    {
        let row = &mut levels[*level].rows[*tz];
        row.learn(new);
        if late {
            row.late = Bits::default();
        }
    }
}
