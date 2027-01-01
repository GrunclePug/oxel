//! Native wgpu surfaces and render pass construction. Headless and interactive
//! runs use the same draw calls, formats and adapter selection criteria.
use anyhow::{Context, Result};
use std::{
    sync::{
        Arc, Condvar, Mutex, PoisonError, Weak,
        atomic::{AtomicBool, AtomicU32, Ordering},
    },
    thread::available_parallelism,
    time::{Duration, Instant},
};
use wgpu::*;

mod cache;
pub use cache::{PipelineBuild, PipelineWatch};

/// Premultiplied light over a surface. Only the light still visible from
/// that surface can take its screen-space shading (see `behind_shows`).
pub const TRANSLUCENT: BlendState = veil_blend(BlendFactor::OneMinusSrcAlpha);

pub(crate) const fn veil_blend(through: BlendFactor) -> BlendState {
    BlendState {
        color: BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: through,
            operation: BlendOperation::Add,
        },
        alpha: BlendComponent {
            src_factor: BlendFactor::Zero,
            dst_factor: through,
            operation: BlendOperation::Add,
        },
    }
}

pub const HDR: TextureFormat = TextureFormat::Rgba16Float;
pub const DEPTH: TextureFormat = TextureFormat::Depth32Float;
/// Screen motion in pixels per frame, or [`MOTION_UNKNOWN`].
pub const MOTION: TextureFormat = TextureFormat::Rg32Float;
/// World-space normal and base colour + roughness targets.
pub const GBUFFER: TextureFormat = TextureFormat::Rgba16Float;
/// Deferred mirror reflection weight (rgb) and packed roughness/mode (a).
pub const MIRROR: TextureFormat = TextureFormat::Rgba8Unorm;
/// Written into the motion target when a pixel has no known place in the last frame.
pub const MOTION_UNKNOWN: f32 = 1e30;
/// Colour targets of the optional 1-sample G-buffer pass: lit colour, motion, normal, base colour + roughness, mirror weight + mode.
pub const GBUFFER_TARGETS: [Option<ColorTargetState>; 5] = [
    Some(ColorTargetState {
        format: HDR,
        blend: None,
        write_mask: ColorWrites::ALL,
    }),
    Some(ColorTargetState {
        format: MOTION,
        blend: None,
        write_mask: ColorWrites::ALL,
    }),
    Some(ColorTargetState {
        format: GBUFFER,
        blend: None,
        write_mask: ColorWrites::ALL,
    }),
    Some(ColorTargetState {
        format: GBUFFER,
        blend: None,
        write_mask: ColorWrites::ALL,
    }),
    Some(ColorTargetState {
        format: MIRROR,
        blend: None,
        write_mask: ColorWrites::ALL,
    }),
];
/// Whether a motion vector from the [`MOTION`] target is known (not [`MOTION_UNKNOWN`]).
pub fn motion_known(v: [f32; 2]) -> bool {
    v[0].is_finite() && v[1].is_finite() && v[0].abs() < 1e20 && v[1].abs() < 1e20
}
/// Coverage samples of the opaque pass. Shading runs once per pixel.
pub const SAMPLES: u32 = 4;

pub(crate) const FLOAT: TextureSampleType = TextureSampleType::Float { filterable: true };

/// Creates the surface and device from the same instance, including any
/// Vulkan extensions registered for reconstruction at application startup.
#[cfg_attr(not(feature = "dlss"), derive(Default))]
pub struct Driver {
    instance: Instance,
    #[cfg(feature = "dlss")]
    dlss: bool,
}

#[cfg(feature = "dlss")]
impl Default for Driver {
    fn default() -> Self {
        if let Some(instance) = crate::dlss::instance() {
            return Self {
                instance,
                dlss: true,
            };
        }
        Self::native()
    }
}

impl Driver {
    /// Without the reconstruction, for pictures that never ask for it.
    pub fn native() -> Self {
        Self {
            instance: Instance::default(),
            #[cfg(feature = "dlss")]
            dlss: false,
        }
    }

    pub fn instance(&self) -> &Instance {
        &self.instance
    }

    pub fn open(&self, surface: Option<&Surface<'_>>) -> Result<Gpu> {
        Gpu::open(&self.instance, surface, Some(self))
    }
}

/// A copy of it is the same card.
#[derive(Clone)]
pub struct Gpu {
    pub device: Device,
    pub queue: Queue,
    pub adapter: Adapter,
    /// A window can keep playing while the distant planet is prepared.
    pub(crate) window: bool,
    /// Whether the card follows rays through the scene by itself.
    pub rays: bool,
    /// Shared by the game and the renderer that prepares ray tracing.
    pub(crate) scans: Arc<Mutex<Option<TextureView>>>,
    pub compiling: Arc<Compiling>,
    /// The same for [`Gpu::beside`].
    aside: Arc<Compiling>,
    closing: Arc<AtomicBool>,
    cache: Arc<cache::Binding>,
    #[cfg(feature = "dlss")]
    pub(crate) dlss: Option<Arc<crate::dlss::Runtime>>,
    /// Drop last so shutdown waits for the cached texture as well.
    users: Arc<()>,
}

/// Shaders that the driver compiles side by side, and how many of them are done. It takes
/// seconds for a large one that it has not seen before, and one core for each.
pub struct Compiling {
    /// Cores that are still free for it.
    free: Mutex<usize>,
    freed: Condvar,
    asked: AtomicU32,
    done: AtomicU32,
    since: Mutex<Instant>,
}
impl Compiling {
    fn on(cores: usize) -> Arc<Self> {
        Arc::new(Self {
            free: Mutex::new(cores.max(1)),
            freed: Condvar::new(),
            asked: AtomicU32::new(0),
            done: AtomicU32::new(0),
            since: Mutex::new(Instant::now()),
        })
    }
    /// So many more are to come. The time counts from the first one on that had to wait
    /// for no other.
    pub fn expect(&self, count: u32) {
        let mut since = self.since.lock().unwrap_or_else(PoisonError::into_inner);
        let asked = self.asked.fetch_add(count, Ordering::Relaxed);
        if self.done.load(Ordering::Relaxed) >= asked {
            *since = Instant::now();
        }
    }
    /// How many are done of how many, and for how long that has been going on.
    pub fn now(&self) -> (u32, u32, Duration) {
        let asked = self.asked.load(Ordering::Relaxed);
        let since = *self.since.lock().unwrap_or_else(PoisonError::into_inner);
        let done = self.done.load(Ordering::Relaxed).min(asked);
        (done, asked, since.elapsed())
    }
    /// Compile one of them here, as soon as a core is free for it.
    pub fn one<T>(&self, make: impl FnOnce() -> T) -> T {
        /// Gives the core back, also after a panic, which others would wait behind for ever.
        struct Core<'a>(&'a Compiling);
        impl Drop for Core<'_> {
            fn drop(&mut self) {
                *self.0.free.lock().unwrap_or_else(PoisonError::into_inner) += 1;
                self.0.freed.notify_one();
                self.0.done.fetch_add(1, Ordering::Relaxed);
            }
        }
        let free = self.free.lock().unwrap_or_else(PoisonError::into_inner);
        *self
            .freed
            .wait_while(free, |free| *free == 0)
            .unwrap_or_else(PoisonError::into_inner) -= 1;
        let _core = Core(self);
        make()
    }
}
fn cores() -> usize {
    available_parallelism().map_or(1, usize::from)
}

impl Gpu {
    pub fn new(instance: &Instance, surface: Option<&Surface<'_>>) -> Result<Self> {
        Self::open(instance, surface, None)
    }

    fn open(
        instance: &Instance,
        surface: Option<&Surface<'_>>,
        _driver: Option<&Driver>,
    ) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            compatible_surface: surface,
            ..Default::default()
        }))
        .context("no native adapter compatible with the requested target")?;
        let info = adapter.get_info();
        eprintln!(
            "{} · {:?} · {} {}",
            info.name, info.backend, info.driver, info.driver_info
        );
        let limits = Limits {
            max_sampled_textures_per_shader_stage: 27,
            max_color_attachment_bytes_per_sample: 40,
            ..Default::default()
        };
        let open = |rays: bool| {
            let mut wanted = Features::TIMESTAMP_QUERY
                | Features::TIMESTAMP_QUERY_INSIDE_ENCODERS
                | Features::SHADER_EARLY_DEPTH_TEST;
            wanted |= Features::INDIRECT_FIRST_INSTANCE | Features::PIPELINE_CACHE;
            wanted.set(Features::EXPERIMENTAL_RAY_QUERY, rays);
            // Adjacent window pixels may share a ground sample.
            wanted.set(Features::SUBGROUP, rays);
            DeviceDescriptor {
                label: Some("Terrain"),
                // Measurements use the first, and deep prints are cheaper with the second.
                // All only where they exist.
                required_features: adapter.features() & wanted,
                // WebGPU promises 16. Vulkan, Metal and Direct3D 12 have at least 31.
                required_limits: if rays {
                    Limits {
                        max_sampled_textures_per_shader_stage: 29,
                        max_storage_buffers_per_shader_stage: 10,
                        ..limits.clone()
                    }
                    .using_minimum_supported_acceleration_structure_values()
                } else {
                    limits.clone()
                },
                experimental_features: if rays {
                    oxel_experimental::ray_query_opt_in()
                } else {
                    ExperimentalFeatures::disabled()
                },
                ..Default::default()
            }
        };
        let request = |rays| pollster::block_on(adapter.request_device(&open(rays)));
        let can_trace = adapter
            .features()
            .contains(Features::EXPERIMENTAL_RAY_QUERY);
        #[cfg(feature = "dlss")]
        let (extended, dlss) = if can_trace && _driver.is_some_and(|d| d.dlss) {
            crate::dlss::device(&adapter, &open(true))
        } else {
            (None, None)
        };
        #[cfg(not(feature = "dlss"))]
        let extended = None;
        let traced = extended.or_else(|| can_trace.then(|| request(true).ok()).flatten());
        let rays = traced.is_some();
        let (device, queue) = traced.map_or_else(|| request(false), Ok)?;
        Ok(Self {
            cache: cache::Binding::register(&device),
            #[cfg(feature = "dlss")]
            dlss: dlss.map(Arc::new),
            window: surface.is_some(),
            device,
            queue,
            adapter,
            rays,
            users: Arc::default(),
            closing: Arc::default(),
            scans: Arc::default(),
            // The window and the rest of the machine go on meanwhile.
            compiling: Compiling::on(cores().saturating_sub(2)),
            aside: Compiling::on(cores() / 4),
        })
    }
    /// Whether this device can request NVIDIA Ray Reconstruction.
    pub fn supports_ray_reconstruction(&self) -> bool {
        #[cfg(feature = "dlss")]
        {
            self.dlss.is_some()
        }
        #[cfg(not(feature = "dlss"))]
        {
            false
        }
    }
    /// Counts the copies of it that are left. The driver crashes when a program ends while one of
    /// its threads still uses the card. A thread that outlives its maker needs a copy for that,
    /// so whoever waits until none is left has waited for all of them.
    pub fn users(&self) -> Weak<()> {
        Arc::downgrade(&self.users)
    }
    /// The last window has closed. Skip further loading on every copy of this
    /// device, including background styles. Calls already in the driver
    /// cannot be interrupted. Wait for [`Self::users`] before unloading it.
    pub fn stop_loading(&self) {
        self.closing.store(true, Ordering::Relaxed);
    }
    pub(crate) fn loading(&self) -> Result<()> {
        anyhow::ensure!(
            !self.closing.load(Ordering::Relaxed),
            "the window has closed"
        );
        Ok(())
    }
    /// The same card for those who compile while others play, on a quarter of the cores for
    /// all of them together.
    pub fn beside(&self) -> Self {
        Self {
            compiling: self.aside.clone(),
            ..self.clone()
        }
    }
    /// What a buffer with corners needs among its usages so that rays can find them, see
    /// [`Casters`](crate::Casters). Nothing on a card without them.
    pub fn traced(&self) -> BufferUsages {
        if self.rays {
            BufferUsages::BLAS_INPUT | BufferUsages::STORAGE
        } else {
            BufferUsages::empty()
        }
    }
    pub fn wait(&self) -> Result<()> {
        self.device.poll(PollType::wait_indefinitely())?;
        Ok(())
    }
    pub fn read_pixels(&self, texture: &Texture) -> Result<Vec<u8>> {
        let bytes_per_pixel = match texture.format() {
            TextureFormat::Rgba32Float => 16,
            HDR | MOTION => 8,
            DEPTH
            | TextureFormat::Rg16Float
            | TextureFormat::Rgba8Unorm
            | TextureFormat::Rgba8UnormSrgb
            | TextureFormat::Bgra8Unorm
            | TextureFormat::Bgra8UnormSrgb => 4,
            other => anyhow::bail!("Unsupported readback format {other:?}"),
        };
        let row_bytes = texture.width() * bytes_per_pixel;
        let height = texture.height();
        let pitch = row_bytes.next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let buffer = self.device.create_buffer(&BufferDescriptor {
            label: Some("Frame readback"),
            size: pitch as u64 * height as u64,
            usage: BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut encoder = self.device.create_command_encoder(&Default::default());
        encoder.copy_texture_to_buffer(
            texture.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &buffer,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(pitch),
                    rows_per_image: None,
                },
            },
            texture.size(),
        );
        self.queue.submit([encoder.finish()]);
        let (tx, rx) = std::sync::mpsc::sync_channel(1);
        buffer.slice(..).map_async(MapMode::Read, move |ok| {
            let _ = tx.send(ok);
        });
        self.wait()?;
        rx.recv()??;
        let pixels = buffer.slice(..).get_mapped_range()?;
        let mut bytes = Vec::with_capacity(row_bytes as usize * height as usize);
        for row in pixels.chunks_exact(pitch as usize) {
            bytes.extend_from_slice(&row[..row_bytes as usize]);
        }
        drop(pixels);
        buffer.unmap();
        Ok(bytes)
    }
    pub fn screenshot(&self, texture: &Texture) -> Result<image::RgbaImage> {
        let mut bytes = self.read_pixels(texture)?;
        if matches!(
            texture.format(),
            TextureFormat::Bgra8Unorm | TextureFormat::Bgra8UnormSrgb
        ) {
            for p in bytes.as_chunks_mut::<4>().0 {
                p.swap(0, 2);
            }
        }
        image::RgbaImage::from_raw(texture.width(), texture.height(), bytes)
            .context("invalid readback dimensions")
    }
}

/// Run GPU calls that depend on someone's shader, returning the first
/// validation error instead of panicking.
pub fn checked<T>(gpu: &Gpu, name: &str, make: impl FnOnce() -> T) -> Result<T> {
    gpu.loading()?;
    let scope = gpu.device.push_error_scope(ErrorFilter::Validation);
    let made = make();
    match pollster::block_on(scope.pop()) {
        Some(error) => anyhow::bail!("\"{name}\": {error}"),
        None => Ok(made),
    }
}

pub fn texture(
    device: &Device,
    label: &str,
    size: [u32; 2],
    format: TextureFormat,
    usage: TextureUsages,
) -> Texture {
    device.create_texture(&TextureDescriptor {
        label: Some(label),
        size: Extent3d {
            width: size[0],
            height: size[1],
            depth_or_array_layers: 1,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage,
        view_formats: &[],
    })
}

pub fn uniform_entry(binding: u32) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::VERTEX_FRAGMENT,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Uniform,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}
pub fn texture_entry(
    binding: u32,
    sample_type: TextureSampleType,
    view_dimension: TextureViewDimension,
) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Texture {
            sample_type,
            view_dimension,
            multisampled: false,
        },
        count: None,
    }
}
pub fn sampler_entry(binding: u32, ty: SamplerBindingType) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::FRAGMENT,
        ty: BindingType::Sampler(ty),
        count: None,
    }
}
pub fn group(
    device: &Device,
    layout: &BindGroupLayout,
    items: &[BindingResource<'_>],
) -> BindGroup {
    let entries: Vec<_> = items
        .iter()
        .enumerate()
        .map(|(i, x)| BindGroupEntry {
            binding: i as u32,
            resource: x.clone(),
        })
        .collect();
    device.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

pub struct Pipeline<'a> {
    pub label: &'a str,
    pub shader: &'a ShaderModule,
    pub layouts: &'a [Option<&'a BindGroupLayout>],
    pub buffers: &'a [Option<VertexBufferLayout<'a>>],
    pub vertex: &'a str,
    pub fragment: Option<&'a str>,
    pub format: TextureFormat,
    pub depth: Option<CompareFunction>,
    /// Blended passes test depth and leave it alone.
    pub blend: Option<BlendState>,
    pub cull: Option<Face>,
    pub samples: u32,
}

impl Pipeline<'_> {
    pub fn create(&self, device: &Device) -> RenderPipeline {
        self.create_for(device, &[(self.format, self.blend)])
    }
    /// The same for a pass with several targets, each blended in its own way.
    pub fn create_for(
        &self,
        device: &Device,
        targets: &[(TextureFormat, Option<BlendState>)],
    ) -> RenderPipeline {
        let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
            label: Some(self.label),
            bind_group_layouts: self.layouts,
            immediate_size: 0,
        });
        let targets: Vec<_> = targets
            .iter()
            .map(|&(format, blend)| {
                Some(ColorTargetState {
                    format,
                    blend,
                    write_mask: ColorWrites::ALL,
                })
            })
            .collect();
        let depth_stencil = self.depth.map(|compare| DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(self.blend.is_none()),
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias: if self.fragment.is_none() {
                DepthBiasState {
                    constant: 2,
                    slope_scale: 1.6,
                    clamp: 0.,
                }
            } else {
                Default::default()
            },
        });
        Gpu::render_pipeline(
            device,
            &RenderPipelineDescriptor {
                label: Some(self.label),
                layout: Some(&layout),
                vertex: VertexState {
                    module: self.shader,
                    entry_point: Some(self.vertex),
                    buffers: self.buffers,
                    compilation_options: Default::default(),
                },
                primitive: PrimitiveState {
                    cull_mode: self.cull,
                    ..Default::default()
                },
                depth_stencil,
                multisample: MultisampleState {
                    count: self.samples,
                    ..Default::default()
                },
                fragment: self.fragment.map(|entry| FragmentState {
                    module: self.shader,
                    entry_point: Some(entry),
                    targets: &targets,
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            },
        )
    }
}

pub fn compute(
    device: &Device,
    module: &ShaderModule,
    label: &str,
    entry: &str,
    layouts: &[Option<&BindGroupLayout>],
) -> ComputePipeline {
    let layout = device.create_pipeline_layout(&PipelineLayoutDescriptor {
        label: Some(label),
        bind_group_layouts: layouts,
        immediate_size: 0,
    });
    Gpu::compute_pipeline(
        device,
        &ComputePipelineDescriptor {
            label: Some(label),
            layout: Some(&layout),
            module,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            cache: None,
        },
    )
}

pub fn shader(device: &Device, label: &str, code: &[&str]) -> ShaderModule {
    let joined;
    let source = if let [source] = code {
        *source
    } else {
        joined = code.join("\n");
        &joined
    };
    let module = device.create_shader_module(ShaderModuleDescriptor {
        label: Some(label),
        source: ShaderSource::Wgsl(source.into()),
    });
    cache::Binding::remember(device, &module, source);
    module
}

pub struct Stream {
    pub buffer: Buffer,
    label: &'static str,
    usage: BufferUsages,
}
impl Stream {
    pub fn new(device: &Device, label: &'static str, usage: BufferUsages) -> Self {
        let usage = usage | BufferUsages::COPY_DST;
        let buffer = device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: 256,
            usage,
            mapped_at_creation: false,
        });
        Self {
            buffer,
            label,
            usage,
        }
    }
    pub fn reserve(&mut self, device: &Device, bytes: usize) -> bool {
        if bytes as u64 <= self.buffer.size() {
            return false;
        }
        self.buffer = device.create_buffer(&BufferDescriptor {
            label: Some(self.label),
            size: bytes.next_power_of_two() as u64,
            usage: self.usage,
            mapped_at_creation: false,
        });
        true
    }
    pub fn write(&mut self, gpu: &Gpu, data: &[u8]) {
        if data.is_empty() {
            return;
        }
        self.reserve(&gpu.device, data.len());
        gpu.queue.write_buffer(&self.buffer, 0, data);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{
        panic::{AssertUnwindSafe, catch_unwind},
        thread,
    };

    #[test]
    fn no_more_shaders_compile_at_once_than_there_are_cores_for_it() {
        let compiling = Compiling::on(3);
        let (now, most) = (AtomicU32::new(0), AtomicU32::new(0));
        compiling.expect(24);
        thread::scope(|s| {
            for _ in 0..24 {
                s.spawn(|| {
                    compiling.one(|| {
                        most.fetch_max(now.fetch_add(1, Ordering::SeqCst) + 1, Ordering::SeqCst);
                        thread::sleep(Duration::from_millis(2));
                        now.fetch_sub(1, Ordering::SeqCst);
                    });
                });
            }
        });
        assert_eq!(most.into_inner(), 3);
        let (done, asked, _) = compiling.now();
        assert_eq!((done, asked), (24, 24));
        compiling.expect(5);
        assert_eq!(compiling.now().1, 29);
    }
    #[test]
    fn a_panic_gives_its_core_back() {
        // Even a machine without cores to spare has one for it.
        let compiling = Compiling::on(0);
        let failed = catch_unwind(AssertUnwindSafe(|| compiling.one(|| panic!("bad shader"))));
        assert!(failed.is_err());
        assert_eq!(compiling.one(|| 1), 1);
    }
}
