//! The grounds that ships have landed on. Each keeps its ruts for as long as
//! the game runs.
use crate::{ChartGround, Sky};
use oxel_ground::Domain;
use oxel_systems::Location;
use std::{collections::BTreeMap, sync::Arc, thread::JoinHandle};

/// A ground that is further away than this has to load all anew, m.
const FAR: f64 = 100.;

pub struct Worlds {
    sky: Arc<Sky>,
    /// By the chart they lie on, and where each was needed last.
    grounds: BTreeMap<u32, (Domain, Location)>,
    /// Those that a thread beside the game still makes or moves.
    coming: BTreeMap<u32, (JoinHandle<Domain>, Location)>,
}

impl Worlds {
    pub fn new(sky: Arc<Sky>) -> Self {
        Self {
            sky,
            grounds: BTreeMap::new(),
            coming: BTreeMap::new(),
        }
    }
    /// Uses a world that already lies on a chart, such as an authored map.
    pub fn keep(&mut self, chart: u32, world: Domain) {
        self.grounds.insert(
            chart,
            (
                world,
                Location {
                    chart,
                    ..Location::default()
                },
            ),
        );
    }
    /// The ground of a chart, unless a thread has it now.
    pub fn get(&self, chart: u32) -> Option<&Domain> {
        self.grounds.get(&chart).map(|g| &g.0)
    }
    /// Somebody will need this place in some seconds. Its ground is made or
    /// brought there beside the game, so that nobody waits at the landing.
    pub fn expect(&mut self, place: Location) {
        let chart = place.chart;
        if self.coming.contains_key(&chart)
            || self.grounds.get(&chart).is_some_and(|g| near(g.1, place))
        {
            return;
        }
        let work = match self.grounds.remove(&chart) {
            Some((mut world, _)) => std::thread::spawn(move || {
                world.step_empty(1. / 60., place.on(0));
                world
            }),
            None => {
                let sky = self.sky.clone();
                std::thread::spawn(move || ground(&sky, place))
            }
        };
        self.coming.insert(chart, (work, place));
    }
    /// The ground at a place. It is made now if nobody expected this.
    ///
    /// # Panics
    /// If the chart lies on no planet, or that has no ground.
    pub fn at(&mut self, place: Location) -> &mut Domain {
        if let Some((work, there)) = self.coming.remove(&place.chart) {
            self.grounds.insert(
                place.chart,
                (work.join().expect("the ground could not be made"), there),
            );
        }
        let sky = &self.sky;
        let ground = self
            .grounds
            .entry(place.chart)
            .or_insert_with(|| (ground(sky, place), place));
        ground.1 = place;
        &mut ground.0
    }
}

fn near(a: Location, b: Location) -> bool {
    let [x, _, z] = a.relative_to(b);
    x.hypot(z) < FAR
}

/// New ground of a planet around a place, for whoever keeps their worlds
/// themselves. It takes a while.
///
/// # Panics
/// If the chart lies on no planet, or that has no ground.
pub fn ground(sky: &Sky, place: Location) -> Domain {
    let planet = sky.planet(sky.owner(place.chart).expect("the chart lies on no planet"));
    let chart = planet.globe.chart(place.chart);
    let mut start = place;
    start.local[1] = 0.;
    let mut world = Domain::new_empty(ChartGround::new(planet, chart, start));
    crate::settle(&mut world, planet, place.chart);
    world
}
