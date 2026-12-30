//! One compute pass over the boxes with the walk of `oxel-chunks`, then the
//! sky, the haze and the text.
use crate::{
    game::Game,
    levels::{LEVELS, Part, Placed, REACH, WIDTH},
    rock::{CUBE, Cell, N, PITCH},
};
use anyhow::{Context as _, Result};
use bytemuck::{Pod, Zeroable};
use egui_wgpu::{Renderer, ScreenDescriptor};
use oxel_chunks::RAY_WGSL;
use wgpu::*;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct View {
    eye: [f32; 3],
    pitch: f32,
    forward: [f32; 3],
    level: u32,
    right: [f32; 3],
    marks: u32,
    down: [f32; 3],
    depth: f32,
    low: [f32; 3],
    cone: f32,
    base: [i32; 3],
    first: u32,
    size: [u32; 2],
    jitter: [f32; 2],
    reach: f32,
    // The shader aligns three numbers to four.
    spare: [f32; 7],
}

/// The picture before, for the shader that settles this one on it.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Past {
    forward: [f32; 3],
    known: f32,
    right: [f32; 3],
    a: f32,
    down: [f32; 3],
    b: f32,
    moved: [f32; 3],
    c: f32,
}

/// Two pictures that take turns, and where the last one was seen from.
struct Memory {
    pictures: [TextureView; 2],
    size: [u32; 2],
    turn: usize,
    eye: Option<(Cell, [f64; 3])>,
    past: Past,
}

/// A point of the Halton sequence, spread evenly over a pixel.
fn halton(mut i: u32, base: u32) -> f32 {
    let (mut f, mut v) = (1., 0.);
    while i > 0 {
        f /= base as f32;
        v += f * (i % base) as f32;
        i /= base;
    }
    v - 0.5
}

/// Buffers that move to a larger one when they are full.
const ROCK: BufferUsages = BufferUsages::STORAGE.union(BufferUsages::COPY_SRC);

struct Data {
    nodes: Buffer,
    words: Buffer,
    view: Buffer,
}
pub struct Gpu {
    pub adapter: Adapter,
    pub device: Device,
    pub queue: Queue,
}
impl Gpu {
    pub fn new(instance: &Instance, surface: Option<&Surface<'_>>) -> Result<Self> {
        let adapter = pollster::block_on(instance.request_adapter(&RequestAdapterOptions {
            power_preference: PowerPreference::HighPerformance,
            compatible_surface: surface,
            ..Default::default()
        }))?;
        let most = adapter.limits();
        let (device, queue) = pollster::block_on(adapter.request_device(&DeviceDescriptor {
            required_limits: Limits {
                max_buffer_size: most.max_buffer_size,
                max_storage_buffer_binding_size: most.max_storage_buffer_binding_size,
                ..Limits::default()
            },
            ..Default::default()
        }))?;
        Ok(Self {
            adapter,
            device,
            queue,
        })
    }
    fn buffer(&self, bytes: u64, usage: BufferUsages) -> Buffer {
        self.device.create_buffer(&BufferDescriptor {
            label: None,
            size: bytes,
            usage: usage | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        })
    }
    pub fn screenshot(&self, target: &Texture) -> Result<image::RgbaImage> {
        let (w, h) = (target.width(), target.height());
        let row = (w * 4).next_multiple_of(COPY_BYTES_PER_ROW_ALIGNMENT);
        let read = self.buffer(u64::from(row * h), BufferUsages::MAP_READ);
        let mut commands = self.device.create_command_encoder(&Default::default());
        commands.copy_texture_to_buffer(
            target.as_image_copy(),
            TexelCopyBufferInfo {
                buffer: &read,
                layout: TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(row),
                    rows_per_image: None,
                },
            },
            target.size(),
        );
        self.queue.submit([commands.finish()]);
        read.slice(..).map_async(MapMode::Read, |_| ());
        self.wait()?;
        let bytes = read.slice(..).get_mapped_range()?;
        let pixels = bytes
            .chunks(row as usize)
            .flat_map(|r| &r[..w as usize * 4]);
        image::RgbaImage::from_raw(w, h, pixels.copied().collect()).context("wrong size")
    }
    pub fn wait(&self) -> Result<()> {
        self.device.poll(PollType::wait_indefinitely())?;
        Ok(())
    }
}

pub struct Picture {
    pub gpu: Gpu,
    trace: ComputePipeline,
    finish: RenderPipeline,
    image: Buffer,
    data: Vec<Data>,
    last: Buffer,
    haze: ComputePipeline,
    settle: ComputePipeline,
    past: Buffer,
    sampler: Sampler,
    memory: Memory,
    text: Renderer,
    egui: egui::Context,
}

/// Room for this much, with space to grow. What is in the buffer moves along.
fn grow(gpu: &Gpu, old: &mut Buffer, bytes: u64) {
    if old.size() < bytes {
        let new = gpu.buffer(bytes.next_power_of_two(), ROCK);
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        commands.copy_buffer_to_buffer(old, 0, &new, 0, old.size());
        gpu.queue.submit([commands.finish()]);
        *old = new;
    }
}

impl Picture {
    pub fn new(gpu: Gpu, format: TextureFormat) -> Self {
        let device = &gpu.device;
        let shader = |label, source: String| {
            device.create_shader_module(ShaderModuleDescriptor {
                label: Some(label),
                source: ShaderSource::Wgsl(source.into()),
            })
        };
        let walk = shader("boxes", [RAY_WGSL, include_str!("picture.wgsl")].join("\n"));
        let compute = |module: &ShaderModule, entry| {
            device.create_compute_pipeline(&ComputePipelineDescriptor {
                label: Some(entry),
                layout: None,
                module,
                entry_point: Some(entry),
                compilation_options: Default::default(),
                cache: None,
            })
        };
        let trace = compute(&walk, "trace");
        let screen = shader("screen", include_str!("screen.wgsl").into());
        let haze = compute(&screen, "haze");
        let settle = compute(&screen, "settle");
        let finish = device.create_render_pipeline(&RenderPipelineDescriptor {
            label: Some("screen"),
            layout: None,
            vertex: VertexState {
                module: &screen,
                entry_point: Some("cover"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(FragmentState {
                module: &screen,
                entry_point: Some("finish"),
                compilation_options: Default::default(),
                targets: &[Some(format.into())],
            }),
            primitive: Default::default(),
            depth_stencil: None,
            multisample: Default::default(),
            multiview_mask: None,
            cache: None,
        });
        let uniform = || gpu.buffer(size_of::<View>() as u64, BufferUsages::UNIFORM);
        let data = (0..LEVELS)
            .map(|_| Data {
                nodes: gpu.buffer(32, ROCK),
                words: gpu.buffer(32, ROCK),
                view: uniform(),
            })
            .collect();
        let egui = egui::Context::default();
        crate::text::fonts(&egui);
        Self {
            trace,
            finish,
            image: gpu.buffer(16, ROCK),
            data,
            last: uniform(),
            haze,
            settle,
            past: gpu.buffer(size_of::<Past>() as u64, BufferUsages::UNIFORM),
            sampler: device.create_sampler(&SamplerDescriptor {
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                ..Default::default()
            }),
            memory: Memory::new(&gpu, [1; 2]),
            text: Renderer::new(device, format, Default::default()),
            egui,
            gpu,
        }
    }

    pub fn upload(&mut self, level: usize, part: Part<'_>) {
        let Data { nodes, words, .. } = &mut self.data[level];
        match part {
            Part::Room(room) => grow(&self.gpu, words, u64::from(room) * 4),
            Part::Words(to, data) => {
                let data = bytemuck::cast_slice(data);
                self.gpu.queue.write_buffer(words, u64::from(to) * 4, data);
            }
            Part::Tree(tree) => {
                // One empty node says that there is nothing here.
                let tree = if tree.is_empty() { &[[0; 8]] } else { tree };
                grow(&self.gpu, nodes, size_of_val(tree) as u64);
                self.gpu
                    .queue
                    .write_buffer(nodes, 0, bytemuck::cast_slice(tree));
            }
        }
    }

    pub fn draw(&mut self, game: &Game, target: &Texture) {
        let gpu = &self.gpu;
        let size = [target.width(), target.height()];
        if self.memory.size != size {
            self.memory = Memory::new(gpu, size);
        }
        self.memory.turn += 1;
        let turn = self.memory.turn;
        let pixels = u64::from(size[0]) * u64::from(size[1]) * 16;
        if self.image.size() != pixels {
            self.image = gpu.buffer(pixels, ROCK);
        }
        let [forward, right, up] = game.axes();
        let half = 0.7_f32;
        let wide = half * size[0] as f32 / size[1] as f32;
        let common = View {
            forward,
            right: right.map(|v| v * wide),
            down: up.map(|v| -v * half),
            marks: u32::from(game.marks),
            depth: -(game.cube[2] as f64 * CUBE + game.at[2]) as f32,
            cone: 2. * half / size[1] as f32,
            size,
            first: 2,
            spare: [(turn % 64) as f32, 0., 0., 0., 0., 0., 0.],
            jitter: [2, 3].map(|base| halton(turn as u32 % 16 + 1, base)),
            ..View::zeroed()
        };
        let mut commands = gpu.device.create_command_encoder(&Default::default());
        let mut last = common;
        {
            let mut pass = commands.begin_compute_pass(&Default::default());
            pass.set_pipeline(&self.trace);
            for (l, placed) in game.levels.around(game.cube) {
                let data = &self.data[l];
                let view = place(common, l, placed, game, last.first == 2);
                last = view;
                gpu.queue
                    .write_buffer(&data.view, 0, bytemuck::bytes_of(&view));
                let group = bind(
                    gpu,
                    &self.trace.get_bind_group_layout(0),
                    &[
                        (0, &data.nodes),
                        (1, &data.words),
                        (4, &data.view),
                        (5, &self.image),
                    ],
                );
                pass.set_bind_group(0, &group, &[]);
                pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            }
        }
        let last = View {
            first: last.first,
            ..common
        };
        gpu.queue
            .write_buffer(&self.last, 0, bytemuck::bytes_of(&last));
        let group = bind(
            gpu,
            &self.haze.get_bind_group_layout(0),
            &[(4, &self.last), (5, &self.image)],
        );
        let past = self.memory.follow(game, &common);
        gpu.queue
            .write_buffer(&self.past, 0, bytemuck::bytes_of(&past));
        let [before, now] = [1, 0].map(|back| &self.memory.pictures[(turn - back) % 2]);
        let entry = |binding, resource| BindGroupEntry { binding, resource };
        let settle = gpu.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.settle.get_bind_group_layout(0),
            entries: &[
                entry(4, self.last.as_entire_binding()),
                entry(5, self.image.as_entire_binding()),
                entry(6, self.past.as_entire_binding()),
                entry(7, BindingResource::TextureView(before)),
                entry(8, BindingResource::Sampler(&self.sampler)),
                entry(9, BindingResource::TextureView(now)),
            ],
        });
        {
            let mut pass = commands.begin_compute_pass(&Default::default());
            for (pipeline, group) in [(&self.haze, &group), (&self.settle, &settle)] {
                pass.set_pipeline(pipeline);
                pass.set_bind_group(0, group, &[]);
                pass.dispatch_workgroups(size[0].div_ceil(8), size[1].div_ceil(8), 1);
            }
        }
        let group = gpu.device.create_bind_group(&BindGroupDescriptor {
            label: None,
            layout: &self.finish.get_bind_group_layout(0),
            entries: &[entry(10, BindingResource::TextureView(now))],
        });

        let shown = target.create_view(&Default::default());
        // The same size of text on every screen.
        let scale = (size[1] as f32 / 760.).max(1.);
        self.egui.set_pixels_per_point(scale);
        let out = self.egui.run_ui(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    egui::vec2(size[0] as f32, size[1] as f32) / scale,
                )),
                ..Default::default()
            },
            |ui| crate::text::show(ui, game),
        );
        let shapes = self.egui.tessellate(out.shapes, out.pixels_per_point);
        let screen = ScreenDescriptor {
            size_in_pixels: size,
            pixels_per_point: out.pixels_per_point,
        };
        let mut textures = out.textures_delta;
        for (id, images) in textures.set.drain() {
            for image in images {
                self.text
                    .update_texture(&gpu.device, &gpu.queue, id, &image);
            }
        }
        let extra =
            self.text
                .update_buffers(&gpu.device, &gpu.queue, &mut commands, &shapes, &screen);
        {
            let mut pass = commands
                .begin_render_pass(&RenderPassDescriptor {
                    label: Some("screen"),
                    color_attachments: &[Some(RenderPassColorAttachment {
                        view: &shown,
                        resolve_target: None,
                        depth_slice: None,
                        ops: Operations::default(),
                    })],
                    ..Default::default()
                })
                .forget_lifetime();
            pass.set_pipeline(&self.finish);
            pass.set_bind_group(0, &group, &[]);
            pass.draw(0..3, 0..1);
            self.text.render(&mut pass, &shapes, &screen);
        }
        gpu.queue
            .submit(extra.into_iter().chain([commands.finish()]));
        for id in textures.free.drain() {
            self.text.free_texture(&id);
        }
    }
}

impl Memory {
    fn new(gpu: &Gpu, size: [u32; 2]) -> Self {
        let picture = || {
            gpu.device
                .create_texture(&TextureDescriptor {
                    label: Some("settled"),
                    size: Extent3d {
                        width: size[0],
                        height: size[1],
                        depth_or_array_layers: 1,
                    },
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: TextureFormat::Rgba16Float,
                    usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default())
        };
        Self {
            pictures: [picture(), picture()],
            size,
            turn: 0,
            eye: None,
            past: Past::default(),
        }
    }

    /// The view of the picture before, and this one kept for the next.
    fn follow(&mut self, game: &Game, view: &View) -> Past {
        let mut past = self.past;
        if let Some((cube, at)) = self.eye.replace((game.cube, game.at)) {
            let moved: [f64; 3] = std::array::from_fn(|k| {
                (game.cube[k] - cube[k]) as f64 * CUBE + game.at[k] - at[k]
            });
            past.moved = moved.map(|v| v as f32);
            // After a jump there is nothing to compare with.
            past.known = f32::from(u8::from(moved.iter().all(|v| v.abs() < 1000.)));
        }
        self.past = Past {
            forward: view.forward,
            right: view.right,
            down: view.down,
            ..Past::default()
        };
        past
    }
}

/// Subtract whole cubes first. What is left fits a 32-bit float anywhere.
fn place(common: View, level: usize, placed: &Placed, game: &Game, first: bool) -> View {
    let pitch = PITCH * (1_u64 << level) as f64;
    let cells = |k: usize, v: i128| ((v - placed.low[k]) * N) as f32;
    View {
        eye: std::array::from_fn(|k| {
            let cubes = (game.cube[k] - (placed.low[k] << level)) as f64;
            ((cubes * CUBE + game.at[k]) / pitch) as f32
        }),
        pitch: pitch as f32,
        level: level as u32,
        low: std::array::from_fn(|k| cells(k, placed.low[k])),
        // The colour of a cell only needs its low bits.
        base: placed.low.map(|v| (v.rem_euclid(1 << 20) * N) as i32),
        first: u32::from(first),
        // The next box takes over where a cell of this one is as small as a pixel.
        reach: pitch as f32 * REACH.min(1. / common.cone),
        ..common
    }
}

fn bind(gpu: &Gpu, layout: &BindGroupLayout, buffers: &[(u32, &Buffer)]) -> BindGroup {
    let entries: Vec<_> = buffers
        .iter()
        .map(|&(binding, buffer)| BindGroupEntry {
            binding,
            resource: buffer.as_entire_binding(),
        })
        .collect();
    gpu.device.create_bind_group(&BindGroupDescriptor {
        label: None,
        layout,
        entries: &entries,
    })
}

// The shader has the same width.
const _: () = assert!(WIDTH * N == 2112);
