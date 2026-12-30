use std::fmt;
use std::ops::Range;

use glam::DVec2;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::grid::TilePos;

/// The length of a tile.
const LONG: u16 = 64;
/// The middle of a tile, and the most that anything moves in a tick. A longer
/// step could cut a corner.
const HALF: u16 = LONG / 2;
/// Where something waits that can't go on.
const END: u16 = 48;
/// How many splitters in a row one looks through for a way out.
const LOOK: u8 = 4;

/// A way along the grid. y grows downwards.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Way {
    /// Towards smaller y.
    Up,
    /// Towards larger x.
    #[default]
    Right,
    /// Towards larger y.
    Down,
    /// Towards smaller x.
    Left,
}

impl Way {
    /// Every way, clockwise.
    pub const ALL: [Self; 4] = [Self::Up, Self::Right, Self::Down, Self::Left];

    /// Columns to the right and rows down to the next tile.
    pub const fn step(self) -> (i32, i32) {
        match self {
            Self::Up => (0, -1),
            Self::Right => (1, 0),
            Self::Down => (0, 1),
            Self::Left => (-1, 0),
        }
    }

    /// The opposite way.
    pub const fn back(self) -> Self {
        self.turned().turned()
    }

    /// A quarter turn clockwise.
    pub const fn turned(self) -> Self {
        match self {
            Self::Up => Self::Right,
            Self::Right => Self::Down,
            Self::Down => Self::Left,
            Self::Left => Self::Up,
        }
    }

    /// Whether it is up or down.
    pub const fn upright(self) -> bool {
        matches!(self, Self::Up | Self::Down)
    }

    /// The next tile this way.
    pub const fn after(self, pos: TilePos) -> TilePos {
        let (dx, dy) = self.step();
        pos.offset(dx, dy)
    }

    /// The way from a tile to its neighbour. `None` for any other two tiles.
    pub fn between(from: TilePos, to: TilePos) -> Option<Self> {
        let step = (to.x.checked_sub(from.x)?, to.y.checked_sub(from.y)?);
        Self::ALL.into_iter().find(|way| way.step() == step)
    }
}

/// Something on a belt.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Ride<T> {
    /// What it is.
    pub item: T,
    /// The way it was going when it came onto this tile.
    pub from: Way,
    /// How far along this tile it is, from 0 to [`Belts::LONG`].
    pub at: u16,
    /// How far it went in the last tick, for drawing between ticks.
    pub went: u16,
}

impl<T> Ride<T> {
    /// Where it is from the tile's middle, in tiles, on a lane that goes `way`.
    /// `alpha` is how much of the last tick to show, from 0 to 1.
    ///
    /// It comes in over the middle of one edge, passes the tile's middle and
    /// leaves over the middle of another edge.
    pub fn offset(&self, way: Way, alpha: f64) -> DVec2 {
        let along = f64::from(self.at) - f64::from(self.went) * (1.0 - alpha) - f64::from(HALF);
        // Before the edge it is still on the last tile, going the same way.
        let (x, y) = if along < 0.0 { self.from } else { way }.step();
        DVec2::new(f64::from(x), f64::from(y)) * (along / f64::from(LONG))
    }
}

/// One belt or splitter on one tile.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane<T> {
    /// The way it runs. On a splitter, the way its ride goes or the last one went.
    pub way: Way,
    /// Whether it is a splitter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub splits: bool,
    /// What is on it.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ride: Option<Ride<T>>,
    /// Where belts merge, the way the last thing came in.
    #[serde(skip_serializing_if = "Option::is_none")]
    last: Option<Way>,
    /// Where belts merge, the way the next thing comes in, once that is settled.
    #[serde(skip_serializing_if = "Option::is_none")]
    next: Option<Way>,
    /// Whether the last thing at its end was taken as soon as it got there.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    quick: bool,
}

impl<T> Lane<T> {
    fn new(way: Way, splits: bool) -> Self {
        Self {
            way,
            splits,
            ride: None,
            last: None,
            next: None,
            quick: false,
        }
    }

    /// Whether a splitter's ride has picked a way, or there is none, so that
    /// something going `way` can come in after it.
    fn clears(&self, way: Way) -> bool {
        let gone = |ride: &Ride<T>| ride.at > HALF && self.way != way.back();
        self.ride.as_ref().is_none_or(gone)
    }
}

/// A world's conveyor belts and what rides on them.
///
/// A tile holds one lane, or two that cross. One lane takes things from behind
/// and from both sides. Two lanes only take what comes straight along them and
/// never mix. A splitter is a tile of its own that takes things from every belt
/// that leads to it and shares them out among the lanes that lead away.
///
/// Each lane carries one thing at a time. On a full belt they ride one tile
/// apart. A loop with something on every lane stands still until one is free.
#[derive(Clone)]
pub struct Belts<T> {
    /// Sorted by tile, then level before upright.
    lanes: Vec<(TilePos, Lane<T>)>,
    /// Made by the first step after lanes change.
    plan: Option<Plan>,
}

/// How lanes lead to each other, and room to work in.
#[derive(Clone)]
struct Plan {
    links: Vec<Links>,
    /// Lanes that have had their move in this step.
    seen: Vec<bool>,
    /// Lanes that wait for the one after them to move first.
    stack: Vec<usize>,
}

/// A lane's neighbours, by the way things go between them.
#[derive(Clone, Copy, Default)]
struct Links {
    /// The lanes it leads to. Only a splitter has more than one.
    outs: [Option<usize>; 4],
    /// The lanes that lead to it.
    feeders: [Option<usize>; 4],
    /// Whether it has more than one feeder.
    merges: bool,
}

impl<T> Default for Belts<T> {
    fn default() -> Self {
        Self {
            lanes: Vec::new(),
            plan: None,
        }
    }
}

impl<T: fmt::Debug> fmt::Debug for Belts<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_tuple("Belts").field(&self.lanes).finish()
    }
}

impl<T: PartialEq> PartialEq for Belts<T> {
    fn eq(&self, other: &Self) -> bool {
        self.lanes == other.lanes
    }
}

impl<T: Serialize> Serialize for Belts<T> {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.lanes.serialize(serializer)
    }
}

impl<'de, T: Deserialize<'de>> Deserialize<'de> for Belts<T> {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let mut lanes = Vec::<(TilePos, Lane<T>)>::deserialize(deserializer)?;
        lanes.sort_by_key(|(pos, lane)| (*pos, lane.way.upright()));
        for pair in lanes.windows(2) {
            let [(pos, a), (next, b)] = pair else {
                continue;
            };
            if pos == next && (a.splits || b.splits || a.way.upright() == b.way.upright()) {
                return Err(D::Error::custom(format!(
                    "the belts at {pos:?} don't fit on one tile"
                )));
            }
        }
        for (pos, lane) in &lanes {
            if lane.ride.as_ref().is_some_and(|ride| ride.at >= LONG) {
                return Err(D::Error::custom(format!(
                    "something is past the end of the belt at {pos:?}"
                )));
            }
        }
        Ok(Self { lanes, plan: None })
    }
}

impl<T: Copy> Belts<T> {
    /// The length of a tile.
    pub const LONG: u16 = LONG;
    /// Where something waits when its lane leads to no other.
    pub const END: u16 = END;

    /// Lays a belt. A lane along the same axis gets the new way and keeps what
    /// is on it. A lane across it stays, and the two cross. Returns whether
    /// anything changed, which a splitter never does.
    pub fn lay(&mut self, pos: TilePos, way: Way) -> bool {
        let tile = self.tile(pos);
        for i in tile.clone() {
            let lane = &self.lanes[i].1;
            if lane.splits || lane.way == way {
                return false;
            }
            if lane.way == way.back() {
                self.set_way(i, way);
                return true;
            }
        }
        let i = if way.upright() { tile.end } else { tile.start };
        self.lanes.insert(i, (pos, Lane::new(way, false)));
        self.plan = None;
        true
    }

    /// Turns a tile's only belt, which keeps what is on it. Returns false if
    /// there is none, or two, or a splitter.
    pub fn turn(&mut self, pos: TilePos, way: Way) -> bool {
        match self.only(pos) {
            Some(i) if !self.lanes[i].1.splits => {
                self.set_way(i, way);
                true
            }
            _ => false,
        }
    }

    fn set_way(&mut self, i: usize, way: Way) {
        let lane = &mut self.lanes[i].1;
        if lane.way != way {
            *lane = Lane {
                ride: lane.ride,
                ..Lane::new(way, false)
            };
            self.plan = None;
        }
    }

    /// Makes a tile a splitter, whatever was there. What is on a belt stays. Of
    /// two things on a crossing one stays, and the other is returned.
    pub fn split(&mut self, pos: TilePos) -> Option<T> {
        let tile = self.tile(pos);
        if self.only(pos).is_some_and(|i| self.lanes[i].1.splits) {
            return None;
        }
        let mut kept = Lane::new(Way::default(), true);
        let mut over = None;
        for (_, lane) in self.lanes.drain(tile.clone()) {
            if kept.ride.is_none() {
                (kept.way, kept.ride) = (lane.way, lane.ride);
            } else {
                over = lane.ride.map(|ride| ride.item);
            }
        }
        self.lanes.insert(tile.start, (pos, kept));
        self.plan = None;
        over
    }

    /// Takes up everything on a tile and returns its lanes, with what is on them.
    pub fn take_up(&mut self, pos: TilePos) -> Vec<Lane<T>> {
        let tile = self.tile(pos);
        if !tile.is_empty() {
            self.plan = None;
        }
        self.lanes.drain(tile).map(|(_, lane)| lane).collect()
    }

    /// Whether a tile has a belt or splitter.
    pub fn has(&self, pos: TilePos) -> bool {
        !self.tile(pos).is_empty()
    }

    /// The lanes of a tile: none, one, or two that cross, the level one first.
    pub fn lanes(&self, pos: TilePos) -> impl Iterator<Item = &Lane<T>> {
        self.lanes[self.tile(pos)].iter().map(|(_, lane)| lane)
    }

    /// Every lane with its tile, in a fixed order.
    pub fn iter(&self) -> impl Iterator<Item = (TilePos, &Lane<T>)> {
        self.lanes.iter().map(|(pos, lane)| (*pos, lane))
    }

    /// How many lanes there are. A crossing has two.
    pub fn len(&self) -> usize {
        self.lanes.len()
    }

    /// Whether there are no belts.
    pub fn is_empty(&self) -> bool {
        self.lanes.is_empty()
    }

    /// The way things go when they come onto a tile that is a corner: its only
    /// lane is a belt that is fed from one side, and not from behind.
    pub fn bend(&self, pos: TilePos) -> Option<Way> {
        let lane = &self.lanes[self.only(pos)?].1;
        let fed = |way: &Way| {
            self.lanes(way.back().after(pos))
                .any(|from| from.splits || from.way == *way)
        };
        if lane.splits || fed(&lane.way) {
            return None;
        }
        let side = lane.way.turned();
        let mut sides = [side, side.back()].into_iter().filter(fed);
        sides.next().filter(|_| sides.next().is_none())
    }

    /// Sets something down in the middle of a tile. Returns false unless it has
    /// a single lane with nothing on it.
    pub fn put(&mut self, pos: TilePos, item: T) -> bool {
        let Some(i) = self.only(pos) else {
            return false;
        };
        let Lane {
            way, splits, ride, ..
        } = self.lanes[i].1;
        if ride.is_some() {
            return false;
        }
        // A splitter gives nothing back to another one. This came from neither.
        let open = |way: &Way| !self.lanes(way.back().after(pos)).any(|lane| lane.splits);
        let from = if splits {
            Way::ALL.into_iter().find(open).unwrap_or(way)
        } else {
            way
        };
        self.lanes[i].1.ride = Some(Ride {
            item,
            from,
            at: HALF,
            went: 0,
        });
        true
    }

    /// Takes the first thing on a tile that `takes` says yes to.
    pub fn pick(&mut self, pos: TilePos, mut takes: impl FnMut(&T) -> bool) -> Option<T> {
        let tile = self.tile(pos);
        self.lanes[tile]
            .iter_mut()
            .find_map(|(_, lane)| lane.ride.take_if(|ride| takes(&ride.item)))
            .map(|ride| ride.item)
    }

    /// Keeps only the things that `keeps` says yes to, and lets it change them.
    /// The belts stay.
    pub fn retain(&mut self, mut keeps: impl FnMut(&mut T) -> bool) {
        for (_, lane) in &mut self.lanes {
            lane.ride.take_if(|ride| !keeps(&mut ride.item));
        }
    }

    /// Moves everything by up to `speed`, at most half a tile. Call it once a tick.
    ///
    /// Where a belt leads to no other lane, `into` is asked every tick about what
    /// waits at its end, with the tile it leads to and the way it goes. If it
    /// says yes, the thing leaves the belt.
    pub fn step(&mut self, speed: u16, mut into: impl FnMut(TilePos, Way, &T) -> bool) {
        let speed = speed.min(HALF);
        let mut plan = self.plan.take().unwrap_or_else(|| self.plan());
        let Plan { links, seen, stack } = &mut plan;
        seen.fill(false);
        for first in 0..self.lanes.len() {
            if !seen[first] && self.lanes[first].1.ride.is_some() {
                seen[first] = true;
                stack.push(first);
            }
            while let Some(&i) = stack.last() {
                // What is ahead moves first, so that a full belt moves as one.
                let waits = |k: &usize| !seen[*k] && self.lanes[*k].1.ride.is_some();
                if let Some(k) = links[i].outs.into_iter().flatten().find(waits) {
                    seen[k] = true;
                    stack.push(k);
                    continue;
                }
                stack.pop();
                let onto = if self.lanes[i].1.splits {
                    self.share(links, i, speed)
                } else {
                    self.carry(links, i, speed, &mut into)
                };
                if let Some(k) = onto {
                    seen[k] = true;
                }
            }
        }
        self.plan = Some(plan);
    }

    /// Moves what is on a belt. Returns the lane it went onto, if it did.
    fn carry(
        &mut self,
        links: &[Links],
        i: usize,
        speed: u16,
        into: &mut impl FnMut(TilePos, Way, &T) -> bool,
    ) -> Option<usize> {
        let (pos, lane) = &mut self.lanes[i];
        let way = lane.way;
        let Some(k) = links[i].outs[way as usize] else {
            let ride = lane.ride.as_mut()?;
            ride.went = speed.min(END.saturating_sub(ride.at));
            ride.at += ride.went;
            if ride.at >= END {
                let taken = into(way.after(*pos), way, &ride.item);
                lane.quick = taken && ride.went > 0;
                lane.ride.take_if(|_| taken);
            }
            return None;
        };
        lane.ride.as_mut()?.went = 0;
        let next = self.is_next(links, k, way, speed);
        self.advance(links, i, k, next, speed)
    }

    /// Moves what is on a splitter. Returns the lane it went onto, if it did.
    fn share(&mut self, links: &[Links], i: usize, speed: u16) -> Option<usize> {
        let Lane { mut way, ride, .. } = self.lanes[i].1;
        let mut ride = ride?;
        ride.went = 0;
        let mut left = speed;
        if ride.at <= HALF || !self.opens(links, i, way, speed) {
            // It picks a way in the middle, also when the one it took has closed.
            ride.went = speed.min(HALF.saturating_sub(ride.at));
            ride.at = ride.at.min(HALF) + ride.went;
            left -= ride.went;
            self.lanes[i].1.ride = Some(ride);
            if left == 0 {
                return None;
            }
            let ways = [1, 2, 3, 4].map(|turn| Way::ALL[(way as usize + turn) % 4]);
            way = ways
                .into_iter()
                .find(|way| self.opens(links, i, *way, speed))?;
            self.lanes[i].1.way = way;
        }
        self.lanes[i].1.ride = Some(ride);
        let k = links[i].outs[way as usize]?;
        self.advance(links, i, k, true, left)
    }

    /// Moves what is on lane `i` towards lane `k`, and onto it if it is `next`
    /// there and gets that far.
    fn advance(
        &mut self,
        links: &[Links],
        i: usize,
        k: usize,
        next: bool,
        speed: u16,
    ) -> Option<usize> {
        let lane = &self.lanes[i].1;
        let (way, mut ride) = (lane.way, lane.ride?);
        let to = (ride.at + speed).min(self.room(k, way, next)).max(ride.at);
        ride.went += to - ride.at;
        ride.at = to;
        let ahead = &mut self.lanes[k].1;
        if to < LONG {
            if next && links[k].merges {
                ahead.next = Some(way);
            }
            self.lanes[i].1.ride = Some(ride);
            return None;
        }
        ride.at -= LONG;
        ride.from = way;
        ahead.ride = Some(ride);
        ahead.next = None;
        if links[k].merges {
            ahead.last = Some(way);
        }
        self.lanes[i].1.ride = None;
        Some(k)
    }

    /// How far along its own tile something may go that comes onto lane `k`
    /// going `way`, and whether it may go beyond if it is `next` there.
    fn room(&self, k: usize, way: Way, next: bool) -> u16 {
        let lane = &self.lanes[k].1;
        let most = match &lane.ride {
            None => 2 * LONG,
            // In a row it keeps a tile's distance.
            Some(ahead) if ahead.from == way || (lane.way == way && !lane.splits) => ahead.at,
            Some(ahead) => ahead.at.max(END),
        };
        if next { most } else { most.min(END) }
    }

    /// Whether what comes onto lane `k` going `way` is the next to do so.
    fn is_next(&self, links: &[Links], k: usize, way: Way, speed: u16) -> bool {
        if !links[k].merges {
            return true;
        }
        if let Some(held) = self.held(links, k) {
            return held == way;
        }
        // Whoever is in the middle of its tile first, or in turn.
        let lane = &self.lanes[k].1;
        let last = lane.last.unwrap_or(lane.way.back()) as usize;
        let ways = [1, 2, 3, 4].map(|turn| Way::ALL[(last + turn) % 4]);
        let ready = |from: &Way| {
            let Some(feeder) = links[k].feeders[*from as usize] else {
                return false;
            };
            let feeder = &self.lanes[feeder].1;
            feeder.ride.as_ref().is_some_and(|ride| {
                if !feeder.splits {
                    return ride.at + speed >= HALF;
                }
                ride.at == HALF
                    && (!lane.splits
                        || (ride.from != from.back() && self.passes(links, k, *from, LOOK)))
            })
        };
        ways.into_iter().find(ready) == Some(way)
    }

    /// The way of the thing that is sure to come onto lane `k` next.
    fn held(&self, links: &[Links], k: usize) -> Option<Way> {
        let way = self.lanes[k].1.next?;
        let feeder = &self.lanes[links[k].feeders[way as usize]?].1;
        let ride = feeder.ride.as_ref()?;
        (!feeder.splits || (ride.at > HALF && feeder.way == way)).then_some(way)
    }

    /// Whether what is on splitter `i` can leave it going `way`.
    fn opens(&self, links: &[Links], i: usize, way: Way, speed: u16) -> bool {
        let Some(k) = links[i].outs[way as usize] else {
            return false;
        };
        let lane = &self.lanes[k].1;
        let back = |ride: &Ride<T>| ride.from == way.back();
        if lane.splits && self.lanes[i].1.ride.as_ref().is_some_and(back) {
            return false;
        }
        self.is_next(links, k, way, speed)
            && self.room(k, way, true) > HALF
            && if lane.splits {
                lane.clears(way) && self.passes(links, k, way, LOOK)
            } else {
                self.fits(links, k, 1)
            }
    }

    /// Whether something that comes onto splitter `k` from another one can go on
    /// from there, and not only back.
    fn passes(&self, links: &[Links], k: usize, from: Way, look: u8) -> bool {
        let lane = &self.lanes[k].1;
        let leads = |way: Way| {
            let Some(to) = links[k].outs[way as usize] else {
                return false;
            };
            if way == from.back() || self.held(links, to).is_some_and(|held| held != way) {
                return false;
            }
            // What is on it now goes first.
            let taken = lane.way == way && lane.ride.as_ref().is_some_and(|ride| ride.at > HALF);
            let next = &self.lanes[to].1;
            if next.splits {
                !taken && next.clears(way) && self.passes(links, to, way, look - 1)
            } else {
                self.fits(links, to, 1 + usize::from(taken))
            }
        };
        look == 0 || Way::ALL.into_iter().any(leads)
    }

    /// Whether belt `k` is sure to take `count` more things, because there are
    /// free lanes ahead that nothing else can fill.
    fn fits(&self, links: &[Links], mut k: usize, mut count: usize) -> bool {
        for _ in 0..self.lanes.len() {
            let lane = &self.lanes[k].1;
            if lane.splits {
                return count == 1 && lane.ride.as_ref().is_none_or(|ride| ride.at > HALF);
            }
            if lane.ride.is_none() {
                count -= 1;
            }
            if count == 0 {
                return true;
            }
            let Some(next) = links[k].outs[lane.way as usize] else {
                return lane.quick && lane.ride.as_ref().is_none_or(|ride| ride.at < END);
            };
            if links[next].merges && (count > 1 || self.held(links, next) != Some(lane.way)) {
                return false;
            }
            k = next;
        }
        false
    }

    fn plan(&self) -> Plan {
        let mut links = vec![Links::default(); self.lanes.len()];
        for (i, (pos, lane)) in self.lanes.iter().enumerate() {
            for way in Way::ALL {
                if (lane.splits || lane.way == way)
                    && let Some(k) = self.taker(*pos, way)
                {
                    links[i].outs[way as usize] = Some(k);
                    links[k].feeders[way as usize] = Some(i);
                }
            }
        }
        for link in &mut links {
            link.merges = link.feeders.iter().flatten().count() > 1;
        }
        Plan {
            links,
            seen: vec![false; self.lanes.len()],
            stack: Vec::new(),
        }
    }

    /// The lane that takes what leaves `pos` going `way`.
    fn taker(&self, pos: TilePos, way: Way) -> Option<usize> {
        let to = way.after(pos);
        if to == pos {
            return None;
        }
        let mut tile = self.tile(to);
        let along = tile.clone().find(|&i| {
            let lane = &self.lanes[i].1;
            !lane.splits && lane.way.upright() == way.upright()
        });
        match along {
            Some(i) => (self.lanes[i].1.way == way).then_some(i),
            None => tile.next(),
        }
    }

    /// The lanes of a tile, by their index.
    fn tile(&self, pos: TilePos) -> Range<usize> {
        let start = self.lanes.partition_point(|(at, _)| *at < pos);
        let count = self.lanes[start..]
            .iter()
            .take_while(|(at, _)| *at == pos)
            .count();
        start..start + count
    }

    /// The only lane of a tile.
    fn only(&self, pos: TilePos) -> Option<usize> {
        let tile = self.tile(pos);
        (tile.len() == 1).then_some(tile.start)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// How far things go in a tick here, so that a tile takes 8 ticks.
    const SPEED: u16 = 8;

    fn at(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    /// Belts drawn in text: `^>v<` run that way, `S` splits, and `+` is a belt
    /// to the right that crosses one down.
    fn belts(rows: &[&str]) -> Belts<u32> {
        let mut belts = Belts::default();
        for (y, row) in (0..).zip(rows) {
            for (x, tile) in (0..).zip(row.chars()) {
                let ways: &[Way] = match tile {
                    '^' => &[Way::Up],
                    '>' => &[Way::Right],
                    'v' => &[Way::Down],
                    '<' => &[Way::Left],
                    '+' => &[Way::Right, Way::Down],
                    _ => &[],
                };
                for way in ways {
                    assert!(belts.lay(at(x, y), *way));
                }
                if tile == 'S' {
                    assert_eq!(belts.split(at(x, y)), None);
                }
            }
        }
        belts
    }

    /// Steps `ticks` times and returns what left the belts, with the tile it
    /// left to. Tiles in `shut` take nothing.
    fn run(belts: &mut Belts<u32>, ticks: u32, shut: &[TilePos]) -> Vec<(TilePos, u32)> {
        let mut out = Vec::new();
        for _ in 0..ticks {
            belts.step(SPEED, |pos, _, item| {
                let takes = !shut.contains(&pos);
                if takes {
                    out.push((pos, *item));
                }
                takes
            });
        }
        out
    }

    /// The same, with every tile in `from` kept full of its own number.
    fn feed(
        belts: &mut Belts<u32>,
        ticks: u32,
        from: &[TilePos],
        shut: &[TilePos],
    ) -> Vec<(TilePos, u32)> {
        let mut out = Vec::new();
        for _ in 0..ticks {
            for (item, pos) in (0..).zip(from) {
                belts.put(*pos, item);
            }
            out.extend(run(belts, 1, shut));
        }
        out
    }

    fn places(belts: &Belts<u32>) -> Vec<(TilePos, u16)> {
        let place = |(pos, lane): (TilePos, &Lane<u32>)| Some((pos, lane.ride?.at));
        belts.iter().filter_map(place).collect()
    }

    fn count(out: &[(TilePos, u32)], pos: TilePos) -> usize {
        out.iter().filter(|(to, _)| *to == pos).count()
    }

    #[test]
    fn ways_agree_with_each_other() {
        for (i, way) in Way::ALL.into_iter().enumerate() {
            assert_eq!(way.turned(), Way::ALL[(i + 1) % 4]);
            assert_eq!(way.back().back(), way);
            let (x, y) = way.step();
            assert_eq!(way.back().step(), (-x, -y));
            assert_eq!(way.upright(), x == 0);
            let next = way.after(at(5, 5));
            assert_eq!(next, at(5 + x, 5 + y));
            assert_eq!(Way::between(at(5, 5), next), Some(way));
        }
        for far in [at(5, 5), at(7, 5), at(6, 6), at(i32::MIN, 5)] {
            assert_eq!(Way::between(at(5, 5), far), None, "{far:?}");
        }
    }

    #[test]
    fn things_ride_to_the_end_and_off() {
        for (rows, start, tiles, end) in [
            (&[">>>"][..], at(0, 0), 3, at(3, 0)),
            (&["<<<"], at(2, 0), 3, at(-1, 0)),
            (&["v", "v", "v"], at(0, 0), 3, at(0, 3)),
            (&["^", "^", "^"], at(0, 2), 3, at(0, -1)),
            // Around corners.
            (&[">v", " >"], at(0, 0), 3, at(2, 1)),
            (&["v<", ">v"], at(1, 0), 4, at(1, 2)),
            // Across another belt, and through a splitter.
            (&[" v ", ">+>", " v "], at(0, 1), 3, at(3, 1)),
            (&[">S>"], at(0, 0), 3, at(3, 0)),
        ] {
            let mut belts = belts(rows);
            assert!(belts.put(start, 7));
            // From one middle to another at 8 ticks a tile, then on to END.
            assert_eq!(run(&mut belts, (tiles - 1) * 8 + 1, &[]), [], "{rows:?}");
            assert_eq!(run(&mut belts, 1, &[]), [(end, 7)], "{rows:?}");
            assert_eq!(places(&belts), []);
        }
    }

    #[test]
    fn full_belts_that_meet_go_on_in_turn() {
        for (rows, from) in [
            (&[" v ", ">>>"][..], &[at(1, 0), at(0, 1)][..]),
            (&[" v ", " > ", " ^ "], &[at(1, 0), at(1, 2)]),
            (&[" v ", ">>>", " ^ "], &[at(1, 0), at(0, 1), at(1, 2)]),
            (&[" v ", ">S>", " ^ "], &[at(1, 0), at(0, 1), at(1, 2)]),
        ] {
            let out = feed(&mut belts(rows), 400, from, &[]);
            let turns = &out[..from.len()];
            for item in 0..from.len() {
                assert!(turns.iter().any(|(_, i)| *i == item as u32), "{rows:?}");
            }
            assert!(out.len() > 45, "{rows:?}: {}", out.len());
            for (i, (_, item)) in out.iter().enumerate() {
                assert_eq!(*item, turns[i % turns.len()].1, "{rows:?}");
            }
        }
    }

    #[test]
    fn splitters_share_evenly_and_go_around_what_is_full() {
        let (up, right, down) = (at(1, -1), at(3, 1), at(1, 3));
        let rows = [" ^ ", ">S>", " v "];
        for (rows, shut, want) in [
            (&["   ", ">S>", " v "], &[][..], [0, 30, 30]),
            (&rows, &[], [20, 20, 20]),
            (&rows, &[up], [0, 30, 30]),
            (&rows, &[up, down], [0, 60, 0]),
        ] {
            let mut belts = belts(rows);
            feed(&mut belts, 100, &[at(0, 1)], shut);
            // 60 tiles of a full belt.
            let out = feed(&mut belts, 60 * 8, &[at(0, 1)], shut);
            let got = [up, right, down].map(|pos| count(&out, pos));
            for (got, want) in got.iter().zip(want) {
                assert!(got.abs_diff(want) <= 1, "{rows:?} {shut:?}: {got:?}");
            }
        }
    }
}
