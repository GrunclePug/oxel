//! A hand that launches or lands by itself. It sees the instruments that a
//! player sees and gives the orders that a player can give, so what it does a
//! person can do too, only not as evenly.
use crate::{
    Against, AutoParams, Bubble, CREEP, Controls, Flight, Instruments, Mark, Nose, Power, Set,
};
use glam::DVec3;

/// kg in the tanks of a booster at which it counts as empty.
const DREGS: f64 = 1.;
/// The stores of a booster in a design that has one.
const BOOSTER: [usize; 2] = [4, 5];
/// Slower than this, m/s, whatever lies on the ground has come down, and whatever
/// swims, which goes up and down with the water.
const CALM: f64 = 0.1;
const BOBS: f64 = 0.5;
/// Seconds after which a ship that still lies on the ground will not leave it.
const STUCK: f64 = 20.;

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
    /// Low or climbing, and fast over the ground: stops that without coming down.
    Level,
    /// Stands on its flames and sinks.
    Sink,
    Done,
}

#[derive(Clone, Debug)]
pub struct Auto {
    pub params: AutoParams,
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
    /// Seconds since it first touched the ground, until it is well clear of it again.
    stood: f64,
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
            params: AutoParams::default(),
            step: Step::Climb,
            heading,
            height,
            since: 0.,
            spot: None,
            chose: 0.,
            looked: 0.,
            stood: 0.,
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
    /// Short name of the phase the autopilot is in, for instruments.
    pub fn phase(&self) -> &'static str {
        match self.step {
            Step::Climb => "Climb",
            Step::Orbit => "Orbit",
            Step::Fall => "Deorbit",
            Step::Coast => "Coast",
            Step::Brake => "Brake",
            Step::Level => "Level",
            Step::Sink => "Touchdown",
            Step::Done => "Done",
        }
    }
    fn next(&mut self, step: Step) {
        (self.step, self.since) = (step, 0.);
    }
    /// Switches everything off for good.
    fn end(&mut self, f: &mut Flight) {
        f.pilot.power = Power::Off;
        self.next(Step::Done);
    }
    /// Whether its engines push within 45 degrees of a direction in the axes of the
    /// ship. Large ones at full thrust that point elsewhere drive it into the ground.
    fn aims(&self, i: &Instruments, way: DVec3) -> bool {
        i.push.angle_between(way) < self.params.askew
    }
    /// Full thrust against its speed, once it points there.
    fn brake(&self, f: &mut Flight, i: &Instruments) {
        f.pilot.power = if self.aims(i, -i.ahead) {
            Power::Share(f.ship.brakes(), 1.)
        } else {
            Power::Off
        };
    }
    /// Stops what it has of speed over the ground while it keeps its height, its
    /// engines always over the horizon.
    fn level(&self, f: &mut Flight, i: &Instruments, pull: f64) {
        let set = f.ship.brakes();
        let most = 0.9 * f.ship.strength(set, f.ship.outside)[0] / f.ship.weighed.mass;
        if most <= pull {
            // Too weak to hold it. All it can do is to push up.
            (f.nose, f.pilot.power) = (Nose::Up, Power::Share(set, 1.));
            return;
        }
        // Up to where there is room again, and never fast.
        let wish = ((self.params.low - i.height) / 5.).clamp(-5., 15.);
        let up = (pull + (wish - i.climb) / 2.).clamp(0.5 * pull, most);
        let along = i.over[0].hypot(i.over[1]);
        let least = if set == Set::Main { 0.3 * most } else { 0. };
        let push = (along / 3.).hypot(up).clamp(least, most);
        // Never flatter than this, so that all it gives still holds it up a little.
        let rise = (up / push).min(1.).asin().max(10_f64.to_radians());
        f.nose = Nose::Toward {
            rise,
            heading: against(f),
        };
        // Level and against its speed, in the axes of the ship.
        let back = -(i.ahead - i.up * i.ahead.dot(i.up)).normalize_or_zero();
        f.pilot.power = if self.aims(i, i.up * rise.sin() + back * rise.cos()) {
            Power::Share(set, push / most * 0.9)
        } else if self.aims(i, i.up) {
            // It holds its height while it turns.
            Power::Climb(wish.max(0.))
        } else {
            Power::Off
        };
    }
    /// Against the wind, a little faster than it can sink.
    fn sink(&mut self, f: &mut Flight) {
        f.legs(true);
        (f.nose, f.pilot.power) = (Nose::Hover, Power::Climb(-10.));
        self.next(Step::Sink);
    }
    /// Nothing is left to land: it lies on the ground or swims.
    fn down(&self, f: &Flight, i: &Instruments) -> bool {
        let over = i.over[0].hypot(i.over[1]);
        let lies = f.ship.lies();
        let swims = f.ship.afloat && i.climb.abs() < BOBS;
        match self.step {
            Step::Climb | Step::Done => false,
            Step::Orbit => f.ship.asleep || lies && self.since > STUCK,
            // One foot that touches is no landing yet.
            Step::Sink => f.ship.asleep || swims || lies && i.climb.abs() < CALM && over < CALM,
            _ => f.ship.asleep || swims || lies,
        }
    }

    /// Gives the orders for one frame and returns what the stick does.
    pub fn fly(&mut self, f: &mut Flight) -> Controls {
        let p = self.params;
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
        let gm = planet.gm * f.pull;
        let free = f.free();
        let r = free.p.length();
        f.warp = 1.;
        if [Set::Main, Set::Landing]
            .iter()
            .all(|s| f.ship.strength(*s, 0.)[0] <= 0.)
        {
            self.next(Step::Done);
        }
        if self.down(f, &i) {
            self.end(f);
            return hands;
        }
        // Close to the ground without the room for a fall. Against a climb the nose would
        // point at the ground, and without engines it would soon be there.
        let along = i.over[0].hypot(i.over[1]);
        if matches!(self.step, Step::Fall | Step::Coast | Step::Brake)
            && matches!(f.bubble(), Bubble::Ground { .. })
            && (i.climb > 0. || i.height < p.low && self.step != Step::Brake)
            && (i.climb > 0. || along > p.upright)
        {
            if along > p.upright {
                f.against = Some(Against::Ground);
                f.legs(true);
                self.next(Step::Level);
            } else {
                self.sink(f);
            }
        }
        match self.step {
            Step::Climb => {
                f.legs(false);
                let (height, most, bend) = (p.turn_height, p.turn_angle.to_degrees(), p.turn_bend);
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
                    (p.hard * f.ship.weighed.mass / thrust.max(1.)).min(1.),
                );
                // The last second of its fuel stays behind. A hand may have let go of the
                // booster before, and then the next stage is the cover on the roof.
                let left = if f.ship.stores.len() > BOOSTER[1] {
                    f.ship.fuel(BOOSTER)
                } else {
                    0.
                };
                let gone = thrust <= 0. && left < DREGS;
                if thrust <= 0. || left < 0.4 * flow {
                    f.pilot.power = Power::Share(Set::Main, 1.);
                    if !gone {
                        f.stage();
                    }
                    self.next(Step::Orbit);
                }
            }
            // Without them it gets no faster.
            Step::Orbit if !f.ship.ready(Set::Main) => {
                (f.nose, f.against) = (Nose::Ahead, None);
                self.end(f);
            }
            Step::Orbit => {
                if i.altitude > p.thin && f.ship.stages() > 0 {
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
                if i.orbit.low - planet.shape().radius > self.height - 25e3 {
                    f.pilot.power = Power::Off;
                    (f.nose, f.against) = (Nose::Ahead, None);
                    self.next(Step::Done);
                }
            }
            // Near the ground and slow there is nothing to brake.
            Step::Fall | Step::Coast
                if matches!(f.bubble(), Bubble::Ground { .. })
                    && f.fixed().1.length() < p.upright =>
            {
                self.sink(f)
            }
            Step::Fall => {
                (f.nose, f.against) = (Nose::Back, Some(Against::Ground));
                // Out of an orbit into air the engines have to slow it down, or its
                // skin burns through. The rest is for the landing.
                let set = f.ship.brakes();
                let [thrust, flow] = f.ship.strength(set, 0.);
                let left = f.ship.weighed.mass - 0.98 * f.ship.burnable(set);
                let gives = thrust / flow.max(1e-9) * (f.ship.weighed.mass / left).ln();
                let fast = planet.air.is_some() && i.speed > p.slow && gives > p.keeps;
                // Deep enough that hills change little, not so deep that it falls.
                let deep = planet.air.as_ref().map_or(-20e3, |a| 0.4 * a.top);
                if fast {
                    if self.since > 12. {
                        let around = free.p.cross(free.v).length() / r;
                        let left = f.ship.weighed.mass / flow
                            * (1. - (-(i.speed - p.slow) * flow / thrust).exp());
                        let sinks = ((i.altitude - p.deep) / left.max(10.)).clamp(0., 600.);
                        let up = gm / r / r - around * around / r - 0.05 * (i.climb + sinks);
                        let rise = (up * f.ship.weighed.mass / thrust).clamp(0., 0.8).asin();
                        f.nose = Nose::Toward {
                            rise,
                            heading: against(f),
                        };
                        f.pilot.power = Power::Share(set, 1.);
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
                    self.brake(f, &i);
                    f.legs(true);
                    self.next(Step::Brake);
                }
            }
            Step::Brake => {
                if i.speed < p.upright {
                    self.sink(f);
                } else {
                    self.brake(f, &i);
                }
            }
            Step::Level => {
                if along < p.upright {
                    self.sink(f);
                } else {
                    self.level(f, &i, gm / r / r);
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
                    || self.looked > 1. && self.chose < p.looks && i.height > 0.1 * p.sees;
                if i.height < p.sees && looks {
                    self.looked = 0.;
                    // Not further than the spot radius, also where a player has made that
                    // smaller than a tenth of the spot height.
                    let reach = i.height.max(0.1 * p.sees).min(p.reach);
                    let near = f.flattest(reach);
                    // Over the sea or cliffs it looks further for a place to stand on.
                    let ashore = self.spot.is_some_and(|s| s.carries());
                    let found = near
                        .filter(|m| m.carries() || ashore || p.shore <= reach)
                        .or_else(|| f.flattest(p.shore))
                        .or(near);
                    self.spot = found
                        .filter(|m| self.spot.is_none_or(|s| m.beats(&s, p.better)))
                        .or(self.spot);
                }
                // Over there first, and slower the closer it is. Then down, and the last of
                // it straight: a foot that goes along the ground breaks off.
                if let Some([left, ahead]) = self
                    .spot
                    .filter(|_| i.height > p.straight)
                    .and_then(|s| f.way_to(s.place))
                {
                    let push = |way: f64| (p.nearer * way / f.pilot.creep).clamp(-1., 1.);
                    (hands.turn.x, hands.turn.z) = (push(ahead), -push(left));
                    // From higher up it gets to a shore far away sooner.
                    let far = left.hypot(ahead);
                    if i.height < (0.25 * far).max(20.) && far > 3. {
                        f.pilot.power = Power::Climb(0.);
                    }
                }
                // On a cliff or a steep slope never more than one or two feet find ground, and
                // it would rock and hop on them until its tanks are empty.
                let feet = f.ship.legs.iter().filter(|l| l.load > 0.).count();
                if i.height > 0.1 * p.sees {
                    self.stood = 0.;
                } else if self.stood > 0. || f.ship.lies() {
                    self.stood += passed;
                }
                let lies = i.height < 0.3 && i.climb.abs() < 0.1 && along < 0.1;
                if lies || feet > 2 || self.stood > p.stands {
                    f.pilot.power = Power::Off;
                    self.next(Step::Done);
                }
            }
            Step::Done => {}
        }
        hands
    }
}
