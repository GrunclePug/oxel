//! Dimensions that a person's skeleton and whatever supports them share.
//! The boot stays the same size when a rider changes height.
use crate::{
    math::{Vec3, norm, sub},
    params::{Params, Part, Spec, Walk, unit},
};

pub mod boot;

/// The unshod person the mesh was built around.
pub const HEIGHT: f64 = mm(1760);

/// Measurements of the left leg in the rest pose of the walker, from
/// `assets/build/body.py`. The other leg mirrors these across the middle.
pub const PELVIS: Vec3 = [0., mm(987), mm(-2)];
pub const HIP: Vec3 = [mm(110), mm(967), mm(-2)];
pub const KNEE: Vec3 = [mm(114), mm(545), mm(-2)];
pub const ANKLE: Vec3 = [mm(118), mm(99), mm(-26)];
pub const BALL: Vec3 = [mm(124), mm(45), mm(101)];

const fn mm(n: i16) -> f64 {
    n as f64 / 1e3
}

crate::params! {
    /// The person who stands on the ground or sits in the saddle.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Stature {
        /// Standing height without boots. The length of the legs determines what the feet can reach.
        pub height: f64 = HEIGHT, "height" [1.5..=2.05, unit::CENTIMETRE, 0.01];
    }
}
impl Stature {
    /// Change the length of the limbs, leaving the boots on the ground.
    pub fn scale(self) -> f64 {
        (self.height - ANKLE[1]) / (HEIGHT - ANKLE[1])
    }

    /// Hip to ankle with a straight knee, metres.
    pub fn leg(self) -> f64 {
        self.scale() * (norm(sub(HIP, KNEE)) + norm(sub(KNEE, ANKLE)))
    }
}
impl Params for Stature {
    fn params(&mut self, to: &mut Walk<'_>) {
        static GROUP: Spec = Spec::new("", "");
        to.group("body", |to| self.walk(&Self::default(), &GROUP, to));
    }
}
