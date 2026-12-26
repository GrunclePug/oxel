//! Physical initial conditions at the road crossings. The wading profile is
//! a measured *wetted* cross section. The dry banks, local road, gravel bar,
//! and folds are design choices within the measured terrain in survey.rs.
//! No dependence on the camera, solver resolution, LOD or elapsed time.
use super::{
    cascades::{self, Hillslope},
    lattice::{Point, mix, smooth},
    survey,
};
use oxel_ground::{CELL, GroundCell};
use oxel_soil::native::{Layer, grading};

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
}
impl Drift {
    fn new(grid: [i128; 2], seed: u32) -> Self {
        let p = Point::new(grid[0], grid[1], 0.5, 0.5);
        Self {
            bar: p.noise(6, seed ^ 0x74ac),
            lens: p.noise(4, seed ^ 0x876b),
            ripple: p.noise(2, seed ^ 0x6148),
            fines: p.noise(1, seed ^ 0xaf13),
        }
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
    let [soft, slab, crust] = [[110., 0., 0.3e-3], [260., 0.45, 0.3e-3], [400., 1., 1.5e-3]];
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

/// The graded route has a central crown, shoulders and compressed wheel
/// paths. Beyond the ford the track follows a changing bank elevation.
struct Way {
    distance: f64,
    road: f64,
    wheels: f64,
    shoulder: f64,
}
impl Way {
    fn new(x: f64, z: f64, d: Drift) -> Self {
        let beyond = smooth(19., 43., z);
        let centre = 0.27 * (0.17 * (z + 4.)).sin() + beyond * (5.5 + 4.5 * (0.11 * z - 4.7).sin())
            - 3.5 * smooth(6., 37., -z);
        let a = (x - centre).abs();
        // The unbound outer lip erodes at hollows. Retain the compressed
        // core width for the vehicle, varying only the turnout and berm.
        let widening =
            0.28 * d.bar + 0.08 * d.lens + 0.05 * d.fines + 0.34 * smooth(0.28, 0.85, d.lens);
        let shoulder = a - 1.92 - 0.15 * d.lens - 0.08 * d.ripple - widening;
        Self {
            distance: a,
            road: 1. - smooth(-0.34, 0.57, shoulder),
            wheels: 1. - smooth(0.08, 0.39, (a - 0.84).abs()),
            shoulder: 1. - smooth(0., 0.89, shoulder.abs()),
        }
    }
}

/// An eroded bedded rock spur. More resistant beds form overhang-free
/// steps, support less loose sediment and expose joints at transitions.
/// Bed dips and joint coordinates are local design parameters.
struct Spur {
    height: f64,
    rock: f64,
    joints: f64,
}
fn spur(x: f64, z: f64, head: f64, d: Drift) -> Spur {
    let dip = 0.145 * x + 0.077 * z;
    let fold = head - dip + 0.22 * d.bar + 0.045 * d.lens;
    let bed = 0.76 * (fold * 5.75).sin() + 0.24 * (fold * 13.1 + 0.22).sin();
    let hard = smooth(-0.71, 0.59, bed);
    let contacts = 4. * hard * (1. - hard);
    let joint = smooth(
        0.60,
        0.95,
        (0.73 * x - 0.46 * z + d.lens * 0.38).sin().abs(),
    );
    let openness = 1. - (1. - contacts) * (1. - 0.65 * joint);
    let height = 0.22 * hard - 0.066 * joint + 0.051 * d.lens + 0.012 * d.ripple;
    Spur {
        height,
        rock: hard,
        joints: openness,
    }
}

/// Measured gravel bedform RMS is separate from unresolved grain RMS.
/// Larger grains preferentially armour shoal crests. The stochastic field
/// supplies the along-channel spacing and disturbance of successive forms.
fn forms(d: Drift, coarse: f64) -> (f64, f64) {
    let relief = (1.55 * d.ripple + 0.85 * d.fines).clamp(-1., 1.);
    let g = grading::gravel(coarse, relief);
    let rough = g.form_rms * (1.92 * d.ripple + 1.23 * d.fines);
    (rough, ((g.d84 - 0.025) / 0.064).clamp(0., 1.))
}

/// Bar crest at the road, an asymmetrical surveyed slot east of the bar,
/// then a widening meander. The reference station remains unchanged under
/// every seed. The wider valley, point bar and terrace are design geometry.
fn ford(x: f64, z: f64, d: Drift, w: Way, site: Hillslope) -> Deposit {
    const STAGE: f64 = 0.455;
    let downstream = smooth(0., 23., -x);
    let upstream = smooth(0., 24., x - GAUGE);
    let datum = 1. - smooth(0.12, 5.65, (x - GAUGE).abs());
    let bend = (upstream + downstream)
        * (3.75 * (0.122 * x + 0.6).sin() + 1.26 * d.bar + 0.19 * d.lens)
        + (1. - datum) * (0.59 * d.bar + 0.14 * d.lens + 0.042 * d.ripple);
    let channel = z - 16.2 - bend;
    let right = channel > 0.;
    let shore = channel.abs() - 0.5 * WIDTH;
    let distance = shore.max(0.);
    let bar = 1. - smooth(1.3, 6.7, x.abs());
    let crossing = 0.21 + 0.032 * d.bar + 0.021 * d.lens;
    let thalweg = mix(0.415 + 0.043 * d.bar, crossing, bar);
    let shore_depth = thalweg * (1. - smooth(0.7, 3.00, channel.abs()));
    let cut_depth = section(0.5 * WIDTH - channel);
    let bed_depth = mix(shore_depth, cut_depth, datum);

    // Swale outside the cutbank and a convex alluvial shoulder on the
    // opposite side. No vertical step in stage through the transition.
    let bank_start = 0.5 * CELL;
    let terrace = smooth(bank_start, 5.8 + 1.15 * d.bar, distance);
    let side_grade = if right { 0.121 } else { 0.031 };
    let high = side_grade * (distance - 5.4).max(0.);
    let edge = (1. - datum) * smooth(0., 0.95, distance);
    let shoulder = 0.22 * edge + 0.46 * terrace + high;
    let lens = 0.105 * d.lens + 0.036 * d.ripple + 0.010 * d.fines;
    let relief = 0.48 * d.bar + 0.48 + lens;
    let graded = 1. - w.road;
    let bench = if right { 1. } else { 0.68 };
    let fold = 0.32 * x + 0.095 * z + 0.3 * d.bar;
    let ledge = 0.45 + 0.55 * smooth(-0.88, 0.54, fold.sin() + 0.21 * d.lens);
    let spur_height = smooth(3., 12., w.distance)
        * smooth(1.8, 10., distance)
        * (2.85 + 1.82 * d.bar)
        * ledge
        * bench;
    // A straddling lane already has its partial width in the measured
    // integral. Dry talus starts beyond that lane.
    let talus = graded * smooth(bank_start, 3.1, distance) * (relief.max(0.) + 0.18 * w.shoulder);
    let apron = 0.17 * w.shoulder + 0.082 * (1. - w.wheels) * w.road;
    let coarse = (0.53 + 0.37 * d.lens + 0.18 * d.bar - 0.37 * w.wheels).clamp(0., 1.);
    let (form, sort) = forms(d, coarse);
    let bar_wash = 1. - smooth(0., 4.35, distance);
    // The northern side drain leaves the lidar trace at the road cut.
    // Carry its invert past the lip to the channel instead of stopping
    // the wet streak at the edge of the graded shoulders. A tributary
    // reaches the left bank under the opposite exposure.
    let hollow = 1. - smooth(0.04, 0.81, site.hand);
    let cut = if right {
        x - 4.55 - (z - 23.) * 0.19 - 0.66 * (0.34 * z).sin()
    } else {
        // The upstream drain turns along the western toe of the road.
        // A straight continuation of its mouth would cut both wheel paths.
        x + 5.05 - 2.1 * ((13.5 - z) * 0.145).tanh() + 0.44 * (z * 0.51).sin()
    };
    let cross = (cut + 0.33 * d.lens + 0.090 * d.ripple).abs();
    let gutter = smooth(1.4, 2.5, w.distance)
        * (1. - smooth(0.15, 1.19 + 0.44 * hollow, cross))
        * (1. - smooth(12., 22., distance))
        * smooth(bank_start, 0.96, distance);
    let scour_fan = (1. - smooth(0.36, 2.45, cross)) * (1. - smooth(0., 3.1, distance));
    let apron_rill =
        smooth(1.77, 3.6, w.distance) * terrace * hollow * smooth(-0.3, 1.1, -site.position);
    let cut_fraction = 1. - (1. - 0.83 * gutter) * (1. - 0.55 * apron_rill);
    let relief_m = (shoulder + talus + spur_height + apron * terrace) * (1. - cut_fraction);
    let tooth = spur(x, z, relief_m, d);
    let exposed = smooth(
        0.24,
        1.09,
        spur_height + talus * 0.61 + 0.21 * d.lens + 0.33 * cut_fraction,
    ) * (1. - w.road);
    let bare = smooth(0.22, 0.79, exposed * (0.63 + 0.37 * tooth.rock));
    let rise = (relief_m + exposed * tooth.height + graded * terrace * 0.048 * d.ripple).max(0.);
    let y = STAGE + rise - bed_depth
        + form * (1. - datum)
        + (1. - datum) * bar_wash * (0.046 * d.lens + 0.037 * d.bar) * (1. - bar);
    let hard = mix(0.5 + 0.32 * d.bar, tooth.rock, exposed);
    let cut_face = datum * (1. - smooth(0.2, 0.65, (channel - 0.5 * WIDTH).abs()));
    let stripped = bare.max(cut_face);

    // Deposition is expressed in loose volume. Screened aggregate at the
    // shoulders, a sand-rich wheel path, a coarser channel lag and worn fines.
    let gravel = grading::road(0.5 + 0.42 * d.bar + 0.24 * d.lens, w.shoulder);
    let alluvial = [
        0.51 + 0.34 * sort,
        0.39 - 0.29 * sort,
        0.067 - 0.025 * sort,
        0.033 - 0.025 * sort,
    ];
    let loose_sand = [0.077 + 0.12 * sort, 0.858 - 0.12 * sort, 0.053, 0.012];
    let sand =
        (0.43 + 0.30 * w.wheels + 0.25 * d.bar - 0.24 * d.lens - 0.21 * sort).clamp(0.04, 0.96);
    let terraced = blend(gravel, alluvial, (0.65 * exposed + 0.32 * sort).min(1.));
    let road = blend(gravel, loose_sand, sand);
    let deposit = blend(terraced, road, w.road);
    let lag = blend(alluvial, loose_sand, 0.14 + 0.49 * bar + 0.16 * d.lens);
    let wash = (0.65 * scour_fan + 0.52 * cut_fraction).min(1.);
    let mix4 = blend(blend(deposit, lag, bar_wash), alluvial, wash);
    let packing = (0.08 + 0.19 * w.road + 0.19 * w.wheels + 0.11 * sort + 0.06 * d.fines)
        * (1. - 0.52 * bar_wash);
    let moisture = (0.09 + 0.17 * (1. - sort) + 0.13 * d.bar + 0.56 * bar_wash - 0.135 * w.road
        + 0.53 * cut_fraction
        + 0.18 * wash)
        .clamp(0.025, 1.);
    let depth = mix(
        0.48 + 0.15 * d.bar + 0.07 * d.lens,
        0.0006 + 0.001 * tooth.joints,
        stripped,
    );

    // Wind redistribution over the two shoulders. Sheltered hollows retain
    // snow; exposed, jointly eroded and travelled surfaces lose accumulation.
    let shelter = 0.046 + 0.101 * d.bar - 0.088 * d.lens - 0.025 * d.ripple - 0.012 * d.fines
        + 0.35 * site.upwind
        - 0.020 * site.position
        + 0.125 * (1. - site.sun);
    let windrow = 0.24
        * w.shoulder
        * smooth(-0.34, 0.61, 0.05 * z + 0.42 * x + d.lens - 0.43)
        * smooth(-0.45, 0.36, d.bar + 0.25 * d.ripple);
    let scour = 0.22 * w.road
        + 0.16 * stripped
        + 0.074 * exposed * tooth.rock
        + 0.17 * cut_fraction
        + 0.052 * wash;
    let snow = (shelter + windrow - scour).max(0.) * smooth(0.10, 0.79, y - STAGE);
    Deposit {
        y,
        depth,
        mix: mix4,
        pack: packing,
        moisture,
        snow,
        snow_kind: snow_kind(site.upwind, site.sun),
        substrate: [hard, tooth.joints],
    }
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

/// The surveyed elevations contain the full metre-scale relief. Add
/// only gravel bedforms below that support. Exposed rock and surface
/// armour are real reductions and changes in the granular stock.
fn hillside(key: [i128; 2], d: Drift, seed: u32, site: Hillslope) -> Deposit {
    let h = survey::ground(key, seed);
    let [east, north] = h.slope;
    let steep = east.hypot(north);
    let low = site.weight * (1. - smooth(0.06, 1.85, site.hand));
    let position = site.position * site.weight;
    let pocket = smooth(0., 1.9, -position);
    let wet = (smooth(2.4, 8.8, h.convergence) + 0.24 * low + 0.19 * pocket).min(1.);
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
    // An idealized late-season snowfall followed by melt on exposed
    // south-facing surfaces. All terms are vertical snow depth in m.
    // At greater ranges use the tangent plane. The local horizon
    // includes the full hundred metres of shelter upstream.
    let sun = mix(
        (1. + 1.45 * north).max(0.) / (1. + steep * steep).sqrt(),
        site.sun,
        site.weight,
    );
    let shelter = mix(-0.42 * east, site.upwind, site.weight).clamp(-0.24, 0.28);
    let lift = smooth(-45., 820., h.elevation);
    let drift = 0.053 * d.bar - 0.045 * d.lens + 0.011 * d.ripple + 0.023 * wet + 0.33 * shelter
        - 0.014 * position;
    let supply = 0.128 + drift + 0.26 * lift;
    let melt = 0.124 * sun + 0.050 * seep + 0.064 * face + 0.029 * low;
    let snow = (supply - melt).max(0.) * (1. - smooth(0.34, 0.78, steep));
    Deposit {
        y: h.elevation + (1. - face) * bedform,
        depth: cover,
        mix: material,
        pack: 0.08 + 0.21 * lag,
        moisture: (0.043 + 0.38 * wet + 0.24 * seep + 0.045 * d.fines + 0.18 * low).clamp(0., 1.),
        snow,
        snow_kind: snow_kind(shelter, sun),
        substrate: [competent, joint],
    }
}

pub(crate) fn field(key: [i128; 2], seed: u32) -> GroundCell {
    let mut c = GroundCell::default();
    let d = Drift::new(key, seed);
    let site = cascades::hillslope(key);
    if key[0].unsigned_abs() < 384 && key[1].unsigned_abs() < 512 {
        let [x, z] = key.map(|q| (q as f64 + 0.5) * CELL);
        let w = Way::new(x, z, d);
        let reach = (1. - smooth(20., 42., x.abs())) * (1. - smooth(7., 21., (z - 16.2).abs()));
        let track = (1. - smooth(3., 11., w.distance)) * (1. - smooth(23., 50., (z - 16.2).abs()));
        let influence = 1. - (1. - track) * (1. - reach);
        if influence < 1. {
            hillside(key, d, seed, site).blend(&mut c, 1.);
        }
        if influence > 0. {
            ford(x, z, d, w, site).blend(&mut c, influence);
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
    } else {
        hillside(key, d, seed, site).blend(&mut c, 1.);
    }
    c
}
