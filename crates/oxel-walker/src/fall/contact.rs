//! Collision, support and imprints share the same places on the body.
//! Distances in the solver are relative to the pelvis, in world axes.
use super::{
    N,
    dynamics::{Axis, Factor, Motion, Response, Tree, kick},
    segment::Skeleton,
};
use crate::{
    Person, footing,
    skeleton::Joint::{self, *},
};
use glam::{DMat3 as Mat, DVec3 as V};
use oxel_ground::{Contact, Ground, Underside};
use oxel_systems::person::boot::{BEHIND, HALVES, LUG, SOLE, sink, sole};
use std::sync::LazyLock;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Cover {
    Body,
    Leg,
    Arm,
    Hand,
    Heel,
    Ball,
}

impl Cover {
    fn size(self) -> [f64; 2] {
        match self {
            Self::Body => [0.30, 0.24],
            Self::Leg => [0.19, 0.13],
            Self::Arm => [0.14, 0.09],
            Self::Hand => [0.13, 0.089],
            Self::Heel | Self::Ball => [SOLE[0] * 0.5, SOLE[1]],
        }
    }
    fn underside(self, left: bool) -> &'static Underside {
        static SKIN: LazyLock<[Underside; 4]> = LazyLock::new(|| {
            [Cover::Body, Cover::Leg, Cover::Arm, Cover::Hand].map(|cover| {
                let size = cover.size();
                Underside::new(size.map(|s| [-0.5 * s, 0.5 * s]), |x, z| {
                    let r = (2. * x / size[0]).powi(2) + (2. * z / size[1]).powi(2);
                    (r <= 1.).then_some([0.12 * size[1] * r, 0.])
                })
            })
        });
        match self {
            Self::Heel | Self::Ball => sole(left, self == Self::Ball),
            _ => &SKIN[self as usize],
        }
    }
}

/// A rounded part of the actual segment, motion included.
#[derive(Clone, Copy)]
struct Pad {
    joint: usize,
    center: V,
    radius: f64,
    cover: Cover,
}

const PLACES: usize = 37;

fn pads(tree: &Tree, body: &Skeleton, scale: f64) -> [Pad; PLACES] {
    use Cover::{Arm, Ball, Body, Hand, Heel, Leg};
    let at = |joint: Joint, own: [f64; 3], radius: f64, cover: Cover| {
        let j = joint as usize;
        let size = if j >= FootL as usize { 1. } else { scale };
        Pad {
            joint: j,
            center: tree.link[j].joint + body.rotation(j) * V::from(own) * size,
            radius: radius * size,
            cover,
        }
    };
    let mut all = [at(Pelvis, [0.; 3], 0.12, Body); PLACES];
    all[0] = at(Spine, [0., 0.07, 0.013], 0.136, Body);
    all[1] = at(Chest, [0., 0.12, 0.014], 0.147, Body);
    all[2] = at(Chest, [0., 0.25, 0.018], 0.135, Body);
    all[3] = at(Chest, [0., 0.17, -0.13], 0.101, Body);
    all[4] = at(Head, [0., 0.035, 0.018], 0.126, Body);
    for side in 0..2 {
        let [arm, elbow, hand, thigh, shin, foot] = if side == 0 {
            [UpperArmL, ForearmL, HandL, ThighL, ShinL, FootL]
        } else {
            [UpperArmR, ForearmR, HandR, ThighR, ShinR, FootR]
        };
        let s = if side == 0 { 1. } else { -1. };
        let start = 5 + side * 16;
        all[start..start + 16].copy_from_slice(&[
            at(Pelvis, [s * 0.094, 0.006, -0.018], 0.124, Body),
            at(Chest, [s * 0.158, 0.235, 0.019], 0.098, Body),
            at(arm, [s * 0.037, -0.117, 0.], 0.069, Arm),
            at(elbow, [0.; 3], 0.060, Arm),
            at(elbow, [s * 0.021, -0.126, 0.018], 0.047, Arm),
            at(hand, [s * 0.013, -0.049, 0.014], 0.047, Hand),
            at(hand, [s * 0.018, -0.155, 0.030], 0.044, Hand),
            // In a sideways catch the thumb or little finger can meet
            // the floor before the palm.
            at(hand, [s * 0.010, -0.089, 0.072], 0.024, Hand),
            at(hand, [s * 0.004, -0.140, -0.026], 0.023, Hand),
            at(thigh, [0., -0.132, 0.], 0.099, Leg),
            at(thigh, [0., -0.286, 0.004], 0.089, Leg),
            at(shin, [0.; 3], 0.078, Leg),
            at(shin, [0., -0.141, -0.017], 0.073, Leg),
            at(shin, [0., -0.311, -0.021], 0.054, Leg),
            at(foot, [0., -0.039, BEHIND - HALVES], 0.060, Heel),
            at(foot, [s * 0.007, -0.051, BEHIND + HALVES], 0.048, Ball),
        ]);
    }
    all
}

#[derive(Clone, Copy)]
enum Other {
    Ground,
    Deck(usize),
    Limb(usize),
}

#[derive(Clone, Copy)]
struct Surface {
    normal: V,
    gap: f64,
    moves: V,
    grip: f64,
    /// Most that it bears before it gives way, N.
    bears: f64,
    other: Other,
}

/// Mud and snow give way under a limb until they bear it, as under a boot.
/// Takes the gap to the surface and how far the limb `falls` in this step.
/// Returns the gap to what stops it, and the load that this bears.
fn yields(
    ground: &dyn Ground,
    weight: f64,
    at: V,
    normal: V,
    cover: Cover,
    gap: f64,
    falls: f64,
) -> (f64, f64) {
    let firm = (gap, f64::INFINITY);
    if gap > falls {
        return firm;
    }
    let s = ground.sample(at.x, at.z);
    // Snow gives way first, and what lies below it once it is gone.
    let layer = if s.snow_depth > LUG {
        s.snow_depth
    } else {
        s.soil_depth
    };
    let room = layer * normal.y;
    let [length, width] = cover.size();
    let bed = footing::Bed::fit(s.height, normal.to_array(), weight, |load| {
        let pressure = load / (length * width);
        sink(ground, s, at.x, at.z, pressure, width)
    });
    if bed.deep <= 0. {
        firm
    } else if gap + room <= falls {
        // Through all of it, down to what lies below.
        (gap + room, f64::INFINITY)
    } else {
        let deep = (0.5 * falls - gap).max(0.);
        (0., bed.bears(deep / normal.y))
    }
}

/// Contact point, load and slip are combined by body patch over a tick,
/// as for a planted boot. A spreading arm and the back leave two marks.
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Print {
    id: usize,
    cover: Cover,
    left: bool,
    /// What the ground bore of the patch itself, N s. Its slip is weighed by this.
    slid: f64,
    c: Contact,
}

pub(crate) fn press(prints: &mut Vec<Print>, ground: &mut dyn Ground, dt: f64) {
    for Print {
        mut c,
        cover,
        left,
        slid,
        ..
    } in prints.drain(..)
    {
        c.dt = dt;
        c.normal_load /= dt;
        c.pressure = c.normal_load / (c.width * c.length);
        c.slip_speed /= slid;
        c.lateral_speed /= slid;
        c.hub_speed = c.slip_speed;
        ground.apply_shape(c, cover.underside(left));
    }
}

struct Touch {
    id: usize,
    pad: Pad,
    other: Surface,
    axis: Axis,
    answer: [Response; N],
    at: V,
    normal_mass: f64,
    slip_mass: Mat,
    speed: f64,
    /// Largest normal impulse, N·s.
    most: f64,
    before: V,
    impulse: V,
    effective: Mat,
}

impl Touch {
    fn solve(&mut self, motion: &mut [Motion; N]) {
        let n = self.other.normal;
        let relative = self.axis.relative(motion) - self.other.moves;
        let old = self.impulse.dot(n);
        let load = (old + (self.speed - relative.dot(n)) * self.normal_mass).clamp(0., self.most);
        let normal = n * (load - old);
        let moving = relative + self.effective * normal;
        let slip = moving - n * moving.dot(n);
        let friction = (self.impulse - n * old - self.slip_mass * slip)
            .clamp_length_max(load * self.other.grip);
        let next = n * load + friction - n * friction.dot(n);
        let delta = next - self.impulse;
        self.impulse = next;
        kick(motion, &self.answer, delta);
    }
}

#[derive(Default)]
pub(super) struct Contacts {
    touches: Vec<Touch>,
}

impl Contacts {
    pub fn solve(&mut self, motion: &mut [Motion; N]) {
        for c in &mut self.touches {
            c.solve(motion);
        }
    }
    #[expect(
        clippy::too_many_arguments,
        reason = "one state of the body and the ground"
    )]
    pub fn gather(
        p: &Person,
        ground: &dyn Ground,
        body: &Skeleton,
        tree: &Tree,
        solve: &Factor,
        motion: &[Motion; N],
        ahead: f64,
        h: f64,
    ) -> Self {
        let mut touches = Vec::with_capacity(10);
        let skin = pads(tree, body, p.stature.scale());
        let base = V::from(p.hip);
        let weight = p.mass() * p.gravity.max(0.1);
        for (id, &pad) in skin.iter().enumerate() {
            let at = base + pad.center;
            let mut touch = |other: Surface| {
                let n = other.normal;
                let at = pad.center - n * pad.radius;
                let j = match other.other {
                    Other::Limb(i) => Some(i),
                    _ => None,
                };
                let axis = Axis::point(tree, pad.joint, j, at);
                let before = axis.relative(motion) - other.moves;
                // Anticipate the crossing, rather than waiting for a fast
                // hand to pass through the floor at the next sample.
                if other.gap > 0.002 + (-before.dot(n) * h).max(0.) {
                    return;
                }
                let answer = solve.response(axis);
                let effective = axis.relative(&answer);
                let along = n.dot(effective * n);
                if along <= 1e-9 {
                    return;
                }
                let plane = Mat::IDENTITY - Mat::from_cols(n * n.x, n * n.y, n * n.z);
                let slip_mass =
                    (plane * effective * plane + Mat::IDENTITY * 1e-6).inverse() * plane;
                let speed = if other.gap < 0. {
                    (-0.22 * other.gap / h).min(1.2)
                } else {
                    -other.gap / h
                };
                touches.push(Touch {
                    id,
                    pad,
                    other,
                    axis,
                    answer,
                    at,
                    normal_mass: 1. / along,
                    slip_mass,
                    speed,
                    most: other.bears * h,
                    before,
                    impulse: V::ZERO,
                    effective,
                });
            };
            let s = ground.sample(at.x, at.z);
            let n = V::from(s.normal).normalize_or(V::Y);
            let gap = (at.y - s.height) * n.y - pad.radius;
            if gap < 0.18 {
                let hand = matches!(pad.cover, Cover::Hand | Cover::Heel | Cover::Ball);
                let grip = footing::grip(ground, at.x, at.z, 300., 0.) / 300.;
                let grip = grip.min(1.2) * if hand { 1. } else { 0.70 };
                let own = Axis::point(tree, pad.joint, None, pad.center - n * pad.radius);
                let falls = (-own.relative(motion).dot(n) * h).max(0.);
                let (gap, bears) = yields(ground, weight, at, n, pad.cover, gap, falls);
                touch(Surface {
                    normal: n,
                    gap,
                    moves: V::ZERO,
                    grip,
                    bears,
                    other: Other::Ground,
                });
            }
            // A hand can also meet the side or underside of a moving
            // deck. World bodies already in the contact solver stay out.
            for (k, d) in p.decks.iter().enumerate().filter(|(_, d)| d.sides) {
                let local = V::from(d.local(at.to_array(), p.origin, ahead));
                for [lo, hi] in &d.boxes {
                    let (lo, hi) = (V::from(*lo), V::from(*hi));
                    let arm = local - local.clamp(lo, hi);
                    let len = arm.length();
                    if len > 0.18 + pad.radius {
                        continue;
                    }
                    let (normal, gap) = if len > 1e-8 {
                        (arm / len, len - pad.radius)
                    } else {
                        let mut nearest = (f64::MAX, V::Y);
                        for (i, axis) in [V::X, V::Y, V::Z].into_iter().enumerate() {
                            for (gap, n) in [(local[i] - lo[i], -axis), (hi[i] - local[i], axis)] {
                                if gap < nearest.0 {
                                    nearest = (gap, n);
                                }
                            }
                        }
                        (nearest.1, -nearest.0 - pad.radius)
                    };
                    let center = V::from(d.world([0.; 3], p.origin, ahead));
                    let n = (V::from(d.world(normal.to_array(), p.origin, ahead)) - center)
                        .normalize_or(V::Y);
                    let moves = V::from(d.velocity_at((at - n * pad.radius - center).to_array()));
                    touch(Surface {
                        normal: n,
                        gap,
                        moves,
                        grip: d.grip,
                        bears: f64::INFINITY,
                        other: Other::Deck(k),
                    });
                }
            }
            // Hands cannot pass through the face or trunk, or a bent
            // leg through the other one. Adjacent links share a joint.
            for b in &skin[..id] {
                let i = pad.joint;
                let j = b.joint;
                if i == j || super::parent(i) == j || super::parent(j) == i {
                    continue;
                }
                let limb = |i: usize| i >= ForearmL as usize;
                if !limb(i) && !limb(j) {
                    continue;
                }
                if (i == ThighL as usize || i == ThighR as usize) && j == Spine as usize {
                    continue;
                }
                let delta = pad.center - b.center;
                let reach = pad.radius + b.radius;
                if delta.length_squared() > (reach + 0.05).powi(2) {
                    continue;
                }
                touch(Surface {
                    normal: delta.normalize_or(V::X),
                    gap: delta.length() - reach,
                    moves: V::ZERO,
                    grip: 0.22,
                    bears: f64::INFINITY,
                    other: Other::Limb(j),
                });
            }
        }
        Self { touches }
    }

    /// Total impulse of the outside world on each anatomical link.
    pub fn apply(
        &self,
        p: &mut Person,
        body: &Skeleton,
        motion: &[Motion; N],
        ahead: f64,
    ) -> [V; N] {
        let mut loads = [V::ZERO; N];
        let mut carried = V::ZERO;
        let mut total = 0.;
        for c in &self.touches {
            let n = c.other.normal;
            let load = c.impulse.dot(n);
            if load <= 1e-8 || matches!(c.other.other, Other::Limb(_)) {
                continue;
            }
            let i = c.pad.joint;
            let at = V::from(p.hip) + c.at;
            loads[i] += c.impulse;
            p.books.feet = (V::from(p.books.feet) + c.impulse).to_array();
            carried += load * c.other.moves;
            total += load;
            let other = -c.impulse;
            if let Other::Deck(k) = c.other.other {
                p.decks[k].push(at.to_array(), other.to_array(), p.origin, ahead);
                continue;
            }
            let cover = c.pad.cover;
            let [length, width] = cover.size();
            let heading = body.rotation(i)
                * if matches!(cover, Cover::Heel | Cover::Ball) {
                    V::Z
                } else {
                    V::Y
                };
            let direction = (heading - n * n.dot(heading))
                .try_normalize()
                .unwrap_or_else(|| n.any_orthonormal_vector());
            let speed = (c.before + c.axis.relative(motion)) * 0.5;
            let slip = speed - n * speed.dot(n);
            let work = other.dot(slip).max(0.);
            let mark = match p.printed.iter_mut().find(|m| m.id == c.id) {
                Some(m) => m,
                None => {
                    let contact = Contact {
                        point: at.to_array(),
                        normal: n.to_array(),
                        forward: direction.to_array(),
                        length,
                        width,
                        ..Contact::default()
                    };
                    p.printed.push(Print {
                        id: c.id,
                        cover,
                        left: i == FootL as usize,
                        slid: 0.,
                        c: contact,
                    });
                    p.printed.last_mut().expect("a new contact")
                }
            };
            let out = &mut mark.c;
            let f = V::from(out.forward);
            out.impulse = (V::from(out.impulse) + other).to_array();
            out.moment = (V::from(out.moment) + (at - V::from(out.point)).cross(other)).to_array();
            out.normal_load += load;
            mark.slid += load;
            let out = &mut mark.c;
            out.work += work;
            out.slip_speed += load * slip.dot(f);
            out.lateral_speed += load * slip.dot(n.cross(f));
        }
        if total > 0. {
            p.carried = (carried / total).to_array();
        }
        loads
    }

    /// Put what holds the hips, `impulse` there and `twist` about them, onto what bears the
    /// body in this step, each place by its load: marks on the ground and the decks of
    /// vehicles. If nothing does in this one, onto the marks of this tick. Returns false if
    /// there are none either.
    pub fn share(&self, p: &mut Person, impulse: V, twist: V, ahead: f64) -> bool {
        let base = V::from(p.hip);
        let deck = |c: &Touch| match c.other.other {
            Other::Deck(k) => Some(k),
            _ => None,
        };
        // The deck or the mark, where, its normal and the load on it.
        let mut places: Vec<(Option<usize>, usize, V, V, f64)> = self
            .touches
            .iter()
            .filter(|c| !matches!(c.other.other, Other::Limb(_)))
            .map(|c| {
                let n = c.other.normal;
                (deck(c), c.id, base + c.at, n, c.impulse.dot(n))
            })
            .filter(|&(.., load)| load > 1e-8)
            .collect();
        if places.is_empty() {
            places.extend(p.printed.iter().map(|m| {
                let (at, n) = (V::from(m.c.point), V::from(m.c.normal));
                (None, m.id, at, n, m.slid)
            }));
        }
        let bears = places.iter().map(|&(.., load)| load).sum::<f64>();
        if bears <= 0. {
            return false;
        }
        let mut rest = -base.cross(impulse) - twist;
        for &(_, _, at, _, load) in &places {
            rest += at.cross(impulse * (load / bears));
        }
        for (deck, id, at, normal, load) in places {
            let part = load / bears;
            let (back, turn) = (-impulse * part, rest * part);
            if let Some(k) = deck {
                p.decks[k].push(at.to_array(), back.to_array(), p.origin, ahead);
                p.decks[k].twist(turn.to_array());
            } else if let Some(mark) = p.printed.iter_mut().find(|m| m.id == id) {
                let out = &mut mark.c;
                // The point of the mark is where the patch first touched in this tick.
                let arm = at - V::from(out.point);
                out.impulse = (V::from(out.impulse) + back).to_array();
                out.moment = (V::from(out.moment) + arm.cross(back) + turn).to_array();
                out.normal_load += (-back.dot(normal)).max(0.);
            }
        }
        true
    }
}

pub(super) fn parts(
    tree: &Tree,
    body: &Skeleton,
    scale: f64,
) -> impl Iterator<Item = (V, f64, usize)> + use<> {
    pads(tree, body, scale)
        .into_iter()
        .map(|p| (p.center, p.radius, p.joint))
}

/// The world's collision solver returns one wrench about the centre of
/// mass. Locate the supports along its line of action. Nearby pads share
/// the sensor reading. The actual impulse was applied once by strike().
pub(super) fn sense(body: &Skeleton, tree: &Tree, scale: f64, impulse: V, moment: V) -> [f64; N] {
    let mut pressure = [0.; N];
    if impulse.y <= 0. {
        return pressure;
    }
    let n = impulse.normalize();
    let line = tree.center + impulse.cross(moment) / impulse.length_squared();
    let places = pads(tree, body, scale);
    let bottom = places
        .iter()
        .map(|p| p.center.dot(n) - p.radius)
        .fold(f64::INFINITY, f64::min);
    let mut sum = 0.;
    for p in places {
        let r = p.center - line;
        let miss = (r - r.dot(n) * n).length_squared();
        let height = p.center.dot(n) - p.radius - bottom;
        let distance = miss + height * height;
        let share = 1. / (0.016 * scale * scale + distance).powi(2);
        pressure[p.joint] += share;
        sum += share;
    }
    pressure.map(|w| w / sum * impulse.y)
}
#[cfg(test)]
mod tests {
    use super::*;
    use glam::DQuat as Rot;

    /// What holds the hips goes onto the ground and onto a deck by the load on each, with the
    /// whole moment. It changes nothing about how fast a limb slips.
    #[test]
    fn a_deck_and_the_ground_share_what_holds_the_hips() {
        #[derive(Default)]
        struct Flat(Vec<Contact>);
        impl Ground for Flat {
            fn sample(&self, _: f64, _: f64) -> oxel_systems::ground::Surface {
                Default::default()
            }
            fn apply(&mut self, c: Contact) {
                self.0.push(c);
            }
        }
        let mut p = Person::new(Location::ZERO, 0.);
        let prone = Rot::from_rotation_x(std::f64::consts::FRAC_PI_2).to_array();
        p.release(
            Location::new(0., 0.12, 0.),
            0.,
            [0.8, 0., 0.],
            prone,
            [0.; 3],
        );
        p.rebase(Location::ZERO);
        p.decks.push(crate::Deck {
            boxes: vec![[[-2., -0.2, 0.3], [2., 0.01, 2.]]],
            ..crate::Deck::default()
        });
        let body = p.fall.as_ref().expect("released").body.clone();
        let tree = body.tree(&p);
        let motion = tree.motion(V::from(p.velocity), &body.spin);
        let (solve, h) = (Factor::new(&tree), 1. / 240.);
        let mut all = Contacts::gather(&p, &Flat::default(), &body, &tree, &solve, &motion, 0., h);
        let first = |deck: bool| {
            all.touches
                .iter()
                .position(|c| match c.other.other {
                    Other::Ground => !deck && c.at.z < 0.2,
                    Other::Deck(_) => deck && c.other.normal.y > 0.9,
                    Other::Limb(_) => false,
                })
                .expect("they lie on both")
        };
        let bears = [(first(false), 3.), (first(true), 1.)];
        for (i, load) in bears {
            all.touches[i].impulse = all.touches[i].other.normal * load;
        }
        all.apply(&mut p, &body, &motion, 0.);
        let [mark] = &p.printed[..] else {
            panic!("one limb bears on the ground")
        };
        let (before, slips) = (
            mark.c,
            mark.c.slip_speed.hypot(mark.c.lateral_speed) / mark.slid,
        );
        assert!((slips - 0.8).abs() < 1e-9, "{slips} m/s");
        p.decks[0].take();

        let (impulse, twist) = (V::new(2., 40., -3.), V::new(1., -2., 3.));
        assert!(all.share(&mut p, impulse, twist, 0.));
        let after = p.printed[0].c;
        let ground = V::from(after.impulse) - V::from(before.impulse);
        let turn = V::from(after.moment) - V::from(before.moment);
        let [deck, deck_turn] = p.decks[0].take().map(V::from);
        assert!(ground.distance(-0.75 * impulse) < 1e-9, "{ground}");
        assert!(deck.distance(-0.25 * impulse) < 1e-9, "{deck}");
        // The deck stands at the origin.
        let moment = V::from(after.point).cross(ground) + turn + deck_turn;
        let want = -V::from(p.hip).cross(impulse) - twist;
        assert!(moment.distance(want) < 1e-9, "{moment} instead of {want}");

        let mut floor = Flat::default();
        press(&mut p.printed, &mut floor, h);
        let got = floor.0[0].slip_speed.hypot(floor.0[0].lateral_speed);
        assert!((got - slips).abs() < 1e-9, "{got} m/s after sharing");
    }

    /// Thin snow over deep mud bears like snow, and at its bottom a limb stops as a boot does.
    /// It used to go on through the mud with the strength of the snow.
    #[test]
    fn thin_snow_over_mud_ends_where_the_snow_does() {
        struct Snowy;
        impl Ground for Snowy {
            fn sample(&self, _: f64, _: f64) -> oxel_systems::ground::Surface {
                oxel_systems::ground::Surface {
                    snow_depth: 0.05,
                    soil_depth: 0.4,
                    ..Default::default()
                }
            }
            fn loaded(&self, _: f64, _: f64, pressure: f64, _: f64) -> f64 {
                -(pressure / 4e5).min(0.05)
            }
            fn apply(&mut self, _: Contact) {}
        }
        let bears = |deep: f64| yields(&Snowy, 785., V::ZERO, V::Y, Cover::Body, -deep, 0.).1;
        assert!((1. ..785.).contains(&bears(0.01)), "{}", bears(0.01));
        assert!(bears(0.02) > bears(0.01) && bears(0.02).is_finite());
        assert_eq!(bears(0.051), f64::INFINITY);
    }
    use oxel_ground::Location;
    #[test]
    fn a_flat_hand_can_rest_on_either_edge_without_burying_a_finger() {
        let p = Person::new(Location::ZERO, 0.);
        let body = Skeleton::upright(Rot::IDENTITY, V::ZERO);
        let tree = body.tree(&p);
        let pads = pads(&tree, &body, p.stature.scale());
        let pose = body.bones().pose(Location::ZERO, p.stature.scale());
        let mut worst = (0., 0, V::ZERO);
        for x in -2..=2 {
            for y in -2..=2 {
                for z in -2..=2 {
                    let n = V::new(f64::from(x), f64::from(y), f64::from(z)).normalize_or_zero();
                    for (i, hand) in [HandL, HandR].into_iter().enumerate() {
                        let reach = pads
                            .iter()
                            .filter(|a| a.joint == hand as usize)
                            .map(|a| a.center.dot(n) + a.radius)
                            .fold(f64::NEG_INFINITY, f64::max);
                        for j in 0..5 {
                            let tip = Joint::finger(j, 2, i == 1) as usize;
                            let at = V::from(pose.joints[tip].at);
                            let outside = at.dot(n) - reach;
                            if outside > worst.0 {
                                worst = (outside, tip, n);
                            }
                        }
                    }
                }
            }
        }
        eprintln!(
            "edge beyond palm {:.2} mm, joint {}, normal {:.3?}",
            worst.0 * 1000.,
            worst.1,
            worst.2
        );
        assert!(worst.0 < 0.005, "{worst:?}");
    }
}
