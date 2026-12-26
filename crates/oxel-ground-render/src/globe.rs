//! A whole planet behind the ground of the mesh. Its land is drawn in square
//! patches of a cube around it, finer where they are nearer. Threads of their
//! own make them from whatever a [`Skin`] knows, and the picture shows coarser
//! ones until they come.
mod patch;

use crate::{Gpu, camera::Lens, daylight::Conditions, frame::Frame, gpu::*};
use glam::{DQuat, DVec3, Vec4};
use oxel_ground::Location;
use patch::{INDICES, Key, Patch, VERTICES, Vertex};
use std::{
    collections::{HashMap, HashSet},
    sync::{Arc, Condvar, Mutex, Weak, mpsc},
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
}

/// Metres of the eye over the land between which this takes over from the flat
/// daylight of the ground, and between which it covers the mesh. Above the last
/// one nobody has to draw a mesh.
const RISES: [f64; 2] = [800., 6000.];
const COVERS: [f64; 2] = [2500., 4500.];
pub const MESH_ENDS: f64 = COVERS[1];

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
    fn share(&self) -> f64 {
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
        frame.hole = Vec4::new(x, z, half, ease(self.over, COVERS) as f32);
    }
}

/// Middle and half the width of the square that the mesh covers, in its own
/// metres. Zero without any mesh.
#[derive(Clone, Copy, Default)]
pub(crate) struct Hole(pub [f32; 3]);

pub(crate) struct Pipelines {
    land: RenderPipeline,
    land_gbuf: RenderPipeline,
    over: RenderPipeline,
}
impl Pipelines {
    pub fn new(device: &Device, module: &ShaderModule, scene: &BindGroupLayout) -> Self {
        const POST: [VertexAttribute; 5] =
            vertex_attr_array![0=>Float32x4,1=>Snorm8x4,2=>Snorm8x4,3=>Unorm8x4,4=>Unorm8x4];
        const PLACE: [VertexAttribute; 1] = vertex_attr_array![5=>Float32x4];
        const PREV_PLACE: [VertexAttribute; 1] = vertex_attr_array![6=>Float32x4];
        let buffers = [
            Some(VertexBufferLayout {
                array_stride: size_of::<Vertex>() as u64,
                step_mode: VertexStepMode::Vertex,
                attributes: &POST,
            }),
            Some(VertexBufferLayout {
                array_stride: 16,
                step_mode: VertexStepMode::Instance,
                attributes: &PLACE,
            }),
        ];
        let gbuf_buffers = [
            buffers[0].clone(),
            buffers[1].clone(),
            Some(VertexBufferLayout {
                array_stride: 16,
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
        Self {
            land: land.create(device),
            land_gbuf: land_gbuf.create_for(
                device,
                &[
                    (HDR, None),
                    (MOTION, None),
                    (GBUFFER, None),
                    (GBUFFER, None),
                ],
            ),
            over: over.create(device),
        }
    }
}

/// What the threads work on: the patches that the last frame missed, the most
/// urgent one last.
#[derive(Default)]
struct Wishes {
    skin: Option<Arc<dyn Skin>>,
    keys: Vec<Key>,
}
type Desk = (Mutex<Wishes>, Condvar);

fn work(desk: &Weak<Desk>, out: &mpsc::Sender<(Key, Patch)>) {
    loop {
        // It ends with the renderer.
        let Some(desk) = desk.upgrade() else { return };
        let (skin, key) = {
            let mut wishes = desk.0.lock().expect("no thread fails with the list");
            if wishes.keys.is_empty() {
                let wait = std::time::Duration::from_millis(200);
                wishes = desk
                    .1
                    .wait_timeout(wishes, wait)
                    .expect("no thread fails with the list")
                    .0;
            }
            let (Some(key), Some(skin)) = (wishes.keys.pop(), wishes.skin.clone()) else {
                continue;
            };
            (skin, key)
        };
        if out.send((key, Patch::new(&*skin, key))).is_err() {
            return;
        }
    }
}

/// A patch in the memory of the graphics card.
struct Loaded {
    slot: usize,
    middle: DVec3,
    /// Of a ball around it, m.
    reach: f64,
    /// The last look that wanted it.
    seen: u64,
}

pub(crate) struct Planet {
    desk: Arc<Desk>,
    ready: mpsc::Receiver<(Key, Patch)>,
    skin: Option<Arc<dyn Skin>>,
    loaded: HashMap<Key, Loaded>,
    /// Asked for, and not back yet.
    asked: HashSet<Key>,
    free: Vec<usize>,
    vertices: Option<Buffer>,
    indices: Stream,
    places: Stream,
    prev_places: Stream,
    /// Previous frame's planet pose (anchor, middle, turn, fine) and drawn patch keys.
    prev_pose: Option<(Location, DVec3, DQuat, f64)>,
    prev_seen: HashSet<Key>,
    /// Slots to draw, and those of them that lie over the mesh.
    draws: Vec<u32>,
    over: Vec<u32>,
    /// How often [`Self::choose`] has looked, and how fine it wants the patches.
    looks: u64,
    fine: f64,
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
        let (send, ready) = mpsc::channel();
        // A quarter of the machine, so that the world goes on.
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().div_ceil(4));
        for i in 0..threads {
            let (desk, send) = (Arc::downgrade(&desk), send.clone());
            std::thread::Builder::new()
                .name(format!("planet {i}"))
                .spawn(move || work(&desk, &send))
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
            prev_pose: None,
            prev_seen: HashSet::new(),
            draws: vec![],
            over: vec![],
            looks: 0,
            fine: 1.,
        }
    }
    pub fn reset(&mut self) {
        self.prev_pose = None;
        self.prev_seen.clear();
    }

    fn load(&mut self, gpu: &Gpu, key: Key, patch: Patch) {
        self.asked.remove(&key);
        if self.loaded.contains_key(&key) {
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
        gpu.queue.write_buffer(
            vertices,
            (slot * VERTICES * size_of::<Vertex>()) as u64,
            bytemuck::cast_slice(&patch.vertices),
        );
        self.loaded.insert(
            key,
            Loaded {
                slot,
                middle: patch.middle,
                reach: patch.reach,
                seen: self.looks,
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
        self.over.clear();
        let Some(globe) = globe else {
            self.prev_pose = None;
            self.prev_seen.clear();
            return;
        };
        if self
            .skin
            .as_ref()
            .is_none_or(|s| !Arc::ptr_eq(s, globe.skin))
        {
            // Another planet, or the same one with another face. Late patches of the
            // last one are thrown away.
            self.skin = Some(globe.skin.clone());
            self.free = (0..ROOM).rev().collect();
            self.loaded.clear();
            self.prev_pose = None;
            self.prev_seen.clear();
            *self.desk.0.lock().expect("no thread fails with the list") = Wishes {
                skin: self.skin.clone(),
                keys: vec![],
            };
            while !self.asked.is_empty()
                && self
                    .ready
                    .recv_timeout(std::time::Duration::from_millis(1))
                    .is_ok()
            {}
            self.asked.clear();
        }
        let wanted = loop {
            for _ in 0..if globe.wait { usize::MAX } else { LOADS } {
                let Ok((key, patch)) = self.ready.try_recv() else {
                    break;
                };
                self.load(gpu, key, patch);
            }
            let missing = self.choose(globe, lens, mesh);
            let wanted = missing.len()
                + self
                    .loaded
                    .values()
                    .filter(|l| l.seen == self.looks)
                    .count();
            if globe.wait && wanted > ROOM {
                self.fine = finer(self.fine, wanted);
                continue;
            }
            let done = missing.is_empty();
            let asks = {
                let mut wishes = self.desk.0.lock().expect("no thread fails with the list");
                // Those that a thread works on now stay asked for.
                for key in wishes.keys.drain(..) {
                    self.asked.remove(&key);
                }
                wishes.keys = missing
                    .into_iter()
                    .filter(|k| !self.asked.contains(k))
                    .rev()
                    .collect();
                self.asked.extend(&wishes.keys);
                !wishes.keys.is_empty()
            };
            if asks {
                self.desk.1.notify_all();
            }
            if done || !globe.wait {
                break wanted;
            }
            if let Ok((key, patch)) = self.ready.recv() {
                self.load(gpu, key, patch);
            }
        };
        let turn = globe.turn;
        let mut places: Vec<[f32; 4]> = vec![[0.; 4]; ROOM];
        let mut prev_places: Vec<[f32; 4]> = if wants_targets {
            vec![[0.; 4]; ROOM]
        } else {
            vec![]
        };
        let mut seen_now = HashSet::new();
        for (key, l) in self.loaded.iter().filter(|(_, l)| l.seen == self.looks) {
            let at = (globe.middle + turn * l.middle).as_vec3();
            // The coarser patch takes over at twice the distance of the finer one.
            places[l.slot] = [
                at.x,
                at.y,
                at.z,
                (2. * self.fine * reach(globe, lens, *key)) as f32,
            ];
            if wants_targets
                && let Some((prev_anchor, prev_middle, prev_turn, prev_fine)) = self.prev_pose
                && self.prev_seen.contains(key)
            {
                let shift = DVec3::from_array(prev_anchor.relative_to(lens.anchor));
                let prev_at = (prev_middle + shift + prev_turn * l.middle).as_vec3();
                prev_places[l.slot] = [
                    prev_at.x,
                    prev_at.y,
                    prev_at.z,
                    (2. * prev_fine * reach(globe, lens, *key)) as f32,
                ];
            }
            seen_now.insert(*key);
        }
        self.places.write(gpu, bytemuck::cast_slice(&places));
        if wants_targets {
            self.prev_places
                .write(gpu, bytemuck::cast_slice(&prev_places));
        }
        self.prev_pose = Some((lens.anchor, globe.middle, globe.turn, self.fine));
        self.prev_seen = seen_now;
        self.fine = finer(self.fine, wanted);
    }
    /// Walks down from the six faces. Returns what it missed, coarse ones first.
    fn choose(&mut self, globe: &Globe<'_>, lens: &Lens, mesh: Hole) -> Vec<Key> {
        self.draws.clear();
        self.over.clear();
        self.looks += 1;
        let planes = planes(lens);
        let eye = lens.eye.as_dvec3();
        let radius = globe.skin.radius();
        let up = (eye - globe.middle).normalize();
        // How far one can see over the edge of the ball, to mountains of 9 km.
        let sees =
            (radius / (radius + globe.height.max(10.))).acos() + (radius / (radius + 9000.)).acos();
        let covering = globe.over > COVERS[0] && mesh.0[2] > 0.;
        let (mut missing, mut open): (Vec<Key>, Vec<Key>) = (vec![], Key::faces().to_vec());
        while let Some(key) = open.pop() {
            let Some(here) = self.loaded.get_mut(&key) else {
                missing.push(key);
                continue;
            };
            here.seen = self.looks;
            let at = globe.middle + globe.turn * here.middle;
            let out = planes
                .iter()
                .any(|p| p.truncate().dot(at.as_vec3()) + p.w < -(here.reach as f32));
            let angle = up.angle_between(at - globe.middle) - (here.reach / radius).min(1.6);
            if out || angle > sees {
                continue;
            }
            let (slot, reach_here) = (here.slot as u32, here.reach);
            let [x, z, half] = mesh.0.map(f64::from);
            // The mesh hides it, or lies over a part of it.
            let away = (at.x - x).abs().max((at.z - z).abs());
            let near = half > 0. && at.y.abs() < 1e5;
            if near && !covering && away + reach_here < 0.85 * half {
                continue;
            }
            let distance = (at.distance(eye) - reach_here).max(0.);
            if key.level < patch::FINEST && distance < self.fine * reach(globe, lens, key) {
                let children = key.children();
                let all = children.iter().all(|k| self.loaded.contains_key(k));
                if all {
                    open.extend(children);
                    continue;
                }
                for k in children {
                    match self.loaded.get_mut(&k) {
                        Some(l) => l.seen = self.looks,
                        None => missing.push(k),
                    }
                }
            }
            self.draws.push(slot);
            if near && covering && away < half + reach_here {
                self.over.push(slot);
            }
        }
        missing.sort_unstable_by_key(|k| k.level);
        missing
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
        self.draw(pass, &look.land, &self.draws, false);
    }
    pub fn land_gbuffer(&self, pass: &mut RenderPass<'_>, look: &Pipelines) {
        self.draw(pass, &look.land_gbuf, &self.draws, true);
    }
    /// Over the mesh and its water, while the eye rises.
    pub fn over(&self, pass: &mut RenderPass<'_>, look: &Pipelines) {
        self.draw(pass, &look.over, &self.over, false);
    }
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

    struct Ball;
    impl Skin for Ball {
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
        let skin: Arc<dyn Skin> = Arc::new(Ball);
        let height = 200.;
        let camera = crate::camera::Orbit {
            yaw: 0.,
            pitch: 0.3,
            range: height / 0.3f64.sin(),
            ..crate::camera::Orbit::chase(Default::default())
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
