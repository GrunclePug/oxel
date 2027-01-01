//! The reference pickup, drawn as an actor inside the terrain image.
pub mod pickup;
mod tyre;

use crate::vehicle::{
    Shape,
    seat::{Seat, sit},
};
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, DQuat, DVec3, Mat4, Quat, Vec3};
use crate::coat::Bend;
use oxel_ground::{Location, TruckPose};
use oxel_ground_render::{
    Actors, Ball, Caster, Casters, Corners, DEPTH, GBUFFER_TARGETS, Gpu, HDR, Kit, OCCLUDERS,
    Occluder, SAMPLES, Scene, SolidVertex, View, Visibility, camera::FAR, checked,
};
use pickup::{Pickup, Point};
use std::sync::Arc;
use wgpu::{util::DeviceExt, *};

/// Its driver, in the axes of its drawn body. The steering wheel is part of that and does
/// not turn yet, so they hold it still and look where they steer.
pub const SEAT: Seat = Seat {
    hips: DVec3::new(0.435, 0.33, -0.04),
    leans: [-0.2, 0.],
    // At ten to two on the rim.
    hands: [DVec3::new(0.62, 0.603, 0.4), DVec3::new(0.262, 0.603, 0.4)],
    palms: [
        DVec3::new(-0.87, -0.46, -0.18),
        DVec3::new(0.87, -0.46, -0.18),
    ],
    feet: [DVec3::new(0.54, 0.06, 0.62), DVec3::new(0.35, 0.1, 0.66)],
    toes: [-0.6, -0.7],
    gaze: DVec3::Z,
};

/// The driver turns their head with the steering input.
pub fn driver(pose: &TruckPose, steer: f64) -> oxel_walker::skeleton::Pose {
    let seat = Seat {
        gaze: DQuat::from_rotation_y(0.5 * steer) * DVec3::Z,
        ..SEAT
    };
    sit(pose.position, DQuat::from_array(pose.orientation), &seat)
}

/// The body in the axes of its physics, without what moves with a wheel, for what sticks
/// to it. Its triangles from that number on are windows.
pub fn body() -> Result<(Shape, usize)> {
    Ok(body_shape(&Pickup::load()?))
}

fn body_shape(model: &Pickup) -> (Shape, usize) {
    let corners = model.points.iter().map(|p| SolidVertex {
        position: p.position,
        normal: p.normal,
        ..Default::default()
    });
    let still = |t: &&[u32; 3]| t.iter().all(|i| model.points[*i as usize].rides == [0.; 2]);
    let mut indices = vec![];
    let mut windows = 0;
    for clear in [false, true] {
        windows = indices.len() / 3;
        for p in model.pieces.iter().filter(|p| !p.wheel && p.clear == clear) {
            let own = &model.indices[p.original.start as usize..p.original.end as usize];
            indices.extend(own.as_chunks::<3>().0.iter().filter(still).flatten());
        }
    }
    let shape = Shape {
        corners: corners.collect(),
        indices,
        ..Shape::default()
    };
    (shape, windows)
}

/// One wheel in the axes in which it is drawn, see [`wheel_turn`].
pub fn wheel() -> Result<Shape> {
    Ok(wheel_shape(&Pickup::load()?))
}

fn wheel_shape(model: &Pickup) -> Shape {
    let corners = model.points.iter().map(|p| SolidVertex {
        position: p.position,
        normal: p.normal,
        ..Default::default()
    });
    let own = model.pieces.iter().filter(|p| p.wheel && !p.clear);
    let own = own.flat_map(|p| &model.indices[p.original.start as usize..p.original.end as usize]);
    Shape {
        corners: corners.collect(),
        indices: own.copied().collect(),
        rubber: true,
        ..Shape::default()
    }
}

/// Triangle order matches each piece of the embedded model, including
/// the split between glazing and opaque bodywork.
pub(super) struct Skin {
    pub shape: Shape,
    pub glass: usize,
    pub finishes: Vec<oxel_coat::Finish>,
}

pub(super) fn skins() -> Result<[Skin; 2]> {
    use oxel_coat::Finish;
    let model = Pickup::load()?;
    let (body, glass) = body_shape(&model);
    let wheel = wheel_shape(&model);
    let wheel_faces = wheel.indices.len() / 3;
    Ok([(body, glass), (wheel, wheel_faces)].map(|(shape, glass)| {
        let finishes = shape
            .indices
            .as_chunks::<3>()
            .0
            .iter()
            .map(|t| {
                let part = model.points[t[0] as usize].finish[3] as usize;
                match part {
                    pickup::SHELL | 30 | 46 => Finish::Paint,
                    7 | 8 | 28 => Finish::Glass,
                    2 | 4 | 5 => Finish::Rubber,
                    pickup::TYRE | 20 | 48 | 49 => Finish::Tyre,
                    1 | 9..=18 | 39..=45 | 47 | 54 => Finish::Steel,
                    _ => Finish::Plastic,
                }
            })
            .collect();
        Skin {
            shape,
            glass,
            finishes,
        }
    }))
}

/// How that is turned on the wheel of this number.
pub fn wheel_turn(wheel: usize, turn: [f64; 4]) -> [f64; 4] {
    wheel_rotation(wheel, turn).to_array().map(f64::from)
}

/// Apply each coat in its wheel's physics axes. The body is part zero,
/// then one part per hub in the order of the pickup build.
pub fn wears(
    world: &mut oxel_ground::Domain,
    coat: impl Fn(usize) -> Option<(oxel_coat::Load, f64)>,
) {
    let body = coat(0)
        .map(|(load, _)| oxel_vehicle::CoatLoad {
            kg: load.kg,
            first: load.first,
            second: load.second,
        })
        .unwrap_or_default();
    world.body_wears(body);
    for wheel in 0..4 {
        let (coat, depth) = match coat(wheel + 1) {
            Some((load, depth)) => {
                // Even wheels flip around Y in `wheel_turn` (x -> -x, z -> -z).
                let [x, y, z] = load.first;
                let [xx, yy, zz, xy, yz, zx] = load.second;
                let (first, second) = if wheel % 2 == 0 {
                    ([-x, y, -z], [xx, yy, zz, -xy, -yz, zx])
                } else {
                    (load.first, load.second)
                };
                (
                    oxel_vehicle::CoatLoad {
                        kg: load.kg,
                        first,
                        second,
                    },
                    depth,
                )
            }
            None => (oxel_vehicle::CoatLoad::default(), 0.),
        };
        let full = world
            .pickup()
            .map_or(0., |v| crate::vehicle::coats::filled(v, wheel, depth));
        world.wheel_wears(wheel, coat, full);
    }
}

/// Ambient light blocked by the body and by one wheel, baked from the model.
pub const ACCESS: &[u8] = include_bytes!("../../../assets/vehicle/pickup-access.png");

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct InstanceData {
    q: [f32; 4],
    offset: [f32; 4],
    contact: [f32; 4],
    /// Tread film layer of a wheel or kg/m2 of snow on the body, mirror sign, body 0
    /// or wheel 1, and brake lamps.
    transfer: [f32; 4],
    suspension: [f32; 4],
    secondary: [f32; 4],
}
fn rotation(raw: [f64; 4]) -> Quat {
    let q = Quat::from_array(raw.map(|x| x as f32));
    if q.length_squared() > 1e-10 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}
fn wheel_rotation(i: usize, raw: [f64; 4]) -> Quat {
    let q = rotation(raw);
    if i.is_multiple_of(2) {
        q * Quat::from_rotation_y(std::f32::consts::PI)
    } else {
        q
    }
}
fn offset(point: Location, origin: Location, scale: f32) -> [f32; 4] {
    let [x, y, z] = point.relative_to(origin).map(|a| a as f32);
    [x, y, z, scale]
}

#[derive(Clone)]
struct Part {
    arcs: Option<Box<tyre::Arcs>>,
    coating: [Option<usize>; 2],
    finish: usize,
    tint: [f32; 3],
    material: Option<BindGroup>,
    indices: std::ops::Range<u32>,
    original: std::ops::Range<u32>,
    wheel: bool,
    clear: bool,
    holes: bool,
}

impl Part {
    /// The spare stays with the body but has a closed casing too.
    fn single_sided(&self) -> bool {
        self.wheel || self.finish == pickup::TYRE
    }
}

/// Reach from the body origin and from a hub, before travel and wheel scaling.
fn reach(model: &Pickup) -> [f32; 2] {
    use oxel_vehicle::rigid::{HALF_TRACK, HALF_WHEELBASE};
    let hub = Vec3::new(HALF_TRACK as f32, 0., HALF_WHEELBASE as f32);
    let mut reach = [0_f32; 2];
    for part in &model.pieces {
        let radius = &mut reach[usize::from(part.wheel)];
        for i in part.original.clone() {
            let point = model.points[model.indices[i as usize] as usize];
            let p = Vec3::from(point.position);
            let r = if part.arcs.is_some() {
                // rubber_point caps bulge at a quarter stroke and shift at one.
                // Refined vertices are midpoints, so neither maximum grows.
                // The measured rim radius exceeds a quarter metre.
                let stroke = (p.y.hypot(p.z) - 0.25).max(0.);
                p.length() + stroke + 0.25 * stroke
            } else if point.rides[1] > 0. {
                // Any steering angle about the upright through the hub.
                hub.length() + (p.abs() - hub).length()
            } else {
                p.length()
            };
            *radius = radius.max(r);
        }
    }
    reach
}

#[derive(Clone)]
struct Pipelines {
    opaque: RenderPipeline,
    opaque_gbuf: RenderPipeline,
    wheel: RenderPipeline,
    wheel_gbuf: RenderPipeline,
    holes: RenderPipeline,
    holes_gbuf: RenderPipeline,
    glass: RenderPipeline,
    glass_motion: RenderPipeline,
    shadow: RenderPipeline,
}

/// What the game tells the pickup before each frame.
pub struct State {
    pub pose: TruckPose,
    pub brake: bool,
    pub paint: [f32; 3],
    /// Snow on its level tops, kg/m2.
    pub laden: f32,
    /// Whether the body is present. A free wheel can appear on its own.
    pub whole: bool,
}

pub struct Truck {
    pose: TruckPose,
    prev_pose: Option<(TruckPose, bool)>,
    paint: [f32; 3],
    laden: f32,
    brake: bool,
    whole: bool,
    wheel: Arc<tyre::Wheel>,
    loaded: [u16; 4],
    /// Refinement of each loaded tyre, from its size on screen.
    level: [usize; 4],
    vertices: Buffer,
    indices: Buffer,
    parts: Arc<[Part]>,
    layout: BindGroupLayout,
    prev_layout: BindGroupLayout,
    prev_group: BindGroup,
    images: Vec<TextureView>,
    white: TextureView,
    flat: TextureView,
    tile: Sampler,
    instances: Buffer,
    /// The body and the four wheels in this frame.
    placed: [InstanceData; 5],
    reach: [f32; 2],
    eye: [bool; 5],
    shadow: [[bool; 5]; 4],
    corners: u32,
    casters: Option<[Caster; 2]>,
    prev_instances: Buffer,
    look: Option<Pipelines>,
    visible: bool,
}

fn map(gpu: &Gpu, img: &image::RgbaImage, normal: bool) -> (TextureView, [f32; 3]) {
    let mips = pickup::levels(img, normal);
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Pickup finish"),
        size: Extent3d {
            width: img.width(),
            height: img.height(),
            depth_or_array_layers: 1,
        },
        mip_level_count: mips.len() as u32,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format: if normal {
            TextureFormat::Rgba8Unorm
        } else {
            TextureFormat::Rgba8UnormSrgb
        },
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    let [r, g, b, _] = mips
        .last()
        .expect("a map has its base level")
        .get_pixel(0, 0)
        .0;
    let mean = [r, g, b].map(pickup::linear);
    for (i, m) in mips.into_iter().enumerate() {
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                mip_level: i as u32,
                ..texture.as_image_copy()
            },
            &m,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(m.width() * 4),
                rows_per_image: None,
            },
            Extent3d {
                width: m.width(),
                height: m.height(),
                depth_or_array_layers: 1,
            },
        );
    }
    (texture.create_view(&Default::default()), mean)
}

impl Truck {
    pub fn new(gpu: &Gpu) -> Result<Self> {
        Ok(Self::of(gpu, Pickup::load()?))
    }
    /// One with nothing to draw, for somebody who only wants its shaders.
    pub fn bare(gpu: &Gpu) -> Self {
        Self::of(gpu, Pickup::default())
    }
    fn of(gpu: &Gpu, model: Pickup) -> Self {
        let d = &gpu.device;
        let image = |binding, view_dimension, filterable, visibility| BindGroupLayoutEntry {
            binding,
            visibility,
            ty: BindingType::Texture {
                sample_type: TextureSampleType::Float { filterable },
                view_dimension,
                multisampled: false,
            },
            count: None,
        };
        let sampler = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::FRAGMENT,
            ty: BindingType::Sampler(SamplerBindingType::Filtering),
            count: None,
        };
        use TextureViewDimension::D2;
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Finish and normal map"),
            entries: &[
                image(0, D2, true, ShaderStages::FRAGMENT),
                image(1, D2, true, ShaderStages::FRAGMENT),
                sampler(2),
                image(3, D2, false, ShaderStages::VERTEX),
            ],
        });
        let prev_layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Previous pickup poses"),
            entries: &[BindGroupLayoutEntry {
                binding: 0,
                visibility: ShaderStages::VERTEX,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let (instances, prev_instances, prev_group) = Self::poses(gpu, &prev_layout);
        let repeat = SamplerDescriptor {
            address_mode_u: AddressMode::Repeat,
            address_mode_v: AddressMode::Repeat,
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            mipmap_filter: MipmapFilterMode::Linear,
            anisotropy_clamp: 8,
            ..Default::default()
        };
        let images: Vec<_> = model.images.iter().enumerate().collect();
        let images = pickup::each(&images, |&(i, img)| {
            let normal = model.pieces.iter().any(|p| p.coating[1] == Some(i));
            map(gpu, img, normal)
        });
        let (images, means): (Vec<_>, Vec<_>) = images.into_iter().unzip();
        let pure = |v| image::RgbaImage::from_pixel(1, 1, image::Rgba(v));
        Self {
            reach: reach(&model),
            eye: [true; 5],
            shadow: [[true; 5]; 4],
            pose: TruckPose::default(),
            prev_pose: None,
            paint: [0.5; 3],
            laden: 0.,
            brake: false,
            whole: true,
            vertices: d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Rigid parts"),
                usage: BufferUsages::VERTEX | gpu.traced(),
                contents: bytemuck::cast_slice(&model.points),
            }),
            indices: d.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Rigid triangles"),
                usage: BufferUsages::INDEX | BufferUsages::COPY_SRC,
                contents: bytemuck::cast_slice(&model.indices),
            }),
            parts: model
                .pieces
                .into_iter()
                .map(|p| {
                    let point = model.points[model.indices[p.original.start as usize] as usize];
                    let finish = point.finish[3] as usize;
                    let mean = p.coating[0].map_or([1.; 3], |i| means[i]);
                    // Only the body replaces its factor with instance paint.
                    let tint = if finish == pickup::SHELL {
                        mean
                    } else {
                        std::array::from_fn(|i| point.color[i] * mean[i])
                    };
                    Part {
                        finish,
                        tint,
                        coating: p.coating,
                        material: None,
                        indices: p.indices,
                        arcs: p.arcs,
                        original: p.original,
                        wheel: p.wheel,
                        clear: p.clear,
                        holes: p.holes,
                    }
                })
                .collect(),
            wheel: Arc::new(model.wheel),
            loaded: [0; 4],
            level: [0; 4],
            white: map(gpu, &pure([255; 4]), false).0,
            flat: map(gpu, &pure([128, 128, 255, 255]), true).0,
            images,
            tile: d.create_sampler(&repeat),
            instances,
            placed: [InstanceData::zeroed(); 5],
            corners: model.points.len() as u32,
            casters: None,
            prev_instances,
            layout,
            prev_layout,
            prev_group,
            look: None,
            visible: true,
        }
    }

    fn poses(gpu: &Gpu, prev_layout: &BindGroupLayout) -> (Buffer, Buffer, BindGroup) {
        let d = &gpu.device;
        let prev_instances = d.create_buffer(&BufferDescriptor {
            label: Some("Previous body and wheel poses"),
            size: 5 * size_of::<InstanceData>() as u64,
            usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let prev_group = d.create_bind_group(&BindGroupDescriptor {
            label: Some("Previous pickup poses"),
            layout: prev_layout,
            entries: &[BindGroupEntry {
                binding: 0,
                resource: prev_instances.as_entire_binding(),
            }],
        });
        let instances = d.create_buffer(&BufferDescriptor {
            label: Some("Body and wheel poses"),
            size: 5 * size_of::<InstanceData>() as u64,
            usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        (instances, prev_instances, prev_group)
    }

    /// Geometry, materials and shaders are the same. Each pickup needs its own
    /// pose buffers, including the one read for motion in the next picture.
    pub fn another(&self, gpu: &Gpu) -> Self {
        let (instances, prev_instances, prev_group) = Self::poses(gpu, &self.prev_layout);
        Self {
            instances,
            prev_instances,
            prev_group,
            prev_pose: None,
            pose: self.pose,
            wheel: self.wheel.clone(),
            parts: self.parts.clone(),
            vertices: self.vertices.clone(),
            indices: self.indices.clone(),
            layout: self.layout.clone(),
            prev_layout: self.prev_layout.clone(),
            images: self.images.clone(),
            white: self.white.clone(),
            flat: self.flat.clone(),
            tile: self.tile.clone(),
            reach: self.reach,
            corners: self.corners,
            // Casters carry motion history by name and submission order.
            // Never borrow another pickup's history when somebody leaves.
            casters: None,
            look: self.look.clone(),
            placed: self.placed,
            eye: self.eye,
            shadow: self.shadow,
            loaded: self.loaded,
            level: self.level,
            paint: self.paint,
            brake: self.brake,
            whole: true,
            laden: self.laden,
            visible: true,
        }
    }

    pub fn follow_style(&mut self, model: &Self, rays: bool) {
        self.parts = model.parts.clone();
        self.look = model.look.clone();
        if !rays {
            self.casters = None;
        }
    }

    fn present(&self) -> [bool; 5] {
        let [a, b, c, d] = self.pose.wheels.each_ref().map(|w| w.radius > 0.);
        [self.whole, a, b, c, d]
    }

    pub fn update(&mut self, state: State) {
        self.pose = state.pose;
        self.brake = state.brake;
        if self.paint != state.paint {
            self.casters = None;
            self.paint = state.paint;
        }
        self.laden = state.laden;
        self.whole = state.whole;
    }

    /// How the ground presses the rubber of a wheel as it is drawn, for what sticks to it.
    pub fn bend(&self, wheel: usize) -> Option<Bend> {
        let at = self.pose.wheels.get(wheel)?.position;
        let data = Self::wheel_instance(&self.pose, wheel, at, 0., 0.);
        (data.suspension[2] > 0.).then_some(Bend {
            planes: [data.contact, data.secondary],
            pressed: [data.suspension[0], data.suspension[1]],
            size: data.offset[3],
        })
    }
    /// Forget previous frame pose after the world was replaced.
    pub fn reset_pose(&mut self) {
        self.prev_pose = None;
    }

    fn body_data(
        pose: &TruckPose,
        origin: Location,
        paint: [f32; 3],
        laden: f32,
        brake: f32,
    ) -> InstanceData {
        let mut body = InstanceData::zeroed();
        body.offset = offset(pose.position, origin, 1.);
        body.q = rotation(pose.orientation).to_array();
        body.suspension = pose.wheels.map(|w| (0.28 - w.travel) as f32);
        // How far the front wheels are turned, whatever they roll.
        let back = rotation(pose.orientation).inverse();
        for (turn, wheel) in body.secondary.iter_mut().zip(&pose.wheels[..2]) {
            let axle = back * (rotation(wheel.orientation) * Vec3::X);
            *turn = (-axle.z).atan2(axle.x);
        }
        body.transfer = [laden, 0., 0., brake];
        body.contact[..3].copy_from_slice(&paint);
        body
    }

    fn wheel_instance(
        pose: &TruckPose,
        i: usize,
        origin: Location,
        layer: f32,
        extra_w: f32,
    ) -> InstanceData {
        let w = &pose.wheels[i];
        let mut data = InstanceData::zeroed();
        data.offset = offset(w.position, origin, (w.radius / 0.44) as f32);
        data.q = wheel_rotation(i, w.orientation).to_array();
        if w.grounded || w.patches.iter().any(|p| p.compression > 0.) {
            // A witness is a point on the deformed rubber. Keep its actual
            // signed plane distance, including contacts on a shoulder.
            let [primary, secondary] = w.patches.map(|patch| {
                if !patch.load.is_finite() || (patch.load <= 0. && patch.compression <= 0.) {
                    return None;
                }
                let normal = Vec3::from_array(patch.normal.map(|x| x as f32)).normalize_or(Vec3::Y);
                let arm = Vec3::from_array(w.position.relative_to(patch.point).map(|x| x as f32));
                let distance = normal.dot(arm);
                let compression = patch.compression as f32;
                if !distance.is_finite() || !compression.is_finite() || compression < 0. {
                    return None;
                }
                Some((normal.extend(distance).to_array(), compression))
            });
            (data.contact, data.suspension[0]) = primary.unwrap_or_default();
            (data.secondary, data.suspension[1]) = secondary.unwrap_or_default();
            data.suspension[2] = 1.;
            let compression = w.compression as f32;
            if primary.is_none()
                && secondary.is_none()
                && compression.is_finite()
                && compression >= 0.
                && data.offset[3].is_finite()
                && data.offset[3] > 0.
            {
                let normal = Vec3::from_array(w.normal.map(|x| x as f32)).normalize_or(Vec3::Y);
                data.contact = normal.extend((w.radius - w.compression) as f32).to_array();
                data.suspension[0] = compression;
            }
        }
        let mirror = if i.is_multiple_of(2) { -1. } else { 1. };
        data.transfer = [layer, mirror, 1., extra_w];
        data
    }

    fn wheel_data(&mut self, i: usize, scene: &Scene<'_>) -> InstanceData {
        let data = Self::wheel_instance(&self.pose, i, scene.mesh.anchor, -1., 0.);
        // The nearest rubber decides, half a metre before the hub.
        let hub = Vec3::from_slice(&data.offset);
        let away = (hub.distance(scene.lens.eye) - 0.5).max(0.1);
        self.level[i] = tyre::level(scene.lens.pixel_at(away));
        self.loaded[i] = if self.visible && data.suspension[2] > 0. {
            let [x, _, z, scale] = data.offset;
            let radius = self.wheel.radius() * scale + 1e-4;
            self.wheel.loaded(
                Quat::from_array(data.q),
                data.offset,
                [data.contact, data.secondary],
                scene.mesh.max_height_xz([x, z], radius),
            )
        } else {
            0
        };
        data
    }

    fn bind<'p>(
        &self,
        pass: &mut RenderPass<'p>,
        pipeline: impl Fn(&Pipelines) -> &RenderPipeline,
        gbuf: bool,
    ) {
        if let Some(look) = &self.look {
            pass.set_pipeline(pipeline(look));
            pass.set_vertex_buffer(0, self.vertices.slice(..));
            pass.set_vertex_buffer(1, self.instances.slice(..));
            pass.set_index_buffer(self.indices.slice(..), IndexFormat::Uint32);
            if gbuf {
                pass.set_bind_group(2, &self.prev_group, &[]);
            }
        }
    }

    fn bounds(&self, i: usize) -> Ball {
        let at = &self.placed[i];
        let radius = if i == 0 {
            self.reach[0] + at.suspension.iter().map(|v| v.abs()).fold(0., f32::max)
        } else {
            self.reach[1] * at.offset[3].abs()
        };
        Ball {
            centre: Vec3::ZERO,
            radius,
        }
        .placed(Quat::IDENTITY, Vec3::from_slice(&at.offset))
    }

    fn draw_parts(
        &self,
        pass: &mut RenderPass<'_>,
        wanted: impl Fn(&Part) -> bool,
        shadow: Option<[bool; 5]>,
    ) {
        let visible = shadow.unwrap_or(self.eye);
        let wheels = visible[1..].contains(&true);
        let there = |part: &&Part| {
            wanted(part)
                && if part.wheel {
                    wheels
                } else {
                    self.whole && visible[0]
                }
        };
        for part in self.parts.iter().filter(there) {
            pass.set_bind_group(1, &part.material, &[]);
            if shadow.is_none()
                && let Some(arcs) = &part.arcs
            {
                for (k, &mask) in self.loaded.iter().enumerate() {
                    if !visible[k + 1] {
                        continue;
                    }
                    let i = k as u32 + 1;
                    arcs.ranges(self.level[k], mask, &part.original, |indices, _| {
                        pass.draw_indexed(indices, 0, i..i + 1)
                    });
                }
                continue;
            }
            // The original tread geometry resolves the shadow map texels.
            // The colour and depth pass also resolves subcell contact.
            let indices = if shadow.is_some() {
                &part.original
            } else {
                &part.indices
            };
            if part.wheel {
                // Keep the original instance numbers for motion and ambient occlusion.
                let mut start = 1;
                for run in visible[1..].chunk_by(|a, b| a == b) {
                    let end = start + run.len() as u32;
                    if run[0] {
                        pass.draw_indexed(indices.clone(), 0, start..end);
                    }
                    start = end;
                }
            } else {
                pass.draw_indexed(indices.clone(), 0, 0..1);
            }
        }
    }
}

impl Actors for Truck {
    fn access(&self) -> Option<&'static [u8]> {
        Some(ACCESS)
    }

    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        if !kit.rays {
            self.casters = None;
        }
        let d = &kit.gpu.device;
        for part in Arc::make_mut(&mut self.parts) {
            let [a, b] = part.coating;
            let entries = [
                BindingResource::TextureView(a.map_or(&self.white, |i| &self.images[i])),
                BindingResource::TextureView(b.map_or(&self.flat, |i| &self.images[i])),
                BindingResource::Sampler(&self.tile),
                BindingResource::TextureView(kit.support),
            ];
            let entries: Vec<_> = entries
                .into_iter()
                .zip(0..)
                .map(|(resource, binding)| BindGroupEntry { binding, resource })
                .collect();
            part.material = Some(d.create_bind_group(&BindGroupDescriptor {
                label: Some("Finish and normal map"),
                layout: &self.layout,
                entries: &entries,
            }));
        }
        let code = [
            kit.prelude,
            oxel_ground_render::WheelPress::SHADER,
            crate::coat::RUBBER,
            include_str!("../../../shaders/vehicle/truck.wgsl"),
        ]
        .join("\n");
        let module = checked(kit.gpu, "Pickup", || Gpu::shader(d, "Pickup", &[&code]))?;
        let make = |label,
                    scene,
                    vertex,
                    fragment: Option<&str>,
                    samples,
                    depth: DepthStencilState,
                    single_sided,
                    holes: bool,
                    gbuf: bool| {
            let constants = [("has_holes", f64::from(u8::from(holes)))];
            let layouts_2 = [Some(scene), Some(&self.layout)];
            let layouts_3 = [Some(scene), Some(&self.layout), Some(&self.prev_layout)];
            Gpu::render_pipeline(
                d,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&d.create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: if gbuf { &layouts_3 } else { &layouts_2 },
                        immediate_size: 0,
                    })),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        buffers: &[
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Point>() as u64,
                                step_mode: VertexStepMode::Vertex,
                                attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Float32x4,4=>Float32x4,11=>Float32x2],
                            }),
                            Some(VertexBufferLayout {
                                array_stride: size_of::<InstanceData>() as u64,
                                step_mode: VertexStepMode::Instance,
                                attributes: &vertex_attr_array![5=>Float32x4,6=>Float32x4,7=>Float32x4,8=>Float32x4,9=>Float32x4,10=>Float32x4],
                            }),
                        ],
                        compilation_options: Default::default(),
                    },
                    primitive: PrimitiveState {
                        cull_mode: if single_sided { Some(Face::Back) } else { None },
                        ..Default::default()
                    },
                    depth_stencil: Some(depth),
                    multisample: MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: fragment.map(|entry| FragmentState {
                        module: &module,
                        entry_point: Some(entry),
                        targets: if entry == "model_motion_fs" {
                            &GBUFFER_TARGETS[1..2]
                        } else if gbuf {
                            &GBUFFER_TARGETS
                        } else if entry == "model_glass_fs" {
                            const {
                                &[Some(ColorTargetState {
                                    format: HDR,
                                    blend: Some(oxel_ground_render::TRANSLUCENT),
                                    write_mask: ColorWrites::ALL,
                                })]
                            }
                        } else {
                            const {
                                &[Some(ColorTargetState {
                                    format: HDR,
                                    blend: None,
                                    write_mask: ColorWrites::ALL,
                                })]
                            }
                        },
                        compilation_options: PipelineCompilationOptions {
                            constants: &constants,
                            ..Default::default()
                        },
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let depth = |write, compare, bias| DepthStencilState {
            format: DEPTH,
            depth_write_enabled: Some(write),
            depth_compare: Some(compare),
            stencil: Default::default(),
            bias,
        };
        use CompareFunction::{GreaterEqual, LessEqual};
        let flat = DepthBiasState::default();
        let raised = DepthBiasState {
            constant: 2,
            slope_scale: 1.6,
            clamp: 0.,
        };
        let shade = Some("model_fs");
        let shade_gbuf = Some("model_gbuf_fs");
        let opaque = |label, gbuf: bool, wheel, holes| {
            make(
                label,
                kit.scene,
                if gbuf { "model_gbuf_vs" } else { "model_vs" },
                if gbuf { shade_gbuf } else { shade },
                if gbuf { 1 } else { SAMPLES },
                depth(true, GreaterEqual, flat),
                wheel,
                holes,
                gbuf,
            )
        };
        self.look = Some(checked(kit.gpu, "Pickup", || Pipelines {
            opaque: opaque("Chassis", false, false, false),
            opaque_gbuf: opaque("Chassis (G-buffer)", true, false, false),
            wheel: opaque("Wheels", false, true, false),
            wheel_gbuf: opaque("Wheels (G-buffer)", true, true, false),
            holes: opaque("Cut-out parts", false, false, true),
            holes_gbuf: opaque("Cut-out parts (G-buffer)", true, false, true),
            glass_motion: make(
                "Window motion",
                kit.scene,
                "model_gbuf_vs",
                Some("model_motion_fs"),
                1,
                depth(true, GreaterEqual, flat),
                true,
                false,
                true,
            ),
            glass: make(
                "Windows",
                kit.scene,
                "model_vs",
                Some("model_glass_fs"),
                1,
                depth(false, GreaterEqual, flat),
                true,
                false,
                false,
            ),
            shadow: make(
                "Body shadows",
                kit.cascade,
                "model_shadow",
                None,
                1,
                depth(true, LessEqual, raised),
                false,
                false,
                false,
            ),
        })?);
        Ok(())
    }

    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        let origin = scene.mesh.anchor;
        let present = self.present();
        self.visible = present.contains(&true)
            && self
                .pose
                .position
                .relative_to(origin)
                .into_iter()
                .all(|v| v.abs() < FAR + 5.);
        if !self.visible {
            self.loaded = [0; 4];
            return;
        }
        let body = Self::body_data(
            &self.pose,
            origin,
            self.paint,
            self.laden,
            u8::from(self.brake) as f32,
        );
        let [a, b, c, d] = [0, 1, 2, 3].map(|i| self.wheel_data(i, scene));
        self.placed = [body, a, b, c, d];
        let eye = View::new(&scene.lens.view_proj);
        self.eye = std::array::from_fn(|i| {
            present[i] && (!scene.settings.culling.view || eye.sees(self.bounds(i)))
        });
        self.shadow = [present; 4];
        gpu.queue
            .write_buffer(&self.instances, 0, bytemuck::cast_slice(&self.placed));
        if scene.settings.wants_targets() {
            let prev = if let Some((prev_pose, prev_whole)) = self.prev_pose {
                let pb = Self::body_data(
                    &prev_pose,
                    origin,
                    self.paint,
                    self.laden,
                    f32::from(u8::from(prev_whole)),
                );
                let [pa, p_b, pc, pd] =
                    [0, 1, 2, 3].map(|i| Self::wheel_instance(&prev_pose, i, origin, -1., 1.));
                [pb, pa, p_b, pc, pd]
            } else {
                [InstanceData::zeroed(); 5]
            };
            gpu.queue
                .write_buffer(&self.prev_instances, 0, bytemuck::cast_slice(&prev));
        }
    }
    fn finish_picture(&mut self, _: &mut CommandEncoder) {
        self.prev_pose =
            (self.visible && self.eye.iter().any(|&v| v)).then_some((self.pose, self.whole));
    }

    fn cast(&mut self, gpu: &Gpu, cmd: &mut CommandEncoder, _: &Scene<'_>, casters: &mut Casters) {
        if !self.visible {
            return;
        }
        let present = self.present();
        let shapes = self.casters.get_or_insert_with(|| {
            let corners = Corners {
                buffer: &self.vertices,
                stride: size_of::<Point>(),
                first: 0,
                count: self.corners,
            };
            let count = self.parts.iter().map(|p| p.finish + 1).max().unwrap_or(0);
            let mut colours = vec![[0.; 3]; count];
            for part in self.parts.iter() {
                colours[part.finish] = if part.finish == pickup::SHELL {
                    std::array::from_fn(|i| part.tint[i] * self.paint[i])
                } else {
                    part.tint
                };
            }
            [false, true].map(|wheel| {
                let parts = self.parts.iter().filter(|p| p.wheel == wheel && !p.clear);
                casters.painted_parts(
                    gpu,
                    cmd,
                    corners,
                    &self.indices,
                    parts.map(|p| p.original.clone()),
                    &colours,
                )
            })
        });
        for (i, at) in self.placed.iter().enumerate().filter(|(i, _)| present[*i]) {
            let [x, y, z, scale] = at.offset;
            let place = Affine3A::from_scale_rotation_translation(
                Vec3::splat(scale),
                Quat::from_array(at.q),
                Vec3::new(x, y, z),
            );
            casters.place(&shapes[usize::from(i > 0)], &place);
        }
    }

    fn occluders(&self) -> [Option<Occluder>; OCCLUDERS] {
        std::array::from_fn(|slot| match slot.checked_sub(1) {
            None => self.whole.then(|| Occluder {
                position: self.pose.position,
                rotation: rotation(self.pose.orientation),
                scale: 1.,
            }),
            Some(i) => {
                let w = &self.pose.wheels[i];
                (w.radius > 0.).then(|| Occluder {
                    position: w.position,
                    rotation: wheel_rotation(i, w.orientation),
                    scale: (w.radius / 0.44) as f32,
                })
            }
        })
    }

    fn support(&self) -> Option<Location> {
        let down = self.pose.wheels.iter().any(|w| w.grounded);
        down.then_some(self.pose.position)
    }

    fn light(&mut self, _: &Gpu, scene: &Scene<'_>, maps: &[Mat4; 4]) {
        if self.visible && scene.settings.culling.view {
            let water = scene.mesh.pieces.iter().any(|p| p.wet != 0);
            let present = self.present();
            self.shadow = maps.each_ref().map(|map| {
                let view = View::new(map);
                std::array::from_fn(|i| present[i] && view.lit(self.bounds(i), water))
            });
        }
    }

    fn counts(&self) -> Visibility {
        let mut counts = Visibility::default();
        if !self.visible {
            return counts;
        }
        let present = self.present();
        for part in self.parts.iter() {
            for i in if part.wheel { 1..5 } else { 0..1 } {
                if !present[i] {
                    continue;
                }
                let mut triangles = part.indices.len() / 3;
                if let Some(arcs) = &part.arcs {
                    triangles = 0;
                    arcs.ranges(
                        self.level[i - 1],
                        self.loaded[i - 1],
                        &part.original,
                        |range, _| triangles += range.len() / 3,
                    );
                }
                counts.eye.record(self.eye[i], 1, triangles as u64);
                if !part.clear {
                    for map in &self.shadow {
                        counts
                            .shadow
                            .record(map[i], 1, (part.original.len() / 3) as u64);
                    }
                }
            }
        }
        counts
    }

    fn touch(&self, pass: &mut RenderPass<'_>, _: bool) {
        if self.visible {
            self.bind(pass, |p| &p.shadow, false);
            self.draw_parts(pass, |p| !p.clear, Some(self.present()));
        }
    }

    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        if self.visible && self.shadow[cascade].contains(&true) {
            self.bind(pass, |p| &p.shadow, false);
            self.draw_parts(pass, |p| !p.clear, Some(self.shadow[cascade]));
        }
    }

    fn opaque(&self, pass: &mut RenderPass<'_>) {
        if self.visible && self.eye.contains(&true) {
            self.bind(pass, |p| &p.opaque, false);
            self.draw_parts(pass, |p| !p.single_sided() && !p.clear && !p.holes, None);
            self.bind(pass, |p| &p.wheel, false);
            self.draw_parts(pass, Part::single_sided, None);
            self.bind(pass, |p| &p.holes, false);
            self.draw_parts(pass, |p| p.holes, None);
        }
    }

    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        if self.visible && self.eye.contains(&true) {
            self.bind(pass, |p| &p.opaque_gbuf, true);
            self.draw_parts(pass, |p| !p.single_sided() && !p.clear && !p.holes, None);
            self.bind(pass, |p| &p.wheel_gbuf, true);
            self.draw_parts(pass, Part::single_sided, None);
            self.bind(pass, |p| &p.holes_gbuf, true);
            self.draw_parts(pass, |p| p.holes, None);
        }
    }

    fn transparent_motion(&self, pass: &mut RenderPass<'_>) {
        if self.visible && self.eye.contains(&true) {
            self.bind(pass, |p| &p.glass_motion, true);
            self.draw_parts(pass, |p| p.clear, None);
        }
    }
    // Draw clear materials above the resolved water and test its depth.
    fn transparent(&self, pass: &mut RenderPass<'_>) {
        if self.visible && self.eye.contains(&true) {
            self.bind(pass, |p| &p.glass, false);
            self.draw_parts(pass, |p| p.clear, None);
        }
    }
}
