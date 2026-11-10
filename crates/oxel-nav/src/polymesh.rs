//! Contours triangulated and merged into convex polygons.

use std::collections::BTreeMap;

use crate::MAX_POLY_VERTS as NVP;
use crate::contour::Contour;

/// Unused vertex slot or edge with no neighbour.
pub(crate) const NULL_IDX: u16 = 0xffff;
/// Edge flag for an edge on the tile boundary; the low bits give the side.
pub(crate) const PORTAL: u16 = 0x8000;

pub(crate) struct PolyMesh {
    /// Vertices in cells relative to the tile corner.
    pub verts: Vec<[u16; 3]>,
    pub polys: Vec<[u16; NVP]>,
    /// Per edge: a polygon index, `PORTAL | side`, or `NULL_IDX`.
    pub neis: Vec<[u16; NVP]>,
    pub regs: Vec<u16>,
    pub areas: Vec<u8>,
}

pub(crate) fn count(p: &[u16; NVP]) -> usize {
    p.iter().position(|&v| v == NULL_IDX).unwrap_or(NVP)
}

pub(crate) fn build(contours: &[Contour], tile_cells: i32) -> Result<PolyMesh, String> {
    let mut pm = PolyMesh {
        verts: Vec::new(),
        polys: Vec::new(),
        neis: Vec::new(),
        regs: Vec::new(),
        areas: Vec::new(),
    };
    let mut buckets: BTreeMap<(u16, u16), Vec<u16>> = BTreeMap::new();
    for c in contours {
        let mut indices: Vec<u32> = (0..c.verts.len() as u32).collect();
        let mut tris = Vec::new();
        if !triangulate(&c.verts, &mut indices, &mut tris) {
            log::warn!(
                "navmesh: contour of region {} did not triangulate fully",
                c.reg
            );
        }
        if tris.is_empty() {
            continue;
        }
        let mut idx = Vec::with_capacity(c.verts.len());
        for v in &c.verts {
            idx.push(add_vertex(&mut pm.verts, &mut buckets, v)?);
        }
        let mut polys: Vec<Vec<u16>> = tris
            .iter()
            .map(|t| t.map(|k| idx[k as usize]))
            .filter(|t| t[0] != t[1] && t[0] != t[2] && t[1] != t[2])
            .map(|t| t.to_vec())
            .collect();
        loop {
            let mut best: Option<(i32, usize, usize, usize, usize)> = None;
            for j in 0..polys.len() {
                for k in j + 1..polys.len() {
                    if let Some((v, ea, eb)) = merge_value(&polys[j], &polys[k], &pm.verts)
                        && best.is_none_or(|b| v > b.0)
                    {
                        best = Some((v, j, k, ea, eb));
                    }
                }
            }
            let Some((_, a, b, ea, eb)) = best else {
                break;
            };
            let (pa, pb) = (&polys[a], &polys[b]);
            let (na, nb) = (pa.len(), pb.len());
            let mut merged = Vec::with_capacity(na + nb - 2);
            for i in 0..na - 1 {
                merged.push(pa[(ea + 1 + i) % na]);
            }
            for i in 0..nb - 1 {
                merged.push(pb[(eb + 1 + i) % nb]);
            }
            polys[a] = merged;
            polys.swap_remove(b);
        }
        for p in polys {
            let mut slots = [NULL_IDX; NVP];
            slots[..p.len()].copy_from_slice(&p);
            pm.polys.push(slots);
            pm.neis.push([NULL_IDX; NVP]);
            pm.regs.push(c.reg);
            pm.areas.push(c.area);
        }
    }
    if pm.polys.len() >= usize::from(PORTAL) {
        return Err(format!(
            "{} polygons, at most {} fit",
            pm.polys.len(),
            PORTAL - 1
        ));
    }
    adjacency(&mut pm);
    let n = tile_cells as u16;
    for (p, neis) in pm.polys.iter().zip(pm.neis.iter_mut()) {
        let nv = count(p);
        for j in 0..nv {
            if neis[j] != NULL_IDX {
                continue;
            }
            let va = pm.verts[usize::from(p[j])];
            let vb = pm.verts[usize::from(p[(j + 1) % nv])];
            let side = if va[0] == 0 && vb[0] == 0 {
                Some(0)
            } else if va[2] == n && vb[2] == n {
                Some(1)
            } else if va[0] == n && vb[0] == n {
                Some(2)
            } else if va[2] == 0 && vb[2] == 0 {
                Some(3)
            } else {
                None
            };
            if let Some(s) = side {
                neis[j] = PORTAL | s;
            }
        }
    }
    Ok(pm)
}

fn add_vertex(
    verts: &mut Vec<[u16; 3]>,
    buckets: &mut BTreeMap<(u16, u16), Vec<u16>>,
    v: &[i32; 4],
) -> Result<u16, String> {
    let conv = |c: i32| u16::try_from(c).map_err(|_| format!("vertex coordinate {c} out of range"));
    let (x, y, z) = (conv(v[0])?, conv(v[1])?, conv(v[2])?);
    let bucket = buckets.entry((x, z)).or_default();
    for &i in bucket.iter() {
        if (i32::from(verts[usize::from(i)][1]) - i32::from(y)).abs() <= 2 {
            return Ok(i);
        }
    }
    let i = u16::try_from(verts.len())
        .ok()
        .filter(|&i| i < NULL_IDX)
        .ok_or_else(|| "more than 65534 vertices".to_owned())?;
    verts.push([x, y, z]);
    bucket.push(i);
    Ok(i)
}

fn uleft(a: [u16; 3], b: [u16; 3], c: [u16; 3]) -> bool {
    let (ax, az) = (i32::from(a[0]), i32::from(a[2]));
    let (bx, bz) = (i32::from(b[0]), i32::from(b[2]));
    let (cx, cz) = (i32::from(c[0]), i32::from(c[2]));
    (bx - ax) * (cz - az) - (cx - ax) * (bz - az) < 0
}

/// Squared length of the shared edge if `pa` and `pb` merge into a convex
/// polygon of at most `NVP` vertices, with the edge indices in each.
fn merge_value(pa: &[u16], pb: &[u16], verts: &[[u16; 3]]) -> Option<(i32, usize, usize)> {
    let (na, nb) = (pa.len(), pb.len());
    if na + nb - 2 > NVP {
        return None;
    }
    let mut found = None;
    'outer: for i in 0..na {
        let (a0, a1) = (pa[i].min(pa[(i + 1) % na]), pa[i].max(pa[(i + 1) % na]));
        for j in 0..nb {
            let (b0, b1) = (pb[j].min(pb[(j + 1) % nb]), pb[j].max(pb[(j + 1) % nb]));
            if a0 == b0 && a1 == b1 {
                found = Some((i, j));
                break 'outer;
            }
        }
    }
    let (ea, eb) = found?;
    let v = |i: u16| verts[usize::from(i)];
    if !uleft(v(pa[(ea + na - 1) % na]), v(pa[ea]), v(pb[(eb + 2) % nb])) {
        return None;
    }
    if !uleft(v(pb[(eb + nb - 1) % nb]), v(pb[eb]), v(pa[(ea + 2) % na])) {
        return None;
    }
    let (a, b) = (v(pa[ea]), v(pa[(ea + 1) % na]));
    let dx = i32::from(a[0]) - i32::from(b[0]);
    let dz = i32::from(a[2]) - i32::from(b[2]);
    Some((dx * dx + dz * dz, ea, eb))
}

fn adjacency(pm: &mut PolyMesh) {
    let mut edges: BTreeMap<(u16, u16), (usize, usize)> = BTreeMap::new();
    for (pi, p) in pm.polys.iter().enumerate() {
        let nv = count(p);
        for j in 0..nv {
            edges.insert((p[j], p[(j + 1) % nv]), (pi, j));
        }
    }
    for (&(a, b), &(pi, j)) in &edges {
        if let Some(&(qi, _)) = edges.get(&(b, a))
            && qi != pi
        {
            pm.neis[pi][j] = qi as u16;
        }
    }
}

// Ear clipping, ported from Recast's polygon triangulation.

const EAR: u32 = 0x8000_0000;
const IDX: u32 = 0x0fff_ffff;

fn next(i: usize, n: usize) -> usize {
    if i + 1 >= n { 0 } else { i + 1 }
}

fn prev(i: usize, n: usize) -> usize {
    if i == 0 { n - 1 } else { i - 1 }
}

type P = [i32; 4];

fn area2(a: &P, b: &P, c: &P) -> i64 {
    i64::from(b[0] - a[0]) * i64::from(c[2] - a[2])
        - i64::from(c[0] - a[0]) * i64::from(b[2] - a[2])
}

fn left(a: &P, b: &P, c: &P) -> bool {
    area2(a, b, c) < 0
}

fn left_on(a: &P, b: &P, c: &P) -> bool {
    area2(a, b, c) <= 0
}

fn collinear(a: &P, b: &P, c: &P) -> bool {
    area2(a, b, c) == 0
}

fn intersect_prop(a: &P, b: &P, c: &P, d: &P) -> bool {
    if collinear(a, b, c) || collinear(a, b, d) || collinear(c, d, a) || collinear(c, d, b) {
        return false;
    }
    (left(a, b, c) != left(a, b, d)) && (left(c, d, a) != left(c, d, b))
}

fn between(a: &P, b: &P, c: &P) -> bool {
    if !collinear(a, b, c) {
        return false;
    }
    if a[0] != b[0] {
        (a[0] <= c[0] && c[0] <= b[0]) || (a[0] >= c[0] && c[0] >= b[0])
    } else {
        (a[2] <= c[2] && c[2] <= b[2]) || (a[2] >= c[2] && c[2] >= b[2])
    }
}

fn intersect(a: &P, b: &P, c: &P, d: &P) -> bool {
    intersect_prop(a, b, c, d)
        || between(a, b, c)
        || between(a, b, d)
        || between(c, d, a)
        || between(c, d, b)
}

fn vequal(a: &P, b: &P) -> bool {
    a[0] == b[0] && a[2] == b[2]
}

fn pt<'a>(verts: &'a [P], indices: &[u32], i: usize) -> &'a P {
    &verts[(indices[i] & IDX) as usize]
}

fn diagonalie(i: usize, j: usize, verts: &[P], indices: &[u32], loose: bool) -> bool {
    let n = indices.len();
    let (d0, d1) = (pt(verts, indices, i), pt(verts, indices, j));
    for k in 0..n {
        let k1 = next(k, n);
        if k == i || k1 == i || k == j || k1 == j {
            continue;
        }
        let (p0, p1) = (pt(verts, indices, k), pt(verts, indices, k1));
        if vequal(d0, p0) || vequal(d1, p0) || vequal(d0, p1) || vequal(d1, p1) {
            continue;
        }
        let hit = if loose {
            intersect_prop(d0, d1, p0, p1)
        } else {
            intersect(d0, d1, p0, p1)
        };
        if hit {
            return false;
        }
    }
    true
}

fn in_cone(i: usize, j: usize, verts: &[P], indices: &[u32], loose: bool) -> bool {
    let n = indices.len();
    let pi = pt(verts, indices, i);
    let pj = pt(verts, indices, j);
    let pi1 = pt(verts, indices, next(i, n));
    let pin1 = pt(verts, indices, prev(i, n));
    if left_on(pin1, pi, pi1) {
        if loose {
            return left_on(pi, pj, pin1) && left_on(pj, pi, pi1);
        }
        return left(pi, pj, pin1) && left(pj, pi, pi1);
    }
    !(left_on(pi, pj, pi1) && left_on(pj, pi, pin1))
}

fn diagonal(i: usize, j: usize, verts: &[P], indices: &[u32], loose: bool) -> bool {
    in_cone(i, j, verts, indices, loose) && diagonalie(i, j, verts, indices, loose)
}

/// Triangulates the contour; returns false if it had to stop early.
fn triangulate(verts: &[P], indices: &mut Vec<u32>, tris: &mut Vec<[u32; 3]>) -> bool {
    let n = indices.len();
    for i in 0..n {
        let i1 = next(i, n);
        let i2 = next(i1, n);
        if diagonal(i, i2, verts, indices, false) {
            indices[i1] |= EAR;
        }
    }
    while indices.len() > 3 {
        let n = indices.len();
        let mut min_len = -1i64;
        let mut mini = None;
        for i in 0..n {
            let i1 = next(i, n);
            if indices[i1] & EAR != 0 {
                let p0 = pt(verts, indices, i);
                let p2 = pt(verts, indices, next(i1, n));
                let (dx, dz) = (i64::from(p2[0] - p0[0]), i64::from(p2[2] - p0[2]));
                let len = dx * dx + dz * dz;
                if min_len < 0 || len < min_len {
                    min_len = len;
                    mini = Some(i);
                }
            }
        }
        if mini.is_none() {
            for i in 0..n {
                let i1 = next(i, n);
                let i2 = next(i1, n);
                if diagonal(i, i2, verts, indices, true) {
                    let p0 = pt(verts, indices, i);
                    let p2 = pt(verts, indices, next(i2, n));
                    let (dx, dz) = (i64::from(p2[0] - p0[0]), i64::from(p2[2] - p0[2]));
                    let len = dx * dx + dz * dz;
                    if min_len < 0 || len < min_len {
                        min_len = len;
                        mini = Some(i);
                    }
                }
            }
        }
        let Some(i) = mini else {
            return false;
        };
        let mut i1 = next(i, n);
        let i2 = next(i1, n);
        tris.push([indices[i] & IDX, indices[i1] & IDX, indices[i2] & IDX]);
        indices.remove(i1);
        let n = indices.len();
        if i1 >= n {
            i1 = 0;
        }
        let i = prev(i1, n);
        if diagonal(prev(i, n), i1, verts, indices, false) {
            indices[i] |= EAR;
        } else {
            indices[i] &= IDX;
        }
        if diagonal(i, next(i1, n), verts, indices, false) {
            indices[i1] |= EAR;
        } else {
            indices[i1] &= IDX;
        }
    }
    tris.push([indices[0] & IDX, indices[1] & IDX, indices[2] & IDX]);
    true
}
