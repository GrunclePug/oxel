//! The planet that a map lies on, beyond the ground of its mesh, and for a ship
//! that leaves the map a frame that goes along once that ground is out of sight.
use super::home::{Around, Home, REACH};
use crate::craft::Shown;
use glam::{DQuat, DVec3};
use oxel_ground::{
    Location, Mesh,
    sky::{
        passing,
        shroud::{Shown as Clouds, Shrouded},
    },
    systems::Time,
};
use oxel_ground_render::{Globe, MESH_ENDS, Scene, Shrouding, camera::Orbit};
use oxel_space::terrain::places::{Place, SHAPE};
use oxel_space::{Chart, degrees};
use std::sync::Arc;

/// Metres between the places that the frame rests at. Far from it a number for
/// the graphics card is too coarse for a ship.
const REST: f64 = 512.;
/// Waves of the land below the eye that count for how high that is, m, and by which
/// share of its height it moves before somebody asks again.
const COARSE: f64 = 50.;
const NEAR: f64 = 0.02;
/// From so high on somebody soon sees the clouds of the whole planet, m over the land.
const FAR: f64 = 1500.;
/// Clouds over a chart that a ship enters so high above the land are where they are for the
/// map, as long as this is near enough to be flat, m. Lower ones stay where they were.
const HIGH: f64 = 5e4;
const FLAT: f64 = 1.5e6;
/// The weather at large of a clock begins a day before it, s.
const BEFORE: f64 = 86_400.;

/// By how much the axes of a chart are turned on those of the map, from +Z towards +X, and
/// where its origin lies there, m along x and z.
type Carried = (f64, [f64; 2]);

#[derive(Default)]
pub struct Aloft {
    /// The chart that the camera is in, the time there, and the home that both
    /// belong to. `None` where no ship is.
    here: Option<(Chart, Time, &'static Home)>,
    /// Without a ship, on a map that is a piece of the planet.
    around: Option<Around>,
    /// The chart of the ground, and how high the land lies there, m.
    ground: u32,
    land: f64,
    /// Where that was asked for on such a map: the way up, and the height of the eye.
    asked: Option<(DVec3, f64)>,
    away: bool,
    /// Seconds of whoever looks on.
    now: f64,
    /// Without any ground.
    void: Mesh,
    /// How the clouds of the map go on over the chart that the camera is in.
    carried: Carried,
    /// The clouds of the planet, for one of the skies that the player asked for, and those of
    /// this moment.
    shrouded: Option<(Shrouded, Option<u32>)>,
    clouds: Option<([Arc<Clouds>; 2], f64)>,
}

fn flat(at: Location) -> [f64; 2] {
    let [x, _, z] = at.relative_to(Location::ZERO.on(at.chart));
    [x, z]
}
/// The chart in which a point of another one lies at `here` and `there`, seen from the one that
/// `last` was for. `turn` takes axes of that one into its own.
fn carry((turned, middle): Carried, here: [f64; 2], there: [f64; 2], turn: DQuat) -> Carried {
    let spin = |by: f64, [x, z]: [f64; 2]| {
        let (s, c) = by.sin_cos();
        [x * c + z * s, z * c - x * s]
    };
    let way = turn.inverse() * DVec3::Z;
    let now = turned + way.x.atan2(way.z);
    let (was, is) = (spin(turned, here), spin(now, there));
    (now, [0, 1].map(|k| middle[k] + was[k] - is[k]))
}

fn chart(home: &Home, id: u32) -> Chart {
    let sky = &home.sky;
    sky.planet(sky.owner(id).expect("a ship is near a planet"))
        .globe
        .chart(id)
}

impl Aloft {
    /// Whether the ground of the map is out of sight.
    pub fn away(&self) -> bool {
        self.away
    }
    /// Whether it is, and a ship may have gone on to where the map has no weather.
    pub fn abroad(&self) -> bool {
        self.away && self.here.is_some()
    }
    /// The planet and the latitude and longitude, for a player who has left the map.
    pub fn whereabouts(&self, at: Location) -> Option<[String; 2]> {
        let (chart, _, home) = self.here?;
        let [x, _, z] = at.relative_to(Location::ZERO);
        if chart.id == home.chart.id && x.hypot(z) < REACH {
            return None;
        }
        let planet = home.sky.planet(home.sky.owner(chart.id)?);
        let [north, east] = degrees(chart.up(at.on(chart.id)));
        let side = |v: f64, [plus, minus]: [&str; 2]| {
            format!("{:.2}° {}", v.abs(), if v < 0. { minus } else { plus })
        };
        Some([
            planet.name.to_owned(),
            format!("{}   {}", side(north, ["N", "S"]), side(east, ["E", "W"])),
        ])
    }
    /// Before the camera goes after `craft`: whatever chart that is in now, the
    /// camera stays where it is and goes on looking the same way.
    /// The map may be a `place` of the planet.
    pub fn follow(
        &mut self,
        crafts: &[Shown],
        helm: usize,
        camera: &mut Orbit,
        place: Option<&'static Place>,
    ) {
        let last = self.around.take();
        // Each ship has a clock, and the sky is that of the one that somebody flies.
        let flight = crafts[helm].flight.as_ref();
        let Some(any) = flight.or_else(|| crafts.iter().find_map(|c| c.flight.as_ref())) else {
            let around = place.and_then(|p| {
                last.filter(|a| std::ptr::eq(a.place, p))
                    .or_else(|| Around::of(p))
            });
            *self = Self {
                around,
                land: self.land,
                asked: self.asked,
                now: self.now,
                void: std::mem::take(&mut self.void),
                shrouded: self.shrouded.take(),
                clouds: self.clouds.take(),
                ..Self::default()
            };
            return;
        };
        let id = flight.map_or(any.ground, |f| f.chart);
        let home = flight.unwrap_or(any).home;
        (self.ground, self.asked) = (any.ground, None);
        self.land = flight.map_or(crafts[helm].at.local[1], |f| f.i.altitude - f.i.height);
        let now = match self.here {
            Some((c, _, h)) if c.id == id && std::ptr::eq(h, home) => c,
            last => {
                let next = chart(home, id);
                // On the map a place stays the same place, whatever planet lies around it.
                let low = flight.is_none_or(|f| f.i.altitude < super::ABOVE);
                let on_map = |h: &Home, id: u32| h.chart.id == id;
                if let Some((last, _, before)) = last
                    && !(low && on_map(before, last.id) && on_map(home, id))
                {
                    let from = camera.target.on(last.id);
                    // The real planet may have taken the place of the rough one. The others
                    // stay where they are.
                    let earth = before.sky.owner(last.id) == before.sky.owner(before.chart.id);
                    let over = if earth {
                        home.over(before)
                    } else {
                        DQuat::IDENTITY
                    };
                    let to = next.place(over * last.point(from));
                    let turn = next.axes(to).inverse() * over * last.axes(from);
                    let way = turn * DVec3::new(camera.yaw.sin(), 0., camera.yaw.cos());
                    (camera.target, camera.yaw) = (to.on(0), way.x.atan2(way.z));
                    let point = next.point(to);
                    let map = home.chart.place(point);
                    let [x, z] = flat(map);
                    self.carried = if to.local[1] > HIGH && x.hypot(z) < FLAT {
                        let turn = next.axes(to).inverse() * home.chart.axes(map);
                        carry(Carried::default(), [x, z], flat(to), turn)
                    } else {
                        carry(self.carried, flat(from), flat(to), turn)
                    };
                }
                next
            }
        };
        self.here = Some((now, flight.unwrap_or(any).time, home));
    }
    /// How the clouds of the map go on over the chart that the camera is in. Another planet
    /// has none of them.
    pub fn carried(&self) -> Option<Carried> {
        let same = self.here.is_none_or(|(chart, _, home)| {
            home.sky.owner(chart.id) == home.sky.owner(home.chart.id)
        });
        same.then_some(self.carried)
    }
    /// The clouds of the whole planet around what the camera looks at.
    pub fn shrouding(&self, camera: &Orbit) -> Option<Shrouding> {
        self.carried()?;
        let (ends, share) = self.clouds.clone()?;
        let around = self.around.as_ref().map(|a| a.chart);
        let chart = self.here.map(|h| h.0).or(around)?;
        // Its north pole is z, and that of the weather is y.
        let poles = DQuat::from_rotation_x(-std::f64::consts::FRAC_PI_2);
        Some(Shrouding {
            ends,
            share,
            turn: (poles * chart.axes(camera.eye().on(chart.id))).normalize(),
            origin: (poles * chart.axes(Location::ZERO.on(chart.id))).normalize(),
            radius: SHAPE.radius,
        })
    }
    /// After it did, `elapsed` seconds after the last time. The `clock` of the planet is that of
    /// one of the skies that the player asked for, and pictures that are the same each time
    /// `wait` for its clouds.
    pub fn settle(
        &mut self,
        camera: &Orbit,
        elapsed: f64,
        clock: Option<(f64, Option<u32>)>,
        wait: bool,
    ) {
        self.settles(camera, elapsed);
        let planet = self.here.is_some() || self.around.is_some();
        let high = camera.eye().local[1] - self.land > FAR;
        let Some((clock, sky)) = clock.filter(|_| planet) else {
            (self.shrouded, self.clouds) = (None, None);
            return;
        };
        if self.shrouded.as_ref().is_some_and(|s| s.1 != sky) {
            (self.shrouded, self.clouds) = (None, None);
        }
        if self.shrouded.is_none() && high {
            let weather = passing::earth(clock).starting(clock - BEFORE);
            let some = Shrouded::new(weather, SHAPE.radius, clock);
            self.shrouded = Some((some, sky));
        }
        if let Some((some, _)) = &mut self.shrouded {
            self.clouds = some.at(clock, wait);
        }
    }
    fn settles(&mut self, camera: &Orbit, elapsed: f64) {
        self.now += elapsed;
        self.away = match (&self.here, &self.around) {
            (Some((chart, ..)), _) => {
                let height = camera.eye().local[1];
                chart.id != self.ground || height - self.land > MESH_ENDS
            }
            (None, Some(around)) => {
                let chart = &around.chart;
                let (up, height) = SHAPE.normal(chart.point(camera.eye().on(chart.id)));
                // The land takes a while to say, and high up a small way changes nothing.
                let near = |&(last, from): &(DVec3, f64)| {
                    let moved = (up - last).length() * SHAPE.radius;
                    moved.max((height - from).abs()) < NEAR * (height - self.land).max(100.)
                };
                if !self.asked.as_ref().is_some_and(near) {
                    self.land = around.skin.look(up, COARSE).height;
                    self.asked = Some((up, height));
                }
                height - self.land > MESH_ENDS
            }
            (None, None) => false,
        };
        if self.away {
            let step = (REST / oxel_ground::CELL) as i128;
            let [x, z] = camera.target.cell.map(|c| c.div_euclid(step) * step);
            self.void.anchor = Location {
                chart: 0,
                cell: [x, z],
                local: [0., (camera.target.local[1] / REST).round() * REST, 0.],
            };
        }
    }
    /// The mesh that is in the picture.
    pub fn mesh<'a>(&'a self, near: &'a Mesh) -> &'a Mesh {
        if self.away { &self.void } else { near }
    }
    /// The same scene with the planet, and out there without what lies on the map.
    pub fn scene<'a>(&'a self, camera: &Orbit, wait: bool, scene: Scene<'a>) -> Scene<'a> {
        let Some(chart) = self
            .here
            .map(|h| h.0)
            .or(self.around.as_ref().map(|a| a.chart))
        else {
            return scene;
        };
        let target = camera.target.on(chart.id);
        let (point, axes) = (chart.point(target), chart.axes(target));
        let to_target = DVec3::from_array(camera.target.relative_to(scene.lens.anchor));
        let eye = scene.lens.eye.as_dvec3();
        // Up there it is that far from the plane around the target to the ball.
        let seen = point + axes * (eye - to_target);
        // A map without a ship has a sun of its own.
        let (skin, shape, sun, stars) = match (&self.here, &self.around) {
            (None, Some(around)) => (&around.skin, SHAPE, None, axes),
            _ => {
                let (_, time, home) = self.here.expect("a ship is here");
                let sky = &home.sky;
                let about = sky.owner(chart.id).expect("a ship is near a planet");
                let planet = sky.planet(about);
                let turn = planet.turn(time, 0.);
                (
                    home.skin(about),
                    planet.shape(),
                    Some(axes.inverse() * (turn.inverse() * sky.sun(about, turn * point, time))),
                    turn * axes,
                )
            }
        };
        let (up, height) = shape.normal(seen);
        let e2 = shape.flat * (2. - shape.flat);
        let w = (1. - e2 * up.z * up.z).sqrt();
        let globe = Globe {
            skin,
            middle: to_target - axes.inverse() * point,
            turn: axes.inverse(),
            // Of the ball that fits best below the eye.
            radius: shape.radius * (1. - e2).sqrt() / (w * w),
            height,
            over: height - self.land,
            sun,
            stars: stars.normalize(),
            wait,
            now: self.now,
        };
        let scene = Scene {
            globe: Some(globe),
            ..scene
        };
        if self.away {
            Scene {
                particles: &[],
                imprints: None,
                ..scene
            }
        } else {
            scene
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::home::{ROUGH, home};
    use super::super::{Below, LANDER, LANDER_MADE, ORBITER, ORBITER_MADE, Vessel, orbiting};
    use super::*;
    use oxel_space::Flight;

    /// A chart that lies 100 m east and 50 m north of the last one, a quarter turned.
    #[test]
    fn clouds_stay_where_they_are_from_chart_to_chart() {
        let quarter = DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2);
        // What is +Z there is -X here, so a way along +X there is one along +Z here.
        let next = carry((0., [0.; 2]), [100., 50.], [0.; 2], quarter);
        assert!((next.1[0] - 100.).hypot(next.1[1] - 50.) < 1e-9);
        let (s, c) = next.0.sin_cos();
        let z = quarter.inverse() * DVec3::Z;
        assert!((z.x - s).abs() < 1e-9 && (z.z - c).abs() < 1e-9);
        // And back again.
        let (turned, middle) = carry(next, [0.; 2], [100., 50.], quarter.inverse());
        assert!(turned.abs() < 1e-9 && middle[0].hypot(middle[1]) < 1e-9);
    }

    /// Day and night went by the first ship of the world.
    #[test]
    fn the_sky_is_that_of_the_ship_that_somebody_flies() {
        let ship = |later: i64| {
            let mut f = orbiting(home(), ORBITER_MADE.design.clone());
            f.time = Time(home().morning.0 + later * Time::SECOND);
            Shown {
                flight: Some(Arc::new(Vessel::new(&ORBITER_MADE).dials(&f))),
                ..Shown::new(&ORBITER, Location::ZERO)
            }
        };
        let crafts = [ship(0), ship(40_000)];
        for (helm, craft) in crafts.iter().enumerate() {
            let mut aloft = Aloft::default();
            aloft.follow(&crafts, helm, &mut Orbit::default(), None);
            let time = craft.flight.as_ref().map(|f| f.time);
            assert_eq!(aloft.here.map(|h| h.1), time, "in ship {helm}");
        }
    }

    /// The Earth is flattened, and the map lies a little farther north on the real one.
    /// The camera jumped by 65 m.
    #[test]
    fn the_camera_stays_when_the_real_planet_comes() {
        oxel_space::terrain::places::planet().unwrap();
        let mut aloft = Aloft::default();
        let mut camera = Orbit {
            target: Location::ZERO.translated([200., 5., -80.]),
            ..Orbit::default()
        };
        let before = (camera.target, camera.yaw);
        for home in [&*ROUGH, home()] {
            let mut v = Vessel::new(&LANDER_MADE);
            (v.home, v.below) = (home, Below::home(home));
            let place = Location::ZERO.on(home.chart.id);
            let design = LANDER_MADE.design.clone();
            let f = Flight::standing(home.sky.clone(), design, home.morning, place, 0.);
            let crafts = [Shown {
                flight: Some(Arc::new(v.dials(&f))),
                ..Shown::new(&LANDER, Location::ZERO)
            }];
            aloft.follow(&crafts, 0, &mut camera, None);
            assert_eq!((camera.target, camera.yaw), before);
        }
        assert!(aloft.here.is_some_and(|h| !h.2.rough));
    }

    /// Without a ship the mesh stayed for good, however high the camera went.
    #[test]
    fn the_mesh_ends_above_a_place_of_the_planet_as_well() {
        oxel_space::terrain::places::planet().unwrap();
        let place = Place::find("bay").expect("a place of the planet");
        let crafts = [Shown::new(&ORBITER, Location::ZERO)];
        let mut aloft = Aloft::default();
        for (height, away) in [(300., false), (2e4, true), (300., false)] {
            let mut camera = Orbit {
                target: Location::ZERO.translated([0., height, 0.]),
                ..Orbit::default()
            };
            aloft.follow(&crafts, 0, &mut camera, Some(place));
            aloft.settle(&camera, 0., None, false);
            assert_eq!(aloft.away(), away, "at {height} m");
            // Its weather and its woods stay.
            assert!(!aloft.abroad());
        }
    }
}
