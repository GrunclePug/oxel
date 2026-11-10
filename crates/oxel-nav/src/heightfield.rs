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
    /// A downward-facing surface reaches the span's top: the space above
    /// is the inside of a closed solid, up to the next span.
    pub solid_above: bool,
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
        }
    }

    /// Rasterizes every input triangle; steep or [`crate::Area::NONE`]
    /// triangles become solid, unwalkable spans.
    pub fn rasterize(&mut self, input: &TileInput, cfg: &Config) {
        let walkable_y = oxel_core::libm::cosf(cfg.max_slope_deg.to_radians());
        let climb = cfg.climb_cells();
        let mut bufs = Buffers::default();
        for (t, area) in &input.tris {
            let v = t.map(|i| input.verts[i as usize]);
            let n = (v[1] - v[0]).cross(v[2] - v[0]);
            let len = n.length();
            let walk = len > 0.0 && n.y / len > walkable_y;
            let down = len > 0.0 && n.y / len < -1e-3;
            self.rasterize_tri(v, if walk { area.0 } else { 0 }, down, climb, &mut bufs);
        }
        self.fill_solids();
    }

    /// Joins each span whose top holds a downward-facing surface (the
    /// underside of a box, a lintel, a ceiling slab) with the span above,
    /// so the inside of closed geometry is solid rather than a hollow
    /// room the character could stand in.
    fn fill_solids(&mut self) {
        for col in &mut self.columns {
            let mut k = 0;
            while k + 1 < col.len() {
                if col[k].solid_above {
                    let next = col.remove(k + 1);
                    col[k].smax = next.smax;
                    col[k].area = next.area;
                    col[k].solid_above = next.solid_above;
                } else {
                    k += 1;
                }
            }
        }
    }

    fn rasterize_tri(&mut self, v: [Vec3; 3], area: u8, down: bool, climb: i32, b: &mut Buffers) {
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
                    solid_above: down,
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
            // The flag belongs to whichever part reaches the top; on a tie
            // either one sets it, so the result doesn't depend on order.
            s.solid_above = match s.smax.cmp(&cur.smax) {
                std::cmp::Ordering::Greater => s.solid_above,
                std::cmp::Ordering::Less => cur.solid_above,
                std::cmp::Ordering::Equal => s.solid_above || cur.solid_above,
            };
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
