//! Detail meshes: per polygon, a triangulation of height samples taken
//! from the heightfield, so queries know the surface height inside a
//! polygon to within `detail_max_error`.

use std::collections::BTreeMap;

use oxel_core::glam::Vec3;

use crate::Config;
use crate::compact::Compact;
use crate::polymesh::{PolyMesh, count};

/// Samples per hull edge at most.
const MAX_EDGE_SAMPLES: usize = 32;
/// Interior points added per polygon at most.
const MAX_EXTRA: usize = 48;

/// One polygon's detail: points in tile-local metres (the polygon's own
/// vertices first, in order) and triangles indexing them.
pub(crate) struct Detail {
    pub verts: Vec<Vec3>,
    pub tris: Vec<[u8; 3]>,
}

pub(crate) fn build(pm: &PolyMesh, chf: &Compact, cfg: &Config) -> Vec<Detail> {
    let (ch, by) = (chf.ch, chf.bmin.y);
    let sd = cfg.detail_sample_dist;
    let err = cfg.detail_max_error;
    let mut out = Vec::with_capacity(pm.polys.len());
    for (pi, p) in pm.polys.iter().enumerate() {
        let reg = pm.regs[pi];
        let nv = count(p);
        let pv: Vec<Vec3> = p[..nv]
            .iter()
            .map(|&i| {
                let v = pm.verts[usize::from(i)];
                Vec3::new(
                    cfg.cell_pos(i32::from(v[0])),
                    by + f32::from(v[1]) * ch,
                    cfg.cell_pos(i32::from(v[2])),
                )
            })
            .collect();
        // The polygon's vertices come first so tiles can share them.
        let mut pts: Vec<Vec3> = pv.clone();
        let mut hull: Vec<u32> = Vec::new();
        for i in 0..nv {
            let (a, b) = (pv[i], pv[(i + 1) % nv]);
            hull.push(i as u32);
            for q in edge_points(a, b, sd, err, |x, z, y| sample(chf, x, z, reg, y)) {
                hull.push(pts.len() as u32);
                pts.push(q);
            }
        }
        let mut dt = Delaunay::new(pts, &hull);
        if sd > 0.0 {
            let samples = interior_samples(&pv, sd, |x, z, y| sample(chf, x, z, reg, y), &dt);
            let mut used = vec![false; samples.len()];
            for _ in 0..MAX_EXTRA {
                let mut best: Option<(f32, usize)> = None;
                for (k, s) in samples.iter().enumerate() {
                    if used[k] {
                        continue;
                    }
                    let Some(h) = dt.height_at(s.x, s.z) else {
                        continue;
                    };
                    let d = (s.y - h).abs();
                    if best.is_none_or(|b| d > b.0) {
                        best = Some((d, k));
                    }
                }
                let Some((d, k)) = best else {
                    break;
                };
                if d <= err {
                    break;
                }
                used[k] = true;
                dt.insert(samples[k]);
            }
        }
        let tris = dt.tris.iter().map(|t| t.map(|i| i as u8)).collect();
        out.push(Detail {
            verts: dt.pts,
            tris,
        });
    }
    out
}

/// Height samples along edge `a`-`b` (excluding both ends), simplified to
/// those needed to keep the height error under `err`. Edges are sampled
/// in a fixed direction so neighbouring polygons agree on shared edges.
fn edge_points(
    a: Vec3,
    b: Vec3,
    sd: f32,
    err: f32,
    sample: impl Fn(f32, f32, f32) -> f32,
) -> Vec<Vec3> {
    let swapped = (b.x, b.z) < (a.x, a.z);
    let (p0, p1) = if swapped { (b, a) } else { (a, b) };
    let len = ((p1.x - p0.x) * (p1.x - p0.x) + (p1.z - p0.z) * (p1.z - p0.z)).sqrt();
    if sd <= 0.0 {
        return Vec::new();
    }
    let nn = (1 + (len / sd).floor() as usize).min(MAX_EDGE_SAMPLES);
    if nn < 2 {
        return Vec::new();
    }
    let mut s: Vec<Vec3> = (0..=nn)
        .map(|k| {
            let u = k as f32 / nn as f32;
            let q = p0 + (p1 - p0) * u;
            Vec3::new(q.x, sample(q.x, q.z, q.y), q.z)
        })
        .collect();
    s[0] = p0;
    s[nn] = p1;
    let mut keep = vec![0, nn];
    let mut k = 0;
    while k + 1 < keep.len() {
        let (i0, i1) = (keep[k], keep[k + 1]);
        let mut best: Option<(f32, usize)> = None;
        for m in i0 + 1..i1 {
            let t = (m - i0) as f32 / (i1 - i0) as f32;
            let y = s[i0].y + (s[i1].y - s[i0].y) * t;
            let d = (s[m].y - y).abs();
            if best.is_none_or(|b| d > b.0) {
                best = Some((d, m));
            }
        }
        match best {
            Some((d, m)) if d > err => keep.insert(k + 1, m),
            _ => k += 1,
        }
    }
    let mut mid: Vec<Vec3> = keep[1..keep.len() - 1].iter().map(|&i| s[i]).collect();
    if swapped {
        mid.reverse();
    }
    mid
}

/// Grid samples at least half a spacing inside the polygon.
fn interior_samples(
    pv: &[Vec3],
    sd: f32,
    sample: impl Fn(f32, f32, f32) -> f32,
    dt: &Delaunay,
) -> Vec<Vec3> {
    let (mut lo, mut hi) = (pv[0], pv[0]);
    for v in pv {
        lo = lo.min(*v);
        hi = hi.max(*v);
    }
    let x0 = (lo.x / sd).floor() as i32;
    let x1 = (hi.x / sd).ceil() as i32;
    let z0 = (lo.z / sd).floor() as i32;
    let z1 = (hi.z / sd).ceil() as i32;
    let mut out = Vec::new();
    for zi in z0..=z1 {
        for xi in x0..=x1 {
            let (x, z) = (xi as f32 * sd, zi as f32 * sd);
            if inside_by(pv, x, z) < sd * 0.5 {
                continue;
            }
            let est = dt.height_at(x, z).unwrap_or(lo.y);
            out.push(Vec3::new(x, sample(x, z, est), z));
        }
    }
    out
}

/// Distance from `(x, z)` to the nearest edge, negative when outside.
fn inside_by(pv: &[Vec3], x: f32, z: f32) -> f32 {
    let n = pv.len();
    let mut dmin = f32::MAX;
    let mut inside = false;
    let mut j = n - 1;
    for i in 0..n {
        let (a, b) = (pv[j], pv[i]);
        if ((b.z > z) != (a.z > z)) && (x < (a.x - b.x) * (z - b.z) / (a.z - b.z) + b.x) {
            inside = !inside;
        }
        let (ex, ez) = (b.x - a.x, b.z - a.z);
        let l2 = ex * ex + ez * ez;
        let t = if l2 > 0.0 {
            (((x - a.x) * ex + (z - a.z) * ez) / l2).clamp(0.0, 1.0)
        } else {
            0.0
        };
        let (dx, dz) = (a.x + ex * t - x, a.z + ez * t - z);
        dmin = dmin.min((dx * dx + dz * dz).sqrt());
        j = i;
    }
    if inside { dmin } else { -dmin }
}

/// Height of the heightfield surface of region `reg` near `(x, z)`,
/// choosing the span closest to `est`; `est` if none is near.
fn sample(chf: &Compact, x: f32, z: f32, reg: u16, est: f32) -> f32 {
    let cx = (x / chf.cs).floor() as i32 + chf.border;
    let cz = (z / chf.cs).floor() as i32 + chf.border;
    for r in 0..=2i32 {
        let mut best: Option<(f32, f32)> = None;
        for dz in -r..=r {
            for dx in -r..=r {
                if dx.abs() != r && dz.abs() != r {
                    continue;
                }
                let (nx, nz) = (cx + dx, cz + dz);
                if nx < 0 || nz < 0 || nx >= chf.width || nz >= chf.depth {
                    continue;
                }
                let (first, n) = chf.cells[(nx + nz * chf.width) as usize];
                for i in first as usize..(first + n) as usize {
                    if chf.regs[i] != reg {
                        continue;
                    }
                    let y = chf.bmin.y + f32::from(chf.spans[i].y) * chf.ch;
                    let d = (y - est).abs();
                    if best.is_none_or(|b| d < b.0) {
                        best = Some((d, y));
                    }
                }
            }
        }
        if let Some((_, y)) = best {
            return y;
        }
    }
    est
}

fn orient(a: Vec3, b: Vec3, c: Vec3) -> f64 {
    let (ax, az) = (f64::from(a.x), f64::from(a.z));
    (f64::from(b.x) - ax) * (f64::from(c.z) - az) - (f64::from(b.z) - az) * (f64::from(c.x) - ax)
}

fn in_circle(a: Vec3, b: Vec3, c: Vec3, d: Vec3) -> bool {
    let (dx, dz) = (f64::from(d.x), f64::from(d.z));
    let (adx, adz) = (f64::from(a.x) - dx, f64::from(a.z) - dz);
    let (bdx, bdz) = (f64::from(b.x) - dx, f64::from(b.z) - dz);
    let (cdx, cdz) = (f64::from(c.x) - dx, f64::from(c.z) - dz);
    let det = (adx * adx + adz * adz) * (bdx * cdz - cdx * bdz)
        - (bdx * bdx + bdz * bdz) * (adx * cdz - cdx * adz)
        + (cdx * cdx + cdz * cdz) * (adx * bdz - bdx * adz);
    det > 1e-9
}

/// A Delaunay triangulation constrained to a convex hull: hull edges are
/// never flipped, interior edges are kept Delaunay by Lawson flips.
pub(crate) struct Delaunay {
    pub pts: Vec<Vec3>,
    /// Counter-clockwise in (x, z) (positive `orient`).
    pub tris: Vec<[u32; 3]>,
    edges: BTreeMap<(u32, u32), usize>,
}

impl Delaunay {
    /// Triangulates the hull `hull` (indices into `pts`, in polygon order).
    fn new(pts: Vec<Vec3>, hull: &[u32]) -> Self {
        let mut ring: Vec<u32> = hull.to_vec();
        if ring.len() >= 3 && signed_area(&pts, &ring) < 0.0 {
            ring.reverse();
        }
        let mut dt = Self {
            pts,
            tris: Vec::new(),
            edges: BTreeMap::new(),
        };
        while ring.len() > 3 {
            let m = ring.len();
            let ear = (0..m).find(|&i| {
                let (a, b, c) = (ring[(i + m - 1) % m], ring[i], ring[(i + 1) % m]);
                orient(dt.pts[a as usize], dt.pts[b as usize], dt.pts[c as usize]) > 1e-9
            });
            let Some(i) = ear else {
                break;
            };
            dt.add([ring[(i + m - 1) % m], ring[i], ring[(i + 1) % m]]);
            ring.remove(i);
        }
        if ring.len() == 3
            && orient(
                dt.pts[ring[0] as usize],
                dt.pts[ring[1] as usize],
                dt.pts[ring[2] as usize],
            ) > 1e-9
        {
            dt.add([ring[0], ring[1], ring[2]]);
        }
        let all: Vec<(u32, u32)> = dt.edges.keys().copied().collect();
        dt.legalize(all);
        dt
    }

    fn add(&mut self, t: [u32; 3]) {
        let k = self.tris.len();
        self.tris.push(t);
        for e in 0..3 {
            self.edges.insert((t[e], t[(e + 1) % 3]), k);
        }
    }

    fn set(&mut self, k: usize, t: [u32; 3]) {
        let old = self.tris[k];
        for e in 0..3 {
            self.edges.remove(&(old[e], old[(e + 1) % 3]));
        }
        self.tris[k] = t;
        for e in 0..3 {
            self.edges.insert((t[e], t[(e + 1) % 3]), k);
        }
    }

    fn third(t: [u32; 3], a: u32, b: u32) -> u32 {
        t.into_iter()
            .find(|&v| v != a && v != b)
            .expect("triangle has three distinct vertices")
    }

    fn legalize(&mut self, mut stack: Vec<(u32, u32)>) {
        let mut budget = 20_000;
        while let Some((a, b)) = stack.pop() {
            budget -= 1;
            if budget == 0 {
                break;
            }
            let (Some(&t), Some(&u)) = (self.edges.get(&(a, b)), self.edges.get(&(b, a))) else {
                continue;
            };
            let c = Self::third(self.tris[t], a, b);
            let d = Self::third(self.tris[u], b, a);
            let p = |i: u32| self.pts[i as usize];
            if in_circle(p(a), p(b), p(c), p(d))
                && orient(p(a), p(d), p(c)) > 1e-9
                && orient(p(d), p(b), p(c)) > 1e-9
            {
                self.set(t, [a, d, c]);
                self.set(u, [d, b, c]);
                stack.push((a, d));
                stack.push((d, b));
            }
        }
    }

    /// Adds point `q` inside the hull, splitting its triangle.
    fn insert(&mut self, q: Vec3) {
        let Some(k) = self.find(q) else {
            return;
        };
        let [a, b, c] = self.tris[k];
        let p = |i: u32| self.pts[i as usize];
        // Skip points on an edge; another sample nearby will do.
        for (u, v) in [(a, b), (b, c), (c, a)] {
            let (pu, pv) = (p(u), p(v));
            let len = f64::from((pv - pu).length());
            if orient(pu, pv, q) <= 1e-3 * len {
                return;
            }
        }
        let Ok(qi) = u32::try_from(self.pts.len()) else {
            return;
        };
        if qi >= 255 {
            return;
        }
        self.pts.push(q);
        self.set(k, [a, b, qi]);
        self.add([b, c, qi]);
        self.add([c, a, qi]);
        self.legalize(vec![(a, b), (b, c), (c, a)]);
    }

    fn find(&self, q: Vec3) -> Option<usize> {
        self.tris.iter().position(|t| {
            let [a, b, c] = t.map(|i| self.pts[i as usize]);
            orient(a, b, q) >= -1e-6 && orient(b, c, q) >= -1e-6 && orient(c, a, q) >= -1e-6
        })
    }

    fn height_at(&self, x: f32, z: f32) -> Option<f32> {
        let q = Vec3::new(x, 0.0, z);
        let k = self.find(q)?;
        let [a, b, c] = self.tris[k].map(|i| self.pts[i as usize]);
        let area = orient(a, b, c);
        if area <= 0.0 {
            return None;
        }
        let wa = orient(b, c, q) / area;
        let wb = orient(c, a, q) / area;
        let wc = 1.0 - wa - wb;
        Some((wa * f64::from(a.y) + wb * f64::from(b.y) + wc * f64::from(c.y)) as f32)
    }
}

fn signed_area(pts: &[Vec3], ring: &[u32]) -> f64 {
    let n = ring.len();
    let mut s = 0.0;
    for i in 0..n {
        let (a, b) = (pts[ring[i] as usize], pts[ring[(i + 1) % n] as usize]);
        s += f64::from(a.x) * f64::from(b.z) - f64::from(b.x) * f64::from(a.z);
    }
    s
}
