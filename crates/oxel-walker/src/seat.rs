//! Somebody on a seat. Their hips are on it, their hands hold the bars or the wheel and
//! their feet stand on pegs, pedals or the ground, however all of these move.
use crate::skeleton::{FINGERS, JOINTS, Joint, PERSON, Placed, Pose};
use glam::{DMat3, DQuat, DVec3};
use oxel_ground::Location;

/// All in the axes of the vehicle: +X to the left, +Y up, +Z ahead.
#[derive(Clone, Copy, Debug)]
pub struct Seat {
    pub hips: DVec3,
    /// How far the trunk leans ahead, rad, and to the left.
    pub leans: [f64; 2],
    /// Left and right. Where the middle of the hand is, and the way its palm looks.
    pub hands: [DVec3; 2],
    pub palms: [DVec3; 2],
    /// Where the ball of each foot stands.
    pub feet: [DVec3; 2],
    /// How far the toes point down, rad.
    pub toes: [f64; 2],
    /// The way they look.
    pub gaze: DVec3,
}

impl Seat {
    /// How far the middle of each hand stays away from what it is to hold.
    pub fn gaps(&self) -> [f64; 2] {
        let pose = sit(Location::ZERO, DQuat::IDENTITY, self);
        self.gaps_in(&pose)
    }

    /// Gaps in a particular fitted pose, metres.
    pub fn gaps_in(&self, pose: &Pose) -> [f64; 2] {
        std::array::from_fn(|side| {
            let at = |joint: Joint| DVec3::from_array(pose.joints[joint as usize + side].at);
            let way = (at(Joint::Middle1L) - at(Joint::HandL)).normalize();
            let palm = self.palms[side].normalize();
            (at(Joint::HandL) + way * PALM[0] + palm * PALM[1] - self.hands[side]).length()
        })
    }
}

/// From the wrist to the middle of a closed hand, along it and out of the palm.
const PALM: [f64; 2] = [0.085, 0.03];
/// From the ball of the foot down to the sole.
const SOLE: f64 = oxel_ground::systems::person::BALL[1];

#[cfg(test)]
fn head(joint: usize) -> DVec3 {
    DVec3::from_array(PERSON.heads[joint])
}
/// The turn that takes the first pair of directions to the second. The first of each pair
/// counts, the other one only says how it is twisted about that.
fn onto(from: [DVec3; 2], to: [DVec3; 2]) -> DQuat {
    let axes = |[a, b]: [DVec3; 2]| {
        let a = a.normalize();
        let c = a.cross(b).normalize();
        DMat3::from_cols(a, c.cross(a), c)
    };
    DQuat::from_mat3(&(axes(to) * axes(from).transpose())).normalize()
}
/// The middle joint of a limb of two bones, and where its end gets to. `pole` is the
/// way that the middle points.
fn bend(root: DVec3, end: DVec3, [upper, lower]: [f64; 2], pole: DVec3) -> [DVec3; 2] {
    let way = end - root;
    let far = way
        .length()
        .clamp((upper - lower).abs() + 1e-3, 0.999 * (upper + lower));
    let way = way.normalize();
    let along = (far * far + upper * upper - lower * lower) / (2. * far);
    let aside = (pole - way * pole.dot(way)).normalize();
    let out = (upper * upper - along * along).max(0.).sqrt();
    [root + way * along + aside * out, root + way * far]
}

/// `at` is where the vehicle counts from and `turn` how it stands in the world.
pub fn sit(at: Location, turn: DQuat, seat: &Seat) -> Pose {
    fit(at, turn, seat, None)
}

/// Fit a seat with the same boots and reach as the operating rider.
pub fn fit(at: Location, turn: DQuat, seat: &Seat, vehicle: Option<&oxel_ground::Vehicle>) -> Pose {
    use Joint::*;
    let stance = vehicle.and_then(|v| v.stance.as_deref());
    let size = stance.map_or(1., |s| s.person.scale());
    let head = |joint| DVec3::from_array(PERSON.fitted(joint, size));
    let mut places = [DVec3::ZERO; JOINTS];
    let mut turns = [DQuat::IDENTITY; JOINTS];
    let [ahead, aside] = seat.leans;
    let trunk =
        |share: f64| DQuat::from_rotation_z(-aside * share) * DQuat::from_rotation_x(ahead * share);
    // The back gets rounder from the hips up. On a motorcycle saddle the
    // pelvis stays level with the seat while the upper trunk counter-leans.
    let hip = 0.35;
    let pelvis = DQuat::from_rotation_z(if stance.is_some() { 0. } else { -aside * hip })
        * DQuat::from_rotation_x(ahead * hip);
    let bones = [
        (Pelvis, Pelvis, pelvis),
        (Spine, Pelvis, trunk(0.7)),
        (Chest, Spine, trunk(1.)),
        (Neck, Chest, trunk(0.75)),
    ];
    let hang = |places: &mut [DVec3; JOINTS], turns: &[DQuat; JOINTS], joint: Joint, on: Joint| {
        let (joint, on) = (joint as usize, on as usize);
        places[joint] = places[on] + turns[on] * (head(joint) - head(on));
    };
    places[Pelvis as usize] = seat.hips;
    for (joint, on, way) in bones {
        if joint != Pelvis {
            hang(&mut places, &turns, joint, on);
        }
        turns[joint as usize] = way;
    }
    hang(&mut places, &turns, Head, Neck);
    let looks = onto([DVec3::Z, DVec3::Y], [seat.gaze, DVec3::Y]);
    turns[Head as usize] = turns[Neck as usize].slerp(looks, 0.8);
    for side in 0..2 {
        let left = if side == 0 { 1. } else { -1. };
        let of = |joint: Joint| joint as usize + side;
        // Down to the wrist, with the elbow out and down.
        let [clavicle, upper, fore, hand, knuckle] =
            [ClavicleL, UpperArmL, ForearmL, HandL, Middle1L].map(of);
        let chest = Chest as usize;
        for joint in [clavicle, upper] {
            places[joint] = places[chest] + turns[chest] * (head(joint) - head(chest));
        }
        turns[clavicle] = turns[chest];
        let bone = |a: usize, b: usize| head(b) - head(a);
        let lengths = [bone(upper, fore).length(), bone(fore, hand).length()];
        let (grip, palm) = (seat.hands[side], seat.palms[side].normalize());
        let shoulder = places[upper];
        // The hand goes on from the arm and lies flat on what it holds.
        let reach = (grip - shoulder).normalize();
        let flat = (reach - palm * palm.dot(reach)).normalize();
        let wrist = grip - flat * PALM[0] - palm * PALM[1];
        let elbow = DVec3::new(left * 0.8, -0.7, -0.2);
        let [middle, end] = bend(shoulder, wrist, lengths, elbow);
        (places[fore], places[hand]) = (middle, end);
        let hinge = (middle - shoulder).cross(end - middle).normalize();
        let rest = -DVec3::X;
        turns[upper] = onto([bone(upper, fore), rest], [middle - shoulder, hinge]);
        turns[fore] = onto([bone(fore, hand), rest], [end - middle, hinge]);
        let inward = DVec3::new(-left, 0., 0.);
        turns[hand] = onto([bone(hand, knuckle), inward], [flat, palm]);
        // Closed around it, each finger about the row of the knuckles, the thumb by less.
        let finger = |f, k| Joint::finger(f, k, side == 1) as usize;
        let row = (bone(finger(1, 0), finger(4, 0)) * left).normalize();
        for f in 0..FINGERS {
            let curl = if f == 0 { 0.8 } else { 2.2 };
            let mut parent = hand;
            for (k, bent) in [0.4, 0.75, 1.].into_iter().enumerate() {
                let joint = finger(f, k);
                places[joint] = places[parent] + turns[parent] * bone(parent, joint);
                turns[joint] = turns[hand] * DQuat::from_axis_angle(row, bent * curl);
                parent = joint;
            }
        }
        // And to the ankle, with the knee ahead and a little out.
        let [thigh, shin, foot, toes] = [ThighL, ShinL, FootL, ToesL].map(of);
        let hips = Pelvis as usize;
        places[thigh] = places[hips] + turns[hips] * (head(thigh) - head(hips));
        let lengths = [bone(thigh, shin).length(), bone(shin, foot).length()];
        let stands = DQuat::from_rotation_y(left * 0.12) * DQuat::from_rotation_x(seat.toes[side]);
        let (stands, toe) = stance.map_or((stands, stands), |s| {
            let f = s.feet[side];
            let normal = DVec3::from_array(f.normal);
            let forward = DVec3::from_array(f.forward);
            let flat = DQuat::from_mat3(&DMat3::from_cols(normal.cross(forward), normal, forward));
            let ankle = flat * DQuat::from_rotation_x(f.pitch);
            // The boot flexes at the ball. The toe stays on the road as the heel rises.
            (stands.slerp(ankle, f.out), stands.slerp(flat, f.out))
        });
        let ball = seat.feet[side] + toe * (DVec3::Y * SOLE);
        let ankle = ball - stands * bone(foot, toes);
        let knee = DVec3::new(left * 0.25, 0.5, 1.);
        let [middle, end] = bend(places[thigh], ankle, lengths, knee);
        (places[shin], places[foot]) = (middle, end);
        let hinge = (middle - places[thigh]).cross(end - middle).normalize();
        turns[thigh] = onto(
            [bone(thigh, shin), DVec3::X],
            [middle - places[thigh], hinge],
        );
        turns[shin] = onto([bone(shin, foot), DVec3::X], [end - middle, hinge]);
        turns[foot] = stands;
        places[toes] = places[foot] + stands * bone(foot, toes);
        turns[toes] = toe;
    }
    Pose {
        place: at,
        joints: std::array::from_fn(|i| Placed {
            at: (turn * places[i]).to_array(),
            turn: (turn * turns[i]).to_array(),
        }),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// On a motorcycle, in a car and with one foot on the ground.
    fn seats() -> [Seat; 3] {
        let both = |x: f64, y: f64, z: f64| [DVec3::new(x, y, z), DVec3::new(-x, y, z)];
        let rides = Seat {
            hips: DVec3::new(0., 0.1, -0.25),
            leans: [0.25, 0.],
            hands: both(0.4, 0.27, 0.3),
            palms: [-DVec3::Y; 2],
            feet: both(0.24, -0.49, -0.09),
            toes: [0.; 2],
            gaze: DVec3::Z,
        };
        let drives = Seat {
            hips: DVec3::new(0.35, 0.2, 0.),
            leans: [-0.35, 0.],
            hands: [DVec3::new(0.53, 0.55, 0.42), DVec3::new(0.17, 0.55, 0.42)],
            palms: [-DVec3::X, DVec3::X],
            feet: [DVec3::new(0.47, 0.05, 0.75), DVec3::new(0.25, 0.05, 0.75)],
            toes: [-0.6; 2],
            gaze: DVec3::Z,
        };
        let mut stands = rides;
        stands.feet[0] = DVec3::new(0.3, -0.85, -0.12);
        stands.leans[1] = 0.1;
        [rides, drives, stands]
    }

    #[test]
    fn bones_keep_their_length_and_hands_and_feet_reach() {
        for (n, seat) in seats().iter().enumerate() {
            let pose = sit(Location::ZERO, DQuat::IDENTITY, seat);
            let at = |j: usize| DVec3::from_array(pose.joints[j].at);
            let turn = |j: usize| DQuat::from_array(pose.joints[j].turn);
            for pair in [
                [Joint::Pelvis, Joint::Spine],
                [Joint::Spine, Joint::Chest],
                [Joint::Chest, Joint::Neck],
                [Joint::Neck, Joint::Head],
                [Joint::UpperArmL, Joint::ForearmL],
                [Joint::ForearmL, Joint::HandL],
                [Joint::HandL, Joint::Middle1L],
                [Joint::Middle1L, Joint::Middle2L],
                [Joint::Thumb2L, Joint::Thumb3L],
                [Joint::ThighL, Joint::ShinL],
                [Joint::ShinL, Joint::FootL],
                [Joint::FootL, Joint::ToesL],
            ] {
                let sides = if (pair[1] as usize) < 5 { 1 } else { 2 };
                for side in 0..sides {
                    let [a, b] = pair.map(|j| j as usize + side);
                    let [a, b] = if sides == 1 {
                        pair.map(|j| j as usize)
                    } else {
                        [a, b]
                    };
                    // Where the turn of a bone says that its end is, the next one begins.
                    let end = at(a) + turn(a) * (head(b) - head(a));
                    assert!((end - at(b)).length() < 1e-6, "seat {n}: {pair:?} {side}");
                }
            }
            for side in 0..2 {
                let toes = Joint::ToesL as usize + side;
                let sole = at(toes) - turn(toes) * (DVec3::Y * SOLE);
                assert!(
                    (sole - seat.feet[side]).length() < 0.02,
                    "seat {n}, foot {side}: {sole} for {}",
                    seat.feet[side]
                );
                let hand = Joint::HandL as usize + side;
                assert!(
                    (at(hand) - seat.hands[side]).length() < 0.11,
                    "seat {n}, hand {side}"
                );
            }
        }
    }
}
