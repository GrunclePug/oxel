use super::array::*;
use super::{
    grow::grow,
    mesh::path,
    pictures::{BARK, LEAVES},
    *,
};
use crate::{math::DVec3, species::*};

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

/// Three ages of each species twice, one that is thin and one that is stout for its height,
/// and one that grew alone.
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
            all.push((Tree::alone(kind, 0.3), 7));
            all.extend([3, 4].map(|odd| (Tree::aged(kind, 60.), odd)));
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

/// Whether a second leader leaves the stem near there.
fn fork(stand: &Stand, y: f64) -> bool {
    stand.forks().is_some_and(|[from, _]| (y - from).abs() < 1.)
}

/// One is forked and one is crooked, where chance made them so, and small ones never are.
#[test]
fn some_trees_have_two_tops_or_a_kink() {
    for kind in [&SPRUCE, &PINE, &BIRCH, &OAK] {
        let tree = Tree::aged(kind, 60.);
        let of = |looks| Stand::new(&tree, looks);
        for plain in 0..3 {
            assert!(of(plain).forks().is_none());
        }
        let forked = of(3);
        let [from, to] = forked.forks().expect("a fork");
        assert!(
            from > 0. && to > 0.8 * tree.height,
            "{} {from} {to}",
            kind.name
        );
        let apart = |y| norm(sub(forked.stem(y), forked.second(y)));
        assert!(
            apart(from) < 1e-9 && apart(to) > 2.5 * tree.dbh,
            "{}",
            kind.name
        );
        // It carries its share of the crown.
        let growth = grow(&forked, 0.);
        let on = |second: bool| {
            let limbs = growth.boughs.iter().filter(|b| b.order == 1);
            limbs.filter(|b| (b.parent > 0) == second).count()
        };
        assert!(on(true) > 3 && on(false) > 3, "{}", kind.name);
        // How far the stem strays from the straight line between its ends.
        let strays = |stand: &Stand| {
            let top = stand.stem(tree.height);
            let off = |k: i32| {
                let share = f64::from(k) / 20.;
                norm(sub(stand.stem(share * tree.height), scale(top, share)))
            };
            (0..=20).map(off).fold(0., f64::max)
        };
        let plain = (0..3).map(|k| strays(&of(k))).sum::<f64>() / 3.;
        assert!(strays(&of(4)) > 1.6 * plain, "{} {plain}", kind.name);
        let small = Tree::aged(kind, 6.);
        assert!(small.height > 6. || Stand::new(&small, 3).forks().is_none());
    }
}

/// Wood swells where a limb leaves the stem. On limbs that rise steeply all of that was within
/// the stem once, and they looked stuck on.
#[test]
fn limbs_grow_out_of_collars() {
    for (tree, seed) in trees() {
        let stand = Stand::new(&tree, seed);
        if stand.shrub() || tree.kind.palm > 0. {
            continue;
        }
        let growth = grow(&stand, 0.);
        let limbs = growth.boughs.iter().filter(|b| b.order == 1);
        let (mut all, mut swells) = (0, 0);
        for limb in limbs {
            let (r, stem) = (limb.radii[0], stand::stem_radius(&stand, limb.knots[0].y));
            // One as thick as the stem has no room for it.
            if limb.parent != 0 || r > 0.5 * stem || fork(&stand, limb.knots[0].y) {
                continue;
            }
            let path = path(limb, &stand, Detail::Near);
            let axis = |y: f64| DVec3::from_array(stand.stem(y));
            let outside = path.windows(2).any(|w| {
                // Halfway up the first piece of it that shows.
                let (at, wide) = (w[0].0.midpoint(w[1].0), 0.5 * (w[0].1 + w[1].1));
                let off = (at - axis(at.y)).with_y(0.).length();
                off > stem && wide > 1.1 * r
            });
            // None leaves its place while it swells.
            let (end, last) = (limb.knots[limb.knots.len() - 1], path[path.len() - 1].0);
            assert!(end.distance(last) < 1e-9, "{}", name(&tree));
            (all, swells) = (all + 1, swells + usize::from(outside));
        }
        assert!(
            all == 0 || swells * 10 > all * 8,
            "{}: {swells} of {all} limbs",
            name(&tree)
        );
    }
}

/// How much is there at a place on each page of leaves, 512 places wide.
fn covers(page: u8, [u, v]: [f32; 2]) -> bool {
    use std::sync::OnceLock;
    const WIDE: usize = 512;
    static READ: OnceLock<Vec<Vec<bool>>> = OnceLock::new();
    let all = READ.get_or_init(|| {
        let read = |page: &pictures::Page| {
            let relief = image::load_from_memory(page.relief).expect("a picture");
            let relief = relief.into_rgb8();
            let small = image::imageops::thumbnail(&relief, WIDE as u32, WIDE as u32);
            small.pixels().map(|p| p.0[2] > 127).collect()
        };
        LEAVES.iter().map(|(page, _)| read(page)).collect()
    });
    let at = |t: f32| ((t * WIDE as f32) as usize).min(WIDE - 1);
    all[usize::from(page)][at(v) * WIDE + at(u)]
}
/// Area that a mesh hides, seen level from a direction, m². Leaves hide what their pictures
/// do.
fn hidden(parts: &[Part], angle: f32, cell: f32) -> f64 {
    let (s, c) = angle.sin_cos();
    let mut seen = std::collections::HashSet::new();
    for part in parts {
        let cut = matches!(part.material.surface, Surface::Leaf | Surface::Twigs);
        let page = part.material.pages.filter(|_| cut);
        for f in part.indices.chunks(3) {
            let v = [0, 1, 2].map(|k| part.vertices[f[k] as usize]);
            let [a, b, d] = v.map(|v| {
                let [x, y, z] = v.position;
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
                    let m = (q[0] * (d[1] - a[1]) - q[1] * (d[0] - a[0])) / area;
                    let n = ((b[0] - a[0]) * q[1] - (b[1] - a[1]) * q[0]) / area;
                    if m < 0. || n < 0. || m + n > 1. {
                        continue;
                    }
                    let on =
                        [0, 1].map(|k| (1. - m - n) * v[0].uv[k] + m * v[1].uv[k] + n * v[2].uv[k]);
                    if page.is_none_or(|p| covers(p[0], on)) {
                        seen.insert((x, y));
                    }
                }
            }
        }
    }
    seen.len() as f64 * (cell * cell) as f64
}

/// Nothing lies on the ground around a tree like a star of spikes.
#[test]
fn roots_go_into_the_ground_while_they_are_thick() {
    for kind in [&SPRUCE, &PINE, &BIRCH, &OAK] {
        for years in [30., 60., 120.] {
            let tree = Tree::aged(kind, years);
            for seed in 0..6 {
                let parts = mesh(&tree, seed, Detail::Near, SUMMER);
                let bark = parts.iter().find(|p| p.material.surface == Surface::Bark);
                let bark = bark.expect("it has a stem");
                let far = |p: V3| p[0].hypot(p[2]) / tree.dbh;
                let until = if kind.shape == "spruce" { 6.4 } else { 2.3 };
                let low = bark.vertices.iter().map(|v| v.position.map(f64::from));
                for p in low.filter(|p| p[1] < 0.5 * tree.dbh && far(*p) > 1.35) {
                    let high = p[1] / tree.dbh;
                    assert!(
                        high < 0.25 && (far(p) < until || high < 0.),
                        "{} of {years} years: {high:.2} up at {:.2} diameters",
                        kind.name,
                        far(p)
                    );
                }
            }
        }
    }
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
        let snag = tree.died(9.).snapped(0.3);
        for tree in [tree, tree.died(5.), tree.died(14.), snag] {
            // Snow bends boughs, and some then have no room for a branch.
            let stand = Stand::new(&tree, seed);
            let limbs = [0., 1.].map(|laden| grow(&stand, laden).boughs.len());
            let limbs = limbs[0].max(limbs[1]);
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
                            let limb = v.limb as usize;
                            assert!(limb < limbs || v.limb >= SECOND, "{what}");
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
        for kind in [&SPRUCE, &PINE, &BIRCH, &OAK, &HAZEL, &PALM] {
            let tree = Tree::aged(kind, 50.);
            let parts = plate(&Plate::new(&tree, 3, 1.5, 0.8), detail);
            let count = triangles(&parts);
            assert!(count <= detail.budget(), "plate of {}: {count}", kind.name);
            parts.iter().for_each(|part| sound(part, kind.name));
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
        let stand = Stand::new(&tree, seed);
        for detail in DETAILS {
            let (mut out, mut high, mut low) = (0f64, 0f64, f64::MAX);
            let parts = mesh(&tree, seed, detail, SUMMER);
            let leaves = parts.iter().filter(|p| p.material.surface == Surface::Leaf);
            for v in leaves.flat_map(|p| &p.vertices) {
                let [x, y, z] = v.position.map(|x| x as f64);
                // It lies around its stems, wherever they lean and fork.
                let [a, b] = stand.aside([x, y, z]);
                out = out.max(a.hypot(b));
                high = high.max(y);
                low = low.min(y);
            }
            let long = tree.crown_length();
            let out = out / (0.5 * tree.crown_width()) - 1.;
            let over = (high - tree.crown_top()) / long;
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
        if stand.shrub() {
            continue;
        }
        // The rings of the stem come first and hang at their own height.
        let bark = &mesh(&tree, seed, Detail::Near, WINTER)[0].vertices;
        let y = bark
            .iter()
            .map(|v| v.hangs)
            .find(|y| *y > 0.35 * tree.height as f32);
        let ring = bark.iter().filter(|v| v.limb == 0 && Some(v.hangs) == y);
        let x: Vec<f32> = ring.map(|v| v.position[0]).collect();
        let wide =
            x.iter().fold(f32::MIN, |a, b| a.max(*b)) - x.iter().fold(f32::MAX, |a, b| a.min(*b));
        let should = tree.diameter(y.expect("a ring") as f64);
        assert!(
            (wide as f64 / should - 1.).abs() < 0.1,
            "{}: {wide} for {should}",
            name(&tree)
        );
        let growth = grow(&stand, 0.);
        for (i, b) in growth.boughs.iter().enumerate().skip(1) {
            let foot = b.knots[0];
            if b.order == 1 {
                assert_eq!(b.carrier, i);
                let on = if b.parent == 0 {
                    stand.stem(foot.y)
                } else {
                    stand.second(foot.y)
                };
                let off = foot.distance(DVec3::from_array(on));
                assert!(off < 1e-6, "{}: {off}", name(&tree));
                let stem = tree.diameter(foot.y).max(0.02);
                assert!(
                    2. * b.radii[0] <= 1.3 * stem,
                    "{}: {} on {stem}",
                    name(&tree),
                    b.radii[0]
                );
            }
            assert!(b.parent < i && b.radii.is_sorted_by(|a, b| a >= b));
        }
    }
}

/// The limbs of a species leave its stem as they do in nature, degrees over the level, and
/// its crown starts where the tree says.
#[test]
fn species_have_their_own_limbs() {
    let lifts = |kind, years, from: f64, to: f64| {
        let tree = Tree::aged(kind, years);
        let mut all = vec![];
        for seed in 0..6 {
            for b in grow(&Stand::new(&tree, seed), 0.).boughs.iter().skip(1) {
                let up = (b.knots[0].y - tree.crown_base()) / tree.crown_length();
                if b.order == 1 && !b.dead && (from..to).contains(&up) {
                    // Over its first third.
                    let k = b.knots.len().div_ceil(3).max(1);
                    let way = b.knots[k] - b.knots[0];
                    all.push(way.y.atan2(way.x.hypot(way.z)).to_degrees());
                }
            }
        }
        all.iter().sum::<f64>() / all.len() as f64
    };
    // Lower boughs of spruce hang and upper ones rise (Colin and Houllier 1991).
    assert!((-35. ..-5.).contains(&lifts(&SPRUCE, 90., 0., 0.3)));
    assert!((3. ..50.).contains(&lifts(&SPRUCE, 90., 0.6, 0.9)));
    // 60 to 85 degrees from the stem (Mäkinen and Colin 1998).
    assert!((0. ..32.).contains(&lifts(&PINE, 90., 0., 0.6)));
    assert!((30. ..65.).contains(&lifts(&BIRCH, 60., 0., 0.7)));
    // 45 to 80 degrees from the stem.
    assert!((8. ..45.).contains(&lifts(&OAK, 120., 0., 0.6)));
    let canes = |years| Stand::new(&Tree::aged(&HAZEL, years), 1).canes;
    assert!(canes(6.) >= 8 && canes(20.) > canes(6.) && canes(20.) <= 25);
}

/// A picture on bark meets itself: at the seam both sides show the same place of the page.
#[test]
fn bark_has_no_seam() {
    for (tree, seed) in trees() {
        if tree.kind.name == HAZEL.name {
            continue;
        }
        let bark = &mesh(&tree, seed, Detail::Near, SUMMER)[0];
        let stem = bark.vertices.iter().take_while(|v| v.position[1] >= 0.);
        let stem: Vec<_> = stem.collect();
        let sides = 1 + stem[1..]
            .iter()
            .position(|v| v.position == stem[0].position)
            .expect("the ring closes");
        let pages = bark.material.pages.expect("bark has pages");
        let wide = |page: u8| BARK[usize::from(page)].metres;
        for (page, ring) in [(pages[0], 0), (pages[1], 40 * (sides + 1))] {
            let Some(last) = stem.get(ring + sides) else {
                continue;
            };
            let turns = (last.uv[0] - stem[ring].uv[0]) / wide(page);
            assert!(
                (turns - turns.round()).abs() < 0.01,
                "{}: {turns} pages around",
                name(&tree)
            );
        }
        // Up the stem it never jumps.
        for w in stem.chunks(sides + 1).collect::<Vec<_>>().windows(2) {
            if w[1].len() == sides + 1 && w[1][0].hangs > w[0][0].hangs {
                let rises = w[1][0].uv[1] - w[0][0].uv[1];
                let high = w[1][0].hangs - w[0][0].hangs;
                // Around a thin top the picture shrinks to a quarter, and so it does along it.
                assert!(
                    rises >= 0. && rises < 4.1 * high + 1e-3,
                    "{rises} on {high}"
                );
            }
        }
    }
}

/// From the foot of the stem one gets to every leaf along wood.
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

/// Cushions of snow lie on what looks up, and a far tree is as white as a near one.
#[test]
fn snow_whitens_every_level() {
    for kind in [&SPRUCE, &PINE] {
        let tree = Tree::aged(kind, 50.);
        let white = DETAILS.map(|detail| {
            let parts = mesh(&tree, 2, detail, SNOWED);
            let above = |snow: bool| {
                let some = parts.iter().filter(|p| {
                    let is = p.material.surface;
                    is == if snow { Surface::Snow } else { Surface::Leaf }
                });
                let some: Vec<Part> = some.cloned().collect();
                hidden(&some, 0.6, 0.05)
            };
            above(true) / above(false)
        });
        println!("{}: snow over leaves {white:.2?}", kind.name);
        assert!(white.iter().all(|w| *w > 0.25));
        assert!((white[2] / white[0] - 1.).abs() < 0.35, "{white:?}");
        // None is made for a summer.
        let summer = mesh(&tree, 2, Detail::Near, SUMMER);
        assert!(summer.iter().all(|p| p.material.surface != Surface::Snow));
    }
}

/// The far view of a wood has the colour of its leaves.
#[test]
fn a_wood_from_above_has_the_colour_of_its_page() {
    let light = |v: u8| (f64::from(v) / 255.).powf(2.2);
    for ((page, cards), (shape, means)) in LEAVES.iter().zip(above::MEANS) {
        assert_eq!(page.name, shape);
        let read = |bytes| {
            let picture = image::load_from_memory(bytes).expect("a picture");
            picture.into_rgb8()
        };
        let (colour, relief) = (read(page.colour), read(page.relief));
        for (kind, mean) in [pictures::Kind::Leafy, pictures::Kind::Bare]
            .into_iter()
            .zip(means)
        {
            let (mut sum, mut count) = ([0.; 3], 0.);
            for card in cards.iter().filter(|c| c.kind == kind) {
                let [left, top, right, bottom] =
                    card.at.map(|v| (v * colour.width() as f32) as u32);
                for (x, y) in (top..bottom).flat_map(|y| (left..right).map(move |x| (x, y))) {
                    if relief.get_pixel(x, y).0[2] > 127 {
                        sum = add(sum, colour.get_pixel(x, y).0.map(light));
                        count += 1.;
                    }
                }
            }
            for k in 0..3 {
                let is = sum[k] / count;
                assert!(
                    count == 0. || (is - f64::from(mean[k])).abs() < 0.012,
                    "{shape} {kind:?}: {is} for {}",
                    mean[k]
                );
            }
        }
    }
    let green = |kind: &Species, winter| {
        let [red, green, blue] = kind.from_above(winter);
        println!("{} winter {winter}: {:.4?}", kind.name, [red, green, blue]);
        green
    };
    for kind in KINDS {
        assert!((0.01..0.12).contains(&green(kind, false)));
        assert!(green(kind, true) <= green(kind, false));
    }
    assert!(green(&SPRUCE, false) < green(&PINE, false));
    assert!(green(&PINE, false) < green(&BIRCH, false));
}

#[test]
fn coconut_leaves_mature_before_the_trunk_gains_height() {
    // Tall coconut, PROSEA and Pacific Island Agroforestry, see data/GROWTH.md.
    for (years, count, long) in [
        (1., 7..=10, 0.7..=1.6),
        (3., 16..=25, 2.8..=4.2),
        (7., 30..=35, 4.5..=6.),
        (20., 30..=35, 4.5..=6.),
        (55., 30..=35, 4.5..=6.),
    ] {
        let tree = Tree::aged(&PALM, years);
        let open = Tree::lit(&PALM, years, 1.);
        assert_eq!(tree.dbh, open.dbh);
        assert!((0.2..=0.4).contains(&tree.dbh));
        for t in [tree, open] {
            let stand = Stand::new(&t, 2);
            let crown = grow(&stand, 0.);
            let mature = crown.sprigs.iter().map(|f| f.long).fold(0., f64::max);
            let leaves = crown.sprigs.len();
            assert!(
                count.contains(&leaves) && long.contains(&mature),
                "age {years}: {leaves} leaves up to {mature:.2} m"
            );
            assert!(crown.sprigs.iter().all(|f| f.foot.y >= 0.));
            let leaves = mesh(&t, 2, Detail::Near, SUMMER);
            let heights = leaves
                .iter()
                .filter(|p| p.material.surface == Surface::Leaf)
                .flat_map(|p| &p.vertices)
                .map(|v| f64::from(v.position[1]));
            let (low, high) = heights.fold((f64::MAX, 0_f64), |(lo, hi), y| (lo.min(y), hi.max(y)));
            assert!(low > -0.1, "age {years}, blade buried to {low:.2} m");
            assert!(
                (high - t.crown_top()).abs() < 0.18 * mature,
                "age {years}, {high:.2} m"
            );
        }
    }
}

#[test]
fn seedlings_do_not_get_the_crown_of_a_taller_tree() {
    for kind in KINDS.iter().filter(|k| k.palm == 0.) {
        for open in [0., 1.] {
            for years in [1., 2., 4., 6., 10., 16., 25.] {
                let tree = Tree::lit(kind, years, open);
                let ratio = if kind.shape == "hazel" { 1.6 } else { 1.1 };
                assert!(
                    tree.crown_width() <= ratio * tree.height + 0.01,
                    "{} at {years} years is {:.2} m wide by {:.2} m high",
                    kind.name,
                    tree.crown_width(),
                    tree.height
                );
            }
        }
    }
}
