//! Clouds as volumes of air. A box over the land drifts with the wind. The air in it
//! carries heat, vapour, drops and rain. Where it rises it cools until its vapour
//! turns to drops, which warms it, so that it rises on. Where it mixes with dry air
//! around it, the drops dry up and it sinks. Nobody draws a cloud here: it is where
//! the drops are.
//!
//! What the weather at large says comes in as a [`Drive`]. Whatever blows, such as
//! the exhaust of an engine, comes in as a [`Blow`] and moves, warms and tears the
//! same air.
//!
//! # Steps
//!
//! [`Billows::step`] takes any length and splits what is longer than
//! [`Billows::LONGEST`]. Where wind is too fast for a part of that, it is carried in
//! shorter ones, see `carry.rs`.
pub mod bricks;
mod carry;
pub mod fields;
mod flock;
mod order;
mod press;
mod shape;
mod shine;
mod wakes;

pub use flock::{Flock, Gust, Kind};
pub use order::{Habit, Order};
pub use shape::Shape;
pub use wakes::{Around, Cargo, Engines, Puff, Wakes};

use crate::{
    ground::{FUSION, SUBLIME, saturated},
    planet::STANDARD_GRAVITY,
};
use carry::Flows;
use press::Press;
use rayon::prelude::*;

/// What a cell holds: wind to the east, to the north and up against that of the box,
/// m/s. Potential temperature that it would have if its drops dried up, K. Water as
/// vapour and drops together, rain, and drops alone, kg/kg. Last its air over that at
/// rest, which is 1 but for the middle of a step.
pub type Cell = [f32; 8];
pub const EAST: usize = 0;
pub const NORTH: usize = 1;
pub const UP: usize = 2;
pub const HEAT: usize = 3;
pub const WATER: usize = 4;
pub const RAIN: usize = 5;
pub const DROPS: usize = 6;
pub const MASS: usize = 7;

/// J/(kg K), dry air.
const CP: f64 = 1004.6;
const GAS: f64 = 287.04;
const GAS_VAPOUR: f64 = 461.5;
/// J/kg that vapour gives off as it turns to drops.
const VAPORISE: f64 = SUBLIME - FUSION;
/// Pa for which potential temperature is the temperature.
const SEA_LEVEL: f64 = 1e5;
/// Drops in a m3 of cloud over land, by the hundred million, and what a kg/m3 of
/// them takes out of light to the power of 2/3, 1/m.
const TAKES: f64 = 11.2;
/// Cloud that light does not notice, kg/m2: an optical depth of one.
const SEEN: f32 = 7e-3;

/// Drops grow to rain above this much water, kg/kg, at this rate, 1/s, and rain
/// gathers more on its way (Kessler 1969).
const GROWS_FROM: f32 = 5e-4;
const GROWS: f32 = 1e-3;
const GATHERS: f32 = 2.2;
/// No shower grows over land that is so dry, see [`Billows::moist`]. The weather at large
/// says where showers are, and rain from anywhere else would fall out of its blue sky.
const DRY: f32 = 0.2;
/// A cloud top loses this much heat to the sky, W/m2, within so much water, m2/kg
/// (Stevens and others 2005).
const TOP_LOSES: f32 = 70.;
const HIDES: f32 = 85.;

/// What the weather at large does to the box, by level from the ground up.
#[derive(Clone, Debug, PartialEq)]
pub struct Drive {
    /// At the ground, Pa.
    pub pressure: f64,
    /// That of the planet, m/s2.
    pub gravity: f64,
    /// Means towards which the air goes: potential temperature, K, water, kg/kg, and
    /// wind against the box, m/s.
    pub heat: Vec<f64>,
    pub water: Vec<f64>,
    pub wind: Vec<[f64; 2]>,
    /// How much more water there may be in a moist part of the land and less in a dry
    /// one, as a share, see [`Billows::moist`].
    pub swing: Vec<f64>,
    /// How much of the rain falls in showers, 0 to 1. Those keep to the moist parts.
    pub showers: f64,
    /// In so many seconds. Never with infinity.
    pub renews: f64,
    /// Heat, K m/s, and vapour, m/s, from the ground.
    pub warms: f64,
    pub wets: f64,
    /// How rough the ground is: drag over the square of the wind.
    pub drag: f64,
    /// The ground passes below the box, m/s to the east and north.
    pub ground: [f64; 2],
    /// Air that sinks from afar, m/s, and what it gains, K/s and 1/s.
    pub sinks: Vec<f64>,
    pub gains: Vec<[f64; 2]>,
    /// Whether tops of clouds lose heat to the sky.
    pub shines: bool,
}

impl Default for Drive {
    fn default() -> Self {
        Self {
            pressure: 0.,
            gravity: STANDARD_GRAVITY,
            heat: Vec::new(),
            water: Vec::new(),
            wind: Vec::new(),
            swing: Vec::new(),
            showers: 0.,
            renews: 0.,
            warms: 0.,
            wets: 0.,
            drag: 0.,
            ground: [0.; 2],
            sinks: Vec::new(),
            gains: Vec::new(),
            shines: false,
        }
    }
}

/// Something that blows on the air: the exhaust of an engine, a rotor, a burst.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Blow {
    /// Metres to the east, to the north and up from the corner of the box, or from that
    /// of any of its copies.
    pub at: [f64; 3],
    /// How far around it works, m. In here it is no less than a cell.
    pub wide: f64,
    /// N on the air to the east, to the north and up.
    pub force: [f64; 3],
    /// W, and kg/s of vapour.
    pub heat: f64,
    pub vapour: f64,
}

/// What a level of air is like at rest.
#[derive(Clone, Copy, Debug)]
struct Still {
    /// kg/m3
    density: f32,
    /// Temperature over potential temperature.
    exner: f32,
    /// K, and the vapour that air of it holds, kg/kg.
    t: f32,
    full: f32,
    /// How much more it holds with each K, as a share.
    steep: f32,
    /// hPa
    pressure: f32,
    /// K of potential temperature for a kg/kg of drops.
    warms: f32,
    /// m
    thick: f32,
    /// g over potential temperature.
    lifts: f32,
}
impl Still {
    /// kg/m2
    fn mass(&self) -> f32 {
        self.density * self.thick
    }
    /// Weather of another potential temperature, K. The air weighs as much as before.
    fn warm(&mut self, heat: f64, gravity: f64) {
        let t = heat * f64::from(self.exner);
        self.t = t as f32;
        self.full = saturated(t, 100. * f64::from(self.pressure)) as f32;
        self.steep = (VAPORISE / (GAS_VAPOUR * t * t)) as f32;
        self.lifts = (gravity / heat) as f32;
    }
    /// Drops in air of some heat and water (Sommeria and Deardorff 1977).
    fn drops(&self, heat: f32, water: f32) -> f32 {
        let warmer = heat * self.exner - self.t;
        // e^x within 0.1 % for 15 K to both sides.
        let x = (self.steep * warmer).clamp(-2., 2.) / 16.;
        let mut e = 1. + x + 0.5 * x * x;
        for _ in 0..4 {
            e *= e;
        }
        let full = self.full * e;
        let over = water - full;
        if over <= 0. {
            return 0.;
        }
        over / (1. + self.warms * self.exner * self.steep * full)
    }
}

/// What the clouds of the box are as a whole.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Whole {
    /// Share of the land under them.
    pub cover: f64,
    /// Their water over all of the land, kg/m2.
    pub water: f64,
    /// Rain that reaches the ground, kg/(m2 s).
    pub rain: f64,
    /// Between these heights lies all but a hundredth of the water, m.
    pub base: f64,
    pub top: f64,
    /// Fastest rise, m/s.
    pub rises: f64,
}

/// A box of air with its clouds.
pub struct Billows {
    shape: Shape,
    still: Vec<Still>,
    press: Press,
    air: Vec<Cell>,
    /// Room for the next state.
    next: Vec<Cell>,
    flows: Flows,
    /// Which way air is carried first.
    turn: bool,
    drive: Drive,
    /// How moist the land below is, -1 to 1.
    moist: Vec<f32>,
    /// By area: rain that falls into a level, and drops above it.
    falls: Vec<f32>,
    over: Vec<f32>,
    /// kg/(m2 s) of the last step.
    rain: f64,
}

impl Billows {
    /// Longest step that heat and wind hold together, s.
    pub const LONGEST: f64 = 20.;

    /// Air as `drive` has it, stirred a little.
    pub fn new(shape: Shape, drive: Drive) -> Self {
        let levels = shape.levels;
        assert!(drive.heat.len() == levels && drive.water.len() == levels);
        let middles = shape.middles();
        let mut still = Vec::with_capacity(levels);
        // Up from the ground, each level carries what is above it.
        let mut exner = (drive.pressure / SEA_LEVEL).powf(GAS / CP);
        let mut below = 0.;
        for k in 0..levels {
            let heat = drive.heat[k] * (1. + 0.608 * drive.water[k]);
            exner -= drive.gravity * (middles[k] - below) / (CP * heat);
            below = middles[k];
            let pressure = SEA_LEVEL * exner.powf(CP / GAS);
            let mut level = Still {
                density: (pressure / (GAS * heat * exner)) as f32,
                exner: exner as f32,
                t: 0.,
                full: 0.,
                steep: 0.,
                pressure: (0.01 * pressure) as f32,
                warms: (VAPORISE / (CP * exner)) as f32,
                thick: (shape.height(k as f64 + 1.) - shape.height(k as f64)) as f32,
                lifts: 0.,
            };
            level.warm(drive.heat[k], drive.gravity);
            still.push(level);
        }
        let density: Vec<f64> = still.iter().map(|s| f64::from(s.density)).collect();
        let area = shape.side * shape.side;
        let mut billows = Self {
            press: Press::new(&shape, &density),
            still,
            air: vec![[0.; 8]; shape.cells()],
            next: vec![[0.; 8]; shape.cells()],
            flows: Flows::new(shape.cells()),
            turn: false,
            moist: vec![0.; area],
            falls: vec![0.; area],
            over: vec![0.; area],
            rain: 0.,
            shape,
            drive,
        };
        billows.settle();
        billows
    }
    /// Everything as the drive has it.
    fn settle(&mut self) {
        let area = self.shape.side * self.shape.side;
        let (drive, still, moist) = (&self.drive, &self.still, &self.moist);
        self.air
            .par_chunks_mut(area)
            .enumerate()
            .for_each(|(k, level)| {
                let wind = drive.wind.get(k).copied().unwrap_or_default();
                let swing = drive.swing.get(k).copied().unwrap_or_default() as f32;
                // Nothing begins where all is even.
                let stirs = 0.1 * (-(k as f32) / 12.).exp();
                for (i, cell) in level.iter_mut().enumerate() {
                    let luck = dice(k * area + i) - 0.5;
                    let heat = drive.heat[k] as f32 + stirs * luck;
                    let water = drive.water[k] as f32 * (1. + swing * moist[i]);
                    let drops = still[k].drops(heat, water);
                    *cell = [
                        wind[0] as f32,
                        wind[1] as f32,
                        0.,
                        heat,
                        water,
                        0.,
                        drops,
                        1.,
                    ];
                }
            });
        self.press.level_out(&mut self.air, &mut self.flows);
    }
    pub fn shape(&self) -> &Shape {
        &self.shape
    }
    /// All cells, see [`Shape::index`].
    pub fn air(&self) -> &[Cell] {
        &self.air
    }
    /// Other weather from now on.
    pub fn drive(&mut self, drive: Drive) {
        assert!(drive.heat.len() == self.shape.levels && drive.water.len() == self.shape.levels);
        let warmer = self.still.iter_mut().zip(&drive.heat);
        warmer.for_each(|(still, heat)| still.warm(*heat, drive.gravity));
        self.drive = drive;
    }
    /// Where the land below has more moisture to give, 1, and where less, -1: one
    /// number for each column of cells.
    pub fn moist(&mut self, moist: impl IntoIterator<Item = f32>) {
        self.moist
            .iter_mut()
            .zip(moist)
            .for_each(|(to, from)| *to = from);
    }
    /// The same air in cells of another shape over the same land.
    pub fn recut(&self, shape: Shape) -> Self {
        assert!((shape.width() - self.shape.width()).abs() < 1.);
        let onto = |values: &[f64]| -> Vec<f64> {
            let middles = self.shape.middles();
            let read = |z: f64| {
                let i = middles
                    .partition_point(|m| *m < z)
                    .clamp(1, middles.len() - 1);
                let s = ((z - middles[i - 1]) / (middles[i] - middles[i - 1])).clamp(0., 1.);
                values[i - 1] + (values[i] - values[i - 1]) * s
            };
            if values.is_empty() {
                Vec::new()
            } else {
                shape.middles().into_iter().map(read).collect()
            }
        };
        let pairs = |values: &[[f64; 2]]| -> Vec<[f64; 2]> {
            let [a, b] = [0, 1].map(|c| onto(&values.iter().map(|v| v[c]).collect::<Vec<_>>()));
            a.into_iter().zip(b).map(|(a, b)| [a, b]).collect()
        };
        let drive = Drive {
            heat: onto(&self.drive.heat),
            water: onto(&self.drive.water),
            wind: pairs(&self.drive.wind),
            swing: onto(&self.drive.swing),
            sinks: onto(&self.drive.sinks),
            gains: pairs(&self.drive.gains),
            ..self.drive.clone()
        };
        let mut new = Self::new(shape, drive);
        let (side, area) = (shape.side, shape.side * shape.side);
        let scale = self.shape.side as f32 / side as f32;
        let from = |i: usize| (i as f32 + 0.5) * scale - 0.5;
        let middles = shape.middles();
        let (air, was) = (&self.air, &self.shape);
        let still = &new.still;
        new.air
            .par_chunks_mut(area)
            .enumerate()
            .for_each(|(k, level)| {
                let up = was.level(middles[k]) as f32 - 0.5;
                for (at, cell) in level.iter_mut().enumerate() {
                    let luck = dice(k * area + at) - 0.5;
                    *cell = read(air, was, [from(at % side), from(at / side), up]);
                    cell[HEAT] += 0.05 * luck * (-(k as f32) / 12.).exp();
                    cell[DROPS] = still[k].drops(cell[HEAT], cell[WATER]);
                }
            });
        for (at, moist) in new.moist.iter_mut().enumerate() {
            let [i, j] = [at % side, at / side].map(|i| (from(i).max(0.)) as usize);
            *moist = self.moist[j * was.side + i];
        }
        new.press.level_out(&mut new.air, &mut new.flows);
        new
    }

    /// Moves the air on by `dt` seconds.
    pub fn step(&mut self, dt: f64, blows: &[Blow]) {
        let parts = (dt / Self::LONGEST).ceil();
        for _ in 0..parts as usize {
            let dt = (dt / parts) as f32;
            self.carry(dt);
            self.push(dt, blows);
            self.fall(dt);
            self.lift(dt);
            self.press.level_out(&mut self.air, &mut self.flows);
        }
    }

    /// Everything goes with the wind.
    fn carry(&mut self, dt: f32) {
        self.turn = !self.turn;
        carry::carry(
            &self.shape,
            &self.still,
            &self.flows,
            dt,
            self.turn,
            &mut self.air,
            &mut self.next,
        );
    }

    /// What the ground, the weather at large and whatever blows do to the air.
    fn push(&mut self, dt: f32, blows: &[Blow]) {
        let area = self.shape.side * self.shape.side;
        let (drive, still, moist) = (&self.drive, &self.still, &self.moist);
        let levels = self.shape.levels;
        let part = if drive.renews.is_finite() {
            1. - (-f64::from(dt) / drive.renews).exp()
        } else {
            0.
        } as f32;
        // What sinks from afar brings the mean of the level above it.
        let means: Vec<[f32; 5]> = self.air.par_chunks(area).map(mean).collect();
        let middles = self.shape.middles();
        // The pattern of the land, without a mean of its own.
        let even = moist.iter().sum::<f32>() / area as f32;
        let bends = moist.iter().map(|m| (m - even).powi(2)).sum::<f32>();
        self.air
            .par_chunks_mut(area)
            .enumerate()
            .for_each(|(k, level)| {
                let mean = means[k];
                let mut adds = [0f32; 5];
                let targets = [
                    drive.wind.get(k).map(|w| w[0]),
                    drive.wind.get(k).map(|w| w[1]),
                    None,
                    Some(drive.heat[k]),
                    Some(drive.water[k]),
                ];
                for f in 0..5 {
                    if let Some(target) = targets[f] {
                        adds[f] += part * (target as f32 - mean[f]);
                    }
                }
                if let Some([heat, water]) = drive.gains.get(k) {
                    adds[HEAT] += dt * *heat as f32;
                    adds[WATER] += dt * *water as f32;
                }
                if k == 0 {
                    adds[HEAT] += dt * drive.warms as f32 / still[0].thick;
                    adds[WATER] += dt * drive.wets as f32 / still[0].thick;
                }
                if let Some(sinks) = drive.sinks.get(k).filter(|_| k + 1 < levels) {
                    let share = -dt * *sinks as f32 / (middles[k + 1] - middles[k]) as f32;
                    for f in [EAST, NORTH, HEAT, WATER] {
                        adds[f] += share * (means[k + 1][f] - mean[f]);
                    }
                }
                let swing = drive.swing.get(k).copied().unwrap_or_default() as f32;
                // As much of the pattern as is missing in the air. It would pile up else,
                // since the land goes with the box.
                let there = if swing > 0. && bends > 0. {
                    let cells = level.iter().zip(moist);
                    let sum: f32 = cells
                        .map(|(cell, moist)| (cell[WATER] - mean[WATER]) * (moist - even))
                        .sum();
                    sum / bends
                } else {
                    0.
                };
                let wetter = part * (swing * drive.water[k] as f32 - there).max(0.);
                let slows = (k == 0).then(|| {
                    let ground = drive.ground.map(|g| g as f32);
                    (ground, dt * drive.drag as f32 / still[0].thick)
                });
                for (cell, moist) in level.iter_mut().zip(moist) {
                    for f in 0..5 {
                        cell[f] += adds[f];
                    }
                    cell[WATER] = (cell[WATER] + wetter * (moist - even)).max(0.);
                    if let Some((ground, slow)) = slows {
                        let past = [cell[EAST] - ground[0], cell[NORTH] - ground[1]];
                        let left = 1. / (1. + slow * past[0].hypot(past[1]));
                        cell[EAST] = ground[0] + past[0] * left;
                        cell[NORTH] = ground[1] + past[1] * left;
                    }
                }
            });
        for blow in blows {
            self.blow(dt, blow);
        }
    }
    fn blow(&mut self, dt: f32, blow: &Blow) {
        let shape = self.shape;
        let up = shape.level(blow.at[2]) - 0.5;
        // Far above all clouds.
        if blow.at[2] > shape.top() + 3. * blow.wide {
            return;
        }
        let middle = blow.at[2].clamp(0., shape.top());
        let thick = (shape.height(up + 1.) - shape.height(up.max(0.))).max(1.);
        let across = blow.wide.max(0.7 * shape.cell);
        let tall = blow.wide.max(0.7 * thick);
        let reach = (3. * across / shape.cell).ceil() as i64;
        let near = [0, 1].map(|c| (blow.at[c] / shape.cell).floor() as i64);
        let (n, middles) = (shape.side as i64, shape.middles());
        let mut touched = Vec::new();
        let mut all = 0.;
        for (k, z) in middles.iter().enumerate() {
            let high = (z - middle) / tall;
            if high.abs() > 3. {
                continue;
            }
            for (j, i) in (-reach..=reach).flat_map(|j| (-reach..=reach).map(move |i| (j, i))) {
                let [x, y] = [(near[0] + i, 0), (near[1] + j, 1)]
                    .map(|(c, axis)| ((c as f64 + 0.5) * shape.cell - blow.at[axis]) / across);
                let far = x * x + y * y + high * high;
                if far > 9. {
                    continue;
                }
                let at = [near[0] + i, near[1] + j].map(|c| c.rem_euclid(n) as usize);
                let still = &self.still[k];
                let mass = f64::from(still.density * still.thick) * shape.cell * shape.cell;
                let share = (-0.5 * far).exp();
                all += share * mass;
                touched.push((shape.index([at[0], at[1], k]), k, share));
            }
        }
        // As much for each kg of air as its share, so that it adds up to the force.
        for (index, k, share) in touched {
            let still = &self.still[k];
            let share = share / all * f64::from(dt);
            let cell = &mut self.air[index];
            for f in 0..3 {
                cell[f] += (blow.force[f] * share) as f32;
            }
            cell[HEAT] += (blow.heat * share / (CP * f64::from(still.exner))) as f32;
            cell[WATER] += (blow.vapour * share) as f32;
        }
    }

    /// Drops, rain and the heat that cloud tops send to the sky, from the top down.
    fn fall(&mut self, dt: f32) {
        let area = self.shape.side * self.shape.side;
        let ground = self.still[0].density;
        // Large drops fall as the root of gravity, and so gather more on their way.
        let faster = (self.drive.gravity / STANDARD_GRAVITY).sqrt() as f32;
        self.falls.fill(0.);
        self.over.fill(0.);
        let (shines, showers) = (self.drive.shines, self.drive.showers as f32);
        for (level, still) in self.air.chunks_mut(area).zip(&self.still).rev() {
            let mass = still.mass();
            let thin = (ground / still.density).sqrt();
            let sky = dt * TOP_LOSES / (mass * CP as f32 * still.exner);
            let columns = self.falls.iter_mut().zip(&mut self.over).zip(&self.moist);
            for (cell, ((falls, over), moist)) in level.iter_mut().zip(columns) {
                let drops = still.drops(cell[HEAT], cell[WATER]);
                cell[DROPS] = drops;
                if drops <= 0. && cell[RAIN] <= 0. && *falls <= 0. {
                    continue;
                }
                if shines && drops > 0. {
                    let here = drops * mass;
                    let [before, after] = [*over, *over + here].map(|w| (-HIDES * w).exp());
                    cell[HEAT] -= sky * (before - after);
                    *over += here;
                }
                let mut rain = cell[RAIN];
                // What turns to rain, and back where the air is dry.
                let mut turns = GROWS * (drops - GROWS_FROM).max(0.);
                if rain > 1e-9 {
                    turns += GATHERS * faster * drops * rain.powf(0.875);
                }
                turns *= dt * (1. - showers * (-moist / DRY).clamp(0., 1.));
                turns = turns.min(drops);
                if drops <= 0. && rain > 1e-9 {
                    let wet = still.density * rain;
                    let t = cell[HEAT] * still.exner;
                    let full = still.full * (1. + still.steep * (t - still.t)).max(0.1);
                    let dry = (1. - cell[WATER] / full).max(0.);
                    // Klemp and Wilhelmson 1978, in g/cm3 and hPa.
                    let airs = 1.6 + 124.9 * faster.sqrt() * (1e-3 * wet).powf(0.2046);
                    let rate = dry * airs * (1e-3 * wet).powf(0.525)
                        / ((5.4e5 + 2.55e6 / (still.pressure * full)) * still.density * 1e-3);
                    turns = -(dt * rate).min(rain);
                }
                rain += turns;
                cell[WATER] -= turns;
                cell[HEAT] += still.warms * turns;
                cell[DROPS] = (drops - turns.max(0.)).max(0.);
                // It falls into the next level, however long the step is.
                let wet = still.density * rain;
                let speed = if wet > 1e-9 {
                    36.34 * faster * (1e-3 * wet).powf(0.1364) * thin
                } else {
                    0.
                };
                let left = (rain * mass + *falls) / (mass + still.density * speed * dt);
                *falls = left * still.density * speed * dt;
                cell[RAIN] = if left > 1e-9 { left } else { 0. };
            }
        }
        let all: f64 = self.falls.iter().map(|f| f64::from(*f)).sum();
        self.rain = all / area as f64 / f64::from(dt);
    }

    /// Warm and moist air rises among colder and drier air, drops and rain weigh.
    fn lift(&mut self, dt: f32) {
        let area = self.shape.side * self.shape.side;
        let (still, middles, top) = (&self.still, self.shape.middles(), self.shape.top());
        self.air
            .par_chunks_mut(area)
            .enumerate()
            .for_each(|(k, level)| {
                let still = &still[k];
                let light = |cell: &Cell| {
                    let drops = cell[DROPS];
                    let heat = cell[HEAT] + still.warms * drops;
                    heat * (1. + 0.608 * (cell[WATER] - drops) - drops - cell[RAIN])
                };
                let all: f64 = level.iter().map(|c| f64::from(light(c))).sum();
                let mean = (all / area as f64) as f32;
                // Waves that reach the top end there.
                let high = (middles[k] / top - 0.85).max(0.) as f32 / 0.15;
                let calms = 1. / (1. + dt * 0.02 * high * high);
                for cell in level {
                    cell[UP] = (cell[UP] + dt * still.lifts * (light(cell) - mean)) * calms;
                    cell[MASS] = 1.;
                }
            });
    }

    /// What they are as a whole.
    pub fn whole(&self) -> Whole {
        let area = self.shape.side * self.shape.side;
        let mut columns = vec![0f32; area];
        let mut levels = Vec::with_capacity(self.shape.levels);
        let mut rises = 0f32;
        for (level, still) in self.air.chunks(area).zip(&self.still) {
            let mass = still.mass();
            let mut all = 0f64;
            for (column, cell) in columns.iter_mut().zip(level) {
                *column += mass * cell[DROPS];
                all += f64::from(mass * cell[DROPS]);
                rises = rises.max(cell[UP]);
            }
            levels.push(all / area as f64);
        }
        let water: f64 = levels.iter().sum();
        let middles = self.shape.middles();
        let reaches = |share: f64| {
            let mut sum = 0.;
            let found = levels.iter().position(|l| {
                sum += l;
                sum > share * water
            });
            found.map_or(0., |k| middles[k])
        };
        Whole {
            cover: columns.iter().filter(|c| **c > SEEN).count() as f64 / area as f64,
            water,
            rain: self.rain,
            base: reaches(0.005),
            top: reaches(0.995),
            rises: f64::from(rises),
        }
    }
    /// What the drops of a cell take out of light, 1/m.
    pub fn takes(&self, cell: &Cell, level: usize) -> f32 {
        TAKES as f32 * (self.still[level].density * cell[DROPS]).powf(2. / 3.)
    }
    /// The water of a drive that fills the air at a level, kg/kg.
    pub fn full(&self, level: usize) -> f64 {
        f64::from(self.still[level].full)
    }
}

/// Means of wind, heat and water over a level.
fn mean(level: &[Cell]) -> [f32; 5] {
    let mut sum = [0f64; 5];
    for cell in level {
        for f in 0..5 {
            sum[f] += f64::from(cell[f]);
        }
    }
    sum.map(|s| (s / level.len() as f64) as f32)
}
/// A number from 0 to 1 for each number.
fn dice(i: usize) -> f32 {
    let mut h = (i as u32).wrapping_mul(0x9E37_79B9);
    h = (h ^ h >> 15).wrapping_mul(0x85EB_CA6B);
    h = (h ^ h >> 13).wrapping_mul(0xC2B2_AE35);
    (h >> 16) as f32 / 65535.
}
/// The eight cells around a place, counted in cells from the middle of the first, and
/// how far it is between them.
fn around(shape: &Shape, [x, y, z]: [f32; 3]) -> ([usize; 8], [f32; 3]) {
    let (n, wrap) = (shape.side, shape.side - 1);
    let split = |x: f32| {
        let low = x.floor();
        (low as i64 as usize & wrap, x - low)
    };
    let ((i, s), (j, t)) = (split(x), split(y));
    let z = z.clamp(0., (shape.levels - 1) as f32);
    let k = (z as usize).min(shape.levels - 2);
    let (east, north) = ((i + 1) & wrap, (j + 1) & wrap);
    let [low, high] = [k * n * n, (k + 1) * n * n];
    let (j, north) = (j * n, north * n);
    (
        [
            low + j + i,
            low + j + east,
            low + north + i,
            low + north + east,
            high + j + i,
            high + j + east,
            high + north + i,
            high + north + east,
        ],
        [s, t, z - k as f32],
    )
}
/// The air between cells.
fn read(air: &[Cell], shape: &Shape, at: [f32; 3]) -> Cell {
    let (cells, [s, t, u]) = around(shape, at);
    let flat = [(1. - s) * (1. - t), s * (1. - t), (1. - s) * t, s * t];
    let mut sum = [0f32; 8];
    for (n, cell) in cells.into_iter().enumerate() {
        let weight = flat[n & 3] * if n < 4 { 1. - u } else { u };
        let cell = &air[cell];
        for f in 0..8 {
            sum[f] += weight * cell[f];
        }
    }
    sum
}
#[cfg(test)]
mod tests;
