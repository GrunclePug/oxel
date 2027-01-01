//! The published sprung mass and inertia include a seated rider. Move that
//! mass within the assembly, or take it away entirely when the saddle is empty.
//! The fork and this motion share one change of coordinates at fixed momenta.
//!
//! Between them and the machine are the saddle, two legs and two arms, which bear only so
//! much. Up on the pegs their knees let the machine come up under them.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Body {
    pub(in crate::rigid) empty: bool,
    pub(in crate::rigid) displacement: Vec3,
    pub(super) velocity: Vec3,
    /// How fast the machine moved where they are on it when they last pushed off from it, in
    /// the axes of the world.
    was: Option<Vec3>,
    /// The push of the machine for each kg of theirs that they brace themselves for, in frame
    /// axes.
    felt: Vec3,
    /// It got away from under them faster than their hands could hold.
    torn: bool,
    #[serde(skip)]
    change: CoatLoad,
    #[serde(skip)]
    pub(in crate::rigid) linear: Vec3,
    #[serde(skip)]
    pub(in crate::rigid) angular: Vec3,
}

impl CoatLoad {
    fn point(&mut self, [x, y, z]: Vec3, kg: f64) {
        self.kg += kg;
        self.first = add(self.first, scale([x, y, z], kg));
        for (i, product) in [x * x, y * y, z * z, x * y, y * z, z * x]
            .into_iter()
            .enumerate()
        {
            self.second[i] += kg * product;
        }
    }
}

impl Body {
    /// Somebody who was there, as an older save has them.
    pub(super) fn at(empty: bool, displacement: Vec3, velocity: Vec3) -> Self {
        Self {
            empty,
            displacement,
            velocity,
            ..Self::default()
        }
    }

    // Seated whole-body centre near the waist. The rider sits just off
    // centre to balance the asymmetric machine. Preserve a positive inertia
    // about the bare frame's own centre even for workshop edits to the mass.
    pub(super) fn seated(build: &Build, mass: f64) -> Vec3 {
        let frame = &build.body;
        let at = [-0.012, 0.21, -0.14];
        let inertia = frame.inertia.into_iter().fold(f64::INFINITY, f64::min);
        let limit = 0.8 * inertia * (1. / mass - 1. / frame.mass);
        scale(at, (limit / dot(at, at)).sqrt().min(1.))
    }

    pub(super) fn weigh(&mut self, build: &Build, mass: f64) {
        let origin = Self::seated(build, mass);
        let at = add(origin, self.displacement);
        self.change = CoatLoad::default();
        self.change.point(origin, -mass);
        if !self.empty {
            self.change.point(at, mass);
        }
        self.linear = scale(self.velocity, mass);
        self.angular = cross(at, self.linear);
    }

    pub(in crate::rigid) fn rest(&mut self) {
        self.was = None;
        self.velocity = [0.; 3];
        self.linear = [0.; 3];
        self.angular = [0.; 3];
    }
}

impl Vehicle {
    pub(in crate::rigid) fn body_load(&self) -> CoatLoad {
        let mut load = self.body_coat;
        if let Some(s) = self.stance.as_deref() {
            let change = &s.body.change;
            load.kg += change.kg;
            load.first = add(load.first, change.first);
            for (value, delta) in load.second.iter_mut().zip(change.second) {
                *value += delta;
            }
        }
        load
    }

    /// Separate the two masses at dismount, before the next tyre step.
    pub fn release_rider(&mut self) {
        self.seat_rider(true);
    }

    pub(in crate::rigid) fn seat_rider(&mut self, empty: bool) {
        let Some(rider) = &self.build.rider else {
            return;
        };
        let mass = self.carries(rider);
        let Some(s) = self.stance.as_deref_mut() else {
            return;
        };
        if s.body.empty != empty {
            self.feels = Feels::default();
            s.stow();
            s.body = Body {
                empty,
                ..Body::default()
            };
            s.body.weigh(&self.build, mass);
        }
    }

    /// The machine moves on from here with them on it.
    pub(in crate::rigid) fn bear_rider(&mut self) {
        let Some(r) = &self.build.rider else { return };
        let mass = self.carries(r);
        let [_, now] = self.rider_moves(mass);
        if let Some(s) = self.stance.as_deref_mut() {
            s.body.was = (!s.body.empty).then_some(now);
        }
    }

    /// Where their middle is from the frame, and how fast the machine moves there. In the axes
    /// of the world.
    fn rider_moves(&self, mass: f64) -> [Vec3; 2] {
        let at = self
            .stance
            .as_deref()
            .map_or([0.; 3], |s| s.body.displacement);
        let at = rotate(self.orientation, add(Body::seated(&self.build, mass), at));
        [at, add(self.velocity, cross(self.angular_velocity, at))]
    }

    pub(in crate::rigid) fn move_rider(&mut self, target: Vec3, dt: f64) {
        let Some(r) = &self.build.rider else { return };
        let mass = self.carries(r);
        let trunk = r.ways.trunk;
        let share = 1. + mass / (self.mass() - mass).max(mass);
        let [_, now] = self.rider_moves(mass);
        let way = self.orientation;
        let up = inverse(way, [0., self.gravity, 0.]);
        let Some(s) = self.stance.as_deref_mut() else {
            return;
        };
        let body = &mut s.body;
        if body.empty {
            return;
        }
        // What the machine did to them since then, as long as they went along with it.
        let shove = match body.was {
            Some(was) => add(inverse(way, scale(sub(now, was), 1. / dt)), up),
            None => {
                body.felt = up;
                up
            }
        };
        body.felt = add(
            body.felt,
            scale(sub(shove, body.felt), (dt / trunk.braces).min(1.)),
        );
        // They lean aside from the hips. The knees at the tank take them along with it.
        let lever = trunk.high * mass;
        let limit = |x: f64, most: f64| x.clamp(-most, most);
        let rate = trunk.quick;
        let aside = rate * (rate * (target[0] - body.displacement[0]) - 2. * body.velocity[0]);
        body.velocity[0] += limit(aside, r.trunk / lever) * dt;
        body.velocity[0] = limit(body.velocity[0], r.throws / lever);
        body.displacement[0] += body.velocity[0] * dt;
        // Knees and elbows are springs that they set. What they do not hold goes into their own
        // motion against the machine.
        // Where they weigh little they stretch their legs slowly, or they would jump off and take
        // the machine along.
        let light = (self.gravity / STANDARD_GRAVITY).min(1.).sqrt();
        let knees = trunk.knees * if target[1] > 0. { light } else { 1. };
        let springs = [
            (1, knees, [-trunk.pulls, trunk.legs]),
            (2, trunk.elbows, [-trunk.arms, trunk.arms]),
        ];
        for (k, rate, [least, most]) in springs {
            let holds = body.felt[k]
                + rate
                    * (rate * (target[k] - body.displacement[k])
                        - 2. * trunk.damped * body.velocity[k]);
            let holds = holds.clamp(least / mass, most / mass);
            body.velocity[k] += share * (holds - shove[k]) * dt;
            body.displacement[k] += body.velocity[k] * dt;
        }
        // The saddle is below their hips, and a trunk that folds over the tank brings their
        // middle down between the two. Their arms are only so long.
        let [_, down, _] = r.fold(body.displacement[2].max(0.));
        let ends = [
            (1, [-down, trunk.tall]),
            (2, [-trunk.reaches, trunk.reaches]),
        ];
        for (k, [low, high]) in ends {
            let beyond = body.displacement[k] - body.displacement[k].clamp(low, high);
            if beyond == 0. {
                continue;
            }
            let saddle = k == 1 && beyond < 0.;
            // Ahead of them is the tank, unless it stands on its nose.
            let holds = if k == 2 && beyond > 0. {
                trunk.grips.max(trunk.tank * up[1] / self.gravity)
            } else {
                trunk.grips
            };
            body.torn |= !saddle && body.velocity[k].abs() > holds;
            body.displacement[k] -= beyond;
            body.velocity[k] = 0.;
        }
        body.weigh(&self.build, mass);
        self.feels.swing = -body.angular[2];
    }
}

impl Rider {
    /// Turning the trunk about the hips advances its weight by Δsin times
    /// the arm and lowers it by −Δcos times that arm. The hips travel only
    /// the rest of the way. At the back of the saddle they can sit upright.
    pub(super) fn fold(&self, along: f64) -> [f64; 3] {
        let trunk = self.ways.trunk;
        let start = self.ways.seat.stoops;
        let end = trunk.tucks.max(start);
        let sine = (start.sin() + along / trunk.high).clamp(0., end.sin());
        let angle = sine.asin();
        let ahead = trunk.high * (sine - start.sin());
        let down = trunk.high * (start.cos() - angle.cos()).max(0.);
        [along - ahead, down, angle - start]
    }

    /// Share a rise of the hips between lifting the rider's weight
    /// and turning the trunk forward. For a given rise of the weight
    /// spend at most as much travel folding as lifting.
    pub(super) fn bending(&self, rise: f64) -> f64 {
        let trunk = self.ways.trunk;
        let start = self.ways.seat.stoops;
        let cosine = start.cos() - rise.max(0.) / trunk.high;
        let angle = cosine.clamp(0., 1.).acos().min(trunk.tucks);
        (trunk.high * (angle.sin() - start.sin())).clamp(0., trunk.folds)
    }

    /// With room over the tank, the hips slide ahead after an ordinary
    /// bend. Otherwise fold just far enough that the hips clear it. For
    /// trunk angle θ and tank slope c, the clearance gained by bending
    /// is h times the fall in cos θ − c sin θ.
    pub(super) fn pose(&self, rise: f64, along: f64, walking: f64) -> [f64; 3] {
        let trunk = self.ways.trunk;
        // Standing up on the boots lets the hips move ahead at
        // the same time as the shoulders, from the first lift.
        let folds = trunk.folds + walking * (self.bending(rise) - trunk.folds);
        if along <= folds {
            return self.fold(along);
        }
        let s = self.ways.seat.stoops;
        let c = trunk.clears;
        let air = s.cos() - c * s.sin() - (c * along - rise) / trunk.high;
        let angle = (air / c.hypot(1.)).clamp(-1., 1.).acos() - c.atan();
        let ahead = trunk.high * (angle.min(trunk.tucks).sin() - s.sin());
        let fold = ahead.max(folds).min(along);
        let [hip, down, bend] = self.fold(fold);
        [along - fold + hip, down, bend]
    }

    /// Least rise of the rider's mass centre that still clears the tank.
    pub(super) fn over_tank(&self, along: f64) -> f64 {
        let [hip, down, _] = self.fold(along);
        (self.ways.trunk.clears * hip - down).max(0.)
    }
}

impl Vehicle {
    /// Where the hips of the rider are from the middle of the saddle, in frame axes, and how
    /// much farther than usual the trunk folds ahead, rad. Weight goes ahead and back with the
    /// trunk first, and then with the hips.
    pub fn hips(&self) -> (Vec3, f64) {
        let (Some(s), Some(r)) = (self.stance.as_deref(), &self.build.rider) else {
            return ([0.; 3], 0.);
        };
        let [_, rise, along] = s.body.displacement;
        let [hip, down, bend] = r.pose(rise, along, self.feels.walks);
        // Some of that bend already goes into keeping both hands on the
        // grips and ducking from the wind in the ordinary seated pose.
        let how = r.ways.seat;
        let stoop = how.ducks * self.speed().min(how.fast)
            + how.follows * self.wheels[0].steer.abs()
            + (1. - s.person.scale()).max(0.) * how.reaches;
        ([s.shift, rise + down, hip], bend - stoop.min(bend.max(0.)))
    }
}

impl Body {
    /// How hard the machine presses them forward for each kg, m/s². Uphill it does so too.
    pub(super) fn shoves(&self) -> f64 {
        self.felt[2]
    }
}

impl Stance {
    /// Something tore their hands from the bars. Whoever moves people takes them off now.
    pub fn torn(&self) -> bool {
        self.body.torn
    }
}

impl Stance {
    /// Displacement of the rider's centre from the seated pose, in frame axes.
    pub fn rider_offset(&self) -> Vec3 {
        self.body.displacement
    }
}

impl Vehicle {
    /// Velocity at the rider's mass centre in world axes. Include the
    /// stroke of the legs and body relative to the machine.
    pub fn rider_velocity(&self) -> Vec3 {
        let Some(s) = self.stance.as_deref() else {
            return self.velocity;
        };
        let Some(rider) = &self.build.rider else {
            return self.velocity;
        };
        let origin = Body::seated(&self.build, self.carries(rider));
        let arm = rotate(self.orientation, add(origin, s.body.displacement));
        add(
            self.velocity,
            add(
                cross(self.angular_velocity, arm),
                rotate(self.orientation, s.body.velocity),
            ),
        )
    }

    /// Separate at a collision. The collision solver has just delivered
    /// the external impulse to the combined system. Give the rider their
    /// departing momentum and leave the rest on the frame. The torso was
    /// modelled as a point mass on the frame until this instant.
    pub fn eject_rider(&mut self, velocity: Vec3) {
        let Some(r) = &self.build.rider else { return };
        let Some(s) = self.stance.as_deref().filter(|s| !s.body.empty) else {
            return;
        };
        let mass = self.carries(r);
        let at = add(Body::seated(&self.build, mass), s.body.displacement);
        let delta = scale(sub(self.rider_velocity(), velocity), mass);
        let point = add(self.position, rotate(self.orientation, at));
        self.side_stand(false);
        self.release_rider();
        self.apply_impulse_at_point(delta, point);
    }
}

impl Stance {
    /// Relative speed of the seated pelvis. The upper body can move
    /// laterally while the hips rise and move along the saddle.
    pub fn saddle_velocity(&self) -> Vec3 {
        [0., self.body.velocity[1], self.body.velocity[2]]
    }
}
