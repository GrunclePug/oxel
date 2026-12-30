//! From what has changed to the places of a mesh that show it. A tile names its cells,
//! and nobody asks the places that read others.
//!
//! What a place reads is in [`crate::view`] and [`crate::projection`]. Whoever lets it
//! read more adds that here, or pictures stay behind the land.
use crate::{
    atlas::{Atlas, CellMask, Changed, Key, SIDE, StampIndex, add, weathering::Paint},
    mesh::{AROUND, Asks, GROUND, Grid, WATER},
    projection::reads,
};

const ALL: i128 = SIDE as i128;
/// Cells beside a tile that its bits have room for. No place reads farther up to the
/// level that has one in every eighth cell.
const MARGIN: i128 = 24;
/// From this level on, a tile is no wider than two places are apart.
const SPARSE: usize = 4;

/// What has changed since the level looked that has not done so for longest. It keeps its
/// room for the next picture.
#[derive(Default)]
pub(crate) struct News {
    changed: Vec<Changed>,
    tiles: Vec<Tile>,
    coasting: Vec<Key>,
}

/// A tile that has changed, with all that every level asks of it.
struct Tile {
    key: Key,
    shows: u64,
    solid: u64,
    /// Fine cells along a side of its cells, as a power of two.
    level: usize,
    /// How many cells of the tiles beside it (at -X, +X, -Z and +Z) read the level of
    /// its water. Water in a large cell stands at one level, and falls towards the cells
    /// beside all of it.
    sides: [i128; 4],
    /// Whether the shape of finer cells was put away on it or right beside it. It
    /// follows the slope between all cells around, so its places read also those across
    /// a corner.
    wide: bool,
    /// What [`StampIndex::cells`] says for the levels that look each time.
    since: u64,
    cells: [CellMask; 2],
}
impl Tile {
    fn cells(&self, index: &StampIndex, since: u64) -> [CellMask; 2] {
        if since == self.since {
            self.cells
        } else {
            index.cells(self.key, since)
        }
    }
}

/// The cells of a tile as bits, with as much room around them.
type Cells = [u64; WIDE];
const WIDE: usize = (ALL + 2 * MARGIN) as usize;

fn cells(mask: CellMask) -> Cells {
    std::array::from_fn(
        |z| match z.checked_sub(MARGIN as usize).filter(|&z| z < SIDE) {
            Some(z) => u64::from(mask.row(z)) << MARGIN,
            None => 0,
        },
    )
}
/// All cells that lie as far from one of these as one of `by` says along each axis.
fn spread(cells: &Cells, by: impl Iterator<Item = i128> + Clone) -> Cells {
    let shift = |word: u64, d: i128| if d < 0 { word >> -d } else { word << d };
    let mut wide = [0; WIDE];
    for (wide, &word) in wide.iter_mut().zip(cells).filter(|(_, word)| **word != 0) {
        *wide = by.clone().fold(0, |sum, d| sum | shift(word, d));
    }
    let mut out = [0; WIDE];
    for (z, &word) in wide.iter().enumerate().filter(|(_, word)| **word != 0) {
        by.clone()
            .for_each(|d| out[(z as i128 + d) as usize] |= word);
    }
    out
}
/// Each of these and the four beside it, or if it is `wide` the eight around it.
fn beside(cells: &Cells, wide: bool) -> Cells {
    if wide {
        spread(cells, -1..=1)
    } else {
        cross(cells)
    }
}
fn cross(cells: &Cells) -> Cells {
    std::array::from_fn(|z| {
        let beside = |z: Option<usize>| z.and_then(|z| cells.get(z)).copied().unwrap_or(0);
        let own = cells[z];
        own | own << 1 | own >> 1 | beside(z.checked_sub(1)) | beside(Some(z + 1))
    })
}
/// Every bit whose place is a multiple of `2^level`, one after the other.
fn every(mut word: u64, level: usize) -> u64 {
    for _ in 0..level {
        word &= 0x5555_5555_5555_5555;
        for (by, keep) in [
            (1, 0x3333_3333_3333_3333),
            (2, 0x0f0f_0f0f_0f0f_0f0f),
            (4, 0x00ff_00ff_00ff_00ff),
            (8, 0x0000_ffff_0000_ffff),
            (16, 0x0000_0000_ffff_ffff),
        ] {
            word = (word | word >> by) & keep;
        }
    }
    word
}

/// The places whose own cell lies between two others along an axis.
fn over([first, last]: [i128; 2], level: usize) -> [i128; 2] {
    [(first + (1 << level) - 1) >> level, last >> level]
}

impl StampIndex {
    pub fn news(
        &self,
        map: &Atlas,
        [x, z]: [[i128; 2]; 2],
        [since, last]: [u64; 2],
        News {
            mut changed,
            mut tiles,
            mut coasting,
        }: News,
    ) -> News {
        self.changed(
            [x[0] >> 4, z[0] >> 4],
            [x[1] >> 4, z[1] >> 4],
            since,
            &mut changed,
        );
        tiles.clear();
        tiles.extend(changed.iter().map(|&Changed { key, shows, solid }| Tile {
            key,
            shows,
            solid,
            level: 0,
            sides: [1; 4],
            wide: false,
            since: last,
            cells: Default::default(),
        }));
        let level = |key: Key| map.ids.get(&key).map_or(0, |&i| map.patches[i].level);
        crate::workers::each(&mut tiles, 16, |_, t| {
            t.level = level(t.key);
            t.sides = [[-1, 0], [1, 0], [0, -1], [0, 1]].map(|[x, z]| 1 << level(add(t.key, x, z)));
            t.wide = shapes_near(map, t.key);
            t.cells = self.cells(t.key, last);
        });
        // Bed drag changes the sampled velocity even when no stored
        // column was edited. Leave the physics and the terrain asleep.
        coasting.clear();
        if since < map.serial && !map.drifts.is_empty() {
            map.drifts
                .within([x[0] >> 4, z[0] >> 4], [x[1] >> 4, z[1] >> 4], |k| {
                    coasting.push(k)
                });
        }
        News {
            changed,
            tiles,
            coasting,
        }
    }
}
impl News {
    /// Ask the places of a level that show something of it.
    pub fn ask(&self, index: &StampIndex, since: u64, asks: &mut Asks) {
        let grid = asks.grid;
        let [x, z] = grid.cells();
        let near = |k: Key| {
            [(k[0], x), (k[1], z)]
                .iter()
                .all(|&(k, [first, last])| k * ALL <= last && k * ALL + ALL > first)
        };
        for t in self.tiles.iter().filter(|t| t.shows > since && near(t.key)) {
            match grid.level.checked_sub(grid.finer) {
                None => between_cells(index, t, since, asks),
                Some(level) if level < SPARSE => on_cells(index, t, since, level, asks),
                Some(level) => far_apart(index, t, since, level, asks),
            }
        }
        if since < index.serial() {
            // At cell centres velocity is local. Between centres the
            // four enclosing cells contribute to the interpolation.
            let by = grid.finer.saturating_sub(grid.level);
            for &key in self.coasting.iter().filter(|&&k| near(k)) {
                asks.square(
                    key.map(|k| {
                        let first = k * ALL;
                        if by == 0 {
                            places(&grid, [first, first + ALL - 1])
                        } else {
                            [((first - 1) << by) + 1, ((first + ALL) << by) - 1]
                        }
                    }),
                    WATER,
                );
            }
        }
        let (paint, serial) = index.paint();
        let wide = Paint::WIDE * ALL;
        for block in paint.blocks(
            [[x[0] >> 4, z[0] >> 4], [x[1] >> 4, z[1] >> 4]],
            since,
            serial,
        ) {
            let reach = match grid.level.checked_sub(grid.finer) {
                None => 2,
                Some(level) => reads(level).fold(1, i128::max),
            };
            asks.square(
                block.map(|k| places(&grid, [k * ALL - reach, k * ALL + wide - 1 + reach])),
                WATER | GROUND,
            );
        }
    }
}

/// The places over the cells from the first to the last.
fn places(grid: &Grid, [first, last]: [i128; 2]) -> [i128; 2] {
    match grid.level.checked_sub(grid.finer) {
        Some(level) => over([first, last], level),
        None => [first, last + 1].map(|c| c << (grid.finer - grid.level)),
    }
}

/// The places whose water reads the level of any cell in the tile.
fn ask_water(t: &Tile, asks: &mut Asks) {
    let [w, e, n, s] = t.sides;
    let [x, z] = t.key.map(|k| [k * ALL, k * ALL + ALL - 1]);
    let grid = asks.grid;
    asks.square(
        [places(&grid, [x[0] - w, x[1] + e]), places(&grid, z)],
        WATER,
    );
    asks.square(
        [places(&grid, x), places(&grid, [z[0] - n, z[1] + s])],
        WATER,
    );
    if t.wide {
        asks.square(
            [x, z].map(|[first, last]| places(&grid, [first - 1, last + 1])),
            WATER,
        );
    }
}

/// Places in the middles of cells, up to eight cells apart.
fn on_cells(index: &StampIndex, t: &Tile, since: u64, level: usize, asks: &mut Asks) {
    let [water, solid] = t.cells(index, since);
    let first = t.key.map(|k| k * ALL);
    let put = |asks: &mut Asks, cells: Cells, what: u8| {
        for (z, &word) in cells
            .iter()
            .enumerate()
            .step_by(1 << level)
            .filter(|(_, word)| **word != 0)
        {
            let [x, z] = [first[0] - MARGIN, first[1] - MARGIN + z as i128].map(|c| c >> level);
            asks.places(z, x, every(word, level), what);
        }
    };
    if t.level == 0 && t.sides == [1; 4] && !water.all() {
        put(asks, beside(&cells(water), t.wide), WATER);
    } else {
        ask_water(t, asks);
    }
    if t.solid <= since {
        return;
    }
    if solid.all() {
        let grid = asks.grid;
        let far = |level: usize| reads(level).fold(1, i128::max);
        for (far, what) in [(1, GROUND), (far(level), AROUND)] {
            asks.square(
                first.map(|c| places(&grid, [c - far, c + ALL - 1 + far])),
                what,
            );
        }
        return;
    }
    let solid = cells(solid);
    put(asks, beside(&solid, t.wide), GROUND);
    if level > 0 {
        put(asks, spread(&solid, reads(level)), AROUND);
    }
}

/// Places that are as far apart as a tile is wide, or farther. Most tiles lie between
/// all cells that any of them reads.
fn far_apart(index: &StampIndex, t: &Tile, since: u64, level: usize, asks: &mut Asks) {
    ask_water(t, asks);
    if t.solid <= since {
        return;
    }
    let [_, solid] = t.cells(index, since);
    if index.stored {
        // A vertex averages all edited ground in its half-open square,
        // including cuts that touch none of the usual sample locations.
        let half = 1_i128 << (level - 1);
        asks.square(
            t.key
                .map(|k| over([k * ALL - half + 1, k * ALL + ALL - 1 + half], level)),
            GROUND,
        );
    }
    // Which place reads the tile from so many cells away, and which of its cells.
    let from = |axis: usize, away: i128| {
        let first = t.key[axis] * ALL;
        let place = (first - away + (1 << level) - 1) >> level;
        let cell = (place << level) + away - first;
        (cell < ALL).then_some((place, cell as usize))
    };
    let mut ask = |x: Option<(i128, usize)>, z: Option<(i128, usize)>, what: u8| {
        if let (Some((x, i)), Some((z, j))) = (x, z)
            && solid.contains(i + SIDE * j)
        {
            asks.places(z, x, 1, what);
        }
    };
    for z in -1..=1 {
        for x in (-1..=1).filter(|&x| t.wide || x == 0 || z == 0) {
            ask(from(0, x), from(1, z), GROUND);
        }
    }
    for z in reads(level) {
        reads(level).for_each(|x| ask(from(0, x), from(1, z), AROUND));
    }
}

/// Places closer together than cells. One between two cells reads both, and one in the
/// middle of a cell also those beside it.
fn between_cells(index: &StampIndex, t: &Tile, since: u64, asks: &mut Asks) {
    let by = asks.grid.finer - asks.grid.level;
    let [mut water, solid] = t.cells(index, since);
    // A large cell has one level.
    if t.level > 0 {
        water = CellMask::ALL;
    }
    // The shape of finer cells that were put away follows the slope between the cells
    // around, and cells much finer than these see farther beside themselves.
    let far = asks.grid.finer > 1 || t.wide;
    let reach = |[first, last]: [i128; 2]| {
        if far {
            [((first - 2) << by) + 1, ((last + 2) << by) - 1]
        } else {
            [(first - 1) << by, (last + 1) << by]
        }
    };
    let first = t.key.map(|k| k * ALL);
    for (mask, what) in [(water, WATER), (solid, GROUND)] {
        if mask.all() {
            asks.square(first.map(|c| reach([c, c + ALL - 1])), what);
            continue;
        }
        for z in 0..SIDE {
            let mut row = mask.row(z);
            let rows = reach([first[1] + z as i128; 2]);
            // Cells side by side go together.
            while row != 0 {
                let start = row.trailing_zeros();
                let long = (row >> start).trailing_ones();
                let x = first[0] + i128::from(start);
                asks.square([reach([x, x + i128::from(long) - 1]), rows], what);
                row &= (u32::from(u16::MAX) << (start + long)) as u16;
            }
        }
    }
}
/// Whether the shape of finer cells was put away on a tile or right beside it.
fn shapes_near(map: &Atlas, key: Key) -> bool {
    let [first, last] = [-2, ALL + 1].map(|d| map.split.leaf(key.map(|k| k * ALL + d)));
    !map.reliefs.is_empty()
        && (first[0]..=last[0]).any(|x| {
            map.reliefs
                .range([x, first[1]]..=[x, last[1]])
                .next()
                .is_some()
        })
}
