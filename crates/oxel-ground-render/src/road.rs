//! What of a road in the picture can be turned. `asphalt.wgsl` reads it.
use oxel_ground::systems::{
    params,
    params::unit::{MILLIMETRE, PERCENT},
};

params! {
    /// Asphalt, and what lies on it.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Road {
        /// New asphalt is black and whole. Old asphalt is grey, and frost has cracked it.
        pub age: f64 = 1., "age" [0.0..=1., PERCENT];
        /// How much of it is cracked.
        pub cracks: f64 = 1., "cracks" [0.0..=4., "×", 0.05];
        /// Where it is worst.
        pub crack_width: f64 = 0.006, "crack width" [0.001..=0.04, MILLIMETRE];
        /// How many of the wide cracks somebody has filled with tar.
        pub sealed: f64 = 1., "sealed cracks" [0.0..=1., PERCENT];
        /// How far the stones stand out of the bitumen.
        pub stones: f64 = 0.003, "stone height" [0.0..=0.01, MILLIMETRE];
        /// Sand and dust in its low places.
        pub dust: f64 = 0.16, "dust" [0.0..=1., PERCENT];
        /// How dark the spots are that cars have left.
        pub oil: f64 = 0.62, "oil spots" [0.0..=1., PERCENT];
        /// How ragged it ends in the verge.
        pub ragged: f64 = 0.16, "broken edge" [0.0..=0.6, PERCENT];
        /// Lines, arrows and signs on it.
        pub paint: Paint = Paint::default(), "paint";
    }
}
params! {
    /// Paint on a road.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Paint {
        /// 0 is a line of yesterday. Twice as much leaves half as much paint for what is gone.
        pub wear: f64 = 1., "wear" [0.0..=10., "×", 0.05];
        /// How much light it throws back while it is clean.
        pub bright: f64 = 0.92, "brightness" [0.1..=1., PERCENT];
        /// Rubber and dust on it.
        pub dirt: f64 = 1., "dirt" [0.0..=3., "×", 0.05];
        /// 0.1 shines like a varnish, 1 is chalk.
        pub rough: f64 = 0.62, "roughness" [0.1..=1.];
    }
}
