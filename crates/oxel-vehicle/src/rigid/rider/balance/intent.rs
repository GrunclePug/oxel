//! Path through a bend and the trim of the two tyres along that path.
use super::*;

/// A feasible bank, the grip remaining at both patches and the
/// transient drift used to choose it.
pub(super) struct Bend {
    pub bank: f64,
    pub grip: f64,
    pub slide: Slide,
}

#[derive(Default)]
pub(super) struct Slide {
    pub share: f64,
    bank: f64,
    yaw: f64,
    drift: f64,
    thrust: f64,
}

// With the fork too light to build more bank, a last push can
// preserve the part of the turn already reached. Count only a
// sole far enough down to take weight on that side.
fn held_bank(now: f64, want: f64, leaving: f64, bears: impl Fn(f64) -> f64) -> f64 {
    let held = leaving * now.clamp(want.min(0.), want.max(0.));
    if held == 0. {
        return 0.;
    }
    bears(held.signum()) * held
}

impl Ride {
    /// Ask for a curvature that fits both steering lock and the side force
    /// left at each tyre. Across a grade some of the grip already goes uphill.
    pub(super) fn bend(&self, v: &Vehicle, r: &Rider, request: f64, ground: &impl Road) -> Bend {
        let lock = v.build.steering.lock;
        let bars = &r.ways.bars;
        let trail = if self.front.camber == 0. || self.rear.camber == 0. {
            r.trail
        } else {
            1.
        };
        let reserve = self
            .front
            .reserve(self.v, bars.hangs)
            .min(self.rear.reserve(self.v, bars.hangs));
        let grip = reserve * r.trusts * trail;
        // A turn takes a fall time to set up. Under braking, ask
        // only for the bank the remaining speed could support then.
        let speed = (self.speed - self.time() * self.brake_pull(v)).max(0.);
        let geometry = speed.powi(2) * (bars.locks * lock).tan() / ((self.a + self.b) * self.g);
        let light =
            ease(self.front.load * (self.a + self.b) / (bars.needs * self.mass * self.g * self.b));
        let light = light.min(1. - self.lifts);
        // A bend and the return from it take a fall time each. At
        // walking speed the steering stops limit curvature first.
        let yaw = speed * bars.locks * lock / (2. * self.time() * self.g);
        let ask = request * geometry.min(grip).min(yaw);
        let slope = self.road.slope;
        let limit = grip.atan();
        let q = slope + (ask.atan() - slope).clamp(-limit, limit);
        // Turning across a descent makes the same bank cost
        // more sideways grip in a moment. Credit only the part
        // of the bend the tyres could still support then.
        let next = self.crossfall(v);
        let excess = q - next - (q - next).clamp(-limit, limit);
        let q = q - (1. - self.leg) * excess.clamp(q.min(0.), q.max(0.));
        let want = self.crown.bank(q - slope) + slope;
        // Of the support available now, this much will be out
        // of reach in a fall time. Asking for an immediate return
        // would put a hard kick into the road as the fork lifts.
        let level = self.road.level;
        let leaving = self.leg - self.carrying;
        // A leg stretched out over a hole or a ditch holds nothing.
        let bears = |side| {
            if v.touches_down(r, side, ground) {
                stance::ready(v.feet()[usize::from(side < 0.)])
            } else {
                0.
            }
        };
        let held = level + held_bank(self.bank - level, want - level, leaving, bears);
        let want = (held + (want - held) * light).clamp(-r.leans, r.leans);
        let want = self.can_return(r, want, v.after_shift(r, self));
        let spin = self.rear.slip / self.rear.slip.hypot(self.v);
        // Use a transient turn only where a bend is asked for. Going
        // straight, still steer along the drift but do not chase a
        // change of yaw by committing to a new bank in the other direction.
        let share = spin
            * ease(request.abs() / r.ways.feet.turns.max(f64::MIN_POSITIVE))
            * ease(self.speed / r.crawls)
            * light;
        let desired = request * geometry.min(yaw) * self.g / self.v;
        let slide = self.slide(r, desired, bars.locks * lock, share);
        let bank = want + slide.share * (slide.bank - want);
        let bank = level + ease(self.speed / r.crawls) * (bank - level);
        Bend {
            bank: bank.clamp(-r.leans, r.leans),
            grip: reserve,
            slide,
        }
    }

    fn yaw_moment(&self, bank: f64) -> f64 {
        self.drive * self.crown.arm * (bank - self.road.level).sin()
    }

    fn drift(&self) -> f64 {
        self.across - self.height() * self.rate - self.b * self.turns
    }

    /// A spinning rear tread cannot carry the steady turn, but we can still
    /// steer with the front. Let z be the rear speed across the way. A front
    /// impulse changing yaw rate by dr changes z by −(b − J/aM) dr.
    /// Eliminate front thrust between the lateral and yaw equations. Holding
    /// the new rate for one fall time gives z' = (L Yrear − X l sin φ)/aM − vr.
    fn slide(&self, r: &Rider, desired: f64, lock: f64, share: f64) -> Slide {
        if share == 0. {
            return Slide::default();
        }
        let a = self.a.max(0.1);
        let base = a + self.b;
        let time = self.time();
        let gain = self.b - self.yaw / (a * self.mass);
        let grade = self.road.slope.tan();
        let ext = self.yaw_moment(self.bank);
        let rear = |z: f64| self.rear.load * grade + self.rear.thrust(z, self.v);
        // Bound the change in yaw by the front contact. Leave room to
        // point the front along the slide before hitting steering lock.
        let mean = self.turns
            + time / self.yaw * (ext - self.b * rear(self.drift()) + a * self.front.load * grade);
        let room = time * a * self.front.load * self.front.grip * r.trusts / self.yaw;

        let decay = base * self.rear.stiff(self.v) / (a * self.mass);
        let span = if decay > 0. {
            -(-decay * time).exp_m1() / decay
        } else {
            time
        };
        let remains = 1. - span * decay;
        let bias = remains * (self.drift() + gain * self.turns)
            + span * (base * self.rear.load * grade - ext) / (a * self.mass);
        let lever = remains * gain + span * self.v;
        let limit = self.v * lock.tan();
        let turn = if lever > 0. {
            desired.clamp((bias - limit) / lever, (bias + limit) / lever)
        } else {
            desired
        };
        let yaw = turn.clamp(mean - room, mean + room);
        let next = rear(bias - lever * yaw);
        let moment = self.yaw * (yaw - self.turns) / time;
        // Equate gravity and trail with lateral thrust and precession.
        // Account for the yaw moment that drive will give at this bank.
        let high = self.height();
        let couple = high * (base * next + moment) / a + self.total * yaw
            - self.fork.couple * self.fork.course.sin();
        let arm = self.weight() + high * self.drive.max(0.) * self.crown.arm / a;
        // Only the fraction of drift that persists across this
        // interval calls for a transient turn. A gripping rear patch
        // sheds a disturbance in much less than a fall time.
        Slide {
            share: share * span / time,
            bank: (couple - self.mass * self.g * self.crown.radius * grade) / arm,
            yaw,
            drift: self.drift() - gain * (yaw - self.turns),
            thrust: (self.b * next + moment - ext) / a,
        }
    }

    /// At speed leave room to recover a roll rate error. Solve the yaw
    /// trim at the two friction limits, then invert the roll trim at the
    /// more restrictive limit. A supporting leg supplies its own margin.
    fn can_return(&self, r: &Rider, want: f64, available: f64) -> f64 {
        if self.leg == 1. {
            return want;
        }
        let level = self.road.level;
        let side = (want - level).signum();
        let slope = self.road.slope;
        let free = (self.roll / self.weight()).sqrt();
        let spare = r.ways.bars.rolls * (free + r.ways.bars.feels);
        let length = (want - level).abs();
        let front = self.front.lateral() + side * self.front.load * slope.tan();
        let rear = available + side * self.rear.load * slope.tan();
        // The drive moment changes with the very bank we are solving
        // for. Do not spend its value at full lean to enter the bend.
        let enough = |angle: f64| {
            let bank = level + side * angle;
            let force = self.side_pull(bank);
            let nose = self.front_pull(bank, force);
            // Catch the allowed roll error at the free frequency
            // before committing to this bank. With critical damping
            // x = p t exp(−t/T), the first acceleration is −2 p/T.
            // Precession of the front wheel contributes H times
            // course rate. The first change of thrust is all in front.
            let h = self.crown.arm * (bank - slope).cos() + self.crown.radius;
            let spins = self.spin.abs() * r.ways.bars.swings;
            // For a shallow bend the smaller action of rolling
            // all the way out at the natural frequency suffices.
            let stop = 2. * r.ways.bars.rolls / free;
            let out = angle / self.time().powi(2);
            let room = (self.roll * stop.min(out) - spins).max(0.) / h.max(0.1);
            side * nose + room <= front && side * (force - nose) <= rear
        };
        let mut hi = length + spare;
        if enough(hi) {
            return want;
        }
        let mut lo = 0.;
        // Resolve the limit more finely than the change of bank in
        // one substep at the tolerable error in roll rate.
        for _ in 0..11 {
            let mid = 0.5 * (lo + hi);
            if enough(mid) {
                lo = mid;
            } else {
                hi = mid;
            }
        }
        let room = (lo - spare).max(0.);
        want - (1. - self.leg) * side * (length - room)
    }

    /// Balance W l sin φ + trail against Y h plus the gyroscopic
    /// moment H cos φ r. A steady turn has r = Y/(M v).
    pub(super) fn side_pull(&self, bank: f64) -> f64 {
        let slope = self.road.slope;
        let (side, up) = (bank - slope).sin_cos();
        let trail = self.fork.couple * self.fork.course.sin() / (self.mass * self.g);
        let lever = (self.crown.arm + self.total / (self.mass * self.v)) * up + self.crown.radius;
        let tilt = (self.crown.arm * side + trail).atan2(lever.max(0.1));
        self.mass * self.g * (slope + tilt).tan()
    }

    pub(super) fn front_pull(&self, bank: f64, total: f64) -> f64 {
        (self.b * total - self.yaw_moment(bank)) / (self.a + self.b)
    }

    /// Steady lateral force and its moment about the centre of mass specify
    /// both tyre forces. A spinning rear wheel runs wide, so use the front
    /// course *relative to that drift*, even when this points out of the bend.
    pub(super) fn trim(&self, v: &Vehicle, r: &Rider, bank: f64, slide: &Slide) -> [f64; 3] {
        let slope = self.road.slope;
        let total = self.side_pull(bank) * ease(self.speed / r.crawls);
        let turn = total / (self.mass * self.v);
        let push = self.front_pull(bank, total);
        let angle = |index: usize, t: Tyre, need: f64| {
            let share = need / t.load.max(1.) - slope.tan();
            t.angle(&v.wheels[index], share, bank - slope, self.v, r)
                .clamp(-r.ways.bars.hangs, r.ways.bars.hangs)
        };
        let front = angle(0, self.front, push);
        let rear = angle(1, self.rear, total - push);
        // A pair of contacts can pin the line only to the extent
        // that both hold. A planted leg can take the missing moment.
        let support = |i: usize, tyre: Tyre| {
            let grip = (tyre.lateral() / (tyre.load * tyre.grip).max(1.)).min(1.);
            (v.wheels[i].normal_load * grip / tyre.load.max(1.)).min(1.)
        };
        let held = support(0, self.front).min(support(1, self.rear));
        let free = (1. - self.leg) * (1. - held);
        // A rear impulse changes both yaw and lateral speed. Its
        // unopposed share changes roll as well, adding h²/I.
        let mobility = self.mass.recip()
            + self.b * self.b / self.yaw
            + free * self.height().powi(2) / self.roll;
        let remains = (-0.5 * self.time() * self.rear.stiff(self.v) * mobility).exp();
        let now = self.drift();
        let steady = -self.speed * rear.tan();
        let drift = steady + remains * (now - steady);
        let drift = drift + slide.share * (slide.drift - drift);
        let turn = turn + slide.share * (slide.yaw - turn);
        let front = front + slide.share * (angle(0, self.front, slide.thrust) - front);
        let course = ((turn * (self.a + self.b) + drift) / self.v).atan()
            + front * ease(self.speed / r.crawls);
        [drift + self.b * turn, turn, course]
    }

    /// At a given lean, gravity helps the rider bank farther and opposes
    /// the recovery. Integrate only a roll speed that the remaining side
    /// force could arrest over the bend still to come, p² ≤ 2 a Δφ.
    pub(super) fn plan(
        &self,
        r: &Rider,
        angle: f64,
        rate: f64,
        goal: f64,
        grip: f64,
        dt: f64,
    ) -> (f64, f64) {
        let delta = goal - angle;
        let slope = self.road.slope;
        // The velocity of the centre follows a roll only as fast
        // as the two treads can push it sideways. In half a fall time
        // the fraction below of Mh² joins the free inertia.
        let time = self.time();
        let high = self.height();
        let stiff = self.front.stiff(self.v) + self.rear.stiff(self.v);
        let pinned = -(-0.5 * time * stiff / self.mass).exp_m1();
        let inertia = self.roll + pinned * self.mass * high * high;
        // Below the support line, gravity no longer topples the
        // centre over it. There is no bank entry to plan there.
        let accel = self.mass * self.g * high.max(0.) / inertia;
        let boot = self.leg * r.leg * r.foot[0] / self.weight();
        let grip = grip + boot;
        let used = delta.signum() * self.crown.force(0.5 * (angle + goal) - slope).tan();
        let stop = accel * r.stops * (grip - used).max(r.tips);
        // Banking deeper, leave the distance travelled before the hands
        // feel the change of load. Solve Δφ = p τ + p²/(2 a) for p.
        let delay = if rate * delta > 0. && angle * delta > 0. {
            stop * r.ways.bars.feels
        } else {
            0.
        };
        let wanted = ((2. * stop * delta.abs()).sqrt().hypot(delay) - delay).copysign(delta);
        // A change in lateral force acts about the mass centre. The
        // free roll inertia, smaller than the inertia about a fixed
        // contact, is the one that limits this first press on the bars.
        let aids = (wanted - rate).signum() * self.crown.force(angle - slope).tan();
        let reserve = (grip + aids).max(r.tips);
        // Turning the fork also turns the angular momentum of
        // the front wheel. Its roll impulse aids the first press.
        let gyro = self.spin.abs() * r.ways.bars.swings;
        let quick = (reserve * self.weight() + gyro) / self.roll;
        // Initially the rear has not reacted. A change F in front
        // thrust alone rolls at h F/I and changes transverse speed at
        // that patch by (1/M + h²/I + a²/J) F per second. The hands
        // must be able to turn the wheel along that changing course.
        let h = self.height();
        let mobility = self.mass.recip() + h * h / self.roll + self.a * self.a / self.yaw;
        let used = self.front_pull(angle, self.side_pull(angle)) - self.front.load * slope.tan();
        let room = self.front.lateral() + (wanted - rate).signum() * used;
        let steer =
            (self.v * r.ways.bars.swings / mobility).min(room.max(r.tips * self.front.load));
        let first = (h * steer + boot * self.weight() + gyro) / self.roll;
        let step = dt * quick.min(accel * grip).min(first.max(0.));
        // The same free inertia governs the reaction as the rider
        // lets the machine roll out over a boot. Critical damping keeps
        // a loss and return of drive from commanding two countersteers.
        let free = (self.roll / self.weight()).sqrt();
        let calm = dt * (delta - 2. * free * rate) / (free * free);
        let direct = (wanted - rate).clamp(-step, step);
        // If the machine is accelerating out of reach of the
        // boots, get the bank while the front is still carrying
        // weight. Only count a propped return that can finish.
        let next = rate + direct + self.carrying * (calm.clamp(-step, step) - direct);
        // Do not enter a wheelie with the full roll rate used
        // to change sides on two wheels. The rear contact only
        // arrests a roll in the longer time about that contact.
        let settle = dt * (delta - 2. * time * rate) / (time * time);
        let next = next + self.lifts * (rate + settle.clamp(-step, step) - next);
        // With a rolling rear contact y = hp + br. Eliminate tyre
        // thrust from roll and lateral momentum and integrate to the
        // peak of outward heading (r = 0):
        // (Mhv + H) Δψ = ∫ Kφ dt − (I + Mh²) p.
        // Spend only half a fall time of yaw error getting the first
        // roll rate. Then grow at the free fall along this arc,
        // p² − (φ/T)² constant. The return is already limited by grip.
        let heading = r.ways.bars.turns * time * 0.5;
        // At constant yaw rate the impulse samples the mean speed
        // over the press on the bars, half a fall time long.
        let mean = self.v + self.gain * time * 0.25;
        let initial = (self.mass * high * mean + self.total.abs()) * heading / inertia;
        let limit = initial.hypot((angle - self.road.level) / time);
        let next = if (angle - self.road.level) * delta >= 0. {
            rate + (next.clamp(-limit, limit) - rate).clamp(-step, step)
        } else {
            next
        };
        // Crossing upright at p lowers the normal force by M l p².
        // At the start of a harmonic reversal it rose by as much:
        // y = l cos(Φ cos ωt), p = Φω at the crossing. Keep this
        // whole swing inside the share of normal load that the fork
        // can give up and still steer, even through its rebound.
        let swing = (1. - r.ways.bars.needs) * self.g;
        let cross = (swing.max(0.) / (2. * self.crown.arm)).sqrt();
        let next = rate + (next.clamp(-cross, cross) - rate).clamp(-step, step);
        // If grip runs out during entry (for instance as drive
        // returns after a shift), the old rate can carry the plan
        // right through the new limit. With the contact line pinned,
        // the growing part of the bank is φ + T p. Leave room for
        // the same disturbance as in can_return and for the delay
        // in noticing the changed pull. Let that request run out
        // over one feel of the load, even when the fork is light.
        let feel = r.ways.bars.feels;
        let room = r.ways.bars.rolls * (free + feel);
        let along = (angle - self.road.level).signum();
        let room = (room + (along * delta).max(0.)) / (time + feel);
        let held = (along * rate - room).max(0.) * (-dt / feel).exp();
        let past = (along * next - room - held).max(0.);
        let next = next - (1. - self.leg) * along * past;
        let travel = 0.5 * (rate + next) * dt;
        if delta * travel >= delta * delta && rate.abs() < 2. * step {
            (goal, 0.)
        } else {
            ((angle + travel).clamp(-r.leans, r.leans), next)
        }
    }
}

#[test]
fn only_a_ready_inside_boot_can_keep_the_bend() {
    let left = |side: f64| side.max(0.);
    assert_eq!(held_bank(0.1, 0.2, 0.5, left), 0.05);
    assert_eq!(held_bank(0.3, 0.2, 1., left), 0.2);
    assert_eq!(held_bank(0.1, -0.2, 1., left), 0.);
    assert_eq!(held_bank(-0.1, -0.2, 1., left), 0.);
    assert_eq!(held_bank(-0.1, -0.2, 1., |_| 1.), -0.1);
    assert_eq!(held_bank(0.1, 0.2, 0., left), 0.);
}

/// With the fork light, the bank they plan to keep is what the inside boot can hold up. It can
/// be stretched out over a hole, or over a ditch that is a little too deep for it.
#[test]
fn a_boot_over_a_hole_keeps_no_bend() {
    use oxel_systems::ground::{Ground, Surface};
    /// A flat ridge under the tyres, so many metres above the ground beside it.
    struct Ridge(f64);
    impl Ground for Ridge {
        fn sample(&self, x: f64, _: f64) -> Surface {
            Surface {
                height: if x.abs() > 0.2 { -self.0 } else { 0. },
                ..Surface::default()
            }
        }
    }
    impl Road for Ridge {}
    let flat = Ridge(0.);
    let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &flat);
    let r = v.build.rider.expect("a rider");
    v.feels.aims = 1.;
    v.stance.as_mut().expect("a rider").feet[0].out = 1.;
    let falls = v.topples(v.gravity);
    let mut ride = Ride::feel(&mut v, &r, &flat, 1. / 240., &falls);
    (ride.leg, ride.carrying, ride.lifts) = (1., 0., 1.);
    (ride.speed, ride.v, ride.bank) = (2., 2., 0.1);
    let [firm, ditch, hole] = [0., 0.18, 1.].map(|deep| ride.bend(&v, &r, 1., &Ridge(deep)).bank);
    assert!(firm > 0.02, "{firm}");
    assert!(v.foothold(&r, 1., &Ridge(0.18)).is_some());
    for over in [ditch, hole] {
        assert!(over.abs() < 0.2 * firm, "{firm} {ditch} {hole}");
    }
}
