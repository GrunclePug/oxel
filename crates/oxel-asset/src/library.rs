//! Parsing and validating a game's asset sources, and building the runtime asset set.
//!
//! Sources are `(path, text)` pairs, where the path is `<kind>/<name>.ron` and
//! the kind is one of [`KINDS`]; bodies' glTF meshes come beside them as
//! `(path, bytes)` binaries. Names are
//! lowercase letters, digits and underscores. IDs are positions in name order
//! within each kind, the same order the build script generates constants in.

use std::collections::{BTreeMap, BTreeSet};
use std::fmt;

use crate::anim::{AnimData, check as check_anim};
use crate::body::{BodyData, BodyMaterial, Loaded, load as load_body};
use crate::font::FontData;
use crate::format::{
    Alpha, Anim, Body, Flicker, Font as FontDef, Material, Model, Palette, Part, Scene, Shape,
    Skeleton, Texture, Transform, valid_keys,
};
use crate::mesh::{
    DITHER_SHIFT, FLAG_CUTOUT, FLAG_DITHER, FLAG_EMISSIVE, FLAG_PBR, FLAG_SKIN, MeshData,
    NO_TEXTURE, Surface, surface_bits,
};
use crate::model::{
    Collider, LodMesh, ModelError, bounding_sphere, build_base, build_model_with_displacement,
    colliders, signed_area,
};
use crate::pbr::{MATERIAL_DENSITY, MAX_DEPTH, MaterialMaps};
use crate::rng::Rng;
use crate::skeleton::{SkeletonData, check as check_skeleton};
use crate::texture::{TextureData, mean_linear, srgb_to_linear};
use crate::{FontId, MaterialId, ModelId, SkeletonId};

/// The asset kinds, in the order they're listed.
pub const KINDS: [&str; 11] = [
    "palette", "texture", "material", "model", "scene", "skeleton", "anim", "body", "font", "kit",
    "building",
];

/// One problem in one asset file, with a location.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct AssetError {
    /// The source path, such as `model/lamp_post.ron`.
    pub file: String,
    /// Line, from 1.
    pub line: usize,
    /// Column, from 1.
    pub col: usize,
    /// What's wrong.
    pub message: String,
}

impl fmt::Display for AssetError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "{}:{}:{}: {}",
            self.file, self.line, self.col, self.message
        )
    }
}

/// Every problem found in a set of sources.
#[derive(Clone, Debug, PartialEq, Eq, thiserror::Error)]
pub struct AssetErrors(pub Vec<AssetError>);

impl fmt::Display for AssetErrors {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        for (i, e) in self.0.iter().enumerate() {
            if i > 0 {
                writeln!(f)?;
            }
            write!(f, "{e}")?;
        }
        Ok(())
    }
}

/// The most textures a game may have: the texture array's layer limit.
pub const MAX_TEXTURES: usize = 256;
/// The most map sets a game may have: the material arrays' layer limit.
pub const MAX_MAP_SETS: usize = 256;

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
    /// The full-detail mesh at its base shape, before displacement (SPEC
    /// 9.5), when the first level is displaced; `None` when the first level
    /// already is the base shape. Read it through [`ModelAsset::base_mesh`].
    pub base: Option<MeshData>,
}

impl ModelAsset {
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

/// A built scene (SPEC 9.7). Positions are chunk-local metres.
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
            .map(|(i, mesh)| {
                let (center, radius) = bounding_sphere(&mesh);
                ModelAsset {
                    name: format!("mesh{i}"),
                    center,
                    radius,
                    colliders: Vec::new(),
                    base: None,
                    lods: vec![LodMesh {
                        below_px: f32::INFINITY,
                        mesh: Some(mesh),
                    }],
                }
            })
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
        }
    }

    /// Parses, validates and builds the assets in `sources`.
    ///
    /// # Errors
    ///
    /// Returns every problem found, each with a file, line and column.
    pub fn build(sources: &[(&str, &str)]) -> Result<Self, AssetErrors> {
        Self::build_with(sources, &[])
    }

    /// Like [`AssetSet::build`], with the binary files bodies and materials
    /// name (glTF meshes and map PNGs) as `(path, bytes)`, such as
    /// `("body/woman.glb", ...)` or `("material/stone.base.png", ...)`.
    ///
    /// # Errors
    ///
    /// Returns every problem found, each with a file, line and column.
    pub fn build_with(
        sources: &[(&str, &str)],
        binaries: &[(&str, &[u8])],
    ) -> Result<Self, AssetErrors> {
        Library::parse(sources, binaries)?.build()
    }
}

#[derive(Default)]
struct Library {
    kits: BTreeMap<String, (String, crate::building::Kit)>,
    buildings: BTreeMap<String, (String, crate::building::Building)>,
    palettes: BTreeMap<String, (String, Palette)>,
    textures: BTreeMap<String, (String, Texture)>,
    materials: BTreeMap<String, (String, Material)>,
    models: BTreeMap<String, (String, Model)>,
    scenes: BTreeMap<String, (String, Scene)>,
    skeletons: BTreeMap<String, (String, Skeleton)>,
    anims: BTreeMap<String, (String, Anim)>,
    bodies: BTreeMap<String, (String, Body)>,
    fonts: BTreeMap<String, (String, FontDef)>,
    binaries: BTreeMap<String, Vec<u8>>,
    texts: BTreeMap<String, String>,
}

/// The names of every asset, by kind, in ID order.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Names {
    /// `(kind, names)` for each kind in [`KINDS`] order.
    pub kinds: Vec<(&'static str, Vec<String>)>,
}

/// Validates `sources` and returns the asset names in ID order, for code generation.
///
/// # Errors
///
/// Returns every problem found.
pub fn validate(sources: &[(&str, &str)]) -> Result<Names, AssetErrors> {
    validate_with(sources, &[])
}

/// Like [`validate`], with the binary files bodies name, as for [`AssetSet::build_with`].
///
/// # Errors
///
/// Returns every problem found.
pub fn validate_with(
    sources: &[(&str, &str)],
    binaries: &[(&str, &[u8])],
) -> Result<Names, AssetErrors> {
    let lib = Library::parse(sources, binaries)?;
    lib.build()?;
    // Bodies bring their skeletons.
    let skeletons: BTreeSet<String> = lib
        .skeletons
        .keys()
        .chain(lib.bodies.keys())
        .cloned()
        .collect();
    Ok(Names {
        kinds: vec![
            ("palette", lib.palettes.keys().cloned().collect()),
            ("texture", lib.textures.keys().cloned().collect()),
            ("material", lib.materials.keys().cloned().collect()),
            ("model", lib.models.keys().cloned().collect()),
            ("scene", lib.scenes.keys().cloned().collect()),
            ("skeleton", skeletons.into_iter().collect()),
            ("anim", lib.anims.keys().cloned().collect()),
            ("body", lib.bodies.keys().cloned().collect()),
            ("font", lib.fonts.keys().cloned().collect()),
            ("kit", lib.kits.keys().cloned().collect()),
            ("building", lib.buildings.keys().cloned().collect()),
        ],
    })
}

/// Byte offsets where `needle` appears in `text` outside `//` comments.
fn find_all(text: &str, needle: &str) -> Vec<usize> {
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    let mut line_start = 0;
    for line in text.split_inclusive('\n') {
        // A `//` inside a string literal is rare in assets; treat it as a comment start anyway.
        let code = line.find("//").map_or(line, |c| &line[..c]);
        let mut from = 0;
        while let Some(at) = code[from..].find(needle) {
            out.push(line_start + from + at);
            from += at + needle.len().max(1);
        }
        line_start += line.len();
    }
    out
}

/// Byte offset of the first field named `name` outside comments: `name`
/// not preceded by an identifier character and followed by optional spaces
/// and a colon.
fn find_field(text: &str, name: &str) -> Option<usize> {
    find_all(text, name).into_iter().find(|&at| {
        let before = text[..at].chars().next_back();
        let after = text[at + name.len()..].trim_start_matches([' ', '\t']);
        !before.is_some_and(|c| c.is_alphanumeric() || c == '_') && after.starts_with(':')
    })
}

/// 1-based line and column of byte offset `at`.
fn position(text: &str, at: usize) -> (usize, usize) {
    let before = &text[..at];
    let line = before.matches('\n').count() + 1;
    let col = before[before.rfind('\n').map_or(0, |i| i + 1)..]
        .chars()
        .count()
        + 1;
    (line, col)
}

/// Where the `n`-th (from 0) appearance of `needle` outside comments is, or the start.
fn locate_nth(text: &str, needle: &str, n: usize) -> (usize, usize) {
    find_all(text, needle)
        .get(n)
        .map_or((1, 1), |&at| position(text, at))
}

/// The part definition `name: "<part>"`, or failing that the first mention of
/// its name. An unnamed scene brush is `brush<index>`: its `shape:`.
fn part_needle(file: &str, text: &str, part: &str) -> (String, usize) {
    let def = format!("name: {part:?}");
    if !find_all(text, &def).is_empty() {
        return (def, 0);
    }
    if file.starts_with("scene/")
        && let Some(n) = part.strip_prefix("brush").and_then(|n| n.parse().ok())
    {
        return ("shape:".into(), n);
    }
    (quoted(part), 0)
}

struct Report<'a> {
    errors: Vec<AssetError>,
    texts: &'a BTreeMap<String, String>,
}

impl Report<'_> {
    fn text(&self, file: &str) -> &str {
        self.texts.get(file).map_or("", String::as_str)
    }

    /// Records an error in `file`, located at the first appearance of `near` outside comments.
    fn at(&mut self, file: &str, near: &str, message: impl Into<String>) {
        self.nth(file, near, 0, message);
    }

    /// Records an error at the `n`-th appearance of `near`.
    fn nth(&mut self, file: &str, near: &str, n: usize, message: impl Into<String>) {
        let (line, col) = locate_nth(self.text(file), near, n);
        self.exact(file, line, col, message);
    }

    fn connection(&mut self, file: &str, index: usize, message: impl Into<String>) {
        self.entry(file, "connections", index, message);
    }

    /// Records an error at the `index`-th parenthesised entry of the list
    /// after the field `key` (`key:`, with any spaces before the colon).
    fn entry(&mut self, file: &str, key: &str, index: usize, message: impl Into<String>) {
        let text = self.text(file);
        let start = find_field(text, key).unwrap_or(0);
        let mut delimiters: Vec<_> = ["(", ")", "]"]
            .into_iter()
            .flat_map(|token| {
                find_all(text, token)
                    .into_iter()
                    .filter(move |at| *at > start)
                    .map(move |at| (at, token))
            })
            .collect();
        delimiters.sort_by_key(|(at, _)| *at);
        let (mut depth, mut entry, mut offset) = (0_usize, 0_usize, start);
        for (at, token) in delimiters {
            match token {
                "]" => break,
                "(" => {
                    if depth == 0 {
                        if entry == index {
                            offset = at;
                            break;
                        }
                        entry += 1;
                    }
                    depth += 1;
                }
                _ => depth = depth.saturating_sub(1),
            }
        }
        let (line, col) = position(text, offset);
        self.exact(file, line, col, message);
    }

    fn opening(&mut self, file: &str, name: &str, message: impl Into<String>) {
        let text = self.text(file);
        let start = find_all(text, "openings:").first().copied().unwrap_or(0);
        let offset = find_all(text, &format!("{name:?}:"))
            .into_iter()
            .find(|at| *at > start)
            .unwrap_or(start);
        let (line, col) = position(text, offset);
        self.exact(file, line, col, message);
    }

    fn socket(&mut self, file: &str, piece: &str, socket: &str, message: impl Into<String>) {
        let text = self.text(file);
        let start = find_all(text, &format!("{piece:?}:"))
            .first()
            .copied()
            .unwrap_or(0);
        let offset = find_all(text, &format!("{socket:?}:"))
            .into_iter()
            .find(|at| *at > start)
            .unwrap_or(start);
        let (line, col) = position(text, offset);
        self.exact(file, line, col, message);
    }

    /// Records an error at the definition of `part`.
    fn part(&mut self, file: &str, part: &str, message: impl Into<String>) {
        let (needle, n) = part_needle(file, self.text(file), part);
        self.nth(file, &needle, n, message);
    }

    fn exact(&mut self, file: &str, line: usize, col: usize, message: impl Into<String>) {
        self.errors.push(AssetError {
            file: file.to_string(),
            line,
            col,
            message: message.into(),
        });
    }
}

fn quoted(name: &str) -> String {
    format!("{name:?}")
}

fn valid_name(name: &str) -> bool {
    name.starts_with(|c: char| c.is_ascii_lowercase())
        && name
            .chars()
            .all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '_')
}

impl Library {
    fn parse(sources: &[(&str, &str)], binaries: &[(&str, &[u8])]) -> Result<Self, AssetErrors> {
        let mut lib = Self::default();
        let mut errors = Vec::new();
        for &(path, bytes) in binaries {
            let in_dir = |dir: &str, ext: &str| {
                path.strip_prefix(dir)
                    .is_some_and(|f| f.ends_with(ext) && !f.contains('/'))
            };
            if in_dir("body/", ".glb") || in_dir("model/", ".glb") || in_dir("material/", ".png") {
                lib.binaries.insert(path.to_string(), bytes.to_vec());
            } else {
                errors.push(AssetError {
                    file: path.to_string(),
                    line: 1,
                    col: 1,
                    message: "binary files are body/<name>.glb, model/<name>.glb, and material/<name>.png"
                        .into(),
                });
            }
        }
        for &(path, text) in sources {
            lib.texts.insert(path.to_string(), text.to_string());
            let err = |message: String, line: usize, col: usize| AssetError {
                file: path.to_string(),
                line,
                col,
                message,
            };
            let Some((kind, file)) = path.split_once('/') else {
                errors.push(err("asset paths are <kind>/<name>.ron".into(), 1, 1));
                continue;
            };
            let Some(name) = file.strip_suffix(".ron").filter(|n| valid_name(n)) else {
                errors.push(err(
                    format!("{file:?}: names start with a letter and use lowercase letters, digits and underscores, ending in .ron"),
                    1,
                    1,
                ));
                continue;
            };
            let parsed = match kind {
                "kit" => ron::from_str(text).map(|v| {
                    lib.kits.insert(name.into(), (path.into(), v));
                }),
                "building" => ron::from_str(text).map(|v| {
                    lib.buildings.insert(name.into(), (path.into(), v));
                }),
                "palette" => ron::from_str(text).map(|v| {
                    lib.palettes.insert(name.into(), (path.into(), v));
                }),
                "texture" => ron::from_str(text).map(|v| {
                    lib.textures.insert(name.into(), (path.into(), v));
                }),
                "material" => ron::from_str(text).map(|v| {
                    lib.materials.insert(name.into(), (path.into(), v));
                }),
                "model" => ron::from_str(text).map(|v| {
                    lib.models.insert(name.into(), (path.into(), v));
                }),
                "scene" => ron::from_str(text).map(|v| {
                    lib.scenes.insert(name.into(), (path.into(), v));
                }),
                "skeleton" => ron::from_str(text).map(|v| {
                    lib.skeletons.insert(name.into(), (path.into(), v));
                }),
                "anim" => ron::from_str(text).map(|v| {
                    lib.anims.insert(name.into(), (path.into(), v));
                }),
                "body" => ron::from_str(text).map(|v| {
                    lib.bodies.insert(name.into(), (path.into(), v));
                }),
                "font" => ron::from_str(text).map(|v| {
                    lib.fonts.insert(name.into(), (path.into(), v));
                }),
                _ => {
                    errors.push(err(
                        format!("unknown asset kind {kind:?}: use {}", KINDS.join(", ")),
                        1,
                        1,
                    ));
                    continue;
                }
            };
            if let Err(e) = parsed {
                errors.push(err(e.code.to_string(), e.span.start.line, e.span.start.col));
            }
        }
        if errors.is_empty() {
            Ok(lib)
        } else {
            Err(AssetErrors(errors))
        }
    }

    fn build(&self) -> Result<AssetSet, AssetErrors> {
        let mut r = Report {
            errors: Vec::new(),
            texts: &self.texts,
        };
        let colors = self.check_palettes(&mut r);
        let textures = self.check_textures(&mut r, &colors);
        let (surfaces, materials, maps) = self.check_materials(&mut r, &textures);
        self.check_models(&mut r);
        let mut bodies = self.load_bodies(&mut r, &surfaces);
        // Hand-written skeletons and the bodies' rigs, in name order.
        let mut sources: BTreeMap<&str, (&str, Option<&Skeleton>, bool)> = BTreeMap::new();
        for (name, (file, skeleton)) in &self.skeletons {
            sources.insert(name.as_str(), (file.as_str(), Some(skeleton), false));
        }
        for (name, file, loaded) in &bodies {
            if let Some((skeleton_file, _, _)) = sources.get(name) {
                r.exact(
                    skeleton_file,
                    1,
                    1,
                    format!(
                        "skeleton {name:?} clashes with {file}, which brings its own skeleton; rename one"
                    ),
                );
                continue;
            }
            sources.insert(name, (file, loaded.as_ref().map(|l| &l.skeleton), true));
        }
        let mut built = Vec::new();
        for (name, (file, skeleton, from_body)) in &sources {
            let Some(skeleton) = skeleton else {
                // A body that failed reports its own errors.
                built.push(None);
                continue;
            };
            match check_skeleton(name, skeleton) {
                Ok(s) => built.push(Some(s)),
                Err(problems) => {
                    built.push(None);
                    for (near, n, message) in problems {
                        if *from_body {
                            let mesh = self.bodies.get(*name).map_or("", |(_, b)| b.mesh.as_str());
                            r.at(
                                file,
                                &format!("mesh: {mesh:?}"),
                                format!("{mesh}: rig: {message}"),
                            );
                        } else {
                            r.nth(file, &near, n, message);
                        }
                    }
                }
            }
        }
        let by_name: BTreeMap<&str, (SkeletonId, Option<&SkeletonData>)> = sources
            .keys()
            .zip(&built)
            .zip(0u32..)
            .map(|((name, s), i)| (*name, (SkeletonId(i), s.as_ref())))
            .collect();
        for (name, _, loaded) in &mut bodies {
            if let (Some(l), Some(&(id, _))) = (loaded, by_name.get(*name)) {
                l.data.skeleton = id;
            }
        }
        let mut anims = Vec::new();
        for (name, (file, anim)) in &self.anims {
            match check_anim(name, anim, &by_name) {
                Ok(a) => anims.push(a),
                Err(problems) => {
                    for (near, n, message) in problems {
                        r.nth(file, &near, n, message);
                    }
                }
            }
        }
        let skeletons: Vec<SkeletonData> = built.into_iter().flatten().collect();
        let bodies: Vec<BodyData> = bodies
            .into_iter()
            .filter_map(|(_, _, l)| l.map(|l| l.data))
            .collect();
        if !r.errors.is_empty() {
            return Err(AssetErrors(r.errors));
        }
        let mut models = Vec::new();
        for (name, (file, model)) in &self.models {
            if let Some(m) =
                self.build_model_asset(&mut r, file, name, model, &surfaces, &maps, &textures)
            {
                models.push(m);
            }
        }
        let scenes = self.build_scenes(&mut r, &surfaces, &mut models);
        let mut buildings = Vec::new();
        for (file, kit) in self.kits.values() {
            if !matches!(kit.grid, 2.0 | 4.0) {
                r.at(file, "grid:", "kit grid must be 2 or 4 metres");
            }
            for (piece_name, piece) in &kit.pieces {
                if let crate::building::Collision::Box(bounds) = &piece.collision
                    && (!bounds
                        .iter()
                        .flatten()
                        .all(|v| v.is_finite() && v.abs() <= 1e4)
                        || !(0..3).all(|i| bounds[0][i] < bounds[1][i]))
                {
                    r.at(
                        file,
                        &quoted(piece_name),
                        "collision box bounds must be finite, ordered and within 10000 metres",
                    );
                }
                if !self.models.contains_key(&piece.model) {
                    r.at(file, &quoted(&piece.model), "kit model does not exist");
                }
                for (name, socket) in &piece.sockets {
                    if socket.facing > 3
                        || socket.pos.iter().any(|v| !v.is_finite() || v.abs() > 1e4)
                    {
                        r.socket(
                            file,
                            piece_name,
                            name,
                            "socket needs a finite position and facing 0 to 3",
                        );
                    }
                }
            }
        }
        for (name, (file, building)) in &self.buildings {
            let Some((_, kit)) = self.kits.get(&building.kit) else {
                r.at(file, &quoted(&building.kit), "kit does not exist");
                continue;
            };
            match crate::building::assemble(name, building, kit, &models) {
                Ok(b) => buildings.push(b),
                Err(errors) => {
                    for (site, message) in errors {
                        use crate::building::ErrorSite;
                        match site {
                            ErrorSite::Placement(index) => r.nth(file, "piece:", index, message),
                            ErrorSite::Connection(index) => r.connection(file, index, message),
                            ErrorSite::Join(index) => r.entry(file, "joins", index, message),
                            ErrorSite::Room(name) => r.at(file, &format!("{name:?}:"), message),
                            ErrorSite::Opening(name) => r.opening(file, &name, message),
                            ErrorSite::Kit => r.at(file, "kit:", message),
                        }
                    }
                }
            }
        }
        if !r.errors.is_empty() {
            return Err(AssetErrors(r.errors));
        }
        let palettes = self
            .palettes
            .iter()
            .map(|(name, (_, pal))| PaletteData {
                name: name.clone(),
                colors: pal
                    .colors
                    .iter()
                    .filter_map(|(_, hex)| parse_hex(hex))
                    .collect(),
            })
            .collect();

        let mut fonts = Vec::new();
        for (name, (file, font_def)) in &self.fonts {
            match FontData::from_def(name, font_def) {
                Ok(f) => fonts.push(f),
                Err(e) => match e.glyph() {
                    Some(c) => r.at(file, &format!("{c:?}"), e.to_string()),
                    None => r.at(file, "glyphs", e.to_string()),
                },
            }
        }
        if !r.errors.is_empty() {
            return Err(AssetErrors(r.errors));
        }

        Ok(AssetSet {
            kits: self.kits.values().map(|(_, k)| k.clone()).collect(),
            buildings,
            models,
            textures,
            maps,
            materials,
            palettes,
            scenes,
            skeletons,
            anims,
            bodies,
            fonts,
        })
    }

    /// Loads every body and its glTF, reporting problems in the body's file.
    fn load_bodies(
        &self,
        r: &mut Report<'_>,
        surfaces: &BTreeMap<String, Surface>,
    ) -> Vec<(&str, &str, Option<Loaded>)> {
        let materials: BTreeMap<String, BodyMaterial> = self
            .materials
            .keys()
            .zip((0u32..).map(MaterialId))
            .map(|(name, id)| {
                // A material that failed reports its own errors.
                let s = surfaces.get(name);
                let m = BodyMaterial {
                    id,
                    double_sided: s.is_some_and(|s| s.double_sided),
                    textured: s.is_some_and(|s| s.layer != NO_TEXTURE),
                };
                (name.clone(), m)
            })
            .collect();
        let mut out = Vec::new();
        for (name, (file, body)) in &self.bodies {
            let bytes = self
                .binaries
                .get(&format!("body/{}", body.mesh))
                .map(Vec::as_slice);
            match load_body(name, body, bytes, &materials) {
                Ok(l) => out.push((name.as_str(), file.as_str(), Some(l))),
                Err(problems) => {
                    for (near, n, message) in problems {
                        r.nth(file, &near, n, message);
                    }
                    out.push((name.as_str(), file.as_str(), None));
                }
            }
        }
        out
    }

    /// Palette colours by palette and colour name.
    fn check_palettes(&self, r: &mut Report<'_>) -> BTreeMap<String, BTreeMap<String, [u8; 4]>> {
        let mut out = BTreeMap::new();
        for (name, (file, pal)) in &self.palettes {
            let mut colors = BTreeMap::new();
            if pal.colors.is_empty() || pal.colors.len() > 256 {
                r.at(file, "colors", "a palette has 1 to 256 colours");
            }
            for (cname, hex) in &pal.colors {
                if colors.contains_key(cname) {
                    r.nth(
                        file,
                        &quoted(cname),
                        1,
                        format!("colour {cname:?} appears twice"),
                    );
                }
                match parse_hex(hex) {
                    Some(rgb) => {
                        colors.insert(cname.clone(), rgb);
                    }
                    None => r.at(
                        file,
                        &quoted(hex),
                        format!("{hex:?} isn't a #rrggbb colour"),
                    ),
                }
            }
            out.insert(name.clone(), colors);
        }
        out
    }

    fn check_textures(
        &self,
        r: &mut Report<'_>,
        palettes: &BTreeMap<String, BTreeMap<String, [u8; 4]>>,
    ) -> Vec<TextureData> {
        if self.textures.len() > MAX_TEXTURES
            && let Some((file, _)) = self.textures.values().nth(MAX_TEXTURES)
        {
            r.exact(
                file,
                1,
                1,
                format!("a game may have at most {MAX_TEXTURES} textures"),
            );
        }
        let mut out = Vec::new();
        for (file, tex) in self.textures.values() {
            let Some(colors) = palettes.get(&tex.palette) else {
                r.at(
                    file,
                    &quoted(&tex.palette),
                    format!("palette {:?} doesn't exist", tex.palette),
                );
                continue;
            };
            let mut keys = BTreeMap::new();
            for (ch, cname) in &tex.keys {
                let literal = format!("{ch:?}");
                if ch.is_whitespace() {
                    r.at(
                        file,
                        &literal,
                        format!("key {ch:?} is whitespace, which rows trim away"),
                    );
                }
                if keys.contains_key(ch) {
                    r.nth(file, &literal, 1, format!("key {ch:?} appears twice"));
                }
                match colors.get(cname) {
                    Some(&c) => {
                        keys.insert(*ch, c);
                    }
                    None => r.at(
                        file,
                        &quoted(cname),
                        format!("colour {cname:?} isn't in palette {:?}", tex.palette),
                    ),
                }
            }
            if let Some(t) = tex.transparent {
                if keys.contains_key(&t) || t.is_whitespace() {
                    r.at(
                        file,
                        "transparent",
                        format!("{t:?} can't be the transparent key"),
                    );
                }
                keys.insert(t, [0, 0, 0, 0]);
            }
            // Rows with their line and column in the file, to point at the exact texel.
            // The raw string starts on the `rows` line, so its line i is file line rows_line + i.
            let rows_line = locate_nth(r.text(file), "rows", 0).0;
            let rows: Vec<(usize, usize, &str)> = tex
                .rows
                .lines()
                .enumerate()
                .filter(|(_, l)| !l.trim().is_empty())
                .map(|(i, l)| {
                    let indent = l.chars().take_while(|c| c.is_whitespace()).count();
                    (rows_line + i, indent + 1, l.trim())
                })
                .collect();
            let width = rows.first().map_or(0, |r| r.2.chars().count());
            let ok = |n: usize| [8, 16, 32].contains(&n);
            if !ok(width) || !ok(rows.len()) {
                r.at(
                    file,
                    "rows",
                    format!(
                        "texture is {width}x{}: each side must be 8, 16 or 32",
                        rows.len()
                    ),
                );
                continue;
            }
            let mut pixels = Vec::with_capacity(width * rows.len());
            let mut bad = false;
            'rows: for &(line, col, row) in &rows {
                if row.chars().count() != width {
                    r.exact(
                        file,
                        line,
                        col,
                        format!("row is {} wide, the first is {width}", row.chars().count()),
                    );
                    bad = true;
                    break;
                }
                for (i, ch) in row.chars().enumerate() {
                    match keys.get(&ch) {
                        Some(&c) => pixels.push(c),
                        None => {
                            r.exact(file, line, col + i, format!("{ch:?} isn't a key"));
                            bad = true;
                            break 'rows;
                        }
                    }
                }
            }
            if !bad {
                out.push(TextureData {
                    width: u32::try_from(width).expect("at most 32"),
                    height: u32::try_from(rows.len()).expect("at most 32"),
                    pixels,
                });
            }
        }
        out
    }

    /// Builds every material: its surface by name, its data in name order,
    /// and unique map sets (material array layers) in first-occurrence order.
    /// Shared sets carry the first material's name; resolve maps by layer,
    /// not by material name.
    fn check_materials(
        &self,
        r: &mut Report<'_>,
        textures: &[TextureData],
    ) -> (
        BTreeMap<String, Surface>,
        Vec<MaterialData>,
        Vec<MaterialMaps>,
    ) {
        let layers: BTreeMap<&str, u32> = self
            .textures
            .keys()
            .enumerate()
            .map(|(i, n)| {
                (
                    n.as_str(),
                    u32::try_from(i).expect("fewer than 2^32 textures"),
                )
            })
            .collect();
        let mut out = BTreeMap::new();
        let mut data = Vec::new();
        let mut maps: Vec<MaterialMaps> = Vec::new();
        let mut map_layers = BTreeMap::new();
        for (name, (file, mat)) in &self.materials {
            let kinds = [
                mat.texture.is_some(),
                mat.color.is_some(),
                mat.base.is_some() || mat.surface.is_some(),
            ];
            if kinds.iter().filter(|&&k| k).count() != 1 {
                r.exact(
                    file,
                    1,
                    1,
                    "a material needs exactly one of texture, color, or base and surface maps",
                );
                continue;
            }
            let is_maps = kinds[2];
            if !is_maps {
                for (field, set) in [
                    ("height", mat.height.is_some()),
                    ("depth", mat.depth.is_some()),
                    ("displace", mat.displace.is_some()),
                ] {
                    if set {
                        r.at(
                            file,
                            &format!("{field}:"),
                            format!("{field} needs a map set (base and surface)"),
                        );
                    }
                }
            }
            for (field, v) in [("roughness", mat.roughness), ("metallic", mat.metallic)] {
                if is_maps && v.is_some() {
                    r.at(
                        file,
                        &format!("{field}:"),
                        format!("{field} comes from the surface map; remove it"),
                    );
                } else if v.is_some_and(|v| !(0.0..=1.0).contains(&v)) {
                    r.at(
                        file,
                        &format!("{field}:"),
                        format!("{field} must be 0 to 1"),
                    );
                }
            }
            if mat.color.is_some() {
                if mat.texel_density.is_some() {
                    r.at(file, "texel_density", "a flat colour has no texels");
                }
                if mat.alpha != Alpha::Opaque {
                    r.at(file, "alpha", "a flat colour is opaque");
                }
            }
            let density =
                mat.texel_density
                    .unwrap_or(if is_maps { MATERIAL_DENSITY } else { 16.0 });
            if !(density.is_finite() && density > 0.0 && density <= 1024.0) {
                r.at(
                    file,
                    "texel_density",
                    "texel_density must be above 0 and at most 1024",
                );
            }
            if let Alpha::Dither { level } = mat.alpha
                && !(1..=15).contains(&level)
            {
                r.at(file, "Dither", "dither level must be 1 to 15");
            }
            let (mut surface, color) = if let Some(texture) = &mat.texture {
                let Some(&layer) = layers.get(texture.as_str()) else {
                    r.at(
                        file,
                        &quoted(texture),
                        format!("texture {texture:?} doesn't exist"),
                    );
                    continue;
                };
                let color = textures
                    .get(usize::try_from(layer).expect("small"))
                    .map_or([1.0; 3], mean_linear);
                (Surface::textured(layer, density), color)
            } else if let Some(hex) = &mat.color {
                let Some(color) = linear(r, file, hex) else {
                    continue;
                };
                (Surface::flat(color), color)
            } else {
                let Some(m) = self.load_maps(r, file, name, mat) else {
                    continue;
                };
                // Compare source bytes, independent of file names. Depth belongs
                // to the GPU layer too; displacement scale belongs to the face.
                let bytes = |path: &str| self.binaries[&format!("material/{path}")].as_slice();
                let key = (
                    bytes(mat.base.as_deref().expect("validated base")),
                    bytes(mat.surface.as_deref().expect("validated surface")),
                    mat.height.as_deref().map(bytes),
                    m.depth.to_bits(),
                );
                let existing = map_layers.get(&key).copied();
                if existing.is_none() && maps.len() == MAX_MAP_SETS {
                    r.exact(
                        file,
                        1,
                        1,
                        format!("a game may have at most {MAX_MAP_SETS} map sets"),
                    );
                    continue;
                }
                let layer = existing
                    .unwrap_or_else(|| u32::try_from(maps.len()).expect("at most MAX_MAP_SETS"));
                let color = m.mean_linear();
                let mut s = Surface::textured(layer, density);
                s.flags |= FLAG_PBR;
                // Faces with a height map are displaced near (SPEC 9.5),
                // by `displace` times the depth.
                let scale = mat.displace.unwrap_or(1.0);
                s.displacement = crate::mesh::Displacement::from_maps(&m)
                    .filter(|_| scale > 0.0)
                    .map(|d| {
                        std::sync::Arc::new(crate::mesh::Displacement {
                            depth: d.depth * scale,
                            ..(*d).clone()
                        })
                    });
                if existing.is_none() {
                    map_layers.insert(key, layer);
                    maps.push(m);
                }
                (s, color)
            };
            surface.flags |= surface_bits(mat.roughness, mat.metallic);
            match mat.alpha {
                Alpha::Opaque => {}
                Alpha::Cutout => surface.flags |= FLAG_CUTOUT,
                Alpha::Dither { level } => {
                    surface.flags |= FLAG_CUTOUT | FLAG_DITHER | (u32::from(level) << DITHER_SHIFT);
                }
            }
            if mat.emissive {
                surface.flags |= FLAG_EMISSIVE;
            }
            if mat.foliage {
                surface.flags |= crate::mesh::FLAG_FOLIAGE;
            }
            if mat.skin {
                if mat.emissive {
                    r.at(
                        file,
                        "skin",
                        "an emissive material isn't lit, so it can't be skin",
                    );
                }
                surface.flags |= FLAG_SKIN;
            }
            surface.double_sided = mat.double_sided;
            out.insert(name.clone(), surface.clone());
            data.push(MaterialData { surface, color });
        }
        (out, data, maps)
    }

    /// Reads a material's map pair, reporting a missing or malformed map at
    /// its file name.
    fn load_maps(
        &self,
        r: &mut Report<'_>,
        file: &str,
        name: &str,
        mat: &Material,
    ) -> Option<MaterialMaps> {
        let mut bytes = Vec::new();
        let (Some(base), Some(surface)) = (&mat.base, &mat.surface) else {
            let field = if mat.base.is_none() {
                "base"
            } else {
                "surface"
            };
            r.exact(
                file,
                1,
                1,
                format!("a map set needs both base and surface; {field} is missing"),
            );
            return None;
        };
        for (field, map) in [("base", base), ("surface", surface)] {
            let Some(b) = self.binaries.get(&format!("material/{map}")) else {
                let message = if map.ends_with(".png") && !map.contains('/') {
                    format!("{field} map {map:?} doesn't exist beside {file}")
                } else {
                    format!(
                        "{field} map {map:?}: name a PNG file beside {file}, such as \"{name}.{field}.png\""
                    )
                };
                r.at(file, &quoted(map), message);
                return None;
            };
            bytes.push((map, b));
        }
        let m = match MaterialMaps::from_png(name, bytes[0].1, bytes[1].1) {
            Ok(m) => m,
            Err((which, e)) => {
                let map = if which == "base" {
                    bytes[0].0
                } else {
                    bytes[1].0
                };
                r.at(file, &quoted(map), format!("{which} map {map:?}: {e}"));
                return None;
            }
        };
        match (&mat.height, mat.depth) {
            (None, None) if mat.displace.is_some() => {
                r.at(file, "displace:", "displace needs a height map");
                None
            }
            (None, None) => Some(m),
            (Some(_), None) => {
                r.at(
                    file,
                    "height:",
                    "a height map needs depth: how deep its black lies, in metres",
                );
                None
            }
            (None, Some(_)) => {
                r.at(file, "depth:", "depth needs a height map");
                None
            }
            (Some(map), Some(depth)) => {
                let Some(b) = self.binaries.get(&format!("material/{map}")) else {
                    r.at(
                        file,
                        &quoted(map),
                        format!("height map {map:?} doesn't exist beside {file}"),
                    );
                    return None;
                };
                if !(depth.is_finite() && depth > 0.0 && depth <= MAX_DEPTH) {
                    r.at(
                        file,
                        "depth:",
                        format!("depth must be above 0 and at most {MAX_DEPTH} m"),
                    );
                    return None;
                }
                if let Some(k) = mat.displace
                    && !(k.is_finite() && k >= 0.0 && depth * k <= MAX_DEPTH)
                {
                    r.at(
                        file,
                        "displace:",
                        format!(
                            "displace must be 0 or more, and depth times it at most {MAX_DEPTH} m"
                        ),
                    );
                    return None;
                }
                match m.with_height(b, depth) {
                    Ok(m) => Some(m),
                    Err(e) => {
                        r.at(file, &quoted(map), format!("height map {map:?}: {e}"));
                        None
                    }
                }
            }
        }
    }

    fn check_models(&self, r: &mut Report<'_>) {
        for (file, model) in self.models.values() {
            self.check_model(r, file, model);
        }
    }

    /// Validates and builds every scene, appending each one's brush model to `models`.
    fn build_scenes(
        &self,
        r: &mut Report<'_>,
        surfaces: &BTreeMap<String, Surface>,
        models: &mut Vec<ModelAsset>,
    ) -> Vec<SceneData> {
        let index = |names: Vec<&String>, name: &str| {
            names
                .iter()
                .position(|n| n.as_str() == name)
                .and_then(|i| u32::try_from(i).ok())
        };
        let mut chunks: BTreeMap<[i32; 3], &str> = BTreeMap::new();
        let mut variants: BTreeMap<(String, u64), ModelId> = BTreeMap::new();
        let mut out = Vec::new();
        for (name, (file, scene)) in &self.scenes {
            let before = r.errors.len();
            if let Some(other) = chunks.insert(scene.chunk, name) {
                r.at(
                    file,
                    "chunk:",
                    format!("scene {other:?} already fills chunk {:?}", scene.chunk),
                );
            }
            let env = &scene.environment;
            let (ambient_hex, intensity) = &env.ambient;
            let ambient = linear(r, file, ambient_hex).map(|c| c.map(|v| v * intensity));
            if !(intensity.is_finite() && (0.0..=16.0).contains(intensity)) {
                r.at(file, "ambient:", "ambient intensity must be 0 to 16");
            }
            let fog = env.fog.as_ref().and_then(|f| {
                let ok = f.start.is_finite()
                    && f.end.is_finite()
                    && f.start >= 0.0
                    && f.end > f.start
                    && f.end <= 1e4;
                if !ok {
                    r.at(file, "fog:", "fog needs 0 <= start < end <= 10000");
                }
                let color = linear(r, file, &f.color)?;
                ok.then_some(FogData {
                    color,
                    start: f.start,
                    end: f.end,
                })
            });
            let sky = env.sky.as_ref().and_then(|s| {
                let ok = (0.0..24.0).contains(&s.hour)
                    && (0.0..=1e4).contains(&s.day_minutes)
                    && (-90.0..=90.0).contains(&s.latitude)
                    && (-23.5..=23.5).contains(&s.declination)
                    && (-360.0..=360.0).contains(&s.north)
                    && (0.0..=10.0).contains(&s.haze)
                    && s.illuminance > 0.0
                    && s.illuminance <= 1e3;
                if !ok {
                    r.at(
                        file,
                        "sky:",
                        "sky needs 0 <= hour < 24, 0 <= day_minutes <= 10000, |latitude| <= 90, \
                         |declination| <= 23.5, |north| <= 360, 0 <= haze <= 10, \
                         0 < illuminance <= 1000",
                    );
                }
                ok.then_some(SkyData {
                    hour: s.hour,
                    day_minutes: s.day_minutes,
                    latitude: s.latitude,
                    declination: s.declination,
                    north: s.north,
                    haze: s.haze,
                    illuminance: s.illuminance,
                })
            });
            let spawn = scene.spawn;
            if !placement_ok(&spawn) || spawn.scale != [1.0; 3] {
                r.at(
                    file,
                    "spawn:",
                    "spawn needs a finite position within 10 km and rotation, and no scale",
                );
            }
            let mut props = Vec::new();
            for (i, prop) in scene.props.iter().enumerate() {
                let [x, y, z] = prop.at.scale;
                if !placement_ok(&prop.at) || x != y || y != z || x <= 0.0 {
                    r.nth(
                        file,
                        "model:",
                        i,
                        "a prop needs a finite position within 10 km, a finite rotation, and the same positive scale on every axis",
                    );
                }
                match index(self.models.keys().collect(), &prop.model) {
                    Some(m) => {
                        let seeded = self.models[&prop.model]
                            .1
                            .parts
                            .iter()
                            .any(|p| matches!(p.shape, Shape::Rock { .. }));
                        if prop.generator_seed.is_some() && !seeded {
                            r.nth(
                                file,
                                "model:",
                                i,
                                format!(
                                    "model {:?} has no seeded shapes for generator_seed to change",
                                    prop.model
                                ),
                            );
                        }
                        props.push(PropData {
                            model: ModelId(m),
                            at: prop.at,
                        });
                    }
                    None => r.at(
                        file,
                        &quoted(&prop.model),
                        format!("model {:?} doesn't exist", prop.model),
                    ),
                }
            }
            let mut lights = Vec::new();
            for (i, light) in scene.lights.iter().enumerate() {
                let bad = |r: &mut Report<'_>, msg: &str| r.nth(file, "intensity:", i, msg);
                if !light.pos.iter().all(|v| v.is_finite() && v.abs() <= 1e4) {
                    bad(r, "a light's position must be finite, within 10 km");
                }
                if !(light.intensity.is_finite() && (0.0..=64.0).contains(&light.intensity)) {
                    bad(r, "a light's intensity must be 0 to 64");
                }
                if !(light.radius.is_finite() && light.radius > 0.0 && light.radius <= 1000.0) {
                    bad(r, "a light's radius must be above 0 and at most 1000 m");
                }
                if let Some(f) = light.flicker
                    && !(f.hz > 0.0 && f.hz <= 30.0 && (0.0..=1.0).contains(&f.depth))
                {
                    bad(r, "flicker needs 0 < hz <= 30 and depth 0 to 1");
                }
                if let Some(color) = linear(r, file, &light.color) {
                    lights.push(LightData {
                        pos: light.pos,
                        color: color.map(|c| c * light.intensity),
                        radius: light.radius,
                        shadows: light.shadows,
                        flicker: light.flicker,
                    });
                }
            }
            // The brushes are a model whose parts are named `brush<index>` unless named.
            let brush_model = Model {
                parts: scene
                    .brushes
                    .iter()
                    .enumerate()
                    .map(|(i, b)| Part {
                        name: if b.name.is_empty() {
                            format!("brush{i}")
                        } else {
                            b.name.clone()
                        },
                        shape: b.shape.clone(),
                        material: b.material.clone(),
                        at: b.at,
                        hidden: b.hidden,
                    })
                    .collect(),
                mesh: None,
                materials: BTreeMap::new(),
                lod: Vec::new(),
            };
            if !brush_model.parts.is_empty() {
                self.check_model(r, file, &brush_model);
            }
            if r.errors.len() > before {
                continue;
            }
            // Seeded props: one model per distinct model and seed.
            for (i, (prop, data)) in scene.props.iter().zip(&mut props).enumerate() {
                let Some(seed) = prop.generator_seed else {
                    continue;
                };
                let key = (prop.model.clone(), seed);
                if let Some(&id) = variants.get(&key) {
                    data.model = id;
                    continue;
                }
                let mut model = self.models[&prop.model].1.clone();
                for part in &mut model.parts {
                    if let Shape::Rock { seed: s, .. } = &mut part.shape {
                        *s = Rng::new(*s).fork(seed).next_u64();
                    }
                }
                let name = format!("{}#{seed}", prop.model);
                let Some(m) = build_one(r, file, &name, &model, surfaces) else {
                    r.nth(
                        file,
                        "model:",
                        i,
                        format!("{name}: this seed builds a model with the problems above"),
                    );
                    continue;
                };
                let id = ModelId(u32::try_from(models.len()).expect("model count fits in u32"));
                models.push(m);
                variants.insert(key, id);
                data.model = id;
            }
            let mut brushes = None;
            if !brush_model.parts.is_empty() {
                let model_name = format!("scene/{name}");
                let Some(m) = build_one(r, file, &model_name, &brush_model, surfaces) else {
                    continue;
                };
                brushes = Some(ModelId(
                    u32::try_from(models.len()).expect("model count fits in u32"),
                ));
                models.push(m);
            }
            out.push(SceneData {
                name: name.clone(),
                chunk: scene.chunk,
                ambient: ambient.expect("checked above"),
                fog,
                sky,
                spawn,
                brushes,
                props,
                lights,
            });
        }
        out
    }

    fn check_model(&self, r: &mut Report<'_>, file: &str, model: &Model) {
        if let Some(mesh) = &model.mesh {
            if !model.parts.is_empty() {
                r.at(file, "parts", "a glTF model uses mesh, not parts");
            }
            if !mesh.ends_with(".glb") || mesh.contains('/') {
                r.at(
                    file,
                    &quoted(mesh),
                    "model mesh must be a .glb file name in model/",
                );
            } else if !self.binaries.contains_key(&format!("model/{mesh}")) {
                r.at(
                    file,
                    &quoted(mesh),
                    format!("mesh {mesh:?} doesn't exist beside {file}"),
                );
            }
            if model.materials.is_empty() {
                r.at(
                    file,
                    "materials",
                    "a glTF model needs materials mapping its glTF materials",
                );
            }
            for mat in model.materials.values() {
                if !self.materials.contains_key(mat) {
                    r.at(
                        file,
                        &quoted(mat),
                        format!("material {mat:?} doesn't exist"),
                    );
                }
            }
            let mut last = f32::INFINITY;
            for (i, lod) in model.lod.iter().enumerate() {
                if !(lod.below_px > 0.0 && lod.below_px < last) {
                    r.nth(
                        file,
                        "below_px",
                        i,
                        "lod below_px values must be positive and decreasing",
                    );
                }
                last = lod.below_px;
                if lod.sides != 1.0 {
                    r.nth(file, "sides", i, "glTF model lod doesn't use sides");
                }
                if !lod.drop.is_empty() {
                    r.nth(file, "drop", i, "glTF model lod doesn't use drop");
                }
                if lod.cull {
                    if lod.mesh.is_some() {
                        r.nth(
                            file,
                            "cull",
                            i,
                            "a culled lod draws nothing, so it takes no mesh",
                        );
                    }
                } else {
                    match lod.mesh {
                        Some(k) if k >= 1 => {}
                        _ => r.nth(
                            file,
                            "below_px",
                            i,
                            "a non-culled glTF lod needs mesh: <k> with k >= 1",
                        ),
                    }
                }
            }
            return;
        }
        if !model.materials.is_empty() {
            r.at(
                file,
                "materials",
                "materials is only used on glTF models (with mesh: \"...\")",
            );
        }
        if model.parts.is_empty() {
            r.at(file, "parts", "a model needs at least one part");
        }
        let names: BTreeSet<&str> = model.parts.iter().map(|p| p.name.as_str()).collect();
        let mut seen = BTreeSet::new();
        for part in &model.parts {
            let p = part.name.as_str();
            if !seen.insert(p) {
                r.nth(
                    file,
                    &format!("name: {p:?}"),
                    1,
                    format!("part {p:?} appears twice"),
                );
            }
            if let Some(problem) = shape_problem(&part.shape) {
                r.part(file, p, format!("part {p:?}: {problem}"));
            }
            if let Some(src) = part.shape.source() {
                if !names.contains(src) {
                    r.at(
                        file,
                        &quoted(src),
                        format!("part {p:?} refers to missing part {src:?}"),
                    );
                }
                if !part.material.is_empty() {
                    r.part(
                        file,
                        p,
                        format!("part {p:?}: operations take their materials from their part"),
                    );
                }
            } else {
                let keys = valid_keys(&part.shape);
                for (face, material) in &part.material {
                    if !keys.contains(&face.as_str()) {
                        r.part(
                            file,
                            p,
                            format!(
                                "part {p:?} has no face {face:?}; it has {}",
                                keys.join(", ")
                            ),
                        );
                    }
                    if !self.materials.contains_key(material) {
                        r.at(
                            file,
                            &quoted(material),
                            format!("material {material:?} doesn't exist"),
                        );
                    }
                }
            }
            let at = &part.at;
            let finite = at
                .pos
                .iter()
                .chain(&at.rot)
                .chain(&at.scale)
                .all(|v| v.is_finite());
            if !finite || at.scale.contains(&0.0) || at.pos.iter().any(|v| v.abs() > 1e4) {
                r.part(
                    file,
                    p,
                    format!("part {p:?}: position, rotation and scale must be finite, within 10 km, with no zero scale"),
                );
            }
        }
        let mut last = f32::INFINITY;
        for (i, lod) in model.lod.iter().enumerate() {
            if !(lod.below_px > 0.0 && lod.below_px < last) {
                r.nth(
                    file,
                    "below_px",
                    i,
                    "lod below_px values must be positive and decreasing",
                );
            }
            last = lod.below_px;
            if !(lod.sides > 0.0 && lod.sides <= 1.0) {
                r.nth(
                    file,
                    "below_px",
                    i,
                    "lod sides must be above 0 and at most 1",
                );
            }
            if lod.mesh.is_some() {
                r.nth(
                    file,
                    "mesh",
                    i,
                    "lod mesh is only used on glTF models (with mesh: \"...\")",
                );
            }
            for d in &lod.drop {
                match model.parts.iter().find(|q| &q.name == d) {
                    None => r.at(file, &quoted(d), format!("lod drops missing part {d:?}")),
                    Some(q) if q.hidden => r.at(
                        file,
                        &quoted(d),
                        format!("lod drops hidden part {d:?}, which isn't drawn; drop the parts that use it"),
                    ),
                    Some(_) => {}
                }
            }
        }
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "internal asset build helper passes validated tables directly"
    )]
    fn build_model_asset(
        &self,
        r: &mut Report<'_>,
        file: &str,
        name: &str,
        model: &Model,
        surfaces: &BTreeMap<String, Surface>,
        maps: &[MaterialMaps],
        textures: &[TextureData],
    ) -> Option<ModelAsset> {
        if let Some(mesh) = &model.mesh {
            let bytes = self.binaries.get(&format!("model/{mesh}"))?;
            match crate::gltf_model::load(file, name, model, bytes, surfaces, maps, textures) {
                Ok(asset) => Some(asset),
                Err(problems) => {
                    for (near, n, msg) in problems {
                        r.nth(file, &near, n, msg);
                    }
                    None
                }
            }
        } else {
            build_one(r, file, name, model, surfaces)
        }
    }
}

/// A finite placement within 10 km.
fn placement_ok(at: &Transform) -> bool {
    at.pos.iter().all(|v| v.is_finite() && v.abs() <= 1e4)
        && at.rot.iter().chain(&at.scale).all(|v| v.is_finite())
}

/// The linear colour of `hex`, reporting it if it isn't `#rrggbb`.
fn linear(r: &mut Report<'_>, file: &str, hex: &str) -> Option<[f32; 3]> {
    let Some([red, green, blue, _]) = parse_hex(hex) else {
        r.at(
            file,
            &quoted(hex),
            format!("{hex:?} isn't a #rrggbb colour"),
        );
        return None;
    };
    // Linear values are in [0, 1]; f32 holds them to well under a byte step.
    Some([red, green, blue].map(|c| srgb_to_linear(c) as f32))
}

/// Builds one model, reporting its errors in `file`.
fn build_one(
    r: &mut Report<'_>,
    file: &str,
    name: &str,
    model: &Model,
    surfaces: &BTreeMap<String, Surface>,
) -> Option<ModelAsset> {
    let built = build_model_with_displacement(model, surfaces).and_then(|(lods, displaced)| {
        let base = if displaced {
            build_base(model, surfaces)?
        } else {
            None
        };
        Ok((lods, colliders(model)?, base))
    });
    match built {
        Ok((lods, colliders, base)) => {
            let (center, radius) = lods[0]
                .mesh
                .as_ref()
                .map_or(([0.0; 3], 0.0), bounding_sphere);
            Some(ModelAsset {
                name: name.to_string(),
                lods,
                center,
                radius,
                colliders,
                base,
            })
        }
        Err(e) => {
            match &e {
                ModelError::Cycle(p) | ModelError::BadPolygon(p) => r.part(file, p, e.to_string()),
                ModelError::NoMaterial { part, .. }
                | ModelError::UnusedKey { part, .. }
                | ModelError::TooBig { part, .. } => r.part(file, part, e.to_string()),
                ModelError::UnknownPart(p) => r.at(file, &quoted(p), e.to_string()),
                ModelError::UnknownMaterial(m) | ModelError::ExternalMesh(m) => {
                    r.at(file, &quoted(m), e.to_string())
                }
            }
            None
        }
    }
}

fn parse_hex(hex: &str) -> Option<[u8; 4]> {
    let h = hex.strip_prefix('#').filter(|h| h.len() == 6)?;
    let byte = |i: usize| u8::from_str_radix(h.get(i..i + 2)?, 16).ok();
    Some([byte(0)?, byte(2)?, byte(4)?, 255])
}

fn positive(v: f32) -> bool {
    v.is_finite() && v > 0.0 && v <= 1e4
}

/// What's wrong with a shape's parameters, if anything. Every length must be
/// finite and within 10 km, so nothing downstream sees NaN or infinity.
fn shape_problem(shape: &Shape) -> Option<String> {
    let sides_ok = |n: u32| (3..=64).contains(&n);
    match shape {
        Shape::Box { size } | Shape::Wedge { size } => (!size.iter().all(|&v| positive(v)))
            .then(|| "size must be positive, within 10 km".into()),
        Shape::Cylinder {
            radius,
            height,
            sides,
        }
        | Shape::Cone {
            radius,
            height,
            sides,
        } => {
            if !positive(*radius) || !positive(*height) {
                Some("radius and height must be positive, within 10 km".into())
            } else if !sides_ok(*sides) {
                Some("sides must be 3 to 64".into())
            } else {
                None
            }
        }
        Shape::Sphere {
            radius,
            sides,
            rings,
        } => {
            if !positive(*radius) {
                Some("radius must be positive, within 10 km".into())
            } else if !sides_ok(*sides) || !(2..=32).contains(rings) {
                Some("sides must be 3 to 64 and rings 2 to 32".into())
            } else {
                None
            }
        }
        Shape::Lathe { profile, sides } => {
            let bad_point = profile.iter().any(|p| {
                !p[0].is_finite()
                    || !p[1].is_finite()
                    || p[0] < 0.0
                    || p[0] > 1e4
                    || p[1].abs() > 1e4
            });
            // Closed along the axis, a profile running bottom to top around the
            // outside encloses positive area in the (radius, height) plane.
            let mut closed = profile.clone();
            closed.push([0.0, profile.last().map_or(0.0, |p| p[1])]);
            closed.push([0.0, profile.first().map_or(0.0, |p| p[1])]);
            if profile.len() < 2 {
                Some("a lathe profile needs at least 2 points".into())
            } else if bad_point {
                Some("profile radii must be 0 to 10 km and heights finite, within 10 km".into())
            } else if !sides_ok(*sides) {
                Some("sides must be 3 to 64".into())
            } else if signed_area(&closed) <= 0.0 {
                Some("the profile must run from bottom to top around the outside, enclosing some area".into())
            } else {
                None
            }
        }
        Shape::Card { size } => {
            if size.iter().all(|&v| positive(v)) {
                None
            } else {
                Some("card width and height must be positive, within 10 km".into())
            }
        }
        Shape::Extrude { outline, depth } => {
            let finite = outline
                .iter()
                .flatten()
                .all(|v| v.is_finite() && v.abs() <= 1e4);
            if !finite {
                Some("outline points must be finite, within 10 km".into())
            } else if outline.len() < 3 || signed_area(outline).abs() < 1e-9 {
                Some("an outline needs at least 3 points enclosing an area".into())
            } else if !positive(*depth) {
                Some("depth must be positive, within 10 km".into())
            } else {
                None
            }
        }
        Shape::Rock { size, detail, .. } => {
            if !positive(*size) {
                Some("size must be positive, within 10 km".into())
            } else if *detail > 3 {
                Some("detail must be 0 to 3".into())
            } else {
                None
            }
        }
        Shape::Array { count, step, .. } => {
            if !(1..=256).contains(count) {
                Some("count must be 1 to 256".into())
            } else if !step.iter().all(|v| v.is_finite() && v.abs() <= 1e4) {
                Some("step must be finite, within 10 km".into())
            } else {
                None
            }
        }
        Shape::Mirror { .. } => None,
    }
}

#[cfg(test)]
mod tests {
    #[test]
    fn foliage_cards_reject_invalid_dimensions() {
        use super::*;
        assert!(shape_problem(&Shape::Card { size: [2.0, 3.0] }).is_none());
        for value in [0.0, -1.0, f32::NAN, f32::INFINITY, 10001.0] {
            for size in [[value, 1.0], [1.0, value]] {
                assert!(shape_problem(&Shape::Card { size }).is_some());
            }
        }
    }
    use glam::Vec3;

    use super::*;

    const PALETTE: &str =
        r##"Palette(colors: [("void", "#14121a"), ("stone", "#5a5e66"), ("moss", "#4f6b3a")])"##;
    const TEXTURE: &str = r##"Texture(
    palette: "test",
    keys: [('.', "void"), ('#', "stone")],
    rows: r#"
        ##..##..
        #..#..#.
        ##..##..
        #..#..#.
        ##..##..
        #..#..#.
        ##..##..
        #..#..#.
    "#,
)"##;
    const MATERIAL: &str = r#"Material(texture: "stone")"#;
    const MODEL: &str = r#"Model(parts: [
    (name: "post", shape: Cylinder(radius: 0.1, height: 1.0, sides: 6), material: { "*": "stone" }),
])"#;

    fn sources<'a>(extra: &[(&'a str, &'a str)]) -> Vec<(&'a str, &'a str)> {
        let mut s = vec![
            ("palette/test.ron", PALETTE),
            ("texture/stone.ron", TEXTURE),
            ("material/stone.ron", MATERIAL),
            ("model/post.ron", MODEL),
        ];
        for &(path, text) in extra {
            s.retain(|(p, _)| *p != path);
            s.push((path, text));
        }
        s
    }

    #[test]
    fn builds_a_valid_set() {
        let set = AssetSet::build(&sources(&[])).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(set.textures.len(), 1);
        assert_eq!((set.textures[0].width, set.textures[0].height), (8, 8));
        assert_eq!(set.textures[0].pixels[0], [0x5a, 0x5e, 0x66, 255]);
        assert_eq!(set.models.len(), 1);
        assert!((set.models[0].radius - (0.1f32 * 0.1 + 0.25).sqrt()).abs() < 1e-4);
        assert_eq!(set.models[0].center, [0.0, 0.5, 0.0]);
        let names = validate(&sources(&[])).expect("valid");
        assert_eq!(names.kinds[3], ("model", vec!["post".to_string()]));
        assert_eq!(set.font(FontId(0)), None);
    }

    #[test]
    fn builds_a_text_font_and_locates_its_errors() {
        let font = r##"Font(
    line_height: 4,
    glyphs: [
        (ch: '?', rows: "
            ##
            .#
        "),
        (ch: 'I', rows: "
            #
            #
            #
        "),
    ],
)"##;
        let set =
            AssetSet::build(&sources(&[("font/tiny.ron", font)])).unwrap_or_else(|e| panic!("{e}"));
        let tiny = set.font(FontId(0)).expect("one font");
        assert_eq!(tiny.name, "tiny");
        assert_eq!(tiny.glyphs.len(), 2);
        assert_eq!(set.default_font().name, "tiny");
        // The glyph's ink is in the atlas, not a solid block.
        let g = tiny.glyphs[&'?'];
        let a = |x: u32, y: u32| {
            tiny.data[usize::try_from((y * tiny.width + x) * 4 + 3).expect("fits")]
        };
        assert_eq!(
            [a(g.rect[0], g.rect[1] + 1), a(g.rect[0] + 1, g.rect[1] + 1)],
            [0, 255]
        );

        let ragged = font.replace("            .#\n", "            .##\n");
        let err = AssetSet::build(&sources(&[("font/tiny.ron", &ragged)]))
            .expect_err("ragged")
            .to_string();
        assert!(
            err.contains("font/tiny.ron:4:14: glyph '?': rows must be equal length"),
            "{err}"
        );
    }

    const SCENE: &str = r##"Scene(
    chunk: (0, 0, 0),
    // Lit by its sky and lamps; no palette.
    environment: (
        ambient: ("#808080", 0.5),
        fog: Some((color: "#ffffff", start: 4.0, end: 20.0)),
        // Smooth light: no bands.
    ),
    spawn: (pos: (0.0, 0.0, 3.0), rot: (180.0, 0.0, 0.0)),
    brushes: [
        (shape: Box(size: (4.0, 0.2, 6.0)), at: (pos: (0.0, -0.1, 0.0)), material: { "*": "stone" }),
        (name: "step", shape: Wedge(size: (1.0, 0.5, 1.0)), material: { "*": "stone" }, hidden: true),
        (shape: Mirror(part: "step", axis: X)),
    ],
    props: [
        (model: "post", at: (pos: (1.0, 0.0, -2.0), scale: (2.0, 2.0, 2.0))),
    ],
    lights: [
        (pos: (0.0, 2.0, 0.0), color: "#ffffff", intensity: 2.0, radius: 8.0, shadows: true,
         flicker: Some((hz: 10.0, depth: 0.2, seed: 7))),
    ],
)"##;

    #[test]
    fn builds_scene_sky() {
        let text = SCENE.replace(
            "// Smooth light: no bands.",
            "sky: Some((hour: 6.5, day_minutes: 24.0, declination: -10.0, haze: 2.0)),",
        );
        let set = AssetSet::build(&sources(&[("scene/hall.ron", &text)]))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            set.scenes[0].sky,
            Some(SkyData {
                hour: 6.5,
                day_minutes: 24.0,
                latitude: 45.0,
                declination: -10.0,
                north: 0.0,
                haze: 2.0,
                illuminance: 8.0,
            })
        );
    }

    #[test]
    fn builds_scenes() {
        let set = AssetSet::build(&sources(&[("scene/hall.ron", SCENE)]))
            .unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(set.scenes.len(), 1);
        let scene = &set.scenes[0];
        assert_eq!(scene.name, "hall");
        // #808080 is 0.216 linear, at half intensity.
        assert!(
            (scene.ambient[0] - 0.2159 / 2.0).abs() < 1e-3,
            "{:?}",
            scene.ambient
        );
        let fog = scene.fog.expect("fog");
        assert_eq!((fog.color, fog.start, fog.end), ([1.0; 3], 4.0, 20.0));
        assert_eq!(scene.sky, None);
        assert_eq!(scene.spawn.rot, [180.0, 0.0, 0.0]);
        // The brushes are a model after the file's models.
        assert_eq!(scene.brushes, Some(ModelId(1)));
        let brushes = &set.models[1];
        assert_eq!(brushes.name, "scene/hall");
        // The floor box is a box collider; the mirrored wedge is one hull.
        assert_eq!(brushes.colliders.len(), 2);
        let Collider::Box { center, half, .. } = &brushes.colliders[0] else {
            panic!("box first: {:?}", brushes.colliders[0]);
        };
        assert_eq!(
            (*center, *half),
            (Vec3::new(0.0, -0.1, 0.0), Vec3::new(2.0, 0.1, 3.0))
        );
        let Collider::Hull { points } = &brushes.colliders[1] else {
            panic!("then a hull");
        };
        // The mirrored copy of the hidden wedge: two triangles and three quads.
        assert_eq!(points.len(), 2 * 3 + 3 * 4);
        assert_eq!(
            scene.props,
            vec![PropData {
                model: ModelId(0),
                at: Transform {
                    pos: [1.0, 0.0, -2.0],
                    rot: [0.0; 3],
                    scale: [2.0; 3],
                },
            }]
        );
        let light = scene.lights[0];
        assert_eq!(
            (light.color, light.radius, light.shadows),
            ([2.0; 3], 8.0, true)
        );
        assert_eq!(light.flicker.map(|f| f.seed), Some(7));
        let names = validate(&sources(&[("scene/hall.ron", SCENE)])).expect("valid");
        assert_eq!(names.kinds[4], ("scene", vec!["hall".to_string()]));
    }

    #[test]
    fn seeded_props_build_one_variant_per_seed() {
        let rock = r#"Model(parts: [(name: "r", shape: Rock(seed: 5, size: 0.6, detail: 1), material: { "*": "stone" })])"#;
        let scene = SCENE.replace(
            "    props: [\n",
            "    props: [\n        (model: \"rock\", generator_seed: Some(11)),\n        (model: \"rock\", generator_seed: Some(12)),\n        (model: \"rock\", generator_seed: Some(11)),\n        (model: \"rock\", generator_seed: Some(9223372036854775819)),\n        (model: \"rock\"),\n",
        );
        let set = AssetSet::build(&sources(&[
            ("model/rock.ron", rock),
            ("scene/hall.ron", &scene),
        ]))
        .unwrap_or_else(|e| panic!("{e}"));
        let ids: Vec<u32> = set.scenes[0].props.iter().map(|p| p.model.0).collect();
        // post, rock; then rock#11, rock#12, rock#(11 + 2^63); then the brushes.
        assert_eq!(ids, vec![2, 3, 2, 4, 1, 0]);
        assert_eq!(set.models[2].name, "rock#11");
        assert_eq!(set.models[3].name, "rock#12");
        assert_eq!(set.scenes[0].brushes, Some(ModelId(5)));
        let mesh = |i: usize| set.models[i].lods[0].mesh.clone().expect("mesh");
        assert_ne!(mesh(1), mesh(2));
        assert_ne!(mesh(2), mesh(3));
        // Seeds that differ only in the top bit still differ.
        assert_ne!(mesh(2), mesh(4));
        // A seed on a model with nothing seeded is an error.
        let bad = SCENE.replace(
            "(model: \"post\",",
            "(model: \"post\", generator_seed: Some(3),",
        );
        let err = AssetSet::build(&sources(&[("scene/hall.ron", &bad)]))
            .expect_err("no rocks")
            .to_string();
        assert!(
            err.contains("scene/hall.ron:16:10: model \"post\" has no seeded shapes"),
            "{err}"
        );
    }

    #[test]
    fn model_colliders_are_boxes_and_hulls() {
        let set = AssetSet::build(&sources(&[])).expect("valid");
        // The post is a six-sided cylinder: 6 quads and two hexagons.
        let [Collider::Hull { points }] = set.models[0].colliders.as_slice() else {
            panic!("{:?}", set.models[0].colliders);
        };
        assert_eq!(points.len(), 6 * 4 + 2 * 6);
        // A rotated, scaled box keeps its rotation and scaled half size.
        let model = r#"Model(parts: [(name: "b", shape: Box(size: (1.0, 2.0, 3.0)), material: { "*": "stone" }, at: (pos: (1.0, 0.0, 0.0), rot: (90.0, 0.0, 0.0), scale: (2.0, 1.0, -1.0)))])"#;
        let set = AssetSet::build(&sources(&[("model/post.ron", model)])).expect("valid");
        let [Collider::Box { center, rot, half }] = set.models[0].colliders.as_slice() else {
            panic!("{:?}", set.models[0].colliders);
        };
        assert_eq!(*center, Vec3::X);
        assert_eq!(*half, Vec3::new(1.0, 1.0, 1.5));
        assert!((*rot * Vec3::X - Vec3::NEG_Z).length() < 1e-6, "{rot}");
    }

    #[test]
    fn scene_errors_point_at_the_problem() {
        let cases = [
            (
                // The palette renderer's fields are gone.
                SCENE.replace(
                    "// Lit by its sky and lamps; no palette.",
                    "palette: \"test\",",
                ),
                "scene/hall.ron:3:5: Unexpected field named `palette`",
            ),
            (
                SCENE.replace("// Smooth light: no bands.", "bands: 4,"),
                "scene/hall.ron:7:9: Unexpected field named `bands`",
            ),
            (
                SCENE.replace("end: 20.0)", "end: 20.0, steps: 8)"),
                "scene/hall.ron:6:61: Unexpected field named `steps`",
            ),
            (
                SCENE.replace("model: \"post\"", "model: \"statue\""),
                "scene/hall.ron:16:17: model \"statue\" doesn't exist",
            ),
            (
                SCENE.replace("scale: (2.0, 2.0, 2.0)", "scale: (2.0, 1.0, 2.0)"),
                "scene/hall.ron:16:10: a prop needs",
            ),
            (
                SCENE.replace("radius: 8.0", "radius: 0.0"),
                "scene/hall.ron:19:50: a light's radius",
            ),
            (
                SCENE.replace("depth: 0.2", "depth: 1.5"),
                "scene/hall.ron:19:50: flicker needs",
            ),
            (
                SCENE.replace("\"#ffffff\", intensity", "\"#fff\", intensity"),
                "scene/hall.ron:19:39: \"#fff\" isn't a #rrggbb colour",
            ),
            (
                SCENE.replace("start: 4.0", "start: 30.0"),
                "scene/hall.ron:6:9: fog needs",
            ),
            (
                SCENE.replace("// Smooth light: no bands.", "sky: Some((hour: 24.0)),"),
                "scene/hall.ron:7:9: sky needs",
            ),
            (
                SCENE.replace(
                    "// Smooth light: no bands.",
                    "sky: Some((hour: 6.0, latitude: 95.0)),",
                ),
                "scene/hall.ron:7:9: sky needs",
            ),
            (
                SCENE.replace(
                    "rot: (180.0, 0.0, 0.0))",
                    "rot: (180.0, 0.0, 0.0), scale: (2.0, 2.0, 2.0))",
                ),
                "scene/hall.ron:9:5: spawn needs",
            ),
            // An unnamed brush is located by its index.
            (
                SCENE.replace(
                    "(shape: Mirror(part: \"step\", axis: X))",
                    "(shape: Mirror(part: \"step\", axis: X), material: { \"*\": \"stone\" })",
                ),
                "scene/hall.ron:13:10: part \"brush2\": operations take",
            ),
            (
                SCENE.replace(
                    "(shape: Box(size: (4.0, 0.2, 6.0))",
                    "(shape: Box(size: (4.0, 0.0, 6.0))",
                ),
                "scene/hall.ron:11:10: part \"brush0\": size must be positive",
            ),
            (
                SCENE.replace("\"*\": \"stone\" }, hidden", "\"*\": \"gold\" }, hidden"),
                "scene/hall.ron:12:78: material \"gold\" doesn't exist",
            ),
        ];
        for (text, want) in &cases {
            let err = AssetSet::build(&sources(&[("scene/hall.ron", text)]))
                .expect_err(want)
                .to_string();
            assert!(err.contains(want), "{err:?} lacks {want:?}");
        }
        // Two scenes can't fill one chunk.
        let err = AssetSet::build(&sources(&[("scene/a.ron", SCENE), ("scene/b.ron", SCENE)]))
            .expect_err("same chunk")
            .to_string();
        assert!(
            err.contains("scene/b.ron:2:5: scene \"a\" already fills chunk [0, 0, 0]"),
            "{err}"
        );
    }

    #[test]
    fn errors_point_at_the_problem() {
        let bad_model = "Model(parts: [\n    (name: \"post\", shape: Box(size: (1.0, 1.0, 1.0)), material: { \"*\": \"gold\" }),\n])";
        let short_row = TEXTURE.replace("#..#..#.\n    \"#", "#..#..#\n    \"#");
        let cases: Vec<(&str, String, &str)> = vec![
            ("model/post.ron", bad_model.to_string(), "model/post.ron:2:72: material \"gold\" doesn't exist"),
            ("model/post.ron", "Model(parts: [(name: \"p\", shape: Box(size: (1.0, 1.0)))])".into(), "model/post.ron:1:"),
            ("model/post.ron", "Model(parts: [], typo: 1)".into(), "typo"),
            ("material/stone.ron", "Material(texture: \"marble\")".into(), "material/stone.ron:1:19: texture \"marble\" doesn't exist"),
            ("texture/stone.ron", TEXTURE.replace("\"stone\")", "\"granite\")"), "colour \"granite\" isn't in palette"),
            ("texture/stone.ron", short_row, "row is 7 wide"),
            ("texture/stone.ron", TEXTURE.replace("##..##..\n        #..#..#.\n    \"#", "\n    \"#"), "texture is 8x6"),
            ("palette/test.ron", PALETTE.replace("#4f6b3a", "#4f6b3"), "isn't a #rrggbb colour"),
            ("palette/test.ron", "Palette(colors: [], ramps: [])".into(), "Unexpected field named `ramps`"),
            ("material/stone.ron", "Material(texture: \"stone\", color: \"#ffffff\")".into(), "material/stone.ron:1:1: a material needs exactly one of"),
            ("material/stone.ron", "Material()".into(), "material/stone.ron:1:1: a material needs exactly one of"),
            ("material/stone.ron", "Material(color: \"#fff\")".into(), "material/stone.ron:1:17: \"#fff\" isn't a #rrggbb colour"),
            ("material/stone.ron", "Material(color: \"#ffffff\", roughness: 1.5)".into(), "material/stone.ron:1:28: roughness must be 0 to 1"),
            ("material/stone.ron", "Material(color: \"#ffffff\", alpha: Cutout)".into(), "material/stone.ron:1:28: a flat colour is opaque"),
            ("material/stone.ron", "Material(base: \"stone.base.png\", surface: \"stone.surface.png\")".into(), "material/stone.ron:1:16: base map \"stone.base.png\" doesn't exist beside material/stone.ron"),
            ("material/stone.ron", "Material(base: \"stone.base.png\")".into(), "a map set needs both base and surface; surface is missing"),
            ("model/post.ron", "Model(parts: [(name: \"p\", shape: Box(size: (1.0, 1.0, 1.0)), material: { \"lid\": \"stone\", \"*\": \"stone\" })])".into(), "has no face \"lid\""),
            ("model/post.ron", "Model(parts: [(name: \"p\", shape: Box(size: (1.0, 1.0, 1.0)), material: { \"top\": \"stone\" })])".into(), "face \"+x\" has no material"),
            ("model/post.ron", "Model(parts: [(name: \"m\", shape: Mirror(part: \"q\", axis: X))])".into(), "missing part \"q\""),
            ("model/post.ron", "Model(parts: [(name: \"a\", shape: Mirror(part: \"b\", axis: X)), (name: \"b\", shape: Mirror(part: \"a\", axis: X))])".into(), "refers to itself"),
            ("model/post.ron", "Model(parts: [(name: \"c\", shape: Cylinder(radius: 0.1, height: 1.0, sides: 2), material: { \"*\": \"stone\" })])".into(), "sides must be 3 to 64"),
            ("model/post.ron", "Model(parts: [(name: \"c\", shape: Box(size: (1.0, 1.0, 1.0)), material: { \"*\": \"stone\" })], lod: [(below_px: 10), (below_px: 20)])".into(), "decreasing"),
            ("model/Post.ron", MODEL.into(), "names start with a letter"),
            ("models/post.ron", MODEL.into(), "unknown asset kind"),
        ];
        for (path, text, want) in &cases {
            let mut s = sources(&[]);
            if path.starts_with("model/") && *path != "model/post.ron"
                || path.starts_with("models/")
            {
                s.retain(|(p, _)| *p != "model/post.ron");
            }
            s.retain(|(p, _)| p != path);
            s.push((path, text.as_str()));
            let err = AssetSet::build(&s).expect_err(path).to_string();
            assert!(err.contains(want), "{path}: {err:?} lacks {want:?}");
        }
    }

    /// A `w` x `h` PNG of one colour, RGBA or (with three channels) RGB.
    fn png_of(w: u32, h: u32, px: &[u8]) -> Vec<u8> {
        let mut out = Vec::new();
        let mut enc = png::Encoder::new(&mut out, w, h);
        enc.set_color(if px.len() == 4 {
            png::ColorType::Rgba
        } else {
            png::ColorType::Rgb
        });
        enc.set_depth(png::BitDepth::Eight);
        let data: Vec<u8> = (0..w * h).flat_map(|_| px.iter().copied()).collect();
        enc.write_header()
            .and_then(|mut w| w.write_image_data(&data))
            .expect("encode");
        out
    }

    const MAPS: &str = r#"Material(base: "rock.base.png", surface: "rock.surface.png")"#;

    #[test]
    fn identical_map_files_share_layers_and_distinct_sets_reach_limit() {
        let surface = png_of(1, 1, &[128, 128, 77, 0]);
        let bases: Vec<_> = (0..=MAX_MAP_SETS)
            .map(|i| {
                png_of(
                    1,
                    1,
                    &[
                        u8::try_from(i % 256).unwrap(),
                        u8::try_from(i / 256).unwrap(),
                        0,
                        255,
                    ],
                )
            })
            .collect();
        let files: Vec<_> = (0..=MAX_MAP_SETS)
            .map(|i| {
                (
                    format!("material/m{i:03}.ron"),
                    format!("Material(base: \"m{i:03}.png\", surface: \"s.png\")"),
                )
            })
            .collect();
        let names: Vec<_> = (0..=MAX_MAP_SETS)
            .map(|i| format!("material/m{i:03}.png"))
            .collect();
        for count in [200, MAX_MAP_SETS, MAX_MAP_SETS + 1] {
            let src: Vec<_> = files[..count]
                .iter()
                .map(|(n, s)| (n.as_str(), s.as_str()))
                .collect();
            let mut bins: Vec<_> = names[..count]
                .iter()
                .zip(&bases)
                .map(|(n, b)| (n.as_str(), b.as_slice()))
                .collect();
            bins.push(("material/s.png", &surface));
            let result = AssetSet::build_with(&src, &bins);
            if count <= MAX_MAP_SETS {
                assert_eq!(result.unwrap().maps.len(), count);
            } else {
                assert_eq!(
                    result.unwrap_err().to_string(),
                    "material/m256.ron:1:1: a game may have at most 256 map sets"
                );
            }
        }
        let src = [
            (
                "material/a.ron",
                "Material(base: \"a.png\", surface: \"s.png\")",
            ),
            (
                "material/b.ron",
                "Material(base: \"b.png\", surface: \"s.png\")",
            ),
            (
                "material/c.ron",
                "Material(base: \"c.png\", surface: \"s.png\")",
            ),
        ];
        let bins = [
            ("material/a.png", bases[0].as_slice()),
            ("material/b.png", bases[0].as_slice()),
            ("material/c.png", bases[1].as_slice()),
            ("material/s.png", surface.as_slice()),
        ];
        let set = AssetSet::build_with(&src, &bins).unwrap();
        assert_eq!(set.maps.len(), 2);
        assert_eq!(
            set.materials
                .iter()
                .map(|m| m.surface.layer)
                .collect::<Vec<_>>(),
            [0, 0, 1]
        );
    }

    #[test]
    fn map_sets_and_flat_colours_build() {
        let base = png_of(16, 16, &[255, 255, 255, 200]);
        let surface = png_of(16, 16, &[128, 128, 77, 0]);
        let flat = r##"Material(color: "#ffffff", roughness: 0.35, metallic: 1.0)"##;
        let src = sources(&[("material/rock.ron", MAPS), ("material/brass.ron", flat)]);
        let bins: [(&str, &[u8]); 2] = [
            ("material/rock.base.png", &base),
            ("material/rock.surface.png", &surface),
        ];
        let set = AssetSet::build_with(&src, &bins).unwrap_or_else(|e| panic!("{e}"));
        // One map set, in material name order: brass, rock, stone.
        assert_eq!(set.maps.len(), 1);
        let m = &set.maps[0];
        assert_eq!((m.name.as_str(), m.size), ("rock", 16));
        assert_eq!((m.ao[0], m.roughness[0], m.metallic[0]), (200, 77, 0));
        // The normal's z is rebuilt: (128, 128) is straight out.
        assert_eq!(m.normal[0], [128, 128, 255]);
        let [brass, rock, stone] = set.materials.as_slice() else {
            panic!("{:?}", set.materials);
        };
        assert_eq!(rock.surface.layer, 0);
        assert_eq!(rock.surface.flags, FLAG_PBR);
        assert_eq!(rock.surface.density, MATERIAL_DENSITY);
        assert_eq!(rock.color, [1.0; 3]);
        assert_eq!(brass.surface.layer, crate::NO_TEXTURE);
        assert_eq!(brass.surface.flags, surface_bits(Some(0.35), Some(1.0)));
        assert_eq!(brass.surface.flags >> 24, 255);
        assert_eq!((brass.surface.flags >> 16) & 255, 89);
        // The text texture's layer and mean colour (half #14121a, half #5a5e66).
        assert_eq!((stone.surface.layer, stone.surface.flags), (0, 0));
        assert!(
            stone.color[0] > 0.0 && stone.color[0] < 0.11,
            "{:?}",
            stone.color
        );

        // A map set may cut out by its base alpha, and be shaded as skin.
        let hair = r#"Material(base: "rock.base.png", surface: "rock.surface.png", alpha: Cutout, skin: true)"#;
        let src = sources(&[("material/rock.ron", hair)]);
        let set = AssetSet::build_with(&src, &bins).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!(
            set.materials[0].surface.flags,
            FLAG_PBR | FLAG_CUTOUT | FLAG_SKIN
        );
        let leaf = r#"Material(texture: "stone", alpha: Dither(level: 14), double_sided: true, foliage: true)"#;
        let set = AssetSet::build(&sources(&[("material/leaf.ron", leaf)])).unwrap();
        let leaf = set
            .materials
            .iter()
            .find(|m| m.surface.flags & crate::mesh::FLAG_FOLIAGE != 0)
            .unwrap();
        assert_eq!(
            leaf.surface.flags & (FLAG_CUTOUT | FLAG_DITHER),
            FLAG_CUTOUT | FLAG_DITHER
        );
        assert!(leaf.surface.double_sided);
        let glow = r##"Material(color: "#ffffff", emissive: true, skin: true)"##;
        let err = AssetSet::build(&sources(&[("material/glow.ron", glow)]))
            .expect_err("emissive skin")
            .to_string();
        assert!(
            err.contains(
                "material/glow.ron:1:44: an emissive material isn't lit, so it can't be skin"
            ),
            "{err}"
        );
    }

    #[test]
    fn bad_map_sets_name_the_file_and_field() {
        let good = png_of(16, 16, &[255, 255, 255, 255]);
        let cases: Vec<(Vec<u8>, Vec<u8>, &str)> = vec![
            (
                png_of(16, 8, &[1, 2, 3, 4]),
                good.clone(),
                "material/rock.ron:1:16: base map \"rock.base.png\": 16x8: maps must be square",
            ),
            (
                good.clone(),
                png_of(8, 8, &[1, 2, 3, 4]),
                "material/rock.ron:1:42: surface map \"rock.surface.png\": 8x8: the base map is 16x16",
            ),
            (
                png_of(1024, 1024, &[1, 2, 3, 4]),
                good.clone(),
                "base map \"rock.base.png\": 1024x1024: maps must be square, a power of two from 1 to 512",
            ),
            (
                good.clone(),
                png_of(16, 16, &[1, 2, 3]),
                "material/rock.ron:1:42: surface map \"rock.surface.png\": want 8-bit RGBA, found Rgb",
            ),
            (
                b"not a png".to_vec(),
                good.clone(),
                "material/rock.ron:1:16: base map \"rock.base.png\": not a PNG",
            ),
        ];
        for (base, surface, want) in &cases {
            let src = sources(&[("material/rock.ron", MAPS)]);
            let bins: [(&str, &[u8]); 2] = [
                ("material/rock.base.png", base),
                ("material/rock.surface.png", surface),
            ];
            let err = AssetSet::build_with(&src, &bins)
                .expect_err(want)
                .to_string();
            assert!(err.contains(want), "{err:?} lacks {want:?}");
        }
        // Roughness comes from the surface map.
        let src = sources(&[(
            "material/rock.ron",
            r#"Material(base: "rock.base.png", surface: "rock.surface.png", roughness: 0.5)"#,
        )]);
        let bins: [(&str, &[u8]); 2] = [
            ("material/rock.base.png", &good),
            ("material/rock.surface.png", &good),
        ];
        let err = AssetSet::build_with(&src, &bins)
            .expect_err("roughness")
            .to_string();
        assert!(
            err.contains("material/rock.ron:1:62: roughness comes from the surface map"),
            "{err}"
        );
        // Height maps need depth, depth needs a height map, both need a map set.
        let grey = crate::pbr::encode_grey(16, &[100; 256]);
        let rgba = png_of(16, 16, &[1, 2, 3, 4]);
        let set =
            |h: &str| format!(r#"Material(base: "rock.base.png", surface: "rock.surface.png"{h})"#);
        let cases = [
            (
                set(r#", height: "rock.height.png""#),
                &grey,
                "material/rock.ron:1:62: a height map needs depth",
            ),
            (
                set(", depth: 0.03"),
                &grey,
                "material/rock.ron:1:62: depth needs a height map",
            ),
            (
                set(r#", height: "no.png", depth: 0.03"#),
                &grey,
                "height map \"no.png\" doesn't exist beside material/rock.ron",
            ),
            (
                set(r#", height: "rock.height.png", depth: 0.5"#),
                &grey,
                "material/rock.ron:1:89: depth must be above 0 and at most 0.1 m",
            ),
            (
                set(r#", height: "rock.height.png", depth: 0.03"#),
                &rgba,
                "height map \"rock.height.png\": want 8-bit greyscale",
            ),
            (
                r##"Material(color: "#ffffff", depth: 0.03)"##.to_string(),
                &grey,
                "material/rock.ron:1:28: depth needs a map set",
            ),
            (
                set(r#", height: "rock.height.png", depth: 0.04, displace: 3.0"#),
                &grey,
                "displace must be 0 or more, and depth times it at most 0.1 m",
            ),
            (
                set(r#", height: "rock.height.png", depth: 0.04, displace: -1.0"#),
                &grey,
                "displace must be 0 or more",
            ),
            (set(", displace: 2.0"), &grey, "displace needs a height map"),
            (
                r##"Material(color: "#ffffff", displace: 2.0)"##.to_string(),
                &grey,
                "displace needs a map set",
            ),
        ];
        for (text, height, want) in &cases {
            let src = sources(&[("material/rock.ron", text.as_str())]);
            let bins: [(&str, &[u8]); 3] = [
                ("material/rock.base.png", &good),
                ("material/rock.surface.png", &good),
                ("material/rock.height.png", height),
            ];
            let err = AssetSet::build_with(&src, &bins)
                .expect_err(want)
                .to_string();
            assert!(err.contains(want), "{err:?} lacks {want:?}");
        }
        let text = set(r#", height: "rock.height.png", depth: 0.03"#);
        let src = sources(&[("material/rock.ron", text.as_str())]);
        let bins: [(&str, &[u8]); 3] = [
            ("material/rock.base.png", &good),
            ("material/rock.surface.png", &good),
            ("material/rock.height.png", &grey),
        ];
        let built = AssetSet::build_with(&src, &bins).unwrap_or_else(|e| panic!("{e}"));
        assert_eq!((built.maps[0].height[0], built.maps[0].depth), (100, 0.03));
        let depth = |m: &AssetSet| {
            m.materials[0]
                .surface
                .displacement
                .as_ref()
                .map(|d| d.depth)
        };
        assert_eq!(depth(&built), Some(0.03), "displace defaults to 1");
        // displace scales the displaced depth, not the parallax depth; 0 is off.
        for (k, want) in [("2.5", Some(0.075)), ("0.0", None)] {
            let text = set(&format!(
                r#", height: "rock.height.png", depth: 0.03, displace: {k}"#
            ));
            let src = sources(&[("material/rock.ron", text.as_str())]);
            let built = AssetSet::build_with(&src, &bins).unwrap_or_else(|e| panic!("{e}"));
            assert_eq!(built.maps[0].depth, 0.03);
            assert_eq!(depth(&built).map(|d| (d * 1e4).round() / 1e4), want, "{k}");
            let model: Model = ron::from_str(r#"(parts: [(name: "wall", shape: Box(size: (1.0, 1.0, 1.0)), material: {"*": "rock"})])"#).expect("model");
            let surfaces = BTreeMap::from([("rock".into(), built.materials[0].surface.clone())]);
            let (_, displaced) = build_model_with_displacement(&model, &surfaces).expect("builds");
            assert_eq!(displaced, want.is_some(), "displace {k}");
        }
        // Binary files live only beside bodies and materials.
        let bins: [(&str, &[u8]); 1] = [("texture/rock.png", &good)];
        let err = AssetSet::build_with(&sources(&[]), &bins)
            .expect_err("misplaced")
            .to_string();
        assert!(
            err.contains("texture/rock.png:1:1: binary files are"),
            "{err}"
        );
    }

    #[test]
    fn bad_numbers_and_shapes_are_rejected() {
        let model = |part: &str| format!("Model(parts: [{part}])");
        let cases = [
            (
                model(
                    r#"(name: "p", shape: Box(size: (1.0, 1.0, 1.0)), material: { "*": "stone" }, at: (pos: (inf, 0.0, 0.0)))"#,
                ),
                "must be finite",
            ),
            (
                model(
                    r#"(name: "p", shape: Box(size: (1.0, 1.0, 1.0)), material: { "*": "stone" }, at: (rot: (NaN, 0.0, 0.0)))"#,
                ),
                "must be finite",
            ),
            (
                model(
                    r#"(name: "p", shape: Box(size: (1.0, 1.0, 1.0)), material: { "*": "stone" }, at: (scale: (1.0, 0.0, 1.0)))"#,
                ),
                "no zero scale",
            ),
            (
                model(
                    r#"(name: "p", shape: Extrude(outline: [(0.0, 0.0), (NaN, 0.0), (1.0, 1.0)], depth: 0.1), material: { "*": "stone" })"#,
                ),
                "outline points must be finite",
            ),
            (
                model(
                    r#"(name: "p", shape: Lathe(profile: [(0.0, 1.0), (0.2, 1.0), (0.2, 0.0), (0.0, 0.0)], sides: 6), material: { "*": "stone" })"#,
                ),
                "bottom to top",
            ),
            (
                model(
                    r#"(name: "p", shape: Lathe(profile: [(0.0, 0.0), (0.0, 1.0)], sides: 6), material: { "*": "stone" })"#,
                ),
                "enclosing some area",
            ),
            (
                model(
                    r#"(name: "p", shape: Box(size: (1.0, 1.0, 1.0)), material: { "*": "stone" }), (name: "q", shape: Box(size: (1.0, 1e9, 1.0)), material: { "*": "stone" })"#,
                ),
                "within 10 km",
            ),
        ];
        for (text, want) in &cases {
            let err = AssetSet::build(&sources(&[("model/post.ron", text)]))
                .expect_err(text)
                .to_string();
            assert!(err.contains(want), "{err:?} lacks {want:?}");
        }
        let hidden_drop = r#"Model(parts: [
    (name: "rivet", shape: Box(size: (0.1, 0.1, 0.1)), material: { "*": "stone" }, hidden: true),
    (name: "rivets", shape: Array(part: "rivet", count: 2, step: (0.0, 0.2, 0.0))),
], lod: [(below_px: 10, drop: ["rivet"])])"#;
        let err = AssetSet::build(&sources(&[("model/post.ron", hidden_drop)]))
            .expect_err("hidden")
            .to_string();
        assert!(err.contains("hidden part \"rivet\""), "{err}");
        let blank = TEXTURE.replace("('#', \"stone\")", "(' ', \"stone\")");
        let err = AssetSet::build(&sources(&[("texture/stone.ron", &blank)]))
            .expect_err("blank")
            .to_string();
        assert!(err.contains("whitespace"), "{err}");
    }

    #[test]
    fn locations_skip_comments_and_find_the_right_occurrence() {
        let model = r#"// The rivet row: "rivet" parts, sides and below_px are mentioned here first.
Model(
    parts: [
        (name: "rivets", shape: Array(part: "rivet", count: 2, step: (0.0, 0.2, 0.0))),
        (name: "rivet", shape: Cylinder(radius: 0.01, height: 0.01, sides: 2), material: { "*": "stone" }),
    ],
    lod: [
        (below_px: 20),
        (below_px: 10),
        (below_px: 15),
    ],
)"#;
        let err = AssetSet::build(&sources(&[("model/post.ron", model)]))
            .expect_err("bad")
            .to_string();
        assert!(
            err.contains("model/post.ron:5:10: part \"rivet\": sides must be 3 to 64"),
            "{err}"
        );
        assert!(
            err.contains(
                "model/post.ron:10:10: lod below_px values must be positive and decreasing"
            ),
            "{err}"
        );

        let bad_char = TEXTURE.replace(
            "        #..#..#.\n        ##..##..\n        #..#..#.\n    \"#",
            "        #..#..#.\n        ##..#x..\n        #..#..#.\n    \"#",
        );
        let err = AssetSet::build(&sources(&[("texture/stone.ron", &bad_char)]))
            .expect_err("bad")
            .to_string();
        assert!(
            err.contains("texture/stone.ron:11:14: 'x' isn't a key"),
            "{err}"
        );
    }

    #[test]
    fn ids_follow_name_order() {
        let other = r#"Model(parts: [(name: "b", shape: Box(size: (1.0, 1.0, 1.0)), material: { "*": "stone" })])"#;
        let set = AssetSet::build(&sources(&[("model/anvil.ron", other)])).expect("valid");
        let names: Vec<&str> = set.models.iter().map(|m| m.name.as_str()).collect();
        assert_eq!(names, ["anvil", "post"]);
    }
}
