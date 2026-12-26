//! What of the planet a player can turn.
use oxel_ground::{
    Column,
    systems::{params, params::unit},
};

params! {
    /// How high the land stands, and what covers it: woods, grass, soil, rock and snow. Land
    /// that is there already keeps what it has until the map starts over. The picture from
    /// afar follows at once.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Covering {
        /// How far the sea stands over where it is. Coasts drown above zero, and below it the
        /// shelves fall dry, as in an ice age at -120 m. (flood, ocean, water level)
        pub sea: f64 = 0., "sea level" [-500.0..=500., "m", 1.];
        /// Heights of the land over what they are. (mountains, hills, flat)
        pub relief: f64 = 1., "relief" [0.0..=3., "×", 0.05];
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

impl Covering {
    /// How high land lies over the sea as it stands now, that is at `z` without any of this.
    /// The bed of the sea is no steeper, however steep the land is.
    pub fn lies(&self, z: f32) -> f32 {
        z.max(0.) * self.relief as f32 + z.min(0.) - self.sea as f32
    }
    /// How much steeper it is there.
    pub(crate) fn steeper(&self, z: f32) -> f32 {
        if z < 0. { 1. } else { self.relief as f32 }
    }
    /// Whether the bed of the sea has become land there.
    pub(crate) fn has_dried(&self, z: f32) -> bool {
        z < 0. && self.lies(z) > 0.
    }
    /// The same for a column of ground and its water.
    pub(crate) fn shift(&self, c: &mut Column) {
        if self.relief == 1. && self.sea == 0. {
            return;
        }
        let lies = |z: f64| z.max(0.) * self.relief + z.min(0.) - self.sea;
        let was = c.height;
        c.height = lies(was);
        c.water_level = match c.water_level {
            // The sea is where heights begin, and rivers end in it.
            Some(l) if l != 0. => Some(if l > 0. { lies(l).max(0.) } else { lies(l) }),
            None if was >= 0. && c.height < 0. => Some(0.),
            sea => sea,
        };
        if c.water_level.is_some_and(|l| l > c.height) {
            (c.turf, c.crowns, c.snow_depth) = ([0.; 4], 0., 0.);
        }
        if self.sea != 0. {
            // No wave has come to the new shore yet.
            c.strand = 0.;
        }
    }
}
