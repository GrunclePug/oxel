//! Where the lake lies in the world of the ships: a disc of it on a planet of
//! real size, under the real sky, and what that looks like from far away.
use crate::maps::{self, lake::Lake};
use glam::{DQuat, DVec3};
use oxel_ground::{CELL, Geology, Location, systems::Time};
use oxel_ground_render::{Look, Skin};
use oxel_space::terrain::{
    cover,
    land::Land,
    places::{Place, SHAPE, kept, planet_beside},
};
use oxel_space::{Chart, Planet, Relief, Rough, Shape, Sky, compass, direction};
use std::{
    fmt,
    sync::{Arc, LazyLock, Once, OnceLock},
};

/// The map owns the ground so far from its origin, m. In the outer third of that
/// it goes over into the land of the planet.
pub const REACH: f64 = 4500.;
/// A desert on the generated planet, 64 km from a sea and 235 km from mountains
/// over 3000 m, latitude and longitude. The land around comes down to the lake
/// and must not go below the sea. Look again when the laws of the planet change,
/// because its coasts move with them.
const PLACE: [f64; 2] = [-25.132, -88.329];
/// The same on the rough planet that stands in for it, where the first place is
/// deep under the sea: 60 m high, and dry for 220 km around.
const ROUGH_PLACE: [f64; 2] = [-25.25, -162.];

pub struct Home {
    pub sky: Arc<Sky>,
    /// The chart that the map is.
    pub chart: Chart,
    /// When the sun stands over the lake as it does on the map.
    pub morning: Time,
    /// What each planet looks like, in the order of the sky.
    skins: Vec<Arc<dyn Skin>>,
    /// The planet, once it is made.
    pub land: Option<Arc<Land>>,
    /// The planet was not made yet, and this is a stand-in for it.
    pub rough: bool,
}

impl fmt::Debug for Home {
    fn fmt(&self, f: &mut fmt::Formatter) -> fmt::Result {
        f.write_str(if self.rough { "Rough" } else { "Real" })
    }
}

static REAL: OnceLock<Home> = OnceLock::new();
pub(super) static ROUGH: LazyLock<Home> = LazyLock::new(|| Home::on(None));
impl Home {
    /// The face of a planet.
    pub fn skin(&self, planet: usize) -> &Arc<dyn Skin> {
        &self.skins[planet]
    }
}

/// Makes the planet or reads it from disk, beside the game and long before
/// somebody flies.
pub fn prepare() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| match planet_beside() {
            Ok(land) => drop(REAL.get_or_init(|| Home::on(Some(land)))),
            Err(e) => eprintln!("The planet stays rough: {e}"),
        });
    });
}
/// The Earth with the lake on it, the Moon and the other planets, once the planet
/// is made.
pub fn real() -> Option<&'static Home> {
    REAL.get()
}
/// The same for a ship that is put somewhere now. While the planet is being made,
/// that is a rough one, and [`real`] tells when the ship can change over.
pub fn home() -> &'static Home {
    if let Some(home) = real() {
        return home;
    }
    // It lies on the disk and is there in a moment.
    match kept() {
        Some(land) => REAL.get_or_init(|| Home::on(Some(land))),
        None => &ROUGH,
    }
}

impl Home {
    fn on(made: Option<Arc<Land>>) -> Self {
        let rough = made.is_none();
        let land: Arc<dyn Relief> = match &made {
            Some(land) => land.clone(),
            None => Arc::new(Rough::earth()),
        };
        let sky = Sky::solar()
            .with_relief("Earth", land)
            .with_relief("Moon", Rough::moon())
            .with_relief("Mars", Rough::mars());
        let [latitude, longitude] = if rough { ROUGH_PLACE } else { PLACE };
        let up = direction(latitude, longitude);
        let sun = maps::find("lake").expect("the lake is a map").sun;
        let [azimuth, elevation] = [sun.azimuth, sun.elevation].map(|v| f64::from(v).to_radians());
        let earth = sky.find("Earth").expect("the Earth");
        // The way to the sun: x east, y up, z south.
        let ray = |t: Time| {
            let planet = sky.planet(earth);
            let turn = planet.turn(t, 0.);
            compass(up).inverse()
                * (turn.inverse() * sky.sun(earth, turn * planet.shape().point(up, 0.), t))
        };
        // It rises from midnight to noon.
        let minute = |m: i64| Time(m * 60 * Time::SECOND);
        let night = (0..1440)
            .min_by(|a, b| ray(minute(*a)).y.total_cmp(&ray(minute(*b)).y))
            .unwrap_or(0);
        let [mut low, mut high] = [night, night + 720].map(|m| minute(m).0);
        while high - low > 1 {
            let mid = low + (high - low) / 2;
            if ray(Time(mid)).y < elevation.sin() {
                low = mid
            } else {
                high = mid
            }
        }
        let morning = Time(high);
        // The map turns until the sun stands on the side where it wants it.
        let way = ray(morning);
        let (sky, id) = sky.with_map(
            "Earth",
            up,
            azimuth - way.x.atan2(way.z),
            REACH,
            Arc::new(Lake),
        );
        let planet = sky.planet(earth);
        let chart = planet.globe.chart(id);
        let face = |(k, planet): (usize, &Planet)| -> Arc<dyn Skin> {
            let home = k == earth;
            Arc::new(Face {
                relief: planet.relief.clone(),
                made: made.clone().filter(|_| home),
                shape: planet.shape(),
                map: home.then_some(chart),
            })
        };
        let skins = sky.planets().iter().enumerate().map(face).collect();
        Home {
            sky: Arc::new(sky),
            chart,
            morning,
            skins,
            land: made,
            rough,
        }
    }
    /// The turn that brings the planet of another home over this one, with the map
    /// on the map.
    pub fn over(&self, other: &Self) -> DQuat {
        let map = |h: &Self| h.chart.axes(Location::ZERO.on(h.chart.id));
        map(self) * map(other).inverse()
    }
}

/// The planet around a place of it that is a map of its own.
pub struct Around {
    pub place: &'static Place,
    pub chart: Chart,
    pub skin: Arc<dyn Skin>,
}
impl Around {
    /// Nothing without the planet, and then there is no such map either.
    pub fn of(place: &'static Place) -> Option<Self> {
        let land = kept()?;
        let skin = Arc::new(Face {
            relief: Some(land.clone()),
            made: Some(land),
            shape: SHAPE,
            map: None,
        });
        Some(Self {
            place,
            chart: place.chart(),
            skin,
        })
    }
}

/// Finer land than this takes the planet too long to make for a picture, m. It is one
/// whole level of the planet, so that nobody makes two and mixes them.
const FINE: f64 = oxel_space::terrain::sphere::pitch(oxel_space::terrain::fine::LAST);

/// Share of the light that a planet without any land sends back, grey.
const BARE: [f32; 3] = [0.3; 3];

/// The planet as the renderer asks for it.
struct Face {
    /// `None` is a smooth ball.
    relief: Option<Arc<dyn Relief>>,
    /// The land around the map, where it has colours of its own.
    made: Option<Arc<Land>>,
    shape: Shape,
    /// The chart of a map that is no part of the planet by itself.
    map: Option<Chart>,
}
impl Skin for Face {
    fn radius(&self) -> f64 {
        self.shape.radius
    }
    fn point(&self, up: DVec3, height: f64) -> DVec3 {
        self.shape.point(up, height)
    }
    fn turned(&self) -> u64 {
        self.made.as_ref().map_or(0, |land| land.turned())
    }
    fn look(&self, up: DVec3, detail: f64) -> Look {
        let Some(relief) = &self.relief else {
            return Look {
                height: 0.,
                colour: BARE,
                depth: -1.,
            };
        };
        let map = self
            .map
            .as_ref()
            .filter(|m| up.dot(m.cell([0, 0])) > 0.999_998);
        // Two squares of a patch to a cell of the land: it is smooth between them,
        // and a quarter of it has to be made.
        let detail = if map.is_some() {
            detail
        } else {
            (2. * detail).max(FINE)
        };
        let sea = relief.sea().unwrap_or(f64::MIN);
        let far = self
            .made
            .as_ref()
            .map(|land| land.far(up, detail.max(FINE)));
        // The land of the map is in the relief alone.
        let height = far
            .filter(|_| map.is_none())
            .map_or_else(|| relief.height(up, detail), |f| f.height);
        let mut colour = far.map_or_else(|| relief.colour(up), |f| f.colour);
        if let Some(map) = map {
            let at = map.find(up);
            let share = ((REACH - at.length()) / (REACH / 3.)).clamp(0., 1.) as f32;
            if share > 0. && height >= sea {
                let cell = (at / CELL).floor().to_array().map(|c| c as i128);
                let own = cover::colour(&Lake.column(cell), 0.);
                colour = std::array::from_fn(|i| colour[i] + share * (own[i] - colour[i]));
            }
        }
        Look {
            height: height.max(sea),
            colour,
            depth: far
                .filter(|_| map.is_none())
                .map_or(sea - height, |f| f.depth),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    #[test]
    fn the_sun_stands_over_the_lake_as_on_its_map() {
        let sun = maps::find("lake").unwrap().sun;
        let (planet, here) = (
            home().sky.owner(home().chart.id).unwrap(),
            Location::ZERO.on(home().chart.id),
        );
        let turn = home().sky.planet(planet).turn(home().morning, 0.);
        let ray = home()
            .sky
            .sun(planet, turn * home().chart.point(here), home().morning);
        let seen = home().chart.axes(here).inverse() * (turn.inverse() * ray);
        assert!(
            (seen.y.asin().to_degrees() - f64::from(sun.elevation)).abs() < 0.05,
            "{seen}"
        );
        assert!(
            (seen.x.atan2(seen.z).to_degrees() - f64::from(sun.azimuth)).abs() < 0.05,
            "{seen}"
        );
    }

    /// Whoever starts the game for the first time flies over the rough planet.
    #[test]
    fn the_rough_planet_is_dry_around_the_map() {
        let (land, up) = (Rough::earth(), direction(ROUGH_PLACE[0], ROUGH_PLACE[1]));
        let sea = land.sea().unwrap();
        for (km, way) in (0..=22)
            .flat_map(|r| (0..36).map(move |k| (10. * f64::from(r), f64::from(k) * TAU / 36.)))
        {
            let there =
                up + compass(up) * DVec3::new(way.cos(), 0., way.sin()) * (km * 1e3 / SHAPE.radius);
            let height = land.height(there.normalize(), 6.) - sea;
            assert!(height > 20., "{height:.0} m over the sea, {km} km away");
        }
    }

    /// The Moon had the seas and the woods of the Earth.
    #[test]
    fn every_planet_has_a_face_of_its_own() {
        let sky = &home().sky;
        let [earth, moon, mars] = ["Earth", "Moon", "Mars"].map(|n| sky.find(n).unwrap());
        let colour = |k: usize| home().skin(k).look(DVec3::X, 1e4).colour;
        assert!(home().skin(moon).radius() < 1.8e6 && home().skin(mars).radius() < 3.5e6);
        assert!(home().skin(earth).radius() > 6.3e6);
        // Grey, and red.
        let [r, _, b] = colour(moon);
        assert!((r / b - 1.).abs() < 0.3, "{:?}", colour(moon));
        let [r, _, b] = colour(mars);
        assert!(r > 3. * b, "{:?}", colour(mars));
        let depth = home().skin(moon).look(DVec3::X, 1e4).depth;
        assert!(depth < 0., "a sea on the Moon, {depth} m deep");
    }

    #[test]
    fn the_map_goes_over_into_the_land_around_it() {
        let height = |x: f64| {
            let home = home();
            home.skin(home.sky.find("Earth").unwrap())
                .look(
                    home.chart.up(Location::new(x, 0., 0.).on(home.chart.id)),
                    1.,
                )
                .height
        };
        assert!(
            (height(-128.) - Lake.column([(-128. / CELL) as i128, 0]).height.max(0.)).abs() < 0.1
        );
        for k in 200..700 {
            let x = 10. * f64::from(k);
            assert!((height(x + 1.) - height(x)).abs() < 1.5, "a step at {x} m");
        }
    }
}
