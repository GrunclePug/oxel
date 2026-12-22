//! Hit queries: capsules on each character, and ray and shape
//! casts that report which entity they hit.
//!
//! Hit capsules are a collision group of their own. The character controller,
//! the camera's sphere cast and the overlap tests see only the world, so a
//! character never walks into its own capsule or anyone else's; hit queries
//! choose the world, the characters or both, and may leave one character out.

use std::cmp::Ordering;

use glam::DVec3;
use oxel_core::EntityKey;
use rapier3d_f64::parry::query::{self, ShapeCastOptions};
use rapier3d_f64::parry::shape::{RoundShape, Triangle};
use rapier3d_f64::prelude::*;
use serde::Serialize;

use crate::{Capsule, Physics};

/// The collision group of world geometry.
pub(crate) const WORLD: Group = Group::GROUP_1;
/// The collision group of characters' hit capsules.
pub(crate) const CHARACTERS: Group = Group::GROUP_2;

/// The groups a query with this mask sees.
pub(crate) fn sees(mask: Group) -> InteractionGroups {
    InteractionGroups::new(Group::ALL, mask, InteractionTestMode::And)
}

/// What a hit query can hit.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct HitFilter {
    /// World geometry: scene brushes and props.
    pub world: bool,
    /// Characters' hit capsules.
    pub characters: bool,
    /// A character to leave out, such as the one casting.
    pub exclude: Option<EntityKey>,
}

impl HitFilter {
    /// World geometry only.
    pub const WORLD: Self = Self {
        world: true,
        characters: false,
        exclude: None,
    };
    /// Characters only.
    pub const CHARACTERS: Self = Self {
        world: false,
        characters: true,
        exclude: None,
    };
    /// The world and the characters.
    pub const ALL: Self = Self {
        world: true,
        characters: true,
        exclude: None,
    };

    /// The same filter, leaving out `key`'s capsule.
    pub fn excluding(self, key: EntityKey) -> Self {
        Self {
            exclude: Some(key),
            ..self
        }
    }

    fn mask(self) -> Group {
        let mut mask = Group::NONE;
        if self.world {
            mask |= WORLD;
        }
        if self.characters {
            mask |= CHARACTERS;
        }
        mask
    }
}

/// What a query hit. World geometry sorts before any character.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize)]
pub enum Target {
    /// World geometry.
    World,
    /// The hit capsule of the character with this key.
    Character(EntityKey),
}

/// One hit of a query.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Hit {
    /// What was hit.
    pub target: Target,
    /// Where: on the surface of what was hit.
    pub point: DVec3,
    /// The surface's outward normal there.
    pub normal: DVec3,
    /// How far the ray or shape travelled before it hit, in metres.
    pub distance: f64,
}

/// A shape to cast, centred on the cast's start point.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Probe {
    /// A sphere of this radius.
    Sphere(f64),
    /// A capsule around the segment from `a` to `b` (offsets from the start point).
    Capsule {
        /// One end of the segment.
        a: DVec3,
        /// The other end.
        b: DVec3,
        /// Radius in metres.
        radius: f64,
    },
}

/// Sorts hits by distance, then target, then point, so equal distances
/// always come out in the same order.
fn sort_hits(hits: &mut [Hit]) {
    hits.sort_by(|a, b| {
        a.distance
            .total_cmp(&b.distance)
            .then(a.target.cmp(&b.target))
            .then_with(|| cmp_points(a.point, b.point))
    });
}

fn cmp_points(a: DVec3, b: DVec3) -> Ordering {
    a.x.total_cmp(&b.x)
        .then(a.y.total_cmp(&b.y))
        .then(a.z.total_cmp(&b.z))
}

fn target_of(collider: &Collider) -> Target {
    match u64::try_from(collider.user_data) {
        Ok(key) if key != 0 => Target::Character(EntityKey(key)),
        _ => Target::World,
    }
}

/// A contact with a character hit capsule.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct CapsuleContact {
    /// Who was hit.
    pub target: EntityKey,
    /// Where: on the target's capsule.
    pub point: DVec3,
    /// The capsule's outward normal there.
    pub normal: DVec3,
}

impl Physics {
    /// Contacts on a thick triangle swept between two offsets from `pivot`.
    /// Returns hit capsules in entity key order, omitting `exclude`. Coincident
    /// offsets give a capsule from the pivot to the shared endpoint.
    pub fn slice_contacts(
        &mut self,
        exclude: EntityKey,
        pivot: DVec3,
        a: DVec3,
        b: DVec3,
        radius: f64,
    ) -> Vec<CapsuleContact> {
        self.sync();
        let pose = Pose::from_translation(self.local(pivot));
        let slice: Box<dyn Shape> = if (b - a).length() < 1e-9 {
            Box::new(rapier3d_f64::geometry::Capsule::new(DVec3::ZERO, b, radius))
        } else {
            Box::new(RoundShape {
                inner_shape: Triangle::new(DVec3::ZERO, a, b),
                border_radius: radius,
            })
        };
        let keep =
            |_: ColliderHandle, collider: &Collider| collider.user_data != u128::from(exclude.0);
        let filter = QueryFilter::default()
            .groups(sees(CHARACTERS))
            .predicate(&keep);
        let mut touched: Vec<CapsuleContact> = self
            .queries(filter)
            .intersect_shape(pose, &*slice)
            .filter_map(|(_, co)| {
                let key = EntityKey(u64::try_from(co.user_data).ok()?);
                let center = self.realm(co.position().translation);
                let (point, normal) =
                    match query::contact(&pose, &*slice, co.position(), co.shape(), 0.0) {
                        Ok(Some(c)) => (self.realm(c.point2), c.normal2),
                        // Touching but without a contact (a degenerate overlap): the capsule's axis.
                        _ => (center, (pivot - center).normalize_or_zero()),
                    };
                Some(CapsuleContact {
                    target: key,
                    point,
                    normal,
                })
            })
            .collect();
        touched.sort_by_key(|h| h.target);
        touched
    }

    /// Places `key`'s hit capsule standing at `feet`, adding it the first time.
    /// Games call this each tick after moving the character, so queries see
    /// where it is now.
    pub fn set_hit_capsule(&mut self, key: EntityKey, capsule: Capsule, feet: DVec3) {
        self.set_hit_capsules(key, &[(capsule, feet)]);
    }

    /// Places all of an entity's upright hit shapes in the supplied stable order.
    /// Empty input removes the entity. Every query excludes all shapes when
    /// excluding its key; melee still reports the target only once per swing.
    pub fn set_hit_capsules(&mut self, key: EntityKey, shapes: &[(Capsule, DVec3)]) {
        let mut handles = self.hit_capsules.remove(&key).unwrap_or_default();
        for handle in handles.drain(shapes.len().min(handles.len())..) {
            self.world.remove_collider(handle);
        }
        for (index, &(capsule, feet)) in shapes.iter().enumerate() {
            let shape = SharedShape::capsule_y(capsule.half_height(), capsule.radius);
            let pos = Pose::from_translation(self.local(capsule.center(feet)));
            let existing = handles
                .get(index)
                .and_then(|&h| self.world.colliders.get_mut(h));
            match existing {
                Some(collider) => {
                    collider.set_shape(shape);
                    collider.set_position(pos);
                }
                None => {
                    let collider = ColliderBuilder::new(shape)
                        .position(pos)
                        .collision_groups(InteractionGroups::new(
                            CHARACTERS,
                            Group::ALL,
                            InteractionTestMode::And,
                        ))
                        .user_data(u128::from(key.0))
                        .build();
                    let handle = self.world.insert_collider(collider, None);
                    handles.push(handle);
                }
            }
        }
        if !handles.is_empty() {
            self.hit_capsules.insert(key, handles);
        }
        self.synced = false;
    }

    /// Removes every hit capsule belonging to `key`. Returns false if it had none.
    pub fn remove_hit_capsule(&mut self, key: EntityKey) -> bool {
        let Some(handles) = self.hit_capsules.remove(&key) else {
            return false;
        };
        for handle in handles {
            self.world.remove_collider(handle);
        }
        self.synced = false;
        true
    }

    /// The keys with a hit capsule, in ascending order.
    pub fn hit_capsules(&self) -> impl Iterator<Item = EntityKey> + '_ {
        self.hit_capsules.keys().copied()
    }

    /// Casts a ray from `from` along `dir` for up to `max` metres and returns
    /// the nearest hit, or `None` when nothing is in the way. A ray that starts
    /// inside something hits it at distance 0.
    pub fn ray_cast(
        &mut self,
        from: DVec3,
        dir: DVec3,
        max: f64,
        filter: HitFilter,
    ) -> Option<Hit> {
        self.ray_cast_all(from, dir, max, filter).into_iter().next()
    }

    /// Casts a ray like [`Physics::ray_cast`] and returns every hit along it,
    /// sorted by distance, then by target (the world first, then characters
    /// by key), then by point. One hit per collider: where the ray enters it.
    pub fn ray_cast_all(
        &mut self,
        from: DVec3,
        dir: DVec3,
        max: f64,
        filter: HitFilter,
    ) -> Vec<Hit> {
        self.sync();
        let dir = dir.normalize_or_zero();
        if dir == DVec3::ZERO || max.is_nan() || max < 0.0 {
            return Vec::new();
        }
        let keep = |_: ColliderHandle, collider: &Collider| !matches!(target_of(collider), Target::Character(key) if Some(key) == filter.exclude);
        let query = QueryFilter::default()
            .groups(sees(filter.mask()))
            .predicate(&keep);
        let ray = Ray::new(self.local(from), dir);
        let mut hits: Vec<Hit> = self
            .queries(query)
            .intersect_ray(ray, max, true)
            .map(|(_, collider, hit)| Hit {
                target: target_of(collider),
                point: from + dir * hit.time_of_impact,
                normal: hit.normal,
                distance: hit.time_of_impact,
            })
            .collect();
        sort_hits(&mut hits);
        hits
    }

    /// Sweeps `probe` from `from` to `to` and returns the nearest hit, or
    /// `None` if the way is clear. A probe that starts overlapping something
    /// hits it at distance 0.
    pub fn shape_cast(
        &mut self,
        probe: Probe,
        from: DVec3,
        to: DVec3,
        filter: HitFilter,
    ) -> Option<Hit> {
        self.cast(probe, from, to, filter, false).into_iter().next()
    }

    /// Sweeps `probe` like [`Physics::shape_cast`] and returns every collider
    /// it touches on the way, each where it first touches it, sorted like
    /// [`Physics::ray_cast_all`].
    pub fn shape_cast_all(
        &mut self,
        probe: Probe,
        from: DVec3,
        to: DVec3,
        filter: HitFilter,
    ) -> Vec<Hit> {
        self.cast(probe, from, to, filter, true)
    }

    fn cast(
        &mut self,
        probe: Probe,
        from: DVec3,
        to: DVec3,
        filter: HitFilter,
        all: bool,
    ) -> Vec<Hit> {
        self.sync();
        let shape: Box<dyn Shape> = match probe {
            Probe::Sphere(radius) => Box::new(Ball::new(radius)),
            Probe::Capsule { a, b, radius } => {
                Box::new(rapier3d_f64::geometry::Capsule::new(a, b, radius))
            }
        };
        let pos = Pose::from_translation(self.local(from));
        let travel = to - from;
        let length = travel.length();
        let options = ShapeCastOptions {
            stop_at_penetration: true,
            compute_impact_geometry_on_penetration: true,
            ..ShapeCastOptions::with_max_time_of_impact(1.0)
        };
        let groups = sees(filter.mask());
        // Each round casts again without the colliders already found, so the
        // nearest hit of each comes out in turn.
        let mut found: Vec<ColliderHandle> = Vec::new();
        let mut hits = Vec::new();
        loop {
            let keep = |h: ColliderHandle, collider: &Collider| {
                !matches!(target_of(collider), Target::Character(key) if Some(key) == filter.exclude)
                    && !found.contains(&h)
            };
            let query = QueryFilter::default().groups(groups).predicate(&keep);
            let Some((handle, hit)) = self
                .queries(query)
                .cast_shape(&pos, travel, &*shape, options)
            else {
                break;
            };
            let Some(collider) = self.world.colliders.get(handle) else {
                break;
            };
            hits.push(Hit {
                target: target_of(collider),
                point: self.realm(hit.witness1),
                normal: hit.normal1,
                distance: hit.time_of_impact * length,
            });
            if !all {
                break;
            }
            found.push(handle);
        }
        sort_hits(&mut hits);
        hits
    }
}
