//! What a player can turn at a bench while it stands there.
use crate::bolts::scene::Exhibit;
use crate::bolts::tool::{ARM, SPIN};
use oxel_systems::params;
use oxel_systems::params::unit;
use std::f64::consts::PI;

params! {
    /// Everything at a bench that has a name in the menu.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Tuning {
        /// Of the threads and of the faces below the nuts. Oil has about 0.1 and dry
        /// steel up to 0.6. With less of it the same tool pulls a bolt tighter.
        pub rub: f64 = 0.15, "friction" [0.02..=0.8, "", 0.01];
        /// Who stands there and turns the nuts.
        pub hand: Hand = Hand::default(), "hand";
        /// The cordless impact driver.
        pub driver: Machine = Machine::default(), "impact driver";
    }
}
params! {
    /// A person with a tool, or with bare fingers.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Hand {
        /// The most that one arm pulls at the end of a spanner. Shift takes both arms.
        pub arm: f64 = ARM, "arm strength" [20.0..=2e3, "N", 5.];
        /// How long an arm takes until it pulls as hard as it can.
        pub swells: f64 = 0.7, "time to full pull" [0.05..=3., "s", 0.05];
        /// How fast an arm moves the end of a spanner when nothing holds it.
        pub swing: f64 = 0.7, "arm speed" [0.1..=3., "m/s", 0.05];
        /// The hand takes a new grip after this much of a turn.
        pub stroke: f64 = PI / 3., "stroke of a spanner" [PI / 12.0..=PI, unit::DEGREE, unit::DEGREE.one];
        /// How fast a tool is carried between its place and the nut.
        pub carries: f64 = 1.3, "tool speed" [0.2..=4., "m/s", 0.05];
        /// How hard bare fingers turn a nut, where 100 % is what most people can.
        pub grip: f64 = 1., "finger strength" [0.1..=10., unit::PERCENT, 0.05];
        /// How fast bare fingers spin a nut.
        pub spin: f64 = SPIN, "finger speed" [unit::RPM.one * 6.0..=unit::RPM.one * 300., unit::RPM, unit::RPM.one];
        /// How fast hands lift the lower flange back up for a new nut.
        pub raise: f64 = 0.8, "lifting speed" [0.1..=2., "m/s", 0.05];
        /// How fast a hand takes a loose nut off to the side. Slowly, it falls onto the
        /// flange.
        pub aside: f64 = 0.5, "nut thrown aside" [0.0..=3., "m/s", 0.05];
        /// Axial pull of fingers drawing a loosened nut off its thread.
        pub draw: f64 = 3., "nut draw pull" [0.5..=20., "N", 0.5];
    }
}
params! {
    /// A cordless one of the 300 N m class.
    #[derive(Clone, Debug, PartialEq)]
    pub struct Machine {
        /// How often its hammer hits. More blows also hit harder.
        pub blows: f64 = 30., "blows" [5.0..=80., "1/s", 1.];
        /// Hammer rotational inertia.
        pub hammer: f64 = 100e-6, "hammer inertia" [20e-6..=500e-6, "kg m²", 5e-6];
        /// Anvil and socket rotational inertia.
        pub anvil: f64 = 18.5e-6, "anvil inertia" [5e-6..=100e-6, "kg m²", 1e-6];
        /// Torsional stiffness of dogs, square drive and socket.
        pub stiff: f64 = 7.2e3, "anvil stiffness" [1e3..=30e3, "N m/rad", 200.];
        /// Torque at which the ball cam lets the hammer jump.
        pub jumps: f64 = 3., "cam jump torque" [0.5..=15., "N m", 0.5];
        /// Maximum catch-up lag before a busy bench slows down.
        pub max_lag: f64 = 0.75, "solver lag cap" [0.1..=2.0, "s", 0.05];
        /// Catch-up pace while loosening a nut still on its thread.
        pub fall_pace: f64 = 1.05, "free catch-up pace" [1.0..=2.0, "", 0.05];
    }
}
impl Exhibit {
    /// As this bench is made.
    pub fn tuning(self) -> Tuning {
        Tuning {
            rub: self.joint().rub[0],
            driver: Machine {
                blows: self.driver().rate,
                ..Machine::default()
            },
            ..Tuning::default()
        }
    }
}
