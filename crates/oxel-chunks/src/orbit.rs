//! First hit on an equiangular cubed sphere. The six faces share one table
//! of angular boundaries. Every stride reads the same full-resolution array.
//! Each column is solid up to a spherical cap, including exposed radial walls.

pub const ORBIT_WGSL: &str = include_str!("orbit.wgsl");

/// Header and boundary tangents in binding 0, one word per cell in binding 1.
pub struct Orbit {
    nodes: Vec<[u32; 8]>,
    words: Vec<u32>,
}

// Faces in the directions +i, +j, -i, -j of each local frame.
const EDGES: [[usize; 4]; 6] = [
    [1, 4, 3, 5],
    [2, 4, 0, 5],
    [3, 4, 1, 5],
    [0, 4, 2, 5],
    [1, 2, 3, 0],
    [1, 0, 3, 2],
];

fn projections([x, y, z]: [f32; 3]) -> [f32; 6] {
    [x, y, -x, -y, z, -z]
}

fn dot(a: [f32; 3], b: [f32; 3]) -> f32 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}

fn height(word: u32) -> f32 {
    f32::from_bits(word & !1)
}

// Scale each triple into signed fixed point. The largest component is
// below 2^29. Pairs of products and the sum of three squares then fit
// in i32 and u64 respectively, including at the cube seams.
fn scale(v: f32) -> f32 {
    f32::from_bits((282 - (v.to_bits() >> 23)).clamp(1, 254) << 23)
}

fn product(a: i32, b: i32) -> i32 {
    let p = i64::from(a) * i64::from(b);
    (p.signum() * ((p.abs() + (1 << 28)) >> 29)) as i32
}

/// Nonnegative squared radial clearance at a wall. Eliminate division:
/// with distance parameter N/D on the ray, compare |D*eye+N*dir|²
/// with (D*radius)². The comparison precedes conversion back to metres.
fn wall(
    eye: [f32; 3],
    dir: [f32; 3],
    [face, axis]: [usize; 2],
    end: f32,
    slope: f32,
    radius: f32,
    h: f32,
) -> Option<f32> {
    const ONE: f32 = (1 << 29) as f32;
    let scale3 = |a: [f32; 3], r| scale(a.into_iter().map(f32::abs).fold(r, f32::max));
    let m = scale3(eye, radius.max(h.abs()));
    let v = scale3(dir, 0.);
    let a = eye.map(|x| (x * m) as i32);
    let b = dir.map(|x| (x * v) as i32);
    let pr = |[x, y, z]: [i32; 3]| [x, y, -x, -y, z, -z];
    let s = (slope * ONE) as i32;
    let n = product(s, pr(a)[face]) - pr(a)[axis];
    let d = pr(b)[axis] - product(s, pr(b)[face]);
    // For a nearly parallel plane a rounded numerator moves the wall
    // too far. Use the already computed crossing, scaled independently
    // of the small component. The bounded ratio keeps both products
    // inside the same 30-bit range as the other planes.
    let (n, d) = if d.unsigned_abs() < 1 << 25 {
        let ratio = end * (m / v);
        if !(0.0..8.).contains(&ratio) {
            return None;
        }
        ((ratio * 134217728.) as i32, 1 << 27)
    } else {
        let shift = n.unsigned_abs().max(d.unsigned_abs()).leading_zeros() - 2;
        (n << shift, d << shift)
    };
    let square = |x: i32| u64::from(x.unsigned_abs()).pow(2);
    let r = product(d, (radius * m) as i32 + (h * m) as i32);
    let p2 = (0..3)
        .map(|k| square(product(d, a[k]) + product(n, b[k])))
        .sum::<u64>();
    let delta = square(r).saturating_sub(p2);
    let unit = ONE / (m * d as f32);
    Some(delta as f32 * unit * unit)
}

impl Orbit {
    /// Sample (face, i, j) once per cell. The word is the bits of altitude
    /// in metres with bit 0 replaced by a water flag. Radii must be positive.
    pub fn new(radius: f32, level: u8, mut sample: impl FnMut(u8, u32, u32) -> u32) -> Self {
        assert!(radius.is_finite() && radius > 0. && level <= 14);
        let n = 1u32 << level;
        let mut words = Vec::with_capacity((6 * n * n) as usize);
        let mut highest = f32::NEG_INFINITY;
        for face in 0..6 {
            for j in 0..n {
                for i in 0..n {
                    let word = sample(face, i, j);
                    let h = height(word);
                    assert!(h.is_finite() && h > -radius);
                    highest = highest.max(h);
                    words.push(word);
                }
            }
        }
        let mut nodes = vec![[0; 8]; 1 + (n as usize + 1).div_ceil(8)];
        nodes[0] = [
            radius.to_bits(),
            highest.to_bits(),
            n,
            level.into(),
            (radius * std::f32::consts::FRAC_PI_2 / n as f32).to_bits(),
            0,
            0,
            0,
        ];
        for k in 0..=n as usize {
            let angle = std::f64::consts::FRAC_PI_4 * (2. * k as f64 / f64::from(n) - 1.);
            nodes[1 + k / 8][k % 8] = (libm::tan(angle) as f32).to_bits();
        }
        Self { nodes, words }
    }

    pub fn nodes(&self) -> &[[u32; 8]] {
        &self.nodes
    }

    pub fn words(&self) -> &[u32] {
        &self.words
    }

    fn edge(&self, k: usize) -> f32 {
        f32::from_bits(self.nodes[1 + k / 8][k % 8])
    }

    fn locate(&self, u: f32, w: f32, n: usize) -> usize {
        let (mut lo, mut hi) = (0, n);
        while hi - lo > 1 {
            let mid = (lo + hi) / 2;
            if u < self.edge(mid) * w {
                hi = mid;
            } else {
                lo = mid;
            }
        }
        lo
    }

    /// Ray in cube axes before planet rotation: eye in metres, width per metre,
    /// direction, exclusive far limit in metres. A stride doubles when the ray
    /// spans two nominal pitches. Read the low corner of each aligned block.
    /// Returns face + 1 (zero if missed), i and j at the hit level, material,
    /// distance bits, level, zero feedback and packed counts of shell/face
    /// tests and cell samples.
    pub fn walk(&self, r: [f32; 8]) -> [u32; 8] {
        let mut out = [0u32; 8];
        out[7] = 1 << 16;
        let [x, y, z, width, dx, dy, dz, far] = r;
        let eye = [x, y, z];
        let dir = [dx, dy, dz];
        let dd = dot(dir, dir);
        if dd == 0. || far <= 0. {
            return out;
        }
        // Parameter along the unnormalised ray. Factor the difference of
        // squared radii so the cell altitude survives at planetary scales.
        let centre = -dot(eye, dir) / dd;
        let p = std::array::from_fn(|k| eye[k] + centre * dir[k]);
        let impact = dot(p, p).sqrt();
        let [radius, highest, n, mut level, pitch, ..] = self.nodes[0];
        let radius = f32::from_bits(radius);
        let n = n as usize;
        let chord = |h: f32| ((radius - impact) + h) * ((radius + impact) + h) / dd;
        let shell = chord(f32::from_bits(highest));
        if shell < 0. {
            return out;
        }
        // Begin before the roundoff interval of the first cap. Otherwise a
        // uniform planet can start in the cell after a grazing crossing.
        let roundoff = 32. * f32::EPSILON * radius * radius;
        let mut t = (centre - (shell + roundoff / dd).sqrt()).max(0.);
        let last = centre + shell.sqrt();
        let limit = far / dd.sqrt();
        if t > last || t >= limit {
            return out;
        }
        let mut stride = 1;
        let mut widen = limit;
        if width > 0. {
            widen = 2. * f32::from_bits(pitch) / (width * dd.sqrt());
        }
        let a = projections(eye);
        let d = projections(dir);
        let mut face = 0;
        for k in 1..6 {
            if a[k] + t * d[k] >= a[face] + t * d[face] {
                face = k;
            }
        }
        // The interior of each face cone is convex. Within it, each angular
        // coordinate (a_u + t*d_u)/(a_w + t*d_w) moves monotonically.
        for _ in 0..6 {
            out[7] += 1 << 16;
            let edges = EDGES[face];
            let mut cell = [0, 1].map(|k| {
                let u = edges[k];
                self.locate(a[u] + t * d[u], a[face] + t * d[face], n)
            });
            let forward = [0, 1].map(|k| d[edges[k]] * a[face] > a[edges[k]] * d[face]);
            loop {
                // A stride may change even inside a cell. Each coarser block
                // contains the previous one, so re-aligning both indices suffices.
                while stride < n && t >= widen {
                    stride *= 2;
                    level -= 1;
                    widen *= 2.;
                }
                cell = cell.map(|v| v & !(stride - 1));
                let mut end = limit;
                let mut axis = 0;
                for k in 0..2 {
                    let slope = self.edge(cell[k] + usize::from(forward[k]) * stride);
                    let u = edges[k];
                    let rate = d[u] - slope * d[face];
                    if rate == 0. || (rate > 0.) != forward[k] {
                        continue;
                    }
                    let crossing = (slope * a[face] - a[u]) / rate;
                    if crossing < end {
                        end = crossing;
                        axis = k;
                    }
                }
                let coarsen = stride < n && widen < end;
                if coarsen {
                    end = widen;
                }
                // A rounded entry point can lie one cell before its boundary.
                // Skip that zero-length visit and step the index, never t + epsilon.
                if t < end {
                    let [i, j] = cell;
                    let word = self.words[(face * n + j) * n + i];
                    if out[7] & 65535 < 65535 {
                        out[7] += 1;
                    }
                    let h = height(word);
                    let q = chord(h);
                    let b = centre - end;
                    // The chord loses precision at planetary scale. Near
                    // an approaching wall, decide ownership at the wall
                    // itself. Equality belongs to the next angular cell.
                    let near_wall =
                        !coarsen && end < limit && b > 0. && (b * b - q).abs() * dd <= roundoff;
                    let clearance = if near_wall {
                        let slope = self.edge(cell[axis] + usize::from(forward[axis]) * stride);
                        wall(eye, dir, [face, edges[axis]], end, slope, radius, h)
                    } else {
                        None
                    };
                    let hit = if let Some(delta) = clearance {
                        // Rationalised root gives the distance back from the wall.
                        let q = delta / dd;
                        t.max(end - q / (b + (b * b + q).sqrt()))
                    } else if q >= 0. && t <= centre + q.sqrt() {
                        t.max(centre - q.sqrt())
                    } else {
                        end
                    };
                    if clearance.map_or(hit < end, |margin| margin > 0.) {
                        return [
                            face as u32 + 1,
                            (i / stride) as u32,
                            (j / stride) as u32,
                            if word & 1 == 0 { 1 } else { 255 },
                            (hit * dd.sqrt()).to_bits(),
                            level,
                            0,
                            out[7],
                        ];
                    }
                }
                if end >= limit || end > last {
                    return out;
                }
                t = t.max(end);
                if coarsen {
                    continue;
                }
                if cell[axis] == if forward[axis] { n - stride } else { 0 } {
                    face = edges[axis + if forward[axis] { 0 } else { 2 }];
                    break;
                }
                if forward[axis] {
                    cell[axis] += stride;
                } else {
                    cell[axis] -= stride;
                }
            }
        }
        out
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const NORMALS: [[f32; 3]; 6] = [
        [1., 0., 0.],
        [0., 1., 0.],
        [-1., 0., 0.],
        [0., -1., 0.],
        [0., 0., 1.],
        [0., 0., -1.],
    ];

    #[test]
    fn orbital_distance_and_limb() {
        let radius = 6_371_000.;
        let globe = Orbit::new(radius, 8, |_, _, _| 1);
        assert_eq!(globe.words().len(), 6 * 256 * 256);
        for (face, [x, y, z]) in NORMALS.into_iter().enumerate() {
            let r = radius + 400_000.;
            let ray = [x * r, y * r, z * r, 0., -2. * x, -2. * y, -2. * z, 401_000.];
            let hit = globe.walk(ray);
            assert_eq!(
                hit,
                [
                    face as u32 + 1,
                    128,
                    128,
                    255,
                    400_000f32.to_bits(),
                    8,
                    0,
                    2 << 16 | 1
                ]
            );
        }
        let mut ray = [radius, -2_000_000., 0., 0., 0., 1., 0., 3_000_000.];
        let hit = globe.walk(ray);
        assert_eq!(hit[0], 1);
        assert_eq!(f32::from_bits(hit[4]), 2_000_000.);
        ray[0] += 1.;
        let miss = globe.walk(ray);
        assert_eq!(miss[0], 0);
        assert_eq!(miss[7], 1 << 16);
    }

    #[test]
    fn walls_across_every_face_edge() {
        for (target, a) in NORMALS.into_iter().enumerate() {
            let globe = Orbit::new(90., 3, |face, _, _| {
                if face as usize == target {
                    55f32.to_bits()
                } else {
                    0
                }
            });
            for b in NORMALS {
                if dot(a, b) != 0. {
                    continue;
                }
                // The global shell starts on b. Only face a is raised.
                let [x, y, z] = std::array::from_fn(|k| 100. * a[k] + 120. * b[k]);
                let mut ray = [x, y, z, 0., -b[0], -b[1], -b[2], 100.];
                let hit = globe.walk(ray);
                assert_eq!(hit[0], target as u32 + 1);
                assert_eq!(f32::from_bits(hit[4]), 20.);
                assert_eq!(hit[7] >> 16, 3);
                ray[7] = 20.;
                assert_eq!(globe.walk(ray)[0], 0);
            }
        }
    }

    #[test]
    fn width_changes_stride_between_shell_entry_and_face_crossing() {
        let globe = Orbit::new(90., 3, |face, i, j| {
            if (face, i, j) == (0, 6, 4) {
                55f32.to_bits() | 1
            } else {
                0
            }
        });
        // Enter +Y at 15 m, double the pitch at 17.67 m, cross to +X at
        // 20 m. There the last pair of columns shares the sample at i=6.
        let cast = |width| globe.walk([100., 120., 0., width, 0., -2., 0., 100.]);
        let fine = cast(0.);
        assert_eq!(fine[..4], [1, 6, 4, 255]);
        assert_eq!(fine[5], 3);
        assert!((f32::from_bits(fine[4]) - 53.182).abs() < 0.001);
        assert_eq!(cast(2.), [1, 3, 2, 255, 20f32.to_bits(), 2, 0, 3 << 16 | 3]);
        assert_eq!(cast(8.)[0], 0);
    }

    #[test]
    fn widening_can_change_the_sample_inside_one_angular_cell() {
        let globe = Orbit::new(90., 3, |face, i, j| {
            if (face, i, j) == (0, 4, 4) {
                55f32.to_bits() | 1
            } else {
                0
            }
        });
        let cast = |width| globe.walk([200., 30., 0., width, -1., 0., 0., 150.]);
        assert_eq!(cast(0.)[..4], [1, 5, 4, 1]);
        let hit = cast(0.5);
        assert_eq!(hit[..4], [1, 2, 2, 255]);
        assert_eq!(hit[5], 2);
        assert!((f32::from_bits(hit[4]) - 90. * std::f32::consts::FRAC_PI_4).abs() < 0.001);
    }

    #[test]
    fn a_mountain_beyond_closest_approach() {
        let globe = Orbit::new(90., 3, |face, i, j| {
            if (face, i, j) == (0, 5, 4) {
                15f32.to_bits()
            } else {
                0
            }
        });
        let hit = globe.walk([100., -200., 0., 0., 0., 1., 0., 400.]);
        assert_eq!(hit[..4], [1, 5, 4, 1]);
        let wall = 200. + 100. * libm::tanf(std::f32::consts::PI / 16.);
        assert!((f32::from_bits(hit[4]) - wall).abs() < 0.0001);
    }
}
