//! The stem as a chain of stiff segments with springs between them.
use crate::{math::*, species::Tree};

/// Segments that are enough to be exact.
const FINE: usize = 40;

#[derive(Clone, Debug)]
pub struct Chain {
    /// Heights of the joints and of the top, m.
    pub joints: Vec<f64>,
    /// Mass of each segment with its share of the crown.
    pub mass: Vec<f64>,
    /// Centre of each segment above its lower end, m, and its inertia across and along, kg m².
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
    /// The few segments that move in the game, short near the ground, where most stems break.
    pub fn few(tree: &Tree, ground: f64) -> Self {
        let stump = 0.3f64.min(0.1 * tree.height);
        let shares = [0., 0.05, 0.15, 0.3, 0.5, 0.73, 1.];
        let joints = shares.map(|s| stump + (tree.height - stump) * s);
        Self::of(tree, [0.].into_iter().chain(joints).collect(), ground)
    }
    /// Segments for a stem that is hit at a height: a joint there, and from it on they grow from
    /// the thickness of the stem. With this many the breaking energy depends no more on their
    /// number.
    pub fn struck(tree: &Tree, ground: f64, height: f64) -> Self {
        const ABOVE: usize = 8;
        // To a tenth of a metre, so that other tick lengths mostly meet the same trunk.
        let hit = (0.1 * (10. * height).round()).max(0.1);
        let hit = hit.min(0.3 * tree.height);
        let (rest, first) = (tree.height - hit, tree.dbh.min(0.05 * tree.height));
        let sum = |grows: f64| (0..ABOVE).fold(0., |sum, _| sum * grows + 1.) * first;
        let grows = halve(1., 10., 50, |grows| sum(grows) < rest)[0];
        // The first one is where a stem breaks at the ground.
        let mut joints = vec![0., 0.12f64.min(0.5 * hit), hit];
        let mut long = first;
        for _ in 1..ABOVE {
            joints.push(joints[joints.len() - 1] + long);
            long *= grows;
        }
        joints.push(tree.height);
        Self::of(tree, joints, ground)
    }
    pub fn of(tree: &Tree, joints: Vec<f64>, ground: f64) -> Self {
        let n = joints.len() - 1;
        let fork = tree.height - tree.crown_length();
        let limbs = tree.limbs();
        // One hinge takes the energy of its stretch under the moment of a sway, which falls with
        // the square of the distance to the top, so eight segments sway like forty.
        let moment = |z: f64| ((tree.height - z) / tree.height).powi(2);
        // Short segments need fewer slices.
        let slices = (400 / n).clamp(4, 40);
        let bends = |low: f64, high: f64, hinge: f64| -> f64 {
            let dz = (high - low) / slices as f64;
            let one = |z: f64| {
                // A section split in `n` limbs side by side is `n` times less stiff.
                let split = if z > fork { limbs } else { 1. };
                (moment(z) / moment(hinge)).powi(2) * dz * split
                    / (tree.kind.stiffness * PI / 64. * tree.diameter(z).powi(4))
            };
            (0..slices).map(|i| one(low + (i as f64 + 0.5) * dz)).sum()
        };
        let spring = |i: usize| {
            let (below, at, above) = (joints[i - 1], joints[i], joints[i + 1]);
            let low = if i == 1 { 0. } else { 0.5 * (below + at) };
            let last = i + 1 == n;
            let high = if last {
                tree.height
            } else {
                0.5 * (at + above)
            };
            1. / bends(low, high, at)
        };
        let spring = [ground].into_iter().chain((1..n).map(spring)).collect();
        let mut chain = Self::with(tree, joints, spring);
        if n < FINE {
            // A few stiff segments sway slower than the stem, so harder springs give back its
            // period.
            chain.spring[0] = 1e15;
            let want = Chain::new(tree, FINE, 1e15).period(STANDARD_GRAVITY);
            let soft = chain.spring.clone();
            let mut harden = |by: f64| {
                let springs = chain.spring[1..].iter_mut().zip(&soft[1..]);
                springs.for_each(|(k, soft)| *k = by * soft);
                chain.period(STANDARD_GRAVITY)
            };
            // Halving finds it also where a crown is close to bending over under its own weight.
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
        let slices = (240 / joints.len()).clamp(4, 24);
        let parts = joints.windows(2).map(|w| part(tree, w[0], w[1], slices));
        let parts = parts.map(|(mass, _, centre, inertia)| (mass, (centre, inertia)));
        let (mass, (centre, inertia)) = parts.unzip();
        Self {
            joints,
            mass,
            centre,
            inertia,
            spring,
        }
    }
    /// Period of the slowest sway, s, under a gravity.
    pub fn period(&self, gravity: f64) -> f64 {
        let n = self.mass.len();
        // Of a segment and all above it: mass, its first and second moment about the ground, and
        // what gravity takes from a spring below.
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
                if j < i {
                    let other = &low[j * n..];
                    let s: f64 = own[..j].iter().zip(other).map(|(a, b)| a * b).sum();
                    own[j] = (0. - sums[i][3] - s) / other[j];
                    continue;
                }
                let s = self.spring[i] - sums[i][3] - own[..i].iter().map(|v| v * v).sum::<f64>();
                if s <= 0. {
                    return f64::INFINITY;
                }
                own[i] = s.sqrt();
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
        2. * PI * slow.sqrt()
    }
}

/// Mass, mass of the crown, centre above `low` and inertia of a stretch of the tree.
pub(crate) fn part(tree: &Tree, low: f64, high: f64, slices: usize) -> (f64, f64, f64, [f64; 2]) {
    let dz = (high - low) / slices as f64;
    let [mut mass, mut crown, mut first, mut second, mut along] = [0.; 5];
    for i in 0..slices {
        let z = low + i as f64 * dz;
        let m = tree.mass_between(z, z + dz);
        let c = tree.crown_between(z, z + dz);
        let x = (i as f64 + 0.5) * dz;
        (mass, crown) = (mass + m, crown + c);
        (first, second) = (first + m * x, second + m * (x * x + dz * dz / 12.));
        let mid = z + 0.5 * dz;
        let (r, wide) = (0.5 * tree.diameter(mid), tree.crown_radius(mid));
        along += 0.5 * (m - c) * r * r + 0.25 * c * wide * wide;
    }
    let centre = first / mass;
    let across = second - mass * centre * centre + 0.5 * along;
    (mass, crown, centre, [across, along])
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::species::SPRUCE;
    /// The smallest trees are hit below the tenth of a metre that taller ones round to.
    #[test]
    fn a_blow_finds_rising_joints_in_the_smallest_tree() {
        for high in (5..=50).map(|cm| f64::from(cm) / 100.) {
            let tree = Tree::new(&SPRUCE, 0.01 * high, high);
            for height in [0., 0.5 * high, high] {
                let Chain { joints, .. } = Chain::struck(&tree, 1e15, height);
                assert!(joints.is_sorted_by(|a, b| a < b), "{high} m: {joints:?}");
                assert_eq!((joints[0], joints[joints.len() - 1]), (0., high));
                if high >= 0.34 {
                    let rounds = 0.1 * (10. * height).round();
                    assert_eq!(joints[2], rounds.clamp(0.1, 0.3 * high));
                }
            }
        }
    }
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
}
