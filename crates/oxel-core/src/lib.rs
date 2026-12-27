//! Simulation core of the Oxel engine: tick loop, world, input, chunks and the headless runner.
//!
//! Nothing here depends on the GPU or a window. Simulation code must stay
//! deterministic: no hash-ordered collections, no wall-clock time, and
//! transcendental math only through `libm`. `clippy.toml` bans the std
//! versions it can name.

pub mod anim_state;
pub mod audio;
pub mod camera;
#[deprecated(note = "Use oxel_chunks for loading and oxel_core::scene for authored assets")]
pub mod chunk {
    pub use crate::scene::{CellKey, EDGE as CHUNK_SIZE, SceneSource as SceneChunks};
    pub use oxel_chunks::{
        Address as ChunkCoord, CubeSource as ChunkSource, Empty as NoChunks, LoadError as ChunkError,
        Residency as Chunks, View as ChunkView,
    };
}
pub use chunk::*;
pub mod dump;
pub mod flicker;
pub mod game;
pub mod input;
pub mod save;
pub mod scene;
pub mod sim;
pub mod snapshot;
#[cfg(feature = "weather")]
pub use oxel_weather as weather;
#[cfg(feature = "weather")]
const _: () = assert!(TICK_HZ == oxel_weather::TICK_HZ);

pub use glam;
pub use hecs;
pub use libm;

pub use anim_state::{AnimState, Clip};
pub use audio::{SoundEvent, SoundId};
pub use camera::{BodyView, CameraMode, FirstPersonRig, PlayerRig, ThirdPersonRig, turn_toward};
pub use dump::{Dump, DumpError};
pub use flicker::flicker;
pub use game::{Choice, Game, SimRunner};
pub use input::{
    Action, Command, InputError, InputFrame, InputScript, MAX_TICKS, Segment, check_actions,
};
pub use oxel_asset::rng::{self, Rng};
pub use save::{GameState, Registry, SaveError, SaveFile, SaveKind};
pub use scene::{CellKey, SceneSource};
pub use sim::{EntityKey, Sim, TICK_DT, TICK_HZ, Tick};
pub use snapshot::{
    Attached, CameraState, Carry, Environment, Fog, Garments, HeldOffsets, Instance, InstanceFlags,
    Line, PointLight, Skinned, Snapshot,
};
