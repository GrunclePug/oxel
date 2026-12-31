//! The live lab and the headless contact proof share the same presentation.
use crate::Pose as Pickup;
use glam::{DQuat, DVec3};
use oxel_ground::{Domain, Location};

pub const MAX_SHIFT: f64 = 30. / 3.6 / 120.;

pub fn blend(dt: f64) -> f64 {
    1. - libm::exp(-dt / 0.1)
}

/// Reconcile the local pickup in its own chart. Film and initial placement
/// use a full correction. During play cap translation at half the distance
/// travelled in a 60 Hz picture at 30 km/h, even on a delayed reply.
pub fn correct(world: &mut Domain, target: &Pickup, age: f64, amount: f64) -> f64 {
    let mut distance = 0.;
    world.correct_pickup(|origin, car| {
        let velocity = DVec3::from(target.velocity);
        let offset =
            DVec3::from(target.at.relative_to(origin)) + velocity * age - DVec3::from(car.position);
        let mut shift = offset * amount;
        if amount < 1. {
            shift = shift.clamp_length_max(MAX_SHIFT);
        }
        distance = shift.length();
        car.translate(shift.to_array());
        car.velocity = DVec3::from(car.velocity).lerp(velocity, amount).to_array();
        car.orientation = turn(car.orientation, target.turn, amount);
        car.sync_wheels();
    });
    distance
}

fn turn(a: [f64; 4], b: [f64; 4], t: f64) -> [f64; 4] {
    DQuat::from_array(a)
        .slerp(DQuat::from_array(b), t)
        .to_array()
}

pub fn between(a: &Pickup, b: &Pickup, t: f64) -> Pickup {
    let at = |p: Location, q: Location| p.translated(q.relative_to(p).map(|x| x * t));
    Pickup {
        at: at(a.at, b.at),
        turn: turn(a.turn, b.turn, t),
        stand: ((1. - t) * f64::from(a.stand) + t * f64::from(b.stand)).round() as u8,
        // A fall can begin or end between pictures. The lab fits the
        // two skeletons first on that boundary. Never zip a partial set.
        hubs: if a.hubs.len() == oxel_walker::skeleton::MAJOR_JOINTS && a.hubs.len() == b.hubs.len()
        {
            // The chord between two wrist positions shortens the forearm
            // on rapid turns. Interpolate the socket in its parent's axes.
            let mut joints: Vec<(Location, [f64; 4])> = Vec::with_capacity(a.hubs.len());
            for (i, (&(p, q), &(r, s))) in a.hubs.iter().zip(&b.hubs).enumerate() {
                let at = if let Some(parent) = oxel_walker::skeleton::PARENTS[i] {
                    let j = parent as usize;
                    let local = |point: Location, row: &Pickup| {
                        let (root, rot) = row.hubs[j];
                        DQuat::from_array(rot).inverse() * DVec3::from(point.relative_to(root))
                    };
                    let (root, rot) = joints[j];
                    root.translated(
                        (DQuat::from_array(rot) * local(p, a).lerp(local(r, b), t)).to_array(),
                    )
                } else {
                    at(p, r)
                };
                joints.push((at, turn(q, s, t)));
            }
            joints
        } else if a.hubs.len() == b.hubs.len() {
            a.hubs
                .iter()
                .zip(&b.hubs)
                .map(|(&(p, q), &(r, s))| (at(p, r), turn(q, s, t)))
                .collect()
        } else {
            let side = if t < 0.5 { a } else { b };
            side.hubs.clone()
        },
        ..b.clone()
    }
}

/// A received pose may be several turns older than the next one. Start
/// each correction at the last *displayed* location, including when the
/// next snapshot replaces an interpolation that had barely begun.
#[derive(Default)]
pub struct Neighbours(std::collections::BTreeMap<usize, (Location, f64)>);

impl Neighbours {
    pub fn show(
        &mut self,
        id: usize,
        other: &mut Pickup,
        reference: Location,
        predicted: Location,
        dt: f64,
    ) {
        // Within striking distance draw both pickups in the same host
        // frame. Fade the shared prediction offset out over the next 6 m.
        let [x, _, z] = other.at.relative_to(reference);
        let weight = ((12. - libm::hypot(x, z)) / 6.).clamp(0., 1.);
        let [dx, _, dz] = predicted.relative_to(reference);
        let mut at = other.at.translated([dx * weight, 0., dz * weight]);
        let speed = DVec3::from(other.velocity).length();
        if let Some(&(last, old_speed)) = self.0.get(&id) {
            // A stationary neighbour can also move with our predicted
            // frame. Allow a 30 km/h approach plus the same catch-up
            // distance as the local pickup. Faster rigs keep their speed.
            let limit = speed.max(old_speed).max(30. / 3.6) * dt + MAX_SHIFT;
            let delta = DVec3::from(at.relative_to(last)).clamp_length_max(limit);
            at = last.translated(delta.to_array());
        }
        self.0.insert(id, (at, speed));
        let offset = at.relative_to(other.at);
        other.at = at;
        for (hub, _) in &mut other.hubs {
            *hub = hub.translated(offset);
        }
    }
}
