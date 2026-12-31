//! The waist stays on the pelvis. The jacket rests on the rising thigh
//! only at the front. Cloth on the inside of a flexing knee has excess
//! length, which goes into a pair of folds fixed in material coordinates.
//! The same helpers go to the colour, shadow, ray and coat passes.
use super::{DQuat, DVec3, JOINTS, Joint, PALETTE, Point, Pose, Screw, Vec3, screw, turn};
use Joint::*;

pub(super) const KNEES: usize = JOINTS + 6;
const HEM: usize = KNEES + 4;
pub(super) const END: usize = HEM + 2;

pub(super) fn root(i: usize) -> usize {
    if i < HEM {
        ShinL as usize + (i - KNEES) % 2
    } else {
        Pelvis as usize
    }
}

// Bounds on helper travel used by the broad phase, in metres.
const FOLD: f64 = 0.034;
const SLOPE: f64 = 0.54;
const BACK: f64 = 0.070;
pub(super) const RISE: f64 = 0.072;

pub(super) fn drape(pose: &Pose, heads: &[[f32; 3]; JOINTS], out: &mut [Screw; PALETTE]) {
    let waist = &pose.joints[Pelvis as usize];
    let belt = turn(waist);
    for side in 0..2 {
        let thigh = turn(&pose.joints[ThighL as usize + side]);
        let k = ShinL as usize + side;
        let knee = &pose.joints[k];
        let shin = turn(knee);
        // The back of the trouser leg shortens as the thigh and shin
        // close. The fold follows the bisector and grows with flexion.
        let mid = thigh.slerp(shin, 0.5);
        let bent = 0.5 * (1. - (thigh * DVec3::Y).dot(shin * DVec3::Y)).clamp(0., 2.);
        // Two opposite slopes also turn the normal. Swing them about
        // the back of the fabric, so its thickness stays at the crease.
        let at = DVec3::from(knee.at) - mid * DVec3::Z * (BACK + FOLD * bent);
        let pivot = Vec3::from(heads[k]) - Vec3::Z * (BACK as f32);
        for (offset, sign) in [(0, 1.), (2, -1.)] {
            let faces = mid * DQuat::from_rotation_x(sign * SLOPE * bent);
            out[KNEES + offset + side] = screw(at, faces, pivot);
        }

        // At walking angles the leg swings clear. Once the knee comes up
        // against the jacket it pushes the hem up and a little forward.
        let leg = belt.inverse() * (thigh * -DVec3::Y);
        let contact = ((1. + leg.y - 0.15) / 0.85).clamp(0., 1.) * leg.z.max(0.);
        let up = belt * DVec3::new(0., 0.96, 0.28) * (RISE * contact);
        out[HEM + side] = screw(
            DVec3::from(waist.at) + up,
            belt,
            heads[Pelvis as usize].into(),
        );
    }
}

fn smooth(t: f32) -> f32 {
    let u = t.clamp(0., 1.);
    u * u * (3. - 2. * u)
}

/// Weights in the same units as the asset. Distribute twist afterwards.
pub(super) fn weights(p: &Point, heads: &[[f32; 3]; JOINTS]) -> [(u8, f32); 6] {
    let mut weights = [(0, 0.); 6];
    for (i, v) in weights[..4].iter_mut().enumerate() {
        *v = (p.joints[0][i], f32::from(p.weights[0][i]));
    }
    let [_, weave, piece, outdoors] = p.cover;
    let leg = |j: u8| (ThighL as u8..=ShinR as u8).contains(&j);
    if outdoors == 0 || !weights.iter().any(|&(j, w)| leg(j) && w > 0.) {
        return weights;
    }
    let [x, y, z] = p.position;
    let hip = heads[ThighL as usize][1];
    let side = usize::from(x < 0.);
    let thigh = ThighL as usize + side;
    let shin = ShinL as usize + side;
    let knee = Vec3::from(heads[shin]);
    // The upper parts of both legs are sewn together. The blend narrows
    // to leave the separate trouser legs free below the crotch.
    let seam = 0.098 * smooth((y - hip + 0.263) / 0.15);
    let left = smooth(0.5 + 0.5 * x / seam.max(0.00001));
    if piece == 0
        && (weave == 3 || (weave == 4 && y > hip - 0.14))
        && y > knee.y - 0.19
        && y < hip + 0.09
    {
        let front = smooth((z + 0.02) / 0.14);
        if y > knee.y + 0.125 {
            let hangs = smooth((hip - y - 0.045 + 0.03 * front) / 0.245);
            return [
                (Pelvis as u8, 255. * (1. - hangs)),
                (ThighL as u8, 255. * hangs * left),
                (ThighR as u8, 255. * hangs * (1. - left)),
                (0, 0.),
                (0, 0.),
                (0, 0.),
            ];
        }
        let shin_share = smooth((knee.y + 0.125 - y) / 0.25);
        let behind = smooth((knee.z - z) / 0.074);
        let (s, c) = ((y - knee.y) * 80. + (x.abs() - knee.x.abs()) * 11.).sin_cos();
        let fold = 4. * shin_share * (1. - shin_share) * behind * (0.63 + 0.37 * c);
        return [
            (thigh as u8, 255. * (1. - shin_share) * (1. - fold)),
            (shin as u8, 255. * shin_share * (1. - fold)),
            ((KNEES + side) as u8, 127.5 * fold * (1. + s)),
            ((KNEES + side + 2) as u8, 127.5 * fold * (1. - s)),
            (0, 0.),
            (0, 0.),
        ];
    }
    if (1..=3).contains(&piece) {
        // Keep the original influence of the spine. Only return what
        // hung from the leg to the belt and the two sides of the hem.
        let pushed = smooth((z + 0.03) / 0.16) * smooth((hip + 0.04 - y) / 0.15);
        let mut carried = 0.;
        for (j, w) in &mut weights {
            if leg(*j) {
                carried += *w;
                *w = 0.;
            }
        }
        let waist = weights
            .iter()
            .position(|v| v.0 == Pelvis as u8 && v.1 > 0.)
            .or_else(|| weights.iter().position(|v| v.1 == 0.))
            .expect("material was on a thigh");
        weights[waist] = (Pelvis as u8, weights[waist].1 + carried * (1. - pushed));
        weights[4] = (HEM as u8, carried * pushed * left);
        weights[5] = ((HEM + 1) as u8, carried * pushed * (1. - left));
    }
    weights
}
