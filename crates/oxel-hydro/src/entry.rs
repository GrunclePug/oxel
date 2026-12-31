//! What goes through the surface of the water from above and has edges: a hand, a
//! boot, a crate. It draws air down behind it and throws water up around it.
//!
//! Something round and wet, such as an arm, takes no air along below some 7 m/s
//! (Duez and others 2007), so nobody asks for one here.
use crate::{WATER_DENSITY, spatial::*};
use std::f64::consts::PI;

/// Air behind a disc that goes down at a constant speed, over the cube of its radius,
/// is this times (1 + 0.26 √Fr) √Fr, for Froude numbers v²/(g r) from 0.85 to 500, read
/// from fig. 14 of Bergmann and others 2009 (J Fluid Mech 633, 381, equation 4.13).
const DRAWN: [f64; 2] = [2.2, 0.26];
/// The hole behind it closes when it is this many radii times √Fr deep (their fig. 13).
const CLOSES: f64 = 2.2;
/// Below the first of these numbers the water closes over it without a hole, by
/// assumption. They measured none below 0.85.
const FROUDE: [f64; 2] = [0.5, 1.];
/// Share of the work of its drag on the first radius of the way that throws water up,
/// and how fast that rises over its own speed. By assumption.
const THROWS: f64 = 0.3;
const RISES: f64 = 1.2;

/// What goes through the surface, and the hole that it leaves there.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Entry {
    /// How far it has gone since it last came out of the water, m, endless once the
    /// water has closed over it.
    way: f64,
    /// The largest area that it opened the surface with, m².
    hole: f64,
}
impl Default for Entry {
    /// It has been under all the time.
    fn default() -> Self {
        Self {
            way: f64::INFINITY,
            hole: 0.,
        }
    }
}

/// What it does to the water in a step: air that it leaves behind it, and water that
/// it throws, in m³, and how fast that flies, m/s.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Broken {
    pub air: f64,
    pub thrown: f64,
    pub speed: f64,
}

/// Whether water opens around something with this Froude number, from 0 to 1.
fn open(froude: f64) -> f64 {
    ((froude - FROUDE[0]) / (FROUDE[1] - FROUDE[0])).clamp(0., 1.)
}

/// How fast water flies up, m/s, beside something that comes through the surface at `speed`
/// with an area of `shadow` m² across its way. Nothing where the water closes over it.
pub fn spray(speed: f64, shadow: f64, gravity: f64) -> f64 {
    let wide = (shadow / PI).sqrt();
    if wide > 0. && open(speed * speed / (gravity * wide)) > 0. {
        RISES * speed
    } else {
        0.
    }
}

impl Entry {
    /// It moves with `velocity` through the water for `dt` seconds. `shadow` is its area
    /// across that way and `opens` that of the disc which opens the water as wide, m²,
    /// see [`Form::opens`](crate::Form::opens). `wet` is the share of it in the water,
    /// which holds it back with `drag` newtons.
    pub fn go(
        &mut self,
        velocity: V,
        [shadow, opens]: [f64; 2],
        wet: f64,
        drag: f64,
        gravity: f64,
        dt: f64,
    ) -> Broken {
        // While it comes up through the surface, air follows on its upper side.
        if wet <= 0. || wet < 1. && velocity[1] >= 0. {
            *self = Self { way: 0., hole: 0. };
            return Broken::default();
        }
        // What turns broadside once it is under finds no more air than came in with it.
        if self.way == 0. || wet < 1. {
            self.hole = self.hole.max(opens);
        }
        let speed = norm(velocity);
        if !(speed > 0. && shadow > 0. && gravity > 0.) {
            return Broken::default();
        }
        let from = self.way;
        self.way += speed * dt;
        let gone = self.way;
        // The part of this step before it has gone so far.
        let within = |end: f64| gone.min(end) - from.min(end);
        let froude = |radius: f64| speed * speed / (gravity * radius);
        let wide = (shadow / PI).sqrt();
        let up = RISES * speed;
        let thrown =
            open(froude(wide)) * THROWS * drag * within(wide) * 2. / (WATER_DENSITY * up * up);
        let radius = (opens.min(self.hole) / PI).sqrt();
        let mut air = 0.;
        if radius > 0. {
            let root = froude(radius).sqrt();
            let closes = CLOSES * root * radius;
            // All of that air, evenly over the way to where the hole closes.
            let trail = DRAWN[0] / CLOSES * (1. + DRAWN[1] * root) * radius * radius;
            air = open(root * root) * trail * within(closes);
            // It does not open again for what speeds up below.
            if wet >= 1. && gone >= closes.max(wide) {
                self.way = f64::INFINITY;
            }
        }
        Broken {
            air,
            thrown,
            speed: if thrown > 0. { up } else { 0. },
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Form;

    /// A disc that comes from the air and goes on down.
    fn disc(radius: f64, speed: f64, dt: f64) -> Broken {
        let mut entry = Entry::default();
        let shadow = PI * radius * radius;
        let mut sum = Broken::default();
        entry.go([0., -speed, 0.], [shadow; 2], 0., 0., 9.81, dt);
        for _ in 0..(1. / dt) as usize {
            let drag = 0.5 * 1000. * 1.1 * shadow * speed * speed;
            let b = entry.go([0., -speed, 0.], [shadow; 2], 1., drag, 9.81, dt);
            sum = Broken {
                air: sum.air + b.air,
                thrown: sum.thrown + b.thrown,
                speed: b.speed.max(sum.speed),
            };
        }
        sum
    }

    #[test]
    fn a_disc_draws_as_much_air_under_as_was_measured() {
        // Fig. 14a: Froude number, and the air over the cube of the radius.
        for (radius, speed, measured) in [
            (0.03, 1., 6.3),
            (0.03, 2., 18.),
            (0.02, 2., 22.),
            (0.04, 1., 5.),
        ] {
            let air = disc(radius, speed, 1. / 240.).air / radius.powi(3);
            assert!(
                (air / measured - 1.).abs() < 0.2,
                "{air} radii cubed at {speed} m/s, measured {measured}"
            );
        }
    }

    #[test]
    fn it_does_not_depend_on_the_step() {
        let fine = disc(0.04, 1.5, 1. / 2000.);
        assert!(fine.air > 0. && fine.thrown > 0.);
        for rate in [15., 60., 240.] {
            let b = disc(0.04, 1.5, 1. / rate);
            assert!(
                (b.air / fine.air - 1.).abs() < 1e-9 && (b.thrown / fine.thrown - 1.).abs() < 1e-9,
                "{b:?} {fine:?}"
            );
        }
    }

    /// A hand that goes in fingers first and one that slaps, both at 2.5 m/s.
    #[test]
    fn a_hand_that_goes_in_edge_on_takes_little_air_along() {
        let hand = Form::Block {
            size: [0.09, 0.19, 0.025],
        };
        let air = |degrees: f64| {
            let (sin, cos) = degrees.to_radians().sin_cos();
            let (mut entry, mut air) = (Entry { way: 0., hole: 0. }, 0.);
            for k in 0..120 {
                let opens = hand.opens([0., cos, sin], [false, false, true]);
                air += entry
                    .go(
                        [0., -2.5, 0.],
                        [opens; 2],
                        (f64::from(k) / 20.).min(1.),
                        0.,
                        9.81,
                        1. / 240.,
                    )
                    .air;
            }
            air * 1e3
        };
        let (dips, slaps) = (air(12.), air(90.));
        assert!(
            dips < 0.15 && slaps > 2.,
            "{dips} l fingers first and {slaps} l with the palm"
        );
    }

    #[test]
    fn a_hole_that_has_closed_stays_closed() {
        let mut entry = Entry { way: 0., hole: 0. };
        let mut sink = |speed: f64, opens: f64, ticks: usize| {
            (0..ticks)
                .map(|_| {
                    entry
                        .go([0., -speed, 0.], [opens; 2], 1., 0., 9.81, 0.01)
                        .air
                })
                .sum::<f64>()
        };
        assert!(sink(1., 0.002, 40) > 0.);
        assert_eq!(sink(5., 0.03, 100), 0., "a kick far below the surface");
    }

    #[test]
    fn what_stays_under_or_goes_slowly_takes_no_air() {
        let mut entry = Entry::default();
        for _ in 0..100 {
            assert_eq!(
                entry.go([0., -2., 0.], [0.01; 2], 1., 20., 9.81, 0.01),
                Broken::default()
            );
        }
        assert_eq!(disc(0.05, 0.4, 0.01).air, 0.);
    }
}
