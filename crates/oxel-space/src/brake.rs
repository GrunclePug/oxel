//! When to brake for a landing, and where the ship will come down.
use crate::{Course, End, Free, Sky};
use glam::DVec3;
use oxel_systems::Time;
use std::sync::Arc;

/// The latest burn that still ends above the ground.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Brake {
    /// Seconds until it has to be ordered. Below 0 it is too late for the
    /// height that was asked for.
    pub wait: f64,
    /// How long it takes, s, and how much speed it gives.
    pub burn: f64,
    pub speed: f64,
    /// Where it ends, planet-fixed.
    pub over: DVec3,
}

/// What the engines give.
#[derive(Clone, Copy, Debug)]
pub struct Push {
    pub thrust: f64,
    pub flow: f64,
    pub mass: f64,
    /// Seconds from the order until half of the thrust is there.
    pub lag: f64,
    /// m² that the ship turns against the wind, times its drag coefficient.
    pub drag: f64,
    /// kg that there are to burn.
    pub fuel: f64,
    /// How many times its weight the planet pulls, see [`crate::Flight::pull`].
    pub pull: f64,
}

impl Push {
    /// kg that are left after so many seconds.
    fn left(&self, burn: f64) -> f64 {
        (self.mass - self.flow * burn).max(0.05 * self.mass)
    }
    /// m/s from a burn of so many seconds, while the ship gets lighter
    /// (Tsiolkovsky 1903).
    fn gives(&self, burn: f64) -> f64 {
        self.thrust / self.flow * (self.mass / self.left(burn)).ln()
    }
}

/// Slower than this over the ground, a braking ship looks at all it flies over,
/// m/s. Its last kilometres are nearly level and low.
const LEVEL: f64 = 500.;

/// Lowest height over the ground, on the last stretch, of a burn at full thrust
/// against the speed over the ground until that is used up. Also the seconds it
/// takes and where it ends. `None` if it takes more than `most` seconds.
fn trial(
    sky: &Sky,
    from: Free,
    t: Time,
    rest: f64,
    push: Push,
    most: f64,
) -> Option<(f64, f64, DVec3)> {
    let planet = sky.planet(from.about);
    let pole = planet.pole();
    let spin = pole * planet.turning.spin();
    let ground = |p: DVec3, at: f64| -> (f64, DVec3) {
        let fixed = planet.turn(t, rest + at).inverse() * p;
        let (up, height) = planet.shape().normal(fixed);
        (height - planet.land(up, height, 30.), fixed)
    };
    // The sea lies up to 20 km lower at the poles. Here it is as far out as where
    // this begins.
    let low_radius = from.p.length()
        - planet
            .shape()
            .normal(planet.turn(t, rest).inverse() * from.p)
            .1;
    let slowed = |p: DVec3, v: DVec3, s: f64| {
        let over = v - spin.cross(p);
        let thick = planet.air.as_ref().map_or(0., |a| {
            let height = p.length() - low_radius;
            if height < a.top {
                a.at(height.max(0.)).density()
            } else {
                0.
            }
        });
        over.normalize_or_zero() * (push.thrust + 0.5 * thick * push.drag * over.length_squared())
            / push.left(s)
    };
    let falls = |p: DVec3| planet.pull_with(p, pole) * push.pull;
    let rate = |p: DVec3, v: DVec3, s: f64| falls(p) - slowed(p, v, s);
    let (mut p, mut v, mut s, mut low) = (from.p, from.v, 0., f64::INFINITY);
    for i in 0..2000 {
        let over = (v - spin.cross(p)).length();
        // It ends at 1 m/s. Direction means little below that.
        if over < 1. {
            break;
        }
        // Air that slows it a lot, or that gets a third thicker in one step,
        // needs shorter ones.
        let dive = if planet.air.is_some() {
            2e3 / v.dot(p.normalize()).abs().max(1.)
        } else {
            4.
        };
        let slows = slowed(p, v, s);
        let h = (0.2 * over / slows.length()).min(dive).clamp(1e-3, 4.);
        let (v1, a1) = (v, falls(p) - slows);
        let (v2, a2) = (
            v + a1 * h / 2.,
            rate(p + v1 * h / 2., v + a1 * h / 2., s + h / 2.),
        );
        let (v3, a3) = (
            v + a2 * h / 2.,
            rate(p + v2 * h / 2., v + a2 * h / 2., s + h / 2.),
        );
        let (v4, a4) = (v + a3 * h, rate(p + v3 * h, v + a3 * h, s + h));
        p += (v1 + 2. * v2 + 2. * v3 + v4) * h / 6.;
        v += (a1 + 2. * a2 + 2. * a3 + a4) * h / 6.;
        s += h;
        if s > most {
            return None;
        }
        // Far too late, it sinks into the ground long before it stops. So far below
        // the sea nobody has to know the hills.
        let sunk = i % 8 == 0 && p.length() - low_radius < -30e3;
        if sunk || over < LEVEL {
            let (height, at) = ground(p, s);
            low = low.min(height);
            if height < -20e3 {
                return Some((height, s, at));
            }
        }
    }
    let (height, at) = ground(p, s);
    Some((low.min(height), s, at))
}

impl Brake {
    /// The same in a fall through air, where the way ahead is not known: what is
    /// left if it brakes now, and how long it takes to fall that far. `None`
    /// while the fuel cannot stop it: the air has to do more first.
    pub fn falling(sky: &Sky, from: Free, now: Time, push: Push, spare: f64) -> Option<Self> {
        let push = Push {
            thrust: 0.9 * push.thrust,
            flow: 0.9 * push.flow,
            ..push
        };
        let (left, burn, over) = trial(sky, from, now, 0., push, push.fuel / push.flow)?;
        let down = (-from.v.dot(from.p.normalize())).max(1.);
        Some(Self {
            wait: (left - spare) / down - push.lag,
            burn,
            speed: push.gives(burn),
            over,
        })
    }
    /// Looks for the latest moment on a course that keeps the ship `spare`
    /// metres above the ground, `None` if the course does not come down. `now` is
    /// in seconds after the start of the course.
    pub fn plan(sky: &Arc<Sky>, course: &Course, now: f64, push: Push, spare: f64) -> Option<Self> {
        // A tenth of the thrust stays for what no plan knows: the start of the
        // pumps, the hills, the hand that is late.
        let push = Push {
            thrust: 0.9 * push.thrust,
            flow: 0.9 * push.flow,
            ..push
        };
        let (end, why) = course.end()?;
        if why != End::Ground || push.thrust <= 0. {
            return None;
        }
        let fly = |t: f64| {
            trial(sky, course.at(t), course.start, t, push, f64::INFINITY)
                .expect("it may burn for ever")
        };
        let (mut early, mut late) = (now, end);
        if fly(early).0 > spare {
            // To a tenth of a second.
            while late - early > 0.1 {
                let mid = 0.5 * (early + late);
                if fly(mid).0 > spare {
                    early = mid
                } else {
                    late = mid
                }
            }
        }
        let (_, burn, over) = fly(early);
        Some(Self {
            wait: early - now - push.lag,
            burn,
            speed: push.gives(burn),
            over,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A long burn makes a ship light, and that is worth speed.
    #[test]
    fn a_brake_in_a_fall_counts_what_it_burns() {
        let sky = Sky::solar();
        let about = sky.find("Moon").expect("the sky has a Moon");
        let r = sky.planet(about).shape().radius + 60e3;
        let from = Free {
            about,
            p: DVec3::X * r,
            v: DVec3::X * -500.,
        };
        let push = Push {
            thrust: 200e3,
            flow: 60.,
            mass: 25e3,
            lag: 0.,
            drag: 0.,
            fuel: 20e3,
            pull: 1.,
        };
        let brake = Brake::falling(&sky, from, Time(0), push, 150.).expect("it has the fuel");
        // The speed, and what gravity adds to it on the way.
        let near = 500. + 1.55 * brake.burn;
        assert!(
            (brake.speed / near - 1.).abs() < 0.03,
            "{brake:?} and not {near}"
        );
        // Three times the weight needs an earlier one.
        let heavy = Push { pull: 3., ..push };
        let heavy = Brake::falling(&sky, from, Time(0), heavy, 150.).expect("it has the fuel");
        assert!(
            heavy.wait < brake.wait - 5. && heavy.burn > 1.3 * brake.burn,
            "{heavy:?}"
        );
    }
}
