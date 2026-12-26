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
        // The first one is where a stem breaks at the ground.
        let mut joints = vec![0., 0.12f64.min(0.5 * hit), hit];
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
        // Short segments need fewer slices.
        let slices = (400 / n).clamp(4, 40);
        let bends = |low: f64, high: f64, hinge: f64| -> f64 {
            let n = slices;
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
            // Its wood is as stiff wherever it stands, so this is the gravity in which it grew.
            let want = Chain::new(tree, FINE, 1e15).period(STANDARD_GRAVITY);
            let soft = chain.spring.clone();
            let mut harden = |by: f64| {
                let springs = chain.spring[1..].iter_mut().zip(&soft[1..]);
                springs.for_each(|(k, soft)| *k = by * soft);
                chain.period(STANDARD_GRAVITY)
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
        let slices = (240 / chain.joints.len()).clamp(4, 24);
        for w in chain.joints.windows(2) {
            let (mass, crown, centre, inertia) = part(tree, w[0], w[1], slices);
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
        // Sums over a segment and all above it: mass, first and second moment about the
        // ground, and what gravity takes from a spring below when all of them lean.
        let mut sums = vec![[0.; 4]; n + 1];
        for s in (0..n).rev() {
            let [mass, first, second, falls] = sums[s + 1];
            let (own, high) = (self.mass[s], self.joints[s] + self.centre[s]);
            let long = self.joints[s + 1] - self.joints[s];
            sums[s] = [
                mass + own,
                first + own * high,
                second + own * high * high + self.inertia[s][0],
                falls + gravity * (mass * long + own * self.centre[s]),
            ];
        }
        // Two springs share the inertia of what is above both.
        let inert = |i: usize, j: usize| {
            let [mass, first, second, _] = sums[i.max(j)];
            let [a, b] = [self.joints[i], self.joints[j]];
            second - (a + b) * first + a * b * mass
        };
        // Cholesky, then inverse iteration.
        let mut l = vec![0.; n * n];
        for i in 0..n {
            for j in 0..=i {
                let (low, own) = l.split_at_mut(i * n);
                let other = if j < i {
                    &low[j * n..j * n + j]
                } else {
                    &[][..]
                };
                let k = if i == j { self.spring[i] } else { 0. } - sums[i][3];
                if i == j {
                    let s = k - own[..i].iter().map(|v| v * v).sum::<f64>();
                    if s <= 0. {
                        return (f64::INFINITY, vec![]);
                    }
                    own[i] = s.sqrt();
                } else {
                    let s: f64 = own[..j].iter().zip(other).map(|(a, b)| a * b).sum();
                    own[j] = (k - s) / low[j * n + j];
                }
            }
        }
        let mut x = vec![1.; n];
        let (mut y, mut slow) = (vec![0.; n], 0f64);
        for _ in 0..60 {
            for i in 0..n {
                let force: f64 = (0..n).map(|j| inert(i, j) * x[j]).sum();
                let held: f64 = (0..i).map(|j| l[i * n + j] * y[j]).sum();
                y[i] = (force - held) / l[i * n + i];
            }
            for i in (0..n).rev() {
                let held: f64 = (i + 1..n).map(|j| l[j * n + i] * y[j]).sum();
                y[i] = (y[i] - held) / l[i * n + i];
            }
            let was = slow;
            slow = y.iter().fold(0f64, |a, b| a.max(b.abs()));
            x.iter_mut().zip(&y).for_each(|(x, y)| *x = y / slow);
            if (slow - was).abs() < 1e-9 * slow {
                break;
            }
        }
        (2. * PI * slow.sqrt(), x)
    }
}

/// Mass, mass of the crown, centre above `low` and inertia of a stretch of the tree.
pub(crate) fn part(tree: &Tree, low: f64, high: f64, slices: usize) -> (f64, f64, f64, [f64; 2]) {
    let dz = (high - low) / slices as f64;
    let (mut mass, mut crown, mut first, mut second, mut along) = (0., 0., 0., 0., 0.);
    for i in 0..slices {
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
            let fine = Chain::new(&t, FINE, 1.2e6).period(STANDARD_GRAVITY);
            for chain in [Chain::few(&t, 1.2e6), Chain::struck(&t, 1.2e6, 0.7)] {
                let few = chain.period(STANDARD_GRAVITY);
                assert!((few / fine - 1.).abs() < 0.05, "{few} s and {fine} s");
            }
        }
    }
}
