//! What to draw: a round surface through the points of a cloth, cut into triangles. By
//! itself it would go through what the cloth lies on, as beside a bend inwards it dips by
//! a fourteenth of the next step. So it stays on the side of the triangles with which the
//! cloth touches. Beside what is round itself it may still go 1 to 2 mm deeper than they
//! do, and a ball of 25 cm shows by 6 to 8 mm through cells of 10 cm.
use crate::cloth::Cloth;
use glam::{DVec2, DVec3, Vec3A};

/// A net to lay over the points. It stays the same while the cloth moves.
#[derive(Clone, Debug)]
pub struct Net {
    /// Corners of triangles, against the clock seen from where warp cross weft
    /// points.
    pub sides: Vec<[u32; 3]>,
    /// Place of each corner in the flat cloth, m.
    pub flat: Vec<DVec2>,
    /// The triangle of the cloth that a corner lies on, and the shares of its points.
    on: Vec<([u32; 3], [f32; 3])>,
    /// Sixteen points around a corner and how much each counts.
    around: Vec<[u32; 16]>,
    weights: Vec<[[f32; 4]; 4]>,
}

/// How far from its triangles the round surface goes at most, by the length of a cell. A
/// bend by a right angle within one takes that much.
const BULGE: f32 = 0.15;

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

/// The least room in each direction is enough.
fn add(rooms: &mut Vec<(Vec3A, f32)>, (out, room): (Vec3A, f32)) {
    match rooms.iter_mut().find(|r| r.0.dot(out) > 0.999) {
        Some(known) => known.1 = known.1.min(room),
        None => rooms.push((out, room)),
    }
}

impl Net {
    /// `fine` pieces along each link.
    pub fn new(cloth: &Cloth, fine: usize) -> Self {
        let sheet = &cloth.weave.sheet;
        let [nu, nv] = sheet.size;
        let mut net = Self {
            sides: vec![],
            flat: vec![],
            on: vec![],
            around: vec![],
            weights: vec![],
        };
        // Corners that cells share are there once.
        let row = (nu - 1) * fine + 1;
        let mut known = vec![u32::MAX; row * ((nv - 1) * fine + 1)];
        let point = |k: usize| cloth.weave.at(k % nu, k / nu) as u32;
        let at = |i: isize, j: isize| {
            let there = sheet.there(i, j);
            there.then(|| cloth.weave.at(i as usize, j as usize) as u32)
        };
        let cells = (0..nv - 1).flat_map(|j| (0..nu - 1).map(move |i| [i, j]));
        for [ci, cj] in cells {
            let (rises, halves) = sheet.halves(ci, cj);
            // Around a place in this cell. What is missing there has the place of its
            // neighbour in the cell.
            let near = |k: usize| {
                let (i, j) = (
                    ci as isize + (k % 4) as isize - 1,
                    cj as isize + (k / 4) as isize - 1,
                );
                let inner = |x: isize, c: usize| x.clamp(c as isize, c as isize + 1);
                at(i, j).or(at(inner(i, ci), inner(j, cj)))
            };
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
                    let side = piece.map(|[a, b]| {
                        let id = &mut known[(cj * fine + b) * row + ci * fine + a];
                        if *id == u32::MAX {
                            *id = net.flat.len() as u32;
                            let (u, v) = (a as f32 / fine as f32, b as f32 / fine as f32);
                            let by = match (rises, second) {
                                (true, false) => [1. - u, u - v, v],
                                (true, true) => [1. - v, u, v - u],
                                (false, false) => [1. - u - v, u, v],
                                (false, true) => [1. - v, u + v - 1., 1. - u],
                            };
                            let flat = |i: usize| {
                                sheet.flat[half[i]].expect("a half has all of its corners")
                                    * f64::from(by[i])
                            };
                            net.flat.push(flat(0) + flat(1) + flat(2));
                            net.on.push((half.map(point), by));
                            let any = point(half[0]);
                            net.around
                                .push(std::array::from_fn(|k| near(k).unwrap_or(any)));
                            let ((cu, su), (cv, sv)) = (curve(u), curve(v));
                            net.weights.push([cu, cv, su, sv]);
                        }
                        *id
                    });
                    net.sides.push(side);
                }
            }
        }
        net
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
        let mid = cloth.middle();
        let back = ahead * cloth.last;
        let x: Vec<Vec3A> = (0..cloth.x.len())
            .map(|k| (cloth.x[k] - mid).as_vec3a() - cloth.weave.speed.get(k) * back)
            .collect();
        places.clear();
        normals.clear();
        let most = BULGE * cloth.near.cell;
        let mut rooms = vec![vec![]; x.len()];
        for (k, out, room) in cloth.rooms().filter(|r| r.2 < most) {
            add(&mut rooms[k], (out, room));
        }
        // A corner of a crate is under one triangle, and the next may not dip into it.
        let mut around = vec![vec![]; x.len()];
        for side in &cloth.sides {
            for (k, of) in side.iter().flat_map(|k| side.map(|of| (*k, of))) {
                let of = &rooms[of as usize];
                of.iter().for_each(|r| add(&mut around[k as usize], *r));
            }
        }
        // What `off` is once it goes nowhere farther than there is room.
        let keep = |on: &[u32; 3], off: Vec3A| {
            let all = || on.iter().flat_map(|k| &around[*k as usize]);
            let twice = all().chain(all());
            twice.fold(off, |off, (out, room)| {
                off - *out * (off.dot(*out) + room).min(0.)
            })
        };
        let corners = self.on.iter().zip(&self.around).zip(&self.weights);
        for (((on, by), around), [cu, cv, su, sv]) in corners {
            let (mut along, mut across, mut round) = (Vec3A::ZERO, Vec3A::ZERO, Vec3A::ZERO);
            for j in 0..4 {
                let p: [Vec3A; 4] = std::array::from_fn(|i| x[around[4 * j + i] as usize]);
                across += (p[0] * cu[0] + p[1] * cu[1] + p[2] * cu[2] + p[3] * cu[3]) * sv[j];
                along += (p[0] * su[0] + p[1] * su[1] + p[2] * su[2] + p[3] * su[3]) * cv[j];
                round += (p[0] * cu[0] + p[1] * cu[1] + p[2] * cu[2] + p[3] * cu[3]) * cv[j];
            }
            let flat = on.map(|k| x[k as usize]);
            let flat = flat[0] * by[0] + flat[1] * by[1] + flat[2] * by[2];
            let off = (round - flat).clamp_length_max(most);
            places.push(flat + keep(on, off));
            normals.push(along.cross(across).try_normalize().unwrap_or(Vec3A::Y));
        }
        mid
    }
}
