//! GPU resources for the display-resolution UI pass.

use crate::gpu::Gpu;
use bytemuck::{Pod, Zeroable};
use oxel_asset::{FontData, UiAtlas};
pub use oxel_ui::{
    PortraitAttachment, PortraitSubject, UiBatch, UiDrawList, UiVertex, srgb_rgb, srgb_rgba,
};

/// Uniforms uploaded to the UI shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct UiUniforms {
    /// Display resolution `[width, height]`.
    pub screen_size: [f32; 2],
    /// 16-byte alignment padding.
    pub _pad: [f32; 2],
}

// Byte layout of ui.wgsl UiUniforms.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<UiUniforms>() == 16);
    assert!(offset_of!(UiUniforms, screen_size) == 0);
    assert!(offset_of!(UiUniforms, _pad) == 8);
};

// Byte layout of ui.wgsl VertexInput.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<UiVertex>() == 36);
    assert!(offset_of!(UiVertex, pos) == 0);
    assert!(offset_of!(UiVertex, uv) == 8);
    assert!(offset_of!(UiVertex, color) == 16);
    assert!(offset_of!(UiVertex, tex) == 32);
};

/// GPU resources and rendering pipeline for the immediate-mode UI pass.
pub struct GpuUi {
    pipeline: wgpu::RenderPipeline,
    surface_pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    target_format: wgpu::TextureFormat,
    layout: wgpu::BindGroupLayout,
    bind_group: wgpu::BindGroup,
    uniform_buf: wgpu::Buffer,
    _font_texture: wgpu::Texture,
    _font_view: wgpu::TextureView,
    _font_sampler: wgpu::Sampler,
    _icon_texture: wgpu::Texture,
    _icon_view: wgpu::TextureView,
    _icon_sampler: wgpu::Sampler,
    _fallback_portrait: Option<wgpu::Texture>,
    _portrait_sampler: wgpu::Sampler,
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    vertex_capacity: usize,
    index_capacity: usize,
    font: FontData,
}

impl GpuUi {
    /// Creates a new UI GPU renderer uploading `font` and an empty icon atlas.
    pub fn new(gpu: &Gpu, font: &FontData, target_format: wgpu::TextureFormat) -> Self {
        Self::with_icons_and_portrait(gpu, font, &UiAtlas::empty(), None, target_format)
    }

    /// Creates a new UI GPU renderer uploading `font` and `icons` as texture atlases.
    pub fn with_icons(
        gpu: &Gpu,
        font: &FontData,
        icons: &UiAtlas,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        Self::with_icons_and_portrait(gpu, font, icons, None, target_format)
    }

    /// Creates a new UI GPU renderer uploading `font`, `icons`, and binding an optional
    /// live portrait texture view (`tex == 2`).
    pub fn with_icons_and_portrait(
        gpu: &Gpu,
        font: &FontData,
        icons: &UiAtlas,
        portrait_view: Option<&wgpu::TextureView>,
        target_format: wgpu::TextureFormat,
    ) -> Self {
        let device = &gpu.device;

        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui bind group layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 6,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
            ],
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui uniform buffer"),
            size: std::mem::size_of::<UiUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (font_texture, font_view, font_sampler) = upload_font_atlas(gpu, font);
        let (icon_texture, icon_view, icon_sampler) = upload_icon_atlas(gpu, icons);
        let portrait_sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui portrait sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            address_mode_u: wgpu::AddressMode::ClampToEdge,
            address_mode_v: wgpu::AddressMode::ClampToEdge,
            ..Default::default()
        });
        let (fallback_portrait, fallback_view) = if portrait_view.is_none() {
            let tex = device.create_texture(&wgpu::TextureDescriptor {
                label: Some("ui portrait fallback"),
                size: wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: wgpu::TextureFormat::Rgba8UnormSrgb,
                usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
                view_formats: &[],
            });
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &tex,
                    mip_level: 0,
                    origin: wgpu::Origin3d::ZERO,
                    aspect: wgpu::TextureAspect::All,
                },
                &[0, 0, 0, 0],
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(4),
                    rows_per_image: Some(1),
                },
                wgpu::Extent3d {
                    width: 1,
                    height: 1,
                    depth_or_array_layers: 1,
                },
            );
            let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
            (Some(tex), Some(view))
        } else {
            (None, None)
        };
        let bound_portrait_view = portrait_view
            .or(fallback_view.as_ref())
            .expect("portrait view present");

        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui bind group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: uniform_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&font_view),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::Sampler(&font_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::TextureView(&icon_view),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::Sampler(&icon_sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(bound_portrait_view),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: wgpu::BindingResource::Sampler(&portrait_sampler),
                },
            ],
        });

        let pipeline = create_ui_pipeline(device, &layout, target_format);

        let vertex_capacity = 1024;
        let index_capacity = 2048;

        let vertex_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui vertex buffer"),
            size: (vertex_capacity * std::mem::size_of::<UiVertex>()) as u64,
            usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let index_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui index buffer"),
            size: (index_capacity * std::mem::size_of::<u32>()) as u64,
            usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        Self {
            pipeline,
            surface_pipeline: None,
            target_format,
            layout,
            bind_group,
            uniform_buf,
            _font_texture: font_texture,
            _font_view: font_view,
            _font_sampler: font_sampler,
            _icon_texture: icon_texture,
            _icon_view: icon_view,
            _icon_sampler: icon_sampler,
            _fallback_portrait: fallback_portrait,
            _portrait_sampler: portrait_sampler,
            vertex_buf,
            index_buf,
            vertex_capacity,
            index_capacity,
            font: font.clone(),
        }
    }

    /// Returns the currently loaded font.
    pub fn font(&self) -> &FontData {
        &self.font
    }

    /// Renders `draw_list` into `view` with alpha blending over existing display pixels.
    pub fn render(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        draw_list: &UiDrawList,
    ) {
        if draw_list.is_empty() {
            return;
        }

        let pipeline = if format == self.target_format {
            &self.pipeline
        } else {
            if self.surface_pipeline.as_ref().map(|(f, _)| *f) != Some(format) {
                let p = create_ui_pipeline(&gpu.device, &self.layout, format);
                self.surface_pipeline = Some((format, p));
            }
            &self.surface_pipeline.as_ref().expect("pipeline exists").1
        };

        let uniforms = UiUniforms {
            screen_size: [size.0 as f32, size.1 as f32],
            _pad: [0.0, 0.0],
        };
        gpu.queue
            .write_buffer(&self.uniform_buf, 0, bytemuck::bytes_of(&uniforms));

        let vertex_count = draw_list.vertices.len();
        let index_count = draw_list.indices.len();

        if vertex_count > self.vertex_capacity {
            self.vertex_capacity = vertex_count.next_power_of_two().max(1024);
            self.vertex_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ui vertex buffer"),
                size: (self.vertex_capacity * std::mem::size_of::<UiVertex>()) as u64,
                usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }
        if index_count > self.index_capacity {
            self.index_capacity = index_count.next_power_of_two().max(2048);
            self.index_buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
                label: Some("ui index buffer"),
                size: (self.index_capacity * std::mem::size_of::<u32>()) as u64,
                usage: wgpu::BufferUsages::INDEX | wgpu::BufferUsages::COPY_DST,
                mapped_at_creation: false,
            });
        }

        gpu.queue.write_buffer(
            &self.vertex_buf,
            0,
            bytemuck::cast_slice(&draw_list.vertices),
        );
        gpu.queue
            .write_buffer(&self.index_buf, 0, bytemuck::cast_slice(&draw_list.indices));

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ui pass"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });

        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &self.bind_group, &[]);
        pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
        pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
        if draw_list.batches.is_empty() {
            let count = u32::try_from(index_count).expect("UI index count fits in u32");
            pass.set_scissor_rect(0, 0, size.0, size.1);
            pass.draw_indexed(0..count, 0, 0..1);
        } else {
            for batch in &draw_list.batches {
                if let Some([cx, cy, cw, ch]) = batch.clip {
                    let x = cx.min(size.0);
                    let y = cy.min(size.1);
                    let rw = cw.min(size.0.saturating_sub(x));
                    let rh = ch.min(size.1.saturating_sub(y));
                    if rw == 0 || rh == 0 {
                        continue;
                    }
                    pass.set_scissor_rect(x, y, rw, rh);
                } else {
                    pass.set_scissor_rect(0, 0, size.0, size.1);
                }
                pass.draw_indexed(
                    batch.index_start..batch.index_start + batch.index_count,
                    0,
                    0..1,
                );
            }
        }
    }
}

fn upload_font_atlas(
    gpu: &Gpu,
    font: &FontData,
) -> (wgpu::Texture, wgpu::TextureView, wgpu::Sampler) {
    let device = &gpu.device;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ui font texture"),
        size: wgpu::Extent3d {
            width: font.width,
            height: font.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8Unorm,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &font.data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(font.width * 4),
            rows_per_image: Some(font.height),
        },
        wgpu::Extent3d {
            width: font.width,
            height: font.height,
            depth_or_array_layers: 1,
        },
    );

    let view = texture.create_view(&Default::default());
    let filter = if font.native_px {
        wgpu::FilterMode::Linear
    } else {
        wgpu::FilterMode::Nearest
    };
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("ui font sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: filter,
        min_filter: filter,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });

    (texture, view, sampler)
}

fn upload_icon_atlas(
    gpu: &Gpu,
    icons: &UiAtlas,
) -> (wgpu::Texture, wgpu::TextureView, wgpu::Sampler) {
    let device = &gpu.device;
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("ui icon atlas texture"),
        size: wgpu::Extent3d {
            width: icons.width,
            height: icons.height,
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: wgpu::TextureFormat::Rgba8UnormSrgb,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });

    gpu.queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        &icons.data,
        wgpu::TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(icons.width * 4),
            rows_per_image: Some(icons.height),
        },
        wgpu::Extent3d {
            width: icons.width,
            height: icons.height,
            depth_or_array_layers: 1,
        },
    );

    let view = texture.create_view(&Default::default());
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("ui icon nearest sampler"),
        address_mode_u: wgpu::AddressMode::ClampToEdge,
        address_mode_v: wgpu::AddressMode::ClampToEdge,
        mag_filter: wgpu::FilterMode::Nearest,
        min_filter: wgpu::FilterMode::Nearest,
        mipmap_filter: wgpu::MipmapFilterMode::Nearest,
        ..Default::default()
    });

    (texture, view, sampler)
}

fn create_ui_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("ui shader"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/ui.wgsl").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("ui pipeline layout"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let vertex_attributes = wgpu::vertex_attr_array![
        0 => Float32x2,
        1 => Float32x2,
        2 => Float32x4,
        3 => Uint32,
    ];
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("ui pipeline"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some("vs_main"),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: std::mem::size_of::<UiVertex>() as u64,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: &vertex_attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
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
    })
}
