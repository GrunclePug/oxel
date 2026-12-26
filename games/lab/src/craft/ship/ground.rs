//! Ground for a ship that comes down away from the map. A world is one chart of
//! the planet, or the map. The ship says which one it needs, and the lab moves
//! over to it with whoever is on board.
use super::home::Home;
use oxel_ground::{Domain, Location};
use oxel_space::{Bubble, Flight, worlds};
use std::thread::JoinHandle;

/// How far from its middle the map serves a ship, m. The land of the planet
/// begins to differ from it there. The second is for one that comes back.
const ENDS: [f64; 2] = [3000., 2700.];
/// Over the land, m: from here down its ground is made, and from here it can be
/// seen, before the picture of the planet goes over into it.
const MADE: f64 = 12e3;
const SEEN: f64 = 6e3;
/// How far around the ship that land is there when it shows, m.
const FIRST: f64 = 1900.;

/// The ground that a world is.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Ground {
    pub chart: u32,
    pub map: bool,
}
/// Where the ship takes the player.
pub enum Move {
    /// Back to the map as they left it.
    Home,
    To(Box<Domain>),
}

/// The ground below, and the next one.
pub(super) struct Below {
    pub here: Ground,
    home: &'static Home,
    coming: Option<(Ground, JoinHandle<Domain>)>,
}
impl Below {
    /// On the map of a home.
    pub fn home(home: &'static Home) -> Self {
        Self {
            here: Ground {
                chart: home.chart.id,
                map: true,
            },
            home,
            coming: None,
        }
    }
    /// Whether it makes another ground.
    pub fn is_busy(&self) -> bool {
        self.coming.is_some()
    }
    /// Whether this ship can touch what this world has.
    pub fn holds(&self, f: &Flight) -> bool {
        matches!(f.bubble(), Bubble::Ground { stand, .. } if stand.chart.id == self.here.chart)
    }
    /// Another ground, once it needs one and that is there. It waits for it only
    /// if the legs could touch it now.
    pub fn change(&mut self, f: &Flight) -> Option<Move> {
        let i = f.instruments();
        if i.height > MADE || f.sky.planet(i.about).relief.is_none() {
            self.coming = None;
            return None;
        }
        let place = f.pose().place;
        let [x, _, z] = place.on(0).relative_to(Location::ZERO);
        let map =
            place.chart == self.home.chart.id && x.hypot(z) < ENDS[usize::from(!self.here.map)];
        let next = Ground {
            chart: place.chart,
            map,
        };
        if next == self.here {
            self.coming = None;
            return None;
        }
        if i.height > SEEN && next.map {
            return None;
        }
        if next.map {
            (self.here, self.coming) = (next, None);
            return Some(Move::Home);
        }
        if self.coming.as_ref().is_none_or(|c| c.0 != next) {
            let (sky, home) = (f.sky.clone(), self.home);
            self.coming = Some((
                next,
                std::thread::spawn(move || {
                    // Else the first mesh would make it all, with everybody waiting.
                    let about = sky.owner(place.chart);
                    if let (Some(land), Some(planet)) = (&home.land, about)
                        && about == sky.owner(home.chart.id)
                    {
                        let chart = sky.planet(planet).globe.chart(place.chart);
                        land.prepare(chart.up(place), FIRST);
                    }
                    worlds::ground(&sky, place)
                }),
            ));
        }
        let due = f.floor().is_some();
        let ready = self.coming.as_ref().is_some_and(|c| c.1.is_finished());
        if !due && !(ready && i.height < SEEN) {
            return None;
        }
        let (_, work) = self.coming.take()?;
        self.here = next;
        Some(Move::To(Box::new(
            work.join().expect("the ground of a planet"),
        )))
    }
}
