//! Text asset formats for the Oxel engine: parsing, validation, and mesh and texture building.
//!
//! A game keeps its assets as RON files under `assets/<kind>/<name>.ron` and
//! calls `build::compile` from its build script. That validates every file,
//! failing the build with locations on any problem, and generates typed ID
//! constants plus the embedded sources. At startup, `AssetSet::build` turns
//! the sources into meshes and textures. Disable the default `pipeline` feature
//! for just the text formats, typed IDs, scene data and random streams.
//! Enable `runtime` for built models, animations, materials and fonts without
//! the glTF and PNG importers.

#[cfg(feature = "runtime")]
pub mod anim;
#[cfg(feature = "runtime")]
pub mod body;
#[cfg(feature = "pipeline")]
pub mod build;
#[cfg(feature = "runtime")]
pub mod building;
#[cfg(feature = "runtime")]
pub mod font;
pub mod format;
#[cfg(feature = "pipeline")]
mod gltf_model;
#[cfg(feature = "runtime")]
pub mod icon;
#[cfg(feature = "pipeline")]
pub mod library;
#[cfg(feature = "runtime")]
pub mod mesh;
#[cfg(feature = "runtime")]
pub mod model;
#[cfg(feature = "runtime")]
pub mod pbr;
pub mod rng;
#[cfg(feature = "runtime")]
mod runtime;
mod scene;
#[cfg(feature = "runtime")]
pub mod skeleton;
#[cfg(feature = "runtime")]
pub mod texture;

use serde::{Deserialize, Serialize};

#[cfg(feature = "runtime")]
pub use anim::{AnimData, Key, TrackData};
#[cfg(feature = "runtime")]
pub use body::{BodyData, BodyLevel, BodyLodData};
#[cfg(feature = "runtime")]
pub use font::{
    FontData, FontError, Glyph, GlyphBitmap, PositionedGlyph, TextLayout, compile_font_atlas,
};
pub use format::{AtlasGlyphDef, Font as FontDef, GlyphDef};
#[cfg(feature = "runtime")]
pub use icon::{IconEntry, IconId, UiAtlas};
#[cfg(feature = "pipeline")]
pub use library::{AssetError, AssetErrors};
#[cfg(feature = "runtime")]
pub use mesh::{MeshData, NO_TEXTURE, Surface, Vertex, surface_bits};
#[cfg(feature = "runtime")]
pub use model::{Collider, LodMesh};
#[cfg(feature = "runtime")]
pub use pbr::{
    MATERIAL_DENSITY, MATERIAL_MIPS, MATERIAL_SIZE, MAX_DEPTH, MaterialArray, MaterialError,
    MaterialMaps,
};
#[cfg(feature = "runtime")]
pub use runtime::{AssetSet, MaterialData, ModelAsset, PaletteData};
pub use scene::{FogData, LightData, PropData, SceneData, SkyData};
#[cfg(feature = "runtime")]
pub use skeleton::{BoneData, SkeletonData};
#[cfg(feature = "runtime")]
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
