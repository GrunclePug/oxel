//! The limbs of one link, as a brush: what stands off the stem in eight
//! directions, bends on the ground and breaks. A felled spruce lies on the
//! stubs of its limbs, half a metre up.
use crate::{math::*, species::Tree};

pub const WAYS: usize = 8;
/// Thickness of a spruce or pine limb over its length. A limb of 2.5 m is 3 cm
/// thick. Of eye and hand, no table was used.
const SLIM: f64 = 0.012;

#[derive(Clone, Copy, Debug)]
pub struct Limbs {
    /// How many point each way.
    pub count: f64,
    /// How far they reach from the axis, m, and how far they did.
    pub reach: [f64; WAYS],
    pub widest: f64,
    /// Of one limb: stiffness as a cantilever times its length cubed, N m²,
    /// and the moment that breaks it, N m.
    bends: f64,
    breaks: f64,
}
impl Limbs {
    pub fn new(tree: &Tree, from: f64, long: f64) -> Self {
        let mid = from + 0.5 * long;
        let widest = tree.crown_radius(mid.max(tree.height - tree.crown_length()));
        let crown = tree.crown_between(from, from + long);
        if widest < 0.05 || crown <= 0. {
            return Self {
                count: 0.,
                reach: [0.; WAYS],
                widest: 0.,
                bends: 0.,
                breaks: 0.,
            };
        }
        let forks = tree.limbs();
        let (thick, count) = if tree.kind.limb == 0. {
            // Half of the crown is wood of limbs that taper to nothing.
            let d = SLIM * widest;
            let one = tree.kind.green * PI / 12. * d * d * widest;
            (d, 0.5 * crown / one)
        } else {
            let fork = tree.height - tree.crown_length();
            let d = tree.diameter(fork) / forks.sqrt();
            (d, forks * crown / tree.crown_mass())
        };
        Self {
            count: count / WAYS as f64,
            reach: [widest; WAYS],
            widest,
            bends: 3. * tree.kind.stiffness * PI / 64. * thick.powi(4),
            breaks: PI / 32. * tree.kind.rupture * tree.sound() * thick.powi(3),
        }
    }
    /// The directions, in the axes of the link.
    pub fn ways() -> impl Iterator<Item = DVec3> {
        const S: f64 = std::f64::consts::FRAC_1_SQRT_2;
        let round = [1., S, 0., -S, -1., -S, 0., S];
        (0..WAYS).map(move |k| dvec3(round[k], 0., round[(k + 6) % WAYS]))
    }
    pub fn longest(&self) -> f64 {
        self.reach.iter().fold(0., |a, b| a.max(*b))
    }
    /// Share of them that is left.
    pub fn left(&self) -> f64 {
        if self.widest == 0. {
            return 1.;
        }
        self.reach.iter().sum::<f64>() / (WAYS as f64 * self.widest)
    }
    /// Force of those on one side whose tips are pressed in by `deep`, and its
    /// slope. `across` is how far they stand from the direction of the force. One
    /// that points straight down still bows by a fifth of its length, a guess.
    pub fn holds(&self, way: usize, deep: f64, across: f64) -> [f64; 2] {
        let long = self.reach[way];
        let hard = self.count * self.bends / long.powi(3);
        let most = self.count * self.breaks / (long * across.max(0.2));
        if hard * deep < most {
            [hard * deep, hard]
        } else {
            [most, 0.]
        }
    }
    /// Break off what was bent too far.
    pub fn keep(&mut self, way: usize, deep: f64, across: f64) {
        let [push, hard] = self.holds(way, deep, across);
        if hard == 0. && self.reach[way] > 0. {
            let bends = push * self.reach[way].powi(3) / (self.count * self.bends);
            self.reach[way] = (self.reach[way] - (deep - bends).max(0.)).max(0.);
        }
    }
}
