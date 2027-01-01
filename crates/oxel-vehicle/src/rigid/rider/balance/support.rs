//! The rider shifts the load between tyres and boots. A leg supplies
//! only a thrust at a contact the sole can reach.
use super::*;

impl Ride {
    /// Part of the planned lean to support with a leg. While tipping
    /// into a turn there may be less than a full dab to support. When
    /// the rear spins, the tyres may suddenly be unable to hold even
    /// the lean already committed. Carry the excess with the boot.
    pub(super) fn prop(&self, r: &Rider, plan: f64, grip: f64, aim: f64, slide: f64) -> f64 {
        let lean = plan - self.road.level;
        let dab = (r.tips * aim).clamp(lean.min(0.), lean.max(0.));
        let room = self.crown.bank(grip.atan());
        let tilted = plan - dab - self.road.slope;
        dab + (1. - slide) * (tilted - tilted.clamp(-room, room))
    }

    /// With good traction a leg can take the rider's weight. Under
    /// power, charge also for the ground speed lost per unit of thrust.
    /// The sole drags, and it takes load off the driven tyre both by
    /// bearing weight and by dragging at ground level.
    pub(super) fn effort(&self, v: &Vehicle, r: &Rider, yaw_error: f64) -> f64 {
        let weight = v.carries(r) * self.g;
        let normal = weight * r.foot[0];
        let spin = ease(self.rear.slip / r.ways.feet.spins);
        let support = normal + spin * (self.weight() * r.tips - normal);
        let transfer = (self.a - r.foot[2] + self.high * self.drag) / (self.a + self.b);
        let loss = self.drag + transfer * (self.rear.pull / self.rear.load.max(1.)).max(0.);
        let room = self.drive.max(0.) * (1. - r.trusts) + self.mass * self.g * r.tips;
        let cost = (loss * weight / room) * ease(v.feels.gas / r.effort) * spin;
        // Correcting yaw by Δr in one fall time with the front wheel
        // takes F = J Δr / (a T). Leave the boot room to counter h F
        // even where a large spin would make a sliding foot costly.
        // The drag of the sole adds yaw in the direction of the
        // fall. To deliver the same net yaw deceleration while a
        // boot counters the front impulse, (a − μ h) B = h J Δr / T.
        let h = self.height();
        let arm = (self.a - h * self.drag).max(0.1);
        let yaw = self.yaw * yaw_error * h / (arm * self.time());
        let yaw = yaw.clamp(-normal, normal);
        (support / 1_f64.hypot(cost)).hypot(yaw)
    }

    // The open fraction at the grip isn't the fraction of torque at
    // the sprocket. Brace for the full pull of this gear as soon as
    // the rider is already pushing with all their strength.
    pub(super) fn expect(v: &Vehicle, r: &Rider) -> f64 {
        let gears = &v.build.gears;
        let ratio = gears.ratio(v.power.drive.gear.max(1), false) / gears.ratio(1, false);
        (v.feels.gas / r.effort).min(1.) * r.ways.trunk.expects * ratio
    }

    /// Sustained drive in this gear, in m/s². Use the open fraction
    /// here. The higher effort estimate above also braces for a jolt.
    pub(super) fn pull(v: &Vehicle, r: &Rider) -> f64 {
        Self::expect(v, r) * v.feels.gas.max(r.effort)
    }

    /// With both brakes pressed the largest deceleration is at
    /// the intersection of two torque limits and two grip limits.
    /// Nf L/M = gb + hx, Nr L/M = ga − hx. The sum of the two
    /// smaller forces (brake or grip) is the least of four sums.
    /// Solve x ≤ each sum per unit mass and stop at rear lift.
    pub(super) fn brake_pull(&self, v: &Vehicle) -> f64 {
        if v.braking == 0. {
            return 0.;
        }
        let base = self.a + self.b;
        let p = self.front.grip;
        let q = self.rear.grip;
        let decel = |w: &Wheel| {
            w.mount.brake / (self.mass * (w.mount.tyre.radius - w.deflection).max(0.01))
        };
        let f = decel(&v.wheels[0]);
        let r = decel(&v.wheels[1]);
        let h = self.high;
        let front = p * self.g * self.b;
        let rear = q * self.g * self.a;
        let limit = |x: f64, y: f64| if y > 0. { x / y } else { f64::INFINITY };
        (f + r)
            .min(limit(f * base + rear, base + h * q))
            .min(limit(r * base + front, base - h * p))
            .min(limit(front + rear, base + h * (q - p)))
            .min(limit(self.g * self.a, h))
            .max(0.)
    }

    pub(super) fn posture(&self, v: &Vehicle, r: &Rider, sees: looks::Sees, e: f64) -> Vec3 {
        let s = v.stance.as_deref().expect("a rider over the tank");
        let trunk = r.ways.trunk;
        let pull = Self::expect(v, r);
        let base = self.a + self.b;
        // Nf L = Mg b − X h + m g z. Solve for z, asking the rear
        // tyre for no more drive than it can bear after load transfer.
        let mu = self.rear.grip;
        let limit = self.g * mu * self.a / (base - mu * self.high).max(0.1);
        let pushes = if v.braking > 0. {
            // Brace as the hand closes, while the rear still carries
            // weight. A stop before the arms can pull the rider back
            // can deliver only the remaining forward momentum.
            let reach = (2. * v.carries(r) * trunk.behind / trunk.arms).sqrt();
            let braking = self
                .brake_pull(v)
                .min(self.speed / reach.max(r.ways.bars.feels));
            s.body.shoves().min(-braking)
        } else {
            s.body.shoves().max(pull.min(limit))
        };
        let arm = pushes * self.high / self.g;
        let keep = 1. - trunk.keeps;
        let own = v.carries(r);
        let fore_now = s.rider_offset()[2] * own / self.mass;
        let low = arm - keep * (self.b - fore_now);
        let high = arm + keep * (self.a + fore_now);
        let over = (low.max(0.) + high.min(0.)) * self.mass / own;
        // With the rear spinning, load it up to the same front-load
        // limit. Keep the front share needed to steer as the bars turn.
        let spin = ease(self.rear.slip / r.ways.feet.spins) * ease(self.speed / r.crawls);
        let demand = v.feels.aims.abs();
        let best = (arm - keep * (1. - demand) * (self.b - fore_now)) * self.mass / own;
        let spins = if s.ahead.landing() { 0. } else { spin };
        let forward = over + spins * ease(v.feels.gas / r.effort) * (best - over).min(0.);
        let ahead = forward + sees.fore;
        let ahead = ahead + (sees.back - ahead) * sees.fast;
        // They hang back from a nose that drops with the rear wheel in the air, so that their
        // arms have a way to go once the front one lands.
        let ahead = if v.wheels[1].grounded {
            ahead
        } else {
            // A rear wheel that races in the air shoots the machine ahead as it lands. They
            // hear the engine, and lean into that.
            let races = v.wheels[1].omega * v.wheels[1].mount.tyre.radius - self.speed;
            let nose = v.forward()[1].clamp(-1., 1.).asin();
            ahead.min(trunk.drops * nose) + trunk.lands * races.max(0.)
        };
        let ahead = ahead.clamp(-trunk.behind, trunk.over);
        // On the rear tyre alone, an extra push N can lift the nose
        // by at most N (μh − b). Take the full stroke only with the
        // same margin as on the light wheel. On loose ground keep
        // the knees ready to absorb the landing.
        let arm = (mu * self.high - self.b) / self.b.max(0.1);
        let spring = ease(arm / trunk.keeps.max(f64::EPSILON));
        let rise = (sees.rise + spring * sees.stroke).max(r.over_tank(ahead));
        // Exchange roll momentum with the moving trunk. Against a stop
        // lean uphill, while cornering keep the upper body over the pegs.
        let move_by = self.roll * (self.rate - s.rolling) / (own * trunk.high * trunk.quick);
        let stand = 1. - ease(self.speed / r.crawls);
        // At rest the trunk has all the time to settle it. Driving off they only go by the fall
        // ahead, and so they do as they walk it, which has to rock over from boot to boot.
        let fall = self.time();
        let (rocks, settles) = if s.steps.walks() {
            (s.rolling, fall)
        } else {
            let leaves = ease(v.feels.gas / r.effort);
            (0., trunk.settles + (fall - trunk.settles) * leaves)
        };
        // And until a boot finds the ground they throw their weight to its side.
        let goes = trunk.goes * v.goes_over(r);
        let balance = trunk.high * (goes - e - self.road.slope - settles * (self.rate - rocks));
        // In a slow turn, keep the upper body over the contact line.
        // The arm to the shoulders is the height of the seat plus
        // that of the trunk above it. The spring takes 2/ω to follow
        // a steady roll speed. Use the same time to hand this work
        // over to the bars as the machine picks up speed.
        let delay = 2. / trunk.quick;
        let bend = v.feels.wanted - self.road.level + delay * s.rolling;
        // With the front lifting they cannot drive the bank back
        // through the bars. Stay over the actual support line while
        // it is light, including the roll already in progress.
        let drift = self.bank - self.road.level + delay * self.rate;
        let missing =
            1. - ease(self.front.load * base / (r.ways.bars.needs * self.mass * self.g * self.b));
        let bend = bend + missing * (drift - bend);
        let range = r.leans * v.feels.aims;
        let bend = bend.clamp(range.min(0.), range.max(0.));
        let entry = s.supports(
            r,
            (self.speed - delay * self.drive.max(0.) / self.mass).max(0.),
        );
        let hip = trunk.hips * s.shift;
        let counter = -(self.crown.arm + trunk.high) * bend.sin();
        let shift = hip * ease(v.feels.aims.abs() * r.leans / r.tips);
        let ground = move_by + stand * (balance - move_by);
        let ground = ground + entry * (1. - stand * stand) * (counter - shift - missing * move_by);
        let reach = trunk.most * trunk.high;
        // With neither tyre carrying weight their only way to roll the
        // machine under them is to move their own mass the other way.
        let held =
            ease((self.front.load + self.rear.load) / (trunk.keeps * self.mass * self.g).max(1.));
        let sky = -reach * v.feels.aims;
        let target = sky + held * (ground - sky);
        [hip + target.clamp(-reach, reach), rise, ahead]
    }

    pub(super) fn foot(&self, v: &Vehicle, r: &Rider, stand: f64, wanted: f64, moving: f64) -> Leg {
        let s = v.stance.as_deref().expect("somebody rides");
        let t = self.time();
        let balance = self.bank - self.road.level;
        // At a stop the contact line is pinned. Inertia about it is K T².
        // The least non-oscillating return to rest is critically damped.
        // Hold the frame at the angle that puts the sole within reach.
        // An intentional motion of the hips changes the gravity moment,
        // but it is not a roll velocity to be damped out of the frame.
        let error = self.lean - wanted;
        let rate = t * v.lean()[1];
        let pole = r.holds.sqrt();
        let rest = self.weight() * (balance.sin() + r.holds * error + 2. * pole * rate);
        let need = balance - s.held.atan2(self.g) * self.speed.min(1.);
        let grows = need + t * self.rate;
        // Aiming for the other boot does not imply a fall onto this
        // one. Let the old boot finish pushing if already on the
        // ground. Call a fresh one down only to catch a real fall.
        let swing = if pole > 0. { rate / pole } else { rate };
        // Banking the machine deliberately does not ask the inside
        // boot to take weight for the very motion the outside boot
        // is producing. Catch the rate in excess of the planned one.
        let grows = grows - t * s.rolling * ease(self.speed / r.crawls);
        let falls = grows + stand * (balance + swing - grows);
        // Going over to the foot on which they mean to stand pushes off the other boot, until one
        // of them bears or the machine leans there by itself.
        let plans = if s.stand.down {
            1.
        } else if s.boots() == [0.; 2] {
            1. - (s.side * balance / r.tips).clamp(0., 1.)
        } else {
            0.
        };
        let planned = if pole > 0. {
            t * s.rolling / pole
        } else {
            t * s.rolling
        };
        let catch = falls - stand * plans * planned;
        // When the hands mainly point the wheel into the bend, the
        // grounded leg takes over the same critically damped return
        // about the moving goal. A release of the gas cannot remove
        // the damping of a fall already in progress.
        let error = self.bank - v.feels.wanted;
        let slow = self.weight() * (need.sin() + r.holds * error + 2. * pole * t * self.rate);
        // During a launch the leg has to finish a push at the
        // speed the machine will have gained in a fall time.
        let moving_at = self.speed + t * (self.drive / self.mass).max(0.);
        let walking = ease(moving_at / r.crawls);
        let carry = slow + walking * (moving - slow);
        let moment = carry + stand * (rest - carry);
        // Starting off over the other boot, the rider has one
        // push left before folding over the tank takes it out of
        // reach. Remove the growing roll error in one feel of the
        // load: d(t + τ) = d(t) exp(τ/T) − B(exp(τ/T) − 1)/K.
        let pickup = error + t * (self.rate - s.rolling);
        let moment = if pickup * v.feels.aims < 0. && !s.steps.walks() {
            let trunk = r.ways.trunk;
            let leaves = self.gain * self.high / (self.g * self.b);
            let starts = ease(1. + (leaves - 1.) / trunk.keeps.max(f64::EPSILON))
                * (1. - ease(self.speed / r.crawls));
            // At a strong pull, even that interval can be too long.
            // Solve d = vt + at²/2 for the end of the ordinary fold.
            let room = (trunk.folds - s.rider_offset()[2]).max(0.);
            let a = trunk.arms / v.carries(r);
            let rate = s.body.velocity[2].max(0.);
            let until = (rate.hypot((2. * a * room).sqrt()) - rate) / a;
            let interval = until.min(r.ways.bars.feels);
            let press = self.weight() * pickup / (-(-interval / t).exp_m1()).max(f64::EPSILON);
            let missing = (pickup.signum() * (press - moment)).max(0.);
            moment + starts * pickup.signum() * missing
        } else {
            moment
        };
        // A braking or spinning rear wheel may lose all of its
        // side thrust. Keep the growing part of the fall within
        // reach of a catching leg even if that happens. The slope
        // can provide some acceleration regardless of the bars.
        let braking = ease(v.braking) * ease(self.speed / r.crawls - 1.);
        let spin = self.rear.slip / self.rear.slip.hypot(self.v);
        let risk = self.leg * braking.max(spin * ease(self.speed / r.crawls));
        let line = self.road.slope.tan();
        let room = (self.front.lateral() + self.rear.lateral()) / (self.mass * self.g);
        let forced = (line - line.clamp(-room, room)).atan();
        let fall = balance + t * self.rate - forced;
        let side = fall.signum();
        let [reach, _] = s.place(r, side);
        // A sole sliding into the fall drags back towards the
        // machine. That reaction at ground level costs moment arm.
        let speed = self.across.hypot(self.speed).max(r.crawls);
        let drag = self.rear.grip * (self.across * side).max(0.) / speed;
        let strongest = r.leg * (reach - self.high * drag).max(0.);
        // From T d′ = d − B/K, solve |K d(t + τ)| ≤ Bmax for B.
        let lost = (-r.ways.feet.reaches[1].max(r.ways.bars.feels) / t).exp();
        let need = (self.weight() * fall.abs() - strongest * lost) / (1. - lost);
        let missing = (need.min(strongest) - moment * side).max(0.);
        let moment = moment + risk * missing * side;
        let stop = risk * ease(need / (self.weight() * r.tips));
        let side = moment.signum();
        let [x, z] = s.place(r, side);
        let skid = risk * self.rear.grip * self.across / speed;
        let arm = (x + side * self.high * (self.lean.sin() - skid)).max(0.5 * x);
        // A sliding boot takes load off the rear wheel both through its
        // vertical force and its drag. Keep room for the driven tyre.
        let base = self.a + self.b;
        let share = (self.a - z + self.high * self.drag) / base;
        let supported = self.rear.load + s.boots().iter().sum::<f64>() * share;
        let limit = (1. - r.ways.trunk.keeps) * supported / share.max(0.1);
        let light = r.leg.min(limit);
        // Saving load on the driven wheel cannot take precedence
        // over a catch when that wheel no longer holds the turn.
        let force = light + stand.max(stop) * (r.leg - light);
        Leg {
            press: if arm > 0. {
                (moment / arm).clamp(-force, force)
            } else {
                0.
            },
            catch,
            falls,
            // Once the bars can carry a turn, the inside boot and
            // the catch suffice even if the rear tread still spins.
            ready: (self.speed < r.crawls
                && (v.feels.gas > r.effort || self.rear.slip > r.ways.feet.spins))
                || (self.speed > r.ways.feet.stays
                    && ((stop > 0. && fall.abs() > r.tips)
                        || (v.feels.aims * moment < 0.
                            && self.speed < r.dabs
                            && moment.abs() > r.ways.feet.light * arm))),
            ..Leg::default()
        }
    }
}
