//! In-situ ground firmness (cone index reinforcement from undisturbed structure,
//! root mats, and embedded stones) and the single published table of natural
//! ground kinds used by maps and validation rigs.
//!
//! In WES / Bekker terramechanics (Freitag 1965, WES TR 3-666 report 1; Turnage
//! 1972, WES TR 3-666 report 8; Wismer & Luth 1973; Wong, *Theory of Ground
//! Vehicles*, ch. 2), cone index `CI` (average 0–150 mm penetration resistance
//! of a standard 30° cone, ASAE S313.3) scales the effective bearing modulus
//! `k_eq = k_c / b + k_phi` linearly at fixed exponent `n`. Keeping the remoulded
//! mineral plate baseline at `firmness = 0` preserves all existing loose-soil
//! measurements bit-for-bit while allowing undisturbed natural ground (roots,
//! stones, overconsolidated till, compacted earth roads) to carry realistic loads.

/// Standard ASAE S313.3 cone-penetrometer averaging depth, m (0–150 mm).
pub const CONE_INDEX_DEPTH_M: f64 = 0.15;

/// Standard ASAE S313.3 30° circular cone base diameter, m (`323 mm²` base area).
pub const CONE_DIAMETER_M: f64 = 0.02027;

/// Characteristic disturbance depth over which digging, ploughing, blasting,
/// sliding, or wheelspin severs the near-surface root mat and undisturbed fabric,
/// m (matches the ASAE S313.3 0–150 mm bearing layer and topsoil structural root
/// zone of Jackson et al. 1996; Cofie et al. 2000).
pub const ROOT_ZONE_M: f64 = 0.15;

/// Ratio of 30° smooth-steel cone resistance to vertical plate pressure for a
/// mineral with internal friction slope `mu = tan(phi)`:
/// `C = (sin² α + K_0 cos² α) (1 + tan δ cot α)` with apex half-angle `α = 15°`,
/// Jaky (1944) `K_0 = 1 - sin φ`, and Potyondy (1961, *Géotechnique* 11:339–353)
/// smooth-steel interface friction `δ = 0.5 φ` (Rohani & Baladi 1981, WES TR GL-81-5).
#[inline]
pub fn cone_factor(mu: f64) -> f64 {
    const ALPHA: f64 = 15.0_f64 * std::f64::consts::PI / 180.0;
    let phi = mu.max(0.).atan();
    let k0 = 1. - phi.sin();
    let (s, c) = ALPHA.sin_cos();
    let cot_a = c / s;
    (s * s + k0 * c * c) * (1. + (0.5 * phi).tan() * cot_a)
}

/// Published breakdown of an undisturbed site's 0–15 cm cone index (Pa) and its
/// root-mat and stone/structure contributions.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GroundFirmness {
    /// Target undisturbed 0–15 cm cone index, Pa (`0.` means remoulded mineral
    /// baseline only, with no added structural firmness).
    pub cone_index_pa: f64,
    /// Representative share carried by live fibrous/woody roots in the upper
    /// 0–15 cm, Pa (Wu 1976; Waldron 1977; Cofie et al. 2000; Eliasson &
    /// Wästerlund 2007).
    pub roots_pa: f64,
    /// Representative share carried by interlocked stones/coarse fragments and
    /// undisturbed soil structure or road crust, Pa (Eliasson 2005; Rücknagel
    /// et al. 2013; Affleck 2005).
    pub stones_and_structure_pa: f64,
}

/// Named natural and prepared ground kinds with published 0–15 cm cone indices.
/// Maps name a kind rather than raw numbers so every map value traces back to
/// this single sourced table.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum GroundKind {
    /// Disturbed, tilled, dug, poured, or waterlogged ground with no added
    /// root-mat or structural firmness (baseline mineral plates only:
    /// NASA TM-20250006958 table 1; Wong, *Theory of Ground Vehicles*, table 2.3).
    #[default]
    Remoulded,
    /// Unconsolidated sorted beach / shore sand with no roots or stone interlock
    /// (Turnage 1972, WES TR 3-666 report 8; WES MP 4-535, 1962, fig. 6:
    /// ~130–240 kPa CI, already captured by the mineral sand plate table).
    Beach,
    /// Established grass meadow or old pasture turf: fibrous grass root mat plus
    /// undisturbed loamy soil structure (~800 kPa total 0–15 cm CI; Freitag 1965,
    /// WES TR 3-666 report 1; Waldron 1977, *SSSAJ* 41:843; Cofie, Koolen &
    /// Horvath 2000, *Plant Soil* 221:113–122).
    Meadow,
    /// Boreal/temperate woodland floor on stony moraine till with tree root mat
    /// (985 kPa total 0–15 cm CI; Eliasson 2005, *Silva Fennica* 39(4):549–557,
    /// table 1; Eliasson & Wästerlund 2007, *Forestry* 80(5):527–537; Rücknagel
    /// et al. 2013, *Geoderma* 204–205:130–137).
    ForestFloor,
    /// Unpaved dirt road or heavily trodden earth/gravel track: traffic-consolidated
    /// crust and interlocked stone aggregate (~1750 kPa total 0–15 cm CI;
    /// Turnage 1972, WES TR 3-666; Affleck 2005, ERDC/CRREL TR-05-12;
    /// US Army TM 5-822-12 unsurfaced earth road range 1.5–2.2 MPa).
    DirtRoad,
}

impl GroundKind {
    /// Published 0–15 cm cone index and root/stone breakdown for this ground kind.
    #[inline]
    pub const fn firmness(self) -> GroundFirmness {
        match self {
            Self::Remoulded => GroundFirmness {
                cone_index_pa: 0.,
                roots_pa: 0.,
                stones_and_structure_pa: 0.,
            },
            Self::Beach => GroundFirmness {
                cone_index_pa: 0.,
                roots_pa: 0.,
                stones_and_structure_pa: 0.,
            },
            Self::Meadow => GroundFirmness {
                cone_index_pa: 800_000.,
                roots_pa: 220_000.,
                stones_and_structure_pa: 130_000.,
            },
            Self::ForestFloor => GroundFirmness {
                cone_index_pa: 985_000.,
                roots_pa: 340_000.,
                stones_and_structure_pa: 400_000.,
            },
            Self::DirtRoad => GroundFirmness {
                cone_index_pa: 1_750_000.,
                roots_pa: 0.,
                stones_and_structure_pa: 900_000.,
            },
        }
    }

    /// Target undisturbed 0–15 cm cone index in Pa (`0.` = mineral baseline only).
    #[inline]
    pub const fn cone_index_pa(self) -> f64 {
        self.firmness().cone_index_pa
    }
}

/// Bearing pressure scaling factor `CI_0 / (CI_0 + firmness)` from WES/Bekker
/// cone-index proportionality (`k_eq ∝ CI`, Freitag 1965; Turnage 1972;
/// Wismer & Luth 1973; Wong ch. 2). Returns `1.0` when `firmness_pa <= 0`
/// or `base_ci_pa <= 0`.
#[inline]
pub fn bearing_scale(base_ci_pa: f64, firmness_pa: f64) -> f64 {
    if firmness_pa > 0. && base_ci_pa > 0. && firmness_pa.is_finite() && base_ci_pa.is_finite() {
        base_ci_pa / (base_ci_pa + firmness_pa)
    } else {
        1.
    }
}
