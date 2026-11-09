//! Stage 4: point light shadow maps (SPEC 7.5).
//!
//! Each shadowed light gets six 256x256 faces of an R32Float array texture,
//! holding the distance from the light to the nearest caster. The faces are
//! layers of a plain 2D array, not a cube texture: the world shader picks
//! the face and projects with the same view matrices the faces were rendered
//! with ([`face_views`]), so no cube-map conventions are involved. A light's
//! faces are redrawn only when the light or a caster in its reach changes.

use bytemuck::{Pod, Zeroable};
use oxel_core::EntityKey;
use oxel_core::glam::{Mat4, Vec3};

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

/// Chooses the [`MAX_LIGHTS`] lights that matter most to the view (SPEC 7.5).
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

/// Gives the shadow slots to the [`MAX_SHADOWS`] lights nearest the camera
/// (SPEC 7.5). `held` is last frame's assignment, `candidates` this frame's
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
    light_rel: [f32; 4],
    pad: [[f32; 4]; 11],
}

/// One shadowed light for this frame.
pub struct ShadowLight {
    /// Position relative to the camera.
    pub light_rel: Vec3,
    /// Identifies the light, its position and every caster in its reach;
    /// the faces are redrawn only when this changes.
    pub signature: u64,
    /// Casters in its reach: (instance index, first index, index count, base vertex).
    pub casters: Vec<(u32, u32, u32, i32)>,
    /// Skinned casters in its reach, likewise, in the skinned mesh buffers.
    pub skinned: Vec<(u32, u32, u32, i32)>,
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

/// The shadow map textures and the pass that fills them.
pub struct ShadowMaps {
    view: wgpu::TextureView,
    face_views: Vec<wgpu::TextureView>,
    depth: wgpu::TextureView,
    pipeline: wgpu::RenderPipeline,
    layout: wgpu::BindGroupLayout,
    skin_pipeline: wgpu::RenderPipeline,
    skin_layout: wgpu::BindGroupLayout,
    faces: wgpu::Buffer,
    signatures: [Option<u64>; MAX_SHADOWS],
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
            entries: &entries[..4],
        });
        let skin_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("shadow skinned"),
            entries: &entries,
        });
        let faces = device.create_buffer(&wgpu::BufferDescriptor {
            label: Some("shadow faces"),
            size: FACE_STRIDE * u64::from(layers),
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
        let pipeline = pipeline(
            device,
            &layout,
            include_str!("shaders/shadow.wgsl").into(),
            "vs_main",
            MeshFormat {
                stride: vertex_stride,
                attributes: &attributes,
            },
        );
        let skin_source = [
            include_str!("shaders/shadow.wgsl"),
            include_str!("shaders/skin.wgsl"),
            include_str!("shaders/shadow_skin.wgsl"),
        ]
        .concat();
        let skin_pipeline =
            self::pipeline(device, &skin_layout, skin_source.into(), "vs_skinned", skin);
        Self {
            view,
            face_views,
            depth,
            pipeline,
            layout,
            skin_pipeline,
            skin_layout,
            faces,
            signatures: [None; MAX_SHADOWS],
        }
    }

    /// The array view the world shader samples.
    pub fn view(&self) -> &wgpu::TextureView {
        &self.view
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
                binding: 5,
                resource: joints.as_entire_binding(),
            },
        ];
        ShadowGroups {
            plain: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow"),
                layout: &self.layout,
                entries: &entries[..4],
            }),
            skinned: device.create_bind_group(&wgpu::BindGroupDescriptor {
                label: Some("shadow skinned"),
                layout: &self.skin_layout,
                entries: &entries,
            }),
        }
    }

    /// Redraws the faces of every light whose signature changed. Slot `i` is
    /// `lights[i]`, `None` when no light holds it. `groups` come from [`ShadowMaps::bind_groups`]; `mesh` and
    /// `skin_mesh` are the (vertex, index) buffers of static meshes and bodies.
    pub fn render(
        &mut self,
        queue: &wgpu::Queue,
        encoder: &mut wgpu::CommandEncoder,
        lights: &[Option<ShadowLight>],
        groups: &ShadowGroups,
        mesh: (&wgpu::Buffer, &wgpu::Buffer),
        skin_mesh: (&wgpu::Buffer, &wgpu::Buffer),
    ) -> usize {
        let (vertices, indices) = mesh;
        let proj = oxel_core::glam::camera::rh::proj::directx::perspective_infinite_reverse(
            std::f32::consts::FRAC_PI_2,
            1.0,
            NEAR,
        );
        let views = face_views();
        let mut redrawn = 0;
        for (slot, light) in lights.iter().enumerate().take(MAX_SHADOWS) {
            // An empty slot isn't sampled; its faces wait for the next light.
            let Some(light) = light else { continue };
            if self.signatures[slot] == Some(light.signature) {
                continue;
            }
            self.signatures[slot] = Some(light.signature);
            redrawn += 1;
            for (f, view) in views.iter().enumerate() {
                let layer = slot * 6 + f;
                let face = GpuFace {
                    clip_from_light: (proj * *view).to_cols_array_2d(),
                    light_rel: light.light_rel.extend(0.0).to_array(),
                    pad: [[0.0; 4]; 11],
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
                pass.set_pipeline(&self.pipeline);
                let dynamic = u32::try_from(offset).expect("offsets are small");
                pass.set_bind_group(0, &groups.plain, &[dynamic]);
                pass.set_vertex_buffer(0, vertices.slice(..));
                pass.set_index_buffer(indices.slice(..), wgpu::IndexFormat::Uint32);
                for &(n, first, count, base) in &light.casters {
                    pass.draw_indexed(first..first + count, base, n..n + 1);
                }
                if light.skinned.is_empty() {
                    continue;
                }
                pass.set_pipeline(&self.skin_pipeline);
                pass.set_bind_group(0, &groups.skinned, &[dynamic]);
                pass.set_vertex_buffer(0, skin_mesh.0.slice(..));
                pass.set_index_buffer(skin_mesh.1.slice(..), wgpu::IndexFormat::Uint32);
                for &(n, first, count, base) in &light.skinned {
                    pass.draw_indexed(first..first + count, base, n..n + 1);
                }
            }
        }
        redrawn
    }
}

/// The shadow pipeline over `source`, its vertex stage `entry` reading `format`.
fn pipeline(
    device: &wgpu::Device,
    layout: &wgpu::BindGroupLayout,
    source: std::borrow::Cow<'_, str>,
    entry: &str,
    format: MeshFormat<'_>,
) -> wgpu::RenderPipeline {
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
            entry_point: Some("fs_main"),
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
