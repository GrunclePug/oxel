//! The village: a stone cottage on a green with an operable front door and
//! a room inside with its own light and air.
//!
//! The scene (`assets/scene/village.ron`) holds the walls, props and lamps;
//! this module adds what a scene can't say: the door and the interior.

use oxel_chunks::Address;
use oxel_core::glam::DVec3;
use oxel_core::{EntityKey, Sim, scene::EDGE};
use oxel_physics::Physics;
use oxel_world::{Door, Doorway, EnvironmentOverride, Hinge, IndoorFog, InteriorSpace};

/// The chunk the village fills, two kilometres east of the gallery.
pub const CHUNK: Address = oxel_core::scene::address(32, 0, 0);

/// How far from the middle of a doorway, horizontally, the player can
/// reach to open or close its door, in metres.
pub const USE_RANGE: f64 = 1.6;

/// The village chunk's corner in realm coordinates.
fn origin() -> DVec3 {
    DVec3::new(32.0 * EDGE, 0.0, 0.0)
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
        frame: None,
        doorways: vec![Doorway {
            door: None,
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
    spawn_halls(sim, physics);
    let door = front_door();
    let (_, key) = sim.spawn((door,));
    physics.set_door(key, &door);
    let mut room = cottage();
    room.doorways[0].door = Some(key);
    sim.spawn((room,));
    key
}

/// Adds a modular building's colliders by each part's collision choice
/// and spawns its parts as props, all at `pose`.
///
/// # Errors
/// If a part's collider can't be added.
pub fn place_building(
    sim: &mut Sim,
    physics: &mut Physics,
    building: &oxel_asset::building::BuildingData,
    pose: oxel_asset::building::BuildingPose,
) -> anyhow::Result<()> {
    use anyhow::Context as _;
    physics
        .add_building(building, &crate::ASSETS, pose)
        .with_context(|| format!("{}: collider", building.name))?;
    for instance in &building.instances {
        let (pos, rot) = pose.instance(instance);
        let asset = &crate::ASSETS.models[instance.model.0 as usize];
        sim.spawn((crate::Prop {
            model: instance.model,
            name: &asset.name,
            pos,
            rot,
            scale: 1.0,
        },));
    }
    Ok(())
}

/// Two independently authored modular halls on the flat village green.
/// The same platform transform is used for props and collision.
fn spawn_halls(sim: &mut Sim, physics: &mut Physics) {
    let o = origin();
    let platform = oxel_landscape::Site {
        name: "green".into(),
        kind: "village".into(),
        centre: (o.x + 48.0, 40.0),
        footprint: vec![
            (o.x + 38.0, 28.0),
            (o.x + 60.0, 28.0),
            (o.x + 60.0, 58.0),
            (o.x + 38.0, 58.0),
        ],
        platform_height: 0.0,
        platform_gradient: (0.0, 0.0),
        radius_m: 20.0,
        blend_m: 0.0,
        tier: 1,
        max_slope: 0.0,
    };
    let building = &crate::ASSETS.buildings[crate::assets::building::HALL.0 as usize];
    for (x, z) in [(o.x + 44.0, 40.0), (o.x + 54.0, 48.0)] {
        let (origin, tilt) = platform
            .platform_frame(x, z)
            .expect("hall origin is inside the green");
        let pose = oxel_asset::building::BuildingPose::on_platform(origin, tilt, 0);
        place_building(sim, physics, building, pose)
            .expect("hall models were validated at build time");
        for (name, bounds) in &building.rooms {
            let [min, max] = pose.bounds(*bounds);
            let doorways = building
                .room_openings(name)
                .map(|opening| {
                    let (center, inward) = opening.world_frame(pose);
                    Doorway {
                        door: None,
                        center,
                        inward,
                        half_width: opening.half_width,
                        height: opening.height,
                    }
                })
                .collect();
            sim.spawn((InteriorSpace {
                name: format!("hall-{x}-{name}"),
                min,
                max,
                frame: None,
                doorways,
                blend: 0.5,
                environment: cottage().environment,
            },));
        }
    }
}
