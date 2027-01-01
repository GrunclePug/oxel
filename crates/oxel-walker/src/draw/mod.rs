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

use crate::skeleton::{JOINTS, Joint, PERSON, Placed, Pose};
use anyhow::Result;
use asset::{Asset, Kind, Mesh, Point};
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, DVec3, Mat4, Vec3};
use oxel_ground::Location;
use oxel_ground_render::skin::{Anchor, Screw};
use oxel_ground_render::{
    Actors, Ball, Caster, Casters, Corners, DEPTH, GBUFFER_TARGETS, Gpu, HDR, Kit, SAMPLES, Scene,
    View, Visibility, camera::FAR, checked,
};
pub use skin::bent as coat_point;
use skin::{HELD, PALETTE};
use std::collections::HashMap;
use wgpu::{util::DeviceExt, *};

/// Who made the parts of the models, and under which licences. A game that
/// shows a person has to say so.
pub const CREDIT: &str = include_str!("../../assets/ATTRIBUTION.md");

/// Hairs of the beard are drawn until a pixel is wider than this at the person, metres.
const HAIRS_M: f32 = 0.0028;

/// Rigid anatomical segments of the person mesh, in the order used by [`segments`].
pub const SEGMENTS: [Joint; 15] = [
    Joint::FootL,
    Joint::FootR,
    Joint::ShinL,
    Joint::ShinR,
    Joint::ThighL,
    Joint::ThighR,
    Joint::Pelvis,
    Joint::Chest,
    Joint::UpperArmL,
    Joint::UpperArmR,
    Joint::ForearmL,
    Joint::ForearmR,
    Joint::HandL,
    Joint::HandR,
    Joint::Head,
];

/// One bone-local piece of the person's outer surface, for surface coats.
#[derive(Clone, Debug)]
pub struct Segment {
    pub joint: Joint,
    pub boot: bool,
    pub head: bool,
    pub corners: Vec<[f32; 3]>,
    pub normals: Vec<[f32; 3]>,
    pub triangles: Vec<[u32; 3]>,
    /// For drawing on the moving surface, one per corner.
    pub anchors: Vec<Anchor>,
}

fn bucket(joint: usize) -> usize {
    use Joint::*;
    match joint {
        j if j == FootL as usize || j == ToesL as usize => 0,
        j if j == FootR as usize || j == ToesR as usize => 1,
        j if j == ShinL as usize => 2,
        j if j == ShinR as usize => 3,
        j if j == ThighL as usize => 4,
        j if j == ThighR as usize => 5,
        j if j == Pelvis as usize || j == Spine as usize => 6,
        j if j == Chest as usize
            || j == ClavicleL as usize
            || j == ClavicleR as usize
            || j == Neck as usize =>
        {
            7
        }
        j if j == UpperArmL as usize => 8,
        j if j == UpperArmR as usize => 9,
        j if j == ForearmL as usize => 10,
        j if j == ForearmR as usize => 11,
        j if j == HandL as usize => 12,
        j if j == HandR as usize => 13,
        j if j == Head as usize => 14,
        // Finger joints alternate L (odd index >= 21) and R (even index >= 22).
        j if j >= Thumb1L as usize && j % 2 == 1 => 12,
        j if j >= Thumb1L as usize => 13,
        _ => 7,
    }
}

/// Extract the 15 bone-local anatomical segments of the default person mesh for surface coats.
pub fn segments() -> Result<Vec<Segment>> {
    split_segments(false)
}

/// The coat has its own texture coordinates. Use the same surface and weights
/// as the close picture, including the helpers that twist a sleeve.
pub fn coat_segments() -> Result<Vec<Segment>> {
    split_segments(true)
}

/// The palette of the displayed pose, in coordinates relative to its place.
pub fn coat_joints(pose: &Pose) -> [Screw; PALETTE] {
    skin::palette(pose, None, &PERSON.heads.map(|p| p.map(|v| v as f32)))
}

fn split_segments(fine: bool) -> Result<Vec<Segment>> {
    let asset = Asset::geometry(asset::PERSON)?;
    let mut out: Vec<Segment> = SEGMENTS
        .iter()
        .enumerate()
        .map(|(i, &joint)| Segment {
            joint,
            boot: i < 2,
            head: i == 14,
            corners: vec![],
            normals: vec![],
            triangles: vec![],
            anchors: vec![],
        })
        .collect();
    let mut maps: Vec<HashMap<u32, u32>> = (0..SEGMENTS.len()).map(|_| HashMap::new()).collect();
    let scale = 1. / f32::from(i16::MAX);
    let mesh = if fine { &asset.near } else { &asset.middle };
    for part in &mesh.parts {
        if !matches!(part.kind, Kind::Body | Kind::Head) {
            continue;
        }
        let range = part.indices.start as usize..part.indices.end as usize;
        for tri in asset.indices[range].as_chunks::<3>().0 {
            let group = if part.kind == Kind::Head {
                14
            } else {
                let mut sums = [0u32; 15];
                for &vi in tri {
                    let pt = &asset.points[vi as usize];
                    for set in 0..2 {
                        for k in 0..4 {
                            let w = u32::from(pt.weights[set][k]);
                            if w > 0 {
                                sums[bucket(usize::from(pt.joints[set][k]))] += w;
                            }
                        }
                    }
                }
                sums.iter()
                    .enumerate()
                    .max_by_key(|&(_, &w)| w)
                    .map_or(7, |(i, _)| i)
            };
            let head = asset.heads[SEGMENTS[group] as usize];
            let seg = &mut out[group];
            let map = &mut maps[group];
            let local_tri = tri.map(|vi| {
                *map.entry(vi).or_insert_with(|| {
                    let pt = &asset.points[vi as usize];
                    let pos = [
                        pt.position[0] - head[0],
                        pt.position[1] - head[1],
                        pt.position[2] - head[2],
                    ];
                    let n = Vec3::new(
                        f32::from(pt.normal[0]) * scale,
                        f32::from(pt.normal[1]) * scale,
                        f32::from(pt.normal[2]) * scale,
                    )
                    .normalize_or(Vec3::Y);
                    let idx = seg.corners.len() as u32;
                    if fine {
                        seg.anchors.push(skin::anchor(*pt, &asset.heads));
                    }
                    seg.corners.push(pos);
                    seg.normals.push(n.to_array());
                    idx
                })
            });
            seg.triangles.push(local_tri);
        }
    }
    Ok(out)
}
/// The same for the fine mesh and for the middle one.
const LEVELS_M: [f32; 2] = [0.0065, 0.022];
/// They come back once a pixel is narrower than this part of that, or whoever stands right
/// at the limit would flicker.
const BACK: f32 = 0.9;
/// Nobody sees a person or a shadow that is smaller than this many pixels.
const LEAST_PIXELS: f32 = 0.7;

/// What somebody wears: an index into the meshes of a [`Figure`].
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Outfit(pub usize);

impl Outfit {
    /// Canvas jacket, jersey, trousers, boots, gloves, a knitted hat and a rucksack.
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

/// Somebody in the frame before.
struct Before {
    place: Location,
    outfit: usize,
    level: usize,
    hairs: bool,
    shovel: bool,
    first_person: bool,
    joints: [Screw; PALETTE],
}

/// How to draw one person of this frame.
struct Shown {
    outfit: usize,
    /// 0 is the finest mesh.
    level: usize,
    hairs: bool,
    seen: bool,
    bounds: Ball,
    shadow: [bool; 4],
    first_person: bool,
    shovel: bool,
    shade: Option<bool>,
    place: Vec3,
}

impl Shown {
    fn parts<'a>(&self, wear: &'a Wardrobe, shadow: bool) -> impl Iterator<Item = &'a asset::Part> {
        let own_eyes = self.first_person && !shadow;
        std::iter::once(&wear.levels[self.level])
            .chain(self.shovel.then_some(&wear.shovel))
            .flat_map(|m| &m.parts)
            .filter(move |part| match part.kind {
                Kind::Body => true,
                Kind::Head | Kind::Hair => !own_eyes,
                Kind::Strand => !own_eyes && !shadow && self.hairs,
                Kind::Lid => own_eyes,
            })
    }
}

#[derive(Clone)]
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
    /// For each person of the frame, the level and with a shovel or not.
    casters: Vec<Option<((usize, bool), Caster)>>,
}

/// One outfit on the graphics card.
struct Wardrobe {
    reach: [skin::Reach; PALETTE],
    heads: [[f32; 3]; JOINTS],
    levels: [Mesh; 3],
    shovel: Mesh,
    points: Buffer,
    indices: Buffer,
    count: u32,
    skin: Option<Skin>,
    coats: [TextureView; 2],
    bound: BindGroup,
}

/// What all outfits share: the weaves, and how they and the coats are read.
#[derive(Clone)]
struct Cloth {
    weaves: TextureView,
    sampler: Sampler,
    tiled: Sampler,
}

/// Draws any number of people. Hand it what to show before every frame.
pub struct Figure {
    outfits: Vec<Wardrobe>,
    layout: BindGroupLayout,
    cloth: Cloth,
    people: Buffer,
    prev_people: Buffer,
    /// By their keys, and room for those of the next frame.
    before: [HashMap<u64, Before>; 2],
    room: usize,
    look: Option<Pipelines>,
    looks: Vec<Look>,
    shown: Vec<Shown>,
    /// What goes to the card, now and in the frame before.
    sent: [Vec<Person>; 2],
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
    cloth: &Cloth,
) -> BindGroup {
    let resources = [
        people.as_entire_binding(),
        BindingResource::TextureView(&coats[0]),
        BindingResource::TextureView(&coats[1]),
        BindingResource::Sampler(&cloth.sampler),
        prev_people.as_entire_binding(),
        BindingResource::TextureView(&cloth.weaves),
        BindingResource::Sampler(&cloth.tiled),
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
        cloth: &Cloth,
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
            reach: skin::Reach::of(&asset.points, &asset.heads),
            points: d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Points of a person"),
                usage: BufferUsages::VERTEX | gpu.traced(),
                contents: bytemuck::cast_slice(&asset.points),
            }),
            count: asset.points.len() as u32,
            skin: None,
            indices: d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Triangles of a person"),
                usage: BufferUsages::INDEX | BufferUsages::COPY_SRC,
                contents: bytemuck::cast_slice(&asset.indices),
            }),
            bound: bind(d, layout, people, prev_people, &coats, cloth),
            heads: asset.heads,
            levels: [asset.near, asset.middle, asset.far],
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

    /// The reference body in fitted shorts, for validation pictures only.
    /// Loading it separately keeps it out of the regular wardrobe on the GPU.
    pub fn base_body(gpu: &Gpu) -> Result<Self> {
        Self::from_glb(gpu, &[asset::BODY])
    }

    /// Empty copy sharing this figure's bind-group layout so a background thread
    /// can compile pipelines that [`Self::follow_style`] can adopt directly.
    pub fn bare_like(&self, gpu: &Gpu) -> Self {
        let d = &gpu.device;
        Self {
            outfits: Vec::new(),
            layout: self.layout.clone(),
            cloth: self.cloth.clone(),
            people: buffer(d, 1),
            prev_people: buffer(d, 1),
            before: [HashMap::new(), HashMap::new()],
            room: 1,
            look: None,
            looks: Vec::new(),
            shown: Vec::new(),
            sent: [Vec::new(), Vec::new()],
        }
    }

    /// Adopt pipelines compiled on [`Self::bare_like`] without recompiling.
    pub fn follow_style(&mut self, model: &Self) {
        self.look = model.look.clone();
        for wear in &mut self.outfits {
            wear.skin = None;
        }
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
                picture(5),
                BindGroupLayoutEntry {
                    binding: 6,
                    visibility: ShaderStages::FRAGMENT,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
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
        let tiled = d.create_sampler(&SamplerDescriptor {
            label: Some("Weaves"),
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        });
        let cloth = Cloth {
            weaves: coat::weaves(gpu, &asset::WEAVES)?,
            sampler,
            tiled,
        };
        let people = buffer(d, 1);
        let prev_people = buffer(d, 1);
        let load = |file| Wardrobe::new(gpu, file, &layout, &people, &prev_people, &cloth);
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
            cloth,
            people,
            prev_people,
            before: Default::default(),
            room: 1,
            look: None,
            looks: vec![],
            shown: vec![],
            sent: Default::default(),
        })
    }

    /// Forget previous-frame poses after a world reset.
    pub fn reset(&mut self) {
        self.before[0].clear();
    }

    /// Everybody in the next frame. An empty list costs nothing.
    pub fn show(&mut self, looks: &[Look]) {
        self.looks.clear();
        self.looks.extend_from_slice(looks);
    }

    /// Everybody, outfit by outfit, first what is solid and then hair.
    fn parts(
        &self,
        pass: &mut RenderPass<'_>,
        shadow: bool,
        pipelines: [&RenderPipeline; 2],
        visible: impl Fn(&Shown) -> bool,
    ) {
        for (outfit, wear) in self.outfits.iter().enumerate() {
            let mine = |s: &Shown| s.outfit == outfit && visible(s);
            if !self.shown.iter().any(mine) {
                continue;
            }
            pass.set_bind_group(1, &wear.bound, &[]);
            pass.set_vertex_buffer(0, wear.points.slice(..));
            pass.set_index_buffer(wear.indices.slice(..), IndexFormat::Uint32);
            for (hair, pipeline) in [false, true].into_iter().zip(pipelines) {
                pass.set_pipeline(pipeline);
                for (who, s) in (0..).zip(&self.shown).filter(|(_, s)| mine(s)) {
                    for part in s.parts(wear, shadow) {
                        if (part.kind == Kind::Hair) == hair {
                            pass.draw_indexed(part.indices.clone(), 0, who..who + 1);
                        }
                    }
                }
            }
        }
    }
}

/// How many of `limits` a pixel is wider than, for somebody who was past `was` of them.
fn past(pixel: f32, limits: &[f32], was: usize) -> usize {
    (0..)
        .zip(limits)
        .filter(|&(i, limit)| pixel > limit * if i < was { BACK } else { 1. })
        .count()
}

impl Actors for Figure {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        if !kit.rays {
            for wear in &mut self.outfits {
                wear.skin = None;
            }
        }
        let d = &kit.gpu.device;
        let code = [
            kit.prelude,
            oxel_ground_render::skin::WGSL,
            include_str!("figure.wgsl"),
            &skin::shape(),
        ]
        .join("\n");
        let module = checked(kit.gpu, "People", || Gpu::shader(d, "People", &[&code]))?;
        let points = [Some(VertexBufferLayout {
            array_stride: size_of::<Point>() as u64,
            step_mode: VertexStepMode::Vertex,
            attributes: &vertex_attr_array![
                0 => Float32x3, 1 => Snorm16x4, 2 => Snorm16x4, 3 => Unorm16x2,
                4 => Uint8x4, 5 => Uint8x4, 6 => Unorm8x4, 7 => Unorm8x4,
                8 => Unorm16x2, 9 => Uint8x4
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
            Gpu::render_pipeline(
                d,
                &RenderPipelineDescriptor {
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
                },
            )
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
            skin: kit.rays.then(|| {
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
                let pipeline = Gpu::compute_pipeline(
                    d,
                    &ComputePipelineDescriptor {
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
                    },
                );
                (pipeline, layout)
            }),
        })?);
        Ok(())
    }

    fn finish_picture(&mut self, _: &mut CommandEncoder) {
        self.before.swap(0, 1);
    }
    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        self.shown.clear();
        if self.looks.is_empty() {
            self.before[1].clear();
            return;
        }
        let wants_targets = scene.settings.wants_targets();
        let eye = View::new(&scene.lens.view_proj);
        let cull = scene.settings.culling.view;
        let near = |p: Location| {
            let at = p.relative_to(scene.mesh.anchor);
            at.into_iter()
                .all(|v| v.abs() < FAR + 5.)
                .then(|| DVec3::from(at))
        };
        let [people, prev_out] = &mut self.sent;
        people.clear();
        prev_out.clear();
        let [before, next] = &mut self.before;
        next.clear();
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
            let was = (look.key != 0)
                .then(|| before.get(&look.key))
                .flatten()
                .filter(|was| was.outfit == look.outfit.0);
            let level = past(pixel, &LEVELS_M, was.map_or(0, |was| was.level));
            let bald = was.is_some_and(|was| !was.hairs);
            let hairs = past(pixel, &[HAIRS_M], usize::from(bald)) == 0;
            let mut bounds = Ball::default();
            if cull {
                bounds.centre = DVec3::from(pose.joints[0].at).as_vec3();
                bounds.radius =
                    skin::Reach::radius(&wear.reach, pose, look.shovel, &joints) + 0.001;
                bounds = bounds.placed(glam::Quat::IDENTITY, place.as_vec3());
            }
            // figure_shade_vs draws a separate 2.2 m square raised by up to 2 cm.
            let shade = Ball {
                centre: Vec3::new(gx as f32, gy as f32, gz as f32),
                radius: 2.,
            }
            .placed(glam::Quat::IDENTITY, place.as_vec3());
            let seen = !cull || eye.sees(bounds);
            let was = was.filter(|w| {
                w.level == level
                    && w.hairs == hairs
                    && w.shovel == look.shovel.is_some()
                    && w.first_person == look.first_person
            });
            if wants_targets {
                prev_out.push(was.map_or_else(Person::zeroed, |was| {
                    let [x, y, z] = was.place.relative_to(scene.mesh.anchor).map(|v| v as f32);
                    Person {
                        place: [x, y, z, 1.],
                        ground: [0.; 4],
                        slope: [0.; 4],
                        joints: was.joints,
                    }
                }));
            }
            if seen && look.key != 0 {
                next.insert(
                    look.key,
                    Before {
                        place: pose.place,
                        outfit: look.outfit.0,
                        level,
                        hairs,
                        shovel: look.shovel.is_some(),
                        first_person: look.first_person,
                        joints,
                    },
                );
            }
            self.shown.push(Shown {
                outfit: look.outfit.0,
                level,
                hairs,
                seen,
                bounds,
                shadow: [true; 4],
                first_person: look.first_person,
                shovel: look.shovel.is_some(),
                shade: (slope.y > 0.2).then(|| !cull || eye.sees(shade)),
                place: place.as_vec3(),
            });
        }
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
                    &self.cloth,
                );
            }
        }
        gpu.queue
            .write_buffer(&self.people, 0, bytemuck::cast_slice(people));
        if wants_targets {
            gpu.queue
                .write_buffer(&self.prev_people, 0, bytemuck::cast_slice(prev_out));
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
                let kind = (s.level, s.shovel);
                if skin.casters[who].as_ref().is_none_or(|c| c.0 != kind) {
                    let held = s.shovel.then_some(&wear.shovel);
                    let parts = std::iter::once(&wear.levels[s.level])
                        .chain(held)
                        .flat_map(|m| &m.parts)
                        .filter(|p| matches!(p.kind, Kind::Body | Kind::Head));
                    let corners = Corners {
                        buffer: &skin.places,
                        stride: 16,
                        first: who as u32 * wear.count,
                        count: wear.count,
                    };
                    skin.casters[who] = Some((
                        kind,
                        casters.parts(
                            gpu,
                            cmd,
                            corners,
                            &wear.indices,
                            parts.map(|p| p.indices.clone()),
                            true,
                        ),
                    ));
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

    fn light(&mut self, _: &Gpu, scene: &Scene<'_>, maps: &[Mat4; 4]) {
        if scene.settings.culling.view && !self.shown.is_empty() {
            let views = maps.each_ref().map(View::new);
            let water = scene.mesh.pieces.iter().any(|p| p.wet != 0);
            for s in &mut self.shown {
                s.shadow = std::array::from_fn(|k| views[k].lit(s.bounds, water));
            }
        }
    }

    fn counts(&self) -> Visibility {
        let mut counts = Visibility::default();
        for s in &self.shown {
            let wear = &self.outfits[s.outfit];
            if let Some(seen) = s.shade {
                counts.eye.record(seen, 1, 2);
            }
            for part in s.parts(wear, false) {
                counts
                    .eye
                    .record(s.seen, 1, (part.indices.len() / 3) as u64);
            }
            for part in s.parts(wear, true) {
                for visible in s.shadow {
                    counts
                        .shadow
                        .record(visible, 1, (part.indices.len() / 3) as u64);
                }
            }
        }
        counts
    }

    fn touch(&self, pass: &mut RenderPass<'_>, _: bool) {
        if let Some(look) = &self.look {
            self.parts(pass, true, [&look.solid_shadow, &look.hair_shadow], |_| {
                true
            });
        }
    }

    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        if let Some(look) = &self.look {
            self.parts(pass, true, [&look.solid_shadow, &look.hair_shadow], |s| {
                s.shadow[cascade]
            });
        }
    }

    fn opaque(&self, pass: &mut RenderPass<'_>) {
        if let Some(look) = &self.look {
            self.parts(pass, false, [&look.solid, &look.hair], |s| s.seen);
        }
    }

    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        if let Some(look) = &self.look {
            self.parts(pass, false, [&look.solid_gbuf, &look.hair_gbuf], |s| s.seen);
        }
    }

    fn transparent(&self, pass: &mut RenderPass<'_>) {
        let Some(look) = &self.look else { return };
        for (who, s) in (0..)
            .zip(&self.shown)
            .filter(|(_, s)| s.shade == Some(true))
        {
            pass.set_pipeline(&look.shade);
            pass.set_bind_group(1, &self.outfits[s.outfit].bound, &[]);
            pass.draw(0..6, who..who + 1);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_stands_at_a_limit_keeps_their_mesh() {
        let mut level = 0;
        let mut changes = 0;
        for i in 0..100 {
            let pixel = LEVELS_M[0] * if i % 2 == 0 { 1.02 } else { 0.98 };
            let next = past(pixel, &LEVELS_M, level);
            changes += usize::from(next != level);
            level = next;
        }
        assert_eq!((level, changes), (1, 1));
        assert_eq!(past(0.8 * LEVELS_M[0], &LEVELS_M, 1), 0);
        assert_eq!(past(1.1 * LEVELS_M[1], &LEVELS_M, 0), 2);
    }
}
