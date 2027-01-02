//! Drift in a [`Domain`]. The wind of its air blows over the ground wherever
//! something changed it.
use crate::drift::law::{Lifts, Snow, Surface, water_percent};
use crate::drift::seen::{Come, Known, Picture};
use crate::drift::shape::Side;
use crate::drift::sweep::SAND;
use crate::drift::things::{Thing, Things};
use crate::drift::{Block, CELL, CELLS, Drift, Ground, Key, Lies, SIDE, Spot, Weather};
use crate::{Cover, Covering, Domain, Land, Particle, WindTile};
use oxel_systems::{
    Air, Body, Field, Io, Keep, Location, Look, Next, Port, Quat, STANDARD_GRAVITY, Slot, Span,
    Step, Tape, Time, Writing,
    params::{Params, Tuned, Walk},
    pieces::Solids,
};
use std::collections::{BTreeMap, BTreeSet};

/// Tiles that it works on for each second of the world. One takes some 0.2 ms.
const MOST: f64 = 360.;
/// Places over which it takes the mean of the wind, m from one end to the other.
/// The longest gusts have 1.8 km.
const WIDE: f64 = 4000.;
/// Seconds over which it takes the mean of what it sees of the wind.
const LATELY: f64 = 30.;
/// Density of the engine's sand in a heap, kg/m³.
const HEAP: f64 = 1590.;
/// In an open world it looks after what changed this near to a body, m. What changed
/// further away waits until one comes there, so that a forest in the wind does not
/// take the time that the tiles around a truck need.
const NEAR: f64 = 64.;
/// How often it looks whether the wind or the ground has changed: about once a
/// second, at the same moments whatever the ticks are.
const LOOK: i64 = Time::SECOND * 16 / 15;
fn looks(from: Time) -> Time {
    Time(from.0 + (-from.0).rem_euclid(LOOK))
}
/// Friction speed on Earth below which neither snow nor sand moves, m/s.
/// Scaled by `(g / STANDARD_GRAVITY).sqrt()` for other gravities.
const CALM: f64 = 0.15;

/// Snow and sand that the wind carries through one [`Domain`]. Clones speak of
/// the same.
#[derive(Clone)]
pub struct Drifts {
    pub(crate) state: Port<State>,
}

pub(crate) struct State {
    pub drift: Drift,
    storm: Option<(Location, f64, f64, f64)>,
    pub lifts: Tuned<Lifts>,
    pub picture: Tuned<Picture>,
    lifts_seen: u64,
    pub weather: Option<Weather>,
    /// What it saw of the wind lately, and when.
    seems: Option<(Time, Weather)>,
    pub come: Come,
    pub known: Known,
    /// Room for the next picture.
    pub picture_buf: Vec<Particle>,
    /// Where the camera last looked, when `show` runs. Keeps drift centred on the
    /// player rather than on distant falling trees.
    pub eye: Option<Location>,
    /// Tick up to which it knows what changed. 0 if it knows nothing.
    seen: u64,
    /// Tiles that changed too far from all bodies.
    waits: BTreeSet<Key>,
    /// The last tick in which the wind changed a tile since it last looked, and
    /// heights of the ground there before anything happened to it.
    own: BTreeMap<Key, u64>,
    bare: BTreeMap<Key, [f64; CELLS]>,
    batch: Vec<WindTile>,
    laid: [f64; 2],
    pub(crate) things: Things,
    /// Share of the land that was wet with rain when it last looked.
    pub wet: f64,
    /// Gravity last seen from `ports.gravity`, m/s².
    pub g: f64,
}
impl Default for State {
    fn default() -> Self {
        let mut drift = Drift::default();
        drift.most = Some(MOST);
        Self {
            drift,
            storm: None,
            lifts: Tuned::default(),
            picture: Tuned::default(),
            lifts_seen: 0,
            weather: None,
            seems: None,
            come: Come::default(),
            known: Known::default(),
            picture_buf: vec![],
            eye: None,
            seen: 0,
            waits: BTreeSet::new(),
            own: BTreeMap::new(),
            bare: BTreeMap::new(),
            batch: Vec::new(),
            laid: [0.; 2],
            things: Things::default(),
            wet: 0.,
            // One Earth g until the first tick reads `ports.gravity`.
            g: STANDARD_GRAVITY,
        }
    }
}
impl Params for State {
    fn params(&mut self, to: &mut Walk<'_>) {
        to.group("ground", |to| self.lifts.params(to));
        to.group("picture", |to| self.picture.params(to));
    }
}
/// A save loses which tiles were due. They are found again.
impl Keep for State {
    fn keep(&mut self, tape: &mut Tape) {
        self.lifts.keep(tape);
        self.picture.keep(tape);
        self.laid.keep(tape);
        self.things.keep(tape);
        if tape.plays() {
            let (lifts, picture, laid, things) = (
                std::mem::take(&mut self.lifts),
                std::mem::take(&mut self.picture),
                self.laid,
                std::mem::take(&mut self.things),
            );
            let mut drift = Drift::default();
            drift.most = Some(MOST);
            drift.lifts = *lifts;
            *self = Self {
                drift,
                lifts,
                picture,
                laid,
                things,
                ..Self::default()
            };
        }
    }
}

impl Drifts {
    /// Let a world have drift. Do it once.
    ///
    /// Only ground that something changed takes part: what nobody touched lies
    /// as the wind has left it long ago. In a closed box all of it takes part.
    ///
    /// Whatever has something solid in [`Ports::pieces`](oxel_systems::Ports::pieces)
    /// stands in the wind while it does not move. For other things see
    /// [`stand`](Self::stand).
    ///
    /// # Panics
    /// If it has it already.
    pub fn join(world: &mut Domain) -> Self {
        let (ports, ground) = (world.ports(), world.ground());
        let graph = world.graph_mut();
        let state = graph.port("drift", "", State::default());
        let own = state.clone();
        graph.add("drift", Step::new(0), |w| {
            w.rank(Domain::MEET);
            let (state, air, gravity) =
                (w.writes(&own), w.reads(&ports.air), w.reads(&ports.gravity));
            let (bodies, solids) = (w.reads(&ports.bodies), w.reads(&ports.pieces));
            let land = w.writes(&ground);
            move |io: &Io, over: Span| {
                let state = &mut *io.write(&state);
                let mut land = io.write(&land);
                let g = io.read(&gravity).down(Location::default(), over.from);
                let mut changed = state.lifts.news(&mut state.lifts_seen);
                if changed {
                    state.drift.lifts = *state.lifts;
                }
                if (g - state.g).abs() > 1e-9 {
                    state.g = g;
                    changed = true;
                }
                if changed {
                    state
                        .drift
                        .wake_all(state.weather.as_ref(), state.g, over.from);
                    state.known = Known::default();
                    state.seen = 0;
                }
                let look = if state.weather.is_none() || changed {
                    over.from
                } else {
                    looks(over.from)
                };
                if look < over.to {
                    state.blow(&mut land, Span { to: look, ..over });
                    state.look(
                        &io.read(&air),
                        &io.read(&bodies),
                        &io.read(&solids),
                        &land,
                        look,
                    );
                    state.blow(&mut land, Span { from: look, ..over });
                } else {
                    state.blow(&mut land, over);
                }
                let look = looks(Time(over.to.0.max(look.0 + 1)));
                match state.drift.next().filter(|_| state.windy()) {
                    Some(due) if due <= over.to => Next::Again,
                    Some(due) => Next::At(due.min(look)),
                    None => Next::At(look),
                }
            }
        });
        Self { state }
    }
    /// Something stands there from now on: a wall, a rock, a tree with its trunk and
    /// its crown.
    ///
    /// ```
    /// # use oxel_ground::{Column, Domain, Location};
    /// # use oxel_ground::drift::{Block, Drifts};
    /// # let mut world = Domain::new_empty(|_: [f64; 2]| Column { snow_depth: 0.3, ..Column::default() });
    /// let drifts = Drifts::join(&mut world);
    /// let wall = [Block::new([0.1, 0.6, 2.])];
    /// let wall = drifts.stand(&mut world, wall, Location::new(5., 0.6, 0.), [0., 0., 0., 1.]);
    /// assert!(drifts.remove(&mut world, wall));
    /// ```
    pub fn stand(
        &self,
        world: &mut Domain,
        blocks: impl Into<Vec<Block>>,
        at: crate::Location,
        turn: Quat,
    ) -> Slot {
        let thing = Thing {
            blocks: blocks.into(),
            body: None,
            at,
            turn,
            stands: true,
        };
        world.graph_mut().edit(&self.state).things.add(thing)
    }
    /// It no longer stands there. False if it had gone already.
    pub fn remove(&self, world: &mut Domain, thing: Slot) -> bool {
        world.graph_mut().edit(&self.state).things.remove(thing)
    }
    /// Mean load over the tiles where something drifts, kg/m/s of snow and sand.
    pub fn loads(&self, world: &Domain) -> Vec<(Key, [f64; 2])> {
        let state = world.graph().look(&self.state);
        if !state.windy() {
            return Vec::new();
        }
        let loads = state
            .drift
            .tiles()
            .map(|tile| (tile, state.drift.load(tile)));
        loads.filter(|(_, load)| *load != [0.; 2]).collect()
    }
    /// kg of snow and of sand that the wind has brought to the ground so far, less
    /// what it took. Open land around the changed tiles gave them.
    pub fn laid(&self, world: &Domain) -> [f64; 2] {
        world.graph().look(&self.state).laid
    }
    /// Updraft over the local sand bed, where the weather was last
    /// sampled. Centre, radius (m), push (N) and dry tracer flux (kg/s).
    pub fn storm(&self, world: &Domain) -> Option<(Location, f64, f64, f64)> {
        world.graph().look(&self.state).storm
    }
    /// Show the drift parameters in a menu or apply a saved configuration.
    pub fn params(&self, world: &mut Domain, to: &mut Walk<'_>) {
        world.graph_mut().params(&self.state, to);
    }
}

fn storm(
    weather: &Weather,
    g: f64,
    lifts: &Lifts,
    mut at: Location,
    cover: impl FnOnce() -> Cover,
) -> Option<(Location, f64, f64, f64)> {
    use crate::drift::law::{aloft_with, haze_of_sand_with};
    let speed = weather.speeds.iter().sum::<f64>() / weather.speeds.len().max(1) as f64;
    if speed <= lifts.dust || g <= 0. || weather.air <= 0. {
        return None;
    }
    let ground = cover();
    let Covering::Sand { dry, moisture } = ground.what else {
        return None;
    };
    let sand = Surface::sand(SAND, water_percent(moisture, HEAP), weather.air, g);
    let up = sand.friction(speed, 10., g);
    if dry <= 0. || up < sand.start {
        return None;
    }
    // A local column one wind-reference height in radius. Convert the
    // measured extinction to a tracer density for 40 µm grains. It describes
    // sand already in transit and never removes it from the bed a second time.
    let radius = 10.;
    let area = std::f64::consts::PI * radius * radius;
    let extinction =
        haze_of_sand_with(speed, lifts) * aloft_with(sand.grain, up, [1.5, radius], lifts);
    let kg = area * up * extinction * 40e-6 * 2650. / 3.;
    at.local[1] = ground.top + radius;
    Some((
        at,
        radius,
        area * weather.air * up * up,
        kg.min(dry * area / Time(LOOK).seconds()),
    ))
}

/// Whether anything can move at all.
fn windy(weather: &Weather, g: f64) -> bool {
    let top = weather.speeds.iter().fold(0_f64, |a, &b| a.max(b));
    // Earth dry-drift sleep floor scales with sqrt(g).
    let calm = CALM * (g / STANDARD_GRAVITY).sqrt();
    0.4 * top / (10_f64 / 1e-4).ln() > calm
}

impl State {
    /// See what the wind does now and what else has changed the ground.
    fn look(
        &mut self,
        air: &Field<Air>,
        bodies: &Look<Body>,
        solids: &Solids,
        land: &Land,
        now: Time,
    ) {
        self.things.follow(bodies, solids);
        let around = self.things.places(bodies, solids);
        let focus = self
            .eye
            .or_else(|| around.first().copied())
            .unwrap_or(Location::ZERO);
        // When `show` names the player's eye, stay around it so distant falling trees
        // do not wake offscreen tiles and starve the ground around the player.
        let nearby: &[Location] = if self.eye.is_some() { &[] } else { &around };
        // The gusts are chance, and only the mean over some looks says whether the
        // wind has changed.
        let weather = match (self.seems.take(), mean(air, focus, now)) {
            (Some((last, old)), new) if alike(&old, &new, 0.3) => {
                old.nearer(&new, 1. - (-Time(now.0 - last.0).seconds() / LATELY).exp())
            }
            (_, new) => new,
        };
        self.seems = Some((now, weather.clone()));
        // Sample the footprint, not just the strip of road under a
        // vehicle. A calm weather update makes no ground queries.
        let at = around.first().copied().unwrap_or(Location::ZERO);
        self.storm = None;
        if weather.speeds.iter().any(|&speed| speed > self.lifts.dust) {
            let probes = [[0., 0.], [8., 0.], [-8., 0.], [0., 8.], [0., -8.]];
            for [x, z] in probes {
                let place = at.translated([x, 0., z]);
                if let Some((from, radius, force, dust)) =
                    storm(&weather, self.g, &self.lifts, place, || {
                        land.cover(place.cell)
                    })
                {
                    let total = self.storm.get_or_insert((from, radius, 0., 0.));
                    total.2 += force / probes.len() as f64;
                    total.3 += dust / probes.len() as f64;
                }
            }
        }
        let known = self.weather.take().filter(|w| windy(w, self.g));
        if !windy(&weather, self.g) {
            // It has to find out anew what changed until the wind is back.
            (self.weather, self.seen) = (Some(weather), 0);
            return;
        }
        let same = known.filter(|old| alike(old, &weather, 0.05));
        if same.is_none() {
            self.drift.rises(&weather, self.g, now);
        }
        self.weather = Some(same.unwrap_or(weather));
        // Rain sticks sand together, and it dries again. Nothing else says so.
        if (land.rained() - self.wet).abs() > 0.1 {
            (self.wet, self.seen) = (land.rained(), 0);
        }
        let changed = tiles(land, self.seen)
            .into_iter()
            .filter(|tile| self.seen == 0 || self.own.get(tile) != Some(&land.stamped(*tile)));
        self.waits.extend(changed);
        let news = self.things.news();
        let stood = self.things.tiles().filter(|_| self.seen == 0);
        self.waits.extend(stood.chain(news));
        let near = |tile: &Key| land.walls().is_some() || near(*tile, focus, nearby);
        for tile in self.waits.extract_if(.., near) {
            self.drift.touch(tile, now);
        }
        self.seen = land.serial();
        // The ground no longer speaks of ticks before this one.
        self.own.clear();
    }
    fn windy(&self) -> bool {
        self.weather.as_ref().is_some_and(|w| windy(w, self.g))
    }
    fn blow(&mut self, land: &mut Writing<Land>, over: Span) {
        let Some(weather) = self.weather.as_ref().filter(|w| windy(w, self.g)) else {
            return;
        };
        let mut place = Place {
            batch: &mut self.batch,
            next: 0,
            walls: land
                .walls()
                .map(|[low, high]| [low.map(|c| c >> 4), high.map(|c| (c - 1) >> 4)]),
            land,
            own: &mut self.own,
            bare: &mut self.bare,
            laid: &mut self.laid,
            things: &self.things,
            lifts: *self.lifts,
            air: weather.air,
            celsius: weather.celsius,
            g: self.g,
        };
        self.drift.turn(&mut place, weather, over);
    }
}

/// All tiles of a box at first, and otherwise those that changed.
fn tiles(land: &Land, since: u64) -> Vec<Key> {
    let Some([low, high]) = land.walls().filter(|_| since == 0) else {
        return land.changed(since);
    };
    let [first, last] = [low.map(|c| c >> 4), high.map(|c| (c - 1) >> 4)];
    let row = |z| (first[0]..=last[0]).map(move |x| [x, z]);
    (first[1]..=last[1]).flat_map(row).collect()
}

/// Whether a tile lies near a body, or near the origin where there is none.
fn near(tile: Key, focus: Location, around: &[Location]) -> bool {
    let within = |at: &Location| {
        let far = |k: usize| {
            let middle = tile[k] * SIDE as i128 + SIDE as i128 / 2;
            (middle - at.cell[k]) as f64 * CELL
        };
        at.chart == focus.chart && far(0).hypot(far(1)) <= NEAR
    };
    within(&focus) || around.iter().any(within)
}

/// The wind over some km around a place, in eight parts from the weakest
/// gusts to the strongest. One tile sees all of them within minutes. If each
/// went by the gust that is over it, they would hand each other loads that do
/// not fit, and the borders between them would show.
fn mean(air: &Field<Air>, focus: Location, now: Time) -> Weather {
    const PLACES: usize = 32;
    const PARTS: usize = 8;
    let place = |k: usize| {
        // Spread evenly, whatever their number (Roberts 2018).
        let [x, z] = [0.754_877_666, 0.569_840_291].map(|s| (s * k as f64).fract() - 0.5);
        focus.translated([WIDE * x, 0., WIDE * z])
    };
    let all: Vec<Air> = (0..PLACES).map(|k| air.at(place(k), 10., now)).collect();
    let sum = |f: fn(&Air) -> f64| all.iter().map(f).sum::<f64>() / PLACES as f64;
    let [x, z] = [sum(|a| a.wind[0]), sum(|a| a.wind[2])];
    let much = x.hypot(z);
    let mut speeds: Vec<f64> = all.iter().map(|a| a.wind[0].hypot(a.wind[2])).collect();
    speeds.sort_by(f64::total_cmp);
    let part = |s: &[f64]| s.iter().sum::<f64>() / s.len() as f64;
    Weather {
        way: if much > 0. {
            [x / much, z / much]
        } else {
            [1., 0.]
        },
        speeds: speeds.chunks(PLACES / PARTS).map(part).collect(),
        air: sum(Air::density),
        celsius: sum(|a| a.temperature) - 273.15,
    }
}
/// Whether two winds differ by no more than such a share of their speed.
fn alike(a: &Weather, b: &Weather, share: f64) -> bool {
    let near = |a: f64, b: f64| (a - b).abs() <= share * a.max(b);
    let turned = a.way[0] * b.way[0] + a.way[1] * b.way[1];
    turned > 1. - 2. * share * share
        && (a.celsius - b.celsius).abs() < 1.
        && a.speeds.iter().zip(&b.speeds).all(|(&a, &b)| near(a, b))
}

/// The ground of a world as the wind finds it.
struct Place<'a, 'b> {
    land: &'a mut Writing<'b, Land>,
    batch: &'a mut Vec<WindTile>,
    next: usize,
    own: &'a mut BTreeMap<Key, u64>,
    bare: &'a mut BTreeMap<Key, [f64; CELLS]>,
    laid: &'a mut [f64; 2],
    things: &'a Things,
    lifts: Lifts,
    walls: Option<[Key; 2]>,
    air: f64,
    celsius: f64,
    g: f64,
}
/// What the wind finds where this lies, in air of so many kg/m³.
pub(crate) fn lies(cover: &Cover, air: f64, g: f64, lifts: &Lifts) -> Lies {
    match cover.what {
        Covering::Firm => Lies::Hard,
        Covering::Water => Lies::Water,
        Covering::Snow {
            ice,
            density,
            celsius,
            wet,
        } => Lies::Loose {
            surface: Snow::of(density, celsius, wet).surface_with(air, g, lifts),
            stock: ice,
            heap: density,
        },
        Covering::Sand { dry, moisture } => Lies::Loose {
            surface: Surface::sand(SAND, water_percent(moisture, HEAP), air, g),
            stock: dry,
            heap: HEAP,
        },
    }
}
impl Ground for Place<'_, '_> {
    fn gravity(&self) -> f64 {
        self.g
    }
    fn prepare(&mut self, tiles: &[Key]) {
        self.next = 0;
        self.batch.clear();
        self.batch.extend(
            tiles.iter().map(|&key| {
                WindTile::new(key, self.walls.is_none() && !self.bare.contains_key(&key))
            }),
        );
        self.land.wind_tiles(self.batch);
    }
    fn read(&mut self, tile: Key, spots: &mut [Spot; CELLS]) {
        let row = &self.batch[self.next];
        self.next += 1;
        assert_eq!(row.key, tile);
        let covers = &row.covers;
        // Nothing was there before a box.
        let bare = self
            .bare
            .entry(tile)
            .or_insert_with(|| row.original.unwrap_or([0.; CELLS]));
        for ((spot, cover), bare) in spots.iter_mut().zip(covers).zip(bare) {
            spot.top = cover.top - *bare;
        }
        for (spot, cover) in spots.iter_mut().zip(covers) {
            spot.lies = lies(cover, self.air, self.g, &self.lifts);
        }
        let Some(over) = self
            .things
            .over(tile, std::array::from_fn(|i| covers[i].top))
        else {
            return;
        };
        for (spot, (stands, foot)) in spots.iter_mut().zip(over) {
            if foot {
                (spot.top, spot.lies) = (spot.top + stands.high, Lies::Hard);
            } else {
                spot.stands = stands;
            }
        }
    }
    fn open(&mut self, tile: Key) -> Spot {
        let middle = tile.map(|k| (k * 2 + 1) * SIDE as i128 / 2);
        let cover = self.land.cover(middle);
        Spot {
            lies: lies(&cover, self.air, self.g, &self.lifts),
            ..Spot::default()
        }
    }
    fn change(&mut self, tile: Key, came: &[[f64; CELLS]; 2]) {
        if came.iter().flatten().all(|&kg| kg == 0.) {
            return;
        }
        let laid = self.land.settle(tile, came.each_ref(), self.celsius);
        (0..2).for_each(|k| self.laid[k] += laid[k]);
        self.own.insert(tile, self.land.stamped(tile));
    }
    fn beyond(&self, tile: Key, (axis, high): Side) -> Option<Key> {
        let mut next = tile;
        next[axis] += if high { 1 } else { -1 };
        let inside = |[low, high]: [Key; 2]| (low[axis]..=high[axis]).contains(&next[axis]);
        self.walls.is_none_or(inside).then_some(next)
    }
    fn forget(&mut self, tile: Key) {
        self.bare.remove(&tile);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_vehicle::rigid::{HALF_TRACK, HALF_WHEELBASE, RADIUS, STATIC_TRAVEL, pieces};

    /// On level ground its wheels touch it, and wind goes through under its floor.
    #[test]
    fn the_pickup_stands_on_its_wheels() {
        let mut things = Things::default();
        things.add(Thing {
            blocks: pieces()
                .iter()
                .filter(|p| p.meets.grains)
                .map(Block::from)
                .collect(),
            at: Location::default().translated([0., STATIC_TRAVEL + RADIUS, 0.]),
            turn: [0., 0., 0., 1.],
            stands: true,
            ..Thing::default()
        });
        let touches = |x: f64, z: f64| {
            let (cell, side) = (
                Location::default().translated([x, 0., z]).cell,
                SIDE as i128,
            );
            let over = things
                .over(cell.map(|c| c.div_euclid(side)), [0.; CELLS])
                .expect("a tile of the pickup");
            let [i, k] = cell.map(|c| c.rem_euclid(side) as usize);
            over[k * SIDE + i].1
        };
        for (x, z) in [(-1., -1.), (-1., 1.), (1., -1.), (1., 1.)] {
            assert!(
                touches(x * HALF_TRACK, z * HALF_WHEELBASE),
                "the wheel at {x}, {z}"
            );
        }
        assert!(!touches(0., 0.));
    }
}

#[cfg(test)]
mod storm_tests {
    use super::*;

    #[test]
    fn a_gale_needs_loose_sand_and_calm_never_probes() {
        let mut weather = Weather {
            speeds: vec![2.],
            way: [1., 0.],
            air: 1.2,
            celsius: 20.,
        };
        let sample = |w: &Weather, c: Cover| {
            storm(w, STANDARD_GRAVITY, &Lifts::default(), Location::ZERO, || c)
        };
        assert!(
            storm(
                &weather,
                STANDARD_GRAVITY,
                &Lifts::default(),
                Location::ZERO,
                || panic!()
            )
            .is_none()
        );
        weather.speeds[0] = 26.;
        assert!(sample(&weather, Cover::default()).is_none());
        assert!(
            sample(
                &weather,
                Cover {
                    what: Covering::Water,
                    top: 3.
                }
            )
            .is_none()
        );
        let bed = |moisture| Cover {
            top: 3.,
            what: Covering::Sand { dry: 12., moisture },
        };
        let (at, radius, force, dust) = sample(&weather, bed(0.)).unwrap();
        assert!(force > 0. && dust > 0. && at.local[1] == 3. + radius);
        weather.speeds[0] = 12.;
        assert!(sample(&weather, bed(1.)).is_none());
    }
}
