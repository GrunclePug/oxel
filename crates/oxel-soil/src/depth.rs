//! What the ground is at a depth. Plates, wheels, roots, piles and shovels all
//! ask here, and so do banks that may slide. The answer follows from the column
//! at that moment and is stored nowhere.
use super::{G, Layer, bank, pores, weighted};
pub use pores::WATER_DENSITY;

/// Strength at one depth below one place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Soil {
    /// Shear strength without any weight, Pa. Also what it bears in tension.
    pub cohesion: f64,
    /// Tangent of the friction angle.
    pub friction: f64,
    /// Weight that the grains carry, Pa. Water in the pores carries its share.
    pub stress: f64,
    /// Mass per volume with its water, kg/m³.
    pub density: f64,
}
impl Soil {
    /// Largest shear stress it holds under the weight that lies on it, Pa.
    pub fn shear(&self) -> f64 {
        self.cohesion + self.stress.max(0.) * self.friction
    }
}

/// The ground below one place, with depths from its present surface in m.
///
/// ```
/// use oxel_soil::{Layer, Profile};
/// let sand = Layer { soil: [0., 2., 0., 0.], moisture: 0.2, ..Layer::default() };
/// let beach = Profile::new(sand);
/// let flooded = Profile { table: 0., ..beach };
/// assert!(beach.at(0.3).cohesion > 400.); // damp sand sticks
/// assert_eq!(flooded.at(0.3).cohesion, 0.);
/// assert!(flooded.at(0.3).stress < 0.7 * beach.at(0.3).stress);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Profile {
    /// Minerals, packing and how wet the top 5 cm are.
    pub layer: Layer,
    /// Share of the pores that is full further down, above the water table.
    pub damp: f64,
    /// Depth to which fresh water has come from above, and the share of the
    /// pores that it fills there.
    pub wetted: [f64; 2],
    /// Depth of the water table. Infinite without one, negative where water
    /// stands on the ground.
    pub table: f64,
    /// Depth and temperature in °C of frozen ground.
    pub frost: [f64; 2],
    /// Weight on the ground that is not soil, such as snow, Pa.
    pub load: f64,
    /// Hardness and joints of the rock below, each from 0 to 1.
    pub rock: [f64; 2],
}

oxel_systems::params! {
    /// Depth-profile cohesion and substrate strength parameters.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct DepthParams {
        /// Depth of the soil skin governed by surface moisture, m.
        pub skin_m: f64 = 0.05, "surface moisture skin" [0.01..=0.25, "m", 0.01];
        /// Residual cohesion kept by soaked clay, Pa.
        pub clay_pa: f64 = 2070., "soaked clay cohesion" [200.0..=10_000.0, "Pa", 100.0];
        /// Cohesion of frozen gravel/sand at -1 °C with full pores (Baker et al. 1982), Pa.
        pub frozen_coarse_pa: f64 = 3.2e6, "frozen sand cohesion" [2e5..=1e7, "Pa", 1e5];
        /// Cohesion of frozen dirt/mud at -1 °C (Azmatch et al. 2010), Pa.
        pub frozen_fine_pa: f64 = 1e6, "frozen fine cohesion" [1e5..=5e6, "Pa", 1e5];
        /// Maximum capillary cohesion retained by broken soil crumbs, Pa.
        pub crumbs_pa: f64 = 600., "broken crumb cohesion" [50.0..=3000.0, "Pa", 50.0];
        /// Cohesion of friable rock, Pa.
        pub rock_soft_pa: f64 = 1e5, "friable rock cohesion" [1e4..=1e6, "Pa", 1e4];
        /// Cohesion of sound rock, Pa.
        pub rock_sound_pa: f64 = 1e7, "sound rock cohesion" [1e6..=1e8, "Pa", 5e5];
        /// Density of bedrock, kg/m³.
        pub rock_density: f64 = 2600., "bedrock density" [2000.0..=3200.0, "kg/m³", 50.0];
    }
}

/// Depth of the soil that the surface moisture speaks for.
impl Profile {
    /// Soil that is as damp all the way down as at its surface, without ground
    /// water or frost.
    pub fn new(layer: Layer) -> Self {
        Self {
            layer,
            damp: layer.moisture,
            wetted: [0.; 2],
            table: f64::INFINITY,
            frost: [0.; 2],
            load: 0.,
            rock: [0.7, 0.2],
        }
    }
    /// Share of the pores that is full of water at a depth.
    pub fn filled(&self, depth: f64) -> f64 {
        self.filled_with(depth, &DepthParams::default())
    }
    /// Share of the pores that is full of water at a depth, using caller-supplied depth parameters.
    pub fn filled_with(&self, depth: f64, p: &DepthParams) -> f64 {
        if depth >= self.table {
            return 1.;
        }
        let own = if depth < p.skin_m {
            self.layer.moisture
        } else {
            self.damp
        };
        let fresh = if depth < self.wetted[0] {
            self.wetted[1]
        } else {
            0.
        };
        own.max(fresh).clamp(0., 1.)
    }
    /// What the ground is at a depth. Below the loose soil that is rock.
    pub fn at(&self, depth: f64) -> Soil {
        self.strata().at(depth)
    }
    /// What the ground is at a depth using caller-supplied soil parameters.
    pub fn at_with(&self, depth: f64, params: &crate::SoilParams) -> Soil {
        self.strata_with(params).at(depth)
    }
    /// Depths at which its zones end, from the top: the skin, what fresh water has
    /// reached, the water table and the rock at `h`.
    fn edges(&self, h: f64, skin_m: f64) -> [f64; 4] {
        let mut edges = [skin_m, self.wetted[0], self.table].map(|e| e.clamp(0., h));
        edges.sort_unstable_by(f64::total_cmp);
        let [a, b, c] = edges;
        [a, b, c, h]
    }
    /// Whether it sticks at all, as [`Strata::sticks`]. Most soil that does sticks
    /// by far more than it has to, or has nothing that sticks, and then this is quick.
    pub fn sticks(&self) -> bool {
        self.sticks_with(&crate::SoilParams::default())
    }
    /// Whether it sticks at all using caller-supplied soil parameters.
    pub fn sticks_with(&self, params: &crate::SoilParams) -> bool {
        let p = &params.depth;
        let sticks_pa = params.bank.sticks_pa;
        let (h, parts, rubs) = (self.layer.depth(), self.layer.fractions(), pores::LOOSEST);
        let (mut top, mut most) = (0., 0_f64);
        for end in self.edges(h, p.skin_m) {
            if end > top && (h <= p.skin_m || end > p.skin_m) {
                let pulls =
                    pores::pull_with(parts, self.filled_with(0.5 * (top + end), p), &params.pores);
                // Packed grains rub harder than loose ones, and all minerals add up.
                let least = (0..4)
                    .map(|i| parts[i] * pulls[i] * rubs[i])
                    .fold(parts[3] * p.clay_pa, f64::max);
                if least > 1.01 * sticks_pa {
                    return true;
                }
                // No soil rubs with more than its own weight.
                most = most.max(weighted(parts, pulls) + parts[3] * p.clay_pa);
            }
            top = end;
        }
        most > sticks_pa && self.strata_with(params).sticks()
    }
    /// The same with the part worked out that all depths share, for many of them.
    pub fn strata(&self) -> Strata {
        self.strata_with(&crate::SoilParams::default())
    }
    /// Build a reusable [`Strata`] using caller-supplied soil parameters.
    pub fn strata_with(&self, params: &crate::SoilParams) -> Strata {
        let p = &params.depth;
        let l = &self.layer;
        let (h, dry, pores, parts) = (l.depth(), l.density(), l.porosity(), l.fractions());
        let rubs = l.grain_friction_with(&params.pores);
        let mut top = 0.;
        let mut last = (f64::NAN, [0.; 4]);
        let zones = self.edges(h, p.skin_m).map(|end| {
            let filled = self.filled_with(0.5 * (top + end), p);
            let mut zone = Zone {
                end,
                filled,
                density: dry + WATER_DENSITY * pores * filled,
                ..Zone::default()
            };
            if end > top {
                // Zones side by side are often as damp as each other.
                if filled != last.0 {
                    last = (filled, pores::pull_with(parts, filled, &params.pores));
                }
                let pulls = last.1;
                let mut sticks: [f64; 4] = std::array::from_fn(|i| pulls[i] * rubs[i]);
                sticks[3] += p.clay_pa;
                zone.cohesion = weighted(parts, sticks);
                // Crumbs in water have nothing that pulls them together.
                zone.crumbs = if filled > Strata::FULL {
                    0.
                } else {
                    weighted(parts, sticks.map(|c| c.min(p.crumbs_pa)))
                };
            }
            top = end;
            zone
        });
        let [hard, joints] = self.rock.map(|v| v.clamp(0., 1.));
        let [frozen, cold] = self.frost;
        let frozen_pa = [
            p.frozen_coarse_pa,
            p.frozen_coarse_pa,
            p.frozen_fine_pa,
            p.frozen_fine_pa,
        ];
        Strata {
            zones,
            friction: weighted(parts, rubs),
            yields: bank::yields(l, &params.bank),
            table: self.table.max(0.),
            load: self.load,
            // Ice holds only where there is water.
            ice: [frozen, weighted(parts, frozen_pa) * (-cold).max(0.).sqrt()],
            rock: (p.rock_soft_pa.ln()
                + (p.rock_sound_pa.ln() - p.rock_soft_pa.ln()) * hard * (1. - joints))
                .exp(),
            skin_m: p.skin_m,
            rock_density: p.rock_density,
            bank: params.bank,
        }
    }
}

#[derive(Clone, Copy, Debug, Default)]
struct Zone {
    /// Depth at which it ends, m.
    end: f64,
    filled: f64,
    density: f64,
    cohesion: f64,
    /// Cohesion once it has broken into crumbs.
    crumbs: f64,
}

/// A [`Profile`] that is quick to ask at many depths.
#[derive(Clone, Copy, Debug)]
pub struct Strata {
    /// From the top: the skin, what fresh water has reached, damp and soaked
    /// soil, in the order in which they lie. Some may be empty.
    zones: [Zone; 4],
    pub friction: f64,
    yields: f64,
    table: f64,
    load: f64,
    ice: [f64; 2],
    rock: f64,
    skin_m: f64,
    rock_density: f64,
    pub(super) bank: bank::BankLaws,
}

impl Strata {
    /// Filled share of the pores above which the water carries weight once the soil
    /// moves. What air is left is shut in and gives way. The slopes of Iverson and
    /// others 1997 slid when they were 55 to 92 % full.
    pub const FULL: f64 = 0.85;
    /// Where the loose soil ends, m.
    pub fn depth(&self) -> f64 {
        self.zones[3].end
    }
    /// Depth of the water table, m.
    pub fn table(&self) -> f64 {
        self.table
    }
    /// Share of the pressure of its water that stays when it starts to slide.
    pub fn yields(&self) -> f64 {
        self.yields
    }
    /// Depths at which layers end, down to the rock, m.
    pub fn beds(&self) -> impl Iterator<Item = f64> + '_ {
        let mut top = 0.;
        self.zones.iter().filter_map(move |z| {
            let some = z.end > top;
            top = z.end;
            some.then_some(z.end)
        })
    }
    /// Cohesion of the layer that sticks most, below the skin unless that is all.
    pub(super) fn stickiest(&self) -> f64 {
        let skin = self.skin_m;
        let first = usize::from(self.depth() > skin);
        let mut top = 0.;
        let mut most = 0_f64;
        for z in &self.zones {
            if z.end > top && (first == 0 || z.end > skin) {
                most = most.max(z.cohesion);
            }
            top = z.end;
        }
        most
    }
    /// Pressure at a depth of water that fills the soil above it without having
    /// met the ground water yet, once that soil moves and squeezes it, Pa.
    pub(super) fn squeezed(&self, depth: f64) -> f64 {
        let (mut top, mut full) = (0., 0.);
        for z in &self.zones {
            let thick = (z.end.min(depth) - top).max(0.);
            if thick > 0. {
                full = if z.filled > Self::FULL {
                    full + thick
                } else {
                    0.
                };
            }
            top = z.end;
        }
        full * WATER_DENSITY * G
    }
    /// Pressure of the water in the pores at a depth, Pa.
    pub fn water(&self, depth: f64) -> f64 {
        (depth - self.table).max(0.) * WATER_DENSITY * G
    }
    /// Weight of everything above a depth, Pa, without water that stands on it.
    pub fn weight(&self, depth: f64) -> f64 {
        let mut top = 0.;
        let mut mass = 0.;
        for z in &self.zones {
            mass += (z.end.min(depth) - top).max(0.) * z.density;
            top = z.end;
        }
        self.load + (mass + (depth - top).max(0.) * self.rock_density) * G
    }
    fn zone(&self, depth: f64) -> Option<&Zone> {
        let mut top = 0.;
        self.zones.iter().find(|z| {
            let inside = z.end > top && depth <= z.end;
            top = z.end;
            inside
        })
    }
    /// What the ground is at a depth.
    pub fn at(&self, depth: f64) -> Soil {
        let depth = depth.max(0.);
        let stress = self.weight(depth) - self.water(depth);
        let Some(zone) = self.zone(depth) else {
            return Soil {
                cohesion: self.rock,
                friction: 0.7,
                stress,
                density: self.rock_density,
            };
        };
        let ice = if depth < self.ice[0] {
            self.ice[1] * zone.filled
        } else {
            0.
        };
        Soil {
            cohesion: zone.cohesion + ice,
            friction: self.friction,
            stress,
            density: zone.density,
        }
    }
    /// Cohesion at a depth once the soil there has broken and moved, Pa.
    pub fn crumbs(&self, depth: f64) -> f64 {
        self.zone(depth).map_or(0., |z| z.crumbs)
    }
}
