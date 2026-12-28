//! What the weather does to ground on every slope and at every height, counted
//! like rain in a gauge. A few plots stand for all the land: fresh snow on soil
//! and on rock, a pack that lasts, wet soil and a pond, on slopes to all sides.
//! A piece of land takes the reading between those that lie like it, and what
//! happened to it is the difference between two readings (`cover.rs`).
//!
//! Sunlight on a slope grows evenly with its rise to the north and to the east,
//! so a coarse grid of slopes loses little.
use crate::cover::{Began, Cover, Mix, Rest};
use crate::ground::{Crossed, Ground, HOLDS, Matter, Slab, Soil, WATER, ZERO};
use crate::lately::Tracks;
use crate::near::Rough;
use crate::past::{Page, Past};
use crate::place::Sky;
use crate::plot::{Gas, Lie, Plot};
use oxel_soil::snow::new_density;
use std::sync::Arc;

/// Rises of the stations towards +X and +Z, m for each m.
pub const RISES: [f64; N] = [-1., -0.4, 0., 0.4, 1.];
const N: usize = 5;
/// Metres between two rows of stations above each other.
pub const STOREY: f64 = 300.;
const LEVEL: f64 = 4.;
/// What lies on the plots of snow that lasts, kg/m2. They get back what they
/// lose. The sun warms the ground through a thin one.
pub(crate) const LASTS: [f64; 2] = [8., 60.];
/// Water that the top centimetre of a soil can hold, kg/m2.
const DAMP: f64 = 3.;
/// Snow that a station can call a cover, kg/m2.
const LEAST: f64 = 1e-3;
/// A pack that has no more than this over what fell since the start is gone, kg/m2.
const GONE: f64 = 0.05;
/// Wetness at which the soils of a station began, see [`Reading::moist`].
const BEGAN: [f64; 3] = [0., 0.5, 1.];
/// Snow that lay there at the start of a track, kg/m2, and its density, kg/m3.
const PACKS: [f64; 7] = [2.5, 5., 10., 20., 40., 80., 160.];
pub(crate) const LAID: f64 = 150.;
/// As in FSM2, for snow. `sky/winter-in-the-alps` proves it.
pub(crate) const ROUGH: Rough = Rough {
    wind: 0.01,
    heat_share: Some(0.1),
};

/// Numbers that two stations lend to the land between them.
trait Lane: Copy {
    fn mix(&self, to: &Self, s: f64) -> Self;
    /// The mean of four.
    fn blend(of: [&Self; 4], by: &Shares) -> Self;
}
/// Shares that add up to 1, and whether anybody asks for the packs.
struct Shares {
    of: [f64; 4],
    packs: bool,
}
impl Lane for f64 {
    fn mix(&self, to: &Self, s: f64) -> Self {
        self + (to - self) * s
    }
    #[inline]
    fn blend(of: [&Self; 4], Shares { of: s, .. }: &Shares) -> Self {
        of[0] * s[0] + of[1] * s[1] + of[2] * s[2] + of[3] * s[3]
    }
}
impl<T: Lane, const K: usize> Lane for [T; K] {
    fn mix(&self, to: &Self, s: f64) -> Self {
        std::array::from_fn(|i| self[i].mix(&to[i], s))
    }
    #[inline]
    fn blend(of: [&Self; 4], by: &Shares) -> Self {
        std::array::from_fn(|i| T::blend(of.map(|a| &a[i]), by))
    }
}
/// Snow that lay there at the start, see [`Reading::snow`].
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Packs(pub [[f64; 6]; PACKS.len()]);
impl Lane for Packs {
    fn mix(&self, to: &Self, s: f64) -> Self {
        Self(self.0.mix(&to.0, s))
    }
    fn blend(of: [&Self; 4], by: &Shares) -> Self {
        if by.packs {
            Self(Lane::blend(of.map(|p| &p.0), by))
        } else {
            Self::default()
        }
    }
}
macro_rules! lanes {
    ($(#[$doc:meta])* $name:ident { $($(#[$about:meta])* $lane:ident: $of:ty,)* }) => {
        $(#[$doc])*
        #[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
        pub struct $name { $($(#[$about])* pub $lane: $of,)* }
        impl Lane for $name {
            fn mix(&self, to: &Self, s: f64) -> Self {
                Self { $($lane: self.$lane.mix(&to.$lane, s),)* }
            }
            #[inline]
            fn blend(of: [&Self; 4], by: &Shares) -> Self {
                Self { $($lane: Lane::blend(of.map(|r| &r.$lane), by),)* }
            }
        }
        impl $name {
            /// What lies between two of them.
            pub fn mix(&self, to: &Self, s: f64) -> Self {
                Lane::mix(self, to, s)
            }
        }
    };
}

lanes! {
    /// Snow of one kind at a station.
    Kind {
        /// Snow and water in it, kg/m2. Of the snow that lasts, what it gained
        /// or lost since the stations stand.
        pack: f64,
        /// Seconds without any, and with as much water in it as it holds. A
        /// pack that is wet in its upper half counts half of them.
        bare: f64,
        wet: f64,
        /// Vapour that left it, kg/m2.
        air: f64,
        /// Now: share of water in it, and its mean temperature, K.
        soaked: f64,
        t: f64,
        /// m
        depth: f64,
        /// Water that froze in it, kg/m2.
        froze: f64,
        /// Bonds between its grains and their width, as in [`Cover`].
        bond: f64,
        grain: f64,
    }
}
lanes! {
    /// What a station says at one moment. Most lanes count up from the start.
    Reading {
        /// Seconds of weather.
        clock: f64,
        /// Rain and snow that fell, kg/m2, seconds with rain, and when it last
        /// rained.
        rain: f64,
        snow: f64,
        /// How high that snow lay when it fell, m.
        loose: f64,
        rains: f64,
        rained_at: f64,
        /// Water that the air would have taken out of wet ground, kg/m2, and
        /// how much of that when it last rained.
        thirst: f64,
        thirst_at_rain: f64,
        /// Snow that fell on soil and on rock.
        fresh: [Kind; 2],
        /// A thin pack and a deep one that last.
        lasting: [Kind; 2],
        /// Now: water in the top centimetre of bare soil, 0 to 1. Dark and slick
        /// soon after rain begins, and light again before the soil is dry.
        damp: f64,
        /// Surface of bare soil, of bare rock, of old snow and of a pond, K.
        surface: [f64; 4],
        /// Ice that a sunny day left on top of old snow, kg/m2.
        crust: f64,
        /// Share of the sunlight that old snow sends back.
        white: f64,
        /// How deep the soil is frozen, and how thick the ice of a pond is, m.
        frozen: f64,
        ice: f64,
        /// Wetness of soils that began dry, half wet and wet, for gravel, sand,
        /// loam and clay.
        moist: [[f64; 3]; 4],
        /// Snow that lay there at the start: as much as in `PACKS`.
        packs: Packs,
        /// How much more lies on those than what fell since the start, kg/m2. Where a
        /// pack is gone it goes on below zero as fast as the next thicker one melts.
        /// So snow between two of them melts on when the thinner one is gone.
        leads: [f64; PACKS.len()],
    }
}
impl Reading {
    /// What every station says when it begins, as far as land asks for it.
    pub fn start() -> Self {
        Self {
            moist: [BEGAN; 4],
            packs: Packs(PACKS.map(|kg| [kg, 0., kg / LAID, ZERO, 0., 0.])),
            leads: PACKS,
            ..Self::default()
        }
    }
    /// Ice, water, depth, temperature, bonds and grains of snow that nobody
    /// touched since the start, when it weighed `began` kg/m2. `firm` is the
    /// share of rock.
    pub fn snow(&self, began: f64, firm: f64) -> [f64; 6] {
        if began <= 0. {
            let snow = self.fresh[0].mix(&self.fresh[1], firm);
            return if snow.pack < LEAST {
                [0., 0., 0., ZERO, 0., 0.]
            } else {
                snow.lies(snow.pack)
            };
        }
        let last = PACKS.len() - 1;
        let i = PACKS.partition_point(|&m| m <= began).clamp(1, last) - 1;
        let s = ((began - PACKS[i]) / (PACKS[i + 1] - PACKS[i])).clamp(0., 1.);
        let lost = |i: usize| PACKS[i] - self.leads[i];
        let lead = began - lost(i) - (lost(i + 1) - lost(i)) * s;
        let fell = self.snow(0., 0.);
        if lead < LEAST {
            return fell;
        }
        // On what fell since lies the same share of the old snow of the two.
        let mut old = self.packs.0[i].mix(&self.packs.0[i + 1], s);
        let mut own = old[0] + old[1] - fell[0] - fell[1];
        if own > GONE {
            (0..3).for_each(|lane| old[lane] -= fell[lane]);
        } else {
            // It was thicker than all of them.
            (old, own) = (self.lasting[1].lies(LASTS[1]), LASTS[1]);
        }
        let share = lead / (fell[0] + fell[1] + lead);
        let mut snow = std::array::from_fn(|lane| match lane {
            0..3 => fell[lane] + old[lane] * lead / own,
            _ => fell[lane] + (old[lane] - fell[lane]) * share,
        });
        // Where there is less water in old and new snow together than in the new
        // alone, a thicker old one would take more of it away than there is.
        if snow[1] < 0. {
            (snow[0], snow[1]) = (snow[0] + snow[1], 0.);
        }
        snow
    }
    /// Wetness of a soil without snow that nobody touched since the start.
    pub fn moisture(&self, began: f64, mix: &Mix) -> f64 {
        let at = 2. * began.clamp(0., 1.);
        let i = (at as usize).min(1);
        let of = |m: &[f64; 3]| m[i] + (m[i + 1] - m[i]) * (at - i as f64);
        let all: f64 = self.moist.iter().zip(mix).map(|(m, x)| x * of(m)).sum();
        all / mix.iter().sum::<f64>().max(1e-12)
    }
}

#[derive(Clone, Debug)]
struct Station {
    soil: Plot,
    rock: Plot,
    lasting: [Plot; 2],
    wet: Plot,
    /// Only on level ground.
    pond: Option<Plot>,
    tracks: [[Cover; 3]; 4],
    packs: [Cover; 7],
    now: Reading,
}

/// Snow in a plot: mass, share of water, mean temperature.
fn pack(ground: &Ground) -> [f64; 3] {
    let (mass, _) = ground.pack();
    if mass < LEAST {
        return [0., 0., ZERO];
    }
    let water: f64 = ground.snow().iter().map(|s| s.water).sum();
    let heat: f64 = ground.snow().iter().map(|s| s.mass() * s.t()).sum();
    [mass, water / mass, heat / mass]
}
/// See [`Reading::leads`]. `deep` is what a pack that lasts gained.
fn leads(was: &[f64; PACKS.len()], packs: &Packs, fell: f64, deep: f64) -> [f64; PACKS.len()] {
    let (mut now, mut more) = (*was, deep);
    for (k, snow) in packs.0.iter().enumerate().rev() {
        let own = snow[0] + snow[1] - fell;
        now[k] = if was[k] <= 0. {
            was[k] + more.min(0.)
        } else if own > GONE {
            own
        } else {
            0.
        };
        more = now[k] - was[k];
    }
    now
}
fn snow(c: Cover) -> [f64; 6] {
    [c.ice, c.liquid, c.snow_depth, c.snow_t, c.bond, c.grain]
}
impl Kind {
    /// So much snow like this, as in [`Reading::snow`].
    fn lies(&self, kg: f64) -> [f64; 6] {
        let water = kg * self.soaked;
        let t = self.t.min(ZERO);
        [kg - water, water, self.depth, t, self.bond, self.grain]
    }
    /// Counts one step. `before` is what lay there at its beginning, kg/m2, and
    /// `fell` the snow that came.
    fn counts(&mut self, plot: &Plot, before: f64, fell: f64, crossed: &Crossed, dt: f64) -> f64 {
        let [mass, soaked, t] = pack(&plot.ground);
        let froze: f64 = crossed.froze.iter().sum();
        let full = (HOLDS * WATER * plot.ground.pack().1).max(1e-9);
        let rest = Rest {
            dt,
            wet: dt * (mass * soaked / full).min(1.),
            froze,
            fresh: if mass > 0. { (fell / mass).min(1.) } else { 0. },
            t: 0.5 * (self.t + t),
        };
        (self.soaked, self.t) = (soaked, t);
        self.froze += froze;
        self.wet += rest.wet;
        if before > 0. || mass > 0. {
            self.air += crossed.vapour;
        }
        if mass <= 0. {
            self.bare += dt;
            (self.depth, self.bond, self.grain) = (0., 0., 0.);
            return mass;
        }
        self.depth = plot.ground.pack().1;
        let ice = mass * (1. - soaked);
        [self.bond, self.grain] = rest.ages([self.bond, self.grain], ice, self.depth);
        mass
    }
}

impl Station {
    fn new(lie: Lie, pond: bool, clock: f64, t: f64) -> Self {
        let lie = Lie {
            rough: ROUGH,
            ..lie
        };
        let plot = |ground: Ground| Plot::new(ground, lie, clock);
        let stack = |soil: Soil, wet: f64| Ground::soil(8, 0.02, 1.6, soil, wet, t);
        let loam = Soil::new(1.3e6, 0.9);
        let mut rock = stack(
            Soil {
                pores: 5.,
                ..Soil::new(2.0e6, 1.5)
            },
            0.,
        );
        rock.albedo = 0.15;
        let mut wet = stack(loam, 400.);
        wet.wet = Some(1.);
        let cold = t.min(ZERO - 1.);
        let lasting = LASTS.map(|kg| {
            let mut ground = stack(loam, 150.);
            let snow = Slab::at(Matter::Snow, kg / 250., kg, cold);
            ground.slabs.insert(0, snow);
            plot(ground)
        });
        let pond = pond.then(|| {
            let mut ground = stack(loam, 400.);
            let water = Slab::at(Matter::Pool, 0.3, 300., t.max(ZERO + 1.));
            ground.slabs.insert(0, water);
            ground.albedo = 0.08;
            plot(ground)
        });
        Self {
            soil: plot(stack(loam, 100.)),
            rock: plot(rock),
            lasting,
            wet: plot(wet),
            pond,
            tracks: Self::begin(),
            packs: Default::default(),
            now: Reading::default(),
        }
    }
    /// Counts from now on. Only the warmth of the ground stays.
    fn restart(&mut self) {
        let mut cold = ZERO;
        for (plot, kg) in self.lasting.iter_mut().zip(LASTS) {
            let snow = plot.ground.snow();
            let slabs = snow.len();
            cold = snow[0].t().min(ZERO - 1e-3);
            plot.ground.slabs.drain(..slabs);
            let snow = Slab::at(Matter::Snow, kg / 250., kg, cold);
            plot.ground.slabs.insert(0, snow);
        }
        for plot in [&mut self.soil, &mut self.rock] {
            let snow = plot.ground.snow().len();
            plot.ground.slabs.drain(..snow);
        }
        self.tracks = Self::begin();
        self.packs = PACKS.map(|kg| Cover {
            ice: kg,
            snow_depth: kg / LAID,
            snow_t: cold,
            room: 1e6,
            ..self.tracks[2][1]
        });
        let old = self.now;
        self.now = Reading {
            surface: old.surface,
            ice: old.ice,
            white: self.lasting[1].ground.snow_albedo,
            ..Reading::default()
        };
        self.now.moist = self.tracks.map(|t| t.map(|c| c.moisture));
        self.now.packs = Packs(self.packs.map(snow));
        self.now.leads = PACKS;
        self.now.fresh = [Kind {
            t: ZERO,
            ..Kind::default()
        }; 2];
        self.now.lasting = [Kind {
            t: cold,
            ..Kind::default()
        }; 2];
        self.now.frozen = self.frozen();
    }
    fn begin() -> [[Cover; 3]; 4] {
        std::array::from_fn(|kind| {
            BEGAN.map(|moisture| Cover {
                mix: std::array::from_fn(|k| f64::from(u8::from(k == kind))),
                moisture,
                pores: 100.,
                room: 1e6,
                // It shows the way to others, and so it must not follow itself.
                began: Began {
                    snow: -1.,
                    ..Began::default()
                },
                ..Cover::default()
            })
        })
    }
    fn frozen(&self) -> f64 {
        let slabs = &self.soil.ground.slabs[self.soil.ground.snow().len()..];
        let ice = slabs
            .iter()
            .map(|s| s.depth * s.ice / s.mass().max(1e-9))
            .sum::<f64>();
        ice.max(0.)
    }
    fn step(&mut self, page: &Page, air: &Gas) {
        let sun = self.soil.lie.sunlit(page);
        let dry = Page {
            rain: 0.,
            snow: 0.,
            ..*page
        };
        let dt = page.seconds();
        let before = self.now;
        let now = &mut self.now;
        now.clock += dt;
        now.rain += page.rain * dt;
        now.snow += page.snow * dt;
        let breeze = ROUGH.breeze(page.speed);
        now.loose += page.snow * dt / new_density(page.t_fall - ZERO, breeze);
        let lay = now.fresh[0].pack;
        for (i, plot) in [&mut self.soil, &mut self.rock].into_iter().enumerate() {
            let had = now.fresh[i].pack;
            let crossed = plot.step(page, sun, air);
            now.fresh[i].pack = now.fresh[i].counts(plot, had, page.snow * dt, &crossed, dt);
            now.surface[i] = crossed.surface;
        }
        for (i, plot) in self.lasting.iter_mut().enumerate() {
            let (had, _) = plot.ground.pack();
            let crossed = plot.step(page, sun, air);
            let has = now.lasting[i].counts(plot, had, page.snow * dt, &crossed, dt);
            now.lasting[i].pack += has - had;
            plot.lasts(LASTS[i], has);
            if i == 1 {
                now.surface[2] = crossed.surface;
                now.white = plot.ground.snow_albedo;
                // New snow and the next thaw take a crust away.
                let left = (-page.snow * dt / 5.).exp();
                now.crust = (now.crust * left + crossed.froze[0] - crossed.melt).max(0.);
            }
        }
        let crossed = self.wet.step(&dry, sun, air);
        self.wet.refills(&crossed);
        // Frost counts as snow, and dew does not freeze.
        if crossed.vapour > 0. || crossed.surface > ZERO {
            now.thirst += crossed.vapour;
        }
        let on = lay + (page.rain + page.snow) * dt - now.fresh[0].pack;
        let dries = if now.fresh[0].pack > 0. {
            0.
        } else {
            crossed.vapour
        };
        now.damp = (now.damp + (on.max(0.) - dries) / DAMP).clamp(0., 1.);
        if page.rain > 0. {
            now.rains += dt;
            (now.rained_at, now.thirst_at_rain) = (now.clock, now.thirst);
        }
        if let Some(pond) = &mut self.pond {
            let crossed = pond.step(&dry, sun, air);
            pond.refills(&crossed);
            now.surface[3] = crossed.surface;
            now.ice = pond.ground.slabs[0].ice / crate::ground::ICE;
        }
        self.now.frozen = self.frozen();
        let mut packs = self.now.packs;
        for (tracks, moist) in self.tracks.iter_mut().zip(&mut self.now.moist) {
            for (track, moist) in tracks.iter_mut().zip(moist) {
                track.pores = 100.;
                (track.water, *moist) = (0., track.moisture);
            }
        }
        for (tracks, k) in self.tracks.iter_mut().zip(0..) {
            for (track, i) in tracks.iter_mut().zip(0..) {
                track.weather(&before, &self.now);
                self.now.moist[k][i] = track.moisture;
            }
        }
        for (track, shown) in self.packs.iter_mut().zip(&mut packs.0) {
            (track.water, track.pores) = (0., 100.);
            track.weather(&before, &self.now);
            *shown = snow(*track);
        }
        self.now.packs = packs;
        let deep = self.now.lasting[1].pack - before.lasting[1].pack - page.snow * dt;
        self.now.leads = leads(&before.leads, &packs, self.now.fresh[0].pack, deep);
    }
}

impl Plot {
    /// The pack of a station stays as deep as it is, for good or bad weather.
    fn lasts(&mut self, kg: f64, has: f64) {
        let n = self.ground.snow().len();
        let more = kg - has;
        if n == 0 {
            let slab = Slab::at(Matter::Snow, kg / 300., kg, ZERO - 0.1);
            self.ground.slabs.insert(0, slab);
            return;
        }
        // Its lowest slab grows or shrinks, as much as it can.
        let slab = &mut self.ground.slabs[n - 1];
        let share = (1. + more / slab.mass()).clamp(0.5, 2.);
        for lane in [
            &mut slab.depth,
            &mut slab.water,
            &mut slab.ice,
            &mut slab.heat,
        ] {
            *lane *= share;
        }
    }
    /// Ground that never dries gets back what the air took.
    fn refills(&mut self, crossed: &Crossed) {
        let slab = &mut self.ground.slabs[0];
        let has = slab.mass();
        if has <= 0. {
            return;
        }
        let (more, water) = (crossed.vapour, slab.water / has);
        // As warm as the slab, so that only the air cools it.
        let own = crate::ground::FUSION * water
            + (slab.t() - ZERO)
                * (crate::ground::C_WATER * water + crate::ground::C_ICE * (1. - water));
        slab.water += more * water;
        slab.ice += more * (1. - water);
        slab.heat += more * own;
        if slab.matter == Matter::Pool {
            slab.depth += more / crate::ground::WATER;
        }
        slab.agree();
    }
}

/// Stations under one sky.
#[derive(Clone, Debug)]
pub struct Stations {
    air: Gas,
    /// Height of the lowest row, in storeys above the map's `y = 0`.
    floor: i32,
    rows: Vec<Vec<Station>>,
    /// Time of the planet when they began to count, and until which they did.
    began: f64,
    since: f64,
    first: Readings,
}

impl Stations {
    /// Stations for land between two heights above the map's `y = 0`. They
    /// count from the clock of the sky on. Their ground is as warm as the last
    /// two days left it.
    pub fn new(sky: &Sky, heights: [f64; 2]) -> Self {
        let mut stations = Self {
            air: sky.gas(),
            floor: storey(heights[0]),
            rows: Vec::new(),
            began: sky.clock(),
            since: sky.clock(),
            first: Readings::default(),
        };
        let top = storey(heights[1]) + 1;
        for level in stations.floor..=top {
            let row = stations.row(level, sky.past());
            stations.rows.push(row);
        }
        stations.first = stations.read();
        stations
    }
    fn row(&self, level: i32, past: &Past) -> Vec<Station> {
        let day = self.began - 2. * 86_400.;
        let height = f64::from(level) * STOREY;
        let from = past.from().max(day);
        let t = past.mean(from, self.began).map_or(ZERO, |p| p.t);
        let mut row: Vec<_> = (0..N * N)
            .map(|i| {
                let rise = [RISES[i % N], RISES[i / N]];
                let lie = Lie::slope(rise);
                Station::new(lie, rise == [0.; 2], from, t - self.air.lapse * height)
            })
            .collect();
        for page in past.read(from, self.began) {
            let page = page.up(&self.air, height);
            for s in &mut row {
                s.step(&page, &self.air);
            }
        }
        for s in &mut row {
            s.restart();
        }
        lends(&mut row);
        row
    }
    /// Takes in one more page of the diary.
    fn step(&mut self, page: &Page) {
        for (row, level) in self.rows.iter_mut().zip(self.floor..) {
            let page = page.up(&self.air, f64::from(level) * STOREY);
            for s in row.iter_mut() {
                s.step(&page, &self.air);
            }
            lends(row);
        }
    }
    /// Takes in all that the sky wrote since the last time.
    pub fn catch_up(&mut self, past: &Past) {
        let pages: Vec<_> = past.read(self.since, past.until()).collect();
        for page in pages.iter().filter(|p| p.seconds() > 1e-6) {
            self.step(page);
        }
        self.since = past.until();
    }
    /// Another sky from now on. What they counted stays.
    pub fn under(&mut self, sky: &Sky) {
        (self.air, self.since) = (sky.gas(), sky.clock());
    }
    /// Seconds of weather that they counted.
    pub fn counted(&self) -> f64 {
        self.rows[0][0].now.clock
    }
    /// When they began to count.
    pub fn first(&self) -> &Readings {
        &self.first
    }
    pub fn read(&self) -> Readings {
        let rows = self
            .rows
            .iter()
            .map(|row| std::array::from_fn(|i| row[i].now));
        Readings {
            floor: self.floor,
            rows: rows.collect(),
        }
    }
}
fn storey(height: f64) -> i32 {
    (height / STOREY).floor() as i32
}
/// The only pond of a row speaks for its slopes.
fn lends(row: &mut [Station]) {
    let level = row[N * N / 2].now;
    for s in row {
        (s.now.ice, s.now.surface[3]) = (level.ice, level.surface[3]);
    }
}

/// What the stations say at one height. The numbers of land that began with
/// snow are apart, because most land asks for none of them.
pub struct Floor(Box<[Reading; N * N]>);
impl Floor {
    /// For ground that rises so many metres for each metre towards +X and +Z.
    /// Without `packs` the snow that lay there at the start is left out.
    pub fn at(&self, rise: [f64; 2], packs: bool) -> Reading {
        let (corners, of) = corners(rise);
        Reading::blend(corners.map(|k| &self.0[k]), &Shares { of, packs })
    }
}
/// The four stations of a row that such a slope lies between, and their shares.
pub(crate) fn corners(rise: [f64; 2]) -> ([usize; 4], [f64; 4]) {
    let [(i, s), (j, t)] = rise.map(|r| {
        let r = r.clamp(RISES[0], RISES[N - 1]);
        let i = RISES.partition_point(|&k| k <= r).clamp(1, N - 1) - 1;
        (i, (r - RISES[i]) / (RISES[i + 1] - RISES[i]))
    });
    let of = [(1. - s) * (1. - t), s * (1. - t), (1. - s) * t, s * t];
    ([0, 1, N, N + 1].map(|k| j * N + i + k), of)
}

/// What all stations say at one moment. Cheap to clone.
#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Readings {
    floor: i32,
    rows: Arc<[[Reading; N * N]]>,
}
impl Readings {
    /// For ground that rises so many metres for each metre towards +X and +Z,
    /// at a height over the map's `y = 0`.
    pub fn at(&self, rise: [f64; 2], height: f64) -> Reading {
        self.floor(Self::level(height)).at(rise, true)
    }
    /// Ground within 4 m of height counts as equally high.
    pub fn level(height: f64) -> i32 {
        (height / LEVEL).round() as i32
    }
    /// All slopes at one level, for whoever asks for many places.
    pub fn floor(&self, level: i32) -> Floor {
        let ([low, high], s) = self.storeys(f64::from(level) * LEVEL);
        let (low, high) = (&self.rows[low], &self.rows[high]);
        Floor(Box::new(std::array::from_fn(|i| low[i].mix(&high[i], s))))
    }
    /// The rows below and above a height, and how far it lies from one to the other.
    fn storeys(&self, height: f64) -> ([usize; 2], f64) {
        let last = self.rows.len() - 1;
        let storeys = (height / STOREY - f64::from(self.floor)).clamp(0., last as f64);
        let below = (storeys as usize).min(last);
        ([below, (below + 1).min(last)], storeys - below as f64)
    }
    /// What a picture needs of [`Self::at`].
    pub fn tracks_at(&self, rise: [f64; 2], height: f64) -> Tracks {
        let (corners, of) = corners(rise);
        let (rows, s) = self.storeys(height);
        let at = |k: usize| &self.rows[rows[k / 4]][corners[k % 4]];
        Tracks::blend(
            std::array::from_fn(at),
            std::array::from_fn(|k| of[k % 4] * if k < 4 { 1. - s } else { s }),
        )
    }
    /// The same of every station: row by row from [`Self::lowest`] up, and in each
    /// the rises to +X of [`RISES`] for each of those to +Z.
    pub fn tracks(&self) -> impl Iterator<Item = Tracks> + '_ {
        self.rows.iter().flatten().map(Tracks::of)
    }
    /// Height of the lowest row, m above `y = 0`.
    pub fn lowest(&self) -> f64 {
        f64::from(self.floor) * STOREY
    }
    /// Whether both are one and the same, and not merely alike.
    pub fn is(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.rows, &other.rows)
    }
    /// Seconds of weather until then.
    pub fn clock(&self) -> f64 {
        self.rows.first().map_or(0., |r| r[0].clock)
    }
    /// Whether land looks another way than it did then: its snow, or how dark
    /// the wet soil is.
    pub fn shows(&self, then: &Self) -> bool {
        if self.rows.len() != then.rows.len() {
            return true;
        }
        let differs = |a: &Reading, b: &Reading| {
            let cover = |kg: f64| kg / (kg + 1.);
            let snow = |a: &[f64; 6], b: &[f64; 6]| {
                (a[2] - b[2]).abs() > 0.01 || (cover(a[0]) - cover(b[0])).abs() > 0.05
            };
            let fresh = (0..2).any(|i| snow(&a.snow(0., i as f64), &b.snow(0., i as f64)));
            let wet = |(a, b): (&[f64; 3], &[f64; 3])| (0..3).any(|i| (a[i] - b[i]).abs() > 0.04);
            fresh
                || a.packs.0.iter().zip(&b.packs.0).any(|(a, b)| snow(a, b))
                || a.moist.iter().zip(&b.moist).any(wet)
        };
        let rows = self.rows.iter().zip(then.rows.iter());
        rows.flat_map(|(a, b)| a.iter().zip(b))
            .any(|(a, b)| differs(a, b))
    }
}
