//! 2D immediate-mode UI rendering and primitives drawn at display resolution (SPEC 5.10, 13).
//!
//! Provides a vertex format, draw list builder (text, textured quads, 9-patch frames,
//! progress bars, crosshairs), and GPU present pass that renders directly over the
//! upscaled 3D canvas at native display resolution.

use bytemuck::{Pod, Zeroable};
use oxel_asset::FontData;

use crate::gpu::Gpu;

/// A single 2D UI vertex.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct UiVertex {
    /// Screen position `[x, y]` in display pixels from top-left (0, 0).
    pub pos: [f32; 2],
    /// Normalized UV coordinates `[u, v]` in the font texture atlas.
    pub uv: [f32; 2],
    /// Premultiplied or linear RGBA color `[r, g, b, a]`.
    pub color: [f32; 4],
}

/// Uniforms uploaded to the UI shader.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable, PartialEq)]
pub struct UiUniforms {
    /// Display resolution `[width, height]`.
    pub screen_size: [f32; 2],
    /// 16-byte alignment padding.
    pub _pad: [f32; 2],
}

/// An immediate-mode draw list accumulating 2D vertices and triangle indices.
#[derive(Clone, Debug, PartialEq)]
pub struct UiDrawList {
    /// Vertices to draw.
    pub vertices: Vec<UiVertex>,
    /// Triangle indices into `vertices`.
    pub indices: Vec<u32>,
    /// UV coordinates of the solid white pixel in the font atlas.
    pub white_uv: [f32; 4],
}

impl Default for UiDrawList {
    fn default() -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            // Block 0 in built-in 128x128 atlas: pixel (2, 2) is pure white
            white_uv: [2.0 / 128.0, 2.0 / 128.0, 3.0 / 128.0, 3.0 / 128.0],
        }
    }
}

impl UiDrawList {
    /// Creates a new empty draw list using default white UVs.
    pub fn new() -> Self {
        Self::default()
    }

    /// Creates a new draw list with specific white UV coordinates.
    pub fn with_white_uv(white_uv: [f32; 4]) -> Self {
        Self {
            vertices: Vec::new(),
            indices: Vec::new(),
            white_uv,
        }
    }

    /// Clears all vertices and indices.
    pub fn clear(&mut self) {
        self.vertices.clear();
        self.indices.clear();
    }

    /// Whether any geometry has been recorded.
    pub fn is_empty(&self) -> bool {
        self.indices.is_empty()
    }

    /// The number of triangle indices queued.
    pub fn len(&self) -> usize {
        self.indices.len()
    }

    /// Pushes a textured rectangle `rect: [x, y, width, height]` with `uv: [u0, v0, u1, v1]`.
    /// Edges snap to whole display pixels, so a glyph's texels map onto
    /// pixels evenly wherever the layout put it.
    pub fn push_quad(&mut self, rect: [f32; 4], uv: [f32; 4], color: [f32; 4]) {
        let (x, y) = (rect[0].round(), rect[1].round());
        let (w, h) = (
            (rect[0] + rect[2]).round() - x,
            (rect[1] + rect[3]).round() - y,
        );
        let [u0, v0, u1, v1] = uv;
        let base = u32::try_from(self.vertices.len()).expect("fits in u32");

        self.vertices.extend_from_slice(&[
            UiVertex {
                pos: [x, y],
                uv: [u0, v0],
                color,
            },
            UiVertex {
                pos: [x + w, y],
                uv: [u1, v0],
                color,
            },
            UiVertex {
                pos: [x + w, y + h],
                uv: [u1, v1],
                color,
            },
            UiVertex {
                pos: [x, y + h],
                uv: [u0, v1],
                color,
            },
        ]);

        self.indices
            .extend_from_slice(&[base, base + 1, base + 2, base, base + 2, base + 3]);
    }

    /// Pushes a solid colored rectangle `rect: [x, y, width, height]`.
    pub fn push_rect(&mut self, rect: [f32; 4], color: [f32; 4]) {
        self.push_quad(rect, self.white_uv, color);
    }

    /// Pushes a 1px or thicker rectangle outline.
    pub fn push_rect_outline(&mut self, rect: [f32; 4], thickness: f32, color: [f32; 4]) {
        let [x, y, w, h] = rect;
        let t = thickness;
        // Top
        self.push_rect([x, y, w, t], color);
        // Bottom
        self.push_rect([x, y + h - t, w, t], color);
        // Left
        self.push_rect([x, y + t, t, (h - 2.0 * t).max(0.0)], color);
        // Right
        self.push_rect([x + w - t, y + t, t, (h - 2.0 * t).max(0.0)], color);
    }

    /// Pushes a 9-patch frame dividing `rect` into 9 slices.
    ///
    /// `patch_uv`: `[u0, v0, u1, v1]` of the patch in the atlas.
    /// `border_px`: `[left, top, right, bottom]` border thicknesses in atlas pixels.
    /// `atlas_size`: `[atlas_w, atlas_h]` total atlas dimensions.
    pub fn push_nine_patch(
        &mut self,
        rect: [f32; 4],
        patch_uv: [f32; 4],
        border_px: [f32; 4],
        atlas_size: [f32; 2],
        color: [f32; 4],
    ) {
        let [x, y, w, h] = rect;
        let [u0, v0, u1, v1] = patch_uv;
        let [bl, bt, br, bb] = border_px;
        let [aw, ah] = atlas_size;

        let du_left = bl / aw;
        let dv_top = bt / ah;
        let du_right = br / aw;
        let dv_bottom = bb / ah;

        let xs = [x, x + bl, (x + w - br).max(x + bl), x + w];
        let ys = [y, y + bt, (y + h - bb).max(y + bt), y + h];

        let us = [u0, u0 + du_left, (u1 - du_right).max(u0 + du_left), u1];
        let vs = [v0, v0 + dv_top, (v1 - dv_bottom).max(v0 + dv_top), v1];

        for r in 0..3 {
            for c in 0..3 {
                let qw = xs[c + 1] - xs[c];
                let qh = ys[r + 1] - ys[r];
                if qw > 0.0 && qh > 0.0 {
                    self.push_quad(
                        [xs[c], ys[r], qw, qh],
                        [us[c], vs[r], us[c + 1], vs[r + 1]],
                        color,
                    );
                }
            }
        }
    }

    /// Pushes rendered text using `font` at `pos: [x, y]` with integer `scale`.
    pub fn push_text(
        &mut self,
        font: &FontData,
        text: &str,
        pos: [f32; 2],
        scale: f32,
        color: [f32; 4],
        max_width: Option<f32>,
    ) {
        let layout = font.layout(text, scale, max_width);
        for g in layout.glyphs {
            self.push_quad(
                [pos[0] + g.rect[0], pos[1] + g.rect[1], g.rect[2], g.rect[3]],
                g.uv,
                color,
            );
        }
    }

    /// Pushes a progress / status bar (e.g. health or stamina).
    pub fn push_progress_bar(
        &mut self,
        rect: [f32; 4],
        progress: f32,
        bg_color: [f32; 4],
        fill_color: [f32; 4],
        border_color: [f32; 4],
    ) {
        let [x, y, w, h] = rect;
        // Background
        self.push_rect(rect, bg_color);
        // Fill
        let pad = 1.0;
        let inner_w = (w - pad * 2.0).max(0.0) * progress.clamp(0.0, 1.0);
        let inner_h = (h - pad * 2.0).max(0.0);
        if inner_w > 0.0 && inner_h > 0.0 {
            self.push_rect([x + pad, y + pad, inner_w, inner_h], fill_color);
        }
        // Border
        self.push_rect_outline(rect, 1.0, border_color);
    }

    /// Pushes a clean centered HUD crosshair with arms and a center gap.
    pub fn push_crosshair(
        &mut self,
        center: [f32; 2],
        radius: f32,
        thickness: f32,
        gap: f32,
        color: [f32; 4],
    ) {
        let [cx, cy] = center;
        let half_t = thickness * 0.5;
        let arm_len = (radius - gap).max(0.0);
        if arm_len <= 0.0 {
            return;
        }

        // Left arm
        self.push_rect([cx - radius, cy - half_t, arm_len, thickness], color);
        // Right arm
        self.push_rect([cx + gap, cy - half_t, arm_len, thickness], color);
        // Top arm
        self.push_rect([cx - half_t, cy - radius, thickness, arm_len], color);
        // Bottom arm
        self.push_rect([cx - half_t, cy + gap, thickness, arm_len], color);
    }
}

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
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    vertex_capacity: usize,
    index_capacity: usize,
    font: FontData,
}

impl GpuUi {
    /// Creates a new UI GPU renderer uploading `font` as the texture atlas.
    pub fn new(gpu: &Gpu, font: &FontData, target_format: wgpu::TextureFormat) -> Self {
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
            ],
        });

        let uniform_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui uniform buffer"),
            size: std::mem::size_of::<UiUniforms>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });

        let (font_texture, font_view, font_sampler) = upload_font_atlas(gpu, font);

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
        let count = u32::try_from(index_count).expect("UI index count fits in u32");
        pass.draw_indexed(0..count, 0, 0..1);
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
    let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
        label: Some("ui font nearest sampler"),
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn draw_list_quad_and_rect() {
        let mut list = UiDrawList::new();
        assert!(list.is_empty());
        list.push_rect([10.0, 20.0, 100.0, 50.0], [1.0, 0.0, 0.0, 1.0]);
        assert_eq!(list.vertices.len(), 4);
        assert_eq!(list.indices.len(), 6);
        assert_eq!(list.vertices[0].pos, [10.0, 20.0]);
        assert_eq!(list.vertices[2].pos, [110.0, 70.0]);
    }

    #[test]
    fn draw_list_nine_patch() {
        let mut list = UiDrawList::new();
        list.push_nine_patch(
            [0.0, 0.0, 100.0, 100.0],
            [0.0, 0.0, 1.0, 1.0],
            [10.0, 10.0, 10.0, 10.0],
            [128.0, 128.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        // 9 quads = 36 vertices, 54 indices
        assert_eq!(list.vertices.len(), 36);
        assert_eq!(list.indices.len(), 54);
    }

    #[test]
    fn draw_list_progress_bar_and_crosshair() {
        let mut list = UiDrawList::new();
        list.push_progress_bar(
            [0.0, 0.0, 100.0, 10.0],
            0.5,
            [0.1, 0.1, 0.1, 1.0],
            [0.0, 1.0, 0.0, 1.0],
            [1.0, 1.0, 1.0, 1.0],
        );
        assert!(!list.is_empty());

        let mut ch_list = UiDrawList::new();
        ch_list.push_crosshair([100.0, 100.0], 8.0, 2.0, 3.0, [1.0, 1.0, 1.0, 1.0]);
        // 4 arms = 4 quads = 16 vertices, 24 indices
        assert_eq!(ch_list.vertices.len(), 16);
        assert_eq!(ch_list.indices.len(), 24);
    }

    #[test]
    fn draw_list_text() {
        let font = FontData::default_font();
        let mut list = UiDrawList::new();
        list.push_text(&font, "TEST", [10.0, 10.0], 1.0, [1.0, 1.0, 1.0, 1.0], None);
        // 4 chars = 4 quads = 16 vertices, 24 indices
        assert_eq!(list.vertices.len(), 16);
        assert_eq!(list.indices.len(), 24);
    }

    #[test]
    fn quads_snap_to_whole_pixels() {
        let font = FontData::default_font();
        let mut list = UiDrawList::new();
        // A centred origin on half a pixel, as an odd window width gives.
        list.push_text(&font, "AB", [10.5, 20.5], 2.0, [1.0; 4], None);
        for v in &list.vertices {
            assert_eq!(v.pos[0].fract(), 0.0, "{:?}", v.pos);
            assert_eq!(v.pos[1].fract(), 0.0, "{:?}", v.pos);
        }
        // Every glyph keeps its exact 16x32 size at scale 2.
        assert_eq!(list.vertices[2].pos[0] - list.vertices[0].pos[0], 16.0);
        assert_eq!(list.vertices[2].pos[1] - list.vertices[0].pos[1], 32.0);
        assert_eq!(list.vertices[4].pos[0] - list.vertices[0].pos[0], 16.0);
    }
}
