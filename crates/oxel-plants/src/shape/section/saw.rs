//! A bar takes a convex slot out of the timber. Each face of that slot is
//! a section of the *same* triangles as the bark. Two touching slots may
//! share an edge, never a face.
use super::{EndGrain, Part, Timber, Vertex, point};
use crate::{
    forest::{Bow, Cut, Cuts, Drawn, Edge},
    math::DVec3,
    shape::{
        Detail, Material, Surface, is_foot,
        mesh::{ROOT, Skin},
        pictures::BARK,
        splinters, surface,
    },
};

/// An affine coordinate in metres in the actual tree, evaluated at a
/// position in the mesh of its class. Inside a cut it is non-positive.
#[derive(Clone, Copy)]
struct Plane {
    n: DVec3,
    c: f64,
}
impl Plane {
    fn at(self, p: DVec3) -> f64 {
        self.n.dot(p) + self.c
    }
    fn shift(self, distance: f64) -> Self {
        Self {
            c: self.c - distance,
            ..self
        }
    }
    fn flip(self) -> Self {
        Self {
            n: -self.n,
            c: -self.c,
        }
    }
    fn plus(self, factor: f64, other: Self) -> Self {
        Self {
            n: self.n + factor * other.n,
            c: self.c + factor * other.c,
        }
    }
}

#[derive(Clone, Copy)]
struct Bar {
    s: Plane,
    t: Plane,
    lower: Plane,
    upper: Plane,
    radius: f64,
    cut: Cut,
    exposed: bool,
}

struct Axes<'a> {
    piece: &'a Drawn,
    bow: &'a Bow,
    across: f64,
    up: f64,
}

impl Axes<'_> {
    fn bar(&self, cut: Cut) -> Bar {
        let [x, z] = cut.way;
        let middle = self.across * self.bow.at(false, cut.height / self.up);
        let radius = 0.5 * self.piece.tree.diameter(cut.height);
        let along = |x, z, offset| Plane {
            n: DVec3::new(x, 0., z) * self.across,
            c: offset - middle.x * x - middle.z * z,
        };
        let s = along(x, z, radius);
        let t = along(-z, x, 0.);
        let y = Plane {
            n: DVec3::Y * self.up,
            c: -cut.height,
        };
        let centre = y.plus(-cut.climbs, s).plus(-cut.bank, t);
        let half = 0.5 * cut.kerf * (1. + cut.climbs.powi(2) + cut.bank.powi(2)).sqrt();
        Bar {
            s,
            t,
            lower: centre.flip().shift(half),
            upper: centre.shift(half),
            radius,
            cut,
            exposed: false,
        }
    }
}

#[derive(Clone, Copy)]
enum Face {
    /// Cut across the grain, or down it at the tip of a bar.
    Sawn(Bar),
    Along(Bar),
    Torn(Bar),
}

struct Pocket(Vec<(Plane, Face)>);

impl Bar {
    fn slots(self, top: Self, out: &mut Vec<Pocket>) {
        for lane in self.lanes().into_iter().filter(|l| l.sawn) {
            let mut planes = vec![(self.lower, Face::Sawn(self)), (top.upper, Face::Sawn(top))];
            let walls = lane.bounds.into_iter().chain(lane.sides);
            planes.extend(walls.map(|p| (p, Face::Along(self))));
            out.push(Pocket(planes));
        }
    }
}

impl Axes<'_> {
    fn open(&self, cuts: Cuts, out: &mut Vec<Pocket>) {
        let [bottom, top] = cuts.notch;
        if cuts.open
            && let (Some(a), Some(b)) = (bottom, top)
        {
            self.bar(a).exposed().slots(self.bar(b).exposed(), out);
        } else {
            for cut in cuts.notch.into_iter().flatten() {
                let bar = self.bar(cut);
                bar.slots(bar, out);
            }
        }
        if let Some(cut) = cuts.back {
            let bar = self.bar(cut);
            bar.slots(bar, out);
        }
    }
}

/// Keep full precision in the coordinates until *all* planes have clipped
/// this polygon. Repeatedly rounding to the mesh's f32 can open a seam.
#[derive(Clone, Copy)]
struct Corner {
    p: DVec3,
    v: Vertex,
}
impl From<Vertex> for Corner {
    fn from(v: Vertex) -> Self {
        Self { p: point(v), v }
    }
}
impl Corner {
    fn between(self, b: Self, t: f64) -> Self {
        let p = self.p.lerp(b.p, t);
        let mix = |a: f32, b: f32| a + (b - a) * t as f32;
        let [a, b] = [self.v, b.v];
        let [n, m] = [a, b].map(|v| DVec3::from_array(v.normal.map(f64::from)));
        let v = Vertex {
            normal: n.lerp(m, t).normalize_or(n).as_vec3().to_array(),
            uv: [0, 1].map(|i| mix(a.uv[i], b.uv[i])),
            tone: mix(a.tone, b.tone),
            open: mix(a.open, b.open),
            ..a
        };
        Self { p, v }
    }
    fn vertex(self) -> Vertex {
        let mut v = self.v;
        v.position = self.p.as_vec3().to_array();
        if v.limb != ROOT {
            v.hangs = v.position[1];
        }
        v
    }
}

type Polygon = Vec<Corner>;
const EPS: f64 = 1e-9;

fn split(poly: Polygon, plane: Plane) -> [Polygon; 2] {
    let mut inside = Vec::with_capacity(poly.len() + 1);
    let mut outside = Vec::with_capacity(poly.len() + 1);
    if let Some(&last) = poly.last() {
        let mut a = last;
        let mut d = plane.at(a.p);
        for b in poly {
            let e = plane.at(b.p);
            if d * e < 0. && d.abs() > EPS && e.abs() > EPS {
                let at = if d < 0. {
                    a.between(b, d / (d - e))
                } else {
                    b.between(a, e / (e - d))
                };
                inside.push(at);
                outside.push(at);
            }
            if e <= EPS {
                inside.push(b);
            }
            if e >= -EPS {
                outside.push(b);
            }
            (a, d) = (b, e);
        }
    }
    [inside, outside]
}

fn add(part: &mut Part, poly: Polygon) {
    if poly.len() < 3 {
        return;
    }
    let first = part.vertices.len() as u32;
    // Where the two sides of a trapezoid meet there is one triangle.
    // Do not put a collapsed second half into the ray tracer.
    let a = poly[0].p.as_vec3();
    for i in 2..poly.len() {
        let (b, c) = (poly[i - 1].p.as_vec3(), poly[i].p.as_vec3());
        if (b - a).cross(c - a).length_squared() > 0. {
            part.indices
                .extend([first, first + i as u32 - 1, first + i as u32]);
        }
    }
    part.vertices.extend(poly.into_iter().map(Corner::vertex));
}

impl Pocket {
    fn misses(&self, at: impl Iterator<Item = DVec3> + Clone) -> bool {
        self.0
            .iter()
            .any(|(p, _)| at.clone().all(|v| p.at(v) > EPS))
    }
    fn outside(&self, mut poly: Polygon, out: &mut Vec<Polygon>) {
        if self.misses(poly.iter().map(|v| v.p)) {
            out.push(poly);
            return;
        }
        for &(plane, _) in &self.0 {
            if poly.iter().all(|v| plane.at(v.p) <= EPS) {
                continue;
            }
            let [rest, keep] = split(poly, plane);
            if keep.len() >= 3 {
                out.push(keep);
            }
            if rest.len() < 3 {
                return;
            }
            poly = rest;
        }
    }
}

fn subtract(
    poly: Polygon,
    pockets: &[Pocket],
    skip: Option<(usize, Plane)>,
    mut emit: impl FnMut(Polygon),
) {
    let mut kept = vec![poly];
    let mut next = vec![];
    for (i, pocket) in pockets.iter().enumerate() {
        if let Some((owner, plane)) = skip
            && (owner == i || owner < i && pocket.0.iter().any(|(q, _)| plane.same(*q)))
        {
            continue;
        }
        for poly in kept.drain(..) {
            pocket.outside(poly, &mut next);
        }
        std::mem::swap(&mut kept, &mut next);
    }
    for poly in kept {
        emit(poly);
    }
}

impl Plane {
    fn same(self, b: Self) -> bool {
        let scale = self.n.length() / b.n.length();
        (self.n - scale * b.n).length() <= EPS && (self.c - scale * b.c).abs() <= EPS
    }

    /// Intersect the source bark, including its triangle diagonals, then
    /// lay out the result in coordinates of the saw plane for filling.
    fn section(self, wood: &[Part], rim: f64, mut emit: impl FnMut(u16, bool, [DVec3; 4])) {
        let n = -self.n.normalize();
        let u = n.any_orthonormal_vector();
        let v = u.cross(n);
        let local = |p: DVec3| DVec3::new(u.dot(p), n.dot(p), v.dot(p));
        let world = |p: DVec3| u * p.x + n * p.y + v * p.z;
        let mut segments = vec![];
        for part in wood {
            for f in part.indices.as_chunks::<3>().0 {
                let face = f.map(|i| part.vertices[i as usize]);
                let p = face.map(point);
                let d = p.map(|p| self.at(p));
                if d.iter().all(|v| *v <= 0.) || d.iter().all(|v| *v > 0.) {
                    continue;
                }
                let mut edge = [DVec3::ZERO; 2];
                for (a, b) in [(0, 1), (1, 2), (2, 0)] {
                    if (d[a] <= 0.) == (d[b] <= 0.) {
                        continue;
                    }
                    let k = usize::from(d[a] <= 0.);
                    let (i, j) = if d[a] < d[b] { (a, b) } else { (b, a) };
                    edge[k] = local(p[i].lerp(p[j], d[i] / (d[i] - d[j])));
                }
                if edge[0] != edge[1] {
                    segments.push((face[0].limb, edge));
                }
            }
        }
        let mut paths = super::contours(segments);
        paths.sort_by_key(|p| p.0);
        // Insert the inset before its outer boundary. The section belongs
        // to the first outline that covers it, so the light rim shares its
        // inner edge with the grain even on the sloping face of a notch.
        let strip = rim > 0. && paths.first().is_some_and(|p| p.0 == 0);
        if strip {
            let outer = &paths[0].1;
            let centre = outer.iter().sum::<DVec3>() / outer.len() as f64;
            let inner = outer
                .iter()
                .map(|&p| p + (centre - p).normalize_or_zero() * rim)
                .collect();
            paths.insert(0, (0, inner));
        }
        super::bands(&paths, |i, quad| {
            emit(paths[i].0, strip && i == 1, quad.map(world))
        });
    }
}

impl Face {
    fn corner(self, p: DVec3, normal: DVec3, limb: u16, wide: f64, rings: f64) -> Corner {
        let bar = match self {
            Self::Sawn(b) | Self::Along(b) | Self::Torn(b) => b,
        };
        let s = bar.s.at(p);
        let t = bar.t.at(p);
        let r = bar.radius.max(1e-5);
        let a = s - r;
        // Light reaches only a short way down a bar-width slot.
        // A bore opens at the sides until the strap has gone.
        let open = if bar.exposed {
            1.
        } else {
            let chord = |x: f64| (r * r - x * x).max(0.).sqrt();
            let side = chord(a) - t.abs();
            let depth = if bar.cut.limits(t)[0] > 0. {
                side
            } else {
                side.min(a + chord(t))
            };
            let kerf = bar.cut.kerf.max(1e-5);
            (kerf / kerf.hypot(2. * depth.max(0.))).max(0.1)
        };
        let uv = match self {
            Self::Sawn(_) => {
                // The grain has one orientation, including where the bar
                // came from the opposite side.
                let [x, z] = bar.cut.way;
                [x * a - z * t, z * a + x * t]
                    .map(|v| 0.5 * wide * (1. + rings * (v / r).clamp(-1., 1.)))
            }
            Self::Along(_) | Self::Torn(_) => [s + t, p.y],
        };
        Corner {
            p,
            v: Vertex {
                normal: normal.as_vec3().to_array(),
                uv: uv.map(|v| v as f32),
                limb,
                tone: if matches!(self, Self::Sawn(_)) {
                    1.
                } else {
                    open as f32
                },
                open: open as f32,
                ..Vertex::default()
            },
        }
    }
}

impl Pocket {
    fn faces(
        &self,
        source: &[Part],
        pockets: &[Pocket],
        owner: usize,
        settings: EndGrain,
        fresh: &mut [Part; 3],
    ) {
        for (side, &(plane, grain)) in self.0.iter().enumerate() {
            let normal = -plane.n.normalize();
            let rim = match grain {
                Face::Sawn(b) => settings.width(b.radius) / b.s.n.length(),
                _ => 0.,
            };
            plane.section(source, rim, |limb, strip, v| {
                let index = if strip {
                    2
                } else {
                    usize::from(!matches!(grain, Face::Sawn(_)))
                };
                let out = &mut fresh[index];
                let wide = out
                    .material
                    .pages
                    .map_or(1., |p| f64::from(BARK[usize::from(p[0])].metres));
                let mut poly: Vec<_> = v
                    .map(|p| Corner {
                        p,
                        v: Vertex::default(),
                    })
                    .into();
                for (j, &(q, _)) in self.0.iter().enumerate() {
                    if j == side {
                        continue;
                    }
                    if poly.iter().all(|v| q.at(v.p) <= EPS) {
                        continue;
                    }
                    let [rest, _] = split(poly, q);
                    poly = rest;
                    if poly.len() < 3 {
                        return;
                    }
                }
                subtract(poly, pockets, Some((owner, plane)), |mut kept| {
                    for v in &mut kept {
                        *v = grain.corner(v.p, normal, limb, wide, settings.rings);
                    }
                    add(out, kept);
                });
            });
        }
    }
}

impl Timber {
    pub fn cut(
        &self,
        piece: &Drawn,
        bow: &Bow,
        stretch: [f32; 2],
        detail: Detail,
        grain: EndGrain,
    ) -> Vec<Part> {
        let [across, up] = stretch.map(f64::from);
        let frame = Axes {
            piece,
            bow,
            across,
            up,
        };
        let mut pockets = vec![];
        frame.open(piece.cuts, &mut pockets);
        let mut ends = piece.ends;
        for (i, cuts) in piece.end_cuts.into_iter().enumerate() {
            if !cuts.is_empty() {
                frame.sever(cuts, i, &mut pockets);
                ends[i] = Edge::Grown;
            }
        }
        let span = piece.span().map(|z| (z / up) as f32);
        if pockets.is_empty() {
            return self.section(span, ends, grain);
        }
        let stock;
        let source = if ends == [Edge::Grown; 2] {
            &self.wood
        } else {
            stock = self.section(span, ends, grain);
            &stock
        };
        let mut parts = vec![];
        for part in source {
            let mut out = Skin::new(part.material).part;
            out.vertices.clone_from(&part.vertices);
            for f in part.indices.as_chunks::<3>().0 {
                let v = f.map(|i| part.vertices[i as usize]);
                if pockets
                    .iter()
                    .all(|cut| cut.misses(v.iter().copied().map(point)))
                {
                    out.indices.extend(*f);
                } else {
                    subtract(v.map(Corner::from).into(), &pockets, None, |poly| {
                        add(&mut out, poly)
                    });
                }
            }
            if !out.indices.is_empty() {
                out.compact();
                parts.push(out);
            }
        }
        let pale = grain.colour();
        let mut fresh = [
            surface::bare(Surface::Rings, "sawn"),
            surface::bare(Surface::Wood, "torn"),
            Material::plain(Surface::Rings, pale, pale),
        ]
        .map(|m| Skin::new(m).part);
        for (i, pocket) in pockets.iter().enumerate() {
            pocket.faces(source, &pockets, i, grain, &mut fresh);
            parts.extend(frame.fibres(pocket, detail));
        }
        parts.extend(fresh.into_iter().filter(|p| !p.indices.is_empty()));
        parts
    }
}

/// A bar may have come from each side of a stem wider than its reach.
/// Keep the opposite half independent until the two cuts actually meet.
struct Lane {
    sides: Vec<Plane>,
    bounds: Vec<Plane>,
    sawn: bool,
}
impl Bar {
    fn lanes(self) -> Vec<Lane> {
        // At the nose of a plunge and at the middle of a two-sided
        // pass, the part already sawn changes abruptly across the bar.
        let mut cuts = vec![f64::NEG_INFINITY, f64::INFINITY];
        if self.cut.other.is_some() {
            cuts.push(0.);
        }
        if let Some([_, tip]) = self.cut.tip {
            cuts.push(tip);
        }
        cuts.sort_by(f64::total_cmp);
        cuts.dedup();
        cuts.windows(2)
            .map(|w| {
                let (left, right) = (w[0], w[1]);
                let t = match (left.is_finite(), right.is_finite()) {
                    (false, false) => 0.,
                    (true, false) => left + 1.,
                    (false, true) => right - 1.,
                    (true, true) => left.midpoint(right),
                };
                let mut sides = vec![];
                if left.is_finite() {
                    sides.push(self.t.shift(left).flip());
                }
                if right.is_finite() {
                    sides.push(self.t.shift(right));
                }
                let [a, b] = self.cut.limits(t);
                // A completed through cut reaches the opposite bark.
                // Like the entry at zero, it includes flares beyond
                // the nominal diameter, even on a coarse triangle.
                let mut bounds = vec![];
                if b < 2. * self.radius {
                    bounds.push(self.s.shift(b));
                }
                if a > 0. {
                    bounds.push(self.s.shift(a).flip());
                }
                Lane {
                    sides,
                    bounds,
                    sawn: b > a,
                }
            })
            .collect()
    }
    fn exposed(mut self) -> Self {
        self.exposed = true;
        self
    }
    fn end(self, end: usize) -> Plane {
        if end == 1 { self.lower } else { self.upper }
    }
}

impl Lane {
    fn uncut(&self) -> Vec<Option<Plane>> {
        if !self.sawn {
            return vec![None];
        }
        self.bounds.iter().map(|q| Some(q.flip())).collect()
    }
}

impl Axes<'_> {
    fn sever(&self, cuts: Cuts, end: usize, out: &mut Vec<Pocket>) {
        let [low, high] = cuts.notch;
        // The upper cut comes first. Until the wedge drops, a premature
        // break can leave its slot in the log above the broken section.
        if !cuts.open
            && let Some(high) = high
        {
            let top = self.bar(high);
            top.slots(top, out);
            if low.is_none() && cuts.back.is_none() {
                let plane = Plane {
                    n: DVec3::Y * self.up,
                    c: -self.piece.span()[end],
                };
                let plane = if end == 1 { plane.flip() } else { plane };
                out.push(Pocket(vec![(plane, Face::Torn(top.exposed()))]));
                return;
            }
        }
        let notch = if end == 0 && cuts.open {
            high.or(low)
        } else {
            low
        };
        let Some(front) = notch.or(cuts.back).map(|c| self.bar(c).exposed()) else {
            return;
        };
        let add = |out: &mut Vec<Pocket>, surface: Plane, grain: Face, region: Vec<Plane>| {
            if region
                .iter()
                .any(|a| region.iter().any(|b| a.same(b.flip())))
            {
                return;
            }
            let mut planes = vec![(surface, grain)];
            for p in region {
                if !planes.iter().any(|(q, _)| p.same(*q)) {
                    planes.push((p, Face::Along(front)));
                }
            }
            out.push(Pocket(planes));
        };
        let back = cuts
            .back
            .filter(|_| notch.is_some())
            .map(|c| self.bar(c).exposed());
        let split = self.piece.ends[end] == Edge::Torn;
        if back.is_none() && !split && high.is_none() {
            add(out, front.end(end), Face::Sawn(front), vec![]);
            return;
        }
        let tear = Plane {
            n: DVec3::Y * self.up,
            c: -self.piece.span()[end],
        };
        let tear = if end == 1 { tear.flip() } else { tear };
        // Both sides of a removed wedge end at its lower cut's depth.
        // The upper face may have started higher on the taper.
        let edge = low.map_or(front, |c| self.bar(c));
        for f in edge.lanes() {
            if f.sawn {
                let region = f
                    .sides
                    .iter()
                    .copied()
                    .chain(f.bounds.iter().copied())
                    .collect();
                add(out, front.end(end), Face::Sawn(front), region);
            }
            for beyond in f.uncut() {
                let mut rest = Vec::from_iter(f.sides.iter().copied().chain(beyond));
                let Some(back) = back else {
                    add(out, tear, Face::Torn(front), rest);
                    continue;
                };
                if high.is_none() && !split {
                    // A log is cut from compression and then from tension.
                    // Where the two kerfs meet there is no felling hinge.
                    add(out, back.end(end), Face::Sawn(back), rest);
                    continue;
                }
                for b in back.lanes() {
                    let before = rest.len();
                    rest.extend(b.sides.iter().copied());
                    if b.sawn {
                        let region = rest.iter().chain(&b.bounds).copied().collect();
                        add(out, back.end(end), Face::Sawn(back), region);
                    }
                    for held in b.uncut() {
                        let region = rest.iter().copied().chain(held).collect();
                        add(out, tear, Face::Torn(front), region);
                    }
                    rest.truncate(before);
                }
            }
        }
    }
}

impl Axes<'_> {
    /// A fracture leaves long fibres only where wood was still carrying
    /// the tree. Trim the species' torn end to those surviving strips.
    fn fibres(&self, hole: &Pocket, detail: Detail) -> Option<Part> {
        let &(face, Face::Torn(_)) = hole.0.first()? else {
            return None;
        };
        let i = usize::from(face.n.y < 0.);
        let z = self.piece.span()[i];
        let tree = &self.piece.tree;
        let thick = tree.diameter(z);
        let cuts = self.piece.end_cuts[i];
        let side = |bar: Option<Cut>| bar.map_or(0., |b| b.depth);
        let width = thick - side(cuts.notch[0]) - side(cuts.back);
        let kerf = cuts.notch[0].or(cuts.back).map_or(0., |b| b.kerf);
        let long = self.piece.breaks[i].map_or(width.max(kerf).min(0.5 * thick), |b| b.long);
        let mut torn = splinters(
            tree.kind,
            tree.dead > 0.,
            is_foot(tree, z),
            self.piece.looks ^ i as u32,
            detail,
        );
        let wood = torn.swap_remove(0);
        let dir = [-1., 1.][i];
        let size = DVec3::new(
            thick / self.across,
            long.max(1e-4) / self.up,
            thick / self.across,
        );
        let centre = self.bow.at(false, z / self.up).with_y(z / self.up);
        let put = |v: Vertex| {
            let turn = |p: DVec3| DVec3::new(p.x, dir * p.y, dir * p.z);
            let p = centre + size * turn(point(v));
            let normal = turn(DVec3::from_array(v.normal.map(f64::from))) / size;
            Corner {
                p,
                v: Vertex {
                    normal: normal.normalize_or(DVec3::Y).as_vec3().to_array(),
                    ..v
                },
            }
        };
        let mut out = Skin::new(wood.material).part;
        for f in wood.indices.as_chunks::<3>().0 {
            let mut poly: Polygon = f.map(|k| put(wood.vertices[k as usize])).into();
            for &(q, _) in &hole.0[1..] {
                let [inside, _] = split(poly, q);
                poly = inside;
                if poly.len() < 3 {
                    break;
                }
            }
            add(&mut out, poly);
        }
        for v in &mut out.vertices {
            v.hangs = (z / self.up) as f32;
        }
        (!out.indices.is_empty()).then_some(out)
    }
}
