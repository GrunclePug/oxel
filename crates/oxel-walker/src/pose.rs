//! From what the body does to where each bone is. Feet stay where they stand,
//! bones keep their length.
use crate::{
    fall::{Limp, slerp},
    limbs::Hold,
    person::*,
    skeleton::{FINGERS, JOINTS, Joint, PERSON, Placed, Pose},
    swim::Swim,
};
use oxel_ground::Location;
use oxel_systems::{math::*, params};

params! {
    /// How the trunk, pelvis, shoulders and fingers adapt to hand grips.
    #[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
    pub struct ReachPose {
        /// Hand height above hips below which the trunk starts bowing.
        pub low_start: f64 = 0.12, "bow onset height" [-0.3..=0.4, "m", 0.02];
        /// Forward trunk bow per metre of low reach.
        pub bow_low: f64 = 1.15, "low reach bow" [0.2..=2.0, "rad/m", 0.05];
        /// Forward trunk bow per metre of forward reach beyond chest.
        pub bow_ahead: f64 = 0.55, "forward reach bow" [0.0..=1.5, "rad/m", 0.05];
        /// Maximum trunk bow from hand grips.
        pub bow_max: f64 = 0.75, "max grip bow" [0.2..=1.1, "rad", 0.05];
        /// Pelvis drop per metre of low reach past knee-bend onset.
        pub drop_gain: f64 = 0.38, "knee drop gain" [0.0..=0.8, "", 0.02];
        /// Low-reach depth before knees begin bending.
        pub drop_onset: f64 = 0.15, "knee drop onset" [0.0..=0.4, "m", 0.02];
        /// Maximum pelvis drop while reaching low.
        pub drop_max: f64 = 0.24, "max knee drop" [0.0..=0.4, "m", 0.02];
        /// Chest twist gain per metre of sideways grip offset.
        pub twist_gain: f64 = 1.1, "grip twist gain" [0.0..=2.0, "rad/m", 0.05];
        /// Maximum torso twist toward a grip.
        pub twist_max: f64 = 0.45, "max grip twist" [0.0..=0.8, "rad", 0.05];
        /// Share of grip bow taken by the pelvis.
        pub pelvis_bow: f64 = 0.35, "pelvis bow share" [0.0..=0.6, "", 0.05];
        /// Share of grip twist taken by the pelvis.
        pub pelvis_twist: f64 = 0.3, "pelvis twist share" [0.0..=0.6, "", 0.05];
        /// Share of grip bow taken by the lower spine.
        pub spine_bow: f64 = 0.75, "spine bow share" [0.2..=1.0, "", 0.05];
        /// Share of grip twist taken by the lower spine.
        pub spine_twist: f64 = 0.65, "spine twist share" [0.2..=1.0, "", 0.05];
        /// Arm extension fraction where clavicle protraction starts.
        pub collar_onset: f64 = 0.72, "collar reach onset" [0.5..=0.95, "", 0.02];
        /// Maximum clavicle yaw protraction on full reach.
        pub collar_max: f64 = 0.22, "collar protraction" [0.0..=0.4, "rad", 0.02];
        /// Wrist-to-palm offset for an open hand.
        pub palm_open: f64 = 0.085, "open palm offset" [0.04..=0.12, "m", 0.005];
        /// Wrist-to-palm shortening as fingers curl into a fist.
        pub palm_curl: f64 = 0.015, "curled palm pull" [0.0..=0.04, "m", 0.005];
        /// Half-thickness offset into handle when fingers wrap shut.
        pub handle_thick: f64 = 0.022, "handle palm depth" [0.0..=0.05, "m", 0.002];
        /// Open-palm finger curl during a flat push.
        pub curl_open: f64 = 0.35, "flat palm curl" [0.0..=0.8, "rad", 0.05];
        /// Extra finger curl for a closed fist around a handle.
        pub curl_fist: f64 = 1.95, "fist wrap curl" [0.8..=2.6, "rad", 0.05];
        /// Maximum trunk lean angle when bracing against heavy tool torque.
        pub brace_lean_max: f64 = 0.34, "max torque lean" [0.0..=0.6, "rad", 0.02];
        /// Knee bend per unit of hand force over body weight when bracing.
        pub brace_knee_gain: f64 = 0.65, "torque knee bend" [0.0..=1.5, "", 0.05];
        /// Maximum crouch share added by bracing against tool torque.
        pub brace_knee_max: f64 = 0.4, "max torque knee bend" [0.0..=0.7, "", 0.02];
        /// Smoothing time constant for horizontal brace force, s.
        pub brace_tau: f64 = 0.08, "brace response" [0.02..=0.4, "s", 0.01];
    }
}

use std::f64::consts::TAU;

/// The sole as it is drawn: metres from the hips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Boot {
    /// Where the middle of the sole is while it lies flat.
    pub at: Vec3,
    pub yaw: f64,
    /// Radians, heel up is positive. It turns about the ball or the heel.
    pub pitch: f64,
    pub normal: Vec3,
    /// How far the toes stay on the ground while the heel is up, 0 to 1.
    pub toes: f64,
}

/// A person at one moment, before the bones are worked out. Blend two of them
/// for a frame between two ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    scale: f64,
    /// The middle between the hips.
    pub place: Location,
    pub yaw: f64,
    pub(crate) hold: Hold,
    pub(crate) soles: [Boot; 2],
    /// Horizontal lean of the trunk, radians towards world x and z.
    pub(crate) lean: [f64; 2],
    pub(crate) crouch: f64,
    /// How much of a fall there is to see, and how the body lies.
    pub(crate) fall: f64,
    pub(crate) lies: Quat,
    pub(crate) limp: Limp,
    /// 1 for somebody who swims.
    pub(crate) water: f64,
    pub(crate) swim: Swim,
    /// How far each hand is on what it holds, and where that is.
    pub(crate) grasps: [(f64, Touch); 2],
    pub(crate) reach: ReachPose,
    /// Shovel in the hands, relative to [`Self::place`], if held.
    pub shovel: Option<Placed>,
}

impl Person {
    pub(crate) fn brace_dip(&self) -> f64 {
        let r = self.reach;
        let g = self.gravity.max(2.);
        let weight = (self.mass() * g).max(1.);
        (self.brace_now[0].hypot(self.brace_now[1]) / weight * r.brace_knee_gain)
            .clamp(0., r.brace_knee_max)
            * (1. - self.limbs.flies())
    }
    /// What a frame shows of this person.
    pub fn shown(&self) -> Shown {
        let speed = (self.velocity[0] - self.carried[0]).hypot(self.velocity[2] - self.carried[2]);
        let g = self.gravity.max(2.);
        let head = heading(self.yaw);
        let run = self.limbs.mix[2];
        let air = self.limbs.flies();
        let forward = (0.02 * speed + 0.045 * run * speed.min(4.) / 4. + 0.048 * self.sprint())
            * (1. - self.prep.braking);
        let slope = (self.way.grade * speed.min(1.)).clamp(-0.25, 0.6) * 0.35;
        let r = self.reach;
        let weight = (self.mass() * g).max(1.);
        let brace_lean = [0, 1].map(|k| {
            (self.brace_now[k] / weight).clamp(-r.brace_lean_max, r.brace_lean_max) * (1. - air)
        });
        let brace_dip = self.brace_dip();
        let lean = [0, 1].map(|k| {
            // The effort they are preparing leads the acceleration they feel.
            let drive = 0.58 * self.prep.push[k] + 0.42 * self.pull[k];
            (0.5 * drive / g).clamp(-0.35, 0.35) * (1. - 0.7 * air) + self.sway[k] * 1.2
                - self.tip[k] * 0.9
                + (forward + slope) * head[k]
                + brace_lean[k]
        });
        let hip = add(self.hip, self.shifts());
        let soles = self.feet.map(|f| Boot {
            at: sub(f.at, hip),
            yaw: f.yaw,
            pitch: f.pitch,
            normal: f.normal,
            toes: if f.down {
                1.
            } else {
                (1. - 5. * f.part).max(5. * f.part - 4.).max(0.)
            },
        });
        Shown {
            scale: self.stature.scale(),
            place: self.origin.translated(hip),
            yaw: self.yaw,
            hold: self.holds(),
            soles,
            lean,
            crouch: (self.limbs.crouches() + brace_dip).clamp(0., 1.),
            fall: self.fall.map_or(0., |f| f.shows()),
            lies: self.fall.map_or(turn(Y, self.yaw), |f| f.lies()),
            limp: self.fall.map_or(Limp::default(), |f| f.limp(self.hip)),
            water: self.afloat,
            swim: self.swim,
            grasps: self.grasps,
            reach: self.reach,
            shovel: self.shovel,
        }
    }
    /// How far the hips of somebody who stands are from over their feet: the weight goes
    /// from one leg to the other and back, a few times a minute, and sways a little all
    /// the time (Duarte and Zatsiorsky 1999, sizes by assumption). It moves nothing but
    /// the figure, so whoever stands lets the ground rest.
    fn shifts(&self) -> Vec3 {
        let t = self.idle;
        let ease = self.rest * self.rest * (3. - 2. * self.rest);
        let own = self.prints as f64;
        let lean = (2.5 * (TAU * t / 13. + own).sin()).tanh();
        let aside = ease * (0.022 * lean + 0.003 * (TAU * t / 3.1 + own).sin()) + self.rocks();
        let ahead = ease * 0.005 * ((TAU * t / 4.3 + own).sin() + 0.6 * (TAU * t / 7.9).sin());
        let ([ox, oz], [hx, hz]) = (side(self.yaw, 0), heading(self.yaw));
        // The knee of the free leg gives a little.
        [
            aside * ox + ahead * hx,
            -0.006 * ease * lean * lean,
            aside * oz + ahead * hz,
        ]
    }
    /// Where the eyes are.
    pub fn eye(&self) -> Location {
        self.shown().eye()
    }
}

fn mix(a: f64, b: f64, s: f64) -> f64 {
    a + (b - a) * s
}
fn turned(a: f64, b: f64, s: f64) -> f64 {
    a + between(a, b) * s
}

impl Shown {
    /// The moment `s` of the way from this one to `to`, 0 to 1.
    pub fn blend(&self, to: &Self, s: f64) -> Self {
        let two = |a: [f64; 2], b: [f64; 2]| [mix(a[0], b[0], s), mix(a[1], b[1], s)];
        let loop_ = |a: f64, b: f64| turned(a * TAU, b * TAU, s) / TAU;
        let way = to.place.relative_to(self.place);
        // The feet are blended in the world, so that one that stands stands.
        let soles = std::array::from_fn(|i| {
            let (a, b) = (self.soles[i], to.soles[i]);
            let at = |k: usize| mix(a.at[k], way[k] + b.at[k], s) - way[k] * s;
            Boot {
                at: [at(0), at(1), at(2)],
                yaw: turned(a.yaw, b.yaw, s),
                pitch: mix(a.pitch, b.pitch, s),
                normal: unit_or(std::array::from_fn(|k| mix(a.normal[k], b.normal[k], s)), Y),
                toes: mix(a.toes, b.toes, s),
            }
        });
        Self {
            scale: mix(self.scale, to.scale, s),
            place: self.place.translated(scale(way, s)),
            yaw: turned(self.yaw, to.yaw, s),
            hold: self.hold.blend(&to.hold, s),
            soles,
            lean: two(self.lean, to.lean),
            crouch: mix(self.crouch, to.crouch, s),
            fall: mix(self.fall, to.fall, s),
            lies: slerp(self.lies, to.lies, s),
            limp: self.limp.blend(&to.limp, s),
            water: mix(self.water, to.water, s),
            swim: Swim {
                arms: loop_(self.swim.arms, to.swim.arms),
                legs: loop_(self.swim.legs, to.swim.legs),
                tilt: mix(self.swim.tilt, to.swim.tilt, s),
                flat: mix(self.swim.flat, to.swim.flat, s),
                dive: mix(self.swim.dive, to.swim.dive, s),
                reach: two(self.swim.reach, to.swim.reach),
                press: mix(self.swim.press, to.swim.press, s),
                beat: mix(self.swim.beat, to.swim.beat, s),
                steer: mix(self.swim.steer, to.swim.steer, s),
                rudder: mix(self.swim.rudder, to.swim.rudder, s),
                tip: mix(self.swim.tip, to.swim.tip, s),
                back: mix(self.swim.back, to.swim.back, s),
                ..to.swim
            },
            grasps: std::array::from_fn(|i| {
                let [(a, was), (b, now)] = [self.grasps[i], to.grasps[i]];
                let mid = |p: Vec3, q: Vec3| [0, 1, 2].map(|k| mix(p[k], q[k], s));
                // One that only starts goes to where it will be.
                let was = if a > 0. { was } else { now };
                let touch = Touch {
                    at: mid(was.at, now.at),
                    palm: unit_or(mid(was.palm, now.palm), Y),
                    along: if norm(now.along) > 0.5 || norm(was.along) > 0.5 {
                        unit_or(mid(was.along, now.along), Z)
                    } else {
                        [0.; 3]
                    },
                    curl: mix(was.curl, now.curl, s),
                };
                (mix(a, b, s), touch)
            }),
            reach: to.reach,
            shovel: match (self.shovel, to.shovel) {
                (Some(a), Some(b)) => Some(Placed {
                    at: [0, 1, 2].map(|k| mix(a.at[k], b.at[k], s)),
                    turn: slerp(a.turn, b.turn, s),
                }),
                (_, b) => b,
            },
        }
    }
    /// Between the eyes.
    pub fn eye(&self) -> Location {
        let pose = self.pose();
        let head = pose.joints[Joint::Head as usize];
        pose.place
            .translated(add(head.at, rotate(head.turn, [0., 0.043, 0.10])))
    }
    /// Every bone.
    pub fn pose(&self) -> Pose {
        Solver::new(self).solve(self)
    }
}

pub(crate) fn midway(a: Vec3, b: Vec3, s: f64) -> Vec3 {
    add(scale(a, 1. - s), scale(b, s))
}
/// Turn that takes the bone from `rest` to `now` and keeps `pole` in the plane of
/// the bone and its front.
fn aim(rest: Vec3, front: Vec3, now: Vec3, pole: Vec3) -> Quat {
    let frame = |d: Vec3, p: Vec3| {
        let d = unit_or(d, DOWN);
        let side = unit_or(cross(d, p), X);
        [side, d, cross(side, d)]
    };
    let (a, b) = (frame(rest, front), frame(now, pole));
    // Matrix b aᵀ, as columns.
    let row = |i: usize, j: usize| (0..3).map(|k| b[k][i] * a[k][j]).sum::<f64>();
    let m = |i, j| row(i, j);
    let trace = m(0, 0) + m(1, 1) + m(2, 2);
    let q = if trace > 0. {
        let s = 2. * (trace + 1.).sqrt();
        [
            (m(2, 1) - m(1, 2)) / s,
            (m(0, 2) - m(2, 0)) / s,
            (m(1, 0) - m(0, 1)) / s,
            0.25 * s,
        ]
    } else if m(0, 0) > m(1, 1) && m(0, 0) > m(2, 2) {
        let s = 2. * (1. + m(0, 0) - m(1, 1) - m(2, 2)).max(1e-12).sqrt();
        [
            0.25 * s,
            (m(0, 1) + m(1, 0)) / s,
            (m(0, 2) + m(2, 0)) / s,
            (m(2, 1) - m(1, 2)) / s,
        ]
    } else if m(1, 1) > m(2, 2) {
        let s = 2. * (1. + m(1, 1) - m(0, 0) - m(2, 2)).max(1e-12).sqrt();
        [
            (m(0, 1) + m(1, 0)) / s,
            0.25 * s,
            (m(1, 2) + m(2, 1)) / s,
            (m(0, 2) - m(2, 0)) / s,
        ]
    } else {
        let s = 2. * (1. + m(2, 2) - m(0, 0) - m(1, 1)).max(1e-12).sqrt();
        [
            (m(0, 2) + m(2, 0)) / s,
            (m(1, 2) + m(2, 1)) / s,
            0.25 * s,
            (m(1, 0) - m(0, 1)) / s,
        ]
    };
    normalized(q)
}

/// From one turn to another by way of where a bone and its front point, and past `over`:
/// the short way jumps to the other side when both are half a turn apart.
fn swing(from: Quat, to: Quat, share: f64, [bone, front]: [Vec3; 2], over: Vec3) -> Quat {
    let [now, pole] = [bone, front].map(|v| midway(rotate(from, v), rotate(to, v), share));
    let bulge = 2. * share * (1. - share) * norm(bone);
    aim(bone, front, add(now, scale(over, bulge)), pole)
}

/// The short way from one direction to another.
fn arc(from: Vec3, to: Vec3) -> Quat {
    let [x, y, z] = cross(from, to);
    normalized([x, y, z, (1. + dot(from, to)).max(1e-6)])
}

/// Joint between two bones of these lengths that reach from `a` to `b` and bend
/// towards `pole`. Also the end that they really reach.
pub(crate) fn bend(a: Vec3, b: Vec3, [upper, lower]: [f64; 2], pole: Vec3) -> (Vec3, Vec3) {
    let way = sub(b, a);
    let far = norm(way).clamp((upper - lower).abs() + 1e-3, (upper + lower) * 0.9995);
    let dir = unit_or(way, DOWN);
    let along = (upper * upper + far * far - lower * lower) / (2. * far);
    let out = (upper * upper - along * along).max(0.).sqrt();
    let side = unit_or(sub(pole, scale(dir, dot(pole, dir))), Z);
    (
        add(a, add(scale(dir, along), scale(side, out))),
        add(a, scale(dir, far)),
    )
}

/// The same for a knee that has a floor below it, no lower than `low`. The leg stretches
/// out on the ground, and what it still bends turns to the side.
fn above(a: Vec3, b: Vec3, long: [f64; 2], pole: Vec3, low: f64) -> (Vec3, Vec3) {
    let (joint, end) = bend(a, b, long, pole);
    let under = low - joint[1];
    if under <= 0. {
        return (joint, end);
    }
    let way = sub(b, a);
    let far = norm(way).max(1e-9);
    let whole = far.max((long[0] + long[1]) * 0.9995);
    let flat = (under / 0.08).min(1.);
    let b = add(
        a,
        scale(way, mix(far, whole, flat * flat * (3. - 2. * flat)) / far),
    );
    let b = [b[0], b[1].max(end[1]), b[2]];
    let (joint, end) = bend(a, b, long, pole);
    if joint[1] >= low {
        return (joint, end);
    }
    let axis = unit_or(sub(end, a), DOWN);
    let foot = add(a, scale(axis, dot(sub(joint, a), axis)));
    let arm = sub(joint, foot);
    let aside = cross(axis, arm);
    // Its height over the line is `most` times the cosine of the angle from `top`.
    let (most, top) = (arm[1].hypot(aside[1]), aside[1].atan2(arm[1]));
    let off = ((low - foot[1]) / most.max(1e-9)).clamp(-1., 1.).acos();
    let at = |angle: f64| {
        let (sin, cos) = angle.sin_cos();
        add(foot, add(scale(arm, cos), scale(aside, sin)))
    };
    let [a, b] = [top - off, top + off].map(|angle| between(0., angle));
    (at(if a.abs() < b.abs() { a } else { b }), end)
}

struct Solver {
    scale: f64,
    joints: [Placed; JOINTS],
    body: Quat,
}
impl Solver {
    fn new(s: &Shown) -> Self {
        // The whole body tips when it falls or swims.
        let mut body = Swim {
            tilt: s.water * s.swim.tilt,
            ..s.swim
        }
        .body(s.yaw);
        body = slerp(body, s.lies, s.fall);
        Self {
            scale: s.scale,
            joints: [Placed {
                at: [0.; 3],
                turn: IDENTITY,
            }; JOINTS],
            body,
        }
    }
    fn rest(&self, joint: Joint) -> Vec3 {
        PERSON.fitted(joint as usize, self.scale)
    }
    /// Hang a joint on its parent and turn it.
    fn hang(&mut self, joint: Joint, parent: Joint, turn: Quat) -> Vec3 {
        let p = self.joints[parent as usize];
        let at = add(
            p.at,
            rotate(p.turn, sub(self.rest(joint), self.rest(parent))),
        );
        self.joints[joint as usize] = Placed {
            at,
            turn: normalized(turn),
        };
        at
    }
    fn solve(mut self, s: &Shown) -> Pose {
        use Joint::*;
        let upright = (1. - s.fall) * (1. - s.water);
        let hold = &s.hold;
        // Lean as a turn about a level axis.
        let size = s.lean[0].hypot(s.lean[1]);
        let tilt = |share: f64| {
            if size < 1e-6 {
                return IDENTITY;
            }
            turn(
                [s.lean[1] / size, 0., -s.lean[0] / size],
                share * size.min(0.7) * upright,
            )
        };
        let head = heading(s.yaw);
        let across = [head[1], 0., -head[0]];
        let bow = |angle: f64| turn(across, angle);
        let crouch = s.crouch * upright;

        // Reaching low or swinging a tool bows the trunk, bends the knees and twists the chest.
        let r = s.reach;
        let mut grip_weight: f64 = 0.;
        let mut grip_low: f64 = 0.;
        let mut grip_side: f64 = 0.;
        let mut grip_reach: f64 = 0.;
        for (share, touch) in s.grasps {
            let w = share * share * (1. + 2. * (1. - share)) * upright;
            if w > 0. {
                grip_weight += w;
                let low = (r.low_start - touch.at[1]).max(0.);
                grip_low = grip_low.max(w * low);
                let aside = touch.at[0] * head[1] - touch.at[2] * head[0];
                let ahead = touch.at[0] * head[0] + touch.at[2] * head[1];
                grip_side += w * aside;
                grip_reach = grip_reach.max(w * (ahead - 0.25).max(0.));
            }
        }
        let hand_bow = (r.bow_low * grip_low + r.bow_ahead * grip_reach).min(r.bow_max);
        let hand_drop = (r.drop_gain * (grip_low - r.drop_onset).max(0.)).min(r.drop_max);
        let hand_twist = if grip_weight > 0. {
            (r.twist_gain * (grip_side / grip_weight)).clamp(-r.twist_max, r.twist_max)
                * grip_weight.min(1.)
        } else {
            0.
        };

        // Those of a swimmer roll with the arms, the chest more than the hips.
        let rolls = s.water * s.swim.roll();
        let [turns, tip, breast, lean] =
            [hold.hips, hold.tip, hold.breast, hold.lean].map(|a| a * upright);
        let pelvis = compose(
            compose(tilt(0.55), bow(0.25 * crouch + r.pelvis_bow * hand_bow)),
            compose(
                self.body,
                compose(
                    turn(Y, turns + 0.5 * rolls + r.pelvis_twist * hand_twist),
                    turn(Z, tip),
                ),
            ),
        );
        let middle = self.rest(Pelvis);
        let hips = scale(add(self.rest(ThighL), self.rest(ThighR)), 0.5);
        let mut pelvis_at = rotate(pelvis, sub(middle, hips));
        pelvis_at[1] += (s.scale - 1.) * (STAND - ANKLE) * upright - hand_drop;
        self.joints[Pelvis as usize] = Placed {
            at: pelvis_at,
            turn: pelvis,
        };
        let spine = compose(
            self.body,
            compose(
                turn(
                    Y,
                    0.75 * rolls + 0.5 * (turns + breast) + r.spine_twist * hand_twist,
                ),
                turn(Z, 0.5 * (tip + lean)),
            ),
        );
        let spine = compose(
            compose(tilt(0.85), bow(0.45 * crouch + r.spine_bow * hand_bow)),
            spine,
        );
        self.hang(Spine, Pelvis, spine);
        let [aside, up] = hold.look;
        let against = rolls + breast + hand_twist;
        let chest = compose(
            compose(tilt(1.), bow(0.55 * crouch + hold.bow * upright + hand_bow)),
            compose(self.body, compose(turn(Y, against), turn(Z, lean))),
        );
        self.hang(Chest, Spine, chest);
        // Eyes stay level and look where the person will go.
        let gaze = compose(turn(Y, s.yaw + aside), turn(X, -up));
        // A swimmer looks ahead, as far as the neck lets them bend back.
        let back = (s.swim.tilt - 0.25 * s.swim.flat).clamp(-0.3, 1.15) * s.water;
        let free = compose(self.body, turn(X, -back));
        let to = |share: f64| slerp(chest, slerp(gaze, free, s.fall.max(s.water)), share);
        self.hang(Neck, Chest, to(0.5));
        self.hang(Head, Neck, to(1.));

        for i in 0..2 {
            self.leg(s, i, pelvis);
            self.arm(s, i, chest);
        }
        Pose {
            place: s.place,
            joints: self.joints,
        }
    }

    fn leg(&mut self, s: &Shown, i: usize, pelvis: Quat) {
        let pick = |l: Joint, r: Joint| if i == 0 { l } else { r };
        let (thigh, shin) = (
            pick(Joint::ThighL, Joint::ThighR),
            pick(Joint::ShinL, Joint::ShinR),
        );
        let (foot, toes) = (
            pick(Joint::FootL, Joint::FootR),
            pick(Joint::ToesL, Joint::ToesR),
        );
        let [t, k, a, b] = [thigh, shin, foot, toes].map(|j| self.rest(j));
        let hip = self.hang(thigh, Joint::Pelvis, pelvis);
        let long = [norm(sub(k, t)), norm(sub(a, k))];

        // Boot and ankle in the frame of a flat boot: the ball and the heel.
        let sole = s.soles[i];
        let level = compose(
            aim(Y, Z, sole.normal, [sole.yaw.sin(), 0., sole.yaw.cos()]),
            IDENTITY,
        );
        let middle = [a[0], 0., a[2] + BEHIND];
        let place = |pitch: f64| {
            let pivot = if pitch > 0. {
                [a[0], 0., b[2]]
            } else {
                [a[0], 0., a[2] - 0.060]
            };
            let tip = turn(X, pitch);
            let ankle = add(pivot, rotate(tip, sub(a, pivot)));
            (
                add(sole.at, rotate(level, sub(ankle, middle))),
                compose(level, tip),
            )
        };
        let mut pitch = sole.pitch;
        let (mut ankle, mut turned) = place(pitch);
        let most = (long[0] + long[1]) * 0.998;
        // A leg that is too short for a flat sole tips it, the more it lacks: onto the heel
        // for a foot that comes down on it, and else onto the ball.
        let toward = tips_toward(sole.pitch);
        let [least, highest] = [pitch.min(-0.6), pitch.max(TIPTOE)];
        for _ in 0..2 {
            let lacks = norm(sub(ankle, hip)) - most;
            if lacks <= 0. {
                break;
            }
            // Heel and ball are about that far from under the ankle.
            pitch = (pitch + toward * lacks / 0.15).clamp(least, highest);
            (ankle, turned) = place(pitch);
        }
        let (trails, kneels) = (s.limp.trails[i], s.limp.kneels[i]);
        if kneels > 0. {
            // The shin lies behind the knee, the toes hold on to the ground.
            let [x, z] = heading(s.yaw);
            let knee = sole.at[1] + 0.06;
            let behind = long[1] * 0.98;
            let to = [hip[0] - behind * x, knee + 0.05, hip[2] - behind * z];
            ankle = midway(ankle, to, kneels);
            turned = slerp(turned, compose(level, turn(X, 1.25)), kneels);
        }
        if trails > 0. {
            // The legs of somebody who falls trail behind the body. On the back the knees
            // are a little up, on the front they are straight.
            let bent = rotate(self.body, Z)[1].max(0.);
            let way = rotate(
                turn(X, -0.35 * bent),
                scale(sub(a, t), 0.9995 - 0.0395 * bent),
            );
            ankle = midway(ankle, add(hip, rotate(self.body, way)), trails);
            turned = slerp(turned, compose(self.body, turn(X, 0.3)), trails);
        }
        if s.fall > 0. {
            // Not into the ground.
            let toe = rotate(turned, sub(b, a))[1].min(0.);
            let low = s.limp.floor + (0.02 - toe).max(0.07);
            // Who only begins to fall may stand on a step over the ground there.
            ankle[1] = ankle[1].max(low - 1. + (4. * s.fall).min(1.));
        }
        let swim = s.swim.leg(i);
        if s.water > 0. {
            ankle = midway(ankle, rotate(self.body, swim.at[2]), s.water);
            let [along, up] = [swim.along, scale(swim.face, -1.)].map(|v| rotate(self.body, v));
            turned = slerp(turned, aim(Y, Z, up, along), s.water);
        }
        // A knee is a hinge across the way that body and toes point, wherever the leg is.
        // Out is where that side of the body is. Who lies on it has none.
        let out = scale(rotate(self.body, X), if i == 0 { 1. } else { -1. });
        let out = [out[0], out[2]];
        let front = add(
            add(rotate(self.body, Z), scale(rotate(turned, Z), 0.6)),
            [0.12 * out[0], 0., 0.12 * out[1]],
        );
        let across = rotate(self.body, X);
        let hinge = unit_or(cross(rotate(self.body, Y), front), across);
        let pole = unit_or(cross(sub(ankle, hip), hinge), front);
        // Whoever lies bends them to the front, whatever way the legs point.
        let pole = midway(pole, unit_or(front, Z), (2. * s.fall).min(1.));
        // Their knees are a little apart, so that the ground pushes them no other way.
        let pole = add(pole, scale([out[0], 0., out[1]], 0.35 * s.fall));
        let mut pole = midway(pole, rotate(self.body, swim.pole), s.water);
        // There is no room below the hips of who lies: the knee goes out to the side.
        let low = ((0.45 - (hip[1] - s.limp.floor)) / 0.2).clamp(0., 1.);
        let aside = s.fall * low * (-pole[1]).max(0.);
        pole = add(pole, scale([out[0], 0.95, out[1]], aside));
        let (knee, end) = if s.fall > 0. {
            above(hip, ankle, long, pole, s.limp.floor + 0.06 * s.fall)
        } else {
            bend(hip, ankle, long, pole)
        };
        let pole = add(pole, scale(sub(knee, scale(add(hip, end), 0.5)), 4.));
        self.joints[thigh as usize].turn = aim(sub(k, t), Z, sub(knee, hip), pole);
        self.joints[shin as usize] = Placed {
            at: knee,
            turn: aim(sub(a, k), Z, sub(end, knee), pole),
        };
        self.joints[foot as usize] = Placed {
            at: end,
            turn: turned,
        };
        let bent = compose(turned, turn(X, -pitch.clamp(0., 1.1) * sole.toes));
        self.hang(toes, foot, bent);
    }

    fn arm(&mut self, s: &Shown, i: usize, chest: Quat) {
        let pick = |l: Joint, r: Joint| if i == 0 { l } else { r };
        let upper = pick(Joint::UpperArmL, Joint::UpperArmR);
        let (fore, hand) = (
            pick(Joint::ForearmL, Joint::ForearmR),
            pick(Joint::HandL, Joint::HandR),
        );
        let sign = if i == 0 { 1. } else { -1. };
        let collar = pick(Joint::ClavicleL, Joint::ClavicleR);
        let knuckle = Joint::finger(2, 0, i == 1);
        let [u, f, h, k] = [upper, fore, hand, knuckle].map(|j| self.rest(j));
        // Where the upper arm points in the frame of the chest, which way the elbow bends,
        // and where that leaves the forearm.
        let [pitch, out, elbow, inward] = s.hold.arms[i];
        let ((sp, cp), (so, co)) = (pitch.sin_cos(), out.sin_cos());
        let along = [sign * so, -co * cp, co * sp];
        let ahead = unit_or(sub(Z, scale(along, along[2])), Y);
        let (se, ce) = elbow.sin_cos();
        let (si, ci) = (inward / se.max(0.25)).clamp(-1.2, 1.2).sin_cos();
        let bends = add(scale(ahead, ci), scale(cross(along, ahead), sign * si));
        let low = add(scale(along, ce), scale(bends, se));
        let thumb = sub(scale(bends, ce), scale(along, se));
        let shoulder = compose(chest, aim(sub(f, u), Z, along, bends));
        let elbow = compose(chest, aim(sub(h, f), Z, low, thumb));
        // The shoulder itself goes up with an arm that is over it.
        let lifts = 0.4 * ((along[1] + 0.2) / 1.2).clamp(0., 1.);
        self.hang(
            collar,
            Joint::Chest,
            compose(chest, turn(Z, sign * (lifts + s.water * s.swim.shrug(i)))),
        );
        let mut turns = [shoulder, elbow, elbow];
        let mut curl = s.hold.grips[i];
        if s.fall > 0. {
            // Flat hands beside the shoulders, on the way that the body falls or faces.
            let at = self.hang(upper, collar, shoulder);
            let (up, left) = (rotate(self.body, Y), rotate(self.body, X));
            let head = [up[0], 0., up[2]];
            let [x, _, z] = unit_or(head, [s.yaw.sin(), 0., s.yaw.cos()]);
            let [ox, _, oz] = scale([z, 0., -x], sign * dot(left, [z, 0., -x]));
            let palm = [
                at[0] + 0.10 * x + 0.10 * ox,
                s.limp.floor + 0.08,
                at[2] + 0.10 * z + 0.10 * oz,
            ];
            // Elbows go outward and up. On its side the body has no out.
            let pole = [0.8 * ox, 0.6, 0.8 * oz];
            // From where the arm hangs by itself, and never into the ground.
            let props = s.limp.props;
            let joint = add(at, rotate(turns[0], sub(f, u)));
            let end = add(joint, rotate(turns[1], sub(h, f)));
            let mut wrist = midway(end, palm, props);
            // A hand that holds nobody up comes off the ground, or else its fingers whip
            // around where they swing through.
            wrist[1] = wrist[1].max(s.limp.floor + 0.09 + 0.12 * (1. - props));
            let long = [norm(sub(f, u)), norm(sub(h, f))];
            let (joint, end) = bend(at, wrist, long, pole);
            let pole = add(pole, scale(sub(joint, scale(add(at, end), 0.5)), 4.));
            let back = [0., 0., -1.];
            turns[0] = slerp(turns[0], aim(sub(f, u), back, sub(joint, at), pole), s.fall);
            turns[1] = slerp(
                turns[1],
                aim(sub(h, f), back, sub(end, joint), pole),
                s.fall,
            );
            // The fingers reach 0.19 m from the wrist.
            let flat = aim(sub(k, h), scale(X, -sign), [x, 0., z], DOWN);
            let bone = [sub(k, h), scale(X, -sign)];
            // The hand goes on where the forearm points, and down onto its palm.
            let hangs = slerp(turns[2], turns[1], s.fall);
            let hand = swing(hangs, flat, props, bone, [ox, 0., oz]);
            // Its fingers do not go into the ground.
            let points = unit_or(rotate(hand, bone[0]), DOWN);
            let room = ((end[1] - s.limp.floor - 0.03) / 0.19).clamp(0., 1.);
            turns[2] = if -points[1] > room {
                let level = unit_or([points[0], 0., points[2]], [x, 0., z]);
                let level = scale(level, (1. - room * room).sqrt());
                compose(arc(points, [level[0], -room, level[2]]), hand)
            } else {
                hand
            };
            curl = curl.map(|c| mix(c, 0.1, s.fall));
        }
        if s.water > 0. {
            // The hands go where they push the water. Elbows point back at rest.
            let swim = s.swim.arm(i);
            let at = self.hang(upper, collar, shoulder);
            let world = |v: Vec3| rotate(self.body, v);
            let (joint, end) = bend(
                at,
                world(swim.at[2]),
                [norm(sub(f, u)), norm(sub(h, f))],
                world(swim.pole),
            );
            let back = [0., 0., -1.];
            let pole = sub(joint, scale(add(at, end), 0.5));
            let pole = add(
                world(scale(swim.pole, 0.1)),
                scale(unit_or(pole, Z), norm(pole).min(1.) * 10.),
            );
            let wet = [
                aim(sub(f, u), back, sub(joint, at), pole),
                aim(sub(h, f), back, sub(end, joint), pole),
                aim(
                    sub(k, h),
                    scale(X, -sign),
                    world(swim.along),
                    world(swim.face),
                ),
            ];
            turns = std::array::from_fn(|k| slerp(turns[k], wet[k], s.water));
            curl = curl.map(|c| mix(c, 0.05, s.water));
        }
        let (holds, touch) = s.grasps[i];
        let holds = holds * holds * (3. - 2. * holds) * (1. - s.fall) * (1. - s.water);
        if holds > 0. {
            let r = s.reach;
            // Protract the clavicle slightly when the hand stretches far ahead.
            let at0 = self.hang(upper, collar, shoulder);
            let long = [norm(sub(f, u)), norm(sub(h, f))];
            let span = norm(sub(touch.at, at0));
            let stretch = ((span / (long[0] + long[1]) - r.collar_onset) / (1. - r.collar_onset))
                .clamp(0., 1.);
            if stretch > 0. {
                let protract = compose(chest, turn(Y, -sign * r.collar_max * stretch * holds));
                self.hang(collar, Joint::Chest, protract);
            }
            let at = self.hang(upper, collar, shoulder);
            let ([ox, oz], [hx, hz]) = (side(s.yaw, i), heading(s.yaw));
            // Fingers point along the handle/requested axis, or ahead/up when unset.
            let ahead = [hx, 0., hz];
            let along = if norm(touch.along) > 0.5 {
                unit_or(touch.along, ahead)
            } else if dot(ahead, touch.palm).abs() > 0.7 {
                Y
            } else {
                ahead
            };
            // Place the palm centre on `touch.at`; curled fingers wrap around thin handles.
            let palm_off = r.palm_open - r.palm_curl * touch.curl.clamp(0., 1.);
            let thick_off = r.handle_thick * touch.curl.clamp(0., 1.);
            let wrist = sub(
                sub(touch.at, scale(along, palm_off)),
                scale(touch.palm, thick_off),
            );
            // Elbows out and down.
            let pole = [0.5 * ox - 0.3 * hx, -0.8, 0.5 * oz - 0.3 * hz];
            let (joint, end) = bend(at, wrist, long, pole);
            let back = [0., 0., -1.];
            let there = [
                aim(sub(f, u), back, sub(joint, at), pole),
                aim(sub(h, f), back, sub(end, joint), pole),
                aim(sub(k, h), scale(X, -sign), along, touch.palm),
            ];
            turns = std::array::from_fn(|k| slerp(turns[k], there[k], holds));
            let grip_curl = r.curl_open + r.curl_fist * touch.curl.clamp(0., 1.);
            curl = curl.map(|c| mix(c, grip_curl, holds));
        }
        self.hang(upper, collar, turns[0]);
        self.hang(fore, upper, turns[1]);
        self.hang(hand, fore, turns[2]);
        self.fingers(hand, i, turns[2], curl);
    }
}

impl Solver {
    /// Bend each finger towards the palm by so many radians in all, shared by its joints,
    /// and the thumb by less.
    fn fingers(&mut self, hand: Joint, i: usize, palm: Quat, curl: [f64; FINGERS]) {
        let of = |finger, k| self.rest(Joint::finger(finger, k, i == 1));
        // About the row of the knuckles, from the index to the little finger.
        let row = unit_or(sub(of(4, 0), of(1, 0)), Z);
        let row = scale(row, if i == 0 { 1. } else { -1. });
        for (finger, curl) in curl.iter().enumerate() {
            let whole = curl * if finger == 0 { 0.4 } else { 1. };
            let (mut parent, mut bent) = (hand, 0.);
            for (k, share) in [0.4, 0.35, 0.25].into_iter().enumerate() {
                bent += share * whole;
                let joint = Joint::finger(finger, k, i == 1);
                self.hang(joint, parent, compose(palm, turn(row, bent)));
                parent = joint;
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const BONES: [(Joint, Joint); 10] = [
        (Joint::ThighL, Joint::ShinL),
        (Joint::ShinL, Joint::FootL),
        (Joint::ThighR, Joint::ShinR),
        (Joint::ShinR, Joint::FootR),
        (Joint::UpperArmL, Joint::ForearmL),
        (Joint::ForearmL, Joint::HandL),
        (Joint::UpperArmR, Joint::ForearmR),
        (Joint::ForearmR, Joint::HandR),
        (Joint::Pelvis, Joint::Spine),
        (Joint::Neck, Joint::Head),
    ];
    pub(crate) fn whole(pose: &Pose) {
        for (a, b) in BONES {
            let long = norm(sub(PERSON.heads[a as usize], PERSON.heads[b as usize]));
            let now = norm(sub(pose.joints[a as usize].at, pose.joints[b as usize].at));
            assert!(
                (long - now).abs() < 1e-6,
                "{a:?} to {b:?} is {now} m, not {long}"
            );
        }
    }
    #[test]
    fn somebody_who_stands_stands_on_flat_soles_with_whole_bones() {
        let person = Person::new(Location::new(3., 1., 2.), 0.7);
        let pose = person.shown().pose();
        whole(&pose);
        for foot in [Joint::FootL, Joint::FootR] {
            let f = pose.joints[foot as usize];
            let height = pose.place.translated(f.at).local[1] - 1.;
            assert!((height - ANKLE).abs() < 0.01, "ankle at {height}");
            assert!(rotate(f.turn, Y)[1] > 0.9999);
            // Toes point a little outward.
            assert!(dot(rotate(f.turn, Z), [0.7_f64.sin(), 0., 0.7_f64.cos()]) > 0.99);
        }
        let eye = person.eye().relative_to(Location::new(3., 1., 2.));
        assert!((1.60..1.72).contains(&eye[1]), "eyes at {eye:?}");
    }
}
