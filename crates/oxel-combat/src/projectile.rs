//! Fixed-tick ballistic projectiles and held weapon draws.

use crate::Damages;
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{Dump, DumpError, EntityKey, Sim, TICK_DT};
use serde::{Deserialize, Serialize};

use oxel_physics::{Hit, HitFilter, Physics, Probe, Target};

/// A projectile's damage and an opaque identifier interpreted by the game.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Payload {
    /// Health taken by the default hit response.
    pub amount: u32,
    /// Game-defined damage kind or payload identifier.
    pub tag: u64,
}

/// Flight or a persistent world impact pose.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub enum ProjectileState {
    /// Moving and eligible for collisions.
    Flying,
    /// Stationary; position and orientation remain unchanged indefinitely.
    Stuck,
    /// Hit a character or exhausted its lifetime; remove after reading events.
    Finished,
}

/// A ballistic projectile component. Its model's forward axis is -Z.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Projectile {
    /// Centre in world metres.
    pub position: DVec3,
    /// World metres per second.
    pub velocity: DVec3,
    /// Multiplier of gravity (9.81 m/s² down).
    pub gravity_scale: f64,
    /// Linear drag rate per second, clamped to stop rather than reverse.
    pub drag: f64,
    /// Swept sphere radius in metres; zero selects a ray.
    pub radius: f64,
    /// Character excluded from casts and credited with damage.
    pub source: Option<EntityKey>,
    /// Flight ticks left. Stuck projectiles do not age.
    pub lifetime: u32,
    /// Game-defined damage.
    pub payload: Payload,
    /// Current flight state.
    pub state: ProjectileState,
    /// World orientation, retained on impact.
    pub orientation: DQuat,
}

/// One impact, returned before default response removes character hits.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ProjectileHit {
    /// Projectile identity.
    pub projectile: EntityKey,
    /// Target, surface point and normal.
    pub hit: Hit,
    /// Speed at impact in metres per second.
    pub speed: f64,
    /// Unit velocity at impact.
    pub direction: DVec3,
    /// Damage kind and amount for custom responses.
    pub payload: Payload,
}

impl Projectile {
    /// Launches with ordinary gravity, no drag and a ray-sized tip.
    pub fn new(position: DVec3, velocity: DVec3, lifetime: u32, payload: Payload) -> Self {
        Self {
            position,
            velocity,
            lifetime,
            payload,
            gravity_scale: 1.0,
            drag: 0.0,
            radius: 0.0,
            source: None,
            state: ProjectileState::Flying,
            orientation: orientation(velocity),
        }
    }

    /// Advances one 60 Hz tick, sweeping the whole displacement. Constant
    /// acceleration uses the analytic displacement; drag damps the initial
    /// velocity once per tick. Impact velocity is evaluated at time of impact.
    /// Returns the first impact; the game may override the resulting state.
    pub fn step(&mut self, physics: &mut Physics, key: EntityKey) -> Option<ProjectileHit> {
        if self.state != ProjectileState::Flying {
            return None;
        }
        if self.lifetime == 0 {
            self.state = ProjectileState::Finished;
            return None;
        }
        self.lifetime -= 1;
        let velocity = self.velocity * (1.0 - self.drag.max(0.0) * TICK_DT).max(0.0);
        let acceleration = DVec3::new(0.0, -9.81 * self.gravity_scale, 0.0);
        let delta = velocity * TICK_DT + acceleration * (0.5 * TICK_DT * TICK_DT);
        let end = self.position + delta;
        let filter = HitFilter {
            exclude: self.source,
            ..HitFilter::ALL
        };
        let hit = if self.radius > 0.0 {
            physics.shape_cast(Probe::Sphere(self.radius), self.position, end, filter)
        } else {
            physics.ray_cast(self.position, delta, delta.length(), filter)
        };
        if let Some(hit) = hit {
            let fraction = if delta.length() > 0.0 {
                (hit.distance / delta.length()).clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.position += delta * fraction;
            self.velocity = velocity + acceleration * (TICK_DT * fraction);
            self.orientation = orientation(self.velocity);
            self.state = match hit.target {
                Target::World => ProjectileState::Stuck,
                Target::Character(_) => ProjectileState::Finished,
            };
            return Some(ProjectileHit {
                projectile: key,
                hit,
                speed: self.velocity.length(),
                direction: self.velocity.normalize_or_zero(),
                payload: self.payload,
            });
        }
        self.position = end;
        self.velocity = velocity + acceleration * TICK_DT;
        self.orientation = orientation(self.velocity);
        if self.lifetime == 0 {
            self.state = ProjectileState::Finished;
        }
        None
    }
}

fn orientation(velocity: DVec3) -> DQuat {
    let direction = velocity.normalize_or_zero();
    if direction == DVec3::ZERO {
        DQuat::IDENTITY
    } else {
        DQuat::from_rotation_arc(DVec3::NEG_Z, direction)
    }
}

/// Steps components in ascending projectile key order, queues character
/// damage and despawns finished projectiles. Events follow that same order.
/// `Damages::apply` subsequently sorts by target, source, then this push order.
/// Games needing another impact response can call [`Projectile::step`] instead.
pub fn step_projectiles(
    sim: &mut Sim,
    physics: &mut Physics,
    damages: &mut Damages,
) -> Vec<ProjectileHit> {
    let keys: Vec<_> = sim.keys().collect();
    let mut events = Vec::new();
    for key in keys {
        let Some(entity) = sim.entity(key) else {
            continue;
        };
        let finished = {
            let Ok(mut projectile) = sim.world.get::<&mut Projectile>(entity) else {
                continue;
            };
            if let Some(event) = projectile.step(physics, key) {
                if let Target::Character(target) = event.hit.target {
                    damages.push(target, projectile.source, projectile.payload.amount);
                }
                events.push(event);
            }
            projectile.state == ProjectileState::Finished
        };
        if finished {
            sim.despawn(key);
        }
    }
    events
}

/// Adds flight and stuck poses to deterministic dumps.
///
/// # Errors
/// Returns a dump serialization error if a component cannot be encoded.
pub fn dump_projectiles(sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
    out.component::<Projectile>(sim, "Projectile")
}

/// A held weapon's draw. Speed rises linearly from a tap to full draw.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Draw {
    /// Ticks held so far.
    pub held: u32,
    /// Ticks to reach maximum speed; zero means immediately full.
    pub full: u32,
    /// Speed at a tap, in metres per second.
    pub minimum: f64,
    /// Speed at full draw, in metres per second.
    pub maximum: f64,
}

impl Draw {
    /// Begins an undrawn weapon.
    pub fn new(full: u32, minimum: f64, maximum: f64) -> Self {
        Self {
            held: 0,
            full,
            minimum,
            maximum,
        }
    }
    /// Holds for another tick, saturating at full draw.
    pub fn hold(&mut self) {
        self.held = self.held.saturating_add(1).min(self.full);
    }
    /// Cancels the draw without firing.
    pub fn cancel(&mut self) {
        self.held = 0;
    }
    /// Current launch speed. A one-tick tap receives exactly minimum speed.
    pub fn speed(&self) -> f64 {
        let t = if self.full <= 1 {
            1.0
        } else {
            f64::from(self.held.saturating_sub(1).min(self.full - 1)) / f64::from(self.full - 1)
        };
        self.minimum + (self.maximum - self.minimum) * t
    }
    /// Returns world launch position and velocity, then cancels the draw.
    /// `aim` rotates -Z into the aim direction (for example the camera rig's
    /// yaw and pitch); `offset` is a hand or eye offset in that frame.
    pub fn release(&mut self, origin: DVec3, aim: DQuat, offset: DVec3) -> (DVec3, DVec3) {
        let result = (origin + aim * offset, aim * DVec3::NEG_Z * self.speed());
        self.cancel();
        result
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Health;
    use oxel_core::{GameState, Registry, SaveKind, save};
    use oxel_physics::Capsule;

    fn arrow() -> Projectile {
        Projectile::new(
            DVec3::new(0.0, 2.0, 0.0),
            DVec3::new(0.0, 0.0, -60.0),
            600,
            Payload { amount: 7, tag: 42 },
        )
    }

    #[test]
    fn analytic_arc_at_every_fixed_tick() {
        let mut p = arrow();
        let mut physics = Physics::new();
        for tick in 1..=120 {
            assert!(p.step(&mut physics, EntityKey(1)).is_none());
            let t = f64::from(tick) * TICK_DT;
            let want = DVec3::new(0.0, 2.0 - 0.5 * 9.81 * t * t, -60.0 * t);
            assert!((p.position - want).length() < 0.01);
        }
    }

    fn wall() -> Physics {
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(0.0, 2.0, -0.5),
            DQuat::IDENTITY,
            DVec3::new(2.0, 2.0, 0.025),
        );
        physics
    }

    #[test]
    fn fast_ray_and_sphere_hit_thin_wall_and_stay_stuck() {
        for radius in [0.0, 0.03] {
            let mut p = arrow();
            p.radius = radius;
            let event = p.step(&mut wall(), EntityKey(1)).unwrap();
            assert_eq!(event.hit.target, Target::World);
            assert!((event.hit.point.z + 0.475).abs() < 1e-6);
            assert!(event.hit.normal.z > 0.99);
            assert!(event.speed >= 60.0);
            assert!((p.orientation * DVec3::NEG_Z - event.direction).length() < 1e-12);
            assert_eq!(event.payload.tag, 42);
            assert_eq!(p.state, ProjectileState::Stuck);
            let stuck = p.clone();
            for _ in 0..700 {
                assert!(p.step(&mut wall(), EntityKey(1)).is_none());
            }
            assert_eq!(p, stuck);
        }
    }

    #[test]
    fn excludes_source_and_damage_uses_projectile_key_within_source() {
        let mut sim = Sim::new(0);
        let (_, source) = sim.spawn((Health::new(100),));
        let (_, target) = sim.spawn((Health::new(10),));
        let mut physics = Physics::new();
        let capsule = Capsule {
            radius: 0.3,
            height: 2.5,
        };
        physics.set_hit_capsule(source, capsule, DVec3::ZERO);
        physics.set_hit_capsule(target, capsule, DVec3::new(0.0, 0.0, -0.7));
        let mut p = arrow();
        p.source = Some(source);
        let (first_entity, first) = sim.spawn((p.clone(),));
        p.payload.amount = 9;
        let (_, second) = sim.spawn((p.clone(),));
        // Move the lower key to a later archetype, defeating query order.
        sim.world.insert_one(first_entity, 1u8).unwrap();
        let mut damages = Damages::new();
        let hits = step_projectiles(&mut sim, &mut physics, &mut damages);
        assert_eq!(
            hits.iter().map(|h| h.projectile).collect::<Vec<_>>(),
            [first, second]
        );
        assert!(
            hits.iter()
                .all(|h| h.hit.target == Target::Character(target))
        );
        assert!(sim.entity(first).is_none() && sim.entity(second).is_none());
        damages.apply(&mut sim);
        assert_eq!(
            damages
                .dealt()
                .iter()
                .map(|d| (d.seq, d.taken, d.left))
                .collect::<Vec<_>>(),
            [(0, 7, 3), (1, 3, 0)]
        );
        assert_eq!(
            sim.world
                .get::<&Health>(sim.entity(source).unwrap())
                .unwrap()
                .current,
            100
        );
    }

    fn dump(sim: &Sim) -> String {
        let mut out = Dump::new(sim);
        dump_projectiles(sim, &mut out).unwrap();
        out.finish()
    }

    #[test]
    fn save_midflight_and_stuck_replays_identical_dumps() {
        let mut sim = Sim::new(19);
        let mut p = arrow();
        p.velocity.z = -3.0;
        sim.spawn((p,));
        let mut registry = Registry::engine();
        crate::register(&mut registry);
        let kind = SaveKind {
            game: "projectiles",
            version: 1,
        };
        let mut physics = wall();
        for _ in 0..3 {
            step_projectiles(&mut sim, &mut physics, &mut Damages::new());
        }
        for _ in 0..2 {
            let text = save::write(kind, &registry, &sim, &[], GameState::default()).unwrap();
            let mut loaded = save::restore(save::read(&text, kind).unwrap(), &registry)
                .unwrap()
                .sim;
            assert_eq!(dump(&sim), dump(&loaded));
            for _ in 0..20 {
                step_projectiles(&mut sim, &mut physics, &mut Damages::new());
                step_projectiles(&mut loaded, &mut wall(), &mut Damages::new());
                assert_eq!(dump(&sim), dump(&loaded));
            }
            assert!(dump(&sim).contains("Stuck"));
        }
    }

    #[test]
    fn draw_tap_full_monotone_cancel_and_launch_frame() {
        let mut draw = Draw::new(60, 3.0, 30.0);
        draw.hold();
        assert_eq!(draw.speed(), 3.0);
        let mut previous = draw.speed();
        for _ in 1..80 {
            draw.hold();
            assert!(draw.speed() >= previous && draw.speed() <= 30.0);
            previous = draw.speed();
        }
        assert_eq!(draw.speed(), 30.0);
        let aim = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        let (position, velocity) = draw.release(DVec3::Y, aim, DVec3::NEG_Z);
        assert!((position - DVec3::new(-1.0, 1.0, 0.0)).length() < 1e-12);
        assert!((velocity - DVec3::new(-30.0, 0.0, 0.0)).length() < 1e-12);
        assert_eq!(draw.held, 0);
        draw.hold();
        draw.cancel();
        assert_eq!(draw.held, 0);
    }

    #[test]
    fn flight_lifetime_expires_and_drag_slows_without_reversing() {
        let mut p = arrow();
        p.gravity_scale = 0.0;
        p.drag = 30.0;
        p.lifetime = 2;
        p.step(&mut Physics::new(), EntityKey(1));
        assert_eq!(p.velocity.z, -30.0);
        p.step(&mut Physics::new(), EntityKey(1));
        assert_eq!(p.state, ProjectileState::Finished);
        let mut sim = Sim::new(0);
        let (_, key) = sim.spawn((p,));
        step_projectiles(&mut sim, &mut Physics::new(), &mut Damages::new());
        assert!(sim.entity(key).is_none());
    }
}
