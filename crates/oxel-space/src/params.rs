//! The numbers that decide how a ship feels to fly, in one place, so that a
//! tuner or a test can change them without a rebuild. The defaults are what
//! every rig and test was run with. SI units and radians.
use crate::pilot::{CREEP, FASTEST};

/// How [`crate::Pilot`] holds and moves a ship.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PilotParams {
    /// Fastest turn that the stick gives, and the slowest that counts as one, rad/s.
    pub fastest: f64,
    pub dead: f64,
    /// m/s sideways that the stick asks for at most in a hover, to begin with.
    pub creep: f64,
    /// Share of a wrong spin that it corrects in a second.
    pub correct: f64,
    /// rad that a hover leans at most, close to the ground and clear of it, and
    /// between which heights in m the one becomes the other.
    pub lean: [f64; 2],
    pub clear: [f64; 2],
    /// Share of a wrong speed over the ground that a hover corrects in a second.
    pub hurry: f64,
    /// It counts what its lean already does as if that went on for a while: this
    /// share of the time in which the ship leans over. Without it a ship with full
    /// tanks, which takes 3 s for that, rocks for ever.
    pub foresee: f64,
    /// Close to the ground it corrects only this share, or more if its jets turn it
    /// fast: so much more for each rad/s². With full tanks more than a quarter makes it
    /// rock down there, and a light ship may be quick.
    pub calm: f64,
    pub agile: f64,
    /// Between these heights in m that begins to count.
    pub near: [f64; 2],
    /// Slower than this off its wish, m/s, a hover learns what pushes it aside
    /// all the time, close to the ground and clear of it, and the share of that it
    /// learns in a second.
    pub trim: [f64; 2],
    pub learn: f64,
    /// Slower than this off the ground, m/s, a ship still stands on its feet,
    /// and nobody steers it.
    pub lifted: f64,
    /// Shortest push of a jet, s.
    pub pulse: f64,
}
impl Default for PilotParams {
    fn default() -> Self {
        Self {
            fastest: FASTEST,
            dead: 0.3_f64.to_radians(),
            creep: CREEP,
            correct: 2.5,
            lean: [15_f64.to_radians(), 20_f64.to_radians()],
            clear: [10., 30.],
            hurry: 0.65,
            foresee: 0.5,
            calm: 0.25,
            agile: 1.5,
            near: [150., 300.],
            trim: [0.2 * CREEP, 0.5 * CREEP],
            learn: 0.1,
            lifted: 0.2,
            pulse: 0.035,
        }
    }
}

/// How [`crate::Auto`] launches and lands.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct AutoParams {
    /// Pushed as hard as this when the booster gets light, m/s².
    pub hard: f64,
    /// The climb leans over to 59 degrees from the vertical in 37 km, found by
    /// trying what leaves the most fuel.
    pub lean: [f64; 3],
    /// m/s over the ground at which air does the rest, and what the engines keep
    /// for the landing.
    pub slow: f64,
    pub keeps: f64,
    /// It is down here by then, m. A fall from higher up would crush it in the air.
    pub deep: f64,
    /// From this high it chooses where to stand, m, among all that is as near as it
    /// is high, and no farther away than this. It looks again every second, for so
    /// many seconds, and changes its mind for a place that is flatter by so many
    /// degrees.
    pub sees: f64,
    pub reach: f64,
    pub looks: f64,
    pub better: f64,
    /// m/s over the ground at which it turns upright and stands on its flames.
    pub upright: f64,
    /// How much of the way to its place it goes in a second. A full ship takes some
    /// 3 s to lean over, and with 0.4 it went round and round the place.
    pub nearer: f64,
    /// The last of the way down is straight, m.
    pub straight: f64,
    /// Above this the cover on the roof is of no use, m.
    pub thin: f64,
    /// Lower than this there is no room to fall and brake, m.
    pub low: f64,
    /// Further off than this from where it should push, rad, large engines would
    /// do more harm than good.
    pub askew: f64,
}
impl Default for AutoParams {
    fn default() -> Self {
        Self {
            hard: 4. * 9.80665,
            lean: [37e3, 59., 0.66],
            slow: 2000.,
            keeps: 900.,
            deep: 60e3,
            sees: 150.,
            reach: 60.,
            looks: 40.,
            better: 1.,
            upright: 25.,
            nearer: 0.15,
            straight: 2.,
            thin: 95e3,
            low: 250.,
            askew: 45_f64.to_radians(),
        }
    }
}

/// How a [`crate::Ship`] is simulated and what its small machines do.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ShipParams {
    /// Longest step of a contact, s. A step near the ground is split into these.
    pub fine: f64,
    /// Seconds until a link feels a load. A frame of some metres rings 10 to 30
    /// times a second, and a blow much shorter than that does not reach its joints.
    pub bends: f64,
    /// kg/s that pumps move from the main tanks to the small ones.
    pub refill: f64,
    /// Slower than this for a second, m/s and rad/s, a ship on the ground falls
    /// asleep.
    pub still: [f64; 2],
    /// The same in water, where it goes on drifting for long, and how much a level
    /// has to change to wake it, m.
    pub drifts: [f64; 2],
    pub ripple: f64,
    /// m/s with which the springs of a stage push it off. A guess.
    pub apart: f64,
    /// Seconds in which legs and the ramp move all the way.
    pub legs: f64,
    pub ramp: f64,
}
impl Default for ShipParams {
    fn default() -> Self {
        Self {
            fine: 1. / 240.,
            bends: 0.01,
            refill: 40.,
            still: [0.004, 0.0015],
            drifts: [0.03, 0.01],
            ripple: 0.02,
            apart: 2.5,
            legs: 3.,
            ramp: 8.,
        }
    }
}

/// All of them.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct SpaceParams {
    pub pilot: PilotParams,
    pub auto: AutoParams,
    pub ship: ShipParams,
}
