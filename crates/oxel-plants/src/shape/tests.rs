use super::array::*;
use super::{grow::grow, mesh::path, *};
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
