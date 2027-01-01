//! A single hinged side stand on the left. The same travel turns the mesh
//! and brings the shoe to the soil. The reaction is a third contact in the
//! wheel solver. Only the over-centre position can take the weight.
use super::*;
use crate::rigid::contact::{SHOE_LENGTH, SHOE_WIDTH};

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Stand {
    pub(in crate::rigid) load: f64,
    pub(super) out: f64,
    pub(super) down: bool,
}

const HINGE: Vec3 = [0.14, 0.275, -0.04];
// Lower outside corner of the welded shoe, relative to the hinge in the mesh.
const SHOE: Vec3 = [0.047, -0.106, -0.331];
/// Lean from level ground at which the shoe is sure to bear, rad.
pub(super) const TOUCHES: f64 = 0.25;
/// Thickness of the plate that is bolted under the shoe, m.
const PLATE: f64 = 0.005;
/// Nobody leaves a bike whose weight is closer than this to going over the stand, m.
const SPARE: f64 = 0.04;

/// How the stand turns about its hinge, `out` of the way down.
fn swings(out: f64) -> Quat {
    turn(unit_or([-1., -0.8, 0.4], X), 0.94 * out)
}

impl Build {
    /// The plate under the stand while that is up: its middle from the hinge, how it lies and
    /// half its size, m. Under a parked bike it lies flat on the ground.
    pub fn stand_plate(&self) -> Option<(Vec3, Quat, Vec3)> {
        let leans = self.rider?.ways.feet.parks;
        let lies = compose(swings(-1.), turn(Z, leans));
        let half = [0.5 * SHOE_WIDTH, 0.5 * PLATE, 0.5 * SHOE_LENGTH];
        Some((add(SHOE, rotate(lies, [0., half[1], 0.])), lies, half))
    }
}

impl Vehicle {
    /// A rider must be beside the machine to pick it up first.
    pub fn needs_lift(&self) -> bool {
        self.stance.is_some() && (self.fallen || self.chassis_grounded && self.up()[1] < 0.8)
    }

    /// The rider can let go once stopped, tipping onto the locked stand. A bike lying
    /// on the frame cannot be parked on its stand, nor one that has stopped on a bank too
    /// steep for it: that one falls when they step off. A stand that they have begun to fold
    /// is still out for an instant, and nobody stops it once they are gone.
    pub fn can_dismount(&self) -> bool {
        let (Some(s), Some(r)) = (self.stance.as_deref(), &self.build.rider) else {
            return true;
        };
        let how = &r.ways.feet;
        let stays = s.stand.down && s.stand.out == 1.;
        (stays && self.creeps() < how.still && s.over_stand(how, self.lean()))
            || self.fallen
            || (!self.is_level() && (self.chassis_grounded || self.speed() < how.still))
    }

    /// How far its weight is inside the triangle of both tyres and the foot of the stand, m.
    /// Beyond that it goes over the stand, or over its tyres to the other side.
    pub fn stand_spare(&self) -> Option<f64> {
        let flat = |[x, _, z]: Vec3| [x, 0., z];
        let front = self.wheels[0].point;
        let from = |p: Vec3| flat(sub(p, front));
        let weight = from(self.center_of_mass());
        let inside = |edge: Vec3| dot(cross(unit_or(edge, Z), weight), Y);
        let rear = self.wheels[self.wheels.len() - 1].point;
        // The stand is on the left. Seen from the front tyre the weight is between the two.
        Some(inside(from(self.stand_shoe()?)).min(-inside(from(rear))))
    }

    /// Whether it stands there without anybody: the shoe bears its share, the weight is well
    /// inside of it, and it moves no more.
    pub fn rests_on_stand(&self) -> bool {
        let (Some(s), Some(r)) = (self.stance.as_deref(), &self.build.rider) else {
            return false;
        };
        let how = &r.ways.feet;
        s.stand.down
            && s.stand.load > 0.03 * self.mass() * self.gravity
            && self.stand_spare().is_some_and(|m| m > SPARE)
            && self.creeps() < how.still
            && self.lean()[1].abs() < how.quiet
            && !self.chassis_grounded
    }

    /// Which way to put it down at a place so that it stays on its stand: as it is, or up the
    /// slope where that is steep. The stand is on the left and holds nothing that leans over
    /// it downhill.
    pub fn faces(&self, [x, z]: [f64; 2], yaw: f64, ground: &impl Road) -> f64 {
        const LEVEL: f64 = 0.05;
        let [a, _, b] = ground.sample(x, z).normal;
        if self.stance.is_none() || a.hypot(b) < LEVEL {
            yaw
        } else {
            (-a).atan2(-b)
        }
    }

    /// How fast the tyres go over the ground, along it or across, m/s. The frame above them
    /// may still tip over to the stand.
    fn creeps(&self) -> f64 {
        let low = |w: &Wheel| sub(w.position, scale(Y, w.mount.tyre.radius));
        let ends = [&self.wheels[0], &self.wheels[self.wheels.len() - 1]].map(low);
        let foot = scale(add(ends[0], ends[1]), 0.5);
        let turns = cross(self.angular_velocity, sub(foot, self.position));
        let [x, _, z] = add(self.velocity, turns);
        x.hypot(z)
    }

    /// Whether the stand can hold it the way it is.
    fn is_level(&self) -> bool {
        let steep = self.build.rider.map_or(0., |r| r.ways.feet.steep);
        self.up()[1] > steep.cos()
    }

    /// Put the stand down before getting out of the saddle. This cannot
    /// raise a dropped bike, or put a foot under one that is moving.
    pub fn side_stand(&mut self, down: bool) {
        let may_lower = !self.fallen && self.is_level() && self.speed() < 1.;
        if let Some(s) = self.stance.as_deref_mut() {
            s.stand.down = down && may_lower;
        }
    }

    /// It has been standing here for some time: the stand is down and needs no stroke, and
    /// the bike leans over to it. One that starts upright may fall to the other side.
    pub fn rest_on_stand(&mut self) {
        self.side_stand(true);
        let leans = self.build.rider.map_or(0., |r| r.ways.feet.parks);
        let Some(s) = self.stance.as_deref_mut().filter(|s| s.stand.down) else {
            return;
        };
        s.stand.out = 1.;
        let over = (leans - self.lean()[0]).max(0.);
        let [x, _, z] = self.forward();
        let tips = turn(unit_or([x, 0., z], Z), -over);
        // About the line on which the tyres stand.
        let w = &self.wheels[0];
        let foot = sub(w.position, scale(Y, w.mount.tyre.radius));
        self.position = add(foot, rotate(tips, sub(self.position, foot)));
        self.orientation = compose(tips, self.orientation);
        self.sync_wheels();
    }

    pub(in crate::rigid) fn swing_stand(&mut self, dt: f64) {
        let (Some(s), Some(r)) = (self.stance.as_deref_mut(), &self.build.rider) else {
            return;
        };
        let target = f64::from(u8::from(s.stand.down));
        let step = dt / r.ways.feet.stand;
        s.stand.out += (target - s.stand.out).clamp(-step, step);
    }

    /// Fraction of the stroke completed, from stowed to fully deployed.
    pub fn stand_travel(&self) -> f64 {
        self.stance.as_deref().map_or(0., |s| s.stand.out)
    }

    /// Show the host's hinge position on a remote model.
    pub fn follow_stand(&mut self, travel: f64) {
        if let Some(s) = self.stance.as_deref_mut() {
            s.stand.out = travel.clamp(0., 1.);
            s.stand.load = 0.;
        }
    }

    /// The angle of the moving stand about its own hinge.
    pub fn stand_turn(&self) -> Quat {
        swings(self.stand_travel())
    }

    /// Position in world coordinates, only when the stand is locked down.
    pub fn stand_shoe(&self) -> Option<Vec3> {
        let s = self.stance.as_deref()?;
        if s.stand.out < 1. {
            return None;
        }
        let hinge = sub(HINGE, crate::fleet::MOTORCYCLE_MIDDLE);
        let at = add(hinge, rotate(self.stand_turn(), SHOE));
        Some(add(self.position, rotate(self.orientation, at)))
    }

    /// Reaction on the shoe, N. A stand over a ditch carries nothing.
    pub fn stand_load(&self) -> f64 {
        self.stance.as_deref().map_or(0., |s| s.stand.load)
    }
}
