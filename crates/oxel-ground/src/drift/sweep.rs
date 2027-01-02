//! What the wind moves in a while, tile by tile. Wherever the load is more than
//! the wind can carry it settles, and wherever it is less it picks up more. What
//! leaves a tile arrives in the next one.
use crate::drift::law::{Grain, Lifts, Snow, Surface};
use crate::drift::shape::{self, Beyond, Rim, SIDES, Side, Stands, Way, along, number};
use crate::drift::{CELL, CELLS, Key, SIDE};
use oxel_systems::{STANDARD_GRAVITY, Span, Time};
use std::collections::{BTreeMap, BTreeSet};

/// The numbers behind the steps of the drift.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SweepParams {
    /// Size of the sand that flies, m. Beaches and dunes have 0.18 to 0.5 mm.
    pub sand: f64,
    /// Most that a cell should grow or shrink in one step, m. The wind follows the
    /// shape, and with three times as much bumps begin to swing.
    pub growth: f64,
    /// A tile brings in the next one when its edge changes faster than this, and
    /// rests below a fifth of it, in m/s.
    pub matters: f64,
    /// Drag over that on flat ground from which on a place counts as open.
    pub open: f64,
    /// A load of no account, kg/m/s.
    pub nothing: f64,
    /// Steps in s. A new tile begins with the first. The shortest is for a
    /// hurricane, which lays down 1 cm in 0.3 s. A rut and a trench fill alike at
    /// steps of up to 4 s and of up to 60 s (`tests/drift.rs`).
    pub first: f64,
    pub shortest: f64,
    pub longest: f64,
    /// With more to do than it may, it runs so many s late at most. Then the steps
    /// grow longer.
    pub late: f64,
    /// Most of what leaves a tile that pays for what it took and never got.
    pub repays: f64,
    /// Air that is so much colder in °C than when a tile went to rest may loosen its
    /// snow.
    pub cools: f64,
}
impl SweepParams {
    pub const CALIBRATED: Self = Self {
        sand: 0.25e-3,
        growth: 0.01,
        // 5 mm in an hour.
        matters: 0.005 / 3600.,
        open: 0.8,
        // 0.1 g for each metre in a day.
        nothing: 1e-9,
        first: 1.,
        shortest: 0.1,
        longest: 60.,
        late: 4.,
        repays: 0.5,
        cools: 0.5,
    };
}
impl Default for SweepParams {
    fn default() -> Self {
        Self::CALIBRATED
    }
}
const P: SweepParams = SweepParams::CALIBRATED;
pub(crate) const SAND: f64 = P.sand;

/// What lies on top of a cell.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Lies {
    /// Whatever lands stays.
    Water,
    /// Grains hop on over ice, rock, asphalt and wet ground.
    Hard,
    /// Grains that the wind can take: at most `stock` kg/m², which lie with a
    /// density of `heap` kg/m³.
    Loose {
        surface: Surface,
        stock: f64,
        heap: f64,
    },
}

/// One cell as the wind finds it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// How high it stands out of a ground that the wind leaves as it is, m.
    pub top: f64,
    pub lies: Lies,
    /// What stands over it and lets some wind through.
    pub stands: Stands,
}
impl Default for Spot {
    fn default() -> Self {
        Self {
            top: 0.,
            lies: Lies::Hard,
            stands: Stands::default(),
        }
    }
}

/// The ground that the wind works on.
pub trait Ground {
    /// How strongly the place pulls down, m/s², and at least a millimetre per second squared.
    fn gravity(&self) -> f64 {
        // One Earth g by definition when a custom ground does not override it.
        STANDARD_GRAVITY
    }
    /// The cells of a tile, a row along +X for each step along +Z.
    fn read(&mut self, tile: Key, spots: &mut [Spot; CELLS]);
    /// The following distinct tiles will be read in this order. Only their
    /// own ground can be prepared together. Incoming grains and shelter
    /// still have to come from the preceding tile after its turn.
    fn prepare(&mut self, _tiles: &[Key]) {}
    /// One cell of a tile that the wind has not changed.
    fn open(&mut self, tile: Key) -> Spot;
    /// What came to rest on each cell, or left it, in kg/m²: snow, then sand.
    fn change(&mut self, tile: Key, came: &[[f64; CELLS]; 2]);
    /// Nothing drifts on this tile any more.
    fn forget(&mut self, _tile: Key) {}
    /// The tile across a side. None at the wall of a box. There the ground at
    /// the wall goes on outside.
    fn beyond(&self, tile: Key, side: Side) -> Option<Key> {
        let mut next = tile;
        next[side.0] += if side.1 { 1 } else { -1 };
        Some(next)
    }
}

/// A steady wind with its gusts. Drift follows the gusts within seconds, and one
/// step has many of them.
#[derive(Clone, Debug, PartialEq)]
pub struct Weather {
    /// Where it blows to, of length one.
    pub way: [f64; 2],
    /// Speeds 10 m up that take turns, m/s.
    pub speeds: Vec<f64>,
    /// Density in kg/m³ and temperature of the air.
    pub air: f64,
    pub celsius: f64,
}
impl Weather {
    /// Such a share of the way from this wind to another one.
    pub(crate) fn nearer(&self, to: &Self, share: f64) -> Self {
        let mix = |a: f64, b: f64| a + share * (b - a);
        let way = [0, 1].map(|k| mix(self.way[k], to.way[k]));
        let long = way[0].hypot(way[1]);
        let speeds = self.speeds.iter().zip(&to.speeds);
        Self {
            way: way.map(|k| k / long),
            speeds: speeds.map(|(&a, &b)| mix(a, b)).collect(),
            air: mix(self.air, to.air),
            celsius: mix(self.celsius, to.celsius),
        }
    }
    /// A wind without gusts, towards so many radians from +Z to +X.
    pub fn steady(speed: f64, towards: f64, celsius: f64) -> Self {
        Self {
            way: towards.sin_cos().into(),
            speeds: vec![speed],
            air: 101_325. / (287.05 * (273.15 + celsius)),
            celsius,
        }
    }
}

/// The wind over a tile for both kinds of grain.
struct Gale {
    way: Way,
    drags: [Drags; 2],
    celsius: f64,
}
impl Gale {
    fn new(weather: &Weather, g: f64, lifts: &Lifts) -> Self {
        let snow = Snow::of(0., weather.celsius, false).surface_with(weather.air, g, lifts);
        let sand = Surface::sand(SAND, 0., weather.air, g);
        Self {
            way: Way::new(weather.way),
            drags: [snow, sand].map(|loose| Drags::new(loose, weather, g, lifts)),
            celsius: weather.celsius,
        }
    }
}

/// What the gusts do to loose grains of one kind.
struct Drags {
    grain: Grain,
    air: f64,
    lifts: Lifts,
    /// Squared friction speeds: the one that keeps grains flying, and those of the
    /// gusts over a surface at rest and under flying grains.
    keep: f64,
    still: Vec<f64>,
    flying: Vec<f64>,
    /// Mean friction speed under flying grains.
    pace: f64,
    /// kg/m/s for each m²/s² to spare, over the number of gusts.
    carry: f64,
    /// Speed of the strongest gust 10 m up.
    top: f64,
}
/// What the wind can do at one place, in the mean over its gusts.
struct Might {
    /// kg/m/s that it can carry.
    bears: f64,
    /// The same, counting only gusts that dig there, and how many of them do.
    digs: f64,
    share: f64,
    friction: f64,
}
impl Drags {
    fn new(loose: Surface, weather: &Weather, g: f64, lifts: &Lifts) -> Self {
        let on = Surface {
            start: loose.keep,
            ..loose
        };
        let firm = Surface {
            start: f64::INFINITY,
            ..loose
        };
        let square = |s: Surface| {
            weather
                .speeds
                .iter()
                .map(move |&v| s.friction(v, 10., g).powi(2))
        };
        let one = loose.load_with((loose.keep * loose.keep + 1.).sqrt(), weather.air, g, lifts);
        let count = weather.speeds.len() as f64;
        let flying: Vec<f64> = square(on).collect();
        Self {
            grain: loose.grain,
            air: weather.air,
            lifts: *lifts,
            keep: loose.keep * loose.keep,
            still: square(firm).collect(),
            pace: flying.iter().map(|v| v.sqrt()).sum::<f64>() / count,
            flying,
            carry: one / count,
            top: weather.speeds.iter().fold(0., |a, &b| a.max(b)),
        }
    }
    /// The friction speed from which on a surface gives such grains away, and how
    /// many it has.
    fn gives(&self, spot: &Spot) -> (f64, f64) {
        match spot.lies {
            Lies::Loose { surface, stock, .. }
                if matches!(surface.grain, Grain::Snow) == matches!(self.grain, Grain::Snow) =>
            {
                (surface.start, stock)
            }
            _ => (f64::INFINITY, 0.),
        }
    }
    /// `ratio` is the drag there over that on flat ground.
    fn might(&self, ratio: f64, start: f64) -> Might {
        let mut might = Might {
            bears: 0.,
            digs: 0.,
            share: 0.,
            friction: ratio.sqrt() * self.pace,
        };
        let one = 1. / self.still.len() as f64;
        for (still, flying) in self.still.iter().zip(&self.flying) {
            let load = self.carry * (ratio * flying - self.keep).max(0.);
            might.bears += load;
            if ratio * still >= start * start {
                might.digs += load;
                might.share += one;
            }
        }
        might
    }
    /// The load over ground like this, after a long way in such drag.
    fn full(&self, ratio: f64, spot: &Spot) -> f64 {
        let (start, stock) = self.gives(spot);
        let might = self.might(ratio, start);
        if stock > 0. && might.share > 0. {
            might.bears
        } else {
            0.
        }
    }
    /// Wind that digs there, m/s.
    fn needs(&self, ratio: f64, spot: &Spot) -> f64 {
        let (start, stock) = self.gives(spot);
        let still = self.still.iter().fold(0_f64, |a, &b| a.max(b));
        if stock > 0. && ratio > 0. {
            self.top * start / (ratio * still).sqrt()
        } else {
            f64::INFINITY
        }
    }
    /// Shares of what is too much that settle, and of what is missing that is
    /// picked up, on so many metres.
    fn settles(&self, way: f64, friction: f64) -> f64 {
        1. - (-way / self.grain.settle(friction, self.air).max(0.02)).exp()
    }
    fn picks(&self, way: f64) -> f64 {
        1. - (-way / self.grain.pick_with(self.air, &self.lifts)).exp()
    }
}

/// What has come to a side of a tile and waits for its turn. It is less than
/// nothing if the tile took a step before its neighbour did and used what will
/// come.
#[derive(Clone, Copy, Debug, Default)]
struct Hand {
    kg: [f64; SIDE],
    /// Seconds of drift that it holds. If the neighbour took a longer step, it
    /// arrives over the same time, and not at once.
    lasts: f64,
    /// kg/s that came last. None before anything came.
    rate: Option<[f64; SIDE]>,
}

#[derive(Clone, Debug)]
struct Tile {
    /// When its step ends. None while nothing moves.
    due: Option<Time>,
    /// It gives its neighbours what they get from this time on.
    born: Time,
    /// All of it is known at this time.
    last: Time,
    step: f64,
    rims: Option<Box<[[Rim; SIDE]; 4]>>,
    /// By kind and side.
    hands: [[Hand; 4]; 2],
    /// kg/s that went out through each side in the last step.
    out: [[Option<[f64; SIDE]>; 4]; 2],
    /// Wind in m/s that would move something. Zero while something moves.
    needs: f64,
    /// Temperature of the air in °C when that was found.
    found: f64,
    load: [f64; 2],
}

/// All that drifts in a place.
///
/// It keeps its own calendar and works off what is due in the span that it gets,
/// each tile at its own moment. So it does not matter how long that span is.
#[derive(Clone, Debug, Default)]
pub struct Drift {
    tiles: BTreeMap<Key, Tile>,
    calendar: BTreeSet<(Time, Key)>,
    /// What the last wind bore over flat ground, kg/m/s of snow and sand.
    bore: [f64; 2],
    /// Its shares across X and Z.
    shares: [f64; 2],
    /// kg of snow and of sand that blew in from open ground outside the tiles
    /// where something happens, and that blew out to it.
    pub came: [f64; 2],
    pub went: [f64; 2],
    /// Longest step in s, if other than a minute.
    pub longest: Option<f64>,
    /// Change of the ground in m/s below which it lets a place be, if other than
    /// 5 mm in an hour.
    pub matters: Option<f64>,
    /// Most tiles that it works on for each second of its time.
    pub most: Option<f64>,
    /// Tunable drift law parameters.
    pub lifts: Lifts,
}

impl Drift {
    /// Something other than the wind changed the ground there, or stands there
    /// now. The wind looks after it from `now` on.
    pub fn touch(&mut self, tile: Key, now: Time) {
        if let Some(t) = self.tiles.get_mut(&tile) {
            t.needs = 0.;
            t.step = t.step.min(P.first);
            let when = whole(now, t.step);
            self.plan(tile, Some(when));
            return;
        }
        let mut hands = [[Hand::default(); 4]; 2];
        for (axis, high) in SIDES {
            let mut next = tile;
            next[axis] += if high { 1 } else { -1 };
            if let Some(next) = self.tiles.get(&next) {
                let (here, there) = (number((axis, high)), number((axis, !high)));
                (0..2).for_each(|kind| hands[kind][here].rate = next.out[kind][there]);
            }
        }
        let fresh = Tile {
            due: None,
            born: now,
            last: now,
            step: P.first,
            rims: None,
            hands,
            out: Default::default(),
            needs: 0.,
            found: f64::NEG_INFINITY,
            load: [0.; 2],
        };
        self.tiles.insert(tile, fresh);
        self.plan(tile, Some(whole(now, P.first)));
    }
    fn plan(&mut self, tile: Key, due: Option<Time>) {
        let Some(t) = self.tiles.get_mut(&tile) else {
            return;
        };
        if let Some(old) = std::mem::replace(&mut t.due, due) {
            self.calendar.remove(&(old, tile));
        }
        self.calendar.extend(due.map(|due| (due, tile)));
    }
    /// Tiles where the wind changes something, or would in a stronger wind.
    pub fn tiles(&self) -> impl Iterator<Item = Key> {
        self.tiles.keys().copied()
    }
    /// Whether the wind looks after this tile.
    pub fn holds(&self, tile: Key) -> bool {
        self.tiles.contains_key(&tile)
    }
    /// Whether the wind has worked on this tile, so that its load says something.
    pub fn stepped(&self, tile: Key) -> bool {
        self.tiles.get(&tile).is_some_and(|t| t.rims.is_some())
    }
    /// Mean load over a tile in its last step, kg/m/s of snow and of sand.
    pub fn load(&self, tile: Key) -> [f64; 2] {
        self.tiles.get(&tile).map_or([0.; 2], |t| t.load)
    }
    /// kg of snow and of sand on the way between two tiles. Less than nothing
    /// where one is ahead of the other.
    pub fn held(&self) -> [f64; 2] {
        let sum = |hands: &[Hand; 4]| hands.iter().flat_map(|h| h.kg).sum::<f64>();
        [0, 1].map(|kind| self.tiles.values().map(|t| sum(&t.hands[kind])).sum())
    }
    /// When the next tile is due, if one is.
    pub fn next(&self) -> Option<Time> {
        self.calendar.first().map(|&(due, _)| due)
    }
    /// The wind has changed. Tiles that waited for a stronger or a colder one go on.
    /// What came last counts until something else comes, as much more or less as the
    /// wind bears across that side now, unless it came from another side.
    pub fn rises(&mut self, weather: &Weather, g: f64, now: Time) {
        self.rises_with(weather, g, now, false);
    }
    /// Wake every sleeping tile because a drift law parameter or gravity changed.
    pub(crate) fn wake_all(&mut self, weather: Option<&Weather>, g: f64, now: Time) {
        if let Some(weather) = weather {
            self.rises_with(weather, g, now, true);
        } else {
            let wake: Vec<Key> = self
                .tiles
                .iter()
                .filter(|(_, t)| t.needs > 0.)
                .map(|(&key, _)| key)
                .collect();
            for key in wake {
                if let Some(t) = self.tiles.get_mut(&key) {
                    (t.needs, t.last, t.step) = (0., now, P.first);
                }
                self.plan(key, Some(whole(now, P.first)));
            }
        }
    }
    fn rises_with(&mut self, weather: &Weather, g: f64, now: Time, all: bool) {
        let Gale { way, drags, .. } = Gale::new(weather, g, &self.lifts);
        let bears = drags.map(|d| d.might(1., 0.).bears);
        let much = [0, 1].map(|kind| bears[kind] / self.bore[kind]);
        self.bore = bears;
        let turns = [0, 1].map(|axis| way.share[axis] / self.shares[axis]);
        self.shares = way.share;
        let top = weather.speeds.iter().fold(0_f64, |a, &b| a.max(b));
        for t in self.tiles.values_mut() {
            for side in SIDES {
                let upwind = side.1 == way.back[side.0];
                for (kind, much) in much.iter().enumerate() {
                    let much = much * turns[side.0];
                    let n = number(side);
                    let (gone, kept) = (&mut t.out[kind][n], &mut t.hands[kind][n].rate);
                    let (gone, kept) = if upwind { (gone, kept) } else { (kept, gone) };
                    *gone = None;
                    // After a calm nothing is known.
                    *kept = kept
                        .filter(|_| much.is_finite())
                        .map(|rate| rate.map(|v| v * much));
                }
            }
        }
        // Snow sticks less in the cold, so a weaker wind may do.
        let colder = |t: &Tile| t.needs.is_finite() && weather.celsius < t.found - P.cools;
        let wakes = |t: &Tile| t.needs > 0. && (all || t.needs <= top || colder(t));
        let soon = whole(now, P.first);
        let resched: Vec<(Key, bool)> = self
            .tiles
            .iter()
            .filter_map(|(&key, t)| {
                if wakes(t) {
                    Some((key, true))
                } else if all && t.needs == 0. && t.due.is_some_and(|due| due > soon) {
                    Some((key, false))
                } else {
                    None
                }
            })
            .collect();
        for (key, asleep) in resched {
            if let Some(t) = self.tiles.get_mut(&key) {
                if asleep {
                    (t.needs, t.last, t.step) = (0., now, P.first);
                } else {
                    t.step = t.step.min(P.first);
                }
            }
            self.plan(key, Some(soon));
        }
    }
    /// Move all that is due in a span of time.
    pub fn turn(&mut self, ground: &mut impl Ground, weather: &Weather, over: Span) {
        if self.next().is_none_or(|due| due > over.to) {
            return;
        }
        let gale = Gale::new(weather, ground.gravity(), &self.lifts);
        // As many in a second whatever the spans.
        let mut left = self.most.map_or(usize::MAX, |most| {
            let until = |t: Time| (most * t.seconds()).floor();
            (until(over.to) - until(over.from)) as usize
        });
        let late = over.from.after(-P.late);
        while let Some(due) = self.next().filter(|&due| due <= over.to && left > 0) {
            let now = due.max(late);
            let keys = self.calendar.iter().take_while(|e| e.0 <= now).take(left);
            let mut keys: Vec<Key> = keys.map(|e| e.1).collect();
            left -= keys.len();
            // The wind meets them in this order.
            let first = keys[0];
            let far = |key: Key| -> f64 {
                let along = |i: usize| (key[i] - first[i]) as f64 * weather.way[i];
                along(0) + along(1)
            };
            keys.sort_by(|&a, &b| far(a).total_cmp(&far(b)).then(a.cmp(&b)));
            // Bound scratch space on time jumps and unlimited sweeps.
            for batch in keys.chunks(32) {
                ground.prepare(batch);
                for &key in batch {
                    self.plan(key, None);
                    self.step(ground, &gale, key, now);
                }
            }
        }
    }

    fn step(&mut self, ground: &mut impl Ground, gale: &Gale, key: Key, now: Time) {
        let mut spots = [Spot::default(); CELLS];
        ground.read(key, &mut spots);
        let around = SIDES.map(|side| ground.beyond(key, side));
        let beyond = SIDES.map(|(axis, high)| {
            let Some(next) = around[number((axis, high))] else {
                return Beyond::Alike;
            };
            let Some(next) = self.tiles.get(&next) else {
                return Beyond::Open;
            };
            let rims = next.rims.as_ref();
            rims.map_or(Beyond::Alike, |r| Beyond::Tile(&r[number((axis, !high))]))
        });
        let (drag, rims) = shape::over(
            &spots.map(|s| s.top),
            &spots.map(|s| s.stands),
            &gale.way,
            &beyond,
        );

        let from = self.tiles[&key].last;
        let dt = Time(now.0 - from.0).seconds();
        let mut came = [[0.; CELLS]; 2];
        let mut rates = [0.; CELLS];
        let mut loads = [0.; 2];
        let mut needs = f64::INFINITY;
        let mut wakes = [None; 2];
        // kg through all faces of a cell for each kg/m/s.
        let per = dt * CELL * CELL / gale.way.stride;
        // Before a neighbour was there, open ground lay there.
        let opens = SIDES.map(|side| {
            let next = around[number(side)].and_then(|k| self.tiles.get(&k));
            next.map_or(dt, |t| Time(t.born.0 - from.0).seconds().clamp(0., dt))
        });
        // What lies there, where something comes from it.
        let outside = SIDES.map(|side| {
            let n = number(side);
            let upwind = side.1 == gale.way.back[side.0];
            let far =
                around[n].filter(|k| upwind && (opens[n] > 0. || !self.tiles.contains_key(k)));
            far.map(|k| ground.open(k))
        });
        for (kind, drags) in gale.drags.iter().enumerate() {
            let mut into = [0.; CELLS];
            let mut owed = [[0.; SIDE]; 4];
            for side in SIDES {
                let n = number(side);
                let upwind = side.1 == gale.way.back[side.0];
                let next = around[n].and_then(|k| self.tiles.get(&k));
                let open = opens[n];
                let lends = upwind && next.is_some_and(|t| t.needs == 0.);
                // The time for which a neighbour that lends has not given yet.
                let behind = next.filter(|_| lends).map_or(now, |t| t.last);
                let ahead = Time(now.0 - behind.0).seconds();
                let has = next.is_some();
                // What comes from open ground, and what a neighbour lends that has
                // not said yet: as much as the wind at this edge would carry.
                let [mut plain, mut lent] = [[0.; SIDE]; 2];
                if upwind {
                    let much = CELL * CELL / gale.way.stride * gale.way.share[side.0];
                    for k in 0..SIDE {
                        let cell = along(side, k);
                        // At a wall the ground goes on as it is.
                        let wall = around[n].is_none().then_some(spots[cell]);
                        if let Some(spot) = outside[n].or(wall) {
                            needs = needs.min(drags.needs(1., &spot));
                            plain[k] = much * drags.full(1., &spot);
                        }
                        lent[k] = much * drags.full(drag[cell], &spots[cell]);
                    }
                }
                let hand = &mut self.tiles.get_mut(&key).expect("it is due").hands[kind][n];
                if !has && (hand.lasts < 0. || hand.kg.iter().any(|&kg| kg < 0.)) {
                    self.went[kind] += hand.kg.iter().sum::<f64>();
                    *hand = Hand::default();
                }
                let rest = if has { dt - open } else { dt };
                let lent = lends.then_some(&lent);
                let (kg, fed) = hand.take(rest, lent);
                owed[n] = hand.owes(lent, ahead);
                (0..SIDE).for_each(|k| into[along(side, k)] += kg[k]);
                let open = if has { open } else { dt - fed };
                for (k, plain) in plain.iter().enumerate() {
                    self.came[kind] += open * plain;
                    into[along(side, k)] += open * plain;
                }
            }
            let mut out = [[0.; SIDE]; 2];
            // Most ground has only one of the two.
            let some =
                into.iter().any(|&kg| kg > 0.) || spots.iter().any(|s| drags.gives(s).1 > 0.);
            let cells = if some { CELLS } else { 0 };
            for place in (0..cells).map(|i| [i % SIDE, i / SIDE]) {
                let cell = gale.way.cell(place);
                let spot = &spots[cell];
                let ratio = if spot.lies == Lies::Water {
                    0.
                } else {
                    drag[cell]
                };
                needs = needs.min(drags.needs(ratio, spot));
                let (start, stock) = drags.gives(spot);
                let heap = if let Lies::Loose { heap, .. } = spot.lies {
                    heap
                } else {
                    300.
                };
                let might = drags.might(ratio, start);
                let load = into[cell] / per;
                let most = 3. * P.growth * heap * CELL * CELL / per;
                let gain = if load > might.bears {
                    let share = drags.settles(gale.way.stride, might.friction);
                    -((load - might.bears) * share).min(most)
                } else {
                    let want = (might.digs - might.share * load) * drags.picks(gale.way.stride);
                    want.max(0.)
                        .min(might.bears - load)
                        .min(stock * CELL * CELL / per)
                        .min(most)
                };
                came[kind][cell] = -gain * per / (CELL * CELL);
                rates[cell] += came[kind][cell].abs() / heap / dt;
                loads[kind] += load / CELLS as f64;
                for axis in 0..2 {
                    let kg = (into[cell] + gain * per) * gale.way.share[axis];
                    if place[axis] + 1 < SIDE {
                        let mut next = place;
                        next[axis] += 1;
                        into[gale.way.cell(next)] += kg;
                    } else {
                        let k = if axis == 0 { cell / SIDE } else { cell % SIDE };
                        out[axis][k] += kg;
                    }
                }
            }
            // What it took and will never get goes out of what it hands on.
            let debt = owed.iter().flatten().sum::<f64>();
            let flows = out.iter().flatten().sum::<f64>();
            let paid = debt.min(P.repays * flows);
            if debt > 0. {
                let tile = self.tiles.get_mut(&key).expect("it is due");
                for (hand, owed) in tile.hands[kind].iter_mut().zip(&owed) {
                    let paid = owed.map(|kg| kg * paid / debt);
                    hand.kg
                        .iter_mut()
                        .zip(paid)
                        .for_each(|(kg, paid)| *kg += paid);
                }
            }
            let kept = if flows > 0. { 1. - paid / flows } else { 1. };
            for (axis, out) in out.into_iter().enumerate() {
                let high = !gale.way.back[axis];
                let rate = Some(out.map(|kg| kg / dt));
                let out = out.map(|kg| kg * kept);
                let tile = self.tiles.get_mut(&key).expect("it is due");
                tile.out[kind][number((axis, high))] = rate;
                let next = around[number((axis, high))].and_then(|k| self.tiles.get_mut(&k));
                let Some(next) = next else {
                    self.went[kind] += out.iter().sum::<f64>();
                    continue;
                };
                let hand = &mut next.hands[kind][number((axis, !high))];
                (0..SIDE).for_each(|k| hand.kg[k] += out[k]);
                // One that sleeps does not count the time.
                hand.lasts = if next.needs > 0. { dt } else { hand.lasts + dt };
                hand.rate = rate;
                if next.needs > 0. && out.iter().any(|&kg| kg > 0.) {
                    next.needs = 0.;
                    next.last = now;
                    wakes[axis] = around[number((axis, high))];
                }
            }
        }
        ground.change(key, &came);
        for next in wakes.into_iter().flatten() {
            self.plan(next, Some(whole(now, P.first)));
        }

        let peak = rates.iter().fold(0_f64, |a, &b| a.max(b));
        let tile = self.tiles.get_mut(&key).expect("it is due");
        tile.last = now;
        tile.load = loads;
        match &mut tile.rims {
            Some(old) => **old = rims,
            none => *none = Some(Box::new(rims)),
        }
        let longest = self.longest.unwrap_or(P.longest);
        let matters = self.matters.unwrap_or(P.matters);
        let steps = tile.step >= longest;
        tile.step =
            (tile.step * (P.growth / (peak * dt)).clamp(0.25, 2.)).clamp(P.shortest, longest);
        // Its neighbours take what is not there for open ground, so a tile stays
        // while it keeps the wind off them.
        let shelters =
            drag.iter().any(|&share| share < P.open) || spots.iter().any(|s| s.stands.high > 0.);
        if loads.iter().all(|&load| load < P.nothing) {
            (tile.needs, tile.found, tile.load) = (needs, gale.celsius, [0.; 2]);
        } else if steps && peak < matters / 5. && !shelters {
            for (went, hands) in self.went.iter_mut().zip(&tile.hands) {
                *went += hands.iter().flat_map(|h| h.kg).sum::<f64>();
            }
            self.tiles.remove(&key);
            ground.forget(key);
        } else {
            let due = whole(now, tile.step);
            self.plan(key, Some(due));
        }
        for side in SIDES {
            let busy = (0..SIDE).any(|k| rates[along(side, k)] > matters);
            let next = around[number(side)].filter(|k| busy && !self.tiles.contains_key(k));
            if let Some(next) = next {
                self.touch(next, now);
            }
        }
    }
}

impl Hand {
    /// What of it arrives in the next `dt` seconds, and for how many of them it
    /// lasts. With `lent` it goes on for all of them as it came last, or like
    /// that if nothing came yet.
    fn take(&mut self, dt: f64, lent: Option<&[f64; SIDE]>) -> ([f64; SIDE], f64) {
        let share = if self.lasts > dt { dt / self.lasts } else { 1. };
        let fed = if lent.is_some() {
            dt
        } else {
            self.lasts.clamp(0., dt)
        };
        let more = if lent.is_some() {
            (dt - self.lasts).max(0.)
        } else {
            0.
        };
        let rate = self.rate.as_ref().or(lent).copied().unwrap_or_default();
        self.lasts -= fed;
        let mut taken = [0.; SIDE];
        for k in 0..SIDE {
            taken[k] = (self.kg[k] * share + more * rate[k]).max(0.);
            self.kg[k] -= taken[k];
        }
        (taken, fed)
    }
    /// What the tile took on credit beyond what is still to come. The neighbour is
    /// `ahead` s behind, and nothing more comes from one that does not lend, as when
    /// the wind has turned.
    fn owes(&mut self, lent: Option<&[f64; SIDE]>, ahead: f64) -> [f64; SIDE] {
        self.lasts = self.lasts.max(-ahead);
        let still = (-self.lasts).max(0.);
        let rate = lent.map(|lent| self.rate.as_ref().unwrap_or(lent));
        let comes = |k: usize| rate.map_or(0., |rate| still * rate[k]);
        std::array::from_fn(|k| (-self.kg[k] - comes(k)).max(0.))
    }
}

/// Its moments are whole numbers of these units of [`Time`], 1/3840 s.
const GRAIN: i64 = Time::SECOND / 3840;

/// The next round moment, about so many seconds away. Neighbours with the same
/// step meet there.
fn whole(now: Time, step: f64) -> Time {
    let grains = (step * 1.07 * 3840.).round().max(1.) as i64;
    let unit = GRAIN << grains.ilog2();
    Time(((now.0 + unit / 2).div_euclid(unit) + 1) * unit)
}
