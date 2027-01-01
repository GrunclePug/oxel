//! Braking into a bend. The two discs share one lever. At each tyre
//! the brake and side force share the same load. Work per unit of
//! total mass throughout, so force and load have units of m/s².
use super::*;

// The tyre can hold hypot(B u, Y) ≤ μ (N + D u) at lever fraction u.
// The difference of left and right is convex. If zero is feasible,
// solve for the end of the feasible interval containing it.
fn disc(brake: f64, load: f64, transfer: f64, side: f64, mu: f64) -> f64 {
    let b = load * mu;
    let c = transfer * mu;
    if side > b {
        return 0.;
    }
    if brake.hypot(side) <= b + c {
        return 1.;
    }
    // A u² − 2 P u − C = 0. On the unloading tyre P < 0.
    // Rationalise the root there, including when A passes through 0.
    let square = brake * brake - c * c;
    let cross = b * c;
    let room = (b * b - side * side).max(0.);
    let root = (cross * cross + square * room).max(0.).sqrt();
    if cross < 0. {
        room / (root - cross)
    } else if square > 0. {
        (root + cross) / square
    } else {
        0.
    }
}

impl Vehicle {
    /// Remember the bend when they take the lever. The player can
    /// still ask for a new turn with the brake held.
    pub(in crate::rigid::rider) fn takes_lever(&mut self, r: &Rider, input: Controls) {
        let first = input.brake && self.braking == 0.;
        let entry = first.then(|| ease(self.lean()[0].abs() / r.tips - 1.));
        let s = self.stance.as_deref_mut().expect("a rider at the bars");
        s.lever = if input.brake {
            let angle = self.build.steering.lock * input.steer.abs();
            entry.unwrap_or(s.lever).max(ease(angle / r.tips))
        } else {
            0.
        };
    }
}

impl Ride {
    pub(super) fn full_brakes(&self, v: &Vehicle) -> [f64; 2] {
        [0, 1].map(|i| {
            let w = &v.wheels[i];
            w.mount.brake / (self.mass * (w.mount.tyre.radius - w.deflection).max(0.01))
        })
    }

    pub(super) fn squeeze(&self, v: &Vehicle, r: &Rider) -> f64 {
        let bend = v.stance.as_deref().expect("a rider at the bars").lever;
        if bend == 0. || self.speed <= 0. {
            return 1.;
        }
        let bank = self.bank - self.road.level;
        let fall = bank + self.time() * self.rate;
        // Leave the lever alone once both the bank and where it is
        // heading are upright. Hand over to the feet at a crawl.
        // Straight across a slope the balanced bank is a little off
        // upright. That is no bend as long as the frame stays upright
        // and the heading stays the same.
        let bends = (self.speed * self.turns / self.g).atan();
        let frame = [self.lean, self.lean + self.time() * self.rate, bends];
        let frame = frame.into_iter().fold(0., |most: f64, x| most.max(x.abs()));
        let lean = bank.abs().max(fall.abs()).min(frame);
        let share = ease(self.speed / r.crawls) * ease(lean / r.tips - 1.) * bend;
        if share == 0. {
            return 1.;
        }

        // Catch the growing lean. A yaw correction over one fall
        // time takes J |r| / T more moment, of either sign. Leave
        // that margin at each end, since either can lose its grip.
        let angle = self
            .crown
            .force(fall.abs().min(std::f64::consts::FRAC_PI_2));
        let y = self.g * angle.tan();
        let yaw = self.yaw * self.turns.abs() / (self.mass * self.time());
        let span = self.a + self.b;
        let fore = (self.b * y + yaw) / span;
        let aft = (self.a * y + yaw) / span;

        // Transferring h (Bf + Br) u / L to the front can run the
        // rear out of side force well before the front tyre locks.
        let [front, rear] = self.full_brakes(v);
        let transfer = self.height() * (front + rear) / span;
        let norm = self.g / span;
        let grip = r.most;
        let f = disc(front, norm * self.b, transfer, fore, grip * self.front.grip);
        let r = disc(rear, norm * self.a, -transfer, aft, grip * self.rear.grip);
        1. - share * (1. - f.min(r).clamp(0., 1.))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_systems::ground::{Ground, Surface};

    struct Level;
    impl Ground for Level {
        fn sample(&self, _: f64, _: f64) -> Surface {
            Surface::default()
        }
    }
    impl Road for Level {}

    #[test]
    fn a_shared_lever_runs_out_of_rear_load_first() {
        // Bf = Br = 4, Nf = Nr = 5. For Y = 3 the rear would take
        // all the lever at static load. Transfer cuts it to 0.4.
        let front = disc(4., 5., 4., 3., 1.);
        let rear = disc(4., 5., -4., 3., 1.);
        assert_eq!(front, 1.);
        assert_eq!(rear, 0.4);
        assert_eq!(disc(0., 5., -10., 0., 1.), 0.5);
        assert_eq!(disc(4., 5., -4., 5., 1.), 0.);
        assert_eq!(disc(4., 5., -4., 3., 0.5), 0.);
    }

    #[test]
    fn each_wheel_stays_inside_its_circle_at_the_limit() {
        for change in [-6., -4., -1., 0., 1., 4., 6.] {
            for lateral in [0., 1., 3., 4., 5.] {
                let u = disc(4., 5., change, lateral, 1.);
                let error = |x: f64| (4. * x).hypot(lateral) - (5. + change * x);
                assert!((0. ..=1.).contains(&u) && error(u) <= 1e-12);
                assert!(u == 1. || error(u + 1e-5) > 0.);
            }
        }
    }

    #[test]
    fn a_bump_in_a_straight_stop_cannot_ease_the_lever() {
        let mut v = Vehicle::new(crate::fleet::motorcycle());
        let r = v.build.rider.unwrap();
        let mut input = Controls {
            brake: true,
            ..Controls::default()
        };
        let share = |v: &Vehicle| v.stance.as_deref().unwrap().lever;
        v.takes_lever(&r, input);
        assert_eq!(share(&v), 0.);
        v.braking = 1.;
        v.orientation = turn(Z, -0.2);
        v.takes_lever(&r, input);
        assert_eq!(share(&v), 0.);
        input.steer = 1.;
        v.takes_lever(&r, input);
        assert_eq!(share(&v), 1.);
        input.brake = false;
        v.takes_lever(&r, input);
        assert_eq!(share(&v), 0.);
        v.braking = 0.;
        input.steer = 0.;
        input.brake = true;
        v.takes_lever(&r, input);
        assert_eq!(share(&v), 1.);
    }

    #[test]
    fn the_lever_comes_all_the_way_back_on_when_upright() {
        let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &Level);
        let r = v.build.rider.unwrap();
        v.velocity = scale(Z, 10.);
        v.orientation = turn(Z, -0.18);
        v.sync_wheels();
        let input = Controls {
            brake: true,
            ..Controls::default()
        };
        v.takes_lever(&r, input);
        v.stance.as_deref_mut().unwrap().knows = [Some([0.3, 0.4, 0.6]); 2];
        let falls = v.topples(v.gravity);
        let mut ride = Ride::feel(&mut v, &r, &Level, 1. / 240., &falls);
        let lever = ride.squeeze(&v, &r);
        assert!(lever > 0. && lever < 1.);
        ride.bank = ride.road.level;
        ride.rate = 0.;
        assert_eq!(ride.squeeze(&v, &r), 1.);
        ride.bank -= 0.18;
        ride.speed = 0.;
        assert_eq!(ride.squeeze(&v, &r), 1.);
        // Straight on across a firm slope of 30°, upright, with the latch of the bend still set.
        let crown = ride.crown;
        let slope = 30_f64.to_radians();
        ride.speed = 10.;
        ride.road.slope = slope;
        ride.road.level = slope + crown.bank(-slope);
        (ride.lean, ride.bank, ride.rate, ride.turns) = (0., 0., 0., 0.);
        assert!(ride.road.level.abs() > r.tips);
        assert_eq!(ride.squeeze(&v, &r), 1.);
        // Still in the bend there.
        ride.turns = 0.3;
        assert!(ride.squeeze(&v, &r) < 1.);
    }

    #[test]
    fn a_straight_stop_keeps_the_whole_lever_on_every_step() {
        let mut road = Level;
        let mut v = Vehicle::new(crate::fleet::motorcycle()).put(0., 0., 0., &road);
        let r = v.build.rider.unwrap();
        v.roll_at(10.);
        let input = Controls {
            brake: true,
            ..Controls::default()
        };
        let dt = 1. / 240.;
        for _ in 0..3 * 240 {
            // Read the actual hand command on a copy. Only step the rider
            // on the real machine once, including the first press.
            let mut probe = v.clone();
            let mut hands = probe.drives(input);
            assert!(probe.takes_bars(&r, &mut hands, dt));
            probe.braking = 1.;
            assert_eq!(probe.rides(&r, hands, &road, dt).brakes, 1.);
            v.step(dt, input, &mut road);
            assert_eq!(v.braking, 1.);
        }
        assert!(v.speed() < 0.15 && !v.fallen);
    }
}
