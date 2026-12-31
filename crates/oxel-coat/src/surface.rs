//! A texture over the whole surface of any shape.
//!
//! Triangles that look the same way and hang together become a chart, seen along the
//! axis that they face. The charts lie side by side in one picture of [`TILE`] by
//! [`TILE`] texels to a tile. A texel knows its place, its normal and how much of the
//! surface it covers, to the last sliver, and which others it touches and how
//! widely, also where the surface goes on in another chart. So what moves over the
//! surface never meets a seam.
use crate::Base;
use oxel_systems::math::{Vec3, add, cross, dot, norm, scale, sub};
use std::collections::{BTreeMap, HashMap};

/// Texels along a side of a tile, and in a tile.
pub const TILE: usize = 8;
pub const TEXELS: usize = TILE * TILE;
/// Smallest step of weight, kg/m² over the pitch squared. The largest is 2²⁴ of it.
pub const STEP: f64 = 1e-5;
/// No texel covers less than this share of a square of the pitch, unless there is
/// nothing beside it that could take it in.
const SLIVER: f64 = 0.35;
/// The ways out of a texel that are looked at: to the sides, edges and corners of a cube.
const WAYS: usize = 27;
/// Sine of the lowest angle over the surface under which one looks.
const LOW: f64 = 0.1;
/// Boxes along the longest side of a shape, to find what is in the way.
const BOXES: usize = 48;
/// Small charts share tiles with others in the same box, whose sides are this many tiles long.
const CLOSE: f64 = 2.;
/// Tiles in a group at most.
pub(crate) const GROUP: usize = 16;

/// One texel, in metres and in the axes of the shape.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Spot {
    pub at: [f32; 3],
    /// Away from the body, of unit length.
    pub out: [f32; 3],
    /// m². Nothing lies on a texel without any.
    pub area: f32,
}

/// Where the surface goes on from a texel.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Link {
    pub to: u32,
    /// Length of the border between the two, and the way from middle to middle, m.
    pub wide: f32,
    pub apart: f32,
    /// Unit vector along that way.
    pub way: [f32; 3],
}

/// Where all that a tile covers looks.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Front {
    /// Sum of its normals by area, m².
    pub sum: [f32; 3],
    /// The same with a length of one, and the sine of the widest angle to it. One where
    /// it looks to more than one side.
    pub out: [f32; 3],
    pub spread: f32,
    pub area: f32,
    /// Precomputed sum of `spot.area * finish.base().warms` for mixed-finish meshes.
    pub(crate) skin_warms: f32,
    /// The ways that are open for any texel of it, see [`Surface::open`].
    pub open: u32,
    /// Texels accessible from at least one direction.
    pub(crate) exposed: u64,
}

/// Tiles that lie close together, so that what is far from all of them asks only once.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Group {
    /// Middle and radius of what they cover, m, and how much that is, m².
    pub ball: ([f32; 3], f32),
    pub area: f32,
    /// How much of that looks along each axis and against it, as seen from there, m².
    pub looks: [f32; 6],
    /// Projected area along each axis and against it regardless of shelter, m².
    pub faces: [f32; 6],
    /// Its tiles in [`Surface::order`].
    pub tiles: std::ops::Range<usize>,
}

/// The finish of an individual triangle on a mixed surface.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Finish {
    Paint,
    Glass,
    Plastic,
    Steel,
    Rubber,
    /// The outside of a tyre, even when it is carried on a mixed panel.
    Tyre,
}

impl Finish {
    pub const fn base(self) -> Base {
        match self {
            Self::Paint => Base::PAINT,
            Self::Glass => Base::GLASS,
            Self::Plastic => Base::PLASTIC,
            Self::Steel => Base::STEEL,
            Self::Rubber | Self::Tyre => Base::RUBBER,
        }
    }

    /// Approximate static water contact angle, in degrees. It sets the
    /// shape of the beads, independently of how much water stays pinned.
    pub const fn angle(self) -> f32 {
        match self {
            Self::Paint => 70.,
            Self::Glass => 25.,
            Self::Plastic => 94.,
            Self::Steel => 84.,
            Self::Rubber | Self::Tyre => 103.,
        }
    }
}

/// The texture of one shape. All objects of that shape share it.
#[derive(Clone, Debug)]
pub struct Surface {
    /// Width of a texel, m.
    pub pitch: f64,
    /// Tiles along both sides of the picture.
    pub size: [usize; 2],
    /// By tile, and row by row in it.
    pub spots: Vec<Spot>,
    /// The finish that covers the largest part of each spot on mixed meshes.
    finishes: Vec<Finish>,
    /// One entry per triangle or empty for a single user-specified base.
    pub faces: Vec<Finish>,
    links: Vec<Link>,
    first: Vec<u32>,
    /// Middle and radius of what each tile covers.
    pub balls: Vec<([f32; 3], f32)>,
    /// Middle and radius of each 4×4 quarter of each tile (4 per tile).
    pub quarter_balls: Vec<([f32; 3], f32)>,
    /// Farthest extent along each local axis about a tile or quarter
    /// centre. Often negligible along one axis on a wide, flat panel.
    pub(crate) extents: Vec<[[f32; 3]; 5]>,
    pub fronts: Vec<Front>,
    /// Ways by which something can come to each texel in a straight line, one bit each,
    /// see [`way`]. Nothing lies on a texel without any: that is inside.
    pub open: Vec<u32>,
    /// The different values of that in each tile, one tile after another, and where those of
    /// each end.
    ways: (Vec<u32>, Vec<u32>),
    /// The tiles that texels of each tile have links to, besides itself.
    pub beside: Vec<Vec<u32>>,
    /// All tiles that cover something, group by group.
    pub groups: Vec<Group>,
    pub order: Vec<u32>,
    /// [`Group::looks`] of all of them.
    pub looks: [f32; 6],
    /// The box around it, and how far it goes from the origin of the shape, m.
    pub low: [f32; 3],
    pub high: [f32; 3],
    pub reach: f64,
    /// Places in the picture that belong to no texel but lie beside one, and the
    /// texel that shows there. So a picture that is smoothed has no seams.
    pub aliases: Vec<(u32, u32)>,
    /// For the three corners of each triangle, their place in the picture in texels.
    pub places: Vec<[[f32; 2]; 3]>,
    cells: Cells,
    /// How firmly each texel holds, against others: no surface is the same all over.
    /// The square root of a chance with a mean of one, in lumps of a few texels.
    pub uneven: Vec<f32>,
}

/// Width of a texel in m nearest to `wanted`: a centimetre halved or doubled a few
/// times. So weights of any two things convert without a remainder.
pub fn pitch_near(wanted: f64) -> f64 {
    0.01 * 2f64.powi((wanted / 0.01).log2().round().clamp(-4., 6.) as i32)
}

/// The bit in [`Surface::open`] of what comes from there.
#[inline]
pub fn way(from: [f32; 3]) -> u32 {
    // Halfway to the next of the 45 degrees between them.
    const HALFWAY: f32 = std::f32::consts::SQRT_2 - 1.;
    let most = from.iter().fold(1e-12f32, |m, v| m.max(v.abs()));
    let step = |v: f32| {
        if v > HALFWAY * most {
            2
        } else if v < -HALFWAY * most {
            0
        } else {
            1
        }
    };
    1 << (step(from[0]) + 3 * step(from[1]) + 9 * step(from[2]))
}
/// The ways against a stream, by which it comes to a place.
pub(crate) struct Stream {
    against: u32,
}
impl Stream {
    pub fn new(flow: [f32; 3]) -> Self {
        let most = flow.iter().fold(0_f32, |m, v| m.max(v.abs()));
        let against = (0..27).filter(|n| {
            toward(*n).is_some_and(|way| {
                let against: f32 = (0..3).map(|k| -flow[k] * way[k] as f32).sum();
                against > 1e-3 * most
            })
        });
        Self {
            against: against.fold(0, |all, n| all | 1 << n),
        }
    }
    /// Share of it that gets to a place with these open ways, 0 to 1. A flat face has half of
    /// the ways against the stream open, whether it looks into it or lies along it, and that is
    /// as good as all of them.
    pub fn reaches(&self, open: u32) -> f32 {
        let [all, free] = [self.against, self.against & open].map(|m| m.count_ones() as f32);
        if all == 0. {
            return 1.;
        }
        (2. * free / all).min(1.)
    }
}
/// The unit vector of such a bit. The one in the middle is no way.
fn toward(n: usize) -> Option<Vec3> {
    let v = [n % 3, n / 3 % 3, n / 9].map(|k| k as f64 - 1.);
    let long = norm(v);
    (long > 0.).then(|| scale(v, 1. / long))
}

/// Place of a texel of the picture in the order by tiles.
fn index(size: [usize; 2], [x, y]: [usize; 2]) -> u32 {
    let tile = y / TILE * size[0] + x / TILE;
    (tile * TEXELS + y % TILE * TILE + x % TILE) as u32
}

#[derive(Default)]
struct Chart {
    /// The side of a cube that it faces and the axis of that, how far along it the first
    /// triangle lies, m, and the lowest and the highest cell that it reaches.
    side: usize,
    axis: usize,
    deep: f64,
    low: [i64; 2],
    high: [i64; 2],
    // Slivers add their areas and moments to the same texel. Sum in grid order.
    cells: BTreeMap<[i64; 2], Cell>,
    faces: Vec<usize>,
    /// Where its lowest cell is in the picture.
    corner: [usize; 2],
}
#[derive(Clone, Copy, Default)]
struct Cell {
    largest: f32,
    face: u32,
    area: f64,
    at: Vec3,
    out: Vec3,
}

struct Face {
    corners: [Vec3; 3],
    out: Vec3,
    /// 0 to 5: the axis that it faces most, and against it.
    side: usize,
}
impl Face {
    /// On the plane of its chart, in texels.
    fn flat(&self, p: Vec3, pitch: f64) -> [f64; 2] {
        let k = self.side % 3;
        [p[(k + 1) % 3] / pitch, p[(k + 2) % 3] / pitch]
    }
    fn back(&self, [u, v]: [f64; 2], pitch: f64) -> Vec3 {
        let k = self.side % 3;
        let mut p = [0.; 3];
        p[(k + 1) % 3] = u * pitch;
        p[(k + 2) % 3] = v * pitch;
        p[k] = (dot(self.out, self.corners[0]) - dot(self.out, p)) / self.out[k];
        p
    }
    /// What of it lies in each square of the plane.
    fn cells(&self, pitch: f64) -> Vec<([i64; 2], Cell)> {
        let flat = self.corners.map(|p| self.flat(p, pitch));
        let range = |k: usize| {
            let [a, b, c] = flat.map(|p| p[k]);
            let (low, high) = (a.min(b).min(c), a.max(b).max(c));
            low.floor() as i64..=(high.ceil() as i64 - 1).max(low.floor() as i64)
        };
        let lean = self.out[self.side % 3].abs();
        let (mut shape, mut spare) = (Vec::with_capacity(8), Vec::with_capacity(8));
        let mut all = vec![];
        for v in range(1) {
            for u in range(0) {
                shape.clear();
                shape.extend(flat);
                for (k, edge, sign) in [
                    (0, u as f64, 1.),
                    (0, u as f64 + 1., -1.),
                    (1, v as f64, 1.),
                    (1, v as f64 + 1., -1.),
                ] {
                    cut(&mut shape, &mut spare, k, edge, sign);
                }
                let (area, middle) = inside(&shape);
                if area > 1e-12 {
                    let cell = Cell {
                        area: area * pitch * pitch / lean,
                        at: self.back(middle, pitch),
                        out: self.out,
                        ..Cell::default()
                    };
                    all.push(([u, v], cell));
                }
            }
        }
        all
    }
}

/// Keep the part of a shape on one side of a line (Sutherland and Hodgman 1974).
fn cut(shape: &mut Vec<[f64; 2]>, spare: &mut Vec<[f64; 2]>, k: usize, edge: f64, sign: f64) {
    spare.clear();
    for i in 0..shape.len() {
        let (a, b) = (shape[i], shape[(i + 1) % shape.len()]);
        let (da, db) = (sign * (a[k] - edge), sign * (b[k] - edge));
        if da >= 0. {
            spare.push(a);
        }
        if (da > 0. && db < 0.) || (da < 0. && db > 0.) {
            let s = da / (da - db);
            spare.push([a[0] + s * (b[0] - a[0]), a[1] + s * (b[1] - a[1])]);
        }
    }
    std::mem::swap(shape, spare);
}
/// Area and middle of a flat shape.
fn inside(shape: &[[f64; 2]]) -> (f64, [f64; 2]) {
    let Some(o) = shape.first() else {
        return (0., [0.; 2]);
    };
    let (mut area, mut middle) = (0., [0.; 2]);
    for pair in shape[1..].windows(2) {
        let [a, b] = [pair[0], pair[1]].map(|p| [p[0] - o[0], p[1] - o[1]]);
        let twice = a[0] * b[1] - a[1] * b[0];
        area += twice;
        for k in 0..2 {
            middle[k] += twice * (a[k] + b[k]) / 3.;
        }
    }
    if area == 0. {
        return (0., *o);
    }
    (
        0.5 * area.abs(),
        [o[0] + middle[0] / area, o[1] + middle[1] / area],
    )
}

impl Surface {
    /// Lay a texture over these triangles, whose corners go against the clock seen
    /// from outside. `pitch` is about the width of a texel in m, see [`pitch_near`].
    pub fn new(corners: &[[f32; 3]], triangles: &[[u32; 3]], pitch: f64) -> Self {
        Self::with_finishes(corners, triangles, pitch, Vec::new())
    }

    /// As [`Self::new`], with the material of each triangle on mixed meshes.
    /// The atlas and therefore existing saves do not move at material seams.
    pub fn with_finishes(
        corners: &[[f32; 3]],
        triangles: &[[u32; 3]],
        pitch: f64,
        finishes: Vec<Finish>,
    ) -> Self {
        assert!(finishes.is_empty() || finishes.len() == triangles.len());
        let pitch = pitch_near(pitch);
        let welded = weld(corners);
        let mut kept = vec![];
        let faces: Vec<Face> = triangles
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let corners = t.map(|c| corners[c as usize].map(f64::from));
                let twice = cross(sub(corners[1], corners[0]), sub(corners[2], corners[0]));
                let size = norm(twice);
                (size > 1e-14).then(|| {
                    kept.push(i);
                    let out = scale(twice, 1. / size);
                    let k = (0..3).fold(0, |a, b| {
                        if out[b].abs() > out[a].abs() + 1e-9 {
                            b
                        } else {
                            a
                        }
                    });
                    Face {
                        corners,
                        out,
                        side: k + if out[k] < 0. { 3 } else { 0 },
                    }
                })
            })
            .collect();
        // Neighbours over each edge.
        // Several edges can add to the same link between texels.
        let mut edges: BTreeMap<[u32; 2], Vec<usize>> = BTreeMap::new();
        for (f, &i) in kept.iter().enumerate() {
            let t = triangles[i].map(|c| welded[c as usize]);
            for k in 0..3 {
                let (a, b) = (t[k], t[(k + 1) % 3]);
                edges.entry([a.min(b), a.max(b)]).or_default().push(f);
            }
        }
        let mut beside = vec![vec![]; faces.len()];
        for all in edges.values() {
            for &a in all {
                beside[a].extend(all.iter().copied().filter(|b| *b != a));
            }
        }
        beside.iter_mut().for_each(|b| b.sort_unstable());
        let (mut charts, of) = charts(&faces, &beside, pitch);
        let size = pack(&mut charts, pitch);
        let mut surface = Self {
            pitch,
            size,
            spots: vec![Spot::default(); size[0] * size[1] * TEXELS],
            faces: finishes,
            finishes: Vec::new(),
            links: vec![],
            first: vec![],
            balls: vec![],
            quarter_balls: vec![],
            extents: vec![],
            fronts: vec![],
            open: vec![],
            ways: Default::default(),
            beside: vec![],
            groups: vec![],
            looks: [0.; 6],
            order: vec![],
            low: [f32::INFINITY; 3],
            high: [f32::NEG_INFINITY; 3],
            reach: 0.,
            aliases: vec![],
            places: vec![[[0.; 2]; 3]; triangles.len()],
            cells: Cells::default(),
            uneven: vec![],
        };
        // Who owns each cell: slivers belong to the largest beside them.
        let mut owner: HashMap<(usize, [i64; 2]), u32> = HashMap::new();
        let least = SLIVER * pitch * pitch;
        let mut sums = vec![Cell::default(); surface.spots.len()];
        for (c, chart) in charts.iter().enumerate() {
            let place = |cell: [i64; 2]| {
                let at =
                    std::array::from_fn(|k| (cell[k] - chart.low[k]) as usize + chart.corner[k]);
                index(size, at)
            };
            let of = whole(&chart.cells, least);
            for (&cell, own) in &chart.cells {
                let to = of[&cell];
                let sum = &mut sums[place(to) as usize];
                if own.largest > sum.largest {
                    sum.face = own.face;
                    sum.largest = own.largest;
                }
                sum.area += own.area;
                sum.at = add(sum.at, own.at);
                sum.out = add(sum.out, own.out);
                owner.insert((c, cell), place(to));
                if to != cell {
                    surface.aliases.push((place(cell), place(to)));
                }
            }
        }
        for (spot, sum) in surface
            .spots
            .iter_mut()
            .zip(&sums)
            .filter(|(_, s)| s.area > 0.)
        {
            *spot = Spot {
                at: scale(sum.at, 1. / sum.area).map(|v| v as f32),
                out: scale(sum.out, 1. / norm(sum.out).max(1e-30)).map(|v| v as f32),
                area: sum.area as f32,
            };
        }
        if !surface.faces.is_empty() && !kept.is_empty() {
            surface.finishes = sums
                .iter()
                .map(|s| surface.faces[kept[s.face as usize]])
                .collect();
        }
        surface.open = Things::new(&faces).open(&surface.spots, pitch, corners);
        for (spot, open) in surface.spots.iter_mut().zip(&surface.open) {
            if *open == 0 {
                spot.area = 0.;
            }
        }
        for (f, &i) in kept.iter().enumerate() {
            let chart = &charts[of[f]];
            surface.places[i] = faces[f].corners.map(|p| {
                let flat = faces[f].flat(p, pitch);
                std::array::from_fn(|k| {
                    (flat[k] - chart.low[k] as f64 + chart.corner[k] as f64) as f32
                })
            });
        }
        surface.join(&charts, &owner, &faces, &of, &edges, pitch);
        surface.finish(&charts, &owner);
        surface
    }

    pub(crate) fn finish_at(&self, spot: usize) -> Option<Finish> {
        self.finishes.get(spot).copied()
    }

    /// Local response to water and soil, or the coat's configurable base on
    /// a mesh with one finish.
    #[inline]
    pub fn base_at(&self, spot: usize, uniform: Base) -> Base {
        self.finish_at(spot).map_or(uniform, Finish::base)
    }

    /// Find who touches whom.
    fn join(
        &mut self,
        charts: &[Chart],
        owner: &HashMap<(usize, [i64; 2]), u32>,
        faces: &[Face],
        of: &[usize],
        edges: &BTreeMap<[u32; 2], Vec<usize>>,
        pitch: f64,
    ) {
        let mut wide: HashMap<[u32; 2], f64> = HashMap::new();
        let there = |i: u32| self.spots[i as usize].area > 0.;
        let mut touch = |a: u32, b: u32, w: f64| {
            if a != b && w > 0. && there(a) && there(b) {
                *wide.entry([a.min(b), a.max(b)]).or_default() += w;
            }
        };
        for (c, chart) in charts.iter().enumerate() {
            for (&[u, v], cell) in &chart.cells {
                for (k, next) in [[u + 1, v], [u, v + 1]].into_iter().enumerate() {
                    let Some(other) = chart.cells.get(&next) else {
                        continue;
                    };
                    // The border runs along the other direction, up the slope.
                    let n = scale(add(cell.out, other.out), 1.);
                    let (axis, run) = (chart.axis, (chart.axis + 2 - k) % 3);
                    let slope = n[run] / n[axis].abs().max(1e-12);
                    let filled = (cell.area.min(other.area) / (pitch * pitch)).min(1.);
                    let length = pitch * filled * (1. + slope * slope).sqrt().min(2.);
                    touch(owner[&(c, [u, v])], owner[&(c, next)], length);
                }
            }
        }
        for all in edges.values() {
            for (i, &a) in all.iter().enumerate() {
                for &b in all[i + 1..].iter().filter(|b| of[**b] != of[a]) {
                    // The edge that both have.
                    let Some([p, q]) = shared(&faces[a], &faces[b]) else {
                        continue;
                    };
                    let length = norm(sub(q, p));
                    let n = (length / (0.5 * pitch)).ceil().max(1.) as usize;
                    for i in 0..n {
                        let at = add(p, scale(sub(q, p), (i as f64 + 0.5) / n as f64));
                        let find = |f: usize| {
                            let face = &faces[f];
                            let middle =
                                scale(face.corners.into_iter().fold([0.; 3], add), 1. / 3.);
                            // From the edge a little into the triangle.
                            (0..4).find_map(|i| {
                                let into = [1e-6, 0.05, 0.3, 0.9][i];
                                let p = add(at, scale(sub(middle, at), into));
                                let cell = face.flat(p, pitch).map(|v| v.floor() as i64);
                                owner.get(&(of[f], cell)).copied()
                            })
                        };
                        if let (Some(a), Some(b)) = (find(a), find(b)) {
                            touch(a, b, length / n as f64);
                        }
                    }
                }
            }
        }
        let mut all: Vec<([u32; 2], f64)> = wide.into_iter().collect();
        all.sort_unstable_by_key(|(pair, _)| *pair);
        let mut count = vec![0u32; self.spots.len() + 1];
        for ([a, b], _) in &all {
            count[*a as usize + 1] += 1;
            count[*b as usize + 1] += 1;
        }
        for i in 1..count.len() {
            count[i] += count[i - 1];
        }
        let none = Link {
            to: 0,
            wide: 0.,
            apart: 0.,
            way: [0.; 3],
        };
        self.links = vec![none; 2 * all.len()];
        let mut next = count.clone();
        for ([a, b], w) in all {
            for (from, to) in [(a, b), (b, a)] {
                let [p, q] = [from, to].map(|i| self.spots[i as usize].at.map(f64::from));
                let apart = norm(sub(q, p)).max(0.1 * pitch);
                self.links[next[from as usize] as usize] = Link {
                    to,
                    wide: w as f32,
                    apart: apart as f32,
                    way: scale(sub(q, p), 1. / apart).map(|v| v as f32),
                };
                next[from as usize] += 1;
            }
        }
        self.first = count;
    }

    fn finish(&mut self, charts: &[Chart], owner: &HashMap<(usize, [i64; 2]), u32>) {
        self.cells = Cells::new(&self.spots, 4. * self.pitch);
        // What shows just outside of a chart: the surface beyond, or the rim again.
        for (c, chart) in charts.iter().enumerate() {
            for v in chart.low[1] - 1..=chart.high[1] + 1 {
                for u in chart.low[0] - 1..=chart.high[0] + 1 {
                    if chart.cells.contains_key(&[u, v]) {
                        continue;
                    }
                    let Some(near) = around([u, v])
                        .into_iter()
                        .find(|n| chart.cells.contains_key(n))
                    else {
                        continue;
                    };
                    let rim = owner[&(c, near)];
                    let spot = self.spots[rim as usize];
                    let mut beyond = spot.at.map(f64::from);
                    let off = [u - near[0], v - near[1]];
                    beyond[(chart.axis + 1) % 3] += off[0] as f64 * self.pitch;
                    beyond[(chart.axis + 2) % 3] += off[1] as f64 * self.pitch;
                    let out = spot.out.map(f64::from);
                    let lift = dot(sub(beyond, spot.at.map(f64::from)), out);
                    beyond = sub(beyond, scale(out, lift));
                    let shows = self
                        .near(beyond, 1.5 * self.pitch)
                        .filter(|i| dot(self.spots[*i as usize].out.map(f64::from), out) > 0.7)
                        .unwrap_or(rim);
                    let at = [0, 1]
                        .map(|k| ([u, v][k] - chart.low[k]) as isize + chart.corner[k] as isize);
                    let at = at.map(|v| v as usize);
                    self.aliases.push((index(self.size, at), shows));
                }
            }
        }
        self.aliases.sort_unstable();
        self.beside = (0..self.tiles())
            .map(|tile| {
                let own = tile * TEXELS..(tile + 1) * TEXELS;
                let links = own.flat_map(|spot| self.links(spot));
                let mut others: Vec<u32> = links
                    .map(|l| l.to / TEXELS as u32)
                    .filter(|t| *t as usize != tile)
                    .collect();
                others.sort_unstable();
                others.dedup();
                others
            })
            .collect();
        self.balls = self
            .spots
            .as_chunks::<TEXELS>()
            .0
            .iter()
            .map(|tile| {
                let there: Vec<Vec3> = tile
                    .iter()
                    .filter(|s| s.area > 0.)
                    .map(|s| s.at.map(f64::from))
                    .collect();
                let n = there.len().max(1) as f64;
                let middle = scale(there.iter().copied().fold([0.; 3], add), 1. / n);
                let reach = there
                    .iter()
                    .map(|p| norm(sub(*p, middle)))
                    .fold(0., f64::max);
                (middle.map(|v| v as f32), reach as f32)
            })
            .collect();
        self.quarter_balls = self
            .spots
            .as_chunks::<TEXELS>()
            .0
            .iter()
            .flat_map(|tile| {
                (0..4).map(move |q| {
                    let mut sum = [0.; 3];
                    let mut pts = [[0.; 3]; 16];
                    let mut n = 0usize;
                    for k in 0..16 {
                        let i = q / 2 * 32 + q % 2 * 4 + k / 4 * 8 + k % 4;
                        if tile[i].area > 0. {
                            let p = tile[i].at.map(f64::from);
                            sum = add(sum, p);
                            pts[n] = p;
                            n += 1;
                        }
                    }
                    if n == 0 {
                        return ([0.; 3], -1.);
                    }
                    let middle = scale(sum, 1. / n as f64);
                    let reach = pts[..n]
                        .iter()
                        .map(|p| norm(sub(*p, middle)))
                        .fold(0., f64::max);
                    (middle.map(|v| v as f32), reach as f32)
                })
            })
            .collect();
        self.extents = self
            .spots
            .as_chunks::<TEXELS>()
            .0
            .iter()
            .enumerate()
            .map(|(t, tile)| {
                let mut extents = [[0_f32; 3]; 5];
                for (i, spot) in tile.iter().enumerate() {
                    if spot.area == 0. {
                        continue;
                    }
                    let q = i / 32 * 2 + i % 8 / 4;
                    for (j, center) in [
                        (0, self.balls[t].0),
                        (q + 1, self.quarter_balls[4 * t + q].0),
                    ] {
                        for k in 0..3 {
                            extents[j][k] = extents[j][k].max((spot.at[k] - center[k]).abs());
                        }
                    }
                }
                extents
            })
            .collect();
        self.fronts = self
            .spots
            .as_chunks::<TEXELS>()
            .0
            .iter()
            .zip(self.open.as_chunks::<TEXELS>().0)
            .enumerate()
            .map(|(t, (tile, open))| {
                let skin_warms = if self.finishes.is_empty() {
                    0.
                } else {
                    let first = t * TEXELS;
                    tile.iter()
                        .enumerate()
                        .map(|(i, s)| s.area * self.finishes[first + i].base().warms)
                        .sum()
                };
                Front {
                    skin_warms,
                    open: open.iter().fold(0, |all, one| all | one),
                    exposed: open
                        .iter()
                        .enumerate()
                        .fold(0, |all, (i, bits)| all | (u64::from(*bits != 0) << i)),
                    ..front(tile)
                }
            })
            .collect();
        self.gather_ways();
        self.uneven = self
            .spots
            .iter()
            .map(|s| patchy(s.at, self.pitch as f32))
            .collect();
        for spot in self.spots.iter().filter(|s| s.area > 0.) {
            self.low = std::array::from_fn(|k| self.low[k].min(spot.at[k]));
            self.high = std::array::from_fn(|k| self.high[k].max(spot.at[k]));
            self.reach = self.reach.max(norm(spot.at.map(f64::from)));
        }
        let mut order: Vec<u32> = (0..self.tiles() as u32)
            .filter(|t| self.fronts[*t as usize].area > 0.)
            .collect();
        self.gather(&mut order, 0);
        self.order = order;
    }
    /// Part tiles in halves along the longest side of the box around them until they are
    /// few enough for a group.
    fn gather(&mut self, tiles: &mut [u32], start: usize) {
        let ball = |t: &u32| self.balls[*t as usize];
        let far = [f32::INFINITY; 3];
        let low = tiles
            .iter()
            .fold(far, |a, t| std::array::from_fn(|k| a[k].min(ball(t).0[k])));
        let high = tiles.iter().fold(far.map(|v| -v), |a, t| {
            std::array::from_fn(|k| a[k].max(ball(t).0[k]))
        });
        if tiles.len() > GROUP {
            let long = |k: usize| high[k] - low[k];
            let k = (0..3).fold(0, |a, b| if long(b) > long(a) { b } else { a });
            tiles.sort_by(|a, b| ball(a).0[k].total_cmp(&ball(b).0[k]).then(a.cmp(b)));
            // Whole groups on one side.
            let half = (tiles.len() / 2).next_multiple_of(GROUP);
            let (left, right) = tiles.split_at_mut(half);
            self.gather(left, start);
            self.gather(right, start + half);
        } else if !tiles.is_empty() {
            let middle: [f32; 3] = std::array::from_fn(|k| 0.5 * (low[k] + high[k]));
            let off = |t: &u32| {
                let (at, reach) = ball(t);
                let off: f32 = (0..3).map(|k| (at[k] - middle[k]).powi(2)).sum();
                off.sqrt() + reach
            };
            let mut looks = [0.; 6];
            let mut faces = [0.; 6];
            for front in tiles.iter().map(|t| &self.fronts[*t as usize]) {
                for (side, (sum, face)) in looks.iter_mut().zip(&mut faces).enumerate() {
                    let mut out = [0.; 3];
                    out[side / 2] = [1., -1.][side % 2];
                    let proj = (front.sum[side / 2] * out[side / 2]).max(0.);
                    *face += proj;
                    if front.open & way(out) != 0 {
                        *sum += proj;
                    }
                }
            }
            for (sum, own) in self.looks.iter_mut().zip(looks) {
                *sum += own;
            }
            self.groups.push(Group {
                looks,
                faces,
                ball: (middle, tiles.iter().map(off).fold(0., f32::max)),
                area: tiles.iter().map(|t| self.fronts[*t as usize].area).sum(),
                tiles: start..start + tiles.len(),
            });
        }
    }

    /// Weight of the smallest step in kg on any texel of this surface.
    pub fn unit(&self) -> f64 {
        STEP * self.pitch * self.pitch
    }
    fn gather_ways(&mut self) {
        self.ways = Default::default();
        for open in self.open.as_chunks::<TEXELS>().0 {
            let mut some: Vec<u32> = open.iter().copied().filter(|open| *open != 0).collect();
            some.sort_unstable();
            some.dedup();
            self.ways.0.extend(some);
            self.ways.1.push(self.ways.0.len() as u32);
        }
    }
    /// The different [open](Self::open) ways of the texels of a tile.
    pub(crate) fn ways(&self, tile: usize) -> &[u32] {
        let (ways, ends) = &self.ways;
        let first = tile.checked_sub(1).map_or(0, |before| ends[before]);
        &ways[first as usize..ends[tile] as usize]
    }
    pub fn tiles(&self) -> usize {
        self.size[0] * self.size[1]
    }
    /// Side of the picture in texels.
    pub fn texels(&self) -> [usize; 2] {
        self.size.map(|v| v * TILE)
    }
    #[inline]
    pub fn links(&self, spot: usize) -> &[Link] {
        &self.links[self.first[spot] as usize..self.first[spot + 1] as usize]
    }
    /// m².
    pub fn area(&self) -> f64 {
        self.spots.iter().map(|s| f64::from(s.area)).sum()
    }
    /// Whether this surface carries per-spot finishes instead of one uniform base.
    #[inline]
    pub(crate) fn has_finishes(&self) -> bool {
        !self.finishes.is_empty()
    }
    /// Whether a texel can lie within four times [`Self::pitch`] of a place. Costs next to
    /// nothing.
    #[inline]
    pub fn crowds(&self, at: Vec3) -> bool {
        let bit = self.cells.bit(self.cells.of(at));
        bit.is_some_and(|bit| self.cells.beside[bit / 64] >> (bit % 64) & 1 == 1)
    }
    /// Nearest texel within `reach <= self.cells.side` when `crowds(at)` was already verified.
    #[inline]
    pub(crate) fn near_crowded(&self, at: Vec3, reach: f64) -> Option<u32> {
        let [lo, hi] = [-reach, reach].map(|r| self.cells.of(at.map(|v| v + r)));
        let low: [i32; 3] = std::array::from_fn(|k| lo[k].max(self.cells.corner[k]));
        let high: [i32; 3] =
            std::array::from_fn(|k| hi[k].min(self.cells.corner[k] + self.cells.count[k] - 1));
        if low[0] > high[0] || low[1] > high[1] || low[2] > high[2] {
            return None;
        }
        let mut best = None;
        let mut best_d2 = reach * reach;
        for x in low[0]..=high[0] {
            for y in low[1]..=high[1] {
                for p in self.cells.row([x, y, low[2]], high[2]) {
                    p.consider(at, &mut best, &mut best_d2);
                }
            }
        }
        best
    }
    /// Exact slab intersection of segment `origin + t * dir` (`t` in `[t_min, t_max]`)
    /// against this surface's bounding box padded by `pad`, m.
    #[inline]
    pub fn hits_box(
        &self,
        origin: Vec3,
        dir: Vec3,
        mut t_min: f64,
        mut t_max: f64,
        pad: f64,
    ) -> Option<[f64; 2]> {
        for k in 0..3 {
            let lo = f64::from(self.low[k]) - pad;
            let hi = f64::from(self.high[k]) + pad;
            let d = dir[k];
            if d.abs() < 1e-12 {
                if origin[k] < lo || origin[k] > hi {
                    return None;
                }
            } else {
                let inv = 1. / d;
                let mut a = (lo - origin[k]) * inv;
                let mut b = (hi - origin[k]) * inv;
                if a > b {
                    std::mem::swap(&mut a, &mut b);
                }
                t_min = t_min.max(a);
                t_max = t_max.min(b);
                if t_min > t_max {
                    return None;
                }
            }
        }
        Some([t_min, t_max])
    }
    /// All texels whose middle is no farther than `reach` from a point, m.
    pub fn within(&self, at: Vec3, reach: f64) -> impl Iterator<Item = u32> + '_ {
        let r2 = reach * reach;
        let outside = (0..3).any(|k| {
            at[k] < f64::from(self.low[k]) - reach || at[k] > f64::from(self.high[k]) + reach
        });
        let skip = reach < 0. || outside || (reach <= self.cells.side && !self.crowds(at));
        let [low, high] = if skip {
            [[1; 3], [0; 3]]
        } else {
            let [lo, hi] = [-reach, reach].map(|r| self.cells.of(at.map(|v| v + r)));
            [
                std::array::from_fn(|k| lo[k].max(self.cells.corner[k])),
                std::array::from_fn(|k| hi[k].min(self.cells.corner[k] + self.cells.count[k] - 1)),
            ]
        };
        (low[0]..=high[0])
            .flat_map(move |x| (low[1]..=high[1]).map(move |y| [x, y]))
            .flat_map(move |[x, y]| self.cells.row([x, y, low[2]], high[2]))
            .filter_map(move |p| (p.distance2(at) <= r2).then_some(p.spot))
    }
    /// The nearest of those.
    pub fn near(&self, at: Vec3, reach: f64) -> Option<u32> {
        let side = self.cells.side;
        if side <= 0.
            || reach < 0.
            || (0..3).any(|k| {
                at[k] < f64::from(self.low[k]) - reach || at[k] > f64::from(self.high[k]) + reach
            })
            || (reach <= side && !self.crowds(at))
        {
            return None;
        }
        let center = self.cells.of(at);
        let [lo, hi] = [-reach, reach].map(|r| self.cells.of(at.map(|v| v + r)));
        let low: [i32; 3] = std::array::from_fn(|k| lo[k].max(self.cells.corner[k]));
        let high: [i32; 3] =
            std::array::from_fn(|k| hi[k].min(self.cells.corner[k] + self.cells.count[k] - 1));
        if (0..3).any(|k| low[k] > high[k]) {
            return None;
        }
        let max_shell = (0..3).fold(0, |m, k| {
            m.max((center[k] - low[k]).abs())
                .max((high[k] - center[k]).abs())
        });
        let mut best = None;
        let mut best_d2 = reach * reach;
        if max_shell <= 1 {
            for x in low[0]..=high[0] {
                for y in low[1]..=high[1] {
                    for p in self.cells.row([x, y, low[2]], high[2]) {
                        p.consider(at, &mut best, &mut best_d2);
                    }
                }
            }
            return best;
        }
        let cell_d2 = |cell: [i32; 3]| -> f64 {
            let mut sum = 0.;
            for k in 0..3 {
                let lo = f64::from(cell[k]) * side;
                let hi = lo + side;
                let d = if at[k] < lo {
                    lo - at[k]
                } else if at[k] > hi {
                    at[k] - hi
                } else {
                    0.
                };
                sum += d * d;
            }
            sum
        };
        for shell in 0..=max_shell {
            if best.is_some() && shell > 0 {
                // Closest possible point on any cube at Chebyshev distance `shell`.
                let mut min_axis = f64::INFINITY;
                for k in 0..3 {
                    let lo = f64::from(center[k] - shell + 1) * side;
                    let hi = f64::from(center[k] + shell) * side;
                    min_axis = min_axis.min((at[k] - lo).max(0.)).min((hi - at[k]).max(0.));
                }
                if min_axis * min_axis > best_d2 {
                    break;
                }
            }
            let x0 = (center[0] - shell).max(low[0]);
            let x1 = (center[0] + shell).min(high[0]);
            let y0 = (center[1] - shell).max(low[1]);
            let y1 = (center[1] + shell).min(high[1]);
            let z0 = (center[2] - shell).max(low[2]);
            let z1 = (center[2] + shell).min(high[2]);
            for x in x0..=x1 {
                let bx = (x - center[0]).abs() == shell;
                for y in y0..=y1 {
                    let by = bx || (y - center[1]).abs() == shell;
                    for z in z0..=z1 {
                        if !by && (z - center[2]).abs() != shell {
                            continue;
                        }
                        let cell = [x, y, z];
                        if cell_d2(cell) > best_d2 {
                            continue;
                        }
                        for p in self.cells.row(cell, z) {
                            p.consider(at, &mut best, &mut best_d2);
                        }
                    }
                }
            }
        }
        best
    }
}

/// Keep the coordinates with the index so that a miss need not fetch
/// a texel, its normal and its area from another part of the texture.
#[derive(Clone, Copy, Debug)]
struct Point {
    at: [f32; 3],
    spot: u32,
}

impl Point {
    #[inline]
    fn distance2(&self, at: Vec3) -> f64 {
        let dx = f64::from(self.at[0]) - at[0];
        let dy = f64::from(self.at[1]) - at[1];
        let dz = f64::from(self.at[2]) - at[2];
        dx * dx + dy * dy + dz * dz
    }
    #[inline]
    fn consider(&self, at: Vec3, best: &mut Option<u32>, limit: &mut f64) {
        let d2 = self.distance2(at);
        if d2 < *limit || (d2 == *limit && best.is_none_or(|old| self.spot < old)) {
            *limit = d2;
            *best = Some(self.spot);
        }
    }
}

/// The texels by where they are, in cubes. Only cubes that hold some take room.
#[derive(Clone, Debug, Default)]
struct Cells {
    side: f64,
    /// The lowest one, and how many there are along each axis.
    corner: [i32; 3],
    count: [i32; 3],
    /// Which hold a texel and which do so or lie beside one that does, one bit each, and how
    /// many hold one before each word of the first.
    held: Vec<u64>,
    beside: Vec<u64>,
    before: Vec<u32>,
    /// For each that does, where its texels begin.
    first: Vec<u32>,
    texels: Vec<Point>,
}
impl Cells {
    fn new(spots: &[Spot], side: f64) -> Self {
        let mut cells = Self {
            side,
            ..Self::default()
        };
        let mut all: Vec<([i32; 3], u32)> = (0..)
            .zip(spots)
            .filter(|(_, s)| s.area > 0.)
            .map(|(i, s)| (cells.of(s.at.map(f64::from)), i))
            .collect();
        if all.is_empty() {
            return cells;
        }
        let ends = |pick: fn(i32, i32) -> i32, from: i32| {
            let all = all.iter();
            all.fold([from; 3], |a, (c, _)| {
                std::array::from_fn(|k| pick(a[k], c[k]))
            })
        };
        let [low, high] = [ends(i32::min, i32::MAX), ends(i32::max, i32::MIN)];
        cells.corner = low.map(|v| v - 1);
        cells.count = std::array::from_fn(|k| high[k] - low[k] + 3);
        let count: usize = cells.count.iter().map(|n| *n as usize).product();
        cells.held = vec![0; count.div_ceil(64)];
        cells.beside = cells.held.clone();
        all.sort_unstable_by_key(|(cell, i)| (cells.bit(*cell), *i));
        for run in all.chunk_by(|a, b| a.0 == b.0) {
            let [x, y, z] = run[0].0;
            cells.first.push(cells.texels.len() as u32);
            cells.texels.extend(run.iter().map(|&(_, spot)| Point {
                at: spots[spot as usize].at,
                spot,
            }));
            for n in 0..27 {
                let near = [x + n % 3 - 1, y + n / 3 % 3 - 1, z + n / 9 - 1];
                if let Some(bit) = cells.bit(near) {
                    cells.beside[bit / 64] |= 1 << (bit % 64);
                    if near == [x, y, z] {
                        cells.held[bit / 64] |= 1 << (bit % 64);
                    }
                }
            }
        }
        cells.first.push(cells.texels.len() as u32);
        let mut sum = 0;
        cells.before = Vec::with_capacity(cells.held.len());
        for word in &cells.held {
            cells.before.push(sum);
            sum += word.count_ones();
        }
        cells
    }
    #[inline]
    fn of(&self, at: Vec3) -> [i32; 3] {
        at.map(|v| (v / self.side).floor() as i32)
    }
    #[inline]
    fn bit(&self, cell: [i32; 3]) -> Option<usize> {
        let at: [i32; 3] = std::array::from_fn(|k| cell[k] - self.corner[k]);
        let inside = (0..3).all(|k| (0..self.count[k]).contains(&at[k]));
        let [x, y, z] = at.map(|v| v as usize);
        let [_, high, deep] = self.count.map(|n| n as usize);
        inside.then(|| z + deep * (y + high * x))
    }
    /// A whole run along z in the historical x, y, z, spot order.
    /// Rank the two ends only, regardless of the number of empty cells.
    #[inline]
    fn row(&self, cell: [i32; 3], last: i32) -> &[Point] {
        let Some(start) = self.bit(cell) else {
            return &[];
        };
        let last = last.min(self.corner[2] + self.count[2] - 1);
        if last < cell[2] {
            return &[];
        }
        let end = start + (last - cell[2]) as usize;
        let rank = |bit: usize, mask: u64| {
            self.before[bit / 64] + (self.held[bit / 64] & mask).count_ones()
        };
        let a = rank(start, (1 << (start % 64)) - 1);
        let b = rank(end, u64::MAX >> (63 - end % 64));
        &self.texels[self.first[a as usize] as usize..self.first[b as usize] as usize]
    }
}

/// Which cell each one belongs to, so that none has less than `least`: a sliver goes to
/// the largest beside it, as often as it takes.
fn whole(cells: &BTreeMap<[i64; 2], Cell>, least: f64) -> HashMap<[i64; 2], [i64; 2]> {
    let mut of: HashMap<_, _> = cells.keys().map(|c| (*c, *c)).collect();
    let mut areas: HashMap<_, _> = cells.iter().map(|(c, cell)| (*c, cell.area)).collect();
    let mut small: Vec<_> = areas
        .iter()
        .filter(|a| *a.1 < least)
        .map(|a| (*a.1, *a.0))
        .collect();
    small.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let root = |of: &HashMap<[i64; 2], [i64; 2]>, mut c: [i64; 2]| {
        while of[&c] != c {
            c = of[&c];
        }
        c
    };
    for (_, cell) in small {
        let own = root(&of, cell);
        if areas[&own] >= least {
            continue;
        }
        let best = around(cell)
            .into_iter()
            .filter(|n| cells.contains_key(n) && root(&of, *n) != own)
            // By what lies right beside it, or slivers would gather along an edge.
            .max_by(|a, b| cells[a].area.total_cmp(&cells[b].area).then(a.cmp(b)))
            .map(|n| root(&of, n));
        if let Some(best) = best {
            of.insert(own, best);
            let more = areas[&own];
            areas.entry(best).and_modify(|a| *a += more);
        }
    }
    cells.keys().map(|c| (*c, root(&of, *c))).collect()
}

fn around([u, v]: [i64; 2]) -> [[i64; 2]; 8] {
    [
        [u - 1, v],
        [u + 1, v],
        [u, v - 1],
        [u, v + 1],
        [u - 1, v - 1],
        [u + 1, v - 1],
        [u - 1, v + 1],
        [u + 1, v + 1],
    ]
}

/// One number for all corners at the same place.
fn weld(corners: &[[f32; 3]]) -> Vec<u32> {
    let mut seen = HashMap::new();
    corners
        .iter()
        .enumerate()
        .map(|(i, p)| {
            let key = p.map(|v| (f64::from(v) * 1e5).round() as i64);
            *seen.entry(key).or_insert(i as u32)
        })
        .collect()
}

/// All triangles of a shape in boxes, to find what is in the way of something.
struct Things<'a> {
    faces: &'a [Face],
    low: Vec3,
    size: f64,
    count: [usize; 3],
    first: Vec<u32>,
    all: Vec<u32>,
    #[cfg(test)]
    rays: std::sync::atomic::AtomicUsize,
}
impl<'a> Things<'a> {
    fn new(faces: &'a [Face]) -> Self {
        let corners = || faces.iter().flat_map(|f| f.corners);
        let far = [f64::INFINITY; 3];
        let low = corners().fold(far, |a, b| std::array::from_fn(|k| a[k].min(b[k])));
        let high = corners().fold(far.map(|v| -v), |a, b| {
            std::array::from_fn(|k| a[k].max(b[k]))
        });
        let long = (0..3).map(|k| high[k] - low[k]).fold(0., f64::max);
        let size = (long / BOXES as f64).max(1e-6);
        let mut new = Self {
            faces,
            low,
            size,
            count: [0, 1, 2].map(|k| ((high[k] - low[k]).max(0.) / size) as usize + 1),
            first: vec![],
            all: vec![],
            #[cfg(test)]
            rays: Default::default(),
        };
        // Every box that the box around a triangle meets.
        let mut pairs = vec![];
        for (f, face) in faces.iter().enumerate() {
            let [a, b, c] = face.corners;
            let least = new.cell(std::array::from_fn(|k| a[k].min(b[k]).min(c[k])));
            let most = new.cell(std::array::from_fn(|k| a[k].max(b[k]).max(c[k])));
            for z in least[2]..=most[2] {
                for y in least[1]..=most[1] {
                    pairs.extend((least[0]..=most[0]).map(|x| (new.index([x, y, z]), f as u32)));
                }
            }
        }
        pairs.sort_unstable();
        new.first = vec![0; new.count.iter().product::<usize>() + 1];
        pairs.iter().for_each(|(b, _)| new.first[b + 1] += 1);
        for i in 1..new.first.len() {
            new.first[i] += new.first[i - 1];
        }
        new.all = pairs.into_iter().map(|(_, f)| f).collect();
        new
    }
    fn cell(&self, p: Vec3) -> [usize; 3] {
        std::array::from_fn(|k| {
            (((p[k] - self.low[k]) / self.size).max(0.) as usize).min(self.count[k] - 1)
        })
    }
    fn index(&self, [x, y, z]: [usize; 3]) -> usize {
        (z * self.count[1] + y) * self.count[0] + x
    }
    /// Whether a triangle is in the way from a place to far away (Amanatides and Woo
    /// 1987, Möller and Trumbore 1997).
    fn hides(&self, from: Vec3, way: Vec3) -> bool {
        #[cfg(test)]
        self.rays.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut cell = self.cell(from);
        let mut next: Vec3 = std::array::from_fn(|k| {
            let edge = self.low[k] + (cell[k] + usize::from(way[k] > 0.)) as f64 * self.size;
            if way[k] == 0. {
                f64::INFINITY
            } else {
                (edge - from[k]) / way[k]
            }
        });
        loop {
            let i = self.index(cell);
            let there = &self.all[self.first[i] as usize..self.first[i + 1] as usize];
            if there
                .iter()
                .any(|f| meets(&self.faces[*f as usize], from, way))
            {
                return true;
            }
            let k = (0..3).fold(0, |a, b| if next[b] < next[a] { b } else { a });
            let on = cell[k] as isize + if way[k] > 0. { 1 } else { -1 };
            if on < 0 || on as usize >= self.count[k] {
                return false;
            }
            cell[k] = on as usize;
            next[k] += self.size / way[k].abs();
        }
    }
    /// The open ways of all texels.
    fn open(&self, spots: &[Spot], pitch: f64, corners: &[[f32; 3]]) -> Vec<u32> {
        let ways: [_; WAYS] = std::array::from_fn(toward);
        // For small meshes such as trunk links it costs less to test all
        // the vertices once than to follow a ray through each open way.
        let hull = (corners.len() <= 256)
            .then(|| corners.iter().map(|p| p.map(f64::from)).collect::<Vec<_>>());
        let look = |spot: &Spot| {
            if spot.area <= 0. {
                return 0;
            }
            let out = spot.out.map(f64::from);
            // From a little above it, since a texel can lie below the edge of a triangle.
            let from = add(spot.at.map(f64::from), scale(out, 0.25 * pitch));
            // Every triangle lies behind this plane if its corners do.
            // Every ray leaves it in the other direction, even at LOW.
            let outside = hull.as_ref().is_some_and(|points| {
                let limit = dot(from, out);
                points.iter().all(|p| dot(*p, out) < limit)
            });
            (0..WAYS).fold(0, |all, n| {
                // One that comes in low can be nearest to a way from just below.
                let clear = ways[n].is_some_and(|way| {
                    let up = dot(way, out);
                    let low = (LOW - up).max(0.);
                    let ray = add(way, scale(out, low));
                    up > -0.5 && ((outside && dot(ray, out) >= 0.) || !self.hides(from, ray))
                });
                all | u32::from(clear) << n
            })
        };
        if spots.len() <= 4096 {
            return spots.iter().map(look).collect();
        }
        let threads = std::thread::available_parallelism().map_or(1, |n| n.get().min(4));
        let each = spots.len().div_ceil(threads).max(4096);
        std::thread::scope(|s| {
            let parts: Vec<_> = spots
                .chunks(each)
                .map(|part| s.spawn(move || part.iter().map(look).collect::<Vec<_>>()))
                .collect();
            let done = parts.into_iter().flat_map(|p| match p.join() {
                Ok(part) => part,
                Err(panic) => std::panic::resume_unwind(panic),
            });
            done.collect()
        })
    }
}

#[test]
fn an_outside_face_needs_no_shadow_rays() {
    let floor = Face {
        corners: [[-1., -1., 0.], [1., -1., 0.], [0., 1., 0.]],
        out: [0., 0., 1.],
        side: 2,
    };
    let place = Spot {
        at: [0.; 3],
        out: [0., 0., 1.],
        area: 1.,
    };
    let mut faces = vec![floor];
    let floor = Things::new(&faces);
    let corners = |faces: &[Face]| {
        faces
            .iter()
            .flat_map(|f| f.corners.map(|p| p.map(|v| v as f32)))
            .collect::<Vec<_>>()
    };
    let clear = floor.open(&[place], 0.05, &corners(&faces))[0];
    assert_eq!(floor.rays.into_inner(), 0);
    assert_ne!(clear & way([0., 0., 1.]), 0);
    faces.push(Face {
        corners: faces[0].corners.map(|p| add(p, [0., 0., 0.2])),
        out: [0., 0., -1.],
        side: 5,
    });
    let roof = Things::new(&faces);
    let covered = roof.open(&[place], 0.05, &corners(&faces))[0];
    assert!(roof.rays.into_inner() > 0);
    assert_eq!(covered & way([0., 0., 1.]), 0);
}

#[test]
fn a_curved_skin_keeps_every_open_direction() {
    let mesh = crate::shapes::Mesh::drum(0.2, 1.2, 0.2);
    let surface = Surface::new(&mesh.corners, &mesh.triangles, 0.05);
    let faces: Vec<_> = mesh
        .triangles
        .iter()
        .map(|t| Face {
            corners: t.map(|i| mesh.corners[i as usize].map(f64::from)),
            out: [0.; 3],
            side: 0,
        })
        .collect();
    let things = Things::new(&faces);
    let expected = surface.spots.iter().map(|spot| {
        if spot.area <= 0. {
            return 0;
        }
        let out = spot.out.map(f64::from);
        let from = add(spot.at.map(f64::from), scale(out, 0.25 * surface.pitch));
        (0..WAYS).fold(0, |mask, i| {
            let clear = toward(i).is_some_and(|v| {
                let up = dot(v, out);
                up > -0.5 && !things.hides(from, add(v, scale(out, (LOW - up).max(0.))))
            });
            mask | u32::from(clear) << i
        })
    });
    assert!(expected.eq(surface.open.iter().copied()));
}

fn meets(face: &Face, from: Vec3, way: Vec3) -> bool {
    let [a, b, c] = face.corners;
    let (ab, ac) = (sub(b, a), sub(c, a));
    let p = cross(way, ac);
    let volume = dot(ab, p);
    if volume.abs() < 1e-15 {
        return false;
    }
    let to = sub(from, a);
    let u = dot(to, p) / volume;
    let q = cross(to, ab);
    let v = dot(way, q) / volume;
    u >= 0. && v >= 0. && u + v <= 1. && dot(ac, q) / volume > 1e-9
}

/// The two corners that both triangles have.
fn shared(a: &Face, b: &Face) -> Option<[Vec3; 2]> {
    let same = |p: &Vec3| b.corners.iter().any(|q| norm(sub(*p, *q)) < 2e-5);
    let mut both = a.corners.into_iter().filter(same);
    Some([both.next()?, both.next()?])
}

/// Gather triangles that hang together and face the same way, as long as they do not
/// come to lie over each other. Also returns the chart of each triangle.
fn charts(faces: &[Face], beside: &[Vec<usize>], pitch: f64) -> (Vec<Chart>, Vec<usize>) {
    let mut of = vec![usize::MAX; faces.len()];
    let mut charts: Vec<Chart> = vec![];
    for seed in 0..faces.len() {
        if of[seed] != usize::MAX {
            continue;
        }
        let axis = faces[seed].side % 3;
        let mut chart = Chart {
            side: faces[seed].side,
            axis,
            deep: faces[seed].corners[0][axis],
            low: [i64::MAX; 2],
            high: [i64::MIN; 2],
            ..Chart::default()
        };
        let mut next = std::collections::VecDeque::from([seed]);
        while let Some(f) = next.pop_front() {
            if of[f] != usize::MAX || faces[f].side != faces[seed].side {
                continue;
            }
            let cells = faces[f].cells(pitch);
            // Neither over nor right beside another part that is far above or below.
            let clear = cells.iter().all(|(cell, new)| {
                let near = std::iter::once(*cell).chain(around(*cell));
                near.filter_map(|n| chart.cells.get(&n))
                    .all(|old| (old.at[axis] / old.area - new.at[axis]).abs() < 4. * pitch)
            });
            if !clear {
                continue;
            }
            of[f] = charts.len();
            chart.faces.push(f);
            for (cell, new) in cells {
                let sum = chart.cells.entry(cell).or_default();
                if new.area as f32 > sum.largest {
                    sum.face = f as u32;
                    sum.largest = new.area as f32;
                }
                sum.area += new.area;
                sum.at = add(sum.at, scale(new.at, new.area));
                sum.out = add(sum.out, scale(new.out, new.area));
                for k in 0..2 {
                    chart.low[k] = chart.low[k].min(cell[k]);
                    chart.high[k] = chart.high[k].max(cell[k]);
                }
            }
            next.extend(beside[f].iter().copied());
        }
        // A sliver without any area still needs a place.
        if chart.cells.is_empty() {
            (chart.low, chart.high) = ([0; 2], [0; 2]);
        }
        charts.push(chart);
    }
    (charts, of)
}

/// Give every chart its place in one picture, and return how many tiles that has along both
/// sides. Large charts have tiles of their own. Small ones share theirs with others that lie
/// close by and look the same way, so what a tile covers is in one place.
fn pack(charts: &mut [Chart], pitch: f64) -> [usize; 2] {
    let sizes: Vec<[usize; 2]> = charts
        .iter()
        .map(|c| [0, 1].map(|k| (c.high[k] - c.low[k]) as usize + 3))
        .collect();
    let mut near: BTreeMap<([i64; 3], usize), Vec<usize>> = BTreeMap::new();
    let mut blocks: Vec<Vec<usize>> = vec![];
    for (i, chart) in charts.iter().enumerate() {
        if sizes[i][0].max(sizes[i][1]) >= 2 * TILE {
            blocks.push(vec![i]);
            continue;
        }
        // By the middle of its box. Many things are the same on both sides of zero, so no
        // box ends there.
        let side = CLOSE * TILE as f64 * pitch;
        let mut middle = [0.; 3];
        for k in 0..2 {
            let cells = 0.5 * (chart.low[k] + chart.high[k] + 1) as f64;
            middle[(chart.axis + 1 + k) % 3] = cells * pitch / side;
        }
        middle[chart.axis] = chart.deep / side;
        let key = (middle.map(|v| (v + 0.5).floor() as i64), chart.side);
        near.entry(key).or_default().push(i);
    }
    blocks.extend(near.into_values());
    // Each block by itself, in texels, and then all of them, in tiles.
    let mut within = vec![[0; 2]; charts.len()];
    let mut tiles = vec![];
    for block in &blocks {
        let own: Vec<_> = block.iter().map(|i| sizes[*i]).collect();
        let all: usize = own.iter().map(|s| s[0] * s[1]).sum();
        let widest = own.iter().map(|s| s[0]).max().unwrap_or(1);
        let least = widest.max(all.isqrt()).next_multiple_of(TILE);
        let (corners, [w, h]) = (least..=2 * least)
            .step_by(TILE)
            .map(|wide| rows(&own, wide))
            .min_by_key(|(_, [w, h])| (w.div_ceil(TILE) * h.div_ceil(TILE), *w))
            .expect("there is always a width to try");
        for (i, corner) in block.iter().zip(corners) {
            within[*i] = corner;
        }
        tiles.push([w.div_ceil(TILE), h.div_ceil(TILE)]);
    }
    let all: usize = tiles.iter().map(|s| s[0] * s[1]).sum();
    let widest = tiles.iter().map(|s| s[0]).max().unwrap_or(1);
    let least = widest.max((0.7 * (all as f64).sqrt()) as usize).max(1);
    let (corners, size) = (least..=2 * least + 2)
        .map(|wide| rows(&tiles, wide))
        // No long strips: a picture has to fit on a card.
        .min_by_key(|(_, [w, h])| (w * h, w.max(h) - w.min(h)))
        .expect("there is always a width to try");
    for (block, corner) in blocks.iter().zip(corners) {
        for i in block {
            charts[*i].corner = [0, 1].map(|k| corner[k] * TILE + within[*i][k] + 1);
        }
    }
    size.map(|v| v.max(1))
}
/// Lay boxes side by side in rows of this width, the highest first. Returns where each one
/// begins, and the size of all.
fn rows(sizes: &[[usize; 2]], wide: usize) -> (Vec<[usize; 2]>, [usize; 2]) {
    let mut order: Vec<usize> = (0..sizes.len()).collect();
    order.sort_by_key(|&i| (std::cmp::Reverse(sizes[i][1]), i));
    let mut corners = vec![[0; 2]; sizes.len()];
    let (mut at, mut row, mut most) = ([0usize; 2], 0, 0);
    for i in order {
        let [w, h] = sizes[i];
        if at[0] > 0 && at[0] + w > wide {
            at = [0, at[1] + row];
            row = 0;
        }
        corners[i] = at;
        at[0] += w;
        row = row.max(h);
        most = most.max(at[0]);
    }
    (corners, [most, at[1] + row])
}

/// Noise of a few texels, between 0.6 and 1.4 with a mean of one.
fn patchy(at: [f32; 3], pitch: f32) -> f32 {
    let octave = |wide: f32, salt: u32| {
        let p = at.map(|v| v / wide + 1000.);
        let low = p.map(f32::floor);
        let part: [f32; 3] = std::array::from_fn(|k| {
            let t = p[k] - low[k];
            t * t * (3. - 2. * t)
        });
        (0..8u32)
            .map(|c| {
                let on = |k: usize| c >> k & 1;
                let corner = [0, 1, 2].map(|k| low[k] as u32 + on(k));
                let weight: f32 = (0..3)
                    .map(|k| if on(k) == 1 { part[k] } else { 1. - part[k] })
                    .product();
                weight * chance([corner[0], corner[1], corner[2], salt])
            })
            .sum::<f32>()
            - 0.5
    };
    1. + (1.1 * octave(0.045_f32.max(3. * pitch), 1) + 0.6 * octave(2. * pitch, 2)).clamp(-0.4, 0.4)
}

/// Four numbers from 0 to 1 that depend on nothing but these (PCG4D, Jarzynski and
/// Olano 2020). A graphics card gets the same.
#[inline]
pub(crate) fn chances(seed: [u32; 4]) -> [f32; 4] {
    let mut v = seed.map(|s| s.wrapping_mul(1_664_525).wrapping_add(1_013_904_223));
    for _ in 0..2 {
        v[0] = v[0].wrapping_add(v[1].wrapping_mul(v[3]));
        v[1] = v[1].wrapping_add(v[2].wrapping_mul(v[0]));
        v[2] = v[2].wrapping_add(v[0].wrapping_mul(v[1]));
        v[3] = v[3].wrapping_add(v[1].wrapping_mul(v[2]));
        v = v.map(|x| x ^ (x >> 16));
    }
    v.map(|x| (x >> 8) as f32 * (1. / 16_777_216.))
}
/// The first of them.
#[inline]
pub(crate) fn chance(seed: [u32; 4]) -> f32 {
    chances(seed)[0]
}

fn front(tile: &[Spot; TEXELS]) -> Front {
    let area: f32 = tile.iter().map(|s| s.area).sum();
    let sum = tile.iter().fold([0f32; 3], |sum, s| {
        std::array::from_fn(|k| sum[k] + s.area * s.out[k])
    });
    let long = sum.iter().map(|v| v * v).sum::<f32>().sqrt();
    let out = sum.map(|v| v / long.max(1e-12));
    let there = tile.iter().filter(|s| s.area > 0.);
    let least = there
        .map(|s| (0..3).map(|k| s.out[k] * out[k]).sum())
        .fold(1f32, f32::min);
    Front {
        sum,
        out,
        // A little more than it is, for what gets rounded.
        spread: if least > 0. {
            (1. - least * least).max(0.).sqrt() + 1e-3
        } else {
            1.
        },
        area,
        skin_warms: 0.,
        open: 0,
        exposed: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Two places in one tile each look at a third of the ways against the wind, and at others.
    /// Together they saw enough of them for all of it.
    #[test]
    fn a_tile_knows_the_ways_of_each_of_its_places() {
        let stream = Stream::new([-1., 0., 0.]);
        let ways = (0..27).map(|n| 1 << n);
        let against: Vec<u32> = ways.filter(|w| stream.against & w != 0).collect();
        assert_eq!(against.len(), 9);
        let [a, b] = [0, 3].map(|k| against[k..k + 3].iter().sum::<u32>());
        let mut surface = Surface::new(&[], &[], 0.05);
        surface.open = vec![0; 2 * TEXELS];
        surface.open[..3].copy_from_slice(&[a, b, a]);
        surface.open[TEXELS + 5] = b;
        surface.gather_ways();
        assert_eq!(surface.ways(0), [a.min(b), a.max(b)]);
        assert_eq!(surface.ways(1), [b]);
        let best = |ways: &[u32]| ways.iter().map(|w| stream.reaches(*w)).fold(0., f32::max);
        assert!((best(surface.ways(0)) - 2. / 3.).abs() < 1e-6);
        assert_eq!(stream.reaches(a | b), 1.);
    }
}
