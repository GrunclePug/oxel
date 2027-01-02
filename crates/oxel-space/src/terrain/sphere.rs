//! A cube blown up to a sphere, with equal angles between grid lines. Level
//! `n` has 2^n cells along each edge of a face: 9.8 km at 10, 9.5 m at 20.
//! A cell is known by its true address `Id`, never by the window that asks.

pub const RADIUS: f64 = 6_371_000.;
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
pub fn add(a: V3, b: V3, k: f64) -> V3 {
    [a[0] + k * b[0], a[1] + k * b[1], a[2] + k * b[2]]
}
pub fn scale(a: V3, k: f64) -> V3 {
    a.map(|v| v * k)
}
pub fn unit(a: V3) -> V3 {
    scale(a, 1. / dot(a, a).sqrt())
}
/// Great-circle distance in metres, exact for near and far points.
pub fn arc(a: V3, b: V3) -> f64 {
    let c = add(a, b, -1.);
    2. * RADIUS * (0.5 * dot(c, c).sqrt()).min(1.).asin()
}

/// Outward normal, then the directions of growing `i` and `j`. All faces are
/// right-handed, so crossing an edge is a turn and never a mirror.
const FACES: [[V3; 3]; 6] = [
    [[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]],
    [[0., 1., 0.], [-1., 0., 0.], [0., 0., 1.]],
    [[-1., 0., 0.], [0., -1., 0.], [0., 0., 1.]],
    [[0., -1., 0.], [1., 0., 0.], [0., 0., 1.]],
    [[0., 0., 1.], [0., 1., 0.], [-1., 0., 0.]],
    [[0., 0., -1.], [0., 1., 0.], [1., 0., 0.]],
];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub struct Id {
    pub level: u8,
    pub face: u8,
    pub i: i32,
    pub j: i32,
}

/// Quarter turns that bring a direction of the window into the true face.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Turn(pub u8);
impl Turn {
    pub fn apply(self, [x, y]: [i32; 2]) -> [i32; 2] {
        match self.0 & 3 {
            0 => [x, y],
            1 => [-y, x],
            2 => [-x, -y],
            _ => [y, -x],
        }
    }
    pub fn spin(self, [x, y]: [f32; 2]) -> [f32; 2] {
        match self.0 & 3 {
            0 => [x, y],
            1 => [-y, x],
            2 => [-x, -y],
            _ => [y, -x],
        }
    }
    pub fn back(self) -> Self {
        Self((4 - (self.0 & 3)) & 3)
    }
}

/// Eight directions, counter-clockwise from +i. Odd ones are diagonal.
pub const DIRS: [[i32; 2]; 8] = [
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
    [-1, -1],
    [0, -1],
    [1, -1],
];
pub fn turn_dir(d: u8, t: Turn) -> u8 {
    if d < 8 { (d + 2 * t.0) & 7 } else { d }
}

pub struct Sphere {
    /// Cube axes in the planet's frame, where Z is the axis of rotation.
    turn: [V3; 3],
    /// For each face and edge (+i, +j, -i, -j): the next face and its turn.
    edges: [[(u8, Turn); 4]; 6],
}

pub const fn pitch(level: u8) -> f64 {
    RADIUS * std::f64::consts::FRAC_PI_2 / (1u64 << level) as f64
}

impl Sphere {
    pub fn new(turn: [V3; 3]) -> Self {
        let mut s = Self {
            turn,
            edges: [[(0, Turn(0)); 4]; 6],
        };
        for face in 0..6 {
            for (e, [x, y]) in [[1., 0.], [0., 1.], [-1., 0.], [0., -1.]]
                .into_iter()
                .enumerate()
            {
                // A point just outside the edge, off its middle.
                let (u, v) = (x * 1.001 - y * 0.5, y * 1.001 + x * 0.5);
                let p = cube(face, u, v);
                let next = (0..6)
                    .max_by(|&a, &b| dot(FACES[a][0], p).total_cmp(&dot(FACES[b][0], p)))
                    .expect("a cube has six faces");
                let q = [dot(p, FACES[next][1]), dot(p, FACES[next][2])]
                    .map(|w| w / dot(p, FACES[next][0]));
                let local = [u - 2. * x, v - 2. * y];
                let turn = (0..4)
                    .map(Turn)
                    .find(|t| {
                        let [a, b] = t.apply([1, 0]);
                        let [c, d] = t.apply([0, 1]);
                        let r = [
                            local[0] * a as f64 + local[1] * c as f64,
                            local[0] * b as f64 + local[1] * d as f64,
                        ];
                        (r[0] - q[0]).abs() < 0.2 && (r[1] - q[1]).abs() < 0.2
                    })
                    .expect("faces of a cube meet by a quarter turn");
                s.edges[face][e] = (next as u8, turn);
            }
        }
        s
    }

    /// Its cube in the planet's frame, as given to [`Self::new`].
    pub fn axes(&self) -> [V3; 3] {
        self.turn
    }

    /// The true cell behind address `(i, j)` that may lie outside its face,
    /// and the turn from this face's directions to the true face's. There is
    /// nothing behind a corner, where only three faces meet.
    pub fn resolve(&self, id: Id) -> Option<(Id, Turn)> {
        let n = 1i32 << id.level;
        let out = [
            (id.i >= n) as i32 - (id.i < 0) as i32,
            (id.j >= n) as i32 - (id.j < 0) as i32,
        ];
        let edge = match out {
            [0, 0] => return Some((id, Turn(0))),
            [1, 0] => 0,
            [0, 1] => 1,
            [-1, 0] => 2,
            [0, -1] => 3,
            _ => return None,
        };
        let (face, turn) = self.edges[id.face as usize][edge];
        // Doubled coordinates about the middle of the next face.
        let local = [
            2 * id.i + 1 - n - 2 * n * out[0],
            2 * id.j + 1 - n - 2 * n * out[1],
        ];
        let [x, y] = turn.apply(local);
        Some((
            Id {
                level: id.level,
                face,
                i: (x + n - 1) / 2,
                j: (y + n - 1) / 2,
            },
            turn,
        ))
    }

    pub fn neighbour(&self, id: Id, d: usize) -> Option<Id> {
        self.resolve(Id {
            i: id.i + DIRS[d][0],
            j: id.j + DIRS[d][1],
            ..id
        })
        .map(|r| r.0)
    }

    /// Unit vector from the planet's centre at fractional cell coordinates.
    pub fn at(&self, level: u8, face: u8, x: f64, y: f64) -> V3 {
        let k = std::f64::consts::FRAC_PI_4;
        let n = (1u64 << level) as f64;
        let p = unit(cube(
            face as usize,
            tan(k * (2. * x / n - 1.)),
            tan(k * (2. * y / n - 1.)),
        ));
        self.turned(p)
    }
    /// The same place, and the steps of one cell along i and along j in m.
    pub fn frame(&self, level: u8, face: u8, x: f64, y: f64) -> (V3, [V3; 2]) {
        let k = std::f64::consts::FRAC_PI_4;
        let n = (1u64 << level) as f64;
        let t = [x, y].map(|v| tan(k * (2. * v / n - 1.)));
        let c = cube(face as usize, t[0], t[1]);
        let l = 1. / dot(c, c).sqrt();
        let p = scale(c, l);
        let e = [0, 1].map(|a| {
            let f = FACES[face as usize][1 + a];
            let step = RADIUS * l * (1. + t[a] * t[a]) * 2. * k / n;
            self.turned(scale(add(f, p, -dot(p, f)), step))
        });
        (self.turned(p), e)
    }
    pub fn turned(&self, p: V3) -> V3 {
        add(
            add(scale(self.turn[0], p[0]), self.turn[1], p[1]),
            self.turn[2],
            p[2],
        )
    }
    pub fn centre(&self, id: Id) -> V3 {
        self.at(id.level, id.face, id.i as f64 + 0.5, id.j as f64 + 0.5)
    }

    /// Fractional cell coordinates of a direction.
    pub fn locate(&self, p: V3, level: u8) -> (u8, f64, f64) {
        let c = [
            dot(p, self.turn[0]),
            dot(p, self.turn[1]),
            dot(p, self.turn[2]),
        ];
        let f = (0..6)
            .max_by(|&a, &b| dot(FACES[a][0], c).total_cmp(&dot(FACES[b][0], c)))
            .expect("a cube has six faces");
        let w = dot(c, FACES[f][0]);
        let n = (1u64 << level) as f64;
        let g = |k: usize| {
            ((dot(c, FACES[f][k]) / w).atan() / std::f64::consts::FRAC_PI_4 + 1.) * 0.5 * n
        };
        (f as u8, g(1), g(2))
    }
    pub fn cell(&self, p: V3, level: u8) -> Id {
        let (face, x, y) = self.locate(p, level);
        let top = (1 << level) - 1;
        Id {
            level,
            face,
            i: (x as i32).clamp(0, top),
            j: (y as i32).clamp(0, top),
        }
    }
}

/// Unit vector in the cube's frame from the tangents of the two angles.
pub fn from_tangents(face: u8, u: f64, v: f64) -> V3 {
    unit(cube(face as usize, u, v))
}

fn cube(face: usize, u: f64, v: f64) -> V3 {
    add(add(FACES[face][0], FACES[face][1], u), FACES[face][2], v)
}

/// tan on [-pi/4 - e, pi/4 + e] from plain arithmetic, so that every machine
/// gives the same bits. Continued fraction, error below 1e-15.
fn tan(x: f64) -> f64 {
    let q = x * x;
    let mut d = 21.;
    for k in [19., 17., 15., 13., 11., 9., 7., 5., 3., 1.] {
        d = k - q / d;
    }
    x / d
}

/// Lengths in a face are not square. The metric at the middle of row and
/// column: squares of a step along i, along j, and their product, in cells.
pub struct Metric {
    pub t: Vec<f64>,
}
impl Metric {
    /// Tangents for the columns (or rows) `from..from + len` of a level.
    pub fn new(level: u8, from: i32, len: usize) -> Self {
        let n = (1u64 << level) as f64;
        Self {
            t: (0..len)
                .map(|k| {
                    tan(std::f64::consts::FRAC_PI_4
                        * (2. * (from as f64 + k as f64 + 0.5) / n - 1.))
                })
                .collect(),
        }
    }
    pub fn at(x: &Self, i: usize, y: &Self, j: usize) -> [f64; 3] {
        Self::of(x.t[i], y.t[j])
    }
    /// The same for one cell alone.
    pub fn cell(level: u8, i: i32, j: i32) -> [f64; 3] {
        let n = (1u64 << level) as f64;
        let t = |k: i32| tan(std::f64::consts::FRAC_PI_4 * (2. * (f64::from(k) + 0.5) / n - 1.));
        Self::of(t(i), t(j))
    }
    fn of(a: f64, b: f64) -> [f64; 3] {
        let (p, q) = (1. + a * a, 1. + b * b);
        let d = p + b * b;
        let k = p * q / (d * d);
        [k * p, k * q, -2. * k * a * b]
    }
}
impl Metric {
    /// Share of a cell in the square of the pitch.
    pub fn area(level: u8, id: Id) -> f64 {
        let n = (1u64 << level) as f64;
        let t = |k: i32| tan(std::f64::consts::FRAC_PI_4 * (2. * (k as f64 + 0.5) / n - 1.));
        square(t(id.i), t(id.j))
    }
    /// The same from the tangents of a whole face.
    pub fn share(&self, i: usize, j: usize) -> f64 {
        square(self.t[i], self.t[j])
    }
}
fn square(a: f64, b: f64) -> f64 {
    let d = 1. + a * a + b * b;
    (1. + a * a) * (1. + b * b) / (d * d.sqrt())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn neighbours_across_edges_are_mutual_and_close() {
        let s = Sphere::new([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
        let level = 5;
        let n = 1 << level;
        for face in 0..6 {
            for i in 0..n {
                for j in 0..n {
                    let id = Id { level, face, i, j };
                    for d in 0..8 {
                        let Some(m) = s.neighbour(id, d) else {
                            continue;
                        };
                        assert!(
                            arc(s.centre(id), s.centre(m)) < 1.6 * pitch(level),
                            "{id:?} {d}"
                        );
                        assert!((0..8).any(|e| s.neighbour(m, e) == Some(id)));
                        let (_, t) = s
                            .resolve(Id {
                                i: i + DIRS[d][0],
                                j: j + DIRS[d][1],
                                ..id
                            })
                            .unwrap();
                        let back = turn_dir(((d + 4) & 7) as u8, t);
                        assert_eq!(s.neighbour(m, back as usize), Some(id), "{id:?} {d} {t:?}");
                    }
                }
            }
        }
    }

    #[test]
    fn a_direction_finds_its_cell_again() {
        let s = Sphere::new([[0., 1., 0.], [0., 0., 1.], [1., 0., 0.]]);
        for k in 0..5000 {
            let id = Id {
                level: 24,
                face: (k % 6) as u8,
                i: (k * 7_919_113) & ((1 << 24) - 1),
                j: (k * 104_729) & ((1 << 24) - 1),
            };
            assert_eq!(s.cell(s.centre(id), 24), id);
        }
    }

    #[test]
    fn the_frame_steps_to_the_next_cell() {
        let s = Sphere::new([[0., 1., 0.], [0., 0., 1.], [1., 0., 0.]]);
        for (x, y) in [(3.2, 1000.), (700., 512.5)] {
            let (p, e) = s.frame(10, 4, x, y);
            for (e, q) in e
                .iter()
                .zip([s.at(10, 4, x + 0.01, y), s.at(10, 4, x, y + 0.01)])
            {
                let real = scale(add(q, p, -1.), RADIUS * 100.);
                let off = add(real, *e, -1.);
                assert!(dot(off, off).sqrt() < 1e-3 * pitch(10), "{real:?} {e:?}");
            }
        }
    }

    #[test]
    fn the_metric_measures_real_distances() {
        let s = Sphere::new([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
        for (i, j) in [(512, 512), (3, 1000), (1000, 1010), (700, 100)] {
            let m = Metric::at(&Metric::new(10, i, 1), 0, &Metric::new(10, j, 1), 0);
            for d in [[1., 0.], [0., 1.], [0.7, 0.7], [0.7, -0.7]] {
                let a = s.at(
                    10,
                    0,
                    i as f64 + 0.5 - 0.5 * d[0],
                    j as f64 + 0.5 - 0.5 * d[1],
                );
                let b = s.at(
                    10,
                    0,
                    i as f64 + 0.5 + 0.5 * d[0],
                    j as f64 + 0.5 + 0.5 * d[1],
                );
                let l = (m[0] * d[0] * d[0] + m[1] * d[1] * d[1] + m[2] * d[0] * d[1]).sqrt()
                    * pitch(10);
                assert!(
                    (l / arc(a, b) - 1.).abs() < 1e-4,
                    "{i} {j} {d:?}: {l} {}",
                    arc(a, b)
                );
            }
        }
    }
}
