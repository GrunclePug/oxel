//! An assembly in a world of `oxel-systems`. Its base is part of a body
//! that somebody else moves, and that body counts the plate and the nuts as
//! its own weight. So only what they do beyond that goes back to it: nothing
//! at all once they stand still on it.
use crate::bolts::assembly::Assembly;
use crate::bolts::cluster::steps_in;
use crate::bolts::part::{first, last, speed_at};
use glam::{DQuat as Q, DVec3 as V};
use oxel_systems::{Body, Location, Push};

pub struct Carried {
    pub all: Assembly,
    /// Where the base sits on the body, from its centre of mass and in its axes.
    pub own: (V, Q),
    /// How fast the base went in the last step.
    was: Option<V>,
    /// Time that it still has to catch up with, s.
    owes: f64,
    /// The gravity in the world that it knows.
    felt: Option<V>,
    /// How long it still counts as being put down, s.
    lands: f64,
    /// Maximum catch-up lag before a busy bench slows down, s.
    pub max_lag: f64,
    /// Catch-up pace multiplier with nuts still on the threads.
    pub fall_pace: f64,
}
/// Jolts below this do not wake what sleeps, m/s^2.
const JOLT: f64 = 1.;
/// A body starts a little above the ground and drops onto it. Whoever puts a
/// bench down does so gently, so for this long that jolt wakes nothing, s.
const LANDS: f64 = 0.5;

/// Some moments cost a hundred times as much as all others, such as the one in
/// which a tool finds its nut. After this much solver work a tick ends, and the
/// next ones catch up. Work is counted and not timed, so every run is the same.
const BUDGET: usize = 2800;

impl Carried {
    pub fn new(mut all: Assembly, own: (V, Q)) -> Self {
        // What pressed on the base before it had a body is nobody's.
        all.all.parts[all.base].got = [0.; 6];
        let m = crate::bolts::tuning::Machine::default();
        Self {
            all,
            own,
            was: None,
            owes: 0.,
            felt: None,
            lands: LANDS,
            max_lag: m.max_lag,
            fall_pace: m.fall_pace,
        }
    }
    /// It is still being put down. Whoever steps it has to go on until then, or
    /// a blow much later would count as the landing.
    pub fn is_landing(&self) -> bool {
        self.lands >= 0.
    }
    /// Place and axes of the base in the world.
    pub fn base(&self, body: &Body) -> (Location, Q) {
        let turn = Q::from_array(body.turn);
        let at = body.at.translated((turn * self.own.0).to_array());
        (at, turn * self.own.1)
    }
    /// A place on the assembly in the world.
    pub fn place(&self, body: &Body, at: V, turn: Q) -> (Location, Q) {
        let (base, axes) = self.base(body);
        (base.translated((axes * at).to_array()), axes * turn)
    }
    /// Goes on by a tick of `dt` under `gravity`. Returns the impulse on the
    /// body about its centre, or nothing when all of it slept.
    pub fn step(&mut self, body: &Body, gravity: V, dt: f64) -> Option<Push> {
        let turn = Q::from_array(body.turn);
        let (arm, axes) = (turn * self.own.0, turn * self.own.1);
        let speed = speed_at(&body.twist, arm);
        let jolt = self.was.map_or(V::ZERO, |was| (speed - was) / dt);
        self.was = Some(speed);
        self.lands -= dt;
        if jolt.length() > JOLT && !self.is_landing() {
            self.all.stir();
        }
        // What rests under one gravity may move under another.
        let felt = self.felt.replace(gravity);
        if felt.is_some_and(|felt| felt.distance(gravity) > 1e-3) {
            self.all.stir();
        }
        if self.all.is_asleep() {
            self.owes = 0.;
            self.all.all.pending.clear();
            return None;
        }
        // Seen from the base, which goes its own way.
        let down = axes.conjugate() * (gravity - jolt);
        self.all.all.gravity = down;
        let steps = steps_in(dt);
        let h = dt / steps as f64;
        self.owes = (self.owes + dt).min(self.max_lag.max(dt));
        let stop = self.all.all.cost + BUDGET;
        let (mut push, mut about) = (V::ZERO, V::ZERO);
        // The last nut can leave a backlog from the driver's impacts.
        // Advancing extra time while the flange is free makes it fall
        // faster than gravity. Let the bench settle on the world's clock.
        let pace = if self.all.nuts.iter().all(|n| n.gone) {
            1.
        } else if self.all.tightens() {
            2.
        } else {
            self.fall_pace
        };
        let mut left = self.owes.min(dt * pace);
        while left > 1e-12 && self.all.all.cost < stop {
            let want = h.min(left);
            let got = self.all.step_budget(want, stop);
            left -= got;
            self.owes = (self.owes - got).max(0.);
            if got > 0. {
                let got_push = std::mem::take(&mut self.all.all.parts[self.all.base].got);
                let weight = self.all.weight();
                push += first(&got_push) - down * weight.1 * got;
                about += last(&got_push) - weight.0.cross(down) * got;
            }
            if !self.all.all.pending.is_empty() || self.all.all.cost >= stop {
                break;
            }
        }
        let (push, about) = (axes * push, axes * about);
        let about = about + arm.cross(push);
        Some(Push {
            axes: body.at.chart,
            six: crate::bolts::part::six(push, about),
        })
    }
}
