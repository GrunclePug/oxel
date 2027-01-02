//! What covers the ground: snow, rock, soil and what grows on it. One rule says it for
//! a cell of 14 cm and for a square of 10 km, so that a mountain which is green from the
//! shore is green under the boots. The colour of it all is that of the ground in the
//! picture, without its grain.
use crate::terrain::fine::smooth;
use crate::terrain::globe::Cause;
use crate::terrain::law::{self, Ground, log2, small_power};
use crate::terrain::tuning::Covering;
use oxel_ground::Column;
use std::f32::consts::PI;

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
    /// How far waves come up here, see [`Column::strand`].
    pub strand: f32,
    /// Share of pebbles on a beach, and of the sand that a river has brought to its mouth.
    pub stones: f32,
    pub silt: f32,
    /// Share of beach sand that wind has laid down, out of reach of the waves.
    pub loose: f32,
    /// How high the sand lies that wind has heaped up behind a beach, 0 to 1.
    pub dune: f32,
    pub bed: Option<Bed>,
    /// 1 in a river, 0 where it shapes the land no more.
    pub near: f32,
    /// Level of open and ground water, and how deep the place lies under it.
    pub level: Option<f32>,
    pub under: f32,
    /// Level of the sea or lake at the end of the way of its water.
    pub pool: f32,
    /// Noises of 9.5, 4.8 and 2.4 m.
    pub n: [f32; 3],
    pub rule: Covering,
}

/// The bed of a river up to the top of its banks.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Bed {
    /// Share of gravel, else sand, and depth below the banks, m.
    pub gravel: f32,
    pub deep: f32,
    /// 1 on a bar inside a bend.
    pub bar: f32,
    /// Height over the water of a mean day, m.
    pub over: f32,
}
impl Bed {
    /// Share of it where plants stand. They come down the banks to where the water often
    /// is, and leave the bars bare that each flood turns over.
    fn green(&self) -> f32 {
        let high = self.over / self.deep.max(0.05);
        let from = 0.06 + 0.3 * self.bar;
        smooth(from, from + 0.14, high)
    }
    /// Gravel, sand, dirt and mud on it, m. Mud stays where the water is slow.
    fn soil(&self) -> [f32; 4] {
        let t = 0.4 + 1.5 * self.deep;
        let mud = 0.08 * (1. - self.gravel) * (1. - self.bar);
        [
            0.75 * t * self.gravel,
            t * (1. - 0.75 * self.gravel - mud),
            0.,
            t * mud,
        ]
    }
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
/// °C that the air at the ground gets colder for each metre that a slope rises: 5.4 to 5.8
/// on 1000 m in the Alps (Rolland 2003).
pub const LAPSE: f32 = oxel_ground::sky::climate::LAPSE as f32;

/// A year in the air at one place.
#[derive(Clone, Copy, Debug)]
pub struct Year {
    /// Its mean, °C, and how far the warmest and the coldest day are from it.
    pub mean: f32,
    pub swing: f32,
}
impl Year {
    /// Lift the year of the belt to the height of the ground.
    pub fn at(sea: f32, swing: f32, height: f32) -> Self {
        Self {
            mean: sea - LAPSE * height.max(0.),
            swing,
        }
    }
    /// How many days are warmer than 0.9 °C, and their mean warmth.
    pub fn season(self) -> [f32; 2] {
        let x = (0.9 - self.mean) / self.swing.max(0.5);
        if x >= 1. {
            return [0., self.mean];
        }
        if x <= -1. {
            return [365., self.mean];
        }
        let half = x.acos();
        [365. * half / PI, self.mean + self.swing * half.sin() / half]
    }
    /// Mean of the three warmest months.
    pub fn summer(self) -> f32 {
        self.mean + 0.9 * self.swing
    }
    /// How well trees do, 0 to 1. The last ones stand where 94 days have a mean of 6.4 °C
    /// (Paulsen and Körner 2014), and a closed wood needs somewhat more.
    fn trees(self) -> f32 {
        let [days, warm] = self.season();
        smooth(79., 109., days) * smooth(4.9, 7.9, warm)
    }
    /// Metres of water a year that fall as snow and melt there, by the summer (Ohmura et
    /// al. 1992, 70 glaciers). Where more falls, some lasts.
    fn melts(self) -> f32 {
        let t = self.summer().max(-2.5);
        0.645 + 0.296 * t + 0.009 * t * t
    }
}

/// What grows on a slope with so much bare rock. Trees end at two thirds of the rain that
/// the air could take up. Where it is wet enough, plants hold on to rock as well. Cliffs
/// are bare but for their ledges.
pub fn growth(rain: f32, year: Year, slope: f32, rock: f32, rule: &Covering) -> Growth {
    let warm = year.mean;
    let rain = rain * rule.green as f32;
    let moist = moist(rain, warm);
    // Trees end elsewhere where somebody moves their line.
    let trees = Year {
        mean: warm + LAPSE * rule.trees as f32,
        ..year
    }
    .trees();
    let low = smooth(0.08, 0.5, moist) * smooth(-1., 3., year.summer());
    let grips = smooth(0.4, 1.1, moist);
    let cliff = (rule.cliffs as f32).tan();
    let holds = (1. - rock * (1. - 0.6 * grips))
        * (1. - (1. - 0.1 * grips) * smooth(cliff, 1.55 * cliff, slope));
    let crowns = (0.9
        * rule.woods as f32
        * smooth(0.5, 1.05, moist)
        * trees
        * (1. - 0.6 * rock)
        * (1. - smooth(0.9 * cliff, 1.5 * cliff, slope)))
    .min(1.);
    // Under a closed wood stand moss and litter, and grass where light comes through.
    let wood = smooth(0.1, 0.8, crowns);
    let green = smooth(0.22, 0.8, moist) * (0.35 + 0.65 * smooth(4., 10., year.summer()));
    let moss = smooth(0.7, 1.6, moist) * (0.12 + 0.3 * wood + 0.25 * rock);
    let litter = 0.55 * wood;
    let grass = (1. - moss - litter).max(0.);
    let all = low * holds * (rule.grass as f32).min(1.);
    // What is over goes into places that were bare.
    let all = all + (low - all).max(0.) * (rule.grass as f32 - 1.).clamp(0., 1.);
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
        strand,
        stones,
        silt,
        loose,
        dune,
        bed,
        near,
        level,
        under,
        pool,
        n,
        rule,
    } = *l;
    let year = Year::at(g.warm, g.swing, rule.lies(z));
    let warm = year.mean;
    let dry = 1. - smooth(0.15, 0.5, g.rain);
    // Soil of dry land is pale and full of sand: nothing darkens it, and wind takes the
    // fine grains away.
    let arid = 1. - smooth(0.15, 0.65, moist(g.rain * rule.green as f32, warm));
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
    let sandy = arid * (rule.sand as f32).min(1.);
    mix[2] *= 1. - 0.6 * sandy;
    mix[1] += 0.5 * arid * rule.sand as f32;
    let sum: f32 = mix.iter().map(|v| v.max(0.)).sum();
    let mut soil = mix.map(|v| v.max(0.) / sum * thick);
    let mut rock = 1. - smooth(0., 0.18, thick);
    if sand > 0. {
        // It lies on the rest and hides it, and does not mix with it.
        let hides = smooth(0.05, 0.4, sand);
        let below: f32 = soil.iter().sum();
        soil = soil.map(|v| v * (1. - hides));
        soil[1] += below * hides + sand;
        rock *= 1. - smooth(0.05, 0.3, sand);
    }
    let grown = bed.map_or(1., |b| b.green());
    if let Some(b) = bed {
        let own = b.soil();
        soil = std::array::from_fn(|i| own[i] + grown * (soil[i] - own[i]));
        rock *= grown;
    }
    let shore = z - pool;
    // Share of clean sand from the sea.
    let mut clean = 0.;
    if shore < 5. && z > -200. && level.is_some() {
        let sandy = open * (1. - smooth(3., 5., shore)) * (1. - smooth(0.35, 0.6, slope));
        let calm = (1. - open) * (1. - smooth(0.4, 1.4, shore + 0.3 * n[1]));
        let deep = smooth(-15., -60., shore);
        let t = 1.5 + 2. * open;
        // Around a mouth lies clean sand, also where it is calm.
        let (sandy, calm) = (
            sandy.max(silt * smooth(0.7, 0.1, shore)),
            // and the current keeps mud off the bed of a river.
            calm * (1. - silt) * grown,
        );
        let add = [
            t * sandy * stones,
            t * sandy * (1. - stones) * (1. - 0.6 * deep),
            0.,
            t * (calm + 0.6 * deep * open),
        ];
        let k = (sandy + calm).min(1.);
        for i in 0..4 {
            soil[i] = soil[i] * (1. - k) + add[i];
        }
        rock *= 1. - k;
        clean = sandy;
    }
    // Ground water draws up into the soil. That of a river ends where its bed does not
    // reach the land any more, and not with a step in the middle of a plain.
    let draws = |l: f32| 1. - smooth(0., 1.5, z - l);
    let sea = if z < pool + 2. && g.top > -1e4 {
        draws(pool)
    } else {
        0.
    };
    // Sand and gravel hold it for some 20 cm.
    let holds = bed.map_or(1. - 0.8 * silt.max(open) * smooth(0.1, 0.5, shore), |b| {
        grown + (1. - grown) * (1. - smooth(0.03, 0.2, b.over))
    });
    let damp = level
        .map_or(0., |l| draws(l) * smooth(0., 0.4, near))
        .max(sea)
        * holds;
    // Rain runs through sand within hours, and its top dries.
    let rains = 0.45 * (g.runoff / 0.6).min(1.) + 0.12 * smooth(0.1, 0.6, g.rain);
    let moisture = (0.04 + rains * (1. - 0.9 * clean))
        .max(damp)
        // Water that waves leave stands in the sand up to its top near the edge of the sea.
        .max(smooth(0.4, 0.15, shore) * smooth(0.1, 0.5, open))
        // Waves have wet it. Up at the line of the last high water it has dried again.
        .max(0.95 * smooth(1.1, 2., strand))
        .min(1.);
    // Snow that lasts through the summer, longest in gullies, thinner on steep ground.
    let cold = Year {
        mean: warm + LAPSE * rule.snow as f32 + 0.3 * n[0] + 0.8 * rib,
        ..year
    };
    // Where the mean of the year is above zero, more falls as rain than as snow.
    let snow = smooth(-0.3, 0.3, g.rain - cold.melts())
        * smooth(2., -1., cold.mean)
        * 2.5
        * (1. - smooth(0.7, 1.1, slope))
        * (1. - smooth(0., 0.05, under));
    // Nothing stands in water, on moving sand or where waves come.
    let clear = if under > 0. {
        0.
    } else {
        grown
            * (1. - smooth(0.05, 0.4, sand))
            * (1. - smooth(0.1, 0.4, open) * (1. - smooth(1.5, 4.5, shore + 0.4 * n[0])))
    };
    // It comes and goes in patches a few metres wide where it is neither thick nor thin.
    let patchy = (1. + 0.25 * n[0] + 0.2 * n[1]).max(0.);
    // A river feeds its banks.
    let Growth {
        turf: [grass, straw, moss, litter],
        crowns,
    } = growth(
        g.rain * (1. + 1.5 * near) * patchy,
        year,
        slope,
        rock,
        &rule,
    );
    // Floods take the trees beside it, and grass comes where they would drop leaves.
    let stays = 1. - smooth(0.6, 0.97, near);
    let turf = [grass + litter * (1. - stays), straw, moss, litter * stays];
    // The first grass of a beach stands in tufts on the sand that it holds, where other
    // plants could grow too (Huiskes 1979). Much of it is dry.
    let tufts = dune * (2. * turf.iter().sum::<f32>()).min(1.) * grown;
    let turf = std::array::from_fn(|i| {
        let own = turf[i] * clear;
        own + tufts * [0.22, 0.38, 0., 0.][i] * (1. - clear)
    });
    (
        Column {
            height: z.into(),
            soil: soil.map(f64::from),
            // What wind has laid down is loose, and waves pack the rest.
            compaction: (0.25 + 0.35 * dry * plain - 0.13 * loose).into(),
            firmness: 0.,
            moisture: moisture.into(),
            water_level: level.map(f64::from),
            snow_depth: snow.into(),
            snow_density: 330.,
            // It settled and set for months.
            snow_bond: 0.7,
            snow_grain_mm: 0.7,
            snow_water: 0.,
            asphalt: 0.,
            turf: turf.map(f64::from),
            crowns: (crowns * clear * stays).into(),
            strand: strand.into(),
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
const PAVED: [f32; 3] = [0.092, 0.0925, 0.093];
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
/// Sum of four colours, each weighed by its share.
fn weighed(colours: [[f32; 3]; 4], shares: [f64; 4]) -> [f32; 3] {
    let weighed = |k: usize| {
        colours
            .iter()
            .zip(shares)
            .map(move |(c, m)| c[k] * m as f32)
    };
    std::array::from_fn(|k| weighed(k).sum())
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
    let packed = 1. - 0.07 * c.compaction as f32;
    let soil = weighed(SOIL, c.soil).map(|v| v / all.max(1e-6) * packed);
    // A centimetre of grains hides what is below.
    let lies = (1. - (-all / 0.01).exp()) * (1. - smooth(RESTS[0], RESTS[1], slope));
    let ground = mix(mix(rock, soil, lies), PAVED, paved);
    let ground: [f32; 3] = std::array::from_fn(|k| ground[k] * (1. + (WET[k] - 1.) * wet));
    let low = c.turf.iter().sum::<f64>() as f32;
    let turf = weighed(TURF, c.turf).map(|v| v / low.max(1e-6));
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

/// Of a bed under so many metres of water, seen from above. It shows through as near by,
/// where `oxel_water::WaterLook` takes these shares of the light in a metre.
pub fn through(bed: [f32; 3], depth: f32) -> [f32; 3] {
    const LOST: [f32; 3] = [0.48, 0.1, 0.1];
    let deep = sea(depth);
    std::array::from_fn(|k| deep[k] + (bed[k] - deep[k]) * (-LOST[k] * depth).exp())
}
/// Of sand under so many metres of water.
pub(crate) fn shoal(depth: f32) -> [f32; 3] {
    through(std::array::from_fn(|k| SOIL[1][k] * WET[k]), depth)
}

/// A square of land from afar, as wide as somebody asks for.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Square {
    /// Height over the sea, m.
    pub z: f32,
    /// Rise over run of the whole, and the spread of that inside along each axis.
    pub slope: f32,
    pub rough: f32,
    /// Share of blown sand on four equal parts before accounting for slope.
    pub sand: [f32; 4],
    /// What waves reach of it, 0 to 1.
    pub open: f32,
}
/// The mean colour of land whose slope is known for squares of some width only.
pub(crate) fn from_afar(c: &Cause, square: Square, rule: Covering) -> [f32; 3] {
    let Square {
        z,
        slope,
        rough,
        sand,
        open,
    } = square;
    let celsius = f64::from(c.warm) - 0.0065 * 0.6 * f64::from(z.max(0.));
    let g = Ground {
        top: c.top,
        lift: c.lift,
        rock: small_power(c.rain.clamp(0.15, 3.)),
        runoff: law::runoff(c.rain.into(), celsius) as f32,
        rain: c.rain,
        warm: c.warm,
        swing: c.swing,
        inland: c.inland,
        ..Ground::default()
    };
    let dry = rule.has_dried(z);
    let mut sum = [0.; 3];
    // The mean over a normal spread, at the points where a cubic is exact.
    // Banks and bars stand some metres out of a plain at the level of the sea, so little of
    // it is wet mud.
    let bars = [0.3, 1.2, 2.4, 4.];
    let spread = [(-1f32, -0.6f32), (-1., 0.6), (1., -0.6), (1., 0.6)];
    for (((along, n), bar), sand) in spread.into_iter().zip(bars).zip(sand) {
        let slope = (slope + along * rough).hypot(rough);
        let sand =
            crate::terrain::fine::dunes(f64::from(sand * crate::terrain::fine::retained(slope)))
                as f32;
        // The sand was deposited before the player changed the relief.
        let slope = slope * rule.steeper(z);
        let z = z + bar;
        let lie = Lie {
            z,
            slope,
            bare: bare(&g, slope, 0., [n, -n], 0.),
            open,
            // As much as the first dunes of a beach cover in the mean.
            dune: 0.3 * open * smooth(1.2, 2.4, z) * (1. - smooth(3.5, 5., z)),
            level: (z < 5. && !dry).then_some(0.),
            sand,
            n: [n, -n, 0.],
            rule,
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

    #[test]
    fn changing_relief_does_not_add_sand_to_a_hillside() {
        let c = Cause {
            rain: 0.18,
            warm: 8.,
            ..Cause::default()
        };
        let rule = Covering {
            relief: 0.,
            sea: -100.,
            ..Covering::default()
        };
        let colour = |slope, sand| {
            from_afar(
                &c,
                Square {
                    z: 500.,
                    slope,
                    rough: 0.,
                    sand: [sand; 4],
                    open: 0.,
                },
                rule,
            )
        };
        assert_eq!(colour(0.12, 1.), colour(0.12, 0.));
        assert_ne!(colour(0., 1.), colour(0., 0.));
    }

    /// Yearly rain in m and mean warmth in °C of places that everybody knows.
    #[test]
    fn known_climates_have_their_plants() {
        let rule = Covering::default();
        let at = |rain, mean, swing| growth(rain, Year { mean, swing }, 0.05, 0., &rule);
        let sahara = at(0.03, 24., 9.);
        let steppe = at(0.35, 8., 14.);
        let england = at(0.75, 10., 6.);
        let amazon = at(2.3, 27., 1.);
        let taiga = at(0.5, 1.5, 15.);
        let tundra = at(0.35, -8., 15.);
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
        let hot = Year {
            mean: 27.,
            swing: 1.,
        };
        let cliff = growth(2.3, hot, 1.5, 1., &rule);
        assert!(cliff.turf.iter().sum::<f32>() < 0.1 && cliff.crowns < 0.01);
        assert!(growth(2.3, hot, 0.7, 0.2, &rule).crowns > 0.7);
    }

    /// Where trees end and where snow lasts, m over the sea.
    #[test]
    fn trees_and_snow_end_where_they_do_on_earth() {
        let sky = crate::terrain::climate::Belts::new(
            oxel_ground::sky::planet::EARTH,
            Default::default(),
        );
        let at = |latitude, inland, height| {
            let [mean, swing] = sky.at(latitude, inland);
            Year::at(mean, swing, height)
        };
        let line = |crosses: &dyn Fn(f32) -> bool| {
            (0..320)
                .map(|k| 25. * k as f32)
                .find(|z| crosses(*z))
                .unwrap_or(8000.)
        };
        let mut off = vec![];
        // Latitude, km from the edge of the continent, and the line of trees.
        for (name, latitude, inland, real) in [
            ("Andes", 0., 300., 3700.),
            ("Mexico", 19., 200., 3950.),
            ("Alps", 46., 400., 2100.),
            ("Rocky Mountains", 40., 1200., 3400.),
            ("Oregon", 45., 50., 1800.),
            ("Taimyr", 73., 900., 0.),
            ("Japan", 36., 80., 2500.),
        ] {
            let z = line(&|z| at(latitude, inland, z).trees() < 0.5);
            println!("trees {name}: {z} m, on Earth {real} m");
            off.push((z - real).abs());
        }
        // The same with rain and snow in m of water a year, and where snow lasts.
        for (name, latitude, inland, falls, real) in [
            ("Andes", 0., 300., 1.5, 4850.),
            ("Tibet", 33., 1300., 0.4, 5700.),
            ("Alps", 46., 400., 2., 2900.),
            ("Olympic Mountains", 48., 50., 3., 1750.),
            ("Greenland", 78., 500., 0.3, 0.),
        ] {
            let z = line(&|z| {
                let year = at(latitude, inland, z);
                falls > year.melts() && year.mean < 0.5
            });
            println!("snow {name}: {z} m, on Earth {real} m");
            off.push((z - real).abs());
        }
        let mean = off.iter().sum::<f32>() / off.len() as f32;
        let most = off.iter().copied().fold(0., f32::max);
        println!("off by {mean} m in the mean, {most} m at most");
        // Absolute errors of the old latitude table, in the same order.
        let previous = [
            25., 675., 100., 525., 575., 0., 700., 75., 825., 25., 175., 0.,
        ];
        assert_eq!(off.len(), previous.len());
        for (error, limit) in off.into_iter().zip(previous) {
            assert!(error <= limit, "{error} m, previously {limit} m");
        }
    }

    #[test]
    fn a_nearer_sun_lifts_the_snow_line() {
        use oxel_ground::sky::planet::EARTH;
        let line = |distance: f64| {
            let orbit = oxel_ground::sky::Orbit {
                sun: EARTH.sun / distance.powi(2),
                ..EARTH
            };
            let [mean, swing] =
                crate::terrain::climate::Belts::new(orbit, Default::default()).at(46., 400.);
            (0..8000)
                .step_by(25)
                .find(|&z| {
                    let y = Year::at(mean, swing, z as f32);
                    y.mean < 0.5 && y.melts() < 2.
                })
                .unwrap_or(8000)
        };
        let [near, here, far] = [0.98, 1., 1.02].map(line);
        println!("Alpine snow line from near to far: {near}, {here}, {far} m");
        assert!(near > here && here > far);
    }

    /// Whoever began at the bay stood on a brown plain without a detail. Rain of the woods
    /// behind it had wet the sand, and nothing grew before the first trees.
    #[test]
    fn a_beach_is_wet_at_the_water_and_grass_stands_on_its_dunes() {
        let g = Ground {
            rain: 2.,
            runoff: 1.,
            warm: 24.,
            rock: 1.,
            ..Ground::default()
        };
        let at = |z: f32, dune: f32, g: &Ground| {
            let lie = Lie {
                z,
                slope: 0.02,
                open: 1.,
                loose: dune,
                dune,
                level: Some(0.),
                ..Lie::default()
            };
            lay(g, &lie).0
        };
        let (edge, sand, dune) = (at(0.1, 0., &g), at(1.4, 0., &g), at(2., 1., &g));
        let grown = |c: &Column| c.turf.iter().sum::<f64>();
        assert!(edge.moisture > 0.95 && sand.moisture < 0.15);
        let [wet, dry] = [&edge, &sand].map(|c| colour(c, 0.02));
        assert!(dry[1] > 1.6 * wet[1], "{dry:?} beside {wet:?}");
        assert!(grown(&edge) == 0. && grown(&sand) < 0.01, "{sand:?}");
        assert!((0.3..0.8).contains(&grown(&dune)), "{dune:?}");
        assert!(dune.crowns < 0.1 && dune.compaction < sand.compaction);
        // Where nothing else grows, no grass does.
        let desert = Ground {
            rain: 0.02,
            runoff: 0.,
            ..g
        };
        assert!(grown(&at(2., 1., &desert)) < 0.05);
    }

    /// Near by the bed of a river shows through its water, and so it does from afar. A
    /// river of the colour of the sea would begin where the ground ends.
    #[test]
    fn shallow_water_shows_its_bed_and_deep_water_does_not() {
        let [red, _, blue] = shoal(0.8);
        assert!(red > 1.5 * blue, "{red} and {blue} through 0.8 m");
        let (bed, deep) = (shoal(0.), shoal(60.));
        let same = |a: [f32; 3], b: [f32; 3]| (0..3).all(|k| (a[k] - b[k]).abs() < 1e-3);
        assert!(same(bed, std::array::from_fn(|k| SOIL[1][k] * WET[k])));
        assert!(same(deep, sea(60.)), "{deep:?} through 60 m");
    }

    /// Two colours for one thing would be a seam where the ground goes over into the
    /// picture of the planet.
    #[test]
    fn the_picture_of_the_ground_has_the_same_colours() {
        let shader = include_str!("../../../oxel-ground-render/shaders/natural/ground.wgsl");
        let scans = include_str!("../../../oxel-ground-render/shaders/natural/scans.wgsl");
        let frame = include_str!("../../../oxel-ground-render/shaders/frame.wgsl");
        let named = |name: &str| -> [f32; 3] {
            let start = format!("const {name}=vec3f(");
            let (_, rest) = [shader, scans, frame]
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
        let light = include_str!("../../../oxel-ground-render/shaders/light.wgsl");
        let asphalt = include_str!("../../../oxel-ground-render/shaders/natural/asphalt.wgsl");
        // These have no name there.
        for (text, colour) in [
            (light, SNOW[0]),
            (shader, ROCK[0]),
            (shader, ROCK[1]),
            (shader, ROCK[2]),
            (asphalt, PAVED),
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
