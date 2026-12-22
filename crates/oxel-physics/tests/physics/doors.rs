#![cfg(feature = "doors")]
use glam::{DQuat, DVec3};
use oxel_character::Character;
use oxel_core::EntityKey;
use oxel_world::{Door, DoorState, Hinge};

use oxel_physics::*;

const PLAYER: Capsule = Capsule {
    radius: 0.3,
    height: 1.8,
};

/// A floor and a wall across z = 0 from x = -5 to 5 with a 1 m doorway
/// from x = 0 to 1, and its door hinged at x = 0, swinging toward -Z.
fn house() -> (Physics, Door) {
    let mut p = Physics::new();
    p.add_box(
        DVec3::new(0.0, -0.1, 0.0),
        DQuat::IDENTITY,
        DVec3::new(6.0, 0.1, 6.0),
    );
    p.add_box(
        DVec3::new(-2.5, 1.5, 0.0),
        DQuat::IDENTITY,
        DVec3::new(2.5, 1.5, 0.1),
    );
    p.add_box(
        DVec3::new(3.0, 1.5, 0.0),
        DQuat::IDENTITY,
        DVec3::new(2.0, 1.5, 0.1),
    );
    let door = Door::new(
        Hinge {
            pos: DVec3::ZERO,
            yaw: 0.0,
            swing: 90.0,
        },
        DVec3::new(1.0, 2.1, 0.06),
    );
    (p, door)
}

const KEY: EntityKey = EntityKey(7);

#[test]
fn creature_envelopes_pass_open_doors_stop_at_closed_doors_and_hold_swings() {
    for length in [0.8, 1.6, 2.5] {
        for height in [0.6, 1.0] {
            let envelope = CreatureEnvelope::from_bounds(
                DVec3::new(-0.2, 0.1, -0.6 * length),
                DVec3::new(0.3, height + 0.3, 0.4 * length),
            )
            .unwrap();
            let radius = envelope.clearance().radius;
            let width = 2.0 * radius + 0.5;
            for open in [false, true] {
                let mut p = Physics::new();
                p.add_box(
                    DVec3::new(0.0, -0.1, 0.0),
                    DQuat::IDENTITY,
                    DVec3::new(12.0, 0.1, 12.0),
                );
                for x in [-5.0, width + 5.0] {
                    p.add_box(
                        DVec3::new(x, 2.0, 0.0),
                        DQuat::IDENTITY,
                        DVec3::new(5.0, 2.0, 0.1),
                    );
                }
                let mut door = Door::new(
                    Hinge {
                        pos: DVec3::ZERO,
                        yaw: 0.0,
                        swing: 90.0,
                    },
                    DVec3::new(width, 2.2, 0.06),
                );
                if open {
                    door.open = 1.0;
                    door.state = DoorState::Open;
                }
                p.set_door(KEY, &door);
                let mut walker = oxel_character::Walker::new_creature(
                    envelope,
                    DVec3::new(width / 2.0, 0.02, 4.0),
                    0.0,
                    100.0,
                );
                for _ in 0..200 {
                    walker.step(
                        &mut p,
                        &oxel_character::Stride {
                            forward: true,
                            ..oxel_character::Stride::default()
                        },
                        &oxel_character::Gaits::default(),
                        0.1,
                    );
                    if !open {
                        assert!(walker.body.feet.z >= radius + 0.03);
                    }
                }
                assert!(if open {
                    walker.body.feet.z < -3.0
                } else {
                    walker.body.feet.z > radius
                });
            }
            let (_, mut door) = house();
            door.leaf.x = width;
            door.toggle();
            let mut p = Physics::new();
            let occupants = [(
                Envelope::Creature(envelope),
                DVec3::new(width * 0.6, 0.02, -radius - 0.3),
            )];
            let mut held = false;
            for _ in 0..60 {
                let before = door;
                if !p.step_door_envelopes(KEY, &mut door, &occupants) {
                    held = true;
                    assert_eq!(door, before);
                }
            }
            assert!(held);
            assert!(!leaf_touches_envelopes(&door, &occupants));
        }
    }
}

/// Walks a character from z = 2 toward -Z for `ticks`, stepping the door
/// first each tick; returns its feet.
fn walk_through(p: &mut Physics, door: &mut Door, ticks: u32) -> DVec3 {
    let mut c = Character::new(PLAYER, DVec3::new(0.5, 0.0, 2.0));
    for _ in 0..ticks {
        p.step_door(KEY, door, &[(c.capsule, c.feet)]);
        p.step();
        c.step(p, DVec3::new(0.0, 0.0, -0.05));
    }
    c.feet
}

#[test]
fn a_closed_door_holds_a_character_back() {
    let (mut p, mut door) = house();
    let feet = walk_through(&mut p, &mut door, 120);
    // The leaf's face is at z = 0.03; the capsule stops against it.
    assert!(feet.z > 0.3 && feet.z < 0.4, "{feet}");
    assert_eq!(door.state, DoorState::Closed);
}

#[test]
fn an_open_door_lets_a_character_through() {
    let (mut p, mut door) = house();
    door.toggle();
    let feet = walk_through(&mut p, &mut door, 120);
    assert_eq!(door.state, DoorState::Open);
    assert!(feet.z < -3.0, "{feet}");
    assert!((feet.x - 0.5).abs() < 0.05, "{feet}");
}

#[test]
fn a_leaf_holds_rather_than_swing_into_someone() {
    let (mut p, mut door) = house();
    // Standing just behind the doorway, where the leaf swings.
    let them = [(PLAYER, DVec3::new(0.6, 0.0, -0.45))];
    door.toggle();
    let mut held = 0;
    for _ in 0..60 {
        if !p.step_door(KEY, &mut door, &them) {
            held += 1;
        }
    }
    assert!(held > 0, "the leaf never met them");
    assert_eq!(door.state, DoorState::Opening);
    assert!(door.open > 0.0 && door.open < 1.0, "{}", door.open);
    assert!(!leaf_touches(&door, &them));
    // Once they step aside it swings on.
    for _ in 0..60 {
        p.step_door(KEY, &mut door, &[]);
    }
    assert_eq!(door.state, DoorState::Open);
}

#[test]
fn the_leaf_collider_follows_the_door() {
    let (mut p, mut door) = house();
    p.set_door(KEY, &door);
    // Closed: a sphere in the doorway overlaps the leaf.
    assert!(p.overlaps_sphere(DVec3::new(0.5, 1.0, 0.0), 0.1));
    door.state = DoorState::Open;
    door.open = 1.0;
    p.set_door(KEY, &door);
    assert!(!p.overlaps_sphere(DVec3::new(0.5, 1.0, 0.0), 0.1));
    // Open: the leaf stands along x = 0 from z = 0 to -1.
    assert!(p.overlaps_sphere(DVec3::new(0.0, 1.0, -0.5), 0.05));
    assert_eq!(p.doors().collect::<Vec<_>>(), vec![KEY]);
    assert!(p.remove_door(KEY));
    assert!(!p.overlaps_sphere(DVec3::new(0.0, 1.0, -0.5), 0.05));
    assert!(!p.remove_door(KEY));
}
