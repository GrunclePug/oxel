//! What the ground sees of something that presses on it.
use std::sync::Arc;

/// The lower side of a shape: how high each of its points lies above the plane
/// through the contact point, across the normal of the contact. A sole, the side
/// of a crate and a keel all press with one. It is cheap to clone.
#[derive(Clone, Debug)]
pub struct Underside(Form);

#[derive(Clone, Debug)]
enum Form {
    Block { half: [f64; 2] },
    Grid(Arc<Grid>),
}
#[derive(Debug, PartialEq)]
struct Grid {
    /// The first point, metres ahead and aside.
    first: [f64; 2],
    size: [usize; 2],
    points: Vec<Under>,
    /// From where to where the shape itself reaches, ahead and aside.
    spans: [[f64; 2]; 2],
}

/// One point below or beside a shape, in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Under {
    /// Distance to the outline, below zero inside.
    pub away: f32,
    /// Height above the plane, or that of the nearest point of the outline.
    pub rise: f32,
    /// How much higher a groove lies there, which only firm ground fills.
    pub groove: f32,
}

impl Underside {
    /// Metres between two points of a shape that is sampled.
    const PITCH: f64 = 0.005;
    /// How far around the outline distances are known, metres.
    pub const AROUND: f64 = 0.16;

    /// The side of a box, level below its load.
    pub fn block(length: f64, width: f64) -> Self {
        Self(Form::Block {
            half: [0.5 * length, 0.5 * width],
        })
    }
    /// Any other shape within two spans in metres, ahead of the contact point and
    /// aside, which is along `normal × forward`. `shape` gives how high a point
    /// lies and how much deeper a groove is there, or None beside the shape.
    pub fn new(spans: [[f64; 2]; 2], shape: impl Fn(f64, f64) -> Option<[f64; 2]>) -> Self {
        let first = spans.map(|s| s[0] - Self::AROUND);
        let size =
            spans.map(|s| ((s[1] - s[0] + 2. * Self::AROUND) / Self::PITCH).ceil() as usize + 1);
        let place = |i: usize| {
            let at = [i / size[1], i % size[1]];
            [0, 1].map(|k| first[k] + at[k] as f64 * Self::PITCH)
        };
        let all: Vec<_> = (0..size[0] * size[1])
            .map(|i| shape(place(i)[0], place(i)[1]))
            .collect();
        let edge = |i: &usize| {
            let [a, b] = [i / size[1], i % size[1]];
            let beside = [
                (a.wrapping_sub(1), b),
                (a + 1, b),
                (a, b.wrapping_sub(1)),
                (a, b + 1),
            ];
            let open = |&(a, b): &(usize, usize)| {
                a >= size[0] || b >= size[1] || all[a * size[1] + b].is_none()
            };
            all[*i].is_some() && beside.iter().any(open)
        };
        let nearest = nearest(size, |i| edge(&i));
        assert!(
            !nearest.is_empty(),
            "a shape has to cover some of its spans"
        );
        let far = |i: usize, j: usize| {
            let (a, b) = (place(i), place(j));
            (a[0] - b[0]).hypot(a[1] - b[1])
        };
        let points = (0..all.len()).map(|i| {
            let near = nearest[i];
            // The outline runs half a step beyond its points.
            let [away, from] = if all[i].is_some() {
                [-far(i, near), i as f64]
            } else {
                [far(i, near), near as f64]
            };
            let [rise, groove] = all[from as usize].expect("a point of the shape");
            let away = away - 0.5 * Self::PITCH;
            Under {
                away: away as f32,
                rise: rise as f32,
                groove: groove as f32,
            }
        });
        Self(Form::Grid(Arc::new(Grid {
            first,
            size,
            points: points.collect(),
            spans,
        })))
    }
    /// Whether this can be the same side as `other` a moment later. A crate that
    /// falls from its edge onto its bottom meets the ground with another one.
    pub fn is_like(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Form::Block { half: a }, Form::Block { half: b }) => {
                (0..2).all(|k| a[k].max(b[k]) < 1.25 * a[k].min(b[k]))
            }
            (Form::Grid(_), Form::Grid(_)) => true,
            _ => false,
        }
    }
    /// How far the shape reaches from the contact point, metres.
    pub fn reach(&self) -> f64 {
        match &self.0 {
            Form::Block { half } => half[0].hypot(half[1]),
            Form::Grid(g) => {
                let [a, b] = g.spans.map(|s| s[0].abs().max(s[1].abs()));
                a.hypot(b)
            }
        }
    }
    /// What lies above a point of the plane, or None further than
    /// [`Self::AROUND`] from the shape.
    pub fn at(&self, ahead: f64, aside: f64) -> Option<Under> {
        match &self.0 {
            Form::Block { half } => {
                let [a, b] = [ahead.abs() - half[0], aside.abs() - half[1]];
                let away = a.max(0.).hypot(b.max(0.)) + a.max(b).min(0.);
                (away <= Self::AROUND).then_some(Under {
                    away: away as f32,
                    rise: 0.,
                    groove: 0.,
                })
            }
            Form::Grid(g) => {
                let at = [(ahead, 0), (aside, 1)].map(|(v, k)| (v - g.first[k]) / Self::PITCH);
                if (0..2).any(|k| at[k] < 0. || at[k] >= (g.size[k] - 1) as f64) {
                    return None;
                }
                let [i, j] = at.map(|v| v as usize);
                let [x, y] = at.map(|v| v.fract() as f32);
                let corner = |a: usize, b: usize| g.points[(i + a) * g.size[1] + j + b];
                let mix = |f: fn(Under) -> f32| {
                    let [low, high] =
                        [0, 1].map(|a| f(corner(a, 0)) * (1. - y) + f(corner(a, 1)) * y);
                    low * (1. - x) + high * x
                };
                Some(Under {
                    away: mix(|p| p.away),
                    rise: mix(|p| p.rise),
                    groove: mix(|p| p.groove),
                })
            }
        }
    }
}

/// The nearest point of a set for each point of a grid, or nothing if it is empty. First along
/// each row, then across the rows, so that it does not go through the whole set for each. Of
/// several that are equally near it is the first.
fn nearest([rows, along]: [usize; 2], in_set: impl Fn(usize) -> bool) -> Vec<usize> {
    const NONE: usize = usize::MAX;
    let mut row = vec![NONE; rows * along];
    for (r, row) in row.chunks_mut(along).enumerate() {
        let mut last = NONE;
        for (b, near) in row.iter_mut().enumerate() {
            if in_set(r * along + b) {
                last = b;
            }
            *near = last;
        }
        let mut next = NONE;
        for (b, near) in row.iter_mut().enumerate().rev() {
            if *near == b {
                next = b;
            } else if next != NONE && (*near == NONE || next - b < b - *near) {
                *near = next;
            }
        }
    }
    let any: Vec<usize> = (0..rows).filter(|r| row[r * along] != NONE).collect();
    if any.is_empty() {
        return vec![];
    }
    let point = |i: usize| {
        let (a, b) = (i / along, i % along);
        let from = |&r: &usize| {
            let at = row[r * along + b];
            (a.abs_diff(r).pow(2) + b.abs_diff(at).pow(2), r * along + at)
        };
        any.iter().map(from).min().expect("some row has one").1
    };
    (0..rows * along).map(point).collect()
}

impl PartialEq for Underside {
    fn eq(&self, other: &Self) -> bool {
        match (&self.0, &other.0) {
            (Form::Block { half: a }, Form::Block { half: b }) => a == b,
            (Form::Grid(a), Form::Grid(b)) => Arc::ptr_eq(a, b) || a == b,
            _ => false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beside looking at every point of the set.
    #[test]
    fn the_nearest_point_is_the_nearest() {
        for (size, every) in [([23, 31], 7), ([40, 9], 53), ([1, 12], 5), ([16, 16], 255)] {
            let all = size[0] * size[1];
            let set: Vec<usize> = (0..all).filter(|i| (i * i + 3) % every == 0).collect();
            let far = |i: usize, j: usize| {
                let [a, b] = [i, j].map(|i| [i / size[1], i % size[1]]);
                a[0].abs_diff(b[0]).pow(2) + a[1].abs_diff(b[1]).pow(2)
            };
            let found = nearest(size, |i| set.contains(&i));
            assert_eq!(found.is_empty(), set.is_empty());
            for (i, near) in found.into_iter().enumerate() {
                let best = set.iter().map(|&j| far(i, j)).min();
                assert!(
                    set.contains(&near) && Some(far(i, near)) == best,
                    "{i} in {size:?}"
                );
            }
        }
    }
    /// The sole of a boot comes into the world within a frame, on a machine with nothing else
    /// to do.
    #[test]
    #[ignore = "a measurement"]
    fn what_a_sole_costs() {
        let sole = |a: f64, b: f64| {
            let wide = 0.05 - 0.4 * (a - 0.05).powi(2);
            (b.abs() < wide).then(|| [0.01 * (40. * a).sin().abs(), 0.004])
        };
        let once = || {
            let begin = std::time::Instant::now();
            Underside::new([[-0.12, 0.2], [-0.07, 0.07]], sole);
            begin.elapsed().as_secs_f64()
        };
        let best = (0..20).map(|_| once()).fold(f64::INFINITY, f64::min);
        println!("{:.2} ms", 1e3 * best);
    }
    #[test]
    fn a_sampled_box_is_the_same_as_a_block() {
        let half = [0.15, 0.05];
        let inside = |a: f64, b: f64| (a.abs() <= half[0] && b.abs() <= half[1]).then_some([0.; 2]);
        let sampled = Underside::new(half.map(|h| [-h, h]), inside);
        let block = Underside::block(0.3, 0.1);
        for i in -60..=60 {
            for j in -40..=40 {
                let [a, b] = [i, j].map(|v| f64::from(v) * 0.005);
                if let (Some(p), Some(q)) = (sampled.at(a, b), block.at(a, b)) {
                    assert!((p.away - q.away).abs() < 0.005, "{a} {b}: {p:?} {q:?}");
                }
            }
        }
        assert!(sampled.at(0.4, 0.).is_none() && block.at(0.4, 0.).is_none());
    }
}
