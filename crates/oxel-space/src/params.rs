//! The numbers that decide how a ship feels to fly, in one place, so that a
//! player or a test can turn them while the game runs. The defaults are what
//! every rig and test was run with. SI units and radians.
use crate::pilot::{CREEP, FASTEST};
use oxel_systems::{
    STANDARD_GRAVITY, params,
    params::{Unit, unit},
};

const TONNE: Unit = Unit {
    sign: "t",
    one: unit::KILONEWTON.one,
};

params! {
    /// How [`crate::Pilot`] holds and moves a ship.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct PilotParams {
        /// Fastest turn that the stick gives, rad/s.
        pub fastest: f64 = FASTEST, "turn rate" [0.05..=1.5, unit::DEGREE_PER_SECOND, unit::DEGREE.one];
        /// Slowest stick turn that counts as one, rad/s.
        pub dead: f64 = 0.3_f64.to_radians(), "stick deadzone" [0.0..=0.05, unit::DEGREE_PER_SECOND, 0.001];
        /// Sideways speed that the stick asks for at most in a low hover.
        pub creep: f64 = CREEP, "hover creep" [0.2..=20., "m/s", 0.1];
        /// Share of a wrong spin that the pilot corrects in a second.
        pub correct: f64 = 2.5, "spin gain" [0.5..=8., "1/s", 0.1];
        /// The same in a hover, where a slower one swings back after it has stopped.
        pub steady: f64 = 3.5, "hover spin gain" [0.5..=8., "1/s", 0.1];
        /// Maximum lean in a hover close to the ground.
        pub lean_low: f64 = 15_f64.to_radians(), "low hover lean" [0.05..=0.6, unit::DEGREE, unit::DEGREE.one];
        /// Maximum lean in a hover clear of the ground.
        pub lean_high: f64 = 20_f64.to_radians(), "high hover lean" [0.05..=0.6, unit::DEGREE, unit::DEGREE.one];
        /// Height up to which a hover leans no further than its low lean.
        pub clear_low: f64 = 10., "low lean height" [2.0..=200., "m", 1.];
        /// Height from which a hover may use its whole high lean.
        pub clear_high: f64 = 30., "high lean height" [2.0..=200., "m", 1.];
        /// Share of a wrong ground speed that a hover corrects in a second.
        pub hurry: f64 = 0.65, "hover gain" [0.1..=2.0, "1/s", 0.05];
        /// Share of the leaning time foreseen when braking sideways drift.
        pub foresee: f64 = 0.5, "hover lead" [0.0..=2.0, "", 0.05];
        /// Low-altitude hover correction floor for heavy ships.
        pub calm: f64 = 0.25, "low hover floor" [0.05..=2.0, "1/s", 0.05];
        /// Extra low-altitude hover gain per rad/s² of jet turn authority.
        pub agile: f64 = 1.5, "low hover agility" [0.0..=5.0, "", 0.1];
        /// Height up to which heavy ships hover with their low gain.
        pub near_low: f64 = 150., "low gain height" [20.0..=1000.0, "m", 10.];
        /// Height from which every ship hovers with its full gain.
        pub near_high: f64 = 300., "full gain height" [20.0..=1000.0, "m", 10.];
        /// Speed error below which a low hover learns steady sideways trim.
        pub trim_low: f64 = 0.2 * CREEP, "low trim window" [0.05..=5.0, "m/s", 0.05];
        /// Speed error below which a high hover learns steady sideways trim.
        pub trim_high: f64 = 0.5 * CREEP, "high trim window" [0.05..=5.0, "m/s", 0.05];
        /// Share of steady sideways drift learnt per second. Under weaker gravity than that
        /// of the Earth it learns as much more slowly.
        pub learn: f64 = 0.1, "trim rate" [0.0..=1.0, "1/s", 0.02];
        /// Vertical speed below which a ship still rests on its feet at liftoff.
        pub lifted: f64 = 0.2, "liftoff speed" [0.02..=2.0, "m/s", 0.02];
        /// Shortest firing pulse of an attitude thruster.
        pub pulse: f64 = 0.035, "jet pulse" [0.01..=0.2, "s", 0.005];
    }
}

params! {
    /// How [`crate::Auto`] launches and lands.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct AutoParams {
        /// Maximum acceleration held as the booster gets light. Crews and frames are built
        /// for so many g of the Earth, wherever they fly.
        pub hard: f64 = 4. * STANDARD_GRAVITY, "max ascent load" [15.0..=80.0, "m/s²", 1.];
        /// Altitude over which the launch gravity turn reaches its peak lean.
        pub turn_height: f64 = 37e3, "turn altitude" [10e3..=80e3, unit::KILOMETRE, 1e3];
        /// Peak angle from vertical reached during the booster gravity turn.
        pub turn_angle: f64 = 59_f64.to_radians(), "turn angle" [0.3..=1.4, unit::DEGREE, unit::DEGREE.one];
        /// Exponent shaping how quickly the gravity turn pitches over.
        pub turn_bend: f64 = 0.66, "turn curve" [0.3..=1.5, "", 0.02];
        /// Ground speed at which atmospheric drag takes over from deorbit engines.
        pub slow: f64 = 2000., "entry speed" [500.0..=5000.0, "m/s", 50.];
        /// Propellant speed reserve kept back for the final landing.
        pub keeps: f64 = 900., "landing reserve" [200.0..=2500.0, "m/s", 50.];
        /// Target altitude reached by the end of the deorbit braking burn.
        pub deep: f64 = 60e3, "entry altitude" [20e3..=120e3, unit::KILOMETRE, 1e3];
        /// Height below which the landing autopilot scans for flat ground.
        pub sees: f64 = 150., "spot height" [30.0..=500.0, "m", 10.];
        /// Furthest distance searched for a flatter landing spot.
        pub reach: f64 = 60., "spot radius" [10.0..=200.0, "m", 5.];
        /// Furthest distance searched when only water or cliffs lie within the spot radius.
        pub shore: f64 = 240., "shore radius" [10.0..=1000.0, "m", 10.];
        /// Longest time spent reconsidering landing spots during descent.
        pub looks: f64 = 40., "spot search time" [5.0..=120.0, "s", 5.];
        /// Minimum slope improvement needed to switch landing spots.
        pub better: f64 = 1_f64.to_radians(), "spot improvement" [0.002..=0.17, unit::DEGREE, 0.1 * unit::DEGREE.one];
        /// Ground speed below which the ship turns upright for vertical touchdown.
        pub upright: f64 = 25., "upright speed" [5.0..=80.0, "m/s", 1.];
        /// Share of the distance to the chosen landing spot closed per second.
        pub nearer: f64 = 0.15, "spot approach" [0.05..=0.6, "1/s", 0.02];
        /// Height below which sideways correction stops for straight touchdown.
        pub straight: f64 = 2., "final vertical" [0.5..=10.0, "m", 0.5];
        /// Time since the first touch after which a landing counts as over.
        pub stands: f64 = 3., "touchdown time" [0.5..=20.0, "s", 0.5];
        /// Altitude above which the nose fairing is dropped during ascent.
        pub thin: f64 = 95e3, "fairing drop" [40e3..=160e3, unit::KILOMETRE, 5e3];
        /// Height below which autopilot stays upright instead of free-falling.
        pub low: f64 = 250., "low abort height" [50.0..=1000.0, "m", 10.];
        /// Maximum attitude error before large engines are allowed to fire.
        pub askew: f64 = 45_f64.to_radians(), "burn alignment" [0.1..=1.4, unit::DEGREE, unit::DEGREE.one];
    }
}

params! {
    /// How a [`crate::Ship`] is simulated and what its mechanisms do.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct ShipParams {
        /// Longest contact substep near the ground.
        pub fine: f64 = 1. / 240., "contact step" [1e-3..=0.02, "s", 1e-3];
        /// Time constant over which structural links filter impact loads.
        pub bends: f64 = 0.01, "joint damping" [0.002..=0.1, "s", 0.002];
        /// Transfer rate from main tanks to landing tanks.
        pub refill: f64 = 40., "pump rate" [5.0..=200.0, "kg/s", 5.];
        /// Linear speed below which a ship on ground falls asleep.
        pub still_speed: f64 = 0.004, "ground sleep speed" [1e-4..=0.1, "m/s", 1e-3];
        /// Spin rate below which a ship on ground falls asleep.
        pub still_spin: f64 = 0.0015, "ground sleep spin" [1e-4..=0.05, unit::DEGREE_PER_SECOND, 1e-4];
        /// Linear speed below which a floating ship falls asleep.
        pub drift_speed: f64 = 0.03, "water sleep speed" [1e-3..=0.5, "m/s", 5e-3];
        /// Spin rate below which a floating ship falls asleep.
        pub drift_spin: f64 = 0.01, "water sleep spin" [1e-3..=0.2, unit::DEGREE_PER_SECOND, 1e-3];
        /// Water level change needed to wake a floating ship.
        pub ripple: f64 = 0.02, "wake ripple" [0.002..=0.2, "m", 0.005];
        /// Relative speed imparted by stage separation springs.
        pub apart: f64 = 2.5, "stage spring" [0.5..=10.0, "m/s", 0.25];
        /// Time for landing legs to extend or retract fully.
        pub legs: f64 = 3., "leg travel time" [0.5..=15.0, "s", 0.5];
        /// Time for the cargo ramp to open or close fully.
        pub ramp: f64 = 8., "ramp travel time" [1.0..=30.0, "s", 0.5];
    }
}

params! {
    /// Physical hardware of a ship: engines, tanks, dry mass, legs, wheels and drag.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct PartsParams {
        /// Vacuum thrust of each main engine (4 engines on the lander).
        pub main_thrust: f64 = 250e3, "main thrust" [50e3..=1000e3, unit::KILONEWTON, 10e3];
        /// Vacuum thrust of each landing engine (8 side hover engines).
        pub landing_thrust: f64 = 12e3, "landing thrust" [2e3..=60e3, unit::KILONEWTON, 1e3];
        /// Thrust of each attitude reaction control thruster (RCS jet).
        pub jet_thrust: f64 = 4e3, "thruster force" [0.5e3..=20e3, unit::KILONEWTON, 0.5e3];
        /// Vacuum thrust of each first-stage rocket booster engine (7 engines).
        pub booster_thrust: f64 = 885e3, "booster thrust" [200e3..=3000e3, unit::KILONEWTON, 25e3];
        /// Scale factor on the structural dry mass and weight of the ship and booster.
        pub dry_mass: f64 = 1., "dry mass" [0.25..=3., "×", 0.05];
        /// Total main tank fuel and oxygen capacity of the lander.
        pub main_fuel: f64 = 106.2e3, "main fuel" [10e3..=300e3, TONNE, 2e3];
        /// Total landing and thruster tank fuel and oxygen capacity.
        pub landing_fuel: f64 = 5.8e3, "landing fuel" [1e3..=25e3, TONNE, 0.5e3];
        /// Total first-stage rocket booster fuel and oxygen capacity.
        pub booster_fuel: f64 = 320e3, "booster fuel" [50e3..=800e3, TONNE, 10e3];
        /// Yield load of each landing leg strut and its frame joint.
        pub leg_strength: f64 = 110e3, "leg strength" [30e3..=600e3, unit::KILONEWTON, 10e3];
        /// Shock-absorber travel distance of each landing leg.
        pub leg_stroke: f64 = 0.6, "leg stroke" [0.2..=1.5, "m", 0.05];
        /// Yield load of each first-stage booster landing foot.
        pub booster_leg_strength: f64 = 6e6, "booster leg strength" [1e6..=20e6, unit::KILONEWTON, 500e3];
        /// Scale factor on air resistance and aerodynamic drag forces.
        pub drag: f64 = 1., "aerodynamic drag" [0.1..=3., "×", 0.05];
        /// Maximum turning torque of the internal reaction wheels.
        pub wheel_torque: f64 = 258., "reaction wheel torque" [50.0..=2000.0, "N·m", 25.];
    }
}

params! {
    /// Everything on a ship that can be tuned while it flies.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct SpaceParams {
        /// Engines, tanks, dry mass, legs, wheels and aerodynamic drag.
        pub parts: PartsParams = PartsParams::default(), "parts";
        /// Attitude and hover control.
        pub pilot: PilotParams = PilotParams::default(), "pilot";
        /// Launch and landing autopilot.
        pub auto: AutoParams = AutoParams::default(), "autopilot";
        /// Structure, contact and mechanisms.
        pub ship: ShipParams = ShipParams::default(), "ship";
    }
}
