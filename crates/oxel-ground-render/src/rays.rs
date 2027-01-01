//! What throws a shadow, as rays on the graphics card find it: every shape once, and for
//! each frame where it stands. Only a card that follows rays by itself has this.
use super::{
    gpu::*,
    ground::{Changes, Last, Placed, View},
    meter::Meter,
    road::Road,
};
use glam::{Affine3A, Mat4, Vec3};
use oxel_ground::{Location, Mesh, POSTS, Piece, QUADS};
use std::{
    collections::{HashMap, HashSet},
    sync::{
        Arc,
        atomic::{AtomicBool, AtomicU64, Ordering},
    },
};
use wgpu::*;

/// Rays find the shadows up to so many metres from the eye. Farther off a texel of the shadow
/// maps is hardly wider than a pixel, and a forest up to the horizon would cost more than it
/// shows.
pub(crate) const REACH: f32 = 125.;

/// Corners of a shape in a buffer that has [`Gpu::traced`] among its usages.
#[derive(Clone, Copy)]
pub struct Corners<'a> {
    pub buffer: &'a Buffer,
    /// Bytes from one to the next. Each begins with its place, three `f32`.
    pub stride: usize,
    pub first: u32,
    pub count: u32,
}

/// A shape for rays, made by [`Casters::shape`]. A copy of it is the same shape.
#[derive(Clone)]
pub struct Caster {
    blas: Blas,
    paint: Option<std::sync::Arc<oxel_path::Span>>,
    size: BlasTriangleGeometrySizeDescriptor,
    corners: Buffer,
    stride: u64,
    first: u32,
    /// The same number for all copies of it.
    name: u64,
    /// Whether rays can meet some shape of it yet.
    built: Arc<AtomicBool>,
    /// Which corners belong together, or else every three in a row.
    faces: Option<Buffer>,
}
impl Caster {
    fn new(
        device: &Device,
        label: &str,
        corners: Corners<'_>,
        faces: Option<(Buffer, IndexFormat, u32)>,
        flags: AccelerationStructureFlags,
    ) -> Self {
        Self::geometry(device, label, corners, faces, flags, false)
    }
    fn geometry(
        device: &Device,
        label: &str,
        corners: Corners<'_>,
        faces: Option<(Buffer, IndexFormat, u32)>,
        flags: AccelerationStructureFlags,
        cutout: bool,
    ) -> Self {
        let size = BlasTriangleGeometrySizeDescriptor {
            vertex_format: VertexFormat::Float32x3,
            vertex_count: corners.count,
            index_format: faces.as_ref().map(|f| f.1),
            index_count: faces.as_ref().map(|f| f.2),
            flags: if cutout {
                AccelerationStructureGeometryFlags::empty()
            } else {
                AccelerationStructureGeometryFlags::OPAQUE
            },
        };
        let blas = device.create_blas(
            &CreateBlasDescriptor {
                label: Some(label),
                flags,
                update_mode: AccelerationStructureUpdateMode::Build,
            },
            BlasGeometrySizeDescriptors::Triangles {
                descriptors: vec![size.clone()],
            },
        );
        static NAMES: AtomicU64 = AtomicU64::new(0);
        let name = NAMES.fetch_add(1, Ordering::Relaxed);
        Self {
            name,
            paint: None,
            blas,
            size,
            corners: corners.buffer.clone(),
            stride: corners.stride as u64,
            first: corners.first,
            built: Arc::default(),
            faces: faces.map(|f| f.0),
        }
    }
    /// Triangles of three corners in a row each, that turn their front to the outside. There
    /// is room for so many of them. Tell with [`Self::span`] which there are.
    pub(crate) fn loose(gpu: &Gpu, label: &str, corners: Corners<'_>) -> Self {
        Self::new(
            &gpu.device,
            label,
            corners,
            None,
            AccelerationStructureFlags::PREFER_FAST_BUILD,
        )
    }
    pub(crate) fn span(&mut self, corners: std::ops::Range<u32>) {
        self.first = corners.start;
        self.size.vertex_count = corners.len() as u32;
    }
    pub(crate) fn corners(&self) -> &Buffer {
        &self.corners
    }
}

/// Select triangles from the buffers already used for drawing. Crowds split
/// them into two parts, the rest keep them all.
pub(crate) struct Triangles<'a> {
    pub indices: &'a Buffer,
    pub vertices: &'a Buffer,
    pub first: [u32; 2],
    pub count: u32,
    pub part: u32,
    pub kept: u32,
    pub format: u32,
    /// How many times as tall as its shape a trunk is whose corners are in their place already.
    pub tall: f32,
}

struct Expand {
    pipeline: ComputePipeline,
    layout: BindGroupLayout,
    pending: Vec<(BindGroup, u32)>,
    paint: oxel_path::Surfaces,
}
impl Expand {
    fn new(device: &Device) -> Self {
        let label = "Two sides for rays";
        let module = shader(
            device,
            label,
            &[oxel_path::RAY_WORDS, include_str!("../shaders/caster.wgsl")],
        );
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some(label),
            entries: &std::array::from_fn::<_, 4, _>(|i| BindGroupLayoutEntry {
                binding: i as u32,
                visibility: ShaderStages::COMPUTE,
                ty: BindingType::Buffer {
                    ty: BufferBindingType::Storage { read_only: i < 2 },
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }),
        });
        let paint = oxel_path::Surfaces::new(device);
        let pipeline = compute(
            device,
            &module,
            label,
            "expand",
            &[Some(&layout), Some(&paint.layout)],
        );
        Self {
            pipeline,
            layout,
            pending: vec![],
            paint,
        }
    }

    fn run(&mut self, cmd: &mut CommandEncoder) {
        if self.pending.is_empty() {
            return;
        }
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Two sides for rays"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&self.pipeline);
        pass.set_bind_group(1, &self.paint.group, &[]);
        for (group, work) in self.pending.drain(..) {
            pass.set_bind_group(0, &group, &[]);
            pass.dispatch_workgroups(work, 1, 1);
        }
    }
}

/// A moving mesh will be requested again after it changes. Mirror-only
/// meshes have a small, separate allowance and can arrive over several draws.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Build {
    Still,
    Moving,
    Scenery,
}

impl Casters {
    pub(crate) fn admit(&mut self, build: Build, count: usize) -> bool {
        if build != Build::Scenery {
            return self.queue.admit(count);
        }
        let Some(left) = self.scenery.checked_sub(count) else {
            return false;
        };
        self.scenery = left;
        true
    }
    /// A solid with an existing storage-readable buffer of u32 indices.
    pub fn indexed(
        &mut self,
        gpu: &Gpu,
        label: &str,
        corners: Corners<'_>,
        indices: &Buffer,
        count: u32,
    ) -> Caster {
        let triangles = Triangles {
            indices,
            vertices: corners.buffer,
            first: [0; 2],
            count,
            part: 0,
            kept: count,
            format: 0,
            tall: 1.,
        };
        self.mesh_caster(gpu, label, corners, triangles, Build::Still)
    }

    pub(crate) fn solid(
        &mut self,
        gpu: &Gpu,
        corners: Corners<'_>,
        indices: &Buffer,
        count: u32,
    ) -> Caster {
        self.mesh_caster(
            gpu,
            "Solid",
            corners,
            Triangles {
                indices,
                vertices: corners.buffer,
                first: [0; 2],
                count,
                part: 0,
                kept: count,
                format: 1,
                tall: 1.,
            },
            Build::Still,
        )
    }
    pub(crate) fn foliage(&mut self, device: &Device, coats: &Buffer, leaves: &TextureView) {
        self.expand.paint.foliage(device, coats, leaves);
    }

    /// Gather the pieces that cast shadows from the existing raster index
    /// buffer (COPY_SRC). A moving shape must be submitted with again().
    pub fn parts(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        corners: Corners<'_>,
        indices: &Buffer,
        ranges: impl IntoIterator<Item = std::ops::Range<u32>>,
        moving: bool,
    ) -> Caster {
        self.opaque_parts(gpu, cmd, corners, indices, ranges, (moving, None))
    }

    /// As [Self::parts], with linear colours indexed by the material ID
    /// of a textured model. Each colour includes its texture and tint.
    /// Each vehicle owns its caster even when the vertex buffer is shared.
    pub fn painted_parts(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        corners: Corners<'_>,
        indices: &Buffer,
        ranges: impl IntoIterator<Item = std::ops::Range<u32>>,
        paint: &[[f32; 3]],
    ) -> Caster {
        self.opaque_parts(gpu, cmd, corners, indices, ranges, (false, Some(paint)))
    }

    fn opaque_parts(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        corners: Corners<'_>,
        indices: &Buffer,
        ranges: impl IntoIterator<Item = std::ops::Range<u32>>,
        (moving, paint): (bool, Option<&[[f32; 3]]>),
    ) -> Caster {
        let ranges: Vec<_> = ranges.into_iter().filter(|r| !r.is_empty()).collect();
        let count: u32 = ranges.iter().map(|r| r.end - r.start).sum();
        let kept = gpu.device.create_buffer(&BufferDescriptor {
            label: Some("Opaque triangles"),
            size: 4 * u64::from(count.max(1)),
            usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let mut offset = 0;
        for range in ranges {
            let bytes = 4 * u64::from(range.end - range.start);
            cmd.copy_buffer_to_buffer(indices, 4 * u64::from(range.start), &kept, offset, bytes);
            offset += bytes;
        }
        let triangles = Triangles {
            indices: &kept,
            vertices: corners.buffer,
            first: [corners.first, 0],
            count,
            part: 0,
            kept: count,
            // Interleaved opaque parts: position, normal, UV, then RGBA.
            // Compact corners pack colour into one word. Skinned positions
            // carry no paint and use the visible material when available.
            format: match corners.stride {
                36 => 2,
                72 => 3,
                _ => 0,
            },
            tall: 1.,
        };
        let build = if moving { Build::Moving } else { Build::Still };
        self.coloured_caster(gpu, "Opaque parts", corners, triangles, build, paint)
    }

    pub(crate) fn mesh_caster(
        &mut self,
        gpu: &Gpu,
        label: &str,
        corners: Corners<'_>,
        triangles: Triangles<'_>,
        build: Build,
    ) -> Caster {
        self.coloured_caster(gpu, label, corners, triangles, build, None)
    }

    fn coloured_caster(
        &mut self,
        gpu: &Gpu,
        label: &str,
        corners: Corners<'_>,
        triangles: Triangles<'_>,
        build: Build,
        body: Option<&[[f32; 3]]>,
    ) -> Caster {
        let Triangles {
            indices,
            vertices,
            first: [corner, first],
            count,
            part,
            kept,
            format,
            tall,
        } = triangles;
        let device = &gpu.device;
        // The indirect path sees both windings without duplicating triangles.
        // Shared actor meshes also serve the back-face culling sun pass.
        let both = !self.path || !matches!(format, 1 | 4);
        let sides = if both { 2 } else { 1 };
        let len = (kept * sides).max(3);
        let paint = if self.path && format == 4 && part == 1 {
            self.expand.paint.tiled(kept / 3)
        } else if (self.path || matches!(format, 2 | 3)) && format != 0 {
            self.expand.paint.reserve(kept / 3, part == 2, both)
        } else {
            None
        };
        let material = paint.as_ref().map_or(0, |p| p.key());
        let faces = device.create_buffer(&BufferDescriptor {
            label: Some(label),
            size: u64::from(len) * 4,
            usage: BufferUsages::STORAGE | BufferUsages::BLAS_INPUT,
            mapped_at_creation: false,
        });
        if count != 0 {
            let stride = if format == 4 {
                11
            } else {
                corners.stride as u32 / 4
            };
            // Selection ends in a runtime array, so even a shape without
            // texture colours supplies one (absent) entry. Crowds have none, and say there
            // how tall they are.
            let last = if format == 4 { tall.to_bits() } else { 0 };
            let selection = [
                first, count, corner, part, 0, sides, material, format, stride, last,
            ];
            let mut swatches;
            let words = if let Some(palette) = body.filter(|p| !p.is_empty()) {
                swatches = Vec::with_capacity(9 + palette.len());
                swatches.extend_from_slice(&selection[..9]);
                swatches.extend(palette.iter().map(|rgb| {
                    let [r, g, b] = rgb.map(|c| (c.clamp(0., 1.).sqrt() * 255.).round() as u32);
                    r | (g << 8) | (b << 16) | (1 << 24)
                }));
                swatches.as_slice()
            } else {
                &selection[..]
            };
            let pick = util::DeviceExt::create_buffer_init(
                device,
                &util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytemuck::cast_slice(words),
                    usage: BufferUsages::STORAGE,
                },
            );
            let bindings = [indices, vertices, &pick, &faces].map(Buffer::as_entire_binding);
            self.expand.pending.push((
                group(device, &self.expand.layout, &bindings),
                count.div_ceil(3 * 64),
            ));
        }
        let flags = if build == Build::Moving {
            AccelerationStructureFlags::PREFER_FAST_BUILD
        } else {
            AccelerationStructureFlags::PREFER_FAST_TRACE
        };
        let mut caster = Caster::geometry(
            device,
            label,
            corners,
            Some((faces, IndexFormat::Uint32, len)),
            flags,
            part == 2 && material != 0,
        );
        caster.paint = paint;
        match build {
            Build::Still => self.again(&caster),
            Build::Moving => (),
            Build::Scenery => self.builds.push((caster.clone(), 0)),
        }
        caster
    }
}

/// Where actors put what throws a shadow.
pub struct Casters {
    expand: Expand,
    scene: Option<BindGroup>,
    builds: Vec<(Caster, u32)>,
    pub(crate) queue: oxel_path::Builds<(Caster, u32)>,
    scenery: usize,
    pub(crate) path: bool,
    places: Vec<(u64, TlasInstance)>,
    anchor: Location,
    /// Where each shape was a frame ago, by its name and which one of them it is.
    was: HashMap<(u64, u32), Affine3A>,
    now: HashMap<(u64, u32), Affine3A>,
    /// How many of each shape there are so far.
    count: HashMap<u64, u32>,
    /// Back to where things were a frame ago, one for all that stand still and one for each
    /// that moves.
    moves: Vec<Mat4>,
    crowned: bool,
}
impl Casters {
    /// Bind group 0 as passes have it that shade solids, see [`Kit::scene`](crate::Kit::scene).
    pub fn scene(&self) -> &BindGroup {
        self.scene.as_ref().expect("no frame yet")
    }
    /// A shape that stays as it is. Keep it and [`place`](Self::place) it in every frame.
    pub fn shape(
        &mut self,
        gpu: &Gpu,
        label: &str,
        corners: Corners<'_>,
        triangles: &[u32],
    ) -> Caster {
        let caster = Self::sheet(
            gpu,
            label,
            corners,
            triangles,
            AccelerationStructureFlags::PREFER_FAST_TRACE,
        );
        self.again(&caster);
        caster
    }
    /// A shape whose corners the card moves. [`Self::again`] takes them as they are then.
    pub fn moving(gpu: &Gpu, label: &str, corners: Corners<'_>, triangles: &[u32]) -> Caster {
        Self::sheet(
            gpu,
            label,
            corners,
            triangles,
            AccelerationStructureFlags::PREFER_FAST_BUILD,
        )
    }
    /// Rays from things pass through the back of a triangle, see `sun_rays.wgsl`. Things may be
    /// sheets, or wound either way, so they have each of theirs twice.
    fn sheet(
        gpu: &Gpu,
        label: &str,
        corners: Corners<'_>,
        triangles: &[u32],
        flags: AccelerationStructureFlags,
    ) -> Caster {
        let both = triangles
            .as_chunks::<3>()
            .0
            .iter()
            .flat_map(|&[a, b, c]| [a, b, c, a, c, b]);
        let mut both: Vec<u32> = both.collect();
        if both.is_empty() {
            both = vec![0; 3];
        }
        let faces = util::DeviceExt::create_buffer_init(
            &gpu.device,
            &util::BufferInitDescriptor {
                label: Some(label),
                contents: bytemuck::cast_slice(&both),
                usage: BufferUsages::BLAS_INPUT,
            },
        );
        Caster::new(
            &gpu.device,
            label,
            corners,
            Some((faces, IndexFormat::Uint32, both.len() as u32)),
            flags,
        )
    }
    /// Take the corners of a [`moving`](Self::moving) shape as they are when the commands of
    /// this frame have come so far.
    pub fn again(&mut self, shape: &Caster) {
        self.queue.request(shape.name, (shape.clone(), 0));
    }
    /// A shape is there in this frame, `at` from its own axes to those of the scene.
    pub fn place(&mut self, shape: &Caster, at: &Affine3A) {
        self.carry(shape, at, at);
    }
    /// Have [`Actors::crowns`](crate::Actors::crowns) draw in this frame. Without this its maps
    /// count as empty.
    pub fn crowned(&mut self) {
        self.crowned = true;
    }
    /// What never moves, for so many of all rays as `groups` has of [`GROUPS`]. While one shape
    /// turns into another, each has its share.
    pub(crate) fn share(&mut self, shape: &Caster, at: &Affine3A, groups: std::ops::Range<u32>) {
        self.put(shape, at, 0, groups.map(|group| 2 << group).sum());
    }
    /// The crown of a plant. Rays towards the sun pass through that, see
    /// [`Actors::crowns`](crate::Actors::crowns).
    pub(crate) fn crown(&mut self, shape: &Caster, at: &Affine3A) {
        self.put(shape, at, 0, CROWNS);
    }
    /// Scenery outside the range of diffuse light and sun shadows.
    pub(crate) fn reflected(&mut self, shape: &Caster, at: &Affine3A) {
        self.put(shape, at, 0, REFLECTED);
    }
    /// The same for a [`moving`](Self::moving) shape that is part of something that is now
    /// at `body`.
    pub fn carry(&mut self, shape: &Caster, at: &Affine3A, body: &Affine3A) {
        let nth = self.count.entry(shape.name).or_default();
        let key = (shape.name, *nth);
        *nth += 1;
        self.now.insert(key, *body);
        let moved = self
            .was
            .get(&key)
            .filter(|was| *was != body && self.moves.len() < MOVES);
        let slot = moved.map_or(0, |was| {
            self.moves.push(Mat4::from(*was * body.inverse()));
            self.moves.len() as u32 - 1
        });
        self.put(shape, at, slot, THINGS);
    }
    /// Forget the last frame, but not where things were in it.
    fn begin(&mut self, anchor: Location) {
        // At most sixteen new pairs of crown and trunk, built before
        // this draw's top-level structure, even if the main queue is full.
        self.scenery = 32;
        let shift = Vec3::from(self.anchor.relative_to(anchor).map(|v| v as f32));
        self.anchor = anchor;
        std::mem::swap(&mut self.was, &mut self.now);
        if shift != Vec3::ZERO {
            self.was
                .values_mut()
                .for_each(|at| at.translation += glam::Vec3A::from(shift));
        }
        self.now.clear();
        self.count.clear();
        self.moves.clear();
        self.moves.push(Mat4::IDENTITY);
        self.crowned = false;
    }
    /// Put a piece of the ground in its place.
    fn ground(&mut self, shape: &Caster, piece: &Piece, lit: bool) {
        let [x, z] = piece.corner;
        self.put(
            shape,
            &Affine3A::from_translation(Vec3::new(x, 0., z)),
            IS_GROUND | piece.slot,
            if lit { GROUND } else { REFLECTED },
        );
    }
    /// See `RAY_MOVES` in `shelter.wgsl` for `with`, and `RAY_IS_GROUND` in `sun_rays.wgsl`.
    fn put(&mut self, shape: &Caster, at: &Affine3A, with: u32, mask: u8) {
        let with = if self.path && with & IS_GROUND == 0 {
            shape.paint.as_ref().map_or(0, |paint| paint.key())
        } else {
            with
        };
        let [x, y, z] = [0, 1, 2].map(|k| Mat4::from(*at).row(k).to_array());
        let rows = std::array::from_fn(|i| [x, y, z][i / 4][i % 4]);
        self.places
            .push((shape.name, TlasInstance::new(&shape.blas, rows, with, mask)));
    }
}

/// What a ray may ask for, as in `rays.wgsl`.
const GROUND: u8 = 1;
const THINGS: u8 = 62;
const REFLECTED: u8 = 64;
const CROWNS: u8 = 128;
/// What a shape is. The bits below are for its moves, or for the number of the piece of the
/// ground where its vertices begin.
const IS_GROUND: u32 = 1 << 23;
/// Things that move, at most. More of them count as if they stood still.
pub(crate) const MOVES: usize = 1024;
/// Rays share themselves out over so many groups, and a thing is in the way of some of them or
/// of all.
pub(crate) const GROUPS: u32 = 5;
/// Corners of the triangles of a piece.
const FACES: usize = 6 * QUADS * QUADS;

/// All that says how a piece of the ground shows.
#[derive(Clone, Copy, PartialEq)]
struct Shown {
    /// Its number.
    slot: u32,
    quarters: u32,
    sides: u32,
    rim: [[u32; 2]; 2],
    /// How often its vertices have changed, and those of the piece that it turns into, where
    /// some of it has begun to.
    age: u32,
    parent: Option<(u32, [u32; 2], u32)>,
    /// How far it is from the observer, where that says how far it has turned, in steps too
    /// small to see.
    away: Option<[i32; 2]>,
    /// Which step of the weather it has got, while the picture is ahead of the land.
    weather: i64,
}
impl Shown {
    fn of(p: &Piece, ages: &[u32], weather: f64) -> Self {
        let long = QUADS as f32;
        let nearest = p
            .away
            .iter()
            .map(|a| a.max(-a - long).max(0.))
            .fold(0., f32::max);
        let farthest = p
            .away
            .iter()
            .map(|a| a.abs().max((a + long).abs()))
            .fold(0., f32::max);
        let [start, band] = p.turns;
        let begun = farthest > start;
        Self {
            slot: p.slot,
            quarters: p.quarters,
            sides: p.sides,
            rim: p.rim,
            age: ages[p.slot as usize],
            parent: p
                .parent
                .filter(|_| begun || p.sides != 0)
                .map(|(slot, at)| (slot, at, ages[slot as usize])),
            away: (begun && nearest < start + band)
                .then(|| p.away.map(|a| (32. * a / band).round() as i32)),
            // Each piece at another moment, or all would take a new shape in one frame.
            weather: (weather + 0.618 * f64::from(p.slot)).floor() as i64,
        }
    }
}

/// So many pieces that turn have a shape together, as many as 16 bits have numbers
/// for all their vertices. More of them have their own.
const TURNING: usize = 226;
/// The corners of the triangles of a piece by the numbers of its vertices.
fn squares(quarters: usize) -> impl Iterator<Item = usize> {
    (0..QUADS * QUADS).flat_map(move |i| {
        let (x, z) = (i % QUADS, i / QUADS);
        let quarter = x / (QUADS / 2) + 2 * (z / (QUADS / 2));
        let shows = quarters >> quarter & 1;
        [[0, 0], [0, 1], [1, 1], [0, 0], [1, 1], [1, 0]]
            .map(|[i, j]| shows * ((z + j) * (QUADS + 1) + x + i))
    })
}

/// Pieces that turn into coarser ones. They take another shape as the eye moves on. They are one
/// shape together, since each one takes the processor its time. A shape for each level would be
/// a ring, and rays inside would have to look into all of them.
struct Turning {
    caster: Caster,
    pieces: Vec<([f32; 2], Shown)>,
    /// Those of the last frame.
    had: Vec<([f32; 2], Shown)>,
}

/// A piece of the ground, and how rays find it.
struct Laid {
    caster: Caster,
    shown: Option<Shown>,
    /// The level and the first cell of the piece that it has the shape of.
    place: (u32, [i128; 2]),
    /// For how many pictures it has had an older shape than the piece.
    late: u32,
}
impl Laid {
    /// Rays may still meet the older shape, for it lies in the same place.
    fn stands_for(&self, place: (u32, [i128; 2]), shown: &Shown) -> bool {
        self.place == place && self.shown.is_some_and(|old| old.quarters == shown.quarters)
    }
}

/// A piece that has to take the shape that it shows now.
struct Turn<'a> {
    /// Pictures in which it did not get its turn.
    late: u32,
    piece: &'a Piece,
    lit: bool,
    shown: Shown,
}

type Tuning = ([[f32; 4]; 8], crate::picture::Relief, Road);
/// What [`Rays::lay`] needs to have the card put the ground where it shows.
pub(crate) struct Layer<'a> {
    pub pipeline: &'a ComputePipeline,
    pub layout: &'a BindGroupLayout,
    /// Group 0 without any shapes for rays.
    pub scene: &'a BindGroup,
    /// Group 3, the vertices of all pieces.
    pub ground: &'a BindGroup,
    pub mesh: &'a Mesh,
    /// See [`Weathered::ahead`](crate::weathered::Weathered::ahead).
    pub weather: f64,
    /// Of the look and of the picture, which give the ground its colours.
    pub tuning: Tuning,
    pub path: oxel_path::Settings,
}
/// The pieces to lay, and where their vertices go.
pub(crate) fn laid_layout(device: &Device) -> BindGroupLayout {
    let entry = |binding, read_only| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::COMPUTE,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Ground for rays"),
        entries: &[entry(4, true), entry(5, false)],
    })
}

#[derive(Clone, Copy)]
pub(crate) struct Shading<'a> {
    pub scene: &'a Tlas,
    pub ground: &'a Buffer,
    pub paint: &'a Buffer,
    pub leaves: &'a TextureView,
    pub grass: Option<&'a TextureView>,
}

/// All shapes of the ground and of the actors.
pub(crate) struct Rays {
    casters: Casters,
    tlas: Tlas,
    nothing: Tlas,
    /// Shape names in TLAS order, since instances keep the BLAS handle private.
    names: Vec<u64>,
    /// A picture has traced `tlas` as the one before had built it.
    reused: bool,
    /// How many shapes wait for the card to be done with them.
    #[cfg(test)]
    held: std::sync::Arc<std::sync::atomic::AtomicUsize>,
    ground: Vec<Option<Laid>>,
    faces: Buffer,
    /// Where each vertex of the ground shows, from the corner of its piece, and its mean colour.
    places: Option<Buffer>,
    turning: Option<Turning>,
    /// Triangles of so many pieces in a row as those have room for.
    many: Buffer,
    /// The pieces that take another shape.
    anew: Vec<Placed>,
    pieces: Stream,
    /// Which ground it has, and how often the vertices of each piece have changed.
    last: Last,
    tuning: Tuning,
    ages: Vec<u32>,
    pub grass: super::crowd_floor::Grass,
    pub complete: bool,
    /// It was complete once. From then on what has not got its turn yet keeps the shape that
    /// it had, or is missing if it is new. The light of the whole picture would jump twice if
    /// maps took over for a moment.
    steady: bool,
    linked: bool,
    /// Pieces that get their turn in one picture, instead of as many as the settings say.
    #[cfg(test)]
    pub few: Option<usize>,
}

impl Rays {
    /// Nothing on a card that cannot follow them.
    pub fn new(gpu: &Gpu) -> Option<Self> {
        if !gpu.rays {
            return None;
        }
        // The triangles of a piece for each choice of quarters. What does not show is in one point.
        let faces: Vec<u16> = (0..16).flat_map(squares).map(|at| at as u16).collect();
        let many: Vec<u16> = (0..TURNING)
            .flat_map(|k| squares(0b1111).map(move |at| (k * POSTS + at) as u16))
            .collect();
        let triangles = |label, corners: &[u16]| {
            let contents = bytemuck::cast_slice(corners);
            util::DeviceExt::create_buffer_init(
                &gpu.device,
                &util::BufferInitDescriptor {
                    label: Some(label),
                    contents,
                    usage: BufferUsages::BLAS_INPUT | BufferUsages::STORAGE,
                },
            )
        };
        let mut rays = Self {
            grass: super::crowd_floor::Grass::new(&gpu.device, false),
            casters: Casters {
                expand: Expand::new(&gpu.device),
                scene: None,
                builds: Vec::new(),
                queue: Default::default(),
                scenery: 0,
                path: false,
                places: Vec::new(),
                anchor: Location::ZERO,
                was: HashMap::new(),
                now: HashMap::new(),
                count: HashMap::new(),
                moves: Vec::new(),
                crowned: false,
            },
            tlas: room(&gpu.device, 1024),
            nothing: room(&gpu.device, 1),
            names: Vec::new(),
            reused: false,
            #[cfg(test)]
            held: Default::default(),
            ground: Vec::new(),
            faces: triangles("Triangles of a piece for rays", &faces),
            places: None,
            turning: None,
            many: triangles("Triangles of turning pieces for rays", &many),
            anew: Vec::new(),
            pieces: Stream::new(&gpu.device, "Pieces for rays", BufferUsages::STORAGE),
            last: Last::default(),
            tuning: Default::default(),
            ages: Vec::new(),
            complete: false,
            steady: false,
            linked: false,
            #[cfg(test)]
            few: None,
        };
        // A shader may not even look at one that was never built.
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        rays.build(gpu, &mut cmd);
        cmd.build_acceleration_structures([], [&rays.nothing]);
        gpu.queue.submit([cmd.finish()]);
        Some(rays)
    }
    /// `scene` is a group 0 without any of them, and `anchor` that of the frame.
    pub fn casters(&mut self, scene: &BindGroup, anchor: Location) -> &mut Casters {
        self.casters.scene = Some(scene.clone());
        self.casters.begin(anchor);
        self.casters.queue.begin(self.casters.path);
        &mut self.casters
    }
    pub fn paint(&self) -> &oxel_path::Surfaces {
        &self.casters.expand.paint
    }

    pub fn finish_actors(&mut self, gpu: &Gpu, cmd: &mut CommandEncoder) -> bool {
        let Casters {
            queue,
            builds,
            places,
            path,
            ..
        } = &mut self.casters;
        let whole = queue.take(builds);
        builds
            .iter()
            .for_each(|(c, _)| c.built.store(true, Ordering::Relaxed));
        if self.steady && !whole {
            let never = queue
                .waiting()
                .filter(|(c, _)| !c.built.load(Ordering::Relaxed));
            let never: HashSet<u64> = never.map(|(c, _)| c.name).collect();
            places.retain(|(name, _)| !never.contains(name));
        }
        self.complete = self.steady || self.complete && whole;
        self.steady |= self.complete && *path;
        self.casters.expand.paint.prepare(&gpu.device, cmd)
    }

    /// Whether everything is where it was a frame ago. Ask before [`Self::build`].
    pub fn rests(&self) -> bool {
        self.casters.moves.len() == 1
            && self.same_instances()
            && self.casters.builds.is_empty()
            && self.anew.is_empty()
    }
    // A stationary camera alone says nothing about a moved or replaced instance.
    fn same_instances(&self) -> bool {
        self.casters.places.len() == self.names.len()
            && self
                .casters
                .places
                .iter()
                .zip(&self.names)
                .zip(self.tlas.get())
                .all(|(((name, now), was), slot)| {
                    name == was
                        && slot.as_ref().is_some_and(|old| {
                            now.transform == old.transform
                                && now.mask == old.mask
                                && now.custom_data == old.custom_data
                        })
                })
    }
    /// Whether an actor has something for the maps of crowns.
    pub fn crowned(&self) -> bool {
        self.casters.crowned
    }
    /// See `moves` in `shelter.wgsl`.
    pub fn moves(&self) -> &[Mat4] {
        &self.casters.moves
    }
    /// What shaders ask. It is another one after [`Self::build`] has said so.
    pub fn tlas(&self) -> &Tlas {
        &self.tlas
    }
    /// The vertices of the ground as `LaidPost` in `frame.wgsl` has them, after [`Self::lay`].
    pub fn laid(&self) -> &Buffer {
        self.places.as_ref().expect("laid before")
    }
    /// Before laying the ground, or while writing these buffers, use
    /// the empty scene and inert bindings from its immutable index table.
    pub fn shading(&self, lit: bool) -> Shading<'_> {
        let (scene, ground, paint) = if lit && let Some(ground) = &self.places {
            (&self.tlas, ground, &self.paint().faces)
        } else {
            (&self.nothing, &self.faces, &self.faces)
        };
        Shading {
            scene,
            ground,
            paint,
            leaves: &self.paint().leaves,
            grass: lit.then_some(&self.grass.colour),
        }
    }
    /// For how many pictures some piece of the ground has had an older shape by now.
    #[cfg(test)]
    pub fn late(&self) -> u32 {
        let laid = self.ground.iter().flatten();
        laid.map(|l| l.late).max().unwrap_or(0)
    }
    /// Some pieces were never there.
    #[cfg(test)]
    pub fn lose(&mut self, which: impl Fn(usize) -> bool) {
        let all = self.ground.iter_mut().enumerate();
        all.filter(|(i, _)| which(*i)).for_each(|(_, l)| *l = None);
    }
    /// Lay all of the ground again: it has other colours.
    pub fn forget(&mut self) {
        self.last = Last::default();
    }
    pub fn resizes(&self, mesh: &Mesh) -> bool {
        self.places.is_none() || self.ground.len() != mesh.vertices.len() / POSTS
    }
    /// The ground as it is drawn, also where a piece turns into a coarser one: a shape that
    /// goes over to the next at once would throw another shadow from one frame to the next.
    /// Only what shows or throws a shadow on something that does, when the light goes `down`,
    /// or that is close beside it and so hides the sky from what shows.
    pub fn lay(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        layer: &Layer<'_>,
        eyes: &View,
        down: Vec3,
    ) {
        let mesh = layer.mesh;
        let count = mesh.vertices.len() / POSTS;
        if std::mem::replace(&mut self.tuning, layer.tuning) != layer.tuning {
            self.forget();
        }
        let changes = self.last.step(mesh);
        // The first frame with rays can be in orbit, with no pieces yet.
        if self.resizes(mesh) {
            let places = gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Ground for rays"),
                size: 16 * ((count + TURNING) * POSTS) as u64,
                usage: gpu.traced(),
                mapped_at_creation: false,
            });
            self.ground.clear();
            self.ground.resize_with(count, || None);
            let corners = Corners {
                buffer: &places,
                stride: 16,
                first: (count * POSTS) as u32,
                count: (TURNING * POSTS) as u32,
            };
            let faces = Some((
                self.many.clone(),
                IndexFormat::Uint16,
                (TURNING * FACES) as u32,
            ));
            let caster = Caster::new(
                &gpu.device,
                "Turning pieces of the ground",
                corners,
                faces,
                AccelerationStructureFlags::PREFER_FAST_BUILD,
            );
            self.turning = Some(Turning {
                caster,
                pieces: Vec::new(),
                had: Vec::new(),
            });
            self.places = Some(places);
            self.ages = vec![0; count];
        }
        let ages = &mut self.ages;
        match changes {
            Changes::Nothing => {}
            Changes::Some => mesh
                .renewed()
                .for_each(|slot| ages[slot as usize] = ages[slot as usize].wrapping_add(1)),
            Changes::All => ages.iter_mut().for_each(|age| *age = age.wrapping_add(1)),
        }
        self.casters.path = layer.path.samples != 0;
        #[cfg_attr(not(test), expect(unused_mut, reason = "tests do with fewer"))]
        let mut path = layer.path;
        #[cfg(test)]
        if let Some(few) = self.few {
            path.patches = few;
        }
        let mut budget = oxel_path::Budget::new(path);
        self.anew.clear();
        let turning = self.turning.as_mut().expect("made beside the ground");
        std::mem::swap(&mut turning.pieces, &mut turning.had);
        turning.pieces.clear();
        let low = mesh
            .pieces
            .iter()
            .filter(|p| eyes.shows(p, 0.))
            .map(|p| p.reach[0])
            .fold(f32::INFINITY, f32::min);
        // A mirror can show a hill anywhere in the resident terrain,
        // including behind the eye and outside the sun's shadow frustum.
        let mut scenery = oxel_path::Budget::new(path);
        let place = |p: &Piece| {
            let [x, z] = p.corner.map(f64::from);
            (p.level, mesh.anchor.translated([x, 0., z]).cell)
        };
        // What has another shape by now: first the new ones, then those whose older shape may
        // stay for a while.
        let [mut come, mut wait] = [const { Vec::<Turn<'_>>::new() }; 2];
        for piece in mesh.pieces.iter().filter(|p| p.quarters != 0) {
            let lit = eyes.shows(piece, BESIDE) || eyes.shaded_by(piece, down, low);
            if !lit && !self.casters.path {
                continue;
            }
            let shown = Shown::of(piece, &self.ages, layer.weather);
            if lit
                && shown.away.is_some()
                && shown.quarters == 0b1111
                && turning.pieces.len() < TURNING
            {
                self.anew
                    .push(Placed::to(piece, count + turning.pieces.len()));
                turning.pieces.push((piece.corner, shown));
                continue;
            }
            let slot = &self.ground[piece.slot as usize];
            let turn = |late| Turn {
                late,
                piece,
                lit,
                shown,
            };
            match slot {
                Some(laid) if laid.shown == Some(shown) => {
                    self.casters.ground(&laid.caster, piece, lit)
                }
                Some(old) if self.steady && old.stands_for(place(piece), &shown) => {
                    wait.push(turn(old.late))
                }
                _ => come.push(turn(0)),
            }
        }
        let most = path.patches;
        // A jump to another place. Rather one change to maps and back than a scene full of
        // holes, or than thousands of shapes in one picture.
        let holes = come.iter().filter(|turn| turn.lit).count();
        self.steady &= !self.casters.path || holes <= 2 * most;
        // Those that have waited longest come first, and then the finest.
        wait.sort_by_key(|turn| std::cmp::Reverse(turn.late));
        for (lit, allowance) in [(true, &mut budget), (false, &mut scenery)] {
            // A part of the turns is theirs, however many new ones come in every picture.
            let mut mine = wait.iter().filter(|turn| turn.lit == lit);
            let first: Vec<_> = mine.by_ref().take(most.div_ceil(4)).collect();
            let new = come.iter().filter(|turn| turn.lit == lit);
            for (turn, stands) in (first.into_iter().map(|turn| (turn, true)))
                .chain(new.map(|turn| (turn, false)))
                .chain(mine.map(|turn| (turn, true)))
            {
                let piece = turn.piece;
                // Light would come in where a piece is missing.
                let gets = allowance.take() || !stands && self.steady && lit;
                let slot = &mut self.ground[piece.slot as usize];
                if !gets {
                    if let Some(old) = slot.as_mut().filter(|_| stands) {
                        old.late += 1;
                        self.casters.ground(&old.caster, piece, lit);
                    }
                    continue;
                }
                let laid = slot.get_or_insert_with(|| Laid {
                    caster: Caster::new(
                        &gpu.device,
                        "Piece of the ground",
                        Corners {
                            buffer: self.places.as_ref().expect("ground vertices"),
                            stride: 16,
                            first: piece.slot * POSTS as u32,
                            count: POSTS as u32,
                        },
                        Some((self.faces.clone(), IndexFormat::Uint16, FACES as u32)),
                        AccelerationStructureFlags::PREFER_FAST_BUILD,
                    ),
                    shown: None,
                    place: place(piece),
                    late: 0,
                });
                (laid.shown, laid.place, laid.late) = (Some(turn.shown), place(piece), 0);
                self.anew.push(Placed::to(piece, piece.slot as usize));
                self.casters
                    .builds
                    .push((laid.caster.clone(), piece.quarters * FACES as u32));
                self.casters.ground(&laid.caster, piece, lit);
            }
        }
        self.complete = budget.complete();
        let Turning {
            caster,
            pieces,
            had,
        } = turning;
        if !pieces.is_empty() {
            if pieces == had {
                self.anew.retain(|p| p.goes() < count);
            } else {
                caster.size.vertex_count = (pieces.len() * POSTS) as u32;
                caster.size.index_count = Some((pieces.len() * FACES) as u32);
                self.casters.builds.push((caster.clone(), 0));
            }
            self.casters.put(
                caster,
                &Affine3A::IDENTITY,
                IS_GROUND | count as u32,
                GROUND,
            );
        }
        let Some(places) = self.places.as_ref().filter(|_| !self.anew.is_empty()) else {
            return;
        };
        self.pieces.write(gpu, bytemuck::cast_slice(&self.anew));
        let own = gpu.device.create_bind_group(&BindGroupDescriptor {
            label: Some("Ground for rays"),
            layout: layer.layout,
            entries: &[
                BindGroupEntry {
                    binding: 4,
                    resource: self.pieces.buffer.as_entire_binding(),
                },
                BindGroupEntry {
                    binding: 5,
                    resource: places.as_entire_binding(),
                },
            ],
        });
        const LABEL: &str = "Ground for rays";
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some(LABEL),
            timestamp_writes: meter.compute(LABEL),
        });
        pass.set_pipeline(layer.pipeline);
        pass.set_bind_group(0, layer.scene, &[]);
        pass.set_bind_group(1, &own, &[]);
        pass.set_bind_group(3, layer.ground, &[]);
        pass.dispatch_workgroups(17, self.anew.len() as u32, 1);
    }
    /// Build what is new and put all in its place. Tells whether the shaders need another group.
    pub fn build(&mut self, gpu: &Gpu, cmd: &mut CommandEncoder) -> bool {
        self.casters.expand.run(cmd);
        if self.linked
            && !self.names.is_empty()
            && self.casters.builds.is_empty()
            && self.same_instances()
        {
            self.casters.places.clear();
            self.reused = true;
            return false;
        }
        let Casters {
            builds,
            places,
            path,
            ..
        } = &mut self.casters;
        let entries: Vec<_> = builds
            .iter()
            .map(|(c, first)| BlasBuildEntry {
                blas: &c.blas,
                geometry: BlasGeometries::TriangleGeometries(vec![BlasTriangleGeometry {
                    size: &c.size,
                    vertex_buffer: &c.corners,
                    first_vertex: c.first,
                    vertex_stride: c.stride,
                    index_buffer: c.faces.as_ref(),
                    first_index: c.faces.is_some().then_some(*first),
                    transform_buffer: None,
                    transform_buffer_offset: None,
                }]),
            })
            .collect();
        // The TLAS must never refer to a BLAS that has not been built.
        // During warm-up raster lighting binds the permanent empty scene.
        if !self.complete && *path {
            cmd.build_acceleration_structures(&entries, []);
            places.clear();
            builds.clear();
            self.linked = false;
            return false;
        }
        self.linked = true;
        let count = places.len();
        let grown = count > self.tlas.get().len();
        if grown {
            self.tlas = room(&gpu.device, count.next_power_of_two() as u32);
            self.names.clear();
        }
        let slots = self
            .tlas
            .get_mut_slice(0..count.max(self.names.len()))
            .expect("room for all places");
        self.names.clear();
        let reused = std::mem::take(&mut self.reused);
        let mut left = Vec::new();
        let mut places = places.drain(..);
        for slot in slots {
            let next = places.next().map(|(name, instance)| {
                self.names.push(name);
                instance
            });
            let before = std::mem::replace(slot, next);
            if reused {
                left.extend(before);
            }
        }
        // wgpu 30 keeps shapes until the picture that built the scene is done, not those that
        // reuse it. Building the same scene again would free what the card may still trace. The
        // last picture has been submitted by now, so this waits for it.
        if !left.is_empty() {
            #[cfg(test)]
            let held = {
                self.held.store(left.len(), Ordering::Relaxed);
                self.held.clone()
            };
            gpu.queue.on_submitted_work_done(move || {
                drop(left);
                #[cfg(test)]
                held.store(0, Ordering::Relaxed);
            });
        }
        cmd.build_acceleration_structures(&entries, [&self.tlas]);
        drop(entries);
        builds.clear();
        grown
    }
}

/// What lies up to so many metres beside the picture is among the shapes too, since it hides the
/// sky from what shows. Things farther off hide little of it.
pub(crate) const BESIDE: f32 = 20.;

fn room(device: &Device, places: u32) -> Tlas {
    device.create_tlas(&CreateTlasDescriptor {
        label: Some("What throws a shadow"),
        max_instances: places,
        flags: AccelerationStructureFlags::PREFER_FAST_TRACE,
        update_mode: AccelerationStructureUpdateMode::Build,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn picture(rays: &mut Rays, gpu: &Gpu, shape: &Caster) -> usize {
        rays.casters.begin(Location::ZERO);
        rays.casters.queue.begin(false);
        rays.casters.place(shape, &Affine3A::IDENTITY);
        let mut cmd = gpu.device.create_command_encoder(&Default::default());
        rays.finish_actors(gpu, &mut cmd);
        rays.build(gpu, &mut cmd);
        let held = rays.held.load(Ordering::Relaxed);
        gpu.queue.submit([cmd.finish()]);
        held
    }

    #[test]
    fn a_shape_stays_until_the_pictures_that_trace_it_are_done() {
        let Ok(gpu) = Gpu::new(&Instance::default(), None) else {
            return;
        };
        let Some(mut rays) = Rays::new(&gpu) else {
            return;
        };
        let corners: [[f32; 3]; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let corners = util::DeviceExt::create_buffer_init(
            &gpu.device,
            &util::BufferInitDescriptor {
                label: Some("Triangle"),
                contents: bytemuck::cast_slice(&corners),
                usage: BufferUsages::BLAS_INPUT | BufferUsages::STORAGE,
            },
        );
        let shape = |rays: &mut Rays| {
            let corners = Corners {
                buffer: &corners,
                stride: 12,
                first: 0,
                count: 3,
            };
            rays.casters.shape(&gpu, "Triangle", corners, &[0, 1, 2])
        };
        let mut now = shape(&mut rays);
        for _ in 0..100 {
            assert_eq!(
                picture(&mut rays, &gpu, &now),
                0,
                "wgpu holds what it builds"
            );
            assert_eq!(picture(&mut rays, &gpu, &now), 0);
            assert!(rays.reused);
            now = shape(&mut rays);
            assert_eq!(
                picture(&mut rays, &gpu, &now),
                1,
                "freed while it is traced"
            );
            gpu.wait().unwrap();
            assert_eq!(rays.held.load(Ordering::Relaxed), 0, "never freed");
        }
    }

    /// A crowd of new shapes took rays away from the whole picture until all were built, and
    /// it flashed between two kinds of light.
    #[test]
    fn new_shapes_wait_for_their_turn_without_a_change_of_light() {
        let Ok(gpu) = Gpu::new(&Instance::default(), None) else {
            return;
        };
        let Some(mut rays) = Rays::new(&gpu) else {
            return;
        };
        let corners: [[f32; 3]; 3] = [[0., 0., 0.], [1., 0., 0.], [0., 1., 0.]];
        let corners = util::DeviceExt::create_buffer_init(
            &gpu.device,
            &util::BufferInitDescriptor {
                label: Some("Triangle"),
                contents: bytemuck::cast_slice(&corners),
                usage: BufferUsages::BLAS_INPUT | BufferUsages::STORAGE,
            },
        );
        rays.casters.path = true;
        let mut shapes = Vec::new();
        // How many come with each picture, and how many rays meet in it.
        for (come, meets, complete) in [(1, 1, true), (100, 65, true), (0, 101, true)] {
            rays.casters.begin(Location::ZERO);
            rays.casters.queue.begin(true);
            for _ in 0..come {
                let corners = Corners {
                    buffer: &corners,
                    stride: 12,
                    first: 0,
                    count: 3,
                };
                shapes.push(rays.casters.shape(&gpu, "Triangle", corners, &[0, 1, 2]));
            }
            // One that has a shape already may show that for a while.
            rays.casters.again(&shapes[0]);
            for shape in &shapes {
                rays.casters.place(shape, &Affine3A::IDENTITY);
            }
            // As Rays::lay leaves it with all of the ground.
            rays.complete = true;
            let mut cmd = gpu.device.create_command_encoder(&Default::default());
            rays.finish_actors(&gpu, &mut cmd);
            assert_eq!(rays.complete, complete, "{come} shapes come");
            rays.build(&gpu, &mut cmd);
            gpu.queue.submit([cmd.finish()]);
            assert_eq!(rays.names.len(), meets, "{come} shapes come");
        }
        gpu.wait().unwrap();
    }
}
