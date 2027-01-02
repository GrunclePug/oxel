//! Bodies that stand in the water from above: hulls, posts, legs. The water
//! knows how deep each reaches below every place, and nothing else of them.
use oxel_ground::Location;
use std::sync::Arc;

/// The underside of a body: its lowest point below each place of its own plane
/// of x and z, on a grid.
#[derive(Clone, Debug)]
pub struct Bottom {
    corner: [f64; 2],
    cell: f64,
    /// Places along x and z.
    count: [usize; 2],
    /// Heights in axes of the body, m, along x first. Infinite where it is not.
    low: Vec<f32>,
    /// The lowest of all.
    deepest: f64,
}
impl Bottom {
    /// Between two corners, with cells about this wide. `low` gives the height of
    /// the lowest point at a place, or nothing beside the body.
    pub fn new(ends: [[f64; 2]; 2], cell: f64, low: impl Fn([f64; 2]) -> Option<f64>) -> Self {
        let [corner, end] = ends;
        let count = [0, 1].map(|k| ((end[k] - corner[k]) / cell).ceil().max(1.) as usize);
        let at = |k: usize, i: usize| corner[k] + (i as f64 + 0.5) * cell;
        let low: Vec<f32> = (0..count[0] * count[1])
            .map(|i| [at(0, i % count[0]), at(1, i / count[0])])
            .map(|at| low(at).map_or(f32::INFINITY, |y| y as f32))
            .collect();
        Self {
            corner,
            cell,
            count,
            deepest: low.iter().copied().fold(0f32, f32::min).into(),
            low,
        }
    }
    fn at(&self, at: [f64; 2]) -> Option<f64> {
        let [x, z] = [0, 1].map(|k| ((at[k] - self.corner[k]) / self.cell).floor());
        let [wide, long] = self.count;
        if !(0. ..wide as f64).contains(&x) || !(0. ..long as f64).contains(&z) {
            return None;
        }
        let low = self.low[z as usize * wide + x as usize];
        low.is_finite().then_some(low.into())
    }
    /// Metres from the middle of its axes that it reaches at most.
    fn reach(&self) -> f64 {
        let far = |k: usize| {
            let end = self.corner[k] + self.count[k] as f64 * self.cell;
            self.corner[k].abs().max(end.abs())
        };
        let deep = self.low.iter().filter(|y| y.is_finite());
        far(0)
            .hypot(far(1))
            .hypot(deep.fold(0f32, |a, y| a.max(y.abs())).into())
    }
}

/// A body as it stands at the start of a tick.
#[derive(Clone, Debug)]
pub struct Solid {
    /// Where the axes of `bottom` begin, and which way x, y and z of them point.
    pub at: Location,
    pub axes: [[f64; 3]; 3],
    pub bottom: Arc<Bottom>,
}
/// The same with its place in the coordinates of the race, y up from anywhere.
pub(crate) struct Placed<'a> {
    pub at: [f64; 3],
    pub solid: &'a Solid,
    reach: f64,
}
impl<'a> Placed<'a> {
    pub fn new(at: [f64; 3], solid: &'a Solid) -> Self {
        let reach = solid.bottom.reach();
        Self { at, solid, reach }
    }
    /// Whether it may reach into a square around a place.
    pub fn near(&self, [x, z]: [f64; 2], half: f64) -> bool {
        (x - self.at[0]).abs().max((z - self.at[2]).abs()) < self.reach + half
    }
    /// Height of its lowest point at a place. A body that lies on its side or upside down
    /// has none.
    pub fn low(&self, [x, z]: [f64; 2]) -> Option<f64> {
        let [a, up, b] = self.solid.axes;
        let whole = a[0] * b[2] - b[0] * a[2];
        if whole < 0.3 || up[1] < 0.3 {
            return None;
        }
        // Which point of the bottom lies below the place depends on how deep it is
        // there. After one more look the error is the tilt times the change of depth.
        let (x, z) = (x - self.at[0], z - self.at[2]);
        let own = |y: f64| {
            let (x, z) = (x - y * up[0], z - y * up[2]);
            [(x * b[2] - z * b[0]) / whole, (z * a[0] - x * a[2]) / whole]
        };
        // Beside its outline a body that leans may still stick out below.
        let bottom = &self.solid.bottom;
        let first = bottom.at(own(0.)).unwrap_or(bottom.deepest);
        let at = own(first);
        let y = self.solid.bottom.at(at)?;
        Some(self.at[1] + at[0] * a[1] + y * up[1] + at[1] * b[1])
    }
}
