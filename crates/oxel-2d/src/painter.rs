//! Puts a [`Frame`] and its interface on a texture.

use bytemuck::{Pod, Zeroable};
use oxel_asset::FontData;
use oxel_render::Gpu;
use oxel_render::ui::GpuUi;
use oxel_ui::UiDrawList;

use crate::art::Art;
use crate::frame::{Frame, Quad};

/// Matches `View` in `quad.wgsl`.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Uniform {
    size: [f32; 2],
    light_from: [f32; 2],
    light_size: [f32; 2],
    ambient: f32,
    pad: f32,
}

const _: () = assert!(size_of::<Uniform>() == 32);

/// The GPU side of a 2D game: one pipeline, the packed art and the light map.
pub struct Painter {
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    group: wgpu::BindGroup,
    uniform: wgpu::Buffer,
    atlas: wgpu::TextureView,
    atlas_sampler: wgpu::Sampler,
    light: wgpu::Texture,
    light_sampler: wgpu::Sampler,
    quads: wgpu::Buffer,
    texels: Vec<[u8; 4]>,
    format: wgpu::TextureFormat,
    ui: GpuUi,
}

impl Painter {
    /// Uploads `art` and `font` for drawing into targets of `format`.
    pub fn new(gpu: &Gpu, art: &Art, font: &FontData, format: wgpu::TextureFormat) -> Self {
        let device = &gpu.device;
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("2d quads"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/quad.wgsl").into()),
        });
        let entry = |binding, visibility, ty| wgpu::BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let texture = wgpu::BindingType::Texture {
            sample_type: wgpu::TextureSampleType::Float { filterable: true },
            view_dimension: wgpu::TextureViewDimension::D2,
            multisampled: false,
        };
        let sampler = wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering);
        let fragment = wgpu::ShaderStages::FRAGMENT;
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("2d"),
            entries: &[
                entry(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                ),
                entry(1, fragment, texture),
                entry(2, fragment, sampler),
                entry(3, fragment, texture),
                entry(4, fragment, sampler),
            ],
        });
        let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("2d"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let attributes = wgpu::vertex_attr_array![
            0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4,
            4 => Float32x4, 5 => Float32x2, 6 => Float32,
        ];
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("2d quads"),
            layout: Some(&pipeline_layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: size_of::<Quad>() as u64,
                    step_mode: wgpu::VertexStepMode::Instance,
                    attributes: &attributes,
                })],
            },
            primitive: wgpu::PrimitiveState {
                topology: wgpu::PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format,
                    blend: Some(wgpu::BlendState::ALPHA_BLENDING),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            multiview_mask: None,
            cache: None,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("2d view"),
            size: size_of::<Uniform>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let packed = art.atlas();
        let texture = texture_of(
            gpu,
            "2d atlas",
            (packed.width, packed.height),
            wgpu::TextureFormat::Rgba8UnormSrgb,
        );
        upload(gpu, &texture, &packed.data);
        let atlas = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let sampler = |filter| {
            device.create_sampler(&wgpu::SamplerDescriptor {
                label: Some("2d"),
                mag_filter: filter,
                min_filter: filter,
                ..Default::default()
            })
        };
        let atlas_sampler = sampler(wgpu::FilterMode::Nearest);
        let light_sampler = sampler(wgpu::FilterMode::Linear);
        let light = texture_of(gpu, "2d light", (1, 1), wgpu::TextureFormat::Rgba8Unorm);
        let group = bind(
            gpu,
            &layout,
            &uniform,
            &atlas,
            &atlas_sampler,
            &light,
            &light_sampler,
        );
        Self {
            pipeline,
            layout,
            group,
            uniform,
            atlas,
            atlas_sampler,
            light,
            light_sampler,
            quads: quad_buffer(gpu, 4096),
            texels: Vec::new(),
            format,
            ui: GpuUi::with_icons(gpu, font, packed, format),
        }
    }

    /// Draws `frame` and then `ui` over all of `target`, which must have the
    /// size of the frame's view and the painter's format.
    pub fn paint(
        &mut self,
        gpu: &Gpu,
        target: &wgpu::TextureView,
        frame: &Frame<'_>,
        ui: &UiDrawList,
    ) {
        self.set_light(gpu, frame);
        let needed = (frame.quads.len() * size_of::<Quad>()) as u64;
        if needed > self.quads.size() {
            self.quads = quad_buffer(gpu, frame.quads.len().next_power_of_two());
        }
        gpu.queue
            .write_buffer(&self.quads, 0, bytemuck::cast_slice(&frame.quads));
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("2d") });
        {
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("2d quads"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: target,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.pipeline);
            pass.set_bind_group(0, &self.group, &[]);
            pass.set_vertex_buffer(0, self.quads.slice(..));
            let count = u32::try_from(frame.quads.len()).expect("a frame's quads fit in u32");
            pass.draw(0..4, 0..count);
        }
        self.ui
            .render(gpu, &mut encoder, target, self.format, frame.view.size, ui);
        gpu.queue.submit([encoder.finish()]);
    }

    /// Uploads the frame's light map and where it lies on the picture.
    fn set_light(&mut self, gpu: &Gpu, frame: &Frame<'_>) {
        let map = &frame.light;
        // A scene without light is drawn at full brightness.
        let dark = map.values.is_empty();
        let size = if dark {
            (1, 1)
        } else {
            // At most a few thousand tiles a side.
            (map.width as u32, map.height as u32)
        };
        if (self.light.width(), self.light.height()) != size {
            self.light = texture_of(gpu, "2d light", size, wgpu::TextureFormat::Rgba8Unorm);
            self.group = bind(
                gpu,
                &self.layout,
                &self.uniform,
                &self.atlas,
                &self.atlas_sampler,
                &self.light,
                &self.light_sampler,
            );
        }
        self.texels.clear();
        if dark {
            self.texels.push([255; 4]);
        }
        self.texels.extend(map.values.iter().map(|light| {
            let [r, g, b] = light.map(|c| (c.clamp(0.0, 1.0).sqrt() * 255.0).round() as u8);
            [r, g, b, 255]
        }));
        upload(gpu, &self.light, self.texels.as_flattened());
        let view = &frame.view;
        let scale = view.scale as f32;
        let corner = map.origin.center() - 0.5;
        let uniform = Uniform {
            size: [view.size.0 as f32, view.size.1 as f32],
            light_from: view.to_screen(corner).to_array(),
            light_size: [size.0 as f32 * scale, size.1 as f32 * scale],
            ambient: frame.ambient,
            pad: 0.0,
        };
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
    }
}

fn quad_buffer(gpu: &Gpu, count: usize) -> wgpu::Buffer {
    gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("2d quads"),
        size: (count * size_of::<Quad>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn texture_of(
    gpu: &Gpu,
    label: &str,
    (width, height): (u32, u32),
    format: wgpu::TextureFormat,
) -> wgpu::Texture {
    gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width,
            height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn upload(gpu: &Gpu, texture: &wgpu::Texture, rgba: &[u8]) {
    gpu.queue.write_texture(
        texture.as_image_copy(),
        rgba,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(texture.width() * 4),
            rows_per_image: Some(texture.height()),
        },
        texture.size(),
    );
}

fn bind(
    gpu: &Gpu,
    layout: &wgpu::BindGroupLayout,
    uniform: &wgpu::Buffer,
    atlas: &wgpu::TextureView,
    atlas_sampler: &wgpu::Sampler,
    light: &wgpu::Texture,
    light_sampler: &wgpu::Sampler,
) -> wgpu::BindGroup {
    let light = light.create_view(&wgpu::TextureViewDescriptor::default());
    let resources = [
        uniform.as_entire_binding(),
        wgpu::BindingResource::TextureView(atlas),
        wgpu::BindingResource::Sampler(atlas_sampler),
        wgpu::BindingResource::TextureView(&light),
        wgpu::BindingResource::Sampler(light_sampler),
    ];
    let entries: Vec<_> = (0..)
        .zip(resources)
        .map(|(binding, resource)| wgpu::BindGroupEntry { binding, resource })
        .collect();
    gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("2d"),
        layout,
        entries: &entries,
    })
}
