//! Queries on a [`NavMesh`]: nearest point, A* over polygons, the
//! string-pulled path, raycasts along the mesh and seeded random points.

use std::cmp::{Ordering, Reverse};
use std::collections::{BTreeMap, BinaryHeap};

use oxel_core::Rng;
use oxel_core::glam::DVec3;

use crate::mesh::Via;
use crate::{Area, Edge, MAX_POLY_VERTS, NavMesh, PolyRef, Tile, TileCoord};

/// Which areas a query may use and what each costs per metre.
#[derive(Clone, Debug, PartialEq)]
pub struct Filter {
    /// Cost multiplier per area value.
    pub costs: [f64; 64],
    /// Bit `a` set: area `a` is never used.
    pub exclude: u64,
}

impl Default for Filter {
    fn default() -> Self {
        Self::walking()
    }
}

impl Filter {
    /// Every walkable area at cost 1 except water.
    pub fn walking() -> Self {
        Self::all().excluding(Area::WATER)
    }

    /// Every walkable area, water included, at cost 1.
    pub fn all() -> Self {
        Self {
            costs: [1.0; 64],
            exclude: 1,
        }
    }

    /// This filter with `area` excluded.
    pub fn excluding(mut self, area: Area) -> Self {
        self.exclude |= 1 << (area.0 & 63);
        self
    }

    /// This filter with `area` allowed again (never [`Area::NONE`]).
    pub fn including(mut self, area: Area) -> Self {
        if area != Area::NONE {
            self.exclude &= !(1 << (area.0 & 63));
        }
        self
    }

    /// This filter with `area` costing `cost` per metre.
    pub fn with_cost(mut self, area: Area, cost: f64) -> Self {
        self.costs[usize::from(area.0 & 63)] = cost;
        self
    }

    /// Whether `area` may be used.
    pub fn passes(&self, area: Area) -> bool {
        area.0 < 64 && self.exclude & (1 << area.0) == 0
    }

    fn cost(&self, area: Area) -> f64 {
        self.costs[usize::from(area.0 & 63)]
    }
}

/// What a waypoint of a [`Path`] marks.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum WaypointKind {
    /// The path's start.
    Start,
    /// A corner where the path turns.
    Corner,
    /// The start of off-mesh link `id`: from here, climb, jump or drop.
    LinkStart(u32),
    /// The end of off-mesh link `id`.
    LinkEnd(u32),
    /// The path's end (the goal, or the closest reachable point to it).
    End,
}

/// One waypoint of a string-pulled path.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Waypoint {
    /// World position.
    pub pos: DVec3,
    /// What it marks.
    pub kind: WaypointKind,
}

/// The polygons a path passes through, in order.
#[derive(Clone, Debug, PartialEq)]
pub struct Corridor {
    /// Polygons from start to end.
    pub polys: Vec<PolyRef>,
    /// How each step goes from `polys[i]` to `polys[i + 1]`.
    pub(crate) vias: Vec<Via>,
    /// False when the goal wasn't reachable and the corridor ends at the
    /// polygon closest to it.
    pub complete: bool,
}

impl Corridor {
    /// Off-mesh links in traversal order, with the entry point on the approached side.
    pub fn link_entries(&self) -> impl Iterator<Item = (usize, DVec3)> + '_ {
        self.vias.iter().filter_map(|via| match *via {
            Via::Link { link, from, .. } => Some((link, from)),
            Via::Edge { .. } => None,
        })
    }
}

/// A found path: its corridor and its waypoints.
#[derive(Clone, Debug, PartialEq)]
pub struct Path {
    /// The polygons.
    pub corridor: Corridor,
    /// The string-pulled waypoints, from start to end.
    pub waypoints: Vec<Waypoint>,
}

/// Result of [`NavMesh::raycast`].
#[derive(Clone, Debug, PartialEq)]
pub struct RayHit {
    /// Fraction of the segment travelled before hitting a wall; `None`
    /// when the segment reaches its end on the mesh.
    pub t: Option<f64>,
    /// The wall's horizontal normal, facing the start; zero when nothing was hit.
    pub normal: DVec3,
    /// Polygons visited, in order.
    pub polys: Vec<PolyRef>,
}

/// Orders f64 keys totally, then by polygon ref.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Key(f64, PolyRef, usize);

impl Eq for Key {}

impl PartialOrd for Key {
    fn partial_cmp(&self, o: &Self) -> Option<Ordering> {
        Some(self.cmp(o))
    }
}

impl Ord for Key {
    fn cmp(&self, o: &Self) -> Ordering {
        self.0
            .total_cmp(&o.0)
            .then(self.1.cmp(&o.1))
            .then(self.2.cmp(&o.2))
    }
}

struct Node {
    r: PolyRef,
    parent: Option<usize>,
    via: Option<Via>,
    pos: DVec3,
    g: f64,
    total: f64,
    closed: bool,
}

/// Twice the signed area of `a, b, c` in the xz plane; positive when `c`
/// is on the interior side of edge `a -> b` of a navmesh polygon.
fn tri2d(a: DVec3, b: DVec3, c: DVec3) -> f64 {
    (c.x - a.x) * (b.z - a.z) - (b.x - a.x) * (c.z - a.z)
}

fn same2d(a: DVec3, b: DVec3) -> bool {
    let (dx, dz) = (a.x - b.x, a.z - b.z);
    dx * dx + dz * dz < 1e-12
}

fn point_in_poly(v: &[DVec3], p: DVec3) -> bool {
    let mut c = false;
    let mut j = v.len() - 1;
    for i in 0..v.len() {
        let (vi, vj) = (v[i], v[j]);
        if ((vi.z > p.z) != (vj.z > p.z))
            && (p.x < (vj.x - vi.x) * (p.z - vi.z) / (vj.z - vi.z) + vi.x)
        {
            c = !c;
        }
        j = i;
    }
    c
}

fn closest_on_seg2d(p: DVec3, a: DVec3, b: DVec3) -> (f64, f64) {
    let (ex, ez) = (b.x - a.x, b.z - a.z);
    let l2 = ex * ex + ez * ez;
    let t = if l2 > 0.0 {
        (((p.x - a.x) * ex + (p.z - a.z) * ez) / l2).clamp(0.0, 1.0)
    } else {
        0.0
    };
    let (dx, dz) = (a.x + ex * t - p.x, a.z + ez * t - p.z);
    (dx * dx + dz * dz, t)
}

fn poly_area2d(v: &[DVec3]) -> f64 {
    (2..v.len())
        .map(|i| tri2d(v[0], v[i - 1], v[i]))
        .sum::<f64>()
        .abs()
        * 0.5
}

/// Detour's segment-polygon clip: entry and exit fractions and the edges
/// crossed there.
fn clip_segment(p0: DVec3, p1: DVec3, v: &[DVec3]) -> Option<(f64, f64, Option<usize>)> {
    let perp = |u: DVec3, w: DVec3| u.z * w.x - u.x * w.z;
    let (mut tmin, mut tmax) = (0.0f64, 1.0f64);
    let mut seg_max = None;
    let dir = p1 - p0;
    let n = v.len();
    let mut j = n - 1;
    for i in 0..n {
        let edge = v[i] - v[j];
        let diff = p0 - v[j];
        let num = perp(edge, diff);
        let den = -perp(edge, dir);
        if den.abs() < 1e-12 {
            if num < 0.0 {
                return None;
            }
            j = i;
            continue;
        }
        let t = num / den;
        if den < 0.0 {
            if t > tmin {
                tmin = t;
                if tmin > tmax {
                    return None;
                }
            }
        } else if t < tmax {
            tmax = t;
            seg_max = Some(j);
            if tmax < tmin {
                return None;
            }
        }
        j = i;
    }
    Some((tmin, tmax, seg_max))
}

impl NavMesh {
    fn poly_verts(tile: &Tile, i: usize) -> ([DVec3; MAX_POLY_VERTS], usize) {
        let p = &tile.polys[i];
        let n = usize::from(p.count);
        let mut v = [DVec3::ZERO; MAX_POLY_VERTS];
        for (k, slot) in v.iter_mut().enumerate().take(n) {
            *slot = tile.vert_world(p, k);
        }
        (v, n)
    }

    /// Surface height of polygon `r` at world `(x, z)` from its detail
    /// mesh, clamped to the nearest detail triangle when outside.
    pub fn poly_height(&self, r: PolyRef, x: f64, z: f64) -> Option<f64> {
        let tile = self.tiles.get(&r.tile)?;
        let i = r.poly as usize;
        tile.polys.get(i)?;
        let q = DVec3::new(x - tile.origin.x, 0.0, z - tile.origin.z);
        let orient =
            |a: DVec3, b: DVec3, c: DVec3| (b.x - a.x) * (c.z - a.z) - (b.z - a.z) * (c.x - a.x);
        let mut best: Option<(f64, f64)> = None;
        for t in tile.detail_triangles(i) {
            let [a, b, c] = t.map(|v| v.as_dvec3());
            let area = orient(a, b, c);
            if area.abs() < 1e-12 {
                continue;
            }
            let wa = orient(b, c, q) / area;
            let wb = orient(c, a, q) / area;
            let wc = 1.0 - wa - wb;
            let m = wa.min(wb).min(wc);
            let (ca, cb, cc) = (wa.max(0.0), wb.max(0.0), wc.max(0.0));
            let s = ca + cb + cc;
            let y = (ca * a.y + cb * b.y + cc * c.y) / s;
            if m >= -1e-9 {
                return Some(tile.origin.y + y);
            }
            if best.is_none_or(|bb| m > bb.0) {
                best = Some((m, y));
            }
        }
        best.map(|b| tile.origin.y + b.1)
    }

    /// The point of polygon `r` closest to `pos` (in plan, with the surface
    /// height there), and whether `pos` lies over the polygon.
    pub fn closest_point_on_poly(&self, r: PolyRef, pos: DVec3) -> Option<(DVec3, bool)> {
        let tile = self.tiles.get(&r.tile)?;
        let i = r.poly as usize;
        tile.polys.get(i)?;
        let (v, n) = Self::poly_verts(tile, i);
        let v = &v[..n];
        if point_in_poly(v, pos) {
            let y = self.poly_height(r, pos.x, pos.z)?;
            return Some((DVec3::new(pos.x, y, pos.z), true));
        }
        let mut best = (f64::MAX, DVec3::ZERO);
        let mut j = n - 1;
        for k in 0..n {
            let (d, t) = closest_on_seg2d(pos, v[j], v[k]);
            if d < best.0 {
                best = (d, v[j].lerp(v[k], t));
            }
            j = k;
        }
        let q = best.1;
        let y = self.poly_height(r, q.x, q.z)?;
        Some((DVec3::new(q.x, y, q.z), false))
    }

    /// The polygon passing `filter` nearest to `pos` within the box
    /// `pos ± extents`, and the nearest point on it. A polygon right under
    /// or over `pos` counts as one step closer. Ties go to the smaller ref.
    pub fn nearest(&self, pos: DVec3, extents: DVec3, filter: &Filter) -> Option<(PolyRef, DVec3)> {
        let (lo, hi) = (pos - extents, pos + extents);
        let a = TileCoord::containing(lo.x, lo.z, self.tile_size);
        let b = TileCoord::containing(hi.x, hi.z, self.tile_size);
        let mut best: Option<(f64, PolyRef, DVec3)> = None;
        for (&c, tile) in self
            .tiles
            .range(TileCoord::new(a.x, i32::MIN)..=TileCoord::new(b.x, i32::MAX))
        {
            if c.z < a.z || c.z > b.z {
                continue;
            }
            for (i, p) in tile.polys.iter().enumerate() {
                if !filter.passes(p.area) {
                    continue;
                }
                let d = tile.details[i];
                let dv =
                    &tile.detail_verts[d.vert_base as usize..(d.vert_base + d.vert_count) as usize];
                let (mut pl, mut ph) = (dv[0], dv[0]);
                for v in dv {
                    pl = pl.min(*v);
                    ph = ph.max(*v);
                }
                let (pl, ph) = (tile.origin + pl.as_dvec3(), tile.origin + ph.as_dvec3());
                if ph.x < lo.x
                    || pl.x > hi.x
                    || ph.y < lo.y
                    || pl.y > hi.y
                    || ph.z < lo.z
                    || pl.z > hi.z
                {
                    continue;
                }
                let r = PolyRef {
                    tile: c,
                    poly: i as u32,
                };
                let Some((q, over)) = self.closest_point_on_poly(r, pos) else {
                    continue;
                };
                let dist = if over {
                    let dy = ((pos.y - q.y).abs() - self.climb).max(0.0);
                    dy * dy
                } else {
                    (q - pos).length_squared()
                };
                if best.is_none_or(|bb| dist < bb.0) {
                    best = Some((dist, r, q));
                }
            }
        }
        best.map(|b| (b.1, b.2))
    }

    /// A* over polygons from `start` (on polygon `start_ref`) to `end` (on
    /// `end_ref`), costing each metre by its area's cost in `filter`.
    /// Equal costs are broken by polygon ref, so the result never depends
    /// on anything but the mesh. When `end` can't be reached the corridor
    /// leads to the polygon closest to it and is marked incomplete.
    pub fn find_path(
        &self,
        start_ref: PolyRef,
        start: DVec3,
        end_ref: PolyRef,
        end: DVec3,
        filter: &Filter,
    ) -> Corridor {
        self.find_path_with_links(start_ref, start, end_ref, end, filter, &[])
    }

    fn find_path_with_links(
        &self,
        start_ref: PolyRef,
        start: DVec3,
        end_ref: PolyRef,
        end: DVec3,
        filter: &Filter,
        allowed: &[usize],
    ) -> Corridor {
        const H_SCALE: f64 = 0.999;
        let mut nodes = vec![Node {
            r: start_ref,
            parent: None,
            via: None,
            pos: start,
            g: 0.0,
            total: start.distance(end) * H_SCALE,
            closed: false,
        }];
        let mut index: BTreeMap<PolyRef, usize> = BTreeMap::new();
        index.insert(start_ref, 0);
        let mut open = BinaryHeap::new();
        open.push(Reverse(Key(nodes[0].total, start_ref, 0)));
        let mut best = (start.distance(end), start_ref, 0usize);
        let mut found = None;
        let mut steps = Vec::new();
        while let Some(Reverse(Key(total, _, ni))) = open.pop() {
            if nodes[ni].closed || nodes[ni].total.to_bits() != total.to_bits() {
                continue;
            }
            nodes[ni].closed = true;
            let cur = nodes[ni].r;
            if cur == end_ref {
                found = Some(ni);
                break;
            }
            let Some((_, cp)) = self.poly(cur) else {
                continue;
            };
            let cur_cost = filter.cost(cp.area);
            let (cur_pos, cur_g) = (nodes[ni].pos, nodes[ni].g);
            self.steps_with_links(cur, &mut steps, allowed);
            for &(to, via) in &steps {
                let Some((_, tp)) = self.poly(to) else {
                    continue;
                };
                if !filter.passes(tp.area) {
                    continue;
                }
                let existing = index.get(&to).copied();
                let pos = match (existing, via) {
                    (Some(k), _) => nodes[k].pos,
                    (None, Via::Edge { left, right }) => (left + right) * 0.5,
                    (None, Via::Link { to: p, .. }) => p,
                };
                let mut cost = match via {
                    Via::Edge { .. } => cur_pos.distance(pos) * cur_cost,
                    Via::Link { link, from, to: p } => {
                        let la = self.links[link].area;
                        if !filter.passes(la) {
                            continue;
                        }
                        cur_pos.distance(from) * cur_cost
                            + from.distance(p) * filter.cost(la)
                            + p.distance(pos) * filter.cost(tp.area)
                    }
                };
                let h = if to == end_ref {
                    cost += pos.distance(end) * filter.cost(tp.area);
                    0.0
                } else {
                    pos.distance(end) * H_SCALE
                };
                let g = cur_g + cost;
                let total = g + h;
                let k = match existing {
                    Some(k) => {
                        if total >= nodes[k].total {
                            continue;
                        }
                        k
                    }
                    None => {
                        nodes.push(Node {
                            r: to,
                            parent: None,
                            via: None,
                            pos,
                            g: 0.0,
                            total: 0.0,
                            closed: false,
                        });
                        index.insert(to, nodes.len() - 1);
                        nodes.len() - 1
                    }
                };
                let n = &mut nodes[k];
                n.parent = Some(ni);
                n.via = Some(via);
                n.g = g;
                n.total = total;
                n.closed = false;
                open.push(Reverse(Key(total, to, k)));
                let hd = pos.distance(end);
                if hd < best.0 || (hd == best.0 && to < best.1) {
                    best = (hd, to, k);
                }
            }
        }
        let last = found.unwrap_or(best.2);
        let mut polys = Vec::new();
        let mut vias = Vec::new();
        let mut k = Some(last);
        while let Some(i) = k {
            polys.push(nodes[i].r);
            if let Some(v) = nodes[i].via {
                vias.push(v);
            }
            k = nodes[i].parent;
        }
        polys.reverse();
        vias.reverse();
        Corridor {
            polys,
            vias,
            complete: found.is_some(),
        }
    }

    /// The string-pulled (funnel) path along `corridor` from `start` to
    /// `end`, breaking at off-mesh links. For an incomplete corridor the
    /// path ends at the point of its last polygon closest to `end`.
    pub fn straight_path(&self, corridor: &Corridor, start: DVec3, end: DVec3) -> Vec<Waypoint> {
        let end = if corridor.complete {
            end
        } else {
            corridor
                .polys
                .last()
                .and_then(|&r| self.closest_point_on_poly(r, end))
                .map_or(end, |c| c.0)
        };
        let mut out = vec![Waypoint {
            pos: start,
            kind: WaypointKind::Start,
        }];
        let mut seg_start = start;
        let mut portals: Vec<(DVec3, DVec3)> = Vec::new();
        for via in &corridor.vias {
            match *via {
                Via::Edge { left, right } => portals.push((left, right)),
                Via::Link { link, from, to } => {
                    funnel(seg_start, &portals, from, &mut out);
                    let id = self.links[link].id;
                    push_point(&mut out, from, WaypointKind::LinkStart(id));
                    out.push(Waypoint {
                        pos: to,
                        kind: WaypointKind::LinkEnd(id),
                    });
                    portals.clear();
                    seg_start = to;
                }
            }
        }
        funnel(seg_start, &portals, end, &mut out);
        push_point(&mut out, end, WaypointKind::End);
        out
    }

    /// Nearest polygons to `start` and `end` (within 2 m in plan and the
    /// character's height), the corridor between them and its waypoints.
    pub fn path(&self, start: DVec3, end: DVec3, filter: &Filter) -> Option<Path> {
        self.path_with_links(start, end, filter, &[])
    }

    /// Discovery query treating the listed link indices as enabled locally.
    /// Does not change shared passability; waypoints retain link IDs.
    pub fn path_with_links(
        &self,
        start: DVec3,
        end: DVec3,
        filter: &Filter,
        allowed: &[usize],
    ) -> Option<Path> {
        let ext = DVec3::new(2.0, self.height, 2.0);
        let (sr, sp) = self.nearest(start, ext, filter)?;
        let (er, ep) = self.nearest(end, ext, filter)?;
        let corridor = self.find_path_with_links(sr, sp, er, ep, filter, allowed);
        let waypoints = self.straight_path(&corridor, sp, ep);
        Some(Path {
            corridor,
            waypoints,
        })
    }

    /// Walks the mesh in a straight line (in plan) from `start` on
    /// `start_ref` towards `end`, stopping at the first edge it can't cross.
    pub fn raycast(&self, start_ref: PolyRef, start: DVec3, end: DVec3, filter: &Filter) -> RayHit {
        let mut cur = start_ref;
        let mut polys = Vec::new();
        let mut steps = Vec::new();
        loop {
            let Some((tile, p)) = self.poly(cur) else {
                return RayHit {
                    t: Some(0.0),
                    normal: DVec3::ZERO,
                    polys,
                };
            };
            let (v, n) = Self::poly_verts(tile, cur.poly as usize);
            let Some((_, tmax, seg)) = clip_segment(start, end, &v[..n]) else {
                return RayHit {
                    t: Some(0.0),
                    normal: DVec3::ZERO,
                    polys,
                };
            };
            polys.push(cur);
            let Some(e) = seg else {
                return RayHit {
                    t: None,
                    normal: DVec3::ZERO,
                    polys,
                };
            };
            let hit = start.lerp(end, tmax);
            let (a, b) = (v[e], v[(e + 1) % n]);
            let along = closest_on_seg2d(hit, a, b).1;
            self.steps(cur, &mut steps);
            let next = steps.iter().find_map(|&(to, via)| {
                let Via::Edge { left, right } = via else {
                    return None;
                };
                let on_edge = match p.edge(e) {
                    Edge::Poly(q) => to.tile == cur.tile && to.poly == u32::from(q),
                    Edge::Portal(_) => {
                        to.tile != cur.tile && {
                            let t0 = closest_on_seg2d(left, a, b);
                            let t1 = closest_on_seg2d(right, a, b);
                            t0.0 < 1e-9
                                && t1.0 < 1e-9
                                && along >= t0.1 - 1e-6
                                && along <= t1.1 + 1e-6
                        }
                    }
                    Edge::Wall => false,
                };
                (on_edge && self.poly(to).is_some_and(|(_, q)| filter.passes(q.area))).then_some(to)
            });
            match next {
                Some(to) if polys.len() < 100_000 => cur = to,
                _ => {
                    let mut normal = DVec3::new(b.z - a.z, 0.0, -(b.x - a.x)).normalize_or_zero();
                    if normal.dot(start - hit) < 0.0 {
                        normal = -normal;
                    }
                    return RayHit {
                        t: Some(tmax),
                        normal,
                        polys,
                    };
                }
            }
        }
    }

    /// A random point anywhere on the mesh, polygons weighted by area.
    /// The same mesh and seed give the same point.
    pub fn random_point(&self, filter: &Filter, rng: &mut Rng) -> Option<(PolyRef, DVec3)> {
        let mut sel = None;
        let mut sum = 0.0;
        for (&c, tile) in &self.tiles {
            for (i, p) in tile.polys.iter().enumerate() {
                if !filter.passes(p.area) {
                    continue;
                }
                let (v, n) = Self::poly_verts(tile, i);
                let a = poly_area2d(&v[..n]);
                if a <= 0.0 {
                    continue;
                }
                sum += a;
                if rng.unit_f64() * sum <= a {
                    sel = Some(PolyRef {
                        tile: c,
                        poly: i as u32,
                    });
                }
            }
        }
        self.random_in(sel?, rng)
    }

    /// A random point on a polygon reachable from `start` on `start_ref`,
    /// weighted by area. Only polygons entered through edges that reach
    /// into the circle of `radius` around `start` are visited; as in
    /// Detour, the point itself may lie anywhere in its polygon, so a
    /// large polygon at the circle's edge can give a point outside it.
    /// The same mesh, start and seed give the same point.
    pub fn random_point_around(
        &self,
        start_ref: PolyRef,
        start: DVec3,
        radius: f64,
        filter: &Filter,
        rng: &mut Rng,
    ) -> Option<(PolyRef, DVec3)> {
        self.poly(start_ref)?;
        let mut g: BTreeMap<PolyRef, (f64, DVec3, bool)> = BTreeMap::new();
        g.insert(start_ref, (0.0, start, false));
        let mut open = BinaryHeap::new();
        open.push(Reverse(Key(0.0, start_ref, 0)));
        let mut sel = None;
        let mut sum = 0.0;
        let mut steps = Vec::new();
        while let Some(Reverse(Key(cost, cur, _))) = open.pop() {
            let entry = g[&cur];
            if entry.2 || entry.0.to_bits() != cost.to_bits() {
                continue;
            }
            g.insert(cur, (entry.0, entry.1, true));
            let (tile, _) = self.poly(cur)?;
            let (v, n) = Self::poly_verts(tile, cur.poly as usize);
            let a = poly_area2d(&v[..n]);
            if a > 0.0 {
                sum += a;
                if rng.unit_f64() * sum <= a {
                    sel = Some(cur);
                }
            }
            self.steps(cur, &mut steps);
            for &(to, via) in &steps {
                let Via::Edge { left, right } = via else {
                    continue;
                };
                if !self.poly(to).is_some_and(|(_, q)| filter.passes(q.area)) {
                    continue;
                }
                if closest_on_seg2d(start, left, right).0 > radius * radius {
                    continue;
                }
                let pos = (left + right) * 0.5;
                let ng = cost + entry.1.distance(pos);
                if g.get(&to).is_some_and(|e| e.2 || e.0 <= ng) {
                    continue;
                }
                g.insert(to, (ng, pos, false));
                open.push(Reverse(Key(ng, to, 0)));
            }
        }
        self.random_in(sel?, rng)
    }

    fn random_in(&self, r: PolyRef, rng: &mut Rng) -> Option<(PolyRef, DVec3)> {
        let (tile, _) = self.poly(r)?;
        let (v, n) = Self::poly_verts(tile, r.poly as usize);
        let areas: Vec<f64> = (2..n).map(|i| tri2d(v[0], v[i - 1], v[i]).abs()).collect();
        let total: f64 = areas.iter().sum();
        let (s, t) = (rng.unit_f64(), rng.unit_f64());
        let thr = s * total;
        let mut acc = 0.0;
        let mut k = areas.len() - 1;
        for (i, a) in areas.iter().enumerate() {
            if thr <= acc + a {
                k = i;
                break;
            }
            acc += a;
        }
        let u = ((thr - acc) / areas[k].max(1e-9)).clamp(0.0, 1.0);
        let w = t.sqrt();
        let (pa, pb, pc) = (v[0], v[k + 1], v[k + 2]);
        let q = pa * (1.0 - w) + pb * ((1.0 - u) * w) + pc * (u * w);
        let y = self.poly_height(r, q.x, q.z)?;
        Some((r, DVec3::new(q.x, y, q.z)))
    }
}

fn push_point(out: &mut Vec<Waypoint>, pos: DVec3, kind: WaypointKind) {
    if let Some(last) = out.last_mut()
        && same2d(last.pos, pos)
        && (last.pos.y - pos.y).abs() < 1e-6
    {
        if last.kind == WaypointKind::Corner {
            last.kind = kind;
        }
        if last.kind == kind || kind == WaypointKind::Corner {
            return;
        }
    }
    out.push(Waypoint { pos, kind });
}

/// The simple stupid funnel: tightens a funnel through `portals` and
/// emits a corner each time one side crosses the other.
fn funnel(start: DVec3, portals: &[(DVec3, DVec3)], end: DVec3, out: &mut Vec<Waypoint>) {
    let n = portals.len();
    let portal = |i: usize| if i < n { portals[i] } else { (end, end) };
    let (mut apex, mut pl, mut pr) = (start, start, start);
    let (mut li, mut ri) = (0usize, 0usize);
    let mut i = 0;
    let mut guard = 0;
    while i <= n {
        guard += 1;
        if guard > 100_000 {
            break;
        }
        let (left, right) = portal(i);
        if tri2d(apex, pr, right) <= 0.0 {
            if same2d(apex, pr) || tri2d(apex, pl, right) > 0.0 {
                pr = right;
                ri = i;
            } else {
                apex = pl;
                push_point(out, apex, WaypointKind::Corner);
                pr = apex;
                ri = li;
                i = li + 1;
                continue;
            }
        }
        if tri2d(apex, pl, left) >= 0.0 {
            if same2d(apex, pl) || tri2d(apex, pr, left) < 0.0 {
                pl = left;
                li = i;
            } else {
                apex = pr;
                push_point(out, apex, WaypointKind::Corner);
                pl = apex;
                li = ri;
                i = ri + 1;
                continue;
            }
        }
        i += 1;
    }
}
