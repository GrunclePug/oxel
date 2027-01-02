//! Losing one's footing: a free tree of rigid segments. Reflexes ask for joint angles, muscles
//! supply bounded torques, and only contact, gravity, air and water change its momentum.
mod contact;
mod control;
mod dynamics;
pub mod free;
mod motor;
pub mod plan;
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
            && self.control.holds()
            && self.control.side.abs() == 1.
            && (0. ..=1.).contains(&self.control.shock)
            && self
                .control
                .support
                .iter()
                .all(|f| f.is_finite() && *f >= 0.)
    }
}

/// The original field of WALK rows: a turn and a spin. FALL 4 carries the actual body.
pub(crate) mod old {
    use super::*;
    use serde::{Deserialize, Deserializer, Serialize, Serializer};
    #[derive(Default, Deserialize, Serialize)]
    struct Previous {
        turn: Quat,
        spin: Vec3,
        time: f64,
        calm: f64,
        floor: f64,
        rise: Option<(f64, f64, Vec3, Quat, Vec3, f64)>,
    }
    pub fn serialize<S: Serializer>(v: &Option<Box<Fall>>, s: S) -> Result<S::Ok, S::Error> {
        let row = v.as_ref().map(|f| Previous {
            turn: f.body.turn[0],
            spin: f.body.spin[0],
            ..Previous::default()
        });
        row.serialize(s)
    }
    pub fn deserialize<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Box<Fall>>, D::Error> {
        Ok(Option::<Previous>::deserialize(d)?.map(|old| {
            let [x, _, z] = rotate(old.turn, Z);
            Box::new(Fall::free(old.turn, old.spin, x.atan2(z)))
        }))
    }
}
/// Radii of gyration to the left, up and ahead, m (Santschi, DuBois and Omoto 1963).
const GYRATION: [f64; 3] = [0.40, 0.13, 0.42];
/// Projected area, 1.78 m by the breadth of a body with its arms, m².
const LYING: f64 = 0.7;
/// Room that somebody needs to stand: how far to each side, and from the knee to the hat.
const ROOM: f64 = 0.24;
const TALL: [f64; 2] = [0.5, 1.75];

/// One sample of the walking IK, so that whoever falls keeps the swings of their limbs.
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
    /// The segments that press the soil, with the mobility of the whole person.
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
        let pieces = Pieces::new(parts.map(|(at, r, _)| {
            crate::solid::part(Shape::ball(r), 0., 0.).at((at - tree.center).to_array())
        }));
        Some((body, pieces))
    }

    /// The moving pivots for a nearby spectator: world places and turns, in skeleton order.
    pub fn falling_joints(&self) -> Vec<(oxel_ground::Location, Quat)> {
        let Some(fall) = &self.fall else {
            return Vec::new();
        };
        let at = self.hips().translated(fall.offset());
        let pose = fall.bones().pose(at, self.stature.scale());
        let pivots = pose.joints[..N].iter();
        pivots
            .map(|j| (pose.place.translated(j.at), j.turn))
            .collect()
    }

    /// Let a prediction complete its own recovery when pictures stop coming.
    pub fn predict_alone(&mut self) {
        self.following_fall = false;
    }

    /// The player predicts between pictures: take a new fall at once, later correct only the turns.
    /// Hand back to walking or swimming once the host has found support.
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
        if let Some(mut fall) = self.fall.take() {
            if fall.supported() {
                // They were up again in the prediction. For the host they still fall.
                let tree = fall.body.tree(self);
                self.free_pelvis(&mut fall, &tree);
            }
            let blend = if first {
                bones
            } else {
                fall.bones().blend(&bones, amount)
            };
            fall.body.align(&blend);
            self.fall = Some(fall);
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
            let scale = self.stature.scale();
            let load = contact::sense(&fall.body, &tree, scale, impulse.into(), moment.into());
            let speed = norm(impulse) / tree.mass;
            fall.control.collision(load, speed, self.span);
            self.fall = Some(fall);
        }
        self.strike(impulse, moment);
    }

    /// A blow about the centre of mass, which respects all the joints.
    pub fn strike(&mut self, impulse: Vec3, moment: Vec3) {
        self.still = 0.;
        let Some(mut fall) = self.fall.take() else {
            self.velocity = add(self.velocity, scale(impulse, 1. / self.mass()));
            return;
        };
        let tree = fall.body.tree(self);
        if fall.supported() && (impulse != [0.; 3] || moment != [0.; 3]) {
            // Advancing uses the centre of mass. A second impact frees the pelvis: keep both.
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

    /// Walking moves one point of mass. The pelvis goes as that leaves it among its limbs.
    fn swing_pelvis(&mut self, fall: &Fall, tree: &Tree) {
        let swing = tree.motion(V::ZERO, &fall.body.spin);
        self.velocity = (V::from(self.velocity) - tree.momentum(&swing).v / tree.mass).to_array();
    }
    fn free_pelvis(&mut self, fall: &mut Fall, tree: &Tree) {
        self.hip = add(self.hip, fall.offset());
        self.swing_pelvis(fall, tree);
        fall.control.effort = Effort::Catch;
        fall.control.yaw = self.yaw;
        fall.support = None;
        for foot in &mut self.feet {
            foot.down = false;
        }
    }

    pub(crate) fn hit_at_hips(&mut self, impulse: Vec3, moment: Vec3) {
        if let Some(f) = &self.fall {
            let arm = f.body.tree(self).center;
            let moment = V::from(moment) - arm.cross(V::from(impulse));
            self.strike(impulse, moment.to_array());
        }
    }

    pub(crate) fn remember_stride(&mut self) {
        let slow = norm(sub(self.velocity, self.carried)) < 0.06;
        let stands = self.grounded() && slow && self.intent.go == [0.; 2];
        if self.lies() || self.swims() || stands {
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

    /// Carry the pose and the linear momentum of the walker into a fall.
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
            self.swing_pelvis(&fall, &fall.body.tree(self));
        }
        let pelvis = pose.place.translated(pose.joints[0].at);
        self.hip = pelvis.relative_to(self.origin);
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

    /// What the hips are over: a deck or the ground, how high that is, and its normal.
    pub(crate) fn under_hips(&self, ground: &dyn Ground, ahead: f64) -> (Option<usize>, f64, Vec3) {
        let over = [0., 0.28 * self.stature.scale(), 0.];
        self.below(ground, add(self.hip, over), ahead)
    }
    /// All decks can be reached for, also those whose contacts the world solves.
    fn below(&self, ground: &dyn Ground, at: Vec3, ahead: f64) -> (Option<usize>, f64, Vec3) {
        let s = ground.sample(at[0], at[2]);
        let mut best = (None, s.height, s.normal);
        for (i, d) in self.decks.iter().enumerate() {
            if let Some((top, normal)) = d.top(at, self.origin, ahead)
                && top > best.1
            {
                best = (Some(i), top, normal);
            }
        }
        best
    }

    /// Projecting the same impulses into the next configuration is the gyroscopic term.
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
        // Half of the weight on either side of the drift integrates the flight exactly.
        let lift = self.environment(body, &tree, &solve, &mut motion, h);
        let field = control::Field::new(self, ground, ahead, body, &tree, &motion);
        let goal = fall.control.choose(field, h, lift);
        let guide = goal.guide;
        let mut push = [Motion::ZERO; N];
        push[0].v = guide.force * h;
        push[0].w = guide.torque * h;
        for press in &goal.presses {
            // Along the limb from its socket, which is where the body takes the reaction.
            let holds = if press.limb < 2 { Chest } else { Pelvis } as usize;
            let back = -press.force * h;
            push[holds].v += back;
            push[holds].w += (press.at - tree.link[holds].joint).cross(back);
            let at = V::from(self.hip) + press.at;
            let deck = &mut self.decks[press.deck];
            deck.push(at.to_array(), (-back).to_array(), self.origin, ahead);
            self.books.feet = (V::from(self.books.feet) + back).to_array();
        }
        solve.push(&mut motion, push);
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
        self.bear(ground, &contacts, guide, h, ahead);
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
        let boots = self.feet.map(|f| {
            let (_, floor, _) = self.below(ground, add(f.at, [0., 0.28, 0.]), ahead);
            f.at[1] - floor
        });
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
        // Whoever does not stand up straight is there a little lower, too.
        let tall = (self.gets_up.high - 0.1).min(0.82) * self.stature.scale();
        if !self.following_fall
            && fall.control.effort == Effort::Stand
            && up.y > 0.91
            && (boots.into_iter().all(|gap| gap < 0.05) || fall.control.since > 1.8)
            && self.feet.iter().all(|f| self.hip[1] - f.at[1] > tall)
            && (v - V::from(self.carried)).length() < 0.9
            && m[0].w.length() < 1.25
            && self.finds_footing(ground, ahead, self.gets_up.dares)
        {
            self.yaw = fall.control.yaw;
            let root_speed = self.velocity.into();
            self.velocity = v.to_array();
            self.limbs.was = self.velocity;
            for foot in &mut self.feet {
                (foot.down, foot.time, foot.pitch) = (true, 1., 0.);
                foot.yaw = self.yaw;
            }
            self.settle(ground, ahead + h);
            self.level = 0.5 * (self.feet[0].at[1] + self.feet[1].at[1]);
            self.prep = Default::default();
            self.sets_off();
            self.rest = 0.;
            self.accept_weight(fall, root_speed, v);
            return;
        }
        self.fall = Some(fall);
    }

    /// What holds rising hips goes into the ground under hands, knees and boots by their load, or
    /// the deck.
    fn bear(
        &mut self,
        ground: &dyn Ground,
        contacts: &Contacts,
        guide: control::Guide,
        h: f64,
        ahead: f64,
    ) {
        let (impulse, twist) = (guide.force * h, guide.torque * h);
        if impulse == V::ZERO {
            return;
        }
        let sculls = impulse * guide.water;
        self.books.water = (V::from(self.books.water) + sculls).to_array();
        self.stirred[0] -= sculls.x;
        self.stirred[2] -= sculls.z;
        let (impulse, twist) = (impulse - sculls, twist * (1. - guide.water));
        self.books.feet = (V::from(self.books.feet) + impulse).to_array();
        if guide.water == 1. {
            return;
        }
        if contacts.share(self, impulse, twist, ahead) {
            return;
        }
        let at = V::from(self.hip) + guide.at;
        let near = [at.x, self.hip[1] + 0.28 * self.stature.scale(), at.z];
        let (deck, _, normal) = self.below(ground, near, ahead);
        let back = (-impulse).to_array();
        let turn = (guide.at.cross(impulse) - twist).to_array();
        if let Some(k) = deck {
            self.decks[k].push(at.to_array(), back, self.origin, ahead);
            self.decks[k].twist(turn);
        } else {
            self.lay(at.to_array(), normal, back);
            self.laid_turn = add(self.laid_turn, turn);
        }
    }

    fn place_boots(&mut self, tree: &Tree, body: &Skeleton) {
        for (foot, j) in self.feet.iter_mut().zip([FootL as usize, FootR as usize]) {
            let at = tree.link[j].joint + body.rotation(j) * V::new(0., -ANKLE, BEHIND);
            foot.at = (V::from(self.hip) + at).to_array();
        }
    }

    /// Drag and buoyancy act on each immersed segment, so a leg that sweeps turns the rest.
    fn environment(
        &mut self,
        body: &Skeleton,
        tree: &Tree,
        solve: &Factor,
        motion: &mut [Motion; N],
        h: f64,
    ) -> f64 {
        let (g, m) = (self.gravity, tree.mass);
        let blow = V::from(self.around().0);
        let half = 0.5 * h * g * V::Y;
        for s in &mut *motion {
            s.v += blow * (h / m) - half;
        }
        self.books.wind = (V::from(self.books.wind) + blow * h).to_array();
        self.books.weight[1] -= m * g * h;
        if self.wet.depth <= 0. {
            return 0.;
        }
        let current = V::new(self.wet.flow[0], 0., self.wet.flow[1]);
        let [mut displaced, mut raised, mut area] = [0.; 3];
        let [mut drag, mut fluid] = [V::ZERO; 2];
        let mut push = [Motion::ZERO; N];
        for (i, link) in tree.link.iter().enumerate() {
            // Cloth and a pack add inertia but little displacement once waterlogged.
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
            let lift = water::lift(tissue, wet * volume, g, &self.water_body) * h;
            raised += lift;
            let relative = current - link.velocity(motion[i]);
            let speed = relative.length();
            let axial = up.dot(relative) / speed.max(1e-6);
            let patch = LYING * share * (1. - 0.76 * axial * axial);
            area += patch;
            // Implicit, or a fast entry would drive a link past the current.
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
        solve.push(motion, push);
        self.books.water = (V::from(self.books.water) + fluid).to_array();
        self.stirred[0] -= drag.x;
        self.stirred[2] -= drag.z;
        let relative = V::from(self.velocity) - current;
        let up = body.rotation(Chest as usize) * V::Y;
        let shadow = 0.16 + (LYING - 0.16) * (1. - up.y.abs());
        let edge = crate::swim::Edge {
            at: [0.; 3],
            velocity: relative.to_array(),
            long: up.to_array(),
            shadow,
            opens: shadow,
            wet: displaced.clamp(0., 1.),
            drag: drag.length() / h,
        };
        self.body_entry.go(&edge, self.hip, g, h);
        if displaced > 0. && displaced < 0.99 && relative.y < 0. && drag.y > 0. {
            self.plunge[0] += drag.y;
            self.plunge[1] += drag.y * (-relative.y);
            self.plunge[2] = self.plunge[2].max(area.max(shadow));
        }
        raised / h
    }

    /// The nearest place with room to stand, for the soles, which are at the height `base` now.
    pub(crate) fn room(&self, ground: &dyn Ground, base: f64, ahead: f64) -> Vec3 {
        let [x, _, z] = self.hip;
        let mut best: Option<(f64, Vec3)> = None;
        for ring in 0..9 {
            let far = 0.25 * f64::from(ring);
            let count = if ring == 0 { 1 } else { 4 + 2 * ring };
            for k in 0..count {
                let (sin, cos) = (TAU * f64::from(k) / f64::from(count) + self.yaw).sin_cos();
                let to = [x + far * sin, z + far * cos];
                let bed = self.under(ground, [to[0], base + 0.54, to[1]], ahead).1;
                let price = far + 0.6 * (bed.top - base).abs();
                if best.is_some_and(|(least, _)| least <= price)
                    || !self.clear(ground, to, &bed, ahead)
                {
                    continue;
                }
                best = Some((price, [to[0], bed.floor(), to[1]]));
            }
            // Farther ones cost more than this one.
            if best.is_some_and(|(least, _)| least < far + 0.25) {
                break;
            }
        }
        let bed = || self.under(ground, [x, base + 0.54, z], ahead).1;
        best.map_or_else(|| [x, bed().floor(), z], |(_, to)| to)
    }

    /// Whether both feet have a floor there and nothing is where the body would be.
    pub(crate) fn clear(
        &self,
        ground: &dyn Ground,
        [x, z]: [f64; 2],
        bed: &Bed,
        ahead: f64,
    ) -> bool {
        let low = [x, bed.top + TALL[0], z];
        let tall = TALL[1] - TALL[0];
        let blocked = |d: &crate::Deck| d.reaches(low, ROOM, tall, self.origin, ahead);
        if bed.normal[1] < 0.75 || self.decks.iter().any(blocked) {
            return false;
        }
        (0..6).all(|k| {
            let (sin, cos) = (PI / 3. * f64::from(k)).sin_cos();
            let to = [0.8 * ROOM * sin, 0., 0.8 * ROOM * cos];
            let top = self.under(ground, add(low, to), ahead).1.top;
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

    /// Each of these got in when its check was lost. Writing refuses them too, so the rows are
    /// made by hand.
    #[test]
    fn a_spoiled_fall_does_not_open() -> std::io::Result<()> {
        let mut who = Person::new(Location::ZERO, 0.3);
        who.topple();
        let fall = who.fall.take().expect("they fall");
        who.accept_weight(fall, V::ZERO, V::ZERO);
        let sound = who
            .fall
            .clone()
            .expect("the legs have only just taken over");
        let open = |fall: &Fall| {
            let pace = (who.stature.height, who.exertion);
            let row = (&who, fall, who.body_entry, pace);
            let bytes = oxel_systems::state::encode(*b"FALL", 4, &row)?;
            crate::state::decode(&bytes)
        };
        assert_eq!(open(&sound)?.fall.as_ref(), Some(&sound));

        fn support(f: &mut Fall) -> &mut transfer::Support {
            f.support.as_mut().expect("the legs bear them")
        }
        type Spoils = (&'static str, fn(&mut Fall));
        let spoiled: [Spoils; 11] = [
            ("support nowhere", |f| support(f).offset[1] = f64::NAN),
            ("support before it began", |f| support(f).since = -1.),
            ("no heading", |f| f.control.yaw = f64::NAN),
            ("effort before it began", |f| f.control.since = -1.),
            ("effort for ever", |f| f.control.since = f64::INFINITY),
            ("air before it began", |f| f.control.air = -1.),
            ("more than all strength", |f| f.control.grasp = 1.5),
            ("neither side", |f| f.control.side = 0.),
            ("beyond a side", |f| f.control.side = -2.),
            ("more than stunned", |f| f.control.shock = 1.5),
            ("less than awake", |f| f.control.shock = -0.5),
        ];
        let opens = spoiled.into_iter().filter_map(|(what, spoil)| {
            let mut fall = sound.clone();
            spoil(&mut fall);
            let refused = open(&fall).is_err_and(|e| e.to_string().contains("invalid person"));
            (!refused).then_some(what)
        });
        assert_eq!(opens.collect::<Vec<_>>(), [""; 0]);
        Ok(())
    }
}

#[cfg(test)]
mod rises_tests;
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

    /// Arms at the sides of somebody pushed a thing over their chest up as soon as a hand could
    /// have got there.
    #[test]
    fn only_a_hand_that_is_on_it_pushes_a_thing_up() {
        let mut p = Person::new(Location::ZERO, 0.);
        let lies = Rot::from_rotation_x(-1.5).to_array();
        p.release(Location::new(0., 0.2, 0.), 0., [0.; 3], lies, [0.; 3]);
        let fall = p.fall.take().expect("they fall");
        let tree = fall.body.tree(&p);
        let hip = V::from(p.hip);
        let hands = [HandL, HandR].map(|j| tree.link[j as usize].joint);
        let chest = tree.link[Chest as usize].joint;
        let still = [Motion::ZERO; N];
        let mut push = |low: f64| {
            let middle = hip + V::new(chest.x, low + 0.1, chest.z);
            p.decks = vec![crate::Deck {
                at: p.origin.translated(middle.to_array()),
                boxes: vec![[[-0.8, -0.1, -0.8], [0.8, 0.1, 0.8]]],
                ..Default::default()
            }];
            let field = control::Field::new(&p, &Flat, 0., &fall.body, &tree, &still);
            let seen = free::look(&field, None, false, 0.);
            let pin = free::Pin {
                since: 1.,
                ..seen.expect("it is over them")
            };
            let all = free::presses(&field, &pin, 1.);
            let arms = all.iter().filter(|press| press.limb < 2);
            arms.map(|press| (press.goal.distance(hands[press.limb]), press.force.length()))
                .collect::<Vec<_>>()
        };
        let far = push(chest.y + 0.28);
        assert!(!far.is_empty(), "no arm is long enough");
        for (gap, force) in far {
            assert!(gap > 0.2 && force == 0., "{force} N from {gap} m away");
        }
    }

    /// A palm that turns away from the thing is not on it, however near the wrist is.
    #[test]
    fn a_hand_that_points_away_pushes_nothing() {
        let mut p = Person::new(Location::ZERO, 0.);
        let lies = Rot::from_rotation_x(-1.5);
        p.release(
            Location::new(0., 0.2, 0.),
            0.,
            [0.; 3],
            lies.to_array(),
            [0.; 3],
        );
        let mut fall = p.fall.take().expect("they fall");
        // Both elbows bent, each wrist over its shoulder, and the hands hanging down or held up.
        let [upper, fore] = [-1.92, 1.92].map(Rot::from_rotation_x);
        let still = [Motion::ZERO; N];
        let mut push = |hangs: bool| {
            let hand = Rot::from_rotation_x(if hangs { 0. } else { PI });
            for side in 0..2 {
                fall.body.turn[UpperArmL as usize + side] = upper.to_array();
                fall.body.turn[ForearmL as usize + side] = fore.to_array();
                fall.body.turn[HandL as usize + side] = hand.to_array();
            }
            let tree = fall.body.tree(&p);
            let wrist = tree.link[HandL as usize].joint;
            let middle = V::from(p.hip) + wrist + V::Y * 0.24;
            p.decks = vec![crate::Deck {
                at: p.origin.translated(middle.to_array()),
                boxes: vec![[[-0.8, -0.1, -0.8], [0.8, 0.1, 0.8]]],
                ..Default::default()
            }];
            let field = control::Field::new(&p, &Flat, 0., &fall.body, &tree, &still);
            let seen = free::look(&field, None, false, 0.);
            let pin = free::Pin {
                since: 1.,
                ..seen.expect("it is over them")
            };
            let all = free::presses(&field, &pin, 1.);
            let arms = all.iter().filter(|press| press.limb < 2);
            arms.map(|press| press.force.length()).collect::<Vec<_>>()
        };
        let [away, on] = [true, false].map(&mut push);
        assert!(away.len() == 2 && on.len() == 2, "{away:?} {on:?}");
        assert!(away.iter().all(|&force| force == 0.), "{away:?}");
        assert!(on.iter().all(|&force| force > 50.), "{on:?}");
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
        p.wet.top = p.hip[1] + 0.5;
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
        // The water carries them now, though the limbs still come round to the stroke.
        assert!(p.swims());
        // The host says that they still fall. So they do here, and do not swim on beside it.
        assert!(p.follow_fall(&joints, 0.5));
        assert!(p.fall.as_ref().is_some_and(|f| !f.supported()));
        assert!(!p.swims());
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
        // Then the same with a low deck at rest under their hands and chest, while the knees are
        // beside it.
        for (hz, deck) in [30, 60, 144]
            .into_iter()
            .flat_map(|hz| [(hz, false), (hz, true)])
        {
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
            if deck {
                p.decks.push(crate::Deck {
                    boxes: vec![[[-3., -0.2, 0.75], [3., 0.02, 3.]]],
                    ..crate::Deck::default()
                });
            }
            let mut on_deck = [0.; 2];
            let mut stages = std::collections::BTreeSet::new();
            let mut want = after.w + at.cross(after.v);
            let n = (240. / f64::from(hz)).ceil() as i32;
            let steps = n * hz;
            let h = 1. / f64::from(steps);
            let gravity = -V::Y * p.mass() * p.gravity * h;
            // All the way up, until the legs of a walker take over.
            let mut count = 0;
            while count < 8 * steps && p.fall.as_ref().is_some_and(|f| !f.supported()) {
                let before = p.clone();
                let was = (plate.impulse, plate.moment);
                let from = total(&p).1;
                p.meet(&mut plate, Location::ZERO, h);
                if p.fall.as_ref().is_none_or(|f| f.supported()) {
                    // Their first step on their legs counts no more.
                    (plate.impulse, plate.moment) = was;
                    p = before;
                    break;
                }
                stages.insert(p.fall.as_ref().expect("still down").control.effort as usize);
                if let Some(deck) = p.decks.first_mut() {
                    let [push, turn] = deck.take().map(V::from);
                    on_deck[usize::from(p.rises())] += push.length();
                    plate.impulse += push;
                    plate.moment += turn;
                }
                want += 0.5 * (from + total(&p).1).cross(gravity);
                count += 1;
            }
            let (end, to) = total(&p);
            let momentum = (end.v + plate.impulse).distance(after.v + gravity * f64::from(count));
            let moment = (end.w + to.cross(end.v) + plate.moment).distance(want);
            eprintln!(
                "{hz} Hz, momentum balance {momentum:.3e} N s, moment balance {moment:.3e} N m s \
                 after {count} steps, stages {stages:?}, {on_deck:.0?} N s on the deck"
            );
            assert!(count < 8 * steps && stages.contains(&(Effort::Stand as usize)));
            assert!(
                !deck || on_deck[1] > 50.,
                "the deck bore nothing: {on_deck:?}"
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
