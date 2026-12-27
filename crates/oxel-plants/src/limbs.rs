//! The limbs of one link, as a brush: what stands off the stem in eight
//! directions, bends on the ground and breaks. A felled spruce lies on the
//! stubs of its limbs, half a metre up.
use crate::{math::*, roots::SOIL_PA_M, species::Tree};

pub const WAYS: usize = 8;
/// Heights on a link at which its limbs may be pressed each by themselves.
pub const RUNGS: usize = 4;
/// Green limbs part at so many times the bend at which they yield, like green stems
/// (Lundström 2009).
const TOUGH: f64 = 2.4;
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
    /// The same by height, and how far bodies have bent them for good, m.
    rungs: [[f64; WAYS]; RUNGS],
    set: [[f64; WAYS]; RUNGS],
    /// Of one limb: stiffness as a cantilever times its length cubed, N m²,
    /// and the moment that breaks it, N m.
    bends: f64,
    breaks: f64,
    /// How firmly the ground holds the tip of one, N/m. A stub is stiffer than the soil.
    tips: f64,
}
/// Shortest branch stub kept in strength checks, m.
const STUB: f64 = 0.05;

impl Limbs {
    pub fn new(tree: &Tree, from: f64, long: f64) -> Self {
        let mid = from + 0.5 * long;
        let widest = tree.crown_radius(mid.max(tree.height - tree.crown_length()));
        let crown = tree.crown_between(from, from + long);
        if widest < STUB || crown <= 0. {
            return Self {
                count: 0.,
                reach: [0.; WAYS],
                widest: 0.,
                rungs: [[0.; WAYS]; RUNGS],
                set: [[0.; WAYS]; RUNGS],
                bends: 0.,
                breaks: 0.,
                tips: 0.,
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
            rungs: [[widest; WAYS]; RUNGS],
            set: [[0.; WAYS]; RUNGS],
            bends: 3. * tree.kind.stiffness * PI / 64. * thick.powi(4),
            breaks: PI / 32. * tree.kind.rupture * tree.sound() * thick.powi(3),
            tips: SOIL_PA_M * thick * thick,
        }
    }
    /// Scale breaking strength of limbs along with wood strength.
    pub fn scale_strength(&mut self, factor: f64) {
        self.breaks *= factor.max(1e-6);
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
        let hard = self.count / (long.powi(3) / self.bends + 1. / self.tips);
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
            let bends = push / self.count * (self.reach[way].powi(3) / self.bends + 1. / self.tips);
            self.reach[way] = (self.reach[way] - (deep - bends).max(0.)).max(0.);
            for rung in &mut self.rungs {
                rung[way] = rung[way].min(self.reach[way]);
            }
        }
    }
    /// How far those at one height still reach to one side, m.
    pub fn at(&self, rung: usize, way: usize) -> f64 {
        self.rungs[rung][way]
    }
    /// All as long as a share of what they are now.
    pub fn shorten(&mut self, share: impl Fn(usize) -> f64) {
        for (way, reach) in self.reach.iter_mut().enumerate() {
            *reach *= share(way);
        }
        for (way, reach) in self.rungs.iter_mut().flat_map(|r| r.iter_mut().enumerate()) {
            *reach *= share(way);
        }
    }
    /// Stiffness of those at one height and side loaded at `arm` from the stem, N/m, and their
    /// largest force, N. A tapered branch flexes with its collar and length while its moment
    /// capacity scales inversely with `arm`.
    fn stands_at(&self, rung: usize, way: usize, arm: f64, across: f64) -> [f64; 2] {
        let long = self.rungs[rung][way].max(STUB);
        let collar = (0.25 * 0.5 * self.widest).max(STUB);
        let at = arm.clamp(collar.min(long), long);
        let count = self.count / RUNGS as f64;
        // Tapered branches are thicker near their collar on the stem, so collar moment capacity
        // grows as the lever arm shortens while collar compliance absorbs impact energy.
        let taper = (long / at).min(2.);
        let most = count * self.breaks * taper / (at * across.max(0.2));
        let hard = (count * self.bends / at.powi(3)).min(most / (0.5 * at));
        [hard, most]
    }
    /// Stiffness of those at one height and side, N/m, and their largest force, N.
    fn stands(&self, rung: usize, way: usize, across: f64) -> [f64; 2] {
        let long = self.rungs[rung][way].max(STUB);
        let count = self.count / RUNGS as f64;
        [
            count * self.bends / long.powi(3),
            count * self.breaks / (long * across.max(0.2)),
        ]
    }
    /// As [`holds`](Self::holds) for those at one height that a body bends. They yield, and
    /// stay as they were bent.
    pub fn bears(&self, rung: usize, way: usize, deep: f64, across: f64) -> [f64; 2] {
        let [hard, most] = self.stands(rung, way, across);
        let push = hard * (deep - self.set[rung][way]);
        if push <= 0. {
            [0.; 2]
        } else if push < most {
            [push, hard]
        } else {
            [most, 0.]
        }
    }
    /// As [`bears`](Self::bears) when the load acts at `arm` m from the stem instead of the tip.
    pub fn bears_at(&self, rung: usize, way: usize, arm: f64, deep: f64, across: f64) -> [f64; 2] {
        let [hard, most] = self.stands_at(rung, way, arm, across);
        let push = hard * (deep - self.set[rung][way]);
        if push <= 0. {
            [0.; 2]
        } else if push < most {
            [push, hard]
        } else {
            [most, 0.]
        }
    }
    /// Remember what yielded and break off what was bent too far.
    pub fn bend(&mut self, rung: usize, way: usize, deep: f64, across: f64) {
        let [hard, most] = self.stands(rung, way, across);
        let set = &mut self.set[rung][way];
        *set = set.max(deep - most / hard);
        let over = *set - (TOUGH - 1.) * most / hard;
        if over > 0. {
            *set -= over;
            self.rungs[rung][way] = (self.rungs[rung][way] - over).max(0.);
            self.reach[way] = self.rungs.iter().map(|r| r[way]).sum::<f64>() / RUNGS as f64;
        }
    }
    /// As [`bend`](Self::bend) when the load acts at `arm` m from the stem. An overloaded branch
    /// snaps where it is loaded, leaving the inner stub intact.
    pub fn bend_at(&mut self, rung: usize, way: usize, arm: f64, deep: f64, across: f64) {
        let [hard, most] = self.stands_at(rung, way, arm, across);
        let set = &mut self.set[rung][way];
        *set = set.max(deep - most / hard);
        let over = *set - (TOUGH - 1.) * most / hard;
        if over > 0. {
            let kept = (arm.min(self.rungs[rung][way]) - STUB).max(0.);
            self.rungs[rung][way] = kept;
            *set = 0.;
            self.reach[way] = self.rungs.iter().map(|r| r[way]).sum::<f64>() / RUNGS as f64;
        }
    }
    /// How far those of a side stay bent on average, m.
    pub fn stays(&self, way: usize) -> f64 {
        self.set.iter().map(|r| r[way]).sum::<f64>() / RUNGS as f64
    }
}
