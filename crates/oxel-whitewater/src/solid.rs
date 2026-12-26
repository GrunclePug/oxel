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

#[cfg(test)]
mod tests {
    use super::*;

    /// A box 2 m wide, 4 m long and 0.5 m deep under its axes.
    fn tub(axes: [[f64; 3]; 3]) -> Solid {
        let inside = |[x, z]: [f64; 2]| (x.abs() < 1. && z.abs() < 2.).then_some(-0.5);
        Solid {
            at: Location::ZERO,
            axes,
            bottom: Arc::new(Bottom::new([[-1., -2.], [1., 2.]], 0.05, inside)),
        }
    }
    #[test]
    fn a_turned_body_lies_where_its_axes_say() {
        let straight = tub([[1., 0., 0.], [0., 1., 0.], [0., 0., 1.]]);
        let here = Placed::new([10., 3., 20.], &straight);
        assert_eq!(here.low([10.9, 21.9]), Some(2.5));
        assert_eq!(here.low([11.1, 20.]), None);
        assert!(here.near([11., 21.], 0.) && !here.near([15., 20.], 0.));
        // A quarter turn lays its length along x.
        let across = tub([[0., 0., -1.], [0., 1., 0.], [1., 0., 0.]]);
        let here = Placed::new([0.; 3], &across);
        assert_eq!(here.low([1.9, 0.9]), Some(-0.5));
        assert_eq!(here.low([0.9, 1.9]), None);
    }
    #[test]
    fn a_body_whose_bow_lifts_is_deeper_at_its_stern() {
        let (sin, cos) = 0.1f64.sin_cos();
        let lifted = tub([[1., 0., 0.], [0., cos, -sin], [0., sin, cos]]);
        let here = Placed::new([0.; 3], &lifted);
        for z in [-1.5, 0., 1.5] {
            // The plane 0.5 m below the axes, which climbs with z.
            let true_low = (z * sin - 0.5) / cos;
            let low = here.low([0., z]).unwrap();
            assert!(
                (low - true_low).abs() < 1e-3,
                "{low} at {z}, not {true_low}"
            );
        }
    }
    #[test]
    fn a_body_that_leans_sticks_out_below_and_one_upside_down_is_none() {
        let (sin, cos) = 0.5f64.sin_cos();
        let leans = tub([[cos, sin, 0.], [-sin, cos, 0.], [0., 0., 1.]]);
        let here = Placed::new([0.; 3], &leans);
        // The lower edge lies at 0.5 sin + cos along x, beyond the 0.88 m of its axes.
        assert!(here.low([1.05, 0.]).is_some());
        let over = tub([[-1., 0., 0.], [0., -1., 0.], [0., 0., 1.]]);
        assert_eq!(Placed::new([0.; 3], &over).low([0., 0.]), None);
    }
}
