//! From a pose to what the graphics card bends the mesh with.
//!
//! A person's skin and sleeves follow a turn of the hand all along the forearm.
//! The skeleton has one joint for that, so three pairs of helpers sit between:
//! they share the place of a joint and take the turn about the bone's own axis
//! wholly or not at all. The vertex shader blends screws (dual quaternions),
//! which keeps the girth of a bent or wrung limb.
pub(super) mod garment;
use super::asset::Point;
use crate::skeleton::{JOINTS, Joint, PERSON, Placed, Pose};
use bytemuck::Zeroable;
use glam::{DQuat, DVec3, Vec3};
use oxel_ground_render::skin::{Anchor, Screw};

/// The skeleton, six helpers for twist, six for folds and the tool.
pub const PALETTE: usize = HELD + 1;
pub const HELD: usize = garment::END;

#[derive(Clone, Copy)]
struct Limb {
    joint: Joint,
    /// Next joint, where the bone ends.
    end: Joint,
    /// Whose turn about the bone counts: the one before or the one after.
    other: Joint,
    helper: usize,
    /// Where along the bone the skin changes from one to the other.
    span: [f32; 2],
    /// The helper is the one at the far end.
    far: bool,
}

const LIMBS: [Limb; 6] = {
    use Joint::*;
    const fn arm(joint: Joint, end: Joint, helper: usize) -> Limb {
        Limb {
            joint,
            end,
            other: end,
            helper,
            span: [0.12, 0.96],
            far: true,
        }
    }
    const fn root(joint: Joint, end: Joint, other: Joint, helper: usize, to: f32) -> Limb {
        Limb {
            joint,
            end,
            other,
            helper,
            span: [0.02, to],
            far: false,
        }
    }
    [
        arm(ForearmL, HandL, JOINTS),
        arm(ForearmR, HandR, JOINTS + 1),
        root(UpperArmL, ForearmL, ClavicleL, JOINTS + 2, 0.8),
        root(UpperArmR, ForearmR, ClavicleR, JOINTS + 3, 0.8),
        root(ThighL, ShinL, Pelvis, JOINTS + 4, 0.7),
        root(ThighR, ShinR, Pelvis, JOINTS + 5, 0.7),
    ]
};

/// All points whose strongest weight is on the same joint.
#[derive(Default)]
pub struct Reach {
    others: f32,
    radii: Vec<(usize, f32)>,
}

fn root(i: usize) -> usize {
    if i < JOINTS {
        i
    } else if i < garment::KNEES {
        LIMBS[i - JOINTS].joint as usize
    } else {
        garment::root(i)
    }
}

impl Reach {
    pub fn of(points: &[Point], heads: &[[f32; 3]; JOINTS]) -> [Self; PALETTE] {
        let mut all = std::array::from_fn(|_| Self::default());
        for p in points {
            let group = &mut all[p.joints[0][0] as usize];
            group.others = group
                .others
                .max(1. - f32::from(p.weights[0][0]) / f32::from(u8::MAX));
            for (&i, &w) in p.joints.iter().flatten().zip(p.weights.iter().flatten()) {
                if w == 0 {
                    break;
                }
                let i = usize::from(i);
                let at = if i == HELD {
                    Vec3::ZERO
                } else {
                    heads[root(i)].into()
                };
                let r = at.distance(p.position.into());
                if let Some((_, radius)) = group.radii.iter_mut().find(|(j, _)| *j == i) {
                    *radius = radius.max(r);
                } else {
                    group.radii.push((i, r));
                }
            }
        }
        all
    }

    pub fn radius(
        all: &[Self; PALETTE],
        pose: &Pose,
        held: Option<Placed>,
        joints: &[Screw; PALETTE],
    ) -> f32 {
        let pelvis = DVec3::from(pose.joints[0].at);
        let distance: [f32; PALETTE] = std::array::from_fn(|i| {
            let at = if i == HELD {
                held.map_or(pelvis, |p| p.at.into())
            } else {
                pose.joints[root(i)].at.into()
            };
            let slack = match i {
                i if (garment::KNEES..HELD).contains(&i) => garment::RISE as f32,
                _ => 0.,
            };
            pelvis.distance(at) as f32 + slack
        });
        let turn = |i: usize| glam::Vec4::from(joints[i].turn);
        let mut radius = 0_f32;
        for (i, group) in all.iter().enumerate() {
            if i == HELD && held.is_none() {
                continue;
            }
            // Relative to the pelvis the blend is the vector part of
            // sum(w_i p_i q_i) / sum(w_i q_i). Bound the numerator by the
            // largest reach and the denominator by its projection onto the
            // first turn. skin_bend flips every other turn to that side.
            let (mut far, mut dot) = (0_f32, 1_f32);
            for &(j, r) in &group.radii {
                far = far.max(distance[j] + r);
                dot = dot.min(turn(i).dot(turn(j)).abs());
            }
            radius = radius.max(far / (1. - group.others * (1. - dot)));
        }
        radius
    }
}

fn turn(p: &Placed) -> DQuat {
    let q = DQuat::from_array(p.turn);
    if q.length_squared() > 1e-10 {
        q.normalize()
    } else {
        DQuat::IDENTITY
    }
}

fn screw(at: DVec3, turn: DQuat, head: Vec3) -> Screw {
    let shift = at - turn * head.as_dvec3();
    let dual = DQuat::from_xyzw(shift.x, shift.y, shift.z, 0.) * turn * 0.5;
    Screw {
        turn: turn.as_quat().to_array(),
        dual: dual.as_quat().to_array(),
    }
}

/// The part of a turn that is about an axis.
fn about(q: DQuat, axis: DVec3) -> DQuat {
    let along = q.xyz().dot(axis);
    let v = axis * along;
    let t = DQuat::from_xyzw(v.x, v.y, v.z, q.w);
    if t.length_squared() > 1e-12 {
        t.normalize()
    } else {
        DQuat::IDENTITY
    }
}

/// How a limb lies when it only swings to `aim` from `rest`. The way leads
/// through `by`, the middle of what a joint can do. Straight away from there
/// the turn would jump, and no arm or leg gets to it.
fn swing(rest: DVec3, by: DVec3, aim: DVec3) -> DQuat {
    DQuat::from_rotation_arc(by, aim) * DQuat::from_rotation_arc(rest, by)
}

/// Points of the mesh at `p` go to `turn * p + shift`, from [`Pose::place`].
pub fn palette(pose: &Pose, held: Option<Placed>, heads: &[[f32; 3]; JOINTS]) -> [Screw; PALETTE] {
    let head = |j: Joint| Vec3::from_array(heads[j as usize]);
    let mut out = [Screw::zeroed(); PALETTE];
    for (i, joint) in pose.joints.iter().enumerate() {
        out[i] = screw(joint.at.into(), turn(joint), heads[i].into());
    }
    for limb in LIMBS {
        let at = &pose.joints[limb.joint as usize];
        let own = turn(at);
        let axis = (head(limb.end) - head(limb.joint)).as_dvec3().normalize();
        let other = turn(&pose.joints[limb.other as usize]);
        let helped = if limb.far {
            own * about(own.inverse() * other, axis)
        } else {
            let side = axis.x.signum();
            let by = match limb.joint {
                Joint::ThighL | Joint::ThighR => DVec3::new(side * 0.1, -0.5, 0.85),
                _ => DVec3::new(side * 0.72, -0.15, 0.62),
            };
            other
                * swing(
                    axis,
                    by.normalize(),
                    (other.inverse() * own * axis).normalize(),
                )
        };
        out[limb.helper] = screw(at.at.into(), helped.normalize(), head(limb.joint));
    }
    garment::drape(pose, heads, &mut out);
    if let Some(held) = held {
        out[HELD] = screw(held.at.into(), turn(&held), Vec3::ZERO);
    }
    out
}

/// Give the helpers their share of the skin along each limb.
pub fn share(point: &mut Point, heads: &[[f32; 3]; JOINTS]) {
    // Between trunk and arm part of the skin takes the mean of its places,
    // which the size of the tangent's sign tells the shader.
    use Joint::*;
    const ARM: [Joint; 6] = [UpperArmL, UpperArmR, ForearmL, ForearmR, HandL, HandR];
    let arm: f32 = point.joints[0]
        .iter()
        .zip(&point.weights[0])
        .filter(|(j, _)| {
            let j = usize::from(**j);
            j > ToesR as usize || ARM.iter().any(|&a| a as usize == j)
        })
        .map(|(_, &w)| f32::from(w) / 255.)
        .sum();
    let mean = 0.7 * 4. * arm * (1. - arm);
    let side = if point.tangent[3] < 0 { -1. } else { 1. };
    point.tangent[3] = (side * (0.5 + 0.5 * mean) * 32767.).round() as i16;
    let p = Vec3::from_array(point.position);
    // Four original joints can each share twist. Two further
    // weights are available to either face of a garment fold.
    let mut shares = [(0u8, 0f32); 10];
    let mut count = 0;
    for (j, w) in garment::weights(point, heads) {
        if w == 0. {
            continue;
        }
        let Some(limb) = LIMBS.iter().find(|l| l.joint as usize == usize::from(j)) else {
            shares[count] = (j, w);
            count += 1;
            continue;
        };
        let from = Vec3::from_array(heads[limb.joint as usize]);
        let bone = Vec3::from_array(heads[limb.end as usize]) - from;
        let t = (p - from).dot(bone) / bone.length_squared();
        let t = ((t - limb.span[0]) / (limb.span[1] - limb.span[0])).clamp(0., 1.);
        let t = t * t * (3. - 2. * t);
        let helped = if limb.far { t } else { 1. - t };
        shares[count] = (j, w * (1. - helped));
        shares[count + 1] = (limb.helper as u8, w * helped);
        count += 2;
    }
    let all = &mut shares[..count];
    all.sort_unstable_by(|a, b| b.1.total_cmp(&a.1).then(a.0.cmp(&b.0)));
    let all = &all[..all.len().min(8)];
    let sum: f32 = all.iter().map(|x| x.1).sum();
    let mut left = 255i32;
    (point.joints, point.weights) = ([[0; 4]; 2], [[0; 4]; 2]);
    for (i, &(j, w)) in all.iter().enumerate().skip(1) {
        let part = (255. * w / sum).round() as i32;
        left -= part;
        point.joints[i / 4][i % 4] = j;
        point.weights[i / 4][i % 4] = part as u8;
    }
    point.joints[0][0] = all[0].0;
    point.weights[0][0] = left.clamp(0, 255) as u8;
}

/// Exactly the input of skin_place in the figure shader, including the signed
/// normalized tangent's rounding. The coat corner may have different UVs.
pub(super) fn anchor(mut point: Point, heads: &[[f32; 3]; JOINTS]) -> Anchor {
    share(&mut point, heads);
    Anchor {
        position: point.position,
        linear: 2. * f32::from(point.tangent[3]).abs() / 32767. - 1.,
        joints: point.joints,
        weights: point.weights,
    }
}

/// Capsules in the shape at rest that stand for a person where only the sky
/// they stop counts, as WGSL: an end with the radius, the other with the joint.
pub fn shape() -> String {
    use Joint::*;
    let at = |j: Joint| PERSON.heads[j as usize];
    let mut all = vec![];
    for side in 0..2 {
        let pick = |l: Joint, r: Joint| if side == 0 { l } else { r };
        let (thigh, shin) = (pick(ThighL, ThighR), pick(ShinL, ShinR));
        let (foot, toes) = (pick(FootL, FootR), pick(ToesL, ToesR));
        let [x, _, z] = at(foot);
        let [tx, _, tz] = at(toes);
        all.push(([x, 0.05, z - 0.05], [tx, 0.045, tz + 0.02], 0.05, foot));
        all.push((at(shin), at(foot), 0.06, shin));
        all.push((at(thigh), at(shin), 0.085, thigh));
        all.push((
            at(pick(UpperArmL, UpperArmR)),
            at(pick(HandL, HandR)),
            0.05,
            pick(UpperArmL, UpperArmR),
        ));
    }
    all.push((at(Pelvis), at(Neck), 0.17, Spine));
    let lines: Vec<_> = all
        .iter()
        .map(|(a, b, r, j)| {
            let [a, b] =
                [a, b].map(|p| format!("{:?},{:?},{:?}", p[0] as f32, p[1] as f32, p[2] as f32));
            format!("mat2x4f(vec4f({a},{r:?}),vec4f({b},{}.))", *j as usize)
        })
        .collect();
    format!(
        "const FIGURE_JOINTS={PALETTE}u;const FIGURE_SHAPE=array<mat2x4f,{}>({});",
        all.len(),
        lines.join(",")
    )
}

fn go(s: &Screw, p: Vec3) -> Vec3 {
    let q = glam::Quat::from_array(s.turn);
    let shift = glam::Quat::from_array(s.dual) * q.conjugate() * 2.;
    q * p + shift.xyz()
}

/// The place of an anchor in metres from the pelvis after bending,
/// using the same blend of dual quaternions and linear weights as the shader.
pub fn bent(p: Anchor, bones: &[Screw]) -> Vec3 {
    use glam::Vec4;
    let at = Vec3::from(p.position);
    let (mut turn, mut dual, mut mean) = (Vec4::ZERO, Vec4::ZERO, Vec3::ZERO);
    let first = Vec4::from(bones[usize::from(p.joints[0][0])].turn);
    for (&j, &w) in p.joints.iter().flatten().zip(p.weights.iter().flatten()) {
        if w == 0 {
            break;
        }
        let s = bones[usize::from(j)];
        let q = Vec4::from(s.turn);
        let w = f32::from(w) / f32::from(u8::MAX);
        mean += w * go(&s, at);
        let w = if q.dot(first) < 0. { -w } else { w };
        turn += w * q;
        dual += w * Vec4::from(s.dual);
    }
    let size = turn.length().recip();
    let s = Screw {
        turn: (turn * size).into(),
        dual: (dual * size).into(),
    };
    let ratio = p.linear;
    go(&s, at).lerp(mean, if ratio < 0.01 { 0. } else { ratio })
}

#[cfg(test)]
#[path = "fitting.rs"]
mod fitting;

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Location;

    fn heads() -> [[f32; 3]; JOINTS] {
        PERSON.heads.map(|h| h.map(|x| x as f32))
    }
    pub(super) fn rest() -> Pose {
        Pose {
            place: Location::ZERO,
            joints: std::array::from_fn(|i| Placed {
                at: PERSON.heads[i],
                turn: [0., 0., 0., 1.],
            }),
        }
    }
    #[test]
    fn dirt_follows_the_bending_cloth_at_picture_rates() {
        use crate::{
            Intent, Person,
            draw::{asset, coat_joints, coat_segments},
        };
        use oxel_ground::{Column, Domain};
        use std::collections::HashMap;
        let a = asset::Asset::geometry(asset::PERSON).unwrap();
        let key = |p: [f32; 3]| p.map(f32::to_bits);
        let mut points = HashMap::new();
        for i in a.used(&a.near) {
            let mut p = a.points[i];
            share(&mut p, &a.heads);
            points.insert((key(p.position), p.joints, p.weights), p);
        }
        let mut pairs = vec![];
        for s in coat_segments().unwrap() {
            assert!(!s.anchors.is_empty());
            assert_eq!(s.anchors.len(), s.corners.len());
            for (&dirt, &local) in s.anchors.iter().zip(&s.corners).step_by(19) {
                let bind = Vec3::from(local) + Vec3::from(a.heads[s.joint as usize]);
                let cloth = points[&(key(dirt.position), dirt.joints, dirt.weights)];
                assert!(bind.distance(cloth.position.into()) < 1e-6);
                pairs.push((
                    Anchor {
                        position: cloth.position,
                        joints: cloth.joints,
                        weights: cloth.weights,
                        linear: 2. * f32::from(cloth.tangent[3]).abs() / 32767. - 1.,
                    },
                    dirt,
                ));
            }
        }
        assert!(pairs.len() > 700);
        let mut worst = [0f32; 3];
        for (gap, hz) in worst.iter_mut().zip([30, 60, 144]) {
            let mut ground = Domain::new_box(
                |_: [f64; 2]| Column {
                    hardness: 1.,
                    joints: 0.,
                    ..Column::default()
                },
                [[-1.5, -2.], [1.5, 16.]],
            );
            let mut man = Person::new(Location::ZERO, 0.);
            for tick in 0..2 * hz {
                man.intent = Intent {
                    go: [0., 1.],
                    run: tick < hz,
                    crouch: tick >= hz,
                    ..Intent::default()
                };
                ground.step_among(
                    1. / f64::from(hz),
                    Default::default(),
                    Some(man.at()),
                    &mut [&mut man],
                );
                let pose = man.shown().pose();
                let joints = palette(&pose, None, &a.heads);
                let coating = coat_joints(&pose);
                for &(cloth, dirt) in &pairs {
                    *gap = gap.max(bent(dirt, &coating).distance(bent(cloth, &joints)));
                }
            }
        }
        eprintln!("30, 60, 144 Hz offsets in m {worst:?}");
        assert!(
            worst.iter().all(|&gap| gap < 1e-5),
            "30, 60, 144 Hz offsets in m {worst:?}"
        );
    }

    #[test]
    fn a_blended_sleeve_can_reach_past_both_joints() {
        let mut pose = rest();
        let pelvis = DVec3::from(pose.joints[0].at);
        pose.joints[1].at = (pelvis + DVec3::X).into();
        pose.joints[2].at = (pelvis - DVec3::Z).into();
        pose.joints[2].turn = [0., 1., 0., 0.];
        let mut p = Point::zeroed();
        p.joints[0] = [1, 2, 0, 0];
        p.weights[0] = [128, 127, 0, 0];
        let mut bind = heads();
        bind[1..3].fill([0.; 3]);
        let reach = Reach::of(&[p], &bind);
        let joints = palette(&pose, None, &bind);
        let radius = Reach::radius(&reach, &pose, None, &joints);
        // Both transformed offsets times their respective turns equal +X.
        let blended = 255. / 128_f32.hypot(127.);
        assert!((blended..=2.).contains(&radius));
    }

    #[test]
    fn the_shape_at_rest_stays_as_it_was_made() {
        let p = Vec3::new(0.3, 0.9, 0.1);
        for (i, s) in palette(&rest(), None, &heads())
            .iter()
            .enumerate()
            .take(HELD)
        {
            assert!(go(s, p).distance(p) < 1e-6, "{i}");
        }
    }

    #[test]
    fn a_turned_hand_turns_the_forearm_and_not_the_elbow() {
        let mut pose = rest();
        let axis = (DVec3::from(PERSON.heads[Joint::HandL as usize])
            - DVec3::from(PERSON.heads[Joint::ForearmL as usize]))
        .normalize();
        let wrung = DQuat::from_axis_angle(axis, 1.2);
        pose.joints[Joint::HandL as usize].turn = wrung.to_array();
        let all = palette(&pose, None, &heads());
        let helper = glam::Quat::from_array(all[JOINTS].turn);
        assert!(helper.angle_between(wrung.as_quat()) < 1e-5);
        assert_eq!(all[Joint::ForearmL as usize].turn, [0., 0., 0., 1.]);
    }

    #[test]
    fn a_raised_arm_has_no_sudden_turn() {
        // Every way an arm can point, in small steps: the helper follows.
        let heads = heads();
        let mut last: Option<glam::Quat> = None;
        for i in 0..=2000 {
            let a = f64::from(i) / 2000. * std::f64::consts::TAU;
            // From hanging, forward and up over the head, and down outside.
            let aim = DVec3::new(0.35 + 0.3 * a.sin(), -a.cos(), 0.45 + 0.5 * a.sin()).normalize();
            let axis = (DVec3::from(PERSON.heads[Joint::ForearmL as usize])
                - DVec3::from(PERSON.heads[Joint::UpperArmL as usize]))
            .normalize();
            let mut pose = rest();
            pose.joints[Joint::UpperArmL as usize].turn =
                DQuat::from_rotation_arc(axis, aim).to_array();
            let now = glam::Quat::from_array(palette(&pose, None, &heads)[JOINTS + 2].turn);
            if let Some(last) = last {
                assert!(last.dot(now).abs() > 0.999, "a jump at {i}");
            }
            last = Some(now);
        }
    }

    #[test]
    fn shares_keep_the_whole_weight() {
        let mut p = Point::zeroed();
        p.position = [0.27, 1.05, 0.];
        p.joints[0] = [Joint::ForearmL as u8, Joint::UpperArmL as u8, 0, 0];
        p.weights[0] = [200, 55, 0, 0];
        share(&mut p, &heads());
        assert_eq!(
            p.weights
                .iter()
                .flatten()
                .map(|&w| u32::from(w))
                .sum::<u32>(),
            255
        );
        assert!(p.joints[0].contains(&(JOINTS as u8)));
    }
}
