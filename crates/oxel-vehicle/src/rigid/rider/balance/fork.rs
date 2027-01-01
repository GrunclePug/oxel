//! From a desired course rate to the torque the rider can actually supply.
//! Angles below are rotations of the fork about its raked axis.
use super::*;

impl Vehicle {
    /// The front hub and axle move with the fork as well as the
    /// frame. The guide is parallel to the kingpin and the axle is
    /// perpendicular, so neither component includes slide or spin.
    /// Return both velocities in frame axes.
    pub(in crate::rigid) fn fork_motion(&self, i: usize) -> Option<[Vec3; 2]> {
        if i != 0 {
            return None;
        }
        let rate = self.stance.as_deref()?.fork;
        if rate == 0. {
            return None;
        }
        let w = &self.wheels[i];
        let turn = scale(w.mount.kingpin, rate);
        let arm = sub(w.local_position(), w.mount.pivot);
        Some([cross(turn, arm), turn])
    }
}

pub(super) struct Fork {
    along: Vec3,
    pub course: f64,
    /// Sideways travel of the patch opposite a change of course, m/rad.
    pub trail: f64,
    /// Change in roll moment per radian of front wheel course.
    pub couple: f64,
    pub rake: f64,
    pub twist: f64,
    inertia: f64,
    load: f64,
}

impl Fork {
    pub fn at(v: &Vehicle) -> Self {
        let w = &v.wheels[0];
        let axis = w.mount.kingpin;
        let axle = w.local_axle();
        // Measure the course along the grade. On a descent the
        // horizontal projection alone gives −atan(sin α tan φ)
        // with straight bars, pitch α and lean φ. The suspension
        // can also pitch the frame relative to the ground.
        let side = unit_or(cross(Y, v.forward()), X);
        let heading = v.wheels[..2]
            .iter()
            .find(|w| w.grounded)
            .map_or(v.forward(), |w| unit_or(cross(side, w.normal), v.forward()));
        let left = inverse(v.orientation, side);
        let way = inverse(v.orientation, heading);
        let course = (-dot(axle, way)).atan2(dot(axle, left));
        let hub = sub(w.local_position(), w.mount.pivot);
        let arm = cross(axis, hub);
        let inertia = 0.5 * w.inertia() + w.mass() * dot(arm, arm);
        let up = inverse(v.orientation, w.normal);
        let rim = v.moulds[0].support(axle, scale(up, -1.));
        let at = add(hub, add(rim, scale(up, w.deflection)));
        let along = unit_or(cross(axle, up), Z);
        let side = cross(up, along);
        let push = add(
            scale(up, w.normal_load),
            add(scale(along, w.tractive_force), scale(side, w.lateral_force)),
        );
        let spin = scale(axle, w.omega * w.inertia());
        let gyro = cross(inverse(v.orientation, v.angular_velocity), spin);
        // The tread turns with the wheel, but ploughing resistance acts
        // at the hub. Its lever can be on the other side of the stem.
        let radius = -dot(axle, cross(sub(at, hub), along));
        let tread = w.torque / radius.max(0.01);
        let hub_pull = w.tractive_force - tread;
        let plough = cross(sub(hub, at), scale(along, hub_pull));
        let load = dot(axis, sub(add(cross(at, push), plough), gyro));
        // Project the axle offset and the travel of the crown
        // onto that same plane.
        let up = axis[1].max(0.1);
        let axis_up = dot(axis, cross(way, left)).max(0.1);
        let offset = dot(arm, left);
        let trail = (-w.mount.tyre.core * dot(axis, way) - offset) / axis_up;
        let twist = trail * tread - arm[0] / up * hub_pull;
        Self {
            along: heading,
            course,
            trail,
            couple: trail * w.normal_load + radius * hub_pull,
            twist,
            rake: -axis[2] / up,
            inertia,
            load,
        }
    }

    /// A steering rate is a request. The hands must overcome the trail
    /// moment, fork flop and gyroscopic reaction before the wheel turns.
    /// The ordinary steering transport keeps the momentum of both bodies.
    pub fn turn(&self, v: &Vehicle, r: &Rider, course: f64, dt: f64) -> f64 {
        let w = &v.wheels[0];
        let steering = v.build.steering;
        let (left, forward) = course.sin_cos();
        let side = unit_or(cross(Y, v.forward()), X);
        let way = add(scale(side, left), scale(self.along, forward));
        let [x, y, z] = inverse(v.orientation, way);
        let [_, up, back] = w.mount.kingpin;
        let angle = x.atan2(z * up - y * back);
        let wanted = (angle - w.steer) / dt;
        let s = v.stance.as_deref().expect("a rider at the bars");
        let limit = r.ways.bars.torque;
        let hand = (self.inertia * (wanted - s.fork) / dt - self.load).clamp(-limit, limit);
        let rate = s.fork + (hand + self.load) * dt / self.inertia;
        let new = w.steer + rate.clamp(-steering.rate, steering.rate) * dt;
        new.clamp(-steering.lock, steering.lock)
    }
}

/// Speed from which the hands can stop short of a slip limit.
/// The patch moves by trail times the course rate, equivalent
/// to another lead time in addition to the stopping distance.
fn arriving(gap: f64, lead: f64, decel: f64) -> f64 {
    let paid = lead * decel;
    ((paid * paid + 2. * decel * gap.abs()).sqrt() - paid).copysign(gap)
}

/// The yaw rate a turn of the fork can add before the hands
/// bring it back in line. A spinning rear cannot quickly undo it.
#[derive(Default)]
struct Sweep {
    change: f64,
    yaw: f64,
    room: f64,
    share: f64,
}

impl Sweep {
    fn limit(&self, side: f64, angle: f64) -> f64 {
        if self.change <= 0. {
            return angle;
        }
        let room = (self.room - side * self.yaw).max(0.) / self.change;
        angle - side * self.share * (side * angle - room).max(0.)
    }
}

impl Ride {
    /// What fraction of the steering correction the front can carry.
    /// In steady pitch Nf (a+b) = b N − h X with total normal load N
    /// and drive X. On touchdown both N and X can briefly exceed the
    /// weight many times. Compare the two over the same interval.
    pub(super) fn purchase(&self, v: &Vehicle, r: &Rider, landing: bool) -> f64 {
        let now = v.wheels[0].normal_load;
        let weight = self.mass * self.g;
        let load = if landing {
            weight.max(now + v.wheels[1].normal_load)
        } else {
            weight
        };
        let lift = (self.drive * self.height() / (load * self.b)).clamp(0., 1.);
        let front = if landing {
            now * (weight / load)
        } else {
            // At most X = μ (W − Nf) can be sustained by the rear.
            // With Nf (a + b) = b W − h X, even that leaves a share
            // for the front. Keep aiming between crests for this much
            // of the load just felt. A landing uses the actual loads.
            let arm = (self.b - self.rear.grip * self.height()).max(0.);
            let floor = weight * arm / (self.a + arm);
            // The road can hold more than the engine delivers. Over
            // one bar movement the spinning wheel can also give back
            // its angular momentum in excess of rolling, R ∫X = ∫τ − ΔH.
            let rear = &v.wheels[1];
            let radius = (rear.mount.tyre.radius - rear.deflection).max(0.01);
            let extra = (rear.omega - self.speed / radius).max(0.);
            let stored = rear.inertia() * extra / (radius * r.ways.bars.feels);
            let axle = v.power.pulls().max(0.) / radius;
            let pull = (Self::pull(v, r) * self.mass).max(axle) + stored;
            let drive = (weight * self.b - self.height() * pull) / (self.a + self.b);
            // The first part of this load is already needed in
            // the bend. Reserve that much of the extra steering.
            let normal = weight * self.b / (self.a + self.b);
            let front = self.front_pull(self.bank, self.side_pull(self.bank));
            let bend = (front - normal * self.road.slope.tan()).abs();
            let floor = floor.max(drive - bend / self.front.grip.max(0.01));
            let mean = self.front.load;
            let falling = mean.min(now + lift * (now - mean));
            let returning = mean + lift * (now - mean).min(0.);
            let wheel = &v.wheels[0];
            let radius = (wheel.mount.tyre.radius - wheel.deflection).max(0.01);
            // Credit only the side force that even the full brake
            // request would leave in that contact's friction circle.
            let brake = v.braking * wheel.mount.brake / radius;
            let spent = brake / self.front.grip.max(0.01);
            let held = returning.min(floor);
            falling.max((held * held - spent * spent).max(0.).sqrt())
        };
        let needs = r.ways.bars.needs;
        let steers = ease(front * (self.a + self.b) / (needs * self.mass * self.g * self.b));
        // A last steer leaves yaw that the rear alone cannot take out.
        steers * ease((1. - lift) / needs)
    }

    fn sweep(&self, v: &Vehicle, r: &Rider, gap: f64, d: f64, yaw: f64) -> Sweep {
        // In yielding ground the front force turns with slip.
        // For a small angle α it changes by (k v + X) α. Rubber
        // on firm ground takes up the angle in the tread first.
        if !self.front.shear {
            return Sweep::default();
        }
        let bar = r.ways.bars;
        let torque = self.a * (self.front.stiff(self.v) * self.speed + self.front.pull).max(0.);
        let interval = bar.feels.max(gap.abs() / bar.swings);
        // Returning φ + T p to zero takes an impulse I d/(h T).
        // Allow the yaw that goes with it even on a straight run.
        let catch = self.a * self.roll * d / (self.time() * self.height().max(0.1) * self.yaw);
        // A jolt can spin a wheel for less than a sweep. Count
        // sustained slip, and release the limit as soon as it grips.
        let slip = v.wheels[1].patch_speed.slip.abs().min(self.rear.slip);
        let across = self.v * bar.hangs.tan();
        let spin = slip / slip.hypot(across).max(f64::EPSILON);
        Sweep {
            change: torque * interval / self.yaw,
            yaw,
            room: bar.turns + catch.abs(),
            share: spin * spin,
        }
    }

    pub(super) fn hands(&self, v: &Vehicle, r: &Rider, d: f64, yaw: f64) -> [f64; 2] {
        let bar = r.ways.bars;
        let steer = v.build.steering;
        let course = self.fork.course;
        let stops = [-steer.lock, steer.lock]
            .map(|stop| ((stop - course) / bar.feels).clamp(-steer.rate, steer.rate));
        // A rubber brush gives no more side thrust when steered
        // through a greater angle than the one that saturates it.
        // Leave enough room to straighten the fork on landing, even
        // if the first request to catch a fall would be full lock.
        let wheel = &v.wheels[0];
        let tyre = self.front;
        if tyre.load == 0. || bar.torque == 0. {
            return stops;
        }
        let across = self.across - self.height() * self.rate + self.a * self.turns;
        let way = across.atan2(self.v);
        let speed = self.v.hypot(across);
        let lead = self.fork.trail.max(0.) / speed;
        let inertia = self.fork.inertia.max(1e-6);
        let enough = tyre.lateral() / tyre.load.max(1.);
        let roll = self.bank - self.road.slope;
        let rolls = (wheel.patch_speed.hub + wheel.patch_speed.slip).abs();
        let moving = if tyre.camber > 0. {
            ease(self.speed / r.crawls)
        } else {
            1. - self.leg
        };
        let share = ease(rolls / self.v) * moving;
        let sweep = self.sweep(v, r, way - course, d, yaw);
        let [low, high] = [0, 1].map(|i| {
            let side = if i == 0 { -1. } else { 1. };
            let force = side * enough;
            let slip = tyre.angle(wheel, force, roll, speed, r);
            // Rubber returns slip speed divided by speed. Soil
            // already returns an angle. With a sticking tread the
            // rider still has to allow for error in lateral speed.
            let slip = if tyre.camber > 0. {
                slip.clamp(-1., 1.).asin()
            } else if tyre.shear {
                slip
            } else {
                slip + bar.drifts.atan2(speed).copysign(force)
            };
            let slip = sweep.limit(side, slip);
            let gap = way + slip - course;
            let moment = (bar.torque - self.fork.load * gap.signum()).max(0.);
            let safe = arriving(gap, lead, moment / inertia).clamp(stops[0], stops[1]);
            stops[i] + share * (safe - stops[i])
        });
        [low, high.max(low)]
    }
}

#[test]
fn trail_and_stopping_travel_together_exhaust_the_angle() {
    for gap in [-0.5, -0.05, 0., 0.04, 0.3] {
        let u = arriving(gap, 0.03, 170.);
        assert!((0.03 * u + u * u.abs() / 340. - gap).abs() < 1e-12);
    }
}

#[test]
fn straight_bars_are_straight_on_a_descent_too() {
    let mut bike = Vehicle::new(crate::fleet::motorcycle());
    let rider = bike.build.rider.unwrap();
    for pitch in [-0.24, 0., 0.21] {
        for roll in [-0.5, 0., 0.5] {
            bike.orientation = compose(turn(X, pitch), turn(Z, roll));
            bike.sync_wheels();
            bike.wheels[0].grounded = true;
            bike.wheels[0].normal = rotate(turn(X, pitch), Y);
            for angle in [0., -0.14, 0.19] {
                bike.wheels[0].steer = angle;
                let fork = Fork::at(&bike);
                let target = fork.turn(&bike, &rider, fork.course, 1. / 240.);
                assert!((target - angle).abs() < 1e-12);
                if angle == 0. {
                    assert!(fork.course.abs() < 1e-12);
                } else {
                    assert!(fork.course * angle > 0.);
                }
            }
        }
    }
}

#[test]
fn leave_room_to_undo_the_yaw_of_the_front_impulse() {
    let mut sweep = Sweep {
        change: 2.,
        yaw: 0.5,
        room: 0.75,
        share: 1.,
    };
    assert_eq!(sweep.limit(1., 0.25), 0.125);
    assert_eq!(sweep.limit(-1., -0.25), -0.25);
    sweep.yaw = -1.;
    assert_eq!(sweep.limit(-1., -0.25), 0.);
    assert_eq!(sweep.limit(1., 0.25), 0.25);
    sweep.share = 0.5;
    assert_eq!(sweep.limit(-1., -0.25), -0.125);
    assert_eq!(Sweep::default().limit(1., 0.25), 0.25);
}
