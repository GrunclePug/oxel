//! Voxelization into a heightfield of solid spans, and the walkability
//! filters (low obstacles, ledges, clearance).

use oxel_core::glam::Vec3;

use crate::{Config, TileInput};

/// Largest span height in cells.
pub(crate) const MAX_SPAN: i32 = 0xffff;

/// A solid interval of one column, in cells above `bmin.y`.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Span {
    pub smin: u16,
    pub smax: u16,
    /// Area of the span's top surface; 0 when not walkable.
    pub area: u8,
}

/// Columns of spans covering the tile plus its border.
pub(crate) struct Heightfield {
    pub width: i32,
    pub depth: i32,
    pub bmin: Vec3,
    pub bmax: Vec3,
    pub cs: f32,
    pub ch: f32,
    border: i32,
    cell: f64,
    pub columns: Vec<Vec<Span>>,
    crossings: Vec<Vec<(f32, i32)>>,
}

impl Heightfield {
    pub fn new(cfg: &Config) -> Self {
        let b = cfg.border_cells();
        let n = cfg.tile_cells();
        let w = n + 2 * b;
        let lo = cfg.cell_pos(-b);
        let hi = cfg.cell_pos(n + b);
        Self {
            width: w,
            depth: w,
            bmin: Vec3::new(lo, cfg.min_height, lo),
            bmax: Vec3::new(hi, cfg.max_height, hi),
            cs: cfg.cell() as f32,
            border: b,
            cell: cfg.cell(),
            ch: cfg.cell_height,
            columns: vec![Vec::new(); (w * w) as usize],
            crossings: vec![Vec::new(); (w * w) as usize],
        }
    }

    /// Rasterizes every input triangle; steep or [`crate::Area::NONE`]
    /// triangles become solid, unwalkable spans.
    pub fn rasterize(&mut self, input: &TileInput, cfg: &Config) {
        let walkable_y = oxel_core::libm::cosf(cfg.max_slope_deg.to_radians());
        let climb = cfg.climb_cells();
        let mut bufs = Buffers::default();
        let recovered;
        let closed = if input.closed.len() == input.tris.len() {
            &input.closed
        } else {
            recovered = crate::geom::closed_faces(
                &input.verts.iter().map(|v| v.as_dvec3()).collect::<Vec<_>>(),
                &input.tris,
            );
            &recovered
        };
        for (i, (t, area)) in input.tris.iter().enumerate() {
            let v = t.map(|i| input.verts[i as usize]);
            let n = (v[1] - v[0]).cross(v[2] - v[0]);
            let len = n.length();
            let walk = len > 0.0 && n.y / len > walkable_y;
            if closed[i] {
                self.cross_triangle(v);
            }
            self.rasterize_tri(v, if walk { area.0 } else { 0 }, climb, &mut bufs);
        }
        self.fill_solids();
    }

    /// Fill gaps with positive winding depth. Crossings are sampled once at
    /// the column centre, independently of conservative surface voxelization.
    /// This keeps overlapping shells solid even when their faces share a voxel.
    fn fill_solids(&mut self) {
        for (col, crossings) in self.columns.iter_mut().zip(&mut self.crossings) {
            crossings.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
            let mut k = 0;
            while k + 1 < col.len() {
                let y = f32::from(col[k].smax) * self.ch;
                let depth = crossings
                    .iter()
                    .take_while(|c| c.0 <= y)
                    .fold(0, |depth, c| (depth + c.1).max(0));
                if depth > 0 {
                    let next = col.remove(k + 1);
                    col[k].smax = next.smax;
                    col[k].area = next.area;
                } else {
                    k += 1;
                }
            }
        }
    }

    // Sample boundaries before height clipping; a deep slab still has its entry.
    fn cross_triangle(&mut self, v: [Vec3; 3]) {
        let lo = v[0].min(v[1]).min(v[2]);
        let hi = v[0].max(v[1]).max(v[2]);
        for z in 0..self.depth {
            let pz = (self.edge(z) + self.edge(z + 1)) * 0.5;
            if pz < lo.z || pz > hi.z {
                continue;
            }
            for x in 0..self.width {
                let px = (self.edge(x) + self.edge(x + 1)) * 0.5;
                if px < lo.x || px > hi.x {
                    continue;
                }
                // Half-open projected edges assign a shared triangle edge to
                // exactly one face, rather than counting a quad diagonal twice.
                let mut tri = v;
                if (tri[1] - tri[0]).cross(tri[2] - tri[0]).y > 0.0 {
                    tri.swap(1, 2);
                }
                let px = (self.edge(x) + self.edge(x + 1)) * 0.5;
                let pz = (self.edge(z) + self.edge(z + 1)) * 0.5;
                let mut inside = true;
                for j in 0..3 {
                    let a = tri[j];
                    let c = tri[(j + 1) % 3];
                    let dx = c.x - a.x;
                    let dz = c.z - a.z;
                    let forward = a.x.total_cmp(&c.x).then(a.z.total_cmp(&c.z)).is_lt();
                    let (lo, hi) = if forward { (a, c) } else { (c, a) };
                    let canonical = (hi.x - lo.x) * (pz - lo.z) - (hi.z - lo.z) * (px - lo.x);
                    let edge = if forward { canonical } else { -canonical };
                    if edge < 0.0 || (edge == 0.0 && !(dz > 0.0 || (dz == 0.0 && dx < 0.0))) {
                        inside = false;
                    }
                }
                let normal = (v[1] - v[0]).cross(v[2] - v[0]);
                if inside && normal.y.abs() > 1e-6 {
                    let y = v[0].y
                        - (normal.x * (px - v[0].x) + normal.z * (pz - v[0].z)) / normal.y
                        - self.bmin.y;
                    self.crossings[(x + z * self.width) as usize]
                        .push((y, if normal.y < 0.0 { 1 } else { -1 }));
                }
            }
        }
    }

    fn rasterize_tri(&mut self, v: [Vec3; 3], area: u8, climb: i32, b: &mut Buffers) {
        let (bmin, bmax) = (self.bmin, self.bmax);
        let tmin = v[0].min(v[1]).min(v[2]);
        let tmax = v[0].max(v[1]).max(v[2]);
        if tmin.x > bmax.x
            || tmax.x < bmin.x
            || tmin.y > bmax.y
            || tmax.y < bmin.y
            || tmin.z > bmax.z
            || tmax.z < bmin.z
        {
            return;
        }
        let ics = 1.0 / self.cs;
        let ich = 1.0 / self.ch;
        let by = bmax.y - bmin.y;
        let (w, h) = (self.width, self.depth);
        // One row early: the estimate may round up, and the extra row is empty.
        let z0 = (((tmin.z - bmin.z) * ics).floor() as i32 - 1).clamp(-1, h - 1);
        let z1 = (((tmax.z - bmin.z) * ics).floor() as i32).clamp(0, h - 1);
        b.rest.clear();
        b.rest.extend_from_slice(&v);
        for z in z0..=z1 {
            divide_poly(&b.rest, &mut b.row, &mut b.tmp, self.edge(z + 1), 2);
            std::mem::swap(&mut b.rest, &mut b.tmp);
            if b.row.len() < 3 || z < 0 {
                continue;
            }
            let mut minx = b.row[0].x;
            let mut maxx = minx;
            for p in &b.row {
                minx = minx.min(p.x);
                maxx = maxx.max(p.x);
            }
            let x0 = ((minx - bmin.x) * ics).floor() as i32 - 1;
            let x1 = ((maxx - bmin.x) * ics).floor() as i32;
            if x1 < 0 || x0 >= w {
                continue;
            }
            let x0 = x0.clamp(-1, w - 1);
            let x1 = x1.clamp(0, w - 1);
            b.rowrest.clear();
            b.rowrest.extend_from_slice(&b.row);
            for x in x0..=x1 {
                divide_poly(&b.rowrest, &mut b.cell, &mut b.tmp, self.edge(x + 1), 0);
                std::mem::swap(&mut b.rowrest, &mut b.tmp);
                if b.cell.len() < 3 || x < 0 {
                    continue;
                }
                let mut smin = b.cell[0].y;
                let mut smax = smin;
                for p in &b.cell {
                    smin = smin.min(p.y);
                    smax = smax.max(p.y);
                }
                smin -= bmin.y;
                smax -= bmin.y;
                if smax < 0.0 || smin > by {
                    continue;
                }
                let smin = smin.max(0.0);
                let smax = smax.min(by);
                let ismin = ((smin * ich).floor() as i32).clamp(0, MAX_SPAN);
                let ismax = ((smax * ich).ceil() as i32).clamp(ismin + 1, MAX_SPAN);
                let s = Span {
                    smin: ismin as u16,
                    smax: ismax as u16,
                    area,
                };
                self.add_span(x, z, s, climb);
            }
        }
    }

    /// Position of the boundary before column (or row) `i`, relative to the tile origin.
    fn edge(&self, i: i32) -> f32 {
        (f64::from(i - self.border) * self.cell) as f32
    }

    fn add_span(&mut self, x: i32, z: i32, mut s: Span, merge: i32) {
        let col = &mut self.columns[(x + z * self.width) as usize];
        let mut i = 0;
        while i < col.len() {
            let cur = col[i];
            if cur.smin > s.smax {
                break;
            }
            if cur.smax < s.smin {
                i += 1;
                continue;
            }
            s.smin = s.smin.min(cur.smin);
            s.smax = s.smax.max(cur.smax);
            if (i32::from(s.smax) - i32::from(cur.smax)).abs() <= merge {
                s.area = s.area.max(cur.area);
            }
            col.remove(i);
        }
        col.insert(i, s);
    }

    /// Recast's three filters: unwalkable spans just above walkable ones
    /// (kerbs, steps) become walkable; spans at a drop deeper than a step
    /// or on a steep series of steps become unwalkable; spans without
    /// headroom for the character become unwalkable.
    pub fn filter(&mut self, cfg: &Config) {
        let climb = cfg.climb_cells();
        let height = cfg.height_cells();
        for col in &mut self.columns {
            let mut prev_walk = false;
            let mut prev_area = 0;
            let mut prev_top = 0i32;
            for s in col.iter_mut() {
                let walk = s.area != 0;
                if !walk && prev_walk && (i32::from(s.smax) - prev_top).abs() <= climb {
                    s.area = prev_area;
                }
                prev_walk = walk;
                prev_area = s.area;
                prev_top = i32::from(s.smax);
            }
        }
        let mut ledges = Vec::new();
        for z in 0..self.depth {
            for x in 0..self.width {
                let col = &self.columns[(x + z * self.width) as usize];
                for (k, s) in col.iter().enumerate() {
                    if s.area != 0 && self.is_ledge(x, z, col, k, climb, height) {
                        ledges.push(((x + z * self.width) as usize, k));
                    }
                }
            }
        }
        for (c, k) in ledges {
            self.columns[c][k].area = 0;
        }
        for col in &mut self.columns {
            for k in 0..col.len() {
                let bot = i32::from(col[k].smax);
                let top = col.get(k + 1).map_or(MAX_SPAN, |n| i32::from(n.smin));
                if top - bot < height {
                    col[k].area = 0;
                }
            }
        }
    }

    fn is_ledge(&self, x: i32, z: i32, col: &[Span], k: usize, climb: i32, height: i32) -> bool {
        let bot = i32::from(col[k].smax);
        let top = col.get(k + 1).map_or(MAX_SPAN, |n| i32::from(n.smin));
        let mut min_nei = MAX_SPAN;
        let mut acc_min = bot;
        let mut acc_max = bot;
        for (dx, dz) in [(-1, 0), (0, 1), (1, 0), (0, -1)] {
            let (nx, nz) = (x + dx, z + dz);
            if nx < 0 || nz < 0 || nx >= self.width || nz >= self.depth {
                min_nei = min_nei.min(-climb - bot);
                continue;
            }
            let ncol = &self.columns[(nx + nz * self.width) as usize];
            let nbot = -climb;
            let ntop = ncol.first().map_or(MAX_SPAN, |n| i32::from(n.smin));
            if top.min(ntop) - bot.max(nbot) > height {
                min_nei = min_nei.min(nbot - bot);
            }
            for j in 0..ncol.len() {
                let nbot = i32::from(ncol[j].smax);
                let ntop = ncol.get(j + 1).map_or(MAX_SPAN, |n| i32::from(n.smin));
                if top.min(ntop) - bot.max(nbot) > height {
                    min_nei = min_nei.min(nbot - bot);
                    if (nbot - bot).abs() <= climb {
                        acc_min = acc_min.min(nbot);
                        acc_max = acc_max.max(nbot);
                    }
                }
            }
        }
        min_nei < -climb || acc_max - acc_min > climb
    }
}

#[derive(Default)]
struct Buffers {
    rest: Vec<Vec3>,
    row: Vec<Vec3>,
    rowrest: Vec<Vec3>,
    cell: Vec<Vec3>,
    tmp: Vec<Vec3>,
}

/// Splits convex polygon `inp` at `axis = x`: `out1` gets the part below,
/// `out2` the part above.
fn divide_poly(inp: &[Vec3], out1: &mut Vec<Vec3>, out2: &mut Vec<Vec3>, x: f32, axis: usize) {
    out1.clear();
    out2.clear();
    let n = inp.len();
    if n == 0 {
        return;
    }
    let mut j = n - 1;
    for i in 0..n {
        let da = x - inp[j][axis];
        let db = x - inp[i][axis];
        if (da >= 0.0) != (db >= 0.0) {
            let s = da / (da - db);
            let p = inp[j] + (inp[i] - inp[j]) * s;
            out1.push(p);
            out2.push(p);
            if db > 0.0 {
                out1.push(inp[i]);
            } else if db < 0.0 {
                out2.push(inp[i]);
            }
        } else if db >= 0.0 {
            out1.push(inp[i]);
            if db == 0.0 {
                out2.push(inp[i]);
            }
        } else {
            out2.push(inp[i]);
        }
        j = i;
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::{Geometry, TileCoord, testlevel};
    use oxel_core::glam::DVec3;

    #[test]
    fn shallow_crossings_use_normal_sign() {
        for reverse in [false, true] {
            let mut hf = Heightfield::new(&Config::default());
            let mut v = [
                Vec3::ZERO,
                Vec3::new(0.0, 4000.0, 4.0),
                Vec3::new(4.0, 4000.0, 0.0),
            ];
            if reverse {
                v.swap(1, 2);
            }
            hf.cross_triangle(v);
            let normal = (v[1] - v[0]).cross(v[2] - v[0]);
            assert!(hf.crossings.iter().any(|c| !c.is_empty()));
            for crossing in hf.crossings.iter().flatten() {
                assert_eq!(crossing.1, if normal.y < 0.0 { 1 } else { -1 });
            }
        }
    }

    pub(crate) fn roofs(extra: bool) -> Geometry {
        let mut g = Geometry::new();
        testlevel::add_box(
            &mut g,
            DVec3::new(2.0, 0.01, 2.0),
            DVec3::new(22.0, 0.03, 22.0),
        );
        for slope in [-0.4, 0.4].into_iter().chain(extra.then_some(0.0)) {
            let start = g.verts.len();
            testlevel::add_box(
                &mut g,
                DVec3::new(2.0, 8.0, 2.0),
                DVec3::new(22.0, 8.4, 22.0),
            );
            for v in &mut g.verts[start..] {
                v.y += slope * (v.x - 12.0);
            }
        }
        g
    }

    #[test]
    fn overlapping_sloped_roofs_keep_thin_floor_walkable() {
        let cfg = Config::default();
        for extra in [false, true] {
            let g = roofs(extra);
            let mut hf = Heightfield::new(&cfg);
            hf.rasterize(&g.tile_input(TileCoord::new(0, 0), &cfg), &cfg);
            hf.filter(&cfg);
            for z in 30..90 {
                for x in 50..70 {
                    let i = (x + hf.border + (z + hf.border) * hf.width) as usize;
                    assert!(
                        hf.columns[i]
                            .iter()
                            .any(|s| s.area != 0
                                && (hf.bmin.y + f32::from(s.smax) * hf.ch).abs() < 0.2),
                        "floor missing at {x},{z}, extra={extra}: {:?}",
                        hf.columns[i]
                    );
                }
            }
        }
    }

    #[test]
    fn roof_overlap_quantization_and_input_order() {
        let cfg = Config::default();
        for thickness in [0.02, 0.1, 0.4, 1.0] {
            for height in [0.0, 0.03, 0.08] {
                for order in 0..3 {
                    let mut g = roofs(true);
                    // The first box is the floor (twelve triangles).
                    for v in &mut g.verts[..36] {
                        v.y = if v.y < 0.03 {
                            height - thickness
                        } else {
                            height
                        };
                    }
                    if order == 1 {
                        g.tris.reverse();
                    }
                    if order == 2 {
                        g.tris.rotate_left(17);
                    }
                    let mut hf = Heightfield::new(&cfg);
                    hf.rasterize(&g.tile_input(TileCoord::new(0, 0), &cfg), &cfg);
                    hf.filter(&cfg);
                    let x = 60 + hf.border;
                    let z = 60 + hf.border;
                    let col = &hf.columns[(x + z * hf.width) as usize];
                    let walk = col.iter().any(|s| {
                        s.area != 0
                            && (f64::from(hf.bmin.y + f32::from(s.smax) * hf.ch) - height).abs()
                                < 0.2
                    });
                    assert!(
                        walk,
                        "thickness={thickness} height={height} order={order}: {col:?}"
                    );
                }
            }
        }
    }
}
