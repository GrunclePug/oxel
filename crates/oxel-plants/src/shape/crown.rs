//! Keep the ends of the limbs when a tree is drawn with fewer twigs.
//! Work on the axis of each twig and the widest part of its spray.
//! Nothing here depends on the camera or on the order in which the
//! levels are made.
use super::{
    Detail, Tuft, foliage,
    pictures::{Card, Kind},
};
use crate::math::DVec3;
use std::sync::LazyLock;

struct Spray {
    centre: DVec3,
    radius: f64,
    points: [DVec3; 6],
}

impl Spray {
    fn new(points: [DVec3; 6]) -> Self {
        let centre = (points[0] + points[1]) * 0.5;
        let radius = points
            .iter()
            .map(|p| p.distance_squared(centre))
            .fold(0., f64::max)
            .sqrt();
        Self {
            centre,
            radius,
            points,
        }
    }
    fn bound(&self, axis: DVec3) -> f64 {
        self.centre.dot(axis) + self.radius
    }
    fn reaches(&self, axis: DVec3) -> f64 {
        self.points
            .iter()
            .map(|p| axis.dot(*p))
            .fold(f64::NEG_INFINITY, f64::max)
    }
}
/// Around the tree, with some looks from above and below. The tips
/// which stand out from several sides come first, then other sprigs in
/// the order they grew.
pub(super) static SIDES: LazyLock<Vec<DVec3>> = LazyLock::new(|| {
    let mut out = vec![DVec3::Y, -DVec3::Y];
    for rise in [0., 0.35, -0.35, 0.85, -0.85, 2., -2.] {
        for k in 0..24 {
            let (x, z) = (std::f64::consts::TAU * f64::from(k) / 24.).sin_cos();
            out.push(DVec3::new(x, rise, z).normalize());
        }
    }
    out
});

pub(super) struct Crown {
    cards: &'static [Card],
    kind: Kind,
    rim: Vec<usize>,
    far: Vec<usize>,
    sides: Vec<f64>,
}

impl Crown {
    pub fn of(cards: &'static [Card], kind: Kind, tufts: &[Tuft]) -> Self {
        let mut votes = vec![0u16; tufts.len()];
        let mut sides = vec![f64::NEG_INFINITY; SIDES.len()];
        let mut owners = vec![0; SIDES.len()];
        let mut runners = vec![(f64::NEG_INFINITY, 0); SIDES.len()];
        let sprays: Vec<_> = tufts
            .iter()
            .map(|t| Spray::new(foliage::profile(cards, kind, t, false)))
            .collect();
        for (i, spray) in sprays.iter().enumerate() {
            for (k, &axis) in SIDES.iter().enumerate() {
                if spray.bound(axis) <= runners[k].0 {
                    continue;
                }
                let distance = spray.reaches(axis);
                if distance > sides[k] {
                    runners[k] = (sides[k], owners[k]);
                    sides[k] = distance;
                    owners[k] = i;
                } else if distance > runners[k].0 {
                    runners[k] = (distance, i);
                }
            }
        }
        let select = |votes: &[u16], count| {
            let mut order: Vec<_> = (0..votes.len()).filter(|&i| votes[i] > 0).collect();
            order.sort_unstable_by_key(|&i| (std::cmp::Reverse(votes[i]), i));
            order.truncate(count);
            order
        };
        if !tufts.is_empty() {
            for (i, index) in owners.into_iter().enumerate() {
                // The width in a horizontal direction shows at every pitch.
                votes[index] += if i < 26 { 48 } else { 3 };
            }
        }
        let far = select(&votes, 26);
        if !tufts.is_empty() {
            for (reach, &(runner, index)) in sides.iter().zip(&runners) {
                if reach - runner < tufts[index].long * 0.32 {
                    votes[index] += 1;
                }
            }
        }
        // A slender gap between two leaders may be smaller than the
        // folded margin of a needle spray. Retain the fold near either edge.
        for (i, t) in tufts.iter().enumerate() {
            let spray = &sprays[i];
            if votes[i] == 0
                && SIDES[..26]
                    .iter()
                    .zip(&sides)
                    .any(|(&axis, &reach)| reach - spray.reaches(axis) < 0.16 * t.long)
            {
                votes[i] = 1;
            }
        }
        Self {
            cards,
            kind,
            rim: select(&votes, 112),
            far,
            sides,
        }
    }
    pub fn rim(&self, detail: Detail) -> &[usize] {
        match detail {
            Detail::Near | Detail::Middle => &self.rim,
            Detail::Far => &self.far,
            Detail::Distant => &[],
        }
    }
    /// Move a large interior spray inwards if it would stick out.
    pub fn fit(&self, t: &mut Tuft, detail: Detail) {
        let spray = Spray::new(foliage::profile(
            self.cards,
            self.kind,
            t,
            detail != Detail::Middle,
        ));
        let mut shift = DVec3::ZERO;
        // The margins between samples also contain leaves. Leave a
        // little space for them where large interior sprays are used.
        let allowance = t.long
            * match detail {
                Detail::Middle => 0.14,
                Detail::Far => 0.055,
                _ => 0.,
            };
        for (&axis, &reach) in SIDES.iter().zip(&self.sides) {
            let limit = reach - axis.dot(shift) - allowance;
            if spray.bound(axis) <= limit {
                continue;
            }
            let over = spray.reaches(axis) - limit;
            if over > 0. {
                shift -= axis * over;
            }
        }
        t.at = (DVec3::from(t.at) + shift).to_array();
    }
}
