//! The picture from below a water surface. A lens of a few centimetres sits in
//! front of the eye. What it sees through water is a picture of its own, drawn
//! as if the eye were all under, and the two meet in the line where the
//! surface crosses the lens. Away from water nothing here costs anything.
use super::{
    Churn, Wake,
    frame::Frame,
    gpu::*,
    ground::placed_layout,
    meter::Meter,
    targets::{Layer, pass},
};
use crate::camera::{Lens, NEAR};
use glam::{DVec2, DVec3, Vec3, Vec4};
use oxel_ground::{CELL, Mesh, sky::wind::Flow, swell::Picture, wind_sea::WindSea};
use wgpu::*;

/// Metres from the eye to the glass, which makes it 62 mm high. As wide as the
/// port of a small housing, so that a slow dive crosses it in a few tenths of
/// a second.
const GLASS: f64 = 0.07;
/// Metres above and below the water in which its line on the glass still shows.
const CLIMB: f64 = 0.012;
/// Height of the ripples that lap at the glass and that the drawn mesh does not
/// know, as in the shader.
const LAPS: f64 = 0.0036;
/// Heights of the glass that remember when they were wet, and metres between
/// them, as in the shader.
const ROWS: usize = 16;
const ROW: f64 = 0.0125;
/// Seconds until the last drop has run off.
const DRY: f64 = 2.6;
/// Texels along each side of the chart, and metres in one of them, near and
/// far. The near ones are the cells of the simulation.
pub const CHART: u32 = 128;
const TEXELS: [f64; 2] = [CELL, 8. * CELL];
/// The chart is drawn while water lies within so many metres, 69: as far as
/// `water_down` knows any. With 0 that is only within 9 m of what the camera looks
/// at, as for the sunlight below ripples. It costs two passes over the ground.
const CHARTED_M: f64 = 0.48 * CHART as f64 * TEXELS[1];

/// Cell widths in metres. The last chart reaches beyond MIRROR_REACH
/// even from a pane 36 m away and with one texel lost to snapping.
const MIRROR_CELLS: [u16; 2] = [5, 25];

/// Two coarser scales reach the edge of a reflection. Snap the charts
/// to whole texels so a moving eye sees the same stretches of water.
pub fn mirror_pools(eye: Vec3) -> [Vec4; 2] {
    MIRROR_CELLS.map(|step| {
        let texel = f32::from(step);
        let width = CHART as f32 * texel;
        let corner = |v: f32| (v / texel).floor() * texel - 0.5 * width;
        Vec4::new(corner(eye.x), corner(eye.z), 1. / width, 0.)
    })
}

/// Texels along each side of a net of sunlight and its depths, as in the
/// shaders. The strips of the falling surface reach over the rim, since light
/// moves sideways.
const NET: u32 = 512;
const NET_LAYERS: usize = 4;
const NET_ROWS: u32 = 256 + 2 * 12;

/// What the lens is in.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dip {
    /// Some of it looks through air, and some through water.
    pub above: bool,
    pub below: bool,
    /// Water lies around, so that its bed may show.
    pub near: bool,
    /// Some lies as far as the chart reaches. Light bends in it, and nobody may see
    /// that begin when they come closer.
    pub charted: bool,
    /// Lowest height of the water at the lens over the eye. All glass below it is
    /// wet.
    line: Option<f64>,
    /// Height of some water nearby in the frame of the mesh, from which the chart
    /// counts. It has 16 bits, so it is only fine close to that.
    level: f64,
}

impl Dip {
    /// When water rendering is turned off: above air, no underwater or chart passes.
    pub fn dry() -> Self {
        Self {
            above: true,
            below: false,
            near: false,
            charted: false,
            line: None,
            level: 0.,
        }
    }
    /// Look up how the drawn water lies over the lens.
    pub fn new(
        lens: &Lens,
        mesh: &Mesh,
        wakes: &[Wake<'_>],
        churns: &[Churn<'_>],
        swell: Option<&Picture>,
        wind_sea: Option<(&WindSea, &Flow, f64)>,
        lag_s: f64,
    ) -> Self {
        let mut dip = Self {
            above: false,
            below: false,
            near: false,
            charted: false,
            line: None,
            level: f64::from(lens.focus.y),
        };
        let flow_at_frame = wind_sea.map(|(_, flow, _)| flow.rewound(lag_s));
        for i in 0..=8 {
            for k in 0..=4 {
                let ndc = DVec2::new(f64::from(i) / 4. - 1., f64::from(k) / 2. - 1.);
                let at: DVec3 = lens.inverse.project_point3(ndc.extend(NEAR / GLASS));
                let at = lens.anchor.translated(at.to_array());
                let Some([level, depth]) = mesh.water_depth_at(at) else {
                    dip.above = true;
                    continue;
                };
                let rides = wakes
                    .iter()
                    .map(|w| w.height_at(at, lag_s))
                    .chain(churns.iter().map(|c| c.height_at(at)));
                let (lift, ride) = rides
                    .map(f64::from)
                    .fold((0., 0.), |(sum, most), h| (sum + h, most + h.abs()));
                let waves = swell.map_or([0.; 2], |s| s.lifts(at, lag_s));
                let (wind_h, wind_ride) = match (wind_sea, &flow_at_frame) {
                    (Some((sea, _, t)), Some(flow)) if sea.active > 0 => {
                        let gust = (1. + 0.35 * flow.gust_along(at)).clamp(0.35, 1.75);
                        (sea.eval(at, t, depth, gust).height, sea.max_amplitude())
                    }
                    _ => (0., 0.),
                };
                // Apply the same combined breaking cap (`wake_lift` in surface.wgsl) as the drawn mesh.
                let raw_lift = lift + waves[0] + wind_h;
                let crest = 0.39 * depth;
                let lift = raw_lift.clamp(-crest, crest);
                let ride = (ride + waves[1] + wind_ride).min(crest);
                let over = level - at.local[1];
                dip.above |= over < ride + CLIMB;
                dip.below |= over > -ride - CLIMB;
                dip.level = level + lift - lens.anchor.local[1];
                let line = dip.level - f64::from(lens.eye.y) - LAPS;
                dip.line = Some(dip.line.map_or(line, |low| low.min(line)));
            }
        }
        // Within the reach of the near half of the chart and of a net that
        // still shows its threads.
        let around = (0..81).find_map(|i| {
            let [x, z] = [i % 9, i / 9].map(|k| 2.2 * f64::from(k - 4));
            let at = Self::middle(lens, false).as_dvec3() + DVec3::new(x, 0., z);
            mesh.water_at(lens.anchor.translated(at.to_array()))
        });
        dip.near = dip.below || around.is_some();
        // The mesh has its middle at the focus, and the chart at times at the eye.
        dip.charted = dip.near || mesh.is_wet_around(CHARTED_M);
        if let Some(level) = around.filter(|_| dip.line.is_none()) {
            dip.level = level - lens.anchor.local[1];
        }
        dip
    }
    /// Middle of the chart: the eye under water, or else what it looks at.
    fn middle(lens: &Lens, below: bool) -> Vec3 {
        if below { lens.eye } else { lens.focus }
    }
}

/// What the lens remembers of the water it was in.
pub struct Port {
    /// The world's seconds and the line of the water at the latest picture.
    last: Option<(f64, f64)>,
    /// When water last covered each height of the glass.
    wet: [f64; ROWS],
    dives: u32,
}
impl Default for Port {
    fn default() -> Self {
        Self {
            last: None,
            wet: [f64::NEG_INFINITY; ROWS],
            dives: 0,
        }
    }
}
impl Port {
    fn height(row: usize) -> f64 {
        (row as f64 + 0.5 - 0.5 * ROWS as f64) * ROW
    }
    /// Take note of a picture at a moment of the world. It may stand still or
    /// start again.
    pub fn see(&mut self, dip: &Dip, time: f64) {
        let line = dip.line.unwrap_or(f64::NEG_INFINITY);
        let (then, before) = self
            .last
            .filter(|l| (0. ..1.).contains(&(time - l.0)))
            .unwrap_or_else(|| {
                *self = Self {
                    dives: self.dives,
                    ..Self::default()
                };
                (time, line)
            });
        self.last = Some((time, line));
        let dt = time - then;
        let covered = |line: f64| line > Self::height(ROWS - 1);
        self.dives += u32::from(covered(line) && !covered(before));
        for (row, wet) in self.wet.iter_mut().enumerate() {
            let y = Self::height(row);
            if y < line {
                *wet = time;
            } else if y < before {
                // The line came by since the latest picture.
                let share = if line.is_finite() {
                    (before - y) / (before - line)
                } else {
                    0.
                };
                *wet = then + dt * share;
            }
        }
    }
    /// Seconds since water covered each height.
    fn ages(&self) -> [f64; ROWS] {
        let now = self.last.map_or(0., |l| l.0);
        self.wet.map(|wet| (now - wet).min(100.))
    }
    /// Whether anything of it still shows.
    pub fn is_wet(&self) -> bool {
        self.ages().iter().any(|age| *age < DRY)
    }
}

pub fn layout(device: &Device) -> BindGroupLayout {
    let both = |entry| BindGroupLayoutEntry {
        visibility: ShaderStages::VERTEX_FRAGMENT,
        ..entry
    };
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Chart of the water"),
        entries: &[
            uniform_entry(0),
            both(sampler_entry(4, SamplerBindingType::Filtering)),
            both(sampler_entry(6, SamplerBindingType::Filtering)),
            uniform_entry(12),
            both(texture_entry(15, FLOAT, TextureViewDimension::D2Array)),
            both(texture_entry(20, FLOAT, TextureViewDimension::D2Array)),
            both(texture_entry(24, FLOAT, TextureViewDimension::D2Array)),
        ],
    })
}

fn net_layout(device: &Device) -> BindGroupLayout {
    let vertex = |entry| BindGroupLayoutEntry {
        visibility: ShaderStages::VERTEX,
        ..entry
    };
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Falling light"),
        entries: &[
            uniform_entry(0),
            vertex(sampler_entry(4, SamplerBindingType::Filtering)),
            vertex(texture_entry(11, FLOAT, TextureViewDimension::D3)),
            uniform_entry(12),
        ],
    })
}
fn net_pipeline(device: &Device, module: &ShaderModule) -> RenderPipeline {
    let add = BlendComponent {
        src_factor: BlendFactor::One,
        dst_factor: BlendFactor::One,
        operation: BlendOperation::Add,
    };
    Gpu::render_pipeline(
        device,
        &RenderPipelineDescriptor {
            label: Some("Net of sunlight"),
            layout: Some(&device.create_pipeline_layout(&PipelineLayoutDescriptor {
                label: Some("Net of sunlight"),
                bind_group_layouts: &[Some(&net_layout(device))],
                immediate_size: 0,
            })),
            vertex: VertexState {
                module,
                entry_point: Some("net_vs"),
                buffers: &[],
                compilation_options: Default::default(),
            },
            primitive: PrimitiveState {
                topology: PrimitiveTopology::TriangleStrip,
                ..Default::default()
            },
            depth_stencil: None,
            multisample: Default::default(),
            fragment: Some(FragmentState {
                module,
                entry_point: Some("net_fs"),
                targets: &[Some(ColorTargetState {
                    format: TextureFormat::R16Float,
                    blend: Some(BlendState {
                        color: add,
                        alpha: add,
                    }),
                    write_mask: ColorWrites::ALL,
                })],
                compilation_options: Default::default(),
            }),
            multiview_mask: None,
            cache: None,
        },
    )
}

fn swash_layout(device: &Device) -> BindGroupLayout {
    let unfilterable = TextureSampleType::Float { filterable: false };
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Swash wetness"),
        entries: &[
            uniform_entry(0),
            texture_entry(1, FLOAT, TextureViewDimension::D2),
            texture_entry(2, unfilterable, TextureViewDimension::D2),
        ],
    })
}

pub struct Pipelines {
    net: RenderPipeline,
    chart: RenderPipeline,
    levels: RenderPipeline,
    swash: RenderPipeline,
    deep: RenderPipeline,
    roof: RenderPipeline,
    /// The style's finish into a print, and the lens that shows the prints.
    develop: RenderPipeline,
    lens: RenderPipeline,
}

impl Pipelines {
    pub fn new(
        device: &Device,
        module: &ShaderModule,
        [scene, behind, air, chart, prints, posts]: [&BindGroupLayout; 6],
        format: TextureFormat,
    ) -> Self {
        let both = [Some(scene), Some(behind)];
        let spec = Pipeline {
            label: "Water between the eye and things",
            shader: module,
            layouts: &both,
            buffers: &[],
            vertex: "full_vs",
            fragment: Some("deep_fs"),
            format: HDR,
            depth: Some(CompareFunction::Always),
            blend: Some(BlendState::REPLACE),
            cull: None,
            samples: 1,
        };
        let ground = [Some(placed_layout())];
        let chart = Pipeline {
            label: "Chart of the water",
            layouts: &[Some(chart), None, None, Some(posts)],
            buffers: &ground,
            vertex: "chart_vs",
            fragment: Some("chart_fs"),
            format: CHARTED,
            depth: None,
            ..spec
        };
        let swash = swash_layout(device);
        Self {
            net: net_pipeline(device, module),
            deep: spec.create(device),
            chart: chart.create_for(device, &[(CHARTED, None); 2]),
            levels: Pipeline {
                label: "Water levels in mirrors",
                fragment: Some("levels_fs"),
                ..chart
            }
            .create(device),
            swash: Pipeline {
                label: "Swash wetness",
                layouts: &[None, Some(&swash)],
                fragment: Some("swash_fs"),
                format: SWASH_MEM,
                depth: None,
                blend: None,
                ..spec
            }
            .create_for(device, &[(SWASH_MEM, None), (CHARTED, None)]),
            roof: Pipeline {
                label: "Surface from below",
                layouts: &[Some(scene), Some(behind), None, Some(posts)],
                buffers: &ground,
                vertex: "wet_vs",
                fragment: Some("roof_fs"),
                depth: Some(CompareFunction::Greater),
                blend: None,
                cull: Some(Face::Front),
                ..spec
            }
            .create(device),
            develop: Pipeline {
                label: "Print",
                layouts: &[Some(scene), Some(behind), Some(air)],
                fragment: Some("linear_fs"),
                depth: None,
                blend: None,
                ..spec
            }
            .create(device),
            lens: Pipeline {
                label: "Lens",
                layouts: &[Some(scene), Some(prints)],
                fragment: Some(if format.is_srgb() {
                    "linear_lens_fs"
                } else {
                    "gamma_lens_fs"
                }),
                format,
                depth: None,
                blend: None,
                ..spec
            }
            .create(device),
        }
    }
}

pub fn prints_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Finished pictures"),
        entries: &[
            texture_entry(0, FLOAT, TextureViewDimension::D2),
            texture_entry(1, FLOAT, TextureViewDimension::D2),
            sampler_entry(2, SamplerBindingType::Filtering),
        ],
    })
}

/// Targets that only a wet lens needs, made at the first dive.
pub struct Wet {
    /// The picture from below, and its depth.
    pub sunk: Layer,
    /// Both pictures in the style's final colours, from above and from below.
    prints: [TextureView; 2],
    pub print_size: [u32; 2],
    group: BindGroup,
}
impl Wet {
    pub fn new(
        device: &Device,
        behind: &BindGroupLayout,
        prints: &BindGroupLayout,
        size: [u32; 2],
        print_size: [u32; 2],
        clouds: &TextureView,
    ) -> Self {
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        let views = ["Print from above", "Print from below"].map(|label| {
            texture(device, label, print_size, HDR, usage).create_view(&Default::default())
        });
        let sampler = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let [above, below] = views.each_ref().map(BindingResource::TextureView);
        Self {
            sunk: Layer::new(device, behind, size, TextureUsages::COPY_DST, clouds),
            group: group(
                device,
                prints,
                &[above, below, BindingResource::Sampler(&sampler)],
            ),
            prints: views,
            print_size,
        }
    }
}

const CHARTED: TextureFormat = TextureFormat::Rgba16Float;
/// Full-precision history for swash wetness so small per-frame decay never quantizes to 1.
const SWASH_MEM: TextureFormat = TextureFormat::Rg32Float;

/// A texture of square layers that passes write one by one.
struct Layered {
    whole: TextureView,
    layers: Vec<TextureView>,
}
impl Layered {
    fn new(device: &Device, label: &str, side: u32, count: usize, format: TextureFormat) -> Self {
        let texture = device.create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: side,
                height: side,
                depth_or_array_layers: count as u32,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format,
            usage: TextureUsages::RENDER_ATTACHMENT
                | TextureUsages::TEXTURE_BINDING
                | TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let layer = |i| {
            texture.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2),
                base_array_layer: i,
                array_layer_count: Some(1),
                ..Default::default()
            })
        };
        Self {
            layers: (0..count as u32).map(layer).collect(),
            whole: texture.create_view(&TextureViewDescriptor {
                dimension: Some(TextureViewDimension::D2Array),
                ..Default::default()
            }),
        }
    }
}

/// Time step and drying scales for the beach swash wet band.
#[derive(Clone, Copy, Debug)]
pub struct SwashStep {
    pub mirrors: bool,
    pub corner: [i128; 2],
    pub time: f64,
    pub cut: bool,
    pub dries_s: f64,
    pub sheen_s: f64,
    pub caustics: bool,
}

pub struct Depths {
    chart: Layered,
    charts: Vec<BindGroup>,
    swash_prev: Texture,
    swash_next: Texture,
    swash_next_view: TextureView,
    swash_uniform: Buffer,
    swash_group: BindGroup,
    last_swash: Option<([i128; 2], f64)>,
    swash_hot: f64,
    net: Layered,
    nets: Vec<BindGroup>,
}

impl Depths {
    pub fn new(
        device: &Device,
        layout: &BindGroupLayout,
        frame: &Buffer,
        [wakes, churns, swells, noise]: [&TextureView; 4],
        repeat: &Sampler,
    ) -> Self {
        let linear = device.create_sampler(&SamplerDescriptor {
            mag_filter: FilterMode::Linear,
            min_filter: FilterMode::Linear,
            ..Default::default()
        });
        let index = |layer: usize| {
            util::DeviceExt::create_buffer_init(
                device,
                &util::BufferInitDescriptor {
                    label: Some("Layer index"),
                    contents: bytemuck::cast_slice(&[layer as u32, 0, 0, 0]),
                    usage: BufferUsages::UNIFORM,
                },
            )
        };
        let bind = |layout: &BindGroupLayout, layer, items: &[(u32, BindingResource<'_>)]| {
            let index = index(layer);
            let both = [
                (0, frame.as_entire_binding()),
                (12, index.as_entire_binding()),
            ];
            let entries: Vec<_> = both
                .into_iter()
                .chain(items.iter().cloned())
                .map(|(binding, resource)| BindGroupEntry { binding, resource })
                .collect();
            device.create_bind_group(&BindGroupDescriptor {
                label: None,
                layout,
                entries: &entries,
            })
        };
        let falling = net_layout(device);
        // Waves and sediment (0,1), swash (2), distant water (3,4),
        // depth below each displaced wave (5,6). One sampled texture.
        let chart = Layered::new(device, "Chart of the water", CHART, 7, CHARTED);
        let swash_prev = texture(
            device,
            "Swash wetness previous",
            [CHART, CHART],
            SWASH_MEM,
            TextureUsages::TEXTURE_BINDING | TextureUsages::COPY_DST,
        );
        let swash_next = texture(
            device,
            "Swash wetness next",
            [CHART, CHART],
            SWASH_MEM,
            TextureUsages::RENDER_ATTACHMENT | TextureUsages::COPY_SRC,
        );
        let swash_prev_view = swash_prev.create_view(&Default::default());
        let swash_next_view = swash_next.create_view(&Default::default());
        let swash_uniform = util::DeviceExt::create_buffer_init(
            device,
            &util::BufferInitDescriptor {
                label: Some("Swash wetness step"),
                contents: bytemuck::cast_slice(&[0_f32; 4]),
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
            },
        );
        let swash_group = group(
            device,
            &swash_layout(device),
            &[
                swash_uniform.as_entire_binding(),
                BindingResource::TextureView(&chart.layers[0]),
                BindingResource::TextureView(&swash_prev_view),
            ],
        );
        Self {
            chart,
            charts: (0..4)
                .map(|k| {
                    let [wakes, churns, swells] =
                        [wakes, churns, swells].map(BindingResource::TextureView);
                    let [repeat, linear] = [repeat, &linear].map(BindingResource::Sampler);
                    bind(
                        layout,
                        k,
                        &[
                            (4, repeat),
                            (6, linear),
                            (15, wakes),
                            (20, churns),
                            (24, swells),
                        ],
                    )
                })
                .collect(),
            swash_prev,
            swash_next,
            swash_next_view,
            swash_uniform,
            swash_group,
            last_swash: None,
            swash_hot: 0.,
            net: Layered::new(
                device,
                "Net of sunlight",
                NET,
                NET_LAYERS,
                TextureFormat::R16Float,
            ),
            nets: (0..NET_LAYERS)
                .map(|k| {
                    bind(
                        &falling,
                        k,
                        &[
                            (4, BindingResource::Sampler(repeat)),
                            (11, BindingResource::TextureView(noise)),
                        ],
                    )
                })
                .collect(),
        }
    }
    pub fn views(&self) -> [TextureView; 2] {
        [&self.chart, &self.net].map(|t| t.whole.clone())
    }
    /// True while recently washed sand still has remaining drying wetness to track.
    pub fn swash_active(&self) -> bool {
        self.swash_hot > 0. && self.last_swash.is_some()
    }

    /// Record the chart, swash wet band, and near water the sunlight below it.
    /// `oxel-ground` draws the ground's triangles for one of its layers.
    #[expect(
        clippy::too_many_arguments,
        reason = "passes encoder, meter, pipelines, dip, swash step and terrain callback"
    )]
    pub fn survey(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        dip: &Dip,
        swash: SwashStep,
        terrain: impl Fn(&mut RenderPass<'_>, usize),
    ) {
        if swash.mirrors {
            for (i, label) in ["Water across a mirror", "Water at the horizon"]
                .into_iter()
                .enumerate()
            {
                // Layer 2 belongs to the swash history.
                let mut p = pass(
                    cmd,
                    meter,
                    label,
                    Some(&self.chart.layers[3 + i]),
                    None,
                    true,
                );
                p.set_bind_group(0, &self.charts[2 + i], &[]);
                p.set_pipeline(&look.levels);
                terrain(&mut p, 2 + i);
            }
        }
        if !dip.charted && !self.swash_active() {
            self.last_swash = None;
            self.swash_hot = 0.;
            return;
        }
        if dip.charted {
            let layers = self
                .chart
                .layers
                .iter()
                .zip(&self.charts)
                .zip(["Water near", "Water around"]);
            for (k, ((view, group), label)) in layers.enumerate() {
                let colors = [view, &self.chart.layers[5 + k]].map(|view| {
                    Some(RenderPassColorAttachment {
                        view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: Operations {
                            load: LoadOp::Clear(Color {
                                a: -1.,
                                ..Color::TRANSPARENT
                            }),
                            store: StoreOp::Store,
                        },
                    })
                });
                let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
                    label: Some(label),
                    color_attachments: &colors,
                    timestamp_writes: meter.pass(label),
                    ..Default::default()
                });
                p.set_bind_group(0, group, &[]);
                p.set_pipeline(&look.chart);
                terrain(&mut p, k);
            }
            self.swash_hot = 2. * 2. * swash.dries_s.max(1.);
        }
        let step = match self.last_swash.filter(|_| !swash.cut) {
            Some((old, then)) if (0. ..=1.).contains(&(swash.time - then)) => {
                let dt = swash.time - then;
                if !dip.charted {
                    self.swash_hot = (self.swash_hot - dt).max(0.);
                }
                let shift = [0, 1].map(|k| (swash.corner[k] - old[k]) as f32);
                let damp = (-dt / swash.dries_s.max(1.)).exp() as f32;
                let film = (-dt / swash.sheen_s.max(0.5)).exp() as f32;
                let signed_film = if dip.charted { film } else { -film };
                [shift[0], shift[1], damp, signed_film]
            }
            _ => {
                if !dip.charted {
                    self.swash_hot = 0.;
                }
                [1e6, 1e6, 0., if dip.charted { 0. } else { -1. }]
            }
        };
        self.last_swash = Some((swash.corner, swash.time));
        gpu.queue
            .write_buffer(&self.swash_uniform, 0, bytemuck::cast_slice(&step));
        {
            let clear = Operations {
                load: LoadOp::Clear(Color::TRANSPARENT),
                store: StoreOp::Store,
            };
            let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
                label: Some("Swash wetness"),
                color_attachments: &[
                    Some(RenderPassColorAttachment {
                        view: &self.swash_next_view,
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear,
                    }),
                    Some(RenderPassColorAttachment {
                        view: &self.chart.layers[2],
                        depth_slice: None,
                        resolve_target: None,
                        ops: clear,
                    }),
                ],
                depth_stencil_attachment: None,
                timestamp_writes: meter.pass("Swash wetness"),
                occlusion_query_set: None,
                multiview_mask: None,
            });
            p.set_bind_group(1, &self.swash_group, &[]);
            p.set_pipeline(&look.swash);
            p.draw(0..3, 0..1);
        }
        let extent = Extent3d {
            width: CHART,
            height: CHART,
            depth_or_array_layers: 1,
        };
        cmd.copy_texture_to_texture(
            self.swash_next.as_image_copy(),
            self.swash_prev.as_image_copy(),
            extent,
        );
        if !dip.charted || !dip.near || !swash.caustics {
            return;
        }
        const NETS: [&str; NET_LAYERS] = [
            "Sunlight 0.25 m down",
            "Sunlight 0.7 m down",
            "Sunlight 2 m down",
            "Sunlight 5 m down",
        ];
        for ((view, group), label) in self.net.layers.iter().zip(&self.nets).zip(NETS) {
            let mut p = pass(cmd, meter, label, Some(view), None, true);
            p.set_bind_group(0, group, &[]);
            p.set_pipeline(&look.net);
            p.draw(0..2 * (NET_ROWS + 1), 0..NET_ROWS);
        }
    }
    /// Record the picture from below into `sunk`. `behind` holds all solids
    /// and glass, and nothing of the water, in colour and depth.
    pub fn draw(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        [lit, behind]: [&BindGroup; 2],
        sunk: &Layer,
        terrain: impl Fn(&mut RenderPass<'_>),
    ) {
        let mut p = pass(
            cmd,
            meter,
            "Under water",
            Some(&sunk.view),
            Some(&sunk.z),
            false,
        );
        p.set_bind_group(0, lit, &[]);
        p.set_bind_group(1, behind, &[]);
        p.set_pipeline(&look.deep);
        p.draw(0..3, 0..1);
        p.set_pipeline(&look.roof);
        terrain(&mut p);
    }
    /// Finish the pictures the lens is in, above and below, and show them
    /// through it.
    #[expect(
        clippy::too_many_arguments,
        reason = "passes all resources for both lens passes without an extra struct"
    )]
    pub fn finish(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        [lit, air]: [&BindGroup; 2],
        pictures: [Option<&BindGroup>; 2],
        wet: &Wet,
        output: &TextureView,
    ) {
        for ((picture, print), label) in pictures
            .iter()
            .zip(&wet.prints)
            .zip(["Print from above", "Print from below"])
        {
            let Some(picture) = picture else { continue };
            let mut p = pass(cmd, meter, label, Some(print), None, true);
            p.set_bind_group(0, lit, &[]);
            p.set_bind_group(1, *picture, &[]);
            p.set_bind_group(2, air, &[]);
            p.set_pipeline(&look.develop);
            p.draw(0..3, 0..1);
        }
        let mut p = pass(cmd, meter, "Lens", Some(output), None, true);
        p.set_bind_group(0, lit, &[]);
        p.set_bind_group(1, &wet.group, &[]);
        p.set_pipeline(&look.lens);
        p.draw(0..3, 0..1);
    }
}

/// What the shaders need to know about the lens and the chart. Returns the
/// snapped world cell corner of the near chart for swash wetness tracking.
pub fn describe(
    frame: &mut Frame,
    lens: &Lens,
    dip: Dip,
    port: &Port,
    caustics: bool,
    swash_active: bool,
) -> [i128; 2] {
    frame.lens = Vec4::new(
        GLASS as f32,
        (port.dives % 512) as f32,
        f32::from(u8::from(dip.near && caustics)),
        0.,
    );
    let ages = port.ages().map(|age| age as f32);
    frame.film = std::array::from_fn(|i| Vec4::from_slice(&ages[4 * i..]));
    if !dip.charted && !swash_active {
        return [0; 2];
    }
    let middle = Dip::middle(lens, dip.below);
    let corner_for = |texel: f64| {
        let corner = |x: f32| ((f64::from(x) / texel).floor() - 0.5 * f64::from(CHART)) * texel;
        let width = f64::from(CHART) * texel;
        Vec4::new(
            corner(middle.x) as f32,
            corner(middle.z) as f32,
            (1. / width) as f32,
            dip.level as f32,
        )
    };
    if dip.charted {
        frame.pools = TEXELS.map(corner_for);
    } else {
        // Keep only the near swash chart active while drying; leave pools[1].z = 0 so pool_known = 0.
        frame.pools = [corner_for(TEXELS[0]), Vec4::ZERO];
    }
    let half = i128::from(CHART / 2);
    [
        lens.anchor.cell[0] + (f64::from(middle.x) / CELL).floor() as i128 - half,
        lens.anchor.cell[1] + (f64::from(middle.z) / CELL).floor() as i128 - half,
    ]
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Orbit;
    use oxel_ground::{Column, Domain, Location};

    #[test]
    fn the_lens_and_not_the_eye_decides_what_the_picture_shows() {
        let world = Domain::new_empty(|[x, _]: [f64; 2]| Column {
            height: if x > 40. { 0.5 } else { -2. },
            water_level: Some(0.),
            ..Column::default()
        });
        let mut mesh = Mesh::default();
        let mut dip = |x: f64, eye: f64, pitch: f64| {
            let (s, c) = f64::sin_cos(pitch);
            let target = Location::new(x, eye - 5. * s, 5. * c);
            let camera = Orbit {
                target,
                yaw: 0.,
                pitch,
                range: 5.,
                following: false,
                align: false,
                ..Orbit::default()
            };
            world.mesh(target, 500., 1, &mut mesh);
            let lens = camera.lens(mesh.anchor, [1280, 720], -10.);
            let Dip { above, below, .. } = Dip::new(&lens, &mesh, &[], &[], None, None, 0.);
            [above, below]
        };
        assert_eq!(dip(0., 0.05, 0.), [true, false]);
        assert_eq!(dip(0., 0.01, 0.), [true, true]);
        assert_eq!(dip(0., -0.05, 0.), [false, true]);
        // Looking straight down, the glass goes in before the eye.
        assert_eq!(dip(0., 0.05, 1.5), [false, true]);
        assert_eq!(dip(0., 0.1, 1.5), [true, false]);
        assert_eq!(dip(60., 0.6, 0.), [true, false]);
    }

    #[test]
    fn a_lens_that_comes_up_dries_from_the_top_and_a_pause_changes_nothing() {
        let mut port = Port::default();
        let mut now = 10.;
        let mut see = |port: &mut Port, line: f64, dt: f64| {
            now += dt;
            port.see(
                &Dip {
                    above: true,
                    below: true,
                    near: true,
                    charted: true,
                    line: Some(line),
                    level: 0.,
                },
                now,
            );
        };
        see(&mut port, -1., 0.);
        assert!(!port.is_wet());
        for i in 0..20 {
            see(&mut port, -0.1 + 0.01 * f64::from(i), 1. / 60.);
        }
        for i in 0..40 {
            see(&mut port, 0.1 - 0.005 * f64::from(i), 1. / 60.);
        }
        let ages = port.ages();
        assert!(ages.windows(2).all(|w| w[0] < w[1] + 1e-9), "{ages:?}");
        assert!(ages[ROWS - 1] > 0.5 && ages[0] < 0.1, "{ages:?}");
        see(&mut port, -0.1, 0.);
        assert_eq!(port.ages(), ages);
        see(&mut port, -1., 0.9);
        see(&mut port, -1., 0.9);
        see(&mut port, -1., 0.9);
        assert!(!port.is_wet());
        assert_eq!(port.dives, 1);
    }
}
