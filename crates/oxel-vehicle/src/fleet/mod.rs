//! The vehicles that are ready to drive. Each is a [`Build`] and nothing more, in a file
//! of its own that says where its numbers come from.
pub mod pickup;
pub use pickup::pickup;

use oxel_systems::math::*;

/// Both sides of places that are given for one, and one of those in the middle.
fn mirrored(half: &[Vec3]) -> Vec<Vec3> {
    let both = |&[x, y, z]: &Vec3| {
        let sides = if x == 0. { &[-1.][..] } else { &[-1., 1.] };
        sides.iter().map(move |side| [side * x, y, z])
    };
    half.iter().flat_map(both).collect()
}
