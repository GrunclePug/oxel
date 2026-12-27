//! Opaque-scene copies and exact simulation-water ribbons for the water pass.

use bytemuck::{Pod, Zeroable};
use oxel_core::glam::{DVec2, DVec3};
use oxel_water::{Area, Water, WaterBody, WaterLook, WaterWaves};

use crate::{
    Gpu,
    terrain::{TERRAIN_ATTRIBUTES, TerrainVertex, WaterVertex},
};

const NEAR_RADIUS: f64 = 0.25;

/// Selects one water-rendering diagnostic. The default is ordinary shading.
#[repr(u32)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum WaterDebug {
    /// Ordinary water shading.
    #[default]
    Off,
    /// Replace transmitted bed colour with neutral radiance.
    NoBedColour,
    /// Omit the transmitted scene and its caustics.
    NoTransmission,
    /// Bypass optical depth and absorption.
    NoDepthAbsorption,
    /// Omit the reflected sky lobe.
    NoReflectedSky,
    /// Omit contact foam.
    NoFoam,
    /// Use continuous coordinates in the surface shader.
    NoLatticeSnap,
    /// Use world axes for river surface shading.
    NoCourseFrame,
    /// Sample the bed at the unshifted pixel.
    NoRefractionOffset,
    /// Bypass sun and point shadows in water shading and its scene samples.
    NoShadows,
    /// Omit caustics.
    NoCaustics,
    /// Bypass the terrain height test for crests and near-plane coverage.
    NoShoreHeight,
    /// Use in-water scattering in place of the underwater reflection trace.
    NoReflectionTrace,
    /// Colour visible water by its mesh source, body and world cells.
    Domain,
    /// Tint the refracted bed by sun cascade and mark shadow texel boundaries.
    ShadowCascades,
    /// Tint the blocking sun-shadow filter taps by the caster that wrote them.
    SunCasters,
    /// Show the fine sun map's lateral coverage and the fallback cascade.
    SunCoverage,
    /// Omit terrain, including its skirts, from the sun maps.
    NoSunCastersTerrain,
    /// Omit water from the sun maps. Water bodies already cast no opaque shadows.
    NoSunCastersWater,
    /// Omit static and skinned models from the sun maps.
    NoSunCastersModels,
    /// Omit foliage proxies from the sun maps.
    NoSunCastersFoliage,
    /// Show foliage residency by column and foliage blockers on receivers.
    FoliageColumns,
}

impl WaterDebug {
    /// All modes and their shared runner argument spellings.
    pub const MODES: [(&str, Self); 22] = [
        ("off", Self::Off),
        ("no-bed-colour", Self::NoBedColour),
        ("no-transmission", Self::NoTransmission),
        ("no-depth-absorption", Self::NoDepthAbsorption),
        ("no-reflected-sky", Self::NoReflectedSky),
        ("no-foam", Self::NoFoam),
        ("no-lattice-snap", Self::NoLatticeSnap),
        ("no-course-frame", Self::NoCourseFrame),
        ("no-refraction-offset", Self::NoRefractionOffset),
        ("no-shadows", Self::NoShadows),
        ("no-caustics", Self::NoCaustics),
        ("no-shore-height", Self::NoShoreHeight),
        ("no-reflection-trace", Self::NoReflectionTrace),
        ("domain", Self::Domain),
        ("shadow-cascades", Self::ShadowCascades),
        ("sun-casters", Self::SunCasters),
        ("sun-coverage", Self::SunCoverage),
        ("no-sun-casters-terrain", Self::NoSunCastersTerrain),
        ("no-sun-casters-water", Self::NoSunCastersWater),
        ("no-sun-casters-models", Self::NoSunCastersModels),
        ("no-sun-casters-foliage", Self::NoSunCastersFoliage),
        ("foliage-columns", Self::FoliageColumns),
    ];
}

impl std::str::FromStr for WaterDebug {
    type Err = String;

    fn from_str(value: &str) -> Result<Self, Self::Err> {
        Self::MODES
            .into_iter()
            .find_map(|(name, mode)| (value == name).then_some(mode))
            .ok_or_else(|| {
                let names = Self::MODES.map(|(name, _)| name).join(", ");
                format!("unknown water debug mode {value:?}; expected one of {names}")
            })
    }
}

pub(crate) fn near_water_band(look: WaterLook) -> f64 {
    0.26 + look
        .waves
        .map_or(0.0, |waves| 2.3 * f64::from(waves.amplitude))
}

mod mesh;
pub(crate) use mesh::{mesh_center, ocean_grid};

// Matches WaterFrame in terrain.wgsl and composite.wgsl. Positions are relative to the eye;
// the eye restores world-aligned wave coordinates, time is simulation time.
#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Pod, Zeroable)]
pub(crate) struct WaterFrame {
    eye_time: [f32; 4],
    depth_foam_origin: [f32; 4],
    absorption: [f32; 4],
    scatter: [f32; 4],
    wave_origin: [f32; 2],
    wave_tick: u32,
    wave_subtick: f32,
    // xz: fixed grid centre relative to the eye. y: terrain backdrop available.
    // w: shore heights available.
    ocean_offset: [f32; 4],
    // xyz: eye within a chunk. w: chunk size in metres.
    domain_eye: [f32; 4],
    // xyz: signed chunk origin cast to u32 for wrapping hashes. w: WaterDebug.
    domain_chunk_mode: [u32; 4],
    // xy: eye in ocean-mask cells, z: reciprocal cell width, w: cell offset.
    ocean_domain: [f32; 4],
}

// Byte layout of terrain.wgsl and composite.wgsl WaterFrame.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<WaterFrame>() == 144);
    assert!(offset_of!(WaterFrame, eye_time) == 0);
    assert!(offset_of!(WaterFrame, depth_foam_origin) == 16);
    assert!(offset_of!(WaterFrame, absorption) == 32);
    assert!(offset_of!(WaterFrame, scatter) == 48);
    assert!(offset_of!(WaterFrame, wave_origin) == 64);
    assert!(offset_of!(WaterFrame, wave_tick) == 72);
    assert!(offset_of!(WaterFrame, wave_subtick) == 76);
    assert!(offset_of!(WaterFrame, ocean_offset) == 80);
    assert!(offset_of!(WaterFrame, domain_eye) == 96);
    assert!(offset_of!(WaterFrame, domain_chunk_mode) == 112);
    assert!(offset_of!(WaterFrame, ocean_domain) == 128);
};

// Keep the signed depth for near-plane classification on either side.
pub(crate) fn eye_water(
    water: &Water,
    looks: &[oxel_water::WaterLook],
    eye: DVec3,
    terrain_water: Option<&Water>,
    tick: f64,
) -> (f64, oxel_water::WaterLook) {
    let mut depth = f64::NEG_INFINITY;
    let mut look = Default::default();
    let p = DVec2::new(eye.x, eye.z);
    for (i, body) in water.bodies.iter().enumerate() {
        if uses_terrain(body, terrain_water) {
            continue;
        }
        let optics = looks.get(i).copied().unwrap_or_default();
        let surface = if let Some(waves) = optics.waves {
            body.visual_height(p, p, tick, waves)
        } else {
            body.over(p).map(|(height, _)| height)
        };
        let Some(surface) = surface else {
            continue;
        };
        let d = surface - eye.y;
        if d > depth {
            depth = d;
            look = optics;
        }
    }
    (depth, look)
}

fn uses_terrain(body: &WaterBody, terrain: Option<&Water>) -> bool {
    let Some(terrain) = terrain else { return false };
    match body {
        WaterBody::Pool(p) => matches!(p.area, Area::TerrainRect { .. }),
        WaterBody::River(r) => terrain
            .bodies
            .iter()
            .any(|b| matches!(b, WaterBody::River(river) if r.shares_course(river) || r == river)),
    }
}

// The near plane can lie inside a drawn body even when the eye column
// misses it. Use conservative bounds here and let the raster map decide
// coverage. The returned look is for the closest candidate surface.
pub(crate) fn nearby_water(
    water: &Water,
    looks: &[WaterLook],
    eye: DVec3,
    terrain_water: Option<&Water>,
) -> Option<(f64, WaterLook)> {
    let lo = DVec2::new(eye.x, eye.z) - NEAR_RADIUS;
    let hi = DVec2::new(eye.x, eye.z) + NEAR_RADIUS;
    let mut best: Option<(f64, WaterLook)> = None;
    for (i, body) in water.bodies.iter().enumerate() {
        if uses_terrain(body, terrain_water) {
            continue;
        }
        let look = looks.get(i).copied().unwrap_or_default();
        let band = near_water_band(look);
        let depth = match body {
            WaterBody::Pool(pool) => {
                let depth = pool.surface - eye.y;
                if depth.abs() >= band {
                    continue;
                }
                let (min, max) = match &pool.area {
                    Area::Rect { min, max } | Area::TerrainRect { min, max } => (*min, *max),
                    Area::Polygon(corners) => corners.iter().fold(
                        (DVec2::splat(f64::INFINITY), DVec2::splat(f64::NEG_INFINITY)),
                        |(min, max), &p| (min.min(p), max.max(p)),
                    ),
                };
                if !min.cmple(hi).all() || !max.cmpge(lo).all() {
                    continue;
                }
                depth
            }
            WaterBody::River(river) => {
                if !river.touches(lo, hi) {
                    continue;
                }
                let Some(depth) = river
                    .triangles()
                    .filter_map(|triangle| {
                        let [a, b, c] = triangle.map(|v| v.position - eye);
                        let min = a.min(b).min(c);
                        let max = a.max(b).max(c);
                        if min.x > NEAR_RADIUS
                            || max.x < -NEAR_RADIUS
                            || min.z > NEAR_RADIUS
                            || max.z < -NEAR_RADIUS
                        {
                            return None;
                        }
                        let depth = 0.0_f64.clamp(min.y, max.y);
                        (depth.abs() < band).then_some(depth)
                    })
                    .min_by(|a, b| a.abs().total_cmp(&b.abs()))
                else {
                    continue;
                };
                depth
            }
        };
        if best.is_none_or(|(old, _)| depth.abs() < old.abs()) {
            best = Some((depth, look));
        }
    }
    best
}

pub(crate) struct WaterPass {
    pub layout: wgpu::BindGroupLayout,
    pub group: wgpu::BindGroup,
    pub near_group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    copies: [wgpu::Texture; 4],
    pub opaque_views: [wgpu::TextureView; 4],
    scene_views: [wgpu::TextureView; 4],
    shore: ShoreMap,
    pub near_height: wgpu::TextureView,
    near_depth: wgpu::TextureView,
    empty_ocean: wgpu::TextureView,
    pub ocean_domain: Option<crate::terrain::OceanDomain>,
}

fn ocean_texture(device: &wgpu::Device, width: u32, height: u32) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ocean coverage"),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::R8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn water_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    views: [&wgpu::TextureView; 7],
) -> wgpu::BindGroup {
    let mut entries = vec![wgpu::BindGroupEntry {
        binding: 0,
        resource: uniform.as_entire_binding(),
    }];
    for (binding, view) in (1..).zip(views) {
        entries.push(wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("water"),
        layout,
        entries: &entries,
    })
}

pub(crate) const NEAR_WATER_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba32Float;

/// Covers the longest wave fade (112 m), its mesh triangles and the eye's
/// offset from the ocean grid centre. Two texels per metre resolve both
/// halves of every terrain quad.
pub(crate) const SHORE_RADIUS: f64 = 128.0;
const SHORE_SIZE: u32 = 512;

struct ShoreMap {
    view: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    group: wgpu::BindGroup,
}

impl WaterPass {
    pub fn new(
        device: &wgpu::Device,
        size: (u32, u32),
        world_layout: &wgpu::BindGroupLayout,
        terrain_source: &str,
    ) -> Self {
        let copies = [
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::Rgba16Float,
            wgpu::TextureFormat::R32Float,
            wgpu::TextureFormat::Rgba16Float,
        ]
        .map(|format| {
            device.create_texture(&wgpu::TextureDescriptor {
                label: Some("opaque scene and terrain backdrop for water"),
                size: wgpu::Extent3d {
                    width: size.0,
                    height: size.1,
                    depth_or_array_layers: 2,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format,
                usage: wgpu::TextureUsages::COPY_DST | wgpu::TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("water frame"),
            size: size_of::<WaterFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let frame_entry = wgpu::BindGroupLayoutEntry {
            binding: 0,
            visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
            ty: wgpu::BindingType::Buffer {
                ty: wgpu::BufferBindingType::Uniform,
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let shore = ShoreMap::new(device, world_layout, terrain_source, &uniform, frame_entry);
        let near_target = |label, format, usage| {
            device
                .create_texture(&wgpu::TextureDescriptor {
                    label: Some(label),
                    size: wgpu::Extent3d {
                        width: 64,
                        height: 64,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: wgpu::TextureDimension::D2,
                    format,
                    usage: wgpu::TextureUsages::RENDER_ATTACHMENT | usage,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        let mut entries = vec![frame_entry];
        for binding in 1..=7 {
            entries.push(wgpu::BindGroupLayoutEntry {
                binding,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: if binding <= 4 {
                        wgpu::TextureViewDimension::D2Array
                    } else {
                        wgpu::TextureViewDimension::D2
                    },
                    multisampled: false,
                },
                count: None,
            });
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water"),
            entries: &entries,
        });
        let scene_views = copies
            .each_ref()
            .map(|t| t.create_view(&Default::default()));
        let opaque_views = copies.each_ref().map(|t| {
            t.create_view(&wgpu::TextureViewDescriptor {
                dimension: Some(wgpu::TextureViewDimension::D2),
                array_layer_count: Some(1),
                ..Default::default()
            })
        });
        let near_height = near_target(
            "displaced water around the eye",
            NEAR_WATER_FORMAT,
            wgpu::TextureUsages::TEXTURE_BINDING,
        );
        let empty_ocean = ocean_texture(device, 1, 1).create_view(&Default::default());
        let group = |near| {
            water_group(
                device,
                &layout,
                &uniform,
                [
                    &scene_views[0],
                    &scene_views[1],
                    &scene_views[2],
                    &scene_views[3],
                    &shore.view,
                    near,
                    &empty_ocean,
                ],
            )
        };
        Self {
            group: group(&near_height),
            // The map pass writes near_height and has no use for slot 6.
            near_group: group(&opaque_views[2]),
            layout,
            uniform,
            copies,
            opaque_views,
            scene_views,
            shore,
            near_height,
            empty_ocean,
            ocean_domain: None,
            near_depth: near_target(
                "local water depth",
                crate::renderer::DEPTH_FORMAT,
                wgpu::TextureUsages::empty(),
            ),
        }
    }

    pub fn set_ocean_domain(
        &mut self,
        gpu: &Gpu,
        domain: Option<crate::terrain::OceanDomain>,
    ) -> Result<(), crate::RenderError> {
        let view = if let Some(d) = &domain {
            let [width, height] = d.size;
            let limit = gpu.device.limits().max_texture_dimension_2d;
            let valid = width > 0
                && height > 0
                && width <= limit
                && height <= limit
                && d.cells.len() == width as usize * height as usize
                && d.origin.iter().all(|x| x.is_finite())
                && d.spacing.is_finite()
                && d.spacing > 0.0
                && (0.0..=1.0).contains(&d.offset);
            if !valid {
                return Err(crate::RenderError::Format(
                    "invalid ocean coverage grid".into(),
                ));
            }
            let texture = ocean_texture(&gpu.device, width, height);
            gpu.queue.write_texture(
                texture.as_image_copy(),
                &d.cells,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(width),
                    rows_per_image: Some(height),
                },
                texture.size(),
            );
            Some(texture.create_view(&Default::default()))
        } else {
            None
        };
        let [lit, ambient, distance, normal] = self.scene_views.each_ref();
        let group = |near| {
            water_group(
                &gpu.device,
                &self.layout,
                &self.uniform,
                [
                    lit,
                    ambient,
                    distance,
                    normal,
                    &self.shore.view,
                    near,
                    view.as_ref().unwrap_or(&self.empty_ocean),
                ],
            )
        };
        self.group = group(&self.near_height);
        self.near_group = group(&self.opaque_views[2]);
        self.ocean_domain = domain;
        Ok(())
    }

    pub fn near_pass<'a>(&self, encoder: &'a mut wgpu::CommandEncoder) -> wgpu::RenderPass<'a> {
        encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("displaced water around the eye"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.near_height,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.near_depth,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(0.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            ..Default::default()
        })
    }

    pub fn shore_pass<'a>(
        &self,
        encoder: &'a mut wgpu::CommandEncoder,
        world: &wgpu::BindGroup,
    ) -> wgpu::RenderPass<'a> {
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("water shore heights"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.shore.view,
                resolve_target: None,
                depth_slice: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color {
                        r: -1e20,
                        ..wgpu::Color::BLACK
                    }),
                    store: wgpu::StoreOp::Store,
                },
            })],
            ..Default::default()
        });
        pass.set_pipeline(&self.shore.pipeline);
        pass.set_bind_group(0, world, &[]);
        pass.set_bind_group(1, &self.shore.group, &[]);
        pass
    }

    pub fn copy(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        sources: [&wgpu::Texture; 4],
        terrain_only: bool,
    ) {
        for (src, dst) in sources.into_iter().zip(&self.copies) {
            let mut dest = dst.as_image_copy();
            dest.origin.z = u32::from(terrain_only);
            encoder.copy_texture_to_texture(src.as_image_copy(), dest, src.size());
        }
    }

    pub fn write(
        &self,
        gpu: &Gpu,
        mut data: WaterFrame,
        eye: DVec3,
        shore: bool,
        near: bool,
        backdrop: bool,
    ) -> WaterFrame {
        data.ocean_offset[1] = if backdrop { 1.0 } else { 0.0 };
        data.ocean_offset[3] = if shore { 1.0 } else { 0.0 };
        if let Some(domain) = &self.ocean_domain {
            let [x, z] = domain.coords([eye.x, eye.z]);
            data.ocean_domain = [
                x as f32,
                z as f32,
                domain.spacing.recip() as f32,
                domain.offset as f32,
            ];
        }
        if near {
            data.depth_foam_origin[3] = crate::renderer::NEAR as f32;
        }
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&data));
        data
    }
}

impl ShoreMap {
    fn new(
        device: &wgpu::Device,
        world_layout: &wgpu::BindGroupLayout,
        terrain_source: &str,
        uniform: &wgpu::Buffer,
        frame_entry: wgpu::BindGroupLayoutEntry,
    ) -> Self {
        let format = wgpu::TextureFormat::R32Float;
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("water shore heights"),
            size: wgpu::Extent3d {
                width: SHORE_SIZE,
                height: SHORE_SIZE,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("water shore heights"),
            entries: &[frame_entry],
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("water shore heights"),
            layout: &layout,
            entries: &[wgpu::BindGroupEntry {
                binding: 0,
                resource: uniform.as_entire_binding(),
            }],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("water shore heights"),
            bind_group_layouts: &[Some(world_layout), Some(&layout)],
            immediate_size: 0,
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("water shore heights"),
            source: wgpu::ShaderSource::Wgsl(
                terrain_source
                    .replace("@early_depth_test(force)", "")
                    .into(),
            ),
        });
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("water shore heights"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_shore"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<TerrainVertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &TERRAIN_ATTRIBUTES[..2],
                })],
            },
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_shore"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        Self {
            view: texture.create_view(&Default::default()),
            pipeline,
            group,
        }
    }
}

pub(crate) fn frame(
    eye: DVec3,
    tick: f64,
    depth: f32,
    look: oxel_water::WaterLook,
    debug: WaterDebug,
) -> WaterFrame {
    let (whole, subtick) = WaterWaves::clock(tick);
    let center = mesh_center(eye);
    let size = oxel_core::scene::EDGE;
    let chunk = if debug == WaterDebug::Domain {
        oxel_core::scene::containing(eye)
            .and_then(oxel_core::scene::indices)
            .unwrap_or_default()
    } else {
        [0; 3]
    };
    let local = if debug == WaterDebug::Domain {
        eye - DVec3::from_array(chunk.map(f64::from)) * size
    } else {
        DVec3::ZERO
    };
    WaterFrame {
        eye_time: [
            eye.x.rem_euclid(32.0) as f32,
            eye.y as f32,
            eye.z.rem_euclid(32.0) as f32,
            (tick / 60.0) as f32,
        ],
        // Whole half-metre cells omitted by the 32 m wave phase above.
        // Keep them separate from the fractional foam coordinates on the GPU.
        depth_foam_origin: [
            depth,
            ((eye.x.rem_euclid(32_768.0) - eye.x.rem_euclid(32.0)) * 2.0) as f32,
            ((eye.z.rem_euclid(32_768.0) - eye.z.rem_euclid(32.0)) * 2.0) as f32,
            0.0,
        ],
        absorption: [
            look.absorption[0],
            look.absorption[1],
            look.absorption[2],
            0.0,
        ],
        // The default look keeps the original underwater radiance exactly;
        // an authored scatter reaches the composite as written.
        scatter: if look.scatter == oxel_water::WaterLook::default().scatter {
            [0.004, 0.035, 0.055, 0.0]
        } else {
            [look.scatter[0], look.scatter[1], look.scatter[2], 0.0]
        },
        wave_origin: [
            eye.x.rem_euclid(128.0) as f32,
            eye.z.rem_euclid(128.0) as f32,
        ],
        wave_tick: whole,
        wave_subtick: subtick as f32,
        ocean_offset: [
            (center.x - eye.x) as f32,
            0.0,
            (center.y - eye.z) as f32,
            0.0,
        ],
        domain_eye: [local.x as f32, local.y as f32, local.z as f32, size as f32],
        domain_chunk_mode: [
            chunk[0].cast_unsigned(),
            chunk[1].cast_unsigned(),
            chunk[2].cast_unsigned(),
            debug as u32,
        ],
        ocean_domain: [0.0; 4],
    }
}

/// Camera-relative triangles. Negative depth marks exact body vertices in
/// vs_water; terrain vertices retain their local instance transform.
#[cfg(test)]
fn mesh(water: &Water, eye: DVec3) -> Vec<WaterVertex> {
    mesh_with_looks(water, &[], eye)
}

#[cfg(test)]
fn mesh_with_looks(water: &Water, looks: &[oxel_water::WaterLook], eye: DVec3) -> Vec<WaterVertex> {
    let mut out = Vec::new();
    append_mesh(&mut out, water, looks, eye, mesh_center(eye), None);
    out
}

pub(crate) fn append_mesh(
    out: &mut Vec<WaterVertex>,
    water: &Water,
    looks: &[oxel_water::WaterLook],
    eye: DVec3,
    center: DVec2,
    terrain_water: Option<&Water>,
) {
    let rect_edges = mesh::rect_edges(water, looks);
    for (index, body) in water.bodies.iter().enumerate() {
        if uses_terrain(body, terrain_water) {
            continue;
        }
        let look = looks.get(index).copied().unwrap_or_default();
        let first = out.len();
        let body_id = u32::try_from(index + 1).expect("water body index fits u32");
        let waves = look.waves.filter(|w| w.amplitude > 0.0);
        let corners = match body {
            WaterBody::Pool(p) => {
                if waves.is_some()
                    && let Area::Rect { min, max } | Area::TerrainRect { min, max } = p.area
                {
                    mesh::pool_grid(out, [min, max], p.surface, eye, center, look, &rect_edges);
                    for v in &mut out[first..] {
                        v.body_id = body_id;
                    }
                    continue;
                }
                let corners = match &p.area {
                    Area::Rect { min, max } | Area::TerrainRect { min, max } => vec![
                        *min,
                        DVec2::new(max.x, min.y),
                        *max,
                        DVec2::new(min.x, max.y),
                    ],
                    Area::Polygon(v) => v.clone(),
                };
                corners
                    .into_iter()
                    .map(|v| DVec3::new(v.x, p.surface, v.y))
                    .collect::<Vec<_>>()
            }
            WaterBody::River(r) => {
                for triangle in r.triangles() {
                    let vertices = triangle.map(|v| mesh::Vertex {
                        pos: v.position,
                        uv: v.uv,
                        normal: v.normal,
                        tangent: v.tangent,
                    });
                    mesh::triangle(vertices, center, waves, &mut |v| {
                        let mut v = vertex(v, eye, -2.0, look, r.speed);
                        v.body_id = body_id;
                        out.push(v);
                    });
                }
                continue;
            }
        };
        // Ear clipping handles concave simple pool polygons in either winding.
        let mut indices: Vec<usize> = (0..corners.len()).collect();
        let cross =
            |a: DVec3, b: DVec3, c: DVec3| (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x);
        let area: f64 = corners
            .iter()
            .zip(corners.iter().cycle().skip(1))
            .map(|(a, b)| a.x * b.z - b.x * a.z)
            .sum();
        if area < 0.0 {
            indices.reverse();
        }
        while indices.len() >= 3 {
            let ear = (0..indices.len()).find(|&i| {
                let a = indices[(i + indices.len() - 1) % indices.len()];
                let b = indices[i];
                let c = indices[(i + 1) % indices.len()];
                cross(corners[a], corners[b], corners[c]) > 0.0
                    && !indices.iter().any(|&j| {
                        j != a
                            && j != b
                            && j != c
                            && cross(corners[a], corners[b], corners[j]) >= 0.0
                            && cross(corners[b], corners[c], corners[j]) >= 0.0
                            && cross(corners[c], corners[a], corners[j]) >= 0.0
                    })
            });
            let Some(i) = ear else {
                break;
            };
            let triangle = [
                indices[(i + indices.len() - 1) % indices.len()],
                indices[(i + 1) % indices.len()],
                indices[i],
            ]
            .map(|j| mesh::Vertex::pool(corners[j]));
            mesh::triangle(triangle, center, waves, &mut |v| {
                let mut v = vertex(v, eye, -1.0, look, 0.0);
                v.body_id = body_id;
                out.push(v);
            });
            indices.remove(i);
        }
    }
}

fn vertex(v: mesh::Vertex, eye: DVec3, depth: f32, look: WaterLook, speed: f64) -> WaterVertex {
    let waves = look.waves.filter(|w| w.amplitude > 0.0);
    WaterVertex {
        pos: (v.pos - eye).as_vec3().to_array(),
        depth,
        course_flow: [v.tangent.x as f32, v.tangent.y as f32, speed as f32],
        course_uv: v.uv.as_vec2().to_array(),
        course_normal: v.normal.as_vec3().to_array(),
        scatter: look.scatter,
        absorption: look.absorption,
        foam: [look.foam_depth, look.foam_strength],
        wave_kind_flow: [
            waves.map_or(0, |w| w.kind as u32),
            WaterWaves::flow_step(speed),
        ],
        wave_amplitude: waves.map_or(0.0, |w| w.amplitude),
        body_id: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_water::{Pool, River};

    #[test]
    fn shader_wave_heights_match_core() {
        let gpu = Gpu::new(&crate::AdapterChoice::Software).expect("lavapipe");
        // xz for the wave plane, integer clock bits, fractional tick, distance,
        // profile bits, amplitude, and per-tick travel bits.
        let mut cases = Vec::new();
        let mut expected = Vec::new();
        for waves in [WaterWaves::OCEAN, WaterWaves::LAKE, WaterWaves::RIVER] {
            for tick in [0.0, 8.75, 56_800.625, 4_294_967_295.5, 4_294_967_296.125] {
                for i in -32i32..32 {
                    let uv = DVec2::new(f64::from(i) * 7.271, f64::from(i) * -11.984);
                    let distance = f64::from(i.abs()) * 3.71;
                    let speed = 2.5 + f64::from(i) * 0.17;
                    let (whole, subtick) = WaterWaves::clock(tick);
                    cases.push([
                        uv.x as f32,
                        uv.y as f32,
                        f32::from_bits(whole),
                        subtick as f32,
                        distance as f32,
                        f32::from_bits(waves.kind as u32),
                        waves.amplitude,
                        f32::from_bits(WaterWaves::flow_step(speed)),
                    ]);
                    expected.push(waves.displacement(uv, tick, distance, speed));
                }
            }
        }
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("wave height parity"),
            source: wgpu::ShaderSource::Wgsl(concat!(include_str!("shaders/waves.wgsl"), r#"
                struct Case { a: vec4<f32>, b: vec4<f32> }
                @group(0) @binding(0) var<storage, read> cases: array<Case>;
                @group(0) @binding(1) var<storage, read_write> result: array<vec4<f32>>;
                fn snapped(level: f32, uv: vec2<f32>) -> vec2<f32> {
                    let mip = water_mip(level, false);
                    return water_texel(uv, mip.x, mip.y);
                }
                @compute @workgroup_size(64)
                fn main(@builtin(global_invocation_id) id: vec3<u32>) {
                    let c = cases[id.x];
                    let unfiltered = water_wave(bitcast<u32>(c.b.y), c.b.z, c.a.xy,
                        vec2<f32>(c.b.x, 0.0), bitcast<u32>(c.a.z), c.a.w, bitcast<u32>(c.b.w), 0.0).shape.x;
                    let x = f32(id.x % 64u) * 2.0;
                    let coarse_ocean = water_wave(1u, 1.0, vec2<f32>(x, 0.0),
                        vec2<f32>(0.0), 0u, 0.0, 0u, 4.0).shape.x;
                    // Exercise both the former hard switch and the boundary
                    // where the coarse lattice becomes the fine lattice.
                    let boundary = f32(id.x % 18u + 1u) * 0.5;
                    let a = snapped(boundary - 0.00001, c.a.xy);
                    let b = snapped(boundary + 0.00001, c.a.xy);
                    let slope_a = water_wave(3u, 0.085, a, vec2<f32>(20.0, 0.0), 37u, 0.0, 0u, 0.16).shape.yz;
                    let slope_b = water_wave(3u, 0.085, b, vec2<f32>(20.0, 0.0), 37u, 0.0, 0u, 0.16).shape.yz;
                    result[id.x] = vec4<f32>(unfiltered, coarse_ocean, distance(a, b), distance(slope_a, slope_b));
                }
            "#).into()),
        });
        let pipeline = device.create_compute_pipeline(&wgpu::ComputePipelineDescriptor {
            label: Some("wave height parity"),
            layout: None,
            module: &shader,
            entry_point: Some("main"),
            compilation_options: Default::default(),
            cache: None,
        });
        let input = crate::renderer::buffer_init(
            device,
            "wave inputs",
            bytemuck::cast_slice(&cases),
            wgpu::BufferUsages::STORAGE,
        );
        let size = (cases.len() * size_of::<[f32; 4]>()) as u64;
        let output = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wave results"),
            size,
            usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_SRC,
            mapped_at_creation: false,
        });
        let readback = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("wave readback"),
            size,
            usage: wgpu::BufferUsages::MAP_READ | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("wave height parity"),
            layout: &pipeline.get_bind_group_layout(0),
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: input.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: output.as_entire_binding(),
                },
            ],
        });
        let mut encoder = device.create_command_encoder(&Default::default());
        {
            let mut pass = encoder.begin_compute_pass(&Default::default());
            pass.set_pipeline(&pipeline);
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups((cases.len() / 64) as u32, 1, 1);
        }
        encoder.copy_buffer_to_buffer(&output, 0, &readback, 0, size);
        gpu.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::channel();
        readback
            .slice(..)
            .map_async(wgpu::MapMode::Read, move |result| tx.send(result).unwrap());
        device.poll(wgpu::PollType::wait_indefinitely()).unwrap();
        rx.recv().unwrap().unwrap();
        let mapped = readback.slice(..).get_mapped_range().unwrap();
        let mut worst = 0.0f64;
        let results = bytemuck::cast_slice::<u8, [f32; 4]>(&mapped);
        for (&[actual, _, texel_jump, slope_jump], expected) in results.iter().zip(expected) {
            assert!(actual.is_finite());
            worst = worst.max((f64::from(actual) - expected).abs());
            assert!(
                texel_jump < 0.004 && slope_jump < 0.001,
                "{texel_jump} m, {slope_jump} slope"
            );
        }
        println!("wave height shader/core max difference {worst:.9} m");
        assert!(worst <= 0.000020, "{worst} m");
        // Isolate harmonics over the 128 m period before sampling the 4 m
        // grid. Its Nyquist limit is 16 cycles per period.
        let harmonic = |cycles: f64| {
            let (sin, cos) = results[..64].iter().enumerate().fold(
                (0.0, 0.0),
                |(sin, cos), (i, &[_, height, _, _])| {
                    let phase = std::f64::consts::TAU * cycles * i as f64 / 64.0;
                    let direction = DVec2::from_angle(phase);
                    (
                        sin + f64::from(height) * direction.y,
                        cos + f64::from(height) * direction.x,
                    )
                },
            );
            DVec2::new(sin, cos).length() / 32.0
        };
        assert!(harmonic(5.0) > 0.6, "the longest swell must survive");
        assert!(harmonic(22.0) < 0.00001, "above-Nyquist crest survived");
    }

    fn eye_look(
        water: &Water,
        looks: &[oxel_water::WaterLook],
        eye: DVec3,
    ) -> oxel_water::WaterLook {
        eye_water(water, looks, eye, None, 0.0).1
    }

    #[test]
    fn containing_look_matches_highest_surface_and_first_tie() {
        use oxel_water::WaterLook;
        let body = |surface| {
            WaterBody::Pool(Pool {
                surface,
                area: Area::Rect {
                    min: DVec2::splat(-10.0),
                    max: DVec2::splat(10.0),
                },
            })
        };
        let a = WaterLook {
            absorption: [0.1, 0.2, 0.3],
            ..Default::default()
        };
        let b = WaterLook {
            scatter: [0.3, 0.2, 0.1],
            ..Default::default()
        };
        let mut water = Water {
            bodies: vec![body(1.0), body(2.0)],
        };
        assert_eq!(eye_look(&water, &[a, b], DVec3::ZERO), b);
        assert_eq!(eye_look(&water, &[a], DVec3::ZERO), WaterLook::default());
        water.bodies[1] = body(1.0);
        assert_eq!(eye_look(&water, &[a, b], DVec3::ZERO), a);
        assert_eq!(
            eye_look(&water, &[a, b], DVec3::splat(20.0)),
            WaterLook::default()
        );
        water.bodies = vec![WaterBody::River(River::straight(
            DVec3::new(0.0, 3.0, 0.0),
            DVec3::new(0.0, 1.0, 10.0),
            1.0,
            1.0,
        ))];
        assert_eq!(eye_look(&water, &[b], DVec3::new(0.0, 1.0, 5.0)), b);
        assert_eq!(eye_look(&water, &[b], DVec3::new(0.0, 2.5, 5.0)), b);
    }

    #[test]
    fn underwater_scatter_reaches_composite_as_authored() {
        use oxel_water::WaterLook;
        let brown = WaterLook {
            absorption: [0.12, 0.3, 0.6],
            scatter: [0.06, 0.025, 0.008],
            ..Default::default()
        };
        let f = frame(DVec3::ZERO, 0.0, 1.0, brown, WaterDebug::Off);
        assert_eq!(f.scatter, [0.06, 0.025, 0.008, 0.0]);
        assert_eq!(f.absorption, [0.12, 0.3, 0.6, 0.0]);
        // Pinned from before this change: the default look keeps its radiance.
        let f = frame(DVec3::ZERO, 0.0, 1.0, WaterLook::default(), WaterDebug::Off);
        assert_eq!(f.scatter, [0.004, 0.035, 0.055, 0.0]);
    }

    #[test]
    fn river_vertices_follow_slope_and_speed() {
        let water = Water {
            bodies: vec![WaterBody::River(River::straight(
                DVec3::new(0.0, 3.0, 0.0),
                DVec3::new(6.0, 1.0, 0.0),
                2.0,
                1.5,
            ))],
        };
        let vertices = mesh(&water, DVec3::new(1.0, 1.0, 0.0));
        assert_eq!(vertices.len(), 6);
        for v in &vertices {
            assert_eq!(v.course_flow, [1.0, 0.0, 1.5]);
            assert_eq!(v.pos[2].abs(), 2.0);
            assert_eq!(v.pos[1], if v.pos[0] == -1.0 { 2.0 } else { 0.0 });
        }
        for t in vertices.as_chunks::<3>().0 {
            let [a, b, c] = [t[0].pos, t[1].pos, t[2].pos].map(oxel_core::glam::Vec3::from_array);
            assert!((b - a).cross(c - a).y > 0.0);
        }
    }

    #[test]
    fn mesh_covers_the_shared_bend_at_the_same_height() {
        use oxel_water::RiverPoint;
        let base = DVec3::new(1_000_000.0, 1_000.0, -2_000_000.0);
        let river = River::new(
            [
                ([-48.0, 3.0, 0.0], 7.5),
                ([0.0, 2.0, 0.0], 8.0),
                ([16.0, 1.0, 60.0], 10.0),
            ]
            .map(|(p, half_width)| RiverPoint {
                position: base + DVec3::from_array(p),
                half_width,
            })
            .into(),
            1.25,
        );
        let water = Water {
            bodies: vec![WaterBody::River(river.clone())],
        };
        let vertices = mesh(&water, base);
        let triangles = vertices.as_chunks::<3>().0;
        let xz = |v: DVec3| DVec2::new(v.x, v.z);
        // Test beyond the camera-relative rounding at either bank, and
        // at fractional points on each cross section, including the bend.
        for section in river.sections() {
            for across in [-1.0001, -0.9999, -0.6, 0.0, 0.6, 0.9999, 1.0001] {
                // A point exactly on the end cap is only defined to within
                // the precision of the camera-relative vertex positions.
                if section.distance <= 0.0
                    || section.distance >= river.sections().last().unwrap().distance
                {
                    continue;
                }
                let p = xz(section.center - base)
                    + section.tangent.perp() * (section.half_width * across);
                let mesh_height = triangles
                    .iter()
                    .filter_map(|tri| {
                        let [a, b, c] = tri.map(|v| DVec3::from_array(v.pos.map(f64::from)));
                        let a0 = xz(a) - p;
                        let b0 = xz(b) - p;
                        let c0 = xz(c) - p;
                        let weights = DVec3::new(b0.perp_dot(c0), c0.perp_dot(a0), a0.perp_dot(b0));
                        let sum = weights.element_sum();
                        let w = weights / sum;
                        (sum != 0.0 && w.min_element() >= 0.0)
                            .then_some(w.dot(DVec3::new(a.y, b.y, c.y)))
                    })
                    .max_by(f64::total_cmp);
                let at = water.at(base + DVec3::new(p.x, -1.0, p.y));
                assert_eq!(mesh_height.is_some(), at.is_some(), "at {p}");
                if let (Some(h), Some(at)) = (mesh_height, at) {
                    assert!((h + base.y - at.surface).abs() < 1e-4, "height at {p}");
                }
            }
        }
    }

    #[test]
    fn concave_pools_triangulate_in_either_winding() {
        let polygon = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(3.0, 0.0),
            DVec2::new(3.0, 1.0),
            DVec2::new(1.0, 1.0),
            DVec2::new(1.0, 3.0),
            DVec2::new(0.0, 3.0),
        ];
        let mut reversed = polygon.clone();
        reversed.reverse();
        for corners in [polygon, reversed] {
            let water = Water {
                bodies: vec![WaterBody::Pool(Pool {
                    surface: 2.0,
                    area: Area::Polygon(corners),
                })],
            };
            let triangles = mesh(&water, DVec3::ZERO);
            assert_eq!(triangles.len(), 12);
            let mut area = 0.0;
            for t in triangles.as_chunks::<3>().0 {
                let [a, b, c] =
                    [t[0].pos, t[1].pos, t[2].pos].map(oxel_core::glam::Vec3::from_array);
                area += (b - a).cross(c - a).y / 2.0;
                assert_eq!(a.y, 2.0);
            }
            assert_eq!(area, 5.0);
        }
    }
}
