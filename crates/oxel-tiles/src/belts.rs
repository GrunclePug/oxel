use std::fmt;
use std::ops::Range;

use glam::DVec2;
use serde::de::Error as _;
use serde::{Deserialize, Deserializer, Serialize, Serializer};

use crate::grid::TilePos;

/// The length of a tile.
const LONG: u16 = 64;
/// The middle of a tile.
const HALF: u16 = LONG / 2;
/// How many kinds of things a splitter remembers the last way of.
const KINDS: usize = 32;
/// The most that anything moves in a tick. A longer step could pass the middle
/// of a tile and leave it at once.
const FAST: u16 = HALF - 1;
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

    /// The ways clockwise from this one, which comes last.
    const fn others(self) -> [Self; 4] {
        [self.turned(), self.back(), self.back().turned(), self]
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

/// When a side of a splitter gets its turn. What finds no room on a belt slower than
/// the splitter doesn't wait for it, but goes to the next side that takes it.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub enum Rank {
    /// Before the others, for as long as things move there.
    First,
    /// In turn with the others.
    #[default]
    Even,
    /// Only when nothing moves on any of the others.
    Last,
    /// Not at all. Nothing leaves there or comes in, whatever is beside it.
    Never,
}

impl Rank {
    /// Every rank, the one that goes first first.
    pub const ALL: [Self; 4] = [Self::First, Self::Even, Self::Last, Self::Never];

    fn is_even(&self) -> bool {
        *self == Self::Even
    }
}

/// How a splitter treats what is on one side of it.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
#[serde(default)]
pub struct Side<T> {
    /// When this side gets its turn. That goes for what leaves here as well as for
    /// what comes in from here.
    #[serde(skip_serializing_if = "Rank::is_even")]
    pub rank: Rank,
    /// The only things that leave here, if there are any. It says nothing about
    /// what comes in, and nothing at all on a side that is [`Rank::Never`].
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub only: Vec<T>,
    /// Whether those things leave nowhere else but on sides that also name them, and
    /// as a last resort on a side that is [`Rank::Last`] and names nothing. Until
    /// there is room they wait, and so does all that is behind them.
    #[serde(skip_serializing_if = "std::ops::Not::not")]
    pub keeps: bool,
}

impl<T> Default for Side<T> {
    fn default() -> Self {
        Self {
            rank: Rank::default(),
            only: Vec::new(),
            keeps: false,
        }
    }
}

/// What a splitter was told to do.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
struct Rules<T> {
    /// In the order of [`Way::ALL`].
    sides: [Side<T>; 4],
}

/// How the belt next to a splitter leads.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Joint {
    /// To the splitter.
    In,
    /// Away from it.
    Out,
    /// Either way, between two splitters.
    Both,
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
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Lane<T> {
    /// The way it runs. On a splitter, the way its ride goes or the last one went.
    pub way: Way,
    /// Whether it is a splitter.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub splits: bool,
    /// Whether a belt only takes what comes straight along it, as at a crossing. See
    /// [`Belts::close`].
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub closed: bool,
    /// What kind of belt it is, for a speed of its own. See [`Belts::step`]. A
    /// splitter has none.
    #[serde(default, skip_serializing_if = "is_first")]
    pub grade: u8,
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
    /// What a splitter was told to do, if anything.
    #[serde(skip_serializing_if = "Option::is_none")]
    rules: Option<Box<Rules<T>>>,
    /// The way that the last of each kind left a splitter, the latest at the end.
    /// Each kind takes turns of its own, or two that alternate would always part. So do
    /// the sides of each [`Rank`], or what goes first would disturb the others.
    #[serde(default = "Vec::new", skip_serializing_if = "Vec::is_empty")]
    turns: Vec<(T, Way)>,
}

fn is_first(grade: &u8) -> bool {
    *grade == 0
}

impl<T> Lane<T> {
    fn new(way: Way, splits: bool) -> Self {
        Self {
            way,
            splits,
            closed: false,
            grade: 0,
            ride: None,
            last: None,
            next: None,
            quick: false,
            rules: None,
            turns: Vec::new(),
        }
    }

    /// The sides of a splitter in the order of [`Way::ALL`], if it was told to do
    /// anything but to share evenly.
    pub fn sides(&self) -> Option<&[Side<T>; 4]> {
        self.rules.as_ref().map(|rules| &rules.sides)
    }

    /// Whether what is on it may leave it going `way`: the way a belt runs, or any
    /// that a splitter doesn't rank as [`Rank::Never`].
    pub fn leads(&self, way: Way) -> bool {
        if self.splits {
            !self.shuts(way)
        } else {
            self.way == way
        }
    }

    /// Whether nothing goes through this side of a splitter.
    fn shuts(&self, side: Way) -> bool {
        let sides = self.sides();
        sides.is_some_and(|sides| sides[side as usize].rank == Rank::Never)
    }

    /// The same belt with what is on it, running another way.
    fn along(&self, way: Way, ride: Option<Ride<T>>) -> Self {
        Self {
            closed: self.closed,
            grade: self.grade,
            ride,
            ..Self::new(way, false)
        }
    }

    /// Whether what is on a splitter, if anything, has picked a way.
    fn leaves(&self) -> bool {
        self.ride.as_ref().is_none_or(|ride| ride.at > HALF)
    }
}

/// A world's conveyor belts and what rides on them.
///
/// A tile holds one lane, or two that cross. One lane takes things from behind
/// and from both sides, unless its sides are [closed](Belts::close). Two lanes only
/// take what comes straight along them and never mix. A splitter is a tile of its own that takes things from every belt
/// that leads to it and shares them out among the lanes that lead away, each kind
/// by itself. Each of its [sides](Side) can go before or after the others, and take
/// only some things.
///
/// Belts of different [grades](Belts::set_grade) can go at different speeds. A
/// splitter goes as fast as the fastest belt that leads to it or away from it,
/// directly or through splitters next to it. Where several lead to it, it goes faster
/// than all of those together, so that it passes on everything they bring.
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
    /// What lanes get their speed from. Each is there once.
    paces: Vec<Pace>,
    /// How far things go in this step at each of those paces, by the fastest grade.
    speeds: Vec<u16>,
    /// Whether those differ.
    mixed: bool,
    /// Whether splitters end at what stands beside them in this step.
    beside: bool,
    /// How far each lane is in this step.
    turns: Vec<Turn>,
    /// The lanes that wait, each for the one after it.
    stack: Vec<usize>,
}

/// The belts that a lane gets its speed from, by their grades: itself, or all those
/// around a splitter.
#[derive(Clone, Default, PartialEq, Eq)]
struct Pace {
    /// It goes at least as fast as the fastest of these.
    beside: Vec<u8>,
    /// These bring things to a splitter. If there are several, it goes half as fast
    /// again as all of them together, since splitters side by side also hand things to
    /// each other.
    feeders: Vec<u8>,
}

impl Pace {
    /// How far things go in a step, with the speed of each grade.
    fn speed(&self, speeds: &[u16]) -> u16 {
        let of = |grade: &u8| speeds.get(usize::from(*grade)).or(speeds.last());
        let fastest = self.beside.iter().filter_map(of).max();
        let all = match self.feeders.len() {
            0 | 1 => 0,
            _ => {
                self.feeders
                    .iter()
                    .filter_map(of)
                    .map(|speed| u32::from(*speed))
                    .sum::<u32>()
                    * 3
                    / 2
            }
        };
        let all = u16::try_from(all).unwrap_or(FAST);
        fastest.map_or(0, |speed| FAST.min(all.max(*speed)))
    }
}

/// Whether a lane has had its move in a step.
#[derive(Clone, Copy, PartialEq, Eq)]
enum Turn {
    ToCome,
    /// It waits for what is ahead to move first.
    Waits,
    Over,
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
    /// Which of the plan's paces it goes at.
    pace: usize,
}

impl Plan {
    /// How far things go on lane `i` in this step.
    fn speed(&self, i: usize) -> u16 {
        self.speeds[self.links[i].pace]
    }

    /// Whether lane `i` stands still while others move, so that none may wait for it.
    fn stands(&self, i: usize) -> bool {
        self.mixed && self.speed(i) == 0
    }

    /// Where something on lane `i` gets to the end of its tile no sooner than what
    /// is at `at` on lane `k`. If `i` isn't the slower one, that is a tile behind.
    fn behind(&self, i: usize, k: usize, at: u16) -> u16 {
        let (speed, ahead) = (self.speed(i), self.speed(k));
        if speed < ahead {
            LONG - ((LONG - at) * speed).div_ceil(ahead)
        } else {
            at
        }
    }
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
            if lane.rules.is_some() && !lane.splits {
                return Err(D::Error::custom(format!(
                    "the belt at {pos:?} has sides, but is no splitter"
                )));
            }
            if lane.ride.as_ref().is_some_and(|ride| ride.at >= LONG) {
                return Err(D::Error::custom(format!(
                    "something is past the end of the belt at {pos:?}"
                )));
            }
        }
        Ok(Self { lanes, plan: None })
    }
}

impl<T: Copy + PartialEq> Belts<T> {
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

    /// The tiles of the line that a tile's only belt is part of, from its start.
    ///
    /// A line goes around corners and straight on over crossings. It ends at
    /// splitters and where it joins another line from the side. There is none for
    /// a tile with no belt, or two, or a splitter.
    pub fn line(&self, pos: TilePos) -> Vec<TilePos> {
        let line = self.line_of(pos);
        line.into_iter().map(|i| self.lanes[i].0).collect()
    }

    /// The [line](Self::line) of the belt on a tile that runs up or down if
    /// `upright`, or else of the level one, so a crossing has one for each. Every
    /// tile comes with the way that its belt runs. A line that crosses itself has
    /// the tile twice.
    pub fn line_along(&self, pos: TilePos, upright: bool) -> Vec<(TilePos, Way)> {
        let first = self.lane_along(pos, upright);
        let line = first.map_or_else(Vec::new, |first| self.line_from(first));
        let lanes = line.into_iter().map(|i| &self.lanes[i]);
        lanes.map(|(pos, lane)| (*pos, lane.way)).collect()
    }

    /// Turns the whole [line](Self::line) around, so that it runs from its end to
    /// its start. What is on it stays where it is and goes back. Returns false if
    /// there is none.
    pub fn reverse(&mut self, pos: TilePos) -> bool {
        let line = self.line_of(pos);
        // Every belt leads back to where things came onto it from.
        let ways: Vec<Way> = line
            .iter()
            .map(|&i| {
                let (pos, lane) = &self.lanes[i];
                self.bend(*pos).unwrap_or(lane.way).back()
            })
            .collect();
        for (&i, way) in line.iter().zip(ways) {
            let lane = &mut self.lanes[i].1;
            let from = lane.way.back();
            let ride = lane.ride.map(|ride| Ride {
                from,
                at: (LONG - ride.at).min(LONG - 1),
                went: 0,
                ..ride
            });
            *lane = lane.along(way, ride);
        }
        self.plan = None;
        !line.is_empty()
    }

    fn line_of(&self, pos: TilePos) -> Vec<usize> {
        let first = self.only(pos);
        first.map_or_else(Vec::new, |first| self.line_from(first))
    }

    fn line_from(&self, first: usize) -> Vec<usize> {
        if self.lanes[first].1.splits {
            return Vec::new();
        }
        let plan = self.plan();
        // The belt that goes on as this one: from behind, or around a corner.
        let before = |i: usize| {
            let feeders = &plan.links[i].feeders;
            let behind = feeders[self.lanes[i].1.way as usize];
            let from = behind.or_else(|| {
                let mut sides = feeders.iter().flatten();
                sides.next().filter(|_| sides.next().is_none()).copied()
            })?;
            (!self.lanes[from].1.splits).then_some(from)
        };
        let after = |i: usize| {
            let to = plan.links[i].outs[self.lanes[i].1.way as usize]?;
            (!self.lanes[to].1.splits && before(to) == Some(i)).then_some(to)
        };
        let mut start = first;
        while let Some(i) = before(start) {
            start = i;
            if i == first {
                break;
            }
        }
        let mut line = vec![start];
        let mut last = start;
        while let Some(i) = after(last).filter(|&i| i != start) {
            line.push(i);
            last = i;
        }
        line
    }

    fn set_way(&mut self, i: usize, way: Way) {
        let lane = &mut self.lanes[i].1;
        if lane.way != way {
            *lane = lane.along(way, lane.ride);
            self.plan = None;
        }
    }

    /// Closes the sides of the belts on a tile, or opens them again. A closed belt
    /// only takes what comes straight along it, for one that passes under something
    /// else. What would join it from the side ends there instead. It stays closed when
    /// it is turned. Returns whether anything changed, which a splitter never does.
    pub fn close(&mut self, pos: TilePos, closed: bool) -> bool {
        let tile = self.tile(pos);
        let mut changed = false;
        for (_, lane) in &mut self.lanes[tile] {
            if !lane.splits && lane.closed != closed {
                lane.closed = closed;
                changed = true;
            }
        }
        if changed {
            self.plan = None;
        }
        changed
    }

    /// Makes the belt on a tile that runs up or down if `upright`, or else the level
    /// one, one of another grade, which can go at another speed. Nothing else about
    /// it changes. Returns the grade it had, or `None` if there is no such belt. A
    /// splitter has no grade.
    pub fn set_grade(&mut self, pos: TilePos, upright: bool, grade: u8) -> Option<u8> {
        let i = self.lane_along(pos, upright)?;
        let lane = &mut self.lanes[i].1;
        if lane.splits {
            return None;
        }
        let was = std::mem::replace(&mut lane.grade, grade);
        if was != grade {
            self.plan = None;
        }
        Some(was)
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

    /// What the sides of a splitter are set to, in the order of [`Way::ALL`].
    pub fn sides(&self, pos: TilePos) -> Option<[Side<T>; 4]> {
        let lane = &self.lanes[self.only(pos)?].1;
        lane.splits
            .then(|| lane.sides().cloned().unwrap_or_default())
    }

    /// Sets the sides of a splitter, in the order of [`Way::ALL`]. Returns false if
    /// there is none.
    pub fn set_sides(&mut self, pos: TilePos, sides: [Side<T>; 4]) -> bool {
        let Some(i) = self.only(pos).filter(|&i| self.lanes[i].1.splits) else {
            return false;
        };
        let plain = sides.iter().all(|side| *side == Side::default());
        self.lanes[i].1.rules = (!plain).then(|| Box::new(Rules { sides }));
        self.plan = None;
        true
    }

    /// How the belt on this side of a tile leads, if there is one, for a splitter
    /// on that tile. That is the same if the side is [`Rank::Never`].
    pub fn joint(&self, pos: TilePos, side: Way) -> Option<Joint> {
        let leads = |lane: &Lane<T>| lane.splits || lane.way == side.back();
        let to = side.after(pos);
        let comes = to != pos && self.lanes(to).any(leads);
        match (comes, self.taker(pos, side).is_some()) {
            (true, true) => Some(Joint::Both),
            (true, false) => Some(Joint::In),
            (false, true) => Some(Joint::Out),
            (false, false) => None,
        }
    }

    /// Takes up everything on a tile and returns its lanes, with what is on them.
    pub fn take_up(&mut self, pos: TilePos) -> Vec<Lane<T>> {
        let tile = self.tile(pos);
        if !tile.is_empty() {
            self.plan = None;
        }
        self.lanes.drain(tile).map(|(_, lane)| lane).collect()
    }

    /// Takes up only the lane of a tile that runs up or down if `upright`, or else
    /// the level one, with what is on it. The other lane of a crossing stays.
    pub fn take_up_lane(&mut self, pos: TilePos, upright: bool) -> Option<Lane<T>> {
        let lane = self.lane_along(pos, upright)?;
        self.plan = None;
        Some(self.lanes.remove(lane).1)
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
    /// lane is an open belt that is fed from one side, and not from behind.
    pub fn bend(&self, pos: TilePos) -> Option<Way> {
        let lane = &self.lanes[self.only(pos)?].1;
        let fed = |way: &Way| {
            self.lanes(way.back().after(pos))
                .any(|from| from.leads(*way))
        };
        if lane.splits || lane.closed || fed(&lane.way) {
            return None;
        }
        let side = lane.way.turned();
        let mut sides = [side, side.back()].into_iter().filter(fed);
        sides.next().filter(|_| sides.next().is_none())
    }

    /// Sets something down in the middle of a tile. Returns false unless it has
    /// a single lane with nothing on it.
    pub fn put(&mut self, pos: TilePos, item: T) -> bool {
        self.only(pos).is_some_and(|i| self.set_down(i, item))
    }

    /// As [`Belts::put`], for something that comes onto the tile going `way`. Where
    /// two belts cross or the sides are closed, it only gets on one that runs that way.
    pub fn put_along(&mut self, pos: TilePos, way: Way, item: T) -> bool {
        let runs = |&i: &usize| self.lanes[i].1.way == way;
        let open = self.only(pos).filter(|&i| !self.lanes[i].1.closed);
        let lane = open.or_else(|| self.tile(pos).find(runs));
        lane.is_some_and(|i| self.set_down(i, item))
    }

    fn set_down(&mut self, i: usize, item: T) -> bool {
        let (pos, lane) = &self.lanes[i];
        let pos = *pos;
        let Lane {
            way, splits, ride, ..
        } = *lane;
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

    /// Gives everything that rides on a belt or is named by a splitter the number
    /// that `now` says. What has none any more goes.
    pub fn renumber(&mut self, now: impl Fn(T) -> Option<T>) {
        for (_, lane) in &mut self.lanes {
            lane.ride = lane.ride.and_then(|ride| {
                let item = now(ride.item)?;
                Some(Ride { item, ..ride })
            });
            if let Some(rules) = &mut lane.rules {
                for side in &mut rules.sides {
                    let only = side.only.iter();
                    side.only = only.filter_map(|item| now(*item)).collect();
                }
            }
            let turns = lane.turns.iter();
            lane.turns = turns
                .filter_map(|(item, way)| Some((now(*item)?, *way)))
                .collect();
        }
    }

    /// Moves everything by up to the speed of what it is on, at most just under half a
    /// tile. Call it once a tick.
    ///
    /// `speeds` has the speed of each [grade](Belts::set_grade) of belt, in order. A
    /// grade past its end goes as fast as the last one. If it is empty, nothing moves.
    ///
    /// Where a belt leads to no other lane, `into` is asked every tick about what
    /// waits at its end, with the tile it leads to and the way it goes. If it
    /// says yes, the thing leaves the belt. It is never asked about a splitter: see
    /// [`step_beside`](Self::step_beside).
    pub fn step(&mut self, speeds: &[u16], into: impl FnMut(TilePos, Way, &T) -> bool) {
        self.go(speeds, false, into);
    }

    /// The same as [`step`](Self::step), but splitters end at what stands beside them,
    /// too. For each side without a belt, `into` is asked when that gets its turn, as the
    /// [`Side`] says, but never for the one that the thing came from.
    pub fn step_beside(&mut self, speeds: &[u16], into: impl FnMut(TilePos, Way, &T) -> bool) {
        self.go(speeds, true, into);
    }

    fn go(&mut self, speeds: &[u16], beside: bool, mut into: impl FnMut(TilePos, Way, &T) -> bool) {
        let mut plan = self.plan.take().unwrap_or_else(|| self.plan());
        plan.beside = beside;
        for (speed, pace) in plan.speeds.iter_mut().zip(&plan.paces) {
            *speed = pace.speed(speeds);
        }
        plan.mixed = plan.speeds.windows(2).any(|pair| pair[0] != pair[1]);
        plan.turns.fill(Turn::ToCome);
        for first in 0..self.lanes.len() {
            if plan.turns[first] == Turn::ToCome && self.lanes[first].1.ride.is_some() {
                plan.turns[first] = Turn::Waits;
                plan.stack.push(first);
            }
            while let Some(&i) = plan.stack.last() {
                // What is ahead moves first, so that a full belt moves as one.
                let ahead =
                    |k: &usize| plan.turns[*k] == Turn::ToCome && self.lanes[*k].1.ride.is_some();
                if let Some(k) = plan.links[i].outs.into_iter().flatten().find(ahead) {
                    plan.turns[k] = Turn::Waits;
                    plan.stack.push(k);
                    continue;
                }
                plan.stack.pop();
                let onto = if self.lanes[i].1.splits {
                    self.share(&plan, i, &mut into)
                } else {
                    self.carry(&plan, i, &mut into)
                };
                plan.turns[i] = Turn::Over;
                if let Some(k) = onto {
                    plan.turns[k] = Turn::Over;
                }
            }
        }
        self.plan = Some(plan);
    }

    /// Moves what is on a belt. Returns the lane it went onto, if it did.
    fn carry(
        &mut self,
        plan: &Plan,
        i: usize,
        into: &mut impl FnMut(TilePos, Way, &T) -> bool,
    ) -> Option<usize> {
        let speed = plan.speed(i);
        let (pos, lane) = &mut self.lanes[i];
        let way = lane.way;
        let Some(k) = plan.links[i].outs[way as usize] else {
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
        let next = self.is_next(plan, k, way);
        self.advance(plan, i, k, next, speed)
    }

    /// Moves what is on a splitter. Returns the lane it went onto, if it did.
    fn share(
        &mut self,
        plan: &Plan,
        i: usize,
        into: &mut impl FnMut(TilePos, Way, &T) -> bool,
    ) -> Option<usize> {
        let speed = plan.speed(i);
        let lane = &self.lanes[i].1;
        let (mut way, mut ride) = (lane.way, lane.ride?);
        ride.went = 0;
        let mut left = speed;
        if ride.at <= HALF || !self.opens(plan, i, way) {
            // It picks a way in the middle, also when the one it took has closed.
            ride.went = speed.min(HALF.saturating_sub(ride.at));
            ride.at = ride.at.min(HALF) + ride.went;
            left -= ride.went;
            self.lanes[i].1.ride = Some(ride);
            if left == 0 {
                return None;
            }
            way = self.choose(plan, i, into)?;
            let rank = |way: Way| self.rank(plan, i, ride.item, way);
            let alike = Way::ALL.map(|other| rank(other) == rank(way));
            let lane = &mut self.lanes[i].1;
            lane.way = way;
            // Sides of another rank take turns of their own.
            lane.turns
                .retain(|(item, last)| *item != ride.item || !alike[*last as usize]);
            lane.turns.push((ride.item, way));
            if lane.turns.len() > KINDS {
                lane.turns.remove(0);
            }
        }
        // What no belt takes is gone already.
        let k = plan.links[i].outs[way as usize];
        self.lanes[i].1.ride = k.map(|_| ride);
        self.advance(plan, i, k?, true, left)
    }

    /// The way that what is in the middle of splitter `i` goes now, if it can. If there
    /// is no belt that way, `into` has taken it.
    fn choose(
        &self,
        plan: &Plan,
        i: usize,
        into: &mut impl FnMut(TilePos, Way, &T) -> bool,
    ) -> Option<Way> {
        let lane = &self.lanes[i].1;
        let ride = lane.ride.as_ref()?;
        let ranks = Way::ALL.map(|way| self.rank(plan, i, ride.item, way));
        // Where something still moves there will be room soon, but not soon enough on
        // a slower belt. That would hold up what the others could take.
        let moves = |way: &Way| {
            plan.links[i].outs[*way as usize].is_some_and(|k| {
                let ahead = &self.lanes[k].1;
                let back = ahead.splits && ride.from == way.back();
                let slow = plan.speed(k) < plan.speed(i);
                !back && !slow && ahead.ride.as_ref().is_some_and(|ride| ride.went > 0)
            })
        };
        let mut leaves = |way: Way| {
            let to = way.after(self.lanes[i].0);
            plan.beside && way != ride.from.back() && !self.has(to) && into(to, way, &ride.item)
        };
        for rank in Rank::ALL {
            let of = |way: &Way| ranks[*way as usize] == Some(rank);
            // After the side of this rank that had the last of them, or else after the
            // last of all.
            let turns = lane.turns.iter().rev();
            let mut turns = turns.filter(|(item, _)| *item == ride.item);
            let latest = turns.clone().next();
            let last = turns.find(|(_, way)| of(way)).or(latest);
            let after = last.map_or(lane.way, |(_, way)| *way).others();
            let mut ways = after.into_iter().filter(of);
            let open = (ways.clone()).find(|way| self.opens(plan, i, *way) || leaves(*way));
            if open.is_some() || ways.any(|way| moves(&way)) {
                return open;
            }
        }
        None
    }

    /// When something may leave splitter `i` going `way`, if ever.
    fn rank(&self, plan: &Plan, i: usize, item: T, way: Way) -> Option<Rank> {
        let Some(rules) = &self.lanes[i].1.rules else {
            return Some(Rank::Even);
        };
        let links = &plan.links[i];
        // What only comes in from a side doesn't leave there.
        let names = |way: Way| {
            let comes = links.feeders[way.back() as usize].is_some();
            let leaves = links.outs[way as usize].is_some() || !comes;
            let side = &rules.sides[way as usize];
            leaves && side.rank != Rank::Never && side.only.contains(&item)
        };
        let kept = |way: Way| rules.sides[way as usize].keeps && names(way);
        let side = &rules.sides[way as usize];
        let may = if side.rank == Rank::Never {
            false
        } else if !side.only.is_empty() {
            names(way)
        } else {
            side.rank == Rank::Last || !Way::ALL.into_iter().any(kept)
        };
        may.then_some(side.rank)
    }

    /// Moves what is on lane `i` towards lane `k`, and onto it if it is `next`
    /// there and gets that far.
    fn advance(
        &mut self,
        plan: &Plan,
        i: usize,
        k: usize,
        next: bool,
        speed: u16,
    ) -> Option<usize> {
        let lane = &self.lanes[i].1;
        let (way, mut ride) = (lane.way, lane.ride?);
        let room = self.room(plan, i, k, way, next);
        let mut to = ride.at + speed;
        if to > LONG {
            // For the rest of the tick it goes as fast as things do there.
            to = LONG + (to - LONG) * plan.speed(k) / plan.speed(i);
        }
        let to = to.min(room).max(ride.at);
        ride.went += to - ride.at;
        ride.at = to;
        let ahead = &mut self.lanes[k].1;
        if to < LONG {
            if next && plan.links[k].merges {
                ahead.next = Some(way);
            }
            self.lanes[i].1.ride = Some(ride);
            return None;
        }
        ride.at -= LONG;
        ride.from = way;
        ahead.ride = Some(ride);
        ahead.next = None;
        if plan.links[k].merges {
            ahead.last = Some(way);
        }
        self.lanes[i].1.ride = None;
        Some(k)
    }

    /// How far along its own tile something on lane `i` may go that comes onto lane
    /// `k` going `way`, and whether it may go beyond if it is `next` there.
    fn room(&self, plan: &Plan, i: usize, k: usize, way: Way, next: bool) -> u16 {
        let lane = &self.lanes[k].1;
        let most = match &lane.ride {
            None => LONG + self.gone(plan, k).unwrap_or(LONG),
            // In a row it keeps a tile's distance.
            Some(ahead) if ahead.from == way => ahead.at,
            // From a slower belt it sets out sooner, to be there when there is room.
            Some(ahead) if lane.way == way && !lane.splits => plan.behind(i, k, ahead.at),
            Some(ahead) => plan.behind(i, k, ahead.at).max(END),
        };
        if next { most } else { most.min(END) }
    }

    /// How far what last left belt `k` is along the next lane. At one speed nothing
    /// catches up with it. At several it may go on slowly, and what comes onto `k`
    /// has to stay a tile behind.
    fn gone(&self, plan: &Plan, k: usize) -> Option<u16> {
        let lane = &self.lanes[k].1;
        if !plan.mixed || lane.splits {
            return None;
        }
        let on = plan.links[k].outs[lane.way as usize]?;
        let ride = self.lanes[on].1.ride.as_ref()?;
        (ride.from == lane.way).then_some(ride.at)
    }

    /// Whether what comes onto lane `k` going `way` is the next to do so.
    fn is_next(&self, plan: &Plan, k: usize, way: Way) -> bool {
        if !plan.links[k].merges {
            return true;
        }
        if let Some(held) = self.held(plan, k) {
            return held == way;
        }
        // Whoever is in the middle of its tile first, or in turn. On a slower belt it
        // has to be further along, or it would hold up the others for too long.
        let lane = &self.lanes[k].1;
        let mut ways = lane.last.unwrap_or(lane.way.back()).others();
        let ready = |from: &Way| {
            let Some(feeder) = plan.links[k].feeders[*from as usize] else {
                return false;
            };
            let look = self.look(plan, feeder);
            let leaves = |item| self.rank(plan, feeder, item, *from).is_some();
            let near = plan.behind(feeder, k, HALF).min(END);
            let (speed, stands) = (plan.speed(feeder), plan.stands(feeder));
            let feeder = &self.lanes[feeder].1;
            feeder.ride.as_ref().is_some_and(|ride| {
                if !feeder.splits {
                    return ride.at + speed >= near && !stands;
                }
                ride.at == HALF
                    && leaves(ride.item)
                    && (!lane.splits
                        || (ride.from != from.back()
                            && self.passes(plan, k, *from, 1, look, ride.item)))
            })
        };
        if let Some(rules) = &lane.rules {
            let rank = |from: Way| rules.sides[from.back() as usize].rank;
            let fed = |from: &Way| plan.links[k].feeders[*from as usize].is_some();
            let best = ways.into_iter().filter(fed).map(rank).min();
            // On a full belt the next thing is a tile behind. So one that goes after
            // it holds back until that has shown itself.
            if best.is_some_and(|best| best < rank(way))
                && lane.ride.as_ref().is_some_and(|ride| ride.at < END)
            {
                return false;
            }
            ways.sort_by_key(|from| rank(*from));
        }
        ways.into_iter().find(ready) == Some(way)
    }

    /// The way of the thing that is sure to come onto lane `k` next.
    fn held(&self, plan: &Plan, k: usize) -> Option<Way> {
        let way = self.lanes[k].1.next?;
        let i = plan.links[k].feeders[way as usize].filter(|&i| !plan.stands(i))?;
        let feeder = &self.lanes[i].1;
        let ride = feeder.ride.as_ref()?;
        (!feeder.splits || (ride.at > HALF && feeder.way == way)).then_some(way)
    }

    /// Whether what is on splitter `i` can leave it going `way`.
    fn opens(&self, plan: &Plan, i: usize, way: Way) -> bool {
        let Some(k) = plan.links[i].outs[way as usize] else {
            return false;
        };
        let Some(ride) = &self.lanes[i].1.ride else {
            return false;
        };
        if self.lanes[k].1.splits && ride.from == way.back() {
            return false;
        }
        let look = self.look(plan, i);
        self.is_next(plan, k, way)
            && self.room(plan, i, k, way, true) > HALF
            && self.fits(plan, k, way, 1, look, ride.item)
    }

    /// How many splitters ahead the one at `i` looks through, so that what it
    /// sends to another doesn't get stuck there. Once that is under way, or has
    /// only one way to go, it just has to get to the next.
    fn look(&self, plan: &Plan, i: usize) -> u8 {
        let Some(ride) = &self.lanes[i].1.ride else {
            return LOOK;
        };
        let open = |way: &Way| {
            *way != ride.from.back()
                && plan.links[i].outs[*way as usize].is_some()
                && self.rank(plan, i, ride.item, *way).is_some()
        };
        let ways = Way::ALL.into_iter().filter(open).count();
        if ride.at > HALF || ways < 2 { 0 } else { LOOK }
    }

    /// Whether lane `k` is sure to take `count` more things that a splitter sends
    /// it going `way`. If it is a splitter too, they also have to get away from
    /// there, and not only back.
    fn fits(&self, plan: &Plan, k: usize, way: Way, count: usize, look: u8, item: T) -> bool {
        let lane = &self.lanes[k].1;
        if !lane.splits {
            return self.free(plan, k, way, count, look, item);
        }
        (lane.ride.is_none() || lane.way != way.back())
            && self.free(plan, k, way, 1, look, item)
            && self.passes(plan, k, way, count, look, item)
    }

    /// Whether `count` things that come onto splitter `k` going `from` can get
    /// away, after what is on it now. They are taken to be more of `item`.
    fn passes(&self, plan: &Plan, k: usize, from: Way, count: usize, look: u8, item: T) -> bool {
        if look == 0 {
            return count == 1;
        }
        let lane = &self.lanes[k].1;
        Way::ALL.into_iter().any(|way| {
            let Some(to) = plan.links[k].outs[way as usize] else {
                return false;
            };
            if self.rank(plan, k, item, way).is_none() {
                return false;
            }
            if way == from.back() || self.held(plan, to).is_some_and(|held| held != way) {
                return false;
            }
            let first = lane.way == way && lane.ride.is_some();
            self.fits(plan, to, way, count + usize::from(first), look - 1, item)
        })
    }

    /// Whether lane `k` is sure to take `count` more things that come in going
    /// `way`, because of free lanes ahead that nothing else can fill.
    fn free(
        &self,
        plan: &Plan,
        k: usize,
        mut way: Way,
        mut count: usize,
        look: u8,
        item: T,
    ) -> bool {
        let start = k;
        let mut k = k;
        loop {
            let lane = &self.lanes[k].1;
            if lane.splits {
                if !lane.leaves() {
                    return false;
                }
                if count > 1 {
                    return self.passes(plan, k, way, count - 1, look, item);
                }
                // One that had its move has made sure already.
                if plan.turns[k] == Turn::Over {
                    return true;
                }
            }
            if lane.ride.is_none() {
                count -= 1;
            } else if plan.stands(k) {
                return false;
            }
            if count == 0 {
                return true;
            }
            way = lane.way;
            let Some(next) = plan.links[k].outs[way as usize] else {
                return lane.quick && lane.ride.as_ref().is_none_or(|ride| ride.at < END);
            };
            let ours = count == 1 && self.held(plan, next) == Some(way);
            if next == start || plan.links[next].merges && !ours {
                return false;
            }
            k = next;
        }
    }

    fn plan(&self) -> Plan {
        let mut links = vec![Links::default(); self.lanes.len()];
        let mut pairs = Vec::new();
        for (i, (pos, lane)) in self.lanes.iter().enumerate() {
            for way in Way::ALL {
                if lane.leads(way)
                    && let Some(k) = self.taker(*pos, way)
                    && !self.lanes[k].1.shuts(way.back())
                {
                    if lane.splits && self.lanes[k].1.splits {
                        pairs.push((i, way, k));
                    } else {
                        links[i].outs[way as usize] = Some(k);
                    }
                }
            }
        }
        // A splitter only leads to another that leads on, and not only back.
        loop {
            let left = pairs.len();
            pairs.retain(|&(i, way, k)| {
                let on = |to: &Way| *to != way.back() && links[k].outs[*to as usize].is_some();
                let leads = Way::ALL.iter().any(on);
                if leads {
                    links[i].outs[way as usize] = Some(k);
                }
                !leads
            });
            if pairs.len() == left {
                break;
            }
        }
        for i in 0..links.len() {
            for way in Way::ALL {
                if let Some(k) = links[i].outs[way as usize] {
                    links[k].feeders[way as usize] = Some(i);
                }
            }
        }
        for link in &mut links {
            link.merges = link.feeders.iter().flatten().count() > 1;
        }
        let paces = self.paces(&mut links);
        Plan {
            speeds: vec![0; paces.len()],
            paces,
            mixed: false,
            beside: false,
            turns: vec![Turn::ToCome; links.len()],
            stack: Vec::new(),
            links,
        }
    }

    /// Finds the belts that each lane gets its speed from. Splitters that lead to
    /// each other share all those around them.
    fn paces(&self, links: &mut [Links]) -> Vec<Pace> {
        let mut paces = Vec::<Pace>::new();
        let mut known = |new: Pace| {
            let known = paces.iter().position(|pace| *pace == new);
            known.unwrap_or_else(|| {
                paces.push(new);
                paces.len() - 1
            })
        };
        let mut seen = vec![false; links.len()];
        for first in 0..links.len() {
            let lane = &self.lanes[first].1;
            if !lane.splits {
                links[first].pace = known(Pace {
                    beside: vec![lane.grade],
                    feeders: Vec::new(),
                });
            }
            if !lane.splits || seen[first] {
                continue;
            }
            seen[first] = true;
            let mut group = vec![first];
            let mut pace = Pace::default();
            let mut done = 0;
            while let Some(&i) = group.get(done) {
                done += 1;
                let Links { outs, feeders, .. } = links[i];
                let leads = feeders.into_iter().flatten().map(|k| &self.lanes[k].1);
                let leads = leads.filter(|lane| !lane.splits).map(|lane| lane.grade);
                pace.feeders.extend(leads);
                for k in outs.into_iter().chain(feeders).flatten() {
                    let lane = &self.lanes[k].1;
                    if !lane.splits {
                        pace.beside.push(lane.grade);
                    } else if !seen[k] {
                        seen[k] = true;
                        group.push(k);
                    }
                }
            }
            if pace.beside.is_empty() {
                pace.beside.push(0);
            }
            pace.beside.sort_unstable();
            pace.beside.dedup();
            pace.feeders.sort_unstable();
            let pace = known(pace);
            for i in group {
                links[i].pace = pace;
            }
        }
        paces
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
            None => tile.next().filter(|&i| !self.lanes[i].1.closed),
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

    /// The lane of a tile that runs up or down if `upright`, or else the level one.
    fn lane_along(&self, pos: TilePos, upright: bool) -> Option<usize> {
        let mut tile = self.tile(pos);
        tile.find(|&i| self.lanes[i].1.way.upright() == upright)
    }

    /// The only lane of a tile.
    fn only(&self, pos: TilePos) -> Option<usize> {
        let tile = self.tile(pos);
        (tile.len() == 1).then_some(tile.start)
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use super::*;
    use crate::noise::Noise;

    /// How far things go in a tick here, so that a tile takes 8 ticks.
    const SPEED: u16 = 8;

    fn at(x: i32, y: i32) -> TilePos {
        TilePos::new(x, y)
    }

    /// Belts drawn in text: `^>v<` run that way, `S` splits, and `+` is a belt
    /// to the right that crosses one down. On an `x` it runs to the left.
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
                    'x' => &[Way::Left, Way::Down],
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

    /// Gives belts the grades drawn in text, one digit to a tile.
    fn grade(belts: &mut Belts<u32>, rows: &[&str]) {
        for (y, row) in (0..).zip(rows) {
            for (x, tile) in (0..).zip(row.chars()) {
                if let Some(grade) = tile.to_digit(10) {
                    for upright in [false, true] {
                        belts.set_grade(at(x, y), upright, grade as u8);
                    }
                }
            }
        }
    }

    /// Steps `ticks` times and returns what left the belts, with the tile it
    /// left to. Tiles in `shut` take nothing.
    fn run(belts: &mut Belts<u32>, ticks: u32, shut: &[TilePos]) -> Vec<(TilePos, u32)> {
        feed(belts, ticks, &[], shut)
    }

    /// The same, with every tile in `from` kept full of its own number.
    fn feed(
        belts: &mut Belts<u32>,
        ticks: u32,
        from: &[TilePos],
        shut: &[TilePos],
    ) -> Vec<(TilePos, u32)> {
        rush(belts, &[SPEED], ticks, from, shut)
    }

    /// The same, with a speed for each grade.
    fn rush(
        belts: &mut Belts<u32>,
        speeds: &[u16],
        ticks: u32,
        from: &[TilePos],
        shut: &[TilePos],
    ) -> Vec<(TilePos, u32)> {
        let mut out = Vec::new();
        for _ in 0..ticks {
            for (item, pos) in (0..).zip(from) {
                belts.put(*pos, item);
            }
            belts.step(speeds, |pos, _, item| {
                let takes = !shut.contains(&pos);
                if takes {
                    out.push((pos, *item));
                }
                takes
            });
        }
        out
    }

    /// Checks that nothing is less than a tile behind what came the same way, but
    /// for things set down in `from`.
    fn in_a_row(belts: &Belts<u32>, from: &[TilePos]) {
        for (pos, ahead) in belts.iter().filter_map(|(pos, l)| Some((pos, l.ride?))) {
            let last = ahead.from.back().after(pos);
            let fed = from.contains(&pos) || from.contains(&last);
            let mut lanes = belts.lanes(last).filter(|_| !fed);
            let lane = lanes.find(|lane| !lane.splits && lane.way == ahead.from);
            if let Some(ride) = lane.and_then(|lane| lane.ride) {
                assert!(ride.at <= ahead.at, "{pos:?}: {ahead:?} and {ride:?}");
            }
        }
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
    fn a_full_belt_moves_as_one_whichever_way_it_runs() {
        for way in Way::ALL {
            let mut tiles = vec![at(0, 0)];
            for _ in 1..9 {
                tiles.push(way.after(tiles[tiles.len() - 1]));
            }
            let mut made = Vec::new();
            // Laid from the start, from the end and in a mixed order.
            for stride in [1, 8, 5] {
                let mut belts = Belts::default();
                for i in 0..9 {
                    belts.lay(tiles[i * stride % 9], way);
                }
                assert_eq!(belts.len(), 9);
                for (item, pos) in (0..).zip(&tiles) {
                    assert!(belts.put(*pos, item));
                }
                // The first is 16 from END, and the others follow a tile apart.
                for tick in 1..=8 * 8 + 2 {
                    let out = run(&mut belts, 1, &[]);
                    assert_eq!(out.len(), usize::from(tick % 8 == 2), "{way:?} {tick}");
                    assert!(
                        belts
                            .iter()
                            .all(|(_, l)| l.ride.is_none_or(|r| r.went == 8))
                    );
                }
                assert!(places(&belts).is_empty());
                made.push(belts);
            }
            assert!(made.iter().all(|belts| *belts == made[0]));
        }
    }

    #[test]
    fn belts_close_up_and_go_on_when_they_get_longer() {
        let end = at(4, 0);
        let mut belts = belts(&[">>>>"]);
        assert_eq!(feed(&mut belts, 100, &[at(0, 0)], &[end]), []);
        let full: Vec<_> = (0..4).map(|x| (at(x, 0), Belts::<u32>::END)).collect();
        assert_eq!(places(&belts), full);
        assert!(
            belts
                .iter()
                .all(|(_, l)| l.ride.is_some_and(|r| r.went == 0))
        );

        belts.lay(end, Way::Down);
        run(&mut belts, 100, &[at(4, 1)]);
        let row = [at(1, 0), at(2, 0), at(3, 0), end].map(|pos| (pos, Belts::<u32>::END));
        assert_eq!(places(&belts), row);
        assert_eq!(run(&mut belts, 100, &[]).len(), 4);
    }

    #[test]
    fn belts_that_meet_head_on_stop_at_each_other() {
        let mut belts = belts(&["><"]);
        belts.put(at(0, 0), 1);
        belts.put(at(1, 0), 2);
        let mut asked = Vec::new();
        for _ in 0..3 {
            belts.step(&[SPEED], |pos, way, item| {
                asked.push((pos, way, *item));
                false
            });
        }
        let once = [(at(1, 0), Way::Right, 1), (at(0, 0), Way::Left, 2)];
        assert_eq!(asked, [once, once].concat(), "from the second tick on");
        assert_eq!(places(&belts), [(at(0, 0), 48), (at(1, 0), 48)]);
    }

    #[test]
    fn a_loop_with_a_gap_never_slows() {
        let mut belts = belts(&[">>v", "^ v", "^<<"]);
        let tiles: Vec<_> = belts.iter().map(|(pos, _)| pos).collect();
        for (item, pos) in (0..).zip(&tiles) {
            assert!(belts.put(*pos, item));
        }
        run(&mut belts, 50, &[]);
        assert_eq!(places(&belts).len(), 8);
        assert!(
            belts
                .iter()
                .all(|(_, l)| l.ride.is_some_and(|r| r.went == 0))
        );

        assert_eq!(belts.pick(tiles[3], |_| true), Some(3));
        for _ in 0..300 {
            run(&mut belts, 1, &[]);
            assert!(
                belts
                    .iter()
                    .all(|(_, l)| l.ride.is_none_or(|r| r.went == 8))
            );
        }
        assert_eq!(places(&belts).len(), 7);
    }

    #[test]
    fn what_comes_onto_a_crossing_gets_on_the_belt_that_runs_its_way() {
        let mut belts = belts(&[">+>", " v "]);
        let cross = at(1, 0);
        assert!(!belts.put(cross, 1), "it doesn't say which");
        assert!(!belts.put_along(cross, Way::Up, 1), "none runs up");
        assert!(belts.put_along(cross, Way::Down, 2));
        assert!(!belts.put_along(cross, Way::Down, 3), "it is taken");
        assert!(belts.put_along(cross, Way::Right, 4));
        let out = run(&mut belts, 60, &[]);
        assert_eq!(
            BTreeMap::from_iter(out),
            [(at(1, 2), 2), (at(3, 0), 4)].into()
        );
        // A single belt takes it whichever way it runs.
        assert!(belts.put_along(at(0, 0), Way::Up, 5));
    }

    #[test]
    fn a_line_turns_around_as_one() {
        for (rows, on, line, turned) in [
            // Around corners, from anywhere on it.
            (
                &[">>v", "  v", " <<"][..],
                at(2, 1),
                &[(0, 0), (1, 0), (2, 0), (2, 1), (2, 2), (1, 2)][..],
                &["<<<", "  ^", " >^"][..],
            ),
            // Straight over another, which stays.
            (
                &[" v ", ">+>", " v "],
                at(0, 1),
                &[(0, 1), (1, 1), (2, 1)],
                &[" v ", "<x<", " v "],
            ),
            // Not into a line that it joins, and that isn't its own.
            (
                &["v  ", ">>>"],
                at(0, 0),
                &[(0, 0), (0, 1), (1, 1), (2, 1)],
                &["^  ", "^<<"],
            ),
            (&[" v ", ">>>"], at(1, 0), &[(1, 0)], &[" ^ ", ">>>"]),
            (
                &[" v ", ">>>"],
                at(1, 1),
                &[(0, 1), (1, 1), (2, 1)],
                &[" v ", "<<<"],
            ),
            // From one splitter to the next.
            (&["S>>S>"], at(1, 0), &[(1, 0), (2, 0)], &["S<<S>"]),
            // A loop has no start, so it is the tile that was asked for.
            (
                &[">v", "^<"],
                at(1, 1),
                &[(1, 1), (0, 1), (0, 0), (1, 0)],
                &["v<", ">^"],
            ),
        ] {
            let mut lines = belts(rows);
            let line: Vec<_> = line.iter().map(|&(x, y)| at(x, y)).collect();
            assert_eq!(lines.line(on), line, "{rows:?}");
            assert!(lines.reverse(on));
            assert_eq!(lines, belts(turned), "{rows:?}");
        }
        // There is no telling which of two that cross, and splitters have no way.
        for on in [at(1, 1), at(3, 1), at(9, 9)] {
            let mut lines = belts(&[" v ", ">+>S", " v "]);
            assert!(lines.line(on).is_empty() && !lines.reverse(on));
        }
    }

    #[test]
    fn one_lane_of_a_crossing_comes_up() {
        let mut belts = belts(&[
            ".v..", //
            ">+>v", //
            ".v.v",
        ]);
        let level = [(0, 1), (1, 1), (2, 1), (3, 1), (3, 2)].map(|(x, y)| at(x, y));
        let upright = [(1, 0), (1, 1), (1, 2)].map(|(x, y)| at(x, y));
        let tiles = |line: Vec<(TilePos, Way)>| -> Vec<TilePos> {
            line.into_iter().map(|(pos, _)| pos).collect()
        };
        assert!(belts.line(at(1, 1)).is_empty(), "there are two");
        assert_eq!(tiles(belts.line_along(at(1, 1), false)), level);
        assert_eq!(tiles(belts.line_along(at(1, 1), true)), upright);
        assert_eq!(belts.line_along(at(0, 1), false)[3].1, Way::Down);
        assert!(belts.line_along(at(0, 1), true).is_empty());
        // The whole level line goes, and the other one stays as it is.
        belts.put_along(at(1, 1), Way::Right, 5);
        for (pos, way) in belts.line_along(at(3, 1), true) {
            let lane = belts.take_up_lane(pos, way.upright()).unwrap();
            assert_eq!(lane.ride.is_some(), pos == at(1, 1));
        }
        assert!(belts.take_up_lane(at(1, 1), false).is_none());
        assert_eq!(belts.line(at(1, 1)), upright);
        assert_eq!(belts.len(), 3);
    }

    #[test]
    fn things_on_a_line_go_back_from_where_they_are() {
        let mut belts = belts(&[">>v", "  v", "  v"]);
        for item in 0..2 {
            belts.put(at(0, 0), item);
            run(&mut belts, 12, &[]);
        }
        let before = spots(&belts, 1.0);
        assert!(belts.reverse(at(1, 0)));
        for (item, (tile, off)) in spots(&belts, 1.0) {
            let (was, there) = before[&item];
            assert_eq!(tile, was);
            assert!(off.distance(there) < 0.02, "{off} {there}");
        }
        let out = run(&mut belts, 100, &[]);
        assert_eq!(out, [(at(-1, 0), 1), (at(-1, 0), 0)]);
    }

    #[test]
    fn crossing_belts_never_mix() {
        let mut belts = belts(&[" v ", ">+>", " v "]);
        let out = feed(&mut belts, 400, &[at(0, 1), at(1, 0)], &[]);
        assert!(out.len() > 90);
        for (pos, item) in out {
            assert_eq!(pos, [at(3, 1), at(1, 3)][item as usize]);
        }
        // Only one is blocked.
        let out = feed(&mut belts, 400, &[at(0, 1), at(1, 0)], &[at(3, 1)]);
        assert!(out.len() > 45 && out.iter().all(|(_, item)| *item == 1));
        // A belt from the side has nowhere to go once two cross.
        let mut belts = super::tests::belts(&[" v ", ">v ", " v "]);
        belts.put(at(0, 1), 7);
        belts.lay(at(1, 1), Way::Left);
        assert_eq!(run(&mut belts, 100, &[]), [(at(1, 1), 7)]);
    }

    #[test]
    fn a_closed_belt_takes_nothing_from_the_side() {
        let under = at(1, 1);
        let mut belts = belts(&[" v ", ">v<", " v "]);
        assert!(belts.close(under, true) && !belts.close(under, true));
        let from = [at(0, 1), at(1, 0), at(2, 1)];
        // What comes from the sides ends there, as at a tile with no belt.
        let out = feed(&mut belts, 400, &from, &[]);
        let ends = [(0, under), (1, at(1, 3)), (2, under)];
        assert!(out.iter().all(|&(pos, item)| ends.contains(&(item, pos))));
        assert!(count(&out, at(1, 3)) > 45 && count(&out, under) > 90);
        assert!(belts.take_up(at(1, 0)).len() == 1 && belts.bend(under).is_none());
        run(&mut belts, 100, &[]);
        assert!(!belts.put_along(under, Way::Right, 5));
        assert!(belts.put_along(under, Way::Down, 5));
        // It stays closed, whichever way it runs and in a save.
        assert!(belts.reverse(under));
        assert_eq!(belts.lanes(under).next().unwrap().way, Way::Up);
        let saved = ron::to_string(&belts).unwrap();
        belts = ron::from_str(&saved).unwrap();
        assert!(belts.lanes(under).all(|lane| lane.closed));
        assert!(belts.close(under, false));
        assert!(!ron::to_string(&belts).unwrap().contains("closed"));
        let out = feed(&mut belts, 400, &[at(0, 1), at(2, 1)], &[]);
        assert!(
            out[4..].iter().all(|(pos, _)| *pos == at(1, 0)),
            "they join"
        );
        // A splitter has no closed sides, and one beside a closed belt leads elsewhere.
        belts.close(under, true);
        belts.split(at(0, 1));
        assert_eq!(belts.joint(at(0, 1), Way::Right), None);
        belts.split(under);
        assert!(!belts.close(under, true));
        assert_eq!(belts.joint(at(0, 1), Way::Right), Some(Joint::Both));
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

    /// Sets the sides of the only splitter.
    fn set(belts: &mut Belts<u32>, sides: &[(Way, Rank, &[u32])]) {
        let at = belts.iter().find(|(_, lane)| lane.splits).unwrap().0;
        let mut all = belts.sides(at).unwrap();
        for (way, rank, only) in sides {
            all[*way as usize] = Side {
                rank: *rank,
                only: only.to_vec(),
                keeps: false,
            };
        }
        assert!(belts.set_sides(at, all));
    }

    /// Makes each side of the only splitter keep what it names.
    fn keep(belts: &mut Belts<u32>) {
        let at = belts.iter().find(|(_, lane)| lane.splits).unwrap().0;
        let mut all = belts.sides(at).unwrap();
        for side in &mut all {
            side.keeps = !side.only.is_empty();
        }
        assert!(belts.set_sides(at, all));
    }

    /// As [`feed`], with the things in `turns` one after the other onto one tile.
    fn mix(
        belts: &mut Belts<u32>,
        ticks: u32,
        (from, turns): (TilePos, &[u32]),
        shut: &[TilePos],
    ) -> Vec<(TilePos, u32)> {
        let mut out = Vec::new();
        let mut turns = turns.iter().cycle().peekable();
        for _ in 0..ticks {
            turns.next_if(|item| belts.put(from, **item));
            out.extend(run(belts, 1, shut));
        }
        out
    }

    #[test]
    fn a_side_goes_before_or_after_the_others() {
        use Rank::{First, Last};
        use Way::{Down, Right, Up};
        let short = (&[" ^ ", ">S>", " v "][..], [at(1, -1), at(3, 1), at(1, 3)]);
        // Longer, with another that joins it, or around corners.
        let long = (
            &[" ^ ", ">S>>>>", " v "][..],
            [at(1, -1), at(6, 1), at(1, 3)],
        );
        let joined = (
            &[" ^  v", ">S>>>>", " v "][..],
            [at(1, -1), at(6, 1), at(1, 3)],
        );
        let bent = (&[" ^>v", ">S^v", " v"][..], [at(1, -1), at(3, 2), at(1, 3)]);
        for ((rows, ends), sides, shut, want) in [
            (short, &[(Right, First, &[][..])][..], &[][..], [0, 60, 0]),
            (long, &[(Right, First, &[])], &[], [0, 60, 0]),
            (joined, &[(Right, First, &[])], &[], [0, 60, 0]),
            (bent, &[(Right, First, &[])], &[], [0, 60, 0]),
            (short, &[(Right, First, &[])], &[1], [30, 0, 30]),
            (long, &[(Right, First, &[])], &[1], [30, 0, 30]),
            (short, &[(Right, First, &[])], &[1, 2], [60, 0, 0]),
            (
                short,
                &[(Up, First, &[]), (Down, First, &[])],
                &[],
                [30, 0, 30],
            ),
            (short, &[(Right, Last, &[])], &[], [30, 0, 30]),
            (short, &[(Right, Last, &[])], &[2], [60, 0, 0]),
            (short, &[(Right, Last, &[])], &[0, 2], [0, 60, 0]),
            (
                short,
                &[(Right, First, &[]), (Up, Last, &[])],
                &[1],
                [0, 0, 60],
            ),
        ] {
            let mut belts = belts(rows);
            set(&mut belts, sides);
            let shut: Vec<_> = shut.iter().map(|&i: &usize| ends[i]).collect();
            let first = feed(&mut belts, 100, &[at(0, 1)], &shut);
            if shut.is_empty() {
                // Not even the first few get lost.
                let mut lost = ends.iter().zip(want).filter(|(_, want)| *want == 0);
                assert!(lost.all(|(end, _)| count(&first, *end) == 0), "{rows:?}");
            }
            let out = feed(&mut belts, 60 * 8, &[at(0, 1)], &shut);
            let got = ends.map(|pos| count(&out, pos));
            for (got, want) in got.iter().zip(want) {
                assert!(
                    got.abs_diff(want) <= 1,
                    "{rows:?} {sides:?} {shut:?}: {got:?}"
                );
            }
        }
        // A slow end gets all that it takes, and the rest goes on.
        let mut belts = belts(short.0);
        set(&mut belts, &[(Right, First, &[])]);
        let mut got = [0; 2];
        for tick in 0..8 * 400 {
            belts.put(at(0, 1), 0);
            belts.step(&[SPEED], |pos, _, _| {
                let slow = pos == at(3, 1);
                let takes = !slow || tick % 40 == 0;
                got[usize::from(slow)] += usize::from(takes);
                takes
            });
        }
        assert!(got[1] >= 78 && got[0] + got[1] > 340, "{got:?}");
    }

    #[test]
    fn each_kind_is_shared_by_itself() {
        use Rank::{Even, First, Last};
        use Way::{Down, Right, Up};
        let three = &[" ^ ", ">S>", " v "][..];
        let two = &["   ", ">S>", " v "][..];
        let ends = [at(1, -1), at(3, 1), at(1, 3)];
        // Half of what comes is 0, in step with two ends.
        let (even, odd) = (&[0, 1][..], &[0, 1, 0, 2, 0, 2, 0, 1][..]);
        let half = [0, 15, 15];
        for (rows, turns, sides, shut, want) in [
            (two, even, &[][..], &[][..], [half, half, [0; 3]]),
            (two, odd, &[], &[], [half, [0, 8, 7], [0, 8, 7]]),
            (three, even, &[], &[], [[10; 3], [10; 3], [0; 3]]),
            // One side takes only some of it, and the other anything.
            (
                two,
                even,
                &[(Right, Even, &[0][..])],
                &[],
                [half, [0, 0, 30], [0; 3]],
            ),
            (
                two,
                odd,
                &[(Right, Even, &[0])],
                &[],
                [half, [0, 0, 15], [0, 0, 15]],
            ),
            // It goes around what is full, and by rank.
            (
                two,
                even,
                &[(Right, Even, &[0])],
                &[1],
                [[0, 0, 30], [0, 0, 30], [0; 3]],
            ),
            (
                two,
                even,
                &[(Right, First, &[0])],
                &[],
                [[0, 30, 0], [0, 0, 30], [0; 3]],
            ),
            (
                two,
                even,
                &[(Right, Last, &[0])],
                &[],
                [[0, 0, 30], [0, 0, 30], [0; 3]],
            ),
            (
                three,
                odd,
                &[(Right, Even, &[0]), (Up, Even, &[0, 1]), (Down, Even, &[2])],
                &[],
                [[15, 15, 0], [15, 0, 0], [0, 0, 15]],
            ),
        ] {
            let mut belts = belts(rows);
            set(&mut belts, sides);
            let shut: Vec<_> = shut.iter().map(|&i: &usize| ends[i]).collect();
            mix(&mut belts, 200, (at(0, 1), turns), &shut);
            let out = mix(&mut belts, 60 * 8, (at(0, 1), turns), &shut);
            for item in 0..3 {
                let got = ends.map(|pos| out.iter().filter(|out| **out == (pos, item)).count());
                for (got, want) in got.iter().zip(want[item as usize]) {
                    assert!(
                        got.abs_diff(want) <= 1,
                        "{rows:?} {turns:?} {sides:?} {shut:?} {item}: {got:?}"
                    );
                }
            }
        }
        // It doesn't remember more kinds than it has to.
        let mut belts = belts(two);
        let all: Vec<u32> = (0..100).collect();
        mix(&mut belts, 2000, (at(0, 1), &all), &[]);
        assert_eq!(belts.lanes(at(1, 1)).next().unwrap().turns.len(), KINDS);
    }

    #[test]
    fn a_side_keeps_what_it_names() {
        use Rank::{Even, First, Last};
        use Way::{Down, Left, Right, Up};
        let rows = &[" ^ ", ">S>", " v "][..];
        let ends = [at(1, -1), at(3, 1), at(1, 3)];
        // Half of what comes is 0. The rest is 1 and 2, not in step with two ends.
        let turns = (at(0, 1), &[0, 1, 0, 2, 0, 2, 0, 1][..]);
        for (sides, shut, want) in [
            // What is named goes there, and the rest is shared by the others.
            (
                &[(Right, Even, &[0][..])][..],
                &[][..],
                [[0, 30, 0], [8, 0, 8], [8, 0, 8]],
            ),
            // On two sides that name it, it takes turns, or it goes by rank.
            (
                &[(Right, Even, &[0]), (Up, Even, &[0, 1])],
                &[],
                [[15, 15, 0], [15, 0, 0], [0, 0, 15]],
            ),
            (
                &[(Right, First, &[0]), (Up, Even, &[0, 1])],
                &[],
                [[0, 30, 0], [15, 0, 0], [0, 0, 15]],
            ),
            // It waits for as long as it can't leave, and holds up the rest.
            (&[(Right, Even, &[0])], &[1], [[0; 3]; 3]),
            // Unless there is a last resort, which is one for the rest as well.
            (
                &[(Right, Even, &[0]), (Down, Last, &[])],
                &[1],
                [[0, 0, 30], [15, 0, 0], [15, 0, 0]],
            ),
            (
                &[(Right, Even, &[0]), (Down, Last, &[])],
                &[],
                [[0, 30, 0], [15, 0, 0], [15, 0, 0]],
            ),
            // It counts without a belt, but not on a side that leads in.
            (&[(Left, Even, &[0])], &[], [[10; 3], [5; 3], [5; 3]]),
        ] {
            let mut belts = belts(rows);
            set(&mut belts, sides);
            keep(&mut belts);
            let shut: Vec<_> = shut.iter().map(|&i: &usize| ends[i]).collect();
            mix(&mut belts, 200, turns, &shut);
            let out = mix(&mut belts, 60 * 8, turns, &shut);
            for item in 0..3 {
                let got = ends.map(|pos| out.iter().filter(|out| **out == (pos, item)).count());
                for (got, want) in got.iter().zip(want[item as usize]) {
                    assert!(
                        got.abs_diff(want) <= 2,
                        "{sides:?} {shut:?} {item}: {got:?}"
                    );
                }
            }
        }
        let mut gone = belts(&["   ", ">S>", " v "]);
        set(&mut gone, &[(Up, Even, &[0])]);
        keep(&mut gone);
        let out = mix(&mut gone, 400, turns, &[]);
        assert!(out.iter().all(|(_, item)| *item != 0) && out.is_empty());
        // Once there is one, it goes on.
        gone.lay(at(1, 0), Way::Up);
        assert!(!mix(&mut gone, 100, turns, &[]).is_empty());
    }

    #[test]
    fn nothing_goes_through_a_side_that_is_shut() {
        use Rank::{Even, First, Last, Never};
        use Way::{Down, Left, Right, Up};
        // A belt that runs past gets nothing, and runs on.
        let mut past = belts(&[" ^^", " S^", " ^^"]);
        set(&mut past, &[(Right, Never, &[])]);
        let out = feed(&mut past, 60 * 8, &[at(1, 2), at(2, 2)], &[]);
        assert!(count(&out, at(1, -1)) > 50 && count(&out, at(2, -1)) > 50);
        assert!(out.iter().all(|(pos, item)| pos.x == 1 + *item as i32));

        let rows = &[" ^ ", ">S>", " v "][..];
        let ends = [at(1, -1), at(3, 1), at(1, 3)];
        for (sides, shut, want) in [
            (&[(Up, Never, &[][..])][..], &[][..], [0, 30, 30]),
            // It is no way around what is full either.
            (&[(Up, Never, &[])], &[1, 2], [0; 3]),
            (&[(Up, Never, &[]), (Right, Last, &[])], &[], [0, 0, 60]),
            // What it names doesn't count.
            (&[(Up, Never, &[0]), (Right, First, &[])], &[], [0, 60, 0]),
            (&[(Up, Never, &[0]), (Right, Even, &[0])], &[], [0, 60, 0]),
            (&[(Left, Never, &[])], &[], [0; 3]),
        ] {
            let mut belts = belts(rows);
            set(&mut belts, sides);
            keep(&mut belts);
            let shut: Vec<_> = shut.iter().map(|&i: &usize| ends[i]).collect();
            feed(&mut belts, 100, &[at(0, 1)], &shut);
            let out = feed(&mut belts, 60 * 8, &[at(0, 1)], &shut);
            let got = ends.map(|pos| count(&out, pos));
            for (got, want) in got.iter().zip(want) {
                assert!(got.abs_diff(want) <= 1, "{sides:?} {shut:?}: {got:?}");
            }
        }

        // Shut while things are on their way, it lets go of none of them. Open
        // again, all goes on.
        for ticks in 0..24 {
            let mut belts = belts(rows);
            let mut put = 0;
            for _ in 0..100 + ticks {
                put += usize::from(belts.put(at(0, 1), 0));
                put -= run(&mut belts, 1, &[]).len();
            }
            set(
                &mut belts,
                &[Up, Right, Down].map(|way| (way, Never, &[][..])),
            );
            put -= run(&mut belts, 100, &[]).len();
            assert_eq!(places(&belts).len(), put, "{ticks}");
            assert!(put > 0 && run(&mut belts, 50, &[]).is_empty());
            set(&mut belts, &[(Right, Even, &[])]);
            let out = run(&mut belts, 100, &[]);
            assert_eq!(out.len(), put, "{ticks}");
            assert!(out.iter().all(|(pos, _)| *pos == ends[1]));
        }

        // Of two side by side either can shut what is between them.
        for (at_one, side) in [(at(1, 0), Right), (at(2, 0), Left)] {
            let mut pair = belts(&[">SS>", " vv "]);
            let mut sides = <[Side<u32>; 4]>::default();
            sides[side as usize].rank = Never;
            assert!(pair.set_sides(at_one, sides));
            let out = feed(&mut pair, 200, &[at(0, 0)], &[]);
            assert!(out.len() > 15 && out.iter().all(|(pos, _)| pos.x == 1));
        }

        // A belt that begins there is no corner then.
        let mut corner = belts(&["S", "v"]);
        corner.lay(at(1, 0), Down);
        assert_eq!(corner.bend(at(1, 0)), Some(Right));
        set(&mut corner, &[(Right, Never, &[])]);
        assert_eq!(corner.bend(at(1, 0)), None);
        assert_eq!(corner.joint(at(0, 0), Right), Some(Joint::Out));
    }

    #[test]
    fn what_comes_in_goes_by_rank_too() {
        use Rank::{First, Last};
        use Way::{Down, Left, Up};
        let from = [at(0, 2), at(2, 0), at(2, 4)];
        for (sides, from, want) in [
            (&[(Left, First, &[][..])][..], &from[..], [60, 0, 0]),
            (&[(Left, Last, &[])], &from, [0, 30, 30]),
            (&[(Left, Last, &[])], &from[..1], [60, 0, 0]),
            (&[(Up, First, &[]), (Down, Last, &[])], &from, [0, 60, 0]),
            (
                &[(Up, First, &[]), (Down, Last, &[])],
                &from[..1],
                [60, 0, 0],
            ),
        ] {
            let mut belts = belts(&["  v  ", "  v  ", ">>S>>", "  ^  ", "  ^  "]);
            set(&mut belts, sides);
            feed(&mut belts, 100, from, &[]);
            let out = feed(&mut belts, 60 * 8, from, &[]);
            let got = [0, 1, 2].map(|item| out.iter().filter(|(_, i)| *i == item).count());
            for (got, want) in got.iter().zip(want) {
                assert!(got.abs_diff(want) <= 1, "{sides:?}: {got:?}");
            }
        }
        // One that comes now and then goes first, and another fills the gaps.
        let mut belts = belts(&[" v ", ">S>", " ^ "]);
        set(&mut belts, &[(Up, Last, &[])]);
        let (mut put, mut got) = (0, [0; 2]);
        for tick in 0..8 * 200 {
            if tick % 24 == 0 {
                put += u32::from(belts.put(at(0, 1), 0));
            }
            belts.put(at(1, 0), 1);
            for (_, item) in run(&mut belts, 1, &[]) {
                got[item as usize] += 1;
            }
        }
        assert!(put >= 66 && got[0] + 2 >= put, "{put} {got:?}");
        assert!(got[1] > 80, "{got:?}");
    }

    #[test]
    fn sides_are_set_and_kept() {
        let mut belts = belts(&[" v ", ">S>", " ^S"]);
        let pos = at(1, 1);
        assert_eq!(belts.sides(at(0, 1)), None);
        assert_eq!(belts.sides(pos), Some(Default::default()));
        assert!(!belts.set_sides(at(0, 1), Default::default()));
        assert!(!belts.set_sides(at(9, 9), Default::default()));
        let plain = belts.clone();
        set(
            &mut belts,
            &[
                (Way::Right, Rank::First, &[5, 6]),
                (Way::Up, Rank::Last, &[]),
            ],
        );
        keep(&mut belts);
        assert_eq!(
            ron::to_string(&belts.lanes(pos).next()).unwrap(),
            "Some((way:Right,splits:true,rules:Some((\
             sides:((rank:Last),(rank:First,only:[5,6],keeps:true),(),())))))"
        );
        assert_eq!(
            ron::from_str::<Belts<u32>>(&ron::to_string(&belts).unwrap()).unwrap(),
            belts
        );
        belts.put(pos, 6);
        belts.renumber(|item| (item != 5).then_some(item + 1));
        assert_eq!(belts.sides(pos).unwrap()[Way::Right as usize].only, [7]);
        assert_eq!(belts.pick(pos, |_| true), Some(7));
        assert!(belts.set_sides(pos, Default::default()));
        assert_eq!(belts, plain, "it is as if nothing had been set");
        let text = "[((x:0,y:1),(way:Up,rules:Some((sides:((),(),(),())))))]";
        let error = ron::from_str::<Belts<u32>>(text).unwrap_err();
        assert!(error.to_string().contains("no splitter"), "{error}");

        for (side, joint) in [
            (Way::Up, Some(Joint::In)),
            (Way::Right, Some(Joint::Out)),
            (Way::Down, Some(Joint::In)),
            (Way::Left, Some(Joint::In)),
        ] {
            assert_eq!(belts.joint(pos, side), joint, "{side:?}");
        }
        assert_eq!(
            belts.joint(at(2, 2), Way::Up),
            Some(Joint::Out),
            "from the side"
        );
        assert_eq!(belts.joint(at(2, 2), Way::Right), None);
        belts.split(at(2, 1));
        assert_eq!(belts.joint(pos, Way::Right), Some(Joint::Both));
    }

    #[test]
    fn a_splitter_waits_in_the_middle_until_a_way_is_free() {
        let shut = [at(1, -1), at(3, 1), at(1, 3)];
        let mut belts = belts(&[" ^ ", ">S>", " v "]);
        assert_eq!(feed(&mut belts, 300, &[at(0, 1)], &shut), []);
        let ride = belts.lanes(at(1, 1)).next().and_then(|lane| lane.ride);
        assert_eq!(ride.map(|ride| (ride.at, ride.went)), Some((HALF, 0)));
        assert_eq!(places(&belts).len(), 5);
        for free in 0..3 {
            let shut: Vec<_> = shut.into_iter().filter(|pos| *pos != shut[free]).collect();
            let out = feed(&mut belts, 80, &[at(0, 1)], &shut);
            assert!(out.len() >= 9, "{free}: {out:?}");
        }
    }

    #[test]
    fn splitters_side_by_side_work_together() {
        let (from, ends) = ([at(0, 0), at(0, 1)], [at(5, 0), at(5, 1)]);
        for (from, shut, want) in [
            (&from[..], &[][..], [60, 60]),
            (&from[..1], &[], [30, 30]),
            (&from[1..], &[], [30, 30]),
            (&from[..1], &ends[..1], [0, 60]),
            (&from, &ends[1..], [60, 0]),
            (&from, &ends[..1], [0, 60]),
        ] {
            let mut belts = belts(&[">>S>>", ">>S>>"]);
            feed(&mut belts, 100, from, shut);
            let out = feed(&mut belts, 60 * 8, from, shut);
            let got = ends.map(|pos| count(&out, pos));
            // Two full lines get in each other's way a little.
            let near = if from.len() == 2 && shut.is_empty() {
                10
            } else {
                1
            };
            for (got, want) in got.iter().zip(want) {
                assert!(got.abs_diff(want) <= near, "{from:?} {shut:?}: {got:?}");
            }
            for item in 0..from.len() {
                assert!(out.iter().any(|(_, i)| *i == item as u32), "{shut:?}");
            }
        }
        // Two belts take turns at a slow end, though one has a splitter more to pass.
        let mut belts = belts(&[">SS>", "  ^ "]);
        let mut got = [0; 2];
        for tick in 0..2000 {
            for (item, pos) in (0..).zip([at(0, 0), at(2, 1)]) {
                belts.put(pos, item);
            }
            belts.step(&[SPEED], |_, _, item| {
                got[*item as usize] += usize::from(tick % 20 == 0);
                tick % 20 == 0
            });
        }
        assert!(got[0] > 45 && got[0].abs_diff(got[1]) <= 1, "{got:?}");
        // A full belt through a row of them.
        let mut belts = super::tests::belts(&[">SSS>S>"]);
        feed(&mut belts, 100, &[at(0, 0)], &[]);
        assert_eq!(feed(&mut belts, 60 * 8, &[at(0, 0)], &[]).len(), 60);
    }

    #[test]
    fn a_splitter_passes_on_all_that_comes() {
        // A line from the side joins three that run up, where the first is full.
        let rows = ["^^^  ", "^^^  ", "SSS<<", "^^^  ", "^^^  "];
        let (side, ups) = (at(4, 2), [at(2, 4), at(1, 4), at(0, 4)]);
        for (ups, want) in [(&ups[..1], 120), (&ups[..2], 180), (&ups, 180)] {
            for first in [false, true] {
                let mut belts = belts(&rows);
                let mut sides: [Side<u32>; 4] = Default::default();
                if first {
                    sides[Way::Down as usize].rank = Rank::First;
                }
                for x in 0..3 {
                    assert!(belts.set_sides(at(x, 2), sides.clone()));
                }
                let from: Vec<TilePos> = ups.iter().copied().chain([side]).collect();
                feed(&mut belts, 60 * 8, &from, &[]);
                let out = feed(&mut belts, 60 * 8, &from, &[]);
                assert!(
                    out.len().abs_diff(want) <= 10,
                    "{ups:?} {first}: {}",
                    out.len()
                );
                let last = out.iter().filter(|(_, item)| *item == ups.len() as u32);
                let last = last.count();
                assert!(ups.len() == 3 || last >= 55, "{ups:?} {first}: {last}");
            }
        }
    }

    #[test]
    fn faster_belts_carry_more() {
        let (two, three) = ([at(0, 0), at(0, 2)], [at(0, 0), at(0, 1), at(0, 2)]);
        let one = &two[..1];
        for (rows, grades, from, want) in [
            (&[">>>>"][..], &["0000"][..], one, &[60][..]),
            (&[">>>>"], &["1111"], one, &[120]),
            // A line carries what its slowest part can.
            (&[">>>>>>"], &["111000"], one, &[60]),
            (&[">>>>>>"], &["000111"], one, &[60]),
            (&[">>>v  ", "  v<  ", "  >>>>"], &["010101"; 3], one, &[60]),
            // Splitters keep up with the belts around them, also in a row.
            (&[">S>"], &["1 1"], one, &[120]),
            (&[">SS>"], &["1  1"], one, &[120]),
            (&[">SSS>"], &["1   1"], one, &[120]),
            (
                &[">SSS>  ", "       ", "    >>>"],
                &["0   0  ", "", "    111"],
                one,
                &[60],
            ),
            (&[">SSS>>"], &["1   00"], one, &[60]),
            (
                &["  ^>", ">SS ", "  v>"],
                &["1 00", "1", "  00"],
                &[at(0, 1)],
                &[120],
            ),
            // Slow belts fill a fast one together, and share it with a fast one.
            (&["v  ", ">>>", "^  "], &["0", "111", "0"], &two, &[60, 60]),
            (&["v  ", "S>>", "^  "], &["0", " 11", "0"], &two, &[60, 60]),
            (
                &["v  ", "v  ", "SS>", "^  ", "^  "],
                &["0", "0", "  1", "0", "0"],
                &[at(0, 0), at(0, 4)],
                &[60, 60],
            ),
            (
                &[">v ", " >>", ">^ "],
                &["00", " 11", "00"],
                &two,
                &[60, 60],
            ),
            (
                &[">v ", ">>>", ">^ "],
                &["00", "011", "00"],
                &three,
                &[40, 40, 40],
            ),
            (
                &[">v ", " >>", ">^ "],
                &["00", " 11", "11"],
                &two,
                &[60, 60],
            ),
            (
                &[">v ", " >>", ">^ "],
                &["00", " 00", "11"],
                &two,
                &[30, 30],
            ),
        ] {
            for speeds in [[8, 16], [4, 8], [16, 32]] {
                let mut belts = belts(rows);
                grade(&mut belts, grades);
                let tiles = 60 * 64 / u32::from(speeds[0]);
                rush(&mut belts, &speeds, tiles, from, &[]);
                let mut out = Vec::new();
                for _ in 0..tiles {
                    out.extend(rush(&mut belts, &speeds, 1, from, &[]));
                    in_a_row(&belts, from);
                }
                for (item, want) in (0..).zip(want) {
                    let got = out.iter().filter(|(_, i)| *i == item).count();
                    // A step is never a whole half of a tile.
                    let near = if speeds[1] > FAST { 5 } else { 1 };
                    assert!(
                        got.abs_diff(*want) <= near,
                        "{rows:?} {grades:?} {speeds:?}: {got}"
                    );
                }
            }
        }
    }

    #[test]
    fn what_a_slow_first_side_leaves_is_shared_evenly() {
        for first in [Way::Up, Way::Right, Way::Down] {
            let mut belts = belts(&["  ^", ">>S>", "  v"]);
            grade(&mut belts, &["  1", "11 1", "  1"]);
            let mut sides: [Side<u32>; 4] = Default::default();
            sides[first as usize].rank = Rank::First;
            assert!(belts.set_sides(at(2, 1), sides));
            assert!(belts.set_grade(first.after(at(2, 1)), first.upright(), 0) == Some(1));
            let mut left = [0; 4];
            for _ in 0..64 * 30 {
                belts.put(at(0, 1), 5);
                belts.step(&[8, 16], |pos, way, _| {
                    left[way as usize] += u32::from(pos != at(0, 1));
                    true
                });
            }
            let others = Way::ALL
                .iter()
                .filter(|way| **way != first && **way != Way::Left);
            let others: Vec<u32> = others.map(|way| left[*way as usize]).collect();
            assert!(left[first as usize] >= 235, "{first:?}: {left:?}");
            assert!(others[0].abs_diff(others[1]) <= 2, "{first:?}: {left:?}");
        }
    }

    #[test]
    fn a_very_slow_belt_gets_its_turn() {
        for rows in [&["  v ", ">>>>"], &["  v ", ">>S>"]] {
            for (grades, slow) in [(&["  1 ", "0011"], 0), (&["  0 ", "1111"], 1)] {
                let mut belts = belts(rows);
                grade(&mut belts, grades);
                let from = [at(0, 1), at(2, 0)];
                let out = rush(&mut belts, &[1, 31], 64 * 20, &from, &[]);
                let got = out.iter().filter(|(_, item)| *item == slow).count();
                assert!(
                    got >= 15 && out.len() > 8 * got,
                    "{rows:?} {grades:?}: {got}"
                );
            }
        }
    }

    #[test]
    fn a_line_with_slow_belts_closes_up_and_goes_on() {
        let rows = &[">>>>v", " v<<<", " >>>>"];
        for speeds in [[8, 16], [3, 31], [16, 5], [13, 14]] {
            let (from, end) = ([at(0, 0)], at(5, 2));
            let mut belts = belts(rows);
            grade(&mut belts, &["11010", " 0011", " 1101"]);
            for _ in 0..600 {
                assert_eq!(rush(&mut belts, &speeds, 1, &from, &[end]), []);
                in_a_row(&belts, &from);
            }
            assert!(places(&belts).iter().all(|(_, at)| *at == END));
            assert_eq!(places(&belts).len(), 13);
            let mut out = Vec::new();
            for _ in 0..600 {
                out.extend(rush(&mut belts, &speeds, 1, &[], &[]));
                in_a_row(&belts, &[]);
            }
            assert_eq!(out.len(), 13, "{speeds:?}");
        }
        // Around a loop with a gap, as fast as its slow belts go.
        let mut belts = belts(&[">>v", "^ v", "^<<"]);
        grade(&mut belts, &["110", "1 0", "111"]);
        let tiles: Vec<_> = belts.iter().map(|(pos, _)| pos).collect();
        for (item, pos) in (0..7).zip(&tiles) {
            belts.put(*pos, item);
        }
        let (mut passed, mut last) = (0, None);
        for _ in 0..8 * 100 {
            rush(&mut belts, &[8, 16], 1, &[], &[]);
            in_a_row(&belts, &[]);
            let now = belts.lanes(at(2, 1)).find_map(|lane| Some(lane.ride?.item));
            passed += usize::from(now.is_some() && now != last);
            last = now.or(last);
        }
        assert_eq!(places(&belts).len(), 7);
        assert!(passed > 80, "{passed}");
    }

    #[test]
    fn a_slow_side_gets_what_it_can_and_the_rest_goes_on() {
        use Rank::{First, Last};
        use Way::{Down, Left, Right, Up};
        let ends = [at(1, -1), at(4, 2), at(1, 5)];
        for (grades, sides, want) in [
            // The way out to the right is slow.
            (
                [" 1", " 1", "1 00", " 1", " 1"],
                &[(Right, First, &[][..]), (Up, Last, &[])][..],
                [0, 60, 60],
            ),
            (
                [" 0", " 0", "1 00", " 1", " 1"],
                &[(Down, Last, &[])],
                [60, 60, 0],
            ),
            (
                [" 0", " 0", "1 00", " 1", " 1"],
                &[(Up, First, &[]), (Right, Last, &[])],
                [60, 0, 60],
            ),
            (
                [" 1", " 1", "1 00", " 1", " 1"],
                &[(Up, First, &[])],
                [120, 0, 0],
            ),
        ] {
            let mut belts = belts(&[" ^ ", " ^ ", ">S>>", " v ", " v "]);
            grade(&mut belts, &grades);
            set(&mut belts, sides);
            rush(&mut belts, &[8, 16], 100, &[at(0, 2)], &[]);
            let out = rush(&mut belts, &[8, 16], 60 * 8, &[at(0, 2)], &[]);
            let got = ends.map(|pos| count(&out, pos));
            let near = got
                .iter()
                .zip(want)
                .all(|(got, want)| got.abs_diff(want) <= 1);
            assert!(near, "{grades:?} {sides:?}: {got:?}");
        }
        // What comes in on a slow side goes first, and a fast one fills the gaps.
        let mut belts = belts(&["  v ", ">>S>"]);
        grade(&mut belts, &["  1", "00 1"]);
        set(&mut belts, &[(Left, First, &[])]);
        let from = [at(0, 1), at(2, 0)];
        rush(&mut belts, &[8, 16], 100, &from, &[]);
        let out = rush(&mut belts, &[8, 16], 60 * 8, &from, &[]);
        let got = [0, 1].map(|item| out.iter().filter(|(_, i)| *i == item).count());
        assert!(got.iter().all(|got| got.abs_diff(60) <= 1), "{got:?}");
    }

    #[test]
    fn a_belt_that_stands_still_holds_up_no_other() {
        // One on its way in stops, and so does one of two ways out.
        let mut belts = belts(&[" v   ", ">>S> ", "  v  "]);
        grade(&mut belts, &[" 1", "00 0", "  1"]);
        let from = [at(0, 1), at(1, 0)];
        for ticks in 0..20 {
            let mut belts = belts.clone();
            rush(&mut belts, &[8, 8], 100 + ticks, &from, &[]);
            let out = rush(&mut belts, &[8, 0], 60 * 8, &from[..1], &[]);
            assert!(count(&out, at(4, 1)) >= 57, "{ticks}: {}", out.len());
            let on = places(&belts).len();
            let out = rush(&mut belts, &[8, 8], 200, &[], &[]);
            assert_eq!(out.len(), on, "{ticks}");
        }
        // With no speeds at all nothing moves.
        rush(&mut belts, &[8], 100, &from, &[]);
        let before = places(&belts);
        rush(&mut belts, &[], 10, &[], &[at(4, 1), at(2, 3)]);
        assert_eq!(places(&belts), before);
    }

    #[test]
    fn belts_get_another_grade_in_place() {
        let pos = at(1, 1);
        let mut belts = belts(&[" v ", ">>>", " ^S"]);
        assert!(belts.close(at(0, 1), true));
        for _ in 0..30 {
            feed(&mut belts, 1, &[at(1, 0), at(0, 1), at(1, 2)], &[]);
            let mut graded = belts.clone();
            assert_eq!(graded.set_grade(pos, false, 3), Some(0));
            assert_eq!(graded.set_grade(at(0, 1), false, 1), Some(0));
            assert_eq!(graded.lanes(pos).next().unwrap().grade, 3);
            assert_ne!(graded, belts);
            // It goes on from there, and back it is as if nothing had been.
            let mut on = graded.clone();
            rush(&mut on, &[8, 8, 8], 9, &[], &[]);
            assert_eq!(graded.set_grade(pos, false, 0), Some(3));
            assert_eq!(graded.set_grade(at(0, 1), false, 0), Some(1));
            assert_eq!(graded, belts);
            run(&mut graded, 9, &[]);
            assert_eq!(places(&on), places(&graded));
        }
        let mut one = super::tests::belts(&[">>"]);
        one.put(at(0, 0), 1);
        for (grade, to) in [(0, 40), (1, 56), (0, 0)] {
            one.set_grade(at(0, 0), false, grade);
            rush(&mut one, &[8, 16], 1, &[], &[]);
            assert_eq!(places(&one)[0].1, to, "it goes faster at once");
        }
        for (pos, upright) in [
            (pos, true),
            (at(2, 2), false),
            (at(2, 2), true),
            (at(9, 9), true),
        ] {
            assert_eq!(belts.set_grade(pos, upright, 1), None);
        }

        // Each of two that cross has its own. It stays with a belt that turns.
        let grades = |belts: &Belts<u32>| belts.lanes(pos).map(|l| l.grade).collect::<Vec<_>>();
        let mut belts = super::tests::belts(&["   ", " + ", "   "]);
        assert_eq!(belts.set_grade(pos, true, 2), Some(0));
        assert_eq!(grades(&belts), [0, 2]);
        assert_eq!(belts.set_grade(pos, false, 1), Some(0));
        assert!(belts.lay(pos, Way::Up) && belts.lay(pos, Way::Left));
        assert_eq!(grades(&belts), [1, 2]);
        assert_eq!(belts.take_up_lane(pos, false).unwrap().grade, 1);
        assert!(belts.turn(pos, Way::Right) && belts.reverse(pos) && belts.close(pos, true));
        assert_eq!(grades(&belts), [2]);
        assert_eq!(belts.split(pos), None);
        assert_eq!(grades(&belts), [0], "a splitter has none");
    }

    #[test]
    fn grades_of_one_speed_make_no_difference() {
        for seed in 0..40 {
            let mut plain = network(seed);
            let mut graded = plain.clone();
            shuffle(&mut graded, seed);
            let from = sources(&plain);
            let speed = [3, 8, 13, 31][seed as usize % 4];
            for tick in 0..200 {
                let out = rush(&mut plain, &[speed], 1, &from, &[]);
                assert_eq!(rush(&mut graded, &[speed; 3], 1, &from, &[]), out);
                let rides = |belts: &Belts<u32>| -> Vec<_> {
                    belts
                        .iter()
                        .map(|(_, lane)| (lane.way, lane.ride))
                        .collect()
                };
                assert_eq!(rides(&graded), rides(&plain), "{seed} {tick}");
            }
        }
    }

    #[test]
    fn tiles_change_and_keep_what_is_on_them() {
        let pos = at(0, 0);
        let ways = |belts: &Belts<u32>| belts.lanes(pos).map(|l| l.way).collect::<Vec<_>>();
        let mut belts = Belts::default();
        assert!(!belts.turn(pos, Way::Up) && !belts.has(pos) && belts.is_empty());
        assert!(!belts.put(pos, 1));
        assert!(belts.lay(pos, Way::Up) && belts.has(pos));
        assert!(!belts.lay(pos, Way::Up), "nothing new");
        assert!(belts.put(pos, 1) && !belts.put(pos, 2));
        assert!(belts.lay(pos, Way::Down) && belts.turn(pos, Way::Left));
        assert_eq!(ways(&belts), [Way::Left]);

        assert!(belts.lay(pos, Way::Up) && belts.lay(pos, Way::Down));
        assert_eq!(ways(&belts), [Way::Left, Way::Down]);
        assert_eq!((belts.len(), belts.iter().count()), (2, 2));
        assert!(!belts.turn(pos, Way::Up) && !belts.put(pos, 2));
        assert_eq!(belts.pick(pos, |item| *item == 2), None);
        let lanes = belts.take_up(pos);
        assert_eq!(lanes[0].ride.map(|ride| ride.item), Some(1));
        assert!(lanes[1].ride.is_none() && lanes.len() == 2);
        assert!(belts.is_empty() && belts.take_up(pos).is_empty());
    }

    #[test]
    fn things_can_be_picked_and_kept() {
        let mut belts = belts(&[">>>"]);
        for x in 0..3 {
            belts.put(at(x, 0), x as u32);
        }
        assert_eq!(belts.pick(at(1, 0), |item| *item == 1), Some(1));
        assert_eq!(belts.pick(at(1, 0), |_| true), None);
        belts.retain(|item| {
            *item += 10;
            *item != 10
        });
        assert_eq!(belts.len(), 3);
        assert_eq!(run(&mut belts, 100, &[]), [(at(3, 0), 12)]);
    }

    #[test]
    fn anything_becomes_a_splitter() {
        let pos = at(1, 0);
        for (rows, on, left, over) in [
            ("   ", 0, None, None),
            (" > ", 1, Some(1), None),
            ("  +", 0, None, None),
        ] {
            let mut belts = belts(&[rows]);
            if on > 0 {
                belts.put(pos, 1);
            }
            assert_eq!(belts.split(pos), over, "{rows}");
            assert_eq!(belts.pick(pos, |_| true), left, "{rows}");
            assert!(!belts.lay(pos, Way::Up) && !belts.turn(pos, Way::Up));
            assert!(belts.lanes(pos).all(|lane| lane.splits));
            assert_eq!(belts.lanes(pos).count(), 1);
        }
        // Both ways of a crossing are full.
        let mut belts = belts(&[" v ", ">+>", " v "]);
        belts.put(at(0, 1), 1);
        belts.put(at(1, 0), 2);
        run(&mut belts, 8, &[]);
        assert_eq!(belts.split(at(1, 1)), Some(2));
        assert_eq!(belts.split(at(1, 1)), None);
        assert_eq!(run(&mut belts, 100, &[]).len(), 1);
        // Something set down on it can go any way.
        for way in Way::ALL {
            let mut belts = Belts::default();
            belts.split(pos);
            belts.lay(way.after(pos), way);
            assert!(belts.put(pos, 1) && !belts.put(pos, 2));
            let end = way.after(way.after(pos));
            assert_eq!(run(&mut belts, 100, &[]), [(end, 1)]);
        }
        assert_eq!(belts.take_up(at(1, 1)).len(), 1);
        assert!(!belts.has(at(1, 1)));
    }

    #[test]
    fn corners_know_the_way_in() {
        for (rows, want) in [
            (&["   ", ">v ", "   "][..], Some(Way::Right)),
            (&["   ", " v<", "   "], Some(Way::Left)),
            (&["   ", ">v<", "   "], None),
            (&[" v ", ">v ", "   "], None),
            (&[" v ", " v ", "   "], None),
            (&["   ", "<v>", " ^ "], None),
            (&["   ", ">+ ", "   "], None),
            (&["   ", "Sv ", "   "], Some(Way::Right)),
            (&["   ", ">S ", "   "], None),
        ] {
            assert_eq!(belts(rows).bend(at(1, 1)), want, "{rows:?}");
        }
        assert_eq!(belts(&[" "]).bend(at(0, 0)), None);
    }

    #[test]
    fn saves_are_short_and_go_on_the_same() {
        let mut belts = belts(&[" v ", ">S>", "  v"]);
        belts.put(at(0, 1), 5);
        run(&mut belts, 5, &[]);
        assert_eq!(
            ron::to_string(&belts).unwrap(),
            "[((x:0,y:1),(way:Right)),((x:1,y:0),(way:Down)),\
             ((x:1,y:1),(way:Right,splits:true,ride:Some((item:5,from:Right,at:24,went:24)),last:Some(Right))),\
             ((x:2,y:1),(way:Right)),((x:2,y:2),(way:Down))]"
        );
        // A grade is only there if it isn't the first, so what has none still loads.
        let text = "[((x:0,y:1),(way:Right,closed:true)),((x:1,y:1),(way:Right,grade:2))]";
        let mut graded = ron::from_str::<Belts<u32>>(text).unwrap();
        assert_eq!(ron::to_string(&graded).unwrap(), text);
        assert_eq!(graded.set_grade(at(1, 1), false, 0), Some(2));
        let text = text.replace(",grade:2", "");
        assert_eq!(ron::to_string(&graded).unwrap(), text);
        assert_eq!(ron::from_str::<Belts<u32>>(&text).unwrap(), graded);
        for (text, why) in [
            (
                "[((x:0,y:1),(way:Right)),((x:0,y:1),(way:Left))]",
                "don't fit",
            ),
            (
                "[((x:0,y:1),(way:Up,splits:true)),((x:0,y:1),(way:Left))]",
                "don't fit",
            ),
            (
                "[((x:0,y:1),(way:Up,ride:Some((item:5,from:Up,at:64,went:0))))]",
                "past the end",
            ),
        ] {
            let error = ron::from_str::<Belts<u32>>(text).unwrap_err();
            assert!(error.to_string().contains(why), "{error}");
        }
    }

    /// Where every ride is in the world.
    fn spots(belts: &Belts<u32>, alpha: f64) -> BTreeMap<u32, (TilePos, DVec2)> {
        let spot = |(pos, lane): (TilePos, &Lane<u32>)| {
            let ride = lane.ride?;
            Some((
                ride.item,
                (pos, pos.center() + ride.offset(lane.way, alpha)),
            ))
        };
        belts.iter().filter_map(spot).collect()
    }

    #[test]
    fn things_are_drawn_without_jumps() {
        for speeds in [1, 7, 8, 31, 200]
            .map(|speed| [speed; 2])
            .into_iter()
            .chain([[8, 16], [31, 3], [2, 200]])
        {
            let speed = speeds[0].max(speeds[1]);
            let mut belts = belts(&["v<<", ">v ", "vS ", ">>v"]);
            grade(&mut belts, &["010", "10", "1", "010"]);
            belts.put(at(2, 0), 0);
            let mut last = spots(&belts, 1.0)[&0].1;
            loop {
                belts.step(&speeds, |_, _, _| true);
                let Some((_, from)) = spots(&belts, 0.0).get(&0).copied() else {
                    break;
                };
                assert!((from - last).length() < 1e-12, "{speed}: {last} to {from}");
                let (half, to) = (spots(&belts, 0.5)[&0].1, spots(&belts, 1.0)[&0].1);
                let (first, second) = ((half - from).length(), (to - half).length());
                let step = f64::from(speed.min(FAST)) / f64::from(LONG);
                assert!(first <= step / 2.0 + 1e-12 && second <= step / 2.0 + 1e-12);
                last = to;
            }
            assert!(
                (last - DVec2::new(2.5, 3.5)).length() < 0.5,
                "{speed}: {last}"
            );
        }
    }

    /// Belts and splitters laid at random, always the same for a seed.
    fn network(seed: u64) -> Belts<u32> {
        let noise = Noise::new(seed);
        let dice = |id: u64, pos: TilePos, sides: u64| noise.fork(id).bits(pos.x, pos.y) % sides;
        let mut belts = Belts::default();
        for pos in (0..36).map(|i| at(i % 6, i / 6)) {
            let way = |id| Way::ALL[dice(id, pos, 4) as usize];
            match dice(0, pos, 10) {
                0 | 1 => continue,
                2..=4 if seed % 3 > 0 => assert_eq!(belts.split(pos), None),
                5 => assert!(belts.lay(pos, way(1)) | belts.lay(pos, way(2))),
                _ => assert!(belts.lay(pos, way(1))),
            }
        }
        belts
    }

    /// Gives belts one of three grades at random.
    fn shuffle(belts: &mut Belts<u32>, seed: u64) {
        let noise = Noise::new(seed).fork(60);
        let lanes: Vec<_> = belts
            .iter()
            .map(|(pos, l)| (pos, l.way.upright()))
            .collect();
        for (pos, upright) in lanes {
            let grade = noise.fork(upright.into()).bits(pos.x, pos.y) % 3;
            belts.set_grade(pos, upright, grade as u8);
        }
    }

    /// The tiles that no lane leads to.
    fn sources(belts: &Belts<u32>) -> Vec<TilePos> {
        let plan = belts.plan();
        let lanes = belts.iter().zip(&plan.links);
        lanes
            .filter(|(_, links)| links.feeders == [None; 4])
            .map(|((pos, _), _)| pos)
            .collect()
    }

    /// Any line of it turns around without a change to the rest.
    fn turns_around(belts: &Belts<u32>) {
        for (pos, _) in belts.iter() {
            let line = belts.line(pos);
            let mut turned = belts.clone();
            for (item, pos) in (0..).zip(&line) {
                turned.put(*pos, item);
            }
            let before = spots(&turned, 1.0);
            assert_eq!(turned.reverse(pos), !line.is_empty());
            for pair in line.windows(2) {
                let back = Way::between(pair[1], pair[0]).unwrap();
                let runs = |belts: &Belts<u32>, pos, way| belts.lanes(pos).any(|l| l.way == way);
                assert!(runs(belts, pair[0], back.back()) && runs(&turned, pair[1], back));
            }
            for (item, (pos, spot)) in spots(&turned, 1.0) {
                assert_eq!(before[&item].0, pos);
                assert!(before[&item].1.distance(spot) < 0.02);
            }
            let lanes = |belts: &Belts<u32>| {
                let on = belts.iter().filter(|(pos, _)| !line.contains(pos));
                on.map(|(pos, lane)| (pos, lane.clone()))
                    .collect::<Vec<_>>()
            };
            assert_eq!(lanes(belts), lanes(&turned));
            assert_eq!(belts.len(), turned.len());
            run(&mut turned, 50, &[]);
        }
    }

    #[test]
    fn a_splitter_ends_at_what_stands_beside_it() {
        // Something stands above the splitter and takes so many even items.
        let feed = |sides: Option<[Side<u32>; 4]>, room: usize, on: bool| {
            let mut belts = Belts::default();
            for x in 0..if on { 6 } else { 3 } {
                belts.lay(at(x, 1), Way::Right);
            }
            belts.split(at(2, 1));
            if let Some(sides) = sides {
                belts.set_sides(at(2, 1), sides);
            }
            let (mut put, mut above, mut along) = (0, Vec::new(), Vec::new());
            for _ in 0..600 {
                put += u32::from(belts.put(at(0, 1), put));
                belts.step_beside(&[SPEED], |pos, way, &item| {
                    assert_ne!(way, Way::Left, "never back");
                    if pos == at(2, 0) && item % 2 == 0 && above.len() < room {
                        above.push(item);
                    } else if pos == at(6, 1) {
                        along.push(item);
                    } else {
                        return false;
                    }
                    true
                });
            }
            (above, along)
        };
        let evens = |to: u32| (0..to).step_by(2).collect::<Vec<_>>();
        // Until that is full, both ways get their share, and then all of it goes on.
        let (above, along) = feed(None, 5, true);
        assert_eq!(above.len(), 5);
        assert!(along.len() > 50 && above.iter().all(|item| !along.contains(item)));
        // Nothing goes there if that side is shut, or for other things.
        let side = |rank, only: &[u32]| {
            let mut sides: [Side<u32>; 4] = Default::default();
            sides[Way::Up as usize] = Side {
                rank,
                only: only.to_vec(),
                keeps: false,
            };
            Some(sides)
        };
        assert_eq!(feed(side(Rank::Never, &[]), 5, true).0, []);
        assert_eq!(feed(side(Rank::Even, &[4, 7]), 5, true).0, [4]);
        // It can go before all others, or only take what they don't.
        assert_eq!(feed(side(Rank::First, &[]), 5, true).0, evens(10));
        assert_eq!(feed(side(Rank::Last, &[]), 5, true).0, []);
        // With no other way out, the first thing that isn't taken holds up the rest.
        assert_eq!(feed(None, 5, false), (vec![0], vec![]));
    }

    /// Feeds belts and splitters laid at random. Nothing gets lost, jumps or goes
    /// back to the splitter it came from, and a copy loaded from a save goes on
    /// the same.
    #[test]
    fn any_network_holds_together() {
        for seed in 0..80 {
            let noise = Noise::new(seed);
            let dice =
                |id: u64, pos: TilePos, sides: u64| noise.fork(id).bits(pos.x, pos.y) % sides;
            let mut belts = network(seed);
            // The second half goes at different speeds.
            if seed >= 40 {
                shuffle(&mut belts, seed);
            }
            turns_around(&belts);
            // Some of the splitters sort what comes and go by rank.
            let splitters: Vec<_> = belts.iter().filter(|(_, lane)| lane.splits).collect();
            let splitters: Vec<_> = splitters.into_iter().map(|(pos, _)| pos).collect();
            for pos in splitters {
                let sides = Way::ALL.map(|way| {
                    let id = 10 + 2 * way as u64;
                    let kind = dice(id, pos, 6) as u32;
                    Side {
                        rank: Rank::ALL[dice(id + 1, pos, 4) as usize],
                        only: (0..if kind < 3 { 600 } else { 0 })
                            .filter(|item| item % 3 == kind)
                            .collect(),
                        keeps: dice(id + 20, pos, 2) == 0,
                    }
                });
                if seed % 2 > 0 {
                    assert!(belts.set_sides(pos, sides));
                }
            }
            // Fed where nothing else comes in.
            let from = sources(&belts);
            let speeds = [0, 1, 2].map(|x| [3, 8, 13, 31][dice(3, at(x, 0), 4) as usize]);
            let mixed = seed >= 40 && speeds.windows(2).any(|pair| pair[0] != pair[1]);
            let (mut put, mut gone) = (0, 0);
            let mut paths = BTreeMap::<u32, Vec<TilePos>>::new();
            let mut copy = belts.clone();
            for tick in 0..400 {
                for pos in &from {
                    if belts.put(*pos, put) {
                        assert!(copy.put(*pos, put));
                        put += 1;
                    }
                }
                if tick % 100 == 50 {
                    copy = ron::from_str(&ron::to_string(&belts).unwrap()).unwrap();
                }
                let before = spots(&belts, 1.0);
                // In some of them the splitters end at what stands beside them.
                let mut into = |pos, _, _: &u32| {
                    let takes = dice(4, pos, 3) > 0;
                    gone += usize::from(takes);
                    takes
                };
                let same = |pos, _, _: &u32| dice(4, pos, 3) > 0;
                if seed % 4 < 2 {
                    belts.step(&speeds, &mut into);
                    copy.step(&speeds, same);
                } else {
                    belts.step_beside(&speeds, &mut into);
                    copy.step_beside(&speeds, same);
                }
                assert_eq!(copy, belts, "{seed} {tick}");
                if mixed {
                    in_a_row(&belts, &from);
                }
                let now = spots(&belts, 0.0);
                assert_eq!(now.len() + gone, put as usize, "{seed} {tick}");
                for (item, (pos, spot)) in now {
                    let jump = (spot - before[&item].1).length();
                    assert!(jump < 1e-12, "{seed} {tick}: {item} at {pos:?}");
                    let path = paths.entry(item).or_default();
                    if path.last() != Some(&pos) {
                        assert!(path.iter().nth_back(1) != Some(&pos), "{seed} {tick}");
                        path.push(pos);
                    }
                }
            }
        }
    }
}
