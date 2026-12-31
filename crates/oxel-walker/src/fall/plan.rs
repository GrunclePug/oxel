//! How somebody who fell gets up again.
use oxel_systems::{params, params::unit};

params! {
    /// Over onto the front, onto hands and knees, one boot through, and up.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct GetsUp {
        /// Share of the weight that they carry on the way, so that each limb only has to hold
        /// its pose.
        pub eases: f64 = 0.8, "carries of the weight" [0.0..=1., unit::PERCENT, 0.05];
        /// The most that arms and legs press with, in weights.
        pub lifts: f64 = 1.5, "presses with weights" [1.0..=4., "", 0.1];
        /// Hands, knees and boots push along the ground with this share of what they press
        /// on it.
        pub shoves: f64 = 0.6, "grips with of that" [0.1..=1.5, unit::PERCENT, 0.05];
        /// The most that arms and legs turn the hips with.
        pub turns: f64 = 260., "turns the hips with" [50.0..=800., "N m", 10.];
        /// How fast they roll over onto the front.
        pub over: f64 = 2.7, "rolls over at" [0.5..=8., "rad/s", 0.1];
        /// How fast the hips come up onto the knees.
        pub climbs: f64 = 0.65, "comes to the knees at" [0.1..=2., "m/s", 0.05];
        /// How fast from there onto both boots.
        pub stands: f64 = 0.85, "stands up at" [0.1..=2.5, "m/s", 0.05];
        /// Hips over both boots while the back is level, for a person of ordinary height.
        pub low: f64 = 0.6, "squats at" [0.4..=0.8, unit::CENTIMETRE, 0.01];
        /// Hips once the back is up. They go up with it, not before it: with straight knees
        /// people would hang there head down.
        pub high: f64 = 0.94, "stands at" [0.8..=1., unit::CENTIMETRE, 0.01];
        /// After this long they go on as they lie, or try it over the other shoulder if
        /// something holds them on their back.
        pub rolls: f64 = 1.6, "rolls for at most" [0.6..=5., "s", 0.1];
        /// Coming to the knees.
        pub kneels: f64 = 0.9, "kneels for at most" [0.3..=5., "s", 0.1];
        /// Bringing the boot through.
        pub plants: f64 = 0.7, "sets a boot for at most" [0.3..=5., "s", 0.1];
        /// How long arms and legs take to get hold of the ground.
        pub grasps: f64 = 0.25, "takes hold in" [0.05..=1., "s", 0.05];
        /// They get up in a current that pushes with less than this share of what would take them
        /// off their feet. In a stronger one they stay low, with the head over the water, and
        /// slide along with it.
        pub dares: f64 = 0.65, "stands up in a current below" [0.2..=1., unit::PERCENT, 0.05];
        /// How high the hips are then. Lower down the water rolls them over.
        pub crouches: f64 = 0.5, "crouches in a current at" [0.4..=0.7, unit::CENTIMETRE, 0.01];
        /// How fast they get on like that, to where it is weaker.
        pub creeps: f64 = 0.3, "creeps in a current at" [0.1..=1., "m/s", 0.05];
        /// The most that somebody afloat gets out of the water with their arms, in weights.
        /// Treading water lifts the head and half of the neck.
        pub paddles: f64 = 0.12, "paddles with of the weight" [0.0..=0.4, unit::PERCENT, 0.01];
        /// The most that they turn the hips with there.
        pub sculls: f64 = 70., "turns in water with" [10.0..=300., "N m", 5.];
    }
}
