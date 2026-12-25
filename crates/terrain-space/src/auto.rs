//! A hand that launches or lands by itself. It sees the instruments that a
//! player sees and gives the orders that a player can give, so what it does a
//! person can do too, only not as evenly.
use crate::{Against, Bubble, CREEP, Controls, Flight, Mark, Nose, Power, Set};

/// Pushed as hard as this when the booster gets light, m/s².
const HARD: f64 = 4. * 9.80665;
/// The climb leans over to 59 degrees from the vertical in 37 km, found by
/// trying what leaves the most fuel.
const LEAN: [f64; 3] = [37e3, 59., 0.66];
/// m/s over the ground at which air does the rest, and what the engines keep for
/// the landing.
const SLOW: f64 = 2000.;
const KEEPS: f64 = 900.;
/// It is down here by then, m. A fall from higher up would crush it in the air.
const DEEP: f64 = 60e3;
/// From this high it chooses where to stand, m, among all that is as near as it is
/// high, and no farther away than this. It looks again every second, for so many
/// seconds, and changes its mind for a place that is flatter by so many degrees.
const SEES: f64 = 150.;
const REACH: f64 = 60.;
const LOOKS: f64 = 40.;
const BETTER: f64 = 1.;
/// m/s over the ground at which it turns upright and stands on its flames.
const UPRIGHT: f64 = 25.;
/// How much of the way to its place it goes in a second. A full ship takes some 3 s to
/// lean over, and with 0.4 it went round and round the place.
const NEARER: f64 = 0.15;
const STRAIGHT: f64 = 2.;
/// Above this the cover on the roof is of no use, m.
const THIN: f64 = 95e3;

#[derive(Clone, Copy, Debug, PartialEq)]
enum Step {
    /// Straight up, then leaning over.
    Climb,
    /// Until it is fast enough to stay.
    Orbit,
    /// Turns against its speed and slows down until it comes down.
    Fall,
    /// Waits for the moment to brake.
    Coast,
    Brake,
    /// Stands on its flames and sinks.
    Sink,
    Done,
}

#[derive(Clone, Debug)]
pub struct Auto {
    step: Step,
    /// rad through east, and m over the sea.
    heading: f64,
    height: f64,
    /// Seconds in this step.
    since: f64,
    /// Where it wants to stand, once it has seen the ground.
    spot: Option<Mark>,
    /// Seconds since it saw that first, and since it looked last.
    chose: f64,
    looked: f64,
    last: f64,
    /// How fast time may run while it waits.
    pub warp: f64,
}

/// The way against its speed over the ground, rad from north through east.
fn against(f: &Flight) -> f64 {
    let (p, v) = f.fixed();
    let up = f.sky.planet(f.about()).shape().normal(p).0;
    let over = crate::compass(up).inverse() * -v;
    over.x.atan2(-over.z)
}

impl Auto {
    /// Up from the ground into a round orbit at this height.
    pub fn launch(heading: f64, height: f64) -> Self {
        Self {
            step: Step::Climb,
            heading,
            height,
            since: 0.,
            spot: None,
            chose: 0.,
            looked: 0.,
            last: f64::NAN,
            warp: 1.,
        }
    }
    /// Down to the ground from an orbit or a fall.
    pub fn land() -> Self {
        Self {
            step: Step::Fall,
            warp: 1000.,
            ..Self::launch(0., 0.)
        }
    }
    pub fn done(&self) -> bool {
        self.step == Step::Done
    }
    fn next(&mut self, step: Step) {
        (self.step, self.since) = (step, 0.);
    }
    /// Against the wind, a little faster than it can sink.
    fn sink(&mut self, f: &mut Flight) {
        f.legs(true);
        (f.nose, f.pilot.power) = (Nose::Hover, Power::Climb(-10.));
        self.next(Step::Sink);
    }

    /// Gives the orders for one frame and returns what the stick does.
    pub fn fly(&mut self, f: &mut Flight) -> Controls {
        let now = f.time.seconds();
        let passed = if self.last.is_nan() {
            0.
        } else {
            now - self.last
        };
        self.since += passed;
        self.last = now;
        let i = f.instruments();
        let mut hands = Controls::default();
        let sky = f.sky.clone();
        let planet = sky.planet(i.about);
        let gm = planet.gm;
        let free = f.free();
        let r = free.p.length();
        f.warp = 1.;
        if [Set::Main, Set::Landing]
            .iter()
            .all(|s| f.ship.strength(*s, 0.)[0] <= 0.)
        {
            self.next(Step::Done);
        }
        match self.step {
            Step::Climb => {
                f.legs(false);
                let [height, most, bend] = LEAN;
                let mut rise =
                    90. - most * ((i.altitude - 300.).max(0.) / height).min(1.).powf(bend);
                if i.altitude > height {
                    // Out of the thick air it follows its path.
                    rise = rise.min(free.v.normalize().dot(free.p / r).asin().to_degrees());
                }
                f.nose = Nose::Toward {
                    rise: rise.to_radians(),
                    heading: self.heading,
                };
                let [thrust, flow] = f.ship.strength(Set::Booster, 0.);
                f.pilot.power = Power::Share(
                    Set::Booster,
                    (HARD * f.ship.weighed.mass / thrust.max(1.)).min(1.),
                );
                // The last second of its fuel stays behind.
                if f.ship.fuel([4, 5]) < 0.4 * flow {
                    f.pilot.power = Power::Share(Set::Main, 1.);
                    f.stage();
                    self.next(Step::Orbit);
                }
            }
            Step::Orbit => {
                if i.altitude > THIN && f.ship.stages() > 0 {
                    f.stage();
                }
                // Level at the right height when the speed is there: what it
                // pushes up falls evenly with time.
                let around = free.p.cross(free.v).length() / r;
                let [thrust, flow] = f.ship.strength(Set::Main, 0.);
                let need = ((gm / r).sqrt() - around).max(0.);
                let left =
                    (f.ship.weighed.mass / flow * (1. - (-need * flow / thrust).exp())).max(8.);
                let up = 6. * (self.height - i.altitude) / (left * left) - 4. * i.climb / left
                    + gm / r / r
                    - around * around / r;
                let rise = (up * f.ship.weighed.mass / thrust).clamp(-0.5, 0.9).asin();
                f.nose = Nose::Toward {
                    rise,
                    heading: self.heading,
                };
                f.pilot.power = Power::Share(Set::Main, 1.);
                if i.orbit.low - planet.shape().radius > self.height - 25e3
                    || f.ship.fuel([0, 1]) < 50.
                {
                    f.pilot.power = Power::Off;
                    (f.nose, f.against) = (Nose::Ahead, None);
                    self.next(Step::Done);
                }
            }
            // Near the ground and slow there is nothing to brake.
            Step::Fall
                if matches!(f.bubble(), Bubble::Ground { .. })
                    && f.fixed().1.length() < UPRIGHT =>
            {
                self.sink(f)
            }
            Step::Fall => {
                (f.nose, f.against) = (Nose::Back, Some(Against::Ground));
                // Out of an orbit into air the engines have to slow it down, or its
                // skin burns through. The rest is for the landing.
                let fast = planet.air.is_some() && i.speed > SLOW && i.reserve > KEEPS;
                // Deep enough that hills change little, not so deep that it falls.
                let deep = planet.air.as_ref().map_or(-20e3, |a| 0.4 * a.top);
                if fast {
                    if self.since > 12. {
                        let around = free.p.cross(free.v).length() / r;
                        let [thrust, flow] = f.ship.strength(Set::Main, 0.);
                        let left = f.ship.weighed.mass / flow
                            * (1. - (-(i.speed - SLOW) * flow / thrust).exp());
                        let sinks = ((i.altitude - DEEP) / left.max(10.)).clamp(0., 600.);
                        let up = gm / r / r - around * around / r - 0.05 * (i.climb + sinks);
                        let rise = (up * f.ship.weighed.mass / thrust).clamp(0., 0.8).asin();
                        f.nose = Nose::Toward {
                            rise,
                            heading: against(f),
                        };
                        f.pilot.power = Power::Share(Set::Main, 1.);
                    }
                } else if i.arrival.is_some()
                    || matches!(f.bubble(), Bubble::Ground { .. })
                    || i.orbit.low < planet.shape().radius + deep
                {
                    f.pilot.power = Power::Off;
                    self.next(Step::Coast);
                } else if self.since > 12. {
                    // The small engines stop to the metre a second.
                    f.pilot.power = Power::Share(Set::Landing, 1.);
                }
            }
            Step::Coast => {
                f.warp = self.warp;
                if i.brake.is_some_and(|b| b.wait <= 0.) {
                    f.pilot.power = Power::Share(Set::Main, 1.);
                    f.legs(true);
                    self.next(Step::Brake);
                }
            }
            Step::Brake => {
                if i.speed < UPRIGHT {
                    self.sink(f);
                }
            }
            Step::Sink => {
                // Five seconds above the ground and gently at the end, but no
                // faster than half of what its engines have to spare can stop. A
                // hover never brakes harder than with the weight here.
                let pull = gm / r / r;
                let spare = [Set::Landing, Set::Main]
                    .map(|s| f.ship.strength(s, 0.)[0] / f.ship.weighed.mass - pull);
                let spare = if spare[0] > 0.2 * pull {
                    spare[0]
                } else {
                    spare[1]
                };
                let mut slow = (i.height / 5.)
                    .min((spare.clamp(0., pull) * i.height).sqrt())
                    .clamp(1.1, 40.);
                // First it stands still, then it goes down.
                let along = i.over[0].hypot(i.over[1]);
                if along > 1. + i.height / 20. && i.height < 60. {
                    slow = 0.5;
                }
                f.pilot.power = Power::Climb(-slow);
                f.pilot.creep = (0.15 * i.height).clamp(CREEP, 10.);
                if self.spot.is_some() {
                    self.chose += passed;
                    self.looked += passed;
                }
                let looks = self.spot.is_none()
                    || self.looked > 1. && self.chose < LOOKS && i.height > 0.1 * SEES;
                if i.height < SEES && looks {
                    self.looked = 0.;
                    let was = self
                        .spot
                        .map_or(f64::INFINITY, |s| s.leans() - BETTER.to_radians());
                    self.spot = f
                        .flattest(i.height.clamp(0.1 * SEES, REACH))
                        .filter(|m| m.leans() < was)
                        .or(self.spot);
                }
                // Over there first, and slower the closer it is. Then down, and the last of
                // it straight: a foot that goes along the ground breaks off.
                if let Some([left, ahead]) = self
                    .spot
                    .filter(|_| i.height > STRAIGHT)
                    .and_then(|s| f.way_to(s.place))
                {
                    let push = |way: f64| (NEARER * way / f.pilot.creep).clamp(-1., 1.);
                    (hands.turn.x, hands.turn.z) = (push(ahead), -push(left));
                    if i.height < 20. && left.hypot(ahead) > 3. {
                        f.pilot.power = Power::Climb(0.);
                    }
                }
                let lies = i.height < 0.3 && i.climb.abs() < 0.1 && along < 0.1;
                if lies || f.ship.legs.iter().filter(|l| l.load > 0.).count() > 2 {
                    f.pilot.power = Power::Off;
                    self.next(Step::Done);
                }
            }
            Step::Done => {}
        }
        hands
    }
}
