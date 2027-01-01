//! A test stand: one bolt whose head stands still and whose nut presses on a
//! plate that moves as told. The cheap form gets its tables here, and the
//! published experiments run here.
use crate::bolts::cluster::{Cluster, steps_in};
use crate::bolts::joint::{Bolt, Joint};
use crate::bolts::part::{Part, first, six};
use glam::DVec3 as V;
use std::f64::consts::{PI, TAU};

/// Steps in a second.
pub const RATE: usize = 480;
pub const H: f64 = 1. / RATE as f64;
/// Time of one cycle of the plate, s. The tests are slow, so only the path
/// counts.
const CYCLE: f64 = 0.5;

pub struct Stand {
    pub all: Cluster,
    pub bolt: Bolt,
    pub plate: usize,
    /// Travel per turn, with the sign of the thread.
    pub lead: f64,
    /// Turn of the nut since the start, rad.
    pub turned: f64,
    last: f64,
}

/// What one cycle of the plate did.
#[derive(Default, Clone, Copy, Debug)]
pub struct Cycle {
    /// Side force at most, N, and slip under the nut from side to side, m.
    pub force: f64,
    pub slip: f64,
    /// Turn towards loose in half a cycle, rad.
    pub turn: f64,
    /// Largest torque of the contacts towards loose, N m.
    pub torque: f64,
    pub tension: f64,
}

impl Stand {
    /// The nut lies `above` the plate, in the middle of its play.
    pub fn new(joint: &Joint, above: f64) -> Self {
        let mut all = Cluster::default();
        let (base, plate) = (all.add(Part::fixed()), all.add(Part::fixed()));
        let bolt = all.bolt(joint, base, plate, V::ZERO, above);
        let last = all.angle(&bolt);
        Self {
            all,
            bolt,
            plate,
            lead: joint.size.cut().lead,
            turned: 0.,
            last,
        }
    }
    /// Tightened to this pull and left alone.
    pub fn tight(joint: &Joint, pull: f64) -> Self {
        let mut s = Self::new(joint, 1e-5);
        s.tighten(1e5, |s| s.tension() >= pull);
        s.rest(0.1);
        s
    }
    /// Goes on by any span, in as many steps as it needs.
    pub fn step_by(&mut self, span: f64) {
        let n = steps_in(span);
        for _ in 0..n {
            self.all.step(span / n as f64);
            let now = self.angle();
            self.turned += (now - self.last + PI).rem_euclid(TAU) - PI;
            self.last = now;
        }
    }
    pub fn step(&mut self) {
        self.step_by(H);
    }
    /// Angle of the nut, as somebody sees it who does not feel the bolt twist.
    fn angle(&self) -> f64 {
        let x = self.nut().turn * V::Z;
        x.x.atan2(x.z)
    }
    pub fn nut(&self) -> &Part {
        &self.all.parts[self.bolt.nut]
    }
    pub fn nut_mut(&mut self) -> &mut Part {
        &mut self.all.parts[self.bolt.nut]
    }
    pub fn tension(&self) -> f64 {
        self.all.shank(&self.bolt).tension()
    }
    pub fn held_back(&self) -> f64 {
        self.all.held_back(&self.bolt)
    }
    pub fn turn(&mut self, how: Option<(f64, f64)>) {
        self.all.turn(&self.bolt, how);
    }
    /// The plate moves by this much in the next step.
    pub fn shove(&mut self, by: V, h: f64) {
        self.all.parts[self.plate].momentum = six(by / h, V::ZERO);
    }

    /// Turns the nut on at a quarter of a turn a second, with no more torque
    /// than `most`, until `enough` or until it stands still.
    pub fn tighten(&mut self, most: f64, mut enough: impl FnMut(&Self) -> bool) {
        let way = -self.lead.signum();
        self.turn(Some((0.25 * TAU * way, most)));
        let mut still = 0;
        for _ in 0..60 * RATE {
            self.step();
            let spin = self.nut().spin().y * way;
            still = if spin < 1e-3 { still + 1 } else { 0 };
            if enough(self) || still > RATE / 20 {
                break;
            }
        }
    }
    /// Largest torque on the way back. Slowly, since a light joint is loose
    /// after three degrees.
    pub fn undo(&mut self) -> f64 {
        let way = self.lead.signum();
        self.turn(Some((0.01 * TAU * way, 1e5)));
        let (from, mut most) = (self.turned, 0f64);
        while (self.turned - from).abs() < 0.1 * TAU {
            self.step();
            let now = -self.held_back() * way;
            most = most.max(now);
            if now < 0.9 * most || !now.is_finite() {
                break;
            }
        }
        most
    }
    /// The hand lets go.
    pub fn rest(&mut self, seconds: f64) {
        self.turn(None);
        self.shove(V::ZERO, H);
        for _ in 0..(seconds / H).round() as usize {
            self.step();
        }
    }
    /// One cycle of the plate, `far` metres to each side.
    pub fn cycle(&mut self, far: f64) -> Cycle {
        self.cycle_by(far, H)
    }
    /// The same when somebody moves the plate in steps of `h`.
    pub fn cycle_by(&mut self, far: f64, h: f64) -> Cycle {
        let steps = (CYCLE / h).round();
        let mut out = Cycle::default();
        let (from, way) = (self.turned, self.lead.signum());
        let (mut low, mut high) = (f64::MAX, f64::MIN);
        let below = V::Y * self.all.seat(&self.bolt).pile.points[0].at.y;
        let mut x = 0.;
        for k in 1..=steps as usize {
            let to = far * (k as f64 / steps * TAU).sin();
            self.shove(V::X * (to - x), h);
            x = to;
            self.step_by(h);
            let gap = self.nut().place(below).x - self.all.parts[self.plate].at.x;
            (low, high) = (low.min(gap), high.max(gap));
            out.force = out.force.max(self.all.shank(&self.bolt).side().abs());
            out.torque = out.torque.max(self.held_back() * way);
        }
        out.slip = high - low;
        out.turn = 0.5 * (self.turned - from) * way;
        out.tension = self.tension();
        out
    }
    /// Force of the thread on the nut.
    pub fn thread_force(&self) -> V {
        first(&self.all.links[self.bolt.thread].force)
    }
}
