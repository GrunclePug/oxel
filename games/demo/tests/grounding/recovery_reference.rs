//! Whole-recording reference; future samples are confined to this test.
use super::*;
type Controls = [f64; 8];
type Points = [[DVec3; 4]; 2];
const BOUND: f64 = 0.0295;
const SCALE: f64 = 2.1 / 1.8;

struct Sample {
    frame: Frame,
    legs: [LegReach; 2],
    original: Points,
    planted: [bool; 2],
}

fn controls(g: GroundPose) -> Controls {
    let mut p = [0.0; 8];
    p[0] = g.lowering;
    for i in 0..2 {
        p[2 + 3 * i..5 + 3 * i].copy_from_slice(&g.shape.unwrap().angles[i]);
    }
    p
}

fn pose(s: &Sample, p: Controls) -> GroundPose {
    let mut g = s.frame.ground.unwrap();
    g.lowering = p[0];
    for i in 0..2 {
        g.shape.as_mut().unwrap().angles[i].copy_from_slice(&p[2 + 3 * i..5 + 3 * i]);
    }
    g
}

fn points(s: &Sample, p: Controls) -> Points {
    predicted(s.legs, Some(pose(s, p)))
}

fn local(s: &Sample, p: Controls, c: Points) -> Vec<f64> {
    let mut out = vec![-p[0], p[0] - 0.6, p[1], -p[1]];
    let n = DVec3::new(0.0, 1.0, libm::tan(20f64.to_radians()));
    let rotation = DQuat::from_rotation_y(s.frame.facing);
    let plane = -0.1 + 0.1 / libm::cos(20f64.to_radians());
    for i in 0..2 {
        let alpha = s.legs[i].flex + p[4 + 3 * i];
        out.extend([alpha - std::f64::consts::PI, -alpha - std::f64::consts::PI]);
        if s.planted[i] {
            out.push(-alpha);
            let world = s.frame.origin + rotation * (s.original[i][3] + c[i][3]) * SCALE;
            let error = world.dot(n) - s.original[i][3].y * SCALE - plane;
            out.extend([error - BOUND, -error - BOUND]);
        }
    }
    out
}

fn edge(s: &Sample, c: Points, old_s: &Sample, old: Points) -> Vec<f64> {
    let mut out = Vec::new();
    let rotation = DQuat::from_rotation_y(s.frame.facing);
    let old_rotation = DQuat::from_rotation_y(old_s.frame.facing);
    for i in 0..2 {
        for j in 0..4 {
            out.push(c[i][j].distance(old[i][j]) * SCALE - BOUND);
            let world = s.frame.origin + rotation * (s.original[i][j] + c[i][j]) * SCALE;
            let previous =
                old_s.frame.origin + old_rotation * (old_s.original[i][j] + old[i][j]) * SCALE;
            out.push(world.distance(previous) - 0.1495);
        }
    }
    out
}

fn residual(samples: &[Sample], p: &[Controls]) -> (f64, f64, usize, String) {
    let c: Vec<_> = samples.iter().zip(p).map(|(s, p)| points(s, *p)).collect();
    let mut worst = (0.0_f64, 0.0_f64, 0, String::new());
    for t in 1..samples.len() {
        for (kind, values) in [
            ("local", local(&samples[t], p[t], c[t])),
            ("motion", edge(&samples[t], c[t], &samples[t - 1], c[t - 1])),
        ] {
            for (i, v) in values.into_iter().enumerate() {
                let positive = v.max(0.0);
                worst.1 += positive * positive;
                if v > worst.0 {
                    worst.0 = v;
                    worst.2 = t;
                    worst.3 = format!("{kind}/{i}");
                }
            }
        }
    }
    worst
}

#[test]
fn fixed_turn_exact_rig_continuation() {
    let set = asset_set();
    let skeleton = &set.skeletons[usize::try_from(assets::skeleton::WOMAN.0).unwrap()];
    let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
    let indices = ["l", "r"].map(|side| {
        ["thigh", "calf", "foot", "ball"].map(|name| {
            skeleton
                .bones
                .iter()
                .position(|b| b.name == format!("{name}_{side}"))
                .unwrap()
        })
    });
    let rest = compose(&rig, &rig.rest()).unwrap();
    for offset in [23, 27] {
        let frames = recorded_frames(offset);
        let start = 200 + offset - 1;
        assert_eq!(
            frames.len(),
            420,
            "the complete recorded continuation is required"
        );
        let samples: Vec<_> = frames
            .iter()
            .filter(|f| f.tick >= start)
            .cloned()
            .map(|frame| {
                let bones = compose(
                    &rig,
                    &sample_state(&rig, &set.anims, &frame.state, f64::from(frame.tick)).unwrap(),
                )
                .unwrap();
                let (_, weights) = sample_soles(
                    sole_markers::SOLES,
                    &frame.state,
                    Tick(u64::from(frame.tick)),
                )
                .unwrap();
                let planted = std::array::from_fn(|i| {
                    weights[i] >= 0.7
                        && bones[indices[i][3]].w_axis.y <= rest[indices[i][3]].w_axis.y + 0.005
                });
                Sample {
                    legs: exact_legs(indices, &bones),
                    original: indices.map(|ids| ids.map(|i| bones[i].w_axis.truncate())),
                    frame,
                    planted,
                }
            })
            .collect();
        let mut p: Vec<_> = samples
            .iter()
            .map(|s| controls(s.frame.ground.unwrap()))
            .collect();
        for iteration in 0..100 {
            let before = residual(&samples, &p);
            println!(
                "offline k{offset} iteration {iteration} maximum {} at {} {} loss {}",
                before.0,
                start + u32::try_from(before.2).unwrap(),
                before.3,
                before.1
            );
            if before.0 < 1e-8 {
                break;
            }
            let c: Vec<_> = samples.iter().zip(&p).map(|(s, p)| points(s, *p)).collect();
            let derivatives: Vec<_> = samples
                .iter()
                .zip(&p)
                .map(|(s, &p)| {
                    std::array::from_fn::<_, 8, _>(|a| {
                        let mut plus = p;
                        let mut minus = p;
                        plus[a] += 1e-6;
                        minus[a] -= 1e-6;
                        (points(s, plus), points(s, minus))
                    })
                })
                .collect();
            let mut rows = Vec::new();
            for a in 0..8 {
                for sign in [-1.0, 1.0] {
                    let mut gradient = [0.0; 16];
                    gradient[a] = sign;
                    rows.push((0, false, gradient, 0.0));
                }
            }
            for t in 1..samples.len() {
                let values = local(&samples[t], p[t], c[t]);
                for (i, &v) in values.iter().enumerate().filter(|(_, v)| **v > -0.05) {
                    let gradient = std::array::from_fn(|a| {
                        if a < 8 {
                            let mut plus = p[t];
                            let mut minus = p[t];
                            plus[a] += 1e-6;
                            minus[a] -= 1e-6;
                            (local(&samples[t], plus, derivatives[t][a].0)[i]
                                - local(&samples[t], minus, derivatives[t][a].1)[i])
                                / 2e-6
                        } else {
                            0.0
                        }
                    });
                    rows.push((t, false, gradient, v));
                }
                let values = edge(&samples[t], c[t], &samples[t - 1], c[t - 1]);
                for (i, &v) in values.iter().enumerate().filter(|(_, v)| **v > -0.05) {
                    let gradient = std::array::from_fn(|a| {
                        if a < 8 {
                            (edge(&samples[t], derivatives[t][a].0, &samples[t - 1], c[t - 1])[i]
                                - edge(&samples[t], derivatives[t][a].1, &samples[t - 1], c[t - 1])
                                    [i])
                                / 2e-6
                        } else {
                            (edge(
                                &samples[t],
                                c[t],
                                &samples[t - 1],
                                derivatives[t - 1][a - 8].0,
                            )[i] - edge(
                                &samples[t],
                                c[t],
                                &samples[t - 1],
                                derivatives[t - 1][a - 8].1,
                            )[i])
                                / 2e-6
                        }
                    });
                    rows.push((t, true, gradient, v));
                }
            }
            let (step, inner) = recovery_qp::project(&rows, p.len());
            let mut accepted = false;
            let mut rate = 1.0;
            for _ in 0..20 {
                let trial: Vec<_> = p
                    .iter()
                    .zip(&step)
                    .map(|(p, d)| std::array::from_fn(|a| p[a] + rate * d[a]))
                    .collect();
                if residual(&samples, &trial).1 < before.1 {
                    p = trial;
                    accepted = true;
                    break;
                }
                rate *= 0.5;
            }
            if !accepted {
                println!("offline stalled inner {inner}");
                break;
            }
        }
        let result = residual(&samples, &p);
        println!("offline k{offset} final {result:?}");
        assert!(
            result.0 < 1e-8,
            "no reference continuation found: {result:?}"
        );
        let mut physics = Physics::new();
        physics.add_box(
            DVec3::new(0.0, -0.1, 0.0),
            DQuat::from_rotation_x(20f64.to_radians()),
            DVec3::new(20.0, 0.1, 20.0),
        );
        let mut previous: Option<(Vec<DVec3>, Vec<DVec3>)> = None;
        let mut maxima = [0.0_f64; 3];
        let mut continuation = frames;
        for (s, &p) in samples.iter().zip(&p) {
            continuation[usize::try_from(s.frame.tick).unwrap()].ground = Some(pose(s, p));
        }
        for frame in continuation {
            let mut sampled =
                sample_state(&rig, &set.anims, &frame.state, f64::from(frame.tick)).unwrap();
            let original = compose(&rig, &sampled).unwrap();
            apply_ground(&rig, &mut sampled, frame.ground.as_ref()).unwrap();
            let posed = compose(&rig, &sampled).unwrap();
            let corrections: Vec<_> = posed
                .iter()
                .zip(&original)
                .map(|(a, b)| (a.w_axis.truncate() - b.w_axis.truncate()) * SCALE)
                .collect();
            let positions: Vec<_> = posed
                .iter()
                .map(|m| {
                    frame.origin
                        + DQuat::from_rotation_y(frame.facing) * m.w_axis.truncate() * SCALE
                })
                .collect();
            let (_, weights) = sample_soles(
                sole_markers::SOLES,
                &frame.state,
                Tick(u64::from(frame.tick)),
            )
            .unwrap();
            if frame.tick > 30 {
                for i in 0..2 {
                    if weights[i] < 0.7
                        || original[indices[i][3]].w_axis.y > rest[indices[i][3]].w_axis.y + 0.005
                    {
                        continue;
                    }
                    if (200..200 + offset).contains(&frame.tick)
                        && i != usize::from(frame.tick - 199 > 30)
                    {
                        continue;
                    }
                    let at = positions[indices[i][3]];
                    let support = physics
                        .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                        .unwrap();
                    maxima[0] = maxima[0].max(
                        (at.y - original[indices[i][3]].w_axis.y * SCALE - support.point.y).abs(),
                    );
                }
                if let Some((old_corrections, old_positions)) = &previous {
                    for i in 0..positions.len() {
                        maxima[1] = maxima[1].max(corrections[i].distance(old_corrections[i]));
                        maxima[2] = maxima[2].max(positions[i].distance(old_positions[i]));
                    }
                }
            }
            previous = Some((corrections, positions));
        }
        println!("offline k{offset} sampled-rig support/correction/absolute {maxima:?}");
        assert!(
            maxima[0] <= 0.03 && maxima[1] <= 0.03 && maxima[2] <= 0.15,
            "exact-rig reference {maxima:?}"
        );
    }
}
