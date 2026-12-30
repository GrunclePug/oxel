//! Divide, a mountain valley in the Cascades surveyed from the air, with a ford that
//! was measured by hand, and five places to test on. It is ground for
//! [`oxel_ground::Domain`]. See `data/README.md` for where the numbers come from.
//!
//! ```
//! use oxel_ground::Controls;
//! use oxel_divide::{open, Scenario};
//! let mut world = open(Scenario::ProvingGround, 42);
//! world.step(1. / 60., Controls::default());
//! ```
// The unit tests of `oxel-ground` hold this file as a module, so its own names come from
// here and not from `crate`.
mod alluvium;
mod cascades;
mod lattice;
mod ramp;
pub mod season;
mod surface;
mod survey;
mod track;

use self::lattice::{mix, smooth};
pub use self::{
    alluvium::Lie,
    ramp::Ramp,
    surface::{Sample, Surface},
    track::Track,
};
use oxel_ground::{CELL, Column, Domain, Geology, GroundCell, Inlet, Location};
use oxel_soil::Layer;

/// Cells along the edge of a tile.
const SIDE: i128 = 16;

/// Which part of the land lies at the origin. The ford is measured, the other five are
/// drawn for one question each.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
pub enum Scenario {
    #[default]
    ProvingGround,
    MudBog,
    SandcastleCoast,
    QuarryDig,
    Rollover,
    DamBreak,
}

/// The land around one of its places.
#[derive(Clone, Copy)]
pub struct Divide {
    scenario: Scenario,
    seed: u32,
    surface: Surface,
    track: Track,
    ramp: Ramp,
    air_c: f64,
    canopy: f64,
}

/// A world on it, with the reference pickup parked at its start.
pub fn open(scenario: Scenario, seed: u32) -> Domain {
    Domain::new_with_pickup(Divide::new(scenario, seed))
}

/// Whether the coordinates of a cell can be metres from the origin.
fn close(c: [i128; 2]) -> bool {
    c.iter().all(|v| v.unsigned_abs() < 2048)
}
/// Metres from the origin to the middle of a cell.
fn metres(c: [i128; 2]) -> [f64; 2] {
    c.map(|v| (v as f64 + 0.5) * CELL)
}

impl Divide {
    pub fn new(scenario: Scenario, seed: u32) -> Self {
        Self {
            scenario,
            seed,
            surface: Surface::new(seed, scenario as u32),
            track: Track::default(),
            ramp: Ramp::default(),
            // A frosty start keeps the undisturbed ford at rest.
            air_c: -2.,
            canopy: 0.,
        }
    }
    /// The same land in air of so many °C at the start.
    pub fn in_air(self, air_c: f64) -> Self {
        Self { air_c, ..self }
    }
    /// Fraction of sky covered by crowns above the next column.
    pub fn under(self, canopy: f64) -> Self {
        Self { canopy, ..self }
    }
    /// The same land with a track of other measures.
    pub fn with_track(self, track: Track) -> Self {
        Self { track, ..self }
    }
    /// The same land with other measures of the place around the rollover ramp.
    pub fn with_ramp(self, ramp: Ramp) -> Self {
        Self { ramp, ..self }
    }
    /// The middle of the track of the field route at that Z: its X and the height of its
    /// edges. There is none where the track has ended.
    pub fn track_at(&self, z: f64) -> Option<[f64; 2]> {
        track::middle(&self.track, z).map(|(x, _, height)| [x, height])
    }
    /// Level of the still water in the ford, m.
    pub const fn water(&self) -> f64 {
        alluvium::STAGE
    }
    /// How a cell of the field route lies in the valley.
    pub fn lie(&self, cell: [i128; 2]) -> Lie {
        alluvium::lie(cell, self.seed)
    }
    /// Seed used to construct this map.
    pub const fn seed(&self) -> u32 {
        self.seed
    }
    /// Like [`Geology::ground`], deriving canopy shade from the already
    /// evaluated survey relief and hillslope instead of reading them twice.
    pub fn ground_with_canopy(
        &self,
        cell: [i128; 2],
        air_c: f64,
        canopy: impl FnOnce(Lie) -> f64,
    ) -> (GroundCell, f64) {
        if self.scenario == Scenario::ProvingGround {
            let (mut ground, steepest) = alluvium::field_with(cell, self.seed, &self.track, canopy);
            ground.env.snow_temp_c = self.air_c.min(0.);
            ground.env.damp = ground.layer.moisture;
            return (ground, steepest);
        }
        let shade = canopy(self.lie(cell));
        self.under(shade).ground(cell, air_c)
    }
    /// Only the flume between the two crests receives the imposed head
    /// difference. The unconnected regional channel crossing its alignment
    /// has a level free surface and hydrostatic pore filling from the start.
    fn dam_flume(&self, c: [i128; 2]) -> bool {
        if self.scenario != Scenario::DamBreak || !close(c) {
            return false;
        }
        // The crest extends from |x|=3.7 to 5 m. End the channel above
        // the upstream sill at -5 m and at the survey return (12 + 65 m).
        let [x, z] = metres(c);
        x.abs() < 4.5 && (-5.0..77.0).contains(&z)
    }
    fn stage(&self, c: [i128; 2]) -> f64 {
        if self.scenario == Scenario::SandcastleCoast {
            return 0.38;
        }
        if self.scenario == Scenario::MudBog {
            return 0.46;
        }
        if self.scenario == Scenario::Rollover && close(c) && self.basin(c) < 0. {
            return -0.75;
        }
        0.455
    }
    /// Noise from -1 to 1 whose hills are some 5 times 2^`bits` cells wide, on a lattice
    /// turned against the cells.
    fn wander(&self, c: [i128; 2], bits: u32, salt: u32) -> f64 {
        let p = lattice::Point::new(c[0], c[1], 0.5, 0.5);
        p.turned([3, 4]).noise(bits + 2, self.seed ^ salt)
    }
    /// Metres from the rim of the basin beside the ramp, less than none within. Rain and
    /// frost have worn it round.
    fn basin(&self, c: [i128; 2]) -> f64 {
        let [x, z] = metres(c);
        let Ramp {
            wide,
            long,
            strays,
            straight,
            astray,
            ..
        } = self.ramp;
        let [u, v] = [x / wide, (z - 12.) / long].map(|a| a.powi(4));
        let round = (u + v).sqrt().sqrt();
        // The same share is a longer way at the ends than along the sides.
        let half = if u > v { wide } else { long };
        let rough = self.wander(c, 5, 0x3b1f) + 0.4 * self.wander(c, 3, 0x77d2);
        (round - 1.) * half + strays * rough * smooth(straight, astray, x.abs())
    }
    /// The ground without water, and a slope that it surely stays below.
    fn profile(&self, c: [i128; 2]) -> (GroundCell, f64) {
        if self.scenario == Scenario::ProvingGround {
            let (mut cell, steepest) = alluvium::field(c, self.seed, &self.track, self.canopy);
            cell.env.snow_temp_c = self.air_c.min(0.);
            return (cell, steepest);
        }
        let (raw, rock) = self.surface.survey(c[0], c[1], 0.5, 0.5);
        let mut y = raw.elevation as f64;
        let mut cover = raw.soil as f64;
        let mut snow = raw.snow as f64;
        let mut depth = raw.water as f64;
        let mut moisture = raw.moisture as f64;
        let mut mix4 = [
            raw.gravel as f64,
            raw.sand as f64,
            (1. - raw.gravel as f64 - raw.sand as f64 - raw.mud as f64).max(0.),
            raw.mud as f64,
        ];
        let mut asphalt = 0.;
        // Distances to a local survey are never computed from absolute body-scale floats.
        if close(c) {
            let [x, z] = metres(c);
            let ax = x.abs();
            let extent = ax.max((z - 12.).abs());
            let survey = 1. - smooth(37., 65., extent);
            let local = survey * (1. - smooth(5., 13., ax));
            let mut place = |a: f64, h: f64, f: [f64; 4], w: f64, s: f64, m: f64, d: f64| {
                y = mix(y, h, a);
                for i in 0..4 {
                    mix4[i] = mix(mix4[i], f[i], a);
                }
                moisture = mix(moisture, m, a);
                depth = mix(depth, w, a);
                snow = mix(snow, s, a);
                cover = mix(cover, d, a);
            };
            match self.scenario {
                // The crossing uses a surveyed bed and a separately compacted mantle.
                Scenario::ProvingGround => {}
                Scenario::MudBog => {
                    let trench = (1. - smooth(1.7, 3.8, ax))
                        * smooth(-1., 5., z)
                        * (1. - smooth(13., 20., z));
                    let h = 0.82 - 0.56 * trench + 0.025 * ax;
                    place(
                        local,
                        h,
                        [0.04, 0.06, 0.25, 0.65],
                        (0.46 - h).max(0.),
                        0.,
                        0.3 + 0.69 * trench,
                        0.97,
                    );
                }
                Scenario::SandcastleCoast => {
                    let h = 0.63 - 0.045 * (x + z * 0.21)
                        + 0.042 * (z * 0.63 - x).sin()
                        + 0.08 * (x * 0.19 + z * 0.31).sin();
                    place(
                        survey,
                        h,
                        [0.003, 0.969, 0.028, 0.],
                        (0.38 - h).max(0.),
                        0.,
                        0.11 + 0.88 * (1. - smooth(0.38, 0.63, h)),
                        0.82,
                    );
                }
                Scenario::QuarryDig => {
                    // The stockpile stands at the angle it was tipped at.
                    let mound = 1. - smooth(0., 7., (x - 1.).hypot(z - 11.));
                    place(
                        local,
                        0.63 + 2.2 * mound,
                        [0.48, 0.44, 0.08, 0.],
                        0.,
                        0.,
                        0.08,
                        0.75 + 2.2 * mound,
                    );
                }
                Scenario::Rollover => {
                    let ramp = &self.ramp;
                    // The left wheels rise on a tapered ramp while the right pair
                    // approach a descending shoulder. No impulses or pose overrides.
                    let top = smooth(1., 8., z) * (1. - smooth(9., 12., z));
                    let left = 1. - smooth(-0.78, 0.33, x);
                    let off = smooth(4., 10., z) * smooth(0., 3.7, x);
                    let h = 1. + top * left * ramp.height - ramp.sunk * off;
                    // What was dug out lies uneven, and the asphalt lies on it.
                    let [wide, small] =
                        [(5, 0x19c3), (3, 0x64ae)].map(|(b, s)| self.wander(c, b, s));
                    let beyond = smooth(ramp.dug, 8., ax);
                    let sunk = smooth(13., 20., z) * smooth(ramp.pool, 4.5, x);
                    let h =
                        h + (beyond * (1. - top)).max(sunk) * ramp.uneven * (wide + 0.5 * small);
                    let edge = ramp.border * wide + 0.3 * small;
                    let local = survey * (1. - smooth(5., 13., ax + edge * beyond));
                    place(local, h, [0.76, 0.12, 0.12, 0.], 0., 0., 0.01, 0.012);
                    // The lowered shoulder is a closed wet landing basin. A raised divide
                    // around it separates the 10 cm pool from the regional river at every
                    // simulation cell spacing.
                    let crest = 1. - smooth(0.85, 2., self.basin(c).abs());
                    y = mix(y, y.max(ramp.rim + ramp.uneven * small), crest);
                    // The mat is as wide as it was laid, wider where the pickup comes down,
                    // and its edge has crumbled by a hand.
                    let side = if x > 0. {
                        mix(ramp.mat, ramp.landing, smooth(1., 7., z))
                    } else {
                        ramp.mat
                    };
                    let ends = (z - 12.).abs() - ramp.lane;
                    let crumbled = ramp.crumbled * (small + self.wander(c, 1, 0x2f55));
                    let out = (ax - side).max(ends) + crumbled;
                    asphalt = 1. - smooth(-0.5 * CELL, 0.5 * CELL, out);
                    // Beside it lies the gravel it was laid on, spilling raggedly onto the dirt.
                    let verge_reach = (ramp.verge + 0.85 * wide + 0.55 * small).max(0.8);
                    let verge = (1. - smooth(0.4, verge_reach, out)) * (1. - asphalt);
                    let gravel = [ramp.stones, 0.25, 0.12, 0.01];
                    for i in 0..4 {
                        mix4[i] = mix(mix4[i], gravel[i], verge);
                    }
                    cover = mix(cover, ramp.gravel, verge);
                    // Snow lies further out where nobody dug, and thins out towards the place.
                    let swept = smooth(ramp.snow, ramp.whole, ax + ramp.drifts * wide + small);
                    snow *= (1. - verge) * mix(1., swept * swept, survey);
                }
                Scenario::DamBreak => {
                    // Gate removed at t=0. A 0.6 m head drains into a wetted reach.
                    let bank = smooth(1.3, 3.7, ax) * 1.2 + (1. - smooth(-5., -2.5, z)) * 1.2;
                    let h = 0.27 + bank - 0.007 * z;
                    let head = if z < 4. { 0.87 } else { 0.31 };
                    place(
                        local,
                        h,
                        [0.21, 0.45, 0.31, 0.03],
                        (head - h).max(0.),
                        0.,
                        0.82,
                        0.41,
                    );
                }
            }
        }
        let total = mix4.iter().sum::<f64>().max(1e-10);
        let soil = mix4.map(|a| (a / total) * cover * (1. - asphalt));
        let layer = Layer {
            soil,
            bed: y - soil.iter().sum::<f64>(),
            moisture,
            ..Default::default()
        };
        let substrate = [mix(rock[0], 1., asphalt), rock[1] * (1. - asphalt)];
        let mut cell = GroundCell {
            layer,
            asphalt,
            substrate,
            ..Default::default()
        };
        cell.env.snow_depth = snow;
        cell.env.snow_swe = snow * 0.15;
        cell.env.snow_temp_c = self.air_c.min(0.);
        cell.env.water.depth = depth;
        cell.sync();
        (cell, f64::INFINITY)
    }
}

impl Geology for Divide {
    /// What a column can say of [`Self::ground`], which the engine asks for unless a box
    /// has finer cells.
    fn column(&self, cell: [i128; 2]) -> Column {
        let g = self.flood(cell, self.ground(cell, self.air_c).0);
        let (l, e) = (g.layer, g.env);
        let level = if e.water.depth > 0. {
            Some(e.water.bed + e.water.depth)
        } else if e.pore_water > 0. {
            Some(g.water_height())
        } else {
            None
        };
        // A column says what lies there without its road.
        let bare = 1. - g.asphalt;
        let without = |v: f64| if bare > 0. { v / bare } else { 0. };
        Column {
            height: l.height(),
            soil: l.soil.map(without),
            compaction: l.compaction,
            firmness: l.firmness,
            moisture: e.damp,
            water_level: level,
            snow_depth: e.snow_depth,
            snow_density: if e.snow_depth > 0. {
                1000. * e.snow_swe / e.snow_depth
            } else {
                150.
            },
            snow_bond: e.snow_bond,
            snow_grain_mm: 1000. * e.snow_grain_m,
            asphalt: g.asphalt,
            hardness: without(g.substrate[0] - g.asphalt),
            joints: without(g.substrate[1]),
            ..Default::default()
        }
    }
    fn ground(&self, cell: [i128; 2], _air_c: f64) -> (GroundCell, f64) {
        let (mut ground, steepest) = self.profile(cell);
        ground.env.damp = ground.layer.moisture;
        (ground, steepest)
    }
    /// Still water, and the pores below its table, belong to the start.
    fn flood(&self, c: [i128; 2], mut s: GroundCell) -> GroundCell {
        let route = self.scenario == Scenario::ProvingGround;
        if self.dam_flume(c) || (route && !alluvium::contains_water(c)) {
            return s;
        }
        // The water existed before the trial. Initialise the mobile pore
        // inventory below the still water table, including the lower part
        // of an emergent beach. Fresh flooding elsewhere can infiltrate.
        let table = self.stage(c);
        let soil = s.layer.depth();
        if soil > 0. {
            let filled = ((table - s.layer.bed) / soil).clamp(0., 1.);
            s.env.pore_water = s.env.pore_capacity() * filled;
            s.layer.moisture = s.surface_moisture(&Default::default());
        }
        s.env.water.depth = (table - s.env.water.bed).max(0.);
        s
    }
    fn temperature(&self) -> f64 {
        self.air_c
    }
    fn spawn(&self) -> Location {
        let z = match self.scenario {
            Scenario::DamBreak => -9.,
            Scenario::Rollover => -8.,
            _ => -4.,
        };
        Location::new(0., 0., z)
    }
    /// At rest each hydraulically connected basin has one water level. The regional
    /// river and the paved catch tank do not share a datum.
    fn still_water(&self, tile: [i128; 2]) -> bool {
        match self.scenario {
            // The flume is an axis-aligned rectangle containing the origin.
            // A tile overlaps it iff its closest centre to the origin does.
            Scenario::DamBreak => {
                !close(tile)
                    || !self.dam_flume(tile.map(|k| k * SIDE + if k < 0 { SIDE - 1 } else { 0 }))
            }
            _ => true,
        }
    }
    fn awake(&self) -> Vec<([i128; 2], usize)> {
        let around = |low: [i128; 2], high: [i128; 2], middle: [i128; 2], rings: [i128; 3]| {
            let tiles =
                (low[1]..=high[1]).flat_map(move |z| (low[0]..=high[0]).map(move |x| [x, z]));
            tiles
                .map(|at| {
                    let ring = (at[0] - middle[0]).abs().max((at[1] - middle[1]).abs());
                    (at, rings.iter().filter(|r| ring > **r).count())
                })
                .collect()
        };
        match self.scenario {
            // The head at z = 4 m drives the flow from time zero. The pool above it and
            // the whole reach go on discharging.
            Scenario::DamBreak => around([-6, -24], [6, 34], [0, 2], [3, 6, 10]),
            _ => vec![],
        }
    }
    /// 36 m of the coast lie open to the sea.
    fn inlet(&self) -> Option<Inlet> {
        (self.scenario == Scenario::SandcastleCoast).then_some(Inlet {
            column: 8,
            rows: [-8, 7],
            level: 0.38,
            swing: 0.12,
            period: 44714.,
        })
    }
}
