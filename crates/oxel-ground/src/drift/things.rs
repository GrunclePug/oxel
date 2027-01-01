//! What stands in the wind besides the ground: walls, rocks, trees, trucks.
use crate::drift::{CELL, CELLS, Key, SIDE, Stands};
use oxel_systems::{
    Body, Keep, Location, Look, Quat, Slot, Store, Tape, Vec3, keep,
    pieces::{Piece, Shape, Solids},
    turned,
};
use std::collections::{BTreeMap, BTreeSet};

/// It touches the ground when it is as close as this, m.
const TOUCHES: f64 = 0.03;
/// It has moved when it went so far in a second, m and share of a turn.
const MOVED: f64 = 0.02;

/// Something that the wind has to go around, in the axes of the thing that it
/// belongs to. One that is narrower than a cell counts as wide as a cell, and as
/// high as it is.
#[derive(Clone, Debug, PartialEq)]
pub struct Block {
    shape: Shape,
    middle: Vec3,
    turn: Quat,
    open: f64,
}
impl Default for Block {
    fn default() -> Self {
        Self::from(&Piece::default())
    }
}
/// The wind makes no difference between a hull and the box around it, nor between a
/// capsule and a drum of its length.
impl From<&Piece> for Block {
    fn from(piece: &Piece) -> Self {
        let [low, high] = piece.shape.bounds();
        let half = std::array::from_fn(|k| 0.5 * (high[k] - low[k]));
        let shape = match piece.shape {
            Shape::Capsule { radius, .. } => Shape::Cylinder {
                radius,
                half: half[1],
            },
            Shape::Hull { .. } => Shape::cuboid(half),
            ref other => other.clone(),
        };
        let middle = piece.place(std::array::from_fn(|k| 0.5 * (high[k] + low[k])));
        Self {
            shape,
            middle,
            turn: piece.turn,
            open: 0.,
        }
    }
}
/// The way on a line within `far` of a middle that it passes in steps of `up`, from `at`.
fn slab(at: f64, up: f64, far: f64, [from, to]: [f64; 2]) -> Option<[f64; 2]> {
    if up.abs() < 1e-9 {
        return (at.abs() <= far).then_some([from, to]);
    }
    let ends = [-far, far].map(|end| (end - at) / up);
    Some([from.max(ends[0].min(ends[1])), to.min(ends[0].max(ends[1]))])
}
/// The same for a round one, by the squares of what the line and its place have across.
fn round([far, turns, up]: [f64; 3], radius: f64, [from, to]: [f64; 2]) -> Option<[f64; 2]> {
    let out = far - radius * radius;
    if up < 1e-18 {
        return (out <= 0.).then_some([from, to]);
    }
    let root = turns * turns - up * out;
    (root >= 0.).then(|| {
        let root = root.sqrt();
        [from.max((-turns - root) / up), to.min((-turns + root) / up)]
    })
}
impl Block {
    /// A box of so much to each side of its middle, m.
    pub fn new(half: Vec3) -> Self {
        Self::from(&Piece::new(Shape::cuboid(half)))
    }
    pub fn at(self, middle: Vec3) -> Self {
        Self { middle, ..self }
    }
    /// Share of its face that lets the wind through: 0 for a wall, about half for
    /// a fence of slats.
    pub fn open(self, open: f64) -> Self {
        Self { open, ..self }
    }
    /// The way in it on a line up through a point, in the axes of the thing.
    fn cuts(&self, from: Vec3, up: Vec3) -> Option<[f64; 2]> {
        let [x, y, z, w] = self.turn;
        let own = |v: Vec3| turned([-x, -y, -z, w], v);
        let (at, up) = (
            own(std::array::from_fn(|k| from[k] - self.middle[k])),
            own(up),
        );
        let all = [f64::NEG_INFINITY, f64::INFINITY];
        // A line through the middle of a cell must not miss what is narrow. What
        // stands on edge gets wider, and what lies flat stays as thin as it is.
        let flat = |k: usize| (1. - up[k] * up[k]).max(0.).sqrt();
        let wide = |half: f64, k: usize| half.max(0.5 * CELL * flat(k));
        let round_wide = |radius: f64| radius.max(0.5 * CELL);
        // Across these axes.
        let across = |axes: &[usize]| {
            let sum = |a: Vec3, b: Vec3| axes.iter().map(|&k| a[k] * b[k]).sum::<f64>();
            [sum(at, at), sum(at, up), sum(up, up)]
        };
        // With it comes how far it really reaches up and down from its middle.
        let (way, tall) = match self.shape {
            Shape::Cuboid { half } => (
                (0..3).try_fold(all, |way, k| slab(at[k], up[k], wide(half[k], k), way)),
                f64::INFINITY,
            ),
            Shape::Ball { radius } => (round(across(&[0, 1, 2]), round_wide(radius), all), radius),
            Shape::Cylinder { radius, half } => (
                slab(at[1], up[1], wide(half, 1), all)
                    .and_then(|way| round(across(&[0, 2]), round_wide(radius), way)),
                half * up[1].abs() + radius * flat(1),
            ),
            Shape::Capsule { .. } | Shape::Hull { .. } => {
                unreachable!("one of the others stands for it")
            }
        };
        let middle = -across(&[0, 1, 2])[1];
        let [low, high] = way?;
        let way = [low.max(middle - tall), high.min(middle + tall)];
        (way[0] < way[1]).then_some(way)
    }
    /// Its corners in the axes of the thing.
    fn corners(&self) -> impl Iterator<Item = Vec3> {
        let ends = self
            .shape
            .bounds()
            .map(|end| end.map(|v| v.abs().max(0.5 * CELL).copysign(v)));
        (0..8).map(move |i: usize| {
            let arm = turned(self.turn, std::array::from_fn(|k| ends[i >> k & 1][k]));
            std::array::from_fn(|k| self.middle[k] + arm[k])
        })
    }
    /// The lowest and the highest cell along X and Z that it can stand on, when its
    /// thing is there.
    fn covers(&self, at: Location, turn: Quat) -> [[i128; 2]; 2] {
        let cells = self
            .corners()
            .map(|own| at.translated(turned(turn, own)).cell);
        cells.fold([[i128::MAX; 2], [i128::MIN; 2]], |[low, high], cell| {
            [
                [0, 1].map(|k| low[k].min(cell[k])),
                [0, 1].map(|k| high[k].max(cell[k])),
            ]
        })
    }
}

#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Thing {
    pub blocks: Vec<Block>,
    /// It goes where this body goes, and counts when that stands still.
    pub body: Option<Slot>,
    pub at: Location,
    pub turn: Quat,
    pub stands: bool,
}
keep!(Block {
    shape,
    middle,
    turn,
    open
});
keep!(Thing {
    blocks,
    body,
    at,
    turn,
    stands
});

impl Thing {
    /// The tiles that it stands on.
    fn tiles(&self) -> BTreeSet<Key> {
        let mut tiles = BTreeSet::new();
        for block in &self.blocks {
            let [low, high] = block.covers(self.at, self.turn).map(|c| c.map(|c| c >> 4));
            for z in low[1]..=high[1] {
                tiles.extend((low[0]..=high[0]).map(|x| [x, z]));
            }
        }
        tiles
    }
}

/// A block over one cell, by elevation in m.
#[derive(Clone, Copy, Debug)]
struct Slice {
    cell: usize,
    low: f64,
    high: f64,
    open: f64,
}
/// Height in m that slices of one cell close to the wind above `bare`. Where some
/// overlap, the one that lets the least through counts.
fn closed(slices: &[Slice], bare: f64) -> f64 {
    let mut ends: Vec<f64> = slices
        .iter()
        .flat_map(|s| [s.low, s.high])
        .map(|end| end.max(bare))
        .collect();
    ends.sort_by(f64::total_cmp);
    let shut = |from: f64, to: f64| {
        slices
            .iter()
            .filter(|s| s.low <= from && s.high >= to)
            .map(|s| 1. - s.open)
            .fold(0., f64::max)
    };
    ends.windows(2)
        .map(|w| (w[1] - w[0]) * shut(w[0], w[1]))
        .sum()
}

/// Bounds projected along and across the wind, including the turn of each
/// piece. A pickup has one pair of flanks, even where several pieces overlap.
pub(crate) struct Obstacle {
    pub at: Location,
    pub along: f64,
    pub across: f64,
    pub half_height: f64,
    pub closed: f64,
}

/// All of them, and where they stand.
#[derive(Default)]
pub(crate) struct Things {
    all: Store<Thing>,
    near: BTreeMap<Key, Vec<Slot>>,
    /// Tiles where something came or went.
    news: BTreeSet<Key>,
    /// What it knows of the pieces of bodies.
    changes: Option<u64>,
}
impl Keep for Things {
    fn keep(&mut self, tape: &mut Tape) {
        self.all.keep(tape);
        if tape.plays() {
            self.changes = None;
            self.near.clear();
            let all: Vec<Slot> = self.all.iter().map(|(slot, _)| slot).collect();
            all.into_iter().for_each(|slot| self.place(slot, true));
        }
    }
}
impl Things {
    pub fn add(&mut self, thing: Thing) -> Slot {
        let slot = self.all.add(thing);
        self.place(slot, true);
        slot
    }
    pub fn remove(&mut self, slot: Slot) -> bool {
        self.place(slot, false);
        self.all.remove(slot).is_some()
    }
    /// Note the tiles of a thing that came, or that will go.
    fn place(&mut self, slot: Slot, comes: bool) {
        let Some(thing) = self.all.get(slot).filter(|t| t.stands) else {
            return;
        };
        for tile in thing.tiles() {
            self.news.insert(tile);
            let near = self.near.entry(tile).or_default();
            if comes {
                near.push(slot);
            } else {
                near.retain(|&s| s != slot);
            }
        }
    }
    /// All that has something solid for the wind stands in it.
    fn know(&mut self, solids: &Solids) {
        if self.changes.replace(solids.changes()) == Some(solids.changes()) {
            return;
        }
        let known = self
            .all
            .iter()
            .filter_map(|(slot, thing)| Some((thing.body?, slot)));
        let mut known: BTreeMap<Slot, Slot> = known.collect();
        for (body, pieces) in solids.iter() {
            let blocks: Vec<Block> = pieces
                .iter()
                .filter(|p| p.meets.grains)
                .map(Block::from)
                .collect();
            if blocks.is_empty() {
                continue;
            }
            let Some(slot) = known.remove(&body) else {
                self.add(Thing {
                    blocks,
                    body: Some(body),
                    ..Thing::default()
                });
                continue;
            };
            if self.all.get(slot).is_some_and(|t| t.blocks != blocks) {
                self.place(slot, false);
                self.all.get_mut(slot).expect("it is there").blocks = blocks;
                self.place(slot, true);
            }
        }
        known.into_values().for_each(|slot| {
            self.remove(slot);
        });
    }
    /// See which bodies stand still, once a second.
    pub fn follow(&mut self, bodies: &Look<Body>, solids: &Solids) {
        self.know(solids);
        let slots: Vec<Slot> = self.all.iter().map(|(slot, _)| slot).collect();
        for slot in slots {
            let Some(thing) = self.all.get(slot) else {
                continue;
            };
            let Some(body) = thing.body else { continue };
            let now = bodies.last(body).map(|b| b[0]);
            let still = now.is_some_and(|b| {
                let off = b.at.chart == thing.at.chart
                    && b.at.relative_to(thing.at).iter().all(|v| v.abs() < MOVED);
                off && (0..4).map(|k| b.turn[k] * thing.turn[k]).sum::<f64>().abs()
                    > 1. - MOVED * MOVED
            });
            if still && thing.stands {
                continue;
            }
            self.place(slot, false);
            if let Some(thing) = self.all.get_mut(slot) {
                thing.stands = still;
                if let (false, Some(b)) = (still, now) {
                    (thing.at, thing.turn) = (b.at, b.turn);
                }
            }
            self.place(slot, true);
        }
    }
    /// The picture needs the current pose, even between looks and while a
    /// body is moving. Only the ground solver waits for it to stand still.
    pub(crate) fn nearby(
        &self,
        bodies: &Look<Body>,
        eye: Location,
        reach: f64,
        [u, v]: [f64; 2],
    ) -> Vec<Obstacle> {
        let mut nearby = Vec::new();
        for (_, thing) in self.all.iter() {
            let (at, turn) = if let Some(slot) = thing.body {
                let Some(body) = bodies.last(slot).and_then(|b| b.first()) else {
                    continue;
                };
                (body.at, body.turn)
            } else {
                (thing.at, thing.turn)
            };
            if at.chart != eye.chart {
                continue;
            }
            // Cull distant bodies before projecting all eight corners of
            // each piece. A long wall can reach us from well outside the disc.
            let [x, _, z] = at.relative_to(eye);
            let beyond = x.abs().max(z.abs()) - reach;
            if beyond > 0.
                && thing.blocks.iter().all(|block| {
                    let [x, y, z] = block.middle;
                    x.abs() + y.abs() + z.abs() + block.shape.reach() + CELL < beyond
                })
            {
                continue;
            }
            let mut project = |blocks: &[Block]| {
                let mut low = [f64::INFINITY; 3];
                let mut high = [f64::NEG_INFINITY; 3];
                let mut closed = 0_f64;
                for block in blocks {
                    closed = closed.max(1. - block.open);
                    for corner in block.corners() {
                        let [x, y, z] = turned(turn, corner);
                        let point = [u * x + v * z, y, u * z - v * x];
                        for k in 0..3 {
                            low[k] = low[k].min(point[k]);
                            high[k] = high[k].max(point[k]);
                        }
                    }
                }
                if closed <= 0. {
                    return;
                }
                let [a, y, b] = [0, 1, 2].map(|k| 0.5 * (high[k] + low[k]));
                let [along, half_height, across] = [0, 1, 2].map(|k| 0.5 * (high[k] - low[k]));
                let at = at.translated([u * a - v * b, y, v * a + u * b]);
                let [x, _, z] = at.relative_to(eye);
                if x.hypot(z) <= reach + along.hypot(across) {
                    nearby.push(Obstacle {
                        at,
                        along,
                        across,
                        half_height,
                        closed,
                    });
                }
            };
            if thing.body.is_some() {
                project(&thing.blocks);
            } else {
                thing.blocks.chunks(1).for_each(project);
            }
        }
        nearby
    }

    /// Where the bodies are that have something solid, and what else stands there.
    pub fn places(&self, bodies: &Look<Body>, solids: &Solids) -> Vec<Location> {
        let bodies = solids
            .iter()
            .filter_map(|(slot, _)| Some(bodies.last(slot)?.first()?.at));
        let others = self.all.iter().filter(|(_, thing)| thing.body.is_none());
        bodies.chain(others.map(|(_, thing)| thing.at)).collect()
    }
    /// The tiles that something stands on.
    pub fn tiles(&self) -> impl Iterator<Item = Key> {
        self.near
            .iter()
            .filter(|(_, all)| !all.is_empty())
            .map(|(&tile, _)| tile)
    }
    pub fn news(&mut self) -> BTreeSet<Key> {
        std::mem::take(&mut self.news)
    }
    /// What stands over ground of these elevations on a tile. None where nothing
    /// does. Where something solid stands on the ground, `true` comes with it.
    pub fn over(&self, tile: Key, tops: [f64; CELLS]) -> Option<[(Stands, bool); CELLS]> {
        let near = self.near.get(&tile).filter(|near| !near.is_empty())?;
        let mut slices = vec![];
        let first = tile.map(|k| k * SIDE as i128);
        for thing in near.iter().filter_map(|&slot| self.all.get(slot)) {
            let [x, y, z, w] = thing.turn;
            let back = [-x, -y, -z, w];
            let up = turned(back, [0., 1., 0.]);
            for block in &thing.blocks {
                let [low, high] = block.covers(thing.at, thing.turn);
                let on = |k: usize| {
                    let end = |cell: i128| (cell - first[k]).clamp(0, SIDE as i128) as usize;
                    end(low[k])..end(high[k].saturating_add(1))
                };
                for (z, x) in on(1).flat_map(|z| on(0).map(move |x| (z, x))) {
                    let middle = Location {
                        chart: thing.at.chart,
                        cell: [first[0] + x as i128, first[1] + z as i128],
                        local: [0.5 * CELL, 0., 0.5 * CELL],
                    };
                    let from = turned(back, middle.relative_to(thing.at));
                    let cut = block.cuts(from, up);
                    slices.extend(cut.map(|[low, high]| Slice {
                        cell: z * SIDE + x,
                        low,
                        high,
                        open: block.open,
                    }));
                }
            }
        }
        slices.sort_by_key(|s| s.cell);
        let mut over = [(Stands::default(), false); CELLS];
        for slices in slices.chunk_by(|a, b| a.cell == b.cell) {
            let top = tops[slices[0].cell];
            let high = slices.iter().fold(0_f64, |high, s| high.max(s.high - top));
            if high <= 0. {
                continue;
            }
            let open = 1. - closed(slices, top) / high;
            let foot = slices
                .iter()
                .any(|s| s.open < 0.05 && s.low < top + TOUCHES);
            over[slices[0].cell] = (Stands::new(high, open), foot);
        }
        Some(over)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wall(turn: Quat) -> Things {
        let mut things = Things::default();
        things.add(Thing {
            blocks: vec![Block::new([0.05, 0.5, 1.]).at([0., 0.5, 0.])],
            at: Location::default().translated([0.5, 10., 0.07]),
            turn,
            stands: true,
            body: None,
        });
        things
    }
    #[test]
    fn the_picture_follows_the_pickup_between_looks() {
        let mut things = Things::default();
        let mut bodies = Look::default();
        let mut solids = Solids::default();
        let truck = bodies.enter(vec![Body::default()]);
        solids.set(truck, oxel_vehicle::rigid::pieces());
        things.follow(&bodies, &solids);
        let eye = Location::new(100., 1., 0.);
        assert!(things.nearby(&bodies, eye, 20., [1., 0.]).is_empty());
        bodies.set(
            truck,
            vec![Body {
                at: eye,
                ..Body::default()
            }],
        );
        let now = things.nearby(&bodies, eye, 20., [1., 0.]);
        assert_eq!(now.len(), 1);
        assert!(now[0].across > 2. && now[0].along > 0.8);
        assert!(things.nearby(&bodies, eye.on(1), 20., [1., 0.]).is_empty());
    }

    /// A thin wall of 2 m has no holes, and stands up to its height out of snow.
    #[test]
    fn a_wall_stands_on_its_cells() {
        let half = std::f64::consts::FRAC_PI_8;
        for turn in [[0., 0., 0., 1.], [0., half.sin(), 0., half.cos()]] {
            let things = wall(turn);
            assert_eq!(things.tiles().count(), if turn[1] == 0. { 2 } else { 4 });
            let over = things.over([0, 0], [10.2; CELLS]).unwrap();
            let on: Vec<_> = over.iter().filter(|(s, _)| s.high > 0.).collect();
            assert!((5..=9).contains(&on.len()), "{} cells", on.len());
            for (stands, foot) in on {
                assert!((stands.high - 0.8).abs() < 1e-9 && stands.thin == 0. && *foot);
            }
        }
    }
    /// Half a metre of air under a box of half a metre.
    #[test]
    fn wind_goes_under_a_box() {
        let mut things = Things::default();
        things.add(Thing {
            blocks: vec![Block::new([0.5, 0.25, 0.5]).at([0., 0.75, 0.])],
            turn: [0., 0., 0., 1.],
            stands: true,
            ..Thing::default()
        });
        let (stands, foot) = things.over([0, 0], [0.; CELLS]).unwrap()[0];
        assert_eq!((stands, foot), (Stands::new(1., 0.5), false));
    }
    /// A floor under a hull is no thicker for lying inside it, and a thin one is thin.
    #[test]
    fn boxes_that_overlap_close_it_once() {
        let over = |blocks: Vec<Block>| {
            let mut things = Things::default();
            things.add(Thing {
                blocks,
                turn: [0., 0., 0., 1.],
                stands: true,
                ..Thing::default()
            });
            things.over([0, 0], [0.; CELLS]).unwrap()[0].0
        };
        let hull = || Block::new([0.5, 0.25, 0.5]).at([0., 0.75, 0.]);
        let floor = || Block::new([0.5, 0.05, 0.5]).at([0., 0.6, 0.]);
        assert_eq!(over(vec![hull(), hull(), floor()]), over(vec![hull()]));
        assert_eq!(over(vec![hull()]), Stands::new(1., 0.5));
        // A crown of leaves closes only what is not wood.
        let crown = || Block::new([0.5, 0.5, 0.5]).at([0., 0.5, 0.]).open(0.5);
        let mixed = over(vec![crown(), hull()]);
        assert!((mixed.thin - Stands::new(1., 0.25).thin).abs() < 1e-12);
        // A plate of 2 cm at one metre.
        let plate = over(vec![Block::new([0.5, 0.01, 0.5]).at([0., 0.99, 0.])]);
        assert!((plate.thin - Stands::new(1., 0.98).thin).abs() < 1e-12);
    }
}
