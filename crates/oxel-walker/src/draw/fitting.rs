//! Measure the reduced mesh with the same joint shares and helper bones as the shader.
use super::{
    anchor, palette,
    tests::{bent, rest},
};
use crate::{
    Intent, Person,
    draw::asset::{Asset, Kind, PERSON},
    skeleton::{Placed, Pose},
};
use glam::{IVec3, Vec3};
use oxel_ground::{Column, Domain, Location};
use std::collections::HashMap;

fn poses() -> Vec<(String, Pose)> {
    let mut poses = vec![("bind".into(), rest())];
    let step = 1. / 60.;
    for (name, warm, stride) in [
        ("stand", 90, 0),
        ("run", 110, 6),
        ("crouch", 110, 4),
        ("swim", 880, 12),
    ] {
        let water = name == "swim";
        let mut ground = Domain::new_box(
            move |_: [f64; 2]| Column {
                height: if water { -3.2 } else { 0. },
                water_level: water.then_some(0.),
                hardness: 1.,
                joints: 0.,
                ..Column::default()
            },
            [[-1.5, -2.], [1.5, 17.]],
        );
        let mut man = Person::new(Location::ZERO, 0.);
        for i in 0..=warm + 7 * stride {
            man.intent = Intent {
                go: [
                    0.,
                    if stride > 0 && i > if water { 600 } else { 20 } {
                        1.
                    } else {
                        0.
                    },
                ],
                run: name == "run",
                crouch: name == "crouch",
                ..Intent::default()
            };
            ground.step_among(step, Default::default(), Some(man.at()), &mut [&mut man]);
            if i >= warm && (stride == 0 || (i - warm) % stride == 0) {
                assert_eq!(man.swimming().is_some(), water, "{name}");
                poses.push((format!("{name} {i}"), man.shown().pose()));
            }
        }
    }
    if let Some(path) = std::env::var_os("OXEL_FITTING") {
        let frames: Vec<(String, Vec<Placed>)> =
            serde_json::from_slice(&std::fs::read(path).unwrap()).unwrap();
        poses.extend(frames.into_iter().map(|(name, joints)| {
            (
                name,
                Pose {
                    place: Location::ZERO,
                    joints: joints.try_into().unwrap(),
                },
            )
        }));
    }
    poses
}

/// Distance to a triangle, including the three edges if the perpendicular misses it.
fn gap(p: Vec3, [a, b, c]: [Vec3; 3]) -> f32 {
    let n = (b - a).cross(c - a);
    let edges = [(a, b), (b, c), (c, a)];
    if n.length_squared() > 1e-20
        && edges
            .iter()
            .all(|&(u, v)| n.dot((v - u).cross(p - u)) >= 0.)
    {
        return (p - a).dot(n.normalize()).abs();
    }
    edges
        .into_iter()
        .map(|(u, v)| {
            let d = v - u;
            let t = (p - u).dot(d) / d.length_squared().max(1e-20);
            (u + d * t.clamp(0., 1.)).distance_squared(p)
        })
        .fold(f32::INFINITY, f32::min)
        .sqrt()
}

/// Each cell has the triangles within 25 mm of it. This is only a speedup.
/// Measure a wider gap against the entire jacket so we report its actual size.
#[derive(Default)]
struct Cloth {
    panels: Vec<[Vec3; 3]>,
    cells: HashMap<IVec3, Vec<usize>>,
}

impl Cloth {
    fn cell(p: Vec3) -> IVec3 {
        (p * 25.).floor().as_ivec3()
    }

    fn add(&mut self, tri: [Vec3; 3]) {
        let [a, b, c] = tri;
        let index = self.panels.len();
        self.panels.push(tri);
        let low = Self::cell(a.min(b).min(c) - Vec3::splat(0.025));
        let high = Self::cell(a.max(b).max(c) + Vec3::splat(0.025));
        for x in low.x..=high.x {
            for y in low.y..=high.y {
                for z in low.z..=high.z {
                    self.cells
                        .entry(IVec3::new(x, y, z))
                        .or_default()
                        .push(index);
                }
            }
        }
    }

    fn distance(&self, p: Vec3) -> f32 {
        let nearby = self
            .cells
            .get(&Self::cell(p))
            .into_iter()
            .flatten()
            .map(|&i| gap(p, self.panels[i]))
            .fold(f32::INFINITY, f32::min);
        if nearby <= 0.025 {
            nearby
        } else {
            self.panels
                .iter()
                .map(|&tri| gap(p, tri))
                .fold(f32::INFINITY, f32::min)
        }
    }
}

/// Sample the centre of each snap from directly in front of it. Look along
/// its own normal, including when the wearer leans forward or lies flat.
fn buttons(a: &Asset, fittings: &[[usize; 3]], points: &[Vec3]) -> [f32; 4] {
    use crate::draw::asset::hit;
    let piece = |i: usize| a.points[i].cover[2];
    [1.341, 1.260, 1.161, 1.064].map(|height| {
        let select = |id| {
            fittings
                .iter()
                .filter(|t| {
                    piece(t[0]) == id && (a.points[t[0]].position[1] - height).abs() < 0.036
                })
                .copied()
                .collect::<Vec<_>>()
        };
        let snap = select(3);
        let pins: Vec<_> = snap.iter().flatten().copied().collect();
        assert!(!pins.is_empty(), "missing fastener at {height} m");
        let axis = |k: usize| {
            let compare = |&&i: &&usize, &&j: &&usize| {
                a.points[i].position[k]
                    .total_cmp(&a.points[j].position[k])
                    .then(i.cmp(&j))
            };
            let low = points[*pins.iter().min_by(compare).unwrap()];
            let high = points[*pins.iter().max_by(compare).unwrap()];
            ((low + high) * 0.5, (high - low).normalize())
        };
        let (left, x) = axis(0);
        let (up, y) = axis(1);
        let out = x.cross(y).normalize();
        let centre = (left + up) * 0.5 + 0.04 * out;
        let placed = |tris: Vec<[usize; 3]>| {
            tris.iter()
                .map(|tri| tri.map(|i| points[i]))
                .collect::<Vec<_>>()
        };
        let metal = placed(snap);
        let leather = placed(select(2));
        let mut least = f32::INFINITY;
        for u in -3..=3 {
            for v in -3..=3 {
                if u * u + v * v > 9 {
                    continue;
                }
                let eye = centre + 0.002 * (x * u as f32 + y * v as f32);
                if let (Some((_, brass, _)), Some((_, tab, _))) =
                    (hit(&metal, eye, -out), hit(&leather, eye, -out))
                {
                    least = least.min(1000. * (tab - brass));
                }
            }
        }
        least
    })
}

#[test]
fn the_harness_and_fasteners_follow_the_jacket() {
    let candidate = std::env::var_os("OXEL_FITTING_MESH").map(|p| std::fs::read(p).unwrap());
    let a = Asset::geometry(candidate.as_deref().unwrap_or(PERSON)).unwrap();
    let mut panels = vec![];
    let mut fittings = vec![];
    for part in a.near.parts.iter().filter(|part| part.kind == Kind::Body) {
        let indices = &a.indices[part.indices.start as usize..part.indices.end as usize];
        for tri in indices.as_chunks::<3>().0 {
            let t = tri.map(|i| i as usize);
            match a.points[t[0]].cover[2] {
                1 => panels.push(t),
                2..=9 => fittings.push(t),
                _ => {}
            }
        }
    }
    let mut worn: Vec<usize> = fittings.iter().flatten().copied().collect();
    worn.sort_unstable();
    worn.dedup();
    let mut needed = worn.clone();
    needed.extend(panels.iter().flatten());
    needed.sort_unstable();
    needed.dedup();
    let pins: Vec<_> = needed
        .iter()
        .map(|&i| (i, anchor(a.points[i], &a.heads)))
        .collect();
    let mut points = vec![Vec3::ZERO; a.points.len()];
    // Outside of the web, padding or hardware, including cloth thickness
    // and the small changes in curvature between adjacent triangles, mm.
    let limits = [0., 0., 15., 19., 16., 10., 15., 15., 14., 11.];
    let mut counts = [0; 10];
    let mut worst = [0f32; 10];
    let mut margins = [f32::INFINITY; 4];
    for (name, pose) in poses() {
        let joints = palette(&pose, None, &a.heads);
        for &(i, pin) in &pins {
            points[i] = bent(pin, &joints);
        }
        let mut cloth = Cloth::default();
        for &panel in &panels {
            cloth.add(panel.map(|i| points[i]));
        }
        let mut far = [0f32; 10];
        // Edges can be sewn down and still leave a broad flap bridging
        // the hollow between two folds. Check each triangle's middle too.
        let vertices = worn.iter().map(|&i| (i, points[i]));
        let faces = fittings
            .iter()
            .map(|&[i, j, k]| (i, (points[i] + points[j] + points[k]) / 3.));
        for (i, point) in vertices.chain(faces) {
            let piece = usize::from(a.points[i].cover[2]);
            let distance = cloth.distance(point) * 1000.;
            counts[piece] += 1;
            far[piece] = far[piece].max(distance);
            worst[piece] = worst[piece].max(distance);
        }
        let clearance = buttons(&a, &fittings, &points);
        for (gap, least) in clearance.into_iter().zip(&mut margins) {
            *least = least.min(gap);
        }
        eprintln!(
            "{name} gaps, mm {:.2?} front, mm {clearance:.2?}",
            &far[2..]
        );
    }
    eprintln!(
        "closures, buttons, pads, webbing, tongues, rings, ends, keepers, max mm {:.2?}",
        &worst[2..]
    );
    eprintln!("minimum button clearance, mm {margins:.2?}");
    assert!(
        margins.iter().all(|v| v.is_finite() && *v > 0.),
        "a tab came through a fastener, clearances in mm {margins:.2?}"
    );
    for k in 2..=9 {
        assert!(counts[k] > 0, "missing part {k}");
        assert!(
            worst[k] <= limits[k],
            "part {k} stands {:.2} mm off the jacket",
            worst[k]
        );
    }
}

/// The reference is one permanently dressed asset. Its only openings below
/// the neck lie inside the elastic band and the two hems.
#[test]
fn the_reference_is_complete_and_wears_fitted_shorts() {
    use crate::draw::asset::BODY;
    let body = Asset::geometry(BODY).unwrap();
    for mesh in [&body.near, &body.middle, &body.far] {
        let mut fabrics = 0;
        let mut top = 0f32;
        let mut bottom = 2f32;
        let mut edges = HashMap::new();
        for part in &mesh.parts {
            if !matches!(part.kind, Kind::Body | Kind::Head) {
                continue;
            }
            let indices = &body.indices[part.indices.start as usize..part.indices.end as usize];
            for tri in indices.as_chunks::<3>().0 {
                let points = tri.map(|i| body.points[i as usize]);
                let fabric = points[0].cover[1] == 3;
                if !fabric && points[0].cover[1] != 5 {
                    continue;
                }
                let pos = points.map(|v| Vec3::from(v.position));
                for p in pos {
                    if fabric {
                        top = top.max(p.y);
                        bottom = bottom.min(p.y);
                        fabrics += 1;
                    } else if p.x.abs() < 0.23 {
                        assert!(
                            !(0.797..1.037).contains(&p.y),
                            "skin inside the shorts at {p}"
                        );
                    }
                }
                for [j, k] in [[0, 1], [1, 2], [2, 0]] {
                    let mut pair = [j, k].map(|n| (pos[n] * 1e6).round().as_ivec3().to_array());
                    pair.sort_unstable();
                    *edges.entry((fabric, pair)).or_insert(0) += 1;
                }
            }
        }
        assert!(
            fabrics > 250 && (1.059..1.073).contains(&top) && (0.760..0.774).contains(&bottom),
            "shorts from {bottom} to {top} m"
        );
        let mut gaps = vec![];
        for ((fabric, [a, b]), count) in edges {
            if count != 1 {
                continue;
            }
            let centre = (IVec3::from(a) + IVec3::from(b)).as_vec3() * 0.5e-6;
            let edge = if fabric {
                (centre.y - bottom).abs() < 0.006 || (centre.y - top).abs() < 0.006
            } else {
                centre.x.abs() < 0.245
                    && ((0.78..0.81).contains(&centre.y) || (1.02..1.06).contains(&centre.y))
            };
            if !edge && centre.y < 1.515 {
                gaps.push(centre);
            }
        }
        assert!(
            gaps.is_empty(),
            "{} open edges below the neck, first at {:?}",
            gaps.len(),
            gaps.first()
        );
    }
}

#[test]
fn the_shoulders_elbows_hips_and_knees_keep_their_skin() {
    use crate::{draw::asset::BODY, skeleton::Joint::*};
    let a = Asset::geometry(BODY).unwrap();
    for p in &a.points {
        let skin = anchor(*p, &a.heads);
        assert!(
            skin.joints
                .iter()
                .flatten()
                .all(|&i| usize::from(i) < super::garment::KNEES)
        );
    }
    let mut edges = std::collections::BTreeSet::new();
    for p in a.near.parts.iter().filter(|p| p.kind == Kind::Body) {
        let indices = &a.indices[p.indices.start as usize..p.indices.end as usize];
        for tri in indices.as_chunks::<3>().0 {
            for [from, to] in [[0, 1], [1, 2], [2, 0]] {
                let mut pair = [tri[from] as usize, tri[to] as usize];
                pair.sort_unstable();
                edges.insert(pair);
            }
        }
    }
    let pins: Vec<_> = a.points.iter().map(|&p| anchor(p, &a.heads)).collect();
    let mut points = vec![Vec3::ZERO; pins.len()];
    let zones = [
        UpperArmL, UpperArmR, ForearmL, ForearmR, ThighL, ThighR, ShinL, ShinR,
    ];
    // Very small edges on bevels exaggerate differences in byte weights.
    let patch = zones.map(|j| {
        let centre = Vec3::from(a.heads[j as usize]);
        let patch: Vec<_> = edges
            .iter()
            .filter_map(|&[u, v]| {
                let [p, q] = [u, v].map(|i| Vec3::from(pins[i].position));
                let len = p.distance(q);
                (len > 0.003 && centre.distance(p.midpoint(q)) < 0.115).then_some((u, v, len))
            })
            .collect();
        assert!(patch.len() > 100, "missing skin around {j:?}");
        patch
    });
    let mut worst = [[1f32, 1.]; 8];
    for (name, pose) in poses() {
        let joints = palette(&pose, None, &a.heads);
        for (p, &pin) in points.iter_mut().zip(&pins) {
            *p = bent(pin, &joints);
        }
        for ((area, range), j) in patch.iter().zip(&mut worst).zip(zones) {
            let mut lengths: Vec<_> = area
                .iter()
                .map(|&(u, v, len)| points[u].distance(points[v]) / len)
                .collect();
            lengths.sort_unstable_by(f32::total_cmp);
            // Bound the lower and upper 1% of edge stretches in each separate pose.
            let end = lengths.len() - 1;
            let [low, high] = [lengths[end / 100], lengths[end - end / 100]];
            range[0] = range[0].min(low);
            range[1] = range[1].max(high);
            assert!(
                low > 0.20 && high < 2.6,
                "{name} {j:?} stretches {low}..{high}"
            );
        }
    }
    eprintln!("shoulders, elbows, hips, knees, 1% and 99% edge lengths / rest {worst:.2?}");
}

/// Turn one leg at the hip and bend the knee while the other boot
/// stays planted. Markers on the shipped mesh move with the garment.
fn stride(hip: f64, flex: f64) -> Pose {
    use crate::skeleton::Joint::*;
    use glam::{DQuat, DVec3};
    let mut pose = rest();
    let hp = DVec3::from(pose.joints[ThighL as usize].at);
    let kn = DVec3::from(pose.joints[ShinL as usize].at);
    let leg = DQuat::from_rotation_x(hip);
    let knee = DQuat::from_rotation_x(flex);
    for joint in [ThighL, ShinL, FootL, ToesL] {
        let j = &mut pose.joints[joint as usize];
        let mut p = DVec3::from(j.at);
        let lower = joint != ThighL;
        if lower {
            p = kn + knee * (p - kn);
        }
        j.at = (hp + leg * (p - hp)).to_array();
        j.turn = if lower { leg * knee } else { leg }.to_array();
    }
    pose
}

fn p95(mut distances: Vec<f32>) -> f32 {
    assert!(distances.len() >= 60);
    distances.sort_unstable_by(f32::total_cmp);
    distances[distances.len() * 95 / 100]
}

#[test]
fn a_muddy_cuff_does_not_tug_the_waistband() {
    let a = Asset::geometry(PERSON).unwrap();
    let bones = palette(&stride(-0.9, 0.), None, &a.heads);
    let mut distances = Vec::new();
    for i in a.used(&a.near) {
        let p = a.points[i];
        let [x, y, z] = p.position;
        if x.abs() < 0.26 && z.abs() < 0.23 && (0.95..1.15).contains(&y) && p.cover[2] == 1 {
            let moved = bent(anchor(p, &a.heads), &bones);
            distances.push(moved.distance(Vec3::from(p.position)));
        }
    }
    let peak = distances.iter().copied().fold(0., f32::max);
    let motion = p95(distances);
    eprintln!("jacket p95={motion:.5} m, peak={peak:.5} m");
    assert!(motion < 0.004 && peak < 0.018);
}

#[test]
fn the_trousers_hang_from_the_hips_while_the_knee_folds() {
    use crate::skeleton::Joint::*;
    let a = Asset::geometry(PERSON).unwrap();
    let vertices = a.used(&a.near);
    let shin = ShinL as usize;
    let knee = Vec3::from(a.heads[shin]);
    for (hip, flex) in [(-0.96, 1.35), (0.37, 0.45), (-1.52, 1.84)] {
        let pose = stride(hip, flex);
        let lower = pose.joints[shin];
        let joints = palette(&pose, None, &a.heads);
        let mut band: [Vec<f32>; 4] = std::array::from_fn(|_| Vec::new());
        for &i in &vertices {
            let p = a.points[i];
            let [x, y, z] = p.position;
            if p.cover[1] != 3 || p.cover[2] != 0 || !(0.15..1.05).contains(&y) {
                continue;
            }
            let moved = bent(anchor(p, &a.heads), &joints);
            let rest = Vec3::from(p.position);
            let travel = moved.distance(rest);
            if y > 0.93 {
                band[0].push(travel);
            }
            if x.abs() < 0.08 && y > 0.88 && z < 0. {
                band[1].push(travel);
            }
            if x < -0.05 && y < 0.75 {
                band[2].push(travel);
            }
            if x > 0.05 && (0.20..0.26).contains(&y) {
                let rigid = glam::DVec3::from(lower.at)
                    + glam::DQuat::from_array(lower.turn) * (rest - knee).as_dvec3();
                band[3].push(rigid.as_vec3().distance(moved));
            }
        }
        let [waist, seat, other, cuff] = band.map(p95);
        eprintln!(
            "hip {hip}, knee {flex}, p95 in m, waist {waist:.4}, seat {seat:.4}, planted {other:.4}, cuff {cuff:.4}"
        );
        assert!(waist < 0.009 && seat < 0.025 && other < 0.001 && cuff < 0.015);
    }
}

#[test]
fn the_trouser_seat_is_continuous_across_the_centre_seam() {
    let garment = Asset::geometry(PERSON).unwrap();
    let bones = palette(&stride(-1., 0.), None, &garment.heads);
    let mut worst = 0_f32;
    let mut seen = 0;
    for part in &garment.near.parts {
        for triangle in garment.indices[part.indices.start as usize..part.indices.end as usize]
            .as_chunks::<3>()
            .0
        {
            for k in 0..3 {
                let [a, b] =
                    [triangle[k], triangle[(k + 1) % 3]].map(|i| garment.points[i as usize]);
                if [a, b].iter().any(|p| {
                    p.cover[1] != 3 || p.cover[2] != 0 || !(0.74..0.98).contains(&p.position[1])
                }) || a.position[0] * b.position[0] > 0.
                {
                    continue;
                }
                let edge = Vec3::from(a.position).distance(b.position.into());
                if edge < 0.001 {
                    continue;
                }
                let [x, y] = [a, b].map(|p| bent(anchor(p, &garment.heads), &bones));
                worst = worst.max(x.distance(y) / edge);
                seen += 1;
            }
        }
    }
    eprintln!("{seen} edges crossing the seat seam, longest ratio {worst:.3}");
    assert!(seen > 60 && worst < 3.5);
}

#[test]
fn the_open_knee_and_the_two_faces_of_its_fold() {
    use crate::skeleton::Joint::*;
    let garment = Asset::geometry(PERSON).unwrap();
    let k = ShinL as usize;
    let bones = palette(&stride(0., 1.4), None, &garment.heads);
    let [x, y, z] = garment.heads[k];
    let point = |dy: f32| {
        let mut p = garment.points[0];
        p.position = [x, y + dy, z - 0.08];
        p.cover[1] = 3;
        p.cover[2] = 0;
        p.joints[0] = [k as u8, 0, 0, 0];
        p.weights[0] = [255, 0, 0, 0];
        let anchor = anchor(p, &garment.heads);
        let mut turn = glam::Vec4::ZERO;
        for (&j, &w) in anchor
            .joints
            .iter()
            .flatten()
            .zip(anchor.weights.iter().flatten())
        {
            turn += glam::Vec4::from(bones[j as usize].turn) * f32::from(w);
        }
        let rot = glam::Quat::from_array(turn.normalize().to_array());
        let normal = rot * (-Vec3::Z);
        (normal, bent(anchor, &bones))
    };
    let (a, low) = point(-0.018);
    let (b, peak) = point(0.);
    let (c, high) = point(0.018);
    let raised = (peak - 0.5 * (low + high)).dot(b);
    let slope = (c - a).dot(glam::Quat::from_rotation_x(0.7) * Vec3::Y);
    eprintln!(
        "fold {:.2} mm, opposing normal slope {slope:.3}",
        1000. * raised
    );
    assert!(raised > 0.002 && slope > 0.06);
}

/// A material boundary duplicates both ends of an edge. The two
/// surfaces must still meet after the hips have turned.
#[test]
fn both_sides_of_a_material_seam_stay_together_at_the_waist() {
    let a = Asset::geometry(PERSON).unwrap();
    for (hip, knee) in [(-0.96, 1.35), (0.37, 0.45), (-1.52, 1.84)] {
        let bones = palette(&stride(hip, knee), None, &a.heads);
        let mut edges = HashMap::new();
        let mut count = 0;
        let mut gap = 0_f32;
        for part in &a.near.parts {
            let range = part.indices.start as usize..part.indices.end as usize;
            for tri in a.indices[range].as_chunks::<3>().0 {
                for k in 0..3 {
                    let mut pair = [tri[k], tri[(k + 1) % 3]].map(|i| a.points[i as usize]);
                    if pair.iter().any(|p| !(0.74..1.10).contains(&p.position[1])) {
                        continue;
                    }
                    pair.sort_by_key(|p| p.position.map(f32::to_bits));
                    let key = pair.map(|p| p.position.map(f32::to_bits));
                    if let Some(other) = edges.insert(key, pair) {
                        if pair.map(|p| p.cover[1]) == other.map(|p| p.cover[1]) {
                            continue;
                        }
                        count += 1;
                        for (one, two) in pair.into_iter().zip(other) {
                            let [x, y] = [one, two].map(|p| bent(anchor(p, &a.heads), &bones));
                            gap = gap.max(x.distance(y));
                        }
                    }
                }
            }
        }
        eprintln!(
            "hip {hip} knee {knee}, {count} doubled waist edges, maximum gap {:.3} mm",
            gap * 1000.
        );
        assert!(count >= 60 && gap < 0.00001, "{count} edges, {gap} m");
    }
}
