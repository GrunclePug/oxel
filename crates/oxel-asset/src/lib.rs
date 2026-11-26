//! Text asset formats for the Oxel engine: parsing, validation, and mesh and texture building.
//!
//! A game keeps its assets as RON files under `assets/<kind>/<name>.ron` and
//! calls [`build::compile`] from its build script. That validates every file,
//! failing the build with locations on any problem, and generates typed ID
//! constants plus the embedded sources. At startup, [`AssetSet::build`] turns
//! the sources into meshes and textures.

pub mod anim;
pub mod body;
pub mod build;
pub mod building;
pub mod craft;
pub mod font;
pub mod format;
pub mod gather;
mod gltf_model;
pub mod library;
pub mod mesh;
pub mod model;
pub mod pbr;
pub mod rng;
pub mod skeleton;
pub mod story;
pub mod texture;

use serde::{Deserialize, Serialize};

pub use anim::{AnimData, Key, TrackData};
pub use body::{BodyData, BodyLevel, BodyLodData};
pub use font::{
    FontData, FontError, Glyph, GlyphBitmap, PositionedGlyph, TextLayout, compile_font_atlas,
};
pub use format::{Font as FontDef, GlyphDef};
pub use library::{
    AssetError, AssetErrors, AssetSet, FogData, LightData, MaterialData, ModelAsset, PaletteData,
    PropData, SceneData, SkyData,
};
pub use mesh::{MeshData, NO_TEXTURE, Surface, Vertex, surface_bits};
pub use model::{Collider, LodMesh};
pub use pbr::{
    MATERIAL_DENSITY, MATERIAL_MIPS, MATERIAL_SIZE, MAX_DEPTH, MaterialArray, MaterialError,
    MaterialMaps,
};
pub use skeleton::{BoneData, SkeletonData};
pub use texture::{LAYER_SIZE, MIP_LEVELS, TextureArray, TextureData, TextureError};

/// Index of a model in a game's asset set. Games get these as generated constants.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct ModelId(pub u32);

/// Index of a texture: its layer in the texture array.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct TextureId(pub u32);

/// Index of a material.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct MaterialId(pub u32);

/// Index of a palette.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct PaletteId(pub u32);

/// Index of a scene in a game's asset set.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct SceneId(pub u32);

/// Index of a skeleton in a game's asset set.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct SkeletonId(pub u32);

/// Index of an animation in a game's asset set.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct AnimId(pub u32);

/// Index of a skinned body in a game's asset set.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct BodyId(pub u32);

/// Index of a font in a game's asset set.
#[derive(
    Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize,
)]
pub struct FontId(pub u32);

/// A modular kit in name order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct KitId(pub u32);

/// A validated building blueprint in name order.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
pub struct BuildingId(pub u32);
