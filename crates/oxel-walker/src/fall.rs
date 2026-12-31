//! Losing one's footing. The body is a free tree of rigid segments.
//! A reflex asks for joint angles, the muscles supply bounded torques,
//! and only contact, gravity, air and water can change its momentum.
mod contact;
mod control;
mod dynamics;
mod motor;
mod segment;
mod transfer;

use crate::{
    footing::Bed,
    person::*,
    skeleton::{
        Joint::{self, *},
        PARENTS, Pose,
    },
    swim::Swim,
    water,
};
use contact::Contacts;
use control::{Control, Effort};
use dynamics::{Factor, Motion, Tree};
use glam::{DQuat as Rot, DVec3 as V};
use motor::Motor;
use oxel_ground::Ground;
use oxel_systems::{
    Body,
    math::*,
    pieces::{Pieces, Shape},
};
use segment::Skeleton;
use std::f64::consts::{PI, TAU};

pub(crate) use contact::{Print, press};
pub(crate) use segment::Bones;

const N: usize = crate::skeleton::MAJOR_JOINTS;
const JOINT: [Joint; N] = [
    Pelvis, Spine, Chest, Neck, Head, ClavicleL, ClavicleR, UpperArmL, UpperArmR, ForearmL,
    ForearmR, HandL, HandR, ThighL, ThighR, ShinL, ShinR, FootL, FootR,
];

fn parent(i: usize) -> usize {
    PARENTS[i].unwrap_or(Pelvis) as usize
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub(crate) struct Fall {
    body: Skeleton,
    control: Control,
    support: Option<Box<transfer::Support>>,
}

impl Fall {
    pub fn free(turn: Quat, spin: Vec3, yaw: f64) -> Self {
        Self {
            body: Skeleton::upright(Rot::from_array(turn), V::from(spin)),
            control: Control::new(yaw),
            support: None,
        }
    }
    pub fn from_pose(pose: &Pose, spin: Vec3, yaw: f64) -> Self {
        Self {
            body: Skeleton::from_pose(pose, V::from(spin)),
            control: Control::new(yaw),
            support: None,
        }
    }
    pub fn bones(&self) -> Bones {
        self.body.bones()
    }
    pub fn rises(&self) -> bool {
        self.control.rises()
    }
    pub fn offset(&self) -> [f64; 3] {
        self.support.as_ref().map_or([0.; 3], |s| s.offset)
    }
    pub fn supported(&self) -> bool {
        self.support.is_some()
    }
    pub fn valid(&self) -> bool {
        self.body.valid()
            && self.support.as_ref().is_none_or(|s| s.valid())
            && self.control.yaw.is_finite()
            && self.control.side.abs() == 1.
            && (0. ..=1.).contains(&self.control.shock)
            && self
                .control
                .support
                .iter()
                .all(|f| f.is_finite() && *f >= 0.)
    }
}

/// Preserve the original optional field in WALK rows. FALL version 4
/// carries the actual body alongside it. Older files only recorded a
/// single turn and spin, and possibly a planned destination.
pub(crate) mod old {
    use super::*;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    #[derive(Deserialize, Serialize)]
    struct Previous {
        turn: Quat,
        spin: Vec3,
        time: f64,
        calm: f64,
        floor: f64,
        rise: Option<(f64, f64, Vec3, Quat, Vec3, f64)>,
    }
    pub fn serialize<S: Serializer>(v: &Option<Box<Fall>>, s: S) -> Result<S::Ok, S::Error> {
        v.as_ref()
            .map(|f| Previous {
                turn: f.body.turn[0],
                spin: f.body.spin[0],
                time: 0.,
                calm: 0.,
                floor: 0.,
                rise: None,
            })
            .serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Box<Fall>>, D::Error> {
        Ok(Option::<Previous>::deserialize(d)?.map(|old| {
            let [x, _, z] = rotate(old.turn, Z);
            Box::new(Fall::free(old.turn, old.spin, x.atan2(z)))
        }))
    }
}
/// Radii of gyration about the axes to the left, up and ahead, m. An adult upright has
/// 13, 1.3 and 14 kg m² with 80 kg (Santschi, DuBois and Omoto 1963, on 66 men).
const GYRATION: [f64; 3] = [0.40, 0.13, 0.42];
/// Projected area, 1.78 m by the breadth of a body with its arms, m².
const LYING: f64 = 0.7;
/// Room that somebody needs to stand: how far to each side, and from the knee to the hat.
const ROOM: f64 = 0.24;
const TALL: [f64; 2] = [0.5, 1.75];

/// One sample of the walking IK. A runner who loses their footing
/// keeps the swings of the arms and legs at the change of support.
#[derive(Clone)]
pub(crate) struct Stride {
    turn: [Quat; N],
    pub elapsed: f64,
}

impl Person {
    /// Moments of inertia of the whole body about its own axes to the left, up and ahead.
    pub fn inertia(&self) -> Vec3 {
        let base = self.build.mass + self.build.load;
        let extra = if self.coat_inertia == [0.; 3] {
            GYRATION.map(|r| self.coat_kg * r * r)
        } else {
            self.coat_inertia
        };
        std::array::from_fn(|i| base * GYRATION[i] * GYRATION[i] + extra[i].max(0.))
    }
    /// The turn of the whole body of somebody who swims.
    pub fn floats(&self) -> Option<Quat> {
        self.swims().then(|| self.swim.body(self.yaw))
    }
    /// A second body sees the same segments that can press the soil.
    /// The world's 6-by-6 mobility is for the whole person about the
    /// current centre of mass. An arriving impulse acts there too.
    pub(crate) fn falling_solid(&self) -> Option<(Body, Pieces)> {
        let fall = self.fall.as_ref()?;
        let tree = fall.body.tree(self);
        let motion = tree.motion(self.velocity.into(), &fall.body.spin);
        let moment = tree.momentum(&motion);
        let center = tree.center + V::from(fall.offset());
        let linear = if fall.supported() {
            V::from(self.velocity)
        } else {
            moment.v / tree.mass
        };
        let inverse = tree.inertia.inverse();
        let spin = inverse * moment.w;
        let parts = contact::parts(&tree, &fall.body, self.stature.scale());
        let mut mobility = [[0.; 6]; 6];
        for i in 0..3 {
            mobility[i][i] = 1. / self.mass();
            mobility[i + 3][3..].copy_from_slice(&inverse.row(i).to_array());
        }
        let body = Body {
            at: self.hips().translated(center.to_array()),
            turn: [0., 0., 0., 1.],
            twist: [linear.x, linear.y, linear.z, spin.x, spin.y, spin.z],
            mobility,
            free: [0.; 6],
        };
        let pieces = Pieces::new(parts.map(|(at, r)| {
            crate::solid::part(Shape::ball(r), 0., 0.).at((at - tree.center).to_array())
        }));
        Some((body, pieces))
    }

    /// The moving pivots of a falling person for a nearby spectator.
    /// World locations and orientations, in skeleton order. An ordinary
    /// walk and the ends of the hands and boots need no extra samples.
    pub fn falling_joints(&self) -> Vec<(oxel_ground::Location, Quat)> {
        let Some(fall) = &self.fall else {
            return Vec::new();
        };
        let pose = fall
            .bones()
            .pose(self.hips().translated(fall.offset()), self.stature.scale());
        pose.joints[..N]
            .iter()
            .map(|j| (pose.place.translated(j.at), j.turn))
            .collect()
    }

    /// Let a prediction complete its own recovery when pictures stop coming.
    pub fn predict_alone(&mut self) {
        self.following_fall = false;
    }

    /// The player predicts a person between pictures. A new fall is a
    /// change of support, so take it at once. Later pictures can correct
    /// the rotations while leaving the predicted spin alone. Hand back
    /// to walking or swimming once the host has found support.
    pub fn follow_fall(&mut self, pivots: &[(oxel_ground::Location, Quat)], amount: f64) -> bool {
        let Some((_, scale, bones)) = Bones::remote(pivots) else {
            if !std::mem::take(&mut self.following_fall) {
                return false;
            }
            self.fall = None;
            if !self.floating {
                self.plant();
            }
            self.airborne = false;
            self.still = 0.;
            return true;
        };
        let first = !std::mem::replace(&mut self.following_fall, true);
        if let Some(fall) = &mut self.fall {
            let from = fall.bones();
            let blend = if first {
                bones
            } else {
                from.blend(&bones, amount)
            };
            fall.body.align(&blend);
        } else {
            let pose = bones.pose(self.hips(), scale);
            let fall = Fall::from_pose(&pose, [0.; 3], self.yaw);
            self.placed = true;
            self.lose_support(fall, first);
        }
        first
    }

    /// World turn and angular velocity at the pelvis.
    pub fn tumbles(&self) -> Option<(Quat, Vec3)> {
        self.fall.as_ref().map(|f| (f.body.turn[0], f.body.spin[0]))
    }

    pub(crate) fn world_hit(&mut self, impulse: Vec3, moment: Vec3) {
        if let Some(mut fall) = self.fall.take() {
            let tree = fall.body.tree(self);
            let load = contact::sense(
                &fall.body,
                &tree,
                self.stature.scale(),
                impulse.into(),
                moment.into(),
            );
            fall.control
                .collision(load, norm(impulse) / tree.mass, self.span);
            self.fall = Some(fall);
        }
        self.strike(impulse, moment);
    }

    /// A blow about the centre of mass. Its common change of linear
    /// velocity and spin respects all the joint constraints.
    pub fn strike(&mut self, impulse: Vec3, moment: Vec3) {
        self.still = 0.;
        let Some(mut fall) = self.fall.take() else {
            self.velocity = add(self.velocity, scale(impulse, 1. / self.mass()));
            return;
        };
        let tree = fall.body.tree(self);
        if fall.supported() && (impulse != [0.; 3] || moment != [0.; 3]) {
            // Walking and swimming advance the centre of mass. A second
            // impact frees the pelvis, whose velocity can differ because
            // of the motion of the other links. Keep both momenta.
            self.free_pelvis(&mut fall, &tree);
        }
        let spin = tree.inertia.inverse() * V::from(moment);
        self.velocity = (V::from(self.velocity) + V::from(impulse) / tree.mass
            - spin.cross(tree.center))
        .to_array();
        for w in &mut fall.body.spin {
            *w = (V::from(*w) + spin).to_array();
        }
        self.fall = Some(fall);
    }

    fn free_pelvis(&mut self, fall: &mut Fall, tree: &Tree) {
        self.hip = add(self.hip, fall.offset());
        let swing = tree.motion(V::ZERO, &fall.body.spin);
        self.velocity = (V::from(self.velocity) - tree.momentum(&swing).v / tree.mass).to_array();
        fall.control.effort = Effort::Catch;
        fall.control.yaw = self.yaw;
        fall.support = None;
        for foot in &mut self.feet {
            foot.down = false;
        }
    }

    pub(crate) fn hit_at_hips(&mut self, impulse: Vec3, moment: Vec3) {
        let Some(f) = &self.fall else {
            return;
        };
        let arm = f.body.tree(self).center;
        self.strike(
            impulse,
            (V::from(moment) - arm.cross(V::from(impulse))).to_array(),
        );
    }

    pub(crate) fn remember_stride(&mut self) {
        if self.lies()
            || self.swims()
            || self.grounded()
                && norm(sub(self.velocity, self.carried)) < 0.06
                && self.intent.go == [0.; 2]
        {
            self.last = None;
            return;
        }
        let pose = self.shown().pose();
        let sample = Stride {
            turn: std::array::from_fn(|i| pose.joints[i].turn),
            elapsed: 0.,
        };
        if let Some(last) = &mut self.last {
            **last = sample;
        } else {
            self.last = Some(Box::new(sample));
        }
    }

    /// Carry the current pose and the linear momentum of the walker
    /// into a fall before applying the angular impulse of the blow.
    pub(crate) fn topple(&mut self) {
        if self.fall.is_some() {
            return;
        }
        let pose = self.shown().pose();
        let mut fall = Fall::from_pose(&pose, [0.; 3], self.yaw);
        if let Some(was) = self.last.take()
            && was.elapsed > 1e-6
        {
            for (i, before) in was.turn.into_iter().enumerate() {
                let delta = fall.body.rotation(i) * Rot::from_array(before).inverse();
                fall.body.spin[i] = (delta.to_scaled_axis() / was.elapsed).to_array();
            }
            // Walking advances one point mass. Account for the motion
            // relative to the pelvis without adding any net impulse.
            let tree = fall.body.tree(self);
            let swing = tree.motion(V::ZERO, &fall.body.spin);
            self.velocity =
                (V::from(self.velocity) - tree.momentum(&swing).v / tree.mass).to_array();
        }
        self.hip = pose
            .place
            .translated(pose.joints[0].at)
            .relative_to(self.origin);
        self.lose_support(fall, true);
    }
    fn lose_support(&mut self, fall: Fall, first: bool) {
        self.books.falls += u64::from(first);
        self.mount = None;
        self.prep = Default::default();
        self.roof = 0.;
        self.sway = [0.; 2];
        self.tip = [0.; 2];
        self.run = false;
        self.spring = None;
        self.hard = false;
        for i in 0..2 {
            self.leave(i);
        }
        self.fall = Some(Box::new(fall));
    }

    /// All decks can be reached for, including those whose contacts
    /// the world solves separately.
    fn below(
        &self,
        ground: &dyn Ground,
        [x, y, z]: Vec3,
        ahead: f64,
    ) -> (Option<usize>, f64, Vec3) {
        let s = ground.sample(x, z);
        let mut best = (None, s.height, s.normal);
        for (i, d) in self.decks.iter().enumerate() {
            if let Some((top, normal)) = d.top([x, y, z], self.origin, ahead)
                && top > best.1
            {
                best = (Some(i), top, normal);
            }
        }
        best
    }

    /// Advance all segments by this interval. Projection of the same
    /// impulses into the next configuration is the gyroscopic term.
    pub(crate) fn tumble(&mut self, ground: &mut dyn Ground, ahead: f64, h: f64) {
        let Some(mut fall) = self.fall.take() else {
            return;
        };
        if let Some(s) = &fall.support {
            if s.water == self.floating {
                self.follow_support(fall, ground, ahead, h);
                return;
            }
            // The surface moved before the arms had settled.
            let tree = fall.body.tree(self);
            self.free_pelvis(&mut fall, &tree);
        }
        let body = &mut fall.body;
        let tree = body.tree(self);
        let solve = Factor::new(&tree);
        let mut motion = tree.motion(V::from(self.velocity), &body.spin);
        // Half of the weight impulse on either side of the drift
        // integrates the ballistic centre of mass exactly.
        self.environment(body, &tree, &solve, &mut motion, h);
        let goal = fall
            .control
            .choose(self, body, &tree, &motion, ground, ahead);
        let mut motors: [Motor; N - 1] =
            std::array::from_fn(|i| Motor::new(&solve, body, i + 1, &goal, h));
        let mut contacts = Contacts::gather(self, ground, body, &tree, &solve, &motion, ahead, h);
        for _ in 0..8 {
            for motor in &mut motors {
                motor.solve(&mut motion);
            }
            contacts.solve(&mut motion);
        }
        Motor::advance(&motors, body, &mut motion, h);
        self.muscle_work += motors.iter().map(|m| m.work(&motion)).sum::<f64>();
        let impulses = contacts.apply(self, body, &motion, ahead);
        fall.control.touch(impulses, h, tree.mass);
        body.open(h);
        let next = body.tree(self);
        let (m, v) = tree.transport(&motion, &next, &Factor::new(&next));
        body.spin = m.map(|s| s.w.to_array());
        self.hip = (V::from(self.hip) + tree.center - next.center + v * h).to_array();
        let v = v - 0.5 * h * self.gravity * V::Y;
        self.velocity = (m[0].v - 0.5 * h * self.gravity * V::Y).to_array();
        self.pull = [0.; 2];
        self.place_boots(&next, body);
        let up = body.rotation(2) * V::Y;
        let held = fall.control.support[FootL as usize] + fall.control.support[FootR as usize];
        if !self.following_fall
            && self.floating
            && self.wet.top - self.hip[1] - next.center.y > 0.055
            && v.y > -0.85
        {
            let side = V::new(self.yaw.cos(), 0., -self.yaw.sin());
            self.swim = Swim {
                tilt: (up.x * self.yaw.sin() + up.z * self.yaw.cos()).atan2(up.y),
                spin: side.dot(next.momentum(&m).w) / side.dot(next.inertia * side),
                ..Swim::default()
            };
            self.accept_weight(fall, self.velocity.into(), v);
            return;
        }
        if !self.following_fall
            && fall.control.effort == Effort::Stand
            && up.y > 0.91
            && held
                > 0.42
                    * (self.mass() * self.gravity
                        - water::lift_with(
                            self.build.mass,
                            water::sunk(self.wet.depth),
                            self.gravity,
                            &self.water_body,
                        ))
                    .max(0.12 * self.mass() * self.gravity)
            && self
                .feet
                .iter()
                .all(|f| self.hip[1] - f.at[1] > 0.82 * self.stature.scale())
            && (v - V::from(self.carried)).length() < 0.9
            && m[0].w.length() < 1.25
        {
            self.yaw = fall.control.yaw;
            let root_speed = self.velocity.into();
            self.velocity = v.to_array();
            self.limbs.was = self.velocity;
            for foot in &mut self.feet {
                foot.down = true;
                foot.time = 1.;
                foot.pitch = 0.;
                foot.yaw = self.yaw;
            }
            self.settle(ground, ahead + h);
            self.level = 0.5 * (self.feet[0].at[1] + self.feet[1].at[1]);
            self.prep = Default::default();
            self.rest = 0.;
            self.accept_weight(fall, root_speed, v);
            return;
        }
        self.fall = Some(fall);
    }

    fn place_boots(&mut self, tree: &Tree, body: &Skeleton) {
        for (foot, j) in self.feet.iter_mut().zip([FootL as usize, FootR as usize]) {
            let at = tree.link[j].joint + body.rotation(j) * V::new(0., -ANKLE, BEHIND);
            foot.at = (V::from(self.hip) + at).to_array();
        }
    }

    /// A leg that sweeps through the water can turn the rest of the
    /// body. Apply drag and buoyancy at each immersed segment's centre
    /// instead of treating a vertical swimmer as a horizontal board.
    fn environment(
        &mut self,
        body: &Skeleton,
        tree: &Tree,
        solve: &Factor,
        motion: &mut [Motion; N],
        h: f64,
    ) {
        let (g, m) = (self.gravity, tree.mass);
        let blow = V::from(self.around().0);
        let half = 0.5 * h * g * V::Y;
        for s in &mut *motion {
            s.v += blow * (h / m) - half;
        }
        self.books.wind = (V::from(self.books.wind) + blow * h).to_array();
        self.books.weight[1] -= m * g * h;
        if self.wet.depth <= 0. {
            return;
        }
        let current = V::new(self.wet.flow[0], 0., self.wet.flow[1]);
        let mut displaced = 0.;
        let mut area = 0.;
        let mut drag = V::ZERO;
        let mut fluid = V::ZERO;
        let mut push = [Motion::ZERO; N];
        for (i, link) in tree.link.iter().enumerate() {
            // Cloth and a pack add inertia but little displacement once
            // waterlogged. The rib cage carries most of the extra air.
            let load = match JOINT[i] {
                Pelvis => self.coat_kg,
                Chest => self.build.load,
                _ => 0.,
            };
            let tissue = link.mass - load;
            let (radius, half, volume) = match JOINT[i] {
                Spine | Chest => (0.145, 0.14, 1.16),
                Pelvis | Head => (0.125, 0.06, 1.),
                ThighL | ThighR => (0.095, 0.20, 0.85),
                ShinL | ShinR => (0.065, 0.21, 0.85),
                FootL | FootR => (0.06, 0.04, 0.85),
                _ => (0.06, 0.11, 1.),
            };
            let up = body.rotation(i) * V::Y;
            let extent = (radius + half * up.y.abs()) * self.stature.scale();
            let wet =
                ((self.wet.top - self.hip[1] - link.center.y) / extent * 0.5 + 0.5).clamp(0., 1.);
            if wet == 0. {
                continue;
            }
            let share = tissue / self.build.mass * wet;
            displaced += share * volume;
            let lift = water::lift_with(tissue, wet * volume, g, &self.water_body) * h;
            let relative = current - link.velocity(motion[i]);
            let speed = relative.length();
            let axial = up.dot(relative) / speed.max(1e-6);
            let patch = LYING * share * (1. - 0.76 * axial * axial);
            area += patch;
            // Implicit quadratic drag on each link cannot drive it
            // through the current velocity during a fast entry.
            let k = 0.5 * water::WATER * self.water_body.drag * patch * speed * h;
            let resistance = relative * (link.mass * k / (link.mass + k));
            drag += resistance;
            let impulse = resistance + V::Y * lift;
            push[i] = Motion {
                v: impulse,
                w: (link.center - link.joint).cross(impulse),
            };
            fluid += impulse;
        }
        solve.apply(&mut push);
        for (s, step) in motion.iter_mut().zip(&push) {
            s.v += step.v;
            s.w += step.w;
        }
        self.books.water = (V::from(self.books.water) + fluid).to_array();
        self.stirred[0] -= drag.x;
        self.stirred[2] -= drag.z;
        let relative = V::from(self.velocity) - current;
        let up = body.rotation(Chest as usize) * V::Y;
        let shadow = 0.16 + (LYING - 0.16) * (1. - up.y.abs());
        self.body_entry.go(
            &crate::swim::Edge {
                at: [0.; 3],
                velocity: relative.to_array(),
                long: up.to_array(),
                shadow,
                opens: shadow,
                wet: displaced.clamp(0., 1.),
                drag: drag.length() / h,
            },
            self.hip,
            g,
            h,
        );
        if displaced > 0. && displaced < 0.99 && relative.y < 0. && drag.y > 0. {
            self.plunge[0] += drag.y;
            self.plunge[1] += drag.y * (-relative.y);
            self.plunge[2] = self.plunge[2].max(area.max(shadow));
        }
    }

    /// The nearest place where somebody has room to stand, for the soles. They are at the
    /// height `base` now.
    pub(crate) fn room(&self, ground: &dyn Ground, base: f64, ahead: f64) -> Vec3 {
        let [x, _, z] = self.hip;
        let mut best: Option<(f64, Vec3)> = None;
        for ring in 0..9 {
            let far = 0.25 * f64::from(ring);
            let count = if ring == 0 { 1 } else { 4 + 2 * ring };
            for k in 0..count {
                let (sin, cos) = (TAU * f64::from(k) / f64::from(count) + self.yaw).sin_cos();
                let at = [x + far * sin, z + far * cos];
                let bed = self.under(ground, at[0], base + 0.54, at[1], ahead).1;
                let price = far + 0.6 * (bed.top - base).abs();
                if best.is_some_and(|(least, _)| least <= price)
                    || !self.clear(ground, at, &bed, ahead)
                {
                    continue;
                }
                best = Some((price, [at[0], bed.floor(), at[1]]));
            }
            // Farther ones cost more than this one.
            if best.is_some_and(|(least, _)| least < far + 0.25) {
                break;
            }
        }
        best.map_or_else(
            || [x, self.under(ground, x, base + 0.54, z, ahead).1.floor(), z],
            |(_, to)| to,
        )
    }

    /// Whether both feet have a floor there and nothing is where the body would be.
    pub(crate) fn clear(
        &self,
        ground: &dyn Ground,
        [x, z]: [f64; 2],
        bed: &Bed,
        ahead: f64,
    ) -> bool {
        if bed.normal[1] < 0.75 {
            return false;
        }
        let low = [x, bed.top + TALL[0], z];
        let blocked = |d: &crate::Deck| d.reaches(low, ROOM, TALL[1] - TALL[0], self.origin, ahead);
        if self.decks.iter().any(blocked) {
            return false;
        }
        (0..6).all(|k| {
            let (sin, cos) = (PI / 3. * f64::from(k)).sin_cos();
            let at = [x + 0.8 * ROOM * sin, z + 0.8 * ROOM * cos];
            let top = self
                .under(ground, at[0], bed.top + TALL[0], at[1], ahead)
                .1
                .top;
            (top - bed.top).abs() < 0.35
        })
    }
}

pub(crate) fn slerp(a: Quat, b: Quat, s: f64) -> Quat {
    let near = (0..4).map(|k| a[k] * b[k]).sum::<f64>();
    let b = if near < 0. { b.map(|v| -v) } else { b };
    let angle = near.abs().min(1.).acos();
    if angle < 1e-4 {
        return normalized(std::array::from_fn(|k| a[k] + (b[k] - a[k]) * s));
    }
    let [p, q] = [((1. - s) * angle).sin(), (s * angle).sin()].map(|v| v / angle.sin());
    normalized(std::array::from_fn(|k| p * a[k] + q * b[k]))
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Location;

    /// The world counts its places from near the player and moves that point along. Whoever
    /// was getting up then went for a place 2 m away, at 8 m/s.
    #[test]
    fn who_gets_up_does_so_where_they_are_wherever_places_are_counted_from() {
        let mut who = Person::new(Location::ZERO, 0.3);
        who.topple();
        let fall = who.fall.as_mut().expect("they fall");
        fall.control.effort = Effort::Plant;
        let places = |who: &Person| {
            let pose = who.shown().pose();
            pose.joints
                .map(|j| pose.place.translated(j.at).relative_to(Location::ZERO))
        };
        let before = places(&who);
        let above = |who: &Person| who.feet.map(|f| [f.at[1] - f.bed.top, f.at[1] - f.seen]);
        let stood = above(&who);
        who.rebase(Location::new(2.25, 0.5, -2.25));
        for (a, b) in stood.into_iter().zip(above(&who)) {
            assert!(
                norm([a[0] - b[0], a[1] - b[1], 0.]) < 1e-9,
                "{a:?} became {b:?}"
            );
        }
        for (a, b) in before.into_iter().zip(places(&who)) {
            assert!(norm(sub(a, b)) < 1e-9, "{a:?} became {b:?}");
        }
    }
}

#[cfg(test)]
mod impulse_tests {
    use super::*;
    use oxel_ground::{Contact, Location};
    use oxel_systems::ground::Surface;
    struct Flat;
    impl Ground for Flat {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
        fn apply(&mut self, _: Contact) {}
    }

    #[test]
    fn a_prediction_waits_for_the_host_to_finish_the_fall() {
        let mut p = Person::new(Location::ZERO, 0.);
        p.release(
            Location::new(0., 2., 0.),
            0.,
            [0.; 3],
            Rot::IDENTITY.to_array(),
            [0.; 3],
        );
        p.rebase(Location::ZERO);
        let joints = p.falling_joints();
        let count = p.books().falls;
        assert!(p.follow_fall(&joints, 1.));
        p.floating = true;
        p.wet.top = p.hip[1] + 0.05;
        p.tumble(&mut Flat, 0., 0.004);
        assert!(p.lies(), "prediction left support before the host did");
        assert!(!p.follow_fall(&joints, 0.5));
        assert_eq!(p.books().falls, count);
        assert!(p.follow_fall(&[], 0.25));
        assert!(!p.lies() && p.swims());
        assert!(!p.follow_fall(&[], 0.25));
        p.follow_fall(&joints, 1.);
        p.predict_alone();
        p.tumble(&mut Flat, 0., 0.004);
        assert!(!p.lies() && p.swims());
    }
    #[test]
    fn joint_impulses_move_the_limb_and_leave_the_total_moment_alone() {
        use dynamics::{Axis, kick};
        let p = Person::new(Location::ZERO, 0.);
        let mut body = Skeleton::upright(Rot::from_rotation_y(0.8), V::ZERO);
        body.turn[ThighL as usize] = Rot::from_rotation_x(-1.).to_array();
        let tree = body.tree(&p);
        assert!((tree.mass - p.mass()).abs() < 1e-10);
        let solve = Factor::new(&tree);
        let expected = V::new(1.2, -2.1, 0.45);
        let push = |axis, arm: Option<V>| {
            let mut motion = [Motion::ZERO; N];
            kick(&mut motion, &solve.response(axis), expected);
            let measured = tree.momentum(&motion);
            let total = arm.map_or(V::ZERO, |_| expected);
            let moment = arm.map_or(V::ZERO, |r| (r - tree.center).cross(expected));
            assert!(measured.v.distance(total) < 1e-9 && measured.w.distance(moment) < 1e-9);
            for i in 1..N {
                let j = parent(i);
                let want = motion[j].v + motion[j].w.cross(tree.link[i].joint - tree.link[j].joint);
                assert!(motion[i].v.distance(want) < 1e-9);
            }
            let w = axis.relative(&motion);
            assert!(w.dot(expected) > 1e-5);
        };
        for i in 1..N {
            let at = tree.link[i].center;
            push(Axis::motor(i), None);
            push(Axis::point(&tree, i, None, at), Some(at));
        }
    }
    fn total(p: &Person) -> (Motion, V) {
        let body = &p.fall.as_ref().expect("free in the air").body;
        let tree = body.tree(p);
        let motion = tree.motion(p.velocity.into(), &body.spin);
        (
            tree.momentum(&motion),
            V::from(p.hips().relative_to(Location::ZERO)) + tree.center,
        )
    }

    #[test]
    fn airborne_muscles_cannot_brake_whole_body_momentum() {
        for hz in [30, 60, 144] {
            let mut p = Person::new(Location::ZERO, 0.);
            p.air = 0.;
            p.release(
                Location::new(0., 12., 0.),
                0.,
                [1.4, 1., 2.],
                IDENTITY,
                [0., 0., 4.],
            );
            let (before, from) = total(&p);
            let arm = |p: &Person| {
                let pose = p.shown().pose();
                let chest = pose.joints[Chest as usize];
                let wrist = pose.joints[HandL as usize].at;
                V::from(inverse(chest.turn, sub(wrist, chest.at)))
            };
            let held = arm(&p);
            for _ in 0..hz / 2 {
                p.meet(&mut Flat, Location::ZERO, 1. / f64::from(hz));
            }
            let (after, at) = total(&p);
            let linear = after
                .v
                .distance(before.v - 0.5 * p.gravity * p.mass() * V::Y);
            let angular = after.w.distance(before.w);
            let flight = at.distance(from + 0.5 * before.v / p.mass() - 0.125 * p.gravity * V::Y);
            let hand = held.distance(arm(&p));
            eprintln!(
                "{hz} Hz P error {linear:.3e}, H error {angular:.3e}, centre {flight:.5} m, wrist travel {hand:.3} m"
            );
            assert!(linear < 1e-7 && angular < 1e-7 && flight < 1e-7 && hand > 0.06);
        }
    }

    #[test]
    fn recover_over_the_actual_support() {
        for (id, impulse) in [
            [0., 0., 330.],
            [0., 0., -330.],
            [330., 0., 0.],
            [-330., 0., 0.],
            [0.; 3],
        ]
        .into_iter()
        .enumerate()
        {
            let mut p = Person::new(Location::ZERO, 0.);
            for _ in 0..60 {
                p.meet(&mut Flat, Location::ZERO, 1. / 60.);
            }
            if id == 4 {
                p.release(
                    Location::new(0., 1.45, 0.),
                    0.,
                    [0.5, 1., 7.],
                    turn(X, 0.46),
                    [1.6, -0.5, 0.3],
                );
            } else {
                p.shove(impulse, 0.4);
            }
            let mut last = Effort::Catch;
            let mut lowest = 1_f64;
            let mut peak = 0_f64;
            for k in 1..=540 {
                let prev = p.shown().pose();
                p.meet(&mut Flat, Location::ZERO, 1. / 60.);
                let pose = p.shown().pose();
                let x = V::from(pose.place.relative_to(Location::ZERO));
                let dx = V::from(pose.place.relative_to(prev.place));
                let mut fast = 0_f64;
                for (joint, was) in pose.joints.iter().zip(&prev.joints) {
                    let speed = (dx + V::from(joint.at) - V::from(was.at)).length() * 60.;
                    fast = fast.max(speed);
                    lowest = lowest.min(x.y + joint.at[1]);
                }
                if p.rises() {
                    peak = peak.max(fast);
                }
                let Some(f) = &p.fall else {
                    eprintln!(
                        "trial {id} up k={k} low={lowest:.3} fast={peak:.2} transfer={fast:.1}"
                    );
                    break;
                };
                if k % 15 == 0 || f.control.effort != last {
                    let tree = f.body.tree(&p);
                    let yaw = Rot::from_rotation_y(f.control.yaw);
                    let rel = |j: Joint| (yaw.inverse() * tree.link[j as usize].joint).z;
                    let roll = [Pelvis, Chest].map(|j| {
                        let r = f.body.rotation(j as usize);
                        ((r * V::X).y).atan2(-(r * V::Z).y).to_degrees()
                    });
                    if matches!(k, 120 | 270 | 540) {
                        let support = f.control.support.map(|v| v as i32);
                        let pos = tree
                            .link
                            .map(|l| (yaw.inverse() * l.joint + V::Y * x.y).to_array());
                        eprintln!("d{id} {k} support={support:?} pos={pos:.3?}");
                    }
                    let angles = [Pelvis, Chest, ThighL, ShinL, FootL].map(|j| {
                        let u = yaw.inverse() * f.body.rotation(j as usize) * V::Y;
                        u.z.atan2(u.y).to_degrees()
                    });
                    let loads = [0, 2, 4, 9, 10, 11, 12, 15, 16, 17, 18]
                        .map(|i| f.control.support[i] as i32);
                    let strongest = f
                        .body
                        .spin
                        .iter()
                        .map(|&w| V::from(w).length())
                        .fold(0., f64::max);
                    eprintln!(
                        "t{id} {k:3} {:?} hip={:.3} c={:.2} roll={roll:.0?} pitch={angles:.0?} feet={:.2},{:.2} load={loads:?} v={:.1} w={strongest:.1} low={lowest:.3} peak={peak:.1} shock={:.2}",
                        f.control.effort,
                        x.y,
                        (yaw.inverse() * tree.center).z,
                        rel(FootL),
                        rel(FootR),
                        V::from(p.velocity).length(),
                        f.control.shock
                    );
                }
                last = f.control.effort;
            }
        }
    }

    #[test]
    fn a_falling_runner_keeps_the_swing_of_their_limbs() {
        for hz in [30, 60, 144] {
            let mut p = Person::new(Location::ZERO, 0.);
            p.intent = crate::Intent {
                go: [0., 1.],
                run: true,
                ..Default::default()
            };
            let h = 1. / f64::from(hz);
            for _ in 0..hz * 2 {
                p.meet(&mut Flat, Location::ZERO, h);
            }
            let before = p.shown().pose();
            p.meet(&mut Flat, Location::ZERO, h);
            let after = p.shown().pose();
            let momentum = p.mass() * V::from(p.velocity());
            p.topple();
            let body = &p.fall.as_ref().unwrap().body;
            let mut fastest = 0_f64;
            for i in 1..N {
                let a = Rot::from_array(before.joints[i].turn);
                let b = Rot::from_array(after.joints[i].turn);
                let w = (b * a.inverse()).to_scaled_axis() / h;
                fastest = fastest.max(w.length());
                assert!(
                    w.distance(body.spin[i].into()) < 0.001,
                    "{hz} Hz {:?} at {w}",
                    JOINT[i]
                );
            }
            assert!(fastest > 3.);
            assert!(total(&p).0.v.distance(momentum) < 1e-8);
        }
    }

    #[test]
    fn the_worlds_contact_solver_can_support_a_falling_person() {
        use crate::Deck;
        use oxel_systems::Push;
        let mut p = Person::new(Location::ZERO, 0.);
        p.decks.push(Deck {
            at: Location::new(0., 1., 0.),
            boxes: vec![[[-1., -0.2, -1.], [1., 0., 1.]]],
            sides: false,
            ..Deck::default()
        });
        p.release(Location::new(0., 1.984, 0.), 0., [0.; 3], IDENTITY, [0.; 3]);
        p.rebase(Location::ZERO);
        let (_, height, _) = p.below(&Flat, [0., 1.4, 0.], 0.);
        assert!(
            (height - 1.).abs() < 1e-9,
            "reached through the deck to {height}"
        );
        let tree = p.fall.as_ref().unwrap().body.tree(&p);
        let arm = tree.link[FootL as usize].joint + V::new(0., -0.099, 0.07) - tree.center;
        let impulse = V::Y * (p.mass() * p.gravity / 60.);
        p.hit(Push::at(0, arm.to_array(), impulse.to_array()));
        let (measured, _) = total(&p);
        assert!(measured.v.distance(impulse) < 1e-9);
        assert!(measured.w.distance(arm.cross(impulse)) < 1e-9);
        let support = p.fall.as_ref().unwrap().control.support;
        assert!(support[FootL as usize] > 0.16 * tree.mass * p.gravity);
        assert!(support[FootL as usize] > support[FootR as usize]);
        assert_eq!(p.decks[0].take(), [[0.; 3]; 2]);
    }

    #[test]
    fn a_blow_and_the_resulting_slide_balance_the_ground_impulse() {
        #[derive(Default)]
        struct Plate {
            impulse: V,
            moment: V,
        }
        impl Ground for Plate {
            fn sample(&self, _: f64, _: f64) -> Surface {
                Surface::default()
            }
            fn apply(&mut self, c: Contact) {
                let push = V::from(c.impulse);
                self.impulse += push;
                self.moment += V::from(c.point).cross(push) + V::from(c.moment);
            }
        }
        for hz in [30, 60, 144] {
            let mut p = Person::new(Location::ZERO, -0.6);
            for _ in 0..hz {
                p.meet(&mut Flat, Location::ZERO, 1. / f64::from(hz));
            }
            let old = p.shown().pose();
            let root = V::from(p.hips().relative_to(Location::ZERO));
            let rate = V::from(p.velocity());
            let push = V::new(-190., 0., 300.);
            p.shove(push.to_array(), 0.43);
            let (after, at) = total(&p);
            let angular = (root + V::Y * 0.43 - at).cross(push);
            assert!(after.v.distance(p.mass() * rate + push) < 1e-8);
            assert!(after.w.distance(angular) < 1e-8);
            let new = p.shown().pose();
            for (a, b) in old.joints.iter().zip(new.joints) {
                let delta = V::from(
                    old.place
                        .translated(a.at)
                        .relative_to(new.place.translated(b.at)),
                );
                assert!(delta.length() < 1e-6);
            }
            // Without air, the sum of ground impulse and body momentum
            // changes only by gravity. About a fixed origin we integrate
            // its torque at the centre from the start of each substep.
            p.air = 0.;
            let mut plate = Plate::default();
            let mut want = after.w + at.cross(after.v);
            let n = (240. / f64::from(hz)).ceil() as i32;
            let steps = n * hz;
            let h = 1. / f64::from(steps);
            let gravity = -V::Y * p.mass() * p.gravity * h;
            for _ in 0..steps {
                let from = total(&p).1;
                p.meet(&mut plate, Location::ZERO, h);
                want += 0.5 * (from + total(&p).1).cross(gravity);
            }
            let (end, to) = total(&p);
            let momentum = (end.v + plate.impulse).distance(after.v + gravity * f64::from(steps));
            let moment = (end.w + to.cross(end.v) + plate.moment).distance(want);
            eprintln!(
                "{hz} Hz, momentum balance {momentum:.3e} N s, moment balance {moment:.3e} N m s"
            );
            assert!(momentum < 1e-7 && moment < 1e-7);
        }
    }

    #[test]
    fn a_resumed_fall_keeps_every_moving_joint_and_their_support() -> std::io::Result<()> {
        use crate::state;
        for hz in [30, 60, 144] {
            let mut p = Person::new(Location::ZERO, 0.);
            let h = 1. / f64::from(hz);
            for _ in 0..hz {
                p.meet(&mut Flat, Location::ZERO, h);
            }
            p.shove([58., 0., 300.], 0.43);
            for _ in 0..hz / 3 {
                p.meet(&mut Flat, Location::ZERO, h);
            }
            let bytes = state::encode(&p)?;
            let mut q = state::decode(&bytes)?;
            assert!(p.lies() && q.lies());
            assert_eq!(p.fall, q.fall);
            for _ in 0..hz / 4 {
                p.meet(&mut Flat, Location::ZERO, h);
                q.meet(&mut Flat, Location::ZERO, h);
                assert_eq!(p.shown().pose(), q.shown().pose());
                assert_eq!(p.fall, q.fall);
            }
            let old = &p.fall.as_ref().expect("still moving").body;
            // A released rider's original FALL row had a single body
            // orientation and spin. No limb state is available to restore.
            let row = oxel_systems::state::encode(*b"FALL", 1, &(&p, true, p.body_entry.next()))?;
            let q = state::decode(&row)?;
            assert_eq!(q.tumbles(), Some((old.turn[0], old.spin[0])));
            assert_eq!(q.hips(), p.hips());
            assert_eq!(q.velocity(), p.velocity());
        }
        Ok(())
    }
    fn position(p: &Person, id: usize, hz: usize, k: usize, label: &str) {
        let Some(f) = &p.fall else {
            return;
        };
        let tree = f.body.tree(p);
        let frame = Rot::from_rotation_y(f.control.yaw).inverse();
        let height = p.hips().relative_to(Location::ZERO)[1];
        let joints = [0, 2, 4, 7, 9, 11, 8, 10, 12, 13, 15, 17, 14, 16, 18]
            .map(|i| (frame * tree.link[i].joint + V::Y * height).to_array());
        let support = f.control.support.map(|f| f.round() as i32);
        let side = if f.control.side > 0. { 1 } else { -1 };
        let angles = [0, 2, 4, 7, 9, 11, 8, 10, 12, 13, 15, 17, 14, 16, 18].map(|i| {
            let q = frame * f.body.rotation(i);
            let d = q * V::Y;
            [
                d.z.atan2(d.y).to_degrees(),
                (q * V::X).y.atan2(-(q * V::Z).y).to_degrees(),
            ]
        });
        let velocity = tree
            .momentum(&tree.motion(p.velocity.into(), &f.body.spin))
            .v
            / tree.mass;
        eprintln!(
            "{label} {id} {hz} {k} {:?} ({side}) c={:.2?} v={:.2?} angles={angles:.0?} support={support:?} joints={joints:.2?}",
            f.control.effort,
            (frame * tree.center).to_array(),
            (frame * velocity).to_array()
        );
    }

    fn trial(id: usize, hz: usize) -> Person {
        let mut p = Person::new(Location::ZERO, 0.);
        for _ in 0..hz {
            p.meet(&mut Flat, Location::ZERO, 1. / hz as f64);
        }
        let dropped = |p: &mut Person, angle: f64, roll: f64, z: f64| {
            let turn = Rot::from_rotation_x(angle) * Rot::from_rotation_y(roll);
            p.release(
                Location::new(0., z, 0.),
                0.,
                [0.; 3],
                turn.to_array(),
                [0.; 3],
            );
        };
        match id {
            0..=3 => p.shove(
                [
                    [0., 0., 330.],
                    [0., 0., -330.],
                    [330., 0., 0.],
                    [-330., 0., 0.],
                ][id],
                0.4,
            ),
            4 => p.release(
                Location::new(0., 1.45, 0.),
                0.,
                [0.5, 1., 7.],
                turn(X, 0.46),
                [1.6, -0.5, 0.3],
            ),
            5 => dropped(&mut p, 1.57, 0., 0.3),
            6 => dropped(&mut p, -1.57, 0., 0.3),
            7 => dropped(&mut p, -1.43, 1.1, 0.3),
            8 => dropped(&mut p, 1.57, 0.98, 0.3),
            9 => dropped(&mut p, -1.57, 0.44, 0.3),
            10 => dropped(&mut p, 0.07, 0.0, 0.97),
            11 => dropped(&mut p, -0.04, -0.02, 0.97),
            _ => {
                let phi = (id as f64 - 12.) * 0.35;
                p.shove([phi.sin() * 315., 0., phi.cos() * 315.], 0.42);
            }
        }
        p
    }

    #[test]
    fn diagnose_posture() {
        let hz = 60;
        let h = 1. / hz as f64;
        for id in 0..12 {
            let mut p = trial(id, hz);
            let mut stages = String::new();
            let mut last = Effort::Catch;
            let mut peak = 0_f64;
            let mut low = 0_f64;
            let mut next = hz;
            let mut high = 0_f64;
            let mut head = 99_f64;
            let mut transfer = 0.;
            let mut max_height = 0_f64;
            let mut support = [0.; N];
            for k in 1..=hz * 6 {
                let before = p.shown().pose();
                let was = p.rises();
                p.meet(&mut Flat, Location::ZERO, h);
                let pose = p.shown().pose();
                let dx = V::from(pose.place.relative_to(before.place));
                let spd = pose
                    .joints
                    .iter()
                    .zip(before.joints)
                    .map(|(a, b)| (dx + V::from(a.at) - V::from(b.at)).length() / h)
                    .fold(0., f64::max);
                let y = pose.place.relative_to(Location::ZERO)[1];
                low = low.min(pose.joints.iter().map(|j| j.at[1] + y).fold(0., f64::min));
                head = head.min(y + pose.joints[Head as usize].at[1]);
                if p.rises() || was {
                    peak = peak.max(spd);
                }
                let Some(f) = &p.fall else {
                    stages.push_str(&format!(" Done@{k}"));
                    transfer = spd;
                    break;
                };
                if p.rises() {
                    high = high.max(y);
                }
                if f.control.effort == Effort::Stand {
                    max_height = max_height.max(y);
                }
                if last != f.control.effort {
                    stages.push_str(&format!(" {:?}@{k}", f.control.effort));
                    if k < 150 && id < 10 {
                        position(&p, id, hz, k, "change");
                    }
                    last = f.control.effort;
                    next = k + 10;
                }
                if k == next && id < 8 {
                    position(&p, id, hz, k, "motion");
                    next += if k < hz * 2 { 15 } else { 60 };
                }
                if k == hz * 6 {
                    position(&p, id, hz, k, "resting");
                }
                for (a, b) in support.iter_mut().zip(f.control.support) {
                    *a += b * h;
                }
            }
            let hand = support[11] + support[12];
            let knee = support[15] + support[16];
            let foot = support[17] + support[18];
            eprintln!(
                "case {id:2} {hz} floor={low:.3} head={head:.3} peak={peak:.2} transfer={transfer:.2} hip={high:.2} stand={max_height:.2} hand={hand:.0} knee={knee:.0} foot={foot:.0} {stages}"
            );
        }
    }
    #[test]
    fn diagnose_fluid_and_deck() {
        struct Pool {
            depth: f64,
        }
        impl Ground for Pool {
            fn sample(&self, _: f64, _: f64) -> Surface {
                Surface {
                    height: -self.depth,
                    water_depth: self.depth,
                    ..Surface::default()
                }
            }
            fn apply(&mut self, _: Contact) {}
            fn stir(&mut self, _: [f64; 3], impulse: [f64; 3]) -> [f64; 3] {
                impulse
            }
        }
        for depth in [0.6, 1.2, 2.5] {
            let mut pool = Pool { depth };
            let mut p = Person::new(Location::new(0., -depth, 0.), 0.);
            for _ in 0..30 {
                p.meet(&mut pool, Location::ZERO, 1. / 60.);
            }
            p.shove([0., 0., -400.], 0.6);
            for k in 1..=420 {
                p.meet(&mut pool, Location::ZERO, 1. / 60.);
                if k % 30 == 0 {
                    let Some(f) = &p.fall else {
                        eprintln!(
                            "pool {depth} k{k} up swims={} eye={:.3}",
                            p.swims(),
                            p.eye().relative_to(Location::ZERO)[1]
                        );
                        break;
                    };
                    let u = f.body.rotation(Chest as usize) * V::Y;
                    let load = f.control.support.iter().sum::<f64>();
                    let feet = f.control.support[17] + f.control.support[18];
                    let t = f.body.tree(&p);
                    let speed = (t.momentum(&t.motion(p.velocity.into(), &f.body.spin)).v / t.mass
                        - V::from(p.carried))
                    .length();
                    let angular = V::from(f.body.spin[2]).length();
                    let shock = f.control.shock;
                    let water = (p.floating, p.wet.depth, p.wet.top);
                    eprintln!(
                        "pool {depth} k{k} {:?} hip={:.2} head={:.2} up={:.2} load={load:.0}/{feet:.0} fluid={water:.2?} v={speed:.2} w={angular:.2} shock={shock:.3}",
                        f.control.effort,
                        p.hip[1],
                        p.eye().relative_to(Location::ZERO)[1],
                        u.y
                    );
                }
            }
        }
        let h = 1. / 60.;
        let mut p = Person::new(Location::new(0., 1.2, 0.), 0.);
        p.decks.push(crate::Deck {
            boxes: vec![[[-3., 1., -3.], [3., 1.2, 3.]]],
            ..Default::default()
        });
        for k in 0..150 {
            let v = 0.05 * k as f64;
            p.decks[0].at = p.decks[0].at.translated([0., 0., v * h]);
            p.decks[0].velocity = [0., 0., v];
            if k == 10 {
                p.shove([250., 0., 0.], 0.5);
            }
            p.meet(&mut Flat, Location::ZERO, h);
            let deck = p.decks[0].at;
            if k % 10 == 9 {
                let loc = p.hips().relative_to(deck);
                let mut c = loc;
                let mut rate = p.velocity();
                let mut load = 0.;
                let effort = p.fall.as_ref().map(|f| f.control.effort);
                if let Some(f) = &p.fall {
                    let t = f.body.tree(&p);
                    c = (V::from(c) + t.center).to_array();
                    rate = (t.momentum(&t.motion(p.velocity.into(), &f.body.spin)).v / t.mass)
                        .to_array();
                    load = f.control.support.iter().sum();
                }
                eprintln!(
                    "deck {k} {effort:?} hip={loc:.2?} com={c:.2?} vz={:.2}/{v:.2} load={load:.0}",
                    rate[2]
                );
            }
        }
    }
    /// Check the change of support itself. At the instant of transfer
    /// the static solver starts from the same pivots, without a cut.
    fn rig_trial(p: &mut Person, hz: usize, id: usize) {
        let mut fastest = 0.;
        let mut peak = 0.;
        let mut where_was = (0, 0);
        let mut low = 0_f64;
        let mut when = 0;
        let mut phase = None;
        let h = 1. / hz as f64;
        for k in 0..9 * hz {
            let last = p.shown().pose();
            let was = p.rises();
            let phase_was = p.fall.as_ref().map(|f| f.control.effort);
            p.meet(&mut Flat, Location::ZERO, h);
            let pose = p.shown().pose();
            let root = V::from(pose.place.relative_to(last.place));
            let offset = pose.place.relative_to(Location::ZERO)[1];
            let mut nearest = 0;
            let mut tip = 0_f64;
            for (j, (a, b)) in pose.joints.iter().zip(last.joints).enumerate() {
                let movement = root + V::from(a.at) - V::from(b.at);
                low = low.min(offset + a.at[1]);
                let v = movement.length() / h;
                if v > tip {
                    nearest = j;
                    tip = v;
                }
            }
            if was || p.rises() {
                if tip > fastest {
                    fastest = tip;
                    where_was = (nearest, k);
                    phase = phase_was;
                }
            }
            if !p.lies() {
                peak = tip;
                when = k;
                break;
            }
        }
        let place = p.hips().relative_to(Location::ZERO);
        eprintln!(
            "land hz={hz} id={id} speed={fastest:.3} at {where_was:?} phase={phase:?} done={when} handoff={peak:.3} low={low:.3} hip={place:.2?}"
        );
    }

    #[test]
    fn diagnose_recoveries() {
        for hz in [30, 60, 144, 240] {
            for id in 0..12 {
                let mut p = trial(id, hz);
                rig_trial(&mut p, hz, id);
            }
        }
    }
    #[test]
    fn inspect_passive_limits_during_an_impact() {
        for hz in [30, 60, 144] {
            let dt = 1. / hz as f64;
            let mut over = [0_f64; N];
            let mut peak = [0_f64; N];
            let mut held = [0_f64; N];
            let mut first = [0_f64; N];
            for id in 0..12 {
                let mut p = trial(id, hz);
                let body = &p.fall.as_ref().unwrap().body;
                let start = motor::limit_excess(body);
                for i in 1..N {
                    first[i] = first[i].max(start[i]);
                }
                for k in 1..=5 * hz {
                    p.meet(&mut Flat, Location::ZERO, dt);
                    let Some(f) = &p.fall else {
                        break;
                    };
                    let outside = motor::limit_excess(&f.body);
                    for i in 1..N {
                        let gap = outside[i];
                        if k * 10 > hz {
                            over[i] = over[i].max(gap);
                        }
                        peak[i] = peak[i].max(gap);
                        if k * 10 > hz * 9 {
                            held[i] = held[i].max(gap);
                        }
                    }
                }
            }
            eprintln!(
                "ranges {hz} initial={first:.2?} peak={peak:.2?} first100ms={over:.2?} late={held:.2?}"
            );
        }
    }
    #[test]
    fn diagnose_fluid_domain() {
        use oxel_ground::{Column, Domain};
        for depth in [0.6, 1.2, 2.5] {
            let mut world = Domain::new_box(
                move |_| Column {
                    hardness: 1.,
                    joints: 0.,
                    height: -depth,
                    water_level: Some(0.),
                    ..Column::default()
                },
                [[-1.5, -2.], [1.5, 20.]],
            );
            let mut p = Person::new(Location::new(0., -depth, 0.), 0.);
            for _ in 0..30 {
                let at = p.at();
                world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut p]);
            }
            p.shove([0., 0., -400.], 0.6);
            for k in 1..=420 {
                let at = p.at();
                world.step_among(1. / 60., Default::default(), Some(at), &mut [&mut p]);
                if k % 30 == 0 {
                    let Some(f) = &p.fall else {
                        eprintln!(
                            "lake {depth} k{k} up swims={} eye={:.3}",
                            p.swims(),
                            p.eye().relative_to(Location::ZERO)[1]
                        );
                        break;
                    };
                    let u = f.body.rotation(Chest as usize) * V::Y;
                    let load = f.control.support.iter().sum::<f64>();
                    let feet = f.control.support[17] + f.control.support[18];
                    let t = f.body.tree(&p);
                    let v = (t.momentum(&t.motion(p.velocity.into(), &f.body.spin)).v / t.mass
                        - V::from(p.carried))
                    .to_array();
                    let angular = V::from(f.body.spin[2]).length();
                    let shock = f.control.shock;
                    let water = (p.floating, p.wet.depth, p.wet.top);
                    if k == 120 || k == 360 {
                        position(&p, if depth < 0.9 { 21 } else { 22 }, 60, k, "lake_state");
                    }
                    eprintln!(
                        "lake {depth} k{k} {:?} hip={:.2} head={:.2} up={:.2} load={load:.0}/{feet:.0} fluid={water:.2?} v={v:.2?} w={angular:.2} shock={shock:.3}",
                        f.control.effort,
                        p.hip[1],
                        p.eye().relative_to(Location::ZERO)[1],
                        u.y
                    );
                }
            }
        }
    }
    #[test]
    fn the_first_swimming_stroke_and_the_return_to_both_boots_keep_every_pivot() {
        struct Bed(bool);
        impl Ground for Bed {
            fn sample(&self, _: f64, _: f64) -> Surface {
                if self.0 {
                    Surface {
                        height: -3.,
                        water_depth: 3.,
                        ..Surface::default()
                    }
                } else {
                    Surface::default()
                }
            }
            fn stir(&mut self, _: [f64; 3], impulse: [f64; 3]) -> [f64; 3] {
                impulse
            }
        }
        let mut faults = Vec::new();
        for wet in [false, true] {
            for hz in [30, 60, 144, 240] {
                let h = 1. / f64::from(hz);
                let mut p = Person::new(Location::ZERO, 0.);
                let mut floor = Bed(wet);
                p.release(
                    Location::new(0., if wet { -0.18 } else { 0.97 }, 0.),
                    0.,
                    [0., -0.11, 0.],
                    turn(X, if wet { 1.35 } else { 0.07 }),
                    [0.3, 0.04, 0.3],
                );
                let mut peak = (0., 0, 0);
                for k in 0..hz * 6 {
                    let was = p.shown().pose();
                    p.meet(&mut floor, Location::ZERO, h);
                    let now = p.shown().pose();
                    let shift = V::from(now.place.relative_to(was.place));
                    for (j, (a, b)) in now.joints.iter().zip(was.joints).enumerate() {
                        let rate = (shift + V::from(a.at) - V::from(b.at)).length() / h;
                        if rate > peak.0 {
                            peak = (rate, k, j);
                        }
                    }
                    if !p.lies() {
                        break;
                    }
                }
                eprintln!(
                    "transfer water={wet} hz={hz} fast={peak:.3?} settled={} swims={}",
                    !p.lies(),
                    p.swims()
                );
                if p.lies() || p.swims() != wet || peak.0 > 11. {
                    faults.push((wet, hz, peak));
                }
            }
        }
        assert!(faults.is_empty(), "{faults:?}");
    }
    #[test]
    fn a_blow_during_weight_transfer_keeps_angular_and_linear_momentum() {
        for water in [false, true] {
            let mut p = Person::new(Location::ZERO, 0.);
            p.release(
                Location::new(1., 0.81, -2.),
                0.,
                [0.17, 0.1, -0.20],
                turn(X, 0.17),
                [0.24, -0.39, 0.33],
            );
            p.floating = water;
            let fall = p.fall.take().expect("released");
            let mut tree = fall.body.tree(&p);
            let speed = tree.motion(p.velocity.into(), &fall.body.spin);
            let momentum = tree.momentum(&speed);
            p.accept_weight(fall, speed[0].v, momentum.v / tree.mass);
            let (seen, _) = p.solid();
            let (shown, _) = p.falling_solid().expect("supporting");
            assert_eq!(seen.at, shown.at);
            let expected = V::from_array([seen.twist[0], seen.twist[1], seen.twist[2]]);
            assert!(expected.distance(momentum.v / tree.mass) < 1e-12);
            let push = V::new(114., -21., 34.);
            let twist = V::new(17., -12., -55.);
            p.strike(push.to_array(), twist.to_array());
            let (body, _) = p.solid();
            let after = p.fall.as_ref().expect("second blow");
            tree = after.body.tree(&p);
            let linear = tree.mass * V::from_array([body.twist[0], body.twist[1], body.twist[2]]);
            let angular =
                tree.inertia * V::from_array([body.twist[3], body.twist[4], body.twist[5]]);
            let miss = (linear - momentum.v - push).length();
            eprintln!("water {water} error {miss:.9} Ns");
            assert!(miss < 1e-9);
            assert!((angular - momentum.w - twist).length() < 1e-9);
            assert_eq!(body.at, seen.at);
            assert!(!after.supported());
            assert_eq!(p.books().falls, 1);
        }
    }
    #[test]
    fn a_head_first_release_keeps_its_heading_past_vertical() {
        let line = Rot::from_rotation_y(0.83);
        for tilt in [1.43, 1.57, 1.61, 1.77, 1.92] {
            for tipped in [Rot::from_rotation_x(tilt), Rot::from_rotation_z(tilt)] {
                let mut p = Person::new(Location::ZERO, 0.);
                let pose = Skeleton::upright(line * tipped, V::ZERO)
                    .bones()
                    .pose(Location::new(0., 1., 0.), 1.);
                p.release_pose(&pose, [0., -3., 1.], [1.7, 0.1, 0.3]);
                let delta = (p.yaw() - 0.83).abs();
                eprintln!("tilt {tilt} heading error {delta:.3} rad");
                assert!(delta < 1e-6);
            }
        }
    }
    #[test]
    fn a_new_heading_during_the_first_stroke_cannot_snap_the_wrists() {
        struct Pool;
        impl Ground for Pool {
            fn sample(&self, _: f64, _: f64) -> Surface {
                Surface {
                    height: -3.,
                    water_depth: 3.,
                    ..Surface::default()
                }
            }
            fn stir(&mut self, _: [f64; 3], j: [f64; 3]) -> [f64; 3] {
                j
            }
        }
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let mut p = Person::new(Location::ZERO, 0.);
            p.release(
                Location::new(0., -0.3, 0.),
                0.,
                [0.; 3],
                turn(X, 0.76),
                [0.; 3],
            );
            p.floating = true;
            let fall = p.fall.take().expect("released");
            p.accept_weight(fall, V::ZERO, V::ZERO);
            let before = p.shown().pose();
            // A player turning the view can request a different stroke
            // while there is still spin in the rest of the body.
            p.aim = 1.25;
            p.yaw = 1.25;
            p.meet(&mut Pool, Location::ZERO, dt);
            let after = p.shown().pose();
            let shift = V::from(after.place.relative_to(before.place));
            let peak = after
                .joints
                .iter()
                .zip(before.joints)
                .map(|(a, b)| (shift + V::from(a.at) - V::from(b.at)).length() / dt)
                .fold(0., f64::max);
            eprintln!("{hz} Hz turn {peak:.2} m/s");
            assert!(peak < 8.);
            for _ in 0..hz * 4 {
                p.meet(&mut Pool, Location::ZERO, dt);
            }
            assert!(p.swims() && !p.lies());
        }
    }
}
