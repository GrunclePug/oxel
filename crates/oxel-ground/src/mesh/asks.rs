//! What an update asks the land for: which places of the grid are new, and which
//! ones show something that has changed. A place is one bit in its row of the
//! tables, so that nobody looks at the others.
#[cfg(test)]
use super::unit;
use super::{MAX_STRIDE, place, support};
use crate::Location;

/// One bit for each place in a row of the toroidal tables.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Bits([u64; MAX_STRIDE.div_ceil(64)]);

impl Bits {
    /// Those from `first` on, so many of them.
    #[inline]
    pub fn run(first: usize, count: usize) -> Self {
        let below = |end: usize| -> [u64; MAX_STRIDE.div_ceil(64)] {
            std::array::from_fn(|k| match end.saturating_sub(64 * k) {
                0 => 0,
                n if n < 64 => (1 << n) - 1,
                _ => u64::MAX,
            })
        };
        let (high, low) = (below(first + count), below(first));
        Self(std::array::from_fn(|k| high[k] & !low[k]))
    }
    /// Set the places whose bits are set in `word`, whose lowest stands for `first`.
    #[inline]
    fn set(&mut self, first: usize, word: u64) {
        let (k, by) = (first >> 6, first & 63);
        self.0[k] |= word << by;
        if by > 0 && word >> (64 - by) != 0 {
            self.0[k + 1] |= word >> (64 - by);
        }
    }
    #[inline]
    pub fn add(&mut self, i: usize) {
        self.0[i >> 6] |= 1 << (i & 63);
    }
    #[inline]
    pub fn remove(&mut self, i: usize) {
        self.0[i >> 6] &= !(1 << (i & 63));
    }
    #[inline]
    pub fn has(&self, i: usize) -> bool {
        self.0[i >> 6] >> (i & 63) & 1 != 0
    }
    #[inline]
    pub fn any(&self) -> bool {
        self.0.iter().any(|&w| w != 0)
    }
    pub fn count(&self) -> usize {
        self.0.iter().map(|w| w.count_ones() as usize).sum()
    }
    #[inline]
    pub fn and(self, other: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] & other.0[k]))
    }
    #[inline]
    pub fn or(self, other: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] | other.0[k]))
    }
    #[inline]
    pub fn without(self, other: Self) -> Self {
        Self(std::array::from_fn(|k| self.0[k] & !other.0[k]))
    }
    /// The places right after these in a row that goes round after `stride` of them.
    #[inline]
    pub fn after(self, stride: usize) -> Self {
        let Self([a, b, c]) = self;
        let mut next = Self([a << 1, b << 1 | a >> 63, c << 1 | b >> 63]);
        if next.has(stride) {
            next = next.without(Self::run(stride, 1));
            next.add(0);
        }
        next
    }
    /// The places right before them.
    #[inline]
    pub fn before(self, stride: usize) -> Self {
        let Self([a, b, c]) = self;
        let mut last = Self([a >> 1 | b << 63, b >> 1 | c << 63, c >> 1]);
        if a & 1 != 0 {
            last.add(stride - 1);
        }
        last
    }
}
/// The places whose bits are set.
impl IntoIterator for Bits {
    type Item = usize;
    type IntoIter = Set;
    #[inline]
    fn into_iter(self) -> Set {
        Set {
            words: self.0,
            k: 0,
        }
    }
}
pub(crate) struct Set {
    words: [u64; MAX_STRIDE.div_ceil(64)],
    k: usize,
}
impl Iterator for Set {
    type Item = usize;
    #[inline]
    fn next(&mut self) -> Option<usize> {
        while let Some(word) = self.words.get_mut(self.k) {
            if *word != 0 {
                let at = word.trailing_zeros() as usize;
                *word &= *word - 1;
                return Some(64 * self.k + at);
            }
            self.k += 1;
        }
        None
    }
}

/// A row of the tables: what an update asks for, what is known, and what the answers
/// have changed.
#[derive(Clone, Copy, Default)]
pub(crate) struct Row {
    /// Places whose water, whose ground or whose square may show something else.
    pub water: Bits,
    pub ground: Bits,
    pub around: Bits,
    /// Places that hold what the land shows, and those that did so until something changed
    /// there that nobody sees yet.
    pub known: Bits,
    pub stale: Bits,
    /// Places with water that one sees, and those without any.
    pub wet: Bits,
    pub dry: Bits,
    /// Those with no more than a film.
    pub thin: Bits,
    /// Places that nobody has read yet, and those of them where nobody has ever changed
    /// anything. They wait until the world goes on.
    pub fresh: Bits,
    pub late: Bits,
    /// Where the water alone is another one now, and where more is.
    pub moved: Bits,
    pub changed: Bits,
    /// Places that have to show something else, or water beside them that does.
    pub due: Bits,
}

impl Row {
    /// How many places it asks for.
    pub fn asked(&self) -> usize {
        self.water.count() + self.ground.count() + self.around.count() + self.fresh.count()
    }
    /// Take over what somebody has read.
    pub fn learn(&mut self, new: &Self) {
        self.known = self.known.or(new.known);
        self.late = self.late.or(new.late);
        self.moved = self.moved.or(new.moved);
        self.changed = self.changed.or(new.changed);
    }
    /// Forget what the latest update has asked for and what came of it.
    pub fn clear(&mut self) {
        let Self {
            known,
            stale,
            wet,
            dry,
            thin,
            ..
        } = *self;
        *self = Self {
            known,
            stale,
            wet,
            dry,
            thin,
            ..Self::default()
        };
    }
}

/// Something that shows in a place: its water, its ground with all that hangs on it, or
/// only how the square around it looks.
pub(crate) const WATER: u8 = 1;
pub(crate) const GROUND: u8 = 2;
pub(crate) const AROUND: u8 = 4;

/// The places of a level.
#[derive(Clone, Copy)]
pub(crate) struct Grid {
    pub level: usize,
    /// Levels inside the one with a vertex per cell.
    pub finer: usize,
    /// The first place, in steps of the level, and how many there are along a side.
    pub origin: [i128; 2],
    pub stride: usize,
    /// Where the first one is in the tables.
    pub start: [usize; 2],
}
impl Grid {
    pub fn new(level: usize, finer: usize, origin: [i128; 2], stride: usize) -> Self {
        let start = origin.map(|g| g.rem_euclid(stride as i128) as usize);
        Self {
            level,
            finer,
            origin,
            stride,
            start,
        }
    }
    /// The column or row of the tables for the `k`th place along an axis.
    #[inline]
    pub fn column(&self, axis: usize, k: usize) -> usize {
        let at = self.start[axis] + k;
        if at < self.stride {
            at
        } else {
            at - self.stride
        }
    }
    /// Which place along an axis such a column or row holds.
    #[inline]
    pub fn along(&self, axis: usize, column: usize) -> usize {
        if column < self.start[axis] {
            column + self.stride - self.start[axis]
        } else {
            column - self.start[axis]
        }
    }
    /// The places from `first` to `last` along X, as far as there are any.
    pub fn span(&self, first: i128, last: i128) -> Bits {
        let end = self.stride as i128 - 1;
        let (a, b) = (
            (first - self.origin[0]).max(0),
            (last - self.origin[0]).min(end),
        );
        if a > b {
            return Bits::default();
        }
        let (at, count) = (self.column(0, a as usize), (b - a) as usize + 1);
        let whole = count.min(self.stride - at);
        Bits::run(at, whole).or(Bits::run(0, count - whole))
    }
    /// The column or row of a place on the lattice, if there is one.
    #[inline]
    pub fn at_axis(&self, axis: usize, place: i128) -> Option<usize> {
        let k = place - self.origin[axis];
        (0..self.stride as i128)
            .contains(&k)
            .then(|| self.column(axis, k as usize))
    }
    #[inline]
    pub fn row(&self, z: i128) -> Option<usize> {
        self.at_axis(1, z)
    }
    /// Where a place lies, by its column and its row.
    #[inline]
    pub fn at(&self, tx: usize, tz: usize) -> Location {
        let [x, z] = [self.along(0, tx), self.along(1, tz)];
        place(
            self.finer,
            (self.origin[0] + x as i128) << self.level,
            (self.origin[1] + z as i128) << self.level,
        )
    }
    /// The cells that a change of one cell can reach from here, as the first and the
    /// last along both axes.
    pub fn cells(&self) -> [[i128; 2]; 2] {
        // A water normal at the edge of the grid reads the first
        // column beyond its pool, up to eight fine cells away.
        let wide = 8.max(2 + (support(self.finer, self.level + 1) / crate::CELL).ceil() as i128);
        let end = self.stride as i128 - 1;
        self.origin.map(|g| {
            [
                ((g << self.level) >> self.finer) - wide,
                (((g + end) << self.level) >> self.finer) + wide,
            ]
        })
    }
}

/// Takes down which places of a level have to be asked.
pub(crate) struct Asks<'a> {
    pub grid: Grid,
    pub rows: &'a mut [Row],
}
impl Asks<'_> {
    #[inline]
    fn note(row: &mut Row, bits: Bits, what: u8) {
        for (flag, of) in [
            (WATER, &mut row.water),
            (GROUND, &mut row.ground),
            (AROUND, &mut row.around),
        ] {
            if what & flag != 0 {
                *of = of.or(bits);
            }
        }
    }
    /// All places from the first to the last along both axes.
    pub fn square(&mut self, [x, z]: [[i128; 2]; 2], what: u8) {
        let bits = self.grid.span(x[0], x[1]);
        if !bits.any() {
            return;
        }
        let end = self.grid.origin[1] + self.grid.stride as i128 - 1;
        for z in z[0].max(self.grid.origin[1])..=z[1].min(end) {
            let row = self.grid.row(z).expect("it is one of them");
            Self::note(&mut self.rows[row], bits, what);
        }
    }
    /// The places of row `z` whose bits are set. The lowest one stands for place `x`.
    pub fn places(&mut self, z: i128, x: i128, word: u64, what: u8) {
        let Some(row) = self.grid.row(z) else { return };
        let lx = x - self.grid.origin[0];
        let end = self.grid.stride as i128;
        if word == 0 || lx >= end || lx <= -64 {
            return;
        }
        let (word, lx) = if lx < 0 { (word >> -lx, 0) } else { (word, lx) };
        let word = if end - lx < 64 {
            word & ((1 << (end - lx)) - 1)
        } else {
            word
        };
        let at = self.grid.column(0, lx as usize);
        let mut bits = Bits::default();
        let here = self.grid.stride - at;
        if here < 64 {
            bits.set(at, word & ((1 << here) - 1));
            bits.set(0, word >> here);
        } else {
            bits.set(at, word);
        }
        Self::note(&mut self.rows[row], bits, what);
    }
}

/// Half the width in m of a square of places, and its middle on a lattice that is
/// twice as fine.
#[cfg(test)]
fn square_of(grid: &Grid, [x, z]: [[i128; 2]; 2]) -> (Location, f64) {
    let middle = [x, z].map(|[a, b]| (a + b) << grid.level);
    let half = (x[1] - x[0]).max(z[1] - z[0]) as f64
        * 0.5
        * (1_u64 << grid.level) as f64
        * unit(grid.finer);
    (place(grid.finer + 1, middle[0], middle[1]), half)
}
/// Ask all places around which something has changed, as a function tells it for
/// squares.
#[cfg(test)]
pub(super) fn ask_by_squares(
    asks: &mut Asks,
    within: [[i128; 2]; 2],
    reach_m: f64,
    changed: &impl Fn(Location, f64) -> bool,
    what: u8,
) {
    let [x, z] = within;
    let (middle, half) = square_of(&asks.grid, within);
    if !changed(
        middle,
        if half == 0. {
            reach_m
        } else {
            half + reach_m + 1e-9
        },
    ) {
        return;
    }
    if x[0] == x[1] && z[0] == z[1] {
        return asks.square(within, what);
    }
    let parts = |[a, b]: [i128; 2]| {
        let m = a + (b - a) / 2;
        std::iter::once([a, m]).chain((m < b).then_some([m + 1, b]))
    };
    for z in parts(z) {
        for x in parts(x) {
            ask_by_squares(asks, [x, z], reach_m, changed, what);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn places_find_their_bits_across_the_seam_of_the_tables() {
        for stride in [59, 115, 133, 181] {
            for origin in [[0, 0], [-2, 40], [1 << 90, -(1 << 80) - 14]] {
                let grid = Grid::new(1, 0, origin, stride);
                let mut rows = vec![Row::default(); stride];
                let mut wanted = vec![[false; 2]; stride * stride];
                let mut asks = Asks {
                    grid,
                    rows: &mut rows,
                };
                let mut dice = 5_u64;
                for _ in 0..200 {
                    dice = dice
                        .wrapping_mul(6364136223846793005)
                        .wrapping_add(1442695040888963407);
                    let [x, z] = [dice >> 40, dice >> 50].map(|v| (v % 260) as i128 - 60);
                    let word = dice ^ dice >> 13;
                    asks.places(origin[1] + z, origin[0] + x, word, WATER);
                    for k in (0..64).filter(|k| word >> k & 1 != 0) {
                        let x = x + k;
                        if (0..stride as i128).contains(&x) && (0..stride as i128).contains(&z) {
                            wanted[(z * stride as i128 + x) as usize][0] = true;
                        }
                    }
                }
                let last = origin[0] + stride as i128;
                asks.square(
                    [
                        [origin[0] + 3, origin[0] + 30],
                        [origin[1] - 5, origin[1] + 9],
                    ],
                    GROUND,
                );
                asks.square(
                    [[last - 4, last + 9], [origin[1] + 20, origin[1] + 20]],
                    GROUND | AROUND,
                );
                for (i, wanted) in wanted.iter_mut().enumerate() {
                    let (x, z) = (i % stride, i / stride);
                    wanted[1] = (3..=30).contains(&x) && z <= 9 || x >= stride - 4 && z == 20;
                    let (tx, tz) = (grid.column(0, x), grid.column(1, z));
                    assert_eq!((grid.along(0, tx), grid.along(1, tz)), (x, z));
                    let row = &rows[tz];
                    assert_eq!([row.water.has(tx), row.ground.has(tx)], *wanted, "{x} {z}");
                    assert_eq!(row.around.has(tx), z == 20 && x >= stride - 4);
                    assert!(!row.known.any());
                }
                for row in &rows {
                    assert!(row.water.into_iter().all(|k| row.water.has(k)));
                    let beside =
                        |by: usize| (0..stride).map(move |k| row.water.has((k + by) % stride));
                    assert!(
                        (0..stride)
                            .map(|k| row.water.after(stride).has(k))
                            .eq(beside(stride - 1))
                    );
                    assert!(
                        (0..stride)
                            .map(|k| row.water.before(stride).has(k))
                            .eq(beside(1))
                    );
                    assert_eq!(row.water.into_iter().count(), row.water.count());
                }
            }
        }
    }
}
