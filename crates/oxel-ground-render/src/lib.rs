//! Draws the `oxel-ground` crate's surface, water and particles with wgpu.
//!
//! [`Renderer`] owns geometry, shadows and pass order. A [`Style`] owns every
//! colour through ten WGSL hooks, and [`Actors`] adds the application's own
//! objects under the same light. Interactive use, captures and benchmarks all
//! go through [`Renderer::draw`].
mod access;
mod actors;
mod afar;
mod bodies;
pub use oxel_camera as camera;
mod churn;
mod column;
pub mod crowd;
pub mod crowd_floor;
mod daylight;
mod deck;
mod depths;
#[cfg(feature = "dlss")]
mod dlss;
mod dodge;
mod enclosed;
mod exposure;
mod falls;
mod flames;
mod frame;
mod globe;
mod gpu;
mod ground;
mod haze;
mod irradiance;
mod landscape;
mod lights;
mod make;
mod marks;
mod meter;
mod mirrors;
mod murk;
mod noise;
mod occlusion;
mod pack;
pub mod picture;
mod prints;
mod rays;
mod reflectance;
mod road;
mod scans;
mod shade;
mod sheets;
mod shelter;
mod shroud;
pub mod sides;
pub mod skin;
mod skylight;
mod solids;
mod style;
mod swells;
mod targets;
mod thrown;
mod visibility;
mod wakes;
mod water;
mod weathered;
mod wind_sea;

pub use actors::{Actors, Kit, OCCLUDERS, Occluder};
pub use churn::{CHURN_SIDE, CHURNS, Churn};
pub use crowd::Crowd;
pub use crowd_floor::Floor;
pub use daylight::Sun;
pub use deck::{CloudLook, CloudMode};
pub use flames::Flame;
pub use frame::Settings;
pub use globe::{Globe, Look, MESH_ENDS, Skin};
pub use gpu::{
    Compiling, DEPTH, Driver, GBUFFER, GBUFFER_TARGETS, Gpu, HDR, MIRROR, MOTION, MOTION_UNKNOWN,
    PipelineBuild, PipelineWatch, SAMPLES, TRANSLUCENT, checked, motion_known, texture,
};
pub use landscape::Landscape;
pub use lights::{LIGHTS, Light};
pub use marks::{Coat, Form, Mark};
pub use meter::Meter;
pub use occlusion::{Candidates, Indirect};
pub use oxel_coat::shapes::Mesh as Shape;
pub use pack::{Map, Maps};
pub use picture::{Picture, Upscale};
pub use rays::{Caster, Casters, Corners};
pub use shroud::Shrouding;
pub use skylight::{Day, Skylight};
pub use solids::{Part, SolidVertex, Solids, WheelPress};
pub use style::{MINERALS, Style};
pub use visibility::{Amount, Ball, Count, Culling, View, Visibility};
pub use wakes::{WAKE_SIDE, WAKES, Wake};
pub use water::{Water, WaterKind, WaterLook};

use anyhow::{Context, Result};
use camera::Lens;
use daylight::Survey;
use depths::Dip;
use frame::Frame;
use glam::Vec4Swizzles;
use gpu::*;
pub use ground::MeshUpload;
use make::seen_by;
use oxel_ground::{
    Imprints, Mesh, Particle,
    sky::{Lately, outlook::Clouds, wind::Flow},
    wind_sea::WindSea,
};
use std::borrow::Cow;
use targets::*;
use wgpu::*;

pub fn offscreen(device: &Device, size: [u32; 2]) -> Texture {
    let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC;
    texture(device, "Output", size, TextureFormat::Rgba8Unorm, usage)
}

pub struct Scene<'a> {
    pub mesh: &'a Mesh,
    pub particles: &'a [Particle],
    /// Tyre and body prints finer than the mesh.
    pub imprints: Option<&'a Imprints>,
    /// Foam on the water, as [`Domain::foam`](oxel_ground::Domain::foam) shows it.
    pub foam: &'a [oxel_ground::foam::Shown],
    /// Waves that run on over it, as [`Domain::swell`](oxel_ground::Domain::swell) shows them.
    pub swell: Option<&'a oxel_ground::swell::Picture>,
    /// Waves on top of the simulated water, at most [`WAKES`].
    pub wakes: &'a [Wake<'a>],
    /// Much finer waves with their foam around boats and wheels, at most [`CHURNS`].
    pub churns: &'a [Churn<'a>],
    /// Burning jets.
    pub flames: &'a [Flame],
    /// The planet that the mesh lies on.
    pub globe: Option<Globe<'a>>,
    pub lens: &'a Lens,
    pub settings: Settings,
}

pub fn valid_particles(particles: &[Particle]) -> bool {
    particles.iter().all(bodies::finite)
}

/// Motion, depth, normal and base colour + roughness targets written when requested.
pub struct Snapshot<'a> {
    pub motion: &'a Texture,
    pub depth: &'a Texture,
    pub normal: &'a Texture,
    pub albedo: &'a Texture,
}

struct PrevCamera {
    anchor: oxel_ground::Location,
    view_proj: glam::DMat4,
    eye: oxel_ground::Location,
    forward: glam::DVec3,
    size: [u32; 2],
    time: f32,
    seconds: f64,
    output: [u32; 2],
    sun: glam::Vec3,
    view: u8,
    planet: glam::Vec4,
    has_globe: bool,
    above: bool,
}

#[derive(Clone)]
struct Layouts {
    scene: BindGroupLayout,
    frame: BindGroupLayout,
    cloud_cells: BindGroupLayout,
    cloud_filter: BindGroupLayout,
    cascade: BindGroupLayout,
    behind: BindGroupLayout,
    water_behind: BindGroupLayout,
    covered: BindGroupLayout,
    debug: BindGroupLayout,
    air: BindGroupLayout,
    dark: BindGroupLayout,
    chart: BindGroupLayout,
    prints: BindGroupLayout,
    murk: [BindGroupLayout; 2],
    haze: haze::Layouts,
    cloud_march: BindGroupLayout,
    cloud_land: BindGroupLayout,
    ground: BindGroupLayout,
    past: BindGroupLayout,
    save: BindGroupLayout,
    /// Not a layout, but what `behind` and `water_behind` take with their pictures.
    smooth: Sampler,
}

/// Every pipeline that contains the style's code.
struct Pipelines {
    clouds_march: RenderPipeline,
    cloud_mirror: RenderPipeline,
    bank: RenderPipeline,
    cloud_filter: RenderPipeline,
    clouds_full: RenderPipeline,
    clouds_over: RenderPipeline,
    cloud_brush: RenderPipeline,
    clouds_motion: RenderPipeline,
    resolve: RenderPipeline,
    sky: RenderPipeline,
    sky_gbuf: RenderPipeline,
    ground: RenderPipeline,
    ground_gbuf: RenderPipeline,
    /// The same with the depth of the prints in it.
    printed: RenderPipeline,
    printed_gbuf: RenderPipeline,
    track: RenderPipeline,
    shadow: RenderPipeline,
    shadow_printed: RenderPipeline,
    water: RenderPipeline,
    water_half_depth: RenderPipeline,
    water_half: RenderPipeline,
    wet_motion: RenderPipeline,
    remember: ComputePipeline,
    finish: RenderPipeline,
    dodge: dodge::Pipelines,
    bodies: bodies::Pipelines,
    thrown: thrown::Pipelines,
    haze: haze::Pipelines,
    depths: depths::Pipelines,
    flames: RenderPipeline,
    jet_motion: RenderPipeline,
    falls: [RenderPipeline; 2],
    globe: globe::Distant,
    murk: murk::Pipelines,
    /// The ground for rays.
    laid: Option<(ComputePipeline, BindGroupLayout)>,
}

/// Take the longest jobs first, even when a later thread gets a core first.
/// The same core budget also covers actors compiling beside this batch.
fn compile_all<const N: usize>(compiling: &Compiling, jobs: [Box<dyn FnOnce() + Send + '_>; N]) {
    compiling.expect(N as u32);
    let queue = std::sync::Mutex::new(jobs.into_iter());
    std::thread::scope(|s| {
        for _ in 0..N {
            std::thread::Builder::new()
                .name("shaders".into())
                .stack_size(8 << 20)
                .spawn_scoped(s, || {
                    compiling.one(|| {
                        let job = held(&queue).next().expect("one shader per worker");
                        job();
                    })
                })
                .expect("the system refused a thread");
        }
    });
}

/// Each worker checks its own error scope. Report errors in declaration order.
macro_rules! side_by_side {
    ($gpu:expr, $name:expr, Self { $($field:ident: $make:expr),* $(,)? }) => {{
        $(let mut $field = None;)*
        compile_all(&$gpu.compiling, [$(Box::new(|| {
            $field = Some(checked($gpu, $name, || $make));
        })),*]);
        Ok(Self {
            $($field: $field.expect("each worker has returned")?),*
        })
    }};
}

impl Pipelines {
    fn new(
        gpu: &Gpu,
        name: &str,
        module: &ShaderModule,
        at: &Layouts,
        format: TextureFormat,
        rays: bool,
    ) -> Result<Self> {
        let device = &gpu.device;
        let vbo = Some(ground::placed_layout());
        let posts = Some(&at.ground);
        let [scene, behind, cascade] = [&at.scene, &at.behind, &at.cascade].map(Some);
        let hazy = [scene, behind, Some(&at.air)];
        let over_land = [scene, behind, Some(&at.cloud_land)];
        let billows = [scene, Some(&at.cloud_march), None, Some(&at.cloud_cells)];
        let below = [cascade, None, None, posts];
        let past = [scene, Some(&at.past), None, posts];
        // The ground, as all of the samples of a pixel show it.
        let spec = Pipeline {
            label: "Ground",
            shader: module,
            layouts: &[scene, None, None, posts],
            buffers: &[vbo],
            vertex: "land_vs",
            fragment: Some("land_fs"),
            format: HDR,
            depth: Some(CompareFunction::GreaterEqual),
            blend: None,
            cull: Some(Face::Back),
            samples: SAMPLES,
        };
        let single = Pipeline { samples: 1, ..spec };
        let caster = Pipeline {
            layouts: &below,
            depth: Some(CompareFunction::LessEqual),
            cull: None,
            ..single
        };
        // One triangle over the whole picture.
        let full = Pipeline {
            buffers: &[],
            vertex: "full_vs",
            depth: None,
            cull: None,
            ..single
        };
        let whole = |label, layouts: &[_], fragment, targets: &[_]| {
            let fragment = Some(fragment);
            let pipeline = Pipeline {
                label,
                layouts,
                fragment,
                ..full
            };
            pipeline.create_for(device, targets)
        };
        let lit = &[(HDR, None)];
        let mirror = [scene, None, None, Some(&at.cloud_cells)];
        let filter = [None, Some(&at.cloud_filter)];
        let veil = veil_blend(BlendFactor::SrcAlpha);
        let brush = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::Zero,
                ..make::SUM
            },
            alpha: BlendComponent::REPLACE,
        };
        let display = if format.is_srgb() {
            "linear_fs"
        } else {
            "gamma_fs"
        };
        let gbuf_formats = [HDR, MOTION, GBUFFER, GBUFFER, MIRROR].map(|format| (format, None));
        side_by_side!(
            gpu,
            name,
            Self {
                // Reflections and refraction are by far the longest compiles.
                water: Pipeline {
                    label: "Water",
                    depth: Some(CompareFunction::Greater),
                    layouts: &[scene, Some(&at.water_behind), Some(&at.air), posts],
                    vertex: "wet_vs",
                    fragment: Some("wet_fs"),
                    ..single
                }
                .create(device),
                water_half_depth: Pipeline {
                    label: "Water half depth",
                    layouts: &[None, behind],
                    fragment: Some("wet_half_depth_fs"),
                    depth: Some(CompareFunction::Always),
                    ..full
                }
                .create_for(device, &[]),
                water_half: Pipeline {
                    label: "Water reflections",
                    depth: Some(CompareFunction::Greater),
                    layouts: &[scene, behind, None, posts],
                    vertex: "wet_vs",
                    fragment: Some("wet_half_fs"),
                    ..single
                }
                .create_for(device, &[(TextureFormat::Rgba32Uint, None)]),
                depths: depths::Pipelines::new(device, module, at, format),
                ground: spec.create(device),
                ground_gbuf: Pipeline {
                    label: "Ground (G-buffer)",
                    layouts: &past,
                    vertex: "land_history_vs",
                    fragment: Some("land_gbuf_fs"),
                    ..single
                }
                .create_for(device, &gbuf_formats),
                printed: Pipeline {
                    label: "Ground with relief",
                    vertex: "land_printed_vs",
                    fragment: Some("land_printed_fs"),
                    ..spec
                }
                .create(device),
                printed_gbuf: Pipeline {
                    label: "Ground with relief (G-buffer)",
                    layouts: &past,
                    vertex: "land_printed_history_vs",
                    fragment: Some("land_printed_gbuf_fs"),
                    ..single
                }
                .create_for(device, &gbuf_formats),
                cloud_mirror: whole("Sky in mirrors", &mirror, "mirror_sky_fs", lit),
                bank: whole("Shore in mirrors", &[scene, behind], "bank_fs", lit),
                cloud_filter: whole("Sky filter", &filter, "mirror_filter_fs", lit),
                clouds_march: whole("Clouds", &billows, "billows_march_fs", &[(HDR, None); 2]),
                clouds_full: whole(
                    "Clouds (full half-res)",
                    &billows,
                    "billows_full_fs",
                    &[(HDR, None); 2]
                ),
                clouds_motion: whole(
                    "Cloud motion before the land",
                    &over_land,
                    "billows_motion_fs",
                    &[(MOTION, None)]
                ),
                clouds_over: whole(
                    "Clouds before the land",
                    &over_land,
                    "billows_over_fs",
                    &[(HDR, Some(veil))]
                ),
                cloud_brush: whole(
                    "Brush over the clouds",
                    &over_land,
                    "cloud_brush_fs",
                    &[(HDR, Some(brush))]
                ),
                resolve: Pipeline {
                    label: "Sample resolve",
                    layouts: &[Some(&at.frame), Some(&at.covered), behind],
                    fragment: Some("resolve_fs"),
                    depth: Some(CompareFunction::Always),
                    ..full
                }
                .create(device),
                sky: Pipeline {
                    label: "Sky",
                    layouts: &[scene, behind],
                    fragment: Some("sky_fs"),
                    depth: spec.depth,
                    samples: SAMPLES,
                    ..full
                }
                .create(device),
                sky_gbuf: Pipeline {
                    label: "Sky (G-buffer)",
                    layouts: &[scene, behind],
                    fragment: Some("sky_gbuf_fs"),
                    depth: spec.depth,
                    ..full
                }
                .create_for(device, &gbuf_formats),
                track: Pipeline {
                    label: "Drawn ground under a vehicle",
                    vertex: "track_vs",
                    fragment: Some("track_fs"),
                    format: TextureFormat::Rg32Float,
                    depth: None,
                    ..caster
                }
                .create(device),
                shadow: Pipeline {
                    label: "Terrain shadows",
                    vertex: "ground_shadow",
                    fragment: None,
                    ..caster
                }
                .create(device),
                shadow_printed: Pipeline {
                    label: "Terrain shadows in deep prints",
                    vertex: "ground_print_shadow",
                    fragment: Some("ground_print_shadow_fs"),
                    ..caster
                }
                .create_for(device, &[]),
                remember: compute(
                    device,
                    module,
                    "Snapshot terrain",
                    "save_surface",
                    &[scene, Some(&at.save), None, posts]
                ),
                wet_motion: Pipeline {
                    label: "Water motion",
                    layouts: &past,
                    vertex: "wet_history_vs",
                    fragment: Some("wet_motion_fs"),
                    format: MOTION,
                    cull: None,
                    ..single
                }
                .create(device),
                finish: whole("Display", &hazy, display, &[(format, None)]),
                dodge: dodge::Pipelines::new(device, module, [&at.scene, &at.behind]),
                bodies: bodies::Pipelines::new(
                    device,
                    module,
                    [&at.scene, &at.cascade, &at.behind, &at.air, &at.dark],
                    rays,
                ),
                thrown: thrown::Pipelines::new(
                    device,
                    module,
                    [&at.scene, &at.behind, &at.air, &at.dark],
                ),
                haze: haze::Pipelines::new(
                    device,
                    module,
                    [&at.scene, &at.behind, &at.air],
                    &at.haze
                ),
                flames: flames::pipeline(device, module, &hazy, false),
                jet_motion: flames::pipeline(device, module, &hazy, true),
                falls: [false, true]
                    .map(|coverage| falls::pipeline(device, module, &at.scene, coverage)),
                globe: globe::Distant::new(gpu, module, &at.scene),
                murk: murk::Pipelines::new(
                    device,
                    module,
                    [&at.scene, &at.behind, &at.murk[0], &at.murk[1]],
                ),
                laid: rays.then(|| {
                    let layout = rays::laid_layout(device);
                    let groups = [scene, Some(&layout), None, posts];
                    let pipeline = compute(device, module, "Ground for rays", "laid_cs", &groups);
                    (pipeline, layout)
                }),
            }
        )
    }
}

/// The clouds in the sky, with their depths and the local exposure maps.
struct Billows {
    texture: Texture,
    view: TextureView,
    behind: BindGroup,
    brush: BindGroup,
    land: BindGroup,
    targets: deck::reproject::Targets,
    history: deck::reproject::Tracker,
    dodge: dodge::Dodge,
}

impl Billows {
    fn new(gpu: &Gpu, at: &Layouts, reproj: &deck::reproject::Pipelines, screen: &Screen) -> Self {
        let device = &gpu.device;
        let size = screen.size;
        let targets = reproj.targets(
            device,
            &at.cloud_march,
            size,
            &screen.covered,
            &screen.opaque,
        );
        let (texture, view) = deck::picture(device, size);
        Self {
            behind: at.seen(device, [&view, &screen.resolved.z, &targets.cur_meta]),
            brush: at.seen(
                device,
                [&screen.opaque.view, &screen.resolved.z, &targets.cur_meta],
            ),
            land: group(
                device,
                &at.cloud_land,
                &[BindingResource::TextureView(&screen.opaque.z)],
            ),
            dodge: dodge::Dodge::new(device, at, size, &screen.resolved, &view),
            history: Default::default(),
            targets,
            texture,
            view,
        }
    }
}

struct WaterBank {
    bank: Filtered,
    water_full: BindGroup,
    half: Option<HalfMirrors>,
}

/// Only a half-resolution trace needs a depth pass and a copy to storage.
struct HalfMirrors {
    behind: BindGroup,
    depth: TextureView,
    colour: Texture,
    view: TextureView,
    buffer: Buffer,
    row: u32,
    water: BindGroup,
}

impl HalfMirrors {
    fn layout([width, height]: [u32; 2], limits: &Limits) -> Option<(u32, u64)> {
        // Each texel is one vec4u. The shader uses the same padded stride.
        let row = (width * TextureFormat::Rgba32Uint.block_copy_size(None)?)
            .next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let bytes = u64::from(row) * u64::from(height);
        (bytes
            <= limits
                .max_storage_buffer_binding_size
                .min(limits.max_buffer_size))
        .then_some((row, bytes))
    }

    fn new(
        device: &Device,
        at: &Layouts,
        opaque: &Layer,
        bank: &Filtered,
        size: [u32; 2],
    ) -> Option<Self> {
        let (row, bytes) = Self::layout(size, &device.limits())?;
        let attached = TextureUsages::RENDER_ATTACHMENT;
        let colour = texture(
            device,
            "Water half reflections",
            size,
            TextureFormat::Rgba32Uint,
            attached | TextureUsages::COPY_SRC,
        );
        let buffer = make::buffer(
            device,
            "Water half reflections buffer",
            bytes,
            BufferUsages::COPY_DST | BufferUsages::STORAGE,
        );
        let views = [&opaque.view, &opaque.z, &bank.view];
        Some(Self {
            behind: at.seen(device, views),
            water: at.seen_by_water(device, views, &buffer),
            depth: texture(device, "Water half depth", size, DEPTH, attached)
                .create_view(&Default::default()),
            view: colour.create_view(&Default::default()),
            colour,
            buffer,
            row,
        })
    }
}

/// Targets that follow the window size.
struct Screen {
    size: [u32; 2],
    covered: Coverage,
    /// Its group has the clouds in the water, which the others leave out.
    opaque: Layer,
    resolved: Layer,
    clouds: TextureView,
    /// Whether that picture is empty.
    clear: bool,
    no_clouds: TextureView,
    no_water_half: Buffer,
    /// Group 1 for `Water` when no shore bank is bound.
    water_plain: BindGroup,
    /// The fine spray, and what its pass over the picture reads.
    veils: TextureView,
    veiled: BindGroup,
    billows: Option<Billows>,
    /// Distant opaque surfaces for reflections wider than a pixel, plus half-res mirrors.
    bank: Option<WaterBank>,
    /// From the first dive on.
    wet: Option<depths::Wet>,
    /// From the first cloud in the water on.
    gathered: Option<murk::Gathered>,
    /// Allocated only when somebody asks for motion, normal and base colour + roughness.
    gbuffer: Option<Gbuffer>,
    /// From the first frame on that has rays.
    shelter: Option<shelter::Kept>,
}
impl Screen {
    fn water_maps(&mut self, device: &Device, at: &Layouts, settings: &Settings, visible: bool) {
        if settings.picture.water.look != WaterLook::Full {
            if self.bank.is_some() {
                self.set_bank(device, at, false);
            }
            return;
        }
        if visible && self.bank.is_none() {
            self.set_bank(device, at, true);
        }
        let Some(bank) = &mut self.bank else { return };
        // Keep the maps when the camera looks away, but release them when switched off.
        if !settings.picture.water.half_mirrors || settings.quality < 2 || settings.view != 0 {
            bank.half = None;
        } else if visible && bank.half.is_none() {
            let size = self.size.map(|n| n.div_ceil(2));
            bank.half = HalfMirrors::new(device, at, &self.opaque, &bank.bank, size);
        }
    }

    /// Water reads two pictures through the same texture slot. Suspended
    /// bubbles and silt take the half-size level. The reflected shore starts
    /// at quarter size and gets all the coarser levels to itself.
    fn set_bank(&mut self, device: &Device, at: &Layouts, reflect: bool) {
        let [view, z] = [&self.opaque.view, &self.opaque.z];
        self.bank = if reflect {
            let size = self.size.map(|n| n.div_ceil(2));
            let levels = (size[0].max(size[1]).ilog2() + 1).min(9);
            let bank = Filtered::new(device, &at.cloud_filter, size, levels, "Water and shore");
            self.clouds = bank.level(0).clone();
            Some(WaterBank {
                water_full: at.seen_by_water(device, [view, z, &bank.view], &self.no_water_half),
                bank,
                half: None,
            })
        } else {
            self.clouds = murk::Murk::picture(device, self.size);
            None
        };
        // All other passes can only read the cloud level, including the one
        // writing the shore. Clear it even when the old one was empty.
        self.water_plain = at.seen_by_water(device, [view, z, &self.clouds], &self.no_water_half);
        self.opaque.group = at.seen(device, [view, z, &self.clouds]);
        self.clear = false;
    }
    fn new(device: &Device, at: &Layouts, size: [u32; 2]) -> Self {
        let copy = TextureUsages::COPY_SRC | TextureUsages::COPY_DST;
        let clouds = murk::Murk::picture(device, size);
        let no_clouds = murk::Murk::picture(device, [1, 1]);
        let no_water_half = make::buffer(
            device,
            "Empty half water reflections",
            16,
            BufferUsages::STORAGE,
        );
        let veils = thrown::Thrown::picture(device, size);
        let opaque = Layer::new(device, at, size, copy, &clouds);
        let usage = copy | TextureUsages::STORAGE_BINDING;
        let resolved = Layer::new(device, at, size, usage, &no_clouds);
        Self {
            billows: None,
            size,
            covered: Coverage::new(device, &at.covered, size),
            water_plain: at.seen_by_water(
                device,
                [&opaque.view, &opaque.z, &clouds],
                &no_water_half,
            ),
            veiled: at.seen(device, [&opaque.view, &resolved.z, &veils]),
            veils,
            opaque,
            resolved,
            clouds,
            clear: false,
            no_clouds,
            no_water_half,
            bank: None,
            wet: None,
            gathered: None,
            gbuffer: None,
            shelter: None,
        }
    }
}

/// Water GPU resources created lazily when water rendering is enabled and
/// released when `WaterLook::Off` is selected so off costs zero water VRAM.
struct WaterGpu {
    wakes: wakes::Wakes,
    churns: churn::Churns,
    sheets: sheets::Sheets,
    swells: swells::Swells,
    depths: depths::Depths,
    murk: murk::Murk,
}

impl WaterGpu {
    fn new(device: &Device, layouts: &Layouts, uniform: &Buffer, tables: &Tables) -> Self {
        let wakes = wakes::Wakes::new(device);
        let churns = churn::Churns::new(device);
        let sheets = sheets::Sheets::new(device);
        let swells = swells::Swells::new(device);
        let depths = depths::Depths::new(
            device,
            &layouts.chart,
            uniform,
            [
                &wakes.view(),
                &churns.view(),
                &swells.view(),
                tables.view(Slot::Noise),
            ],
            &tables.repeat,
        );
        Self {
            wakes,
            churns,
            sheets,
            swells,
            depths,
            murk: murk::Murk::new(device, &layouts.murk[1]),
        }
    }
    fn views(&self) -> [(Slot, TextureView); 6] {
        let [chart, net] = self.depths.views();
        [
            (Slot::Wakes, self.wakes.view()),
            (Slot::Chart, chart),
            (Slot::Net, net),
            (Slot::Churns, self.churns.view()),
            (Slot::Sheets, self.sheets.view()),
            (Slot::Swells, self.swells.view()),
        ]
    }
}

/// Tiny 1×1×1 placeholder 2D-array views bound when water rendering is off.
fn dry_water_views(device: &Device) -> [(Slot, TextureView); 6] {
    use TextureFormat::{R16Float, Rg16Float, Rgba16Float};
    [
        (Slot::Wakes, "Dry wakes", Rgba16Float),
        (Slot::Chart, "Dry chart", Rgba16Float),
        (Slot::Net, "Dry sunlight net", R16Float),
        (Slot::Churns, "Dry churns", Rgba16Float),
        (Slot::Sheets, "Dry foam", Rgba16Float),
        (Slot::Swells, "Dry swells", Rg16Float),
    ]
    .map(|(slot, label, format)| {
        let usage = TextureUsages::TEXTURE_BINDING;
        let texture = make::layered(device, label, [1; 3], format, usage);
        (slot, make::array_view(&texture))
    })
}

/// Material shader handed to [`oxel_path::Bounce::combined`] for ground and actor hits.
const BOUNCE_SHADER: &str = concat!(
    include_str!("../shaders/bounce.wgsl"),
    include_str!("../shaders/ray_ground.wgsl"),
);

/// Whether the diffuse bounce reuses earlier pictures, filters its light and traces at half
/// the size, for each of its [`Bounces`].
const BOUNCES: [[bool; 3]; 4] = [
    [true, true, false],
    [true, true, true],
    [true, false, false],
    [false, false, false],
];
type Bounces = [oxel_path::Compiled; BOUNCES.len()];

fn compile_bounce(gpu: &Gpu, [reused, filtered, half]: [bool; 3]) -> oxel_path::Compiled {
    oxel_path::Bounce::compile_combined_mode_with(
        &gpu.device,
        BOUNCE_SHADER,
        reused,
        filtered,
        true,
        half,
        |device, label, source| gpu::shader(device, label, &[source]),
        Gpu::render_pipeline,
    )
}

/// What a thread made, or its panic.
fn join<T>(thread: std::thread::ScopedJoinHandle<'_, T>) -> T {
    thread
        .join()
        .unwrap_or_else(|panic| std::panic::resume_unwind(panic))
}

const OCCLUSION_BINS: &str = include_str!("../shaders/occlusion_floor.wgsl");

/// Compile something beside others, unless the window has closed.
fn aside<T>(gpu: &Gpu, make: impl FnOnce() -> Result<T>) -> Result<T> {
    gpu.compiling.one(|| {
        gpu.loading()?;
        make()
    })
}

/// What a renderer needs from the first picture with rays on, whatever its look.
type Traced = (rays::Rays, shelter::Shelter, Bounces);
/// So many of them compile side by side.
const TRACED: u32 = 2 + BOUNCES.len() as u32;
fn traced(gpu: &Gpu, at: &Layouts) -> Result<Traced> {
    gpu.compiling.expect(TRACED);
    std::thread::scope(|s| {
        let bounces =
            BOUNCES.map(|mode| s.spawn(move || aside(gpu, || Ok(compile_bounce(gpu, mode)))));
        let shelter = s.spawn(|| aside(gpu, || Ok(shelter::Shelter::new(gpu, at))));
        let rays = aside(gpu, || rays::Rays::new(gpu).context("a card without rays"));
        let [a, b, c, d] = bounces.map(join);
        Ok((rays?, join(shelter)?, [a?, b?, c?, d?]))
    })
}

/// Immutable renderer layouts captured on the render thread so a background
/// thread can compile a look and its ray pipelines without holding [`Renderer`].
pub struct Draft {
    layouts: Layouts,
    format: TextureFormat,
    support: TextureView,
    had_rays: bool,
}

/// Pre-compiled style, shelter, ray scene and diffuse-bounce pipelines ready to
/// swap into [`Renderer::apply_prepared`] without stalling a frame.
pub struct Prepared {
    style: Style,
    rays: bool,
    layouts: Layouts,
    pipelines: Pipelines,
    packs: TextureView,
    prelude: String,
    support: TextureView,
    /// Only for a renderer that had no rays.
    traced: Option<Traced>,
    mirrors: Option<mirrors::Mirrors>,
}

impl Draft {
    /// Compile the renderer's style pipelines and, when `rays` is true, all that rays need
    /// beside them, on the calling thread and others.
    pub fn prepare(self, gpu: &Gpu, style: Style, rays: bool) -> Result<Prepared> {
        let rays = rays && gpu.rays;
        let packs = pack::texture(gpu, &style.maps)?;
        let mut layouts = self.layouts;
        layouts.scene = scene_layout(gpu, rays);
        let at = &layouts;
        let (pipelines, mirrors, traced) = std::thread::scope(|s| {
            let mirrors = rays.then(|| {
                gpu.compiling.expect(1);
                let make = || mirrors::Mirrors::new(gpu, &style, &at.scene, &at.ground);
                s.spawn(move || aside(gpu, make))
            });
            let traced = (rays && !self.had_rays).then(|| s.spawn(|| traced(gpu, at)));
            #[cfg(feature = "dlss")]
            if let Some(runtime) = gpu.dlss.as_deref().filter(|_| rays) {
                gpu.compiling.expect(1);
                // The first camera tries again and tells why it fails.
                s.spawn(move || aside(gpu, || runtime.guides(gpu).map(drop)).ok());
            }
            (
                compile(gpu, &style, rays, at, self.format),
                mirrors.map(join).transpose(),
                traced.map(join).transpose(),
            )
        });
        Ok(Prepared {
            pipelines: pipelines?,
            mirrors: mirrors?,
            traced: traced?,
            packs,
            prelude: style.actor_prelude(gpu, rays),
            style,
            rays,
            layouts,
            support: self.support,
        })
    }
}

impl Layouts {
    fn kit<'a>(
        &'a self,
        gpu: &'a Gpu,
        prelude: &'a str,
        support: &'a TextureView,
        rays: bool,
    ) -> Kit<'a> {
        Kit {
            gpu,
            prelude,
            scene: &self.scene,
            cascade: &self.cascade,
            support,
            rays,
        }
    }
}

impl Prepared {
    /// Kit matching this prepared style so actors can compile alongside it off-thread.
    pub fn kit<'a>(&'a self, gpu: &'a Gpu) -> Kit<'a> {
        self.layouts
            .kit(gpu, &self.prelude, &self.support, self.rays)
    }

    pub fn rays(&self) -> bool {
        self.rays
    }
}

pub struct Renderer {
    format: TextureFormat,
    /// The frame, and behind it the [`Picture`].
    uniform: Buffer,
    shown: picture::Shown,
    layouts: Layouts,
    tables: Tables,
    shadows: Shadows,
    /// All that light needs, with everything in the way of rays and with nothing. Each pass
    /// that has the first takes time for each thing in it.
    lit: BindGroup,
    plain: BindGroup,
    style: Style,
    prelude: String,
    survey: Survey,
    standing: irradiance::Standing,
    /// The light of a sky that somebody has it follow.
    moving: Option<skylight::Moving>,
    falls: falls::Falls,
    weathered: weathered::Weathered,
    deck: Option<deck::Deck>,
    cloud_reproj: deck::reproject::Pipelines,
    cloud_cells: deck::cells::Detail,
    mirror: Option<deck::mirror::Mirror>,
    cloud_mix: deck::MixPipelines,
    sky_sum: deck::mirror::Sum,
    shroud: shroud::Shroud,
    pipelines: Pipelines,
    debug: RenderPipeline,
    screen: Screen,
    prev_camera: Option<PrevCamera>,
    temporal: oxel_path::upscale::Temporal,
    #[cfg(feature = "dlss")]
    reconstruction: dlss::Reconstruction,
    phase: u32,
    targets_ready: bool,
    track_view: TextureView,
    ground: ground::Ground,
    history: Option<ground::History>,
    rays: Option<rays::Rays>,
    bounce: Option<oxel_path::Bounce>,
    bounces: Option<Bounces>,
    /// Deferred glossy/glazing reflections in compute when rays are on.
    mirrors: Option<mirrors::Mirrors>,
    /// Since its shaders follow rays.
    shelter: Option<shelter::Shelter>,
    /// Where the first occluder was in the last frame.
    carrier: Option<Occluder>,
    bodies: bodies::Bodies,
    thrown: thrown::Thrown,
    haze: haze::Haze,
    prints: prints::Prints,
    /// Since somebody asked for it, and whether frames wait for it.
    afar: Option<(afar::Afar, bool)>,
    water: Option<WaterGpu>,
    dry_water: [(Slot, TextureView); 6],
    /// Fetch-limited wind waves and drifting gust field from the active simulation.
    sea_state: Option<(WindSea, Flow)>,
    flames: flames::Flames,
    lights: Vec<Light>,
    planet: globe::Planet,
    port: depths::Port,
    under_pipelines: crowd_floor::UnderPipelines,
    under: Option<crowd_floor::Under>,
    /// Replace it with [`Meter::start`] to measure each pass.
    pub meter: Meter,
    visibility: Visibility,
    totals: Option<occlusion::Counters>,
    occlusion: Option<[occlusion::Pipelines; 2]>,
    pyramid: Option<occlusion::Pyramid>,
    /// Cloud and snow cover for the current light, even when only snow is present.
    over: deck::Over,
}

/// Compile a style, returning its first WGSL error instead of panicking.
fn compile(
    gpu: &Gpu,
    style: &Style,
    rays: bool,
    at: &Layouts,
    format: TextureFormat,
) -> Result<Pipelines> {
    let mut source = style.source(rays);
    if gpu
        .device
        .features()
        .contains(Features::SHADER_EARLY_DEPTH_TEST)
    {
        // It promises to write nothing nearer than its triangles. So what lies behind
        // others is still thrown away before it is shaded.
        for printed in [
            "@fragment fn land_printed_fs",
            "@fragment fn land_printed_gbuf_fs",
        ] {
            source = source.replace(printed, &format!("@early_depth_test(less_equal) {printed}"));
        }
    }
    let module = checked(gpu, &style.name, || {
        shader(&gpu.device, &style.name, &[&source])
    })?;
    Pipelines::new(gpu, &style.name, &module, at, format, rays)
}

impl Renderer {
    /// Latest complete GPU counters when using indirect draws.
    pub fn counts(&self) -> Visibility {
        self.totals
            .as_ref()
            .and_then(|c| c.counts())
            .unwrap_or(self.visibility)
    }

    /// `access` is the baked ambient occluder volume of the project's
    /// vehicle, see [`Actors::occluders`].
    pub fn new(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        style: Style,
        sun: Sun,
        access: Option<&[u8]>,
    ) -> Result<Self> {
        Self::with_actors(gpu, size, format, style, sun, access, |_| Ok(()))
            .map(|(renderer, ())| renderer)
    }

    /// Make the actors' pipelines beside those of the ground. Both use exactly
    /// the same layouts, support texture and style, all ready before either batch.
    pub fn with_actors<A>(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        style: Style,
        sun: Sun,
        access: Option<&[u8]>,
        actors: impl FnOnce(&Kit<'_>) -> Result<A>,
    ) -> Result<(Self, A)> {
        let access = (access, haze::DETAIL);
        Self::build(gpu, size, format, style, sun, access, actors)
    }
    fn build<A>(
        gpu: &Gpu,
        size: [u32; 2],
        format: TextureFormat,
        style: Style,
        sun: Sun,
        (access, detail): (Option<&[u8]>, haze::Detail),
        actors: impl FnOnce(&Kit<'_>) -> Result<A>,
    ) -> Result<(Self, A)> {
        let device = &gpu.device;
        let shown = picture::Shown::new();
        let uniform = make::buffer(
            device,
            "Frame parameters",
            (size_of::<Frame>() + shown.bytes().len()) as u64,
            BufferUsages::UNIFORM | BufferUsages::COPY_DST,
        );
        gpu.queue
            .write_buffer(&uniform, size_of::<Frame>() as u64, shown.bytes());
        let flat = TextureViewDimension::D2;
        let land = texture_entry(0, TextureSampleType::Depth, flat);
        let seen = [
            texture_entry(0, FLOAT, flat),
            texture_entry(1, TextureSampleType::Depth, flat),
            sampler_entry(2, SamplerBindingType::Filtering),
            texture_entry(3, FLOAT, flat),
        ]
        .map(|entry| seen_by(ShaderStages::VERTEX_FRAGMENT, entry));
        let half = make::buffer_entry(4, ShaderStages::FRAGMENT, make::READ);
        let layouts = Layouts {
            scene: scene_layout(gpu, false),
            frame: deck::reproject::frame_layout(device),
            cloud_cells: deck::cells::layout(device),
            cloud_filter: deck::mirror::layout(device),
            cascade: cascade_layout(device),
            behind: make::layout(device, "Image and depth behind", &seen),
            water_behind: make::layout(
                device,
                "Image, depth and half reflections behind water",
                &[&seen[..], &[half]].concat(),
            ),
            covered: Coverage::layout(device),
            debug: Gbuffer::debug_layout(device),
            air: bodies::layout(device),
            dark: bodies::dark_layout(device),
            chart: depths::layout(device),
            prints: depths::prints_layout(device),
            murk: murk::layouts(device),
            haze: haze::Layouts::new(device),
            cloud_march: deck::reproject::march_layout(device),
            cloud_land: make::layout(device, "Land depth for clouds", &[land]),
            ground: ground::layout(device),
            past: ground::history_layout(device, false),
            save: ground::history_layout(device, true),
            smooth: make::smooth(device, MipmapFilterMode::Linear),
        };
        let survey = Survey::new(sun);
        let standing = irradiance::Standing::new(gpu, &survey);
        let prints = prints::Prints::new(device);
        let haze = haze::Haze::new(device, &layouts.haze, &uniform, detail);
        let weathered = weathered::Weathered::new(device);
        let dry_water = dry_water_views(device);
        let [shapes, veils, tracks] = prints.views();
        let mut tables = Tables::new(
            device,
            &uniform,
            [
                (Slot::Packs, pack::texture(gpu, &style.maps)?),
                (Slot::Reflectance, reflectance::table(gpu)),
                (Slot::Sky, daylight::table(gpu, &survey)),
                (Slot::Access, access::table(gpu, access)?),
                (Slot::Irradiance, standing.view()),
                (Slot::Noise, noise::table(gpu)),
                (Slot::Imprints, shapes),
                (Slot::Veils, veils),
                (Slot::Tracks, tracks),
                (Slot::Haze, haze.shade().clone()),
                (Slot::Weather, weathered.view()),
                (Slot::Marks, marks::upload(gpu, &[])),
                (Slot::Afar, afar::nothing(device)),
            ],
        );
        tables.extend(dry_water.clone());
        let shadows = Shadows::new(device, &mut tables, &layouts.cascade);
        let debug_shader = include_str!("../shaders/debug.wgsl");
        let debug = Pipeline {
            label: "G-buffer debug",
            shader: &shader(device, "G-buffer debug", &[debug_shader]),
            layouts: &[Some(&layouts.debug)],
            buffers: &[],
            vertex: "debug_vs",
            fragment: Some(if format.is_srgb() {
                "debug_linear_fs"
            } else {
                "debug_gamma_fs"
            }),
            format,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        }
        .create(device);
        let plain = tables.group(device, &layouts.scene, None, None);
        let heights = [frame::TRACK_SIZE; 2];
        let track_format = TextureFormat::Rg32Float;
        let track_view = make::target_view(device, "Drawn ground heights", heights, track_format);
        let prelude = style.prelude(false);
        gpu.compiling.expect(2);
        // Everything that the first clouds, draws, resizes, resets and switches need compiles
        // beside the terrain, so that no picture waits for it.
        let (pipelines, clouds, support, actors) = std::thread::scope(|scope| {
            let terrain = scope.spawn(|| compile(gpu, &style, false, &layouts, format));
            let clouds = scope.spawn(|| {
                gpu.compiling.one(|| {
                    (
                        deck::reproject::Pipelines::new(device, &uniform, &layouts.frame),
                        deck::cells::group(gpu, &layouts.cloud_cells),
                        deck::MixPipelines::new(device),
                        deck::mirror::Sum::new(device, &layouts.frame),
                    )
                })
            });
            let support = scope.spawn(|| {
                gpu.compiling.one(|| {
                    let occlusion = gpu.indirect().then(|| {
                        [1, SAMPLES].map(|n| occlusion::Pipelines::new(device, n, OCCLUSION_BINS))
                    });
                    let under =
                        crowd_floor::UnderPipelines::new(device, &layouts.cascade, &layouts.ground);
                    let temporal = oxel_path::upscale::Temporal::with_builder(
                        device,
                        |d, label, source| shader(d, label, &[source]),
                        Gpu::compute_pipeline,
                    );
                    (occlusion, under, temporal)
                })
            });
            let cast = actors(&layouts.kit(gpu, &prelude, &track_view, false));
            (join(terrain), join(clouds), join(support), cast)
        });
        let (cloud_reproj, cloud_cells, cloud_mix, sky_sum) = clouds;
        let (occlusion, under_pipelines, temporal) = support;
        let renderer = Self {
            format,
            lit: plain.clone(),
            plain,
            pipelines: pipelines?,
            prelude,
            screen: Screen::new(device, &layouts, size.map(|s| s.max(1))),
            uniform,
            shown,
            tables,
            shadows,
            style,
            survey,
            standing,
            moving: None,
            falls: Default::default(),
            weathered,
            deck: None,
            cloud_reproj,
            cloud_cells,
            mirror: None,
            cloud_mix,
            sky_sum,
            shroud: shroud::Shroud::new(),
            debug,
            ground: ground::Ground::new(gpu, &layouts.ground),
            history: None,
            rays: None,
            bounce: None,
            bounces: None,
            mirrors: None,
            shelter: None,
            carrier: None,
            layouts,
            prev_camera: None,
            temporal,
            #[cfg(feature = "dlss")]
            reconstruction: dlss::Reconstruction::default(),
            phase: 0,
            targets_ready: false,
            track_view,
            bodies: bodies::Bodies::new(device),
            thrown: thrown::Thrown::new(device),
            haze,
            prints,
            afar: None,
            water: None,
            dry_water,
            sea_state: None,
            flames: flames::Flames::new(device),
            lights: vec![],
            planet: globe::Planet::new(device),
            port: Default::default(),
            under_pipelines,
            under: None,
            meter: Meter::default(),
            visibility: Visibility::default(),
            totals: None,
            occlusion,
            pyramid: None,
            over: Default::default(),
        };
        Ok((renderer, actors?))
    }

    pub fn style(&self) -> &Style {
        &self.style
    }
    /// The free parameters of the current style, applied on the next frame.
    pub fn tuning(&mut self) -> &mut [[f32; 4]; 8] {
        &mut self.style.tuning
    }
    /// Swap the look. Keeps the current one, whole, when any part of the new
    /// one is refused.
    pub fn set_style(&mut self, gpu: &Gpu, style: Style, actors: &mut dyn Actors) -> Result<()> {
        self.restyle(gpu, style, self.follows_rays(), actors)
    }
    /// Have shaders that follow rays, on a card that does. The first frame with
    /// [`Settings::rays`] calls it, but the driver may take 20 s for them unless it has
    /// compiled the same before. So a window may first do that on a thread, with another
    /// renderer and actors.
    pub fn follow_rays(&mut self, gpu: &Gpu, actors: &mut dyn Actors) -> Result<()> {
        if !gpu.rays || self.follows_rays() {
            return Ok(());
        }
        self.restyle(gpu, self.style.clone(), true, actors)
    }
    pub fn follows_rays(&self) -> bool {
        self.rays.is_some()
    }
    /// True only while this camera is using NVIDIA Ray Reconstruction.
    pub fn reconstructs_rays(&self) -> bool {
        #[cfg(feature = "dlss")]
        return self.reconstruction.camera().is_some();
        #[cfg(not(feature = "dlss"))]
        false
    }
    /// Capture the immutable layouts needed to compile a look on a background thread.
    pub fn draft(&self) -> Draft {
        Draft {
            layouts: self.layouts.clone(),
            format: self.format,
            support: self.track_view.clone(),
            had_rays: self.follows_rays(),
        }
    }
    /// Swap in pipelines compiled off-thread by [`Draft::prepare`] without
    /// recompiling shaders on the render thread. Callers must also update actors
    /// (for example via `follow_style`) to match the prepared kit.
    pub fn apply_prepared(&mut self, gpu: &Gpu, prepared: Prepared) {
        let rays = prepared.rays;
        let change = rays != self.follows_rays();
        self.layouts = prepared.layouts;
        self.pipelines = prepared.pipelines;
        self.mirrors = prepared.mirrors;
        self.prelude = prepared.prelude;
        self.style = prepared.style;
        self.screen.shelter = None;
        self.bounce = None;
        self.start_over();
        if change {
            if !rays && !self.shadows.crowns.is_empty() {
                self.shadows.trace(&gpu.device, &mut self.tables, false);
            }
            // Rays may have been on when the draft was made, and off since.
            let made = prepared.traced.filter(|_| rays);
            let made = made.or_else(|| rays.then(|| traced(gpu, &self.layouts).ok()).flatten());
            (self.rays, self.shelter, self.bounces) = made
                .map_or((None, None, None), |(rays, shelter, bounces)| {
                    (Some(rays), Some(shelter), Some(bounces))
                });
            self.carrier = None;
            self.bodies.forget_rays();
        } else if let Some(rays) = &mut self.rays {
            rays.forget();
        }
        self.tables.put(Slot::Packs, prepared.packs);
        self.bind(gpu);
    }
    /// What earlier pictures found does not count any more.
    fn start_over(&mut self) {
        self.temporal.reset();
        self.phase = 0;
        if let Some(clouds) = &mut self.screen.billows {
            clouds.history.invalidate();
        }
    }
    fn restyle(
        &mut self,
        gpu: &Gpu,
        style: Style,
        rays: bool,
        actors: &mut dyn Actors,
    ) -> Result<()> {
        let prepared = self.draft().prepare(gpu, style, rays)?;
        actors.restyle(&prepared.kit(gpu))?;
        self.apply_prepared(gpu, prepared);
        Ok(())
    }
    /// Move the sun. Takes tens of milliseconds, so not every frame.
    pub fn set_sun(&mut self, gpu: &Gpu, sun: Sun) {
        self.temporal.reset();
        if let Some(bounce) = &mut self.bounce {
            bounce.forget();
        }
        self.phase = 0;
        self.survey = Survey::new(sun);
        if self.moving.is_none() {
            self.relight(gpu);
        }
    }
    /// What lies on the asphalt of this map, instead of what lay on that of the last one.
    pub fn mark(&mut self, gpu: &Gpu, marks: &[Mark]) {
        self.tables.put(Slot::Marks, marks::upload(gpu, marks));
        self.bind(gpu);
    }
    /// Show the looks of far land as finely as the picture can. With `wait` a frame waits for
    /// all of them, so that each run gives the same pictures.
    pub fn sharpen(&mut self, gpu: &Gpu, wait: bool) -> Result<()> {
        if let Some((_, waits)) = &mut self.afar {
            *waits = wait;
            return Ok(());
        }
        let afar = afar::Afar::new(&gpu.device)?;
        self.tables.put(Slot::Afar, afar.view());
        self.afar = Some((afar, wait));
        self.bind(gpu);
        Ok(())
    }
    /// Hand changed tables to the shaders.
    fn bind(&mut self, gpu: &Gpu) {
        let group = |way, sky| {
            self.tables
                .group(&gpu.device, &self.layouts.scene, way, sky)
        };
        let shadow = self.rays.as_ref().map(|r| r.shading(false));
        if let Some(mirror) = &mut self.mirror {
            mirror.source = group(shadow, None);
        }
        let sky = self.mirror.as_ref().map(|m| &m.image.view);
        self.plain = group(shadow, sky);
        self.lit = self
            .rays
            .as_ref()
            .map_or_else(|| self.plain.clone(), |r| group(Some(r.shading(true)), sky));
    }
    fn relight(&mut self, gpu: &Gpu) {
        self.standing = irradiance::Standing::new(gpu, &self.survey);
        self.tables.extend([
            (Slot::Sky, daylight::table(gpu, &self.survey)),
            (Slot::Irradiance, self.standing.view()),
        ]);
        self.bind(gpu);
    }
    /// Take the clouds over the land before each frame, and the light of a sun that
    /// moves on, or without a [`Day`] again that of the last [`Self::set_sun`]. It is
    /// cheap. The first light of a sky takes some tenths of a second on a thread, and
    /// the old one stays until then. With `wait` it is there at once, so that each run
    /// gives the same pictures.
    pub fn follow(&mut self, gpu: &Gpu, sky: Option<&Skylight>, wait: bool) {
        self.follow_clouds(gpu, sky, wait, true);
    }
    /// Like [`Self::follow`], but keep the moving daylight even when clouds are switched off.
    pub fn follow_clouds(&mut self, gpu: &Gpu, sky: Option<&Skylight>, wait: bool, enabled: bool) {
        let day = sky.and_then(|s| s.day);
        if day.is_none() && self.moving.take().is_some_and(|m| m.light.is_some()) {
            self.relight(gpu);
        }
        self.over = deck::Over::none(sky.map_or(0., |s| s.snow));
        if (!enabled || sky.is_none()) && self.deck.take().is_some() {
            self.shroud = shroud::Shroud::new();
            for slot in [Slot::Clouds, Slot::Fields, Slot::Shroud] {
                self.tables.take(slot);
            }
            self.cloud_cells
                .bind(&gpu.device, &self.layouts.cloud_cells, None);
            self.mirror = None;
            self.screen.billows = None;
            self.bind(gpu);
        }
        let Some(sky) = sky else { return };
        let mut new = false;
        if enabled {
            new = self.deck.is_none();
            let deck = self
                .deck
                .get_or_insert_with(|| deck::Deck::new(gpu, self.cloud_mix.clone()));
            if deck.select(gpu, &sky.look) || new {
                let [air, rain, fields] = deck.views();
                self.cloud_cells
                    .bind(&gpu.device, &self.layouts.cloud_cells, Some(&rain));
                self.tables
                    .extend([(Slot::Clouds, air), (Slot::Fields, fields)]);
                self.mirror.get_or_insert_with(|| {
                    deck::mirror::Mirror::new(
                        &gpu.device,
                        &self.layouts.cloud_filter,
                        self.plain.clone(),
                        &self.sky_sum,
                    )
                });
                if let Some(clouds) = &mut self.screen.billows {
                    clouds.history.invalidate();
                }
                new = true;
            }
            if let Some(view) = self
                .shroud
                .follow(gpu, sky.shroud.as_ref(), sky.look.cirrus)
            {
                self.tables.put(Slot::Shroud, view);
                new = true;
            }
            let sun = day.map_or(self.survey.sun.as_dvec3().to_array(), |d| d.sun);
            deck.update(gpu, sky, sun, wait);
            let open = deck.lit_around(&sky.clouds, sky.eye);
            deck.over.shade = 1. - open;
            self.over = deck.over;
        }
        self.standing.over(gpu, sky.snow);
        if let Some(day) = day {
            let moving = self
                .moving
                .get_or_insert_with(|| skylight::Moving::new(gpu, &day));
            let dark = moving.light.is_none();
            moving.update(gpu, &day, self.over, sky.time, wait);
            if dark && moving.light.is_some() {
                let [sky, irradiance] = moving.views();
                self.tables
                    .extend([(Slot::Sky, sky), (Slot::Irradiance, irradiance)]);
                new = true;
            }
        }
        if new {
            self.bind(gpu);
        }
    }
    /// Share of the sunlight that gets past the clouds of the last [`Self::follow`] to a
    /// place, as it is in the picture.
    pub fn sunlit(&self, clouds: &Clouds, at: oxel_ground::Location) -> f64 {
        self.deck.as_ref().map_or(1., |deck| deck.lit(clouds, at))
    }
    /// Bring the ground to the moment of its weather that the next frame shows, see
    /// `Domain::lately` and `Stream::lately`. Without that it stays as the mesh has it.
    pub fn weather(&mut self, gpu: &Gpu, lately: &Lately) {
        self.weathered.follow(gpu, lately);
    }
    /// Share the simulation's fetch-limited wind waves and drifting gust field with the
    /// renderer so water geometry, ripples, lee, and cat's paws match what lifts boats.
    pub fn wind_sea(&mut self, sea: &WindSea, flow: Flow) {
        self.sea_state = Some((sea.clone(), flow));
    }
    /// Hand this to a new actor's `restyle` before the first draw.
    pub fn kit<'a>(&'a self, gpu: &'a Gpu) -> Kit<'a> {
        let rays = self.follows_rays();
        self.layouts.kit(gpu, &self.prelude, &self.track_view, rays)
    }
    /// Upload everything again. Another world does this by itself.
    pub fn reset(&mut self) {
        self.pyramid = None;
        self.totals = None;
        self.ground.reset();
        self.history = None;
        self.start_over();
        self.prev_camera = None;
        self.targets_ready = false;
        self.bodies.reset();
        self.planet.reset();
        self.prints.invalidate();
        if let Some(under) = &mut self.under {
            under.reset();
        }
    }
    /// Motion, depth, normal and base colour + roughness targets from the last frame
    /// when `Settings::targets` or a geometry debug view was active.
    /// Motion and depth follow the nearest dominant surface, including reflective glass.
    /// Normal and base colour describe the opaque surface behind it.
    /// Normal.w holds previous reverse depth (zero when unknown) for
    /// raster and filtered draws. Raw bounce draws reserve it for weight.
    pub fn targets(&self) -> Option<Snapshot<'_>> {
        if !self.targets_ready {
            return None;
        }
        let g = self.screen.gbuffer.as_ref()?;
        Some(Snapshot {
            motion: &g.motion,
            depth: &self.screen.resolved.depth,
            normal: &g.normal,
            albedo: &g.albedo,
        })
    }

    fn air(&self, gpu: &Gpu) -> BindGroup {
        let [parcels, shapes, layers, prev_parcels] = self.bodies.buffers();
        let [drops, sheets] = self.thrown.buffers();
        let (light, sampler) = self.haze.light();
        group(
            &gpu.device,
            &self.layouts.air,
            &[
                parcels.as_entire_binding(),
                shapes.as_entire_binding(),
                BindingResource::TextureView(light),
                BindingResource::Sampler(sampler),
                layers.as_entire_binding(),
                drops.as_entire_binding(),
                sheets.as_entire_binding(),
                prev_parcels.as_entire_binding(),
            ],
        )
    }
    /// Record a frame for `output`, which has the size of the lens. A window
    /// without any area draws nothing. With DLSS Ray Reconstruction, commands
    /// up to and including reconstruction are submitted here. Submit the
    /// remaining encoder as usual for the lens and any later overlays.
    pub fn draw(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        output: &TextureView,
        mut s: Scene<'_>,
        actors: &mut dyn Actors,
    ) -> MeshUpload {
        if s.lens.size.contains(&0) {
            return MeshUpload::default();
        }
        // Turning off ray tracing also turns off its reconstruction. Keep
        // full resolution while the window is still preparing ray pipelines.
        let mode = s.settings.picture.upscale;
        if !s.settings.rays && mode.portable() != mode {
            s.settings.picture.upscale = Upscale::Off;
        }
        let mode = s.settings.picture.upscale;
        let dip = self.dip(&s);
        self.meter.lap("dip");
        #[cfg(feature = "dlss")]
        let camera = self
            .reconstruction
            .prepare(gpu, &s.settings, s.lens.size, dip.above);
        if mode == Upscale::Off || s.settings.view != 0 {
            if self.temporal.reset() && !s.settings.wants_targets() {
                self.screen.gbuffer = None;
            }
            self.phase = 0;
            return self.draw_scene(gpu, cmd, output, s, dip, actors);
        }

        let mut lens = s.lens.clone();
        let settings = &mut s.settings;
        settings.output_size = Some(lens.size);
        lens.size = mode.size(lens.size);
        settings.targets = true;
        #[cfg(feature = "dlss")]
        let camera = camera.filter(|camera| {
            // Under water the resolve that takes over keeps the size.
            lens.size = camera.size();
            dip.above
        });
        #[cfg(feature = "dlss")]
        if camera.is_some() {
            // Feed unfiltered samples to RR. The native temporal filter and
            // bounce history would denoise the same light a second time.
            settings.picture.reuse = false;
            settings.picture.filter = false;
            self.temporal.reset();
        }
        if settings.cut || self.screen.size != lens.size {
            self.phase = 0;
        }
        settings.jitter = oxel_path::upscale::jitter(self.phase);
        #[cfg(feature = "dlss")]
        if let Some(camera) = camera {
            settings.jitter = camera.jitter(self.phase);
        }
        self.phase = self.phase.wrapping_add(1);
        let s = Scene { lens: &lens, ..s };
        self.draw_scene(gpu, cmd, output, s, dip, actors)
    }

    /// The waves of the wind on the water of a picture.
    fn wind_waves<'a>(
        state: &'a Option<(WindSea, Flow)>,
        settings: &Settings,
    ) -> Option<Cow<'a, (WindSea, Flow)>> {
        if settings.picture.water.look == WaterLook::Off {
            return None;
        }
        if let Some(state) = state {
            return Some(Cow::Borrowed(state));
        }
        let w = settings.falling.wind;
        let speed = w[0].hypot(w[1]);
        let towards = if speed > 1e-4 { w[0].atan2(w[1]) } else { 0. };
        let sea = WindSea::new(speed, towards, 320., settings.gravity);
        let mut flow = Flow::default();
        if speed > 1e-4 {
            flow.set(oxel_ground::Wind {
                speed,
                towards,
                roughness: 0.003,
            });
            flow.pass(settings.time.max(0.));
        }
        Some(Cow::Owned((sea, flow)))
    }

    /// How the water lies over the lens.
    fn dip(&self, s: &Scene<'_>) -> Dip {
        let Some(wind_sea) = Self::wind_waves(&self.sea_state, &s.settings) else {
            return Dip::dry();
        };
        let (sea, flow) = &*wind_sea;
        let waves = Some((sea, flow, s.settings.time.max(0.)));
        let lag = s.settings.lag_s;
        Dip::new(s.lens, s.mesh, s.wakes, s.churns, s.swell, waves, lag)
    }

    fn draw_scene(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        output: &TextureView,
        mut s: Scene<'_>,
        dip: Dip,
        actors: &mut dyn Actors,
    ) -> MeshUpload {
        let lens = s.lens;
        if lens.size != self.screen.size {
            self.pyramid = None;
            self.screen = Screen::new(&gpu.device, &self.layouts, lens.size);
            self.bounce = None;
            self.prev_camera = None;
        }
        s.settings.rays &= gpu.rays;
        let traced = s.settings.rays;
        let path = oxel_path::Settings {
            samples: if traced && s.settings.view == 0 {
                s.settings.picture.bounce.min(256)
            } else {
                0
            },
            ..Default::default()
        };
        let wants_targets = s.settings.wants_targets();
        let reuse = path.samples == 1 && s.settings.picture.reuse;
        let half = s.settings.picture.half_bounce;
        if reuse
            && s.settings.picture.filter
            && !oxel_path::Filter::fits_mode(&gpu.device, lens.size, half)
        {
            s.settings.picture.filter = false;
        }
        let filter = reuse && s.settings.picture.filter;
        let reconstructs_rays = self.reconstructs_rays();
        // The reconstruction wants a ray of its own in each pixel.
        let mode = [reuse, filter, filter && half];
        let had = |b: &oxel_path::Bounce| [b.reuses(), b.filter().is_some(), b.half()];
        if path.samples == 0 || self.bounce.as_ref().is_some_and(|b| had(b) != mode) {
            self.bounce = None;
        }
        if !wants_targets {
            self.screen.gbuffer = None;
        }
        assert_eq!(
            lens.anchor, s.mesh.anchor,
            "camera and mesh must share a coordinate frame"
        );
        if traced != self.follows_rays() {
            // Before actors prepare, since new shaders take away what those have so far.
            self.restyle(gpu, self.style.clone(), traced, actors)
                .expect("a look that compiles with either lighting method");
        }
        if let Some(globe) = s.globe {
            self.pipelines
                .globe
                .visit(gpu, &self.layouts.scene, globe.wait);
        }
        actors.prepare(gpu, &s);
        // Only the dedicated sun-ray path consults four extra crown maps.
        let crown_maps = traced && path.samples == 0;
        if crown_maps == self.shadows.crowns.is_empty() {
            self.shadows
                .trace(&gpu.device, &mut self.tables, crown_maps);
            self.bind(gpu);
        }
        let reconstruct = s.settings.picture.upscale != Upscale::Off && s.settings.view == 0;
        let edges = reconstruct && !reconstructs_rays;
        if s.settings.view == 0
            && (edges || !wants_targets)
            && let Some(leaves) = actors.foliage()
        {
            if edges {
                leaves.filter_edges(lens.eye);
            } else {
                leaves.distant_light = true;
            }
        }
        self.meter.lap("actors");
        let over = self.over;
        let moving = self.moving.as_ref().and_then(|m| m.light);
        let mut light = moving.unwrap_or_else(|| daylight::conditions(&self.survey, over));
        let dims = falls::dims(&s.settings.falling);
        light.extinction += dims as f32;
        let look = &s.settings.picture.finish;
        let mut gains = exposure::gains(&light, (1. - over.shade) as f32, look);
        if let Some(globe) = &s.globe {
            gains = exposure::aloft(
                gains,
                &light,
                globe.sun,
                globe.radius,
                globe.share() as f32,
                globe.height,
                look,
            );
            light = globe.light(light);
        }
        let level = light.aloft * light.solar.y.max(0.);
        let falls = light.diffuse + light.direct * (light.solar.y.max(0.) * light.clear);
        let below = falls * deck::land(over.snow);
        let aloft = [light.aloft, light.above, light.above + level, below];
        let sun = light.sun;
        let mut frame = Frame::new(lens, light, gains, s.settings, self.style.tuning);
        let eye = lens.anchor.translated(lens.eye.as_dvec3().to_array());
        let time = s.settings.time.rem_euclid(3600.) as f32;
        let drawn = PrevCamera {
            anchor: lens.anchor,
            view_proj: lens.view_proj_f64,
            eye,
            forward: (lens.focus - lens.eye).as_dvec3().normalize_or_zero(),
            size: lens.size,
            time,
            seconds: s.settings.time,
            output: s.settings.output_size.unwrap_or(lens.size),
            sun,
            view: s.settings.view,
            planet: glam::Vec4::ZERO,
            has_globe: s.globe.is_some(),
            above: dip.above,
        };
        // Where the lens was, from the axes of this picture to the screen of the last one.
        let mut before = None;
        // A turn or a jump of the eye invalidates reprojection, but the
        // pressed grass still heals by the time between these pictures.
        let previous = self
            .prev_camera
            .as_ref()
            .filter(|p| !s.settings.cut && s.settings.time >= p.seconds);
        frame.previous_origin.w = previous.map_or(0., |p| (s.settings.time - p.seconds) as f32);
        if let Some(prev) = previous
            && prev.size == drawn.size
            && prev.output == drawn.output
        {
            let move_m = glam::DVec3::from_array(eye.relative_to(prev.eye)).length();
            let jump_m = 5.0_f64.max(0.5 * f64::from(lens.range));
            if move_m <= jump_m && prev.forward.dot(drawn.forward) >= 0.7 {
                let shift = glam::DVec3::from_array(lens.anchor.relative_to(prev.anchor));
                let seen = prev.view_proj * glam::DMat4::from_translation(shift);
                before = Some(seen);
                frame.prev_view_proj = seen.as_mat4();
                frame.prev_info =
                    glam::Vec4::new(1., prev.time, f32::from(u8::from(prev.has_globe)), 0.);
                frame.prev_planet = prev.planet;
                frame.previous_origin = (-shift.as_vec3()).extend(frame.previous_origin.w);
            }
        }
        let prev_camera_valid = before.is_some();
        actors.light(gpu, &s, &frame.light);
        self.meter.lap("light");
        let mut frame = frame.with_actors(lens.anchor, actors);
        let focus = lens.anchor.translated(lens.focus.as_dvec3().to_array());
        frame.imprint = self.prints.update(gpu, s.imprints, focus);
        if let Some((afar, wait)) = &mut self.afar {
            let shown = s.settings.picture.ground.sharp > 0.;
            afar.update(gpu, shown.then_some(s.mesh), eye, *wait);
            frame.afar = afar.describe(lens.anchor);
        }
        self.meter.lap("prints");
        let lag = s.settings.lag_s;
        let water_look = s.settings.picture.water.look;
        let water_on = water_look != WaterLook::Off;
        if water_on != self.water.is_some() {
            self.water = water_on
                .then(|| WaterGpu::new(&gpu.device, &self.layouts, &self.uniform, &self.tables));
            let views = match &self.water {
                Some(water) => water.views(),
                None => {
                    self.screen.wet = None;
                    self.screen.gathered = None;
                    self.port = Default::default();
                    self.dry_water.clone()
                }
            };
            self.tables.extend(views);
            self.shadows.groups = self
                .tables
                .cascade_groups(&gpu.device, &self.layouts.cascade);
            self.bounce = None;
            self.bind(gpu);
        }
        if let Some(water) = &mut self.water {
            frame.wakes = water.wakes.update(gpu, s.wakes, lens.anchor, lag);
            frame.churns = water.churns.update(gpu, s.churns, lens.anchor);
            frame.sheets = water.sheets.update(gpu, s.foam, lens.anchor, eye);
            frame.swells = water.swells.update(gpu, s.swell, lens.anchor, eye, lag);
            if let Some(waves) = Self::wind_waves(&self.sea_state, &s.settings) {
                // `s.settings.time` is that of the picture already. `clock.rs` has taken
                // `lag_s` off it.
                let time = s.settings.time.max(0.);
                wind_sea::describe(&mut frame, &waves.0, &waves.1, lens.anchor, time, lag);
            }
        }
        self.haze
            .upload(gpu, &self.layouts.haze, lens, s.particles, lag);
        self.bodies
            .upload(gpu, lens, sun, s.particles, lag, wants_targets);
        if water_on {
            self.thrown.upload(gpu, lens, sun, s.particles, lag);
        } else {
            self.thrown.clear();
        }
        self.flames.upload(gpu, s.flames, lens.anchor);
        if let Some(water) = &mut self.water {
            water.murk.upload(gpu, lens, s.particles, lag);
        }
        frame.fine.w = self.haze.presence();
        self.falls
            .go_on(&s.settings.falling, s.settings.gravity, s.settings.time);
        self.falls.describe(&mut frame, lens);
        frame.weather = self.weathered.block();
        frame.deck[7].z = over.snow as f32;
        if let Some(deck) = &self.deck {
            deck.describe(&mut frame, eye, aloft, dims);
        }
        self.shroud.describe(&mut frame);
        self.meter.lap("particles");
        let caustics = water_look != WaterLook::Simple;
        let mut dewy = false;
        let mut swash_corner = [0; 2];
        if let Some(water) = &self.water {
            self.port.see(&dip, s.settings.time);
            dewy = dip.below || self.port.is_wet();
            let active = water.depths.swash_active();
            swash_corner = depths::describe(&mut frame, lens, dip, &self.port, caustics, active);
        }
        // The reference shades the whole near field. Use maps during rasterization
        // so a deferred patch cannot leak light through a partial ray scene.
        frame.lens.w = if crown_maps { rays::REACH } else { 0. };
        // Targets have one sample for each pixel, and are for whoever has a way of their own.
        let sheltered = traced && !wants_targets;
        (frame.lights_info, frame.lights) = lights::pack(
            s.flames,
            time,
            &s.settings.picture.flames,
            actors,
            lens.anchor,
            &mut self.lights,
        );
        if !sheltered {
            // What it has would be of another picture.
            self.screen.shelter = None;
        }
        // A game that is paused shows the same picture again.
        let paused = self.prev_camera.as_ref().is_some_and(|p| p.time == time);
        let same = self.prev_camera.as_ref().is_some_and(|p| {
            p.anchor == drawn.anchor
                && p.view_proj == drawn.view_proj
                && p.size == drawn.size
                && p.sun == drawn.sun
                && p.view == drawn.view
        });
        let mut finds = true;
        frame.prev_info.w = f32::from(u8::from(sheltered));
        let hole = globe::Hole(s.mesh.covers());
        if let Some(globe) = &s.globe {
            globe.describe(&mut frame, hole);
        }
        // From orbit the weather map already includes the high clouds.
        frame.deck[6].w *= (1. - skylight::ease(f64::from(frame.globe.y), [30e3, 80e3])) as f32;
        let ice = frame.deck[6].w > 0. && frame.globe.x > 0.;
        frame.table_sky.w = deck::shared_sky(
            (frame.deck[2].w > 0.).then_some([frame.deck[3].x, frame.deck[3].y]),
            eye.local[1],
            ice,
            frame.globe,
        );
        self.planet
            .prepare(gpu, s.globe.as_ref(), lens, hole, wants_targets);
        if wants_targets && self.screen.gbuffer.is_none() {
            self.screen.gbuffer = Some(Gbuffer::new(
                &gpu.device,
                &self.layouts.debug,
                lens.size,
                &self.screen.resolved.z,
            ));
        }
        self.targets_ready = s.settings.wants_snapshot();
        self.meter.lap("planet");
        let air = self.air(gpu);
        let [parcels, ..] = self.bodies.buffers();
        let [drops, _] = self.thrown.buffers();
        let [dark, dim] = [parcels, drops]
            .map(|b| group(&gpu.device, &self.layouts.dark, &[b.as_entire_binding()]));
        let upload = self.ground.upload(gpu, &self.layouts.ground, s.mesh);
        self.meter.lap("upload");
        self.meter.begin_frame();
        actors.resolve(cmd, &mut self.meter);
        if let Some(c) = actors.foliage() {
            c.resolve_far(cmd, &mut self.meter);
        }
        if let Some(deck) = &mut self.deck {
            deck.mix(gpu, cmd, &mut self.meter);
        }
        if let Some((rays, (pipeline, layout))) = self
            .rays
            .as_mut()
            .zip(self.pipelines.laid.as_ref())
            .filter(|_| traced)
        {
            // A new group that shapes the ground or gives it colour goes in here too, so that the
            // ground is laid anew when it turns.
            let Picture {
                upscale: _,
                finish: _,
                ground,
                woods: _,
                undergrowth: _,
                flames: _,
                planet: _,
                water: _,
                road,
                bounce: _,
                reuse: _,
                filter: _,
                half_bounce: _,
            } = s.settings.picture;
            let layer = rays::Layer {
                pipeline,
                layout,
                scene: &self.plain,
                ground: self.ground.group(),
                mesh: s.mesh,
                weather: self.weathered.ahead(),
                tuning: (self.style.tuning, ground, road),
                path,
            };
            self.meter.lap("cloud mix");
            let end = self.meter.start_commands(gpu, cmd, "Ray scene");
            let resized = rays.resizes(s.mesh);
            let eyes = ground::View::of(&lens.view_proj);
            rays.lay(gpu, cmd, &mut self.meter, &layer, &eyes, -sun);
            let casters = rays.casters(&self.plain, lens.anchor);
            actors.cast(gpu, cmd, &s, casters);
            self.bodies
                .cast(gpu, cmd, &self.pipelines.bodies, &air, casters);
            let repainted = rays.finish_actors(gpu, cmd);
            let rests = same && rays.rests();
            let grass = path.samples != 0 && actors.floored();
            let changed = grass != rays.grass.active;
            if changed {
                rays.grass = crowd_floor::Grass::new(&gpu.device, grass);
            }
            let rebuilt = rays.build(gpu, cmd) || resized || repainted;
            if rebuilt {
                self.bounce = None;
            }
            if rebuilt || changed {
                self.lit = self.tables.group(
                    &gpu.device,
                    &self.layouts.scene,
                    Some(rays.shading(true)),
                    self.mirror.as_ref().map(|m| &m.image.view),
                );
            }
            // Negative reach reserves the diffuse sky term for the bounce.
            if path.samples != 0 && rays.complete {
                frame.lens.w = -rays::REACH;
            }
            self.meter.end_commands(cmd, end);
            self.meter.lap("Ray scene");
            if sheltered {
                let shelter = self
                    .shelter
                    .as_mut()
                    .expect("made with the shaders for rays");
                let screen = &mut self.screen;
                let kept = screen
                    .shelter
                    .get_or_insert_with(|| shelter.kept(&gpu.device, lens.size, &screen.covered));
                let first = actors.occluders()[0];
                let carried = self
                    .carrier
                    .zip(first)
                    .map_or(glam::Mat4::IDENTITY, |(was, now)| {
                        now.back_to(&was, lens.anchor)
                    });
                self.carrier = first;
                finds = kept.finds(paused, rests, frame.table_sky.w > 0.);
                if finds {
                    let moment = shelter::Moment {
                        back: before.map(|seen| seen.inverse().as_mat4()),
                        carried,
                        pixel: lens.pixel_at(1.),
                    };
                    shelter.follow(gpu, kept, rays.moves(), rays.laid(), &moment);
                }
            }
        }
        // Whether rays find the diffuse light of this picture.
        let bounced = frame.lens.w < 0.;
        let crowned = crown_maps && self.rays.as_ref().is_some_and(rays::Rays::crowned);
        frame.globe.z = f32::from(u8::from(crowned));
        let ground = &mut self.ground;
        ground.begin();
        let pieces = &s.mesh.pieces[..];
        let square = |c: glam::Vec4| ground::View::over(c.xy(), c.xy() + 1. / c.z);
        let levels = (water_on && bounced).then(|| {
            let pools = depths::mirror_pools(lens.eye);
            let seen = pools.map(|c| ground.see_chart(pieces, square(c)));
            if seen.iter().any(|s| !s.is_empty()) {
                frame.mirror_pools = pools;
            }
            seen
        });
        let water_in_mirrors = frame.mirror_pools[0].z > 0.;
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&frame));
        if let Some(bytes) = self.shown.turn(s.settings.picture) {
            gpu.queue
                .write_buffer(&self.uniform, size_of::<Frame>() as u64, bytes);
        }
        self.meter.lap("rays and clouds");
        // Pieces within near relief reach that carry soil or snow, or hold deep prints,
        // write relief depth; bare rock and relief-free styles keep hardware per-sample depth.
        const RELIEF_DEPTH_REACH: f32 = 16.;
        let relief = &s.settings.picture.ground;
        let deep = self.prints.deep_tiles(eye);
        ground.prepare_print_beds(
            gpu,
            &self.layouts.ground,
            pieces,
            lens.eye,
            !deep.is_empty(),
        );
        let reach = (relief.flat.max(relief.deep + 1.) as f32).min(RELIEF_DEPTH_REACH);
        let style_relief = self.style.ground.contains("ground_beyond");
        let snow_weather = frame.weather[0].w > 1.;
        let eyes = ground::View::of(&lens.view_proj);
        let [printed, plain] = ground.see_relief(pieces, eyes, |piece, has_relief| {
            style_relief
                && (s.mesh.lies_on(piece, &deep)
                    || (relief.rough > 0.
                        && ground::in_reach(piece, lens.eye, reach)
                        && (snow_weather || has_relief)))
        });
        let wet_seen = water_on.then(|| ground.see_wet(pieces, eyes));
        if s.settings.culling.near_first {
            for group in [&printed, &plain] {
                ground.near_first(pieces, group, lens.eye);
            }
        }
        if wants_targets {
            self.history
                .get_or_insert_with(|| ground::History::new(&gpu.device, &self.layouts))
                .prepare(gpu, &self.layouts, ground, s.mesh);
        } else {
            self.history = None;
        }
        let shadows = if style_relief { deep.as_slice() } else { &[] };
        let shades = frame.light.map(|sun| ground.shade(s.mesh, &sun, shadows));
        let charts = frame
            .pools
            .map(|c| ground.see(pieces, square(c), |_| water_on && c.z > 0.));
        let half = 0.5 * frame.track.w / frame.track.z.max(1e-9);
        let tracks = ground::View::over(frame.track.xy() - half, frame.track.xy() + half);
        let tracks = ground.see(pieces, tracks, |_| frame.track.z > 0.);
        if actors.floored() {
            self.under.get_or_insert_with(|| {
                crowd_floor::Under::new(
                    gpu,
                    &self.under_pipelines,
                    &self.tables,
                    &self.layouts.cascade,
                )
            });
        } else {
            self.under = None;
        }
        let around = self
            .under
            .as_mut()
            .map(|under| under.follow(gpu, (&frame, self.shown.bytes()), &s, ground, pieces));
        let spills = wet_seen.as_ref().map_or_else(Default::default, |seen| {
            ground.spills(s.mesh, seen, s.settings.gravity as f32)
        });
        ground.finish(gpu);
        self.visibility = actors.counts();
        ground.count(&mut self.visibility, pieces, [&printed, &plain], &shades);
        self.meter.lap("ground lists");
        let ground = &self.ground;
        let meter = &mut self.meter;
        if let Some((under, around)) = self.under.as_mut().zip(around) {
            let pressed = actors.floor_pressed();
            under.draw(cmd, meter, ground, &around, pressed, |p, far| {
                actors.touch(p, far)
            });
            let grass = self
                .rays
                .as_ref()
                .map(|r| &r.grass)
                .filter(|map| bounced && map.active);
            let mut on = crowd_floor::Growth {
                grass,
                clear: true,
                under,
                scene: &self.plain,
                meter: &mut *meter,
            };
            actors.grow(gpu, cmd, &s, &mut on);
            // Even an empty list must retire the previous draw's cover.
            if on.clear
                && let Some(map) = grass
            {
                drop(map.begin(cmd, on.meter, true));
            }
        }
        meter.lap("grow");
        let plain_light = &self.plain;
        let lit = if crown_maps || bounced {
            &self.lit
        } else {
            plain_light
        };
        let look = &self.pipelines;
        let swash = depths::SwashStep {
            mirrors: water_in_mirrors,
            corner: swash_corner,
            time: s.settings.time,
            cut: s.settings.cut,
            dries_s: s.settings.picture.water.dries,
            sheen_s: s.settings.picture.water.sheen,
            caustics,
        };
        if let Some(water) = &mut self.water {
            water
                .depths
                .survey(gpu, cmd, meter, &look.depths, &dip, swash, |p, k| {
                    let mut all = charts.iter().chain(levels.iter().flatten());
                    ground.draw(p, all.nth(k).expect("water in mirrors"));
                });
        }
        if frame.track.z > 0. {
            let mut p = pass(cmd, meter, "Ground under wheels", &self.track_view, true);
            p.set_bind_group(0, &self.shadows.groups[0], &[]);
            p.set_pipeline(&look.track);
            ground.draw(&mut p, &tracks);
        }
        meter.lap("depths");
        const SOLAR: [&str; CASCADES] = [
            "Solar depth 0",
            "Solar depth 1",
            "Solar depth 2",
            "Solar depth 3",
        ];
        for (cascade, view) in self.shadows.views.iter().enumerate() {
            let mut p = pass(cmd, meter, SOLAR[cascade], Onto::depth(view), true);
            p.set_bind_group(0, &self.shadows.groups[cascade], &[]);
            p.set_pipeline(&look.shadow);
            let [plain, printed] = &shades[cascade];
            ground.draw(&mut p, plain);
            if !printed.is_empty() {
                p.set_pipeline(&look.shadow_printed);
                ground.draw(&mut p, printed);
            }
            self.bodies.shadow(&mut p, cascade, &look.bodies, &air);
            actors.shadow(&mut p, cascade);
        }
        const CROWNS: [&str; CASCADES] = [
            "Shade of crowns 0",
            "Shade of crowns 1",
            "Shade of crowns 2",
            "Shade of crowns 3",
        ];
        for (cascade, view) in self.shadows.crowns.iter().enumerate() {
            if crowned {
                let mut p = pass(cmd, meter, CROWNS[cascade], Onto::depth(view), true);
                p.set_bind_group(0, &self.shadows.groups[cascade], &[]);
                actors.crowns(&mut p, cascade);
            }
        }
        meter.lap("shadow");
        self.bodies
            .look_up(cmd, meter, &look.bodies, plain_light, &dark);
        let print_size = if reconstruct { drawn.output } else { lens.size };
        let fits = |wet: &depths::Wet| wet.print_size == print_size;
        if dewy && !self.screen.wet.as_ref().is_some_and(fits) {
            self.screen.wet = Some(depths::Wet::new(
                &gpu.device,
                &self.layouts,
                lens.size,
                print_size,
                &self.screen.no_clouds,
            ));
        }
        let rough_bank = water_look == WaterLook::Full
            && lens.size[0].max(lens.size[1]) > 2
            && dip.above
            && wet_seen.as_ref().is_some_and(|seen| !seen.is_empty());
        self.screen
            .water_maps(&gpu.device, &self.layouts, &s.settings, rough_bank);
        let murk_empty = self.water.as_ref().is_none_or(|w| w.murk.is_empty());
        if let Some(water) = &self.water
            && (dip.below || !murk_empty)
        {
            self.screen.gathered.get_or_insert_with(|| {
                let layout = &self.layouts.murk[0];
                water.murk.gathered(&gpu.device, layout, lens.size)
            });
        }
        // An eye below leaves its own picture there, also where no cloud is.
        let clear = self.screen.clear && !dip.below;
        let wipe = water_on && dip.above && murk_empty && !clear;
        self.screen.clear = murk_empty && (clear || dip.above);
        let billows = self.deck.as_ref().filter(|deck| deck.shows());
        let ice_over_land = ice && frame.globe.y > shroud::ICE_BASE - deck::NEAR as f32;
        let cloud_over_land =
            ice_over_land || billows.is_some_and(|deck| eye.local[1] > deck.lowest() - deck::NEAR);
        // Some of the frame is known only now.
        let patch = |offset: usize, value: glam::Vec4| {
            gpu.queue
                .write_buffer(&self.uniform, offset as u64, bytemuck::bytes_of(&value));
        };
        let cloud_step = if ice || billows.is_some() {
            if self.screen.billows.is_none() {
                let made = Billows::new(gpu, &self.layouts, &self.cloud_reproj, &self.screen);
                self.screen.billows = Some(made);
            }
            let clouds = self.screen.billows.as_mut().expect("cloud targets");
            let step = clouds.history.step(deck::reproject::FrameInput {
                size: lens.size,
                forward: drawn.forward,
                fov: lens.fov,
                prev_camera_valid,
                over_land: cloud_over_land,
                view: s.settings.view,
                sun: light.solar,
                aloft: frame.deck[4].truncate(),
                above: frame.deck[5].truncate(),
                deck_cover: frame.deck[1].x,
                deck_boils: frame.deck[3].z,
                deck_look: [frame.deck[8], frame.deck[9], frame.deck[10], frame.deck[11]],
                wisps: frame.deck[12].x,
                ice: self.shroud.ice(),
                motion: billows.map_or_else(Default::default, deck::Deck::motion),
            });
            self.cloud_reproj.upload(gpu, &step.uniform);
            if let Some(mirror) = &mut self.mirror {
                let layer = frame.deck[3];
                let height = layer.x + 0.35 * (layer.y - layer.x) - frame.deck[0].w;
                let sweep = mirror.advance(eye, s.settings.time, height, &step);
                patch(std::mem::offset_of!(Frame, mirror_origin), sweep.origin);
                mirror.draw(cmd, meter, &self.cloud_cells.group, look, sweep);
            }
            if wants_targets {
                let known = f32::from(u8::from(step.drift_known));
                let drift = step.uniform.drift_and_over.truncate().extend(known);
                patch(std::mem::offset_of!(Frame, cloud_drift), drift);
            }
            Some(step)
        } else {
            self.screen.billows = None;
            None
        };
        // The hemisphere at the eye lights nearby land and water below the
        // cloud layer. In flight the ground can have a different sky.
        let sky_light = self
            .mirror
            .as_ref()
            .filter(|_| frame.table_sky.w > 0.)
            .map(|mirror| {
                let sky = mirror.irradiance(cmd, meter, &self.cloud_reproj.frame_group);
                cmd.copy_buffer_to_buffer(
                    sky,
                    0,
                    &self.uniform,
                    std::mem::offset_of!(Frame, ambient) as u64,
                    5 * size_of::<glam::Vec4>() as u64,
                );
                sky
            });
        if water_on {
            self.thrown
                .light(cmd, meter, &look.thrown, plain_light, &dim);
        }
        self.haze.gather(cmd, meter, &look.haze, plain_light);
        let screen = &self.screen;
        if let Some(water) = self.water.as_ref().filter(|_| dip.below) {
            water.murk.survey(cmd, meter, &look.murk, plain_light);
        }
        let wet = screen.wet.as_ref().filter(|_| dewy);
        meter.lap("air and murk");
        let clouds = screen.billows.as_ref();
        let billowed = clouds.map_or(&screen.resolved.group, |b| &b.behind);
        meter.lap("sky");
        // The first pass is a prediction. Recheck every withheld instance
        // against the actual multisample depths before finishing the picture.
        let samples = if wants_targets { 1 } else { SAMPLES };
        let enabled = s.settings.culling.occlusion && gpu.indirect();
        if !enabled || self.pyramid.as_ref().is_some_and(|p| p.samples != samples) {
            self.pyramid = None;
        }
        if let Some(occlusion) = self.occlusion.as_ref().filter(|_| enabled) {
            let depth = if wants_targets {
                &screen.opaque.z
            } else {
                &screen.covered.depth
            };
            let pipes = &occlusion[usize::from(samples != 1)];
            let pyramid = self.pyramid.get_or_insert_with(|| {
                occlusion::Pyramid::new(&gpu.device, pipes, lens.size, samples, depth)
            });
            pyramid.list.clear();
            actors.candidates(&mut pyramid.list);
            for seen in [&printed, &plain] {
                ground.candidates(&mut pyramid.list, pieces, seen);
            }
            pyramid.predict(gpu, cmd, meter, lens);
        }
        let reset_history = !prev_camera_valid
            || self
                .prev_camera
                .as_ref()
                .is_some_and(|c| c.above != dip.above);
        // Solid things go into the samples of the picture, or with one sample into the G-buffer.
        let mut onto = Onto::from(&screen.covered);
        let mut with_relief = [&look.printed, &look.ground];
        let (mut crumbs, mut sky) = (&look.bodies.crumbs, &look.sky);
        let gbuf = screen.gbuffer.as_ref().filter(|_| wants_targets);
        if let Some(gbuf) = gbuf {
            let mut normal = &gbuf.normal_view;
            if path.samples != 0
                && let Some(rays) = self.rays.as_ref().filter(|r| r.complete)
            {
                let bounce = self.bounce.get_or_insert_with(|| {
                    let index = BOUNCES.iter().position(|had| *had == mode);
                    let compiled = self.bounces.as_ref().zip(index).map(|(all, i)| &all[i]);
                    oxel_path::Bounce::combined_with(
                        &gpu.device,
                        compiled.expect("made with the scene of the rays"),
                        oxel_path::Scene {
                            instances: rays.tlas(),
                            materials: rays.laid(),
                            depth: &screen.opaque.z,
                            normals: &gbuf.normal_view,
                            albedo: &gbuf.albedo_view,
                        },
                        oxel_path::Guides {
                            motion: reuse.then_some((&gbuf.motion_view, lens.size)),
                            paint: rays.paint(),
                            colour: &screen.covered.color,
                            depth: &screen.covered.depth,
                        },
                        filter.then_some(&screen.resolved.view),
                        Some(self.tables.view(Slot::Chart)),
                    )
                });
                if let Some(filter) = bounce.filter() {
                    normal = filter.geometry();
                }
            }
            onto = Onto {
                colours: [
                    &screen.opaque.view,
                    &gbuf.motion_view,
                    normal,
                    &gbuf.albedo_view,
                    &gbuf.mirror_view,
                ]
                .map(Some),
                depth: Some(&screen.opaque.z),
            };
            with_relief = [&look.printed_gbuf, &look.ground_gbuf];
            (crumbs, sky) = (&look.bodies.crumbs_gbuf, &look.sky_gbuf);
        }
        let draw_opaque = |actors: &dyn Actors,
                           p: &mut RenderPass<'_>,
                           pyramid: Option<&occlusion::Pyramid>,
                           late: bool| {
            let mut selected = pyramid.map(|p| p.draws(late));
            p.set_bind_group(0, lit, &[]);
            if let Some(draws) = &mut selected {
                actors.selected(p, draws, wants_targets);
            } else if wants_targets {
                actors.opaque_gbuffer(p);
            } else {
                actors.opaque(p);
            }
            p.set_bind_group(0, lit, &[]);
            for (pipeline, seen) in with_relief.into_iter().zip([&printed, &plain]) {
                p.set_pipeline(pipeline);
                if let Some(history) = &self.history {
                    history.bind(p);
                }
                ground.selected(p, seen, selected.as_mut());
            }
            if let (Some(pyramid), Some(draws)) = (pyramid, selected) {
                pyramid.finish(draws);
            }
        };
        let draw_sky = |actors: &mut dyn Actors,
                        p: &mut RenderPass<'_>,
                        pyramid: Option<&occlusion::Pyramid>| {
            p.set_bind_group(1, billowed, &[]);
            cover(p, sky);
            if !wants_targets && let Some(leaves) = actors.foliage() {
                leaves.against_sky(p, pyramid);
            }
        };
        {
            let mut p = pass(cmd, meter, "Solid surfaces", onto, true);
            draw_opaque(actors, &mut p, self.pyramid.as_ref(), false);
            self.bodies.solid(&mut p, crumbs, &air);
            if let Some(planet) = look.globe.get() {
                if wants_targets {
                    self.planet.land_gbuffer(&mut p, planet);
                } else {
                    self.planet.land(&mut p, planet);
                }
            }
            if cloud_step.is_none() && !enabled {
                draw_sky(actors, &mut p, None);
            }
        }
        if let Some(pyramid) = &mut self.pyramid {
            pyramid.confirm(cmd, meter);
            let mut p = pass(cmd, meter, "Revealed", onto, false);
            draw_opaque(actors, &mut p, Some(pyramid), true);
            if cloud_step.is_none() {
                draw_sky(actors, &mut p, Some(pyramid));
            }
        }
        if let Some((step, clouds)) = cloud_step.zip(clouds) {
            let draw = deck::reproject::Draw {
                targets: &clouds.targets,
                billows_tex: &clouds.texture,
                billows_view: &clouds.view,
                plain_light,
                cloud_cells: &self.cloud_cells.group,
                march_pipeline: &look.clouds_march,
                full_pipeline: &look.clouds_full,
                msaa_depth: !wants_targets,
                use_history: step.use_history,
            };
            self.cloud_reproj.record(cmd, meter, draw);
            let mut p = pass(cmd, meter, "Sky", onto, false);
            p.set_bind_group(0, lit, &[]);
            draw_sky(actors, &mut p, self.pyramid.as_ref());
        }
        let mut leaf_cover = None;
        if let Some(gbuf) = gbuf {
            if let Some(mirrors) = self.mirrors.as_mut().filter(|_| bounced) {
                let draw = mirrors::Draw {
                    scene: lit,
                    terrain: ground.group(),
                    opaque: &screen.opaque,
                    resolved: &screen.resolved,
                    gbuf,
                    normal: onto.colours[2].expect("one of five"),
                    size: lens.size,
                };
                mirrors.draw(&gpu.device, cmd, meter, draw);
            }
            #[cfg(feature = "dlss")]
            if let Some(camera) = self.reconstruction.camera() {
                camera.surfaces(
                    gpu,
                    cmd,
                    meter,
                    (lens, s.settings.jitter, before),
                    [bounced, bounced && self.mirrors.is_some()],
                    (screen, gbuf, self.tables.view(Slot::Reflectance)),
                );
            }
            // Partial leaves need the light behind them, including the late sky and reflections.
            if reconstruct && let Some(leaves) = actors.foliage().filter(|c| c.has_edges()) {
                let mask = leaves.cover(&gpu.device, lens.size);
                leaf_cover = Some(mask.clone());
                // Mix light over the finished opaque scene and accumulate the fraction hidden
                // by foliage, without changing the depth used by later sheets.
                let colours = [
                    colour(&screen.opaque.view, LoadOp::Load),
                    colour(mask, LoadOp::Clear(Color::TRANSPARENT)),
                ];
                let depth = Some((&screen.opaque.z, None));
                let mut p = begin(cmd, "Leaf edges", &colours, depth, meter.pass("Leaf edges"));
                p.set_bind_group(0, lit, &[]);
                leaves.edges(&mut p, self.pyramid.as_ref(), false);
                drop(p);
                let mut p = pass(cmd, meter, "Leaf motion", onto, false);
                p.set_bind_group(0, lit, &[]);
                leaves.edges(&mut p, self.pyramid.as_ref(), true);
            }
        } else {
            let shelter = self
                .shelter
                .as_ref()
                .zip(screen.shelter.as_ref())
                .filter(|_| sheltered);
            if let Some((shelter, kept)) = shelter.filter(|_| finds) {
                shelter.find(cmd, meter, kept, lit, plain_light);
            }
            let mut p = pass(cmd, meter, "Sample resolve", &screen.opaque, true);
            p.set_bind_group(0, &self.cloud_reproj.frame_group, &[]);
            p.set_bind_group(2, billowed, &[]);
            if let Some((shelter, kept)) = shelter {
                shelter.resolve(&mut p, kept);
            } else {
                p.set_bind_group(1, &screen.covered.group, &[]);
                cover(&mut p, &look.resolve);
            }
        }
        if bounced {
            let bounce = self.bounce.as_mut().expect("prepared with geometry");
            {
                // At native resolution a single centre can fall in a seam.
                // RR already reconstructs the jittered edges. A cleared depth
                // tells the bounce there is no second set of actor samples.
                let mut p = pass(cmd, meter, "Actor coverage", &screen.covered, true);
                if !reconstructs_rays {
                    p.set_bind_group(0, lit, &[]);
                    actors.opaque(&mut p);
                }
            }
            let sources = frame.sources(s.settings.picture.woods.leaf_light());
            bounce.illuminate_sky(cmd, sources, sky_light);
            const LABEL: &str = "Diffuse bounce";
            let mut p = if let Some(filter) = bounce.filter() {
                filter.begin(cmd, &screen.opaque.view, meter.pass(LABEL))
            } else {
                pass(cmd, meter, LABEL, &screen.opaque.view, false)
            };
            let mut view = frame.bounce(path.samples);
            if reconstructs_rays {
                view.seed = self.phase.wrapping_mul(0x9e37_79b9);
            }
            let motion = oxel_path::Motion {
                previous: (!reset_history).then(|| frame.prev_view_proj.to_cols_array_2d()),
                jitter: s.settings.jitter,
                render_per_output: [0, 1].map(|k| lens.size[k] as f32 / drawn.output[k] as f32),
            };
            bounce.frame(&gpu.queue, &mut p, view, motion);
            drop(p);
            if let Some(filter) = bounce.filter() {
                for stage in filter.stages(&screen.opaque.view) {
                    let time = meter.pass(stage.label);
                    stage.draw(cmd, time);
                }
            }
        } else if let Some(bounce) = &mut self.bounce {
            bounce.forget();
        }
        let picked = actors.picked_totals();
        let skipped = self.pyramid.as_ref().map(|p| &p.totals);
        if picked.is_some() || skipped.is_some() {
            let maps = if crowned { 4 } else { 2 };
            self.totals
                .get_or_insert_with(|| occlusion::Counters::new(&gpu.device))
                .report(cmd, self.visibility, skipped, picked, maps);
        } else {
            self.totals = None;
        }
        meter.lap("opaque");
        #[cfg(feature = "dlss")]
        if let Some(camera) = self.reconstruction.camera() {
            camera.before_transparency(cmd, &screen.opaque.color);
        }
        let water_bank = screen.bank.as_ref().filter(|_| rough_bank);
        if let Some(WaterBank { bank, .. }) = water_bank {
            let mut p = pass(cmd, meter, "Shore in mirrors", bank.level(1), true);
            bind(&mut p, &[plain_light, &screen.opaque.group]);
            cover(&mut p, &look.bank);
            drop(p);
            bank.filter_from(1, cmd, meter, &look.cloud_filter, "Shore filter");
        }
        if let (Some(water), Some(wet)) = (&self.water, wet.filter(|_| dip.below)) {
            // Glass stands in the water, so it is part of what lies behind it.
            screen.opaque.copy_to(cmd, &screen.resolved);
            copy(cmd, &screen.opaque.depth, &wet.sunk.depth);
            let mut p = pass(cmd, meter, "Glass under water", &screen.resolved, false);
            p.set_bind_group(0, lit, &[]);
            actors.transparent(&mut p);
            drop(p);
            let behind = &screen.resolved.group;
            water
                .depths
                .draw(cmd, meter, &look.depths, [lit, behind], &wet.sunk, |p| {
                    if !spills.is_empty() {
                        ground.draw_wet(p, &spills);
                    }
                });
            if let Some(gathered) = &screen.gathered {
                let groups = [plain_light, behind];
                let below = &look.murk.below;
                water
                    .murk
                    .paint(cmd, meter, below, groups, gathered, &screen.clouds);
                let mut p = pass(cmd, meter, "Afloat under water", &wet.sunk, false);
                // Bubbles that hang in a cloud are hidden by it.
                bind(&mut p, &groups);
                water.murk.bubbles(&mut p, below);
                water.murk.lay(&mut p, &look.murk, &screen.opaque.group);
            }
        }
        if dip.above {
            screen.opaque.copy_to(cmd, &screen.resolved);
            if let (Some(water), Some(gathered)) = (&self.water, &screen.gathered)
                && !murk_empty
            {
                let groups = [plain_light, &screen.resolved.group];
                let above = &look.murk.above;
                water
                    .murk
                    .paint(cmd, meter, above, groups, gathered, &screen.clouds);
                let mut p = pass(cmd, meter, "Bubbles in the water", &screen.clouds, false);
                bind(&mut p, &groups);
                water.murk.bubbles(&mut p, above);
            } else if wipe {
                pass(cmd, meter, "No clouds in the water", &screen.clouds, true);
            }
            let half = water_bank
                .and_then(|bank| bank.half.as_ref())
                .filter(|_| !spills.is_empty());
            let water_view = if let Some(half) = half {
                let label = "Water half depth";
                let depth = Some((&half.depth, Some(LoadOp::Clear(0.))));
                let mut p = begin(cmd, label, &[], depth, meter.pass(label));
                p.set_bind_group(1, &screen.opaque.group, &[]);
                cover(&mut p, &look.water_half_depth);
                drop(p);

                let label = "Water reflections";
                let empty = [colour(&half.view, LoadOp::Clear(Color::TRANSPARENT))];
                let depth = Some((&half.depth, Some(LoadOp::Load)));
                let mut p = begin(cmd, label, &empty, depth, meter.pass(label));
                bind(&mut p, &[lit, &half.behind]);
                p.set_pipeline(&look.water_half);
                ground.draw_wet(&mut p, &spills);
                drop(p);
                cmd.copy_texture_to_buffer(
                    half.colour.as_image_copy(),
                    TexelCopyBufferInfo {
                        buffer: &half.buffer,
                        layout: TexelCopyBufferLayout {
                            offset: 0,
                            bytes_per_row: Some(half.row),
                            rows_per_image: Some(half.colour.height()),
                        },
                    },
                    half.colour.size(),
                );
                &half.water
            } else {
                water_bank.map_or(&screen.water_plain, |bank| &bank.water_full)
            };
            let in_air = [plain_light, &screen.opaque.group, &air];
            let mut p = pass(cmd, meter, "Water and air", &screen.resolved, false);
            bind(&mut p, &in_air);
            // Haze ends at the solid surface behind it. Water that lies in
            // front of that covers it and brings its own.
            self.haze.draw(&mut p, &look.haze, reconstruct);
            if !spills.is_empty() {
                bind(&mut p, &[lit, water_view]);
                p.set_pipeline(&look.water);
                ground.draw_wet(&mut p, &spills);
                // What flies in front of it reads the plain picture again.
                p.set_bind_group(1, &screen.opaque.group, &[]);
            }
            if let Some(planet) = look.globe.get() {
                self.planet.over(&mut p, planet);
            }
            // Somebody up there has them before the land, and whoever sees rain far away.
            if let Some(clouds) = clouds.filter(|_| cloud_over_land) {
                drop(p);
                let label = "Clouds before the land";
                p = pass(cmd, meter, label, &screen.resolved.view, false);
                bind(&mut p, &[plain_light, billowed, &clouds.land]);
                cover(&mut p, &look.clouds_over);
                if s.settings.brush.is_some() {
                    p.set_bind_group(1, &clouds.brush, &[]);
                    cover(&mut p, &look.cloud_brush);
                }
                drop(p);
                p = pass(cmd, meter, "Before the clouds", &screen.resolved, false);
                bind(&mut p, &in_air);
            }
            self.bodies.fine(&mut p, &look.bodies.grains, &air);
            if !self.thrown.is_empty() {
                // Drops and sheets bend what lies behind them, water included.
                drop(p);
                copy(cmd, &screen.resolved.color, &screen.opaque.color);
                p = pass(cmd, meter, "Fine spray", &screen.veils, true);
                bind(&mut p, &[plain_light, &screen.resolved.group]);
                self.thrown.veils(&mut p, &look.thrown, &air);
                drop(p);
                let label = "Fine spray over it";
                p = pass(cmd, meter, label, &screen.resolved.view, false);
                bind(&mut p, &[plain_light, &screen.veiled]);
                self.thrown.over(&mut p, &look.thrown);
                drop(p);
                p = pass(cmd, meter, "Thrown water", &screen.resolved, false);
                bind(&mut p, &in_air[..2]);
                self.thrown.draw(&mut p, &look.thrown, &air);
            }
            p.set_bind_group(2, &air, &[]);
            self.flames.draw(&mut p, &look.flames);
            p.set_bind_group(0, lit, &[]);
            actors.transparent(&mut p);
            p.set_bind_group(0, plain_light, &[]);
            self.falls
                .draw(&mut p, &look.falls[usize::from(reconstruct)]);
        }
        if let Some(gbuf) = gbuf {
            if !dip.above {
                copy(cmd, &screen.opaque.depth, &screen.resolved.depth);
            }
            let onto = [&gbuf.motion_view, &screen.resolved.z];
            let label = "Motion before the opaque surface";
            let mut p = pass(cmd, meter, label, onto, false);
            p.set_bind_group(0, lit, &[]);
            if dip.above
                && let Some(history) = &self.history
                && !spills.is_empty()
            {
                p.set_pipeline(&look.wet_motion);
                history.bind(&mut p);
                ground.draw_wet(&mut p, &spills);
            }
            // The bounce already read opaque motion. Only a snapshot needs
            // the plume's motion too. Keep the other draws for their depth.
            if self.targets_ready
                && dip.above
                && let Some(clouds) = clouds.filter(|_| cloud_over_land)
            {
                drop(p);
                p = pass(cmd, meter, "Cloud motion", &gbuf.motion_view, false);
                bind(&mut p, &[plain_light, billowed, &clouds.land]);
                cover(&mut p, &look.clouds_motion);
                drop(p);
                p = pass(cmd, meter, "Motion before clouds", onto, false);
            }
            if dip.above {
                bind(&mut p, &[plain_light, &screen.opaque.group]);
                self.bodies.fine(&mut p, &look.bodies.motion, &air);
                p.set_bind_group(2, &air, &[]);
                self.flames.draw(&mut p, &look.jet_motion);
                p.set_bind_group(0, lit, &[]);
            }
            actors.transparent_motion(&mut p);
        }
        // Without the map the picture is shown as it is.
        let finish = &s.settings.picture.finish;
        let holds = finish.holds.max(finish.folds) > 0. && s.settings.view == 0;
        let dodge = clouds.filter(|_| holds && dip.above).map(|c| &c.dodge);
        if let Some(map) = dodge {
            map.survey(cmd, meter, &look.dodge, plain_light);
        }
        let reconstructed;
        // When the lens straddles the waterline only the upper picture has
        // matching motion. The lens composites the other print without history.
        let primary = if dip.above {
            &screen.resolved
        } else {
            &wet.expect("a submerged lens has a print").sunk
        };
        let whole = if reconstruct {
            use oxel_path::upscale::{Guides, Input, Mask, Resolve};
            let gbuf = gbuf.expect("temporal motion targets");
            #[cfg(feature = "dlss")]
            let rr = self.reconstruction.render(
                gpu,
                cmd,
                meter,
                dlss::Frame {
                    lens,
                    colour: &primary.view,
                    depth: &screen.opaque.z,
                    jitter: s.settings.jitter,
                    reset: reset_history || self.phase == 1,
                },
            );
            #[cfg(not(feature = "dlss"))]
            let rr = None::<TextureView>;
            let colour = rr.as_ref().unwrap_or_else(|| {
                let input = Input {
                    colour: &primary.view,
                    depth: &primary.z,
                    motion: &gbuf.motion_view,
                    mask: leaf_cover
                        .as_ref()
                        .map_or(Mask::Transmittance, Mask::Subpixel),
                    guides: Some(Guides {
                        normal: &gbuf.normal_view,
                        albedo_roughness: &gbuf.albedo_view,
                    }),
                    jitter: s.settings.jitter,
                    render_size: lens.size,
                    output_size: print_size,
                    exposure: light.gained,
                    reset: reset_history,
                    timestamps: meter.compute("Reconstruct HDR"),
                };
                self.temporal.resolve(&gpu.device, &gpu.queue, cmd, input)
            });
            let soft = dodge.map_or(&screen.no_clouds, |map| &map.maps[0]);
            reconstructed = self.layouts.seen(&gpu.device, [colour, &primary.z, soft]);
            &reconstructed
        } else {
            dodge.map_or(&primary.group, |map| &map.shown)
        };
        if s.settings.view >= 3
            && let Some(gbuf) = gbuf
        {
            let params = [f32::from(s.settings.view), camera::NEAR as f32, 0., 0.];
            gpu.queue
                .write_buffer(&gbuf.debug_params, 0, bytemuck::bytes_of(&params));
            let mut p = pass(cmd, meter, "Debug target", output, true);
            p.set_bind_group(0, &gbuf.debug_group, &[]);
            cover(&mut p, &self.debug);
        } else if let (Some(water), Some(wet)) = (&self.water, wet) {
            let below = if dip.above { &wet.sunk.group } else { whole };
            let pictures = [dip.above.then_some(whole), dip.below.then_some(below)];
            let groups = [plain_light, &air];
            water
                .depths
                .finish(cmd, meter, &look.depths, groups, pictures, wet, output);
        } else {
            let mut p = pass(cmd, meter, "Output", output, true);
            bind(&mut p, &[plain_light, whole, &air]);
            cover(&mut p, &look.finish);
        }
        if let Some(history) = &mut self.history {
            history.finish(cmd, &look.remember, lit, ground, s.mesh);
        }
        if let Some(under) = &mut self.under {
            under.finish_picture();
        }
        self.bodies.finish_picture();
        self.flames.finish_picture();
        actors.finish_picture(cmd);
        self.prev_camera = Some(PrevCamera {
            planet: frame.planet,
            ..drawn
        });
        meter.end_frame(cmd);
        meter.lap("water and output");
        upload
    }
}

#[cfg(test)]
mod switches {
    use super::*;
    use oxel_ground::{
        Column, Domain, Location,
        sky::{Planet, Site, Sky, Spell},
    };

    struct Plants(bool);
    impl Actors for Plants {
        fn floored(&self) -> bool {
            self.0
        }
        fn cast(&mut self, _: &Gpu, _: &mut CommandEncoder, _: &Scene<'_>, _: &mut Casters) {
            assert!(self.0);
        }
    }

    #[test]
    fn full_water_does_not_allocate_half_mirrors() {
        let gpu = Gpu::new(&Instance::default(), None).expect("a graphics driver");
        let size = [97, 55];
        let target = offscreen(&gpu.device, size);
        let mut renderer = Renderer::new(
            &gpu,
            size,
            target.format(),
            Style::natural(),
            Sun::default(),
            None,
        )
        .unwrap();
        let screen = &mut renderer.screen;
        let mut settings = Settings::default();
        settings.picture.water.half_mirrors = false;
        screen.water_maps(&gpu.device, &renderer.layouts, &settings, true);
        assert!(screen.bank.as_ref().unwrap().half.is_none());
        settings.picture.water.half_mirrors = true;
        screen.water_maps(&gpu.device, &renderer.layouts, &settings, true);
        let half = screen.bank.as_ref().unwrap().half.as_ref().unwrap();
        assert_eq!([half.colour.width(), half.colour.height()], [49, 28]);
        assert_eq!(half.buffer.size(), 1024 * 28);
        screen.water_maps(&gpu.device, &renderer.layouts, &settings, false);
        assert!(screen.bank.as_ref().unwrap().half.is_some());
        settings.picture.water.half_mirrors = false;
        screen.water_maps(&gpu.device, &renderer.layouts, &settings, false);
        assert!(screen.bank.as_ref().unwrap().half.is_none());
        settings.picture.water.look = WaterLook::Simple;
        screen.water_maps(&gpu.device, &renderer.layouts, &settings, true);
        assert!(screen.bank.is_none());
    }

    #[test]
    fn half_mirrors_must_fit_the_whole_padded_binding() {
        let mut limits = Limits::default();
        assert_eq!(
            HalfMirrors::layout([4096, 2048], &limits),
            Some((65536, 128 << 20))
        );
        assert_eq!(HalfMirrors::layout([4096, 2160], &limits), None);
        // Two unpadded rows need just 544 bytes. The copy needs 1024.
        limits.max_storage_buffer_binding_size = 1023;
        assert_eq!(HalfMirrors::layout([17, 2], &limits), None);
        limits.max_storage_buffer_binding_size = 1024;
        assert_eq!(HalfMirrors::layout([17, 2], &limits), Some((512, 1024)));
        limits.max_buffer_size = 1023;
        assert_eq!(HalfMirrors::layout([17, 2], &limits), None);
    }

    /// Draw the land from high above with rays, and ask before each picture but the first, which
    /// makes them, and after each. The last number is how many pieces the land has.
    fn from_above(
        pictures: usize,
        mut before: impl FnMut(usize, &mut rays::Rays),
        mut after: impl FnMut(usize, &rays::Rays, usize),
    ) {
        let gpu = Gpu::new(&Instance::default(), None).expect("a graphics driver");
        let info = gpu.adapter.get_info();
        if !gpu.rays || info.driver == "llvmpipe" {
            return;
        }
        let size = [96, 54];
        let target = offscreen(&gpu.device, size);
        let format = target.format();
        let (style, sun) = (Style::natural(), Sun::default());
        let mut renderer = Renderer::new(&gpu, size, format, style, sun, None).unwrap();
        let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
        world.set_weather(0., 15., false);
        let mut mesh = Mesh::default();
        world.mesh(Location::ZERO, 8000., 3, &mut mesh);
        // High enough to see most of it.
        let orbit = camera::Orbit {
            range: 9000.,
            pitch: 1.2,
            ..Default::default()
        };
        let lens = orbit.lens(mesh.anchor, size, 0.);
        for picture in 0..pictures {
            if let Some(rays) = renderer.rays.as_mut() {
                before(picture, rays);
            }
            let settings = Settings {
                rays: true,
                picture: Picture {
                    bounce: 1,
                    ..Default::default()
                },
                ..Default::default()
            };
            let scene = Scene {
                mesh: &mesh,
                particles: &[],
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
                lens: &lens,
                settings,
            };
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            let view = target.create_view(&Default::default());
            renderer.draw(&gpu, &mut cmd, &view, scene, &mut ());
            gpu.queue.submit([cmd.finish()]);
            gpu.wait().unwrap();
            let rays = renderer.rays.as_ref().expect("rays");
            after(picture, rays, mesh.pieces.len());
        }
    }

    /// Another look lays all of the ground again, and so did a skipped picture of a mesh. That
    /// is more than one picture has time for. Maps took over from the rays meanwhile, and the
    /// whole picture flashed.
    #[test]
    fn the_light_does_not_jump_while_all_of_the_ground_is_laid_again() {
        let most = oxel_path::Settings::default().patches;
        let mut first = None;
        from_above(
            30,
            |picture, rays| {
                if picture % 10 == 0 {
                    rays.forget();
                }
            },
            |picture, rays, pieces| {
                assert!(pieces > most, "{pieces} pieces");
                if rays.complete {
                    first.get_or_insert(picture);
                }
                assert_eq!(rays.complete, first.is_some(), "picture {picture}");
                // No piece keeps an old shape for long.
                let late = rays.late();
                assert!(late <= pieces.div_ceil(most) as u32, "{late}");
                let first = first.unwrap_or(picture);
                assert!(first < 10, "complete in picture {first}");
            },
        );
    }

    /// Whoever drives fast meets new pieces in every picture. Those took all of the turns, and
    /// the older ones never got another shape.
    #[test]
    fn pieces_that_wait_get_their_turn_among_new_ones() {
        const FEW: usize = 128;
        from_above(
            60,
            |picture, rays| {
                rays.few = Some(FEW);
                if picture == 20 {
                    rays.forget();
                }
                if picture >= 20 {
                    // Others in each picture, as many as have a turn.
                    rays.lose(|i| i / FEW == picture % 3);
                }
            },
            |picture, rays, pieces| {
                let late = rays.late();
                assert!(late <= pieces.div_ceil(FEW / 4) as u32, "{late}");
                assert!(rays.complete || picture < 20, "picture {picture}");
            },
        );
    }

    /// After a jump to another place nothing is there yet. All of it at once would hold that
    /// picture up, so maps give the light until the rays have the new place. That is one
    /// change there and one back.
    #[test]
    fn a_jump_changes_the_light_once_and_back() {
        const FEW: usize = 64;
        let mut seen = Vec::new();
        from_above(
            60,
            |picture, rays| {
                rays.few = Some(FEW);
                if picture == 30 {
                    rays.lose(|_| true);
                }
            },
            |_, rays, _| seen.push(rays.complete),
        );
        if seen.is_empty() {
            return;
        }
        assert!(seen[29] && !seen[30] && seen[59], "{seen:?}");
        let turns = seen[29..].windows(2).filter(|w| w[0] != w[1]).count();
        assert_eq!(turns, 2, "{seen:?}");
    }

    #[test]
    fn disabled_effects_release_their_maps_and_passes() {
        let gpu = Gpu::new(&Instance::default(), None).expect("a graphics driver");
        let size = [96, 54];
        let target = offscreen(&gpu.device, size);
        let mut renderer = Renderer::new(
            &gpu,
            size,
            target.format(),
            Style::natural(),
            Sun::default(),
            None,
        )
        .unwrap();
        assert!(renderer.rays.is_none() && renderer.shadows.crowns.is_empty());
        assert!(renderer.under.is_none() && renderer.screen.billows.is_none());
        let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
        world.set_weather(0., 15., false);
        let mut mesh = Mesh::default();
        world.mesh(Location::ZERO, 600., 2, &mut mesh);
        let sky = Skylight {
            day: Some(Day {
                veil: Sky::new(
                    Planet::earth(),
                    Site::default(),
                    170.5 * 86400.,
                    Spell::fair(0., 15.),
                )
                .moment()
                .veil,
                sun: [0., 0.6, 0.8],
            }),
            clouds: world.clouds(),
            pace: 1.,
            blows: vec![],
            changes: None,
            habit: Default::default(),
            look: Default::default(),
            snow: 0.,
            shroud: None,
            eye: Location::ZERO,
            time: 0.,
        };
        let timed = gpu.device.features().contains(Features::TIMESTAMP_QUERY);
        if timed {
            renderer.meter = Meter::start(&gpu).unwrap();
        }
        // Turn rays on before the first terrain arrives, as in orbit.
        let empty = Mesh::default();
        for (enabled, mesh, reuse, samples) in [
            (false, &empty, false, 0),
            (true, &empty, false, 0),
            (true, &mesh, true, 0),
            (false, &mesh, false, 0),
            (true, &mesh, false, 1),
            (false, &mesh, false, 1),
        ] {
            // See `a_card_behind_the_camera_shows_in_paint_and_glass`.
            let info = gpu.adapter.get_info();
            let crashes = info.driver == "llvmpipe" && info.driver_info.starts_with("Mesa 25.");
            if enabled && samples != 0 && crashes {
                continue;
            }
            renderer.follow_clouds(&gpu, Some(&sky), true, enabled);
            assert!(renderer.moving.as_ref().unwrap().light.is_some());
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            let lens = camera::Orbit::default().lens(mesh.anchor, size, 0.);
            let scene = || Scene {
                mesh,
                particles: &[],
                imprints: None,
                foam: &[],
                swell: None,
                wakes: &[],
                churns: &[],
                flames: &[],
                globe: None,
                lens: &lens,
                settings: Settings {
                    rays: enabled,
                    picture: Picture {
                        bounce: samples,
                        ..Default::default()
                    },
                    ..Default::default()
                },
            };
            renderer.draw(
                &gpu,
                &mut cmd,
                &target.create_view(&Default::default()),
                scene(),
                &mut Plants(enabled),
            );
            gpu.queue.submit([cmd.finish()]);
            gpu.wait().unwrap();
            let rays = enabled && gpu.rays;
            assert_eq!(renderer.rays.is_some(), rays);
            assert_eq!(renderer.shelter.is_some(), rays);
            let path = rays && samples > 0;
            assert_eq!(renderer.bounce.is_some(), path);
            assert_eq!(renderer.rays.as_ref().is_some_and(|r| r.grass.active), path);
            assert_eq!(renderer.screen.gbuffer.is_some(), path);
            assert!(
                renderer.targets().is_none(),
                "internal bounce targets escaped"
            );
            assert_eq!(renderer.screen.shelter.is_some(), rays && !path);
            assert_eq!(renderer.pipelines.laid.is_some(), rays);
            assert_eq!(
                renderer.shadows.crowns.len(),
                if rays && !path { CASCADES } else { 0 }
            );
            assert_eq!(renderer.under.is_some(), enabled);
            assert_eq!(renderer.deck.is_some(), enabled);
            assert_eq!(
                renderer.tables.views.contains_key(&(Slot::Clouds as u32)),
                enabled
            );
            assert_eq!(renderer.screen.billows.is_some(), enabled);
            if timed {
                let times = renderer.meter.read(&gpu).unwrap();
                let ran = |pass| times.iter().any(|&(label, _)| label == pass);
                assert_eq!(ran("Clouds"), enabled);
                assert!(!ran("Cloud motion"));
                assert_eq!(ran("Cloud depth (MSAA)"), enabled && !path);
                assert_eq!(ran("Diffuse bounce"), path);
                assert_eq!(ran("Diffuse finish"), path && samples == 1);
                assert_eq!(ran("Actor coverage"), path);
                assert_eq!(ran("Grass in mirrors"), path);
                assert_eq!(ran("Glossy mirrors"), path);
                assert_eq!(ran("Apply mirrors"), path);
                assert_eq!(ran("Clouds reproject"), reuse);
                assert_eq!(ran("Ground for rays"), rays && !mesh.pieces.is_empty());
                assert_eq!(ran("Pressing plants"), enabled);
            }
            if path {
                // Toggle on the same view and TLAS. The active shader and
                // normal layout must change together on this very draw.
                for (samples, reuse, filter, upscale, view) in [
                    (1, true, false, Upscale::Off, 0),
                    (1, false, true, Upscale::Off, 0),
                    (2, true, true, Upscale::Off, 0),
                    (1, true, true, Upscale::Calm, 0),
                    (1, true, true, Upscale::Off, 3),
                ] {
                    let mut next = scene();
                    next.settings.picture = Picture {
                        bounce: samples,
                        reuse,
                        filter,
                        upscale,
                        ..Default::default()
                    };
                    next.settings.view = view;
                    let mut cmd = gpu.device.create_command_encoder(&Default::default());
                    renderer.draw(
                        &gpu,
                        &mut cmd,
                        &target.create_view(&Default::default()),
                        next,
                        &mut Plants(true),
                    );
                    gpu.queue.submit([cmd.finish()]);
                    gpu.wait().unwrap();
                    let filtered = view == 0 && samples == 1 && reuse && filter;
                    let snapshot = view >= 3 || upscale != Upscale::Off;
                    assert_eq!(renderer.targets().is_some(), snapshot);
                    assert_eq!(renderer.bounce.is_some(), view == 0);
                    assert_eq!(
                        renderer
                            .bounce
                            .as_ref()
                            .and_then(oxel_path::Bounce::filter)
                            .is_some(),
                        filtered
                    );
                    if timed {
                        let times = renderer.meter.read(&gpu).unwrap();
                        let ran = |pass| times.iter().any(|&(label, _)| label == pass);
                        assert_eq!(
                            ran("Cloud motion"),
                            snapshot && ran("Clouds before the land")
                        );
                        assert_eq!(ran("Diffuse finish"), filtered);
                        assert_eq!(ran("Reconstruct HDR"), upscale != Upscale::Off);
                    }
                }
            }
        }
    }
}
