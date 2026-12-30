//! A whole planet behind the ground of the mesh. Its land is drawn in square
//! patches of a cube around it, finer where they are nearer. Threads of their
//! own make them from whatever a [`Skin`] knows, and the picture shows coarser
//! ones until they come.
mod patch;

use crate::{Gpu, camera::Lens, daylight::Conditions, frame::Frame, gpu::*};
use bytemuck::{Pod, Zeroable};
use glam::{DQuat, DVec3, Vec4};
use oxel_ground::Location;
use patch::{INDICES, Key, Patch, VERTICES, Vertex};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, mpsc},
};
use wgpu::*;

/// What a planet looks like from afar, in its own axes. Threads ask for many
/// places at once.
pub trait Skin: Send + Sync {
    /// Metres from the middle to the sea.
    fn radius(&self) -> f64;
    /// The point so many metres over the sea where `up` is the way up.
    fn point(&self, up: DVec3, height: f64) -> DVec3;
    /// Waves of the land shorter than `detail` metres may be left out.
    fn look(&self, up: DVec3, detail: f64) -> Look;
    /// Counts up whenever it looks different from before.
    fn turned(&self) -> u64 {
        0
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Look {
    /// Metres over the sea, of the water where there is some.
    pub height: f64,
    /// Share of the light that it sends back, linear.
    pub colour: [f32; 3],
    /// Metres of water there, and below zero how high dry land is over it.
    pub depth: f64,
}

/// Where the planet lies in the picture. Axes of the picture are those of the
/// mesh, with +Y straight up at its anchor.
#[derive(Clone, Copy)]
pub struct Globe<'a> {
    pub skin: &'a Arc<dyn Skin>,
    /// Its middle, metres from the anchor of the mesh.
    pub middle: DVec3,
    /// Turns its own axes into those of the picture.
    pub turn: DQuat,
    /// Of the ball that fits best to the sea below the eye, m, and how high the
    /// eye is over that.
    pub radius: f64,
    pub height: f64,
    /// And how high over the land, m. Close to that the mesh is the ground.
    pub over: f64,
    /// Towards the sun, or it stands where it does for the ground.
    pub sun: Option<DVec3>,
    /// Turns axes of the picture into those of the stars.
    pub stars: DQuat,
    /// Draw nothing before every patch is as fine as it should be. For pictures
    /// that have to be the same each time.
    pub wait: bool,
    /// Seconds of whoever looks on, also while the world stands still.
    pub now: f64,
}

/// Metres of the eye over the land between which this takes over from the flat
/// daylight of the ground, and between which it covers the mesh. Above the last
/// one nobody has to draw a mesh.
const RISES: [f64; 2] = [800., 6000.];
const COVERS: [f64; 2] = [2500., 4200.];
pub const MESH_ENDS: f64 = 4500.;
/// Between these it takes the rim of the mesh, whose grain would end in a line.
const RIMS: [f64; 2] = [800., 1600.];
/// Share of the half width of the mesh beyond which that begins, see `globe_over_vs`.
const RIM: f64 = 0.7;

/// Seconds in which a patch goes from what its parent shows to what it knows itself.
const SHARPENS: f64 = 0.4;
/// So many times faster at most, where many levels are to come.
const HURRIES: f64 = 4.;
/// Longest step of all this, s, so that also a slow picture shows some of the way.
const LONGEST: f64 = 0.05;
/// Seconds in which a mesh that comes late takes the place of the planet.
const ARRIVES: f64 = 0.8;
/// An eye that moved by this share of its height between two pictures is somewhere else,
/// and nothing has to go over into anything.
const LEAPS: f64 = 0.3;

/// Pixels that one square of a patch is wide where it is finest. A large screen gets
/// wider ones, as wide as it takes for all patches to find room.
const PIXELS: f64 = 5.5;
/// Patches in the memory of the graphics card, 38 kB each.
const ROOM: usize = 2400;
/// Of its best fineness, after a look that wanted so many patches with this much of it.
/// Without it the threads would make patches for ever that find no place.
fn finer(fine: f64, wanted: usize) -> f64 {
    match wanted {
        ..1800 => (1.01 * fine).min(1.),
        1800..=ROOM => fine,
        _ => 0.98 * fine,
    }
}
/// Patches that go there in one frame.
const LOADS: usize = 48;

fn ease(x: f64, [low, high]: [f64; 2]) -> f64 {
    let t = ((x - low) / (high - low)).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Globe<'_> {
    /// Its share in the light of the picture.
    pub(crate) fn share(&self) -> f64 {
        ease(self.over, RISES)
    }
    /// The sun as it shines where the eye is.
    pub(crate) fn light(&self, mut light: Conditions) -> Conditions {
        let share = self.share() as f32;
        if share > 0. {
            // Not the light that throws shadows: that never goes below the horizon.
            let sun = self.sun.unwrap_or_else(|| light.solar.as_dvec3());
            light.sun = light.sun.lerp(sun.as_vec3(), share).normalize();
            light.solar = light.sun;
            // The land in the mesh keeps the sun that it has.
            let height = (self.height - MESH_ENDS).max(0.);
            let beam = crate::column::beam(self.radius, height, sun.y);
            light.direct = light.direct.lerp(beam.as_vec3(), share);
        }
        light
    }
    pub(crate) fn describe(&self, frame: &mut Frame, mesh: Hole) {
        frame.globe = Vec4::new(
            self.radius as f32,
            self.height as f32,
            0.,
            self.share() as f32,
        );
        frame.planet = Vec4::from_array(self.turn.as_quat().to_array());
        frame.stars = Vec4::from_array(self.stars.as_quat().to_array());
        let [x, z, half] = mesh.0;
        frame.hole = Vec4::new(x, z, half, self.over as f32);
    }
}

/// Middle and half the width of the square that the mesh covers, in its own
/// metres. Zero without any mesh.
#[derive(Clone, Copy, Default)]
pub(crate) struct Hole(pub [f32; 3]);

/// Where a patch lies in the picture.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Pod, Zeroable)]
struct Place {
    /// Its middle, and how far away it is the coarser one.
    at: [f32; 4],
    /// Share of its own detail that it shows, and what it covers of the mesh: of all, and
    /// of its rim.
    fade: [f32; 3],
}

/// Most places have no planet. Keep the module for that first trip instead of
/// compiling six atmosphere and land variants for every map. Offline renders
/// prepare them up front, so validating a style still visits all entry points.
pub(crate) enum Distant {
    Unseen(ShaderModule),
    Preparing(Option<std::thread::JoinHandle<Pipelines>>),
    Ready(Box<Pipelines>),
}

impl Distant {
    pub fn new(gpu: &Gpu, module: &ShaderModule, scene: &BindGroupLayout) -> Self {
        if gpu.window {
            Self::Unseen(module.clone())
        } else {
            Self::Ready(Box::new(Pipelines::new(&gpu.device, module, scene)))
        }
    }

    pub fn visit(&mut self, gpu: &Gpu, scene: &BindGroupLayout, wait: bool) {
        if let Self::Unseen(module) = self {
            let (module, scene, gpu) = (module.clone(), scene.clone(), gpu.beside());
            gpu.compiling.expect(1);
            *self = Self::Preparing(Some(
                std::thread::Builder::new()
                    .name("planet shaders".into())
                    .stack_size(8 << 20)
                    .spawn(move || {
                        gpu.compiling
                            .one(|| Pipelines::new(&gpu.device, &module, &scene))
                    })
                    .expect("the system refused a thread"),
            ));
        }
        if let Self::Preparing(slot) = self
            && let Some(job) = slot.take_if(|job| wait || job.is_finished())
        {
            *self = Self::Ready(Box::new(
                job.join().unwrap_or_else(|p| std::panic::resume_unwind(p)),
            ));
        }
    }

    pub fn get(&self) -> Option<&Pipelines> {
        match self {
            Self::Ready(pipelines) => Some(pipelines),
            _ => None,
        }
    }
}

pub(crate) struct Pipelines {
    land: RenderPipeline,
    land_gbuf: RenderPipeline,
    /// The same with a hole where the mesh is.
    cut: RenderPipeline,
    cut_gbuf: RenderPipeline,
    over: RenderPipeline,
    over_depth: RenderPipeline,
}
impl Pipelines {
    pub fn new(device: &Device, module: &ShaderModule, scene: &BindGroupLayout) -> Self {
        const POST: [VertexAttribute; 5] =
            vertex_attr_array![0=>Float32x4,1=>Snorm8x4,2=>Snorm8x4,3=>Unorm8x4,4=>Unorm8x4];
        const PLACE: [VertexAttribute; 2] = vertex_attr_array![5=>Float32x4,7=>Float32x3];
        const PREV_PLACE: [VertexAttribute; 2] = vertex_attr_array![6=>Float32x4,8=>Float32x3];
        let buffers = [
            Some(VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: VertexStepMode::Vertex,
                attributes: &POST,
            }),
            Some(VertexBufferLayout {
                array_stride: size_of::<Place>() as u64,
                step_mode: VertexStepMode::Instance,
                attributes: &PLACE,
            }),
        ];
        let gbuf_buffers = [
            buffers[0].clone(),
            buffers[1].clone(),
            Some(VertexBufferLayout {
                array_stride: size_of::<Place>() as u64,
                step_mode: VertexStepMode::Instance,
                attributes: &PREV_PLACE,
            }),
        ];
        let land = Pipeline {
            label: "Planet",
            shader: module,
            layouts: &[Some(scene)],
            buffers: &buffers,
            vertex: "globe_vs",
            fragment: Some("globe_fs"),
            format: HDR,
            depth: Some(CompareFunction::GreaterEqual),
            blend: None,
            cull: Some(Face::Back),
            samples: SAMPLES,
        };
        let land_gbuf = Pipeline {
            label: "Planet (G-buffer)",
            buffers: &gbuf_buffers,
            vertex: "globe_gbuf_vs",
            fragment: Some("globe_gbuf_fs"),
            samples: 1,
            ..land
        };
        let keep = BlendComponent {
            src_factor: BlendFactor::Zero,
            dst_factor: BlendFactor::One,
            operation: BlendOperation::Add,
        };
        let over = Pipeline {
            label: "Planet over the mesh",
            vertex: "globe_over_vs",
            fragment: Some("globe_over_fs"),
            blend: Some(BlendState {
                color: BlendComponent {
                    src_factor: BlendFactor::SrcAlpha,
                    dst_factor: BlendFactor::OneMinusSrcAlpha,
                    operation: BlendOperation::Add,
                },
                alpha: keep,
            }),
            samples: 1,
            ..land
        };
        // Leaves the picture as it is, and only says what is nearest.
        let over_depth = Pipeline {
            label: "Planet over the mesh (depth)",
            fragment: Some("globe_over_depth_fs"),
            blend: None,
            ..over
        };
        let targets = [
            (HDR, None),
            (MOTION, None),
            (GBUFFER, None),
            (GBUFFER, None),
            (MIRROR, None),
        ];
        let cut = Pipeline {
            label: "Planet around the mesh",
            fragment: Some("globe_cut_fs"),
            ..land
        };
        let cut_gbuf = Pipeline {
            label: "Planet around the mesh (G-buffer)",
            fragment: Some("globe_cut_gbuf_fs"),
            ..land_gbuf
        };
        Self {
            land: land.create(device),
            land_gbuf: land_gbuf.create_for(device, &targets),
            cut: cut.create(device),
            cut_gbuf: cut_gbuf.create_for(device, &targets),
            over: over.create(device),
            over_depth: over_depth.create_for(
                device,
                &[(
                    HDR,
                    Some(BlendState {
                        color: keep,
                        alpha: keep,
                    }),
                )],
            ),
        }
    }
}

/// What the threads work on: the patches that the last frame missed, the most
/// urgent one last.
#[derive(Default)]
struct Wishes {
    /// Of which planet, and where its patches go. Each planet has a way of its own, so
    /// that a late patch of the last one does not come to the next.
    from: Option<(Arc<dyn Skin>, mpsc::Sender<Made>)>,
    keys: Vec<Key>,
    /// The renderer is gone.
    over: bool,
}
type Desk = (Mutex<Wishes>, Condvar);
/// The last is [`Skin::turned`] as it was before somebody looked.
type Made = (Key, Patch, u64);

fn work(desk: &Desk) {
    loop {
        let ((skin, out), key) = {
            let mut wishes = desk.0.lock().expect("no thread fails with the list");
            loop {
                if wishes.over {
                    return;
                }
                if let Some(from) = wishes.from.clone()
                    && let Some(key) = wishes.keys.pop()
                {
                    break (from, key);
                }
                wishes = desk.1.wait(wishes).expect("no thread fails with the list");
            }
        };
        // Nobody waits for it any more if there is another planet by now.
        let turned = skin.turned();
        let _ = out.send((key, Patch::new(&*skin, key), turned));
    }
}

/// A patch in the memory of the graphics card.
struct Loaded {
    slot: usize,
    /// Which [`Skin::turned`] it shows.
    turned: u64,
    middle: DVec3,
    /// Of a ball around it, m.
    reach: f64,
    /// The last look that wanted it.
    seen: u64,
    /// The last look that had it or its children in the picture.
    shown: u64,
    /// How far its children have come from what it shows to what they know, 0 to 1.
    /// Above 0 they are drawn in its place.
    open: f64,
    /// They were so far away that they showed no more than it does.
    same: bool,
    /// Where it was drawn last, and in which picture.
    place: Place,
    placed: u64,
}

/// What [`Planet::choose`] has yet to look at.
#[derive(Clone, Copy)]
struct Open {
    key: Key,
    /// Share of its own detail that it may show. `None` is not in the picture, but
    /// will be soon.
    own: Option<f64>,
}

pub(crate) struct Planet {
    desk: Arc<Desk>,
    ready: mpsc::Receiver<Made>,
    skin: Option<Arc<dyn Skin>>,
    loaded: HashMap<Key, Loaded>,
    /// Asked for, and not back yet.
    asked: HashSet<Key>,
    free: Vec<usize>,
    vertices: Option<Buffer>,
    indices: Stream,
    places: Stream,
    prev_places: Stream,
    /// What stands in those two, and what goes there next.
    written: [Vec<Place>; 2],
    next: Vec<Place>,
    before: Vec<Place>,
    /// The planet of the last picture, if there was one.
    last: Option<Last>,
    /// Pictures so far.
    pictures: u64,
    /// Slots to draw, those of them that reach under the mesh, and those that lie over it.
    draws: Vec<u32>,
    cuts: Vec<u32>,
    over: Vec<u32>,
    /// Patches in the picture, with the share of their own detail.
    drawn: Vec<(Key, f64)>,
    open: Vec<Open>,
    /// How the planet looks now, see [`Skin::turned`].
    turned: u64,
    /// Those that are not there or show how it looked before, and how far away they are, m.
    missing: Vec<(Key, f64)>,
    /// How often [`Self::choose`] has looked, and how fine it wants the patches.
    looks: u64,
    fine: f64,
    /// How far the mesh has come, 0 to 1, and its middle, for one that comes late.
    laid: f64,
    mesh: Option<Location>,
}
/// How the planet lay in the last picture.
#[derive(Clone, Copy)]
struct Last {
    anchor: Location,
    middle: DVec3,
    turn: DQuat,
    /// The eye in axes of the planet, m from its middle.
    eye: DVec3,
    now: f64,
}

impl Drop for Planet {
    fn drop(&mut self) {
        if let Ok(mut wishes) = self.desk.0.lock() {
            wishes.over = true;
        }
        self.desk.1.notify_all();
    }
}

/// Planes of the view, pointing inwards, in metres from the anchor.
fn planes(lens: &Lens) -> [Vec4; 5] {
    let m = lens.view_proj;
    let [x, y, w] = [m.row(0), m.row(1), m.row(3)];
    [w + x, w - x, w + y, w - y, w].map(|p| p / p.truncate().length())
}

impl Planet {
    pub fn new(device: &Device) -> Self {
        let desk = Arc::<Desk>::default();
        let (_, ready) = mpsc::channel();
        // A quarter of the machine, so that the world goes on.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(4));
        for i in 0..threads {
            let desk = desk.clone();
            std::thread::Builder::new()
                .name(format!("planet {i}"))
                .spawn(move || work(&desk))
                .expect("a thread");
        }
        Self {
            desk,
            ready,
            skin: None,
            loaded: HashMap::new(),
            asked: HashSet::new(),
            free: (0..ROOM).rev().collect(),
            vertices: None,
            indices: Stream::new(device, "Planet squares", BufferUsages::INDEX),
            places: Stream::new(device, "Planet patches", BufferUsages::VERTEX),
            prev_places: Stream::new(device, "Previous planet patches", BufferUsages::VERTEX),
            written: [vec![], vec![]],
            next: vec![],
            before: vec![],
            last: None,
            pictures: 0,
            draws: vec![],
            cuts: vec![],
            over: vec![],
            drawn: vec![],
            open: vec![],
            turned: 0,
            missing: vec![],
            looks: 0,
            fine: 1.,
            laid: 0.,
            mesh: None,
        }
    }
    pub fn reset(&mut self) {
        self.last = None;
    }

    fn load(&mut self, gpu: &Gpu, (key, patch, turned): Made) {
        self.asked.remove(&key);
        if let Some(l) = self.loaded.get_mut(&key) {
            if l.turned != turned
                && let Some(vertices) = &self.vertices
            {
                // It takes the place of the one before, which was drawn until now.
                fill(gpu, vertices, l.slot, &patch);
                (l.turned, l.middle, l.reach) = (turned, patch.middle, patch.reach);
            }
            return;
        }
        if self.free.is_empty() {
            // Whatever nobody has seen for longest makes room.
            let mut old: Vec<_> = self
                .loaded
                .iter()
                .filter(|(_, l)| l.seen < self.looks)
                .map(|(k, l)| (l.seen, *k))
                .collect();
            old.sort_unstable();
            for (_, k) in old.into_iter().take(ROOM / 8) {
                self.free.extend(self.loaded.remove(&k).map(|l| l.slot));
            }
        }
        let Some(slot) = self.free.pop() else { return };
        let vertices = self.vertices.get_or_insert_with(|| {
            self.indices
                .write(gpu, bytemuck::cast_slice(&patch::indices()));
            gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Planet"),
                size: (ROOM * VERTICES * size_of::<Vertex>()) as u64,
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        });
        fill(gpu, vertices, slot, &patch);
        self.loaded.insert(
            key,
            Loaded {
                slot,
                turned,
                middle: patch.middle,
                reach: patch.reach,
                seen: self.looks,
                shown: 0,
                open: 0.,
                same: false,
                place: Place::default(),
                placed: 0,
            },
        );
    }

    /// Choose what to draw, and ask for what is missing.
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        globe: Option<&Globe<'_>>,
        lens: &Lens,
        mesh: Hole,
        wants_targets: bool,
    ) {
        self.draws.clear();
        self.cuts.clear();
        self.over.clear();
        let Some(globe) = globe else {
            self.last = None;
            return;
        };
        if self
            .skin
            .as_ref()
            .is_none_or(|s| !Arc::ptr_eq(s, globe.skin))
        {
            // Another planet, or the same one with another face.
            self.skin = Some(globe.skin.clone());
            self.free = (0..ROOM).rev().collect();
            self.loaded.clear();
            self.last = None;
            let (send, ready) = mpsc::channel();
            self.ready = ready;
            *self.desk.0.lock().expect("no thread fails with the list") = Wishes {
                from: Some((globe.skin.clone(), send)),
                ..Wishes::default()
            };
            self.asked.clear();
        }
        let eye = globe.turn.inverse() * (lens.eye.as_dvec3() - globe.middle);
        // Seconds since the last picture, unless that was of somewhere else.
        let passed = self
            .last
            .filter(|l| !globe.wait && l.eye.distance(eye) < LEAPS * globe.over.max(100.))
            .map(|l| (globe.now - l.now).clamp(0., LONGEST));
        let covers = self.covers(globe, lens, mesh, passed);
        let wanted = loop {
            for _ in 0..if globe.wait { usize::MAX } else { LOADS } {
                let Ok(made) = self.ready.try_recv() else {
                    break;
                };
                self.load(gpu, made);
            }
            // Somebody may turn it while this waits.
            self.turned = globe.skin.turned();
            self.choose(globe, lens, mesh, covers, passed);
            let new = |m: &&(Key, f64)| !self.loaded.contains_key(&m.0);
            let wanted = self.missing.iter().filter(new).count()
                + self
                    .loaded
                    .values()
                    .filter(|l| l.seen == self.looks)
                    .count();
            if globe.wait && wanted > ROOM {
                self.fine = finer(self.fine, wanted);
                continue;
            }
            let done = self.missing.is_empty();
            self.ask();
            if done || !globe.wait {
                break wanted;
            }
            if let Ok(made) = self.ready.recv() {
                self.load(gpu, made);
            }
        };
        self.put(gpu, globe, lens, covers, wants_targets);
        self.last = Some(Last {
            anchor: lens.anchor,
            middle: globe.middle,
            turn: globe.turn,
            eye,
            now: globe.now,
        });
        self.fine = finer(self.fine, wanted);
    }
    /// How much of the mesh the planet covers now: of all of it, and of its rim.
    /// `passed` is as in [`Self::choose`].
    fn covers(
        &mut self,
        globe: &Globe<'_>,
        lens: &Lens,
        mesh: Hole,
        passed: Option<f64>,
    ) -> [f64; 2] {
        let [x, z, half] = mesh.0.map(f64::from);
        if half <= 0. {
            (self.laid, self.mesh) = (0., None);
            return [0.; 2];
        }
        let middle = lens.anchor.translated([x, 0., z]);
        let other = self.mesh.replace(middle).is_none_or(|last| {
            let [x, _, z] = middle.relative_to(last);
            x.hypot(z) > half
        });
        self.laid = match passed {
            None => 1.,
            Some(_) if other => 0.,
            Some(dt) => (self.laid + dt / ARRIVES).min(1.),
        };
        [
            ease(globe.over, COVERS).max(1. - ease(self.laid, [0., 1.])),
            ease(globe.over, RIMS),
        ]
    }
    /// Tells the threads what is missing.
    fn ask(&mut self) {
        if self.missing.is_empty() && self.asked.is_empty() {
            return;
        }
        // Coarse ones first, and of those the near ones.
        self.missing
            .sort_unstable_by(|a, b| b.0.level.cmp(&a.0.level).then(b.1.total_cmp(&a.1)));
        let mut wishes = self.desk.0.lock().expect("no thread fails with the list");
        // Those that a thread works on now stay asked for.
        for key in wishes.keys.drain(..) {
            self.asked.remove(&key);
        }
        for &(key, _) in &self.missing {
            if self.asked.insert(key) {
                wishes.keys.push(key);
            }
        }
        if !wishes.keys.is_empty() {
            self.desk.1.notify_all();
        }
    }
    /// Tells the graphics card where the patches lie.
    fn put(
        &mut self,
        gpu: &Gpu,
        globe: &Globe<'_>,
        lens: &Lens,
        covers: [f64; 2],
        wants_targets: bool,
    ) {
        self.pictures += 1;
        let last = self.last.filter(|_| wants_targets);
        let [cover, rim] = covers.map(|c| c as f32);
        self.next.clear();
        self.next.resize(ROOM, Place::default());
        // The same for where they were in the last picture. One that was not there has no
        // place.
        self.before.clear();
        self.before.resize(ROOM, Place::default());
        for (key, own) in &self.drawn {
            let l = self.loaded.get_mut(key).expect("it is drawn");
            let at = (globe.middle + globe.turn * l.middle).as_vec3();
            // The coarser patch takes over at twice the distance of the finer one.
            let end = (2. * self.fine * reach(globe, lens, *key)) as f32;
            if let Some(last) = last
                && l.placed + 1 == self.pictures
            {
                let shift = DVec3::from_array(last.anchor.relative_to(lens.anchor));
                let at = (last.middle + shift + last.turn * l.middle).as_vec3();
                self.before[l.slot] = Place {
                    at: at.extend(l.place.at[3]).to_array(),
                    ..l.place
                };
            }
            l.place = Place {
                at: at.extend(end).to_array(),
                fade: [*own as f32, cover, rim],
            };
            l.placed = self.pictures;
            self.next[l.slot] = l.place;
        }
        if self.next != self.written[0] {
            self.places.write(gpu, bytemuck::cast_slice(&self.next));
            std::mem::swap(&mut self.next, &mut self.written[0]);
        }
        if wants_targets && self.before != self.written[1] {
            self.prev_places
                .write(gpu, bytemuck::cast_slice(&self.before));
            std::mem::swap(&mut self.before, &mut self.written[1]);
        }
    }
    /// Walks down from the six faces, and leaves in `missing` what is not there. That is
    /// the whole way down to the finest patch, so that all of it comes at once.
    /// `passed` are the seconds since the last picture, or `None` if this one has nothing
    /// to do with that.
    fn choose(
        &mut self,
        globe: &Globe<'_>,
        lens: &Lens,
        mesh: Hole,
        [cover, rim]: [f64; 2],
        passed: Option<f64>,
    ) {
        self.draws.clear();
        self.cuts.clear();
        self.over.clear();
        self.drawn.clear();
        self.missing.clear();
        self.looks += 1;
        let planes = planes(lens);
        let eye = lens.eye.as_dvec3();
        let radius = globe.skin.radius();
        let up = (eye - globe.middle).normalize();
        // How far one can see over the edge of the ball, to mountains of 9 km.
        let sees =
            (radius / (radius + globe.height.max(10.))).acos() + (radius / (radius + 9000.)).acos();
        let [x, z, half] = mesh.0.map(f64::from);
        // Of a patch that nobody has seen: it lies as high as the land below the eye.
        let land = globe.height - globe.over;
        self.open
            .extend(Key::faces().map(|key| Open { key, own: Some(1.) }));
        while let Some(Open { key, own }) = self.open.pop() {
            let here = self.loaded.get(&key);
            let (middle, size) = here.map_or_else(
                || (globe.skin.point(key.middle(), land), key.half(radius)),
                |l| (l.middle, l.reach),
            );
            let at = globe.middle + globe.turn * middle;
            let distance = (at.distance(eye) - size).max(0.);
            if here.is_none_or(|l| l.turned != self.turned) {
                self.missing.push((key, distance));
            }
            let out = planes
                .iter()
                .any(|p| p.truncate().dot(at.as_vec3()) + p.w < -(size as f32));
            let angle = up.angle_between(at - globe.middle) - (size / radius).min(1.6);
            let near = half > 0. && at.y.abs() < size + 1e5;
            // The mesh hides it, or lies over a part of it.
            let away = (at.x - x).abs().max((at.z - z).abs());
            let hidden = near && away + size < 0.85 * half;
            let covered = cover > 0. || rim > 0. && away + size > RIM * half;
            let skip = out || angle > sees || hidden && !covered;
            let wants = !skip
                && key.level < patch::FINEST
                && distance < self.fine * reach(globe, lens, key);
            let children = key.children();
            let all = here.is_some() && children.iter().all(|k| self.loaded.contains_key(k));
            let looks = self.looks;
            let shut = |l: &Loaded| l.open == 0. || l.shown + 1 != looks;
            let closed = children.iter().all(|k| self.loaded.get(k).is_none_or(shut));
            let mut opens = None;
            if let Some(here) = self.loaded.get_mut(&key) {
                here.seen = looks;
                if skip {
                    continue;
                }
                if let Some(own) = own {
                    let was = here.shown + 1 == looks;
                    let far = distance >= 0.95 * self.fine * reach(globe, lens, key);
                    here.open = match passed {
                        // It must be all there before its children take its place.
                        _ if own < 1. || !all => 0.,
                        Some(dt) if was => {
                            let levels = (self.fine * reach(globe, lens, key) / distance.max(1e-3))
                                .log2()
                                .clamp(1., HURRIES);
                            if wants {
                                (here.open + dt * levels / SHARPENS).min(1.)
                            } else if here.same && far || !closed {
                                // Nobody can tell them from it, or they go first.
                                if closed { 0. } else { here.open }
                            } else {
                                (here.open - dt / SHARPENS).max(0.)
                            }
                        }
                        // It was not in the picture, so nobody sees it change.
                        _ => f64::from(u8::from(wants)),
                    };
                    (here.shown, here.same) = (looks, far);
                    if here.open > 0. {
                        opens = Some(ease(here.open, [0., 1.]));
                    } else {
                        let slot = here.slot as u32;
                        self.drawn.push((key, own));
                        if near && away < half + size {
                            if !hidden {
                                self.cuts.push(slot);
                            }
                            if covered {
                                self.over.push(slot);
                            }
                        } else {
                            self.draws.push(slot);
                        }
                    }
                }
            } else if skip {
                continue;
            }
            if wants || opens.is_some() {
                self.open
                    .extend(children.map(|key| Open { key, own: opens }));
            }
        }
    }

    fn draw(&self, pass: &mut RenderPass<'_>, look: &RenderPipeline, slots: &[u32], gbuf: bool) {
        let Some(vertices) = self.vertices.as_ref().filter(|_| !slots.is_empty()) else {
            return;
        };
        pass.set_pipeline(look);
        pass.set_vertex_buffer(0, vertices.slice(..));
        pass.set_vertex_buffer(1, self.places.buffer.slice(..));
        if gbuf {
            pass.set_vertex_buffer(2, self.prev_places.buffer.slice(..));
        }
        pass.set_index_buffer(self.indices.buffer.slice(..), IndexFormat::Uint16);
        for &slot in slots {
            pass.draw_indexed(
                0..INDICES as u32,
                (slot as usize * VERTICES) as i32,
                slot..slot + 1,
            );
        }
    }
    pub fn land(&self, pass: &mut RenderPass<'_>, look: &Pipelines) {
        self.draw(pass, &look.cut, &self.cuts, false);
        self.draw(pass, &look.land, &self.draws, false);
    }
    pub fn land_gbuffer(&self, pass: &mut RenderPass<'_>, look: &Pipelines) {
        self.draw(pass, &look.cut_gbuf, &self.cuts, true);
        self.draw(pass, &look.land_gbuf, &self.draws, true);
    }
    /// Over the mesh and its water, while the eye rises.
    pub fn over(&self, pass: &mut RenderPass<'_>, look: &Pipelines) {
        // Its depth first, or a slope behind a ridge would shine through that.
        self.draw(pass, &look.over_depth, &self.over, false);
        self.draw(pass, &look.over, &self.over, false);
    }
}

/// Puts a patch into its place in the memory of the graphics card.
fn fill(gpu: &Gpu, vertices: &Buffer, slot: usize, patch: &Patch) {
    gpu.queue.write_buffer(
        vertices,
        (slot * VERTICES * size_of::<Vertex>()) as u64,
        bytemuck::cast_slice(&patch.vertices),
    );
}

/// Metres from the eye within which a patch is not fine enough, at best.
fn reach(globe: &Globe<'_>, lens: &Lens, key: Key) -> f64 {
    let square = key.square(globe.skin.radius());
    square / (PIXELS * f64::from(lens.pixel_at(1.)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Location;
    use wgpu::{BackendOptions, Backends, Instance, InstanceDescriptor, NoopBackendOptions};

    #[derive(Default)]
    struct Ball(std::sync::atomic::AtomicU64);
    impl Skin for Ball {
        fn turned(&self) -> u64 {
            self.0.load(std::sync::atomic::Ordering::Relaxed)
        }
        fn radius(&self) -> f64 {
            6.4e6
        }
        fn point(&self, up: DVec3, height: f64) -> DVec3 {
            up * (self.radius() + height)
        }
        fn look(&self, _: DVec3, _: f64) -> Look {
            Look {
                height: 0.,
                colour: [0.5; 3],
                depth: -1.,
            }
        }
    }

    /// A planet without a picture, and somebody who looks at it from above.
    struct Rig {
        gpu: Gpu,
        planet: Planet,
        skin: Arc<dyn Skin>,
        turn: DQuat,
        now: f64,
    }
    impl Rig {
        fn new() -> Self {
            let instance = Instance::new(InstanceDescriptor {
                backends: Backends::NOOP,
                backend_options: BackendOptions {
                    noop: NoopBackendOptions::enabled(),
                    ..Default::default()
                },
                ..InstanceDescriptor::new_without_display_handle()
            });
            let gpu = Gpu::new(&instance, None).unwrap();
            Self {
                planet: Planet::new(&gpu.device),
                gpu,
                skin: Arc::new(Ball::default()),
                turn: DQuat::IDENTITY,
                now: 0.,
            }
        }
        /// A picture from so high, 1/60 s after the last one.
        fn look(&mut self, height: f64, mesh: Hole, wait: bool) {
            self.now += 1. / 60.;
            let camera = crate::camera::Orbit {
                yaw: 0.,
                pitch: 0.6,
                range: height / 0.6f64.sin(),
                ..crate::camera::Orbit::default()
            };
            let globe = Globe {
                skin: &self.skin,
                middle: DVec3::NEG_Y * 6.4e6,
                turn: self.turn,
                radius: 6.4e6,
                height,
                over: height,
                sun: None,
                stars: DQuat::IDENTITY,
                wait,
                now: self.now,
            };
            let lens = camera.lens(Location::ZERO, [1280, 720], f64::NEG_INFINITY);
            self.planet
                .prepare(&self.gpu, Some(&globe), &lens, mesh, false);
        }
        fn drawn(&self) -> HashMap<Key, f64> {
            self.planet.drawn.iter().copied().collect()
        }
    }

    /// The threads learnt of a patch only when its parent was there, one level a round.
    #[test]
    fn the_whole_way_down_is_asked_for_at_once() {
        let mut rig = Rig::new();
        rig.look(3e5, Hole::default(), false);
        let missing = &rig.planet.missing;
        let finest = missing.iter().map(|m| m.0.level).max();
        rig.look(3e5, Hole::default(), true);
        let needs = rig.planet.drawn.iter().map(|d| d.0.level).max();
        assert!(
            needs >= Some(5) && finest >= needs,
            "{finest:?} of {needs:?}"
        );
    }

    /// The far land stayed as it was until somebody flew away and came back.
    #[test]
    fn another_look_takes_the_place_of_the_last_one() {
        let mut rig = Rig::new();
        let ball = Arc::new(Ball::default());
        rig.skin = ball.clone();
        rig.look(3e5, Hole::default(), true);
        let before = rig.drawn();
        ball.0.store(1, std::sync::atomic::Ordering::Relaxed);
        let old = |rig: &Rig| {
            let seen = |l: &&Loaded| l.seen == rig.planet.looks && l.turned == 0;
            rig.planet.loaded.values().filter(seen).count()
        };
        for _ in 0..500 {
            rig.look(3e5, Hole::default(), false);
            // Meanwhile the last one stays in the picture.
            assert_eq!(rig.drawn(), before);
            if old(&rig) == 0 {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        assert_eq!(old(&rig), 0);
        // And then it is quiet.
        rig.look(3e5, Hole::default(), false);
        assert!(rig.planet.missing.is_empty() && rig.planet.asked.is_empty());
    }

    /// Patches that came late showed all that they know at once, on the way down and on
    /// the way up.
    #[test]
    fn no_patch_takes_the_place_of_another_at_once() {
        let mut rig = Rig::new();
        // Coarse ones only, and then all others come late.
        rig.look(8e6, Hole::default(), true);
        let first = rig.drawn();
        let mut last = first.clone();
        let (mut came, mut went) = (0, 0);
        for k in 0..720 {
            // Down in a second, wait there, up again, and wait for the last ones to go.
            let way = (f64::from(k) / 60.).min((8. - f64::from(k) / 60.).clamp(0., 1.));
            let height = 8e6 * 1e-3_f64.powf(way.min(1.));
            rig.look(height, Hole::default(), false);
            std::thread::sleep(std::time::Duration::from_millis(2));
            let now = rig.drawn();
            for (key, own) in &now {
                for child in key.children() {
                    if let Some(own) = now.get(&child) {
                        panic!("{child:?} with {own} over its parent");
                    }
                    if let Some(own) = last.get(&child) {
                        let l = &rig.planet.loaded[key];
                        assert!(*own < 0.6 || l.same, "{child:?} went with {own}");
                        went += 1;
                    }
                }
                if last.contains_key(key) {
                    continue;
                }
                let parent = last.keys().find(|p| p.children().contains(key));
                if let Some(parent) = parent {
                    assert!(
                        *own < 0.6,
                        "{key:?} took the place of {parent:?} with {own}"
                    );
                    came += 1;
                }
            }
            last = now;
        }
        assert!(came > 100 && went > 20, "{came} came and {went} went");
        assert_eq!(last, first, "it is as it was");
    }

    /// The mesh ended in one picture. By then the planet has to cover all of it. One that
    /// comes late begins under the planet too.
    #[test]
    fn the_mesh_comes_and_goes_under_the_planet() {
        let mut rig = Rig::new();
        let mesh = Hole([0., 0., 2000.]);
        let cover = |rig: &Rig| {
            let place = |k: &Key| rig.planet.loaded[k].place.fade[1];
            rig.planet
                .drawn
                .iter()
                .map(|d| place(&d.0))
                .fold(0., f32::max)
        };
        rig.look(MESH_ENDS - 200., mesh, true);
        assert_eq!(cover(&rig), 1.);
        assert!(!rig.planet.over.is_empty());
        rig.look(1000., mesh, true);
        assert_eq!(cover(&rig), 0.);
        rig.look(1000., Hole::default(), false);
        let mut last = 1.;
        for k in 0..60 {
            rig.look(1000., mesh, false);
            let now = cover(&rig);
            assert!(k > 0 || now == 1., "it was there at once");
            assert!(last - now < 0.05, "from {last} to {now}");
            last = now;
        }
        assert_eq!(last, 0.);
        // Nothing of the planet is drawn where the mesh is, and something around it.
        assert!(!rig.planet.cuts.is_empty());
    }

    /// The first patches are so large that their middle lies far below the horizon, and
    /// they were drawn over the ground as if they were nowhere near it.
    #[test]
    fn a_coarse_patch_goes_under_the_mesh() {
        let mut rig = Rig::new();
        rig.turn = DQuat::from_rotation_z(0.6) * DQuat::from_rotation_x(0.5);
        rig.look(2e7, Hole::default(), true);
        rig.look(900., Hole([0., 0., 2000.]), false);
        let mut under = 0;
        for (key, _) in &rig.planet.drawn {
            let l = &rig.planet.loaded[key];
            let at = DVec3::NEG_Y * 6.4e6 + rig.turn * l.middle;
            if at.length() < 0.7 * l.reach {
                let slot = l.slot as u32;
                assert!(
                    !rig.planet.draws.contains(&slot),
                    "{key:?} lies over the mesh"
                );
                under += 1;
            }
        }
        assert!(under > 0);
    }

    /// A patch that a thread still worked on came to the next planet, and stayed there.
    #[test]
    fn a_late_patch_does_not_come_to_another_planet() {
        /// Waits before it answers, and lies at a radius of its own.
        struct Slow(f64);
        impl Skin for Slow {
            fn radius(&self) -> f64 {
                self.0
            }
            fn point(&self, up: DVec3, height: f64) -> DVec3 {
                up * (self.0 + height)
            }
            fn look(&self, up: DVec3, detail: f64) -> Look {
                std::thread::sleep(std::time::Duration::from_micros(20));
                Ball::default().look(up, detail)
            }
        }
        let mut rig = Rig::new();
        rig.skin = Arc::new(Slow(6.4e6));
        rig.look(3e5, Hole::default(), false);
        std::thread::sleep(std::time::Duration::from_millis(20));
        rig.skin = Arc::new(Slow(6.3e6));
        for _ in 0..100 {
            rig.look(3e5, Hole::default(), false);
            std::thread::sleep(std::time::Duration::from_millis(5));
        }
        assert!(!rig.planet.loaded.is_empty());
        for (key, l) in &rig.planet.loaded {
            let radius = l.middle.length();
            assert!((radius - 6.3e6).abs() < 1., "{key:?} at {radius} m");
        }
    }

    /// A frame that waits for all patches hung for ever where there was no room for them,
    /// and in a window the threads went on and on.
    #[test]
    fn a_large_screen_has_room_for_the_planet() {
        let instance = Instance::new(InstanceDescriptor {
            backends: Backends::NOOP,
            backend_options: BackendOptions {
                noop: NoopBackendOptions::enabled(),
                ..Default::default()
            },
            ..InstanceDescriptor::new_without_display_handle()
        });
        let gpu = Gpu::new(&instance, None).unwrap();
        let mut planet = Planet::new(&gpu.device);
        let skin: Arc<dyn Skin> = Arc::new(Ball::default());
        let height = 200.;
        let camera = crate::camera::Orbit {
            yaw: 0.,
            pitch: 0.3,
            range: height / 0.3f64.sin(),
            ..crate::camera::Orbit::default()
        };
        let globe = Globe {
            skin: &skin,
            middle: DVec3::NEG_Y * 6.4e6,
            turn: DQuat::IDENTITY,
            radius: 6.4e6,
            height,
            over: height,
            sun: None,
            stars: DQuat::IDENTITY,
            wait: true,
            now: 0.,
        };
        let mut look = |size| {
            let lens = camera.lens(Location::ZERO, size, f64::NEG_INFINITY);
            planet.prepare(&gpu, Some(&globe), &lens, Hole::default(), false);
            (planet.fine, planet.draws.len())
        };
        let (fine, some) = look([1280, 720]);
        assert_eq!(fine, 1.);
        // Four times as many patches as there is room for.
        let (fine, more) = look([10240, 2880]);
        assert!(
            (0.3..0.9).contains(&fine) && more > some && more < ROOM,
            "{fine} with {more} patches after {some}"
        );
        // They get finer again where it takes few.
        for _ in 0..200 {
            look([1280, 720]);
        }
        assert_eq!(look([1280, 720]), (1., some));
    }
}
