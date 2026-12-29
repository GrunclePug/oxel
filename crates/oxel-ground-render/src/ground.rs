//! The pieces of the ground on the graphics card: their vertices stay where they are, and
//! each pass draws those that it can see.
mod spill;

use super::gpu::*;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec3, Vec4};
use oxel_ground::{Mesh, POSTS, Piece, QUADS, Vertex};
use std::ops::Range;
use wgpu::*;

/// Squares along a quarter of a piece, and corners of its triangles.
const HALF: usize = QUADS / 2;
const QUARTER: u32 = (6 * HALF * HALF) as u32;
/// Nearby vertices go up together, with what lies between them.
const GAP: usize = 24;

/// What went to the card for the ground of a frame.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct MeshUpload {
    pub vertices: usize,
    pub writes: usize,
}

/// The terrain supplies ten vectors, a packed normal, snow coverage, liquid depth and the clock of the weather. Keep every offset explicit
/// so changing a field or adding padding cannot silently corrupt the GPU inputs.
fn vertex_bytes(v: &[Vertex]) -> &[u8] {
    const _: fn(&Vertex) -> f32 = |v| v.liquid;
    const _: fn(&Vertex) -> u32 = |v| v.label_normal;
    const _: fn(&Vertex) -> [u16; 2] = |v| v.coverage;
    const _: () = {
        use std::mem::offset_of;
        assert!(size_of::<Vertex>() == 176);
        assert!(offset_of!(Vertex, position) == 0 && offset_of!(Vertex, water) == 12);
        assert!(offset_of!(Vertex, normal) == 16 && offset_of!(Vertex, asphalt) == 28);
        assert!(offset_of!(Vertex, water_normal) == 32 && offset_of!(Vertex, bedrock) == 44);
        assert!(offset_of!(Vertex, material) == 48 && offset_of!(Vertex, soil) == 64);
        assert!(
            offset_of!(Vertex, sediment) == 80
                && offset_of!(Vertex, transport) == 96
                && offset_of!(Vertex, overburden) == 108
        );
        assert!(offset_of!(Vertex, snow) == 112 && offset_of!(Vertex, plants) == 116);
        assert!(offset_of!(Vertex, snow_swe) == 120 && offset_of!(Vertex, moisture) == 124);
        assert!(
            offset_of!(Vertex, flow) == 128
                && offset_of!(Vertex, compaction) == 136
                && offset_of!(Vertex, rut) == 140
        );
        assert!(offset_of!(Vertex, substrate) == 144 && offset_of!(Vertex, snow_transport) == 152);
        assert!(offset_of!(Vertex, label_normal) == 160);
        assert!(offset_of!(Vertex, coverage) == 164);
        assert!(offset_of!(Vertex, liquid) == 168 && offset_of!(Vertex, weather) == 172);
    };
    bytemuck::cast_slice(v)
}

/// A piece as `PostCorner` in `ground.wgsl` has it.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
pub(crate) struct Placed {
    place: [f32; 4],
    away: [f32; 4],
    ids: [u32; 4],
}
impl Placed {
    /// The same with where it goes in `laid_posts`.
    pub fn to(p: &Piece, place: usize) -> Self {
        let mut own = Self::of(p);
        own.place[3] = place as f32;
        own
    }
    pub fn goes(&self) -> usize {
        self.place[3] as usize
    }
    fn of(p: &Piece) -> Self {
        let (parent, [x, z]) = p.parent.unwrap_or_default();
        let [[x0, x1], [z0, z1]] = p.rim;
        Self {
            place: [p.corner[0], p.corner[1], p.step, 0.],
            away: [p.away[0], p.away[1], p.turns[0], p.turns[1]],
            ids: [
                p.slot,
                parent,
                p.sides | x << 4 | z << 8,
                x0 | x1 << 5 | z0 << 10 | z1 << 15,
            ],
        }
    }
}
/// How the pipelines read a [`Placed`].
pub(crate) fn placed_layout() -> VertexBufferLayout<'static> {
    const ATTRS: [VertexAttribute; 3] = vertex_attr_array![0=>Float32x4,1=>Float32x4,2=>Uint32x4];
    VertexBufferLayout {
        array_stride: size_of::<Placed>() as u64,
        step_mode: VertexStepMode::Instance,
        attributes: &ATTRS,
    }
}
/// The layout of group 3, the vertices of all pieces.
pub(crate) fn layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Vertices of the ground"),
        entries: &[BindGroupLayoutEntry {
            binding: 0,
            visibility: ShaderStages::VERTEX | ShaderStages::COMPUTE,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: true },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}

/// What a pass can see: four planes with that on their upper side.
#[derive(Clone, Copy)]
pub(crate) struct View([Vec4; 4]);
impl View {
    /// Everything between the four sides of a picture.
    pub fn of(m: &Mat4) -> Self {
        let [x, y, w] = [0, 1, 3].map(|k| m.row(k));
        Self([w + x, w - x, w + y, w - y])
    }
    /// Everything over and below a square of the map, by two of its corners.
    pub fn over(low: Vec2, high: Vec2) -> Self {
        let (x, z) = (Vec4::X, Vec4::Z);
        Self([
            x - Vec4::W * low.x,
            Vec4::W * high.x - x,
            z - Vec4::W * low.y,
            Vec4::W * high.y - z,
        ])
    }
    /// Whether some of a piece may show, if that lies `beside` metres farther to a side.
    pub fn shows(&self, p: &Piece, beside: f32) -> bool {
        self.meets(p, beside, Vec3::ZERO)
    }
    /// Whether some of a piece may show or lies on the way of the light to something that does,
    /// which goes `down`, not under a height of `low`.
    pub fn shaded_by(&self, p: &Piece, down: Vec3, low: f32) -> bool {
        self.meets(
            p,
            bent(p),
            (p.reach[1] + MORE - low).max(0.) / (-down.y).max(1e-3) * down,
        )
    }
    /// The same for all that a piece passes when it moves that `way`.
    fn meets(&self, p: &Piece, beside: f32, way: Vec3) -> bool {
        let half = 0.5 * QUADS as f32 * p.step;
        let middle = Vec3::new(
            p.corner[0] + half,
            0.5 * (p.reach[0] + p.reach[1]),
            p.corner[1] + half,
        );
        let wide = Vec3::new(
            half + beside,
            0.5 * (p.reach[1] - p.reach[0]) + MORE,
            half + beside,
        );
        self.0.iter().all(|plane| {
            let across = plane.truncate();
            across.dot(middle) + plane.w + across.abs().dot(wide) + across.dot(way).max(0.) >= 0.
        })
    }
}
/// A fragment can move either way within the relief. Include pieces that reach
/// the eye's sphere even if their centre lies outside it.
pub(crate) fn in_reach(p: &Piece, eye: Vec3, reach: f32) -> bool {
    let side = QUADS as f32 * p.step;
    let [x, z] = p.corner;
    let low = Vec3::new(x, p.reach[0] - MORE, z);
    let high = Vec3::new(x + side, p.reach[1] + MORE, z + side);
    eye.distance_squared(eye.clamp(low, high)) < reach * reach
}
/// Since the mesh was made snow may have fallen, and waves ride on its water [m].
const MORE: f32 = 3.;
/// How far from its place light finds a point under water that lies as deep as that, at
/// most. It bends there, see `water_unbent` in `pool.wgsl`.
const BENT: f32 = 8.;
fn bent(p: &Piece) -> f32 {
    if p.wet == 0 {
        0.
    } else {
        BENT * (p.reach[1] - p.reach[0])
    }
}

/// The pieces that a pass draws: those that show as a whole, and those of which a quarter
/// does, for each of the four.
#[derive(Clone)]
pub(crate) struct Seen([Range<u32>; 5]);
impl Seen {
    pub fn is_empty(&self) -> bool {
        self.0.iter().all(Range::is_empty)
    }
}

/// Which picture of which world something holds.
#[derive(Default)]
pub(crate) struct Last(Option<(u64, u64, usize)>);
/// What of the vertices is new since then.
#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum Changes {
    Nothing,
    /// What the mesh says.
    Some,
    All,
}
impl Last {
    pub fn step(&mut self, mesh: &Mesh) -> Changes {
        let key = (mesh.owner(), mesh.revision, mesh.vertices.len());
        match self.0.replace(key) {
            Some(last) if last == key => Changes::Nothing,
            // The revision goes up by one per update, so nothing was missed.
            Some(last) if last == (key.0, key.1.wrapping_sub(1), key.2) => Changes::Some,
            _ => Changes::All,
        }
    }
}

pub(crate) struct Ground {
    posts: Stream,
    placed: Stream,
    corners: Buffer,
    group: BindGroup,
    previous: Last,
    /// Room for the pieces of all passes of a frame, and for those of one.
    room: Vec<Placed>,
    picked: Vec<u32>,
    /// Per-slot wetness bit for conservative LOD-morph parent checks.
    wet_slots: Vec<bool>,
    /// Per-slot loose soil or snow bit so bare rock keeps hardware per-sample MSAA depth.
    relief_slots: Vec<bool>,
    spills: spill::Spills,
}

fn slot_has_relief(vertices: &[Vertex], slot: usize) -> bool {
    let first = slot * POSTS;
    let Some(chunk) = vertices.get(first..first + POSTS) else {
        return false;
    };
    chunk
        .iter()
        .any(|v| v.soil.iter().any(|&s| s > 0.) || v.snow > 0. || v.coverage[1] > 0)
}

impl Ground {
    pub fn new(gpu: &Gpu, layout: &BindGroupLayout) -> Self {
        let device = &gpu.device;
        // Quarter by quarter. The diagonal of a square runs from its low to its high corner.
        let mut corners: Vec<u16> = Vec::with_capacity(4 * QUARTER as usize);
        for quarter in 0..4 {
            let first = [quarter & 1, quarter >> 1].map(|k| k * HALF);
            for (x, z) in
                (0..HALF).flat_map(|z| (0..HALF).map(move |x| (first[0] + x, first[1] + z)))
            {
                let at = |i: usize, j: usize| ((z + j) * (QUADS + 1) + x + i) as u16;
                corners.extend([at(0, 0), at(0, 1), at(1, 1), at(0, 0), at(1, 1), at(1, 0)]);
            }
        }
        let corners = util::DeviceExt::create_buffer_init(
            device,
            &util::BufferInitDescriptor {
                label: Some("Triangles of a piece"),
                contents: bytemuck::cast_slice(&corners),
                usage: BufferUsages::INDEX,
            },
        );
        let posts = Stream::new(device, "Vertices of the ground", BufferUsages::STORAGE);
        let group = group(device, layout, &[posts.buffer.as_entire_binding()]);
        Self {
            posts,
            placed: Stream::new(device, "Pieces of the ground", BufferUsages::VERTEX),
            corners,
            group,
            previous: Last::default(),
            room: Vec::new(),
            picked: Vec::new(),
            wet_slots: Vec::new(),
            relief_slots: Vec::new(),
            spills: spill::Spills::default(),
        }
    }
    /// Take all vertices again.
    pub fn reset(&mut self) {
        self.previous = Last::default();
    }
    /// Bring the vertices up to date.
    pub fn upload(&mut self, gpu: &Gpu, layout: &BindGroupLayout, mesh: &Mesh) -> MeshUpload {
        let mut stats = MeshUpload::default();
        let changes = self.previous.step(mesh);
        if changes == Changes::Nothing {
            return stats;
        }
        self.spills.changed(mesh, changes);
        if changes == Changes::All {
            if self
                .posts
                .reserve(&gpu.device, size_of_val(&mesh.vertices[..]))
            {
                self.group = group(
                    &gpu.device,
                    layout,
                    &[self.posts.buffer.as_entire_binding()],
                );
            }
            self.posts.write(gpu, vertex_bytes(&mesh.vertices));
            let slots = mesh.vertices.len() / POSTS;
            self.relief_slots.clear();
            self.relief_slots
                .extend((0..slots).map(|slot| slot_has_relief(&mesh.vertices, slot)));
            return MeshUpload {
                vertices: mesh.vertices.len(),
                writes: 1,
            };
        }
        let slots = mesh.vertices.len() / POSTS;
        if self.relief_slots.len() != slots {
            self.relief_slots.resize(slots, false);
        }
        let mut ranges = mesh.changed.iter().cloned().peekable();
        while let Some(mut span) = ranges.next() {
            while let Some(next) = ranges.next_if(|r| r.start <= span.end + GAP) {
                span.end = next.end;
            }
            if !span.is_empty() && slots > 0 {
                let first = span.start / POSTS;
                let last = ((span.end - 1) / POSTS).min(slots - 1);
                for (offset, has) in self.relief_slots[first..=last].iter_mut().enumerate() {
                    *has = slot_has_relief(&mesh.vertices, first + offset);
                }
            }
            stats.vertices += span.len();
            stats.writes += 1;
            gpu.queue.write_buffer(
                &self.posts.buffer,
                (span.start * size_of::<Vertex>()) as u64,
                vertex_bytes(&mesh.vertices[span]),
            );
        }
        stats
    }
    /// Group 3, all vertices on the card.
    pub fn group(&self) -> &BindGroup {
        &self.group
    }
    /// Begin to tell which pieces the passes of a frame see.
    pub fn begin(&mut self) {
        self.room.clear();
    }
    /// The pieces that a pass can see, and of those only what `which` says by their place in
    /// the list. They keep their order, the finest first.
    pub fn see(&mut self, pieces: &[Piece], view: View, which: impl Fn(usize) -> bool) -> Seen {
        self.pick(pieces, |i, p| which(i) && view.shows(p, 0.), |p| p.quarters)
    }
    /// Partition visible pieces into those that write relief depth and those that keep
    /// hardware per-sample triangle depth.
    pub fn see_relief(
        &mut self,
        pieces: &[Piece],
        view: View,
        need: impl Fn(&Piece, bool) -> bool,
    ) -> [Seen; 2] {
        let relief = std::mem::take(&mut self.relief_slots);
        let has = |p: &Piece| {
            relief.get(p.slot as usize).copied().unwrap_or(false)
                || p.parent
                    .is_some_and(|(slot, _)| relief.get(slot as usize).copied().unwrap_or(false))
        };
        let pair = [true, false].map(|with| {
            self.pick(
                pieces,
                |_, p| need(p, has(p)) == with && view.shows(p, 0.),
                |p| p.quarters,
            )
        });
        self.relief_slots = relief;
        pair
    }
    /// Only the visible quarters of pieces that carry water or morph into a wet parent.
    pub fn see_wet(&mut self, pieces: &[Piece], view: View) -> Seen {
        let max_slot = pieces
            .iter()
            .map(|p| p.slot as usize + 1)
            .max()
            .unwrap_or(0);
        self.wet_slots.clear();
        self.wet_slots.resize(max_slot, false);
        for p in pieces {
            if p.wet != 0 {
                self.wet_slots[p.slot as usize] = true;
            }
        }
        let wet_slots = std::mem::take(&mut self.wet_slots);
        let parent_wet = |p: &Piece| {
            p.parent
                .is_some_and(|(slot, _)| wet_slots.get(slot as usize).copied().unwrap_or(false))
        };
        let seen = self.pick(
            pieces,
            |_, p| ((p.wet & p.quarters) != 0 || parent_wet(p)) && view.shows(p, 0.),
            |p| {
                if parent_wet(p) {
                    p.quarters
                } else {
                    p.quarters & p.wet
                }
            },
        );
        self.wet_slots = wet_slots;
        seen
    }
    /// Those that throw a shadow into a map of the sun.
    pub fn shade(&mut self, pieces: &[Piece], sun: &Mat4) -> Seen {
        let view = View::of(sun);
        self.pick(pieces, |_, p| view.shows(p, bent(p)), |p| p.quarters)
    }
    fn pick(
        &mut self,
        pieces: &[Piece],
        which: impl Fn(usize, &Piece) -> bool,
        mask: impl Fn(&Piece) -> u32,
    ) -> Seen {
        self.picked.clear();
        self.picked.extend(
            (0..pieces.len())
                .filter(|&i| which(i, &pieces[i]))
                .map(|i| i as u32),
        );
        // Most pieces show as a whole, and those at the edge of a finer level in quarters.
        let draws = std::array::from_fn(|k| {
            let first = self.room.len() as u32;
            let picked = self
                .picked
                .iter()
                .map(|&i| (i as usize, &pieces[i as usize]));
            self.room.extend(
                picked
                    .filter(|(_, p)| {
                        let shown = mask(p);
                        if k == 0 {
                            shown == 0b1111
                        } else {
                            shown != 0b1111 && shown >> (k - 1) & 1 != 0
                        }
                    })
                    .map(|(i, p)| Placed::to(p, i)),
            );
            first..self.room.len() as u32
        });
        Seen(draws)
    }
    /// Preserve the quarter and material batches. The post index breaks ties.
    pub fn near_first(&mut self, pieces: &[Piece], seen: &Seen, eye: Vec3) {
        for range in &seen.0 {
            self.room[range.start as usize..range.end as usize].sort_unstable_by_key(|placed| {
                let i = placed.goes();
                let p = &pieces[i];
                let half = QUADS as f32 * p.step * 0.5;
                let middle = Vec3::new(
                    p.corner[0] + half,
                    (p.reach[0] + p.reach[1]) * 0.5,
                    p.corner[1] + half,
                );
                (eye.distance_squared(middle).to_bits(), i)
            });
        }
    }
    /// A partial patch may use several quarter draws. Count the submitted pieces.
    pub fn count(
        &self,
        out: &mut crate::Visibility,
        pieces: &[Piece],
        eye: [&Seen; 2],
        shadows: &[Seen],
    ) {
        let mut all = crate::Amount::default();
        for p in pieces {
            all.pieces += if p.quarters == 15 {
                1
            } else {
                u64::from(p.quarters.count_ones())
            };
            all.triangles += u64::from(p.quarters.count_ones() * QUARTER / 3);
        }
        let amounts = |s: &Seen| {
            let whole = s.0[0].len() as u64;
            let parts = s.0[1..].iter().map(|r| r.len() as u64).sum::<u64>();
            crate::Amount {
                pieces: whole + parts,
                triangles: (4 * whole + parts) * u64::from(QUARTER / 3),
            }
        };
        let record = |count: &mut crate::Count, drew: crate::Amount| {
            count.drawn += drew;
            count.record(
                false,
                all.pieces - drew.pieces,
                all.triangles - drew.triangles,
            );
        };
        let mut main = amounts(eye[0]);
        main += amounts(eye[1]);
        record(&mut out.eye, main);
        for shadow in shadows {
            record(&mut out.shadow, amounts(shadow));
        }
    }
    /// Hand what all passes see to the card.
    pub fn finish(&mut self, gpu: &Gpu) {
        self.placed.write(gpu, bytemuck::cast_slice(&self.room));
    }
    pub fn candidates(&self, list: &mut crate::Candidates, pieces: &[Piece], seen: &Seen) {
        for (k, range) in seen.0.iter().enumerate() {
            let indices = if k == 0 {
                0..4 * QUARTER
            } else {
                (k as u32 - 1) * QUARTER..k as u32 * QUARTER
            };
            for i in range.clone() {
                let piece = &pieces[self.room[i as usize].goes()];
                let half = 0.5 * QUADS as f32 * piece.step;
                let [low, high] = piece.reach;
                let centre = Vec3::new(
                    piece.corner[0] + half,
                    0.5 * (low + high),
                    piece.corner[1] + half,
                );
                let extent = Vec3::new(half, 0.5 * (high - low) + MORE, half);
                list.add(centre, extent, indices.clone(), 0, i);
            }
        }
    }
    pub fn draw(&self, p: &mut RenderPass<'_>, seen: &Seen) {
        self.selected(p, seen, None);
    }
    fn bind_terrain(&self, p: &mut RenderPass<'_>) {
        p.set_bind_group(3, &self.group, &[]);
        p.set_vertex_buffer(0, self.placed.buffer.slice(..));
        p.set_index_buffer(self.corners.slice(..), IndexFormat::Uint16);
    }
    pub fn selected(
        &self,
        p: &mut RenderPass<'_>,
        seen: &Seen,
        mut draws: Option<&mut crate::Indirect<'_>>,
    ) {
        self.bind_terrain(p);
        let corners =
            std::iter::once(0..4 * QUARTER).chain((0..4).map(|q| q * QUARTER..(q + 1) * QUARTER));
        for (corners, pieces) in corners
            .zip(&seen.0)
            .filter(|(_, pieces)| !pieces.is_empty())
        {
            if let Some(d) = &mut draws {
                d.draw(p, pieces.len());
            } else {
                p.draw_indexed(corners, 0, pieces.clone());
            }
        }
    }
}

/// Re-evaluate only the pieces in the camera lists, with exactly the drawing
/// shader's weather, level transitions and waves. One writer per slot even
/// when several quarters of a piece or several views were drawn.
pub(crate) struct History {
    heights: Stream,
    pieces: Stream,
    list: Vec<Placed>,
    previous: Vec<Option<Piece>>,
    next: Vec<Option<Piece>>,
    owner: u64,
    anchor: oxel_ground::Location,
    read: BindGroup,
    save: BindGroup,
}
pub(crate) fn history_layout(device: &Device, save: bool) -> BindGroupLayout {
    let entry = |binding| BindGroupLayoutEntry {
        binding,
        visibility: if save {
            ShaderStages::COMPUTE
        } else {
            ShaderStages::VERTEX
        },
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage {
                read_only: !save || binding == 0,
            },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let entries = [entry(0), entry(1)];
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Drawn terrain"),
        entries: &entries[..if save { 2 } else { 1 }],
    })
}
impl History {
    pub fn new(device: &Device, layouts: &super::Layouts) -> Self {
        let heights = Stream::new(device, "Last drawn elevations", BufferUsages::STORAGE);
        let pieces = Stream::new(device, "Pieces drawn", BufferUsages::STORAGE);
        let read = group(device, &layouts.past, &[heights.buffer.as_entire_binding()]);
        let save = group(
            device,
            &layouts.save,
            &[
                pieces.buffer.as_entire_binding(),
                heights.buffer.as_entire_binding(),
            ],
        );
        Self {
            heights,
            pieces,
            list: vec![],
            previous: vec![],
            next: vec![],
            owner: 0,
            anchor: Default::default(),
            read,
            save,
        }
    }
    pub fn prepare(
        &mut self,
        gpu: &Gpu,
        layouts: &super::Layouts,
        ground: &mut Ground,
        mesh: &Mesh,
    ) {
        let changed = self
            .heights
            .reserve(&gpu.device, mesh.vertices.len() * size_of::<[f32; 4]>());
        if changed {
            self.read = group(
                &gpu.device,
                &layouts.past,
                &[self.heights.buffer.as_entire_binding()],
            );
        }
        if changed || self.owner != mesh.owner() {
            self.previous.clear();
        }
        self.list.clear();
        self.next.clear();
        self.next
            .resize(mesh.vertices.len() / oxel_ground::POSTS, None);
        let shift = self.anchor.relative_to(mesh.anchor).map(|v| v as f32);
        for draw in &mut ground.room {
            let p = mesh.pieces[draw.goes()];
            let slot = p.slot as usize;
            let same = self.previous.get(slot).copied().flatten().is_some_and(|q| {
                p.level == q.level
                    && p.rim == q.rim
                    && p.sides == q.sides
                    && p.quarters == q.quarters
                    && p.corner == [q.corner[0] + shift[0], q.corner[1] + shift[2]]
            });
            if same {
                draw.ids[3] |= 1 << 31;
            }
            if self.next[slot].replace(p).is_none() {
                self.list.push(*draw);
            }
        }
        let data = bytemuck::cast_slice(&self.list);
        if self.pieces.reserve(&gpu.device, data.len()) || changed {
            self.save = group(
                &gpu.device,
                &layouts.save,
                &[
                    self.pieces.buffer.as_entire_binding(),
                    self.heights.buffer.as_entire_binding(),
                ],
            );
        }
        self.pieces.write(gpu, data);
    }
    pub fn bind(&self, pass: &mut RenderPass<'_>) {
        pass.set_bind_group(1, &self.read, &[]);
    }
    pub fn finish(
        &mut self,
        cmd: &mut CommandEncoder,
        look: &ComputePipeline,
        lit: &BindGroup,
        ground: &Ground,
        mesh: &Mesh,
    ) {
        if !self.list.is_empty() {
            let mut p = cmd.begin_compute_pass(&ComputePassDescriptor {
                label: Some("Remember the drawn surface"),
                timestamp_writes: None,
            });
            p.set_pipeline(look);
            p.set_bind_group(0, lit, &[]);
            p.set_bind_group(1, &self.save, &[]);
            p.set_bind_group(3, ground.group(), &[]);
            p.dispatch_workgroups(17, self.list.len() as u32, 1);
        }
        self.anchor = mesh.anchor;
        self.owner = mesh.owner();
        std::mem::swap(&mut self.previous, &mut self.next);
    }
}
