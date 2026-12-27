//! Sliding at walking speeds. One Coulomb coefficient per interface.
//!
//! Bowden & Hughes (1939), Evans, Nye & Cheeseman (1976) and Kietzig et al.
//! (2010) describe the film on ice. We approximate its cold branch at one
//! speed. Rubber grips cold ice better (Roberts 1981). For ice on ice see
//! Schulson & Fortt (2012). For snow see Bowden (1953), Colbeck (1988) and
//! Bäurle et al. (2007) on polyethylene.
//!
//! Potyondy (1961, Géotechnique 11, 339–353) measured steel, wood and
//! concrete against soils. The mud values stand for remoulded wet clay.
//! Cohesion in the bed belongs to the soil law (Wong 2010).
//!
//! Gnecco & Meyer (2015, table 2.1) give 0.57 for sliding steel on
//! steel and 0.80 for rubber on concrete. The Wood Handbook (Forest
//! Products Laboratory 2010, ch. 4) gives 0.3–0.5 for smooth dry wood.
//! McKenzie & Karpovich (1968) and Murase (1984) found that the counterface
//! and moisture both matter. Wet here means free water lubricating the
//! contact (see also Grönqvist 1995). Damp wood itself can grip more.
//! These are representative model values. We estimate unmeasured pairs by
//! similarity of the two finishes, especially plastics and mixed deposits.
use oxel_ground::{Land, Location, TerrainSample};
use oxel_systems::params;

/// The outer face of a solid, regardless of its bulk density.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq, Eq)]
pub enum Surface {
    Wood,
    Steel,
    Stone,
    Rubber,
    Plastic,
    Ice,
    Snow,
    Mud,
    Soil,
}

/// Sliding friction with the standard settings. `wet` is the share under
/// water, 0 to 1. Ice and snow use temperature in °C instead.
pub fn friction(a: Surface, b: Surface, wet: f64, temp_c: f64) -> f64 {
    Friction::default().pair(a, b, wet, temp_c)
}

params! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Film {
        /// Sliding without free water.
        dry: f64 = 0., "dry" [0.0..=2., "", 0.01];
        /// A film covers the contact.
        wet: f64 = 0., "wet" [0.0..=2., "", 0.01];
    }
}

params! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    struct Frost {
        /// Sliding at the melting point.
        warm: f64 = 0., "at melting" [0.0..=2., "", 0.01];
        /// Sliding at or below the cold limit.
        cold: f64 = 0., "cold" [0.0..=2., "", 0.01];
    }
}

params! {
    #[derive(Clone, Debug, PartialEq)]
    pub(crate) struct Friction {
        /// Use the two surfaces where both are known.
        pub enabled: bool = true, "material pairs";
        /// Restitution between vehicle panels. Monson (1995), fig. 5.32,
        /// full frontal, transverse engine, closing at about 61 km/h.
        pub panels: f64 = 0.14, "vehicle panel restitution" [0.0..=1., "", 0.01];
        /// Temperature below melting at which the cold values apply.
        cold: f64 = 20., "cold limit" [1.0..=50., "K"];
        /// Time for a film away from water to thin by a factor of e.
        pub drying: f64 = 120., "drying time" [1.0..=3600., "s"];
        /// Least cover that hides the ground underneath.
        cover: f64 = 0.005, "snow cover" [0.0..=0.1, "m", 0.001];
        /// Above this the grains have almost closed the pores.
        ice: f64 = 750., "ice density" [400.0..=917., "kg/m³"];
        /// Pore filling at which fine soil smears like mud.
        soaked: f64 = 0.9, "saturation" [0.51..=1., "", 0.01];
        /// Dry and under a water film.
        wood_wood: Film = Film { dry: 0.45, wet: 0.22 }, "wood on wood";
        /// Dry and under a water film.
        wood_steel: Film = Film { dry: 0.40, wet: 0.22 }, "wood on steel";
        /// Dry and under a water film.
        steel_steel: Film = Film { dry: 0.57, wet: 0.30 }, "steel on steel";
        /// Dry and under a water film.
        wood_stone: Film = Film { dry: 0.55, wet: 0.35 }, "wood on stone";
        /// Dry and under a water film.
        steel_stone: Film = Film { dry: 0.45, wet: 0.30 }, "steel on stone";
        /// Dry and under a water film.
        stone_stone: Film = Film { dry: 0.70, wet: 0.50 }, "stone on stone";
        /// Dry and under a water film.
        wood_rubber: Film = Film { dry: 0.70, wet: 0.40 }, "wood on rubber";
        /// Dry and under a water film.
        steel_rubber: Film = Film { dry: 0.75, wet: 0.45 }, "steel on rubber";
        /// Dry and under a water film.
        stone_rubber: Film = Film { dry: 0.80, wet: 0.60 }, "stone on rubber";
        /// Dry and under a water film.
        rubber_rubber: Film = Film { dry: 1.00, wet: 0.65 }, "rubber on rubber";
        /// Dry and under a water film.
        wood_plastic: Film = Film { dry: 0.32, wet: 0.20 }, "wood on plastic";
        /// Dry and under a water film.
        steel_plastic: Film = Film { dry: 0.25, wet: 0.15 }, "steel on plastic";
        /// Dry and under a water film.
        stone_plastic: Film = Film { dry: 0.35, wet: 0.22 }, "stone on plastic";
        /// Dry and under a water film.
        rubber_plastic: Film = Film { dry: 0.55, wet: 0.35 }, "rubber on plastic";
        /// Dry and under a water film.
        plastic_plastic: Film = Film { dry: 0.30, wet: 0.18 }, "plastic on plastic";
        /// Dry and under a water film.
        wood_soil: Film = Film { dry: 0.55, wet: 0.35 }, "wood on soil";
        /// Dry and under a water film.
        steel_soil: Film = Film { dry: 0.45, wet: 0.28 }, "steel on soil";
        /// Dry and under a water film.
        stone_soil: Film = Film { dry: 0.65, wet: 0.42 }, "stone on soil";
        /// Dry and under a water film.
        rubber_soil: Film = Film { dry: 0.75, wet: 0.45 }, "rubber on soil";
        /// Dry and under a water film.
        plastic_soil: Film = Film { dry: 0.35, wet: 0.22 }, "plastic on soil";
        /// Dry and under a water film.
        soil_soil: Film = Film { dry: 0.65, wet: 0.40 }, "soil on soil";
        /// Sliding on saturated clay.
        wood_mud: f64 = 0.18, "wood on mud" [0.0..=2., "", 0.01];
        /// Sliding on saturated clay.
        steel_mud: f64 = 0.15, "steel on mud" [0.0..=2., "", 0.01];
        /// Sliding on saturated clay.
        stone_mud: f64 = 0.26, "stone on mud" [0.0..=2., "", 0.01];
        /// Sliding on saturated clay.
        rubber_mud: f64 = 0.22, "rubber on mud" [0.0..=2., "", 0.01];
        /// Sliding on saturated clay.
        plastic_mud: f64 = 0.13, "plastic on mud" [0.0..=2., "", 0.01];
        /// Sliding on saturated clay.
        soil_mud: f64 = 0.24, "soil on mud" [0.0..=2., "", 0.01];
        /// Sliding on saturated clay.
        mud_mud: f64 = 0.20, "mud on mud" [0.0..=2., "", 0.01];
        /// At melting and in the cold.
        wood_snow: Frost = Frost { warm: 0.13, cold: 0.19 }, "wood on snow";
        /// At melting and in the cold.
        steel_snow: Frost = Frost { warm: 0.09, cold: 0.14 }, "steel on snow";
        /// At melting and in the cold.
        stone_snow: Frost = Frost { warm: 0.20, cold: 0.28 }, "stone on snow";
        /// At melting and in the cold.
        rubber_snow: Frost = Frost { warm: 0.25, cold: 0.34 }, "rubber on snow";
        /// At melting and in the cold.
        plastic_snow: Frost = Frost { warm: 0.06, cold: 0.11 }, "plastic on snow";
        /// At melting and in the cold.
        soil_snow: Frost = Frost { warm: 0.23, cold: 0.30 }, "soil on snow";
        /// At melting and in the cold.
        mud_snow: Frost = Frost { warm: 0.18, cold: 0.22 }, "mud on snow";
        /// At melting and in the cold.
        snow_snow: Frost = Frost { warm: 0.25, cold: 0.35 }, "snow on snow";
        /// At melting and in the cold.
        wood_ice: Frost = Frost { warm: 0.07, cold: 0.10 }, "wood on ice";
        /// At melting and in the cold.
        steel_ice: Frost = Frost { warm: 0.03, cold: 0.08 }, "steel on ice";
        /// At melting and in the cold.
        stone_ice: Frost = Frost { warm: 0.08, cold: 0.12 }, "stone on ice";
        /// At melting and in the cold.
        rubber_ice: Frost = Frost { warm: 0.12, cold: 0.30 }, "rubber on ice";
        /// At melting and in the cold.
        plastic_ice: Frost = Frost { warm: 0.05, cold: 0.08 }, "plastic on ice";
        /// At melting and in the cold.
        soil_ice: Frost = Frost { warm: 0.10, cold: 0.16 }, "soil on ice";
        /// At melting and in the cold.
        mud_ice: Frost = Frost { warm: 0.08, cold: 0.13 }, "mud on ice";
        /// At melting and in the cold.
        snow_ice: Frost = Frost { warm: 0.10, cold: 0.16 }, "snow on ice";
        /// At melting and in the cold.
        ice_ice: Frost = Frost { warm: 0.05, cold: 0.10 }, "ice on ice";
    }
}

impl Friction {
    pub fn pair(&self, a: Surface, b: Surface, wet: f64, temp_c: f64) -> f64 {
        use Surface::*;
        let wet = wet.clamp(0., 1.);
        let cold = (-temp_c / self.cold).clamp(0., 1.);
        let film = |p: Film| p.dry + wet * (p.wet - p.dry);
        let frost = |p: Frost| p.warm + cold * (p.cold - p.warm);
        match (a, b) {
            (Wood, Wood) => film(self.wood_wood),
            (Wood, Steel) | (Steel, Wood) => film(self.wood_steel),
            (Steel, Steel) => film(self.steel_steel),
            (Wood, Stone) | (Stone, Wood) => film(self.wood_stone),
            (Steel, Stone) | (Stone, Steel) => film(self.steel_stone),
            (Stone, Stone) => film(self.stone_stone),
            (Wood, Rubber) | (Rubber, Wood) => film(self.wood_rubber),
            (Steel, Rubber) | (Rubber, Steel) => film(self.steel_rubber),
            (Stone, Rubber) | (Rubber, Stone) => film(self.stone_rubber),
            (Rubber, Rubber) => film(self.rubber_rubber),
            (Wood, Plastic) | (Plastic, Wood) => film(self.wood_plastic),
            (Steel, Plastic) | (Plastic, Steel) => film(self.steel_plastic),
            (Stone, Plastic) | (Plastic, Stone) => film(self.stone_plastic),
            (Rubber, Plastic) | (Plastic, Rubber) => film(self.rubber_plastic),
            (Plastic, Plastic) => film(self.plastic_plastic),
            (Wood, Soil) | (Soil, Wood) => film(self.wood_soil),
            (Steel, Soil) | (Soil, Steel) => film(self.steel_soil),
            (Stone, Soil) | (Soil, Stone) => film(self.stone_soil),
            (Rubber, Soil) | (Soil, Rubber) => film(self.rubber_soil),
            (Plastic, Soil) | (Soil, Plastic) => film(self.plastic_soil),
            (Soil, Soil) => film(self.soil_soil),
            (Wood, Mud) | (Mud, Wood) => self.wood_mud,
            (Steel, Mud) | (Mud, Steel) => self.steel_mud,
            (Stone, Mud) | (Mud, Stone) => self.stone_mud,
            (Rubber, Mud) | (Mud, Rubber) => self.rubber_mud,
            (Plastic, Mud) | (Mud, Plastic) => self.plastic_mud,
            (Soil, Mud) | (Mud, Soil) => self.soil_mud,
            (Mud, Mud) => self.mud_mud,
            (Wood, Snow) | (Snow, Wood) => frost(self.wood_snow),
            (Steel, Snow) | (Snow, Steel) => frost(self.steel_snow),
            (Stone, Snow) | (Snow, Stone) => frost(self.stone_snow),
            (Rubber, Snow) | (Snow, Rubber) => frost(self.rubber_snow),
            (Plastic, Snow) | (Snow, Plastic) => frost(self.plastic_snow),
            (Soil, Snow) | (Snow, Soil) => frost(self.soil_snow),
            (Mud, Snow) | (Snow, Mud) => frost(self.mud_snow),
            (Snow, Snow) => frost(self.snow_snow),
            (Wood, Ice) | (Ice, Wood) => frost(self.wood_ice),
            (Steel, Ice) | (Ice, Steel) => frost(self.steel_ice),
            (Stone, Ice) | (Ice, Stone) => frost(self.stone_ice),
            (Rubber, Ice) | (Ice, Rubber) => frost(self.rubber_ice),
            (Plastic, Ice) | (Ice, Plastic) => frost(self.plastic_ice),
            (Soil, Ice) | (Ice, Soil) => frost(self.soil_ice),
            (Mud, Ice) | (Ice, Mud) => frost(self.mud_ice),
            (Snow, Ice) | (Ice, Snow) => frost(self.snow_ice),
            (Ice, Ice) => frost(self.ice_ice),
        }
    }

    /// Snow has its own temperature. Only a wet bed can freeze over.
    pub fn at(&self, land: &Land, at: Location, air: impl FnOnce() -> f64) -> (Surface, f64, f64) {
        let sample = land.sample(at);
        if sample.snow > self.cover {
            let face = if sample.snow_density > self.ice {
                Surface::Ice
            } else {
                Surface::Snow
            };
            return (face, 0., land.snow_at(at).temperature);
        }
        let wet = self.film(&sample);
        let temp = air();
        if temp < 0. && wet >= 1. {
            return (Surface::Ice, 0., temp);
        }
        let face = if sample.asphalt >= 0.5 || sample.overburden <= 0. {
            Surface::Stone
        } else if wet >= 1. && sample.material[3] >= 0.5 {
            Surface::Mud
        } else {
            Surface::Soil
        };
        (face, wet, temp)
    }

    /// Wet pores leave a film only near saturation.
    fn film(&self, s: &TerrainSample) -> f64 {
        if s.water > 0. {
            1.
        } else {
            ((s.moisture - 0.5) / (self.soaked - 0.5)).clamp(0., 1.)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_systems::params::{Board, Order, Tuned, Value};

    #[test]
    fn the_menu_changes_one_end_of_one_pair() {
        use Surface::*;
        let mut law = Tuned::<Friction>::default();
        let mut board = Board::default();
        board.read(&mut law);
        assert_eq!(board.astray().count(), 0);
        let set = Order::Set("wood on steel/wet".into(), Value::Number(0.14));
        assert!(set.obey(&mut law).is_empty());
        assert_eq!(law.pair(Steel, Wood, 1., 10.), 0.14);
        assert_eq!(law.pair(Wood, Steel, 0., 10.), 0.40);
        assert_eq!(law.pair(Wood, Wood, 1., 10.), 0.22);
    }
}
