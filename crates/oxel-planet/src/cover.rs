//! What covers the ground: snow, rock, soil and what grows on it. One rule says it for
//! a cell of 14 cm and for a square of 10 km, so that a mountain which is green from the
//! shore is green under the boots. The colour of it all is that of the ground in the
//! picture, without its grain.
use crate::fine::smooth;
use crate::globe::Cause;
use crate::law::{self, Ground, log2, small_power};
use oxel_ground::Column;

/// The shape of the land at a place, as far as it decides what lies there. What is left
/// at its default is not there.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Lie {
    /// Height over the sea, m.
    pub z: f32,
    /// Rise over run without the small relief.
    pub slope: f32,
    /// Share of bare rock, see [`bare`].
    pub bare: f32,
    /// Below zero in a gully and above on a rib.
    pub rib: f32,
    /// Metres of blown sand.
    pub sand: f32,
    /// Open to the waves of the sea, 0 to 1.
    pub open: f32,
    /// Gravel and depth of the bed of a river.
    pub bed: Option<(f32, f32)>,
    /// 1 in a river, 0 where it shapes the land no more.
    pub near: f32,
    /// Level of open and ground water, and how deep the place lies under it.
    pub level: Option<f32>,
    pub under: f32,
    /// Level of the sea or lake at the end of the way of its water.
    pub pool: f32,
    /// Noises of 9.5, 4.8 and 2.4 m.
    pub n: [f32; 3],
}

/// Bare rock shows in patches from 30 degrees on, sooner on hard beds and where the
/// crust rises faster than soil forms. `beds` is how much harder than the mean they are.
pub(crate) fn bare(g: &Ground, slope: f32, rib: f32, n: [f32; 2], beds: f32) -> f32 {
    let p0 = if g.rain < 0.25 {
        0.03
    } else {
        0.1 + 0.5 * g.runoff.min(1.)
    };
    let wear = g.lift.max(0.002);
    smooth(
        0.58,
        1.05,
        slope
            + 0.12 * rib
            + 0.07 * n[0]
            + 0.05 * n[1]
            + 0.12 * (log2(wear / p0) * 0.3).clamp(-1., 1.)
            + 0.10 * beds,
    )
}

/// Rain over what the air could take up in a year: below 0.2 a desert, up to 0.5 a
/// steppe, above 0.65 humid (UNEP 1992). `warm` is the mean of the year in °C.
pub fn moist(rain: f32, warm: f32) -> f32 {
    rain / (0.055 * (warm + 5.)).clamp(0.05, 2.1)
}

/// Shares of the area under grass, dry grass, moss and litter, and under crowns of trees.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Growth {
    pub turf: [f32; 4],
    pub crowns: f32,
}
/// What grows on a slope with so much bare rock. Trees end near a yearly mean of 0 °C,
/// and at two thirds of the rain that the air could take up. Where it is wet enough,
/// plants hold on to rock as well, up to 45 degrees. Cliffs are bare but for their ledges.
pub fn growth(rain: f32, warm: f32, slope: f32, rock: f32) -> Growth {
    let moist = moist(rain, warm);
    let low = smooth(0.08, 0.5, moist) * smooth(-9., -3., warm);
    let grips = smooth(0.4, 1.1, moist);
    let holds =
        (1. - rock * (1. - 0.6 * grips)) * (1. - (1. - 0.1 * grips) * smooth(0.85, 1.3, slope));
    let crowns = 0.9
        * smooth(0.5, 1.05, moist)
        * smooth(-1.5, 2.5, warm)
        * (1. - 0.6 * rock)
        * (1. - smooth(0.75, 1.25, slope));
    // Under a closed wood stand moss and litter, and grass where light comes through.
    let wood = smooth(0.1, 0.8, crowns);
    let green = smooth(0.22, 0.8, moist) * (0.35 + 0.65 * smooth(-4., 5., warm));
    let moss = smooth(0.7, 1.6, moist) * (0.12 + 0.3 * wood + 0.25 * rock);
    let litter = 0.55 * wood;
    let grass = (1. - moss - litter).max(0.);
    let all = low * holds;
    Growth {
        turf: [grass * green, grass * (1. - green), moss, litter].map(|v| all * v),
        crowns,
    }
}

/// What lies on the ground there, and the share of rock that shows.
pub(crate) fn lay(g: &Ground, l: &Lie) -> (Column, f32) {
    let Lie {
        z,
        slope,
        bare,
        rib,
        sand,
        open,
        bed,
        near,
        level,
        under,
        pool,
        n,
    } = *l;
    let warm = g.warm - 0.0065 * z.max(0.);
    let dry = 1. - smooth(0.15, 0.5, g.rain);
    // Soil forms at p0 e^(-h/0.5) and leaves at the rate of uplift.
    let p0 =
        0.02 + 0.08 * smooth(0.1, 0.4, g.rain) + 0.6 * g.runoff.min(1.2) * smooth(-2., 15., warm);
    let wear = g.lift.max(0.002) * (1. + 6. * slope);
    let plain = 1. - smooth(0.02, 0.09, slope);
    let thick = (0.5 * (log2(p0 / wear) * 0.693)).clamp(0.2, 3.) * (1. + 0.25 * n[1]) + 4. * plain;
    let thick = (thick * (1. - smooth(0.25, 0.8, bare + 0.12 * n[2]))).max(0.);
    // What rock turns into: by hardness, and by water and warmth.
    let ripe = (g.runoff * 1.5).min(1.) * smooth(0., 22., warm);
    let hard = (0.55 + 0.4 * (g.rock - 1.)).clamp(0.2, 0.95);
    let mut mix = [
        0.25 + 0.25 * hard + 0.25 * dry - 0.2 * ripe,
        0.35 - 0.1 * ripe,
        0.25 + 0.2 * ripe,
        0.08 + 0.12 * ripe - 0.05 * dry,
    ];
    let steep = smooth(0.35, 0.65, slope);
    mix[0] += 0.5 * steep;
    // Plains get finer away from their rivers.
    mix[0] *= 1. - 0.75 * plain * (1. - near);
    mix[2] += 0.25 * plain;
    let sum: f32 = mix.iter().map(|v| v.max(0.)).sum();
    let mut soil = mix.map(|v| v.max(0.) / sum * thick);
    let mut rock = 1. - smooth(0., 0.18, thick);
    if sand > 0. {
        soil[1] += sand;
        rock *= 1. - smooth(0.05, 0.3, sand);
    }
    if let Some((gravel, deep)) = bed {
        let t = 0.4 + 1.5 * deep;
        soil = [
            0.75 * t * gravel,
            t * (1. - 0.75 * gravel),
            0.,
            0.15 * t * near * (1. - gravel),
        ];
        rock = 0.;
    }
    let shore = z - pool;
    if shore < 5. && z > -200. && level.is_some() {
        let sandy = open * (1. - smooth(3., 5., shore)) * (1. - smooth(0.35, 0.6, slope));
        let calm = (1. - open) * (1. - smooth(0.4, 1.4, shore + 0.3 * n[1]));
        let deep = smooth(-15., -60., shore);
        let t = 1.5 + 2. * open;
        let add = [
            0.,
            t * sandy * (1. - 0.6 * deep),
            0.,
            t * (calm + 0.6 * deep * open),
        ];
        let k = (sandy + calm).min(1.);
        for i in 0..4 {
            soil[i] = soil[i] * (1. - k) + add[i];
        }
        rock *= 1. - k;
    }
    // Ground water draws up into the soil. That of a river ends where its bed does not
    // reach the land any more, and not with a step in the middle of a plain.
    let draws = |l: f32| 1. - smooth(0., 1.5, z - l);
    let sea = if z < pool + 2. && g.top > -1e4 {
        draws(pool)
    } else {
        0.
    };
    let damp = level
        .map_or(0., |l| draws(l) * smooth(0., 0.4, near))
        .max(sea);
    let moisture = (0.04 + 0.45 * (g.runoff / 0.6).min(1.) + 0.12 * smooth(0.1, 0.6, g.rain))
        .max(damp)
        .min(1.);
    // Snow that lasts most of the year, longest in gullies, thinner on
    // steep ground.
    let snow = smooth(0., -9., warm + 0.3 * n[0] + 0.8 * rib)
        * 2.5
        * (1. - smooth(0.7, 1.1, slope))
        * smooth(0.02, 0.4, g.rain)
        * (1. - smooth(0., 0.05, under));
    // Nothing stands in water, on moving sand or where waves come.
    let clear = if bed.is_some() || under > 0. {
        0.
    } else {
        (1. - smooth(0.05, 0.4, sand))
            * (1. - smooth(0.1, 0.4, open) * (1. - smooth(1.5, 4.5, shore + 0.4 * n[0])))
    };
    // It comes and goes in patches a few metres wide where it is neither thick nor thin.
    let patchy = (1. + 0.25 * n[0] + 0.2 * n[1]).max(0.);
    // A river feeds its banks.
    let Growth {
        turf: [grass, straw, moss, litter],
        crowns,
    } = growth(g.rain * (1. + 1.5 * near) * patchy, warm, slope, rock);
    // Floods take the trees beside it, and grass comes where they would drop leaves.
    let stays = 1. - smooth(0.2, 0.6, near);
    let turf = [grass + litter * (1. - stays), straw, moss, litter * stays];
    (
        Column {
            height: z.into(),
            soil: soil.map(f64::from),
            compaction: (0.25 + 0.35 * dry * plain).into(),
            moisture: moisture.into(),
            water_level: level.map(f64::from),
            snow_depth: snow.into(),
            snow_density: 330.,
            // It settled and set for months.
            snow_bond: 0.7,
            snow_grain_mm: 0.7,
            snow_water: 0.,
            asphalt: 0.,
            turf: turf.map(|t| (t * clear).into()),
            crowns: (crowns * clear * stays).into(),
            steepest: f64::INFINITY,
            hardness: hard.into(),
            joints: (0.2 + 0.3 * smooth(0.02, 0.5, g.lift)).into(),
        },
        rock,
    )
}

/// Gravel, sand, dirt and mud, as `MINERAL_*` in `frame.wgsl` has them.
const SOIL: [[f32; 3]; 4] = [
    [0.183, 0.166, 0.144],
    [0.44, 0.345, 0.235],
    [0.185, 0.125, 0.078],
    [0.098, 0.066, 0.044],
];
/// What is left of them when their pores are full.
const WET: [f32; 3] = [0.41, 0.37, 0.34];
/// Friable rock, solid rock, and the cracks in both.
const ROCK: [[f32; 3]; 3] = [
    [0.20, 0.135, 0.09],
    [0.36, 0.31, 0.26],
    [0.075, 0.05, 0.036],
];
const PAVED: [f32; 3] = [0.062, 0.062, 0.063];
/// Grass, dry grass, moss and litter.
const TURF: [[f32; 3]; 4] = [
    [0.060, 0.088, 0.027],
    [0.215, 0.165, 0.085],
    [0.050, 0.066, 0.018],
    [0.095, 0.060, 0.034],
];
const CROWNS: [f32; 3] = [0.040, 0.062, 0.026];
/// Snow of 150 kg/m³, and of 550 kg/m³.
const SNOW: [[f32; 3]; 2] = [[0.90, 0.92, 0.94], [0.80, 0.845, 0.875]];
/// Loose soil rests up to this slope. Steeper faces are rock.
const RESTS: [f32; 2] = [0.45, 0.65];

fn mix(a: [f32; 3], b: [f32; 3], t: f32) -> [f32; 3] {
    std::array::from_fn(|k| a[k] + (b[k] - a[k]) * t)
}
/// Share of the light that ground sends back which rises by `slope`, linear, without
/// water on it.
pub fn colour(c: &Column, slope: f32) -> [f32; 3] {
    let all = c.soil.iter().sum::<f64>() as f32;
    // The first water darkens the most (Lobell and Asner 2002).
    let wet = (-4. * c.moisture as f32).exp_m1() / (-4_f32).exp_m1();
    let paved = c.asphalt as f32;
    let rock = mix(
        mix(ROCK[0], ROCK[1], c.hardness as f32),
        ROCK[2],
        0.33 * c.joints as f32,
    );
    let soil: [f32; 3] = std::array::from_fn(|k| {
        SOIL.iter()
            .zip(c.soil)
            .map(|(s, m)| s[k] * m as f32)
            .sum::<f32>()
            / all.max(1e-6)
            * (1. - 0.07 * c.compaction as f32)
    });
    // A centimetre of grains hides what is below.
    let lies = (1. - (-all / 0.01).exp()) * (1. - smooth(RESTS[0], RESTS[1], slope));
    let ground = mix(mix(rock, soil, lies), PAVED, paved);
    let ground: [f32; 3] = std::array::from_fn(|k| ground[k] * (1. + (WET[k] - 1.) * wet));
    let low = c.turf.iter().sum::<f64>() as f32;
    let turf: [f32; 3] = std::array::from_fn(|k| {
        TURF.iter()
            .zip(c.turf)
            .map(|(s, m)| s[k] * m as f32)
            .sum::<f32>()
            / low.max(1e-6)
    });
    let snow = (c.snow_depth as f32 / 0.03).min(1.);
    let settled = ((c.snow_density as f32 - 150.) / 400.).clamp(0., 1.);
    let white = mix(SNOW[0], SNOW[1], settled);
    let open = mix(mix(ground, turf, low.min(1.)), white, snow);
    mix(open, CROWNS, c.crowns as f32 * (1. - 0.4 * snow))
}

/// Of the sea bed through so many metres of water, seen from above. Deep water is that of
/// the open sea with 0.1 to 0.3 mg of chlorophyll in a cubic metre (Morel and Maritorena
/// 2001), and little of the bed is left to see below 30 m.
pub fn sea(depth: f32) -> [f32; 3] {
    mix(
        [0.001, 0.005, 0.020],
        [0.02, 0.09, 0.12],
        (-depth / 10.).exp(),
    )
}

/// The mean colour of land whose slope is known for squares of some width only, and
/// which is rougher inside them: `slope` is that of the square, and `rough` the spread of
/// the slope inside it along each axis.
pub(crate) fn from_afar(c: &Cause, z: f32, slope: f32, rough: f32) -> [f32; 3] {
    let celsius = f64::from(c.warm) - 0.0065 * 0.6 * f64::from(z.max(0.));
    let g = Ground {
        top: c.top,
        lift: c.lift,
        rock: small_power(c.rain.clamp(0.15, 3.)),
        runoff: law::runoff(c.rain.into(), celsius) as f32,
        rain: c.rain,
        warm: c.warm,
        ..Ground::default()
    };
    let mut sum = [0.; 3];
    // The mean over a normal spread, at the points where a cubic is exact.
    // Banks and bars stand some metres out of a plain at the level of the sea, so little of
    // it is wet mud.
    let bars = [0.3, 1.2, 2.4, 4.];
    let spread = [(-1f32, -0.6f32), (-1., 0.6), (1., -0.6), (1., 0.6)];
    for ((along, n), bar) in spread.into_iter().zip(bars) {
        let slope = (slope + along * rough).hypot(rough);
        let z = z + bar;
        let lie = Lie {
            z,
            slope,
            bare: bare(&g, slope, 0., [n, -n], 0.),
            // Half of all low coasts are open to waves.
            open: if z < 5. { 0.5 } else { 0. },
            level: (z < 5.).then_some(0.),
            n: [n, -n, 0.],
            ..Lie::default()
        };
        let own = colour(&lay(&g, &lie).0, slope);
        (0..3).for_each(|k| sum[k] += 0.25 * own[k]);
    }
    sum
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Yearly rain in m and mean warmth in °C of places that everybody knows.
    #[test]
    fn known_climates_have_their_plants() {
        let at = |rain, warm| growth(rain, warm, 0.05, 0.);
        let sahara = at(0.03, 24.);
        let steppe = at(0.35, 8.);
        let england = at(0.75, 10.);
        let amazon = at(2.3, 27.);
        let taiga = at(0.5, 1.5);
        let tundra = at(0.35, -5.);
        assert!(sahara.turf.iter().sum::<f32>() < 0.02 && sahara.crowns < 0.01);
        assert!(steppe.turf[1] > 0.25 && steppe.crowns < 0.35, "{steppe:?}");
        assert!(england.turf[0] > 0.2 && england.crowns > 0.5, "{england:?}");
        assert!(amazon.crowns > 0.8, "{amazon:?}");
        assert!(taiga.crowns > 0.4 && taiga.turf[2] > 0.1, "{taiga:?}");
        assert!(
            tundra.crowns < 0.02 && tundra.turf.iter().sum::<f32>() > 0.3,
            "{tundra:?}"
        );
        // A wet cliff shows its rock, and a wooded slope of 35 degrees does not.
        let cliff = growth(2.3, 27., 1.5, 1.);
        assert!(cliff.turf.iter().sum::<f32>() < 0.1 && cliff.crowns < 0.01);
        assert!(growth(2.3, 27., 0.7, 0.2).crowns > 0.7);
    }

    /// Two colours for one thing would be a seam where the ground goes over into the
    /// picture of the planet.
    #[test]
    fn the_picture_of_the_ground_has_the_same_colours() {
        let shader = include_str!("../../oxel-ground-render/shaders/natural/ground.wgsl");
        let frame = include_str!("../../oxel-ground-render/shaders/frame.wgsl");
        let named = |name: &str| -> [f32; 3] {
            let start = format!("const {name}=vec3f(");
            let (_, rest) = [shader, frame]
                .iter()
                .find_map(|text| text.split_once(&start))
                .expect(name);
            let (three, _) = rest.split_once(')').expect(name);
            let all: Vec<f32> = three.split(',').map(|v| v.parse().expect(name)).collect();
            all.try_into().expect(name)
        };
        let soil = [
            "MINERAL_STONE",
            "MINERAL_SAND",
            "MINERAL_DIRT",
            "MINERAL_MUD",
        ]
        .map(named);
        assert_eq!(soil, SOIL);
        let turf = ["NAT_GREEN", "NAT_STRAW", "NAT_MOSS", "NAT_LITTER"].map(named);
        assert_eq!(turf, TURF);
        assert_eq!(named("NAT_WET"), WET);
        assert_eq!(named("NAT_CROWNS"), CROWNS);
        assert_eq!(named("NAT_OLD_SNOW"), SNOW[1]);
        let light = include_str!("../../oxel-ground-render/shaders/light.wgsl");
        // These have no name there.
        for (text, colour) in [
            (light, SNOW[0]),
            (shader, ROCK[0]),
            (shader, ROCK[1]),
            (shader, ROCK[2]),
            (shader, PAVED),
        ] {
            let has = text.split("vec3f(").skip(1).any(|rest| {
                let three = rest.split(')').next().expect("a split has one part");
                let all: Vec<_> = three.split(',').map(|v| v.trim().parse::<f32>()).collect();
                all == colour.map(Ok)
            });
            assert!(has, "{colour:?}");
        }
    }
}
