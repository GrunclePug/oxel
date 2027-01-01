//! The sky over a [`Domain`]: its wind moves dust, spray and snow, and its rain,
//! snow, sun and warmth work on the ground (`atlas/weathering.rs`). What falls and
//! the clouds that it falls out of are told here, whoever set the weather.
use crate::{CELL, Domain, Falling, Location, falling::Roof};
use oxel_hydro::Forcing;
use oxel_sky::{
    Above, Lately, Outlook, Passing, Reading, Sky, Spell, outlook::Clouds, place::Moment,
};
use oxel_systems::{Body, Io, Next, Node, Port, Span, Step, Time};

/// Weather comes after the slides and before the water, see `tick.rs`.
const RANK: i32 = 65;
/// The stations stand between the lowest and the highest ground so far away.
const SEEN: f64 = 2000.;

/// Clouds of weather that somebody sets by hand are so high, m, and cover this
/// share of the sky while nothing falls: a fair day with a few heaps. Rain and snow
/// come out of one closed layer.
const BY_HAND: f64 = 1000.;
const FAIR: f64 = 0.25;
/// Drops and flakes are seen in the wind of this height, m.
const NEAR: f64 = 5.;

/// The sky in the graph of a world.
pub(crate) struct Overhead {
    pub port: Port<Above>,
    /// Its systems.
    nodes: [Node; 2],
}

impl Domain {
    /// Puts a sky over this world, or another one. `pace` is how many seconds
    /// pass up there in a second down here: 1, or 60 for a day in 24 minutes.
    /// From then on [`Self::set_wind`] and [`Self::set_weather`] only move the
    /// tide: wind, temperature, rain and snow come from the sky.
    ///
    /// ```
    /// use oxel_ground::{sky::{Planet, Site, Sky, Spell}, Column, Domain, Location};
    ///
    /// let mut world = Domain::new_empty(|_: [f64; 2]| Column { soil: [0., 0.5, 0., 0.], ..Column::default() });
    /// let day = 200.6 * 86_400.; // 19 July, 14:24
    /// let spell = Spell { wind: [12., 0.], ..Spell::fair(0., 18.) };
    /// world.set_sky(Sky::new(Planet::earth(), Site::default(), day, spell), 1.);
    /// world.step_empty(1. / 60., Location::ZERO);
    /// assert!(world.wind().speed > 5.);
    /// // A front: the change is through in 16 s.
    /// world.set_spell(Spell { cloud: 1., rain: 8. / 3600., t: 284., ..spell });
    /// // Or let the evening pass. Of the light of the day, some 1000 W/m2, the night
    /// // leaves what the stars and the air give.
    /// world.wait(8. * 3600.);
    /// let night = world.sky().unwrap().light.level();
    /// assert!(night > 0. && night < 1e-4, "{night} W/m2");
    /// ```
    pub fn set_sky(&mut self, sky: Sky, pace: f64) {
        let mut above = Above::new(sky, pace, self.graph().now(), self.bed.debris.flow);
        let old = self.above.as_ref().map(|o| self.graph().look(&o.port));
        let stations = old
            .and_then(|old| old.stations().cloned())
            .or(self.counted.take());
        let new = stations.is_none();
        above.count(self.heights(), stations);
        if new {
            let first = above.stations().expect("just counted").first().clone();
            self.bed.map.begin_weather(first);
        }
        self.bed.map.under_sky = true;
        match self.above.as_ref().map(|o| o.port.clone()) {
            Some(port) => {
                let air = above.outlook().field();
                *self.graph_mut().edit(&port) = above;
                let ports = self.ports();
                *self.graph_mut().edit(&ports.air) = air;
            }
            None => {
                let ports = self.ports();
                let port = self.graph_mut().port("above", "", above);
                let ground = self.tick.ground.clone();
                let graph = self.graph_mut();
                let sky = oxel_sky::above::add(graph, &ports, &port);
                let weather = graph.add("weather", Step::new(0), |w| {
                    w.rank(RANK);
                    let clock = |a: &Above| a.readings().map_or(0., |r| r.clock());
                    let above = w.senses(&port, clock, |was, is| was != is);
                    let (ground, bodies) = (w.writes(&ground), w.reads(&ports.bodies));
                    move |io: &Io, over: Span| {
                        let above = io.read(&above);
                        if let Some(readings) = above.readings() {
                            let [until, from, to] =
                                [above.outlook().until(), over.from, over.to].map(|t| t.seconds());
                            // What drives by keeps nothing dry.
                            let stands = |b: &&Body| b.twist[..3].iter().all(|v| v.abs() < 0.05);
                            let (above, bodies) = (&above, io.read(&bodies));
                            let pickup = bodies
                                .last(Domain::PICKUP)
                                .and_then(|b| b.first())
                                .filter(stands);
                            let under = pickup.map(|b| {
                                let at = b.at;
                                (at, move || {
                                    falls(above.outlook(), over.from, Roof::pickup(at, b.turn))
                                })
                            });
                            io.write(&ground)
                                .0
                                .map
                                .feel(readings, until, [from, to], under);
                        }
                        Next::Again
                    }
                });
                self.above = Some(Overhead {
                    port,
                    nodes: [sky, weather],
                });
            }
        }
        self.follow_sky();
    }
    /// Takes the sky away, if there is one. The ground stays as its weather left it,
    /// and [`Self::set_wind`] and [`Self::set_weather`] hold again. Land that nobody
    /// is near rests until the next sky.
    pub fn take_sky(&mut self) {
        let Some(Overhead { port, nodes }) = self.above.take() else {
            return;
        };
        let counted = self.graph().look(&port).stations().cloned();
        self.counted = counted;
        for node in nodes {
            self.graph_mut().remove(node);
        }
        self.bed.map.under_sky = false;
        self.show_air();
    }
    /// Fresh ground under the same sky begins with stations of its own.
    pub(crate) fn count_anew(&mut self) {
        let Some(port) = self.above.as_ref().map(|o| o.port.clone()) else {
            return;
        };
        let heights = self.heights();
        let mut above = self.graph_mut().edit(&port);
        above.count(heights, None);
        let first = above.stations().expect("just counted").first().clone();
        drop(above);
        self.bed.map.begin_weather(first);
        self.bed.map.under_sky = true;
    }
    /// Share of the land at a place that is white for somebody high above it: snow lies
    /// there, and no trees stand in front of it (Betts and Ball 1997).
    pub fn white(&self, at: Location) -> f64 {
        let s = self.sample(at);
        oxel_soil::snow::opacity(s.snow_swe) * (1. - 0.8 * s.crowns)
    }
    /// The lowest and the highest ground around, m.
    fn heights(&self) -> [f64; 2] {
        let site = &self.bed.map.site;
        let here = self.bed.map.driver.map(|k| (k * 16) as f64 * CELL);
        let mut range = [f64::INFINITY, f64::NEG_INFINITY];
        for i in 0..17 * 17 {
            let away = [i % 17, i / 17].map(|k| (f64::from(k) / 8. - 1.) * SEEN);
            let mut cell = Location::ZERO
                .translated([here[0] + away[0], 0., here[1] + away[1]])
                .cell;
            if let Some([low, high]) = site.walls() {
                cell = [0, 1].map(|k| cell[k].clamp(low[k], high[k] - 1));
            }
            let height = site.initial(cell).layer.height();
            range = [range[0].min(height), range[1].max(height)];
        }
        range
    }
    /// What the weather did and does to ground that lies like the ground at a
    /// place: the warmth of its surface, how deep it froze, the ice on a pond, the
    /// crust on old snow.
    pub fn ground_weather(&self, at: Location) -> Option<Reading> {
        self.bed.map.reading(at)
    }
    /// What falls now, from a sky or as [`Self::set_weather`] says.
    pub fn falling(&self) -> Falling {
        self.falling_on(if self.has_pickup() {
            self.pose().roofs()
        } else {
            [None; 2]
        })
    }
    /// The same for somebody who knows what is over them, or only asks how much falls.
    pub(crate) fn falling_on(&self, roofs: [Option<Roof>; 2]) -> Falling {
        if let Some(sky) = self.outlook() {
            return falls(&sky, self.graph().now(), roofs);
        }
        let [rain, snow] = self.set_to_fall();
        let [x, _, z] = self.wind().mean(NEAR);
        Falling {
            rain,
            snow,
            wind: [x, z],
            from: self.clouds().base,
            roofs,
        }
    }
    /// The clouds that it falls out of, or those of a day on which nothing falls. They
    /// drift with the wind of this world, so they stand still when its time does.
    pub fn clouds(&self) -> Clouds {
        let now = self.graph().now();
        if let Some(sky) = self.outlook() {
            return sky.clouds(now);
        }
        let [rain, snow] = self.set_to_fall();
        let falls = rain + snow;
        let cover = if falls > 0. { 1. } else { FAIR };
        let t = oxel_sky::ground::ZERO + self.forcing.air_temp_c;
        Clouds::by_hand(
            &self.bed.debris.flow,
            now.seconds(),
            cover,
            BY_HAND,
            falls,
            t,
        )
    }
    /// Rain and snow of [`Self::set_weather`], kg/(m2 s).
    fn set_to_fall(&self) -> [f64; 2] {
        [self.forcing.rain_mps, self.forcing.snowfall_mps].map(|v| 1000. * v)
    }
    /// Snow on the pickup, kg/m2 on a level top under the open sky.
    pub fn laden(&self) -> f64 {
        self.laden.ice()
    }
    /// So many seconds pass for it, and for what rain does to the top of the land.
    pub(crate) fn lade(&mut self, dt: f64) {
        let by_hand = self.above.is_none();
        self.bed.map.damp.go_on(
            1000. * self.forcing.rain_mps,
            self.forcing.air_temp_c,
            by_hand,
            dt,
        );
        if !self.has_pickup() {
            return;
        }
        let pose = self.pose();
        let [x, y, z] = self.wind_at(pose.position, 1.);
        let [u, v, w] = pose.velocity;
        let air = (x - u).hypot(y - v).hypot(z - w);
        let sky = self.above.is_some().then(|| self.lately());
        let by_hand = [1000. * self.forcing.snowfall_mps, self.forcing.air_temp_c];
        self.laden
            .go_on(sky.as_ref(), pose.position.local[1], by_hand, air, dt);
    }
    /// What the weather did to the land lately, so that a picture shows all of it at
    /// one moment.
    pub fn lately(&self) -> Lately {
        let time = self.graph().now().seconds();
        let sky = self.bed.map.weather.as_ref().map(|w| w.lately(time));
        Lately {
            damp: self.bed.map.damp.holds,
            spots: self.bed.map.damp.spots,
            ..sky.unwrap_or_default()
        }
    }
    /// The sky at this moment, for whoever draws it or drives under it.
    pub fn sky(&self) -> Option<Moment> {
        Some(self.outlook()?.at(self.graph().now()))
    }
    /// The same for every place, height and time until the next of these.
    pub fn outlook(&self) -> Option<Outlook> {
        Some(
            self.graph()
                .look(&self.above.as_ref()?.port)
                .outlook()
                .clone(),
        )
    }
    /// What the weather at large becomes in the next seconds.
    ///
    /// # Panics
    /// Without a sky.
    pub fn set_spell(&mut self, spell: Spell) {
        self.change_sky(|above, _| above.goal = spell);
    }
    /// The weather of a planet passes over this world from now on: lows with their
    /// rain and wind, cold air behind them, summer and winter. Or, without one,
    /// what [`Self::set_spell`] says. It takes a second to work out the day before,
    /// and later half an hour of the planet at a time on a thread of its own.
    ///
    /// ```no_run
    /// # use oxel_ground::{sky::{passing, Planet, Site, Sky, Spell}, Column, Domain};
    /// # let mut world = Domain::new_empty(|_: [f64; 2]| Column::default());
    /// let january = 20.4 * 86_400.;
    /// let alps = Site { latitude: 46., longitude: 8., height: 1200., ..Site::default() };
    /// world.set_sky(Sky::new(Planet::earth(), alps, january, Spell::fair(1200., -2.)), 60.);
    /// world.follow_planet(Some(passing::earth(january)));
    /// ```
    ///
    /// # Panics
    /// Without a sky, or on a planet without air.
    pub fn follow_planet(&mut self, weather: Option<oxel_sky::Weather>) {
        self.change_sky(|above, _| above.follow(weather));
    }
    /// The same with weather that was made ready beside the world, by
    /// [`passing::over`](oxel_sky::passing::over) together with its sky.
    ///
    /// # Panics
    /// Without a sky.
    pub fn pass(&mut self, passing: Passing) {
        self.change_sky(|above, _| above.pass(passing));
    }
    /// How fast time passes in the sky from now on. To a stop it comes within 16 s.
    ///
    /// # Panics
    /// Without a sky.
    pub fn set_pace(&mut self, pace: f64) {
        self.change_sky(|above, now| above.hurry(pace, now));
        let air = self.outlook().expect("a sky").field();
        let ports = self.ports();
        *self.graph_mut().edit(&ports.air) = air;
    }
    /// Lets hours or days pass in the sky at once.
    pub fn wait(&mut self, seconds: f64) {
        self.change_sky(|above, now| above.wait(seconds, now));
        self.follow_sky();
    }
    fn change_sky(&mut self, change: impl FnOnce(&mut Above, oxel_systems::Time)) {
        let port = self
            .above
            .as_ref()
            .expect("this world has no sky")
            .port
            .clone();
        let now = self.graph().now();
        change(&mut self.graph_mut().edit(&port), now);
    }
    /// Takes over what the sky says of this moment.
    pub(crate) fn follow_sky(&mut self) {
        let Some(sky) = self.outlook() else { return };
        let now = self.graph().now();
        self.bed.debris.flow = sky.flow(now);
        self.sync_wind_sea();
        // The stations have done the rest.
        let rests = Forcing {
            air_temp_c: self.bed.map.site.temperature(),
            ..Forcing::default()
        };
        if self.forcing != rests {
            self.weather(rests);
        }
    }
}
/// What a sky lets fall at a moment.
fn falls(sky: &Outlook, t: Time, roofs: [Option<Roof>; 2]) -> Falling {
    let now = sky.at(t);
    let [x, _, z] = sky.flow(t).wind().mean(NEAR);
    Falling {
        rain: now.rain,
        snow: now.snow,
        wind: [x, z],
        from: sky.clouds(t).base,
        roofs,
    }
}
