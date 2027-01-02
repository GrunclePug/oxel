//! From what the body does to where each bone is. Feet stay put, bones keep their length.
use crate::{
    fall::{Bones, slerp},
    limbs::Hold,
    person::*,
    skeleton::{FINGERS, JOINTS, Joint, PERSON, Placed, Pose},
    swim::Swim,
};
use oxel_ground::Location;
use oxel_systems::{math::*, params};
use std::f64::consts::TAU;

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

/// A person at one moment, before the bones are worked out.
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
    /// How far somebody keeps their back straight to lift, 0 to 1, and how far it bows, rad.
    pub(crate) heave: [f64; 2],
    /// Physical segment rotations when the boots cannot carry the body.
    bones: Option<Bones>,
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
    fn weight(&self) -> f64 {
        (self.mass() * self.gravity.max(2.)).max(1.)
    }
    pub(crate) fn brace_dip(&self) -> f64 {
        let r = self.reach;
        (len(self.brace_now) / self.weight() * r.brace_knee_gain).clamp(0., r.brace_knee_max)
            * (1. - self.limbs.flies())
    }
    /// What a frame shows of this person.
    pub fn shown(&self) -> Shown {
        let speed = self.speed_over_ground();
        let g = self.gravity.max(2.);
        let head = heading(self.yaw);
        let air = self.limbs.flies();
        let forward =
            (0.02 * speed + 0.045 * self.limbs.mix[2] * speed.min(4.) / 4. + 0.048 * self.sprint())
                * (1. - self.prep.braking);
        let slope = (self.way.grade * speed.min(1.)).clamp(-0.25, 0.6) * 0.35;
        let (weight, most) = (self.weight(), self.reach.brace_lean_max);
        let lean = [0, 1].map(|k| {
            // The effort they are preparing leads the acceleration they feel.
            let drive = 0.58 * self.prep.push[k] + 0.42 * self.pull[k];
            (0.5 * drive / g).clamp(-0.35, 0.35) * (1. - 0.7 * air) + self.sway[k] * 1.2
                - self.tip[k] * 0.9
                + (forward + slope) * head[k]
                + (self.brace_now[k] / weight).clamp(-most, most) * (1. - air)
        });
        let shifts = self.fall.as_ref().map(|fall| fall.offset());
        let hip = add(self.hip, shifts.unwrap_or_else(|| self.shifts()));
        let soles = self.feet.map(|f| Boot {
            at: sub(f.at, hip),
            yaw: f.yaw,
            pitch: f.pitch,
            normal: f.normal,
            toes: (1. - 5. * f.part)
                .max(5. * f.part - 4.)
                .max(f64::from(f.down)),
        });
        Shown {
            scale: self.stature.scale(),
            place: self.origin.translated(hip),
            yaw: self.yaw,
            hold: self.holds(),
            soles,
            lean,
            crouch: (self.limbs.crouches() + self.brace_dip()).clamp(0., 1.),
            heave: self.heaves.map(|[x, _]| x),
            bones: self.fall.as_ref().map(|f| f.bones()),
            water: self.afloat,
            swim: self.swim,
            grasps: self.grasps,
            reach: self.reach,
            shovel: self.shovel,
        }
    }
    /// How far standing hips are from over their feet (Duarte and Zatsiorsky 1999, sizes by
    /// assumption). It moves only the figure, so whoever stands lets the ground rest.
    fn shifts(&self) -> Vec3 {
        let (t, ease, own) = (self.idle, smooth(self.rest), self.prints as f64);
        let lean = (2.5 * (TAU * t / 13. + own).sin()).tanh();
        let aside = ease * (0.022 * lean + 0.003 * (TAU * t / 3.1 + own).sin()) + self.rocks();
        let ahead = ease * 0.005 * ((TAU * t / 4.3 + own).sin() + 0.6 * (TAU * t / 7.9).sin());
        let out = side(self.yaw, 0).map(|v| aside * v);
        let [x, z] = along(out, heading(self.yaw), ahead);
        // The knee of the free leg gives a little.
        [x, -0.006 * ease * lean * lean, z]
    }
    /// Where the eyes are.
    pub fn eye(&self) -> Location {
        self.shown().eye()
    }
}

fn turned(a: f64, b: f64, s: f64) -> f64 {
    a + between(a, b) * s
}

impl Shown {
    /// Show a nearby fall on another machine, without a second simulation.
    pub fn remote_fall(&mut self, pivots: &[(Location, Quat)]) {
        if let Some((at, scale, bones)) = Bones::remote(pivots) {
            self.place = at;
            self.scale = scale;
            self.bones = Some(bones);
        }
    }
    /// The pelvis pivot and the turns of a body in flight, which a walker has to be posed for.
    fn flight(&self) -> (Location, Bones) {
        if let Some(turns) = self.bones {
            return (self.place, turns);
        }
        let pose = self.pose();
        let pelvis = pose.place.translated(pose.joints[0].at);
        (pelvis, Bones::capture(&pose))
    }
    /// The moment `s` of the way from this one to `to`, 0 to 1.
    pub fn blend(&self, to: &Self, s: f64) -> Self {
        let round = |a: f64, b: f64| turned(a * TAU, b * TAU, s) / TAU;
        let way = to.place.relative_to(self.place);
        // The feet are blended in the world, so that one that stands stands.
        let soles = [0, 1].map(|i| {
            let (a, b) = (self.soles[i], to.soles[i]);
            Boot {
                at: [0, 1, 2].map(|k| mix(a.at[k], way[k] + b.at[k], s) - way[k] * s),
                yaw: turned(a.yaw, b.yaw, s),
                pitch: mix(a.pitch, b.pitch, s),
                normal: unit_or(mixes(a.normal, b.normal, s), Y),
                toes: mix(a.toes, b.toes, s),
            }
        });
        let (place, bones) = if self.bones.is_some() || to.bones.is_some() {
            let ((a, from), (b, end)) = (self.flight(), to.flight());
            let place = a.translated(scale(b.relative_to(a), s));
            (place, Some(from.blend(&end, s)))
        } else {
            (self.place.translated(scale(way, s)), None)
        };
        let (a, b) = (self.swim, to.swim);
        Self {
            scale: mix(self.scale, to.scale, s),
            place,
            yaw: turned(self.yaw, to.yaw, s),
            hold: self.hold.blend(&to.hold, s),
            soles,
            lean: mixes(self.lean, to.lean, s),
            crouch: mix(self.crouch, to.crouch, s),
            heave: mixes(self.heave, to.heave, s),
            bones,
            water: mix(self.water, to.water, s),
            swim: Swim {
                arms: round(a.arms, b.arms),
                legs: round(a.legs, b.legs),
                tilt: mix(a.tilt, b.tilt, s),
                flat: mix(a.flat, b.flat, s),
                dive: mix(a.dive, b.dive, s),
                reach: mixes(a.reach, b.reach, s),
                press: mix(a.press, b.press, s),
                beat: mix(a.beat, b.beat, s),
                steer: mix(a.steer, b.steer, s),
                rudder: mix(a.rudder, b.rudder, s),
                tip: mix(a.tip, b.tip, s),
                back: mix(a.back, b.back, s),
                ..b
            },
            grasps: [0, 1].map(|i| {
                let [(a, was), (b, now)] = [self.grasps[i], to.grasps[i]];
                // One that only starts goes to where it will be.
                let was = if a > 0. { was } else { now };
                let touch = Touch {
                    at: mixes(was.at, now.at, s),
                    palm: unit_or(mixes(was.palm, now.palm, s), Y),
                    along: if norm(now.along) > 0.5 || norm(was.along) > 0.5 {
                        unit_or(mixes(was.along, now.along, s), Z)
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
                    at: mixes(a.at, b.at, s),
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
    /// Distance of the worse palm from its handle. A free hand cannot drive a two-handed tool.
    pub fn grip_gap(&self) -> f64 {
        self.handle_gap(self.grasps.map(|(_, t)| t))
    }
    pub(crate) fn handle_gap(&self, handles: [Touch; 2]) -> f64 {
        let free = |(w, g): &(f64, Touch)| *w < 1. || norm(g.along) < 0.5;
        if self.grasps.iter().any(free) {
            return f64::INFINITY;
        }
        let pose = self.pose();
        let gap = |(t, hand): (Touch, Joint)| {
            norm(sub(
                pose.joints[hand as usize].at,
                t.wrist(self.reach, t.along),
            ))
        };
        let hands = [Joint::HandL, Joint::HandR];
        handles.into_iter().zip(hands).map(gap).fold(0., f64::max)
    }
    /// Every bone.
    pub fn pose(&self) -> Pose {
        if let Some(bones) = &self.bones {
            return bones.pose(self.place, self.scale);
        }
        let body = Swim {
            tilt: self.water * self.swim.tilt,
            ..self.swim
        }
        .body(self.yaw);
        let nowhere = Placed {
            at: [0.; 3],
            turn: IDENTITY,
        };
        Solver {
            scale: self.scale,
            joints: [nowhere; JOINTS],
            body,
        }
        .solve(self)
    }
}

impl Touch {
    pub(crate) fn wrist(self, reach: ReachPose, along: Vec3) -> Vec3 {
        let closed = self.curl.clamp(0., 1.);
        let palm = reach.palm_open - reach.palm_curl * closed;
        sub(
            sub(self.at, scale(along, palm)),
            scale(self.palm, reach.handle_thick * closed),
        )
    }
}

pub(crate) fn midway(a: Vec3, b: Vec3, s: f64) -> Vec3 {
    add(scale(a, 1. - s), scale(b, s))
}
/// Turn that takes the bone from `rest` to `now` and keeps `pole` in its plane.
pub(crate) fn aim(rest: Vec3, front: Vec3, now: Vec3, pole: Vec3) -> Quat {
    let frame = |d: Vec3, p: Vec3| {
        let d = unit_or(d, DOWN);
        let side = unit_or(cross(d, p), X);
        [side, d, cross(side, d)]
    };
    let (a, b) = (frame(rest, front), frame(now, pole));
    // Matrix b aᵀ.
    let m = |i: usize, j: usize| (0..3).map(|k| b[k][i] * a[k][j]).sum::<f64>();
    let skew = |i: usize| m((i + 2) % 3, (i + 1) % 3) - m((i + 1) % 3, (i + 2) % 3);
    let [xx, yy, zz] = [m(0, 0), m(1, 1), m(2, 2)];
    let trace = xx + yy + zz;
    if trace > 0. {
        let s = 2. * (trace + 1.).sqrt();
        return normalized([skew(0) / s, skew(1) / s, skew(2) / s, 0.25 * s]);
    }
    let (long, more) = if xx > yy && xx > zz {
        (0, 1. + xx - yy - zz)
    } else if yy > zz {
        (1, 1. + yy - xx - zz)
    } else {
        (2, 1. + zz - xx - yy)
    };
    let s = 2. * more.max(1e-12).sqrt();
    let mut q = [0, 1, 2, 3].map(|k| match k {
        3 => skew(long) / s,
        _ => (m(k, long) + m(long, k)) / s,
    });
    q[long] = 0.25 * s;
    normalized(q)
}

/// Joint between two bones from `a` towards `b` that bend to `pole`, and the end they reach.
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

/// Where the shoulders of somebody with a straight back are, from the middle between the hips.
pub(crate) fn shoulders(yaw: f64, bow: f64, scale: f64) -> [Vec3; 2] {
    let rest = |j: Joint| PERSON.fitted(j as usize, scale);
    let hips = midway(rest(Joint::ThighL), rest(Joint::ThighR), 0.5);
    let raised = (scale - 1.) * (STAND - ANKLE);
    let turned = compose(turn(Y, yaw), turn(X, bow));
    [Joint::UpperArmL, Joint::UpperArmR].map(|j| {
        let [x, y, z] = rotate(turned, sub(rest(j), hips));
        [x, y + raised, z]
    })
}
/// From the shoulder to the wrist of a straight arm.
pub(crate) fn arm(scale: f64) -> f64 {
    let [u, f, h] =
        [Joint::UpperArmL, Joint::ForearmL, Joint::HandL].map(|j| PERSON.fitted(j as usize, scale));
    norm(sub(f, u)) + norm(sub(h, f))
}
/// From the shoulder to the palm of a hand that holds something: easy, and as far as it goes, m.
pub(crate) const ARM: [f64; 2] = [0.605, 0.633];
const BACK: Vec3 = [0., 0., -1.];

struct Solver {
    scale: f64,
    joints: [Placed; JOINTS],
    body: Quat,
}
impl Solver {
    fn rest(&self, joint: Joint) -> Vec3 {
        PERSON.fitted(joint as usize, self.scale)
    }
    /// Hang a joint on its parent and turn it.
    fn hang(&mut self, joint: Joint, parent: Joint, turn: Quat) -> Vec3 {
        let p = self.joints[parent as usize];
        let way = sub(self.rest(joint), self.rest(parent));
        let at = add(p.at, rotate(p.turn, way));
        let turn = normalized(turn);
        self.joints[joint as usize] = Placed { at, turn };
        at
    }
    fn solve(mut self, s: &Shown) -> Pose {
        use Joint::*;
        let upright = 1. - s.water;
        let hold = &s.hold;
        let body = self.body;
        // Whoever lifts keeps the back in one line from the hips to the shoulders.
        let straight = s.heave[0].clamp(0., 1.) * upright;
        let loose = 1. - straight;
        // Lean as a turn about a level axis.
        let size = len(s.lean) * loose;
        let tilt = |share: f64| {
            if size < 1e-6 {
                return IDENTITY;
            }
            turn(
                [s.lean[1] * loose / size, 0., -s.lean[0] * loose / size],
                share * size.min(0.7) * upright,
            )
        };
        let head = heading(s.yaw);
        let across = [head[1], 0., -head[0]];
        // A part of the trunk by its share of the lean, its bow, its twist and its tip.
        let trunk = |share: f64, bow: f64, twist: f64, tip: f64| {
            let bow = turn(across, bow * loose + s.heave[1] * straight);
            let twist = compose(turn(Y, twist), turn(Z, tip));
            compose(compose(tilt(share), bow), compose(body, twist))
        };
        let crouch = s.crouch * upright;

        // Reaching low or swinging a tool bows the trunk, bends the knees and twists the chest.
        let r = s.reach;
        let [mut weight, mut low, mut aside, mut ahead] = [0_f64; 4];
        for (share, touch) in s.grasps {
            let w = share * share * (1. + 2. * (1. - share)) * upright;
            if w > 0. {
                let [x, y, z] = touch.at;
                weight += w;
                low = low.max(w * (r.low_start - y).max(0.));
                aside += w * (x * head[1] - z * head[0]);
                ahead = ahead.max(w * (x * head[0] + z * head[1] - 0.25).max(0.));
            }
        }
        let hand_bow = (r.bow_low * low + r.bow_ahead * ahead).min(r.bow_max);
        let hand_drop = (r.drop_gain * (low - r.drop_onset).max(0.)).min(r.drop_max);
        let hand_twist = if weight > 0. {
            (r.twist_gain * (aside / weight)).clamp(-r.twist_max, r.twist_max) * weight.min(1.)
        } else {
            0.
        };

        // Those of a swimmer roll with the arms, the chest more than the hips.
        let rolls = s.water * s.swim.roll();
        let [turns, tip, breast, lean, bow] = hold.trunk.map(|a| a * upright);
        let pelvis = trunk(
            0.55,
            0.25 * crouch + r.pelvis_bow * hand_bow,
            turns + 0.5 * rolls + r.pelvis_twist * hand_twist,
            tip,
        );
        let hips = scale(add(self.rest(ThighL), self.rest(ThighR)), 0.5);
        let mut at = rotate(pelvis, sub(self.rest(Pelvis), hips));
        at[1] += (s.scale - 1.) * (STAND - ANKLE) * upright - hand_drop * loose;
        self.joints[Pelvis as usize] = Placed { at, turn: pelvis };
        let spine = trunk(
            0.85,
            0.45 * crouch + r.spine_bow * hand_bow,
            0.75 * rolls + 0.5 * (turns + breast) + r.spine_twist * hand_twist,
            0.5 * (tip + lean),
        );
        self.hang(Spine, Pelvis, spine);
        let chest = trunk(
            1.,
            0.55 * crouch + bow + hand_bow,
            rolls + breast + hand_twist,
            lean,
        );
        self.hang(Chest, Spine, chest);
        // Eyes stay level and look where the person will go.
        let [aside, up] = hold.look;
        let gaze = compose(turn(Y, s.yaw + aside), turn(X, -up));
        // A swimmer looks ahead, as far as the neck lets them bend back.
        let back = (s.swim.tilt - 0.25 * s.swim.flat).clamp(-0.3, 1.15) * s.water;
        let free = compose(body, turn(X, -back));
        let to = |share: f64| slerp(chest, slerp(gaze, free, s.water), share);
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
        use Joint::*;
        let [thigh, shin, foot, toes] =
            [[ThighL, ShinL, FootL, ToesL], [ThighR, ShinR, FootR, ToesR]][i];
        let [t, k, a, b] = [thigh, shin, foot, toes].map(|j| self.rest(j));
        let hip = self.hang(thigh, Pelvis, pelvis);
        let long = [norm(sub(k, t)), norm(sub(a, k))];

        // Boot and ankle in the frame of a flat boot: the ball and the heel.
        let sole = s.soles[i];
        let toward = [sole.yaw.sin(), 0., sole.yaw.cos()];
        let level = compose(aim(Y, Z, sole.normal, toward), IDENTITY);
        let middle = [a[0], 0., a[2] + BEHIND];
        let place = |pitch: f64| {
            let pivot = if pitch > 0. { b[2] } else { a[2] - 0.060 };
            let pivot = [a[0], 0., pivot];
            let tip = turn(X, pitch);
            let ankle = add(pivot, rotate(tip, sub(a, pivot)));
            let ankle = add(sole.at, rotate(level, sub(ankle, middle)));
            (ankle, compose(level, tip))
        };
        let mut pitch = sole.pitch;
        let (mut ankle, mut turned) = place(pitch);
        let most = (long[0] + long[1]) * 0.998;
        // A leg too short for a flat sole tips it: onto the heel as it comes down, else the ball.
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
        let swim = s.swim.leg(i);
        let [across, up, ahead] = [X, Y, Z].map(|v| rotate(self.body, v));
        if s.water > 0. {
            ankle = midway(ankle, rotate(self.body, swim.at[2]), s.water);
            let [along, face] = [swim.along, scale(swim.face, -1.)].map(|v| rotate(self.body, v));
            turned = slerp(turned, aim(Y, Z, face, along), s.water);
        }
        // A knee is a hinge across the way that body and toes point, wherever the leg is.
        let out = scale(across, SIGN[i]);
        let front = add(
            add(ahead, scale(rotate(turned, Z), 0.6)),
            [0.12 * out[0], 0., 0.12 * out[2]],
        );
        let hinge = unit_or(cross(up, front), across);
        let pole = unit_or(cross(sub(ankle, hip), hinge), front);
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
        let bent = compose(turned, turn(X, -pitch.clamp(0., 1.1) * sole.toes));
        self.hang(toes, foot, bent);
    }

    fn arm(&mut self, s: &Shown, i: usize, chest: Quat) {
        use Joint::*;
        let [collar, upper, fore, hand] = [
            [ClavicleL, UpperArmL, ForearmL, HandL],
            [ClavicleR, UpperArmR, ForearmR, HandR],
        ][i];
        let sign = SIGN[i];
        let knuckle = Joint::finger(2, 0, i == 1);
        let [u, f, h, k] = [upper, fore, hand, knuckle].map(|j| self.rest(j));
        let long = [norm(sub(f, u)), norm(sub(h, f))];
        // Where the upper arm points in the chest's frame, and where the elbow leaves the forearm.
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
        // The three bones of an arm that goes from `at` to `end`, and how the hand lies.
        let goes = |at: Vec3, joint: Vec3, end: Vec3, pole: Vec3, along: Vec3, face: Vec3| {
            [
                aim(sub(f, u), BACK, sub(joint, at), pole),
                aim(sub(h, f), BACK, sub(end, joint), pole),
                aim(sub(k, h), scale(X, -sign), along, face),
            ]
        };
        // The shoulder itself goes up with an arm that is over it.
        let lifts = 0.4 * ((along[1] + 0.2) / 1.2).clamp(0., 1.);
        let lifts = turn(Z, sign * (lifts + s.water * s.swim.shrug(i)));
        self.hang(collar, Chest, compose(chest, lifts));
        let mut turns = [shoulder, elbow, elbow];
        let mut curl = s.hold.grips[i];
        if s.water > 0. {
            // The hands go where they push the water. Elbows point back at rest.
            let swim = s.swim.arm(i);
            let at = self.hang(upper, collar, shoulder);
            let world = |v: Vec3| rotate(self.body, v);
            let (joint, end) = bend(at, world(swim.at[2]), long, world(swim.pole));
            let pole = sub(joint, scale(add(at, end), 0.5));
            let pole = add(
                world(scale(swim.pole, 0.1)),
                scale(unit_or(pole, Z), norm(pole).min(1.) * 10.),
            );
            let wet = goes(at, joint, end, pole, world(swim.along), world(swim.face));
            turns = [0, 1, 2].map(|k| slerp(turns[k], wet[k], s.water));
            curl = curl.map(|c| mix(c, 0.05, s.water));
        }
        let (holds, touch) = s.grasps[i];
        let holds = smooth(holds) * (1. - s.water);
        if holds > 0. {
            let r = s.reach;
            // Protract the clavicle slightly when the hand stretches far ahead.
            let span = norm(sub(touch.at, self.hang(upper, collar, shoulder)));
            let stretch = ((span / (long[0] + long[1]) - r.collar_onset) / (1. - r.collar_onset))
                .clamp(0., 1.);
            if stretch > 0. {
                let protract = compose(chest, turn(Y, -sign * r.collar_max * stretch * holds));
                self.hang(collar, Chest, protract);
            }
            let at = self.hang(upper, collar, shoulder);
            let ([ox, oz], [hx, hz]) = (side(s.yaw, i), heading(s.yaw));
            // Fingers point along the handle, or ahead or up when unset.
            let ahead = [hx, 0., hz];
            let along = if norm(touch.along) > 0.5 {
                unit_or(touch.along, ahead)
            } else if dot(ahead, touch.palm).abs() > 0.7 {
                Y
            } else {
                ahead
            };
            // Elbows out and down.
            let pole = [0.5 * ox - 0.3 * hx, -0.8, 0.5 * oz - 0.3 * hz];
            let (joint, end) = bend(at, touch.wrist(r, along), long, pole);
            let there = goes(at, joint, end, pole, along, touch.palm);
            turns = [0, 1, 2].map(|k| slerp(turns[k], there[k], holds));
            let grip_curl = r.curl_open + r.curl_fist * touch.curl.clamp(0., 1.);
            curl = curl.map(|c| mix(c, grip_curl, holds));
        }
        self.hang(upper, collar, turns[0]);
        self.hang(fore, upper, turns[1]);
        self.hang(hand, fore, turns[2]);
        self.fingers(hand, i, turns[2], curl);
    }

    /// Bend each finger by so many radians in all, and the thumb by less.
    fn fingers(&mut self, hand: Joint, i: usize, palm: Quat, curl: [f64; FINGERS]) {
        // About the row of the knuckles, from the index to the little finger.
        let [first, last] = [1, 4].map(|finger| self.rest(Joint::finger(finger, 0, i == 1)));
        let row = scale(unit_or(sub(last, first), Z), SIGN[i]);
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
