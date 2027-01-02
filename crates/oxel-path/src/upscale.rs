//! Temporal reconstruction of linear HDR colour. One resolver per camera.
//! Surfaces are borrowed. Only the two most recent results live here.
use wgpu::*;

/// Offset the projection by this many input pixels, right and down. The first
/// four strata cover all quadrants. Each of the sixteen visits a different cell.
pub fn jitter(index: u32) -> [f32; 2] {
    let i = index & 15;
    let x = (i & 1) * 2 + ((i >> 3) & 1);
    let y = (i & 2) + ((i >> 2) & 1);
    [x, y].map(|n| (n as f32 - 1.5) * 0.25)
}

/// How much of a sample cannot be tracked by a single motion vector.
pub enum Mask<'a> {
    /// Red channel, 0 for reliable motion through 1 for a fresh sample only.
    Reactive(&'a TextureView),
    /// Colour alpha is the fraction left by untracked layers. Values above
    /// one mark an overlay that needs the current sample alone.
    Transmittance,
    /// Same alpha convention, plus a mask of fractionally covered
    /// surfaces where each input tap is a subpixel measurement.
    Subpixel(&'a TextureView),
}

/// Additional inputs for backends that reconstruct lighting.
pub struct Guides<'a> {
    pub normal: &'a TextureView,
    pub albedo_roughness: &'a TextureView,
}

/// All textures are single-sample at `render_size`, with origin at top left.
pub struct Input<'a> {
    /// Linear colour before tone mapping. Alpha is reconstructed too.
    pub colour: &'a TextureView,
    /// Reverse Z, zero at infinity.
    pub depth: &'a TextureView,
    /// Current minus previous in output pixels excluding projection jitter.
    /// Use a value larger than the picture for unknown motion.
    pub motion: &'a TextureView,
    pub mask: Mask<'a>,
    pub guides: Option<Guides<'a>>,
    pub jitter: [f32; 2],
    pub render_size: [u32; 2],
    pub output_size: [u32; 2],
    /// Positive multiplier already applied to scene radiance.
    pub exposure: f32,
    /// Forget the previous picture on cuts and changes of projection.
    pub reset: bool,
    /// Optional timestamps bracketing reconstruction.
    pub timestamps: Option<ComputePassTimestampWrites<'a>>,
}

/// Backends return a sampled RGBA16Float view at the requested output size.
/// Submit each picture before encoding the next one with the same instance.
pub trait Resolve {
    fn resolve(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        input: Input<'_>,
    ) -> &TextureView;
}

struct Picture {
    colour: TextureView,
    depth_age: TextureView,
}

impl Picture {
    fn new(device: &Device, [width, height]: [u32; 2]) -> Self {
        let image = |format| {
            device
                .create_texture(&TextureDescriptor {
                    label: Some("Temporal history"),
                    size: Extent3d {
                        width,
                        height,
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format,
                    usage: TextureUsages::STORAGE_BINDING
                        | TextureUsages::TEXTURE_BINDING
                        | TextureUsages::COPY_SRC,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            colour: image(TextureFormat::Rgba16Float),
            depth_age: image(TextureFormat::Rg32Float),
        }
    }
}

struct History {
    pictures: [Picture; 2],
    render: [u32; 2],
    output: [u32; 2],
    exposure: f32,
}

/// Portable compute path. Needs only core wgpu formats and features.
pub struct Temporal {
    pipeline: ComputePipeline,
    params: Buffer,
    history: Option<History>,
}

impl Temporal {
    pub fn new(device: &Device) -> Self {
        Self::with_builder(
            device,
            |device, label, source| {
                device.create_shader_module(ShaderModuleDescriptor {
                    label: Some(label),
                    source: ShaderSource::Wgsl(source.into()),
                })
            },
            |device, desc| device.create_compute_pipeline(desc),
        )
    }

    pub fn with_builder(
        device: &Device,
        shader: impl FnOnce(&Device, &str, &str) -> ShaderModule,
        pipeline: impl FnOnce(&Device, &ComputePipelineDescriptor<'_>) -> ComputePipeline,
    ) -> Self {
        let module = shader(
            device,
            "Temporal reconstruction",
            include_str!("upscale/resolve.wgsl"),
        );
        Self {
            pipeline: pipeline(
                device,
                &ComputePipelineDescriptor {
                    label: Some("Temporal reconstruction"),
                    layout: None,
                    module: &module,
                    entry_point: Some("resolve"),
                    compilation_options: Default::default(),
                    cache: None,
                },
            ),
            params: device.create_buffer(&BufferDescriptor {
                label: Some("Temporal parameters"),
                size: 16,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            history: None,
        }
    }

    /// Drop temporal history textures while keeping the compiled pipeline.
    /// Returns true if history was active.
    pub fn reset(&mut self) -> bool {
        self.history.take().is_some()
    }
}

impl Resolve for Temporal {
    fn resolve(
        &mut self,
        device: &Device,
        queue: &Queue,
        encoder: &mut CommandEncoder,
        input: Input<'_>,
    ) -> &TextureView {
        let size = input.output_size;
        if self.history.as_ref().is_some_and(|h| h.output != size) {
            self.history = None;
        }
        let h = self.history.get_or_insert_with(|| History {
            pictures: std::array::from_fn(|_| Picture::new(device, size)),
            render: input.render_size,
            output: size,
            exposure: 0.,
        });
        let ratio = if input.reset || h.render != input.render_size || h.exposure <= 0. {
            0.
        } else {
            input.exposure / h.exposure
        };
        h.exposure = input.exposure;
        h.render = input.render_size;
        h.pictures.swap(0, 1);
        let [previous, current] = &h.pictures;
        let (mask, alpha) = match input.mask {
            Mask::Reactive(view) => (view, 0.0),
            Mask::Transmittance => (input.colour, 1.0),
            Mask::Subpixel(view) => (view, 2.0),
        };
        let [x, y] = input.jitter;
        let words = [x, y, ratio, alpha].map(f32::to_ne_bytes);
        queue.write_buffer(&self.params, 0, words.as_flattened());
        let textures = [
            input.colour,
            input.depth,
            input.motion,
            mask,
            &previous.colour,
            &previous.depth_age,
            &current.colour,
            &current.depth_age,
        ];
        let entries: [_; 9] = std::array::from_fn(|i| BindGroupEntry {
            binding: i as u32,
            resource: if let Some(view) = textures.get(i) {
                BindingResource::TextureView(view)
            } else {
                self.params.as_entire_binding()
            },
        });
        let group = device.create_bind_group(&BindGroupDescriptor {
            label: Some("Temporal inputs"),
            layout: &self.pipeline.get_bind_group_layout(0),
            entries: &entries,
        });
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Reconstruct HDR"),
            timestamp_writes: input.timestamps,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
        &current.colour
    }
}
