//! The ground as a picture has it: nested levels of square pieces around an observer,
//! each level with twice the distance between its vertices, and updates that read only
//! what has changed.
//!
//! - Every vertex of level `l` sits on the lattice of cell centres of the body, at
//!   `((g << l) + 0.5) * CELL` along both axes, so every other vertex of a level is one of
//!   the next level as well.
//! - Where the ground has finer cells the lattice is finer by the same powers of two:
//!   `finer` levels lie inside the one with a vertex per cell, and level `l` has a vertex
//!   every `CELL * 2^(l - finer)`. The offset stays `0.5 * CELL`.
//! - A piece has [`QUADS`] by [`QUADS`] squares of a level and lies still on the ground.
//!   Its vertices hold what the ground shows there at this level, and change only when
//!   that does. Where the observer stands is not in them.
//! - Towards its edge a level turns into the next one, vertex by vertex, and there it is
//!   that one. The graphics card does this out of both pieces, and `blend` does the same
//!   for a single question. So levels meet without a gap or a step, whatever they show.
//! - `origin.local[1]` does not count. Cells reach to `2^120`, and places beyond are
//!   taken for the last ones.

use crate::projection::Optics;
use crate::view::Wet;
use crate::{CELL, Location, Mesh, TerrainSample};

#[cfg(test)]
mod anew;
mod asks;
mod bank;
mod patch;
pub(crate) use patch::MovingPosts;
mod pieces;
mod read;
#[cfg(test)]
mod tests;
pub(crate) use asks::{AROUND, Asks, GROUND, Grid, WATER};
use asks::{Bits, Row};
pub use patch::MeshPatch;
use pieces::Held;
pub use pieces::{POSTS, Piece, QUADS};

const MAX_LEVELS: usize = 20;
/// No level has more places along a side of its table.
const MAX_STRIDE: usize = 191;
// 512 * 9/64 m = 72 m. The picture is drawn around the anchor in single precision, which
// is 8 micrometres at this distance.
const ANCHOR_REBASE_CELLS: u128 = 512;
const HALF_CELL: f64 = 0.5 * CELL; // 9/128 m, exact in binary
const MAX_COORD_CELL: i128 = 1_i128 << 120;
/// The first level shows the ground as it is for more than 3 m around the observer.
const MIN_UNMORPHED_CELLS: f64 = 21.5;
const MIN_RADIUS_M: f64 = 1.0;
const MAX_RADIUS_M: f64 = 100_000.0;
/// How far the grid of a level may lie off the observer, in its steps, see [`snap`].
const SLACK: f64 = 1.25;

/// The observer stands on a grid of so many parts of a step in each level. So the distance
/// to a vertex is exact in single precision, and two pieces side by side agree on it.
const PARTS: f64 = 1024.0;

/// Depth in metres from which one sees water. The shader of the water drops thinner films.
pub(crate) const WET_EPS: f32 = 1e-5;

/// What a mesh is made from. Every place it asks for is the centre of a cell,
/// unless it has [`Self::finer`] levels.
pub(crate) trait Land {
    /// What has changed in some part of the land since some revision.
    type News: Sync;
    /// How many levels of the mesh have more than a vertex per cell. Then a place
    /// can also lie between the centres.
    fn finer(&self) -> usize {
        0
    }
    /// A closed view can discard a grid before all rows are ready.
    fn cancelled(&self) -> bool {
        false
    }
    /// Someone who reads many places one after the other, best along rows.
    fn reader(&self) -> impl Reads;
    /// The latest revision of all.
    fn serial(&self) -> u64;
    /// The oldest revision from which all changes are still known.
    fn history_start(&self) -> u64 {
        0
    }
    /// All that has changed after the first revision, by the first and the last cell
    /// along both axes in between which somebody asks for it. Most will ask for what
    /// has changed after the second one.
    fn news(&self, cells: [[i128; 2]; 2], since: [u64; 2]) -> Self::News;
    /// Take the room of them back when nobody asks any more.
    fn forget(&self, _: Self::News) {}
    /// Ask all places that show something of it. More of them do no harm, and one
    /// that is missing stays as it was.
    fn ask(&self, news: &Self::News, since: u64, asks: &mut Asks);
    /// Whether nothing has ever changed so many metres around. It takes long to
    /// make such land for the first time, and it looks the same later.
    fn untouched(&self, _: Location, _half_m: f64) -> bool {
        false
    }
}

/// Reads what places show.
pub(crate) trait Reads {
    fn sample(&mut self, at: Location) -> TerrainSample;
    /// The same without the free water.
    fn ground(&mut self, at: Location) -> TerrainSample {
        self.sample(at)
    }
    /// Average stored changes across the area served by a distant vertex.
    fn distant(&self, _: Location, _: usize, _: &mut f64) {}
    /// The free water alone.
    fn water(&mut self, at: Location) -> Wet;
    /// What covers the square of a vertex at a level of the mesh, from the water
    /// in its snow, its height and what covers its centre.
    fn project(&mut self, at: Location, level: usize, own: [f64; 2], centre: Optics) -> Optics;
}

/// A moment of the world: the serial of its latest change, and its clock in
/// seconds.
#[derive(Clone, Copy)]
pub(crate) struct Moment {
    pub serial: u64,
    pub time: f64,
}

/// When a level looks for changes. What changes far away is refreshed less
/// often: every level half as often as the one inside it and in another tick
/// of 1/60 s, down to the few vertices beyond the fifth, which share theirs.
#[derive(Clone, Copy, Default)]
struct Watch {
    /// Levels inside the one with a vertex per cell.
    finer: usize,
    /// The world at the latest update and at the one before.
    now: Option<Moment>,
    last: Option<Moment>,
}

impl Watch {
    /// Start an update at `now`. Without a moment every level is brought up to
    /// date, and so it is while the world's clock stands still.
    fn advance(&mut self, now: Option<Moment>) {
        self.last = std::mem::replace(&mut self.now, now);
    }
    /// Whether the turn of a level has come since the latest update.
    fn due(&self, level: usize) -> bool {
        // The inner levels, out to 11 m, follow every update.
        let Some(far) = level.checked_sub(2 + self.finer) else {
            return true;
        };
        let (Some(last), Some(now)) = (self.last, self.now) else {
            return true;
        };
        let period = f64::from(2_u32 << far.min(3));
        // Turns change halfway between two ticks, whatever the rounding.
        let turn = |m: Moment| ((60. * m.time + 1.5 - 0.5 * period) / period).floor();
        now.time == last.time || turn(now) != turn(last)
    }
}

/// The free water of one place, as it goes into a vertex.
#[derive(Clone, Copy, Default, PartialEq)]
struct Free {
    raw: f64,
    liquid: f64,
    normal: [f32; 3],
    sediment: [f32; 4],
    flow: [f32; 2],
}
impl Free {
    #[inline]
    fn of(w: &Wet) -> Self {
        Self {
            raw: w.water,
            liquid: clamp_nonneg(w.liquid),
            normal: normalize_or_up(w.normal),
            sediment: w.sediment.map(|v| finite_or_zero(v) as f32),
            flow: w.flow.map(|v| finite_or_zero(v) as f32),
        }
    }
}

/// Everything else that shows in one place, made sound once.
#[derive(Clone, Copy, Default, Debug)]
struct PackedSample {
    height: f64,
    snow_swe: f64,
    normal: [f32; 3],
    packed_label: u32,
    attrs: [f32; 29],
}

impl PackedSample {
    #[inline]
    fn optics(&self) -> Optics {
        let a = &self.attrs;
        Optics {
            snow: [0.; 2],
            material: [a[2], a[3], a[4], a[5]],
            rock: [a[20], a[21]],
            wet: a[17],
            banks: [0.; 2],
        }
    }

    #[inline]
    fn bitwise_eq(&self, other: &Self) -> bool {
        let same = |a: &[f32], b: &[f32]| a.iter().zip(b).all(|(a, b)| a.to_bits() == b.to_bits());
        self.height.to_bits() == other.height.to_bits()
            && self.snow_swe.to_bits() == other.snow_swe.to_bits()
            && self.packed_label == other.packed_label
            && same(&self.normal, &other.normal)
            && same(&self.attrs, &other.attrs)
    }

    #[inline]
    fn from_sample(s: &TerrainSample) -> Self {
        let snow = clamp_nonneg(s.snow);
        let snow_swe = clamp_nonneg(s.snow_swe);
        Self {
            height: finite_or_zero(s.height),
            snow_swe,
            normal: normalize_or_up(s.normal),
            packed_label: pack_label(normalize_or_up(s.label_normal)),
            attrs: [
                finite_or_zero(s.asphalt) as f32,
                finite_or_zero(s.bedrock) as f32,
                finite_or_zero(s.material[0]) as f32,
                finite_or_zero(s.material[1]) as f32,
                finite_or_zero(s.material[2]) as f32,
                finite_or_zero(s.material[3]) as f32,
                finite_or_zero(s.soil[0]) as f32,
                finite_or_zero(s.soil[1]) as f32,
                finite_or_zero(s.soil[2]) as f32,
                finite_or_zero(s.soil[3]) as f32,
                finite_or_zero(s.transport[0]) as f32,
                finite_or_zero(s.transport[1]) as f32,
                finite_or_zero(s.transport[2]) as f32,
                finite_or_zero(s.overburden) as f32,
                snow as f32,
                finite_or_zero(s.turf[0]) as f32,
                snow_swe as f32,
                finite_or_zero(s.moisture) as f32,
                finite_or_zero(s.compaction) as f32,
                finite_or_zero(s.rut) as f32,
                finite_or_zero(s.substrate[0]) as f32,
                finite_or_zero(s.substrate[1]) as f32,
                finite_or_zero(s.snow_transport[0]) as f32,
                finite_or_zero(s.snow_transport[1]) as f32,
                finite_or_zero(s.weather) as f32,
                finite_or_zero(s.turf[1]) as f32,
                finite_or_zero(s.turf[2]) as f32,
                finite_or_zero(s.turf[3]) as f32,
                finite_or_zero(s.crowns) as f32,
            ],
        }
    }
}

/// How large a level is and where it turns into the next one, in its own steps.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
struct Shape {
    /// It begins to turn so far from the observer, and is the next level from `end` on.
    /// The last one never turns.
    start: f64,
    end: f64,
    /// Its grid has so many places to each side of the middle.
    half: usize,
    /// So many of them around the middle lie under finer levels, and nobody needs them.
    hole: Option<usize>,
    /// The last level ends so many places from the middle.
    rim: Option<usize>,
    /// It never has more pieces along a side.
    wide: usize,
}

impl Shape {
    fn stride(&self) -> usize {
        2 * self.half + 1
    }
}

/// Where the levels lie of a mesh that has so many of them.
fn shapes(detail: u8, finer: usize, levels: usize) -> impl Iterator<Item = Shape> {
    let mut inside: Option<Shape> = None;
    (0..levels).map(move |level| {
        let n = quads(detail, finer, level);
        let end = (n / 2) as f64 - 1.5;
        // A piece ends up to its own width later than its level has to. All of that is the
        // next level already, so that one may not turn before.
        let covered = inside.map_or(0., |i| 0.5 * (i.end + QUADS as f64));
        let start = (end - band(detail, finer, level, n)).max(covered);
        debug_assert!(end - start >= 4.);
        // Nobody asks for a place where the level inside has not begun to turn, but for its
        // two neighbours there and one more beside those.
        let hole = inside.map(|i| (0.5 * i.start - 1.75 - SLACK) as usize);
        let shape = if level + 1 == levels {
            Shape {
                start: f64::INFINITY,
                end,
                half: n / 2 + 1,
                hole,
                rim: Some(n / 2),
                wide: (n - 1) / QUADS + 2,
            }
        } else {
            // A step beyond the last piece that shows, which begins no farther than `end`.
            let half = (end + (QUADS + 1) as f64 + SLACK).ceil() as usize;
            Shape {
                start,
                end,
                half,
                hole,
                rim: None,
                wide: (n - 3 + 2 * QUADS).div_ceil(QUADS) - 1,
            }
        };
        inside = Some(shape);
        shape
    })
}

/// What a picture has read of the land, stored inside `Mesh::cache`.
#[derive(Default)]
pub(crate) struct Cache {
    watch: Watch,
    detail: u8,
    levels: Vec<Level>,
    /// The pieces of all levels, whether there are any now or not.
    held: Vec<Held>,
    /// Where a mesh that is made anew shall have its anchor and its levels.
    #[cfg(test)]
    pub(crate) stands: Option<(Location, Vec<[i128; 2]>)>,
    /// How many places the latest update has asked for.
    places: usize,
    /// Whether an update has looked at the land and has still to draw it.
    begun: bool,
    /// Room for what the reading finds out.
    found: Vec<read::Found>,
    /// Places that two grids ask for at once.
    shared: Vec<read::Shared>,
}

impl Cache {
    /// Whether an update has looked at the land and has still to draw it.
    pub(crate) fn begun(&self) -> bool {
        self.begun
    }
    pub(crate) fn places(&self) -> usize {
        self.places
    }
    /// Serial of the world at the latest update, 0 before the first.
    pub(crate) fn serial(&self) -> u64 {
        self.watch.now.map_or(0, |m| m.serial)
    }
}

#[derive(Default)]
struct Level {
    level: usize,
    /// Levels inside the one with a vertex per cell.
    finer: usize,
    shape: Shape,
    /// The middle of its grid in steps of the level, always even, if it has a place.
    middle: Option<[i128; 2]>,
    /// The observer, in whole steps and what is left.
    at: [(i128, f64); 2],
    /// The first and the last piece along both axes, in widths of a piece.
    pieces: [[i128; 2]; 2],
    /// Its first one of all pieces that the mesh holds.
    first: usize,

    // What is known, by row and column of the grid, each counted around its end.
    samples: Vec<PackedSample>,
    waters: Vec<Free>,
    /// What covers the square of a place.
    squares: Vec<Optics>,
    rows: Vec<Row>,
    /// Whether any row asks for something.
    asks: bool,
    /// Serial of the world when this level last looked for changes.
    looked: u64,
}

impl Level {
    fn stride(&self) -> usize {
        self.shape.stride()
    }
    fn grid(&self) -> Grid {
        let half = self.shape.half as i128;
        Grid::new(
            self.level,
            self.finer,
            self.middle.unwrap_or_default().map(|m| m - half),
            self.stride(),
        )
    }
    /// Lay the grid around another middle. What was read of places that are still in it stays.
    fn lay(&mut self, middle: [i128; 2]) {
        let old = self.grid();
        self.middle = Some(middle);
        let new = self.grid();
        let end = self.stride() as i128 - 1;
        let stays = new.span(old.origin[0], old.origin[0] + end);
        for (tz, row) in self.rows.iter_mut().enumerate() {
            let of = |grid: &Grid| grid.origin[1] + grid.along(1, tz) as i128;
            let stays = if of(&old) == of(&new) {
                stays
            } else {
                Bits::default()
            };
            (row.known, row.stale) = (row.known.and(stays), row.stale.and(stays));
        }
    }
    /// The first and the last piece along an axis that show something of this level.
    fn reach(&self, axis: usize) -> [i128; 2] {
        let wide = QUADS as i128;
        let [first, last] = match self.shape.rim {
            Some(rim) => [-1, 1]
                .map(|side| self.middle.expect("it lies somewhere")[axis] + side * rim as i128),
            None => {
                let ((whole, part), end) = (self.at[axis], self.shape.end);
                [
                    whole + (part - end).floor() as i128,
                    whole + (part + end).ceil() as i128,
                ]
            }
        };
        [
            first.div_euclid(wide),
            (last + wide - 1).div_euclid(wide) - 1,
        ]
    }
    /// The places from the first to the last that no level but the finer ones shows.
    fn hole(&self, axis: usize) -> Option<[i128; 2]> {
        let middle = self.middle?[axis];
        self.shape
            .hole
            .map(|h| [middle - h as i128, middle + h as i128])
    }
    /// Ask for all places that nobody has read, and leave out what nobody needs.
    fn settle_asks(&mut self, grid: &Grid, advance: [i128; 2]) {
        let end = self.stride() as i128 - 1;
        let all = grid.span(grid.origin[0], grid.origin[0] + end);
        let hole = self
            .hole(0)
            .map_or(Bits::default(), |[a, b]| grid.span(a, b));
        let holes = self.hole(1).unwrap_or([1, 0]);
        // Every piece, in every direction, and the two neighbours a
        // thin film can read. These always come before the next strip.
        let wide = QUADS as i128;
        let edges = self.pieces.map(|[a, b]| [a * wide - 2, (b + 1) * wide + 2]);
        let [[left, right], seen_rows] = edges;
        let seen = grid.span(left, right);
        let travel = advance[0].abs() + advance[1].abs();
        let mut spare = travel.min(wide) as usize * grid.stride;
        self.asks = false;
        for (tz, row) in self.rows.iter_mut().enumerate() {
            let z = grid.origin[1] + grid.along(1, tz) as i128;
            let within = |[a, b]: [i128; 2]| (a..=b).contains(&z);
            let need = if within(holes) {
                all.without(hole)
            } else {
                all
            };
            let seen = if within(seen_rows) {
                need.and(seen)
            } else {
                Bits::default()
            };
            let late = row.water.or(row.ground).or(row.around).without(seen);
            row.stale = row.stale.or(late.and(row.known)).and(need);
            row.known = row.known.without(late);
            row.fresh = seen.without(row.known);
            spare = spare.saturating_sub(row.fresh.count());
            row.stale = row.stale.without(row.fresh);
            let known = seen.and(row.known);
            row.water = row.water.and(known);
            row.ground = row.ground.and(known);
            row.around = row.around.and(known).without(row.ground);
            self.asks |= [row.fresh, row.water, row.ground, row.around]
                .iter()
                .any(Bits::any);
        }
        // Spread the cost of a piece over the approach. Fill at most
        // a line per step travelled on this grid, nearest line first,
        // charging newly visible places against that allowance. Never
        // try to keep an unseen, changing strip up to date.
        for d in 1..=wide {
            for axis in 0..2 {
                if spare < grid.stride {
                    return;
                }
                let place = match advance[axis].signum() {
                    -1 => edges[axis][0] - d,
                    1 => edges[axis][1] + d,
                    _ => continue,
                };
                let Some(i) = grid.at_axis(axis, place) else {
                    continue;
                };
                let added = if axis == 1 {
                    let row = &mut self.rows[i];
                    row.fresh = seen.without(row.known).without(row.stale);
                    row.fresh.count()
                } else {
                    let mut n = 0;
                    for z in
                        seen_rows[0].max(grid.origin[1])..=seen_rows[1].min(grid.origin[1] + end)
                    {
                        let row = &mut self.rows[grid.row(z).expect("in the grid")];
                        if !row.known.has(i) && !row.stale.has(i) {
                            row.fresh.add(i);
                            n += 1;
                        }
                    }
                    n
                };
                self.asks |= added > 0;
                spare -= added;
            }
        }
    }
}

/// The first half of an update of the mesh: read what the land shows into the grids.
/// [`draw`] makes pieces of it and needs no land but what is `untouched`. All places are
/// looked at that have changed or are new.
///
/// - **What has changed says so**: a place that was here before is read again only if
///   [`Land::ask`] names it. Every change has a revision above all that came before, and
///   the land gives all that is later than the latest look of a level.
/// - **Refresh**: `now` is the moment of the world that `sample` shows. Changes
///   beyond 11 m then show within 16/60 s of its clock, and at once when that
///   stands still or when `now` is `None`. All of a level shows one moment.
/// - **Another land**: reset `out.cache` before, as `Domain::mesh` does by `out.owner`.
/// - **Places**: every `sample(p)` asks for the exact middle of a cell or, with finer
///   levels, for a place between those that is exact in binary. The first level shows
///   the ground as it is for more than 3 m around the observer.
pub(crate) fn look_at(
    origin: Location,
    radius_m: f64,
    detail: u8,
    out: &mut Mesh,
    now: Option<Moment>,
    land: &(impl Land + Sync),
) {
    debug_assert!(
        !out.cache.begun,
        "what an update has seen is drawn before the next one"
    );
    let finer = land.finer();
    // 1. Where the observer is on the lattice of the finest vertices.
    let cells = [
        sanitize_axis(origin.cell[0], origin.local[0]),
        sanitize_axis(origin.cell[1], origin.local[2]),
    ];
    let observer =
        cells.map(|(cell, local)| split_lattice(finer, to_lattice_observer(cell, local)));
    let cells = cells.map(|(cell, _)| cell);

    let detail = detail.min(3);
    let levels = (compute_levels(detail, radius_m) + finer).min(MAX_LEVELS);
    out.changed.clear();
    let cache = &mut out.cache;
    cache.watch.finer = finer;
    cache.watch.advance(now);
    let reset =
        cache.detail != detail || cache.levels.len() != levels || cache.levels[0].finer != finer;
    let kept = if reset {
        let kept = cache.init(detail, finer, levels);
        out.vertices
            .resize(cache.held.len() * POSTS, Default::default());
        kept
    } else {
        levels
    };
    if reset
        || cells
            .iter()
            .zip(out.anchor.cell)
            .any(|(a, b)| a.abs_diff(b) > ANCHOR_REBASE_CELLS)
        || out.anchor.local != [0.; 3]
    {
        out.anchor = Location::at_cell(cells[0], cells[1]);
    }
    #[cfg(not(test))]
    let share = true;
    #[cfg(test)]
    let share = cache.stands.is_none();
    #[cfg(test)]
    if let Some((anchor, middles)) = cache.stands.take() {
        out.anchor = anchor;
        cache
            .levels
            .iter_mut()
            .zip(middles)
            .for_each(|(l, m)| l.middle = Some(m));
    }

    // 2. Lay the grids around the observer.
    let mut looks = [false; MAX_LEVELS];
    let mut advance = [[0; 2]; MAX_LEVELS];
    let oldest = land.history_start();
    let mut restoring = false;
    for (l, lvl) in cache.levels.iter_mut().enumerate() {
        lvl.at = observer.map(|(cell, part)| {
            let whole = cell >> l;
            let part = ((cell - (whole << l)) as f64 + part) / (1_u64 << l) as f64;
            (whole, (part * PARTS).round() / PARTS)
        });
        let before = lvl.middle;
        let middle = [0, 1].map(|axis| snap(lvl.at[axis], before.map(|m| m[axis])));
        if lvl.asks {
            lvl.rows.iter_mut().for_each(Row::clear);
        }
        if before != Some(middle) {
            if let Some(was) = before {
                advance[l] = [0, 1].map(|a| middle[a] - was[a]);
            }
            lvl.lay(middle);
        }
        // After a long absence, refresh one expired level at a time, nearest
        // first. Keep the old surface on the others and fill any new strips.
        let moved = before != Some(middle);
        looks[l] = if l < kept && lvl.looked < oldest {
            if restoring && !reset {
                false
            } else {
                lvl.rows.fill(Row::default());
                restoring = true;
                true
            }
        } else {
            reset || moved || cache.watch.due(l)
        };
        let pieces = [0, 1].map(|axis| lvl.reach(axis));
        // Also one that does not look may see a piece for the first time.
        lvl.asks = std::mem::replace(&mut lvl.pieces, pieces) != pieces || moved || looks[l];
    }

    // 3. All that has changed since the level looked that has not done so for longest.
    let serial = now.map_or_else(|| land.serial(), |m| m.serial);
    // Revisions that go back are those of another land.
    if cache.levels.iter().any(|l| l.looked > serial) {
        cache
            .levels
            .iter_mut()
            .flat_map(|l| &mut l.rows)
            .for_each(|row| *row = Row::default());
    }
    let around = cache.levels[levels - 1].grid();
    let since = cache
        .levels
        .iter()
        .take(kept)
        .map(|l| l.looked)
        .filter(|&s| s >= oldest)
        .min()
        .unwrap_or(serial);
    let news = land.news(
        around.cells(),
        if kept == 0 {
            [serial; 2]
        } else {
            [since, cache.levels[0].looked.max(oldest)]
        },
    );

    // 4. Ask for the places that are new or show something of that.
    for (lvl, looks) in cache.levels.iter_mut().zip(looks) {
        let grid = lvl.grid();
        if looks {
            let since = std::mem::replace(&mut lvl.looked, serial);
            if lvl.level < kept && since >= oldest {
                land.ask(
                    &news,
                    since,
                    &mut Asks {
                        grid,
                        rows: &mut lvl.rows,
                    },
                );
            }
        }
        if lvl.asks {
            lvl.settle_asks(&grid, advance[lvl.level]);
        }
    }
    land.forget(news);

    // 5. Read them.
    cache.shared.clear();
    if share {
        read::share(&mut cache.levels, &mut cache.shared);
    }
    let asked = cache
        .levels
        .iter()
        .filter(|l| l.asks)
        .flat_map(|l| &l.rows)
        .map(Row::asked);
    cache.places = asked.sum();
    read::read(&mut cache.levels, &mut cache.found, land, false);
    cache.begun = true;
}

/// The second half: pieces out of the grids. Only land that is `untouched` is made
/// here, by `later`.
pub(crate) fn draw(out: &mut Mesh, later: &(impl Land + Sync)) {
    let cache = &mut out.cache;
    if !std::mem::take(&mut cache.begun) {
        return;
    }
    read::read(&mut cache.levels, &mut cache.found, later, true);
    if later.cancelled() {
        return;
    }
    read::join(&mut cache.levels, &cache.shared);
    pieces::show(cache, &mut out.vertices, &mut out.changed);
    if pieces::list(cache, out.anchor, &mut out.pieces) || !out.changed.is_empty() {
        out.revision = out.revision.wrapping_add(1);
    }
}

impl Cache {
    fn init(&mut self, detail: u8, finer: usize, levels: usize) -> usize {
        // Moving the horizon changes the outer rim. The inner grids
        // keep their rows, their revisions and their piece slots.
        let keep = if detail == self.detail && self.levels.first().is_some_and(|l| l.finer == finer)
        {
            levels.min(self.levels.len()).saturating_sub(1)
        } else {
            0
        };
        self.detail = detail;
        self.held
            .truncate(self.levels.get(keep).map_or(0, |l| l.first));
        self.levels.truncate(keep);
        for (level, shape) in shapes(detail, finer, levels).enumerate().skip(keep) {
            let stride = shape.stride();
            debug_assert!(stride <= MAX_STRIDE);
            let places = stride * stride;
            self.levels.push(Level {
                level,
                finer,
                shape,
                first: self.held.len(),
                samples: vec![PackedSample::default(); places],
                waters: vec![Free::default(); places],
                squares: vec![Optics::default(); places],
                rows: vec![Row::default(); stride],
                ..Default::default()
            });
            self.held
                .resize(self.held.len() + shape.wide * shape.wide, Held::of(level));
        }
        keep
    }
}

/// Where a vertex of the lattice with `2^finer` steps in a cell lies.
#[inline]
pub(crate) fn place(finer: usize, vx: i128, vz: i128) -> Location {
    if finer == 0 {
        return Location {
            chart: 0,
            cell: [vx, vz],
            local: [HALF_CELL, 0.0, HALF_CELL],
        };
    }
    let axis = |v: i128| {
        let v = v + (1 << (finer - 1));
        (v >> finer, (v & ((1 << finer) - 1)) as f64 * unit(finer))
    };
    let ((x, lx), (z, lz)) = (axis(vx), axis(vz));
    Location {
        chart: 0,
        cell: [x, z],
        local: [lx, 0.0, lz],
    }
}

/// Metres between the finest vertices.
#[inline]
fn unit(finer: usize) -> f64 {
    CELL / (1_u64 << finer) as f64
}

/// How far in m around a vertex of a level the ground decides what it shows.
#[inline]
fn support(finer: usize, level: usize) -> f64 {
    (1_u64 << level.saturating_sub(finer)) as f64 * HALF_CELL
}

/// Coordinates on the lattice of cells as those on a finer one.
#[inline]
fn split_lattice(finer: usize, (cell, frac): (i128, f64)) -> (i128, f64) {
    let x = frac * (1_u64 << finer) as f64;
    ((cell << finer) + x as i128, x.fract())
}

#[inline]
fn sanitize_axis(cell: i128, local_m: f64) -> (i128, f64) {
    let c = cell.clamp(-MAX_COORD_CELL, MAX_COORD_CELL);
    if !local_m.is_finite() {
        return (c, 0.0);
    }
    let whole_f = (local_m / CELL).floor();
    if whole_f.abs() > (2 * MAX_COORD_CELL) as f64 {
        return (MAX_COORD_CELL * local_m.signum() as i128, 0.0);
    }
    let residual = (local_m - whole_f * CELL).clamp(0.0, CELL.next_down());
    let sum = c.saturating_add(whole_f as i128);
    if sum.abs() > MAX_COORD_CELL {
        (MAX_COORD_CELL * sum.signum(), 0.0)
    } else {
        (sum, residual)
    }
}

/// Convert normalized `(cell, local_m)` in `[0, CELL)` to cell-centre lattice
/// coordinates `(lat_cell, lat_frac)` representing `cell + local_m / CELL - 0.5`.
#[inline]
fn to_lattice_observer(obs_cell: i128, obs_local: f64) -> (i128, f64) {
    let below = i128::from(obs_local < HALF_CELL);
    let frac = (obs_local - HALF_CELL) / CELL + below as f64;
    (obs_cell - below, frac.clamp(0.0, 1.0_f64.next_down()))
}

/// How large each level was when its grid ended where it does: squares along a side.
///
/// - `detail < 2` keeps the same grid on every level (`56` / `64`).
/// - High and Ultra keep full cell pitch out to about 10 m, and bridge
///   that larger area with the two following levels. Beyond those they
///   use 128 and 144 squares respectively.
#[inline]
fn level_quads(detail: u8, level: usize) -> usize {
    match detail {
        0 => 56,
        1 => 64,
        2 => [156, 112, 88, 128][level.min(3)],
        _ => [156, 120, 104, 144][level.min(3)],
    }
}

/// The same for a level with finer ones inside. They get more, so that
/// 35 mm reach 2.5 m around the observer and 70 mm 4.2 m.
#[inline]
fn quads(detail: u8, finer: usize, level: usize) -> usize {
    match (level + 1).checked_sub(finer) {
        _ if finer == 0 => level_quads(detail, level),
        Some(0) => 120,
        Some(1) if detail < 2 => 96,
        Some(1) => level_quads(detail, 0),
        Some(l) => level_quads(detail, l - 1),
        None => 144,
    }
}

/// Over how many steps a level of `n` squares turns into the next one. Beyond the third
/// level they are wider than a metre, and ridges stay sharp for longer with fewer.
#[inline]
fn band(detail: u8, finer: usize, level: usize, n: usize) -> f64 {
    let usual = ((n / 8) as f64).min((n / 2) as f64 - 1.5 - MIN_UNMORPHED_CELLS);
    if detail >= 2 && level == finer {
        return usual.min(6.);
    }
    match level.checked_sub(finer + 3) {
        Some(0) if detail >= 2 => usual.min(6.),
        Some(_) if detail >= 2 => usual.min(5.),
        _ => usual,
    }
}

fn compute_levels(detail: u8, radius_m: f64) -> usize {
    let r = if radius_m.is_finite() {
        radius_m.clamp(MIN_RADIUS_M, MAX_RADIUS_M)
    } else {
        120.0
    };
    let covers =
        |l: usize| ((level_quads(detail, l) / 2) as f64 - SLACK) * (1_u64 << l) as f64 * CELL >= r;
    (0..MAX_LEVELS)
        .find(|&l| covers(l))
        .map_or(MAX_LEVELS, |l| l + 1)
}

/// The even place next to an observer, as the middle of a grid. The one `before` stays
/// while the observer is within [`SLACK`] of it.
#[inline]
fn snap((whole, part): (i128, f64), before: Option<i128>) -> i128 {
    let near = |m: i128| m.abs_diff(whole) <= 2 && ((whole - m) as f64 + part).abs() <= SLACK;
    before
        .filter(|&m| near(m))
        .unwrap_or(((whole + 1) >> 1) << 1)
}

#[inline]
fn finite_or_zero(v: f64) -> f64 {
    if v.is_finite() { v } else { 0.0 }
}

#[inline]
fn clamp_nonneg(v: f64) -> f64 {
    if v.is_finite() && v > 0.0 { v } else { 0.0 }
}

#[inline]
fn normalize_or_up(v: [f64; 3]) -> [f32; 3] {
    if v[0] == 0.0 && v[2] == 0.0 && v[1] > 1e-12 && (v[1] * v[1]).is_finite() {
        return [v[0] as f32, 1.0, v[2] as f32];
    }
    let len_sq = v[0] * v[0] + v[1] * v[1] + v[2] * v[2];
    if len_sq > 1e-24 && len_sq.is_finite() {
        let inv = len_sq.sqrt().recip();
        v.map(|v| (v * inv) as f32)
    } else {
        [0.0, 1.0, 0.0]
    }
}

#[inline]
fn pack_plants(shares: [f32; 5]) -> u32 {
    shares.iter().rev().fold(0, |all, s| {
        all << 6 | (s.clamp(0.0, 1.0) * 63.0).round() as u32
    })
}
fn unpack_plants(v: u32) -> [f32; 5] {
    std::array::from_fn(|k| (v >> (6 * k) & 63) as f32 / 63.)
}

#[inline]
fn pack_coverage(c: [f32; 2]) -> [u16; 2] {
    c.map(|c| (c.clamp(0.0, 1.0) * 65535.0).round() as u16)
}

/// Signed X11/Y10/Z11, from least to most significant. The length
/// carries the agreement of interpolated material orientations. Opposing
/// directions cancel at a seam exactly as they do in a coarse triangle.
#[inline]
fn pack_label([x, y, z]: [f32; 3]) -> u32 {
    let bits = |a: f32, scale: f32| (a.clamp(-1., 1.) * scale).round() as i32 as u32;
    (bits(x, 1023.) & 2047) | ((bits(y, 511.) & 1023) << 11) | ((bits(z, 1023.) & 2047) << 21)
}
