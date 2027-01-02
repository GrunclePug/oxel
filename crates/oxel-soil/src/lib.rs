//! How loose ground carries load, shears, packs, slides and breaks up, in SI.
//! [`Layer`] is a column of it. Grains and momentum are kept to the last digit when
//! it flows, sinks or flies, whatever the cells are.

mod bank;
mod codec;
mod contact;
mod depth;
pub mod firmness;
pub mod grading;
mod grain;
pub mod matter;
pub mod measured;
mod plate;
pub mod plough;
pub mod pores;
pub mod snow;
mod stream;
pub use bank::{BankLaws, Grip, STARTS, Slice, Wedge, wedge};
pub use contact::{FLOWING_SAND, Load, PackingBearing, Rut, SandShearParams, Strength};
pub use depth::{DepthParams, Profile, Soil, Strata};
pub use firmness::{GroundFirmness, GroundKind};
pub use grain::{
    BreakupParams, Grain, Ground, Shard, TreadRelease, air_drag_rate, bearing_pressure,
    bearing_pressure_with, collide_all, crush_pressure, crush_pressure_with, largest_spinning,
    largest_spinning_with, shards, shards_with, throw_of_dice,
};
pub use plate::{Plate, THROWS};
pub use stream::{
    Change, Face, Flux, advance, advance_held, exchange, fade, flux, flux_between, flux_held,
};

pub const G: f64 = 9.80665;

oxel_systems::params! {
    /// Tunable physical law parameters for soil bearing, sand shear, banks, pores, ploughing,
    /// clod breakup and snow mechanics.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SoilParams {
        /// Compaction bearing stiffness ratios for the four minerals.
        pub bearing: PackingBearing = PackingBearing::default(), "bearing";
        /// Dry sand shear length and remoulded-rut softening parameters.
        pub sand_shear: SandShearParams = SandShearParams::default(), "sand shear";
        /// Cohesive soil bank yield and drainage thresholds.
        pub bank: BankLaws = BankLaws::default(), "bank";
        /// Depth-profile moisture skin, cohesion and bedrock parameters.
        pub depth: DepthParams = DepthParams::default(), "depth";
        /// Capillary pore suction and packing friction-angle gain parameters.
        pub pores: pores::PoreParams = pores::PoreParams::default(), "pores";
        /// Thrown clod and gravel stone fragmentation parameters.
        pub breakup: BreakupParams = BreakupParams::default(), "breakup";
        /// Resistive-force ploughing parameters for bodies moving through soil.
        pub plough: plough::PloughParams = plough::PloughParams::default(), "plough";
        /// Viscous snowpack settling and wet grain coarsening parameters.
        pub snow_age: snow::SnowAgeParams = snow::SnowAgeParams::default(), "snow age";
        /// Snow sintering, hardness and tensile bond parameters.
        pub snow_bonds: snow::SnowBondParams = snow::SnowBondParams::default(), "snow bonds";
        /// Wind entrainment and wheel-throw snow breakup parameters.
        pub snow_loft: snow::SnowLoftParams = snow::SnowLoftParams::default(), "snow loft";
        /// Snow compaction and lateral squeeze parameters under loads.
        pub snow_press: snow::SnowPressParams = snow::SnowPressParams::default(), "snow press";
    }
}
/// Bulk mass per loose m³ by mineral, in gravel, sand, dirt, mud order.
/// Water above and in the pores is accounted separately by hydro.
pub const BULK_DENSITY: [f64; 4] = [1680., 1590., 1410., 1280.];
/// Projected area per unit mass of a representative spherical clast.
/// pi*D^2/4 divided by rho*pi*D^3/6. At optical thickness tau =
/// m/A times this value, the exposed fraction of bed is exp(-tau).
const CROSS_SECTION: f64 = 1.5 / (measured::QUARTZ_DENSITY * measured::DIAMETER_M);
/// Mass of the representative grain, the smallest unit of a loose layer.
const GRAIN_KG: f64 = measured::QUARTZ_DENSITY
    * std::f64::consts::FRAC_PI_6
    * measured::DIAMETER_M
    * measured::DIAMETER_M
    * measured::DIAMETER_M;
/// Loose depth [m] that lodges in the hollows of a rough bed. Up to this much
/// stays put on any slope: a dusting on a rock face, not a layer that flows.
pub const LODGED_M: f64 = 1e-4;
/// Max volume strain from loose to traffic-dense pack. The sand endpoints
/// correspond to quartz solids fractions 0.60 and 0.64.
const PACKING: [f64; 4] = [0.055, 0.0625, 0.17, 0.23];

#[derive(serde::Serialize, serde::Deserialize, Debug, Default, Copy, Clone, PartialEq)]
pub struct Layer {
    pub bed: f64,
    pub soil: [f64; 4],
    pub velocity: [f64; 2],
    /// Current location minus material label, m in the body frame.
    pub travel: [f64; 3],
    pub moisture: f64,
    pub compaction: f64,
    pub passes: f64,
    pub rut: f64,
    /// Area-weighted normal stress memory of a compressive loading path (Pa).
    pub confinement: f64,
    /// Additional 0–15 cm cone index above the remoulded mineral plate baseline
    /// from undisturbed structure, root mat, and embedded stones (Pa). Zero is
    /// remoulded soil; loosening lowers it permanently and it never grows back.
    #[serde(default)]
    pub firmness: f64,
}

#[inline]
fn dot(a: [f64; 2], b: [f64; 2]) -> f64 {
    a[0] * b[0] + a[1] * b[1]
}
#[inline]
fn weighted(a: [f64; 4], b: [f64; 4]) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2] + a[3] * b[3]
}
#[inline]
fn total(a: [f64; 4]) -> f64 {
    a[0] + a[1] + a[2] + a[3]
}

impl Layer {
    const CHECKPOINT_MAGIC: [u8; 4] = *b"OXLY";
    const CHECKPOINT_VERSION: u32 = 2;

    /// Serialize this column's complete solver state with exact IEEE-754 floating-point bits.
    pub fn checkpoint(&self) -> std::io::Result<Vec<u8>> {
        Ok(codec::encode(
            Self::CHECKPOINT_MAGIC,
            Self::CHECKPOINT_VERSION,
            [
                self.bed,
                self.soil[0],
                self.soil[1],
                self.soil[2],
                self.soil[3],
                self.velocity[0],
                self.velocity[1],
                self.travel[0],
                self.travel[1],
                self.travel[2],
                self.moisture,
                self.compaction,
                self.passes,
                self.rut,
                self.confinement,
                self.firmness,
            ],
        ))
    }

    /// Restore this column's exact solver state from bytes produced by [`Self::checkpoint`].
    pub fn restore(&mut self, bytes: &[u8]) -> std::io::Result<()> {
        let [
            bed,
            s0,
            s1,
            s2,
            s3,
            vx,
            vz,
            tx,
            ty,
            tz,
            moisture,
            compaction,
            passes,
            rut,
            confinement,
            firmness,
        ] = codec::decode(Self::CHECKPOINT_MAGIC, Self::CHECKPOINT_VERSION, bytes)?;
        *self = Self {
            bed,
            soil: [s0, s1, s2, s3],
            velocity: [vx, vz],
            travel: [tx, ty, tz],
            moisture,
            compaction,
            passes,
            rut,
            confinement,
            firmness,
        };
        Ok(())
    }

    #[inline]
    pub fn loose_depth(&self) -> f64 {
        total(self.soil)
    }
    /// Loose depth free to leave a cell of this area. What lodges in the
    /// hollows of the bed stays, and so does less than one grain above it.
    fn mobile_depth(&self, area: f64) -> f64 {
        let free = self.loose_depth() - LODGED_M;
        let grain = GRAIN_KG * self.loose_depth();
        if free > 0. && free * weighted(self.soil, BULK_DENSITY) * area >= grain {
            free
        } else {
            0.
        }
    }
    #[inline]
    pub fn depth(&self) -> f64 {
        self.loose_depth() - self.compaction.clamp(0., 1.) * weighted(self.soil, PACKING)
    }
    /// Maximum gravity-wave plus advective rate in inverse seconds. For
    /// the two-dimensional update restrict the current substep to 0.4/rate.
    #[inline]
    pub fn courant_rate(&self, dx: f64) -> f64 {
        let h = self.depth();
        if h <= 0. {
            return 0.;
        }
        (dot(self.velocity, self.velocity).sqrt() + (G * h).sqrt()) / dx
    }
    #[inline]
    pub fn height(&self) -> f64 {
        self.bed + self.depth()
    }
    #[inline]
    pub fn mass_per_area(&self) -> f64 {
        weighted(self.soil, BULK_DENSITY)
    }
    #[inline]
    pub fn density(&self) -> f64 {
        let h = self.depth();
        if h > 0. { self.mass_per_area() / h } else { 0. }
    }
    /// The top of it as a layer of its own, on the rest as its bed. Whatever
    /// momentum the column has is in there. A load that it remembers stays below.
    pub fn top(&self, depth: f64) -> Self {
        let h = self.depth();
        if depth >= h {
            return *self;
        }
        let share = (depth / h).max(0.);
        Self {
            bed: self.bed + h - depth.max(0.),
            soil: self.soil.map(|d| d * share),
            velocity: if share > 0. {
                self.velocity.map(|v| v / share)
            } else {
                [0.; 2]
            },
            confinement: 0.,
            ..*self
        }
    }
    /// Put its [`top`](Self::top) back after something happened to that.
    pub fn retop(&mut self, was: &Self, now: &Self) {
        if now == was {
            return;
        }
        // A top that is all of the column but for a last bit is all of it. Below it
        // there would be nothing, or less than that, whatever the share rounds to.
        let share = was.depth() / self.depth();
        let below = Self {
            soil: self.soil.map(|d| d * (1. - share)),
            velocity: [0.; 2],
            ..*self
        };
        let (under, over) = (below.mass_per_area(), now.mass_per_area());
        if was.bed == self.bed || !(share < 1. && under > 0.) {
            *self = Self {
                bed: self.bed,
                ..*now
            };
            return;
        }
        let (a, b) = (under / (under + over), over / (under + over));
        let mix = |x: f64, y: f64| x * a + y * b;
        let packs = |l: &Self| weighted(l.soil, PACKING);
        let (height, full) = (self.height(), packs(&below) + packs(now));
        let compaction = if full > 0. {
            (below.compaction * packs(&below) + now.compaction * packs(now)) / full
        } else {
            0.
        };
        *self = Self {
            bed: self.bed,
            soil: std::array::from_fn(|k| below.soil[k] + now.soil[k]),
            velocity: now.velocity.map(|v| v * b),
            travel: std::array::from_fn(|k| mix(below.travel[k], now.travel[k])),
            moisture: mix(below.moisture, now.moisture),
            compaction,
            passes: mix(below.passes, now.passes),
            rut: mix(below.rut, now.rut),
            confinement: mix(below.confinement, now.confinement),
            firmness: mix(below.firmness, now.firmness),
        };
        // Heights of the labels, not of the surface, are what mixes.
        self.travel[1] += self.height() - mix(height, now.height());
    }
    #[inline]
    pub fn fractions(&self) -> [f64; 4] {
        let h = self.loose_depth();
        if h > 0. {
            self.soil.map(|x| x / h)
        } else {
            [0.; 4]
        }
    }

    /// Mix by retained mass (momentum) and compressible volume (packing).
    /// Receiver is at its final horizontal coordinate. Travel already
    /// includes the incoming parcel's flight or entrainment displacement.
    pub fn deposit(&mut self, volume: [f64; 4], area: f64, velocity: [f64; 2], travel: [f64; 3]) {
        self.deposit_moist(volume, area, velocity, travel, 0.);
    }

    /// Direct volume placement. The material is referenced to the previous
    /// exposed face. For a clod in flight use settle for exact vertical phase.
    pub fn deposit_moist(
        &mut self,
        volume: [f64; 4],
        area: f64,
        velocity: [f64; 2],
        travel: [f64; 3],
        moisture: f64,
    ) {
        let before = self.height();
        let added = weighted(volume, BULK_DENSITY);
        if area <= 0. || !area.is_finite() || added <= 0. || !added.is_finite() {
            return;
        }
        let old = self.mass_per_area() * area;
        let share = added / (old + added);
        let shortened = weighted(self.soil, PACKING) * self.compaction;
        for (depth, v) in self.soil.iter_mut().zip(volume) {
            *depth += v / area;
        }
        let capacity = weighted(self.soil, PACKING);
        self.compaction = if capacity > 0. {
            (shortened / capacity).clamp(0., 1.)
        } else {
            0.
        };
        for (k, u) in self.velocity.iter_mut().enumerate() {
            *u += (velocity[k] - *u) * share;
        }
        for (k, x) in self.travel.iter_mut().enumerate() {
            *x += (travel[k] - *x) * share;
        }
        self.travel[1] += self.height() - before;
        self.moisture += (moisture - self.moisture) * share;
        self.confinement *= 1. - share;
        self.firmness *= 1. - share;
        if self.firmness < 1. {
            self.firmness = 0.;
        }
        self.fill_rut(self.height() - before, share);
    }

    /// Permanently lower structural and root-mat firmness when `depth` m of
    /// soil is dug, ploughed, blasted, slid, or sheared away. Never regenerates.
    #[inline]
    pub fn loosen(&mut self, depth: f64) {
        if self.firmness > 0. && depth > 0. && depth.is_finite() {
            self.firmness *= (-depth / firmness::ROOT_ZONE_M).exp();
            if self.firmness < 1. {
                self.firmness = 0.;
            }
        }
    }

    /// Soil that came in raised the surface by `rise` in m. It fills the rut, and
    /// what lies in it is as fresh as before the wheels. `share` of all soil here
    /// is new.
    fn fill_rut(&mut self, rise: f64, share: f64) {
        let left = (self.rut - rise.max(0.)).max(0.);
        self.passes *= if self.rut > 0. {
            left / self.rut
        } else {
            1. - share
        };
        self.rut = left;
    }

    /// So many loose metres of each mineral leave the layer. A volume that is made of
    /// all there is and then divided by the area again can be more than that by a last
    /// bit, and soil that is less than nothing is no soil.
    pub fn lose(&mut self, metres: [f64; 4]) {
        let before = self.height();
        for (depth, gone) in self.soil.iter_mut().zip(metres) {
            *depth = (*depth - gone).max(0.);
        }
        self.travel[1] += self.height() - before;
    }

    pub fn settle(&mut self, grain: &Grain, area: f64) {
        let mut travel = grain.travel;
        travel[1] += self.height() - grain.position[1];
        self.deposit_moist(
            grain.volumes,
            area,
            [grain.velocity[0], grain.velocity[2]],
            travel,
            grain.moisture,
        );
    }
}

/// g(N) with fractional passes. exp_m1 preserves increments as retention tends to 1.
pub fn soil_cycles(a: f64, retention: f64, passes: f64) -> f64 {
    if passes <= 1.0 || a <= 0.0 {
        return 1.0;
    }
    if retention >= 1.0 {
        return 1.0 + a * (passes - 1.0);
    }
    if retention <= 0.0 {
        return 1.0 + a;
    }
    1.0 - a * (retention.ln() * (passes - 1.0)).exp_m1() / (1.0 - retention)
}

#[inline]
fn modulus(k_phi: f64, k_c: f64, width: f64) -> f64 {
    k_phi + k_c / if width < 0.05 { 0.05 } else { width }
}

/// Bekker loading branch above the yield offset in Pa. Width and sinkage in m.
pub fn soil_pressure(k_phi: f64, k_c: f64, n: f64, width: f64, g: f64, depth: f64) -> f64 {
    if g <= 0. || n <= 0. || depth <= 0. {
        return 0.;
    }
    let k = modulus(k_phi, k_c, width);
    if k <= 0.0 {
        return 0.0;
    }
    k * (depth / g).powf(n)
}

/// Inverse of soil_pressure. The caller has already deducted the yield offset.
pub fn soil_sinkage(k_phi: f64, k_c: f64, n: f64, width: f64, g: f64, excess_pa: f64) -> f64 {
    let k = modulus(k_phi, k_c, width);
    if k <= 0.0 || excess_pa <= 0.0 || n <= 0. || g <= 0. {
        return 0.0;
    }
    g * (excess_pa / k).powf(1.0 / n)
}

pub fn soil_janosi(limit: f64, slip_m: f64, length_m: f64) -> f64 {
    if length_m <= 0.0 || slip_m <= 0.0 || limit <= 0.0 {
        return 0.0;
    }
    -limit * (-slip_m / length_m).exp_m1()
}

/// Moisture bridge in radians with zero slope at dry, optimum and saturated endpoints.
pub fn soil_repose(dry: f64, damp: f64, saturated: f64, optimum: f64, moisture: f64) -> f64 {
    let m = moisture.clamp(0.0, 1.0);
    let (from, to, t) = if m <= optimum {
        (dry, damp, if optimum > 0.0 { m / optimum } else { 0.0 })
    } else {
        (damp, saturated, (m - optimum) / (1.0 - optimum))
    };
    from + (to - from) * t * t * (3.0 - 2.0 * t)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn exact_endpoint_and_invalid_contact_domains() {
        assert!(soil_pressure(1., 0., 1., f64::NAN, 1., 0.1).is_nan());
        assert!(soil_sinkage(1., 0., 1., f64::NAN, 1., 0.1).is_nan());
        assert_eq!(soil_cycles(0.1, 1., 2.), 1.1);
        assert_eq!(soil_cycles(0.1, 0., 2.), 1.1);
        assert_eq!(soil_pressure(1., 1., 1., 1., 0., 0.1), 0.);
        assert_eq!(soil_sinkage(1., 1., 0., 1., 1., 0.1), 0.);
        assert!((soil_repose(0.5, 1.1, 0.3, 0.99995, 1.) - 0.3).abs() < 1e-12);
    }

    #[test]
    fn pressure_sinkage_are_inverse_in_both_orders() {
        for width in [0.04, 0.35, 0.75] {
            for n in [0.72, 1.0, 1.1, 2.2] {
                for cycles in [1.0, 1.37, 5.0, 10_000.0] {
                    let g = soil_cycles(0.1, 0.72, cycles);
                    for z in [0.0, 1e-5, 0.025, 0.5] {
                        let pressure = soil_pressure(210e3, 850., n, width, g, z);
                        let back = soil_sinkage(210e3, 850., n, width, g, pressure);
                        assert!((z - back).abs() < 1e-13);
                    }
                }
            }
        }
        assert_eq!(soil_sinkage(200e3, 0., 1.1, 0.35, 1., -1.), 0.);
        assert!((soil_pressure(210e3, 850., 1., 0.5, 1., 0.1) - 21170.).abs() < 1e-10);
    }

    #[test]
    fn increments_reproduce_measured_ratio_and_saturate() {
        let a = 0.054766;
        let q = 0.735087;
        let g = |n| soil_cycles(a, q, n);
        assert_eq!(g(1.), 1.);
        assert!((g(2.) - 1. - a).abs() < 1e-14);
        assert!(((g(3.) - g(2.)) / a - q).abs() < 1e-13);
        assert!((g(1000.) - 1. - a / (1. - q)).abs() < 1e-14);
        assert!((soil_cycles(0.1, 1. - 1e-14, 1.01) - 1.001).abs() < 1e-14);
    }

    #[test]
    fn shear_and_cohesive_slope_endpoints() {
        assert_eq!(soil_janosi(1000., 0., 0.01), 0.);
        assert!((soil_janosi(1000., 0.01, 0.01) - 632.1205588285577).abs() < 1e-10);
        assert_eq!(soil_janosi(1000., 40., 0.01), 1000.);
        let a = |m| soil_repose(0.45, 1.1, 0.25, 0.4, m);
        for (m, angle) in [
            (-1., 0.45),
            (0.2, 0.775),
            (0.4, 1.1),
            (0.7, 0.675),
            (1.5, 0.25),
        ] {
            assert!((a(m) - angle).abs() < 1e-14);
        }
    }

    #[test]
    fn parameter_structs_register_on_a_board_and_accept_orders() {
        use oxel_systems::params::{Board, Order, Tuned, Value};
        let mut board = Board::default();
        let mut tuned = Tuned::new(SoilParams::default());
        board.read(&mut tuned);
        assert!(board.rows.len() >= 75, "got {} rows", board.rows.len());

        let sand = Layer {
            soil: [0., 0.8, 0., 0.],
            compaction: 0.6,
            rut: 0.04,
            ..Layer::default()
        };
        let base_strength = sand.strength_with(80e3, 0.27, &tuned);
        let faults =
            Order::Set("bearing/packed sand bearing".into(), Value::Number(10.0)).obey(&mut tuned);
        assert!(faults.is_empty(), "{faults:?}");
        let stiff_strength = sand.strength_with(80e3, 0.27, &tuned);
        assert!(
            stiff_strength.sinkage < 0.8 * base_strength.sinkage,
            "bearing order must reduce compacted sand sinkage: base={}, stiff={}",
            base_strength.sinkage,
            stiff_strength.sinkage
        );

        let faults = Order::Set(
            "sand shear/sand shear length ratio".into(),
            Value::Number(0.96),
        )
        .obey(&mut tuned);
        assert!(faults.is_empty(), "{faults:?}");
        let soft_shear = sand.strength_with(80e3, 0.27, &tuned);
        assert!(
            soft_shear.shear_length > 1.5 * stiff_strength.shear_length,
            "sand shear order must increase shear length: before={}, after={}",
            stiff_strength.shear_length,
            soft_shear.shear_length
        );

        let damp_clay = Profile::new(Layer {
            soil: [0., 0., 0., 0.5],
            moisture: 0.35,
            ..Layer::default()
        });
        let base_coh = damp_clay.strata_with(&tuned).at(0.2).cohesion;
        let faults =
            Order::Set("depth/soaked clay cohesion".into(), Value::Number(6000.0)).obey(&mut tuned);
        assert!(faults.is_empty(), "{faults:?}");
        let strong_coh = damp_clay.strata_with(&tuned).at(0.2).cohesion;
        assert!(
            strong_coh > base_coh + 3000.,
            "depth order must change Profile/Strata cohesion: base={base_coh}, strong={strong_coh}"
        );

        let cold_snow = snow::Snow {
            depth: 0.3,
            swe: 0.09,
            temperature: -10.,
            bond: 0.6,
            grain: snow::GRAIN_M,
            ..Default::default()
        };
        let base_drift = cold_snow.drifts_at_with(&tuned.snow_loft, &tuned.snow_bonds);
        let faults = Order::Set(
            "snow loft/snow drift Bagnold factor".into(),
            Value::Number(0.4),
        )
        .obey(&mut tuned);
        assert!(faults.is_empty(), "{faults:?}");
        let harder_drift = cold_snow.drifts_at_with(&tuned.snow_loft, &tuned.snow_bonds);
        assert!(
            harder_drift > base_drift * 1.4,
            "snow loft order must change drifts_at: base={base_drift}, harder={harder_drift}"
        );
    }

    fn assert_layer_bits_eq(a: &Layer, b: &Layer) {
        assert_eq!(a.bed.to_bits(), b.bed.to_bits());
        for k in 0..4 {
            assert_eq!(a.soil[k].to_bits(), b.soil[k].to_bits());
        }
        for k in 0..2 {
            assert_eq!(a.velocity[k].to_bits(), b.velocity[k].to_bits());
        }
        for k in 0..3 {
            assert_eq!(a.travel[k].to_bits(), b.travel[k].to_bits());
        }
        assert_eq!(a.moisture.to_bits(), b.moisture.to_bits());
        assert_eq!(a.compaction.to_bits(), b.compaction.to_bits());
        assert_eq!(a.passes.to_bits(), b.passes.to_bits());
        assert_eq!(a.rut.to_bits(), b.rut.to_bits());
        assert_eq!(a.confinement.to_bits(), b.confinement.to_bits());
        assert_eq!(a.firmness.to_bits(), b.firmness.to_bits());
    }

    #[test]
    fn layer_checkpoint_roundtrips_exact_bits_and_rejects_corrupt_inputs() {
        let original = Layer {
            bed: -12.345_678_901_234,
            soil: [0.07, 0.31, 0.19, 0.05],
            velocity: [-0.0, 0.423_19],
            travel: [1.25, -0.031_25, 0.777_777],
            moisture: 0.384_21,
            compaction: 0.512_34,
            passes: 3.75,
            rut: 0.061_25,
            confinement: 48_321.5,
            firmness: 745_000.25,
        };
        let bytes = original.checkpoint().unwrap();
        let mut restored = Layer::default();
        restored.restore(&bytes).unwrap();
        assert_layer_bits_eq(&original, &restored);

        // Corrupt length, magic and version must fail without clobbering destination.
        let snapshot = restored;
        let truncated = &bytes[..bytes.len() - 1];
        assert_eq!(
            restored.restore(truncated).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        let mut bad_magic = bytes.clone();
        bad_magic[0] = b'X';
        assert_eq!(
            restored.restore(&bad_magic).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        let mut bad_version = bytes.clone();
        bad_version[4..8].copy_from_slice(&99u32.to_le_bytes());
        assert_eq!(
            restored.restore(&bad_version).unwrap_err().kind(),
            std::io::ErrorKind::InvalidData
        );
        assert_layer_bits_eq(&snapshot, &restored);

        // Codec pins IEEE-754 bit-exact roundtrip including non-finite payloads.
        let special = Layer {
            bed: f64::INFINITY,
            soil: [
                f64::NEG_INFINITY,
                f64::from_bits(0x7ff8_0000_0000_1234),
                -0.0,
                f64::from_bits(0xfff8_0000_0000_5678),
            ],
            velocity: [f64::INFINITY, f64::NEG_INFINITY],
            travel: [0.0, -0.0, f64::from_bits(0x7ff8_1234_5678_9abc)],
            moisture: 0.5,
            compaction: 0.0,
            passes: 1.0,
            rut: 0.0,
            confinement: f64::INFINITY,
            firmness: f64::from_bits(0x7ff8_0000_0000_9999),
        };
        let special_bytes = special.checkpoint().unwrap();
        let mut special_out = Layer::default();
        special_out.restore(&special_bytes).unwrap();
        assert_layer_bits_eq(&special, &special_out);
    }

    #[test]
    fn layer_checkpoint_matches_uninterrupted_run_for_120_ticks() {
        let dx = 0.14;
        let area = dx * dx;
        let dt = 1. / 60.;
        let face = Face {
            normal: [1., 0.],
            length: dx,
            distance: dx,
        };
        let step_row = |cells: &mut [Layer; 5], tick: usize| {
            if tick == 10 || tick == 65 {
                let load = Load {
                    pressure: 75e3,
                    width: 0.25,
                    length: 0.25,
                    exposure: 0.35,
                    target_sinkage: None,
                    impulse: [12., 0.],
                    reach: None,
                    dt,
                };
                cells[2].press_covered(load, area, 0.8, 0.8);
            }
            let old = *cells;
            let mut changes = [Change::default(); 5];
            let mut fluxes = [Flux::default(); 4];
            for i in 0..4 {
                fluxes[i] = flux_between(&old[i], &old[i + 1], face, [dx, 0.], dt);
                if fluxes[i].volume > 0. {
                    changes[i].outgoing += fluxes[i].volume;
                } else {
                    changes[i + 1].outgoing -= fluxes[i].volume;
                }
            }
            let factors: [f64; 5] = std::array::from_fn(|i| changes[i].factor(&old[i], area));
            for i in 0..4 {
                let share = if fluxes[i].volume >= 0. {
                    factors[i]
                } else {
                    factors[i + 1]
                };
                let (left, right) = changes.split_at_mut(i + 1);
                exchange(
                    &old[i],
                    &old[i + 1],
                    fluxes[i],
                    share,
                    &mut left[i],
                    &mut right[0],
                );
            }
            for i in 0..5 {
                advance(&mut cells[i], area, dt, changes[i]);
            }
        };

        let mut continuous: [Layer; 5] = std::array::from_fn(|i| Layer {
            bed: 1.5 - 0.14 * i as f64,
            soil: [0.05, 0.45 - 0.05 * i as f64, 0.12, 0.04],
            velocity: [0.15, 0.],
            travel: [0.02 * i as f64, 0., -0.01 * i as f64],
            moisture: 0.22 + 0.04 * i as f64,
            compaction: 0.15 * i as f64,
            passes: 1. + 0.25 * i as f64,
            rut: 0.01 * i as f64,
            confinement: 2500. * (i as f64 + 1.),
            firmness: 120_000. * i as f64,
        });
        let initial_tail = continuous[4].loose_depth();
        for tick in 0..30 {
            step_row(&mut continuous, tick);
        }
        let saved: Vec<Vec<u8>> = continuous.iter().map(|c| c.checkpoint().unwrap()).collect();
        let mut restored = [Layer::default(); 5];
        for (cell, bytes) in restored.iter_mut().zip(&saved) {
            cell.restore(bytes).unwrap();
        }
        for tick in 30..150 {
            step_row(&mut continuous, tick);
            step_row(&mut restored, tick);
            for (a, b) in continuous.iter().zip(&restored) {
                assert_layer_bits_eq(a, b);
            }
        }
        // Ensure non-trivial downslope transport actually occurred over the 120 ticks.
        assert!(
            continuous[4].loose_depth() > initial_tail + 0.01,
            "expected tail cell to gain > 1 cm, initial={initial_tail:.4} m, final={:.4} m",
            continuous[4].loose_depth()
        );
    }

    #[test]
    fn sand_rut_remoulding_guards_nonpositive_depth_and_damp_sand() {
        let dry = Layer {
            soil: [0., 0.5, 0., 0.],
            moisture: 0.,
            rut: 0.08,
            passes: 1.,
            ..Layer::default()
        };
        let first_pass = Layer { passes: 0.5, ..dry };
        let damp = Layer {
            moisture: 0.44,
            ..dry
        };
        let fresh_dry = Layer {
            rut: 0.,
            passes: 0.,
            ..dry
        };
        let fresh_damp = Layer {
            rut: 0.,
            passes: 0.,
            ..damp
        };

        // Nonpositive remould depth disables rut remoulding cleanly (no negative disturbance).
        let mut disabled = SoilParams::default();
        disabled.sand_shear.rut_remould_m = -0.05;
        let s_disabled = dry.strength_with(40e3, 0.25, &disabled);
        let s_fresh = fresh_dry.strength_with(40e3, 0.25, &disabled);
        assert!(s_disabled.shear_length > 0.);
        assert!((s_disabled.shear_length - s_fresh.shear_length).abs() < 1e-12);
        assert!((s_disabled.shear_pa - s_fresh.shear_pa).abs() < 1e-12);

        // Damp sand at moisture 0.44 has dry_sand() == 0, so dry-sand rut remoulding does not apply.
        let default = SoilParams::default();
        assert_eq!(damp.dry_sand(), 0.);
        let s_damp_rut = damp.strength_with(40e3, 0.25, &default);
        let s_damp_fresh = fresh_damp.strength_with(40e3, 0.25, &default);
        assert!((s_damp_rut.shear_length - s_damp_fresh.shear_length).abs() < 1e-12);
        assert!((s_damp_rut.shear_pa - s_damp_fresh.shear_pa).abs() < 1e-12);

        // A wheel still on its first pass (passes <= 0.5) does not soften its own rut.
        let s_first_pass = first_pass.strength_with(40e3, 0.25, &default);
        let s_dry_fresh = fresh_dry.strength_with(40e3, 0.25, &default);
        assert!((s_first_pass.shear_length - s_dry_fresh.shear_length).abs() < 1e-12);
        assert!((s_first_pass.shear_pa - s_dry_fresh.shear_pa).abs() < 1e-12);

        // Dry sand with a prior pass (passes >= 1) and rut > 0 increases shear length and lowers peak shear.
        let s_dry_rut = dry.strength_with(40e3, 0.25, &default);
        assert!(s_dry_rut.shear_length > s_dry_fresh.shear_length);
        assert!(s_dry_rut.shear_pa < s_dry_fresh.shear_pa);
    }

    #[test]
    fn firmness_scales_bearing_by_cone_index_and_loosening_is_permanent() {
        let remoulded = Layer {
            soil: [0., 0.36, 0.24, 0.],
            compaction: 0.3,
            moisture: 0.4,
            ..Layer::default()
        };
        let base_ci = remoulded.base_cone_index();
        assert!(
            (250e3..=360e3).contains(&base_ci),
            "unexpected baseline CI {base_ci}"
        );
        let mut forest = Layer {
            firmness: remoulded.firmness_for_cone_index(GroundKind::ForestFloor.cone_index_pa()),
            ..remoulded
        };
        assert!((forest.cone_index() - 985e3).abs() < 1e-6);

        let soft_s = remoulded.strength(120e3, 0.3);
        let firm_s = forest.strength(120e3, 0.3);
        assert!(
            firm_s.sinkage < 0.35 * soft_s.sinkage,
            "985 kPa till should sink far less than remoulded baseline: {} vs {}",
            firm_s.sinkage,
            soft_s.sinkage
        );
        // Surface friction/cohesion stays on the soil-rubber law.
        assert_eq!(firm_s.shear_pa, soft_s.shear_pa);

        // Churning / digging lowers firmness permanently; sitting still does not restore it.
        let before = forest.firmness;
        forest.drag(0.15);
        assert!(
            forest.firmness < before * 0.4,
            "dragging 15 cm should sever most root-zone firmness: {} -> {}",
            before,
            forest.firmness
        );
        let after_drag = forest.firmness;
        fade(&mut forest, 3600.);
        assert_eq!(forest.firmness, after_drag);

        // Pouring loose soil dilutes remaining firmness.
        let before_pour = forest.firmness;
        forest.deposit_moist([0., 0., 0.3, 0.], 1., [0.; 2], [0.; 3], 0.2);
        assert!(forest.firmness < before_pour);
    }
}
