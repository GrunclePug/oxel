//! Mist, dust and powder snow as a medium in space. Puffs fill a grid of
//! cells that fans out from the eye. Only blocks of cells that a puff reaches
//! cost anything. Their shadow falls through a map of its own on everything.
use super::{gpu::*, meter::Meter};
use crate::camera::{FAR, Lens};
use crate::style::MINERALS;
use bytemuck::{Pod, Zeroable};
use glam::{Vec3, Vec4, Vec4Swizzles};
use oxel_ground::{Material, Medium, Particle};
use std::f32::consts::PI;
use wgpu::*;

/// How finely the haze is cut up.
#[derive(Clone, Copy)]
pub struct Detail {
    /// Side of a cell on the screen in pixels, up to 1440 lines.
    pub pixels: u32,
    /// Cells from the nearest to the farthest.
    pub deep: u32,
    /// Texels along each side of a shadow map.
    pub shade: u32,
}
pub const DETAIL: Detail = Detail {
    pixels: 10,
    deep: 128,
    shade: 128,
};
/// Cells per block, as in the shader's workgroup.
const BLOCK: [u32; 3] = [8, 8, 4];
/// Same limits as in the shader.
const NEAR_M: f32 = 0.8;
const FAR_M: f32 = 140.;
/// Reach of a puff in standard deviations.
const REACH: f32 = 3.17;
/// Shadow maps. They lie in the first cascades of the solid shadows.
const SHADES: u32 = 3;
const GROUP: u32 = 8;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Puff {
    /// Centre and standard deviation.
    place: [f32; 4],
    /// Share of light one speck sends on, and 0 dust, 1 mist, 2 snow.
    colour: [f32; 4],
    /// Extinction at the centre in 1/m, and the albedo of the ground below.
    body: [f32; 4],
    /// Way since launch.
    drift: [f32; 4],
}

const SNOW: [f32; 3] = [0.86, 0.88, 0.90];
/// Width in metres of the grains that give dry ground its colour. It gives dust
/// of 12 µm from red ground 0.83, 0.73 and 0.62. Dust from the Sahara, which
/// is less red, has 0.93, 0.83 and 0.72.
const CRUMB_M: f32 = 5e-5;

/// Share of light that a speck of this width sends on, from the albedo of the
/// ground it came from. A layer that reflects R of the light has grains that
/// send on 1 - ((1 - R) / (1 + R))² of it (Hapke 1981). The rest is absorbed
/// along the way through the grain, so a finer one loses less by the ratio of
/// their widths. Dust is therefore paler than its ground and keeps its hue.
fn speck(albedo: [f32; 3], width: f32) -> [f32; 3] {
    albedo.map(|r| {
        let lost = (1. - r) / (1. + r);
        (1. - lost * lost).powf((width / CRUMB_M).min(1.))
    })
}

fn puff(p: &Particle, lens: &Lens, lag: f64) -> Option<Puff> {
    if !p.haze || !super::bodies::finite(p) || p.scatter <= 0. || p.drop_diameter <= 0. {
        return None;
    }
    let at = p.position.relative_to(lens.anchor);
    if at.iter().any(|x| x.abs() > FAR) {
        return None;
    }
    // Everything as it was `lag` seconds before the newest tick.
    let lag = lag as f32;
    let [x, y, z]: [f32; 3] = std::array::from_fn(|k| at[k] as f32 - p.pace[k] * lag);
    let [dx, dy, dz]: [f32; 3] = std::array::from_fn(|k| p.drift[k] - p.breeze[k] * lag);
    let scatter = (p.scatter - p.widens * lag).max(0.5 * p.scatter);
    let area = 1.5 * (4. / 3. * PI * p.radius.powi(3)) / p.drop_diameter;
    let peak = area / ((2. * PI).powf(1.5) * scatter.powi(3));
    let soil = std::array::from_fn(|k| (0..4).map(|m| p.mineral_area[m] * MINERALS[m][k]).sum());
    let ([r, g, b], kind, ground) = if p.water {
        // Fine drops hold too little silt to colour them.
        ([1.; 3], 1., MINERALS[0])
    } else if p.material == Material::Snow {
        ([1.; 3], 2., SNOW)
    } else {
        (speck(soil, p.drop_diameter), 0., soil)
    };
    Some(Puff {
        place: [x, y, z, scatter],
        colour: [r, g, b, kind],
        body: [peak, ground[0], ground[1], ground[2]],
        drift: [dx, dy, dz, 0.],
    })
}

impl Puff {
    fn centre(&self) -> Vec3 {
        Vec4::from(self.place).xyz()
    }
}

/// Puffs by block of cells: where the list of each block starts, and the
/// lists one after the other.
struct Blocks {
    tiles: [u32; 3],
    starts: Vec<u32>,
    lists: Vec<u32>,
}
impl Blocks {
    fn place(tiles: [u32; 3], [x, y, z]: [u32; 3]) -> usize {
        (x + tiles[0] * (y + tiles[1] * z)) as usize
    }
    fn list(&self, id: usize) -> &[u32] {
        &self.lists[self.starts[id] as usize..self.starts[id + 1] as usize]
    }
    /// List every puff in all the blocks it reaches, however many meet in one.
    fn new(lens: &Lens, tiles: [u32; 3], puffs: &[Puff]) -> Self {
        let m = lens.view_proj;
        let rows = [m.row(0), m.row(1), m.row(3)];
        let count = tiles.iter().product::<u32>() as usize;
        // The shader spreads what is narrower than a cell over one.
        let cell = 2. / (rows[1].xyz().length() * (tiles[1] * BLOCK[1]) as f32);
        let reach = |p: &Puff| {
            let far = rows[2].xyz().dot(p.centre()) + rows[2].w;
            REACH * p.place[3].hypot(0.5 * cell * far.max(NEAR_M))
        };
        let ranges: Vec<_> = puffs
            .iter()
            .map(|p| blocks_of(&rows, tiles, p.centre(), reach(p)))
            .collect();
        let visit = |act: &mut dyn FnMut(usize, u32)| {
            for (i, range) in ranges.iter().enumerate() {
                let Some([bx, by, bz]) = range else { continue };
                for z in bz[0]..=bz[1] {
                    for y in by[0]..=by[1] {
                        let row = Self::place(tiles, [0, y, z]);
                        for x in bx[0]..=bx[1] {
                            act(row + x as usize, i as u32);
                        }
                    }
                }
            }
        };
        let mut starts = vec![0; count + 1];
        visit(&mut |id, _| starts[id + 1] += 1);
        for k in 0..count {
            starts[k + 1] += starts[k];
        }
        let mut next = starts.clone();
        let mut lists = vec![0; starts[count] as usize];
        visit(&mut |id, i| {
            lists[next[id] as usize] = i;
            next[id] += 1;
        });
        Self {
            tiles,
            starts,
            lists,
        }
    }
}

struct Grid {
    cells: [u32; 3],
    tiles: [u32; 3],
    fill: BindGroup,
    sum: BindGroup,
    light: TextureView,
}

pub struct Pipelines {
    shade: ComputePipeline,
    fill: ComputePipeline,
    sum: ComputePipeline,
    show: [RenderPipeline; 2],
}

impl Pipelines {
    pub fn new(
        device: &Device,
        module: &ShaderModule,
        [scene, behind, air]: [&BindGroupLayout; 3],
        own: &Layouts,
    ) -> Self {
        let over = BlendComponent {
            src_factor: BlendFactor::One,
            dst_factor: BlendFactor::SrcAlpha,
            operation: BlendOperation::Add,
        };
        let Layouts {
            frame,
            shade,
            fill,
            sum,
        } = own;
        Self {
            shade: compute(
                device,
                module,
                "Haze shadow",
                "haze_shade_cs",
                &[Some(frame), Some(shade)],
            ),
            fill: compute(
                device,
                module,
                "Haze cells",
                "haze_fill_cs",
                &[Some(scene), Some(fill)],
            ),
            sum: compute(
                device,
                module,
                "Haze light",
                "haze_sum_cs",
                &[Some(scene), Some(sum)],
            ),
            // In a temporal picture, alpha carries the remaining coverage
            // through the haze, including when a splash later refracts it.
            show: [
                BlendComponent::OVER,
                BlendComponent {
                    src_factor: BlendFactor::Zero,
                    ..over
                },
            ]
            .map(|alpha| {
                Pipeline {
                    label: "Haze",
                    shader: module,
                    layouts: &[Some(scene), Some(behind), Some(air)],
                    buffers: &[],
                    vertex: "full_vs",
                    fragment: Some("haze_fs"),
                    format: HDR,
                    depth: Some(CompareFunction::Always),
                    blend: Some(BlendState { color: over, alpha }),
                    cull: None,
                    samples: 1,
                }
                .create(device)
            }),
        }
    }
}

#[derive(Clone)]
pub struct Layouts {
    /// Only the frame parameters. The full scene holds the shadow itself.
    frame: BindGroupLayout,
    shade: BindGroupLayout,
    fill: BindGroupLayout,
    sum: BindGroupLayout,
}
impl Layouts {
    pub fn new(device: &Device) -> Self {
        let entry = |binding, ty| BindGroupLayoutEntry {
            binding,
            visibility: ShaderStages::COMPUTE,
            ty,
            count: None,
        };
        let buffer = |binding, ty| {
            entry(
                binding,
                BindingType::Buffer {
                    ty,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
            )
        };
        let list = |binding| buffer(binding, BufferBindingType::Storage { read_only: true });
        let image = |binding, view_dimension| {
            entry(
                binding,
                BindingType::StorageTexture {
                    access: StorageTextureAccess::WriteOnly,
                    format: TextureFormat::Rgba16Float,
                    view_dimension,
                },
            )
        };
        let (flat, deep) = (TextureViewDimension::D2Array, TextureViewDimension::D3);
        let make = |label, entries: &[BindGroupLayoutEntry]| {
            device.create_bind_group_layout(&BindGroupLayoutDescriptor {
                label: Some(label),
                entries,
            })
        };
        let grid = buffer(0, BufferBindingType::Uniform);
        Self {
            frame: make("Frame of the haze", &[grid]),
            shade: make("Haze shadow", &[grid, list(1), image(8, flat)]),
            fill: make(
                "Haze cells",
                &[grid, list(1), list(2), list(3), image(4, deep)],
            ),
            sum: make(
                "Haze light",
                &[
                    grid,
                    entry(
                        5,
                        BindingType::Texture {
                            sample_type: FLOAT,
                            view_dimension: TextureViewDimension::D3,
                            multisampled: false,
                        },
                    ),
                    image(6, deep),
                    list(7),
                ],
            ),
        }
    }
}

pub struct Haze {
    detail: Detail,
    puffs: Stream,
    tiles: Stream,
    lists: Stream,
    marks: Stream,
    shape: Buffer,
    frame: BindGroup,
    shade: TextureView,
    shaded: Option<BindGroup>,
    grid: Option<Grid>,
    empty: TextureView,
    sampler: Sampler,
    count: u32,
    blocks: u32,
}

fn volume(device: &Device, label: &str, cells: [u32; 3]) -> TextureView {
    device
        .create_texture(&TextureDescriptor {
            label: Some(label),
            size: Extent3d {
                width: cells[0],
                height: cells[1],
                depth_or_array_layers: cells[2],
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D3,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        })
        .create_view(&Default::default())
}

impl Detail {
    /// Cells for a window.
    fn cells(&self, size: [u32; 2]) -> [u32; 3] {
        let most = 1440 / self.pixels;
        let down = (size[1] / self.pixels).clamp(32, most);
        let across = (down as f32 * size[0] as f32 / size[1] as f32) as u32;
        [
            across.clamp(32, 8 * most / 3).next_multiple_of(BLOCK[0]),
            down.next_multiple_of(BLOCK[1]),
            self.deep,
        ]
    }
}

fn slice(w: f32) -> f32 {
    (w.max(1e-6) / NEAR_M).ln() / (FAR_M / NEAR_M).ln()
}

/// Range of blocks a ball touches along each axis, or None outside the view.
fn blocks_of(rows: &[Vec4; 3], tiles: [u32; 3], p: Vec3, r: f32) -> Option<[[u32; 2]; 3]> {
    let at = |v: Vec4| v.truncate().dot(p) + v.w;
    let [x, y, w] = rows.map(at);
    let near = (w - r).max(NEAR_M);
    let far = w + r;
    if far <= NEAR_M || near >= FAR_M {
        return None;
    }
    let mut out = [[0; 2]; 3];
    for (k, (v, row, flip)) in [(x, rows[0], 1.), (y, rows[1], -1.)]
        .into_iter()
        .enumerate()
    {
        let reach = r * row.truncate().length();
        // Extremes of a box around the ball at both of its depths.
        let ends = [near, far].map(|w| [(v - reach) / w, (v + reach) / w]);
        let lo = ends[0][0].min(ends[1][0]).max(-1.);
        let hi = ends[0][1].max(ends[1][1]).min(1.);
        if lo > hi {
            return None;
        }
        let edge = |v: f32| (0.5 + 0.5 * flip * v) * tiles[k] as f32;
        let (a, b) = (edge(lo).min(edge(hi)), edge(lo).max(edge(hi)));
        out[k] = [a.max(0.) as u32, (b as u32).min(tiles[k] - 1)];
    }
    let deep = |w: f32| (slice(w).clamp(0., 0.9999) * tiles[2] as f32) as u32;
    out[2] = [deep(near), deep(far)];
    Some(out)
}

impl Haze {
    /// `uniform` holds the frame parameters.
    pub fn new(device: &Device, at: &Layouts, uniform: &Buffer, detail: Detail) -> Self {
        let storage = |label| Stream::new(device, label, BufferUsages::STORAGE);
        let shade = device.create_texture(&TextureDescriptor {
            label: Some("Haze shadow"),
            size: Extent3d {
                width: detail.shade,
                height: detail.shade,
                depth_or_array_layers: SHADES,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: TextureDimension::D2,
            format: TextureFormat::Rgba16Float,
            usage: TextureUsages::STORAGE_BINDING | TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        Self {
            detail,
            puffs: storage("Puffs"),
            tiles: storage("Haze blocks"),
            lists: storage("Puffs by block"),
            marks: storage("Haze blocks in use"),
            shape: device.create_buffer(&BufferDescriptor {
                label: Some("Haze grid"),
                size: 32,
                usage: BufferUsages::UNIFORM | BufferUsages::COPY_DST,
                mapped_at_creation: false,
            }),
            frame: group(device, &at.frame, &[uniform.as_entire_binding()]),
            shade: shade.create_view(&Default::default()),
            shaded: None,
            grid: None,
            empty: volume(device, "No haze", [1, 1, 1]),
            sampler: device.create_sampler(&SamplerDescriptor {
                mag_filter: FilterMode::Linear,
                min_filter: FilterMode::Linear,
                ..Default::default()
            }),
            count: 0,
            blocks: 0,
        }
    }
    /// 0 without any haze, 1 if only its shadow can be in the picture and 2
    /// with haze in view.
    pub fn presence(&self) -> f32 {
        match (self.count, self.blocks) {
            (0, _) => 0.,
            (_, 0) => 1.,
            _ => 2.,
        }
    }
    fn visible(&self) -> bool {
        self.blocks > 0
    }
    /// Light the haze takes away, for everything the sun shines on.
    pub fn shade(&self) -> &TextureView {
        &self.shade
    }
    /// What bodies and the final haze pass sample.
    pub fn light(&self) -> (&TextureView, &Sampler) {
        let grid = self.grid.as_ref().filter(|_| self.visible());
        (grid.map_or(&self.empty, |g| &g.light), &self.sampler)
    }

    pub fn upload(
        &mut self,
        gpu: &Gpu,
        at: &Layouts,
        lens: &Lens,
        particles: &[Particle],
        lag: f64,
    ) {
        let puffs: Vec<Puff> = particles
            .iter()
            .filter(|p| p.within == Medium::Air)
            .filter_map(|p| puff(p, lens, lag))
            .collect();
        (self.count, self.blocks) = (0, 0);
        if puffs.is_empty() {
            return;
        }
        let size = self.detail.cells(lens.size);
        let tiles: [u32; 3] = std::array::from_fn(|k| size[k] / BLOCK[k]);
        let sorted = Blocks::new(lens, tiles, &puffs);
        let mut blocks = Vec::new();
        let mut marks = vec![0_u32; (sorted.starts.len() - 1).div_ceil(32)];
        for z in 0..tiles[2] {
            for y in 0..tiles[1] {
                for x in 0..tiles[0] {
                    let id = Blocks::place(sorted.tiles, [x, y, z]);
                    let held = sorted.list(id).len() as u32;
                    if held > 0 {
                        marks[id / 32] |= 1 << (id % 32);
                        blocks.push([x | y << 10 | z << 20, sorted.starts[id], held, 0]);
                    }
                }
            }
        }
        self.count = puffs.len() as u32;
        self.blocks = blocks.len() as u32;
        let shape = [
            [size[0] as f32, size[1] as f32, size[2] as f32, 0.].map(f32::to_bits),
            [tiles[0], tiles[1], tiles[2], self.count],
        ];
        gpu.queue
            .write_buffer(&self.shape, 0, bytemuck::cast_slice(&shape));
        let device = &gpu.device;
        let bind = |layout, items: &[(u32, BindingResource<'_>)]| {
            let entries: Vec<_> = items
                .iter()
                .map(|(binding, resource)| BindGroupEntry {
                    binding: *binding,
                    resource: resource.clone(),
                })
                .collect();
            device.create_bind_group(&BindGroupDescriptor {
                label: Some("Haze"),
                layout,
                entries: &entries,
            })
        };
        let bytes = bytemuck::cast_slice::<_, u8>(&puffs);
        let moved = self.puffs.reserve(device, bytes.len());
        self.puffs.write(gpu, bytes);
        if moved || self.shaded.is_none() {
            self.shaded = Some(bind(
                &at.shade,
                &[
                    (0, self.shape.as_entire_binding()),
                    (1, self.puffs.buffer.as_entire_binding()),
                    (8, BindingResource::TextureView(&self.shade)),
                ],
            ));
        }
        if self.blocks == 0 {
            // The grid may still point to puffs that have moved.
            self.grid = self.grid.take().filter(|_| !moved);
            return;
        }
        let mut stale = moved || self.grid.as_ref().is_none_or(|g| g.cells != size);
        for (stream, bytes) in [
            (&mut self.tiles, bytemuck::cast_slice::<_, u8>(&blocks)),
            (&mut self.lists, bytemuck::cast_slice(&sorted.lists)),
            (&mut self.marks, bytemuck::cast_slice(&marks)),
        ] {
            stale |= stream.reserve(device, bytes.len());
            stream.write(gpu, bytes);
        }
        if !stale {
            return;
        }
        let same = self.grid.take().filter(|g| g.cells == size);
        let filled = volume(device, "Haze cells", size);
        let light = same.map_or_else(|| volume(device, "Haze light", size), |g| g.light);
        self.grid = Some(Grid {
            cells: size,
            tiles,
            fill: bind(
                &at.fill,
                &[
                    (0, self.shape.as_entire_binding()),
                    (1, self.puffs.buffer.as_entire_binding()),
                    (2, self.tiles.buffer.as_entire_binding()),
                    (3, self.lists.buffer.as_entire_binding()),
                    (4, BindingResource::TextureView(&filled)),
                ],
            ),
            sum: bind(
                &at.sum,
                &[
                    (0, self.shape.as_entire_binding()),
                    (5, BindingResource::TextureView(&filled)),
                    (6, BindingResource::TextureView(&light)),
                    (7, self.marks.buffer.as_entire_binding()),
                ],
            ),
            light,
        });
    }

    /// Find the shadow, light the cells and add them up along each column.
    pub fn gather(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        scene: &BindGroup,
    ) {
        let Some(shaded) = self.shaded.as_ref().filter(|_| self.count > 0) else {
            return;
        };
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Haze"),
            timestamp_writes: meter.compute("Haze cells"),
        });
        pass.set_pipeline(&look.shade);
        pass.set_bind_group(0, &self.frame, &[]);
        pass.set_bind_group(1, shaded, &[]);
        let across = self.detail.shade / GROUP;
        pass.dispatch_workgroups(across, across, SHADES);
        let Some(g) = self.grid.as_ref().filter(|_| self.visible()) else {
            return;
        };
        pass.set_bind_group(0, scene, &[]);
        pass.set_pipeline(&look.fill);
        pass.set_bind_group(1, &g.fill, &[]);
        pass.dispatch_workgroups(self.blocks, 1, 1);
        pass.set_pipeline(&look.sum);
        pass.set_bind_group(1, &g.sum, &[]);
        pass.dispatch_workgroups(g.tiles[0], g.tiles[1], 1);
    }
    pub fn draw(&self, pass: &mut RenderPass<'_>, look: &Pipelines, coverage: bool) {
        if self.visible() {
            pass.set_pipeline(&look.show[usize::from(coverage)]);
            pass.draw(0..3, 0..1);
        }
    }
}

#[cfg(test)]
mod light;
#[cfg(test)]
mod steady;
#[cfg(test)]
mod tests {
    use super::*;
    use crate::camera::Orbit;
    use oxel_ground::Location;

    fn lens(range: f64) -> Lens {
        let target = Location::ZERO.translated([0., 1., 0.]);
        Orbit {
            target,
            yaw: 0.7,
            pitch: 0.2,
            range,
            following: false,
            align: false,
            ..Orbit::default()
        }
        .lens(Location::ZERO, [1600, 900], -10.)
    }

    #[test]
    fn a_puff_reaches_no_cell_it_is_not_listed_in() {
        // A missing block cuts the cloud off along a straight edge.
        for (range, at, r) in [
            (7., [0.3, 1.2, -0.4], 1.1),
            (2., [0., 1., 0.], 1.6),
            (30., [9., 2., 4.], 3.),
        ] {
            let lens = lens(range);
            let size = DETAIL.cells(lens.size);
            let tiles: [u32; 3] = std::array::from_fn(|k| size[k] / BLOCK[k]);
            let m = lens.view_proj;
            let rows = [m.row(0), m.row(1), m.row(3)];
            let centre = Vec3::from_array(at);
            let [bx, by, bz] = blocks_of(&rows, tiles, centre, r).unwrap();
            for k in 0..2000 {
                let [a, b, c] =
                    [0.618_034, 0.754_877_7, 0.569_840_3].map(|g| (k as f32 * g).fract());
                let (y, turn) = (2. * a - 1., 2. * PI * b);
                let ring = (1. - y * y).sqrt();
                let p = centre + r * c.cbrt() * Vec3::new(ring * turn.cos(), y, ring * turn.sin());
                let clip = m * p.extend(1.);
                let uv = [0.5 + 0.5 * clip.x / clip.w, 0.5 - 0.5 * clip.y / clip.w];
                let deep = slice(clip.w);
                if uv.iter().any(|v| !(0.0..1.).contains(v)) || !(0.0..1.).contains(&deep) {
                    continue;
                }
                let block = [uv[0], uv[1], deep];
                for (k, range) in [bx, by, bz].into_iter().enumerate() {
                    let at = (block[k] * tiles[k] as f32) as u32;
                    assert!(
                        (range[0]..=range[1]).contains(&at),
                        "axis {k}: {at} outside {range:?}"
                    );
                }
            }
        }
    }

    #[test]
    fn a_crowd_of_puffs_is_listed_in_full() {
        // Beyond some number in a block, all puffs in view used to be joined
        // more coarsely. A splash then changed the dust far behind it.
        let puffs: Vec<Puff> = (0..1200)
            .map(|k| {
                let at = [0.1, 0.07, 0.13].map(|g: f64| 3. * (g * f64::from(k) * 6.18).fract());
                let p = Particle {
                    position: Location::ZERO.translated([at[0], 0.5 + 0.5 * at[1], at[2]]),
                    radius: 0.01,
                    drop_diameter: 1e-5,
                    scatter: 0.4 + 0.0004 * k as f32,
                    haze: true,
                    ..Default::default()
                };
                puff(&p, &lens(7.), 0.).unwrap()
            })
            .collect();
        let lens = lens(7.);
        let size = DETAIL.cells(lens.size);
        let tiles: [u32; 3] = std::array::from_fn(|k| size[k] / BLOCK[k]);
        let blocks = Blocks::new(&lens, tiles, &puffs);
        let m = lens.view_proj;
        let rows = [m.row(0), m.row(1), m.row(3)];
        for (i, p) in puffs.iter().enumerate() {
            let Some([bx, by, bz]) = blocks_of(&rows, tiles, p.centre(), REACH * p.place[3]) else {
                continue;
            };
            for z in bz[0]..=bz[1] {
                for y in by[0]..=by[1] {
                    for x in bx[0]..=bx[1] {
                        let list = blocks.list(Blocks::place(tiles, [x, y, z]));
                        assert!(list.contains(&(i as u32)));
                    }
                }
            }
        }
    }

    #[test]
    #[ignore = "prints how long the lists take"]
    fn what_lists_cost() {
        for count in [300, 1000, 3000] {
            // A trail that leads away from the camera.
            let puffs: Vec<Puff> = (0..count)
                .map(|k| {
                    let far = 40. * f64::from(k) / f64::from(count);
                    let [x, y] = [0.618, 0.755].map(|g| (g * f64::from(k)).fract() - 0.5);
                    let wide = 0.2 + 0.05 * far;
                    let p = Particle {
                        position: Location::ZERO.translated([4. * wide * x, wide + wide * y, -far]),
                        radius: 0.01,
                        drop_diameter: 1e-5,
                        scatter: wide as f32,
                        haze: true,
                        ..Default::default()
                    };
                    puff(&p, &lens(7.), 0.).unwrap()
                })
                .collect();
            let lens = lens(7.);
            let size = DETAIL.cells([2560, 1440]);
            let tiles: [u32; 3] = std::array::from_fn(|k| size[k] / BLOCK[k]);
            let mut best = f64::INFINITY;
            let mut held = 0;
            for _ in 0..50 {
                let start = std::time::Instant::now();
                held = Blocks::new(&lens, tiles, &puffs).lists.len();
                best = best.min(start.elapsed().as_secs_f64() * 1e3);
            }
            println!("{count} puffs: {best:.3} ms, {held} entries");
        }
    }

    #[test]
    fn dust_is_paler_than_its_ground_and_keeps_its_hue() {
        let red = [0.157, 0.078, 0.036];
        for width in [6e-6, 18e-6, 60e-6] {
            let [r, g, b] = speck(red, width);
            assert!(r > 2.5 * red[0] && r < 1. && r > g && g > b, "{r} {g} {b}");
        }
        for (is, sahara) in speck(red, 12e-6).into_iter().zip([0.93, 0.83, 0.72]) {
            assert!(is < sahara && is > sahara - 0.12, "{is} against {sahara}");
        }
        assert_eq!(speck(red, 1e-3), speck(red, CRUMB_M));
    }

    #[test]
    fn dust_has_the_cross_section_of_its_specks_and_follows_the_lag() {
        let p = Particle {
            position: Location::ZERO.translated([0., 1., 0.]),
            pace: [4., 0., 0.],
            radius: 0.01,
            drop_diameter: 1e-5,
            scatter: 0.5,
            mineral_area: [0., 0., 1., 0.],
            haze: true,
            ..Default::default()
        };
        let lens = lens(7.);
        let now = puff(&p, &lens, 0.).unwrap();
        // Integral of the cloud's extinction is the area of all specks.
        let area = now.body[0] * (2. * PI * 0.25).powf(1.5);
        let specks = (0.02_f32 / 1e-5).powi(3);
        assert!((area / (specks * PI * 0.25e-10) - 1.).abs() < 1e-3);
        let then = puff(&p, &lens, 0.01).unwrap();
        assert!((now.place[0] - then.place[0] - 0.04).abs() < 1e-5);
        assert!(puff(&Particle { haze: false, ..p }, &lens, 0.).is_none());
    }
}
