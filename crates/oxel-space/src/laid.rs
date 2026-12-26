//! An authored map on a planet, and what a planet tells the world of a map.
use crate::{Chart, Planet, Relief, VACUUM};
use glam::DVec3;
use oxel_ground::{Column, Domain, Geology};
use oxel_systems::{Field, Location, Time};
use std::sync::Arc;

/// The land around a map comes to the height of the map over this distance, m.
/// 100 m in 20 km is a slope that nobody sees.
const FADE: f64 = 20e3;

/// A planet with the ground of a map in one place. In the disc that the map owns
/// the ground is the map's. In the outer third of that it turns into the land of
/// the planet, which is raised or lowered around it to meet the map.
pub struct Laid {
    around: Arc<dyn Relief>,
    map: Arc<dyn Geology>,
    chart: Chart,
    /// The normal in its middle.
    middle: DVec3,
    radius: f64,
    lift: f64,
}

impl Laid {
    pub fn new(around: Arc<dyn Relief>, map: Arc<dyn Geology>, chart: Chart, radius: f64) -> Self {
        let middle = chart.cell([0, 0]);
        let lift = map.column([0, 0]).height - around.height(middle, 0.);
        Self {
            around,
            map,
            chart,
            middle,
            radius,
            lift,
        }
    }
    /// Metres from the middle of the map, and the cell there.
    fn on(&self, up: DVec3) -> Option<(f64, [i128; 2])> {
        if up.dot(self.middle) < 0.9 {
            return None;
        }
        let at = self.chart.find(up);
        Some((
            at.length(),
            (at / oxel_ground::CELL)
                .floor()
                .to_array()
                .map(|c| c as i128),
        ))
    }
    /// How much of the map is there: 1 inside, 0 beyond its disc.
    fn share(&self, far: f64) -> f64 {
        smooth((self.radius - far) / (self.radius / 3.))
    }
    fn lifted(&self, height: f64, far: f64) -> f64 {
        height + self.lift * smooth(1. - (far - self.radius).max(0.) / FADE)
    }
}

fn smooth(t: f64) -> f64 {
    let t = t.clamp(0., 1.);
    t * t * (3. - 2. * t)
}

impl Relief for Laid {
    fn column(&self, up: DVec3) -> Column {
        let Some((far, cell)) = self.on(up).filter(|(far, _)| *far < self.radius + FADE) else {
            return self.around.column(up);
        };
        let share = self.share(far);
        if share >= 1. {
            return self.map.column(cell);
        }
        let land = self.around.column(up);
        let land = Column {
            height: self.lifted(land.height, far),
            water_level: land.water_level.map(|w| self.lifted(w, far)),
            ..land
        };
        if share <= 0. {
            return land;
        }
        let map = self.map.column(cell);
        let height = map.height * share + land.height * (1. - share);
        if share > 0.5 {
            Column { height, ..map }
        } else {
            Column { height, ..land }
        }
    }
    fn height(&self, up: DVec3, detail: f64) -> f64 {
        let Some((far, cell)) = self.on(up).filter(|(far, _)| *far < self.radius + FADE) else {
            return self.around.height(up, detail);
        };
        let share = self.share(far);
        let map = if share > 0. {
            self.map.column(cell).height
        } else {
            0.
        };
        if share >= 1. {
            map
        } else {
            map * share + self.lifted(self.around.height(up, detail), far) * (1. - share)
        }
    }
    fn sea(&self) -> Option<f64> {
        self.around.sea()
    }
    fn highest(&self) -> f64 {
        // What a map has on it nobody knows, but it is no mountain.
        self.around.highest() + self.lift.max(0.) + 500.
    }
    fn colour(&self, up: DVec3) -> [f32; 3] {
        self.around.colour(up)
    }
    fn temperature(&self, up: DVec3) -> f64 {
        self.around.temperature(up)
    }
}

/// Tells a world that lies on this chart of a planet what air and weight it has.
/// Do this once for a world of your own. [`crate::Worlds`] does it for its own.
pub fn settle(world: &mut Domain, planet: &Planet, chart: u32) {
    let ports = world.ports();
    let air = planet.air.clone();
    let law =
        move |at: Location, _: f64, _: Time| air.as_ref().map_or(VACUUM, |c| c.at(at.local[1]));
    *world.graph_mut().edit(&ports.air) = Field::new(law);
    let planet = planet.clone();
    let chart = planet.globe.chart(chart);
    let weight = move |at: Location, _: f64, _: Time| {
        // The world counts in the lattice of its own chart, whatever it calls that.
        let at = Location {
            chart: chart.id,
            ..at
        };
        (chart.axes(at).inverse() * planet.weight(chart.point(at))).to_array()
    };
    *world.graph_mut().edit(&ports.gravity) = Field::new(weight);
}
