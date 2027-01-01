//! What comes through the grips and seat, and how the machine responds
//! to small displacements from its current turn.
use super::*;

impl Ride {
    pub(super) fn feel(
        v: &mut Vehicle,
        r: &Rider,
        ground: &impl Road,
        dt: f64,
        falls: &Topples,
    ) -> Self {
        let [lean, rate] = v.lean();
        let mass = v.mass();
        let g = v.gravity.max(1e-3);
        let crown = v.crown(falls);
        let mut road = v.under(crown, ground);
        let fork = Fork::at(v);
        let held = v.held();
        let com = v.local_com();
        let left = unit_or(cross(Y, v.forward()), X);
        let across = dot(v.momenta().0, left) / mass;
        let speed = dot(v.velocity, v.forward()).max(0.);
        let [front, rear] = [&v.wheels[0], &v.wheels[1]];
        let a = front.local_position()[2] - com[2];
        let b = com[2] - rear.local_position()[2];
        let yaw = v.build.body.inertia[1] + front.mass() * a * a + rear.mass() * b * b;
        let spin = front.inertia() * front.omega;
        let total = spin + rear.inertia() * rear.omega;
        let drive = front.tractive_force + rear.tractive_force;
        let own = v.carries(r);
        let pull = Self::expect(v, r);
        let sustained = Self::pull(v, r);
        let s = v.stance.as_deref_mut().expect("a rider on two wheels");
        let bars = &r.ways.bars;
        let feel = (dt / bars.feels).min(1.);
        s.held += (held - s.held) * feel;
        let weight = mass * g;
        let mut loads = [s.front, s.rear];
        let first = !s.sampled;
        s.sampled = true;
        for (i, w) in [front, rear].into_iter().enumerate() {
            if let Some(curve) = s.soil[i] {
                s.knows[i] = Some(curve);
            }
            s.slips[i] += (w.patch_speed.slip.abs() - s.slips[i]) * feel;
            let share = (w.normal_load / weight).clamp(0., 1.);
            loads[i] += (share - loads[i]) * if first { 1. } else { feel };
        }
        [s.front, s.rear] = loads;
        // A local tread mark is much shorter than a bend. Average the
        // camber of the ground over the same interval as the normal loads.
        let height = |side: f64| {
            let [x, _, z] = add(v.position, scale(left, side * r.foot[0]));
            ground.height(x, z)
        };
        let crossfall = (height(-1.) - height(1.)).atan2(2. * r.foot[0]);
        road.slope = s.slope + (crossfall - s.slope) * if first { 1. } else { feel };
        road.level = road.slope + crown.bank(-road.slope);
        s.aside += (rear.patch_speed.lateral.abs() - s.aside) * feel;
        let front = Tyre::felt(front, r, s, 0, s.front * weight);
        let rear = Tyre::felt(rear, r, s, 1, s.rear * weight);
        let high = falls.high;
        let roll = mass * high * (falls.slow - high);
        let bank = lean + com[0].atan2(crown.arm);
        let rate = rate + own * s.body.velocity[0] / (mass * crown.arm);
        // Under braking, ask whether a boot can help at the speed
        // they will have by the time a catching leg is straight.
        let slows = if v.braking > 0. {
            (-drive / mass).max(0.)
        } else {
            0.
        };
        let there = speed - slows * r.ways.feet.reaches[1];
        let slide = ease((r.ways.feet.fast - speed) / (r.ways.feet.fast - r.dabs).max(0.1));
        let leg = s
            .supports(r, speed)
            .max(s.supports(r, there.max(0.)).min(slide));
        let gain = if v.braking == 0. {
            let grip = rear.grip;
            let bound = g * grip * a / (a + b - grip * high).max(0.1);
            leg * pull.min(bound.max(0.))
        } else {
            0.
        };
        let time = ((roll + mass * high * high) / (mass * g * crown.arm)).sqrt();
        let carrying = if gain > 0. {
            s.supports(r, speed + time * gain)
        } else {
            leg
        };
        // Nf L = Mg b − h X. Credit all the forward stroke even
        // before the clutch bites. The leg can still carry its
        // own share if the front becomes too light to steer.
        let reach = (r.ways.trunk.over - s.rider_offset()[2]).max(0.);
        let far = b + reach * own / mass;
        let pull = sustained.min(g * rear.grip);
        let left = 1. - high * pull / (g * far).max(0.1);
        let lifts = (1. - ease(left / bars.needs)) * (1. - leg);
        Self {
            lifts,
            front,
            rear,
            fork,
            road,
            crown,
            mass,
            g,
            high,
            roll,
            yaw,
            a,
            b,
            spin,
            total,
            drive,
            v: speed.max(0.5 * r.crawls),
            speed,
            lean,
            bank,
            rate,
            across,
            turns: v.angular_velocity[1],
            leg,
            gain,
            carrying,
            drag: rear.grip * (speed / r.crawls).min(1.),
        }
    }

    /// Turn the lateral axis through one fall time. With pitch
    /// α, a roll rate p about the horizontal contributes p tan α
    /// to the heading rate in addition to the vertical spin.
    pub(super) fn crossfall(&self, v: &Vehicle) -> f64 {
        if self.leg == 1. {
            return self.road.slope;
        }
        let Some(wheel) = v.wheels[..2].iter().find(|w| w.grounded) else {
            return self.road.slope;
        };
        let [x, y, z] = v.forward();
        let along = x.hypot(z);
        let side = unit_or([z, 0., -x], X);
        let rate = self.turns + v.lean()[1] * y / along.max(0.1);
        let (s, c) = (rate * self.time()).sin_cos();
        let across = sub(scale(side, c), scale(cross(side, Y), s));
        dot(wheel.normal, across).atan2(wheel.normal[1].max(0.1))
    }

    /// Linearize the two patch slips at the measured spin and normal loads.
    /// Positive roll, yaw and side speed all go left. Turning the front wheel
    /// also turns its angular momentum about the raked steering axis.
    pub(super) fn model(&self) -> feedback::Model {
        let moving = self.speed;
        let front = self.front.stiff(self.v);
        let rear = self.rear.stiff(self.v);
        let angle = self.bank - self.road.slope;
        let (side, up) = angle.sin_cos();
        let high = self.height();
        // Linearize W l sin φ − Y (l cos φ + c) at the bend, and
        // the camber thrust, which is proportional to tan φ.
        // Near a fall the notional side force for a steady turn
        // can diverge. Only the part within the two friction discs
        // can act through the changing height of the centre.
        let limit = (self.front.lateral() + self.rear.lateral()) / (self.mass * self.g);
        let across = self.crown.force(angle).tan().clamp(-limit, limit);
        let k = self.weight() * (up + side * across);
        let camber = up.powi(2).max(1e-6).recip();
        let spin = self.total * up;
        let mut model = [[0.; 7]; 5];
        for j in 0..7 {
            let [bank, rate, side, yaw, course, turn, boot] =
                from_fn(|i| f64::from(u8::from(i == j)));
            let across = high * rate - side;
            // The patch sweeps to the right as the fork turns left.
            // This also gives the rider some purchase at a standstill.
            let ff = front * (across + moving * course + self.fork.trail * turn - self.a * yaw)
                + self.front.load * self.front.camber * camber * bank
                + self.front.pull * course;
            let fr =
                rear * (across + self.b * yaw) + self.rear.load * self.rear.camber * camber * bank;
            let leg = self.leg * boot;
            let trail = self.fork.couple * course;
            model[0][j] = rate;
            model[1][j] = (k * bank - high * (ff + fr) - spin * yaw - self.spin * turn + trail
                - leg)
                / self.roll;
            model[2][j] = (ff + fr) / self.mass - moving * yaw;
            model[3][j] = (self.a * ff - self.b * fr
                + spin * rate
                + self.drive * self.crown.arm * up * bank
                + self.fork.twist * course
                + self.drag * leg
                + self.fork.rake * self.spin * turn)
                / self.yaw;
            model[4][j] = turn;
        }
        model
    }

    /// When cornering and braking forces cancel at the front,
    /// the hands have to rely on the small moments due to trail
    /// and precession. Let a sideways shift of the trunk help.
    pub(super) fn shifting(&self, r: &Rider) -> f64 {
        let front = self.front.stiff(self.v) * self.speed;
        let pull = self.front.pull;
        let purchase = (front + pull).abs() / (front + pull.abs()).max(1.);
        let skid = ease(-pull / (r.ways.bars.needs * self.front.load).max(1.));
        skid * (1. - self.leg) * (1. - ease(purchase / r.ways.bars.needs))
    }

    /// The moving mass contributes both roll and yaw momentum.
    /// Write the five contact equations as z′ = A z + b x″ + c x′,
    /// omitting the two existing controls. Then z − b x′ − f x,
    /// with f = A b + c, is driven by A f x. A shift of the trunk
    /// follows (D + ω)² x = ω² u. Match that response at the free
    /// fall rate s, so the controller still has only five states.
    pub(super) fn with_trunk(
        &self,
        v: &Vehicle,
        r: &Rider,
        share: f64,
        mut error: [f64; 5],
        units: [f64; 7],
    ) -> feedback::Action {
        let stance = v.stance.as_deref().expect("a rider");
        let mass = v.carries(r);
        let body = &stance.body;
        let at = add(body::Body::seated(&v.build, mass), body.displacement);
        let [_, height, along] = sub(at, v.local_com());
        // The bank and rate already include the displacement
        // and motion of the combined centre relative to the frame.
        let beta = mass / (self.mass * self.crown.arm);
        let b = [
            0.,
            beta - mass * height / self.roll,
            0.,
            -mass * along / self.yaw,
            0.,
        ];
        let high = self.height();
        let slip = mass / self.mass - beta * high;
        let front = self.front.stiff(self.v) * slip;
        let rear = self.rear.stiff(self.v) * slip;
        let spin = self.total * (self.bank - self.road.slope).cos();
        let c = [
            0.,
            -high * (front + rear) / self.roll,
            (front + rear) / self.mass,
            (self.a * front - self.b * rear - spin * beta) / self.yaw,
            0.,
        ];
        let model = self.model();
        let apply = |i: usize, x: [f64; 5]| -> f64 { (0..5).map(|j| model[i][j] * x[j]).sum() };
        let f = from_fn(|i| apply(i, b) + c[i]);
        let s = (self.weight() / self.roll).sqrt();
        let trunk = r.ways.trunk;
        let w = trunk.quick;
        let now = body.displacement[0] - trunk.hips * stance.shift;
        let rate = body.velocity[0];
        let mut points: feedback::Model<8> = [[0.; 8]; 5];
        for i in 0..5 {
            let g = apply(i, f) / (s + w).powi(2);
            // On a left eigenvector of A with eigenvalue s this
            // change of state cancels both x and x′ exactly.
            error[i] += share * ((g - b[i]) * rate + ((s + 2. * w) * g - f[i]) * now);
            points[i][..7].copy_from_slice(&model[i]);
            points[i][7] = w * w * g;
        }
        let mut cost = [share * trunk.most * trunk.high; 8];
        cost[..7].copy_from_slice(&units);
        feedback::command(
            points,
            cost,
            0.5 * self.time(),
            self.leg * r.ways.bars.feels,
            error,
        )
    }
}
