//! What can be tuned on the landing craft while it runs.
use crate::designs::{INCH, RPM};
use oxel_ground::{
    burn::piston::{Make, rpm},
    systems::{params, params::unit},
};

params! {
    /// Everything on the boat that has a name in the menu.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Tuning {
        /// Both outboards are alike.
        pub engine: Engine = Engine::default(), "engine";
        /// Both propellers are alike.
        pub propeller: Propeller = Propeller::default(), "propeller";
        /// How wheel, levers and tilt answer the hands.
        pub helm: Helm = Helm::default(), "helm";
    }
}
params! {
    /// An outboard. As it is made it is the F150 of Yamaha.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Engine {
        /// Of each engine at its propeller, at the rated speed. More power comes from
        /// a larger engine, which is heavier to turn.
        pub power: f64 = MADE, "power" [5e3..=2e6, unit::KILOWATT];
        /// Turns of the engine at which it gives that power.
        pub rated: f64 = 5500. * RPM, "rated speed" [1000. * RPM..=12e3 * RPM, unit::RPM, 100. * RPM];
        /// The engine never turns faster than this.
        pub limit: f64 = 6200. * RPM, "speed limit" [1000. * RPM..=15e3 * RPM, unit::RPM, 100. * RPM];
        /// Turns of the engine out of gear and with the lever in the middle.
        pub idle: f64 = rpm(700.), "idle speed" [400. * RPM..=2000. * RPM, unit::RPM, 10. * RPM];
        /// Turns of the engine for one of the propeller.
        pub ratio: f64 = 2., "gear ratio" [0.5..=6., "", 0.05];
    }
}
params! {
    /// A propeller of the Wageningen B-series.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Propeller {
        /// Diameter and pitch grow with the power, or a stronger engine would only
        /// reach its speed limit sooner.
        pub grows: bool = true, "grows with the power";
        /// From tip to tip, before it grows.
        pub diameter: f64 = 15.25 * INCH, "diameter" [0.15..=1.5, unit::CENTIMETRE, 0.01];
        /// The way that one turn would take it through something solid, before it grows.
        /// 17 inches keep the engines just under their limit.
        pub pitch: f64 = 17. * INCH, "pitch" [0.1..=2., unit::CENTIMETRE, 0.01];
        /// How many each propeller has.
        pub blades: usize = 3, "blades" [3.0..=7., "", 1.];
        /// Area of the blades over that of the circle they sweep.
        pub area: f64 = 0.65, "blade area" [0.3..=1.1, unit::PERCENT, 0.01];
        /// The way that the blades take over the top. Torques of two that turn apart cancel.
        pub turning: Turning = Turning::Outwards, "turning";
    }
}
params! {
    /// Seen from behind, over the top.
    #[derive(Debug)]
    pub enum Turning {
        Outwards = "outwards",
        Inwards = "inwards",
        Alike = "both clockwise",
    }
}
params! {
    /// Hydraulics and levers.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Helm {
        /// How far the engines turn to each side.
        pub stop: f64 = 0.6, "steering angle" [0.1..=1.2, unit::DEGREE, unit::DEGREE.one];
        /// How fast they turn there.
        pub steers: f64 = 0.8, "steering speed" [0.05..=5., unit::DEGREE_PER_SECOND, unit::DEGREE.one];
        /// How fast they swing up out of the water.
        pub tilts: f64 = 0.35, "tilt speed" [0.05..=3., unit::DEGREE_PER_SECOND, unit::DEGREE.one];
    }
}

/// Power of the engine that all others are scaled from.
const MADE: f64 = 110e3;

impl Engine {
    /// How many times as strong it is as the one it is scaled from.
    fn strength(&self) -> f64 {
        self.power / MADE
    }
    /// `like` is the engine that has 110 kW. `gears` is the share of the power that comes
    /// through the gear.
    pub(crate) fn make(&self, like: &Make, gears: f64) -> Make {
        let k = self.strength();
        let [grip, fades] = like.starter;
        Make {
            size: k * like.size,
            manifold: k * like.manifold,
            inertia: k * like.inertia,
            starter: [k * grip, fades],
            block: k * like.block,
            cooler: k * like.cooler,
            idle: self.idle,
            limit: self.limit,
            ..like.clone()
        }
        .rated(self.power / gears, self.rated)
    }
}
impl Tuning {
    /// Diameter and pitch as they turn in the water. What a propeller takes at one speed
    /// goes with the fifth power of its size.
    pub fn screw(&self) -> [f64; 2] {
        let Propeller {
            grows,
            diameter,
            pitch,
            ..
        } = self.propeller;
        let by = if grows {
            self.engine.strength().powf(0.2)
        } else {
            1.
        };
        [diameter * by, pitch * by]
    }
}
