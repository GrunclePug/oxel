//! What stands in the wind besides the ground: walls, rocks, trees, trucks.
use crate::{CELL, CELLS, Key, SIDE, Stands};
use std::collections::{BTreeMap, BTreeSet};
use terrain_systems::{Body, Keep, Location, Look, Quat, Slot, Store, Tape, Vec3, keep, turned};

/// It touches the ground when it is as close as this, m.
const TOUCHES: f64 = 0.03;
/// It has moved when it went so far in a second, m and share of a turn.
const MOVED: f64 = 0.02;

/// A box that the wind has to go around, in the axes of the thing that it
/// belongs to. One that is thinner than a cell counts as wide as a cell.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Block {
    pub middle: Vec3,
    /// Half of each edge, m.
    pub half: Vec3,
    /// Share of its face that lets the wind through: 0 for a wall, about half for
    /// a fence of slats.
    pub open: f64,
}
impl Block {
    pub fn new(half: Vec3) -> Self {
        Self {
            half,
            ..Self::default()
        }
    }
    pub fn at(self, middle: Vec3) -> Self {
        Self { middle, ..self }
    }
    pub fn open(self, open: f64) -> Self {
        Self { open, ..self }
    }
    /// The way in it on a line up through a point, in the axes of the thing.
    fn cuts(&self, from: Vec3, up: Vec3) -> Option<[f64; 2]> {
        let mut way = [f64::NEG_INFINITY, f64::INFINITY];
        for k in 0..3 {
            let (at, half) = (from[k] - self.middle[k], self.half[k].max(0.5 * CELL));
            if up[k].abs() < 1e-9 {
                if at.abs() > half {
                    return None;
                }
                continue;
            }
            let ends = [-half, half].map(|end| (end - at) / up[k]);
            way = [
                way[0].max(ends[0].min(ends[1])),
                way[1].min(ends[0].max(ends[1])),
            ];
        }
        (way[0] < way[1]).then_some(way)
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
keep!(Block { middle, half, open });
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
            let corners = (0..8).map(|i: usize| {
                let own = std::array::from_fn(|k| {
                    let half = block.half[k].max(0.5 * CELL);
                    block.middle[k] + if i >> k & 1 == 1 { half } else { -half }
                });
                self.at
                    .translated(turned(self.turn, own))
                    .cell
                    .map(|c| c >> 4)
            });
            let corners: Vec<Key> = corners.collect();
            let ends = |k: usize| {
                let all = || corners.iter().map(|c| c[k]);
                all().min().unwrap_or(0)..=all().max().unwrap_or(-1)
            };
            for z in ends(1) {
                tiles.extend(ends(0).map(|x| [x, z]));
            }
        }
        tiles
    }
}

/// What stands on one cell, by elevation in m.
#[derive(Clone, Copy, Debug)]
struct Column {
    low: f64,
    roof: f64,
    filled: f64,
    /// Down to here it is solid.
    foot: f64,
}

/// All of them, and where they stand.
#[derive(Default)]
pub(crate) struct Things {
    all: Store<Thing>,
    near: BTreeMap<Key, Vec<Slot>>,
    /// Tiles where something came or went.
    news: BTreeSet<Key>,
}
impl Keep for Things {
    fn keep(&mut self, tape: &mut Tape) {
        self.all.keep(tape);
        if tape.plays() {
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
    /// See which bodies stand still, once a second.
    pub fn follow(&mut self, bodies: &Look<Body>) {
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
        let mut columns = [None::<Column>; CELLS];
        for thing in near.iter().filter_map(|&slot| self.all.get(slot)) {
            let [x, y, z, w] = thing.turn;
            let back = [-x, -y, -z, w];
            let up = turned(back, [0., 1., 0.]);
            for (i, column) in columns.iter_mut().enumerate() {
                let cell = [(i % SIDE) as i128, (i / SIDE) as i128];
                let middle = Location {
                    chart: thing.at.chart,
                    cell: [0, 1].map(|k| tile[k] * SIDE as i128 + cell[k]),
                    local: [0.5 * CELL, 0., 0.5 * CELL],
                };
                let from = turned(back, middle.relative_to(thing.at));
                for block in &thing.blocks {
                    let Some([low, high]) = block.cuts(from, up) else {
                        continue;
                    };
                    let old = column.unwrap_or(Column {
                        low: f64::INFINITY,
                        roof: f64::NEG_INFINITY,
                        filled: 0.,
                        foot: f64::INFINITY,
                    });
                    let bare = low.max(tops[i]);
                    *column = Some(Column {
                        low: old.low.min(low),
                        roof: old.roof.max(high),
                        filled: old.filled + (high - bare).max(0.) * (1. - block.open),
                        foot: if block.open < 0.05 {
                            old.foot.min(low)
                        } else {
                            old.foot
                        },
                    });
                }
            }
        }
        Some(std::array::from_fn(|i| {
            let none = (Stands::default(), false);
            let Some(column) = columns[i].filter(|c| c.roof > tops[i]) else {
                return none;
            };
            let high = column.roof - tops[i];
            let open = 1. - (column.filled / high).min(1.);
            (Stands::new(high, open), column.foot < tops[i] + TOUCHES)
        }))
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
}
