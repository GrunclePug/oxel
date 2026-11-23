//! Simulation core of the Oxel engine: tick loop, world, input, chunks and the headless runner.
//!
//! Nothing here depends on the GPU or a window. Simulation code must stay
//! deterministic: no hash-ordered collections, no wall-clock time, and
//! transcendental math only through `libm`. `clippy.toml` bans the std
//! versions it can name.

pub mod anim_state;
pub mod audio;
pub mod camera;
pub mod chunk;
pub mod combat;
pub mod crafting;
pub mod dialogue;
pub mod door;
pub mod dump;
pub mod fishing;
pub mod flicker;
pub mod game;
pub mod gather;
pub mod hostile;
pub mod input;
pub mod interior;
pub mod items;
pub mod npc;
pub mod quest;
pub mod save;
pub mod sim;
pub mod snapshot;
pub mod water;
pub mod weather;

pub use glam;
pub use hecs;
pub use libm;

pub use anim_state::{AnimState, Clip};
pub use audio::{SoundEvent, SoundId};
pub use camera::{BodyView, CameraMode, FirstPersonRig, PlayerRig, ThirdPersonRig, turn_toward};
pub use chunk::{
    CHUNK_SIZE, ChunkCoord, ChunkError, ChunkSource, ChunkView, Chunks, NoChunks, SceneChunks,
};
pub use combat::{Damage, Damages, Dealt, Died, Health};
pub use door::{Door, DoorState, Hinge};
pub use dump::{Dump, DumpError};
pub use flicker::flicker;
pub use game::{Choice, Game, SimRunner};
pub use input::{
    Action, Command, InputError, InputFrame, InputScript, MAX_TICKS, Segment, check_actions,
};
pub use interior::{Doorway, EnvironmentOverride, IndoorFog, Indoors, InteriorSpace};
pub use items::{
    EquipSlot, Equipment, Held, Inventory, ItemDef, ItemError, ItemEvent, ItemId, ItemLog,
    ItemTable, Stack,
};
pub use npc::{Activity, Npc, NpcState, Schedule, Slot};
pub use oxel_asset::rng::{self, Rng};
pub use save::{GameState, Registry, SaveError, SaveFile, SaveKind};
pub use sim::{EntityKey, Sim, TICK_DT, TICK_HZ, Tick};
pub use snapshot::{
    Attached, CameraState, Carry, Environment, Fog, Garments, HeldOffsets, Instance, InstanceFlags,
    PointLight, Skinned, Snapshot,
};
pub use water::{Area, Pool, River, RiverPoint, Water, WaterAt, WaterBody};
