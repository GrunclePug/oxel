//! Bodies of a cluster, and the algebra of twists about one fixed point.
use glam::{DMat3 as M3, DQuat as Q, DVec3 as V};

/// Linear, then angular.
pub type Six = [f64; 6];
pub type Mat6 = [[f64; 6]; 6];

pub fn six(a: V, b: V) -> Six {
    [a.x, a.y, a.z, b.x, b.y, b.z]
}
pub fn first(a: &Six) -> V {
    V::new(a[0], a[1], a[2])
}
pub fn last(a: &Six) -> V {
    V::new(a[3], a[4], a[5])
}
pub fn times(m: &Mat6, v: &Six) -> Six {
    std::array::from_fn(|r| (0..6).map(|s| m[r][s] * v[s]).sum())
}
pub fn product(a: &Mat6, b: &Mat6) -> Mat6 {
    let mut out = [[0.; 6]; 6];
    for (line, row) in out.iter_mut().zip(a) {
        for (x, other) in row.iter().zip(b) {
            for s in 0..6 {
                line[s] += x * other[s];
            }
        }
    }
    out
}
pub fn cross_matrix(a: V) -> M3 {
    M3::from_cols(
        V::new(0., a.z, -a.y),
        V::new(-a.z, 0., a.x),
        V::new(a.y, -a.x, 0.),
    )
}
/// A force and a moment at `at`, as seen from the fixed point.
pub fn moved(force: &Six, at: V) -> Six {
    six(first(force), at.cross(first(force)) + last(force))
}
/// Speed of a point at `at` of something that moves with `twist`.
pub fn speed_at(twist: &Six, at: V) -> V {
    first(twist) + last(twist).cross(at)
}
/// A matrix from twist to force at `place`, as seen from the fixed point.
pub fn carried(k: &Mat6, place: V) -> Mat6 {
    // Rows of the map from the twist at the fixed point to that at `place`.
    let c = cross_matrix(place) * -1.;
    let map: Mat6 = std::array::from_fn(|r| {
        std::array::from_fn(|s| {
            if r < 3 && s >= 3 {
                c.col(s - 3)[r]
            } else {
                f64::from(u8::from(r == s))
            }
        })
    });
    let half = product(k, &map);
    std::array::from_fn(|r| {
        std::array::from_fn(|s| (0..6).map(|k| map[k][r] * half[k][s]).sum::<f64>())
    })
}
/// The same matrix for axes that are turned with a body.
pub fn turned(k: &Mat6, by: Q) -> Mat6 {
    let r = M3::from_quat(by);
    let block = |a: usize, b: usize| {
        let own = M3::from_cols_array_2d(&std::array::from_fn(|s| {
            std::array::from_fn(|r| k[3 * a + r][3 * b + s])
        }));
        r * own * r.transpose()
    };
    let all = [[block(0, 0), block(0, 1)], [block(1, 0), block(1, 1)]];
    std::array::from_fn(|r| std::array::from_fn(|s| all[r / 3][s / 3].col(s % 3)[r % 3]))
}
/// Inverse with the largest pivot of each column. Metres and radians differ,
/// so each row is weighed by its own largest entry.
pub fn inverse(k: &Mat6) -> Mat6 {
    let mut a = *k;
    let mut out = [[0.; 6]; 6];
    for r in 0..6 {
        let w = 1. / a[r].iter().fold(0f64, |m, x| m.max(x.abs()));
        a[r].iter_mut().for_each(|x| *x *= w);
        out[r][r] = w;
    }
    for c in 0..6 {
        let mut p = c;
        for r in c + 1..6 {
            if a[r][c].abs() > a[p][c].abs() {
                p = r;
            }
        }
        a.swap(c, p);
        out.swap(c, p);
        let w = 1. / a[c][c];
        a[c].iter_mut().for_each(|x| *x *= w);
        out[c].iter_mut().for_each(|x| *x *= w);
        let (row, own) = (a[c], out[c]);
        for r in (0..6).filter(|r| *r != c) {
            let f = a[r][c];
            if f != 0. {
                for s in 0..6 {
                    a[r][s] -= f * row[s];
                    out[r][s] -= f * own[s];
                }
            }
        }
    }
    out
}

/// What answers a push.
#[expect(
    clippy::large_enum_variant,
    reason = "a cluster has a dozen bodies at most"
)]
#[derive(Clone, Copy, Debug)]
pub enum Mass {
    /// Mass, and moments of inertia about the body's own three axes.
    Own(f64, V),
    /// A body that another engine moves: impulse per change of twist, about its
    /// centre, in the axes of the cluster.
    Guest(Mat6),
    /// It moves as told, whatever pushes it.
    Told,
}

/// One body. Momentum is the state, about the fixed point of the cluster, so
/// that what one side loses the other gets to the last bit.
#[derive(Clone, Copy, Debug)]
pub struct Part {
    /// Centre of mass.
    pub at: V,
    pub turn: Q,
    pub mass: Mass,
    /// Of a body that moves as told: its twist, about the same point.
    pub momentum: Six,
    /// Force and moment from outside about its centre, gravity aside, N and N m.
    pub force: Six,
    /// Impulse of all links since somebody took it, about its centre, N s and N m s.
    pub got: Six,
    /// Not there at the moment.
    pub off: bool,
}
impl Part {
    pub fn new(at: V, turn: Q, mass: Mass) -> Self {
        let nothing = [0.; 6];
        Self {
            at,
            turn,
            mass,
            momentum: nothing,
            force: nothing,
            got: nothing,
            off: false,
        }
    }
    /// Never moves.
    pub fn fixed() -> Self {
        Self::new(V::ZERO, Q::IDENTITY, Mass::Told)
    }
    pub fn is_told(&self) -> bool {
        matches!(self.mass, Mass::Told)
    }
    fn inertia(&self, own: V) -> M3 {
        let r = M3::from_quat(self.turn);
        r * M3::from_diagonal(own) * r.transpose()
    }
    /// Mass seen from the fixed point.
    pub(crate) fn matrix(&self) -> Mat6 {
        match self.mass {
            Mass::Own(mass, own) => {
                let c = cross_matrix(self.at);
                let (b, i) = (c * mass, self.inertia(own) - c * c * mass);
                let mut out = [[0.; 6]; 6];
                for r in 0..3 {
                    out[r][r] = mass;
                    for s in 0..3 {
                        out[r + 3][s] = b.col(s)[r];
                        out[r][s + 3] = -b.col(s)[r];
                        out[r + 3][s + 3] = i.col(s)[r];
                    }
                }
                out
            }
            Mass::Guest(own) => carried(&own, self.at),
            Mass::Told => [[0.; 6]; 6],
        }
    }
    /// Velocity at the fixed point and spin.
    pub fn twist(&self) -> Six {
        match self.mass {
            Mass::Own(mass, own) => {
                let v = first(&self.momentum) / mass;
                let l = last(&self.momentum) - self.at.cross(first(&self.momentum));
                let r = M3::from_quat(self.turn);
                let w = r * ((r.transpose() * l) / own);
                six(v + self.at.cross(w), w)
            }
            Mass::Guest(_) => times(&inverse(&self.matrix()), &self.momentum),
            Mass::Told => self.momentum,
        }
    }
    pub fn speed(&self) -> V {
        match self.mass {
            Mass::Own(mass, _) => first(&self.momentum) / mass,
            _ => speed_at(&self.twist(), self.at),
        }
    }
    pub fn spin(&self) -> V {
        last(&self.twist())
    }
    /// Give it this speed of its centre and this spin.
    pub fn set(&mut self, speed: V, spin: V) {
        let twist = six(speed + self.at.cross(spin), spin);
        self.momentum = if self.is_told() {
            twist
        } else {
            times(&self.matrix(), &twist)
        };
    }
    /// Energy of motion.
    pub fn energy(&self) -> f64 {
        if self.is_told() {
            return 0.;
        }
        0.5 * self
            .twist()
            .iter()
            .zip(&self.momentum)
            .map(|(a, b)| a * b)
            .sum::<f64>()
    }
    pub(crate) fn weight(&self) -> f64 {
        match self.mass {
            Mass::Own(mass, _) => mass,
            // Its own engine pulls it down.
            _ => 0.,
        }
    }
    /// From the body's axes to those of the cluster.
    pub fn place(&self, own: V) -> V {
        self.at + self.turn * own
    }
    /// And back.
    pub fn own(&self, at: V) -> V {
        self.turn.conjugate() * (at - self.at)
    }
    /// Move on for a step beside `lead`, which stands where it was and has not
    /// moved yet. What turns with it keeps its place on it to the last bit. If
    /// each went along its own tangent, they would drift apart.
    pub(crate) fn drift(&mut self, lead: &Lead, h: f64) {
        let twist = self.twist();
        let (v, w) = (speed_at(&twist, self.at), last(&twist));
        let past = v - speed_at(&lead.twist, self.at);
        let round = lead.round * (self.at - lead.at + h * past);
        // The lead's own middle goes straight.
        self.at = lead.at + h * lead.speed + round;
        let more = Q::from_scaled_axis((w - last(&lead.twist)) * h);
        self.turn = (lead.round * more * self.turn).normalize();
        // The twist of a told body belongs to its centre, not to the fixed point.
        if self.is_told() {
            self.momentum = six(v + self.at.cross(w), w);
        }
    }
}
/// The body whose motion the others share, for one step.
pub(crate) struct Lead {
    at: V,
    twist: Six,
    speed: V,
    round: Q,
}
impl Lead {
    pub fn new(part: &Part, h: f64) -> Self {
        let twist = part.twist();
        Self {
            at: part.at,
            twist,
            speed: speed_at(&twist, part.at),
            round: Q::from_scaled_axis(last(&twist) * h),
        }
    }
}
impl Part {
    /// How hard it is to move.
    pub(crate) fn heavy(&self) -> f64 {
        match self.mass {
            Mass::Own(mass, _) => mass,
            Mass::Guest(own) => own[0][0].min(own[1][1]).min(own[2][2]),
            Mass::Told => f64::INFINITY,
        }
    }
}

/// Equations of several bodies, six to each. Only blocks that are there cost time.
#[derive(Clone, Default)]
pub(crate) struct Blocks {
    n: usize,
    a: Vec<Mat6>,
    full: Vec<bool>,
}
impl Blocks {
    pub fn clear(&mut self, n: usize) {
        self.n = n;
        self.a.resize(n * n, [[0.; 6]; 6]);
        self.full.clear();
        self.full.resize(n * n, false);
    }
    /// The same as another one. Most blocks are empty and need no copy.
    pub fn copy(&mut self, from: &Self) {
        self.clear(from.n);
        for (at, _) in from.full.iter().enumerate().filter(|(_, full)| **full) {
            (self.a[at], self.full[at]) = (from.a[at], true);
        }
    }
    pub fn add(&mut self, r: usize, s: usize, k: &Mat6, by: f64) {
        let at = r * self.n + s;
        if !std::mem::replace(&mut self.full[at], true) {
            self.a[at] = k.map(|row| row.map(|x| x * by));
            return;
        }
        for (row, other) in self.a[at].iter_mut().zip(k) {
            for (x, y) in row.iter_mut().zip(other) {
                *x += y * by;
            }
        }
    }
    /// How much the balance changes along `way`, seen along it.
    pub fn bend(&self, way: &[Six]) -> f64 {
        let mut sum = 0.;
        for r in 0..self.n {
            for s in 0..self.n {
                if self.full[r * self.n + s] {
                    let x = times(&self.a[r * self.n + s], &way[s]);
                    sum += (0..6).map(|i| way[r][i] * x[i]).sum::<f64>();
                }
            }
        }
        sum
    }
    /// Elimination in the order of the blocks. Leaves the answer in `b` and
    /// nothing useful in the blocks.
    pub fn solve(&mut self, b: &mut [Six]) {
        let n = self.n;
        for k in 0..n {
            let own = inverse(&self.a[k * n + k]);
            for r in k + 1..n {
                if !self.full[r * n + k] {
                    continue;
                }
                let part = product(&self.a[r * n + k], &own);
                for s in k + 1..n {
                    if self.full[k * n + s] {
                        let less = product(&part, &self.a[k * n + s]);
                        self.add(r, s, &less, -1.);
                    }
                }
                let less = times(&part, &b[k]);
                (0..6).for_each(|i| b[r][i] -= less[i]);
            }
            self.a[k * n + k] = own;
        }
        for k in (0..n).rev() {
            let mut rest = b[k];
            for s in k + 1..n {
                if self.full[k * n + s] {
                    let less = times(&self.a[k * n + s], &b[s]);
                    (0..6).for_each(|i| rest[i] -= less[i]);
                }
            }
            b[k] = times(&self.a[k * n + k], &rest);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Numbers without a pattern, the same each time.
    fn odd(seed: u32) -> f64 {
        (f64::from(seed) * 12.9898).sin() * 43_758.545 % 1.
    }

    #[test]
    fn blocks_solve_a_system_with_holes() {
        let n = 5;
        let mut blocks = Blocks::default();
        blocks.clear(n);
        let block = |seed: u32, diagonal: f64| -> Mat6 {
            std::array::from_fn(|r| {
                std::array::from_fn(|s| {
                    odd(seed + 6 * r as u32 + s as u32) + if r == s { diagonal } else { 0. }
                })
            })
        };
        for r in 0..n {
            blocks.add(r, r, &block(100 * r as u32, 30.), 1.);
            // A star: everybody knows only the last one.
            if r + 1 < n {
                blocks.add(r, n - 1, &block(1000 + 50 * r as u32, 0.), 1.);
                blocks.add(n - 1, r, &block(2000 + 50 * r as u32, 0.), 1.);
            }
        }
        let want: Vec<Six> = (0..n)
            .map(|r| std::array::from_fn(|i| odd(3000 + (6 * r + i) as u32)))
            .collect();
        let mut b: Vec<Six> = (0..n)
            .map(|r| {
                std::array::from_fn(|i| {
                    (0..n)
                        .filter(|s| blocks.full[r * n + s])
                        .map(|s| times(&blocks.a[r * n + s], &want[s])[i])
                        .sum()
                })
            })
            .collect();
        blocks.solve(&mut b);
        for (x, y) in b.iter().flatten().zip(want.iter().flatten()) {
            assert!((x - y).abs() < 1e-12, "{x} instead of {y}");
        }
    }

    #[test]
    fn a_guest_moves_like_a_body_of_our_own() {
        let (at, turn) = (V::new(0.2, -0.1, 0.3), Q::from_rotation_z(0.7));
        let inertia = V::new(0.02, 0.01, 0.03);
        let mut own = Part::new(at, turn, Mass::Own(2., inertia));
        let r = M3::from_quat(turn);
        let i = r * M3::from_diagonal(inertia) * r.transpose();
        let mut mass = [[0.; 6]; 6];
        for r in 0..3 {
            mass[r][r] = 2.;
            for s in 0..3 {
                mass[r + 3][s + 3] = i.col(s)[r];
            }
        }
        let mut guest = Part::new(at, turn, Mass::Guest(mass));
        let (v, w) = (V::new(1., 2., -3.), V::new(4., -5., 6.));
        own.set(v, w);
        guest.set(v, w);
        for (a, b) in own.momentum.iter().zip(&guest.momentum) {
            assert!((a - b).abs() < 1e-12, "{a} and {b}");
        }
        assert!((guest.speed() - v).length() < 1e-12 && (guest.spin() - w).length() < 1e-12);
        assert!((own.speed() - v).length() < 1e-12 && (own.spin() - w).length() < 1e-12);
    }
}
