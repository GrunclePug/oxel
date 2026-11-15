//! `oxel preview`: render an asset to a PNG contact sheet (SPEC 10).
//!
//! Models get a turntable at two elevations and a row of their levels of
//! detail, each at its switch size; textures their pixels, mip chain and a lit
//! cube; materials a lit sphere and cube; skinned bodies a turntable at rest
//! and a tile per detail level; animations a frame strip on their body.
//! Everything goes through the real renderer, so the sheet shows what the
//! game will.

use std::path::PathBuf;

use anyhow::{Context, bail};
use clap::Args;
use oxel_asset::format::Interp;
use oxel_asset::{
    AnimData, AnimId, AssetSet, BodyData, BodyId, BodyLevel, BodyLodData, LAYER_SIZE, LodMesh,
    MIP_LEVELS, ModelAsset, ModelId, TextureArray, TextureData,
};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    AnimState, CameraState, Clip, EntityKey, Environment, Instance, InstanceFlags, PointLight,
    Skinned, Snapshot, Tick, libm,
};
use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer, StabilizerConfig};

use crate::font;

/// Arguments of `oxel preview`.
#[derive(Args, Debug)]
pub struct PreviewArgs {
    /// The game's asset directory.
    #[arg(long)]
    pub assets: PathBuf,
    /// The asset: `model/<name>`, `texture/<name>`, `material/<name>`,
    /// `body/<name>` or `anim/<name>`.
    pub asset: String,
    /// Tile size in internal pixels, even, 16 to 1024.
    #[arg(long, default_value_t = 96, value_parser = clap::value_parser!(u32).range(16..=1024))]
    pub size: u32,
    /// Display scale of the tiles, 1 to 8.
    #[arg(long, default_value_t = 3, value_parser = clap::value_parser!(u32).range(1..=8))]
    pub scale: u32,
    /// Adapter: `software` (lavapipe, the reference), `auto`, or part of a name.
    #[arg(long, default_value = "software")]
    pub adapter: AdapterChoice,
    /// The PNG to write.
    #[arg(long)]
    pub out: PathBuf,
}

const BACKGROUND: [u8; 4] = [24, 22, 28, 255];
const INK: [u8; 4] = [220, 214, 200, 255];
const DIM: [u8; 4] = [130, 124, 116, 255];
const GAP: u32 = 6;
const VFOV_DEG: f64 = 50.0;
/// A body sheet's face close-ups frame a sphere this wide (m) ...
const FACE_RADIUS: f64 = 0.16;
/// ... centred this far (m) below the top of the head.
const FACE_DROP: f64 = 0.13;
/// Models smaller than this radius are shown scaled up, so the camera stays clear of the near plane.
const MIN_RADIUS: f64 = 0.25;
/// The kinds of asset a preview shows.
const KINDS: [&str; 5] = ["model", "texture", "material", "body", "anim"];
/// The most frames an animation strip shows per cycle, besides a held end pose.
const STRIP_FRAMES: u32 = 8;

/// The helper assets a preview adds; a game's own assets mustn't use these names.
const HELPERS: [&str; 7] = [
    "palette/preview_grid.ron",
    "texture/preview_grid.ron",
    "material/preview_grid.ron",
    "material/preview_texture.ron",
    "model/preview_ground.ron",
    "model/preview_cube.ron",
    "model/preview_sphere.ron",
];

/// Runs `oxel preview`.
///
/// # Errors
///
/// Returns argument, asset, GPU and file errors.
pub fn run(args: &PreviewArgs) -> anyhow::Result<()> {
    let (kind, name) = args
        .asset
        .split_once('/')
        .context("name the asset as <kind>/<name>, such as model/lamp_post")?;
    if !KINDS.contains(&kind) {
        bail!("can't preview {kind:?}; use model, texture, material, body or anim");
    }
    if !args.size.is_multiple_of(2) {
        bail!("--size must be even");
    }
    let (mut sources, binaries) =
        oxel_asset::build::read_assets(&args.assets).map_err(anyhow::Error::msg)?;
    let own = format!("{kind}/{name}.ron");
    let Some(own_text) = sources
        .iter()
        .find(|(p, _)| *p == own)
        .map(|(_, t)| t.clone())
    else {
        bail!("{} has no {own}", args.assets.display());
    };
    if let Some((p, _)) = sources.iter().find(|(p, _)| HELPERS.contains(&p.as_str())) {
        bail!("{p} is reserved for the preview tool");
    }
    let textures = sources
        .iter()
        .filter(|(p, _)| p.starts_with("texture/"))
        .count();
    if textures >= oxel_asset::library::MAX_TEXTURES {
        bail!(
            "the preview needs one texture slot for its ground, and this game uses all {textures}"
        );
    }
    // A grid ground, and a cube and sphere wearing the material under preview.
    let material = match kind {
        "material" => name.to_string(),
        "texture" => {
            // Show transparent texels as holes in a double-sided cube.
            let transparent = own_text.contains("transparent: Some");
            let extra = if transparent {
                ", alpha: Cutout, double_sided: true"
            } else {
                ""
            };
            sources.push((
                "material/preview_texture.ron".into(),
                format!("Material(texture: {name:?}{extra})"),
            ));
            "preview_texture".to_string()
        }
        _ => "preview_grid".to_string(),
    };
    sources.extend(helper_sources(&material));
    let texture_names: Vec<String> = sources
        .iter()
        .filter_map(|(p, _)| {
            Some(
                p.strip_prefix("texture/")?
                    .strip_suffix(".ron")?
                    .to_string(),
            )
        })
        .collect();
    let refs: Vec<(&str, &str)> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let mut set = AssetSet::build_with(&refs, &bins).map_err(|e| anyhow::anyhow!("{e}"))?;
    // One single-level copy of the model or body per level, so each LOD tile
    // shows exactly its level.
    let lod_copies = if kind == "model" {
        add_lod_copies(&mut set, name)?
    } else {
        Vec::new()
    };
    let body = match kind {
        "body" => {
            let index = body_index(&set, name)?;
            Some(add_body_helpers(&mut set, index, None)?)
        }
        "anim" => Some(anim_body(&mut set, name)?),
        _ => None,
    };
    let gpu = Gpu::new(&args.adapter).context("open GPU")?;
    let sheet = match (kind, &body) {
        ("model", _) => model_sheet(&gpu, &set, name, &lod_copies, args)?,
        ("texture", _) => {
            let index = texture_index(&texture_names, name)
                .with_context(|| format!("no texture {name:?}"))?;
            texture_sheet(&gpu, &set, name, index, args)?
        }
        ("body", Some(body)) => body_sheet(&gpu, &set, body, args)?,
        ("anim", Some(body)) => anim_sheet(&gpu, &set, body, args)?,
        _ => material_sheet(&gpu, &set, name, args)?,
    };
    sheet
        .write_png(&args.out)
        .with_context(|| format!("write {}", args.out.display()))
}

/// The ID of texture `name`: its position among all texture names in sorted order.
fn texture_index(names: &[String], name: &str) -> Option<usize> {
    let mut sorted: Vec<&str> = names.iter().map(String::as_str).collect();
    sorted.sort_unstable();
    sorted.iter().position(|n| *n == name)
}

fn helper_sources(material: &str) -> Vec<(String, String)> {
    let grid: String = (0..16)
        .map(|y| {
            let row: String = (0..16)
                .map(|x| if x == 0 || y == 0 { '#' } else { '.' })
                .collect();
            format!("        {row}\n")
        })
        .collect();
    vec![
        (
            "palette/preview_grid.ron".into(),
            r##"Palette(colors: [("ground", "#3a3640"), ("line", "#5a5562")])"##.into(),
        ),
        (
            "texture/preview_grid.ron".into(),
            format!("Texture(palette: \"preview_grid\", keys: [('.', \"ground\"), ('#', \"line\")], rows: r#\"\n{grid}    \"#)"),
        ),
        ("material/preview_grid.ron".into(), "Material(texture: \"preview_grid\")".into()),
        (
            "model/preview_ground.ron".into(),
            "Model(parts: [(name: \"g\", shape: Box(size: (400.0, 0.02, 400.0)), material: { \"*\": \"preview_grid\" }, at: (pos: (0.0, -0.01, 0.0)))])".into(),
        ),
        (
            "model/preview_cube.ron".into(),
            format!("Model(parts: [(name: \"c\", shape: Box(size: (1.0, 1.0, 1.0)), material: {{ \"*\": {material:?} }}, at: (pos: (0.0, 0.5, 0.0)))])"),
        ),
        (
            "model/preview_sphere.ron".into(),
            format!("Model(parts: [(name: \"s\", shape: Sphere(radius: 0.5, sides: 16, rings: 10), material: {{ \"*\": {material:?} }}, at: (pos: (0.0, 0.5, 0.0)))])"),
        ),
    ]
}

fn model_id(set: &AssetSet, name: &str) -> anyhow::Result<ModelId> {
    let i = set
        .models
        .iter()
        .position(|m| m.name == name)
        .with_context(|| format!("no model {name:?}"))?;
    Ok(ModelId(u32::try_from(i).context("model index")?))
}

/// One copy of the model per level (`None` for culled levels), appended to `set`.
fn add_lod_copies(set: &mut AssetSet, name: &str) -> anyhow::Result<Vec<Option<ModelId>>> {
    let id = model_id(set, name)?;
    let asset = set.models[usize::try_from(id.0)?].clone();
    let mut out = Vec::new();
    for (i, lod) in asset.lods.iter().enumerate() {
        let Some(mesh) = &lod.mesh else {
            out.push(None);
            continue;
        };
        if mesh.indices.is_empty() {
            if i == 0 {
                bail!("model {name:?} draws nothing at full detail");
            }
            out.push(None);
            continue;
        }
        out.push(Some(ModelId(u32::try_from(set.models.len())?)));
        set.models.push(ModelAsset {
            name: format!("{name}#lod{i}"),
            lods: vec![LodMesh {
                below_px: f32::INFINITY,
                mesh: Some(mesh.clone()),
            }],
            center: asset.center,
            radius: asset.radius,
            colliders: Vec::new(),
            base: None,
        });
    }
    Ok(out)
}

/// One tile: a camera at `yaw` and `elevation` (degrees) looking at `target` from `distance`.
struct View {
    yaw: f64,
    elevation: f64,
    distance: f64,
}

/// What a tile shows: a model (or a skinned body instead) at the origin,
/// turned by `rot` and scaled, over the ground at `ground_y`.
struct Subject {
    model: ModelId,
    skinned: Option<Skinned>,
    rot: DQuat,
    scale: f32,
    target: DVec3,
    ground_y: f64,
}

impl Subject {
    /// Model `model` unturned.
    fn model(model: ModelId, scale: f32, target: DVec3, ground_y: f64) -> Self {
        Self {
            model,
            skinned: None,
            rot: DQuat::IDENTITY,
            scale,
            target,
            ground_y,
        }
    }
}

/// A tile of `subject` at tick 0.
fn render_tile(
    gpu: &Gpu,
    renderer: &mut Renderer,
    set: &AssetSet,
    subject: &Subject,
    view: &View,
    key: u64,
) -> anyhow::Result<Image> {
    render_tile_at(gpu, renderer, set, subject, view, key, 0)
}

/// A tile of `subject` with its body posed at `tick`.
fn render_tile_at(
    gpu: &Gpu,
    renderer: &mut Renderer,
    set: &AssetSet,
    subject: &Subject,
    view: &View,
    key: u64,
    tick: u64,
) -> anyhow::Result<Image> {
    let (yaw, el) = (view.yaw.to_radians(), view.elevation.to_radians());
    // From the target back to the eye.
    let back = DVec3::new(
        libm::sin(yaw) * libm::cos(el),
        libm::sin(el),
        libm::cos(yaw) * libm::cos(el),
    );
    let eye = subject.target + back * view.distance;
    let instance = |model: ModelId, key: u64, y: f64, scale: f32| Instance {
        key: EntityKey(key),
        model,
        pos: DVec3::new(0.0, y, 0.0),
        rot: DQuat::IDENTITY,
        scale,
        flags: InstanceFlags::STATIC,
        fade: 0,
        skinned: None,
    };
    let ground = model_id(set, "preview_ground")?;
    let mut instances = vec![
        Instance {
            rot: subject.rot,
            skinned: subject.skinned,
            ..instance(subject.model, key, 0.0, subject.scale)
        },
        instance(ground, key + 1, subject.ground_y, 1.0),
    ];
    instances.sort_by_key(|i| i.key);
    // A key light above, to the left of and in front of the camera.
    let side = DVec3::new(libm::cos(yaw), 0.0, -libm::sin(yaw));
    let d = view.distance;
    let light = subject.target + back * d * 0.8 + DVec3::Y * d * 0.9 - side * d * 0.6;
    let snapshot = Snapshot {
        tick: Tick(tick),
        camera: CameraState {
            pos: eye,
            yaw,
            pitch: -el,
            roll: 0.0,
            vfov: VFOV_DEG.to_radians(),
        },
        instances,
        lights: vec![PointLight {
            key: EntityKey(1),
            pos: light,
            color: [1.3, 1.2, 1.05],
            // f32 is plenty for a light radius.
            radius: (d * 4.0) as f32,
            shadows: false,
        }],
        environment: Environment {
            ambient: [0.42, 0.42, 0.46],
            ..Default::default()
        },
        ..Default::default()
    };
    renderer.render(gpu, &snapshot, &snapshot, 1.0);
    Ok(renderer.capture(gpu)?)
}

fn new_renderer(gpu: &Gpu, set: &AssetSet, size: u32) -> anyhow::Result<Renderer> {
    let config = RenderConfig {
        width: size,
        height: size,
        vfov: VFOV_DEG.to_radians(),
        stabilizer: StabilizerConfig {
            enabled: false,
            ..Default::default()
        },
        ..RenderConfig::default()
    };
    Ok(Renderer::new(gpu, config, set)?)
}

/// Copies `src` scaled by `k` into `dst` at `(x, y)`, transparent pixels over a checker.
fn blit(dst: &mut Image, src: &Image, x: u32, y: u32, k: u32) {
    for sy in 0..src.height * k {
        for sx in 0..src.width * k {
            let (dx, dy) = (x + sx, y + sy);
            if dx >= dst.width || dy >= dst.height {
                continue;
            }
            let mut p = src.get(sx / k, sy / k);
            if p[3] == 0 {
                let light = (dx / 4 + dy / 4).is_multiple_of(2);
                p = if light {
                    [70, 66, 74, 255]
                } else {
                    [50, 46, 54, 255]
                };
            }
            dst.set(dx, dy, p);
        }
    }
}

fn model_sheet(
    gpu: &Gpu,
    set: &AssetSet,
    name: &str,
    copies: &[Option<ModelId>],
    args: &PreviewArgs,
) -> anyhow::Result<Image> {
    let asset = &set.models[usize::try_from(model_id(set, name)?.0)?];
    let full = asset.lods[0]
        .mesh
        .as_ref()
        .context("level 0 always has a mesh")?;
    let low = full
        .vertices
        .iter()
        .map(|v| f64::from(v.pos[1]))
        .fold(f64::INFINITY, f64::min);
    // Small models are shown larger, so the camera stays clear of its near plane.
    let r0 = f64::from(asset.radius).max(1e-4);
    let scale = if r0 < MIN_RADIUS {
        libm::exp2(libm::ceil(libm::log2(MIN_RADIUS / r0)))
    } else {
        1.0
    };
    let r = r0 * scale;
    let center = DVec3::from_array(asset.center.map(f64::from)) * scale;
    let half_fov = VFOV_DEG.to_radians() / 2.0;
    let fit = r / libm::sin(half_fov) * 1.1;
    let focal = f64::from(args.size) / 2.0 / libm::tan(half_fov);
    let mut renderer = new_renderer(gpu, set, args.size)?;
    // Powers of two up to 2^12, exact in f32.
    let subject = |model: ModelId| Subject::model(model, scale as f32, center, low * scale);

    let tile = args.size * args.scale;
    let cols = u32::try_from(copies.len().max(8))?;
    // A title line, then three rows, each a label line over a row of tiles.
    let label_h = font::LINE * 2 + GAP;
    let rows_y = |row: u32| 2 * label_h + row * (tile + label_h);
    let mut sheet = Image::new(cols * tile + (cols - 1) * GAP, rows_y(2) + tile, BACKGROUND);

    let tris: Vec<String> = asset
        .lods
        .iter()
        .map(|l| {
            l.mesh
                .as_ref()
                .map_or("-".to_string(), |m| (m.indices.len() / 3).to_string())
        })
        .collect();
    let scaled = if scale > 1.0 {
        format!("  SHOWN X{scale}")
    } else {
        String::new()
    };
    let title = format!(
        "MODEL {name}  TRIANGLES {}  RADIUS {:.3} M{scaled}",
        tris.join("/"),
        asset.radius
    );
    font::draw(&mut sheet, 2, 2, 2, INK, &title);
    let full_copy = copies[0].context("level 0 always has a mesh")?;
    let mut key = 100;
    for (row, elevation) in [10.0, 35.0].into_iter().enumerate() {
        let y = rows_y(u32::try_from(row)?);
        for col in 0..8 {
            let view = View {
                yaw: 45.0 * f64::from(col),
                elevation,
                distance: fit,
            };
            let img = render_tile(gpu, &mut renderer, set, &subject(full_copy), &view, key)?;
            key += 10;
            blit(&mut sheet, &img, col * (tile + GAP), y, args.scale);
        }
        let row_label = format!("ELEVATION {elevation:.0}");
        font::draw(&mut sheet, 2, y - font::LINE * 2, 2, DIM, &row_label);
    }
    // Each level at the size where it first applies: just under its threshold,
    // but never under a pixel, which the renderer would skip.
    let y = rows_y(2);
    for (i, (lod, copy)) in asset.lods.iter().zip(copies).enumerate() {
        let x = u32::try_from(i)? * (tile + GAP);
        let label = if i == 0 {
            "LOD 0".to_string()
        } else {
            format!("LOD {i} <{}PX", lod.below_px)
        };
        font::draw(&mut sheet, x + 2, y - font::LINE * 2, 2, DIM, &label);
        let Some(copy) = copy else {
            font::draw(&mut sheet, x + 8, y + tile / 2, 2, DIM, "CULLED");
            continue;
        };
        let distance = if i == 0 {
            fit
        } else {
            let px = (f64::from(lod.below_px) * 0.9).max(1.5);
            (2.0 * r * focal / px).max(fit)
        };
        let view = View {
            yaw: 30.0,
            elevation: 20.0,
            distance,
        };
        let img = render_tile(gpu, &mut renderer, set, &subject(*copy), &view, key)?;
        key += 10;
        blit(&mut sheet, &img, x, y, args.scale);
    }
    Ok(sheet)
}

fn texture_sheet(
    gpu: &Gpu,
    set: &AssetSet,
    name: &str,
    index: usize,
    args: &PreviewArgs,
) -> anyhow::Result<Image> {
    let tex: &TextureData = &set.textures[index];
    let array = TextureArray::build(std::slice::from_ref(tex))?;
    // The texture and each mip, all shown the size of the texture at 8x.
    let big = 8;
    let (bw, bh) = (tex.width * big, tex.height * big);
    let tile = args.size * args.scale;
    let label_h = font::LINE * 2 + GAP;
    let width = (MIP_LEVELS * (bw + GAP)).max(2 * (tile + GAP));
    let height = label_h + bh + label_h + label_h + tile;
    let mut sheet = Image::new(width, height, BACKGROUND);
    font::draw(
        &mut sheet,
        2,
        2,
        2,
        INK,
        &format!("TEXTURE {name}  {}X{}", tex.width, tex.height),
    );
    for m in 0..MIP_LEVELS {
        let (w, h) = ((tex.width >> m).max(1), (tex.height >> m).max(1));
        let level = &array.levels[0][usize::try_from(m)?];
        let edge = LAYER_SIZE >> m;
        let mut img = Image::new(w, h, [0; 4]);
        for yy in 0..h {
            for xx in 0..w {
                let i = usize::try_from((yy * edge + xx) * 4)?;
                img.set(xx, yy, [level[i], level[i + 1], level[i + 2], level[i + 3]]);
            }
        }
        let x = m * (bw + GAP);
        // Keep the mip's aspect when one side has shrunk to a single texel.
        blit(&mut sheet, &img, x, label_h, (bw / w).min(bh / h));
        let label = if m == 0 {
            "TEXTURE".to_string()
        } else {
            format!("MIP {m}")
        };
        font::draw(&mut sheet, x, label_h + bh + 2, 2, DIM, &label);
    }
    // A lit cube wearing it.
    let y = label_h + bh + label_h + label_h;
    lit_views(gpu, set, &mut sheet, y, args, &["preview_cube"])?;
    Ok(sheet)
}

fn material_sheet(
    gpu: &Gpu,
    set: &AssetSet,
    name: &str,
    args: &PreviewArgs,
) -> anyhow::Result<Image> {
    let tile = args.size * args.scale;
    let label_h = font::LINE * 2 + GAP;
    let mut sheet = Image::new(4 * (tile + GAP), label_h + tile, BACKGROUND);
    font::draw(&mut sheet, 2, 2, 2, INK, &format!("MATERIAL {name}"));
    lit_views(
        gpu,
        set,
        &mut sheet,
        label_h,
        args,
        &["preview_sphere", "preview_cube"],
    )?;
    Ok(sheet)
}

/// Each of `models` from a low and a high angle, in a row at `y`.
fn lit_views(
    gpu: &Gpu,
    set: &AssetSet,
    sheet: &mut Image,
    y: u32,
    args: &PreviewArgs,
    models: &[&str],
) -> anyhow::Result<()> {
    let tile = args.size * args.scale;
    let mut renderer = new_renderer(gpu, set, args.size)?;
    let mut x = 0;
    let mut key = 100;
    for m in models {
        let subject = Subject::model(model_id(set, m)?, 1.0, DVec3::new(0.0, 0.5, 0.0), 0.0);
        for (yaw, elevation) in [(30.0, 20.0), (200.0, 55.0)] {
            let view = View {
                yaw,
                elevation,
                distance: 2.2,
            };
            let img = render_tile(gpu, &mut renderer, set, &subject, &view, key)?;
            key += 10;
            blit(sheet, &img, x, y, args.scale);
            x += tile + GAP;
        }
    }
    Ok(())
}

/// A body to show, and the clip its tiles play.
struct BodyPreview {
    /// Its index in the set's bodies.
    body: usize,
    /// The clip: a rest clip for a body sheet, the animation for a strip.
    anim: AnimId,
    /// A single-level copy of the body per level of detail (`None` where culled).
    levels: Vec<Option<BodyId>>,
}

fn body_index(set: &AssetSet, name: &str) -> anyhow::Result<usize> {
    set.bodies
        .iter()
        .position(|b| b.name == name)
        .with_context(|| format!("no body {name:?}"))
}

/// Adds to `set` what showing body `body` needs: a clip holding its rest
/// pose (used unless `anim` is given) and one single-level copy per level.
fn add_body_helpers(
    set: &mut AssetSet,
    body: usize,
    anim: Option<AnimId>,
) -> anyhow::Result<BodyPreview> {
    let data = set.bodies[body].clone();
    let anim = match anim {
        Some(anim) => anim,
        None => {
            let id = AnimId(u32::try_from(set.anims.len())?);
            set.anims.push(AnimData {
                name: format!("preview_rest#{}", data.name),
                skeleton: data.skeleton,
                length: 1,
                looped: false,
                interp: Interp::Step,
                // Bones without a track stay at rest.
                tracks: Vec::new(),
            });
            id
        }
    };
    let mut levels = Vec::new();
    for (i, lod) in data.lods.iter().enumerate() {
        let Some(level) = lod.level.and_then(|l| data.levels.get(l)) else {
            levels.push(None);
            continue;
        };
        levels.push(Some(BodyId(u32::try_from(set.bodies.len())?)));
        set.bodies.push(BodyData {
            name: format!("{}#lod{i}", data.name),
            levels: vec![level.clone()],
            lods: vec![BodyLodData {
                below_px: f32::INFINITY,
                level: Some(0),
            }],
            ..data.clone()
        });
    }
    if levels.first().is_none_or(Option::is_none) {
        bail!("body {:?} draws nothing at full detail", data.name);
    }
    Ok(BodyPreview { body, anim, levels })
}

/// The body animation `name` plays on, with its helpers added: the first
/// body rigged to the animation's skeleton.
fn anim_body(set: &mut AssetSet, name: &str) -> anyhow::Result<BodyPreview> {
    let i = set
        .anims
        .iter()
        .position(|a| a.name == name)
        .with_context(|| format!("no animation {name:?}"))?;
    let skeleton = set.anims[i].skeleton;
    let Some(body) = set.bodies.iter().position(|b| b.skeleton == skeleton) else {
        let skeleton = set
            .skeletons
            .get(usize::try_from(skeleton.0)?)
            .map_or("?", |s| s.name.as_str());
        bail!(
            "anim/{name} animates skeleton/{skeleton}, a hand-written skeleton that no body is rigged to, \
             so there is no mesh to show it on; only animations of a body's rig (skeleton/<body>) can be previewed"
        );
    };
    add_body_helpers(set, body, Some(AnimId(u32::try_from(i)?)))
}

/// How a body sheet frames a body: its full-detail rest pose's bounding
/// sphere as the renderer computes it (centred on its box), turned to face
/// the camera at yaw 0, and its lowest point.
struct BodyFrame {
    rot: DQuat,
    target: DVec3,
    radius: f64,
    low: f64,
    top: f64,
    fit: f64,
}

fn body_frame(level: &BodyLevel) -> BodyFrame {
    use oxel_core::glam::Vec3;
    let (lo, hi) = level.positions.iter().fold(
        (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
        |(lo, hi), &p| (lo.min(Vec3::from_array(p)), hi.max(Vec3::from_array(p))),
    );
    let center = (lo + hi) * 0.5;
    let radius = level
        .positions
        .iter()
        .map(|&p| (Vec3::from_array(p) - center).length())
        .fold(0.0, f32::max);
    // Bodies face -Z; turn them to face the camera at yaw 0, on +Z.
    let rot = DQuat::from_rotation_y(std::f64::consts::PI);
    let radius = f64::from(radius).max(1e-4);
    BodyFrame {
        rot,
        target: rot * center.as_dvec3(),
        radius,
        low: f64::from(lo.y),
        top: f64::from(hi.y),
        fit: radius / libm::sin(VFOV_DEG.to_radians() / 2.0) * 1.1,
    }
}

impl BodyFrame {
    fn subject(&self, body: BodyId, anim: AnimId) -> Subject {
        Subject {
            model: ModelId(0),
            skinned: Some(Skinned {
                ground: None,
                body,
                anim: AnimState::new(Clip::new(anim, Tick(0))),
                garments: None,
            }),
            rot: self.rot,
            scale: 1.0,
            target: self.target,
            ground_y: self.low,
        }
    }
}

fn body_sheet(
    gpu: &Gpu,
    set: &AssetSet,
    p: &BodyPreview,
    args: &PreviewArgs,
) -> anyhow::Result<Image> {
    let body = &set.bodies[p.body];
    let full = body
        .levels
        .first()
        .context("a body has a full-detail level")?;
    let frame = body_frame(full);
    let focal = f64::from(args.size) / 2.0 / libm::tan(VFOV_DEG.to_radians() / 2.0);
    let mut renderer = new_renderer(gpu, set, args.size)?;

    let tile = args.size * args.scale;
    let cols = u32::try_from(p.levels.len().max(8))?;
    let label_h = font::LINE * 2 + GAP;
    let rows_y = |row: u32| 2 * label_h + row * (tile + label_h);
    let mut sheet = Image::new(cols * tile + (cols - 1) * GAP, rows_y(2) + tile, BACKGROUND);
    let tris: Vec<String> = body
        .levels
        .iter()
        .map(|l| l.triangles.len().to_string())
        .collect();
    let bones = set
        .skeletons
        .get(usize::try_from(body.skeleton.0)?)
        .map_or(0, |s| s.bones.len());
    let title = format!(
        "BODY {}  TRIANGLES {}  HEIGHT {:.2} M  BONES {bones}  AT REST",
        body.name,
        tris.join("/"),
        body.height
    );
    font::draw(&mut sheet, 2, 2, 2, INK, &title);
    let full_copy = p.levels[0].context("level 0 always has a mesh")?;
    let mut key = 100;
    for (row, elevation) in [10.0, 35.0].into_iter().enumerate() {
        let y = rows_y(u32::try_from(row)?);
        for col in 0..8 {
            let view = View {
                yaw: 45.0 * f64::from(col),
                elevation,
                distance: frame.fit,
            };
            let subject = frame.subject(full_copy, p.anim);
            let img = render_tile(gpu, &mut renderer, set, &subject, &view, key)?;
            key += 10;
            blit(&mut sheet, &img, col * (tile + GAP), y, args.scale);
        }
        let row_label = format!("ELEVATION {elevation:.0}");
        font::draw(&mut sheet, 2, y - font::LINE * 2, 2, DIM, &row_label);
    }
    // Each level at the size where it first applies, as for models.
    let y = rows_y(2);
    for (i, (lod, copy)) in body.lods.iter().zip(&p.levels).enumerate() {
        let x = u32::try_from(i)? * (tile + GAP);
        let label = if i == 0 {
            "LOD 0".to_string()
        } else {
            format!("LOD {i} <{}PX", lod.below_px)
        };
        font::draw(&mut sheet, x + 2, y - font::LINE * 2, 2, DIM, &label);
        let Some(copy) = copy else {
            font::draw(&mut sheet, x + 8, y + tile / 2, 2, DIM, "CULLED");
            continue;
        };
        let distance = if i == 0 {
            frame.fit
        } else {
            let px = (f64::from(lod.below_px) * 0.9).max(1.5);
            (2.0 * frame.radius * focal / px).max(frame.fit)
        };
        let view = View {
            yaw: 30.0,
            elevation: 20.0,
            distance,
        };
        let subject = frame.subject(*copy, p.anim);
        let img = render_tile(gpu, &mut renderer, set, &subject, &view, key)?;
        key += 10;
        blit(&mut sheet, &img, x, y, args.scale);
    }
    // Face close-ups in the row's last columns: front, three-quarter and
    // side, framing a sphere of FACE_RADIUS about the face's centre,
    // FACE_DROP below the top of the head.
    let face_target = if body.rig == oxel_asset::format::RigKind::Quadruped {
        let skeleton = &set.skeletons[usize::try_from(body.skeleton.0)?];
        let mut world = Vec::new();
        let mut head = None;
        for bone in &skeleton.bones {
            let local = oxel_core::glam::DMat4::from_scale_rotation_translation(
                DVec3::from_array(bone.rest.scale.map(f64::from)),
                bone.rest.rotation(),
                bone.rest.position(),
            );
            let parent = bone
                .parent
                .map_or(oxel_core::glam::DMat4::IDENTITY, |i| world[i]);
            let transform = parent * local;
            world.push(transform);
            if bone.name == "head" {
                head = Some(frame.rot * transform.w_axis.truncate());
            }
        }
        head.context("quadruped has a head bone")?
    } else {
        DVec3::new(frame.target.x, frame.top - FACE_DROP, frame.target.z)
    };
    let face = Subject {
        target: face_target,
        ..frame.subject(full_copy, p.anim)
    };
    let face_radius = if body.rig == oxel_asset::format::RigKind::Quadruped {
        0.32
    } else {
        FACE_RADIUS
    };
    let face_fit = face_radius / libm::sin(VFOV_DEG.to_radians() / 2.0) * 1.1;
    for (col, yaw) in (cols - 3..cols).zip([0.0, 45.0, 90.0]) {
        let x = col * (tile + GAP);
        let label = format!("FACE {yaw:.0}");
        font::draw(&mut sheet, x + 2, y - font::LINE * 2, 2, DIM, &label);
        let view = View {
            yaw,
            elevation: 5.0,
            distance: face_fit,
        };
        let img = render_tile(gpu, &mut renderer, set, &face, &view, key)?;
        key += 10;
        blit(&mut sheet, &img, x, y, args.scale);
    }
    Ok(sheet)
}

/// The ticks an animation strip shows: one every `step` ticks across one
/// cycle, at most [`STRIP_FRAMES`], plus the held end pose of one that
/// doesn't loop. Returns `(step, ticks)`.
fn strip_ticks(length: u32, looped: bool) -> (u32, Vec<u32>) {
    let step = length.div_ceil(STRIP_FRAMES).max(1);
    let mut ticks: Vec<u32> = (0..length.max(1))
        .step_by(usize::try_from(step).expect("u32 fits in usize"))
        .collect();
    if !looped && ticks.last() != Some(&length) {
        ticks.push(length);
    }
    (step, ticks)
}

fn anim_sheet(
    gpu: &Gpu,
    set: &AssetSet,
    p: &BodyPreview,
    args: &PreviewArgs,
) -> anyhow::Result<Image> {
    let body = &set.bodies[p.body];
    let anim = &set.anims[usize::try_from(p.anim.0)?];
    let full = body
        .levels
        .first()
        .context("a body has a full-detail level")?;
    let frame = body_frame(full);
    // Bodies under 8 m are posed every frame at their exact tick (SPEC 7.9);
    // farther, the renderer would snap the ticks the strip shows.
    if frame.fit >= 8.0 {
        bail!(
            "body {:?} is too large to show within 8 m, where it is posed every frame",
            body.name
        );
    }
    let full_copy = p.levels[0].context("level 0 always has a mesh")?;
    let (step, ticks) = strip_ticks(anim.length, anim.looped);
    let mut renderer = new_renderer(gpu, set, args.size)?;

    let tile = args.size * args.scale;
    let cols = u32::try_from(ticks.len())?;
    // A title line, then two rows, each a name line and a tick line over its tiles.
    let title_h = font::LINE * 2 + GAP;
    let label_h = font::LINE * 4 + GAP;
    let rows_y = |row: u32| title_h + label_h + row * (tile + label_h);
    let width = (cols * tile + (cols - 1) * GAP).max(4 * (tile + GAP));
    let mut sheet = Image::new(width, rows_y(1) + tile, BACKGROUND);
    let title = format!(
        "ANIM {}  ON BODY {}  {} TICKS {}  EVERY {step}",
        anim.name,
        body.name,
        anim.length,
        if anim.looped { "LOOPED" } else { "ONCE" }
    );
    font::draw(&mut sheet, 2, 2, 2, INK, &title);
    let mut key = 100;
    for (row, (row_name, yaw)) in [("FRONT", 0.0), ("SIDE", 90.0)].into_iter().enumerate() {
        let y = rows_y(u32::try_from(row)?);
        font::draw(&mut sheet, 2, y - font::LINE * 4, 2, INK, row_name);
        for (col, &tick) in (0u32..).zip(&ticks) {
            let x = col * (tile + GAP);
            font::draw(
                &mut sheet,
                x + 2,
                y - font::LINE * 2,
                2,
                DIM,
                &format!("T {tick}"),
            );
            let view = View {
                yaw,
                elevation: 10.0,
                distance: frame.fit,
            };
            let subject = frame.subject(full_copy, p.anim);
            let img = render_tile_at(
                gpu,
                &mut renderer,
                set,
                &subject,
                &view,
                key,
                u64::from(tick),
            )?;
            key += 10;
            blit(&mut sheet, &img, x, y, args.scale);
        }
    }
    Ok(sheet)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strips_cover_one_cycle() {
        let cases: &[(u32, bool, u32, &[u32])] = &[
            (40, true, 5, &[0, 5, 10, 15, 20, 25, 30, 35]),
            (40, false, 5, &[0, 5, 10, 15, 20, 25, 30, 35, 40]),
            (41, false, 6, &[0, 6, 12, 18, 24, 30, 36, 41]),
            (24, true, 3, &[0, 3, 6, 9, 12, 15, 18, 21]),
            (6, true, 1, &[0, 1, 2, 3, 4, 5]),
            (1, true, 1, &[0]),
            (1, false, 1, &[0, 1]),
        ];
        for &(length, looped, step, ticks) in cases {
            assert_eq!(
                strip_ticks(length, looped),
                (step, ticks.to_vec()),
                "{length} {looped}"
            );
        }
    }

    #[test]
    fn texture_ids_follow_name_order_with_the_helper() {
        let names: Vec<String> = ["slate", "brass", "preview_grid", "tiles"]
            .into_iter()
            .map(String::from)
            .collect();
        let cases = [
            ("brass", Some(0)),
            ("preview_grid", Some(1)),
            ("slate", Some(2)),
            ("tiles", Some(3)),
            ("gold", None),
        ];
        for (name, want) in cases {
            assert_eq!(texture_index(&names, name), want, "{name}");
        }
    }
}
