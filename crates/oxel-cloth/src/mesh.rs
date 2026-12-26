//! What to draw: a round surface through the points of a cloth, cut into triangles. By
//! itself it would go through what the cloth lies on, as beside a bend inwards it dips by
//! a fourteenth of the next step. So it stays on the side of the triangles with which the
//! cloth touches. Beside what is round itself it may still go 1 to 2 mm deeper than they
//! do, and a ball of 25 cm shows by 6 to 8 mm through cells of 10 cm.
use crate::cloth::Cloth;
use glam::{DVec2, DVec3, Vec3A, Vec4};
use std::cell::RefCell;
use std::collections::BTreeMap;

/// A net to lay over the points. It stays the same while the cloth moves.
#[derive(Clone, Debug)]
pub struct Net {
    /// Corners of triangles, against the clock seen from where warp cross weft
    /// points.
    pub sides: Vec<[u32; 3]>,
    /// Place of each corner in the flat cloth, m.
    pub flat: Vec<DVec2>,
    /// Normalized `[0, 1]^2` texture coordinates per corner (duplicating the closing
    /// seam column on wrapped tubes).
    uv: Vec<[f32; 2]>,
    /// The triangle of the cloth that a corner lies on, and the shares of its points.
    on: Vec<([u32; 3], [f32; 3])>,
    /// Sixteen points around a corner and how much each counts.
    around: Vec<[u32; 16]>,
    /// Bitmask of valid stencil entries in `around`; 0 for boundary half-cells that
    /// evaluate directly on their flat triangle.
    valid: Vec<u16>,
    /// Inverse 2×2 flat-coordinate Jacobian `[du_e1, du_e2, dv_e1, dv_e2]` of `on`,
    /// used on half-cells so boundary tangents and normals never invert.
    tri_jac: Vec<[f32; 4]>,
    weights: Vec<[[f32; 4]; 4]>,
    /// Ordered open boundary edges for closing double-sided cloth hems.
    hem: Vec<[u32; 2]>,
    /// Vertex index pairs along a duplicated closing seam `(u = 0, u = 1)`.
    seam_pairs: Vec<(u32, u32)>,
}

/// Reusable flat scratch buffers for [`Net::lay`] and [`Net::lay_with_tangents`].
#[derive(Default)]
struct LayScratch {
    x: Vec<Vec3A>,
    room_head: Vec<u32>,
    room_data: Vec<(Vec3A, f32, u32)>,
    around_head: Vec<u32>,
    around_data: Vec<(Vec3A, f32, u32)>,
    clamped: Vec<f32>,
    tri_normals: Vec<Vec3A>,
    along: Vec<Vec3A>,
    across: Vec<Vec3A>,
}

thread_local! {
    static SCRATCH: RefCell<LayScratch> = RefCell::new(LayScratch::default());
}

/// Weights of a curve through four points, between the middle two, and those of
/// its slope.
fn curve(t: f32) -> ([f32; 4], [f32; 4]) {
    let (a, b) = (t * t, t * t * t);
    (
        [
            0.5 * (2. * a - t - b),
            0.5 * (2. - 5. * a + 3. * b),
            0.5 * (t + 4. * a - 3. * b),
            0.5 * (b - a),
        ],
        [
            0.5 * (4. * t - 1. - 3. * a),
            0.5 * (9. * a - 10. * t),
            0.5 * (1. + 8. * t - 9. * a),
            0.5 * (3. * a - 2. * t),
        ],
    )
}

/// Inserts a clearance plane into a vertex's flat linked list, merging nearly parallel
/// normals by keeping the tighter clearance.
fn add_plane(
    head: &mut [u32],
    data: &mut Vec<(Vec3A, f32, u32)>,
    k: usize,
    (out, room): (Vec3A, f32),
) {
    let mut cur = head[k];
    while cur != u32::MAX {
        let entry = &mut data[cur as usize];
        if entry.0.dot(out) > 1. - 1e-3 {
            entry.1 = entry.1.min(room);
            return;
        }
        cur = entry.2;
    }
    let next = head[k];
    head[k] = data.len() as u32;
    data.push((out, room, next));
}

/// Orthogonal fallback tangent when a derivative degenerates.
fn fallback_tangent(n: Vec3A) -> Vec3A {
    let ref_axis = if n.x.abs() < 0.5 { Vec3A::X } else { Vec3A::Z };
    (ref_axis - n * n.dot(ref_axis))
        .try_normalize()
        .unwrap_or(Vec3A::X)
}

impl Net {
    /// `fine` pieces along each link.
    pub fn new(cloth: &Cloth, fine: usize) -> Self {
        let fine = fine.max(1);
        let sheet = &cloth.weave.sheet;
        let [nu, _] = sheet.size;
        let [cu_cells, cv_cells] = sheet.cell_count();
        let mut net = Self {
            sides: vec![],
            flat: vec![],
            uv: vec![],
            on: vec![],
            around: vec![],
            valid: vec![],
            tri_jac: vec![],
            weights: vec![],
            hem: vec![],
            seam_pairs: vec![],
        };
        // Corners that cells share are there once; wrapped seam columns stay distinct for UVs.
        let grid_u = cu_cells * fine;
        let grid_v = cv_cells * fine;
        let row = grid_u + 1;
        let mut known = vec![u32::MAX; row * (grid_v + 1)];
        let mut grid_coord: Vec<[usize; 2]> = vec![];
        let point = |k: usize| cloth.weave.at(k % nu, k / nu) as u32;
        let at = |i: isize, j: isize| {
            let (ii, jj, _, _) = sheet.resolve(i, j)?;
            let idx = sheet.index(ii, jj);
            sheet.flat[idx]
                .is_some()
                .then(|| cloth.weave.at(ii, jj) as u32)
        };
        let cells = (0..cv_cells).flat_map(|j| (0..cu_cells).map(move |i| [i, j]));
        for [ci, cj] in cells {
            let (rises, halves) = sheet.halves(ci, cj);
            let full_cell = halves[0].is_some() && halves[1].is_some();
            let cell_ids = sheet.corners(ci, cj);
            let local_coords = [
                (ci as isize, cj as isize),
                (ci as isize + 1, cj as isize),
                (ci as isize + 1, cj as isize + 1),
                (ci as isize, cj as isize + 1),
            ];
            let local_flat = local_coords.map(|(i, j)| sheet.flat_at(i, j));
            let mut stencil_valid: u16 = 0;
            let mut stencil_pts: [Option<u32>; 16] = [None; 16];
            if full_cell {
                for (k, slot) in stencil_pts.iter_mut().enumerate() {
                    let (i, j) = (
                        ci as isize + (k % 4) as isize - 1,
                        cj as isize + (k / 4) as isize - 1,
                    );
                    if let Some(p) = at(i, j) {
                        *slot = Some(p);
                        stencil_valid |= 1u16 << k;
                    }
                }
            }
            for [a, b] in (0..fine).flat_map(|b| (0..fine).map(move |a| [a, b])) {
                let [p, q, r, s] = [[a, b], [a + 1, b], [a + 1, b + 1], [a, b + 1]];
                let pieces = if rises {
                    [[p, q, r], [p, r, s]]
                } else {
                    [[p, q, s], [q, r, s]]
                };
                for piece in pieces {
                    let [x, y] = [0, 1].map(|k| piece.iter().map(|c| c[k]).sum::<usize>());
                    let second = if rises { x < y } else { x + y > 3 * fine };
                    let Some(half) = halves[usize::from(second)] else {
                        continue;
                    };
                    let half_flat = half.map(|k| {
                        let slot = cell_ids
                            .iter()
                            .position(|c| *c == Some(k))
                            .expect("triangle corner belongs to cell");
                        local_flat[slot].expect("a half has all of its corners")
                    });
                    let d1 = half_flat[1] - half_flat[0];
                    let d2 = half_flat[2] - half_flat[0];
                    let det = d1.x * d2.y - d1.y * d2.x;
                    let jac = if det.abs() > 1e-12 {
                        let inv = 1. / det;
                        [
                            (d2.y * inv) as f32,
                            (-d1.y * inv) as f32,
                            (-d2.x * inv) as f32,
                            (d1.x * inv) as f32,
                        ]
                    } else {
                        [0.; 4]
                    };
                    let side = piece.map(|[a, b]| {
                        let gu = ci * fine + a;
                        let gv = cj * fine + b;
                        let id = &mut known[gv * row + gu];
                        if *id == u32::MAX {
                            *id = net.flat.len() as u32;
                            let (u, v) = (a as f32 / fine as f32, b as f32 / fine as f32);
                            let by = match (rises, second) {
                                (true, false) => [1. - u, u - v, v],
                                (true, true) => [1. - v, u, v - u],
                                (false, false) => [1. - u - v, u, v],
                                (false, true) => [1. - v, u + v - 1., 1. - u],
                            };
                            net.flat.push(
                                half_flat[0] * f64::from(by[0])
                                    + half_flat[1] * f64::from(by[1])
                                    + half_flat[2] * f64::from(by[2]),
                            );
                            net.uv
                                .push([gu as f32 / grid_u as f32, gv as f32 / grid_v as f32]);
                            net.on.push((half.map(point), by));
                            let any = point(half[0]);
                            net.around
                                .push(std::array::from_fn(|k| stencil_pts[k].unwrap_or(any)));
                            net.valid.push(stencil_valid);
                            net.tri_jac.push(jac);
                            let ((cu, su), (cv, sv)) = (curve(u), curve(v));
                            net.weights.push([cu, cv, su, sv]);
                            grid_coord.push([gu, gv]);
                        }
                        *id
                    });
                    net.sides.push(side);
                }
            }
        }
        if sheet.wrap[0] {
            for gv in 0..=grid_v {
                let a = known[gv * row];
                let b = known[gv * row + grid_u];
                if a != u32::MAX && b != u32::MAX {
                    net.seam_pairs.push((a, b));
                }
            }
        }
        net.hem = build_hem_edges(&net.sides, &grid_coord, [grid_u, grid_v], sheet.wrap);
        net
    }
    /// Normalized `[0, 1]^2` texture coordinates per vertex. When `sheet.wrap[0]` is
    /// true, the closing seam column is duplicated so U wraps seamlessly `0.0 -> 1.0`.
    pub fn uvs(&self) -> Vec<[f32; 2]> {
        self.uv.clone()
    }
    /// Ordered open boundary edges of the net (excluding internal closed seams on tubes),
    /// for closing double-sided cloth hems.
    pub fn hem_edges(&self) -> Vec<[u32; 2]> {
        self.hem.clone()
    }
    /// Per-vertex wetness saturation `[0, 1]` interpolated smoothly from `cloth.wetness()`
    /// onto every vertex of this net, for wet darkening and gloss in shaders.
    pub fn lay_wet(&self, cloth: &Cloth, out: &mut Vec<f32>) {
        out.clear();
        let level = cloth.wetness();
        out.reserve(self.on.len());
        if !cloth.wet.is_active() || level.is_empty() {
            out.resize(self.on.len(), 0.);
            return;
        }
        for &(on, by) in &self.on {
            let w0 = level.get(on[0] as usize).copied().unwrap_or(0.);
            let w1 = level.get(on[1] as usize).copied().unwrap_or(0.);
            let w2 = level.get(on[2] as usize).copied().unwrap_or(0.);
            out.push((w0 * by[0] + w1 * by[1] + w2 * by[2]).clamp(0., 1.));
        }
    }
    /// Places and normals of all corners. `ahead` is the part of the last tick by
    /// which the picture is older than the cloth: 0 draws it where it is. Places are
    /// told from the second return, a place in the world.
    pub fn lay(
        &self,
        cloth: &Cloth,
        ahead: f32,
        places: &mut Vec<Vec3A>,
        normals: &mut Vec<Vec3A>,
    ) -> DVec3 {
        self.lay_inner(cloth, ahead, places, normals, None)
    }
    /// Places, normals, and tangent frames (`xyz` = normalized u-tangent, `w` = bitangent
    /// handedness `±1.0`, matching `oxel-walker/src/draw/figure.wgsl`).
    pub fn lay_with_tangents(
        &self,
        cloth: &Cloth,
        ahead: f32,
        places: &mut Vec<Vec3A>,
        normals: &mut Vec<Vec3A>,
        tangents: &mut Vec<Vec4>,
    ) -> DVec3 {
        self.lay_inner(cloth, ahead, places, normals, Some(tangents))
    }
    fn lay_inner(
        &self,
        cloth: &Cloth,
        ahead: f32,
        places: &mut Vec<Vec3A>,
        normals: &mut Vec<Vec3A>,
        mut tangents: Option<&mut Vec<Vec4>>,
    ) -> DVec3 {
        let mid = cloth.middle();
        let back = ahead * cloth.last;
        places.clear();
        normals.clear();
        if let Some(t) = tangents.as_deref_mut() {
            t.clear();
        }
        if self.on.is_empty() {
            return mid;
        }
        SCRATCH.with(|cell| {
            let mut s = cell.borrow_mut();
            let s = &mut *s;
            let n_cloth = cloth.x.len();
            s.x.clear();
            s.x.extend(
                (0..n_cloth)
                    .map(|k| (cloth.x[k] - mid).as_vec3a() - cloth.weave.speed.get(k) * back),
            );
            let most = cloth.physics.mesh_bulge * cloth.near.cell;
            s.room_head.clear();
            s.room_head.resize(n_cloth, u32::MAX);
            s.room_data.clear();
            for (k, out, room) in cloth.rooms().filter(|r| r.2 < most) {
                add_plane(&mut s.room_head, &mut s.room_data, k, (out, room));
            }
            // A corner of a crate is under one triangle, and the next may not dip into it.
            s.around_head.clear();
            s.around_head.resize(n_cloth, u32::MAX);
            s.around_data.clear();
            for side in &cloth.sides {
                for &k in side {
                    for &of in side {
                        let mut cur = s.room_head[of as usize];
                        while cur != u32::MAX {
                            let (out, room, next) = s.room_data[cur as usize];
                            add_plane(
                                &mut s.around_head,
                                &mut s.around_data,
                                k as usize,
                                (out, room),
                            );
                            cur = next;
                        }
                    }
                }
            }
            let n_verts = self.on.len();
            places.reserve(n_verts);
            normals.reserve(n_verts);
            s.clamped.clear();
            s.clamped.reserve(n_verts);
            let need_tangents = tangents.is_some();
            if need_tangents {
                s.along.clear();
                s.along.reserve(n_verts);
                s.across.clear();
                s.across.reserve(n_verts);
            }
            let mut any_clamped = false;
            for idx in 0..n_verts {
                let (on, by) = self.on[idx];
                let flat_pts = on.map(|k| s.x[k as usize]);
                let flat = flat_pts[0] * by[0] + flat_pts[1] * by[1] + flat_pts[2] * by[2];
                let valid = self.valid[idx];
                let (along, across, round) = if valid == 0 {
                    // Boundary half-cell: evaluate directly on the flat triangle so corners
                    // never warp or invert normals.
                    let e1 = flat_pts[1] - flat_pts[0];
                    let e2 = flat_pts[2] - flat_pts[0];
                    let j = self.tri_jac[idx];
                    let du = e1 * j[0] + e2 * j[1];
                    let dv = e1 * j[2] + e2 * j[3];
                    let (du, dv) = if du.length_squared() > 1e-12 && dv.length_squared() > 1e-12 {
                        (du, dv)
                    } else {
                        (e1, e2)
                    };
                    (du, dv, flat)
                } else {
                    let around = self.around[idx];
                    let mut p = [[Vec3A::ZERO; 4]; 4];
                    for (j, row) in p.iter_mut().enumerate() {
                        for (i, pt) in row.iter_mut().enumerate() {
                            let bit = 4 * j + i;
                            if (valid >> bit) & 1 != 0 {
                                *pt = s.x[around[bit] as usize];
                            }
                        }
                    }
                    if valid != u16::MAX {
                        // Linearly extrapolate missing outer stencil points from the 2×2 cell.
                        for (j, row) in p.iter_mut().enumerate().take(3).skip(1) {
                            if (valid >> (4 * j)) & 1 == 0 {
                                row[0] = 2. * row[1] - row[2];
                            }
                            if (valid >> (4 * j + 3)) & 1 == 0 {
                                row[3] = 2. * row[2] - row[1];
                            }
                        }
                        for i in 1..=2 {
                            if (valid >> i) & 1 == 0 {
                                p[0][i] = 2. * p[1][i] - p[2][i];
                            }
                            if (valid >> (12 + i)) & 1 == 0 {
                                p[3][i] = 2. * p[2][i] - p[1][i];
                            }
                        }
                        if valid & 1 == 0 {
                            p[0][0] = p[0][1] + p[1][0] - p[1][1];
                        }
                        if (valid >> 3) & 1 == 0 {
                            p[0][3] = p[0][2] + p[1][3] - p[1][2];
                        }
                        if (valid >> 12) & 1 == 0 {
                            p[3][0] = p[3][1] + p[2][0] - p[2][1];
                        }
                        if (valid >> 15) & 1 == 0 {
                            p[3][3] = p[3][2] + p[2][3] - p[2][2];
                        }
                    }
                    let [cu, cv, su, sv] = self.weights[idx];
                    let (mut du, mut dv, mut r) = (Vec3A::ZERO, Vec3A::ZERO, Vec3A::ZERO);
                    for j in 0..4 {
                        let row = p[j];
                        let q = row[0] * cu[0] + row[1] * cu[1] + row[2] * cu[2] + row[3] * cu[3];
                        let dq = row[0] * su[0] + row[1] * su[1] + row[2] * su[2] + row[3] * su[3];
                        dv += q * sv[j];
                        du += dq * cv[j];
                        r += q * cv[j];
                    }
                    (du, dv, r)
                };
                let off = (round - flat).clamp_length_max(most);
                let mut kept = off;
                for _ in 0..2 {
                    for &k in &on {
                        let mut cur = s.around_head[k as usize];
                        while cur != u32::MAX {
                            let (out, room, next) = s.around_data[cur as usize];
                            kept -= out * (kept.dot(out) + room).min(0.);
                            cur = next;
                        }
                    }
                }
                let shift = (kept - off).length();
                any_clamped |= shift > 0.;
                s.clamped.push(shift);
                places.push(flat + kept);
                normals.push(along.cross(across).try_normalize().unwrap_or(Vec3A::Y));
                if need_tangents {
                    s.along.push(along);
                    s.across.push(across);
                }
            }
            if any_clamped {
                s.tri_normals.clear();
                s.tri_normals.resize(n_verts, Vec3A::ZERO);
                for &[a, b, c] in &self.sides {
                    let (pa, pb, pc) = (places[a as usize], places[b as usize], places[c as usize]);
                    let n = (pb - pa).cross(pc - pa);
                    s.tri_normals[a as usize] += n;
                    s.tri_normals[b as usize] += n;
                    s.tri_normals[c as usize] += n;
                }
                for &(a, b) in &self.seam_pairs {
                    let sum = s.tri_normals[a as usize] + s.tri_normals[b as usize];
                    s.tri_normals[a as usize] = sum;
                    s.tri_normals[b as usize] = sum;
                }
                let blend_scale = (0.25 * most).max(1e-6);
                for idx in 0..n_verts {
                    let shift = s.clamped[idx];
                    if shift > 0. {
                        let smooth = normals[idx];
                        let flat_n = s.tri_normals[idx].try_normalize().unwrap_or(smooth);
                        let t = (shift / blend_scale).min(1.);
                        normals[idx] = (smooth * (1. - t) + flat_n * t)
                            .try_normalize()
                            .unwrap_or(flat_n);
                    }
                }
            }
            if let Some(out_t) = tangents {
                out_t.reserve(n_verts);
                for idx in 0..n_verts {
                    let n = normals[idx];
                    let along = s.along[idx];
                    let across = s.across[idx];
                    let t = (along - n * n.dot(along))
                        .try_normalize()
                        .unwrap_or_else(|| fallback_tangent(n));
                    let w = if n.cross(t).dot(across) < 0. { -1. } else { 1. };
                    out_t.push(Vec4::new(t.x, t.y, t.z, w));
                }
            }
        });
        mid
    }
}

/// Finds all open boundary edges (topological edges belonging to exactly one triangle,
/// excluding closed wrap seams) and chains them into ordered loops.
fn build_hem_edges(
    sides: &[[u32; 3]],
    coords: &[[usize; 2]],
    grid: [usize; 2],
    wrap: [bool; 2],
) -> Vec<[u32; 2]> {
    let topo = |v: u32| -> [usize; 2] {
        let [u, w] = coords[v as usize];
        [
            if wrap[0] { u % grid[0] } else { u },
            if wrap[1] { w % grid[1] } else { w },
        ]
    };
    type EdgeKey = ([usize; 2], [usize; 2]);
    let mut counts: BTreeMap<EdgeKey, (usize, [u32; 2])> = BTreeMap::new();
    for &[a, b, c] in sides {
        for [u, v] in [[a, b], [b, c], [c, a]] {
            let (tu, tv) = (topo(u), topo(v));
            let key = if tu < tv { (tu, tv) } else { (tv, tu) };
            counts
                .entry(key)
                .and_modify(|e| e.0 += 1)
                .or_insert((1, [u, v]));
        }
    }
    let mut outgoing: BTreeMap<[usize; 2], Vec<[u32; 2]>> = BTreeMap::new();
    for (count, edge) in counts.into_values() {
        if count == 1 {
            outgoing.entry(topo(edge[0])).or_default().push(edge);
        }
    }
    let mut ordered = vec![];
    while let Some((&start_key, _)) = outgoing.iter().find(|(_, edges)| !edges.is_empty()) {
        let mut cur = start_key;
        while let Some(edge) = outgoing.get_mut(&cur).and_then(Vec::pop) {
            ordered.push(edge);
            cur = topo(edge[1]);
        }
    }
    ordered
}
