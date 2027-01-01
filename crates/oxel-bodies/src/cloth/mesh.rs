//! What to draw: a round surface through the points of a cloth, cut into triangles. By
//! itself it would go through what the cloth lies on, as beside a bend inwards it dips by
//! a fourteenth of the next step. So it stays on the side of the triangles with which the
//! cloth touches. Beside what is round itself it may still go 1 to 2 mm deeper than they
//! do, and a ball of 25 cm shows by 6 to 8 mm through cells of 10 cm.
use crate::cloth::cloth::Cloth;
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
    /// Subdivision factor per cloth cell and last synchronized cloth topology revision.
    fine: usize,
    topology_revision: u64,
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
            fine,
            topology_revision: cloth.topology_revision(),
        };
        // Corners that cells share are there once; wrapped seam columns stay distinct for UVs.
        let grid_u = cu_cells * fine;
        let grid_v = cv_cells * fine;
        let row = grid_u + 1;
        let mut known = vec![u32::MAX; row * (grid_v + 1)];
        let point = |k: usize| cloth.weave.at(k % nu, k / nu) as u32;
        let at = |i: isize, j: isize| {
            let (ii, jj, _, _) = sheet.resolve(i, j)?;
            let idx = sheet.index(ii, jj);
            sheet.flat[idx]
                .is_some()
                .then(|| cloth.weave.at(ii, jj) as u32)
        };
        let has_tears = cloth.weave.has_tears();
        let mut torn_cells: Vec<[usize; 2]> = vec![];
        let cells = (0..cv_cells).flat_map(|j| (0..cu_cells).map(move |i| [i, j]));
        for [ci, cj] in cells {
            if has_tears && cloth.weave.cell_tear_mask(ci, cj) != 0 {
                torn_cells.push([ci, cj]);
                continue;
            }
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
                if !has_tears {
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
                } else {
                    // Populate the 4×4 Catmull-Rom stencil via intact-link BFS from the
                    // intact 2×2 core so smooth interpolation never crosses a rip.
                    let mut reachable = [false; 16];
                    for core in [5usize, 6, 9, 10] {
                        reachable[core] = true;
                    }
                    let link_ok = |a: (isize, isize), b: (isize, isize)| -> bool {
                        let (di, dj) = (b.0 - a.0, b.1 - a.1);
                        let (base_i, base_j, axis) = if di == 1 && dj == 0 {
                            (a.0, a.1, 0)
                        } else if di == -1 && dj == 0 {
                            (b.0, b.1, 0)
                        } else if di == 0 && dj == 1 {
                            (a.0, a.1, 1)
                        } else if di == 0 && dj == -1 {
                            (b.0, b.1, 1)
                        } else {
                            return false;
                        };
                        let Some((ii, jj, _, _)) = sheet.resolve(base_i, base_j) else {
                            return false;
                        };
                        !cloth.weave.link_torn(ii, jj, axis)
                    };
                    for _ in 0..3 {
                        let prev = reachable;
                        for sy in 0..4usize {
                            for sx in 0..4usize {
                                let idx = sy * 4 + sx;
                                if !prev[idx] {
                                    continue;
                                }
                                let a =
                                    (ci as isize + sx as isize - 1, cj as isize + sy as isize - 1);
                                for (dx, dy) in [(1isize, 0isize), (-1, 0), (0, 1), (0, -1)] {
                                    let (nx, ny) = (sx as isize + dx, sy as isize + dy);
                                    if !(0..4).contains(&nx) || !(0..4).contains(&ny) {
                                        continue;
                                    }
                                    let nidx = ny as usize * 4 + nx as usize;
                                    if reachable[nidx] {
                                        continue;
                                    }
                                    let b = (a.0 + dx, a.1 + dy);
                                    if at(b.0, b.1).is_some() && link_ok(a, b) {
                                        reachable[nidx] = true;
                                    }
                                }
                            }
                        }
                    }
                    for (k, slot) in stencil_pts.iter_mut().enumerate() {
                        if !reachable[k] {
                            continue;
                        }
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
                    let jac = flat_jacobian(half_flat);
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
                        }
                        *id
                    });
                    net.sides.push(side);
                }
            }
        }
        if !torn_cells.is_empty() {
            append_torn_cells(
                &mut net,
                cloth,
                &torn_cells,
                &mut known,
                row,
                [grid_u, grid_v],
                fine,
            );
        }
        if sheet.wrap[0] {
            for gv in 0..=grid_v {
                let cj = (gv / fine).min(cv_cells.saturating_sub(1));
                if has_tears && cloth.weave.cell_tear_mask(cu_cells - 1, cj) != 0 {
                    continue;
                }
                let a = known[gv * row];
                let b = known[gv * row + grid_u];
                if a != u32::MAX && b != u32::MAX {
                    net.seam_pairs.push((a, b));
                }
            }
        }
        net.hem = build_hem_edges(net.flat.len(), &net.sides, &net.seam_pairs);
        net
    }
    /// Synchronizes net topology with `cloth` after any link or eyelet tears.
    /// Returns `true` when the mesh topology was rebuilt, `false` when already current.
    pub fn sync(&mut self, cloth: &Cloth) -> bool {
        if self.topology_revision == cloth.topology_revision() {
            return false;
        }
        *self = Self::new(cloth, self.fine);
        true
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

/// Inverse 2×2 flat-coordinate Jacobian `[du_e1, du_e2, dv_e1, dv_e2]` for a flat triangle.
fn flat_jacobian(tri: [DVec2; 3]) -> [f32; 4] {
    let d1 = tri[1] - tri[0];
    let d2 = tri[2] - tri[0];
    let det = d1.x * d2.y - d1.y * d2.x;
    if det.abs() > 1e-12 {
        let inv = 1. / det;
        [
            (d2.y * inv) as f32,
            (-d1.y * inv) as f32,
            (-d2.x * inv) as f32,
            (d1.x * inv) as f32,
        ]
    } else {
        [0.; 4]
    }
}

/// Deterministic unit hash in `[-1, 1]` for torn-edge split offsets and jagged fringe teeth.
fn tear_hash(a: usize, b: usize, c: usize) -> f32 {
    let mut x = (a as u64)
        .wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((b as u64).wrapping_mul(0xBF58_476D_1CE4_E5B9))
        .wrapping_add((c as u64).wrapping_mul(0x94D0_49BB_1331_11EB));
    x ^= x >> 30;
    x = x.wrapping_mul(0xBF58_476D_1CE4_E5B9);
    x ^= x >> 27;
    let frac = ((x >> 11) as f64) * (1.0 / ((1u64 << 53) as f64));
    (2.0 * frac - 1.0) as f32
}

/// Exact affine barycentric weights of `p` in flat triangle `tri`, or `None` if degenerate.
fn affine_bary(p: DVec2, tri: [DVec2; 3]) -> Option<[f32; 3]> {
    let d1 = tri[1] - tri[0];
    let d2 = tri[2] - tri[0];
    let det = d1.x * d2.y - d1.y * d2.x;
    if det.abs() <= 1e-12 {
        return None;
    }
    let dp = p - tri[0];
    let b1 = (dp.x * d2.y - dp.y * d2.x) / det;
    let b2 = (d1.x * dp.y - d1.y * dp.x) / det;
    let b0 = 1. - b1 - b2;
    Some([b0 as f32, b1 as f32, b2 as f32])
}

/// Rotates cell-local `(u, v) in [0, 1]^2` by `rot` quarter turns CCW (`0..4`).
fn rot_uv(u: f32, v: f32, rot: usize) -> (f32, f32) {
    match rot & 3 {
        0 => (u, v),
        1 => (1. - v, u),
        2 => (1. - u, 1. - v),
        _ => (v, 1. - u),
    }
}

/// Splits torn cells along jagged zero-pop seams anchored to intact triangles on each flap,
/// so rips start at 0 mm width and peel open smoothly into fluttering ragged edges.
fn append_torn_cells(
    net: &mut Net,
    cloth: &Cloth,
    torn_cells: &[[usize; 2]],
    known: &mut [u32],
    row: usize,
    grid: [usize; 2],
    fine: usize,
) {
    let sheet = &cloth.weave.sheet;
    let [nu, _] = sheet.size;
    let [cu_cells, cv_cells] = sheet.cell_count();
    let jag = cloth.tear_params.jaggedness.clamp(0., 0.25);

    // Map each cloth weave vertex to an intact triangle (weave IDs + flat coords) touching it,
    // so torn flaps without 3 intact corners inside the torn cell cantilever cleanly from
    // their neighboring intact fabric.
    let mut intact_for_vert: BTreeMap<u32, ([u32; 3], [DVec2; 3])> = BTreeMap::new();
    for cj in 0..cv_cells {
        for ci in 0..cu_cells {
            if cloth.weave.cell_tear_mask(ci, cj) != 0 {
                continue;
            }
            let (_, halves) = sheet.halves(ci, cj);
            let cell_ids = sheet.corners(ci, cj);
            let local_coords = [
                (ci as isize, cj as isize),
                (ci as isize + 1, cj as isize),
                (ci as isize + 1, cj as isize + 1),
                (ci as isize, cj as isize + 1),
            ];
            let local_flat = local_coords.map(|(i, j)| sheet.flat_at(i, j));
            for half in halves.into_iter().flatten() {
                let tri_w = half.map(|k| cloth.weave.at(k % nu, k / nu) as u32);
                let tri_f = half.map(|k| {
                    let slot = cell_ids
                        .iter()
                        .position(|c| *c == Some(k))
                        .expect("triangle corner belongs to cell");
                    local_flat[slot].expect("a half has all of its corners")
                });
                for &v in &tri_w {
                    intact_for_vert.entry(v).or_insert((tri_w, tri_f));
                }
            }
        }
    }

    let edge_split = |ci: usize, cj: usize, edge: usize| -> f32 {
        let (li, lj, axis) = match edge & 3 {
            0 => (ci, cj, 0),
            1 => ((ci + 1) % nu, cj, 1),
            2 => (ci, cj + 1, 0),
            _ => (ci, cj, 1),
        };
        let spread = 0.5 * jag.min(0.25);
        (0.5 + spread * tear_hash(li, lj, axis)).clamp(0.25, 1. - 0.25)
    };
    // Maps the canonical shared split point on rotated edge `local_edge` back into the
    // cell's rotated `(u, v)` frame so adjacent torn cells always agree on shared cut edges.
    let edge_split_rot = |ci: usize, cj: usize, rot: usize, local_edge: usize| -> (f32, f32) {
        let orig_edge = (local_edge + rot) & 3;
        let f = edge_split(ci, cj, orig_edge);
        let (pu, pv) = match orig_edge {
            0 => (f, 0.),
            1 => (1., f),
            2 => (f, 1.),
            _ => (0., f),
        };
        rot_uv(pu, pv, (4 - (rot & 3)) & 3)
    };

    for &[ci, cj] in torn_cells {
        let local_coords = [
            (ci as isize, cj as isize),
            (ci as isize + 1, cj as isize),
            (ci as isize + 1, cj as isize + 1),
            (ci as isize, cj as isize + 1),
        ];
        let Some(c_flat) = (|| -> Option<[DVec2; 4]> {
            Some([
                sheet.flat_at(local_coords[0].0, local_coords[0].1)?,
                sheet.flat_at(local_coords[1].0, local_coords[1].1)?,
                sheet.flat_at(local_coords[2].0, local_coords[2].1)?,
                sheet.flat_at(local_coords[3].0, local_coords[3].1)?,
            ])
        })() else {
            continue;
        };
        let Some(c_weave) = (|| -> Option<[u32; 4]> {
            let ids = sheet.corners(ci, cj);
            Some([
                cloth.weave.at(ids[0]? % nu, ids[0]? / nu) as u32,
                cloth.weave.at(ids[1]? % nu, ids[1]? / nu) as u32,
                cloth.weave.at(ids[2]? % nu, ids[2]? / nu) as u32,
                cloth.weave.at(ids[3]? % nu, ids[3]? / nu) as u32,
            ])
        })() else {
            continue;
        };
        let mask = cloth.weave.cell_tear_mask(ci, cj);
        let flat_at_uv = |u: f32, v: f32| -> DVec2 {
            let (u, v) = (f64::from(u), f64::from(v));
            let bot = c_flat[0].lerp(c_flat[1], u);
            let top = c_flat[3].lerp(c_flat[2], u);
            bot.lerp(top, v)
        };
        // Find an intact anchor triangle for a subset of corners of this cell.
        let find_anchor = |corners: &[usize]| -> Option<([u32; 3], [DVec2; 3])> {
            // Prefer an intact triangle adjacent to one of these corners in the neighboring cell,
            // with flat coordinates aligned to this cell's unrolled periodic coordinates.
            for &c in corners {
                if let Some(&(tri_w, mut tri_f)) = intact_for_vert.get(&c_weave[c]) {
                    if let Some(pos) = tri_w.iter().position(|&v| v == c_weave[c]) {
                        let shift = c_flat[c] - tri_f[pos];
                        for f in &mut tri_f {
                            *f += shift;
                        }
                    }
                    return Some((tri_w, tri_f));
                }
            }
            if corners.len() >= 3 {
                let tri_w = [
                    c_weave[corners[0]],
                    c_weave[corners[1]],
                    c_weave[corners[2]],
                ];
                let tri_f = [c_flat[corners[0]], c_flat[corners[1]], c_flat[corners[2]]];
                return Some((tri_w, tri_f));
            }
            None
        };

        // Emits a vertex at cell-local `(u, v)`, reusing the shared intact boundary `known`
        // slot when `share_grid` is true (keeping the flap watertight with intact neighbors).
        let mut emit_vertex =
            |u: f32, v: f32, anchor: ([u32; 3], [DVec2; 3]), share_grid: bool| -> u32 {
                let uf = u * fine as f32;
                let vf = v * fine as f32;
                if share_grid {
                    let a = uf.round() as usize;
                    let b = vf.round() as usize;
                    if (uf - a as f32).abs() < 1e-4 && (vf - b as f32).abs() < 1e-4 {
                        let gu = ci * fine + a;
                        let gv = cj * fine + b;
                        let slot = known[gv * row + gu];
                        if slot != u32::MAX {
                            return slot;
                        }
                    }
                }
                let p = flat_at_uv(u, v);
                let by = affine_bary(p, anchor.1).unwrap_or([1., 0., 0.]);
                let jac = flat_jacobian(anchor.1);
                let id = net.flat.len() as u32;
                net.flat.push(p);
                net.uv.push([
                    (ci as f32 + u) * fine as f32 / grid[0] as f32,
                    (cj as f32 + v) * fine as f32 / grid[1] as f32,
                ]);
                net.on.push((anchor.0, by));
                net.around.push([anchor.0[0]; 16]);
                net.valid.push(0);
                net.tri_jac.push(jac);
                net.weights.push([[0.; 4]; 4]);
                if share_grid {
                    let a = uf.round() as usize;
                    let b = vf.round() as usize;
                    if (uf - a as f32).abs() < 1e-4 && (vf - b as f32).abs() < 1e-4 {
                        let gu = ci * fine + a;
                        let gv = cj * fine + b;
                        if known[gv * row + gu] == u32::MAX {
                            known[gv * row + gu] = id;
                        }
                    }
                }
                id
            };

        // Helper: emits a subdivided flap strip between two polylines `left_pts[0..=fine]`
        // and `right_pts[0..=fine]` in canonical `(u, v)` rotated by `rot`, returning the
        // last row's `(left_id, right_id)` for manifold continuation.
        let mut emit_strip = |rot: usize,
                              left_pts: &[(f32, f32, bool)],
                              right_pts: &[(f32, f32, bool)],
                              anchor: ([u32; 3], [DVec2; 3])|
         -> Option<(u32, u32)> {
            let mut l_ids = Vec::with_capacity(left_pts.len());
            let mut r_ids = Vec::with_capacity(right_pts.len());
            for &(u, v, share) in left_pts {
                let (ru, rv) = rot_uv(u, v, rot);
                l_ids.push(emit_vertex(ru, rv, anchor, share));
            }
            for &(u, v, share) in right_pts {
                let (ru, rv) = rot_uv(u, v, rot);
                r_ids.push(emit_vertex(ru, rv, anchor, share));
            }
            for k in 0..l_ids.len().saturating_sub(1) {
                let (a, b, c, d) = (l_ids[k], r_ids[k], r_ids[k + 1], l_ids[k + 1]);
                if a != b && b != c && a != c {
                    net.sides.push([a, b, c]);
                }
                if a != c && c != d && a != d {
                    net.sides.push([a, c, d]);
                }
            }
            Some((*l_ids.last()?, *r_ids.last()?))
        };

        let rot_corner = |c: usize, rot: usize| (c + rot) & 3;
        let broken_count = mask.count_ones();
        if broken_count == 1 {
            // Crack tip: rotate so edge 0 (bottom) is the single broken edge.
            // Snap the top tip onto an existing grid vertex (`tip_a / fine`) so the intact
            // top edge stays watertight with the adjacent cell for any `fine` (including odd).
            let rot = mask.trailing_zeros() as usize;
            let s0 = edge_split_rot(ci, cj, rot, 0).0;
            let tip_a = (fine / 2).max(1).min(fine.saturating_sub(1));
            let tip_u = if fine > 1 {
                tip_a as f32 / fine as f32
            } else {
                0.5
            };
            let mut seam = Vec::with_capacity(fine + 1);
            let mut left_edge = Vec::with_capacity(fine + 1);
            let mut right_edge = Vec::with_capacity(fine + 1);
            for k in 0..=fine {
                let t = k as f32 / fine as f32;
                let base_u = s0 * (1. - t) + tip_u * t;
                let tooth = if k > 0 && k < fine {
                    jag * tear_hash(ci * 31 + k, cj * 17 + rot, 1)
                } else {
                    0.
                };
                let su = (base_u + tooth).clamp(0.25, 1. - 0.25);
                // Top tip shares the intact top-edge grid vertex when `fine > 1`.
                let tip = k == fine && fine > 1;
                seam.push((su, t, tip));
                left_edge.push((0., t, true));
                right_edge.push((1., t, true));
            }
            let c0 = rot_corner(0, rot);
            let c1 = rot_corner(1, rot);
            let c2 = rot_corner(2, rot);
            let c3 = rot_corner(3, rot);
            let left_anchor = (
                [c_weave[c0], c_weave[c3], c_weave[c2]],
                [c_flat[c0], c_flat[c3], c_flat[c2]],
            );
            let right_anchor = (
                [c_weave[c1], c_weave[c2], c_weave[c3]],
                [c_flat[c1], c_flat[c2], c_flat[c3]],
            );
            if fine == 1 {
                emit_strip(rot, &left_edge, &seam, left_anchor);
                emit_strip(rot, &seam, &right_edge, right_anchor);
            } else {
                // Emit lower rows `0..fine-1` as clean strips, then close the top row against
                // every shared grid vertex along `v = 1` reusing the exact strip top vertices.
                let left_last = emit_strip(rot, &left_edge[..fine], &seam[..fine], left_anchor);
                let right_last = emit_strip(rot, &seam[..fine], &right_edge[..fine], right_anchor);
                let top_ids: Vec<u32> = (0..=fine)
                    .map(|a| {
                        let (ru, rv) = rot_uv(a as f32 / fine as f32, 1., rot);
                        let anc = if a <= tip_a {
                            left_anchor
                        } else {
                            right_anchor
                        };
                        emit_vertex(ru, rv, anc, true)
                    })
                    .collect();
                if let (Some((l_prev, s_left_prev)), Some((s_right_prev, r_prev))) =
                    (left_last, right_last)
                {
                    // Left top closure: `l_prev -> s_left_prev -> top_ids[tip_a] -> ... -> top_ids[0]`.
                    net.sides.push([l_prev, s_left_prev, top_ids[tip_a]]);
                    for a in (0..tip_a).rev() {
                        net.sides.push([l_prev, top_ids[a + 1], top_ids[a]]);
                    }
                    // Right top closure: `s_right_prev -> r_prev -> top_ids[fine] -> ... -> top_ids[tip_a]`.
                    net.sides.push([s_right_prev, r_prev, top_ids[tip_a]]);
                    for a in tip_a..fine {
                        net.sides.push([r_prev, top_ids[a + 1], top_ids[a]]);
                    }
                }
            }
        } else if mask == 0b0101 || mask == 0b1010 {
            // Two opposite edges broken (through-rip): rotate so edges 0 & 2 are broken.
            let rot = if mask == 0b0101 { 0 } else { 1 };
            let s0 = edge_split_rot(ci, cj, rot, 0).0;
            let s2 = edge_split_rot(ci, cj, rot, 2).0;
            let mut seam = Vec::with_capacity(fine + 1);
            let mut left_edge = Vec::with_capacity(fine + 1);
            let mut right_edge = Vec::with_capacity(fine + 1);
            for k in 0..=fine {
                let t = k as f32 / fine as f32;
                let base_u = s0 * (1. - t) + s2 * t;
                let tooth = if k > 0 && k < fine {
                    jag * tear_hash(ci * 37 + k, cj * 23 + rot, 2)
                } else {
                    0.
                };
                let su = (base_u + tooth).clamp(0.25, 1. - 0.25);
                seam.push((su, t, false));
                left_edge.push((0., t, true));
                right_edge.push((1., t, true));
            }
            let c0 = rot_corner(0, rot);
            let c1 = rot_corner(1, rot);
            let c2 = rot_corner(2, rot);
            let c3 = rot_corner(3, rot);
            if let Some(left_anchor) = find_anchor(&[c0, c3]) {
                emit_strip(rot, &left_edge, &seam, left_anchor);
            }
            if let Some(right_anchor) = find_anchor(&[c1, c2]) {
                emit_strip(rot, &seam, &right_edge, right_anchor);
            }
        } else if broken_count == 2 {
            // Two adjacent edges broken (L-tear / torn eyelet notch): rotate so edges 0 & 3
            // around corner 0 are broken, leaving intact 3-corner triangle `{1, 2, 3}`.
            let rot = match mask {
                0b1001 => 0,
                0b0011 => 1,
                0b0110 => 2,
                _ => 3,
            };
            let s0 = edge_split_rot(ci, cj, rot, 0).0;
            let s3 = edge_split_rot(ci, cj, rot, 3).1;
            let mut diag = Vec::with_capacity(fine + 1);
            for k in 0..=fine {
                let t = k as f32 / fine as f32;
                let base_u = s0 * (1. - t);
                let base_v = s3 * t;
                let tooth = if k > 0 && k < fine {
                    0.5 * jag * tear_hash(ci * 41 + k, cj * 29 + rot, 3)
                } else {
                    0.
                };
                diag.push((
                    (base_u + tooth).clamp(0.1, 1. - 0.1),
                    (base_v + tooth).clamp(0.1, 1. - 0.1),
                    false,
                ));
            }
            let c0 = rot_corner(0, rot);
            let c1 = rot_corner(1, rot);
            let c2 = rot_corner(2, rot);
            let c3 = rot_corner(3, rot);
            // Main intact 3-corner component `{1, 2, 3}` fans CCW from an interior hub
            // around the jagged diagonal and every shared grid vertex on both intact edges
            // (zero T-junctions on the intact right and top borders).
            let main_anchor = (
                [c_weave[c1], c_weave[c2], c_weave[c3]],
                [c_flat[c1], c_flat[c2], c_flat[c3]],
            );
            let (rh_u, rh_v) = rot_uv(1. - 0.25, 1. - 0.25, rot);
            let hub = emit_vertex(rh_u, rh_v, main_anchor, false);
            let mut ring = Vec::with_capacity(3 * fine + 3);
            // Jagged diagonal from `(0, s3)` to `(s0, 0)` (CCW along the open cut).
            for k in (0..=fine).rev() {
                let (u, v, _) = diag[k];
                let (ru, rv) = rot_uv(u, v, rot);
                ring.push(emit_vertex(ru, rv, main_anchor, false));
            }
            // Intact right edge `(1, 0) -> (1, 1)`.
            for k in 0..=fine {
                let (ru, rv) = rot_uv(1., k as f32 / fine as f32, rot);
                ring.push(emit_vertex(ru, rv, main_anchor, true));
            }
            // Intact top edge `(1 - 1/fine, 1) -> (0, 1)`.
            for k in (0..fine).rev() {
                let (ru, rv) = rot_uv(k as f32 / fine as f32, 1., rot);
                ring.push(emit_vertex(ru, rv, main_anchor, true));
            }
            let rlen = ring.len();
            for k in 0..rlen {
                let a = ring[k];
                let b = ring[(k + 1) % rlen];
                if a != b && a != hub && b != hub {
                    net.sides.push([hub, a, b]);
                }
            }
            // Corner lip `{0}` anchored to any neighboring intact triangle touching `c0`.
            if let Some(corner_anchor) = find_anchor(&[c0]) {
                let (ru0, rv0) = rot_uv(0., 0., rot);
                let o_id = emit_vertex(ru0, rv0, corner_anchor, true);
                let mut lip_ids = Vec::with_capacity(fine + 1);
                for &(u, v, _) in &diag {
                    let (ru, rv) = rot_uv(u, v, rot);
                    lip_ids.push(emit_vertex(ru, rv, corner_anchor, false));
                }
                for k in 0..fine {
                    net.sides.push([o_id, lip_ids[k], lip_ids[k + 1]]);
                }
            }
        } else if broken_count == 3 {
            // Three edges broken: keep one jagged ragged flap attached to the single intact edge.
            let intact_edge = (!mask & 0b1111).trailing_zeros() as usize;
            let rot = (intact_edge + 1) & 3; // rotate so intact edge lies on left (edge 3)
            let c0 = rot_corner(0, rot);
            let c3 = rot_corner(3, rot);
            if let Some(anchor) = find_anchor(&[c0, c3]) {
                let mut left_edge = Vec::with_capacity(fine + 1);
                let mut ridge = Vec::with_capacity(fine + 1);
                for k in 0..=fine {
                    let t = k as f32 / fine as f32;
                    let tooth = jag * tear_hash(ci * 43 + k, cj * 31 + rot, 4);
                    left_edge.push((0., t, true));
                    ridge.push(((0.25 + 0.1 + tooth).clamp(0.1, 0.5), t, false));
                }
                emit_strip(rot, &left_edge, &ridge, anchor);
            }
        }
    }
}

/// Finds all open boundary edges (topological edges belonging to exactly one triangle,
/// excluding closed wrap seams) and chains them into ordered loops.
fn build_hem_edges(
    vert_count: usize,
    sides: &[[u32; 3]],
    seam_pairs: &[(u32, u32)],
) -> Vec<[u32; 2]> {
    let mut canonical: Vec<u32> = (0..vert_count as u32).collect();
    for &(a, b) in seam_pairs {
        if (b as usize) < canonical.len() {
            canonical[b as usize] = a;
        }
    }
    let topo = |v: u32| canonical[v as usize];
    let mut counts: BTreeMap<(u32, u32), (usize, [u32; 2])> = BTreeMap::new();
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
    let mut outgoing: BTreeMap<u32, Vec<[u32; 2]>> = BTreeMap::new();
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
