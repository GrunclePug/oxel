//! A single hinged side stand on the left. The same travel turns the mesh
//! and brings the shoe to the soil. The reaction is a third contact in the
//! wheel solver. Only the over-centre position can take the weight.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Stand {
    pub(in crate::rigid) load: f64,
    pub(super) out: f64,
    pub(super) down: bool,
}

const HINGE: Vec3 = [0.14, 0.275, -0.04];
// Lower outside corner of the welded shoe, relative to the hinge in the mesh.
const SHOE: Vec3 = [0.047, -0.106, -0.331];
const STROKE: f64 = 0.32;

impl Vehicle {
    /// A rider must be beside the machine to pick it up first.
    pub fn needs_lift(&self) -> bool {
        self.stance.is_some() && (self.fallen || self.chassis_grounded && self.up()[1] < 0.8)
    }

    /// The rider can let go once stopped, tipping onto the locked stand. A bike lying
    /// on the frame cannot be parked on its stand, nor one that has stopped on a bank too
    /// steep for it: that one falls when they step off.
    pub fn can_dismount(&self) -> bool {
        self.stance
            .as_deref()
            .is_none_or(|s| s.stand.out == 1. && self.speed() < 0.08 && s.over_stand(self.lean()))
            || self.fallen
            || (!self.is_level() && (self.chassis_grounded || self.speed() < 0.08))
    }

    /// Whether the stand can hold it the way it is.
    fn is_level(&self) -> bool {
        self.up()[1] > 0.9
    }

    /// Put the stand down before getting out of the saddle. This cannot
    /// raise a dropped bike, or put a foot under one that is moving.
    pub fn side_stand(&mut self, down: bool) {
        let may_lower = !self.fallen && self.is_level() && self.speed() < 1.;
        if let Some(s) = self.stance.as_deref_mut() {
            s.stand.down = down && may_lower;
        }
    }

    /// It has been standing here for some time: the stand is down and needs no stroke.
    pub fn rest_on_stand(&mut self) {
        self.side_stand(true);
        if let Some(s) = self.stance.as_deref_mut() {
            s.stand.out = f64::from(u8::from(s.stand.down));
        }
    }

    pub(in crate::rigid) fn swing_stand(&mut self, dt: f64) {
        let Some(s) = self.stance.as_deref_mut() else {
            return;
        };
        let target = f64::from(u8::from(s.stand.down));
        s.stand.out += (target - s.stand.out).clamp(-dt / STROKE, dt / STROKE);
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
        turn(unit_or([-1., -0.8, 0.4], X), 0.94 * self.stand_travel())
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
