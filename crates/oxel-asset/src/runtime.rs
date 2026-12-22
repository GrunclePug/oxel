//! Built game assets shared by simulation and rendering.

use crate::model::bounding_sphere;
use crate::{
    AnimData, BodyData, Collider, FontData, FontId, LodMesh, MaterialMaps, MeshData, SceneData,
    SkeletonData, Surface, TextureData, UiAtlas,
};

/// A built material: how its faces are surfaced, and the one colour skinned
/// bodies (which have no texture coordinates) show it as.
#[derive(Clone, Debug, PartialEq)]
pub struct MaterialData {
    /// The surface model faces get.
    pub surface: Surface,
    /// Linear albedo: the flat colour, or the mean of the texture or base map.
    pub color: [f32; 3],
}

/// A model, built: its levels of detail and its bounding sphere.
#[derive(Clone, Debug, PartialEq)]
pub struct ModelAsset {
    /// The model's name.
    pub name: String,
    /// Levels of detail, full detail first.
    pub lods: Vec<LodMesh>,
    /// Centre of the bounding sphere at full detail, in model space.
    pub center: [f32; 3],
    /// Radius of the bounding sphere at full detail, in metres.
    pub radius: f32,
    /// Static collision shapes in model space.
    pub colliders: Vec<Collider>,
    /// The full-detail mesh at its base shape, before displacement,
    /// when the first level is displaced; `None` when the first level
    /// already is the base shape. Read it through [`ModelAsset::base_mesh`].
    pub base: Option<MeshData>,
}

impl ModelAsset {
    /// A single level of detail built from a game-supplied mesh, without colliders.
    pub fn from_mesh(name: impl Into<String>, mesh: MeshData) -> Self {
        let (center, radius) = bounding_sphere(&mesh);
        Self {
            name: name.into(),
            center,
            radius,
            colliders: Vec::new(),
            base: None,
            lods: vec![LodMesh {
                below_px: f32::INFINITY,
                mesh: Some(mesh),
            }],
        }
    }

    /// The full-detail mesh at its base shape, before displacement: the
    /// geometry simulation builds on (navigation), never the displaced
    /// render levels. `None` for a model whose first level draws nothing.
    pub fn base_mesh(&self) -> Option<&MeshData> {
        self.base
            .as_ref()
            .or_else(|| self.lods.first()?.mesh.as_ref())
    }
}

/// A palette's colours, in authored order.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct PaletteData {
    /// The palette's name.
    pub name: String,
    /// sRGB colours, alpha 255.
    pub colors: Vec<[u8; 4]>,
}

/// Everything a game hands the renderer: models indexed by `ModelId`,
/// textures indexed by `TextureId` (their texture array layer), map sets by
/// their material array layer, materials by `MaterialId`, and palettes by
/// `PaletteId`.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct AssetSet {
    /// Modular kits, in name order.
    pub kits: Vec<crate::building::Kit>,
    /// Validated building blueprints, in name order.
    pub buildings: Vec<crate::building::BuildingData>,
    /// Models.
    pub models: Vec<ModelAsset>,
    /// Textures.
    pub textures: Vec<TextureData>,
    /// Map sets in first-use order; shared layers carry the first material's
    /// name and cannot be looked up by material name.
    pub maps: Vec<MaterialMaps>,
    /// Materials, in name order.
    pub materials: Vec<MaterialData>,
    /// Palettes.
    pub palettes: Vec<PaletteData>,
    /// Scenes, in name order. After the models from files come each scene's
    /// seeded prop variants (`<model>#<seed>`) and its brushes (`scene/<name>`).
    pub scenes: Vec<SceneData>,
    /// Skeletons, in name order.
    pub skeletons: Vec<SkeletonData>,
    /// Animations, in name order.
    pub anims: Vec<AnimData>,
    /// Skinned bodies, in name order.
    pub bodies: Vec<BodyData>,
    /// Fonts, in name order.
    pub fonts: Vec<FontData>,
    /// Packed 2D UI icons loaded from `icon/*.png`.
    pub icons: UiAtlas,
}

impl AssetSet {
    /// Returns the default font, either the first loaded font or the built-in 8x16 font.
    pub fn default_font(&self) -> FontData {
        self.fonts
            .first()
            .cloned()
            .unwrap_or_else(FontData::default_font)
    }

    /// Returns the font with the given ID, if it exists.
    pub fn font(&self, id: FontId) -> Option<&FontData> {
        usize::try_from(id.0).ok().and_then(|i| self.fonts.get(i))
    }

    /// An asset set of single-level models made in code (test scenes).
    pub fn from_meshes(meshes: Vec<MeshData>, textures: Vec<TextureData>) -> Self {
        let models = meshes
            .into_iter()
            .enumerate()
            .map(|(i, mesh)| ModelAsset::from_mesh(format!("mesh{i}"), mesh))
            .collect();
        Self {
            kits: Vec::new(),
            buildings: Vec::new(),
            models,
            textures,
            maps: Vec::new(),
            materials: Vec::new(),
            palettes: Vec::new(),
            scenes: Vec::new(),
            skeletons: Vec::new(),
            anims: Vec::new(),
            bodies: Vec::new(),
            fonts: Vec::new(),
            icons: UiAtlas::empty(),
        }
    }
}
