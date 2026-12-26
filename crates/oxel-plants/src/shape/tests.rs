use super::array::*;
use super::*;
use crate::species::*;

const KINDS: [&Species; 7] = [&SPRUCE, &SITKA, &PINE, &BIRCH, &OAK, &HAZEL, &PALM];
const DETAILS: [Detail; 3] = [Detail::Near, Detail::Middle, Detail::Far];
const SUMMER: Dress = Dress {
    leaves: 1.,
    snow: 0.,
};
const WINTER: Dress = Dress {
    leaves: 0.,
    snow: 0.,
};
const SNOWED: Dress = Dress {
    leaves: 1.,
    snow: 0.2,
};

/// Three ages of each species in both variants, and one that is thin and one
/// that is stout for its height.
fn trees() -> Vec<(Tree, u32)> {
    let mut all = vec![];
    for kind in KINDS {
        for (i, years) in [12., 35., 90.].into_iter().enumerate() {
            all.push((Tree::aged(kind, years), i as u32));
            all.push((Tree::aged(kind, years), 10 + i as u32));
        }
        if kind.palm == 0. {
            let t = Tree::aged(kind, 40.);
            all.push((Tree::new(kind, 0.75 * t.dbh, t.height), 5));
            all.push((Tree::new(kind, 1.5 * t.dbh, t.height), 6));
        }
    }
    all
}
fn name(t: &Tree) -> String {
    format!("{} {:.1} m, {:.2} m thick", t.kind.name, t.height, t.dbh)
}
fn triangles(parts: &[Part]) -> usize {
    parts.iter().map(|p| p.indices.len() / 3).sum()
}

/// Area that a mesh hides, seen level from a direction, m².
fn hidden(parts: &[Part], angle: f32, cell: f32) -> f64 {
    let (s, c) = angle.sin_cos();
    let mut seen = std::collections::HashSet::new();
    for part in parts {
        for f in part.indices.chunks(3) {
            let [a, b, d] = [0, 1, 2].map(|k| {
                let [x, y, z] = part.vertices[f[k] as usize].position;
                [(c * x + s * z) / cell, y / cell]
            });
            let area = (b[0] - a[0]) * (d[1] - a[1]) - (b[1] - a[1]) * (d[0] - a[0]);
            if area.abs() < 1e-9 {
                continue;
            }
            let range = |k: usize| {
                let (low, high) = (a[k].min(b[k]).min(d[k]), a[k].max(b[k]).max(d[k]));
                low.floor() as i32..high.ceil() as i32
            };
            for y in range(1) {
                for x in range(0) {
                    let q = [x as f32 + 0.5 - a[0], y as f32 + 0.5 - a[1]];
                    let u = (q[0] * (d[1] - a[1]) - q[1] * (d[0] - a[0])) / area;
                    let v = ((b[0] - a[0]) * q[1] - (b[1] - a[1]) * q[0]) / area;
                    if u >= 0. && v >= 0. && u + v <= 1. {
                        seen.insert((x, y));
                    }
                }
            }
        }
    }
    seen.len() as f64 * (cell * cell) as f64
}

#[test]
fn far_hides_as_much_as_near() {
    let mut wrong = vec![];
    for dress in [SUMMER, WINTER] {
        for (tree, seed) in trees() {
            let evergreen = matches!(tree.kind.shape, "spruce" | "pine" | "palm");
            if dress == WINTER && evergreen {
                continue;
            }
            let cell = (tree.crown_width() / 300.) as f32;
            let [near, middle, far] = DETAILS.map(|d| {
                let parts = mesh(&tree, seed, d, dress);
                [0., 0.8, 1.7, 2.5].map(|a| hidden(&parts, a, cell))
            });
            let share = |a: [f64; 4]| [0, 1, 2, 3].map(|k| a[k] / near[k] - 1.);
            println!(
                "{:<36} leaves {}: near fills {:.2} of its frame, middle {:+.2?}, far {:+.2?}",
                name(&tree),
                dress.leaves,
                near[0] / (tree.crown_width() * tree.crown_length()),
                share(middle),
                share(far)
            );
            if dress == SUMMER && share(far).iter().any(|s| s.abs() > 0.15) {
                wrong.push(name(&tree))
            }
        }
    }
    assert!(wrong.is_empty(), "far differs from near: {wrong:#?}");
}

#[test]
fn far_has_the_colour_of_near() {
    let mut wrong = vec![];
    for (tree, seed) in trees() {
        let [near, far] = [Detail::Near, Detail::Far].map(|detail| {
            let (mut sum, mut all) = ([0f64; 3], 0.);
            for part in mesh(&tree, seed, detail, SUMMER) {
                if part.material.surface != Surface::Leaf {
                    continue;
                }
                for f in part.indices.chunks(3) {
                    let v = [0, 1, 2].map(|k| part.vertices[f[k] as usize]);
                    let p = v.map(|v| v.position.map(|x| x as f64));
                    let area = norm(cross(sub(p[1], p[0]), sub(p[2], p[0])));
                    let c = part.material.colour(&v[1]).map(|x| x as f64);
                    sum = add(sum, scale(c, area));
                    all += area;
                }
            }
            scale(sum, 1. / all)
        });
        let off = |k: usize| far[k] / near[k] - 1.;
        println!("{:<36} far is brighter by {:+.2}", name(&tree), off(1));
        if (0..3).any(|k| off(k).abs() > 0.15) {
            wrong.push(name(&tree))
        }
    }
    assert!(wrong.is_empty(), "far has another colour: {wrong:#?}");
}

fn sound(part: &Part, what: &str) {
    assert!(
        !part.indices.is_empty() && part.indices.len().is_multiple_of(3),
        "{what}"
    );
    let most = *part.indices.iter().max().expect("indices");
    assert!((most as usize) < part.vertices.len(), "{what}");
    for v in &part.vertices {
        let mut all = v.position.iter().chain(&v.normal).chain(&v.uv);
        assert!(all.all(|x| x.is_finite()), "{what}");
        let long = v.normal.iter().map(|x| x * x).sum::<f32>().sqrt();
        assert!((long - 1.).abs() < 1e-3, "{what}: normal of {long}");
        assert!((0. ..=1.).contains(&v.flutter), "{what}");
    }
}
#[test]
fn meshes_are_sound_and_small() {
    for (tree, seed) in trees() {
        for tree in [tree, tree.died(5.)] {
            let limbs = Shape::of(&tree, seed).limbs.len();
            for detail in DETAILS {
                for dress in [SUMMER, WINTER, SNOWED] {
                    let parts = mesh(&tree, seed, detail, dress);
                    let what = format!("{}, {detail:?}, {dress:?}", name(&tree));
                    let count = triangles(&parts);
                    assert!(count <= detail.budget(), "{what}: {count}");
                    for part in &parts {
                        sound(part, &what);
                        let leaf = part.material.surface == Surface::Leaf;
                        assert!(!leaf || tree.dead == 0., "{what}");
                        for v in &part.vertices {
                            assert!((v.limb as usize) < limbs, "{what}");
                            assert!(v.hangs >= 0. && v.hangs <= 1.01 * tree.height as f32);
                            // Or a crown stays behind when its stem falls.
                            let away = f64::from((v.position[1] - v.hangs).abs());
                            let reach = 1.2 * tree.crown_width() + tree.crown_length();
                            assert!(!leaf || away < 0.7 * reach, "{what}: {v:?}");
                        }
                    }
                }
            }
        }
    }
    for detail in DETAILS {
        for part in plate(1.5, 0.8, 3, detail) {
            sound(&part, "plate")
        }
    }
    sound(&wound(0.4, 3), "wound");
}

/// Leaves may reach out of the crown by this share of its radius, and over
/// the top or under the crown by this share of its length.
const MARGIN: f64 = 0.3;
#[test]
fn a_crown_keeps_to_its_size() {
    let mut wrong = vec![];
    for (tree, seed) in trees() {
        for detail in DETAILS {
            let (mut out, mut high, mut low) = (0f64, 0f64, f64::MAX);
            let parts = mesh(&tree, seed, detail, SUMMER);
            let leaves = parts.iter().filter(|p| p.material.surface == Surface::Leaf);
            for v in leaves.flat_map(|p| &p.vertices) {
                let [x, y, z] = v.position.map(|x| x as f64);
                out = out.max(x.hypot(z));
                high = high.max(y);
                low = low.min(y);
            }
            let long = tree.crown_length();
            let out = out / (0.5 * tree.crown_width()) - 1.;
            let over = (high - tree.height) / long;
            let under = (tree.height - long - low) / long;
            println!(
                "{:<36} {detail:?}: out by {out:+.2}, over by {over:+.2}, under by {under:+.2}",
                name(&tree)
            );
            if out.max(over).max(under) > MARGIN {
                wrong.push((name(&tree), detail))
            }
        }
    }
    assert!(wrong.is_empty(), "too large: {wrong:#?}");
}

#[test]
fn limbs_sit_on_a_stem_as_thick_as_the_tree() {
    for (tree, seed) in trees() {
        let stand = Stand::new(&tree, seed);
        if !stand.shrub() {
            // The rings of the stem come first and hang at their own height.
            let bark = &mesh(&tree, seed, Detail::Near, WINTER)[0].vertices;
            let y = bark
                .iter()
                .map(|v| v.hangs)
                .find(|y| *y > 0.35 * tree.height as f32);
            let ring = bark.iter().filter(|v| v.limb == 0 && Some(v.hangs) == y);
            let x: Vec<f32> = ring.map(|v| v.position[0]).collect();
            let wide = x.iter().fold(f32::MIN, |a, b| a.max(*b))
                - x.iter().fold(f32::MAX, |a, b| a.min(*b));
            let should = tree.diameter(y.expect("a ring") as f64);
            assert!(
                (wide as f64 / should - 1.).abs() < 0.1,
                "{}: {wide} for {should}",
                name(&tree)
            );
        }
        for (i, l) in stand.shape.limbs.iter().enumerate() {
            if stand.carrier[i] as usize == i && i > 0 && l.from[1] > 0.03 {
                let ([foot, _], [r, _]) = stand.limb(i);
                let off = norm(sub(foot, stand.stem(foot[1])));
                assert!(off < 0.03 * tree.height, "{}: {off}", name(&tree));
                let stem = tree.diameter(foot[1]).max(0.02);
                assert!(2. * r <= 1.3 * stem, "{}: {r} on {stem}", name(&tree));
            }
        }
    }
}

/// From the foot of the stem one gets to every leaf along wood. The shapes leave the
/// thinnest wood out, so most clusters begin 0.2 m from their limb and some 1.3 m.
#[test]
fn no_leaf_hangs_in_the_air() {
    use std::collections::HashSet;
    const CELL: f64 = 0.05;
    let cell = |p: V3| p.map(|v| (v / CELL).floor() as i32);
    let around = |[x, y, z]: [i32; 3]| {
        (0..27).map(move |i| [x + i % 3 - 1, y + i / 3 % 3 - 1, z + i / 9 - 1])
    };
    let mut wrong = vec![];
    for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL] {
        for years in [12., 35., 90.] {
            for (seed, dress) in [(0, SUMMER), (4, SNOWED)] {
                let tree = Tree::aged(kind, years);
                let parts = mesh(&tree, seed, Detail::Near, dress);
                let corners = |part: &Part, f: &[u32]| {
                    [0, 1, 2].map(|k| part.vertices[f[k] as usize].position.map(f64::from))
                };
                let of = |s: &[Surface]| {
                    let some = parts.iter().filter(|p| s.contains(&p.material.surface));
                    some.flat_map(|p| p.indices.chunks(3).map(move |f| corners(p, f)))
                        .collect::<Vec<_>>()
                };
                // Cells that wood goes through.
                let mut wood = HashSet::new();
                for p in of(&[Surface::Bark, Surface::Twig]) {
                    for k in 0..3 {
                        let way = sub(p[(k + 1) % 3], p[k]);
                        let steps = (norm(way) / (0.6 * CELL)).ceil() as usize;
                        wood.extend(
                            (0..=steps).map(|i| {
                                cell(add(p[k], scale(way, i as f64 / steps.max(1) as f64)))
                            }),
                        );
                    }
                }
                let mut next: Vec<_> = wood.iter().copied().filter(|c| c[1] <= 0).collect();
                let mut held: HashSet<_> = next.iter().copied().collect();
                while let Some(c) = next.pop() {
                    for n in around(c) {
                        if wood.contains(&n) && held.insert(n) {
                            next.push(n)
                        }
                    }
                }
                // The first two corners of a card are its foot, and its first triangle has both.
                let leaves: Vec<[V3; 3]> = parts
                    .iter()
                    .filter(|p| p.material.surface == Surface::Leaf)
                    .flat_map(|p| {
                        let feet = p.vertices.iter().zip(&p.vertices[1..]);
                        feet.zip(0_u32..)
                            .filter(|(_, i)| p.starts(*i))
                            .map(|((a, b), _)| {
                                [a.position, b.position, a.position].map(|p| p.map(f64::from))
                            })
                    })
                    .collect();
                let hangs = |p: &&[V3; 3]| {
                    let foot = scale(add(p[0], p[1]), 0.5);
                    !around(cell(foot)).any(|n| held.contains(&n))
                };
                let free = leaves.iter().filter(hangs).count();
                println!("{:<36} {free} of {} hang free", name(&tree), leaves.len());
                if free * 200 > leaves.len() {
                    wrong.push((name(&tree), free))
                }
            }
        }
    }
    assert!(wrong.is_empty(), "leaves in the air: {wrong:#?}");
}

#[test]
fn a_tree_is_the_same_every_time_and_neighbours_differ() {
    let tree = Tree::aged(&BIRCH, 40.);
    let of = |seed| mesh(&tree, seed, Detail::Near, SUMMER);
    assert!(of(3) == of(3));
    assert!(of(3) != of(4));
}

#[test]
fn building_takes_a_few_milliseconds() {
    for kind in KINDS {
        let tree = Tree::aged(kind, 60.);
        // Reads the files once.
        Shape::of(&tree, 1);
        for detail in DETAILS {
            let start = std::time::Instant::now();
            let count: usize = (0..50)
                .map(|s| triangles(&mesh(&tree, s, detail, SUMMER)))
                .sum();
            println!(
                "{:<14} {detail:?}: {} triangles in {:.2} ms",
                kind.name,
                count / 50,
                start.elapsed().as_secs_f64() * 1e3 / 50.
            );
        }
    }
}
