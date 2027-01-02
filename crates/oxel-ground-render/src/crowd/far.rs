//! GPU-culled distant wood band beyond `woods.far` (up to `woods.horizon`), reusing `Crowd`'s
//! pipelines, textures, and `Detail::Distant` meshes with zero per-tree CPU work per frame.
use super::{
    CUTS, Instance, Page, Pictures, Pipelines, PrevInstance, Shape, Space, coarser, sides,
};
use crate::{
    Gpu, Scene,
    gpu::Stream,
    make::{self, READ, UNIFORM, WRITE},
};
use bytemuck::{Pod, Zeroable};
use glam::Vec4;
use half::f16;
use oxel_ground::Location;
use std::collections::HashMap;
use wgpu::*;

const FAR_WGSL: &str = include_str!("../../shaders/crowd_far.wgsl");
/// Shapes supported in the distant wood indirect table (matches the 10-bit shape field).
const MAX_SHAPES: usize = 1024;
/// Maximum trees processed by one compute workgroup (`16 * 64` threads).
const CHUNK_MAX: u32 = 1024;
/// Tiles before the horizon over which distant trees fade out.
const FADE_TILES: u32 = 4;
/// Maximum visible distant trees emitted in one frame (about 26 MB GPU working set).
const MAX_VISIBLE: usize = 131_072;
/// Initial resident tree capacity when the first far tile arrives (grows on demand).
const INITIAL_TREES: usize = 32_768;
/// Bytes per `DrawIndexedIndirectArgs`.
const DRAW_BYTES: u64 = 20;

/// One distant tree packed into 16 bytes for GPU culling and instancing.
#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
pub struct FarTree {
    /// Local X in low 16 bits, local Z in high 16 bits (`0..65535` across tile width).
    pub xz: u32,
    /// Ground elevation at foot, metres.
    pub ground_y: f32,
    /// `f16` across stretch (low 16) and up stretch (high 16).
    pub stretch: u32,
    /// `shape` (bits `0..10`), `yaw` (`10..18`), `tint` (`18..26`), `sky` (`26..32`).
    pub packed: u32,
}
impl FarTree {
    /// Pack a tree for a distant tile (`looks = [yaw, tint, sky]`). Returns `None` if `shape >= 1024`.
    pub fn pack(
        xz: [u16; 2],
        ground_y: f32,
        stretch: [f32; 2],
        shape: usize,
        looks: [u8; 3],
    ) -> Option<Self> {
        if shape >= 1024 {
            return None;
        }
        let across = u32::from(f16::from_f32(stretch[0]).to_bits());
        let up = u32::from(f16::from_f32(stretch[1]).to_bits());
        let [yaw, tint, sky] = looks;
        let sky6 = u32::from(sky >> 2) & 63;
        Some(Self {
            xz: u32::from(xz[0]) | (u32::from(xz[1]) << 16),
            ground_y,
            stretch: across | (up << 16),
            packed: (shape as u32 & 1023)
                | (u32::from(yaw) << 10)
                | (u32::from(tint) << 18)
                | (sky6 << 26),
        })
    }
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FarView {
    sides: [Vec4; 4],
    eye_range: Vec4,
    eye_more: Vec4,
    wind: Vec4,
    prev_wind: Vec4,
    prev_origin: Vec4,
    flags: Vec4,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FarChunk {
    origin: [f32; 2],
    first: u32,
    count: u32,
    bounds: [f32; 4],
    motion: Vec4,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct FarShape {
    size: [f32; 4],
    lod: [f32; 4],
    indices: [u32; 4],
    mesh: [u32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PickedFar {
    chunk_idx: u32,
    tree_idx: u32,
    keep: f32,
    grows: f32,
}

pub(super) struct TileSlot {
    origin: Location,
    first: u32,
    count: u32,
    bounds: [f32; 4],
    motion: Vec4,
}

#[derive(Clone)]
pub(super) struct FarPipelines {
    pick: ComputePipeline,
    offsets: ComputePipeline,
    sort: ComputePipeline,
    layout: BindGroupLayout,
}

impl FarPipelines {
    pub(super) fn new(device: &Device) -> Self {
        let module = crate::gpu::shader(device, "Distant wood compute", &[FAR_WGSL]);
        let layout = make::buffers(
            device,
            "Distant wood",
            ShaderStages::COMPUTE,
            &[UNIFORM, READ, READ, READ, WRITE, WRITE, WRITE, WRITE, WRITE],
        );
        let pipe =
            |label, entry| crate::gpu::compute(device, &module, label, entry, &[Some(&layout)]);
        Self {
            pick: pipe("Pick distant trees", "far_pick"),
            offsets: pipe("Offset distant trees", "far_offsets"),
            sort: pipe("Sort distant trees", "far_sort"),
            layout,
        }
    }
}

pub(super) struct FarGpu {
    pipelines: FarPipelines,
    view: Buffer,
    chunks: Stream,
    trees: Buffer,
    trees_cap: usize,
    shapes: Buffer,
    counts: Buffer,
    picked: Buffer,
    indirect: Buffer,
    instances: Buffer,
    pub(super) prev_instances: Buffer,
    compute_group: Option<BindGroup>,
    draw_group: Option<BindGroup>,
}

/// The bounds of `MotionBounds::around` for a standing tree, factored by what changes each
/// frame so a gust uploads no tile. None when unbounded.
fn motion(shape: &Shape, scale: f32, up: f32) -> Option<Vec4> {
    let level = shape.levels.last().expect("a distant level");
    let arm = if shape.motion.arm == 0. {
        0.
    } else {
        let grows = level.least.sqrt().recip();
        shape.motion.arm * scale * (grows - 1.).max(1.)
    };
    let inv = (shape.high * up).max(1e-3).recip();
    let hang = shape.motion.hang * up;
    let t = (hang * inv).max(1.);
    let reach = shape.radius * scale + shape.middle * up + hang;
    let out = Vec4::new(
        arm,
        t * t + 2. * t * inv * (reach + arm),
        inv * t * t * t,
        reach,
    );
    out.is_finite().then_some(out)
}

/// Distant wood store and GPU indirect pipeline owned by [`super::Crowd`].
#[derive(Default)]
pub(super) struct FarBand {
    pub(super) tiles: HashMap<[i128; 2], TileSlot>,
    /// Room for their trees.
    space: Space,
    pub(super) tile_side: f32,
    pub(super) wind: [f32; 4],
    prev_wind: [f32; 4],
    pub(super) laden: f32,
    has_prev: bool,
    /// Of the chunks on the card, None when the tiles changed since.
    last_anchor: Option<Location>,
    prev_anchor: Option<Location>,
    next_anchor: Option<Location>,
    chunk_count: u32,
    num_shapes: usize,
    pub(super) ready: bool,
    pending: bool,
    pub(super) pipelines: Option<FarPipelines>,
    pub(super) gpu: Option<FarGpu>,
}

impl FarBand {
    pub(super) fn invalidate_draw_group(&mut self) {
        if let Some(gpu) = &mut self.gpu {
            gpu.draw_group = None;
        }
    }
    pub(super) fn reset(&mut self) {
        self.has_prev = false;
        self.prev_anchor = None;
    }
    pub(super) fn clear(&mut self) {
        *self = Self {
            tile_side: self.tile_side,
            wind: self.wind,
            prev_wind: self.prev_wind,
            laden: self.laden,
            pipelines: self.pipelines.take(),
            gpu: self.gpu.take(),
            ..Default::default()
        };
    }
    pub(super) fn remove_tile(&mut self, tile: [i128; 2]) {
        if let Some(slot) = self.tiles.remove(&tile) {
            self.space.give(slot.first.into(), slot.count.into());
            self.last_anchor = None;
        }
    }
    pub(super) fn set_tile(
        &mut self,
        gpu: &Gpu,
        tile: [i128; 2],
        origin: Location,
        trees: &[FarTree],
        shapes: &[Shape],
    ) {
        self.remove_tile(tile);
        if trees.is_empty() {
            return;
        }
        if !gpu
            .device
            .features()
            .contains(Features::INDIRECT_FIRST_INSTANCE)
        {
            return;
        }
        let pipelines = self
            .pipelines
            .get_or_insert_with(|| FarPipelines::new(&gpu.device));
        let state = self.gpu.get_or_insert_with(|| FarGpu::new(gpu, pipelines));
        let count = trees.len() as u32;
        let first = self.space.alloc(count.into(), u64::MAX);
        let first = first.expect("room without an end") as u32;
        let needed = (first + count) as usize;
        if needed > state.trees_cap {
            state.grow_trees(gpu, needed);
        }
        gpu.queue.write_buffer(
            &state.trees,
            u64::from(first) * size_of::<FarTree>() as u64,
            bytemuck::cast_slice(trees),
        );
        // The plane at the side of an inclined camera depends on
        // altitude too. Bound the actual crowns once, on upload.
        let (mut lo, mut hi, mut extent) = (f32::INFINITY, f32::NEG_INFINITY, 0_f32);
        let mut sweep = Vec4::ZERO;
        let mut bounded = true;
        for t in trees {
            let Some(shape) = shapes.get((t.packed & 1023) as usize) else {
                continue;
            };
            let across = f16::from_bits(t.stretch as u16).to_f32();
            let up = f16::from_bits((t.stretch >> 16) as u16).to_f32();
            if across.min(up) <= 0. {
                continue;
            }
            let scale = across.max(up);
            let radius = shape.radius * scale;
            if let Some(m) = motion(shape, scale, up) {
                sweep = sweep.max(m);
            } else {
                bounded = false;
            }
            let middle = t.ground_y + shape.middle * up;
            lo = lo.min(middle - radius);
            hi = hi.max(middle + radius);
            extent = extent.max(radius);
        }
        let (bounds, motion) = if bounded && hi >= lo {
            ([0.5 * (lo + hi), 0.5 * (hi - lo), extent, 0.], sweep)
        } else {
            // Negative motion.x skips frustum plane tests without inf/NaN arithmetic.
            ([0.; 4], Vec4::new(-1., 0., 0., 0.))
        };
        self.tiles.insert(
            tile,
            TileSlot {
                origin,
                first,
                count,
                bounds,
                motion,
            },
        );
        self.last_anchor = None;
    }

    pub(super) fn prepare(
        &mut self,
        gpu: &Gpu,
        scene: &Scene<'_>,
        shapes: &[Shape],
        tables: Option<&[Stream; 4]>,
        pictures: Option<&Pictures>,
        look: Option<&Pipelines>,
    ) {
        self.ready = false;
        self.pending = false;
        if self.tiles.is_empty() || shapes.is_empty() {
            return;
        }
        let (Some(state), Some(tables), Some(pictures), Some(look)) =
            (&mut self.gpu, tables, pictures, look)
        else {
            return;
        };
        let lens = scene.lens;
        if self.last_anchor != Some(lens.anchor) {
            let mut chunks = Vec::with_capacity(self.tiles.len());
            for slot in self.tiles.values() {
                let rel = slot.origin.relative_to(lens.anchor);
                let origin = [rel[0] as f32, rel[2] as f32];
                let mut offset = 0u32;
                while offset < slot.count {
                    let take = (slot.count - offset).min(CHUNK_MAX);
                    chunks.push(FarChunk {
                        origin,
                        first: slot.first + offset,
                        count: take,
                        bounds: slot.bounds,
                        motion: slot.motion,
                    });
                    offset += take;
                }
            }
            let grew = state
                .chunks
                .reserve(&gpu.device, chunks.len() * size_of::<FarChunk>());
            state.chunks.write(gpu, bytemuck::cast_slice(&chunks));
            if grew {
                state.compute_group = None;
            }
            self.chunk_count = chunks.len() as u32;
            self.last_anchor = Some(lens.anchor);
        }
        if self.chunk_count == 0 {
            return;
        }
        let num_shapes = shapes.len().min(MAX_SHAPES);
        let mut packed_shapes = [FarShape::zeroed(); MAX_SHAPES];
        for (i, shape) in shapes.iter().take(num_shapes).enumerate() {
            let Some(level) = shape.levels.last() else {
                continue;
            };
            let solid_count = level.cuts[0][CUTS];
            let leaf_count = level.cuts[1][CUTS];
            let [base_vertex, first_index] = level.first;
            packed_shapes[i] = FarShape {
                size: [shape.middle, shape.radius, shape.high, level.whole],
                lod: [level.least, 0., 0., 0.],
                indices: [
                    solid_count,
                    first_index,
                    leaf_count,
                    first_index + solid_count,
                ],
                mesh: [base_vertex, level.page as u32, 0, 0],
            };
        }
        gpu.queue.write_buffer(
            &state.shapes,
            0,
            bytemuck::cast_slice(&packed_shapes[..num_shapes]),
        );

        let horizon = scene
            .settings
            .picture
            .woods
            .horizon
            .max(scene.settings.picture.woods.far) as f32;
        let fade_start = (horizon - FADE_TILES as f32 * self.tile_side)
            .max(scene.settings.picture.woods.far as f32);
        let prev_origin = self.prev_anchor.map_or([0.; 3], |prev| {
            prev.relative_to(lens.anchor).map(|v| v as f32)
        });
        let has_prev = f32::from(u8::from(self.has_prev && !scene.settings.cut));
        let yaw_scale = std::f32::consts::TAU / f32::from(u8::MAX);
        let view = FarView {
            sides: sides(lens),
            eye_range: Vec4::new(lens.eye.x, lens.eye.z, yaw_scale, horizon),
            eye_more: Vec4::new(
                lens.eye.y,
                coarser(scene) * lens.pixel_at(1.),
                self.tile_side.max(1.),
                self.chunk_count as f32,
            ),
            wind: Vec4::from_array(self.wind),
            prev_wind: Vec4::from_array(self.prev_wind),
            prev_origin: Vec4::new(self.laden, prev_origin[0], prev_origin[1], prev_origin[2]),
            flags: Vec4::new(has_prev, MAX_VISIBLE as f32, num_shapes as f32, fade_start),
        };
        self.next_anchor = Some(lens.anchor);
        gpu.queue
            .write_buffer(&state.view, 0, bytemuck::bytes_of(&view));

        let _ = state.compute_group.get_or_insert_with(|| {
            crate::gpu::group(
                &gpu.device,
                &state.pipelines.layout,
                &[
                    state.view.as_entire_binding(),
                    state.chunks.buffer.as_entire_binding(),
                    state.trees.as_entire_binding(),
                    state.shapes.as_entire_binding(),
                    state.counts.as_entire_binding(),
                    state.picked.as_entire_binding(),
                    state.indirect.as_entire_binding(),
                    state.instances.as_entire_binding(),
                    state.prev_instances.as_entire_binding(),
                ],
            )
        });
        if state.draw_group.is_none() {
            let tables = [
                tables[0].buffer.as_entire_binding(),
                tables[1].buffer.as_entire_binding(),
                state.prev_instances.as_entire_binding(),
                tables[3].buffer.as_entire_binding(),
            ];
            state.draw_group = Some(look.coats(&gpu.device, tables, pictures.views.each_ref()));
        }

        self.num_shapes = num_shapes;
        self.ready = true;
        self.pending = true;
    }

    pub(super) fn issue(&mut self, cmd: &mut CommandEncoder, meter: &mut crate::Meter) {
        if !self.pending {
            return;
        }
        self.pending = false;
        let Some(state) = &self.gpu else {
            return;
        };
        let Some(compute_group) = state.compute_group.as_ref() else {
            return;
        };
        cmd.clear_buffer(&state.counts, 0, None);
        let timed = meter.compute("Distant wood cull");
        let mut pass = make::compute_pass(cmd, "Distant wood cull", timed);
        pass.set_bind_group(0, compute_group, &[]);
        pass.set_pipeline(&state.pipelines.pick);
        const ROW: u32 = 32768;
        let count = self.chunk_count;
        pass.dispatch_workgroups(count.min(ROW), count.div_ceil(ROW), 1);
        pass.set_pipeline(&state.pipelines.offsets);
        pass.dispatch_workgroups((self.num_shapes as u32).div_ceil(64), 1, 1);
        pass.set_pipeline(&state.pipelines.sort);
        let trees = (self.space.end as u32).min(MAX_VISIBLE as u32);
        pass.dispatch_workgroups(trees.div_ceil(64), 1, 1);
    }

    pub(super) fn finish_picture(&mut self) {
        self.prev_wind = self.wind;
        self.prev_anchor = self.next_anchor.take();
        self.has_prev = self.ready;
    }

    pub(super) fn draw(
        &self,
        pass: &mut RenderPass<'_>,
        steps: &[(bool, RenderPipeline)],
        pages: &[Page],
        shapes: &[Shape],
        motion: Option<&BindGroup>,
    ) {
        if !self.ready {
            return;
        }
        let Some(state) = &self.gpu else {
            return;
        };
        let Some(draw_group) = motion.or(state.draw_group.as_ref()) else {
            return;
        };
        pass.set_bind_group(1, draw_group, &[]);
        pass.set_vertex_buffer(1, state.instances.slice(..));
        let mut page = None;
        for (cut_out, pipeline) in steps {
            let part = usize::from(*cut_out);
            pass.set_pipeline(pipeline);
            for (s, shape) in shapes.iter().take(self.num_shapes).enumerate() {
                let Some(level) = shape.levels.last() else {
                    continue;
                };
                if level.cuts[part][CUTS] == 0 {
                    continue;
                }
                if page != Some(level.page) {
                    page = Some(level.page);
                    let p = &pages[level.page];
                    pass.set_vertex_buffer(0, p.corners.slice(..));
                    pass.set_index_buffer(p.indices.slice(..), IndexFormat::Uint32);
                }
                let draw_slot = (2 * s + part) as u64;
                pass.draw_indexed_indirect(&state.indirect, draw_slot * DRAW_BYTES);
            }
        }
    }
}

impl FarGpu {
    fn new(gpu: &Gpu, pipelines: &FarPipelines) -> Self {
        let device = &gpu.device;
        let buf = |label, size: usize, usage| make::buffer(device, label, size as u64, usage);
        let counts_size = (2 + 2 * MAX_SHAPES) * size_of::<u32>();
        Self {
            pipelines: pipelines.clone(),
            view: buf(
                "Distant wood view",
                size_of::<FarView>(),
                BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            ),
            chunks: Stream::new(device, "Distant wood chunks", BufferUsages::STORAGE),
            trees: tree_buffer(device, INITIAL_TREES),
            trees_cap: INITIAL_TREES,
            shapes: buf(
                "Distant wood shapes",
                MAX_SHAPES * size_of::<FarShape>(),
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            ),
            counts: buf(
                "Distant wood counts",
                counts_size,
                BufferUsages::STORAGE | BufferUsages::COPY_DST,
            ),
            picked: buf(
                "Distant wood picked",
                MAX_VISIBLE * size_of::<PickedFar>(),
                BufferUsages::STORAGE,
            ),
            indirect: buf(
                "Distant wood indirect",
                2 * MAX_SHAPES * DRAW_BYTES as usize,
                BufferUsages::STORAGE | BufferUsages::INDIRECT,
            ),
            instances: buf(
                "Distant wood instances",
                MAX_VISIBLE * size_of::<Instance>(),
                BufferUsages::STORAGE | BufferUsages::VERTEX,
            ),
            prev_instances: buf(
                "Distant wood prev instances",
                MAX_VISIBLE * size_of::<PrevInstance>(),
                BufferUsages::STORAGE,
            ),
            compute_group: None,
            draw_group: None,
        }
    }

    fn grow_trees(&mut self, gpu: &Gpu, needed: usize) {
        let cap = needed.next_power_of_two().max(self.trees_cap * 2);
        let next = tree_buffer(&gpu.device, cap);
        let mut cmd = gpu
            .device
            .create_command_encoder(&CommandEncoderDescriptor {
                label: Some("Grow distant wood trees"),
            });
        cmd.copy_buffer_to_buffer(
            &self.trees,
            0,
            &next,
            0,
            (self.trees_cap * size_of::<FarTree>()) as u64,
        );
        gpu.queue.submit([cmd.finish()]);
        self.trees = next;
        self.trees_cap = cap;
        self.compute_group = None;
    }
}

fn tree_buffer(device: &Device, cap: usize) -> Buffer {
    let usage = BufferUsages::STORAGE | BufferUsages::COPY_DST | BufferUsages::COPY_SRC;
    let size = (cap * size_of::<FarTree>()) as u64;
    make::buffer(device, "Distant wood trees", size, usage)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn free_spans_coalesce_and_reclaim_high_water_mark() {
        let mut space = Space::default();
        let mut live = Vec::new();
        for round in 0..200u32 {
            for k in 0..12u32 {
                let n = 17 + ((round * 7 + k * 13) % 97);
                let first = space.alloc(n.into(), u64::MAX).unwrap();
                live.push((first, u64::from(n)));
            }
            // Free half in mixed order to exercise left, right, and double-sided coalescing.
            let mut i = 0;
            while i < live.len() {
                let (f, c) = live.swap_remove(i);
                space.give(f, c);
                i += 1;
            }
        }
        for (f, c) in live {
            space.give(f, c);
        }
        assert_eq!(space.end, 0);
        assert!(space.holes.is_empty());
    }
}
