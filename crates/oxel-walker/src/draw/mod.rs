//! People in the picture of `oxel-ground-render`.
//!
//! ```no_run
//! # fn main() -> anyhow::Result<()> {
//! # use oxel_walker::{draw::{Figure, Look}, skeleton::Pose};
//! # let (gpu, pose): (oxel_ground_render::Gpu, Pose) = unimplemented!();
//! let mut figure = Figure::new(&gpu)?;
//! figure.show(&[Look::new(pose)]);
//! // renderer.draw(&gpu, commands, view, scene, &mut figure);
//! # Ok(()) }
//! ```
mod asset;
mod coat;
mod skin;

use crate::skeleton::{JOINTS, PERSON, Placed, Pose};
use anyhow::Result;
use asset::{Asset, Kind, Mesh, Point};
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, DVec3, Vec3, Vec4, Vec4Swizzles};
use oxel_ground::Location;
use oxel_ground_render::{
    Actors, Caster, Casters, Corners, DEPTH, GBUFFER_TARGETS, Gpu, HDR, Kit, SAMPLES, Scene,
    camera::FAR, checked,
};
use skin::{HELD, PALETTE, Screw};
use std::collections::HashMap;
use wgpu::{util::DeviceExt, *};

/// Who made the parts of the two models, and under which licences. A game that
/// shows a person has to say so.
pub const CREDIT: &str = include_str!("../../assets/ATTRIBUTION.md");

/// Leave the fine mesh when a pixel is wider than this at the person, metres.
const COARSE_M: f32 = 0.0075;
/// Nobody sees a person or a shadow that is smaller than this many pixels.
const LEAST_PIXELS: f32 = 0.7;
/// Radius of a ball around anybody, about the pelvis, with a shovel.
const REACH_M: f32 = 2.2;

/// What somebody wears: an index into the meshes of a [`Figure`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outfit(pub usize);

impl Outfit {
    /// Shell jacket, trousers, boots, gloves, beanie and a small pack.
    pub const OUTDOORS: Self = Self(0);
    /// A white pressure suit with a helmet, for where there is no air.
    pub const SUIT: Self = Self(1);
}

/// One person for one frame.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Look {
    /// Stable identity across frames for motion vectors, or 0 for unknown.
    pub key: u64,
    pub pose: Pose,
    pub outfit: Outfit,
    /// The shovel in the hands, from [`Pose::place`]. Its origin is the middle
    /// of the cutting edge, +Y runs up the shaft and soil lies on the +Z side.
    pub shovel: Option<Placed>,
    /// Leave out what is around the eyes of this person. The shadow stays whole.
    pub first_person: bool,
    /// The ground under the feet, as a point and its normal from
    /// [`Pose::place`]. The person keeps some of the sky from it. Leave it out
    /// in the air and in water.
    pub ground: Option<([f64; 3], [f64; 3])>,
}

impl Look {
    pub fn new(pose: Pose) -> Self {
        Self {
            key: 0,
            pose,
            outfit: Outfit::OUTDOORS,
            shovel: None,
            first_person: false,
            ground: None,
        }
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Person {
    place: [f32; 4],
    ground: [f32; 4],
    slope: [f32; 4],
    joints: [Screw; PALETTE],
}

/// How to draw one person of this frame.
struct Shown {
    outfit: usize,
    far: bool,
    seen: bool,
    first_person: bool,
    shovel: bool,
    grounded: bool,
    place: Vec3,
}

struct Pipelines {
    solid: RenderPipeline,
    solid_gbuf: RenderPipeline,
    hair: RenderPipeline,
    hair_gbuf: RenderPipeline,
    shade: RenderPipeline,
    solid_shadow: RenderPipeline,
    hair_shadow: RenderPipeline,
    skin: Option<(ComputePipeline, BindGroupLayout)>,
}

/// What rays find of the people in one outfit.
struct Skin {
    group: BindGroup,
    places: Buffer,
    /// For each person of the frame, far or near and with a shovel or not.
    casters: Vec<Option<([bool; 2], Caster)>>,
}

/// One outfit on the graphics card.
struct Wardrobe {
    heads: [[f32; 3]; JOINTS],
    near: Mesh,
    far: Mesh,
    shovel: Mesh,
    points: Buffer,
    indices: Buffer,
    /// Its triangles again if the card follows rays, and how many points they have.
    faces: Vec<u32>,
    count: u32,
    skin: Option<Skin>,
    coats: [TextureView; 2],
    bound: BindGroup,
}

/// Draws any number of people. Hand it what to show before every frame.
pub struct Figure {
    outfits: Vec<Wardrobe>,
    layout: BindGroupLayout,
    sampler: Sampler,
    people: Buffer,
    prev_people: Buffer,
    prev_poses: HashMap<u64, (Location, usize, [Screw; PALETTE])>,
    room: usize,
    look: Option<Pipelines>,
    looks: Vec<Look>,
    shown: Vec<Shown>,
}

fn buffer(device: &Device, people: usize) -> Buffer {
    device.create_buffer(&BufferDescriptor {
        label: Some("People"),
        size: (people * size_of::<Person>()) as u64,
        usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
        mapped_at_creation: false,
    })
}

fn bind(
    device: &Device,
    layout: &BindGroupLayout,
    people: &Buffer,
    prev_people: &Buffer,
    coats: &[TextureView; 2],
    sampler: &Sampler,
) -> BindGroup {
    let resources = [
        people.as_entire_binding(),
        BindingResource::TextureView(&coats[0]),
        BindingResource::TextureView(&coats[1]),
        BindingResource::Sampler(sampler),
        prev_people.as_entire_binding(),
    ];
    let entries: Vec<_> = resources
        .into_iter()
        .zip(0..)
        .map(|(resource, binding)| BindGroupEntry { binding, resource })
        .collect();
    device.create_bind_group(&BindGroupDescriptor {
        label: Some("People"),
        layout,
        entries: &entries,
    })
}

impl Wardrobe {
    fn new(
        gpu: &Gpu,
        file: &[u8],
        layout: &BindGroupLayout,
        people: &Buffer,
        prev_people: &Buffer,
        sampler: &Sampler,
    ) -> Result<Self> {
        let d = &gpu.device;
        let mut asset = Asset::read(file)?;
        let held = asset.used(&asset.shovel);
        for (i, point) in asset.points.iter_mut().enumerate() {
            if held.binary_search(&i).is_ok() {
                point.joints[0][0] = HELD as u8;
                point.tangent[3] /= 2;
            } else {
                skin::share(point, &asset.heads);
            }
        }
        let coats = coat::upload(gpu, &asset.coats)?;
        Ok(Self {
            points: d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Points of a person"),
                usage: BufferUsages::VERTEX | gpu.traced(),
                contents: bytemuck::cast_slice(&asset.points),
            }),
            count: asset.points.len() as u32,
            skin: None,
            indices: d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Triangles of a person"),
                usage: BufferUsages::INDEX,
                contents: bytemuck::cast_slice(&asset.indices),
            }),
            faces: if gpu.rays { asset.indices } else { vec![] },
            bound: bind(d, layout, people, prev_people, &coats, sampler),
            heads: asset.heads,
            near: asset.near,
            far: asset.far,
            shovel: asset.shovel,
            coats,
        })
    }
}

impl Figure {
    /// The bundled outfits.
    pub fn new(gpu: &Gpu) -> Result<Self> {
        // The soles of the boots take 50 ms to work out. The first step must not wait for them.
        std::thread::spawn(|| {
            crate::footing::sole(true, true);
        });
        Self::from_glb(gpu, &[asset::PERSON, asset::SUIT])
    }

    /// Other people on the same bones, in the layout that
    /// `assets/build/glb.py` writes. [`Outfit`] counts through the files.
    pub fn from_glb(gpu: &Gpu, files: &[&[u8]]) -> Result<Self> {
        let d = &gpu.device;
        let picture = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable: true },
                view_dimension: TextureViewDimension::D2Array,
                multisampled: false,
            },
            count: None,
        };
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("People"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                picture(1),
                picture(2),
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 4,
                    visibility: ShaderStages::VERTEX | ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only: true },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let sampler = d.create_sampler(&SamplerDescriptor {
            label: Some("People"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let people = buffer(d, 1);
        let prev_people = buffer(d, 1);
        let load = |file| Wardrobe::new(gpu, file, &layout, &people, &prev_people, &sampler);
        let outfits = std::thread::scope(|s| {
            let load = &load;
            let jobs: Vec<_> = files
                .iter()
                .map(|&file| s.spawn(move || load(file)))
                .collect();
            jobs.into_iter()
                .map(|job| job.join().expect("a person could not be loaded"))
                .collect::<Result<_>>()
        })?;
        Ok(Self {
            outfits,
            layout,
            sampler,
            people,
            prev_people,
            prev_poses: HashMap::new(),
            room: 1,
            look: None,
            looks: vec![],
            shown: vec![],
        })
    }

    /// Forget previous-frame poses after a world reset.
    pub fn reset(&mut self) {
        self.prev_poses.clear();
    }

    /// Everybody in the next frame. An empty list costs nothing.
    pub fn show(&mut self, looks: &[Look]) {
        self.looks.clear();
        self.looks.extend_from_slice(looks);
    }

    /// Everybody, outfit by outfit, first what is solid and then hair.
    fn parts(&self, pass: &mut RenderPass<'_>, shadow: bool, pipelines: [&RenderPipeline; 2]) {
        for (outfit, wear) in self.outfits.iter().enumerate() {
            let mine = |s: &Shown| s.outfit == outfit && (shadow || s.seen);
            let people: Vec<(u32, &Shown)> =
                (0..).zip(&self.shown).filter(|(_, s)| mine(s)).collect();
            if people.is_empty() {
                continue;
            }
            pass.set_bind_group(1, &wear.bound, &[]);
            pass.set_vertex_buffer(0, wear.points.slice(..));
            pass.set_index_buffer(wear.indices.slice(..), IndexFormat::Uint32);
            for (hair, pipeline) in [false, true].into_iter().zip(pipelines) {
                pass.set_pipeline(pipeline);
                for &(who, s) in &people {
                    let body = if s.far { &wear.far } else { &wear.near };
                    let held = s.shovel.then_some(&wear.shovel);
                    for part in std::iter::once(body).chain(held).flat_map(|m| &m.parts) {
                        let hidden = s.first_person && !shadow && part.kind != Kind::Body;
                        if !hidden && (part.kind == Kind::Hair) == hair {
                            pass.draw_indexed(part.indices.clone(), 0, who..who + 1);
                        }
                    }
                }
            }
        }
    }
}

/// Whether a ball reaches into the image.
fn in_view(view_proj: &glam::Mat4, centre: Vec3, radius: f32) -> bool {
    let row = |i| view_proj.row(i);
    [
        row(3) + row(0),
        row(3) - row(0),
        row(3) + row(1),
        row(3) - row(1),
        row(3),
    ]
    .into_iter()
    .all(|plane: Vec4| plane.dot(centre.extend(1.)) > -radius * plane.xyz().length())
}

impl Actors for Figure {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        let d = &kit.gpu.device;
        let code = [kit.prelude, include_str!("figure.wgsl"), &skin::shape()].join("\n");
        let module = checked(kit.gpu, "People", || {
            d.create_shader_module(ShaderModuleDescriptor {
                label: Some("People"),
                source: ShaderSource::Wgsl(code.into()),
            })
        })?;
        let points = [Some(VertexBufferLayout {
            array_stride: size_of::<Point>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![
                0 => Float32x3, 1 => Snorm16x4, 2 => Snorm16x4, 3 => Unorm16x2,
                4 => Uint8x4, 5 => Uint8x4, 6 => Unorm8x4, 7 => Unorm8x4
            ],
        })];
        let make = |label,
                    scene: &BindGroupLayout,
                    vertex,
                    fragment: Option<&str>,
                    colour: Option<Option<BlendState>>,
                    gbuf: bool| {
            let shadow = colour.is_none();
            let flat = colour == Some(None);
            let targets = colour.map(|blend| {
                Some(ColorTargetState {
                    format: HDR,
                    blend,
                    write_mask: ColorWrites::ALL,
                })
            });
            d.create_render_pipeline(&RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&d.create_pipeline_layout(&PipelineLayoutDescriptor {
                    label: Some(label),
                    bind_group_layouts: &[Some(scene), Some(&self.layout)],
                    immediate_size: 0,
                })),
                vertex: VertexState {
                    module: &module,
                    entry_point: Some(vertex),
                    buffers: if shadow || flat { &points } else { &[] },
                    compilation_options: Default::default(),
                },
                primitive: PrimitiveState::default(),
                depth_stencil: Some(DepthStencilState {
                    format: DEPTH,
                    depth_write_enabled: Some(shadow || flat),
                    depth_compare: Some(if shadow {
                        CompareFunction::LessEqual
                    } else {
                        CompareFunction::GreaterEqual
                    }),
                    stencil: Default::default(),
                    bias: if shadow {
                        DepthBiasState {
                            constant: 2,
                            slope_scale: 1.6,
                            clamp: 0.,
                        }
                    } else {
                        DepthBiasState::default()
                    },
                }),
                multisample: MultisampleState {
                    count: if flat && !gbuf { SAMPLES } else { 1 },
                    ..Default::default()
                },
                fragment: fragment.map(|entry| FragmentState {
                    module: &module,
                    entry_point: Some(entry),
                    targets: if gbuf {
                        &GBUFFER_TARGETS
                    } else {
                        targets.as_slice()
                    },
                    compilation_options: Default::default(),
                }),
                multiview_mask: None,
                cache: None,
            })
        };
        let darken = BlendState {
            color: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::Src,
                operation: BlendOperation::Add,
            },
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        self.look = Some(checked(kit.gpu, "People", || Pipelines {
            solid: make(
                "People",
                kit.scene,
                "figure_vs",
                Some("figure_fs"),
                Some(None),
                false,
            ),
            solid_gbuf: make(
                "People (G-buffer)",
                kit.scene,
                "figure_gbuf_vs",
                Some("figure_gbuf_fs"),
                Some(None),
                true,
            ),
            hair: make(
                "Hair",
                kit.scene,
                "figure_vs",
                Some("figure_hair_fs"),
                Some(None),
                false,
            ),
            hair_gbuf: make(
                "Hair (G-buffer)",
                kit.scene,
                "figure_gbuf_vs",
                Some("figure_hair_gbuf_fs"),
                Some(None),
                true,
            ),
            shade: make(
                "Sky kept from the ground",
                kit.scene,
                "figure_shade_vs",
                Some("figure_shade_fs"),
                Some(Some(darken)),
                false,
            ),
            solid_shadow: make(
                "Shadows of people",
                kit.cascade,
                "figure_shadow",
                None,
                None,
                false,
            ),
            hair_shadow: make(
                "Shadows of hair",
                kit.cascade,
                "figure_hair_shadow",
                Some("figure_hair_hole"),
                None,
                false,
            ),
            skin: kit.gpu.rays.then(|| {
                let buffer = |binding, read_only| BindGroupLayoutEntry {
                    binding,
                    visibility: ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Storage { read_only },
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                };
                let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
                    label: Some("Skin"),
                    entries: &[buffer(0, true), buffer(1, false)],
                });
                let pipeline = d.create_compute_pipeline(&ComputePipelineDescriptor {
                    label: Some("Skin for rays"),
                    layout: Some(&d.create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some("Skin for rays"),
                        bind_group_layouts: &[None, Some(&self.layout), Some(&layout)],
                        immediate_size: 0,
                    })),
                    module: &module,
                    entry_point: Some("figure_skin_cs"),
                    compilation_options: Default::default(),
                    cache: None,
                });
                (pipeline, layout)
            }),
        })?);
        Ok(())
    }

    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        self.shown.clear();
        if self.looks.is_empty() {
            self.prev_poses.clear();
            return;
        }
        let wants_targets = scene.settings.wants_targets();
        let near = |p: Location| {
            let at = p.relative_to(scene.mesh.anchor);
            at.into_iter()
                .all(|v| v.abs() < FAR + 5.)
                .then(|| DVec3::from(at))
        };
        let mut people = vec![];
        let mut prev_out = if wants_targets {
            Vec::with_capacity(self.looks.len())
        } else {
            vec![]
        };
        let mut next_prev = HashMap::with_capacity(self.looks.len());
        for look in &self.looks {
            let pose = &look.pose;
            let Some(place) = near(pose.place) else {
                continue;
            };
            let Some(wear) = self.outfits.get(look.outfit.0) else {
                continue;
            };
            let sound = pose
                .joints
                .iter()
                .all(|j| j.at.iter().chain(&j.turn).all(|v| v.is_finite()));
            let centre = (place + DVec3::from(pose.joints[0].at)).as_vec3();
            let pixel = scene
                .lens
                .pixel_at((centre.distance(scene.lens.eye) - 0.3).max(0.05));
            if !sound || PERSON.heads[4][1] as f32 / pixel < LEAST_PIXELS {
                continue;
            }
            let ([gx, gy, gz], slope) = look.ground.unwrap_or_default();
            let slope = DVec3::from(slope).normalize_or_zero().as_vec3();
            let joints = skin::palette(pose, look.shovel, &wear.heads);
            people.push(Person {
                place: place.as_vec3().extend(0.).to_array(),
                ground: [gx as f32, gy as f32, gz as f32, 0.],
                slope: slope.extend(0.).to_array(),
                joints,
            });
            if wants_targets {
                let prev = if look.key != 0
                    && let Some(&(prev_loc, prev_outfit, prev_joints)) =
                        self.prev_poses.get(&look.key)
                    && prev_outfit == look.outfit.0
                {
                    let p = prev_loc.relative_to(scene.mesh.anchor);
                    Person {
                        place: [p[0] as f32, p[1] as f32, p[2] as f32, 1.],
                        ground: [0.; 4],
                        slope: [0.; 4],
                        joints: prev_joints,
                    }
                } else {
                    Person::zeroed()
                };
                prev_out.push(prev);
            }
            if look.key != 0 {
                next_prev.insert(look.key, (pose.place, look.outfit.0, joints));
            }
            self.shown.push(Shown {
                outfit: look.outfit.0,
                far: pixel > COARSE_M,
                seen: in_view(&scene.lens.view_proj, centre, REACH_M),
                first_person: look.first_person,
                shovel: look.shovel.is_some(),
                grounded: slope.y > 0.2,
                place: place.as_vec3(),
            });
        }
        self.prev_poses = next_prev;
        if people.len() > self.room {
            self.room = people.len().next_power_of_two();
            self.people = buffer(&gpu.device, self.room);
            self.prev_people = buffer(&gpu.device, self.room);
            for wear in &mut self.outfits {
                wear.skin = None;
                wear.bound = bind(
                    &gpu.device,
                    &self.layout,
                    &self.people,
                    &self.prev_people,
                    &wear.coats,
                    &self.sampler,
                );
            }
        }
        gpu.queue
            .write_buffer(&self.people, 0, bytemuck::cast_slice(&people));
        if wants_targets {
            gpu.queue
                .write_buffer(&self.prev_people, 0, bytemuck::cast_slice(&prev_out));
        }
    }

    fn cast(&mut self, gpu: &Gpu, cmd: &mut CommandEncoder, _: &Scene<'_>, casters: &mut Casters) {
        let Some((pipeline, layout)) = self.look.as_ref().and_then(|look| look.skin.as_ref())
        else {
            return;
        };
        for (outfit, wear) in self.outfits.iter_mut().enumerate() {
            if self.shown.iter().all(|s| s.outfit != outfit) {
                continue;
            }
            let skin = wear.skin.get_or_insert_with(|| {
                let places = gpu.device.create_buffer(&BufferDescriptor {
                    label: Some("Skin for rays"),
                    size: 16 * u64::from(wear.count) * self.room as u64,
                    usage: gpu.traced(),
                    mapped_at_creation: false,
                });
                let entries = [&wear.points, &places].map(|b| b.as_entire_binding());
                let entries: Vec<_> = (0..)
                    .zip(entries)
                    .map(|(binding, resource)| BindGroupEntry { binding, resource })
                    .collect();
                let group = gpu.device.create_bind_group(&BindGroupDescriptor {
                    label: Some("Skin"),
                    layout,
                    entries: &entries,
                });
                Skin {
                    group,
                    places,
                    casters: (0..self.room).map(|_| None).collect(),
                }
            });
            let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
                label: Some("Skin for rays"),
                timestamp_writes: None,
            });
            pass.set_pipeline(pipeline);
            pass.set_bind_group(1, &wear.bound, &[]);
            pass.set_bind_group(2, &skin.group, &[]);
            pass.dispatch_workgroups(wear.count.div_ceil(64), self.shown.len() as u32, 1);
            drop(pass);
            for (who, s) in self
                .shown
                .iter()
                .enumerate()
                .filter(|(_, s)| s.outfit == outfit)
            {
                let kind = [s.far, s.shovel];
                if skin.casters[who].as_ref().is_none_or(|c| c.0 != kind) {
                    let held = s.shovel.then_some(&wear.shovel);
                    let parts = std::iter::once(if s.far { &wear.far } else { &wear.near })
                        .chain(held)
                        .flat_map(|m| &m.parts);
                    let faces: Vec<u32> = parts
                        .flat_map(|p| &wear.faces[p.indices.start as usize..p.indices.end as usize])
                        .copied()
                        .collect();
                    let corners = Corners {
                        buffer: &skin.places,
                        stride: 16,
                        first: who as u32 * wear.count,
                        count: wear.count,
                    };
                    skin.casters[who] =
                        Some((kind, Casters::moving(gpu, "Person", corners, &faces)));
                }
                if let Some((_, caster)) = &skin.casters[who] {
                    casters.again(caster);
                    casters.carry(
                        caster,
                        &Affine3A::IDENTITY,
                        &Affine3A::from_translation(s.place),
                    );
                }
            }
        }
    }

    fn shadow(&self, pass: &mut RenderPass<'_>, _: usize) {
        if let Some(look) = &self.look {
            self.parts(pass, true, [&look.solid_shadow, &look.hair_shadow]);
        }
    }

    fn opaque(&self, pass: &mut RenderPass<'_>) {
        if let Some(look) = &self.look {
            self.parts(pass, false, [&look.solid, &look.hair]);
        }
    }

    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        if let Some(look) = &self.look {
            self.parts(pass, false, [&look.solid_gbuf, &look.hair_gbuf]);
        }
    }

    fn transparent(&self, pass: &mut RenderPass<'_>) {
        let Some(look) = &self.look else { return };
        for (who, s) in (0..).zip(&self.shown).filter(|(_, s)| s.seen && s.grounded) {
            pass.set_pipeline(&look.shade);
            pass.set_bind_group(1, &self.outfits[s.outfit].bound, &[]);
            pass.draw(0..6, who..who + 1);
        }
    }
}
