//! Coated things in the picture of `oxel-ground-render`, all by the same rules.
//!
//! ```no_run
//! # fn main() -> anyhow::Result<()> {
//! # use oxel_coat::{*, shapes::Mesh};
//! # use oxel_scene_render::coat::*;
//! # use oxel_ground_render::{Actors, Gpu, Renderer};
//! # let (gpu, renderer, coat): (Gpu, Renderer, Coat) = unimplemented!();
//! # let (mesh, at): (Mesh, oxel_ground::Location) = unimplemented!();
//! let mut coats = Coats::default();
//! // Without its pipelines it draws nothing.
//! coats.restyle(&renderer.kit(&gpu))?;
//! let shape = coats.shape(&gpu, &mesh, coat.surface());
//! let thing = coats.thing(&gpu, shape, Paint { colour: [0.3, 0.02, 0.02], rough: 0.3, metal: 0. });
//! coats.show(&gpu, thing, &coat, at, [0., 0., 0., 1.]);
//! // renderer.draw(&gpu, commands, view, scene, &mut coats);
//! // Something that has a shader of its own, like the body of a car, wears its coat over that.
//! let over = coats.layer(&gpu, shape);
//! # Ok(()) }
//! ```

mod blend;
mod rays;
mod snapshot;
pub use snapshot::{Sample, Snapshot};

use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Mat4, Quat, Vec3};
use oxel_coat::{Coat, Finish, SpotVisual, Stuff, Surface, TEXELS, TILE, shapes::Mesh};
use oxel_ground::Location;
use oxel_ground_render::{
    Actors, Ball, Caster, Casters, Corners, DEPTH, GBUFFER_TARGETS, Gpu, HDR, Kit, MOTION, Meter,
    OCCLUDERS, SAMPLES, Scene, View, Visibility, camera::FAR, checked,
};
use oxel_ground_render::{
    WheelPress,
    skin::{Anchor, Screw},
};
use std::{collections::HashMap, sync::Arc};
use wgpu::{util::DeviceExt, *};

/// How the ground presses a tyre, in a shader that has a `track_map`.
pub const RUBBER: &str = include_str!("coat/rubber.wgsl");
/// Longest edge of a coat on rubber that is pressed, m, and how far from the hub that begins.
const SOFT: [f32; 2] = [0.012, 0.25];
/// How near the eye has to be for anybody to see it, m.
const SEEN: f32 = 20.;

/// How the ground presses a tyre. Whoever draws the tyre knows.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bend {
    /// Normals of the two planes that carry it, and how far the hub is above each.
    pub planes: [[f32; 4]; 2],
    /// How far each of them presses the rubber in, m.
    pub pressed: [f32; 2],
    /// Of the tyre over that of its model.
    pub size: f32,
}

#[derive(Clone, Copy)]
enum Support {
    Pickup(Bend),
    Fleet(WheelPress),
}

/// What a thing looks like where nothing sticks to it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Paint {
    /// Linear.
    pub colour: [f32; 3],
    pub rough: f32,
    pub metal: f32,
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Corner {
    position: [f32; 3],
    normal: [f32; 3],
    lift: [f32; 3],
    uv: [f32; 2],
    home: [f32; 2],
    /// Height/radius of a water cap at rest (negative marks an outside-only
    /// face on a mixed panel) and how much light reaches
    /// the rough substrate through its wet pores, then the pinning
    /// thickness on a vertical panel, m.
    contact: [f32; 3],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Place {
    turn: [f32; 4],
    offset: [f32; 3],
    prev_turn: [f32; 4],
    prev_offset: [f32; 4],
    planes: [[f32; 4]; 2],
    /// Depths, mode (1 for the pickup, -1 for the fleet) and scale.
    pressed: [f32; 4],
}
/// Layers of the texture, see `coat.wgsl`.
const LAYERS: u32 = 3;
type Texel = [half::f16; 4];

struct Shape {
    bounds: Ball,
    surface: Arc<Surface>,
    anchors: Option<Buffer>,
    corners: Buffer,
    indices: Buffer,
    count: u32,
    /// Those from here on lie on glass.
    glass: u32,
    vertices: u32,
    /// The same with finer rubber, for a tyre under a load.
    soft: Option<(Buffer, Buffer, u32)>,
    /// Its corners and triangles, for whoever refines them.
    raw: (Vec<Corner>, Vec<u32>),
    caster: Option<Caster>,
    /// For each real spot, where else a filtered sample reads it.
    aliases: Buffer,
}
/// All parts of one moving surface share the same set of joints.
#[derive(Clone)]
pub struct Pose {
    pub bounds: Ball,
    pub joints: Arc<[Screw]>,
}

struct Skin {
    now: Pose,
    before: Arc<[Screw]>,
    joints: Arc<Buffer>,
}

struct Thing {
    skin: Option<Box<Skin>>,
    next: Option<Sample>,
    blend: blend::Layer,
    lift: f32,
    bounds: Ball,
    eye: bool,
    shadow: [bool; 4],
    shape: usize,
    /// Somebody else draws the thing itself.
    over: bool,
    /// It is drawn with its finer rubber.
    soft: bool,
    maps: Texture,
    paint: Buffer,
    group: Option<BindGroup>,
    shown: Sample,
    /// Layer LAYERS holds the first layer as it was in the previous picture.
    changed: bool,
    raised: Option<rays::Raised>,
    previous: Option<(Location, [f64; 4])>,
    at: Option<(Location, [f64; 4])>,
    bend: Option<Support>,
    last_load: WheelPress,
}
#[derive(Clone)]
struct Pipelines {
    opaque: RenderPipeline,
    layer: RenderPipeline,
    glass: RenderPipeline,
    opaque_gbuffer: RenderPipeline,
    layer_gbuffer: RenderPipeline,
    film: RenderPipeline,
    glass_motion: RenderPipeline,
    shadow: RenderPipeline,
    lift: Option<rays::Lift>,
    layout: BindGroupLayout,
    sampler: Sampler,
    support: TextureView,
    empty: Buffer,
}

/// Whoever draws a thing keeps its shape.
const KNOWN: &str = "a shape that nobody forgot";

/// Draws any number of coated things.
#[derive(Default)]
pub struct Coats {
    /// Whatever is forgotten leaves its place to the next.
    shapes: Vec<Option<Shape>>,
    things: Vec<Option<Thing>>,
    places: Option<Buffer>,
    placed: Vec<Place>,
    drawn: Vec<usize>,
    blend: blend::Batch,
    look: Option<Pipelines>,
}

impl Coats {
    /// Adopt pipelines already compiled for the same device without recompiling.
    pub fn follow_style(&mut self, device: &Device, model: &Self, rays: bool) {
        if !rays {
            for shape in self.shapes.iter_mut().flatten() {
                shape.caster = None;
            }
        }
        self.blend.follow(&model.blend, device);
        for thing in self.things.iter_mut().flatten() {
            thing.group = None;
            thing.raised = None;
        }
        self.look = model.look.clone();
    }

    /// Keep a mesh and the texture that lies over it. The finer the mesh, the better it
    /// swells with what sticks to it.
    pub fn shape(&mut self, gpu: &Gpu, mesh: &Mesh, surface: &Arc<Surface>) -> usize {
        self.attached(gpu, mesh, surface, &[])
    }

    /// A skinned mesh has one anchor per corner in its original vertex order.
    /// Texture charts can split a corner. Each copy follows the same bones.
    pub fn attached(
        &mut self,
        gpu: &Gpu,
        mesh: &Mesh,
        surface: &Arc<Surface>,
        anchors: &[Anchor],
    ) -> usize {
        assert!(anchors.is_empty() || mesh.corners.len() == anchors.len());
        let mut skin = vec![];
        // Corners at one place rise together, or the coat would open along an edge.
        let key = |i: u32| mesh.corners[i as usize].map(|v| (f64::from(v) * 1e5).round() as i64);
        let mut lifts: HashMap<_, Vec3> = HashMap::new();
        let mut homes = HashMap::new();
        for (t, places) in mesh.triangles.iter().zip(&surface.places) {
            for (i, uv) in t.iter().zip(places) {
                let normal = Vec3::from(mesh.normals[*i as usize]);
                let lift = lifts.entry(key(*i)).or_default();
                if lift.normalize_or_zero().dot(normal) < 0.99 {
                    *lift += normal;
                }
                homes.entry(key(*i)).or_insert(*uv);
            }
        }
        let (mut corners, mut indices, mut known) = (vec![], vec![], HashMap::new());
        for (id, (t, places)) in mesh.triangles.iter().zip(&surface.places).enumerate() {
            let finish = surface.faces.get(id).copied().unwrap_or(Finish::Paint);
            let porous = match finish {
                Finish::Rubber | Finish::Tyre => 1.,
                Finish::Plastic => 0.92,
                Finish::Paint => 0.14,
                Finish::Steel => 0.08,
                Finish::Glass => 0.,
            };
            let cap = (0.5 * finish.angle().to_radians()).tan();
            let contact = [
                if finish == Finish::Tyre { -cap } else { cap },
                porous,
                finish.base().beads * 1e-3,
            ];
            for (i, uv) in t.iter().zip(places) {
                let index = *known
                    .entry((*i, uv.map(f32::to_bits), finish))
                    .or_insert_with(|| {
                        if !anchors.is_empty() {
                            skin.push(anchors[*i as usize]);
                        }
                        corners.push(Corner {
                            position: mesh.corners[*i as usize],
                            normal: mesh.normals[*i as usize],
                            lift: lifts[&key(*i)].normalize_or_zero().to_array(),
                            uv: *uv,
                            home: homes[&key(*i)],
                            contact,
                        });
                        corners.len() as u32 - 1
                    });
                indices.push(index);
            }
        }
        let make = |label, usage, contents: &[u8]| {
            gpu.device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
        };
        let new = Shape {
            bounds: Ball::enclosing(&corners.iter().map(|c| c.position).collect::<Vec<_>>()),
            surface: surface.clone(),
            anchors: (!skin.is_empty()).then(|| {
                make(
                    "Coat anchors",
                    BufferUsages::STORAGE,
                    bytemuck::cast_slice(&skin),
                )
            }),
            corners: make(
                "Coated corners",
                BufferUsages::VERTEX | gpu.traced(),
                bytemuck::cast_slice(&corners),
            ),
            indices: make(
                "Coated triangles",
                BufferUsages::INDEX
                    | BufferUsages::COPY_SRC
                    | (gpu.traced() & BufferUsages::STORAGE),
                bytemuck::cast_slice(&indices),
            ),
            count: indices.len() as u32,
            glass: indices.len() as u32,
            vertices: corners.len() as u32,
            soft: None,
            caster: None,
            aliases: make(
                "Coat gutters",
                BufferUsages::STORAGE,
                bytemuck::cast_slice(&blend::aliases(surface)),
            ),
            raw: (corners, indices),
        };
        let free = self.shapes.iter().position(Option::is_none);
        let i = free.unwrap_or(self.shapes.len());
        if free.is_none() {
            self.shapes.push(None);
        }
        self.shapes[i] = Some(new);
        i
    }
    /// The ground will press this shape out of its form, see [`bend`](Self::bend).
    pub fn soften(&mut self, gpu: &Gpu, shape: usize) {
        let Some(shape) = &mut self.shapes[shape] else {
            return;
        };
        assert!(
            shape.anchors.is_none(),
            "refined rubber has no joint anchors"
        );
        let (corners, indices) = refined(&shape.raw.0, &shape.raw.1);
        let make = |label, usage, contents: &[u8]| {
            gpu.device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
        };
        shape.soft = Some((
            make(
                "Coated rubber",
                BufferUsages::VERTEX,
                bytemuck::cast_slice(&corners),
            ),
            make(
                "Triangles of coated rubber",
                BufferUsages::INDEX,
                bytemuck::cast_slice(&indices),
            ),
            indices.len() as u32,
        ));
    }
    /// What presses a thing from now on.
    pub fn bend(&mut self, thing: usize, bend: Option<Bend>) {
        if let Some(thing) = &mut self.things[thing] {
            thing.bend = bend.map(Support::Pickup);
        }
    }
    /// The supports of a wheel drawn by the solids renderer.
    pub fn press(&mut self, thing: usize, load: WheelPress) {
        if let Some(thing) = &mut self.things[thing] {
            thing.bend = Some(Support::Fleet(load));
        }
    }
    /// No thing has this shape any more.
    pub fn forget_shape(&mut self, shape: usize) {
        self.shapes[shape] = None;
    }
    /// The triangles of a shape from this one on are glass. What lies on a [layer](Self::layer)
    /// there is drawn after all glass.
    pub fn glaze(&mut self, index: usize, first: usize) {
        if let Some(shape) = &mut self.shapes[index] {
            let glass = 3 * first as u32;
            if shape.glass != glass {
                shape.glass = glass;
                for thing in self
                    .things
                    .iter_mut()
                    .flatten()
                    .filter(|thing| thing.shape == index)
                {
                    thing.previous = None;
                    thing.raised = None;
                }
            }
        }
    }
    /// Only what lies on a thing of a shape, for things that somebody else draws. It has
    /// to be drawn after them.
    pub fn layer(&mut self, gpu: &Gpu, shape: usize) -> usize {
        self.layer_on(gpu, shape, false)
    }
    /// Match the visible sides of the underlying mesh, even if its vertices
    /// bend under load or the overlay is only a thin film.
    pub fn layer_on(&mut self, gpu: &Gpu, shape: usize, single_sided: bool) -> usize {
        let none = Paint {
            colour: [0.; 3],
            rough: 0.5,
            // The two overlay tags in the Thing uniform.
            metal: if single_sided { -2. } else { -1. },
        };
        self.thing(gpu, shape, none)
    }
    /// One more thing of a shape, clean so far.
    pub fn thing(&mut self, gpu: &Gpu, shape: usize, paint: Paint) -> usize {
        let over = paint.metal < 0.;
        let surface = &self.shapes[shape].as_ref().expect(KNOWN).surface;
        let [width, height] = surface.texels().map(|v| v as u32);
        let maps = gpu.device.create_texture(&TextureDescriptor {
            label: Some("Coat"),
            size: Extent3d {
                width,
                height,
                depth_or_array_layers: LAYERS + 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::TEXTURE_BINDING
                | TextureUsages::STORAGE_BINDING
                | TextureUsages::COPY_DST
                | TextureUsages::COPY_SRC,
            view_formats: &[],
        });
        let free = self.things.iter().position(Option::is_none);
        let i = free.unwrap_or(self.things.len());
        let [r, g, b] = paint.colour;
        let numbers = [
            r,
            g,
            b,
            paint.rough,
            1. / width as f32,
            1. / height as f32,
            paint.metal,
            surface.pitch as f32,
            i as f32,
            f32::from(u8::from(
                self.shapes[shape].as_ref().expect(KNOWN).anchors.is_some(),
            )),
            0.,
            0.,
        ];
        let paint = gpu.device.create_buffer_init(&util::BufferInitDescriptor {
            label: Some("Paint"),
            usage: BufferUsages::UNIFORM,
            contents: bytemuck::cast_slice(&numbers),
        });
        let new = Thing {
            skin: None,
            next: None,
            blend: blend::Layer::default(),
            lift: 0.,
            bounds: Ball::default(),
            eye: true,
            shadow: [true; 4],
            shape,
            over,
            soft: false,
            maps,
            paint,
            group: None,
            shown: Snapshot::default().sample(),
            previous: None,
            changed: false,
            raised: None,
            at: None,
            bend: None,
            last_load: WheelPress::default(),
        };
        if free.is_none() {
            self.things.push(None);
        }
        self.things[i] = Some(new);
        i
    }
    /// It is no longer there. Its number may come back for another thing.
    pub fn forget(&mut self, thing: usize) {
        self.things[thing] = None;
    }
    /// Move a thing without a look at what sticks to it.
    pub fn place(&mut self, thing: usize, at: Location, turn: [f64; 4]) {
        if let Some(thing) = &mut self.things[thing] {
            thing.at = Some((at, turn));
        }
    }
    /// Show a thing at a place in the next frames, with what sticks to it now. Only tiles
    /// that changed since the last time go to the card.
    pub fn show(&mut self, gpu: &Gpu, thing: usize, coat: &Coat, at: Location, turn: [f64; 4]) {
        if let Some(old) = &self.things[thing] {
            let last = old.next.as_ref().unwrap_or(&old.shown);
            self.show_sample(gpu, thing, last.next(coat), at, turn);
        }
    }

    /// Show the snapshot or the blend selected by the same clock as the pose.
    pub fn show_sample(
        &mut self,
        _gpu: &Gpu,
        thing: usize,
        sample: Sample,
        at: Location,
        turn: [f64; 4],
    ) {
        if let Some(thing) = &mut self.things[thing] {
            thing.at = Some((at, turn));
            thing.next = Some(sample);
            self.blend.pending = true;
        }
    }

    /// After selecting the samples, skip calculating joints for clean overlays.
    pub fn needs_pose(&self, layers: &[usize]) -> bool {
        layers
            .iter()
            .filter_map(|&k| self.things[k].as_ref())
            .any(|t| !t.over || !t.next.as_ref().unwrap_or(&t.shown).clean())
    }

    /// These layers belong to one surface. Their rotations are already in
    /// the joints, so only the translation of `show_sample` counts.
    pub fn pose(&mut self, gpu: &Gpu, layers: &[usize], pose: &Pose) {
        let size = size_of_val(&*pose.joints) as u64 * 2;
        let known = layers
            .iter()
            .find_map(|&k| self.things[k].as_ref()?.skin.as_deref());
        let joints = known.map_or_else(
            || {
                Arc::new(gpu.device.create_buffer(&BufferDescriptor {
                    label: Some("Coat joints"),
                    size,
                    usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                    mapped_at_creation: false,
                }))
            },
            |s| s.joints.clone(),
        );
        assert_eq!(joints.size(), size);
        let before = known.map_or(&pose.joints, |s| &s.before).clone();
        for &k in layers {
            let Some(t) = &mut self.things[k] else {
                continue;
            };
            assert!(
                self.shapes[t.shape]
                    .as_ref()
                    .expect(KNOWN)
                    .anchors
                    .is_some()
            );
            let skin = t.skin.get_or_insert_with(|| {
                Box::new(Skin {
                    now: pose.clone(),
                    before: before.clone(),
                    joints: joints.clone(),
                })
            });
            if !Arc::ptr_eq(&skin.joints, &joints) {
                skin.joints = joints.clone();
                t.group = None;
            }
            skin.now = pose.clone();
            skin.before = before.clone();
            if let Some(raised) = &mut t.raised {
                raised.dirty = true;
            }
        }
    }

    /// Send changed endpoints from all parts together. Applications may
    /// do this explicitly to time the work. Otherwise `prepare` does it.
    pub fn upload(&mut self, gpu: &Gpu) {
        if self.blend.pending {
            self.blend.upload(gpu, &self.shapes, &mut self.things);
        }
    }

    fn draw(
        &self,
        pass: &mut RenderPass<'_>,
        over: bool,
        glass: bool,
        cascade: Option<usize>,
        pipeline: impl Fn(&Pipelines) -> &RenderPipeline,
    ) {
        let (Some(look), Some(places)) = (&self.look, &self.places) else {
            return;
        };
        if !self
            .drawn
            .iter()
            .any(|i| self.things[*i].as_ref().is_some_and(|t| t.over == over))
        {
            return;
        }
        pass.set_pipeline(pipeline(look));
        pass.set_vertex_buffer(1, places.slice(..));
        for (n, i) in self.drawn.iter().enumerate() {
            let Some(thing) = self.things[*i].as_ref().filter(|t| t.over == over) else {
                continue;
            };
            if !cascade.map_or(thing.eye, |k| thing.shadow[k]) {
                continue;
            }
            let shape = self.shapes[thing.shape].as_ref().expect(KNOWN);
            pass.set_bind_group(1, &thing.group, &[]);
            if let Some((corners, indices, count)) = shape.soft.as_ref().filter(|_| thing.soft) {
                // Rubber has no glass.
                if !glass {
                    pass.set_vertex_buffer(0, corners.slice(..));
                    pass.set_index_buffer(indices.slice(..), IndexFormat::Uint32);
                    pass.draw_indexed(0..*count, 0, n as u32..n as u32 + 1);
                }
                continue;
            }
            pass.set_vertex_buffer(0, shape.corners.slice(..));
            pass.set_index_buffer(shape.indices.slice(..), IndexFormat::Uint32);
            let part = match (over, glass) {
                (false, _) => 0..shape.count,
                (true, false) => 0..shape.glass,
                (true, true) => shape.glass..shape.count,
            };
            if !part.is_empty() {
                pass.draw_indexed(part, 0, n as u32..n as u32 + 1);
            }
        }
    }
}

/// The same surface in smaller triangles outside of the rim. An edge is cut by its length
/// alone, so two that share one cut it at the same place.
fn refined(corners: &[Corner], indices: &[u32]) -> (Vec<Corner>, Vec<u32>) {
    let [longest, rim] = SOFT;
    let (mut corners, mut indices) = (corners.to_vec(), indices.to_vec());
    let place = |c: &Corner| Vec3::from(c.position);
    let mut homes = HashMap::new();
    loop {
        let mut middles: HashMap<[u32; 2], u32> = HashMap::new();
        let mut next = Vec::with_capacity(indices.len());
        for &t in indices.as_chunks::<3>().0 {
            let mut cut = |k: usize| {
                let (i, j) = (t[k], t[(k + 1) % 3]);
                let [a, b] = [i, j].map(|i| corners[i as usize]);
                let (from, to) = (place(&a), place(&b));
                let outside = |p: Vec3| p.y.hypot(p.z) > rim;
                if from.distance(to) <= longest || !(outside(from) || outside(to)) {
                    return None;
                }
                Some(*middles.entry([i.min(j), i.max(j)]).or_insert_with(|| {
                    let mean = |a: [f32; 3], b: [f32; 3]| 0.5 * (Vec3::from(a) + Vec3::from(b));
                    let uv = [0, 1].map(|k| 0.5 * (a.uv[k] + b.uv[k]));
                    let at = mean(a.position, b.position);
                    let key = at.to_array().map(|v| (f64::from(v) * 1e5).round() as i64);
                    corners.push(Corner {
                        position: at.to_array(),
                        normal: mean(a.normal, b.normal).normalize_or_zero().to_array(),
                        lift: mean(a.lift, b.lift).normalize_or_zero().to_array(),
                        uv,
                        home: *homes.entry(key).or_insert(uv),
                        contact: a.contact,
                    });
                    corners.len() as u32 - 1
                }))
            };
            let [a, b, c] = t;
            match [cut(0), cut(1), cut(2)] {
                [None, None, None] => next.extend(t),
                [Some(x), None, None] => next.extend([a, x, c, x, b, c]),
                [None, Some(y), None] => next.extend([b, y, a, y, c, a]),
                [None, None, Some(z)] => next.extend([c, z, b, z, a, b]),
                [Some(x), Some(y), None] => next.extend([x, b, y, a, x, y, a, y, c]),
                [None, Some(y), Some(z)] => next.extend([y, c, z, b, y, z, b, z, a]),
                [Some(x), None, Some(z)] => next.extend([z, a, x, c, z, x, c, x, b]),
                [Some(x), Some(y), Some(z)] => {
                    next.extend([a, x, z, x, b, y, z, y, c, x, y, z]);
                }
            }
        }
        indices = next;
        if middles.is_empty() {
            return (corners, indices);
        }
    }
}

/// Pack one [`SpotVisual`] into the three f16x4 texture layers.
pub(crate) fn visual_pixel(vis: SpotVisual) -> [Texel; LAYERS as usize] {
    let (stock, sear, deep, free) = match vis {
        SpotVisual::Empty => return [[half::f16::ZERO; 4]; LAYERS as usize],
        SpotVisual::ClearWater(water) => {
            let mut pixel = [[half::f16::ZERO; 4]; LAYERS as usize];
            pixel[0][1] = half::f16::from_f32(water);
            return pixel;
        }
        SpotVisual::Coated {
            stock,
            sear,
            deep,
            free,
        } => (stock, sear, deep, free),
    };
    let [minerals @ .., snow] = stock.hides();
    let soil: f32 = minerals.iter().sum();
    let cover = |depth: f32| {
        if depth <= 0. { 0. } else { -(-depth).exp_m1() }
    };
    let solid: f32 = stock.kg[..4].iter().sum();
    let water = stock.kg[Stuff::Water as usize] - free;
    let wet = (water / (0.3 * solid + 0.07 * stock.kg[Stuff::Snow as usize]).max(1e-6)).min(1.);
    let hidden = cover(soil);
    let share = hidden / soil.max(1e-9);
    let [g, s, d, m] = minerals.map(|v| v * share);
    [
        [deep, free, wet, cover(snow)],
        [g, s, d, m],
        [
            stock.kg[Stuff::Ice as usize],
            hidden,
            cover(stock.hides_soot()),
            sear,
        ],
    ]
    .map(|texel| texel.map(half::f16::from_f32))
}

impl Actors for Coats {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        if !kit.rays {
            for shape in self.shapes.iter_mut().flatten() {
                shape.caster = None;
            }
        }
        let device = &kit.gpu.device;
        self.blend.init(device);
        let occluders = format!("const OCCLUDERS={OCCLUDERS}u;");
        let code = [
            kit.prelude,
            &occluders,
            WheelPress::SHADER,
            RUBBER,
            oxel_ground_render::skin::WGSL,
            include_str!("coat/lift.wgsl"),
            include_str!("coat/coat.wgsl"),
        ]
        .join("\n");
        let module = checked(kit.gpu, "Coats", || Gpu::shader(device, "Coats", &[&code]))?;
        let binding = |binding| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::VERTEX | ShaderStages::COMPUTE,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        };
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Coat"),
            entries: &[
                BindGroupLayoutEntry {
                    binding: 0,
                    visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: true },
                        view_dimension: TextureViewDimension::D2Array,
                        multisampled: false,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 1,
                    visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
                    ty: BindingType::Sampler(SamplerBindingType::Filtering),
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 2,
                    visibility: ShaderStages::VERTEX_FRAGMENT | ShaderStages::COMPUTE,
                    ty: BindingType::Buffer {
                        ty: BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
                BindGroupLayoutEntry {
                    binding: 3,
                    visibility: ShaderStages::VERTEX,
                    ty: BindingType::Texture {
                        sample_type: TextureSampleType::Float { filterable: false },
                        view_dimension: TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                binding(4),
                binding(5),
            ],
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            label: Some("Coat"),
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let make = |label,
                    group,
                    vertex,
                    fragment: Option<&str>,
                    samples,
                    compare,
                    bias,
                    writes,
                    targets: &[Option<ColorTargetState>]| {
            Gpu::render_pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &[Some(group), Some(&layout)],
                        immediate_size: 0,
                    })),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        buffers: &[
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Corner>() as u64,
                                step_mode: VertexStepMode::Vertex,
                                attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x3,3=>Float32x2,4=>Float32x2,12=>Float32x3],
                            }),
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Place>() as u64,
                                step_mode: VertexStepMode::Instance,
                                attributes: &vertex_attr_array![5=>Float32x4,6=>Float32x3,7=>Float32x4,8=>Float32x4,9=>Uint32x4,10=>Uint32x4,11=>Float32x4],
                            }),
                        ],
                        compilation_options: Default::default(),
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(writes),
                        depth_compare: Some(compare),
                        stencil: Default::default(),
                        bias,
                    }),
                    multisample: MultisampleState {
                        count: samples,
                        ..Default::default()
                    },
                    fragment: fragment.map(|entry| FragmentState {
                        module: &module,
                        entry_point: Some(entry),
                        targets,
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let raised = DepthBiasState {
            constant: 2,
            slope_scale: 1.6,
            clamp: 0.,
        };
        // Nearer to the eye than what it lies on.
        let above = DepthBiasState {
            constant: 2,
            slope_scale: 1.,
            clamp: 0.,
        };
        // Keep the alpha channel of what lies underneath, since the sky-shelter pass reads
        // its light share there, and leave its depth alone so thin dust edges draw no lines.
        let over = BlendState {
            color: BlendState::PREMULTIPLIED_ALPHA_BLENDING.color,
            alpha: BlendComponent {
                src_factor: BlendFactor::Zero,
                dst_factor: BlendFactor::One,
                operation: BlendOperation::Add,
            },
        };
        let colour = |format, blend| {
            Some(ColorTargetState {
                format,
                blend,
                write_mask: ColorWrites::ALL,
            })
        };
        let mut layered = GBUFFER_TARGETS;
        // Blend colour only. A motion vector and the unknown sentinel must never mix.
        layered[0] = colour(HDR, Some(over));
        let film = layered.clone().map(|target| {
            target.map(|mut t| {
                if t.blend.is_none() {
                    t.write_mask = ColorWrites::empty();
                }
                t
            })
        });
        let [
            opaque,
            layer,
            glass,
            opaque_gbuffer,
            layer_gbuffer,
            film,
            glass_motion,
            shadow,
        ] = checked(kit.gpu, "Coats", || {
            let main = |label, samples, bias, writes, targets: &[Option<ColorTargetState>]| {
                let motion = targets.len() > 1;
                make(
                    label,
                    kit.scene,
                    if motion { "coat_motion_vs" } else { "coat_vs" },
                    Some(if motion { "coat_gbuffer_fs" } else { "coat_fs" }),
                    samples,
                    CompareFunction::GreaterEqual,
                    bias,
                    writes,
                    targets,
                )
            };
            [
                main(
                    "Coats",
                    SAMPLES,
                    DepthBiasState::default(),
                    true,
                    &[colour(HDR, None)],
                ),
                main(
                    "Coats over other things",
                    SAMPLES,
                    above,
                    false,
                    &[colour(HDR, Some(over))],
                ),
                make(
                    "Coats on glass",
                    kit.scene,
                    "coat_vs",
                    Some("coat_glass_fs"),
                    1,
                    CompareFunction::GreaterEqual,
                    above,
                    false,
                    &[colour(HDR, Some(oxel_ground_render::TRANSLUCENT))],
                ),
                main(
                    "Coats with motion",
                    1,
                    DepthBiasState::default(),
                    true,
                    &GBUFFER_TARGETS,
                ),
                main(
                    "Coats over other things with motion",
                    1,
                    above,
                    false,
                    &layered,
                ),
                make(
                    "Thin films keep the material and motion below",
                    kit.scene,
                    "coat_motion_vs",
                    Some("coat_film_fs"),
                    1,
                    CompareFunction::GreaterEqual,
                    above,
                    false,
                    &film,
                ),
                make(
                    "Motion of coats on glass",
                    kit.scene,
                    "coat_motion_vs",
                    Some("coat_motion_fs"),
                    1,
                    CompareFunction::GreaterEqual,
                    above,
                    false,
                    &[colour(MOTION, None)],
                ),
                make(
                    "Shadows of coats",
                    kit.cascade,
                    "coat_shadow",
                    None,
                    1,
                    CompareFunction::LessEqual,
                    raised,
                    true,
                    &[],
                ),
            ]
        })?;
        let lift = checked(kit.gpu, "Coat lift", || {
            kit.rays.then(|| rays::Lift::new(device, &layout))
        })?;
        for thing in self.things.iter_mut().flatten() {
            thing.group = None;
            thing.raised = None;
        }
        self.look = Some(Pipelines {
            opaque,
            layer,
            glass,
            opaque_gbuffer,
            layer_gbuffer,
            film,
            glass_motion,
            lift,
            shadow,
            layout,
            sampler,
            support: kit.support.clone(),
            empty: device.create_buffer(&BufferDescriptor {
                label: Some("Rigid coat"),
                size: size_of::<Anchor>() as u64,
                usage: BufferUsages::STORAGE,
                mapped_at_creation: false,
            }),
        });
        Ok(())
    }
    fn resolve(&mut self, cmd: &mut CommandEncoder, meter: &mut Meter) {
        self.blend.resolve(cmd, meter, &mut self.things);
    }
    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        self.upload(gpu);
        let Some(look) = &self.look else {
            return;
        };
        self.placed.clear();
        self.drawn.clear();
        // Several dirty pieces can share a pose. Send its two endpoints once,
        // including when a film draws the same pose for several pictures.
        let mut uploaded: Vec<&Arc<Buffer>> = Vec::new();
        let eye = View::new(&scene.lens.view_proj);
        for (i, thing) in self.things.iter_mut().enumerate() {
            let Some(thing) = thing else { continue };
            thing.eye = false;
            if thing.over && thing.shown.clean() {
                continue;
            }
            let Some((at, turn)) = thing.at else {
                continue;
            };
            let at = at.relative_to(scene.mesh.anchor);
            if !at.into_iter().all(|v| v.abs() < FAR) {
                continue;
            }
            let shape = self.shapes[thing.shape].as_ref().expect(KNOWN);
            if shape.anchors.is_some() && thing.skin.is_none() {
                continue;
            }
            thing.group.get_or_insert_with(|| {
                let maps = thing.maps.create_view(&Default::default());
                gpu.device.create_bind_group(&BindGroupDescriptor {
                    label: Some("Coat"),
                    layout: &look.layout,
                    entries: &[
                        BindGroupEntry {
                            binding: 0,
                            resource: BindingResource::TextureView(&maps),
                        },
                        BindGroupEntry {
                            binding: 1,
                            resource: BindingResource::Sampler(&look.sampler),
                        },
                        BindGroupEntry {
                            binding: 2,
                            resource: thing.paint.as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 3,
                            resource: BindingResource::TextureView(&look.support),
                        },
                        BindGroupEntry {
                            binding: 4,
                            resource: shape
                                .anchors
                                .as_ref()
                                .unwrap_or(&look.empty)
                                .as_entire_binding(),
                        },
                        BindGroupEntry {
                            binding: 5,
                            resource: thing
                                .skin
                                .as_ref()
                                .map_or(&look.empty, |s| &*s.joints)
                                .as_entire_binding(),
                        },
                    ],
                })
            });
            let (bounds, turn) = if let Some(skin) = &thing.skin {
                if !uploaded.iter().any(|b| Arc::ptr_eq(b, &skin.joints)) {
                    gpu.queue
                        .write_buffer(&skin.joints, 0, bytemuck::cast_slice(&skin.now.joints));
                    gpu.queue.write_buffer(
                        &skin.joints,
                        skin.joints.size() / 2,
                        bytemuck::cast_slice(&skin.before),
                    );
                    uploaded.push(&skin.joints);
                }
                (skin.now.bounds, Quat::IDENTITY)
            } else {
                (
                    shape.bounds,
                    Quat::from_array(turn.map(|v| v as f32)).normalize(),
                )
            };
            let offset = at.map(|v| v as f32);
            thing.bounds = bounds.placed(turn, offset.into());
            // coat_place samples a bilinear depth and biases overlays outwards.
            thing.bounds.radius += thing.lift + if thing.over { 0.001 } else { 0. };
            thing.eye = !scene.settings.culling.view || eye.sees(thing.bounds);
            thing.shadow = [true; 4];
            self.drawn.push(i);
            let mut place = Place {
                turn: turn.to_array(),
                offset,
                ..Place::zeroed()
            };
            let near = scene.lens.eye.distance(offset.into()) < SEEN;
            thing.soft = false;
            match thing.bend {
                Some(Support::Pickup(bend)) if near && shape.soft.is_some() => {
                    thing.soft = true;
                    place.planes = bend.planes;
                    place.pressed = [bend.pressed[0], bend.pressed[1], 1., bend.size];
                }
                Some(Support::Fleet(load)) => {
                    place.planes = bytemuck::cast([load, thing.last_load]);
                    place.pressed[2] = -1.;
                }
                _ => {}
            }
            if !scene.settings.cut
                && let Some((at, turn)) = thing.previous
            {
                place.prev_turn = if thing.skin.is_some() {
                    Quat::IDENTITY
                } else {
                    Quat::from_array(turn.map(|v| v as f32)).normalize()
                }
                .to_array();
                let [x, y, z] = at.relative_to(scene.mesh.anchor).map(|v| v as f32);
                place.prev_offset = [x, y, z, 1.];
            }
            self.placed.push(place);
        }
        if self.placed.is_empty() {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.placed);
        if self
            .places
            .as_ref()
            .is_none_or(|b| b.size() < bytes.len() as u64)
        {
            self.places = Some(gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Places of coated things"),
                size: (bytes.len() as u64).next_power_of_two().max(256),
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(places) = &self.places {
            gpu.queue.write_buffer(places, 0, bytes);
        }
    }
    fn cast(&mut self, gpu: &Gpu, cmd: &mut CommandEncoder, _: &Scene<'_>, casters: &mut Casters) {
        let Some(lift) = self.look.as_ref().and_then(|look| look.lift.as_ref()) else {
            return;
        };
        for (i, place) in self.drawn.iter().zip(&self.placed) {
            let Some(thing) = &mut self.things[*i] else {
                continue;
            };
            let shape = self.shapes[thing.shape].as_mut().expect(KNOWN);
            let turn = Quat::from_array(place.turn);
            let at = Affine3A::from_rotation_translation(turn, place.offset.into());
            if let Some(caster) = lift.caster(gpu, cmd, casters, shape, thing) {
                casters.place(caster, &at);
            }
        }
    }
    fn light(&mut self, _: &Gpu, scene: &Scene<'_>, maps: &[Mat4; 4]) {
        if !scene.settings.culling.view {
            return;
        }
        let views = maps.each_ref().map(View::new);
        let water = std::cell::LazyCell::new(|| scene.mesh.pieces.iter().any(|p| p.wet != 0));
        for &i in &self.drawn {
            let Some(t) = self.things[i].as_mut().filter(|t| !t.over) else {
                continue;
            };
            t.shadow = std::array::from_fn(|k| views[k].lit(t.bounds, *water));
        }
    }
    fn counts(&self) -> Visibility {
        let mut counts = Visibility::default();
        for &i in &self.drawn {
            let Some(t) = &self.things[i] else { continue };
            let shape = self.shapes[t.shape].as_ref().expect(KNOWN);
            let triangles = u64::from(shape.count / 3);
            let split = t.over && shape.glass > 0 && shape.glass < shape.count;
            counts.eye.record(t.eye, 1 + u64::from(split), triangles);
            if !t.over {
                for visible in t.shadow {
                    counts.shadow.record(visible, 1, triangles);
                }
            }
        }
        counts
    }
    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        self.draw(pass, false, false, Some(cascade), |look| &look.shadow);
    }
    fn opaque(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, false, false, None, |look| &look.opaque);
        self.draw(pass, true, false, None, |look| &look.layer);
    }
    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, false, false, None, |look| &look.opaque_gbuffer);
        self.draw(pass, true, false, None, |look| &look.layer_gbuffer);
        self.draw(pass, true, false, None, |look| &look.film);
    }
    fn selected(
        &self,
        pass: &mut RenderPass<'_>,
        draws: &mut oxel_ground_render::Indirect<'_>,
        gbuffer: bool,
    ) {
        // Blend an overlay once, after even a newly revealed base is present.
        if draws.late && gbuffer {
            self.draw(pass, true, false, None, |look| &look.film);
        }
        self.draw(pass, draws.late, false, None, |look| {
            match (draws.late, gbuffer) {
                (false, false) => &look.opaque,
                (true, false) => &look.layer,
                (false, true) => &look.opaque_gbuffer,
                (true, true) => &look.layer_gbuffer,
            }
        });
    }
    fn transparent(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, true, true, None, |look| &look.glass);
    }
    fn transparent_motion(&self, pass: &mut RenderPass<'_>) {
        self.draw(pass, true, true, None, |look| &look.glass_motion);
    }
    fn finish_picture(&mut self, encoder: &mut CommandEncoder) {
        for thing in self.things.iter_mut().flatten() {
            thing.previous = if thing.eye { thing.at } else { None };
            if let Some(skin) = &mut thing.skin {
                skin.before = skin.now.joints.clone();
            }
            if let Some(Support::Fleet(load)) = thing.bend {
                thing.last_load = load;
            }
            if thing.eye && std::mem::take(&mut thing.changed) {
                let maps = &thing.maps;
                encoder.copy_texture_to_texture(
                    maps.as_image_copy(),
                    TexelCopyTextureInfo {
                        origin: Origin3d {
                            x: 0,
                            y: 0,
                            z: LAYERS,
                        },
                        ..maps.as_image_copy()
                    },
                    Extent3d {
                        depth_or_array_layers: 1,
                        ..maps.size()
                    },
                );
            }
        }
    }
}
