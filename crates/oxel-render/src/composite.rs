//! Stage 7: the palette and fog pass (SPEC 7.8).

use bytemuck::{Pod, Zeroable};
use oxel_asset::{AssetSet, LUT_SIZE, palette_lut};
use oxel_core::Environment;

use crate::gpu::Gpu;
use crate::renderer::CANVAS_FORMAT;

// Matches `Composite` in shaders/composite.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuComposite {
    fog_color: [f32; 4],
    lut: [u32; 4],
}

/// The palette LUTs (one 32-deep slice per palette) and the pass that applies them.
pub struct Composite {
    palettes: u32,
    uniform: wgpu::Buffer,
    group: wgpu::BindGroup,
    pipeline: wgpu::RenderPipeline,
    warned: std::cell::Cell<bool>,
}

impl Composite {
    /// Builds a LUT per palette in `assets` and the pipeline, reading the lit canvas `lit`.
    pub fn new(
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        assets: &AssetSet,
        lit: &wgpu::TextureView,
    ) -> Self {
        let palettes = u32::try_from(assets.palettes.len()).expect("few palettes");
        let depth = LUT_SIZE * palettes.max(1);
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("palette luts"),
            size: wgpu::Extent3d {
                width: LUT_SIZE,
                height: LUT_SIZE,
                depth_or_array_layers: depth,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D3,
            format: CANVAS_FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        for (i, palette) in (0..palettes).zip(&assets.palettes) {
            queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: 0,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: i * LUT_SIZE,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                &palette_lut(&palette.colors),
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(LUT_SIZE * 4),
                    rows_per_image: Some(LUT_SIZE),
                },
                wgpu::Extent3d {
                    width: LUT_SIZE,
                    height: LUT_SIZE,
                    depth_or_array_layers: LUT_SIZE,
                },
            );
        }
        let lut = texture.create_view(&Default::default());
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("composite"),
            size: size_of::<GpuComposite>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture_entry = |binding, dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension: dimension,
                multisampled: false,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("composite"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                texture_entry(1, wgpu::TextureViewDimension::D2),
                texture_entry(2, wgpu::TextureViewDimension::D3),
            ],
        });
        let pipeline = pipeline(device, &layout);
        let group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("composite"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(lit),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(&lut),
                },
            ],
        });
        Self {
            palettes,
            uniform,
            group,
            pipeline,
            warned: std::cell::Cell::new(false),
        }
    }

    /// Maps `lit` through the environment's palette into `color` (with fog) and `prefog`.
    pub fn encode(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        env: &Environment,
        color: &wgpu::TextureView,
        prefog: &wgpu::TextureView,
    ) {
        let palette = env.palette.map(|p| p.0).filter(|&p| p < self.palettes);
        if env.palette.is_some() && palette.is_none() && !self.warned.replace(true) {
            log::warn!(
                "environment names palette {:?}, which doesn't exist",
                env.palette
            );
        }
        let fog = env.fog.map_or([0.0; 3], |f| f.color);
        let uniform = GpuComposite {
            // w: 1 when there's fog, so the background (cleared to full fog) takes its colour.
            fog_color: [
                fog[0],
                fog[1],
                fog[2],
                if env.fog.is_some() { 1.0 } else { 0.0 },
            ],
            lut: [u32::from(palette.is_some()), palette.unwrap_or(0), 0, 0],
        };
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let target = |view| {
            Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                    store: wgpu::StoreOp::Store,
                },
            })
        };
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("composite"),
            color_attachments: &[target(color), target(prefog)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &self.group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn pipeline(device: &wgpu::Device, layout: &wgpu::BindGroupLayout) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("composite"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/composite.wgsl").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("composite"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let target = Some(wgpu::ColorTargetState {
        format: CANVAS_FORMAT,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("composite"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[],
        },
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some("fs_main"),
            compilation_options: Default::default(),
            targets: &[target.clone(), target],
        }),
        multiview_mask: None,
        cache: None,
    })
}
