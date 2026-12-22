//! Door leaves as colliders that swing with their doors.
//!
//! Each door's leaf is a box in the world group, moved to where the leaf is
//! every tick it swings, so the character controller, the camera's sphere
//! cast and hit queries treat it as a wall: a closed door holds a character
//! back, an open one lets it through. Like a kinematic body it pushes no
//! one: a leaf that would swing into a character holds where it is that
//! tick and tries again the next.

use glam::{DQuat, DVec3};
use oxel_core::EntityKey;
use oxel_world::Door;
use rapier3d_f64::parry::query::intersection_test;
use rapier3d_f64::prelude::*;

use crate::{Capsule, Physics, world_groups};

/// How far, in metres, a swinging leaf keeps from a character's capsule:
/// the controller's own skin, so neither ends up inside the other.
pub const DOOR_CLEARANCE: f64 = 0.02;

impl Physics {
    /// Places `key`'s door leaf where `door` has it now, adding the collider
    /// the first time.
    pub fn set_door(&mut self, key: EntityKey, door: &Door) {
        let (center, rot) = door.leaf_pose();
        let half = door.half_extents();
        let pos = Pose::from_parts(self.local(center), rot);
        let existing = self
            .doors
            .get(&key)
            .and_then(|&h| self.world.colliders.get_mut(h));
        match existing {
            Some(collider) => {
                collider.set_shape(SharedShape::cuboid(half.x, half.y, half.z));
                collider.set_position(pos);
            }
            None => {
                let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
                    .position(pos)
                    .collision_groups(world_groups())
                    .build();
                let handle = self.world.insert_collider(collider, None);
                self.doors.insert(key, handle);
            }
        }
        self.synced = false;
    }

    /// Removes `key`'s door leaf. Returns false if it had none.
    pub fn remove_door(&mut self, key: EntityKey) -> bool {
        let Some(handle) = self.doors.remove(&key) else {
            return false;
        };
        self.world.remove_collider(handle);
        self.synced = false;
        true
    }

    /// The keys with a door leaf, in ascending order.
    pub fn doors(&self) -> impl Iterator<Item = EntityKey> + '_ {
        self.doors.keys().copied()
    }

    /// Steps `key`'s door one tick ([`Door::stepped`]) unless its leaf would
    /// then cut into one of `characters` (capsules with their feet), and
    /// places its collider. Returns false when the leaf was held back: the
    /// door keeps its place and state and tries again next tick.
    pub fn step_door(
        &mut self,
        key: EntityKey,
        door: &mut Door,
        characters: &[(Capsule, DVec3)],
    ) -> bool {
        let envelopes: Vec<_> = characters
            .iter()
            .map(|&(c, p)| (crate::Envelope::Human(c), p))
            .collect();
        self.step_door_envelopes(key, door, &envelopes)
    }

    /// Steps a door using the same swing policy for mixed human and creature envelopes.
    pub fn step_door_envelopes(
        &mut self,
        key: EntityKey,
        door: &mut Door,
        characters: &[(crate::Envelope, DVec3)],
    ) -> bool {
        let next = door.stepped();
        let moved = next.open != door.open;
        let clear = !moved || !leaf_touches_envelopes(&next, characters);
        if clear {
            *door = next;
        }
        if moved && clear || !self.doors.contains_key(&key) {
            self.set_door(key, door);
        }
        clear
    }
}

/// Whether `door`'s leaf, where it is, overlaps any of `characters`'
/// capsules grown by [`DOOR_CLEARANCE`].
pub fn leaf_touches(door: &Door, characters: &[(Capsule, DVec3)]) -> bool {
    let envelopes: Vec<_> = characters
        .iter()
        .map(|&(c, p)| (crate::Envelope::Human(c), p))
        .collect();
    leaf_touches_envelopes(door, &envelopes)
}

/// Tests mixed character envelopes against a door leaf with the existing clearance margin.
pub fn leaf_touches_envelopes(door: &Door, characters: &[(crate::Envelope, DVec3)]) -> bool {
    let (center, rot) = door.leaf_pose();
    let half = door.half_extents();
    let leaf = Cuboid::new(half);
    let leaf_pos = Pose::from_parts(center, rot);
    characters.iter().any(|&(envelope, feet)| {
        let capsule = envelope.clearance();
        let shape = envelope.shape(DOOR_CLEARANCE);
        let pos = Pose::from_parts(capsule.center(feet), DQuat::IDENTITY);
        intersection_test(&leaf_pos, &leaf, &pos, &*shape).is_ok_and(|i| i.intersecting)
    })
}
