//! The text formats, as serde types read from RON.
//!
//! Every struct denies unknown fields, so a misspelled field is an error.

use std::collections::BTreeMap;

use serde::Deserialize;

/// A palette: named sRGB colours that text textures draw with.
/// Rendering doesn't limit colours to it.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Palette {
    /// `(name, "#rrggbb")` pairs.
    pub colors: Vec<(String, String)>,
}

/// A small albedo map written as a character grid of palette colours.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Texture {
    /// The palette the keys name colours from.
    pub palette: String,
    /// Which palette colour each character stands for.
    pub keys: Vec<(char, String)>,
    /// The character for transparent texels, if any.
    #[serde(default)]
    pub transparent: Option<char>,
    /// The grid, one row per line; surrounding whitespace on each line is ignored.
    pub rows: String,
}

/// How a material handles transparency.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum Alpha {
    /// Fully opaque; transparent texels are drawn anyway.
    #[default]
    Opaque,
    /// Transparent texels are cut out.
    Cutout,
    /// Partly covered, through a texel-space dither: `level` of 16 texels drawn.
    Dither {
        /// Covered texels out of 16, 1 to 15.
        level: u8,
    },
}

/// A physically based surface. Exactly one of `texture`, `color`
/// or the map pair `base` and `surface` says what it looks like.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Material {
    /// A text texture as the albedo.
    #[serde(default, deserialize_with = "some_string")]
    pub texture: Option<String>,
    /// One sRGB albedo, `"#rrggbb"`.
    #[serde(default, deserialize_with = "some_string")]
    pub color: Option<String>,
    /// The map set's albedo and occlusion PNG, beside the material's file.
    #[serde(default, deserialize_with = "some_string")]
    pub base: Option<String>,
    /// The map set's normal, roughness and metalness PNG.
    #[serde(default, deserialize_with = "some_string")]
    pub surface: Option<String>,
    /// The map set's height PNG (8-bit greyscale, white at the surface),
    /// which gives it depth by parallax.
    #[serde(default, deserialize_with = "some_string")]
    pub height: Option<String>,
    /// How far below the surface the height map's black lies, in metres
    /// (with `height` only; above 0, at most 0.1).
    #[serde(default, deserialize_with = "some_f32")]
    pub depth: Option<f32>,
    /// How many times `depth` displaced geometry sinks by, with
    /// `height` only: 0 turns displacement off, default 1; `depth` times
    /// this is at most 0.1. Parallax keeps `depth` itself.
    #[serde(default, deserialize_with = "some_f32")]
    pub displace: Option<f32>,
    /// Perceptual roughness, 0 to 1 (texture and colour only; default 0.6).
    #[serde(default, deserialize_with = "some_f32")]
    pub roughness: Option<f32>,
    /// Metalness, 0 to 1 (texture and colour only; default 0).
    #[serde(default, deserialize_with = "some_f32")]
    pub metallic: Option<f32>,
    /// Texels per metre: 16 for a texture, 256 for maps.
    #[serde(default, deserialize_with = "some_f32")]
    pub texel_density: Option<f32>,
    /// Transparency.
    #[serde(default)]
    pub alpha: Alpha,
    /// Lit by nothing: drawn at full brightness.
    #[serde(default)]
    pub emissive: bool,
    /// Drawn from both sides.
    #[serde(default)]
    pub double_sided: bool,
    /// Shaded as skin: light wraps past the terminator, more in red than
    /// blue, and the specular is softer.
    #[serde(default)]
    pub skin: bool,
    /// Thin vegetation: diffuse light transmits through the leaf.
    #[serde(default)]
    pub foliage: bool,
}

fn one3() -> [f32; 3] {
    [1.0, 1.0, 1.0]
}

/// Position, rotation (yaw, pitch, roll in degrees) and scale.
/// Every field defaults, so `()` is the identity.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Transform {
    /// Position in metres.
    #[serde(default)]
    pub pos: [f32; 3],
    /// Yaw, pitch and roll in degrees.
    #[serde(default)]
    pub rot: [f32; 3],
    /// Scale per axis.
    #[serde(default = "one3")]
    pub scale: [f32; 3],
}

impl Transform {
    /// The position, in f64.
    pub fn position(&self) -> glam::DVec3 {
        glam::DVec3::from_array(self.pos.map(f64::from))
    }

    /// The rotation, in the convention model parts use: yaw about +Y, then
    /// pitch, then roll (positive roll leans right).
    pub fn rotation(&self) -> glam::DQuat {
        let [yaw, pitch, roll] = self.rot.map(|d| f64::from(d).to_radians());
        glam::DQuat::from_euler(glam::EulerRot::YXZ, yaw, pitch, -roll)
    }
}

impl Default for Transform {
    fn default() -> Self {
        Self {
            pos: [0.0; 3],
            rot: [0.0; 3],
            scale: one3(),
        }
    }
}

/// A skeleton: bones in order, each placed relative to its parent.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Skeleton {
    /// The bones; a parent is listed before its children.
    pub bones: Vec<Bone>,
}

/// One bone of a skeleton.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Bone {
    /// The bone's name, unique in its skeleton.
    pub name: String,
    /// The parent bone's name; the root has none.
    #[serde(default, deserialize_with = "some_string")]
    pub parent: Option<String>,
    /// The rest transform relative to the parent.
    #[serde(default)]
    pub at: Transform,
}

/// How an animation moves between keys.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Interp {
    /// Blend linearly from one key to the next.
    Linear,
    /// Hold each key until the next.
    Step,
}

/// A keyframe animation of one skeleton's bones.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Anim {
    /// The skeleton it animates.
    pub skeleton: String,
    /// Length in ticks.
    pub length: u32,
    /// Whether it repeats.
    pub looped: bool,
    /// Interpolation between keys.
    pub interp: Interp,
    /// Named events at integer ticks; absent means no events.
    #[serde(default)]
    pub events: Vec<(u32, String)>,
    /// One track per animated bone.
    pub tracks: Vec<Track>,
}

/// One bone's keys: `(tick, (yaw, pitch, roll))` in degrees and `(tick, (x, y, z))` in metres.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Track {
    /// The bone's name.
    pub bone: String,
    /// Rotation keys, if the track rotates the bone.
    #[serde(default, deserialize_with = "some_keys")]
    pub rot: Option<Vec<(u32, [f32; 3])>>,
    /// Position keys, if the track moves the bone.
    #[serde(default, deserialize_with = "some_keys")]
    pub pos: Option<Vec<(u32, [f32; 3])>>,
}

/// A skinned body: a glTF binary beside the file, with its materials.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Body {
    /// Validation profile; omitted for existing humanoid bodies.
    #[serde(default)]
    pub rig: RigKind,
    /// The glTF binary's file name, in the same directory.
    pub mesh: String,
    /// glTF material name -> game material name. A body triangle's glTF
    /// material may add `~` and the garments covering it joined by `+`
    /// (`skin~dress+boots`); it maps by the name before the `~`.
    pub materials: BTreeMap<String, String>,
    /// Outfits: name -> the garments (glTF parts) worn together.
    #[serde(default)]
    pub outfits: BTreeMap<String, Vec<String>>,
    /// The outfit the body wears, from `outfits`; `None` wears no garments.
    #[serde(default, deserialize_with = "some_string")]
    pub outfit: Option<String>,
    /// Levels of detail below full, largest `below_px` first.
    #[serde(default)]
    pub lod: Vec<BodyLod>,
}

/// Stable skeleton and dimension profile of a skinned body.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Deserialize)]
pub enum RigKind {
    /// MPFB game-engine skeleton and standing human height.
    #[default]
    Humanoid,
    /// Generated four-legged skeleton, measured at its front shoulders.
    Quadruped,
}

/// A body's level of detail, used when it's smaller on screen than `below_px`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct BodyLod {
    /// Projected size in canvas pixels below which this level applies.
    pub below_px: f32,
    /// The glTF mesh to draw: 1 or 2 (0 is full detail).
    #[serde(default, deserialize_with = "some_u32")]
    pub mesh: Option<u32>,
    /// Draw nothing at this level.
    #[serde(default)]
    pub cull: bool,
}

/// Reads a plain number as `Some`.
fn some_u32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<u32>, D::Error> {
    u32::deserialize(d).map(Some)
}

/// Reads a plain key list as `Some`.
#[expect(
    clippy::type_complexity,
    reason = "the key list type is spelled once here"
)]
fn some_keys<'de, D: serde::Deserializer<'de>>(
    d: D,
) -> Result<Option<Vec<(u32, [f32; 3])>>, D::Error> {
    Vec::deserialize(d).map(Some)
}

/// Reads a plain number as `Some`.
fn some_f32<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<f32>, D::Error> {
    f32::deserialize(d).map(Some)
}

/// Reads a plain string as `Some`, so a present field needs no `Some(...)`.
fn some_string<'de, D: serde::Deserializer<'de>>(d: D) -> Result<Option<String>, D::Error> {
    String::deserialize(d).map(Some)
}

/// A model axis.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize)]
pub enum Axis {
    /// Left-right.
    X,
    /// Up-down.
    Y,
    /// Front-back.
    Z,
}

/// A part's shape: a primitive, a generator, or an operation on another part.
#[derive(Clone, Debug, PartialEq, Deserialize)]
pub enum Shape {
    /// A zero-thickness rectangle in XY, centred on X with its base at Y=0.
    /// Face `front` points toward +Z; double-sided materials add its back.
    Card {
        /// Width and height in metres.
        size: [f32; 2],
    },
    /// A box centred on the origin. Faces `+x -x +y -y +z -z`, aliases `top bottom sides`.
    Box {
        /// Size in metres.
        size: [f32; 3],
    },
    /// A cylinder standing on the origin. Faces `side top bottom`.
    Cylinder {
        /// Radius in metres.
        radius: f32,
        /// Height in metres.
        height: f32,
        /// Sides around, at least 3.
        sides: u32,
    },
    /// A cone standing on the origin. Faces `side bottom`.
    Cone {
        /// Base radius in metres.
        radius: f32,
        /// Height in metres.
        height: f32,
        /// Sides around, at least 3.
        sides: u32,
    },
    /// A sphere centred on the origin. Face `side`.
    Sphere {
        /// Radius in metres.
        radius: f32,
        /// Sides around, at least 3.
        sides: u32,
        /// Rings from pole to pole, at least 2.
        rings: u32,
    },
    /// A profile revolved about +Y. Faces `side top bottom`.
    Lathe {
        /// `(radius, height)` points, bottom to top.
        profile: Vec<[f32; 2]>,
        /// Sides around, at least 3.
        sides: u32,
    },
    /// A 2D outline in the XY plane, extruded along Z and centred on it. Faces `front back edge`.
    Extrude {
        /// `(x, y)` points of a simple polygon, either winding.
        outline: Vec<[f32; 2]>,
        /// Thickness in metres.
        depth: f32,
    },
    /// A box with its top sloping down from the back (-Z) to the front (+Z).
    /// Faces `slope back bottom sides`.
    Wedge {
        /// Size in metres.
        size: [f32; 3],
    },
    /// A seeded, jittered low-poly rock centred on the origin. Face `side`.
    Rock {
        /// Generator seed.
        seed: u64,
        /// Diameter in metres.
        size: f32,
        /// Detail, 0 to 3.
        detail: u32,
    },
    /// Another part, mirrored across a model axis plane through the origin.
    Mirror {
        /// The part to mirror.
        part: String,
        /// The axis whose sign flips.
        axis: Axis,
    },
    /// Copies of another part, each offset by `step` from the last.
    Array {
        /// The part to copy.
        part: String,
        /// Copies, at least 1.
        count: u32,
        /// Offset between copies in metres.
        step: [f32; 3],
    },
}

/// One named part of a model.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Part {
    /// Unique within the model.
    pub name: String,
    /// What it is.
    pub shape: Shape,
    /// Material per face name; `"*"` covers faces not named. Empty for operations.
    #[serde(default)]
    pub material: BTreeMap<String, String>,
    /// Where it sits in the model.
    #[serde(default)]
    pub at: Transform,
    /// Built only for operations that refer to it, not drawn itself.
    #[serde(default)]
    pub hidden: bool,
}

fn one() -> f32 {
    1.0
}

/// A level of detail, used when the model is smaller on screen than `below_px`.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Lod {
    /// Projected diameter in canvas pixels below which this level applies.
    pub below_px: f32,
    /// Multiplier for `sides` and `rings` of round shapes (primitive models).
    #[serde(default = "one")]
    pub sides: f32,
    /// Parts left out at this level (primitive models).
    #[serde(default)]
    pub drop: Vec<String>,
    /// glTF detail level index (`lod<k>`) to draw at this level (glTF models).
    #[serde(default, deserialize_with = "some_u32")]
    pub mesh: Option<u32>,
    /// Draw nothing at this level.
    #[serde(default)]
    pub cull: bool,
}

/// A model: either primitive parts and operations or a static glTF
/// binary beside the file (`mesh` + `materials`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Model {
    /// The primitive parts (empty when `mesh` is set).
    #[serde(default)]
    pub parts: Vec<Part>,
    /// Static glTF binary file name in `model/` (empty when `parts` are used).
    #[serde(default, deserialize_with = "some_string")]
    pub mesh: Option<String>,
    /// glTF material name -> game material name (used with `mesh`).
    #[serde(default)]
    pub materials: BTreeMap<String, String>,
    /// glTF material names from `materials` whose full-detail (`lod0`) triangles form a
    /// static triangle-mesh collider (used with `mesh`). Empty generates no mesh collider.
    #[serde(default)]
    pub collide_materials: Vec<String>,
    /// Levels of detail, largest `below_px` first.
    #[serde(default)]
    pub lod: Vec<Lod>,
}

impl Shape {
    /// The face names this shape has, or `None` for operations (which take
    /// their faces from the part they refer to).
    pub fn faces(&self) -> Option<&'static [&'static str]> {
        Some(match self {
            Self::Card { .. } => &["front"],
            Self::Box { .. } => &["+x", "-x", "+y", "-y", "+z", "-z"],
            Self::Cylinder { .. } | Self::Lathe { .. } => &["side", "top", "bottom"],
            Self::Cone { .. } => &["side", "bottom"],
            Self::Sphere { .. } | Self::Rock { .. } => &["side"],
            Self::Extrude { .. } => &["front", "back", "edge"],
            Self::Wedge { .. } => &["slope", "back", "bottom", "sides"],
            Self::Mirror { .. } | Self::Array { .. } => return None,
        })
    }

    /// The part an operation refers to.
    pub fn source(&self) -> Option<&str> {
        match self {
            Self::Mirror { part, .. } | Self::Array { part, .. } => Some(part),
            _ => None,
        }
    }
}

/// The names a material key may use for `face`, most specific first, ending with `"*"`.
pub fn face_keys(face: &str) -> Vec<&str> {
    let mut keys = vec![face];
    match face {
        "+y" => keys.push("top"),
        "-y" => keys.push("bottom"),
        "+x" | "-x" | "+z" | "-z" => keys.push("sides"),
        _ => {}
    }
    keys.push("*");
    keys
}

/// Every name a material map may use as a key for this shape.
pub fn valid_keys(shape: &Shape) -> Vec<&'static str> {
    let Some(faces) = shape.faces() else {
        return Vec::new();
    };
    let mut keys: Vec<&'static str> = faces.to_vec();
    if matches!(shape, Shape::Box { .. }) {
        keys.extend(["top", "bottom", "sides"]);
    }
    keys.push("*");
    keys
}

/// A scene: one chunk of a level. Positions are chunk-local metres.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Scene {
    /// The chunk it fills.
    pub chunk: [i32; 3],
    /// Light and fog.
    pub environment: SceneEnvironment,
    /// Where the player starts: position and (yaw, pitch, roll) in degrees.
    #[serde(default)]
    pub spawn: Transform,
    /// Level geometry, drawn as one model and used as static colliders.
    #[serde(default)]
    pub brushes: Vec<Brush>,
    /// Placed models.
    #[serde(default)]
    pub props: Vec<ScenePart>,
    /// Point lights.
    #[serde(default)]
    pub lights: Vec<SceneLight>,
}

/// A scene's light and fog.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneEnvironment {
    /// Sky light: an sRGB colour and an intensity in the renderer's linear
    /// light units (a lamp's colour times its intensity is the same scale).
    pub ambient: (String, f32),
    /// Height fog.
    #[serde(default)]
    pub fog: Option<SceneFog>,
    /// An open sky with a sun, moon and clock; none indoors.
    #[serde(default)]
    pub sky: Option<SceneSky>,
}

/// An open sky: where the sun is, when, and how bright.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneSky {
    /// Local solar time the scene opens at, in hours (0 to 24).
    pub hour: f64,
    /// Real minutes per game day; 0 stops the clock.
    #[serde(default)]
    pub day_minutes: f64,
    /// Latitude in degrees (-90 to 90).
    #[serde(default = "default_latitude")]
    pub latitude: f64,
    /// The sun's declination in degrees (-23.44 to 23.44): the season.
    #[serde(default)]
    pub declination: f64,
    /// Yaw of north from -Z, in degrees.
    #[serde(default)]
    pub north: f64,
    /// Aerosol amount: 1 is a clear day.
    #[serde(default = "default_haze")]
    pub haze: f32,
    /// The sun's light above the atmosphere, in the renderer's linear units.
    #[serde(default = "default_illuminance")]
    pub illuminance: f32,
}

fn default_latitude() -> f64 {
    45.0
}

fn default_haze() -> f32 {
    1.0
}

fn default_illuminance() -> f32 {
    8.0
}

/// Height fog: thickest at the floor, thinning upward.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneFog {
    /// sRGB colour.
    pub color: String,
    /// Distance in metres where fog starts.
    pub start: f32,
    /// Distance over which, at the floor, it hides about 95% of what's behind.
    pub end: f32,
}

/// A piece of level geometry: a model part that also collides.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Brush {
    /// Needed only when an operation refers to it; unnamed brushes are `brush<index>`.
    #[serde(default)]
    pub name: String,
    /// What it is.
    pub shape: Shape,
    /// Material per face name, as for model parts.
    #[serde(default)]
    pub material: BTreeMap<String, String>,
    /// Where it sits in the chunk.
    #[serde(default)]
    pub at: Transform,
    /// Built only for operations that refer to it.
    #[serde(default)]
    pub hidden: bool,
}

/// A model placed in a scene.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct ScenePart {
    /// The model's name.
    pub model: String,
    /// Where it stands. Scale must be the same on every axis.
    #[serde(default)]
    pub at: Transform,
    /// Reseeds the model's seeded shapes (rocks), so one model gives many variants.
    #[serde(default)]
    pub generator_seed: Option<u64>,
}

/// A point light in a scene.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct SceneLight {
    /// Chunk-local position.
    pub pos: [f32; 3],
    /// sRGB colour.
    pub color: String,
    /// Multiplier on the colour.
    pub intensity: f32,
    /// Reach in metres.
    pub radius: f32,
    /// Casts shadows.
    #[serde(default)]
    pub shadows: bool,
    /// Flame flicker.
    #[serde(default)]
    pub flicker: Option<Flicker>,
}

/// Seeded flicker: the intensity wanders by up to `depth` at about `hz` changes a second.
#[derive(Clone, Copy, Debug, PartialEq, Deserialize, serde::Serialize)]
#[serde(deny_unknown_fields)]
pub struct Flicker {
    /// Changes per second.
    pub hz: f32,
    /// Fraction of the intensity it can dip by, 0 to 1.
    pub depth: f32,
    /// Seed of its noise.
    pub seed: u64,
}

/// A bitmap font: either text-row glyphs (`#` for ink, `.` for empty)
/// or a pre-baked RGBA8 PNG atlas with per-glyph metrics (`atlas` + `atlas_glyphs`).
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Font {
    /// Distance between lines in font pixels.
    pub line_height: u32,
    /// The glyph drawn for characters the font lacks.
    #[serde(default = "default_fallback")]
    pub fallback: char,
    /// Text-row glyphs (when `atlas` is `None`).
    #[serde(default)]
    pub glyphs: Vec<GlyphDef>,
    /// Optional PNG atlas filename beside this font (e.g. `"ui.png"`).
    #[serde(default)]
    pub atlas: Option<String>,
    /// Nominal font size in pixels (defaults to `line_height`).
    #[serde(default)]
    pub size: Option<f32>,
    /// Ascent above baseline in pixels (defaults to `line_height`).
    #[serde(default)]
    pub ascent: Option<f32>,
    /// Descent below baseline in pixels (defaults to `0.0`).
    #[serde(default)]
    pub descent: Option<f32>,
    /// True when authored at native display pixels (proportional UI font)
    /// rather than pixel-art bitmap glyphs that multiply by integer UI scale.
    #[serde(default)]
    pub native_px: bool,
    /// Glyph rectangles and metrics inside `atlas`.
    #[serde(default)]
    pub atlas_glyphs: Vec<AtlasGlyphDef>,
}

fn default_fallback() -> char {
    '?'
}

/// One glyph of a text-row [`Font`].
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct GlyphDef {
    /// The character it draws.
    pub ch: char,
    /// Rows from top to bottom, one character per pixel: `#` ink, `.` empty.
    /// Leading and trailing whitespace on each row is ignored.
    pub rows: String,
    /// Pixels from the top of the line to the glyph's first row.
    #[serde(default)]
    pub y_offset: u32,
    /// Pen advance in pixels; defaults to the glyph's width plus one.
    #[serde(default)]
    pub advance: Option<u32>,
}

/// One glyph inside a PNG-backed [`Font`] atlas.
#[derive(Clone, Debug, PartialEq, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct AtlasGlyphDef {
    /// The character it draws.
    pub ch: char,
    /// Pixel rectangle `[x, y, width, height]` inside the atlas PNG.
    pub rect: [u32; 4],
    /// Bearing / placement offset `[x_offset, y_offset]` in pixels from the top of the line.
    #[serde(default)]
    pub offset: [f32; 2],
    /// Horizontal pen advance in pixels.
    pub advance: f32,
}

#[cfg(test)]
mod tests {
    use glam::DVec3;

    use super::*;

    #[test]
    fn transform_angles_follow_the_text_conventions() {
        // (rot in degrees, a direction, where it ends up)
        let cases = [
            (
                [90.0, 0.0, 0.0],
                DVec3::NEG_Z,
                DVec3::NEG_X,
                "positive yaw turns left",
            ),
            (
                [0.0, 90.0, 0.0],
                DVec3::NEG_Z,
                DVec3::Y,
                "positive pitch looks up",
            ),
            (
                [0.0, 0.0, 90.0],
                DVec3::Y,
                DVec3::X,
                "positive roll leans right",
            ),
            (
                [90.0, 90.0, 0.0],
                DVec3::NEG_Z,
                DVec3::Y,
                "pitch after yaw still looks up",
            ),
        ];
        for (rot, from, want, name) in cases {
            let at = Transform {
                pos: [1.0, 2.0, 3.0],
                rot,
                scale: [1.0; 3],
            };
            let got = at.rotation() * from;
            assert!((got - want).length() < 1e-6, "{name}: {got}");
            assert_eq!(at.position(), DVec3::new(1.0, 2.0, 3.0));
        }
    }
}
