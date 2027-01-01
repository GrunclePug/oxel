//! Pitch about the driven wheel. Only the boot at the right peg can
//! press the rear pedal. The rider's hands have nothing to do with it.
use super::*;
use oxel_burn::gears::AXLE;

/// With the present pitch moment P − Wz held up to the change
/// at τ, continue θ and its rate into the new stiffness K₂. Set
/// P₂ − Wz + K₂ θ(τ) + √(JK₂) θ′(τ) to zero. Here s = √(JK) θ′(0),
/// a = √(K₂/K), x = τ √(K/J) and left = Wz − P₂. Factor out exp(x)
/// so the answer stays finite even if the crank is never caught.
/// No relief is credited unless the later pull allows a release.
fn relief(s: f64, left: f64, a: f64, x: f64) -> f64 {
    let used = -(-x).exp_m1();
    let q = 1. - used;
    let spare = left - s * a * (q + a * used);
    if spare <= 0. {
        return 0.;
    }
    let den = a * used * (1. + q + a * used);
    if den == 0. {
        f64::MAX
    } else {
        2. * q * spare / den
    }
}

impl Vehicle {
    /// The mass of the rider and fork has moved since the decision.
    /// Check the direction of the pitch again at the instant of the
    /// wheel impulse. If the nose has turned, leave the pedal off.
    pub(in crate::rigid) fn rear_pedal(&mut self, request: f64) -> f64 {
        let left = unit_or(cross(self.wheels[1].normal, self.forward()), X);
        if dot(self.angular_velocity, left) >= 0. {
            return 0.;
        }
        self.stance.as_deref_mut().expect("a rider").pedal = request;
        request
    }
}

impl Ride {
    pub(super) fn cover(&self, v: &Vehicle, r: &Rider, target: &mut Vec3, leg: &mut Leg) {
        let rear = &v.wheels[1];
        if !rear.grounded || v.feels.gas <= 0. {
            return;
        }
        let up = rear.normal;
        let left = unit_or(cross(up, v.forward()), X);
        let ahead = cross(left, up);
        let radius = rear.mount.tyre.radius - rear.deflection;
        let arm = sub(v.center_of_mass(), rear.position);
        let z = dot(arm, ahead);
        let y = dot(arm, up);
        if z <= 0. || y <= 0. || up[1] <= 0. || radius <= 0. {
            return;
        }
        let load = self.mass * self.g * up[1];
        let holds = load * self.rear.grip;
        // To lift a boot from a bend it takes more than the
        // effort of a hard push. The *drive* in this ratio has to
        // be able to lift the front. Allow for the current shaft
        // torque too: a spinning crank can briefly give more.
        let axle = rotate(v.orientation, rear.local_axle());
        let shaft = rear.omega - dot(v.angular_velocity, axle);
        let torque = v.power.pull.torque(shaft).max(0.);
        let asks = self.mass * Self::pull(v, r);
        let likely = asks.min(holds) * (y + radius);
        let now = torque + y * (torque / radius).min(holds);
        let full = self.mass * Self::expect(v, r);
        let risky = full.min(holds) * (y + radius) > load * z;
        // Keep the inside foot at the contact while it can
        // carry the turn. A light front tyre is still on the
        // ground. As soon as it leaves or the leg runs out of
        // speed, bring that boot to the pedal.
        let inside = v.feels.aims < -r.ways.feet.turns
            && self.bank - self.road.level < -r.tips
            && self.speed < r.dabs
            && v.wheels[0].grounded;
        leg.peg = !inside && risky && likely.max(now) > load * z;
        // Move over the tank from the first demand for a pull capable
        // of lifting the nose. The same stroke must be credited in full
        // even if a bump or the first pull has left the rider farther back.
        let trunk = r.ways.trunk;
        let over = trunk.over.min(trunk.reaches);
        let low = [target[0], r.over_tank(over).min(trunk.tall), over];
        // A ramp calls for bent knees. Having the pedal covered
        // alone is no reason to sit down as the rear wheel climbs it.
        let lifted = rear.tractive_force * (y + radius) > load * z;
        let stance = v.stance.as_deref().expect("somebody rides");
        let uneven = stance.ahead.landing()
            || stance
                .ahead
                .climbing(r.ways.ledge.sees * self.speed, self.a + self.b);
        if risky && (!uneven || lifted) {
            *target = low;
        }
        let rises = -dot(v.angular_velocity, left);
        if v.wheels[0].grounded || rises <= 0. || v.feet()[1] > 0. {
            return;
        }

        // Solve for the largest shaft torque t the rider can leave after
        // pressing. With hub drag d/r and wheel inertia I, pull X is the
        // lesser of (t - d)/(r + I/Mr) and what the loaded tyre can hold.
        if torque <= 0. {
            return;
        }
        let rho = radius + rear.inertia() / (self.mass * radius);
        // The hub accelerates at X/M − g sin(grade). The grade enters
        // through spin acceleration, not as a second pitch moment.
        let grade = self.g * ahead[1];
        let drag = (rear.torque - radius * rear.tractive_force).max(0.);
        let d = drag - rear.inertia() * grade / radius;
        let drive = ((torque - d) / rho).min(holds).max(0.);

        // Give the body all the benefit of its remaining stroke before
        // asking for anything at the pedal.
        // First fold the trunk fully over the tank, low enough to
        // clear it. Even then credit all the remaining travel of the
        // hips before asking the right foot to help.
        let at = stance.rider_offset();
        let [hips, down, _] = r.fold(over);
        if at[2] < over - hips || at[1] > low[1] + down {
            return;
        }
        let stroke = sub(low, at);
        let reach = scale(rotate(v.orientation, stroke), v.carries(r) / self.mass);
        let z = z + dot(reach, ahead);
        let y = y + dot(reach, up);
        // The nose-up moment including spin is D = t + yX - Wz.
        // As the nose rises, y' = z and z' = -y per radian. Thus
        // D' = Xz + Wy = K. Vertical acceleration adds Mz² to J.
        // D + √(JK) θ' = 0 is the boundary of a recoverable rise.
        let k = drive * z + load * y;
        let inertia = v.build.body.inertia[0] + self.mass * z * z;
        if k <= 0. {
            return;
        }
        let rising = (k * inertia).sqrt() * rises;
        let mut allow = load * z - rising;

        // The launch torque lasts only until the driven wheel catches
        // the crank. Then its reflected inertia takes part of the pull.
        let gears = &v.build.gears;
        let engine = &v.build.engine;
        let motor = &v.power.drive;
        let ratio = motor.ratio(gears, false);
        if ratio > 0. && drive > 0. {
            // Shaft speed rises with road speed plus the deformation
            // of the tread. At lock the torque not yet taken by the
            // patch can also be turning the wheel under the rider.
            // A threshold in the clutch starts the plates moving.
            // The crank still has to meet the wheel. Until that
            // happens, count the torque to spin the wheel as pull
            // on the frame, too.
            let gap = (motor.crank / ratio - shaft).max(0.);
            let mut rolls = (drive / self.mass - grade) / radius;
            let stretch = if self.rear.shear {
                self.rear.slip / self.rear.slip.hypot(self.v)
            } else {
                Rubber::strain(drive / load, self.rear.grip) / rear.mount.tyre.pulls
            }
            .min(1.);
            let mut distance = gap * (1. - stretch);
            if motor.locked {
                let surge = (torque - rear.torque) / rear.inertia();
                if surge * (1. - stretch) > rolls {
                    distance = gap;
                    rolls = surge;
                }
            }
            let until = distance / rolls.max(f64::MIN_POSITIVE);
            let loss = AXLE * gears.coupling.keeps;
            let pull = motor.motor.torque(engine, motor.crank) * ratio * loss;
            let reflected = engine.inertia * ratio * ratio * loss / (self.mass * radius);
            let hill = self.mass * grade;
            let later = ((pull - d + reflected * hill) / (rho + reflected)).clamp(0., holds);
            let after = pull - reflected * (later - hill) + y * later;
            let softer = later * z + load * y;
            if softer > 0. {
                let x = until * (k / inertia).sqrt();
                let tail = relief(rising, load * z - after, (softer / k).sqrt(), x);
                if tail >= torque + y * drive - allow {
                    return;
                }
                allow += tail;
            }
        }
        let rolling = (rho * allow + y * d) / (rho + y).max(0.1);
        let spinning = allow - y * holds;
        leg.pedal = (torque - rolling.max(spinning)).clamp(0., rear.mount.brake);
        if leg.pedal > 0. {
            *target = low;
            leg.peg = true;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_systems::ground::{Ground, Surface};

    #[test]
    fn a_change_in_pull_also_changes_pitch_stiffness() {
        // In units with J = K = 1, continue the launch motion to
        // x, then examine the growing mode of the new motion.
        for a in [0.8, 1., 1.2] {
            let (s, left) = (0.2, 0.6);
            for x in [0.01, 0.3, 1.5] {
                let moment = relief(s, left, a, x) - s;
                let pitch = s * x.sinh() + moment * (x.cosh() - 1.);
                let rate = s * x.cosh() + moment * x.sinh();
                assert!((a * a * pitch + a * rate - left).abs() < 1e-12);
            }
            assert_eq!(relief(s, 0., a, 0.), 0.);
            assert_eq!(relief(s, left, a, f64::INFINITY), 0.);
        }
    }

    struct Witness {
        material: u32,
        pedal: f64,
    }
    impl Ground for Witness {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface {
                material: self.material,
                ..Surface::default()
            }
        }
    }
    impl Road for Witness {
        fn turns(&mut self, v: &Vehicle, dt: f64) {
            if v.stance.as_ref().unwrap().on_pedal() {
                let r = v.build.rider.unwrap();
                let over = r.ways.trunk.over.min(r.ways.trunk.reaches);
                let [hip, _, _] = r.fold(over);
                assert!(v.stance.as_ref().unwrap().rider_offset()[2] > over - hip);
                assert_eq!(v.feet()[1], 0.);
                assert!(!v.wheels[0].grounded && v.wheels[1].grounded);
                assert!(!v.pressed && v.braking == 0.);
                let left = unit_or(cross(v.wheels[1].normal, v.forward()), X);
                assert!(dot(v.angular_velocity, left) < 0.);
                self.pedal += dt;
            }
        }
    }

    #[test]
    fn a_right_boot_carrying_the_bend_stays_down_until_lift() {
        let ground = Witness {
            material: 0,
            pedal: 0.,
        };
        let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &ground);
        let r = v.build.rider.unwrap();
        v.feels.aims = -1.;
        for w in &mut v.wheels[..2] {
            w.grounded = true;
            w.normal = Y;
        }
        let falls = v.topples(v.gravity);
        let mut ride = Ride::feel(&mut v, &r, &ground, 1. / 240., &falls);
        ride.rear.grip = 1.2;
        ride.bank = -2. * r.tips;
        ride.speed = 0.75 * r.dabs;
        for (gas, grounded, peg) in [
            (1., true, false),
            (1., false, true),
            (r.effort, false, false),
        ] {
            v.feels.gas = gas;
            v.wheels[0].grounded = grounded;
            let mut leg = Leg::default();
            let mut target = [0.; 3];
            ride.cover(&v, &r, &mut target, &mut leg);
            assert_eq!(leg.peg, peg);
            assert_eq!(leg.pedal, 0.);
        }
    }

    #[test]
    fn an_open_clutch_or_a_boot_off_the_peg_precludes_the_pedal() {
        let ground = Witness {
            material: 0,
            pedal: 0.,
        };
        let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &ground);
        let rider = v.build.rider.unwrap();
        v.feels.gas = 1.;
        v.wheels[0].grounded = false;
        v.wheels[1].grounded = true;
        v.wheels[1].normal = Y;
        v.angular_velocity = scale(X, -2.);
        let falls = v.topples(v.gravity);
        let mut ride = Ride::feel(&mut v, &rider, &ground, 1. / 240., &falls);
        ride.rear.grip = 1.2;
        v.power.pull = Default::default();
        let mut target = [0., 0.2, -0.2];
        let mut leg = Leg::default();
        ride.cover(&v, &rider, &mut target, &mut leg);
        assert_eq!(leg.pedal, 0.);
        assert!(leg.peg);
        assert_eq!(target[2], rider.ways.trunk.over);
        assert_eq!(target[1], rider.over_tank(target[2]));
        v.power.pull.torque = 1_000.;
        // The front has lifted but the rider is still sitting back.
        ride.cover(&v, &rider, &mut target, &mut leg);
        assert_eq!(leg.pedal, 0.);
        v.stance.as_mut().unwrap().body.displacement = target;
        v.stance.as_mut().unwrap().feet[1].out = 1.;
        ride.cover(&v, &rider, &mut target, &mut leg);
        assert_eq!(leg.pedal, 0.);
        v.stance.as_mut().unwrap().feet[1].out = 0.;
        v.angular_velocity = scale(X, 0.1);
        ride.cover(&v, &rider, &mut target, &mut leg);
        assert_eq!(leg.pedal, 0.);
    }

    #[test]
    fn only_a_rising_wheelie_calls_for_the_rear_pedal() {
        for hz in [30, 60, 144] {
            for (material, speed, gas, steer, catch) in [
                (0, 0., 1., 0., true),
                (0, 0., 0.5, 0., false),
                (1, 0., 1., 0., false),
                (1, 2., 0.15, 0.9, false),
                (1, 7., 1., 0.7, false),
            ] {
                let mut road = Witness {
                    material,
                    pedal: 0.,
                };
                let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &road);
                let dt = 1. / f64::from(hz);
                if speed > 0. {
                    v.velocity = scale(Z, speed);
                    for w in &mut v.wheels {
                        w.omega = speed / (w.mount.tyre.radius - w.deflection);
                    }
                    v.sync_wheels();
                } else {
                    for _ in 0..hz {
                        v.step(
                            dt,
                            Controls {
                                brake: true,
                                ..Controls::default()
                            },
                            &mut road,
                        );
                    }
                }
                let input = Controls {
                    throttle: gas,
                    steer,
                    tyre: TyreKind::AllTerrain,
                    ..Controls::default()
                };
                let mut across = 0_f64;
                for _ in 0..2 * hz {
                    v.step(dt, input, &mut road);
                    across = across.max(v.wheels[1].patch_speed.lateral.abs());
                }
                assert_eq!(
                    road.pedal > 0.,
                    catch,
                    "{hz} Hz, {material}, {gas}, {steer}, {} s",
                    road.pedal
                );
                if speed > 5. {
                    assert!(across > 0.1, "no slide, only {across} m/s");
                }
            }
        }
    }
}
