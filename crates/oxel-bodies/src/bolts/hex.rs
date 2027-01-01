//! Tools that turn a nut by touching it: jaws round its six flats, and the
//! hammer of an impact driver. The nut's outline is a ring of small pieces of
//! metal, and those that bear too much are pushed in for good. So corners round
//! off, and a tool slips, without a rule that says so.
use crate::bolts::contact::{Pile, Steel};
use crate::bolts::law::Two;
use crate::bolts::part::{Mat6, Part, Six, last, six};
use glam::{DMat3 as M3, DQuat as Q, DVec3 as V};
use std::f64::consts::PI;

/// Pieces along half of a flat, and rings of them over the height. Two of four
/// rings always lie in the head of a spanner, also on a tall wheel nut.
const ALONG: usize = 8;
const TALL: usize = 4;

/// The opening of a spanner or a socket, in the axes of the tool. The corners
/// of a nut that fits point along Z and at every sixth of a turn from there.
#[derive(Clone, Copy, Debug)]
pub struct Jaws {
    /// Its middle.
    pub at: V,
    /// Width across the opening.
    pub wide: f64,
    /// Heights over its middle between which there is steel.
    pub tall: [f64; 2],
    /// An open end has two flats that face each other along X, and reaches this
    /// far beyond the middle, towards -Z. A ring or a socket has all six.
    pub open: Option<f64>,
}

/// A nut in the jaws of a tool. The nut is `on`, the tool is `from`.
pub struct Hex {
    pub jaws: Jaws,
    pub pile: Pile,
    /// Force that pushes one piece in.
    pub crush: f64,
    /// How far the metal has been pushed in at most, m.
    pub worn: f64,
}
/// Local give of nut and jaw together: as if each had this much steel behind
/// the contact, m.
const DEEP: f64 = 5e-3;
/// A corner of 120 degrees that is pressed flat carries more than its own
/// strength, since the metal beside it holds it. The factor is an assumption:
/// nobody has published the torque that rounds a nut.
const HELD: f64 = 1.5;

impl Hex {
    /// Outline of a new nut, in its own axes.
    pub fn outline(flats: f64, height: f64) -> Vec<V> {
        let corner = flats / 3f64.sqrt();
        let step = 0.5 * corner / ALONG as f64;
        let mut out = vec![];
        for level in 0..TALL {
            let y = ((level as f64 + 0.5) / TALL as f64 - 0.5) * height;
            for side in 0..6 {
                // A flat looks 30 degrees past the corner at angle zero.
                let turn = Q::from_rotation_y((f64::from(side) + 0.5) * PI / 3.);
                for k in 0..2 * ALONG {
                    let along = (k as f64 + 0.5) * step - 0.5 * corner;
                    out.push(turn * V::new(along, y, 0.5 * flats));
                }
            }
        }
        out
    }
    /// Take the corners of an outline off, as years of bad tools do. With 1
    /// nothing is left but a round piece.
    pub fn round_off(outline: &mut [V], flats: f64, share: f64) {
        let most = 0.5 * flats * (1. + (1. - share) * (2. / 3f64.sqrt() - 1.));
        for p in outline {
            let r = p.x.hypot(p.z);
            let less = (most / r).min(1.);
            (p.x, p.z) = (p.x * less, p.z * less);
        }
    }
    /// `strong` is the breaking stress of the nut, Pa.
    pub fn new(jaws: Jaws, outline: Vec<V>, flats: f64, height: f64, strong: f64) -> Self {
        let piece = 0.5 * flats / 3f64.sqrt() / ALONG as f64 * height / TALL as f64;
        Self {
            jaws,
            pile: Pile::new(
                outline,
                crate::bolts::joint::STEEL * piece / (2. * DEEP),
                0.15,
            ),
            crush: HELD * strong * piece,
            worn: 0.,
        }
    }
    /// Where the pieces are now.
    pub fn points(&self) -> impl Iterator<Item = V> {
        self.pile.points.iter().map(|p| p.at)
    }
    pub(crate) fn find(&mut self, two: &Two) {
        let near = two.near();
        self.pile.clear();
        let (nut, tool) = (M3::from_quat(two.on.turn), M3::from_quat(two.from.turn));
        let half = 0.5 * self.jaws.wide;
        let [low, high] = self.jaws.tall;
        for i in 0..self.pile.points.len() {
            let p = self.pile.points[i];
            let at = two.on.at + nut * p.at;
            let own = tool.transpose() * (at - two.from.at) - self.jaws.at;
            let there =
                (low..=high).contains(&own.y) && self.jaws.open.is_none_or(|reach| own.z >= -reach);
            let (away, face) = if self.jaws.open.is_some() {
                (own.x.abs(), V::X * own.x.signum())
            } else {
                // The flat that lies in this direction.
                let side = (own.x.atan2(own.z) / (PI / 3.)).floor();
                let (sin, cos) = ((side + 0.5) * PI / 3.).sin_cos();
                let face = V::new(sin, 0., cos);
                (own.dot(face), face)
            };
            if there && away - half > -near {
                let normal = tool * -face;
                self.pile.touch(i, at, normal, away - half, tool * p.held);
            } else {
                self.pile.points[i].leave();
            }
        }
    }
    pub(crate) fn finish(&mut self, two: &Two) {
        let back = two.from.turn.conjugate();
        self.pile.finish(|v| back * v, |_, _| 0.);
        let own = two.on.turn.conjugate();
        for k in 0..self.pile.touches.len() {
            let t = self.pile.touches[k];
            let over = t.force.dot(t.normal) - self.crush;
            if over > 0. {
                let by = over / self.pile.stiff;
                self.pile.points[t.point].at += own * t.normal * by;
                self.worn = self.worn.max(by);
            }
        }
    }
    pub(crate) fn pull<const SLOPES: bool>(
        &mut self,
        twist: &Six,
        hold: bool,
        h: f64,
    ) -> (Six, Mat6) {
        self.pile.pull::<SLOPES, _>(Steel, twist, hold, h)
    }
}

/// The dogs of an impact driver. The hammer `from` turns the anvil `on` about
/// its Y as long as that takes little torque. Past that a cam pulls the hammer
/// back, it jumps over the dog, runs free for half a turn, and strikes.
pub struct Dogs {
    /// Which way the hammer turns, 1 or -1 about Y.
    pub way: f64,
    /// Torsion of anvil and socket, N m/rad.
    pub stiff: f64,
    /// Torque above which the hammer jumps, N m.
    pub jumps: f64,
    /// Angle that the hammer still has to go before it touches, rad. Negative
    /// while it pushes.
    pub gap: f64,
    /// It has jumped, and flies or strikes.
    pub flies: bool,
    /// Torque on the anvil, N m, and the most of this blow.
    pub gives: f64,
    pub most: f64,
    pub blows: u32,
    /// How far the hammer has turned since it last flew off, rad.
    went: f64,
    /// Time since then, and since it landed, s.
    pub(crate) since: f64,
    landed: f64,
    axis: V,
    /// How fast the hammer came closer when the step began, rad/s.
    fast: f64,
    /// A step that sees anvil and hammer ring against each other, s.
    short: f64,
}
/// A blow is over by then, s.
const BLOW: f64 = 4e-3;
/// The spring throws the hammer over half a turn. If the anvil has run away so
/// far that the hammer makes a full turn without catching it, it drops back
/// into the dogs and turns with the motor.
const SPENT: f64 = 2. * PI;
/// The nut swings on its bolt for this long after one. What it does then
/// decides how far the next blow gets it: with coarser steps here, or a shorter
/// time, the torque after 3 s changes by a sixth with the step of the caller.
const SWINGS: f64 = 3e-3;

impl Dogs {
    /// `inertia` is that of the anvil and of the hammer.
    pub fn new(way: f64, stiff: f64, jumps: f64, inertia: [f64; 2]) -> Self {
        Self {
            way,
            stiff,
            jumps,
            gap: 0.,
            flies: false,
            gives: 0.,
            most: 0.,
            blows: 0,
            went: 0.,
            since: 0.,
            landed: 0.,
            axis: V::Y,
            fast: 0.,
            short: Self::stride(stiff, inertia),
        }
    }
    fn stride(stiff: f64, inertia: [f64; 2]) -> f64 {
        0.4 / (stiff * inertia.iter().map(|i| 1. / i).sum::<f64>()).sqrt()
    }
    /// The period of the blow changes with both rotating masses. Keep
    /// the current gap, angular phase and history of blows.
    pub(crate) fn tune(&mut self, stiff: f64, jumps: f64, inertia: [f64; 2]) {
        self.stiff = stiff;
        self.jumps = jumps;
        self.short = Self::stride(stiff, inertia);
    }
    /// How fast the hammer comes closer, rad/s.
    fn closes(&self, anvil: &Part, hammer: &Part) -> f64 {
        self.way * (anvil.turn * V::Y).dot(hammer.spin() - anvil.spin())
    }
    pub(crate) fn find(&mut self, two: &Two) {
        self.axis = two.on.turn * V::Y;
        self.fast = self.closes(two.on, two.from);
        self.gives = self.stiff * (-self.gap).max(0.);
    }
    /// A blow is over in a third of a millisecond, and an implicit spring would
    /// swallow most of it. So a blow gets the force at the start of the step,
    /// which keeps the energy as long as the steps are short.
    pub(crate) fn pull<const SLOPES: bool>(&mut self, twist: &Six, h: f64) -> (Six, Mat6) {
        let row = six(V::ZERO, self.axis * self.way);
        let mut hard = 0.;
        if !self.flies {
            let more = h * self.way * self.axis.dot(last(twist));
            self.gives = self.stiff * (-self.gap - more).max(0.);
            hard = if self.gives > 0. { self.stiff } else { 0. };
        }
        let slope = if SLOPES && hard > 0. {
            row.map(|a| row.map(|b| a * b * hard))
        } else {
            [[0.; 6]; 6]
        };
        (row.map(|x| x * self.gives), slope)
    }
    pub(crate) fn finish(&mut self, two: &Two) {
        // Between blows the motor pulls evenly, and the mean of both speeds is
        // the exact way. A step then costs the hammer nothing, however long.
        let now = self.closes(two.on, two.from);
        let free = self.gap > 0.;
        self.gap -= if free { 0.5 * (self.fast + now) } else { now } * two.h;
        self.most = self.most.max(self.gives);
        self.since += two.h;
        if self.gap < 0. {
            self.landed += two.h;
        }
        let hard = self.most > self.jumps;
        if !self.flies && hard {
            self.fly();
        } else if self.flies && hard && (self.gap >= 0. || self.gives < self.jumps) {
            // The hammer has come to a stop after a blow that was hard enough
            // to lift it over. While it still turns it follows the anvil.
            if self.way * self.axis.dot(two.from.spin()) <= 0. {
                self.blows += 1;
                self.fly();
            }
        }
        self.went += self.way * self.axis.dot(two.from.spin()) * two.h;
        let missed = self.gap > 0. && self.went > SPENT;
        if self.landed > BLOW || self.flies && missed {
            // The nut turns easily again.
            if self.flies && missed {
                self.gap = 0.;
            }
            (self.flies, self.most, self.landed) = (false, 0., 0.);
        }
    }
    fn fly(&mut self) {
        self.gap = self.gap.max(0.) + PI;
        (self.flies, self.most, self.landed) = (true, 0., 0.);
        (self.went, self.since) = (0., 0.);
    }
    /// The longest step that sees a blow or dog closing as it is, s.
    /// `accel` is the motor's forward angular acceleration of the hammer, rad/s².
    pub(crate) fn wants(&self, anvil: &Part, hammer: &Part, accel: f64) -> f64 {
        if !self.flies && self.gap <= 0. {
            return f64::INFINITY;
        }
        if self.gap < 0. {
            return self.short;
        }
        // Up to just before they touch, since the hammer gains speed under the
        // motor, and during a blow the anvil may stop at any time. While not
        // flying, an anvil running away from the hammer only opens the gap.
        let closes = self.closes(anvil, hammer);
        let fast = if self.flies {
            let alone = self.way * (anvil.turn * V::Y).dot(hammer.spin());
            alone.max(closes).max(0.)
        } else {
            closes.max(0.)
        };
        let hit = if accel > 0. {
            2. * self.gap / (fast + (fast * fast + 2. * accel * self.gap).sqrt().max(1e-9))
        } else if fast > 1e-9 {
            self.gap / fast
        } else {
            f64::INFINITY
        };
        let free = (0.9 * hit).max(self.short);
        if self.flies && self.since < SWINGS {
            free.min(8. * self.short)
        } else {
            free
        }
    }
}
