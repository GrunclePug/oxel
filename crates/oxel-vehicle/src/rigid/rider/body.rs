//! The published sprung mass and inertia include a seated rider. Move that
//! mass within the assembly, or take it away entirely when the saddle is empty.
//! The fork and this motion share one change of coordinates at fixed momenta.
use super::*;

#[derive(Clone, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub(in crate::rigid) struct Body {
    pub(in crate::rigid) empty: bool,
    pub(in crate::rigid) displacement: Vec3,
    pub(super) velocity: Vec3,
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
    // Seated whole-body centre near the waist. The rider sits just off
    // centre to balance the asymmetric machine. Preserve a positive inertia
    // about the bare frame's own centre even for workshop edits to the mass.
    fn seated(build: &Build, mass: f64) -> Vec3 {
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

    pub(in crate::rigid) fn move_rider(&mut self, target: Vec3, dt: f64) {
        let Some(r) = &self.build.rider else { return };
        let mass = self.carries(r);
        let Some(s) = self.stance.as_deref_mut() else {
            return;
        };
        let body = &mut s.body;
        if body.empty {
            return;
        }
        // A finite stroke, speed and strength. Only the rider's relative
        // position is commanded. Neither angle nor rate of the frame is set.
        let lever = r.ways.trunk.high * mass;
        let rate = r.ways.trunk.quick / r.rights;
        let towards = sub(target, body.displacement);
        let accel = scale(sub(scale(towards, rate), scale(body.velocity, 2.)), rate);
        let limit = |v: Vec3, most: f64| scale(v, (most / norm(v).max(1e-12)).min(1.));
        let change = scale(limit(accel, r.trunk / lever), dt);
        body.velocity = limit(add(body.velocity, change), r.throws / lever);
        body.displacement = add(body.displacement, scale(body.velocity, dt));
        body.weigh(&self.build, mass);
        self.feels.swing = -body.angular[2];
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
