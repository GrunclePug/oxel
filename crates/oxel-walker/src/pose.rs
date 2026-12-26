//! From what the body does to where each bone is. Feet stay where they stand,
//! bones keep their length.
use crate::{
    person::*,
    skeleton::{FINGERS, JOINTS, Joint, PERSON, Placed, Pose},
    swim::Swim,
};
use oxel_ground::Location;
use oxel_systems::math::*;
use std::f64::consts::{FRAC_PI_2, TAU};

/// The sole as it is drawn: metres from the hips.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Boot {
    /// Where the middle of the sole is while it lies flat.
    pub at: Vec3,
    pub yaw: f64,
    /// Radians, heel up is positive. It turns about the ball or the heel.
    pub pitch: f64,
    pub normal: Vec3,
    pub down: f64,
}

/// A person at one moment, before the bones are worked out. Blend two of them
/// for a frame between two ticks.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shown {
    /// The middle between the hips.
    pub place: Location,
    pub yaw: f64,
    pub(crate) look: f64,
    pub(crate) gaze: f64,
    pub(crate) soles: [Boot; 2],
    /// Horizontal lean of the trunk, radians towards world x and z.
    pub(crate) lean: [f64; 2],
    pub(crate) phase: f64,
    /// Speed over the ground, m/s, and 1 for a run.
    pub(crate) speed: f64,
    pub(crate) run: f64,
    pub(crate) crouch: f64,
    pub(crate) air: f64,
    pub(crate) fall: f64,
    pub(crate) way: [f64; 2],
    /// 1 for somebody who swims.
    pub(crate) water: f64,
    pub(crate) swim: Swim,
    pub(crate) startle: f64,
}

impl Person {
    /// What a frame shows of this person.
    pub fn shown(&self) -> Shown {
        let speed = (self.velocity[0] - self.carried[0]).hypot(self.velocity[2] - self.carried[2]);
        let g = self.gravity.max(2.);
        let head = heading(self.yaw);
        let up = self.intent.gaze.clamp(-1.2, 1.2);
        let run = f64::from(u8::from(self.run));
        let air = f64::from(u8::from(!self.grounded() && !self.floating));
        let forward = 0.02 * speed + 0.045 * run * speed.min(4.) / 4.;
        let slope = (self.way.grade * speed.min(1.)).clamp(-0.25, 0.6) * 0.35;
        let lean = [0, 1].map(|k| {
            (0.45 * self.pull[k] / g).clamp(-0.35, 0.35) * (1. - 0.7 * air) + self.sway[k] * 1.2
                - self.tip[k] * 0.9
                + (forward + slope) * head[k]
        });
        let hip = add(self.hip, self.shifts());
        let soles = self.feet.map(|f| Boot {
            at: sub(f.at, hip),
            yaw: f.yaw,
            pitch: f.pitch,
            normal: f.normal,
            down: f64::from(u8::from(f.down)),
        });
        Shown {
            place: self.origin.translated(hip),
            yaw: self.yaw,
            look: between(self.yaw, self.aim).clamp(-1.1, 1.1),
            gaze: up,
            soles,
            lean,
            phase: self.phase,
            speed,
            run,
            crouch: f64::from(u8::from(self.intent.crouch && !self.floating)),
            air,
            fall: self.fall.map_or(0., |f| match f.rise {
                Some(t) => f.tilt * (1. - (t / RISE).clamp(0., 1.)),
                None => f.tilt,
            }),
            way: self.fall.map_or([0.; 2], |f| f.way),
            water: self.afloat,
            swim: self.swim,
            startle: (self.sway[0].hypot(self.sway[1]) * 4.)
                .min(1.)
                .max(if self.hard { 0.5 } else { 0. }),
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
        let aside = ease * (0.022 * lean + 0.003 * (TAU * t / 3.1 + own).sin());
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
                down: mix(a.down, b.down, s),
            }
        });
        Self {
            place: self.place.translated(scale(way, s)),
            yaw: turned(self.yaw, to.yaw, s),
            look: mix(self.look, to.look, s),
            gaze: mix(self.gaze, to.gaze, s),
            soles,
            lean: two(self.lean, to.lean),
            phase: loop_(self.phase, to.phase),
            speed: mix(self.speed, to.speed, s),
            run: mix(self.run, to.run, s),
            crouch: mix(self.crouch, to.crouch, s),
            air: mix(self.air, to.air, s),
            fall: mix(self.fall, to.fall, s),
            way: if to.fall > 0. { to.way } else { self.way },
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
            startle: mix(self.startle, to.startle, s),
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

struct Solver {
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
        if s.fall > 0. {
            let axis = [s.way[1], 0., -s.way[0]];
            body = compose(turn(axis, FRAC_PI_2 * 0.95 * s.fall), body);
        }
        Self {
            joints: [Placed {
                at: [0.; 3],
                turn: IDENTITY,
            }; JOINTS],
            body,
        }
    }
    fn rest(joint: Joint) -> Vec3 {
        PERSON.heads[joint as usize]
    }
    /// Hang a joint on its parent and turn it.
    fn hang(&mut self, joint: Joint, parent: Joint, turn: Quat) -> Vec3 {
        let p = self.joints[parent as usize];
        let at = add(
            p.at,
            rotate(p.turn, sub(Self::rest(joint), Self::rest(parent))),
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
        let stride = (s.speed / 1.4).min(1.) * upright;
        let (sin, cos) = (TAU * s.phase).sin_cos();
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

        // Hips turn with the leg that swings forward, the chest against them.
        // Those of a swimmer roll with the arms, the chest more than the hips.
        let rolls = s.water * s.swim.roll();
        let twist = 0.09 * stride * (1. + 0.5 * s.run) * cos - 0.5 * rolls;
        let roll = 0.05 * stride * sin;
        let pelvis = compose(
            compose(tilt(0.55), bow(0.25 * crouch)),
            compose(self.body, compose(turn(Y, -twist), turn(Z, roll))),
        );
        let middle = Self::rest(Pelvis);
        let hips = scale(add(Self::rest(ThighL), Self::rest(ThighR)), 0.5);
        self.joints[Pelvis as usize] = Placed {
            at: rotate(pelvis, sub(middle, hips)),
            turn: pelvis,
        };
        let spine = compose(
            self.body,
            compose(turn(Y, 0.75 * rolls), turn(Z, -0.5 * roll)),
        );
        let spine = compose(compose(tilt(0.85), bow(0.45 * crouch)), spine);
        self.hang(Spine, Pelvis, spine);
        let against = 1.3 * (twist + 0.5 * rolls) + rolls + 0.15 * s.look * (1. - s.water);
        let chest = compose(
            compose(tilt(1.), bow(0.55 * crouch)),
            compose(self.body, turn(Y, against)),
        );
        self.hang(Chest, Spine, chest);
        // Eyes stay level and look where the person will go.
        let gaze = compose(turn(Y, s.yaw + s.look), turn(X, -s.gaze));
        // A swimmer looks ahead, as far as the neck lets them bend back.
        let back = (s.swim.tilt - 0.25 * s.swim.flat).clamp(-0.3, 1.15) * s.water;
        let free = compose(self.body, turn(X, -back));
        let to = |share: f64| {
            slerp(
                chest,
                slerp(gaze, free, if s.fall > 0.5 { 1. } else { s.water }),
                share,
            )
        };
        self.hang(Neck, Chest, to(0.5));
        self.hang(Head, Neck, to(1.));

        for i in 0..2 {
            self.leg(s, i, pelvis, head);
            self.arm(s, i, chest, stride, if i == 0 { cos } else { -cos });
        }
        Pose {
            place: s.place,
            joints: self.joints,
        }
    }

    fn leg(&mut self, s: &Shown, i: usize, pelvis: Quat, head: [f64; 2]) {
        let pick = |l: Joint, r: Joint| if i == 0 { l } else { r };
        let (thigh, shin) = (
            pick(Joint::ThighL, Joint::ThighR),
            pick(Joint::ShinL, Joint::ShinR),
        );
        let (foot, toes) = (
            pick(Joint::FootL, Joint::FootR),
            pick(Joint::ToesL, Joint::ToesR),
        );
        let [t, k, a, b] = [thigh, shin, foot, toes].map(Self::rest);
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
        // A leg that is too short for a flat sole stands on its heel in front of
        // the body and on its ball behind it.
        let ahead = sub(ankle, hip);
        let ahead = ahead[0] * sole.yaw.sin() + ahead[2] * sole.yaw.cos() > 0.;
        while norm(sub(ankle, hip)) > most && sole.down > 0.5 && (-0.6..TIPTOE).contains(&pitch) {
            pitch += if ahead { -0.03 } else { 0.03 };
            (ankle, turned) = place(pitch);
        }
        if s.fall > 0. {
            // The legs of somebody who falls trail behind the body.
            let way = rotate(
                turn(X, -0.35 * s.fall),
                scale(sub(a, t), 1. - 0.04 * s.fall),
            );
            ankle = midway(ankle, add(hip, rotate(self.body, way)), s.fall);
            turned = slerp(turned, compose(self.body, turn(X, 0.3 * s.fall)), s.fall);
        }
        let swim = s.swim.leg(i);
        if s.water > 0. {
            ankle = midway(ankle, rotate(self.body, swim.at[2]), s.water);
            let [along, up] = [swim.along, scale(swim.face, -1.)].map(|v| rotate(self.body, v));
            turned = slerp(turned, aim(Y, Z, up, along), s.water);
        }
        let front = rotate(self.body, Z);
        let toe = rotate(turned, Z);
        let out = side(s.yaw, i);
        let pole = add(
            add(scale(front, 1.), scale(toe, 0.6)),
            [
                0.12 * out[0] + 0.2 * head[0],
                0.25,
                0.12 * out[1] + 0.2 * head[1],
            ],
        );
        let pole = midway(pole, rotate(self.body, swim.pole), s.water);
        let (knee, end) = bend(hip, ankle, long, pole);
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
        let bent = if sole.down > 0.5 && pitch > 0. {
            compose(turned, turn(X, -pitch.min(1.1)))
        } else {
            turned
        };
        self.hang(toes, foot, bent);
    }

    fn arm(&mut self, s: &Shown, i: usize, chest: Quat, stride: f64, swing: f64) {
        let pick = |l: Joint, r: Joint| if i == 0 { l } else { r };
        let upper = pick(Joint::UpperArmL, Joint::UpperArmR);
        let (fore, hand) = (
            pick(Joint::ForearmL, Joint::ForearmR),
            pick(Joint::HandL, Joint::HandR),
        );
        let sign = if i == 0 { 1. } else { -1. };
        let collar = pick(Joint::ClavicleL, Joint::ClavicleR);
        self.hang(
            collar,
            Joint::Chest,
            compose(chest, turn(Z, sign * s.water * s.swim.shrug(i))),
        );
        // The arm goes back while the leg on its side goes forward.
        let wide = 0.30 + 0.35 * s.run;
        let mut angle = -wide * stride * swing + 0.05 + 0.12 * s.run - 0.05 * stride;
        let mut flex = 0.25 + 0.15 * stride + 1.25 * s.run * stride + 0.12 * stride * (1. - swing);
        let mut out = 0.05 + 0.08 * s.run;
        let loose = s.air.max(s.startle) * (1. - s.water);
        angle += 0.25 * loose;
        out += 0.55 * loose;
        flex += 0.35 * loose;
        angle += 0.35 * s.crouch;
        flex += 0.5 * s.crouch;
        angle = mix(angle, 1.3, s.fall);
        out = mix(out, 0.5, s.fall);
        flex = mix(flex, 0.9, s.fall);
        let knuckle = Joint::finger(2, 0, i == 1);
        let shoulder = compose(chest, compose(turn(Z, sign * out), turn(X, -angle)));
        let elbow = compose(shoulder, compose(turn(Y, -sign * 0.25), turn(X, -flex)));
        let mut turns = [shoulder, elbow, elbow];
        let mut curl = 0.25 + 0.7 * s.run;
        if s.water > 0. {
            // The hands go where they push the water. Elbows point back at rest.
            let swim = s.swim.arm(i);
            let [u, f, h, k] = [upper, fore, hand, knuckle].map(Self::rest);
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
            curl = mix(curl, 0.05, s.water);
        }
        self.hang(upper, collar, turns[0]);
        self.hang(fore, upper, turns[1]);
        self.hang(hand, fore, turns[2]);
        self.fingers(hand, i, turns[2], curl);
    }
}

impl Solver {
    /// Bend every finger towards the palm by `curl` radians in all, shared by its joints,
    /// and the thumb by less.
    fn fingers(&mut self, hand: Joint, i: usize, palm: Quat, curl: f64) {
        let of = |finger, k| Self::rest(Joint::finger(finger, k, i == 1));
        // About the row of the knuckles, from the index to the little finger.
        let row = unit_or(sub(of(4, 0), of(1, 0)), Z);
        let row = scale(row, if i == 0 { 1. } else { -1. });
        for finger in 0..FINGERS {
            let whole = curl
                * if finger == 0 {
                    0.4
                } else {
                    0.9 + 0.1 * finger as f64
                };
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

fn slerp(a: Quat, b: Quat, s: f64) -> Quat {
    let near = if (0..4).map(|k| a[k] * b[k]).sum::<f64>() < 0. {
        -1.
    } else {
        1.
    };
    normalized(std::array::from_fn(|k| mix(a[k], near * b[k], s)))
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
            assert!(dot(rotate(f.turn, Z), [0.7_f64.sin(), 0., 0.7_f64.cos()]) > 0.999);
        }
        let eye = person.eye().relative_to(Location::new(3., 1., 2.));
        assert!((1.60..1.72).contains(&eye[1]), "eyes at {eye:?}");
    }
}
