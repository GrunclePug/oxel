//! Things that move and that people stand on: a boat, a truck bed, a ramp.
use oxel_ground::Location;
use oxel_systems::math::*;

/// Flat boxes on a body that somebody else moves. Tell it where the body is
/// before each tick, and take what the feet gave it afterwards.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Deck {
    /// The point of the body that `boxes`, `velocity` and `given` refer to.
    pub at: Location,
    pub turn: Quat,
    pub velocity: Vec3,
    /// Turning rate about world axes, rad/s.
    pub spin: Vec3,
    /// Lowest and highest corner of each box in the frame of the body. People
    /// stand on the tops. Without any it is gone, and so is what they stood on.
    pub boxes: Vec<[Vec3; 2]>,
    /// Whether the sides stop people. Not if something else already does that,
    /// such as an engine that both of them are in: they would get a blow twice.
    pub sides: bool,
    /// Friction under a boot.
    pub grip: f64,
    /// Impulse in N s and moment about `at` in N m s, in world axes, that people
    /// gave the body since [`Self::take`].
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
    /// Metres from `origin` of a point of the body, `ahead` seconds from now.
    pub(crate) fn world(&self, point: Vec3, origin: Location, ahead: f64) -> Vec3 {
        let turn = compose(increment(self.spin, ahead), self.turn);
        let at = add(self.at.relative_to(origin), scale(self.velocity, ahead));
        add(at, rotate(turn, point))
    }
    pub(crate) fn local(&self, point: Vec3, origin: Location, ahead: f64) -> Vec3 {
        let turn = compose(increment(self.spin, ahead), self.turn);
        let at = add(self.at.relative_to(origin), scale(self.velocity, ahead));
        inverse(turn, sub(point, at))
    }
    pub(crate) fn velocity_at(&self, arm: Vec3) -> Vec3 {
        add(self.velocity, cross(self.spin, arm))
    }
    /// The highest top at or below `y` over a place, and its normal.
    pub fn top(&self, [x, y, z]: Vec3, origin: Location, ahead: f64) -> Option<(f64, Vec3)> {
        if self.boxes.is_empty() {
            return None;
        }
        let up = inverse(self.turn, Y);
        if up[1] < 0.5 {
            return None;
        }
        let from = self.local([x, y, z], origin, ahead);
        let mut best: Option<f64> = None;
        for [low, high] in &self.boxes {
            let rise = (high[1] - from[1]) / up[1];
            let hit = add(from, scale(up, rise));
            let inside = [0, 2].iter().all(|&k| (low[k]..=high[k]).contains(&hit[k]));
            if inside && rise <= 0. && best.is_none_or(|b| rise > b) {
                best = Some(rise);
            }
        }
        best.map(|rise| (y + rise, rotate(self.turn, Y)))
    }
    /// Height of the nearest underside above the feet, within shoulder width.
    pub(crate) fn ceiling(&self, at: Vec3, origin: Location) -> Option<f64> {
        let up = inverse(self.turn, Y);
        if up[1] < 0.5 {
            return None;
        }
        let from = self.local(at, origin, 0.);
        self.boxes
            .iter()
            .filter_map(|[low, high]| {
                let gap = (low[1] - from[1]) / up[1];
                let hit = add(from, scale(up, gap));
                (gap > 0.
                    && [0, 2]
                        .iter()
                        .all(|&k| (low[k] - 0.21..=high[k] + 0.21).contains(&hit[k])))
                .then_some(gap)
            })
            .min_by(f64::total_cmp)
    }

    /// Way out of the boxes for somebody of this radius who stands between two
    /// heights, metres in the horizontal plane.
    pub(crate) fn aside(
        &self,
        [x, y, z]: Vec3,
        radius: f64,
        tall: f64,
        origin: Location,
        ahead: f64,
    ) -> Option<Vec3> {
        if !self.sides {
            return None;
        }
        let from = self.local([x, y, z], origin, ahead);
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
            let [a, b] = ways
                .into_iter()
                .min_by(|a, b| a[0].hypot(a[1]).total_cmp(&b[0].hypot(b[1])))?;
            let way = rotate(self.turn, [a, 0., b]);
            Some([way[0], 0., way[2]])
        })
    }
    /// Whether any of the boxes is in the way of somebody of this radius who stands
    /// between two heights.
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
        let arm = sub(
            at,
            add(self.at.relative_to(origin), scale(self.velocity, ahead)),
        );
        self.given = [
            add(self.given[0], impulse),
            add(self.given[1], cross(arm, impulse)),
        ];
    }
    /// A turning impulse, N m s.
    pub(crate) fn twist(&mut self, turn: Vec3) {
        self.given[1] = add(self.given[1], turn);
    }
}
