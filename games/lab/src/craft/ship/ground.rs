//! Ground for a ship that comes down away from the map. A world is one chart of
//! the planet, or the map. The ship says which one it needs, and the lab moves
//! over to it with whoever is on board.
use super::home::Home;
use glam::{DQuat, DVec3};
use oxel_ground::{Domain, Ground as Land, Location, systems::ground::Surface};
use oxel_space::{Bubble, Chart, Flight, Relief, Sky, worlds};
use std::{
    sync::Arc,
    thread::{self, JoinHandle},
};

/// How far from its middle the map serves a ship, m. The land of the planet
/// begins to differ from it there. The second is for one that comes back.
const ENDS: [f64; 2] = [3000., 2700.];
/// Over the land, m: from here down its ground is made, and from here it can be
/// seen, before the picture of the planet goes over into it.
const MADE: f64 = 12e3;
const SEEN: f64 = 6e3;
/// Whoever falls so fast that they get there in this time has it made before, s.
const EARLY: f64 = 40.;
/// Ground that is asked for is there after about so many seconds, and one that
/// only has to move after so many.
const MAKES: f64 = 8.;
const MOVES: f64 = 2.;
/// How far around the ship that land is there when it shows, m.
const FIRST: f64 = 1900.;
/// It moves when the ship will come down further than this from its middle, and
/// a ship that is within the second has enough of it, m.
const OFF: f64 = 400.;
const ENOUGH: f64 = 950.;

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
    coming: Option<Coming>,
    #[cfg(test)]
    pub(super) gate: Option<crate::craft::GroundGate>,
}
/// A ground that a thread makes, or moves to where the ship will need it.
struct Coming {
    ground: Ground,
    at: Location,
    work: JoinHandle<Domain>,
}
impl Coming {
    fn new(
        home: &'static Home,
        ground: Ground,
        at: Location,
        old: Option<Domain>,
        #[cfg(test)] gate: Option<crate::craft::GroundGate>,
    ) -> Self {
        let sky = home.sky.clone();
        let work = thread::spawn(move || {
            #[cfg(test)]
            if let Some(gate) = gate {
                gate();
            }
            // Else the first mesh would make it all, with everybody waiting.
            let about = sky.owner(at.chart);
            if let (Some(land), Some(planet)) = (&home.land, about)
                && about == sky.owner(home.chart.id)
            {
                let chart = sky.planet(planet).globe.chart(at.chart);
                land.prepare(chart.up(at), FIRST);
            }
            let mut world = old.unwrap_or_else(|| worlds::ground(&sky, at));
            world.step_empty(1. / 60., at.on(0));
            world
        });
        Self { ground, at, work }
    }
}
/// Metres along the ground between two places of one chart.
fn apart(a: Location, b: Location) -> f64 {
    let [x, _, z] = a.on(0).relative_to(b.on(0));
    x.hypot(z)
}
/// Where the ship will be in some seconds if it goes on like this, at the sea.
fn ahead(f: &Flight, seconds: f64) -> Location {
    let (p, v) = f.fixed();
    let globe = &f.sky.planet(f.about()).globe;
    let up = globe.shape.normal(p).0;
    let round = up.cross(v) / p.length();
    let up = DQuat::from_scaled_axis(round * seconds) * up;
    globe.owner_at(up).place(globe.shape.point(up, 0.))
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
            #[cfg(test)]
            gate: None,
        }
    }
    /// Switch to another home map while keeping any test gate intact.
    pub fn reset(&mut self, home: &'static Home) {
        self.here = Ground {
            chart: home.chart.id,
            map: true,
        };
        self.home = home;
        self.coming = None;
    }
    /// Whether it makes another ground.
    pub fn is_busy(&self) -> bool {
        self.coming.is_some()
    }
    /// Whether an in-flight ground worker has finished and awaits handover.
    #[cfg(test)]
    pub fn is_ready(&self) -> bool {
        self.coming.as_ref().is_some_and(|c| c.work.is_finished())
    }
    /// Whether this ship can touch what this world has.
    pub fn holds(&self, f: &Flight) -> bool {
        matches!(f.bubble(), Bubble::Ground { stand, .. } if stand.chart.id == self.here.chart)
    }
    fn at(&self, place: Location) -> Ground {
        let [x, _, z] = place.on(0).relative_to(Location::ZERO);
        let map =
            place.chart == self.home.chart.id && x.hypot(z) < ENDS[usize::from(!self.here.map)];
        Ground {
            chart: place.chart,
            map,
        }
    }
    /// Whether the ground that this ship needs where it is differs from the one here.
    pub fn waits(&self, f: &Flight) -> bool {
        f.sky.planet(f.about()).relief.is_some() && self.at(f.pose().place) != self.here
    }
    /// Another ground, once it needs one and that is there. Nobody ever waits for it:
    /// until then [`Firm`] bears the ship.
    pub fn change(&mut self, f: &Flight) -> Option<Move> {
        let i = f.instruments();
        // Seconds until its ground can be seen.
        let until = (i.height - SEEN).max(0.) / (-i.climb).max(1.);
        if i.height > MADE && until > EARLY || f.sky.planet(i.about).relief.is_none() {
            self.coming = None;
            return None;
        }
        let place = f.pose().place;
        let next = self.at(place);
        if next.map && next != self.here {
            if i.height > SEEN {
                return None;
            }
            (self.here, self.coming) = (next, None);
            return Some(Move::Home);
        }
        if next != self.here
            && i.height < SEEN
            && let Some(c) = self.coming.take_if(|c| {
                c.ground == next && c.work.is_finished() && apart(c.at, place) < ENOUGH
            })
        {
            self.here = next;
            return Some(Move::To(Box::new(
                c.work.join().expect("the ground of a planet"),
            )));
        }
        // What it will need is a question of the same time ahead, whether a thread makes that
        // already or not. Else the thread would be dropped, and another one begun.
        let far = ahead(f, until.clamp(MAKES, EARLY));
        let needs = if next == self.here {
            self.at(far)
        } else {
            next
        };
        if needs.map || needs == self.here {
            self.coming = None;
            return None;
        }
        let soon = if self.coming.is_some() {
            ahead(f, until.clamp(MOVES, EARLY))
        } else {
            far
        };
        let aim = [soon, far, place]
            .into_iter()
            .find(|at| self.at(*at) == needs)
            .expect("one of them is what it needs");
        let old = match self.coming.take() {
            Some(c) if c.ground != needs => None,
            Some(c) if !c.work.is_finished() || apart(c.at, aim) < OFF => {
                self.coming = Some(c);
                return None;
            }
            Some(c) => Some(c.work.join().expect("the ground of a planet")),
            None => None,
        };
        self.coming = Some(Coming::new(
            self.home,
            needs,
            aim,
            old,
            #[cfg(test)]
            self.gate.clone(),
        ));
        None
    }
}

/// Land without a world: it has the right height and gives way to nothing. A ship that
/// is faster than its ground comes down on this, and goes on in that ground.
pub(super) struct Firm {
    sky: Arc<Sky>,
    planet: usize,
    relief: Arc<dyn Relief>,
    origin: Location,
    chart: Chart,
}
impl Firm {
    /// Of the planet below a ship. `None` where there is no land.
    pub fn of(f: &Flight) -> Option<Self> {
        let place = f.pose().place;
        let planet = f.about();
        Some(Self {
            relief: f.sky.planet(planet).relief.clone()?,
            chart: f.sky.planet(planet).globe.chart(place.chart),
            origin: place,
            sky: f.sky.clone(),
            planet,
        })
    }
    /// The same, which counts its metres from the sea at this place.
    pub fn at(&mut self, place: Location) -> (&mut dyn Land, Location) {
        if self.chart.id != place.chart {
            // It went over to the next one within the tick.
            self.chart = self.sky.planet(self.planet).globe.chart(place.chart);
        }
        let origin = Location {
            local: [0.; 3],
            ..place
        };
        self.origin = origin;
        (self, origin)
    }
}
impl Land for Firm {
    fn sample(&self, x: f64, z: f64) -> Surface {
        let at = self.origin.translated([x, 0., z]).on(self.chart.id);
        let up: DVec3 = self.chart.up(at);
        let column = self.relief.column(up);
        let height = column.height + column.snow_depth;
        Surface {
            height,
            water_depth: column.water_level.map_or(0., |w| (w - height).max(0.)),
            ..Surface::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::home::home;
    use super::*;
    use oxel_space::{Controls, Design};
    use std::time::{Duration, Instant};

    /// It stands on new land that no world has yet. The game stood still until that was
    /// made.
    #[test]
    fn nobody_waits_for_new_ground() {
        // On land, 20 km from the map.
        let far = Location::ZERO
            .translated([0., 0., 20e3])
            .on(home().chart.id);
        let globe = &home()
            .sky
            .planet(home().sky.owner(home().chart.id).unwrap())
            .globe;
        let at = globe.place(home().chart.point(far));
        let design = Arc::new(Design::lander());
        let mut f = Flight::standing(home().sky.clone(), design, home().morning, at, 0.);
        f.ship.wake();
        assert!(f.floor().is_some(), "it needs ground at once");
        let height = f.instruments().height;
        let mut below = Below::home(home());
        let (mut worst, begin) = (Duration::ZERO, Instant::now());
        let (mut came, mut ticks) = (false, 0);
        while !came {
            assert!(begin.elapsed().as_secs() < 200, "it never came");
            let tick = Instant::now();
            came = matches!(below.change(&f), Some(Move::To(_)));
            worst = worst.max(tick.elapsed());
            if ticks < 120 {
                let mut firm = Firm::of(&f).unwrap();
                f.steps(&Controls::default(), 1. / 60., |f, place, dt| {
                    f.tick(&Controls::default(), Some(firm.at(place)), dt)
                });
            }
            ticks += 1;
            thread::sleep(Duration::from_millis(2));
        }
        let all = begin.elapsed();
        assert!(worst < all / 2, "a tick of {worst:?} in {all:?}");
        let now = f.instruments().height;
        assert!((now - height).abs() < 1., "from {height} m to {now} m");
    }

    /// The next ground was dropped again in every second tick, because it was looked for
    /// less far ahead once it was on its way.
    #[test]
    fn ground_that_is_on_its_way_stays() {
        let globe = &home()
            .sky
            .planet(home().sky.owner(home().chart.id).unwrap())
            .globe;
        let from = Location::ZERO
            .translated([2500., 0., 0.])
            .on(home().chart.id);
        let at = globe.place(home().chart.point(from));
        let design = Arc::new(Design::lander());
        let mut f = Flight::standing(home().sky.clone(), design, home().morning, at, 0.);
        // Off the map in 5 seconds.
        f.ship.at.v = DVec3::new(100., 0., 0.);
        let mut below = Below::home(home());
        for tick in 0..6 {
            assert!(below.change(&f).is_none());
            let coming = below.coming.as_ref().map(|c| c.ground);
            assert!(coming.is_some_and(|g| !g.map), "{coming:?} in tick {tick}");
        }
    }

    /// Its ground is made where it will be, and not where it is.
    #[test]
    fn a_ship_that_moves_on_is_met_ahead() {
        let globe = &home()
            .sky
            .planet(home().sky.owner(home().chart.id).unwrap())
            .globe;
        let at = globe.place(home().chart.point(Location::ZERO.on(home().chart.id)));
        let design = Arc::new(Design::lander());
        let mut f = Flight::standing(home().sky.clone(), design, home().morning, at, 0.);
        f.ship.at.v = DVec3::new(100., 0., 0.);
        let off = apart(ahead(&f, 8.), f.pose().place);
        assert!((off - 800.).abs() < 20., "{off} m");
    }
}
