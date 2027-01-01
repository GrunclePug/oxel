//! How a hand brings a tool: from where it lies to outside the nut, over it and
//! onto it, and back. It only says where the hand wants the tool. Whether the
//! tool gets there is up to what it touches.
use glam::{DQuat as Q, DVec3 as V};
use std::f64::consts::{PI, TAU};

/// How fast a hand turns a tool, rad/s, and how soon it carries it at its speed,
/// m/s^2.
const TURNS: f64 = 7.;
const GAINS: f64 = 9.;

/// A place about the middle of a bench and the way of a handle, seen from the
/// base. Tools go round the pipe in the middle and never through it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Spot {
    /// From the axis, m, and the angle about it from +Z to +X.
    pub far: f64,
    pub round: f64,
    pub high: f64,
    /// Where the handle points, the same way.
    pub way: f64,
}
/// The shorter way round.
pub(crate) fn wrap(angle: f64) -> f64 {
    (angle + PI).rem_euclid(TAU) - PI
}
impl Spot {
    pub fn new(at: V, way: f64) -> Self {
        Self {
            far: at.x.hypot(at.z),
            round: at.x.atan2(at.z),
            high: at.y,
            way,
        }
    }
    pub fn at(&self) -> V {
        Q::from_rotation_y(self.round) * V::new(0., self.high, self.far)
    }
    /// Straight on along the handle, and up.
    pub fn off(&self, along: f64, up: f64) -> Self {
        let on = Q::from_rotation_y(self.way) * V::new(0., up, along);
        Self::new(self.at() + on, self.way)
    }
}

/// The places on the way of a tool, one after the other.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Stage {
    /// Where it lies, and lifted from there.
    Rack,
    Up,
    /// Outside the nut, and right before or above it.
    Out,
    Over,
    On,
}
impl Stage {
    pub fn next(self) -> Self {
        match self {
            Self::Rack => Self::Up,
            Self::Up => Self::Out,
            Self::Out => Self::Over,
            Self::Over | Self::On => Self::On,
        }
    }
    pub fn before(self) -> Self {
        match self {
            Self::Rack | Self::Up => Self::Rack,
            Self::Out => Self::Up,
            Self::Over => Self::Out,
            Self::On => Self::Over,
        }
    }
}

/// One tool on its way.
#[derive(Clone, Copy, Debug)]
pub struct Reach {
    /// Where the hand wants it now.
    pub spot: Spot,
    pub stage: Stage,
    /// The nut it is for.
    pub nut: usize,
    speed: f64,
    /// Since when it should be where it goes, s.
    pub late: f64,
    /// The way of the handle when the hand stopped, until the tool is off the
    /// nut.
    pub grip: Option<f64>,
}
impl Reach {
    pub fn new(rack: Spot) -> Self {
        Self {
            spot: rack,
            stage: Stage::Rack,
            nut: 0,
            speed: 0.,
            late: 0.,
            grip: None,
        }
    }
    /// How fast the hand goes, m/s.
    pub fn speed(&self) -> f64 {
        self.speed
    }
    pub fn to(&mut self, stage: Stage) {
        (self.stage, self.late) = (stage, 0.);
    }
    /// Goes on towards a place, at this speed at most, m/s. Returns whether it is
    /// there.
    pub fn go(&mut self, goal: &Spot, pace: f64, dt: f64) -> bool {
        let s = &mut self.spot;
        let (round, way) = (wrap(goal.round - s.round), wrap(goal.way - s.way));
        let (far, high) = (goal.far - s.far, goal.high - s.high);
        let along = 0.5 * (s.far + goal.far) * round;
        let left = far.hypot(high).hypot(along).max(way.abs() * pace / TURNS);
        let was = self.speed;
        self.speed = (was + GAINS * dt).min(pace).min((2. * GAINS * left).sqrt());
        let gone = 0.5 * (was + self.speed) * dt;
        let share = if left > 0. { gone / left } else { 1. };
        if share >= 1. {
            (*s, self.speed) = (*goal, 0.);
            self.late += dt;
            return true;
        }
        s.far += share * far;
        s.high += share * high;
        s.round = wrap(s.round + share * round);
        s.way = wrap(s.way + share * way);
        self.late = 0.;
        false
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A tool that goes to the far side goes round the pipe, and it takes the
    /// same time whatever the ticks.
    #[test]
    fn a_tool_goes_round_the_middle() {
        let goal = Spot::new(V::new(0.02, 0.1, -0.2), PI);
        let times = [1. / 240., 1. / 60., 1. / 15.].map(|dt| {
            let mut reach = Reach::new(Spot::new(V::new(0., 0., 0.2), 0.));
            let mut time = 0.;
            while !reach.go(&goal, 1.3, dt) {
                assert!(reach.spot.at().with_y(0.).length() > 0.19);
                time += dt;
                assert!(time < 2.);
            }
            time
        });
        let far = times.map(|t| (t - times[0]).abs());
        assert!(far.iter().all(|t| *t < 0.1), "{times:?}");
    }
}
