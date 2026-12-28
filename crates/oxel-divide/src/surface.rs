//! Metric terrain initial conditions shared by the active grid and distant mesh.
//! Shape parameters describe authored landscapes, not constitutive coefficients.
use super::lattice::{Point, mix, smooth};
use super::season;
use oxel_ground::CELL;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
#[repr(C)]
pub struct Sample {
    pub elevation: f32, // top of mineral bed, metres
    pub soil: f32,      // erodible thickness, metres
    pub snow: f32,      // fresh thickness, metres
    pub water: f32,     // free water above the solid surface, metres
    pub moisture: f32,
    pub gravel: f32,
    pub sand: f32,
    pub mud: f32,     // residual fraction is dirt
    pub starter: f32, // weight of the original authored test pad
    pub rock: f32,    // exposed angular rock fraction for relief shading
    pub track: f32,
    pub vegetation: f32,
}

#[derive(Clone, Copy)]
pub struct Surface {
    seed: u32,
    scenario: u32,
}

impl Surface {
    pub fn new(seed: u32, scenario: u32) -> Self {
        Self { seed, scenario }
    }

    pub fn at(self, x: i128, z: i128) -> Sample {
        self.grid(x, z, 0.0, 0.0)
    }

    /// Grid offsets are in cells. A field samples centres at half-integer offsets.
    pub fn grid(self, ax: i128, az: i128, x: f64, z: f64) -> Sample {
        self.survey(ax, az, x, z).0
    }

    /// The bed retains its structural fabric when its cover moves.
    /// Return it alongside the stable 12-channel sampling ABI.
    pub(crate) fn survey(self, ax: i128, az: i128, x: f64, z: f64) -> (Sample, [f64; 2]) {
        let p = Point::new(ax, az, x, z);
        let n = |bits, salt| p.noise(bits, self.seed ^ salt);
        let local_x = Point::band(p.x, p.fx, 12);
        let local_z = Point::band(p.z, p.fz, 13);
        let home = p.x.unsigned_abs() < 4096 && p.z.unsigned_abs() < 4096;
        let start_x = if home {
            (p.x as f64 + p.fx) * CELL
        } else {
            1.0e6
        };
        let start_z = if home {
            (p.z as f64 + p.fz) * CELL
        } else {
            1.0e6
        };
        let start_d = start_x.abs().max(start_z.abs());
        let starter = 1.0 - smooth(8.95, 14.0, start_d);
        let shapes = [
            (12, 0x8f),
            (10, 0xe6),
            (9, 0x98),
            (8, 0xc8),
            (7, 0xe2),
            (6, 0x14),
        ]
        .map(|(bits, salt)| p.plane(bits, self.seed ^ salt));
        let scree = n(4, 0x0c);
        let grit = n(3, 0x4c);
        let fine = n(1, 0xb5);
        let approach = 1.0 - smooth(15.0, 94.0, start_d);
        let (rain, relief, width) = (0.55, 1.32, 2.35);
        // An incised trunk with broad meanders and narrow braids. The river
        // climbs out of the valley only along its banks. Stage is continuous.
        // Follow the broad ground across a four metre footprint without
        // sampling more lattices. Gravel and the cut of the track come later.
        let relief_at = |x: f64, z: f64| {
            let [range, fault, spur, fold, knoll, wash] =
                shapes.map(|[h, dx, dz]| h + dx * x + dz * z);
            let start_d = (start_x + x).abs().max((start_z + z).abs());
            let trunk = 18.0
                + (1.0 - approach) * (24.0 * range + 11.0 * fault + 3.0 * fold)
                + 1.7 * knoll
                + 0.54 * wash
                + 0.18 * scree;
            let channel = (local_z + z - trunk).abs();
            let highland = smooth(11.0, 98.0, channel) * smooth(14.0, 78.0, start_d);
            let mountain = smooth(48.0, 412.0, channel);
            let crags =
                (1.0 - (0.76 * fault + 0.45 * spur + 0.16 * fold + 0.08 * knoll).abs()).max(0.0);
            let ridge = (0.46 + 0.5 * range + 0.36 * crags + 0.09 * fold).max(0.0);
            let basin = smooth(0.0, 25.0, channel) * (1.0 - 0.7 * approach);
            let uplift = relief
                * (mountain * ridge * (16.0 + 57.0 * crags)
                    + highland
                        * (4.0 + 3.6 * spur + 2.5 * fold + 0.97 * knoll + 0.52 * wash).max(0.0));
            let hills = (0.72 + 1.1 * knoll + 0.74 * fold + 0.36 * wash).max(0.0);
            (channel, crags, uplift, basin * hills)
        };
        let (channel, crags, uplift, hills) = relief_at(0., 0.);
        let [_, _, spur, fold, knoll, wash] = shapes.map(|v| v[0]);
        let half_width = width * (1.0 + 0.23 * wash + 0.09 * grit);
        let shoal = 1.0 - smooth(half_width * 0.36, half_width + 1.2, channel);
        let floodplain = 1.0 - smooth(half_width + 0.4, half_width + 9.0, channel);
        let creek_bed = 1.0 - smooth(0.1, half_width + 1.05, channel);
        let snowfield = self.scenario != 2;
        let (stage, cut) = (0.455, 0.46);
        let rock = smooth(1.5, 19.0, uplift + fold * 2.5 + scree)
            * smooth(-0.8, 0.65, crags + wash * 0.56 + grit * 0.35);
        let trail_axis = mix(
            -3.0 + 12.0 * spur + 4.0 * fold + 1.5 * knoll,
            -5.05 + 0.14 * start_z,
            approach,
        );
        let road = (local_x - trail_axis).abs();
        let track = 1.0 - smooth(1.34, 2.36, road + 0.25 * scree + 0.10 * fine);
        let roughness = (1.0 - track * 0.88) * (1.0 - 0.68 * floodplain);
        let mut h = 0.65
            + hills
            + uplift
            + (1.0 - floodplain) * 0.08 * wash
            + roughness
                * (0.075 * scree
                    + 0.029 * grit
                    + 0.012 * fine
                    + rock * (0.53 * wash + 0.20 * scree))
            - cut * creek_bed
            - 0.038 * floodplain;
        let mut water = (stage - h).max(0.0) * floodplain;
        let mut gravel = (0.18 + 0.53 * track + 0.31 * rock + 0.17 * scree).clamp(0.04, 0.96);
        let mut sand = (0.13 + 0.19 * wash + 0.34 * shoal).clamp(0.0, 0.75);
        let mut mud =
            (0.08 + 0.8 * rain) * floodplain * (1.0 - 0.80 * track) * (1.0 - 0.52 * shoal);
        // Initial alluvium. The swift centre has a gravel lag. A sorted sand
        // apron occupies each shallow margin up to the floodplain bench.
        // These fractions define the authored site, not a fitted transport law.
        if self.scenario != 2 && self.scenario != 3 {
            let inner = smooth(0.18, 0.74, channel / half_width);
            let outer = 1.0 - smooth(1.8, 3.9, channel - half_width + 0.65 * wash);
            let alluvium = inner * outer * (0.88 + 0.11 * knoll);
            sand = mix(sand, 0.85 + 0.08 * scree, alluvium);
            gravel = mix(gravel, 0.11 - 0.04 * scree, alluvium);
            mud = mix(mud, 0.04, alluvium);
        }
        let mut cover = 0.53 + 0.11 * wash - 0.29 * rock + 0.10 * floodplain;
        // The same resistant outcrop and local relief that shape the
        // initial surface define bed competency and exposed joint fraction.
        let mut substrate = [rock, rock * smooth(0., 1., -grit)];
        if self.scenario == 3 {
            let wall = (local_x * local_x + (local_z - 7.0).powi(2)).sqrt()
                + 2.0 * knoll
                + 1.2 * wash
                + 0.31 * scree;
            let pit =
                smooth(9.0, 20.0, wall) * (1.0 - smooth(45.0, 83.0, wall)) * smooth(1.0, 7.0, road);
            let bench = ((wall - 12.0) / 6.7).clamp(0.0, 5.0);
            let face = smooth(0.12, 0.56, bench.fract());
            let foot = (bench.fract() - 0.1).abs();
            let talus = 1.0 - smooth(0.04, 0.34, foot.min(1.0 - foot));
            let ledge = face * (1.0 - smooth(0.60, 0.98, bench.fract()));
            h += pit * (bench.floor() + face) * 1.65;
            gravel = mix(gravel, 0.34 + 0.49 * ledge, 0.9 * pit);
            sand = mix(sand, talus * 0.66, pit);
            // Differentiate the smooth bench profile in the cut-normal
            // direction. The part steeper than loose fill can sustain is
            // competent bedrock, with only a thin lag of loose fragments.
            {
                let t = ((bench.fract() - 0.12) / 0.44).clamp(0., 1.);
                let slope = pit * (1.65 / (0.44 * 6.7)) * 6. * t * (1. - t);
                let cut = smooth(0.40, 0.66, slope);
                let dip = 0.019 * local_x + 0.006 * local_z;
                let seam = (std::f64::consts::TAU * (h - dip + 0.05 * wash) / 0.63).sin();
                let hard = smooth(-0.65, 0.45, seam);
                // Interbed contacts occupy the transition in resistance.
                // These are unitless authored properties, not measured UCS.
                let joint = 4. * hard * (1. - hard);
                substrate = [mix(substrate[0], hard, pit), mix(substrate[1], joint, pit)];
                cover = mix(cover, 0.0009 + 0.0016 * (1. - hard), cut);
                h += cut * (0.022 * hard + 0.013 * grit + 0.006 * fine);
                gravel = mix(gravel, 0.58 + 0.36 * hard, cut);
                sand = mix(sand, 0.31 - 0.27 * hard, cut);
                mud *= 1. - cut;
            }
            water = (stage - h).max(0.0) * floodplain;
        }
        if self.scenario == 2 {
            let coast = smooth(1.0, 7.0, local_z) * (1.0 - smooth(46.0, 128.0, local_z));
            let depth = 0.38 - smooth(4.0, 19.0, local_z) * (0.40 + 0.12 * wash);
            h = mix(h, depth, coast);
            water = mix(water, (0.38 - h).max(0.0), coast);
            sand = mix(sand, 1.0, coast);
            gravel *= 1.0 - coast;
            mud *= 1.0 - coast;
        }
        let snow = if snowfield {
            let height = |x, z| {
                let (_, _, rise, hills) = relief_at(x, z);
                rise + hills
            };
            let [w, e, s, n] = [
                height(-2., 0.),
                height(2., 0.),
                height(0., -2.),
                height(0., 2.),
            ];
            let rise = [(e - w) * 0.25, (n - s) * 0.25];
            let rib = uplift + hills - 0.25 * (w + e + s + n);
            let left = season::snow(
                h,
                rise,
                rise[0].hypot(rise[1]),
                -rise[0].clamp(-0.25, 0.25),
                rib,
                0.,
                1.,
            );
            left / 0.15 * (1. - track) * (1. - shoal) * smooth(0.46, 0.6, h)
        } else {
            0.
        };
        let wet =
            (0.045 + rain * 0.36 + 0.11 * wash + 0.38 * floodplain + 0.50 * shoal + water * 4.0)
                .clamp(0.03, 0.98);
        let vegetation = (1. - season::biome(h).ice)
            * (1.0 - track)
            * (1.0 - rock)
            * smooth(0.08, 0.40, wet)
            * (1.0 - smooth(0.55, 0.85, wet))
            * (1.0 - smooth(0.015, 0.08, snow))
            * smooth(-0.35, 0.4, wash + 0.55 * grit + 0.32 * scree);
        let norm = (gravel + sand + mud).max(1.0);
        (
            Sample {
                elevation: h as f32,
                soil: cover as f32,
                snow: snow as f32,
                water: water as f32,
                moisture: wet as f32,
                gravel: (gravel / norm) as f32,
                sand: (sand / norm) as f32,
                mud: (mud / norm) as f32,
                starter: starter as f32,
                rock: rock as f32,
                track: track as f32,
                vegetation: vegetation as f32,
            },
            substrate,
        )
    }
}
