//! A sphere of n x n cells on each face of a cube (equal angles, Ronchi and
//! others 1996), treated as a general mesh of polygons, so that no pole and no
//! edge of the cube needs its own code. Y is the axis, x = 0 degrees of
//! longitude, and east is towards -z there.
use rayon::prelude::*;
use std::collections::HashMap;
use std::f64::consts::{FRAC_PI_2, FRAC_PI_4};

pub type V3 = [f64; 3];

pub fn dot(a: V3, b: V3) -> f64 {
    a[0] * b[0] + a[1] * b[1] + a[2] * b[2]
}
pub fn cross(a: V3, b: V3) -> V3 {
    [
        a[1] * b[2] - a[2] * b[1],
        a[2] * b[0] - a[0] * b[2],
        a[0] * b[1] - a[1] * b[0],
    ]
}
fn sum(a: V3, b: V3, k: f64) -> V3 {
    [a[0] + k * b[0], a[1] + k * b[1], a[2] + k * b[2]]
}
fn unit(a: V3) -> V3 {
    let l = dot(a, a).sqrt();
    a.map(|x| x / l)
}
pub fn at(lat: f64, lon: f64) -> V3 {
    [lat.cos() * lon.cos(), lat.sin(), -lat.cos() * lon.sin()]
}

/// Direction of east at a longitude.
pub fn east(lon: f64) -> V3 {
    [-lon.sin(), 0., -lon.cos()]
}

pub struct Cell {
    pub up: V3,
    pub lat: f64,
    pub lon: f64,
    pub area: f64,
    /// Neighbours. The one across from side `s` is side `s ^ 1`.
    pub near: [usize; 4],
    /// The edge on each side, and +1 where its normal points out of this cell.
    pub edge: [(usize, f64); 4],
    /// Weights of the differences to the neighbours in the gradient, 1/m.
    /// Least squares, so exact for a field that varies linearly.
    pub slope: [V3; 4],
}

pub struct Edge {
    pub cells: [usize; 2],
    /// The cell behind each of the two, seen from the edge.
    pub behind: [usize; 2],
    /// Horizontal unit normal from the first cell to the second.
    pub normal: V3,
    pub length: f64,
    /// Between the centres of the two cells.
    pub gap: f64,
}

pub struct Grid {
    pub cells: Vec<Cell>,
    pub edges: Vec<Edge>,
    pub area: f64,
    /// Cells along a face.
    n: usize,
    /// For each square of the plain cube, the cells that reach into it.
    reach: Vec<Vec<u32>>,
    /// Square of how far a cell is felt, on the unit sphere.
    far2: f64,
}

/// How far a cell is felt by who asks between cells, against the widest gap.
const FELT: f64 = 1.5;
/// Outwards, right and up of each face.
const FACES: [[V3; 3]; 6] = [
    [[1., 0., 0.], [0., 0., -1.], [0., 1., 0.]],
    [[0., 0., -1.], [-1., 0., 0.], [0., 1., 0.]],
    [[-1., 0., 0.], [0., 0., 1.], [0., 1., 0.]],
    [[0., 0., 1.], [1., 0., 0.], [0., 1., 0.]],
    [[0., 1., 0.], [0., 0., -1.], [-1., 0., 0.]],
    [[0., -1., 0.], [0., 0., -1.], [1., 0., 0.]],
];

const SMOOTHING: usize = 5;

/// Horizontal vector from `a` to `b` along the ground, on the unit sphere.
fn towards(a: V3, b: V3) -> V3 {
    let flat = sum(b, a, -dot(a, b));
    let length = dot(cross(a, b), cross(a, b)).sqrt().atan2(dot(a, b));
    unit(flat).map(|x| x * length)
}

/// Square of the straight way between two places on the unit sphere.
fn apart2(a: V3, b: V3) -> f64 {
    2. - 2. * dot(a, b)
}

/// Solid angle of a triangle, Van Oosterom and Strackee 1983.
fn solid_angle(a: V3, b: V3, c: V3) -> f64 {
    2. * dot(a, cross(b, c))
        .abs()
        .atan2(1. + dot(a, b) + dot(b, c) + dot(c, a))
}

impl Grid {
    pub fn new(n: usize, radius: f64) -> Self {
        let angle = |i: f64| ((2. * i / n as f64 - 1.) * FRAC_PI_4).tan();
        let spot = |[out, right, top]: [V3; 3], i: f64, j: f64| {
            unit(sum(sum(out, right, angle(i)), top, angle(j)))
        };
        // Faces share the corners on their edges.
        let (mut corners, mut names) = (Vec::new(), HashMap::new());
        let mut corner = |p: V3| {
            *names
                .entry(p.map(|c| (c * 1e7).round() as i64))
                .or_insert_with(|| {
                    corners.push(p);
                    corners.len() - 1
                })
        };
        let mut quads = Vec::with_capacity(6 * n * n);
        for face in FACES {
            for j in 0..n {
                for i in 0..n {
                    let square = [(i, j), (i + 1, j), (i + 1, j + 1), (i, j + 1)];
                    quads.push(square.map(|(i, j)| corner(spot(face, i as f64, j as f64))));
                }
            }
        }
        // Corners of the sides west, east, south and north.
        const SIDES: [[usize; 2]; 4] = [[0, 3], [1, 2], [0, 1], [3, 2]];
        let mut owner: HashMap<[usize; 2], (usize, usize)> = HashMap::new();
        let mut near = vec![[0; 4]; quads.len()];
        let mut sides = vec![[(0, 0.); 4]; quads.len()];
        let mut pairs = Vec::new();
        for (c, quad) in quads.iter().enumerate() {
            for (s, ends) in SIDES.iter().enumerate() {
                let mut ends = ends.map(|e| quad[e]);
                ends.sort_unstable();
                let Some((other, t)) = owner.remove(&ends) else {
                    owner.insert(ends, (c, s));
                    continue;
                };
                near[c][s] = other;
                near[other][t] = c;
                sides[other][t] = (pairs.len(), 1.);
                sides[c][s] = (pairs.len(), -1.);
                pairs.push(([other, c], [t, s], ends));
            }
        }
        assert!(owner.is_empty(), "every side has two cells");
        // Lines of cells bend where faces meet, which makes a steady wind drift.
        // Moving each corner towards its neighbours a few times halves that,
        // and more rounds would shrink the smallest cell and the time step.
        for _ in 0..SMOOTHING {
            let mut around = vec![[0.; 3]; corners.len()];
            for &(_, _, [p, q]) in &pairs {
                around[p] = sum(around[p], corners[q], 1.);
                around[q] = sum(around[q], corners[p], 1.);
            }
            corners = corners
                .iter()
                .zip(around)
                .map(|(&p, a)| unit(sum(p, unit(a), 1.)))
                .collect();
        }
        let quads: Vec<[V3; 4]> = quads.into_iter().map(|q| q.map(|c| corners[c])).collect();
        let centre: Vec<V3> = quads
            .iter()
            .map(|q| unit(sum(sum(sum(q[0], q[1], 1.), q[2], 1.), q[3], 1.)))
            .collect();
        let cells: Vec<Cell> = quads
            .iter()
            .enumerate()
            .map(|(c, q)| {
                let up = centre[c];
                let east = unit(cross([0., 1., 0.], up));
                let north = cross(up, east);
                let to = near[c].map(|m| towards(up, centre[m]).map(|v| v * radius));
                let flat = to.map(|d| [dot(d, east), dot(d, north), 1. / dot(d, d)]);
                let total = |f: &dyn Fn(&V3) -> f64| flat.iter().map(f).sum::<f64>();
                let (a, b, d) = (
                    total(&|v| v[0] * v[0] * v[2]),
                    total(&|v| v[0] * v[1] * v[2]),
                    total(&|v| v[1] * v[1] * v[2]),
                );
                let slope = flat.map(|[e, n, w]| {
                    let (e, n) = (
                        (d * e - b * n) * w / (a * d - b * b),
                        (a * n - b * e) * w / (a * d - b * b),
                    );
                    sum(east.map(|v| v * e), north, n)
                });
                let area = (solid_angle(q[0], q[1], q[2]) + solid_angle(q[0], q[2], q[3]))
                    * radius
                    * radius;
                Cell {
                    up,
                    lat: up[1].asin(),
                    lon: (-up[2]).atan2(up[0]),
                    area,
                    near: near[c],
                    edge: sides[c],
                    slope,
                }
            })
            .collect();
        let edges: Vec<Edge> = pairs
            .into_iter()
            .map(|([a, b], [s, t], ends)| {
                let [p, q] = ends.map(|c| corners[c]);
                let across = unit(cross(p, q));
                let normal = if dot(across, centre[b]) > 0. {
                    across
                } else {
                    across.map(|x| -x)
                };
                let length = dot(towards(p, q), towards(p, q)).sqrt() * radius;
                let gap = dot(towards(centre[a], centre[b]), towards(centre[a], centre[b])).sqrt()
                    * radius;
                Edge {
                    cells: [a, b],
                    behind: [near[a][s ^ 1], near[b][t ^ 1]],
                    normal,
                    length,
                    gap,
                }
            })
            .collect();
        let area = cells.iter().map(|c: &Cell| c.area).sum();
        let gap = edges.iter().fold(0f64, |g, e| g.max(e.gap)) / radius;
        let far = FELT * gap;
        // From the middle of a square to its corner is less than its side.
        let near = far + FRAC_PI_2 / n as f64;
        let square = |s: usize| {
            let middle = spot(
                FACES[s / n / n],
                (s % n) as f64 + 0.5,
                (s / n % n) as f64 + 0.5,
            );
            let felt = |c: &u32| apart2(cells[*c as usize].up, middle) < near * near;
            (0..cells.len() as u32).filter(felt).collect()
        };
        let reach = (0..6 * n * n).into_par_iter().map(square).collect();
        Self {
            cells,
            edges,
            area,
            n,
            reach,
            far2: far * far,
        }
    }

    /// The cells around a place, given by its direction, and their shares in
    /// it. They fade in and out smoothly, whatever face they are on.
    pub fn around(&self, place: V3) -> impl Iterator<Item = (usize, f64)> {
        let off = |f: &[V3; 3]| dot(f[0], place);
        let face = (0..6).max_by(|&a, &b| off(&FACES[a]).total_cmp(&off(&FACES[b])));
        let face = face.expect("six faces");
        let [i, j] = [1, 2].map(|axis| {
            let angle = (dot(FACES[face][axis], place) / off(&FACES[face])).atan();
            let at = (angle / FRAC_PI_2 + 0.5) * self.n as f64;
            (at.max(0.) as usize).min(self.n - 1)
        });
        let felt = move |c: usize| {
            (1. - apart2(self.cells[c].up, place) / self.far2)
                .max(0.)
                .powi(3)
        };
        let cells = &self.reach[(face * self.n + j) * self.n + i];
        let all: f64 = cells.iter().map(|&c| felt(c as usize)).sum();
        cells
            .iter()
            .map(move |&c| (c as usize, felt(c as usize) / all))
            .filter(|c| c.1 > 0.)
    }

    /// Mean over the sphere.
    pub fn mean(&self, value: impl Fn(usize) -> f64) -> f64 {
        self.cells
            .iter()
            .enumerate()
            .map(|(i, c)| c.area * value(i))
            .sum::<f64>()
            / self.area
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A walk around the planet over edges and corners of the cube.
    #[test]
    fn a_field_between_cells_is_smooth_and_right() {
        let grid = Grid::new(24, 1.);
        let field = |up: V3| up[0] + 2. * up[1] * up[2];
        let read = |place: V3| {
            let around = grid.around(place);
            around
                .map(|(c, w)| w * field(grid.cells[c].up))
                .sum::<f64>()
        };
        for tilt in [0., 35.26f64.to_radians(), 0.5, 1.5] {
            let (mut before, mut slope) = (None, None);
            for i in 0..20_000 {
                let along = std::f64::consts::TAU * f64::from(i) / 2e4;
                let place = at(
                    (along.sin() * tilt.sin()).asin(),
                    (along.sin() * tilt.cos()).atan2(along.cos()),
                );
                let got = read(place);
                assert!((got - field(place)).abs() < 0.02);
                if let Some(before) = before {
                    let steep: f64 = (got - before) / 3.14e-4;
                    assert!(
                        slope.is_none_or(|s: f64| (s - steep).abs() < 0.05),
                        "a kink at {i}"
                    );
                    slope = Some(steep);
                }
                before = Some(got);
            }
        }
    }
}
