//! In flight the front wheel is a gyro. The grips can change how the
//! bike meets the ground while conserving the momentum of the whole.
use super::*;

type Error = [f64; 5];

/// The terminal error is e + x u + y v for steering rates u and v in
/// successive half flights. Minimize its squared length plus the work
/// price times u² + v². On a rate stop for v, solve again for u. The
/// resulting reduced cost is convex so the last clamp is exact.
fn first(e: Error, x: Error, y: Error, price: f64, limit: f64) -> f64 {
    let product = |u: Error, v: Error| -> f64 { (0..5).map(|k| u[k] * v[k]).sum() };
    let a = product(x, x) + price;
    let b = product(x, y);
    let d = product(y, y) + price;
    let g = product(x, e);
    let l = product(y, e);
    let next = ((g * b - a * l) / (a * d - b * b)).clamp(-limit, limit);
    (-(g + b * next) / a).clamp(-limit, limit)
}

impl Ride {
    pub(super) fn flight(&self, v: &Vehicle, r: &Rider, ground: &impl Road, land: f64) -> f64 {
        let [front, rear] = [&v.wheels[0], &v.wheels[1]];
        if front.grounded || rear.grounded {
            return land;
        }
        let [x, up, z] = v.forward();
        let c = x.hypot(z).max(0.1);
        let rise = up / c;
        let speed = v.velocity[0].hypot(v.velocity[2]);
        // Ballistic descent of the lower wheel, using the vertical
        // speed of the mass centre so that suspension and knee
        // movement cannot take a whole stroke off the estimate.
        let clear = front.clear(ground).min(rear.clear(ground)).max(0.);
        let vy = v.momenta().0[1] / self.mass;
        let time = (vy + vy.hypot((2. * self.g * clear).sqrt())) / self.g;
        if time <= 0. || speed <= 0. {
            return land;
        }
        let h = 0.5 * time;
        let bars = r.ways.bars;
        let load = v.body_load().inertia();
        let i = (self.roll + load[2][2]).max(1.);
        let j = (self.yaw + load[1][1]).max(1.);
        let a = 0.5 * h * self.total / i;
        let b = 0.5 * h * self.total / j;
        let towards = c - self.fork.rake * up;
        let across = self.fork.rake * c + up;
        // Implicit midpoint applied to roll and yaw momentum. Turning
        // the front wheel exchanges both about the inclined kingpin.
        let phase = |[bank, rate, side, turn, course]: [f64; 5], u: f64| {
            let half = 0.5 * h * u * self.spin;
            let free = turn + half * across / j;
            let p = (rate - half * towards / i - a * free) / (1. + a * b);
            let yaw = free + b * p;
            [
                bank + h * p / c,
                2. * p - rate,
                side - h * speed * (yaw + rise * p),
                2. * yaw - turn,
                course + h * u,
            ]
        };
        // At touchdown the front wheel should be within one bank
        // tolerance of rolling and neither tyre should be skidding.
        // Project the fork course onto the horizontal at this pitch.
        let front_error = (speed.max(0.5 * r.crawls) * r.tips).min(bars.drifts);
        let arrival = |[bank, rate, side, turn, course]: [f64; 5]| {
            let drift = side - self.height() * rate;
            let align = drift + self.a * turn - speed * (towards * course - up * bank);
            [
                bank / r.tips,
                rate / bars.rolls,
                (drift - self.b * turn) / bars.drifts,
                turn / bars.turns,
                align / front_error,
            ]
        };
        let x = [
            self.bank,
            self.rate,
            self.across,
            self.turns,
            self.fork.course,
        ];
        let zero = [0.; 5];
        let error = arrival(phase(phase(x, 0.), 0.));
        let early = arrival(phase(phase(zero, 1.), 0.));
        let late = arrival(phase(zero, 1.));
        let price = h / (self.time() * bars.swings.powi(2));
        first(error, early, late, price, v.build.steering.rate)
    }
}

#[test]
fn the_second_swing_changes_what_the_rider_should_do_now() {
    // Two yaw errors: (u−3) and (u+v+2). With unit effort price
    // the unconstrained optimum is (.8, −1.4). Limiting v to −1
    // gives 3u = 2. A still tighter stop constrains both movements.
    let e = [-3., 2., 0., 0., 0.];
    let x = [1., 1., 0., 0., 0.];
    let y = [0., 1., 0., 0., 0.];
    for flip in [-1., 1.] {
        let error = e.map(|v| flip * v);
        assert!((first(error, x, y, 1., 5.) - flip * 0.8).abs() < 1e-12);
        assert!((first(error, x, y, 1., 1.) - flip * 2. / 3.).abs() < 1e-12);
        assert_eq!(first(error, x, y, 1., 0.25), flip * 0.25);
    }
}
