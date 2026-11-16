//! The island: the demo's playable generated world (`oxel-demo play
//! --island`). She starts on a beach of the generator's small test world
//! (about 4 km across), looking out to sea, and can walk, swim and climb
//! the slopes her gaits allow, while the clock runs a day in 24 minutes
//! (Hasten runs it fast). Terrain chunks stream in around her with their
//! colliders and water (SPEC 5.19).
//!
//! The world is generated once per process and shared: the simulation
//! streams from the same `Arc<World>` that the client's terrain hook hands
//! to the renderer ([`prepare`], [`world`]).

use std::path::Path;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, OnceLock};

use anyhow::Context;
use oxel_asset::ModelId;
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::snapshot::Sky;
use oxel_core::{
    AnimState, BodyView, CameraState, ChunkCoord, ChunkSource, ChunkView, Clip, Dump, DumpError,
    EntityKey, Environment, Game, InputFrame, Instance, InstanceFlags, Sim, Skinned, Snapshot,
    SoundEvent, TICK_DT, Tick, Water, libm,
};
use oxel_physics::{Gaits, Heightfield, Physics, Stride, Stroke, Swimmer, Swims, WaterMode};
use oxel_terrain::stream::water;
use oxel_terrain::{
    COLLISION_RADIUS, CellKind, Recipe, TerrainChunk, TerrainError, TerrainSource, World,
    required_around,
};
use serde::Serialize;

use crate::{
    ANIM_FADE, ASSETS, Act, BODY, Clock, LOOK_PER_COUNT, STRIDE, TURN_SPEED, assets, gait_anim,
    outfit, sound,
};

/// The island's recipe: the generator's small test world.
pub const RECIPE: &str = include_str!("../../../crates/oxel-terrain/recipes/small.ron");

/// How far inland of the beach she starts, in metres.
const INLAND: f64 = 10.0;

static WORLD: OnceLock<Arc<World>> = OnceLock::new();
static GENERATED: AtomicU32 = AtomicU32::new(0);

/// The island's recipe, parsed.
///
/// # Panics
///
/// If the committed recipe doesn't parse, which its test rules out.
pub fn recipe() -> Recipe {
    Recipe::parse(RECIPE).expect("the island's recipe is valid")
}

/// The island, generating or loading it first through the grid cache in
/// `cache` on up to `threads` threads if no one has yet. Every later call,
/// and [`world`], returns the same `Arc`.
///
/// # Errors
///
/// A cache that can't be written, and the generator's errors.
pub fn prepare(cache: Option<&Path>, threads: usize) -> Result<&'static Arc<World>, TerrainError> {
    if let Some(w) = WORLD.get() {
        return Ok(w);
    }
    let recipe = recipe();
    let world = match cache {
        Some(dir) => World::load_or_generate(&recipe, dir, threads)?.0,
        None => World::try_generate(&recipe, threads)?,
    };
    Ok(WORLD.get_or_init(|| {
        GENERATED.fetch_add(1, Ordering::SeqCst);
        Arc::new(world)
    }))
}

/// The island: the one [`prepare`] made, or generated now without a cache.
///
/// # Panics
///
/// If the committed recipe fails to generate, which its test rules out.
pub fn world() -> &'static Arc<World> {
    prepare(None, oxel_terrain::default_threads()).expect("the island generates")
}

/// How many worlds this process has kept: at most one, however many runs
/// and renderers share it.
pub fn generations() -> u32 {
    GENERATED.load(Ordering::SeqCst)
}

/// Where she starts and which way the sea lies: the dry sand a little
/// above the sea nearest the island's highest ground (away from the
/// volcano), stepped [`INLAND`] metres back from the nearest sea cell, and
/// the yaw that faces that cell. Picked from the global grid by fixed
/// rules, so it follows the recipe.
///
/// # Panics
///
/// If the island has no beach or sea, which the recipe's test rules out.
pub fn start(world: &World) -> (DVec3, f64) {
    let sea = world.recipe.sea_level_m;
    let centre = |i: usize| {
        let (x, z) = world.cell_centre(i);
        [x, z]
    };
    let dist = |a: [f64; 2], b: [f64; 2]| {
        let (dx, dz) = (a[0] - b[0], a[1] - b[1]);
        (dx * dx + dz * dz).sqrt()
    };
    let volcano = world
        .recipe
        .volcano
        .as_ref()
        .map(|v| (v.centre, v.radius_m));
    let land = |i: usize| world.kind[i] == CellKind::Land;
    let cells = 0..world.height.len();
    let ridge = cells
        .clone()
        .filter(|&i| land(i))
        .filter(|&i| volcano.is_none_or(|((x, z), r)| dist(centre(i), [x, z]) > r * 1.2))
        .max_by(|&a, &b| world.height[a].total_cmp(&world.height[b]).then(b.cmp(&a)))
        .map(centre)
        .expect("the island has high ground");
    let nearest = |to: [f64; 2], keep: &dyn Fn(usize) -> bool| {
        cells
            .clone()
            .filter(|&i| keep(i))
            .min_by(|&a, &b| {
                dist(centre(a), to)
                    .total_cmp(&dist(centre(b), to))
                    .then(a.cmp(&b))
            })
            .map(centre)
    };
    let beach = nearest(ridge, &|i| {
        let h = f64::from(world.height[i]);
        land(i) && h > sea + 1.0 && h < sea + 4.0 && world.river_width[i] == 0.0
    })
    .expect("the island has a beach");
    let ocean =
        nearest(beach, &|i| world.kind[i] == CellKind::Ocean).expect("the island has a sea");
    let (dx, dz) = (ocean[0] - beach[0], ocean[1] - beach[1]);
    let len = (dx * dx + dz * dz).sqrt();
    let (x, z) = (beach[0] - dx / len * INLAND, beach[1] - dz / len * INLAND);
    let feet = DVec3::new(x, world.height_at(x, z) + 0.05, z);
    (feet, libm::atan2(-dx, -dz))
}

/// She, on the island: a walker who swims, and the clip she plays.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Islander {
    /// Her body, camera rig and water state.
    pub swimmer: Swimmer,
    /// The clip her body plays for her gait, fading from the last one.
    pub anim: AnimState,
    /// Optional eased foot contacts, omitted on flat terrain.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub ground: Option<oxel_core::anim_state::GroundPose>,
}

/// The island game.
pub struct Island {
    world: Arc<World>,
    physics: Physics,
    player: EntityKey,
    camera: CameraState,
    clock: Clock,
    environment: Environment,
    /// The water of the chunks around her.
    water: Water,
    water_scene: Arc<oxel_core::water::WaterScene>,
    /// Whether her feet were in water after the last tick.
    wet: bool,
    /// Metres walked on the ground since the last footstep.
    stride: f64,
    /// The sounds the last tick started, for its snapshot.
    sounds: Vec<SoundEvent>,
    grounding: oxel_core::anim_state::GroundingPolicy,
}

impl Island {
    /// Adds a scripted walker for slope demonstrations and simulation profiling.
    /// It walks forward with a standing start, pause and restart.
    pub fn add_walker(&mut self, sim: &mut Sim, feet: DVec3, yaw: f64) -> EntityKey {
        let walker = oxel_physics::Walker::new(BODY, feet, yaw, 0.0, Gaits::default().stamina);
        sim.spawn((Islander {
            swimmer: Swimmer::new(walker, &Swims::default()),
            anim: AnimState::new(Clip::new(assets::anim::IDLE, sim.tick)),
            ground: None,
        },))
            .1
    }

    /// Grounding selection and deterministic work budget used by the island.
    pub fn grounding_policy(&mut self) -> &mut oxel_core::anim_state::GroundingPolicy {
        &mut self.grounding
    }

    fn step_walkers(&mut self, sim: &mut Sim) -> anyhow::Result<()> {
        let order = self.grounding.order();
        let mut walkers: Vec<_> = sim
            .world
            .query::<(&EntityKey, &Islander)>()
            .iter()
            .filter(|(key, _)| **key != self.player)
            .map(|(key, her)| (*key, *her))
            .collect();
        walkers.sort_by_key(|(key, _)| {
            (
                order.iter().position(|k| k == key).unwrap_or(usize::MAX),
                *key,
            )
        });
        for (key, mut her) in walkers {
            let walking = sim.tick.0 >= 60 && !(120..150).contains(&sim.tick.0);
            her.swimmer.walker.step(
                &mut self.physics,
                &Stride {
                    forward: walking,
                    walk_held: true,
                    ..Stride::default()
                },
                &Gaits::default(),
                TURN_SPEED * TICK_DT,
            );
            let anim = if walking {
                assets::anim::WALK
            } else {
                assets::anim::IDLE
            };
            if her.anim.current.anim != anim {
                her.anim
                    .play(Clip::new(anim, Tick(sim.tick.0 + 1)), ANIM_FADE);
            }
            let result = her.swimmer.walker.probe_animation_ground_lod(
                &mut self.physics,
                her.ground,
                crate::sole_markers::SOLES,
                oxel_core::anim_state::GroundingRequest {
                    state: her.anim,
                    tick: Tick(sim.tick.0 + 1),
                    scale: 1.0,
                    planned: self.grounding.planned(key),
                    active: true,
                    work_limit: self.grounding.remaining,
                },
            );
            her.ground = result.pose;
            self.grounding.charge(result.work);
            let entity = sim.entity(key).context("a scripted walker is gone")?;
            *sim.world
                .get::<&mut Islander>(entity)
                .context("a scripted walker has no body")? = her;
        }
        Ok(())
    }
    /// The world she walks on: the same `Arc` as [`world`].
    pub fn world(&self) -> &Arc<World> {
        &self.world
    }

    /// The clock.
    pub fn clock(&self) -> Clock {
        self.clock
    }

    /// The water around her.
    pub fn water(&self) -> &Water {
        &self.water
    }

    /// The terrain colliders in the physics world.
    pub fn colliders(&self) -> Vec<ChunkCoord> {
        self.physics.terrain_chunks().collect()
    }

    /// Her, for tests.
    pub fn islander(&self, sim: &Sim) -> Option<Islander> {
        let entity = sim.entity(self.player)?;
        sim.world.get::<&Islander>(entity).ok().map(|p| *p)
    }

    fn feet(&self, sim: &Sim) -> anyhow::Result<DVec3> {
        Ok(self
            .islander(sim)
            .context("she is gone")?
            .swimmer
            .walker
            .body
            .feet)
    }

    /// Matches the colliders and water to the chunks required around `feet`.
    fn follow(&mut self, chunks: &ChunkView<'_, TerrainChunk>, feet: DVec3) -> anyhow::Result<()> {
        let coords = required_around(&[feet], COLLISION_RADIUS);
        self.physics.follow(feet);
        self.physics.sync_terrain(coords.iter().filter_map(|&c| {
            chunks.get(c).map(|t| {
                (
                    c,
                    Heightfield {
                        side: t.chunk.side,
                        heights: &t.chunk.heights,
                    },
                )
            })
        }))?;
        let resident = water(chunks, &coords);
        if resident != self.water {
            self.water = resident;
            self.water_scene = Arc::new(water_scene(self.water.clone()));
        }
        Ok(())
    }

    /// The meadow's ambient light under its sky at the clock's hour, without
    /// fog: the sky's aerial perspective fades the distance.
    fn environment(hour: f64) -> Environment {
        let meadow = &ASSETS.scenes[assets::scene::MEADOW.0 as usize];
        Environment {
            ambient: meadow.ambient,
            fog: None,
            weather: Default::default(),
            sky: meadow.sky.as_ref().map(|s| Sky::at(hour, s)),
        }
    }

    fn step_player(&mut self, sim: &mut Sim, input: &InputFrame<Act>) -> anyhow::Result<()> {
        let entity = sim.entity(self.player).context("she is gone")?;
        let mut her = *sim
            .world
            .get::<&Islander>(entity)
            .context("she has no Islander component")?;
        let before = her.swimmer.walker.body.feet;
        let stroke = Stroke {
            stride: Stride {
                look: [
                    -f64::from(input.look[0]) * LOOK_PER_COUNT,
                    -f64::from(input.look[1]) * LOOK_PER_COUNT,
                ],
                toggle: input.pressed(Act::Camera),
                forward: input.held(Act::Forward),
                back: input.held(Act::Back),
                left: input.held(Act::Left),
                right: input.held(Act::Right),
                sprint_pressed: input.pressed(Act::Sprint),
                sprint_held: input.held(Act::Sprint),
                walk_held: input.held(Act::Walk),
                jump_pressed: input.pressed(Act::Jump),
                jump_held: input.held(Act::Jump),
            },
            ascend: false,
            descend: false,
            dive: false,
        };
        let mode_before = her.swimmer.mode;
        let gaits = Gaits::default();
        let swims = Swims::default();
        self.camera = her.swimmer.step(
            &mut self.physics,
            &self.water,
            &stroke,
            &gaits,
            &swims,
            TURN_SPEED * TICK_DT,
        );
        if matches!(mode_before, WaterMode::Walking | WaterMode::Wading) {
            let yaw = her.swimmer.walker.rig.yaw();
            let forward = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw));
            let right = DVec3::new(libm::cos(yaw), 0.0, -libm::sin(yaw));
            let mut wish = DVec3::ZERO;
            for (held, dir) in [
                (stroke.stride.forward, forward),
                (stroke.stride.back, -forward),
                (stroke.stride.right, right),
                (stroke.stride.left, -right),
            ] {
                if held {
                    wish += dir;
                }
            }
            let speed = match her.swimmer.walker.gait {
                oxel_physics::Gait::Idle => 0.0,
                oxel_physics::Gait::Walk => gaits.walk,
                oxel_physics::Gait::Run => gaits.run,
                oxel_physics::Gait::Sprint => gaits.sprint,
            };
            let scale = if mode_before == WaterMode::Wading {
                swims.wade_scale
            } else {
                1.0
            };
            her.swimmer
                .walker
                .record_grounding_movement(wish.normalize_or_zero() * speed * TICK_DT * scale);
        }
        let anim = crate::walker_anim(&her.swimmer.walker);
        if anim != her.anim.current.anim {
            her.anim
                .play(Clip::new(anim, Tick(sim.tick.0 + 1)), ANIM_FADE);
        }
        if her.swimmer.walker.rig.mode() == oxel_core::CameraMode::ThirdPerson {
            let mut candidates: Vec<_> = sim
                .world
                .query::<(&EntityKey, &Islander)>()
                .iter()
                .map(|(key, her)| (*key, her.swimmer.walker.body.feet))
                .collect();
            for (key, pos) in &mut candidates {
                if *key == self.player {
                    *pos = her.swimmer.walker.body.feet;
                }
            }
            self.grounding
                .begin_tick(self.player, her.swimmer.walker.body.feet, &candidates);
            let result = her.swimmer.walker.probe_animation_ground_lod(
                &mut self.physics,
                her.ground,
                crate::sole_markers::SOLES,
                oxel_core::anim_state::GroundingRequest {
                    state: her.anim,
                    tick: Tick(sim.tick.0 + 1),
                    scale: 1.0,
                    planned: true,
                    active: matches!(her.swimmer.mode, WaterMode::Walking | WaterMode::Wading),
                    work_limit: self.grounding.remaining,
                },
            );
            her.ground = result.pose;
            self.grounding.charge(result.work);
        } else {
            her.ground = None;
            her.swimmer.walker.clear_grounding();
            let candidates: Vec<_> = sim
                .world
                .query::<(&EntityKey, &Islander)>()
                .iter()
                .map(|(key, her)| (*key, her.swimmer.walker.body.feet))
                .collect();
            self.grounding
                .begin_tick(self.player, her.swimmer.walker.body.feet, &candidates);
        }
        *sim.world
            .get::<&mut Islander>(entity)
            .context("she has no Islander component")? = her;
        self.step_sounds(before, &her, sim.tick);
        Ok(())
    }

    /// Footsteps every [`STRIDE`] metres on the ground, and a splash when
    /// her feet enter water.
    fn step_sounds(&mut self, before: DVec3, her: &Islander, tick: Tick) {
        let body = &her.swimmer.walker.body;
        let feet = body.feet;
        let wet = self.water.at(feet).is_some();
        if wet && !self.wet {
            self.sounds.push(SoundEvent::at(sound::SPLASH, feet));
        }
        self.wet = wet;
        if !body.grounded || her.swimmer.mode == WaterMode::Swimming {
            return;
        }
        let moved = feet - before;
        self.stride += (moved.x * moved.x + moved.z * moved.z).sqrt();
        if self.stride < STRIDE {
            return;
        }
        self.stride = (self.stride - STRIDE).min(STRIDE);
        let pitch = if tick.0.is_multiple_of(2) { 1.0 } else { 0.94 };
        let sound = if wet { sound::SPLASH } else { sound::STEP };
        self.sounds.push(SoundEvent {
            sound,
            pos: Some(feet),
            volume: 0.6,
            pitch,
        });
    }
}

impl Game for Island {
    type Action = Act;
    type Chunk = TerrainChunk;

    fn chunk_source() -> Box<dyn ChunkSource<TerrainChunk>> {
        Box::new(TerrainSource::new(Arc::clone(world())))
    }

    fn start_chunks() -> Vec<ChunkCoord> {
        required_around(&[start(world()).0], COLLISION_RADIUS)
    }

    fn new(sim: &mut Sim, chunks: &ChunkView<'_, TerrainChunk>) -> anyhow::Result<Self> {
        let world = Arc::clone(world());
        let (feet, yaw) = start(&world);
        let walker = oxel_physics::Walker::new(BODY, feet, yaw, 0.0, Gaits::default().stamina);
        let (_, player) = sim.spawn((Islander {
            ground: None,
            swimmer: Swimmer::new(walker, &Swims::default()),
            anim: AnimState::new(Clip::new(gait_anim(walker.gait), sim.tick)),
        },));
        let meadow = &ASSETS.scenes[assets::scene::MEADOW.0 as usize];
        let hour = meadow.sky.as_ref().map_or(12.0, |s| s.hour);
        let mut island = Self {
            world,
            physics: Physics::with_floating_origin(),
            player,
            camera: CameraState::default(),
            clock: Clock {
                hour,
                outside: true,
            },
            environment: Self::environment(hour),
            water: Water::new(),
            water_scene: Arc::default(),
            wet: false,
            stride: 0.0,
            sounds: Vec::new(),
            grounding: Default::default(),
        };
        island.follow(chunks, feet)?;
        // Settle her and place the camera before the first snapshot.
        island.step_player(sim, &InputFrame::default())?;
        island.sounds.clear();
        Ok(island)
    }

    fn required_chunks(&self, sim: &Sim, out: &mut Vec<ChunkCoord>) {
        if let Ok(feet) = self.feet(sim) {
            out.extend(required_around(&[feet], COLLISION_RADIUS));
        }
    }

    fn tick(
        &mut self,
        sim: &mut Sim,
        chunks: &ChunkView<'_, TerrainChunk>,
        input: &InputFrame<Act>,
    ) -> anyhow::Result<()> {
        self.sounds.clear();
        let meadow = &ASSETS.scenes[assets::scene::MEADOW.0 as usize];
        if let Some(sky) = &meadow.sky {
            self.clock = self.clock.step(sky, input.held(Act::Hasten));
        }
        self.environment = Self::environment(self.clock.hour);
        let feet = self.feet(sim)?;
        self.follow(chunks, feet)?;
        self.step_player(sim, input)?;
        self.step_walkers(sim)?;
        self.physics.step();
        Ok(())
    }

    fn weather_climate(&self, _: &Sim) -> oxel_core::weather::WeatherClimate {
        use oxel_terrain::Biome;
        let biome = self
            .world
            .cell_at(self.camera.pos.x, self.camera.pos.z)
            .map(|i| self.world.biome[i]);
        oxel_core::weather::WeatherClimate {
            cold: matches!(biome, Some(Biome::Snow | Biome::Alpine)),
            humid: matches!(biome, Some(Biome::Forest | Biome::Wetland)),
            volcanic: matches!(biome, Some(Biome::Volcanic)),
        }
    }

    fn extract(&self, sim: &Sim, out: &mut Snapshot) {
        out.water = Some(self.water_scene.clone());
        let mut query = sim.world.query::<(&EntityKey, &Islander)>();
        for (&key, her) in query.iter() {
            let walker = &her.swimmer.walker;
            let (flags, fade) = if key != self.player {
                (InstanceFlags::CASTS_SHADOW.0, 0)
            } else {
                match walker.rig.body_view(walker.body.feet) {
                    BodyView::ShadowOnly => (
                        InstanceFlags::SHADOW_ONLY.0 | InstanceFlags::CASTS_SHADOW.0,
                        0,
                    ),
                    BodyView::Drawn { fade } => (InstanceFlags::CASTS_SHADOW.0, fade),
                }
            };
            out.instances.push(Instance {
                key,
                // Unused: the body is drawn skinned.
                model: ModelId(0),
                pos: walker.body.feet,
                rot: DQuat::from_rotation_y(walker.facing),
                scale: 1.0,
                flags: InstanceFlags(flags),
                fade,
                skinned: Some(
                    Skinned::new(assets::body::WOMAN, her.anim)
                        .with_garments(Some(outfit::Outfit::default().garments()))
                        .with_ground(her.ground),
                ),
            });
        }
        out.instances.sort_by_key(|i| i.key);
        out.camera = self.camera;
        out.environment = self.environment;
        out.sounds.extend_from_slice(&self.sounds);
        out.ambience.push(SoundEvent {
            sound: sound::WIND,
            pos: None,
            volume: 0.5,
            pitch: 1.0,
        });
    }

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        out.resource("Clock", &self.clock)?;
        out.resource("terrain", &self.colliders())?;
        out.resource("water_bodies", &self.water.bodies.len())?;
        out.component::<Islander>(sim, "Islander")
    }
}

/// The island water palette, shared by gameplay and the offscreen fixtures.
pub fn water_scene(water: Water) -> oxel_core::water::WaterScene {
    let looks = water
        .bodies
        .iter()
        .map(|body| match body {
            oxel_core::water::WaterBody::Pool(_) => oxel_core::water::WaterLook {
                scatter: [0.012, 0.032, 0.028],
                absorption: [0.38, 0.14, 0.10],
                ..Default::default()
            },
            oxel_core::water::WaterBody::River(_) => oxel_core::water::WaterLook {
                scatter: [0.055, 0.027, 0.009],
                absorption: [0.16, 0.30, 0.55],
                foam_strength: 0.65,
                ..Default::default()
            },
        })
        .collect();
    oxel_core::water::WaterScene { water, looks }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_start_faces_the_sea_from_dry_land() {
        let w = world();
        let (feet, yaw) = start(w);
        let sea = w.recipe.sea_level_m;
        println!("start {feet:.2}, yaw {:.1} degrees", yaw.to_degrees());
        assert!(feet.y > sea + 1.0, "{feet}");
        // Water lies ahead within a hundred metres.
        let ahead = DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw));
        let wet = (1..100).any(|d| {
            let p = feet + ahead * f64::from(d);
            w.height_at(p.x, p.z) < sea
        });
        assert!(wet, "no sea ahead of {feet}");
    }
}
