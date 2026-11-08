//! Prototype: a MakeHuman body against the demo's box figure, through the
//! real pixel pipeline (docs/prototypes/makehuman.md).
//!
//! `cargo run --release -p oxel-tool --example body_proto -- <obj-dir> <out-dir>`
//!
//! Reads `body_full.obj` and `body_reduced.obj` from `<obj-dir>` (written by
//! `prototypes/makehuman/make_body.py`) and the demo's figure, renders all
//! three side by side in each view, and writes `sheet.png`, one 1x PNG per
//! view and `times.txt` into `<out-dir>`.

use std::fmt::Write as _;
use std::path::{Path, PathBuf};
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use oxel_asset::{AssetSet, MeshData, ModelId, PaletteId, Surface, Vertex};
use oxel_core::glam::{DQuat, DVec3};
use oxel_core::{
    CameraState, EntityKey, Environment, Fog, Instance, InstanceFlags, PointLight, Snapshot, libm,
};
use oxel_render::{AdapterChoice, Gpu, Image, RenderConfig, Renderer};

/// Linear skin tone (the demo palette's `skin_2`, #b8876a).
const SKIN: [f32; 3] = [0.479, 0.242, 0.147];
/// Linear floor colour (the demo palette's `slate_2`, #435064).
const FLOOR: [f32; 3] = [0.056, 0.080, 0.127];
const VFOV_DEG: f64 = 60.0;
const SCALE: u32 = 3;
const GAP: u32 = 8;
const FRAMES: usize = 20;
/// Figure x positions: full body, reduced body, box figure.
const XS: [f64; 3] = [-1.0, 0.0, 1.0];
/// Height every figure is shown at.
const HEIGHT: f32 = 1.8;
/// The zoom sheet: a crop of this many canvas pixels around the canvas centre.
const CROP: [u32; 2] = [96, 72];
const ZOOM: u32 = 6;

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [obj_dir, out_dir] = args.as_slice() else {
        bail!("usage: body_proto <obj-dir> <out-dir>");
    };
    let (obj_dir, out_dir) = (PathBuf::from(obj_dir), PathBuf::from(out_dir));
    std::fs::create_dir_all(&out_dir).with_context(|| format!("create {}", out_dir.display()))?;

    let full = load_obj(&obj_dir.join("body_full.obj"))?;
    let reduced = load_obj(&obj_dir.join("body_reduced.obj"))?;
    let demo = demo_assets()?;
    let figure_id = demo
        .models
        .iter()
        .position(|m| m.name == "figure")
        .context("the demo has a figure model")?;
    let figure = demo.models[figure_id].lods[0]
        .mesh
        .clone()
        .context("level 0 always has a mesh")?;
    let floor = MeshData::cuboid([40.0, 0.2, 80.0], FLOOR);

    let mut report = String::new();
    for (name, m) in [
        ("full body", &full),
        ("reduced body", &reduced),
        ("box figure", &figure),
    ] {
        let (lo, hi) = y_range(m);
        writeln!(
            report,
            "{name}: {} triangles, {lo:.3} to {hi:.3} m",
            m.indices.len() / 3
        )?;
    }

    // The demo's figure stands 1.68 m; show it scaled (uniformly) to 1.8 m.
    let box_scale = HEIGHT / y_range(&figure).1;
    writeln!(report, "box figure shown at scale {box_scale:.4}")?;
    let mut set = AssetSet::from_meshes(vec![full, reduced, figure, floor], demo.textures);
    set.palettes = demo.palettes;
    let palette = set
        .palettes
        .iter()
        .position(|p| p.name == "demo")
        .context("the demo has a palette")?;
    let palette = PaletteId(u32::try_from(palette)?);

    let gpu = Gpu::new(&AdapterChoice::Software).context("open GPU")?;
    writeln!(report, "adapter: {}", gpu.describe())?;
    let config = RenderConfig {
        vfov: VFOV_DEG.to_radians(),
        ..RenderConfig::default()
    };
    let mut renderer = Renderer::new(&gpu, config, &set).context("create renderer")?;

    let views = views();
    let tile_w = config.width * SCALE;
    let tile_h = config.height * SCALE;
    let cols = 2;
    let rows = u32::try_from(views.len())?.div_ceil(cols);
    let mut sheet = Image::new(
        cols * tile_w + (cols - 1) * GAP,
        rows * tile_h + (rows - 1) * GAP,
        [24, 22, 28, 255],
    );
    let mut zoom = Image::new(
        4 * CROP[0] * ZOOM + 3 * GAP,
        CROP[1] * ZOOM,
        [24, 22, 28, 255],
    );
    writeln!(
        report,
        "median frame time over {FRAMES} frames (render + readback), ms:"
    )?;
    writeln!(report, "view       all three  full  reduced  box")?;
    for (i, (name, camera)) in views.iter().enumerate() {
        let mut times = Vec::new();
        for only in [None, Some(0), Some(1), Some(2)] {
            let snap = snapshot(*camera, only, palette, box_scale);
            times.push(median_frame(&gpu, &mut renderer, &snap)?);
        }
        let snap = snapshot(*camera, None, palette, box_scale);
        renderer.render(&gpu, &snap, &snap, 1.0);
        let img = renderer.capture(&gpu)?;
        img.write_png(&out_dir.join(format!("{name}.png")))
            .with_context(|| format!("write {name}.png"))?;
        let i = u32::try_from(i)?;
        blit(
            &mut sheet,
            &img,
            [0, 0, img.width, img.height],
            (i % cols) * (tile_w + GAP),
            (i / cols) * (tile_h + GAP),
            SCALE,
        );
        if name.starts_with("front") {
            let [cw, ch] = CROP;
            let rect = [(img.width - cw) / 2, (img.height - ch) / 2, cw, ch];
            blit(&mut zoom, &img, rect, i * (cw * ZOOM + GAP), 0, ZOOM);
        }
        let ms = |d: Duration| d.as_secs_f64() * 1000.0;
        writeln!(
            report,
            "{name:<10} {:>9.2} {:>5.2} {:>8.2} {:>4.2}",
            ms(times[0]),
            ms(times[1]),
            ms(times[2]),
            ms(times[3])
        )?;
    }
    sheet
        .write_png(&out_dir.join("sheet.png"))
        .context("write sheet.png")?;
    zoom.write_png(&out_dir.join("zoom.png"))
        .context("write zoom.png")?;
    std::fs::write(out_dir.join("times.txt"), &report).context("write times.txt")?;
    print!("{report}");
    Ok(())
}

/// The views: from the front at 2, 4, 8 and 16 m, and the demo's third-person
/// camera (boom 3 m, pitch -15 degrees) behind the middle figure.
fn views() -> Vec<(String, CameraState)> {
    let vfov = VFOV_DEG.to_radians();
    let mut out: Vec<(String, CameraState)> = [2.0, 4.0, 8.0, 16.0]
        .into_iter()
        .map(|d: f64| {
            (
                format!("front_{d:02.0}m"),
                CameraState {
                    pos: DVec3::new(0.0, 1.0, d),
                    yaw: 0.0,
                    pitch: 0.0,
                    roll: 0.0,
                    vfov,
                },
            )
        })
        .collect();
    // Behind the figures (they face +Z), looking +Z past a pivot 1.6 m up.
    let (yaw, pitch, boom) = (std::f64::consts::PI, (-15f64).to_radians(), 3.0);
    let forward = DVec3::new(
        -libm::sin(yaw) * libm::cos(pitch),
        libm::sin(pitch),
        -libm::cos(yaw) * libm::cos(pitch),
    );
    let pivot = DVec3::new(XS[1], 1.6, 0.0);
    out.push((
        "third_person".into(),
        CameraState {
            pos: pivot - forward * boom,
            yaw,
            pitch,
            roll: 0.0,
            vfov,
        },
    ));
    out
}

/// The three figures facing +Z over the floor, one shadowed light above and
/// in front of them; `only` keeps a single figure.
fn snapshot(
    camera: CameraState,
    only: Option<usize>,
    palette: PaletteId,
    box_scale: f32,
) -> Snapshot {
    let mut instances = Vec::new();
    for (i, x) in XS.into_iter().enumerate() {
        if only.is_some_and(|o| o != i) {
            continue;
        }
        // The bodies face +Z as exported; the box figure faces -Z.
        let rot = if i == 2 {
            DQuat::from_rotation_y(std::f64::consts::PI)
        } else {
            DQuat::IDENTITY
        };
        instances.push(Instance {
            key: EntityKey(10 + u64::try_from(i).expect("three figures")),
            model: ModelId(u32::try_from(i).expect("three figures")),
            pos: DVec3::new(x, 0.0, 0.0),
            rot,
            scale: if i == 2 { box_scale } else { 1.0 },
            flags: InstanceFlags::CASTS_SHADOW,
            fade: 0,
        });
    }
    instances.push(Instance {
        key: EntityKey(100),
        model: ModelId(3),
        pos: DVec3::new(0.0, -0.1, -10.0),
        rot: DQuat::IDENTITY,
        scale: 1.0,
        flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
        fade: 0,
    });
    Snapshot {
        camera,
        instances,
        lights: vec![PointLight {
            key: EntityKey(1),
            pos: DVec3::new(-1.5, 3.5, 2.0),
            color: [1.6, 1.4, 1.2],
            radius: 14.0,
            shadows: true,
        }],
        environment: Environment {
            ambient: [0.3, 0.3, 0.36],
            bands: 4,
            band_dither: false,
            palette: Some(palette),
            fog: Some(Fog {
                color: [0.02, 0.025, 0.04],
                start: 10.0,
                end: 40.0,
                steps: 4,
            }),
        },
        ..Default::default()
    }
}

/// The median wall time of rendering `snap` and reading the frame back.
fn median_frame(gpu: &Gpu, renderer: &mut Renderer, snap: &Snapshot) -> anyhow::Result<Duration> {
    // Warm up: first frames build pipelines and shadow maps.
    for _ in 0..3 {
        renderer.render(gpu, snap, snap, 1.0);
        renderer.capture(gpu)?;
    }
    let mut times = Vec::with_capacity(FRAMES);
    for _ in 0..FRAMES {
        #[expect(
            clippy::disallowed_methods,
            reason = "profiling a prototype, not simulation"
        )]
        let start = Instant::now();
        renderer.render(gpu, snap, snap, 1.0);
        renderer.capture(gpu)?;
        times.push(start.elapsed());
    }
    times.sort_unstable();
    Ok(times[FRAMES / 2])
}

/// The demo's assets, built from its sources.
fn demo_assets() -> anyhow::Result<AssetSet> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let sources = oxel_asset::build::read_sources(&root).map_err(anyhow::Error::msg)?;
    let refs: Vec<(&str, &str)> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    AssetSet::build(&refs).map_err(|e| anyhow::anyhow!("{e}"))
}

/// Parses the positions and faces of an OBJ file into a flat-shaded mesh in
/// one skin colour. Faces with more than three corners are fanned.
fn load_obj(path: &Path) -> anyhow::Result<MeshData> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    parse_obj(&text).with_context(|| format!("parse {}", path.display()))
}

fn parse_obj(text: &str) -> anyhow::Result<MeshData> {
    let surface = Surface::flat(SKIN);
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut mesh = MeshData::default();
    for (n, line) in text.lines().enumerate() {
        let mut words = line.split_whitespace();
        match words.next() {
            Some("v") => {
                let mut p = [0.0f32; 3];
                for c in &mut p {
                    *c = words
                        .next()
                        .with_context(|| format!("line {}: short vertex", n + 1))?
                        .parse()
                        .with_context(|| format!("line {}: bad number", n + 1))?;
                }
                positions.push(p);
            }
            Some("f") => {
                let corners = words
                    .map(|w| {
                        let i: i64 = w.split('/').next().unwrap_or("").parse()?;
                        let len = i64::try_from(positions.len())?;
                        let i = if i < 0 { len + i } else { i - 1 };
                        let i = usize::try_from(i)?;
                        positions
                            .get(i)
                            .copied()
                            .with_context(|| format!("vertex {i} out of range"))
                    })
                    .collect::<anyhow::Result<Vec<_>>>()
                    .with_context(|| format!("line {}", n + 1))?;
                if corners.len() < 3 {
                    bail!("line {}: face with {} corners", n + 1, corners.len());
                }
                for k in 1..corners.len() - 1 {
                    push_triangle(&mut mesh, [corners[0], corners[k], corners[k + 1]], surface);
                }
            }
            _ => {}
        }
    }
    if mesh.indices.is_empty() {
        bail!("no faces");
    }
    Ok(mesh)
}

fn push_triangle(mesh: &mut MeshData, p: [[f32; 3]; 3], surface: Surface) {
    let sub = |a: [f32; 3], b: [f32; 3]| [a[0] - b[0], a[1] - b[1], a[2] - b[2]];
    let (e1, e2) = (sub(p[1], p[0]), sub(p[2], p[0]));
    let c = [
        e1[1] * e2[2] - e1[2] * e2[1],
        e1[2] * e2[0] - e1[0] * e2[2],
        e1[0] * e2[1] - e1[1] * e2[0],
    ];
    let len = (c[0] * c[0] + c[1] * c[1] + c[2] * c[2]).sqrt();
    if len <= 0.0 {
        return;
    }
    let normal = c.map(|x| x / len);
    let base = u32::try_from(mesh.vertices.len()).expect("body meshes fit in u32");
    for pos in p {
        mesh.vertices.push(Vertex {
            pos,
            normal,
            color: surface.tint,
            uv: [0.0, 0.0],
            tangent: [0.0; 3],
            bitangent: [0.0; 3],
            layer: surface.layer,
            flags: surface.flags,
        });
    }
    mesh.indices.extend([base, base + 1, base + 2]);
}

fn y_range(mesh: &MeshData) -> (f32, f32) {
    mesh.vertices
        .iter()
        .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), v| {
            (lo.min(v.pos[1]), hi.max(v.pos[1]))
        })
}

/// Copies the `[x, y, w, h]` rectangle of `src`, scaled by `k`, into `dst` at `(x, y)`.
fn blit(dst: &mut Image, src: &Image, rect: [u32; 4], x: u32, y: u32, k: u32) {
    let [rx, ry, rw, rh] = rect;
    for sy in 0..rh * k {
        for sx in 0..rw * k {
            dst.set(x + sx, y + sy, src.get(rx + sx / k, ry + sy / k));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_triangles_and_fans_quads() {
        let text =
            "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3\nf 1//1 2//1 3//1 4//1\nf -4 -3 -2\n";
        let mesh = parse_obj(text).expect("valid obj");
        assert_eq!(mesh.indices.len() / 3, 4);
        // Counter-clockwise seen from +Z: the normal points at +Z.
        assert_eq!(mesh.vertices[0].normal, [0.0, 0.0, 1.0]);
    }

    #[test]
    fn rejects_bad_faces() {
        for text in ["v 0 0 0\nf 1 2 3\n", "v 0 0 0\nv 1 0 0\nf 1 2\n", "v 0 0\n"] {
            assert!(parse_obj(text).is_err(), "{text:?}");
        }
    }
}
