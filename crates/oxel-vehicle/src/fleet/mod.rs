//! The vehicles that are ready to drive. Each is a [`Build`] and nothing more, in a file
//! of its own that says where its numbers come from.
//!
//! Places in those files are in the axes of the drawn model: from the ground in the
//! middle between the axles, while it stands level with its driver. `MIDDLE` is the
//! centre of mass of what the springs carry there, from which a build counts.
mod buggy;
mod motorcycle;
pub mod pickup;
mod rally;
mod sedan;
mod sixwheeler;
pub use buggy::{MIDDLE as BUGGY_MIDDLE, buggy};
pub(crate) use motorcycle::guard as motorcycle_guard;
pub use motorcycle::{MIDDLE as MOTORCYCLE_MIDDLE, SEAT as MOTORCYCLE_SEAT, motorcycle};
pub use pickup::pickup;
pub use rally::{MIDDLE as RALLY_MIDDLE, rally};
pub use sedan::{MIDDLE as SEDAN_MIDDLE, sedan};
pub(crate) use sixwheeler::air_down;
pub use sixwheeler::{MIDDLE as SIXWHEELER_MIDDLE, sixwheeler};

use crate::build::{Build, Mount, Spring};
use oxel_systems::math::*;
use std::sync::Arc;

/// All of them.
pub fn all() -> [Arc<Build>; 6] {
    [
        pickup(),
        motorcycle(),
        buggy(),
        sixwheeler(),
        rally(),
        sedan(),
    ]
}

/// Both sides of places that are given for one, and one of those in the middle.
fn mirrored(half: &[Vec3]) -> Vec<Vec3> {
    let both = |&[x, y, z]: &Vec3| {
        let sides = if x == 0. { &[-1.][..] } else { &[-1., 1.] };
        sides.iter().map(move |side| [side * x, y, z])
    };
    half.iter().flat_map(both).collect()
}
/// Places of a model from the centre of mass.
fn from(middle: Vec3, places: Vec<Vec3>) -> Vec<Vec3> {
    places.into_iter().map(|p| sub(p, middle)).collect()
}
fn boxes(middle: Vec3, places: &[[Vec3; 2]]) -> Vec<[Vec3; 2]> {
    let moved = |b: &[Vec3; 2]| b.map(|p| sub(p, middle));
    places.iter().map(moved).collect()
}
/// A wheel whose hub is at this place while the vehicle stands.
fn hangs(mount: Mount, hub: Vec3, spring: Spring) -> Mount {
    let at = sub(hub, scale(mount.way, spring.stands));
    Mount {
        at,
        pivot: at,
        spring,
        ..mount
    }
}
