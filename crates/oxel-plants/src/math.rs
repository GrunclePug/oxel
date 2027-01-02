//! Shorthands. SI units, Y up.
pub use glam::{DAffine3, DMat3, DQuat, DVec3, dvec3};
/// One g by definition, for what grew or was measured on Earth. Nothing falls by it.
pub use oxel_systems::STANDARD_GRAVITY;
pub const PI: f64 = std::f64::consts::PI;
/// Mass of water, kg/m³.
pub const WATER: f64 = 1000.;
/// Mass of air near the ground, kg/m³.
pub const AIR: f64 = 1.22;
/// Linear, then angular.
pub type Six = [f64; 6];

/// Halves a stretch so many times. `above` says whether what is sought lies beyond a place.
pub fn halve(low: f64, high: f64, times: usize, mut above: impl FnMut(f64) -> bool) -> [f64; 2] {
    (0..times).fold([low, high], |[low, high], _| {
        let mid = 0.5 * (low + high);
        if above(mid) { [mid, high] } else { [low, mid] }
    })
}
/// Leaning by `angle` towards +X.
pub fn lean(angle: f64) -> DMat3 {
    DMat3::from_rotation_z(-angle)
}
/// The matrix that takes a vector to `a` × it.
pub fn crossing(a: DVec3) -> DMat3 {
    DMat3::from_cols(
        dvec3(0., a.z, -a.y),
        dvec3(-a.z, 0., a.x),
        dvec3(a.y, -a.x, 0.),
    )
}
/// `a bᵀ`, which takes a vector `v` to `a (b · v)`.
pub fn columns(a: DVec3, b: DVec3) -> DMat3 {
    DMat3::from_cols(a * b.x, a * b.y, a * b.z)
}
pub fn outer(a: DVec3) -> DMat3 {
    columns(a, a)
}
pub fn six(a: DVec3, b: DVec3) -> Six {
    [a.x, a.y, a.z, b.x, b.y, b.z]
}
pub fn halves(v: &Six) -> [DVec3; 2] {
    [dvec3(v[0], v[1], v[2]), dvec3(v[3], v[4], v[5])]
}

/// Numbers from 0 to 1 that are the same on every machine (SplitMix64).
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Draw(pub u64);
impl Draw {
    #[expect(
        clippy::should_implement_trait,
        reason = "infallible SplitMix64 generator returning f64 directly, not an Iterator"
    )]
    pub fn next(&mut self) -> f64 {
        self.0 = self.0.wrapping_add(0x9E3779B97F4A7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58476D1CE4E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D049BB133111EB);
        (z ^ (z >> 31)) as f64 / u64::MAX as f64
    }
    /// A factor with a median of 1 and a spread.
    pub fn factor(&mut self, spread: f64) -> f64 {
        let normal = (-2. * self.next().max(1e-300).ln()).sqrt() * (2. * PI * self.next()).cos();
        (spread * normal).exp()
    }
}
