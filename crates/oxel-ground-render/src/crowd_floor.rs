//! What grows and lies on the ground, by the hundred thousand. The plants of a tile are made
//! once and stay on the graphics card. That finds out by itself which of them show, how fine
//! and how large, so a frame costs the processor next to nothing. They stand on the ground as
//! it is drawn, and give way to whatever touches them.
use crate::{
    Actors, DEPTH, GBUFFER_TARGETS, Gpu, HDR, Kit, SAMPLES, Scene, Style,
    camera::Lens,
    checked,
    crowd::Pictures,
    frame::Frame,
    gpu::{FLOAT, Stream, compute, group, sampler_entry, shader, texture_entry},
    ground::{self, Ground, Seen, View},
    meter::Meter,
    targets::{CASCADES, Tables, pass},
};
use anyhow::Result;
use bytemuck::{Pod, Zeroable};
use glam::{Mat4, Vec2, Vec4};
use oxel_ground::{
    CELL, Location, Piece,
    systems::{params, params::unit},
};
use std::collections::HashMap;
use wgpu::{util::DeviceExt, *};

params! {
    /// What grows and lies on the ground.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Undergrowth {
        /// Share of all plants, leaves and stones that show.
        pub dense: f64 = 1., "how much of it" [0.0..=1., unit::PERCENT, 0.05];
        /// How many times farther away plants stay as many and as fine as near by. More takes
        /// time.
        pub reach: f64 = 1., "distance" [0.25..=3., "×", 0.05];
        /// How far away each of them keeps all of its blades and leaves. More takes time.
        pub fine: f64 = 1., "detail of plants" [0.25..=4., "×", 0.05];
        /// Of the wind over it. Trees and the ground itself hold the rest back.
        pub wind: f64 = 0.6, "wind near the ground" [0.0..=2., "×", 0.05];
        /// A path that somebody trod is seen for about as long.
        pub heals: f64 = 900., "crushed plants rise after" [5.0..=86400., "s", 60.];
    }
}

/// Texels along the maps of the ground, and how many of its cells one is wide in each.
const GROUND_SIDE: u32 = 1024;
const GROUND_CELLS: [i128; 2] = [1, 9];
/// Allow two texels for snapping to the grid and two for sampling a slope.
pub const FLOOR_RADIUS: f64 = (GROUND_SIDE / 2 - 4) as f64 * GROUND_CELLS[1] as f64 * CELL;
/// The same for the maps of what is pressed, with so many texels to a cell. The first reaches as
/// far as the first of the others, and the second keeps tracks up to 140 m away.
const PRESS_SIDE: u32 = 1024;
const PRESS_FINE: [f64; 2] = [2., 0.5];
/// Where anything is pressed: a bit for so many by so many texels of the second map.
const BLOCK: u32 = 4;
const BLOCKS: u32 = PRESS_SIDE / BLOCK;
/// The same for the shaders. A bit answers also for so much around its block, m.
fn blocks() -> String {
    // Keep 0..0.75 m at the original scale for short grass and ruts,
    // including their spring time and the averaging in the coarse map.
    // The top quarter of the range opens smoothly out to 4 m for reeds.
    format!(
        "const BLOCK={BLOCK}.; const BLOCKS={BLOCKS}; const BLOCK_NEAR=1.5;
         const FREE=1.;
         const ROOM=4.;
         const CURVE=(ROOM-FREE)/0.0625;
         fn floor_height(x:f32)->f32 {{
             let above=max(x-0.75,0.);
             return x+CURVE*above*above;
         }}"
    )
}
/// Bodies count from so far below the eye, m, and up to as far above it.
const DEEP: f32 = 60.;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Maps {
    fine: Vec4,
    wide: Vec4,
    pressed: [Vec4; 2],
    under: Vec4,
    moved: [i32; 4],
}
const VISIBLE: ShaderStages = ShaderStages::VERTEX.union(ShaderStages::COMPUTE);
fn uniform(binding: u32, visibility: ShaderStages, turns: bool) -> BindGroupLayoutEntry {
    buffer(binding, visibility, BufferBindingType::Uniform, turns)
}
fn buffer(
    binding: u32,
    visibility: ShaderStages,
    ty: BufferBindingType,
    has_dynamic_offset: bool,
) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        binding,
        visibility,
        ty: BindingType::Buffer {
            ty,
            has_dynamic_offset,
            min_binding_size: None,
        },
        count: None,
    }
}
fn picture(binding: u32, view: TextureViewDimension) -> BindGroupLayoutEntry {
    BindGroupLayoutEntry {
        visibility: VISIBLE,
        ..texture_entry(
            binding,
            TextureSampleType::Float { filterable: false },
            view,
        )
    }
}

/// Maps of the ground around the eye for whatever grows on it: how it lies as it is drawn, and
/// what presses there. All plants ask them, so no plant asks the ground.
pub struct Under {
    maps: Buffer,
    placed: Maps,
    /// One view of both maps, and one of each to draw into.
    ground: TextureView,
    layers: [TextureView; 2],
    /// What bodies look like from below, in both maps of what is pressed.
    sides: [TextureView; 2],
    /// What was pressed in the last frame and in this one take turns.
    pressed: [TextureView; 2],
    /// Where anything is, a bit for each block of more than a metre.
    trodden: Buffer,
    now: usize,
    frames: [Buffer; 2],
    groups: [BindGroup; 2],
    presses: [BindGroup; 2],
    lies: RenderPipeline,
    press: ComputePipeline,
    last: Option<Location>,
    drawing: Option<Location>,
}
/// Pre-compiled pipelines shared by [`Under`] so creating or toggling
/// undergrowth maps never compiles shaders on the drawing thread.
#[derive(Clone)]
pub(crate) struct UnderPipelines {
    lies: RenderPipeline,
    press: ComputePipeline,
    layout: BindGroupLayout,
}

impl UnderPipelines {
    pub(crate) fn new(device: &Device, cascade: &BindGroupLayout, posts: &BindGroupLayout) -> Self {
        let look = Style::natural();
        let module = shader(
            device,
            "Ground under plants",
            &[
                &look.prelude(false),
                include_str!("../shaders/ground.wgsl"),
                include_str!("../shaders/weathered.wgsl"),
                include_str!("../shaders/crowd_floor_under.wgsl"),
            ],
        );
        let lies = crate::gpu::Pipeline {
            label: "Ground under plants",
            shader: &module,
            layouts: &[Some(cascade), None, None, Some(posts)],
            buffers: &[Some(ground::placed_layout())],
            vertex: "floor_under_vs",
            fragment: Some("floor_under_fs"),
            format: TextureFormat::Rgba32Float,
            depth: None,
            blend: None,
            cull: None,
            samples: 1,
        }
        .create(device);
        let only = ShaderStages::COMPUTE;
        let layout = device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Pressing plants"),
            entries: &[
                uniform(0, only, false),
                picture(1, TextureViewDimension::D2Array),
                BindGroupLayoutEntry {
                    visibility: only,
                    ..texture_entry(2, TextureSampleType::Depth, TextureViewDimension::D2Array)
                },
                picture(3, TextureViewDimension::D2Array),
                BindGroupLayoutEntry {
                    binding: 4,
                    visibility: only,
                    ty: BindingType::StorageTexture {
                        access: StorageTextureAccess::WriteOnly,
                        format: TextureFormat::Rgba32Float,
                        view_dimension: TextureViewDimension::D2Array,
                    },
                    count: None,
                },
                buffer(
                    5,
                    only,
                    BufferBindingType::Storage { read_only: false },
                    false,
                ),
            ],
        });
        let press_shader = shader(
            device,
            "Pressing plants",
            &[&blocks(), include_str!("../shaders/crowd_floor_press.wgsl")],
        );
        let press = compute(
            device,
            &press_shader,
            "Pressing plants",
            "floor_press",
            &[Some(&layout)],
        );
        Self {
            lies,
            press,
            layout,
        }
    }
}

/// What the passes of [`Under`] draw of the ground.
pub(crate) struct Around([Seen; 2]);
impl Under {
    pub(crate) fn new(
        gpu: &Gpu,
        pipelines: &UnderPipelines,
        tables: &Tables,
        cascade: &BindGroupLayout,
    ) -> Self {
        let device = &gpu.device;
        let make = |label, side, layers, format, usage| {
            device.create_texture(&TextureDescriptor {
                label: Some(label),
                size: Extent3d {
                    width: side,
                    height: side,
                    depth_or_array_layers: layers,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: TextureDimension::D2,
                format,
                usage: usage | TextureUsages::TEXTURE_BINDING,
                view_formats: &[],
            })
        };
        let drawn = TextureUsages::RENDER_ATTACHMENT;
        let ground = make(
            "Ground under plants",
            GROUND_SIDE,
            2,
            TextureFormat::Rgba32Float,
            drawn | TextureUsages::COPY_SRC,
        );
        let sides = make("Undersides", PRESS_SIDE, 2, DEPTH, drawn);
        let pressed = [(); 2].map(|()| {
            make(
                "Pressed plants",
                PRESS_SIDE,
                2,
                // Half floats would never heal: a step of 1/240 s is too small for them.
                TextureFormat::Rgba32Float,
                TextureUsages::STORAGE_BINDING,
            )
            .create_view(&Default::default())
        });
        let ground_view = ground.create_view(&TextureViewDescriptor {
            dimension: Some(TextureViewDimension::D2Array),
            ..Default::default()
        });
        let layers = |of: &Texture| {
            [0, 1].map(|layer| {
                of.create_view(&TextureViewDescriptor {
                    dimension: Some(TextureViewDimension::D2),
                    base_array_layer: layer,
                    array_layer_count: Some(1),
                    ..Default::default()
                })
            })
        };
        let make_buffer = |label, size| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        let maps = make_buffer("Maps under plants", size_of::<Maps>() as u64);
        let trodden = device.create_buffer(&BufferDescriptor {
            label: Some("Trodden blocks"),
            size: u64::from(BLOCKS).pow(2) / 8,
            usage: BufferUsages::STORAGE | BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        // As shaders see it, with the parameters of the picture behind.
        let whole = size_of::<Frame>() + crate::picture::Shown::new().bytes().len();
        let frames = [(); 2].map(|()| make_buffer("Frame below the ground", whole as u64));
        let presses = [0, 1].map(|now: usize| {
            group(
                device,
                &pipelines.layout,
                &[
                    maps.as_entire_binding(),
                    BindingResource::TextureView(&ground_view),
                    BindingResource::TextureView(&sides.create_view(&Default::default())),
                    BindingResource::TextureView(&pressed[1 - now]),
                    BindingResource::TextureView(&pressed[now]),
                    trodden.as_entire_binding(),
                ],
            )
        });
        Self {
            groups: frames
                .each_ref()
                .map(|frame| tables.below(device, cascade, frame)),
            layers: layers(&ground),
            press: pipelines.press.clone(),
            ground: ground_view,
            maps,
            placed: Maps::zeroed(),
            sides: layers(&sides),
            pressed,
            trodden,
            now: 0,
            frames,
            presses,
            lies: pipelines.lies.clone(),
            last: None,
            drawing: None,
        }
    }
    /// Forget what was pressed, in another world.
    pub(crate) fn reset(&mut self) {
        self.last = None;
    }
    /// Lay the maps around the eye, and pick the ground that they show.
    pub(crate) fn follow(
        &mut self,
        gpu: &Gpu,
        (frame, shown): (&Frame, &[u8]),
        scene: &Scene<'_>,
        ground: &mut Ground,
        pieces: &[Piece],
    ) -> Around {
        let lens = scene.lens;
        let tuned = scene.settings.picture.undergrowth;
        let eye = lens.anchor.translated(lens.eye.as_dvec3().to_array());
        // On whole texels of both maps, so that they show the vertices themselves and stay.
        let step = 2 * GROUND_CELLS[1];
        let [x, z] = eye.cell.map(|c| c.div_euclid(step) * step);
        let middle = Location::at_cell(x, z).on(eye.chart);
        let at = middle.relative_to(lens.anchor);
        let at = Vec2::new(at[0] as f32, at[2] as f32);
        let (moved, dt, counts) = match self.last {
            Some(was) if was.chart == middle.chart && !scene.settings.cut => {
                let [dx, _, dz] = middle.relative_to(was);
                let far = PRESS_FINE.map(|fine| {
                    [dx, dz].map(|v| (v / CELL * fine).round().clamp(-1e6, 1e6) as i32)
                });
                (far, frame.previous_origin.w.min(3600.), true)
            }
            _ => ([[0; 2]; 2], 0., false),
        };
        self.drawing = Some(middle);
        let low = lens.eye.y - DEEP;
        let map =
            |cells: f64, side: u32| at.extend((1. / (cells * CELL)) as f32).extend(side as f32);
        let maps = Maps {
            fine: map(GROUND_CELLS[0] as f64, GROUND_SIDE),
            wide: map(GROUND_CELLS[1] as f64, GROUND_SIDE),
            pressed: PRESS_FINE.map(|fine| map(1. / fine, PRESS_SIDE)),
            under: Vec4::new(
                low,
                2. * DEEP,
                dt,
                if counts { tuned.heals as f32 } else { 0. },
            ),
            moved: [moved[0][0], moved[0][1], moved[1][0], moved[1][1]],
        };
        self.placed = maps;
        gpu.queue
            .write_buffer(&self.maps, 0, bytemuck::bytes_of(&maps));
        // From below, where the right hand is on the other side.
        let up = maps.pressed.map(|map| {
            let scale = 2. * map.z / PRESS_SIDE as f32;
            Mat4::from_cols(
                Vec4::new(-scale, 0., 0., 0.),
                Vec4::new(0., 0., 0.5 / DEEP, 0.),
                Vec4::new(0., -scale, 0., 0.),
                Vec4::new(at.x * scale, at.y * scale, -low * 0.5 / DEEP, 1.),
            )
        });
        for ((buffer, track), up) in self.frames.iter().zip([maps.fine, maps.wide]).zip(up) {
            let mut own = *frame;
            own.track = track;
            own.light = [up; CASCADES];
            // No water bends this view.
            own.pools = [Vec4::ZERO; 2];
            gpu.queue.write_buffer(buffer, 0, bytemuck::bytes_of(&own));
            gpu.queue
                .write_buffer(buffer, size_of::<Frame>() as u64, shown);
        }
        Around([maps.fine, maps.wide].map(|map| {
            let half = 0.5 * map.w / map.z;
            ground.see(pieces, View::over(at - half, at + half), |_| true)
        }))
    }
    /// Draw them. `touch` draws all that may stand on plants.
    pub(crate) fn draw(
        &mut self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        ground: &Ground,
        around: &Around,
        pressed: bool,
        touch: impl Fn(&mut RenderPass<'_>, bool),
    ) {
        for (k, label) in ["Ground under plants", "Farther ground under plants"]
            .into_iter()
            .enumerate()
        {
            let mut p = pass(cmd, meter, label, Some(&self.layers[k]), None, true);
            p.set_bind_group(0, &self.groups[k], &[]);
            p.set_pipeline(&self.lies);
            ground.draw(&mut p, &around.0[k]);
        }
        if !pressed {
            self.drawing = None;
            self.last = None;
            return;
        }
        for (k, label) in ["Undersides", "Farther undersides"].into_iter().enumerate() {
            let mut p = pass(cmd, meter, label, None, Some(&self.sides[k]), true);
            p.set_bind_group(0, &self.groups[k], &[]);
            touch(&mut p, k == 1);
        }
        cmd.clear_buffer(&self.trodden, 0, None);
        let mut p = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Pressing plants"),
            timestamp_writes: meter.compute("Pressing plants"),
        });
        p.set_pipeline(&self.press);
        p.set_bind_group(0, &self.presses[self.now], &[]);
        p.dispatch_workgroups(PRESS_SIDE / 8, PRESS_SIDE / 8, 2);
    }
    pub(crate) fn finish_picture(&mut self) {
        self.last = self.drawing.take();
        if self.last.is_some() {
            self.now = 1 - self.now;
        }
    }
}

/// How a kind of plant looks and how far it shows.
#[derive(Clone, Debug)]
pub struct Kind {
    /// How far it reaches from its foot and how high, m.
    pub radius: f32,
    pub high: f32,
    pub stands: Stands,
    /// From fine to coarse, at most four.
    pub cuts: Vec<Cut>,
    /// All of them are there up to the first distance, m, and none from the second one on.
    pub shows: [f32; 2],
    /// The same for the pieces of one. Zero for a continuous sheet
    /// that changes its tessellation by pixel size like a solid.
    pub whole: [f32; 2],
    pub rough: f32,
    /// Light that its leaves let through over the light that they send back, 0 for what is solid.
    pub through: f32,
    pub shades: bool,
    /// How much wider one grows at most to cover for those that went.
    pub grows: f32,
    /// What its picture is multiplied with, by dice between these two.
    pub dyes: [[f32; 3]; 2],
    /// And where it is always damp.
    pub lush: [f32; 3],
}
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Stands {
    /// Each of its pieces has a foot on the ground.
    Plant,
    /// It lies on it like a cloth.
    Cloth,
    /// It is stiff, and nothing presses it down.
    Solid,
    /// A loose stone keeps its size and does not thin with the plants.
    Stone,
    /// An upright plant whose edges are triangles.
    Blades,
}
/// Some of the triangles.
#[derive(Clone, Copy, Debug)]
pub struct Cut {
    pub first: u32,
    pub count: u32,
    pub base: u32,
    /// Of a solid or continuous sheet, metres covered by a pixel at the next cut. Of
    /// others the highest rank of a piece in it.
    pub until: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PackedKind {
    size: [f32; 4],
    reach: [f32; 4],
    look: [f32; 4],
    dyes: [[f32; 4]; 2],
    lush: [f32; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct PackedCut {
    first: u32,
    count: u32,
    base: u32,
    until: f32,
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Previous {
    maps: Maps,
    base: Vec4,
    wind: Vec4,
    eye: Vec4,
    blasts: [Vec4; 4],
}
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Sight {
    sides: [Vec4; 4],
    base: Vec4,
    wind: Vec4,
    more: Vec4,
    previous: Previous,
    blasts: [Vec4; 4],
}

/// Kinds, cuts of each, and draws of both views, as in the shader.
const KINDS: usize = 64;
const CUTS: usize = 4;
const BINS: usize = 2 * KINDS * CUTS;
/// Plants that a frame shows, at most, and what the card needs for one of them.
const SHOWN: u64 = 1 << 18;
const PICKED: u64 = 48;
/// Room for the plants of all tiles, and what one takes.
const ROOM: u32 = 1 << 22;
/// Three words: where it stands over its tile, its kind with turn, size and dice, and its rank
/// with the sky over it and how damp it is there.
pub type Plant = [u32; 3];
/// One work group looks at so many plants.
const CHUNK: u32 = 64;
/// The bytes of a corner, see `Floor::shapes`.
const CORNER: u64 = 24;
/// Bytes from the draw of one bin to that of the next.
const DRAW: u64 = 20;
/// Bytes of the counts.
const COUNTS: u64 = 4 * (8 + 3 * BINS as u64);

struct Shapes {
    corners: Buffer,
    indices: Buffer,
    kinds: Buffer,
    cuts: Buffer,
    /// Kinds that are cut out of their pictures, and those that are not.
    solid: Vec<bool>,
    /// Bitmask of kinds that bend or press under bodies (anything other than solid/stone).
    pressable_mask: u64,
    shades: Vec<bool>,
    reflected: Vec<bool>,
    count: Vec<usize>,
}
#[derive(Clone)]
struct Pipelines {
    cover: RenderPipeline,
    /// Depth-only prepass for 1-sample G-buffer undergrowth (cutout, solid).
    cover_gbuffer: [RenderPipeline; 2],
    /// Behind that, and for what is not cut out.
    lit: [RenderPipeline; 2],
    gbuffer: RenderPipeline,
    shadow: [RenderPipeline; 2],
    reflected: Option<RenderPipeline>,
    pick: ComputePipeline,
    count: ComputePipeline,
    sort: ComputePipeline,
    remember: ComputePipeline,
    layouts: [BindGroupLayout; 4],
    sampler: Sampler,
}
struct Groups {
    /// Rebind after the floor was hidden and the renderer released its maps.
    maps: Buffer,
    ground: Texture,
    /// By which map of what is pressed is the new one.
    around: [BindGroup; 2],
    picks: BindGroup,
    shows: BindGroup,
    remember: Option<BindGroup>,
}
/// Only the visible plants need a full pose. One word per planted slot finds
/// it again even if picking and occlusion put the draws in another order.
struct History {
    slots: Buffer,
    poses: Buffer,
    ground: TextureView,
    replaced: Vec<[u32; 2]>,
}
impl History {
    fn new(device: &Device, ground: &Texture) -> Self {
        let make = |label, size| {
            device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage: BufferUsages::STORAGE | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            })
        };
        Self {
            slots: make("Last draw of each plant", u64::from(ROOM) * 4),
            poses: make("Plants last drawn", SHOWN * PICKED),
            ground: device
                .create_texture(&TextureDescriptor {
                    label: Some("Last ground under plants"),
                    size: ground.size(),
                    mip_level_count: 1,
                    sample_count: 1,
                    dimension: TextureDimension::D2,
                    format: ground.format(),
                    usage: TextureUsages::COPY_DST | TextureUsages::TEXTURE_BINDING,
                    view_formats: &[],
                })
                .create_view(&Default::default()),
            replaced: Vec::new(),
        }
    }
}
/// Buffers that stay as large as they are.
struct Kept {
    plants: Buffer,
    sight: Buffer,
    picked: Buffer,
    order: Buffer,
    counts: Buffer,
    draws: Buffer,
    bins: Buffer,
}
/// Give it pictures, shapes and tiles, and pass on to it what [`Actors`] get.
#[derive(Default)]
pub struct Floor {
    path: bool,
    pictures: Option<Pictures>,
    shapes: Option<Shapes>,
    kept: Option<Kept>,
    chunks: Option<Stream>,
    look: Option<Pipelines>,
    groups: Option<Groups>,
    /// Where the plants of each tile are, and what lies free between them.
    tiles: HashMap<[i128; 2], [u32; 2]>,
    /// Bitmask of kinds present in each laid tile so `pressed()` stays exact across `shapes()`.
    tile_kinds: HashMap<[i128; 2], u64>,
    free: Vec<[u32; 2]>,
    /// Groups of plants of all tiles by their distance in tiles from the one that counts as 0.
    lists: Vec<[i32; 4]>,
    base: Option<[i128; 2]>,
    changed: bool,
    now: usize,
    /// Cells along a tile.
    pub side: i128,
    /// Wind near the ground along X and Z, m/s.
    pub wind: [f32; 2],
    /// Local jet blasts on the ground: impact point, speed scale (m/s at 1 m), and outer reach (m).
    pub blasts: Vec<(Location, f32, f32)>,
    zoom: f32,
    history: Option<History>,
    last: Option<Previous>,
    drawing: Option<Previous>,
    /// Share of all plants that show, from 0 to 1.
    pub dense: f32,
    /// How many times farther they show than they would by themselves.
    pub reach: f32,
    /// Neither draw nor compute anything.
    pub hidden: bool,
}

impl Floor {
    /// Adopt pipelines already compiled for the same device without recompiling.
    pub fn follow_style(&mut self, model: &Self) {
        self.look = model.look.clone();
        self.groups = None;
    }
    /// The pages that all shapes are cut out of.
    pub fn wear(&mut self, pictures: Pictures) {
        self.pictures = Some(pictures);
        self.groups = None;
        self.last = None;
    }
    /// Their corners, 24 bytes each as `floor.bin` of `oxel-plants` has them, and their
    /// triangles. The first byte of what a [`Plant`] looks like counts through `kinds`.
    pub fn shapes(&mut self, gpu: &Gpu, corners: &[u8], indices: &[u16], kinds: &[Kind]) {
        assert!(kinds.len() <= KINDS && (corners.len() as u64).is_multiple_of(CORNER));
        let mut cuts: Vec<PackedCut> = Vec::new();
        let packed: Vec<PackedKind> = kinds
            .iter()
            .map(|k| {
                assert!((1..=CUTS).contains(&k.cuts.len()));
                let first = cuts.len();
                cuts.extend(k.cuts.iter().map(|c| PackedCut {
                    first: c.first,
                    count: c.count,
                    base: c.base,
                    until: c.until,
                }));
                let wide = |[r, g, b]: [f32; 3], w| [r, g, b, w];
                PackedKind {
                    size: [
                        k.radius,
                        k.high,
                        match k.stands {
                            Stands::Blades => -1.,
                            other => other as u8 as f32,
                        },
                        first as f32,
                    ],
                    reach: [k.shows[0], k.shows[1], k.whole[0], k.whole[1]],
                    look: [k.rough, k.through, f32::from(u8::from(k.shades)), k.grows],
                    dyes: k.dyes.map(|d| wide(d, 1.)),
                    lush: wide(k.lush, k.cuts.len() as f32),
                }
            })
            .collect();
        let make = |label, contents: &[u8], usage| {
            gpu.device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some(label),
                contents,
                usage,
            })
        };
        let mut whole = indices.to_vec();
        whole.resize(indices.len().next_multiple_of(2), 0);
        self.shapes = Some(Shapes {
            corners: make("Corners of plants", corners, BufferUsages::VERTEX),
            indices: make(
                "Triangles of plants",
                bytemuck::cast_slice(&whole),
                BufferUsages::INDEX,
            ),
            kinds: make(
                "Kinds of plants",
                bytemuck::cast_slice(&packed),
                BufferUsages::STORAGE,
            ),
            cuts: make(
                "Cuts of plants",
                bytemuck::cast_slice(&cuts),
                BufferUsages::STORAGE,
            ),
            solid: kinds
                .iter()
                .map(|k| matches!(k.stands, Stands::Solid | Stands::Stone | Stands::Blades))
                .collect(),
            pressable_mask: kinds
                .iter()
                .enumerate()
                .filter(|(_, k)| !matches!(k.stands, Stands::Solid | Stands::Stone))
                .fold(0u64, |mask, (i, _)| mask | (1u64 << i)),
            shades: kinds.iter().map(|k| k.shades).collect(),
            reflected: kinds
                .iter()
                .map(|k| k.shades && matches!(k.stands, Stands::Plant | Stands::Blades))
                .collect(),
            count: kinds.iter().map(|k| k.cuts.len()).collect(),
        });
        self.groups = None;
        self.last = None;
    }
    /// The plants of a tile, in the place of what it had. False if there is no room for them.
    pub fn lay(&mut self, gpu: &Gpu, tile: [i128; 2], plants: &[Plant]) -> bool {
        self.lift(tile);
        let count = plants.len() as u32;
        if count == 0 {
            self.tiles.insert(tile, [0, 0]);
            return true;
        }
        let kept = self.kept.get_or_insert_with(|| Kept::new(gpu));
        if self.tiles.values().all(|t| t[1] == 0) {
            self.free = vec![[0, ROOM]];
        }
        let Some(gap) = self.free.iter().position(|f| f[1] >= count) else {
            return false;
        };
        let [first, room] = self.free[gap];
        if room == count {
            self.free.swap_remove(gap);
        } else {
            self.free[gap] = [first + count, room - count];
        }
        gpu.queue.write_buffer(
            &kept.plants,
            u64::from(first) * size_of::<Plant>() as u64,
            bytemuck::cast_slice(plants),
        );
        self.tiles.insert(tile, [first, count]);
        let kind_mask = plants.iter().fold(0u64, |mask, p| {
            let kind = (p[1] & 255) as usize;
            if kind < KINDS {
                mask | (1u64 << kind)
            } else {
                mask
            }
        });
        self.tile_kinds.insert(tile, kind_mask);
        if let Some(history) = &mut self.history {
            history.replaced.push([first, count]);
        }
        self.changed = true;
        true
    }
    /// Take the plants of a tile away.
    pub fn lift(&mut self, tile: [i128; 2]) {
        self.tile_kinds.remove(&tile);
        let Some([first, count]) = self.tiles.remove(&tile).filter(|t| t[1] > 0) else {
            return;
        };
        self.changed = true;
        // Joined with what is free on either side.
        let (mut first, mut end) = (first, first + count);
        self.free.retain(|&[a, len]| {
            let joins = a + len == first || a == end;
            if joins {
                (first, end) = (first.min(a), end.max(a + len));
            }
            !joins
        });
        self.free.push([first, end - first]);
    }
    pub fn clear(&mut self) {
        self.groups = None;
        self.history = None;
        self.drawing = None;
        self.kept = None;
        self.chunks = None;
        self.tiles.clear();
        self.tile_kinds.clear();
        self.lists.clear();
        (self.changed, self.base, self.last) = (true, None, None);
    }
    /// How much a metre of distance counts against one on a screen of 1440 lines. Less than one
    /// shows plants farther away, on a finer screen or in a longer lens.
    pub fn zoom(&self) -> f32 {
        if self.zoom > 0. { self.zoom } else { 1. }
    }
    /// Whether any laid tiles carry bendable or leafy plants needing underside press maps.
    pub fn pressed(&self) -> bool {
        if self.hidden || self.tiles.is_empty() {
            return false;
        }
        let Some(shapes) = &self.shapes else {
            return true;
        };
        let mask = shapes.pressable_mask;
        self.tile_kinds.values().any(|&bits| (bits & mask) != 0)
    }
    /// How many plants are on the card.
    pub fn count(&self) -> usize {
        self.tiles.values().map(|t| t[1] as usize).sum()
    }
    fn shows(&self) -> bool {
        !self.hidden && !self.tiles.is_empty() && !self.lists.is_empty() && self.groups.is_some()
    }
    fn bind(&mut self, gpu: &Gpu, under: &Under) {
        let (Some(look), Some(shapes), Some(pictures), Some(kept), Some(chunks)) = (
            &self.look,
            &self.shapes,
            &self.pictures,
            &self.kept,
            &self.chunks,
        ) else {
            return;
        };
        let device = &gpu.device;
        let [around, picks, shows, remember] = &look.layouts;
        let view = BindingResource::TextureView;
        let [_, _, colours, slopes] = &pictures.views;
        // Without targets the colour and shadow shaders never read these bindings.
        let (ground, slots, poses) = self
            .history
            .as_ref()
            .map_or((&under.ground, &kept.order, &kept.picked), |h| {
                (&h.ground, &h.slots, &h.poses)
            });
        self.groups = Some(Groups {
            maps: under.maps.clone(),
            ground: under.ground.texture().clone(),
            around: [0, 1].map(|now| {
                group(
                    device,
                    around,
                    &[
                        under.maps.as_entire_binding(),
                        kept.sight.as_entire_binding(),
                        shapes.kinds.as_entire_binding(),
                        view(&under.ground),
                        view(&under.pressed[now]),
                        under.trodden.as_entire_binding(),
                        view(ground),
                        view(&under.pressed[1 - now]),
                    ],
                )
            }),
            picks: group(
                device,
                picks,
                &[
                    kept.plants.as_entire_binding(),
                    chunks.buffer.as_entire_binding(),
                    shapes.cuts.as_entire_binding(),
                    kept.picked.as_entire_binding(),
                    kept.order.as_entire_binding(),
                    kept.counts.as_entire_binding(),
                    kept.draws.as_entire_binding(),
                ],
            ),
            shows: group(
                device,
                shows,
                &[
                    kept.picked.as_entire_binding(),
                    kept.order.as_entire_binding(),
                    kept.counts.as_entire_binding(),
                    BindingResource::Buffer(BufferBinding {
                        buffer: &kept.bins,
                        offset: 0,
                        size: BufferSize::new(16),
                    }),
                    view(colours),
                    view(slopes),
                    BindingResource::Sampler(&look.sampler),
                    slots.as_entire_binding(),
                    poses.as_entire_binding(),
                ],
            ),
            remember: self.history.as_ref().map(|_| {
                group(
                    device,
                    remember,
                    &[
                        kept.picked.as_entire_binding(),
                        kept.order.as_entire_binding(),
                        kept.counts.as_entire_binding(),
                        kept.draws.as_entire_binding(),
                        slots.as_entire_binding(),
                        poses.as_entire_binding(),
                    ],
                )
            }),
        });
    }
    /// The draws of one view that `which` wants, with their numbers.
    fn draw(&self, pass: &mut RenderPass<'_>, view: usize, which: impl Fn(&Shapes, usize) -> bool) {
        let (Some(shapes), Some(groups), Some(kept)) = (&self.shapes, &self.groups, &self.kept)
        else {
            return;
        };
        pass.set_bind_group(1, &groups.around[self.now], &[]);
        pass.set_vertex_buffer(0, shapes.corners.slice(..));
        pass.set_index_buffer(shapes.indices.slice(..), IndexFormat::Uint16);
        for cut in 0..CUTS {
            for kind in 0..shapes.count.len() {
                if cut >= shapes.count[kind] || !which(shapes, kind) {
                    continue;
                }
                let bin = view * KINDS * CUTS + kind * CUTS + cut;
                pass.set_bind_group(2, &groups.shows, &[bin as u32 * 256]);
                pass.draw_indexed_indirect(&kept.draws, bin as u64 * DRAW);
            }
        }
    }
    /// What throws shadows near by, into any of the finer maps.
    fn shade(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        if cascade > 1 || !self.shows() {
            return;
        }
        let Some(look) = &self.look else { return };
        for solid in [true, false] {
            pass.set_pipeline(&look.shadow[usize::from(solid)]);
            self.draw(pass, 1, |shapes, kind| {
                shapes.shades[kind] && shapes.solid[kind] == solid
            });
        }
    }
}
impl Kept {
    fn new(gpu: &Gpu) -> Self {
        let make = |label, size, usage| {
            gpu.device.create_buffer(&BufferDescriptor {
                label: Some(label),
                size,
                usage,
                mapped_at_creation: false,
            })
        };
        let (storage, to) = (BufferUsages::STORAGE, BufferUsages::COPY_DST);
        let mut numbers = vec![[0_u32; 64]; BINS];
        for (i, number) in numbers.iter_mut().enumerate() {
            number[0] = i as u32;
        }
        Self {
            plants: make(
                "Plants",
                u64::from(ROOM) * size_of::<Plant>() as u64,
                storage | to,
            ),
            sight: make(
                "Sight of plants",
                size_of::<Sight>() as u64,
                BufferUsages::UNIFORM | to,
            ),
            picked: make("Plants in sight", SHOWN * PICKED, storage),
            order: make("Order of plants", SHOWN * 4, storage),
            counts: make(
                "Counts of plants",
                COUNTS,
                storage | to | BufferUsages::COPY_SRC,
            ),
            draws: make(
                "Draws of plants",
                BINS as u64 * DRAW,
                storage | BufferUsages::INDIRECT,
            ),
            bins: gpu.device.create_buffer_init(&util::BufferInitDescriptor {
                label: Some("Numbers of draws"),
                contents: bytemuck::cast_slice(&numbers),
                usage: BufferUsages::UNIFORM,
            }),
        }
    }
}
/// What bounds the view, with their normals inwards. Its far side is open.
fn sides(lens: &Lens) -> [Vec4; 4] {
    let row = |i| lens.view_proj.row(i);
    [
        row(3) + row(0),
        row(3) - row(0),
        row(3) + row(1),
        row(3) - row(1),
    ]
    .map(|p| p / p.truncate().length())
}

impl Actors for Floor {
    fn restyle(&mut self, kit: &Kit<'_>) -> Result<()> {
        let device = &kit.gpu.device;
        let numbers = format!("const OCCLUDERS={}u; {}", crate::OCCLUDERS, blocks());
        let module = checked(kit.gpu, "Forest floor", || {
            shader(
                device,
                "Forest floor",
                &[
                    kit.prelude,
                    &numbers,
                    include_str!("../shaders/crowd_floor.wgsl"),
                ],
            )
        })?;
        let read = BufferBindingType::Storage { read_only: true };
        let write = BufferBindingType::Storage { read_only: false };
        let layout = |label, entries: &[BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let all = VISIBLE | ShaderStages::FRAGMENT;
        let own = ShaderStages::COMPUTE;
        let vertex = ShaderStages::VERTEX;
        let pages = |binding| texture_entry(binding, FLOAT, TextureViewDimension::D2Array);
        let layouts = [
            layout(
                "Ground and view of plants",
                &[
                    uniform(0, VISIBLE, false),
                    uniform(1, all, false),
                    buffer(2, all, read, false),
                    picture(3, TextureViewDimension::D2Array),
                    picture(4, TextureViewDimension::D2Array),
                    uniform(5, VISIBLE, false),
                    // Picking reads only today's maps. History is consumed by floor_gbuf_vs.
                    BindGroupLayoutEntry {
                        visibility: vertex,
                        ..picture(6, TextureViewDimension::D2Array)
                    },
                    BindGroupLayoutEntry {
                        visibility: vertex,
                        ..picture(7, TextureViewDimension::D2Array)
                    },
                ],
            ),
            layout(
                "Picking plants",
                &[
                    buffer(0, own, read, false),
                    buffer(1, own, read, false),
                    buffer(2, own, read, false),
                    buffer(3, own, write, false),
                    buffer(4, own, write, false),
                    buffer(5, own, write, false),
                    buffer(6, own, write, false),
                ],
            ),
            layout(
                "Plants in sight",
                &[
                    buffer(0, vertex, read, false),
                    buffer(1, vertex, read, false),
                    buffer(2, vertex, read, false),
                    uniform(3, vertex, true),
                    pages(4),
                    pages(5),
                    sampler_entry(6, SamplerBindingType::Filtering),
                    buffer(7, vertex, read, false),
                    buffer(8, vertex, read, false),
                ],
            ),
            layout(
                "Remember plants",
                &[
                    buffer(0, own, read, false),
                    buffer(1, own, read, false),
                    buffer(2, own, read, false),
                    buffer(3, own, read, false),
                    buffer(4, own, write, false),
                    buffer(5, own, write, false),
                ],
            ),
        ];
        let make = |label,
                    group,
                    vertex,
                    fragment,
                    targets: &[Option<ColorTargetState>],
                    samples,
                    compare: CompareFunction,
                    writes| {
            let lowers = compare == CompareFunction::LessEqual;
            Gpu::render_pipeline(
                device,
                &RenderPipelineDescriptor {
                    label: Some(label),
                    layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                        label: Some(label),
                        bind_group_layouts: &[Some(group), Some(&layouts[0]), Some(&layouts[2])],
                        immediate_size: 0,
                    })),
                    vertex: VertexState {
                        module: &module,
                        entry_point: Some(vertex),
                        buffers: &[Some(VertexBufferLayout {
                            array_stride: CORNER,
                            step_mode: VertexStepMode::Vertex,
                            attributes: &vertex_attr_array![0=>Sint16x4,1=>Sint16x2,2=>Unorm16x2,3=>Snorm8x4,4=>Uint8x4],
                        })],
                        compilation_options: Default::default(),
                    },
                    primitive: PrimitiveState::default(),
                    depth_stencil: Some(DepthStencilState {
                        format: DEPTH,
                        depth_write_enabled: Some(writes),
                        depth_compare: Some(compare),
                        stencil: Default::default(),
                        bias: if lowers {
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
                    fragment: Some(FragmentState {
                        module: &module,
                        entry_point: Some(fragment),
                        targets,
                        compilation_options: Default::default(),
                    }),
                    multiview_mask: None,
                    cache: None,
                },
            )
        };
        let target = |write_mask| {
            [Some(ColorTargetState {
                format: HDR,
                blend: None,
                write_mask,
            })]
        };
        use CompareFunction::{Equal, GreaterEqual, LessEqual};
        let light = target(ColorWrites::ALL);
        let gbuf_depth = GBUFFER_TARGETS.map(|t| {
            t.map(|s| ColorTargetState {
                write_mask: ColorWrites::empty(),
                ..s
            })
        });
        self.look = Some(checked(kit.gpu, "Forest floor", || {
            let step = |label, entry| {
                compute(
                    device,
                    &module,
                    label,
                    entry,
                    &[Some(kit.scene), Some(&layouts[0]), Some(&layouts[1])],
                )
            };
            Pipelines {
                reflected: kit.rays.then(|| {
                    make(
                        "Grass in mirrors",
                        kit.scene,
                        "floor_reflected_vs",
                        "floor_reflected_fs",
                        &light,
                        1,
                        GreaterEqual,
                        true,
                    )
                }),
                cover: make(
                    "Cover of plants",
                    kit.scene,
                    "floor_vs",
                    "floor_cover_fs",
                    &target(ColorWrites::empty()),
                    SAMPLES,
                    GreaterEqual,
                    true,
                ),
                cover_gbuffer: ["floor_cover_gbuf_fs", "floor_solid_shadow_fs"].map(|entry| {
                    make(
                        "Cover of plants (G-buffer)",
                        kit.scene,
                        "floor_vs",
                        entry,
                        &gbuf_depth,
                        1,
                        GreaterEqual,
                        true,
                    )
                }),
                lit: [
                    make(
                        "Plants", kit.scene, "floor_vs", "floor_fs", &light, SAMPLES, Equal, false,
                    ),
                    make(
                        "Stones among plants",
                        kit.scene,
                        "floor_vs",
                        "floor_fs",
                        &light,
                        SAMPLES,
                        GreaterEqual,
                        true,
                    ),
                ],
                gbuffer: make(
                    "Plants (G-buffer)",
                    kit.scene,
                    "floor_gbuf_vs",
                    "floor_gbuf_fs",
                    &GBUFFER_TARGETS,
                    1,
                    Equal,
                    false,
                ),
                shadow: ["floor_shadow_fs", "floor_solid_shadow_fs"].map(|entry| {
                    make(
                        "Shade of plants",
                        kit.cascade,
                        "floor_shadow_vs",
                        entry,
                        &[],
                        1,
                        LessEqual,
                        true,
                    )
                }),
                pick: step("Picking plants", "floor_pick"),
                count: step("Counting plants", "floor_count"),
                sort: step("Sorting plants", "floor_sort"),
                remember: compute(
                    device,
                    &module,
                    "Remember plants",
                    "floor_remember",
                    &[Some(&layouts[3])],
                ),
                sampler: crate::pack::sampler(device),
                layouts: layouts.clone(),
            }
        })?);
        self.groups = None;
        Ok(())
    }
    fn floored(&self) -> bool {
        !self.hidden && !self.tiles.is_empty()
    }
    fn floor_pressed(&self) -> bool {
        self.pressed()
    }
    fn grow(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        scene: &Scene<'_>,
        on: &mut Growth<'_>,
    ) {
        self.path =
            scene.settings.rays && scene.settings.view == 0 && scene.settings.picture.bounce != 0;
        self.drawing = None;
        if self.hidden || self.kept.is_none() {
            return;
        }
        let lens = scene.lens;
        let side = self.side.max(1);
        let eye = lens.anchor.translated(lens.eye.as_dvec3().to_array());
        // Tiles count from one near by, or f32 would not tell two blades apart.
        let here = eye.cell.map(|c| c.div_euclid(side));
        let near = |b: &[i128; 2]| (0..2).all(|k| (b[k] - here[k]).abs() < 256);
        if self.base.filter(near).is_none() {
            (self.base, self.changed) = (Some(here), true);
        }
        let base = self.base.unwrap_or(here);
        if std::mem::take(&mut self.changed) {
            self.lists.clear();
            for (tile, &[first, count]) in &self.tiles {
                let at = [0, 1].map(|k| (tile[k] - base[k]) as i32);
                self.lists
                    .extend((0..count.div_ceil(CHUNK)).map(|k| k * CHUNK).map(|k| {
                        [
                            at[0],
                            at[1],
                            (first + k) as i32,
                            CHUNK.min(count - k) as i32,
                        ]
                    }));
            }
            let chunks = self.chunks.get_or_insert_with(|| {
                Stream::new(&gpu.device, "Groups of plants", BufferUsages::STORAGE)
            });
            if chunks.reserve(&gpu.device, size_of_val(&self.lists[..])) {
                self.groups = None;
            }
            chunks.write(gpu, bytemuck::cast_slice(&self.lists));
        }
        if scene.settings.wants_targets() != self.history.is_some() {
            self.history = scene
                .settings
                .wants_targets()
                .then(|| History::new(&gpu.device, on.under.ground.texture()));
            self.groups = None;
        }
        if let Some(history) = &mut self.history {
            for [first, count] in history.replaced.drain(..) {
                cmd.clear_buffer(
                    &history.slots,
                    u64::from(first) * 4,
                    Some(u64::from(count) * 4),
                );
            }
        }
        if self
            .groups
            .as_ref()
            .is_none_or(|groups| groups.maps != on.under.maps)
        {
            self.bind(gpu, on.under);
        }
        if !self.shows() {
            return;
        }
        self.now = on.under.now;
        let (Some(look), Some(groups), Some(kept)) = (&self.look, &self.groups, &self.kept) else {
            return;
        };
        let previous = self.last.unwrap_or_else(Previous::zeroed);
        let dt = on.under.placed.under.z.min(1.);
        // Gusts go with the wind. They start again after some kilometres, where nobody can tell.
        let mut came = Vec2::new(previous.wind.z, previous.wind.w);
        came += Vec2::from(self.wind) * dt;
        if came.length() > 4096. {
            came = Vec2::ZERO;
        }
        let corner = Location::at_cell(base[0] * side, base[1] * side)
            .on(eye.chart)
            .relative_to(lens.anchor);
        let pixel = lens.pixel_at(1.);
        // Distances count as they are on a screen of 1440 lines.
        const USUAL: f32 = 0.00072;
        self.zoom = (pixel / USUAL).clamp(0.6, 1.6) / self.reach.max(0.1);
        let sight = Sight {
            sides: sides(lens),
            base: Vec4::new(
                corner[0] as f32,
                corner[2] as f32,
                (side as f64 * CELL) as f32,
                pixel,
            ),
            wind: Vec2::from(self.wind).extend(came.x).extend(came.y),
            more: Vec4::new(0., self.dense, self.zoom, self.lists.len() as f32),
            previous,
            blasts: {
                let mut packed = [Vec4::ZERO; 4];
                let mut n = 0;
                for &(at, speed, reach) in &self.blasts {
                    if n >= packed.len() {
                        break;
                    }
                    if speed > 0. && reach > 0. {
                        let rel = at.relative_to(lens.anchor);
                        packed[n] = Vec4::new(rel[0] as f32, rel[2] as f32, speed, reach);
                        n += 1;
                    }
                }
                packed
            },
        };
        self.drawing = Some(Previous {
            maps: on.under.placed,
            base: sight.base,
            wind: sight.wind,
            eye: lens.eye.extend(1.),
            blasts: sight.blasts,
        });
        gpu.queue
            .write_buffer(&kept.sight, 0, bytemuck::bytes_of(&sight));
        cmd.clear_buffer(&kept.counts, 0, None);
        let mut p = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Picking plants"),
            timestamp_writes: on.meter.compute("Picking plants"),
        });
        p.set_bind_group(0, on.scene, &[]);
        p.set_bind_group(1, &groups.around[self.now], &[]);
        p.set_bind_group(2, &groups.picks, &[]);
        p.set_pipeline(&look.pick);
        // Rows of so many, as the shader counts them.
        const ROW: usize = 1 << 15;
        let count = self.lists.len();
        p.dispatch_workgroups(count.min(ROW) as u32, count.div_ceil(ROW) as u32, 1);
        p.set_pipeline(&look.count);
        p.dispatch_workgroups(1, 1, 1);
        p.set_pipeline(&look.sort);
        p.dispatch_workgroups(SHOWN as u32 / 64, 1, 1);
        drop(p);
        if let Some((map, pipeline)) = on.grass.zip(look.reflected.as_ref()) {
            let mut p = map.begin(cmd, on.meter, on.clear);
            on.clear = false;
            p.set_pipeline(pipeline);
            p.set_bind_group(0, on.scene, &[]);
            self.draw(&mut p, 1, |shapes, kind| shapes.reflected[kind]);
        }
    }
    fn finish_picture(&mut self, encoder: &mut CommandEncoder) {
        self.last = self.drawing.take();
        if self.last.is_none() {
            self.history = None;
            self.groups = None;
            return;
        }
        let (Some(history), Some(groups), Some(look)) = (&self.history, &self.groups, &self.look)
        else {
            return;
        };
        let Some(remember) = &groups.remember else {
            return;
        };
        encoder.copy_texture_to_texture(
            groups.ground.as_image_copy(),
            history.ground.texture().as_image_copy(),
            groups.ground.size(),
        );
        encoder.clear_buffer(&history.slots, 0, None);
        let mut pass = encoder.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Remember plants"),
            timestamp_writes: None,
        });
        pass.set_pipeline(&look.remember);
        pass.set_bind_group(0, remember, &[]);
        pass.dispatch_workgroups((BINS / 2) as u32, 1, 1);
    }
    fn shadow(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        self.shade(pass, cascade);
    }
    fn crowns(&self, pass: &mut RenderPass<'_>, cascade: usize) {
        self.shade(pass, cascade);
    }
    fn picked_totals(&self) -> Option<&Buffer> {
        self.kept
            .as_ref()
            .filter(|_| self.shows())
            .map(|k| &k.counts)
    }
    fn candidates(&self, list: &mut crate::Candidates) {
        if self.shows()
            && let (Some(kept), Some(shapes)) = (&self.kept, &self.shapes)
        {
            list.1 = Some(
                [
                    &kept.picked,
                    &shapes.kinds,
                    &kept.counts,
                    &kept.order,
                    &kept.draws,
                ]
                .map(Clone::clone),
            );
        }
    }
    fn selected(&self, pass: &mut RenderPass<'_>, draws: &mut crate::Indirect<'_>, gbuf: bool) {
        if draws.late {
            if gbuf {
                self.opaque_gbuffer(pass)
            } else {
                self.opaque(pass)
            }
        }
    }
    fn opaque(&self, pass: &mut RenderPass<'_>) {
        // The G-buffer already drew the grass. It has no plain panel seams.
        if self.path {
            return;
        }
        let Some(look) = self.look.as_ref().filter(|_| self.shows()) else {
            return;
        };
        pass.set_pipeline(&look.lit[1]);
        self.draw(pass, 0, |shapes, kind| shapes.solid[kind]);
        pass.set_pipeline(&look.cover);
        self.draw(pass, 0, |shapes, kind| !shapes.solid[kind]);
        pass.set_pipeline(&look.lit[0]);
        self.draw(pass, 0, |shapes, kind| !shapes.solid[kind]);
    }
    fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>) {
        let Some(look) = self.look.as_ref().filter(|_| self.shows()) else {
            return;
        };
        for solid in [true, false] {
            pass.set_pipeline(&look.cover_gbuffer[usize::from(solid)]);
            self.draw(pass, 0, |shapes, kind| shapes.solid[kind] == solid);
        }
        pass.set_pipeline(&look.gbuffer);
        self.draw(pass, 0, |_, _| true);
    }
}
/// What [`Actors::grow`] gets of a frame.
pub struct Growth<'a> {
    pub(crate) grass: Option<&'a Grass>,
    pub(crate) clear: bool,
    pub under: &'a Under,
    /// Bind group 0 as in the opaque pass.
    pub scene: &'a BindGroup,
    pub(crate) meter: &'a mut Meter,
}

/// Overhead cover of the nearest blades. The shadow list also includes
/// those behind the camera. A one-texel blank stands in when hidden.
pub(crate) struct Grass {
    pub colour: TextureView,
    depth: TextureView,
    pub active: bool,
}

impl Grass {
    pub fn new(device: &Device, active: bool) -> Self {
        let side = if active { 512 } else { 1 };
        let view = |format| {
            crate::gpu::texture(
                device,
                "Grass in mirrors",
                [side; 2],
                format,
                TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING,
            )
            .create_view(&Default::default())
        };
        Self {
            colour: view(HDR),
            depth: view(DEPTH),
            active,
        }
    }
    pub fn begin<'a>(
        &self,
        cmd: &'a mut CommandEncoder,
        meter: &mut Meter,
        clear: bool,
    ) -> RenderPass<'a> {
        pass(
            cmd,
            meter,
            "Grass in mirrors",
            Some(&self.colour),
            Some(&self.depth),
            clear,
        )
    }
}
