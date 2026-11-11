//! The village: a stone cottage on a green with an operable front door and
//! a room inside with its own light and air (SPEC 5.22).
//!
//! The scene (`assets/scene/village.ron`) holds the walls, props and lamps;
//! this module adds what a scene can't say: the door and the interior.

use oxel_core::glam::DVec3;
use oxel_core::{
    CHUNK_SIZE, ChunkCoord, Door, Doorway, EntityKey, EnvironmentOverride, Hinge, IndoorFog,
    InteriorSpace, Sim,
};
use oxel_physics::Physics;

/// The chunk the village fills, two kilometres east of the gallery.
pub const CHUNK: ChunkCoord = ChunkCoord::new(32, 0, 0);

/// How far from the middle of a doorway, horizontally, the player can
/// reach to open or close its door, in metres.
pub const USE_RANGE: f64 = 1.6;

/// The village chunk's corner in realm coordinates.
fn origin() -> DVec3 {
    DVec3::new(32.0 * CHUNK_SIZE, 0.0, 0.0)
}

/// The cottage's front door, closed: hinged on the west side of the doorway
/// in the south wall, on the floor, opening inward (toward -Z).
pub fn front_door() -> Door {
    Door::new(
        Hinge {
            pos: origin() + DVec3::new(29.4, 0.05, 26.2),
            yaw: 0.0,
            swing: 90.0,
        },
        DVec3::new(1.2, 2.15, 0.08),
    )
}

/// The cottage's room: the inside of its walls, entered through the front
/// doorway, lit by its hearth and hanging lamp under a dim warm ambient.
pub fn cottage() -> InteriorSpace {
    let o = origin();
    InteriorSpace {
        name: "cottage".into(),
        min: o + DVec3::new(26.0, 0.0, 20.0),
        max: o + DVec3::new(34.0, 3.0, 26.0),
        doorways: vec![Doorway {
            center: o + DVec3::new(30.0, 0.05, 26.2),
            inward: DVec3::NEG_Z,
            half_width: 0.6,
            height: 2.2,
        }],
        blend: 1.0,
        environment: EnvironmentOverride {
            ambient: [0.016, 0.011, 0.007],
            // Daylight glare: from inside, the sunlit green beyond the
            // doorway washes out to it, while the room, under 10 m across,
            // keeps clear of it.
            fog: Some(IndoorFog {
                color: [0.24, 0.22, 0.19],
                start: 9.0,
                end: 22.0,
            }),
            exposure: 1.0,
        },
    }
}

/// Spawns the door, with its collider, and the interior. Returns the door's key.
pub fn spawn(sim: &mut Sim, physics: &mut Physics) -> EntityKey {
    let door = front_door();
    let (_, key) = sim.spawn((door,));
    physics.set_door(key, &door);
    sim.spawn((cottage(),));
    key
}
