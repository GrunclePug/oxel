//! What the weather does to the ground: snow falls, melts and dries up, soil
//! gets wet and dries. Stations in the sky (`oxel_sky::stations`) count it for
//! ground of every slope and height, and each cell takes the difference between
//! two of their readings in one go.
//!
//! - The tiles around the pickup take it every few seconds of the world.
//! - Everything else, all of the land that nobody ever touched included, takes
//!   it when somebody asks for it. It costs nothing until then.
//!
//! Both end the same, because a cell that only the weather touched follows the
//! tracks of the stations, however often somebody looks. So such cells need no
//! place in an archive either: it is as if nobody had been there.
//!
//! No picture shows whose turn it was. It knows what the stations said lately
//! ([`Lately`]) and until when each piece of land knows the weather, and brings
//! all of it to the same moment. Land takes in what the stations said only when
//! pictures have come to that, so that none has to go back.
use super::{Atlas, CellMask, Fresh, Key, Patch, SIDE, tile};
use crate::{CELL, Falling, Location, archive::Archive, ground::GroundCell, site::smooth};
use oxel_sky::cover::{Began, Cover};
use oxel_sky::ground::{HOLDS, ICE, ZERO};
use oxel_sky::lately::Seen;
use oxel_sky::stations::Floor;
use oxel_sky::{Lately, Reading, Readings};
use std::sync::{Arc, LazyLock};

/// Seconds of the world between two looks of an active tile at the stations, and
/// when time in the sky flies. A cell takes any step: it ends the same after one
/// of a second or one of days (`tests/sky.rs`).
const EVERY: [f64; 2] = [16., 8.];
/// Seconds of the sky in one of the world from which on it flies.
const FLIES: f64 = 4.;
/// Seconds of weather that pass at once and are felt at once.
const LEAP: f64 = 3600.;
/// Snow lies on slopes up to the first of these, and none beyond the second.
/// SnowSlide (Bernhardt and Schulz 2010) empties what is steeper than 60 degrees.
const CLINGS: [f64; 2] = [1., 1.73];
/// Water within so many metres of the surface keeps the soil wet from below.
const FED: f64 = 0.15;
/// Water that a puddle has, m. It takes rain and snow in.
const PUDDLE: f64 = 0.01;
/// What rain leaves on ground that nobody watches runs off, m.
const FILM: f64 = 0.002;
/// No weather is kept off so far from the middle of what stands there, m.
const UNDER: f64 = 5.;

static START: LazyLock<Reading> = LazyLock::new(Reading::start);

/// How a cell lies, and how it was before the weather came.
#[derive(Clone, Copy, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Lie {
    rise: [f32; 2],
    height: f32,
    began: Began,
    sheds: f32,
    /// Under still water, or just above it.
    still: bool,
    fed: bool,
}
impl Lie {
    fn new(c: &GroundCell, rise: [f32; 2]) -> Self {
        let slope = f64::from(rise[0].hypot(rise[1]));
        let (room, loose) = (c.env.pore_capacity(), c.layer.depth());
        let full = c.env.pore_water / room.max(1e-9);
        Self {
            rise,
            height: c.layer.height() as f32,
            began: Began {
                snow: (1000. * (c.env.snow_swe + c.env.snow_liquid)) as f32,
                depth: c.env.snow_depth as f32,
                moisture: c.layer.moisture as f32,
                bond: c.env.snow_bond as f32,
                grain: c.env.snow_grain_m as f32,
            },
            sheds: smooth(CLINGS[0], CLINGS[1], slope) as f32,
            still: c.env.water.depth > 0.,
            fed: full > 0. && loose * (1. - full) < FED,
        }
    }
    fn level(&self) -> i32 {
        Readings::level(f64::from(self.height))
    }
    fn on(&self, floor: &Floor) -> Reading {
        floor.at(self.rise.map(f64::from), self.began.snow > 0.)
    }
    fn at(&self, readings: &Readings) -> Reading {
        self.on(&readings.floor(self.level()))
    }
    /// How they lie on the whole.
    fn mean(lies: &[Self]) -> Self {
        let n = lies.len() as f32;
        let of = |lane: fn(&Self) -> f32| lies.iter().map(lane).sum::<f32>() / n;
        Self {
            rise: [of(|l| l.rise[0]), of(|l| l.rise[1])],
            height: of(|l| l.height),
            ..lies[0]
        }
    }
    fn cover(&self, c: &GroundCell) -> Cover {
        let (e, soil) = (&c.env, c.layer.soil);
        let loose: f64 = soil.iter().sum();
        Cover {
            ice: 1000. * e.snow_swe,
            liquid: 1000. * e.snow_liquid,
            snow_depth: e.snow_depth,
            snow_t: ZERO + e.snow_temp_c,
            bond: e.snow_bond,
            grain: e.snow_grain_m,
            water: 1000. * e.water.depth,
            pores: 1000. * e.pore_water,
            room: 1000. * e.pore_capacity(),
            moisture: c.layer.moisture,
            mix: if loose > 0. {
                soil.map(|d| d / loose)
            } else {
                [1., 0., 0., 0.]
            },
            // Less than 2 cm of soil on rock warms up like the rock.
            firm: (1. - loose / 0.02).max(c.asphalt).clamp(0., 1.),
            sheds: f64::from(self.sheds),
            began: self.began,
        }
    }
    /// Lives through the weather from one reading to that of today.
    fn weather(&self, c: &mut GroundCell, [a, b]: [&Reading; 2], today: Today) -> Change {
        let stock = c.env.water_equivalent();
        if b.clock <= a.clock {
            return Change::default();
        }
        // A lake has no soil runoff to estimate. The station integrates
        // incident rain in kg/m². A sleeping row can read the same total
        // directly from its origin without materialising the intervening ticks.
        if self.still && c.env.water.depth > 0. {
            c.env
                .water_input((b.rain - a.rain) / oxel_hydro::WATER_DENSITY);
            return Change {
                gave: c.env.water_equivalent() - stock,
                // As long as no face transports any of it, the reading
                // alone reproduces this water when the tile comes back.
                wet: false,
            };
        }
        let mut now = self.cover(c);
        let began = f64::from(self.began.moisture);
        if self.fed {
            let track = a.moisture(began, &now.mix);
            if (now.moisture - track.max(began)).abs() < 1e-5 {
                now.moisture = track;
            }
        }
        let was = now;
        let mut ran = now.weather_with(a, b, &today.soil.pores).ran;
        if self.fed {
            now.moisture = now.moisture.max(began);
        }
        let puddle = c.env.water.depth > PUDDLE;
        if puddle && was.ice <= 0. {
            ran += now.ice + now.liquid;
            (now.ice, now.liquid) = (0., 0.);
        }
        let top = 0.001 * ran * if puddle { 1. } else { today.runs };
        lay(c, &now, today.clock);
        let e = &mut c.env;
        if now.pores != was.pores {
            e.moisten(0.001 * (now.pores - was.pores));
        }
        let w = &mut e.water;
        let dried = 0.001 * (was.water - now.water);
        if dried > 0. {
            // The last of it lets its mud settle before it goes.
            let last = if w.cargo[4..].iter().any(|&m| m > 0.) {
                w.depth.min(1e-6)
            } else {
                0.
            };
            w.depth = (w.depth - dried).max(last);
        }
        if top > 0. {
            let still = w.depth / (w.depth + top);
            (w.vx, w.vz) = (w.vx * still, w.vz * still);
            w.depth += top;
        }
        if w.depth <= 0. {
            (w.vx, w.vz) = (0., 0.);
        }
        c.layer.moisture = now.moisture;
        c.sync();
        Change {
            gave: c.env.water_equivalent() - stock,
            wet: top > 0.,
        }
    }
    /// Whether nothing but the weather was here until this reading.
    fn untouched(&self, c: &GroundCell, raw: &GroundCell, r: &Reading) -> bool {
        let mut solid = *c;
        solid.layer.moisture = raw.layer.moisture;
        let (e, was) = (&mut solid.env, &raw.env);
        (e.pore_water, e.soak, e.front) = (was.pore_water, was.soak, was.front);
        e.snow_depth = was.snow_depth;
        e.snow_swe = was.snow_swe;
        e.snow_liquid = was.snow_liquid;
        e.snow_temp_c = was.snow_temp_c;
        (e.snow_bond, e.snow_grain_m) = (was.snow_bond, was.snow_grain_m);
        e.snow_rested_s = was.snow_rested_s;
        if !self.still && e.water.depth < FILM {
            (e.water.depth, e.water.vx, e.water.vz) = (0., 0., 0.);
        }
        solid.sync();
        if solid != *raw {
            return false;
        }
        let mut cover = self.cover(c);
        let share = if self.fed { 1. } else { 0.1 };
        cover.moisture = cover.moisture.clamp(0., 1.);
        cover.untouched(r, share)
    }
}
/// What the stations say, and when.
#[derive(Clone, Copy)]
struct Today<'a> {
    says: &'a Readings,
    /// Second of the world.
    clock: f64,
    /// Share of the water that stays on top of the ground, the rest has run off.
    runs: f64,
    soil: &'a oxel_soil::SoilParams,
}
#[derive(Default)]
struct Change {
    /// m of water
    gave: f64,
    wet: bool,
}

/// Puts the snow of a column where the solvers look for it.
fn lay(c: &mut GroundCell, now: &Cover, clock: f64) {
    let e = &mut c.env;
    let (had, has) = (e.snow_swe + e.snow_liquid, 0.001 * (now.ice + now.liquid));
    if has <= 0. {
        if had > 0. {
            (e.snow_swe, e.snow_liquid) = (0., 0.);
            (e.snow_depth, e.snow_temp_c) = (0., 0.);
            (e.snow_bond, e.snow_grain_m, e.snow_rested_s) = (0., 0., 0.);
            (e.snow_pressed_m, e.snow_velocity) = (0., [0.; 2]);
            c.snow_drift = [0.; 2];
        }
        return;
    }
    if has > had {
        let old = had / has;
        e.snow_velocity = e.snow_velocity.map(|v| v * old);
        c.snow_drift = c.snow_drift.map(|v| v * old);
    } else {
        e.snow_pressed_m *= has / had;
    }
    // Its bonds grew until now. Whoever looks before the next time lets them
    // grow on, see `Column::snow`.
    (e.snow_bond, e.snow_grain_m, e.snow_rested_s) = (now.bond, now.grain, clock);
    // More than its pores can hold back would run out at once. The stations
    // let that go by themselves in their time.
    let void = (now.snow_depth - now.ice / ICE).max(0.);
    e.snow_liquid = (0.001 * now.liquid).min(HOLDS * now.snow_depth).min(void);
    e.snow_swe = has - e.snow_liquid;
    e.snow_depth = now.snow_depth.max(1000. * e.snow_swe / ICE);
    e.snow_temp_c = (now.snow_t - ZERO).min(0.);
}

/// The weather that archived ground had when it was put away.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub(crate) struct Kept {
    reading: Reading,
    lie: Lie,
    /// m3 of water that the weather gave it so far, less what it took.
    pub gave: f64,
}
impl Kept {
    /// What such ground looks like now.
    fn read(&self, c: &mut GroundCell, own: &Lie, today: Today) -> f64 {
        own.weather(c, [&self.reading, &self.lie.at(today.says)], today)
            .gave
    }
}

/// Until when a tile knows the weather.
#[derive(Clone, serde::Serialize, serde::Deserialize)]
enum Until {
    Start,
    /// And at which second of the world.
    At(Readings, f64),
    /// Cells that came out of an archive, and the others as authored.
    Kept(Box<Reading>, CellMask),
}
#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub(crate) struct Since {
    lies: Arc<[Lie]>,
    mean: Lie,
    until: Until,
    /// Cells that something has stood over since then. No weather comes there.
    roofed: CellMask,
    pub gave: f64,
}
impl Since {
    /// A station can advance without moving a visible cell.
    #[cfg(feature = "store")]
    pub(super) fn revision(&self) -> Option<(u64, u64)> {
        let clock = match &self.until {
            Until::Start => return None,
            Until::At(then, _) => then.clock(),
            Until::Kept(then, _) => then.clock,
        };
        Some((clock.to_bits(), self.gave.to_bits()))
    }

    /// Ground as authored (no weather has touched it yet).
    pub(crate) fn is_raw(&self) -> bool {
        matches!(self.until, Until::Start)
    }

    /// Ground as authored.
    fn new(lies: Arc<[Lie]>) -> Self {
        let (mean, until) = (Lie::mean(&lies), Until::Start);
        Self {
            lies,
            mean,
            until,
            roofed: CellMask::default(),
            gave: 0.,
        }
    }
    /// The same after some of its cells came out of an archive.
    pub fn kept(mut self, kept: Option<&Kept>, cells: CellMask) -> Self {
        if let Some(kept) = kept {
            self.gave = kept.gave;
            self.until = Until::Kept(Box::new(kept.reading), cells);
        }
        self
    }
    /// To bring its cells up to date, one after the other.
    fn until<'a>(&'a self, today: Today<'a>) -> Turn<'a> {
        let floors = Vec::new();
        Turn {
            since: self,
            today,
            floors,
        }
    }
    /// Cells that only the weather touched go back to how they began, so that
    /// they need no archive. What it gave them goes with them.
    pub fn forget(&mut self, cells: &mut [GroundCell], raw: &[GroundCell]) {
        let Until::At(then, _) = &self.until else {
            return;
        };
        let mut floors: Vec<(i32, Floor)> = Vec::new();
        for ((c, raw), lie) in cells.iter_mut().zip(raw).zip(self.lies.iter()) {
            if c == raw {
                continue;
            }
            let level = lie.level();
            let k = floors.iter().position(|f| f.0 == level).unwrap_or_else(|| {
                floors.push((level, then.floor(level)));
                floors.len() - 1
            });
            if lie.untouched(c, raw, &lie.on(&floors[k].1)) {
                let more = c.env.water_equivalent() - raw.env.water_equivalent();
                self.gave -= more * CELL * CELL;
                *c = *raw;
            }
        }
    }
    pub fn keep(&self) -> Option<Kept> {
        let reading = match &self.until {
            Until::Start => return None,
            Until::At(then, _) => self.mean.at(then),
            Until::Kept(then, _) => **then,
        };
        Some(Kept {
            reading,
            lie: self.mean,
            gave: self.gave,
        })
    }
}

/// What the stations say of a tile, for the few heights that it has.
struct Turn<'a> {
    since: &'a Since,
    today: Today<'a>,
    floors: Vec<(i32, Option<Floor>, Floor)>,
}
impl Turn<'_> {
    fn catch_up(&mut self, i: usize, c: &mut GroundCell) -> Change {
        let today = self.today;
        let lie = &self.since.lies[i];
        if self.since.roofed.contains(i) {
            return Change::default();
        }
        if let Until::Kept(then, cells) = &self.since.until
            && cells.contains(i)
        {
            return lie.weather(c, [then, &self.since.mean.at(today.says)], today);
        }
        let level = lie.level();
        let k = self.floors.iter().position(|f| f.0 == level);
        let k = k.unwrap_or_else(|| {
            let then = match &self.since.until {
                Until::At(then, _) => Some(then.floor(level)),
                _ => None,
            };
            self.floors.push((level, then, today.says.floor(level)));
            self.floors.len() - 1
        });
        let (_, then, now) = &self.floors[k];
        let then = then.as_ref().map(|floor| lie.on(floor));
        lie.weather(c, [then.as_ref().unwrap_or(&START), &lie.on(now)], today)
    }
}

/// Until when some land knows the weather.
#[derive(Clone, Copy)]
pub(crate) struct Known<'a> {
    /// Seconds that the stations had counted by then.
    pub clock: f64,
    says: &'a Readings,
    /// How a tile lies on the whole.
    lies: Option<&'a Lie>,
    roofed: CellMask,
}
/// What the weather changes of a cell between two of its turns.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Lying {
    /// Snow as water, and its depth, m.
    pub ice: f64,
    pub depth: f64,
    /// Share of the pores of the soil that are full, and the soil by kind, m.
    pub wet: f64,
    pub soil: [f64; 4],
}
impl Known<'_> {
    /// The clock of one cell of the tile, or below zero where no weather comes.
    pub fn at(&self, cell: usize) -> f64 {
        if self.roofed.contains(cell) {
            -1.
        } else {
            self.clock
        }
    }
    /// How a cell changes on its way from one of them to another. None where nothing
    /// does. Only a tile can know another moment than the land around it, so one of
    /// both says how it lies.
    pub fn to(&self, other: &Self) -> Option<impl Fn(Lying) -> Lying + use<>> {
        let lie = self
            .lies
            .or(other.lies)
            .filter(|_| self.clock != other.clock)?;
        let at = |k: &Self| k.says.tracks_at(lie.rise.map(f64::from), lie.height.into());
        let (then, now, sheds) = (at(self), at(other), lie.sheds.into());
        Some(move |c: Lying| {
            let loose: f64 = c.soil.iter().sum();
            let mix = if loose > 0. {
                c.soil.map(|d| d / loose)
            } else {
                [1., 0., 0., 0.]
            };
            let seen = Seen {
                snow: 1000. * c.ice,
                depth: c.depth,
                moisture: c.wet,
                mix,
                sheds,
                ..Seen::default()
            };
            let is = then.bring(&now, seen);
            Lying {
                ice: 0.001 * is.snow,
                depth: is.depth,
                wet: is.moisture,
                ..c
            }
        })
    }
}

/// The weather over the whole map.
#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Weathering {
    /// What land takes in when it is its turn.
    now: Readings,
    /// What the stations said last, and between which seconds of the world pictures
    /// come to it, from the clock that they showed at the first of them.
    next: Readings,
    comes: [f64; 2],
    from: f64,
    /// What `now` has been since any tile took its last turn, and from which
    /// second of the world on. Oldest first.
    turns: Vec<(Readings, f64)>,
    /// The same with all else that some picture shows, for [`Lately`].
    said: Arc<[Readings]>,
    /// What land that nobody works on shows, and what it showed before.
    shown: Readings,
    faded: Readings,
    pub paint: Paint,
    /// m3 of water that the weather gave to ground that nobody keeps.
    pub lost: f64,
    /// Second of the world when the stations said `now`, how fast time passes
    /// there, and when land was last painted.
    clock: f64,
    pace: f64,
    painted: f64,
    pub(crate) soil: oxel_soil::SoilParams,
}
impl Weathering {
    pub fn new(now: Readings) -> Self {
        Self {
            shown: now.clone(),
            faded: now.clone(),
            next: now.clone(),
            from: now.clock(),
            turns: vec![(now.clone(), 0.)],
            said: [now.clone()].into(),
            now,
            ..Self::default()
        }
    }
    /// The clock of the stations that pictures show at a second of the world.
    fn shows(&self, time: f64) -> f64 {
        let [from, to] = self.comes;
        let part = if to > from {
            ((time - from) / (to - from)).clamp(0., 1.)
        } else {
            1.
        };
        self.from + (self.next.clock() - self.from) * part
    }
    pub fn lately(&self, time: f64) -> Lately {
        Lately {
            said: self.said.clone(),
            clock: self.shows(time),
            damp: 0.,
            spots: 0.,
        }
    }
    /// The stations said something at a second of the world, and pictures come to it
    /// until another one. Whether a leap in time lies before that.
    fn hear(&mut self, readings: &Readings, [from, until]: [f64; 2]) -> bool {
        let passed = readings.clock() - self.next.clock();
        if passed == 0. {
            if from >= self.comes[1] && self.now.clock() < self.next.clock() {
                self.take(self.next.clone(), self.comes[0], from);
            }
            return false;
        }
        let leaps = passed > LEAP;
        if !leaps && from > self.comes[0] {
            self.pace = passed / (from - self.comes[0]);
        }
        self.from = if leaps {
            readings.clock()
        } else {
            self.shows(from)
        };
        let last = std::mem::replace(&mut self.next, readings.clone());
        let when = std::mem::replace(&mut self.comes, [from, until])[0];
        if leaps {
            self.take(readings.clone(), from, from);
        } else {
            self.take(last, when, from);
        }
        leaps
    }
    /// Land takes this in from now on, which the stations said at a second `when`.
    fn take(&mut self, readings: Readings, when: f64, from: f64) {
        if readings.clock() == self.now.clock() {
            return;
        }
        (self.now, self.clock) = (readings.clone(), when);
        self.turns.push((readings, from));
        // Every tile had its turn since, and every mesh has seen it.
        let old = self.turns.partition_point(|t| t.1 <= from - EVERY[0] - 1.);
        self.turns.drain(..old.saturating_sub(1));
    }
    /// Puts what pictures may need in order.
    fn tell(&mut self) {
        let turns = self.turns.iter().map(|t| &t.0);
        let mut said: Vec<_> = turns
            .chain([&self.faded, &self.shown, &self.next])
            .cloned()
            .collect();
        said.sort_by(|a, b| a.clock().total_cmp(&b.clock()));
        said.dedup_by(|a, b| a.clock() == b.clock());
        self.said = said.into();
    }
    /// Until when a picture knows the weather of land in a tile, or in what was put
    /// away of one.
    pub fn known<'a>(&'a self, tile: Option<&'a Patch>, stored: Option<&Archive>) -> Known<'a> {
        let own = tile.and_then(|t| Some((t.active, t.sky.as_ref()?)));
        let lies = own.map(|(_, since)| &since.mean);
        let roofed = own.map(|(_, since)| since.roofed).unwrap_or_default();
        let (clock, says) = match own {
            Some((
                active,
                Since {
                    until: Until::At(then, _),
                    ..
                },
            )) if active || then.clock() > self.now.clock() => (then.clock(), then),
            Some((true, _)) => (0., &self.now),
            _ => {
                let kept = stored.and_then(|a| Some(a.sky.as_ref()?.reading.clock));
                (self.now.clock().max(kept.unwrap_or(0.)), &self.now)
            }
        };
        Known {
            clock,
            says,
            lies,
            roofed,
        }
    }
    /// The same for someone who only looks.
    pub fn portrait(&self) -> Self {
        Self {
            now: self.shown.clone(),
            ..self.clone()
        }
    }
    /// For ground that nobody watched.
    fn today(&self) -> Today<'_> {
        let (says, clock) = (&self.now, self.clock);
        Today {
            says,
            clock,
            runs: 0.,
            soil: &self.soil,
        }
    }
    /// Lies of the cells of a tile, which are as authored.
    pub fn since(&self, cells: &[(GroundCell, [f32; 2])]) -> Since {
        Since::new(cells.iter().map(|(c, rise)| Lie::new(c, *rise)).collect())
    }
    /// Bit representation of the current weather clock, used to detect weather updates.
    pub(crate) fn clock_bits(&self) -> u64 {
        self.now.clock().to_bits()
    }
    /// Catch an observer's cached tile up once before the first load on it.
    pub(super) fn join_if_due(&self, t: &mut Patch) {
        if !matches!(t.sky.as_ref().map(|s| &s.until), Some(Until::At(then, _)) if then.is(&self.now))
        {
            self.join(t);
        }
    }
    /// The ground of a tile as it is today.
    pub fn join(&self, t: &mut Patch) {
        debug_assert_eq!(t.level, 0);
        let Some(mut since) = t.sky.take() else {
            return;
        };
        if !t.altered {
            t.untouched = None;
        }
        let (mut turn, mut gave) = (since.until(self.today()), 0.);
        for (i, c) in (&mut t.data).into_iter().enumerate() {
            gave += turn.catch_up(i, c).gave;
        }
        since.gave += gave * CELL * CELL;
        since.until = Until::At(self.now.clone(), self.clock);
        t.sky = Some(since);
        t.edits += 1;
        t.bed_changed();
        t.fresh = Fresh::ALL;
    }
    /// One cell of ground that nobody works on.
    pub(super) fn read(
        &self,
        map: &Atlas,
        c: Key,
        originals: Option<&crate::site::Originals>,
    ) -> GroundCell {
        let (key, i) = (tile(c), super::local(c));
        if let Some(t) = map.ids.get(&key).map(|&k| &map.patches[k]) {
            let mut s = t.data[i];
            if let Some(since) = &t.sky {
                since.until(self.today()).catch_up(i, &mut s);
            }
            return s;
        }
        let (raw, rise) = map.site.lying_with(c, originals);
        let lie = Lie::new(&raw, rise);
        let mut s = raw;
        let archive = map.archived(key);
        let stored = archive.as_ref();
        if let Some(a) = stored {
            s = map.stored_column(a, c, raw);
        }
        if let Some(kept) = stored.filter(|a| a.holds(i)).and_then(|a| a.sky.as_ref()) {
            kept.read(&mut s, &lie, self.today());
        } else {
            lie.weather(&mut s, [&START, &lie.at(&self.now)], self.today());
        }
        if let Some(a) = stored {
            a.apply_track(&mut s, i);
        }
        s
    }
}

impl Atlas {
    /// Lets the weather work on this ground from now on.
    pub fn begin_weather(&mut self, first: Readings) {
        let mut weather = Weathering::new(first);
        weather.soil = self.soil;
        let site = &self.site;
        crate::workers::each(&mut self.patches, 2, |_, t| {
            t.sky = Some(weather.since(&site.lying_tile(t.key)));
        });
        self.weather = Some(weather);
    }
    /// How the ground at a place lies, for whoever asks what its weather is.
    pub fn reading(&self, at: Location) -> Option<Reading> {
        let (raw, rise) = self.site.lying(at.cell);
        Some(Lie::new(&raw, rise).at(&self.weather.as_ref()?.now))
    }
    /// The stations say something, and nothing else until some second. The tiles
    /// around the pickup take it in turns. `over` is what falls around something
    /// that stands somewhere.
    pub fn feel(
        &mut self,
        readings: &Readings,
        until: f64,
        [from, to]: [f64; 2],
        over: Option<(Location, impl FnOnce() -> Falling)>,
    ) {
        let Some(w) = &mut self.weather else { return };
        let [now, next] = [&w.now, &w.next].map(Readings::clock);
        let before = (!self.snow_tracks.is_empty()).then(|| (w.now.clone(), w.clock));
        let all = w.hear(readings, [from, until]);
        if w.now.clock() != now {
            // Fold this interval's snow loads into the ordinary archive
            // before the weather changes. Otherwise a thaw followed by
            // fresh snow would inherit yesterday's ruts. Only tiles that
            // received new tracks are visited, without activating them.
            if let Some((readings, clock)) = before {
                let mut previous = Weathering::new(readings);
                previous.clock = clock;
                for key in std::mem::take(&mut self.snow_tracks) {
                    let Some(a) = self.dormant.remove(&key) else {
                        continue;
                    };
                    let mut patch = Patch::load(
                        key,
                        &self.site,
                        0,
                        Some(a),
                        self.climate.resume(key),
                        Some(&previous),
                        false,
                    );
                    let folded = if self.exact_retirement {
                        Some(Archive::exact(&mut patch))
                    } else {
                        Archive::encode_with(
                            &mut patch,
                            &self.site,
                            self.serial,
                            self.now,
                            &self.soil,
                        )
                    };
                    if let Some(stored) = folded {
                        self.dormant.insert(key, stored);
                    } else if let Some(s) = patch.sky {
                        w.lost += s.gave;
                    }
                }
            }
            let ready = all || w.paint.is_none() || from >= w.painted + REST;
            if ready && w.now.shows(&w.shown) {
                w.faded = std::mem::replace(&mut w.shown, w.now.clone());
                w.painted = from;
                w.paint.begin(self.serial, all || super::tells_all());
            }
        }
        if [&w.now, &w.next].map(Readings::clock) != [now, next] {
            w.tell();
        }
        let every = EVERY[usize::from(w.pace > FLIES)];
        let advanced = w.now.clock() != now;
        // The first step that reaches its turn.
        let due = |t: &Patch| {
            let turn = phase(t.key) as f64 / 65_536.;
            // A live source must see a new station reading before
            // its next exchange, even between staggered weather turns.
            t.active
                && (all
                    || advanced && self.site.supply(t.key).is_some()
                    || (to / every + turn).floor() > (from / every + turn).floor())
        };
        let (now, serial, clock) = (&w.now, self.serial, w.clock);
        let near = |t: &Patch, at: Location| {
            let [x, _, z] = at.relative_to(t.point(0));
            t.level == 0
                && [x, z]
                    .iter()
                    .all(|v| (-UNDER..UNDER + SIDE as f64 * CELL).contains(v))
        };
        let over = over.filter(|(at, _)| self.patches.iter().any(|t| due(t) && near(t, *at)));
        let over = over.map(|(at, falling)| (at, falling()));
        let soil = &self.soil;
        let work = |t: &mut Patch| {
            if due(t) {
                let over = over.as_ref().filter(|(at, _)| near(t, *at));
                t.feel(
                    now,
                    serial,
                    clock,
                    over.map(|(_, falling)| falling),
                    soil,
                    self.site.supply(t.key).is_some(),
                );
            }
        };
        if all {
            crate::workers::each(&mut self.patches, 2, |_, t| work(t));
        } else {
            self.patches.iter_mut().for_each(work);
        }
    }
}
/// Tiles take their turns, wherever anybody looks from. From 0 to 65535.
fn phase(key: Key) -> i64 {
    let mix = (key[0] as i64)
        .wrapping_mul(0x9e37_79b9_7f4a_7c15u64 as i64)
        .wrapping_add((key[1] as i64).wrapping_mul(0xc2b2_ae3d_27d4_eb4fu64 as i64));
    ((mix ^ (mix >> 31)) >> 7) & 0xffff
}

impl Patch {
    /// Takes in the weather since the last time, unless it is too little. From then
    /// on `over` says what keeps it off.
    fn feel(
        &mut self,
        now: &Readings,
        serial: u64,
        clock: f64,
        over: Option<&Falling>,
        soil: &oxel_soil::SoilParams,
        catchment: bool,
    ) {
        let Some(mut since) = self.sky.take() else {
            return;
        };
        let mut roofed = CellMask::default();
        if let Some(over) = over {
            for (i, c) in self.data.iter().enumerate() {
                if over.misses(self.point(i).translated([0., c.layer.height(), 0.])) {
                    roofed.mark(i);
                }
            }
        }
        let covers = roofed != since.roofed;
        let (then, before) = match &since.until {
            Until::At(then, before) => (since.mean.at(then), *before),
            _ => (*START, clock),
        };
        let today = since.mean.at(now);
        if !(catchment && today.rain > then.rain || matters(&then, &today)) {
            since.roofed = roofed;
            self.sky = Some(since);
            if covers {
                self.show_again(serial);
            }
            return;
        }
        // Water runs in the time of the world. When the sky is faster, most of
        // its rain has found its way out unseen.
        let runs = if self.level <= 1 {
            ((clock - before) / (today.clock - then.clock)).clamp(0., 1.)
        } else {
            0.
        };
        let (mut cells, mut wet, mut gave) = (CellMask::default(), false, 0.);
        let mut rise = 0_f64;
        let mut turn = since.until(Today {
            says: now,
            clock,
            runs,
            soil,
        });
        if !self.altered {
            self.untouched = None;
        }
        for i in 0..self.data.len() {
            self.transform(i, |leaf, k| {
                let was = *leaf;
                let change = turn.catch_up(k, leaf);
                rise = rise.max(leaf.env.water.depth - was.env.water.depth);
                wet |= change.wet;
                gave += change.gave;
                let changed = *leaf != was;
                if changed {
                    cells.mark(k);
                }
                changed
            });
        }
        // Count the largest rise once per station interval, just as
        // sources do for a spring. A catchment can now overtop its bank
        // before anyone arrives to activate the receiving tile.
        if self.awake <= 0. {
            self.fell += rise;
        }
        since.gave += gave * CELL * CELL;
        since.until = Until::At(now.clone(), clock);
        since.roofed = roofed;
        self.sky = Some(since);
        self.seeping |= self.data.iter().any(|c| c.env.soak > 0.);
        if cells.any() {
            // Ground that only the weather touched needs no archive.
            let altered = self.altered || wet;
            self.touch_cells(serial, cells);
            self.altered = altered;
            self.wet |= wet;
        }
        // The rest knows a later moment of the weather, and lies as before.
        self.comes(serial);
        if covers {
            self.show_again(serial);
        }
    }
    /// A picture reads all of it anew, though none of it has changed.
    fn show_again(&mut self, serial: u64) {
        let altered = self.altered;
        self.touch_cells(serial, CellMask::ALL);
        self.altered = altered;
    }
}
/// Whether anybody could tell the difference.
fn matters(a: &Reading, b: &Reading) -> bool {
    let differs = |a: f64, b: f64, by: f64| (a - b).abs() > by;
    let snow = |a: &[f64; 6], b: &[f64; 6]| {
        differs(a[0] + a[1], b[0] + b[1], 0.02)
            || differs(a[2], b[2], 2e-4)
            || differs(a[3], b[3], 0.2)
    };
    differs(a.rain, b.rain, 0.01)
        || differs(a.snow, b.snow, 0.01)
        || differs(a.thirst, b.thirst, 0.02)
        || a.packs.0.iter().zip(&b.packs.0).any(|(a, b)| snow(a, b))
        || a.packs != Default::default()
            && a.leads
                .iter()
                .zip(&b.leads)
                .any(|(a, b)| differs(*a, *b, 0.02))
        || (0..2).any(|i| snow(&a.snow(0., i as f64), &b.snow(0., i as f64)))
        || a.moist
            .iter()
            .flatten()
            .zip(b.moist.iter().flatten())
            .any(|(a, b)| differs(*a, *b, 2e-3))
}

/// Land that only the weather changed is drawn again block by block.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Paint {
    now: Coat,
    before: Coat,
}
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
struct Coat {
    /// Revision with which it began, 0 for bare land.
    begun: u64,
    /// It went on in a single tick.
    whole: bool,
}
impl Coat {
    /// When it reached the block with a turn, if it did.
    fn at(&self, turn: u64) -> u64 {
        if self.whole || self.begun == 0 {
            self.begun
        } else {
            self.begun + turn
        }
    }
}
/// Turns of the blocks, one with each revision, and a block in tiles as a power of two: 36 m.
const TURNS: u64 = 64;
const BLOCK: u32 = 4;
/// Seconds between two coats.
const REST: f64 = 8.;
impl Paint {
    fn is_none(&self) -> bool {
        self.now.begun == 0
    }
    fn begin(&mut self, begun: u64, whole: bool) {
        self.before = std::mem::replace(&mut self.now, Coat { begun, whole });
    }
    /// Tiles along each side of a block.
    pub const WIDE: i128 = 1 << BLOCK;
    /// The blocks between two tiles that were painted after `since` and up to `serial`, by
    /// their first tile.
    pub fn blocks(
        &self,
        [first, last]: [Key; 2],
        since: u64,
        serial: u64,
    ) -> impl Iterator<Item = Key> {
        let coats = [self.now, self.before];
        let when = move |block: Key| {
            let turn = phase(block) as u64 % TURNS;
            let [now, before] = coats.map(|c| c.at(turn));
            if now <= serial { now } else { before }
        };
        // Most of the time all of it is dry.
        let some = coats[0].at(TURNS - 1) > since;
        let [lo, hi] = [first, last].map(|k| k.map(|v| v >> BLOCK));
        let rows = (some && lo[0] <= hi[0])
            .then_some(lo[1]..=hi[1])
            .into_iter()
            .flatten();
        rows.flat_map(move |z| (lo[0]..=hi[0]).map(move |x| [x, z]))
            .filter(move |&block| when(block) > since)
            .map(|block| block.map(|v| v << BLOCK))
    }
}
