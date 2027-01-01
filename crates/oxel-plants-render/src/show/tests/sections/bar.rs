use super::*;
use oxel_plants::forest::{Cut, Cuts};

/// Where a ray first meets the two sides of a slot. Count actual hits,
/// including duplicates if a cap covers another cap.
fn hits(parts: &[Part], origin: DVec3, way: DVec3) -> Vec<(f64, Surface)> {
    let mut result = vec![];
    for part in parts {
        let surface = part.material.surface;
        if !matches!(surface, Surface::Rings | Surface::Bark | Surface::Wood) {
            continue;
        }
        for face in triangles(part).filter(|f| f[0].limb == 0) {
            let [a, b, c] = face.map(point);
            let (u, v) = (b - a, c - a);
            let n = u.cross(v);
            let det = n.dot(way);
            if det.abs() < 1e-14 {
                continue;
            }
            let d = origin - a;
            let i = d.cross(v).dot(way) / det;
            let j = u.cross(d).dot(way) / det;
            if i >= 0. && j >= 0. && i + j <= 1. {
                result.push((-d.dot(n) / det, surface));
            }
        }
    }
    result.sort_by(|a, b| a.0.total_cmp(&b.0));
    result
}

fn marks(parts: &[Part], probe: DVec3) -> Vec<f64> {
    hits(parts, probe, DVec3::Y)
        .into_iter()
        .filter_map(|(y, s)| (s == Surface::Rings).then_some(y))
        .collect()
}

fn near(found: &[f64], wanted: &[f64]) {
    assert_eq!(found.len(), wanted.len(), "{found:?} at {wanted:?}");
    for (&a, &b) in found.iter().zip(wanted) {
        assert!((a - b).abs() < 1e-5, "{found:?} at {wanted:?}");
    }
}

fn fixture(kind: &'static oxel_plants::Species, diameter: f64) -> ([Drawn; 3], Cuts, DVec3, f64) {
    let tree = Tree::new(kind, diameter, 17.);
    let [mut stump, mut log, mut whole] = staged();
    let mut stems = [&mut stump, &mut log, &mut whole];
    for p in &mut stems {
        p.tree = tree;
        p.looks = 2;
        p.links[0].span = match p.ends {
            [Edge::Grown, Edge::Sawn] => [0., 0.8],
            [Edge::Sawn, Edge::Grown] => [0.8, tree.height],
            _ => [0., tree.height],
        };
    }
    let width = tree.diameter(0.8);
    let centre = Bow::new(&tree, 2).at(false, 0.8);
    let lower = Cut {
        height: 0.8,
        way: [1., 0.],
        climbs: 0.,
        bank: 0.08,
        depth: width * 0.25,
        kerf: 0.009,
        ..Cut::default()
    };
    let upper = Cut {
        height: lower.height + 1.3 * lower.depth,
        climbs: -1.3,
        ..lower
    };
    let back = Cut {
        height: lower.height + 0.05 * width,
        way: [-1., 0.],
        depth: width * 0.65,
        bank: -lower.bank,
        ..lower
    };
    let cuts = Cuts {
        notch: [Some(lower), Some(upper)],
        back: Some(back),
        open: true,
    };
    ([stump, log, whole], cuts, centre, width)
}

#[test]
fn the_bar_removes_only_the_wood_it_passes_through() {
    let ([_, _, mut stem], cuts, centre, width) = fixture(&PINE, 0.43);
    let draw = |p: &Drawn| p.mesh(Detail::Near, SUMMER);
    let mut cut = cuts.notch[0].unwrap();
    cut.climbs = 0.11;
    cut.other = Some([0.13 * width, 0.42 * width]);
    stem.cuts.notch[0] = Some(cut);
    let geometry = draw(&stem);
    let sample = |s: f64, t: f64| centre + DVec3::new(s - 0.5 * width, 0., t);
    let half = 0.5 * cut.kerf * (1. + cut.climbs.powi(2) + cut.bank.powi(2)).sqrt();
    for (f, g, open) in [
        (0.17, 0.07, true),
        (0.29, 0.07, false),
        (0.11, -0.07, false),
        (0.36, -0.07, true),
        (0.51, -0.07, false),
    ] {
        let (s, t) = (f * width, g * width);
        let y = cut.height + s * cut.climbs + t * cut.bank;
        let ends = [y - half, y + half];
        near(
            &marks(&geometry, sample(s, t)),
            if open { &ends } else { &[] },
        );
    }
    let along = DVec3::new(1., cut.climbs, 0.);
    let t = width * 0.037;
    let mouth = sample(0., t).with_y(cut.height + cut.bank * t);
    let at = hits(&geometry, mouth, along);
    assert_eq!(at[0].1, Surface::Wood, "{at:?}");
    near(&[at[0].0], &[cut.depth]);
    let old = stem.form();
    stem.cuts.notch[0].as_mut().unwrap().depth += 0.0005;
    assert_ne!(old, stem.form());
    near(
        &[hits(&draw(&stem), mouth, along)[0].0],
        &[cut.depth + 0.0005],
    );
}

#[test]
fn opening_the_notch_leaves_matching_sawn_faces_and_a_torn_hinge() {
    for (kind, diameter) in [(&SPRUCE, 0.18), (&PINE, 0.32), (&BIRCH, 0.48), (&OAK, 0.78)] {
        let ([mut stump, mut log, mut tree], cuts, centre, width) = fixture(kind, diameter);
        let t = 0.031 * width;
        let at = |s| centre + DVec3::new((s - 0.5) * width, 0., t);
        let draw = |p: &Drawn| p.mesh(Detail::Near, SUMMER);
        let lower = cuts.notch[0].unwrap();
        let upper = cuts.notch[1].unwrap();
        let rear = cuts.back.unwrap();
        let y = |bar: Cut, p: DVec3| {
            let c = Bow::new(&tree.tree, tree.looks).at(false, bar.height);
            let s = bar.way[0] * (p.x - c.x) + 0.5 * tree.tree.diameter(bar.height);
            let h = bar.height + s * bar.climbs + bar.bank * bar.way[0] * (p.z - c.z);
            let half = bar.kerf * 0.5 * (1. + bar.climbs.powi(2) + bar.bank.powi(2)).sqrt();
            [h - half, h + half]
        };
        let (front, back) = (at(0.14), at(0.74));
        let [a, b] = y(lower, front);
        let [c, d] = y(upper, front);
        let [e, f] = y(rear, back);
        tree.cuts = Cuts {
            open: false,
            ..cuts
        };
        near(&marks(&draw(&tree), front), &[a, b, c, d]);
        tree.cuts = cuts;
        let open = draw(&tree);
        near(&marks(&open, front), &[a, d]);
        near(&marks(&open, back), &[e, f]);
        stump.end_cuts[1] = cuts;
        log.end_cuts[0] = cuts;
        for (piece, faces) in [(stump, [a, e]), (log, [d, f])] {
            let halves = draw(&piece);
            near(&marks(&halves, front), &[faces[0]]);
            near(&marks(&halves, back), &[faces[1]]);
            let hinge = hits(&halves, at(0.30), DVec3::Y);
            assert!(hinge.iter().any(|&(_, s)| s == Surface::Wood), "{hinge:?}");
            assert!(hinge.iter().all(|&(_, s)| s != Surface::Rings), "{hinge:?}");
            // The tear must have relief, strictly between the two cuts.
            let away = if piece.ends[0] == Edge::Sawn { -1. } else { 1. };
            let rear_centre = Bow::new(&piece.tree, piece.looks).at(false, rear.height);
            let heel = centre.x - 0.5 * width + lower.depth;
            let toe = rear_centre.x + 0.5 * piece.tree.diameter(rear.height) - rear.depth;
            let mut torn = 0;
            for v in halves
                .iter()
                .filter(|p| p.material.surface == Surface::Wood)
                .flat_map(|p| &p.vertices)
            {
                let p = point(*v);
                if v.hangs == 0.8 && away * (p.y - 0.8) > 0.001 * width {
                    assert!(
                        p.x >= heel - 1e-5 && p.x <= toe + 1e-5,
                        "{p:?} outside {heel}..{toe}"
                    );
                    torn += 1;
                }
            }
            assert!(
                torn > 0,
                "missing torn fibres for {} on end {away}",
                kind.shape
            );
        }
    }
}

/// The distant bark is triangular. Check both sides of its *actual*
/// silhouette, including where the same ray still hits the near tree.
fn check_buck([stem, heel, tip]: [&Drawn; 3], slot: [f64; 2], cross: impl Fn(f64) -> DVec3) {
    for level in [Detail::Near, Detail::Middle, Detail::Far, Detail::Distant] {
        let bark = shape::mesh(&stem.tree, stem.looks, level, SUMMER);
        let [whole, stub, log] = [stem, heel, tip].map(|p| p.mesh(level, SUMMER));
        let mut through = 0;
        for r in [
            -1., -0.4, 0.15, 0.211, 0.31, 0.33, 0.472, 0.55, 0.651, 0.72, 0.83, 1.4, 2.5,
        ] {
            let p = cross(r);
            let [lower, upper] = slot.map(|h| {
                hits(&bark, p.with_y(h), DVec3::X)
                    .iter()
                    .filter(|&&(d, s)| d > 0. && s == Surface::Bark)
                    .count()
                    % 2
                    == 1
            });
            let mut both = Vec::new();
            if lower {
                both.push(slot[0]);
            }
            if upper {
                both.push(slot[1]);
            }
            through += usize::from(lower && upper);
            near(&marks(&whole, p), &both);
            near(&marks(&stub, p), if lower { &slot[..1] } else { &[] });
            near(&marks(&log, p), if upper { &slot[1..] } else { &[] });
        }
        assert!(
            (2..=11).contains(&through),
            "{level:?}, {through} interior pairs"
        );
        for part in stub.iter().chain(&log) {
            if part.material.surface == Surface::Wood {
                let area: f64 = triangles(part)
                    .map(|t| {
                        let [a, b, c] = t.map(point);
                        (b - a).cross(c - a).length() / 2.
                    })
                    .sum();
                assert!(area < 1e-8, "{level:?} leaves {area} m² of torn wood");
            }
        }
    }
}

#[test]
fn a_bucked_log_has_one_flat_face_and_no_hinge() {
    let ([mut heel, mut tip, mut stem], cuts, centre, width) = fixture(&BIRCH, 0.36);
    // The teeth approach the same plane from opposite sides of the log.
    let first = Cut {
        bank: 0.,
        depth: 0.32 * width,
        ..cuts.notch[0].unwrap()
    };
    let second = Cut {
        way: [-1., 0.],
        depth: width - first.depth,
        ..first
    };
    let mut relief = Cuts {
        notch: [Some(first), None],
        ..Cuts::default()
    };
    let p = |r: f64| centre + DVec3::new((r - 0.5) * width, 0., 0.061 * width);
    let slot = [
        first.height - first.kerf / 2.,
        first.height + first.kerf / 2.,
    ];
    stem.cuts = relief;
    let wood = stem.mesh(Detail::Near, SUMMER);
    near(&marks(&wood, p(0.22)), &slot);
    near(&marks(&wood, p(0.58)), &[]);
    relief.back = Some(second);
    stem.cuts = relief;
    heel.end_cuts[1] = relief;
    tip.end_cuts[0] = relief;
    check_buck([&stem, &heel, &tip], slot, p);
}

#[test]
fn a_tree_that_snaps_under_the_saw_keeps_the_tear() {
    let ([mut stump, _, _], mut cuts, centre, width) = fixture(&SPRUCE, 0.28);
    cuts.back = None;
    stump.ends[1] = Edge::Torn;
    stump.end_cuts[1] = cuts;
    let parts = stump.mesh(Detail::Near, SUMMER);
    let at = |f| centre + DVec3::new((f - 0.5) * width, 0., 0.035 * width);
    assert_eq!(marks(&parts, at(0.21)).len(), 1);
    let hanging = hits(&parts, at(0.54), DVec3::Y);
    assert!(
        hanging.iter().any(|&(_, s)| s == Surface::Wood),
        "{hanging:?}"
    );
    assert!(
        hanging.iter().all(|&(_, s)| s != Surface::Rings),
        "{hanging:?}"
    );
}

#[test]
fn a_plunge_ends_at_the_nose_of_the_bar() {
    let ([_, _, mut tree], cuts, centre, width) = fixture(&OAK, 0.63);
    let mut cut = Cut {
        bank: 0.,
        strap: 0.42 * width,
        depth: 0.56 * width,
        ..cuts.notch[0].unwrap()
    };
    let top = cut.height + 0.5 * cut.kerf;
    let bottom = cut.height - 0.5 * cut.kerf;
    let mut was = tree.form();
    for side in [-1., 1.] {
        for (split, tip) in [(false, 0.13), (false, -0.087), (true, 0.13), (true, 0.04)] {
            cut.other = split.then_some([cut.strap, cut.depth]);
            cut.tip = Some([side, side * tip * width]);
            tree.cuts.back = Some(cut);
            let plan = tree.form();
            assert_ne!(plan, was);
            was = plan;
            let parts = tree.mesh(Detail::Near, SUMMER);
            let at = |t| centre + DVec3::new(0.0243 * width, 0., side * t * width);
            near(&marks(&parts, at(0.23)), &[bottom, top]);
            near(&marks(&parts, at(tip - 0.025)), &[]);
            let opposite = marks(&parts, at(-0.21));
            let slot = [bottom, top];
            near(&opposite, if split { &slot } else { &[] });
            let at_nose = hits(&parts, at(0.).with_y(cut.height), DVec3::Z * side);
            assert!(
                at_nose
                    .iter()
                    .any(|&(t, s)| s == Surface::Wood && (t - tip * width).abs() < 1e-5),
                "{at_nose:?}"
            );
        }
    }
}

#[test]
fn an_early_break_keeps_the_upper_slot_on_the_log() {
    let ([mut stump, mut log, _], cuts, centre, d) = fixture(&SPRUCE, 0.35);
    let high = cuts.notch[1].unwrap();
    let slot = Cuts {
        notch: [None, Some(high)],
        ..Cuts::default()
    };
    stump.end_cuts[1] = slot;
    stump.ends[1] = Edge::Torn;
    log.end_cuts[0] = slot;
    log.ends[0] = Edge::Torn;
    let p = centre + DVec3::new(-0.35 * d, 0., 0.037 * d);
    let stump = stump.mesh(Detail::Near, SUMMER);
    assert!(marks(&stump, p).is_empty());
    let top = stump
        .iter()
        .filter(|p| p.material.surface == Surface::Bark)
        .flat_map(|p| p.vertices.iter().filter(|v| v.limb == 0))
        .map(|v| v.position[1])
        .fold(f32::NEG_INFINITY, f32::max);
    assert!(top <= 0.801 && top > 0.79, "stump reaches {top} m");
    let log = log.mesh(Detail::Near, SUMMER);
    let visible = marks(&log, p);
    assert_eq!(visible.len(), 2, "{visible:?}");
    let width = high.kerf * (1. + high.climbs.powi(2) + high.bank.powi(2)).sqrt();
    assert!((visible[1] - visible[0] - width).abs() < 1e-5);
}

#[test]
fn a_supported_log_can_be_cut_through_from_one_side() {
    let ([mut heel, mut tip, mut stem], cuts, centre, d) = fixture(&SPRUCE, 0.46);
    let saw = Cut {
        bank: 0.,
        depth: d,
        ..cuts.notch[0].unwrap()
    };
    let kerf = [saw.height - saw.kerf / 2., saw.height + saw.kerf / 2.];
    let full = Cuts {
        notch: [Some(saw), None],
        ..Cuts::default()
    };
    heel.end_cuts[1] = full;
    tip.end_cuts[0] = full;
    stem.cuts = full;
    check_buck([&stem, &heel, &tip], kerf, |f| {
        centre + DVec3::new((f - 0.5) * d, 0., 0.025 * d)
    });
}
