//! Keep the cover of white snow and the gaps between caps as branches
//! and needles merge. A smaller pile hidden behind a leaf contributes
//! no white to the picture, however large its surface.
use super::{Coat, Corner, Cover, Level, Skin, View, correction, directions, mask, pos};
use oxel_plants::math::{DMat3, DVec3};

const N: usize = 88;
const SLOPE: f64 = 0.36;

fn ratio(a: f64, b: f64) -> f64 {
    ((a + 2.) / (b + 2.)).ln().clamp(-0.9, 0.9)
}

// A level cap seen from one side can hide a branch which shows
// through from the other. The opposing pairs give its tilt.
fn tilt(goal: &[Cover; 4], from: &[Cover; 4], snow: bool) -> DMat3 {
    let count = |c: &Cover| if snow { c.white } else { c.area - c.white };
    let gain = |i: usize| ratio(count(&goal[i]), count(&from[i])).clamp(-0.6, 0.6);
    let adjust = 0.15 * (1. + SLOPE * SLOPE) / (4. * SLOPE);
    let x = (gain(3) - gain(1)) * adjust;
    let z = (gain(2) - gain(0)) * adjust;
    DMat3::from_cols_array(&[0., x, 0., x, 0., z, 0., z, 0.])
}

fn pieces(level: &Level) -> Vec<std::ops::Range<usize>> {
    let mut end: Vec<usize> = (0..level.corners.len()).collect();
    for &face in level.indices.as_chunks::<3>().0 {
        let start = *face.iter().min().expect("triangle") as usize;
        end[start] = end[start].max(*face.iter().max().expect("triangle") as usize);
    }
    let mut pieces = vec![];
    let mut i = 0;
    while i < end.len() {
        let vertex = &level.corners[i];
        if !(vertex.cut || vertex.lies) {
            i += 1;
            continue;
        }
        let start = i;
        let mut last = i;
        while i <= last {
            last = last.max(end[i]);
            i += 1;
        }
        pieces.push(start..i);
    }
    pieces
}

fn adjust(piece: &mut [Corner], by: DMat3) {
    if let [a, b, c] = piece
        && a.lies
    {
        // A pile on a bare twig is a narrow ridge. Give it the
        // section of its neighbours without lengthening the twig.
        let along = pos(c) - pos(a);
        if along.length_squared() < 1e-10 {
            return;
        }
        let old = pos(b);
        let base = pos(a) + along * ((old - pos(a)).dot(along) / along.length_squared());
        let size = (by * along).length() / along.length().max(1e-6);
        let next = base + size * (by * (old - base));
        let delta = next - old;
        b.position = next.as_vec3().to_array();
        b.arm = (DVec3::from(b.arm.map(f64::from)) + delta)
            .as_vec3()
            .to_array();
        return;
    }
    let centre = piece.iter().map(pos).sum::<DVec3>() / piece.len() as f64;
    for c in piece {
        c.position = (centre + by * (pos(c) - centre)).as_vec3().to_array();
        c.arm = (by * DVec3::from(c.arm.map(f64::from)))
            .as_vec3()
            .to_array();
    }
}

pub(in super::super) fn fit(full: &Level, levels: &mut [Level], coats: &[Coat], middle: bool) {
    let Some(leaf) = full.corners.iter().find(|v| v.cut) else {
        return;
    };
    let Some(Skin::Page(n)) = coats[usize::from(leaf.coat)].skin else {
        return;
    };
    let alpha = mask(n as usize);
    let crossed = usize::from(n) == super::LEAVES.len();
    let bare = !full.corners.iter().any(|v| v.lies);
    let dirs = directions().map(|v| if v.y < 0. { -v } else { v });
    let views = dirs.map(|d| View::new(full, d));
    let [x, y, z] = [DVec3::X, DVec3::Y, DVec3::Z];
    let top = [z, x, -z, -x].map(|d| View::new(full, (d * SLOPE + y).normalize()));
    let project = |level: &Level| {
        let mut seen: [Cover; 13] =
            std::array::from_fn(|i| views[i].measure::<true>(level, alpha, N));
        let oblique = top.each_ref().map(|v| v.measure::<true>(level, alpha, N));
        for c in oblique {
            seen[1].area += c.area;
            seen[1].white += c.white;
        }
        (seen, oblique)
    };
    let (mut goal, look) = project(full);
    if bare {
        for g in &mut goal {
            g.area *= 1.035;
        }
    }
    if goal.iter().any(|c| c.area < 4.) {
        return;
    }
    let bounds = super::spread::outline(full, alpha);
    for (k, level) in levels.iter_mut().enumerate() {
        let hold = middle && k == 0;
        let spans = pieces(level);
        let spread = super::spread::Spread::between(level, alpha, &bounds, spans.clone());
        let few = level.until.is_infinite();
        let folded = few && crossed;
        let twigs = spans
            .iter()
            .any(|r| r.len() == 3 && level.corners[r.start].lies);
        // When a crossed pair of needle sprays folds into a single distant
        // card, the silhouette bound stops outer cards from growing back the
        // lost dark foliage area. Measure each dark card's radius from the
        // crown centre so inner cards can carry that dark-area deficit.
        let inner = folded.then(|| {
            let mut sum = DVec3::ZERO;
            let mut count = 0usize;
            for r in &spans {
                let group = &level.corners[r.clone()];
                if !group[0].lies {
                    sum += group.iter().map(pos).sum::<DVec3>() / group.len() as f64;
                    count += 1;
                }
            }
            let mid = if count > 0 {
                sum / count as f64
            } else {
                DVec3::ZERO
            };
            let reach = spans
                .iter()
                .filter(|r| !level.corners[r.start].lies)
                .map(|r| {
                    let group = &level.corners[r.clone()];
                    let centre = group.iter().map(pos).sum::<DVec3>() / group.len() as f64;
                    (centre - mid).length()
                })
                .fold(0_f64, f64::max)
                .max(1e-3);
            (mid, reach)
        });
        let rounds = if folded {
            6
        } else if few {
            4
        } else {
            3
        };
        for _ in 0..rounds {
            let (from, seen) = project(level);
            let fix = |snow| {
                let mut gain: [f64; 13] = std::array::from_fn(|i| {
                    let (mut a, b) = (goal[i], from[i]);
                    if few && !bare {
                        // From overhead a flat pile hides all of the twig
                        // below it. Leave some of the gaps of a full crown.
                        // Folded crossed sprays recover dark area on inner
                        // cards, so they need only a slight extra allowance.
                        let loss = if crossed { 0.035 } else { 0.03 };
                        a.white *= 1. - loss * dirs[i].y.powi(2);
                    } else if twigs {
                        a.white *= 1.025;
                    }
                    let total = ratio(a.area, b.area);
                    if snow {
                        0.84 * ratio(a.white, b.white) + 0.16 * total
                    } else if folded {
                        let share = 0.1;
                        (1. - share) * ratio(a.area - a.white, b.area - b.white) + share * total
                    } else {
                        0.45 * ratio(a.area - a.white, b.area - b.white) + 0.55 * total
                    }
                });
                let avg = gain.iter().sum::<f64>() / gain.len() as f64;
                gain[1] += 0.85 * (gain[1] - avg);
                let mut scale = correction(dirs, gain);
                if few && !bare && !twigs {
                    scale += tilt(&look, &seen, snow);
                }
                scale
            };
            let (white, dark) = (fix(true), fix(false));
            for r in &spans {
                let group = &mut level.corners[r.clone()];
                // Preserve the identical ridge on a bare outer twig when
                // only the inside of the crown is being thinned.
                if hold && group[0].rank == 0. {
                    continue;
                }
                if group[0].lies {
                    adjust(group, white)
                } else if group[0].grows {
                    let by = if let Some((mid, reach)) = inner {
                        let centre = group.iter().map(pos).sum::<DVec3>() / group.len() as f64;
                        let frac = ((centre - mid).length() / reach).clamp(0., 1.);
                        let extra = 1. + 1.5 * (1. - frac);
                        let scaled = DMat3::IDENTITY + (dark - DMat3::IDENTITY) * extra;
                        if scaled.determinant() > 0.25 {
                            scaled
                        } else {
                            dark
                        }
                    } else {
                        dark
                    };
                    adjust(group, by)
                }
            }
            if let Some(ref form) = spread {
                form.align_with_caps(level, hold);
            }
        }
    }
}
