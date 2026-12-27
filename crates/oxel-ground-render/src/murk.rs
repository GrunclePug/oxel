//! Air and silt in the water, as an eye below the surface or above it sees them.
//! Clouds are round and soft. What they hold is added up along each line of sight,
//! which is then lit once. Large bubbles are drawn one by one. Without any of them
//! nothing here costs anything.
use super::{depths::CHART, gpu::*, meter::Meter, targets::pass};
use crate::camera::Lens;
use bytemuck::{Pod, Zeroable};
use glam::Vec3;
use oxel_ground::{Medium, Particle};
use oxel_hydro::bubble;
use wgpu::*;

/// Bubbles of one swarm that are drawn one by one. The others are a cloud.
const APART: u32 = 24;

#[repr(C)]
#[derive(Clone, Copy, Debug, Pod, Zeroable)]
struct Cloud {
    at: [f32; 4],
    load: [f32; 4],
    bubble: [f32; 4],
    crowd: [u32; 4],
    way: [f32; 3],
}

/// Share of a bell curve below `x`, as `murk_share` in the shader.
fn below(x: f32) -> f64 {
    (0.5 + 0.5 * f64::from(x * (0.7988 + 0.03528 * x * x)).tanh()).max(1e-3)
}

/// From the farthest to the nearest, so that one sees where the nearest are.
fn clouds(lens: &Lens, particles: &[Particle], lag_s: f64, out: &mut Vec<Cloud>) {
    out.clear();
    out.extend(particles.iter().filter_map(|p| {
        let Medium::Water { over, dips } = p.within else {
            return None;
        };
        let lag = lag_s as f32;
        let at = Vec3::from(p.position.relative_to(lens.anchor).map(|v| v as f32))
            - lag * Vec3::from(p.pace);
        let sigma = (p.scatter - p.widens * lag).max(0.01);
        let volume = 4.189 * f64::from(p.radius).powi(3);
        let peak = volume / (15.75 * f64::from(sigma).powi(3));
        let d = f64::from(p.drop_diameter).max(1e-6);
        let section = (1.5 * peak / d) as f32;
        let mut cloud = Cloud {
            at: at.extend(sigma).into(),
            load: [section, 0., 0., over + lag * p.pace[1]],
            bubble: [0.; 4],
            crowd: [0, p.id, 0, 0],
            way: p.drift,
        };
        if p.water {
            #[expect(clippy::approx_constant, reason = "literal constant kept bit-exact")]
            let swarm = (volume / (0.5236 * d.powi(3))).max(1.);
            // As many as it had before some came up. The shader leaves those out.
            let whole = swarm / below((over - dips) / sigma);
            let drawn = if p.haze {
                0
            } else {
                APART.min(whole.round() as u32)
            };
            let rest = 1. - f64::from(drawn) / whole;
            cloud.load[..3].copy_from_slice(&[0., 0., section * rest.max(0.) as f32]);
            let [turns, wide] = bubble::swing(d);
            let phase =
                bubble::phase(p.id, turns, f64::from(p.age_s) - lag_s) % std::f64::consts::TAU;
            cloud.bubble = [d, bubble::flatness(d), wide, phase].map(|v| v as f32);
            (cloud.crowd[0], cloud.crowd[2]) = (drawn, dips.to_bits());
        } else {
            // Coarse grains are paler, as `GRAINS_PALE` in `pool.wgsl` has them.
            let shares =
                std::array::from_fn::<f32, 3, _>(|k| p.suspension[k] / [250e-6, 56e-6, 8e-6][k]);
            let pale: f32 = shares
                .iter()
                .zip([0.9, 0.8, 0.7])
                .map(|(s, pale)| s * pale)
                .sum();
            cloud.load[1] = pale / shares.iter().sum::<f32>().max(1e-9);
        }
        // What takes less than a hundredth of the light is not seen.
        let seen = 2.5 * sigma * (cloud.load[0] + cloud.load[2]) > 0.01 || cloud.crowd[0] > 0;
        (at.is_finite() && seen).then_some(cloud)
    }));
    let far = |c: &Cloud| Vec3::new(c.at[0], c.at[1], c.at[2]).distance_squared(lens.eye);
    out.sort_unstable_by(|a, b| far(b).total_cmp(&far(a)).then(a.crowd[1].cmp(&b.crowd[1])));
}

/// What the clouds hold on each line of sight, half as fine as the picture.
pub struct Gathered {
    views: [TextureView; 3],
    group: BindGroup,
}

pub struct Murk {
    clouds: Stream,
    ready: Vec<Cloud>,
    count: u32,
    /// Some hold bubbles that are drawn one by one.
    apart: bool,
    /// All of them from above.
    chart: TextureView,
    over: BindGroup,
}
impl Murk {
    /// The layout is the second of [`layouts`].
    pub fn new(device: &Device, layout: &BindGroupLayout) -> Self {
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        let chart = texture(device, "Clouds from above", [2 * CHART, CHART], HDR, usage)
            .create_view(&Default::default());
        Self {
            over: group(device, layout, &[BindingResource::TextureView(&chart)]),
            chart,
            clouds: Stream::new(device, "Clouds in the water", BufferUsages::VERTEX),
            ready: Vec::new(),
            count: 0,
            apart: false,
        }
    }
    pub fn upload(&mut self, gpu: &Gpu, lens: &Lens, particles: &[Particle], lag_s: f64) {
        clouds(lens, particles, lag_s, &mut self.ready);
        self.count = self.ready.len() as u32;
        self.apart = self.ready.iter().any(|c| c.crowd[0] > 0);
        self.clouds.write(gpu, bytemuck::cast_slice(&self.ready));
    }
    /// A picture of the clouds, half as fine as the others. They are soft.
    pub fn picture(device: &Device, size: [u32; 2]) -> TextureView {
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        texture(
            device,
            "Clouds in the water",
            size.map(|v| v.div_ceil(2)),
            HDR,
            usage,
        )
        .create_view(&Default::default())
    }
    pub fn gathered(&self, device: &Device, layout: &BindGroupLayout, size: [u32; 2]) -> Gathered {
        let views = [(); 3].map(|()| Self::picture(device, size));
        let group = group(
            device,
            layout,
            &views.each_ref().map(BindingResource::TextureView),
        );
        Gathered { group, views }
    }
    pub fn clear(&mut self) {
        self.count = 0;
        self.apart = false;
    }
    pub fn is_empty(&self) -> bool {
        self.count == 0
    }
    /// How dense the clouds lie from above, for the light below them.
    pub fn survey(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        lit: &BindGroup,
    ) {
        let mut p = pass(
            cmd,
            meter,
            "Clouds from above",
            Some(&self.chart),
            None,
            true,
        );
        p.set_bind_group(0, lit, &[]);
        if !self.is_empty() {
            p.set_vertex_buffer(0, self.clouds.buffer.slice(..));
            p.set_pipeline(&look.chart);
            p.draw(0..12, 0..self.count);
        }
    }
    /// Draw the clouds into a `picture` of their own. `behind` is the picture of what
    /// stands in the water, with its depth.
    pub fn paint(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Look,
        [lit, behind]: [&BindGroup; 2],
        gathered: &Gathered,
        picture: &TextureView,
    ) {
        let targets = gathered.views.each_ref().map(|view| {
            Some(RenderPassColorAttachment {
                view,
                depth_slice: None,
                resolve_target: None,
                ops: Operations {
                    load: LoadOp::Clear(Color::TRANSPARENT),
                    store: StoreOp::Store,
                },
            })
        });
        let mut p = cmd.begin_render_pass(&RenderPassDescriptor {
            label: Some("Clouds in the water"),
            color_attachments: &targets,
            timestamp_writes: meter.pass("Clouds in the water"),
            ..Default::default()
        });
        p.set_bind_group(0, lit, &[]);
        p.set_bind_group(1, behind, &[]);
        p.set_bind_group(2, &self.over, &[]);
        if let Some(pool) = &look.pool {
            p.set_pipeline(pool);
            p.draw(0..3, 0..1);
        }
        if !self.is_empty() {
            p.set_vertex_buffer(0, self.clouds.buffer.slice(..));
            p.set_pipeline(&look.gather);
            p.draw(0..look.corners, 0..self.count);
        }
        drop(p);
        let mut p = pass(cmd, meter, "Light on them", Some(picture), None, true);
        p.set_bind_group(0, lit, &[]);
        p.set_bind_group(1, &gathered.group, &[]);
        p.set_pipeline(&look.light);
        p.draw(0..3, 0..1);
        if let Some(shafts) = &look.shafts {
            p.set_bind_group(1, behind, &[]);
            p.set_pipeline(shafts);
            p.draw(0..3, 0..1);
        }
    }
    /// Lay the picture from below over the finer one. The group is that with the clouds.
    pub fn lay(&self, p: &mut RenderPass<'_>, look: &Pipelines, clouds: &BindGroup) {
        p.set_bind_group(1, clouds, &[]);
        p.set_pipeline(&look.lay);
        p.draw(0..3, 0..1);
    }
    /// Those bubbles that are drawn one by one. Groups 0 and 1 are set: the light, and
    /// the picture behind with its depth.
    pub fn bubbles(&self, p: &mut RenderPass<'_>, look: &Look) {
        if self.apart {
            p.set_vertex_buffer(0, self.clouds.buffer.slice(..));
            p.set_pipeline(&look.bubbles);
            p.draw(0..6 * APART, 0..self.count);
        }
    }
}

/// For an eye in the water or for one above it.
pub struct Look {
    /// What the pool itself holds, for an eye in it.
    pool: Option<RenderPipeline>,
    gather: RenderPipeline,
    /// An eye in the water sees each cloud and its mirror image in the surface.
    corners: u32,
    light: RenderPipeline,
    /// Sunlight in clear water, for an eye in it.
    shafts: Option<RenderPipeline>,
    bubbles: RenderPipeline,
}
pub struct Pipelines {
    pub below: Look,
    pub above: Look,
    lay: RenderPipeline,
    chart: RenderPipeline,
}
/// What the light on the clouds is made from: the three pictures that gather them, and all
/// clouds from above.
pub fn layouts(device: &Device) -> [BindGroupLayout; 2] {
    let make = |entries: &[BindGroupLayoutEntry]| {
        device.create_bind_group_layout(&BindGroupLayoutDescriptor {
            label: Some("Clouds in the water"),
            entries,
        })
    };
    let entry = |i| texture_entry(i, FLOAT, TextureViewDimension::D2);
    let over = BindGroupLayoutEntry {
        visibility: ShaderStages::VERTEX_FRAGMENT,
        ..entry(0)
    };
    [make(&[entry(0), entry(1), entry(2)]), make(&[over])]
}
impl Pipelines {
    /// The layouts are those of the light, of the picture behind and [`layouts`].
    pub fn new(
        device: &Device,
        module: &ShaderModule,
        [lit, behind, gathered, over_all]: [&BindGroupLayout; 4],
    ) -> Self {
        let blend = |src_factor, dst_factor| BlendComponent {
            src_factor,
            dst_factor,
            operation: BlendOperation::Add,
        };
        let buffers = [Some(VertexBufferLayout {
            array_stride: size_of::<Cloud>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Float32x4, 1=>Float32x4, 2=>Float32x4, 3=>Uint32x4, 4=>Float32x3],
        })];
        let over = blend(BlendFactor::One, BlendFactor::OneMinusSrcAlpha);
        let sum = blend(BlendFactor::One, BlendFactor::One);
        // The last channel keeps what they let through, for `water_clouds` and for
        // `behind_shows`. A cloud ends in front of things by itself, softly.
        let left = blend(BlendFactor::Zero, BlendFactor::OneMinusSrcAlpha);
        // Clouds in front dim what is added, and what they let through stays.
        let between = blend(BlendFactor::OneMinusDstAlpha, BlendFactor::One);
        let keep = blend(BlendFactor::Zero, BlendFactor::One);
        let make = |vertex: &str,
                    fragment: &str,
                    layouts: &[&BindGroupLayout],
                    depth,
                    targets: &[Option<BlendState>]| {
            let layouts: Vec<_> = layouts.iter().copied().map(Some).collect();
            let whole = vertex == "full_vs";
            Pipeline {
                label: "Clouds and bubbles in the water",
                shader: module,
                layouts: &layouts,
                buffers: if whole { &[] } else { &buffers },
                vertex,
                fragment: Some(fragment),
                format: HDR,
                depth,
                blend: targets[0],
                cull: None,
                samples: 1,
            }
            .create_for(
                device,
                &targets
                    .iter()
                    .map(|&blend| (HDR, blend))
                    .collect::<Vec<_>>(),
            )
        };
        let mix = |color, alpha| Some(BlendState { color, alpha });
        let look = |[gather, gathers, light, bubble]: [&str; 4], corners, depth| Look {
            pool: (corners > 6).then(|| {
                make(
                    "full_vs",
                    "murk_pool_fs",
                    &[lit, behind, over_all],
                    None,
                    &[mix(sum, sum), mix(over, over), mix(sum, sum)],
                )
            }),
            corners,
            gather: make(
                gather,
                gathers,
                &[lit, behind, over_all],
                None,
                &[mix(sum, sum), mix(over, over), mix(sum, sum)],
            ),
            light: make("full_vs", light, &[lit, gathered], None, &[None]),
            shafts: (corners > 6).then(|| {
                make(
                    "full_vs",
                    "murk_shafts_fs",
                    &[lit, behind],
                    None,
                    &[mix(between, keep)],
                )
            }),
            bubbles: make(
                bubble,
                "bubble_fs",
                &[lit, behind],
                depth,
                &[mix(over, left)],
            ),
        };
        Self {
            below: look(
                [
                    "murk_below_vs",
                    "murk_below_fs",
                    "murk_lit_below_fs",
                    "bubble_below_vs",
                ],
                12,
                Some(CompareFunction::Greater),
            ),
            above: look(
                [
                    "murk_above_vs",
                    "murk_above_fs",
                    "murk_lit_above_fs",
                    "bubble_above_vs",
                ],
                6,
                None,
            ),
            lay: make(
                "full_vs",
                "murk_lay_fs",
                &[lit, behind],
                Some(CompareFunction::Always),
                &[mix(over, left)],
            ),
            chart: make(
                "murk_chart_vs",
                "murk_chart_fs",
                &[lit],
                None,
                &[mix(sum, sum)],
            ),
        }
    }
}
