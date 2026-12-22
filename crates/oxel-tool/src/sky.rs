//! The sun and sky's sweep (docs/rendering.md): the demo's yard at dawn,
//! morning, noon, dusk and night, a slow and a medium turn under the noon
//! sun for crawl, and GPU frame times.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};

use anyhow::Context;
use clap::Args;
use oxel_asset::{AnimId, AssetSet, BodyId, SceneData};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::libm;
use oxel_core::snapshot::Sky;
use oxel_core::{
    AnimState, CameraState, Clip, EntityKey, Environment, Instance, InstanceFlags, PointLight,
    Skinned, Snapshot, Tick,
};
use oxel_render::{
    AdapterChoice, CrawlCount, CrawlFrame, Gpu, Image, Look, RenderConfig, Renderer, Shading, Tier,
    crawl, crawl_map,
};

use crate::look::{HEIGHT, WIDTH, distinct_colours};

/// The hours of the sweep: name and local solar time.
pub const HOURS: [(&str, f64); 5] = [
    ("dawn", 5.8),
    ("morning", 8.0),
    ("noon", 12.5),
    ("dusk", 18.2),
    ("night", 23.0),
];

/// The turns the crawl metric runs (`yaw-slow` and `yaw-medium`
/// speeds): name, frames, degrees per frame.
const TURNS: [(&str, u32, f64); 2] = [("yaw-slow", 600, 0.05), ("yaw-medium", 300, 0.4)];

/// The crawl variants: the anchored canvas at 3 degrees, and two
/// baselines, the naive renderer with and without surface-stable shading.
const VARIANTS: [&str; 3] = ["anchored-3", "surface", "raw"];

/// Arguments of `oxel sky`.
#[derive(Args, Debug)]
pub struct SkyArgs {
    /// Output directory for every hour's render and the report.
    #[arg(long, default_value = "target/sky")]
    pub out: PathBuf,
    /// GPU adapter: auto, software or part of an adapter name.
    #[arg(long, default_value = "software")]
    pub adapter: AdapterChoice,
    /// Lighting tier: `raster` (default) or `rt` (ray-traced).
    #[arg(long, default_value = "raster")]
    pub tier: Tier,
    /// The demo's assets, for the yard scene and the woman.
    #[arg(long, default_value = "games/demo/assets")]
    pub demo: PathBuf,
    /// The yard's scene.
    #[arg(long, default_value = "meadow")]
    pub scene: String,
    /// Also write the sweep sheet here as `sky.png`.
    #[arg(long)]
    pub sheets: Option<PathBuf>,
    /// Measure pixel crawl on the slow and medium turns at noon.
    #[arg(long)]
    pub crawl: bool,
    /// With `--crawl`, also write the canvas and a crawl map (crawl red,
    /// shimmer magenta) for these frames of each anchored turn.
    #[arg(long, value_delimiter = ',')]
    pub maps: Vec<u32>,
    /// With `--crawl`, the variants to measure: anchored-3, surface, raw.
    #[arg(long, value_delimiter = ',', default_values_t = VARIANTS.map(String::from))]
    pub variants: Vec<String>,
    /// Measure GPU frame times at noon and at night.
    #[arg(long)]
    pub times: bool,
    /// Turn parallax off (for the crawl and the times without it).
    #[arg(long)]
    pub no_parallax: bool,
}

/// The demo's look (games/demo/src/lib.rs): exposure 6 for its indoor
/// lamps, which outdoors the sky's own exposure replaces.
pub fn config(profile: bool) -> RenderConfig {
    RenderConfig {
        width: WIDTH,
        height: HEIGHT,
        profile,
        look: Look {
            exposure: 6.0,
            emissive: 1.0,
            ..Look::default()
        },
        ..RenderConfig::default()
    }
}

/// The views of the sweep, in yard (chunk-local) coordinates: name, eye, target.
const VIEWS: [(&str, [f64; 3], [f64; 3]); 2] = [
    ("yard", [41.0, 3.2, 47.0], [29.0, 1.2, 28.0]),
    ("low", [26.0, 1.6, 44.0], [36.0, 1.8, 24.0]),
];

/// Where the woman stands in the yard, and her facing.
const HER_FEET: [f64; 3] = [32.0, 0.0, 39.5];
const HER_FACING: f64 = 0.6;
const HER: EntityKey = EntityKey(900);

/// The demo's assets and its yard scene's static snapshot at no particular
/// hour (the environment is set per render).
///
/// # Errors
///
/// Returns asset errors and a missing scene, body or clip.
pub fn yard(demo: &Path, scene: &str) -> anyhow::Result<(AssetSet, Snapshot, SceneData)> {
    let (sources, binaries) = oxel_asset::build::read_assets(demo).map_err(anyhow::Error::msg)?;
    let refs: Vec<(&str, &str)> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let assets = AssetSet::build_with(&refs, &bins).map_err(|e| anyhow::anyhow!("{e}"))?;
    let data = assets
        .scenes
        .iter()
        .find(|s| s.name == scene || s.name == format!("scene/{scene}"))
        .with_context(|| format!("no scene {scene:?} in {}", demo.display()))?
        .clone();
    let origin = origin(&data);
    let flags = InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW;
    let mut instances = Vec::new();
    let mut key = 1;
    let mut push = |model, pos, rot, scale| {
        instances.push(Instance {
            key: EntityKey(key),
            model,
            pos,
            rot,
            scale,
            flags,
            fade: 0,
            skinned: None,
        });
        key += 1;
    };
    if let Some(model) = data.brushes {
        push(model, origin, DQuat::IDENTITY, 1.0);
    }
    for prop in &data.props {
        push(
            prop.model,
            origin + prop.at.position(),
            prop.at.rotation(),
            prop.at.scale[0],
        );
    }
    let body = index(assets.bodies.iter().map(|b| b.name.as_str()), "woman")?;
    let idle = index(assets.anims.iter().map(|a| a.name.as_str()), "idle")?;
    instances.push(Instance {
        key: HER,
        model: oxel_asset::ModelId(0),
        pos: origin + DVec3::from_array(HER_FEET),
        rot: DQuat::from_rotation_y(HER_FACING),
        scale: 1.0,
        flags: InstanceFlags::CASTS_SHADOW,
        fade: 0,
        skinned: Some(Skinned::new(
            BodyId(body),
            AnimState::new(Clip::new(AnimId(idle), Tick(0))),
        )),
    });
    let lights = (0u64..)
        .zip(&data.lights)
        .map(|(i, l)| PointLight {
            key: EntityKey(1000 + i),
            pos: origin + DVec3::from_array(l.pos.map(f64::from)),
            color: l.color,
            radius: l.radius,
            shadows: l.shadows,
        })
        .collect();
    let snapshot = Snapshot {
        instances,
        lights,
        environment: Environment::from(&data),
        ..Default::default()
    };
    Ok((assets, snapshot, data))
}

/// The index of `name` (or `<kind>/<name>`) among `names`.
fn index<'a>(names: impl Iterator<Item = &'a str>, name: &str) -> anyhow::Result<u32> {
    let mut names = names;
    let i = names
        .position(|n| n == name || n.rsplit('/').next() == Some(name))
        .with_context(|| format!("no asset named {name:?}"))?;
    u32::try_from(i).context("asset index")
}

/// The world position of the scene's chunk corner.
fn origin(scene: &SceneData) -> DVec3 {
    DVec3::from_array(scene.chunk.map(|c| f64::from(c) * 64.0))
}

/// `base` at `hour` under the scene's sky, seen from `camera`.
fn at(base: &Snapshot, scene: &SceneData, hour: f64, camera: CameraState) -> Snapshot {
    let mut snap = base.clone();
    snap.camera = camera;
    snap.environment.sky = scene.sky.as_ref().map(|s| Sky::at(hour, s));
    snap
}

/// A camera at `from` looking at `to`.
fn look_at(from: DVec3, to: DVec3) -> CameraState {
    let d = to - from;
    CameraState {
        pos: from,
        yaw: libm::atan2(-d.x, -d.z),
        pitch: libm::atan2(d.y, (d.x * d.x + d.z * d.z).sqrt()),
        ..Default::default()
    }
}

/// Renders every view at every hour into `args.out`, adds a line per render
/// to `report`, and writes the sweep sheet.
fn sweep(
    args: &SkyArgs,
    gpu: &Gpu,
    assets: &AssetSet,
    base: &Snapshot,
    scene: &SceneData,
    report: &mut String,
) -> anyhow::Result<()> {
    let origin = origin(scene);
    let mut rows = Vec::new();
    for (view, eye, target) in VIEWS {
        let camera = look_at(
            origin + DVec3::from_array(eye),
            origin + DVec3::from_array(target),
        );
        let mut shots = Vec::new();
        for (name, hour) in HOURS {
            // A fresh renderer per hour, so nothing carries over.
            let mut renderer = Renderer::new(gpu, config(false), assets)?;
            let snap = at(base, scene, hour, camera);
            renderer.render(gpu, &snap, &snap, 1.0);
            let image = renderer.capture(gpu)?;
            image.write_png(&args.out.join(format!("{view}-{name}.png")))?;
            let sky = snap.environment.sky.context("the yard has a sky")?;
            writeln!(
                report,
                "{view} {name} ({hour} h): sun elevation {:.1} deg, mean {:.3}, colours {}",
                libm::asin(sky.sun.y).to_degrees(),
                mean(&image),
                distinct_colours(&image)
            )?;
            shots.push(image);
        }
        rows.push(crate::look::row(&shots));
    }
    let sheet = column(&rows);
    sheet.write_png(&args.out.join("sky.png"))?;
    if let Some(dir) = &args.sheets {
        sheet.write_png(&dir.join("sky.png"))?;
    }
    Ok(())
}

/// Runs `oxel sky`.
///
/// # Errors
///
/// Returns GPU, asset and I/O errors.
pub fn run(args: &SkyArgs) -> anyhow::Result<()> {
    let gpu = Gpu::new_tier(&args.adapter, args.tier).context("open the GPU")?;
    let adapter = gpu.adapter.get_info().name;
    std::fs::create_dir_all(&args.out)?;
    let (assets, base, scene) = yard(&args.demo, &args.scene)?;
    let origin = origin(&scene);
    let mut report = format!("# oxel sky on {adapter}, {WIDTH}x{HEIGHT}\n");
    // An indoor scene (no sky) has no hours to sweep; `--crawl` still turns
    // in it, under its own lights.
    if scene.sky.is_some() {
        sweep(args, &gpu, &assets, &base, &scene, &mut report)?;
    }
    let spawn = origin + scene.spawn.position() + DVec3::new(0.0, 1.62, 0.0);
    if args.crawl {
        for variant in &args.variants {
            let variant = variant.as_str();
            anyhow::ensure!(
                VARIANTS.contains(&variant),
                "unknown variant {variant:?}: use {}",
                VARIANTS.join(", ")
            );
            let mut all = CrawlCount::default();
            for (name, frames, speed) in TURNS {
                let maps = Maps {
                    frames: if variant == "anchored-3" {
                        &args.maps
                    } else {
                        &[]
                    },
                    prefix: args.out.join(format!("noon-{variant}-{name}")),
                };
                let (count, rebases, crawling, redraws) = turn(
                    &gpu,
                    &assets,
                    &base,
                    &scene,
                    spawn,
                    (frames, speed),
                    variant,
                    !args.no_parallax,
                    &maps,
                )?;
                all.add(count);
                writeln!(
                    report,
                    "crawl noon {variant} {name}: crawl {:.3}% shimmer {:.3}% ({} of {} pixels), rebases {rebases}, crawling frames without a rebase {crawling}, cascade redraws {redraws}",
                    count.crawl_pct(),
                    count.shimmer_pct(),
                    count.crawl,
                    count.considered,
                )?;
            }
            writeln!(
                report,
                "crawl noon {variant} both turns: crawl {:.3}% shimmer {:.3}%",
                all.crawl_pct(),
                all.shimmer_pct()
            )?;
        }
    }
    if args.times {
        for (name, hour) in [HOURS[2], HOURS[4]] {
            for (moving, how) in [(false, "cached"), (true, "every cascade redrawn")] {
                // Indoors there are no cascades to redraw.
                if moving && scene.sky.is_none() {
                    continue;
                }
                let ms = times(
                    &gpu,
                    &assets,
                    &base,
                    &scene,
                    (hour, origin),
                    moving,
                    !args.no_parallax,
                )?;
                writeln!(report, "gpu {name}, {how}: {ms}")?;
            }
        }
    }
    std::fs::write(args.out.join("report.txt"), &report)?;
    print!("{report}");
    Ok(())
}

/// The mean of `image`'s RGB, 0 to 1.
fn mean(image: &Image) -> f64 {
    let px = image.rgba.as_chunks::<4>().0;
    let sum: f64 = px
        .iter()
        .map(|p| f64::from(p[0]) + f64::from(p[1]) + f64::from(p[2]))
        .sum();
    sum / (px.len() as f64 * 3.0 * 255.0)
}

/// Stacks `rows` (all one width) with 8-pixel white gaps.
fn column(rows: &[Image]) -> Image {
    let w = rows[0].width;
    let gap = 8;
    let h: u32 = rows.iter().map(|r| r.height + gap).sum::<u32>() - gap;
    let mut sheet = Image::new(w, h, [255; 4]);
    let mut oy = 0;
    for r in rows {
        for y in 0..r.height {
            for x in 0..r.width {
                sheet.set(x, oy + y, r.get(x, y));
            }
        }
        oy += r.height + gap;
    }
    sheet
}

/// The frames of a turn to write crawl maps for, and where.
struct Maps<'a> {
    frames: &'a [u32],
    prefix: PathBuf,
}

/// Renders a noon turn from `eye` and sums its crawl on the
/// canvas before fog: the count, the re-anchors, the frames that crawled
/// without one, and the cascades redrawn after the first frame. `variant`
/// is one of [`VARIANTS`], as in `oxel crawl` (the two baselines).
#[expect(clippy::too_many_arguments, reason = "one call site")]
fn turn(
    gpu: &Gpu,
    assets: &AssetSet,
    base: &Snapshot,
    scene: &SceneData,
    eye: DVec3,
    (frames, speed): (u32, f64),
    variant: &str,
    parallax: bool,
    maps: &Maps,
) -> anyhow::Result<(CrawlCount, u32, u32, u32)> {
    let mut config = config(false);
    config.stabilizer.enabled = variant == "anchored-3";
    config.shading.parallax = parallax;
    if variant == "raw" {
        config.shading = Shading {
            texel_snap: false,
            mips: false,
            parallax: false,
        };
    }
    let mut renderer = Renderer::new(gpu, config, assets)?;
    let mut prev: Option<CrawlFrame> = None;
    let mut total = CrawlCount::default();
    let (mut rebases, mut crawling, mut redraws) = (0, 0, 0);
    for i in 0..frames {
        let camera = CameraState {
            pos: eye,
            yaw: (-10.0 + speed * f64::from(i)).to_radians(),
            ..Default::default()
        };
        let snap = at(base, scene, HOURS[2].1, camera);
        let info = renderer.render(gpu, &snap, &snap, 1.0);
        let color = renderer.capture_prefog(gpu)?;
        let (dist, mask) = renderer.capture_debug(gpu)?;
        let frame = CrawlFrame {
            projection: info.projection,
            color,
            dist,
            mask,
            display: None,
        };
        if let Some(p) = &prev {
            redraws += info.cascade_redraws;
            let c = if maps.frames.contains(&i) {
                let (c, map) = crawl_map(p, &frame);
                let base = PathBuf::from(format!("{}-{i:04}", maps.prefix.display()));
                map.upscale(2).write_png(&base.with_extension("map.png"))?;
                frame
                    .color
                    .upscale(2)
                    .write_png(&base.with_extension("canvas.png"))?;
                c
            } else {
                crawl(p, &frame)
            };
            total.add(c);
            if info.rebased {
                rebases += 1;
            } else if c.crawl > 0 {
                crawling += 1;
            }
        }
        prev = Some(frame);
    }
    Ok((total, rebases, crawling, redraws))
}

/// Median GPU milliseconds per frame (shadows, world, composite) over 30
/// frames of each view at `hour`, after a warm-up frame. With `moving` the
/// clock steps two game minutes a frame, so every cascade is redrawn.
fn times(
    gpu: &Gpu,
    assets: &AssetSet,
    base: &Snapshot,
    scene: &SceneData,
    (hour, origin): (f64, DVec3),
    moving: bool,
    parallax: bool,
) -> anyhow::Result<String> {
    let mut all = Vec::new();
    let mut parts = [Vec::new(), Vec::new(), Vec::new()];
    let (mut triangles, mut shadow) = (0, 0);
    for (_, eye, target) in VIEWS {
        let camera = look_at(
            origin + DVec3::from_array(eye),
            origin + DVec3::from_array(target),
        );
        let mut config = config(true);
        config.shading.parallax = parallax;
        let mut renderer = Renderer::new(gpu, config, assets)?;
        let snap = at(base, scene, hour, camera);
        // The first frame draws every shadow, cached or not.
        let first = renderer.render(gpu, &snap, &snap, 1.0);
        shadow = shadow.max(first.shadow_triangles);
        for i in 1..=30 {
            let snap = if moving {
                at(base, scene, hour + f64::from(i) / 30.0, camera)
            } else {
                snap.clone()
            };
            let info = renderer.render(gpu, &snap, &snap, 1.0);
            triangles = triangles.max(info.triangles);
            shadow = shadow.max(info.shadow_triangles);
            if moving && info.cascade_redraws != 4 {
                anyhow::bail!("{} cascades redrawn, not 4", info.cascade_redraws);
            }
            // Waits for the frame, so the timer's queries resolve.
            renderer.capture(gpu)?;
            let Some(t) = info.gpu else {
                return Ok("no timestamp queries on this adapter".into());
            };
            let ms = |d: std::time::Duration| d.as_secs_f64() * 1000.0;
            parts[0].push(ms(t.shadows));
            parts[1].push(ms(t.world));
            parts[2].push(ms(t.composite));
            all.push(ms(t.shadows) + ms(t.world) + ms(t.composite));
        }
    }
    let median = |v: &mut Vec<f64>| {
        v.sort_by(f64::total_cmp);
        v[v.len() / 2]
    };
    Ok(format!(
        "median {:.2} ms (shadows {:.2}, world {:.2}, composite {:.2}), worst {:.2} ms; \
         at most {triangles} triangles drawn, {shadow} in shadows",
        median(&mut all),
        median(&mut parts[0]),
        median(&mut parts[1]),
        median(&mut parts[2]),
        all.last().copied().unwrap_or(0.0)
    ))
}
