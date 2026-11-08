//! Prototype: a female MakeHuman body at four detail levels, flat and smooth
//! shaded, through the real pixel pipeline (docs/prototypes/makehuman.md).
//!
//! `cargo run --release -p oxel-tool --example body_proto -- <obj-dir> <out-dir>`
//!
//! Reads `body_full.obj`, `body_12k.obj`, `body_6k.obj` and `body_3k.obj` from
//! `<obj-dir>` (written by `prototypes/makehuman/make_body.py`), renders each
//! level alone in each view with flat and with smooth normals, and writes
//! `sheet_flat.png`, `sheet_smooth.png`, `closeup.png` and `times.txt` into
//! `<out-dir>`.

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
/// Sheet tiles show each canvas at this integer scale.
const SCALE: u32 = 2;
const GAP: u32 = 8;
/// Height of a label strip above each tile, in sheet pixels.
const LABEL_H: u32 = 20;
/// Label glyph scale (3x5 glyphs).
const FONT: u32 = 3;
const FRAMES: usize = 20;
/// The levels: OBJ file and label.
const LEVELS: [(&str, &str); 4] = [
    ("body_full.obj", "FULL"),
    ("body_12k.obj", "12K"),
    ("body_6k.obj", "6K"),
    ("body_3k.obj", "3K"),
];
const SHADINGS: [(Shading, &str); 2] = [(Shading::Flat, "FLAT"), (Shading::Smooth, "SMOOTH")];
/// The close-up: this many canvas pixels around the figure, at `ZOOM`.
const CROP: [u32; 2] = [80, 180];
const ZOOM: u32 = 4;

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Shading {
    /// Every triangle carries its own face normal.
    Flat,
    /// Every vertex carries the angle-weighted average of its faces' normals.
    Smooth,
}

/// An indexed triangle mesh as read from OBJ.
struct Obj {
    positions: Vec<[f32; 3]>,
    triangles: Vec<[usize; 3]>,
}

fn main() -> anyhow::Result<()> {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let [obj_dir, out_dir] = args.as_slice() else {
        bail!("usage: body_proto <obj-dir> <out-dir>");
    };
    let (obj_dir, out_dir) = (PathBuf::from(obj_dir), PathBuf::from(out_dir));
    std::fs::create_dir_all(&out_dir).with_context(|| format!("create {}", out_dir.display()))?;

    let mut report = String::new();
    // Model ids: level * 2 + shading, then the floor.
    let mut meshes = Vec::new();
    for (file, label) in LEVELS {
        let obj = load_obj(&obj_dir.join(file))?;
        for (shading, _) in SHADINGS {
            meshes.push(build_mesh(&obj, shading));
        }
        let (lo, hi) = y_range(&meshes[meshes.len() - 1]);
        writeln!(
            report,
            "{label}: {} vertices, {} triangles, {lo:.3} to {hi:.3} m",
            obj.positions.len(),
            obj.triangles.len()
        )?;
    }
    let floor_id = u32::try_from(meshes.len())?;
    meshes.push(MeshData::cuboid([40.0, 0.2, 80.0], FLOOR));

    let demo = demo_assets()?;
    let mut set = AssetSet::from_meshes(meshes, demo.textures);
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
    let (cw, ch) = (config.width, config.height);
    let tile_w = cw * SCALE;
    let tile_h = ch * SCALE + LABEL_H;
    let cols = u32::try_from(LEVELS.len())?;
    let rows = u32::try_from(views.len())?;
    let bg = [24, 22, 28, 255];
    let mut sheets = [0, 1].map(|_| {
        Image::new(
            cols * tile_w + (cols - 1) * GAP,
            rows * tile_h + (rows - 1) * GAP,
            bg,
        )
    });
    let zoom_w = CROP[0] * ZOOM;
    let zooms = cols * 2;
    let mut closeup = Image::new(
        zooms * zoom_w + (zooms - 1) * GAP,
        CROP[1] * ZOOM + LABEL_H,
        bg,
    );

    writeln!(
        report,
        "median frame time over {FRAMES} frames (render + readback), ms:"
    )?;
    let mut header = format!("{:<13}", "view");
    for (_, level) in LEVELS {
        for (_, shade) in SHADINGS {
            write!(header, " {:>10}", format!("{level} {}", &shade[..1]))?;
        }
    }
    writeln!(report, "{}", header.trim_end())?;
    for (row, (vname, vlabel, camera)) in views.iter().enumerate() {
        let row = u32::try_from(row)?;
        let mut line = format!("{vname:<13}");
        for (col, (_, llabel)) in LEVELS.iter().enumerate() {
            let col = u32::try_from(col)?;
            for (s, (_, slabel)) in SHADINGS.iter().enumerate() {
                let model = ModelId(col * 2 + u32::try_from(s)?);
                let snap = snapshot(*camera, model, ModelId(floor_id), palette);
                let t = median_frame(&gpu, &mut renderer, &snap)?;
                write!(line, " {:>10.2}", t.as_secs_f64() * 1000.0)?;
                renderer.render(&gpu, &snap, &snap, 1.0);
                let img = renderer.capture(&gpu)?;
                let (x, y) = (col * (tile_w + GAP), row * (tile_h + GAP));
                let sheet = &mut sheets[s];
                text(sheet, x + 2, y + 2, &format!("{llabel} {slabel} {vlabel}"));
                blit(sheet, &img, [0, 0, cw, ch], x, y + LABEL_H, SCALE);
                if row == 0 {
                    let i = col * 2 + u32::try_from(s)?;
                    let x = i * (zoom_w + GAP);
                    text(&mut closeup, x + 2, 2, &format!("{llabel} {slabel}"));
                    let rect = [(cw - CROP[0]) / 2, (ch - CROP[1]) / 2, CROP[0], CROP[1]];
                    blit(&mut closeup, &img, rect, x, LABEL_H, ZOOM);
                }
            }
        }
        writeln!(report, "{line}")?;
    }
    for (s, (_, name)) in SHADINGS.iter().enumerate() {
        let file = format!("sheet_{}.png", name.to_lowercase());
        sheets[s]
            .write_png(&out_dir.join(&file))
            .with_context(|| format!("write {file}"))?;
    }
    closeup
        .write_png(&out_dir.join("closeup.png"))
        .context("write closeup.png")?;
    std::fs::write(out_dir.join("times.txt"), &report).context("write times.txt")?;
    print!("{report}");
    Ok(())
}

/// The views: from the front at 2 and 8 m, and the demo's third-person camera
/// (boom 3 m, pitch -15 degrees) behind the figure. Name, label, camera.
fn views() -> Vec<(String, String, CameraState)> {
    let vfov = VFOV_DEG.to_radians();
    let mut out: Vec<(String, String, CameraState)> = [2.0, 8.0]
        .into_iter()
        .map(|d: f64| {
            (
                format!("front_{d:02.0}m"),
                format!("{d:.0}M"),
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
    // Behind the figure (it faces +Z), looking +Z past a pivot 1.6 m up.
    let (yaw, pitch, boom) = (std::f64::consts::PI, (-15f64).to_radians(), 3.0);
    let forward = DVec3::new(
        -libm::sin(yaw) * libm::cos(pitch),
        libm::sin(pitch),
        -libm::cos(yaw) * libm::cos(pitch),
    );
    let pivot = DVec3::new(0.0, 1.6, 0.0);
    out.push((
        "third_person".into(),
        "3RD".into(),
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

/// One body at the origin facing +Z over the floor, one shadowed light above
/// and in front of it: the same scene for every level and shading.
fn snapshot(camera: CameraState, body: ModelId, floor: ModelId, palette: PaletteId) -> Snapshot {
    Snapshot {
        camera,
        instances: vec![
            Instance {
                key: EntityKey(10),
                model: body,
                pos: DVec3::ZERO,
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: None,
            },
            Instance {
                key: EntityKey(100),
                model: floor,
                pos: DVec3::new(0.0, -0.1, -10.0),
                rot: DQuat::IDENTITY,
                scale: 1.0,
                flags: InstanceFlags::STATIC | InstanceFlags::CASTS_SHADOW,
                fade: 0,
                skinned: None,
            },
        ],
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

/// The demo's assets, built from its sources (for the palette).
fn demo_assets() -> anyhow::Result<AssetSet> {
    let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
    let sources = oxel_asset::build::read_sources(&root).map_err(anyhow::Error::msg)?;
    let refs: Vec<(&str, &str)> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    AssetSet::build(&refs).map_err(|e| anyhow::anyhow!("{e}"))
}

fn load_obj(path: &Path) -> anyhow::Result<Obj> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    parse_obj(&text).with_context(|| format!("parse {}", path.display()))
}

/// Parses the positions and faces of an OBJ file. Faces with more than three
/// corners are fanned; degenerate (zero-area) triangles are dropped.
fn parse_obj(text: &str) -> anyhow::Result<Obj> {
    let mut obj = Obj {
        positions: Vec::new(),
        triangles: Vec::new(),
    };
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
                obj.positions.push(p);
            }
            Some("f") => {
                let len = i64::try_from(obj.positions.len())?;
                let corners = words
                    .map(|w| {
                        let i: i64 = w.split('/').next().unwrap_or("").parse()?;
                        let i = if i < 0 { len + i } else { i - 1 };
                        if !(0..len).contains(&i) {
                            bail!("vertex {i} out of range");
                        }
                        Ok(usize::try_from(i)?)
                    })
                    .collect::<anyhow::Result<Vec<_>>>()
                    .with_context(|| format!("line {}", n + 1))?;
                if corners.len() < 3 {
                    bail!("line {}: face with {} corners", n + 1, corners.len());
                }
                for k in 1..corners.len() - 1 {
                    let t = [corners[0], corners[k], corners[k + 1]];
                    if face_normal(t.map(|i| obj.positions[i])).is_some() {
                        obj.triangles.push(t);
                    }
                }
            }
            _ => {}
        }
    }
    if obj.triangles.is_empty() {
        bail!("no faces");
    }
    Ok(obj)
}

type V3 = [f32; 3];

fn sub(a: V3, b: V3) -> V3 {
    [a[0] - b[0], a[1] - b[1], a[2] - b[2]]
}

fn dot(a: V3, b: V3) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}

fn normalize(a: V3) -> Option<V3> {
    let len = dot(a, a).sqrt();
    (len > 0.0).then(|| a.map(|x| x / len))
}

/// The unit normal of a counter-clockwise triangle, `None` when degenerate.
fn face_normal(p: [V3; 3]) -> Option<V3> {
    normalize(cross(sub(p[1], p[0]), sub(p[2], p[0])))
}

/// The angle at `a` between the edges to `b` and `c`, in radians.
fn corner_angle(a: V3, b: V3, c: V3) -> f32 {
    let (Some(u), Some(v)) = (normalize(sub(b, a)), normalize(sub(c, a))) else {
        return 0.0;
    };
    libm::acosf(dot(u, v).clamp(-1.0, 1.0))
}

/// Per-position normals: the sum of each face's unit normal weighted by the
/// face's angle at that position, normalised.
fn smooth_normals(obj: &Obj) -> Vec<V3> {
    let mut sums = vec![[0.0f32; 3]; obj.positions.len()];
    for t in &obj.triangles {
        let p = t.map(|i| obj.positions[i]);
        let Some(n) = face_normal(p) else { continue };
        for k in 0..3 {
            let w = corner_angle(p[k], p[(k + 1) % 3], p[(k + 2) % 3]);
            for (s, c) in sums[t[k]].iter_mut().zip(n) {
                *s += w * c;
            }
        }
    }
    sums.into_iter()
        .map(|s| normalize(s).unwrap_or([0.0, 1.0, 0.0]))
        .collect()
}

/// An unindexed mesh in one skin colour with flat or smooth normals.
fn build_mesh(obj: &Obj, shading: Shading) -> MeshData {
    let surface = Surface::flat(SKIN);
    let smooth = (shading == Shading::Smooth).then(|| smooth_normals(obj));
    let mut mesh = MeshData::default();
    for t in &obj.triangles {
        let p = t.map(|i| obj.positions[i]);
        let Some(face) = face_normal(p) else { continue };
        let base = u32::try_from(mesh.vertices.len()).expect("body meshes fit in u32");
        for (k, pos) in p.into_iter().enumerate() {
            let normal = smooth.as_ref().map_or(face, |n| n[t[k]]);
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
    mesh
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

/// A 3x5 glyph, one row per entry, bit 2 the left column. Unknown characters
/// draw blank.
fn glyph(c: char) -> [u8; 5] {
    match c {
        '0' => [7, 5, 5, 5, 7],
        '1' => [2, 6, 2, 2, 7],
        '2' => [7, 1, 7, 4, 7],
        '3' => [7, 1, 3, 1, 7],
        '6' => [7, 4, 7, 5, 7],
        '8' => [7, 5, 7, 5, 7],
        'A' => [2, 5, 7, 5, 5],
        'D' => [6, 5, 5, 5, 6],
        'F' => [7, 4, 6, 4, 4],
        'H' => [5, 5, 7, 5, 5],
        'K' => [5, 5, 6, 5, 5],
        'L' => [4, 4, 4, 4, 7],
        'M' => [5, 7, 7, 5, 5],
        'O' => [7, 5, 5, 5, 7],
        'R' => [6, 5, 6, 5, 5],
        'S' => [7, 4, 7, 1, 7],
        'T' => [7, 2, 2, 2, 2],
        'U' => [5, 5, 5, 5, 7],
        _ => [0; 5],
    }
}

/// Draws `s` in white at `(x, y)` with glyphs scaled by `FONT`.
fn text(dst: &mut Image, x: u32, y: u32, s: &str) {
    let mut cx = x;
    for c in s.chars() {
        for (row, bits) in glyph(c).into_iter().enumerate() {
            let row = u32::try_from(row).expect("five rows");
            for col in 0..3u32 {
                if bits & (4 >> col) != 0 {
                    for dy in 0..FONT {
                        for dx in 0..FONT {
                            let (px, py) = (cx + col * FONT + dx, y + row * FONT + dy);
                            if px < dst.width && py < dst.height {
                                dst.set(px, py, [235, 235, 235, 255]);
                            }
                        }
                    }
                }
            }
        }
        cx += 4 * FONT;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_triangles_and_fans_quads() {
        let text =
            "v 0 0 0\nv 1 0 0\nv 1 1 0\nv 0 1 0\nf 1 2 3\nf 1//1 2//1 3//1 4//1\nf -4 -3 -2\n";
        let obj = parse_obj(text).expect("valid obj");
        assert_eq!(obj.triangles.len(), 4);
        let mesh = build_mesh(&obj, Shading::Flat);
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

    /// The outside corner of a unit cube at the origin: three faces, outward
    /// normals -X, -Y, -Z. The -Z and -X squares are split by a diagonal
    /// through the corner (two 45 degree triangles there), the -Y square by
    /// the other diagonal (one 90 degree triangle there). Angle weighting
    /// gives every face 90 degrees, so the corner normal is the diagonal;
    /// per-triangle or area weighting would tilt it towards -Z and -X.
    #[test]
    fn smooth_normals_are_angle_weighted() {
        let text = "\
v 0 0 0\nv 0 1 0\nv 1 1 0\nv 1 0 0\nv 1 0 1\nv 0 0 1\nv 0 1 1\n\
f 1 2 3 4\n\
f 1 4 6\nf 4 5 6\n\
f 1 6 7 2\n";
        let obj = parse_obj(text).expect("valid obj");
        let normals = smooth_normals(&obj);
        let d = -1.0 / 3f32.sqrt();
        for (got, want) in normals[0].iter().zip([d, d, d]) {
            assert!((got - want).abs() < 1e-6, "{:?}", normals[0]);
        }
        // An edge vertex between the -Z and -Y faces: 90 degrees in one -Z
        // triangle, 45 + 45 in two -Y triangles, so halfway between them.
        let w = normalize([0.0, -1.0, -1.0]).expect("non-zero");
        for (got, want) in normals[3].iter().zip(w) {
            assert!((got - want).abs() < 1e-6, "{:?}", normals[3]);
        }

        let mesh = build_mesh(&obj, Shading::Smooth);
        for v in mesh.vertices.iter().filter(|v| v.pos == [0.0; 3]) {
            assert_eq!(v.normal, normals[0]);
        }
        let flat = build_mesh(&obj, Shading::Flat);
        assert_eq!(flat.vertices[0].normal, [0.0, 0.0, -1.0]);
    }
}
