//! Development spike: causal forecasts and scalar leg-shape constraints.
//! Only the verifier below samples poses. The controller sees baked markers,
//! segment lengths and flex, current animation clocks, travel and physics.
use super::constrained::{Inequality, hard_qp};
use super::*;
use oxel_core::anim_state::{LegReach, SoleTrack, sample_reach, sample_soles};
#[path = "metric.rs"]
mod metric;

#[derive(Clone, Copy)]
struct Shape {
    upper: f64,
    lower: f64,
    flex: f64,
    axis: DVec3,
    inactive_bias: DVec3,
}

fn bake_shape(hip: DVec3, knee: DVec3, ankle: DVec3) -> Shape {
    let upper = hip.distance(knee);
    let lower = knee.distance(ankle);
    let axis = (knee - hip) / upper;
    let mut s = Shape {
        upper,
        lower,
        flex: signed_flex(hip, knee, ankle),
        axis,
        inactive_bias: DVec3::ZERO,
    };
    let d = (ankle - hip).normalize();
    let b = (-DVec3::Z + d * d.z).normalize();
    let angle = beta(s, s.flex);
    s.inactive_bias = axis - d * libm::cos(angle) - b * libm::sin(angle);
    s
}

// Prepared before playback, just like sole_tracks in the build script.
struct Bake {
    shapes: Vec<Vec<[Shape; 2]>>,
    parents: Vec<Option<usize>>,
}

impl Bake {
    fn new(sequence: &Sequence) -> Self {
        let set = assets::asset_set();
        let shapes = set
            .anims
            .iter()
            .map(|clip| {
                // Clips on other rigs (the creatures) have no leg shapes.
                if clip.skeleton != sequence.rig.skeleton() {
                    return Vec::new();
                }
                (0..=clip.length)
                    .map(|tick| {
                        let pose =
                            oxel_anim::sample_clip(&sequence.rig, clip, f64::from(tick)).unwrap();
                        let bones = compose(&sequence.rig, &pose).unwrap();
                        sequence.legs.map(|leg| {
                            let [hip, knee, ankle, _] = leg.map(|j| bones[j].w_axis.truncate());
                            bake_shape(hip, knee, ankle)
                        })
                    })
                    .collect()
            })
            .collect();
        let parents = set.skeletons[assets::skeleton::WOMAN.0 as usize]
            .bones
            .iter()
            .map(|b| b.parent)
            .collect();
        Self { shapes, parents }
    }

    fn sample(&self, tracks: &[SoleTrack], state: &AnimState, tick: Tick) -> [Shape; 2] {
        let blend = |a: [Shape; 2], b: [Shape; 2], w: f64| {
            std::array::from_fn(|i| Shape {
                upper: a[i].upper + (b[i].upper - a[i].upper) * w,
                lower: a[i].lower + (b[i].lower - a[i].lower) * w,
                flex: a[i].flex + (b[i].flex - a[i].flex) * w,
                axis: a[i].axis.lerp(b[i].axis, w).normalize_or_zero(),
                inactive_bias: a[i].inactive_bias.lerp(b[i].inactive_bias, w),
            })
        };
        let sample = |clip: Clip| {
            let index = usize::try_from(clip.anim.0).unwrap();
            let frames = &self.shapes[index];
            let end = frames.len() - 1;
            let time = tick.0.saturating_sub(clip.start.0) as f64 * f64::from(clip.speed);
            let time = if tracks[index].looped && end > 0 {
                time.rem_euclid(end as f64)
            } else {
                time.clamp(0.0, end as f64)
            };
            let first = time as usize;
            blend(
                frames[first],
                frames[(first + 1).min(end)],
                time - first as f64,
            )
        };
        let current = sample(state.current);
        if let Some(previous) = state.previous
            && state.fade > 0
        {
            let w =
                (tick.0.saturating_sub(state.fade_start.0) as f64 / f64::from(state.fade)).min(1.0);
            blend(sample(previous), current, w)
        } else {
            current
        }
    }
}

fn flex(a: f64, b: f64, radius: f64) -> f64 {
    libm::acos(((radius * radius - a * a - b * b) / (2.0 * a * b)).clamp(-1.0, 1.0))
}

fn signed_flex(hip: DVec3, knee: DVec3, ankle: DVec3) -> f64 {
    let direction = (ankle - hip).normalize();
    let bend = knee - hip - direction * (knee - hip).dot(direction);
    flex(
        hip.distance(knee),
        knee.distance(ankle),
        hip.distance(ankle),
    ) * if bend.dot(-DVec3::Z) < 0.0 { -1.0 } else { 1.0 }
}

fn beta(s: Shape, angle: f64) -> f64 {
    libm::atan2(
        s.lower * libm::sin(angle),
        s.upper + s.lower * libm::cos(angle),
    )
}

fn angles(v: DVec3) -> (f64, f64) {
    (
        libm::atan2(v.z, -v.y),
        libm::asin((v.x / v.length().max(1e-12)).clamp(-1.0, 1.0)),
    )
}

fn direction(pitch: f64, lateral: f64) -> DVec3 {
    DVec3::new(
        libm::sin(lateral),
        -libm::cos(lateral) * libm::cos(pitch),
        libm::cos(lateral) * libm::sin(pitch),
    )
}

#[derive(Clone, Copy)]
struct Input<'a> {
    origin: DVec3,
    rotation: DQuat,
    scale: f64,
    legs: [LegReach; 2],
    shape: [Shape; 2],
    weights: [f64; 2],
    cells: [SupportCell; 2],
    tilt: [DQuat; 2],
    atlas: Option<&'a metric::Atlas>,
    uncertainty: f64,
}

#[derive(Clone, Copy)]
struct Response {
    root: DVec3,
    endpoints: [DVec3; 2],
    pitch: [f64; 2],
    lateral: [f64; 2],
    motion: [metric::Motion; 2],
    uncertainty: f64,
}

fn response(p: [f64; DOF], f: &Input) -> Response {
    let root = DVec3::new(0.0, -p[0], p[1]);
    let endpoints = std::array::from_fn(|i| {
        let leg = f.legs[i];
        let s = f.shape[i];
        let base = DVec3::from_array(leg.ankle) - DVec3::from_array(leg.hip);
        let (theta, phi) = angles(base);
        let alpha = (s.flex + p[4 + 3 * i]).clamp(-std::f64::consts::PI, std::f64::consts::PI);
        let r =
            (s.upper * s.upper + s.lower * s.lower + 2.0 * s.upper * s.lower * libm::cos(alpha))
                .max(0.0)
                .sqrt();
        // Apply a radius *difference*, preserving the neutral interpolated
        // marker even when a crossfade is not a rigid endpoint interpolation.
        let original_radius =
            (s.upper * s.upper + s.lower * s.lower + 2.0 * s.upper * s.lower * libm::cos(s.flex))
                .max(0.0)
                .sqrt();
        let offset = DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle);
        root + direction(theta + p[2 + 3 * i], phi + p[3 + 3 * i])
            * (base.length() + r - original_radius)
            - base
            + f.tilt[i] * offset
            - offset
    });
    Response {
        root,
        endpoints,
        pitch: std::array::from_fn(|i| {
            p[2 + 3 * i] - beta(f.shape[i], f.shape[i].flex + p[4 + 3 * i])
                + beta(f.shape[i], f.shape[i].flex)
        }),
        lateral: std::array::from_fn(|i| p[3 + 3 * i]),
        motion: std::array::from_fn(|i| {
            let leg = f.legs[i];
            let shape = f.shape[i];
            let (theta, phi) = angles(DVec3::from_array(leg.ankle) - DVec3::from_array(leg.hip));
            let inactive = f.weights[i] == 0.0
                || f.atlas.is_none()
                    && p[2 + 3 * i..5 + 3 * i].iter().all(|v| v.abs() < 1e-14)
                    && f.tilt[i] == DQuat::IDENTITY;
            metric::Motion {
                root,
                angles: [
                    theta + p[2 + 3 * i],
                    phi + p[3 + 3 * i],
                    beta(shape, shape.flex + p[4 + 3 * i]),
                ],
                authored_axis: shape.axis,
                inactive_bias: if inactive {
                    shape.inactive_bias
                } else {
                    DVec3::ZERO
                },
                upper: shape.upper,
            }
        }),
        uncertainty: f.uncertainty,
    }
}

fn local(p: [f64; DOF], f: &Input) -> Vec<f64> {
    let g = response(p, f);
    let shift = if f.cells.iter().any(|c| c.gradient != [0.0; 2]) {
        0.0
    } else {
        f.legs[0].length.min(f.legs[1].length) * 0.25
    };
    let mut out = vec![-p[0], p[0] - 0.6, p[1] - shift, -p[1] - shift];
    for i in 0..2 {
        let activation = f.weights[i];
        let alpha = f.shape[i].flex + p[4 + 3 * i];
        out.extend([-alpha - std::f64::consts::PI, alpha - std::f64::consts::PI]);
        if f.weights[i] >= 0.7 {
            out.push(-alpha);
        }
        for value in &p[2 + 3 * i..5 + 3 * i] {
            let limit = if f.atlas.is_some() {
                if activation == 0.0 {
                    0.0
                } else {
                    2.0 * std::f64::consts::PI
                }
            } else {
                activation * 2.0
            };
            out.push(value.abs() - limit);
        }
        if f.atlas.is_some() {
            let leg = f.legs[i];
            let toe = DVec3::from_array(leg.sole) - DVec3::from_array(leg.ankle);
            out.push(
                (g.endpoints[i] - g.root).length() - 2.0 * (leg.length + toe.length()) * activation,
            );
        }
        if f.weights[i] >= 0.7 {
            let sole = DVec3::from_array(f.legs[i].sole);
            let at = f.origin + f.rotation * (sole + g.endpoints[i]) * f.scale;
            let c = f.cells[i];
            let surface = c.height + c.gradient[0] * at.x + c.gradient[1] * at.z;
            // The controller's existing flat skin is 25 mm. Leave it alone,
            // with 4 mm remaining for marker interpolation uncertainty.
            let bound = if f.atlas.is_some() {
                0.0295 - f.uncertainty
            } else {
                0.026
            };
            out.push((at.y - sole.y * f.scale - surface).abs() - bound);
            for (a, component) in [0, 2].into_iter().enumerate() {
                out.extend([
                    c.axes[a][0] + 0.002 - at[component],
                    at[component] - c.axes[a][1] + 0.002,
                ]);
            }
        }
    }
    out
}

fn edge(p: [f64; DOF], f: &Input, old: Response) -> Vec<f64> {
    let g = response(p, f);
    let bound = if f.atlas.is_some() { 0.0295 } else { 0.026 };
    let mut out = vec![g.root.distance(old.root) * f.scale - bound];
    for i in 0..2 {
        let bound = bound - f.uncertainty - old.uncertainty;
        out.push(g.endpoints[i].distance(old.endpoints[i]) * f.scale - bound);
        if let Some(atlas) = f.atlas {
            out.push(
                atlas.distance(old.motion[i], g.motion[i]).unwrap_or(1000.0) * f.scale - bound,
            );
        } else {
            let angular = libm::hypot(g.pitch[i] - old.pitch[i], g.lateral[i] - old.lateral[i]);
            out.push((g.root.distance(old.root) + f.shape[i].upper * angular) * f.scale - bound);
        }
    }
    out
}

fn residual_sequence(p: &[[f64; DOF]], inputs: &[Input], old: Response) -> f64 {
    p.iter()
        .enumerate()
        .flat_map(|(t, &at)| {
            let before = if t == 0 {
                old
            } else {
                response(p[t - 1], &inputs[t - 1])
            };
            local(at, &inputs[t])
                .into_iter()
                .chain(edge(at, &inputs[t], before))
        })
        .fold(0.0, f64::max)
}

fn plan(mut p: Vec<[f64; DOF]>, inputs: &[Input], old: Response) -> (Vec<[f64; DOF]>, f64) {
    for _ in 0..80 {
        let before = residual_sequence(&p, inputs, old);
        if before < 1e-7 {
            return (p, before);
        }
        let mut rows = Vec::new();
        for t in 0..p.len() {
            let previous = if t == 0 {
                old
            } else {
                response(p[t - 1], &inputs[t - 1])
            };
            let r = local(p[t], &inputs[t]);
            let derivative: [_; DOF] = std::array::from_fn(|a| {
                let mut plus = p[t];
                plus[a] += 1e-6;
                let mut minus = p[t];
                minus[a] -= 1e-6;
                local(plus, &inputs[t])
                    .into_iter()
                    .zip(local(minus, &inputs[t]))
                    .map(|(x, y)| (x - y) / 2e-6)
                    .collect::<Vec<_>>()
            });
            for (i, &r) in r.iter().enumerate().filter(|(_, r)| **r > -0.1) {
                rows.push(Inequality {
                    tick: t,
                    previous: false,
                    residual: r,
                    gradient: std::array::from_fn(|a| if a < DOF { derivative[a][i] } else { 0.0 }),
                });
            }
            let r = edge(p[t], &inputs[t], previous);
            let derivative: [_; DOF * 2] = std::array::from_fn(|a| {
                if a >= DOF && t == 0 {
                    return vec![0.0; r.len()];
                }
                let k = if a < DOF { t } else { t - 1 };
                let mut plus = p[k];
                plus[a % DOF] += 1e-6;
                let mut minus = p[k];
                minus[a % DOF] -= 1e-6;
                let (plus, minus) = if a < DOF {
                    (
                        edge(plus, &inputs[t], previous),
                        edge(minus, &inputs[t], previous),
                    )
                } else {
                    (
                        edge(p[t], &inputs[t], response(plus, &inputs[k])),
                        edge(p[t], &inputs[t], response(minus, &inputs[k])),
                    )
                };
                plus.into_iter()
                    .zip(minus)
                    .map(|(x, y)| (x - y) / 2e-6)
                    .collect::<Vec<_>>()
            });
            for (i, &r) in r.iter().enumerate().filter(|(_, r)| **r > -0.1) {
                rows.push(Inequality {
                    tick: t,
                    previous: t > 0,
                    residual: r,
                    gradient: std::array::from_fn(|a| derivative[a][i]),
                });
            }
        }
        let (step, _) = hard_qp(&rows, p.len());
        let largest = step.iter().flatten().fold(0.0_f64, |m, x| m.max(x.abs()));
        let mut rate = (0.1 / largest.max(0.1)).min(1.0);
        let mut accepted = false;
        for _ in 0..16 {
            let trial: Vec<_> = p
                .iter()
                .zip(&step)
                .map(|(p, d)| std::array::from_fn(|a| p[a] + rate * d[a]))
                .collect();
            if residual_sequence(&trial, inputs, old) < before {
                p = trial;
                accepted = true;
                break;
            }
            rate *= 0.5;
        }
        if !accepted {
            break;
        }
    }
    let r = residual_sequence(&p, inputs, old);
    (p, r)
}

fn support_plane(physics: &mut Physics, at: DVec3) -> SupportCell {
    let hit = physics
        .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
        .unwrap();
    let gradient = [-hit.normal.x / hit.normal.y, -hit.normal.z / hit.normal.y];
    SupportCell {
        height: hit.point.y - gradient[0] * hit.point.x - gradient[1] * hit.point.z,
        axes: [[-1000.0, 1000.0]; 2],
        gradient,
    }
}

fn support(physics: &mut Physics, at: DVec3) -> SupportCell {
    let plane = support_plane(physics, at);
    let mut axes = [[-1000.0, 1000.0]; 2];
    if plane.gradient == [0.0; 2] {
        for (axis, component) in [0, 2].into_iter().enumerate() {
            for (end, sign) in [(0, -1.0), (1, 1.0)] {
                for j in 1..=60 {
                    let mut probe = at;
                    probe[component] += sign * f64::from(j) * 0.02;
                    if physics
                        .ray_cast(probe + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                        .is_none_or(|h| (h.point.y - plane.height).abs() > 0.001)
                    {
                        axes[axis][end] = probe[component] - sign * 0.02;
                        break;
                    }
                }
            }
        }
    }
    SupportCell { axes, ..plane }
}

// Independent renderer-side interpretation. It uses the *actual* sampled
// flex as the origin of the scalar correction, so a blended marker's tiny
// radial error cannot produce a square-root jump in the posed knee.
fn posed(
    sequence: &Sequence,
    t: usize,
    p: [f64; DOF],
    input: &Input,
    parents: &[Option<usize>],
) -> Vec<DVec3> {
    let f = &sequence.frames[t];
    let mut pose = f.pose.clone();
    let root = DVec3::new(0.0, -p[0], p[1]);
    pose[sequence.pelvis].pos += f.pelvis_parent_inverse.transform_vector3(root);
    for i in 0..2 {
        if input.weights[i] == 0.0
            || input.atlas.is_none()
                && p[2 + 3 * i..5 + 3 * i].iter().all(|v| v.abs() < 1e-14)
                && input.tilt[i] == DQuat::IDENTITY
        {
            continue;
        }
        let [thigh, calf, foot, ball] = sequence.legs[i];
        let before = compose(&sequence.rig, &pose).unwrap();
        let [hip, knee, ankle, _] = [thigh, calf, foot, ball].map(|j| before[j].w_axis.truncate());
        let a = hip.distance(knee);
        let b = knee.distance(ankle);
        let alpha = signed_flex(hip, knee, ankle);
        let (theta, phi) = angles(ankle - hip);
        let angle = (alpha + p[4 + 3 * i]).clamp(-std::f64::consts::PI, std::f64::consts::PI);
        let radius = (a * a + b * b + 2.0 * a * b * libm::cos(angle))
            .max(0.0)
            .sqrt();
        let target = hip + direction(theta + p[2 + 3 * i], phi + p[3 + 3 * i]) * radius;
        let pole = if angle < 0.0 { DVec3::Z } else { -DVec3::Z };
        let (new_knee, new_ankle) = solve_two_bone(hip, target, pole, a, b).unwrap();
        let rotate = |pose: &mut Pose, bone: usize, from: DVec3, to: DVec3| {
            let matrices = compose(&sequence.rig, pose).unwrap();
            let parent = parents[bone]
                .map(|j| matrices[j].to_scale_rotation_translation().1)
                .unwrap_or(DQuat::IDENTITY);
            let delta = parent.inverse()
                * DQuat::from_rotation_arc(from.normalize(), to.normalize())
                * parent;
            pose[bone].rot = (delta * pose[bone].rot).normalize();
        };
        rotate(&mut pose, thigh, knee - hip, new_knee - hip);
        let now = compose(&sequence.rig, &pose).unwrap();
        let at_knee = now[calf].w_axis.truncate();
        let at_ankle = now[foot].w_axis.truncate();
        rotate(&mut pose, calf, at_ankle - at_knee, new_ankle - at_knee);
        let now = compose(&sequence.rig, &pose).unwrap();
        let parent = parents[foot]
            .map(|j| now[j].to_scale_rotation_translation().1)
            .unwrap_or(DQuat::IDENTITY);
        pose[foot].rot =
            parent.inverse() * input.tilt[i] * before[foot].to_scale_rotation_translation().1;
    }
    compose(&sequence.rig, &pose)
        .unwrap()
        .iter()
        .map(|m| m.w_axis.truncate())
        .collect()
}

#[test]
#[ignore = "audit the scalar response inequality against the recorded admissible CPU certificates"]
fn response_certificate_audit() {
    let mut witness = false;
    let atlas = metric::Atlas::bake();
    let mut metric_error = 0.0_f64;
    let mut metric_at = None;
    let mut baked_error = 0.0_f64;
    let mut baked_at = None;
    for stairs in [false, true] {
        for height in [1.4, 1.8, 2.1] {
            let mut sequence = Sequence::record_with_report(stairs, height / 1.8, false);
            sequence.use_spherical_targets();
            sequence.target_blend = true;
            let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
                "../../.orchestration/tasks/trajectory-r5-target-{stairs}-{:.0}.csv",
                height * 100.0
            ));
            let csv =
                std::fs::read_to_string(path).expect("run the target-blend feasibility gate first");
            for (frame, line) in sequence.frames.iter_mut().zip(csv.lines().skip(1)) {
                let v: Vec<f64> = line.split(',').map(|s| s.parse().unwrap()).collect();
                frame.target = [
                    v[7], v[8], v[9], v[10], v[11], v[12], v[13], v[14], v[15], v[26],
                ];
            }
            assert!(sequence.check("response-audit reference"));
            let bake = Bake::new(&sequence);
            let mut old: Option<(DVec3, [f64; 2], [f64; 2])> = None;
            let mut old_knees = [DVec3::ZERO; 2];
            let mut worst = (0.0_f64, 0, 0, 0.0_f64);
            let mut first = None;
            let mut old_metric: [Option<metric::Motion>; 2] = [None; 2];
            let mut old_baked_metric: [Option<metric::Motion>; 2] = [None; 2];
            for t in 0..sequence.frames.len() {
                let f = &sequence.frames[t];
                let (corrections, _) = sequence.points(t, f.target);
                let root = corrections[0];
                let mut p = [0.0; DOF];
                p[0] = f.target[0];
                p[1] = f.target[9];
                let mut shapes = [Shape {
                    upper: 0.0,
                    lower: 0.0,
                    flex: 0.0,
                    axis: DVec3::ZERO,
                    inactive_bias: DVec3::ZERO,
                }; 2];
                let tick = Tick(t as u64);
                let baked_shapes = bake.sample(oxel_demo::sole_markers::SOLES, &f.state, tick);
                let baked_legs =
                    sample_reach(oxel_demo::sole_markers::SOLES, &f.state, tick).unwrap();
                for i in 0..2 {
                    let [hip, knee, ankle, _] = sequence.legs[i].map(|j| f.bones[j]);
                    let s = bake_shape(hip, knee, ankle);
                    shapes[i] = s;
                    let actual_ankle = ankle + corrections[3 + 4 * i];
                    let actual_knee = knee + corrections[2 + 4 * i];
                    let (a, b) = angles(actual_ankle - hip - root);
                    let (c, d) = angles(ankle - hip);
                    p[2 + 3 * i] = a - c;
                    p[3 + 3 * i] = b - d;
                    p[4 + 3 * i] = signed_flex(hip + root, actual_knee, actual_ankle) - s.flex;
                    let axis = (knee - hip) / s.upper;
                    let base_direction = (ankle - hip).normalize();
                    let base_bend = (-DVec3::Z + base_direction * base_direction.z).normalize();
                    let base_beta = beta(s, s.flex);
                    let inactive_bias = if sequence.neutral(t) || f.target[5 + i] == 0.0 {
                        axis - base_direction * libm::cos(base_beta)
                            - base_bend * libm::sin(base_beta)
                    } else {
                        DVec3::ZERO
                    };
                    let motion = metric::Motion {
                        root,
                        angles: [a, b, beta(s, s.flex + p[4 + 3 * i])],
                        authored_axis: axis,
                        inactive_bias,
                        upper: s.upper,
                    };
                    if let Some(old) = old_metric[i] {
                        let estimate = atlas.distance(old, motion).unwrap_or_else(|| {
                            panic!("atlas domain tick {t} foot {i}: {:?}", motion.angles)
                        }) * sequence.scale;
                        let actual = corrections[2 + 4 * i].distance(old_knees[i]) * sequence.scale;
                        if t > 30 && (estimate - actual).abs() > metric_error {
                            metric_error = (estimate - actual).abs();
                            metric_at = Some((stairs, height, t, i, estimate, actual));
                        }
                    }
                    old_metric[i] = Some(motion);
                    let s = baked_shapes[i];
                    let l = baked_legs[i];
                    let (base_theta, base_phi) =
                        angles(DVec3::from_array(l.ankle) - DVec3::from_array(l.hip));
                    let motion = metric::Motion {
                        root,
                        angles: [
                            base_theta + p[2 + 3 * i],
                            base_phi + p[3 + 3 * i],
                            beta(s, s.flex + p[4 + 3 * i]),
                        ],
                        authored_axis: s.axis,
                        inactive_bias: if sequence.neutral(t) || f.target[5 + i] == 0.0 {
                            s.inactive_bias
                        } else {
                            DVec3::ZERO
                        },
                        upper: s.upper,
                    };
                    if let Some(old) = old_baked_metric[i] {
                        let estimate = atlas
                            .distance(old, motion)
                            .expect("baked reference leaves atlas")
                            * sequence.scale;
                        let actual = corrections[2 + 4 * i].distance(old_knees[i]) * sequence.scale;
                        if t > 30 && (estimate - actual).abs() > baked_error {
                            baked_error = (estimate - actual).abs();
                            baked_at = Some((stairs, height, t, i, estimate, actual));
                        }
                    }
                    old_baked_metric[i] = Some(motion);
                }
                let pitch: [f64; 2] = std::array::from_fn(|i| {
                    p[2 + 3 * i] - beta(shapes[i], shapes[i].flex + p[4 + 3 * i])
                        + beta(shapes[i], shapes[i].flex)
                });
                let lateral: [f64; 2] = std::array::from_fn(|i| p[3 + 3 * i]);
                if let Some((previous_root, previous_pitch, previous_lateral)) = old {
                    for i in 0..2 {
                        let actual = corrections[2 + 4 * i].distance(old_knees[i]) * sequence.scale;
                        let proxy = (root.distance(previous_root)
                            + shapes[i].upper
                                * libm::hypot(
                                    pitch[i] - previous_pitch[i],
                                    lateral[i] - previous_lateral[i],
                                ))
                            * sequence.scale;
                        if t > 30 {
                            if proxy > worst.0 {
                                worst = (proxy, t, i, actual);
                            }
                            if proxy > 0.03 && first.is_none() {
                                first = Some((t, i, proxy, actual));
                            }
                            witness |= proxy > actual + 0.01 && actual < 0.03;
                        }
                    }
                }
                old = Some((root, pitch, lateral));
                old_knees = std::array::from_fn(|i| corrections[2 + 4 * i]);
            }
            println!(
                "response audit stairs {stairs} height {height}: first rejection {first:?}, maximum proxy/tick/foot/actual {worst:?}"
            );
        }
    }
    assert!(
        witness,
        "no cancellation witness found against the independently verified reference paths"
    );
    println!("baked differential motion metric maximum error {metric_error:.9} m at {metric_at:?}");
    assert!(
        metric_error < 0.001,
        "baked motion metric error {metric_error}"
    );
    println!("interpolated baked motion metric maximum error {baked_error:.9} m at {baked_at:?}");
    assert!(
        baked_error < 0.003,
        "interpolated baked motion metric error {baked_error}"
    );
}

#[test]
fn current_input_rollout_matches_controller() {
    let mut observed_error = 0.0_f64;
    let mut intent_error = 0.0_f64;
    for height in [1.4, 1.8, 2.1] {
        let mut sequence = Sequence::record_with_report(true, height / 1.8, false);
        for t in [130, 146, 154, 170, 194, 200, 221, 228, 300, 317] {
            let current = sequence.frames[t].walker;
            let travel = (current.body.feet - sequence.frames[t - 1].walker.body.feet).with_y(0.0);
            let yaw = current.rig.yaw();
            let intent = if current.gait == oxel_physics::Gait::Idle {
                DVec3::ZERO
            } else {
                DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw)).normalize()
                    * (Gaits::default().walk * sequence.scale)
                    * oxel_core::TICK_DT
            };
            let mut observed = current.body;
            let mut requested = current.body;
            for dt in 1..=32 {
                let actual = sequence.frames[t + dt].walker;
                // Later input is inspected only by this diagnostic verifier.
                if actual.gait != current.gait {
                    break;
                }
                observed.step(&mut sequence.physics, travel);
                requested.step(&mut sequence.physics, intent);
                observed_error = observed_error.max(observed.feet.distance(actual.body.feet));
                intent_error = intent_error.max(requested.feet.distance(actual.body.feet));
            }
        }
    }
    println!(
        "capsule forecast error: observed travel {observed_error:.9} m, current requested travel {intent_error:.9} m"
    );
    assert!(
        intent_error < 1e-9,
        "unchanged-input capsule prediction differs by {intent_error}"
    );
}

#[test]
fn reach_space_neutral_and_endpoint_model() {
    let mut worst = 0.0_f64;
    for stairs in [false, true] {
        let sequence = Sequence::record(stairs, 1.0);
        let bake = Bake::new(&sequence);
        let tracks = oxel_demo::sole_markers::SOLES;
        for (t, f) in sequence.frames.iter().enumerate() {
            let tick = Tick(u64::try_from(t).unwrap());
            let input = Input {
                origin: f.walker.body.feet,
                rotation: DQuat::from_rotation_y(f.walker.facing),
                scale: 1.0,
                legs: sample_reach(tracks, &f.state, tick).unwrap(),
                shape: bake.sample(tracks, &f.state, tick),
                weights: [1.0; 2],
                cells: [SupportCell {
                    height: 0.0,
                    axes: [[-100.0, 100.0]; 2],
                    gradient: [0.0; 2],
                }; 2],
                tilt: [DQuat::IDENTITY; 2],
                atlas: None,
                uncertainty: 0.0,
            };
            let neutral = posed(&sequence, t, [0.0; DOF], &input, &bake.parents);
            for (a, b) in neutral.iter().zip(&f.bones) {
                assert!(a.distance(*b) < 1e-7, "neutral differs at {t}");
            }
            let p = [0.1, 0.0, 0.05, -0.02, 0.1, -0.05, 0.02, 0.1, 0.0, 0.0];
            let bones = posed(&sequence, t, p, &input, &bake.parents);
            let expected = response(p, &input);
            for i in 0..2 {
                let ball = sequence.legs[i][3];
                worst = worst.max((bones[ball] - f.bones[ball]).distance(expected.endpoints[i]));
            }
        }
    }
    println!("authored-relative endpoint model maximum discrepancy {worst:.9} m");
    assert!(worst < 0.002, "endpoint model discrepancy {worst}");
}

#[test]
#[ignore = "causal predictive reach-space development spike"]
fn causal_reach_space() {
    assert!(causal_cases(&[false, true], Config::new(16, 8)));
}

#[test]
#[ignore = "slope planner with compact, serializable current-contact history"]
fn causal_slope_compact_history() {
    assert!(causal_cases(
        &[false],
        Config {
            compact_history: true,
            ..Config::new(16, 8)
        }
    ));
}

#[test]
#[ignore = "slope signed-flex projection without forecast or pose sampling"]
fn causal_slope_current_geometry() {
    assert!(causal_cases(
        &[false],
        Config {
            compact_history: true,
            ..Config::new(0, 0)
        }
    ));
}

#[test]
#[ignore = "compare short slope forecasts before selecting the runtime horizon"]
fn causal_slope_horizon_grid() {
    for horizon in [2, 4, 8] {
        let passed = causal_cases(
            &[false],
            Config {
                compact_history: true,
                verbose: false,
                ..Config::new(horizon, 0)
            },
        );
        println!("slope horizon {horizon}: passed {passed}");
    }
}

#[test]
#[ignore = "causal predictive stair development spike"]
fn causal_reach_stairs() {
    assert!(causal_cases(&[true], Config::new(16, 8)));
}

#[test]
#[ignore = "predictive discrete support selection with causal capsule rollout"]
fn predictive_tread_choices() {
    assert!(causal_cases(
        &[true],
        Config {
            discrete: true,
            ..Config::new(32, 8)
        }
    ));
}

#[test]
#[ignore = "predictive preparation with a hard current-tick feasibility filter"]
fn predictive_current_constraints() {
    assert!(causal_cases(
        &[false, true],
        Config {
            discrete: true,
            enforce_current: true,
            ..Config::new(32, 8)
        }
    ));
}

#[test]
#[ignore = "predictive contacts from the current requested movement, without future input"]
fn predictive_requested_movement() {
    assert!(causal_cases(
        &[false, true],
        Config {
            discrete: true,
            enforce_current: true,
            requested_movement: true,
            ..Config::new(32, 8)
        }
    ));
}

#[test]
#[ignore = "support choices for the next stance while the current stance is still planted"]
fn predictive_stance_preparation() {
    assert!(causal_cases(
        &[true],
        Config {
            discrete: true,
            enforce_current: true,
            requested_movement: true,
            early_preparation: true,
            ..Config::new(32, 8)
        }
    ));
}

#[test]
#[ignore = "causal contact trajectories constrained by the validated baked motion metric"]
fn predictive_baked_metric() {
    assert!(causal_cases(
        &[false, true],
        Config {
            discrete: true,
            enforce_current: true,
            requested_movement: true,
            early_preparation: true,
            baked_metric: true,
            ..Config::new(32, 8)
        }
    ));
}

#[test]
#[ignore = "retain the feasible forecast prefix when extending the horizon"]
fn predictive_plan_prefix() {
    assert!(causal_cases(
        &[false, true],
        Config {
            discrete: true,
            enforce_current: true,
            requested_movement: true,
            early_preparation: true,
            baked_metric: true,
            preserve_prefix: true,
            ..Config::new(32, 8)
        }
    ));
}

#[test]
#[ignore = "single predictive horizon and stance-centroid grid"]
fn predictive_horizon_grid() {
    let mut any = false;
    for horizon in [8, 16, 32, 48] {
        for lead in [0, 8, 16] {
            any |= causal_cases(
                &[true],
                Config {
                    verbose: false,
                    ..Config::new(horizon, lead)
                },
            );
        }
    }
    assert!(
        any,
        "no predictive horizon/centroid combination completed the three stair recordings"
    );
}

struct Config {
    horizon: usize,
    lead: usize,
    verbose: bool,
    discrete: bool,
    enforce_current: bool,
    requested_movement: bool,
    early_preparation: bool,
    baked_metric: bool,
    preserve_prefix: bool,
    compact_history: bool,
}

impl Config {
    fn new(horizon: usize, lead: usize) -> Self {
        Self {
            horizon,
            lead,
            verbose: true,
            discrete: false,
            enforce_current: false,
            requested_movement: false,
            early_preparation: false,
            baked_metric: false,
            preserve_prefix: false,
            compact_history: false,
        }
    }
}

fn causal_cases(terrains: &[bool], config: Config) -> bool {
    let Config {
        horizon,
        lead,
        verbose,
        discrete,
        enforce_current,
        requested_movement,
        early_preparation,
        baked_metric,
        preserve_prefix,
        compact_history,
    } = config;
    let atlas = if baked_metric {
        Some(metric::Atlas::bake())
    } else {
        None
    };
    let mut accepted = true;
    let mut outcomes = Vec::new();
    for &stairs in terrains {
        for height in [1.4, 1.8, 2.1] {
            let mut sequence = Sequence::record_with_report(stairs, height / 1.8, verbose);
            let bake = Bake::new(&sequence);
            let tracks = oxel_demo::sole_markers::SOLES;
            let mut last_origin = sequence.frames[0].walker.body.feet;
            let mut old = Response {
                root: DVec3::ZERO,
                endpoints: [DVec3::ZERO; 2],
                pitch: [0.0; 2],
                lateral: [0.0; 2],
                motion: [metric::Motion::default(); 2],
                uncertainty: 0.0,
            };
            let mut previous: Option<Vec<DVec3>> = None;
            let mut previous_correction: Option<Vec<DVec3>> = None;
            let mut warm = vec![[0.0; DOF]; horizon + 1];
            let mut maxima = [0.0_f64; 3];
            let mut first = None;
            let mut stance = [None; 2];
            let mut prepared = [None; 2];
            let mut last_weights = [0.0; 2];
            let mut first_plan = None;
            let mut first_current = None;
            let mut last_clip = None;
            for t in 0..sequence.frames.len() {
                if verbose && t % 60 == 0 {
                    println!("predictive progress stairs {stairs} height {height} tick {t}");
                }
                let f = &sequence.frames[t];
                let walker = f.walker;
                let state = f.state;
                if early_preparation && last_clip.is_some_and(|clip| clip != state.current) {
                    prepared = [None; 2];
                }
                last_clip = Some(state.current);
                let observed_travel = (walker.body.feet - last_origin).with_y(0.0);
                let yaw = walker.rig.yaw();
                let intent = if walker.gait == oxel_physics::Gait::Idle {
                    DVec3::ZERO
                } else {
                    DVec3::new(-libm::sin(yaw), 0.0, -libm::cos(yaw)).normalize()
                        * (Gaits::default().walk * sequence.scale)
                        * oxel_core::TICK_DT
                };
                let travel = if requested_movement {
                    intent
                } else {
                    observed_travel
                };
                last_origin = walker.body.feet;
                let rotation = DQuat::from_rotation_y(walker.facing);
                let (_, current_weights) = sample_soles(tracks, &state, Tick(t as u64)).unwrap();
                let mut future_stance = stance;
                let mut future_weights = last_weights;
                let mut forecast_body = walker.body;
                let mut new_prepared = [false; 2];
                let mut inputs = Vec::new();
                for dt in 0..=horizon {
                    let tick = Tick(u64::try_from(t + dt).unwrap());
                    let legs = sample_reach(tracks, &state, tick).unwrap();
                    let (_, weights) = sample_soles(tracks, &state, tick).unwrap();
                    if dt > 0 {
                        forecast_body.step(&mut sequence.physics, travel);
                    }
                    let origin = forecast_body.feet;
                    let cells = std::array::from_fn(|i| {
                        let at =
                            origin + rotation * DVec3::from_array(legs[i].sole) * sequence.scale;
                        let continuous = support_plane(&mut sequence.physics, at);
                        if continuous.gradient != [0.0; 2] {
                            return continuous;
                        }
                        if weights[i] >= 0.7
                            && (future_weights[i] < 0.7 || future_stance[i].is_none())
                        {
                            let after = if dt == 0 { 0 } else { lead };
                            let marker =
                                sample_reach(tracks, &state, Tick((t + dt + after) as u64))
                                    .unwrap()[i]
                                    .sole;
                            let centroid = if early_preparation {
                                let mut body = forecast_body;
                                for _ in 0..after {
                                    body.step(&mut sequence.physics, travel);
                                }
                                body.feet
                            } else {
                                origin + travel * after as f64
                            };
                            let landing =
                                centroid + rotation * DVec3::from_array(marker) * sequence.scale;
                            let selected = prepared[i]
                                .unwrap_or_else(|| support(&mut sequence.physics, landing));
                            future_stance[i] = Some(selected);
                            if dt == 0 {
                                prepared[i] = None;
                            } else if prepared[i].is_none()
                                && (early_preparation || current_weights[i] < 0.7)
                            {
                                prepared[i] = Some(selected);
                                new_prepared[i] = true;
                            }
                        }
                        future_stance[i].unwrap_or(continuous)
                    });
                    if dt == 0 {
                        stance = future_stance;
                    }
                    future_weights = weights;
                    let tilt = std::array::from_fn(|i| {
                        DQuat::IDENTITY.slerp(
                            DQuat::from_rotation_arc(
                                DVec3::Y,
                                rotation.inverse()
                                    * DVec3::new(-cells[i].gradient[0], 1.0, -cells[i].gradient[1])
                                        .normalize(),
                            ),
                            weights[i],
                        )
                    });
                    inputs.push(Input {
                        origin,
                        rotation,
                        scale: sequence.scale,
                        legs,
                        shape: bake.sample(tracks, &state, tick),
                        weights,
                        cells,
                        tilt,
                        atlas: atlas.as_ref(),
                        uncertainty: if baked_metric
                            && state.previous.is_some()
                            && state.fade > 0
                            && tick.0 < state.fade_start.0 + u64::from(state.fade)
                        {
                            0.002 * sequence.scale
                        } else {
                            0.0
                        },
                    });
                }
                if t == 0 && baked_metric {
                    old = response([0.0; DOF], &inputs[0]);
                    old.endpoints = [DVec3::ZERO; 2];
                    for i in 0..2 {
                        old.motion[i].inactive_bias = inputs[0].shape[i].inactive_bias;
                    }
                }
                last_weights = current_weights;
                let prefix = warm.clone();
                let flat_release = inputs.iter().all(|f| {
                    f.cells
                        .iter()
                        .all(|c| c.gradient == [0.0; 2] && (f.origin.y - c.height).abs() < 0.03)
                });
                if !preserve_prefix || flat_release {
                    for frame in &mut warm {
                        for value in frame {
                            *value *= 0.9;
                        }
                    }
                }
                let (mut p, mut residual) = plan(warm, &inputs, old);
                if discrete {
                    for i in 0..2 {
                        if !early_preparation && current_weights[i] >= 0.7
                            || prepared[i].is_none()
                            || !new_prepared[i] && residual < 1e-5
                        {
                            continue;
                        }
                        let landing = if early_preparation {
                            (1..inputs.len()).find(|&k| {
                                inputs[k].weights[i] >= 0.7 && inputs[k - 1].weights[i] < 0.7
                            })
                        } else {
                            inputs.iter().position(|f| f.weights[i] >= 0.7)
                        };
                        let Some(k) = landing else {
                            continue;
                        };
                        let selected = inputs[k].cells[i];
                        if selected.gradient != [0.0; 2] {
                            continue;
                        }
                        let seed = inputs[k].origin
                            + inputs[k].rotation
                                * (DVec3::from_array(inputs[k].legs[i].sole)
                                    + response(p[k], &inputs[k]).endpoints[i])
                                * sequence.scale;
                        let forward = inputs[k].rotation * -DVec3::Z;
                        let mut higher = None;
                        for j in 1..=20 {
                            let at = seed + forward * (f64::from(j) * 0.025 * sequence.scale);
                            let cell = support_plane(&mut sequence.physics, at);
                            if cell.gradient == [0.0; 2]
                                && cell.height > selected.height + 0.01
                                && cell.height <= selected.height + 0.25
                            {
                                higher = Some(support(&mut sequence.physics, at));
                                break;
                            }
                        }
                        let Some(higher) = higher else {
                            continue;
                        };
                        let mut alternative = inputs.clone();
                        for frame in
                            alternative
                                .iter_mut()
                                .skip(if early_preparation { k } else { 0 })
                        {
                            if (frame.cells[i].height - selected.height).abs() < 1e-6 {
                                frame.cells[i] = higher;
                            }
                        }
                        let (trial, trial_residual) = plan(p.clone(), &alternative, old);
                        let norm = |values: &[[f64; DOF]]| {
                            values.iter().flatten().map(|v| v * v).sum::<f64>()
                        };
                        let choose = if preserve_prefix {
                            trial_residual < 1e-7 && (residual >= 1e-7 || norm(&trial) < norm(&p))
                        } else if trial_residual < 1e-6 && residual < 1e-6 {
                            norm(&trial) < norm(&p)
                        } else {
                            trial_residual < residual
                        };
                        if choose {
                            if verbose {
                                println!(
                                    "choose higher tread tick {t} foot {i}: {} -> {}, residual {residual:.9} -> {trial_residual:.9}",
                                    selected.height, higher.height
                                );
                            }
                            inputs = alternative;
                            p = trial;
                            residual = trial_residual;
                            prepared[i] = Some(higher);
                        }
                    }
                }
                if enforce_current {
                    let (current, mut violation) = plan(vec![p[0]], &inputs[..1], old);
                    p[0] = current[0];
                    if preserve_prefix && violation > 1e-7 {
                        let prefix_violation = residual_sequence(&prefix[..1], &inputs[..1], old);
                        if prefix_violation < 1e-7 {
                            p[0] = prefix[0];
                            violation = prefix_violation;
                            if residual_sequence(&prefix, &inputs, old)
                                < residual_sequence(&p, &inputs, old)
                            {
                                p = prefix;
                            }
                        }
                    }
                    if violation > 1e-7 && t > 30 && first_current.is_none() {
                        first_current = Some((t, violation));
                        if verbose {
                            println!(
                                "first current-tick violation stairs {stairs} height {height}: {first_current:?}"
                            );
                            if preserve_prefix {
                                println!(
                                    "current detail: weights {:?}, control {:?}, old root {:?}, old endpoints {:?}, new endpoints {:?}, cells {:?}, local {:?}, edge {:?}",
                                    inputs[0].weights,
                                    p[0],
                                    old.root,
                                    old.endpoints,
                                    response(p[0], &inputs[0]).endpoints,
                                    inputs[0].cells.map(|c| c.height),
                                    local(p[0], &inputs[0]),
                                    edge(p[0], &inputs[0], old)
                                );
                            }
                        }
                    }
                }
                if residual > 1e-5 && t > 30 && first_plan.is_none() {
                    let mut worst = (0.0_f64, 0, 0, false);
                    for k in 0..p.len() {
                        let before = if k == 0 {
                            old
                        } else {
                            response(p[k - 1], &inputs[k - 1])
                        };
                        for (is_edge, values) in [
                            (false, local(p[k], &inputs[k])),
                            (true, edge(p[k], &inputs[k], before)),
                        ] {
                            for (j, &r) in values.iter().enumerate() {
                                if r > worst.0 {
                                    worst = (r, k, j, is_edge);
                                }
                            }
                        }
                    }
                    first_plan = Some((t, worst));
                    if verbose {
                        println!(
                            "first forecast violation stairs {stairs} height {height}: {first_plan:?}"
                        );
                    }
                }
                old = response(p[0], &inputs[0]);
                warm = p.clone();
                warm.rotate_left(1);
                if compact_history {
                    warm.fill(p[0]);
                }
                if preserve_prefix {
                    let last = p[p.len() - 1];
                    let end = warm.len() - 1;
                    warm[end] = last;
                }
                let bones = posed(&sequence, t, p[0], &inputs[0], &bake.parents);
                let correction: Vec<_> = bones
                    .iter()
                    .zip(&sequence.frames[t].bones)
                    .map(|(a, b)| (*a - *b) * sequence.scale)
                    .collect();
                let positions: Vec<_> = bones
                    .iter()
                    .map(|p| walker.body.feet + rotation * *p * sequence.scale)
                    .collect();
                if t > 30 {
                    for i in 0..2 {
                        if sequence.frames[t].planted[i] {
                            let at = positions[sequence.legs[i][3]];
                            let hit = sequence
                                .physics
                                .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                                .unwrap();
                            let error = (at.y
                                - sequence.frames[t].bones[sequence.legs[i][3]].y * sequence.scale
                                - hit.point.y)
                                .abs();
                            maxima[0] = maxima[0].max(error);
                            if error > 0.03 && first.is_none() {
                                first = Some(format!("support tick {t} foot {i}: {error}"));
                            }
                        }
                    }
                    if let Some(previous) = &previous {
                        for (j, (a, b)) in positions.iter().zip(previous).enumerate() {
                            let d = a.distance(*b);
                            maxima[1] = maxima[1].max(d);
                            if d > 0.15 && first.is_none() {
                                first = Some(format!(
                                    "absolute tick {t} bone {}: {d}",
                                    sequence.names[j]
                                ));
                            }
                        }
                    }
                    if let Some(previous) = &previous_correction {
                        for (j, (a, b)) in correction.iter().zip(previous).enumerate() {
                            let d = a.distance(*b);
                            maxima[2] = maxima[2].max(d);
                            if d > 0.03 && first.is_none() {
                                first = Some(format!(
                                    "correction tick {t} bone {}: {d}, geometric residual {residual}",
                                    sequence.names[j]
                                ));
                            }
                        }
                    }
                }
                previous = Some(positions);
                previous_correction = Some(correction);
                if first.is_some() {
                    break;
                }
            }
            let outcome = format!(
                "stairs {stairs} height {height}: maxima {maxima:?}, first {first:?}, first forecast {first_plan:?}, first current {first_current:?}"
            );
            if verbose {
                println!("predictive reach {outcome}");
            }
            outcomes.push(outcome);
            accepted &= first.is_none();
        }
    }
    if !verbose {
        println!("horizon {horizon} lead {lead}: {}", outcomes.join("; "));
    }
    accepted
}
