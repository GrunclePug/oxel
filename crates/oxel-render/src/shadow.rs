//! Stage 4: point light shadow maps.
//!
//! Each shadowed light gets six 256x256 faces of an R32Float array texture,
//! holding the distance from the light to the nearest caster. The faces are
//! layers of a plain 2D array, not a cube texture: the world shader picks
//! the face and projects with the same view matrices the faces were rendered
//! with ([`face_views`]), so no cube-map conventions are involved. A face is
//! redrawn only when its light moves or a caster reaching into its frustum
//! changes, and draws only those casters.

use bytemuck::{Pod, Zeroable};
use oxel_core::EntityKey;
use oxel_core::glam::{Mat4, Vec3, Vec4};

use crate::sun::{CASCADES, SUN_SIZE};

/// Lights that can cast shadows at once; further shadowed lights light without them.
pub const MAX_SHADOWS: usize = 4;
/// How much nearer (in metres) another shadowed light must be to take a slot
/// from the light holding it. A metre is far more than a light's grid snap or
/// a carried light's bob, so walking past two torches at almost equal
/// distance hands the slot over once, yet well under the spacing of torches
/// in a room, so the nearest lights still win once the player has moved.
pub const SHADOW_HOLD: f64 = 1.0;

/// Lights the renderer draws at once (the world shader's `MAX_LIGHTS`).
pub const MAX_LIGHTS: usize = 8;
/// How much nearer (in metres of reach distance) another light must be to
/// take a place among the [`MAX_LIGHTS`] lit lights. The same metre as
/// [`SHADOW_HOLD`], for the same reasons: it swallows grid snaps, a carried
/// light's bob and a torch's flickering radius, yet stays under the spacing
/// of lights in a room.
pub const LIGHT_HOLD: f64 = 1.0;

/// Chooses the [`MAX_LIGHTS`] lights that matter most to the view.
/// `candidates` holds every light with its reach distance: the distance from
/// the eye to its snapped position less its radius, negative where its reach
/// covers the eye. `held` is last frame's choice; a held light counts as
/// [`LIGHT_HOLD`] nearer. Ties go to the lower key. Returns the chosen keys
/// in ascending order.
pub fn choose_lights(held: &[EntityKey], candidates: &[(EntityKey, f64)]) -> Vec<EntityKey> {
    let mut ranked: Vec<(f64, EntityKey)> = candidates
        .iter()
        .map(|&(key, dist)| {
            let hold = if held.contains(&key) { LIGHT_HOLD } else { 0.0 };
            (dist - hold, key)
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut chosen: Vec<EntityKey> = Vec::with_capacity(MAX_LIGHTS);
    for (_, key) in ranked {
        if chosen.len() == MAX_LIGHTS {
            break;
        }
        if !chosen.contains(&key) {
            chosen.push(key);
        }
    }
    chosen.sort_unstable();
    chosen
}

/// Gives the shadow slots to the [`MAX_SHADOWS`] lights nearest the camera.
/// `held` is last frame's assignment, `candidates` this frame's
/// shadowed lights with their distance from the eye. A holder counts as
/// [`SHADOW_HOLD`] nearer than it is, ties go to the lower key, and a light
/// that keeps a slot keeps its index, so its cached faces stay valid.
/// Newcomers take the free slots in order of distance, lowest index first.
pub fn assign_shadow_slots(
    held: &[Option<EntityKey>; MAX_SHADOWS],
    candidates: &[(EntityKey, f64)],
) -> [Option<EntityKey>; MAX_SHADOWS] {
    let mut ranked: Vec<(f64, EntityKey)> = candidates
        .iter()
        .map(|&(key, dist)| {
            let hold = if held.contains(&Some(key)) {
                SHADOW_HOLD
            } else {
                0.0
            };
            (dist - hold, key)
        })
        .collect();
    ranked.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    ranked.dedup_by_key(|r| r.1);
    ranked.truncate(MAX_SHADOWS);
    let mut slots = [None; MAX_SHADOWS];
    for (slot, h) in slots.iter_mut().zip(held) {
        if h.is_some_and(|k| ranked.iter().any(|r| r.1 == k)) {
            *slot = *h;
        }
    }
    for &(_, key) in &ranked {
        if slots.contains(&Some(key)) {
            continue;
        }
        if let Some(free) = slots.iter_mut().find(|s| s.is_none()) {
            *free = Some(key);
        }
    }
    slots
}

/// Edge length of a shadow face.
pub const SHADOW_SIZE: u32 = 256;
const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::R32Float;
const DEPTH: wgpu::TextureFormat = wgpu::TextureFormat::Depth32Float;
const NEAR: f32 = 0.02;
/// Distance stored where no caster is.
const FAR: f64 = 1.0e9;
/// Uniform entries are 256 bytes apart, wgpu's dynamic offset alignment.
const FACE_STRIDE: u64 = 256;

/// The six faces' (forward, up) directions, in face order +X, -X, +Y, -Y, +Z, -Z.
const FACES: [(Vec3, Vec3); 6] = [
    (Vec3::X, Vec3::NEG_Y),
    (Vec3::NEG_X, Vec3::NEG_Y),
    (Vec3::Y, Vec3::Z),
    (Vec3::NEG_Y, Vec3::NEG_Z),
    (Vec3::Z, Vec3::NEG_Y),
    (Vec3::NEG_Z, Vec3::NEG_Y),
];

/// The faces' view rotations, light-relative: the world shader uses these to project.
pub fn face_views() -> [Mat4; 6] {
    FACES.map(|(f, u)| oxel_core::glam::camera::rh::view::look_to_mat4(Vec3::ZERO, f, u))
}

// Matches `Face` in shaders/shadow.wgsl, padded to the dynamic offset stride.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct GpuFace {
    clip_from_light: [[f32; 4]; 4],
    /// xyz: the way a directional light travels; w: 1 for a sun cascade, which
    /// stores depth along it instead of distance from a point.
    dir: [f32; 4],
    /// x: encode caster categories in the depth colour.
    categories: [u32; 4],
    pad: [[f32; 4]; 10],
}

// Byte layout of shadow.wgsl Face with the dynamic uniform stride.
const _: () = {
    use std::mem::offset_of;
    assert!(size_of::<GpuFace>() == 256);
    assert!(offset_of!(GpuFace, clip_from_light) == 0);
    assert!(offset_of!(GpuFace, dir) == 64);
    assert!(offset_of!(GpuFace, categories) == 80);
    assert!(offset_of!(GpuFace, pad) == 96);
};

/// The most parts a caster is cut into: body slices or static spatial ranges.
pub const CASTER_PARTS: usize = 32;

/// A part of a caster: a range of its mesh's indices and a sphere bounding
/// its triangles as drawn this frame.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Part {
    /// Bounding sphere relative to the light: xyz centre, w radius.
    pub sphere: Vec4,
    /// Oriented box half axes around the sphere centre for static ranges.
    /// Posed body slices use their sphere instead.
    pub axes: Option<[Vec3; 3]>,
    /// First index of the range.
    pub first_index: u32,
    /// Indices in the range; 0 for an unused part.
    pub index_count: u32,
    /// Whether nothing in the range can be cut out (no cutout or dithered
    /// texels, no instance fade), so it draws with the fragment stage that
    /// never discards and depth is tested before shading. Same result.
    pub solid: bool,
}

/// One shadow caster of a light: its mesh ranges, where they are and what
/// they are.
#[derive(Clone, Copy, Debug)]
pub struct Caster {
    /// Index into the frame's instance buffer.
    pub instance: u32,
    /// Contiguous instances of the same mesh (one for unbatched casters).
    pub instance_count: u32,
    /// Base vertex of its mesh.
    pub base_vertex: i32,
    /// Its mesh in parts: spatial ranges for a model, slices for a body. A face
    /// draws only the parts reaching into it.
    pub parts: [Part; CASTER_PARTS],
    /// Identifies its mesh, placement and pose: a face it reaches into is
    /// redrawn when this changes.
    pub signature: u64,
}

impl Caster {
    /// A caster drawn whole: one part, `count` indices from `first`, bounded
    /// by the sphere at `center` (relative to the light) of `radius`.
    pub fn whole(
        instance: u32,
        (first, count, base_vertex): (u32, u32, i32),
        center: Vec3,
        radius: f32,
        signature: u64,
    ) -> Self {
        let mut parts = [Part::default(); CASTER_PARTS];
        parts[0] = Part {
            sphere: center.extend(radius),
            axes: None,
            first_index: first,
            index_count: count,
            solid: false,
        };
        Self {
            instance,
            instance_count: 1,
            base_vertex,
            parts,
            signature,
        }
    }

    /// Drops the parts lying wholly beyond `reach` of the light. Such a part
    /// can't come between the light and a receiver it lights: those are
    /// within `reach`, and an occluder is nearer the light than its receiver.
    pub fn keep_within(&mut self, reach: f32) {
        for part in &mut self.parts {
            if !part.within(reach) {
                part.index_count = 0;
            }
        }
    }

    /// Whether any part of this caster reaches into face `face`'s frustum.
    pub fn touches(&self, face: usize) -> bool {
        self.parts.iter().any(|p| p.touches(face))
    }

    /// Mesh, pose and retained index ranges drawn into this face.
    fn face_signature(&self, face: usize) -> u64 {
        let mut sig = Signature::default();
        sig.add(self.signature);
        for part in &self.parts {
            if part.index_count > 0 && part.touches(face) {
                sig.add(u64::from(part.first_index));
                sig.add(u64::from(part.index_count));
            }
        }
        sig.value()
    }

    /// The index ranges face `face` draws: the parts reaching into it, with
    /// neighbouring ranges joined.
    pub fn ranges(&self, face: usize) -> Vec<std::ops::Range<u32>> {
        self.ranges_by(|p| p.touches(face))
    }

    /// The index ranges of the parts `keep` accepts, with neighbouring ranges joined.
    pub fn ranges_by(&self, keep: impl Fn(&Part) -> bool) -> Vec<std::ops::Range<u32>> {
        let mut out: Vec<std::ops::Range<u32>> = Vec::new();
        for p in self.parts.iter().filter(|p| p.index_count > 0 && keep(p)) {
            let range = p.first_index..p.first_index + p.index_count;
            match out.last_mut() {
                Some(last) if last.end == range.start => last.end = range.end,
                _ => out.push(range),
            }
        }
        out
    }
}

impl Part {
    /// Whether this part's bounds come within `reach` of the light: the exact
    /// distance to its box (orthogonal half axes) or its sphere, with a
    /// centimetre of slack for rounding.
    pub fn within(&self, reach: f32) -> bool {
        let center = self.sphere.truncate();
        let distance = match self.axes {
            Some(axes) => axes
                .iter()
                .map(|a| {
                    let half = a.length();
                    if half <= 0.0 {
                        return 0.0;
                    }
                    let out = (center.dot(*a) / half).abs() - half;
                    out.max(0.0) * out.max(0.0)
                })
                .sum::<f32>()
                .sqrt(),
            None => center.length() - self.sphere.w,
        };
        distance <= reach + 0.01
    }

    /// Whether this range conservatively reaches a point-light face.
    pub fn touches(&self, face: usize) -> bool {
        if self.index_count == 0 {
            return false;
        }
        let Some(axes) = self.axes else {
            return touches_face(face, self.sphere.truncate(), self.sphere.w);
        };
        let (f, u) = FACES[face];
        let s = f.cross(u);
        [u, -u, s, -s].into_iter().all(|a| {
            let n = (f + a) * std::f32::consts::FRAC_1_SQRT_2;
            let support: f32 = axes.iter().map(|axis| axis.dot(n).abs()).sum();
            n.dot(self.sphere.truncate()) + support >= -0.01
        })
    }

    /// Whether this range conservatively casts into a sun cascade, including
    /// the cascade's off-camera up-light reach.
    pub fn reaches(&self, basis: &crate::sun::Basis, cascade: &crate::sun::Cascade) -> bool {
        if self.index_count == 0 {
            return false;
        }
        let Some(axes) = self.axes else {
            return crate::sun::part_reaches(basis, cascade, self.sphere);
        };
        let q = basis.to_light(self.sphere.truncate().as_dvec3());
        let support = |n: oxel_core::glam::DVec3| {
            axes.iter().map(|a| a.as_dvec3().dot(n).abs()).sum::<f64>() + 0.01
        };
        let z = support(basis.dir);
        q.x.abs() <= cascade.radius + support(basis.right)
            && q.y.abs() <= cascade.radius + support(basis.up)
            && q.z >= -crate::sun::REACH - z
            && q.z <= crate::sun::RECEIVER_REACH + z
    }
}

/// One sun cascade this frame.
pub struct SunCascade {
    /// Projects a position relative to the centre (see [`crate::sun::Cascade::clip_from_light`]).
    pub clip_from_light: Mat4,
    /// The way the light travels.
    pub dir: Vec3,
    /// Its light frame and cascade, to cull caster parts.
    pub basis: crate::sun::Basis,
    /// See `basis`.
    pub cascade: crate::sun::Cascade,
    /// Identifies the light, the cascade and its casters: it is redrawn when this changes.
    pub signature: u64,
    /// Static-mesh casters reaching into it; part spheres relative to the centre.
    pub casters: Vec<Caster>,
    /// Skinned casters reaching into it.
    pub skinned: Vec<Caster>,
}

/// One shadowed light for this frame.
pub struct ShadowLight {
    /// Identifies the light and its position; with the signatures of the
    /// casters a face sees, it decides whether that face is redrawn.
    pub signature: u64,
    /// Static-mesh casters in its reach.
    pub casters: Vec<Caster>,
    /// Skinned casters in its reach, in the skinned mesh buffers.
    pub skinned: Vec<Caster>,
}

/// Whether a sphere at `center` (relative to the light) of `radius` reaches
/// into face `face`'s frustum. Conservative: a sphere near a corner of the
/// frustum may pass without touching it, never the other way.
pub fn touches_face(face: usize, center: Vec3, radius: f32) -> bool {
    let (f, u) = FACES[face];
    let s = f.cross(u);
    // Inside the face: dot(x, f) >= |dot(x, a)| for a = u and s, four planes
    // through the light with normals (f +- a) / sqrt 2. A centimetre of slack
    // covers rounding.
    let slack = radius + 0.01;
    [u, -u, s, -s]
        .iter()
        .all(|&a| (f + a).dot(center) * std::f32::consts::FRAC_1_SQRT_2 >= -slack)
}

/// The detail level a caster is drawn at in the shadow faces: the level its
/// own LOD list picks for its size in shadow-face pixels, seen from the light
/// `dist` metres from its centre, falling back to the next finer level that
/// has a mesh. It depends on nothing but the light and the caster, so cached
/// faces never depend on the camera. `lods` is (below pixels, mesh), full
/// detail first.
pub fn shadow_level<M: Copy>(lods: &[(f32, Option<M>)], radius: f32, dist: f32) -> Option<M> {
    // A face's focal length in pixels: 90 degrees across SHADOW_SIZE.
    let focal = SHADOW_SIZE as f32 / 2.0;
    level_for_size(lods, 2.0 * radius * focal / dist.max(NEAR))
}

/// The detail level a caster `size` texels across is drawn at in a shadow
/// map: the level its LOD list picks, falling back to the next finer level
/// that has a mesh.
pub fn level_for_size<M: Copy>(lods: &[(f32, Option<M>)], size: f32) -> Option<M> {
    level_for_size_ref(lods, size).copied()
}

pub(crate) fn level_for_size_ref<M>(lods: &[(f32, Option<M>)], size: f32) -> Option<&M> {
    let target = lods
        .iter()
        .rposition(|(below, _)| size < *below)
        .unwrap_or(0);
    lods[..=target.min(lods.len().saturating_sub(1))]
        .iter()
        .rev()
        .find_map(|l| l.1.as_ref())
}

/// A vertex buffer's format: its size and the attributes a pass reads.
#[derive(Clone, Copy)]
pub struct MeshFormat<'a> {
    /// Bytes per vertex.
    pub stride: u64,
    /// The attributes.
    pub attributes: &'a [wgpu::VertexAttribute],
}

/// The shadow pass's bind groups: for static meshes and for skinned bodies.
pub struct ShadowGroups {
    /// Static meshes.
    pub plain: wgpu::BindGroup,
    /// Skinned bodies, with the joint palettes.
    pub skinned: wgpu::BindGroup,
}

fn cascade_signatures(cascade: &SunCascade) -> (u64, u64) {
    let mut signature = Signature::default();
    signature.add(cascade.signature);
    for caster in &cascade.casters {
        signature.add(caster.signature);
    }
    let static_signature = signature.value();
    // Preserve the original full-cascade signature protocol.
    signature.add(u64::MAX);
    for caster in &cascade.skinned {
        signature.add(caster.signature);
    }
    (static_signature, signature.value())
}

/// The shadow map textures and the pass that fills them.
pub struct ShadowMaps {
    view: wgpu::TextureView,
    sun_view: wgpu::TextureView,
    sun_layers: Vec<wgpu::TextureView>,
    sun_depth: wgpu::TextureView,
    /// Each cascade's signature when it was last drawn.
    sun_signatures: [Option<u64>; CASCADES],
    /// Static casters and terrain, independent of an animated body's pose.
    static_sun_layers: Vec<wgpu::TextureView>,
    static_sun_depths: Vec<wgpu::TextureView>,
    static_sun_signatures: [Option<u64>; CASCADES],
    face_views: Vec<wgpu::TextureView>,
    depth: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    /// Static casters' solid ranges: the same vertex stage, no discard.
    solid_pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    skin_pipeline: wgpu::RenderPipeline,
    skin_layout: wgpu::BindGroupLayout,
    /// Terrain patches into the cascades.
    terrain_pipeline: wgpu::RenderPipeline,
    faces: wgpu::Buffer,
    /// Each face's signature when it was last drawn, `MAX_SHADOWS * 6` of them.
    signatures: Vec<Option<u64>>,
}

impl ShadowMaps {
    /// Creates the textures and pipelines. `vertex_stride` is the mesh vertex size;
    /// positions are its first attribute. `skin` is the skinned body vertex format.
    pub fn new(device: &wgpu::Device, vertex_stride: u64, skin: MeshFormat<'_>) -> Self {
        let layers = u32::try_from(MAX_SHADOWS * 6).expect("24 layers");
        let texture = device.create_texture(&wgpu::TextureDescriptor {
            label: Some("shadow maps"),
            size: wgpu::Extent3d {
                width: SHADOW_SIZE,
                height: SHADOW_SIZE,
                depth_or_array_layers: layers,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor {
            dimension: Some(wgpu::TextureViewDimension::D2Array),
            ..Default::default()
        });
        let face_views = (0..layers)
            .map(|layer| {
                texture.create_view(&wgpu::TextureViewDescriptor {
                    label: Some("shadow face"),
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let depth = device
            .create_texture(&wgpu::TextureDescriptor {
                label: Some("shadow depth"),
                size: wgpu::Extent3d {
                    width: SHADOW_SIZE,
                    height: SHADOW_SIZE,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: DEPTH,
                usage: wgpu::TextureUsages::RENDER_ATTACHMENT,
                view_formats: &[],
            })
            .create_view(&Default::default());
        let (sun_view, sun_layers, sun_depth_texture) = layers_and_depth(
            device,
            "sun cascades",
            SUN_SIZE,
            u32::try_from(CASCADES).expect("4 cascades"),
            1,
        );
        let sun_depth = sun_depth_texture.create_view(&Default::default());
        let (_, static_sun_layers, static_depth) = layers_and_depth(
            device,
            "static sun cascades",
            SUN_SIZE,
            u32::try_from(CASCADES).expect("4 cascades"),
            u32::try_from(CASCADES).expect("4 cascades"),
        );
        let static_sun_depths = (0..CASCADES)
            .map(|i| {
                static_depth.create_view(&wgpu::TextureViewDescriptor {
                    dimension: Some(wgpu::TextureViewDimension::D2),
                    base_array_layer: u32::try_from(i).expect("4 cascades"),
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
            .collect();
        let entries = [
            wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX_FRAGMENT,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: true,
                    min_binding_size: wgpu::BufferSize::new(size_of::<GpuFace>() as u64),
                },
                count: None,
            },
            wgpu::BindGroupLayoutEntry {
                binding: 1,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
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
            // Material PBR base maps, for alpha-cutout PBR shadows.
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
            // The joint palettes, for the skinned pipeline only.
            wgpu::BindGroupLayoutEntry {
                binding: 5,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Storage { read_only: true },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            },
        ];
        let layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow"),
            entries: &entries[..5],
        });
        let skin_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow skinned"),
            entries: &entries,
        });
        let faces = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow faces"),
            size: FACE_STRIDE * (u64::from(layers) + CASCADES as u64),
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // Position, texture coordinates, layer and surface flags, at their offsets
        // in `GpuVertex` (renderer.rs): 0, 36, 68 and 72 bytes.
        let attr = |format, offset, shader_location| wgpu::VertexAttribute {
            format,
            offset,
            shader_location,
        };
        let attributes = [
            attr(wgpu::VertexFormat::Float32x3, 0, 0),
            attr(wgpu::VertexFormat::Float32x2, 36, 3),
            attr(wgpu::VertexFormat::Uint32, 68, 6),
            attr(wgpu::VertexFormat::Uint32, 72, 7),
        ];
        let shadow_source = concat!(
            include_str!("shaders/sun_debug.wgsl"),
            include_str!("shaders/shadow.wgsl"),
        );
        let static_pipeline = |fragment| {
            pipeline(
                device,
                &layout,
                shadow_source.into(),
                "vs_main",
                fragment,
                MeshFormat {
                    stride: vertex_stride,
                    attributes: &attributes,
                },
            )
        };
        let pipeline = static_pipeline("fs_main");
        let solid_pipeline = static_pipeline("fs_solid");
        let skin_source = [
            shadow_source,
            include_str!("shaders/skin.wgsl"),
            include_str!("shaders/shadow_skin.wgsl"),
        ]
        .concat();
        let skin_pipeline = self::pipeline(
            device,
            &skin_layout,
            skin_source.into(),
            "vs_posed",
            "fs_solid",
            skin,
        );
        let terrain_source = [shadow_source, include_str!("shaders/shadow_terrain.wgsl")].concat();
        let terrain_attributes = [attr(wgpu::VertexFormat::Float32x3, 0, 0)];
        let terrain_pipeline = self::pipeline(
            device,
            &layout,
            terrain_source.into(),
            "vs_terrain",
            "fs_solid",
            MeshFormat {
                stride: size_of::<[f32; 3]>() as u64,
                attributes: &terrain_attributes,
            },
        );
        Self {
            terrain_pipeline,
            view,
            sun_view,
            sun_layers,
            sun_depth,
            sun_signatures: [None; CASCADES],
            static_sun_layers,
            static_sun_depths,
            static_sun_signatures: [None; CASCADES],
            face_views,
            depth,
            pipeline,
            solid_pipeline,
            layout,
            skin_pipeline,
            skin_layout,
            faces,
            signatures: vec![None; MAX_SHADOWS * 6],
        }
    }

    /// The array view the world shader samples.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
    }

    /// The sun cascades' array view the world shader samples.
    pub fn sun_view(&self) -> &wgpu::TextureView {
        &self.sun_view
    }

    /// Can the static layer be reused without uploading its instances?
    pub(crate) fn static_cascade_cached(&self, slot: usize, cascade: &SunCascade) -> bool {
        self.static_sun_signatures[slot] == Some(cascade_signatures(cascade).0)
    }

    /// Redraws every sun cascade whose signature changed: the light's and
    /// cascade's, with those of the casters reaching into it. Returns how
    /// many were redrawn. `terrain` is the shared patch index buffer and
    /// each cascade's terrain patches (vertex buffer, instance); a cascade's
    /// signature must already cover its patches.
    #[expect(
        clippy::too_many_arguments,
        reason = "the frame's buffers, passed as they are"
    )]
    pub fn render_cascades(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        cascades: &[SunCascade],
        groups: &ShadowGroups,
        mesh: MeshBuffers<'_>,
        skin_mesh: MeshBuffers<'_>,
        terrain: Option<TerrainCasts<'_>>,
        categories: bool,
    ) -> (usize, u64) {
        let (mut redrawn, mut triangles) = (0, 0);
        for (i, c) in cascades.iter().enumerate().take(CASCADES) {
            let (static_sig, full_sig) = cascade_signatures(c);
            if self.sun_signatures[i] == Some(full_sig) {
                continue;
            }
            self.sun_signatures[i] = Some(full_sig);
            redrawn += 1;
            let face = GpuFace {
                clip_from_light: c.clip_from_light.to_cols_array_2d(),
                dir: c.dir.extend(1.0).to_array(),
                categories: [u32::from(categories), 0, 0, 0],
                pad: [[0.0; 4]; 10],
            };
            let layer = MAX_SHADOWS * 6 + i;
            let offset = FACE_STRIDE * u64::try_from(layer).expect("small");
            queue.write_buffer(&self.faces, offset, bytemuck::bytes_of(&face));
            let keep = |p: &Part| p.reaches(&c.basis, &c.cascade);
            let draws = |list: &[Caster], solid: Option<bool>| -> Vec<LayerDraw> {
                list.iter()
                    .map(|k| {
                        let ranges = k.ranges_by(|p| keep(p) && solid.is_none_or(|s| p.solid == s));
                        (k.instance, k.instance_count, k.base_vertex, ranges)
                    })
                    .collect()
            };
            let patches = terrain
                .and_then(|(vertices, indices, draws)| Some((vertices, indices, draws.get(i)?)));
            if self.static_sun_signatures[i] != Some(static_sig) {
                triangles += self.draw_layer(
                    encoder,
                    (&self.static_sun_layers[i], &self.static_sun_depths[i]),
                    u32::try_from(offset).expect("offsets are small"),
                    groups,
                    (
                        mesh,
                        &draws(&c.casters, Some(true)),
                        &draws(&c.casters, Some(false)),
                    ),
                    (skin_mesh, &[]),
                    patches,
                    false,
                );
                self.static_sun_signatures[i] = Some(static_sig);
            }
            let layer = u32::try_from(i).expect("4 cascades");
            let copy = |texture, z, aspect| wgpu::TexelCopyTextureInfo {
                texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x: 0, y: 0, z },
                aspect,
            };
            let size = wgpu::Extent3d {
                width: SUN_SIZE,
                height: SUN_SIZE,
                depth_or_array_layers: 1,
            };
            encoder.copy_texture_to_texture(
                copy(
                    self.static_sun_layers[i].texture(),
                    layer,
                    wgpu::TextureAspect::All,
                ),
                copy(
                    self.sun_layers[i].texture(),
                    layer,
                    wgpu::TextureAspect::All,
                ),
                size,
            );
            encoder.copy_texture_to_texture(
                copy(
                    self.static_sun_depths[i].texture(),
                    layer,
                    wgpu::TextureAspect::DepthOnly,
                ),
                copy(self.sun_depth.texture(), 0, wgpu::TextureAspect::DepthOnly),
                size,
            );
            if !c.skinned.is_empty() {
                triangles += self.draw_layer(
                    encoder,
                    (&self.sun_layers[i], &self.sun_depth),
                    u32::try_from(offset).expect("offsets are small"),
                    groups,
                    (mesh, &[], &[]),
                    (skin_mesh, &draws(&c.skinned, None)),
                    None,
                    true,
                );
            }
        }
        (redrawn, triangles)
    }

    /// Clears a layer and draws the given casters' index ranges into it,
    /// returning the triangles drawn.
    #[expect(
        clippy::too_many_arguments,
        reason = "one argument per kind of caster the layer draws"
    )]
    fn draw_layer(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        (color, depth): (&wgpu::TextureView, &wgpu::TextureView),
        dynamic: u32,
        groups: &ShadowGroups,
        plain: (MeshBuffers<'_>, &[LayerDraw], &[LayerDraw]),
        skinned: (MeshBuffers<'_>, &[LayerDraw]),
        terrain: Option<(&wgpu::Buffer, &wgpu::Buffer, &TerrainShadowDraw)>,
        load: bool,
    ) -> u64 {
        let mut triangles = 0;
        let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
            label: Some("shadow layer"),
            color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                view: color,
                depth_slice: None,
                resolve_target: None,
                ops: wgpu::Operations {
                    load: if load {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(wgpu::Color {
                            r: FAR,
                            g: 0.0,
                            b: 0.0,
                            a: 0.0,
                        })
                    },
                    store: wgpu::StoreOp::Store,
                },
            })],
            depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                view: depth,
                depth_ops: Some(wgpu::Operations {
                    load: if load {
                        wgpu::LoadOp::Load
                    } else {
                        wgpu::LoadOp::Clear(0.0)
                    },
                    store: wgpu::StoreOp::Store,
                }),
                stencil_ops: None,
            }),
            timestamp_writes: None,
            occlusion_query_set: None,
            multiview_mask: None,
        });
        // Solid static ranges first, then those that may cut texels out.
        let (mesh, solid, textured) = plain;
        for (pipeline, group, ((vertices, indices), list)) in [
            (&self.solid_pipeline, &groups.plain, (mesh, solid)),
            (&self.pipeline, &groups.plain, (mesh, textured)),
            (&self.skin_pipeline, &groups.skinned, skinned),
        ] {
            if list.is_empty() {
                continue;
            }
            pass.set_pipeline(pipeline);
            pass.set_bind_group(0, group, &[dynamic]);
            pass.set_vertex_buffer(0, vertices.slice(..));
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            for (instance, count, base, ranges) in list {
                for range in ranges {
                    triangles += u64::from(range.end - range.start) / 3 * u64::from(*count);
                    pass.draw_indexed(range.clone(), *base, *instance..*instance + *count);
                }
            }
        }
        if let Some((vertices, indices, draw)) = terrain {
            pass.set_pipeline(&self.terrain_pipeline);
            pass.set_bind_group(0, &groups.plain, &[dynamic]);
            pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
            pass.set_vertex_buffer(0, vertices.slice(..));
            for (range, instance) in [(&draw.surface, 0..1), (&draw.skirts, 1..2)] {
                if !range.is_empty() {
                    triangles += u64::from(range.end - range.start) / 3;
                    pass.draw_indexed(range.clone(), draw.base, instance);
                }
            }
        }
        triangles
    }

    /// The pass's bind groups over the frame's instance buffer, the joint
    /// palettes and the material textures. Build them again whenever the
    /// instance or joint buffer is replaced.
    pub fn bind_groups(
        &self,
        device: &wgpu::Device,
        instances: &wgpu::Buffer,
        joints: &wgpu::Buffer,
        textures: &wgpu::TextureView,
        base_maps: &wgpu::TextureView,
        sampler: &wgpu::Sampler,
    ) -> ShadowGroups {
        let entries = [
            wgpu::BindGroupEntry {
                binding: 0,
                resource: wgpu::BindingResource::Buffer(wgpu::BufferBinding {
                    buffer: &self.faces,
                    offset: 0,
                    size: wgpu::BufferSize::new(size_of::<GpuFace>() as u64),
                }),
            },
            wgpu::BindGroupEntry {
                binding: 1,
                resource: instances.as_entire_binding(),
            },
            wgpu::BindGroupEntry {
                binding: 2,
                resource: wgpu::BindingResource::TextureView(textures),
            },
            wgpu::BindGroupEntry {
                binding: 3,
                resource: wgpu::BindingResource::Sampler(sampler),
            },
            wgpu::BindGroupEntry {
                binding: 4,
                resource: wgpu::BindingResource::TextureView(base_maps),
            },
            wgpu::BindGroupEntry {
                binding: 5,
                resource: joints.as_entire_binding(),
            },
        ];
        ShadowGroups {
            plain: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow"),
                layout: &self.layout,
                entries: &entries[..5],
            }),
            skinned: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow skinned"),
                layout: &self.skin_layout,
                entries: &entries,
            }),
        }
    }

    /// Redraws every face whose signature changed: its light's, with those of
    /// the casters reaching into the face's frustum. So a moving caster
    /// redraws only the faces it touches, and each face draws only the
    /// casters it sees. Slot `i` is `lights[i]`, `None` when no light holds
    /// it. `groups` come from [`ShadowMaps::bind_groups`]; `mesh` and
    /// `skin_mesh` are the (vertex, index) buffers of static meshes and
    /// bodies. Returns the lights with any face redrawn, and the faces.
    pub fn render(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        lights: &[Option<ShadowLight>],
        groups: &ShadowGroups,
        mesh: (&wgpu::Buffer, &wgpu::Buffer),
        skin_mesh: (&wgpu::Buffer, &wgpu::Buffer),
    ) -> (usize, usize, u64) {
        let (vertices, indices) = mesh;
        let mut triangles = 0;
        let proj = oxel_core::glam::camera::rh::proj::directx::perspective_infinite_reverse(
            std::f32::consts::FRAC_PI_2,
            1.0,
            NEAR,
        );
        let views = face_views();
        let (mut lights_redrawn, mut faces_redrawn) = (0, 0);
        for (slot, light) in lights.iter().enumerate().take(MAX_SHADOWS) {
            // An empty slot isn't sampled; its faces wait for the next light.
            let Some(light) = light else { continue };
            let mut any = false;
            for (f, view) in views.iter().enumerate() {
                let layer = slot * 6 + f;
                let seen = |list: &[Caster]| -> Vec<Caster> {
                    list.iter().filter(|c| c.touches(f)).copied().collect()
                };
                let casters = seen(&light.casters);
                let skinned = seen(&light.skinned);
                let mut sig = Signature::default();
                sig.add(light.signature);
                for c in &casters {
                    sig.add(c.face_signature(f));
                }
                // Marks where the skinned casters start.
                sig.add(u64::MAX);
                for c in &skinned {
                    sig.add(c.face_signature(f));
                }
                if self.signatures[layer] == Some(sig.value()) {
                    continue;
                }
                self.signatures[layer] = Some(sig.value());
                any = true;
                faces_redrawn += 1;
                let face = GpuFace {
                    clip_from_light: (proj * *view).to_cols_array_2d(),
                    dir: [0.0; 4],
                    categories: [0; 4],
                    pad: [[0.0; 4]; 10],
                };
                let offset = FACE_STRIDE * u64::try_from(layer).expect("small");
                queue.write_buffer(&self.faces, offset, bytemuck::bytes_of(&face));
                let mut pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                    label: Some("shadow face"),
                    color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                        view: &self.face_views[layer],
                        depth_slice: None,
                        resolve_target: None,
                        ops: wgpu::Operations {
                            load: wgpu::LoadOp::Clear(wgpu::Color {
                                r: FAR,
                                g: 0.0,
                                b: 0.0,
                                a: 0.0,
                            }),
                            store: wgpu::StoreOp::Store,
                        },
                    })],
                    depth_stencil_attachment: Some(wgpu::RenderPassDepthStencilAttachment {
                        view: &self.depth,
                        depth_ops: Some(wgpu::Operations {
                            load: wgpu::LoadOp::Clear(0.0),
                            store: wgpu::StoreOp::Store,
                        }),
                        stencil_ops: None,
                    }),
                    timestamp_writes: None,
                    occlusion_query_set: None,
                    multiview_mask: None,
                });
                let dynamic = u32::try_from(offset).expect("offsets are small");
                pass.set_bind_group(0, &groups.plain, &[dynamic]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                // Solid ranges first, with depth tested before shading; then
                // those that may cut texels out.
                for (pipeline, solid) in [(&self.solid_pipeline, true), (&self.pipeline, false)] {
                    pass.set_pipeline(pipeline);
                    for c in &casters {
                        for range in c.ranges_by(|p| p.touches(f) && p.solid == solid) {
                            triangles += u64::from(range.end - range.start) / 3
                                * u64::from(c.instance_count);
                            pass.draw_indexed(
                                range,
                                c.base_vertex,
                                c.instance..c.instance + c.instance_count,
                            );
                        }
                    }
                }
                if skinned.is_empty() {
                    continue;
                }
                pass.set_pipeline(&self.skin_pipeline);
                pass.set_bind_group(0, &groups.skinned, &[dynamic]);
                pass.set_vertex_buffer(0, skin_mesh.0.slice(..));
                pass.set_index_buffer(skin_mesh.1.slice(..), wgpu::IndexFormat::Uint32);
                for c in &skinned {
                    for range in c.ranges(f) {
                        triangles +=
                            u64::from(range.end - range.start) / 3 * u64::from(c.instance_count);
                        pass.draw_indexed(
                            range,
                            c.base_vertex,
                            c.instance..c.instance + c.instance_count,
                        );
                    }
                }
            }
            lights_redrawn += usize::from(any);
        }
        (lights_redrawn, faces_redrawn, triangles)
    }
}

/// A mesh's (vertex, index) buffers.
pub type MeshBuffers<'a> = (&'a wgpu::Buffer, &'a wgpu::Buffer);

/// Terrain casting into the cascades: packed Float32x3 positions, shared
/// packed indices, and the draw ranges for each cascade.
pub type TerrainCasts<'a> = (&'a wgpu::Buffer, &'a wgpu::Buffer, &'a [TerrainShadowDraw]);

/// Terrain batches within one cascade, with skirts separate in the caster view.
pub struct TerrainShadowDraw {
    /// Surface only in the caster view, combined with skirts otherwise.
    pub surface: std::ops::Range<u32>,
    /// The skirt batch in the caster view.
    pub skirts: std::ops::Range<u32>,
    /// Cascade-relative vertex buffer base.
    pub base: i32,
}

/// One caster's draws: (first instance, instance count, base vertex, ranges).
type LayerDraw = (u32, u32, i32, Vec<std::ops::Range<u32>>);

/// A layered R32Float texture of `size` square with its array view, its
/// layer views and a depth target for drawing one layer.
fn layers_and_depth(
    device: &wgpu::Device,
    label: &str,
    size: u32,
    layers: u32,
    depth_layers: u32,
) -> (wgpu::TextureView, Vec<wgpu::TextureView>, wgpu::Texture) {
    let texture = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::TEXTURE_BINDING
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let view = texture.create_view(&wgpu::TextureViewDescriptor {
        dimension: Some(wgpu::TextureViewDimension::D2Array),
        ..Default::default()
    });
    let layer_views = (0..layers)
        .map(|layer| {
            texture.create_view(&wgpu::TextureViewDescriptor {
                label: Some(label),
                dimension: Some(wgpu::TextureViewDimension::D2),
                base_array_layer: layer,
                array_layer_count: Some(1),
                ..Default::default()
            })
        })
        .collect();
    let depth = device.create_texture(&wgpu::TextureDescriptor {
        label: Some(label),
        size: wgpu::Extent3d {
            width: size,
            height: size,
            depth_or_array_layers: depth_layers,
        },
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: DEPTH,
        usage: wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    (view, layer_views, depth)
}

/// The shadow pipeline over `source`, its vertex stage `entry` reading
/// `format` and its fragment stage `fragment`.
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: std::borrow::Cow<'_, str>,
    entry: &str,
    fragment: &str,
    format: MeshFormat<'_>,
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
        label: Some("shadow"),
        source: wgpu::ShaderSource::Wgsl(source),
    });
    let pipeline_layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
        label: Some("shadow"),
        bind_group_layouts: &[Some(layout)],
        immediate_size: 0,
    });
    device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("shadow"),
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
        // Both sides cast, so thin and single-sided casters don't leak light.
        primitive: wgpu::PrimitiveState {
            topology: wgpu::PrimitiveTopology::TriangleList,
            cull_mode: None,
            ..Default::default()
        },
        depth_stencil: Some(wgpu::DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(true),
            depth_compare: Some(wgpu::CompareFunction::Greater),
            stencil: Default::default(),
            bias: Default::default(),
        }),
        multisample: Default::default(),
        fragment: Some(wgpu::FragmentState {
            module: &shader,
            entry_point: Some(fragment),
            compilation_options: Default::default(),
            targets: &[Some(wgpu::ColorTargetState {
                format: FORMAT,
                blend: None,
                write_mask: wgpu::ColorWrites::ALL,
            })],
        }),
        multiview_mask: None,
        cache: None,
    })
}

/// FNV-1a over a stream of 64-bit words: the shadow cache signature.
#[derive(Clone, Copy)]
pub struct Signature(u64);

impl Default for Signature {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Signature {
    /// Mixes in one word.
    pub fn add(&mut self, word: u64) {
        for b in word.to_le_bytes() {
            self.0 ^= u64::from(b);
            self.0 = self.0.wrapping_mul(0x0000_0100_0000_01b3);
        }
    }

    /// The signature so far.
    pub fn value(self) -> u64 {
        self.0
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn static_cascade_cache_tracks_geometry_and_full_cache_tracks_body_poses() {
        let basis = crate::sun::Basis::toward(oxel_core::glam::DVec3::Y);
        let cascade = crate::sun::cascade(&basis, oxel_core::glam::DVec3::ZERO, 8.0);
        let mut scene = SunCascade {
            clip_from_light: cascade.clip_from_light(&basis),
            dir: basis.dir.as_vec3(),
            basis,
            cascade,
            signature: 7,
            casters: vec![Caster::whole(0, (0, 3, 0), Vec3::ZERO, 1.0, 11)],
            skinned: vec![Caster::whole(1, (3, 3, 0), Vec3::ZERO, 1.0, 17)],
        };
        // Pin the original FNV word stream, including its static/body separator.
        let original = cascade_signatures(&scene);
        assert_eq!(original, (8359049933940793993, 3471284728900005936));
        scene.skinned[0].signature = 18;
        assert_eq!(cascade_signatures(&scene).0, original.0);
        assert_ne!(cascade_signatures(&scene).1, original.1);
        scene.skinned.clear();
        assert_eq!(cascade_signatures(&scene).0, original.0);
        assert_ne!(cascade_signatures(&scene).1, original.1);
        scene.casters[0].signature = 12;
        assert_ne!(cascade_signatures(&scene).0, original.0);
        scene.casters[0].signature = 11;
        scene.signature = 8; // Light direction, snapped cell or terrain generation/keys.
        assert_ne!(cascade_signatures(&scene).0, original.0);
    }

    #[test]
    fn radius_expansion_changes_retained_face_signature() {
        for axes in [None, Some([Vec3::X, Vec3::Y, Vec3::Z])] {
            let mut full = Caster::whole(0, (0, 3, 0), Vec3::X * 3.0, 1.0, 42);
            full.parts[0].axes = axes;
            full.parts[1] = Part {
                sphere: (Vec3::X * 8.0).extend(1.0),
                axes,
                first_index: 3,
                index_count: 3,
                solid: false,
            };
            let mut small = full;
            small.keep_within(5.0);
            let mut large = full;
            large.keep_within(10.0);
            assert!(small.touches(0) && large.touches(0));
            assert_eq!(small.ranges(0), vec![0..3]);
            assert_eq!(large.ranges(0), vec![0..6]);
            assert_ne!(small.face_signature(0), large.face_signature(0));
        }
    }

    fn keys(slots: &[Option<EntityKey>; MAX_SHADOWS]) -> Vec<u64> {
        let mut k: Vec<u64> = slots.iter().flatten().map(|k| k.0).collect();
        k.sort_unstable();
        k
    }

    #[test]
    fn the_nearest_four_win_in_any_order() {
        // Key i at distance (7 - i): keys 3..=6 are nearest.
        let base: Vec<(EntityKey, f64)> = (1..=6u32)
            .map(|i| (EntityKey(u64::from(i)), 7.0 - f64::from(i)))
            .collect();
        let orders: [[usize; 6]; 4] = [
            [0, 1, 2, 3, 4, 5],
            [5, 4, 3, 2, 1, 0],
            [2, 5, 0, 3, 1, 4],
            [1, 3, 5, 0, 2, 4],
        ];
        for order in orders {
            let c: Vec<_> = order.iter().map(|&i| base[i]).collect();
            let slots = assign_shadow_slots(&[None; MAX_SHADOWS], &c);
            assert_eq!(keys(&slots), vec![3, 4, 5, 6], "order {order:?}");
        }
        // Ties go to the lower key.
        let tied: Vec<_> = (1..=6).rev().map(|i| (EntityKey(i), 2.0)).collect();
        assert_eq!(
            keys(&assign_shadow_slots(&[None; MAX_SHADOWS], &tied)),
            vec![1, 2, 3, 4]
        );
    }

    #[test]
    fn the_eight_nearest_reaches_are_lit_with_a_hold() {
        // Key i at reach distance (13 - i): keys 5..=12 are nearest.
        let c: Vec<_> = (1..=12u32)
            .rev()
            .map(|i| (EntityKey(u64::from(i)), 13.0 - f64::from(i)))
            .collect();
        let want: Vec<_> = (5..=12).map(EntityKey).collect();
        assert_eq!(choose_lights(&[], &c), want);
        // A held light 0.5 m too far stays; 1.5 m too far, it's swapped.
        let mut held = want.clone();
        held[0] = EntityKey(4);
        assert!(choose_lights(&held, &c).contains(&EntityKey(4)));
        let mut c2 = c.clone();
        c2[8].1 = 9.5; // key 4
        assert_eq!(choose_lights(&held, &c2), want);
        // Ties go to the lower key.
        let tied: Vec<_> = (1..=12).rev().map(|i| (EntityKey(i), 2.0)).collect();
        assert_eq!(
            choose_lights(&[], &tied),
            (1..=8).map(EntityKey).collect::<Vec<_>>()
        );
    }

    #[test]
    fn spheres_reach_the_faces_they_overlap() {
        // Faces in order +X, -X, +Y, -Y, +Z, -Z.
        let cases: [(Vec3, f32, [bool; 6]); 7] = [
            // A point on each axis is in its own face only.
            (
                Vec3::X * 2.0,
                0.0,
                [true, false, false, false, false, false],
            ),
            (
                Vec3::NEG_Y * 2.0,
                0.0,
                [false, false, false, true, false, false],
            ),
            (
                Vec3::NEG_Z * 2.0,
                0.0,
                [false, false, false, false, false, true],
            ),
            // A small sphere on an axis stays in its face.
            (
                Vec3::Z * 3.0,
                0.5,
                [false, false, false, false, true, false],
            ),
            // On the +X/+Y edge: both faces.
            (
                Vec3::new(1.0, 1.0, 0.0),
                0.0,
                [true, false, true, false, false, false],
            ),
            // A sphere around the light reaches every face.
            (Vec3::ZERO, 0.1, [true; 6]),
            // A sphere near the +X/+Y edge crosses into +Y, nowhere else.
            (
                Vec3::new(2.0, 1.5, 0.0),
                0.5,
                [true, false, true, false, false, false],
            ),
        ];
        for (center, radius, want) in cases {
            let got: Vec<bool> = (0..6).map(|f| touches_face(f, center, radius)).collect();
            assert_eq!(got, want, "{center} r {radius}");
        }
    }

    #[test]
    fn parts_beyond_the_light_reach_are_dropped_and_nearer_ones_kept() {
        let rot = oxel_core::glam::DQuat::from_rotation_y(0.6);
        let axes =
            [Vec3::X * 4.0, Vec3::Y * 1.5, Vec3::Z * 0.2].map(|a| (rot * a.as_dvec3()).as_vec3());
        let reach = 9.0;
        let part = |center: Vec3| Part {
            sphere: center.extend(4.3),
            axes: Some(axes),
            first_index: 0,
            index_count: 3,
            solid: false,
        };
        // Across a grid of placements, a part is kept exactly when one of its
        // box's corners or face points lies within reach (its nearest point
        // to the light is on that box), and every corner of a dropped part is
        // beyond reach.
        let samples = |center: Vec3| {
            let steps = [-1.0, -0.5, 0.0, 0.5, 1.0];
            let mut out = Vec::new();
            for x in steps {
                for y in steps {
                    for z in steps {
                        out.push(center + axes[0] * x + axes[1] * y + axes[2] * z);
                    }
                }
            }
            out
        };
        let mut kept = 0;
        let mut dropped = 0;
        for i in -6..=6 {
            for k in -6..=6 {
                let center = Vec3::new(i as f32 * 2.0, 0.5, k as f32 * 2.0);
                let p = part(center);
                let nearest = samples(center)
                    .iter()
                    .map(|q| q.length())
                    .fold(f32::INFINITY, f32::min);
                if p.within(reach) {
                    kept += 1;
                } else {
                    dropped += 1;
                    assert!(
                        nearest > reach,
                        "{center}: dropped with a point {nearest} m away"
                    );
                }
            }
        }
        assert!(kept > 0 && dropped > 0, "kept {kept}, dropped {dropped}");
        // Exactly at the boundary: the box face 9 m out along its own axis.
        let x = (rot * oxel_core::glam::DVec3::X).as_vec3();
        assert!(part(x * 13.0).within(reach));
        assert!(!part(x * 13.1).within(reach));
        // A caster keeps only its parts within reach; bodies' spheres too.
        let mut caster = Caster::whole(0, (0, 3, 0), Vec3::new(20.0, 0.0, 0.0), 1.0, 0);
        caster.parts[1] = part(Vec3::new(3.0, 0.0, 0.0));
        caster.keep_within(reach);
        assert_eq!(caster.parts[0].index_count, 0);
        assert_eq!(caster.parts[1].index_count, 3);
        let mut near = Caster::whole(0, (0, 3, 0), Vec3::new(9.5, 0.0, 0.0), 1.0, 0);
        near.keep_within(reach);
        assert_eq!(near.parts[0].index_count, 3);
    }

    #[test]
    fn box_ranges_cull_thin_parts_and_keep_off_camera_casters() {
        let basis = crate::sun::Basis::toward(oxel_core::glam::DVec3::Y);
        let cascade = crate::sun::cascade(&basis, oxel_core::glam::DVec3::ZERO, 8.0);
        let mut part = Part {
            sphere: Vec3::new(3.0, 0.0, 0.0).extend(2.51),
            axes: Some([Vec3::X * 0.1, Vec3::Y * 2.5, Vec3::Z * 0.1]),
            first_index: 0,
            index_count: 3,
            solid: false,
        };
        assert!(touches_face(2, part.sphere.truncate(), part.sphere.w));
        assert!(
            !part.touches(2),
            "the box does not reach +Y, though its sphere does"
        );
        part.sphere = Vec3::new(12.0, 0.0, 0.0).extend(8.1);
        part.axes = Some([Vec3::X * 0.1, Vec3::Y * 8.0, Vec3::Z * 0.1]);
        assert!(crate::sun::part_reaches(&basis, &cascade, part.sphere));
        assert!(!part.reaches(&basis, &cascade));
        part.sphere = Vec3::new(0.0, 200.0, 0.0).extend(1.0);
        part.axes = Some([Vec3::X, Vec3::Y, Vec3::Z]);
        assert!(
            part.reaches(&basis, &cascade),
            "up-light off-camera casters remain included"
        );
        for angle in [0.0, 0.7, 1.9] {
            let rot = oxel_core::glam::DQuat::from_rotation_y(angle);
            part.axes = Some(
                [Vec3::X, Vec3::Y * 2.5, Vec3::Z * 0.1].map(|a| (rot * a.as_dvec3()).as_vec3()),
            );
            for center in [
                Vec3::new(3.0, 0.0, 0.0),
                Vec3::new(0.0, 20.0, 0.0),
                Vec3::new(8.0, 0.0, 0.0),
            ] {
                part.sphere = center.extend(3.0);
                for x in [-1.0, 1.0] {
                    for y in [-1.0, 1.0] {
                        for z in [-1.0, 1.0] {
                            let a = part.axes.unwrap();
                            let point = center + a[0] * x + a[1] * y + a[2] * z;
                            for face in 0..6 {
                                if touches_face(face, point, 0.0) {
                                    assert!(part.touches(face));
                                }
                            }
                            if cascade.reaches(&basis, point.as_dvec3(), 0.0) {
                                assert!(part.reaches(&basis, &cascade));
                            }
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn a_face_draws_only_the_parts_reaching_into_it_with_ranges_joined() {
        let mut c = Caster::whole(0, (0, 0, 0), Vec3::ZERO, 0.0, 0);
        // Four parts, each 30 indices: two above the light (+Y), one level
        // with it out along +X, one below (-Y).
        let spheres = [
            Vec3::new(0.0, 2.0, 0.0),
            Vec3::new(0.0, 3.0, 0.0),
            Vec3::new(3.0, 0.0, 0.0),
            Vec3::new(0.0, -2.0, 0.0),
        ];
        for (i, s) in spheres.iter().enumerate() {
            let i = u32::try_from(i).expect("small");
            c.parts[usize::try_from(i).expect("small")] = Part {
                sphere: s.extend(0.2),
                axes: None,
                first_index: 100 + 30 * i,
                index_count: 30,
                solid: false,
            };
        }
        // +Y: the two upper parts, one joined range.
        assert_eq!(c.ranges(2), vec![100..160]);
        // +X: the third only.
        assert_eq!(c.ranges(0), vec![160..190]);
        // -Y: the last.
        assert_eq!(c.ranges(3), vec![190..220]);
        // -X, +Z, -Z: nothing; the caster doesn't touch them.
        for f in [1, 4, 5] {
            assert!(c.ranges(f).is_empty(), "face {f}");
            assert!(!c.touches(f), "face {f}");
        }
        // Non-adjacent parts stay separate ranges.
        c.parts[1].sphere = Vec3::new(0.0, -3.0, 0.0).extend(0.2);
        assert_eq!(c.ranges(2), vec![100..130]);
        assert_eq!(c.ranges(3), vec![130..160, 190..220]);
        // An empty part never touches.
        c.parts[2].index_count = 0;
        assert!(c.ranges(0).is_empty());
    }

    #[test]
    fn shadow_level_follows_the_caster_size_in_face_pixels() {
        // Full detail down to 90 px, then level 1 to 30 px, then level 2.
        let lods = [(f32::INFINITY, Some(0)), (90.0, Some(1)), (30.0, Some(2))];
        // Size is 2 r focal / dist with focal = 128 px.
        let cases = [
            (1.0, 1.0, Some(0)), // 256 px
            (1.0, 2.8, Some(0)), // 91.4 px
            (1.0, 2.9, Some(1)), // 88.3 px
            (1.0, 8.5, Some(1)), // 30.1 px
            (1.0, 8.6, Some(2)), // 29.8 px
            (1.0, 0.0, Some(0)), // clamped to the near plane
        ];
        for (radius, dist, want) in cases {
            assert_eq!(shadow_level(&lods, radius, dist), want, "dist {dist}");
        }
        // A culled level falls back to the next finer one with a mesh.
        let culled = [(f32::INFINITY, Some(0)), (90.0, Some(1)), (30.0, None)];
        assert_eq!(shadow_level(&culled, 1.0, 50.0), Some(1));
        let only_full = [(f32::INFINITY, Some(7)), (90.0, None)];
        assert_eq!(shadow_level(&only_full, 1.0, 50.0), Some(7));
    }

    #[test]
    fn holders_keep_their_index_until_beaten_by_the_margin() {
        let held = [
            Some(EntityKey(1)),
            Some(EntityKey(2)),
            Some(EntityKey(3)),
            Some(EntityKey(4)),
        ];
        let mut c = vec![
            (EntityKey(1), 1.0),
            (EntityKey(2), 2.0),
            (EntityKey(3), 3.0),
            (EntityKey(4), 5.0),
            (EntityKey(5), 4.5),
        ];
        // Half a metre nearer isn't enough.
        assert_eq!(assign_shadow_slots(&held, &c), held);
        // Past the margin, key 5 takes key 4's slot index; the rest stay put.
        c[4].1 = 3.9;
        let next = assign_shadow_slots(&held, &c);
        assert_eq!(next, [held[0], held[1], held[2], Some(EntityKey(5))]);
        // A holder that's gone frees its slot for the next nearest.
        c.remove(1);
        let after = assign_shadow_slots(&next, &c);
        assert_eq!(
            after,
            [held[0], Some(EntityKey(4)), held[2], Some(EntityKey(5))]
        );
    }
}
