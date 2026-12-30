//! Physical initial conditions at the road crossings. The wading profile is
//! a measured *wetted* cross section. The dry banks, local road, gravel bar,
//! and folds are design choices within the measured terrain in survey.rs.
//! No dependence on the camera, solver resolution, LOD or elapsed time.
use super::{
    cascades::{self, Hillslope},
    lattice::{Point, mix, smooth},
    season, survey,
    track::{Track, Way, least, most},
};
use oxel_ground::{CELL, GroundCell};
use oxel_soil::{Layer, grading};

/// Anderson Creek, regular gage, May 23 2014. Metres leftward from the
/// right edge of water and measured depth below the local free surface.
/// Hempel & Lewis, Oregon State University, CC BY 4.0. Converted from the
/// original cm depths, shifted station datum. CUAHSI HydroShare resource
/// https://www.hydroshare.org/resource/51bbc4e748b04656b0d61ee4187eb5bc/
/// (Anderson_Discharge.xlsx, 052314; other survey dates kept independent).
const TRANSECT: [(f64, f64); 16] = [
    (0., 0.),
    (0.010, 0.520),
    (0.210, 0.460),
    (0.560, 0.610),
    (0.760, 0.580),
    (1.160, 0.540),
    (1.510, 0.520),
    (1.860, 0.420),
    (2.210, 0.380),
    (2.510, 0.340),
    (2.960, 0.290),
    (3.510, 0.220),
    (3.910, 0.180),
    (4.260, 0.180),
    (4.610, 0.150),
    (5.060, 0.),
];
const WIDTH: f64 = 5.06;
const GAUGE: f64 = 56.5 * CELL;
/// Height of the still water at the ford.
pub(crate) const STAGE: f64 = 0.455;

/// Integrate each linear panel over the intersecting part of a control
/// volume. Point sampling would remove up to half a cell of water at the
/// nearly vertical 10 mm cutbank. Dry extensions never dilute the integral.
fn section(a: f64) -> f64 {
    let l = (a - CELL * 0.5).max(0.);
    let r = (a + CELL * 0.5).min(WIDTH);
    if l >= r {
        return 0.;
    }
    let mut j = TRANSECT.partition_point(|p| p.0 <= l);
    let mut sum = 0.;
    while j < TRANSECT.len() {
        let (u, h) = TRANSECT[j - 1];
        let (v, k) = TRANSECT[j];
        let start = u.max(l);
        let stop = v.min(r);
        let mid = (0.5 * (start + stop) - u) / (v - u);
        sum += (stop - start) * mix(h, k, mid);
        if stop >= r {
            break;
        }
        j += 1;
    }
    sum / CELL
}

#[derive(Clone, Copy)]
struct Drift {
    // Full-address measurements of local fabric over four supports. The
    // same fields control relief, sorting, abrasion and exposed material.
    bar: f64,
    lens: f64,
    ripple: f64,
    fines: f64,
    /// How far the last two are from those of the four cells around, along X and Z.
    near: [f64; 2],
}
impl Drift {
    fn new(grid: [i128; 2], seed: u32) -> Self {
        let p = Point::new(grid[0], grid[1], 0.5, 0.5);
        let (ripple, r) = p.noise_near(2, seed ^ 0x6148);
        let (fines, f) = p.noise_near(1, seed ^ 0xaf13);
        Self {
            bar: p.noise(6, seed ^ 0x74ac),
            lens: p.noise(4, seed ^ 0x876b),
            ripple,
            fines,
            near: [0, 1].map(|i| ROUGH[0] * r[i] + ROUGH[1] * f[i]),
        }
    }
}
/// Shares of the two shortest lengths in the forms of gravel.
const ROUGH: [f64; 2] = [1.92, 1.23];

/// Snow thins out towards its border and does not end in a step. `supply` is what would
/// lie on a wide field, in m.
fn lies(supply: f64) -> f64 {
    const THINS: f64 = 0.1;
    let s = supply.max(0.);
    if s < THINS {
        s * s / (2. * THINS)
    } else {
        s - 0.5 * THINS
    }
}

#[derive(Clone, Copy)]
struct Deposit {
    y: f64, // Physical top of material, never loose-equivalent depth.
    depth: f64,
    mix: [f64; 4],
    pack: f64,
    moisture: f64,
    snow: f64,
    snow_kind: [f64; 3],
    substrate: [f64; 2],
}
/// What the snow of Divide has become since it fell, as density in kg/m³, bond and
/// grain in m. New snow stays soft where the ground shelters it. Wind packs it into a
/// slab on open ground, and sun melts it into a crust that froze again. The kinds are
/// those of the table at `Column::snow_depth`. The limits divide the shelter and sun of
/// this map, about a third soft, half slab and a tenth crust. They are not measured.
fn snow_kind(shelter: f64, sun: f64) -> [f64; 3] {
    let [open, melted] = [1. - smooth(-0.04, 0.02, shelter), smooth(1.08, 1.3, sun)];
    let [soft, slab, crust] = [[280., 0., 0.3e-3], [350., 0.45, 0.3e-3], [400., 1., 1.5e-3]];
    std::array::from_fn(|i| mix(mix(soft[i], slab[i], open), crust[i], melted))
}
impl Deposit {
    fn blend(self, c: &mut GroundCell, t: f64) {
        if t <= 0. {
            return;
        }
        let old = &c.layer;
        let y = mix(old.height(), self.y, t);
        let cover = mix(old.depth(), self.depth, t);
        let stock = old.fractions();
        let proportions = std::array::from_fn(|i| mix(stock[i], self.mix[i], t).max(0.));
        // Invert the actual packing relation once, preserving the surveyed
        // height under both the compacted track and the unconsolidated bank.
        let mut layer = Layer {
            soil: proportions,
            compaction: mix(old.compaction, self.pack, t),
            moisture: mix(old.moisture, self.moisture, t),
            ..Default::default()
        };
        let scale = cover / layer.depth().max(1e-14);
        layer.soil = layer.soil.map(|s| scale * s);
        layer.bed = y - layer.depth();
        c.layer = layer;
        c.substrate = std::array::from_fn(|i| mix(c.substrate[i], self.substrate[i], t));
        let [density, bond, grain] = self.snow_kind;
        let (old, new) = ((1. - t) * c.env.snow_swe, t * self.snow * density * 0.001);
        c.env.snow_depth = mix(c.env.snow_depth, self.snow, t);
        c.env.snow_swe = old + new;
        if new > 0. {
            c.env.snow_bond = mix(c.env.snow_bond, bond, new / (old + new));
            c.env.snow_grain_m = mix(c.env.snow_grain_m, grain, new / (old + new));
        }
        c.sync();
    }
}

fn blend(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    std::array::from_fn(|i| mix(a[i], b[i], t))
}

/// Measured gravel bedform RMS is separate from unresolved grain RMS.
/// Larger grains preferentially armour shoal crests. The stochastic field
/// supplies the along-channel spacing and disturbance of successive forms.
fn forms(d: Drift, coarse: f64) -> (f64, f64) {
    let relief = (1.55 * d.ripple + 0.85 * d.fines).clamp(-1., 1.);
    let g = grading::gravel(coarse, relief);
    let rough = g.form_rms * (ROUGH[0] * d.ripple + ROUGH[1] * d.fines);
    (rough, ((g.d84 - 0.025) / 0.064).clamp(0., 1.))
}

/// What the creek makes of the land around it, and the stuff it has laid there.
struct Bank {
    /// Metres from the shore outwards, none in the channel.
    distance: f64,
    /// The bed lies so far below the shore.
    bed: f64,
    /// Share of the flat ground beside the channel, which floods have built.
    flat: f64,
    datum: f64,
    bar: f64,
    channel: f64,
}
impl Bank {
    /// Bar crest at the road, an asymmetrical surveyed slot east of the bar, then a
    /// widening meander. The reference station remains unchanged under every seed.
    fn new(x: f64, z: f64, d: Drift) -> Self {
        let downstream = smooth(0., 23., -x);
        let upstream = smooth(0., 24., x - GAUGE);
        let datum = 1. - smooth(0.12, 5.65, (x - GAUGE).abs());
        let bend = (upstream + downstream)
            * (3.75 * (0.122 * x + 0.6).sin() + 1.26 * d.bar + 0.19 * d.lens)
            + (1. - datum) * (0.59 * d.bar + 0.14 * d.lens + 0.042 * d.ripple);
        let channel = z - 16.2 - bend;
        let bar = 1. - smooth(1.3, 6.7, x.abs());
        let crossing = 0.21 + 0.032 * d.bar + 0.021 * d.lens;
        let thalweg = mix(0.415 + 0.043 * d.bar, crossing, bar);
        let shore_depth = thalweg * (1. - smooth(0.7, 3.00, channel.abs()));
        let bed = mix(shore_depth, section(0.5 * WIDTH - channel), datum);
        let near = (1. - smooth(20., 42., x.abs())) * (1. - smooth(7., 21., (z - 16.2).abs()));
        Self {
            distance: (channel.abs() - 0.5 * WIDTH).max(0.),
            bed,
            flat: near,
            datum,
            bar,
            channel,
        }
    }
    /// The land beside the channel, which is dry but nowhere steep.
    fn land(&self, land: f64, d: Drift) -> f64 {
        // A straddling lane already has its partial width in the measured integral.
        let out = self.distance;
        let terrace = smooth(0.5 * CELL, 5.8 + 1.15 * d.bar, out);
        let edge = (1. - self.datum) * smooth(0., 1.6, out);
        let low = STAGE + 0.12 * edge + 0.22 * terrace + 0.03 * terrace * (d.bar + d.lens);
        let lifted = most(land, low, 0.12 * out.min(1.));
        mix(land, lifted, self.flat)
    }
    /// The same down to the water.
    fn shore(&self, land: f64) -> f64 {
        // A lane that lies half in the water already has its share in the measured bed.
        let out = (self.distance - 0.5 * CELL).max(0.);
        let high = out * (0.22 + 0.02 * out);
        STAGE + least(land - STAGE, high, 0.5 * high).max(0.)
    }
    fn deposit(&self, y: f64, d: Drift, natural: Deposit) -> Deposit {
        let coarse = (0.53 + 0.37 * d.lens + 0.18 * d.bar).clamp(0., 1.);
        let (form, sort) = forms(d, coarse);
        let wash = 1. - smooth(0., 4.35, self.distance);
        let sill = (1. - self.datum) * wash * (0.046 * d.lens + 0.037 * d.bar) * (1. - self.bar);
        let y = y - self.bed + form * (1. - self.datum) * wash + sill;
        let cut_face = self.datum * (1. - smooth(0.2, 0.65, (self.channel - 0.5 * WIDTH).abs()));
        // A coarser channel lag and worn fines.
        let alluvial = alluvial(sort);
        let sand = loose_sand(sort);
        let lag = blend(alluvial, sand, 0.14 + 0.49 * self.bar + 0.16 * d.lens);
        let moisture = 0.09 + 0.17 * (1. - sort) + 0.13 * d.bar + 0.56 * wash;
        let joints = natural.substrate[1];
        Deposit {
            y,
            depth: mix(
                0.48 + 0.15 * d.bar + 0.07 * d.lens,
                0.0006 + 0.001 * joints,
                cut_face,
            ),
            mix: blend(natural.mix, lag, wash),
            pack: (0.08 + 0.11 * sort + 0.06 * d.fines) * (1. - 0.52 * wash),
            moisture: mix(natural.moisture, moisture.clamp(0.025, 1.), wash),
            snow: natural.snow * smooth(0.10, 0.60, y - STAGE),
            ..natural
        }
    }
}
/// Gravel, sand, dirt and mud that a creek leaves, from badly to well sorted.
fn alluvial(sort: f64) -> [f64; 4] {
    [
        0.51 + 0.34 * sort,
        0.39 - 0.29 * sort,
        0.067 - 0.025 * sort,
        0.033 - 0.025 * sort,
    ]
}
fn loose_sand(sort: f64) -> [f64; 4] {
    [0.077 + 0.12 * sort, 0.858 - 0.12 * sort, 0.053, 0.012]
}

/// Screened aggregate at the shoulders, a sand-rich wheel path, and wet fines at the
/// bottom of the ditches. Snow stays off what is driven on, and lies in the ditches.
fn road(track: &Track, y: f64, d: Drift, w: &Way, under: Deposit, wet: f64) -> (Deposit, f64) {
    let coarse = (0.53 + 0.37 * d.lens + 0.18 * d.bar - 0.37 * w.wheels).clamp(0., 1.);
    let (form, sort) = forms(d, coarse);
    let gravel = grading::road(0.5 + 0.42 * d.bar + 0.24 * d.lens, w.shoulder);
    let sand =
        (0.43 + 0.30 * w.wheels + 0.25 * d.bar - 0.24 * d.lens - 0.21 * sort).clamp(0.04, 0.96);
    let bare = w.bare();
    let ditch = w.there * w.ditch * (1. - w.road);
    // Let shoulder gravel spill raggedly 0.45–2.10 m past the road edge onto the bank.
    let stray = (0.5 + 0.42 * d.bar + 0.34 * d.lens + 0.18 * d.ripple).clamp(0., 1.);
    let reach = 0.45 + 1.65 * stray;
    let edge_t = w.there * w.graded * (1. - smooth(0., reach, w.edge.max(0.)));
    let spill = 0.5 * (edge_t + edge_t * edge_t) * (1. - bare);
    let share = bare.max(0.85 * ditch).max(0.85 * spill);
    let road_mix = blend(
        blend(
            blend(gravel, loose_sand(sort), sand),
            alluvial(sort),
            ditch * (1. - 0.7 * spill),
        ),
        under.mix,
        // Wheels sweep their own paths clean, and what they drag along ends up beside.
        track.soiled * (1. - w.wheels),
    );
    let laid = Deposit {
        y: y + 0.6 * form * bare.max(0.85 * ditch),
        depth: 0.48 + 0.15 * d.bar + 0.07 * d.lens,
        mix: blend(road_mix, gravel, 0.55 * spill),
        pack: (0.27 + 0.19 * w.wheels + 0.11 * sort + 0.06 * d.fines)
            * (1. - 0.6 * ditch)
            * (1. - 0.52 * wet),
        moisture: (0.09 + 0.17 * (1. - sort) + 0.13 * d.bar - 0.135 * w.road
            + 0.30 * ditch
            + 0.56 * wet)
            .clamp(0.025, 1.),
        snow: under.snow * (1. - bare),
        substrate: [0.5 + 0.32 * d.bar, 0.3],
        ..under
    };
    (laid, share)
}

// The proof reach is held behind a gravel control sill. A single horizontal
// water table at 0.455 m must never drown the valley 50 km downstream.
fn pool_radius_sq(x: f64, z: f64) -> f64 {
    (x / 30.).powi(2) + ((z - 16.2) / 16.).powi(2)
}

/// Whether a cell lies in the pool of the ford.
pub(crate) fn contains_water(c: [i128; 2]) -> bool {
    if c[0].unsigned_abs() > 256 || c[1].unsigned_abs() > 256 {
        return false;
    }
    let [x, z] = c.map(|v| (v as f64 + 0.5) * CELL);
    pool_radius_sq(x, z) <= 1.
}

/// How a place lies in the valley, for whatever grows or gathers there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Lie {
    /// Metres above the ford.
    pub elevation: f64,
    /// Rise over run.
    pub slope: f64,
    /// Share of the water that the land around sends there, 0 to 1.
    pub wet: f64,
    /// Above 0 on ribs and below it in hollows, in units of the usual height of both.
    pub position: f64,
    /// How far the ground upwind rises over it, rad.
    pub shelter: f64,
    /// Direct sunlight over that of level ground.
    pub sun: f64,
}
pub(crate) fn lie(key: [i128; 2], seed: u32) -> Lie {
    let h = survey::ground(key, seed);
    let site = cascades::hillslope(key);
    lie_from(&h, &site)
}
fn lie_from(h: &survey::Relief, site: &Hillslope) -> Lie {
    let [east, north] = h.slope;
    let slope = east.hypot(north);
    let position = site.position * site.weight;
    let low = site.weight * (1. - smooth(0.06, 1.85, site.hand));
    Lie {
        elevation: h.elevation,
        slope,
        wet: wetness(h.convergence, low, position),
        position,
        shelter: shelter(east, site),
        sun: sunlit(north, slope, site),
    }
}
fn wetness(convergence: f64, low: f64, position: f64) -> f64 {
    let pocket = smooth(0., 1.9, -position);
    (smooth(2.4, 8.8, convergence) + 0.24 * low + 0.19 * pocket).min(1.)
}
/// At greater ranges use the tangent plane. The local horizon includes the full hundred
/// metres of shelter upstream.
fn sunlit(north: f64, slope: f64, site: &Hillslope) -> f64 {
    let plane = (1. + 1.45 * north).max(0.) / (1. + slope * slope).sqrt();
    mix(plane, site.sun, site.weight)
}
fn shelter(east: f64, site: &Hillslope) -> f64 {
    mix(-0.42 * east, site.upwind, site.weight).clamp(-0.24, 0.28)
}

/// The surveyed elevations contain the full metre-scale relief. Add
/// only gravel bedforms below that support. Exposed rock and surface
/// armour are real reductions and changes in the granular stock.
/// The second number is a slope that the land there surely stays below.
fn hillside(
    key: [i128; 2],
    d: Drift,
    h: survey::Relief,
    site: Hillslope,
    canopy: f64,
) -> (Deposit, f64) {
    let [east, north] = h.slope;
    let steep = east.hypot(north);
    let low = site.weight * (1. - smooth(0.06, 1.85, site.hand));
    let position = site.position * site.weight;
    let pocket = smooth(0., 1.9, -position);
    let wet = wetness(h.convergence, low, position);
    let seep = (smooth(5.1, 10.8, h.convergence) + 0.42 * low).min(1.);
    // Dipping beds cut by open joints. Use the bounded local phase of
    // an integral number of beds over the addressable 576 m chart.
    let cx = Point::band(key[0], 0.5, 12);
    let cz = Point::band(key[1], 0.5, 12);
    let bedding = h.elevation - cx * (39. / 576.) - cz * (12. / 576.) + 0.13 * d.bar;
    let competent = smooth(-0.67, 0.59, (std::f64::consts::TAU * bedding).sin());
    let opened = 4. * competent * (1. - competent);
    let wet_joint = 0.38 * seep + 0.27 * d.lens + 0.21 * pocket + 0.12;
    let joint = 1. - (1. - opened) * (1. - wet_joint.clamp(0., 1.));
    let face = smooth(
        0.19,
        0.50,
        steep + 0.18 * competent - 0.078 * wet + 0.083 * position,
    );
    let rubble = (0.35 + 0.31 * d.bar + 0.32 * face + 0.19 * d.lens).clamp(0., 1.);
    let (bedform, sort) = forms(d, rubble);
    let lag = (0.23 + 0.42 * sort + 0.25 * face - 0.24 * wet + 0.18 * low + 0.075 * position)
        .clamp(0., 1.);
    let fines = blend([0.12, 0.64, 0.23, 0.01], [0.06, 0.22, 0.41, 0.31], seep);
    let material = blend(fines, [0.93, 0.053, 0.017, 0.], lag);
    let cover = (0.23 + 0.24 * wet + 0.105 * d.bar + 0.072 * d.lens + 0.18 * pocket) * (1. - face);
    let sun = sunlit(north, steep, &site);
    let shelter = shelter(east, &site);
    // The survey gives a dose relative to level ground. Remove the tilt
    // already in that dose, leaving the share seen past the local skyline.
    let open = sunlit(north, steep, &Hillslope { weight: 0., ..site });
    let light = mix(1., ((site.sun + 0.1) / (open + 0.1)).min(1.), site.weight);
    let rib = mix(h.rib, site.position, site.weight);
    let water = season::snow(h.elevation, h.slope, steep, shelter, rib, canopy, light);
    let kind = snow_kind(shelter, sun);
    let snow = lies(water * 1e3 / kind[0]);
    // The forms of a neighbour are at most as high as those of the coarsest gravel, and
    // its bare rock may have none.
    let tall = grading::gravel(1., 0.).form_rms;
    let here = (1. - face) * grading::gravel(rubble, 0.).form_rms;
    let rough = (ROUGH[0] * d.ripple + ROUGH[1] * d.fines).abs() * here.max(tall - here);
    let rise = [0, 1].map(|i| h.near[i] + rough + tall * d.near[i]);
    let deposit = Deposit {
        y: h.elevation + (1. - face) * bedform,
        depth: cover,
        mix: material,
        pack: 0.08 + 0.21 * lag,
        moisture: (0.043 + 0.38 * wet + 0.24 * seep + 0.045 * d.fines + 0.18 * low).clamp(0., 1.),
        snow,
        snow_kind: kind,
        substrate: [competent, joint],
    };
    // A last digit is lost where a road or a creek could be, which changes nothing.
    (deposit, rise[0].hypot(rise[1]) / CELL * (1. + 1e-9) + 1e-9)
}

/// The ground at a cell, and a slope that it surely stays below. It is infinite near the
/// creek and the track, where nobody has worked one out.
pub(crate) fn field(key: [i128; 2], seed: u32, track: &Track, canopy: f64) -> (GroundCell, f64) {
    field_with(key, seed, track, |_| canopy)
}
/// Same as [`field`], letting a caller derive canopy shade from the already
/// evaluated survey relief and hillslope without computing either twice.
pub(crate) fn field_with(
    key: [i128; 2],
    seed: u32,
    track: &Track,
    canopy: impl FnOnce(Lie) -> f64,
) -> (GroundCell, f64) {
    let mut c = GroundCell::default();
    let d = Drift::new(key, seed);
    let h = survey::ground(key, seed);
    let site = cascades::hillslope(key);
    let shade = canopy(lie_from(&h, &site));
    let (natural, steepest) = hillside(key, d, h, site, shade);
    if key.iter().any(|q| q.unsigned_abs() > 2048) {
        natural.blend(&mut c, 1.);
        no_trace(&mut c);
        return (c, steepest);
    }
    let [x, z] = key.map(|q| (q as f64 + 0.5) * CELL);
    let creek = (x.abs() < 54. && z.abs() < 72.).then(|| Bank::new(x, z, d));
    // The unbound outer lip erodes at hollows. The core keeps its width.
    let lip = 0.12 * d.bar + 0.14 * d.lens + 0.05 * d.ripple;
    // A cell of the land beside it has a neighbour with a track.
    let way = Way::new(track, [x, z], lip);
    if creek.is_none() && way.is_none() {
        natural.blend(&mut c, 1.);
        no_trace(&mut c);
        return (c, steepest_beside(track, [x, z], steepest));
    }
    let mut land = natural;
    let mut wet = 0.;
    if let Some(bank) = &creek {
        land.y = bank.land(land.y, d);
        wet = bank.flat * (1. - smooth(0., 4.35, bank.distance));
    }
    if let Some(w) = &way {
        // Ditches run out onto the bank before they reach the water.
        let high = smooth(0.25, 0.75, land.y.min(w.height()) - STAGE);
        let dug = high * (0.8 + 0.2 * d.bar);
        land.y = w.shape(track, land.y, dug);
    }
    if let Some(bank) = &creek {
        let near = bank.flat * (1. - smooth(3., 6., bank.distance));
        land.y = mix(land.y, bank.shore(land.y), bank.flat);
        land.blend(&mut c, 1.);
        let mut laid = bank.deposit(land.y, d, land);
        laid.y = mix(land.y, laid.y, near);
        laid.blend(&mut c, near);
        // The bed has its height wherever it lies, also where its stuff ends.
        land = laid;
        land.y = c.layer.height();
    } else {
        land.blend(&mut c, 1.);
    }
    if let Some(w) = &way {
        let (laid, share) = road(track, land.y, d, w, land, wet);
        laid.blend(&mut c, share);
    }
    // A broad permeable gravel berm at the spill crest closes the
    // trial reach before the two terrain surveys diverge. It only
    // raises depressions. Existing higher land retains its profile.
    let r = pool_radius_sq(x, z);
    if (0.48..1.85).contains(&r) {
        let crest = 0.76 + 0.092 * d.bar + 0.033 * d.lens + 0.011 * d.ripple;
        let lift = (crest - c.layer.height()).max(0.)
            * smooth(0.48, 0.92, r)
            * (1. - smooth(1.08, 1.85, r));
        if lift > 0. {
            let y = c.layer.height() + lift;
            let blend = grading::road(0.5 + 0.38 * d.bar, 0.);
            for (q, g) in c.layer.soil.iter_mut().zip(blend) {
                *q += lift * g;
            }
            c.layer.bed = y - c.layer.depth();
            c.sync();
        }
    }
    if let Some(bank) = &creek {
        // Snow melts where the water keeps the gravel warm, and none lies under it.
        let pool = 1. - smooth(1., 1.4, r);
        let clear = smooth(0.4, 2.2, bank.distance) * smooth(0., 0.25, c.layer.height() - STAGE);
        let left = mix(1., clear, pool);
        c.env.snow_depth *= left;
        c.env.snow_swe *= left;
    }
    no_trace(&mut c);
    (c, f64::INFINITY)
}
/// Less snow than the height of a grain is none.
fn no_trace(c: &mut GroundCell) {
    if c.env.snow_depth < c.env.snow_grain_m {
        c.env.snow_depth = 0.;
        c.env.snow_swe = 0.;
    }
    c.sync();
}
/// Whether all four neighbours are plain land as well.
fn steepest_beside(track: &Track, [x, z]: [f64; 2], steepest: f64) -> f64 {
    let near = [[CELL, 0.], [-CELL, 0.], [0., CELL], [0., -CELL]];
    let touched = near.iter().any(|[dx, dz]| {
        let [x, z] = [x + dx, z + dz];
        // The lip never crumbles further out than this.
        (x.abs() < 54. && z.abs() < 72.) || Way::new(track, [x, z], 0.4).is_some()
    });
    if touched { f64::INFINITY } else { steepest }
}
