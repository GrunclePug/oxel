//! The sky as a system of a graph. It moves on in steps of 16 s, runs first
//! and writes the air that everyone else reads.
use crate::outlook::Outlook;
use crate::passing::Passing;
use crate::place::{Sky, Spell};
use crate::stations::{Readings, Stations};
use crate::weather::Weather;
use crate::wind::Flow;
use oxel_systems::{Graph, Io, Keep, Next, Node, Port, Ports, Span, Step, Tape, Time};

/// Seconds from one state of the sky to the next. Between them all is even. A
/// sky in a hurry takes shorter ones, of about a minute of its own.
const STRETCH: f64 = 16.;
const SHORTEST: f64 = STRETCH / 15.;
const HURRY: f64 = 64.;
/// Seconds of the planet in which its weather changes evenly.
const PASSES: f64 = Weather::LONGEST;

/// The sky over the map of a graph.
pub struct Above {
    sky: Sky,
    /// What the weather at large becomes. Whoever knows it may change it at any
    /// time, unless that of a planet passes. It is reached 16 s after the stretch
    /// that begins next.
    pub goal: Spell,
    /// Who makes the goals, if the weather of a planet passes over this place.
    passing: Option<Passing>,
    /// The goal on the way, and when it is reached.
    bound: (Spell, Time),
    /// Seconds of the planet in a second of the world.
    pace: f64,
    ahead: Outlook,
    /// What the weather does to the ground, as of the beginning of this stretch.
    stations: Option<(Stations, Readings)>,
}
/// The state of the weather is not in a save yet, so there is none with it.
impl Keep for Above {
    fn keep(&mut self, _: &mut Tape) {
        panic!("the sky cannot be saved yet")
    }
}

impl Above {
    /// A sky from a moment on, over which the wind has blown as `flow` says.
    pub fn new(sky: Sky, pace: f64, now: Time, flow: Flow) -> Self {
        assert!(pace >= 0. && pace.is_finite(), "a pace of {pace}");
        Self {
            goal: *sky.spell(),
            passing: None,
            bound: (*sky.spell(), now),
            ahead: Outlook::still(&sky, now, flow),
            sky,
            pace,
            stations: None,
        }
    }
    /// The weather at large is that of a planet from now on, or from a hand again.
    /// The first of it is there within a stretch.
    pub fn follow(&mut self, weather: Option<Weather>) {
        let (planet, site, clock) = (self.sky.planet(), *self.sky.site(), self.sky.clock());
        self.passing = weather.map(|w| Passing::new(w, planet, site, clock));
    }
    /// The same with weather that somebody got ready beside the world, for this
    /// site and from a clock on that is not later than that of the sky.
    pub fn pass(&mut self, passing: Passing) {
        self.passing = Some(passing);
    }
    /// Lets stations count what happens to land between two heights over the
    /// map's `y = 0` (`stations.rs`). Those of an earlier sky go on under this one.
    pub fn count(&mut self, heights: [f64; 2], before: Option<Stations>) {
        let stations = match before {
            Some(mut stations) => {
                stations.under(&self.sky);
                stations
            }
            None => Stations::new(&self.sky, heights),
        };
        let now = stations.read();
        self.stations = Some((stations, now));
    }
    pub fn stations(&self) -> Option<&Stations> {
        Some(&self.stations.as_ref()?.0)
    }
    /// What they say now.
    pub fn readings(&self) -> Option<&Readings> {
        Some(&self.stations.as_ref()?.1)
    }
    pub fn outlook(&self) -> &Outlook {
        &self.ahead
    }
    /// The sky as it will be at the end of this stretch.
    pub fn sky(&self) -> &Sky {
        &self.sky
    }
    /// Lets hours or days of the planet pass at once, with the weather at large
    /// as it is. The gusts stay where they are.
    pub fn wait(&mut self, seconds: f64, now: Time) {
        let flow = self.ahead.flow(now);
        let end = self.sky.clock() + seconds.max(0.);
        if let Some(passing) = &mut self.passing {
            while end - self.sky.clock() > PASSES {
                let clock = self.sky.clock() + PASSES;
                self.sky.step(&passing.at(clock), PASSES);
            }
            self.goal = passing.at(end);
        }
        self.sky.step(&self.goal, end - self.sky.clock());
        self.ahead = Outlook::still(&self.sky, now, flow);
        if let Some((stations, now)) = &mut self.stations {
            stations.catch_up(self.sky.past());
            *now = stations.read();
        }
    }
    /// Time in the sky passes at another pace from now on.
    pub fn hurry(&mut self, pace: f64, now: Time) {
        assert!(pace >= 0. && pace.is_finite(), "a pace of {pace}");
        self.pace = pace;
        self.ahead = self.ahead.hurried(now, pace, SHORTEST);
    }
    fn on(&mut self, from: Time) {
        let long = (HURRY / self.pace.max(1e-3)).min(STRETCH);
        let to = from.after((long / SHORTEST).floor().max(1.) * SHORTEST);
        let seconds = self.pace * Time(to.0 - from.0).seconds();
        if let Some((stations, now)) = &mut self.stations {
            stations.catch_up(self.sky.past());
            *now = stations.read();
        }
        if let Some(passing) = &mut self.passing {
            self.goal = passing.at(self.sky.clock() + seconds);
            self.bound = (self.goal, to);
        } else if self.bound.0 != self.goal {
            self.bound = (self.goal, from.after(STRETCH));
        }
        let (goal, due) = self.bound;
        let left = (due.0 - from.0).max(to.0 - from.0) as f64;
        let next = self.sky.spell().part(&goal, (to.0 - from.0) as f64 / left);
        let flow = self.ahead.flow(from);
        self.ahead = Outlook::ahead(&mut self.sky, &next, seconds, [from, to], flow);
    }
}

/// Adds the sky in `above` to a graph. It writes `ports.air`.
pub fn add(place: &mut Graph, ports: &Ports, above: &Port<Above>) -> Node {
    let air = place.look(above).ahead.field();
    *place.edit(&ports.air) = air;
    // The longest step goes first at a moment, before all who ask for the air.
    place.add("sky", Step::within(1.1), |w| {
        let (above, air) = (w.writes(above), w.writes(&ports.air));
        move |io: &Io, over: Span| {
            let mut above = io.write(&above);
            // From where the last one ended, or time that a tick came late would be lost.
            while over.from >= above.ahead.until() {
                let from = above.ahead.until();
                above.on(from);
            }
            *io.write(&air) = above.ahead.field();
            Next::At(above.ahead.until())
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::place::Site;
    use crate::planet::Planet;

    fn place(pace: f64) -> (Graph, Ports, Port<Above>) {
        let mut graph = Graph::new(Time(0));
        let ports = Ports::new(&mut graph);
        let sky = Sky::new(
            Planet::earth(),
            Site::default(),
            170.6 * 86_400.,
            Spell::fair(0., 15.),
        );
        let above = graph.port("above", "", Above::new(sky, pace, Time(0), Flow::default()));
        add(&mut graph, &ports, &above);
        (graph, ports, above)
    }

    /// In a window each tick has a length of its own, and the sun must not wait for them.
    #[test]
    fn it_never_stands_still_in_uneven_ticks() {
        for pace in [1., 60., 1000.] {
            for (hz, more) in [(60., 0.004), (144., 0.01), (240., 7.)] {
                let (mut graph, _, above) = place(pace);
                let clock = |g: &Graph| g.look(&above).outlook().at(g.now()).clock;
                let first = clock(&graph);
                for k in 0.. {
                    let (now, before) = (graph.now().seconds(), clock(&graph));
                    graph.set_tick((1. + more * f64::from(k * 7919 % 997) / 997.) / hz);
                    graph.advance();
                    let (went, ran) = (clock(&graph) - before, graph.now().seconds() - now);
                    assert!(
                        (went / (pace * ran) - 1.).abs() < 0.15,
                        "{went} s in {ran} s at a pace of {pace}"
                    );
                    if now > 40. {
                        break;
                    }
                }
                let all = (clock(&graph) - first) / (pace * graph.now().seconds());
                assert!((all - 1.).abs() < 0.01, "{all} of the pace {pace}");
            }
        }
    }
}
