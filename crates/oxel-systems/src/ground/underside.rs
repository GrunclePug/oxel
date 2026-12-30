//! What the ground sees of something that presses on it.
use std::sync::Arc;

/// The lower side of a shape: how high each of its points lies above the plane
/// through the contact point, across the normal of the contact. A sole, the side
/// of a crate and a keel all press with one. It is cheap to clone.
#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
pub struct Underside(Form);

#[derive(Clone, Debug, serde::Serialize, serde::Deserialize)]
enum Form {
    Block { half: [f64; 2] },
    Grid(Arc<Grid>),
}
#[derive(Debug, PartialEq, serde::Serialize, serde::Deserialize)]
struct Grid {
    /// The first point, metres ahead and aside.
    first: [f64; 2],
    size: [usize; 2],
    points: Vec<Under>,
    /// From where to where the shape itself reaches, ahead and aside.
    spans: [[f64; 2]; 2],
}

/// One point below or beside a shape, in metres.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Under {
    /// Distance to the outline, below zero inside.
    pub away: f32,
    /// Height above the plane, or that of the nearest point of the outline.
    pub rise: f32,
    /// How much higher a groove lies there, which only firm ground fills.
    pub groove: f32,
}

impl Underside {
    /// Area in contact, in m². Integrate the underside over a small
    /// deflection of the rubber. The grooves and arch carry no load
    /// until the surface has reached them.
    pub(crate) fn bearing(&self, give: f64) -> f64 {
        match &self.0 {
            Form::Block { half } => (2. * half[0]) * (2. * half[1]),
            Form::Grid(grid) => {
                let parts = grid
                    .points
                    .iter()
                    .filter(|p| p.away <= 0.)
                    .map(|p| (1. - f64::from(p.rise + p.groove) / give).clamp(0., 1.));
                parts.sum::<f64>() * Self::PITCH.powi(2)
            }
        }
    }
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
        let at = |i: usize| [i / size[1], i % size[1]];
        let place = |i: usize| {
            let at = at(i);
            [0, 1].map(|k| first[k] + at[k] as f64 * Self::PITCH)
        };
        // A groove is about as narrow as a step, so a point has the mean around it.
        const PARTS: usize = 4;
        let around = |[a, b]: [f64; 2]| {
            let part = |i: usize| ((i as f64 + 0.5) / PARTS as f64 - 0.5) * Self::PITCH;
            let (mut sum, mut n) = ([0.; 2], 0.);
            for i in 0..PARTS * PARTS {
                if let Some(v) = shape(a + part(i / PARTS), b + part(i % PARTS)) {
                    (sum, n) = ([sum[0] + v[0], sum[1] + v[1]], n + 1.);
                }
            }
            sum.map(|v| v / f64::max(n, 1.))
        };
        let all: Vec<_> = (0..size[0] * size[1])
            .map(|i| {
                let at = place(i);
                shape(at[0], at[1]).map(|_| around(at))
            })
            .collect();
        let edge = |i: &usize| {
            let [a, b] = at(*i);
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
        // Where the outline runs between two points, one of which lies inside.
        let cross = |i: usize, j: usize| {
            let (mut inside, mut beside) = if all[i].is_some() {
                (place(i), place(j))
            } else {
                (place(j), place(i))
            };
            for _ in 0..8 {
                let middle = [0, 1].map(|k| 0.5 * (inside[k] + beside[k]));
                if shape(middle[0], middle[1]).is_some() {
                    inside = middle;
                } else {
                    beside = middle;
                }
            }
            [0, 1].map(|k| 0.5 * (inside[k] + beside[k]))
        };
        let mut outline = Vec::new();
        // How many of its pieces come before each row of squares, and all in the end.
        let mut rows = vec![0];
        for i in 0..all.len() {
            if at(i)[1] + 1 == size[1] {
                rows.push(outline.len());
            }
            if at(i)[0] + 1 == size[0] || at(i)[1] + 1 == size[1] {
                continue;
            }
            let corners = [i, i + 1, i + size[1] + 1, i + size[1]];
            let mut ends = (0..4)
                .map(|k| (corners[k], corners[(k + 1) % 4]))
                .filter(|&(a, b)| all[a].is_some() != all[b].is_some())
                .map(|(a, b)| cross(a, b));
            while let (Some(a), Some(b)) = (ends.next(), ends.next()) {
                outline.push(Piece::new(a, b));
            }
        }
        let points = (0..all.len()).map(|i| {
            let ([a, b], [c, d]) = (at(i), at(nearest[i]));
            // It crosses a side at the nearest point inside, so none of a row further away is
            // the nearest piece.
            let far = (a.abs_diff(c) as f64).hypot(b.abs_diff(d) as f64) as usize + 3;
            let near = rows[a.saturating_sub(far)]..rows[(a + far).min(size[0])];
            let place = place(i);
            let away = outline[near].iter().map(|p| p.off(place));
            let away = away.fold(f64::INFINITY, f64::min).sqrt();
            let (away, from) = if all[i].is_some() {
                (-away, i)
            } else {
                (away, nearest[i])
            };
            let [rise, groove] = all[from].expect("a point of the shape");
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

/// A straight piece of an outline: where it begins, from there to its end, and one over the
/// square of its length, or 0 if it has none.
struct Piece([f64; 2], [f64; 2], f64);
impl Piece {
    fn new(a: [f64; 2], b: [f64; 2]) -> Self {
        let to = [b[0] - a[0], b[1] - a[1]];
        let long = to[0] * to[0] + to[1] * to[1];
        Self(a, to, if long > 0. { 1. / long } else { 0. })
    }
    /// The square of the distance of a point.
    fn off(&self, at: [f64; 2]) -> f64 {
        let &Self(from, to, over) = self;
        let [x, y] = [at[0] - from[0], at[1] - from[1]];
        let share = ((x * to[0] + y * to[1]) * over).clamp(0., 1.);
        (x - share * to[0]).powi(2) + (y - share * to[1]).powi(2)
    }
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

    /// Its points lie 5 mm apart, and once its outline ran along them in stairs.
    #[test]
    fn the_outline_of_a_sampled_shape_is_as_smooth_as_the_shape() {
        let (sin, cos) = 0.06_f64.sin_cos();
        let turned = |a: f64, b: f64| {
            let [u, v] = [
                (cos * a + sin * b).abs() - 0.1,
                (cos * b - sin * a).abs() - 0.043,
            ];
            u.max(0.).hypot(v.max(0.)) + u.max(v).min(0.)
        };
        let round = |a: f64, b: f64| a.hypot(b) - 0.043;
        type Away<'a> = &'a dyn Fn(f64, f64) -> f64;
        let shapes: [(&str, Away<'_>); 2] = [("box", &turned), ("disc", &round)];
        for (name, true_shape) in shapes {
            let sampled = Underside::new([[-0.11, 0.11]; 2], |a, b| {
                (true_shape(a, b) <= 0.).then_some([0.; 2])
            });
            let mut off = 0_f64;
            for i in -120..=120 {
                for j in -60..=60 {
                    let [a, b] = [i, j].map(|v| f64::from(v) * 0.001);
                    let away = true_shape(a, b);
                    // Its corners are cut by less than a step.
                    let corner = name == "box" && (cos * a + sin * b).abs() > 0.09;
                    if away.abs() < 0.006 && !corner {
                        let p = sampled.at(a, b).expect("it is near");
                        off = off.max((f64::from(p.away) - away).abs());
                    }
                }
            }
            assert!(off < 3e-4, "{name}: the outline is {:.2} mm off", 1e3 * off);
        }
    }
}
