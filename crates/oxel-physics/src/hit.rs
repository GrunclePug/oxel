//! Hit queries (SPEC 5.16): capsules on each character, and ray and shape
//! casts that report which entity they hit.
//!
//! Hit capsules are a collision group of their own. The character controller,
//! the camera's sphere cast and the overlap tests see only the world, so a
//! character never walks into its own capsule or anyone else's; hit queries
//! choose the world, the characters or both, and may leave one character out.

use std::cmp::Ordering;

use glam::DVec3;
use oxel_core::EntityKey;
use rapier3d_f64::parry::query::ShapeCastOptions;
use rapier3d_f64::prelude::*;
use serde::Serialize;

use crate::{Capsule, Character, Physics};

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

impl Physics {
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

impl Character {
    /// Places this character's hit capsule, under `key`, where its body is now.
    pub fn place_hit_capsule(&self, physics: &mut Physics, key: EntityKey) {
        physics.set_hit_capsule(key, self.capsule, self.feet);
    }
}

#[cfg(test)]
mod tests {
    use glam::DQuat;

    use super::*;

    #[test]
    fn multi_shape_queries_projectiles_exclusion_and_removal() {
        let key = EntityKey(42);
        let sphere = Capsule {
            radius: 0.25,
            height: 0.5,
        };
        let shapes = [
            (sphere, DVec3::new(0.0, 0.5, -1.0)),
            (sphere, DVec3::new(0.0, 0.5, 1.0)),
        ];
        let mut p = Physics::new();
        p.set_hit_capsules(key, &shapes);
        for z in [-1.0, 1.0] {
            let from = DVec3::new(-2.0, 0.75, z);
            let to = DVec3::new(2.0, 0.75, z);
            assert_eq!(
                p.ray_cast(from, DVec3::X, 4.0, HitFilter::CHARACTERS)
                    .unwrap()
                    .target,
                Target::Character(key)
            );
            assert!(
                p.ray_cast(from, DVec3::X, 4.0, HitFilter::CHARACTERS.excluding(key))
                    .is_none()
            );
            assert!(
                p.shape_cast(
                    Probe::Sphere(0.1),
                    from,
                    to,
                    HitFilter::CHARACTERS.excluding(key)
                )
                .is_none()
            );
            let mut arrow = crate::Projectile::new(
                from,
                DVec3::X * 240.0,
                1,
                crate::Payload { amount: 10, tag: 0 },
            );
            arrow.gravity_scale = 0.0;
            assert_eq!(
                arrow.step(&mut p, EntityKey(99)).unwrap().hit.target,
                Target::Character(key)
            );
        }
        assert_eq!(p.hit_capsules().collect::<Vec<_>>(), [key]);
        assert!(p.remove_hit_capsule(key));
        for (_, feet) in shapes {
            assert!(
                p.ray_cast(
                    feet + DVec3::Y * 0.25 - DVec3::X * 2.0,
                    DVec3::X,
                    4.0,
                    HitFilter::CHARACTERS
                )
                .is_none()
            );
        }
        assert!(!p.remove_hit_capsule(key));
        p.set_hit_capsules(key, &shapes);
        p.set_hit_capsule(key, sphere, shapes[0].1);
        assert!(
            p.ray_cast(
                DVec3::new(-2.0, 0.75, 1.0),
                DVec3::X,
                4.0,
                HitFilter::CHARACTERS
            )
            .is_none()
        );
        p.set_hit_capsules(key, &[]);
        assert_eq!(p.hit_capsules().count(), 0);
    }

    const BODY: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };

    /// A floor, a wall across -Z whose near face is at z = -6, and three
    /// characters: 1 at the origin (the caster), 2 three metres ahead, 3 five
    /// metres ahead.
    fn yard() -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        p.add_box(
            DVec3::new(0.0, 1.5, -6.5),
            DQuat::IDENTITY,
            DVec3::new(5.0, 1.5, 0.5),
        );
        for (key, z) in [(1, 0.0), (2, -3.0), (3, -5.0)] {
            p.set_hit_capsule(EntityKey(key), BODY, DVec3::new(0.0, 0.0, z));
        }
        p
    }

    const CHEST: DVec3 = DVec3::new(0.0, 1.2, 0.0);
    const AHEAD: DVec3 = DVec3::NEG_Z;
    const ME: EntityKey = EntityKey(1);

    #[test]
    fn rays_hit_the_nearest_character_and_ignore_the_caster() {
        let mut p = yard();
        let hit = p
            .ray_cast(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME))
            .expect("hits 2");
        assert_eq!(hit.target, Target::Character(EntityKey(2)));
        // Capsule 2's front is at z = -3 + 0.3.
        assert!((hit.distance - 2.7).abs() < 1e-9, "{hit:?}");
        assert!((hit.point - DVec3::new(0.0, 1.2, -2.7)).length() < 1e-9);
        assert!((hit.normal - DVec3::Z).length() < 1e-9, "{hit:?}");
        // Without the exclusion, the ray starts inside the caster.
        let own = p
            .ray_cast(CHEST, AHEAD, 50.0, HitFilter::ALL)
            .expect("hits 1");
        assert_eq!((own.target, own.distance), (Target::Character(ME), 0.0));
    }

    #[test]
    fn rays_stop_at_a_wall_in_front() {
        let mut p = yard();
        // 2 and 3 step aside; a fourth stands behind the wall.
        p.remove_hit_capsule(EntityKey(2));
        assert!(!p.remove_hit_capsule(EntityKey(2)));
        p.set_hit_capsule(EntityKey(3), BODY, DVec3::new(4.0, 0.0, -2.0));
        p.set_hit_capsule(EntityKey(4), BODY, DVec3::new(0.0, 0.0, -8.0));
        let hit = p
            .ray_cast(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME))
            .expect("hits the wall");
        assert_eq!(hit.target, Target::World);
        assert!((hit.distance - 6.0).abs() < 1e-9, "{hit:?}");
        let chars = p.ray_cast(CHEST, AHEAD, 50.0, HitFilter::CHARACTERS.excluding(ME));
        assert_eq!(
            chars.map(|h| h.target),
            Some(Target::Character(EntityKey(4)))
        );
        assert_eq!(
            p.ray_cast(CHEST, AHEAD, 5.0, HitFilter::ALL.excluding(ME)),
            None
        );
        assert_eq!(
            p.hit_capsules().collect::<Vec<_>>(),
            [ME, EntityKey(3), EntityKey(4)]
        );
    }

    #[test]
    fn moved_capsules_are_hit_where_they_are_now() {
        let mut p = yard();
        p.set_hit_capsule(EntityKey(2), BODY, DVec3::new(3.0, 0.0, -3.0));
        let hit = p.ray_cast(CHEST, AHEAD, 50.0, HitFilter::CHARACTERS.excluding(ME));
        assert_eq!(hit.map(|h| h.target), Some(Target::Character(EntityKey(3))));
    }

    #[test]
    fn all_hits_sort_by_distance_then_key() {
        let mut p = yard();
        // 3 and 5 stand side by side, either side of the ray's line, so the
        // ray enters both at the same distance.
        p.set_hit_capsule(EntityKey(3), BODY, DVec3::new(-0.2, 0.0, -5.0));
        p.set_hit_capsule(EntityKey(5), BODY, DVec3::new(0.2, 0.0, -5.0));
        let all = p.ray_cast_all(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME));
        let targets: Vec<_> = all.iter().map(|h| h.target).collect();
        assert_eq!(
            targets,
            [
                Target::Character(EntityKey(2)),
                Target::Character(EntityKey(3)),
                Target::Character(EntityKey(5)),
                Target::World,
            ]
        );
        assert_eq!(all[1].distance, all[2].distance, "a tie broken by key");
        assert!(all.windows(2).all(|w| w[0].distance <= w[1].distance));
        // Spawned in the other order, the result is the same.
        let mut q = Physics::new();
        q.add_box(
            DVec3::new(0.0, 1.5, -6.5),
            DQuat::IDENTITY,
            DVec3::new(5.0, 1.5, 0.5),
        );
        q.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(20.0, 0.1, 20.0),
        );
        for (key, x, z) in [
            (5, 0.2, -5.0),
            (3, -0.2, -5.0),
            (2, 0.0, -3.0),
            (1, 0.0, 0.0),
        ] {
            q.set_hit_capsule(EntityKey(key), BODY, DVec3::new(x, 0.0, z));
        }
        assert_eq!(
            q.ray_cast_all(CHEST, AHEAD, 50.0, HitFilter::ALL.excluding(ME)),
            all
        );
        // A sphere touching both side by side reports both at one distance, 3 first.
        p.remove_hit_capsule(EntityKey(2));
        let spheres = p.shape_cast_all(
            Probe::Sphere(0.2),
            CHEST,
            CHEST + AHEAD * 10.0,
            HitFilter::CHARACTERS.excluding(ME),
        );
        let keys: Vec<_> = spheres.iter().map(|h| h.target).collect();
        assert_eq!(
            keys,
            [
                Target::Character(EntityKey(3)),
                Target::Character(EntityKey(5))
            ]
        );
        assert!(
            (spheres[0].distance - spheres[1].distance).abs() < 1e-6,
            "{spheres:?}"
        );
    }

    #[test]
    fn shape_casts_hit_the_nearest_ignore_the_caster_and_stop_at_walls() {
        let mut p = yard();
        let to = CHEST + AHEAD * 10.0;
        let others = HitFilter::ALL.excluding(ME);
        let probes = [
            Probe::Sphere(0.25),
            Probe::Capsule {
                a: DVec3::new(-0.5, 0.0, 0.0),
                b: DVec3::new(0.5, 0.0, 0.0),
                radius: 0.25,
            },
        ];
        for probe in probes {
            let hit = p.shape_cast(probe, CHEST, to, others).expect("hits 2");
            assert_eq!(hit.target, Target::Character(EntityKey(2)), "{probe:?}");
            // The probe's front (0.25) touches 2's front (z = -2.7).
            assert!((hit.distance - 2.45).abs() < 1e-6, "{probe:?}: {hit:?}");
            assert!((hit.point.z + 2.7).abs() < 1e-6, "{probe:?}: {hit:?}");
            let all = p.shape_cast_all(probe, CHEST, to, others);
            let targets: Vec<_> = all.iter().map(|h| h.target).collect();
            assert_eq!(
                targets,
                [
                    Target::Character(EntityKey(2)),
                    Target::Character(EntityKey(3)),
                    Target::World,
                ],
                "{probe:?}"
            );
            // The caster's own capsule surrounds the start: only an exclusion skips it.
            let own = p
                .shape_cast(probe, CHEST, to, HitFilter::ALL)
                .expect("hits 1");
            assert_eq!((own.target, own.distance), (Target::Character(ME), 0.0));
            // The world only: the wall at z = -6.
            let wall = p
                .shape_cast(probe, CHEST, to, HitFilter::WORLD)
                .expect("wall");
            assert_eq!(wall.target, Target::World);
            assert!((wall.distance - 5.75).abs() < 1e-6, "{probe:?}: {wall:?}");
        }
        // With only a character behind the wall, the wall in front stops the cast.
        let mut q = yard();
        q.remove_hit_capsule(EntityKey(2));
        q.remove_hit_capsule(EntityKey(3));
        q.set_hit_capsule(EntityKey(4), BODY, DVec3::new(0.0, 0.0, -8.0));
        for probe in probes {
            let hit = q
                .shape_cast(probe, CHEST, to, others)
                .expect("hits the wall");
            assert_eq!(hit.target, Target::World, "{probe:?}: {hit:?}");
            assert!((hit.distance - 5.75).abs() < 1e-6, "{probe:?}: {hit:?}");
            let behind = q.shape_cast(probe, CHEST, to, HitFilter::CHARACTERS.excluding(ME));
            assert_eq!(
                behind.map(|h| h.target),
                Some(Target::Character(EntityKey(4))),
                "{probe:?}"
            );
        }
        // A short cast stops before anything.
        assert_eq!(
            p.shape_cast(Probe::Sphere(0.25), CHEST, CHEST + AHEAD, others),
            None
        );
    }

    #[test]
    fn hit_capsules_do_not_block_walking_or_cameras() {
        let mut p = yard();
        // Walk straight through 2's capsule.
        let mut c = Character::new(BODY, DVec3::new(0.0, 0.0, -1.0));
        for _ in 0..60 {
            c.step(&mut p, DVec3::new(0.0, 0.0, -0.05));
            c.place_hit_capsule(&mut p, ME);
        }
        assert!(c.feet.z < -3.5, "{}", c.feet);
        assert!(!p.overlaps_capsule(BODY, DVec3::new(0.0, 0.1, -3.0)));
        assert_eq!(
            p.sphere_cast(CHEST, CHEST + AHEAD * 4.0, 0.2),
            None,
            "the camera boom ignores characters"
        );
        // The capsule followed the walker.
        let hit = p.ray_cast(
            DVec3::new(3.0, 1.0, c.feet.z),
            DVec3::NEG_X,
            10.0,
            HitFilter::CHARACTERS,
        );
        assert_eq!(hit.map(|h| h.target), Some(Target::Character(ME)));
    }

    #[test]
    fn queries_repeat_exactly() {
        let run = || {
            let mut p = yard();
            let mut out = Vec::new();
            for i in 0..20 {
                let a = f64::from(i) * 0.05 - 0.5;
                let dir = DVec3::new(oxel_core::libm::sin(a), 0.0, -oxel_core::libm::cos(a));
                out.extend(p.ray_cast_all(CHEST, dir, 30.0, HitFilter::ALL.excluding(ME)));
                out.extend(p.shape_cast_all(
                    Probe::Sphere(0.3),
                    CHEST,
                    CHEST + dir * 30.0,
                    HitFilter::ALL,
                ));
            }
            out
        };
        assert_eq!(run(), run());
    }

    #[test]
    fn hostile_sight_checks_world_occlusion() {
        use oxel_core::{
            Tick,
            hostile::{Hostile, Senses, View},
        };
        let mut physics = yard();
        let senses = Senses {
            range: 20.0,
            half_angle: 60.0,
            hearing: 10.0,
            cadence: 1,
            memory_ticks: 60,
        };
        for (point, seen) in [
            (DVec3::new(0.0, 1.2, -3.0), true),
            (DVec3::new(0.0, 1.2, -8.0), false),
            (DVec3::new(5.0, 1.2, 0.0), false),
        ] {
            let mut h = Hostile::new(DVec3::ZERO);
            h.perceive(
                &senses,
                &View {
                    tick: Tick(0),
                    key: ME,
                    eyes: CHEST,
                    forward: AHEAD,
                    target: Some((EntityKey(9), point)),
                },
                &[],
                |a, b| {
                    physics
                        .ray_cast(
                            a,
                            (b - a).normalize_or_zero(),
                            a.distance(b),
                            HitFilter::WORLD,
                        )
                        .is_none()
                },
            );
            assert_eq!(h.visible, seen);
        }
    }
}
