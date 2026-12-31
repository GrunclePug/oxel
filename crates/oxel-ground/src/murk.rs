//! What is in the water and not of it: air that was carried under, and the silt
//! and sand that wheels stir up.
//!
//! Both travel in parcels, round clouds that move with the water around them. Air
//! rises, lifts the water along and leaves at the surface. Grains sink back to the
//! bed, and a cloud that has grown as wide as the water is deep goes into the
//! suspended load of the pool. A parcel belongs to nobody else meanwhile, so no
//! grain counts twice.
//!
//! Nothing here depends on the length of a step, and without parcels and wheels in
//! the water nothing is done.
use crate::{
    CELL, Location, Medium, Particle,
    atlas::{Atlas, Key},
    debris::receiver,
    ground::mineral,
};
use oxel_hydro::{DIAMETER, GRAIN_KG_M3, bubble, grading, picked_up, sinks, speed_on_bed};
use oxel_soil::{BULK_DENSITY, throw_of_dice};
use oxel_systems::ground::Immersion;
use oxel_systems::math::{Vec3, add, cross, norm, scale, sub};
use std::f64::consts::{PI, TAU};

use oxel_systems::GRAVITY as G;
/// Water deeper than this over a contact holds all of what the lugs cut, m.
pub(crate) const COVERS_M: f64 = 0.15;
/// Least depth for a wheel cloud to mix into the pool, m.
const WETS_M: f64 = 0.02;
/// The most parcels at a time. The largest clouds go into the pool before that.
const MOST: usize = 500;

oxel_systems::params! {
    /// Underwater silt clouds, bubble plumes and smooth handoff to the water pool.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct MurkParams {
        /// Plume deviation growth per metre travelled (Fischer et al. 1979).
        pub widens: f64 = 0.076, "plume growth per metre" [0.01..=0.3, "", 0.005];
        /// Background plume spread rate in still water, m/s.
        pub spreads_mps: f64 = 0.01, "still plume spread" [0.001..=0.1, "m/s", 0.002];
        /// Interval between emitted wheel or vent parcels, s.
        pub beat_s: f64 = 0.05, "parcel cadence" [0.01..=0.25, "s", 0.005];
        /// Bubble diameter above which bubbles render individually, m.
        pub apart_m: f64 = 0.003, "discrete bubble size" [0.001..=0.015, "m", 0.0005];
        /// Share of entrained air going into the coarser bubble class.
        pub coarse_share: f64 = 0.3, "coarse bubble share" [0.05..=0.8, "", 0.05];
        /// Diameter ratio of coarse to fine bubble classes.
        pub coarse_ratio: f64 = 2.2, "coarse bubble ratio" [1.2..=5.0, "", 0.1];
        /// Trapped air volume in a submerged wheel arch, m³.
        pub pocket_m3: f64 = 0.01, "wheel arch air pocket" [0.001..=0.1, "m³", 0.002];
        /// Time constant for wheel arch air pocket release, s.
        pub pocket_s: f64 = 1.2, "wheel arch air release" [0.2..=5.0, "s", 0.1];
        /// Narrowest initial cloud deviation, m.
        pub narrow_m: f64 = 0.06, "min cloud sigma" [0.02..=0.3, "m", 0.01];
        /// Share of wheel rim speed imparted to wake water.
        pub dragged: f64 = 0.35, "wheel water drag share" [0.05..=0.9, "", 0.05];
        /// Depth fraction where a silt cloud counts as vertically mixed.
        pub mixed_depth_share: f64 = 0.4, "mixed depth ratio" [0.1..=1.0, "", 0.05];
        /// Maximum cloud deviation before mixing into the pool, m.
        pub mixed_wide_m: f64 = 1.2, "max cloud sigma" [0.3..=4.0, "m", 0.1];
        /// Maximum cloud age before mixing into the pool, s.
        pub mixed_age_s: f64 = 40., "max cloud age" [5.0..=120.0, "s", 5.0];
        /// Interval between bed deposit bookings from a settling cloud, s.
        pub deposit_s: f64 = 0.75, "bed deposit cadence" [0.1..=3.0, "s", 0.05];
        /// Interval between surfaced air foam bookings, s.
        pub foams_s: f64 = 0.1, "foam booking cadence" [0.02..=1.0, "s", 0.02];
        /// Minimum optical depth for a cloud to remain visible.
        pub seen: f64 = 0.01, "cloud visibility cutoff" [0.001..=0.1, "", 0.002];
        /// Duration over which a merging cloud transfers its contents to a neighbour, s.
        pub joins_s: f64 = 0.5, "cloud merge duration" [0.1..=2.0, "s", 0.05];
        /// Depth at which wheel bed stirring reaches full strength, m.
        pub full_stir_m: f64 = 0.3, "full stir depth" [0.05..=1.0, "m", 0.02];
        /// Share of underwater lug-cut soil suspended into clouds (Hayes & Wu 2001).
        pub clouds: f64 = 0.021, "cut soil cloud share" [0.002..=0.1, "", 0.002];
        /// Exponential time constant for a mixed cloud handing silt to the pool, s.
        pub pool_tau_s: f64 = 0.28, "pool handoff time" [0.05..=2.0, "s", 0.02];
        /// Shallowest puddle depth that holds suspended fines instead of bed deposit, m.
        pub pool_min_m: f64 = 1e-4, "min puddle suspension depth" [1e-5..=0.02, "m", 1e-4];
        /// Fraction of the mixing width where pool handoff begins ramping in.
        pub mix_start: f64 = 1.0, "mix ramp start" [0.5..=1.5, "", 0.05];
        /// Width of the mixing ramp as a fraction of the mixing threshold.
        pub mix_span: f64 = 0.5, "mix ramp span" [0.1..=1.5, "", 0.05];
        /// Cutoff radius in parcel standard deviations for deterministic Gaussian splatting.
        pub splat_sigmas: f64 = 2.2, "splat cutoff sigmas" [1.0..=3.5, "", 0.1];
        /// Maximum suspended solid volume fraction in water before excess deposits to the bed.
        pub max_solid_frac: f64 = 0.6, "max suspended solid fraction" [0.1..=0.75, "", 0.05];
    }
}

/// Smoothly partitions wheel-cut soil between airborne roost (0) and underwater murk (1)
/// across shallow water from [`WETS_M`] to [`COVERS_M`].
#[inline]
pub(crate) fn submerged(depth: f64) -> f64 {
    let t = ((depth - WETS_M) / (COVERS_M - WETS_M)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// A round cloud. All plain numbers, so that it can run elsewhere one day.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Parcel {
    origin: Location,
    at: Vec3,
    /// Speed of its water against the current, m/s.
    stir: Vec3,
    sigma: f64,
    /// Air in m³, the mean diameter of its bubbles in m and how fast they rise.
    air: f64,
    bubble: f64,
    rise: f64,
    /// Loose volumes in m³ by mineral and size, as [`oxel_hydro::Column`] has them.
    grains: [f64; 12],
    fall: f64,
    /// Share of them that lies on the bed and has not been booked there.
    down: f64,
    /// Air that has come up and is no foam yet, m³.
    risen: f64,
    id: u32,
    age: f64,
    pace: Vec3,
    widens: f64,
    /// How far its water has come.
    way: Vec3,
    /// How far the middle of what is left lies below `at`, once some has come up, m.
    dips: f64,
    /// Water over that middle, m.
    over: f64,
    /// The cloud that takes over what this one has, and the seconds until that has all.
    into: Option<(u32, f64)>,
}

/// What one wheel has done since its last parcel.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Wheel {
    origin: Location,
    at: Vec3,
    velocity: Vec3,
    axle: Vec3,
    spin: f64,
    radius: f64,
    width: f64,
    /// Time that it has been in the water in this tick, and since its last parcel, s.
    now: f64,
    since: f64,
    air: f64,
    /// Air that the roll of water in front of it has folded in, m³, and the side on
    /// which the next of it stays behind, -1 or 1 along the axle.
    rolled: f64,
    side: f64,
    /// Ground its lugs have cut loose, m³ of each mineral.
    cut: [f64; 4],
    /// Air left in the arch, and air that has left it since the last parcel, m³.
    pocket: f64,
    loose: f64,
}
impl Default for Wheel {
    fn default() -> Self {
        Self {
            origin: Location::ZERO,
            at: [0.; 3],
            velocity: [0.; 3],
            axle: [1., 0., 0.],
            spin: 0.,
            radius: 0.,
            width: 0.,
            now: 0.,
            since: 0.,
            air: 0.,
            rolled: 0.,
            side: 1.,
            cut: [0.; 4],
            pocket: 0.,
            loose: 0.,
        }
    }
}

/// Something that lets go of air under water, and what it has let go of since its
/// last parcel.
#[derive(Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Vent {
    origin: Location,
    at: Vec3,
    velocity: Vec3,
    largest: f64,
    air: f64,
    since: f64,
}

#[derive(Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Murk {
    pub params: MurkParams,
    parcels: Vec<Parcel>,
    wheels: Vec<Wheel>,
    vents: Vec<Vent>,
    serial: u32,
    /// Air let go and air that came up, m³. What lies between them is in parcels.
    breathed: f64,
    surfaced: f64,
    /// Work space of [`Murk::meet`].
    #[serde(skip)]
    rows: Vec<Row>,
    #[serde(skip)]
    meets: Vec<(f64, f64)>,
}

/// Water over a place: elevation of the bed and of the surface, and its flow.
struct Pool {
    bed: f64,
    head: f64,
    flow: Vec3,
}
impl Pool {
    fn at(map: &Atlas, p: Location) -> Self {
        let s = map.sample(p);
        Self {
            bed: s.height,
            head: s.height + s.water,
            flow: [s.flow[0], 0., s.flow[1]],
        }
    }
}

impl Parcel {
    fn new(origin: Location, at: Vec3, stir: Vec3, sigma: f64, id: u32) -> Self {
        Self {
            origin,
            at,
            stir,
            sigma,
            air: 0.,
            bubble: 0.,
            rise: 0.,
            grains: [0.; 12],
            fall: 0.,
            down: 0.,
            risen: 0.,
            id,
            age: 0.,
            pace: [0.; 3],
            widens: 0.,
            way: [0.; 3],
            dips: 0.,
            over: 0.,
            into: None,
        }
    }
    fn blow(mut self, air: f64, bubble: f64) -> Self {
        (self.air, self.bubble, self.rise) = (air, bubble, bubble::rise(bubble));
        self
    }
    /// Grains of a kind, which sink at the mean speed of what they are.
    fn load(mut self, grains: [f64; 12]) -> Self {
        self.grains = grains;
        self.fall = sinks(self.solid());
        self
    }
    fn murky(&self) -> bool {
        self.air <= 0.
    }
    /// Volume of solid matter by size, m³.
    fn solid(&self) -> [f64; 3] {
        let mut out = [0.; 3];
        for (i, v) in self.grains.iter().enumerate() {
            out[i % 3] += v * BULK_DENSITY[i / 3] / GRAIN_KG_M3;
        }
        out
    }
    /// Too thin to be seen. Large bubbles are, down to the last one.
    fn unseen(&self, params: &MurkParams) -> bool {
        let section = if self.murky() {
            let left = (1. - self.down).max(0.);
            self.solid()
                .iter()
                .zip(DIAMETER)
                .map(|(v, d)| 1.5 * v * left / d)
                .sum()
        } else {
            1.5 * self.air / self.bubble
        };
        let single =
            self.bubble >= params.apart_m && self.air > 0.5 * PI / 6. * self.bubble.powi(3);
        !single && section * self.middle() * 2.5 * self.sigma < params.seen
    }
    /// Whether a time that comes every `beat` seconds has come in the last `dt`.
    fn due(&self, beat: f64, dt: f64) -> bool {
        (self.age / beat).floor() > ((self.age - dt) / beat).floor()
    }
    /// Amount per volume in the middle for one unit in the whole cloud, 1/m³.
    fn middle(&self) -> f64 {
        TAU.powf(-1.5) * self.sigma.powi(-3)
    }
    fn gap(&self, other: &Self) -> Vec3 {
        let apart = sub(other.at, self.at);
        if self.origin == other.origin {
            return apart;
        }
        add(other.origin.relative_to(self.origin), apart)
    }
    /// What there is of it, m³ of grains or of air.
    fn holds(&self) -> f64 {
        if self.murky() {
            self.grains.iter().sum()
        } else {
            self.air
        }
    }
    /// Take a share out of it, which is at the same place.
    fn part(&mut self, share: f64) -> Self {
        let mut part = *self;
        let split = |of: &mut f64, to: &mut f64| {
            *to = *of * share;
            *of -= *to;
        };
        self.grains
            .iter_mut()
            .zip(&mut part.grains)
            .for_each(|(of, to)| split(of, to));
        split(&mut self.air, &mut part.air);
        split(&mut self.risen, &mut part.risen);
        part
    }
    /// Pool with a part of a neighbour of the same kind. Amounts, momentum and the
    /// second moment are those of the two. Its eddies stay its own.
    fn absorb(&mut self, other: &Self) {
        let (a, b) = (self.holds(), other.holds());
        let share = b / (a + b).max(f64::MIN_POSITIVE);
        let shift = self.gap(other);
        let mix = |a: Vec3, b: Vec3| add(a, scale(sub(b, a), share));
        let far: f64 = shift.iter().map(|v| v * v).sum();
        self.at = add(self.at, scale(shift, share));
        self.sigma = (self.sigma.powi(2) * (1. - share)
            + other.sigma.powi(2) * share
            + share * (1. - share) * far / 3.)
            .sqrt();
        self.stir = mix(self.stir, other.stir);
        self.pace = mix(self.pace, other.pace);
        self.age += (other.age - self.age) * share;
        self.down += (other.down - self.down) * share;
        self.fall += (other.fall - self.fall) * share;
        self.dips += (other.dips - self.dips) * share;
        self.over += (other.over - self.over) * share;
        self.air += other.air;
        self.risen += other.risen;
        if self.air > 0. {
            // The bubbles keep their surface.
            let bubble = 1. / ((1. - share) / self.bubble + share / other.bubble);
            (self.bubble, self.rise) = (bubble, bubble::rise(bubble));
        }
        for (x, y) in self.grains.iter_mut().zip(other.grains) {
            *x += y;
        }
    }
    /// The same kind of thing, close enough to look like one.
    fn joins(&self, other: &Self, reach: f64, apart_m: f64) -> bool {
        let alike = if self.murky() {
            other.murky() && (0.4..2.5).contains(&(self.fall / other.fall.max(1e-9)))
        } else {
            !other.murky()
                && (self.bubble < apart_m) == (other.bubble < apart_m)
                && (0.6..1.7).contains(&(self.bubble / other.bubble))
        };
        alike && norm(self.gap(other)) < reach * self.sigma.min(other.sigma)
    }
    /// Give a share of the grains to the bed, or to the pool above it, distributed by a
    /// deterministic normalized 2D Gaussian matching `self.sigma` so parcel-to-pool handoff
    /// preserves column-integrated optical depth without spikes or speckles.
    fn settle(&mut self, share: f64, map: &mut Atlas, pool: bool, params: &MurkParams) {
        let given = self.grains.map(|v| v * share.clamp(0., 1.));
        for (left, v) in self.grains.iter_mut().zip(given) {
            *left -= v;
        }
        if given.iter().sum::<f64>() <= 0. {
            return;
        }
        let apply = |map: &mut Atlas, t: usize, i: usize, bit: [f64; 12]| {
            let tile = &mut map.patches[t];
            let area = tile.area();
            let mut deposit = bit;
            let mut stirred = false;
            {
                let cell = &mut tile.data[i];
                if pool && cell.env.water.depth > params.pool_min_m {
                    let existing: f64 = cell.env.water.cargo[4..16].iter().sum();
                    let room_m = (params.max_solid_frac * cell.env.water.depth - existing).max(0.);
                    let want_m = bit.iter().sum::<f64>() / area;
                    let keep = if want_m > 0. {
                        (room_m / want_m).clamp(0., 1.)
                    } else {
                        0.
                    };
                    if keep > 0. {
                        cell.env.stir_in(bit.map(|v| v * keep / area));
                        stirred = true;
                    }
                    deposit = bit.map(|v| v * (1. - keep));
                }
            }
            if stirred {
                tile.stir_cell(map.serial, i);
            }
            if deposit.iter().sum::<f64>() > 0. {
                let cell = &mut tile.data[i];
                let cap_before = cell.env.pore_capacity();
                let soil = std::array::from_fn(|j| deposit[3 * j..3 * j + 3].iter().sum());
                cell.layer.deposit_moist(soil, area, [0.; 2], [0.; 3], 1.);
                cell.sync();
                cell.env.absorb_deposit_pores(cap_before);
                tile.touch_cell(map.serial, i);
            }
        };
        let center = self.origin.translated(self.at);
        let sigma = self.sigma.max(0.5 * CELL);
        let cut = params.splat_sigmas * sigma;
        let rad = ((cut / CELL).ceil() as i128).clamp(0, 24);
        let cut2 = cut * cut;
        let inv2 = 0.5 / (sigma * sigma);
        let mut cells: Vec<(usize, usize, f64)> = Vec::new();
        for oz in -rad..=rad {
            let dz = (oz as f64 + 0.5) * CELL - center.local[2];
            for ox in -rad..=rad {
                let dx = (ox as f64 + 0.5) * CELL - center.local[0];
                let r2 = dx * dx + dz * dz;
                if r2 > cut2 && (ox != 0 || oz != 0) {
                    continue;
                }
                let key = [center.cell[0] + ox, center.cell[1] + oz];
                let Some((t, i)) = map.index(key) else {
                    continue;
                };
                let w = (-r2 * inv2).exp();
                cells.push((t, i, w));
            }
        }
        if cells.is_empty() {
            let (t, i) = receiver(map, center);
            apply(map, t, i, given);
            return;
        }
        let total_w: f64 = cells.iter().map(|(_, _, w)| *w).sum();
        for &(t, i, w) in &cells {
            let frac = w / total_w;
            let bit = given.map(|v| v * frac);
            apply(map, t, i, bit);
        }
    }
    fn picture(&self, apart_m: f64) -> Particle {
        let ball = |volume: f64| (0.75 * volume / PI).cbrt() as f32;
        let single = |v: Vec3| v.map(|x| x as f32);
        let slip = [0., self.rise - self.fall, 0.];
        let shown = Particle {
            position: self.origin.translated(sub(self.at, [0., self.dips, 0.])),
            velocity: add(self.pace, slip),
            pace: single(self.pace),
            scatter: self.sigma as f32,
            widens: self.widens as f32,
            drift: single(self.way),
            within: Medium::Water {
                over: self.over as f32,
                dips: self.dips as f32,
            },
            orientation: [0., 0., 0., 1.],
            id: self.id,
            age_s: self.age as f32,
            ..Default::default()
        };
        if !self.murky() {
            return Particle {
                water: true,
                haze: self.bubble < apart_m,
                radius: ball(self.air),
                drop_diameter: self.bubble as f32,
                ..shown
            };
        }
        let solid = self.solid().map(|v| v * (1. - self.down));
        let sum: f64 = solid.iter().sum();
        let minerals: [f64; 4] =
            std::array::from_fn(|j| self.grains[3 * j..3 * j + 3].iter().sum());
        let all: f64 = minerals.iter().sum();
        // The mean over the surface of the grains, which is what one sees.
        let surface: f64 = solid.iter().zip(DIAMETER).map(|(v, d)| v / d).sum();
        Particle {
            haze: true,
            radius: ball(sum),
            drop_diameter: (sum / surface.max(f64::MIN_POSITIVE)) as f32,
            suspension: solid.map(|v| (v * self.middle()) as f32),
            mineral_area: minerals.map(|v| (v / all.max(f64::MIN_POSITIVE)) as f32),
            material: mineral(minerals),
            ..shown
        }
    }
}

/// One parcel of a kind among its neighbours, see [`Murk::meet`].
struct Row {
    at: Vec3,
    /// Square of its deviation, m².
    wide: f64,
    /// Its air or its solid matter, m³, and the share of that where it is.
    holds: f64,
    met: f64,
    i: usize,
}
/// Clouds farther apart than this many of their squared widths do not meet.
const REACH: f64 = 16.;
/// Mean over one round cloud of one unit in another, 1/m³, by the squares of their
/// distance and of both deviations together.
fn mean_of(far: f64, both: f64) -> f64 {
    (-0.5 * far / both).exp() / (TAU * both * (TAU * both).sqrt())
}

/// Share of a round cloud on this side of a plane that crosses it for each metre it
/// moves, with its middle `gap` metres before the plane. What has crossed is gone.
fn passing(gap: f64, sigma: f64) -> f64 {
    let x = gap / sigma;
    if x < -4. {
        return -x / sigma;
    }
    let bell = (-0.5 * x * x).exp() / TAU.sqrt();
    // The share that is left (Abramowitz and Stegun 26.2.17).
    let t = 1. / (1. + 0.231_641_9 * x.abs());
    let tail = bell
        * t
        * (0.319_381_53
            + t * (-0.356_563_782
                + t * (1.781_477_937 + t * (-1.821_255_978 + t * 1.330_274_429))));
    let left = if x < 0. { tail } else { 1. - tail };
    bell / left / sigma
}

/// Mean diameter in m of the bubbles that stirred fresh water holds, by the power in
/// W/kg that stirs it and the share of air in it (Calderbank 1958). They join again
/// after the lugs have cut them, so they never get finer than about a millimetre.
fn stirred(power: f64, share: f64) -> f64 {
    let cut =
        4.15 * 0.0728_f64.powf(0.6) / ((1000. * power).max(1e-9).powf(0.4) * 1000_f64.powf(0.2));
    (cut * share.sqrt() + 0.0009).min(0.02)
}

impl Murk {
    fn number(&mut self) -> u32 {
        self.serial = self.serial.wrapping_add(1);
        self.serial
    }
    fn wheel(&mut self, i: usize) -> &mut Wheel {
        if self.wheels.len() <= i {
            self.wheels.resize(i + 1, Wheel::default());
        }
        &mut self.wheels[i]
    }
    /// A wheel has turned in the water for a while and has taken this much air under.
    pub fn turned(&mut self, i: usize, origin: Location, r: &Immersion, air: f64) {
        let w = self.wheel(i);
        (w.origin, w.at, w.velocity, w.axle) = (origin, r.position, r.velocity, r.axle);
        (w.spin, w.radius, w.width) = (r.omega, r.radius, r.width);
        w.now += r.dt;
        w.air += air;
    }
    /// The water in front of it has rolled over and taken this much air under, m³.
    pub fn rolled(&mut self, i: usize, air: f64) {
        self.wheel(i).rolled += air;
    }
    /// Lugs have cut this out of a bed under water, m³ of each mineral. Returns what
    /// does not float off, stones and lumps.
    pub fn cut(&mut self, i: usize, mut soil: [f64; 4]) -> [f64; 4] {
        let clouds = self.params.clouds;
        for (sum, v) in self.wheel(i).cut.iter_mut().zip(&mut soil).skip(1) {
            let floats = clouds * *v;
            *sum += floats;
            *v -= floats;
        }
        soil
    }
    /// Partition underwater cut soil without mutating wheel storage, for deferred commit.
    pub(crate) fn cut_floats(&self, mut soil: [f64; 4]) -> ([f64; 4], [f64; 4]) {
        let clouds = self.params.clouds;
        let mut floats = [0.; 4];
        for (out, v) in floats.iter_mut().zip(&mut soil).skip(1) {
            let f = clouds * *v;
            *out = f;
            *v -= f;
        }
        (soil, floats)
    }
    /// Commit deferred underwater cut soil to wheel `i` in serial order.
    pub(crate) fn add_cut(&mut self, i: usize, floats: [f64; 4]) {
        for (sum, f) in self.wheel(i).cut.iter_mut().zip(floats).skip(1) {
            *sum += f;
        }
    }
    /// Let go of air, m³. Its largest bubbles have this diameter in m, or 0 for a
    /// plume as breaking water makes it. However short the steps are in which it
    /// comes, it leaves in parcels.
    pub fn breathe(&mut self, origin: Location, at: Vec3, velocity: Vec3, air: f64, largest: f64) {
        if air.is_nan() || air <= 0. {
            return;
        }
        let same = |v: &&mut Vent| {
            v.largest == largest && norm(sub(add(origin.relative_to(v.origin), at), v.at)) < 0.5
        };
        if let Some(v) = self.vents.iter_mut().find(same) {
            (v.origin, v.at, v.velocity) = (origin, at, velocity);
            v.air += air;
        } else {
            self.vents.push(Vent {
                origin,
                at,
                velocity,
                largest,
                air,
                since: 0.,
            });
        }
    }
    /// One parcel of it for fine bubbles, one for large ones, at least `wide` metres
    /// from their middle to one deviation.
    fn blow(
        &mut self,
        mut origin: Location,
        mut at: Vec3,
        velocity: Vec3,
        air: f64,
        largest: f64,
        wide: f64,
    ) {
        if air.is_nan() || air <= 0. {
            return;
        }
        at[1] += std::mem::take(&mut origin.local[1]);
        self.breathed += air;
        // Half air in the middle is as dense as it gets.
        let sigma = (0.5 * air.cbrt()).max(wide);
        let parts = if largest > 0. {
            let (share, larger) = (self.params.coarse_share, self.params.coarse_ratio);
            [(1. - share, largest / larger), (share, largest)]
        } else {
            let fine = bubble::share_below(self.params.apart_m);
            [
                (fine, bubble::broken(0.5 * fine)),
                (1. - fine, bubble::broken(0.5 + 0.5 * fine)),
            ]
        };
        for (part, size) in parts {
            let id = self.number();
            let size = size.min(bubble::LARGEST);
            self.parcels
                .push(Parcel::new(origin, at, velocity, sigma, id).blow(part * air, size));
        }
    }
    /// Clouds of air and silt.
    #[cfg(test)]
    pub fn len(&self) -> usize {
        self.parcels.len()
    }
    /// All loose minerals in the parcels, m³.
    pub fn minerals(&self) -> [f64; 4] {
        let mut sum = [0.; 4];
        let lanes = self
            .parcels
            .iter()
            .flat_map(|p| p.grains.into_iter().enumerate());
        for (i, v) in lanes {
            sum[i / 3] += v;
        }
        for w in &self.wheels {
            for (s, v) in sum.iter_mut().zip(w.cut) {
                *s += v;
            }
        }
        sum
    }
    #[cfg(test)]
    fn air(&self) -> f64 {
        self.parcels.iter().map(|p| p.air).sum()
    }

    pub fn step(&mut self, map: &mut Atlas, dt: f64, out: &mut Vec<Particle>) {
        let still = self.parcels.is_empty() && self.vents.is_empty();
        if still && self.wheels.iter().all(|w| w.now == 0.) {
            return;
        }
        for i in 0..self.wheels.len() {
            if self.wheels[i].now > 0. {
                self.stir(i, map);
            }
        }
        self.vent(map, dt);
        self.drift(map, dt);
        self.join(dt);
        self.thin(map);
        let apart_m = self.params.apart_m;
        out.extend(self.parcels.iter().map(|p| p.picture(apart_m)));
    }

    fn vent(&mut self, map: &Atlas, dt: f64) {
        let params = self.params;
        let mut vents = std::mem::take(&mut self.vents);
        vents.retain_mut(|v| {
            v.since += dt;
            if v.since < params.beat_s {
                return true;
            }
            let air = std::mem::take(&mut v.air);
            v.since = 0.;
            let place = v.origin.translated(v.at);
            let pool = Pool::at(map, place);
            // In the open it is gone at once.
            if pool.head - pool.bed > COVERS_M && place.local[1] < pool.head {
                self.blow(
                    v.origin,
                    v.at,
                    sub(v.velocity, pool.flow),
                    air,
                    v.largest,
                    params.narrow_m,
                );
            }
            air > 0.
        });
        self.vents = vents;
    }

    /// What a wheel does to the water around it and to the bed below.
    fn stir(&mut self, i: usize, map: &mut Atlas) {
        let params = self.params;
        let mut w = self.wheels[i];
        let dt = std::mem::take(&mut w.now);
        let place = w.origin.translated(w.at);
        let pool = Pool::at(map, place);
        let hub = place.local[1];
        let under = pool.head - hub;
        if under <= -w.radius {
            // What its lugs cut last has no water to float in.
            let grains = std::array::from_fn(|k| w.cut[k / 3] * grading(k / 3)[k % 3]);
            let id = self.number();
            Parcel::new(w.origin, w.at, [0.; 3], 0.3 * w.radius, id)
                .load(grains)
                .settle(1., map, false, &params);
            self.wheels[i] = Wheel::default();
            return;
        }
        // The arch fills with air while its rim is out of the water.
        let (full, slow) = (params.pocket_m3, params.pocket_s);
        if under < 0.7 * w.radius {
            w.pocket = full;
        } else {
            let gone = w.pocket * -(-dt / slow).exp_m1();
            w.pocket -= gone;
            w.loose += gone;
        }
        w.since += dt;
        let at = w.at;
        while w.since >= params.beat_s {
            let share = params.beat_s / w.since;
            w.since -= params.beat_s;
            // Where it was then, and not where the tick has left it.
            w.at = sub(at, scale(w.velocity, w.since));
            self.release(&mut w, share, map, &pool);
        }
        w.at = at;
        self.wheels[i] = w;
    }

    /// The roll of water in front of a tyre falls down to both sides of it, in turn,
    /// and stays behind there with its air.
    fn roll(&mut self, w: &Wheel, air: f64, map: &mut Atlas, pool: &Pool) {
        let run = sub(w.velocity, pool.flow);
        let speed = run[0].hypot(run[2]);
        let deep = pool.head - pool.bed;
        if speed <= 0. || deep <= 0. {
            return;
        }
        let ahead = [run[0] / speed, 0., run[2] / speed];
        let seed = self.number();
        let dice = |k| 0.5 + 0.5 * throw_of_dice(seed, k);
        // It bends round the tyre as a quarter of an ellipse, from the front of the
        // wetted arc to its end, as far out again as the tyre is wide.
        let half = 0.5 * w.width;
        let dip = (pool.head - w.origin.local[1] - w.at[1] + w.radius).clamp(0., w.radius);
        let reach = (dip * (2. * w.radius - dip)).sqrt();
        let out = dice(0);
        let bend = 1. - (1. - out * out).sqrt();
        let aside = scale(w.axle, w.side * 2. * half * out);
        let mut at = add(
            w.at,
            add(aside, scale(ahead, reach * (1. - bend - dice(1)))),
        );
        at[1] = pool.head - w.origin.local[1] - 0.5 * deep.min(w.radius);
        if deep < COVERS_M {
            // It is up again at once.
            foams(map, w.origin.translated(at), half, air);
            return;
        }
        // Behind such a jump the water follows it (Bélanger), as fast as leaves room
        // for what runs in.
        let froude = speed / (G * deep).sqrt();
        let higher = (0.5 * ((1. + 8. * froude * froude).sqrt() - 1.)).max(1.);
        let stir = scale(ahead, speed * (1. - 1. / higher));
        // It is about as thick as the water is deep. That a cloud of it is narrower
        // than half the tyre is an assumption.
        let narrow = self.params.narrow_m;
        self.blow(
            w.origin,
            at,
            stir,
            air,
            0.,
            (0.3 * deep).clamp(narrow, half.max(narrow)),
        );
    }

    /// One parcel each of the air and the grains that a wheel has moved.
    fn release(&mut self, w: &mut Wheel, share: f64, map: &mut Atlas, pool: &Pool) {
        let params = self.params;
        let rim = w.spin.abs() * w.radius;
        let up = [0., 1., 0.];
        let ahead = cross(w.axle, up);
        let seed = self.number();
        let dice = |k| throw_of_dice(seed, k);
        // Way around the tyre from its lowest point toward the side that rises.
        let round = |angle: f64| {
            let (s, c) = angle.sin_cos();
            let arm = add(
                scale(up, -c * w.radius),
                scale(ahead, -w.spin.signum() * s * w.radius),
            );
            let speed = scale(cross(scale(w.axle, w.spin), arm), params.dragged);
            (
                add(w.at, scale(arm, 1.1)),
                add(sub(w.velocity, pool.flow), speed),
            )
        };
        let rolled = w.rolled * share;
        w.rolled -= rolled;
        if rolled > 0. {
            self.roll(w, rolled, map, pool);
            w.side = -w.side;
        }
        // Air is up again at once where the water is hardly deeper than a cloud.
        if pool.head - pool.bed < COVERS_M {
            (w.air, w.loose) = (0., 0.);
        }
        let loose = w.loose * share;
        w.loose -= loose;
        if loose > 1e-7 {
            let top = add(w.at, [0., 0.9 * w.radius, 0.]);
            self.blow(w.origin, top, w.velocity, loose, 0.045, params.narrow_m);
        }
        let air = w.air * share;
        w.air -= air;
        if air > 0. {
            // It leaves the grooves on the way down, below and behind.
            let (at, stir) = round(0.6 + 1.2 * dice(0));
            // Eddies as large as a quarter of the wheel, with a tenth of its speed.
            let power = (0.1 * rim).powi(3) / (0.25 * w.radius);
            let filled = air / params.beat_s / (0.5 * rim.max(0.1) * w.radius * w.width);
            let side = scale(w.axle, 0.4 * w.width * dice(1));
            self.blow(
                w.origin,
                add(at, side),
                stir,
                air,
                params.coarse_ratio * stirred(power, filled.min(0.5)),
                params.narrow_m,
            );
        }
        let floor = w.at[1] + w.origin.local[1] - w.radius - pool.bed;
        let mut soil = w.cut.map(|v| v * share);
        for (left, v) in w.cut.iter_mut().zip(soil) {
            *left -= v;
        }
        // A wheel that rolls without slip still pushes water aside.
        let along: f64 = w.velocity.iter().zip(ahead).map(|(v, a)| v * a).sum();
        let speed = (w.spin * w.radius - along)
            .abs()
            .max(0.5 * norm(w.velocity));
        // The shallower the water is, the less of it a wheel moves over the bed.
        let deep = pool.head - pool.bed;
        let room = ((deep - WETS_M) / (params.full_stir_m - WETS_M)).clamp(0., 1.);
        let [sand, mud] = picked_up(speed_on_bed(speed, floor, w.radius));
        if room > 0. && sand + mud > 0. {
            // The holes in that sand are 4.8 radii long and 1.2 wheels wide, and
            // half as deep on average as in the middle.
            const SPOTS: u32 = 4;
            let area = 0.5 * 4.8 * w.radius * 1.2 * w.width / f64::from(SPOTS);
            let back = -w.spin.signum();
            for k in 0..SPOTS {
                let across = scale(w.axle, 0.6 * w.width * dice(10 + 2 * k));
                let along = scale(ahead, back * w.radius * (0.8 + 2.4 * dice(11 + 2 * k)));
                let spot = w.origin.translated(add(w.at, add(across, along)));
                let taken = dig(
                    map,
                    spot,
                    [sand, mud].map(|e| room * e * area * params.beat_s),
                );
                for (sum, v) in soil.iter_mut().zip(taken) {
                    *sum += v;
                }
            }
        }
        let lanes: [f64; 12] = std::array::from_fn(|k| soil[k / 3] * grading(k / 3)[k % 3]);
        for fine in [false, true] {
            let grains: [f64; 12] =
                std::array::from_fn(|k| if (k % 3 > 0) == fine { lanes[k] } else { 0. });
            if grains.iter().sum::<f64>() <= 1e-9 {
                // Too little for a cloud goes with the next one.
                for (k, v) in grains.into_iter().enumerate() {
                    w.cut[k / 3] += v;
                }
                continue;
            }
            let (mut at, stir) = round(0.3 + 0.5 * dice(2));
            let sigma = 0.3 * w.radius;
            at[1] = at[1].max(pool.bed - w.origin.local[1] + 0.8 * sigma);
            let id = self.number();
            let mut origin = w.origin;
            at[1] += std::mem::take(&mut origin.local[1]);
            let mut cloud = Parcel::new(origin, at, scale(stir, 0.6), sigma, id).load(grains);
            if deep <= WETS_M {
                cloud.settle(1., map, false, &params);
            } else {
                self.parcels.push(cloud);
            }
        }
    }

    /// Move everything on by `dt`.
    fn drift(&mut self, map: &mut Atlas, dt: f64) {
        let params = self.params;
        let mut meets = std::mem::take(&mut self.meets);
        self.meet(&mut meets);
        let mut surfaced = 0.;
        let mut met = meets.iter();
        self.parcels.retain_mut(|p| {
            let &(lift, alone) = met.next().unwrap_or(&(0., 1.));
            p.age += dt;
            let start = sub(p.at, [0., p.dips, 0.]);
            let place = p.origin.translated(p.at);
            let pool = Pool::at(map, place);
            let deep = pool.head - pool.bed;
            // The water it takes in slows it down as much as it widens it.
            let speed = norm(p.stir);
            let slows = alone * params.widens * speed / p.sigma;
            p.stir[1] += lift * dt;
            p.stir = scale(p.stir, 1. / (1. + slows * dt));
            p.widens = params.widens * speed + params.spreads_mps;
            p.sigma += p.widens * dt;
            let water = add(pool.flow, p.stir);
            p.way = add(p.way, scale(water, dt));
            p.at = add(p.at, scale(add(water, [0., p.rise - p.fall, 0.]), dt));
            if let Some(corners) = map.site.walls() {
                let [low, high] =
                    corners.map(|c| Location::at_cell(c[0], c[1]).relative_to(p.origin));
                for k in [0, 2] {
                    let held = p.at[k].clamp(low[k] + 0.5 * CELL, high[k] - 0.5 * CELL);
                    if held != p.at[k] {
                        (p.at[k], p.stir[k]) = (held, 0.);
                    }
                }
            }
            if deep <= WETS_M {
                surfaced += p.air;
                foams(map, place, p.sigma, p.risen + p.air);
                if p.down > 0. {
                    p.settle(p.down, map, false, &params);
                    p.down = 0.;
                }
                let coarse = p.solid()[0] > 0.;
                p.settle(1., map, !coarse, &params);
                return false;
            }
            // Water turns aside below the surface and above the bed.
            let gap = pool.head - p.at[1];
            let low = p.at[1] - pool.bed;
            let ahead = if p.stir[1] > 0. { gap } else { low };
            if ahead < p.sigma {
                let hits = p.stir[1] * (1. - (ahead / p.sigma).max(0.));
                p.stir[1] -= hits * -(-hits.abs() * dt / p.sigma).exp_m1();
                p.sigma += 0.5 * hits.abs() * dt;
            }
            if p.air > 0. {
                let up = p.rise + p.stir[1].max(0.);
                let passes = passing(gap, p.sigma);
                let gone = p.air * -(-up * passes * dt).exp_m1();
                p.air -= gone;
                surfaced += gone;
                p.risen += gone;
                p.at[1] = p.at[1].max(pool.bed + 0.01);
                p.dips = p.sigma * p.sigma * passes;
                p.over = pool.head - p.at[1] + p.dips;
                p.pace = scale(sub(sub(p.at, [0., p.dips, 0.]), start), 1. / dt);
                let ends = p.unseen(&params);
                if ends {
                    surfaced += p.air;
                    p.risen += p.air;
                }
                if ends || p.due(params.foams_s, dt) {
                    foams(map, place, p.sigma, std::mem::take(&mut p.risen));
                }
                return !ends;
            }
            // A heavy cloud does not stay as tall as it is wide. On the bed it runs out at the
            // speed of a front, and what sinks faster than eddies lift it goes down along
            // with that. Its middle then lies as low as those leave it.
            let eddies = params.widens * speed + params.spreads_mps;
            let front = (-lift * p.sigma).max(0.).sqrt() * p.fall / (p.fall + eddies);
            let near = (1. - low / p.sigma).clamp(0., 1.);
            p.at[1] -= front * near * dt;
            let sinks = p.fall + front;
            let flat = eddies / (eddies + sinks);
            let tall = p.sigma * (1. - near * (1. - flat));
            let gone = -(-sinks * passing(low, tall) * dt).exp_m1();
            p.down += (1. - p.down) * gone;
            // What would be below the bed or above the water is in the water.
            p.at[1] = p.at[1]
                .min(pool.head - 0.5 * p.sigma)
                .max(pool.bed + 0.8 * flat * p.sigma.min(0.5 * deep));
            p.over = pool.head - p.at[1];
            p.pace = scale(sub(p.at, start), 1. / dt);
            if p.due(params.deposit_s, dt) || p.down > 0.99 {
                p.settle(p.down, map, false, &params);
                p.down = 0.;
            }
            let (share, wide, old) = (
                params.mixed_depth_share,
                params.mixed_wide_m,
                params.mixed_age_s,
            );
            // Sand would hang in the pool as if something stirred all of it. It lies down here.
            let coarse = p.solid()[0] > 0.;
            let limit = (share * deep).min(wide);
            let by_width = if coarse {
                0.
            } else {
                ((p.sigma - params.mix_start * limit) / (params.mix_span * limit).max(1e-3))
                    .clamp(0., 1.)
            };
            let by_age = ((p.age - params.mix_start * old) / (params.mix_span * old).max(1e-3))
                .clamp(0., 1.);
            let ready = by_width.max(by_age);
            if ready > 0. {
                if p.down > 0. {
                    p.settle(p.down, map, false, &params);
                    p.down = 0.;
                }
                let transfer = -(-ready * dt / params.pool_tau_s).exp_m1();
                p.settle(transfer, map, !coarse, &params);
            }
            // Its sand lies down, and the rest goes into the pool.
            if p.unseen(&params) {
                if p.down > 0. {
                    p.settle(p.down, map, false, &params);
                    p.down = 0.;
                }
                p.settle(1., map, !coarse, &params);
                return false;
            }
            true
        });
        self.surfaced += surfaced;
        self.meets = meets;
    }

    /// For each parcel how fast its water speeds up, m/s², and how much faster than in
    /// a stream it slows down.
    ///
    /// Both follow from the share of air or of solid matter that it meets, from all the
    /// clouds of its kind around it: the mean of a round cloud over another one, which
    /// is that of their widths together. Air carries the water up, and grains drag it
    /// down: of what a machine stirs up from the bed of the sea, 2 to 8 % stay more than
    /// 2 m above it, and the rest runs along it as a heavy cloud (Munoz-Royo and others
    /// 2022, Science Advances 8). A stream of clouds takes in water at its sides, one
    /// alone from all around, so its speed falls with the cube of its width. The square
    /// goes from one to the other, by assumption.
    fn meet(&mut self, out: &mut Vec<(f64, f64)>) {
        out.clear();
        out.resize(self.parcels.len(), (0., 1.));
        let Some(base) = self.parcels.first().map(|p| p.origin) else {
            return;
        };
        let mut rows = std::mem::take(&mut self.rows);
        for (airy, lift) in [(true, G), (false, G * (1. - GRAIN_KG_M3 / 1000.))] {
            rows.clear();
            rows.extend(
                self.parcels
                    .iter()
                    .enumerate()
                    .filter(|(_, p)| p.murky() != airy)
                    .map(|(i, p)| {
                        let at = if p.origin == base {
                            p.at
                        } else {
                            add(p.origin.relative_to(base), p.at)
                        };
                        let holds = if airy { p.air } else { p.solid().iter().sum() };
                        Row {
                            at,
                            wide: p.sigma * p.sigma,
                            holds,
                            met: 0.,
                            i,
                        }
                    }),
            );
            // Along the way that they are strewn, so that each finds its neighbours next to
            // it. Those out of reach of each other are never compared.
            let long = [0, 2].map(|k| {
                let ends = rows.iter().fold([f64::MAX, f64::MIN], |[a, b], r| {
                    [a.min(r.at[k]), b.max(r.at[k])]
                });
                ends[1] - ends[0]
            });
            let k = if long[0] > long[1] { 0 } else { 2 };
            rows.sort_unstable_by(|a, b| a.at[k].total_cmp(&b.at[k]).then(a.i.cmp(&b.i)));
            let widest = rows.iter().map(|r| r.wide).fold(0., f64::max);
            for a in 0..rows.len() {
                let (left, right) = rows.split_at_mut(a + 1);
                let p = &mut left[a];
                p.met += p.holds * mean_of(0., 2. * p.wide);
                let reach = REACH * (p.wide + widest);
                for q in right {
                    let along = q.at[k] - p.at[k];
                    if along * along > reach {
                        break;
                    }
                    let far: f64 = sub(q.at, p.at).iter().map(|v| v * v).sum();
                    let both = p.wide + q.wide;
                    if far < REACH * both {
                        let share = mean_of(far, both);
                        p.met += q.holds * share;
                        q.met += p.holds * share;
                    }
                }
            }
            for r in &rows {
                let own = r.holds * mean_of(0., 2. * r.wide) / r.met.max(f64::MIN_POSITIVE);
                out[r.i] = (lift * r.met.min(0.5), 1. + 2. * own * own);
            }
        }
        self.rows = rows;
    }

    /// Neighbours that have grown into each other go on as one: the lighter gives all it
    /// has to the other, bit by bit. Each looks around eight times a second.
    fn join(&mut self, dt: f64) {
        const LOOKS_S: f64 = 0.125;
        let mut i = 0;
        while i < self.parcels.len() {
            let gives = self.parcels[i]
                .into
                .map(|(id, left)| (self.parcels.iter().position(|q| q.id == id), id, left));
            match gives {
                Some((Some(k), id, left)) => {
                    let share = (dt / left).min(1.);
                    let part = self.parcels[i].part(share);
                    self.parcels[k].absorb(&part);
                    if share >= 1. {
                        self.parcels.remove(i);
                        continue;
                    }
                    self.parcels[i].into = Some((id, left - dt));
                }
                // The other has ended, and this one goes on by itself.
                Some((None, ..)) => self.parcels[i].into = None,
                None => {}
            }
            i += 1;
        }
        let (apart_m, joins_s) = (self.params.apart_m, self.params.joins_s);
        for i in 0..self.parcels.len() {
            let p = self.parcels[i];
            if p.into.is_some() || !p.due(LOOKS_S, dt) {
                continue;
            }
            let reach = (0.5 + 0.1 * p.age).min(1.2);
            let Some(k) = (0..i).rev().find(|&k| {
                self.parcels[k].into.is_none() && self.parcels[k].joins(&p, reach, apart_m)
            }) else {
                continue;
            };
            let [gives, takes] = if p.holds() > self.parcels[k].holds() {
                [k, i]
            } else {
                [i, k]
            };
            self.parcels[gives].into = Some((self.parcels[takes].id, joins_s));
        }
    }

    /// Keep the number of parcels in bounds: the widest clouds are the ones that
    /// nobody misses.
    fn thin(&mut self, map: &mut Atlas) {
        let Some(over) = self.parcels.len().checked_sub(MOST).filter(|&n| n > 0) else {
            return;
        };
        let mut wide: Vec<_> = (0..self.parcels.len()).collect();
        wide.sort_by(|&a, &b| {
            self.parcels[b]
                .sigma
                .total_cmp(&self.parcels[a].sigma)
                .then(a.cmp(&b))
        });
        wide.truncate(over);
        wide.sort_unstable();
        let params = self.params;
        for i in wide.into_iter().rev() {
            let mut p = self.parcels.remove(i);
            self.surfaced += p.air;
            foams(map, p.origin.translated(p.at), p.sigma, p.risen + p.air);
            if p.down > 0. {
                p.settle(p.down, map, false, &params);
                p.down = 0.;
            }
            let coarse = p.solid()[0] > 0.;
            p.settle(1., map, !coarse, &params);
        }
    }
}

/// Air has come up here, m³, from a cloud so many metres wide in one deviation. It
/// lies on the water as foam and leaves the books of the clouds. What the deep only
/// lends to those who throw it (see [`crate::jet::LENDS`]) gets none, which would
/// keep a street of tiles awake behind a boat.
fn foams(map: &mut Atlas, at: Location, sigma: f64, air: f64) {
    if air <= 0. {
        return;
    }
    // A bell curve on five points along each side.
    const BELL: [f64; 5] = [0.065, 0.244, 0.382, 0.244, 0.065];
    for (i, x) in BELL.into_iter().enumerate() {
        for (k, z) in BELL.into_iter().enumerate() {
            let [dx, dz] = [i, k].map(|n| (n as f64 - 2.) * 0.9 * sigma);
            let Some((t, c)) = map.index(at.translated([dx, 0., dz]).cell) else {
                continue;
            };
            let tile = &mut map.patches[t];
            let more = air * x * z / tile.area();
            let water = &mut tile.data[c].env.water;
            if water.depth <= 0. || water.depth >= crate::jet::LENDS {
                continue;
            }
            water.cargo[0] = (water.cargo[0] + more).min(water.depth);
            // Bubbles ride the current. They add neither water nor
            // momentum, so need no fine wave front around this tile.
            if map.water.detail != crate::WaterDetail::Off
                && water.cargo[0] > crate::dynamics::FROTH
            {
                map.replan |= tile.rouse();
            }
            tile.touch_cell(map.serial, c);
        }
    }
}

/// Take these masses in kg of sand and of dirt with mud out of the bed under a place.
/// Returns loose volumes in m³ of each mineral.
fn dig(map: &mut Atlas, at: Location, [sand, mud]: [f64; 2]) -> [f64; 4] {
    let key: Key = at.cell;
    let Some((t, i)) = map.index(key) else {
        return [0.; 4];
    };
    let tile = &mut map.patches[t];
    let area = tile.area();
    let cell = &mut tile.data[i];
    let depth = cell.layer.depth();
    if depth <= 0. || cell.env.snow_depth > 0. || cell.asphalt > 0.5 || cell.env.water.depth <= 0. {
        return [0.; 4];
    }
    let soil = cell.layer.soil;
    let part = |j: usize| soil[j] / soil.iter().sum::<f64>().max(f64::MIN_POSITIVE);
    let want = [0., sand, mud, mud];
    let taken: [f64; 4] =
        std::array::from_fn(|j| (part(j) * want[j] / BULK_DENSITY[j]).min(0.25 * soil[j] * area));
    if taken.iter().sum::<f64>() <= 0. {
        return taken;
    }
    cell.layer.lose(taken.map(|v| v / area));
    let mut wet = tile.wet;
    crate::edit::expel_excess_pores(cell, &mut wet);
    tile.wet = wet;
    tile.touch_cell(map.serial, i);
    tile.disturb(i);
    map.replan |= tile.awake <= 0.;
    tile.awake = tile.awake.max(1.);
    taken
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain};

    /// A pool 3 m deep over half a metre of mud and sand, 5 m wide.
    fn pool() -> Domain {
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.2, 0.1, 0.2],
            moisture: 1.,
            water_level: Some(3.5),
            ..Column::default()
        };
        Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]])
    }
    fn turning(at: f64, spin: f64, dt: f64) -> Immersion {
        Immersion {
            wheel: Some(0),
            position: [0., at, 0.],
            axle: [1., 0., 0.],
            omega: spin,
            radius: 0.44,
            width: 0.34,
            dt,
            ..Default::default()
        }
    }

    #[test]
    fn restart_keeps_both_rising_bubbles_and_air_waiting_to_leave() {
        let mut live = pool();
        let mut back = pool();
        let beat = live.bed.murk.params.beat_s;
        for dt in [beat, beat / 2.] {
            live.bed
                .murk
                .breathe(Location::ZERO, [0., 1., 0.], [0.; 3], 1e-4, 0.002);
            live.bed.murk.step(&mut live.bed.map, dt, &mut Vec::new());
        }
        assert!(live.bed.murk.air() > 0. && live.bed.murk.vents[0].air > 0.);
        let saved = postcard::to_allocvec(&live.bed.murk).unwrap();
        back.bed.murk = postcard::from_bytes(&saved).unwrap();
        for world in [&mut live, &mut back] {
            world
                .bed
                .murk
                .step(&mut world.bed.map, beat / 2., &mut Vec::new());
        }
        assert!(back.bed.murk.breathed > 1e-4);
        assert!(
            postcard::to_allocvec(&live.bed.murk).unwrap()
                == postcard::to_allocvec(&back.bed.murk).unwrap()
        );
    }

    #[test]
    fn all_air_comes_up_and_all_silt_comes_down() {
        let mut world = pool();
        let start = world.inventory().minerals_m3;
        let dt = 1. / 60.;
        let mut murkiest = 0_f64;
        for tick in 0..2700 {
            if tick < 60 {
                let r = turning(1.0, 20., dt);
                let origin = world.bed.origin;
                world.bed.murk.turned(0, origin, &r, 0.01 * dt);
            }
            world.step_empty(dt, Location::ZERO);
            let murk = &world.bed.murk;
            assert!((murk.breathed - murk.surfaced - murk.air()).abs() < 1e-12);
            murkiest = murkiest.max(murk.minerals().iter().sum());
        }
        let murk = &world.bed.murk;
        assert!(
            (0.0099..0.021).contains(&murk.breathed),
            "{}",
            murk.breathed
        );
        assert!(
            murk.air() < 1e-3 * murk.breathed,
            "{} m³ still under",
            murk.air()
        );
        assert!(murkiest > 1e-4, "{murkiest} m³ stirred up");
        let end = world.inventory().minerals_m3;
        for (a, b) in start.iter().zip(end) {
            assert!((a - b).abs() < 1e-9, "{start:?} {end:?}");
        }
    }

    /// A wheel that turns in a puddle of 6 cm makes it brown, as much at every rate, and three
    /// minutes later one sees the bottom again. No grain gets lost.
    #[test]
    fn a_wheel_makes_a_puddle_brown_and_it_clears() {
        const DEEP: f64 = 0.06;
        let brown_at_each_rate = [15., 60., 240.].map(|rate| {
            let puddle = |_: [f64; 2]| Column {
                soil: [0., 0., 0.25, 0.25],
                moisture: 1.,
                water_level: Some(DEEP),
                ..Column::default()
            };
            let mut world = Domain::new_box(puddle, [[-1.5, -1.5], [1.5, 1.5]]);
            let start = world.inventory().minerals_m3;
            // Mean and peak fine concentration, peak of all sizes (g/l), and clay mass (kg).
            let murky = |world: &Domain| {
                let cells = world.bed.map.patches.iter();
                let sums = cells.flat_map(|t| t.data.iter().map(|c| (t.area(), &c.env.water)));
                let [fine, water, fine_peak, peak, clay] = sums.fold(
                    [0.; 5],
                    |[fine, water, fine_peak, peak, clay], (area, w)| {
                        let [sand, silt, clay_here] = [0, 1, 2].map(|size| {
                            w.cargo[4 + size..]
                                .iter()
                                .step_by(3)
                                .zip(BULK_DENSITY)
                                .map(|(load, density)| load * density)
                                .sum::<f64>()
                        });
                        let load = silt + clay_here;
                        let local = |mass| if w.depth > WETS_M { mass / w.depth } else { 0. };
                        [
                            fine + area * load,
                            water + area * w.depth,
                            f64::max(fine_peak, local(load)),
                            f64::max(peak, local(sand + load)),
                            clay + area * clay_here,
                        ]
                    },
                );
                [fine / water, fine_peak, peak, clay]
            };
            let mut after = |seconds: f64, rate: f64, turns: bool| {
                for _ in 0..(seconds * rate) as usize {
                    if turns {
                        let origin = world.bed.origin;
                        let r = turning(0.44, 20., 1. / rate);
                        world.bed.murk.turned(0, origin, &r, 0.);
                    }
                    world.step_empty(1. / rate, Location::ZERO);
                }
                murky(&world)
            };
            let [brown, fine_peak, peak, clay] = after(2., rate, true);
            let [left, _, clear, clay_left] = after(180., rate.min(60.), false);
            // Water 6 cm deep hides the bottom from some 0.1 g/l on.
            assert!(fine_peak > 0.2, "{fine_peak} g/l at {rate} steps");
            assert!(peak < 20., "{peak} g/l at {rate} steps");
            assert!(clear < 0.1, "{clear} g/l at {rate} steps");
            assert!(
                left < (0.1 * brown).min(0.1),
                "{left} of {brown} g/l at {rate} steps"
            );
            assert!(clay_left < 0.1 * clay, "{clay_left} of {clay} kg of clay");
            let end = world.inventory().minerals_m3;
            for (a, b) in start.iter().zip(end) {
                assert!((a - b).abs() < 1e-9, "{start:?} {end:?}");
            }
            brown
        });
        let [low, high] = [f64::min, f64::max].map(|f| {
            brown_at_each_rate
                .into_iter()
                .fold(brown_at_each_rate[0], f)
        });
        assert!(
            high < 1.3 * low,
            "{brown_at_each_rate:?} g/l at 15, 60 and 240 steps"
        );
    }

    /// A tyre rolls through a ford with the same air in its roll at every rate. The air
    /// is beside the tyre and behind it, never before it, and all of it ends as foam.
    #[test]
    fn the_air_of_the_roll_trails_behind_the_tyre_at_every_rate() {
        let (speed, seconds) = (3., 1.);
        let mut under = Vec::new();
        for rate in [15., 60., 240.] {
            let ford = |_: [f64; 2]| Column {
                soil: [0., 0.5, 0., 0.],
                moisture: 1.,
                water_level: Some(1.),
                ..Column::default()
            };
            let mut world = Domain::new_box(ford, [[-2.5, -2.5], [2.5, 2.5]]);
            let dt = 1. / rate;
            let mut front = 0.;
            for tick in 1..=(seconds * rate) as usize {
                front = -1.5 + speed * dt * tick as f64;
                let r = Immersion {
                    position: [0., 0.94, front],
                    velocity: [0., 0., speed],
                    ..turning(0.94, speed / 0.44, dt)
                };
                let origin = world.bed.origin;
                world.bed.murk.turned(0, origin, &r, 0.);
                world.bed.murk.rolled(0, 0.01 * dt);
                world.step_empty(dt, Location::ZERO);
            }
            let murk = &world.bed.murk;
            let air: Vec<(Vec3, &Parcel)> = murk
                .parcels
                .iter()
                .filter(|p| p.air > 0.)
                .map(|p| {
                    (
                        p.origin
                            .translated(sub(p.at, [0., p.dips, 0.]))
                            .relative_to(Location::ZERO),
                        p,
                    )
                })
                .collect();
            assert!(!air.is_empty());
            for (at, p) in &air {
                assert!(
                    at[2] < front + 0.44 + 0.05,
                    "air {} m before the hub",
                    at[2] - front
                );
                assert!(at[1] < 1. && at[1] > 0.5, "air at {} m", at[1]);
                assert!(p.sigma < 0.4, "a cloud of {} m", p.sigma);
            }
            assert!(
                (0.0085..0.0101).contains(&murk.breathed),
                "{} m³ of a hundredth",
                murk.breathed
            );
            under.push(murk.air());
            for _ in 0..(6. * rate) as usize {
                world.step_empty(dt, Location::ZERO);
            }
            assert!(
                world.bed.murk.air() < 1e-6,
                "{} m³ still under",
                world.bed.murk.air()
            );
        }
        let most = under.iter().copied().fold(0., f64::max);
        assert!(
            under.iter().all(|a| *a > 0.75 * most),
            "air under water after the drive, at 15, 60 and 240 steps: {under:?} m³"
        );
    }

    #[test]
    fn a_pipe_bubbles_only_under_water_and_the_same_in_short_steps() {
        let mut parcels = 0;
        for steps in [1, 8] {
            let mut world = pool();
            for _ in 0..60 {
                let origin = world.bed.origin;
                for _ in 0..steps {
                    let air = 1e-4 / f64::from(steps);
                    world
                        .bed
                        .murk
                        .breathe(origin, [0., 1., 0.], [0.; 3], air, 0.);
                    world
                        .bed
                        .murk
                        .breathe(origin, [1., 4., 0.], [0.; 3], air, 0.);
                }
                world.step_empty(1. / 60., Location::ZERO);
            }
            let murk = &world.bed.murk;
            assert!((murk.breathed - 6e-3).abs() < 1e-9, "{} m³", murk.breathed);
            assert!(steps == 1 || murk.serial == parcels);
            parcels = murk.serial;
        }
    }

    #[test]
    fn a_wheel_leaves_what_it_cut_where_it_leaves_the_water() {
        let mut world = pool();
        let origin = world.bed.origin;
        let dt = 1. / 60.;
        let cut = [0., 1e-5, 2e-5, 3e-5];
        world.bed.murk.turned(0, origin, &turning(1.0, 5., dt), 0.);
        world.bed.murk.cut(0, cut);
        let start = world.inventory().minerals_m3;
        world.bed.murk.turned(0, origin, &turning(5.0, 5., dt), 0.);
        world.step_empty(dt, Location::ZERO);
        assert_eq!(world.bed.murk.minerals(), [0.; 4]);
        for (a, b) in start.iter().zip(world.inventory().minerals_m3) {
            assert!((a - b).abs() < 1e-12, "{start:?} {b}");
        }
    }

    /// Lugs that dig under water leave nearly all of it on the bed. A pickup that drove
    /// through 20 cm of water for five seconds had 370 litres of mud afloat behind it.
    #[test]
    fn most_of_what_lugs_cut_under_water_stays_on_the_bed() {
        let mut murk = Murk::default();
        let cut = [1e-3, 2e-3, 3e-3, 4e-3];
        let back = murk.cut(0, cut);
        for ((all, back), floats) in cut.iter().zip(back).zip(murk.minerals()) {
            assert!((back + floats - all).abs() < 1e-15);
            assert!(floats < 0.05 * all, "{floats} of {all} m³ floats");
        }
    }

    #[test]
    fn still_water_costs_nothing() {
        let mut world = pool();
        world.step_empty(1. / 60., Location::ZERO);
        assert!(world.bed.murk.wheels.is_empty() && world.particles().is_empty());
    }

    #[test]
    fn each_cloud_meets_all_that_reach_it() {
        let mut murk = Murk::default();
        for id in 0..200 {
            let dice = |k| throw_of_dice(id, k);
            let at = [4. * dice(0), 0.5 * dice(1), 3. * dice(2)];
            // Some count from another place, as after a long drive.
            let origin = if id % 3 == 0 {
                Location::new(700., 0.25, -300.)
            } else {
                Location::new(698., 0., -300.)
            };
            let cloud = Parcel::new(origin, at, [0.; 3], 0.2 + 0.15 * dice(3), id);
            murk.parcels.push(cloud.blow(1e-3 * (1.1 + dice(4)), 0.003));
        }
        let mut met = Vec::new();
        murk.meet(&mut met);
        for (p, (lift, alone)) in murk.parcels.iter().zip(met) {
            let both = |q: &Parcel| p.sigma * p.sigma + q.sigma * q.sigma;
            let share = |q: &Parcel| {
                let t = 0.5 * p.gap(q).iter().map(|v| v * v).sum::<f64>() / both(q);
                if t < 8. {
                    q.air * (TAU * both(q)).powf(-1.5) * (-t).exp()
                } else {
                    0.
                }
            };
            let all: f64 = murk.parcels.iter().map(share).sum();
            assert!(
                (lift / (G * all) - 1.).abs() < 1e-9,
                "{lift} and not {}",
                G * all
            );
            let own = share(p) / all;
            assert!((alone - 1. - 2. * own * own).abs() < 1e-9);
        }
    }

    #[test]
    fn surfaced_air_does_not_launch_a_wave() {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            height: -1.,
            water_level: Some(0.),
            ..Column::default()
        });
        let map = &mut world.bed.map;
        let k = map.ensure([0, 0], 2);
        let at = map.patches[k].point(5);
        let area = map.patches[k].area();
        let before = map.patches[k].data[5].env.water;
        foams(map, at, 0., 1e-10);
        assert_eq!(map.patches[k].awake, 0.);
        foams(map, at, 0., 1e-3);
        let t = &map.patches[k];
        assert!(t.awake > 0. && t.wake.is_none());
        let after = t.data[5].env.water;
        assert!((after.cargo[0] * area - (1e-3 + 1e-10)).abs() < 1e-14);
        assert_eq!(
            [before.depth, before.vx, before.vz],
            [after.depth, after.vx, after.vz]
        );
    }

    #[test]
    fn a_cloud_of_air_ends_once_nobody_sees_it_and_becomes_foam() {
        // Water that is deep enough to be lent gets no foam, see `foams`.
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.5, 0., 0.],
            moisture: 1.,
            water_level: Some(1.5),
            ..Column::default()
        };
        let mut world = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
        let foam = |world: &Domain| -> f64 {
            let tiles = world.bed.map.patches.iter();
            tiles
                .map(|t| t.data.iter().map(|c| c.env.water.cargo[0]).sum::<f64>() * t.area())
                .sum()
        };
        world
            .bed
            .murk
            .breathe(Location::ZERO, [0., 1., 0.], [0.; 3], 2e-3, 0.);
        let mut most: f64 = 0.;
        for _ in 0..600 {
            world.step_empty(1. / 60., Location::ZERO);
            most = most.max(foam(&world));
        }
        let murk = &world.bed.murk;
        assert!(
            murk.parcels.is_empty(),
            "{} clouds with {} m³ of air",
            murk.parcels.len(),
            murk.air()
        );
        assert!(
            (murk.breathed - murk.surfaced).abs() < 1e-12,
            "{} of {} m³",
            murk.surfaced,
            murk.breathed
        );
        assert!(most > 0.2 * murk.breathed, "{most} m³ of foam");
    }

    /// What wheels cut out of a beach runs along the bed within seconds and is ground
    /// again soon after, and what is fine hangs on.
    #[test]
    fn sand_lies_down_soon_and_clay_stays_up() {
        let after =
            |part: usize, seconds: usize| {
                let bed = |_: [f64; 2]| Column {
                    soil: [0., 0.5, 0., 0.],
                    moisture: 1.,
                    water_level: Some(1.2),
                    ..Column::default()
                };
                let mut world = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
                // 2.4 kg in each of six clouds behind a wheel, as they come out from under it.
                let mut grains = [0.; 12];
                grains[3 + part] = 2.4 / BULK_DENSITY[1];
                for id in 0..6 {
                    let at = [0., 0.3, -0.6 + 0.2 * f64::from(id)];
                    world.bed.murk.parcels.push(
                        Parcel::new(Location::ZERO, at, [0., 0.4, -1.], 0.14, id).load(grains),
                    );
                }
                let start = world.inventory().minerals_m3;
                let all: f64 = world.bed.murk.minerals().iter().sum();
                (0..60 * seconds).for_each(|_| world.step_empty(1. / 60., Location::ZERO));
                for (a, b) in start.iter().zip(world.inventory().minerals_m3) {
                    assert!((a - b).abs() < 1e-9, "{a} m³ and then {b}");
                }
                let murk = &world.bed.murk;
                let left: f64 = murk.minerals().iter().sum();
                let height =
                    |p: &Parcel| p.grains.iter().sum::<f64>() * p.origin.translated(p.at).local[1];
                (
                    left / all,
                    murk.parcels.iter().map(height).sum::<f64>() / left,
                )
            };
        let (left, height) = after(0, 6);
        assert!(
            height < 0.25,
            "{left} of the sand {height} m over the bed after 6 s"
        );
        let (left, _) = after(0, 12);
        assert!(left < 0.35, "{left} of the sand is still up after 12 s");
        let (left, height) = after(2, 6);
        assert!(
            left > 0.95 && height > 0.3,
            "{left} of the clay {height} m over the bed after 6 s"
        );
    }

    /// Clouds become one in front of the eye, so nothing of them may jump: neither how
    /// much there is at a place nor where its eddies are drawn.
    #[test]
    fn clouds_join_without_a_jump() {
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.5, 0., 0.],
            moisture: 1.,
            water_level: Some(3.),
            ..Column::default()
        };
        let mut world = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
        let mut grains = [0.; 12];
        grains[5] = 1e-4;
        for id in 0..6 {
            let mut p = Parcel::new(
                Location::ZERO,
                [0.1 * f64::from(id), 1.5, 0.],
                [0.; 3],
                0.3,
                id,
            )
            .load(grains.map(|v| v * f64::from(1 + id % 3)));
            p.way = [f64::from(id), 0., 0.];
            world.bed.murk.parcels.push(p);
        }
        let there = |world: &Domain| {
            let of = |x: f64| {
                let far = |p: &Parcel| {
                    norm(sub(
                        p.origin.translated(p.at).relative_to(Location::ZERO),
                        [x, 1.5, 0.],
                    ))
                };
                world
                    .bed
                    .murk
                    .parcels
                    .iter()
                    .map(|p| p.holds() * p.middle() * (-0.5 * (far(p) / p.sigma).powi(2)).exp())
                    .sum::<f64>()
            };
            [-0.4, 0., 0.25, 0.5, 0.9].map(of)
        };
        let ways = |world: &Domain| {
            world
                .bed
                .murk
                .parcels
                .iter()
                .map(|p| (p.id, p.way))
                .collect::<Vec<_>>()
        };
        let first = world.bed.murk.minerals()[1];
        for tick in 0..180 {
            let (was, came) = (there(&world), ways(&world));
            world.step_empty(1. / 60., Location::ZERO);
            let most = was.iter().fold(0., |a: f64, b| a.max(*b));
            for (a, b) in was.iter().zip(there(&world)) {
                assert!(
                    (b - a).abs() < 0.03 * most,
                    "{a} and then {b} of {most} in tick {tick}"
                );
            }
            for (id, way) in ways(&world) {
                let last = came.iter().find(|w| w.0 == id).expect("no new cloud").1;
                assert!(
                    norm(sub(way, last)) < 0.05,
                    "the eddies of {id} jump from {last:?} to {way:?}"
                );
            }
        }
        let murk = &world.bed.murk;
        assert!(
            murk.parcels.len() < 3,
            "{} clouds are left",
            murk.parcels.len()
        );
        assert!((murk.minerals()[1] / first - 1.).abs() < 0.02);
    }
    #[test]
    fn clouds_that_join_lose_nothing_at_any_rate() {
        for rate in [15., 60., 240.] {
            let mut murk = Murk::default();
            for id in 0..14 {
                let p = Parcel::new(
                    Location::ZERO,
                    [0.05 * f64::from(id / 2), 1.5, 0.],
                    [0.; 3],
                    0.3,
                    id,
                );
                let much = 1e-4 * f64::from(1 + id * 5 % 14);
                murk.parcels.push(if id % 2 == 0 {
                    p.load([0., 0., 0., much, 0., much, 0., 0., 0., 0., 2. * much, 0.])
                } else {
                    Parcel {
                        risen: 0.2 * much,
                        ..p.blow(much, 2e-3)
                    }
                });
            }
            let holds = |murk: &Murk| {
                let sum = |of: &dyn Fn(&Parcel) -> f64| murk.parcels.iter().map(of).sum::<f64>();
                [
                    sum(&|p| p.air),
                    sum(&|p| p.risen),
                    sum(&|p| p.grains[3]),
                    sum(&|p| p.grains[5]),
                    sum(&|p| p.grains[10]),
                ]
            };
            let (mut had, mut ended, mut chains) = (holds(&murk), false, 0);
            for tick in 0..(4. * rate) as u32 {
                murk.parcels.iter_mut().for_each(|p| p.age += 1. / rate);
                murk.join(1. / rate);
                for (a, b) in had.iter().zip(holds(&murk)) {
                    assert!(
                        (b / a - 1.).abs() < 1e-12,
                        "{a} and then {b} in tick {tick} at {rate} a second"
                    );
                }
                let into = |id: u32| {
                    murk.parcels
                        .iter()
                        .find(|p| p.id == id)
                        .and_then(|p| p.into)
                };
                chains += murk
                    .parcels
                    .iter()
                    .filter(|p| p.into.is_some_and(|(id, _)| into(id).is_some()))
                    .count();
                // One that takes ends by itself. What was on its way stays where it is.
                if let Some((id, _)) = murk.parcels.iter().find_map(|p| p.into).filter(|_| !ended) {
                    ended = true;
                    murk.parcels.retain(|p| p.id != id);
                    had = holds(&murk);
                }
            }
            assert!(ended && chains > 0, "{chains} chains");
            assert_eq!(
                murk.parcels.len(),
                2,
                "one of silt and one of air at {rate} a second"
            );
        }
    }

    #[test]
    fn submerged_ramp_is_smooth_across_shallow_water() {
        assert_eq!(submerged(0.), 0.);
        assert_eq!(submerged(WETS_M), 0.);
        assert_eq!(submerged(COVERS_M), 1.);
        assert_eq!(submerged(0.5), 1.);
        let mut prev = 0.;
        for k in 1..=20 {
            let depth = WETS_M + (COVERS_M - WETS_M) * f64::from(k) / 20.;
            let s = submerged(depth);
            assert!(
                s >= prev && s - prev < 0.12,
                "step at {depth} m: {prev} -> {s}"
            );
            prev = s;
        }
    }

    #[test]
    fn parcel_handoff_preserves_column_optical_depth_and_is_smooth_across_rates() {
        let mut peaks = [0_f64; 3];
        for (idx, rate) in [15., 60., 240.].into_iter().enumerate() {
            let bed = |_: [f64; 2]| Column {
                soil: [0., 0.2, 0.1, 0.2],
                moisture: 1.,
                water_level: Some(0.8),
                ..Column::default()
            };
            let mut w = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
            let mud_vol = 2e-4;
            let mut grains = [0.; 12];
            grains[10] = 0.5 * mud_vol;
            grains[11] = 0.5 * mud_vol;
            // Water depth is 0.8 m (bed at y = 0) so mixing limit is 0.32 m; start above limit.
            let p = Parcel::new(Location::ZERO, [0., 0.4, 0.], [0.; 3], 0.45, 7).load(grains);
            // Analytical vertical column load at parcel center before handoff: V / (2 pi sigma^2).
            let expected_center = mud_vol / (TAU * p.sigma * p.sigma);
            w.bed.murk.parcels.push(p);
            let before = w.inventory().minerals_m3[3];
            let dt = 1. / rate;
            let mut prev_pool = 0.;
            let mut max_step = 0_f64;
            for _ in 0..(2. * rate) as usize {
                w.bed.murk.drift(&mut w.bed.map, dt);
                let in_pool: f64 = w
                    .bed
                    .map
                    .patches
                    .iter()
                    .map(|t| {
                        t.data
                            .iter()
                            .map(|c| c.env.water.cargo[13..16].iter().sum::<f64>())
                            .sum::<f64>()
                            * t.area()
                    })
                    .sum();
                max_step = max_step.max((in_pool - prev_pool) / mud_vol);
                prev_pool = in_pool;
            }
            let after = w.inventory().minerals_m3[3];
            assert!(
                (after - before).abs() < 1e-12,
                "mineral lost at {rate} Hz: {before} -> {after}"
            );
            // Smooth per-tick transfer (at 60 Hz a 0.28 s tau transfers ~6% per tick, never 30%).
            if rate >= 60. {
                assert!(
                    max_step < 0.08,
                    "discrete dump of {:.1}% at {rate} Hz",
                    100. * max_step
                );
            }
            let (t, i) = w.bed.map.index([0, 0]).expect("center cell");
            let center_load: f64 = w.bed.map.patches[t].data[i].env.water.cargo[13..16]
                .iter()
                .sum();
            peaks[idx] = center_load;
            // Deterministic Gaussian splat matches parcel column density (no 4x spike).
            assert!(
                center_load < 1.35 * expected_center && center_load > 0.45 * expected_center,
                "center load {center_load:.6} vs parcel column {expected_center:.6} at {rate} Hz"
            );
        }
        assert!(
            (peaks[0] / peaks[2] - 1.).abs() < 0.15,
            "rate-dependent handoff peaks: {peaks:?}"
        );
    }

    #[test]
    fn gaussian_splat_is_centred_and_accurate_for_wide_clouds() {
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.2, 0.1, 0.2],
            moisture: 1.,
            water_level: Some(1.5),
            ..Column::default()
        };
        let mut w = Domain::new_box(bed, [[-4.5, -4.5], [4.5, 4.5]]);
        let params = w.bed.murk.params;
        // 1. A parcel centred on cell [0, 0] (local = [0.5*CELL, y, 0.5*CELL]) must
        //    splat symmetrically to [-1, 0] vs [1, 0] and [0, -1] vs [0, 1].
        let vol = 2e-4;
        let mut grains = [0.; 12];
        grains[11] = vol;
        let mut p = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.4, 0.5 * CELL],
            [0.; 3],
            0.45,
            1,
        )
        .load(grains);
        p.settle(1., &mut w.bed.map, true, &params);
        let at = |cell: [i128; 2]| {
            let (t, i) = w.bed.map.index(cell).expect("cell in box");
            w.bed.map.patches[t].data[i].env.water.cargo[15]
        };
        assert!(
            (at([-1, 0]) - at([1, 0])).abs() < 1e-12 && (at([0, -1]) - at([0, 1])).abs() < 1e-12,
            "asymmetric Gaussian splat: x=({}, {}), z=({}, {})",
            at([-1, 0]),
            at([1, 0]),
            at([0, -1]),
            at([0, 1]),
        );
        // 2. A wide cloud at sigma = 1.2 m must match analytical central density V / (2 pi sigma^2).
        let mut w2 = Domain::new_box(bed, [[-4.5, -4.5], [4.5, 4.5]]);
        let sigma = 1.2;
        let expected = vol / (TAU * sigma * sigma);
        let mut wide = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.5, 0.5 * CELL],
            [0.; 3],
            sigma,
            2,
        )
        .load(grains);
        wide.settle(1., &mut w2.bed.map, true, &params);
        let (t, i) = w2.bed.map.index([0, 0]).expect("center");
        let got = w2.bed.map.patches[t].data[i].env.water.cargo[15];
        assert!(
            (got / expected - 1.).abs() < 0.12,
            "wide cloud central density {got:.6e} vs analytical {expected:.6e} (ratio {:.2})",
            got / expected
        );
    }

    #[test]
    fn pool_handoff_never_restores_settled_grains() {
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.2, 0.1, 0.2],
            moisture: 1.,
            water_level: Some(0.8),
            ..Column::default()
        };
        let mut w = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
        let vol = 4e-4;
        let mut grains = [0.; 12];
        grains[11] = vol;
        let mut p = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.4, 0.5 * CELL],
            [0.; 3],
            0.55,
            9,
        )
        .load(grains);
        // Half of the cloud has already sunk to the bed (unbooked) before pool transfer begins.
        p.down = 0.5;
        w.bed.murk.parcels.push(p);
        let before = w.inventory().minerals_m3[3];
        for _ in 0..180 {
            w.bed.murk.drift(&mut w.bed.map, 1. / 60.);
        }
        let in_pool: f64 = w
            .bed
            .map
            .patches
            .iter()
            .map(|t| {
                t.data
                    .iter()
                    .map(|c| c.env.water.cargo[13..16].iter().sum::<f64>())
                    .sum::<f64>()
                    * t.area()
            })
            .sum();
        assert!(
            (w.inventory().minerals_m3[3] - before).abs() < 1e-12,
            "mineral not conserved"
        );
        // At most the suspended half (~50%) may enter the pool; settled grains stay on the bed.
        assert!(
            in_pool <= 0.52 * vol && in_pool > 0.35 * vol,
            "pool received {:.1}% of parcel instead of ~50%",
            100. * in_pool / vol
        );
    }

    #[test]
    fn shoreline_splat_respects_packing_limit_and_does_not_dump_into_one_cell() {
        let bed = |[x, z]: [f64; 2]| Column {
            soil: [0., 0.2, 0.1, 0.2],
            moisture: 1.,
            water_level: (x.abs() < 0.07 && z.abs() < 0.07).then_some(0.002),
            ..Column::default()
        };
        let mut w = Domain::new_box(bed, [[-1.5, -1.5], [1.5, 1.5]]);
        let vol = 2e-3;
        let mut grains = [0.; 12];
        grains[11] = vol;
        let mut p = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.01, 0.5 * CELL],
            [0.; 3],
            0.35,
            3,
        )
        .load(grains);
        let before = w.inventory().minerals_m3[3] + vol;
        let params = w.bed.murk.params;
        p.settle(1., &mut w.bed.map, true, &params);
        let after = w.inventory().minerals_m3[3];
        assert!(
            (after - before).abs() < 1e-12,
            "shoreline splat lost mineral: {before} -> {after}"
        );
        for patch in &w.bed.map.patches {
            for c in &patch.data {
                let solids: f64 = c.env.water.cargo[4..16].iter().sum();
                if c.env.water.depth > 0. {
                    assert!(
                        solids <= 0.6 * c.env.water.depth + 1e-12,
                        "cell exceeded close-packing limit: {solids} in {} m water",
                        c.env.water.depth
                    );
                } else {
                    assert_eq!(solids, 0.);
                }
            }
        }
    }

    #[test]
    fn shallow_puddle_suspension_is_continuous_across_covers_boundary() {
        let suspended_at = |depth: f64| {
            let bed = move |_: [f64; 2]| Column {
                soil: [0., 0.2, 0.1, 0.2],
                moisture: 1.,
                water_level: Some(depth),
                ..Column::default()
            };
            let mut w = Domain::new_box(bed, [[-2.0, -2.0], [2.0, 2.0]]);
            let origin = w.bed.origin;
            let dt = 1. / 60.;
            for _ in 0..30 {
                w.bed.murk.turned(0, origin, &turning(0.4, 8., dt), 0.);
                w.bed.murk.cut(0, [0., 0., 0., 5e-4]);
                w.step_empty(dt, Location::ZERO);
            }
            let in_pool: f64 = w
                .bed
                .map
                .patches
                .iter()
                .map(|t| {
                    t.data
                        .iter()
                        .map(|c| c.env.water.cargo[4..16].iter().sum::<f64>())
                        .sum::<f64>()
                        * t.area()
                })
                .sum();
            let in_parcels: f64 = w.bed.murk.minerals().iter().sum();
            (in_pool, in_parcels)
        };
        let (pool_below, parcels_below) = suspended_at(0.14);
        let (pool_above, parcels_above) = suspended_at(0.16);
        assert!(
            pool_below > 0. && pool_above > 0. && parcels_below > 0. && parcels_above > 0.,
            "expected smooth parcel+pool suspension on both sides of 15 cm: 14 cm=({pool_below:.3e}, {parcels_below:.3e}), 16 cm=({pool_above:.3e}, {parcels_above:.3e})"
        );
        let ratio = (pool_above + parcels_above) / (pool_below + parcels_below);
        assert!(
            (0.75..=1.35).contains(&ratio),
            "discontinuity across 15 cm: ratio {ratio:.3}"
        );
    }

    #[test]
    fn murk_params_order_changes_handoff_rate() {
        use oxel_systems::params::{Board, Order, Tuned, Value};
        let pool_after = |tau: f64| {
            let bed = |_: [f64; 2]| Column {
                soil: [0., 0.2, 0.1, 0.2],
                moisture: 1.,
                water_level: Some(0.8),
                ..Column::default()
            };
            let mut w = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
            let mut tuned = Tuned::new(*w.murk_params());
            let mut board = Board::default();
            board.read(&mut tuned);
            let order = Order::Set("pool handoff time".into(), Value::Number(tau));
            assert_eq!(order.obey(&mut tuned), []);
            w.set_murk_params(*tuned);
            let mut grains = [0.; 12];
            grains[11] = 2e-4;
            let p = Parcel::new(
                Location::ZERO,
                [0.5 * CELL, 0.4, 0.5 * CELL],
                [0.; 3],
                0.55,
                11,
            )
            .load(grains);
            w.bed.murk.parcels.push(p);
            for _ in 0..15 {
                w.bed.murk.drift(&mut w.bed.map, 1. / 60.);
            }
            w.bed
                .map
                .patches
                .iter()
                .map(|t| {
                    t.data
                        .iter()
                        .map(|c| c.env.water.cargo[13..16].iter().sum::<f64>())
                        .sum::<f64>()
                        * t.area()
                })
                .sum::<f64>()
        };
        let fast = pool_after(0.1);
        let slow = pool_after(1.5);
        assert!(
            fast > 3. * slow && slow > 0.,
            "Order::Set on MurkParams::pool_tau_s must change simulation handoff: fast={fast:.3e}, slow={slow:.3e}"
        );
    }

    #[test]
    fn mud_becomes_water_and_settles_without_depth_or_colour_step() {
        const PALE: [f64; 3] = [0.90, 0.80, 0.70];
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.05, 0.1, 0.25],
            moisture: 1.,
            water_level: Some(0.35),
            ..Column::default()
        };
        let mut w = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
        let origin = w.bed.origin;
        let dt = 1. / 60.;
        // Stir mud into the puddle for 0.5 s, then stop and let the cloud hand off and settle.
        for _ in 0..30 {
            w.bed.murk.turned(0, origin, &turning(0.4, 8., dt), 0.);
            w.bed.murk.cut(0, [0., 0., 0., 4e-4]);
            w.step_empty(dt, Location::ZERO);
        }
        let before = w.inventory().minerals_m3;
        let measure = |w: &Domain| {
            // Domain-integrated optical cross-section (m²) and optical-weighted pale colour
            // across both parcels and the pool, matching `oxel-ground-render` and `pool.wgsl`.
            let (mut parcel_tau, mut parcel_pale) = (0., 0.);
            for p in &w.bed.murk.parcels {
                if !p.murky() {
                    continue;
                }
                let left = (1. - p.down).max(0.);
                for (k, &v) in p.solid().iter().enumerate() {
                    let cs = 1.5 * v * left / DIAMETER[k];
                    parcel_tau += cs;
                    parcel_pale += cs * PALE[k];
                }
            }
            let (mut pool_tau, mut pool_pale) = (0., 0.);
            for patch in &w.bed.map.patches {
                let area = patch.area();
                for c in &patch.data {
                    for k in 0..3 {
                        let cs = 1.5 * c.env.water.cargo[1 + k] * area / DIAMETER[k];
                        pool_tau += cs;
                        pool_pale += cs * PALE[k];
                    }
                }
            }
            let (t, i) = w.bed.map.index([0, 0]).expect("center cell");
            let c = &w.bed.map.patches[t].data[i];
            let total_tau = parcel_tau + pool_tau;
            let pale = if total_tau > 1e-9 {
                (parcel_pale + pool_pale) / total_tau
            } else {
                0.75
            };
            (
                parcel_tau,
                pool_tau,
                total_tau,
                pale,
                c.env.water.bed,
                c.env.water.bed + c.env.water.depth,
            )
        };
        let (init_parcel, _, init_total, mut prev_pale, mut prev_bed, mut prev_head) = measure(&w);
        assert!(
            init_parcel > 0.1,
            "expected stirred mud cloud, got {init_parcel}"
        );
        let mut prev_total = init_total;
        let mut max_tau_jump = 0_f64;
        let mut max_pale_jump = 0_f64;
        let mut max_bed_jump = 0_f64;
        let mut max_head_jump = 0_f64;
        let mut peak_pool_tau = 0_f64;
        // Let the parcel finish handing off to the pool and settle for 15 s.
        for _ in 0..(15 * 60) {
            w.step_empty(dt, Location::ZERO);
            let (_, pool_tau, total_tau, pale, bed_h, head_h) = measure(&w);
            peak_pool_tau = peak_pool_tau.max(pool_tau);
            if prev_total > 1e-3 && total_tau > 1e-3 {
                max_tau_jump = max_tau_jump.max((total_tau - prev_total).abs() / prev_total);
                max_pale_jump = max_pale_jump.max((pale - prev_pale).abs());
            }
            max_bed_jump = max_bed_jump.max((bed_h - prev_bed).abs());
            max_head_jump = max_head_jump.max((head_h - prev_head).abs());
            (prev_total, prev_pale, prev_bed, prev_head) = (total_tau, pale, bed_h, head_h);
        }
        let after = w.inventory().minerals_m3;
        for (k, (&a, &b)) in before.iter().zip(&after).enumerate() {
            assert!(
                (a - b).abs() < 1e-11,
                "mineral {k} not conserved across mud->water->bed cycle: {a} -> {b}"
            );
        }
        assert!(
            peak_pool_tau > 0.1 * init_total,
            "expected mud parcel to enter pool smoothly, peak_pool={peak_pool_tau:.4} vs init={init_total:.4}"
        );
        assert!(
            prev_total < 0.9 * init_total,
            "expected suspended mud to settle back toward the bed: {init_total:.4} -> {prev_total:.4}"
        );
        assert!(
            max_tau_jump < 0.03,
            "optical depth stepped by {:.2}% in one tick",
            100. * max_tau_jump
        );
        assert!(
            max_pale_jump < 0.005,
            "water colour (pale) jumped by {max_pale_jump:.5} in one tick"
        );
        assert!(
            max_bed_jump < 1e-3 && max_head_jump < 1e-3,
            "depth stepped in one tick: bed={max_bed_jump:.4e} m, surface={max_head_jump:.4e} m"
        );
    }

    #[test]
    fn aged_coarse_sand_and_thinning_settle_to_bed_not_pool() {
        let bed = |_: [f64; 2]| Column {
            soil: [0., 0.2, 0.1, 0.2],
            moisture: 1.,
            water_level: Some(1.0),
            ..Column::default()
        };
        let mut w = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
        // 1. An aged coarse-sand parcel crossing `mixed_age_s` must settle to the bed, never the pool.
        let mut sand = [0.; 12];
        sand[3] = 3e-4; // mineral 1 (sand), coarse class 0
        let mut coarse = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.5, 0.5 * CELL],
            [0.; 3],
            0.35,
            1,
        )
        .load(sand);
        coarse.age = w.bed.murk.params.mixed_age_s * w.bed.murk.params.mix_start + 5.;
        let before = w.inventory().minerals_m3[1] + sand[3];
        w.bed.murk.parcels.push(coarse);
        for _ in 0..120 {
            w.bed.murk.drift(&mut w.bed.map, 1. / 60.);
        }
        let pool_sand: f64 = w
            .bed
            .map
            .patches
            .iter()
            .map(|t| t.data.iter().map(|c| c.env.water.cargo[7]).sum::<f64>() * t.area())
            .sum();
        assert_eq!(pool_sand, 0., "aged coarse sand leaked into water pool");
        assert!(
            (w.inventory().minerals_m3[1] - before).abs() < 1e-12,
            "aged coarse sand not conserved"
        );

        // 2. Parcel-cap thinning must flush `p.down` to the bed and keep coarse sand out of the pool.
        let mut w2 = Domain::new_box(bed, [[-2.5, -2.5], [2.5, 2.5]]);
        let mut mud = [0.; 12];
        mud[11] = 2e-4;
        for id in 0..MOST {
            let p = Parcel::new(
                Location::ZERO,
                [0.5 * CELL, 0.5, 0.5 * CELL],
                [0.; 3],
                0.2,
                id as u32,
            )
            .load(mud);
            w2.bed.murk.parcels.push(p);
        }
        // Widest two parcels get thinned: one fine mud with `down = 0.6`, one coarse sand.
        let mut wide_mud = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.5, 0.5 * CELL],
            [0.; 3],
            1.1,
            10_000,
        )
        .load(mud);
        wide_mud.down = 0.6;
        let wide_sand = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.5, 0.5 * CELL],
            [0.; 3],
            1.0,
            10_001,
        )
        .load(sand);
        w2.bed.murk.parcels.push(wide_mud);
        w2.bed.murk.parcels.push(wide_sand);
        w2.bed.murk.thin(&mut w2.bed.map);
        let pool_mud: f64 = w2
            .bed
            .map
            .patches
            .iter()
            .map(|t| t.data.iter().map(|c| c.env.water.cargo[15]).sum::<f64>() * t.area())
            .sum();
        let pool_sand2: f64 = w2
            .bed
            .map
            .patches
            .iter()
            .map(|t| t.data.iter().map(|c| c.env.water.cargo[7]).sum::<f64>() * t.area())
            .sum();
        assert_eq!(pool_sand2, 0., "thin() dumped coarse sand into water pool");
        assert!(
            (pool_mud - 0.4 * mud[11]).abs() < 1e-10,
            "thin() restored settled p.down grains into pool: got {pool_mud:.4e}, want {:.4e}",
            0.4 * mud[11]
        );

        // 3. `unseen()` accounts for `1 - p.down`, matching `picture()`.
        let mut nearly_settled = Parcel::new(
            Location::ZERO,
            [0.5 * CELL, 0.5, 0.5 * CELL],
            [0.; 3],
            0.5,
            20_000,
        )
        .load(mud);
        assert!(!nearly_settled.unseen(&w2.bed.murk.params));
        nearly_settled.down = 0.9999;
        assert!(
            nearly_settled.unseen(&w2.bed.murk.params),
            "parcel with 99.99% settled should be unseen"
        );
    }
}
