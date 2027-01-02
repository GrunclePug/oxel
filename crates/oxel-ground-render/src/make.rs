//! Short forms of what the drawing asks the card for.
use crate::{DEPTH, Gpu, HDR};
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
/// Which of several like it a pass draws, for its shader.
pub(crate) fn index(device: &Device, layer: u32) -> Buffer {
    let words = [layer, 0, 0, 0];
    let bytes = bytemuck::bytes_of(&words);
    filled(device, "Layer index", bytes, BufferUsages::UNIFORM)
}
/// A texture of a width, a height and a number of layers.
pub(crate) fn image(
    device: &Device,
    label: &str,
    [width, height, layers]: [u32; 3],
    [mips, samples]: [u32; 2],
    format: TextureFormat,
    usage: TextureUsages,
) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width,
            height,
            depth_or_array_layers: layers,
        },
        mip_level_count: mips,
        sample_count: samples,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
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
    image(
        device,
        label,
        [side, side, layers],
        [mips, 1],
        format,
        usage,
    )
}
/// A picture that one pass draws and others read.
pub(crate) fn target_view(
    device: &Device,
    label: &str,
    size: [u32; 2],
    format: TextureFormat,
) -> TextureView {
    let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
    crate::texture(device, label, size, format, usage).create_view(&Default::default())
}
/// A table of numbers in [`HDR`], one layer after the other.
pub(crate) fn table(device: &Device, label: &str, size: [usize; 3]) -> Texture {
    let usage = TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST;
    image(device, label, size.map(|n| n as u32), [1, 1], HDR, usage)
}
pub(crate) fn fill_table(gpu: &Gpu, table: &Texture, texels: &[[half::f16; 4]]) {
    gpu.queue.write_texture(
        table.as_image_copy(),
        bytemuck::cast_slice(texels),
        TexelCopyBufferLayout {
            offset: 0,
            bytes_per_row: Some(table.width() * 8),
            rows_per_image: Some(table.height()),
        },
        table.size(),
    );
}
pub(crate) fn layer_view(texture: &Texture, layer: u32) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2),
        base_array_layer: layer,
        array_layer_count: Some(1),
        ..Default::default()
    })
}
/// Smooth between texels, and between levels if `mipmap_filter` says so.
pub(crate) fn smooth(device: &Device, mipmap_filter: MipmapFilterMode) -> Sampler {
    device.create_sampler(&SamplerDescriptor {
        mag_filter: FilterMode::Linear,
        min_filter: FilterMode::Linear,
        mipmap_filter,
        ..Default::default()
    })
}
/// All layers of a texture, also where it has only one.
pub(crate) fn array_view(texture: &Texture) -> TextureView {
    texture.create_view(&TextureViewDescriptor {
        dimension: Some(TextureViewDimension::D2Array),
        ..Default::default()
    })
}

pub(crate) fn entry(
    binding: u32,
    visibility: ShaderStages,
    ty: BindingType,
) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility,
        ty,
        count: None,
    }
}
/// An entry for other stages than it is made for.
pub(crate) fn seen_by(
    visibility: ShaderStages,
    entry: BindGroupLayoutEntry,
) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        visibility,
        ..entry
    }
}
/// A texture with more than one sample in each texel.
pub(crate) fn samples_entry(binding: u32, sample_type: TextureSampleType) -> BindGroupLayoutEntry {
    let ty = BindingType::Texture {
        sample_type,
        view_dimension: TextureViewDimension::D2,
        multisampled: true,
    };
    entry(binding, ShaderStages::FRAGMENT, ty)
}
pub(crate) fn buffer_entry(
    binding: u32,
    visibility: ShaderStages,
    ty: BufferBindingType,
) -> BindGroupLayoutEntry {
    let ty = BindingType::Buffer {
        ty,
        has_dynamic_offset: false,
        min_binding_size: None,
    };
    entry(binding, visibility, ty)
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

pub(crate) fn at(binding: u32, resource: BindingResource<'_>) -> BindGroupEntry<'_> {
    BindGroupEntry { binding, resource }
}
pub(crate) fn bound(
    device: &Device,
    label: Option<&str>,
    layout: &BindGroupLayout,
    entries: &[BindGroupEntry<'_>],
) -> BindGroup {
    device.create_bind_group(&BindGroupDescriptor {
        label,
        layout,
        entries,
    })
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

/// Adds one light to the other.
pub(crate) const SUM: BlendComponent = BlendComponent {
    src_factor: BlendFactor::One,
    dst_factor: BlendFactor::One,
    operation: BlendOperation::Add,
};

/// `near` is for shadows, which lie a little away from the sun.
pub(crate) fn depth(compare: CompareFunction, writes: bool, near: bool) -> DepthStencilState {
    let bias = DepthBiasState {
        constant: 2,
        slope_scale: 1.6,
        clamp: 0.,
    };
    DepthStencilState {
        format: DEPTH,
        depth_write_enabled: Some(writes),
        depth_compare: Some(compare),
        stencil: Default::default(),
        bias: if near { bias } else { Default::default() },
    }
}

/// A pipeline over meshes. Those that compare with `LessEqual` draw the shadows.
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
        let near = self.compare == CompareFunction::LessEqual;
        let depth = depth(self.compare, self.writes, near);
        self.over(device, Some(depth), PrimitiveTopology::TriangleList)
    }
    /// The same with another use of the depth, or none.
    pub fn over(
        &self,
        device: &Device,
        depth_stencil: Option<DepthStencilState>,
        topology: PrimitiveTopology,
    ) -> RenderPipeline {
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
                    topology,
                    cull_mode: self.cull,
                    ..Default::default()
                },
                depth_stencil,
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
