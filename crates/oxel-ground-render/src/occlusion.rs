//! Conservative, two-pass occlusion of indexed instances in reverse Z.
//! Every instance keeps its number, including the one used for motion.
//! The only data sent back to the host are optional diagnostic totals.
use crate::{
    Amount, Ball, Gpu, Meter, Visibility,
    gpu::Stream,
    make::{at, bound, buffer, compute_pass},
};
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec3};
use std::{
    ops::Range,
    sync::{
        Arc, Mutex,
        atomic::{AtomicBool, Ordering},
    },
};
use wgpu::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Camera {
    clip: Mat4,
    eye: [f32; 4],
    size: [u32; 2],
    count: u32,
    history: u32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct BoxDraw {
    centre: [f32; 4],
    half_width: [f32; 4],
    args: [u32; 4],
}
#[derive(Default)]
pub struct Candidates(Vec<BoxDraw>, pub(crate) Option<[Buffer; 5]>);

impl Candidates {
    pub(crate) fn clear(&mut self) {
        self.0.clear();
        self.1 = None;
    }
    /// One item in the same order as the corresponding indirect draw.
    pub fn push(&mut self, ball: Ball, indices: Range<u32>, base: i32, instance: u32) {
        self.add(
            ball.centre,
            Vec3::splat(ball.radius),
            indices,
            base,
            instance,
        );
    }
    /// Animated geometry with no bounded pose still occupies its original slot.
    pub(crate) fn always(&mut self, indices: Range<u32>, base: i32, instance: u32) {
        self.add(Vec3::ZERO, Vec3::splat(-1.), indices, base, instance);
    }
    pub(crate) fn add(
        &mut self,
        centre: Vec3,
        half: Vec3,
        indices: Range<u32>,
        base: i32,
        instance: u32,
    ) {
        self.0.push(BoxDraw {
            centre: centre.extend(1.).to_array(),
            half_width: half.extend((indices.len() / 3) as f32).to_array(),
            args: [indices.len() as u32, indices.start, base as u32, instance],
        });
    }
}

const DRAW: u64 = size_of::<util::DrawIndexedIndirectArgs>() as u64;

/// A cursor over the current queue. Each call consumes one command per instance.
pub struct Indirect<'a> {
    commands: &'a Buffer,
    revealed: Option<&'a Buffer>,
    offset: u32,
    pub late: bool,
}
impl Indirect<'_> {
    pub fn draw(&mut self, p: &mut RenderPass<'_>, count: usize) {
        if count != 0 {
            for commands in std::iter::once(self.commands).chain(self.revealed) {
                let at = u64::from(self.offset) * DRAW;
                p.multi_draw_indexed_indirect(commands, at, count as u32);
            }
            self.offset += count as u32;
        }
    }
    pub(crate) fn mark(&self) -> u32 {
        self.offset
    }
    pub(crate) fn rewind(&mut self, to: u32) {
        self.offset = to;
    }
}

pub(crate) struct Pyramid {
    pub list: Candidates,
    pub size: [u32; 2],
    pub samples: u32,
    history: bool,
    // One depth per 4x4 tile, then 8x8, 16x16 and 32x32.
    camera: Buffer,
    depths: Buffer,
    pub totals: Buffer,
    input: Stream,
    output: [Stream; 2],
    look: Pipelines,
    tiles: BindGroup,
    groups: Option<[BindGroup; 2]>,
    bins: Option<([Buffer; 5], BindGroup)>,
}

pub(crate) struct Counters {
    read: Buffer,
    busy: Arc<AtomicBool>,
    counts: Arc<Mutex<Option<Visibility>>>,
}

fn bindings(
    device: &Device,
    pipeline: &ComputePipeline,
    items: &[BindGroupEntry<'_>],
) -> BindGroup {
    let layout = pipeline.get_bind_group_layout(0);
    bound(device, Some("Occlusion"), &layout, items)
}

#[derive(Clone)]
pub(crate) struct Pipelines {
    reduce: ComputePipeline,
    thin: ComputePipeline,
    tests: [ComputePipeline; 2],
}

impl Pipelines {
    pub fn new(device: &Device, samples: u32, bins: &str) -> Self {
        let code = include_str!("../shaders/occlusion.wgsl");
        let code = if samples == 1 {
            &code.replace("texture_depth_multisampled_2d", "texture_depth_2d")
        } else {
            code
        };
        let shader = crate::gpu::shader(
            device,
            "Occlusion",
            &[&format!("const SAMPLES={samples};"), code, bins],
        );
        let pipeline = |name| {
            Gpu::compute_pipeline(
                device,
                &ComputePipelineDescriptor {
                    label: Some(name),
                    layout: None,
                    module: &shader,
                    entry_point: Some(name),
                    compilation_options: Default::default(),
                    cache: None,
                },
            )
        };
        Self {
            reduce: pipeline("reduce"),
            thin: pipeline("thin"),
            tests: ["predict", "confirm"].map(pipeline),
        }
    }
}

impl Pyramid {
    pub fn new(
        device: &Device,
        pipelines: &Pipelines,
        size: [u32; 2],
        samples: u32,
        depth: &TextureView,
    ) -> Self {
        let make = |label, usage, size| buffer(device, label, size, usage);
        use BufferUsages as U;
        let camera = make(
            "Occlusion camera",
            U::UNIFORM | U::COPY_DST,
            size_of::<Camera>() as u64,
        );
        let [x, y] = size.map(|n| u64::from(n.div_ceil(32)));
        let depths = make("Farthest depths", U::STORAGE, x * y * (64 + 16 + 4 + 1) * 4);
        let tiles = bindings(
            device,
            &pipelines.reduce,
            &[
                at(0, camera.as_entire_binding()),
                at(1, depths.as_entire_binding()),
                at(2, BindingResource::TextureView(depth)),
            ],
        );
        Self {
            size,
            samples,
            camera,
            depths,
            look: pipelines.clone(),
            tiles,
            history: false,
            bins: None,
            input: Stream::new(device, "Occlusion boxes", U::STORAGE),
            output: ["First draws", "Revealed draws"]
                .map(|name| Stream::new(device, name, U::STORAGE | U::INDIRECT)),
            totals: make("Skipped", U::STORAGE | U::COPY_SRC | U::COPY_DST, 8),
            list: Default::default(),
            groups: None,
        }
    }

    pub fn predict(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        lens: &crate::camera::Lens,
    ) {
        let n = self.list.0.len();
        let camera = Camera {
            clip: lens.view_proj,
            eye: lens.eye.extend(1.).to_array(),
            size: self.size,
            count: n as u32,
            history: self.history.into(),
        };
        gpu.queue
            .write_buffer(&self.camera, 0, bytemuck::bytes_of(&camera));
        let bytes = bytemuck::cast_slice(&self.list.0);
        let mut changed = self.input.reserve(&gpu.device, bytes.len());
        self.input.write(gpu, bytes);
        for buf in &mut self.output {
            changed |= buf.reserve(&gpu.device, n * DRAW as usize);
        }
        if changed || self.groups.is_none() {
            let mut entries = vec![
                at(0, self.camera.as_entire_binding()),
                at(1, self.depths.as_entire_binding()),
                at(3, self.input.buffer.as_entire_binding()),
                at(4, self.output[0].buffer.as_entire_binding()),
            ];
            let first = bindings(&gpu.device, &self.look.tests[0], &entries);
            entries.extend([
                at(5, self.output[1].buffer.as_entire_binding()),
                at(6, self.totals.as_entire_binding()),
            ]);
            self.groups = Some([first, bindings(&gpu.device, &self.look.tests[1], &entries)]);
        }
        if let Some(buffers) = self.list.1.take() {
            if self.bins.as_ref().is_none_or(|(prev, _)| prev != &buffers) {
                let mut entries = vec![
                    at(0, self.camera.as_entire_binding()),
                    at(1, self.depths.as_entire_binding()),
                    at(6, self.totals.as_entire_binding()),
                ];
                entries.extend(
                    (7..)
                        .zip(&buffers)
                        .map(|(i, b)| at(i, b.as_entire_binding())),
                );
                let group = bindings(&gpu.device, &self.look.thin, &entries);
                self.bins = Some((buffers, group));
            }
        } else {
            self.bins = None;
        }
        cmd.clear_buffer(&self.totals, 0, None);
        self.test(cmd, meter, 0);
    }
    fn test(&self, cmd: &mut CommandEncoder, meter: &mut Meter, i: usize) {
        let label = ["Predict visibility", "Confirm visibility"][i];
        let mut p = compute_pass(cmd, label, meter.compute(label));
        p.set_pipeline(&self.look.tests[i]);
        p.set_bind_group(0, &self.groups.as_ref().expect("prepared draws")[i], &[]);
        p.dispatch_workgroups(self.list.0.len().div_ceil(64) as u32, 1, 1);
    }
    pub fn confirm(&mut self, cmd: &mut CommandEncoder, meter: &mut Meter) {
        let mut p = compute_pass(cmd, "Depth pyramid", meter.compute("Depth pyramid"));
        p.set_pipeline(&self.look.reduce);
        p.set_bind_group(0, &self.tiles, &[]);
        let [x, y] = self.size.map(|n| n.div_ceil(32));
        p.dispatch_workgroups(x, y, 1);
        drop(p);
        self.history = true;
        self.test(cmd, meter, 1);
        if let Some((_, group)) = &self.bins {
            let mut p = compute_pass(cmd, "Filter plants", meter.compute("Filter plants"));
            p.set_pipeline(&self.look.thin);
            p.set_bind_group(0, group, &[]);
            p.dispatch_workgroups(256, 1, 1);
        }
    }
    pub fn draws(&self, late: bool) -> Indirect<'_> {
        Indirect {
            commands: &self.output[usize::from(late)].buffer,
            revealed: None,
            offset: 0,
            late,
        }
    }
    /// After confirmation, blend newly visible batches in the same depth
    /// order as the rest. Each instance belongs to at most one list.
    pub fn confirmed(&self) -> Indirect<'_> {
        Indirect {
            revealed: Some(&self.output[1].buffer),
            ..self.draws(false)
        }
    }
    pub fn finish(&self, draws: Indirect<'_>) {
        debug_assert_eq!(draws.offset as usize, self.list.0.len());
    }
}

impl Counters {
    pub fn new(device: &Device) -> Self {
        Self {
            read: buffer(
                device,
                "Visibility totals",
                24,
                BufferUsages::COPY_DST | BufferUsages::MAP_READ,
            ),
            busy: Default::default(),
            counts: Default::default(),
        }
    }
    /// Sample without waiting. The CPU never decides a draw from these totals.
    pub fn report(
        &self,
        cmd: &mut CommandEncoder,
        mut counts: Visibility,
        skipped: Option<&Buffer>,
        picked: Option<&Buffer>,
        maps: u64,
    ) {
        if self.busy.swap(true, Ordering::Acquire) {
            return;
        }
        let (busy, last, read) = (self.busy.clone(), self.counts.clone(), self.read.clone());
        if let Some(buf) = skipped {
            cmd.copy_buffer_to_buffer(buf, 0, &self.read, 0, 8);
        } else {
            cmd.clear_buffer(&self.read, 0, Some(8));
        }
        if let Some(buf) = picked {
            cmd.copy_buffer_to_buffer(buf, 4, &self.read, 8, 16);
        } else {
            cmd.clear_buffer(&self.read, 8, Some(16));
        }
        cmd.map_buffer_on_submit(&self.read, MapMode::Read, .., move |result| {
            if result.is_ok() {
                if let Ok(data) = read.get_mapped_range(..) {
                    let values: &[u32] = bytemuck::cast_slice(&data);
                    let amount = |at: usize, times: u64| Amount {
                        pieces: times * u64::from(values[at]),
                        triangles: times * u64::from(values[at + 1]),
                    };
                    let (hidden, drawn) = (amount(0, 1), &mut counts.eye.drawn);
                    *drawn += amount(2, 1);
                    drawn.pieces = drawn.pieces.saturating_sub(hidden.pieces);
                    drawn.triangles = drawn.triangles.saturating_sub(hidden.triangles);
                    counts.eye.hidden = hidden;
                    counts.shadow.drawn += amount(4, maps);
                    *last.lock().expect("visibility counters") = Some(counts);
                }
                read.unmap();
            }
            busy.store(false, Ordering::Release);
        });
    }
    pub fn counts(&self) -> Option<Visibility> {
        *self.counts.lock().expect("visibility counters")
    }
}
