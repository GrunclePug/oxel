//! Short forms of what the drawing of crowds asks the card for.
use crate::{DEPTH, Gpu};
use wgpu::{util::DeviceExt, *};

pub(crate) const READ: BufferBindingType = BufferBindingType::Storage { read_only: true };
pub(crate) const WRITE: BufferBindingType = BufferBindingType::Storage { read_only: false };
pub(crate) const UNIFORM: BufferBindingType = BufferBindingType::Uniform;

pub(crate) fn buffer(device: &Device, label: &str, size: u64, usage: BufferUsages) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some(label),
        size,
        usage,
        mapped_at_creation: false,
    })
}
pub(crate) fn filled(device: &Device, label: &str, contents: &[u8], usage: BufferUsages) -> Buffer {
    device.create_buffer_init(&util::BufferInitDescriptor {
        label: Some(label),
        contents,
        usage,
    })
}
/// A square texture of several layers.
pub(crate) fn layered(
    device: &Device,
    label: &str,
    [side, layers, mips]: [u32; 3],
    format: TextureFormat,
    usage: TextureUsages,
) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: side,
            height: side,
            depth_or_array_layers: layers,
        },
        mip_level_count: mips,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}
/// All layers of a texture, also where it has only one.
pub(crate) fn array_view(texture: &Texture) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub(crate) fn buffer_entry(
    binding: u32,
    visibility: ShaderStages,
    ty: BufferBindingType,
) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility,
        ty: BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
pub(crate) fn layout(
    device: &Device,
    label: &str,
    entries: &[BindGroupLayoutEntry],
) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some(label),
        entries,
    })
}
/// A layout of nothing but buffers, bound in this order.
pub(crate) fn buffers(
    device: &Device,
    label: &str,
    visibility: ShaderStages,
    types: &[BufferBindingType],
) -> BindGroupLayout {
    let entries: Vec<_> = (0..)
        .zip(types)
        .map(|(binding, &ty)| buffer_entry(binding, visibility, ty))
        .collect();
    layout(device, label, &entries)
}

pub(crate) fn compute_pass<'a>(
    cmd: &'a mut CommandEncoder,
    label: &str,
    timestamp_writes: Option<ComputePassTimestampWrites<'_>>,
) -> ComputePass<'a> {
    cmd.begin_compute_pass(&ComputePassDescriptor {
        label: Some(label),
        timestamp_writes,
    })
}

pub(crate) fn vertices<'a>(
    stride: usize,
    step_mode: VertexStepMode,
    attributes: &'a [VertexAttribute],
) -> Option<VertexBufferLayout<'a>> {
    Some(VertexBufferLayout {
        array_stride: stride as u64,
        step_mode,
        attributes,
    })
}

pub(crate) fn target(
    format: TextureFormat,
    blend: Option<BlendState>,
    write_mask: ColorWrites,
) -> Option<ColorTargetState> {
    Some(ColorTargetState {
        format,
        blend,
        write_mask,
    })
}

/// A pipeline over meshes. Those that compare with `LessEqual` draw the shadows, which lie a
/// little away from the sun.
#[derive(Clone, Copy)]
pub(crate) struct Raster<'a> {
    pub module: &'a ShaderModule,
    pub label: &'a str,
    pub layouts: &'a [Option<&'a BindGroupLayout>],
    pub vertex: &'a str,
    pub buffers: &'a [Option<VertexBufferLayout<'a>>],
    pub fragment: Option<&'a str>,
    pub targets: &'a [Option<ColorTargetState>],
    pub samples: u32,
    pub compare: CompareFunction,
    /// Whether it writes depth.
    pub writes: bool,
    pub cull: Option<Face>,
}
impl Raster<'_> {
    pub fn create(&self, device: &Device) -> RenderPipeline {
        let bias = if self.compare == CompareFunction::LessEqual {
            DepthBiasState {
                constant: 2,
                slope_scale: 1.6,
                clamp: 0.,
            }
        } else {
            DepthBiasState::default()
        };
        Gpu::render_pipeline(
            device,
            &RenderPipelineDescriptor {
                label: Some(self.label),
                layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some(self.label),
                    bind_group_layouts: self.layouts,
                    immediate_size: 0,
                })),
                vertex: VertexState {
                    module: self.module,
                    entry_point: Some(self.vertex),
                    buffers: self.buffers,
                    compilation_options: Default::default(),
                },
                primitive: PrimitiveState {
                    cull_mode: self.cull,
                    ..Default::default()
                },
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(self.writes),
                    depth_compare: Some(self.compare),
                    stencil: Default::default(),
                    bias,
                }),
                multisample: MultisampleState {
                    count: self.samples,
                    ..Default::default()
                },
                fragment: self.fragment.map(|entry| FragmentState {
                    module: self.module,
                    entry_point: Some(entry),
                    targets: self.targets,
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            },
        )
    }
}
