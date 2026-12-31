//! Compute pass that traces deferred glossy, clearcoat and glazing reflections
//! for visible opaque pixels only, then additively blends only active 8x8 tiles
//! onto the compressed opaque colour target.
use super::{
    gpu::{Gpu, HDR, checked},
    meter::Meter,
    style::Style,
    targets::{Gbuffer, Layer},
};
use anyhow::Result;
use wgpu::{util::DeviceExt, *};

const APPLY_WGSL: &str = "
@group(0) @binding(0) var delta_in: texture_2d<f32>;
@group(0) @binding(1) var<storage, read> tiles: array<u32>;

@vertex fn apply_vs(
    @builtin(vertex_index) vi: u32,
    @builtin(instance_index) ii: u32,
) -> @builtin(position) vec4f {
    let packed = tiles[ii];
    let tile = vec2f(f32(packed & 0xffffu), f32(packed >> 16u));
    let corners = array<vec2f, 6>(
        vec2f(0., 0.), vec2f(1., 0.), vec2f(0., 1.),
        vec2f(1., 0.), vec2f(1., 1.), vec2f(0., 1.),
    );
    let dims = vec2f(textureDimensions(delta_in));
    let px = min((tile + corners[vi]) * 8., dims);
    let uv = px / dims;
    return vec4f(uv.x * 2. - 1., 1. - uv.y * 2., 0., 1.);
}

@fragment fn apply_fs(@builtin(position) pos: vec4f) -> @location(0) vec4f {
    return vec4f(textureLoad(delta_in, vec2i(pos.xy), 0).rgb, 0.);
}
";

pub(crate) struct Mirrors {
    trace_layout: BindGroupLayout,
    trace_pipeline: ComputePipeline,
    apply_layout: BindGroupLayout,
    apply_pipeline: RenderPipeline,
    indirect: Buffer,
    tiles: Buffer,
    tile_capacity: u32,
}

pub(crate) struct Draw<'a> {
    pub scene: &'a BindGroup,
    pub terrain: &'a BindGroup,
    pub opaque: &'a Layer,
    pub resolved: &'a Layer,
    pub gbuf: &'a Gbuffer,
    pub normal: &'a TextureView,
    pub size: [u32; 2],
}

impl Mirrors {
    pub fn new(
        gpu: &Gpu,
        style: &Style,
        scene: &BindGroupLayout,
        terrain: &BindGroupLayout,
    ) -> Result<Self> {
        let unfilterable = TextureSampleType::Float { filterable: false };
        let tex = |binding, visibility, sample_type| BindGroupLayoutEntry {
            binding,
            visibility,
            ty: BindingType::Texture {
                sample_type,
                view_dimension: TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let storage_buf = |binding, visibility, read_only| BindGroupLayoutEntry {
            binding,
            visibility,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let trace_layout = gpu
            .device
            .create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some("Glossy mirrors"),
                entries: &[
                    tex(0, ShaderStages::COMPUTE, TextureSampleType::Depth),
                    tex(1, ShaderStages::COMPUTE, unfilterable),
                    tex(2, ShaderStages::COMPUTE, unfilterable),
                    BindGroupLayoutEntry {
                        binding: 3,
                        visibility: ShaderStages::COMPUTE,
                        ty: BindingType::StorageTexture {
                            access: StorageTextureAccess::WriteOnly,
                            format: HDR,
                            view_dimension: TextureViewDimension::D2,
                        },
                        count: None,
                    },
                    storage_buf(4, ShaderStages::COMPUTE, false),
                    storage_buf(5, ShaderStages::COMPUTE, false),
                ],
            });
        let apply_layout = gpu
            .device
            .create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some("Apply mirrors"),
                entries: &[
                    tex(0, ShaderStages::VERTEX_FRAGMENT, unfilterable),
                    storage_buf(1, ShaderStages::VERTEX, true),
                ],
            });
        let source = style.mirror_compute();
        let (trace_pipeline, apply_pipeline) = checked(gpu, "Glossy mirrors", || {
            let trace_module = Gpu::shader(&gpu.device, "Glossy mirrors", &[&source]);
            let trace_pl = gpu
                .device
                .create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some("Glossy mirrors"),
                    bind_group_layouts: &[Some(scene), Some(&trace_layout), None, Some(terrain)],
                    immediate_size: 0,
                });
            let trace = Gpu::compute_pipeline(
                &gpu.device,
                &ComputePipelineDescriptor {
                    label: Some("Glossy mirrors"),
                    layout: Some(&trace_pl),
                    module: &trace_module,
                    entry_point: Some("trace_mirrors"),
                    compilation_options: Default::default(),
                    cache: None,
                },
            );
            let apply_module = Gpu::shader(&gpu.device, "Apply mirrors", &[APPLY_WGSL]);
            let apply_pl = gpu
                .device
                .create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some("Apply mirrors"),
                    bind_group_layouts: &[Some(&apply_layout)],
                    immediate_size: 0,
                });
            let apply = Gpu::render_pipeline(
                &gpu.device,
                &RenderPipelineDescriptor {
                    label: Some("Apply mirrors"),
                    layout: Some(&apply_pl),
                    vertex: VertexState {
                        module: &apply_module,
                        entry_point: Some("apply_vs"),
                        buffers: &[],
                        compilation_options: Default::default(),
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: None,
                    multisample: MultisampleState::default(),
                    fragment: Some(FragmentState {
                        module: &apply_module,
                        entry_point: Some("apply_fs"),
                        targets: &[Some(ColorTargetState {
                            format: HDR,
                            blend: Some(BlendState {
                                color: BlendComponent {
                                    src_factor: BlendFactor::One,
                                    dst_factor: BlendFactor::One,
                                    operation: BlendOperation::Add,
                                },
                                alpha: BlendComponent {
                                    src_factor: BlendFactor::Zero,
                                    dst_factor: BlendFactor::One,
                                    operation: BlendOperation::Add,
                                },
                            }),
                            write_mask: ColorWrites::COLOR,
                        })],
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            );
            (trace, apply)
        })?;
        let indirect = gpu.device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Mirror tile draw"),
            contents: bytemuck::cast_slice(&[6u32, 0, 0, 0]),
            usage: BufferUsages::INDIRECT | BufferUsages::STORAGE | BufferUsages::COPY_DST,
        });
        let tile_capacity = 1;
        let tiles = Self::tile_buffer(&gpu.device, tile_capacity);
        Ok(Self {
            trace_layout,
            trace_pipeline,
            apply_layout,
            apply_pipeline,
            indirect,
            tiles,
            tile_capacity,
        })
    }

    fn tile_buffer(device: &Device, count: u32) -> Buffer {
        device.create_buffer(&BufferDescriptor {
            label: Some("Mirror tiles"),
            size: u64::from(count.max(1)) * 4,
            usage: BufferUsages::STORAGE,
            mapped_at_creation: false,
        })
    }

    pub fn draw(
        &mut self,
        device: &Device,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        draw: Draw<'_>,
    ) {
        let gx = draw.size[0].div_ceil(8);
        let gy = draw.size[1].div_ceil(8);
        let needed = gx.saturating_mul(gy).max(1);
        if needed > self.tile_capacity {
            self.tiles = Self::tile_buffer(device, needed);
            self.tile_capacity = needed;
        }
        cmd.clear_buffer(&self.indirect, 4, Some(4));
        let trace_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Glossy mirrors"),
            layout: &self.trace_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&draw.opaque.z),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: BindingResource::TextureView(draw.normal),
                },
                BindGroupEntry {
                    binding: 2,
                    resource: BindingResource::TextureView(&draw.gbuf.mirror_view),
                },
                BindGroupEntry {
                    binding: 3,
                    resource: BindingResource::TextureView(&draw.resolved.view),
                },
                BindGroupEntry {
                    binding: 4,
                    resource: self.indirect.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 5,
                    resource: self.tiles.as_entire_binding(),
                },
            ],
        });
        {
            let mut p = cmd.begin_compute_pass(&ComputePassDescriptor {
                label: Some("Glossy mirrors"),
                timestamp_writes: meter.compute("Glossy mirrors"),
            });
            p.set_pipeline(&self.trace_pipeline);
            p.set_bind_group(0, draw.scene, &[]);
            p.set_bind_group(1, &trace_group, &[]);
            p.set_bind_group(3, draw.terrain, &[]);
            p.dispatch_workgroups(gx, gy, 1);
        }
        let apply_group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Apply mirrors"),
            layout: &self.apply_layout,
            entries: &[
                BindGroupEntry {
                    binding: 0,
                    resource: BindingResource::TextureView(&draw.resolved.view),
                },
                BindGroupEntry {
                    binding: 1,
                    resource: self.tiles.as_entire_binding(),
                },
            ],
        });
        let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
            label: Some("Apply mirrors"),
            color_attachments: &[Some(RenderPassColorAttachment {
                view: &draw.opaque.view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Load,
                    store: StoreOp::Store,
                },
            })],
            depth_stencil_attachment: None,
            timestamp_writes: meter.pass("Apply mirrors"),
            ..Default::default()
        });
        p.set_pipeline(&self.apply_pipeline);
        p.set_bind_group(0, &apply_group, &[]);
        p.draw_indirect(&self.indirect, 0);
    }
}
