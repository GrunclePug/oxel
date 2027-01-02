//! Things that move and that people stand on: a boat, a truck bed, a ramp.
use crate::person::{flat, len, level};
use oxel_ground::Location;
use oxel_systems::math::*;

/// Flat boxes on a body that somebody else moves. Place it before each tick, take its loads after.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Deck {
    /// The point of the body that `boxes`, `velocity` and `given` refer to.
    pub at: Location,
    pub turn: Quat,
    pub velocity: Vec3,
    /// Turning rate about world axes, rad/s.
    pub spin: Vec3,
    /// Lowest and highest corner of each box in the frame of the body. Without any it is gone.
    pub boxes: Vec<[Vec3; 2]>,
    /// Whether the sides stop people. Not if an engine that both are in already does.
    pub sides: bool,
    /// Friction under a boot.
    pub grip: f64,
    /// Impulse in N s, and its moment about `at` in N m s, in world axes, since [`Self::take`].
    pub given: [Vec3; 2],
}
impl Default for Deck {
    fn default() -> Self {
        Self {
            at: Location::ZERO,
            turn: IDENTITY,
            velocity: [0.; 3],
            spin: [0.; 3],
            boxes: Vec::new(),
            sides: true,
            grip: 0.7,
            given: [[0.; 3]; 2],
        }
    }
}
impl Deck {
    /// What people gave the body, for whoever moves it.
    pub fn take(&mut self) -> [Vec3; 2] {
        std::mem::take(&mut self.given)
    }
    /// Where the body is from `origin`, `ahead` seconds from now.
    pub(crate) fn centre(&self, origin: Location, ahead: f64) -> Vec3 {
        add(self.at.relative_to(origin), scale(self.velocity, ahead))
    }
    /// The same for a point of the body.
    pub(crate) fn world(&self, point: Vec3, origin: Location, ahead: f64) -> Vec3 {
        let turn = compose(increment(self.spin, ahead), self.turn);
        add(self.centre(origin, ahead), rotate(turn, point))
    }
    pub(crate) fn local(&self, point: Vec3, origin: Location, ahead: f64) -> Vec3 {
        let turn = compose(increment(self.spin, ahead), self.turn);
        inverse(turn, sub(point, self.centre(origin, ahead)))
    }
    pub(crate) fn velocity_at(&self, at: Vec3, origin: Location, ahead: f64) -> Vec3 {
        let arm = sub(at, self.centre(origin, ahead));
        add(self.velocity, cross(self.spin, arm))
    }
    /// The highest top at or below `y` over a place, and its normal.
    pub fn top(&self, at: Vec3, origin: Location, ahead: f64) -> Option<(f64, Vec3)> {
        let up = inverse(self.turn, Y);
        // One that is gone may still have its place in another chart.
        if self.boxes.is_empty() || up[1] < 0.5 {
            return None;
        }
        let from = self.local(at, origin, ahead);
        let mut best: Option<f64> = None;
        for [low, high] in &self.boxes {
            let rise = (high[1] - from[1]) / up[1];
            let hit = add(from, scale(up, rise));
            let inside = [0, 2].iter().all(|&k| (low[k]..=high[k]).contains(&hit[k]));
            if inside && rise <= 0. && best.is_none_or(|b| rise > b) {
                best = Some(rise);
            }
        }
        best.map(|rise| (at[1] + rise, rotate(self.turn, Y)))
    }
    /// Height of the nearest underside above the feet, within shoulder width.
    pub(crate) fn ceiling(&self, at: Vec3, origin: Location) -> Option<f64> {
        let up = inverse(self.turn, Y);
        if up[1] < 0.5 {
            return None;
        }
        let from = self.local(at, origin, 0.);
        let gaps = self.boxes.iter().filter_map(|[low, high]| {
            let gap = (low[1] - from[1]) / up[1];
            let hit = add(from, scale(up, gap));
            let within = |&k: &usize| (low[k] - 0.21..=high[k] + 0.21).contains(&hit[k]);
            (gap > 0. && [0, 2].iter().all(within)).then_some(gap)
        });
        gaps.min_by(f64::total_cmp)
    }

    /// Way out of the boxes for somebody of this radius between two heights, m in the plane.
    pub(crate) fn aside(
        &self,
        at: Vec3,
        radius: f64,
        tall: f64,
        origin: Location,
        ahead: f64,
    ) -> Option<Vec3> {
        if !self.sides {
            return None;
        }
        let from = self.local(at, origin, ahead);
        self.boxes.iter().find_map(|[low, high]| {
            if high[1] < from[1] || low[1] > from[1] + tall {
                return None;
            }
            let ways = [
                [low[0] - radius - from[0], 0.],
                [high[0] + radius - from[0], 0.],
                [0., low[2] - radius - from[2]],
                [0., high[2] + radius - from[2]],
            ];
            if ways[0][0] >= 0. || ways[1][0] <= 0. || ways[2][1] >= 0. || ways[3][1] <= 0. {
                return None;
            }
            let nearest = |a: &[f64; 2], b: &[f64; 2]| len(*a).total_cmp(&len(*b));
            let way = level(ways.into_iter().min_by(nearest)?);
            Some(level(flat(rotate(self.turn, way))))
        })
    }
    /// Whether a box is in the way of somebody of this radius who stands between two heights.
    pub(crate) fn reaches(
        &self,
        at: Vec3,
        radius: f64,
        tall: f64,
        origin: Location,
        ahead: f64,
    ) -> bool {
        // The body in the frame of the deck, by the balls that fill it.
        let count = (tall / radius).ceil().max(1.) as usize;
        (0..=count).any(|k| {
            let up = tall * k as f64 / count as f64;
            let ball = self.local(add(at, [0., up, 0.]), origin, ahead);
            self.boxes.iter().any(|[low, high]| {
                let off: f64 = (0..3)
                    .map(|k| (ball[k] - ball[k].clamp(low[k].min(high[k]), high[k])).powi(2))
                    .sum();
                off < radius * radius
            })
        })
    }
    pub(crate) fn push(&mut self, at: Vec3, impulse: Vec3, origin: Location, ahead: f64) {
        let arm = sub(at, self.centre(origin, ahead));
        self.given[0] = add(self.given[0], impulse);
        self.twist(cross(arm, impulse));
    }
    /// A turning impulse, N m s.
    pub(crate) fn twist(&mut self, turn: Vec3) {
        self.given[1] = add(self.given[1], turn);
    }
}
