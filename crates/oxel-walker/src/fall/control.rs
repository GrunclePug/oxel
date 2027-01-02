//! What to try: the muscles answer and the ground says how it goes. Somebody who lies still gets up
//! over hands and knees and one boot. Whoever is hit on the way is a loose body again.
use super::{
    N,
    dynamics::{Motion, Tree},
    free::{self, Pin, Press},
    motor::canonical,
    parent,
    segment::{self, Skeleton},
};
use crate::{
    Person,
    person::{SIGN, lasts, mix, nears, smooth},
    pose,
    skeleton::Joint::{self, *},
};
use glam::{DQuat as Rot, DVec3 as V};
use oxel_ground::Ground;
use std::f64::consts::FRAC_PI_2;

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub(super) enum Effort {
    #[default]
    Catch,
    Roll,
    Kneel,
    Plant,
    Stand,
    /// Out from under what lies on them.
    Free,
}

/// Nobody changes their mind sooner than this, s.
const SETTLES: f64 = 0.3;

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, Default, PartialEq)]
pub(super) struct Control {
    pub effort: Effort,
    pub shock: f64,
    pub yaw: f64,
    pub side: f64,
    pub support: [f64; N],
    /// For how long they have been trying this, and since when nothing has borne them, s.
    pub since: f64,
    pub air: f64,
    /// Share of their strength that is in what holds the hips. It takes a moment to build up.
    pub grasp: f64,
    /// What lies on them. They look again after a load.
    #[serde(skip)]
    pub pin: Option<Pin>,
    /// What bore them of late while they try to get free, m/s²: a weight that stays is no blow.
    #[serde(skip)]
    pub steady: f64,
    /// For how long something has been right over them, s.
    #[serde(skip)]
    pub under: f64,
    /// They could not get up from under it the usual way.
    #[serde(skip)]
    pub in_vain: bool,
}

pub(super) struct Goal {
    pub relative: [Rot; N],
    pub torques: [V; N],
    pub strength: f64,
    pub guide: Guide,
    /// What the limbs give to what lies on them.
    pub presses: Vec<Press>,
}

/// What holds the hips on their way up, N and N m, and where from the hips the ground takes it.
#[derive(Clone, Copy, Default)]
pub(super) struct Guide {
    pub force: V,
    pub torque: V,
    pub at: V,
    /// Share of it that the water takes and not the ground.
    pub water: f64,
}

fn flat(v: V) -> V {
    V::new(v.x, 0., v.z)
}
pub(super) fn pitch(angle: f64) -> Rot {
    Rot::from_rotation_x(angle)
}
fn yaw(angle: f64) -> Rot {
    Rot::from_rotation_y(angle)
}
fn tilt(angle: f64) -> Rot {
    Rot::from_rotation_z(angle)
}

/// Turn each joint of a chain by so much from the one before it.
pub(super) fn nod<const K: usize>(q: &mut [Rot; N], from: usize, angles: [f64; K]) {
    for (i, angle) in angles.into_iter().enumerate() {
        q[from + i] = q[from + i - 1] * pitch(angle);
    }
}
/// Turn a limb, whose links are two apart.
fn sweep(q: &mut [Rot; N], first: usize, by: Rot) {
    for i in [first, first + 2, first + 4] {
        q[i] = by * q[i];
    }
}
fn aim(rest: V, front: V, now: V, pole: V) -> Rot {
    let [rest, front, now, pole] = [rest, front, now, pole].map(|v| v.to_array());
    Rot::from_array(pose::aim(rest, front, now, pole))
}

/// A two-bone reach. The pole fixes which way the elbow or knee folds.
fn reach(to: V, rest: [V; 2], pole: V, front: V) -> [Rot; 2] {
    let long = rest.map(V::length);
    let (k, end) = pose::bend([0.; 3], to.to_array(), long, pole.to_array());
    let (k, end) = (V::from(k), V::from(end));
    let pole = pole + (k - 0.5 * end) * 4.;
    [0, 1].map(|i| aim(rest[i], front, [k, end - k][i], pole))
}

/// The body at the start of a step, and the ground below it.
pub(super) struct Field<'a> {
    pub p: &'a Person,
    ground: &'a dyn Ground,
    pub ahead: f64,
    pub scale: f64,
    pub body: &'a Skeleton,
    pub tree: &'a Tree,
    motion: &'a [Motion; N],
    /// Of the whole body, over what carries it.
    pub velocity: V,
    /// Of the hips over the ground.
    height: f64,
    /// How high the hips of somebody who stands up are to be: they go up with the back, not before
    /// it.
    hips: f64,
    /// Whether the water would let them stand here.
    firm: bool,
}

impl<'a> Field<'a> {
    pub fn new(
        p: &'a Person,
        ground: &'a dyn Ground,
        ahead: f64,
        body: &'a Skeleton,
        tree: &'a Tree,
        motion: &'a [Motion; N],
    ) -> Self {
        let scale = p.stature.scale();
        let how = &p.gets_up;
        let up = body.rotation(Chest as usize) * V::Y;
        let mut field = Self {
            p,
            ground,
            ahead,
            scale,
            body,
            tree,
            motion,
            velocity: tree.momentum(motion).v / tree.mass - V::from(p.carried),
            height: 0.,
            hips: mix(how.low, how.high, smooth(up.y / 0.85)) * scale,
            firm: p.finds_footing(ground, ahead, how.dares),
        };
        field.height = -field.floor(V::ZERO).0.y;
        field
    }
    fn offset(&self, i: usize) -> V {
        segment::offset(i, self.scale)
    }
    /// Surface point relative to the current pelvis, and normal.
    pub fn floor(&self, at: V) -> (V, V) {
        let root = V::from(self.p.hip);
        let q = root + at;
        let over = [q.x, root.y + 0.28 * self.scale, q.z];
        let (_, y, n) = self.p.below(self.ground, over, self.ahead);
        let n = V::from(n).normalize_or(V::Y);
        (V::new(at.x, y - root.y, at.z), n)
    }
    pub fn arm(&self, q: &mut [Rot; N], i: usize, to: V, pole: V, fingers: V, palm: V) {
        let [upper, fore, hand] = [UpperArmL, ForearmL, HandL].map(|j| j as usize + i);
        let rest = [fore, hand].map(|j| self.offset(j));
        [q[upper], q[fore]] = reach(to, rest, pole, -V::Z);
        let along = self.offset(Joint::finger(2, 0, i == 1) as usize);
        q[hand] = aim(along, -SIGN[i] * V::X, fingers, palm);
        // Turn the forearm about its own line so that a flat palm needs no help from the wrist.
        let axis = q[fore] * rest[1].normalize();
        let turn = |r: Rot| {
            let side = r * V::Z;
            side - axis * side.dot(axis)
        };
        let (from, to) = (turn(q[fore]), turn(q[hand]));
        if to.length_squared() > 1e-6 {
            let delta = axis.dot(from.cross(to)).atan2(from.dot(to));
            q[fore] = Rot::from_axis_angle(axis, delta.clamp(-1.26, 1.26)) * q[fore];
        }
    }
    pub fn leg(&self, q: &mut [Rot; N], i: usize, to: V, pole: V, boot: Rot) {
        let [thigh, shin, foot] = [ThighL, ShinL, FootL].map(|j| j as usize + i);
        let rest = [shin, foot].map(|j| self.offset(j));
        [q[thigh], q[shin]] = reach(to, rest, pole, V::Z);
        q[foot] = boot;
    }
}

impl Control {
    pub fn new(yaw: f64) -> Self {
        Self {
            yaw,
            side: 1.,
            ..Self::default()
        }
    }
    pub fn rises(&self) -> bool {
        matches!(self.effort, Effort::Kneel | Effort::Plant | Effort::Stand)
    }
    /// Another solver gives the whole tick's impulse at once. The force filter decays it.
    pub fn collision(&mut self, loads: [f64; N], change: f64, dt: f64) {
        for (f, j) in self.support.iter_mut().zip(loads) {
            *f += j / 0.033;
        }
        self.shock = (self.shock + (change - self.bearable() * dt).max(0.) / 8.).min(1.);
    }
    /// A harder push than this stuns them, m/s². What has lain on them for a while does not.
    fn bearable(&self) -> f64 {
        (1.5 * self.steady * f64::from(self.in_vain)).max(18.)
    }
    pub fn touch(&mut self, loads: [V; N], h: f64, mass: f64) {
        let mut pulse = 0.;
        for (s, v) in self.support.iter_mut().zip(loads) {
            *s += (v.y.max(0.) / h - *s) * nears(h, 0.033);
            pulse += v.length();
        }
        // What lies on them presses in jolts, one a tick. Its blows come by way of `collision`.
        let hit = if self.in_vain {
            self.steady += (pulse / (mass * h) - self.steady) * nears(h, 0.4);
            0.
        } else {
            self.steady = 0.;
            (pulse / mass - 18. * h).max(0.)
        };
        self.shock = (self.shock * (-h / 0.85).exp() + hit / 8.).min(1.);
    }

    /// Whether a saved one makes sense.
    pub fn holds(&self) -> bool {
        self.since >= 0.
            && self.air >= 0.
            && [self.since, self.air].into_iter().all(f64::is_finite)
            && (0. ..=1.).contains(&self.grasp)
    }

    /// What to try for the next `h` seconds. Water gives them the force `lift`, N.
    pub fn choose(&mut self, mut field: Field, h: f64, lift: f64) -> Goal {
        let (p, body, tree) = (field.p, field.body, field.tree);
        let (motion, velocity, height) = (field.motion, field.velocity, field.height);
        let (scale, firm) = (field.scale, field.firm);
        let how = &p.gets_up;
        let chest = body.rotation(Chest as usize);
        let up = chest * V::Y;
        // Water bears them too. There is nothing to roll over on, they get their feet down.
        let deep = p.wet.depth > 0.30;
        let bears = deep && p.wet.top > p.hip[1] - 0.38 * scale;
        let awash = !p.floating
            && if firm {
                bears && velocity.length() < 2.1
            } else {
                // Shallow water that fells them holds them down as well.
                bears || height < (how.crouches + 0.2) * scale
            };
        if awash && !firm {
            field.hips = field.hips.min(how.crouches * scale);
        }
        let pelvis = body.rotation(Pelvis as usize);
        let front = chest * V::Z;
        let back = (pelvis * V::Z).y;
        let side = chest * V::X;
        let foot = [FootL as usize, FootR as usize].map(|i| tree.link[i].joint);
        let weight = tree.mass * p.gravity.max(0.1);
        let feet = (self.support[FootL as usize] + self.support[FootR as usize]) / weight;
        let load = self.support.iter().sum::<f64>() / weight;
        let slow = velocity.length() < 1.55 && motion[2].w.length() < 4.5;
        let began = self.effort;
        self.since += h;
        self.air = if load > 0.03 { 0. } else { self.air + h };
        let low = height < 0.34 * scale;
        let forward = flat(up).normalize_or(flat(front).normalize_or(yaw(self.yaw) * V::Z));
        // Recover around whichever shoulder is lower, until both hands bear.
        if self.effort == Effort::Catch && slow && load > 0.22 && self.shock < 0.62 {
            self.side = if side.y < -0.05 { -1. } else { 1. };
            let boots = feet > 0.3_f64.min(0.5 * load);
            self.effort = if up.y > 0.56 && height > 0.54 * scale && boots && firm {
                Effort::Stand
            } else if front.y > -0.44 || back > -0.10 {
                Effort::Roll
            } else {
                Effort::Kneel
            };
        }
        let prone = front.y < -0.49 && back < -0.20 && up.y > -0.45;
        if self.effort == Effort::Roll && (prone || self.since > how.rolls && front.y < 0.) {
            self.effort = Effort::Kneel;
        }
        if self.effort == Effort::Roll && self.since > how.rolls {
            if motion[0].w.dot(pelvis * V::Y).abs() < 0.5 {
                // A wall or a slope is in the way. Over the other shoulder.
                self.side = -self.side;
                self.since = SETTLES;
            }
        } else if self.effort == Effort::Roll && self.since < SETTLES && side.y.abs() > 0.3 {
            // What was left of the fall may have turned them onto the other shoulder.
            self.side = side.y.signum();
        }
        if !self.rises() || self.effort == Effort::Kneel {
            let f = if up.y > 0.7 {
                flat(front).normalize_or(forward)
            } else {
                forward
            };
            self.yaw = f.x.atan2(f.z);
        }
        if awash && !firm {
            // Whoever fords a strong current faces it: it rolls over those who stand across it.
            let [x, z] = [0, 1].map(|k| p.wet.flow[k] - p.carried[2 * k]);
            self.yaw = (-x).atan2(-z);
        }
        let facing = yaw(self.yaw);
        let f = facing * V::Z;
        let advanced = foot.map(|v| v.dot(f));
        let settled = began == self.effort && self.since > SETTLES;
        if settled && self.effort == Effort::Kneel {
            let four = height > 0.42 * scale && up.y > -0.55 && front.y < -0.52;
            if firm && (four || self.since > how.kneels && height > 0.3 * scale) {
                self.effort = Effort::Plant;
            }
        } else if settled && self.effort == Effort::Plant {
            let through = advanced.into_iter().all(|z| z > -0.235 * scale);
            if through || self.since > how.plants {
                self.effort = Effort::Stand;
            }
        }
        if settled && self.rises() && (front.y > 0.16 && up.y < 0.45 || low && front.y > -0.30) {
            self.effort = Effort::Roll;
        }
        if settled && self.effort == Effort::Stand && (height < 0.33 * scale || !firm) {
            self.effort = Effort::Kneel;
        }
        let fast = velocity.length() > 3.3 || motion[2].w.length() > 8.;
        if self.air > 0.25 || fast || self.shock > 0.8 {
            self.effort = Effort::Catch;
        }
        // Whoever lies under something has to get out before anything else.
        let stands = matches!(self.effort, Effort::Plant | Effort::Stand);
        let bent = stands
            && (up.y < 0.45 && self.since > p.gets_free.bends
                || up.y < 0.75 && self.since > p.gets_free.leans);
        let lies = !stands || bent;
        self.under = lasts(self.under, !stands && free::under(&field), h);
        if self.pin.is_some_and(|pin| pin.since > p.gets_free.works) {
            // That leads nowhere either. What lies on them may lie better now.
            (self.pin, self.under) = (None, 0.);
        }
        self.in_vain = self.pin.is_some() || bent || self.under > p.gets_free.waits;
        let works = lies && self.in_vain && slow && !awash && load > 0.1 && self.shock < 0.8;
        let pin = works.then(|| free::look(&field, self.pin, bent, h));
        self.pin = pin.flatten();
        if self.pin.is_some() {
            self.effort = Effort::Free;
        } else if self.effort == Effort::Free {
            self.effort = Effort::Catch;
        }
        let wades = awash && self.shock < 0.72;
        if wades {
            self.effort = Effort::Stand;
        }
        if self.effort != began {
            self.since = 0.;
        }
        let strength = (0.60 + 0.40 * p.stamina()) * (1. - 0.78 * self.shock);
        let presses = match &self.pin {
            Some(pin) if !wades => free::presses(&field, pin, strength),
            _ => vec![],
        };
        let mut q = [pelvis; N];
        if wades {
            self.wade(&field, &mut q);
        } else {
            match self.effort {
                Effort::Catch => self.protect(&field, &mut q),
                Effort::Roll => self.roll(&mut q, pelvis),
                Effort::Free => {
                    let leg = self.pin.map_or(0, |pin| free::draws(p, &pin));
                    free::pose(&field, &mut q, &presses, leg);
                }
                Effort::Kneel => self.kneel(&field, &mut q),
                Effort::Plant | Effort::Stand => self.push_up(&field, &mut q, advanced),
            }
        }
        if self.effort == Effort::Stand {
            // Not before the trunk is nearly up, or the knees straighten under a level back.
            let ready = smooth((height / scale - 0.71) / 0.19) * smooth((up.y - 0.5) / 0.4);
            self.stance(&field, &mut q, ready);
        }
        if !awash && matches!(self.effort, Effort::Plant | Effort::Stand) {
            // The boots go where they should, also while the hips still lean.
            let fit = q[0] * pelvis.inverse();
            for turn in &mut q[ThighL as usize..] {
                *turn = fit * *turn;
            }
        }
        let relative = std::array::from_fn(|i| q[parent(i)].inverse() * q[i]);
        let torques = if self.rises() {
            self.support_torques(&field)
        } else {
            [V::ZERO; N]
        };
        let holds = self.effort != Effort::Catch && (awash || load > 0.);
        let way = if holds { h / how.grasps } else { -h / 0.1 };
        self.grasp = (self.grasp + way).clamp(0., 1.);
        let guide = if let Some(pin) = self.pin.filter(|_| !wades) {
            free::drag(&field, &self.support, &pin, strength)
        } else if holds {
            let lift = (awash && deep).then_some(lift);
            self.guide(&field, [pelvis, q[0]], strength, lift)
        } else {
            Guide::default()
        };
        Goal {
            relative,
            torques,
            strength,
            guide,
            presses,
        }
    }

    /// To their left and ahead, and the turn there.
    fn faces(&self) -> (V, V, Rot) {
        let facing = yaw(self.yaw);
        (facing * V::X, facing * V::Z, facing)
    }
    /// Afloat, the heavier legs sink and reach for the bed, the arms spread and the chin stays up.
    fn wade(&self, field: &Field, q: &mut [Rot; N]) {
        let (body, tree, scale) = (field.body, field.tree, field.scale);
        let (across, f, facing) = self.faces();
        let up = body.rotation(Chest as usize) * V::Y;
        let hips = body.rotation(0);
        let rising = smooth((up.y - 0.25) / 0.60);
        q[0] = facing;
        q[1] = hips.slerp(facing * pitch(0.14), 0.52);
        q[2] = facing * pitch(0.26);
        nod(q, 3, [-0.18, -0.09]);
        for (i, s) in SIGN.into_iter().enumerate() {
            let thigh = ThighL as usize + i;
            let hip = tree.link[thigh].joint;
            let point = s * across * 0.14 * scale - f * (0.08 * scale);
            let (floor, n) = field.floor(point);
            let below = floor + n * 0.096 - hip;
            let deep = if field.firm {
                below.y.min(-(0.68 + 0.18 * rising) * scale)
            } else {
                below.y
            };
            let reach = flat(below).clamp_length_max(0.35 * scale) + V::Y * deep;
            let boot = Rot::from_rotation_arc(V::Y, n) * facing;
            field.leg(q, i, reach, f + s * 0.17 * across, boot);
            // The rib cage may have floated up before the legs sink.
            let fit = (facing * hips.inverse()).slerp(Rot::IDENTITY, rising * 0.8);
            sweep(q, thigh, fit);
            let collar = ClavicleL as usize + i;
            let upper = UpperArmL as usize + i;
            q[collar] = q[2] * tilt(0.14 * s);
            let at = tree.link[upper].joint;
            let spread = (across * s * 0.30 + f * 0.07 - V::Y * 0.38) * scale;
            let (bed, normal) = field.floor(at + flat(spread) * 0.4);
            let to = if at.y - bed.y < 0.70 * scale {
                bed - normal * (0.035 * scale) - at
            } else {
                spread
            };
            field.arm(q, i, to, s * across - f, f, -normal);
            let align = q[collar] * body.rotation(collar).inverse();
            sweep(q, upper, align);
        }
    }
    /// Hold an open hand towards the ground within reach, as the turning chest sees it. Falling
    /// backwards, protect the face, tuck the chin and bring the knees in.
    fn protect(&self, field: &Field, q: &mut [Rot; N]) {
        let (body, tree) = (field.body, field.tree);
        let (motion, velocity) = (field.motion, field.velocity);
        let pelvis = q[0];
        let chest = body.rotation(Chest as usize);
        let base = tree.link[Chest as usize].joint;
        let drop = (base.y - field.floor(base).0.y).max(0.);
        let v = motion[Chest as usize].v.y;
        let g = field.p.gravity.max(0.1);
        let time = (v + (v * v + 2. * g * drop).sqrt()) / g;
        let prediction = Rot::from_scaled_axis(motion[2].w * time.clamp(0., 0.14)) * chest;
        let down = prediction.inverse() * -V::Y;
        let front = down.z > 0.05;
        let risk = smooth((0.65 - time) / 0.45);
        let [back, neck, head] = if front {
            [0., -0.19, -0.15]
        } else {
            [0.32, 0.38, 0.31]
        };
        nod(q, 1, [0.09 + 0.18 * risk, back, neck, head]);
        let thorax = q[2];
        for (i, s) in SIGN.into_iter().enumerate() {
            let shoulder = UpperArmL as usize + i;
            let near = down.x * s > 0.43;
            q[ClavicleL as usize + i] = q[2] * tilt(0.18 * s);
            let at = tree.link[shoulder].joint;
            let (target, pole, palm) = if front || near {
                let delta = flat(velocity).clamp_length_max(3.) * 0.08;
                let (_, n) = field.floor(at + delta);
                let toward = prediction.inverse() * -n;
                let target = (toward + V::new(s * 0.20, 0.20, 0.62)).normalize() * 0.55;
                (target, V::new(s * 0.67, -0.75, -0.49), toward)
            } else {
                let head = V::new(-s * 0.038, 0.18, 0.17);
                (head, V::new(s * 0.5, -1., 0.55), -s * V::X)
            };
            let [to, pole, up, palm] = [target * field.scale, pole, V::Y, palm].map(|v| thorax * v);
            field.arm(q, i, to, pole, up, palm);
            let (bend, by) = if front { (0.31, 0.17) } else { (0.85, -0.27) };
            let bend = bend + by * s;
            let high = ThighL as usize + i;
            q[high] = pelvis * pitch(-bend) * tilt(0.13 * s);
            q[high + 2] = q[high] * pitch(0.39 + bend * 0.66);
            q[high + 4] = q[high + 2] * pitch(0.06);
        }
    }

    /// Draw the upper knee to the opposite shoulder, then reach across with the other arm.
    fn roll(&self, q: &mut [Rot; N], root: Rot) {
        let side = self.side;
        // Straighten the trunk as the arm below clears the load.
        let curl = yaw(-0.22 * side) * pitch(-0.02) * tilt(-0.303 * side);
        q[1] = root * curl;
        q[2] = q[1] * curl;
        nod(q, 3, [0.31, 0.24]);
        let progress = ((root * V::X).y * side).atan2((root * V::Z).y);
        let across = smooth((progress - 0.247) / 0.27);
        for (i, s) in SIGN.into_iter().enumerate() {
            let high = side * s > 0.;
            let collar = ClavicleL as usize + i;
            let upper = UpperArmL as usize + i;
            let thigh = ThighL as usize + i;
            q[collar] = q[2] * yaw(-0.28 * s);
            q[upper] = q[collar]
                * if high {
                    let lifted = pitch(-2.612) * tilt(0.755 * s);
                    lifted.slerp(pitch(-1.46) * tilt(-0.55 * s), across)
                } else {
                    pitch(-2.16) * tilt(-0.336 * s)
                };
            q[upper + 2] = q[upper] * pitch(if high { -0.43 } else { -0.595 });
            q[upper + 4] = q[upper + 2];
            q[thigh] = root
                * if high {
                    yaw(-0.56 * s) * pitch(-2.02) * tilt(0.271 * s)
                } else {
                    pitch(-0.171) * tilt(0.02 * s)
                };
            q[thigh + 2] = q[thigh] * pitch(if high { 1.839 } else { 1.435 });
            q[thigh + 4] = q[thigh + 2] * pitch(0.09);
        }
    }

    /// Press through the floor within reach, and advance the knees as the hips rise.
    fn kneel(&self, field: &Field, q: &mut [Rot; N]) {
        let (body, tree, scale) = (field.body, field.tree, field.scale);
        let (across, f, facing) = self.faces();
        let pelvis = body.rotation(0);
        q[0] = facing * pitch(1.21);
        nod(q, 1, [0.050, 0.050, -0.29, -0.26]);
        for (i, s) in SIGN.into_iter().enumerate() {
            let thigh = ThighL as usize + i;
            let knee = ShinL as usize + i;
            let ankle = FootL as usize + i;
            let socket = tree.link[thigh].joint;
            let below = field.floor(tree.link[knee].joint).0;
            let length = field.offset(knee).length();
            let drop = (socket.y - below.y - 0.078 * scale + 0.155 * scale).clamp(0., length);
            let bend = (drop / length).acos();
            let thigh_goal = facing * pitch(bend) * tilt(s * 0.13);
            let boot = field.floor(tree.link[ankle].joint).0;
            let high = (boot.y - below.y + 0.102 * scale) / (0.436 * scale);
            let shin_goal = facing * pitch(FRAC_PI_2 + high.clamp(-0.6, 0.6).asin());
            let hips = q[0] * pelvis.inverse();
            q[thigh] = hips * thigh_goal;
            q[knee] = hips * shin_goal;
            q[ankle] = q[knee] * pitch(-0.10);

            let collar = ClavicleL as usize + i;
            let upper = UpperArmL as usize + i;
            let shoulder = tree.link[upper].joint;
            let spread = across * (s * 0.285 * scale) + f * (shoulder.dot(f) + 0.08 * scale);
            let (place, n) = field.floor(spread);
            let wrist = place + n * (0.056 - 0.132) * scale;
            q[collar] = q[2] * tilt(s * 0.090);
            let pole = across * (s * 0.72) - f * 0.85;
            field.arm(q, i, wrist - shoulder, pole, f, -n);
            // The joint limits hold for the collar as it is. The chest may still be well above.
            sweep(q, upper, q[collar] * body.rotation(collar).inverse());
        }
    }

    /// From a knee and both hands bring the other boot through, and centre the body before rising.
    fn push_up(&self, field: &Field, q: &mut [Rot; N], advanced: [f64; 2]) {
        let (tree, scale) = (field.tree, field.scale);
        let (velocity, height) = (field.velocity, field.height);
        let (across, f, facing) = self.faces();
        let stand = self.effort == Effort::Stand;
        let first = usize::from(self.side < 0.);
        let high = smooth((height / scale - 0.46) / 0.42);
        let foot = [FootL as usize, FootR as usize].map(|j| tree.link[j].joint);
        let soles = 0.5 * (foot[0] + foot[1]) + 0.074 * f;
        let balance = flat(tree.center + velocity * 0.20 - soles).clamp_length_max(0.25);
        let (lean, reach, lift, shift) = if stand {
            (
                (0.63 * (1. - high) - 1.1 * balance.dot(f)).clamp(-0.15, 0.92),
                0.17 * (1. - high),
                (height + 0.11 * scale).max(0.52 * scale).min(field.hips),
                0.55 * balance,
            )
        } else {
            (1.12, 0.15, 0.44 * scale, -0.005 * self.side * across)
        };
        q[0] = facing * pitch(lean);
        let (spine, neck) = (0.5 * reach, 1. - high);
        nod(q, 1, [spine, spine, -0.29 * neck, -0.26 * neck]);
        let base_height = field.floor(V::ZERO).0.y + lift;
        for (i, s) in SIGN.into_iter().enumerate() {
            let collar = ClavicleL as usize + i;
            let upper = UpperArmL as usize + i;
            let thigh = ThighL as usize + i;
            let hip = q[0] * field.offset(thigh);
            if stand || i == first || advanced[first] > -0.32 * scale {
                let stance = (0.175 - 0.07 * high) * scale;
                let (back, tip) = if stand {
                    (-0.074 - 0.07 * (1. - high), (0.80 * (1. - high)).min(0.75))
                } else {
                    (0.18, 0.96)
                };
                let landing = across * (s * stance) + f * (back * scale) + shift;
                let (floor, normal) = field.floor(landing);
                let boot = Rot::from_rotation_arc(V::Y, normal) * facing * pitch(tip);
                let toe = boot * V::new(0., -0.051, 0.148) - normal * 0.048;
                let ankle = floor + V::Y * (-base_height - toe.y);
                let pole = f + across * (s * (0.11 + 0.45 * (1. - high)));
                field.leg(q, i, ankle - hip, pole, boot);
            } else {
                // Lower leg points back with its toe under it, each on its own ground.
                let knee = (s * 0.164 * across + 0.095 * f) * scale;
                let ground = field.floor(knee).0;
                let high = thigh + 2;
                let leg = ground + V::Y * (0.072 * scale - base_height) - hip;
                q[thigh] = aim(field.offset(high), V::Z, leg, f);
                let back = field.floor(knee - 0.43 * f * scale).0;
                let ankle = back + V::Y * (0.19 * scale);
                let shin = ankle - ground - 0.072 * scale * V::Y;
                q[high] = aim(field.offset(high + 2), V::Z, shin, -V::Y);
                q[high + 2] = q[high] * pitch(-0.10);
            }
            q[collar] = q[2] * tilt(s * 0.04);
            if !stand {
                let links = [(0, 1), (1, 2), (2, collar), (collar, upper)];
                let links = links.map(|(on, i)| q[on] * field.offset(i));
                let shoulder = links.iter().sum::<V>();
                let place = flat(shoulder) + scale * (s * 0.095 * across + 0.02 * f);
                let (ground, n) = field.floor(place);
                let wrist = ground + V::Y * (0.056 * scale - base_height);
                field.arm(q, i, wrist - shoulder, s * 0.66 * across - 0.8 * f, f, -n);
            } else {
                let reach = (0.91 * (1. - high) + 0.64 * balance.dot(f)).clamp(0., 1.1);
                q[upper] = q[collar] * pitch(-reach) * tilt(s * (0.10 + 0.32 * (1. - high)));
                q[upper + 2] = q[upper] * pitch(-0.23);
                q[upper + 4] = q[upper + 2];
            }
        }
    }

    /// Hands, knees and boots bear together, so the reaction passes between them or turns them
    /// less.
    fn guide(
        &self,
        field: &Field,
        [pelvis, wish]: [Rot; 2],
        strength: f64,
        lift: Option<f64>,
    ) -> Guide {
        let (p, scale, tree) = (field.p, field.scale, field.tree);
        let (motion, velocity, height) = (field.motion, field.velocity, field.height);
        let how = &p.gets_up;
        let weight = tree.mass * p.gravity.max(0.1);
        let spin = motion[0].w;
        let bears = self.support.iter().sum::<f64>().max(1.);
        let over = (0..N).map(|i| tree.link[i].joint * self.support[i]);
        let over = over.sum::<V>() / bears;
        // In water that carries nearly all of them, little is left to press with.
        let left = (weight - lift.unwrap_or(0.)).max(0.);
        let swims = f64::from(lift.is_some()) * (1. - smooth(bears / (0.2 * weight)));
        let stands = self.effort == Effort::Stand;
        let (force, torque) = if self.effort == Effort::Roll {
            // About the long axis, front down, over the shoulder that is lower.
            let long = pelvis * V::Y;
            let level = long.cross(flat(long).normalize_or(V::Z)) * 3.;
            let ask = -self.side * how.over * long + level;
            let force = V::Y * 0.4 * weight - flat(velocity) * tree.mass * 6.;
            // Whoever does not get over at once pushes harder.
            (force, (ask - spin) * (38. + 60. * self.since))
        } else {
            // How high the hips are to be: on all fours, with a boot below, or on both.
            let up = match self.effort {
                Effort::Kneel => 0.50 * scale,
                Effort::Plant => 0.56 * scale,
                // Water that holds them up is no reason to go under.
                _ if lift.is_some() && field.firm => field.hips.max(height.min(how.high * scale)),
                _ => field.hips,
            };
            let fast = if stands { how.stands } else { how.climbs };
            let rise = ((up - height) * 5.).clamp(-0.4, fast);
            let middle = if stands {
                0.5 * (tree.link[FootL as usize].joint + tree.link[FootR as usize].joint)
            } else {
                over
            };
            let mut away = (flat(middle - tree.center) * 2.4).clamp_length_max(0.6);
            if stands && !field.firm {
                // Out of a current the way that the player wants, once the neck is at the surface.
                let way = V::new(p.wish[0], 0., p.wish[1]);
                let neck = p.hip[1] + tree.link[Head as usize].joint.y - p.wet.top;
                let share = smooth(neck / (0.1 * scale) + 1.5) * (way.length() / 0.2).min(1.);
                let [x, z] = [0, 1].map(|k| p.wet.flow[k] - p.carried[2 * k]);
                let along = V::new(x, 0., z).normalize_or_zero();
                let to = way.normalize_or_zero();
                // The boots come after, so what pulls back over them would hold them here.
                away -= share * to * away.dot(to).min(0.);
                away += share * along * velocity.dot(along).max(0.);
                away += share * way.clamp_length_max(how.creeps);
            }
            let force = V::new(
                (away.x - velocity.x) * 6. * tree.mass,
                how.eases * left + (rise - velocity.y) * 12. * tree.mass,
                (away.z - velocity.z) * 6. * tree.mass,
            );
            let error = canonical(wish * pelvis.inverse());
            let turn = error.to_scaled_axis().clamp_length_max(0.6);
            (force, turn * 420. - spin * 75.)
        };
        let most = strength * smooth(self.grasp);
        // Hardly anything presses on the ground: they are about to lift off it.
        let light = lift.is_none() && bears < 0.1 * weight;
        let lifts = if light { 0.85_f64 } else { f64::MAX }.min(how.lifts);
        let mix = |ground: f64, water: f64| (ground + (water - ground) * swims) * most;
        let down = mix(0., how.paddles);
        let most_up = mix(lifts, how.paddles) * weight;
        let press = force.y.clamp(-down * weight, most_up);
        // Hands, knees and boots slip on what they do not press on.
        let holds = (how.shoves * press.max(0.)).max(how.paddles * swims * weight);
        let force = flat(force).clamp_length_max(holds) + V::Y * press;
        let torque = torque.clamp_length_max(mix(how.turns, how.sculls));
        if swims > 0.99 {
            // Arms and hands push it off around them.
            return Guide {
                force,
                torque,
                at: tree.center,
                water: 1.,
            };
        }
        if force.y < 0.05 * weight && lift.is_none() || force.y < 1. {
            return Guide::default();
        }
        // The same force through another place between what bears turns the hips.
        let below = field.floor(over).0;
        let foot = |force: V, torque: V| {
            let line = force.cross(torque) / force.length_squared();
            line + force * ((below.y - line.y) / force.y)
        };
        let straight = foot(force, V::ZERO);
        let moved = foot(force, torque) - straight;
        let share = (0.45 * scale / moved.length().max(1e-6)).min(1.);
        Guide {
            force,
            torque: torque * share,
            at: straight + moved * share,
            water: swims,
        }
    }

    /// Aim for the stance of a walker where the boots landed, so that nothing jumps at the end.
    fn stance(&self, field: &Field, q: &mut [Rot; N], high: f64) {
        if high <= 0. {
            return;
        }
        let p = field.p;
        let mut ready = p.shown();
        ready.yaw = self.yaw;
        let floor = field.floor(V::ZERO).0.y;
        for (i, sole) in ready.soles.iter_mut().enumerate() {
            let mut at = V::from(p.feet[i].at) - V::from(p.hip);
            let (mut target, mut n) = field.floor(at);
            if at.y - target.y > 0.05 {
                // One that hangs in the water has yet to come down below its hip.
                at = yaw(self.yaw) * V::X * (0.11 * field.scale * SIGN[i]);
                (target, n) = field.floor(at);
            }
            sole.at = (target - V::Y * (floor + crate::person::STAND)).to_array();
            sole.yaw = self.yaw;
            sole.normal = n.to_array();
            sole.pitch = 0.;
            sole.toes = 1.;
        }
        let wish = ready.pose();
        for (goal, joint) in q.iter_mut().zip(wish.joints) {
            *goal = goal.slerp(Rot::from_array(joint.turn), high);
        }
    }

    /// Static moments of weight and intended support, propagated up along the bearing limbs.
    fn support_torques(&self, field: &Field) -> [V; N] {
        let (tree, gravity) = (field.tree, field.p.gravity);
        let mut torque = [V::ZERO; N];
        let total = self.support.iter().sum::<f64>();
        if total < 1. {
            return torque;
        }
        let at = |i: usize| {
            let link = tree.link[i];
            if (FootL as usize..=FootR as usize).contains(&i) {
                link.joint + yaw(self.yaw) * V::new(0., -0.099, 0.074)
            } else if i == ShinL as usize || i == ShinR as usize {
                link.joint - 0.078 * V::Y
            } else {
                link.center
            }
        };
        let center = (0..N).map(|i| self.support[i] * at(i)).sum::<V>() / total;
        let correction =
            (flat(center - tree.center) * 11. - flat(field.velocity) * 3.3).clamp_length_max(2.8);
        let acceleration = V::Y * gravity + correction;
        let share = 0.83 * (total / (tree.mass * gravity.max(0.1))).min(1.);
        let mut forces = [V::ZERO; N];
        for i in (1..N).rev() {
            let link = tree.link[i];
            let support = share * tree.mass * (self.support[i] / total) * acceleration;
            let weight = share * link.mass * acceleration;
            forces[i] += weight - support;
            torque[i] +=
                (link.center - link.joint).cross(weight) - (at(i) - link.joint).cross(support);
            let parent = parent(i);
            forces[parent] += forces[i];
            torque[parent] += torque[i] + (link.joint - tree.link[parent].joint).cross(forces[i]);
        }
        torque
    }
}
