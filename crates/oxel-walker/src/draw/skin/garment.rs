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

/// A texture seam has more than one copy of a point. Work out the
/// waistband binding once from the cloth side, preserving authored
/// splits such as a belt over the trousers. The four original weights
/// and the position identify a welded point, independently of the UVs.
pub(in crate::draw) fn bind(points: &mut [Point], heads: &[[f32; 3]; JOINTS]) {
    use std::collections::HashMap;
    let mut waist = HashMap::new();
    let hip = heads[ThighL as usize][1];
    let knee = heads[ShinL as usize][1];
    let key = |p: &Point| (p.position.map(f32::to_bits), p.joints[0], p.weights[0]);
    let band = |p: &Point| p.position[1] > knee + 0.125 && p.position[1] < hip + 0.09;
    for p in points.iter().filter(|p| band(p)) {
        let [x, y, z] = p.position;
        if p.cover[2] != 0
            || !(p.cover[1] == 3 || p.cover[1] == 4 && y > hip - 0.14)
            || !p.joints[0]
                .into_iter()
                .zip(p.weights[0])
                .any(|(j, w)| leg(j) && w > 0)
        {
            continue;
        }
        waist.entry(key(p)).or_insert_with(|| {
            let front = smooth((z + 0.02) / 0.14);
            let hangs = smooth((hip - y - 0.045 + 0.03 * front) / 0.245);
            let both = (255. * hangs).round() as u8;
            let left = (f32::from(both) * left(x, y - hip)).round() as u8;
            [255 - both, left, both - left, 0]
        });
    }
    for p in points {
        if band(p)
            && let Some(&weights) = waist.get(&key(p))
        {
            p.joints[0] = [Pelvis as u8, ThighL as u8, ThighR as u8, 0];
            p.weights[0] = weights;
            p.cover[3] = 0;
        } else {
            p.cover[3] = 1;
        }
    }
}

fn leg(j: u8) -> bool {
    (ThighL as u8..=ShinR as u8).contains(&j)
}

fn left(x: f32, height: f32) -> f32 {
    // The blend narrows to leave separate legs free below the crotch.
    let seam = 0.098 * smooth((height + 0.263) / 0.15);
    smooth(0.5 + 0.5 * x / seam.max(0.00001))
}

/// Weights in the same units as the asset. Distribute twist afterwards.
pub(super) fn weights(p: &Point, heads: &[[f32; 3]; JOINTS]) -> [(u8, f32); 6] {
    let mut weights = [(0, 0.); 6];
    for (i, v) in weights[..4].iter_mut().enumerate() {
        *v = (p.joints[0][i], f32::from(p.weights[0][i]));
    }
    let [_, weave, piece, outdoors] = p.cover;
    if outdoors == 0 || !weights.iter().any(|&(j, w)| leg(j) && w > 0.) {
        return weights;
    }
    let [x, y, z] = p.position;
    let hip = heads[ThighL as usize][1];
    let side = usize::from(x < 0.);
    let thigh = ThighL as usize + side;
    let shin = ShinL as usize + side;
    let knee = Vec3::from(heads[shin]);
    if piece == 0 && weave == 3 && y > knee.y - 0.19 && y <= knee.y + 0.125 {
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
        let left = left(x, y - hip);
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
