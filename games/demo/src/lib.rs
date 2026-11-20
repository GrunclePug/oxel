//! The Oxel demo: walk a small lamplit gallery in first or third person.
//!
//! It exercises the engine end to end (a text scene with brushes, props,
//! seeded rocks and lights, physics, both camera rigs, flicker) and is what
//! the engine's own walkthrough, preview and measurement tests run.

/// Asset IDs and sources, generated from `assets/` by the build script.
pub mod assets {
    include!(concat!(env!("OUT_DIR"), "/assets.rs"));
}

/// Build-time foot marker tables used by the simulation, indexed by animation ID.
pub mod sole_markers {
    include!(concat!(env!("OUT_DIR"), "/soles.rs"));
}

pub mod carry;
pub mod crafting;
pub mod creatures;
pub mod fishing;
#[cfg(feature = "client")]
mod foliage;
pub mod gather;
mod hostiles;
pub mod island;
pub mod npc;
pub mod outfit;
mod ranged;
pub mod stairs;
pub mod village;
#[cfg(feature = "client")]
pub mod walk;
pub mod water_frames;

/// The client's key bindings and look. Escape closes dialogue before releasing the pointer.
#[cfg(feature = "client")]
pub mod client {
    use oxel_app::oxel_audio::{AudioError, SoundBank, Synth};
    use oxel_app::{Client, Input, KeyCode, Look, MouseButton, Terrain, TerrainEnv};

    use crate::Act;
    use crate::sound::RECIPES;

    /// WASD or the arrow keys to move, Shift to sprint, Ctrl to walk, V to
    /// switch cameras, the left button or F to swing, 1 to 4 to take off or
    /// put on her dress, leggings, boots and staff, T to go between the
    /// gallery and the yard, G to go to the village and back, E to open or
    /// close a door within reach, H to run the yard's clock fast.
    pub const BINDINGS: &[(Input, Act)] = &[
        (Input::Mouse(MouseButton::Left), Act::Swing),
        (Input::Key(KeyCode::KeyF), Act::Swing),
        (Input::Key(KeyCode::KeyB), Act::Bow),
        (Input::Key(KeyCode::KeyN), Act::Hostiles),
        (Input::Key(KeyCode::Digit1), Act::Chest),
        (Input::Key(KeyCode::Digit2), Act::Legs),
        (Input::Key(KeyCode::Digit3), Act::Feet),
        (Input::Key(KeyCode::Digit4), Act::Staff),
        (Input::Key(KeyCode::ShiftLeft), Act::Sprint),
        (Input::Key(KeyCode::ShiftRight), Act::Sprint),
        (Input::Key(KeyCode::ControlLeft), Act::Walk),
        (Input::Key(KeyCode::ControlRight), Act::Walk),
        (Input::Key(KeyCode::KeyW), Act::Forward),
        (Input::Key(KeyCode::ArrowUp), Act::Forward),
        (Input::Key(KeyCode::KeyS), Act::Back),
        (Input::Key(KeyCode::ArrowDown), Act::Back),
        (Input::Key(KeyCode::KeyA), Act::Left),
        (Input::Key(KeyCode::ArrowLeft), Act::Left),
        (Input::Key(KeyCode::KeyD), Act::Right),
        (Input::Key(KeyCode::ArrowRight), Act::Right),
        (Input::Key(KeyCode::KeyV), Act::Camera),
        (Input::Key(KeyCode::Space), Act::Jump),
        (Input::Key(KeyCode::KeyT), Act::Travel),
        (Input::Key(KeyCode::KeyH), Act::Hasten),
        (Input::Key(KeyCode::KeyE), Act::Use),
        (Input::Key(KeyCode::KeyG), Act::Visit),
        (Input::Key(KeyCode::KeyJ), Act::Talk),
        (Input::Key(KeyCode::KeyK), Act::ChooseFirst),
        (Input::Key(KeyCode::KeyL), Act::ChooseSecond),
        (Input::Key(KeyCode::Escape), Act::CloseDialogue),
    ];

    /// The gallery's look: its lamps are given in the scene at a sixth of
    /// their physical intensity, so the exposure is 6, and emissive glass
    /// glows at its colour times that.
    pub fn look() -> Look {
        Look {
            exposure: 6.0,
            emissive: 1.0,
            ..Look::default()
        }
    }

    /// The gallery's client: the default game.
    pub fn gallery() -> Client<Act> {
        base().look(look()).ui(crate::ui::draw_ui)
    }

    /// What every mode of the demo shares: its name, assets, bindings and sounds.
    fn base() -> Client<Act> {
        Client::new(
            env!("CARGO_PKG_NAME"),
            env!("CARGO_PKG_VERSION"),
            crate::assets::asset_set,
        )
        .bindings(BINDINGS)
        .sounds(sounds)
    }

    /// How far the island's terrain is drawn: all of it (4 km across) from
    /// anywhere on it, and the sea beyond.
    pub const ISLAND_VIEW: f64 = 6000.0;

    /// The island's client ([`crate::island`]): the terrain walk's look, and
    /// its world as the renderer's terrain.
    pub fn island() -> Client<Act> {
        base()
            .look(crate::walk::look())
            .terrain(island_terrain)
            // The island doesn't save its game state, so nothing autosaves.
            .autosave_minutes(0)
    }

    /// Cutaway hall walk with fixed stair contacts and a following camera.
    pub fn stairs() -> Client<Act> {
        base().autosave_minutes(0)
    }

    /// The island's terrain hook: the world the simulation streams from,
    /// generated once (through the runner's cache), drawn by the renderer.
    ///
    /// # Errors
    ///
    /// The generator's and the cache's errors.
    pub fn island_terrain(env: &TerrainEnv) -> anyhow::Result<Terrain> {
        let world = crate::island::prepare(env.cache.as_deref(), env.threads)?;
        Ok(crate::walk::forest_terrain(world, ISLAND_VIEW))
    }

    /// The demo's sounds, rendered from their recipes in [`RECIPES`]'s
    /// order, so each [`crate::sound`] ID names its sound.
    ///
    /// # Errors
    ///
    /// A recipe that doesn't parse or render, with its name.
    pub fn sounds() -> Result<SoundBank, AudioError> {
        let mut bank = SoundBank::default();
        for (name, text) in RECIPES {
            let sound = Synth::from_ron(text)
                .and_then(|s| s.render())
                .map_err(|e| AudioError::Synth(format!("{name}: {e}")))?;
            bank.add(sound);
        }
        Ok(bank)
    }
}

/// The demo's sounds: what its snapshots' sound events name (SPEC 5.21).
pub mod sound {
    use oxel_core::SoundId;

    /// A footstep, at her feet once a stride.
    pub const STEP: SoundId = SoundId(0);
    /// A swing starting.
    pub const SWING: SoundId = SoundId(1);
    /// Stepping into water.
    pub const SPLASH: SoundId = SoundId(2);
    /// Wind, looping while she is out in the yard.
    pub const WIND: SoundId = SoundId(3);

    /// The recipes by name, in ID order.
    pub const RECIPES: [(&str, &str); 4] = [
        ("step", include_str!("../sounds/step.ron")),
        ("swing", include_str!("../sounds/swing.ron")),
        ("splash", include_str!("../sounds/splash.ron")),
        ("wind", include_str!("../sounds/wind.ron")),
    ];
}

/// HUD elements, debug performance overlay and demo menu.
#[cfg(feature = "client")]
pub mod ui;

mod item_names;
mod story;
use std::sync::LazyLock;

use anyhow::Context;
use oxel_asset::format::Flicker;
use oxel_asset::{AnimId, AssetSet, ModelId, SceneData, SkyData};
use oxel_core::glam::{DQuat, DVec2, DVec3};
use oxel_core::snapshot::Sky;
use oxel_core::{
    Action, AnimState, Area, Attached, BodyView, CHUNK_SIZE, CameraState, Carry, ChunkCoord,
    ChunkSource, ChunkView, Clip, Door, Dump, DumpError, EntityKey, Environment, Game, GameState,
    Indoors, InputFrame, Instance, InstanceFlags, InteriorSpace, PointLight, Pool, Registry,
    SaveError, SaveKind, SceneChunks, Sim, Skinned, Snapshot, SoundEvent, TICK_DT, Tick, Water,
    WaterBody, flicker,
};
use oxel_physics::{Capsule, Gait, Gaits, Physics, Stride, Swing, SwingArc, SwingTiming, Walker};
use serde::{Deserialize, Serialize};

/// The player's collision shape.
pub const BODY: Capsule = Capsule {
    radius: 0.3,
    height: 1.8,
};

/// Look angle per mouse count, in radians.
const LOOK_PER_COUNT: f64 = 0.002;
/// How fast the body turns toward the walk in third person, in radians per second.
const TURN_SPEED: f64 = 8.0;
/// The one chunk the gallery fills.
const GALLERY: ChunkCoord = ChunkCoord::new(0, 0, 0);
/// The chunk the yard outside fills, a kilometre east.
const YARD: ChunkCoord = ChunkCoord::new(16, 0, 0);
/// Ticks over which the player's animation crossfades when the gait changes.
pub const ANIM_FADE: u32 = 8;

/// Metres walked on the ground between footsteps.
pub const STRIDE: f64 = 0.8;
/// A swing of her free arm: wind-up, sweep and follow-through.
pub const SWING_TIMING: SwingTiming = SwingTiming {
    startup: 6,
    active: 6,
    recovery: 14,
};
/// Its arc: from the right shoulder, sweeping from her right across her front.
pub const SWING_ARC: SwingArc = SwingArc {
    pivot: DVec3::new(0.2, 1.4, 0.0),
    start: DVec3::new(1.0, 0.0, -0.4),
    end: DVec3::new(-0.6, 0.0, -1.0),
    reach: 0.8,
    radius: 0.05,
};
/// The wind's volume while she is out in the yard.
const WIND_VOLUME: f32 = 0.5;

/// A shallow pond in the yard just ahead of its spawn, 25 cm deep: x 32 to
/// 35 and z 40 to 43 in the yard's chunk. It has no look of its own yet;
/// the simulation knows it for wading.
pub fn pond() -> Water {
    // The yard's chunk starts 16 chunks east.
    let x = 16.0 * CHUNK_SIZE;
    let mut water = Water::new();
    water.add(WaterBody::Pool(Pool {
        surface: 0.25,
        area: Area::Rect {
            min: DVec2::new(x + 32.0, 40.0),
            max: DVec2::new(x + 35.0, 43.0),
        },
    }));
    water
}

/// The animation the player plays at `gait`.
pub fn gait_anim(gait: Gait) -> AnimId {
    match gait {
        Gait::Idle => assets::anim::IDLE,
        Gait::Walk => assets::anim::WALK,
        Gait::Run => assets::anim::RUN,
        Gait::Sprint => assets::anim::SPRINT,
    }
}

/// The movement clip, or the current gait when grounded.
pub fn walker_anim(walker: &Walker) -> AnimId {
    use oxel_physics::jump::MovementClip;
    match walker.movement_clip() {
        Some(MovementClip::Takeoff) => assets::anim::Z_JUMP_TAKEOFF,
        Some(MovementClip::Rising) => assets::anim::Z_JUMP_RISING,
        Some(MovementClip::Falling) => assets::anim::Z_JUMP_FALLING,
        Some(MovementClip::Landing) => assets::anim::Z_JUMP_LANDING,
        Some(MovementClip::Climb) => assets::anim::Z_LEDGE_CLIMB,
        None => gait_anim(walker.gait),
    }
}

/// Player input actions.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
pub enum Act {
    /// Jump, or hold while moving into a low ledge to climb it.
    Jump,
    /// Open the sample dialogue; while it is open, pick the third available
    /// response, or close it when there is none.
    Talk,
    /// Select the first available dialogue response.
    ChooseFirst,
    /// Select the second available dialogue response.
    ChooseSecond,
    /// Close the current conversation without selecting a response.
    CloseDialogue,
    /// Walk forward.
    Forward,
    /// Walk backward.
    Back,
    /// Step left.
    Left,
    /// Step right.
    Right,
    /// Switch between first and third person.
    Camera,
    /// Sprint while held; a press keeps it on until movement stops.
    Sprint,
    /// Walk while held.
    Walk,
    /// Go between the gallery and the yard outside.
    Travel,
    /// Run the clock fast while held.
    Hasten,
    /// Swing the free arm; a press starts a swing when none is under way.
    Swing,
    /// Take off or put on her dress.
    Chest,
    /// Take off or put on her leggings.
    Legs,
    /// Take off or put on her boots.
    Feet,
    /// Take the staff in her left hand, or put it away.
    Staff,
    /// Open or close the door within reach.
    Use,
    /// Go to the village, or from it back to the gallery.
    Visit,
    /// Hold to draw the test bow, release to fire.
    Bow,
    /// Spawn the opt-in village combat encounter.
    Hostiles,
    /// Request an idle stepping turn toward the current look (script action).
    Turn,
    /// Spawn the separate creature encounter in the village (script action).
    Creature,
}

impl Action for Act {
    const ALL: &'static [Self] = &[
        Act::Talk,
        Act::ChooseFirst,
        Act::ChooseSecond,
        Act::CloseDialogue,
        Act::Forward,
        Act::Back,
        Act::Left,
        Act::Right,
        Act::Camera,
        Act::Sprint,
        Act::Walk,
        Act::Travel,
        Act::Hasten,
        Act::Swing,
        Act::Chest,
        Act::Legs,
        Act::Feet,
        Act::Staff,
        Act::Use,
        Act::Visit,
        Act::Bow,
        Act::Hostiles,
        Act::Turn,
        Act::Jump,
        Act::Creature,
    ];

    fn index(self) -> u32 {
        match self {
            Act::Jump => 23,
            Act::Creature => 24,
            Act::Talk => 17,
            Act::ChooseFirst => 18,
            Act::ChooseSecond => 19,
            Act::CloseDialogue => 21,
            Act::Forward => 0,
            Act::Back => 1,
            Act::Left => 2,
            Act::Right => 3,
            Act::Camera => 4,
            Act::Sprint => 5,
            Act::Walk => 6,
            Act::Travel => 7,
            Act::Hasten => 8,
            Act::Chest => 9,
            Act::Legs => 10,
            Act::Feet => 11,
            Act::Staff => 12,
            Act::Swing => 13,
            Act::Use => 14,
            Act::Visit => 15,
            Act::Bow => 16,
            Act::Hostiles => 20,
            Act::Turn => 22,
        }
    }
}

/// The yard's clock, from the first visit on: the hour, and whether the
/// player is out in the yard.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Clock {
    /// Local solar time in hours, 0 to 24.
    pub hour: f64,
    /// Whether the player is outdoors.
    pub outside: bool,
}

/// How fast Hasten runs the clock: game hours per real second.
const HASTEN: f64 = 0.5;

impl Clock {
    /// The clock one tick on under `sky`, `hasten` running it fast.
    fn step(self, sky: &SkyData, hasten: bool) -> Self {
        let per_second = if hasten {
            HASTEN
        } else if sky.day_minutes > 0.0 {
            24.0 / (sky.day_minutes * 60.0)
        } else {
            0.0
        };
        Self {
            hour: (self.hour + per_second * TICK_DT).rem_euclid(24.0),
            ..self
        }
    }
}

static ASSETS: LazyLock<AssetSet> = LazyLock::new(assets::asset_set);

/// A static model in the world: the scene's brushes or one of its props.
#[derive(Clone, Copy, Debug, PartialEq, Serialize)]
pub struct Prop {
    /// The model.
    #[serde(skip)]
    pub model: ModelId,
    /// The model's name, which dumps show instead of its ID.
    pub name: &'static str,
    /// Where its origin stands.
    pub pos: DVec3,
    /// Its rotation.
    pub rot: DQuat,
    /// Its uniform scale.
    pub scale: f32,
}

#[derive(Serialize, Deserialize)]
struct PropSave {
    name: String,
    pos: DVec3,
    rot: DQuat,
    scale: f32,
}

fn prop_to_save(p: &Prop) -> PropSave {
    PropSave {
        name: p.name.to_string(),
        pos: p.pos,
        rot: p.rot,
        scale: p.scale,
    }
}

fn prop_from_save(s: PropSave) -> Result<Prop, String> {
    let (i, m) = ASSETS
        .models
        .iter()
        .enumerate()
        .find(|(_, m)| m.name == s.name)
        .ok_or_else(|| format!("unknown prop model {:?}", s.name))?;
    let model = ModelId(u32::try_from(i).map_err(|_| format!("model index {i} too large"))?);
    Ok(Prop {
        model,
        name: m.name.as_str(),
        pos: s.pos,
        rot: s.rot,
        scale: s.scale,
    })
}

/// A point light.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Lamp {
    /// Its position.
    pub pos: DVec3,
    /// Linear colour, intensity included.
    pub color: [f32; 3],
    /// Reach in metres.
    pub radius: f32,
    /// Whether it casts shadows.
    pub shadows: bool,
    /// Flame flicker, if it has one.
    pub flicker: Option<Flicker>,
}

/// The player: body, facing, camera rig and animation.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Player {
    /// The body, the camera rig that holds the look, and the heading.
    pub walker: Walker,
    /// Where the camera ended up this tick.
    pub eye: DVec3,
    /// The clip the body plays for the walker's gait, fading from the last one.
    pub anim: AnimState,
    /// Optional eased ground contacts, omitted from unchanged flat runs.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ground: Option<oxel_core::anim_state::GroundPose>,
}

/// The lantern the player carries in her right hand: a warm light that
/// casts shadows, without flicker.
const LANTERN: Lamp = Lamp {
    pos: DVec3::ZERO,
    color: [1.5, 0.85, 0.4],
    radius: 5.0,
    shadows: true,
    flicker: None,
};

#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
struct CameraSave {
    pos: DVec3,
    yaw: f64,
    pitch: f64,
    roll: f64,
    vfov: f64,
}

impl From<CameraState> for CameraSave {
    fn from(c: CameraState) -> Self {
        Self {
            pos: c.pos,
            yaw: c.yaw,
            pitch: c.pitch,
            roll: c.roll,
            vfov: c.vfov,
        }
    }
}

impl From<CameraSave> for CameraState {
    fn from(s: CameraSave) -> Self {
        Self {
            pos: s.pos,
            yaw: s.yaw,
            pitch: s.pitch,
            roll: s.roll,
            vfov: s.vfov,
        }
    }
}

#[derive(Serialize, Deserialize)]
struct DemoSave {
    player: EntityKey,
    lantern: EntityKey,
    camera: CameraSave,
    /// The yard's clock, once it has been visited.
    #[serde(default)]
    clock: Option<Clock>,
    /// A swing under way.
    #[serde(default)]
    swing: Option<Swing>,
    /// Whether her feet are in water.
    #[serde(default)]
    wet: bool,
    /// Metres walked since the last footstep.
    #[serde(default)]
    stride: f64,
    /// What she wears and carries; saves from before default to her travel clothes.
    #[serde(default)]
    outfit: outfit::Outfit,
    /// The village: `None` never visited, else whether she is there.
    #[serde(default)]
    village: Option<bool>,
    /// The village's clock, once it has been visited.
    #[serde(default)]
    village_clock: Option<npc::VillageClock>,
}

const KIND: SaveKind = SaveKind {
    game: "oxel-demo",
    version: 1,
};

/// The demo game.
pub struct Demo {
    navigation: Option<oxel_nav::NavMesh>,
    creature_navigation: Option<oxel_nav::NavMesh>,
    /// The village's clock, from the first visit on (it is built then).
    village_clock: Option<npc::VillageClock>,
    physics: Physics,
    player: EntityKey,
    /// The lamp the player carries.
    lantern: EntityKey,
    carry: Carry,
    camera: CameraState,
    environment: Environment,
    /// The yard's clock, from the first visit on (it is built then).
    clock: Option<Clock>,
    /// A swing of her free arm under way, if any.
    swing: Option<Swing>,
    /// The water she can wade in.
    water: Water,
    /// Whether her feet were in water after the last tick.
    wet: bool,
    /// Metres walked on the ground since the last footstep.
    stride: f64,
    /// The sounds the last tick started, for its snapshot.
    sounds: Vec<SoundEvent>,
    /// What the player wears and carries.
    outfit: outfit::Outfit,
    /// The village: `None` never visited (it is built then), else whether
    /// she is there.
    village: Option<bool>,
    /// Where her feet are among the interiors, after the last tick.
    indoors: Indoors,
    /// The scale on the lamps' light where the camera is (Indoors::light).
    light_scale: f32,
}

impl Demo {
    /// Where the player's feet are among the interiors, after the last tick.
    pub fn indoors(&self) -> &Indoors {
        &self.indoors
    }

    /// The environment the last tick left for the renderer.
    pub fn environment(&self) -> Environment {
        self.environment
    }

    /// Whether the player is at the village.
    pub fn at_village(&self) -> bool {
        self.village == Some(true)
    }

    /// The village's environment where the camera is: its sky outside, the
    /// cottage's inside, mixed across the doorway. Sets the lamps' scale too.
    fn village_environment(&mut self, sim: &Sim, chunks: &ChunkView<'_, Option<SceneData>>) {
        let Some(scene) = chunks.get(village::CHUNK).and_then(Option::as_ref) else {
            return;
        };
        let at_eye = Indoors::at(sim, self.camera.pos);
        let mut outdoor = Environment::from(scene);
        if let (Some(clock), Some(sky)) = (self.village_clock, &scene.sky) {
            outdoor.sky = Some(Sky::at(clock.hour, sky));
        }
        self.environment = at_eye.environment(&outdoor);
        self.light_scale = at_eye.light();
    }

    /// Goes to the village, building it on the first visit, or from it back
    /// to the gallery: the player stands at the other place's spawn.
    fn visit(
        &mut self,
        sim: &mut Sim,
        chunks: &ChunkView<'_, Option<SceneData>>,
    ) -> anyhow::Result<()> {
        let to = if self.at_village() {
            self.village = Some(false);
            self.light_scale = 1.0;
            self.environment = Self::environment_at(
                chunks,
                self.clock.map(|c| Clock {
                    outside: false,
                    ..c
                }),
            );
            GALLERY
        } else {
            let scene = chunks
                .get(village::CHUNK)
                .and_then(Option::as_ref)
                .context("no scene fills the village's chunk")?;
            if self.village.is_none() {
                populate(sim, &mut self.physics, scene)?;
                village::spawn(sim, &mut self.physics);
                npc::spawn(sim)?;
                self.navigation = Some(npc::navigation(sim)?);
                self.village_clock = scene.sky.as_ref().map(npc::VillageClock::start);
            } else {
                npc::resume(sim);
            }
            self.village = Some(true);
            village::CHUNK
        };
        // Out of the yard either way, so its clock stands still indoors.
        if let Some(c) = &mut self.clock {
            c.outside = false;
        }
        let scene = chunks
            .get(to)
            .and_then(Option::as_ref)
            .context("no scene fills the chunk")?;
        self.place_player(sim, scene)
    }

    /// Stands the player at `scene`'s spawn, looking its way, keeping her
    /// stamina and camera mode.
    fn place_player(&mut self, sim: &mut Sim, to: &SceneData) -> anyhow::Result<()> {
        let entity = sim.entity(self.player).context("the player is gone")?;
        let mut player = sim
            .world
            .get::<&mut Player>(entity)
            .context("the player has no Player component")?;
        let [yaw, pitch, _] = to.spawn.rot.map(|d| f64::from(d).to_radians());
        let feet = chunk_origin(to) + to.spawn.position();
        let stamina = player.walker.stamina;
        let view = player.walker.rig;
        player.walker = Walker::new(BODY, feet, yaw, pitch, stamina);
        // A fresh rig at the new look, first or third person as before.
        let rig = &mut player.walker.rig;
        rig.mode = view.mode;
        rig.blend = view.blend;
        player.eye = feet;
        Ok(())
    }

    /// The yard's clock, once the player has been there.
    pub fn clock(&self) -> Option<Clock> {
        self.clock
    }

    /// What the player wears and carries.
    pub fn outfit(&self) -> &outfit::Outfit {
        &self.outfit
    }

    /// The environment where the player is: the gallery's, or the yard's
    /// under its sky at the clock's hour.
    fn environment_at(
        chunks: &ChunkView<'_, Option<SceneData>>,
        clock: Option<Clock>,
    ) -> Environment {
        let outside = clock.filter(|c| c.outside);
        let coord = if outside.is_some() { YARD } else { GALLERY };
        let Some(scene) = chunks.get(coord).and_then(Option::as_ref) else {
            return Environment::default();
        };
        let mut env = Environment::from(scene);
        if let (Some(c), Some(sky)) = (outside, &scene.sky) {
            env.sky = Some(Sky::at(c.hour, sky));
        }
        env
    }

    /// Goes between the gallery and the yard, building the yard on the first
    /// visit: the player stands at the other place's spawn.
    fn travel(
        &mut self,
        sim: &mut Sim,
        chunks: &ChunkView<'_, Option<SceneData>>,
    ) -> anyhow::Result<()> {
        let yard = chunks
            .get(YARD)
            .and_then(Option::as_ref)
            .context("no scene fills the yard's chunk")?;
        let clock = match self.clock {
            Some(c) => Clock {
                outside: !c.outside,
                ..c
            },
            None => {
                populate(sim, &mut self.physics, yard)?;
                let hour = yard.sky.as_ref().map_or(12.0, |s| s.hour);
                Clock {
                    hour,
                    outside: true,
                }
            }
        };
        let to = if clock.outside {
            yard
        } else {
            chunks
                .get(GALLERY)
                .and_then(Option::as_ref)
                .context("no scene fills the gallery's chunk")?
        };
        self.clock = Some(clock);
        self.place_player(sim, to)
    }
    /// The physics world, for tests.
    pub fn physics(&mut self) -> &mut Physics {
        &mut self.physics
    }

    /// The player, for tests.
    pub fn player(&self, sim: &Sim) -> Option<Player> {
        let entity = sim.entity(self.player)?;
        sim.world.get::<&Player>(entity).ok().map(|p| *p)
    }

    /// The light the player carries, for tests.
    pub fn lantern(&self, sim: &Sim) -> Option<Lamp> {
        self.lamp(sim, self.lantern)
    }

    fn lamp(&self, sim: &Sim, key: EntityKey) -> Option<Lamp> {
        let entity = sim.entity(key)?;
        sim.world.get::<&Lamp>(entity).ok().map(|l| *l)
    }
}

fn chunk_origin(scene: &SceneData) -> DVec3 {
    DVec3::from_array(scene.chunk.map(|c| f64::from(c) * CHUNK_SIZE))
}

/// Adds a model's colliders to `physics` and spawns it as a prop.
fn place(
    sim: &mut Sim,
    physics: &mut Physics,
    model: ModelId,
    pos: DVec3,
    rot: DQuat,
    scale: f32,
) -> anyhow::Result<()> {
    let asset = usize::try_from(model.0)
        .ok()
        .and_then(|i| ASSETS.models.get(i))
        .with_context(|| format!("model {model:?} doesn't exist"))?;
    physics
        .add_colliders(&asset.colliders, pos, rot, f64::from(scale))
        .with_context(|| format!("{}: collider", asset.name))?;
    sim.spawn((Prop {
        model,
        name: &asset.name,
        pos,
        rot,
        scale,
    },));
    Ok(())
}

/// Spawns a scene's brushes, props and lights, with their colliders.
fn populate(sim: &mut Sim, physics: &mut Physics, scene: &SceneData) -> anyhow::Result<()> {
    let origin = chunk_origin(scene);
    if let Some(model) = scene.brushes {
        place(sim, physics, model, origin, DQuat::IDENTITY, 1.0)?;
    }
    for prop in &scene.props {
        let at = &prop.at;
        let pos = origin + at.position();
        place(sim, physics, prop.model, pos, at.rotation(), at.scale[0])?;
    }
    for light in &scene.lights {
        sim.spawn((Lamp {
            pos: origin + DVec3::from_array(light.pos.map(f64::from)),
            color: light.color,
            radius: light.radius,
            shadows: light.shadows,
            flicker: light.flicker,
        },));
    }
    Ok(())
}

impl Game for Demo {
    fn wants_escape(&self, sim: &Sim) -> bool {
        sim.entity(self.player)
            .and_then(|entity| sim.world.get::<&story::State>(entity).ok())
            .is_some_and(|state| state.dialogue.current(assets::story()).is_some())
    }

    type Action = Act;
    type Chunk = Option<SceneData>;

    const SAVES: Option<SaveKind> = Some(KIND);

    fn chunk_source() -> Box<dyn ChunkSource<Self::Chunk>> {
        Box::new(SceneChunks::new(ASSETS.scenes.clone()))
    }

    fn start_chunks() -> Vec<ChunkCoord> {
        vec![GALLERY]
    }

    fn components(registry: &mut Registry) {
        registry
            .component_as::<Prop, PropSave>("Prop", prop_to_save, prop_from_save)
            .component::<Lamp>("Lamp")
            .component::<story::State>("Story")
            .component::<Player>("Player");
        oxel_core::door::register(registry);
        oxel_core::interior::register(registry);
        npc::register(registry);
        ranged::register(registry);
        hostiles::register(registry);
    }

    fn new(sim: &mut Sim, chunks: &ChunkView<'_, Self::Chunk>) -> anyhow::Result<Self> {
        let scene = chunks
            .get(GALLERY)
            .and_then(Option::as_ref)
            .context("no scene fills the gallery's chunk")?;
        let origin = chunk_origin(scene);
        let mut physics = Physics::new();
        populate(sim, &mut physics, scene)?;
        // Roll doesn't apply to a player.
        let [yaw, pitch, _] = scene.spawn.rot.map(|d| f64::from(d).to_radians());
        let feet = origin + scene.spawn.position();
        let walker = Walker::new(BODY, feet, yaw, pitch, Gaits::default().stamina);
        let (_, player) = sim.spawn((Player {
            ground: None,
            walker,
            eye: feet,
            anim: AnimState::new(Clip::new(gait_anim(walker.gait), sim.tick)),
        },));
        // Placed by the first step_player below.
        let (_, lantern) = sim.spawn((LANTERN,));
        let mut demo = Self {
            navigation: None,
            creature_navigation: None,
            village_clock: None,
            physics,
            player,
            lantern,
            carry: carry::carry(),
            camera: CameraState::default(),
            environment: Environment::from(scene),
            clock: None,
            swing: None,
            water: pond(),
            wet: false,
            stride: 0.0,
            sounds: Vec::new(),
            outfit: outfit::Outfit::default(),
            village: None,
            indoors: Indoors::default(),
            light_scale: 1.0,
        };
        // Settle the player and place the camera before the first snapshot.
        demo.step_player(sim, &InputFrame::default())?;
        Ok(demo)
    }

    fn save(&self, _: &Sim, out: &mut GameState) -> Result<(), SaveError> {
        out.put(
            "demo",
            &DemoSave {
                player: self.player,
                lantern: self.lantern,
                camera: CameraSave::from(self.camera),
                clock: self.clock,
                swing: self.swing.clone(),
                wet: self.wet,
                stride: self.stride,
                outfit: self.outfit.clone(),
                village: self.village,
                village_clock: self.village_clock,
            },
        )
    }

    fn load(
        sim: &mut Sim,
        chunks: &ChunkView<'_, Self::Chunk>,
        state: &GameState,
    ) -> anyhow::Result<Self> {
        let save = state.get::<DemoSave>("demo")?;
        let scene = chunks
            .get(GALLERY)
            .and_then(Option::as_ref)
            .context("no scene fills the gallery's chunk")?;
        let mut physics = Physics::new();
        let mut prop_query = sim.world.query::<(&EntityKey, &Prop)>();
        let mut props: Vec<(&EntityKey, &Prop)> = prop_query.iter().collect();
        props.sort_by_key(|(k, _)| *k);
        for (_, prop) in props {
            let asset = usize::try_from(prop.model.0)
                .ok()
                .and_then(|i| ASSETS.models.get(i))
                .with_context(|| format!("model {:?} doesn't exist", prop.model))?;
            physics
                .add_colliders(&asset.colliders, prop.pos, prop.rot, f64::from(prop.scale))
                .with_context(|| format!("{}: collider", asset.name))?;
        }
        // Door leaves where the save left them, in key order.
        let mut door_query = sim.world.query::<(&EntityKey, &Door)>();
        let mut doors: Vec<(EntityKey, Door)> = door_query.iter().map(|(k, d)| (*k, *d)).collect();
        drop(door_query);
        doors.sort_by_key(|(k, _)| *k);
        for (key, door) in &doors {
            physics.set_door(*key, door);
        }
        let camera = CameraState::from(save.camera);
        if let Some(mut player) = sim
            .entity(save.player)
            .and_then(|entity| sim.world.get::<&mut Player>(entity).ok())
        {
            player.walker.rig.set_view(Some(camera));
        }
        let mut demo = Self {
            navigation: if save.village.is_some() {
                Some(npc::navigation(sim)?)
            } else {
                None
            },
            creature_navigation: if hostiles::has_creature(sim) {
                Some(npc::creature_navigation(sim)?)
            } else {
                None
            },
            village_clock: save.village_clock,
            physics,
            player: save.player,
            lantern: save.lantern,
            carry: carry::carry(),
            camera,
            environment: if save.clock.is_some() {
                Self::environment_at(chunks, save.clock)
            } else {
                Environment::from(scene)
            },
            clock: save.clock,
            swing: save.swing,
            water: pond(),
            wet: save.wet,
            stride: save.stride,
            sounds: Vec::new(),
            outfit: save.outfit,
            village: save.village,
            indoors: Indoors::default(),
            light_scale: 1.0,
        };
        if let Some(player) = demo.player(sim) {
            demo.indoors = Indoors::at(sim, player.walker.body.feet);
        }
        if demo.at_village() {
            demo.village_environment(sim, chunks);
        }
        Ok(demo)
    }

    fn required_chunks(&self, _: &Sim, out: &mut Vec<ChunkCoord>) {
        // The yard and the village too, so Travel and Visit can go there on any tick.
        out.extend([GALLERY, YARD, village::CHUNK]);
    }

    fn tick(
        &mut self,
        sim: &mut Sim,
        chunks: &ChunkView<'_, Self::Chunk>,
        input: &InputFrame<Self::Action>,
    ) -> anyhow::Result<()> {
        self.sounds.clear();
        story::tick(sim, self.player, input, &mut self.outfit.pack)?;
        if input.pressed(Act::Visit) {
            self.visit(sim, chunks)?;
        }
        if input.pressed(Act::Travel) {
            if self.at_village() {
                // Leave the village first; the travel goes on from the gallery.
                self.village = Some(false);
                self.light_scale = 1.0;
            }
            self.travel(sim, chunks)?;
        }
        for (act, slot) in [
            (Act::Chest, "chest"),
            (Act::Legs, "legs"),
            (Act::Feet, "feet"),
            (Act::Staff, "hand_l"),
        ] {
            if input.pressed(act) {
                // A press that can't change anything (nothing fits, no
                // room in the pack) is ignored, as a game would.
                let _ = self.outfit.toggle(slot);
            }
        }
        if let Some(clock) = self.clock {
            let sky = chunks
                .get(YARD)
                .and_then(Option::as_ref)
                .and_then(|s| s.sky.as_ref());
            if let Some(sky) = sky {
                self.clock = Some(clock.step(sky, input.held(Act::Hasten)));
            }
            self.environment = Self::environment_at(chunks, self.clock);
        }
        // After a travel, so the jump there is no walk.
        let before = self.player(sim).context("the player is gone")?;
        self.step_doors(sim, input, &before)?;
        self.physics.step();
        if self.at_village()
            && let Some(clock) = &mut self.village_clock
            && let Some(sky) = chunks
                .get(village::CHUNK)
                .and_then(Option::as_ref)
                .and_then(|s| s.sky.as_ref())
        {
            *clock = clock.step(sky);
        }
        if self.at_village()
            && let Some(nav) = &mut self.navigation
            && let Some(clock) = self.village_clock
        {
            npc::step(
                sim,
                &mut self.physics,
                nav,
                clock.hour,
                before.walker.body.feet,
                &mut self.sounds,
            )?;
        }
        self.step_player(sim, input)?;
        let after = self.player(sim).context("the player is gone")?;
        if self.village.is_some() {
            self.indoors = Indoors::at(sim, after.walker.body.feet);
        }
        if self.at_village() {
            self.village_environment(sim, chunks);
        }
        hostiles::place_capsules(sim, &mut self.physics);
        self.step_swing(sim, input, &after);
        if self.at_village()
            && let Some(nav) = self.navigation.as_ref()
        {
            hostiles::spawn(sim, nav, input, self.player, after.walker.body.feet)?;
            if hostiles::has_creature(sim) && self.creature_navigation.is_none() {
                self.creature_navigation = Some(npc::creature_navigation(sim)?);
            }
            hostiles::step(
                sim,
                &mut self.physics,
                (nav, self.creature_navigation.as_ref()),
                input,
                self.player,
                after.walker.body.feet,
            )?;
        }
        ranged::step(sim, &mut self.physics, input, self.camera, self.player);
        self.step_sounds(&before, &after, sim.tick);
        Ok(())
    }

    fn extract(&self, sim: &Sim, out: &mut Snapshot) {
        npc::extract(sim, out);
        hostiles::extract(sim, out);
        let player = self.player(sim).expect("player exists during extraction");
        let first_person = matches!(
            player.walker.rig.body_view(player.walker.body.feet),
            BodyView::ShadowOnly
        );
        ranged::extract(sim, out, first_person);
        let mut prop_query = sim.world.query::<(&EntityKey, &Prop)>();
        for (&key, prop) in prop_query.iter() {
            out.instances.push(Instance {
                key,
                model: prop.model,
                pos: prop.pos,
                rot: prop.rot,
                scale: prop.scale,
                flags: InstanceFlags(InstanceFlags::STATIC.0 | InstanceFlags::CASTS_SHADOW.0),
                fade: 0,
                skinned: None,
            });
        }
        let mut door_query = sim.world.query::<(&EntityKey, &Door)>();
        for (&key, door) in door_query.iter() {
            out.instances.push(Instance {
                key,
                model: assets::model::DOOR,
                pos: door.hinge.pos,
                rot: door.rotation(),
                scale: 1.0,
                flags: InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: None,
            });
        }
        let mut player_query = sim.world.query::<(&EntityKey, &Player)>();
        for (&key, player) in player_query.iter() {
            let walker = &player.walker;
            let (flags, fade) = match walker.rig.body_view(walker.body.feet) {
                BodyView::ShadowOnly => (
                    InstanceFlags::SHADOW_ONLY.0 | InstanceFlags::CASTS_SHADOW.0,
                    0,
                ),
                BodyView::Drawn { fade } => (InstanceFlags::CASTS_SHADOW.0, fade),
            };
            // She holds the lantern. In third person only her arm holds, so
            // she walks with her whole gait and the lantern hangs from her
            // hand; in first person her body holds steady like the arms she
            // sees, so her shadow matches them.
            let first_person = flags & InstanceFlags::SHADOW_ONLY.0 != 0;
            let steady = if first_person {
                InstanceFlags::STEADY.0
            } else {
                0
            };
            let held = flags | InstanceFlags::HOLD.0 | steady;
            let facing = DQuat::from_rotation_y(walker.facing);
            let skinned = Some(
                Skinned::new(assets::body::WOMAN, player.anim)
                    .with_garments(Some(self.outfit.garments()))
                    .with_ground(player.ground),
            );
            out.instances.push(Instance {
                key,
                // Unused: the body is drawn skinned.
                model: ModelId(0),
                pos: walker.body.feet,
                rot: facing,
                scale: 1.0,
                flags: InstanceFlags(held),
                fade,
                skinned,
            });
            // The carried lantern. It holds its own light, so it casts no shadow.
            let lantern = Instance {
                key: self.lantern,
                model: assets::model::LANTERN,
                pos: self.carry.eye,
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags(0),
                fade: 0,
                skinned: None,
            };
            if fade == 0 && first_person {
                // First person: her arms, holding it, and the lantern in camera space.
                out.viewmodel.push(Instance {
                    key,
                    model: ModelId(0),
                    pos: self.carry.arms,
                    rot: DQuat::IDENTITY,
                    scale: 1.0,
                    flags: InstanceFlags(
                        InstanceFlags::ARMS.0 | InstanceFlags::HOLD.0 | InstanceFlags::STEADY.0,
                    ),
                    fade: 0,
                    skinned,
                });
                out.viewmodel.push(lantern);
            } else {
                // Third person: the lantern in her right hand, drawn where the
                // renderer poses it; its light follows her clip (carry.rs).
                out.attached.push(Attached {
                    instance: Instance {
                        pos: self.carry.in_hand,
                        rot: self.carry.in_hand_rot,
                        fade,
                        ..lantern
                    },
                    parent: key,
                    bone: carry::HELD_BONE.into(),
                });
                // What her equipment holds, in her hands. Keys count down
                // from the top, where the simulation never reaches.
                for (n, (_, held)) in (0u64..).zip(self.outfit.equipment.held(&outfit::ITEMS)) {
                    out.attached.push(Attached {
                        instance: Instance {
                            key: EntityKey(u64::MAX - n),
                            model: held.model,
                            pos: held.pos,
                            rot: held.rot,
                            scale: 1.0,
                            flags: InstanceFlags::CASTS_SHADOW,
                            fade,
                            skinned: None,
                        },
                        parent: key,
                        bone: held.bone.clone(),
                    });
                }
            }
        }
        out.instances.sort_by_key(|i| i.key);
        let mut lamp_query = sim.world.query::<(&EntityKey, &Lamp)>();
        for (&key, lamp) in lamp_query.iter() {
            let k = lamp.flicker.as_ref().map_or(1.0, |f| flicker(f, sim.tick)) * self.light_scale;
            out.lights.push(PointLight {
                key,
                pos: lamp.pos,
                color: lamp.color.map(|c| c * k),
                radius: lamp.radius,
                shadows: lamp.shadows,
            });
        }
        out.lights.sort_by_key(|l| l.key);
        out.camera = self.camera;
        out.environment = self.environment;
        out.sounds.extend_from_slice(&self.sounds);
        // Wind out in the yard, and on the village green outside the cottage.
        let outdoors =
            self.clock.is_some_and(|c| c.outside) || (self.at_village() && !self.indoors.inside());
        if outdoors {
            out.ambience.push(SoundEvent {
                sound: sound::WIND,
                pos: None,
                volume: WIND_VOLUME,
                pitch: 1.0,
            });
        }
    }

    fn dump(&self, sim: &Sim, out: &mut Dump) -> Result<(), DumpError> {
        ranged::dump(sim, out)?;
        hostiles::dump(sim, out)?;
        out.component::<Prop>(sim, "Prop")?;
        out.component::<Lamp>(sim, "Lamp")?;
        out.component::<story::State>(sim, "Story")?;
        if let Some(clock) = &self.clock {
            out.resource("Clock", clock)?;
        }
        if let Some(swing) = &self.swing {
            out.resource("Swing", swing)?;
        }
        // Only once changed, so runs that never touch it dump as before.
        if self.outfit != outfit::Outfit::default() {
            out.resource("Outfit", &self.outfit)?;
        }
        // The village's door, room and her place among them, once visited.
        if let Some(here) = self.village {
            out.resource("Village", &here)?;
            out.resource("Indoors", &self.indoors)?;
            out.component::<Door>(sim, "Door")?;
            out.component::<InteriorSpace>(sim, "InteriorSpace")?;
            if let Some(clock) = &self.village_clock {
                out.resource("VillageClock", clock)?;
            }
            out.component::<oxel_core::Npc>(sim, "Npc")?;
            out.component::<oxel_core::Schedule>(sim, "Schedule")?;
            out.component::<npc::Resident>(sim, "Resident")?;
            out.component::<npc::Anchor>(sim, "ActivityAnchor")?;
        }
        out.component::<Player>(sim, "Player")
    }
}

impl Demo {
    /// Toggles the door within reach on a Use press, then swings every door
    /// a tick in key order, each held back where its leaf would hit her.
    fn step_doors(
        &mut self,
        sim: &mut Sim,
        input: &InputFrame<Act>,
        player: &Player,
    ) -> anyhow::Result<()> {
        let feet = player.walker.body.feet;
        if input.pressed(Act::Use)
            && let Some(key) = oxel_core::door::nearest(sim, feet, village::USE_RANGE)
        {
            let entity = sim.entity(key).context("the door is gone")?;
            sim.world
                .get::<&mut Door>(entity)
                .context("the door has no Door component")?
                .toggle();
        }
        let mut characters = vec![player.walker.envelope()];
        characters.extend(hostiles::envelopes(sim));
        for r in sim.world.query::<&npc::Resident>().iter() {
            characters.push(r.walker.envelope());
        }
        let mut query = sim.world.query::<(&EntityKey, &mut Door)>();
        let mut doors: Vec<(EntityKey, &mut Door)> = query.iter().map(|(k, d)| (*k, d)).collect();
        doors.sort_by_key(|(k, _)| *k);
        for (key, door) in doors {
            self.physics.step_door_envelopes(key, door, &characters);
        }
        Ok(())
    }

    /// Starts a swing on a press when none is under way, with its sound at
    /// her shoulder, and steps the one under way.
    fn step_swing(&mut self, sim: &mut Sim, input: &InputFrame<Act>, player: &Player) {
        let walker = &player.walker;
        let (feet, facing) = (walker.body.feet, walker.facing);
        if input.pressed(Act::Swing) && self.swing.is_none() {
            self.swing = Some(Swing::new(SWING_TIMING, SWING_ARC));
            let shoulder = feet + DQuat::from_rotation_y(facing) * SWING_ARC.pivot;
            self.sounds.push(SoundEvent::at(sound::SWING, shoulder));
        }
        if let Some(swing) = &mut self.swing {
            let mut damages = oxel_core::Damages::new();
            for hit in swing.step(&mut self.physics, self.player, feet, facing) {
                if sim
                    .entity(hit.target)
                    .is_some_and(|e| sim.world.satisfies::<&oxel_core::hostile::Hostile>(e))
                {
                    damages.push(hit.target, Some(self.player), 40);
                }
            }
            damages.apply(sim);
            if swing.finished() {
                self.swing = None;
            }
        }
    }

    /// The tick's footsteps and splash, from how she moved from `before` to
    /// `after`: a step every [`STRIDE`] metres walked on the ground (louder
    /// at a run, splashing in water), and a splash when her feet enter water.
    fn step_sounds(&mut self, before: &Player, after: &Player, tick: Tick) {
        let body = &after.walker.body;
        let feet = body.feet;
        let wet = self.water.at(feet).is_some();
        if wet && !self.wet {
            self.sounds.push(SoundEvent::at(sound::SPLASH, feet));
        }
        self.wet = wet;
        if !body.grounded {
            return;
        }
        let moved = feet - before.walker.body.feet;
        self.stride += DVec2::new(moved.x, moved.z).length();
        if self.stride < STRIDE {
            return;
        }
        // One step a tick at most, however far she went.
        self.stride = (self.stride - STRIDE).min(STRIDE);
        let volume = match after.walker.gait {
            Gait::Idle | Gait::Walk => 0.5,
            Gait::Run => 0.8,
            Gait::Sprint => 1.0,
        };
        // Alternate feet sound a little apart.
        let pitch = if tick.0.is_multiple_of(2) { 1.0 } else { 0.94 };
        let (sound, volume, pitch) = if wet {
            (sound::SPLASH, volume * 0.4, pitch * 1.3)
        } else {
            (sound::STEP, volume, pitch)
        };
        self.sounds.push(SoundEvent {
            sound,
            pos: Some(feet),
            volume,
            pitch,
        });
    }

    fn step_player(&mut self, sim: &mut Sim, input: &InputFrame<Act>) -> anyhow::Result<()> {
        let entity = sim.entity(self.player).context("the player is gone")?;
        let mut player = *sim
            .world
            .get::<&Player>(entity)
            .context("the player has no Player component")?;
        let stride = Stride {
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
        };
        if input.pressed(Act::Turn) {
            player
                .walker
                .request_turn(player.walker.rig.yaw() + stride.look[0]);
        }
        self.camera = player.walker.step(
            &mut self.physics,
            &stride,
            &Gaits::default(),
            TURN_SPEED * TICK_DT,
        );
        player.eye = self.camera.pos;
        let anim = walker_anim(&player.walker);
        if anim != player.anim.current.anim {
            // The new clip starts with the snapshot this tick produces.
            let start = Tick(sim.tick.0 + 1);
            player.anim.play(Clip::new(anim, start), ANIM_FADE);
        }
        if player.walker.rig.mode() == oxel_core::CameraMode::ThirdPerson {
            let result = player.walker.probe_animation_ground_lod(
                &mut self.physics,
                player.ground,
                crate::sole_markers::SOLES,
                oxel_core::anim_state::GroundingRequest {
                    state: player.anim,
                    tick: Tick(sim.tick.0 + 1),
                    scale: 1.0,
                    planned: true,
                    active: true,
                    work_limit: 0,
                },
            );
            player.ground = result.pose;
        } else {
            player.ground = None;
            player.walker.clear_grounding();
        }
        *sim.world
            .get::<&mut Player>(entity)
            .context("the player has no Player component")? = player;
        // The carried light: before the eye in first person, beside the
        // hand in third (SPEC 7.7).
        // In third person it follows her clip at the tick of the snapshot
        // this tick produces, the one the renderer poses her at.
        let walker = &player.walker;
        let pos = match walker.rig.body_view(walker.body.feet) {
            BodyView::ShadowOnly => self.carry.first_person(&self.camera),
            BodyView::Drawn { .. } => {
                self.carry.third_person(
                    walker.body.feet,
                    walker.facing,
                    &player.anim,
                    Tick(sim.tick.0 + 1),
                ) - DVec3::Y * player.ground.map_or(0.0, |ground| ground.lowering)
            }
        };
        let lantern = sim.entity(self.lantern).context("the lantern is gone")?;
        sim.world
            .get::<&mut Lamp>(lantern)
            .context("the lantern has no Lamp component")?
            .pos = pos;
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use oxel_core::{DoorState, InputFrame, SimRunner};

    use super::*;

    fn frame(held: &[Act], look: [i32; 2]) -> InputFrame<Act> {
        let held = held.iter().fold(0, |m, a| m | (1 << a.index()));
        InputFrame::new(held, 0, look)
    }

    /// Walks with `held` for `ticks`, checking the body never overlaps a
    /// collider, and returns where it ends up.
    fn walk(runner: &mut SimRunner<Demo>, held: &[Act], look: [i32; 2], ticks: u32) -> DVec3 {
        for _ in 0..ticks {
            runner.step(&frame(held, look)).expect("tick");
            let feet = runner
                .game
                .player(&runner.sim)
                .expect("player")
                .walker
                .body
                .feet;
            // A capsule 1 cm thinner than the body, lifted 1 cm: touching is fine, sinking in isn't.
            let thin = Capsule {
                radius: BODY.radius - 0.01,
                height: BODY.height - 0.02,
            };
            let inside = runner
                .game
                .physics()
                .overlaps_capsule(thin, feet + DVec3::Y * 0.01);
            assert!(!inside, "the player sank into something at {feet}");
        }
        runner
            .game
            .player(&runner.sim)
            .expect("player")
            .walker
            .body
            .feet
    }

    #[test]
    fn sprint_and_walk_change_the_gait() {
        use oxel_physics::Gait;
        let set = Gaits::default();
        for (held, gait, speed) in [
            (&[Act::Forward][..], Gait::Run, set.run),
            (&[Act::Forward, Act::Sprint], Gait::Sprint, set.sprint),
            (&[Act::Forward, Act::Walk], Gait::Walk, set.walk),
        ] {
            let mut runner = SimRunner::<Demo>::new(0).expect("start");
            let start = runner.game.player(&runner.sim).expect("player").walker;
            let feet = walk(&mut runner, held, [0, 0], 30);
            let walker = runner.game.player(&runner.sim).expect("player").walker;
            assert_eq!(walker.gait, gait, "{held:?}");
            assert!(
                ((start.body.feet - feet).length() - speed / 2.0).abs() < 0.05,
                "{held:?}: {feet}"
            );
            let spent = gait == Gait::Sprint;
            assert_eq!(walker.stamina < start.stamina, spent, "{held:?}");
        }
    }

    #[test]
    fn each_gait_plays_its_clip_with_a_crossfade() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        let anim = |r: &SimRunner<Demo>| r.game.player(&r.sim).expect("player").anim;
        let first = anim(&runner);
        assert_eq!(first.current.anim, assets::anim::IDLE);
        assert_eq!(first.previous, None);
        let mut last = assets::anim::IDLE;
        for (held, want) in [
            (&[Act::Forward, Act::Walk][..], assets::anim::WALK),
            (&[Act::Forward], assets::anim::RUN),
            (&[Act::Forward, Act::Sprint], assets::anim::SPRINT),
            (&[], assets::anim::IDLE),
        ] {
            runner.step(&frame(held, [0, 0])).expect("tick");
            let state = anim(&runner);
            assert_eq!(state.current.anim, want, "{held:?}");
            assert_eq!(state.current.start, runner.sim.tick, "{held:?}");
            assert_eq!(state.fade, ANIM_FADE, "{held:?}");
            assert_eq!(state.previous.map(|c| c.anim), Some(last), "{held:?}");
            // Holding the gait keeps the clip playing from where it started.
            for _ in 0..20 {
                runner.step(&frame(held, [0, 0])).expect("tick");
            }
            assert_eq!(anim(&runner), state, "{held:?}");
            last = want;
        }
        // The snapshot draws the player as the woman with that state.
        let snap = runner.curr();
        let skinned = snap
            .instances
            .iter()
            .find_map(|i| i.skinned)
            .expect("the player is skinned");
        assert_eq!(skinned.body, assets::body::WOMAN);
        assert_eq!(skinned.anim, anim(&runner));
    }

    #[test]
    fn the_bow_viewmodel_follows_camera_mode() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        runner.step(&frame(&[Act::Bow], [0, 0])).expect("draw");
        runner.step(&frame(&[], [0, 0])).expect("release");
        let has_bow = |r: &SimRunner<Demo>| {
            r.curr()
                .viewmodel
                .iter()
                .any(|i| i.model == assets::model::BOW)
        };
        assert!(has_bow(&runner));
        let toggle = 1 << Act::Camera.index();
        runner
            .step(&InputFrame::new(toggle, toggle, [0, 0]))
            .expect("third person");
        assert!(runner.curr().viewmodel.is_empty());
        walk(&mut runner, &[], [0, 0], 60);
        assert!(runner.curr().viewmodel.is_empty());
        runner
            .step(&InputFrame::new(toggle, toggle, [0, 0]))
            .expect("first person");
        walk(&mut runner, &[], [0, 0], 60);
        assert!(has_bow(&runner));
    }

    /// The carried light sits before the eye in first person, with the arms
    /// and lantern in the viewmodel; in third person it moves with the body
    /// and the lantern is a world instance.
    #[test]
    fn the_lantern_is_carried() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        let carry = carry::carry();
        let lantern = |r: &SimRunner<Demo>| r.game.lantern(&r.sim).expect("lantern").pos;
        walk(&mut runner, &[Act::Forward], [5, 0], 30);
        assert_eq!(lantern(&runner), carry.first_person(&runner.game.camera));
        let snap = runner.curr();
        let keys: Vec<EntityKey> = snap.viewmodel.iter().map(|i| i.key).collect();
        assert_eq!(keys, [runner.game.player, runner.game.lantern]);
        let steady = InstanceFlags::HOLD | InstanceFlags::STEADY;
        assert!(
            snap.viewmodel[0]
                .flags
                .contains(InstanceFlags::ARMS | steady)
        );
        let player = runner.game.player;
        let body = move |s: &Snapshot| {
            *s.instances
                .iter()
                .find(|i| i.key == player)
                .expect("her body")
        };
        // Her first-person body holds steady too, so its shadow matches.
        assert!(body(snap).flags.contains(steady));
        assert!(snap.instances.iter().all(|i| i.key != runner.game.lantern));
        assert!(snap.attached.is_empty());
        let light = snap.lights.iter().find(|l| l.key == runner.game.lantern);
        assert!(light.is_some_and(|l| l.shadows && l.pos == lantern(&runner)));

        let toggle = 1 << Act::Camera.index();
        runner
            .step(&InputFrame::new(toggle, toggle, [0, 0]))
            .expect("tick");
        // Her clip tables are the demo's gait clips.
        let tables: Vec<AnimId> = carry.clips.iter().map(|c| c.anim).collect();
        let gaits = [Gait::Idle, Gait::Run, Gait::Sprint, Gait::Walk];
        assert_eq!(tables, gaits.map(gait_anim));
        let mut last = lantern(&runner);
        for _ in 0..3 {
            walk(&mut runner, &[Act::Forward], [0, 0], 20);
            let player = runner.game.player(&runner.sim).expect("player");
            let walker = player.walker;
            let pos = lantern(&runner);
            // The snapshot's tick, the one she is posed at.
            let tick = runner.curr().tick;
            let want = carry.third_person(walker.body.feet, walker.facing, &player.anim, tick);
            assert_eq!(pos, want);
            let rest = walker.body.feet + DQuat::from_rotation_y(walker.facing) * carry.body;
            assert!((pos - rest).length() > 0.05, "the light follows her run");
            assert!((pos - last).length() > 0.5, "{pos} after {last}");
            last = pos;
        }
        let snap = runner.curr();
        assert!(snap.viewmodel.is_empty());
        assert!(snap.instances.iter().all(|i| i.key != runner.game.lantern));
        // In third person only her arm holds, and the lantern hangs from her hand.
        let flags = body(snap).flags;
        assert!(flags.contains(InstanceFlags::HOLD) && !flags.contains(InstanceFlags::STEADY));
        let [held] = &snap.attached[..] else {
            panic!("one attached instance: {:?}", snap.attached)
        };
        assert_eq!(held.parent, runner.game.player);
        assert_eq!(held.bone, "hand_r");
        assert_eq!(held.instance.key, runner.game.lantern);
        assert_eq!(held.instance.model, assets::model::LANTERN);
        assert_eq!(held.instance.pos, carry.in_hand);
        assert_eq!(held.instance.rot, carry.in_hand_rot);
    }

    #[test]
    fn walls_and_props_hold_the_player() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        let start = runner
            .game
            .player(&runner.sim)
            .expect("player")
            .walker
            .body
            .feet;
        assert!(
            (start - DVec3::new(10.0, 0.0, 18.5)).length() < 0.01,
            "{start}"
        );
        // Through the doorway, up the dais and into the far wall (z = 4).
        let feet = walk(&mut runner, &[Act::Forward], [0, 0], 400);
        assert!((feet.z - (4.0 + BODY.radius)).abs() < 0.05, "{feet}");
        assert!((feet.y - 0.2).abs() < 0.03, "standing on the dais: {feet}");
        // Turn to the east wall (x = 16) and walk into it.
        // 13 counts a tick for 60 ticks at 0.002 rad a count: 1.56 rad, nearly a quarter turn right.
        walk(&mut runner, &[], [13, 0], 60);
        let feet = walk(&mut runner, &[Act::Forward], [0, 0], 300);
        // A boulder at (15.1, 4.8) stands in the way, short of the wall.
        assert!(
            feet.x > 14.0 && feet.x < 16.0 - BODY.radius + 0.01,
            "{feet}"
        );
        // Facing east, strafe right (+z): it slides around the boulder at
        // (14.6, 9.6) and stops against the partition at z = 11.8.
        let feet = walk(&mut runner, &[Act::Right], [0, 0], 400);
        let stop = 11.8 - BODY.radius;
        assert!(feet.z > stop - 0.05 && feet.z < stop + 0.01, "{feet}");
    }

    #[test]
    fn demo_save_and_load_round_trips() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        walk(&mut runner, &[Act::Forward], [0, 0], 30);
        let straight_dump = runner.dump().expect("dump");
        let saved = runner.save().expect("save");

        let loaded = SimRunner::<Demo>::load(&saved).expect("load");
        let loaded_dump = loaded.dump().expect("dump");
        assert_eq!(straight_dump, loaded_dump);
    }

    #[test]
    fn dialogue_cursor_and_quest_dump_resume_exactly() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        press(&mut runner, Act::Talk);
        let saved = runner.save().expect("save mid dialogue");
        let mut loaded = SimRunner::<Demo>::load(&saved).expect("restore cursor");
        assert_eq!(runner.dump().unwrap(), loaded.dump().unwrap());
        for r in [&mut runner, &mut loaded] {
            press(r, Act::ChooseFirst);
            let dump = r.dump().unwrap();
            assert!(dump.contains("welcomed"));
            assert!(dump.contains("Completed"));
            press(r, Act::ChooseFirst);
        }
        assert_eq!(runner.dump().unwrap(), loaded.dump().unwrap());
    }

    /// The story dump after accepting the gift, recorded before the story
    /// was parsed once and items went into the pack: neither changes it.
    #[test]
    fn accepting_the_gift_dumps_as_before_and_fills_the_pack() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        press(&mut runner, Act::Talk);
        press(&mut runner, Act::ChooseFirst);
        press(&mut runner, Act::ChooseFirst);
        let dump = runner.dump().unwrap();
        assert!(dump.contains(r#""Story": (quests: (quests: {"welcome": (stage: "gift", counts: [1], status: Completed)}, flags: {"welcomed": true}, items: {"token": 1}, journal: ["Collect the welcome token."], combat: []), dialogue: (dialogue: None, node: None)),"#), "{dump}");
        assert_eq!(runner.game.outfit().pack.count(outfit::TOKEN), 1);
    }

    /// L refuses the gift and fails the quest; a save taken after it loads
    /// and replays to identical dumps.
    #[test]
    fn refusing_fails_the_quest_and_resumes_exactly() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        press(&mut runner, Act::Talk);
        press(&mut runner, Act::ChooseSecond);
        let dump = runner.dump().unwrap();
        assert!(
            dump.contains(r#"{"welcome": (stage: "gift", counts: [0], status: Failed)}"#),
            "{dump}"
        );
        let saved = runner.save().expect("save");
        let mut loaded = SimRunner::<Demo>::load(&saved).expect("load");
        for r in [&mut runner, &mut loaded] {
            press(r, Act::Talk);
            // Only Leave is left: K takes it, and nothing is given.
            press(r, Act::ChooseFirst);
            assert_eq!(r.game.outfit().pack.count(outfit::TOKEN), 0);
        }
        assert_eq!(runner.dump().unwrap(), loaded.dump().unwrap());
        assert!(runner.dump().unwrap().contains("Failed"));
    }

    #[test]
    fn a_save_naming_an_unknown_prop_model_fails_to_load() {
        let runner = SimRunner::<Demo>::new(0).expect("start");
        let saved = runner.save().expect("save");
        let quoted = ASSETS
            .models
            .iter()
            .map(|m| format!("\"{}\"", m.name))
            .find(|q| saved.contains(q.as_str()))
            .expect("the demo saves at least one prop by model name");
        let edited = saved.replacen(quoted.as_str(), "\"no_such_model\"", 1);
        let err = match SimRunner::<Demo>::load(&edited) {
            Ok(_) => panic!("a save with an unknown prop model loaded"),
            Err(e) => format!("{e:#}"),
        };
        assert!(
            err.contains("unknown prop model \"no_such_model\"") && err.contains("Prop"),
            "{err}"
        );
    }

    /// Travel builds the yard and starts its clock, which runs one game day
    /// per `day_minutes`, faster under Hasten; the dump carries it and a save
    /// keeps it.
    #[test]
    fn the_yard_clock_runs_dumps_and_saves() {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        assert_eq!(runner.game.clock(), None);
        assert!(runner.curr().environment.sky.is_none());
        assert!(!runner.dump().expect("dump").contains("Clock"));

        let travel = 1 << Act::Travel.index();
        runner
            .step(&InputFrame::new(travel, travel, [0, 0]))
            .expect("tick");
        let start = runner.game.clock().expect("the clock starts in the yard");
        assert!(start.outside);
        // 9.5 h in the scene, one tick on at 24 game hours per 24 real minutes.
        let per_tick = 24.0 / (24.0 * 60.0) * TICK_DT;
        assert!((start.hour - (9.5 + per_tick)).abs() < 1e-12, "{start:?}");
        for _ in 0..59 {
            runner.step(&frame(&[], [0, 0])).expect("tick");
        }
        let hour = runner.game.clock().expect("clock").hour;
        assert!((hour - (9.5 + 60.0 * per_tick)).abs() < 1e-9, "{hour}");
        for _ in 0..60 {
            runner.step(&frame(&[Act::Hasten], [0, 0])).expect("tick");
        }
        let hastened = runner.game.clock().expect("clock").hour;
        assert!((hastened - hour - HASTEN).abs() < 1e-9, "{hastened}");

        let sky = runner.curr().environment.sky.expect("the yard has a sky");
        assert!(sky.sun.y > 0.0, "the sun is up at ten: {sky:?}");
        let dump = runner.dump().expect("dump");
        assert!(dump.contains("Clock"), "{dump}");

        let saved = runner.save().expect("save");
        let mut loaded = SimRunner::<Demo>::load(&saved).expect("load");
        assert_eq!(loaded.dump().expect("dump"), dump);
        assert_eq!(loaded.game.clock(), runner.game.clock());
        for r in [&mut runner, &mut loaded] {
            for _ in 0..30 {
                r.step(&frame(&[Act::Forward], [0, 0])).expect("tick");
            }
        }
        assert_eq!(loaded.dump().expect("dump"), runner.dump().expect("dump"));

        // Back to the gallery: the clock keeps its hour, the sky goes.
        runner
            .step(&InputFrame::new(travel, travel, [0, 0]))
            .expect("tick");
        let back = runner.game.clock().expect("clock");
        assert!(!back.outside);
        assert!(runner.curr().environment.sky.is_none());
    }

    fn press(runner: &mut SimRunner<Demo>, act: Act) {
        let bit = 1 << act.index();
        runner
            .step(&InputFrame::new(bit, bit, [0, 0]))
            .expect("tick");
    }

    fn feet(runner: &SimRunner<Demo>) -> DVec3 {
        runner
            .game
            .player(&runner.sim)
            .expect("player")
            .walker
            .body
            .feet
    }

    fn the_door(runner: &SimRunner<Demo>) -> Door {
        let mut query = runner.sim.world.query::<&Door>();
        let doors: Vec<Door> = query.iter().copied().collect();
        assert_eq!(doors.len(), 1, "the village has one door");
        doors[0]
    }

    /// Visits the village and walks up the path into the closed front door.
    fn at_the_door() -> SimRunner<Demo> {
        let mut runner = SimRunner::<Demo>::new(0).expect("start");
        press(&mut runner, Act::Visit);
        assert!(runner.game.at_village());
        walk(&mut runner, &[Act::Forward], [0, 0], 200);
        runner
    }

    /// The village's door holds her out while closed, swings open smoothly
    /// on Use, and lets her in, where the light is the cottage's: no sky,
    /// its ambient and fog. Going back out brings the sky back.
    #[test]
    fn the_front_door_opens_into_the_cottage() {
        let o = DVec3::new(32.0 * CHUNK_SIZE, 0.0, 0.0);
        let mut runner = at_the_door();
        let closed = the_door(&runner);
        assert_eq!(closed.state, DoorState::Closed);
        // Stopped by the leaf (its outer face at z 26.24), not by the doorway.
        let stop = feet(&runner) - o;
        assert!(
            (stop.z - (26.2 + 0.04 + BODY.radius)).abs() < 0.03,
            "{stop}"
        );
        let env = runner.curr().environment;
        assert!(env.sky.is_some(), "outside the sky is up");
        assert!(!runner.game.indoors().inside());
        assert!(runner.dump().expect("dump").contains("Door"));

        // Use: it swings open over half a second, never by more than twice
        // its average step in a tick.
        press(&mut runner, Act::Use);
        assert_eq!(the_door(&runner).state, DoorState::Opening);
        let mut last = the_door(&runner).angle();
        for _ in 0..40 {
            runner.step(&frame(&[], [0, 0])).expect("tick");
            let a = the_door(&runner).angle();
            assert!(a >= last && a - last <= 6.0 + 1e-9, "{last} -> {a}");
            last = a;
        }
        let open = the_door(&runner);
        assert_eq!((open.state, open.angle()), (DoorState::Open, 90.0));

        // In through the doorway, toward the table.
        let inside = walk(&mut runner, &[Act::Forward], [0, 0], 90) - o;
        assert!(inside.z < 24.0 && inside.z > 20.0, "{inside}");
        assert!(runner.game.indoors().inside());
        let env = runner.curr().environment;
        assert_eq!(env.sky, None);
        let room = village::cottage().environment;
        assert_eq!(env.ambient, room.ambient.map(|c| c * room.exposure));
        assert!(env.fog.is_some());
        let dump = runner.dump().expect("dump");
        assert!(
            dump.contains("Indoors") && dump.contains("InteriorSpace"),
            "{dump}"
        );

        // Back out: the sky returns, the indoor light goes.
        walk(&mut runner, &[Act::Back], [0, 0], 120);
        let env = runner.curr().environment;
        assert!(env.sky.is_some());
        assert!(!runner.game.indoors().inside());
    }

    /// Closing the door again shuts her out: walking at it from inside
    /// stops at the leaf's inner face.
    #[test]
    fn a_closed_door_stops_her_from_inside_too() {
        let o = DVec3::new(32.0 * CHUNK_SIZE, 0.0, 0.0);
        let mut runner = at_the_door();
        press(&mut runner, Act::Use);
        walk(&mut runner, &[], [0, 0], 40);
        // Inside, clear of the leaf's sweep (1.2 m about the hinge at x
        // 29.4) but within reach of the doorway's middle (1.6 m).
        let mut steps = 0;
        while feet(&runner).z - o.z > 24.75 {
            walk(&mut runner, &[Act::Forward], [0, 0], 1);
            steps += 1;
            assert!(steps < 200, "she never got in");
        }
        // Turn about and close it from inside; it swings toward her and shuts.
        walk(&mut runner, &[], [26, 0], 60);
        press(&mut runner, Act::Use);
        walk(&mut runner, &[], [0, 0], 40);
        assert_eq!(the_door(&runner).state, DoorState::Closed);
        let stop = walk(&mut runner, &[Act::Forward], [0, 0], 120) - o;
        assert!(
            (stop.z - (26.2 - 0.04 - BODY.radius)).abs() < 0.03,
            "{stop}"
        );
    }

    /// A save with the door halfway open loads with the same angle and
    /// state, and both runs go on identically.
    #[test]
    fn a_half_open_door_saves_and_loads_exactly() {
        let mut runner = at_the_door();
        press(&mut runner, Act::Use);
        walk(&mut runner, &[], [0, 0], 14);
        let half = the_door(&runner);
        assert_eq!(half.state, DoorState::Opening);
        assert!(
            half.angle() > 30.0 && half.angle() < 60.0,
            "{}",
            half.angle()
        );

        let saved = runner.save().expect("save");
        let mut loaded = SimRunner::<Demo>::load(&saved).expect("load");
        assert_eq!(the_door(&loaded), half);
        assert_eq!(loaded.dump().expect("dump"), runner.dump().expect("dump"));
        for r in [&mut runner, &mut loaded] {
            walk(r, &[Act::Forward], [0, 0], 90);
        }
        assert_eq!(loaded.dump().expect("dump"), runner.dump().expect("dump"));
        assert_eq!(loaded.curr().environment, runner.curr().environment);
        assert!(
            runner.game.indoors().inside(),
            "she walked in after the load"
        );
    }
}
