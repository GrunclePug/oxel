//! Everything solid in the air: stones, clods, crumbs and lumps of snow. The
//! simulation hands over parcels. The GPU gives each parcel its single bodies,
//! which keep their place, size and tumble from launch to landing. Water is in
//! `thrown`.
use super::{
    gpu::*,
    meter::Meter,
    rays::{Caster, Casters, Corners},
    shade::{Lump, Shade},
};
use crate::camera::{FAR, Lens, NEAR};
use bytemuck::{Pod, Zeroable};
use glam::{Affine3A, Quat, Vec3};
use oxel_ground::{Location, Material, Medium, Particle};
use std::{collections::HashMap, f32::consts::PI};
use wgpu::*;

/// Bodies per instance, as in the shader.
const CROWD: u32 = 32;
const ROUGH: u32 = 60;
const FINE: u32 = 240;
/// Most bodies one parcel shows, and all of them together. What is left out
/// is spread over the drawn ones, which then stand for several.
const PER_PARCEL: f32 = 4096.;
const BUDGET: f32 = 1_100_000.;
/// Crumbs with this radius on screen, in pixels, get a shape of their own.
/// Smaller ones are drawn as lit balls, which one can tell from stones above
/// three pixels across.
const SHAPED: f32 = 1.2;
/// Crumbs of this radius are all drawn, one by one.
const SINGLE: f32 = 0.9;
/// Share of a cloud around the eye that is in the picture.
const AROUND: f32 = 0.08;
/// Shadow maps fine enough to resolve a crumb.
const SHADOWED: usize = 2;
/// A drawn crumb hides at most this share of one pixel before another is
/// drawn beside it, so that a cloud of tiny ones stays smooth.
const GRAIN: f32 = 0.35;

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Parcel {
    place: [f32; 4],
    strip: [f32; 4],
    arc: [f32; 4],
    fan: [f32; 4],
    velocity: [f32; 4],
    drift: [f32; 4],
    rotation: [f32; 4],
    medium: [f32; 4],
    lit: [f32; 4],
    tag: [u32; 4],
}

#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Cluster {
    parcel: u32,
    first: u32,
}

pub(super) fn finite(p: &Particle) -> bool {
    let sizes = [
        p.radius,
        p.solid_radius,
        p.solid_count,
        p.drop_diameter,
        p.scatter,
        p.age_s,
        p.air,
        p.joined,
    ];
    sizes
        .iter()
        .chain(&p.mineral_area)
        .chain(&p.suspension)
        .all(|x| x.is_finite() && *x >= 0.)
        && (p.solid_count == 0. || p.solid_radius > 0.)
        && [p.moisture, p.parts]
            .iter()
            .chain(p.seam.weave.as_flattened())
            .all(|x| x.is_finite())
        && p.strip
            .iter()
            .chain(&p.arc)
            .chain(&p.fan)
            .chain(&p.drift)
            .chain(&p.pace)
            .all(|x| x.is_finite())
        && p.position
            .local
            .iter()
            .chain(&p.velocity)
            .chain(&p.angular_velocity)
            .chain(&p.orientation)
            .all(|x| x.is_finite())
}

fn upright(q: Quat) -> Quat {
    if q.length_squared() > 1e-10 {
        q.normalize()
    } else {
        Quat::IDENTITY
    }
}

/// A whole number near `n` that averages to it over many parcels. The same
/// parcel gets the same one in every frame.
pub(super) fn whole(n: f32, id: u32) -> f32 {
    let dice = (id.wrapping_mul(0x9e37_79b9) >> 8) as f32 / (1 << 24) as f32;
    (n + dice).floor()
}

/// Diameter in metres and number of the real bodies in a parcel. One that
/// weighs a tenth of a body shows it once in ten times.
fn bodies(p: &Particle) -> Option<(f32, f32)> {
    let (d, n) = (2. * p.solid_radius, whole(p.solid_count, p.id));
    (d > 0. && n >= 1.).then_some((d, n))
}

pub(super) struct View {
    /// Rows of the projection that measure x, y and depth, and the length of
    /// their directions.
    rows: [(glam::Vec4, f32); 3],
    /// Pixels across which one metre shows in a distance of one metre.
    pub focal: f32,
    pub lag: f64,
}
impl View {
    pub fn new(lens: &Lens, lag: f64) -> Self {
        let m = lens.view_proj;
        let w = m.row(3);
        let rows = [m.row(0), m.row(1), w].map(|r| (r, r.truncate().length()));
        Self {
            focal: rows[1].1 * lens.size[1] as f32 * 0.5,
            rows,
            lag,
        }
    }
    /// Distance along the view of a ball, unless the picture misses it.
    pub fn depth(&self, p: Vec3, reach: f32) -> Option<f32> {
        let [x, y, w] = self.rows;
        let at = |r: glam::Vec4| r.truncate().dot(p) + r.w;
        let depth = at(w.0);
        let seen = depth + reach > NEAR as f32
            && [x, y]
                .iter()
                .all(|(r, n)| at(*r).abs() < depth + reach * (n + 1.));
        seen.then_some(depth)
    }
}

impl Seen {
    fn lump(&self) -> Lump {
        let p = &self.parcel;
        let [at, strip, arc, fan] =
            [p.place, p.strip, p.arc, p.fan].map(|v| Vec3::new(v[0], v[1], v[2]));
        let d = p.place[3];
        Lump::new(at, [strip, arc, fan], self.real * PI * 0.25 * d * d)
    }
}
/// Parcel, pixels from centre to edge of one body, bodies shown, bodies each
/// stands for.
struct Seen {
    parcel: Parcel,
    /// Size of the space the bodies fill, in metres.
    spread: f32,
    depth: f32,
    radius_px: f32,
    shown: f32,
    real: f32,
    /// Root of the layers of bodies in the thinnest tile it touches.
    crowd: f32,
}

fn project(view: &View, lens: &Lens, p: &Particle) -> Option<Seen> {
    if p.haze || p.water || p.within != Medium::Air || !finite(p) {
        return None;
    }
    let (d, real) = bodies(p)?;
    let at = p.position.relative_to(lens.anchor);
    if at.iter().any(|x| x.abs() > FAR) {
        return None;
    }
    // Everything is drawn where it was `lag` seconds before the newest tick.
    let place: [f32; 3] = std::array::from_fn(|k| (at[k] - f64::from(p.pace[k]) * view.lag) as f32);
    let alone = p.solid_count <= 1.;
    let [strip, arc, fan, drift] = [p.strip, p.arc, p.fan, p.drift].map(Vec3::from_array);
    let reach = 0.5 * (strip.length() + arc.length() + fan.length())
        + 3. * p.scatter
        + 2. * d
        + if alone { 0. } else { 0.8 * drift.length() };
    let depth = view.depth(place.into(), reach)?;
    // How far a typical body is, also in a cloud that surrounds the eye.
    let near = depth.hypot(0.3 * reach).max(NEAR as f32);
    let radius_px = 0.5 * d * view.focal / near;
    let shown = if alone {
        1.
    } else if radius_px > SINGLE {
        real.min(PER_PARCEL)
    } else {
        let cover = real * PI * radius_px * radius_px;
        (cover / GRAIN).max(real.min(6.)).min(real).min(PER_PARCEL)
    };
    // The bodies of a crowd tumble by themselves.
    let pose = if alone {
        let spin = Vec3::from(p.angular_velocity.map(|v| v as f32));
        let turned = Quat::from_scaled_axis(-spin * view.lag as f32);
        upright(turned * Quat::from_array(p.orientation.map(|v| v as f32)))
    } else {
        Quat::IDENTITY
    };
    let kind = if p.material == Material::Snow { 2 } else { 1 };
    let with = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    Some(Seen {
        spread: 0.6 * reach,
        depth,
        radius_px,
        shown,
        real,
        crowd: 0.,
        parcel: Parcel {
            place: with(place, d),
            strip: with(p.strip, p.scatter),
            arc: with(p.arc, (p.age_s - view.lag as f32).max(0.)),
            fan: with(p.fan, p.moisture),
            velocity: with(p.velocity.map(|v| v as f32), 1.),
            drift: with(p.drift, 0.),
            rotation: pose.to_array(),
            medium: p.mineral_area,
            lit: [0., 0., 0., 1.],
            tag: [p.id, 0, kind, u32::from(alone)],
        },
    })
}

/// Where a parcel lies in the picture.
pub(super) struct Reach {
    /// Middle and half the width in pixels.
    mid: [f32; 2],
    half: f32,
    /// Optical depth of its bodies over its own part of the picture.
    thick: f32,
    /// Share of it inside the picture.
    within: f32,
}
impl Reach {
    /// Of bodies that cover `area` pixels, `depth` metres ahead of the eye and
    /// `spread` metres around `p`. None around the eye.
    pub fn new(
        view: &View,
        [w, h]: [f32; 2],
        p: Vec3,
        depth: f32,
        spread: f32,
        area: f32,
    ) -> Option<Self> {
        if depth <= 0.2 {
            return None;
        }
        let at = |k: usize| (view.rows[k].0.truncate().dot(p) + view.rows[k].0.w) / depth;
        let mid = [(0.5 + 0.5 * at(0)) * w, (0.5 - 0.5 * at(1)) * h];
        let half = (spread * view.focal / depth).max(0.5);
        let inside =
            |c: f32, edge: f32| ((c + half).min(edge) - (c - half).max(0.)).max(0.) / (2. * half);
        Some(Self {
            mid,
            half,
            thick: area / (4. * half * half),
            within: inside(mid[0], w) * inside(mid[1], h),
        })
    }
    /// Share of its bodies that are in the picture and not behind others of them.
    pub fn seen(&self) -> f32 {
        self.within
            * if self.thick > 1e-3 {
                (1. - (-self.thick).exp()) / self.thick
            } else {
                1.
            }
    }
}

/// Optical depth of the bodies over the picture, in square tiles.
pub(super) struct Tiles {
    /// Side of one in pixels.
    tile: f32,
    across: usize,
    down: usize,
    depth: Vec<f32>,
}
impl Tiles {
    /// One row and column more than the picture needs, for `Cover::add`.
    pub fn new(size: [f32; 2], rows: f32) -> Self {
        let mut out = Self {
            tile: 1.,
            across: 0,
            down: 0,
            depth: Vec::new(),
        };
        out.clear(size, rows);
        out
    }
    /// Start again for a picture of this size, in the same memory.
    pub fn clear(&mut self, [w, h]: [f32; 2], rows: f32) {
        self.tile = h / rows;
        [self.across, self.down] = [w, h].map(|v| (v / self.tile) as usize + 2);
        self.depth.clear();
        self.depth.resize(self.across * self.down, 0.);
    }
    /// Along both axes the first tile a parcel touches and the one after the last.
    fn range(&self, r: &Reach) -> [std::ops::Range<usize>; 2] {
        [0, 1].map(|k| {
            let most = ([self.across, self.down][k] - 1) as f32;
            let [a, b] = [-r.half, r.half].map(|c| ((r.mid[k] + c) / self.tile).clamp(0., most));
            a as usize..b.ceil() as usize
        })
    }
    /// The least depth over the tiles a parcel touches, before it adds its own.
    pub fn pass(&mut self, r: &Reach) -> f32 {
        let depth = self.hides(r);
        let [x, y] = self.range(r);
        let mut least = f32::INFINITY;
        for j in y {
            let row = j * self.across;
            for near in &mut self.depth[row + x.start..row + x.end] {
                least = least.min(*near);
                *near += depth;
            }
        }
        least
    }
    /// What a parcel adds to every tile it touches. One narrower than a tile hides
    /// only its own part of it, however dense it is.
    fn hides(&self, r: &Reach) -> f32 {
        let part = (4. * r.half * r.half / (self.tile * self.tile)).min(1.);
        -(1. - part * (1. - (-r.thick).exp())).max(1e-9).ln()
    }
}

/// How much the bodies hide of each part of the picture.
struct Cover {
    /// Of all parcels, once `finish` has run.
    all: Tiles,
    /// Of those nearer than the next one. Every parcel looks at each tile it
    /// touches here, so they are coarser.
    near: Tiles,
    size: [f32; 2],
}
impl Cover {
    const ROWS: [f32; 2] = [30., 20.];
    fn new(lens: &Lens) -> Self {
        let size = lens.size.map(|v| v as f32);
        let [all, near] = Self::ROWS.map(|rows| Tiles::new(size, rows));
        Self { all, near, size }
    }
    fn reach(&self, view: &View, s: &Seen) -> Option<Reach> {
        let [x, y, z, _] = s.parcel.place;
        let area = s.real * PI * s.radius_px * s.radius_px;
        Reach::new(view, self.size, Vec3::new(x, y, z), s.depth, s.spread, area)
    }
    /// Only the corners of what it covers, which `finish` sums up.
    fn add(&mut self, r: &Reach) {
        let depth = self.all.hides(r);
        let [x, y] = self.all.range(r);
        for (j, sign) in [(y.start, depth), (y.end, -depth)] {
            self.all.depth[j * self.all.across + x.start] += sign;
            self.all.depth[j * self.all.across + x.end] -= sign;
        }
    }
    fn finish(&mut self) {
        let Tiles { across, depth, .. } = &mut self.all;
        for row in depth.chunks_mut(*across) {
            let mut sum = 0.;
            for d in row {
                sum += *d;
                *d = sum;
            }
        }
        for k in *across..depth.len() {
            depth[k] += depth[k - *across];
        }
    }
    /// Root of the layers of bodies in the tile around a pixel.
    fn layers(&self, at: [f32; 2]) -> f32 {
        let t = &self.all;
        // The last row and column are no part of the picture.
        let [i, j] = [(at[0], t.across), (at[1], t.down)]
            .map(|(c, n)| (c / t.tile).clamp(0., n as f32 - 2.) as usize);
        t.depth[j * t.across + i].max(0.).sqrt()
    }
    /// Leave out bodies that nobody would miss. Call with nearer parcels
    /// first, after `add` for all of them.
    fn thin(&mut self, r: Option<&Reach>, s: &mut Seen) {
        // One that fills a pixel cannot stand for others.
        let fine = s.radius_px <= SINGLE;
        if fine {
            // Bodies beside the picture are wasted. Out of a fixed number,
            // this split gives the least grain.
            let within = r.map_or(0., |r| r.within);
            s.shown *= within.clamp(AROUND, 1.).sqrt();
        }
        let Some(r) = r else {
            return;
        };
        let least = self.near.pass(r);
        // Behind three layers a twentieth still shows. What is hidden is gone,
        // the rest does not stand for it.
        if least > 3. {
            let seen = (3. - least).exp().max(0.02);
            s.shown *= seen;
            s.real *= seen;
        }
        if !fine {
            return;
        }
        // Where it is thinnest shows how few it may be drawn with.
        let [x, y] = r.mid;
        let ends = [
            [x - r.half, y],
            [x + r.half, y],
            [x, y - r.half],
            [x, y + r.half],
        ];
        s.crowd = ends
            .into_iter()
            .fold(self.layers(r.mid), |least, at| least.min(self.layers(at)));
    }
}

/// Bring the bodies of all parcels down to `most`. Among many layers nobody
/// sees that a drawn one stands for several, at the thin edge of a cloud it
/// would look like a flake.
fn ration(seen: &mut [Seen], most: f32) {
    let left = |s: &Seen, by: f32| s.shown / (1. + by * s.crowd);
    let total = |by: f32| seen.iter().map(|s| left(s, by)).sum::<f32>();
    if total(0.) <= most {
        return;
    }
    let [mut few, mut many] = [0., 64.];
    for _ in 0..12 {
        let mid = 0.5 * (few + many);
        *(if total(mid) > most {
            &mut few
        } else {
            &mut many
        }) = mid;
    }
    let rest = (most / total(many)).min(1.);
    for s in seen {
        s.shown = left(s, many) * rest;
    }
}

/// A subdivided icosahedron after the plain one.
fn shapes() -> Vec<[f32; 4]> {
    let t = (1. + 5_f32.sqrt()) * 0.5;
    #[rustfmt::skip]
    let v = [[-1.,t,0.],[1.,t,0.],[-1.,-t,0.],[1.,-t,0.],[0.,-1.,t],[0.,1.,t],
             [0.,-1.,-t],[0.,1.,-t],[t,0.,-1.],[t,0.,1.],[-t,0.,-1.],[-t,0.,1.]]
        .map(|p| Vec3::from_array(p).normalize());
    #[rustfmt::skip]
    let faces = [[0,11,5],[0,5,1],[0,1,7],[0,7,10],[0,10,11],[1,5,9],[5,11,4],[11,10,2],
                 [10,7,6],[7,1,8],[3,9,4],[3,4,2],[3,2,6],[3,6,8],[3,8,9],[4,9,5],
                 [2,4,11],[6,2,10],[8,6,7],[9,8,1]].map(|f: [usize; 3]| f.map(|i| v[i]));
    let mut out: Vec<Vec3> = faces.into_iter().flatten().collect();
    for [a, b, c] in faces {
        let [ab, bc, ca] = [a + b, b + c, c + a].map(Vec3::normalize);
        out.extend(
            [[a, ab, ca], [ab, b, bc], [ca, bc, c], [ab, bc, ca]]
                .into_iter()
                .flatten(),
        );
    }
    out.into_iter().map(|p| p.extend(0.).to_array()).collect()
}

/// Bind group 2 of every pass that draws bodies or the haze around them.
pub fn layout(device: &Device) -> BindGroupLayout {
    let storage = |binding| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::VERTEX | ShaderStages::COMPUTE,
        ty: BindingType::Buffer {
            ty: BufferBindingType::Storage { read_only: true },
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    let shared = |entry| BindGroupLayoutEntry {
        visibility: ShaderStages::VERTEX_FRAGMENT,
        ..entry
    };
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Airborne matter"),
        entries: &[
            storage(0),
            storage(1),
            shared(texture_entry(2, FLOAT, TextureViewDimension::D3)),
            shared(sampler_entry(3, SamplerBindingType::Filtering)),
            storage(4),
            storage(5),
            storage(6),
            storage(7),
        ],
    })
}

/// Clusters, places for their corners and [`Portion`]s, for the pass that shapes them for rays.
pub fn shaped_layout(device: &Device) -> BindGroupLayout {
    let entry = |binding, ty| BindGroupLayoutEntry {
        binding,
        visibility: ShaderStages::COMPUTE,
        ty: BindingType::Buffer {
            ty,
            has_dynamic_offset: false,
            min_binding_size: None,
        },
        count: None,
    };
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Bodies for rays"),
        entries: &[
            entry(1, BufferBindingType::Storage { read_only: true }),
            entry(2, BufferBindingType::Storage { read_only: false }),
            entry(3, BufferBindingType::Uniform),
        ],
    })
}
/// Corners at most that rays find of all bodies in the air, a third of it triangles.
const TRACED: u32 = 3 << 17;
/// Which clusters of a kind are shaped for rays: the first, their count, corners of each and
/// where its first one goes.
type Portion = [u32; 4];

/// The parcels again, for the pass that finds how much sky each one sees.
pub fn dark_layout(device: &Device) -> BindGroupLayout {
    device.create_bind_group_layout(&BindGroupLayoutDescriptor {
        label: Some("Unlit parcels"),
        entries: &[BindGroupLayoutEntry {
            binding: 0,
            visibility: ShaderStages::COMPUTE,
            ty: BindingType::Buffer {
                ty: BufferBindingType::Storage { read_only: false },
                has_dynamic_offset: false,
                min_binding_size: None,
            },
            count: None,
        }],
    })
}

pub struct Pipelines {
    sky: ComputePipeline,
    crumbs: RenderPipeline,
    crumbs_gbuf: RenderPipeline,
    shadow: RenderPipeline,
    grains: RenderPipeline,
    motion: RenderPipeline,
    places: Option<(ComputePipeline, BindGroupLayout)>,
}

impl Pipelines {
    pub fn new(
        device: &Device,
        module: &ShaderModule,
        [scene, cascade, behind, air, dark]: [&BindGroupLayout; 5],
        rays: bool,
    ) -> Self {
        let buffers = [Some(VertexBufferLayout {
            array_stride: size_of::<Cluster>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Uint32x2],
        })];
        let spec = Pipeline {
            label: "Crumbs",
            shader: module,
            layouts: &[Some(scene), Some(behind), Some(air)],
            buffers: &buffers,
            vertex: "crumb_vs",
            fragment: Some("crumb_fs"),
            format: HDR,
            depth: Some(CompareFunction::GreaterEqual),
            blend: None,
            cull: Some(Face::Back),
            samples: SAMPLES,
        };
        let sky = compute(
            device,
            module,
            "Sky over parcels",
            "body_sky_cs",
            &[Some(scene), Some(dark)],
        );
        let places = rays.then(|| {
            let shaped = shaped_layout(device);
            let pipeline = compute(
                device,
                module,
                "Bodies for rays",
                "crumb_places_cs",
                &[None, Some(&shaped), Some(air)],
            );
            (pipeline, shaped)
        });
        Self {
            sky,
            places,
            crumbs: Pipeline {
                layouts: &[Some(scene), None, Some(air)],
                ..spec
            }
            .create(device),
            crumbs_gbuf: Pipeline {
                label: "Crumbs (G-buffer)",
                layouts: &[Some(scene), None, Some(air)],
                vertex: "crumb_gbuf_vs",
                fragment: Some("crumb_gbuf_fs"),
                samples: 1,
                ..spec
            }
            .create_for(
                device,
                &[
                    (HDR, None),
                    (MOTION, None),
                    (GBUFFER, None),
                    (GBUFFER, None),
                    (MIRROR, None),
                ],
            ),
            shadow: Pipeline {
                label: "Crumb shadows",
                layouts: &[Some(cascade), None, Some(air)],
                vertex: "crumb_shadow",
                fragment: None,
                depth: Some(CompareFunction::LessEqual),
                cull: None,
                samples: 1,
                ..spec
            }
            .create(device),
            motion: Pipeline {
                label: "Grain motion",
                vertex: "grain_motion_vs",
                fragment: Some("grain_motion_fs"),
                format: MOTION,
                cull: None,
                samples: 1,
                ..spec
            }
            .create(device),
            grains: Pipeline {
                label: "Fine crumbs",
                vertex: "grain_vs",
                fragment: Some("grain_fs"),
                depth: Some(CompareFunction::Greater),
                blend: Some(BlendState::ALPHA_BLENDING),
                cull: None,
                samples: 1,
                ..spec
            }
            .create(device),
        }
    }
}

pub struct Bodies {
    shapes: Buffer,
    parcels: Stream,
    prev_parcels: Stream,
    clusters: Stream,
    /// `Cover::all` for the shader, after its size.
    layers: Stream,
    seen: Vec<Seen>,
    prev: HashMap<u32, (Location, Parcel, usize)>,
    next: HashMap<u32, (Location, Parcel, usize)>,
    shade: Shade,
    /// Instances of single pieces, of crumbs with a shape and of those without
    /// one, which follow each other in one buffer.
    counts: [u32; 3],
    /// What rays find of them, and room for its corners.
    caster: Option<Caster>,
}

impl Bodies {
    pub fn new(device: &Device) -> Self {
        Self {
            shapes: util::DeviceExt::create_buffer_init(
                device,
                &util::BufferInitDescriptor {
                    label: Some("Crumb shapes"),
                    usage: BufferUsages::STORAGE,
                    contents: bytemuck::cast_slice(&shapes()),
                },
            ),
            parcels: Stream::new(device, "Airborne parcels", BufferUsages::STORAGE),
            prev_parcels: Stream::new(device, "Previous airborne parcels", BufferUsages::STORAGE),
            clusters: Stream::new(
                device,
                "Airborne bodies",
                BufferUsages::VERTEX | BufferUsages::STORAGE,
            ),
            layers: Stream::new(device, "Layers of bodies", BufferUsages::STORAGE),
            seen: Vec::new(),
            next: HashMap::new(),
            prev: HashMap::new(),
            shade: Shade::new(),
            counts: [0; 3],
            caster: None,
        }
    }
    pub fn reset(&mut self) {
        self.prev.clear();
    }
    pub fn forget_rays(&mut self) {
        self.caster = None;
    }
    pub fn buffers(&self) -> [&Buffer; 4] {
        [
            &self.parcels.buffer,
            &self.shapes,
            &self.layers.buffer,
            &self.prev_parcels.buffer,
        ]
    }
    pub fn finish_picture(&mut self) {
        std::mem::swap(&mut self.prev, &mut self.next);
    }
    /// Choose what this view shows of every parcel.
    pub fn upload(
        &mut self,
        gpu: &Gpu,
        lens: &Lens,
        sun: Vec3,
        particles: &[Particle],
        lag: f64,
        wants_targets: bool,
    ) {
        let view = View::new(lens, lag);
        self.seen.clear();
        self.seen
            .extend(particles.iter().filter_map(|p| project(&view, lens, p)));
        // Far ones first, so that nearer ones cover them.
        let mut order: Vec<(f32, u32)> = self
            .seen
            .iter()
            .enumerate()
            .map(|(i, s)| (s.depth, i as u32))
            .collect();
        order.sort_unstable_by(|a, b| b.0.total_cmp(&a.0).then(a.1.cmp(&b.1)));
        self.shade.fill(lens, sun, self.seen.iter().map(Seen::lump));
        let mut cover = Cover::new(lens);
        let reach: Vec<_> = self.seen.iter().map(|s| cover.reach(&view, s)).collect();
        reach.iter().flatten().for_each(|r| cover.add(r));
        cover.finish();
        let Tiles {
            tile,
            across,
            down,
            depth,
        } = &cover.all;
        let mut layers = vec![*across as f32, *down as f32, *tile, 0.];
        layers.extend(depth);
        self.layers.write(gpu, bytemuck::cast_slice(&layers));
        for &(_, i) in order.iter().rev() {
            let s = &mut self.seen[i as usize];
            s.parcel.lit = self.shade.around(&s.lump());
            cover.thin(reach[i as usize].as_ref(), s);
        }
        ration(&mut self.seen, BUDGET);
        let mut clusters: [Vec<Cluster>; 3] = Default::default();
        let mut parcels = Vec::with_capacity(self.seen.len());
        let mut prev_out = if wants_targets {
            Vec::with_capacity(self.seen.len())
        } else {
            Vec::new()
        };
        self.next.clear();
        for (i, &(_, at)) in order.iter().enumerate() {
            let s = &self.seen[at as usize];
            let mut parcel = s.parcel;
            let alone = parcel.tag[3] == 1;
            let shown = if alone { 1. } else { s.shown.ceil() };
            parcel.tag[1] = shown as u32;
            parcel.velocity[3] = (s.real / shown).max(1.);
            let kind = if s.radius_px <= SHAPED {
                2
            } else {
                usize::from(!alone)
            };
            let each = if kind == 0 { 1 } else { CROWD };
            clusters[kind].extend((0..parcel.tag[1].div_ceil(each)).map(|k| Cluster {
                parcel: i as u32,
                first: k * each,
            }));
            if wants_targets {
                let prev = if let Some(&(prev_loc, mut pp, old_kind)) =
                    self.prev.get(&parcel.tag[0])
                    && old_kind == kind
                    && pp.tag[2] == parcel.tag[2]
                {
                    let at = prev_loc.relative_to(lens.anchor);
                    pp.place[0] = at[0] as f32;
                    pp.place[1] = at[1] as f32;
                    pp.place[2] = at[2] as f32;
                    pp
                } else {
                    Parcel::zeroed()
                };
                prev_out.push(prev);
            }
            if wants_targets {
                let loc = lens.anchor.translated([
                    f64::from(parcel.place[0]),
                    f64::from(parcel.place[1]),
                    f64::from(parcel.place[2]),
                ]);
                self.next.insert(parcel.tag[0], (loc, parcel, kind));
            }
            parcels.push(parcel);
        }
        self.counts = clusters.each_ref().map(|c| c.len() as u32);
        self.parcels.write(gpu, bytemuck::cast_slice(&parcels));
        if wants_targets {
            self.prev_parcels
                .write(gpu, bytemuck::cast_slice(&prev_out));
        }
        self.clusters
            .write(gpu, bytemuck::cast_slice(&clusters.concat()));
    }
    fn run(&self, pass: &mut RenderPass<'_>, kind: usize, corners: u32) {
        let first: u32 = self.counts[..kind].iter().sum();
        if self.counts[kind] > 0 {
            pass.draw(0..corners, first..first + self.counts[kind]);
        }
    }
    fn begin(&self, pass: &mut RenderPass<'_>, pipeline: &RenderPipeline, air: &BindGroup) {
        pass.set_pipeline(pipeline);
        pass.set_bind_group(2, air, &[]);
        pass.set_vertex_buffer(0, self.clusters.buffer.slice(..));
    }
    fn solid(&self, pass: &mut RenderPass<'_>, pipeline: &RenderPipeline, air: &BindGroup) {
        if self.counts[0] + self.counts[1] > 0 {
            self.begin(pass, pipeline, air);
            self.run(pass, 0, FINE);
            self.run(pass, 1, CROWD * ROUGH);
        }
    }
    /// Find how much of the sky the truck leaves each parcel.
    pub fn look_up(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        scene: &BindGroup,
        dark: &BindGroup,
    ) {
        let count = self.seen.len() as u32;
        if count == 0 {
            return;
        }
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Sky over parcels"),
            timestamp_writes: meter.compute("Sky over parcels"),
        });
        pass.set_pipeline(&look.sky);
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, dark, &[]);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
    }
    pub fn opaque(&self, pass: &mut RenderPass<'_>, look: &Pipelines, air: &BindGroup) {
        self.solid(pass, &look.crumbs, air);
    }
    pub fn opaque_gbuffer(&self, pass: &mut RenderPass<'_>, look: &Pipelines, air: &BindGroup) {
        self.solid(pass, &look.crumbs_gbuf, air);
    }
    pub fn shadow(
        &self,
        pass: &mut RenderPass<'_>,
        cascade: usize,
        look: &Pipelines,
        air: &BindGroup,
    ) {
        if cascade < SHADOWED {
            self.solid(pass, &look.shadow, air);
        }
    }
    /// Shape the nearest of them for rays.
    pub fn cast(
        &mut self,
        gpu: &Gpu,
        cmd: &mut CommandEncoder,
        look: &Pipelines,
        air: &BindGroup,
        casters: &mut Casters,
    ) {
        let Some((pipeline, layout)) = &look.places else {
            return;
        };
        let mut left = TRACED;
        let [single, crowds, _] = self.counts;
        // The nearest come last among those of a kind.
        let mut portion = |first: u32, count: u32, corners: u32| {
            let some = count.min(left / corners);
            left -= some * corners;
            [first + count - some, some, corners, left]
        };
        let portions: [Portion; 2] = [
            portion(0, single, FINE),
            portion(single, crowds, CROWD * ROUGH),
        ];
        if left == TRACED {
            return;
        }
        // They fill it from its end.
        let caster = self.caster.get_or_insert_with(|| {
            let places = gpu.device.create_buffer(&BufferDescriptor {
                label: Some("Bodies for rays"),
                size: 16 * u64::from(TRACED),
                usage: gpu.traced(),
                mapped_at_creation: false,
            });
            Caster::loose(
                gpu,
                "Bodies in the air",
                Corners {
                    buffer: &places,
                    stride: 16,
                    first: 0,
                    count: TRACED,
                },
            )
        });
        let table = util::DeviceExt::create_buffer_init(
            &gpu.device,
            &util::BufferInitDescriptor {
                label: Some("Bodies for rays"),
                contents: bytemuck::cast_slice(&portions),
                usage: BufferUsages::UNIFORM,
            },
        );
        let entries = [
            (1, &self.clusters.buffer),
            (2, caster.corners()),
            (3, &table),
        ]
        .map(|(binding, b)| BindGroupEntry {
            binding,
            resource: b.as_entire_binding(),
        });
        let group = gpu.device.create_bind_group(&BindGroupDescriptor {
            label: Some("Bodies for rays"),
            layout,
            entries: &entries,
        });
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Bodies for rays"),
            timestamp_writes: None,
        });
        pass.set_pipeline(pipeline);
        pass.set_bind_group(1, &group, &[]);
        pass.set_bind_group(2, air, &[]);
        // Both kinds at once. The shader leaves out what one of them has more than the other.
        pass.dispatch_workgroups(
            (CROWD * ROUGH).div_ceil(64),
            portions[0][1].max(portions[1][1]),
            2,
        );
        drop(pass);
        caster.span(left..TRACED);
        casters.again(caster);
        casters.place(caster, &Affine3A::IDENTITY);
    }
    pub fn motion(&self, pass: &mut RenderPass<'_>, look: &Pipelines, air: &BindGroup) {
        if self.counts[2] > 0 {
            self.begin(pass, &look.motion, air);
            self.run(pass, 2, CROWD * 3);
        }
    }
    pub fn grains(&self, pass: &mut RenderPass<'_>, look: &Pipelines, air: &BindGroup) {
        if self.counts[2] > 0 {
            self.begin(pass, &look.grains, air);
            self.run(pass, 2, CROWD * 3);
        }
    }
}

#[cfg(test)]
pub(super) mod tests {
    use super::*;
    use crate::camera::Orbit;
    use oxel_ground::Location;

    pub fn lens() -> Lens {
        let orbit = Orbit {
            target: Location::ZERO.translated([0., 1., 0.]),
            yaw: 0.,
            pitch: 0.1,
            range: 8.,
            following: false,
            align: false,
            ..Orbit::default()
        };
        orbit.lens(Location::ZERO, [1920, 1080], -10.)
    }
    fn crumbs(diameter: f32, count: f32) -> Particle {
        Particle {
            position: Location::ZERO.translated([0., 1., 0.]),
            velocity: [6., 3., 0.],
            pace: [6., 3., 0.],
            solid_radius: 0.5 * diameter,
            solid_count: count,
            radius: 0.5 * diameter * count.cbrt(),
            scatter: 0.05,
            ..Default::default()
        }
    }
    fn seen(p: &Particle, lag: f64) -> Option<Seen> {
        let lens = lens();
        project(&View::new(&lens, lag), &lens, p)
    }

    #[test]
    fn a_cloud_around_the_eye_is_judged_by_its_typical_body() {
        // 13000 crumbs of 1.5 mm that flew past the camera. The nearest edge
        // of the cloud touches the lens, a typical crumb is a metre away.
        let lens = lens();
        let eye = Location::ZERO.translated([0., 1.8, -7.5]);
        let cloud = Particle {
            position: eye,
            solid_radius: 0.00075,
            solid_count: 13000.,
            radius: 0.02,
            scatter: 0.9,
            ..Default::default()
        };
        let s = project(&View::new(&lens, 0.), &lens, &cloud).unwrap();
        assert!(s.depth.abs() < 1., "{} m", s.depth);
        assert!(s.radius_px < SHAPED, "{} pixels", s.radius_px);
    }

    #[test]
    fn crumbs_wider_than_a_pixel_are_all_drawn_and_tiny_ones_keep_their_cover() {
        let big = seen(&crumbs(0.02, 40.), 0.).unwrap();
        assert!(
            big.radius_px > 1. && (big.shown - 40.).abs() < 1e-3,
            "{}",
            big.shown
        );
        let fine = seen(&crumbs(0.0004, 2e6), 0.).unwrap();
        assert!(fine.radius_px < 0.1 && fine.shown < fine.real);
        // Each stands for the rest and still hides only part of a pixel.
        let share = fine.real / fine.shown * PI * fine.radius_px.powi(2);
        assert!(
            share <= GRAIN * 1.001 || fine.shown == PER_PARCEL,
            "{share} of a pixel"
        );
    }

    #[test]
    fn a_part_of_a_body_shows_as_a_whole_one_that_often() {
        // Thrown gravel weighed a fifth of a stone per parcel, and anything
        // below half a body was left out.
        for count in [0.03, 0.2, 0.7, 2.4] {
            let shown: f32 = (0..20_000)
                .filter_map(|id| {
                    seen(
                        &Particle {
                            id: 7 * id + 3,
                            ..crumbs(0.02, count)
                        },
                        0.,
                    )
                })
                .map(|s| s.real)
                .sum();
            let mean = shown / 20_000.;
            assert!((mean / count - 1.).abs() < 0.02, "{mean} for {count}");
        }
        let chip = crumbs(0.01, 0.6);
        let drawn = |id| seen(&Particle { id, ..chip }, 0.).map(|s| s.parcel.tag);
        let first = (0..9).find_map(drawn).unwrap();
        assert_eq!(first[3], 1, "a single stone keeps its own pose");
        assert!((0..9).all(|id| drawn(id) == drawn(id)));
    }

    #[test]
    fn a_picture_between_two_ticks_shows_where_bodies_were() {
        let now = seen(&crumbs(0.004, 30.), 0.).unwrap().parcel.place;
        let then = seen(&crumbs(0.004, 30.), 0.01).unwrap().parcel.place;
        for (k, v) in [6., 3., 0.].into_iter().enumerate() {
            assert!((now[k] - then[k] - 0.01 * v).abs() < 1e-5);
        }
    }

    #[test]
    fn parcels_out_of_sight_or_out_of_their_mind_are_left_out() {
        let mut p = crumbs(0.004, 30.);
        p.position = Location::ZERO.translated([0., 1., 60.]);
        let front = seen(&p, 0.).is_some();
        p.position = Location::ZERO.translated([0., 1., -60.]);
        assert_ne!(
            front,
            seen(&p, 0.).is_some(),
            "one of the two is behind the eye"
        );
        for bad in [
            Particle {
                solid_radius: f32::NAN,
                ..crumbs(0.004, 30.)
            },
            Particle {
                velocity: [f64::INFINITY, 0., 0.],
                ..crumbs(0.004, 30.)
            },
            Particle {
                arc: [f32::NAN; 3],
                ..crumbs(0.004, 30.)
            },
        ] {
            assert!(seen(&bad, 0.).is_none());
        }
    }

    #[test]
    fn crumbs_behind_dense_crumbs_are_thinned_and_the_nearest_is_not() {
        let lens = lens();
        let view = View::new(&lens, 0.);
        let mut cover = Cover::new(&lens);
        let mut thin = || {
            let mut s = seen(&crumbs(0.02, 200.), 0.).unwrap();
            assert!(s.radius_px > SINGLE);
            let reach = cover.reach(&view, &s);
            cover.thin(reach.as_ref(), &mut s);
            (s.shown / 200., s.real / s.shown)
        };
        assert!((thin().0 - 1.).abs() < 1e-3);
        let (last, stands_for) = (0..40).map(|_| thin()).last().unwrap();
        assert!((0.02..0.2).contains(&last), "{last}");
        assert!((stands_for - 1.).abs() < 1e-3, "{stands_for}");
    }

    #[test]
    fn a_parcel_beside_the_picture_hides_nothing_in_it() {
        let lens = lens();
        let view = View::new(&lens, 0.);
        let mut cover = Cover::new(&lens);
        let mut s = seen(&crumbs(0.02, 200.), 0.).unwrap();
        for [x, y] in [[90., 0.], [-90., 0.], [0., 90.], [0., -90.]] {
            [s.parcel.place[0], s.parcel.place[1]] = [x, y];
            let reach = cover.reach(&view, &s).unwrap();
            assert_eq!(reach.within, 0.);
            cover.add(&reach);
            cover.thin(Some(&reach), &mut s);
        }
        cover.finish();
        assert!(
            cover
                .all
                .depth
                .iter()
                .chain(&cover.near.depth)
                .all(|d| *d == 0.)
        );
    }

    #[test]
    fn a_small_dense_parcel_hides_no_more_than_itself() {
        // Fresh parcels beside a tyre thinned each other out and left gaps.
        let lens = lens();
        let view = View::new(&lens, 0.);
        let mut cover = Cover::new(&lens);
        let fresh = Particle {
            scatter: 0.005,
            ..crumbs(0.0007, 300_000.)
        };
        let fresh = || seen(&fresh, 0.).unwrap();
        let size = 2. * fresh().spread * view.focal / fresh().depth;
        assert!(
            size < 0.5 * cover.near.tile,
            "{size} of {} pixels",
            cover.near.tile
        );
        let reach = cover.reach(&view, &fresh()).unwrap();
        (0..6).for_each(|_| cover.add(&reach));
        cover.finish();
        for _ in 0..6 {
            let mut s = fresh();
            cover.thin(Some(&reach), &mut s);
            let left = s.shown / fresh().shown;
            assert!(
                (0.3..1.001).contains(&left) && s.real == fresh().real,
                "{left}"
            );
        }
    }

    #[test]
    fn the_layers_of_the_picture_are_those_of_the_parcels_there() {
        let lens = lens();
        let view = View::new(&lens, 0.);
        let mut cover = Cover::new(&lens);
        let s = seen(&crumbs(0.02, 200.), 0.).unwrap();
        let mut reach = cover.reach(&view, &s).unwrap();
        reach.half = 2.5 * cover.all.tile;
        reach.mid = cover.size.map(|v| 0.5 * v);
        let one = cover.all.hides(&reach);
        (0..3).for_each(|_| cover.add(&reach));
        cover.finish();
        let [x, y] = reach.mid;
        assert!((cover.layers([x, y]).powi(2) / (3. * one) - 1.).abs() < 1e-3);
        for beside in [[x + 5. * cover.all.tile, y], [x, y - 5. * cover.all.tile]] {
            assert!(cover.layers(beside) < 1e-2);
        }
    }

    #[test]
    fn the_thickest_cloud_pays_for_the_budget() {
        let cloud = |crowd: f32| Seen {
            crowd,
            ..seen(&crumbs(0.0007, 300_000.), 0.).unwrap()
        };
        let mut all = [cloud(0.), cloud(1.), cloud(9.)];
        let before = all[0].shown;
        ration(&mut all, 4. * before);
        assert!(all.iter().all(|s| s.shown == before));
        ration(&mut all, 1.5 * before);
        let [thin, some, thick] = all.each_ref().map(|s| s.shown / before);
        assert!(thin == 1. && some > 2. * thick, "{thin} {some} {thick}");
        assert!((thin + some + thick - 1.5).abs() < 0.01);
        ration(&mut all, 0.5 * before);
        assert!(all.iter().map(|s| s.shown).sum::<f32>() <= 0.501 * before);
    }
}
