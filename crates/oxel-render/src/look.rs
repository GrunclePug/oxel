//! The look (docs/rendering.md): physically based light on
//! material maps into an HDR canvas, soft shadows, ambient occlusion, height
//! fog with light in-scattering and a tone map, tuned by
//! [`crate::RenderConfig::look`].
//!
//! It keeps what makes the anchored canvas pixel-stable: lighting is
//! evaluated at texel centres from the texel's own normal and roughness,
//! mips are point-sampled at a whole level, and nothing reads earlier frames.

use bytemuck::{Pod, Zeroable};
use oxel_asset::{MATERIAL_MIPS, MATERIAL_SIZE, MaterialArray, MaterialMaps};
use oxel_core::glam::DMat4;

use crate::RenderError;
use crate::gpu::Gpu;
use crate::renderer::CANVAS_FORMAT;
use crate::shadow::MAX_LIGHTS;
use crate::sky::{SkyLight, VIEW_H, VIEW_W};
use crate::stabilize::Projection;
use oxel_core::libm;

/// Format of the indirect-light canvas target.
pub(crate) const AMBIENT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
/// Format of the normal and fog-distance canvas target.
pub(crate) const NORMAL_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;

/// The tone map from HDR light to the display.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Tonemap {
    /// AgX (Sobotka), with its default contrast curve: hues hold as they
    /// brighten, and bright lights desaturate towards white.
    Agx,
    /// The ACES filmic fit (Narkowicz 2015): more contrast, more saturated
    /// highlights.
    Aces,
}

/// How the scene's fog (its colour, start and end) is drawn:
/// exponential height fog with light in-scattering. The density at `base`
/// height hides 95% of what lies `end - start` metres past the start.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct LookFog {
    /// How fast the density falls with height, per metre.
    pub falloff: f32,
    /// The height (realm y) where the density is `density`.
    pub base: f64,
    /// How much of each light the fog scatters towards the eye.
    pub scatter: f32,
}

/// The look mode's settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Scales the HDR light before the tone map.
    pub exposure: f32,
    /// The tone map.
    pub tonemap: Tonemap,
    /// Colour grade after the tone map: 1 keeps the saturation.
    pub saturation: f32,
    /// Colour grade after the tone map: 1 keeps the contrast.
    pub contrast: f32,
    /// The ambient light from below, as a fraction of the scene's ambient
    /// (which comes from above), per channel.
    pub ground: [f32; 3],
    /// The fraction of each light's unshadowed light that comes back as
    /// indirect light (a cheap stand-in for one bounce).
    pub bounce: f32,
    /// Radiance of emissive surfaces, times their colour.
    pub emissive: f32,
    /// Radius of a point light's emitter in metres, which sets how soft its
    /// shadows are; 0 gives hard shadows.
    pub light_size: f32,
    /// Screen-space ambient occlusion strength; 0 turns it off.
    pub ssao: f32,
    /// Screen-space ambient occlusion radius in metres.
    pub ssao_radius: f32,
    /// How the scene's fog is drawn; `None` turns it off.
    pub fog: Option<LookFog>,
    /// The sun's and moon's angular radius in degrees, drawn as discs and
    /// setting how soft their shadows are.
    pub sun_size: f32,
    /// Scales the air's extinction for aerial perspective: 1 is physical,
    /// which barely shows within a few hundred metres.
    pub aerial: f32,
}

impl Default for Look {
    fn default() -> Self {
        Self {
            exposure: 1.0,
            tonemap: Tonemap::Agx,
            saturation: 1.0,
            contrast: 1.0,
            ground: [0.6, 0.45, 0.3],
            bounce: 0.08,
            emissive: 6.0,
            light_size: 0.08,
            ssao: 0.8,
            ssao_radius: 0.35,
            fog: Some(LookFog {
                falloff: 0.35,
                base: 0.0,
                scatter: 0.6,
            }),
            sun_size: 0.6,
            aerial: 12.0,
        }
    }
}

// Matches `Shade` in shaders/world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuShade {
    sky: [f32; 4],
    ground: [f32; 4],
    params: [f32; 4],
    sh: [[f32; 4]; 9],
}

// Byte layout of world.wgsl Shade.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuShade>() == 192);
    assert!(offset_of!(GpuShade, sky) == 0);
    assert!(offset_of!(GpuShade, ground) == 16);
    assert!(offset_of!(GpuShade, params) == 32);
    assert!(offset_of!(GpuShade, sh) == 48);
};

impl GpuShade {
    /// The shading uniform for `look` under the scene's ambient light and,
    /// outdoors, its sky light.
    pub(crate) fn new(look: &Look, ambient: [f32; 3], sky: Option<&SkyLight>) -> Self {
        let g = look.ground;
        let mut sh = [[0.0; 4]; 9];
        if let Some(s) = sky {
            for (out, c) in sh.iter_mut().zip(s.sh) {
                *out = c.extend(0.0).to_array();
            }
        }
        Self {
            sky: [ambient[0], ambient[1], ambient[2], 0.0],
            ground: [ambient[0] * g[0], ambient[1] * g[1], ambient[2] * g[2], 0.0],
            params: [
                look.bounce,
                look.emissive,
                look.light_size,
                f32::from(u8::from(sky.is_some())),
            ],
            sh,
        }
    }
}

/// The fog the composite draws for the scene's `fog` under `look`: linear
/// colour and density at the base height, or `None` when either is off.
/// The density hides 95% (`exp(-3)` transmits 5%) over `end - start` metres.
pub(crate) fn fog_density(look: &Look, fog: Option<oxel_core::Fog>) -> Option<([f32; 3], f32)> {
    let (_, fog) = (look.fog?, fog?);
    Some((fog.color, 3.0 / (fog.end - fog.start).max(0.01)))
}

// Matches `Light` in shaders/composite.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct GpuFogLight {
    /// xyz: camera-relative position; w: radius.
    pub(crate) pos_radius: [f32; 4],
    /// rgb: colour times intensity.
    pub(crate) color: [f32; 4],
}

// Byte layout of composite.wgsl Light.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuFogLight>() == 32);
    assert!(offset_of!(GpuFogLight, pos_radius) == 0);
    assert!(offset_of!(GpuFogLight, color) == 16);
};

// Matches `Comp` in shaders/composite.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuComp {
    anchor: [[f32; 4]; 4],
    proj: [f32; 4],
    tone: [f32; 4],
    fog: [f32; 4],
    fog2: [f32; 4],
    fog3: [f32; 4],
    counts: [u32; 4],
    // x: sky on, y: night (stars), z: aerial scale.
    sky: [f32; 4],
    // xyz: toward the sun; w: cosine of the disc's radius.
    sun: [f32; 4],
    // rgb: the sun disc's radiance.
    sun_color: [f32; 4],
    // xyz: toward the moon; w: cosine of the disc's radius.
    moon: [f32; 4],
    // rgb: the moon disc's radiance.
    moon_color: [f32; 4],
    // xyz: the celestial pole; w: the stars' turn in radians.
    pole: [f32; 4],
    // rgb: the air's extinction per metre.
    extinction: [f32; 4],
    // xyz: rain, snow, ash; w: fixed-tick time in seconds.
    weather: [f32; 4],
    wind: [f32; 4],
    water: crate::water::WaterFrame,
    lights: [GpuFogLight; MAX_LIGHTS],
}

// Byte layout of composite.wgsl Comp.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuComp>() == 704);
    assert!(offset_of!(GpuComp, anchor) == 0);
    assert!(offset_of!(GpuComp, proj) == 64);
    assert!(offset_of!(GpuComp, tone) == 80);
    assert!(offset_of!(GpuComp, fog) == 96);
    assert!(offset_of!(GpuComp, fog2) == 112);
    assert!(offset_of!(GpuComp, fog3) == 128);
    assert!(offset_of!(GpuComp, counts) == 144);
    assert!(offset_of!(GpuComp, sky) == 160);
    assert!(offset_of!(GpuComp, sun) == 176);
    assert!(offset_of!(GpuComp, sun_color) == 192);
    assert!(offset_of!(GpuComp, moon) == 208);
    assert!(offset_of!(GpuComp, moon_color) == 224);
    assert!(offset_of!(GpuComp, pole) == 240);
    assert!(offset_of!(GpuComp, extinction) == 256);
    assert!(offset_of!(GpuComp, weather) == 272);
    assert!(offset_of!(GpuComp, wind) == 288);
    assert!(offset_of!(GpuComp, water) == 304);
    assert!(offset_of!(GpuComp, lights) == 448);
};

/// The look's GPU state: its extra canvas targets, material arrays,
/// shading uniform and composite pass.
pub(crate) struct LookPath {
    pub(crate) look: Look,
    pub(crate) ambient: wgpu::TextureView,
    pub(crate) normal: wgpu::TextureView,
    pub(crate) base: wgpu::TextureView,
    pub(crate) surface: wgpu::TextureView,
    /// The height array (R8, 255 at the surface).
    pub(crate) height: wgpu::TextureView,
    /// Each layer's depth in metres (f32, storage), 0 without a height map.
    pub(crate) depths: wgpu::Buffer,
    pub(crate) shade: wgpu::Buffer,
    /// The sky-view table (`sky::VIEW_W` x `sky::VIEW_H`, Rgba32Float).
    sky_texture: wgpu::Texture,
    pub(crate) sky: wgpu::TextureView,
    uniform: wgpu::Buffer,
    layout: wgpu::BindGroupLayout,
    pipeline: wgpu::RenderPipeline,
}

/// The canvas views the composite reads.
pub(crate) struct CompositeInputs<'a> {
    pub(crate) water: crate::water::WaterFrame,
    pub(crate) near_water: &'a wgpu::TextureView,
    pub(crate) opaque: &'a [wgpu::TextureView; 4],
    pub(crate) water_time: f32,
    pub(crate) lit: &'a wgpu::TextureView,
    pub(crate) dist: &'a wgpu::TextureView,
    pub(crate) mask: &'a wgpu::TextureView,
    /// The lit lights, for fog in-scattering.
    pub(crate) lights: &'a [GpuFogLight],
    /// The sky's light, outdoors.
    pub(crate) sky: Option<&'a SkyLight>,
    /// The ray-traced tier's AO target (`(open, w)` in `Rg8Unorm`), `None` in `Tier::Raster`.
    pub(crate) rt_ao: Option<&'a wgpu::TextureView>,
}

impl LookPath {
    /// Creates the targets for a `canvas`-sized canvas and uploads `materials`.
    pub(crate) fn new(
        gpu: &Gpu,
        look: Look,
        canvas: (u32, u32),
        materials: &[MaterialMaps],
        rt: bool,
    ) -> Result<Self, RenderError> {
        let device = &gpu.device;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC;
        let ambient = canvas_target(device, "canvas indirect", canvas, AMBIENT_FORMAT, usage);
        let normal = canvas_target(device, "canvas normal", canvas, NORMAL_FORMAT, usage);
        let (base, surface, height, depths) = upload_materials(gpu, materials)?;
        let shade = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("look shade"),
            size: size_of::<GpuShade>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let uniform = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("look composite"),
            size: size_of::<GpuComp>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let texture = |binding, sample_type| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type,
                view_dimension: wgpu::TextureViewDimension::D2,
                multisampled: false,
            },
            count: None,
        };
        let float = wgpu::TextureSampleType::Float { filterable: false };
        let mut entries = vec![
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
            texture(1, float),
            texture(2, float),
            texture(3, float),
            texture(4, float),
            texture(5, wgpu::TextureSampleType::Uint),
            texture(6, float),
            texture(7, float),
            texture(8, float),
            texture(9, float),
            texture(10, float),
            texture(11, float),
        ];
        if rt {
            entries.push(texture(12, float));
        }
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("look composite"),
            entries: &entries,
        });
        let pipeline = composite_pipeline(device, &layout, rt)?;
        let sky_texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("sky view"),
            size: wgpu::Extent3d {
                width: u32::try_from(VIEW_W).expect("small"),
                height: u32::try_from(VIEW_H).expect("small"),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Rgba32Float,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let sky = sky_texture.create_view(&Default::default());
        Ok(Self {
            look,
            ambient,
            normal,
            base,
            surface,
            height,
            depths,
            shade,
            sky_texture,
            sky,
            uniform,
            layout,
            pipeline,
        })
    }

    /// Writes the shading uniform for the frame's environment.
    pub(crate) fn write_shade(
        &self,
        gpu: &Gpu,
        env: &oxel_core::Environment,
        sky: Option<&SkyLight>,
    ) {
        let mut shade = GpuShade::new(&self.look, env.ambient, sky);
        let outdoors = env.sky.map_or(0.0, |s| s.daylight);
        shade.sky[3] = env.weather.rain as f32 * outdoors;
        shade.ground[3] = env.weather.snow as f32 * outdoors;
        gpu.queue
            .write_buffer(&self.shade, 0, bytemuck::bytes_of(&shade));
    }

    /// Uploads a new sky-view table.
    pub(crate) fn write_sky(&self, gpu: &Gpu, sky: &SkyLight) {
        let texels: Vec<[f32; 4]> = sky.view.iter().map(|c| c.extend(1.0).to_array()).collect();
        gpu.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &self.sky_texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            bytemuck::cast_slice(&texels),
            wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(u32::try_from(VIEW_W * 16).expect("small")),
                rows_per_image: None,
            },
            wgpu::Extent3d {
                width: u32::try_from(VIEW_W).expect("small"),
                height: u32::try_from(VIEW_H).expect("small"),
                depth_or_array_layers: 1,
            },
        );
    }

    /// Tone maps and fogs the HDR canvas into `color`, and writes `prefog`
    /// without fog for the crawl metric.
    pub(crate) fn encode(
        &self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        proj: &Projection,
        env: &oxel_core::Environment,
        inputs: &CompositeInputs<'_>,
        targets: (&wgpu::TextureView, &wgpu::TextureView),
    ) {
        let lights = inputs.lights;
        let look = &self.look;
        let disc = libm::cosf(look.sun_size.to_radians());
        // The disc's radiance: the light it gives over the solid angle it fills.
        let solid = 2.0 * std::f32::consts::PI * (1.0 - disc).max(1e-6);
        let (mut sky, mut sun, mut sun_color, mut moon, mut moon_color, mut pole, mut extinction) = (
            [0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4], [0.0; 4],
        );
        // Indoors the look's exposure; under an open sky the sky's, from the
        // time of day alone, so day and night both read whatever the look.
        let mut exposure = look.exposure;
        if let (Some(s), Some(light)) = (env.sky, inputs.sky) {
            sky = [1.0, light.night, look.aerial, 0.0];
            sun = s.sun.as_vec3().extend(disc).to_array();
            sun_color = (light.sun_color / solid).extend(0.0).to_array();
            moon = s.moon.as_vec3().extend(disc).to_array();
            moon_color = (light.moon_color / solid).extend(0.0).to_array();
            let turn = (s.hour * std::f64::consts::TAU / 24.0) as f32;
            pole = s.pole.as_vec3().extend(turn).to_array();
            extinction = light.extinction.extend(0.0).to_array();
            exposure = light.exposure;
        }
        extinction[3] = inputs.water_time;
        let drawn = fog_density(look, env.fog);
        let fog = look.fog.filter(|_| drawn.is_some());
        let (fog_color, density) = drawn.unwrap_or(([0.0; 3], 0.0));
        let start = env.fog.map_or(0.0, |f| f.start.max(0.0));
        // Fog heights relative to the eye, in f64 first, so a far realm
        // position doesn't lose them.
        let outdoors = env.sky.map_or(0.0, |s| s.daylight);
        let base = fog.map_or(0.0, |f| (f.base - proj.eye.y) as f32)
            + (env.weather.fog_density as f32 - 1.0) * 0.15 * outdoors;
        let mut gpu_lights = [GpuFogLight::zeroed(); MAX_LIGHTS];
        for (slot, l) in gpu_lights.iter_mut().zip(lights) {
            *slot = *l;
        }
        let uniform = GpuComp {
            water: inputs.water,
            anchor: DMat4::from_quat(proj.anchor).as_mat4().to_cols_array_2d(),
            // Canvas origins and the focal length are a few thousand pixels at most.
            proj: [
                proj.origin.0 as f32,
                proj.origin.1 as f32,
                proj.focal as f32,
                look.ssao_radius,
            ],
            tone: [
                exposure,
                match look.tonemap {
                    Tonemap::Agx => 0.0,
                    Tonemap::Aces => 1.0,
                },
                look.saturation,
                look.contrast,
            ],
            fog: [fog_color[0], fog_color[1], fog_color[2], density],
            fog2: [
                fog.map_or(0.0, |f| f.falloff),
                base,
                fog.map_or(0.0, |f| f.scatter) * (1.0 + env.weather.rain as f32 * outdoors),
                look.ssao,
            ],
            fog3: [
                start,
                0.0,
                proj.eye.x.rem_euclid(32.0) as f32,
                proj.eye.z.rem_euclid(32.0) as f32,
            ],
            counts: [
                u32::try_from(lights.len().min(MAX_LIGHTS)).expect("at most 8"),
                u32::from(fog.is_some()),
                0,
                0,
            ],
            sky,
            sun,
            sun_color,
            moon,
            moon_color,
            pole,
            extinction,
            weather: [
                env.weather.rain as f32 * env.sky.map_or(0.0, |s| s.daylight),
                env.weather.snow as f32 * env.sky.map_or(0.0, |s| s.daylight),
                env.weather.ash as f32 * env.sky.map_or(0.0, |s| s.daylight),
                inputs.water_time,
            ],
            wind: env.weather.wind.as_vec3().extend(0.0).to_array(),
            lights: gpu_lights,
        };
        gpu.queue
            .write_buffer(&self.uniform, 0, bytemuck::bytes_of(&uniform));
        let view = |binding, view| wgpu::BindGroupEntry {
            binding,
            resource: wgpu::BindingResource::TextureView(view),
        };
        let mut entries = vec![
            wgpu::BindGroupEntry {
                binding: 0,
                resource: self.uniform.as_entire_binding(),
            },
            view(1, inputs.lit),
            view(2, &self.ambient),
            view(3, &self.normal),
            view(4, inputs.dist),
            view(5, inputs.mask),
            view(6, &self.sky),
            view(7, inputs.near_water),
            view(8, &inputs.opaque[0]),
            view(9, &inputs.opaque[1]),
            view(10, &inputs.opaque[2]),
            view(11, &inputs.opaque[3]),
        ];
        if let Some(rt_ao) = inputs.rt_ao {
            entries.push(view(12, rt_ao));
        }
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("look composite"),
            layout: &self.layout,
            entries: &entries,
        });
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
            label: Some("look composite"),
            color_attachments: &[target(targets.0), target(targets.1)],
            depth_stencil_attachment: None,
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
    }
}

fn canvas_target(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> wgpu::TextureView {
    device
        .create_texture(&wgpu::TextureDescriptor {
            label: Some(label),
            size: wgpu::Extent3d {
                width: size.0,
                height: size.1,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format,
            usage,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

/// Uploads the material arrays (one flat grey layer if there are none):
/// the base array (albedo and AO, sRGB) and the surface array (normal,
/// roughness, metallic, linear), the height array and the layers' depths.
fn upload_materials(gpu: &Gpu, materials: &[MaterialMaps]) -> Result<Materials, RenderError> {
    let fallback = [MaterialMaps::flat("grey", [128, 128, 128], 128, 0)];
    let materials = if materials.is_empty() {
        &fallback[..]
    } else {
        materials
    };
    let array = MaterialArray::build(materials).map_err(|e| RenderError::Format(e.to_string()))?;
    let base = upload_array(
        gpu,
        "material base",
        wgpu::TextureFormat::Rgba8UnormSrgb,
        &array.base,
    )?;
    let surface = upload_array(
        gpu,
        "material surface",
        wgpu::TextureFormat::Rgba8Unorm,
        &array.surface,
    )?;
    let height = upload_array(
        gpu,
        "material height",
        wgpu::TextureFormat::R8Unorm,
        &array.height,
    )?;
    let depths = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("material depths"),
        size: (array.depth.len() * size_of::<f32>()) as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    });
    gpu.queue
        .write_buffer(&depths, 0, bytemuck::cast_slice(&array.depth));
    Ok((base, surface, height, depths))
}

/// The material arrays: base, surface, height, and the depths buffer.
type Materials = (
    wgpu::TextureView,
    wgpu::TextureView,
    wgpu::TextureView,
    wgpu::Buffer,
);

fn upload_array(
    gpu: &Gpu,
    label: &str,
    format: wgpu::TextureFormat,
    levels: &[Vec<Vec<u8>>],
) -> Result<wgpu::TextureView, RenderError> {
    let bytes_per_texel = format
        .block_copy_size(None)
        .expect("an uncompressed colour format has a texel size");
    let layers = u32::try_from(levels.len())
        .map_err(|_| RenderError::Format("too many materials".into()))?;
    if layers > gpu.device.limits().max_texture_array_layers {
        return Err(RenderError::Format(format!(
            "{layers} material map sets exceed device array layer limit {}",
            gpu.device.limits().max_texture_array_layers
        )));
    }
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: MATERIAL_SIZE,
            height: MATERIAL_SIZE,
            depth_or_array_layers: layers,
        },
        mip_level_count: MATERIAL_MIPS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, mips) in (0..layers).zip(levels) {
        for (mip, bytes) in (0..MATERIAL_MIPS).zip(mips) {
            let edge = MATERIAL_SIZE >> mip;
            gpu.queue.write_texture(
                wgpu::TexelCopyTextureInfo {
                    texture: &texture,
                    mip_level: mip,
                    origin: wgpu::Origin3d {
                        x: 0,
                        y: 0,
                        z: layer,
                    },
                    aspect: wgpu::TextureAspect::All,
                },
                bytes,
                wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(edge * bytes_per_texel),
                    rows_per_image: Some(edge),
                },
                wgpu::Extent3d {
                    width: edge,
                    height: edge,
                    depth_or_array_layers: 1,
                },
            );
        }
    }
    Ok(texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    }))
}

fn composite_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    rt: bool,
) -> Result<wgpu::RenderPipeline, RenderError> {
    let base = concat!(
        include_str!("shaders/sun_debug.wgsl"),
        include_str!("shaders/water_optics.wgsl"),
        include_str!("shaders/composite.wgsl")
    );
    let source: std::borrow::Cow<'_, str> = if rt {
        std::borrow::Cow::Owned(crate::rt::composite_source(base)?)
    } else {
        std::borrow::Cow::Borrowed(base)
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("look composite"),
        source: wgpu::ShaderSource::Wgsl(source),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("look composite"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let target = Some(wgpu::ColorTargetState {
        format: CANVAS_FORMAT,
        blend: None,
        write_mask: wgpu::ColorWrites::ALL,
    });
    Ok(
        device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("look composite"),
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
        }),
    )
}

/// The AgX tone map with its default contrast curve, on linear Rec. 709
/// light, giving display-linear light: the CPU twin of `agx` in
/// shaders/look_composite.wgsl, for tests.
pub fn agx(c: [f32; 3]) -> [f32; 3] {
    let inset = [
        [0.856_627_15, 0.137_318_97, 0.111_898_21],
        [0.095_121_24, 0.761_242, 0.076_799_42],
        [0.048_251_61, 0.101_439_04, 0.811_302_37],
    ];
    let outset = [
        [1.127_100_6, -0.141_329_76, -0.141_329_76],
        [-0.110_606_64, 1.157_823_7, -0.110_606_64],
        [-0.016_493_94, -0.016_493_94, 1.251_936_4],
    ];
    // Column-major, as WGSL's mat3x3 takes them: column j is m[j].
    let mul = |m: [[f32; 3]; 3], v: [f32; 3]| {
        let mut out = [0.0; 3];
        for (j, col) in m.iter().enumerate() {
            for i in 0..3 {
                out[i] += col[i] * v[j];
            }
        }
        out
    };
    let (min_ev, max_ev) = (-12.473_93_f32, 4.026_069_f32);
    let v = mul(inset, c).map(|x| {
        let ev = oxel_core::libm::log2f(x.max(1e-10));
        let x = ((ev - min_ev) / (max_ev - min_ev)).clamp(0.0, 1.0);
        let x2 = x * x;
        let x4 = x2 * x2;
        15.5 * x4 * x2 - 40.14 * x4 * x + 31.96 * x4 - 6.868 * x2 * x + 0.4298 * x2 + 0.1191 * x
            - 0.002_32
    });
    mul(outset, v).map(|x| oxel_core::libm::powf(x.max(0.0), 2.2).clamp(0.0, 1.0))
}

/// The ACES filmic fit (Narkowicz 2015): the CPU twin of `aces` in
/// shaders/look_composite.wgsl.
pub fn aces(c: [f32; 3]) -> [f32; 3] {
    c.map(|x| {
        let x = x.max(0.0);
        ((x * (2.51 * x + 0.03)) / (x * (2.43 * x + 0.59) + 0.14)).clamp(0.0, 1.0)
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn tone_maps_are_monotonic_and_bounded() {
        for map in [agx, aces] {
            let mut last = -1.0;
            for i in 0..200 {
                let x = i as f32 * 0.1;
                let y = map([x, x, x]);
                assert!(y.iter().all(|c| (0.0..=1.0).contains(c)), "{x}: {y:?}");
                assert!(y[1] >= last, "{x}: {} < {last}", y[1]);
                last = y[1];
            }
            // Black stays near black; bright light nears white without clipping hue.
            assert!(map([0.0; 3])[1] < 0.01);
            assert!(map([20.0; 3])[1] > 0.9);
        }
    }

    #[test]
    fn agx_desaturates_bright_colours() {
        // A saturated red: dim it stays red, bright it moves towards white.
        let dim = agx([0.2, 0.02, 0.02]);
        let bright = agx([40.0, 4.0, 4.0]);
        let sat = |c: [f32; 3]| (c[0] - c[2]) / c[0].max(1e-6);
        assert!(sat(dim) > sat(bright), "{dim:?} {bright:?}");
        assert!(bright[2] > 0.3, "{bright:?}");
    }

    #[test]
    fn mid_grey_lands_mid_screen() {
        // 0.18 scene grey maps to a middle display value, not a palette step.
        let g = agx([0.18; 3])[1];
        assert!((0.12..0.3).contains(&g), "{g}");
        let g = aces([0.18; 3])[1];
        assert!((0.12..0.3).contains(&g), "{g}");
    }
}
