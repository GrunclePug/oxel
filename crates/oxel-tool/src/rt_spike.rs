//! `oxel rt-spike`: measurements for the ray-traced tier's go/no-go gate
//! (docs/raytracing.md). It opens a device for the `Rt` tier, builds a
//! compacted bottom-level acceleration structure for each model a scene
//! uses and a top level of its instances (optionally copied beside it to
//! load the top level), then traces, per pixel, a camera ray, a fixed
//! sun-disk pattern of shadow rays and a fixed hemisphere of short ambient
//! occlusion rays. It reports build and trace times and rays a second, and
//! writes the last frame as a debug image.

use std::fmt::Write as _;
use std::path::PathBuf;
use std::time::{Duration, Instant};

use anyhow::{Context, bail};
use clap::Args;
use oxel_asset::AssetSet;
use oxel_core::glam::{DVec3, Mat4, Quat, Vec3};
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
    /// Frames to time.
    #[arg(long, default_value_t = 20)]
    pub frames: u32,
    /// Output directory for `rt-spike.png` and `rt-spike.txt`.
    #[arg(long)]
    pub out: PathBuf,
}

/// One bottom-level structure and how many triangles it holds.
struct Built {
    blas: wgpu::Blas,
    triangles: u32,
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

    // The scene's instances: its props, and its brushes where they stand.
    let mut instances: Vec<(usize, Mat4)> = Vec::new();
    for prop in &scene.props {
        let at = &prop.at;
        let m = Mat4::from_scale_rotation_translation(
            Vec3::from_array(at.scale),
            at.rotation().as_quat(),
            at.position().as_vec3(),
        );
        instances.push((usize::try_from(prop.model.0)?, m));
    }
    if let Some(brushes) = scene.brushes {
        instances.push((usize::try_from(brushes.0)?, Mat4::IDENTITY));
    }
    if instances.is_empty() {
        bail!("scene/{scene_name} has nothing to trace");
    }

    // A bottom level for each model used, from its finest level.
    let mut used: Vec<usize> = instances.iter().map(|(m, _)| *m).collect();
    used.sort_unstable();
    used.dedup();
    let mut buffers = Vec::new();
    for &m in &used {
        let model = &set.models[m];
        let Some(mesh) = model.lods.first().and_then(|l| l.mesh.as_ref()) else {
            continue;
        };
        let positions: Vec<u8> = mesh
            .vertices
            .iter()
            .flat_map(|v| v.pos.iter().flat_map(|c| c.to_le_bytes()))
            .collect();
        let indices: Vec<u8> = mesh.indices.iter().flat_map(|i| i.to_le_bytes()).collect();
        let make = |label: &str, data: &[u8]| {
            let buffer = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some(label),
                size: data.len() as u64,
                usage: wgpu::BufferUsages::BLAS_INPUT | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
            gpu.queue.write_buffer(&buffer, 0, data);
            buffer
        };
        let size = wgpu::BlasTriangleGeometrySizeDescriptor {
            vertex_format: wgpu::VertexFormat::Float32x3,
            vertex_count: u32::try_from(mesh.vertices.len())?,
            index_format: Some(wgpu::IndexFormat::Uint32),
            index_count: Some(u32::try_from(mesh.indices.len())?),
            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
        };
        buffers.push((
            m,
            make("rt positions", &positions),
            make("rt indices", &indices),
            size,
        ));
    }
    let start = now();
    let mut built: Vec<(usize, Built)> = buffers
        .iter()
        .map(|(m, _, _, size)| {
            let blas = gpu.device.create_blas(
                &wgpu::CreateBlasDescriptor {
                    label: Some("rt model"),
                    flags: wgpu::AccelerationStructureFlags::ALLOW_COMPACTION
                        | wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                },
                wgpu::BlasGeometrySizeDescriptors::Triangles {
                    descriptors: vec![size.clone()],
                },
            );
            let triangles = size.index_count.unwrap_or(0) / 3;
            (*m, Built { blas, triangles })
        })
        .collect();
    let entries: Vec<wgpu::BlasBuildEntry<'_>> = buffers
        .iter()
        .zip(&built)
        .map(
            |((_, vertices, indices, size), (_, b))| wgpu::BlasBuildEntry {
                blas: &b.blas,
                geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                    wgpu::BlasTriangleGeometry {
                        size,
                        vertex_buffer: vertices,
                        first_vertex: 0,
                        vertex_stride: 12,
                        index_buffer: Some(indices),
                        first_index: Some(0),
                        transform_buffer: None,
                        transform_buffer_offset: None,
                    },
                ]),
            },
        )
        .collect();
    let mut encoder = gpu.device.create_command_encoder(&Default::default());
    encoder.build_acceleration_structures(entries.iter(), std::iter::empty::<&wgpu::Tlas>());
    let encode = start.elapsed();
    gpu.queue.submit([encoder.finish()]);
    wait(&gpu)?;
    let blas_total = start.elapsed();
    let triangles: u64 = built.iter().map(|(_, b)| u64::from(b.triangles)).sum();
    writeln!(
        report,
        "bottom levels: {} models, {triangles} triangles; build {:.2} ms (encode {:.2} ms)",
        built.len(),
        ms(blas_total),
        ms(encode)
    )?;

    // Compaction, deferred: prepare, wait for it, then compact.
    let start = now();
    let ready = std::sync::Arc::new(std::sync::atomic::AtomicUsize::new(0));
    for (_, b) in &built {
        let ready = ready.clone();
        b.blas.prepare_compaction_async(move |r| {
            if r.is_ok() {
                ready.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
            }
        });
    }
    wait(&gpu)?;
    let prepared = ready.load(std::sync::atomic::Ordering::SeqCst);
    for (_, b) in &mut built {
        if b.blas.ready_for_compaction() {
            b.blas = gpu.queue.compact_blas(&b.blas);
        }
    }
    wait(&gpu)?;
    writeln!(
        report,
        "compaction: {prepared} of {} ready; {:.2} ms",
        built.len(),
        ms(start.elapsed())
    )?;

    // The top level: the scene's instances, copied on a grid beside it.
    let copies = args.copies.max(1);
    let grid = f64::from(copies).sqrt().ceil();
    let count = u32::try_from(instances.len())? * copies;
    let mut tlas = gpu.device.create_tlas(&wgpu::CreateTlasDescriptor {
        label: Some("rt scene"),
        max_instances: count,
        flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: wgpu::AccelerationStructureUpdateMode::Build,
    });
    let blas_of = |m: usize| built.iter().find(|(id, _)| *id == m).map(|(_, b)| &b.blas);
    let fill = |tlas: &mut wgpu::Tlas| -> anyhow::Result<()> {
        let mut i = 0usize;
        for c in 0..copies {
            let c = f64::from(c);
            let offset = Vec3::new(
                ((c % grid) * 96.0) as f32,
                0.0,
                ((c / grid).floor() * 96.0) as f32,
            );
            for (m, at) in &instances {
                let Some(blas) = blas_of(*m) else { continue };
                let t = Mat4::from_translation(offset) * *at;
                let r = [t.row(0), t.row(1), t.row(2)];
                let transform = [
                    r[0].x, r[0].y, r[0].z, r[0].w, r[1].x, r[1].y, r[1].z, r[1].w, r[2].x, r[2].y,
                    r[2].z, r[2].w,
                ];
                let slot = tlas
                    .get_mut_single(i)
                    .context("the top level holds every instance")?;
                *slot = Some(wgpu::TlasInstance::new(blas, transform, 0, 0xff));
                i += 1;
            }
        }
        Ok(())
    };
    let mut tlas_cpu = Vec::new();
    let mut tlas_total = Vec::new();
    for _ in 0..args.frames.max(1) {
        let start = now();
        fill(&mut tlas)?;
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        encoder.build_acceleration_structures(
            std::iter::empty::<&wgpu::BlasBuildEntry<'_>>(),
            std::iter::once(&tlas),
        );
        let cmd = encoder.finish();
        tlas_cpu.push(ms(start.elapsed()));
        gpu.queue.submit([cmd]);
        wait(&gpu)?;
        tlas_total.push(ms(start.elapsed()));
    }
    writeln!(
        report,
        "top level: {count} instances; per rebuild CPU {:.3} ms, with GPU {:.3} ms (median of {})",
        median(tlas_cpu),
        median(tlas_total),
        args.frames.max(1)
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
    let spawn = &scene.spawn;
    let eye = spawn.position() + DVec3::new(0.0, 1.6, 0.0);
    let rot: Quat = spawn.rotation().as_quat();
    let fwd = rot * Vec3::NEG_Z;
    let right = rot * Vec3::X;
    let up = rot * Vec3::Y;
    let elevation = args.sun_elevation.to_radians();
    let azimuth = 140f64.to_radians();
    let (sin, cos) = (oxel_core::libm::sin, oxel_core::libm::cos);
    let sun = DVec3::new(
        cos(elevation) * sin(azimuth),
        sin(elevation),
        cos(elevation) * cos(azimuth),
    )
    .as_vec3();
    let params = |count_rays: u32| -> Vec<u8> {
        let tan_half = oxel_core::libm::tanf(30f32.to_radians());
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
            oxel_core::libm::tanf(0.27f32.to_radians()),
        ];
        let mut out: Vec<u8> = floats.iter().flat_map(|f| f.to_le_bytes()).collect();
        for u in [w, h, args.sun_rays, args.ao_rays, count_rays, 0, 0, 0] {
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
    let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("rt spike"),
        layout: &pipeline.get_bind_group_layout(0),
        entries: &[
            wgpu::BindGroupEntry {
                binding: 0,
                resource: tlas.as_binding(),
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
        ],
    });
    let timestamps = gpu.device.features().contains(
        wgpu::Features::TIMESTAMP_QUERY | wgpu::Features::TIMESTAMP_QUERY_INSIDE_ENCODERS,
    );
    let query = timestamps.then(|| {
        gpu.device.create_query_set(&wgpu::QuerySetDescriptor {
            label: Some("rt spike"),
            ty: wgpu::QueryType::Timestamp,
            count: 2,
        })
    });
    let resolve = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike resolve"),
        size: 16,
        usage: wgpu::BufferUsages::QUERY_RESOLVE | wgpu::BufferUsages::COPY_SRC,
        mapped_at_creation: false,
    });
    let readback = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("rt spike readback"),
        size: 16,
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
    let dispatch = |count_rays: u32| -> anyhow::Result<f64> {
        gpu.queue.write_buffer(&uniform, 0, &params(count_rays));
        gpu.queue.write_buffer(&counter, 0, &0u32.to_le_bytes());
        let mut encoder = gpu.device.create_command_encoder(&Default::default());
        if let Some(q) = &query {
            encoder.write_timestamp(q, 0);
        }
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(w.div_ceil(8), h.div_ceil(8), 1);
        }
        if let Some(q) = &query {
            encoder.write_timestamp(q, 1);
            encoder.resolve_query_set(q, 0..2, &resolve, 0);
            encoder.copy_buffer_to_buffer(&resolve, 0, &readback, 0, 16);
        }
        let start = now();
        gpu.queue.submit([encoder.finish()]);
        if query.is_some() {
            let data = read(&readback)?;
            let t0 = u64::from_le_bytes(data[0..8].try_into()?);
            let t1 = u64::from_le_bytes(data[8..16].try_into()?);
            let ns = t1.saturating_sub(t0) as f64 * f64::from(gpu.queue.get_timestamp_period());
            Ok(ns / 1e6)
        } else {
            wait(&gpu)?;
            Ok(ms(start.elapsed()))
        }
    };

    // One counted frame for the ray count, then timed frames without counting.
    dispatch(1)?;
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
    let mut times = Vec::new();
    for _ in 0..args.frames.max(1) {
        times.push(dispatch(0)?);
    }
    let trace = median(times);
    writeln!(
        report,
        "trace {w}x{h}, {} sun + {} AO rays: {rays} rays a frame ({:.1} a pixel); {trace:.3} ms ({} timer); {:.0} Mrays/s",
        args.sun_rays,
        args.ao_rays,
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
