//! CPU-only trajectory spike. Future samples and bone evaluation stay here.
use super::*;
use oxel_anim::{Pose, solve_two_bone};
use oxel_core::anim_state::{FootContact, GroundPose};
use oxel_core::libm;

#[path = "trajectory/constrained.rs"]
mod constrained;
#[path = "trajectory/predictive.rs"]
mod predictive;

const DIFFERENCE_STEP: f64 = 1e-5;
// The final assertion is exactly 3 cm. Keep ten finite-difference steps
// of numerical room inside that bound during the feasibility solve.
const SEARCH_BOUND: f64 = 0.03 - 10.0 * DIFFERENCE_STEP;
const DOF: usize = 10;

#[derive(Clone, Copy)]
struct SupportCell {
    height: f64,
    axes: [[f64; 2]; 2],
    gradient: [f64; 2],
}

#[derive(Clone)]
struct Frame {
    walker: Walker,
    state: AnimState,
    pose: Pose,
    bones: Vec<DVec3>,
    rotations: [[DQuat; 3]; 2],
    pelvis_parent_inverse: oxel_core::glam::DMat4,
    ground: Option<GroundPose>,
    weights: [f64; 2],
    planted: [bool; 2],
    // Lowering, each sole's sagittal position and flex angle, then weights.
    target: [f64; DOF],
    desired: [f64; DOF],
    tilt: [DQuat; 2],
    bounds: [[f64; 2]; DOF],
    cells: [Option<SupportCell>; 2],
}

struct Sequence {
    rig: Rig,
    physics: Physics,
    frames: Vec<Frame>,
    legs: [[usize; 4]; 2],
    names: Vec<String>,
    pelvis: usize,
    scale: f64,
    feasibility_only: bool,
    spherical: bool,
    target_blend: bool,
}

impl Sequence {
    fn neutral(&self, t: usize) -> bool {
        self.frames[t].ground.is_none() && (t < 30 || t + 16 >= self.frames.len())
    }
    fn record(stairs: bool, scale: f64) -> Self {
        Self::record_with_report(stairs, scale, true)
    }

    fn record_with_report(stairs: bool, scale: f64, report: bool) -> Self {
        let set = assets::asset_set();
        let skeleton = &set.skeletons[assets::skeleton::WOMAN.0 as usize];
        let rig = Rig::new(assets::skeleton::WOMAN, skeleton);
        let pelvis = skeleton
            .bones
            .iter()
            .position(|b| b.name == "pelvis")
            .unwrap();
        let legs = ["l", "r"].map(|side| {
            ["thigh", "calf", "foot", "ball"].map(|bone| {
                skeleton
                    .bones
                    .iter()
                    .position(|b| b.name == format!("{bone}_{side}"))
                    .unwrap()
            })
        });
        let rest = compose(&rig, &rig.rest()).unwrap();
        let capsule = oxel_physics::Capsule {
            radius: oxel_demo::BODY.radius * scale,
            height: oxel_demo::BODY.height * scale,
        };
        let mut physics = Physics::new();
        let mut walker = Walker::new(capsule, DVec3::new(0.0, 0.1, 0.0), 0.0, 0.0, 100.0);
        if stairs {
            physics
                .add_building(
                    &set.buildings[assets::building::HALL.0 as usize],
                    &set,
                    oxel_asset::building::BuildingPose {
                        origin: DVec3::ZERO,
                        rotation: DQuat::IDENTITY,
                    },
                )
                .unwrap();
            walker = Walker::new(
                capsule,
                DVec3::new(0.0, 0.03, -3.5),
                std::f64::consts::PI,
                0.0,
                100.0,
            );
        } else {
            physics.add_box(
                DVec3::new(0.0, -0.1, 0.0),
                DQuat::from_rotation_x(20f64.to_radians()),
                DVec3::new(20.0, 0.1, 20.0),
            );
        }
        let mut state = AnimState::new(Clip::new(assets::anim::IDLE, Tick(0)));
        let mut gaits = Gaits::default();
        gaits.walk *= scale;
        let ticks = if stairs {
            120 + (420.0 / scale) as u32
        } else {
            240
        };
        let mut frames = Vec::new();
        let mut ground = None;
        for tick in 0..ticks {
            let walking = tick >= 60 && !(stairs && (240..300).contains(&tick));
            walker.step(
                &mut physics,
                &Stride {
                    forward: walking,
                    walk_held: true,
                    ..Stride::default()
                },
                &gaits,
                0.1,
            );
            let animation = if walking {
                assets::anim::WALK
            } else {
                assets::anim::IDLE
            };
            if state.current.anim != animation {
                state.play(Clip::new(animation, Tick(u64::from(tick))), 8);
            }
            let pose = sample_state(&rig, &set.anims, &state, f64::from(tick)).unwrap();
            let matrices = compose(&rig, &pose).unwrap();
            let pelvis_parent_inverse =
                (matrices[pelvis] * pose[pelvis].matrix().inverse()).inverse();
            let rotations = legs
                .map(|leg| [0, 1, 2].map(|i| matrices[leg[i]].to_scale_rotation_translation().1));
            let bones: Vec<_> = matrices.iter().map(|m| m.w_axis.truncate()).collect();
            let (markers, weights) = oxel_core::anim_state::sample_soles(
                oxel_demo::sole_markers::SOLES,
                &state,
                Tick(u64::from(tick)),
            )
            .unwrap();
            ground = walker.probe_ground(
                &mut physics,
                ground,
                markers,
                weights,
                scale,
                oxel_core::anim_state::sample_reach(
                    oxel_demo::sole_markers::SOLES,
                    &state,
                    Tick(u64::from(tick)),
                ),
            );
            let lowering = ground.map_or(0.0, |g| g.lowering);
            let mut target = [
                lowering,
                0.0,
                0.0,
                0.0,
                0.0,
                ground.map_or(0.0, |g| g.feet[0].weight),
                ground.map_or(0.0, |g| g.feet[1].weight),
                0.0,
                0.0,
                0.0,
            ];
            let tilt = std::array::from_fn(|i| {
                let normal = ground.map_or(DVec3::Y, |g| DVec3::from_array(g.feet[i].normal));
                let q = DQuat::from_rotation_arc(DVec3::Y, normal);
                DQuat::IDENTITY.slerp(
                    q,
                    (35f64.to_radians() / q.to_axis_angle().1.max(1e-12)).min(1.0),
                )
            });
            for i in 0..2 {
                let ball = bones[legs[i][3]];
                let desired = ground.map_or(ball - DVec3::Y * lowering, |g| {
                    DVec3::from_array(g.feet[i].sole)
                        .with_y(g.feet[i].sole[1] + ball.y - g.feet[i].authored_height)
                });
                let [hip, knee, ankle, ball] = legs[i].map(|j| bones[j]);
                let a = hip.distance(knee);
                let b = knee.distance(ankle);
                let offset = tilt[i] * (ball - ankle);
                let aim = desired - offset;
                let clamped = solve_two_bone(hip - DVec3::Y * lowering, aim, -DVec3::Z, a, b)
                    .unwrap()
                    .1;
                target[1 + 2 * i] = (clamped + offset).z;
                target[7 + i] = (clamped + offset).x;
                let d = clamped.distance(hip - DVec3::Y * lowering);
                target[2 + 2 * i] =
                    libm::acos(((d * d - a * a - b * b) / (2.0 * a * b)).clamp(-1.0, 1.0));
            }
            let planted =
                std::array::from_fn(|i| bones[legs[i][3]].y <= rest[legs[i][3]].w_axis.y + 0.005);
            let sagittal_limit = if stairs {
                legs.map(|leg| {
                    bones[leg[0]].distance(bones[leg[1]]) + bones[leg[1]].distance(bones[leg[2]])
                })
                .into_iter()
                .fold(f64::INFINITY, f64::min)
                    * 0.25
            } else {
                0.0
            };
            let bounds = [
                [0.0, GroundPose::MAX_LOWERING],
                [-20.0, 20.0],
                [0.0, std::f64::consts::PI],
                [-20.0, 20.0],
                [0.0, std::f64::consts::PI],
                [0.0, weights[0]],
                [0.0, weights[1]],
                [-2.0, 2.0],
                [-2.0, 2.0],
                [-sagittal_limit, sagittal_limit],
            ];
            frames.push(Frame {
                walker,
                state,
                pose,
                bones,
                rotations,
                pelvis_parent_inverse,
                ground,
                weights,
                planted,
                target,
                desired: target,
                tilt,
                bounds,
                cells: [None; 2],
            });
        }
        let mut sequence = Self {
            rig,
            physics,
            frames,
            legs,
            names: skeleton.bones.iter().map(|b| b.name.clone()).collect(),
            pelvis,
            scale,
            feasibility_only: false,
            spherical: false,
            target_blend: false,
        };
        // Preserve the existing support schedule as the first candidate.
        if stairs {
            sequence.measure_cells();
        }
        let mut required = (0.0_f64, 0, 0);
        for t in 32..sequence.frames.len() {
            for i in 0..2 {
                if sequence.frames[t].planted[i] && sequence.frames[t - 1].planted[i] {
                    let a = sequence.support(t, sequence.frames[t].target, i).unwrap();
                    let b = sequence
                        .support(t - 1, sequence.frames[t - 1].target, i)
                        .unwrap();
                    let bound = (a - b).abs() * scale - 0.06;
                    if bound > required.0 {
                        required = (bound, t, i);
                    }
                }
            }
        }
        if report {
            println!("fixed tread schedule necessary correction bound {required:?}");
        }
        sequence
    }

    fn measure_cells(&mut self) {
        for t in 0..self.frames.len() {
            for i in 0..2 {
                if !self.frames[t].planted[i] {
                    continue;
                }
                let f = &self.frames[t];
                let correction = self.points(t, f.target).0;
                let at = f.walker.body.feet
                    + DQuat::from_rotation_y(f.walker.facing)
                        * (f.bones[self.legs[i][3]] + correction[4 + i * 4])
                        * self.scale;
                let hit = self
                    .physics
                    .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                    .unwrap();
                if hit.normal.y < 0.99999 {
                    continue;
                }
                let mut axes = [[0.0; 2]; 2];
                for (axis, component) in [0, 2].into_iter().enumerate() {
                    for (end, sign) in [(0, -1.0), (1, 1.0)] {
                        let mut inside = at[component];
                        let mut boundary = at[component] + sign * 2.0;
                        for j in 1..=100 {
                            let mut probe = at;
                            probe[component] += sign * f64::from(j) * 0.02;
                            let support = self.physics.ray_cast(
                                probe + DVec3::Y,
                                -DVec3::Y,
                                2.0,
                                HitFilter::WORLD,
                            );
                            if support.is_none_or(|h| (h.point.y - hit.point.y).abs() > 0.001) {
                                let mut outside = probe[component];
                                for _ in 0..24 {
                                    probe[component] = (inside + outside) * 0.5;
                                    if self
                                        .physics
                                        .ray_cast(
                                            probe + DVec3::Y,
                                            -DVec3::Y,
                                            2.0,
                                            HitFilter::WORLD,
                                        )
                                        .is_some_and(|h| (h.point.y - hit.point.y).abs() < 0.001)
                                    {
                                        inside = probe[component];
                                    } else {
                                        outside = probe[component];
                                    }
                                }
                                boundary = inside - sign * 1e-6;
                                break;
                            }
                            inside = probe[component];
                        }
                        axes[axis][end] = boundary;
                    }
                }
                self.frames[t].cells[i] = Some(SupportCell {
                    height: hit.point.y,
                    axes,
                    gradient: [0.0; 2],
                });
            }
        }
    }

    // An analytic evaluation of the exact renderer solve, for cheap search.
    // Its complete bone result is checked with apply_ground after searching.
    fn sole(&self, tick: usize, target: [f64; DOF], i: usize) -> DVec3 {
        let f = &self.frames[tick];
        let [hip, knee, ankle, ball] = self.legs[i].map(|j| f.bones[j]);
        let a = hip.distance(knee);
        let b = knee.distance(ankle);
        let reach2 = a * a + b * b + 2.0 * a * b * libm::cos(target[2 + i * 2]);
        let offset = f.tilt[i] * (ball - ankle);
        if self.spherical {
            let sagittal = target[1 + i * 2];
            let lateral = target[7 + i];
            let direction = DVec3::new(
                libm::sin(lateral),
                -libm::cos(lateral) * libm::cos(sagittal),
                libm::cos(lateral) * libm::sin(sagittal),
            );
            return hip - DVec3::Y * target[0]
                + DVec3::Z * target[9]
                + direction * reach2.max(0.0).sqrt()
                + offset;
        }
        let dx = target[7 + i] - offset.x - hip.x;
        let dz = target[1 + i * 2] - offset.z - hip.z - target[9];
        let vertical = (reach2 - dx * dx - dz * dz).max(0.0).sqrt();
        DVec3::new(
            target[7 + i],
            hip.y - target[0] - vertical + offset.y,
            target[1 + i * 2],
        )
    }

    fn points(&self, tick: usize, target: [f64; DOF]) -> ([DVec3; 9], f64) {
        if self.neutral(tick) {
            return ([DVec3::ZERO; 9], 0.0);
        }
        let f = &self.frames[tick];
        let displacement = -DVec3::Y * target[0] + DVec3::Z * target[9];
        let mut out = [displacement; 9];
        let mut excess = 0.0_f64;
        for i in 0..2 {
            let [hip, knee, ankle, ball] = self.legs[i].map(|j| f.bones[j]);
            let hip = hip + displacement;
            let weight = target[5 + i].clamp(0.0, 1.0);
            let tilt = if self.target_blend {
                DQuat::IDENTITY.slerp(f.tilt[i], weight)
            } else {
                f.tilt[i]
            };
            let sole = if self.target_blend {
                (ball + displacement).lerp(self.sole(tick, target, i), weight)
            } else {
                self.sole(tick, target, i)
            };
            let aim = sole - tilt * (ball - ankle);
            let thigh = f.bones[self.legs[i][0]].distance(knee);
            let calf = knee.distance(ankle);
            if weight == 0.0 {
                continue;
            }
            excess = excess.max((aim.distance(hip) - thigh - calf).max(0.0));
            let (new_knee, new_ankle) = solve_two_bone(hip, aim, -DVec3::Z, thigh, calf).unwrap();
            if self.target_blend {
                for (j, p) in [hip, new_knee, new_ankle, new_ankle + tilt * (ball - ankle)]
                    .into_iter()
                    .enumerate()
                {
                    out[1 + i * 4 + j] = p - f.bones[self.legs[i][j]];
                }
                continue;
            }
            let a = DQuat::from_rotation_arc(
                (knee - f.bones[self.legs[i][0]]).normalize(),
                (new_knee - hip).normalize(),
            );
            let b = DQuat::from_rotation_arc(
                (a * (ankle - knee)).normalize(),
                (new_ankle - new_knee).normalize(),
            );
            let [thigh_r, calf_r, foot_r] = f.rotations[i];
            let [thigh_i, calf_i, foot_i, _] = self.legs[i];
            let parent = thigh_r * f.pose[thigh_i].rot.inverse();
            let thigh_full = parent.inverse() * a * thigh_r;
            let calf_full = (a * thigh_r).inverse() * b * a * calf_r;
            let foot_full = (b * a * calf_r).inverse() * f.tilt[i] * foot_r;
            let thigh_blend = parent * f.pose[thigh_i].rot.slerp(thigh_full, weight).normalize();
            let calf_blend = thigh_blend * f.pose[calf_i].rot.slerp(calf_full, weight).normalize();
            let foot_blend = calf_blend * f.pose[foot_i].rot.slerp(foot_full, weight).normalize();
            let posed_knee = hip + thigh_blend * thigh_r.inverse() * (knee - f.bones[thigh_i]);
            let posed_ankle = posed_knee + calf_blend * calf_r.inverse() * (ankle - knee);
            let posed_ball = posed_ankle + foot_blend * foot_r.inverse() * (ball - ankle);
            for (j, p) in [hip, posed_knee, posed_ankle, posed_ball]
                .into_iter()
                .enumerate()
            {
                out[1 + i * 4 + j] = p - f.bones[self.legs[i][j]];
            }
        }
        (out, excess)
    }

    fn support(&mut self, tick: usize, target: [f64; DOF], i: usize) -> Option<f64> {
        let points = self.points(tick, target).0;
        self.support_points(tick, &points, i)
    }

    fn support_points(&mut self, tick: usize, points: &[DVec3; 9], i: usize) -> Option<f64> {
        let f = &self.frames[tick];
        let rot = DQuat::from_rotation_y(f.walker.facing);
        let actual = points[4 + i * 4] + f.bones[self.legs[i][3]];
        let at = f.walker.body.feet + rot * actual * self.scale;
        self.physics
            .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
            .map(|h| (h.point.y - f.walker.body.feet.y) / self.scale)
    }

    fn local_residuals(
        &mut self,
        t: usize,
        target: [f64; DOF],
        evaluation: ([DVec3; 9], f64),
    ) -> Vec<f64> {
        let (p, excess) = evaluation;
        let mut out = vec![
            100.0 * (excess - 0.0002 / self.scale).max(0.0),
            100.0 * (-target[0]).max(0.0),
            100.0 * (target[0] - GroundPose::MAX_LOWERING).max(0.0),
        ];
        for i in 0..2 {
            let planted = self.frames[t].planted[i];
            let error = if planted {
                self.frames[t].cells[i]
                    .map(|cell| (cell.height - self.frames[t].walker.body.feet.y) / self.scale)
                    .or_else(|| self.support_points(t, &p, i))
                    .map_or(10.0, |h| p[4 + i * 4].y - h)
            } else {
                0.0
            };
            out.push(100.0 * (error.abs() - SEARCH_BOUND / self.scale).max(0.0) * error.signum());
        }
        let f = &self.frames[t];
        for i in 0..2 {
            let at = f.walker.body.feet
                + DQuat::from_rotation_y(f.walker.facing)
                    * (f.bones[self.legs[i][3]] + p[4 + i * 4])
                    * self.scale;
            for (axis, component) in [0, 2].into_iter().enumerate() {
                let error = f.cells[i].map_or(0.0, |c| {
                    (c.axes[axis][0] - at[component]).max(0.0)
                        + (at[component] - c.axes[axis][1]).max(0.0)
                });
                out.push(100.0 * error / self.scale);
            }
        }
        let preference = if self.feasibility_only { 0.0 } else { 1.0 };
        out.push(preference * 0.01 * (target[0] - f.desired[0]));
        for i in 0..2 {
            out.push(preference * 0.01 * (target[1 + i * 2] - f.desired[1 + i * 2]));
            out.push(preference * 0.01 * (target[2 + i * 2] - f.desired[2 + i * 2]));
            let swing = preference * (1.0 - f.weights[i]) * 0.04;
            let ball = f.bones[self.legs[i][3]] - DVec3::Y * target[0];
            let sole = self.sole(t, target, i);
            out.push(swing * (target[1 + i * 2] - ball.z));
            out.push(swing * (sole.y - ball.y));
        }
        if f.ground.is_none() && (t < 30 || t + 16 >= self.frames.len()) {
            for (a, b) in target.into_iter().zip(f.desired) {
                out.push(100.0 * (a - b));
            }
        }
        out
    }

    fn edge_residuals(&self, a: [DVec3; 9], b: [DVec3; 9]) -> Vec<f64> {
        let mut out = Vec::new();
        for (a, b) in a.into_iter().zip(b) {
            let d = a - b;
            out.extend((d * if self.feasibility_only { 0.0 } else { 1.0 }).to_array());
            out.push(100.0 * (d.length() - SEARCH_BOUND / self.scale).max(0.0));
        }
        out
    }

    fn objective(&mut self, targets: &[[f64; DOF]]) -> f64 {
        let points: Vec<_> = targets
            .iter()
            .enumerate()
            .map(|(t, &p)| self.points(t, p))
            .collect();
        let mut loss = 0.0;
        for (t, &p) in targets.iter().enumerate() {
            loss += self
                .local_residuals(t, p, points[t])
                .iter()
                .map(|r| r * r)
                .sum::<f64>();
            if t > 0 {
                loss += self
                    .edge_residuals(points[t].0, points[t - 1].0)
                    .iter()
                    .map(|r| r * r)
                    .sum::<f64>();
            }
        }
        loss
    }

    fn optimize(&mut self, feasibility_from_start: bool) {
        // Gauss-Newton over the complete recorded sequence. Only adjacent
        // correction differences couple frames, so the normal equations are
        // block tridiagonal. This is an offline feasibility tool, not a planner.
        let mut targets: Vec<_> = self.frames.iter().map(|f| f.target).collect();
        for iteration in 0..600 {
            self.feasibility_only = feasibility_from_start || iteration >= 80;
            let n = targets.len();
            let points: Vec<_> = targets
                .iter()
                .enumerate()
                .map(|(t, &p)| self.points(t, p))
                .collect();
            let mut diagonal = vec![[[0.0; DOF]; DOF]; n];
            let mut lower = vec![[[0.0; DOF]; DOF]; n];
            let mut rhs = vec![[0.0; DOF]; n];
            let eps = DIFFERENCE_STEP;
            let mut increments: Vec<[f64; DOF]> = targets
                .iter()
                .enumerate()
                .map(|(t, p)| {
                    std::array::from_fn(|a| {
                        if p[a] + eps > self.frames[t].bounds[a][1] {
                            -eps
                        } else {
                            eps
                        }
                    })
                })
                .collect();
            let mut shifted: Vec<[([DVec3; 9], f64); DOF]> = targets
                .iter()
                .enumerate()
                .map(|(t, &p)| {
                    std::array::from_fn(|axis| {
                        let mut q = p;
                        q[axis] += increments[t][axis];
                        self.points(t, q)
                    })
                })
                .collect();
            for t in 0..n {
                let residual = self.local_residuals(t, targets[t], points[t]);
                let derivatives: [Vec<f64>; DOF] = std::array::from_fn(|axis| {
                    let mut q = targets[t];
                    q[axis] += increments[t][axis];
                    let mut moved = self.local_residuals(t, q, shifted[t][axis]);
                    let jump = |r: &[f64]| {
                        r[3..5]
                            .iter()
                            .zip(&residual[3..5])
                            .fold(0.0_f64, |m, (a, b)| m.max((a - b).abs()))
                    };
                    // Never differentiate a support plane through a riser.
                    // Use the other side when a tiny parameter perturbation
                    // changes the final posed sole's tread.
                    if jump(&moved) > 1.0 {
                        let mut reverse = targets[t];
                        reverse[axis] -= increments[t][axis];
                        let [lo, hi] = self.frames[t].bounds[axis];
                        if (lo..=hi).contains(&reverse[axis]) {
                            let evaluation = self.points(t, reverse);
                            let alternative = self.local_residuals(t, reverse, evaluation);
                            if jump(&alternative) < jump(&moved) {
                                increments[t][axis] = -increments[t][axis];
                                shifted[t][axis] = evaluation;
                                moved = alternative;
                            }
                        }
                    }
                    moved
                        .iter()
                        .zip(&residual)
                        .map(|(a, b)| (a - b) / increments[t][axis])
                        .collect()
                });
                for a in 0..DOF {
                    for r in 0..residual.len() {
                        rhs[t][a] -= derivatives[a][r] * residual[r];
                        for b in 0..DOF {
                            diagonal[t][a][b] += derivatives[a][r] * derivatives[b][r];
                        }
                    }
                }
                if t == 0 {
                    continue;
                }
                let edge = self.edge_residuals(points[t].0, points[t - 1].0);
                let da: [Vec<f64>; DOF] = std::array::from_fn(|axis| {
                    self.edge_residuals(shifted[t][axis].0, points[t - 1].0)
                        .iter()
                        .zip(&edge)
                        .map(|(a, b)| (a - b) / increments[t][axis])
                        .collect()
                });
                let db: [Vec<f64>; DOF] = std::array::from_fn(|axis| {
                    self.edge_residuals(points[t].0, shifted[t - 1][axis].0)
                        .iter()
                        .zip(&edge)
                        .map(|(a, b)| (a - b) / increments[t - 1][axis])
                        .collect()
                });
                for a in 0..DOF {
                    for r in 0..edge.len() {
                        rhs[t][a] -= da[a][r] * edge[r];
                        rhs[t - 1][a] -= db[a][r] * edge[r];
                        for b in 0..DOF {
                            diagonal[t][a][b] += da[a][r] * da[b][r];
                            diagonal[t - 1][a][b] += db[a][r] * db[b][r];
                            lower[t][a][b] += da[a][r] * db[b][r];
                        }
                    }
                }
            }
            for d in &mut diagonal {
                for (i, row) in d.iter_mut().enumerate() {
                    row[i] += 0.01;
                }
            }
            let gradient: Vec<[f64; DOF]> = rhs
                .iter()
                .zip(&diagonal)
                .map(|(b, d)| std::array::from_fn(|a| b[a] / d[a][a].max(1e-6)))
                .collect();
            // Active bounds depend on the coupled Newton direction, rather
            // than on a coordinate's partial gradient in isolation.
            let mut active = vec![[false; DOF]; n];
            let mut step = block_solve(diagonal.clone(), &lower, rhs.clone());
            for _ in 0..2 * DOF {
                let mut changed = false;
                for t in 0..n {
                    for a in 0..DOF {
                        let [lo, hi] = self.frames[t].bounds[a];
                        if !active[t][a]
                            && ((targets[t][a] <= lo + 1e-7 && step[t][a] < 0.0)
                                || (targets[t][a] >= hi - 1e-7 && step[t][a] > 0.0))
                        {
                            active[t][a] = true;
                            changed = true;
                            diagonal[t][a][a] += 1e12;
                            rhs[t][a] = 0.0;
                        }
                    }
                }
                if !changed {
                    break;
                }
                step = block_solve(diagonal.clone(), &lower, rhs.clone());
            }
            let largest = step.iter().flatten().fold(0.0_f64, |m, d| m.max(d.abs()));
            let trust = (0.05 / largest.max(0.05)).min(1.0);
            let before = self.objective(&targets);
            let mut accepted = false;
            let mut best_loss = before;
            let mut best_targets = None;
            for (direction, mut rate) in [(&step, trust), (&gradient, 1.0)] {
                for _ in 0..14 {
                    let trial: Vec<_> = targets
                        .iter()
                        .zip(direction)
                        .enumerate()
                        .map(|(t, (p, d))| {
                            let mut q: [f64; DOF] = std::array::from_fn(|i| p[i] + d[i] * rate);
                            for (i, v) in q.iter_mut().enumerate() {
                                *v = v.clamp(
                                    self.frames[t].bounds[i][0],
                                    self.frames[t].bounds[i][1],
                                );
                            }
                            q
                        })
                        .collect();
                    let after = self.objective(&trial);
                    if after < best_loss {
                        best_loss = after;
                        best_targets = Some(trial);
                    }
                    if after < before {
                        break;
                    }
                    rate *= 0.5;
                }
            }
            if let Some(best) = best_targets {
                targets = best;
                accepted = true;
            }
            if iteration % 20 == 0 {
                println!("iteration {iteration} loss {before:.6}");
            }
            if self.admissible(&targets) {
                println!("feasible analytical trajectory at iteration {iteration}");
                break;
            }
            if !accepted {
                break;
            }
        }
        for (f, p) in self.frames.iter_mut().zip(targets) {
            f.target = p;
        }
    }

    fn world_sole(&self, t: usize, target: [f64; DOF], i: usize) -> DVec3 {
        let f = &self.frames[t];
        f.walker.body.feet
            + DQuat::from_rotation_y(f.walker.facing)
                * (f.bones[self.legs[i][3]] + self.points(t, target).0[4 + i * 4])
                * self.scale
    }

    fn polish_cells(&mut self) {
        // Remove tiny support-region violations left by the least-squares
        // penalty. Even a micrometre across a riser changes the support by a
        // full tread. Full renderer and motion checks still follow this step.
        for t in 0..self.frames.len() {
            for i in 0..2 {
                let Some(cell) = self.frames[t].cells[i] else {
                    continue;
                };
                for _ in 0..8 {
                    let target = self.frames[t].target;
                    let at = self.world_sole(t, target, i);
                    let guard = 10.0 * DIFFERENCE_STEP;
                    let dx = at.x.clamp(cell.axes[0][0] + guard, cell.axes[0][1] - guard) - at.x;
                    let dz = at.z.clamp(cell.axes[1][0] + guard, cell.axes[1][1] - guard) - at.z;
                    if dx.abs() + dz.abs() < 1e-10 || dx.abs() + dz.abs() > 0.005 {
                        break;
                    }
                    let jacobian = [7 + i, 1 + i * 2].map(|axis| {
                        let mut q = target;
                        q[axis] += DIFFERENCE_STEP;
                        (self.world_sole(t, q, i) - at) / DIFFERENCE_STEP
                    });
                    let det = jacobian[0].x * jacobian[1].z - jacobian[1].x * jacobian[0].z;
                    if det.abs() < 1e-10 {
                        break;
                    }
                    let corrections = [
                        (dx * jacobian[1].z - dz * jacobian[1].x) / det,
                        (jacobian[0].x * dz - jacobian[0].z * dx) / det,
                    ];
                    for (axis, delta) in [7 + i, 1 + i * 2].into_iter().zip(corrections) {
                        let [lo, hi] = self.frames[t].bounds[axis];
                        self.frames[t].target[axis] = (target[axis] + delta).clamp(lo, hi);
                    }
                }
            }
        }
    }

    fn admissible(&mut self, targets: &[[f64; DOF]]) -> bool {
        let points: Vec<_> = targets
            .iter()
            .enumerate()
            .map(|(t, &p)| self.points(t, p))
            .collect();
        for t in 31..targets.len() {
            if points[t].1 * self.scale > 0.0005 {
                return false;
            }
            for i in 0..2 {
                if self.frames[t].planted[i] {
                    let Some(h) = self.support(t, targets[t], i) else {
                        return false;
                    };
                    if (points[t].0[4 + i * 4].y - h).abs() * self.scale > 0.03 {
                        return false;
                    }
                }
            }
            for (a, b) in points[t].0.iter().zip(points[t - 1].0) {
                if a.distance(b) * self.scale > 0.03 {
                    return false;
                }
            }
        }
        true
    }

    fn trace(&mut self, stairs: bool) {
        self.trace_named(stairs, "r4");
    }

    fn trace_named(&mut self, stairs: bool, round: &str) {
        use std::fmt::Write;
        let mut text = String::from(
            "tick,body_y,body_z,plant_l,plant_r,clip_weight_l,clip_weight_r,lower,z_l,flex_l,z_r,flex_r,weight_l,weight_r,x_l,x_r,raw_y_l,raw_y_r,posed_y_l,posed_y_r,support_l,support_r,posed_x_l,posed_z_l,posed_x_r,posed_z_r,pelvis_z\n",
        );
        if self.spherical {
            text = text
                .replace(
                    "z_l,flex_l,z_r,flex_r",
                    "sagittal_l,flex_l,sagittal_r,flex_r",
                )
                .replace("x_l,x_r,raw_y_l", "lateral_l,lateral_r,raw_y_l");
        }
        for t in 0..self.frames.len() {
            let p = self.frames[t].target;
            let supports = [0, 1].map(|i| self.support(t, p, i).unwrap_or(f64::NAN));
            let f = &self.frames[t];
            let points = self.points(t, p).0;
            let actual = [0, 1].map(|i| f.bones[self.legs[i][3]] + points[4 + i * 4]);
            write!(text, "{t}").unwrap();
            for value in [
                f.walker.body.feet.y,
                f.walker.body.feet.z,
                if f.planted[0] { 1.0 } else { 0.0 },
                if f.planted[1] { 1.0 } else { 0.0 },
                f.weights[0],
                f.weights[1],
                p[0],
                p[1],
                p[2],
                p[3],
                p[4],
                p[5],
                p[6],
                p[7],
                p[8],
                self.sole(t, p, 0).y,
                self.sole(t, p, 1).y,
                actual[0].y,
                actual[1].y,
                supports[0],
                supports[1],
                actual[0].x,
                actual[0].z,
                actual[1].x,
                actual[1].z,
                p[9],
            ] {
                write!(text, ",{value}").unwrap();
            }
            text.push('\n');
        }
        let path = std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join(format!(
            "../../.orchestration/tasks/trajectory-{round}-{stairs}-{:.0}.csv",
            self.scale * 180.0
        ));
        std::fs::create_dir_all(path.parent().unwrap()).unwrap();
        std::fs::write(path, text).unwrap();
    }

    fn posed(&self, t: usize) -> Vec<DVec3> {
        let f = &self.frames[t];
        let mut pose = f.pose.clone();
        let ground = GroundPose {
            shape: None,
            flat_ticks: 0,
            origin: f.walker.body.feet.to_array(),
            facing: f.walker.facing,
            elevation: f.walker.body.feet.y,
            lowering: f.target[0],
            feet: std::array::from_fn(|i| FootContact {
                yaw: 0.0,
                authored_height: f.bones[self.legs[i][3]].y,
                height_offset: 0.0,
                sole: if self.target_blend {
                    (f.bones[self.legs[i][3]] - DVec3::Y * f.target[0] + DVec3::Z * f.target[9])
                        .lerp(self.sole(t, f.target, i), f.target[5 + i])
                        .to_array()
                } else {
                    self.sole(t, f.target, i).to_array()
                },
                normal: (if self.target_blend {
                    DQuat::IDENTITY.slerp(f.tilt[i], f.target[5 + i])
                } else {
                    f.tilt[i]
                } * DVec3::Y)
                    .to_array(),
                weight: if self.target_blend && f.target[5 + i] > 0.0 {
                    1.0
                } else {
                    f.target[5 + i]
                },
            }),
        };
        if !self.neutral(t) {
            pose[self.pelvis].pos += f
                .pelvis_parent_inverse
                .transform_vector3(DVec3::Z * f.target[9]);
            apply_ground(&self.rig, &mut pose, Some(&ground)).unwrap();
        }
        compose(&self.rig, &pose)
            .unwrap()
            .iter()
            .map(|m| m.w_axis.truncate())
            .collect()
    }

    fn assert_runtime_baseline(&self) {
        for (t, f) in self.frames.iter().enumerate() {
            let mut original = f.pose.clone();
            apply_ground(&self.rig, &mut original, f.ground.as_ref()).unwrap();
            let runtime = compose(&self.rig, &original).unwrap();
            for (i, (a, b)) in self.posed(t).iter().zip(runtime).enumerate() {
                assert!(
                    a.distance(b.w_axis.truncate()) < 1e-6,
                    "baseline scale {} tick {t} bone {} differs by {} m",
                    self.scale,
                    self.names[i],
                    a.distance(b.w_axis.truncate())
                );
            }
        }
    }

    fn check(&mut self, label: &str) -> bool {
        let mut previous = None;
        let mut previous_correction: Option<Vec<DVec3>> = None;
        let mut first = None;
        let mut maxima = [0.0_f64; 4];
        let mut worst_correction_at = (0, 0);
        for t in 0..self.frames.len() {
            let f = &self.frames[t];
            for (axis, (value, [lo, hi])) in f.target.iter().zip(f.bounds).enumerate() {
                assert!(
                    *value >= lo - 1e-12 && *value <= hi + 1e-12,
                    "trajectory parameter {axis}={value} outside {lo}..={hi} at tick {t}"
                );
            }
            let bones = self.posed(t);
            if self.neutral(t) {
                assert_eq!(bones, f.bones, "flat release changed the original pose");
            }
            let correction: Vec<_> = bones
                .iter()
                .zip(&f.bones)
                .map(|(a, b)| (*a - *b) * self.scale)
                .collect();
            let (analytic, reach) = self.points(t, f.target);
            for i in 0..2 {
                for j in 0..4 {
                    assert!(
                        correction[self.legs[i][j]].distance(analytic[1 + i * 4 + j] * self.scale)
                            < 1e-6,
                        "analytic mismatch tick {t}"
                    );
                }
            }
            let rot = DQuat::from_rotation_y(f.walker.facing);
            let positions: Vec<_> = bones
                .iter()
                .map(|p| f.walker.body.feet + rot * *p * self.scale)
                .collect();
            let planted = f.planted;
            if t > 30 {
                maxima[3] = maxima[3].max(reach * self.scale);
                if reach * self.scale > 0.001 && first.is_none() {
                    first = Some(format!("reach tick {t}: {}", reach * self.scale));
                }
                for i in 0..2 {
                    if planted[i] {
                        let at = positions[self.legs[i][3]];
                        let support = self
                            .physics
                            .ray_cast(at + DVec3::Y, -DVec3::Y, 2.0, HitFilter::WORLD)
                            .expect("support under final renderer-posed sole");
                        let error =
                            (at.y - f.bones[self.legs[i][3]].y * self.scale - support.point.y)
                                .abs();
                        maxima[0] = maxima[0].max(error);
                        if error > 0.03 && first.is_none() {
                            first = Some(format!("landing/support tick {t} foot {i}: {error}"));
                        }
                    }
                }
                if let Some(old) = &previous {
                    let old: &Vec<DVec3> = old;
                    for (a, b) in positions.iter().zip(old) {
                        maxima[1] = maxima[1].max(a.distance(*b));
                        if a.distance(*b) > 0.15 && first.is_none() {
                            first = Some(format!("absolute motion tick {t}: {}", a.distance(*b)));
                        }
                    }
                }
                if let Some(old) = &previous_correction {
                    for (i, (a, b)) in correction.iter().zip(old).enumerate() {
                        if a.distance(*b) > maxima[2] {
                            worst_correction_at = (t, i);
                            maxima[2] = a.distance(*b);
                        }
                        if a.distance(*b) > 0.03 && first.is_none() {
                            first = Some(format!(
                                "correction tick {t} bone {}: {}",
                                self.names[i],
                                a.distance(*b)
                            ));
                        }
                    }
                }
            }
            previous = Some(positions);
            previous_correction = Some(correction);
        }
        println!(
            "trajectory {label} scale {}: sole/motion/correction/reach {maxima:?}; correction maximum at tick {} bone {}; first {first:?}",
            self.scale, worst_correction_at.0, self.names[worst_correction_at.1]
        );
        first.is_none()
    }
}

type Matrix = [[f64; DOF]; DOF];

fn inverse(matrix: Matrix) -> Matrix {
    let mut rows = [[0.0; 2 * DOF]; DOF];
    for i in 0..DOF {
        for j in 0..DOF {
            rows[i][j] = matrix[i][j];
        }
        rows[i][DOF + i] = 1.0;
    }
    for col in 0..DOF {
        let pivot = (col..DOF)
            .max_by(|&a, &b| rows[a][col].abs().total_cmp(&rows[b][col].abs()))
            .unwrap();
        rows.swap(col, pivot);
        let divisor = rows[col][col];
        assert!(divisor.abs() > 1e-14, "singular damped trajectory solve");
        for value in &mut rows[col] {
            *value /= divisor;
        }
        let pivot_row = rows[col];
        for (i, row) in rows.iter_mut().enumerate() {
            if i != col {
                let factor = row[col];
                for (value, pivot) in row.iter_mut().zip(pivot_row) {
                    *value -= factor * pivot;
                }
            }
        }
    }
    std::array::from_fn(|i| std::array::from_fn(|j| rows[i][DOF + j]))
}

fn block_solve(
    mut diagonal: Vec<Matrix>,
    lower: &[Matrix],
    mut rhs: Vec<[f64; DOF]>,
) -> Vec<[f64; DOF]> {
    let n = diagonal.len();
    let mut inverses = vec![[[0.0; DOF]; DOF]; n];
    for t in 0..n {
        if t > 0 {
            let e: Matrix = std::array::from_fn(|a| {
                std::array::from_fn(|b| {
                    (0..DOF)
                        .map(|k| lower[t][a][k] * inverses[t - 1][k][b])
                        .sum()
                })
            });
            for a in 0..DOF {
                for b in 0..DOF {
                    diagonal[t][a][b] -= (0..DOF).map(|k| e[a][k] * lower[t][b][k]).sum::<f64>();
                }
                rhs[t][a] -= (0..DOF).map(|k| e[a][k] * rhs[t - 1][k]).sum::<f64>();
            }
        }
        inverses[t] = inverse(diagonal[t]);
    }
    let mut out = vec![[0.0; DOF]; n];
    for t in (0..n).rev() {
        let mut b = rhs[t];
        if t + 1 < n {
            for a in 0..DOF {
                b[a] -= (0..DOF)
                    .map(|k| lower[t + 1][k][a] * out[t + 1][k])
                    .sum::<f64>();
            }
        }
        out[t] = std::array::from_fn(|a| (0..DOF).map(|k| inverses[t][a][k] * b[k]).sum());
    }
    out
}

#[test]
#[ignore = "legacy rotation-blend trajectory model; planner research deferred after option C"]
fn analytic_probe_matches_renderer() {
    for stairs in [false, true] {
        for height in [1.4, 1.8, 2.1] {
            let mut sequence = Sequence::record(stairs, height / 1.8);
            sequence.assert_runtime_baseline();
            let _ = sequence.check("analytic renderer equivalence");
            sequence.use_spherical_targets();
            sequence.assert_runtime_baseline();
        }
    }
}

#[test]
#[ignore = "historical fixed-tread search; reproduces the rejected round-4 warm starts"]
fn recorded_trajectory_feasibility() {
    let mut passed = true;
    for stairs in [false, true] {
        for height in [1.4, 1.8, 2.1] {
            let mut sequence = Sequence::record(stairs, height / 1.8);
            sequence.assert_runtime_baseline();
            assert!(sequence.frames.iter().any(|f| f.ground.is_some()));
            sequence.check(if stairs {
                "initial stairs"
            } else {
                "initial slope"
            });
            let mut feasible = false;
            for refinement in 0..3 {
                sequence.optimize(refinement > 0);
                sequence.polish_cells();
                sequence.trace(stairs);
                let label = format!("optimized stairs={stairs} refinement={refinement}");
                if sequence.check(&label) {
                    feasible = true;
                    break;
                }
            }
            passed &= feasible;
        }
    }
    assert!(passed, "no feasible recorded trajectory established");
}
