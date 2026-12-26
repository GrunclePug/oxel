//! What of the planet a player can turn.
use oxel_ground::systems::{params, params::unit};

params! {
    /// What covers the land: woods, grass, soil, rock and snow. Land that is there already
    /// keeps what it has until the map starts over. The picture from afar follows at once.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Covering {
        /// How far up trees grow over what the summers allow. Below zero they end lower.
        pub trees: f64 = 0., "tree line" [-3000.0..=3000., "m", 50.];
        /// How far up snow begins to last through the summer over what warmth and rain say.
        /// Below zero more mountains are white. (snow line, winter, ice)
        pub snow: f64 = 0., "snow line" [-4000.0..=4000., "m", 50.];
        /// Rain that plants and soil get over what falls. At 0 all land is a desert, at 3
        /// deserts turn green. (how green, dry, vegetation)
        pub green: f64 = 1., "rain for plants" [0.0..=5., "×", 0.05];
        /// Woods over what the climate gives. (forest, trees)
        pub woods: f64 = 1., "woods" [0.0..=2., "×", 0.05];
        /// Grass, moss and litter over what the climate gives.
        pub grass: f64 = 1., "grass" [0.0..=2., "×", 0.05];
        /// Ground steeper than this begins to lose its plants. (cliff, rock)
        pub cliffs: f64 = 40_f64.to_radians(), "bare from" [0.2..=1.4, unit::DEGREE, 0.01];
        /// Pale sand in the soil of dry land over what is there.
        pub sand: f64 = 1., "desert sand" [0.0..=3., "×", 0.05];
    }
}
