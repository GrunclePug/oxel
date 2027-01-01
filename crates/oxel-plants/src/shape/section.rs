//! Wood through which the saw passes. Keep the bark triangles that it misses, cut
//! the others on the actual plane, and use those very edges to close the end.
mod saw;

use super::{
    mesh::{Part, ROOT, SECOND, Skin, Vertex},
    pictures::BARK,
    surface::{self, Material, Surface},
};
use crate::{forest::Edge, math::DVec3};
use oxel_systems::{params, params::unit};

params! {
    /// The fresh cross section, from its heart to the light inner bark.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct EndGrain {
        /// Red reflectance of the strip just inside the bark, in linear light.
        pub red: f64 = 0.84, "inner bark red" [0.0..=1., unit::PERCENT, 0.01];
        /// Green reflectance of the strip just inside the bark, in linear light.
        pub green: f64 = 0.61, "inner bark green" [0.0..=1., unit::PERCENT, 0.01];
        /// Blue reflectance of the strip just inside the bark, in linear light.
        pub blue: f64 = 0.32, "inner bark blue" [0.0..=1., unit::PERCENT, 0.01];
        /// The inner bark takes up this share of the radius on a thin stem.
        pub share: f64 = 0.03, "share of inner bark" [0.0..=0.1, unit::PERCENT, 0.005];
        /// On a thicker stem the light strip grows no wider than this, m.
        pub width: f64 = 0.005, "widest inner bark" [0.0..=0.02, unit::MILLIMETRE, 0.0005];
        /// How much of the picture of growth rings fits across the cut.
        pub rings: f64 = 0.87, "width of grain" [0.5..=1., unit::PERCENT, 0.01];
    }
}

impl EndGrain {
    fn colour(self) -> [f32; 3] {
        [self.red, self.green, self.blue].map(|c| c as f32)
    }
    fn width(self, radius: f64) -> f64 {
        (self.share * radius).min(self.width)
    }
}

/// The stem, any second leader and the roots of one mesh, without the crown.
/// Many cuts in one class of tree can share these.
pub struct Timber {
    wood: Vec<Part>,
    // Where the rest hangs. Low stumps have none of it.
    branches: [f32; 2],
}

pub(crate) fn structural(surface: Surface, limb: u16) -> bool {
    limb == SECOND || limb == ROOT || surface == Surface::Bark && limb == 0
}

impl Part {
    /// Remove unused vertices without disturbing the order of the foot ring.
    pub(crate) fn compact(&mut self) {
        let mut map = vec![u32::MAX; self.vertices.len()];
        for &i in &self.indices {
            map[i as usize] = 0;
        }
        let mut next = 0;
        let mut old = map.iter_mut();
        self.vertices.retain(|_| {
            let index = old.next().expect("one entry per vertex");
            if *index == u32::MAX {
                return false;
            }
            *index = next;
            next += 1;
            true
        });
        for i in &mut self.indices {
            *i = map[*i as usize];
        }
    }
}

impl Timber {
    pub fn of(parts: &[Part]) -> Self {
        let mut wood = vec![];
        let mut branches = [f32::INFINITY, f32::NEG_INFINITY];
        for part in parts {
            let mut keep = Skin::new(part.material).part;
            let mut map = Vec::with_capacity(part.vertices.len());
            for &v in &part.vertices {
                let stem = structural(part.material.surface, v.limb);
                if stem {
                    map.push(keep.vertices.len() as u32);
                    keep.vertices.push(v);
                } else {
                    map.push(u32::MAX);
                    branches[0] = branches[0].min(v.hangs);
                    branches[1] = branches[1].max(v.hangs);
                }
            }
            if !keep.vertices.is_empty() {
                for face in part.indices.as_chunks::<3>().0 {
                    if map[face[0] as usize] != u32::MAX {
                        keep.indices.extend(face.map(|i| map[i as usize]));
                    }
                }
                wood.push(keep);
            }
        }
        Self { wood, branches }
    }
    pub fn has_branches(&self, [lo, hi]: [f32; 2]) -> bool {
        self.branches[0] <= hi && lo <= self.branches[1]
    }

    /// Heights in the axes of this mesh, before the renderer stretches it.
    pub fn between(&self, span: [f32; 2], ends: [Edge; 2]) -> Vec<Part> {
        self.section(span, ends, EndGrain::default())
    }

    /// Like [Self::between], with this wood's inner bark and growth rings.
    pub fn section(&self, span: [f32; 2], ends: [Edge; 2], grain: EndGrain) -> Vec<Part> {
        let planes = [0, 1].map(|i| {
            if ends[i] == Edge::Grown {
                [f32::NEG_INFINITY, f32::INFINITY][i]
            } else {
                span[i]
            }
        });
        let mut rims = [Rim::default(), Rim::default()];
        let mut out = vec![];
        for part in &self.wood {
            let left = trim(part, planes, &mut rims);
            if !left.indices.is_empty() {
                out.push(left);
            }
        }
        for (i, rim) in rims.into_iter().enumerate() {
            if ends[i] != Edge::Grown {
                rim.close(&mut out, i == 1, ends[i] == Edge::Sawn, grain);
            }
        }
        out
    }
}

fn point(v: Vertex) -> DVec3 {
    DVec3::from_array(v.position.map(f64::from))
}

fn crossing(a: Vertex, b: Vertex, y: f32) -> Vertex {
    // Adjacent triangles visit the same edge in opposite directions. Start at
    // its lower end both times, even at the seam in the bark's picture.
    let [a, b] = if a.position[1] < b.position[1] {
        [a, b]
    } else {
        [b, a]
    };
    if y == a.position[1] {
        return a;
    }
    if y == b.position[1] {
        return b;
    }
    let (p, q) = (point(a), point(b));
    let t = (f64::from(y) - p.y) / (q.y - p.y);
    let mix = |a: f32, b: f32| a + (b - a) * t as f32;
    let [n, m] = [a, b].map(|v| DVec3::from_array(v.normal.map(f64::from)));
    Vertex {
        position: p.lerp(q, t).with_y(f64::from(y)).as_vec3().to_array(),
        normal: n.lerp(m, t).normalize_or(n).as_vec3().to_array(),
        uv: [0, 1].map(|k| mix(a.uv[k], b.uv[k])),
        hangs: if a.limb == ROOT { 0. } else { y },
        ..a
    }
}

/// Preserve the numbering order (the first ring carries the skirt) and the
/// shared vertices of every triangle away from the saw.
fn trim(part: &Part, [lo, hi]: [f32; 2], rims: &mut [Rim; 2]) -> Part {
    let mut out = Skin::new(part.material).part;
    let mut map = Vec::with_capacity(part.vertices.len());
    for &v in &part.vertices {
        map.push(out.vertices.len() as u32);
        if (lo..=hi).contains(&v.position[1]) {
            out.vertices.push(v);
        }
    }
    for f in part.indices.as_chunks::<3>().0 {
        let face = f.map(|i| part.vertices[i as usize]);
        let y = face.map(|v| v.position[1]);
        let low = y[0].min(y[1]).min(y[2]);
        let high = y[0].max(y[1]).max(y[2]);
        if high <= lo || low >= hi {
            continue;
        }
        if low > lo && high < hi {
            out.indices.extend(f.map(|i| map[i as usize]));
            continue;
        }
        // Follow the three edges. Even a sliver between two very close
        // cuts may contain both crossings of the same edge.
        let mut polygon = [0; 5];
        let mut count = 0;
        for (i, j) in [(0, 1), (1, 2), (2, 0)] {
            let (a, b) = (y[i], y[j]);
            if (lo..=hi).contains(&a) {
                polygon[count] = map[f[i] as usize];
                count += 1;
            }
            for p in if a < b { [lo, hi] } else { [hi, lo] } {
                if a.min(b) < p && p < a.max(b) {
                    polygon[count] = out.vertices.len() as u32;
                    out.vertices.push(crossing(face[i], face[j], p));
                    count += 1;
                }
            }
        }
        let poly = &polygon[..count];
        for i in 2..count {
            out.indices.extend([poly[0], poly[i - 1], poly[i]]);
        }
        for k in 0..count {
            let [a, b] = [poly[k], poly[(k + 1) % count]].map(|i| out.vertices[i as usize]);
            if a.position[1] == b.position[1] {
                for (i, z) in [lo, hi].into_iter().enumerate() {
                    if a.position[1] == z && a.position != b.position {
                        rims[i].edge(a.limb, point(a), point(b));
                    }
                }
            }
        }
    }
    out
}

type Segment = [DVec3; 2];

#[derive(Default)]
struct Rim {
    main: Vec<Segment>,
    more: Vec<(u16, Segment)>,
}

impl Rim {
    fn edge(&mut self, limb: u16, a: DVec3, b: DVec3) {
        if limb == 0 {
            self.main.push([a, b]);
        } else {
            self.more.push((limb, [a, b]));
        }
    }

    fn close(self, parts: &mut Vec<Part>, up: bool, sawn: bool, grain: EndGrain) {
        let material = if sawn {
            surface::bare(Surface::Rings, "sawn")
        } else {
            surface::bare(Surface::Wood, "torn")
        };
        let mut wood = Skin::new(material);
        let pale = grain.colour();
        let mut bark = Skin::new(Material::plain(Surface::Rings, pale, pale));
        if !self.main.is_empty() {
            let centre = self.main.iter().map(|e| e[0]).sum::<DVec3>() / self.main.len() as f64;
            let radius = self
                .main
                .iter()
                .map(|[p, _]| p.distance(centre))
                .sum::<f64>()
                / self.main.len() as f64;
            // A few millimetres of inner bark, thinner on a sapling.
            let width = if sawn { grain.width(radius) } else { 0. };
            let inset = |p: DVec3| p + (centre - p).normalize_or_zero() * width;
            let end = End {
                centre,
                radius,
                up,
                limb: 0,
                rings: grain.rings,
            };
            let heart = end.vertex(&mut wood, centre);
            for &[a, b] in &self.main {
                let [p, q] = [a, b].map(inset);
                let [c, d] = [p, q].map(|v| end.vertex(&mut wood, v));
                wood.face(heart, d, c);
                if width > 0. {
                    let [a, b, p, q] = [a, b, p, q].map(|v| end.vertex(&mut bark, v));
                    bark.face(a, p, b);
                    bark.face(b, p, q);
                }
            }
        }
        if !self.more.is_empty() {
            self.cover(&mut wood, up, grain.rings);
        }
        for part in [wood.part, bark.part] {
            if !part.indices.is_empty() {
                parts.push(part);
            }
        }
    }
}

struct End {
    centre: DVec3,
    radius: f64,
    up: bool,
    limb: u16,
    rings: f64,
}

impl End {
    fn vertex(&self, skin: &mut Skin, p: DVec3) -> u32 {
        let extent = skin
            .part
            .material
            .pages
            .map_or(1., |page| f64::from(BARK[usize::from(page[0])].metres));
        let dir = if self.up { 1. } else { -1. };
        let q = ((p - self.centre) / self.radius.max(1e-6)).clamp_length_max(1.);
        // The dark outer bark on the page is outside the cut surface.
        let uv = [q.x, q.z].map(|s| 0.5 * extent * (1. + self.rings * s));
        let hangs = if self.limb == ROOT { 0. } else { p.y };
        skin.vertex(p.to_array(), [0., dir, 0.], uv, hangs, self.limb, 0.)
    }
}

/// Walk the section of each tube. Root tubes start inside the stem and
/// have no bottom face. Their open chains close across that hidden ring.
fn contours(mut edges: Vec<(u16, Segment)>) -> Vec<(u16, Vec<DVec3>)> {
    let mut out = vec![];
    while let Some((limb, [a, b])) = edges.pop() {
        let mut path = vec![a, b];
        for _ in 0..2 {
            while let Some(&tip) = path.last() {
                let close = |v: DVec3| v.distance_squared(tip) < 1e-16;
                let Some(k) = edges
                    .iter()
                    .position(|(l, [a, b])| *l == limb && (close(*a) || close(*b)))
                else {
                    break;
                };
                let (_, [a, b]) = edges.swap_remove(k);
                let next = if close(a) { b } else { a };
                if next.distance_squared(path[0]) < 1e-16 {
                    break;
                }
                path.push(next);
            }
            path.reverse();
        }
        if path.len() >= 3 {
            out.push((limb, path));
        }
    }
    out
}

/// Fill the union once. Between successive vertices and crossings the
/// edges keep their order, so each interval makes one trapezoid. At a
/// fork or a root, the earlier outline owns the overlap.
fn bands(paths: &[(u16, Vec<DVec3>)], mut show: impl FnMut(usize, [DVec3; 4])) {
    let mut edges = vec![];
    let mut xs = vec![];
    for (i, (_, path)) in paths.iter().enumerate() {
        for (&a, &b) in path.iter().zip(path.iter().cycle().skip(1)) {
            xs.push(a.x);
            if a.x != b.x {
                edges.push((i, if a.x < b.x { [a, b] } else { [b, a] }));
            }
        }
    }
    for (i, &(r, [a, b])) in edges.iter().enumerate() {
        for &(s, [c, d]) in &edges[..i] {
            if r == s || a.x >= d.x || c.x >= b.x {
                continue;
            }
            let n = (d - c).cross(b - a).y;
            if n == 0. {
                continue;
            }
            let t = (d - c).cross(c - a).y / n;
            let x = a.x + t * (b.x - a.x);
            if 0. < t && t < 1. && c.x < x && x < d.x {
                xs.push(x);
            }
        }
    }
    xs.sort_by(f64::total_cmp);
    xs.dedup();
    let at = |[a, b]: Segment, x: f64| a.lerp(b, (x - a.x) / (b.x - a.x));
    let mut inside = vec![false; paths.len()];
    let mut lines = vec![];
    for x in xs.windows(2) {
        let mid = 0.5 * (x[0] + x[1]);
        lines.clear();
        for &(ring, side) in &edges {
            if side[0].x < mid && mid < side[1].x {
                lines.push((at(side, mid).z, ring, side));
            }
        }
        lines.sort_by(|a, b| a.0.total_cmp(&b.0));
        inside.fill(false);
        for pair in lines.windows(2) {
            let ((_, i, a), (_, _, b)) = (pair[0], pair[1]);
            inside[i] = !inside[i];
            if let Some(k) = inside.iter().position(|&yes| yes) {
                show(k, [at(a, x[0]), at(b, x[0]), at(b, x[1]), at(a, x[1])]);
            }
        }
    }
}

// A root dives into the stem and two leaders may still touch at a fork.
// Cover only the portion outside the first leader, already closed above.
impl Rim {
    fn cover(self, wood: &mut Skin, up: bool, rings: f64) {
        let mut paths = contours(self.main.into_iter().map(|e| (0, e)).collect());
        paths.extend(contours(self.more));
        let ends: Vec<_> = paths
            .iter()
            .map(|&(limb, ref path)| {
                let centre = path.iter().sum::<DVec3>() / path.len() as f64;
                let radius = path.iter().map(|p| p.distance(centre)).fold(0., f64::max);
                End {
                    centre,
                    radius,
                    up,
                    limb,
                    rings,
                }
            })
            .collect();
        bands(&paths, |k, p| {
            if ends[k].limb == 0 {
                return;
            }
            let [a, b, c, d] = p.map(|p| ends[k].vertex(wood, p));
            let (b, d) = if up { (b, d) } else { (d, b) };
            wood.face(a, b, c);
            wood.face(a, c, d);
        });
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        Tree,
        shape::{Detail, Dress, mesh},
        species::PINE,
    };

    #[test]
    fn the_inner_bark_keeps_its_width_and_tint() {
        let tree = Tree::new(&PINE, 0.48, 20.);
        let parts = mesh(
            &tree,
            2,
            Detail::Near,
            Dress {
                leaves: 1.,
                snow: 0.,
            },
        );
        let wood = Timber::of(&parts);
        for width in [0.002, 0.007] {
            let grain = EndGrain {
                width,
                share: 0.08,
                red: 0.59,
                green: 0.44,
                blue: 0.24,
                ..EndGrain::default()
            };
            let closed = wood.section([0., 1.4], [Edge::Grown, Edge::Sawn], grain);
            let rim = closed
                .iter()
                .find(|p| p.material.surface == Surface::Rings && p.material.pages.is_none())
                .unwrap();
            assert_eq!(rim.material.low, grain.colour());
            assert!(!rim.indices.is_empty());
            for &[a, b, p, q] in rim.vertices.as_chunks::<4>().0 {
                for (outer, inner) in [(a, p), (b, q)] {
                    assert!((point(outer).distance(point(inner)) - width).abs() < 1e-6);
                }
            }
        }
    }
}
