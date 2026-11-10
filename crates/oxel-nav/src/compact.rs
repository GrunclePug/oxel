//! The compact heightfield: walkable spans with their open height and
//! links to neighbours, eroded by the character radius and split into
//! monotone regions.

use std::collections::BTreeSet;

use oxel_core::glam::Vec3;

use crate::Config;
use crate::heightfield::{Heightfield, MAX_SPAN};

/// Neighbour offsets by direction: 0 = -x, 1 = +z, 2 = +x, 3 = -z.
pub(crate) const DX: [i32; 4] = [-1, 0, 1, 0];
pub(crate) const DZ: [i32; 4] = [0, 1, 0, -1];
const NOT_CONNECTED: u8 = 0xff;
/// Region flag for spans in the tile's border.
pub(crate) const BORDER_REG: u16 = 0x8000;

#[derive(Clone, Copy, Debug)]
pub(crate) struct CSpan {
    /// Floor height in cells.
    pub y: u16,
    /// Open height above the floor in cells.
    pub h: u16,
    /// Index within the neighbour column per direction, or `NOT_CONNECTED`.
    pub con: [u8; 4],
}

pub(crate) struct Compact {
    pub width: i32,
    pub depth: i32,
    pub border: i32,
    pub cs: f32,
    pub ch: f32,
    pub bmin: Vec3,
    /// First span and span count per column.
    pub cells: Vec<(u32, u32)>,
    pub spans: Vec<CSpan>,
    pub areas: Vec<u8>,
    pub regs: Vec<u16>,
}

impl Compact {
    pub fn build(hf: &Heightfield, cfg: &Config) -> Self {
        let height = cfg.height_cells();
        let climb = cfg.climb_cells();
        let mut cells = Vec::with_capacity(hf.columns.len());
        let mut spans = Vec::new();
        let mut areas = Vec::new();
        for col in &hf.columns {
            let first = spans.len() as u32;
            for (k, s) in col.iter().enumerate() {
                if s.area == 0 {
                    continue;
                }
                let bot = i32::from(s.smax);
                let top = col.get(k + 1).map_or(MAX_SPAN, |n| i32::from(n.smin));
                spans.push(CSpan {
                    y: s.smax,
                    h: (top - bot).clamp(0, MAX_SPAN) as u16,
                    con: [NOT_CONNECTED; 4],
                });
                areas.push(s.area);
            }
            cells.push((first, spans.len() as u32 - first));
        }
        let mut c = Self {
            width: hf.width,
            depth: hf.depth,
            border: cfg.border_cells(),
            cs: hf.cs,
            ch: hf.ch,
            bmin: hf.bmin,
            cells,
            regs: vec![0; spans.len()],
            spans,
            areas,
        };
        for z in 0..c.depth {
            for x in 0..c.width {
                let (first, count) = c.cells[(x + z * c.width) as usize];
                for i in first..first + count {
                    let s = c.spans[i as usize];
                    for dir in 0..4 {
                        let (nx, nz) = (x + DX[dir], z + DZ[dir]);
                        if nx < 0 || nz < 0 || nx >= c.width || nz >= c.depth {
                            continue;
                        }
                        let (nfirst, ncount) = c.cells[(nx + nz * c.width) as usize];
                        for k in 0..ncount.min(u32::from(NOT_CONNECTED)) {
                            let ns = c.spans[(nfirst + k) as usize];
                            let bot = i32::from(s.y.max(ns.y));
                            let top = (i32::from(s.y) + i32::from(s.h))
                                .min(i32::from(ns.y) + i32::from(ns.h));
                            if top - bot >= height
                                && (i32::from(ns.y) - i32::from(s.y)).abs() <= climb
                            {
                                c.spans[i as usize].con[dir] = k as u8;
                                break;
                            }
                        }
                    }
                }
            }
        }
        c
    }

    /// The neighbour of span `i` (in column `x, z`) towards `dir`.
    pub fn nb(&self, x: i32, z: i32, i: usize, dir: usize) -> Option<usize> {
        let con = self.spans[i].con[dir];
        if con == NOT_CONNECTED {
            return None;
        }
        let (first, _) = self.cells[(x + DX[dir] + (z + DZ[dir]) * self.width) as usize];
        Some((first + u32::from(con)) as usize)
    }

    fn col(&self, x: i32, z: i32) -> std::ops::Range<usize> {
        let (first, count) = self.cells[(x + z * self.width) as usize];
        first as usize..(first + count) as usize
    }

    /// Removes walkable spans closer than `radius` cells to an unwalkable
    /// span or a drop, by a chamfer distance (2 per straight, 3 per
    /// diagonal step).
    pub fn erode(&mut self, radius: i32) {
        let mut dist = vec![0xffu8; self.spans.len()];
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.col(x, z) {
                    if self.areas[i] == 0 {
                        dist[i] = 0;
                        continue;
                    }
                    let open = (0..4)
                        .filter(|&d| self.nb(x, z, i, d).is_some_and(|a| self.areas[a] != 0))
                        .count();
                    if open != 4 {
                        dist[i] = 0;
                    }
                }
            }
        }
        let relax = |dist: &mut [u8], i: usize, j: usize, add: u8| {
            let nd = dist[j].saturating_add(add);
            if nd < dist[i] {
                dist[i] = nd;
            }
        };
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.col(x, z) {
                    if let Some(a) = self.nb(x, z, i, 0) {
                        relax(&mut dist, i, a, 2);
                        if let Some(aa) = self.nb(x - 1, z, a, 3) {
                            relax(&mut dist, i, aa, 3);
                        }
                    }
                    if let Some(a) = self.nb(x, z, i, 3) {
                        relax(&mut dist, i, a, 2);
                        if let Some(aa) = self.nb(x, z - 1, a, 2) {
                            relax(&mut dist, i, aa, 3);
                        }
                    }
                }
            }
        }
        for z in (0..self.depth).rev() {
            for x in (0..self.width).rev() {
                for i in self.col(x, z) {
                    if let Some(a) = self.nb(x, z, i, 2) {
                        relax(&mut dist, i, a, 2);
                        if let Some(aa) = self.nb(x + 1, z, a, 1) {
                            relax(&mut dist, i, aa, 3);
                        }
                    }
                    if let Some(a) = self.nb(x, z, i, 1) {
                        relax(&mut dist, i, a, 2);
                        if let Some(aa) = self.nb(x, z + 1, a, 0) {
                            relax(&mut dist, i, aa, 3);
                        }
                    }
                }
            }
        }
        let thr = (radius * 2).clamp(0, 255) as u8;
        for (i, d) in dist.iter().enumerate() {
            if *d < thr {
                self.areas[i] = 0;
            }
        }
    }

    /// Recast's monotone partition: sweeps rows along +z; a run of spans
    /// joins the region above it only when it is that region's sole
    /// continuation, so regions never have holes. Regions smaller than
    /// `min_cells` that don't reach the tile border are dropped.
    pub fn build_regions(&mut self, min_cells: u32) -> Result<(), String> {
        #[derive(Clone, Copy, Default)]
        struct Sweep {
            id: u16,
            ns: u32,
            nei: u16,
        }
        const NULL_NEI: u16 = 0xffff;
        let (w, d, b) = (self.width, self.depth, self.border);
        let mut src = vec![0u16; self.spans.len()];
        let mut id: u16 = 1;
        if b > 0 {
            let bw = w.min(b);
            let bh = d.min(b);
            for (x0, x1, z0, z1) in [
                (0, bw, 0, d),
                (w - bw, w, 0, d),
                (0, w, 0, bh),
                (0, w, d - bh, d),
            ] {
                for z in z0..z1 {
                    for x in x0..x1 {
                        for i in self.col(x, z) {
                            if self.areas[i] != 0 {
                                src[i] = id | BORDER_REG;
                            }
                        }
                    }
                }
                id += 1;
            }
        }
        let mut prev: Vec<u32> = Vec::new();
        let mut sweeps: Vec<Sweep> = Vec::new();
        for z in b..d - b {
            if prev.len() < usize::from(id) + 1 {
                prev.resize(usize::from(id) * 2 + 1, 0);
            }
            prev[..usize::from(id)].fill(0);
            sweeps.clear();
            sweeps.push(Sweep::default());
            for x in b..w - b {
                for i in self.col(x, z) {
                    if self.areas[i] == 0 {
                        continue;
                    }
                    let mut previd = 0u16;
                    if let Some(a) = self.nb(x, z, i, 0)
                        && src[a] & BORDER_REG == 0
                        && self.areas[i] == self.areas[a]
                    {
                        previd = src[a];
                    }
                    if previd == 0 {
                        previd = u16::try_from(sweeps.len())
                            .map_err(|_| "too many spans in one row".to_owned())?;
                        sweeps.push(Sweep::default());
                    }
                    if let Some(a) = self.nb(x, z, i, 3)
                        && src[a] != 0
                        && src[a] & BORDER_REG == 0
                        && self.areas[i] == self.areas[a]
                    {
                        let nr = src[a];
                        let sw = &mut sweeps[usize::from(previd)];
                        if sw.nei == 0 || sw.nei == nr {
                            sw.nei = nr;
                            sw.ns += 1;
                            prev[usize::from(nr)] += 1;
                        } else {
                            sw.nei = NULL_NEI;
                        }
                    }
                    src[i] = previd;
                }
            }
            for sw in sweeps.iter_mut().skip(1) {
                if sw.nei != NULL_NEI && sw.nei != 0 && prev[usize::from(sw.nei)] == sw.ns {
                    sw.id = sw.nei;
                } else {
                    if id >= BORDER_REG - 1 {
                        return Err("more than 32766 regions".to_owned());
                    }
                    sw.id = id;
                    id += 1;
                }
            }
            for x in b..w - b {
                for i in self.col(x, z) {
                    let r = usize::from(src[i]);
                    if r > 0 && r < sweeps.len() && src[i] & BORDER_REG == 0 {
                        src[i] = sweeps[r].id;
                    }
                }
            }
        }
        self.regs = src;
        self.filter_small(usize::from(id), min_cells);
        Ok(())
    }

    /// Drops connected groups of regions smaller than `min_cells` that
    /// don't touch the tile border.
    fn filter_small(&mut self, nreg: usize, min_cells: u32) {
        let mut count = vec![0u32; nreg];
        let mut border = vec![false; nreg];
        let mut nbrs: Vec<BTreeSet<u16>> = vec![BTreeSet::new(); nreg];
        for z in 0..self.depth {
            for x in 0..self.width {
                for i in self.col(x, z) {
                    let r = self.regs[i];
                    if r == 0 || r & BORDER_REG != 0 {
                        continue;
                    }
                    let ri = usize::from(r);
                    count[ri] += 1;
                    for dir in 0..4 {
                        if let Some(a) = self.nb(x, z, i, dir) {
                            let o = self.regs[a];
                            if o & BORDER_REG != 0 {
                                border[ri] = true;
                            } else if o != 0 && o != r {
                                nbrs[ri].insert(o);
                            }
                        }
                    }
                }
            }
        }
        let mut seen = vec![false; nreg];
        let mut remove = vec![false; nreg];
        for r in 1..nreg {
            if seen[r] || count[r] == 0 {
                continue;
            }
            let mut group = vec![r];
            let mut stack = vec![r];
            seen[r] = true;
            while let Some(c) = stack.pop() {
                for &n in &nbrs[c] {
                    let n = usize::from(n);
                    if !seen[n] {
                        seen[n] = true;
                        group.push(n);
                        stack.push(n);
                    }
                }
            }
            let total: u32 = group.iter().map(|&g| count[g]).sum();
            if total < min_cells && !group.iter().any(|&g| border[g]) {
                for g in group {
                    remove[g] = true;
                }
            }
        }
        for r in &mut self.regs {
            if *r & BORDER_REG == 0 && remove[usize::from(*r)] {
                *r = 0;
            }
        }
    }
}
