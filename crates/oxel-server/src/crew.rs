//! Moving between a thwart and the water, in both the lab and the host.
use glam::{DVec3, Vec3Swizzles};
use oxel_boat::{Boat, skiff::Skiff};
use oxel_walker::{Intent, Person};
use serde::{Deserialize, Serialize};

/// The host assigns the nearest free thwart. Zero is the helm.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Aboard {
    pub boat: usize,
    pub place: u8,
}

/// Motion on the boat row. Occupants are read from the person rows.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Crew {
    pub stroke: oxel_boat::skiff::Stroke,
    pub bail: Option<f64>,
    pub recovery: Option<Grip>,
}

pub fn hip(s: &Skiff, i: usize) -> DVec3 {
    if i == 0 {
        s.hip()
    } else {
        s.passenger(i - 1).expect("spare thwart")
    }
}

/// Leave the boat on its low side with the speed of the seat.
pub fn fall(who: &mut Person, boat: &Boat, seat: DVec3) {
    let hull = boat.pose();
    let out = (hull.turn * DVec3::Y).with_y(0.).normalize_or(DVec3::X);
    let arm = hull.turn * (seat - hull.centre);
    // Leave with the speed of the seat, including the roll, clear of the side.
    let way = hull.velocity + hull.spin.cross(arm);
    let at = hull
        .at
        .translated((arm + out * (1.1 - arm.dot(out)).max(0.)).to_array());
    who.relocate(at, libm::atan2(-out.x, -out.z));
    who.shove((who.mass() * way).to_array(), 0.);
}

/// A swimmer can reach one rail and pull on it until they climb in.
#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Grip {
    pub side: Option<f64>,
    pub climb: f64,
}

impl Grip {
    /// Advance the swimmer's grip. Return true once they sit down.
    pub fn pull(&mut self, p: &mut Person, boat: &mut Boat, i: usize, hold: bool, dt: f64) -> bool {
        if !hold && self.climb == 0. {
            self.side = None;
            return false;
        }
        let hull = boat.pose();
        let s = boat.skiff().expect("skiff");
        // Catch the rail abreast of the swimmer, then work along it to the seat.
        let along = (hull.turn * DVec3::Z).xz();
        let from = DVec3::from(p.hips().relative_to(hull.at)).xz();
        let near =
            (hull.centre.z + from.dot(along.normalize_or_zero())).clamp(0., s.lines().length);
        let seat = hip(s, i).z;
        let arm: f64 = 0.58;
        let hand = if self.side.is_some() {
            near + (seat - near).clamp(-arm, arm)
        } else {
            near
        };
        let z = hand + self.climb * (seat - hand);
        let rail = |side| hull.place(s.rail_at(side, z));
        let gap = |side| DVec3::from(rail(side).relative_to(p.hips()));
        let side = self.side.unwrap_or_else(|| {
            if gap(1.).length_squared() < gap(-1.).length_squared() {
                1.
            } else {
                -1.
            }
        });
        let to = gap(side);
        let reach = to.xz().length();
        let level = boat.vessel.heel().abs() < 15.;
        if self.side.is_none() {
            p.intent.go = to.xz().normalize_or_zero().to_array();
            if reach > arm || to.y.abs() > 1.12 || (i != 0 && !level) {
                return false;
            }
            self.side = Some(side);
        }
        p.intent = Intent::default();
        // Pull swimmer and rail together. Match the moving rail's velocity
        // and give the hull the other end of the impulse.
        let arm = DVec3::from(rail(side).relative_to(hull.at));
        let drift = hull.velocity + hull.spin.cross(arm) - DVec3::from(p.velocity());
        let out = (hull.turn * DVec3::X).with_y(0.).normalize_or(DVec3::X) * side;
        let error = to + out * 0.32 - DVec3::Y * 0.68;
        let push = p.mass() * (drift + 6. * error).clamp_length_max(2.5) * (7. * dt).min(1.);
        p.shove(push.to_array(), 0.);
        boat.push(rail(side), -push);
        if level {
            self.climb += dt / 1.55;
            if self.climb >= 1. {
                self.climb = 0.;
                self.side = None;
                return true;
            }
        } else {
            self.climb = 0.;
        }
        false
    }
}
