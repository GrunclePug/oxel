//! Draws all things of a map. Where each stands lies on the card, together with the ground
//! around it, and only one that moves is written again. For each frame the card gets the
//! numbers of those in view, and even that only when they are others than before.
use crate::props::{
    cut,
    finish::{self, Finish},
};
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, DQuat, DVec3, Mat4, Quat, Vec3, Vec4};
use image::RgbaImage;
use oxel_bodies::props::{
    Bed, Kind, Location, Moved, Piece, Seen, Settings, Slot, Stood,
    model::{self, Corner, Level, Mesh},
};
use oxel_ground_render::{
    Actors, Caster, Casters, Corners, DEPTH, GBUFFER_TARGETS, Gpu, HDR, Kit, SAMPLES, Scene,
    camera::{FAR, Lens},
    checked,
};
use std::{
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
    thread::{self, JoinHandle},
};
use wgpu::{util::DeviceExt, *};

/// How many pixels a thing is wide where its next detail takes over, twice, and where it
/// goes. An edge of a stone is about 9 pixels long then.
const FADES: [f32; 3] = [136., 39., 0.8];
/// Two details share a stretch in which the distance grows by this factor to both sides.
const BAND: f32 = 1.25;
/// Largest projected diameter in pixels at which a coarser level can
/// first show. Two-level props use the later of the two changes.
pub fn detail_pixels(levels: usize, level: usize) -> f32 {
    FADES[level + 2 - levels] * BAND
}
/// No detail before this one.
const NONE: u32 = 3;
/// Rays find what is this close, m. The renderer follows them to 125 m.
const RAYS: f32 = 130.;
/// Shadow maps.
const CASCADES: usize = 4;
/// Half a texel of the finest one hides less than this share of a map.
const SPECK: f32 = 1. / 2048.;

#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct Row {
    turn: [f32; 4],
    place: [f32; 4],
    was_turn: [f32; 4],
    was_place: [f32; 4],
    ground: [f32; 4],
    soil: [f32; 4],
    more: [f32; 4],
    size: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, PartialEq, Pod, Zeroable)]
struct Common {
    base: [f32; 4],
    fades: [f32; 4],
    lens: [f32; 4],
}

/// A file, read on a thread.
struct Read {
    kind: &'static Kind,
    mesh: Mesh,
    finish: Finish,
}
fn read(kinds: &[&'static Kind]) -> Vec<Read> {
    let one = |kind: &'static Kind| Read {
        kind,
        mesh: model::mesh(kind.glb).expect("an embedded model keeps the format"),
        finish: finish::finish(kind.glb).expect("an embedded model keeps the format"),
    };
    let share = kinds.len().div_ceil(4).max(1);
    thread::scope(|all| {
        let parts: Vec<_> = kinds
            .chunks(share)
            .map(|part| all.spawn(move || part.iter().map(|k| one(k)).collect::<Vec<_>>()))
            .collect();
        parts
            .into_iter()
            .flat_map(|part| part.join().expect("a reader of models panicked"))
            .collect()
    })
}

/// The same on the card.
struct Model {
    kind: &'static Kind,
    /// A closed model has an inboard face of its own.
    closed: bool,
    corners: Buffer,
    indices: Buffer,
    levels: Vec<Level>,
    ball: (Vec3, f32),
    images: [TextureView; 2],
    group: Option<BindGroup>,
    /// Only for levels that have cast a shadow by rays.
    casters: Vec<Option<Caster>>,
    /// The mesh of one that may break, to cut its parts out of.
    mesh: Option<Arc<Mesh>>,
    /// Which part this is of one that did.
    cut: Option<Cut>,
}
/// What tells one part of a kind from another: the rod, where it begins and ends, whether it
/// is torn there, its seed and the size of the thing.
type Cut = (u8, [u64; 2], [bool; 2], u32, u64);
impl Model {
    fn new(gpu: &Gpu, read: Read) -> Self {
        let Read { kind, mesh, finish } = read;
        let images = [
            image(gpu, &finish.base, TextureFormat::Rgba8UnormSrgb),
            image(gpu, &finish.fine, TextureFormat::Rgba8Unorm),
        ];
        let mut model = Self::of(gpu, kind, &mesh, images);
        model.mesh = kind.is_framed().then(|| Arc::new(mesh));
        model
    }
    fn of(gpu: &Gpu, kind: &'static Kind, mesh: &Mesh, images: [TextureView; 2]) -> Self {
        let make = |label, usage, contents: &[u8]| {
            gpu.device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some(label),
                usage,
                contents,
            })
        };
        Self {
            kind,
            // The boat trailer is a parked prop. Its tyres, rims, guards
            // and frame have both walls, unlike sheets on other props.
            closed: kind == &oxel_bodies::props::kinds::BOAT_TRAILER,
            corners: make(
                "Corners of a thing",
                BufferUsages::VERTEX | gpu.traced(),
                bytemuck::cast_slice(&mesh.corners),
            ),
            indices: make(
                "Triangles of a thing",
                BufferUsages::INDEX | BufferUsages::COPY_SRC,
                bytemuck::cast_slice(&mesh.indices),
            ),
            casters: vec![],
            levels: mesh.levels.clone(),
            ball: mesh.ball,
            images,
            group: None,
            mesh: None,
            cut: None,
        }
    }
    /// The fades between which a detail shows. Two details have the later one between them.
    fn spans(&self, level: usize) -> [u32; 2] {
        let skips = 3 - self.levels.len();
        let begins = if level == 0 {
            NONE
        } else {
            (level + skips - 1) as u32
        };
        [begins, (level + skips) as u32]
    }
}
fn image(gpu: &Gpu, levels: &[RgbaImage], format: TextureFormat) -> TextureView {
    let size = |i: &RgbaImage| Extent3d {
        width: i.width(),
        height: i.height(),
        depth_or_array_layers: 1,
    };
    let texture = gpu.device.create_texture(&TextureDescriptor {
        label: Some("Surface of a thing"),
        size: size(&levels[0]),
        mip_level_count: levels.len() as u32,
        sample_count: 1,
        dimension: TextureDimension::D2,
        format,
        usage: TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        view_formats: &[],
    });
    for (i, level) in levels.iter().enumerate() {
        gpu.queue.write_texture(
            TexelCopyTextureInfo {
                mip_level: i as u32,
                ..texture.as_image_copy()
            },
            level,
            TexelCopyBufferLayout {
                offset: 0,
                bytes_per_row: Some(4 * level.width()),
                rows_per_image: None,
            },
            size(level),
        );
    }
    texture.create_view(&Default::default())
}

#[derive(Clone)]
struct Pipelines {
    /// Two-sided sheets, then closed models drawn from the outside.
    opaque: [RenderPipeline; 2],
    /// For those that turn into another detail.
    part: [RenderPipeline; 2],
    gbuffer: [RenderPipeline; 2],
    shadow: RenderPipeline,
}
#[derive(Clone)]
struct Shared {
    layout: BindGroupLayout,
    common: Buffer,
    tile: Sampler,
}
/// One thing on this side.
#[derive(Clone, Copy)]
struct Own {
    /// Its place among the models, once that is on the card.
    model: Option<usize>,
    /// Its origin from the base, the middle of a ball around it from there, and its radius, m.
    at: Vec3,
    middle: Vec3,
    radius: f32,
    /// Whether it is elsewhere than in the last frame.
    goes: bool,
    /// Whether its parts are drawn instead.
    gone: bool,
    picture: u64,
    dirty: bool,
    /// Its place among the groups.
    group: usize,
}
/// A part of one that came apart, on this side.
struct Part {
    /// Its place among all that have a row.
    row: u32,
    /// As it was in the last frame.
    was: Piece,
}
/// Those that stand close together. A group out of view costs one look.
struct Group {
    /// A ball around all of them, m from the base, and the radius of the largest.
    middle: Vec3,
    radius: f32,
    largest: f32,
    all: Vec<u32>,
}
/// Side of the square that a group stands on, m.
const SQUARE: f32 = 32.;
/// What one pass draws: the model, its detail and whether that is only in part there, in one
/// number, and which of `ids`.
type Draw = (usize, Range<u32>);
const PARTS: usize = 6;

/// All things of a map, as [`Actors`].
#[derive(Default)]
pub struct Props {
    settings: Settings,
    seen: Option<Seen>,
    /// Everything on the card is in metres from here.
    base: Location,
    models: Vec<Model>,
    reads: Option<JoinHandle<Vec<Read>>>,
    /// Those that stood in the beginning, and after them the parts of those that broke.
    own: Vec<Own>,
    groups: Vec<Group>,
    rows: Vec<Row>,
    table: Option<Buffer>,
    parts: BTreeMap<Slot, Part>,
    /// Those that went somewhere in the last frame.
    went: Vec<u32>,
    picture: u64,
    snow: f32,
    shared: Option<Shared>,
    look: Option<Pipelines>,
    /// Of the picture, then of each shadow map.
    draws: [Vec<Draw>; CASCADES + 1],
    bins: Vec<Vec<u32>>,
    ids: Vec<u32>,
    /// What the card has.
    sent: Vec<u32>,
    common: Option<Common>,
    numbers: Option<Buffer>,
}

impl Group {
    /// Grow until one is inside.
    fn takes(&mut self, own: &Own) {
        self.largest = self.largest.max(own.radius);
        self.radius = (self.radius).max(self.middle.distance(own.middle) + own.radius);
    }
}
/// The ground for the dirt on a part: that from which it came. What rain has splashed up a
/// post goes along with it.
fn dirt(thing: &Stood, piece: &Piece) -> Bed {
    Bed {
        up: piece.turn * (thing.turn.inverse() * thing.bed.up),
        water: piece.water,
        ..thing.bed
    }
}
fn arm(from: Location, to: Location) -> Vec3 {
    DVec3::from_array(to.relative_to(from)).as_vec3()
}
impl Props {
    /// Empty copy sharing this prop renderer's settings and bind-group layout so a
    /// background thread can compile pipelines for [`Self::follow_style`].
    pub fn bare_like(&self) -> Self {
        Self {
            settings: self.settings,
            shared: self.shared.clone(),
            ..Self::default()
        }
    }

    /// Adopt pipelines compiled on [`Self::bare_like`] without recompiling.
    pub fn follow_style(&mut self, model: &Self, rays: bool) {
        if !rays {
            for m in &mut self.models {
                m.casters = vec![];
            }
        }
        if self.shared.is_none() {
            self.shared = model.shared.clone();
        } else if let (Some(dst), Some(src)) = (&mut self.shared, &model.shared) {
            dst.layout = src.layout.clone();
        }
        for m in &mut self.models {
            m.group = None;
        }
        self.look = model.look.clone();
    }
    /// Create a props renderer with explicit [`Settings`]. With [`Settings::OFF`] no GPU
    /// shaders, pipelines, buffers or passes are created or run.
    pub fn new(settings: Settings) -> Self {
        Self {
            settings,
            ..Self::default()
        }
    }
    /// What the next frames show, or nothing. Keeps the [`Settings`] configured on this
    /// renderer. With `wait` its models are there in the next frame, else as soon as they
    /// have been read. `snow` lies on level tops, kg/m².
    pub fn show(&mut self, gpu: &Gpu, seen: Option<&Seen>, snow: f32, wait: bool) {
        self.show_with(gpu, seen, snow, wait, self.settings);
    }
    /// The same with explicit [`Settings`]. Turning off releases all prop buffers and
    /// models while keeping any already-built pipelines so re-enabling works without
    /// another `restyle`. Constructing with [`Props::new(Settings::OFF)`] skips pipeline
    /// creation entirely in `restyle`.
    pub fn show_with(
        &mut self,
        gpu: &Gpu,
        seen: Option<&Seen>,
        snow: f32,
        wait: bool,
        settings: Settings,
    ) {
        self.settings = settings;
        if !settings.enabled {
            self.release();
            return;
        }
        self.snow = snow;
        let Some(seen) = seen else {
            self.reset();
            return;
        };
        let known = (self.seen.as_ref()).is_some_and(|s| Arc::ptr_eq(&s.stood, &seen.stood));
        if !known {
            self.reset();
            self.stand(gpu, &seen.stood);
        }
        self.load(gpu, wait);
        for i in std::mem::take(&mut self.went) {
            self.own[i as usize].goes = false;
        }
        let same =
            known && (self.seen.as_ref()).is_some_and(|s| Arc::ptr_eq(&s.moved, &seen.moved));
        if !same {
            for moved in &*seen.moved {
                self.carry(gpu, &seen.stood[moved.which as usize], moved);
            }
        }
        let same =
            known && (self.seen.as_ref()).is_some_and(|s| Arc::ptr_eq(&s.apart, &seen.apart));
        let waits = || (self.parts.values()).any(|p| self.own[p.row as usize].model.is_none());
        if !seen.apart.is_empty() && (!same || waits()) {
            self.part(gpu, seen);
        }
        self.seen = Some(seen.clone());
    }
    /// Nothing stands anywhere. The models stay.
    pub fn reset(&mut self) {
        self.seen = None;
        self.parts.clear();
        self.models.retain(|m| m.cut.is_none());
        self.own.clear();
        self.groups.clear();
        self.rows.clear();
        self.went.clear();
        self.picture = 0;
        self.draws.iter_mut().for_each(Vec::clear);
    }
    /// Drop all per-world GPU buffers and models when disabled while keeping pipelines
    /// (if built) so re-enabling works without waiting for another `restyle`.
    fn release(&mut self) {
        self.reset();
        self.models.clear();
        self.reads = None;
        self.table = None;
        self.bins.clear();
        self.ids.clear();
        self.sent.clear();
        self.common = None;
        self.numbers = None;
    }
    fn stand(&mut self, gpu: &Gpu, all: &[Stood]) {
        let Some(first) = all.first() else { return };
        self.base = first.at;
        let mut squares = BTreeMap::<[i32; 2], usize>::new();
        for (i, stood) in (0..).zip(all) {
            let row = self.row(stood, stood.at, stood.turn, &stood.bed);
            self.rows.push(row);
            let at = Vec3::from_slice(&row.place);
            let square = [at.x, at.z].map(|v| (v / SQUARE).floor() as i32);
            let group = *squares.entry(square).or_insert_with(|| {
                self.groups.push(Group {
                    middle: at,
                    radius: 0.,
                    largest: 0.,
                    all: vec![],
                });
                self.groups.len() - 1
            });
            self.groups[group].all.push(i);
            self.own.push(Own {
                group,
                model: None,
                at,
                middle: Vec3::ZERO,
                radius: 0.,
                goes: false,
                gone: false,
                picture: 0,
                dirty: false,
            });
        }
        self.lay_out(gpu);
        self.seen = None;
        self.match_up(all);
        self.wants(all);
    }
    /// Bring all rows to the card, with room for some more.
    fn lay_out(&mut self, gpu: &Gpu) {
        const ROOM: usize = 64;
        let table = gpu.device.create_buffer(&BufferDescriptor {
            label: Some("Where things stand"),
            size: ((self.rows.len() + ROOM) * size_of::<Row>()) as u64,
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        (gpu.queue).write_buffer(&table, 0, bytemuck::cast_slice(&self.rows));
        self.table = Some(table);
        self.models.iter_mut().for_each(|m| m.group = None);
    }
    /// Draw the parts of those that came apart, and no longer the whole.
    fn part(&mut self, gpu: &Gpu, seen: &Seen) {
        // Those that broke off now were part of another one in the last picture.
        let mut before = Vec::with_capacity(seen.apart.len());
        for piece in &*seen.apart {
            let known = self.parts.get(&piece.slot);
            let old = known.or_else(|| self.parts.values().find(|p| p.was.had(piece)));
            before.push(old.map_or(piece.which, |p| p.row));
        }
        let before: Vec<Row> = (before.iter())
            .map(|row| self.rows[*row as usize])
            .collect();
        let stood = seen.stood.len();
        let mut broke = BTreeSet::new();
        for (piece, before) in seen.apart.iter().zip(before) {
            let thing = &seen.stood[piece.which as usize];
            let mut row = self.row(thing, piece.at, piece.turn, &dirt(thing, piece));
            (row.was_turn, row.was_place) = (before.was_turn, before.was_place);
            let i = if let Some(part) = self.parts.get_mut(&piece.slot) {
                part.was = piece.clone();
                part.row
            } else {
                let i = self.rows.len() as u32;
                let whole = self.own[piece.which as usize];
                self.rows.push(row);
                self.own.push(Own {
                    model: None,
                    goes: false,
                    gone: false,
                    ..whole
                });
                self.groups[whole.group].all.push(i);
                let was = piece.clone();
                self.parts.insert(piece.slot, Part { row: i, was });
                i
            };
            let model = self.piece(gpu, thing, piece);
            let own = &mut self.own[i as usize];
            own.model = model;
            own.at = Vec3::from_slice(&row.place);
            if let Some(model) = model {
                let (middle, radius) = self.models[model].ball;
                row.more[3] = radius * row.place[3];
                own.radius = row.more[3];
                own.middle = own.at + Quat::from_array(row.turn) * (middle * row.place[3]);
                self.groups[own.group].takes(own);
                broke.insert(piece.which);
            }
            if self.rows[i as usize] != row || row.was_place != row.place {
                own.goes = true;
                self.went.push(i);
            }
            self.rows[i as usize] = row;
        }
        for which in broke {
            self.own[which as usize].gone = true;
        }
        let most = self.table.as_ref().map_or(0, Buffer::size);
        if size_of_val(&self.rows[..]) as u64 > most {
            self.lay_out(gpu);
        } else if let Some(table) = &self.table {
            let from = stood * size_of::<Row>();
            let rows = bytemuck::cast_slice(&self.rows[stood..]);
            gpu.queue.write_buffer(table, from as u64, rows);
        }
    }
    /// The model of a part, once that of the whole is there.
    fn piece(&mut self, gpu: &Gpu, thing: &Stood, piece: &Piece) -> Option<usize> {
        let rod = &piece.rod;
        let key: Cut = (
            piece.member,
            rod.span.map(f64::to_bits),
            rod.torn,
            rod.seed,
            thing.scale.to_bits(),
        );
        let same = |m: &Model| m.kind == thing.kind && m.cut == Some(key);
        if let Some(i) = self.models.iter().position(same) {
            return Some(i);
        }
        let whole = (self.models.iter()).find(|m| m.kind == thing.kind && m.mesh.is_some())?;
        let (mesh, images) = (whole.mesh.clone()?, whole.images.clone());
        let mesh = cut::part(&mesh, thing.built()?, piece.member, rod, thing.scale);
        let mut model = Model::of(gpu, thing.kind, &mesh, images);
        model.cut = Some(key);
        self.models.push(model);
        Some(self.models.len() - 1)
    }
    /// Read the files of those kinds that are not on the card yet.
    fn wants(&mut self, all: &[Stood]) {
        let mut missing: Vec<&'static Kind> = vec![];
        for stood in all {
            let there = self.models.iter().any(|m| m.kind == stood.kind);
            if !there && !missing.contains(&stood.kind) {
                missing.push(stood.kind);
            }
        }
        if !missing.is_empty() {
            self.reads = Some(thread::spawn(move || read(&missing)));
        }
    }
    fn load(&mut self, gpu: &Gpu, wait: bool) {
        let Some(reads) = self.reads.take_if(|r| wait || r.is_finished()) else {
            return;
        };
        for read in reads.join().expect("a reader of models panicked") {
            if self.models.iter().all(|m| m.kind != read.kind) {
                self.models.push(Model::new(gpu, read));
            }
        }
    }
    /// Find the models of all that have none yet.
    fn match_up(&mut self, all: &[Stood]) {
        for (i, stood) in all.iter().enumerate().take(self.own.len()) {
            if self.own[i].model.is_some() {
                continue;
            }
            let same = |m: &Model| m.kind == stood.kind && m.cut.is_none();
            let Some(m) = self.models.iter().position(same) else {
                continue;
            };
            let (middle, radius) = self.models[m].ball;
            let row = &mut self.rows[i];
            row.more[3] = radius * row.place[3];
            let own = &mut self.own[i];
            own.model = Some(m);
            own.radius = row.more[3];
            own.middle = own.at + Quat::from_array(row.turn) * (middle * row.place[3]);
            self.groups[own.group].takes(own);
        }
    }
    fn row(&self, stood: &Stood, at: Location, turn: DQuat, bed: &Bed) -> Row {
        let turn = turn.as_quat().to_array();
        let place = arm(self.base, at).extend(stood.scale as f32).to_array();
        let water = bed.water.map_or(-1e9, |w| w as f32);
        Row {
            turn,
            place,
            was_turn: turn,
            was_place: [0.; 4],
            ground: bed.up.as_vec3().extend(bed.deep as f32).to_array(),
            soil: bed.soil.map(|s| s as f32),
            more: [bed.asphalt as f32, bed.moisture as f32, water, 0.],
            size: [(stood.kind.body().high * stood.scale) as f32, 0., 0., 0.],
        }
    }
    fn carry(&mut self, gpu: &Gpu, stood: &Stood, moved: &Moved) {
        let i = moved.which as usize;
        let was = self.rows[i];
        let mut row = self.row(stood, moved.at, moved.turn, &moved.bed);
        (row.was_turn, row.was_place) = (was.was_turn, was.was_place);
        row.more[3] = was.more[3];
        if row == was {
            return;
        }
        self.rows[i] = row;
        let own = &mut self.own[i];
        own.at = Vec3::from_slice(&row.place);
        if let Some(m) = own.model {
            let middle = self.models[m].ball.0;
            own.middle = own.at + Quat::from_array(row.turn) * (middle * row.place[3]);
            self.groups[own.group].takes(own);
        }
        own.goes = true;
        self.went.push(moved.which);
        self.write(gpu, moved.which);
    }
    fn write(&self, gpu: &Gpu, i: u32) {
        if let Some(table) = &self.table {
            let row = &self.rows[i as usize];
            let at = u64::from(i) * size_of::<Row>() as u64;
            gpu.queue.write_buffer(table, at, bytemuck::bytes_of(row));
        }
    }
    /// How many pixels of the picture one is wide. The shader has the same.
    fn pixels(own: &Own, shift: Vec3, lens: &Lens) -> f32 {
        let at = own.at + shift;
        let depth = lens.view_proj.row(3).dot(at.extend(1.)).max(0.1);
        // At the sides of a wide picture a sphere stretches along the radius.
        let stretch = at.distance(lens.eye).max(depth) / depth;
        2. * own.radius * stretch / lens.pixel_at(depth)
    }
    /// The detail that has most of it.
    fn level(model: &Model, pixels: f32) -> usize {
        let finer = |level: &usize| pixels < FADES[model.spans(*level)[1] as usize];
        (0..model.levels.len() - 1).take_while(finer).count()
    }
    /// Note what one pass sees. `sees` gets the middle of a ball, its radius and how many
    /// pixels wide it is in the picture.
    fn gather(
        &mut self,
        which: usize,
        lens: &Lens,
        shift: Vec3,
        sees: impl Fn(Vec3, f32) -> Option<usize>,
    ) {
        self.bins.resize_with(self.models.len() * PARTS, Vec::new);
        let near = |g: &&Group| {
            let at = g.middle + shift;
            let depth = (lens.view_proj.row(3).dot(at.extend(1.)) - g.radius - g.largest).max(0.1);
            let stretch = ((at.distance(lens.eye) + g.radius + g.largest) / depth).max(1.);
            let pixels = 2. * g.largest * stretch / lens.pixel_at(depth);
            pixels > FADES[2] / BAND && sees(g.middle + shift, g.radius).is_some()
        };
        for &i in self.groups.iter().filter(near).flat_map(|g| &g.all) {
            let own = &self.own[i as usize];
            let Some(m) = own.model.filter(|_| !own.gone) else {
                continue;
            };
            let Some(coarser) = sees(own.middle + shift, own.radius) else {
                continue;
            };
            let model = &self.models[m];
            let pixels = Self::pixels(own, shift, lens);
            if pixels < FADES[2] / BAND {
                continue;
            }
            let last = model.levels.len() - 1;
            let mut put = |level: usize, part: bool| {
                let [begins, ends] = model.spans(level);
                self.bins[m * PARTS + 2 * level + usize::from(part)]
                    .push(i | begins << 24 | ends << 26);
            };
            if which > 0 {
                put((Self::level(model, pixels) + coarser).min(last), false);
                continue;
            }
            for level in 0..=last {
                let [begins, ends] = model.spans(level);
                let come = begins == NONE || pixels < detail_pixels(model.levels.len(), level);
                let left = pixels <= FADES[ends as usize] / BAND;
                if come && !left {
                    let whole = (begins == NONE || pixels <= FADES[begins as usize] / BAND)
                        && pixels >= FADES[ends as usize] * BAND;
                    put(level, !whole);
                }
            }
        }
        let draws = &mut self.draws[which];
        draws.clear();
        for (key, bin) in self.bins.iter_mut().enumerate() {
            if !bin.is_empty() {
                let first = self.ids.len() as u32;
                self.ids.append(bin);
                draws.push((key, first..self.ids.len() as u32));
            }
        }
    }
    fn draw(
        &self,
        pass: &mut RenderPass<'_>,
        which: usize,
        gbuffer: bool,
        mut indirect: Option<&mut oxel_ground_render::Indirect<'_>>,
    ) {
        let (Some(numbers), Some(look)) = (&self.numbers, &self.look) else {
            return;
        };
        pass.set_vertex_buffer(1, numbers.slice(..));
        let mut last = None;
        for (key, range) in &self.draws[which] {
            let model = &self.models[key / PARTS];
            let (level, part) = (key % PARTS / 2, key % 2);
            let Some(group) = &model.group else { continue };
            let closed = usize::from(which == 0 && model.closed);
            if last != Some((part, closed)) {
                last = Some((part, closed));
                pass.set_pipeline(if which != 0 {
                    &look.shadow
                } else if gbuffer {
                    &look.gbuffer[closed]
                } else if part == 0 {
                    &look.opaque[closed]
                } else {
                    &look.part[closed]
                });
            }
            pass.set_bind_group(1, group, &[]);
            pass.set_vertex_buffer(0, model.corners.slice(..));
            pass.set_index_buffer(model.indices.slice(..), IndexFormat::Uint32);
            let Level { corners, indices } = &model.levels[level];
            if let Some(d) = &mut indirect {
                d.draw(pass, range.len());
            } else {
                pass.draw_indexed(indices.clone(), corners.start as i32, range.clone());
            }
        }
    }
    fn shift(&self, scene: &Scene<'_>) -> Vec3 {
        arm(scene.lens.anchor, self.base)
    }
    /// Whether they are on the same land as the picture.
    fn here(&self, scene: &Scene<'_>) -> bool {
        if !self.settings.enabled {
            return false;
        }
        let from = self.base.relative_to(scene.lens.anchor);
        !self.own.is_empty() && from.iter().all(|v| v.abs() < 2. * FAR)
    }
}

/// What bounds the view, with their normals inwards. Its far side is open.
fn borders(lens: &Lens) -> [Vec4; 4] {
    let row = |i| lens.view_proj.row(i);
    let all = [
        row(3) + row(0),
        row(3) - row(0),
        row(3) + row(1),
        row(3) - row(1),
    ];
    all.map(|p| p / p.truncate().length())
}

impl Actors for Props {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        if !kit.rays {
            for model in &mut self.models {
                model.casters = vec![];
            }
        }
        if !self.settings.enabled {
            return Ok(());
        }
        let d = &kit.gpu.device;
        let shared = self.shared.get_or_insert_with(|| Shared::new(d));
        let occluders = format!("const OCCLUDERS={}u;", oxel_ground_render::OCCLUDERS);
        let own = include_str!("../../shaders/props/things.wgsl");
        let code = [kit.prelude, &occluders, own].join("\n");
        let module = checked(kit.gpu, "Things", || Gpu::shader(d, "Things", &[&code]))?;
        let one = [Some(ColorTargetState {
            format: HDR,
            blend: None,
            write_mask: ColorWrites::ALL,
        })];
        let make = |label,
                    scene,
                    vertex,
                    fragment: Option<&str>,
                    samples,
                    gbuffer: bool,
                    cull_mode| {
            let shadow = fragment.is_none();
            let layouts = [Some(scene), Some(&shared.layout)];
            Gpu::render_pipeline(
                d,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&d.create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &layouts,
                        immediate_size: 0,
                    })),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        buffers: &[
                            Some(VertexBufferLayout {
                                array_stride: size_of::<Corner>() as u64,
                                step_mode: VertexStepMode::Vertex,
                                attributes: &vertex_attr_array![0=>Float32x3,1=>Float32x3,2=>Float32x2,3=>Unorm8x4],
                            }),
                            Some(VertexBufferLayout {
                                array_stride: 4,
                                step_mode: VertexStepMode::Instance,
                                attributes: &vertex_attr_array![4=>Uint32],
                            }),
                        ],
                        compilation_options: Default::default(),
                    },
                    primitive: PrimitiveState {
                        cull_mode,
                        ..Default::default()
                    },
                    depth_stencil: Some(DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(true),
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
                        count: samples,
                        ..Default::default()
                    },
                    fragment: fragment.map(|entry| FragmentState {
                        module: &module,
                        entry_point: Some(entry),
                        targets: if gbuffer { &GBUFFER_TARGETS } else { &one },
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let pair = |label, fragment, samples, gbuffer| {
            [None, Some(Face::Back)].map(|cull| {
                make(
                    label,
                    kit.scene,
                    "thing_vs",
                    Some(fragment),
                    samples,
                    gbuffer,
                    cull,
                )
            })
        };
        self.look = Some(checked(kit.gpu, "Things", || Pipelines {
            opaque: pair("Things", "thing_fs", SAMPLES, false),
            part: pair("Things between details", "thing_part_fs", SAMPLES, false),
            gbuffer: pair("Things (G-buffer)", "thing_gbuf_fs", 1, true),
            shadow: make(
                "Shadows of things",
                kit.cascade,
                "thing_shadow",
                None,
                1,
                false,
                None,
            ),
        })?);
        Ok(())
    }

    fn prepare(&mut self, gpu: &Gpu, scene: &Scene<'_>) {
        self.ids.clear();
        self.draws.iter_mut().for_each(Vec::clear);
        if !self.here(scene) {
            return;
        }
        if let Some(seen) = self.seen.take() {
            let missing = self.own.iter().any(|o| o.model.is_none());
            if missing && self.reads.is_none() {
                self.match_up(&seen.stood);
                // Their sizes come with the models.
                if let Some(table) = &self.table {
                    gpu.queue
                        .write_buffer(table, 0, bytemuck::cast_slice(&self.rows));
                }
            }
            self.seen = Some(seen);
        }
        let (Some(shared), Some(table)) = (&self.shared, &self.table) else {
            return;
        };
        for model in self.models.iter_mut().filter(|m| m.group.is_none()) {
            let resources = [
                shared.common.as_entire_binding(),
                table.as_entire_binding(),
                BindingResource::TextureView(&model.images[0]),
                BindingResource::TextureView(&model.images[1]),
                BindingResource::Sampler(&shared.tile),
            ];
            let entries: Vec<_> = (0..)
                .zip(resources)
                .map(|(binding, resource)| BindGroupEntry { binding, resource })
                .collect();
            model.group = Some(gpu.device.create_bind_group(&BindGroupDescriptor {
                label: Some("Surface of a thing"),
                layout: &shared.layout,
                entries: &entries,
            }));
        }
        let shift = self.shift(scene);
        let [a, b, c] = FADES;
        let common = Common {
            base: shift.extend(self.snow).to_array(),
            fades: [a, b, c, BAND],
            lens: [scene.lens.pixel_at(1.), 0., 0., 0.],
        };
        if self.common != Some(common) {
            gpu.queue
                .write_buffer(&shared.common, 0, bytemuck::bytes_of(&common));
            self.common = Some(common);
        }
        let borders = borders(scene.lens);
        self.gather(0, scene.lens, shift, |middle, radius| {
            let inside = |p: &Vec4| p.truncate().dot(middle) + p.w > -radius;
            borders.iter().all(inside).then_some(0)
        });
        if scene.settings.wants_targets() {
            for id in &self.ids {
                let i = id & 0x00ff_ffff;
                let own = &mut self.own[i as usize];
                let row = &mut self.rows[i as usize];
                if own.picture != self.picture && row.was_place[3] != 0. {
                    row.was_place[3] = 0.;
                    own.dirty = true;
                }
                if std::mem::take(&mut own.dirty) {
                    self.write(gpu, i);
                }
            }
        }
    }

    fn finish_picture(&mut self, _: &mut CommandEncoder) {
        // Only the eye contributes history. The shadow lists follow it in ids.
        self.picture += 1;
        let end = self.draws[0].last().map_or(0, |(_, r)| r.end as usize);
        for id in &self.ids[..end] {
            let i = (id & 0x00ff_ffff) as usize;
            self.own[i].picture = self.picture;
            let row = &mut self.rows[i];
            if (row.was_turn, row.was_place) != (row.turn, row.place) {
                (row.was_turn, row.was_place) = (row.turn, row.place);
                self.own[i].dirty = true;
            }
        }
    }

    fn light(&mut self, gpu: &Gpu, scene: &Scene<'_>, maps: &[Mat4; CASCADES]) {
        if !self.here(scene) {
            return;
        }
        let shift = self.shift(scene);
        for (i, map) in maps.iter().enumerate() {
            let [scale, deep] = [0, 2].map(|k| map.row(k).truncate().length());
            // The wide maps cannot tell two details apart.
            let coarser = usize::from(i > 1);
            self.gather(i + 1, scene.lens, shift, |middle, radius| {
                let at = map.transform_point3(middle);
                let edge = 1. + radius * scale;
                // Farther towards the sun a wider map has it.
                let inside = at.x.abs() < edge && at.y.abs() < edge && at.z > -radius * deep;
                (inside && radius * scale > SPECK).then_some(coarser)
            });
        }
        if self.ids.is_empty() || self.ids == self.sent {
            return;
        }
        let bytes: &[u8] = bytemuck::cast_slice(&self.ids);
        let fits = |b: &Buffer| b.size() >= bytes.len() as u64;
        if !self.numbers.as_ref().is_some_and(fits) {
            self.numbers = Some(gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Things in view"),
                size: (bytes.len() as u64).next_power_of_two().max(1024),
                usage: BufferUsages::VERTEX | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }));
        }
        if let Some(numbers) = &self.numbers {
            gpu.queue.write_buffer(numbers, 0, bytes);
        }
        self.sent.clone_from(&self.ids);
    }

    fn cast(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        casters: &mut Casters,
    ) {
        if !self.here(scene) {
            return;
        }
        let shift = self.shift(scene);
        let rest = Affine3A::from_translation(shift);
        // The renderer knows them by their order, so those that go come first.
        for goes in [true, false] {
            let near = |g: &&Group| (g.middle + shift).distance(scene.lens.eye) - g.radius < RAYS;
            for &i in self.groups.iter().filter(near).flat_map(|g| &g.all) {
                let (own, row) = (&self.own[i as usize], &self.rows[i as usize]);
                let Some(m) = own.model.filter(|_| own.goes == goes && !own.gone) else {
                    continue;
                };
                let far = (own.middle + shift).distance(scene.lens.eye) - own.radius;
                let pixels = Self::pixels(own, shift, scene.lens);
                if far > RAYS || pixels < FADES[2] {
                    continue;
                }
                let model = &mut self.models[m];
                let level = Self::level(model, pixels);
                if model.casters.is_empty() {
                    model.casters.resize(model.levels.len(), None);
                }
                let caster = model.casters[level].get_or_insert_with(|| {
                    let Level { corners, .. } = &model.levels[level];
                    let corners = Corners {
                        buffer: &model.corners,
                        stride: size_of::<Corner>(),
                        first: corners.start,
                        count: corners.len() as u32,
                    };
                    let own = model.levels[level].indices.clone();
                    casters.parts(
                        gpu,
                        cmd,
                        corners,
                        &model.indices,
                        std::iter::once(own),
                        Some(&[]),
                    )
                });
                let at = Affine3A::from_scale_rotation_translation(
                    Vec3::splat(row.place[3]),
                    Quat::from_array(row.turn),
                    own.at + shift,
                );
                casters.carry(caster, &at, if goes { &at } else { &rest });
            }
        }
    }

    fn counts(&self) -> oxel_ground_render::Visibility {
        let mut count = oxel_ground_render::Visibility::default();
        for (i, draws) in self.draws.iter().enumerate() {
            let bucket = if i == 0 {
                &mut count.eye
            } else {
                &mut count.shadow
            };
            for (key, range) in draws {
                let level = &self.models[key / PARTS].levels[key % PARTS / 2];
                let n = range.len() as u64;
                bucket.record(true, n, n * (level.indices.len() / 3) as u64);
            }
        }
        count
    }
    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        if !self.settings.enabled {
            return;
        }
        self.draw(pass, cascade + 1, false, None);
    }

    fn candidates(&self, list: &mut oxel_ground_render::Candidates) {
        let Some(common) = &self.common else { return };
        if self.look.is_none() || self.numbers.is_none() {
            return;
        }
        let shift = Vec3::from_slice(&common.base);
        for (key, range) in &self.draws[0] {
            let model = &self.models[key / PARTS];
            if model.group.is_none() {
                continue;
            }
            let level = &model.levels[key % PARTS / 2];
            for i in range.clone() {
                let own = &self.own[(self.ids[i as usize] & 0x00ff_ffff) as usize];
                list.push(
                    oxel_ground_render::Ball {
                        centre: own.middle + shift,
                        radius: own.radius,
                    },
                    level.indices.clone(),
                    level.corners.start as i32,
                    i,
                );
            }
        }
    }
    fn selected(
        &self,
        pass: &mut RenderPass<'_>,
        draws: &mut oxel_ground_render::Indirect<'_>,
        gbuf: bool,
    ) {
        self.draw(pass, 0, gbuf, Some(draws));
    }
    fn opaque(&self, pass: &mut RenderPass<'_>) {
        if !self.settings.enabled {
            return;
        }
        self.draw(pass, 0, false, None);
    }

    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        if !self.settings.enabled {
            return;
        }
        self.draw(pass, 0, true, None);
    }
}

impl Shared {
    fn new(d: &Device) -> Self {
        let both = ShaderStages::VERTEX_FRAGMENT;
        let entry = |binding, visibility, ty| BindGroupLayoutEntry {
            binding,
            visibility,
            ty,
            count: None,
        };
        let buffer = |ty| BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        };
        let image = BindingType::Texture {
            sample_type: TextureSampleType::Float { filterable: true },
            view_dimension: TextureViewDimension::D2,
            multisampled: false,
        };
        let layout = d.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Things"),
            entries: &[
                entry(0, both, buffer(BufferBindingType::Uniform)),
                entry(
                    1,
                    both,
                    buffer(BufferBindingType::Storage { read_only: true }),
                ),
                entry(2, ShaderStages::FRAGMENT, image),
                entry(3, ShaderStages::FRAGMENT, image),
                entry(
                    4,
                    ShaderStages::FRAGMENT,
                    BindingType::Sampler(SamplerBindingType::Filtering),
                ),
            ],
        });
        Self {
            layout,
            common: d.create_buffer(&BufferDescriptor {
                label: Some("Base of all things"),
                size: size_of::<Common>() as u64,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            tile: d.create_sampler(&SamplerDescriptor {
                label: Some("Surface of a thing"),
                address_mode_u: AddressMode::Repeat,
                address_mode_v: AddressMode::Repeat,
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                mipmap_filter: MipmapFilterMode::Linear,
                anisotropy_clamp: 8,
                ..Default::default()
            }),
        }
    }
}

#[test]
fn a_pixel_wide_rock_is_whole_even_at_the_side_of_the_picture() {
    let lens =
        oxel_ground_render::camera::Orbit::default().lens(Location::ZERO, [5120, 1440], -100.);
    let ahead = (lens.focus - lens.eye).normalize();
    let right = ahead.cross(Vec3::Y).normalize();
    for depth in [30., 130., 500.] {
        for offset in [0., 1.5] {
            let at = lens.eye + (ahead + right * offset) * depth;
            let own = Own {
                at,
                middle: at,
                radius: 0.5 * lens.pixel_at(depth),
                model: None,
                goes: false,
                gone: false,
                picture: 0,
                dirty: false,
                group: 0,
            };
            let pixels = Props::pixels(&own, Vec3::ZERO, &lens);
            assert!(pixels + 1e-5 >= FADES[2] * BAND);
            assert!((pixels - (1. + offset * offset).sqrt()).abs() < 1e-5);
        }
    }
}
