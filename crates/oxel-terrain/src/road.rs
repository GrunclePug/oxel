//! Road graph construction, A* terrain routing, spline smoothing,
//! road beds and bridges (SPEC 5.19).
//!
//! Roads connect settlement sites along believable routes: following valleys,
//! contouring around slopes, switchbacking where a climb is steeper than the
//! road may be, and bridging rivers, all with road grades capped at the
//! recipe's limit. Routing runs after the river curves are derived, so the
//! bridges are found from the same channels that chunk sampling carves.

use std::cmp::Reverse;
use std::collections::BinaryHeap;

use oxel_core::libm;
use serde::{Deserialize, Serialize};

use crate::flow::{Grid, fu, u};
use crate::settlement::Site;
use crate::shape::segment_distance;
use crate::{CellKind, World};

/// Steepest global-grid slope a road may cross; steeper cells are cliffs.
pub(crate) const CLIFF_SLOPE: f64 = 0.55;

/// Height of a bridge deck above the highest water under it, metres.
const BRIDGE_CLEARANCE_M: f64 = 1.5;

/// Kind or tier of road.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub enum RoadKind {
    /// Main road connecting major towns.
    Main = 0,
    /// Path or minor road.
    Path = 1,
}

/// A bridge carrying a road over a river.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Bridge {
    /// Start abutment `(x, z)` in world metres.
    pub from: (f64, f64),
    /// End abutment `(x, z)` in world metres.
    pub to: (f64, f64),
    /// Height of the bridge deck in metres.
    pub deck_height: f64,
    /// Length of the bridge along the road in metres.
    pub length_m: f64,
    /// Width of the bridge deck in metres.
    pub width_m: f64,
    /// Index of the road carrying this bridge in [`World::roads`].
    pub road: u32,
    /// Index of the road point at the start abutment.
    pub first: u32,
    /// Index of the road point at the end abutment; the road's segments
    /// `first..last` are on the deck.
    pub last: u32,
}

impl Bridge {
    /// True if segment `i` (points `i` to `i + 1`) of its road is on the deck.
    pub fn carries(&self, i: usize) -> bool {
        (self.first as usize..self.last as usize).contains(&i)
    }
}

/// A routed and smoothed road spline.
#[derive(Clone, Debug, PartialEq)]
pub struct Road {
    /// Road kind (main road or path).
    pub kind: RoadKind,
    /// Road bed width in metres.
    pub width_m: f64,
    /// Banked shoulder / verge width in metres.
    pub verge_m: f64,
    /// 3D points `[x, y, z]` sampled along the road bed at 1-metre intervals.
    pub points: Vec<[f64; 3]>,
    /// Bridges along this road, if any.
    pub bridges: Vec<Bridge>,
}

impl Road {
    /// True if segment `i` (points `i` to `i + 1`) is on a bridge deck.
    pub fn on_bridge(&self, i: usize) -> bool {
        self.bridges.iter().any(|b| b.carries(i))
    }
}

/// A straight piece of a road spline reaching into a chunk or query area.
#[derive(Clone, Debug, PartialEq)]
pub struct RoadPiece {
    /// Index of the road this piece belongs to.
    pub road_id: u32,
    /// Road kind.
    pub kind: RoadKind,
    /// Road bed width in metres.
    pub width_m: f64,
    /// Verge width in metres.
    pub verge_m: f64,
    /// Start point `[x, y, z]`.
    pub from: [f64; 3],
    /// End point `[x, y, z]`.
    pub to: [f64; 3],
    /// Furthest distance at which this piece shapes the ground.
    pub reach: f64,
    /// Bounding box `[min_x, min_z, max_x, max_z]`.
    pub bbox: [f64; 4],
    /// True if this piece is on a bridge above the terrain.
    pub is_bridge: bool,
}

/// The cells roads may use, shared by site placement and routing so a
/// site is only placed where a road can reach it.
pub(crate) struct Routing {
    /// Cell heights in metres.
    pub h: Vec<f64>,
    /// Cell slopes (rise over run).
    pub slope: Vec<f64>,
    /// True where a road may run: dry land or a bridgeable river, not a cliff.
    pub pass: Vec<bool>,
    /// True for river cells.
    pub river: Vec<bool>,
    /// True for sea, lake and river cells.
    pub water: Vec<bool>,
    /// Connected component of each passable cell (from 1), 0 elsewhere.
    pub comp: Vec<u32>,
    /// For each move, the cells it passes between or through.
    through: Vec<Vec<Through>>,
    /// How far, metres, the ground a move passes over may stand off the
    /// straight line between its ends (beyond what the slope at its ends
    /// explains): the recipe's `max_cut_m`.
    max_cut_m: f64,
}

/// Moves a route may make: the eight neighbours, then moves up to four
/// cells long (knight moves and their wider kin, down to 14 degrees off an
/// axis), so a road can hold a steady grade across a slope at a shallow
/// angle to its contours.
const MOVES: [(isize, isize); 48] = [
    (-1, -1),
    (0, -1),
    (1, -1),
    (-1, 0),
    (1, 0),
    (-1, 1),
    (0, 1),
    (1, 1),
    (-2, -1),
    (-1, -2),
    (1, -2),
    (2, -1),
    (-2, 1),
    (-1, 2),
    (1, 2),
    (2, 1),
    (-3, -1),
    (-1, -3),
    (1, -3),
    (3, -1),
    (-3, 1),
    (-1, 3),
    (1, 3),
    (3, 1),
    (-3, -2),
    (-2, -3),
    (2, -3),
    (3, -2),
    (-3, 2),
    (-2, 3),
    (2, 3),
    (3, 2),
    (-4, -1),
    (-1, -4),
    (1, -4),
    (4, -1),
    (-4, 1),
    (-1, 4),
    (1, 4),
    (4, 1),
    (-4, -3),
    (-3, -4),
    (3, -4),
    (4, -3),
    (-4, 3),
    (-3, 4),
    (3, 4),
    (4, 3),
];

/// A cell a move passes between or through: its offset from the start,
/// how far along the move its centre lies (the dot product with the move,
/// 0 to the move's squared length), and how far off the move's line, in cells.
type Through = ((isize, isize), f64, f64);

/// Cells a move passes between or through, besides its ends: every cell
/// the straight line between the two centres touches, corners included.
fn through(dc: isize, dr: isize) -> Vec<Through> {
    let mut out: Vec<(isize, isize)> = Vec::new();
    if dc == 0 || dr == 0 {
        return Vec::new();
    }
    let fx = f64::from(i32::try_from(dc).expect("moves are at most 4 cells"));
    let fz = f64::from(i32::try_from(dr).expect("moves are at most 4 cells"));
    let len = libm::hypot(fx, fz);
    // Offsets a hair to either side of the line catch the cells it only
    // grazes at a corner.
    let (px, pz) = (-fz / len * 1e-3, fx / len * 1e-3);
    for k in 1..256u32 {
        let t = f64::from(k) / 256.0;
        for side in [-1.0, 1.0] {
            let x = fx * t + px * side;
            let z = fz * t + pz * side;
            #[expect(
                clippy::cast_possible_truncation,
                reason = "within 4 cells of the start"
            )]
            let cell = ((x + 0.5).floor() as isize, (z + 0.5).floor() as isize);
            if cell != (0, 0) && cell != (dc, dr) && !out.contains(&cell) {
                out.push(cell);
            }
        }
    }
    out.into_iter()
        .map(|(tc, tr)| {
            let (cx, cz) = (
                f64::from(i32::try_from(tc).expect("within 4 cells")),
                f64::from(i32::try_from(tr).expect("within 4 cells")),
            );
            // Kept as the integer dot product, so a move and its reverse
            // weigh their ends with the same products.
            let along = cx * fx + cz * fz;
            let off = (cx * fz - cz * fx).abs() / len;
            ((tc, tr), along, off)
        })
        .collect()
}

fn offset(g: Grid, i: usize, dc: isize, dr: isize) -> Option<usize> {
    let r = (i / g.nx).checked_add_signed(dr)?;
    let c = (i % g.nx).checked_add_signed(dc)?;
    (r < g.nz && c < g.nx).then_some(r * g.nx + c)
}

impl Routing {
    /// Builds the routing grid from cell heights and water, for the
    /// recipe's road limits.
    pub(crate) fn new(
        g: Grid,
        height: &[f32],
        kind: &[CellKind],
        river_width: &[f32],
        roads: &crate::recipe::Roads,
        threads: usize,
    ) -> Self {
        let max_bridge_m = roads.max_bridge_length_m;
        let h: Vec<f64> = height.iter().map(|&v| f64::from(v)).collect();
        let slope = crate::generate::slope(&h, g, threads);
        let river: Vec<bool> = (0..g.len())
            .map(|i| kind[i] == CellKind::Land && river_width[i] > 0.0)
            .collect();
        let pass: Vec<bool> = (0..g.len())
            .map(|i| {
                kind[i] == CellKind::Land
                    && slope[i] <= CLIFF_SLOPE
                    && f64::from(river_width[i]) <= max_bridge_m
            })
            .collect();
        let water: Vec<bool> = (0..g.len())
            .map(|i| kind[i] != CellKind::Land || river[i])
            .collect();
        let mut rt = Self {
            h,
            slope,
            pass,
            river,
            water,
            comp: vec![0; g.len()],
            through: MOVES.iter().map(|&(dc, dr)| through(dc, dr)).collect(),
            max_cut_m: roads.max_cut_m,
        };
        let mut next = 0u32;
        let mut stack = Vec::new();
        for start in 0..g.len() {
            if !rt.pass[start] || rt.comp[start] != 0 {
                continue;
            }
            next += 1;
            rt.comp[start] = next;
            stack.push(start);
            while let Some(c) = stack.pop() {
                for k in 0..MOVES.len() {
                    if let Some(nb) = rt.step(g, c, k)
                        && rt.comp[nb] == 0
                    {
                        rt.comp[nb] = next;
                        stack.push(nb);
                    }
                }
            }
        }
        rt
    }

    /// The cell move `k` from `c` reaches, if a road may make that move:
    /// both ends passable, no corner cut past a river or impassable cell,
    /// moves longer than a diagonal only between dry cells, and no cell
    /// passed over standing further off the line between the ends' heights
    /// than `max_cut_m` plus what the ends' slope explains (so a long move
    /// never leaps a gully, a ridge or a cut bank). The same in either
    /// direction.
    fn step(&self, g: Grid, c: usize, k: usize) -> Option<usize> {
        let (dc, dr) = MOVES[k];
        let nb = offset(g, c, dc, dr)?;
        if !self.pass[nb] {
            return None;
        }
        if dc != 0 && dr != 0 {
            if k >= 8 && (self.river[c] || self.river[nb]) {
                return None;
            }
            let q = f64::from(i32::try_from(dc * dc + dr * dr).expect("at most 32"));
            let lean = (self.slope[c] + self.slope[nb]) * 0.5 * g.cell;
            for &((tc, tr), along, off) in &self.through[k] {
                let t = offset(g, c, tc, tr)?;
                if !self.pass[t] || self.river[t] {
                    return None;
                }
                let line = (self.h[c] * (q - along) + self.h[nb] * along) / q;
                if (self.h[t] - line).abs() > self.max_cut_m + lean * off {
                    return None;
                }
            }
        }
        Some(nb)
    }

    /// The passable cell nearest `centre` within `radius`, lowest index first on ties.
    pub(crate) fn anchor(&self, g: Grid, centre: (f64, f64), radius: f64) -> Option<usize> {
        let col = ((centre.0 + g.half_x) / g.cell).floor();
        let row = ((centre.1 + g.half_z) / g.cell).floor();
        let reach = (radius / g.cell).ceil().max(1.0);
        let nx = fu(g.nx);
        let nz = fu(g.nz);
        let mut best: Option<(f64, usize)> = None;
        let mut r = (row - reach).max(0.0);
        while r <= (row + reach).min(nz - 1.0) {
            let mut c = (col - reach).max(0.0);
            while c <= (col + reach).min(nx - 1.0) {
                #[expect(
                    clippy::cast_possible_truncation,
                    clippy::cast_sign_loss,
                    reason = "row and column are clamped to 0..nz and 0..nx"
                )]
                let i = r as usize * g.nx + c as usize;
                if self.pass[i] {
                    let (x, z) = g.centre(i);
                    let d = libm::hypot(x - centre.0, z - centre.1);
                    if d <= radius.max(g.cell) && best.is_none_or(|(bd, _)| d < bd) {
                        best = Some((d, i));
                    }
                }
                c += 1.0;
            }
            r += 1.0;
        }
        best.map(|(_, i)| i)
    }
}

/// A node for the A* priority queue.
#[derive(Clone, Copy, PartialEq)]
struct AStarNode {
    cost: f64,
    cell: u32,
}

impl Eq for AStarNode {}

impl PartialOrd for AStarNode {
    fn partial_cmp(&self, other: &Self) -> Option<std::cmp::Ordering> {
        Some(self.cmp(other))
    }
}

impl Ord for AStarNode {
    fn cmp(&self, other: &Self) -> std::cmp::Ordering {
        self.cost
            .total_cmp(&other.cost)
            .then_with(|| self.cell.cmp(&other.cell))
    }
}

/// Disjoint-set union (Union-Find) for Kruskal's MST.
struct Dsu {
    parent: Vec<usize>,
}

impl Dsu {
    fn new(n: usize) -> Self {
        Self {
            parent: (0..n).collect(),
        }
    }

    fn find(&mut self, i: usize) -> usize {
        let mut root = i;
        while root != self.parent[root] {
            root = self.parent[root];
        }
        let mut curr = i;
        while curr != root {
            let nxt = self.parent[curr];
            self.parent[curr] = root;
            curr = nxt;
        }
        root
    }

    fn union(&mut self, i: usize, j: usize) -> bool {
        let root_i = self.find(i);
        let root_j = self.find(j);
        if root_i != root_j {
            self.parent[root_i] = root_j;
            true
        } else {
            false
        }
    }
}

/// Catmull-Rom interpolation for a cubic spline segment at parameter `t` in `[0, 1]`.
fn catmull_rom(
    p0: (f64, f64),
    p1: (f64, f64),
    p2: (f64, f64),
    p3: (f64, f64),
    t: f64,
) -> (f64, f64) {
    let t2 = t * t;
    let t3 = t2 * t;
    let x = 0.5
        * ((2.0 * p1.0)
            + (-p0.0 + p2.0) * t
            + (2.0 * p0.0 - 5.0 * p1.0 + 4.0 * p2.0 - p3.0) * t2
            + (-p0.0 + 3.0 * p1.0 - 3.0 * p2.0 + p3.0) * t3);
    let z = 0.5
        * ((2.0 * p1.1)
            + (-p0.1 + p2.1) * t
            + (2.0 * p0.1 - 5.0 * p1.1 + 4.0 * p2.1 - p3.1) * t2
            + (-p0.1 + 3.0 * p1.1 - 3.0 * p2.1 + p3.1) * t3);
    (x, z)
}

/// Simplifies a polyline using the Ramer-Douglas-Peucker algorithm.
fn simplify_polyline(pts: &[(f64, f64)], epsilon: f64) -> Vec<(f64, f64)> {
    if pts.len() <= 2 {
        return pts.to_vec();
    }
    let mut max_dist = 0.0;
    let mut index = 0;
    let start = pts[0];
    let end = pts[pts.len() - 1];

    for (i, &pt) in pts.iter().enumerate().take(pts.len() - 1).skip(1) {
        let (d, _) = segment_distance(pt, start, end);
        if d > max_dist {
            max_dist = d;
            index = i;
        }
    }

    if max_dist > epsilon {
        let mut left = simplify_polyline(&pts[..=index], epsilon);
        let right = simplify_polyline(&pts[index..], epsilon);
        left.pop();
        left.extend(right);
        left
    } else {
        vec![start, end]
    }
}

/// Cost of a route step, per metre, steeper than the planned grade: high
/// enough that A* only takes one where no gentler way exists at all.
const TOO_STEEP: f64 = 1.0e5;

/// Cost of every step onto a river cell, on top of its length.
const RIVER_STEP: f64 = 120.0;

/// Routes an A* path between two cells of one component, holding every
/// step between cell centres to `plan_grade` wherever the ground allows.
fn astar_route(
    start: usize,
    goal: usize,
    g: Grid,
    rt: &Routing,
    plan_grade: f64,
) -> Option<Vec<usize>> {
    let len = g.len();
    let mut dist = vec![f64::MAX; len];
    let mut came_from = vec![u32::MAX; len];
    let mut heap = BinaryHeap::new();

    let (gx, gz) = g.centre(goal);
    let heuristic = |c: usize| {
        let (x, z) = g.centre(c);
        libm::hypot(x - gx, z - gz)
    };
    // A dry cell beside a river, lake or the sea: roads keep off the banks
    // and shores except to cross.
    let by_water =
        |c: usize| !rt.water[c] && (0..8).any(|k| g.neighbour(c, k).is_some_and(|nb| rt.water[nb]));

    dist[start] = 0.0;
    heap.push(Reverse(AStarNode {
        cost: heuristic(start),
        cell: u(start),
    }));

    while let Some(Reverse(AStarNode { cost, cell })) = heap.pop() {
        let c = cell as usize;
        if cost > dist[c] + heuristic(c) {
            continue;
        }
        if c == goal {
            let mut path = vec![c];
            let mut curr = c;
            while curr != start {
                let prev = came_from[curr] as usize;
                path.push(prev);
                curr = prev;
            }
            path.reverse();
            return Some(path);
        }

        for (k, &(dc, dr)) in MOVES.iter().enumerate() {
            let Some(nb) = rt.step(g, c, k) else {
                continue;
            };
            let step_m = g.cell * libm::sqrt(fu((dc * dc + dr * dr).unsigned_abs()));
            let grade = (rt.h[nb] - rt.h[c]).abs() / step_m;
            let q = grade / plan_grade;
            let slope_factor = if q <= 1.0 {
                1.0 + 3.0 * q * q
            } else {
                TOO_STEEP
            };
            let mut edge_cost = step_m * slope_factor;
            // Every river step costs, so a route crosses where the channel is
            // narrow and never runs along it.
            if rt.river[nb] {
                edge_cost += RIVER_STEP;
            }
            if by_water(nb) {
                edge_cost += step_m;
            }
            let new_d = dist[c] + edge_cost;
            if new_d < dist[nb] {
                dist[nb] = new_d;
                came_from[nb] = u(c);
                heap.push(Reverse(AStarNode {
                    cost: new_d + heuristic(nb),
                    cell: u(nb),
                }));
            }
        }
    }

    None
}

/// Smooths a routed cell path into points about one metre apart, from
/// `a`'s centre to `b`'s.
fn spline(g: Grid, a: (f64, f64), b: (f64, f64), cells: &[usize]) -> Vec<(f64, f64)> {
    let mut raw_pts = Vec::with_capacity(cells.len() + 2);
    raw_pts.push(a);
    raw_pts.extend(cells.iter().map(|&c| g.centre(c)));
    raw_pts.push(b);
    let ctrl = simplify_polyline(&raw_pts, g.cell * 0.4);

    let mut out: Vec<(f64, f64)> = Vec::new();
    let n = ctrl.len();
    for i in 0..n - 1 {
        let p1 = ctrl[i];
        let p2 = ctrl[i + 1];
        let p0 = if i > 0 {
            ctrl[i - 1]
        } else {
            (2.0 * p1.0 - p2.0, 2.0 * p1.1 - p2.1)
        };
        let p3 = if i + 2 < n {
            ctrl[i + 2]
        } else {
            (2.0 * p2.0 - p1.0, 2.0 * p2.1 - p1.1)
        };
        let seg_len = libm::hypot(p2.0 - p1.0, p2.1 - p1.1);
        let steps = seg_len.ceil().max(1.0);
        let mut s = 0.0;
        while s < steps {
            let p = catmull_rom(p0, p1, p2, p3, s / steps);
            if out
                .last()
                .is_none_or(|l: &(f64, f64)| libm::hypot(p.0 - l.0, p.1 - l.1) >= 0.5)
            {
                out.push(p);
            }
            s += 1.0;
        }
    }
    if out
        .last()
        .is_some_and(|l| libm::hypot(b.0 - l.0, b.1 - l.1) < 0.5)
    {
        out.pop();
    }
    out.push(b);
    out
}

/// Planned grades between cell centres, as fractions of `max_grade`, tried
/// in turn until a road's bed stays within `max_cut_m` of the ground.
const PLAN_FACTORS: [f64; 5] = [0.85, 0.7, 0.55, 0.4, 0.3];

/// Height a road bed keeps above any water off a bridge, metres.
pub const ROAD_DRY_M: f64 = 0.5;

/// The roads, every bridge, and the names of sites no road reaches.
pub(crate) type Network = (Vec<Road>, Vec<Bridge>, Vec<String>);

/// Routes the road network between the world's sites. Needs the world's
/// river curves derived (chunk sampling's ground), and no roads yet.
pub(crate) fn route(w: &World, threads: usize) -> Network {
    let r = &w.recipe;
    let rd = &r.roads;
    let sites = &w.sites;
    if sites.len() < 2 {
        return (Vec::new(), Vec::new(), Vec::new());
    }
    let g = Grid {
        nx: w.nx,
        nz: w.nz,
        cell: w.cell,
        half_x: w.half_x,
        half_z: w.half_z,
    };
    let rt = Routing::new(g, &w.height, &w.kind, &w.river_width, rd, threads);
    let anchors: Vec<Option<usize>> = sites
        .iter()
        .map(|s| rt.anchor(g, s.centre, s.radius_m))
        .collect();
    let comp_of = |i: usize| anchors[i].map_or(0, |c| rt.comp[c]);
    let (unreached, mut pairs) = if rd.per_landmass {
        let unreached: Vec<String> = (0..sites.len())
            .filter(|&i| comp_of(i) == 0)
            .map(|i| sites[i].name.clone())
            .collect();
        let mut pairs = Vec::new();
        for i in 0..sites.len() {
            let ci = comp_of(i);
            if ci == 0 {
                continue;
            }
            for j in i + 1..sites.len() {
                if comp_of(j) == ci {
                    let (x1, z1) = sites[i].centre;
                    let (x2, z2) = sites[j].centre;
                    pairs.push((libm::hypot(x2 - x1, z2 - z1), i, j));
                }
            }
        }
        (unreached, pairs)
    } else {
        // The network spans the component holding the most sites (the first on ties).
        let main = (0..sites.len())
            .map(comp_of)
            .filter(|&c| c != 0)
            .max_by_key(|&c| {
                (
                    (0..sites.len()).filter(|&i| comp_of(i) == c).count(),
                    Reverse(c),
                )
            })
            .unwrap_or(0);
        let unreached: Vec<String> = (0..sites.len())
            .filter(|&i| comp_of(i) != main || main == 0)
            .map(|i| sites[i].name.clone())
            .collect();
        let mut pairs = Vec::new();
        for i in 0..sites.len() {
            for j in i + 1..sites.len() {
                if comp_of(i) == main && comp_of(j) == main && main != 0 {
                    let (x1, z1) = sites[i].centre;
                    let (x2, z2) = sites[j].centre;
                    pairs.push((libm::hypot(x2 - x1, z2 - z1), i, j));
                }
            }
        }
        (unreached, pairs)
    };
    pairs.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)).then(a.2.cmp(&b.2)));
    let mut dsu = Dsu::new(sites.len());
    let mut edges = Vec::new();
    let mut rest = Vec::new();
    for (_, i, j) in pairs {
        if dsu.union(i, j) {
            edges.push((i, j));
        } else {
            rest.push((i, j));
        }
    }
    edges.extend(rest.into_iter().take(rd.extra_loop_edges as usize));

    let mut roads = Vec::new();
    let mut bridges = Vec::new();
    for (a, b) in edges {
        let (sa, sb) = (&sites[a], &sites[b]);
        let (Some(ca), Some(cb)) = (anchors[a], anchors[b]) else {
            continue;
        };
        let is_main = sa.tier == 1 && sb.tier == 1;
        let road_id = u(roads.len());
        // Plan between cell centres a little under the grade, and tighter
        // while the smoothed road would still cut or fill deeper than
        // `max_cut_m` or bridge further than `max_bridge_length_m`; keep the
        // first road within both, else the one that misses them least.
        let mut best: Option<(f64, Road)> = None;
        for factor in PLAN_FACTORS {
            let cells = astar_route(ca, cb, g, &rt, factor * rd.max_grade)
                .expect("sites in one routing component are joined by passable moves");
            let (road, excess) =
                build_road(w, sites, g, sa.centre, sb.centre, &cells, is_main, road_id);
            let done = excess <= 0.0;
            if best.as_ref().is_none_or(|(e, _)| excess < *e) {
                best = Some((excess, road));
            }
            if done {
                break;
            }
        }
        let (_, road) = best.expect("PLAN_FACTORS is not empty");
        bridges.extend_from_slice(&road.bridges);
        roads.push(road);
    }
    (roads, bridges, unreached)
}

/// Height a road point is pinned to: a site's platform inside its footprint.
fn platform_at(sites: &[Site], x: f64, z: f64) -> Option<f64> {
    sites
        .iter()
        .find(|s| libm::hypot(x - s.centre.0, z - s.centre.1) <= s.radius_m)
        .map(|s| s.platform_height_at(x, z))
}

/// Builds one road: spline, bridges over every river channel the road bed
/// would touch, and a vertical profile following the ground within the
/// grade. Also returns how far it misses its bounds (cut or fill depth,
/// height above water, bridge length): at most 0 when it meets them all.
#[expect(clippy::too_many_arguments, reason = "one call site, plain inputs")]
fn build_road(
    w: &World,
    sites: &[Site],
    g: Grid,
    a: (f64, f64),
    b: (f64, f64),
    cells: &[usize],
    is_main: bool,
    road_id: u32,
) -> (Road, f64) {
    let rd = &w.recipe.roads;
    let (kind, width_m) = if is_main {
        (RoadKind::Main, rd.main_width_m)
    } else {
        (RoadKind::Path, rd.path_width_m)
    };
    let verge_m = rd.verge_m;
    let reach = width_m / 2.0 + verge_m;
    let pts = spline(g, a, b, cells);
    let n = pts.len();

    // Points whose bed or verge would reach a river channel (plus a metre).
    let wet: Vec<Option<f64>> = pts
        .iter()
        .map(|&(x, z)| w.river_within(x, z, reach + 1.0))
        .collect();
    let mut spans: Vec<(usize, usize)> = Vec::new();
    let mut i = 0;
    while i < n {
        if wet[i].is_none() {
            i += 1;
            continue;
        }
        let mut j = i;
        while j + 1 < n && wet[j + 1].is_some() {
            j += 1;
        }
        let (s, e) = (i.saturating_sub(1), (j + 1).min(n - 1));
        match spans.last_mut() {
            Some(last) if s <= last.1 + 3 => last.1 = e,
            _ => spans.push((s, e)),
        }
        i = j + 1;
    }

    let mut prof: Vec<f64> = pts.iter().map(|&(x, z)| w.height_at(x, z)).collect();
    let mut fixed = vec![false; n];
    for (k, &(x, z)) in pts.iter().enumerate() {
        if let Some(hp) = platform_at(sites, x, z) {
            prof[k] = hp;
            fixed[k] = true;
        }
    }
    let mut road_bridges = Vec::new();
    for &(s, e) in &spans {
        let water = (s..=e).filter_map(|k| wet[k]).fold(f64::MIN, f64::max);
        let deck = prof[s].max(prof[e]).max(water + BRIDGE_CLEARANCE_M);
        for k in s..=e {
            prof[k] = deck;
            fixed[k] = true;
        }
        let length_m = (s..e)
            .map(|k| libm::hypot(pts[k + 1].0 - pts[k].0, pts[k + 1].1 - pts[k].1))
            .sum();
        road_bridges.push(Bridge {
            from: pts[s],
            to: pts[e],
            deck_height: deck,
            length_m,
            width_m,
            road: road_id,
            first: u(s),
            last: u(e),
        });
    }

    // Off bridges and pads the bed stays clear of any water beside it.
    let ground = prof.clone();
    let floor: Vec<f64> = (0..n)
        .map(|k| {
            if fixed[k] {
                return f64::MIN;
            }
            w.water_surface_at(pts[k].0, pts[k].1)
                .map_or(f64::MIN, |s| s + ROAD_DRY_M)
        })
        .collect();

    // Forward and backward passes hold every free point within the grade
    // of its neighbours and above its floor, until nothing moves; platforms
    // and decks stay put. The route supplies the grade, so these passes
    // only smooth the ground's small bumps.
    let max_step = rd.max_grade * 0.95;
    for _ in 0..256 {
        let mut moved = false;
        for k in 1..n {
            if !fixed[k] {
                let d = libm::hypot(pts[k].0 - pts[k - 1].0, pts[k].1 - pts[k - 1].1);
                let v = prof[k]
                    .clamp(prof[k - 1] - max_step * d, prof[k - 1] + max_step * d)
                    .max(floor[k]);
                moved |= v != prof[k];
                prof[k] = v;
            }
        }
        for k in (0..n - 1).rev() {
            if !fixed[k] {
                let d = libm::hypot(pts[k + 1].0 - pts[k].0, pts[k + 1].1 - pts[k].1);
                let v = prof[k]
                    .clamp(prof[k + 1] - max_step * d, prof[k + 1] + max_step * d)
                    .max(floor[k]);
                moved |= v != prof[k];
                prof[k] = v;
            }
        }
        if !moved {
            break;
        }
    }

    // How far the road misses its bounds: cut or fill beyond `max_cut_m`,
    // a bed under its floor, a bridge longer than `max_bridge_length_m`.
    let mut excess = f64::MIN;
    for k in 0..n {
        if !fixed[k] {
            excess = excess
                .max((prof[k] - ground[k]).abs() - rd.max_cut_m)
                .max(floor[k] - prof[k]);
        }
    }
    for b in &road_bridges {
        excess = excess.max(b.length_m - rd.max_bridge_length_m);
    }

    let road = Road {
        kind,
        width_m,
        verge_m,
        points: pts
            .iter()
            .zip(&prof)
            .map(|(&(x, z), &y)| [x, y, z])
            .collect(),
        bridges: road_bridges,
    };
    (road, excess)
}

/// Arc length either side of a point over which a switchback's heading
/// change is measured, metres.
pub const SWITCHBACK_ARM_M: f64 = 30.0;
/// Smallest heading change that makes a switchback, degrees.
pub const SWITCHBACK_TURN_DEG: f64 = 120.0;
/// Arc length either side of a switchback over which the road must climb.
pub const SWITCHBACK_REACH_M: f64 = 100.0;
/// Least climb across [`SWITCHBACK_REACH_M`] either side, metres.
pub const SWITCHBACK_CLIMB_M: f64 = 15.0;

/// A hairpin turn on a road climbing a slope.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Switchback {
    /// Index of the road point at the tip of the turn.
    pub point: usize,
    /// The tip `(x, z)` in world metres.
    pub at: (f64, f64),
    /// Heading change between the chords [`SWITCHBACK_ARM_M`] either side of
    /// the tip, degrees.
    pub turn_deg: f64,
    /// Height gained between [`SWITCHBACK_REACH_M`] before and after the
    /// tip (or the road's ends, if nearer), metres.
    pub climb_m: f64,
}

/// The switchbacks on `road`: points off any bridge where the heading,
/// measured over [`SWITCHBACK_ARM_M`] of arc either side, turns by at least
/// [`SWITCHBACK_TURN_DEG`], and the bed climbs at least
/// [`SWITCHBACK_CLIMB_M`] across [`SWITCHBACK_REACH_M`] of arc either side.
/// Each run of such points counts once, at its sharpest turn.
pub fn switchbacks(road: &Road) -> Vec<Switchback> {
    let p = &road.points;
    let n = p.len();
    if n < 3 {
        return Vec::new();
    }
    let mut arc = vec![0.0; n];
    for k in 1..n {
        arc[k] = arc[k - 1] + libm::hypot(p[k][0] - p[k - 1][0], p[k][2] - p[k - 1][2]);
    }
    let total = arc[n - 1];
    // The point on the road at arc length `s` (clamped to the ends), and the
    // segment it lies on.
    let at = |s: f64| -> ([f64; 3], usize) {
        let s = s.clamp(0.0, total);
        let k = arc.partition_point(|&v| v <= s).clamp(1, n - 1) - 1;
        let len = arc[k + 1] - arc[k];
        let t = if len > 0.0 { (s - arc[k]) / len } else { 0.0 };
        ([0, 1, 2].map(|c| p[k][c] + (p[k + 1][c] - p[k][c]) * t), k)
    };
    let mut out: Vec<Switchback> = Vec::new();
    let mut prev_hit = false;
    for i in 0..n {
        let s = arc[i];
        let mut hit = None;
        if s >= SWITCHBACK_ARM_M && s <= total - SWITCHBACK_ARM_M {
            let (a, ka) = at(s - SWITCHBACK_ARM_M);
            let (b, kb) = at(s + SWITCHBACK_ARM_M);
            let off_bridges = (ka..=kb).all(|k| !road.on_bridge(k));
            let v1 = (p[i][0] - a[0], p[i][2] - a[2]);
            let v2 = (b[0] - p[i][0], b[2] - p[i][2]);
            let turn_deg = libm::atan2(v1.0 * v2.1 - v1.1 * v2.0, v1.0 * v2.0 + v1.1 * v2.1)
                .abs()
                .to_degrees();
            let climb_m = (at(s + SWITCHBACK_REACH_M).0[1] - at(s - SWITCHBACK_REACH_M).0[1]).abs();
            if off_bridges && turn_deg >= SWITCHBACK_TURN_DEG && climb_m >= SWITCHBACK_CLIMB_M {
                hit = Some(Switchback {
                    point: i,
                    at: (p[i][0], p[i][2]),
                    turn_deg,
                    climb_m,
                });
            }
        }
        match hit {
            Some(h) if prev_hit => {
                let last = out.last_mut().expect("a run has a switchback");
                if h.turn_deg > last.turn_deg {
                    *last = h;
                }
            }
            Some(h) => out.push(h),
            None => {}
        }
        prev_hit = hit.is_some();
    }
    out
}

/// Generates deterministic intra-settlement street networks (central cobbled
/// plaza ring, branching secondary lanes, and narrow yard footpaths) inside
/// each site platform when `recipe.settlements.streets` is enabled.
pub(crate) fn settlement_streets(w: &World, main_roads: &[Road]) -> Vec<Road> {
    let mut out = Vec::new();
    for (site_idx, site) in w.sites.iter().enumerate() {
        let (cx, cz) = site.centre;
        let r_site = site.radius_m;
        // Anchor angle from the first highway entering this site, else deterministic seed angle.
        let base_angle = main_roads
            .iter()
            .flat_map(|r| r.points.iter())
            .filter(|p| {
                let d = libm::hypot(p[0] - cx, p[2] - cz);
                d > r_site * 0.35 && d < r_site * 0.9
            })
            .min_by(|a, b| {
                let da = libm::hypot(a[0] - cx, a[2] - cz);
                let db = libm::hypot(b[0] - cx, b[2] - cz);
                da.total_cmp(&db)
            })
            .map_or((site_idx as f64) * 1.13, |p| {
                libm::atan2(p[2] - cz, p[0] - cx)
            });

        let dry = |x: f64, z: f64| site.contains(x, z) && w.water_surface_at(x, z).is_none();
        let make_pt = |x: f64, z: f64| [x, w.ground_height_at(x, z), z];

        // 1. Focal cobbled plaza ring around the town centre (split on water so coastal arcs never bridge wet gaps).
        let plaza_r = if r_site >= 100.0 {
            21.0
        } else if r_site >= 70.0 {
            16.5
        } else if r_site >= 50.0 {
            13.0
        } else {
            9.0
        };
        let ring_steps = 24_usize;
        let mut ring_runs: Vec<Vec<[f64; 3]>> = Vec::new();
        let mut current = Vec::new();
        for k in 0..=ring_steps {
            let a = base_angle + (k as f64) * std::f64::consts::TAU / (ring_steps as f64);
            let px = cx + plaza_r * libm::cos(a);
            let pz = cz + plaza_r * libm::sin(a);
            if dry(px, pz) {
                current.push(make_pt(px, pz));
            } else if current.len() >= 4 {
                ring_runs.push(std::mem::take(&mut current));
            } else {
                current.clear();
            }
        }
        if current.len() >= 4 {
            ring_runs.push(current);
        }
        for ring in ring_runs {
            out.push(Road {
                kind: if r_site >= 70.0 {
                    RoadKind::Main
                } else {
                    RoadKind::Path
                },
                width_m: if r_site >= 70.0 { 4.6 } else { 3.2 },
                verge_m: 1.5,
                points: ring,
                bridges: Vec::new(),
            });
        }

        // 2. Branching secondary streets radiating from the plaza ring.
        let spoke_count: usize = if r_site >= 100.0 {
            4
        } else if r_site >= 70.0 {
            3
        } else if r_site >= 50.0 {
            2
        } else {
            0
        };
        let mut spoke_tips = Vec::new();
        for s in 0..spoke_count {
            let offset = (s as f64 + 0.5) * std::f64::consts::TAU / (spoke_count as f64);
            let ang = base_angle + offset;
            let max_len = r_site * 0.80;
            let mut pts = Vec::new();
            let dir_x = libm::cos(ang);
            let dir_z = libm::sin(ang);
            let perp_x = -dir_z;
            let perp_z = dir_x;
            let sway_sign = if (site_idx + s).is_multiple_of(2) {
                1.0
            } else {
                -1.0
            };
            let steps = ((max_len - plaza_r).max(6.0) / 2.0).ceil() as usize;
            for k in 0..=steps {
                let t = (k as f64) / (steps as f64);
                let dist = plaza_r + (max_len - plaza_r) * t;
                let sway = sway_sign * 3.2 * libm::sin(t * std::f64::consts::PI);
                let px = cx + dir_x * dist + perp_x * sway;
                let pz = cz + dir_z * dist + perp_z * sway;
                if !dry(px, pz) {
                    break;
                }
                pts.push(make_pt(px, pz));
            }
            if pts.len() >= 5 {
                if let Some(&mid) = pts.get(pts.len() / 2) {
                    spoke_tips.push((ang, mid));
                }
                out.push(Road {
                    kind: RoadKind::Main,
                    width_m: 3.6,
                    verge_m: 1.4,
                    points: pts,
                    bridges: Vec::new(),
                });
            }
        }

        // 3. Narrow dirt residential/outskirt footpaths arcing between mid-spokes,
        // anchored squarely to the sampled spoke centreline endpoints.
        if r_site >= 70.0 && spoke_tips.len() >= 2 {
            for s in 0..spoke_tips.len() {
                let p0 = spoke_tips[s].1;
                let p1 = spoke_tips[(s + 1) % spoke_tips.len()].1;
                let r0 = libm::hypot(p0[0] - cx, p0[2] - cz);
                let r1 = libm::hypot(p1[0] - cx, p1[2] - cz);
                let a0 = libm::atan2(p0[2] - cz, p0[0] - cx);
                let a1 = libm::atan2(p1[2] - cz, p1[0] - cx);
                let mut da = a1 - a0;
                while da <= 0.0 {
                    da += std::f64::consts::TAU;
                }
                if da > std::f64::consts::PI * 1.1 {
                    continue;
                }
                let mid_r = 0.5 * (r0 + r1);
                let mut pts = Vec::new();
                let mut complete = true;
                let steps = ((mid_r * da) / 2.5).ceil().max(4.0) as usize;
                for k in 0..=steps {
                    let pt = if k == 0 {
                        p0
                    } else if k == steps {
                        p1
                    } else {
                        let t = (k as f64) / (steps as f64);
                        let a = a0 + da * t;
                        let r = r0 + (r1 - r0) * t + 2.4 * libm::sin(t * std::f64::consts::PI);
                        make_pt(cx + r * libm::cos(a), cz + r * libm::sin(a))
                    };
                    if !dry(pt[0], pt[2]) {
                        complete = false;
                        break;
                    }
                    pts.push(pt);
                }
                if complete && pts.len() >= 4 {
                    out.push(Road {
                        kind: RoadKind::Path,
                        width_m: 2.3,
                        verge_m: 1.0,
                        points: pts,
                        bridges: Vec::new(),
                    });
                }
            }
        }
    }
    out
}

/// Converts roads into spatial indexed `RoadPiece` segments for chunk sampling.
pub(crate) fn build_road_pieces(roads: &[Road]) -> Vec<RoadPiece> {
    let mut pieces = Vec::new();
    for (road_id, road) in roads.iter().enumerate() {
        let reach = road.width_m / 2.0 + road.verge_m;
        for (i, window) in road.points.windows(2).enumerate() {
            let from = window[0];
            let to = window[1];
            pieces.push(RoadPiece {
                road_id: u(road_id),
                kind: road.kind,
                width_m: road.width_m,
                verge_m: road.verge_m,
                from,
                to,
                reach,
                bbox: [
                    from[0].min(to[0]) - reach,
                    from[2].min(to[2]) - reach,
                    from[0].max(to[0]) + reach,
                    from[2].max(to[2]) + reach,
                ],
                is_bridge: road.on_bridge(i),
            });
        }
    }
    pieces
}
