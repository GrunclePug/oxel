//! `oxel rt-spike`: measurements for the ray-traced tier's go/no-go gate
//! (docs/raytracing.md). It opens a device for the `Rt` tier and builds a
//! scene to trace: a game scene's models, and optionally a synthetic open
//! world around it (level-0 terrain patches, tree proxies) and moving bodies
//! whose bottom levels are rebuilt every frame. Static bottom levels are
//! compacted. Bodies go either into the one top level, rebuilt every frame,
//! or into a second top level of their own (`--split`). Per pixel it traces
//! a camera ray, a fixed sun-disk pattern of shadow rays and a fixed
//! hemisphere of short ambient occlusion rays about the hit triangle's
//! normal. It reports build and trace times and rays a second, and writes
//! the last frame as a debug image.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use clap::Args;
use oxel_asset::AssetSet;
use oxel_core::glam::{DVec3, Mat4, Quat, Vec3};
use oxel_core::libm;
use oxel_render::{AdapterChoice, Gpu, Tier};

/// Arguments of `oxel rt-spike`.
#[derive(Args, Debug)]
pub struct RtSpikeArgs {
    /// The game's asset directory.
    #[arg(long)]
    pub assets: PathBuf,
    /// The scene to trace: `scene/<name>`.
    pub scene: String,
    /// Adapter: `auto`, `software` (lavapipe), or part of a name.
    #[arg(long, default_value = "auto")]
    pub adapter: AdapterChoice,
    /// Image size, WIDTHxHEIGHT; the default is the 2x canvas with the
    /// stabilizer's margins.
    #[arg(long, default_value = "940x528")]
    pub size: String,
    /// Shadow rays across the sun's disk, per pixel.
    #[arg(long, default_value_t = 8)]
    pub sun_rays: u32,
    /// Ambient occlusion rays, per pixel.
    #[arg(long, default_value_t = 16)]
    pub ao_rays: u32,
    /// The sun's elevation in degrees.
    #[arg(long, default_value_t = 35.0)]
    pub sun_elevation: f64,
    /// Copies of the scene's instances, tiled beside it, to load the top level.
    #[arg(long, default_value_t = 1)]
    pub copies: u32,
    /// Synthetic terrain around the camera out to this many metres: level-0
    /// patches (32 m, 1 m spacing); 0 for none.
    #[arg(long, default_value_t = 0.0)]
    pub world: f64,
    /// Tree proxies scattered over the synthetic terrain.
    #[arg(long, default_value_t = 0)]
    pub trees: u32,
    /// Bodies (the asset set's first humanoid body, full detail) whose bottom
    /// levels are rebuilt every frame.
    #[arg(long, default_value_t = 0)]
    pub bodies: u32,
    /// Put the bodies in a second top level of their own, rebuilt every
    /// frame, instead of rebuilding one top level of everything.
    #[arg(long)]
    pub split: bool,
    /// Frames to time.
    #[arg(long, default_value_t = 20)]
    pub frames: u32,
    /// Output directory for `rt-spike.png` and `rt-spike.txt`.
    #[arg(long)]
    pub out: PathBuf,
}

/// Geometry on the CPU: positions and triangle indices, local to the mesh.
struct Mesh {
    positions: Vec<[f32; 3]>,
    indices: Vec<u32>,
}

/// An instance of a mesh.
struct Placed {
    mesh: usize,
    at: Mat4,
}

/// Now, for timing: the spike is a profile, the one use wall-clock time may have.
#[expect(
    clippy::disallowed_methods,
    reason = "the spike measures build and trace times; nothing simulated reads it"
)]
fn now() -> Instant {
    Instant::now()
}

fn ms(d: Duration) -> f64 {
    d.as_secs_f64() * 1000.0
}

fn wait(gpu: &Gpu) -> anyhow::Result<()> {
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map(|_| ())
        .map_err(|e| anyhow::anyhow!("wait for the GPU: {e}"))
}

fn median(mut v: Vec<f64>) -> f64 {
    v.sort_by(f64::total_cmp);
    v.get(v.len() / 2).copied().unwrap_or(0.0)
}

/// A hash of `i` in [0, 1).
fn hash(i: u64) -> f64 {
    let mut z = i.wrapping_add(0x9e37_79b9_7f4a_7c15);
    z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
    z ^= z >> 31;
    (z >> 11) as f64 / (1u64 << 53) as f64
}

/// The synthetic terrain's height: rolling hills with small bumps, flattened
/// to the scene's ground (y 0) within 40 m of `flat`, fully free by 80 m.
fn height(x: f64, z: f64, flat: (f64, f64)) -> f64 {
    let (sin, cos) = (libm::sin, libm::cos);
    let h = 3.0 * sin(x / 23.0) * cos(z / 17.0)
        + 1.5 * sin((x + z) / 9.0)
        + 0.4 * sin(x / 3.1) * cos(z / 2.7)
        + 6.0 * sin(x / 71.0) * sin(z / 53.0);
    let d = libm::hypot(x - flat.0, z - flat.1);
    let t = ((d - 40.0) / 40.0).clamp(0.0, 1.0);
    h * t * t * (3.0 - 2.0 * t) - 0.05
}

/// A level-0 terrain patch with its corner at (x0, z0): 32 quads a side at
/// 1 m, in world coordinates.
fn patch(x0: f64, z0: f64, flat: (f64, f64)) -> Mesh {
    let n = 32u32;
    let mut positions = Vec::new();
    for j in 0..=n {
        for i in 0..=n {
            let (x, z) = (x0 + f64::from(i), z0 + f64::from(j));
            positions.push([x as f32, height(x, z, flat) as f32, z as f32]);
        }
    }
    let mut indices = Vec::new();
    for j in 0..n {
        for i in 0..n {
            let a = j * (n + 1) + i;
            let (b, c, d) = (a + 1, a + n + 1, a + n + 2);
            indices.extend_from_slice(&[a, c, b, b, c, d]);
        }
    }
    Mesh { positions, indices }
}

/// A tree proxy about 6 m tall: a trunk prism and a double-cone crown, as
/// opaque as the cascades' fixed proxies.
fn tree() -> Mesh {
    let mut positions: Vec<[f32; 3]> = Vec::new();
    let mut indices = Vec::new();
    let ring = |y: f32, r: f32, positions: &mut Vec<[f32; 3]>| -> u32 {
        let base = positions.len() as u32;
        for k in 0..6 {
            let a = k as f32 * std::f32::consts::TAU / 6.0;
            positions.push([r * libm::cosf(a), y, r * libm::sinf(a)]);
        }
        base
    };
    // Trunk: two rings joined.
    let lo = ring(0.0, 0.2, &mut positions);
    let hi = ring(2.5, 0.15, &mut positions);
    for k in 0..6 {
        let (a, b) = (k, (k + 1) % 6);
        indices.extend_from_slice(&[lo + a, hi + a, lo + b, lo + b, hi + a, hi + b]);
    }
    // Crown: a ring with a top and a bottom apex.
    let mid = ring(4.0, 1.8, &mut positions);
    let top = positions.len() as u32;
    positions.push([0.0, 6.5, 0.0]);
    let bottom = top + 1;
    positions.push([0.0, 2.2, 0.0]);
    for k in 0..6 {
        let (a, b) = (mid + k, mid + (k + 1) % 6);
        indices.extend_from_slice(&[a, top, b, b, bottom, a]);
    }
    Mesh { positions, indices }
}

/// Runs `oxel rt-spike`.
///
/// # Errors
///
/// Returns argument, asset, device and GPU errors, including an adapter that
/// can't run the ray-traced tier.
#[expect(
    clippy::too_many_lines,
    reason = "a measurement script, easiest read straight through"
)]
pub fn run(args: &RtSpikeArgs) -> anyhow::Result<()> {
    let Some(scene_name) = args.scene.strip_prefix("scene/") else {
        bail!("name the scene as scene/<name>, such as scene/village");
    };
    let (w, h) = args
        .size
        .split_once('x')
        .and_then(|(a, b)| Some((a.parse::<u32>().ok()?, b.parse::<u32>().ok()?)))
        .context("--size is WIDTHxHEIGHT")?;
    let mut report = String::new();
    let gpu = Gpu::new_tier(&args.adapter, Tier::Rt)?;
    let limits = gpu.device.limits();
    writeln!(report, "adapter: {}", gpu.describe())?;
    writeln!(
        report,
        "limits: {} acceleration structures per stage, {} TLAS instances, {} BLAS primitives",
        limits.max_acceleration_structures_per_shader_stage,
        limits.max_tlas_instance_count,
        limits.max_blas_primitive_count
    )?;

    let (sources, binaries) =
        oxel_asset::build::read_assets(&args.assets).map_err(anyhow::Error::msg)?;
    let refs: Vec<(&str, &str)> = sources
        .iter()
        .map(|(p, t)| (p.as_str(), t.as_str()))
        .collect();
    let bins: Vec<(&str, &[u8])> = binaries
        .iter()
        .map(|(p, b)| (p.as_str(), b.as_slice()))
        .collect();
    let set = AssetSet::build_with(&refs, &bins).map_err(|e| anyhow::anyhow!("{e}"))?;
    let scene = set
        .scenes
        .iter()
        .find(|s| s.name == scene_name)
        .with_context(|| format!("{} has no scene/{scene_name}", args.assets.display()))?;

    // Meshes and static instances: the scene's props and brushes, copied on
    // a grid with --copies, then the synthetic world.
    let mut meshes: Vec<Mesh> = Vec::new();
    let mut statics: Vec<Placed> = Vec::new();
    let mut model_mesh: Vec<Option<usize>> = vec![None; set.models.len()];
    let mut scene_items: Vec<(usize, Mat4)> = Vec::new();
    for prop in &scene.props {
        let at = &prop.at;
        let m = Mat4::from_scale_rotation_translation(
            Vec3::from_array(at.scale),
            at.rotation().as_quat(),
            at.position().as_vec3(),
        );
        scene_items.push((usize::try_from(prop.model.0)?, m));
    }
    if let Some(brushes) = scene.brushes {
        scene_items.push((usize::try_from(brushes.0)?, Mat4::IDENTITY));
    }
    for (model, _) in &scene_items {
        if model_mesh[*model].is_some() {
            continue;
        }
        if let Some(mesh) = set.models[*model]
            .lods
            .first()
            .and_then(|l| l.mesh.as_ref())
        {
            model_mesh[*model] = Some(meshes.len());
            meshes.push(Mesh {
                positions: mesh.vertices.iter().map(|v| v.pos).collect(),
                indices: mesh.indices.clone(),
            });
        }
    }
    let copies = args.copies.max(1);
    let grid = f64::from(copies).sqrt().ceil();
    for c in 0..copies {
        let c = f64::from(c);
        let offset = Vec3::new(
            ((c % grid) * 96.0) as f32,
            0.0,
            ((c / grid).floor() * 96.0) as f32,
        );
        for (model, at) in &scene_items {
            if let Some(mesh) = model_mesh[*model] {
                statics.push(Placed {
                    mesh,
                    at: Mat4::from_translation(offset) * *at,
                });
            }
        }
    }
    let spawn = scene.spawn.position();
    let flat = (spawn.x, spawn.z);
    let mut terrain_triangles = 0usize;
    if args.world > 0.0 {
        let n = libm::ceil(args.world / 32.0) as i64;
        let (cx, cz) = (
            libm::floor(spawn.x / 32.0) * 32.0,
            libm::floor(spawn.z / 32.0) * 32.0,
        );
        for j in -n..n {
            for i in -n..n {
                let mesh = patch(cx + i as f64 * 32.0, cz + j as f64 * 32.0, flat);
                terrain_triangles += mesh.indices.len() / 3;
                statics.push(Placed {
                    mesh: meshes.len(),
                    at: Mat4::IDENTITY,
                });
                meshes.push(mesh);
            }
        }
    }
    if args.trees > 0 {
        let tree_mesh = meshes.len();
        meshes.push(tree());
        let r = args.world.max(60.0);
        let mut placed = 0u64;
        let mut k = 0u64;
        while placed < u64::from(args.trees) && k < u64::from(args.trees) * 8 {
            let x = spawn.x + (hash(2 * k) * 2.0 - 1.0) * r;
            let z = spawn.z + (hash(2 * k + 1) * 2.0 - 1.0) * r;
            k += 1;
            if libm::hypot(x - flat.0, z - flat.1) < 30.0 {
                continue;
            }
            let s = 0.8 + 0.6 * hash(k + 7_000_000);
            let yaw = hash(k + 9_000_000) * std::f64::consts::TAU;
            statics.push(Placed {
                mesh: tree_mesh,
                at: Mat4::from_scale_rotation_translation(
                    Vec3::splat(s as f32),
                    Quat::from_rotation_y(yaw as f32),
                    Vec3::new(x as f32, height(x, z, flat) as f32, z as f32),
                ),
            });
            placed += 1;
        }
    }
    let rot: Quat = scene.spawn.rotation().as_quat();
    let fwd = rot * Vec3::NEG_Z;
    let right = rot * Vec3::X;
    let up = rot * Vec3::Y;
    let mut dynamics: Vec<Placed> = Vec::new();
    if args.bodies > 0 {
        let body = set
            .bodies
            .iter()
            .find(|b| b.rig == oxel_asset::format::RigKind::Humanoid)
            .context("the asset set has no humanoid body")?;
        let level = &body.levels[0];
        let body_mesh = meshes.len();
        meshes.push(Mesh {
            positions: level.positions.clone(),
            indices: level.triangles.iter().flatten().copied().collect(),
        });
        for b in 0..args.bodies {
            // In rows ahead of the camera, facing it.
            let row = f64::from(b / 8);
            let col = f64::from(b % 8) - 3.5;
            let at = spawn.as_vec3() + fwd * (6.0 + 2.0 * row as f32) + right * (1.2 * col as f32);
            dynamics.push(Placed {
                mesh: body_mesh,
                at: Mat4::from_rotation_translation(
                    rot * Quat::from_rotation_y(std::f32::consts::PI),
                    at,
                ),
            });
        }
    }

    // One geometry store for every mesh: positions flat, indices local to
    // their mesh; the table holds each mesh's first position and index.
    let mut positions: Vec<u8> = Vec::new();
    let mut indices: Vec<u8> = Vec::new();
    let mut table: Vec<u8> = Vec::new();
    let mut bases: Vec<(u32, u32)> = Vec::new();
    let (mut vbase, mut ibase) = (0u32, 0u32);
    for mesh in &meshes {
        bases.push((vbase, ibase));
        table.extend_from_slice(&vbase.to_le_bytes());
        table.extend_from_slice(&ibase.to_le_bytes());
        for p in &mesh.positions {
            for c in p {
                positions.extend_from_slice(&c.to_le_bytes());
            }
        }
        for i in &mesh.indices {
            indices.extend_from_slice(&i.to_le_bytes());
        }
        vbase += u32::try_from(mesh.positions.len())?;
        ibase += u32::try_from(mesh.indices.len())?;
    }
    let make = |label: &str, data: &[u8], usage: wgpu::BufferUsages| {
        let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
            label: Some(label),
            size: (data.len() as u64).max(16),
            usage: usage | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        gpu.queue.write_buffer(&buffer, 0, data);
        buffer
    };
    let geometry = wgpu::BufferUsages::BLAS_INPUT | wgpu::BufferUsages::STORAGE;
    let position_buffer = make("rt positions", &positions, geometry);
    let index_buffer = make("rt indices", &indices, geometry);
    let table_buffer = make("rt meshes", &table, wgpu::BufferUsages::STORAGE);
    let sizes: Vec<wgpu::BlasTriangleGeometrySizeDescriptor> = meshes
        .iter()
        .map(|m| -> anyhow::Result<_> {
            Ok(wgpu::BlasTriangleGeometrySizeDescriptor {
                vertex_format: wgpu::VertexFormat::Float32x3,
                vertex_count: u32::try_from(m.positions.len())?,
                index_format: Some(wgpu::IndexFormat::Uint32),
                index_count: Some(u32::try_from(m.indices.len())?),
                flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
            })
        })
        .collect::<anyhow::Result<_>>()?;
    let geometry_of = |mesh: usize| wgpu::BlasTriangleGeometry {
        size: &sizes[mesh],
        vertex_buffer: &position_buffer,
        first_vertex: bases[mesh].0,
        vertex_stride: 12,
        index_buffer: Some(&index_buffer),
        first_index: Some(bases[mesh].1),
        transform_buffer: None,
        transform_buffer_offset: None,
    };
    let blas_for = |mesh: usize, flags: wgpu::AccelerationStructureFlags| {
        gpu.device.create_blas(
            &wgpu::CreateBlasDescriptor {
                label: Some("rt mesh"),
                flags,
                update_mode: wgpu::AccelerationStructureUpdateMode::Build,
            },
            wgpu::BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![sizes[mesh].clone()],
            },
        )
    };

    // Static bottom levels: built once, then compacted.
    let mut used: Vec<usize> = statics.iter().map(|p| p.mesh).collect();
    used.sort_unstable();
    used.dedup();
    let start = now();
    let mut static_blas: Vec<Option<wgpu::Blas>> = vec![None; meshes.len()];
    for &m in &used {
        static_blas[m] = Some(blas_for(
            m,
            wgpu::AccelerationStructureFlags::ALLOW_COMPACTION
                | wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        ));
    }
    {
        let entries: Vec<wgpu::BlasBuildEntry<'_>> = used
            .iter()
            .filter_map(|&m| {
                static_blas[m].as_ref().map(|blas| wgpu::BlasBuildEntry {
                    blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![geometry_of(m)]),
                })
            })
            .collect();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures(entries.iter(), std::iter::empty::<&wgpu::Tlas>());
        gpu.queue.submit([encoder.finish()]);
    }
    wait(&gpu)?;
    let static_triangles: usize = used.iter().map(|&m| meshes[m].indices.len() / 3).sum();
    writeln!(
        report,
        "static bottom levels: {} meshes, {static_triangles} triangles ({terrain_triangles} terrain); build {:.2} ms",
        used.len(),
        ms(start.elapsed())
    )?;
    let start = now();
    let ready = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for blas in static_blas.iter().flatten() {
        let ready = ready.clone();
        blas.prepare_compaction_async(move |r| {
            if r.is_ok() {
                ready.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
    }
    wait(&gpu)?;
    for blas in static_blas.iter_mut().flatten() {
        if blas.ready_for_compaction() {
            *blas = gpu.queue.compact_blas(blas);
        }
    }
    wait(&gpu)?;
    writeln!(
        report,
        "compaction: {} of {} ready; {:.2} ms",
        ready.load(std::sync::atomic::Ordering::SeqCst),
        used.len(),
        ms(start.elapsed())
    )?;

    // Body bottom levels, rebuilt every frame for speed of building.
    let body_blas: Vec<wgpu::Blas> = dynamics
        .iter()
        .map(|p| blas_for(p.mesh, wgpu::AccelerationStructureFlags::PREFER_FAST_BUILD))
        .collect();
    let transform = |m: &Mat4| -> [f32; 12] {
        let r = [m.row(0), m.row(1), m.row(2)];
        [
            r[0].x, r[0].y, r[0].z, r[0].w, r[1].x, r[1].y, r[1].z, r[1].w, r[2].x, r[2].y, r[2].z,
            r[2].w,
        ]
    };
    let custom = |mesh: usize| u32::try_from(mesh).unwrap_or(0) & 0x00ff_ffff;
    let static_count = u32::try_from(statics.len())?;
    let body_count = u32::try_from(dynamics.len())?;
    let (main_count, second_count) = if args.split {
        (static_count, body_count.max(1))
    } else {
        (static_count + body_count, 1)
    };
    let mut main = gpu.device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("rt scene"),
        max_instances: main_count.max(1),
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    });
    let mut second = gpu.device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("rt bodies"),
        max_instances: second_count,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    });
    let fill_statics = |tlas: &mut wgpu::Tlas| -> anyhow::Result<()> {
        for (i, p) in statics.iter().enumerate() {
            let blas = static_blas[p.mesh]
                .as_ref()
                .context("static bottom level")?;
            *tlas.get_mut_single(i).context("room in the top level")? = Some(
                wgpu::TlasInstance::new(blas, transform(&p.at), custom(p.mesh), 0xff),
            );
        }
        Ok(())
    };
    let fill_bodies = |tlas: &mut wgpu::Tlas, first: usize| -> anyhow::Result<()> {
        for (i, (p, blas)) in dynamics.iter().zip(&body_blas).enumerate() {
            *tlas
                .get_mut_single(first + i)
                .context("room in the top level")? = Some(wgpu::TlasInstance::new(
                blas,
                transform(&p.at),
                custom(p.mesh),
                0xff,
            ));
        }
        Ok(())
    };
    if body_count == 0 {
        // A top level must hold something; park an instance far away.
        if let Some(blas) = static_blas.iter().flatten().next() {
            *second.get_mut_single(0).context("room")? = Some(wgpu::TlasInstance::new(
                blas,
                transform(&Mat4::from_translation(Vec3::splat(-1.0e6))),
                0,
                0xff,
            ));
        }
    }
    // The static top level's rebuild (a signature change), and the parked
    // second level's first build, once.
    let start = now();
    fill_statics(&mut main)?;
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.build_acceleration_structures(
        std::iter::empty::<&wgpu::BlasBuildEntry<'_>>(),
        [&main, &second],
    );
    let cmd = encoder.finish();
    let static_cpu = start.elapsed();
    gpu.queue.submit([cmd]);
    wait(&gpu)?;
    writeln!(
        report,
        "static top level: {static_count} instances; fill and encode {:.3} ms, with GPU {:.3} ms",
        ms(static_cpu),
        ms(start.elapsed())
    )?;

    // The trace.
    let shader = gpu
        .device
        .create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("rt spike"),
            source: wgpu::ShaderSource::Wgsl(include_str!("rt_spike.wgsl").into()),
        });
    let pipeline = gpu
        .device
        .create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("rt spike"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
    let image = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("rt spike image"),
        size: wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::STORAGE_BINDING | wgpu::TextureUsages::COPY_SRC,
        view_formats: &[],
    });
    let counter = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike rays"),
        size: 4,
        usage: wgpu::BufferUsages::STORAGE
            | wgpu::BufferUsages::COPY_SRC
            | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let eye: DVec3 = spawn + DVec3::new(0.0, 1.6, 0.0);
    let elevation = args.sun_elevation.to_radians();
    let azimuth = 140f64.to_radians();
    let (sin, cos) = (libm::sin, libm::cos);
    let sun = DVec3::new(
        cos(elevation) * sin(azimuth),
        sin(elevation),
        cos(elevation) * cos(azimuth),
    )
    .as_vec3();
    let params = |count_rays: u32| -> Vec<u8> {
        let tan_half = libm::tanf(30f32.to_radians());
        let aspect = w as f32 / h as f32;
        let floats = [
            eye.x as f32,
            eye.y as f32,
            eye.z as f32,
            tan_half,
            fwd.x,
            fwd.y,
            fwd.z,
            aspect,
            right.x,
            right.y,
            right.z,
            0.0,
            up.x,
            up.y,
            up.z,
            0.0,
            sun.x,
            sun.y,
            sun.z,
            // The sun's disk: 0.27 degrees in angular radius.
            libm::tanf(0.27f32.to_radians()),
        ];
        let mut out: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        for u in [
            w,
            h,
            args.sun_rays,
            args.ao_rays,
            count_rays,
            u32::from(args.split),
            0,
            0,
        ] {
            out.extend_from_slice(&u.to_le_bytes());
        }
        out
    };
    let uniform = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike params"),
        size: params(0).len() as u64,
        usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    let view = image.create_view(&Default::default());
    let timestamps = gpu.device.features().contains(
        wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
    );
    let query = timestamps.then(|| {
        gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("rt spike"),
            ty: wgpu::QueryType::Timestamp,
            count: 3,
        })
    });
    let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike resolve"),
        size: 24,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike readback"),
        size: 24,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let read = |buffer: &wgpu::Buffer| -> anyhow::Result<Vec<u8>> {
        let (tx, rx) = std::sync::mpsc::channel();
        buffer.slice(..).map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        wait(&gpu)?;
        rx.recv()?.map_err(|e| anyhow::anyhow!("map: {e}"))?;
        let data = buffer
            .slice(..)
            .get_mapped_range()
            .map_err(|e| anyhow::anyhow!("map: {e:?}"))?
            .to_vec();
        buffer.unmap();
        Ok(data)
    };

    // A frame: rebuild the bodies' bottom levels and the top level they're
    // in (all of it, or their own), then trace. Returns CPU encode, GPU build
    // and GPU trace milliseconds.
    let frame = |count_rays: u32,
                 main: &mut wgpu::Tlas,
                 second: &mut wgpu::Tlas|
     -> anyhow::Result<(f64, f64, f64)> {
        gpu.queue.write_buffer(&uniform, 0, &params(count_rays));
        gpu.queue.write_buffer(&counter, 0, &0u32.to_le_bytes());
        let start = now();
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        if let Some(q) = &query {
            encoder.write_timestamp(q, 0);
        }
        {
            let entries: Vec<wgpu::BlasBuildEntry<'_>> = dynamics
                .iter()
                .zip(&body_blas)
                .map(|(p, blas)| wgpu::BlasBuildEntry {
                    blas,
                    geometry: wgpu::BlasGeometries::TriangleGeometries(vec![geometry_of(p.mesh)]),
                })
                .collect();
            if args.split {
                if body_count > 0 {
                    fill_bodies(second, 0)?;
                    encoder
                        .build_acceleration_structures(entries.iter(), std::iter::once(&*second));
                }
            } else {
                fill_statics(main)?;
                fill_bodies(main, statics.len())?;
                encoder.build_acceleration_structures(entries.iter(), std::iter::once(&*main));
            }
        }
        if let Some(q) = &query {
            encoder.write_timestamp(q, 1);
        }
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("rt spike"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: main.as_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&view),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: counter.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: second.as_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: position_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: index_buffer.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 7,
                    resource: table_buffer.as_entire_binding(),
                },
            ],
        });
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        if let Some(q) = &query {
            encoder.write_timestamp(q, 2);
            encoder.resolve_query_set(q, 0..3, &resolve, 0);
            encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, 24);
        }
        let cmd = encoder.finish();
        let cpu = ms(start.elapsed());
        let submitted = now();
        gpu.queue.submit([cmd]);
        if query.is_some() {
            let data = read(&readback)?;
            let t = |i: usize| -> anyhow::Result<u64> {
                Ok(u64::from_le_bytes(data[i * 8..i * 8 + 8].try_into()?))
            };
            let period = f64::from(gpu.queue.get_timestamp_period()) / 1e6;
            let (t0, t1, t2) = (t(0)?, t(1)?, t(2)?);
            Ok((
                cpu,
                t1.saturating_sub(t0) as f64 * period,
                t2.saturating_sub(t1) as f64 * period,
            ))
        } else {
            wait(&gpu)?;
            Ok((cpu, 0.0, ms(submitted.elapsed())))
        }
    };

    // One counted frame for the ray count, then timed frames.
    frame(1, &mut main, &mut second)?;
    let staging = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike rays read"),
        size: 4,
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_buffer_to_buffer(&counter, 0, &staging, 0, 4);
    gpu.queue.submit([encoder.finish()]);
    let rays = u32::from_le_bytes(read(&staging)?[..4].try_into()?);
    let (mut cpus, mut builds, mut traces) = (Vec::new(), Vec::new(), Vec::new());
    for _ in 0..args.frames.max(1) {
        let (c, b, t) = frame(0, &mut main, &mut second)?;
        cpus.push(c);
        builds.push(b);
        traces.push(t);
    }
    let trace = median(traces);
    writeln!(
        report,
        "per frame ({}, {body_count} bodies of {} triangles rebuilt): CPU encode {:.3} ms, GPU build {:.3} ms",
        if args.split {
            "bodies in their own top level"
        } else {
            "one top level rebuilt"
        },
        dynamics
            .first()
            .map_or(0, |p| meshes[p.mesh].indices.len() / 3),
        median(cpus),
        median(builds)
    )?;
    writeln!(
        report,
        "trace {w}x{h}, {} sun + {} AO rays, sun at {} degrees: {rays} rays a frame ({:.1} a pixel); {trace:.3} ms ({} timer); {:.0} Mrays/s",
        args.sun_rays,
        args.ao_rays,
        args.sun_elevation,
        f64::from(rays) / f64::from(w * h),
        if timestamps { "GPU" } else { "wall" },
        f64::from(rays) / trace / 1000.0
    )?;

    // The image.
    let row = (w * 4).next_multiple_of(256);
    let pixels = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike pixels"),
        size: u64::from(row * h),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.copy_texture_to_buffer(
        image.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &pixels,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(row),
                rows_per_image: Some(h),
            },
        },
        wgpu::Extent3d {
            width: w,
            height: h,
            depth_or_array_layers: 1,
        },
    );
    gpu.queue.submit([encoder.finish()]);
    let data = read(&pixels)?;
    let mut img = oxel_render::image::Image::new(w, h, [0, 0, 0, 255]);
    for y in 0..h {
        let start = (y * row) as usize;
        let end = start + (w * 4) as usize;
        img.rgba[(y * w * 4) as usize..((y + 1) * w * 4) as usize]
            .copy_from_slice(&data[start..end]);
    }
    std::fs::create_dir_all(&args.out).with_context(|| format!("create {}", args.out.display()))?;
    img.write_png(&args.out.join("rt-spike.png"))?;
    std::fs::write(args.out.join("rt-spike.txt"), &report)
        .with_context(|| format!("write {}", args.out.display()))?;
    print!("{report}");
    Ok(())
}
