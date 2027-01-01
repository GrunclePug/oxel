//! Axle mechanics for distant traffic.
use super::*;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum Detail {
    #[default]
    Full,
    Far,
}
impl Vehicle {
    pub fn detail(&self) -> Detail {
        if self.distant {
            Detail::Far
        } else {
            Detail::Full
        }
    }
    /// Whether the vehicle can travel on a single support plane. Water,
    /// gaps and abrupt terrain are also checked with the road at step time.
    pub fn can_simplify(&self) -> bool {
        self.carriage.is_none()
            && self.build.rider.is_none()
            && !self.fallen
            && !self.chassis_grounded
            && self.up()[1] > 0.
            && (self.wheels.iter().all(|w| w.grounded)
                || self.velocity == [0.; 3] && self.angular_velocity == [0.; 3])
    }
    /// Reduce a pair of tyres to the contact at the middle of their axle.
    /// Refuse the step *before* advancing any state if the plane cannot
    /// support the vehicle. The full solver then owns the entire interval.
    pub(super) fn far(&mut self, h: f64, input: Controls, road: &impl Road) -> Option<Reaction> {
        if road.obstacles().is_some_and(|(origin, solids)| {
            solids.near(
                origin.translated(self.position),
                self.build.reach() + h * self.speed(),
            )
        }) {
            return None;
        }
        let build = &self.build;
        let gravity = road.gravity();
        let forward = self.forward();
        let speed = dot(self.velocity, forward);
        // Locking one axle is an intentional skid. Keep the independent
        // rotors until the tread can actually roll again.
        let hands = self.drives(input);
        let input = hands.controls;
        if input.handbrake && speed.abs() > contact::REST {
            return None;
        }
        let mass = self.mass();
        let height = build.height();
        let driven = || {
            build
                .axles
                .iter()
                .filter(|a| a.pulls(input.four_wheel_drive))
                .flat_map(|a| a.all())
        };
        let (hands, limits_spin) = self.loose_help(hands, driven());
        let rate = build.steering.rate * h;
        let bites = (h / build.aids.bites.max(h)).min(1.);
        let braking =
            self.braking + (f64::from(hands.controls.brake) - self.braking).clamp(-bites, bites);
        let Axles {
            patches,
            normal,
            centre,
            weight,
            mut carrier,
            bend,
        } = self.axles(road, hands, braking, h, gravity)?;
        let momentum = self.linear_momentum();
        self.gravity = gravity;
        self.braking = braking;
        self.pressed = input.brake || input.handbrake;
        let up = unit_or(normal, Y);
        // Parallel transport the previous heading onto the new plane.
        // Reapplying a slope to the horizontal yaw would steer a parked
        // vehicle a little farther downhill on every call.
        let was = self.up();
        let [x, y, z] = cross(was, up);
        let aligned = normalized(compose([x, y, z, 1. + dot(was, up)], self.orientation));
        let nose = rotate(aligned, Z);
        let mut around = power::Around {
            air: self.air,
            wheels: carrier.omega / carrier.count,
            dries: build.aids.dries,
            idle_release: build.aids.idle_release,
            unhurried: input.help.shifts(input.keys, &build.aids),
            eases: hands.eases,
            bears: hands.bears,
            ..Default::default()
        };
        let air = sub(self.velocity, self.air.wind);
        let wind = 0.5 * self.air.density() * norm(air) * build.body.areas[2];
        let drag = -wind * dot(air, nose) / (1. + h * wind / mass);
        let force = -mass * gravity * nose[1] + drag;
        // The rim can pass through the traction controller's whole
        // working range before the body has moved a tyre width. Resolve
        // that feedback on the shaft, keeping the same ground reading.
        let controlled = limits_spin && carrier.loose;
        let steps = if controlled {
            (h / MAX_STEP).ceil() as usize
        } else {
            1
        };
        let dt = h / steps as f64;
        let mut moving = speed;
        let mut thrust = 0.;
        for _ in 0..steps {
            self.power.step(hands.controls, around, dt);
            let (rim, pull);
            [moving, rim, pull] = carrier.advance(moving, mass, force, self.power.pull, dt);
            thrust += pull;
            carrier.mismatch = 0.;
            carrier.omega = rim * carrier.inv_radius;
            around.wheels = carrier.omega / carrier.count;
            if controlled {
                let target = build.aids.launch.max(moving.abs() * build.aids.overspeed);
                let excess = (rim - moving) * hands.controls.throttle.signum();
                [around.eases, around.bears] = step::traction(excess / target, carrier.capacity);
            }
        }
        thrust /= steps as f64;
        let lateral = dot(self.velocity, rotate(self.orientation, X));
        let spin = dot(self.angular_velocity, was);
        let yaw_inertia = build.body.inertia[1] + self.body_coat.inertia()[1][1] + bend.orbital;
        let [side, rate_y] = bend.advance(
            [lateral, spin],
            moving,
            [mass, yaw_inertia],
            (carrier.grip.powi(2) - carrier.brakes.powi(2))
                .max(0.)
                .sqrt(),
            h,
        );
        // Cornering can convert forward motion into sideslip or yaw,
        // but it has no independent source of mechanical work.
        let moment = yaw_inertia / mass;
        let available = moving * moving + lateral * lateral + moment * spin * spin;
        let turning = side * side + moment * rate_y * rate_y;
        let (next, side, rate_y) = if turning > available {
            let share = (available / turning).sqrt();
            (0., side * share, rate_y * share)
        } else {
            ((available - turning).sqrt().copysign(moving), side, rate_y)
        };
        let old = self.velocity;
        self.orientation = compose(aligned, turn(Y, h * rate_y));
        self.angular_velocity = scale(up, rate_y);
        self.velocity = rotate(self.orientation, [side, 0., next]);
        // Bound the *resultant* tyre impulse, including braking on a turn.
        let free = rotate(aligned, [lateral, 0., speed + h * force / mass]);
        let kick = sub(self.velocity, free);
        let bound = carrier.grip * h / mass;
        if dot(kick, kick) > bound * bound {
            self.velocity = add(free, scale(kick, bound / norm(kick)));
        }
        let next = dot(self.velocity, self.forward());
        let dy = height / up[1] + centre / weight - self.position[1];
        self.position = add(self.position, scale(add(old, self.velocity), 0.5 * h));
        // Relax ride height over the suspension's response time. Snapping
        // the body to a fresh sample would turn small steps into launches.
        let spring = &build.mounts[0].spring;
        let response = (spring.rate / spring.carries).sqrt();
        self.position[1] += dy * (h * response).min(1.);
        self.roll_axles(
            &patches,
            RollingStep {
                input,
                h,
                rate,
                angle: hands.angle,
                next,
                side,
                rate_y,
                up,
                shaft: around.wheels,
                thrust: thrust / carrier.count,
                torque: self.power.pull.torque(around.wheels) / carrier.count,
            },
        );
        self.sync_wheels();
        // Book only the impulse actually taken from the bed. Brake
        // and rolling limits can be much larger, especially at rest.
        let external = add(scale(nose, drag), scale(DOWN, mass * gravity));
        let reaction = sub(scale(external, h), sub(self.linear_momentum(), momentum));
        Some(self.prints(&patches, up, scale(reaction, 1. / weight)))
    }

    // Suspension rates can be nonzero on arrival. A coat with its
    // centre off the hub also carries linear momentum as the tyre spins.
    fn linear_momentum(&self) -> Vec3 {
        if self.body_coat.kg > 0. || self.wheels.iter().any(|w| w.coating_kg > 0.) {
            return self.momenta().0;
        }
        self.wheels
            .iter()
            .fold(scale(self.velocity, self.build.body.mass), |p, w| {
                add(p, scale(w.velocity, w.mass()))
            })
    }

    /// Gather all supports first so a rejected plane has no side effects.
    fn axles(
        &self,
        road: &impl Road,
        hands: rider::Hands,
        braking: f64,
        h: f64,
        gravity: f64,
    ) -> Option<Axles> {
        let build = &self.build;
        let input = hands.controls;
        let rate = build.steering.rate * h;
        let forward = self.forward();
        let speed = dot(self.velocity, forward);
        let height = build.height();
        let mut patches = [Support::default(); crate::build::MOST_WHEELS];
        let mut normal = [0.; 3];
        let mut centre = 0.;
        let mut weight = 0.;
        let yaw = dot(self.angular_velocity, self.up());
        // During a slide yaw alone overstates the sideways reaction.
        // Transfer load with the last tyre forces in the vehicle frame.
        let lateral = self
            .wheels
            .iter()
            .map(|w| w.lateral_force + w.steer * w.tractive_force)
            .sum::<f64>();
        let roll = height * (lateral / self.mass()).abs();
        let mut carrier = Carrier::default();
        let mut bend = Bend::default();
        // The rear axles share the pitch reaction. Their mean arm
        // supports both the body coat and the shift under power.
        let [front_axle, rear_axle] = build.end_axles();
        if front_axle.first == rear_axle.first {
            return None;
        }
        let front = build.mounts[front_axle.first].at[2];
        let rear_count = (self.wheels.len() - front_axle.wheels) as f64;
        let aft = build
            .axles
            .iter()
            .filter(|a| a.first != front_axle.first)
            .map(|a| build.mounts[a.first].at[2] * a.wheels as f64)
            .sum::<f64>()
            / rear_count;
        let base = (front - aft).max(f64::EPSILON);
        let reaction = self.wheels.iter().map(|w| w.tractive_force).sum::<f64>();
        let transfer = height * reaction / base;
        let coat = self.body_coat;
        let coat_front = (coat.first[2] - aft * coat.kg) / base;
        for (a, p) in build.axles.iter().zip(&mut patches) {
            let wheels = &self.wheels[a.all()];
            let mount = &wheels[0].mount;
            let tyre = &mount.tyre;
            let span = a.wheels as f64;
            let arm = mount.at[2];
            let [x, y, z] = add(self.position, scale(forward, arm));
            let pressure = tyre.pressing(gravity);
            let (s, soil, loaded, work) = road.coarse(x, z, pressure, tyre.width);
            let gap = y - height - loaded;
            let droop = mount.spring.longest - mount.spring.stands + mount.squeezed();
            let bump = mount.spring.stands - mount.spring.shortest + tyre.radius - tyre.core;
            // A wheel can reach the top of fresh snow or yielding mud
            // before it presses down to the loaded plane. Only empty air
            // above that surface counts against suspension extension.
            let clear = y - height - s.height;
            if s.water_depth > 0. || s.normal[1] <= 0. || clear > droop || gap < -bump {
                return None;
            }
            let body = if a.first == front_axle.first {
                coat_front / span
            } else {
                (coat.kg - coat_front) / rear_count
            };
            let mean = |f: fn(&Wheel) -> f64| wheels.iter().map(f).sum::<f64>() / span;
            let fill = mean(|w| w.coverage);
            let kg = mount.load() / STANDARD_GRAVITY + body + mean(|w| w.coating_kg);
            let static_load = kg * gravity * s.normal[1];
            let shift = if a.first == front_axle.first {
                -transfer / span
            } else {
                transfer / rear_count
            };
            let load = static_load + shift;
            if load <= 0. {
                return None;
            }
            let [mut mu, mut rolling] = contact::holds(&build.grips, input.tyre, tyre, &s, fill);
            let mut sink = (s.height - loaded).max(0.);
            let mut slip = if build.grips.compliant && s.material == 0 {
                1. / tyre.pulls
            } else {
                0.
            };
            let longitudinal = mean(|w| w.slip);
            let mut target = None;
            if let Some(bed) = soil {
                let [grip, drag, depth, give] =
                    bed.axle(tyre, load, speed, longitudinal.clamp(-1., 1.));
                mu = grip * contact::bite(&build.grips, input.tyre, &s, fill);
                rolling = drag + tyre.loss;
                slip = give / mu.max(f64::EPSILON);
                target = Some((depth * (2. * bed.rut + depth)).sqrt());
                sink = depth;
            } else if s.snow_depth > 0. {
                rolling += (work * tyre.width / load).min(1.);
            } else if s.material != 0
                && let Some(plate) = road.strength(x, z, pressure, tyre.width)
            {
                mu = (plate.shear_pa / pressure).clamp(0., 1.5)
                    * contact::bite(&build.grips, input.tyre, &s, fill);
                rolling = plate.rolling + tyre.loss;
                sink = plate.sinkage;
            }
            // The tread crown fixes the shape, not the travel of the carcass.
            let radius = tyre.radius - (load / tyre.stiffness).min(tyre.deepest());
            let pulls = a.pulls(input.four_wheel_drive);
            let rear = input.handbrake && a.first == rear_axle.first;
            let brake = if rear { 1. } else { braking };
            let grip = mu * load;
            let stop = (mount.brake * brake / radius).min(grip);
            let mut centre_mount = *mount;
            centre_mount.at[0] = 0.;
            let wanted = build
                .steering
                .turns(hands.angle, &build.mounts[0], &centre_mount);
            let was = mean(|w| w.steer);
            let steer = was + (wanted - was).clamp(-rate, rate);
            let axle = load * span;
            let local = loaded - arm * forward[1];
            centre += local * axle;
            normal = add(normal, scale(s.normal, axle));
            weight += axle;
            carrier.drag += span * (load * rolling + stop);
            carrier.brakes += span * stop;
            carrier.grip += span * grip;
            for wheel in wheels {
                let [x, _, z] = wheel.local_position();
                bend.orbital += wheel.mass() * (x * x + z * z);
                let inertia = wheel.inertia() / radius.powi(2);
                if pulls {
                    carrier.driven += inertia;
                    carrier.omega += wheel.omega;
                    carrier.inv_radius += 1. / radius;
                    carrier.count += 1.;
                    carrier.limit += grip - stop;
                    carrier.give += slip * load;
                    carrier.mineral |= soil.is_some();
                    carrier.load += load;
                    carrier.capacity += load * radius;
                    carrier.loose |= s.material != 0;
                } else {
                    // The rolling constraint can only spin up a free
                    // wheel with momentum taken from the moving body.
                    if braking == 0. {
                        let mismatch = wheel.patch_speed.slip * inertia;
                        if mismatch.abs() > grip * h {
                            return None;
                        }
                        carrier.mismatch += mismatch;
                    }
                    carrier.free += inertia;
                }
            }
            let across = mean(|w| w.patch_speed.lateral);
            let mut resisted = rolling;
            let corners = if soil.is_some() {
                // In a combined slip the shear acts along the resultant
                // tread velocity. The secant stiffness falls as it spins.
                let shear = slip * mu;
                let pace = mean(|w| w.patch_speed.hub)
                    .abs()
                    .max((mean(|w| w.omega) * radius).abs())
                    .max(contact::REST);
                let r = longitudinal.hypot(across / pace).max(f64::EPSILON);
                let held = -(-r / shear).exp_m1();
                // An open differential shares the pull equally until the
                // inside tyre runs out of grip. Its unused shear can absorb
                // that much of the load transfer before the outside tyre
                // starts pulling harder and helping the turn.
                if pulls && roll > 0. && mount.at[0] != 0. {
                    let shift = (roll / (gravity * mount.at[0].abs())).min(1.);
                    let share = (1. - (1. - held) / shift).max(0.);
                    resisted -= mu * share * longitudinal / r * speed.signum();
                }
                mu * held / r * speed.abs().max(contact::REST) / pace
            } else if s.material != 0 || !build.grips.compliant {
                // Rigid contact sticks at rest. Once sliding, shear acts
                // against the combined tread velocity. A spinning tyre
                // can only carry the lateral share of that reaction.
                let pace = speed.abs().max(contact::REST);
                let along = mean(|w| w.patch_speed.slip);
                // Fixed axles on either side of the steering pivot
                // scrub in opposite directions. They share the drive,
                // even when the carrier would otherwise stick.
                if pulls && mount.steers == 0. && build.axles.len() > 2 {
                    carrier.scrub = carrier
                        .scrub
                        .max((yaw * (arm - build.steering.about)).abs());
                }
                mu * pace / along.hypot(across).max(contact::REST)
            } else {
                tyre.corners
            };
            bend.trail += height * resisted * axle;
            // A longitudinal reaction acts in the steered wheel frame.
            // Its transverse component adds to the cornering force.
            let drive = if speed.abs() > contact::REST {
                mean(|w| w.tractive_force) * speed.signum()
            } else {
                0.
            };
            bend.add(
                arm,
                axle * corners,
                steer * (1. + drive / (load * corners).max(f64::EPSILON)),
            );
            *p = Support {
                load,
                pressure,
                material: s.material,
                radius,
                sink,
                target,
                pulls,
                locked: rear,
                resistance: stop + rolling * load,
                corners,
                arm,
                grip,
            };
        }
        if weight <= 0. || carrier.count == 0. {
            return None;
        }

        bend.trail /= weight;
        Some(Axles {
            patches,
            normal,
            centre,
            weight,
            carrier,
            bend,
        })
    }
    fn roll_axles(&mut self, patches: &[Support], motion: RollingStep) {
        let build = &self.build;
        let braking = self.braking;
        let RollingStep {
            input,
            h,
            rate,
            angle,
            next,
            side,
            rate_y,
            up,
            shaft,
            thrust,
            torque,
        } = motion;
        for (a, p) in build.axles.iter().zip(patches.iter().copied()) {
            let middle = self.wheels[a.all()]
                .iter()
                .map(|w| w.mount.at[0])
                .sum::<f64>()
                / a.wheels as f64;
            for i in a.all() {
                let w = &mut self.wheels[i];
                let m = &w.mount;
                let angle = build.steering.turns(angle, &build.mounts[0], m);
                w.steer += (angle - w.steer).clamp(-rate, rate);
                let hub = next - rate_y * m.at[0];
                let tread = if p.locked {
                    0.
                } else if braking > 0. {
                    let applied = m.brake * braking;
                    let released = if input.help.abs(&build.aids) {
                        step::release_speed(&build.aids, hub, w) * p.radius
                    } else {
                        0.
                    };
                    let now = w.omega * p.radius;
                    let dw = h * p.radius / w.inertia();
                    let excess = applied - p.grip * p.radius;
                    if excess > 0. {
                        let target = released.abs().min(now.abs());
                        (now.abs() - dw * excess).max(target).copysign(now)
                    } else {
                        now + (hub - now).clamp(dw * excess, -dw * excess)
                    }
                } else if p.pulls {
                    // The differential permits different wheel speeds
                    // in a bend but every driven axle shares its mean.
                    let split = if input.diff_lock {
                        0.
                    } else {
                        rate_y * (m.at[0] - middle)
                    };
                    shaft * p.radius - split
                } else {
                    hub
                };
                let omega = tread / p.radius;
                w.spin += 0.5 * h * (omega + w.omega);
                w.omega = omega;
                w.travel = m.spring.stands;
                w.travel_rate = 0.;
                w.normal = up;
                w.material = p.material;
                w.normal_load = p.load;
                w.deflection = m.tyre.radius - p.radius;
                w.pressure = p.pressure;
                w.width = m.tyre.width;
                w.length = p.load / (p.pressure * w.width);
                w.sinkage = p.sink;
                w.grounded = true;
                w.afloat = 0.;
                w.patch_speed = PatchSpeed {
                    hub,
                    slip: tread - hub,
                    lateral: side + rate_y * p.arm - hub * w.steer,
                };
                w.slip = (tread - hub) / tread.abs().max(hub.abs()).max(contact::REST);
                w.tractive_force = if p.pulls { thrust } else { 0. }
                    - if next == 0. {
                        0.
                    } else {
                        next.signum() * p.resistance
                    };
                let lateral_force =
                    -p.corners * p.load * w.patch_speed.lateral / next.abs().max(contact::REST);
                w.lateral_force = lateral_force.clamp(-p.grip, p.grip);
                w.torque = if p.pulls { torque } else { 0. };
                w.bent = if p.material == 0 && build.grips.compliant {
                    let k = -m.tyre.relaxes / p.load;
                    [
                        k * w.tractive_force / m.tyre.pulls,
                        k * w.lateral_force / m.tyre.corners,
                    ]
                } else {
                    [0.; 2]
                };
            }
        }
    }
    fn prints(&mut self, patches: &[Support], up: Vec3, per_newton: Vec3) -> Reaction {
        let mut targets = [None; crate::build::MOST_WHEELS];
        let f = self.forward();
        let left = cross(up, f);
        for (a, p) in self.build.axles.iter().zip(patches) {
            for i in a.all() {
                let w = &mut self.wheels[i];
                targets[i] = p.target;
                let axis = unit_or(add(f, scale(left, w.steer)), f);
                w.point = sub(w.position, scale(up, p.radius));
                w.patches = [
                    PatchPlane {
                        point: w.point,
                        normal: up,
                        forward: axis,
                        length: w.length,
                        width: w.width,
                        load: p.load,
                        compression: w.deflection,
                        ..Default::default()
                    },
                    PatchPlane::default(),
                ];
            }
        }
        Reaction {
            per_newton,
            targets,
        }
    }
    pub(crate) fn stamp(&self, road: &mut impl Road, h: f64, reaction: Reaction) {
        road.tracks(&mut self.contacts(h, &reaction));
    }
    pub(crate) fn contacts<'a>(
        &'a self,
        h: f64,
        reaction: &'a Reaction,
    ) -> impl Iterator<Item = (Contact, bool)> + 'a {
        self.wheels.iter().enumerate().map(move |(i, w)| {
            let contact = Contact {
                wheel: Some(self.first + i),
                point: w.point,
                normal: w.normal,
                forward: w.patches[0].forward,
                impulse: scale(reaction.per_newton, w.normal_load),
                normal_load: w.normal_load,
                pressure: w.pressure,
                length: w.length,
                width: w.width,
                slip_speed: w.patch_speed.slip,
                lateral_speed: w.patch_speed.lateral,
                hub_speed: w.patch_speed.hub,
                sinkage: w.sinkage,
                target_sinkage: reaction.targets[i],
                work: h * (w.tractive_force * w.patch_speed.slip).abs(),
                dt: h,
                ..Default::default()
            };
            (contact, w.material != 0 || w.sinkage > 0.)
        })
    }
}

/// Only data not already on the wheels has to wait for the serial write.
pub(crate) struct Reaction {
    per_newton: Vec3,
    targets: [Option<f64>; crate::build::MOST_WHEELS],
}

struct Axles {
    patches: [Support; crate::build::MOST_WHEELS],
    normal: Vec3,
    centre: f64,
    weight: f64,
    carrier: Carrier,
    bend: Bend,
}
struct RollingStep {
    input: Controls,
    h: f64,
    rate: f64,
    angle: f64,
    next: f64,
    side: f64,
    rate_y: f64,
    up: Vec3,
    shaft: f64,
    thrust: f64,
    torque: f64,
}

#[derive(Default, Clone, Copy)]
struct Support {
    load: f64,
    pressure: f64,
    material: u32,
    radius: f64,
    sink: f64,
    target: Option<f64>,
    pulls: bool,
    locked: bool,
    resistance: f64,
    corners: f64,
    arm: f64,
    grip: f64,
}

/// Eliminate the longitudinal tyre force between the vehicle and the
/// reflected mass of its driven wheels. Keep the clutch slope implicit
/// through both the sticking and sliding solutions.
#[derive(Default)]
struct Carrier {
    drag: f64,
    brakes: f64,
    grip: f64,
    free: f64,
    mismatch: f64,
    driven: f64,
    omega: f64,
    inv_radius: f64,
    count: f64,
    limit: f64,
    give: f64,
    mineral: bool,
    scrub: f64,
    loose: bool,
    capacity: f64,
    load: f64,
}
impl Carrier {
    fn advance(
        &self,
        v: f64,
        mass: f64,
        force: f64,
        pull: crate::burn::gears::Pull,
        h: f64,
    ) -> [f64; 3] {
        let ratio = self.inv_radius / self.count;
        let rim = self.omega / self.inv_radius;
        let inertia = self.driven - h * pull.slope * ratio * ratio;
        let free = rim + h * pull.torque(self.omega / self.count) * ratio / inertia;
        let m = mass + self.free;
        let coast = v + (self.mismatch + h * force) / m;
        let give = self.give / self.load / self.load * v.abs();
        let k = h / inertia + give;
        let limit = self.limit;
        let required = (free - coast) / (k + h / m);
        let tentative = coast + h / m * required.clamp(-limit, limit);
        let resistance = (tentative * (m / h + 1. / k)).clamp(-self.drag, self.drag);
        let relative = free - coast + h * resistance / m;
        let soil = self.mineral && give > 0.;
        let thrust = if limit > 0. && (soil || self.scrub > 0.) {
            // Solve for excess rim speed on the shared shaft.
            let response = h / inertia + h / m;
            let width = self.give / self.load / self.load * limit;
            let pace = v.abs().max(contact::REST);
            let mut excess = (relative.abs() - limit * response).max(0.);
            for _ in 0..5 {
                let (pull, slope) = if soil {
                    // Shear builds up exponentially with displacement.
                    let roll = pace + excess;
                    let (held, slope) = shear_response(excess / (width * roll));
                    (limit * held, limit * slope * pace / (width * roll * roll))
                } else {
                    // On a rigid bed a scrubbing tandem can only deliver
                    // the longitudinal component of its sliding friction.
                    let slip = excess.hypot(self.scrub);
                    (
                        limit * excess / slip,
                        limit * (self.scrub / slip).powi(2) / slip,
                    )
                };
                excess += (relative.abs() - excess - response * pull) / (1. + response * slope);
            }
            ((relative.abs() - excess) / response)
                .clamp(0., limit)
                .copysign(relative)
        } else {
            (relative / (k + h / m)).clamp(-limit, limit)
        };
        let moving = coast + h * thrust / m;
        let speed = moving - moving.clamp(-h * self.drag / m, h * self.drag / m);
        [speed, free - h * thrust / inertia, thrust]
    }
}

/// Fraction of the shaft's available pull and its slope with respect to
/// mean shear displacement in units of the bed's shear length. The tread
/// enters the patch with no displacement. Using just the mean overstates
/// pull because the back saturates while the front still slips freely.
/// Integrate from zero to twice the mean at three Gauss points, preserving
/// the small-slip stiffness given by the axle's pressure centroid.
fn shear_response(mean: f64) -> (f64, f64) {
    let offset = (3_f64 / 5.).sqrt();
    let a = 1. - offset;
    let b = 1. + offset;
    let first = (-a * mean).exp();
    let last = (-b * mean).exp();
    let middle = 8. * (-mean).exp();
    (
        1. - (5. * (first + last) + middle) / 18.,
        (5. * (a * first + b * last) + middle) / 18.,
    )
}

/// Single-track cornering, summed over any number of axles. Solve side
/// speed and yaw together so neither diverges as the vehicle slows down.
#[derive(Default)]
struct Bend {
    k: f64,
    z: f64,
    zz: f64,
    steer: f64,
    turn: f64,
    trail: f64,
    orbital: f64,
}
impl Bend {
    fn add(&mut self, z: f64, k: f64, angle: f64) {
        self.k += k;
        self.z += k * z;
        self.zz += k * z * z;
        self.steer += k * angle;
        self.turn += k * angle * z;
    }
    fn advance(
        &self,
        [side, yaw]: [f64; 2],
        v: f64,
        [mass, inertia]: [f64; 2],
        grip: f64,
        h: f64,
    ) -> [f64; 2] {
        let step = h / v.abs().max(contact::REST);
        let a = mass + self.k * step;
        let b = self.z * step + mass * v * h;
        // Load transfer makes the outside tyres drag harder. That yaw
        // moment follows the actual lateral force, including during a
        // slide when the vehicle's path turns more slowly than its nose.
        let trail = self.trail * v.signum();
        let c = (self.z - trail * self.k) * step;
        let d = inertia + (self.zz - trail * self.z) * step;
        let x = mass * side + self.steer * v * step;
        let y = inertia * yaw + (self.turn - trail * self.steer) * v * step;
        let det = (a * d - b * c).max(mass * inertia);
        let rate = (a * y - c * x) / det;
        let limit = grip / mass / v.abs().max(contact::REST);
        let next = rate.clamp(-limit, limit);
        let across = (x - b * next) / a;
        let shift = grip * h / mass;
        let coast = side - h * v * next;
        [across.clamp(coast - shift, coast + shift), next]
    }
}
