//! The stem as a chain of stiff segments with springs between them. The same
//! chain goes into the physics engine, with fewer segments.
use crate::{math::*, species::Tree};

/// Segments that are enough to be exact.
const FINE: usize = 40;

#[derive(Clone, Debug)]
pub struct Chain {
    /// Heights of the joints and of the top, m.
    pub joints: Vec<f64>,
    /// Mass of each segment with its share of the crown, and of the crown alone.
    pub mass: Vec<f64>,
    pub crown: Vec<f64>,
    /// Centre of each segment above its lower end, m, and its inertia about
    /// that, across and along the stem, kg m².
    pub centre: Vec<f64>,
    pub inertia: Vec<[f64; 2]>,
    /// Spring below each segment, N m/rad. The first is the ground.
    pub spring: Vec<f64>,
}
impl Chain {
    /// Segments of one length.
    pub fn new(tree: &Tree, n: usize, ground: f64) -> Self {
        let joints = (0..=n).map(|i| tree.height * i as f64 / n as f64);
        Self::of(tree, joints.collect(), ground)
    }
    /// The few segments that move in the game. They are short near the ground,
    /// where a truck hits and most stems break. The lowest one is the stump.
    pub fn few(tree: &Tree, ground: f64) -> Self {
        let stump = 0.3f64.min(0.1 * tree.height);
        let shares = [0., 0.05, 0.15, 0.3, 0.5, 0.73, 1.];
        let joints = shares.map(|s| stump + (tree.height - stump) * s);
        Self::of(tree, [0.].into_iter().chain(joints).collect(), ground)
    }
    /// Segments for a stem that is hit at a height. A hit is over before the
    /// whole stem moves, so there is a joint where it hits, and from there on they
    /// begin as long as the stem is thick and grow towards the top. With this
    /// many the energy that breaks a stem depends no more on their number.
    pub fn struck(tree: &Tree, ground: f64, height: f64) -> Self {
        const ABOVE: usize = 8;
        // To a tenth of a metre, so that a body that comes a hair higher after ticks of
        // another length mostly meets the same trunk.
        let hit = (0.1 * (10. * height).round()).clamp(0.1, 0.3 * tree.height);
        let (rest, first) = (tree.height - hit, tree.dbh.min(0.05 * tree.height));
        let sum = |grows: f64| (0..ABOVE).fold(0., |sum, _| sum * grows + 1.) * first;
        let (mut low, mut high) = (1., 10.);
        for _ in 0..50 {
            let mid = 0.5 * (low + high);
            if sum(mid) < rest {
                low = mid
            } else {
                high = mid
            }
        }
        let mut joints = vec![0., 0.3f64.min(0.5 * hit), hit];
        let mut long = first;
        for _ in 1..ABOVE {
            joints.push(joints[joints.len() - 1] + long);
            long *= low;
        }
        joints.push(tree.height);
        Self::of(tree, joints, ground)
    }
    pub fn of(tree: &Tree, joints: Vec<f64>, ground: f64) -> Self {
        let n = joints.len() - 1;
        let fork = tree.height - tree.crown_length();
        let limbs = tree.limbs();
        // One hinge takes the energy that its stretch of stem stores under the
        // moment of a sway, which falls with the square of the distance to
        // the top. So eight segments sway like forty.
        let moment = |z: f64| ((tree.height - z) / tree.height).powi(2);
        let bends = |low: f64, high: f64, hinge: f64| -> f64 {
            let n = 40;
            let dz = (high - low) / n as f64;
            (0..n)
                .map(|i| low + (i as f64 + 0.5) * dz)
                .map(|z| {
                    // Limbs side by side share the wood: their sections add
                    // up, but a section split in `n` is `n` times less stiff.
                    let split = if z > fork { limbs } else { 1. };
                    (moment(z) / moment(hinge)).powi(2) * dz * split
                        / (tree.kind.stiffness * PI / 64. * tree.diameter(z).powi(4))
                })
                .sum()
        };
        let spring = (0..n)
            .map(|i| {
                if i == 0 {
                    return ground;
                }
                let at = joints[i];
                let low = if i == 1 {
                    0.
                } else {
                    0.5 * (joints[i - 1] + at)
                };
                let high = if i + 1 == n {
                    tree.height
                } else {
                    0.5 * (at + joints[i + 1])
                };
                1. / bends(low, high, at)
            })
            .collect();
        let mut chain = Self::with(tree, joints, spring);
        if n < FINE {
            // A few stiff segments sway slower than the stem. Harder springs
            // give back its period. On rigid ground, so that they stay the
            // same whatever holds the tree.
            chain.spring[0] = 1e15;
            let want = Chain::new(tree, FINE, 1e15).period(G);
            let soft = chain.spring.clone();
            let mut harden = |by: f64| {
                let springs = chain.spring[1..].iter_mut().zip(&soft[1..]);
                springs.for_each(|(k, soft)| *k = by * soft);
                chain.period(G)
            };
            // Halving finds it also where a crown is close to bending over under
            // its own weight.
            let (mut low, mut high) = (0.25, 16.);
            for _ in 0..20 {
                let mid = f64::sqrt(low * high);
                if harden(mid) > want {
                    low = mid
                } else {
                    high = mid
                }
            }
            harden(high);
            chain.spring[0] = ground;
        }
        chain
    }
    /// Any stretch of a stem with springs that are known.
    pub fn with(tree: &Tree, joints: Vec<f64>, spring: Vec<f64>) -> Self {
        let mut chain = Self {
            mass: vec![],
            crown: vec![],
            centre: vec![],
            inertia: vec![],
            spring,
            joints,
        };
        for w in chain.joints.windows(2) {
            let (mass, crown, centre, inertia) = part(tree, w[0], w[1]);
            chain.mass.push(mass);
            chain.crown.push(crown);
            chain.centre.push(centre);
            chain.inertia.push(inertia);
        }
        chain
    }
    /// Period of the slowest sway, s, under a gravity.
    pub fn period(&self, gravity: f64) -> f64 {
        self.slowest(gravity).0
    }
    /// The same with its shape: the turn of every spring, the largest is 1.
    pub fn slowest(&self, gravity: f64) -> (f64, Vec<f64>) {
        let n = self.mass.len();
        let long = |i: usize| self.joints[i + 1] - self.joints[i];
        // Centre of a segment above a joint.
        let at = |s: usize, i: usize| self.joints[s] + self.centre[s] - self.joints[i];
        let (mut m, mut k) = (vec![vec![0.; n]; n], vec![vec![0.; n]; n]);
        for i in 0..n {
            for j in 0..n {
                let top = i.max(j);
                for s in top..n {
                    m[i][j] += self.mass[s] * at(s, i) * at(s, j) + self.inertia[s][0];
                    // A segment that leans lowers what stands on it.
                    let above: f64 = self.mass[s + 1..].iter().sum();
                    k[i][j] -= gravity * (above * long(s) + self.mass[s] * self.centre[s]);
                }
            }
            k[i][i] += self.spring[i];
        }
        // Cholesky, then inverse iteration.
        let mut l = vec![vec![0.; n]; n];
        for i in 0..n {
            for j in 0..=i {
                let s: f64 = k[i][j] - (0..j).map(|q| l[i][q] * l[j][q]).sum::<f64>();
                if i == j {
                    if s <= 0. {
                        return (f64::INFINITY, vec![]);
                    }
                    l[i][i] = s.sqrt();
                } else {
                    l[i][j] = s / l[j][j];
                }
            }
        }
        let mut x = vec![1.; n];
        let mut slow = 1.;
        for _ in 0..60 {
            let mut y: Vec<f64> = (0..n)
                .map(|i| (0..n).map(|j| m[i][j] * x[j]).sum())
                .collect();
            for i in 0..n {
                y[i] = (y[i] - (0..i).map(|j| l[i][j] * y[j]).sum::<f64>()) / l[i][i];
            }
            for i in (0..n).rev() {
                y[i] = (y[i] - (i + 1..n).map(|j| l[j][i] * y[j]).sum::<f64>()) / l[i][i];
            }
            slow = y.iter().fold(0f64, |a, b| a.max(b.abs()));
            x = y.iter().map(|v| v / slow).collect();
        }
        (2. * PI * slow.sqrt(), x)
    }
}

/// Mass, mass of the crown, centre above `low` and inertia of a stretch of the tree.
pub(crate) fn part(tree: &Tree, low: f64, high: f64) -> (f64, f64, f64, [f64; 2]) {
    const N: usize = 24;
    let dz = (high - low) / N as f64;
    let (mut mass, mut crown, mut first, mut second, mut along) = (0., 0., 0., 0., 0.);
    for i in 0..N {
        let z = low + i as f64 * dz;
        let m = tree.mass_between(z, z + dz);
        let c = tree.crown_between(z, z + dz);
        let x = (i as f64 + 0.5) * dz;
        (mass, crown) = (mass + m, crown + c);
        (first, second) = (first + m * x, second + m * (x * x + dz * dz / 12.));
        let (r, wide) = (
            0.5 * tree.diameter(z + 0.5 * dz),
            tree.crown_radius(z + 0.5 * dz),
        );
        along += 0.5 * (m - c) * r * r + 0.25 * c * wide * wide;
    }
    let centre = first / mass;
    let across = second - mass * centre * centre + 0.5 * along;
    (mass, crown, centre, [across, along])
}

#[cfg(test)]
mod tests {
    use super::*;
    /// A uniform rod against the textbook: first bending period and the height
    /// at which it buckles under its own weight (Greenhill 1881).
    #[test]
    fn uniform_rod() {
        let (n, h, ei, m) = (40, 10., 1e5, 20.);
        let step = h / n as f64;
        let spring = (0..n)
            .map(|i| {
                if i == 0 {
                    1e15
                } else if i == 1 {
                    ei / (1.5 * step)
                } else {
                    ei / step
                }
            })
            .collect();
        let c = Chain {
            joints: (0..=n).map(|i| i as f64 * step).collect(),
            mass: vec![m * step; n],
            crown: vec![0.; n],
            centre: vec![0.5 * step; n],
            inertia: vec![[m * step.powi(3) / 12., 0.]; n],
            spring,
        };
        let want = 2. * PI * h * h * (m / ei).sqrt() / 3.516;
        assert!(
            (c.period(0.) / want - 1.).abs() < 0.02,
            "{} {want}",
            c.period(0.)
        );
        let buckles = 7.837 * ei / (m * h.powi(3));
        assert!(c.period(0.97 * buckles).is_finite());
        assert!(c.period(1.03 * buckles).is_infinite());
    }
    /// The few segments that move in the game sway as slowly as many, also in an
    /// oak whose crown just carries itself.
    #[test]
    fn few_segments_sway_like_many() {
        use crate::species::{OAK, SPRUCE};
        for t in [Tree::new(&SPRUCE, 0.22, 20.7), Tree::thick(&OAK, 0.3)] {
            let fine = Chain::new(&t, FINE, 1.2e6).period(G);
            for chain in [Chain::few(&t, 1.2e6), Chain::struck(&t, 1.2e6, 0.7)] {
                let few = chain.period(G);
                assert!((few / fine - 1.).abs() < 0.05, "{few} s and {fine} s");
            }
        }
    }
}
