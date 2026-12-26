//! The planet that a map lies on, beyond the ground of its mesh, and for a ship
//! that leaves the map a frame that goes along once that ground is out of sight.
use super::home::{Around, Home, REACH};
use crate::craft::Shown;
use glam::DVec3;
use oxel_ground::{Location, Mesh, systems::Time};
use oxel_ground_render::{Globe, MESH_ENDS, Scene, camera::Orbit};
use oxel_planet::places::{Place, SHAPE};
use oxel_space::{Chart, degrees};

/// Metres between the places that the frame rests at. Far from it a number for
/// the graphics card is too coarse for a ship.
const REST: f64 = 512.;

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
    away: bool,
    /// Without any ground.
    void: Mesh,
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
                land: crafts[helm].at.local[1],
                ..Self::default()
            };
            return;
        };
        let id = flight.map_or(any.ground, |f| f.chart);
        let home = flight.unwrap_or(any).home;
        self.ground = any.ground;
        self.land = flight.map_or(crafts[helm].at.local[1], |f| f.i.altitude - f.i.height);
        let now = match self.here {
            Some((c, _, h)) if c.id == id && std::ptr::eq(h, home) => c,
            last => {
                let next = chart(home, id);
                if let Some((last, _, before)) = last {
                    let from = camera.target.on(last.id);
                    // The real planet may have taken the place of the rough one.
                    let over = home.over(before);
                    let to = next.place(over * last.point(from));
                    let turn = next.axes(to).inverse() * over * last.axes(from);
                    let way = turn * DVec3::new(camera.yaw.sin(), 0., camera.yaw.cos());
                    (camera.target, camera.yaw) = (to.on(0), way.x.atan2(way.z));
                }
                next
            }
        };
        self.here = Some((now, flight.unwrap_or(any).time, home));
    }
    /// After it did.
    pub fn settle(&mut self, camera: &Orbit) {
        let Some((chart, ..)) = self.here else { return };
        let height = camera.eye().local[1];
        self.away = chart.id != self.ground || height - self.land > MESH_ENDS;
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
        let (skin, shape, sun, stars, land) = match (&self.here, &self.around) {
            (None, Some(around)) => (
                &around.skin,
                SHAPE,
                None,
                axes,
                around.skin.look(seen.normalize(), 50.).height,
            ),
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
                    self.land,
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
            over: height - land,
            sun,
            stars: stars.normalize(),
            wait,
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
