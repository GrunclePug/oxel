//! Water in the air. As long as it hangs together it is a mesh of its patches,
//! in which holes open until only a net of threads is left. After that it is
//! drops: those one can tell apart are drawn one by one, and all finer ones are a
//! veil, in a coarser picture that then goes over the others. Every parcel keeps its
//! holes and its drops from launch to landing, whoever looks at it.
use super::{
    bodies::{Reach, Tiles, View, finite, whole},
    gpu::*,
    meter::Meter,
    shade::{Lump, Shade},
};
use crate::camera::{FAR, Lens, NEAR};
use bytemuck::{Pod, Zeroable};
use glam::{Vec2, Vec3};
use oxel_ground::{Medium, Particle};
use std::{collections::HashMap, f32::consts::PI};
use wgpu::*;

/// Quads per instance, as in the shader. A patch of a sheet has as many.
const CROWD: u32 = 16;
/// Radius in pixels from which on a drop is drawn by itself. It fades in until
/// it is half as large again, as in the shader. One that hides a tenth of its pixel still
/// shows before something dark.
const SINGLE: f32 = 0.15;
/// Most drops of one parcel that are drawn by themselves, and of all together.
const PER_PARCEL: f32 = 2048.;
const BUDGET: f32 = 150_000.;
/// Layers of drops behind which nothing shows, and rows of tiles in the picture
/// that count them.
const HIDDEN: f32 = 6.;
const ROWS: f32 = 30.;
/// About how many rows of pixels the picture of the veils has, as in the shader. They
/// are soft, and lie many times over each other.
const VEIL_ROWS: f32 = 720.;

#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Parcel {
    place: [f32; 4],
    strip: [f32; 4],
    arc: [f32; 4],
    fan: [f32; 4],
    velocity: [f32; 4],
    drift: [f32; 4],
    silt: [f32; 4],
    crowd: [f32; 4],
    lit: [f32; 4],
    sunny: [f32; 4],
    open: [f32; 4],
    weave: [f32; 4],
    tag: [u32; 4],
}
/// A patch of joined water between its four corners.
#[repr(C)]
#[derive(Clone, Copy, Default, Pod, Zeroable)]
struct Sheet {
    /// Place of each corner and thickness of the water there.
    corners: [[f32; 4]; 4],
    /// Its normal, and how well it hangs together.
    normals: [[f32; 4]; 4],
    /// Where each corner lay before it left: along the edge and down from the
    /// crest, in metres.
    weave: [[f32; 2]; 4],
}
/// Parcel, and the first of its drops, or by the highest bit its sheet. For a veil the
/// number of parcels from there on that it draws.
#[repr(C)]
#[derive(Clone, Copy, Pod, Zeroable)]
struct Batch {
    parcel: u32,
    first: u32,
}
const DROPS: u32 = 0;
const SHEET: u32 = 1 << 31;

#[derive(Clone, Copy)]
struct Seen {
    parcel: Parcel,
    depth: f32,
    /// How many drops are large enough to be drawn one by one, and the square metres
    /// that all of them cover.
    wants: f32,
    area: f32,
    /// Use its measured diameter and count directly.
    measured: bool,
    seam: oxel_ground::Seam,
    joined: f32,
    /// Share of it that shows as drops.
    loose: f32,
    thick: f32,
    /// Metres from its middle to the farthest drops.
    reach: f32,
    /// Its patch among the sheets.
    sheet: Option<u32>,
}
impl Seen {
    fn edges(&self) -> [Vec3; 4] {
        let p = &self.parcel;
        [p.place, p.strip, p.arc, p.fan].map(|v| Vec3::new(v[0], v[1], v[2]))
    }
    fn lump(&self) -> Lump {
        let [at, strip, arc, fan] = self.edges();
        Lump::new(at, [strip, arc, fan], self.area)
    }
}
/// Drops from which on a parcel holds the whole spread of sizes.
const MANY: f32 = 30.;
/// The diameter by which the number of drops of a parcel falls e times (Marshall and
/// Palmer 1948 on rain, Villermaux and others 2004 on threads that tear). The simulation
/// flies a parcel as one size, the mean of all its drops. Counted like that, most water is
/// on the few large ones, four times as wide. A few drops alone, as they drip from
/// a panel, are all about as large as that one size.
fn scale(volume: f32, mean: f32) -> f32 {
    let count = volume / (PI / 6. * mean.powi(3));
    mean / (1. + 2. / (1. + count / MANY))
}
/// How many drops a parcel has.
fn all(volume: f32, scale: f32) -> f32 {
    volume / (PI * scale.powi(3))
}
/// How many of them are at least `x` times as wide as that scale.
fn above(all: f32, x: f32) -> f32 {
    all * (-x).exp()
}
/// Square metres that they cover. Their volume over their area is that of a drop of three
/// times the scale.
fn covers(volume: f32, scale: f32) -> f32 {
    0.5 * volume / scale
}
/// Share of their area that is on smaller ones, and what one of those hides, each counted
/// by what it hides, over the square of the scale.
fn below(x: f32) -> [f32; 2] {
    // For small ones the difference below is nothing but rounding.
    if x < 0.2 {
        return [x * x * x / 6., 0.15 * PI * x * x];
    }
    // Shares of the second and the fourth moment of an exponential.
    let two = 1. + x + x * x / 2.;
    let four = two + x * x * x / 6. + x * x * x * x / 24.;
    let [two, four] = [two, four].map(|sum| 1. - (-x).exp() * sum);
    [two, 3. * PI * four / two]
}
/// Share of a parcel that shows as drops: none before the sheet has worn through and only
/// threads are left, and then more and more as they pinch.
fn loose(joined: f32) -> f32 {
    let t = (1. - joined).clamp(0., 1.);
    t * t * (3. - 2. * t)
}

fn project(view: &View, lens: &Lens, p: &Particle) -> Option<Seen> {
    if p.haze || !p.water || p.within != Medium::Air || !finite(p) {
        return None;
    }
    let lag = view.lag as f32;
    let d = if p.drop_diameter > 0. {
        p.drop_diameter
    } else {
        2. * p.radius
    };
    if d <= 0. {
        return None;
    }
    // Only parcels that peeled from a continuous lip (`seam.edge > 0`, e.g. hull chines or
    // tyres) form coherent liquid sheets; isolated turbulent boils (`seam.edge == 0`, such as
    // propeller race eruptions) break straight into drops and fine spray rather than isolated
    // sticker quads that pinch into flat white blots across the transom and cowlings.
    let joined = if p.joined > 0. && p.seam.edge > 0 {
        (p.joined + p.parts * lag).min(2.)
    } else {
        0.
    };
    let at = p.position.relative_to(lens.anchor);
    if p.radius <= 0. || at.iter().any(|x| x.abs() > FAR) {
        return None;
    }
    let place: [f32; 3] = std::array::from_fn(|k| (at[k] - f64::from(p.pace[k]) * view.lag) as f32);
    let [strip, arc, fan, drift] = [p.strip, p.arc, p.fan, p.drift].map(Vec3::from_array);
    let reach = 0.8 * (strip.length() + arc.length() + fan.length())
        + 3. * p.scatter
        + 2. * d
        + 0.6 * drift.length();
    let depth = view.depth(place.into(), reach)?;
    // How far a typical drop is, also in a cloud that surrounds the eye.
    let near = depth.hypot(0.3 * reach).max(NEAR as f32);
    let pixels = view.focal / near;
    let volume = 4. / 3. * PI * p.radius.powi(3);
    // A run of drips already has a diameter and a volume. Only sheets,
    // water due to break up and spray too numerous to keep individually
    // need the full distribution of sizes. See Particle for the area.
    let count = (2. * p.radius / d).powi(3);
    let measured = p.seam.edge == 0 && p.joined <= 0. && d <= 0.006 && count <= PER_PARCEL;
    let loose = loose(joined);
    let (scale, all, wants, area) = if measured {
        let n = whole(count, p.id);
        if n == 0. {
            return None;
        }
        (d / 3., n, n, 1.5 * volume / d)
    } else {
        let scale = scale(volume, d);
        let all = all(volume, scale);
        let least = 2. * SINGLE / (pixels * scale);
        let wants = above(all, least).min(PER_PARCEL);
        (scale, all, wants, covers(volume, scale) * loose)
    };
    let thick = (volume / strip.cross(arc).length().max(1e-6))
        .min((volume / strip.length().max(1e-3)).sqrt());
    let with = |v: [f32; 3], w: f32| [v[0], v[1], v[2], w];
    let seam = p.seam;
    // What neighbours share to draw one row. The highest bit marks a parcel
    // without any.
    let row = if seam.edge == 0 {
        p.id | 1 << 31
    } else {
        (seam.edge.wrapping_mul(0x9e37_79b9) ^ seam.row) & (u32::MAX >> 1)
    };
    Some(Seen {
        depth,
        wants,
        area,
        measured,
        seam,
        joined,
        loose,
        thick,
        reach: 0.6 * reach,
        sheet: None,
        parcel: Parcel {
            place: with(place, d),
            strip: with(p.strip, p.scatter),
            arc: with(p.arc, (p.age_s - lag).max(0.)),
            fan: with(p.fan, p.air),
            velocity: with(p.velocity.map(|v| v as f32), scale),
            drift: with(p.drift, 0.),
            silt: with(p.suspension, 0.),
            crowd: [all, 0., 0., 0.],
            weave: {
                let [crest, foot] = woven(p.id, &seam);
                // Each edge has a pattern of its own.
                let own = 37. * (seam.edge % 64) as f32;
                [crest.x + own, crest.y, foot.x + own, foot.y]
            },
            // The shader makes a float of the place, which cannot tell high ones apart.
            tag: [
                p.id,
                row,
                if seam.edge == 0 {
                    0
                } else {
                    seam.place & 0xfff
                },
                0,
            ],
            ..Default::default()
        },
    })
}

/// Where the crest and the foot of a parcel lay before it left, along the edge and down.
/// One that left alone has a place that nobody shares.
fn woven(id: u32, seam: &oxel_ground::Seam) -> [Vec2; 2] {
    if seam.edge > 0 {
        return seam.weave.map(Vec2::from);
    }
    let along = (id.wrapping_mul(0x9e37_79b9) >> 16) as f32 / 256.;
    [Vec2::new(along, 0.), Vec2::new(along, 0.13)]
}

/// Where each parcel is that left beside others: edge, row and place in it.
type Places = HashMap<[u32; 3], u32>;
/// Who left `du` rows and `dv` places after a parcel.
fn beside(places: &Places, s: &Seen, du: i32, dv: i32) -> Option<usize> {
    if s.seam.edge == 0 {
        return None;
    }
    let row = s.seam.row.wrapping_add_signed(du);
    let place = s.seam.place.checked_add_signed(dv)?;
    let at = places.get(&[s.seam.edge, row, place])?;
    Some(*at as usize)
}
/// Stretch every parcel to where its neighbours in the rows before and after it are. A row
/// leaves a moment after the last one, which has flown on by then. So the edge along which
/// they hang together is not the piece of road that each has left, and drawn along that
/// they stand like shingles. `edges` is room for the new ones.
fn stretch(seen: &mut [Seen], places: &mut Places, edges: &mut Vec<(Vec3, f32)>) {
    places.clear();
    let own = seen.iter().enumerate().filter(|(_, s)| s.seam.edge > 0);
    places.extend(own.map(|(i, s)| ([s.seam.edge, s.seam.row, s.seam.place], i as u32)));
    edges.clear();
    edges.extend(seen.iter().map(|s| {
        let [at, strip, ..] = s.edges();
        let long = strip.length();
        let (mut sum, mut run, mut count) = (Vec3::ZERO, 0., 0.);
        for way in [-1, 1] {
            let Some(other) = beside(places, s, way, 0).map(|k| &seen[k]) else {
                continue;
            };
            let gap = (other.edges()[0] - at) * way as f32;
            // Beyond that they have parted. No tyre throws its water faster than it rolls.
            if gap.distance(strip) < 1.5 * long + 0.02 {
                sum += gap;
                run += (other.seam.weave[0][0] - s.seam.weave[0][0]) * way as f32;
                count += 1.;
            }
        }
        if count > 0. && run > 0. {
            (sum / count, run / count)
        } else {
            (strip, long)
        }
    }));
    for (s, &(strip, run)) in seen.iter_mut().zip(&*edges) {
        let [_, was, arc, _] = s.edges();
        // The same water over more surface.
        let wider = strip.cross(arc).length() / was.cross(arc).length().max(1e-6);
        s.thick /= wider.max(1.);
        s.parcel.strip[..3].copy_from_slice(&strip.to_array());
        s.parcel.drift[3] = run;
    }
}

/// Seconds in which the free edge of a sheet 1 mm thick runs back by one hole
/// (Culick 1960).
const FRAYS: f32 = 0.07;
/// Joins the patches that left side by side. Each corner lies where the
/// patches around it say, so that they meet without a gap, and patches that
/// come apart let go of it bit by bit. One comes out for each that is joined.
fn join(seen: &[Seen], places: &Places, out: &mut Vec<Sheet>) {
    let beside = |s: &Seen, du: f32, dv: f32| {
        beside(places, s, du as i32, dv as i32)
            .map(|k| &seen[k])
            .filter(|s| s.joined > 0.)
    };
    const SIDES: [[f32; 2]; 4] = [[-0.5, -0.5], [0.5, -0.5], [-0.5, 0.5], [0.5, 0.5]];
    let own = |s: &Seen| {
        let [at, strip, arc, _] = s.edges();
        (
            at,
            strip,
            arc,
            strip.cross(arc).normalize_or_zero(),
            s.joined.min(1.) + 1e-3,
        )
    };
    let weave = |s: &Seen, u: f32, v: f32| {
        let [crest, foot] = woven(s.parcel.tag[0], &s.seam);
        crest.lerp(foot, v + 0.5) + Vec2::X * (u * s.parcel.drift[3])
    };
    out.clear();
    out.extend(seen.iter().filter(|s| s.joined > 0.).map(|s| {
        let (at, strip, arc, normal, _) = own(s);
        let far = 0.6 * (strip.length() + arc.length()) + 0.05;
        let age = s.parcel.arc[3];
        let mut sheet = Sheet::default();
        for (c, [u, v]) in SIDES.into_iter().enumerate() {
            let here = at + strip * u + arc * v;
            let (mut place, mut lean, mut woven) = (Vec3::ZERO, Vec3::ZERO, Vec2::ZERO);
            let (mut thick, mut joined, mut all) = (0., 0., 0.);
            let mut held = 0.;
            for (du, dv) in [(0., 0.), (2. * u, 0.), (0., 2. * v), (2. * u, 2. * v)] {
                let other = if du == 0. && dv == 0. {
                    Some(s)
                } else {
                    beside(s, du, dv)
                };
                let Some(other) = other else { continue };
                let (at, strip, arc, up, weight) = own(other);
                // The same corner, seen from over there.
                let there = at + strip * (u - du) + arc * (v - dv);
                let near = (2. - 2. * there.distance(here) / far).clamp(0., 1.);
                if near == 0. {
                    continue;
                }
                let weight = weight * near;
                held += if du == 0. && dv == 0. {
                    0.
                } else {
                    0.5 * weight
                };
                place += weight * there;
                lean += weight * if up.dot(normal) < 0. { -up } else { up };
                woven += weight * weave(other, u - du, v - dv);
                thick += weight * other.thick;
                joined += weight * other.joined;
                all += weight;
            }
            let [x, y, z] = (place / all).to_array();
            sheet.corners[c] = [x, y, z, thick / all];
            let [x, y, z] = lean.normalize_or(Vec3::Y).to_array();
            // A free edge runs back and leaves fringes.
            let free = (1. - held).max(0.) * (age / FRAYS).min(1.);
            sheet.normals[c] = [x, y, z, (joined / all - free).max(0.)];
            sheet.weave[c] = (woven / all).into();
        }
        sheet
    }));
    // The corners have moved to where patches meet, so the surface leans as they say and
    // not as each patch alone would. That shines like water, and like crumpled foil if not.
    let corner = |sheet: &Sheet, c: usize| Vec3::from_slice(&sheet.corners[c][..3]);
    let level = |sheet: &Sheet| {
        let [a, b, c, d] = [0, 1, 2, 3].map(|c| corner(sheet, c));
        (b - a + d - c).cross(c - a + d - b)
    };
    for (k, s) in seen.iter().filter(|s| s.joined > 0.).enumerate() {
        for (c, [u, v]) in SIDES.into_iter().enumerate() {
            let own = level(&out[k]);
            let here = corner(&out[k], c);
            let mut sum = own;
            for (du, dv, there) in [
                (2. * u, 0., c ^ 1),
                (0., 2. * v, c ^ 2),
                (2. * u, 2. * v, c ^ 3),
            ] {
                let Some(other) = beside(s, du, dv).and_then(|s| s.sheet) else {
                    continue;
                };
                let other = &out[other as usize];
                // Patches that have let go of each other lean on their own.
                if corner(other, there).distance_squared(here) < 1e-4 {
                    sum += level(other);
                }
            }
            let [x, y, z] = sum.normalize_or(Vec3::Y).to_array();
            out[k].normals[c][..3].copy_from_slice(&[x, y, z]);
        }
    }
}

/// Whether nearer drops leave nothing to see of this parcel. Call with those
/// first. Its own drops then count for the next ones. As many drops are drawn one by one
/// as would be seen behind those and behind each other.
fn hidden(nearer: &mut Tiles, view: &View, lens: &Lens, s: &mut Seen) -> bool {
    let px = view.focal / s.depth;
    let size = lens.size.map(|v| v as f32);
    let Some(reach) = Reach::new(view, size, s.edges()[0], s.depth, s.reach, s.area * px * px)
    else {
        return false;
    };
    let before = nearer.pass(&reach);
    // Never re-roll a small group when its edge crosses the frame.
    if !s.measured {
        s.wants *= (-before).exp() * reach.seen();
    }
    before > HIDDEN
}

/// Share of the single drops that stay within the budget. All parcels give up the same
/// share, from the smallest on, which then belong to the veil.
fn share(seen: &[Seen], budget: f32) -> f32 {
    (budget / seen.iter().map(|s| s.wants).sum::<f32>().max(1.)).min(1.)
}

pub struct Pipelines {
    light: ComputePipeline,
    show: RenderPipeline,
    veil: RenderPipeline,
    over: RenderPipeline,
}
impl Pipelines {
    pub fn new(
        device: &Device,
        module: &ShaderModule,
        [scene, behind, air, dark]: [&BindGroupLayout; 4],
    ) -> Self {
        let buffers = [Some(VertexBufferLayout {
            array_stride: size_of::<Batch>() as u64,
            step_mode: VertexStepMode::Instance,
            attributes: &vertex_attr_array![0=>Uint32x2],
        })];
        let add = |src_factor, dst_factor| BlendComponent {
            src_factor,
            dst_factor,
            operation: BlendOperation::Add,
        };
        // The last channel keeps what it all lets through of the things behind it, for
        // those who shade things afterwards. Veils end before things by themselves,
        // softly.
        let left = BlendState {
            color: add(BlendFactor::One, BlendFactor::OneMinusSrcAlpha),
            alpha: add(BlendFactor::Zero, BlendFactor::OneMinusSrcAlpha),
        };
        let show = Pipeline {
            label: "Thrown water",
            shader: module,
            layouts: &[Some(scene), Some(behind), Some(air)],
            buffers: &buffers,
            vertex: "thrown_vs",
            fragment: Some("thrown_fs"),
            format: HDR,
            depth: Some(CompareFunction::Greater),
            blend: Some(left),
            cull: None,
            samples: 1,
        };
        let through = BlendState {
            color: add(BlendFactor::One, BlendFactor::SrcAlpha),
            alpha: add(BlendFactor::Zero, BlendFactor::SrcAlpha),
        };
        Self {
            light: compute(
                device,
                module,
                "Light on thrown water",
                "thrown_light_cs",
                &[Some(scene), Some(dark)],
            ),
            veil: Pipeline {
                label: "Fine spray",
                vertex: "veil_vs",
                fragment: Some("veil_fs"),
                depth: None,
                blend: Some(left),
                ..show
            }
            .create(device),
            over: Pipeline {
                label: "Fine spray over it",
                layouts: &[Some(scene), Some(behind)],
                buffers: &[],
                vertex: "full_vs",
                fragment: Some("veil_over_fs"),
                depth: None,
                blend: Some(through),
                ..show
            }
            .create(device),
            show: show.create(device),
        }
    }
}

pub struct Thrown {
    parcels: Stream,
    sheets: Stream,
    batches: Stream,
    /// Two triangles for each quad of an instance.
    quads: Buffer,
    choice: Choice,
}
/// What a view shows of every parcel. A picture fills it anew and keeps its room.
struct Choice {
    seen: Vec<Seen>,
    places: Places,
    edges: Vec<(Vec3, f32)>,
    joined: Vec<Sheet>,
    order: Vec<(f32, u32)>,
    nearer: Tiles,
    shade: Shade,
    /// Parcels that are not hidden, and all their batches.
    ready: Vec<Parcel>,
    rows: Vec<Batch>,
    /// How many of the batches are veils. They come first.
    veils: u32,
}
impl Choice {
    fn new() -> Self {
        Self {
            seen: Vec::new(),
            places: Places::new(),
            edges: Vec::new(),
            joined: Vec::new(),
            order: Vec::new(),
            nearer: Tiles::new([1.; 2], ROWS),
            shade: Shade::new(),
            ready: Vec::new(),
            rows: Vec::new(),
            veils: 0,
        }
    }
    fn fill(&mut self, lens: &Lens, sun: Vec3, particles: &[Particle], lag: f64) {
        let view = View::new(lens, lag);
        let (batches, parcels) = (&mut self.rows, &mut self.ready);
        batches.clear();
        parcels.clear();
        self.seen.clear();
        self.seen
            .extend(particles.iter().filter_map(|p| project(&view, lens, p)));
        self.veils = 0;
        self.joined.clear();
        if self.seen.is_empty() {
            return;
        }
        for (k, s) in self.seen.iter_mut().filter(|s| s.joined > 0.).enumerate() {
            s.sheet = Some(k as u32);
        }
        stretch(&mut self.seen, &mut self.places, &mut self.edges);
        join(&self.seen, &self.places, &mut self.joined);
        self.shade.fill(lens, sun, self.seen.iter().map(Seen::lump));
        // The nearest first, which hide what lies behind them.
        self.order.clear();
        self.order.extend(
            self.seen
                .iter()
                .enumerate()
                .map(|(i, s)| (s.depth, i as u32)),
        );
        self.order
            .sort_unstable_by(|a, b| a.0.total_cmp(&b.0).then(b.1.cmp(&a.1)));
        self.nearer.clear(lens.size.map(|v| v as f32), ROWS);
        self.order
            .retain(|&(_, at)| !hidden(&mut self.nearer, &view, lens, &mut self.seen[at as usize]));
        let share = share(&self.seen, BUDGET);
        // They cover far ones, so those are drawn first.
        batches.extend(
            self.order
                .rchunks(CROWD as usize)
                .enumerate()
                .map(|(k, near)| Batch {
                    parcel: k as u32 * CROWD,
                    first: near.len() as u32,
                }),
        );
        let veils = batches.len();
        for near in self.order.rchunks(CROWD as usize) {
            for &(_, at) in near.iter().rev() {
                let s = &self.seen[at as usize];
                let i = parcels.len() as u32;
                let mut parcel = s.parcel;
                let singles = if s.loose > 1e-3 { s.wants * share } else { 0. };
                parcel.lit = self.shade.around(&s.lump());
                parcel.lit[3] = self.shade.passes(s.edges()[0], lens.eye);
                // A zero cutoff means individual drops at the measured size.
                if s.measured {
                    // If the whole scene exceeds the budget, the remainder
                    // still covers its share of the view as fine spray.
                    let left = (parcel.crowd[0] - singles.ceil()).max(0.);
                    if left > 0. {
                        parcel.crowd[2] = s.area * left / parcel.crowd[0];
                        parcel.crowd[3] = PI * 0.25 * parcel.place[3].powi(2);
                    }
                } else {
                    let least = (parcel.crowd[0] / singles.max(1e-9)).ln().max(0.);
                    let [finer, typical] = below(1.2 * least);
                    let scale = parcel.velocity[3];
                    parcel.crowd[1] = (least * scale).max(1e-6);
                    parcel.crowd[2] = s.area * finer;
                    parcel.crowd[3] = typical * scale * scale;
                }
                parcel.tag[3] = singles.ceil() as u32;
                parcel.silt[3] = s.loose;
                batches.extend(s.sheet.map(|k| Batch {
                    parcel: i,
                    first: SHEET | k,
                }));
                batches.extend((0..parcel.tag[3].div_ceil(CROWD)).map(|k| Batch {
                    parcel: i,
                    first: DROPS | (k * CROWD),
                }));
                parcels.push(parcel);
            }
        }
        self.veils = veils as u32;
    }
}
impl Thrown {
    pub fn new(device: &Device) -> Self {
        let quads: Vec<u16> = (0..CROWD as u16)
            .flat_map(|q| [0, 1, 2, 2, 1, 3].map(|k| 4 * q + k))
            .collect();
        Self {
            parcels: Stream::new(device, "Thrown water", BufferUsages::STORAGE),
            sheets: Stream::new(device, "Sheets of water", BufferUsages::STORAGE),
            batches: Stream::new(device, "Drops and sheets", BufferUsages::VERTEX),
            quads: util::DeviceExt::create_buffer_init(
                device,
                &util::BufferInitDescriptor {
                    label: Some("Quads"),
                    usage: BufferUsages::INDEX,
                    contents: bytemuck::cast_slice(&quads),
                },
            ),
            choice: Choice::new(),
        }
    }
    pub fn buffers(&self) -> [&Buffer; 2] {
        [&self.parcels.buffer, &self.sheets.buffer]
    }
    pub fn is_empty(&self) -> bool {
        self.choice.rows.is_empty()
    }
    pub fn clear(&mut self) {
        self.choice.rows.clear();
        self.choice.ready.clear();
        self.choice.joined.clear();
        self.choice.veils = 0;
    }
    /// A picture for the veils.
    pub fn picture(device: &Device, size: [u32; 2]) -> TextureView {
        let coarse = (size[1] as f32 / VEIL_ROWS).round().max(1.) as u32;
        let usage = TextureUsages::RENDER_ATTACHMENT | TextureUsages::TEXTURE_BINDING;
        texture(
            device,
            "Fine spray",
            size.map(|v| v.div_ceil(coarse)),
            HDR,
            usage,
        )
        .create_view(&Default::default())
    }
    /// Choose what this view shows of every parcel.
    pub fn upload(&mut self, gpu: &Gpu, lens: &Lens, sun: Vec3, particles: &[Particle], lag: f64) {
        self.choice.fill(lens, sun, particles, lag);
        self.parcels
            .write(gpu, bytemuck::cast_slice(&self.choice.ready));
        self.batches
            .write(gpu, bytemuck::cast_slice(&self.choice.rows));
        self.sheets
            .write(gpu, bytemuck::cast_slice(&self.choice.joined));
    }
    /// Light every parcel once.
    pub fn light(
        &self,
        cmd: &mut CommandEncoder,
        meter: &mut Meter,
        look: &Pipelines,
        scene: &BindGroup,
        dark: &BindGroup,
    ) {
        let count = self.choice.ready.len() as u32;
        if count == 0 {
            return;
        }
        let mut pass = cmd.begin_compute_pass(&ComputePassDescriptor {
            label: Some("Light on thrown water"),
            timestamp_writes: meter.compute("Light on thrown water"),
        });
        pass.set_pipeline(&look.light);
        pass.set_bind_group(0, scene, &[]);
        pass.set_bind_group(1, dark, &[]);
        pass.dispatch_workgroups(count.div_ceil(64), 1, 1);
    }
    fn draw_batches(
        &self,
        pass: &mut RenderPass<'_>,
        look: &RenderPipeline,
        air: &BindGroup,
        which: std::ops::Range<u32>,
    ) {
        if !which.is_empty() {
            pass.set_pipeline(look);
            pass.set_bind_group(2, air, &[]);
            pass.set_vertex_buffer(0, self.batches.buffer.slice(..));
            pass.set_index_buffer(self.quads.slice(..), IndexFormat::Uint16);
            pass.draw_indexed(0..6 * CROWD, 0, which);
        }
    }
    /// The veils, into their own picture.
    pub fn veils(&self, pass: &mut RenderPass<'_>, look: &Pipelines, air: &BindGroup) {
        self.draw_batches(pass, &look.veil, air, 0..self.choice.veils);
    }
    /// That picture over the others.
    pub fn over(&self, pass: &mut RenderPass<'_>, look: &Pipelines) {
        pass.set_pipeline(&look.over);
        pass.draw(0..3, 0..1);
    }
    /// Sheets, and the drops one can tell apart.
    pub fn draw(&self, pass: &mut RenderPass<'_>, look: &Pipelines, air: &BindGroup) {
        self.draw_batches(
            pass,
            &look.show,
            air,
            self.choice.veils..self.choice.rows.len() as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::bodies::tests::lens;
    use oxel_ground::{Column, Controls, Domain, Location, Seam};

    /// One patch of a sheet, 0.3 by 0.2 m, at its place in it.
    fn patch(row: u32, place: u32, joined: f32) -> Particle {
        Particle {
            position: Location::ZERO.translated([
                0.3 * f64::from(row),
                1. - 0.2 * f64::from(place),
                0.,
            ]),
            strip: [0.3, 0., 0.],
            arc: [0., -0.2, 0.],
            drop_diameter: 0.002,
            radius: 0.03,
            water: true,
            joined,
            age_s: 0.2,
            id: 100 * row + place,
            seam: Seam {
                edge: 3,
                row,
                place,
                weave: [0., 0.2].map(|v| [0.3 * row as f32, 0.2 * place as f32 + v]),
            },
            ..Default::default()
        }
    }
    fn seen(particles: &[Particle]) -> Vec<Seen> {
        let lens = lens();
        let view = View::new(&lens, 0.);
        particles
            .iter()
            .map(|p| project(&view, &lens, p).unwrap())
            .collect()
    }

    fn sheets(particles: &[Particle]) -> Vec<Sheet> {
        let (mut seen, mut places, mut out) = (seen(particles), Places::new(), Vec::new());
        for (k, s) in seen.iter_mut().filter(|s| s.joined > 0.).enumerate() {
            s.sheet = Some(k as u32);
        }
        stretch(&mut seen, &mut places, &mut Vec::new());
        join(&seen, &places, &mut out);
        out
    }

    #[test]
    fn patches_of_one_sheet_meet_in_the_same_corners() {
        // They have been stirred a little since they left side by side.
        let sheet: Vec<Particle> = (0..9_u32)
            .map(|i| {
                let mut p = patch(i / 3, i % 3, 2.);
                p.position =
                    p.position
                        .translated([0.01 * f64::from(i % 4), 0., 0.02 * f64::from(i % 2)]);
                p
            })
            .collect();
        let joined = sheets(&sheet);
        let corner = |i: usize, c: usize| joined[i].corners[c];
        let near = |a: [f32; 4], b: [f32; 4]| a.iter().zip(b).all(|(a, b)| (a - b).abs() < 1e-5);
        for i in 0..9 {
            if i % 3 < 2 {
                assert!(
                    near(corner(i, 2), corner(i + 1, 0)) && near(corner(i, 3), corner(i + 1, 1))
                );
            }
            if i < 6 {
                assert!(
                    near(corner(i, 1), corner(i + 3, 0)) && near(corner(i, 3), corner(i + 3, 2))
                );
            }
        }
        // It holds in the middle and frays at its free edge.
        let whole = |i: usize, c: usize| joined[i].normals[c][3];
        assert!((whole(4, 0) - 2.).abs() < 1e-3, "{}", whole(4, 0));
        assert!(whole(0, 0) < 1.1, "{}", whole(0, 0));
    }

    #[test]
    fn a_bent_sheet_leans_alike_on_both_sides_of_a_seam() {
        // Each patch lies level, but the next one is higher.
        let sheet: Vec<Particle> = (0..3)
            .map(|i| {
                let mut p = patch(i, 0, 2.);
                p.position = p.position.translated([0., 0., 0.04 * f64::from(i * i)]);
                p
            })
            .collect();
        let joined = sheets(&sheet);
        let lean = |i: usize, c: usize| Vec3::from_slice(&joined[i].normals[c][..3]);
        for (a, b) in [(0, 1), (1, 2)] {
            assert!(lean(a, 1).distance(lean(b, 0)) < 1e-4);
        }
        assert!(lean(2, 0).x.abs() > 0.1, "{}", lean(2, 0));
    }

    /// Each row of a tyre's wave has flown 0.2 m farther up than the next one. The patches
    /// lay flat between two such heights and met only in half of their corners.
    #[test]
    fn rows_that_left_one_after_the_other_are_one_slope_and_no_steps() {
        let sheet: Vec<Particle> = (0..4)
            .map(|i| {
                let mut p = patch(i, 0, 2.);
                p.position = p.position.translated([0., -0.2 * f64::from(i), 0.]);
                p.arc = [0., 0., 0.2];
                p
            })
            .collect();
        let joined = sheets(&sheet);
        let corner = |i: usize, c: usize| Vec3::from_slice(&joined[i].corners[c][..3]);
        for i in 0..4 {
            let along = corner(i, 1) - corner(i, 0);
            assert!(along.distance(Vec3::new(0.3, -0.2, 0.)) < 1e-4, "{along}");
        }
        assert!(corner(1, 1).distance(corner(2, 0)) < 1e-4);
        // The pattern of its holes knows nothing of that.
        let run = joined[1].weave[1][0] - joined[1].weave[0][0];
        assert!((run - 0.3).abs() < 1e-5, "{run}");
    }

    #[test]
    fn a_patch_that_flew_away_lets_go_of_the_sheet() {
        let mut lost = patch(1, 0, 2.);
        lost.position = lost.position.translated([2., 0., 0.]);
        let joined = sheets(&[patch(0, 0, 2.), lost]);
        let wide = |i: usize| joined[i].corners[1][0] - joined[i].corners[0][0];
        assert!((wide(0) - 0.3).abs() < 1e-5 && (wide(1) - 0.3).abs() < 1e-5);
    }

    #[test]
    fn the_drops_of_a_parcel_hold_its_water_and_its_area() {
        let (volume, mean) = (2e-4_f32, 0.003_f32);
        let one = PI / 6. * mean.powi(3);
        assert!((scale(1e4 * one, mean) / mean - 1.).abs() < 0.01);
        // Counted, their mean is the size that the simulation knows.
        let scale = scale(volume, mean);
        let all = all(volume, scale);
        assert!((scale / mean - 1.).abs() < 0.01);
        let sizes: Vec<f32> = (0..all as u32)
            .map(|i| -scale * ((i as f32 + 0.5) / all).ln())
            .collect();
        assert!(sizes.is_sorted_by(|a, b| a >= b));
        let sum = |power: i32| sizes.iter().map(|d| d.powi(power)).sum::<f32>();
        assert!((PI / 6. * sum(3) / volume - 1.).abs() < 0.01);
        assert!((sum(1) / all / mean - 1.).abs() < 0.01);
        assert!((PI / 4. * sum(2) / covers(volume, scale) - 1.).abs() < 0.01);
        for x in [0.15, 0.9, 2.4, 4.5] {
            let (d, [rest, typical]) = (x * scale, below(x));
            let finer = |power| {
                sizes
                    .iter()
                    .filter(|v| **v < d)
                    .map(|v| v.powi(power))
                    .sum::<f32>()
            };
            assert!(
                (finer(2) / sum(2) - rest).abs() < 0.01,
                "{} {rest}",
                finer(2) / sum(2)
            );
            let covers = PI / 4. * finer(4) / finer(2) / (scale * scale);
            assert!((covers / typical - 1.).abs() < 0.03, "{covers} {typical}");
            let count = sizes.iter().filter(|v| **v >= d).count() as f32;
            assert!((count - above(all, x)).abs() < 2.);
        }
    }

    #[test]
    fn a_drip_is_one_drop_and_not_a_sixth_of_one() {
        let mut drops = Choice::new();
        for d in [0.001, 0.0025, 0.005] {
            let one = Particle {
                position: Location::new(0., 1., 0.),
                water: true,
                radius: d * 0.5,
                drop_diameter: d,
                ..Default::default()
            };
            drops.fill(&lens(), Vec3::Y, &[one], 0.);
            let parcel = drops.ready[0];
            assert_eq!(parcel.tag[3], 1);
            assert_eq!(parcel.place[3], d);
            assert_eq!(parcel.crowd, [1., 0., 0., 0.]);
            let area = PI * one.radius * one.radius;
            assert!((drops.seen[0].area / area - 1.).abs() < 1e-5);
        }
    }

    #[test]
    fn a_row_released_from_a_lip_keeps_its_drop_sizes_and_area() {
        let mut drops = Choice::new();
        // A 31 cm length of the tailgate lip. A parcel with this mean
        // diameter represents a little over 23 drops.
        let d = 0.00312_f32;
        let n = 23.238_f32;
        let row = Particle {
            id: 111260,
            position: Location::new(0., 1., 0.),
            strip: [0.31, 0., 0.],
            arc: [0., 0.001, 0.],
            water: true,
            radius: d * 0.5 * n.cbrt(),
            drop_diameter: d,
            ..Default::default()
        };
        drops.fill(&lens(), Vec3::Y, &[row], 0.);
        let parcel = drops.ready[0];
        assert_eq!(parcel.tag[3], whole(n, row.id) as u32);
        assert_eq!(parcel.place[3], d);
        assert_eq!(parcel.crowd[1..], [0.; 3]);
        let area = n * PI * d * d / 4.;
        assert!((drops.seen[0].area / area - 1.).abs() < 1e-5);
    }

    #[test]
    fn heavy_spray_stays_within_its_budget() {
        let mut parcels = seen(&vec![patch(0, 0, 0.); 400]);
        parcels
            .iter_mut()
            .enumerate()
            .for_each(|(i, s)| s.wants = 3. * i as f32);
        assert_eq!(share(&parcels, 1e9), 1.);
        let drawn = share(&parcels, 10_000.) * parcels.iter().map(|s| s.wants).sum::<f32>();
        assert!((drawn / 10_000. - 1.).abs() < 1e-3, "{drawn}");
    }

    #[test]
    fn dense_spray_hides_what_is_behind_it_and_nothing_beside_it() {
        let lens = lens();
        let view = View::new(&lens, 0.);
        let mut nearer = Tiles::new(lens.size.map(|v| v as f32), ROWS);
        // The eye looks along z, and each parcel covers itself three times.
        let at = |x: f64, z: f64| Particle {
            position: Location::ZERO.translated([x, 1., z]),
            scatter: 0.2,
            radius: 0.1,
            ..patch(0, 0, 0.)
        };
        let row: Vec<Particle> = (0..40).map(|i| at(0., -3. + 0.05 * f64::from(i))).collect();
        let mut seen = seen(&row);
        seen.sort_by(|a, b| a.depth.total_cmp(&b.depth));
        let gone: Vec<bool> = seen
            .iter_mut()
            .map(|s| hidden(&mut nearer, &view, &lens, s))
            .collect();
        assert!(!gone[0] && gone[39] && gone.is_sorted(), "{gone:?}");
        let mut beside = super::tests::seen(&[at(3., 1.)]);
        assert!(!hidden(&mut nearer, &view, &lens, &mut beside[0]));
    }

    /// The pickup at full throttle into half a metre of water, at the moment with the
    /// most pieces in the air.
    #[test]
    #[ignore = "prints times and checks nothing"]
    fn where_the_time_of_a_splash_goes() {
        let ford = |[_, z]: [f64; 2]| {
            let wet = z > 60.;
            Column {
                height: if wet { -0.5 } else { 0. },
                hardness: 1.,
                joints: 0.,
                water_level: wet.then_some(-0.05),
                ..Default::default()
            }
        };
        let mut world = Domain::new_with_pickup(ford);
        let (mut splash, mut at): (Vec<Particle>, _) = (vec![], Location::ZERO);
        for _ in 0..720 {
            world.step(
                1. / 60.,
                Controls {
                    throttle: 1.,
                    ..Default::default()
                },
            );
            if world.particles().len() > splash.len() {
                (splash, at) = (world.particles().to_vec(), world.pose().position);
            }
        }
        let back = at.relative_to(Location::ZERO).map(|v| -v);
        splash
            .iter_mut()
            .for_each(|p| p.position = p.position.translated([back[0], 0., back[2]]));
        let (lens, sun) = (lens(), Vec3::new(0.4, 0.8, 0.45).normalize());
        let view = View::new(&lens, 0.004);
        let mut choice = Choice::new();
        // The best of many: other programs only ever add to a time.
        let mut least = [f64::INFINITY; 5];
        for _ in 0..200 {
            let mut spent = [0.; 5];
            let mut time = |k: usize, job: &mut dyn FnMut()| {
                let begin = std::time::Instant::now();
                job();
                spent[k] = 1e3 * begin.elapsed().as_secs_f64();
            };
            time(0, &mut || {
                std::hint::black_box(splash.iter().filter(|p| finite(p)).count());
            });
            time(1, &mut || {
                choice.seen.clear();
                choice
                    .seen
                    .extend(splash.iter().filter_map(|p| project(&view, &lens, p)));
            });
            time(2, &mut || {
                stretch(&mut choice.seen, &mut choice.places, &mut choice.edges);
                join(&choice.seen, &choice.places, &mut choice.joined)
            });
            time(3, &mut || {
                choice
                    .shade
                    .fill(&lens, sun, choice.seen.iter().map(Seen::lump))
            });
            time(4, &mut || choice.fill(&lens, sun, &splash, 0.004));
            least = std::array::from_fn(|k| least[k].min(spent[k]));
        }
        let [check, project, join, shade, all] = least;
        println!(
            "{} pieces {:.0} m from the start, {} in the picture, {} sheets, {} batches",
            splash.len(),
            -back[2],
            choice.ready.len(),
            choice.joined.len(),
            choice.rows.len()
        );
        println!(
            "check {check:.2}, project {project:.2} with it, join {join:.2}, shade {shade:.2}, the rest {:.2}, all {all:.2} ms",
            all - project - join - shade
        );
    }

    #[test]
    fn a_whole_sheet_has_no_drops_yet_and_drops_are_no_sheet() {
        assert_eq!(loose(2.), 0.);
        assert_eq!(loose(1.), 0.);
        assert_eq!(loose(0.), 1.);
        assert!(
            sheets(&[Particle {
                joined: 0.,
                ..patch(0, 0, 0.)
            }])
            .is_empty()
        );
    }

    #[test]
    fn unseamed_boil_renders_as_drops_and_veil_not_an_isolated_sheet() {
        let boil = Particle {
            seam: Seam::default(),
            ..patch(0, 0, 1.5)
        };
        assert!(sheets(&[boil]).is_empty());
        let projected = seen(&[boil]);
        assert_eq!(projected[0].joined, 0.);
        assert_eq!(projected[0].loose, 1.);
    }
}
