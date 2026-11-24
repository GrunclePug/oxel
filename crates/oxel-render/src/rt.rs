//! The ray-traced tier's caster scene (docs/raytracing.md, step 2): a
//! bottom-level acceleration structure for every model level, built once from
//! the renderer's packed vertex and index buffers, and a top level of the
//! casters near the eye, rebuilt every frame in the same camera-relative
//! coordinates the world shaders shade in. `shaders/rt_world.wgsl` traces the
//! sun's disk against it.
//!
//! This first stage traces models; bodies, terrain, foliage proxies and the
//! far-caster filter join in the following stages, and until then the
//! traced term is kept no lighter than the cascades', which still carry them.

use oxel_core::glam::{DVec3, Mat4, Vec3};

use crate::RenderError;

/// The most casters the top level holds.
pub(crate) const CAPACITY: u32 = 16384;
/// Radius (m) within which land receivers take the traced sun term.
pub(crate) const RING: f32 = 60.0;
/// Width (m) of the band at the ring's edge where the traced term hands back
/// to the cascades.
pub(crate) const BAND: f32 = 10.0;
/// How far (m) a sun ray reaches, and how far beyond the ring casters are
/// gathered.
pub(crate) const REACH: f32 = 120.0;
/// Rays across the sun's disk per texel.
pub(crate) const SUN_RAYS: u32 = 8;

/// The ray-traced tier's shading parameters. Matches `RtParams` in
/// shaders/rt_world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
pub(crate) struct GpuRt {
    /// Ring radius, handoff band, ray reach (m), rays.
    ring: [f32; 4],
}

/// The world shaders' source for the `Rt` tier: the raster source with ray
/// queries enabled, the raster `sun_shadow` renamed `sun_shadow_raster`, the
/// world pass's land receivers routed through `sun_shadow_traced` (with
/// foliage cards kept on the cascades), and `rt_world.wgsl` appended.
///
/// # Errors
///
/// [`RenderError::Format`] when the raster source no longer has the lines
/// this rewrites.
pub(crate) fn world_source(raster: &str) -> Result<String, RenderError> {
    let replace = |s: &str, from: &str, to: &str| -> Result<String, RenderError> {
        if s.matches(from).count() != 1 {
            return Err(RenderError::Format(format!(
                "the ray-traced tier's world shader expects exactly one `{}`",
                from.trim()
            )));
        }
        Ok(s.replacen(from, to, 1))
    };
    let s = replace(
        raster,
        "fn sun_shadow(p: vec3<f32>, n: vec3<f32>) -> f32 {",
        "fn sun_shadow_raster(p: vec3<f32>, n: vec3<f32>) -> f32 {",
    )?;
    let s = replace(
        &s,
        "vis = sun_shadow(p, geo_n);",
        "vis = sun_shadow_traced(p, geo_n, foliage);",
    )?;
    Ok([
        "enable wgpu_ray_query;\n",
        &s,
        include_str!("shaders/rt_world.wgsl"),
    ]
    .concat())
}

/// One model level's geometry in the renderer's packed buffers.
pub(crate) struct LevelGeometry {
    pub(crate) first_index: u32,
    pub(crate) index_count: u32,
    pub(crate) base_vertex: i32,
}

/// The ray-traced tier's caster scene.
pub(crate) struct RtScene {
    /// Per model, per level, its bottom level (none for a level without
    /// triangles).
    models: Vec<Vec<Option<wgpu::Blas>>>,
    tlas: wgpu::Tlas,
    params: wgpu::Buffer,
    /// Casters in the top level this frame.
    count: usize,
}

impl RtScene {
    /// The top level and shading parameters; models join with
    /// [`RtScene::add_models`].
    pub(crate) fn new(device: &wgpu::Device) -> Self {
        let tlas = device.create_tlas(&wgpu::CreateTlasDescriptor {
            label: Some("rt casters"),
            max_instances: CAPACITY,
            flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
            update_mode: wgpu::AccelerationStructureUpdateMode::Build,
        });
        let params = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("rt params"),
            size: size_of::<GpuRt>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        Self {
            models: Vec::new(),
            tlas,
            params,
            count: 0,
        }
    }

    /// Builds a bottom level for every model level (`levels`, per model),
    /// whose triangles are in `vertex_buf` (`stride` bytes a vertex, position
    /// first) and `index_buf` (`indices` on the CPU).
    ///
    /// # Errors
    ///
    /// [`RenderError::Format`] for geometry beyond 32-bit counts.
    pub(crate) fn add_models(
        &mut self,
        gpu: &crate::Gpu,
        levels: &[Vec<Option<LevelGeometry>>],
        indices: &[u32],
        vertex_buf: &wgpu::Buffer,
        index_buf: &wgpu::Buffer,
        stride: u64,
    ) -> Result<(), RenderError> {
        let device = &gpu.device;
        let too_big = || RenderError::Format("ray-traced geometry exceeds 32-bit counts".into());
        let mut sizes: Vec<Vec<Option<wgpu::BlasTriangleGeometrySizeDescriptor>>> = Vec::new();
        for model in levels {
            let mut row = Vec::new();
            for level in model {
                let size = match level {
                    Some(l) if l.index_count > 0 => {
                        let first = usize::try_from(l.first_index).map_err(|_| too_big())?;
                        let count = usize::try_from(l.index_count).map_err(|_| too_big())?;
                        let vertices = indices[first..first + count]
                            .iter()
                            .max()
                            .map_or(0, |m| m + 1);
                        Some(wgpu::BlasTriangleGeometrySizeDescriptor {
                            vertex_format: wgpu::VertexFormat::Float32x3,
                            vertex_count: vertices,
                            index_format: Some(wgpu::IndexFormat::Uint32),
                            index_count: Some(l.index_count),
                            flags: wgpu::AccelerationStructureGeometryFlags::OPAQUE,
                        })
                    }
                    _ => None,
                };
                row.push(size);
            }
            sizes.push(row);
        }
        let models: Vec<Vec<Option<wgpu::Blas>>> = sizes
            .iter()
            .map(|row| {
                row.iter()
                    .map(|size| {
                        size.as_ref().map(|s| {
                            device.create_blas(
                                &wgpu::CreateBlasDescriptor {
                                    label: Some("rt model"),
                                    flags: wgpu::AccelerationStructureFlags::PREFER_FAST_TRACE,
                                    update_mode: wgpu::AccelerationStructureUpdateMode::Build,
                                },
                                wgpu::BlasGeometrySizeDescriptors::Triangles {
                                    descriptors: vec![s.clone()],
                                },
                            )
                        })
                    })
                    .collect()
            })
            .collect();
        {
            let mut entries = Vec::new();
            for ((row, sizes), geometry) in models.iter().zip(&sizes).zip(levels) {
                for ((blas, size), level) in row.iter().zip(sizes).zip(geometry) {
                    if let (Some(blas), Some(size), Some(level)) = (blas, size, level) {
                        entries.push(wgpu::BlasBuildEntry {
                            blas,
                            geometry: wgpu::BlasGeometries::TriangleGeometries(vec![
                                wgpu::BlasTriangleGeometry {
                                    size,
                                    vertex_buffer: vertex_buf,
                                    first_vertex: u32::try_from(level.base_vertex)
                                        .map_err(|_| too_big())?,
                                    vertex_stride: stride,
                                    index_buffer: Some(index_buf),
                                    first_index: Some(level.first_index),
                                    transform_buffer: None,
                                    transform_buffer_offset: None,
                                },
                            ]),
                        });
                    }
                }
            }
            let mut encoder = device.create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("rt models"),
            });
            encoder
                .build_acceleration_structures(entries.iter(), std::iter::empty::<&wgpu::Tlas>());
            gpu.queue.submit([encoder.finish()]);
        }
        self.models = models;
        Ok(())
    }

    /// The top level, for the world bind group.
    pub(crate) fn tlas(&self) -> &wgpu::Tlas {
        &self.tlas
    }

    /// The shading parameters, for the world bind group.
    pub(crate) fn params(&self) -> &wgpu::Buffer {
        &self.params
    }

    /// Fills the top level with the casters near `eye`: each of `instances`
    /// (model index, position, rotation, scale) that casts shadows and stands
    /// within the ring plus the reach, at its finest level, placed relative
    /// to `eye`; and writes the shading parameters.
    pub(crate) fn prepare<'a>(
        &mut self,
        queue: &wgpu::Queue,
        eye: DVec3,
        instances: impl Iterator<Item = &'a oxel_core::Instance>,
    ) {
        let reach = f64::from(RING + REACH);
        let mut n = 0usize;
        let capacity = usize::try_from(CAPACITY).unwrap_or(usize::MAX);
        for inst in instances {
            if n >= capacity {
                log::warn!(
                    "the ray-traced tier holds {CAPACITY} casters; the rest use the cascades"
                );
                break;
            }
            if inst.skinned.is_some()
                || !inst.flags.contains(oxel_core::InstanceFlags::CASTS_SHADOW)
            {
                continue;
            }
            let offset = inst.pos - eye;
            if offset.x * offset.x + offset.z * offset.z > reach * reach {
                continue;
            }
            let Some(blas) = usize::try_from(inst.model.0)
                .ok()
                .and_then(|m| self.models.get(m))
                .and_then(|levels| levels.first())
                .and_then(Option::as_ref)
            else {
                continue;
            };
            let (offset, rot) = crate::frame::relative(inst, eye);
            let m = Mat4::from_scale_rotation_translation(Vec3::splat(inst.scale), rot, offset);
            let r = [m.row(0), m.row(1), m.row(2)];
            let transform = [
                r[0].x, r[0].y, r[0].z, r[0].w, r[1].x, r[1].y, r[1].z, r[1].w, r[2].x, r[2].y,
                r[2].z, r[2].w,
            ];
            if let Some(slot) = self.tlas.get_mut_single(n) {
                *slot = Some(wgpu::TlasInstance::new(blas, transform, 0, 0xff));
                n += 1;
            }
        }
        // Clear what last frame held beyond this frame's casters.
        for i in n..self.count {
            if let Some(slot) = self.tlas.get_mut_single(i) {
                *slot = None;
            }
        }
        self.count = n;
        let params = GpuRt {
            ring: [RING, BAND, REACH, SUN_RAYS as f32],
        };
        queue.write_buffer(&self.params, 0, bytemuck::bytes_of(&params));
    }

    /// Records the top level's build; call before the world pass.
    pub(crate) fn build(&self, encoder: &mut wgpu::CommandEncoder) {
        encoder.build_acceleration_structures(
            std::iter::empty::<&wgpu::BlasBuildEntry<'_>>(),
            std::iter::once(&self.tlas),
        );
    }
}
