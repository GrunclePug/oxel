//! Validated scene data shared by asset importers and simulations.

use crate::ModelId;
use crate::format::{Flicker, Transform};

/// A built scene. Positions are chunk-local metres.
#[derive(Clone, Debug, PartialEq)]
pub struct SceneData {
    /// The file's name.
    pub name: String,
    /// The chunk it fills.
    pub chunk: [i32; 3],
    /// Linear sky light, intensity applied.
    pub ambient: [f32; 3],
    /// Height fog.
    pub fog: Option<FogData>,
    /// An open sky, if the scene is outdoors.
    pub sky: Option<SkyData>,
    /// Where the player starts; scale is always 1.
    pub spawn: Transform,
    /// The brushes as one model, if there are any. Its colliders are the level's.
    pub brushes: Option<ModelId>,
    /// Placed models.
    pub props: Vec<PropData>,
    /// Point lights.
    pub lights: Vec<LightData>,
}

/// Height fog in linear colour.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct FogData {
    /// Linear colour.
    pub color: [f32; 3],
    /// Where it starts, in metres.
    pub start: f32,
    /// How far past `start` it hides about 95% at the floor.
    pub end: f32,
}

/// An open sky, checked: angles in degrees, hour in 0..24.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct SkyData {
    /// Local solar time the scene opens at, in hours.
    pub hour: f64,
    /// Real minutes per game day; 0 stops the clock.
    pub day_minutes: f64,
    /// Latitude in degrees.
    pub latitude: f64,
    /// The sun's declination in degrees.
    pub declination: f64,
    /// Yaw of north from -Z, in degrees.
    pub north: f64,
    /// Aerosol amount: 1 is a clear day.
    pub haze: f32,
    /// The sun's light above the atmosphere, in linear units.
    pub illuminance: f32,
}

/// A model placed in a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PropData {
    /// The model.
    pub model: ModelId,
    /// Where it stands; scale is the same on every axis.
    pub at: Transform,
}

/// A point light in a scene.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LightData {
    /// Chunk-local position.
    pub pos: [f32; 3],
    /// Linear colour, intensity applied.
    pub color: [f32; 3],
    /// Reach in metres.
    pub radius: f32,
    /// Casts shadows.
    pub shadows: bool,
    /// Flame flicker.
    pub flicker: Option<Flicker>,
}
