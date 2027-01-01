//! Getting out from under something. Hands and a free boot push it up and away from where it
//! bears on them, and what they give it they get back at the shoulder and the hip. On elbows
//! and heels the hips go out along the ground, by the way on which the least of them is still
//! under it.
use super::{
    N, contact,
    control::{Field, Guide},
    dynamics::Tree,
    segment::Skeleton,
};
use crate::{Person, skeleton::Joint::*};
use glam::{DQuat as Rot, DVec3 as V};
use oxel_systems::{params, params::unit};
use std::f64::consts::TAU;

params! {
    /// How somebody gets out from under what fell on them.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct GetsFree {
        /// One arm of somebody who lies there, about half of what they press on a bench.
        pub arm: f64 = 340., "pushes with a hand by" [0.0..=900., "N", 10.];
        /// A free leg against it.
        pub leg: f64 = 800., "pushes with a boot by" [0.0..=2500., "N", 20.];
        /// Elbows and heels pull the hips along by no more than this.
        pub pulls: f64 = 600., "pulls itself out with" [0.0..=1500., "N", 20.];
        /// On elbows and knees they raise themselves by this share of what bears on the ground,
        /// so that less of them scrapes along it.
        pub raises: f64 = 0.65, "raises itself by" [0.0..=0.95, unit::PERCENT, 0.05];
        /// And by no more than this, in weights.
        pub carries: f64 = 1.3, "raises weights of" [0.2..=3., "", 0.1];
        /// How fast they come out.
        pub crawls: f64 = 0.7, "comes out at" [0.1..=2., "m/s", 0.05];
        /// Skin and cloth hold this share of what they bear, along the ground.
        pub grips: f64 = 0.8, "holds on the ground with" [0.1..=1.5, unit::PERCENT, 0.05];
        /// Whatever is closer over them than this keeps them down.
        pub over: f64 = 0.3, "lies under what is within" [0.05..=1., unit::CENTIMETRE, 0.05];
        /// They get up from under a light thing as they always do. What still lies on them after
        /// this long they work against.
        pub waits: f64 = 2., "gets up the usual way for" [0.0..=10., "s", 0.1];
        /// Whoever is not out after this long tries it the usual way again, and so on in turns.
        pub works: f64 = 2.5, "works at it for" [1.0..=1000., "s", 0.5];
        /// They look for the way out again after this long.
        pub looks: f64 = 0.4, "looks for the way out every" [0.1..=3., "s", 0.1];
        /// A foot is caught in it when they come out slower than this. Then they try another
        /// way.
        pub least: f64 = 0.12, "tries another way below" [0.0..=0.5, "m/s", 0.02];
        /// How long they try one way.
        pub tires: f64 = 1.1, "tries one way for" [0.2..=5., "s", 0.1];
        /// They draw up one knee and then the other. What lies on both legs comes to rest on one
        /// of them, and the other slips out.
        pub draws: f64 = 0.8, "draws up each knee for" [0.2..=3., "s", 0.1];
        /// Whoever is still bent over it after this long, with the boots on it and the hands
        /// on the ground, does not get up there. They crawl off it first.
        pub bends: f64 = 1.5, "bends over it for" [0.3..=6., "s", 0.1];
        /// And whoever leans on it for this long, half upright, never stands by themselves.
        pub leans: f64 = 3., "leans on it for" [0.5..=10., "s", 0.1];
        /// Whoever is down for longer than this is told of the other way out.
        pub asks: f64 = 7., "is told of the way out after" [1.0..=60., "s", 1.];
        /// Until arms and legs push with all that they have.
        pub strains: f64 = 0.3, "strains within" [0.05..=2., "s", 0.05];
        /// An arm or a leg gives it nothing from further away than this, and all from half as
        /// far.
        pub touches: f64 = 0.06, "pushes from within" [0.01..=0.3, unit::CENTIMETRE, 0.01];
    }
}

/// From the wrist to the palm of a bent hand, m.
const PALM: f64 = 0.09;
/// Half as thick as a forearm and a shin are on their way to the wrist and the ankle, m.
const THICK: [f64; 2] = [0.045, 0.055];

/// What one limb gives to what lies on them.
#[derive(Clone, Copy)]
pub(super) struct Press {
    /// Hand or boot: 0 and 1 the hands, 2 and 3 the boots.
    pub limb: usize,
    pub deck: usize,
    /// Where they want the palm or the sole, from the hips.
    pub goal: V,
    /// What touches it pushes here, from the hips.
    pub at: V,
    /// On the thing, N.
    pub force: V,
}

/// Something is over them that keeps them from getting up.
#[derive(Clone, Copy, Debug, PartialEq)]
pub(super) struct Pin {
    /// The way out, along the ground.
    pub out: V,
    /// How far that is, m.
    pub far: f64,
    /// For how long they have been at it, and since when they looked, s.
    pub since: f64,
    pub looked: f64,
    /// How long they have tried this way, s, and how far that brought them, m.
    pub tries: f64,
    pub went: f64,
    /// The last ways that led nowhere.
    pub vain: [V; 3],
    /// They hang over it.
    pub upon: bool,
}

/// Boxes that somebody knows of, in the frame of each.
struct Boxes<'a> {
    p: &'a Person,
    ahead: f64,
    /// What is below them counts too, unless it is as wide as a floor.
    upon: bool,
}
impl Boxes<'_> {
    /// Whether a ball there is under one of them, closer than `gap`. A place is from the hips.
    fn over(&self, at: V, radius: f64, gap: f64) -> Option<(usize, usize)> {
        let p = self.p;
        let at = V::from(p.hip) + at;
        for (k, d) in p.decks.iter().enumerate() {
            if d.boxes.is_empty() {
                continue;
            }
            let from = V::from(d.local(at.to_array(), p.origin, self.ahead));
            let up = V::from(d.local((at + V::Y).to_array(), p.origin, self.ahead)) - from;
            for (i, [low, high]) in d.boxes.iter().enumerate() {
                let (low, high) = (V::from(*low) - 0.7 * radius, V::from(*high) + 0.7 * radius);
                let (mut t0, mut t1) = (f64::MIN, f64::MAX);
                for a in 0..3 {
                    if up[a].abs() < 1e-9 {
                        if from[a] <= low[a] || from[a] >= high[a] {
                            (t0, t1) = (1., 0.);
                        }
                        continue;
                    }
                    let (u, v) = ((low[a] - from[a]) / up[a], (high[a] - from[a]) / up[a]);
                    (t0, t1) = (t0.max(u.min(v)), t1.min(u.max(v)));
                }
                // What is mostly below them bears them, and is no lid.
                let lid = t0 < gap && t1 > 0. && t0 + t1 > 0.;
                if t0 < t1 && (lid || self.upon && t0 < 0. && t1 > -gap && narrow(high - low)) {
                    return Some((k, i));
                }
            }
        }
        None
    }
}

/// Nobody can stand up on it as on a floor.
fn narrow(size: V) -> bool {
    let [x, y, z] = size.to_array();
    x.min(y).max(x.min(z)).max(y.min(z)) < 1.
}

/// Where of the box a limb presses, for a socket there, and how far that is. Both from the
/// hips. It is a place on the skin of the box that they can see from below or from the side, and
/// a bit away from its edges.
fn hold(p: &Person, k: usize, [low, high]: [V; 2], socket: V, ahead: f64) -> (V, f64) {
    let d = &p.decks[k];
    let base = V::from(p.hip);
    let from = V::from(d.local((base + socket).to_array(), p.origin, ahead));
    let inner = 0.06 * (high - low);
    let mut near = from.clamp(low + inner, high - inner);
    let skin = from.clamp(low, high);
    let faces = (from - skin).abs();
    if faces != V::ZERO {
        let axis = faces.max_position();
        near[axis] = skin[axis];
    }
    let at = V::from(d.world(near.to_array(), p.origin, ahead)) - base;
    (at, at.distance(socket))
}

/// Where the nearest part of a forearm and hand, or of a shin and boot, meets the box, and how far
/// that part is from it, as they are turned now. What lies close over a shoulder leaves no room
/// for a hand, and an elbow or a knee pushes it.
fn meets(
    p: &Person,
    k: usize,
    [low, high]: [V; 2],
    parts: impl Iterator<Item = (V, f64)>,
    ahead: f64,
) -> Option<(V, f64)> {
    let d = &p.decks[k];
    let base = V::from(p.hip);
    let met = parts.map(|(part, thick)| {
        let from = V::from(d.local((base + part).to_array(), p.origin, ahead));
        let skin = from.clamp(low, high);
        let at = V::from(d.world(skin.to_array(), p.origin, ahead)) - base;
        (at, (from.distance(skin) - thick).max(0.))
    });
    met.min_by(|a, b| a.1.total_cmp(&b.1))
}

/// Joints whose parts the thing can hold down. Arms get out by themselves.
fn body_parts(p: &Person, body: &Skeleton, tree: &Tree) -> Vec<(V, f64)> {
    let all = contact::parts(tree, body, p.stature.scale());
    all.filter(|(_, _, joint)| !(ClavicleL as usize..=HandR as usize).contains(joint))
        .map(|(at, r, _)| (at, r))
        .collect()
}

/// Whether something is right over them.
pub(super) fn under(p: &Person, body: &Skeleton, tree: &Tree, ahead: f64) -> bool {
    let boxes = Boxes {
        p,
        ahead,
        upon: false,
    };
    let over = p.gets_free.over;
    body_parts(p, body, tree)
        .iter()
        .any(|&(at, r)| boxes.over(at, r, over).is_some())
}

/// What lies on somebody, and how they get out from under it.
pub(super) fn look(
    p: &Person,
    body: &Skeleton,
    tree: &Tree,
    ahead: f64,
    was: Option<Pin>,
    (velocity, bent, h): (V, bool, f64),
) -> Option<Pin> {
    if p.decks.iter().all(|d| d.boxes.is_empty()) {
        return None;
    }
    let how = &p.gets_free;
    let upon = bent || was.is_some_and(|was| was.upon);
    let boxes = Boxes { p, ahead, upon };
    let parts = body_parts(p, body, tree);
    let under = |way: V| {
        parts
            .iter()
            .any(|&(at, r)| boxes.over(at + way, r, how.over).is_some())
    };
    if !under(V::ZERO) {
        return None;
    }
    let mut was = was.map(|was| Pin {
        since: was.since + h,
        looked: was.looked + h,
        tries: was.tries + h,
        went: was.went + h * velocity.dot(was.out),
        ..was
    });
    if let Some(was) = &mut was {
        if was.looked < how.looks {
            return Some(*was);
        }
        if was.tries > how.tires {
            if was.went < how.least * was.tries {
                was.vain = [was.out, was.vain[0], was.vain[1]];
            }
            (was.tries, was.went) = (0., 0.);
        }
    }
    let long = body.rotation(Pelvis as usize) * V::Y;
    let mut best = (f64::MAX, V::ZERO, 0.);
    for k in 0..16 {
        let (x, z) = (TAU * f64::from(k) / 16.).sin_cos();
        let out = V::new(x, 0., z);
        let far = (1..=14)
            .map(|i| 0.1 * f64::from(i))
            .find(|far| !under(*far * out));
        let far = far.unwrap_or(1.6);
        // Head first is easier than sideways, and that easier than feet first. Who has
        // started one way keeps to it.
        let kept = was.map_or(0., |was| {
            let vain = was.vain.map(|v| v.dot(out).max(0.).powi(2));
            let keeps = if was.vain[0] == was.out { 0. } else { 0.15 };
            keeps * (1. - was.out.dot(out)) + 0.6 * vain.iter().sum::<f64>()
        });
        let cost = far - 0.12 * long.dot(out) + kept;
        if cost < best.0 {
            best = (cost, out, far);
        }
    }
    let fresh = Pin {
        out: best.1,
        far: best.2,
        since: 0.,
        looked: 0.,
        tries: 0.,
        went: 0.,
        vain: [V::ZERO; 3],
        upon,
    };
    Some(was.map_or(fresh, |was| Pin {
        out: best.1,
        far: best.2,
        looked: 0.,
        ..was
    }))
}

/// Which limbs reach the thing, and what they give it.
pub(super) fn presses(
    p: &Person,
    body: &Skeleton,
    tree: &Tree,
    pin: &Pin,
    strength: f64,
    ahead: f64,
) -> Vec<Press> {
    let how = &p.gets_free;
    let scale = p.stature.scale();
    let boxes = Boxes {
        p,
        ahead,
        upon: false,
    };
    let mut on: Vec<(usize, [V; 2])> = vec![];
    for (at, r) in body_parts(p, body, tree) {
        if let Some((k, i)) = boxes.over(at, r, how.over) {
            let one = (k, p.decks[k].boxes[i].map(V::from));
            if !on.contains(&one) {
                on.push(one);
            }
        }
    }
    let ease = strength * (pin.since / how.strains).clamp(0., 1.);
    let front = body.rotation(Chest as usize) * V::Z;
    let mut all = vec![];
    for limb in 0..4 {
        let leg = limb >= 2;
        let (socket, end) = if leg {
            (ThighL as usize + limb - 2, FootL as usize + limb - 2)
        } else {
            (UpperArmL as usize + limb, HandL as usize + limb)
        };
        // A leg that is under it can not push it.
        let low = [end - 2, end].map(|j| tree.link[j].joint);
        if leg
            && low
                .iter()
                .any(|&at| boxes.over(at, 0.08, how.over).is_some())
        {
            continue;
        }
        let from = tree.link[socket].joint;
        let reach = if leg { 0.88 } else { 0.62 } * scale;
        let holds = on
            .iter()
            .map(|&(k, sides)| (k, sides, hold(p, k, sides, from, ahead)));
        let Some((deck, sides, (goal, far))) = holds.min_by(|a, b| a.2.1.total_cmp(&b.2.1)) else {
            continue;
        };
        if far > reach || far < 0.05 {
            continue;
        }
        // Nobody pushes with an arm what lies on their back. On their elbows they pull instead.
        if !leg && (goal - from).dot(front) < -0.2 * far {
            continue;
        }
        // Only what is on it pushes it. The rest is on its way there.
        let [bend, tip] = [end - 2, end].map(|j| tree.link[j].joint);
        let bone = [0.5, 0.75, 1.].map(|share| (bend.lerp(tip, share), THICK[usize::from(leg)]));
        let parts = contact::parts(tree, body, scale)
            .filter(|(.., joint)| [end - 2, end].contains(joint))
            .map(|(at, r, _)| (at, r))
            .chain(bone.map(|(at, r)| (at, r * scale)));
        let Some((at, off)) = meets(p, deck, sides, parts, ahead) else {
            continue;
        };
        let on = (2. * (1. - off / how.touches)).clamp(0., 1.);
        // Along the limb, so that no joint has to hold it. Never down onto themselves, and
        // not the way that they go.
        let mut way = (at - from).normalize_or_zero();
        way.y = way.y.max(0.);
        way -= pin.out * way.dot(pin.out).max(0.);
        let force = way * ease * on * if leg { how.leg } else { how.arm };
        all.push(Press {
            limb,
            deck,
            goal,
            at,
            force,
        });
    }
    all
}

/// Elbows, heels and the back take the hips out along the ground, as hard as what bears them
/// holds.
pub(super) fn drag(
    p: &Person,
    tree: &Tree,
    support: &[f64; N],
    pin: &Pin,
    velocity: V,
    strength: f64,
) -> Guide {
    let how = &p.gets_free;
    let bears = support.iter().sum::<f64>();
    let weight = tree.mass * p.gravity.max(0.1);
    let up = (how.raises * bears).min(strength * how.carries * weight);
    let up = up * (pin.since / how.strains).clamp(0., 1.);
    // What they raise themselves on is what they pull with.
    let most = (strength * how.pulls).min(how.grips * up);
    let fast = how.crawls * (pin.since / how.strains).clamp(0., 1.);
    let mut ask = (pin.out * fast - V::new(velocity.x, 0., velocity.z)) * 12. * tree.mass;
    ask.y = 0.;
    let over = (0..N).map(|i| tree.link[i].joint * support[i]).sum::<V>() / bears.max(1.);
    Guide {
        force: ask.clamp_length_max(most) + V::Y * up,
        torque: V::ZERO,
        at: over,
        water: 0.,
    }
}

/// The leg whose turn it is.
pub(super) fn draws(p: &Person, pin: &Pin) -> usize {
    (pin.since / p.gets_free.draws) as usize % 2
}

/// Hands and a boot on the thing, elbows beside the chest, the head up to see.
pub(super) fn pose(
    field: &Field,
    q: &mut [Rot; N],
    tree: &Tree,
    body: &Skeleton,
    presses: &[Press],
    draws: usize,
) {
    let scale = field.scale;
    let pelvis = q[0];
    let bow = |angle: f64| Rot::from_rotation_x(angle);
    // On their belly a knee only goes out to the side.
    let prone = (pelvis * V::Z).y < -0.3;
    q[1] = pelvis * bow(0.12);
    q[2] = q[1] * bow(0.12);
    q[3] = q[2] * bow(0.2);
    q[4] = q[3] * bow(0.15);
    let chest = body.rotation(Chest as usize);
    let (across, front, up) = (chest * V::X, chest * V::Z, chest * V::Y);
    for (i, s) in [1., -1.].into_iter().enumerate() {
        let limb = |k: usize| presses.iter().find(|p| p.limb == k);
        q[ClavicleL as usize + i] = q[2];
        let shoulder = tree.link[UpperArmL as usize + i].joint;
        if let Some(press) = limb(i) {
            let to = press.goal - shoulder;
            // Palm on it, fingers up the arm. The wrist stays short of it by a hand.
            let away = to.normalize_or(front);
            field.arm(q, i, to - away * (PALM * scale), s * across - up, up, away);
        } else {
            let place = shoulder + s * across * (0.2 * scale) - up * (0.25 * scale);
            let (floor, n) = field.floor(place);
            let to = floor + n * (0.05 * scale) - shoulder;
            field.arm(q, i, to, s * across - up, up, -n);
        }
        let thigh = ThighL as usize + i;
        if let Some(press) = limb(2 + i) {
            let hip = tree.link[thigh].joint;
            let to = press.goal - hip;
            let boot = Rot::from_rotation_arc(-V::Y, to.normalize_or(-V::Y));
            field.leg(q, i, to * 1.1, pelvis * V::Z, boot);
        } else if i == draws {
            q[thigh] = pelvis
                * if prone {
                    Rot::from_rotation_z(1.2 * s) * Rot::from_rotation_y(1.4 * s)
                } else {
                    bow(-1.3)
                };
            q[thigh + 2] = q[thigh] * bow(1.8);
            q[thigh + 4] = q[thigh + 2] * bow(0.3);
        } else {
            // Straight behind them, to slip out.
            q[thigh] = pelvis * bow(-0.15);
            q[thigh + 2] = q[thigh] * bow(0.2);
            q[thigh + 4] = q[thigh + 2] * bow(0.5);
        }
    }
}
