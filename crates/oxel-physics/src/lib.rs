//! Physics for Oxel games (SPEC 5.9): static colliders, a capsule character
//! moved by rapier's kinematic character controller, sphere casts for
//! cameras, terrain heightfields streamed with their chunks, and hit capsules, hit queries and melee swings (SPEC 5.16).
//!
//! Built on rapier3d-f64 with `enhanced-determinism`, so the same calls give
//! the same results on every machine. Positions are realm coordinates in f64.

#[cfg(test)]
#[path = "../tests/support/creature_shapes.rs"]
mod creature_shapes;
mod door;
mod hit;
mod melee;
mod projectile;
#[cfg(test)]
mod query_cost;
mod swim;
mod terrain;
mod walker;

pub use door::{DOOR_CLEARANCE, leaf_touches, leaf_touches_envelopes};
pub use hit::{Hit, HitFilter, Probe, Target};
pub use melee::{MAX_PIECE_DEGREES, MeleeHit, Swing, SwingArc, SwingPhase, SwingTiming};
pub use projectile::{
    Draw, Payload, Projectile, ProjectileHit, ProjectileState, dump_projectiles, step_projectiles,
};
pub use swim::{Stroke, Swimmer, Swims, WaterMode};
pub use terrain::{Heightfield, TerrainSync};
pub use walker::{Gait, Gaits, Stride, Walker};
pub mod jump;

use std::collections::BTreeMap;

use glam::{DQuat, DVec3};
use oxel_asset::Collider;
use oxel_core::{ChunkCoord, EntityKey, Registry};
use rapier3d_f64::control::{CharacterAutostep, CharacterLength, KinematicCharacterController};
use rapier3d_f64::parry::query::ShapeCastOptions;
use rapier3d_f64::prelude::*;

/// Registers physics components with a save registry.
pub fn register(registry: &mut Registry) {
    registry.component::<Character>("Character");
    registry.component::<Walker>("Walker");
    registry.component::<Swimmer>("Swimmer");
    registry.component::<Swing>("Swing");
    registry.component::<Projectile>("Projectile");
}

/// Errors from building colliders.
#[derive(Debug, thiserror::Error)]
pub enum PhysicsError {
    /// A triangle mesh couldn't be built.
    #[error("triangle mesh collider: {0}")]
    Mesh(String),
    /// The points of a hull are all on one line: they have no area.
    #[error("convex hull collider: {0} points have no area")]
    Hull(usize),
    /// A model's colliders were placed with a scale that isn't positive and finite.
    #[error("collider scale {0} must be positive and finite")]
    Scale(f64),
    /// A terrain heightfield has the wrong number of heights, or one that isn't finite.
    #[error("terrain heightfield: {0}")]
    Heightfield(String),
}

/// An upright capsule: the character's shape.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "CapsuleFields")]
pub struct Capsule {
    /// Radius in metres.
    pub radius: f64,
    /// Total height in metres; human capsules need at least twice the radius.
    /// Creature clearance may be wider, representing a cylinder instead.
    pub height: f64,
}

#[derive(serde::Deserialize)]
#[serde(rename = "Capsule")]
struct CapsuleFields {
    radius: f64,
    height: f64,
}

impl TryFrom<CapsuleFields> for Capsule {
    type Error = &'static str;

    fn try_from(value: CapsuleFields) -> Result<Self, Self::Error> {
        if !value.radius.is_finite()
            || value.radius <= 0.0
            || !value.height.is_finite()
            || value.height <= 0.0
        {
            return Err("capsule radius and height must be positive and finite");
        }
        Ok(Self {
            radius: value.radius,
            height: value.height,
        })
    }
}

impl Capsule {
    pub(crate) fn half_height(self) -> f64 {
        (self.height / 2.0 - self.radius).max(0.0)
    }

    /// The capsule's centre for feet at `feet`.
    pub fn center(self, feet: DVec3) -> DVec3 {
        feet + DVec3::Y * (self.height / 2.0)
    }
}

/// A rotation-invariant creature envelope, derived from complete authored bounds.
/// Feet denote the bottom of the bounds; subtract `bottom` for the model origin.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(try_from = "CreatureEnvelopeFields")]
pub struct CreatureEnvelope {
    radius: f64,
    height: f64,
    bottom: f64,
}

#[derive(serde::Deserialize)]
#[serde(rename = "CreatureEnvelope")]
struct CreatureEnvelopeFields {
    radius: f64,
    height: f64,
    bottom: f64,
}

impl TryFrom<CreatureEnvelopeFields> for CreatureEnvelope {
    type Error = &'static str;

    fn try_from(value: CreatureEnvelopeFields) -> Result<Self, Self::Error> {
        if !value.radius.is_finite()
            || value.radius <= 0.0
            || !value.height.is_finite()
            || value.height <= 0.0
            || !value.bottom.is_finite()
        {
            return Err(
                "creature radius and height must be positive and finite; bottom must be finite",
            );
        }
        Ok(Self {
            radius: value.radius,
            height: value.height,
            bottom: value.bottom,
        })
    }
}

impl CreatureEnvelope {
    /// Derives clearance from all full-detail rest vertices, including head and tail.
    /// Returns `None` for an empty body or invalid bounds.
    pub fn from_body(body: &oxel_asset::body::BodyData) -> Option<Self> {
        let positions = &body.levels.first()?.positions;
        let mut min = DVec3::splat(f64::INFINITY);
        let mut max = DVec3::splat(f64::NEG_INFINITY);
        for &position in positions {
            let p = glam::Vec3::from_array(position).as_dvec3();
            if !p.is_finite() {
                return None;
            }
            min = min.min(p);
            max = max.max(p);
        }
        Self::from_bounds(min, max)
    }
    /// Encloses all rest-bound corners and their complete yaw sweep about the origin.
    /// Returns `None` for non-finite or empty bounds.
    pub fn from_bounds(min: DVec3, max: DVec3) -> Option<Self> {
        if !min.is_finite() || !max.is_finite() || !min.cmplt(max).all() {
            return None;
        }
        let x = min.x.abs().max(max.x.abs());
        let z = min.z.abs().max(max.z.abs());
        let radius = oxel_core::libm::hypot(x, z);
        let height = max.y - min.y;
        if !radius.is_finite() || !height.is_finite() {
            return None;
        }
        Some(Self {
            radius,
            height,
            bottom: min.y,
        })
    }

    /// Circular horizontal clearance and full vertical clearance, also used by navigation.
    pub fn clearance(self) -> Capsule {
        Capsule {
            radius: self.radius,
            height: self.height,
        }
    }

    /// Model origin corresponding to collision feet at `feet`.
    pub fn model_origin(self, feet: DVec3) -> DVec3 {
        feet - DVec3::Y * self.bottom
    }

    fn shape(self, margin: f64) -> SharedShape {
        SharedShape::cylinder(self.height / 2.0 + margin, self.radius + margin)
    }
}

/// World collision envelope supplied to door swing checks.
#[derive(Clone, Copy, Debug)]
pub enum Envelope {
    /// Existing human capsule.
    Human(Capsule),
    /// Creature turning envelope.
    Creature(CreatureEnvelope),
}

impl From<Capsule> for Envelope {
    fn from(value: Capsule) -> Self {
        Self::Human(value)
    }
}

impl From<CreatureEnvelope> for Envelope {
    fn from(value: CreatureEnvelope) -> Self {
        Self::Creature(value)
    }
}

impl Envelope {
    fn clearance(self) -> Capsule {
        match self {
            Self::Human(c) => c,
            Self::Creature(c) => c.clearance(),
        }
    }

    fn shape(self, margin: f64) -> SharedShape {
        match self {
            Self::Human(c) => SharedShape::capsule_y(c.half_height(), c.radius + margin),
            Self::Creature(c) => c.shape(margin),
        }
    }
}

/// The result of moving a character.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Moved {
    /// Where the feet ended up.
    pub feet: DVec3,
    /// Standing on something after the move.
    pub grounded: bool,
}

/// Gravity in m/s², along -Y.
pub const GRAVITY: f64 = 9.81;

/// Seconds per simulation tick.
const DT: f64 = 1.0 / 60.0;

/// A walking character: a capsule with feet, falling under gravity.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Character {
    /// Its shape.
    pub capsule: Capsule,
    /// Where its feet are.
    pub feet: DVec3,
    /// Vertical speed in m/s (negative is falling).
    pub fall: f64,
    /// Standing on something after the last step.
    pub grounded: bool,
}

impl Character {
    /// A character standing (or about to fall) at `feet`.
    pub fn new(capsule: Capsule, feet: DVec3) -> Self {
        Self {
            capsule,
            feet,
            fall: 0.0,
            grounded: false,
        }
    }

    /// Steps one tick: walks by `walk` (metres this tick, horizontal), falling
    /// under gravity while in the air. Steps up ledges and stays on the ground
    /// going down slopes and stairs.
    pub fn step(&mut self, physics: &mut Physics, walk: DVec3) {
        // On the ground the controller's snap holds the feet down; in the air
        // gravity accumulates.
        self.fall = if self.grounded {
            0.0
        } else {
            self.fall - GRAVITY * DT
        };
        let desired = DVec3::new(walk.x, self.fall * DT, walk.z);
        let moved = physics.move_character(self.capsule, self.feet, desired);
        self.feet = moved.feet;
        self.grounded = moved.grounded;
    }
}

/// The physics world.
pub struct Physics {
    world: PhysicsWorld,
    /// Scene queries must depend on current geometry, never the broad phase's
    /// history of leaf movement and incremental optimization.
    query_tree: BroadPhaseBvh,
    /// Cached insertion prefix before the first movable collider. Cloning it
    /// preserves the exact tree topology of a fresh, ordered insertion.
    query_static: BroadPhaseBvh,
    query_static_bounds: Vec<(ColliderHandle, Aabb)>,
    controller: KinematicCharacterController,
    /// The walking controller without the snap to the ground, for bodies
    /// that float.
    swim_controller: KinematicCharacterController,
    synced: bool,
    hit_capsules: BTreeMap<EntityKey, Vec<ColliderHandle>>,
    /// Door leaves by their door's key (door.rs).
    doors: BTreeMap<EntityKey, ColliderHandle>,
    terrain: BTreeMap<ChunkCoord, ColliderHandle>,
    chunk_boxes: BTreeMap<ChunkCoord, Vec<ColliderHandle>>,
    /// The realm point rapier's coordinates are relative to: a chunk corner
    /// (see [`Physics::follow`]).
    origin: DVec3,
    /// Character feet go on [`FEET_GRID`] ([`Physics::with_floating_origin`]).
    grid: bool,
}

/// Character feet are kept on a grid of 2^-36 m (about 1.5e-11 m): every
/// such position within 2^17 m (131 km) of the realm origin is exact in f64,
/// and so is its offset from a chunk corner, so a character's motion relative
/// to the physics origin is bit for bit the same wherever in the realm it is.
const FEET_GRID: f64 = 68_719_476_736.0;

/// `v` rounded to the feet grid.
fn on_grid(v: DVec3) -> DVec3 {
    (v * FEET_GRID).round() / FEET_GRID
}

/// How far, in metres along x or z, a followed point may get from the physics
/// origin before [`Physics::follow`] moves the origin to it.
pub const RECENTER_DISTANCE: f64 = 1024.0;

impl Default for Physics {
    fn default() -> Self {
        Self::new()
    }
}

impl Physics {
    /// An empty world stepping at the 60 Hz simulation tick.
    pub fn new() -> Self {
        let mut world = PhysicsWorld::new();
        world.integration_parameters.dt = DT;
        let controller = KinematicCharacterController {
            // Climbs steps up to about 25 cm (a stair or a plinth): the capsule's
            // round bottom rides up the last 10 cm or so of a 15 cm autostep.
            autostep: Some(CharacterAutostep {
                max_height: CharacterLength::Absolute(0.15),
                min_width: CharacterLength::Absolute(0.1),
                include_dynamic_bodies: false,
            }),
            snap_to_ground: Some(CharacterLength::Absolute(0.2)),
            offset: CharacterLength::Absolute(0.02),
            ..Default::default()
        };
        let swim_controller = KinematicCharacterController {
            snap_to_ground: None,
            ..controller
        };
        Self {
            world,
            query_tree: BroadPhaseBvh::new(),
            query_static: BroadPhaseBvh::new(),
            query_static_bounds: Vec::new(),
            controller,
            swim_controller,
            synced: false,
            hit_capsules: BTreeMap::new(),
            doors: BTreeMap::new(),
            terrain: BTreeMap::new(),
            chunk_boxes: BTreeMap::new(),
            origin: DVec3::ZERO,
            grid: false,
        }
    }

    /// An empty world for open worlds: like [`Physics::new`], but character
    /// feet are kept on a 2^-36 m grid, so with [`Physics::follow`] a
    /// character moves bit for bit the same relative to its chunk wherever in
    /// the realm it is. (A world from [`Physics::new`] moves characters
    /// exactly as before; far from the origin rapier's rounding there then
    /// grows to about 1e-5 m over a few seconds of walking.)
    pub fn with_floating_origin() -> Self {
        Self {
            grid: true,
            ..Self::new()
        }
    }

    /// `v` on the feet grid, if this world keeps one.
    fn feet_on_grid(&self, v: DVec3) -> DVec3 {
        if self.grid { on_grid(v) } else { v }
    }

    /// The realm point rapier's coordinates are relative to: a chunk corner
    /// on the ground plane, the realm origin until [`Physics::follow`] or
    /// [`Physics::recenter`] moves it.
    pub fn origin(&self) -> DVec3 {
        self.origin
    }

    /// Moves the physics origin to the corner of chunk `coord` (its `y` is
    /// ignored), shifting every collider so nothing moves in the realm.
    /// Positions in and out of every call stay realm coordinates; only
    /// rapier's own numbers change, so they stay small near the origin.
    pub fn recenter(&mut self, coord: ChunkCoord) {
        let corner = coord.origin();
        let origin = DVec3::new(corner.x, 0.0, corner.z);
        let shift = origin - self.origin;
        if shift == DVec3::ZERO {
            return;
        }
        for (_, collider) in self.world.colliders.iter_mut() {
            let pos = *collider.position();
            collider.set_position(Pose::from_parts(pos.translation - shift, pos.rotation));
        }
        self.origin = origin;
        self.synced = false;
    }

    /// Keeps rapier's coordinates small around `point` (the player, say):
    /// when it is more than [`RECENTER_DISTANCE`] from the origin along x or
    /// z, moves the origin to the corner of its chunk. Returns whether it
    /// moved. Call it at the same point of each tick, so it moves at the same
    /// ticks on every run.
    pub fn follow(&mut self, point: DVec3) -> bool {
        let off = point - self.origin;
        if off.x.abs() <= RECENTER_DISTANCE && off.z.abs() <= RECENTER_DISTANCE {
            return false;
        }
        let Some(coord) = ChunkCoord::containing(point) else {
            return false;
        };
        self.recenter(coord);
        true
    }

    /// `p` in rapier's coordinates. (At the realm origin `p` itself, so not
    /// even a zero's sign changes.)
    pub(crate) fn local(&self, p: DVec3) -> DVec3 {
        if self.origin == DVec3::ZERO {
            p
        } else {
            p - self.origin
        }
    }

    /// A point of rapier's in realm coordinates.
    pub(crate) fn realm(&self, p: DVec3) -> DVec3 {
        if self.origin == DVec3::ZERO {
            p
        } else {
            p + self.origin
        }
    }

    /// Adds a fixed box: `half` extents, centred on `center`, rotated by `rot`.
    pub fn add_box(&mut self, center: DVec3, rot: DQuat, half: DVec3) {
        let collider = ColliderBuilder::cuboid(half.x, half.y, half.z)
            .position(Pose::from_parts(self.local(center), rot))
            .collision_groups(world_groups())
            .build();
        self.world.insert_collider(collider, None);
        self.synced = false;
    }

    /// Adds a fixed triangle mesh, placed at `pos` and rotated by `rot`.
    ///
    /// # Errors
    ///
    /// Returns [`PhysicsError::Mesh`] for a mesh rapier can't use (no triangles,
    /// or indices out of range).
    pub fn add_mesh(
        &mut self,
        pos: DVec3,
        rot: DQuat,
        vertices: Vec<DVec3>,
        indices: Vec<[u32; 3]>,
    ) -> Result<(), PhysicsError> {
        // Shared vertices and fixed internal edges, so a character sliding
        // across a mesh doesn't catch on the seams between its triangles.
        let flags = TriMeshFlags::MERGE_DUPLICATE_VERTICES | TriMeshFlags::FIX_INTERNAL_EDGES;
        let collider = ColliderBuilder::trimesh_with_flags(vertices, indices, flags)
            .map_err(|e| PhysicsError::Mesh(format!("{e:?}")))?
            .position(Pose::from_parts(self.local(pos), rot))
            .collision_groups(world_groups())
            .build();
        self.world.insert_collider(collider, None);
        self.synced = false;
        Ok(())
    }

    /// Adds a fixed convex hull of `points`, placed at `pos` and rotated by `rot`.
    ///
    /// Hulls are much cheaper for the character controller than triangle
    /// meshes: a capsule wedged against a mesh can take milliseconds a tick.
    /// A hull thinner than [`MIN_HULL_THICKNESS`] (a flat or nearly flat part)
    /// is rounded out to that thickness, so it collides as a thin slab rather
    /// than as a zero-thickness sheet.
    ///
    /// # Errors
    ///
    /// Returns [`PhysicsError::Hull`] when the points have no area.
    pub fn add_hull(
        &mut self,
        pos: DVec3,
        rot: DQuat,
        points: &[DVec3],
    ) -> Result<(), PhysicsError> {
        let thickness = thickness(points).ok_or(PhysicsError::Hull(points.len()))?;
        let builder = if thickness < MIN_HULL_THICKNESS {
            ColliderBuilder::round_convex_hull(points, MIN_HULL_THICKNESS / 2.0)
        } else {
            ColliderBuilder::convex_hull(points)
        };
        let collider = builder
            .ok_or(PhysicsError::Hull(points.len()))?
            .position(Pose::from_parts(self.local(pos), rot))
            .collision_groups(world_groups())
            .build();
        self.world.insert_collider(collider, None);
        self.synced = false;
        Ok(())
    }

    /// Adds a model's colliders (`oxel_asset::colliders`), placed at `pos`,
    /// turned by `rot` and uniformly scaled by `scale`.
    ///
    /// # Errors
    ///
    /// Returns [`PhysicsError::Scale`] unless `scale` is positive and finite,
    /// adding nothing, and [`PhysicsError::Hull`] for a hull whose points have
    /// no area.
    pub fn add_colliders(
        &mut self,
        colliders: &[Collider],
        pos: DVec3,
        rot: DQuat,
        scale: f64,
    ) -> Result<(), PhysicsError> {
        if !(scale.is_finite() && scale > 0.0) {
            return Err(PhysicsError::Scale(scale));
        }
        for collider in colliders {
            match collider {
                Collider::Box {
                    center,
                    rot: r,
                    half,
                } => self.add_box(
                    pos + rot * (center.as_dvec3() * scale),
                    rot * r.as_dquat(),
                    half.as_dvec3() * scale,
                ),
                Collider::Hull { points } => {
                    let points: Vec<DVec3> = points.iter().map(|p| p.as_dvec3() * scale).collect();
                    self.add_hull(pos, rot, &points)?;
                }
            }
        }
        Ok(())
    }

    /// Adds the composite collision shapes of a validated modular building.
    ///
    /// # Panics
    /// If `building` was resolved against a different model table.
    ///
    /// # Errors
    /// Returns a hull error if a source model contains degenerate collision.
    pub fn add_building(
        &mut self,
        building: &oxel_asset::building::BuildingData,
        assets: &oxel_asset::AssetSet,
        pose: oxel_asset::building::BuildingPose,
    ) -> Result<(), PhysicsError> {
        for (instance, collision) in building.instances.iter().zip(&building.collision) {
            let (pos, rot) = pose.instance(instance);
            self.add_colliders(
                &collision.colliders(&assets.models[instance.model.0 as usize]),
                pos,
                rot,
                1.0,
            )?;
        }
        Ok(())
    }

    /// Steps the world one tick. Call once per simulation tick; with only
    /// static colliders and the kinematic character, nothing moves on its own.
    pub fn step(&mut self) {
        self.world.step();
        if !self.synced {
            self.rebuild_queries();
        }
        self.synced = true;
    }

    fn rebuild_queries(&mut self) {
        // Match a fresh world's insertion order and conservative bounds. A
        // spatial bulk build also removes history, but changes contact tie
        // ordering in existing character paths. Never refit this tree across
        // geometry changes: rebuild it from the same exact inputs as a load.
        let params = &self.world.integration_parameters;
        let first_moving = self
            .hit_capsules
            .values()
            .flatten()
            .chain(self.doors.values())
            .map(|handle| handle.into_raw_parts().0)
            .min()
            .unwrap_or(u32::MAX);
        let mut prefix = Vec::new();
        for (handle, collider) in self.world.colliders.iter().filter(|(_, c)| c.is_enabled()) {
            if handle.into_raw_parts().0 >= first_moving {
                break;
            }
            prefix.push((
                handle,
                collider.compute_broad_phase_aabb(params, &self.world.bodies),
            ));
        }
        if prefix != self.query_static_bounds {
            self.query_static = BroadPhaseBvh::new();
            for &(handle, bounds) in &prefix {
                self.query_static.set_aabb(params, handle, bounds);
            }
            self.query_static_bounds = prefix;
        }
        self.query_tree = self.query_static.clone();
        for (handle, collider) in self
            .world
            .colliders
            .iter()
            .filter(|(h, c)| c.is_enabled() && h.into_raw_parts().0 >= first_moving)
        {
            self.query_tree.set_aabb(
                params,
                handle,
                collider.compute_broad_phase_aabb(params, &self.world.bodies),
            );
        }
        // set_aabb immediately propagates bounds through the tree (Rapier
        // 0.36). update only refits change flags and generates collision pairs
        // here: queries need neither, and no optimizer debt follows insertion.
    }

    fn queries<'a>(&'a self, filter: QueryFilter<'a>) -> QueryPipeline<'a> {
        self.query_tree.as_query_pipeline(
            self.world.narrow_phase.query_dispatcher(),
            &self.world.bodies,
            &self.world.colliders,
            filter,
        )
    }

    /// Brings rapier's query structures up to date after colliders were added.
    fn sync(&mut self) {
        if !self.synced {
            self.step();
        }
    }

    /// Moves a character standing at `feet` by `desired`, sliding along what it hits.
    pub fn move_character(&mut self, capsule: Capsule, feet: DVec3, desired: DVec3) -> Moved {
        self.move_with(false, capsule, feet, desired)
    }

    /// Moves a floating character (swimming or diving) standing at `feet` by
    /// `desired`: like [`Physics::move_character`], sliding and stepping up
    /// ledges, but never snapped down to the ground below it.
    pub fn move_swimmer(&mut self, capsule: Capsule, feet: DVec3, desired: DVec3) -> Moved {
        self.move_with(true, capsule, feet, desired)
    }

    fn move_with(&mut self, swim: bool, capsule: Capsule, feet: DVec3, desired: DVec3) -> Moved {
        self.move_envelope(swim, Envelope::Human(capsule), feet, desired)
    }

    /// Moves a creature cylinder with the same slope, snap and 15 cm autostep policy.
    pub fn move_creature(
        &mut self,
        envelope: CreatureEnvelope,
        feet: DVec3,
        desired: DVec3,
    ) -> Moved {
        self.move_envelope(false, Envelope::Creature(envelope), feet, desired)
    }

    fn move_envelope(
        &mut self,
        swim: bool,
        envelope: Envelope,
        feet: DVec3,
        desired: DVec3,
    ) -> Moved {
        self.sync();
        let shape = envelope.shape(0.0);
        let capsule = envelope.clearance();
        // Relative to the origin and (in a floating-origin world) on the feet
        // grid, both exact, so the controller sees the same numbers wherever
        // in the realm this is.
        let feet = self.local(self.feet_on_grid(feet));
        let pos = Pose::from_translation(capsule.center(feet));
        let dt = self.world.integration_parameters.dt;
        let query = self.queries(world_only());
        let controller = if swim {
            &self.swim_controller
        } else {
            &self.controller
        };
        let movement = controller.move_shape(dt, &query, &*shape, &pos, desired, |_| {});
        Moved {
            feet: self.realm(self.feet_on_grid(feet + movement.translation)),
            grounded: movement.grounded,
        }
    }

    /// Casts a sphere of `radius` from `from` to `to`. Returns the fraction of
    /// the way it travels before touching something, or `None` if it's clear.
    pub fn sphere_cast(&mut self, from: DVec3, to: DVec3, radius: f64) -> Option<f64> {
        self.sync();
        let shape = Ball::new(radius);
        let pos = Pose::from_translation(self.local(from));
        // A cast that starts touching something and moves away from or along
        // it is clear; only motion into a collider is a hit.
        let options = ShapeCastOptions {
            stop_at_penetration: false,
            ..ShapeCastOptions::with_max_time_of_impact(1.0)
        };
        self.queries(world_only())
            .cast_shape(&pos, to - from, &shape, options)
            .map(|(_, hit)| hit.time_of_impact)
    }

    /// Sweeps a character's complete collision envelope against world geometry.
    /// Returns the fraction of travel at the first blocking contact.
    pub fn envelope_cast(&mut self, envelope: Envelope, from: DVec3, to: DVec3) -> Option<f64> {
        self.sync();
        let shape = envelope.shape(0.0);
        let pos = Pose::from_translation(self.local(envelope.clearance().center(from)));
        let options = ShapeCastOptions {
            stop_at_penetration: false,
            ..ShapeCastOptions::with_max_time_of_impact(1.0)
        };
        self.queries(world_only())
            .cast_shape(&pos, to - from, &*shape, options)
            .map(|(_, hit)| hit.time_of_impact)
    }
}

/// World geometry's collision groups: in the world group, seen by every query.
fn world_groups() -> InteractionGroups {
    InteractionGroups::new(hit::WORLD, Group::ALL, InteractionTestMode::And)
}

/// A filter for the queries that only see the world: the character
/// controller, the camera's sphere cast and the overlap tests.
fn world_only() -> QueryFilter<'static> {
    QueryFilter::default().groups(hit::sees(hit::WORLD))
}

/// Hulls thinner than this, in metres, are rounded out to it.
pub const MIN_HULL_THICKNESS: f64 = 0.01;

/// How far `points` spread across the plane of their widest triangle, or `None`
/// when they have no area. For a thin plate the widest triangle lies in the
/// plate, so this is its thickness.
fn thickness(points: &[DVec3]) -> Option<f64> {
    let &a = points.first()?;
    let farthest = |f: &dyn Fn(DVec3) -> f64| {
        points
            .iter()
            .copied()
            .max_by(|p, q| f(*p).total_cmp(&f(*q)))
            .unwrap_or(a)
    };
    let b = farthest(&|p| (p - a).length());
    let ab = (b - a).normalize_or_zero();
    let c = farthest(&|p| (p - a).cross(ab).length());
    let n = (c - a).cross(ab).normalize_or_zero();
    if ab == DVec3::ZERO || n == DVec3::ZERO {
        return None;
    }
    let (lo, hi) = points.iter().fold((0.0f64, 0.0f64), |(lo, hi), &p| {
        let d = (p - a).dot(n);
        (lo.min(d), hi.max(d))
    });
    Some(hi - lo)
}

impl Physics {
    /// Whether a sphere at `center` overlaps any collider.
    pub fn overlaps_sphere(&mut self, center: DVec3, radius: f64) -> bool {
        self.overlaps(
            Pose::from_translation(self.local(center)),
            &Ball::new(radius),
        )
    }

    /// Whether upright clearance at `feet` overlaps world geometry.
    /// Clearance wider than its height uses a cylinder, preserving the feet plane.
    pub fn overlaps_capsule(&mut self, capsule: Capsule, feet: DVec3) -> bool {
        if capsule.height < 2.0 * capsule.radius {
            let shape = SharedShape::cylinder(capsule.height / 2.0, capsule.radius);
            return self.overlaps(
                Pose::from_translation(self.local(capsule.center(feet))),
                &*shape,
            );
        }
        let shape = rapier3d_f64::geometry::Capsule::new_y(capsule.half_height(), capsule.radius);
        self.overlaps(
            Pose::from_translation(self.local(capsule.center(feet))),
            &shape,
        )
    }

    fn overlaps(&mut self, pos: Pose, shape: &dyn Shape) -> bool {
        self.sync();
        let query = self.queries(world_only());
        query.intersect_shape(pos, shape).next().is_some()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn saved_dimensions_reject_invalid_values() {
        for value in ["-1.0", "0.0", "NaN", "inf"] {
            for field in ["radius", "height"] {
                let (radius, height) = if field == "radius" {
                    (value, "0.8")
                } else {
                    ("0.3", value)
                };
                let text = format!("(radius:{radius},height:{height})");
                let err = ron::from_str::<Capsule>(&text).unwrap_err().to_string();
                assert!(err.contains("positive and finite"), "{err}");
                let text = format!("(radius:{radius},height:{height},bottom:0.0)");
                let err = ron::from_str::<CreatureEnvelope>(&text)
                    .unwrap_err()
                    .to_string();
                assert!(err.contains("positive and finite"), "{err}");
            }
        }
        let err = ron::from_str::<CreatureEnvelope>("(radius:1.0,height:0.8,bottom:NaN)")
            .unwrap_err()
            .to_string();
        assert!(err.contains("bottom must be finite"), "{err}");
        let creature =
            CreatureEnvelope::from_bounds(DVec3::new(-0.3, 0.0, -1.0), DVec3::new(0.3, 0.8, 1.0))
                .unwrap();
        let walker = Walker::new_creature(creature, DVec3::ZERO, 0.0, 100.0);
        let text = ron::to_string(&walker).unwrap();
        assert_eq!(ron::from_str::<Walker>(&text).unwrap(), walker);
        let invalid = text.replace("height:0.8", "height:-0.8");
        assert_ne!(invalid, text);
        assert!(
            ron::from_str::<Walker>(&invalid)
                .unwrap_err()
                .to_string()
                .contains("positive and finite")
        );
    }

    #[test]
    fn wide_clearance_does_not_overlap_below_its_feet() {
        let mut p = room();
        let clearance = Capsule {
            radius: 1.0,
            height: 0.6,
        };
        assert!(!p.overlaps_capsule(clearance, DVec3::Y * 0.02));
        assert!(p.overlaps_capsule(clearance, DVec3::Y * -0.02));
    }

    /// A 10 m floor with a wall at x = 2.
    fn room() -> Physics {
        let mut p = Physics::new();
        p.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::IDENTITY,
            DVec3::new(5.0, 0.1, 5.0),
        );
        p.add_box(
            DVec3::new(2.2, 1.5, 0.0),
            DQuat::IDENTITY,
            DVec3::new(0.2, 1.5, 5.0),
        );
        p
    }

    const PLAYER: Capsule = Capsule {
        radius: 0.3,
        height: 1.8,
    };

    #[test]
    fn walking_into_a_wall_stops_at_it() {
        let mut p = room();
        let mut feet = DVec3::ZERO;
        for _ in 0..120 {
            feet = p
                .move_character(PLAYER, feet, DVec3::new(0.1, 0.0, 0.0))
                .feet;
        }
        // The wall's face is at x = 2.0; the capsule's surface stops just short.
        assert!(
            feet.x < 2.0 - PLAYER.radius + 0.05 && feet.x > 1.5,
            "{feet}"
        );
    }

    #[test]
    fn falling_lands_on_the_floor_and_is_grounded() {
        let mut p = room();
        let mut c = Character::new(PLAYER, DVec3::new(0.0, 1.0, 0.0));
        for _ in 0..60 {
            c.step(&mut p, DVec3::ZERO);
        }
        assert!(c.feet.y.abs() < 0.05, "{}", c.feet);
        assert!(c.grounded);
    }

    #[test]
    fn steps_up_ledges_up_to_25_cm() {
        // (ledge height, climbs it)
        let cases = [
            (0.1, true),
            (0.2, true),
            (0.24, true),
            (0.3, false),
            (0.4, false),
            (1.0, false),
        ];
        for (h, climbs) in cases {
            let mut p = room();
            p.add_box(
                DVec3::new(0.0, h / 2.0, -2.0),
                DQuat::IDENTITY,
                DVec3::new(1.0, h / 2.0, 1.0),
            );
            let mut c = Character::new(PLAYER, DVec3::new(0.0, 0.5, 0.0));
            for _ in 0..50 {
                c.step(&mut p, DVec3::new(0.0, 0.0, -0.04));
            }
            let on_top = (c.feet.y - h).abs() < 0.05 && c.feet.z < -1.2;
            assert_eq!(on_top, climbs, "ledge {h}: {}", c.feet);
            assert!(c.grounded, "ledge {h}");
        }
    }

    #[test]
    fn walks_off_ledges_and_falls() {
        let mut p = room();
        p.add_box(
            DVec3::new(0.0, 1.0, 0.0),
            DQuat::IDENTITY,
            DVec3::new(1.0, 1.0, 1.0),
        );
        let mut c = Character::new(PLAYER, DVec3::new(0.0, 2.0, 0.0));
        for _ in 0..90 {
            c.step(&mut p, DVec3::new(0.0, 0.0, -0.04));
        }
        assert!(c.feet.y.abs() < 0.05 && c.grounded, "{}", c.feet);
    }

    #[test]
    fn sphere_casts_report_the_first_hit() {
        let mut p = room();
        let hit = p.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(4.0, 1.0, 0.0), 0.2);
        // The sphere touches the wall face at x = 2.0 when its centre is at 1.8: 45% of the way.
        let t = hit.expect("hits the wall");
        assert!((t - 0.45).abs() < 1e-3, "{t}");
        assert!(
            p.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, 3.0), 0.2)
                .is_none()
        );
    }

    #[test]
    fn casts_moving_away_from_or_along_a_wall_are_clear() {
        let mut p = room();
        // Touching the wall face (x = 2.0) and moving away.
        let touching = DVec3::new(1.8, 1.0, 0.0);
        let away = p.sphere_cast(touching, touching - DVec3::new(2.0, 0.0, 0.0), 0.2);
        assert_eq!(away, None);
        let into = p.sphere_cast(touching, touching + DVec3::new(1.0, 0.0, 0.0), 0.2);
        assert!(into.is_some_and(|t| t < 1e-3), "{into:?}");
        // A centimetre off it and moving along it.
        let near = DVec3::new(1.79, 1.0, 0.0);
        let along = p.sphere_cast(near, near + DVec3::new(0.0, 0.0, 3.0), 0.2);
        assert_eq!(along, None);
    }

    #[test]
    fn hulls_collide_and_flat_ones_are_rounded_out() {
        let mut p = room();
        // A 1 m octahedron at the origin, turned and moved to (0, 0.5, -2).
        let points = [
            DVec3::X,
            DVec3::NEG_X,
            DVec3::Y,
            DVec3::NEG_Y,
            DVec3::Z,
            DVec3::NEG_Z,
        ]
        .map(|v| v * 0.5);
        let rot = DQuat::from_rotation_y(0.3);
        p.add_hull(DVec3::new(0.0, 0.5, -2.0), rot, &points)
            .expect("solid hull");
        assert!(p.overlaps_sphere(DVec3::new(0.0, 0.5, -2.0), 0.1));
        assert!(!p.overlaps_sphere(DVec3::new(0.0, 0.5, -2.7), 0.1));
        let hit = p.sphere_cast(DVec3::new(0.0, 0.5, 0.0), DVec3::new(0.0, 0.5, -4.0), 0.1);
        // Turned, the hull meets the ray with a face, a little behind where the
        // unturned vertex would be (1.4 m along) and well before the centre.
        let along = hit.expect("the cast hits the hull") * 4.0;
        assert!(along > 1.4 && along < 1.6, "{along}");
        // A slab hull 4 m wide across the room, its front face at z = -1.75.
        let mut p2 = room();
        let mut slab = Vec::new();
        for x in [-2.0, 2.0] {
            for y in [0.0, 2.0] {
                for z in [-2.25, -1.75] {
                    slab.push(DVec3::new(x, y, z));
                }
            }
        }
        p2.add_hull(DVec3::ZERO, DQuat::IDENTITY, &slab)
            .expect("solid slab");
        let mut c = Character::new(PLAYER, DVec3::ZERO);
        for _ in 0..120 {
            c.step(&mut p2, DVec3::new(0.0, 0.0, -0.05));
        }
        assert!(
            !p2.overlaps_capsule(PLAYER, c.feet + DVec3::Y * 0.01),
            "{}",
            c.feet
        );
        let stop = -1.75 + PLAYER.radius;
        assert!(
            (c.feet.z - stop).abs() < 0.05,
            "stopped at the slab: {}",
            c.feet
        );
        // A flat square standing across the room collides as a thin slab.
        let mut p3 = room();
        let square = [
            DVec3::new(-2.0, 0.0, -1.0),
            DVec3::new(2.0, 0.0, -1.0),
            DVec3::new(2.0, 2.0, -1.0),
            DVec3::new(-2.0, 2.0, -1.0),
        ];
        p3.add_hull(DVec3::ZERO, DQuat::IDENTITY, &square)
            .expect("a flat square is rounded out");
        let mut c = Character::new(PLAYER, DVec3::ZERO);
        for _ in 0..120 {
            c.step(&mut p3, DVec3::new(0.0, 0.0, -0.1));
        }
        assert!(c.feet.z > -1.0, "walked through a flat part: {}", c.feet);
        let hit = p3.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, -2.0), 0.1);
        assert!(hit.is_some(), "a cast passed through a flat part");
        let line = [DVec3::ZERO, DVec3::X, DVec3::X * 2.0];
        assert!(matches!(
            p3.add_hull(DVec3::ZERO, DQuat::IDENTITY, &line),
            Err(PhysicsError::Hull(3))
        ));
    }

    #[test]
    fn thin_walls_stop_characters_and_casts() {
        let mut p = room();
        // A 4 cm wall across the room at z = -1.
        p.add_box(
            DVec3::new(0.0, 1.0, -1.0),
            DQuat::IDENTITY,
            DVec3::new(2.0, 1.0, 0.02),
        );
        let mut c = Character::new(PLAYER, DVec3::ZERO);
        for _ in 0..120 {
            // 10 cm a tick: faster than walking.
            c.step(&mut p, DVec3::new(0.0, 0.0, -0.1));
        }
        assert!(c.feet.z > -1.0 + 0.02, "{}", c.feet);
        let hit = p.sphere_cast(DVec3::new(0.0, 1.0, 0.0), DVec3::new(0.0, 1.0, -3.0), 0.2);
        assert!(hit.is_some_and(|t| t < 1.0 / 3.0), "{hit:?}");
    }

    #[test]
    fn walking_on_flat_ground_keeps_the_feet_level() {
        let mut p = room();
        let mut c = Character::new(PLAYER, DVec3::ZERO);
        for i in 0..200 {
            let a = f64::from(i) * 0.05;
            c.step(
                &mut p,
                DVec3::new(glam_cos(a) * 0.06, 0.0, glam_sin(a) * 0.06),
            );
            assert!(c.feet.y.abs() < 0.025, "tick {i}: {}", c.feet);
        }
    }

    #[test]
    fn overlap_queries() {
        let mut p = room();
        // The wall's face is at x = 2.0.
        assert!(p.overlaps_sphere(DVec3::new(1.85, 1.0, 0.0), 0.2));
        assert!(!p.overlaps_sphere(DVec3::new(1.75, 1.0, 0.0), 0.2));
        assert!(p.overlaps_capsule(PLAYER, DVec3::new(1.8, 0.1, 0.0)));
        assert!(!p.overlaps_capsule(PLAYER, DVec3::new(1.0, 0.1, 0.0)));
        // Into the floor.
        assert!(p.overlaps_capsule(PLAYER, DVec3::new(1.0, -0.1, 0.0)));
    }

    #[test]
    fn results_are_repeatable() {
        let run = || {
            let mut p = room();
            let mut c = Character::new(PLAYER, DVec3::new(0.3, 0.5, 0.2));
            for i in 0..200 {
                let a = f64::from(i) * 0.1;
                c.step(
                    &mut p,
                    DVec3::new(glam_cos(a) * 0.08, 0.0, glam_sin(a) * 0.08),
                );
            }
            c
        };
        assert_eq!(run(), run());
    }

    fn glam_sin(a: f64) -> f64 {
        DQuat::from_rotation_z(a).z * 2.0 * DQuat::from_rotation_z(a).w
    }

    fn glam_cos(a: f64) -> f64 {
        let q = DQuat::from_rotation_z(a);
        q.w * q.w - q.z * q.z
    }

    #[test]
    fn model_colliders_are_placed_turned_and_scaled() {
        use std::f64::consts::FRAC_PI_2;

        use glam::{Quat, Vec3};

        let probe = Capsule {
            radius: 0.05,
            height: 0.2,
        };
        // A unit box 1 m along +x, and a unit cube hull at the origin.
        let colliders = [
            Collider::Box {
                center: Vec3::X,
                rot: Quat::IDENTITY,
                half: Vec3::splat(0.5),
            },
            Collider::Hull {
                points: [-0.5f32, 0.5]
                    .iter()
                    .flat_map(|&x| [-0.5f32, 0.5].map(|y| (x, y)))
                    .flat_map(|(x, y)| [-0.5f32, 0.5].map(|z| Vec3::new(x, y, z)))
                    .collect(),
            },
        ];
        let mut p = Physics::new();
        // A quarter turn left turns +x into -z; doubled, the box is centred
        // 2 m along -z from the placement, 1 m across, and the hull is 1 m across.
        let at = DVec3::new(10.0, 5.0, 0.0);
        p.add_colliders(&colliders, at, DQuat::from_rotation_y(FRAC_PI_2), 2.0)
            .expect("colliders");
        let cases = [
            ("box centre", DVec3::new(10.0, 4.9, -2.0), true),
            (
                "inside the doubled box",
                DVec3::new(10.85, 4.9, -2.85),
                true,
            ),
            (
                "outside the doubled box",
                DVec3::new(11.1, 4.9, -2.0),
                false,
            ),
            (
                "where the box would be unturned",
                DVec3::new(12.0, 4.9, 0.0),
                false,
            ),
            (
                "where the box would be turned the other way",
                DVec3::new(10.0, 4.9, 2.0),
                false,
            ),
            (
                "inside the doubled hull",
                DVec3::new(10.85, 4.9, 0.85),
                true,
            ),
            (
                "outside the doubled hull",
                DVec3::new(11.1, 4.9, 0.0),
                false,
            ),
        ];
        for (name, feet, want) in cases {
            assert_eq!(p.overlaps_capsule(probe, feet), want, "{name} at {feet}");
        }
        for scale in [0.0, -1.0, f64::NAN, f64::INFINITY] {
            let err = p.add_colliders(&colliders, at, DQuat::IDENTITY, scale);
            assert!(matches!(err, Err(PhysicsError::Scale(_))), "scale {scale}");
        }
    }
}
