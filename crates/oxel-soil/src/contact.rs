//! Plate resistance, stress projection and pressure-controlled wheel loading.
use super::{G, Layer, PACKING, dot, measured, pores, weighted};

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Strength {
    pub shear_pa: f64,
    pub shear_length: f64,
    pub sinkage: f64,
    pub rolling: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct Load {
    pub pressure: f64,
    pub width: f64,
    pub length: f64,
    /// Wheel travel divided by patch length, weighted by fractional coverage.
    pub exposure: f64,
    /// Depth in m to which this load presses a bed that no wheel has been on.
    pub target_sinkage: Option<f64>,
    /// Tangential impulse delivered to this cell, N s, in body xz.
    pub impulse: [f64; 2],
    /// How much lower the loading surface can still push the ground, m.
    /// Without it nothing but the ground itself limits the rut.
    pub reach: Option<f64>,
    pub dt: f64,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Rut {
    /// Permanent reduction in surface height at the contact point (m).
    pub depth: f64,
    /// Loose m³ removed from the cell to be redistributed once.
    pub displaced: [f64; 4],
    /// Tangential momentum change of the remaining mobile mass (N s).
    pub mobile_impulse: [f64; 2],
    /// Impulse carried by the supporting bed, including arrest of material
    /// pushed to stationary shoulders. Sums with mobile_impulse to Load.impulse.
    pub bed_impulse: [f64; 2],
}

/// Plate parameters from NASA TM-20250006958, table 1. Stress in Pa, width
/// and sinkage in m. The last is the displacement to 63 % of the shear strength:
/// 1 cm on firm sandy ground and 6 mm in stiff clay (Wong, Theory of Ground
/// Vehicles, section 2.4), and for sand see [`SandShearParams::gives`]. Loose gravel has no plate
/// data here: its stiffness gives the 1 cm rut and 0.02 rolling resistance
/// of a gravel road, and its shear is that of a tyre on loose stones, 0.6
/// (Wong, Theory of Ground Vehicles, table 1.1), which slide and roll long
/// before the bed itself fails.
const PLATES: [[f64; 6]; 4] = [
    [3500000., 52530., 0.9, 0., 0.6, 0.025],
    [1528430., 990., 1.1, 1040., 0.5317094317, 0.015],
    [1515040., 5270., 0.7, 1720., 0.5543090515, 0.01],
    [692150., 13190., 0.5, 4140., 0.2308681911, 0.006],
];

/// The same Thailand clay at 55 % moisture (Wong, Theory of Ground
/// Vehicles, table 2.3), the state of deep mud with its pores full. The
/// 38 % clay above stays the wet limit of coarser soils, whose grains
/// keep carrying load when the pores fill. Shear length of paddy mud with 37 %
/// of water (Xue and others 2022).
const SLURRY: [f64; 6] = [262530., 16030., 0.7, 2070., 0.1763269807, 0.0133];

/// Friction of a mass of dry sand that flows, the tangent of 31°. Two grains
/// slide on each other at 0.5, but a mass also has to climb over itself. Set by
/// how far round columns of sand run that are half as high and as high as their
/// radius (Lube and others 2004). Taller ones are held out.
pub const FLOWING_SAND: f64 = 0.600860619;
/// Soil slides freely once its speed would carry it as high as it is deep, or this high
/// in m. A choice, a few times the band in which grains shear. With the height of one
/// grain instead, a heap of loess came to rest at 38° with a step of 1/60 s and at 31°
/// with 1/120 s: friction stops 7 cm/s within the longer one, whatever pushes. From 3 cm
/// to no limit at all the heaps come out the same at any step.
pub(super) const SLIPS_M: f64 = 0.03;

/// Slopes at which heaps of damp gravel, sand, dirt and mud lie, the tangents of 42°, 42°,
/// 48° and 40°. Handbooks have 45° for damp sand and for dug earth.
pub(super) const DAMP_REPOSE: [f64; 4] = [0.900404044, 0.900404044, 1.110612515, 0.839099631];

oxel_systems::params! {
    /// Shear-modulus and remoulded-rut softening parameters for dry sand
    /// (Turnage 1972, WES TR 3-666 report 8, tables 2 and 9; Wong section 2.4).
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SandShearParams {
        /// Displacement to 63 % of shear strength of fresh dry sand over plate sinkage.
        /// Fits Turnage (1972) tables 2 and 9 and Seoul National University (2021) bevameter.
        pub gives: f64 = 0.48, "sand shear length ratio" [0.2..=1.2, "", 0.02];
        /// Characteristic rut depth [m] over which a dry sand track remoulds to critical state.
        pub rut_remould_m: f64 = 0.04, "sand rut remould depth" [0.005..=0.2, "m", 0.005];
        /// Relative increase in shear deformation length `K` in a fully remoulded dry sand rut.
        pub rut_shear_gain: f64 = 1.3, "remoulded sand shear gain" [0.0..=5.0, "", 0.1];
        /// Fractional drop from peak to critical-state friction in a remoulded dry sand rut.
        pub rut_friction_drop: f64 = 0.12, "remoulded sand friction drop" [0.0..=0.4, "", 0.02];
    }
}

oxel_systems::params! {
    /// How many times the pressure fully compacted ground bears before sinking as far as
    /// loose ground (Wong table 2.3; Larson, Gupta and Useche 1980).
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct PackingBearing {
        /// Bearing stiffness ratio of fully compacted gravel over loose gravel.
        pub gravel: f64 = 12., "packed gravel bearing" [1.0..=30.0, "", 0.5];
        /// Bearing stiffness ratio of fully compacted sand over loose sand.
        pub sand: f64 = 3.5, "packed sand bearing" [1.0..=15.0, "", 0.5];
        /// Bearing stiffness ratio of fully compacted dirt over loose dirt.
        pub dirt: f64 = 10., "packed dirt bearing" [1.0..=30.0, "", 0.5];
        /// Bearing stiffness ratio of fully compacted mud over loose mud.
        pub mud: f64 = 10., "packed mud bearing" [1.0..=30.0, "", 0.5];
    }
}

/// The share of the pressure that sinks into ground which was packed before, as it would into
/// loose ground. What pressed soil before holds a load up to about that one, and a heavier
/// one sinks in nearly as far as if it were loose. So ground that is half firm still takes a
/// print of a centimetre, and firm ground hardly any. The square is a fit to that.
fn sinks_in(part: usize, packed: f64, b: &PackingBearing) -> f64 {
    let bears = [b.gravel, b.sand, b.dirt, b.mud][part];
    let firm = if part == 1 { packed } else { packed * packed };
    bears.powf(-firm)
}
/// Bearing capacity from cohesion over the cohesion, for the friction of loose sand, 32°
/// (Prandtl 1920). Water between its grains holds up a sole with it.
const COHESION_BEARS: f64 = 35.5;

/// How many of the wheels that have passed were not the first one. They begin to
/// count when half of the first patch has gone by.
fn again(passes: f64) -> f64 {
    let more = (passes - 0.5).max(0.);
    if more < 1. {
        0.5 * more * more
    } else {
        more - 0.5
    }
}

fn lerp(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}
#[inline]
fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

/// Share of their free void space that one load of 100 kPa takes from sand and
/// gravel. Loose sand in a stiff ring has a modulus of 10 to 20 MPa there, so it
/// gives half a percent and leaves sideways instead, and only traffic shakes it
/// down. Tilled loam and clay give up all of it: their density grows by 0.2 to
/// 0.3 g/cm³ for a tenfold load (Larson, Gupta and Useche 1980).
const GRAINS_PACK: f64 = 0.1;

impl Layer {
    /// How densely loads of this pressure in Pa can have packed the layer after
    /// the passes so far, 0 to 1. Each closes the same share of what is left.
    fn packs(&self, pressure: f64) -> f64 {
        let [gravel, sand, ..] = self.fractions();
        let left = 1. - (GRAINS_PACK * (pressure / 1e5).sqrt()).min(1.);
        1. - (gravel + sand).min(1.) * left.powf(self.passes.max(1.))
    }

    /// Layer rebound shared by resolved clods and the sparse, unresolved
    /// saltating fraction of a bed. Wet softening is phenomenological.
    pub(super) fn restitution(&self, wall: bool, wet: f64) -> f64 {
        let sand = if wall {
            measured::WALL_REBOUND
        } else {
            measured::PAIR_REBOUND
        };
        weighted(self.fractions(), [0.32, sand, 0.18, 0.06]) * (1. - wet.clamp(0., 1.))
    }

    /// Volume weighted tangent; the optimum moisture and saturated limits
    /// denote phenomenological cohesion and softening, not tests on wet DEM.
    #[inline]
    pub fn rest_slope(&self) -> f64 {
        let h = self.loose_depth();
        if h <= 0. {
            return 0.;
        }
        let dry = weighted(
            self.soil,
            [
                0.781285627,
                measured::DRY_SAND_TAN,
                0.839099631,
                0.700207538,
            ],
        );
        let peak = weighted(self.soil, DAMP_REPOSE);
        let m = self.moisture;
        if m <= 0.44 {
            (dry + (peak - dry) * smooth(m / 0.44)) / h
        } else {
            let wet = weighted(
                self.soil,
                [0.649407593, 0.424474816, 0.466307658, 0.15838444],
            );
            (peak + (wet - peak) * smooth((m - 0.44) / 0.56)) / h
        }
    }

    #[inline]
    pub(super) fn kinetic(&self) -> f64 {
        // Quartz grain sliding friction from the discrete-element calibration.
        let mu = weighted(self.fractions(), [0.65, measured::SLIDE, 0.55, 0.23]);
        mu.min(self.rest_slope())
    }

    /// Friction inside a mass of this soil while it flows.
    #[inline]
    pub(super) fn flowing(&self) -> f64 {
        let mu = weighted(self.fractions(), [0.65, FLOWING_SAND, 0.55, 0.23]);
        mu.min(self.rest_slope())
    }

    /// Cohesion contributes only to static resistance.
    #[inline]
    pub(super) fn shear_resistance(&self, velocity: [f64; 2], pressure: f64, cohesive: f64) -> f64 {
        let rest = (self.rest_slope() * pressure).max(cohesive);
        super::stream::slows(rest, self.flowing() * pressure, velocity, self.depth())
    }

    #[inline]
    fn quartz_weight(&self) -> f64 {
        // Damp grains carry each other below a load as dry ones do. The water between them
        // takes the load only when hardly any air is left in the pores (Skempton 1954).
        self.fractions()[1] * (1. - smooth((self.moisture - 0.95) / 0.05))
    }

    pub fn axial_pressure(&self, mean: f64) -> f64 {
        let f = self.quartz_weight();
        if f == 0. || mean <= 0. {
            return mean.max(0.);
        }
        let [lo, mid, hi] = measured::PRESSURE_NODES;
        let (a, b) = if mean <= mid.0 { (lo, mid) } else { (mid, hi) };
        let t = ((mean - a.0) / (b.0 - a.0)).clamp(0., 1.);
        mean * (1. + f * (a.1 - 1. + t * (b.1 - a.1)))
    }

    /// Invert sigma_n=p(a+bp), never query the *mean* stress table at
    /// the applied normal stress or a fixed yield point.
    pub fn mean_pressure(&self, normal: f64) -> f64 {
        let f = self.quartz_weight();
        if f == 0. || normal <= 0. {
            return normal.max(0.);
        }
        let [lo, mid, hi] = measured::PRESSURE_NODES.map(|(p, r)| (p, 1. + f * (r - 1.)));
        if normal <= lo.0 * lo.1 {
            return normal / lo.1;
        }
        if normal >= hi.0 * hi.1 {
            return normal / hi.1;
        }
        let (left, right) = if normal <= mid.0 * mid.1 {
            (lo, mid)
        } else {
            (mid, hi)
        };
        let b = (right.1 - left.1) / (right.0 - left.0);
        let a = left.1 - b * left.0;
        2. * normal / (a + (a * a + 4. * b * normal).sqrt())
    }

    /// Constrained loading retains a vertical force fabric. Derive lateral
    /// stress from the trace, then unload towards isotropy as material moves.
    pub(super) fn lateral_ratio(&self) -> f64 {
        if self.confinement <= 0. {
            return 1.;
        }
        let p = self.mean_pressure(self.confinement);
        let k = (3. * p / self.confinement - 1.) * 0.5;
        let overburden = self.mass_per_area() * G;
        1. + (k - 1.) * self.confinement / (self.confinement + overburden)
    }

    /// How densely it was packed before anybody left a rut in it, 0 to 1. The rut itself is
    /// measured from the ground as it was, so what loads up to this pressure have packed so
    /// far does not count, as long as they could pack it further. So a rut in packed ground, from
    /// which the soil went sideways, leaves it packed.
    fn packed_before(&self, pressure: f64) -> f64 {
        let capacity = weighted(self.soil, PACKING);
        if self.compaction <= 0. || capacity <= 0. {
            return 0.;
        }
        let drained = 1. - smooth((self.moisture - 0.44) / 0.56);
        // What it can still pack, or the little that it takes from grains at once.
        let [gravel, sand, ..] = self.fractions();
        let grains = GRAINS_PACK * (pressure / 1e5).sqrt() * (gravel + sand);
        let free = (self.packs(pressure) - self.compaction).max(grains);
        let own = (self.rut * drained / capacity).min(free);
        (self.compaction - own).clamp(0., 1.)
    }

    /// Standard 0–15 cm cone index [Pa] of this column's remoulded mineral matrix
    /// without added structural, root-mat, or stone firmness, integrated analytically
    /// from the Bekker plate law at the ASAE S313.3 30° cone diameter (20.27 mm,
    /// 323 mm² base area; Turnage 1972, WES TR 3-666 report 8; Rohani & Baladi 1981,
    /// WES TR GL-81-5).
    pub fn base_cone_index_with(&self, packed: f64, params: &crate::SoilParams) -> f64 {
        let d = crate::firmness::CONE_DIAMETER_M;
        let h = crate::firmness::CONE_INDEX_DEPTH_M;
        if self.loose_depth() <= 0. {
            return 0.;
        }
        let fractions = self.fractions();
        let sat = smooth((self.moisture - 0.44) / 0.56);
        let sticks = if fractions[1] > 0. {
            pores::pull_with(fractions, self.moisture, &params.pores)[1] * measured::DRY_SAND_TAN
        } else {
            0.
        };
        let mut ci = 0.;
        for (i, &f) in fractions.iter().enumerate() {
            if f <= 0. {
                continue;
            }
            let [kphi, kc, n, _, mu, _] = PLATES[i];
            let part = sinks_in(i, packed, &params.bearing);
            let k = kphi + kc / d;
            let p_mean = k * h.powf(n) / ((1. + n) * part);
            let mut p_dry = self.axial_pressure(p_mean);
            if i == 1 && sticks > 0. {
                let cb = COHESION_BEARS * sticks;
                p_dry = 0.5 * (p_dry + (p_dry * p_dry + 4. * p_dry * cb).sqrt());
            }
            p_dry *= crate::firmness::cone_factor(mu);
            let p_wet = if i < 2 {
                p_dry
            } else {
                let [wkphi, wkc, wn, _, wmu, _] = if i == 3 { SLURRY } else { PLATES[3] };
                let wk = wkphi + wkc / d;
                wk * h.powf(wn) / ((1. + wn) * part) * crate::firmness::cone_factor(wmu)
            };
            ci += f * (p_dry * (1. - sat) + p_wet * sat);
        }
        ci
    }

    /// Baseline 0–15 cm cone index [Pa] of the remoulded mineral column at its current
    /// compaction and moisture, without added structural, root, or stone firmness.
    pub fn base_cone_index(&self) -> f64 {
        self.base_cone_index_with(self.compaction.clamp(0., 1.), &crate::SoilParams::default())
    }

    /// Total 0–15 cm cone index [Pa] of this column, including undisturbed structure,
    /// root mat, and embedded stones (`base_cone_index + firmness`).
    pub fn cone_index(&self) -> f64 {
        self.base_cone_index() + self.firmness.max(0.)
    }

    /// Additional structural firmness [Pa] needed for this mineral column to reach
    /// a measured 0–15 cm cone index `target_ci_pa`.
    pub fn firmness_for_cone_index(&self, target_ci_pa: f64) -> f64 {
        if target_ci_pa.is_finite() {
            (target_ci_pa - self.base_cone_index()).max(0.)
        } else {
            0.
        }
    }

    /// Equal normal stress on subpatches with different bed preparations.
    /// The work done against virgin pressure is the integral of Bekker's
    /// power law over the current indentation. Rolling is work per metre
    /// divided by normal load for a patch one width long.
    pub fn strength(&self, pressure: f64, width: f64) -> Strength {
        self.strength_with(pressure, width, &crate::SoilParams::default())
    }

    /// Equal normal stress strength using caller-supplied soil parameters.
    pub fn strength_with(&self, pressure: f64, width: f64, params: &crate::SoilParams) -> Strength {
        #[cfg(test)]
        STRENGTH_EVALS.with(|c| c.set(c.get() + 1));
        let h = self.depth();
        if h <= 0. {
            return Strength::default();
        }
        let p = pressure.max(0.);
        let mut result = Strength::default();
        let [sat, dry_share, damp] = self.moisture_shares();
        let fractions = self.fractions();
        let mean = self.mean_pressure(p);
        let holds = if fractions[1] > 0. {
            let sticks = pores::pull_with(fractions, self.moisture, &params.pores)[1]
                * measured::DRY_SAND_TAN;
            1. / (1. + COHESION_BEARS * sticks / p.max(1.))
        } else {
            1.
        };
        let packed = self.packed_before(p);
        let firm = if self.firmness > 0. {
            crate::firmness::bearing_scale(self.base_cone_index_with(packed, params), self.firmness)
        } else {
            1.
        };
        let shear = &params.sand_shear;
        let g = crate::soil_cycles(0.054766, 0.735087, self.passes.max(1.));
        for (i, &f) in fractions.iter().enumerate() {
            if f <= 0. {
                continue;
            }
            let [kphi, kc, n, _, _, length] = PLATES[i];
            let part = if firm < 1. {
                sinks_in(i, packed, &params.bearing) * firm
            } else {
                sinks_in(i, packed, &params.bearing)
            };
            let gentler = part * if i == 1 { holds } else { 1. };
            let z = crate::soil_sinkage(kphi, kc, n, width, g, mean * gentler);
            let [wet_phi, wet_kc, wet_n, _, _, wet_length] =
                if i == 3 { SLURRY } else { PLATES[3] };
            // Grains of sand and stones carry each other in water as well. They only lose what
            // the damp held together.
            let wet_z = if i < 2 {
                z
            } else {
                crate::soil_sinkage(wet_phi, wet_kc, wet_n, width, g, p * part)
            };
            let bed_limit = h + self.rut;
            let dry = z.min(bed_limit);
            let wet = wet_z.min(bed_limit);
            let local = dry * (1. - sat) + wet * sat;
            result.sinkage += f * local;
            result.rolling += f
                * (dry * (1. - sat) / (1. + n) + wet * sat / (1. + if i < 2 { n } else { wet_n }))
                / width.max(0.05);
            // A previous pass through dry sand shears and remoulds the rut bed: the
            // undisturbed interlocking fabric is broken, increasing shear deformation
            // length K and relaxing friction toward critical state (Turnage 1972,
            // table 9; Wong section 2.4). Damp sand gets capillary cohesion instead,
            // matching `dry_sand()`. Gate on prior passes (past half the first patch,
            // matching `again`) so a first-pass wheel does not soften its own rut.
            let prior = smooth((self.passes - 0.5) / 0.5);
            let [shear_pa, disturbed] = self.shear_part(i, p, [sat, dry_share, damp, prior], shear);
            let gives = if i == 1 {
                shear.gives * z * (1. + shear.rut_shear_gain.max(0.) * disturbed)
            } else {
                length
            };
            result.shear_length += f * lerp(gives, wet_length, sat);
            result.shear_pa += f * shear_pa;
        }
        result
    }

    fn shear_part(&self, i: usize, p: f64, s: [f64; 4], m: &crate::SandShearParams) -> [f64; 2] {
        let [sat, dry, damp, prior] = s;
        let [c, mu] = [PLATES[i][3], PLATES[i][4]];
        let d = if i == 1 && prior > 0. && self.rut > 0. && m.rut_remould_m > 0. {
            prior * dry * -(-self.rut / m.rut_remould_m).exp_m1()
        } else {
            0.
        };
        let (dc, dm) = (c * (1. - d), mu * (1. - m.rut_friction_drop * d).max(0.));
        let [_, _, _, wc, wm, _] = if i == 3 { SLURRY } else { PLATES[3] };
        let damp_c = damp * (PLATES[3][3] - dc).max(0.);
        let pa = (dc + (p * dm) + damp_c) * (1. - sat) + (wc + p * wm) * sat;
        [pa, d]
    }
    fn moisture_shares(&self) -> [f64; 3] {
        let sat = smooth((self.moisture - 0.44) / 0.56);
        let dry = 1. - smooth(self.moisture / 0.44);
        [sat, dry, (1. - dry) * (1. - sat)]
    }
    /// Equal normal stress shear strength in Pa without evaluating plate sinkage.
    pub fn shear_pa_with(&self, pressure: f64, params: &crate::SoilParams) -> f64 {
        let (p, [sat, dry, damp]) = (pressure.max(0.), self.moisture_shares());
        let s = [sat, dry, damp, smooth((self.passes - 0.5) / 0.5)];
        let (m, mut out) = (&params.sand_shear, 0.);
        for (i, &f) in self.fractions().iter().enumerate() {
            if f > 0. {
                out += f * self.shear_part(i, p, s, m)[0];
            }
        }
        out
    }

    /// Share of dry sand in the loose soil.
    pub fn dry_sand(&self) -> f64 {
        self.fractions()[1] * (1. - smooth(self.moisture / 0.44))
    }

    /// Share of clay with its pores full in the loose soil.
    pub fn slurry(&self) -> f64 {
        self.fractions()[3] * smooth((self.moisture - 0.44) / 0.56)
    }

    /// Depth in m that mud with its pores full still gives way under a
    /// rolling tyre at this mean pressure in Pa. It flows from the front of
    /// the tyre while loaded and cannot stand there as a step to climb.
    pub fn slurry_yield(&self, pressure: f64, width: f64) -> f64 {
        self.slurry_yield_with(pressure, width, &PackingBearing::default())
    }

    /// Slurry yield depth using caller-supplied bearing parameters.
    pub fn slurry_yield_with(&self, pressure: f64, width: f64, bearing: &PackingBearing) -> f64 {
        let h = self.depth();
        if h <= 0. || self.soil[3] <= 0. || self.moisture <= 0.44 {
            return 0.;
        }
        let share = self.slurry();
        let g = crate::soil_cycles(0.054766, 0.735087, self.passes.max(1.));
        let [kphi, kc, n, _, mu, _] = SLURRY;
        let mut part = sinks_in(3, self.packed_before(pressure), bearing);
        if self.firmness > 0. {
            let k = kphi + kc / crate::firmness::CONE_DIAMETER_M;
            let base = k * crate::firmness::CONE_INDEX_DEPTH_M.powf(n) / ((1. + n) * part)
                * crate::firmness::cone_factor(mu);
            part *= crate::firmness::bearing_scale(base, self.firmness);
        }
        let depth = share * crate::soil_sinkage(kphi, kc, n, width, g, pressure * part);
        (depth - self.rut).clamp(0., h)
    }

    /// Wheel strength over discontinuous mineral cover. Substrate is
    /// [resistant fraction, exposed joint fraction], both in [0, 1].
    /// The bed cannot compact. Only the mineral portion gives rise to a
    /// permanent rut, whose depth must match the local pressure solve.
    pub fn strength_with_bed(&self, pressure: f64, width: f64, substrate: [f64; 2]) -> Strength {
        self.strength_with_bed_params(pressure, width, substrate, &crate::SoilParams::default())
    }

    /// Wheel strength over discontinuous mineral cover using caller-supplied soil parameters.
    pub fn strength_with_bed_params(
        &self,
        pressure: f64,
        width: f64,
        substrate: [f64; 2],
        params: &crate::SoilParams,
    ) -> Strength {
        let mut result = self.strength_with(pressure, width, params);
        let optical = self.mass_per_area() * super::CROSS_SECTION;
        if optical >= -f64::EPSILON.ln() {
            return result;
        }
        let exposed = (-optical).exp();
        let [resistant, joint] =
            substrate.map(|v| if v.is_finite() { v.clamp(0., 1.) } else { 0. });
        let wet = self.moisture.clamp(0., 1.);
        // Stutzenberger & Havens (1958), rubber on stone. Use the wet
        // polished sandstone average and midpoint of the abraded range.
        // Dry limits are proxies from dry roads and broken stone.
        let polished = 0.60 + (0.22 - 0.60) * wet;
        let rough = 0.70 + (0.65 - 0.70) * wet;
        let rock = polished + (rough - polished) * resistant;
        // A worn discontinuity bears through weathered infill. Use the
        // friction term of the dirt/mud plates without cohesion.
        let infill = PLATES[2][4] + wet * (PLATES[3][4] - PLATES[2][4]);
        let mu = rock + (infill - rock) * joint;
        let bed_shear = pressure.max(0.) * mu;
        result.shear_pa += (bed_shear - result.shear_pa) * exposed;
        result.shear_length += (measured::DIAMETER_M - result.shear_length) * exposed;
        result.rolling *= 1. - exposed;
        result
    }

    /// Pressure platen with prescribed impulse and no kinematic driver.
    pub fn press(&mut self, load: Load, area: f64) -> Rut {
        self.press_slipping(load, area, f64::MAX)
    }

    /// Contact impulse on an exposed, possibly discontinuous mantle. Slip
    /// speed is the magnitude in m/s of tread motion relative to the bed.
    /// The rigid substrate takes the impulse on uncovered area, and any
    /// remaining impulse once the grains move with the tread.
    pub fn press_slipping(&mut self, load: Load, area: f64, slip_speed: f64) -> Rut {
        self.press_covered(load, area, slip_speed, 1.)
    }

    /// Subcell footprint. Pressure and contact duration are local to the
    /// loaded patch. The caller has already partitioned tangential impulse
    /// and swept exposure. A stationary patch has a fractional equilibrium,
    /// even after long dwell. Only its relaxation time uses local sinkage.
    pub fn press_covered(&mut self, load: Load, area: f64, slip_speed: f64, fraction: f64) -> Rut {
        self.press_covered_with(
            load,
            area,
            slip_speed,
            fraction,
            &crate::SoilParams::default(),
        )
    }

    /// Subcell footprint using caller-supplied soil parameters.
    pub fn press_covered_with(
        &mut self,
        load: Load,
        area: f64,
        slip_speed: f64,
        fraction: f64,
        params: &crate::SoilParams,
    ) -> Rut {
        let h = self.depth();
        if ![area, load.dt, load.pressure, h, fraction]
            .iter()
            .all(|x| x.is_finite() && *x > 0.)
            || ![
                load.width,
                load.length,
                load.exposure,
                load.impulse[0],
                load.impulse[1],
                slip_speed,
            ]
            .iter()
            .all(|x| x.is_finite())
            || slip_speed < 0.
        {
            return Rut::default();
        }
        let fraction = fraction.min(1.);
        self.passes += load.exposure.max(0.);
        let (shear_pa, target) = match load.target_sinkage.filter(|z| z.is_finite() && *z >= 0.) {
            Some(z) => (self.shear_pa_with(load.pressure, params), z),
            None => {
                let s = self.strength_with(load.pressure, load.width, params);
                (s.shear_pa, s.sinkage)
            }
        };
        let m = self.mass_per_area();
        let initial = self.velocity.map(|v| v * m * area);

        // Projected area per mass of the representative DEM sphere is
        // (pi D²/4)/(rho pi D³/6). Poisson coverage tends to 1 on deep soil,
        // and coverage/m remains finite all the way down to a single speck.
        let cross_section = super::CROSS_SECTION;
        let optical = m * cross_section;
        let covered_per_kg = if optical == 0. {
            cross_section
        } else {
            -(-optical).exp_m1() / m
        };
        let j = load.impulse[0].hypot(load.impulse[1]);
        let before = self.velocity;
        let tangent = if j > 0. {
            load.impulse.map(|x| x / j)
        } else {
            [0.; 2]
        };
        // Solve the weighted momentum of the touched part. Neither
        // a traction cap nor braking can reset the outside velocity.
        // Keeping the factor on momentum avoids a division by tiny area.
        self.velocity = before.map(|v| fraction * v);
        let max_speed = fraction * slip_speed.max(dot(before, tangent));
        let dv = j * covered_per_kg / area;
        self.velocity[0] += dv * tangent[0];
        self.velocity[1] += dv * tangent[1];

        // Coulomb return against the *resultant*, including pre-existing
        // motion. Basal resistance cannot oppose braking or reverse a grain.
        // Gravity's normal load is applied separately by stream::advance.
        let shear = self.shear_resistance(before, load.pressure, shear_pa);
        let speed = self.velocity[0].hypot(self.velocity[1]);
        let stop = shear * load.dt * covered_per_kg * fraction;
        self.velocity = if speed <= stop {
            [0.; 2]
        } else {
            self.velocity.map(|x| x * (1. - stop / speed))
        };
        // A velocity constraint is imposed on the solved momentum. Applying
        // it before basal friction would pin every slipping thin coating.
        let excess = (dot(self.velocity, tangent) - max_speed).max(0.);
        self.velocity[0] -= excess * tangent[0];
        self.velocity[1] -= excess * tangent[1];
        let target = target.min(h + self.rut);
        // Acoustic loading time through an affected depth no deeper than
        // the patch. dp/dz >= secant stiffness for linear or hardening soil.
        let c = (load.pressure / (self.density() * target.max(1e-9)) * h).sqrt();
        let tau = h.min(load.width.max(0.05)) / c;
        let relaxation = -(-load.dt / tau).exp_m1();
        // Wheels that come again make the rut deeper. The squares of what each would
        // press add up, so equal ones make it grow with the root of their number.
        let first = load.target_sinkage.unwrap_or(0.);
        let again = again(self.passes) - again(self.passes - load.exposure.max(0.));
        let grown = self.rut.hypot(first * (fraction * again).sqrt()) - self.rut;
        let demand = ((fraction * target - self.rut).max(0.) * relaxation)
            .max(grown)
            .min(h)
            .min(fraction * load.reach.unwrap_or(f64::INFINITY).max(0.));
        self.confinement += (fraction * load.pressure - self.confinement).max(0.) * relaxation;
        let mut result = Rut::default();
        let mut removed = 0.;
        if demand > 0. {
            removed = self.compress_footprint(h, demand, fraction, load.pressure);
            result.displaced = self.soil.map(|d| d * area * removed);
            self.soil = self.soil.map(|d| d * (1. - removed));
            result.depth = h - self.depth();
            self.travel[1] -= result.depth;
            self.rut += result.depth;
            if removed == 1. {
                self.velocity = [0.; 2];
                self.confinement = 0.;
                self.compaction = 0.;
                self.firmness = 0.;
            } else if removed > 0. && slip_speed > 0.05 {
                // Active wheelspin or skidding extrusion shears and severs the root mat;
                // pure rolling consolidation leaves bridged roots intact (Eliasson & Wästerlund 2007).
                self.loosen(h * removed);
            }
        }
        if fraction < 1. {
            // Fully displaced mass is arrested at the shoulders. The
            // uncovered share retains its pre-contact momentum throughout.
            let remaining = (fraction - removed).max(0.) / fraction;
            for (v, original) in self.velocity.iter_mut().zip(before) {
                *v = (original * (1. - fraction) + *v * remaining) / (1. - removed);
            }
        }
        let mass = self.mass_per_area() * area;
        for (k, start) in initial.into_iter().enumerate() {
            result.mobile_impulse[k] = self.velocity[k] * mass - start;
            result.bed_impulse[k] = load.impulse[k] - result.mobile_impulse[k];
        }
        result
    }

    /// Soil a slipping tread carries off, as loose m³ per square metre of
    /// each mineral. `swept` in m is what the lugs could strip off clean
    /// dry sand. Interlocked gravel and cohesive soil give up less, and
    /// mud sticks to the lugs that should clear it. The rut gets that much deeper.
    pub fn excavate(&mut self, swept: f64) -> [f64; 4] {
        const YIELD: [f64; 4] = [0.6, 1., 0.35, 0.3];
        self.drag(swept * weighted(self.fractions(), YIELD))
    }

    /// Soil that a slipping tyre drags along, the upper `depth` in m whatever it is
    /// made of. The rut gets that much deeper.
    pub fn drag(&mut self, depth: f64) -> [f64; 4] {
        self.rut += depth.min(self.depth()).max(0.);
        self.take(depth)
    }

    fn take(&mut self, depth: f64) -> [f64; 4] {
        let h = self.depth();
        if !(h > 0. && depth > 0. && depth.is_finite()) {
            return [0.; 4];
        }
        let share = (depth / h).min(1.);
        let taken = self.soil.map(|d| d * share);
        self.soil = self.soil.map(|d| d * (1. - share));
        self.travel[1] -= h - self.depth();
        if share == 1. {
            self.velocity = [0.; 2];
            self.confinement = 0.;
            self.compaction = 0.;
            self.firmness = 0.;
        } else {
            self.loosen(depth);
        }
        taken
    }

    /// Fraction of loose stock to send to shoulders after consuming
    /// the pore space within the contact that this pressure can close. The scalar rut records the
    /// depressed volume per square metre. Treat reloads as nested patches
    /// and distribute any pre-existing compaction uniformly outside them.
    fn compress_footprint(&mut self, h: f64, demand: f64, f: f64, pressure: f64) -> f64 {
        let loose = self.loose_depth();
        let capacity = weighted(self.soil, PACKING);
        // Water in full pores has no time to drain under a tyre. The soil
        // flows out to the sides instead of packing down.
        let drained = 1. - smooth((self.moisture - 0.44) / 0.56);
        let densest = self.packs(pressure);
        if f == 1. {
            let compact = demand.min(capacity * (densest - self.compaction).max(0.)) * drained;
            if capacity > 0. {
                self.compaction = (self.compaction + compact / capacity).min(1.);
            }
            // Exact exhaustion is a geometric outcome, not an epsilon sink.
            return if demand >= h {
                1.
            } else {
                ((demand - compact) / self.depth()).clamp(0., 1.)
            };
        }
        if capacity == 0. {
            return (demand / h).min(f);
        }
        let strain = self.compaction * capacity;
        let preexisting = (strain - self.rut).max(0.);
        let local_strain = strain - (1. - f) * preexisting;
        let local_h = (f * (h + self.rut) - self.rut).max(0.);
        let full = capacity / loose;
        let limit = full * densest;
        let pore = (limit * (local_h + local_strain) - local_strain).max(0.);
        let compact = demand.min(pore) * drained;
        // Material leaves at the packing of the loaded patch, which is its
        // limit once the load can close no more pores. Subtract its strain as well as
        // its loose volume when mixing the remaining loaded patch with its
        // uncompressed surroundings.
        let packed = if local_h + local_strain > 0. {
            ((local_strain + compact) / (local_h + local_strain)).min(full)
        } else {
            limit
        };
        let displaced = (demand - compact) / (1. - packed);
        let removed = (displaced / loose).min(f);
        self.compaction = ((self.compaction + compact / capacity - removed * packed / full)
            / (1. - removed))
            .clamp(0., 1.);
        removed
    }
}

#[cfg(test)]
thread_local! {
    static STRENGTH_EVALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod contact_fast_tests {
    use super::*;
    #[test]
    fn shear_pa_matches_and_prescribed_press_skips_strength_with() {
        let p = crate::SoilParams::default();
        let make = |soil, moisture, passes, rut, firmness| Layer {
            soil,
            moisture,
            passes,
            rut,
            firmness,
            compaction: 0.35,
            ..Default::default()
        };
        let mix = [0.12, 0.18, 0.09, 0.06];
        let one = |i| std::array::from_fn(|j| if j == i { 0.35 } else { 0. });
        for soil in [one(0), one(1), one(2), one(3), [0.; 4], mix] {
            for m in [0., 0.15, 0.44, 0.72, 1.] {
                for (n, r, f) in [(0., 0., 0.), (0.75, 0.03, 0.4), (3.5, 0.12, 0.85)] {
                    let l = make(soil, m, n, r, f);
                    for q in [0., 25_000., 120_000., 350_000.] {
                        let g = l.shear_pa_with(q, &p);
                        let e = l.strength_with(q, 0.28, &p).shear_pa;
                        assert_eq!(g.to_bits(), e.to_bits());
                    }
                }
            }
        }
        let mut a = make(mix, 0.32, 1.2, 0.02, 0.5);
        let mut b = a;
        let mut load = Load {
            pressure: 110_000.,
            width: 0.28,
            length: 0.22,
            exposure: 0.,
            dt: 1. / 240.,
            impulse: [12.5, -4.2],
            target_sinkage: None,
            reach: Some(0.15),
        };
        let z = a.strength_with(load.pressure, load.width, &p).sinkage;
        let evals = || STRENGTH_EVALS.with(|c| c.replace(0));
        evals();
        let ra = a.press_covered_with(load, 0.0198, 1.4, 0.65, &p);
        assert_eq!(evals(), 1);
        load.target_sinkage = Some(z);
        let rb = b.press_covered_with(load, 0.0198, 1.4, 0.65, &p);
        assert_eq!(evals(), 0);
        assert_eq!(rb.mobile_impulse, ra.mobile_impulse);
        assert_eq!(b.velocity, a.velocity);
    }
}
