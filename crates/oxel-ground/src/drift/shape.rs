//! Wind close to a ground that is not flat. A crest is faster, and what lies
//! behind an edge is slower.
//!
//! Everything here runs with the wind or against it, from one cell to the next,
//! and passes on at the edge of a tile what the next tile needs. So it costs the
//! same however far a wake reaches.
//!
//! Low hills follow Jackson and Hunt 1975 in the form of Kroy, Sauermann and
//! Herrmann 2002: drag grows with how far a place stands out over what lies up
//! and down the wind, and with its slope. Behind an edge that falls off too
//! steeply the air parts from the ground. Under the sheet that parts there it
//! hardly moves, and behind the sheet it comes back to speed.
use crate::drift::{CELL, CELLS, SIDE};

/// The numbers behind the wind along the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShapeParams {
    /// Slopes along which a place still looks up to an edge. The first is that of
    /// the sheet. A solid fence of 3 m had no wind along the ground behind it up to
    /// 5.4 times its height (Pena and others 2016), and air parts from ground that
    /// bends down by more than 10 to 12 degrees (Tabler 2003). Behind the fence 35,
    /// 50, 64 and 70 % of the wind was back at 7, 8, 9 and 10 heights, which is one
    /// minus the square of 5.5 heights over the distance.
    pub slopes: [f64; 4],
    /// Wakes grow narrower by this on both sides. A cube shelters 1.4 of its
    /// heights, and a block four times as wide 3.5 (Hosker 1981).
    pub narrows: f64,
    /// Lengths over which the ground around counts, m. Each is three times the last.
    pub reach: [f64; 5],
    /// The two numbers of the law for hills, from the wind over a dome of sand 30 m
    /// long and 2 m high: 3.4 +- 0.4 and 1.55 +- 0.05 (Claudin and others 2013).
    pub lift: f64,
    pub tilt: f64,
    /// Most that drag can grow by. The law is for slopes up to 0.3 or so.
    pub most: f64,
    /// So far under the ground a sheet is of no account, m.
    pub deep: f64,
    /// Power that turns the open share of a fence into the share of the speed right
    /// behind it.
    pub thins: f64,
}
impl ShapeParams {
    pub const CALIBRATED: Self = Self {
        slopes: [0.18, 0.12, 0.07, 0.04],
        narrows: 0.5,
        reach: [0.2, 0.6, 1.8, 5.4, 16.2],
        lift: 3.7,
        tilt: 1.55,
        most: 4.,
        deep: 100.,
        thins: 1.7,
    };
}
impl Default for ShapeParams {
    fn default() -> Self {
        Self::CALIBRATED
    }
}
const P: ShapeParams = ShapeParams::CALIBRATED;
const SLOPES: [f64; 4] = P.slopes;
const REACH: [f64; 5] = P.reach;

/// Something over a cell that lets some wind through or under it: a fence, a
/// truck, the crown of a tree.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Stands {
    /// From the ground to its top, m. 0 if nothing is there.
    pub high: f64,
    /// Share of the speed that is left right behind it.
    pub thin: f64,
}
impl Stands {
    /// A share of `open` of its face lets the wind through. Behind a fence of 3 m
    /// that was 0.375 open, 0.17 to 0.23 of the wind was left from 3 to 5 heights
    /// on (Pena and others 2016).
    pub fn new(high: f64, open: f64) -> Self {
        Self {
            high,
            thin: open.clamp(0., 1.).powf(P.thins),
        }
    }
}

/// What a tile tells its neighbours about the wind along one of its edges.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rim {
    /// Heights of the sheets that come down along [`SLOPES`], m.
    sheet: [f64; SLOPES.len()],
    /// Share of the wind that comes through what they come from.
    thin: f64,
    /// Means of the ground up the wind, over each [`REACH`], m.
    before: [f64; REACH.len()],
    /// The same down the wind.
    behind: [f64; REACH.len()],
}
impl Rim {
    /// Flat ground of this height without end.
    fn flat(top: f64) -> Self {
        Self {
            sheet: [top - P.deep; SLOPES.len()],
            thin: 0.,
            before: [top; REACH.len()],
            behind: [top; REACH.len()],
        }
    }
}

/// The way of the wind over a tile, and the order in which it meets the cells.
#[derive(Clone, Copy, Debug)]
pub struct Way {
    /// Share of what a cell gets through its faces along X and Z.
    pub share: [f64; 2],
    /// Metres from one cell to the next one.
    pub stride: f64,
    /// Whether it runs down an axis.
    pub back: [bool; 2],
}
impl Way {
    pub fn new(way: [f64; 2]) -> Self {
        let across = way[0].abs() + way[1].abs();
        Self {
            share: way.map(|k| k.abs() / across),
            stride: CELL / across,
            back: way.map(|k| k < 0.),
        }
    }
    /// The cell that the wind meets `[x, z]` cells after the corner where it
    /// comes in.
    pub fn cell(&self, [x, z]: [usize; 2]) -> usize {
        let turn = |k: usize, back: bool| if back { SIDE - 1 - k } else { k };
        turn(z, self.back[1]) * SIDE + turn(x, self.back[0])
    }
}

/// A side of a tile: the axis across it, and whether it lies at the high end.
pub type Side = (usize, bool);
pub const SIDES: [Side; 4] = [(0, false), (0, true), (1, false), (1, true)];
pub fn number((axis, high): Side) -> usize {
    2 * axis + usize::from(high)
}
/// The cell of a tile that is `k`th along a side.
pub fn along((axis, high): Side, k: usize) -> usize {
    let deep = if high { SIDE - 1 } else { 0 };
    if axis == 0 {
        k * SIDE + deep
    } else {
        deep * SIDE + k
    }
}

/// What lies across a side of a tile.
#[derive(Clone, Copy, Debug)]
pub enum Beyond<'a> {
    /// Flat ground without end.
    Open,
    /// More of the same, as behind the wall of a wind tunnel, or a tile that has
    /// not said yet.
    Alike,
    /// A tile with these rims along that side.
    Tile(&'a [Rim; SIDE]),
}

/// For each cell the share of the drag over flat ground, and the rims for the
/// neighbours.
pub fn over(
    tops: &[f64; CELLS],
    stands: &[Stands; CELLS],
    way: &Way,
    around: &[Beyond; 4],
) -> ([f64; CELLS], [[Rim; SIDE]; 4]) {
    // A frame of one cell around the tile, in the order of the wind.
    const WIDE: usize = SIDE + 2;
    let at = |x: usize, z: usize| z * WIDE + x;
    let mut frame = [Rim::default(); WIDE * WIDE];
    for side in SIDES {
        let (axis, high) = side;
        // The wind comes in where a side is low in its own order.
        let deep = if high == way.back[axis] { 0 } else { SIDE + 1 };
        for k in 0..SIDE {
            let place = if way.back[1 - axis] { SIDE - k } else { k + 1 };
            let i = if axis == 0 {
                at(deep, place)
            } else {
                at(place, deep)
            };
            frame[i] = match &around[number(side)] {
                Beyond::Tile(rims) => rims[k],
                _ => Rim::flat(tops[along(side, k)]),
            };
        }
    }
    let main = usize::from(way.share[1] > way.share[0]);
    let split = |far: usize, near: usize| if main == 0 { [far, near] } else { [near, far] };
    let index = |[x, z]: [usize; 2]| at(x + 1, z + 1);
    let (ahead, beside) = if main == 0 { (1, WIDE) } else { (WIDE, 1) };
    let [much, less] = [way.share[main], way.share[1 - main]];
    let step = way.stride;
    let across = Across::new([much, less]);
    let (mut sheets, mut drag) = ([0.; CELLS], [0.; CELLS]);
    // Whether the frame says something on the near side and on the far one.
    let told = [way.back[1 - main], !way.back[1 - main]]
        .map(|high| !matches!(around[number((1 - main, high))], Beyond::Alike));
    // Sheets along these two sides as they are without the neighbour there. If
    // each took the other into account, a wake across both would take a step for
    // each of its cells to become straight.
    let mut alone = [[[0.; SLOPES.len()]; SIDE]; 2];

    for far in 0..SIDE {
        for near in 0..SIDE {
            let place = split(far, near);
            let (i, cell) = (index(place), way.cell(place));
            let Stands { high, thin } = stands[cell];
            let top = tops[cell] + high;
            let (a, b) = (frame[i - ahead], frame[i - beside]);
            // The corners of the frame are empty.
            let last = near + 1 == SIDE;
            let left = (near > 0 || told[0] && far > 0).then(|| &frame[i - ahead - beside]);
            let right = (!last || told[1] && far > 0).then(|| &frame[i - ahead + beside]);
            let mut rim = frame[i];
            let falls = |beside| across.down([&a, &b], beside, step);
            let comes = falls([left, right]);
            rim.sheet = rise(comes, top);
            if near == 0 {
                alone[0][far] = rise(falls([None, right]), top);
            }
            if last {
                alone[1][far] = rise(falls([left, None]), top);
            }
            // The furthest sheet still knows what stands up the wind.
            let far_out = SLOPES.len() - 1;
            let before = if a.sheet[far_out] >= b.sheet[far_out] {
                a.thin
            } else {
                b.thin
            };
            rim.thin = if rim.sheet[far_out] <= top {
                thin
            } else {
                before
            };
            if high > 0. {
                // The wind that gets here finds its way under it or through it. How
                // fast it is there nobody has measured. So its drag falls with the
                // speed that is left behind, and is none in a solid wall.
                let calm = calm(&rise(comes, tops[cell]), tops[cell]) * (1. - before);
                drag[cell] = (1. - calm) * (1. - calm) * thin;
            }
            // What lets the wind through does not lift it as high.
            let sheet = tops[cell] + (rim.sheet[0] - tops[cell]) * (1. - rim.thin);
            for (k, reach) in REACH.into_iter().enumerate() {
                let mean = much * a.before[k] + less * b.before[k];
                rim.before[k] = (mean * reach + sheet * step) / (reach + step);
            }
            sheets[cell] = sheet;
            frame[i] = rim;
        }
    }
    for far in (0..SIDE).rev() {
        for near in (0..SIDE).rev() {
            let place = split(far, near);
            let (i, cell) = (index(place), way.cell(place));
            let (a, b) = (frame[i + ahead].behind, frame[i + beside].behind);
            let sheet = sheets[cell];
            for (k, reach) in REACH.into_iter().enumerate() {
                let mean = much * a[k] + less * b[k];
                frame[i].behind[k] = (mean * reach + sheet * step) / (reach + step);
            }
            if stands[cell].high <= 0. {
                drag[cell] = share(&frame[i], tops[cell], sheet);
            }
        }
    }
    let rims = SIDES.map(|side| {
        std::array::from_fn(|k| {
            let cell = along(side, k);
            let turn = |k: usize, back: bool| if back { SIDE - 1 - k } else { k };
            let place = [
                turn(cell % SIDE, way.back[0]),
                turn(cell / SIDE, way.back[1]),
            ];
            let mut rim = frame[index(place)];
            if side.0 != main {
                rim.sheet = alone[usize::from(place[1 - main] > 0)][place[main]];
            }
            rim
        })
    });
    (drag, rims)
}

/// How the wind crosses the row of cells before and the one beside.
struct Across {
    /// Shares that a cell takes from the cell ahead of it and from the one beside.
    much: [f64; 2],
    /// How far it blows from the line of cells to a diagonal, 0 to 1.
    turned: f64,
    /// Narrowing over each metre for a step down to the left and to the right, over
    /// the way in cells between the middle of the wind and the places there.
    narrows: [f64; 2],
}
impl Across {
    fn new([much, less]: [f64; 2]) -> Self {
        let long = much.hypot(less);
        // Straight ahead both places lie one cell to the side, in the row before. On
        // a diagonal they are the two cells that the wind comes from, 0.7 cells to
        // each side. Between the two they move from one to the other, so that both
        // flanks of a wake are alike.
        let ways = [(much * much + less.powi(3) / much) / long, much / long];
        Self {
            much: [much, less],
            turned: less / much,
            narrows: ways.map(|way| P.narrows / CELL / way),
        }
    }
    /// The sheets one cell further down the wind than the cells `ahead` and `beside`.
    /// `corners` lie to the left and right in the row of the one ahead, where known.
    fn down(
        &self,
        [ahead, beside]: [&Rim; 2],
        corners: [Option<&Rim>; 2],
        step: f64,
    ) -> [f64; SLOPES.len()] {
        let [left, right] = corners.map(|c| c.unwrap_or(ahead));
        std::array::from_fn(|k| {
            let [a, b] = [ahead, beside].map(|rim| rim.sheet[k]);
            let mean = self.much[0] * a + self.much[1] * b;
            let to = |from: f64, end: f64| from + self.turned * (end - from);
            let lost = [to(left.sheet[k], b), to(right.sheet[k], a)];
            let lost = (0..2).map(|i| self.narrows[i] * (mean - lost[i]));
            mean - step * lost.fold(0., f64::max) - SLOPES[k] * step
        })
    }
}
/// The sheets over a place of this height that they come down to.
fn rise(mut sheets: [f64; SLOPES.len()], top: f64) -> [f64; SLOPES.len()] {
    for sheet in &mut sheets {
        *sheet = sheet.max(top - P.deep);
    }
    let first = sheets[0];
    if first > top {
        // The sheets further out begin at the first one.
        sheets
            .iter_mut()
            .for_each(|sheet| *sheet = sheet.max(first));
    }
    sheets[0] = first.max(top);
    sheets
}

/// Drag at a place over that on flat ground.
fn share(rim: &Rim, top: f64, sheet: f64) -> f64 {
    let out: f64 = (0..REACH.len())
        .map(|k| (2. * sheet - rim.before[k] - rim.behind[k]) / REACH[k])
        .sum();
    let slope = (rim.behind[1] - rim.before[1]) / (2. * REACH[1]);
    // Linearise the speed-up (Jackson and Hunt 1975) and square for drag so steeper
    // crests do not compress under a concave square root.
    let speed = 1. + 0.5 * (P.lift / std::f64::consts::PI * 3_f64.ln() * out + P.tilt * slope);
    let calm = calm(&rim.sheet, top) * (1. - rim.thin);
    let speed = speed.clamp(0., P.most.sqrt()) * (1. - calm);
    speed * speed
}

/// Share of the speed that is missing behind an edge.
fn calm(sheets: &[f64; SLOPES.len()], top: f64) -> f64 {
    let over = sheets.map(|sheet| sheet - top);
    if over[0] > 0. {
        return 1.;
    }
    let Some(k) = (1..SLOPES.len()).find(|&k| over[k] > 0.) else {
        return 0.;
    };
    // Two sheets from one edge lie the further apart the further it is. So the
    // slope at which it is in line with this place follows from any two of them,
    // and the first one no longer remembers it.
    let near = k.max(2);
    let far = (over[near] - over[near - 1]) / (SLOPES[near - 1] - SLOPES[near]);
    let slope = (SLOPES[k] + over[k] / far).min(SLOPES[0]);
    let last = SLOPES[SLOPES.len() - 1].powi(2);
    (slope * slope - last) / (SLOPES[0] * SLOPES[0] - last)
}
