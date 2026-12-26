//! The measures of the place where a pickup rolls over: a ramp for the left wheels, and
//! beside it a sunken basin where it lands.
use oxel_ground::systems::params;

params! {
    /// The place around the rollover ramp.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Ramp {
        /// How high the left wheels are lifted.
        pub height: f64 = 2.05, "ramp height" [0.0..=3., "m"];
        /// How far the ground on the right lies below the lane.
        pub sunk: f64 = 1.85, "basin depth" [0.5..=1.85, "m"];
        /// From the middle of the lane to the rim of the basin.
        pub wide: f64 = 10., "basin half width" [8.0..=14., "m"];
        /// From the middle of the basin to its ends.
        pub long: f64 = 46., "basin half length" [30.0..=52., "m"];
        /// How far the rim strays from its line over some 20 m.
        pub strays: f64 = 0.9, "rim strays" [0.0..=2., "m"];
        /// It keeps to that line up to so far from the lane.
        pub straight: f64 = 4., "rim straight within" [0.0..=6., "m"];
        /// It strays wholly from here on.
        pub astray: f64 = 9., "rim strays from" [6.5..=12., "m"];
        /// Height of the bank between the basin and the creek, which stands at 0.455 m.
        pub rim: f64 = 0.82, "rim" [0.6..=1.4, "m"];
        /// From the middle to the edge of the asphalt.
        pub mat: f64 = 4.6, "asphalt half width" [3.0..=6., "m"];
        /// The same on the side where the pickup comes down.
        pub landing: f64 = 7.2, "asphalt at the landing" [4.0..=8.5, "m"];
        /// From the middle of the basin to the ends of the asphalt.
        pub lane: f64 = 39., "asphalt half length" [25.0..=45., "m"];
        /// How far its edge has crumbled.
        pub crumbled: f64 = 0.1, "crumbled edge" [0.0..=0.4, "m"];
        /// How uneven the dug ground is.
        pub uneven: f64 = 0.1, "uneven ground" [0.0..=0.2, "m"];
        /// It is uneven from here on, seen from the lane.
        pub dug: f64 = 5.2, "uneven from" [3.0..=7., "m"];
        /// The same in the pool.
        pub pool: f64 = 2.2, "pool uneven from" [1.0..=4., "m"];
        /// How far the border of the place strays into the land.
        pub border: f64 = 0.8, "border strays" [0.0..=3., "m"];
        /// Snow begins so far from the lane.
        pub snow: f64 = 9., "snow from" [5.0..=12., "m"];
        /// It lies whole from here on.
        pub whole: f64 = 14., "snow whole from" [13.0..=30., "m"];
        /// How far that border strays.
        pub drifts: f64 = 2.5, "snow strays" [0.0..=5., "m"];
        /// Share of stones in the verge.
        pub stones: f64 = 0.62, "stones in the verge" [0.3..=0.62, ""];
        /// How deep loose gravel lies beside the asphalt.
        pub gravel: f64 = 0.18, "gravel verge" [0.0..=0.5, "m"];
        /// From the edge of the asphalt to where that gravel ends.
        pub verge: f64 = 1.8, "verge width" [0.7..=4., "m"];
    }
}
