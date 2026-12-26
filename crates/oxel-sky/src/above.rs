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
    use oxel_systems::{Air, Location};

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
    const MAST: Location = Location {
        chart: 0,
        cell: [70, -30],
        local: [0.05, 12., 0.02],
    };
    fn feel(graph: &Graph, ports: &Ports, above: f64) -> Air {
        graph.look(&ports.air).at(MAST, above, graph.now())
    }

    #[test]
    fn the_air_never_jumps_while_a_front_comes_in() {
        let (mut graph, ports, above) = place(60.);
        let mut last = feel(&graph, &ports, 3.);
        let (mut coldest, mut fastest) = (last.temperature, 0f64);
        for tick in 0..60 * 120 {
            if tick == 600 {
                let mut above = graph.edit(&above);
                above.goal = Spell {
                    t: 280.,
                    cloud: 1.,
                    wind: [-9., 14.],
                    pressure: 99_500.,
                    ..above.goal
                };
            }
            graph.advance();
            let now = feel(&graph, &ports, 3.);
            let step = (0..3)
                .map(|k| (now.wind[k] - last.wind[k]).powi(2))
                .sum::<f64>()
                .sqrt();
            assert!(step < 0.05, "{step} m/s in tick {tick}: {last:?} {now:?}");
            assert!(
                (now.temperature - last.temperature).abs() < 0.02,
                "tick {tick}"
            );
            assert!((now.pressure - last.pressure).abs() < 3., "tick {tick}");
            (coldest, fastest) = (
                coldest.min(now.temperature),
                fastest.max(now.wind[0].hypot(now.wind[2])),
            );
            last = now;
        }
        assert!(coldest < 285. && fastest > 6., "{coldest} K, {fastest} m/s");
    }

    /// It does not wait for the end of the stretch, and nothing jumps.
    #[test]
    fn another_pace_holds_at_once() {
        let (mut graph, ports, above) = place(1.);
        let clock = |g: &Graph| g.look(&above).outlook().at(g.now()).clock;
        graph.advance_to(Time(0).ticks(60 * 21));
        for pace in [1000., 60., 1.] {
            let (now, before, air) = (graph.now(), clock(&graph), feel(&graph, &ports, 3.));
            graph.edit(&above).hurry(pace, now);
            let field = graph.look(&above).outlook().field();
            *graph.edit(&ports.air) = field;
            assert!((clock(&graph) - before).abs() < 1e-3);
            let after = feel(&graph, &ports, 3.);
            assert!(
                (0..3).all(|k| (air.wind[k] - after.wind[k]).abs() < 1e-3),
                "{air:?} {after:?}"
            );
            graph.advance_to(now.ticks(60 * 8));
            let ran = (clock(&graph) - before) / 8.;
            assert!((ran / pace - 1.).abs() < 0.15, "{ran} instead of {pace}");
        }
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

    #[test]
    fn it_costs_nothing_between_two_stretches() {
        let (mut graph, ..) = place(1.);
        graph.advance_to(Time(0).ticks(60 * 160));
        assert_eq!(graph.systems()[0].steps, 10);
    }

    #[test]
    fn a_night_can_pass_at_once() {
        let (mut graph, ports, above) = place(1.);
        let clock = |g: &Graph| g.look(&above).outlook().at(g.now()).clock;
        let (before, day) = (clock(&graph), feel(&graph, &ports, 2.));
        let now = graph.now();
        graph.edit(&above).wait(12. * 3600., now);
        graph.advance();
        let night = feel(&graph, &ports, 2.);
        assert!((clock(&graph) - before - 12. * 3600.).abs() < 1.);
        assert!(
            night.temperature < day.temperature - 5.,
            "{day:?} {night:?}"
        );
    }
}
