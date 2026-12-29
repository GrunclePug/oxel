//! The renderer: canvas targets, the world pass, the present pass and capture.

use bytemuck::{Pod, Zeroable};
use std::collections::{BTreeMap, BTreeSet};
use std::time::{Duration, Instant};

use oxel_anim::{AnimError, BonePose, Joint, Rig};
use oxel_asset::{
    AnimData, AssetSet, FontData, LAYER_SIZE, MIP_LEVELS, MeshData, TextureArray, UiAtlas,
};
use oxel_core::glam::{DMat3, DMat4, DQuat, DVec3, Mat4, Vec3, Vec3Swizzles, Vec4};
use oxel_core::{AnimState, CameraState, EntityKey, InstanceFlags, Skinned, Snapshot, Tick};

use crate::RenderError;
use crate::frame::{Frame, relative};
use crate::gpu::Gpu;
use crate::image::Image;
use crate::look::{AMBIENT_FORMAT, Look, LookPath, NORMAL_FORMAT};
use crate::shadow::{
    CASTER_PARTS, Caster, MAX_LIGHTS, MAX_SHADOWS, MeshFormat, Part, ShadowGroups, ShadowLight,
    ShadowMaps, Signature, SunCascade, assign_shadow_slots, choose_lights, face_views,
    level_for_size, shadow_level,
};
use crate::sky::{Atmosphere, SkyLight};
use crate::stabilize::{Projection, Stabilizer, StabilizerConfig, canvas_size, focal_length};
use crate::state::RenderState;
use crate::sun::{Basis, CASCADES, RADII};
use crate::terrain::{TERRAIN_MATERIALS, TERRAIN_SURFACES, Terrain, TerrainState};
use crate::timer::GpuTimer;
use crate::ui::{GpuUi, PortraitSubject, UiDrawList};
use oxel_core::libm;
use oxel_core::snapshot::Sky;

/// Colour format of the canvas: tone-mapped display colour, sRGB encoded.
pub const CANVAS_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8UnormSrgb;
// The lit target holds direct light in rgb; its alpha holds the opaque texel's
// world footprint, which the underwater composite reads to clamp fog distance.
const LIT_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba16Float;
const DIST_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const MASK_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R8Uint;
pub(crate) const DEPTH_FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
pub(crate) const NEAR: f64 = 0.05;
/// The viewmodel's near plane: a held lamp and the hands come close to the eye.
const VIEWMODEL_NEAR: f64 = 0.02;
/// The viewmodel's default vertical field of view, in degrees.
const VIEWMODEL_VFOV_DEG: f64 = 60.0;
/// The hold pose: the right arm brought in from the rest A-pose
/// and reached forward, the forearm straightened, so the right hand holds a
/// carried lamp's handle out in front, above where [`oxel_core::Carry::eye`]
/// puts the light, the fingers curled round it (45 degrees a joint about
/// their rest hinge). Keys as in an animation file: yaw, pitch and roll in
/// degrees, offsets from rest in the body's axes. The clavicle is held at
/// rest: it is the arm's root, and a clip that shrugs it would pull the
/// hand off the light, which stays where the hand is at rest.
const HOLD_POSE: [(&str, [f32; 3]); 18] = [
    ("clavicle_r", [0.0, 0.0, 0.0]),
    ("thumb_02_r", CURL),
    ("thumb_03_r", CURL),
    ("upperarm_r", [0.0, 85.0, 40.0]),
    ("lowerarm_r", [0.0, -30.0, 0.0]),
    ("hand_r", [0.0, 0.0, 0.0]),
    ("index_01_r", CURL),
    ("index_02_r", CURL),
    ("index_03_r", CURL),
    ("middle_01_r", CURL),
    ("middle_02_r", CURL),
    ("middle_03_r", CURL),
    ("ring_01_r", CURL),
    ("ring_02_r", CURL),
    ("ring_03_r", CURL),
    ("pinky_01_r", CURL),
    ("pinky_02_r", CURL),
    ("pinky_03_r", CURL),
];
/// One finger joint's curl in the hold pose.
const CURL: [f32; 3] = [26.0, -12.0, 38.0];
/// Light positions snap to a grid this many steps per metre.
const LIGHT_GRID: f64 = 16.0;

/// Surface-stable shading switches, for comparing against the baseline.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Shading {
    /// Evaluate lighting at texel centres.
    pub texel_snap: bool,
    /// Pick a whole mip level from the texel footprint (off: always level 0).
    pub mips: bool,
    /// March map sets' height fields (parallax occlusion and its
    /// self-shadow).
    pub parallax: bool,
}

impl Default for Shading {
    fn default() -> Self {
        Self {
            texel_snap: true,
            mips: true,
            parallax: true,
        }
    }
}

/// An offscreen display target, for capturing what the present pass shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct DisplayConfig {
    /// Width in display pixels.
    pub width: u32,
    /// Height in display pixels.
    pub height: u32,
    /// Blend canvas pixel borders over one display pixel instead of point sampling.
    pub sharp: bool,
}

/// A geometry omission for diagnostic profiling runs and correctness tests.
/// It takes effect when [`RenderConfig::profile`] is enabled.
/// Omitted geometry can expose other surfaces; differences are marginal costs,
/// not additive pass timings. Shadow casters remain present for terrain levels.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ProfileOmit {
    /// Skip visual terrain patches and their shore-height draws at these inclusive levels.
    TerrainLevels(u8, u8),
    /// Skip these models, including their shadow casters.
    Models(&'static [oxel_asset::ModelId]),
    /// Skip water draws; retain scene copies and CPU water preparation.
    Water,
    /// Skip skinned world bodies and viewmodels, including their shadow casters.
    SkinnedBodies,
}

/// Renderer settings.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RenderConfig {
    /// Internal (screen) width in pixels.
    pub width: u32,
    /// Internal (screen) height in pixels.
    pub height: u32,
    /// The vertical field of view the canvas margin is sized for.
    pub vfov: f64,
    /// The viewmodel's own vertical field of view.
    pub viewmodel_vfov: f64,
    /// The anchored canvas.
    pub stabilizer: StabilizerConfig,
    /// Surface-stable shading.
    pub shading: Shading,
    /// An offscreen display target, if any.
    pub display: Option<DisplayConfig>,
    /// Time GPU passes with timestamp queries. Each frame then waits for the GPU.
    pub profile: bool,
    /// Diagnostic world-stage timestamps, requiring profiling and adapter support.
    /// Disabled for normal profiling and all acceptance tour runs.
    pub profile_world: bool,
    /// Optional geometry omission for diagnostic profiling and correctness tests.
    pub profile_omit: Option<ProfileOmit>,
    /// Water shading and coverage diagnostics.
    pub water_debug: crate::WaterDebug,
    /// Light, tone map, ambient occlusion and fog settings (docs/rendering.md).
    pub look: Look,
    /// Whether terrain patches and foliage columns are built synchronously,
    /// each frame waiting for its selected patches and wanted columns so
    /// captures depend on the snapshot alone, or asynchronously, drawing a
    /// resident coarser patch and adding foliage as columns arrive.
    /// `None` picks synchronous for
    /// an offscreen [`Gpu`] (headless runs, tools and tests) and asynchronous
    /// for one opened for a window ([`Gpu::windowed`]).
    pub terrain_sync: Option<bool>,
    /// Requested lighting tier, or `None` to match the device's [`Gpu::tier`].
    /// Asking for [`crate::Tier::Rt`] on a [`crate::Tier::Raster`] device is
    /// rejected by [`Renderer::new`].
    pub tier: Option<crate::Tier>,
    /// CPU-enforced caps for the ray-traced tier's caster scene.
    pub rt_caps: crate::RtCaps,
}

impl Default for RenderConfig {
    fn default() -> Self {
        Self {
            width: 384,
            height: 216,
            vfov: 60f64.to_radians(),
            viewmodel_vfov: VIEWMODEL_VFOV_DEG.to_radians(),
            stabilizer: StabilizerConfig::default(),
            shading: Shading::default(),
            display: None,
            profile: false,
            profile_world: false,
            profile_omit: None,
            water_debug: crate::WaterDebug::Off,
            look: Look::default(),
            terrain_sync: None,
            tier: None,
            rt_caps: crate::RtCaps::default(),
        }
    }
}

impl RenderConfig {
    fn diagnostic_omission(&self) -> Option<ProfileOmit> {
        if self.profile {
            self.profile_omit
        } else {
            None
        }
    }
}

/// What a rendered frame did.
#[derive(Clone, Debug, PartialEq)]
pub struct FrameInfo {
    /// The tick of the later snapshot.
    pub tick: Tick,
    /// The camera the frame was drawn with.
    pub camera: CameraState,
    /// Exactly how the canvas was projected.
    pub projection: Projection,
    /// Whether the anchor changed this frame (always true with the stabilizer off).
    pub rebased: bool,
    /// Instances drawn.
    pub drawn: u32,
    /// Triangles the world and viewmodel passes drew, after culling and
    /// level choice (visible-triangle budget).
    pub triangles: u64,
    /// Triangles drawn into shadow faces and sun cascades this frame (cached
    /// ones cost nothing).
    pub shadow_triangles: u64,
    /// Shadow maps with any face redrawn this frame (cached ones are skipped).
    pub shadow_redraws: u32,
    /// Shadow faces redrawn this frame, of six per shadowed light: only the
    /// faces a changed caster reaches into.
    pub shadow_faces: u32,
    /// Sun cascades redrawn this frame, of four outdoors (cached ones are skipped).
    pub cascade_redraws: u32,
    /// Terrain patches selected about the eye (before frustum culling), and
    /// those drawn.
    pub terrain_patches: (u32, u32),
    /// Visible terrain patch counts by LOD, for route profiling.
    pub terrain_levels: Vec<(u8, usize)>,
    /// Selected terrain casters per sun cascade, before cache reuse.
    pub terrain_casters: Vec<usize>,
    /// The light holding each shadow slot, `None` where a slot is free.
    pub shadow_slots: [Option<EntityKey>; MAX_SHADOWS],
    /// The lights drawn this frame, in ascending key order.
    pub lit: Vec<EntityKey>,
    /// Skinned bodies posed this frame: sampled afresh, or reusing their
    /// last joint palette.
    pub posed: u32,
    /// Of those, the bodies whose sample tick and animation state hadn't
    /// changed, so they reused their last palette.
    pub palettes_reused: u32,
    /// CPU time spent on each stage.
    pub cpu: CpuTimes,
    /// GPU time of each pass, with [`RenderConfig::profile`] on an adapter that
    /// has timestamp queries.
    pub gpu: Option<GpuTimes>,
    /// Optional GPU coverage, terrain, models, bodies, and opaque-copy/water times.
    /// Present only with diagnostic world timing and inside-pass timestamp support.
    pub world_gpu: Option<[Duration; 5]>,
    /// GPU times of opaque scene copies and the water render pass, in that order.
    /// Present under the same conditions as [`Self::world_gpu`].
    pub water_gpu: Option<[Duration; 2]>,
}

/// CPU time per stage of [`Renderer::render`].
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct CpuTimes {
    /// Foliage streaming and visible-instance assembly (part of preparation).
    pub foliage: Duration,
    /// Terrain selection, streaming and cascade signatures (part of preparation).
    pub terrain: Duration,
    /// Instance culling, posing, batching and shadow meshes (part of preparation).
    pub instances: Duration,
    /// Interpolating the snapshots.
    pub interpolate: Duration,
    /// Stabilizing the camera, placing lights, culling and choosing LODs.
    pub prepare: Duration,
    /// Writing buffers, encoding the passes and submitting them.
    pub encode: Duration,
    /// Preparing and encoding water draws (part of encoding).
    pub water: Duration,
}

/// GPU time per pass group.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct GpuTimes {
    /// Shadow maps (zero when every map was cached).
    pub shadows: Duration,
    /// The world pass.
    pub world: Duration,
    /// Palette and fog, plus the offscreen display target's present if there is one.
    pub composite: Duration,
}

// Matches `VertexIn` in shaders/world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    uv: [f32; 2],
    tangent: [f32; 3],
    bitangent: [f32; 3],
    layer: u32,
    flags: u32,
}

// Byte layout of world.wgsl VertexIn.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuVertex>() == 76);
    assert!(offset_of!(GpuVertex, pos) == 0);
    assert!(offset_of!(GpuVertex, normal) == 12);
    assert!(offset_of!(GpuVertex, color) == 24);
    assert!(offset_of!(GpuVertex, uv) == 36);
    assert!(offset_of!(GpuVertex, tangent) == 44);
    assert!(offset_of!(GpuVertex, bitangent) == 56);
    assert!(offset_of!(GpuVertex, layer) == 68);
    assert!(offset_of!(GpuVertex, flags) == 72);
};

// Matches `SkinVertexIn` in shaders/skin.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuSkinVertex {
    pos: [f32; 3],
    normal: [f32; 3],
    color: [f32; 3],
    joints: [u16; 4],
    weights: [f32; 4],
    surface: u32,
    uv: [f32; 2],
    tangent: [f32; 3],
    bitangent: [f32; 3],
    layer: u32,
}

// Byte layout of skin.wgsl SkinVertexIn.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuSkinVertex>() == 100);
    assert!(offset_of!(GpuSkinVertex, pos) == 0);
    assert!(offset_of!(GpuSkinVertex, normal) == 12);
    assert!(offset_of!(GpuSkinVertex, color) == 24);
    assert!(offset_of!(GpuSkinVertex, joints) == 36);
    assert!(offset_of!(GpuSkinVertex, weights) == 44);
    assert!(offset_of!(GpuSkinVertex, surface) == 60);
    assert!(offset_of!(GpuSkinVertex, uv) == 64);
    assert!(offset_of!(GpuSkinVertex, tangent) == 72);
    assert!(offset_of!(GpuSkinVertex, bitangent) == 84);
    assert!(offset_of!(GpuSkinVertex, layer) == 96);
};

/// `GpuSkinVertex`'s attributes, at offsets 0, 12, 24, 36, 44, 60, 64, 72,
/// 84 and 96 bytes.
const SKIN_ATTRIBUTES: [wgpu::VertexAttribute; 10] = wgpu::vertex_attr_array![
    0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Uint16x4, 4 => Float32x4, 5 => Uint32,
    6 => Float32x2, 7 => Float32x3, 8 => Float32x3, 9 => Uint32
];

/// Linear colour of a body vertex whose material isn't in the asset set
/// (#b8876a): drawn untextured in this colour.
const BODY_COLOR: [f32; 3] = [0.479, 0.242, 0.144];

/// A skinned body on the GPU: its levels of detail like a model's, and what
/// posing it needs.
struct GpuBody {
    /// The body in the outfit its file names.
    dress: Dressing,
    /// The garments that outfit wears ([`oxel_core::Garments`]' bits).
    outfit: u64,
    /// Every part packed side by side, to draw other garment sets from;
    /// `None` for a body with no garments.
    wardrobe: Option<GpuWardrobe>,
    /// The other garment sets drawn so far, built from the wardrobe the
    /// first frame each is asked for.
    dressings: BTreeMap<u64, Dressing>,
    center: Vec3,
    radius: f32,
    rig: Rig,
    inverse_bind: Vec<Joint>,
    /// The hold pose's bones and their local poses: the right arm from the
    /// shoulder down.
    hold: Vec<(usize, BonePose)>,
    /// The hold pose with the held arm's ancestors at rest too.
    steady: Vec<(usize, BonePose)>,
    /// Each bone's bind (rest model-space) transform: a palette joint times
    /// it gives the bone's posed transform in the body's space.
    bind: Vec<DMat4>,
    /// Bone names, for attachments.
    bones: Vec<String>,
}

/// A body dressed in one set of garments: its levels of detail
/// like a model's, their triangles in slices for the shadow faces, and the
/// full-detail level's arm triangles for the viewmodel.
struct Dressing {
    lods: Vec<(f32, Option<GpuMesh>)>,
    slices: Vec<SliceLevel>,
    arms: Option<GpuMesh>,
    /// Per level in `slices` order: opaque-only index buffer (`BLAS_INPUT`)
    /// and index count for the RT tier (cutout parts such as hair and lashes
    /// left out). Empty in the raster tier.
    rt_solid: Vec<Option<(wgpu::Buffer, u32)>>,
}

/// A body's [`oxel_asset::body::Wardrobe`] with its vertices packed: each
/// level's base vertex in the body vertex buffer.
struct GpuWardrobe {
    wardrobe: oxel_asset::body::Wardrobe,
    base_vertex: Vec<i32>,
    lods: Vec<oxel_asset::BodyLodData>,
    arm_bones: Vec<bool>,
}

impl GpuBody {
    /// How to draw it wearing `garments`: its own outfit for `None`, a set
    /// equal to it, or a set not built yet (see [`Renderer::dress_bodies`]),
    /// together with the resolved garment key.
    fn dressing_with_key(&self, garments: Option<oxel_core::Garments>) -> (u64, &Dressing) {
        match garments {
            Some(g) if g.0 != self.outfit => match self.dressings.get(&g.0) {
                Some(d) => (g.0, d),
                None => (self.outfit, &self.dress),
            },
            _ => (self.outfit, &self.dress),
        }
    }

    fn dressing(&self, garments: Option<oxel_core::Garments>) -> &Dressing {
        self.dressing_with_key(garments).1
    }
}

/// How a skinned body holds a carried light.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Hold {
    /// Not at all: the clip plays everywhere.
    None,
    /// The right arm from the shoulder down; the rest plays the clip.
    Arm,
    /// The arm, and every bone it hangs from at rest.
    Steady,
}

impl Hold {
    fn of(flags: InstanceFlags) -> Self {
        if !flags.contains(InstanceFlags::HOLD) {
            Self::None
        } else if flags.contains(InstanceFlags::STEADY) {
            Self::Steady
        } else {
            Self::Arm
        }
    }
}

/// The `debug_mask` bit the viewmodel pass writes (bit 1).
const MASK_VIEWMODEL: u32 = 2;

// Matches `InstanceData` in shaders/world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuInstance {
    rel_from_model: [[f32; 4]; 4],
    params: [u32; 4],
}

// Byte layout of world.wgsl InstanceData.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuInstance>() == 80);
    assert!(offset_of!(GpuInstance, rel_from_model) == 0);
    assert!(offset_of!(GpuInstance, params) == 64);
};

// Matches `Light` in shaders/world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuLight {
    pos_radius: [f32; 4],
    color: [f32; 4],
}

// Byte layout of world.wgsl Light.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuLight>() == 32);
    assert!(offset_of!(GpuLight, pos_radius) == 0);
    assert!(offset_of!(GpuLight, color) == 16);
};

// Matches `Frame` in shaders/world.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFrame {
    clip_from_rel: [[f32; 4]; 4],
    settings: [u32; 4],
    faces: [[[f32; 4]; 4]; 6],
    lights: [GpuLight; MAX_LIGHTS],
    /// xyz: toward the key light (sun or moon); w: 1 when outdoors.
    sun_dir: [f32; 4],
    /// rgb: the key light at the ground; w: 1 when it casts shadows here.
    sun_color: [f32; 4],
    /// The cascades' light frame: across, up and along the light.
    sun_right: [f32; 4],
    sun_up: [f32; 4],
    sun_along: [f32; 4],
    /// Each cascade: xyz camera-relative centre, w half-width.
    cascades: [[f32; 4]; CASCADES],
    /// x: tangent of the sun's angular radius; y: the pass's focal length in
    /// canvas pixels, for choosing mips.
    // Disc tangent, focal length in pixels, solar elevation sine.
    sun_params: [f32; 4],
    /// x: water diagnostic mode for the opaque receiver overlays.
    sun_debug: [u32; 4],
    foliage_columns: [[u32; 4]; 16],
}

// Byte layout of world.wgsl Frame.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuFrame>() == 1152);
    assert!(offset_of!(GpuFrame, clip_from_rel) == 0);
    assert!(offset_of!(GpuFrame, settings) == 64);
    assert!(offset_of!(GpuFrame, faces) == 80);
    assert!(offset_of!(GpuFrame, lights) == 464);
    assert!(offset_of!(GpuFrame, sun_dir) == 720);
    assert!(offset_of!(GpuFrame, sun_color) == 736);
    assert!(offset_of!(GpuFrame, sun_right) == 752);
    assert!(offset_of!(GpuFrame, sun_up) == 768);
    assert!(offset_of!(GpuFrame, sun_along) == 784);
    assert!(offset_of!(GpuFrame, cascades) == 800);
    assert!(offset_of!(GpuFrame, sun_params) == 864);
    assert!(offset_of!(GpuFrame, sun_debug) == 880);
    assert!(offset_of!(GpuFrame, foliage_columns) == 896);
};

// Matches `PortraitFrame` in shaders/portrait.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPortraitFrame {
    clip_from_world: [[f32; 4]; 4],
    eye_pos: [f32; 4],
}

// Byte layout of portrait.wgsl PortraitFrame.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuPortraitFrame>() == 80);
    assert!(offset_of!(GpuPortraitFrame, clip_from_world) == 0);
    assert!(offset_of!(GpuPortraitFrame, eye_pos) == 64);
};

const PORTRAIT_W: u32 = 256;
const PORTRAIT_H: u32 = 256;
const PORTRAIT_MAX_INSTANCES: u64 = 16;
const PORTRAIT_MAX_JOINTS: u64 = 256;

/// Cached offscreen 3D studio portrait pass sampled by the UI pass (`tex == 2`).
struct PortraitPass {
    _color_tex: wgpu::Texture,
    color_view: wgpu::TextureView,
    _depth_tex: wgpu::Texture,
    depth_view: wgpu::TextureView,
    frame_buf: wgpu::Buffer,
    instance_buf: wgpu::Buffer,
    joint_buf: wgpu::Buffer,
    _sampler: wgpu::Sampler,
    bind_group: wgpu::BindGroup,
    static_pipeline: wgpu::RenderPipeline,
    skin_pipeline: wgpu::RenderPipeline,
    cached: Option<PortraitSubject>,
}

impl PortraitPass {
    fn new(
        device: &wgpu::Device,
        textures: &wgpu::TextureView,
        look: &LookPath,
        world_attrs: &[wgpu::VertexAttribute],
        skin_attrs: &[wgpu::VertexAttribute],
    ) -> Self {
        let color_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui portrait color"),
            size: wgpu::Extent3d {
                width: PORTRAIT_W,
                height: PORTRAIT_H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: CANVAS_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let color_view = color_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let depth_tex = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("ui portrait depth"),
            size: wgpu::Extent3d {
                width: PORTRAIT_W,
                height: PORTRAIT_H,
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: DEPTH_FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
            view_formats: &[],
        });
        let depth_view = depth_tex.create_view(&wgpu::TextureViewDescriptor::default());
        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("ui portrait frame"),
            size: size_of::<GpuPortraitFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instance_buf = instance_buffer(device, PORTRAIT_MAX_INSTANCES);
        let joint_buf = joint_buffer(device, PORTRAIT_MAX_JOINTS);
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("ui portrait map sampler"),
            mag_filter: wgpu::FilterMode::Linear,
            min_filter: wgpu::FilterMode::Linear,
            mipmap_filter: wgpu::MipmapFilterMode::Linear,
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            ..Default::default()
        });
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("ui portrait layout"),
            entries: &[
                buffer_entry(
                    0,
                    wgpu::ShaderStages::VERTEX_FRAGMENT,
                    wgpu::BufferBindingType::Uniform,
                ),
                buffer_entry(
                    1,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
                wgpu::BindGroupLayoutEntry {
                    binding: 2,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 3,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 4,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 5,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: true },
                        view_dimension: wgpu::TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                buffer_entry(
                    6,
                    wgpu::ShaderStages::VERTEX,
                    wgpu::BufferBindingType::Storage { read_only: true },
                ),
            ],
        });
        let bind_group = device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("ui portrait bind group"),
            layout: &layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: frame_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: instance_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 2,
                    resource: wgpu::BindingResource::TextureView(textures),
                },
                wgpu::BindGroupEntry {
                    binding: 3,
                    resource: wgpu::BindingResource::Sampler(&sampler),
                },
                wgpu::BindGroupEntry {
                    binding: 4,
                    resource: wgpu::BindingResource::TextureView(&look.base),
                },
                wgpu::BindGroupEntry {
                    binding: 5,
                    resource: wgpu::BindingResource::TextureView(&look.surface),
                },
                wgpu::BindGroupEntry {
                    binding: 6,
                    resource: joint_buf.as_entire_binding(),
                },
            ],
        });
        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("ui portrait"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shaders/portrait.wgsl").into()),
        });
        let pipe_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("ui portrait pipeline layout"),
            bind_group_layouts: &[Some(&layout)],
            immediate_size: 0,
        });
        let make_pipe = |label, entry, stride, attributes| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&pipe_layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes,
                    })],
                    compilation_options: Default::default(),
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some("fs_portrait"),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: CANVAS_FORMAT,
                        blend: None,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                    compilation_options: Default::default(),
                }),
                primitive: wgpu::PrimitiveState {
                    topology: wgpu::PrimitiveTopology::TriangleList,
                    cull_mode: None,
                    ..Default::default()
                },
                depth_stencil: Some(wgpu::DepthStencilState {
                    format: DEPTH_FORMAT,
                    depth_write_enabled: Some(true),
                    depth_compare: Some(wgpu::CompareFunction::Less),
                    stencil: Default::default(),
                    bias: Default::default(),
                }),
                multisample: Default::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let static_pipeline = make_pipe(
            "ui portrait static",
            "vs_portrait_static",
            size_of::<GpuVertex>() as u64,
            world_attrs,
        );
        let skin_pipeline = make_pipe(
            "ui portrait skinned",
            "vs_portrait_skinned",
            size_of::<GpuSkinVertex>() as u64,
            skin_attrs,
        );
        Self {
            _color_tex: color_tex,
            color_view,
            _depth_tex: depth_tex,
            depth_view,
            frame_buf,
            instance_buf,
            joint_buf,
            _sampler: sampler,
            bind_group,
            static_pipeline,
            skin_pipeline,
            cached: None,
        }
    }
}

// Matches `Present` in shaders/present.wgsl.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuPresent {
    h: [[f32; 4]; 3],
    place: [f32; 4],
    sizes: [f32; 4],
}

// Byte layout of present.wgsl Present.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuPresent>() == 80);
    assert!(offset_of!(GpuPresent, h) == 0);
    assert!(offset_of!(GpuPresent, place) == 48);
    assert!(offset_of!(GpuPresent, sizes) == 64);
};

/// A model's levels of detail on the GPU: `(below_px, mesh or nothing)`.
struct GpuModel {
    lods: Vec<(f32, Option<GpuMesh>)>,
    center: Vec3,
    radius: f32,
    origin_radius: f64,
    /// True when every vertex across all non-empty LODs is emissive (so
    /// floating flames and lamps never cast ambient occlusion).
    emissive_only: bool,
}

/// A coarser level applies below its `below_px`; going back to a finer one
/// waits until the model is this much larger, so models near a threshold
/// don't flicker between levels.
const LOD_HYSTERESIS: f32 = 1.15;

/// Animation sampling bands: a body at least `from` metres from
/// the camera is posed every `step` ticks, 60, 20, 10 and 5 Hz. The first
/// band samples at the fractional render tick; the others at whole ticks
/// snapped to their step, so far bodies step like sprites.
const ANIM_BANDS: [(f64, u64); 4] = [(0.0, 1), (8.0, 3), (20.0, 6), (40.0, 12)];

/// A farther band applies from its `from`; going back to a nearer one waits
/// until the body is this much closer, as mesh levels do.
const BAND_HYSTERESIS: f64 = 1.15;

/// A skinned instance's last pose: its band, what it was sampled from, and
/// the palette, kept so an unchanged sample reuses the palette.
struct PoseCache {
    band: usize,
    /// The sample tick's bits: whole for stepped bands, fractional for the first.
    tick: u64,
    skinned: Skinned,
    /// How it was posed holding a carried light.
    hold: Hold,
    joints: Vec<Joint>,
    /// The palette's signature, for the shadow cache.
    signature: u64,
    /// Each level the shadow faces drew it at, posed.
    shadow_levels: Vec<PosedLevel>,
}

/// How strongly a light the viewmodel carries lights the viewmodel itself.
/// Its inverse-square falloff a hand's breadth from the emitter
/// would make it some sixty times brighter on the hand than a torch two
/// metres off and clip the arm and lantern white; at 3 % it is a fill about
/// as bright as the room's lights, and the hand keeps its shading.
const CARRIED_FILL: f32 = 0.03;

/// The viewmodel pass's copy of the frame's lights, `keys` giving each
/// light's entity in order: none casts a shadow on the viewmodel, and a
/// light whose entity is itself drawn in the viewmodel (the carried lamp)
/// reaches it only at [`CARRIED_FILL`], directly and bounced alike. Other
/// lights, however close, are unchanged.
fn viewmodel_lights(
    lights: &mut [GpuLight],
    keys: &[EntityKey],
    viewmodel: &[oxel_core::Instance],
) {
    for (i, light) in lights.iter_mut().enumerate() {
        light.color[3] = -1.0;
        if keys
            .get(i)
            .is_some_and(|k| viewmodel.iter().any(|v| v.key == *k))
        {
            for c in &mut light.color[..3] {
                *c *= CARRIED_FILL;
            }
        }
    }
}

const BODY_SLICES: usize = 8;

/// A body level's triangles cut into slices of its rest pose's height, for
/// the shadow faces: each face draws only the slices whose posed
/// bounds reach into it.
struct SliceLevel {
    /// The level's first index, to find it by its mesh.
    first_index: u32,
    /// Each slice's (first index, index count).
    ranges: [(u32, u32); BODY_SLICES],
    /// The level's vertices: rest position, joints and weights.
    vertices: Vec<([f32; 3], [u16; 4], [f32; 4])>,
    /// The vertices each slice's triangles use.
    used: Vec<Vec<u32>>,
}

/// A body level posed for the shadow faces: its vertices' posed positions
/// in the body's space, and each slice's bounds around them.
struct PosedLevel {
    first_index: u32,
    positions: Vec<[f32; 3]>,
    bounds: [Vec4; BODY_SLICES],
}

impl SliceLevel {
    /// Cuts `level`'s triangles into slices by the height of their centres,
    /// in place, and records the slices for indices starting at `first_index`.
    fn cut(level: &oxel_asset::BodyLevel, triangles: &mut [[u32; 3]], first_index: u32) -> Self {
        let y = |v: u32| level.positions.get(index(v)).map_or(0.0, |p| p[1]);
        let (lo, hi) = level
            .positions
            .iter()
            .fold((f32::INFINITY, f32::NEG_INFINITY), |(lo, hi), p| {
                (lo.min(p[1]), hi.max(p[1]))
            });
        let slice = |t: &[u32; 3]| {
            let c = (y(t[0]) + y(t[1]) + y(t[2])) / 3.0;
            // The slice boundaries below the centre.
            (1..BODY_SLICES)
                .filter(|&s| c >= lo + (hi - lo) * s as f32 / BODY_SLICES as f32)
                .count()
        };
        triangles.sort_by_key(slice);
        let mut ranges = [(0, 0); BODY_SLICES];
        let mut used = vec![BTreeSet::new(); BODY_SLICES];
        for (i, t) in triangles.iter().enumerate() {
            let s = slice(t);
            if ranges[s].1 == 0 {
                ranges[s].0 = first_index + 3 * u32::try_from(i).expect("indices fit in u32");
            }
            ranges[s].1 += 3;
            used[s].extend(t.iter().copied());
        }
        let vertices = level
            .positions
            .iter()
            .zip(&level.joints)
            .zip(&level.weights)
            .map(|((&p, &j), &w)| (p, j, w))
            .collect();
        Self {
            first_index,
            ranges,
            vertices,
            used: used.into_iter().map(|s| s.into_iter().collect()).collect(),
        }
    }

    /// The level posed by `palette`, as the skinning shader poses it, with
    /// each slice's bounding sphere in the body's space (xyz centre, w
    /// radius; zero for an empty slice).
    fn pose(&self, palette: &[Joint]) -> PosedLevel {
        let positions: Vec<[f32; 3]> = self
            .vertices
            .iter()
            .map(|(p, joints, weights)| {
                let rest = Vec3::from_array(*p).extend(1.0);
                joints
                    .iter()
                    .zip(weights)
                    .fold(Vec3::ZERO, |acc, (&j, &w)| {
                        let m = palette
                            .get(usize::from(j))
                            .map_or(Mat4::IDENTITY, Mat4::from_cols_array_2d);
                        acc + (m * rest).truncate() * w
                    })
                    .to_array()
            })
            .collect();
        let mut bounds = [Vec4::ZERO; BODY_SLICES];
        for (slot, used) in bounds.iter_mut().zip(&self.used) {
            let posed: Vec<Vec3> = used
                .iter()
                .filter_map(|&v| positions.get(index(v)).copied().map(Vec3::from_array))
                .collect();
            if posed.is_empty() {
                continue;
            }
            let (lo, hi) = posed.iter().fold(
                (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
                |(lo, hi), &p| (lo.min(p), hi.max(p)),
            );
            let center = (lo + hi) * 0.5;
            let radius = posed
                .iter()
                .map(|&p| (p - center).length())
                .fold(0.0, f32::max);
            // A centimetre of slack for rounding.
            *slot = center.extend(radius + 0.01);
        }
        PosedLevel {
            first_index: self.first_index,
            positions,
            bounds,
        }
    }
}

#[derive(Clone, Copy)]
struct GpuMesh {
    first_index: u32,
    index_count: u32,
    base_vertex: i32,
    parts: [Part; crate::shadow::CASTER_PARTS],
    /// Whether any non-empty part has textured cutout or dither vertices that
    /// may discard fragments during shading.
    has_coverage: bool,
    /// Solid-only AO geometry classification (RT tier only).
    solid: crate::rt::SolidGeometry,
}

impl GpuMesh {
    fn caster(
        self,
        instance: u32,
        inst: &oxel_core::Instance,
        light: DVec3,
        signature: u64,
    ) -> Caster {
        let mut parts = self.parts;
        for part in &mut parts {
            let b = part.sphere;
            let center = inst.pos + inst.rot * (b.truncate().as_dvec3() * f64::from(inst.scale));
            part.sphere = (center - light).as_vec3().extend(b.w * inst.scale);
            part.axes = part.axes.map(|axes| {
                axes.map(|a| (inst.rot * (a.as_dvec3() * f64::from(inst.scale))).as_vec3())
            });
            // A fading instance is dithered out of the shadows too.
            part.solid &= inst.fade == 0;
        }
        Caster {
            instance,
            instance_count: 1,
            base_vertex: self.base_vertex,
            parts,
            signature,
        }
    }
}

struct Target {
    texture: wgpu::Texture,
    view: wgpu::TextureView,
}

/// Depth prepass and `Equal`-depth shading pipelines for the ray-traced tier
/// only (docs/rendering.md), so every visible pixel is shaded and
/// traced once while the raster tier stays bit-identical.
struct RtPipelines {
    terrain_depth: wgpu::RenderPipeline,
    world_depth: wgpu::RenderPipeline,
    skin_depth: wgpu::RenderPipeline,
    terrain_shade: wgpu::RenderPipeline,
    /// Pure-opaque, non-fading world batches (`@early_depth_test(force)` + stencil-once).
    world_shade_opaque: wgpu::RenderPipeline,
    /// Cutout, dither, foliage, or fading world batches (late stencil-once so
    /// discarded holes never increment stencil and block an opaque winner).
    world_shade_cutout: wgpu::RenderPipeline,
    /// Skinned bodies (late stencil-once so cutout hair/lashes never block an opaque winner).
    skin_shade: wgpu::RenderPipeline,
}

/// Draws snapshots into an offscreen canvas, and presents it.
pub struct Renderer {
    config: RenderConfig,
    canvas: (u32, u32),
    lit: Target,
    color: Target,
    prefog: Target,
    dist: Target,
    mask: Target,
    depth: Target,
    display: Option<Target>,
    world_pipeline: wgpu::RenderPipeline,
    foliage_depth_pipeline: wgpu::RenderPipeline,
    foliage_shade_pipeline: wgpu::RenderPipeline,
    world_layout: wgpu::BindGroupLayout,
    world_group: wgpu::BindGroup,
    frame_buf: wgpu::Buffer,
    vm_frame_buf: wgpu::Buffer,
    vm_world_group: wgpu::BindGroup,
    vm_skin_group: wgpu::BindGroup,
    instance_buf: wgpu::Buffer,
    instance_capacity: u64,
    texture_view: wgpu::TextureView,
    sampler: wgpu::Sampler,
    present_pipeline: wgpu::RenderPipeline,
    // The present pipeline for a window surface whose format isn't the canvas's.
    surface_pipeline: Option<(wgpu::TextureFormat, wgpu::RenderPipeline)>,
    present_layout: wgpu::BindGroupLayout,
    present_buf: wgpu::Buffer,
    vertex_buf: wgpu::Buffer,
    index_buf: wgpu::Buffer,
    models: Vec<GpuModel>,
    skin_pipeline: wgpu::RenderPipeline,
    skin_layout: wgpu::BindGroupLayout,
    skin_group: wgpu::BindGroup,
    skin_vertex_buf: wgpu::Buffer,
    skin_index_buf: wgpu::Buffer,
    /// The body indices `skin_index_buf` holds, extended as garment sets
    /// are first drawn.
    skin_indices: Vec<u32>,
    joint_buf: wgpu::Buffer,
    joint_capacity: u64,
    bodies: Vec<GpuBody>,
    anims: Vec<AnimData>,
    joint_staging: Vec<Joint>,
    /// Bodies posed on the CPU for the shadow faces, this frame's.
    posed_buf: wgpu::Buffer,
    posed_staging: Vec<[f32; 3]>,
    lod_state: BTreeMap<EntityKey, usize>,
    pose_state: BTreeMap<EntityKey, PoseCache>,
    /// Bands resumed from a save ([`Renderer::resume`]), for bodies with no
    /// pose kept yet; emptied by the next frame.
    resumed_bands: BTreeMap<EntityKey, usize>,
    /// Where each bone-attached instance was placed last frame.
    attach_state: BTreeMap<EntityKey, (DVec3, DQuat)>,
    light_state: BTreeMap<EntityKey, DVec3>,
    /// The light holding each shadow slot last frame.
    shadow_slots: [Option<EntityKey>; MAX_SHADOWS],
    /// The lights drawn last frame, for the hold margin.
    lit_lights: Vec<EntityKey>,
    shadows: ShadowMaps,
    shadow_groups: ShadowGroups,
    stabilizer: Stabilizer,
    last: Option<Projection>,
    staging: Vec<GpuInstance>,
    frame_timer: Option<GpuTimer>,
    world_timer: Option<GpuTimer>,
    present_timer: Option<GpuTimer>,
    /// The material maps, extra canvas targets and composite pass.
    look: LookPath,
    /// The atmosphere's tables, built for the outdoor scene's haze.
    atmosphere: Option<Atmosphere>,
    /// The sky drawn and the light it gives: kept while the snapshot's sky is
    /// the same (it steps once a game minute, `Sky::at`), so the light is
    /// rebuilt only when the sky moves and depends on the snapshot alone.
    sky_state: Option<(Sky, SkyLight)>,
    /// The daylight (`Sky::daylight`, as bits) of the sky-view table last
    /// uploaded, so a dimmed table is uploaded only when it changes.
    sky_drawn: Option<u32>,
    ui_gpu: GpuUi,
    ui_list: Option<UiDrawList>,
    ui_font: FontData,
    ui_icons: UiAtlas,
    portrait: PortraitPass,
    /// Terrain and water, drawn in the world pass.
    terrain_pipeline: wgpu::RenderPipeline,
    water_pipeline: wgpu::RenderPipeline,
    water_near_pipeline: wgpu::RenderPipeline,
    water: crate::water::WaterPass,
    water_bodies: oxel_water::Water,
    snapshot_water: Option<std::sync::Arc<oxel_water::WaterScene>>,
    terrain: Option<TerrainState>,
    /// The ray-traced tier's caster scene, on an `Rt` device.
    rt: Option<crate::rt::RtScene>,
    /// The ray-traced tier's depth-prepass and `Equal`-depth shading pipelines.
    rt_pipelines: Option<RtPipelines>,
    /// The ray-traced tier's ambient occlusion target (`(open, w)` in `Rg8Unorm`).
    rt_ao: Option<Target>,
    /// Counts `set_terrain` calls; joins the cascade signatures, so a new
    /// field with the same patch keys still redraws them.
    terrain_generation: u64,
    sun_foliage: [SunFoliage; CASCADES],
    /// Every material's map set layer, for terrain materials.
    material_layers: Vec<(u32, u32)>,
}

/// Appends `instance` to the frame's instances and returns its index.
fn push_instance(staging: &mut Vec<GpuInstance>, instance: GpuInstance) -> u32 {
    staging.push(instance);
    u32::try_from(staging.len() - 1).expect("instance count fits in u32")
}

/// `inst` as a shadow face draws it: placed relative to `origin`, the light
/// or the cascade's centre, not the eye. A cached face then holds what its
/// signature names and nothing of where the eye was when it was drawn, so
/// redrawing it later, as a loaded run does, gives the same texels.
fn shadow_instance(inst: &oxel_core::Instance, origin: DVec3, params: [u32; 4]) -> GpuInstance {
    let (offset, rot) = relative(inst, origin);
    GpuInstance {
        rel_from_model: Mat4::from_scale_rotation_translation(Vec3::splat(inst.scale), rot, offset)
            .to_cols_array_2d(),
        params,
    }
}

/// A static caster's signature in a sun cascade: its key, model, shadow
/// mesh and placement.
fn static_signature(inst: &oxel_core::Instance, model: u64, mesh: GpuMesh) -> u64 {
    let mut sig = Signature::default();
    sig.add(inst.key.0);
    sig.add(model);
    sig.add(u64::from(mesh.first_index));
    for c in inst.pos.to_array().into_iter().chain(inst.rot.to_array()) {
        sig.add(c.to_bits());
    }
    sig.add(u64::from(inst.scale.to_bits()));
    sig.add(u64::from(inst.fade));
    sig.value()
}

fn sun_cascades(sky: Option<Sky>, eye: DVec3, categories: bool) -> Vec<SunCascade> {
    let Some(sky) = sky else {
        return Vec::new();
    };
    let to_key = if sky.sun.y >= 0.0 { sky.sun } else { sky.moon };
    let basis = Basis::toward(to_key);
    let mut light_sig = Signature::default();
    for c in basis.dir.to_array() {
        light_sig.add(c.to_bits());
    }
    RADII
        .into_iter()
        .enumerate()
        .map(|(i, radius)| {
            let cascade = crate::sun::cascade(&basis, eye, radius);
            let mut sig = Signature::default();
            sig.add(light_sig.value());
            sig.add(i as u64);
            // The caster view changes the representation of cached depths.
            sig.add(u64::from(categories));
            for c in cascade.cell {
                sig.add(c.cast_unsigned());
            }
            SunCascade {
                clip_from_light: cascade.clip_from_light(&basis),
                dir: basis.dir.as_vec3(),
                basis,
                cascade,
                signature: sig.value(),
                casters: Vec::new(),
                skinned: Vec::new(),
            }
        })
        .collect()
}

/// Pack adjacent `STATIC` non-foliage draws of the same mesh into instanced
/// calls without reordering across other draws, and pack foliage draws after
/// them sorted front-to-back. Dynamic meshes keep their exact individual draws
/// and order. Shadow indices already refer to original records, so
/// multi-instance batches append contiguous copies without moving them.
fn foliage_batches(
    draws: &[(u32, u32, u32, i32, bool)],
    staging: &mut Vec<GpuInstance>,
) -> Vec<(u32, u32, u32, i32, u32, bool)> {
    let mut out = Vec::new();
    let mut foliage_groups: BTreeMap<(u32, u32, i32, bool), Vec<u32>> = BTreeMap::new();
    let mut run_key: Option<(u32, u32, i32, bool)> = None;
    let mut run_items: Vec<u32> = Vec::new();
    let flush_run = |run_key: &mut Option<(u32, u32, i32, bool)>,
                     run_items: &mut Vec<u32>,
                     staging: &mut Vec<GpuInstance>,
                     out: &mut Vec<(u32, u32, u32, i32, u32, bool)>| {
        let Some((first, count, base, has_coverage)) = run_key.take() else {
            return;
        };
        if run_items.len() == 1 {
            out.push((run_items[0], first, count, base, 1, has_coverage));
        } else {
            let start = u32::try_from(staging.len()).expect("instance count fits u32");
            let len = u32::try_from(run_items.len()).expect("instance count fits u32");
            for &n in run_items.iter() {
                staging.push(staging[n as usize]);
            }
            out.push((start, first, count, base, len, has_coverage));
        }
        run_items.clear();
    };
    for &(n, first, count, base, has_coverage) in draws {
        let flags = staging[n as usize].params[0];
        let key = (first, count, base, has_coverage);
        if flags & crate::foliage::VISUAL != 0 {
            foliage_groups.entry(key).or_default().push(n);
            continue;
        }
        let is_static = flags & InstanceFlags::STATIC.0 != 0;
        if is_static {
            if run_key == Some(key) {
                run_items.push(n);
            } else {
                flush_run(&mut run_key, &mut run_items, staging, &mut out);
                run_key = Some(key);
                run_items.push(n);
            }
        } else {
            flush_run(&mut run_key, &mut run_items, staging, &mut out);
            out.push((n, first, count, base, 1, has_coverage));
        }
    }
    flush_run(&mut run_key, &mut run_items, staging, &mut out);
    let depth = |staging: &[GpuInstance], n: u32| {
        let p = staging[n as usize].rel_from_model[3];
        p[0] * p[0] + p[1] * p[1] + p[2] * p[2]
    };
    for ((first, count, base, has_coverage), mut group) in foliage_groups {
        group.sort_by(|a, b| depth(staging, *a).total_cmp(&depth(staging, *b)));
        let start = u32::try_from(staging.len()).expect("instance count fits u32");
        let len = u32::try_from(group.len()).expect("instance count fits u32");
        for n in group {
            staging.push(staging[n as usize]);
        }
        out.push((start, first, count, base, len, has_coverage));
    }
    out
}

#[derive(Default)]
struct SunFoliage {
    source: Option<(Basis, crate::sun::Cascade, u64, u64, u64)>,
    coverage: Option<(crate::foliage::Columns, u64, u64, u64)>,
    clutter_coverage: Option<(crate::foliage::Columns, u64, u64, u64)>,
    eye: DVec3,
    stable_move: f64,
    batches: BTreeMap<(u32, u32, i32), ProxyBatch>,
    instances: Vec<GpuInstance>,
    casters: Vec<Caster>,
}

#[derive(Default)]
struct ProxyBatch {
    fixed: Vec<GpuInstance>,
    fixed_signature: Signature,
    fading: Vec<SunProxy>,
    bounds: Option<Vec4>,
}

struct SunProxy {
    key: EntityKey,
    pos: DVec3,
    range: f64,
    size_fade: u8,
    instance: GpuInstance,
}

impl SunFoliage {
    fn append(
        &mut self,
        terrain: &TerrainState,
        generation: u64,
        models: &[GpuModel],
        omit: Option<ProfileOmit>,
        sun: &mut SunCascade,
        (offset, eye): (u32, DVec3),
    ) {
        let coverage = self.update_source(&terrain.foliage, &terrain.clutter, generation, sun);
        if let Some((fol_cov, clut_cov)) = coverage {
            self.rebuild(terrain, models, omit, sun, fol_cov, clut_cov);
        }
        // Fades can change while the cascade is still in its snapped cell.
        // Keep the mesh selection and instance transforms in that case.
        if coverage.is_some() || (eye != self.eye && (eye - self.eye).length() >= self.stable_move)
        {
            self.update_fades(eye, generation);
        }
        sun.casters.extend(self.casters.iter().map(|caster| Caster {
            instance: caster.instance + offset,
            ..*caster
        }));
    }

    fn cache_revision(
        slot: &mut Option<(crate::foliage::Columns, u64, u64, u64)>,
        cache: &crate::foliage::Cache,
        generation: u64,
        sun: &SunCascade,
    ) -> (crate::foliage::Columns, u64) {
        let coverage =
            crate::foliage::Columns::cover(sun.cascade.caster_columns(&sun.basis, cache.margin));
        let revision = match *slot {
            Some((rect, seen_generation, seen_revision, revision))
                if rect == coverage
                    && seen_generation == generation
                    && seen_revision == cache.revision =>
            {
                revision
            }
            _ => cache.caster_revision(coverage),
        };
        *slot = Some((coverage, generation, cache.revision, revision));
        (coverage, revision)
    }

    fn update_source(
        &mut self,
        foliage: &crate::foliage::Cache,
        clutter: &crate::foliage::Cache,
        generation: u64,
        sun: &SunCascade,
    ) -> Option<(crate::foliage::Columns, crate::foliage::Columns)> {
        let (fol_cov, fol_rev) = Self::cache_revision(&mut self.coverage, foliage, generation, sun);
        let (clut_cov, clut_rev) =
            Self::cache_revision(&mut self.clutter_coverage, clutter, generation, sun);
        let source = (sun.basis, sun.cascade, generation, fol_rev, clut_rev);
        if self.source != Some(source) {
            self.source = Some(source);
            Some((fol_cov, clut_cov))
        } else {
            None
        }
    }

    fn rebuild(
        &mut self,
        terrain: &TerrainState,
        models: &[GpuModel],
        omit: Option<ProfileOmit>,
        sun: &SunCascade,
        fol_cov: crate::foliage::Columns,
        clut_cov: crate::foliage::Columns,
    ) {
        for batch in self.batches.values_mut() {
            batch.fixed.clear();
            batch.fixed_signature = Signature::default();
            batch.fading.clear();
            batch.bounds = None;
        }
        let (basis, cascade) = (&sun.basis, &sun.cascade);
        // Snapping drops each light-space coordinate by less than one texel.
        // Round the cell diagonal up so these distance exclusions apply to
        // all possible eyes in this cell.
        let eye_pad = 2.0 * cascade.texel;
        let plants = terrain
            .foliage
            .residents(fol_cov)
            .chain(terrain.clutter.residents(clut_cov))
            .filter(|(key, r)| {
                !r.plants.is_empty()
                    && crate::foliage::column_distance(**key, cascade.center)
                        <= r.max_range + eye_pad
            })
            .flat_map(|(_, r)| &r.plants);
        for plant in plants {
            if !plant.casts_shadow {
                continue;
            }
            if matches!(omit, Some(ProfileOmit::Models(ids)) if ids.contains(&plant.mid)) {
                continue;
            }
            let Some(model) = models.get(index(plant.mid.0)) else {
                continue;
            };
            let max_range = plant.range + eye_pad;
            let distance_sq = plant.pos.distance_squared(cascade.center);
            if distance_sq > max_range * max_range {
                continue;
            }
            let scale = f64::from(plant.scale);
            let radius = f64::from(model.radius * plant.scale);
            let size_fade = crate::foliage::shadow_fade(radius, cascade.texel);
            if size_fade == 16 || !cascade.reaches(basis, plant.pos, model.origin_radius * scale) {
                continue;
            }
            let full_coverage = plant.range * 0.85 - eye_pad;
            let fixed_fade = if full_coverage >= 0.0 && distance_sq <= full_coverage * full_coverage
            {
                Some(size_fade)
            } else {
                let (fade, margin) =
                    crate::foliage::proxy_fade(distance_sq.sqrt(), plant.range, size_fade);
                (margin > eye_pad).then_some(fade)
            };
            if fixed_fade == Some(16) {
                continue;
            }
            let rot = plant.placement_rot();
            let center = plant.pos + rot * (model.center.as_dvec3() * scale);
            if !cascade.reaches(basis, center, radius) {
                continue;
            }
            let size = (2.0 * radius / cascade.texel) as f32;
            let Some(mesh) = crate::shadow::level_for_size_ref(&model.lods, size) else {
                continue;
            };
            if !mesh
                .parts
                .iter()
                .filter(|p| p.index_count != 0)
                .any(|part| {
                    let at = plant.pos + rot * (part.sphere.truncate().as_dvec3() * scale);
                    cascade.reaches(basis, at, f64::from(part.sphere.w * plant.scale))
                })
            {
                continue;
            }
            let proxy = oxel_core::Instance {
                key: plant.key,
                model: plant.mid,
                pos: plant.pos,
                rot,
                scale: plant.scale,
                flags: InstanceFlags(InstanceFlags::STATIC.0 | crate::foliage::SHADOW),
                fade: 0,
                skinned: None,
            };
            // The partition also emits a contiguous copy of all indices for
            // the level. Batch the whole proxy when any of those parts reaches.
            let range = (
                mesh.first_index + mesh.index_count,
                mesh.index_count,
                mesh.base_vertex,
            );
            let batch = self.batches.entry(range).or_default();
            let mut instance = shadow_instance(&proxy, cascade.center, [proxy.flags.0, 0, 0, 0]);
            if let Some(fade) = fixed_fade {
                instance.params[1] = u32::from(fade);
                batch.fixed.push(instance);
                batch.fixed_signature.add(plant.key.0);
                batch.fixed_signature.add(u64::from(fade));
            } else {
                batch.fading.push(SunProxy {
                    key: plant.key,
                    pos: plant.pos,
                    range: plant.range,
                    size_fade,
                    instance,
                });
            }
            let at = (center - cascade.center).as_vec3();
            let r = radius as f32;
            batch.bounds = Some(batch.bounds.map_or_else(
                || at.extend(r),
                |bounds| {
                    bounds
                        .truncate()
                        .extend(bounds.w.max(bounds.truncate().distance(at) + r))
                },
            ));
        }
    }

    fn update_fades(&mut self, eye: DVec3, generation: u64) {
        self.eye = eye;
        self.stable_move = f64::INFINITY;
        self.instances.clear();
        self.casters.clear();
        for (&range, batch) in &self.batches {
            let Some(bounds) = batch.bounds else {
                continue;
            };
            let first = self.instances.len();
            self.instances.extend_from_slice(&batch.fixed);
            let mut signature = batch.fixed_signature;
            for proxy in &batch.fading {
                let (fade, margin) = crate::foliage::proxy_fade(
                    eye.distance(proxy.pos),
                    proxy.range,
                    proxy.size_fade,
                );
                self.stable_move = self.stable_move.min(margin);
                if fade < 16 {
                    let mut inst = proxy.instance;
                    inst.params[1] = u32::from(fade);
                    self.instances.push(inst);
                    // The key identifies an immutable placement within this field.
                    signature.add(proxy.key.0);
                    signature.add(u64::from(fade));
                }
            }
            let count = self.instances.len() - first;
            if count == 0 {
                continue;
            }
            signature.add(generation);
            signature.add(u64::from(range.0));
            let mut caster = Caster::whole(
                u32::try_from(first).expect("instance count fits u32"),
                range,
                bounds.truncate(),
                bounds.w,
                signature.value(),
            );
            caster.instance_count = u32::try_from(count).expect("instance count fits u32");
            self.casters.push(caster);
        }
    }
}

impl Renderer {
    /// Creates the targets and pipelines and uploads `assets`.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Format`] for a zero-sized screen, invalid
    /// textures or material maps, or meshes too large to index.
    pub fn new(gpu: &Gpu, config: RenderConfig, assets: &AssetSet) -> Result<Self, RenderError> {
        // Even sizes keep the screen centre on a canvas pixel corner, so the
        // display transform at rest is an exact whole-pixel upscale.
        if config.width < 2
            || config.height < 2
            || !config.width.is_multiple_of(2)
            || !config.height.is_multiple_of(2)
        {
            return Err(RenderError::Format(format!(
                "screen size {}x{} must be even in both directions",
                config.width, config.height
            )));
        }
        let device = &gpu.device;
        let canvas = canvas_size(
            &config.stabilizer,
            (config.width, config.height),
            config.vfov,
        );
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let lit = target(
            device,
            "canvas lit",
            canvas,
            LIT_FORMAT,
            wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC,
        );
        let prefog = target(device, "canvas before fog", canvas, CANVAS_FORMAT, usage);
        let color = target(
            device,
            "canvas",
            canvas,
            CANVAS_FORMAT,
            usage | wgpu::TextureUsages::TEXTURE_BINDING,
        );
        // The ray-traced tier traces the sun's disk against its caster scene.
        let tier = match config.tier {
            Some(crate::Tier::Rt) if gpu.tier != crate::Tier::Rt => {
                return Err(RenderError::RtUnavailable {
                    adapter: gpu.describe(),
                    reason: "device was opened for the raster tier".into(),
                });
            }
            Some(t) => t,
            None => gpu.tier,
        };
        let mut rt = if tier == crate::Tier::Rt {
            if !device
                .features()
                .contains(wgpu::Features::DEPTH32FLOAT_STENCIL8)
            {
                return Err(RenderError::RtUnavailable {
                    adapter: gpu.describe(),
                    reason: "device lacks Depth32FloatStencil8".into(),
                });
            }
            Some(crate::rt::RtScene::new(gpu, config.rt_caps))
        } else {
            None
        };
        let canvas_depth_format = if rt.is_some() {
            wgpu::TextureFormat::Depth32FloatStencil8
        } else {
            DEPTH_FORMAT
        };
        // The composite reads distance and mask too.
        let read = usage | wgpu::TextureUsages::TEXTURE_BINDING;
        let dist = target(device, "canvas distance", canvas, DIST_FORMAT, read);
        let mask = target(device, "canvas mask", canvas, MASK_FORMAT, read);
        let depth = target(
            device,
            "canvas depth",
            canvas,
            canvas_depth_format,
            wgpu::TextureUsages::RENDER_ATTACHMENT,
        );
        let rt_ao = rt.is_some().then(|| {
            target(
                device,
                "canvas rt ao",
                canvas,
                crate::rt::RT_AO_FORMAT,
                wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            )
        });
        let display = config
            .display
            .map(|d| target(device, "display", (d.width, d.height), CANVAS_FORMAT, usage));

        let texture_view = upload_textures(gpu, assets)?;
        let sampler = device.create_sampler(&wgpu::SamplerDescriptor {
            label: Some("point repeat"),
            address_mode_u: wgpu::AddressMode::Repeat,
            address_mode_v: wgpu::AddressMode::Repeat,
            mag_filter: wgpu::FilterMode::Nearest,
            min_filter: wgpu::FilterMode::Nearest,
            mipmap_filter: wgpu::MipmapFilterMode::Nearest,
            ..Default::default()
        });

        let world_entries = [
            buffer_entry(
                0,
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                wgpu::BufferBindingType::Uniform,
            ),
            buffer_entry(
                1,
                // The terrain's fragments read their constants record.
                wgpu::ShaderStages::VERTEX_FRAGMENT,
                wgpu::BufferBindingType::Storage { read_only: true },
            ),
            wgpu::BindGroupLayoutEntry {
                binding: 2,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: true },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 3,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Sampler(wgpu::SamplerBindingType::Filtering),
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 4,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2Array,
                    multisampled: false,
                },
                count: None,
            },
        ];
        // The material map arrays and shading settings.
        let material_entry = |binding| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: true },
                view_dimension: wgpu::TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        // Read with textureLoad: the sky table is f32, the cascades distances.
        let unfiltered = |binding, view_dimension| wgpu::BindGroupLayoutEntry {
            binding,
            visibility: wgpu::ShaderStages::FRAGMENT,
            ty: wgpu::BindingType::Texture {
                sample_type: wgpu::TextureSampleType::Float { filterable: false },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let look_entries = [
            material_entry(6),
            material_entry(7),
            buffer_entry(
                8,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BufferBindingType::Uniform,
            ),
            unfiltered(9, wgpu::TextureViewDimension::D2),
            unfiltered(10, wgpu::TextureViewDimension::D2Array),
            material_entry(11),
            buffer_entry(
                12,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BufferBindingType::Storage { read_only: true },
            ),
        ];
        let mut static_entries = world_entries.to_vec();
        static_entries.extend(look_entries);
        if rt.is_some() {
            static_entries.push(wgpu::BindGroupLayoutEntry {
                binding: 13,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::AccelerationStructure {
                    vertex_return: false,
                },
                count: None,
            });
            static_entries.push(buffer_entry(
                14,
                wgpu::ShaderStages::FRAGMENT,
                wgpu::BufferBindingType::Uniform,
            ));
        }
        // The joint palettes, for the skinned pipeline only.
        let mut skin_entries = static_entries.clone();
        skin_entries.push(buffer_entry(
            5,
            wgpu::ShaderStages::VERTEX,
            wgpu::BufferBindingType::Storage { read_only: true },
        ));
        let world_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world"),
            entries: &static_entries,
        });
        let skin_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("world skinned"),
            entries: &skin_entries,
        });
        let look = LookPath::new(gpu, config.look, canvas, &assets.maps, rt.is_some())?;
        let frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("frame"),
            size: size_of::<GpuFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let instance_capacity = 64;
        let instance_buf = instance_buffer(device, instance_capacity);
        let joint_capacity = 256;
        let joint_buf = joint_buffer(device, joint_capacity);
        let skin_format = MeshFormat {
            stride: size_of::<GpuSkinVertex>() as u64,
            attributes: &SKIN_ATTRIBUTES,
        };
        // The shadow faces draw bodies posed on the CPU: positions only.
        let posed_attributes = [wgpu::VertexAttribute {
            format: wgpu::VertexFormat::Float32x3,
            offset: 0,
            shader_location: 0,
        }];
        let posed_format = MeshFormat {
            stride: size_of::<[f32; 3]>() as u64,
            attributes: &posed_attributes,
        };
        let shadows = ShadowMaps::new(device, size_of::<GpuVertex>() as u64, posed_format);
        let shadow_groups = shadows.bind_groups(
            device,
            &instance_buf,
            &joint_buf,
            &texture_view,
            &look.base,
            &sampler,
        );
        let resources = WorldResources {
            frame: &frame_buf,
            instances: &instance_buf,
            joints: &joint_buf,
            textures: &texture_view,
            sampler: &sampler,
            shadows: shadows.view(),
            sun: shadows.sun_view(),
            look: &look,
            rt: rt.as_ref(),
        };
        let world_group = world_group(device, &world_layout, &resources, false);
        let skin_group = self::world_group(device, &skin_layout, &resources, true);
        // The viewmodel pass binds the same resources with its own projection.
        let vm_frame_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("viewmodel frame"),
            size: size_of::<GpuFrame>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let vm_resources = WorldResources {
            frame: &vm_frame_buf,
            ..resources
        };
        let vm_world_group = self::world_group(device, &world_layout, &vm_resources, false);
        let vm_skin_group = self::world_group(device, &skin_layout, &vm_resources, true);
        let world_attributes = wgpu::vertex_attr_array![
            0 => Float32x3, 1 => Float32x3, 2 => Float32x3, 3 => Float32x2,
            4 => Float32x3, 5 => Float32x3, 6 => Uint32, 7 => Uint32
        ];
        let world_source = [
            include_str!("shaders/sun_debug.wgsl"),
            include_str!("shaders/world.wgsl"),
            include_str!("shaders/pom.wgsl"),
        ]
        .concat();
        let world_source = if device
            .features()
            .contains(wgpu::Features::SHADER_EARLY_DEPTH_TEST)
        {
            world_source
        } else {
            world_source.replace("@early_depth_test(force)", "")
        };
        let world_source = match rt {
            Some(_) => crate::rt::world_source(&world_source)?,
            None => world_source,
        };
        let world_pipeline = world_pipeline(
            device,
            &world_layout,
            world_source.clone().into(),
            ("vs_main", "fs_main"),
            MeshFormat {
                stride: size_of::<GpuVertex>() as u64,
                attributes: &world_attributes,
            },
            canvas_depth_format,
        );
        let foliage_depth_pipeline = self::world_pipeline(
            device,
            &world_layout,
            world_source.clone().into(),
            ("vs_main", "fs_foliage_depth"),
            MeshFormat {
                stride: size_of::<GpuVertex>() as u64,
                attributes: &world_attributes,
            },
            canvas_depth_format,
        );
        let foliage_shade_pipeline = self::world_pipeline(
            device,
            &world_layout,
            world_source.clone().into(),
            ("vs_main", "fs_foliage_shade"),
            MeshFormat {
                stride: size_of::<GpuVertex>() as u64,
                attributes: &world_attributes,
            },
            canvas_depth_format,
        );
        let terrain_wgsl = match rt {
            Some(_) => crate::rt::terrain_source(include_str!("shaders/terrain.wgsl"))?,
            None => include_str!("shaders/terrain.wgsl").to_string(),
        };
        let terrain_source = [
            world_source.as_str(),
            include_str!("shaders/waves.wgsl"),
            include_str!("shaders/water_optics.wgsl"),
            terrain_wgsl.as_str(),
        ]
        .concat();
        let terrain_pipeline = self::world_pipeline(
            device,
            &world_layout,
            terrain_source.as_str().into(),
            ("vs_terrain", "fs_terrain"),
            MeshFormat {
                stride: size_of::<crate::terrain::TerrainVertex>() as u64,
                attributes: &crate::terrain::TERRAIN_ATTRIBUTES,
            },
            canvas_depth_format,
        );
        let water = crate::water::WaterPass::new(device, canvas, &world_layout, &terrain_source);
        let make_water_pipeline = |entry, fragment, depth_format| {
            water_world_pipeline(
                device,
                &world_layout,
                terrain_source.as_str().into(),
                (entry, fragment),
                Some(&water.layout),
                MeshFormat {
                    stride: size_of::<crate::terrain::WaterVertex>() as u64,
                    attributes: &crate::terrain::WATER_ATTRIBUTES,
                },
                depth_format,
            )
        };
        let water_pipeline = make_water_pipeline("vs_water", "fs_water", canvas_depth_format);
        let water_near_pipeline =
            make_water_pipeline("vs_water_near", "fs_water_near", DEPTH_FORMAT);
        let skin_source = [
            world_source.as_str(),
            include_str!("shaders/skin.wgsl"),
            include_str!("shaders/world_skin.wgsl"),
        ]
        .concat();
        let skin_pipeline = self::world_pipeline(
            device,
            &skin_layout,
            skin_source.as_str().into(),
            ("vs_skinned", "fs_main"),
            skin_format,
            canvas_depth_format,
        );
        let rt_pipelines = rt.is_some().then(|| {
            let world_fmt = MeshFormat {
                stride: size_of::<GpuVertex>() as u64,
                attributes: &world_attributes,
            };
            let terrain_fmt = MeshFormat {
                stride: size_of::<crate::terrain::TerrainVertex>() as u64,
                attributes: &crate::terrain::TERRAIN_ATTRIBUTES,
            };
            RtPipelines {
                terrain_depth: rt_depth_pipeline(
                    device,
                    &world_layout,
                    terrain_source.as_str().into(),
                    "vs_terrain",
                    None,
                    terrain_fmt,
                    wgpu::CompareFunction::GreaterEqual,
                    canvas_depth_format,
                    false,
                ),
                world_depth: rt_depth_pipeline(
                    device,
                    &world_layout,
                    world_source.as_str().into(),
                    "vs_main",
                    Some("fs_rt_depth"),
                    world_fmt,
                    wgpu::CompareFunction::Greater,
                    canvas_depth_format,
                    true,
                ),
                skin_depth: rt_depth_pipeline(
                    device,
                    &skin_layout,
                    skin_source.as_str().into(),
                    "vs_skinned",
                    Some("fs_rt_depth"),
                    skin_format,
                    wgpu::CompareFunction::Greater,
                    canvas_depth_format,
                    true,
                ),
                terrain_shade: rt_shade_pipeline(
                    device,
                    &world_layout,
                    terrain_source.as_str().into(),
                    ("vs_terrain", "fs_terrain"),
                    terrain_fmt,
                    canvas_depth_format,
                ),
                world_shade_opaque: rt_shade_pipeline(
                    device,
                    &world_layout,
                    world_source.as_str().into(),
                    ("vs_main", "fs_foliage_shade"),
                    world_fmt,
                    canvas_depth_format,
                ),
                world_shade_cutout: rt_shade_pipeline(
                    device,
                    &world_layout,
                    world_source.as_str().into(),
                    ("vs_main", "fs_main"),
                    world_fmt,
                    canvas_depth_format,
                ),
                skin_shade: rt_shade_pipeline(
                    device,
                    &skin_layout,
                    skin_source.as_str().into(),
                    ("vs_skinned", "fs_main"),
                    skin_format,
                    canvas_depth_format,
                ),
            }
        });

        let present_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("present"),
            entries: &[
                buffer_entry(
                    0,
                    wgpu::ShaderStages::FRAGMENT,
                    wgpu::BufferBindingType::Uniform,
                ),
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
            ],
        });
        let present_buf = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("present"),
            size: size_of::<GpuPresent>() as u64,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let present_pipeline = present_pipeline(device, &present_layout, CANVAS_FORMAT);

        let (vertices, indices, ao_indices, gpu_models) = pack(assets, rt.is_some())?;
        // In the ray-traced tier the models' bottom levels build from these.
        let traced = if rt.is_some() {
            wgpu::BufferUsages::BLAS_INPUT
        } else {
            wgpu::BufferUsages::empty()
        };
        let vertex_buf = buffer_init(
            device,
            "vertices",
            bytemuck::cast_slice(&vertices),
            wgpu::BufferUsages::VERTEX | traced,
        );
        let index_buf = buffer_init(
            device,
            "indices",
            bytemuck::cast_slice(&indices),
            wgpu::BufferUsages::INDEX | traced,
        );
        if let Some(rt) = &mut rt {
            let levels: Vec<Vec<Option<crate::rt::LevelGeometry>>> = gpu_models
                .iter()
                .map(|m| {
                    m.lods
                        .iter()
                        .map(|(_, mesh)| {
                            mesh.map(|g| crate::rt::LevelGeometry {
                                first_index: g.first_index,
                                index_count: g.index_count,
                                base_vertex: g.base_vertex,
                                solid: g.solid,
                            })
                        })
                        .collect()
                })
                .collect();
            rt.add_models(device, &levels, &indices, &ao_indices)?;
        }
        let (skin_vertices, skin_indices, bodies) =
            pack_bodies(assets, rt.is_some().then_some(device))?;
        let skin_vertex_buf = buffer_init(
            device,
            "body vertices",
            bytemuck::cast_slice(&skin_vertices),
            wgpu::BufferUsages::VERTEX,
        );
        let skin_index_buf = buffer_init(
            device,
            "body indices",
            bytemuck::cast_slice(&skin_indices),
            wgpu::BufferUsages::INDEX,
        );

        let portrait = PortraitPass::new(
            device,
            &texture_view,
            &look,
            &world_attributes,
            &SKIN_ATTRIBUTES,
        );
        let ui_font = assets.default_font().clone();
        let ui_icons = assets.icons.clone();
        let ui_gpu = GpuUi::with_icons_and_portrait(
            gpu,
            &ui_font,
            &ui_icons,
            Some(&portrait.color_view),
            CANVAS_FORMAT,
        );

        Ok(Self {
            config,
            canvas,
            lit,
            color,
            prefog,
            dist,
            mask,
            depth,
            display,
            world_pipeline,
            foliage_depth_pipeline,
            foliage_shade_pipeline,
            world_layout,
            world_group,
            frame_buf,
            vm_frame_buf,
            vm_world_group,
            vm_skin_group,
            instance_buf,
            instance_capacity,
            texture_view,
            sampler,
            present_pipeline,
            surface_pipeline: None,
            present_layout,
            present_buf,
            vertex_buf,
            index_buf,
            models: gpu_models,
            skin_pipeline,
            skin_layout,
            skin_group,
            skin_vertex_buf,
            skin_index_buf,
            skin_indices,
            joint_buf,
            joint_capacity,
            bodies,
            anims: assets.anims.clone(),
            joint_staging: Vec::new(),
            posed_buf: posed_buffer(device, 1),
            posed_staging: Vec::new(),
            lod_state: BTreeMap::new(),
            pose_state: BTreeMap::new(),
            resumed_bands: BTreeMap::new(),
            attach_state: BTreeMap::new(),
            light_state: BTreeMap::new(),
            shadow_slots: [None; MAX_SHADOWS],
            lit_lights: Vec::new(),
            shadows,
            shadow_groups,
            stabilizer: Stabilizer::default(),
            last: None,
            staging: Vec::new(),
            frame_timer: config.profile.then(|| GpuTimer::new(gpu, 4)).flatten(),
            world_timer: (config.profile
                && config.profile_world
                && gpu
                    .device
                    .features()
                    .contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES))
            .then(|| GpuTimer::new(gpu, 8))
            .flatten(),
            present_timer: config.profile.then(|| GpuTimer::new(gpu, 2)).flatten(),
            look,
            atmosphere: None,
            sky_state: None,
            sky_drawn: None,
            ui_gpu,
            ui_list: None,
            ui_font,
            ui_icons,
            portrait,
            terrain_pipeline,
            water_pipeline,
            water_near_pipeline,
            water,
            water_bodies: Default::default(),
            snapshot_water: None,
            terrain: None,
            rt,
            rt_pipelines,
            rt_ao,
            terrain_generation: 0,
            sun_foliage: std::array::from_fn(|_| SunFoliage::default()),
            material_layers: assets
                .materials
                .iter()
                .map(|m| (m.surface.layer, m.surface.flags))
                .collect(),
        })
    }

    /// Sets simulation water bodies for exact pool and river surfaces.
    /// Call again when resident bodies change. Camera submersion is queried
    /// from the same data as swimming; rendering never changes that data.
    pub fn set_water(&mut self, water: oxel_water::Water) {
        self.water_bodies = water;
    }

    /// Exact water currently selected by the last rendered snapshot, or the
    /// explicitly registered water when the snapshot uses terrain fallback.
    pub fn water_bodies(&self) -> &oxel_water::Water {
        self.snapshot_water
            .as_ref()
            .map_or(&self.water_bodies, |s| &s.water)
    }

    /// Select a water diagnostic for subsequent frames.
    pub fn set_water_debug(&mut self, mode: crate::WaterDebug) {
        self.config.water_debug = mode;
    }

    /// Sets or clears the UI draw list to be composited over the presented frame.
    pub fn set_ui(&mut self, list: Option<UiDrawList>) {
        self.ui_list = list;
    }

    /// Reference to the default UI font.
    pub fn ui_font(&self) -> &FontData {
        &self.ui_font
    }

    /// Reference to the packed UI icon atlas.
    pub fn ui_icons(&self) -> &UiAtlas {
        &self.ui_icons
    }

    /// Updates the UI font and recreates the UI GPU resources.
    pub fn set_ui_font(&mut self, gpu: &Gpu, font: FontData) {
        self.ui_gpu = GpuUi::with_icons_and_portrait(
            gpu,
            &font,
            &self.ui_icons,
            Some(&self.portrait.color_view),
            CANVAS_FORMAT,
        );
        self.ui_font = font;
    }

    /// Draws `terrain` from the next frame on, or no terrain with `None`.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Format`] if the ocean coverage grid is invalid
    /// or a terrain material is missing or has no material maps.
    pub fn set_terrain(&mut self, gpu: &Gpu, terrain: Option<Terrain>) -> Result<(), RenderError> {
        self.terrain_generation += 1;
        let Some(terrain) = terrain else {
            self.water.set_ocean_domain(gpu, None)?;
            self.terrain = None;
            return Ok(());
        };
        let mut layers = [0.0; TERRAIN_MATERIALS];
        for ((slot, id), name) in layers
            .iter_mut()
            .zip(terrain.materials)
            .zip(TERRAIN_SURFACES)
        {
            let &(layer, flags) = self.material_layers.get(index(id.0)).ok_or_else(|| {
                RenderError::Format(format!("terrain material {name}: no material {}", id.0))
            })?;
            if layer == oxel_asset::NO_TEXTURE || flags & oxel_asset::mesh::FLAG_PBR == 0 {
                return Err(RenderError::Format(format!(
                    "terrain material {name} has no material maps"
                )));
            }
            // Map set layers are below 64: exact in f32.
            *slot = layer as f32;
        }
        let ocean = terrain
            .field
            .sea_level()
            .and_then(|_| terrain.field.ocean_domain());
        self.water.set_ocean_domain(gpu, ocean)?;
        self.terrain = Some(TerrainState::new(
            &gpu.device,
            terrain,
            layers,
            self.config.terrain_sync.unwrap_or(!gpu.windowed),
            self.rt.is_some(),
        ));
        Ok(())
    }

    /// Sets whether terrain patches and foliage columns build synchronously or asynchronously
    /// (see [`RenderConfig::terrain_sync`]).
    pub fn set_terrain_sync(&mut self, sync: bool) {
        self.config.terrain_sync = Some(sync);
        if let Some(t) = &mut self.terrain {
            t.set_sync_mode(sync);
        }
    }

    /// Blocks until all terrain patches currently building on worker threads
    /// finish and upload to the GPU.
    pub fn sync_terrain(&mut self, gpu: &Gpu) {
        if let Some(t) = &mut self.terrain {
            t.sync_in_flight(&gpu.device);
        }
    }

    /// The sky to draw for `now`, with its light: the one built last frame
    /// while the sky is the same, otherwise built afresh, then dimmed by its
    /// daylight. The sky-view table is uploaded when either changes.
    fn update_sky(&mut self, gpu: &Gpu, now: Option<Sky>) -> Option<(Sky, SkyLight)> {
        let Some(now) = now else {
            self.sky_state = None;
            self.sky_drawn = None;
            return None;
        };
        let daylight = now.daylight.clamp(0.0, 1.0);
        let base = Sky {
            daylight: 1.0,
            ..now
        };
        let light = self.sky_light(base);
        let drawn = light.dimmed(daylight, self.look.look.exposure);
        if self.sky_drawn != Some(daylight.to_bits()) {
            self.look.write_sky(gpu, &drawn);
            self.sky_drawn = Some(daylight.to_bits());
        }
        Some((now, drawn))
    }

    /// The undimmed light of `now`: the one built last frame while the sky
    /// is the same, otherwise built afresh (and the upload marked stale).
    fn sky_light(&mut self, now: Sky) -> SkyLight {
        if let Some((kept, light)) = &self.sky_state
            && *kept == now
        {
            return light.clone();
        }
        self.sky_drawn = None;
        if self
            .atmosphere
            .as_ref()
            .is_none_or(|a| a.haze().to_bits() != now.haze.to_bits())
        {
            self.atmosphere = Some(Atmosphere::new(now.haze));
        }
        let light = self
            .atmosphere
            .as_ref()
            .expect("built just above")
            .light(&now);
        self.sky_state = Some((now, light.clone()));
        light
    }

    /// The state the last frame leaves for the next, for a save.
    pub fn state(&self) -> RenderState {
        RenderState {
            version: crate::state::VERSION,
            anchor: self.stabilizer.anchor(),
            light_grid: self.light_state.iter().map(|(k, p)| (*k, *p)).collect(),
            lit: self.lit_lights.clone(),
            shadow_slots: self.shadow_slots.to_vec(),
            lods: self.lod_state.iter().map(|(k, l)| (*k, *l)).collect(),
            bands: self.pose_state.iter().map(|(k, p)| (*k, p.band)).collect(),
            rt_ring: self.rt.as_ref().and_then(crate::rt::RtScene::ring_state),
            rt_ao_ring: self.rt.as_ref().and_then(crate::rt::RtScene::ao_ring_state),
        }
    }

    /// Resumes from `state`, as [`Renderer::state`] left it after the frame a
    /// save was made at: the next frame continues as it would have in the
    /// run that saved. Drawing that same frame again draws it unchanged.
    /// Caches that hold no choices (poses, shadow faces, the sky) start
    /// empty and are rebuilt to the same contents.
    pub fn resume(&mut self, state: &RenderState) {
        self.stabilizer = Stabilizer::resumed(state.anchor);
        self.light_state = state.light_grid.iter().copied().collect();
        self.lit_lights.clone_from(&state.lit);
        self.shadow_slots = [None; MAX_SHADOWS];
        for (slot, held) in self.shadow_slots.iter_mut().zip(&state.shadow_slots) {
            *slot = *held;
        }
        self.lod_state = state.lods.iter().copied().collect();
        self.pose_state.clear();
        self.resumed_bands = state.bands.iter().copied().collect();
        if let Some(rt) = &mut self.rt {
            rt.restore_easing(state.rt_ring, state.rt_ao_ring);
        }
    }

    /// The renderer's settings.
    pub fn config(&self) -> RenderConfig {
        self.config
    }

    /// The canvas size in pixels.
    pub fn canvas_size(&self) -> (u32, u32) {
        self.canvas
    }

    /// Telemetry from the ray-traced tier's caster scene, or `None` in the
    /// raster tier.
    pub fn rt_stats(&self) -> Option<crate::RtStats> {
        self.rt.as_ref().map(crate::rt::RtScene::stats)
    }

    /// Draws the frame between `prev` and `curr` at `alpha` into the canvas,
    /// and presents it to the display target if there is one.
    pub fn render(&mut self, gpu: &Gpu, prev: &Snapshot, curr: &Snapshot, alpha: f64) -> FrameInfo {
        self.snapshot_water = curr.water.clone();
        let start = now();
        let mut frame = Frame::interpolate(prev, curr, alpha);
        crate::line::append(
            &prev.lines,
            &curr.lines,
            alpha,
            frame.camera,
            self.config.height,
            &mut frame.instances,
        );
        self.dress_bodies(gpu, &frame);
        let interpolated = now();
        let screen = (self.config.width, self.config.height);
        let stab =
            self.stabilizer
                .update(&self.config.stabilizer, &frame.camera, screen, self.canvas);
        let proj = stab.projection;
        let eye = frame.camera.pos;
        let omit = self.config.diagnostic_omission();
        let water_debug = self.config.water_debug;
        let categories = matches!(
            water_debug,
            crate::WaterDebug::SunCasters | crate::WaterDebug::FoliageColumns
        );
        let cast_terrain = water_debug != crate::WaterDebug::NoSunCastersTerrain;
        let cast_models = water_debug != crate::WaterDebug::NoSunCastersModels;
        let cast_foliage = water_debug != crate::WaterDebug::NoSunCastersFoliage;
        let mut sun_casts = sun_cascades(frame.environment.sky, eye, categories);
        let cascade_volumes: Vec<_> = sun_casts.iter().map(|c| (c.basis, c.cascade)).collect();
        if let Some(t) = &mut self.terrain {
            let foliage_volumes = if cast_foliage {
                &cascade_volumes
            } else {
                &[][..]
            };
            let model_radius = |id: oxel_asset::ModelId| {
                self.models
                    .get(index(id.0))
                    .map_or(0.0, |model| model.origin_radius)
            };
            t.update_foliage(eye, foliage_volumes, model_radius);
            t.update_clutter(eye, model_radius);
            let clip = proj.clip_from_relative(NEAR).as_mat4();
            let point_shadows = frame.lights.iter().any(|light| light.shadows);
            let model_bounds = |id: oxel_asset::ModelId| {
                self.models
                    .get(index(id.0))
                    .map(|model| (model.center, model.radius))
            };
            t.foliage.append(
                eye,
                clip,
                point_shadows,
                &model_bounds,
                &mut frame.instances,
            );
            t.clutter.append(
                eye,
                clip,
                point_shadows,
                &model_bounds,
                &mut frame.instances,
            );
        }

        if let Some(ProfileOmit::Models(models)) = omit {
            frame.instances.retain(|i| !models.contains(&i.model));
        }
        if omit == Some(ProfileOmit::SkinnedBodies) {
            frame.instances.retain(|i| i.skinned.is_none());
            frame.viewmodel.retain(|i| i.skinned.is_none());
        }

        let foliage_prepared = now();
        // Lights sit on a 1/16 m grid, so one that moves slightly (a carried
        // torch bobbing) doesn't make its lighting and shadows creep.
        // A light keeps its grid point until it's most of a cell away, so
        // jitter across a grid line doesn't flip it back and forth.
        let mut light_state = BTreeMap::new();
        let mut lights = [GpuLight::zeroed(); MAX_LIGHTS];
        let mut shadow_lights: Vec<Option<(ShadowLight, DVec3, f64)>> =
            (0..MAX_SHADOWS).map(|_| None).collect();
        let mut snapped_pos = Vec::with_capacity(frame.lights.len());
        let mut reach = Vec::with_capacity(frame.lights.len());
        for light in &frame.lights {
            let snapped = (light.pos * LIGHT_GRID).round() / LIGHT_GRID;
            let pos = match self.light_state.get(&light.key) {
                Some(&kept) if (light.pos - kept).abs().max_element() < 0.75 / LIGHT_GRID => kept,
                _ => snapped,
            };
            light_state.insert(light.key, pos);
            snapped_pos.push(pos);
            reach.push((light.key, (pos - eye).length() - f64::from(light.radius)));
        }
        // The lights whose reach comes nearest the eye are lit, with a hold
        // margin so they don't pop as the camera moves. They keep
        // their snapshot order.
        let lit = choose_lights(&self.lit_lights, &reach);
        let chosen: Vec<(&oxel_core::PointLight, DVec3)> = frame
            .lights
            .iter()
            .zip(snapped_pos)
            .filter(|(l, _)| lit.contains(&l.key))
            .collect();
        self.lit_lights = lit.clone();
        let candidates: Vec<(EntityKey, f64)> = chosen
            .iter()
            .filter(|(l, _)| l.shadows)
            .map(|(l, pos)| (l.key, (*pos - eye).length()))
            .collect();
        // The nearest shadowed lights get the slots, with a hold margin so
        // they don't pop as the camera moves.
        let slots = assign_shadow_slots(&self.shadow_slots, &candidates);
        self.shadow_slots = slots;
        for (slot, &(light, pos)) in lights.iter_mut().zip(&chosen) {
            let rel = (pos - eye).as_vec3();
            let mut shadow_slot = -1.0;
            if light.shadows
                && let Some(index) = slots.iter().position(|s| *s == Some(light.key))
                && shadow_lights[index].is_none()
            {
                // At most four slots, exact in f32.
                shadow_slot = index as f32;
                let mut sig = Signature::default();
                sig.add(light.key.0);
                // Stored distances don't depend on radius. Radius changes
                // redraw faces only when their retained caster ranges change.
                for c in pos.to_array() {
                    sig.add(c.to_bits());
                }
                let shadow = ShadowLight {
                    signature: sig.value(),
                    casters: Vec::new(),
                    skinned: Vec::new(),
                };
                shadow_lights[index] = Some((shadow, pos, f64::from(light.radius)));
            }
            *slot = GpuLight {
                pos_radius: [rel.x, rel.y, rel.z, light.radius],
                color: [light.color[0], light.color[1], light.color[2], shadow_slot],
            };
        }
        self.light_state = light_state;
        let mut env = frame.environment;
        if let Some(s) = &mut env.sky {
            let cloud = ((env.weather.cloud as f32 - 0.1) / 0.9).clamp(0.0, 1.0);
            s.illuminance *= 1.0 - cloud * 0.75;
            s.haze += cloud * 1.5 + env.weather.ash as f32 * 2.0;
            let density = 1.0 + (env.weather.fog_density as f32 - 1.0) * s.daylight;
            if density > 1.0 {
                let added = env.fog.is_none();
                let fog = env.fog.get_or_insert(oxel_core::Fog {
                    color: [0.22, 0.25, 0.29],
                    start: 5.0,
                    end: 300.0,
                });
                fog.start /= density;
                fog.end /= density;
                if added {
                    // Fade newly supplied fog in from zero optical depth at
                    // clear. At density 2 it reaches the full outdoor layer;
                    // denser banks then shorten its range as usual.
                    let strength = (density - 1.0).min(1.0);
                    fog.end = fog.start + (fog.end - fog.start) / strength;
                }
                let snow = env.weather.snow as f32;
                let ash = env.weather.ash as f32;
                for (i, color) in fog.color.iter_mut().enumerate() {
                    *color = *color * (1.0 - ash * 0.6) + snow * [0.02, 0.04, 0.08][i];
                }
            }
        }
        let sky = self.update_sky(gpu, env.sky);
        // The sky as drawn, for the composite too.
        env.sky = sky.as_ref().map(|(s, _)| *s);
        let sky_light = sky.as_ref().map(|(_, l)| l);
        self.look.write_shade(gpu, &env, sky_light);
        let (mut sun_dir, mut sun_color, mut sun_axes) = ([0.0; 4], [0.0; 4], [[0.0; 4]; 3]);
        let mut cascades = [[0.0; 4]; CASCADES];
        if let Some((_, light)) = &sky
            && let Some(first) = sun_casts.first()
        {
            for (slot, c) in cascades.iter_mut().zip(&sun_casts) {
                let origin_rel = (c.cascade.center - eye).as_vec3();
                *slot = origin_rel.extend(c.cascade.radius as f32).to_array();
            }
            let shadows_on = light.key_dir.y > 0.0;
            sun_dir = light.key_dir.extend(1.0).to_array();
            sun_color = light
                .key_color
                .extend(f32::from(u8::from(shadows_on)))
                .to_array();
            sun_axes = crate::sun::basis_f32(&first.basis).map(|v| v.extend(0.0).to_array());
        }
        // Terrain: the view's patches and each cascade's casters.
        let terrain_start = now();
        let terrain_frame = self.terrain.as_mut().map(|t| {
            let tf = t.prepare(
                &gpu.device,
                eye,
                proj.clip_from_relative(NEAR).as_mat4(),
                &cascade_volumes,
            );
            // A cascade redraws when its terrain casters change.
            for (c, keys) in sun_casts.iter_mut().zip(&tf.casts).filter(|_| cast_terrain) {
                let mut sig = Signature::default();
                sig.add(c.signature);
                sig.add(self.terrain_generation);
                for k in keys {
                    sig.add(u64::from(k.level));
                    sig.add(u64::from(k.ix.cast_unsigned()));
                    sig.add(u64::from(k.iz.cast_unsigned()));
                }
                c.signature = sig.value();
            }
            tf
        });
        let terrain_prepared = now();
        let sun_tan = libm::tanf(self.look.look.sun_size.to_radians());
        let mut sun_debug = [water_debug as u32, 0, 0, 0];
        let mut foliage_columns = [[0; 4]; 16];
        if water_debug == crate::WaterDebug::FoliageColumns
            && let Some(terrain) = &self.terrain
        {
            let (offset, columns) = terrain.foliage.debug_columns(eye);
            sun_debug[1] = offset[0].to_bits();
            sun_debug[2] = offset[1].to_bits();
            foliage_columns = columns;
        }
        let gpu_frame = GpuFrame {
            clip_from_rel: proj.clip_from_relative(NEAR).as_mat4().to_cols_array_2d(),
            settings: [
                u32::from(self.config.shading.texel_snap),
                u32::from(self.config.shading.mips),
                u32::from(self.config.shading.parallax),
                u32::try_from(chosen.len().min(MAX_LIGHTS)).expect("at most 8"),
            ],
            faces: face_views().map(|m| m.to_cols_array_2d()),
            lights,
            sun_dir,
            sun_color,
            sun_right: sun_axes[0],
            sun_up: sun_axes[1],
            sun_along: sun_axes[2],
            cascades,
            sun_params: [
                sun_tan,
                proj.focal as f32,
                env.sky.map_or(0.0, |sky| sky.sun.y as f32),
                crate::sun::RECEIVER_REACH as f32,
            ],
            sun_debug,
            foliage_columns,
        };
        gpu.queue
            .write_buffer(&self.frame_buf, 0, bytemuck::bytes_of(&gpu_frame));

        self.staging.clear();
        self.joint_staging.clear();
        self.posed_staging.clear();
        let mut draws = Vec::new();
        let mut skin_draws = Vec::new();
        let mut rt_models: Vec<crate::rt::ModelCaster> = Vec::new();
        let mut rt_bodies: Vec<crate::rt::BodyCaster> = Vec::new();
        let rt_volume = self.rt.as_ref().map(|_| {
            let to_sun = sky.as_ref().map(|(_, light)| light.key_dir.as_dvec3());
            crate::rt::CasterVolume::new(
                eye,
                to_sun,
                f64::from(sun_tan),
                f64::from(crate::rt::REACH),
                self.terrain.as_ref().map(|t| t.terrain.view_distance),
            )
        });
        let ao_enabled = self.rt.is_some()
            && self.look.look.ssao > 0.0
            && cast_models
            && (self.terrain.is_none() || (cast_terrain && cast_foliage))
            && omit.is_none();
        let mut seen = BTreeMap::new();
        let mut poses = BTreeMap::new();
        let (mut posed, mut reused) = (0u32, 0u32);
        // Each posed body's interpolated transform, for its attachments.
        let mut placed: BTreeMap<EntityKey, oxel_core::Instance> = BTreeMap::new();
        // Bone-attached instances, placed in the realm once their bodies are
        // posed, then drawn like any model in a second pass.
        let mut resolved: Vec<oxel_core::Instance> = Vec::new();
        for pass in 0..2 {
            let list = if pass == 0 {
                &frame.instances
            } else {
                &resolved
            };
            for inst in list {
                if let Some(skinned) = inst.skinned {
                    let Some(body) = self.bodies.get(index(skinned.body.0)) else {
                        log::warn!(
                            "instance {:?} has unknown body {:?}",
                            inst.key,
                            skinned.body
                        );
                        continue;
                    };
                    if inst.fade >= 16 {
                        continue;
                    }
                    let (resolved_garments, dress) = body.dressing_with_key(skinned.garments);
                    let center =
                        inst.pos + inst.rot * (body.center.as_dvec3() * f64::from(inst.scale));
                    let radius = f64::from(body.radius * inst.scale);
                    // Culling first: a body is posed only if a pass draws it.
                    let mut mesh = None;
                    if !inst.flags.contains(InstanceFlags::SHADOW_ONLY) {
                        let size = 2.0 * radius * proj.focal / (center - eye).length().max(NEAR);
                        if size >= 1.0 {
                            // f32 is plenty for a pixel size.
                            let level = instance_lod(
                                &dress.lods,
                                size as f32,
                                inst.key,
                                inst.flags,
                                &self.lod_state,
                                &mut seen,
                            );
                            mesh = dress.lods[level].1;
                        }
                    }
                    // Shadow casters pick their detail by their size in the
                    // light's faces, like models.
                    // Indices from MAX_SHADOWS on are the sun's cascades.
                    let mut lit_by: Vec<(usize, GpuMesh)> =
                        if inst.flags.contains(InstanceFlags::CASTS_SHADOW) {
                            shadow_lights
                                .iter()
                                .enumerate()
                                .filter_map(|(i, s)| {
                                    let (_, pos, reach) = s.as_ref()?;
                                    let dist = (center - *pos).length();
                                    if dist > *reach + radius {
                                        return None;
                                    }
                                    shadow_level(&dress.lods, radius as f32, dist as f32)
                                        .map(|m| (i, m))
                                })
                                .collect()
                        } else {
                            Vec::new()
                        };
                    if cast_models && inst.flags.contains(InstanceFlags::CASTS_SHADOW) {
                        for (i, c) in sun_casts.iter().enumerate() {
                            if !c.cascade.reaches(&c.basis, center, radius) {
                                continue;
                            }
                            let size = (2.0 * radius / c.cascade.texel) as f32;
                            if let Some(m) = level_for_size(&dress.lods, size) {
                                lit_by.push((MAX_SHADOWS + i, m));
                            }
                        }
                    }
                    let is_shadow_only = inst.flags.contains(InstanceFlags::SHADOW_ONLY);
                    let casts_sun = cast_models && inst.flags.contains(InstanceFlags::CASTS_SHADOW);
                    let casts_ao = ao_enabled && !is_shadow_only;
                    let rt_mask = (if casts_sun { crate::rt::RT_MASK_SUN } else { 0 })
                        | (if casts_ao { crate::rt::RT_MASK_AO } else { 0 });
                    let rt_mesh = if let Some(vol) = &rt_volume
                        && rt_mask != 0
                        // Conservative pre-pose reach so an extended limb or
                        // garment entering the caster volume is never culled
                        // before posing.
                        && {
                            let r_pre = radius * 2.0 + 0.5;
                            (casts_sun && vol.r_enter_sphere(center, r_pre).is_some())
                                || (casts_ao && vol.r_enter_ao_sphere(center, r_pre).is_some())
                        } {
                        mesh.or_else(|| {
                            let size =
                                2.0 * radius * proj.focal / (center - eye).length().max(NEAR);
                            let level = select_lod(
                                &dress.lods,
                                size as f32,
                                self.lod_state.get(&inst.key).copied(),
                            );
                            let cap = level.min(dress.lods.len().saturating_sub(1));
                            dress.lods[..=cap].iter().rev().find_map(|l| l.1)
                        })
                    } else {
                        None
                    };
                    if mesh.is_none() && lit_by.is_empty() && rt_mesh.is_none() {
                        continue;
                    }
                    // Posed after culling, in a band by distance.
                    let cached = self.pose_state.remove(&inst.key);
                    let previous = match &cached {
                        Some(c) => Some(c.band),
                        None => self.resumed_bands.get(&inst.key).copied(),
                    };
                    let band = select_band((center - eye).length(), previous);
                    let tick = sample_tick(band, frame.sample_tick, frame.whole_tick);
                    posed += 1;
                    let hold = Hold::of(inst.flags);
                    let entry = match cached {
                        Some(c)
                            if c.tick == tick.to_bits()
                                && c.skinned == skinned
                                && c.hold == hold =>
                        {
                            reused += 1;
                            PoseCache { band, ..c }
                        }
                        _ => {
                            let joints = match pose(
                                body,
                                &self.anims,
                                &skinned.anim,
                                tick,
                                hold,
                                skinned.ground.as_ref(),
                            ) {
                                Ok(j) => j,
                                Err(e) => {
                                    log::warn!("instance {:?}: {e}", inst.key);
                                    posed -= 1;
                                    continue;
                                }
                            };
                            // The pose, for the shadow cache: a body that moves a limb redraws its shadows.
                            let mut sig = Signature::default();
                            for v in joints.iter().flat_map(|j| j.as_flattened()) {
                                sig.add(u64::from(v.to_bits()));
                            }
                            PoseCache {
                                band,
                                tick: tick.to_bits(),
                                skinned,
                                hold,
                                joints,
                                signature: sig.value(),
                                shadow_levels: Vec::new(),
                            }
                        }
                    };
                    // Each level the shadow faces draw, posed once on the CPU
                    // (kept with the pose) and written to the posed vertices,
                    // so the faces draw it without skinning it again.
                    let mut entry = entry;
                    // (light, mesh, slice ranges, slice bounds, posed base vertex)
                    let mut shadow_casts = Vec::with_capacity(lit_by.len());
                    let mut written: Vec<(u32, i32)> = Vec::new();
                    for (i, shadow_mesh) in lit_by {
                        let Some(level) = dress
                            .slices
                            .iter()
                            .find(|s| s.first_index == shadow_mesh.first_index)
                        else {
                            continue;
                        };
                        let k = match entry
                            .shadow_levels
                            .iter()
                            .position(|p| p.first_index == level.first_index)
                        {
                            Some(k) => k,
                            None => {
                                entry.shadow_levels.push(level.pose(&entry.joints));
                                entry.shadow_levels.len() - 1
                            }
                        };
                        let posed_level = &entry.shadow_levels[k];
                        let base = match written.iter().find(|w| w.0 == level.first_index) {
                            Some(&(_, base)) => base,
                            None => {
                                let base = i32::try_from(self.posed_staging.len())
                                    .expect("posed vertices fit in i32");
                                self.posed_staging.extend_from_slice(&posed_level.positions);
                                written.push((level.first_index, base));
                                base
                            }
                        };
                        shadow_casts.push((i, shadow_mesh, level.ranges, posed_level.bounds, base));
                    }
                    if let Some(rt_mesh) = rt_mesh
                        && let Some(slice_idx) = dress
                            .slices
                            .iter()
                            .position(|s| s.first_index == rt_mesh.first_index)
                    {
                        let level = &dress.slices[slice_idx];
                        let posed_idx = match entry
                            .shadow_levels
                            .iter()
                            .position(|p| p.first_index == level.first_index)
                        {
                            Some(k) => k,
                            None => {
                                entry.shadow_levels.push(level.pose(&entry.joints));
                                entry.shadow_levels.len() - 1
                            }
                        };
                        let mut rt_radius = radius;
                        for b in &entry.shadow_levels[posed_idx].bounds {
                            if b.w <= 0.0 {
                                continue;
                            }
                            let at = inst.pos
                                + inst.rot * (b.truncate().as_dvec3() * f64::from(inst.scale));
                            let reach = at.distance(center) + f64::from(b.w * inst.scale);
                            rt_radius = rt_radius.max(reach);
                        }
                        rt_bodies.push(crate::rt::BodyCaster {
                            key: inst.key,
                            body: skinned.body.0,
                            garments: resolved_garments,
                            slice_idx,
                            first_index: level.first_index,
                            pose_sig: entry.signature,
                            pos: inst.pos,
                            rot: inst.rot,
                            scale: inst.scale,
                            center,
                            radius: rt_radius,
                            mask: rt_mask,
                        });
                    }
                    let base =
                        u32::try_from(self.joint_staging.len()).expect("joint count fits in u32");
                    let pose_sig = entry.signature;
                    self.joint_staging.extend_from_slice(&entry.joints);
                    poses.insert(inst.key, entry);
                    placed.insert(inst.key, *inst);
                    let (offset, rot) = relative(inst, eye);
                    let m =
                        Mat4::from_scale_rotation_translation(Vec3::splat(inst.scale), rot, offset);
                    self.staging.push(GpuInstance {
                        rel_from_model: m.to_cols_array_2d(),
                        params: [inst.flags.0, u32::from(inst.fade), base, 0],
                    });
                    let n =
                        u32::try_from(self.staging.len() - 1).expect("instance count fits in u32");
                    for (i, shadow_mesh, ranges, bounds, posed_base) in shadow_casts {
                        let pos = match i.checked_sub(MAX_SHADOWS) {
                            Some(k) => sun_casts[k].cascade.center,
                            None => match &shadow_lights[i] {
                                Some((_, pos, _)) => *pos,
                                None => continue,
                            },
                        };
                        let pos = &pos;
                        let mut sig = Signature::default();
                        sig.add(inst.key.0);
                        sig.add(u64::from(skinned.body.0) | 1 << 63);
                        sig.add(u64::from(shadow_mesh.first_index));
                        for c in inst.pos.to_array().into_iter().chain(inst.rot.to_array()) {
                            sig.add(c.to_bits());
                        }
                        sig.add(u64::from(inst.scale.to_bits()));
                        sig.add(pose_sig);
                        let at_light = push_instance(
                            &mut self.staging,
                            shadow_instance(
                                inst,
                                *pos,
                                [inst.flags.0, u32::from(inst.fade), base, 0],
                            ),
                        );
                        let mut caster = Caster::whole(
                            at_light,
                            (shadow_mesh.first_index, shadow_mesh.index_count, posed_base),
                            (center - *pos).as_vec3(),
                            radius as f32,
                            sig.value(),
                        );
                        // Each slice where it is posed, relative to the light.
                        for ((part, (first, count)), b) in
                            caster.parts.iter_mut().zip(ranges).zip(bounds)
                        {
                            let at = inst.pos
                                + inst.rot * (b.truncate().as_dvec3() * f64::from(inst.scale));
                            *part = Part {
                                sphere: (at - *pos).as_vec3().extend(b.w * inst.scale),
                                axes: None,
                                first_index: first,
                                index_count: count,
                                solid: false,
                            };
                        }
                        match i.checked_sub(MAX_SHADOWS) {
                            Some(k) => sun_casts[k].skinned.push(caster),
                            None => {
                                if let Some((light, _, reach)) = &mut shadow_lights[i] {
                                    caster.keep_within(*reach as f32);
                                    light.skinned.push(caster);
                                }
                            }
                        }
                    }
                    if let Some(mesh) = mesh {
                        skin_draws.push((n, mesh.first_index, mesh.index_count, mesh.base_vertex));
                    }
                    continue;
                }
                let Some(model) = self.models.get(index(inst.model.0)) else {
                    log::warn!("instance {:?} has unknown model {:?}", inst.key, inst.model);
                    continue;
                };
                let center =
                    inst.pos + inst.rot * (model.center.as_dvec3() * f64::from(inst.scale));
                let radius = f64::from(model.radius * inst.scale);
                let proxy_mismatch =
                    self.rt.is_some() && inst.flags.0 & crate::foliage::PROXY_MISMATCH != 0;
                let inst_flags =
                    inst.flags.0 & !(crate::foliage::PROXY_MISMATCH | crate::line::PART);
                let inst_mask = if proxy_mismatch {
                    crate::rt::MASK_FOLIAGE
                } else {
                    0
                };
                let params = [inst_flags, u32::from(inst.fade), 0, inst_mask];
                // Shadow casters pick their detail by their size in the light's
                // faces, never the camera's, so cached shadows don't depend on it.
                if inst.flags.contains(InstanceFlags::CASTS_SHADOW) && inst.fade < 16 {
                    for (light, pos, reach) in shadow_lights.iter_mut().flatten() {
                        let dist = (center - *pos).length();
                        if dist > *reach + radius {
                            continue;
                        }
                        let Some(shadow_mesh) =
                            shadow_level(&model.lods, radius as f32, dist as f32)
                        else {
                            continue;
                        };
                        let i =
                            push_instance(&mut self.staging, shadow_instance(inst, *pos, params));
                        let mut sig = Signature::default();
                        sig.add(inst.key.0);
                        sig.add(u64::from(inst.model.0));
                        sig.add(u64::from(shadow_mesh.first_index));
                        for c in inst.pos.to_array().into_iter().chain(inst.rot.to_array()) {
                            sig.add(c.to_bits());
                        }
                        sig.add(u64::from(inst.scale.to_bits()));
                        sig.add(u64::from(inst.fade));
                        let mut caster = shadow_mesh.caster(i, inst, *pos, sig.value());
                        caster.keep_within(*reach as f32);
                        light.casters.push(caster);
                    }
                    // The sun's cascades: detail by its size in their texels.
                    for c in sun_casts
                        .iter_mut()
                        .filter(|_| cast_models && inst.flags.0 & crate::foliage::SHADOW == 0)
                    {
                        if !c.cascade.reaches(&c.basis, center, radius) {
                            continue;
                        }
                        let size = (2.0 * radius / c.cascade.texel) as f32;
                        let Some(shadow_mesh) = level_for_size(&model.lods, size) else {
                            continue;
                        };
                        let i = push_instance(
                            &mut self.staging,
                            shadow_instance(inst, c.cascade.center, params),
                        );
                        c.casters.push(shadow_mesh.caster(
                            i,
                            inst,
                            c.cascade.center,
                            static_signature(inst, u64::from(inst.model.0), shadow_mesh),
                        ));
                    }
                }
                let mut drawn_level = None;
                if !inst.flags.contains(InstanceFlags::SHADOW_ONLY) && inst.fade < 16 {
                    // Projected diameter of the bounding sphere in canvas pixels.
                    let size = 2.0 * radius * proj.focal / (center - eye).length().max(NEAR);
                    if size >= 1.0 {
                        // f32 is plenty for a pixel size.
                        let level = instance_lod(
                            &model.lods,
                            size as f32,
                            inst.key,
                            inst.flags,
                            &self.lod_state,
                            &mut seen,
                        );
                        drawn_level = Some(level);
                        if let Some(mesh) = model.lods[level].1 {
                            let (offset, rot) = relative(inst, eye);
                            let m = Mat4::from_scale_rotation_translation(
                                Vec3::splat(inst.scale),
                                rot,
                                offset,
                            );
                            self.staging.push(GpuInstance {
                                rel_from_model: m.to_cols_array_2d(),
                                params,
                            });
                            let n = u32::try_from(self.staging.len() - 1)
                                .expect("instance count fits in u32");
                            draws.push((
                                n,
                                mesh.first_index,
                                mesh.index_count,
                                mesh.base_vertex,
                                mesh.has_coverage,
                            ));
                        }
                    }
                }
                if self.rt.is_some()
                    && inst.fade < 16
                    && inst.flags.0 & (crate::foliage::VISUAL | crate::foliage::SHADOW) == 0
                {
                    let is_shadow_only = inst.flags.contains(InstanceFlags::SHADOW_ONLY);
                    let casts_sun = cast_models && inst.flags.contains(InstanceFlags::CASTS_SHADOW);
                    let casts_ao = ao_enabled && !is_shadow_only && !model.emissive_only;
                    let rt_mask = (if casts_sun { crate::rt::RT_MASK_SUN } else { 0 })
                        | (if casts_ao { crate::rt::RT_MASK_AO } else { 0 });
                    if rt_mask != 0 {
                        let level = drawn_level.unwrap_or_else(|| {
                            let size =
                                2.0 * radius * proj.focal / (center - eye).length().max(NEAR);
                            select_lod(
                                &model.lods,
                                size as f32,
                                lod_key(inst.key, inst.flags)
                                    .and_then(|key| self.lod_state.get(&key).copied()),
                            )
                        });
                        rt_models.push(crate::rt::ModelCaster {
                            model: index(inst.model.0),
                            level,
                            pos: inst.pos,
                            rot: inst.rot,
                            scale: inst.scale,
                            center,
                            radius,
                            mask: rt_mask,
                        });
                    }
                }
            }
            if pass == 0 {
                resolved = self.place_attached(&frame.attached, &placed, &poses);
            }
        }
        self.attach_state = resolved.iter().map(|i| (i.key, (i.pos, i.rot))).collect();
        // The viewmodel: camera-space instances turned into
        // eye-relative world space by the true camera orientation, so the
        // same lights reach them; only the projection differs.
        let cam = proj.camera;
        let mut vm_draws = Vec::new();
        let mut vm_skin_draws = Vec::new();
        for inst in &frame.viewmodel {
            let rel = |inst: &oxel_core::Instance| {
                Mat4::from_scale_rotation_translation(
                    Vec3::splat(inst.scale),
                    (cam * inst.rot).as_quat(),
                    (cam * inst.pos).as_vec3(),
                )
                .to_cols_array_2d()
            };
            if let Some(skinned) = inst.skinned {
                let Some(body) = self.bodies.get(index(skinned.body.0)) else {
                    log::warn!(
                        "viewmodel {:?} has unknown body {:?}",
                        inst.key,
                        skinned.body
                    );
                    continue;
                };
                let dress = body.dressing(skinned.garments);
                let mesh = if inst.flags.contains(InstanceFlags::ARMS) {
                    dress.arms
                } else {
                    dress.lods[0].1
                };
                let Some(mesh) = mesh else {
                    continue;
                };
                let hold = Hold::of(inst.flags);
                let joints = match pose(
                    body,
                    &self.anims,
                    &skinned.anim,
                    frame.sample_tick,
                    hold,
                    None,
                ) {
                    Ok(j) => j,
                    Err(e) => {
                        log::warn!("viewmodel {:?}: {e}", inst.key);
                        continue;
                    }
                };
                posed += 1;
                let base =
                    u32::try_from(self.joint_staging.len()).expect("joint count fits in u32");
                self.joint_staging.extend_from_slice(&joints);
                self.staging.push(GpuInstance {
                    rel_from_model: rel(inst),
                    params: [inst.flags.0, 0, base, MASK_VIEWMODEL],
                });
                let n = u32::try_from(self.staging.len() - 1).expect("instance count fits in u32");
                vm_skin_draws.push((n, mesh.first_index, mesh.index_count, mesh.base_vertex));
                continue;
            }
            let Some(model) = self.models.get(index(inst.model.0)) else {
                log::warn!(
                    "viewmodel {:?} has unknown model {:?}",
                    inst.key,
                    inst.model
                );
                continue;
            };
            let Some(mesh) = model.lods[0].1 else {
                continue;
            };
            self.staging.push(GpuInstance {
                rel_from_model: rel(inst),
                params: [inst.flags.0, 0, 0, MASK_VIEWMODEL],
            });
            let n = u32::try_from(self.staging.len() - 1).expect("instance count fits in u32");
            vm_draws.push((n, mesh.first_index, mesh.index_count, mesh.base_vertex));
        }
        let has_viewmodel = !vm_draws.is_empty() || !vm_skin_draws.is_empty();
        if has_viewmodel {
            // Camera-space x and y scaled by the ratio of focal lengths: the
            // viewmodel's own field of view on the canvas's grid, through the
            // same anchored projection as the world. Its lights cast no
            // shadows on it: the first-person body's shadow would fall on its
            // own arms.
            let k = focal_length(self.config.viewmodel_vfov, self.config.height) / proj.focal;
            let cam_m = DMat4::from_quat(cam);
            let fov = DMat4::from_scale(DVec3::new(k, k, 1.0));
            let clip = proj.clip_from_relative(VIEWMODEL_NEAR) * cam_m * fov * cam_m.inverse();
            let mut vm_frame = gpu_frame;
            vm_frame.clip_from_rel = clip.as_mat4().to_cols_array_2d();
            // Its texels' mips follow its own field of view.
            vm_frame.sun_params[1] = (proj.focal * k) as f32;
            // Sunlit, but unshadowed, like its other lights.
            vm_frame.sun_color[3] = 0.0;
            vm_frame.sun_debug = [0; 4];
            let keys: Vec<EntityKey> = chosen.iter().map(|(l, _)| l.key).collect();
            viewmodel_lights(&mut vm_frame.lights, &keys, &frame.viewmodel);
            gpu.queue
                .write_buffer(&self.vm_frame_buf, 0, bytemuck::bytes_of(&vm_frame));
        }
        // Terrain instances: constants, the view's patches and the sea apron.
        // Shadow positions are packed relative to each cascade below.
        let mut terrain_instances: BTreeMap<crate::terrain::NodeKey, u32> = BTreeMap::new();
        let mut apron_instance = None;
        let mut cast_origins: Vec<Vec<[f32; 3]>> = Vec::new();
        if let (Some(t), Some(tf)) = (&self.terrain, &terrain_frame) {
            let next = |staging: &Vec<GpuInstance>| {
                u32::try_from(staging.len()).expect("instance count fits in u32")
            };
            let consts = next(&self.staging);
            let (rel_from_model, params) = t.constants();
            self.staging.push(GpuInstance {
                rel_from_model,
                params,
            });
            for (key, _) in &tf.view {
                if terrain_instances.contains_key(key) {
                    continue;
                }
                terrain_instances.insert(*key, next(&self.staging));
                let (rel_from_model, params) = TerrainState::instance(*key, eye, consts);
                self.staging.push(GpuInstance {
                    rel_from_model,
                    params,
                });
            }
            // Each cascade's casters are placed relative to its centre, as
            // `shadow_instance` places other casters, so a cached cascade
            // holds nothing of where the eye was when it was drawn.
            for (c, keys) in sun_casts.iter().zip(&tf.casts).filter(|_| cast_terrain) {
                let mut list = Vec::with_capacity(keys.len());
                for key in keys {
                    let (rel_from_model, _) =
                        TerrainState::instance(*key, c.cascade.center, consts);
                    let p = rel_from_model[3];
                    list.push([p[0], p[1], p[2]]);
                }
                cast_origins.push(list);
            }
            if t.apron.is_some() || t.water_scene.is_some() {
                apron_instance = Some(next(&self.staging));
                let (rel_from_model, params) = TerrainState::apron_instance(eye, consts);
                self.staging.push(GpuInstance {
                    rel_from_model,
                    params,
                });
            }
        }
        self.lod_state = seen;
        self.pose_state = poses;
        self.resumed_bands.clear();
        if cast_foliage && let Some(terrain) = &self.terrain {
            for (slot, (foliage, sun)) in
                self.sun_foliage.iter_mut().zip(&mut sun_casts).enumerate()
            {
                let offset = u32::try_from(self.staging.len()).expect("instance count fits u32");
                foliage.append(
                    terrain,
                    self.terrain_generation,
                    &self.models,
                    omit,
                    sun,
                    (offset, eye),
                );
                // Dynamic bodies can redraw over the cached static layer
                // without reading any of that layer's instance data.
                if !self.shadows.static_cascade_cached(slot, sun) {
                    self.staging.extend_from_slice(&foliage.instances);
                }
            }
        }
        let world_draws = foliage_batches(&draws, &mut self.staging);
        let terrain_shadow_draws = match (&mut self.terrain, &terrain_frame) {
            (Some(t), Some(tf)) if cast_terrain => t.shadow_mesh(
                &gpu.device,
                &gpu.queue,
                &tf.casts,
                &cast_origins,
                &sun_casts,
                categories,
            ),
            _ => Vec::new(),
        };
        let prepared = now();
        self.ensure_capacity(
            gpu,
            self.staging.len() as u64,
            self.joint_staging.len() as u64,
        );
        if !self.staging.is_empty() {
            gpu.queue
                .write_buffer(&self.instance_buf, 0, bytemuck::cast_slice(&self.staging));
        }
        if !self.joint_staging.is_empty() {
            gpu.queue.write_buffer(
                &self.joint_buf,
                0,
                bytemuck::cast_slice(&self.joint_staging),
            );
        }
        if !self.posed_staging.is_empty() {
            let bytes: &[u8] = bytemuck::cast_slice(&self.posed_staging);
            if bytes.len() as u64 > self.posed_buf.size() {
                let vertices = self.posed_staging.len().next_power_of_two();
                self.posed_buf = posed_buffer(&gpu.device, vertices);
            }
            gpu.queue.write_buffer(&self.posed_buf, 0, bytes);
        }

        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("frame"),
            });
        if let Some(t) = &self.frame_timer {
            t.mark(&mut encoder, 0);
        }
        // The ray-traced tier's casters near the eye, before anything shades.
        if let (Some(rt), Some(volume)) = (&mut self.rt, &rt_volume) {
            rt.maintain(&gpu.device, &gpu.queue);
            let mut resident_ao_radius = volume.max_ring as f32;
            if let Some(terrain) = &self.terrain {
                let a = oxel_core::glam::DVec2::new(eye.x, eye.z);
                let b = a + volume.sweep_xz;
                if ao_enabled {
                    let (min, max) = terrain.terrain.field.bounds();
                    for cache in [&terrain.foliage, &terrain.clutter] {
                        let pad =
                            volume.max_ring + f64::from(crate::rt::RT_AO_RADIUS) + cache.ao_margin;
                        let rect = crate::foliage::Columns::cover([a - pad, a + pad]);
                        for key in rect.keys() {
                            let cx0 = f64::from(key.0) * oxel_core::scene::EDGE;
                            let cz0 = f64::from(key.1) * oxel_core::scene::EDGE;
                            let cx1 = cx0 + oxel_core::scene::EDGE;
                            let cz1 = cz0 + oxel_core::scene::EDGE;
                            if cx1 <= min[0] || cx0 >= max[0] || cz1 <= min[1] || cz0 >= max[1] {
                                continue;
                            }
                            if !cache.columns.contains_key(&key) {
                                let safe = (crate::foliage::column_distance(key, eye)
                                    - cache.ao_margin
                                    - f64::from(crate::rt::RT_AO_RADIUS))
                                .max(0.0) as f32;
                                resident_ao_radius = resident_ao_radius.min(safe);
                            }
                        }
                    }
                }
                if cast_foliage || ao_enabled {
                    for cache in [&terrain.foliage, &terrain.clutter] {
                        let sun_pad = volume.max_ring + volume.cone_pad + cache.margin;
                        let sun_lo = a.min(b) - sun_pad;
                        let sun_hi = a.max(b) + sun_pad;
                        let (lo, hi) = if ao_enabled {
                            let ao_pad = volume.max_ring
                                + f64::from(crate::rt::RT_AO_RADIUS)
                                + cache.ao_margin;
                            if cast_foliage {
                                (sun_lo.min(a - ao_pad), sun_hi.max(a + ao_pad))
                            } else {
                                (a - ao_pad, a + ao_pad)
                            }
                        } else {
                            (sun_lo, sun_hi)
                        };
                        let rect = crate::foliage::Columns::cover([lo, hi]);
                        for (key, resident) in cache.residents(rect) {
                            if resident.plants.is_empty()
                                || crate::foliage::column_distance(*key, eye) > resident.max_range
                            {
                                continue;
                            }
                            for plant in &resident.plants {
                                if plant.pos.distance_squared(eye) >= plant.range * plant.range {
                                    continue;
                                }
                                let (model_id, mask, is_sun) = if plant.casts_shadow {
                                    if !cast_foliage {
                                        continue;
                                    }
                                    (
                                        plant.mid,
                                        crate::rt::RT_MASK_SUN
                                            | if ao_enabled { crate::rt::RT_MASK_AO } else { 0 },
                                        true,
                                    )
                                } else if ao_enabled {
                                    (plant.near, crate::rt::RT_MASK_AO, false)
                                } else {
                                    continue;
                                };
                                if matches!(omit, Some(ProfileOmit::Models(ids)) if ids.contains(&model_id))
                                {
                                    continue;
                                }
                                let Some(model) = self.models.get(index(model_id.0)) else {
                                    continue;
                                };
                                let mask = if model.emissive_only {
                                    mask & !crate::rt::RT_MASK_AO
                                } else {
                                    mask
                                };
                                if mask == 0 {
                                    continue;
                                }
                                let rot = plant.placement_rot();
                                let scale = f64::from(plant.scale);
                                let center = plant.pos + rot * (model.center.as_dvec3() * scale);
                                let radius = f64::from(model.radius * plant.scale);
                                let enters = if is_sun {
                                    volume.r_enter_sphere(center, radius).is_some()
                                } else {
                                    volume.r_enter_ao_sphere(center, radius).is_some()
                                };
                                if !enters {
                                    continue;
                                }
                                let size =
                                    2.0 * radius * proj.focal / (center - eye).length().max(NEAR);
                                let level = select_lod(&model.lods, size as f32, None);
                                rt_models.push(crate::rt::ModelCaster {
                                    model: index(model_id.0),
                                    level,
                                    pos: plant.pos,
                                    rot,
                                    scale: plant.scale,
                                    center,
                                    radius,
                                    mask,
                                });
                            }
                        }
                    }
                }
            }
            let rt_terrain = match (&self.terrain, &terrain_frame) {
                (Some(state), Some(tf)) if cast_terrain => Some(crate::rt::RtTerrain {
                    state,
                    selected: tf.selected_nodes.as_slice(),
                    generation: self.terrain_generation,
                }),
                _ => None,
            };
            let body_mesh =
                |c: &crate::rt::BodyCaster| -> Option<(&wgpu::Buffer, u32, &[[f32; 3]])> {
                    let body = self.bodies.get(index(c.body))?;
                    let dress = if c.garments == body.outfit {
                        &body.dress
                    } else {
                        body.dressings.get(&c.garments)?
                    };
                    let (idx_buf, idx_count) = dress.rt_solid.get(c.slice_idx)?.as_ref()?;
                    let posed = self
                        .pose_state
                        .get(&c.key)?
                        .shadow_levels
                        .iter()
                        .find(|p| p.first_index == c.first_index)?;
                    Some((idx_buf, *idx_count, posed.positions.as_slice()))
                };
            rt.prepare_and_build(
                &gpu.device,
                &gpu.queue,
                &mut encoder,
                frame.whole_tick.0,
                volume,
                ao_enabled,
                resident_ao_radius,
                &rt_models,
                (
                    &self.vertex_buf,
                    &self.index_buf,
                    size_of::<GpuVertex>() as u64,
                ),
                &rt_bodies,
                &body_mesh,
                rt_terrain,
            );
        }
        let shadow_lights: Vec<Option<ShadowLight>> = shadow_lights
            .into_iter()
            .map(|s| s.map(|(l, _, _)| l))
            .collect();
        let (shadow_redraws, shadow_faces, cube_triangles) = self.shadows.render(
            &gpu.queue,
            &mut encoder,
            &shadow_lights,
            &self.shadow_groups,
            (&self.vertex_buf, &self.index_buf),
            (&self.posed_buf, &self.skin_index_buf),
        );
        let (cascade_redraws, cascade_triangles) = self.shadows.render_cascades(
            &gpu.queue,
            &mut encoder,
            &sun_casts,
            &self.shadow_groups,
            (&self.vertex_buf, &self.index_buf),
            (&self.posed_buf, &self.skin_index_buf),
            self.terrain.as_ref().map(|t| {
                (
                    &t.shadow_vertices,
                    &t.shadow_indices,
                    terrain_shadow_draws.as_slice(),
                )
            }),
            categories,
        );
        if let Some(t) = &self.frame_timer {
            t.mark(&mut encoder, 1);
        }
        let water_prepare_start = now();
        if let Some(t) = &mut self.terrain {
            t.prepare_inland_water(&gpu.device, eye);
        }
        let exact = self.snapshot_water.as_ref();
        let bodies = exact.map_or(&self.water_bodies, |s| &s.water);
        let terrain_water = self.terrain.as_ref().and_then(|t| t.water_scene.as_ref());
        let disabled = exact.is_some_and(|s| s.water.bodies.is_empty());
        let eye_over_ocean = self
            .water
            .ocean_domain
            .as_ref()
            .is_none_or(|domain| domain.covers([eye.x, eye.z]));
        let (mut underwater, mut eye_look) = crate::water::eye_water(
            bodies,
            exact.map_or(&[], |s| &s.looks),
            eye,
            terrain_water.map(|s| &s.water),
            frame.sample_tick,
        );
        if let Some(t) = &self.terrain
            && !disabled
        {
            let field = &t.terrain.field;
            let (depth, look) = terrain_water
                .map_or((f64::NEG_INFINITY, Default::default()), |s| {
                    crate::water::eye_water(&s.water, &s.looks, eye, None, frame.sample_tick)
                });
            let sea_look = field.sea_look();
            let sea_depth =
                field
                    .sea_level()
                    .filter(|_| eye_over_ocean)
                    .map_or(f64::NEG_INFINITY, |level| {
                        let swell = sea_look.waves.map_or(0.0, |waves| {
                            waves.displacement(eye.xz(), frame.sample_tick, 0.0, 0.0)
                        });
                        level + swell - eye.y
                    });
            if terrain_water.is_none() || depth.max(sea_depth) > underwater {
                let sample = field.sample([eye.x, eye.z], 1.0, 2);
                if eye.y > f64::from(sample.heights[0]) - NEAR {
                    let (depth, look) = if terrain_water.is_none()
                        && f64::from(sample.water[0]) - eye.y > depth.max(sea_depth)
                    {
                        (f64::from(sample.water[0]) - eye.y, Default::default())
                    } else if sea_depth > depth {
                        (sea_depth, sea_look)
                    } else {
                        (depth, look)
                    };
                    if depth > underwater {
                        (underwater, eye_look) = (depth, look);
                    }
                }
            }
        }
        let water_depth = underwater.max(-1e6) as f32;
        let draw_water = !disabled && omit != Some(ProfileOmit::Water);
        let mut near_water =
            draw_water && underwater.abs() < crate::water::near_water_band(eye_look);
        if draw_water && !near_water && water_depth < 0.0 {
            let authored = crate::water::nearby_water(
                bodies,
                exact.map_or(&[], |s| &s.looks),
                eye,
                terrain_water.map(|s| &s.water),
            );
            let generated = terrain_water
                .and_then(|s| crate::water::nearby_water(&s.water, &s.looks, eye, None));
            let sea = self.terrain.as_ref().and_then(|t| {
                t.apron.as_ref()?;
                if !eye_over_ocean {
                    return None;
                }
                let field = &t.terrain.field;
                let look = field.sea_look();
                let depth = field.sea_level()? - eye.y;
                (depth.abs() < crate::water::near_water_band(look)).then_some((depth, look))
            });
            if let Some((_, look)) = authored
                .into_iter()
                .chain(generated)
                .chain(sea)
                .min_by(|(a, _), (b, _)| a.abs().total_cmp(&b.abs()))
            {
                near_water = true;
                eye_look = look;
            }
        }
        // Preserve terrain behind foreground models whenever rays can start
        // underwater. Contact validation should survive turns and culling.
        let backdrop = draw_water && self.terrain.is_some() && (water_depth > 0.0 || near_water);
        let water_prepare = now() - water_prepare_start;
        let copy_opaque = |encoder: &mut wgpu::CommandEncoder, terrain_only| {
            self.water.copy(
                encoder,
                [
                    &self.lit.texture,
                    self.look.ambient.texture(),
                    &self.dist.texture,
                    self.look.normal.texture(),
                ],
                terrain_only,
            );
        };
        let draw_opaque = |encoder: &mut wgpu::CommandEncoder,
                           timer: Option<&GpuTimer>,
                           save_backdrop: bool| {
            let attach = |view, load| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let none = wgpu::Color::TRANSPARENT;
            let attachments = [
                attach(&self.lit.view, wgpu::LoadOp::Clear(wgpu::Color::BLACK)),
                attach(&self.dist.view, wgpu::LoadOp::Clear(none)),
                attach(&self.mask.view, wgpu::LoadOp::Clear(none)),
                attach(&self.look.ambient, wgpu::LoadOp::Clear(none)),
                attach(&self.look.normal, wgpu::LoadOp::Clear(none)),
            ];
            let loaded_attachments = [
                attach(&self.lit.view, wgpu::LoadOp::Load),
                attach(&self.dist.view, wgpu::LoadOp::Load),
                attach(&self.mask.view, wgpu::LoadOp::Load),
                attach(&self.look.ambient, wgpu::LoadOp::Load),
                attach(&self.look.normal, wgpu::LoadOp::Load),
            ];
            let draw_terrain = |pass: &mut wgpu::RenderPass<'_>,
                                pipeline: &wgpu::RenderPipeline| {
                if let (Some(t), Some(tf)) = (&self.terrain, &terrain_frame) {
                    pass.set_bind_group(0, &self.world_group, &[]);
                    pass.set_pipeline(pipeline);
                    pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
                    for (key, mask) in &tf.view {
                        if matches!(omit, Some(ProfileOmit::TerrainLevels(lo, hi)) if (lo..=hi).contains(&key.level))
                        {
                            continue;
                        }
                        let n = terrain_instances[key];
                        pass.set_vertex_buffer(0, t.patches[key].vertices.slice(..));
                        for range in crate::terrain::quadrant_ranges(*mask) {
                            pass.draw_indexed(range, 0, n..n + 1);
                        }
                    }
                }
            };
            let draw_world_kind = |pass: &mut wgpu::RenderPass<'_>,
                                   opaque_pipeline: &wgpu::RenderPipeline,
                                   cutout_pipeline: Option<&wgpu::RenderPipeline>,
                                   foliage_filter: Option<bool>| {
                pass.set_bind_group(0, &self.world_group, &[]);
                pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                let mut current: Option<bool> = None;
                for &(n, first, count, base, instances, has_coverage) in &world_draws {
                    let is_foliage =
                        self.staging[n as usize].params[0] & crate::foliage::VISUAL != 0;
                    if !foliage_filter.is_none_or(|want| want == is_foliage) {
                        continue;
                    }
                    let needs_cutout = cutout_pipeline.is_some()
                        && (has_coverage
                            || (n..n + instances).any(|i| {
                                let p = self.staging[i as usize].params;
                                p[1] > 0 || (p[0] & (crate::foliage::VISUAL | (1 << 27))) != 0
                            }));
                    if current != Some(needs_cutout) {
                        pass.set_pipeline(if needs_cutout {
                            cutout_pipeline.expect("checked above")
                        } else {
                            opaque_pipeline
                        });
                        current = Some(needs_cutout);
                    }
                    pass.draw_indexed(first..first + count, base, n..n + instances);
                }
            };
            let draw_bodies = |pass: &mut wgpu::RenderPass<'_>, pipeline: &wgpu::RenderPipeline| {
                if !skin_draws.is_empty() {
                    pass.set_pipeline(pipeline);
                    pass.set_bind_group(0, &self.skin_group, &[]);
                    pass.set_vertex_buffer(0, self.skin_vertex_buf.slice(..));
                    pass.set_index_buffer(self.skin_index_buf.slice(..), wgpu::IndexFormat::Uint32);
                    for &(n, first, count, base) in &skin_draws {
                        pass.draw_indexed(first..first + count, base, n..n + 1);
                    }
                }
            };
            if let Some(rt_pipes) = &self.rt_pipelines {
                let rt_ao_view = &self
                    .rt_ao
                    .as_ref()
                    .expect("RT tier allocates rt_ao target")
                    .view;
                let rt_attachments = [
                    attach(&self.lit.view, wgpu::LoadOp::Clear(wgpu::Color::BLACK)),
                    attach(&self.dist.view, wgpu::LoadOp::Clear(none)),
                    attach(&self.mask.view, wgpu::LoadOp::Clear(none)),
                    attach(&self.look.ambient, wgpu::LoadOp::Clear(none)),
                    attach(&self.look.normal, wgpu::LoadOp::Clear(none)),
                    attach(
                        rt_ao_view,
                        wgpu::LoadOp::Clear(wgpu::Color {
                            r: 1.0,
                            g: 0.0,
                            b: 0.0,
                            a: 1.0,
                        }),
                    ),
                ];
                let rt_loaded_attachments = [
                    attach(&self.lit.view, wgpu::LoadOp::Load),
                    attach(&self.dist.view, wgpu::LoadOp::Load),
                    attach(&self.mask.view, wgpu::LoadOp::Load),
                    attach(&self.look.ambient, wgpu::LoadOp::Load),
                    attach(&self.look.normal, wgpu::LoadOp::Load),
                    attach(rt_ao_view, wgpu::LoadOp::Load),
                ];
                let stencil_ops = |load| {
                    Some(wgpu::Operations {
                        load,
                        store: wgpu::StoreOp::Store,
                    })
                };
                let depth_desc = |depth_load, stencil_load| wgpu::RenderPassDescriptor {
                    label: Some("rt depth prepass"),
                    color_attachments: &[],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth.view,
                        depth_ops: Some(wgpu::Operations {
                            load: depth_load,
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: stencil_ops(stencil_load),
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                };
                if save_backdrop {
                    // Underwater / near-water: prepass and shade terrain first so
                    // `copy_opaque(true)` keeps the full terrain backdrop behind models.
                    {
                        let mut pass = encoder.begin_render_pass(&depth_desc(
                            wgpu::LoadOp::Clear(0.0),
                            wgpu::LoadOp::Clear(0),
                        ));
                        draw_terrain(&mut pass, &rt_pipes.terrain_depth);
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 1);
                        }
                    }
                    {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("rt terrain"),
                            color_attachments: &rt_attachments,
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: &self.depth.view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Load,
                                        store: wgpu::StoreOp::Store,
                                    }),
                                    stencil_ops: stencil_ops(wgpu::LoadOp::Load),
                                },
                            ),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        pass.set_stencil_reference(0);
                        draw_terrain(&mut pass, &rt_pipes.terrain_shade);
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 2);
                        }
                    }
                    copy_opaque(encoder, true);
                    {
                        // Foreground prepass resets stencil to 0 only where `Greater`
                        // depth wins, so models coplanar with already-shaded terrain
                        // keep stencil = 1 and never overwrite terrain.
                        let mut pass = encoder
                            .begin_render_pass(&depth_desc(wgpu::LoadOp::Load, wgpu::LoadOp::Load));
                        pass.set_stencil_reference(0);
                        draw_world_kind(&mut pass, &rt_pipes.world_depth, None, Some(false));
                        draw_world_kind(&mut pass, &rt_pipes.world_depth, None, Some(true));
                        draw_bodies(&mut pass, &rt_pipes.skin_depth);
                    }
                    {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("rt world"),
                            color_attachments: &rt_loaded_attachments,
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: &self.depth.view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Load,
                                        store: wgpu::StoreOp::Store,
                                    }),
                                    stencil_ops: stencil_ops(wgpu::LoadOp::Load),
                                },
                            ),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        pass.set_stencil_reference(0);
                        draw_world_kind(
                            &mut pass,
                            &rt_pipes.world_shade_opaque,
                            Some(&rt_pipes.world_shade_cutout),
                            Some(false),
                        );
                        draw_world_kind(
                            &mut pass,
                            &rt_pipes.world_shade_opaque,
                            Some(&rt_pipes.world_shade_cutout),
                            Some(true),
                        );
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 3);
                        }
                        draw_bodies(&mut pass, &rt_pipes.skin_shade);
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 4);
                        }
                    }
                } else {
                    // Single depth + cutout prepass for all opaque/cutout geometry,
                    // then `Equal` depth + stencil-0-once shading in the same draw
                    // order so every visible pixel is shaded and traced at most once
                    // and coplanar draws keep the prepass winner.
                    {
                        let mut pass = encoder.begin_render_pass(&depth_desc(
                            wgpu::LoadOp::Clear(0.0),
                            wgpu::LoadOp::Clear(0),
                        ));
                        pass.set_stencil_reference(0);
                        draw_terrain(&mut pass, &rt_pipes.terrain_depth);
                        draw_world_kind(&mut pass, &rt_pipes.world_depth, None, Some(false));
                        draw_world_kind(&mut pass, &rt_pipes.world_depth, None, Some(true));
                        draw_bodies(&mut pass, &rt_pipes.skin_depth);
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 1);
                        }
                    }
                    {
                        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                            label: Some("rt world"),
                            color_attachments: &rt_attachments,
                            depth_stencil_attachment: Some(
                                wgpu::RenderPassDepthStencilAttachment {
                                    view: &self.depth.view,
                                    depth_ops: Some(wgpu::Operations {
                                        load: wgpu::LoadOp::Load,
                                        store: wgpu::StoreOp::Store,
                                    }),
                                    stencil_ops: stencil_ops(wgpu::LoadOp::Load),
                                },
                            ),
                            timestamp_writes: None,
                            occlusion_query_set: None,
                            multiview_mask: None,
                        });
                        pass.set_stencil_reference(0);
                        draw_terrain(&mut pass, &rt_pipes.terrain_shade);
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 2);
                        }
                        draw_world_kind(
                            &mut pass,
                            &rt_pipes.world_shade_opaque,
                            Some(&rt_pipes.world_shade_cutout),
                            Some(false),
                        );
                        draw_world_kind(
                            &mut pass,
                            &rt_pipes.world_shade_opaque,
                            Some(&rt_pipes.world_shade_cutout),
                            Some(true),
                        );
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 3);
                        }
                        draw_bodies(&mut pass, &rt_pipes.skin_shade);
                        if let Some(t) = timer {
                            t.mark_pass(&mut pass, 4);
                        }
                    }
                }
                return;
            }
            let mut descriptor = wgpu::RenderPassDescriptor {
                label: Some("world"),
                color_attachments: &attachments,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: None,
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            };
            let mut pass = encoder.begin_render_pass(&descriptor);
            // Coverage first: terrain and lit cards can both reject pixels
            // hidden by the nearest surviving leaf texel.
            pass.set_bind_group(0, &self.world_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
            pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_pipeline(&self.foliage_depth_pipeline);
            for &(n, first, count, base, instances, _) in &world_draws {
                if self.staging[n as usize].params[0] & crate::foliage::VISUAL != 0 {
                    pass.draw_indexed(first..first + count, base, n..n + instances);
                }
            }
            if let Some(t) = timer {
                t.mark_pass(&mut pass, 1);
            }
            if let (Some(t), Some(tf)) = (&self.terrain, &terrain_frame) {
                pass.set_pipeline(&self.terrain_pipeline);
                pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
                for (key, mask) in &tf.view {
                    if matches!(omit, Some(ProfileOmit::TerrainLevels(lo, hi)) if (lo..=hi).contains(&key.level))
                    {
                        continue;
                    }
                    let n = terrain_instances[key];
                    pass.set_vertex_buffer(0, t.patches[key].vertices.slice(..));
                    for range in crate::terrain::quadrant_ranges(*mask) {
                        pass.draw_indexed(range, 0, n..n + 1);
                    }
                }
            }
            if save_backdrop {
                drop(pass);
                copy_opaque(encoder, true);
                descriptor.color_attachments = &loaded_attachments;
                descriptor
                    .depth_stencil_attachment
                    .as_mut()
                    .expect("world pass has depth")
                    .depth_ops = Some(wgpu::Operations {
                    load: wgpu::LoadOp::Load,
                    store: wgpu::StoreOp::Store,
                });
                pass = encoder.begin_render_pass(&descriptor);
            }
            // Fill ground depth before leaf cards. Front-to-back models then
            // reject hidden fragments before their lighting and shadow work.
            if let Some(t) = timer {
                t.mark_pass(&mut pass, 2);
            }
            pass.set_pipeline(&self.world_pipeline);
            pass.set_bind_group(0, &self.world_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
            pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            for &(n, first, count, base, instances, _) in &world_draws {
                pass.set_pipeline(
                    if self.staging[n as usize].params[0] & crate::foliage::VISUAL != 0 {
                        &self.foliage_shade_pipeline
                    } else {
                        &self.world_pipeline
                    },
                );
                pass.draw_indexed(first..first + count, base, n..n + instances);
            }
            if let Some(t) = timer {
                t.mark_pass(&mut pass, 3);
            }
            if !skin_draws.is_empty() {
                pass.set_pipeline(&self.skin_pipeline);
                pass.set_bind_group(0, &self.skin_group, &[]);
                pass.set_vertex_buffer(0, self.skin_vertex_buf.slice(..));
                pass.set_index_buffer(self.skin_index_buf.slice(..), wgpu::IndexFormat::Uint32);
                for &(n, first, count, base) in &skin_draws {
                    pass.draw_indexed(first..first + count, base, n..n + 1);
                }
            }
            if let Some(t) = timer {
                t.mark_pass(&mut pass, 4);
            }
        };
        // Water can sample an unshadowed scene without changing the visible land.
        let unshadowed_water = self.config.water_debug == crate::WaterDebug::NoShadows;
        if unshadowed_water {
            let mut unshadowed = gpu_frame;
            unshadowed.sun_color[3] = 0.0;
            for light in &mut unshadowed.lights {
                light.color[3] = -1.0;
            }
            let frames = buffer_init(
                &gpu.device,
                "water shadow diagnostic frames",
                bytemuck::cast_slice(&[unshadowed, gpu_frame]),
                wgpu::BufferUsages::COPY_SRC,
            );
            let size = size_of::<GpuFrame>() as u64;
            encoder.copy_buffer_to_buffer(&frames, 0, &self.frame_buf, 0, size);
            draw_opaque(&mut encoder, None, backdrop);
            copy_opaque(&mut encoder, false);
            encoder.copy_buffer_to_buffer(&frames, size, &self.frame_buf, 0, size);
        }
        if let Some(t) = &self.world_timer {
            t.mark(&mut encoder, 0);
        }
        draw_opaque(
            &mut encoder,
            self.world_timer.as_ref(),
            backdrop && !unshadowed_water,
        );
        if let Some(t) = &self.world_timer {
            t.mark(&mut encoder, 5);
        }
        if !unshadowed_water {
            copy_opaque(&mut encoder, false);
        }
        if let Some(t) = &self.world_timer {
            t.mark(&mut encoder, 6);
        }
        let water_start = now();
        let has_waves =
            |look: &oxel_water::WaterLook| look.waves.is_some_and(|waves| waves.amplitude > 0.0);
        let shore = draw_water
            && self.config.water_debug != crate::WaterDebug::NoShoreHeight
            && (water_depth <= 0.0 || near_water)
            && self.terrain.as_ref().is_some_and(|t| {
                t.apron.is_some() && has_waves(&t.terrain.field.sea_look())
                    || terrain_water.is_some_and(|s| s.looks.iter().any(has_waves))
                    || exact.is_some_and(|s| s.looks.iter().any(has_waves))
            });
        let water_frame = self.water.write(
            gpu,
            crate::water::frame(
                eye,
                frame.sample_tick,
                water_depth,
                eye_look,
                self.config.water_debug,
            ),
            eye,
            shore,
            near_water,
            backdrop,
        );
        if shore && let (Some(t), Some(tf)) = (&self.terrain, &terrain_frame) {
            let center = crate::water::mesh_center(eye).to_array();
            let mut pass = self.water.shore_pass(&mut encoder, &self.world_group);
            pass.set_index_buffer(t.indices.slice(..), wgpu::IndexFormat::Uint32);
            for (key, mask) in &tf.view {
                if key.distance(center) > crate::water::SHORE_RADIUS * std::f64::consts::SQRT_2
                    || matches!(omit, Some(ProfileOmit::TerrainLevels(lo, hi)) if (lo..=hi).contains(&key.level))
                {
                    continue;
                }
                let n = terrain_instances[key];
                pass.set_vertex_buffer(0, t.patches[key].vertices.slice(..));
                for range in crate::terrain::quadrant_ranges(*mask) {
                    pass.draw_indexed(range, 0, n..n + 1);
                }
            }
        }
        let mut body_mesh = Vec::new();
        crate::water::append_mesh(
            &mut body_mesh,
            bodies,
            exact.map_or(&[], |s| &s.looks),
            eye,
            crate::water::mesh_center(eye),
            terrain_water.map(|s| &s.water),
        );
        let body_buffer = (!body_mesh.is_empty()).then(|| {
            buffer_init(
                &gpu.device,
                "water bodies",
                bytemuck::cast_slice(&body_mesh),
                wgpu::BufferUsages::VERTEX,
            )
        });
        let draw_surfaces = |pass: &mut wgpu::RenderPass<'_>, pipeline, group| {
            pass.set_bind_group(1, group, &[]);
            pass.set_bind_group(0, &self.world_group, &[]);
            pass.set_pipeline(pipeline);
            if let Some(buffer) = &body_buffer {
                pass.set_vertex_buffer(0, buffer.slice(..));
                pass.draw(
                    0..u32::try_from(body_mesh.len()).expect("water mesh fits u32"),
                    0..1,
                );
            }
            if let (Some(t), Some(tf)) = (&self.terrain, &terrain_frame) {
                if let (Some((vertices, count)), Some(n)) = (&t.inland_water, apron_instance) {
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.draw(0..*count, n..n + 1);
                }
                if terrain_water.is_none() {
                    for (key, mask) in &tf.view {
                        let Some((vertices, indices, quadrants)) = &t.patches[key].water else {
                            continue;
                        };
                        let n = terrain_instances[key];
                        pass.set_vertex_buffer(0, vertices.slice(..));
                        pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                        for range in crate::terrain::split_ranges(*mask, quadrants) {
                            pass.draw_indexed(range, 0, n..n + 1);
                        }
                    }
                }
                if let (Some((vertices, indices, count)), Some(n)) = (&t.apron, apron_instance) {
                    pass.set_vertex_buffer(0, vertices.slice(..));
                    pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                    pass.draw_indexed(0..*count, 0, n..n + 1);
                }
            }
        };
        if near_water {
            draw_surfaces(
                &mut self.water.near_pass(&mut encoder),
                &self.water_near_pipeline,
                &self.water.near_group,
            );
        }
        if draw_water {
            let load = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let attachments = [
                load(&self.lit.view),
                load(&self.dist.view),
                load(&self.mask.view),
                load(&self.look.ambient),
                load(&self.look.normal),
            ];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("water"),
                color_attachments: &attachments,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: self.rt.is_some().then_some(wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            draw_surfaces(&mut pass, &self.water_pipeline, &self.water.group);
        }
        let water_end = now();
        if let Some(t) = &self.world_timer {
            t.mark(&mut encoder, 7);
        }
        if has_viewmodel {
            // Over the world, with depth cleared, so walls never clip it.
            let load = |view| {
                Some(wgpu::RenderPassColorAttachment {
                    view,
                    depth_slice: None,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Load,
                        store: wgpu::StoreOp::Store,
                    },
                })
            };
            let attachments = [
                load(&self.lit.view),
                load(&self.dist.view),
                load(&self.mask.view),
                load(&self.look.ambient),
                load(&self.look.normal),
            ];
            let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("viewmodel"),
                color_attachments: &attachments,
                depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                    view: &self.depth.view,
                    depth_ops: Some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0.0),
                        store: wgpu::StoreOp::Store,
                    }),
                    stencil_ops: self.rt.is_some().then_some(wgpu::Operations {
                        load: wgpu::LoadOp::Clear(0),
                        store: wgpu::StoreOp::Discard,
                    }),
                }),
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if !vm_draws.is_empty() {
                pass.set_pipeline(&self.world_pipeline);
                pass.set_bind_group(0, &self.vm_world_group, &[]);
                pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
                pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
                for &(n, first, count, base) in &vm_draws {
                    pass.draw_indexed(first..first + count, base, n..n + 1);
                }
            }
            if !vm_skin_draws.is_empty() {
                pass.set_pipeline(&self.skin_pipeline);
                pass.set_bind_group(0, &self.vm_skin_group, &[]);
                pass.set_vertex_buffer(0, self.skin_vertex_buf.slice(..));
                pass.set_index_buffer(self.skin_index_buf.slice(..), wgpu::IndexFormat::Uint32);
                for &(n, first, count, base) in &vm_skin_draws {
                    pass.draw_indexed(first..first + count, base, n..n + 1);
                }
            }
        }
        if let Some(t) = &self.frame_timer {
            t.mark(&mut encoder, 2);
        }
        {
            let fog_lights: Vec<crate::look::GpuFogLight> = lights
                .iter()
                .take(chosen.len().min(MAX_LIGHTS))
                .map(|l| crate::look::GpuFogLight {
                    pos_radius: l.pos_radius,
                    color: [l.color[0], l.color[1], l.color[2], 0.0],
                })
                .collect();
            self.look.encode(
                gpu,
                &mut encoder,
                &proj,
                &env,
                &crate::look::CompositeInputs {
                    water: water_frame,
                    lit: &self.lit.view,
                    dist: &self.dist.view,
                    mask: &self.mask.view,
                    lights: &fog_lights,
                    sky: sky_light,
                    near_water: &self.water.near_height,
                    opaque: &self.water.opaque_views,
                    water_time: (frame.sample_tick / 60.0) as f32,
                    rt_ao: self.rt_ao.as_ref().map(|t| &t.view),
                },
                (&self.color.view, &self.prefog.view),
            );
        }
        let display_view = self.display.as_ref().map(|d| d.view.clone());
        if let (Some(view), Some(d)) = (display_view, self.config.display) {
            let pipeline = self.present_pipeline.clone();
            self.encode_present(
                gpu,
                &mut encoder,
                &pipeline,
                &proj,
                &view,
                CANVAS_FORMAT,
                (d.width, d.height),
                d.sharp,
            );
        }
        if let Some(t) = &self.frame_timer {
            t.mark(&mut encoder, 3);
            t.finish(&mut encoder);
        }
        if let Some(t) = &self.world_timer {
            t.finish(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        if let Some(rt) = &mut self.rt {
            rt.after_submit();
        }
        let encoded = now();
        self.last = Some(proj);
        let gpu_times = self
            .frame_timer
            .as_ref()
            .and_then(|t| t.read(gpu))
            .map(|d| GpuTimes {
                shadows: d[0],
                world: d[1],
                composite: d[2],
            });
        let world_parts = self
            .world_timer
            .as_ref()
            .and_then(|t| t.read(gpu))
            .and_then(|values| <[Duration; 7]>::try_from(values).ok());
        let world_gpu = world_parts.map(
            |[
                coverage,
                terrain,
                models,
                bodies,
                opaque_tail,
                copies,
                water,
            ]| {
                [
                    coverage,
                    terrain,
                    models,
                    bodies,
                    opaque_tail + copies + water,
                ]
            },
        );
        let water_gpu = world_parts.map(|parts| [parts[5], parts[6]]);

        let mut triangles: u64 = draws
            .iter()
            .map(|&(_, _, count, _, _)| u64::from(count) / 3)
            .chain(
                [&skin_draws, &vm_draws, &vm_skin_draws]
                    .iter()
                    .flat_map(|d| d.iter())
                    .map(|&(_, _, count, _)| u64::from(count) / 3),
            )
            .sum();
        if let (Some(t), Some(tf)) = (&self.terrain, &terrain_frame) {
            for (key, mask) in &tf.view {
                for range in crate::terrain::quadrant_ranges(*mask) {
                    triangles += u64::from(range.end - range.start) / 3;
                }
                if let Some((_, _, quadrants)) = &t.patches[key].water {
                    triangles += u64::from(quadrants[4]) / 3;
                }
            }
        }
        FrameInfo {
            tick: frame.tick,
            camera: frame.camera,
            projection: proj,
            rebased: stab.rebased,
            triangles,
            shadow_triangles: cube_triangles + cascade_triangles,
            drawn: u32::try_from(
                draws.len() + skin_draws.len() + vm_draws.len() + vm_skin_draws.len(),
            )
            .expect("draw count fits in u32"),
            shadow_redraws: u32::try_from(shadow_redraws).expect("at most four"),
            shadow_faces: u32::try_from(shadow_faces).expect("at most 24"),
            cascade_redraws: u32::try_from(cascade_redraws).expect("at most four"),
            terrain_patches: terrain_frame.as_ref().map_or((0, 0), |tf| {
                (
                    u32::try_from(tf.selected).expect("patch count fits in u32"),
                    u32::try_from(tf.view.len()).expect("patch count fits in u32"),
                )
            }),
            terrain_levels: terrain_frame.as_ref().map_or_else(Vec::new, |tf| {
                if !self.config.profile {
                    return Vec::new();
                }
                let mut counts = BTreeMap::new();
                for (key, _) in &tf.view {
                    *counts.entry(key.level).or_insert(0) += 1;
                }
                counts.into_iter().collect()
            }),
            terrain_casters: terrain_frame.as_ref().map_or_else(Vec::new, |tf| {
                if self.config.profile && cast_terrain {
                    tf.casts.iter().map(Vec::len).collect()
                } else {
                    Vec::new()
                }
            }),
            shadow_slots: slots,
            lit,
            posed,
            palettes_reused: reused,
            cpu: CpuTimes {
                foliage: foliage_prepared - interpolated,
                terrain: terrain_prepared - terrain_start,
                instances: prepared - terrain_prepared,
                interpolate: interpolated - start,
                prepare: prepared - interpolated,
                encode: encoded - prepared,
                water: water_prepare + (water_end - water_start),
            },
            gpu: gpu_times,
            world_gpu,
            water_gpu,
        }
    }

    /// Presents the last frame's canvas to `view` (a `format` target of `size`
    /// display pixels, such as a window surface), letterboxed at the largest whole
    /// scale. Does nothing before the first [`Renderer::render`].
    ///
    /// Returns the pass's GPU time when profiling on an adapter with timestamp queries.
    pub fn present(
        &mut self,
        gpu: &Gpu,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        sharp: bool,
    ) -> Option<Duration> {
        let proj = self.last?;
        if format != CANVAS_FORMAT && self.surface_pipeline.as_ref().map(|p| p.0) != Some(format) {
            let pipeline = present_pipeline(&gpu.device, &self.present_layout, format);
            self.surface_pipeline = Some((format, pipeline));
        }
        let pipeline = match &self.surface_pipeline {
            Some((f, p)) if *f == format => p.clone(),
            _ => self.present_pipeline.clone(),
        };
        let mut encoder = gpu
            .device
            .create_command_encoder(&wgpu::CommandEncoderDescriptor {
                label: Some("present"),
            });
        if let Some(t) = &self.present_timer {
            t.mark(&mut encoder, 0);
        }
        self.encode_present(
            gpu,
            &mut encoder,
            &pipeline,
            &proj,
            view,
            format,
            size,
            sharp,
        );
        if let Some(t) = &self.present_timer {
            t.mark(&mut encoder, 1);
            t.finish(&mut encoder);
        }
        gpu.queue.submit([encoder.finish()]);
        self.present_timer
            .as_ref()
            .and_then(|t| t.read(gpu))
            .map(|d| d[0])
    }

    #[expect(
        clippy::too_many_arguments,
        reason = "one private call site per target"
    )]
    fn encode_present(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        pipeline: &wgpu::RenderPipeline,
        proj: &Projection,
        view: &wgpu::TextureView,
        format: wgpu::TextureFormat,
        size: (u32, u32),
        sharp: bool,
    ) {
        let (w, h) = (self.config.width, self.config.height);
        let k = (size.0 / w).min(size.1 / h).max(1);
        // Negative when the target is smaller than the screen: the image is cropped, centred.
        let offset = (
            (f64::from(size.0) - f64::from(w * k)) / 2.0,
            (f64::from(size.1) - f64::from(h * k)) / 2.0,
        );
        let m: DMat3 = proj.screen_to_canvas_matrix();
        let col = |c: oxel_core::glam::DVec3| [c.x as f32, c.y as f32, c.z as f32, 0.0];
        let uniform = GpuPresent {
            h: [col(m.x_axis), col(m.y_axis), col(m.z_axis)],
            place: [
                libm_floor(offset.0) as f32,
                libm_floor(offset.1) as f32,
                k as f32,
                if sharp { 1.0 } else { 0.0 },
            ],
            sizes: [
                w as f32,
                h as f32,
                self.canvas.0 as f32,
                self.canvas.1 as f32,
            ],
        };
        gpu.queue
            .write_buffer(&self.present_buf, 0, bytemuck::bytes_of(&uniform));
        let group = gpu.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("present"),
            layout: &self.present_layout,
            entries: &[
                wgpu::BindGroupEntry {
                    binding: 0,
                    resource: self.present_buf.as_entire_binding(),
                },
                wgpu::BindGroupEntry {
                    binding: 1,
                    resource: wgpu::BindingResource::TextureView(&self.color.view),
                },
            ],
        });
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("present"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view,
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
        pass.set_pipeline(pipeline);
        pass.set_bind_group(0, &group, &[]);
        pass.draw(0..3, 0..1);
        drop(pass);

        if let Some(req) = self
            .ui_list
            .as_ref()
            .and_then(|u| u.portrait.as_ref())
            .filter(|req| self.portrait.cached.as_ref() != Some(*req))
            .cloned()
        {
            self.render_portrait(gpu, encoder, &req);
        }

        if let Some(ui_list) = &self.ui_list {
            self.ui_gpu
                .render(gpu, encoder, view, format, size, ui_list);
        }
    }

    /// Reads back the part of the canvas that shows the screen: the canonical screenshot.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Map`] if the readback buffer can't be mapped.
    pub fn capture(&self, gpu: &Gpu) -> Result<Image, RenderError> {
        let canvas = self.capture_canvas(gpu)?;
        let (x, y) = self.last.map_or((0, 0), |p| p.screen_crop());
        Ok(canvas.crop(x, y, self.config.width, self.config.height))
    }

    /// Reads back the whole canvas.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Map`] if the readback buffer can't be mapped.
    pub fn capture_canvas(&self, gpu: &Gpu) -> Result<Image, RenderError> {
        let (w, h) = self.canvas;
        let rgba = read_texture(gpu, &self.color.texture, 4)?;
        Ok(Image {
            width: w,
            height: h,
            rgba,
        })
    }

    /// Reads back the whole canvas before fog, as the crawl metric measures it.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Map`] if the readback buffer can't be mapped.
    pub fn capture_prefog(&self, gpu: &Gpu) -> Result<Image, RenderError> {
        let (w, h) = self.canvas;
        let rgba = read_texture(gpu, &self.prefog.texture, 4)?;
        Ok(Image {
            width: w,
            height: h,
            rgba,
        })
    }

    /// Reads back the canvas's view distances (metres) and static mask.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Map`] if a readback buffer can't be mapped.
    pub fn capture_debug(&self, gpu: &Gpu) -> Result<(Vec<f32>, Vec<u8>), RenderError> {
        let dist_bytes = read_texture(gpu, &self.dist.texture, 4)?;
        let dist = dist_bytes
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect();
        let mask = read_texture(gpu, &self.mask.texture, 1)?;
        Ok((dist, mask))
    }

    /// Reads back the display target, if the renderer has one.
    ///
    /// # Errors
    ///
    /// Returns [`RenderError::Map`] if the readback buffer can't be mapped.
    pub fn capture_display(&self, gpu: &Gpu) -> Result<Option<Image>, RenderError> {
        let Some(display) = &self.display else {
            return Ok(None);
        };
        let rgba = read_texture(gpu, &display.texture, 4)?;
        Ok(Some(Image {
            width: display.texture.width(),
            height: display.texture.height(),
            rgba,
        }))
    }

    /// The projection of the last rendered frame.
    pub fn last_projection(&self) -> Option<Projection> {
        self.last
    }

    /// The level of detail `key` was drawn at last frame (an index into its
    /// model's or body's LOD list), or `None` if it wasn't drawn. Single-level
    /// models and renderer-only visuals keep no level history, so they also
    /// give `None` when drawn.
    pub fn lod_level(&self, key: EntityKey) -> Option<usize> {
        self.lod_state.get(&key).copied()
    }

    /// The animation band skinned instance `key` was posed in last frame (0
    /// to 3: 60, 20, 10 and 5 Hz), the tick it was sampled at, and its joint
    /// palette; `None` if it wasn't posed.
    pub fn sampled_pose(&self, key: EntityKey) -> Option<(usize, f64, &[Joint])> {
        self.pose_state
            .get(&key)
            .map(|c| (c.band, f64::from_bits(c.tick), c.joints.as_slice()))
    }

    /// The bone-attached instances in `attached` whose bodies were posed
    /// this frame (`placed`, `poses`), as plain world instances: each
    /// follows its bone's posed transform.
    fn place_attached(
        &self,
        attached: &[oxel_core::Attached],
        placed: &BTreeMap<EntityKey, oxel_core::Instance>,
        poses: &BTreeMap<EntityKey, PoseCache>,
    ) -> Vec<oxel_core::Instance> {
        let mut out = Vec::with_capacity(attached.len());
        for a in attached {
            let (Some(parent), Some(pose)) = (placed.get(&a.parent), poses.get(&a.parent)) else {
                continue;
            };
            let Some(body) = self.bodies.get(index(pose.skinned.body.0)) else {
                continue;
            };
            let Some(bone) = body.bones.iter().position(|b| *b == a.bone) else {
                log::warn!(
                    "instance {:?}: body {:?} has no bone {:?}",
                    a.instance.key,
                    pose.skinned.body,
                    a.bone
                );
                continue;
            };
            let (Some(joint), Some(bind)) = (pose.joints.get(bone), body.bind.get(bone)) else {
                continue;
            };
            out.push(attach(parent, &bone_transform(joint, bind), &a.instance));
        }
        out
    }

    /// Where bone-attached instance `key` was drawn last frame, in the realm;
    /// `None` if it wasn't placed (its body wasn't posed).
    pub fn attached_placement(&self, key: EntityKey) -> Option<(DVec3, DQuat)> {
        self.attach_state.get(&key).copied()
    }

    /// Ensures `body_id` has a packed dressing for `garments`, returning whether
    /// `skin_indices` grew (caller must re-upload `skin_index_buf` when true).
    fn ensure_body_dressing(
        &mut self,
        gpu: &Gpu,
        body_id: oxel_asset::BodyId,
        garments: Option<oxel_core::Garments>,
    ) -> bool {
        let Some(garments) = garments else {
            return false;
        };
        let Some(body) = self.bodies.get_mut(index(body_id.0)) else {
            return false;
        };
        if garments.0 == body.outfit || body.dressings.contains_key(&garments.0) {
            return false;
        }
        let Some(w) = &body.wardrobe else {
            return false;
        };
        let is_cutout = |m: oxel_asset::MaterialId| {
            self.material_layers
                .get(index(m.0))
                .is_some_and(|&(_, flags)| flags & oxel_asset::mesh::FLAG_CUTOUT != 0)
        };
        let levels: Vec<DressingLevel<'_>> = w
            .wardrobe
            .levels
            .iter()
            .enumerate()
            .map(|(k, level)| {
                let tags = w.wardrobe.tags.get(k).map_or(&[][..], Vec::as_slice);
                let mut triangles = Vec::new();
                let mut solid = Vec::new();
                for ((&tri, &mat), &tag) in level.triangles.iter().zip(&level.materials).zip(tags) {
                    if tag.kept(garments.0) {
                        triangles.push(tri);
                        if !is_cutout(mat) {
                            solid.push(tri);
                        }
                    }
                }
                DressingLevel {
                    level,
                    triangles,
                    solid,
                }
            })
            .collect();
        match pack_dressing(
            &w.lods,
            &levels,
            &w.base_vertex,
            &w.arm_bones,
            &mut self.skin_indices,
            self.rt.is_some().then_some(&gpu.device),
        ) {
            Ok(d) => {
                body.dressings.insert(garments.0, d);
                true
            }
            Err(e) => {
                log::warn!("body {body_id:?} in {garments:?}: {e}");
                false
            }
        }
    }

    /// Renders `req` into the cached offscreen studio portrait texture.
    fn render_portrait(
        &mut self,
        gpu: &Gpu,
        encoder: &mut wgpu::CommandEncoder,
        req: &PortraitSubject,
    ) {
        if self.ensure_body_dressing(gpu, req.body, req.garments) {
            self.skin_index_buf = buffer_init(
                &gpu.device,
                "body indices",
                bytemuck::cast_slice(&self.skin_indices),
                wgpu::BufferUsages::INDEX,
            );
        }
        let Some(body) = self.bodies.get(index(req.body.0)) else {
            return;
        };
        let dress = body.dressing(req.garments);
        let Some(body_mesh) = dress.lods.iter().find_map(|(_, m)| *m) else {
            return;
        };

        let hold = if req.hold { Hold::Arm } else { Hold::None };
        let joints: Vec<Joint> = if let Some(anim_id) = req.anim {
            let anim = AnimState::new(oxel_core::Clip::new(anim_id, Tick(0)));
            match pose(body, &self.anims, &anim, 0.0, hold, None) {
                Ok(j) => j,
                Err(e) => {
                    log::warn!("portrait pose {:?}: {e}", req.body);
                    vec![Mat4::IDENTITY.to_cols_array_2d(); body.bind.len().max(1)]
                }
            }
        } else {
            vec![Mat4::IDENTITY.to_cols_array_2d(); body.bind.len().max(1)]
        };

        // Frame a centered 1:1 head-and-shoulders studio bust using the posed head bone.
        let head_top = body
            .bones
            .iter()
            .position(|b| b.eq_ignore_ascii_case("head"))
            .and_then(|idx| Some((joints.get(idx)?, body.bind.get(idx)?)))
            .map(|(j, b)| (bone_transform(j, b).w_axis.y as f32) + 0.18)
            .unwrap_or_else(|| body.center.y * 2.0);
        let height = head_top.clamp(1.0, 2.4);
        let bust_span = height * 0.38;
        let fov_y = 26.0_f32.to_radians();
        let aspect = PORTRAIT_W as f32 / PORTRAIT_H as f32;
        let target = Vec3::new(0.0, height * 0.845, 0.0);
        let dist = (bust_span * 0.54) / libm::tanf(fov_y * 0.5);
        let eye = Vec3::new(dist * 0.16, height * 0.865, -dist * 0.987);
        let proj =
            oxel_core::glam::camera::rh::proj::directx::perspective(fov_y, aspect, 0.1, 20.0);
        let view = oxel_core::glam::camera::rh::view::look_at_mat4(eye, target, Vec3::Y);
        let frame_uniform = GpuPortraitFrame {
            clip_from_world: (proj * view).to_cols_array_2d(),
            eye_pos: [eye.x, eye.y, eye.z, 1.0],
        };

        let mut instances: Vec<GpuInstance> = Vec::with_capacity(1 + req.attachments.len());
        instances.push(GpuInstance {
            rel_from_model: Mat4::IDENTITY.to_cols_array_2d(),
            params: [0, 0, 0, 0],
        });

        let mut static_draws: Vec<(u32, GpuMesh)> = Vec::new();
        for att in req
            .attachments
            .iter()
            .take(PORTRAIT_MAX_INSTANCES as usize - 1)
        {
            let Some(model) = self.models.get(index(att.model.0)) else {
                continue;
            };
            let Some(mesh) = model.lods.iter().find_map(|(_, m)| *m) else {
                continue;
            };
            let Some(bone_idx) = body.bones.iter().position(|b| b == &att.bone) else {
                continue;
            };
            let (Some(joint), Some(bind)) = (joints.get(bone_idx), body.bind.get(bone_idx)) else {
                continue;
            };
            let bone_m = bone_transform(joint, bind);
            let local_m = DMat4::from_scale_rotation_translation(
                DVec3::splat(f64::from(att.scale)),
                DQuat::from_xyzw(
                    f64::from(att.rot[0]),
                    f64::from(att.rot[1]),
                    f64::from(att.rot[2]),
                    f64::from(att.rot[3]),
                )
                .normalize(),
                DVec3::new(
                    f64::from(att.pos[0]),
                    f64::from(att.pos[1]),
                    f64::from(att.pos[2]),
                ),
            );
            let world_m = (bone_m * local_m).as_mat4();
            let inst_idx = u32::try_from(instances.len()).expect("portrait instances fit in u32");
            instances.push(GpuInstance {
                rel_from_model: world_m.to_cols_array_2d(),
                params: [0, 0, 0, 0],
            });
            static_draws.push((inst_idx, mesh));
        }

        let joint_count = joints.len().min(PORTRAIT_MAX_JOINTS as usize);
        gpu.queue.write_buffer(
            &self.portrait.frame_buf,
            0,
            bytemuck::bytes_of(&frame_uniform),
        );
        gpu.queue.write_buffer(
            &self.portrait.instance_buf,
            0,
            bytemuck::cast_slice(&instances),
        );
        gpu.queue.write_buffer(
            &self.portrait.joint_buf,
            0,
            bytemuck::cast_slice(&joints[..joint_count]),
        );

        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("ui portrait"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: &self.portrait.color_view,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: wgpu::LoadOp::Clear(wgpu::Color::TRANSPARENT),
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: &self.portrait.depth_view,
                depth_ops: Some(wgpu::Operations {
                    load: wgpu::LoadOp::Clear(1.0),
                    store: wgpu::StoreOp::Discard,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        pass.set_pipeline(&self.portrait.skin_pipeline);
        pass.set_bind_group(0, &self.portrait.bind_group, &[]);
        pass.set_vertex_buffer(0, self.skin_vertex_buf.slice(..));
        pass.set_index_buffer(self.skin_index_buf.slice(..), wgpu::IndexFormat::Uint32);
        pass.draw_indexed(
            body_mesh.first_index..body_mesh.first_index + body_mesh.index_count,
            body_mesh.base_vertex,
            0..1,
        );
        if !static_draws.is_empty() {
            pass.set_pipeline(&self.portrait.static_pipeline);
            pass.set_bind_group(0, &self.portrait.bind_group, &[]);
            pass.set_vertex_buffer(0, self.vertex_buf.slice(..));
            pass.set_index_buffer(self.index_buf.slice(..), wgpu::IndexFormat::Uint32);
            for (inst_idx, mesh) in static_draws {
                pass.draw_indexed(
                    mesh.first_index..mesh.first_index + mesh.index_count,
                    mesh.base_vertex,
                    inst_idx..inst_idx + 1,
                );
            }
        }
        drop(pass);
        self.portrait.cached = Some(req.clone());
    }

    /// Builds the garment sets `frame`'s bodies wear that aren't built yet
    /// from their bodies' wardrobes, and uploads the grown index list.
    fn dress_bodies(&mut self, gpu: &Gpu, frame: &Frame) {
        let requests: Vec<(oxel_asset::BodyId, Option<oxel_core::Garments>)> = frame
            .instances
            .iter()
            .chain(&frame.viewmodel)
            .filter_map(|i| i.skinned.map(|s| (s.body, s.garments)))
            .collect();
        let mut grown = false;
        for (body, garments) in requests {
            grown |= self.ensure_body_dressing(gpu, body, garments);
        }
        if grown {
            self.skin_index_buf = buffer_init(
                &gpu.device,
                "body indices",
                bytemuck::cast_slice(&self.skin_indices),
                wgpu::BufferUsages::INDEX,
            );
        }
    }

    /// Grows the instance and joint buffers to hold `instances` and `joints`,
    /// rebuilding the bind groups over them.
    fn ensure_capacity(&mut self, gpu: &Gpu, instances: u64, joints: u64) {
        if instances <= self.instance_capacity && joints <= self.joint_capacity {
            return;
        }
        if instances > self.instance_capacity {
            let capacity = instances.next_power_of_two();
            self.instance_buf = instance_buffer(&gpu.device, capacity);
            self.instance_capacity = capacity;
        }
        if joints > self.joint_capacity {
            let capacity = joints.next_power_of_two();
            self.joint_buf = joint_buffer(&gpu.device, capacity);
            self.joint_capacity = capacity;
        }
        let resources = WorldResources {
            frame: &self.frame_buf,
            instances: &self.instance_buf,
            joints: &self.joint_buf,
            textures: &self.texture_view,
            sampler: &self.sampler,
            shadows: self.shadows.view(),
            sun: self.shadows.sun_view(),
            look: &self.look,
            rt: self.rt.as_ref(),
        };
        self.world_group = world_group(&gpu.device, &self.world_layout, &resources, false);
        self.skin_group = world_group(&gpu.device, &self.skin_layout, &resources, true);
        let vm_resources = WorldResources {
            frame: &self.vm_frame_buf,
            ..resources
        };
        self.vm_world_group = world_group(&gpu.device, &self.world_layout, &vm_resources, false);
        self.vm_skin_group = world_group(&gpu.device, &self.skin_layout, &vm_resources, true);
        self.shadow_groups = self.shadows.bind_groups(
            &gpu.device,
            &self.instance_buf,
            &self.joint_buf,
            &self.texture_view,
            &self.look.base,
            &self.sampler,
        );
    }
}

/// The local poses `table` (normally [`HOLD_POSE`]) gives the bones of
/// `skeleton` it names, and if `steady` the rest pose of every bone they
/// hang from; bones the skeleton doesn't have are left out.
fn hold_pose(
    rig: &Rig,
    id: oxel_asset::SkeletonId,
    skeleton: &oxel_asset::SkeletonData,
    table: &[(&str, [f32; 3])],
    steady: bool,
) -> Vec<(usize, BonePose)> {
    let tracks: Vec<oxel_asset::TrackData> = table
        .iter()
        .filter_map(|(name, rot)| {
            let bone = skeleton.bones.iter().position(|b| b.name == *name)?;
            Some(oxel_asset::TrackData {
                bone,
                rot: vec![oxel_asset::Key {
                    tick: 0,
                    value: *rot,
                }],
                pos: Vec::new(),
            })
        })
        .collect();
    let anim = AnimData {
        name: "hold".into(),
        skeleton: id,
        length: 1,
        looped: false,
        interp: oxel_asset::format::Interp::Step,
        events: Vec::new(),
        tracks,
    };
    let pose = match oxel_anim::sample_clip(rig, &anim, 0.0) {
        Ok(pose) => pose,
        Err(e) => {
            log::warn!("hold pose: {e}; held bodies play their clips unheld");
            return Vec::new();
        }
    };
    // Steady: the bones the held arm hangs from (pelvis, spine) rest, so
    // the gait's sway doesn't move the hand in the body's frame.
    let mut held: BTreeMap<usize, BonePose> = BTreeMap::new();
    for track in anim.tracks.iter().filter(|_| steady) {
        let mut parent = skeleton.bones.get(track.bone).and_then(|b| b.parent);
        while let Some(p) = parent {
            if let Some(rest) = pose.get(p) {
                held.entry(p).or_insert(*rest);
            }
            parent = skeleton.bones.get(p).and_then(|b| b.parent);
        }
    }
    for track in &anim.tracks {
        if let Some(p) = pose.get(track.bone) {
            held.insert(track.bone, *p);
        }
    }
    held.into_iter().collect()
}

/// A bone's posed transform in its body's space, from its palette joint and
/// its bind transform.
fn bone_transform(joint: &Joint, bind: &DMat4) -> DMat4 {
    DMat4::from_cols_array_2d(&joint.map(|c| c.map(f64::from))) * *bind
}

/// `local` (a transform in the frame of a bone posed at `bone`, in the
/// body's space) placed in the realm by the body instance `parent`.
fn attach(
    parent: &oxel_core::Instance,
    bone: &DMat4,
    local: &oxel_core::Instance,
) -> oxel_core::Instance {
    let (_, bone_rot, _) = bone.to_scale_rotation_translation();
    let scale = f64::from(parent.scale);
    let at = bone.transform_point3(local.pos);
    oxel_core::Instance {
        pos: parent.pos + parent.rot * (at * scale),
        rot: (parent.rot * bone_rot * local.rot).normalize(),
        scale: parent.scale * local.scale,
        skinned: None,
        ..*local
    }
}

/// The joint palette `body` is drawn with when `state` is sampled at
/// `tick`, holding a carried light (the hold pose over the animation) as
/// `hold` says.
fn pose(
    body: &GpuBody,
    anims: &[AnimData],
    state: &AnimState,
    tick: f64,
    hold: Hold,
    ground: Option<&oxel_core::anim_state::GroundPose>,
) -> Result<Vec<Joint>, AnimError> {
    let mut local = oxel_anim::sample_state(&body.rig, anims, state, tick)?;
    oxel_anim::apply_ground(&body.rig, &mut local, ground)?;
    let table: &[(usize, BonePose)] = match hold {
        Hold::None => &[],
        Hold::Arm => &body.hold,
        Hold::Steady => &body.steady,
    };
    for &(bone, held) in table {
        if let Some(p) = local.get_mut(bone) {
            *p = held;
        }
    }
    let bones = oxel_anim::compose(&body.rig, &local)?;
    oxel_anim::palette(&bones, &body.inverse_bind)
}

/// One skinned body posed on the CPU exactly as the renderer draws it, to
/// measure where an item attached to one of its bones is. A game
/// builds the [`oxel_core::HeldOffsets`] tables its carried light follows
/// with it, through [`held_offsets`].
pub struct HeldPoser {
    body: GpuBody,
    anims: Vec<AnimData>,
}

impl HeldPoser {
    /// Prepares `body` of `assets` (its skeleton, rig and hold pose) and
    /// keeps `assets`' animations to sample.
    ///
    /// # Errors
    ///
    /// [`RenderError::Format`] if `assets` has no such body or its skeleton
    /// is missing.
    pub fn new(assets: &AssetSet, body: oxel_asset::BodyId) -> Result<Self, RenderError> {
        let (_, _, bodies) = pack_bodies(assets, None)?;
        let found = usize::try_from(body.0)
            .ok()
            .and_then(|i| bodies.into_iter().nth(i))
            .ok_or_else(|| RenderError::Format(format!("no body {body:?}")))?;
        Ok(Self {
            body: found,
            anims: assets.anims.clone(),
        })
    }

    /// Where an item attached to `bone` at `pos` and `rot` (in the bone's
    /// frame, as in [`oxel_core::Attached`]) is when the body plays `state`
    /// sampled at `tick` and holds as `flags` say (`HOLD`, `STEADY`): its
    /// position and rotation in body axes from the feet, at scale 1.
    ///
    /// # Errors
    ///
    /// [`RenderError::Format`] if the body has no bone `bone` or `state`
    /// names an animation that is missing or keys another skeleton.
    pub fn place(
        &self,
        state: &AnimState,
        tick: f64,
        flags: InstanceFlags,
        bone: &str,
        pos: DVec3,
        rot: DQuat,
    ) -> Result<(DVec3, DQuat), RenderError> {
        let body = &self.body;
        let i = body
            .bones
            .iter()
            .position(|b| b == bone)
            .ok_or_else(|| RenderError::Format(format!("the body has no bone {bone:?}")))?;
        let joints = pose(body, &self.anims, state, tick, Hold::of(flags), None)
            .map_err(|e| RenderError::Format(e.to_string()))?;
        let (joint, bind) = joints
            .get(i)
            .zip(body.bind.get(i))
            .ok_or_else(|| RenderError::Format(format!("bone {bone:?} has no joint")))?;
        let at = |pos, rot| oxel_core::Instance {
            key: EntityKey(0),
            model: oxel_asset::ModelId(0),
            pos,
            rot,
            scale: 1.0,
            flags: InstanceFlags::default(),
            fade: 0,
            skinned: None,
        };
        let placed = attach(
            &at(DVec3::ZERO, DQuat::IDENTITY),
            &bone_transform(joint, bind),
            &at(pos, rot),
        );
        Ok((placed.pos, placed.rot))
    }
}

/// The light offsets a carried light follows while `body` of `assets` plays
/// `anim`: where an item attached to `bone` at `pos` and `rot`
/// (in the bone's frame) is, in body axes from the feet, at each whole tick
/// of the clip from its time 0 up to its length, with the body drawn as a
/// `HOLD` world body (the arm held, every other bone playing). It is the
/// table [`oxel_core::HeldOffsets`] takes.
///
/// # Errors
///
/// [`RenderError::Format`] if `assets` has no such body, animation or bone.
pub fn held_offsets(
    assets: &AssetSet,
    body: oxel_asset::BodyId,
    anim: oxel_asset::AnimId,
    bone: &str,
    pos: DVec3,
    rot: DQuat,
) -> Result<Vec<DVec3>, RenderError> {
    let poser = HeldPoser::new(assets, body)?;
    let length = usize::try_from(anim.0)
        .ok()
        .and_then(|i| assets.anims.get(i))
        .map(|a| a.length)
        .ok_or_else(|| RenderError::Format(format!("no animation {anim:?}")))?;
    let state = AnimState::new(oxel_core::Clip::new(anim, Tick(0)));
    (0..length)
        .map(|t| {
            poser
                .place(&state, f64::from(t), InstanceFlags::HOLD, bone, pos, rot)
                .map(|(p, _)| p)
        })
        .collect()
}

#[expect(
    clippy::disallowed_methods,
    reason = "stage timings for profiling; they're reported, never fed back into anything"
)]
fn now() -> Instant {
    Instant::now()
}

fn libm_floor(v: f64) -> f64 {
    oxel_core::libm::floor(v)
}

fn index(n: u32) -> usize {
    usize::try_from(n).expect("u32 fits in usize")
}

fn target(
    device: &wgpu::Device,
    label: &str,
    size: (u32, u32),
    format: wgpu::TextureFormat,
    usage: wgpu::TextureUsages,
) -> Target {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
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
    });
    let view = texture.create_view(&Default::default());
    Target { texture, view }
}

fn buffer_entry(
    binding: u32,
    visibility: wgpu::ShaderStages,
    ty: wgpu::BufferBindingType,
) -> wgpu::BindGroupLayoutEntry {
    wgpu::BindGroupLayoutEntry {
        binding,
        visibility,
        ty: wgpu::BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    }
}

fn instance_buffer(device: &wgpu::Device, capacity: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("instances"),
        size: capacity * size_of::<GpuInstance>() as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// A buffer of `vertices` posed body positions (three f32 each).
fn posed_buffer(device: &wgpu::Device, vertices: usize) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("posed bodies"),
        size: (vertices.max(1) * size_of::<[f32; 3]>()) as u64,
        usage: wgpu::BufferUsages::VERTEX | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn joint_buffer(device: &wgpu::Device, capacity: u64) -> wgpu::Buffer {
    device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("joints"),
        size: capacity * size_of::<Joint>() as u64,
        usage: wgpu::BufferUsages::STORAGE | wgpu::BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

/// What the world pass binds.
struct WorldResources<'a> {
    frame: &'a wgpu::Buffer,
    instances: &'a wgpu::Buffer,
    joints: &'a wgpu::Buffer,
    textures: &'a wgpu::TextureView,
    sampler: &'a wgpu::Sampler,
    shadows: &'a wgpu::TextureView,
    /// The sun's cascades.
    sun: &'a wgpu::TextureView,
    /// The material maps, shading settings and sky table (bindings 6 to 9).
    look: &'a LookPath,
    /// The ray-traced tier's caster scene and parameters (bindings 13 and 14).
    rt: Option<&'a crate::rt::RtScene>,
}

/// The world pass's bind group; `skinned` adds the joint palettes.
fn world_group(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    r: &WorldResources<'_>,
    skinned: bool,
) -> wgpu::BindGroup {
    let entries = [
        wgpu::BindGroupEntry {
            binding: 0,
            resource: r.frame.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 1,
            resource: r.instances.as_entire_binding(),
        },
        wgpu::BindGroupEntry {
            binding: 2,
            resource: wgpu::BindingResource::TextureView(r.textures),
        },
        wgpu::BindGroupEntry {
            binding: 3,
            resource: wgpu::BindingResource::Sampler(r.sampler),
        },
        wgpu::BindGroupEntry {
            binding: 4,
            resource: wgpu::BindingResource::TextureView(r.shadows),
        },
    ];
    let mut entries = entries.to_vec();
    entries.push(wgpu::BindGroupEntry {
        binding: 6,
        resource: wgpu::BindingResource::TextureView(&r.look.base),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 7,
        resource: wgpu::BindingResource::TextureView(&r.look.surface),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 8,
        resource: r.look.shade.as_entire_binding(),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 9,
        resource: wgpu::BindingResource::TextureView(&r.look.sky),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 10,
        resource: wgpu::BindingResource::TextureView(r.sun),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 11,
        resource: wgpu::BindingResource::TextureView(&r.look.height),
    });
    entries.push(wgpu::BindGroupEntry {
        binding: 12,
        resource: r.look.depths.as_entire_binding(),
    });
    if skinned {
        entries.push(wgpu::BindGroupEntry {
            binding: 5,
            resource: r.joints.as_entire_binding(),
        });
    }
    if let Some(rt) = r.rt {
        entries.push(wgpu::BindGroupEntry {
            binding: 13,
            resource: rt.tlas().as_binding(),
        });
        entries.push(wgpu::BindGroupEntry {
            binding: 14,
            resource: rt.params().as_entire_binding(),
        });
    }
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some(if skinned { "world skinned" } else { "world" }),
        layout,
        entries: &entries,
    })
}

/// The world pipeline over `source`, its vertex stage `entry` reading
/// `format` and its fragment stage `fragment`.
fn world_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: std::borrow::Cow<'_, str>,
    (entry, fragment): (&str, &str),
    format: MeshFormat<'_>,
    depth_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    water_world_pipeline(
        device,
        layout,
        source,
        (entry, fragment),
        None,
        format,
        depth_format,
    )
}

fn water_world_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: std::borrow::Cow<'_, str>,
    (entry, fragment): (&str, &str),
    water_layout: Option<&wgpu::BindGroupLayout>,
    format: MeshFormat<'_>,
    depth_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let source = if device
        .features()
        .contains(wgpu::Features::SHADER_EARLY_DEPTH_TEST)
    {
        source
    } else {
        std::borrow::Cow::Owned(source.replace("@early_depth_test(force)", ""))
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("world"),
        source: wgpu::ShaderSource::Wgsl(source),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("world"),
        bind_group_layouts: &if let Some(w) = water_layout {
            vec![Some(layout), Some(w)]
        } else {
            vec![Some(layout)]
        },
        immediate_size: 0,
    });
    let target = |format| {
        Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: if fragment == "fs_foliage_depth" {
                wgpu::ColorWrites::empty()
            } else {
                wgpu::ColorWrites::ALL
            },
        })
    };
    // Direct light, distance, mask, indirect light, and normal with distance.
    let world_targets = [
        target(LIT_FORMAT),
        target(DIST_FORMAT),
        target(MASK_FORMAT),
        target(AMBIENT_FORMAT),
        target(NORMAL_FORMAT),
    ];
    let near_targets = [target(crate::water::NEAR_WATER_FORMAT)];
    let targets: &[_] = if fragment == "fs_water_near" {
        &near_targets
    } else {
        &world_targets
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("world"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: format.stride,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: format.attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: if matches!(fragment, "fs_water" | "fs_water_near") {
                None
            } else {
                Some(wgpu::Face::Back)
            },
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(fragment != "fs_foliage_shade"),
            // Reverse Z: near is 1, infinity is 0.
            depth_compare: Some(match fragment {
                "fs_foliage_shade" => wgpu::CompareFunction::Equal,
                // Preserve the old land-first tie result at the shoreline.
                "fs_terrain" => wgpu::CompareFunction::GreaterEqual,
                _ => wgpu::CompareFunction::Greater,
            }),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Depth-only prepass pipeline for the ray-traced tier (`targets: &[]`).
#[expect(
    clippy::too_many_arguments,
    reason = "depth prepass pipeline mirrors wgpu descriptor parameters directly"
)]
fn rt_depth_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: std::borrow::Cow<'_, str>,
    entry: &str,
    fragment: Option<&str>,
    format: MeshFormat<'_>,
    compare: wgpu::CompareFunction,
    depth_format: wgpu::TextureFormat,
    reset_stencil_on_pass: bool,
) -> wgpu::RenderPipeline {
    let source = if device
        .features()
        .contains(wgpu::Features::SHADER_EARLY_DEPTH_TEST)
    {
        source
    } else {
        std::borrow::Cow::Owned(source.replace("@early_depth_test(force)", ""))
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rt depth"),
        source: wgpu::ShaderSource::Wgsl(source),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rt depth"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let stencil = if reset_stencil_on_pass {
        let face = wgpu::StencilFaceState {
            compare: wgpu::CompareFunction::Always,
            fail_op: wgpu::StencilOperation::Keep,
            depth_fail_op: wgpu::StencilOperation::Keep,
            pass_op: wgpu::StencilOperation::Replace,
        };
        wgpu::StencilState {
            front: face,
            back: face,
            read_mask: 0xff,
            write_mask: 0xff,
        }
    } else {
        wgpu::StencilState::default()
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rt depth"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: format.stride,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: format.attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(true),
            depth_compare: Some(compare),
            stencil,
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: fragment.map(|frag| wgpu::FragmentState {
            module: &shader,
            entry_point: Some(frag),
            compilation_options: Default::default(),
            targets: &[],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// `Equal`-depth, no-depth-write, stencil-once shading pipeline for the
/// ray-traced tier.
fn rt_shade_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: std::borrow::Cow<'_, str>,
    (entry, fragment): (&str, &str),
    format: MeshFormat<'_>,
    depth_format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let source = if device
        .features()
        .contains(wgpu::Features::SHADER_EARLY_DEPTH_TEST)
    {
        source
    } else {
        std::borrow::Cow::Owned(source.replace("@early_depth_test(force)", ""))
    };
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("rt shade"),
        source: wgpu::ShaderSource::Wgsl(source),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("rt shade"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    let target = |format| {
        Some(wgpu::ColorTargetState {
            format,
            blend: None,
            write_mask: wgpu::ColorWrites::ALL,
        })
    };
    let targets = [
        target(LIT_FORMAT),
        target(DIST_FORMAT),
        target(MASK_FORMAT),
        target(AMBIENT_FORMAT),
        target(NORMAL_FORMAT),
        target(crate::rt::RT_AO_FORMAT),
    ];
    let face = wgpu::StencilFaceState {
        compare: wgpu::CompareFunction::Equal,
        fail_op: wgpu::StencilOperation::Keep,
        depth_fail_op: wgpu::StencilOperation::Keep,
        pass_op: wgpu::StencilOperation::IncrementClamp,
    };
    let stencil = wgpu::StencilState {
        front: face,
        back: face,
        read_mask: 0xff,
        write_mask: 0xff,
    };
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("rt shade"),
        layout: Some(&pipeline_layout),
        vertex: wgpu::VertexState {
            module: &shader,
            entry_point: Some(entry),
            compilation_options: Default::default(),
            buffers: &[Some(wgpu::VertexBufferLayout {
                array_stride: format.stride,
                step_mode: wgpu::VertexStepMode::Vertex,
                attributes: format.attributes,
            })],
        },
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            front_face: wgpu::FrontFace::Ccw,
            cull_mode: Some(wgpu::Face::Back),
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: depth_format,
            depth_write_enabled: Some(false),
            depth_compare: Some(wgpu::CompareFunction::Equal),
            stencil,
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &targets,
        }),
        multiview_mask: None,
        cache: None,
    })
}

fn present_pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    format: wgpu::TextureFormat,
) -> wgpu::RenderPipeline {
    let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("present"),
        source: wgpu::ShaderSource::Wgsl(include_str!("shaders/present.wgsl").into()),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("present"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("present"),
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
            targets: &[Some(wgpu::ColorTargetState {
                format,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// Uploads the texture array (one white layer if there are no textures).
fn upload_textures(gpu: &Gpu, assets: &AssetSet) -> Result<wgpu::TextureView, RenderError> {
    let mut textures = assets.textures.clone();
    if textures.is_empty() {
        textures.push(oxel_asset::TextureData {
            width: 8,
            height: 8,
            pixels: vec![[255; 4]; 64],
        });
    }
    let array = TextureArray::build(&textures).map_err(|e| RenderError::Format(e.to_string()))?;
    let layers = u32::try_from(array.levels.len())
        .map_err(|_| RenderError::Format("too many textures".into()))?;
    let texture = gpu.device.create_texture(&wgpu::TextureDescriptor {
        label: Some("textures"),
        size: wgpu::Extent3d {
            width: LAYER_SIZE,
            height: LAYER_SIZE,
            depth_or_array_layers: layers,
        },
        mip_level_count: MIP_LEVELS,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: CANVAS_FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (layer, mips) in (0..layers).zip(&array.levels) {
        for (mip, bytes) in (0..MIP_LEVELS).zip(mips) {
            let edge = LAYER_SIZE >> mip;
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
                    bytes_per_row: Some(edge * 4),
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
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    Ok(view)
}

/// Only an ordinary instance has an entity key unique to that model.
fn lod_key(key: EntityKey, flags: InstanceFlags) -> Option<EntityKey> {
    (flags.0 & (crate::foliage::VISUAL | crate::line::PART) == 0).then_some(key)
}

/// The level of detail for a model `size` canvas pixels across, given the level it had.
fn instance_lod(
    lods: &[(f32, Option<GpuMesh>)],
    size: f32,
    key: EntityKey,
    flags: InstanceFlags,
    previous: &BTreeMap<EntityKey, usize>,
    seen: &mut BTreeMap<EntityKey, usize>,
) -> usize {
    if lods.len() == 1 {
        return 0;
    }
    let Some(key) = lod_key(key, flags) else {
        return select_lod(lods, size, None);
    };
    let level = select_lod(lods, size, previous.get(&key).copied());
    seen.insert(key, level);
    level
}

/// Select a level with hysteresis when a previous choice exists.
fn select_lod(lods: &[(f32, Option<GpuMesh>)], size: f32, previous: Option<usize>) -> usize {
    // The coarsest level whose threshold the size is under.
    let target = lods
        .iter()
        .rposition(|&(below, _)| size < below)
        .unwrap_or(0);
    let mut level = previous.unwrap_or(target).min(lods.len() - 1);
    if level < target {
        return target;
    }
    while level > target && size >= lods[level].0 * LOD_HYSTERESIS {
        level -= 1;
    }
    level
}

/// The animation band for a body `distance` metres from the camera, given
/// the band it had: the farthest band it has reached switches at once, and
/// a nearer one only once the body is 15% inside its boundary.
fn select_band(distance: f64, previous: Option<usize>) -> usize {
    let target = ANIM_BANDS
        .iter()
        .rposition(|&(from, _)| distance >= from)
        .unwrap_or(0);
    let mut band = previous.unwrap_or(target).min(ANIM_BANDS.len() - 1);
    if band < target {
        return target;
    }
    while band > target && distance * BAND_HYSTERESIS < ANIM_BANDS[band].0 {
        band -= 1;
    }
    band
}

/// The tick a body in `band` is sampled at: the fractional render tick in
/// the first band, otherwise `floor(tick / step) * step` of the whole tick,
/// in integers, so stepped poses are identical between runs.
fn sample_tick(band: usize, render_tick: f64, whole_tick: Tick) -> f64 {
    let step = ANIM_BANDS[band].1;
    if step == 1 {
        return render_tick;
    }
    // Ticks stay far below 2^52, where u64 to f64 is exact.
    (whole_tick.0 / step * step) as f64
}

type Packed = (Vec<GpuVertex>, Vec<u32>, Vec<u32>, Vec<GpuModel>);

// Partition only after displacement and contact pinning. Triangle membership
// changes here; positions, adjacency, colliders and LOD selection do not.
fn spatial_parts(mesh: &MeshData, first: u32, parts: &mut [Part]) -> Vec<u32> {
    fn split(mesh: &MeshData, triangles: &mut [[u32; 3]], slots: &mut [Part], first: u32) {
        if triangles.is_empty() {
            return;
        }
        let point = |i: u32| Vec3::from_array(mesh.vertices[index(i)].pos);
        let mut lo = Vec3::splat(f32::INFINITY);
        let mut hi = Vec3::splat(f32::NEG_INFINITY);
        for p in triangles.iter().flatten().map(|&i| point(i)) {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        if slots.len() == 1 || triangles.len() == 1 {
            let center = (lo + hi) * 0.5;
            let radius = triangles
                .iter()
                .flatten()
                .map(|&i| point(i).distance(center))
                .fold(0.0_f32, f32::max);
            slots[0] = Part {
                sphere: center.extend(radius + 0.01),
                axes: Some([
                    Vec3::X * ((hi.x - lo.x) * 0.5 + 0.01),
                    Vec3::Y * ((hi.y - lo.y) * 0.5 + 0.01),
                    Vec3::Z * ((hi.z - lo.z) * 0.5 + 0.01),
                ]),
                first_index: first,
                index_count: u32::try_from(triangles.len() * 3).expect("mesh index count fits u32"),
                solid: triangles.iter().flatten().all(|&i| {
                    let v = &mesh.vertices[index(i)];
                    v.layer == oxel_asset::mesh::NO_TEXTURE
                        || v.flags & (oxel_asset::mesh::FLAG_CUTOUT | oxel_asset::mesh::FLAG_DITHER)
                            == 0
                }),
            };
            return;
        }
        let extent = hi - lo;
        let axis = if extent.x >= extent.y && extent.x >= extent.z {
            0
        } else if extent.y >= extent.z {
            1
        } else {
            2
        };
        let centroid =
            |t: &[u32; 3]| (point(t[0])[axis] + point(t[1])[axis] + point(t[2])[axis]) / 3.0;
        triangles.sort_by(|a, b| centroid(a).total_cmp(&centroid(b)));
        let middle = triangles.len() / 2;
        let (left, right) = triangles.split_at_mut(middle);
        let count = slots.len() / 2;
        let (a, b) = slots.split_at_mut(count);
        split(mesh, left, a, first);
        split(
            mesh,
            right,
            b,
            first + u32::try_from(middle * 3).expect("mesh index count fits u32"),
        );
    }
    let mut triangles = mesh.indices.as_chunks::<3>().0.to_vec();
    split(mesh, &mut triangles, parts, first);
    triangles.into_iter().flatten().collect()
}

fn pack(assets: &AssetSet, rt: bool) -> Result<Packed, RenderError> {
    let mut vertices = Vec::new();
    let mut indices = Vec::new();
    let mut ao_indices = Vec::new();
    let mut out = Vec::new();
    let too_big = || RenderError::Format("meshes exceed 2^31 vertices or 2^32 indices".into());
    let add = |mesh: &MeshData,
               vertices: &mut Vec<GpuVertex>,
               indices: &mut Vec<u32>,
               ao_indices: &mut Vec<u32>| {
        let first_index = u32::try_from(indices.len()).map_err(|_| too_big())?;
        let shadow_first = indices
            .len()
            .checked_add(mesh.indices.len())
            .and_then(|n| u32::try_from(n).ok())
            .ok_or_else(too_big)?;
        let mut parts = [Part::default(); CASTER_PARTS];
        let ordered = spatial_parts(mesh, shadow_first, &mut parts);
        let has_coverage = !parts.iter().all(|p| p.index_count == 0 || p.solid);
        let solid = if !rt {
            crate::rt::SolidGeometry::None
        } else if !has_coverage && !mesh.indices.is_empty() {
            crate::rt::SolidGeometry::Same
        } else {
            let ao_first = u32::try_from(ao_indices.len()).map_err(|_| too_big())?;
            let mut solid_count = 0usize;
            for tri in mesh.indices.as_chunks::<3>().0 {
                let is_solid = tri.iter().all(|&i| {
                    let v = &mesh.vertices[index(i)];
                    v.layer == oxel_asset::mesh::NO_TEXTURE
                        || v.flags & (oxel_asset::mesh::FLAG_CUTOUT | oxel_asset::mesh::FLAG_DITHER)
                            == 0
                });
                if is_solid {
                    ao_indices.extend_from_slice(tri);
                    solid_count += 3;
                }
            }
            if solid_count == 0 {
                crate::rt::SolidGeometry::None
            } else if solid_count == mesh.indices.len() {
                ao_indices.truncate(index(ao_first));
                crate::rt::SolidGeometry::Same
            } else {
                crate::rt::SolidGeometry::Separate {
                    first_index: ao_first,
                    index_count: u32::try_from(solid_count).map_err(|_| too_big())?,
                }
            }
        };
        let gpu = GpuMesh {
            first_index,
            index_count: u32::try_from(mesh.indices.len()).map_err(|_| too_big())?,
            base_vertex: i32::try_from(vertices.len()).map_err(|_| too_big())?,
            parts,
            has_coverage,
            solid,
        };
        vertices.extend(mesh.vertices.iter().map(|v| GpuVertex {
            pos: v.pos,
            normal: v.normal,
            color: v.color,
            uv: v.uv,
            tangent: v.tangent,
            bitangent: v.bitangent,
            layer: v.layer,
            flags: v.flags,
        }));
        indices.extend_from_slice(&mesh.indices);
        indices.extend_from_slice(&ordered);
        Ok::<_, RenderError>(gpu)
    };
    for model in &assets.models {
        let mut lods = Vec::new();
        let mut any_vertex = false;
        let mut all_emissive = true;
        for lod in &model.lods {
            let mesh = match &lod.mesh {
                Some(m) => {
                    for v in &m.vertices {
                        any_vertex = true;
                        all_emissive &= v.flags & oxel_asset::mesh::FLAG_EMISSIVE != 0;
                    }
                    Some(add(m, &mut vertices, &mut indices, &mut ao_indices)?)
                }
                None => None,
            };
            lods.push((lod.below_px, mesh));
        }
        if lods.is_empty() {
            lods.push((f32::INFINITY, None));
        }
        // Displacement shrinks the finest level; coarser base geometry can
        // extend beyond it. Broad culling must cover every selectable level.
        let points = || {
            model
                .lods
                .iter()
                .filter_map(|l| l.mesh.as_ref())
                .flat_map(|m| &m.vertices)
                .map(|v| Vec3::from_array(v.pos))
        };
        let (mut lo, mut hi) = (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY));
        for p in points() {
            lo = lo.min(p);
            hi = hi.max(p);
        }
        let center = if lo.x.is_finite() {
            (lo + hi) * 0.5
        } else {
            Vec3::ZERO
        };
        let radius = points().map(|p| p.distance(center)).fold(0.0_f32, f32::max) + 0.01;
        out.push(GpuModel {
            lods,
            center,
            radius,
            origin_radius: center.as_dvec3().length() + f64::from(radius),
            emissive_only: any_vertex && all_emissive,
        });
    }
    // wgpu rejects zero-sized buffers; keep one dummy element so empty asset sets work.
    if vertices.is_empty() {
        vertices.push(GpuVertex::zeroed());
    }
    if indices.is_empty() {
        indices.push(0);
    }
    Ok((vertices, indices, ao_indices, out))
}

/// Appends `level`'s vertices to `vertices` and returns the first one's index.
fn push_skin_vertices(
    assets: &AssetSet,
    level: &oxel_asset::BodyLevel,
    vertices: &mut Vec<GpuSkinVertex>,
) -> Result<i32, RenderError> {
    let base = i32::try_from(vertices.len())
        .map_err(|_| RenderError::Format("bodies exceed 2^31 vertices".into()))?;
    // Each vertex takes the material of the first triangle using it.
    let mut vertex_material = vec![None; level.positions.len()];
    for (tri, id) in level.triangles.iter().zip(&level.materials) {
        for &v in tri {
            if let Some(slot) = vertex_material.get_mut(index(v)) {
                slot.get_or_insert(*id);
            }
        }
    }
    for (v, (&pos, &normal)) in level.positions.iter().zip(&level.normals).enumerate() {
        let material = vertex_material[v]
            .and_then(|id: oxel_asset::MaterialId| assets.materials.get(index(id.0)));
        // Texture coordinates in texels of the material's map or
        // text texture, and metres per texel along them.
        let (layer, texels) = material
            .map(|m| (m.surface.layer, texel_size(assets, &m.surface)))
            .filter(|&(layer, texels)| layer != oxel_asset::NO_TEXTURE && texels > 0.0)
            .unwrap_or((oxel_asset::NO_TEXTURE, 1.0));
        let at = |list: &[[f32; 3]]| list.get(v).copied().unwrap_or_default();
        let uv = level.uvs.get(v).copied().unwrap_or_default();
        vertices.push(GpuSkinVertex {
            pos,
            normal,
            color: material.map_or(BODY_COLOR, |m| m.surface.tint),
            joints: level.joints[v],
            weights: level.weights[v],
            surface: material.map_or(0, |m| m.surface.flags),
            uv: uv.map(|x| x * texels),
            tangent: at(&level.tangents).map(|x| x / texels),
            bitangent: at(&level.bitangents).map(|x| x / texels),
            layer,
        });
    }
    Ok(base)
}

/// Appends a dressing's indices to `indices`: per level (its vertices,
/// with base vertex `bases[k]`, and the triangles drawn), the triangles in
/// slices of height for the shadow faces, then the full-detail level's arm
/// triangles; `lods` picks levels by size as the body file says.
struct DressingLevel<'a> {
    level: &'a oxel_asset::BodyLevel,
    triangles: Vec<[u32; 3]>,
    solid: Vec<[u32; 3]>,
}

fn pack_dressing(
    lods: &[oxel_asset::BodyLodData],
    levels: &[DressingLevel<'_>],
    bases: &[i32],
    arm_bones: &[bool],
    indices: &mut Vec<u32>,
    rt_device: Option<&wgpu::Device>,
) -> Result<Dressing, RenderError> {
    let too_big = || RenderError::Format("bodies exceed 2^32 indices".into());
    let mut meshes = Vec::new();
    let mut slices = Vec::new();
    let mut rt_solid = Vec::new();
    for (entry, &base_vertex) in levels.iter().zip(bases) {
        let first_index = u32::try_from(indices.len()).map_err(|_| too_big())?;
        meshes.push(GpuMesh {
            first_index,
            index_count: u32::try_from(entry.triangles.len() * 3).map_err(|_| too_big())?,
            base_vertex,
            parts: [Part::default(); crate::shadow::CASTER_PARTS],
            has_coverage: entry.solid.len() != entry.triangles.len(),
            solid: crate::rt::SolidGeometry::None,
        });
        // In slices of height, so a shadow face draws only the slices it sees.
        let mut sliced = entry.triangles.clone();
        slices.push(SliceLevel::cut(entry.level, &mut sliced, first_index));
        indices.extend(sliced.iter().flatten());
        if let Some(device) = rt_device {
            let flat: Vec<u32> = entry.solid.iter().flatten().copied().collect();
            let count = u32::try_from(flat.len()).map_err(|_| too_big())?;
            let buf = (count > 0).then(|| {
                (
                    buffer_init(
                        device,
                        "rt body solid indices",
                        bytemuck::cast_slice(&flat),
                        wgpu::BufferUsages::INDEX | wgpu::BufferUsages::BLAS_INPUT,
                    ),
                    count,
                )
            });
            rt_solid.push(buf);
        }
    }
    // The arms: an index subset of the full-detail level.
    let arms = match (levels.first(), meshes.first()) {
        (Some(entry), Some(full)) => {
            let arm = oxel_asset::body::arm_subset(entry.level, &entry.triangles, arm_bones);
            let mesh = GpuMesh {
                first_index: u32::try_from(indices.len()).map_err(|_| too_big())?,
                index_count: u32::try_from(arm.len() * 3).map_err(|_| too_big())?,
                base_vertex: full.base_vertex,
                parts: [Part::default(); crate::shadow::CASTER_PARTS],
                has_coverage: false,
                solid: crate::rt::SolidGeometry::None,
            };
            indices.extend(arm.iter().flatten());
            (mesh.index_count > 0).then_some(mesh)
        }
        _ => None,
    };
    Ok(Dressing {
        lods: body_lods(lods, &meshes),
        slices,
        arms,
        rt_solid,
    })
}

/// A body's LOD list in the form [`select_lod`] takes: each entry's
/// threshold and the mesh of the level it names. `meshes` holds the body's levels.
fn body_lods(lods: &[oxel_asset::BodyLodData], meshes: &[GpuMesh]) -> Vec<(f32, Option<GpuMesh>)> {
    let mut lods: Vec<(f32, Option<GpuMesh>)> = lods
        .iter()
        .map(|l| (l.below_px, l.level.and_then(|i| meshes.get(i).copied())))
        .collect();
    if lods.is_empty() {
        lods.push((f32::INFINITY, meshes.first().copied()));
    }
    lods
}

type PackedBodies = (Vec<GpuSkinVertex>, Vec<u32>, Vec<GpuBody>);

/// How many texels span a body material's texture (its 0 to 1 texture
/// coordinates): a map set's size, or a text texture's width; 0 if the
/// layer isn't in the asset set.
fn texel_size(assets: &AssetSet, surface: &oxel_asset::Surface) -> f32 {
    let i = index(surface.layer);
    let size = if surface.flags & oxel_asset::mesh::FLAG_PBR != 0 {
        assets.maps.get(i).map(|m| m.size)
    } else {
        assets.textures.get(i).map(|t| t.width)
    };
    // Sizes are at most a few thousand texels.
    size.map_or(0.0, |s| s as f32)
}

/// Flattens every body's levels into one vertex and one index list, and
/// prepares each body's rig for posing.
fn pack_bodies(
    assets: &AssetSet,
    rt_device: Option<&wgpu::Device>,
) -> Result<PackedBodies, RenderError> {
    let is_cutout = |m: oxel_asset::MaterialId| {
        assets
            .materials
            .get(index(m.0))
            .is_some_and(|mat| mat.surface.flags & oxel_asset::mesh::FLAG_CUTOUT != 0)
    };
    let mut vertices = Vec::new();
    let mut indices: Vec<u32> = Vec::new();
    let mut out = Vec::new();
    for body in &assets.bodies {
        let skeleton = usize::try_from(body.skeleton.0)
            .ok()
            .and_then(|i| assets.skeletons.get(i))
            .ok_or_else(|| RenderError::Format(format!("body {:?} has no skeleton", body.name)))?;
        let arm_bones = oxel_asset::body::arm_bones(skeleton);
        let mut bases = Vec::new();
        for level in &body.levels {
            bases.push(push_skin_vertices(assets, level, &mut vertices)?);
        }
        let levels: Vec<DressingLevel<'_>> = body
            .levels
            .iter()
            .map(|level| {
                let solid = level
                    .triangles
                    .iter()
                    .zip(&level.materials)
                    .filter(|&(_, &mat)| !is_cutout(mat))
                    .map(|(&tri, _)| tri)
                    .collect();
                DressingLevel {
                    level,
                    triangles: level.triangles.clone(),
                    solid,
                }
            })
            .collect();
        let dress = pack_dressing(
            &body.lods,
            &levels,
            &bases,
            &arm_bones,
            &mut indices,
            rt_device,
        )?;
        // Every part side by side, for garment sets other than the outfit.
        let wardrobe = if body.garments.is_empty() {
            None
        } else {
            let wardrobe = body.wardrobe();
            let mut base_vertex = Vec::new();
            for level in &wardrobe.levels {
                base_vertex.push(push_skin_vertices(assets, level, &mut vertices)?);
            }
            Some(GpuWardrobe {
                wardrobe,
                base_vertex,
                lods: body.lods.clone(),
                arm_bones: arm_bones.clone(),
            })
        };
        let outfit = body
            .outfit_garments(body.outfit.as_deref())
            .unwrap_or_default();
        let rig = Rig::new(body.skeleton, skeleton);
        let hold = hold_pose(&rig, body.skeleton, skeleton, &HOLD_POSE, false);
        let steady = hold_pose(&rig, body.skeleton, skeleton, &HOLD_POSE, true);
        let bind = body
            .inverse_bind
            .iter()
            .map(|ib| DMat4::from_cols_array_2d(&ib.map(|c| c.map(f64::from))).inverse())
            .collect();
        let bones = skeleton.bones.iter().map(|b| b.name.clone()).collect();
        // The bounding sphere of the full-detail rest pose, centred on its box.
        let full = body.levels.first().map_or(&[][..], |l| &l.positions[..]);
        let (lo, hi) = full.iter().fold(
            (Vec3::splat(f32::INFINITY), Vec3::splat(f32::NEG_INFINITY)),
            |(lo, hi), &p| (lo.min(Vec3::from_array(p)), hi.max(Vec3::from_array(p))),
        );
        let center = if full.is_empty() {
            Vec3::ZERO
        } else {
            (lo + hi) * 0.5
        };
        let radius = full
            .iter()
            .map(|&p| (Vec3::from_array(p) - center).length())
            .fold(0.0, f32::max);
        out.push(GpuBody {
            dress,
            outfit,
            wardrobe,
            dressings: BTreeMap::new(),
            center,
            radius,
            rig,
            inverse_bind: body.inverse_bind.clone(),
            hold,
            steady,
            bind,
            bones,
        });
    }
    // wgpu rejects zero-sized buffers.
    if vertices.is_empty() {
        vertices.push(GpuSkinVertex::zeroed());
    }
    if indices.is_empty() {
        indices.push(0);
    }
    Ok((vertices, indices, out))
}

pub(crate) fn buffer_init(
    device: &wgpu::Device,
    label: &str,
    data: &[u8],
    usage: wgpu::BufferUsages,
) -> wgpu::Buffer {
    // Mapped buffers must be a multiple of 4 bytes long; every caller passes 4-byte elements.
    let buf = device.create_buffer(&wgpu::BufferDescriptor {
        label: Some(label),
        size: data.len() as u64,
        usage,
        mapped_at_creation: true,
    });
    buf.slice(..)
        .get_mapped_range_mut()
        .expect("a buffer created mapped can be written")
        .copy_from_slice(data);
    buf.unmap();
    buf
}

/// Copies a texture with `bpp` bytes per pixel to the CPU, rows unpadded.
///
/// # Errors
///
/// Returns [`RenderError::Map`] if the readback buffer can't be mapped.
pub fn read_texture(gpu: &Gpu, texture: &wgpu::Texture, bpp: u32) -> Result<Vec<u8>, RenderError> {
    let (width, height) = (texture.width(), texture.height());
    let row = u64::from(width) * u64::from(bpp);
    let align = u64::from(wgpu::COPY_BYTES_PER_ROW_ALIGNMENT);
    let padded = row.div_ceil(align) * align;
    let buf = gpu.device.create_buffer(&wgpu::BufferDescriptor {
        label: Some("readback"),
        size: padded * u64::from(height),
        usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
        mapped_at_creation: false,
    });
    let mut encoder = gpu
        .device
        .create_command_encoder(&wgpu::CommandEncoderDescriptor {
            label: Some("readback"),
        });
    encoder.copy_texture_to_buffer(
        texture.as_image_copy(),
        wgpu::TexelCopyBufferInfo {
            buffer: &buf,
            layout: wgpu::TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(
                    u32::try_from(padded)
                        .map_err(|_| RenderError::Format("texture too wide to read back".into()))?,
                ),
                rows_per_image: Some(height),
            },
        },
        texture.size(),
    );
    gpu.queue.submit([encoder.finish()]);
    let (tx, rx) = std::sync::mpsc::channel();
    buf.slice(..).map_async(wgpu::MapMode::Read, move |r| {
        let _ = tx.send(r);
    });
    gpu.device
        .poll(wgpu::PollType::wait_indefinitely())
        .map_err(|e| RenderError::Map(e.to_string()))?;
    rx.recv()
        .map_err(|_| RenderError::Map("map callback dropped".into()))?
        .map_err(|e| RenderError::Map(e.to_string()))?;
    let row = usize::try_from(row).expect("row bytes fit in usize");
    let padded = usize::try_from(padded).expect("padded row bytes fit in usize");
    let mut out = Vec::with_capacity(row * usize::try_from(height).expect("u32 fits in usize"));
    {
        let data = buf
            .slice(..)
            .get_mapped_range()
            .map_err(|e| RenderError::Map(e.to_string()))?;
        for chunk in data.chunks_exact(padded) {
            out.extend_from_slice(&chunk[..row]);
        }
    }
    buf.unmap();
    Ok(out)
}

#[cfg(test)]
mod tests {
    #[test]
    fn foliage_column_change_only_rebuilds_the_cascades_it_reaches() {
        use super::*;
        use crate::foliage::{Cache, Plant};
        use oxel_asset::ModelId;

        let mut cache = Cache::default();
        let eye = DVec3::ZERO;
        let sky = Sky {
            hour: 12.0,
            sun: DVec3::Y,
            moon: -DVec3::Y,
            pole: DVec3::Z,
            illuminance: 8.0,
            haze: 1.0,
            daylight: 1.0,
        };
        let sun = sun_cascades(Some(sky), eye, false);
        assert_eq!(sun.len(), CASCADES);
        let mut foliage: [SunFoliage; CASCADES] = std::array::from_fn(|_| SunFoliage::default());
        let empty = crate::foliage::Cache::default();
        for (batch, cascade) in foliage.iter_mut().zip(&sun) {
            assert!(batch.update_source(&cache, &empty, 0, cascade).is_some());
        }
        cache.insert(
            (2, 0),
            vec![Plant {
                key: EntityKey(1),
                pos: DVec3::new(144.0, 0.0, 25.0),
                yaw: 0.0,
                tilt: DQuat::IDENTITY,
                scale: 1.0,
                near: ModelId(0),
                mid: ModelId(0),
                impostors: [ModelId(0); 8],
                range: 384.0,
                near_range: 0.0,
                casts_shadow: true,
            }],
            &|_| 0.0,
        );
        let rebuilt: Vec<_> = foliage
            .iter_mut()
            .zip(&sun)
            .map(|(batch, cascade)| batch.update_source(&cache, &empty, 0, cascade).is_some())
            .collect();
        assert_eq!(rebuilt, [false, false, false, true]);
    }

    #[test]
    fn world_timestamps_are_optional_and_preserve_pixels() {
        use super::*;
        let gpu = Gpu::new(&crate::AdapterChoice::Software).unwrap();
        let assets = AssetSet::from_meshes(
            vec![oxel_asset::MeshData::cuboid([1.0; 3], [0.5; 3])],
            Vec::new(),
        );
        let snapshot = Snapshot::default();
        let mut reference = None;
        for (profile, profile_world) in [(false, true), (true, false), (true, true)] {
            let mut renderer = Renderer::new(
                &gpu,
                RenderConfig {
                    profile,
                    profile_world,
                    ..Default::default()
                },
                &assets,
            )
            .unwrap();
            let info = renderer.render(&gpu, &snapshot, &snapshot, 1.0);
            let supported = gpu
                .device
                .features()
                .contains(wgpu::Features::TIMESTAMP_QUERY_INSIDE_PASSES);
            assert_eq!(
                info.world_gpu.is_some(),
                profile && profile_world && supported
            );
            assert_eq!(info.water_gpu.is_some(), info.world_gpu.is_some());
            if let Some(parts) = info.world_gpu {
                assert!(parts.iter().sum::<Duration>() > Duration::ZERO);
                let [copies, water] = info.water_gpu.unwrap();
                assert!(copies > Duration::ZERO);
                assert!(water > Duration::ZERO);
                assert!(parts[4] >= copies + water);
            }
            let pixels = renderer.capture(&gpu).unwrap().rgba;
            if let Some(expected) = &reference {
                assert_eq!(&pixels, expected);
            } else {
                reference = Some(pixels);
            }
        }
    }

    #[test]
    fn diagnostic_omissions_require_profiling() {
        use super::*;
        assert_eq!(RenderConfig::default().diagnostic_omission(), None);
        for omit in [
            ProfileOmit::Water,
            ProfileOmit::SkinnedBodies,
            ProfileOmit::Models(&[]),
            ProfileOmit::TerrainLevels(0, 2),
        ] {
            for profile in [false, true] {
                let config = RenderConfig {
                    profile,
                    profile_omit: Some(omit),
                    ..Default::default()
                };
                assert_eq!(
                    config.diagnostic_omission(),
                    if profile { Some(omit) } else { None }
                );
            }
        }
    }

    #[test]
    fn terrain_attachment_encodes_normal_and_texel_offset() {
        use super::*;
        use crate::terrain::{TerrainField, TerrainSamples};
        struct Plane(bool);
        impl TerrainField for Plane {
            fn bounds(&self) -> ([f64; 2], [f64; 2]) {
                ([-128.0; 2], [128.0; 2])
            }
            fn sea_level(&self) -> Option<f64> {
                None
            }
            fn ocean_domain(&self) -> Option<crate::terrain::OceanDomain> {
                None
            }
            fn sea_look(&self) -> oxel_water::WaterLook {
                Default::default()
            }
            fn water_geometry(&self) -> Option<oxel_water::WaterScene> {
                None
            }
            fn sample(&self, origin: [f64; 2], spacing: f64, side: usize) -> TerrainSamples {
                let mut weights = [0; TERRAIN_MATERIALS];
                weights[0] = 255;
                TerrainSamples {
                    side,
                    heights: (0..side * side)
                        .map(|i| {
                            if self.0 {
                                (origin[0] + (i % side) as f64 * spacing) as f32
                            } else {
                                0.0
                            }
                        })
                        .collect(),
                    normals: vec![
                        if self.0 {
                            [
                                -std::f32::consts::FRAC_1_SQRT_2,
                                std::f32::consts::FRAC_1_SQRT_2,
                                0.0,
                            ]
                        } else {
                            [0.0, 1.0, 0.0]
                        };
                        side * side
                    ],
                    weights: vec![weights; side * side],
                    water: vec![f32::NAN; side * side],
                }
            }
        }
        let gpu = Gpu::new(&crate::AdapterChoice::Software).unwrap();
        let mut assets = AssetSet::from_meshes(vec![], vec![]);
        assets
            .maps
            .push(oxel_asset::MaterialMaps::filled("flat", [128; 3], 200, 0));
        assets.materials.push(oxel_asset::MaterialData {
            surface: oxel_asset::mesh::Surface {
                flags: oxel_asset::mesh::FLAG_PBR,
                ..oxel_asset::mesh::Surface::textured(0, 128.0)
            },
            color: [0.5; 3],
        });
        for (sloped, expected) in [(false, [0, 0x3c00]), (true, [0xb800, 0x3800])] {
            for snap in [false, true] {
                let mut config = RenderConfig::default();
                config.shading.texel_snap = snap;
                config.shading.mips = false;
                let mut r = Renderer::new(&gpu, config, &assets).unwrap();
                r.set_terrain(
                    &gpu,
                    Some(Terrain {
                        field: std::sync::Arc::new(Plane(sloped)),
                        materials: [oxel_asset::MaterialId(0); TERRAIN_MATERIALS],
                        view_distance: 100.0,
                    }),
                )
                .unwrap();
                let mut scene = Snapshot::default();
                scene.camera.pos = DVec3::new(0.13, 1.62, 0.27);
                scene.camera.pitch = -0.6;
                r.render(&gpu, &scene, &scene, 1.0);
                let (dist, _) = r.capture_debug(&gpu).unwrap();
                let normal = read_texture(&gpu, r.look.normal.texture(), 8).unwrap();
                let mut count = 0;
                let mut shifted = 0;
                for (d, bytes) in dist.iter().zip(normal.as_chunks::<8>().0) {
                    // Keep the contract fixture away from patch skirts and
                    // the finite field boundary at the edge of this scene.
                    if *d <= 0.0 || *d > 20.0 {
                        continue;
                    }
                    let h: Vec<_> = bytes
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|b| u16::from_le_bytes([b[0], b[1]]))
                        .collect();
                    assert_eq!(&h[..2], &expected, "normal must be octahedrally encoded");
                    for offset in &h[2..] {
                        let magnitude = offset & 0x7fff;
                        if snap {
                            assert!(
                                magnitude < 0x2000,
                                "offset is less than one projected mip-zero texel on either plane: d={d}, bits={magnitude:x}"
                            );
                            shifted += usize::from(magnitude != 0);
                        } else {
                            assert_eq!(magnitude, 0, "unsnapped centre equals the pixel point");
                        }
                    }
                    count += 1;
                }
                assert!(count > 1000, "fixture must render terrain");
                if snap {
                    assert!(shifted > 1000, "fixture exercises texel offsets");
                }
            }
        }
    }

    #[test]
    fn foliage_batches_preserve_transforms_fades_and_original_shadow_records() {
        use super::*;
        let mut staging: Vec<_> = (0..4)
            .map(|i| GpuInstance {
                rel_from_model: Mat4::from_translation(Vec3::new(i as f32, 0.0, 0.0))
                    .to_cols_array_2d(),
                params: [crate::foliage::VISUAL, i, 0, 0],
            })
            .collect();
        staging[3].params[0] = InstanceFlags::STATIC.0;
        let originals = staging.clone();
        let draws = [
            (0, 0, 6, 0, true),
            (1, 6, 12, 4, true),
            (2, 0, 6, 0, true),
            (3, 0, 6, 0, true),
        ];
        let batches = foliage_batches(&draws, &mut staging);
        assert_eq!(
            batches,
            [
                (3, 0, 6, 0, 1, true),
                (4, 0, 6, 0, 2, true),
                (6, 6, 12, 4, 1, true),
            ]
        );
        for (a, b) in staging.iter().zip(&originals) {
            assert_eq!(a.params, b.params);
            assert_eq!(a.rel_from_model, b.rel_from_model);
        }
        for (index, original) in [(4, 0), (5, 2), (6, 1)] {
            assert_eq!(staging[index].params, originals[original].params);
            assert_eq!(
                staging[index].rel_from_model,
                originals[original].rel_from_model
            );
        }
    }

    #[test]
    fn static_world_draws_batch_identical_meshes_into_instanced_calls() {
        use super::*;
        let make = |x: f32, flags: u32| GpuInstance {
            rel_from_model: Mat4::from_translation(Vec3::new(x, 0.0, 0.0)).to_cols_array_2d(),
            params: [flags, 0, 0, 0],
        };
        // Adjacent STATIC runs batch together, while interleaved STATIC draws (A, B, A)
        // and dynamic draws preserve their exact original order without reordering.
        let mut staging = vec![
            make(6.0, InstanceFlags::STATIC.0),
            make(5.0, InstanceFlags::STATIC.0),
            make(4.0, InstanceFlags::STATIC.0),
            make(3.0, InstanceFlags::STATIC.0),
            make(2.0, InstanceFlags::STATIC.0),
            make(1.0, 0),
            make(0.0, 0),
        ];
        let draws = [
            (0, 10, 36, 0, false),
            (1, 10, 36, 0, false),
            (2, 10, 36, 0, false),
            (3, 50, 24, 8, false),
            (4, 10, 36, 0, false),
            (5, 10, 36, 0, false),
            (6, 10, 36, 0, false),
        ];
        let batches = foliage_batches(&draws, &mut staging);
        assert_eq!(
            batches,
            [
                (7, 10, 36, 0, 3, false),
                (3, 50, 24, 8, 1, false),
                (4, 10, 36, 0, 1, false),
                (5, 10, 36, 0, 1, false),
                (6, 10, 36, 0, 1, false),
            ]
        );
        // Original draw order (0, 1, 2) is preserved inside the adjacent static batch.
        assert_eq!(staging[7].rel_from_model[3][0], 6.0);
        assert_eq!(staging[8].rel_from_model[3][0], 5.0);
        assert_eq!(staging[9].rel_from_model[3][0], 4.0);
    }
    use super::*;

    /// Only the light whose entity the viewmodel draws is dimmed on it; a
    /// torch as close is not. None casts shadows on the viewmodel.
    #[test]
    fn only_the_carried_light_is_a_fill_on_the_viewmodel() {
        let light = |x: f32, slot: f32| GpuLight {
            pos_radius: [x, 0.0, -0.3, 5.0],
            color: [2.0, 1.0, 0.5, slot],
        };
        // The carried lamp (key 7) and a torch (key 3), both 30 cm away.
        let mut lights = [light(0.1, 0.0), light(-0.1, 1.0), light(9.0, -1.0)];
        let lamp = oxel_core::Instance {
            key: EntityKey(7),
            model: oxel_asset::ModelId(0),
            pos: DVec3::ZERO,
            rot: DQuat::IDENTITY,
            scale: 1.0,
            flags: InstanceFlags::default(),
            fade: 0,
            skinned: None,
        };
        let keys = [EntityKey(7), EntityKey(3), EntityKey(4)];
        viewmodel_lights(&mut lights, &keys, &[lamp]);
        let f = CARRIED_FILL;
        assert_eq!(lights[0].color, [2.0 * f, f, 0.5 * f, -1.0]);
        assert_eq!(lights[1].color, [2.0, 1.0, 0.5, -1.0]);
        assert_eq!(lights[2].color, [2.0, 1.0, 0.5, -1.0]);
    }

    /// Slices cover every triangle once, by height, and their posed bounds
    /// hold the posed vertices: a limb moved out of its rest place still
    /// lies inside its slice's sphere.
    #[test]
    fn body_slices_cover_the_triangles_and_bound_the_pose() {
        let n = BODY_SLICES;
        // Triangle k spans heights k + 0.2 to k + 0.8, so it falls in slice k.
        let mut positions = Vec::new();
        for k in 0..n {
            let y = k as f32;
            positions.extend([
                [0.0, y + 0.2, 0.0],
                [0.1, y + 0.5, 0.0],
                [0.0, y + 0.8, 0.1],
            ]);
        }
        let count = u32::try_from(positions.len()).expect("small");
        // The upper half follows joint 1, the lower joint 0.
        let joints = (0..count)
            .map(|v| {
                if v >= count / 2 {
                    [1, 0, 0, 0]
                } else {
                    [0, 0, 0, 0]
                }
            })
            .collect();
        let level = oxel_asset::BodyLevel {
            weights: vec![[1.0, 0.0, 0.0, 0.0]; positions.len()],
            joints,
            positions,
            ..Default::default()
        };
        // Given highest first, so cutting has to reorder them.
        let mut triangles: Vec<[u32; 3]> = (0..count / 3)
            .rev()
            .map(|k| [3 * k, 3 * k + 1, 3 * k + 2])
            .collect();
        let first = 300;
        let slices = SliceLevel::cut(&level, &mut triangles, first);
        let mut next = first;
        for (s, &(start, len)) in slices.ranges.iter().enumerate() {
            assert_eq!((start, len), (next, 3), "slice {s}");
            next += len;
            let t = triangles[s];
            assert_eq!(t[0] / 3, u32::try_from(s).expect("small"), "slice {s}");
        }
        // Joint 1 swings the upper half 2 m out along +X.
        let moved = Mat4::from_translation(Vec3::new(2.0, 0.0, 0.0)).to_cols_array_2d();
        let palette = [Mat4::IDENTITY.to_cols_array_2d(), moved];
        let posed = slices.pose(&palette);
        assert_eq!(posed.first_index, first);
        for (s, t) in triangles.iter().enumerate() {
            let b = posed.bounds[s];
            for &v in t {
                let p = Vec3::from_array(posed.positions[index(v)]);
                let rest = Vec3::from_array(level.positions[index(v)]);
                let shift = if v >= count / 2 { 2.0 } else { 0.0 };
                assert_eq!(p, rest + Vec3::X * shift, "vertex {v}");
                assert!(
                    (p - b.truncate()).length() <= b.w,
                    "slice {s}: vertex {v} at {p} outside {b}"
                );
            }
            // Bounds follow the pose, not the rest place.
            assert!((b.x - (if s >= n / 2 { 2.05 } else { 0.05 })).abs() < 1e-5);
        }
    }

    /// A window surface is usually BGRA; presenting to one must show the same
    /// pixels as the canvas-format display target.
    #[test]
    fn presents_to_other_formats_unchanged() {
        let gpu = Gpu::new(&crate::AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"));
        let mesh = oxel_asset::MeshData::cuboid([1.0, 1.0, 1.0], [0.7, 0.35, 0.15]);
        let assets = AssetSet::from_meshes(vec![mesh], Vec::new());
        let snapshot = Snapshot {
            camera: oxel_core::CameraState {
                pos: DVec3::new(0.3, 0.2, 3.0),
                yaw: 0.2,
                ..Default::default()
            },
            instances: vec![oxel_core::Instance {
                key: oxel_core::EntityKey(1),
                model: oxel_asset::ModelId(0),
                pos: DVec3::ZERO,
                rot: oxel_core::glam::DQuat::from_rotation_y(0.5),
                scale: 1.0,
                flags: oxel_core::InstanceFlags::STATIC,
                fade: 0,
                skinned: None,
            }],
            ..Default::default()
        };
        let size = (800, 450);
        let mut config = RenderConfig {
            display: Some(DisplayConfig {
                width: size.0,
                height: size.1,
                sharp: false,
            }),
            ..RenderConfig::default()
        };
        // An exact whole-pixel upscale, so scales 1 and 2 sample the same canvas pixels.
        config.stabilizer.enabled = false;
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");
        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        let want = renderer
            .capture_display(&gpu)
            .expect("capture")
            .expect("display target");
        let format = wgpu::TextureFormat::Bgra8UnormSrgb;
        let usage = wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::COPY_SRC;
        let surface = target(&gpu.device, "surface", size, format, usage);
        renderer.present(&gpu, &surface.view, format, size, false);
        let bgra = read_texture(&gpu, &surface.texture, 4).expect("read back");
        let rgba: Vec<u8> = bgra
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|p| [p[2], p[1], p[0], p[3]])
            .collect();
        assert!(
            rgba == want.rgba,
            "BGRA present differs from the display target"
        );
        let lit = want
            .rgba
            .as_chunks::<4>()
            .0
            .iter()
            .filter(|p| p[0] > 40)
            .count();
        assert!(lit > 1000, "the box shows ({lit} lit pixels)");

        // A target smaller than the screen shows its middle, at scale 1.
        let small = (200, 100);
        let target_small = target(&gpu.device, "small", small, CANVAS_FORMAT, usage);
        renderer.present(&gpu, &target_small.view, CANVAS_FORMAT, small, false);
        let got = read_texture(&gpu, &target_small.texture, 4).expect("read back");
        let px = |rgba: &[u8], width: u32, x: u32, y: u32| {
            let i = usize::try_from((y * width + x) * 4).expect("fits");
            [rgba[i], rgba[i + 1], rgba[i + 2], rgba[i + 3]]
        };
        for y in 0..small.1 {
            for x in 0..small.0 {
                // Screen pixel (x + 92, y + 58) of 384x216, which the 2x display
                // shows at (16, 9) + 2s.
                let want_px = px(&want.rgba, size.0, 16 + 2 * (x + 92), 9 + 2 * (y + 58));
                assert_eq!(px(&got, small.0, x, y), want_px, "({x}, {y})");
            }
        }
    }

    #[test]
    fn ui_layer_draws_over_present_and_display() {
        let gpu = Gpu::new(&crate::AdapterChoice::Software).unwrap_or_else(|e| panic!("{e}"));
        let mesh = oxel_asset::MeshData::cuboid([1.0, 1.0, 1.0], [0.7, 0.35, 0.15]);
        let assets = AssetSet::from_meshes(vec![mesh], Vec::new());
        let snapshot = Snapshot::default();
        let size = (400, 300);
        let config = RenderConfig {
            display: Some(DisplayConfig {
                width: size.0,
                height: size.1,
                sharp: false,
            }),
            ..RenderConfig::default()
        };
        let mut renderer = Renderer::new(&gpu, config, &assets).expect("renderer");

        // Push a bright cyan rect in UI at (10, 10, 50, 50).
        let mut ui = UiDrawList::default();
        ui.push_rect([10.0, 10.0, 50.0, 50.0], [0.0, 1.0, 1.0, 1.0]);
        renderer.set_ui(Some(ui));

        renderer.render(&gpu, &snapshot, &snapshot, 1.0);
        let display = renderer
            .capture_display(&gpu)
            .expect("capture")
            .expect("display target");

        // Verify that pixel (20, 20) in the display image has cyan color [0, 255, 255, 255].
        let idx = ((20 * size.0 + 20) * 4) as usize;
        assert_eq!(
            &display.rgba[idx..idx + 4],
            &[0, 255, 255, 255],
            "UI rect pixel should be cyan"
        );
    }

    #[test]
    fn spatial_ranges_cover_gallery_at_every_level_and_bound_final_vertices() {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
        let (sources, binaries) = oxel_asset::build::read_assets(&root).expect("demo assets");
        let text: Vec<(&str, &str)> = sources
            .iter()
            .map(|(n, s)| (n.as_str(), s.as_str()))
            .collect();
        let bins: Vec<(&str, &[u8])> = binaries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        let assets = AssetSet::build_with(&text, &bins).expect("demo brushes build");
        let (_, _, _, packed) = pack(&assets, false).expect("demo meshes pack");
        for (model, bounds) in assets.models.iter().zip(&packed) {
            for mesh in model.lods.iter().filter_map(|l| l.mesh.as_ref()) {
                for v in &mesh.vertices {
                    let distance = Vec3::from_array(v.pos).distance(bounds.center);
                    assert!(
                        distance <= bounds.radius + 1e-5,
                        "{} level extends beyond its culling sphere by {} m",
                        model.name,
                        distance - bounds.radius
                    );
                }
            }
        }
        let gallery = assets
            .models
            .iter()
            .find(|m| m.name == "scene/gallery")
            .expect("gallery brush model");
        for level in &gallery.lods {
            let Some(mesh) = &level.mesh else {
                continue;
            };
            let mut parts = [Part::default(); CASTER_PARTS];
            let ordered = spatial_parts(mesh, 123, &mut parts);
            for count in [1, 8, 16, 32, 64, 128] {
                let mut grid = vec![Part::default(); count];
                spatial_parts(mesh, 0, &mut grid);
                let mut submitted = 0_u64;
                let mut draws = 0;
                for light in [
                    Vec3::ZERO,
                    Vec3::new(6.0, 1.5, -6.0),
                    Vec3::new(12.0, 1.5, -12.0),
                ] {
                    for face in 0..6 {
                        for p in &grid {
                            let mut at_light = *p;
                            at_light.sphere = (p.sphere.truncate() - light).extend(p.sphere.w);
                            if at_light.touches(face) {
                                submitted += u64::from(p.index_count) / 3;
                                draws += 1;
                            }
                        }
                    }
                }
                println!(
                    "gallery LOD {}: {count} parts, {submitted} shadow triangles, {draws} ranges over three lights",
                    level.below_px
                );
            }
            let mut before = mesh.indices.as_chunks::<3>().0.to_vec();
            let mut after = ordered.as_chunks::<3>().0.to_vec();
            before.sort();
            after.sort();
            assert_eq!(
                before, after,
                "all original triangles exactly once, with winding and contacts unchanged"
            );
            let mut next = 123;
            for p in parts.iter().filter(|p| p.index_count > 0) {
                assert_eq!(p.first_index, next);
                next += p.index_count;
                for &i in &ordered[index(p.first_index - 123)..index(next - 123)] {
                    let delta = Vec3::from_array(mesh.vertices[index(i)].pos) - p.sphere.truncate();
                    let axes = p.axes.expect("static ranges have box bounds");
                    for axis in 0..3 {
                        assert!(delta[axis].abs() <= axes[axis][axis]);
                    }
                    assert!(
                        Vec3::from_array(mesh.vertices[index(i)].pos).distance(p.sphere.truncate())
                            <= p.sphere.w
                    );
                }
            }
            assert_eq!(index(next - 123), mesh.indices.len());
            let caster = Caster {
                instance: 0,
                instance_count: 1,
                base_vertex: 0,
                parts,
                signature: 0,
            };
            assert!(
                (0..6).any(|f| caster
                    .ranges(f)
                    .iter()
                    .map(|r| r.end - r.start)
                    .sum::<u32>()
                    < u32::try_from(mesh.indices.len()).unwrap()),
                "spatial culling must omit irrelevant gallery triangles"
            );
            for face in 0..6 {
                let ranges = caster.ranges(face);
                // Every vertex in a face's cone must have its entire range
                // submitted, including geometry behind the eye.
                for p in parts.iter().filter(|p| p.index_count > 0) {
                    let start = index(p.first_index - 123);
                    let end = start + index(p.index_count);
                    if ordered[start..end].iter().any(|&i| {
                        crate::shadow::touches_face(
                            face,
                            Vec3::from_array(mesh.vertices[index(i)].pos),
                            0.0,
                        )
                    }) {
                        assert!(
                            ranges.iter().any(|r| r.start <= p.first_index
                                && r.end >= p.first_index + p.index_count)
                        );
                    }
                }
            }
            for direction in [DVec3::Y, DVec3::new(1.0, 1.0, 1.0).normalize()] {
                let basis = crate::sun::Basis::toward(direction);
                let cascade = crate::sun::cascade(&basis, DVec3::ZERO, 8.0);
                let ranges = caster.ranges_by(|p| p.reaches(&basis, &cascade));
                for p in parts.iter().filter(|p| p.index_count > 0) {
                    let start = index(p.first_index - 123);
                    let end = start + index(p.index_count);
                    if ordered[start..end].iter().any(|&i| {
                        cascade.reaches(
                            &basis,
                            Vec3::from_array(mesh.vertices[index(i)].pos).as_dvec3(),
                            0.0,
                        )
                    }) {
                        assert!(
                            ranges.iter().any(|r| r.start <= p.first_index
                                && r.end >= p.first_index + p.index_count)
                        );
                    }
                }
            }
        }
    }

    /// Ranges holding a cutout or dithered texel keep the discarding shadow
    /// stage, as does every range of a fading instance; untextured surfaces
    /// with the flag can't cut anything out and stay solid.
    #[test]
    fn shadow_ranges_are_solid_only_without_cutouts_or_fades() {
        use oxel_asset::mesh::{FLAG_CUTOUT, FLAG_DITHER};
        let cases = [
            (0, 0, true),
            (0, FLAG_CUTOUT, false),
            (0, FLAG_DITHER, false),
            (oxel_asset::mesh::NO_TEXTURE, FLAG_CUTOUT, true),
            (0, oxel_asset::mesh::FLAG_EMISSIVE, true),
        ];
        for (layer, flags, want) in cases {
            // A plain box at the origin and the tested one 5 m along x.
            let plain = MeshData::cuboid([1.0; 3], [0.5; 3]);
            let mut tested = MeshData::cuboid([1.0; 3], [0.5; 3]);
            for v in &mut tested.vertices {
                v.pos[0] += 5.0;
                v.layer = layer;
                v.flags = flags;
            }
            let base = u32::try_from(plain.vertices.len()).expect("small");
            let mesh = MeshData {
                vertices: [plain.vertices.clone(), tested.vertices].concat(),
                indices: plain
                    .indices
                    .iter()
                    .copied()
                    .chain(tested.indices.iter().map(|i| i + base))
                    .collect(),
            };
            let mut parts = [Part::default(); 2];
            spatial_parts(&mesh, 0, &mut parts);
            let near = |p: &Part| p.sphere.x < 2.5;
            let (a, b) = (parts[0], parts[1]);
            let (plain_part, tested_part) = if near(&a) { (a, b) } else { (b, a) };
            assert!(plain_part.solid, "layer {layer} flags {flags}");
            assert_eq!(tested_part.solid, want, "layer {layer} flags {flags}");
            // A fading instance is never solid.
            let gpu = GpuMesh {
                first_index: 0,
                index_count: 72,
                base_vertex: 0,
                parts: {
                    let mut all = [Part::default(); CASTER_PARTS];
                    all[..2].copy_from_slice(&parts);
                    all
                },
                has_coverage: !want,
                solid: crate::rt::SolidGeometry::None,
            };
            for (fade, solid) in [(0, true), (5, false)] {
                let inst = oxel_core::Instance {
                    key: EntityKey(0),
                    model: oxel_asset::ModelId(0),
                    pos: DVec3::ZERO,
                    rot: DQuat::IDENTITY,
                    scale: 1.0,
                    flags: InstanceFlags::default(),
                    fade,
                    skinned: None,
                };
                let caster = gpu.caster(0, &inst, DVec3::ZERO, 0);
                let plain_after = caster.parts[..2].iter().find(|p| near(p)).expect("near");
                assert_eq!(plain_after.solid, solid, "fade {fade}");
            }
        }
    }

    #[test]
    fn line_parts_do_not_share_lod_history_with_their_owner() {
        use oxel_asset::ModelId;

        let key = EntityKey(7);
        let line = oxel_core::Line {
            key,
            serial: 1,
            from: -DVec3::Z,
            to: -DVec3::Z + DVec3::X,
            model: ModelId(0),
            end_model: Some(ModelId(1)),
            flags: InstanceFlags::STATIC,
        };
        let mut parts = vec![];
        crate::line::append(&[], &[line], 1.0, CameraState::default(), 216, &mut parts);
        assert!(parts.len() > 1);
        let lods = [(f32::INFINITY, None), (40.0, None)];
        // A smaller model with the same key would hold the larger one at
        // level 1 until it reached 46 px if the two shared history.
        let previous = BTreeMap::from([(key, 1)]);
        let mut seen = BTreeMap::new();
        for part in parts {
            assert_eq!(
                instance_lod(&lods, 41.0, part.key, part.flags, &previous, &mut seen),
                0
            );
        }
        assert!(seen.is_empty());
    }

    #[test]
    fn lod_history_only_tracks_ordinary_multilevel_instances() {
        let lods = [(f32::INFINITY, None), (40.0, None)];
        let key = EntityKey(7);
        let previous = BTreeMap::from([(key, 1)]);
        let mut seen = BTreeMap::new();
        // Growing through 40 pixels retains level 1 until 46 pixels.
        assert_eq!(
            instance_lod(&lods, 41.0, key, InstanceFlags(0), &previous, &mut seen),
            1
        );
        assert_eq!(seen.get(&key), Some(&1));
        assert_eq!(
            instance_lod(&lods, 47.0, key, InstanceFlags(0), &previous, &mut seen),
            0
        );
        seen.clear();
        // Renderer-only visuals select the actual level without persistent history.
        assert_eq!(
            instance_lod(
                &lods,
                41.0,
                key,
                InstanceFlags(crate::foliage::VISUAL),
                &previous,
                &mut seen
            ),
            0
        );
        assert!(seen.is_empty());
        assert_eq!(
            instance_lod(
                &lods[..1],
                41.0,
                key,
                InstanceFlags(0),
                &previous,
                &mut seen
            ),
            0
        );
        assert!(seen.is_empty());
    }

    #[test]
    fn lod_selection_has_hysteresis() {
        let m = GpuMesh {
            first_index: 0,
            index_count: 3,
            base_vertex: 0,
            parts: [Part::default(); crate::shadow::CASTER_PARTS],
            has_coverage: false,
            solid: crate::rt::SolidGeometry::None,
        };
        let lods = [
            (f32::INFINITY, Some(m)),
            (40.0, Some(m)),
            (10.0, Some(m)),
            (2.0, None),
        ];
        let cases = [
            (100.0, None, 0),
            (39.0, None, 1),
            (9.0, None, 2),
            (1.0, None, 3),
            // Shrinking past a threshold switches at once.
            (39.0, Some(0), 1),
            // Growing back past it waits for 15% more.
            (41.0, Some(1), 1),
            (46.5, Some(1), 0),
            (9.5, Some(3), 2),
            (60.0, Some(3), 0),
        ];
        for (size, previous, want) in cases {
            assert_eq!(
                select_lod(&lods, size, previous),
                want,
                "{size} from {previous:?}"
            );
        }
    }

    /// Animation bands switch at 8, 20 and 40 m going away, and back only
    /// 15% inside those (6.96, 17.39 and 34.78 m) coming closer.
    #[test]
    fn anim_band_selection_has_hysteresis() {
        let cases = [
            // A body seen for the first time takes its band at once.
            (0.0, None, 0),
            (7.99, None, 0),
            (8.0, None, 1),
            (19.99, None, 1),
            (20.0, None, 2),
            (39.99, None, 2),
            (40.0, None, 3),
            (500.0, None, 3),
            // Going away switches at each threshold.
            (7.99, Some(0), 0),
            (8.0, Some(0), 1),
            (19.99, Some(1), 1),
            (20.0, Some(1), 2),
            (39.99, Some(2), 2),
            (40.0, Some(2), 3),
            (60.0, Some(0), 3),
            // Coming closer waits until 15% inside.
            (7.0, Some(1), 1),
            (6.95, Some(1), 0),
            (17.4, Some(2), 2),
            (17.39, Some(2), 1),
            (34.79, Some(3), 3),
            (34.78, Some(3), 2),
            (30.0, Some(3), 2),
            (17.0, Some(3), 1),
            (2.0, Some(3), 0),
        ];
        for (distance, previous, want) in cases {
            assert_eq!(
                select_band(distance, previous),
                want,
                "{distance} m from {previous:?}"
            );
        }
    }

    /// Stepped bands snap the whole tick down to their step; the first
    /// band keeps the fractional render tick.
    #[test]
    fn sample_tick_snaps_to_the_band_step() {
        let cases = [
            (0, 10.5, 10, 10.5),
            (1, 10.5, 10, 9.0),
            (2, 10.5, 10, 6.0),
            (3, 10.5, 10, 0.0),
            (0, 40.0, 40, 40.0),
            (1, 40.0, 40, 39.0),
            (1, 42.0, 42, 42.0),
            (2, 47.0, 47, 42.0),
            (2, 48.0, 48, 48.0),
            (3, 47.0, 47, 36.0),
            (3, 48.0, 48, 48.0),
        ];
        for (band, render, whole, want) in cases {
            assert_eq!(
                sample_tick(band, render, Tick(whole)),
                want,
                "band {band} at {render}"
            );
        }
    }

    /// The hold pose puts the right hand's grip (between the wrist and the
    /// knuckles) on the lamp's handle: the lamp hangs `LAMP_HANDLE` below
    /// the grip at the demo's `Carry::eye`, with the arms placed at its
    /// `Carry::arms`.
    #[test]
    fn hold_pose_grips_the_carried_lamp() {
        let set = woman_set();
        let body = &set.bodies[0];
        let skeleton = &set.skeletons[0];
        let rig = Rig::new(body.skeleton, skeleton);
        let bone = |name: &str| {
            skeleton
                .bones
                .iter()
                .position(|b| b.name == name)
                .expect("the woman has the bone")
        };
        let (hand, knuckle) = (bone("hand_r"), bone("middle_01_r"));
        let at = |m: &DMat4| m.transform_point3(DVec3::ZERO);
        let grip = |table: &[(&str, [f32; 3])]| {
            let mut local = rig.rest();
            for (b, p) in hold_pose(&rig, body.skeleton, skeleton, table, true) {
                local[b] = p;
            }
            let m = oxel_anim::compose(&rig, &local).expect("composes");
            (at(&m[hand]) + at(&m[knuckle])) / 2.0
        };
        // The demo's carry offsets (`eye`, `arms`, `body` in
        // games/demo/src/carry.rs), which the hold pose was made for.
        let (eye, arms, body_light) = (
            DVec3::new(0.18, -0.19, -0.51),
            DVec3::new(0.0483, -1.4791, -0.0804),
            DVec3::new(0.1307, 1.2891, -0.4266),
        );
        let handle = eye + DVec3::new(0.0, oxel_core::Carry::LAMP_HANDLE, 0.0);
        let held = arms + grip(&HOLD_POSE);
        assert!(
            (held - handle).length() < 0.02,
            "grip {held:.3?}, handle {handle:.3?}"
        );
        // At rest the hand hangs far from it: the pose is what moves it.
        let rest = arms + grip(&[]);
        assert!((rest - handle).length() > 0.3, "rest grip {rest:.3?}");
        // In third person the world body holds it with the same pose, so the
        // lamp hangs below the grip in the feet's frame.
        let body_handle = body_light + DVec3::new(0.0, oxel_core::Carry::LAMP_HANDLE, 0.0);
        let body_grip = grip(&HOLD_POSE);
        assert!(
            (body_grip - body_handle).length() < 0.02,
            "grip {body_grip:.3?}, third-person handle {body_handle:.3?}"
        );
    }

    fn woman_set() -> AssetSet {
        let root = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../../games/demo/assets");
        let (sources, binaries) =
            oxel_asset::build::read_body(&root, "woman").expect("the demo body reads");
        let text: Vec<(&str, &str)> = sources
            .iter()
            .map(|(n, s)| (n.as_str(), s.as_str()))
            .collect();
        let bins: Vec<(&str, &[u8])> = binaries
            .iter()
            .map(|(n, b)| (n.as_str(), b.as_slice()))
            .collect();
        AssetSet::build_with(&text, &bins).expect("the demo body builds")
    }

    /// The demo's woman picks her three levels by projected size at the
    /// thresholds her body file gives (90 and 40 px; culled under 1), with
    /// the same 15% hysteresis as models.
    #[test]
    fn body_lod_selection_at_thresholds() {
        let set = woman_set();
        let (_, _, bodies) = pack_bodies(&set, None).expect("packs");
        let lods = &bodies[0].dress.lods;
        let thresholds: Vec<f32> = lods.iter().map(|l| l.0).collect();
        assert_eq!(thresholds, [f32::INFINITY, 90.0, 40.0, 1.0]);
        let drawn: Vec<bool> = lods.iter().map(|l| l.1.is_some()).collect();
        assert_eq!(drawn, [true, true, true, false]);
        let cases = [
            (90.0, None, 0),
            (89.9, None, 1),
            (40.0, None, 1),
            (39.9, None, 2),
            (1.0, None, 2),
            (0.9, None, 3),
            // Growing back waits for 15% past the threshold.
            (103.4, Some(1), 1),
            (103.5, Some(1), 0),
            (45.9, Some(2), 2),
            (46.0, Some(2), 1),
            (110.0, Some(2), 0),
            // Shrinking switches at once.
            (89.9, Some(0), 1),
            (39.9, Some(0), 2),
        ];
        for (size, previous, want) in cases {
            assert_eq!(
                select_lod(lods, size, previous),
                want,
                "{size} from {previous:?}"
            );
        }
    }

    /// Pin the vertex strides and complete shader sources, including comments.
    #[test]
    fn static_pipeline_is_unchanged() {
        let hash = |s: &str| {
            let mut sig = crate::shadow::Signature::default();
            for b in s.bytes() {
                sig.add(u64::from(b));
            }
            sig.value()
        };
        assert_eq!(std::mem::size_of::<GpuVertex>(), 76);
        assert_eq!(std::mem::size_of::<GpuSkinVertex>(), 100);
        assert_eq!(
            hash(include_str!("shaders/world.wgsl")),
            15085414800646047564
        );
        assert_eq!(
            hash(include_str!("shaders/shadow.wgsl")),
            10818716261620454768
        );
    }
}
