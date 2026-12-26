//! Where the lake lies in the world of the ships: a disc of it on a planet of
//! real size, under the real sky, and what that looks like from far away.
use crate::maps::{self, lake::Lake};
use glam::DVec3;
use oxel_ground::{CELL, Geology, systems::Time};
use oxel_ground_render::{Look, Skin};
use oxel_planet::{
    land::{GLOBE, Land},
    places::{Place, SEED, SHAPE, planet},
    store,
};
use oxel_space::{Chart, Relief, Rough, Shape, Sky, compass, direction};
use std::sync::{Arc, LazyLock, Once};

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
    pub skin: Arc<dyn Skin>,
    /// The planet was not made yet, and this is a stand-in for it.
    pub rough: bool,
}

/// Makes the planet or reads it from disk, beside the game and long before
/// somebody flies.
pub fn prepare() {
    static ONCE: Once = Once::new();
    ONCE.call_once(|| {
        std::thread::spawn(|| match planet() {
            Ok(_) => drop(LazyLock::force(&HOME)),
            Err(e) => eprintln!("The planet stays rough: {e}"),
        });
    });
}

/// The Earth with the lake on it, the Moon and the other planets.
pub static HOME: LazyLock<Home> = LazyLock::new(|| {
    let (land, made) = land();
    let rough = made.is_none();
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
    let skin = Arc::new(Face {
        relief: planet.relief.clone().expect("it has land"),
        made,
        shape: planet.shape(),
        map: Some(chart),
    });
    Home {
        sky: Arc::new(sky),
        chart,
        morning,
        skin,
        rough,
    }
});

/// The land of the planet. It takes two minutes to make, so whoever flies before
/// that gets a rough one until the next start.
fn land() -> (Arc<dyn Relief>, Option<Arc<Land>>) {
    if store::ready(SEED, GLOBE) {
        match planet() {
            Ok(land) => return (Arc::new(land.clone()), Some(land)),
            Err(e) => eprintln!("The planet stays rough: {e}"),
        }
    }
    (Arc::new(Rough::earth()), None)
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
        let land = planet().ok()?;
        let skin = Arc::new(Face {
            relief: land.clone(),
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

/// Finer land than this takes the planet too long to make for a picture, m.
const FINE: f64 = 20.;

/// The planet as the renderer asks for it.
struct Face {
    relief: Arc<dyn Relief>,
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
    fn look(&self, up: DVec3, detail: f64) -> Look {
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
        let (height, sea) = (
            self.relief.height(up, detail),
            self.relief.sea().unwrap_or(f64::MIN),
        );
        let mut colour = self
            .made
            .as_ref()
            .map_or_else(|| self.relief.colour(up), |land| land.tint(up, height));
        if let Some(map) = map {
            let at = map.find(up);
            let share = ((REACH - at.length()) / (REACH / 3.)).clamp(0., 1.) as f32;
            if share > 0. && height >= sea {
                let own = shade(&Lake.column((at / CELL).floor().to_array().map(|c| c as i128)));
                colour = std::array::from_fn(|i| colour[i] + share * (own[i] - colour[i]));
            }
        }
        Look {
            height: height.max(sea),
            colour,
            depth: sea - height,
        }
    }
}
/// The mean colour of the ground, with the colours of `natural/ground.wgsl`.
fn shade(c: &oxel_ground::Column) -> [f32; 3] {
    const SOIL: [[f64; 3]; 4] = [
        [0.183, 0.166, 0.144],
        [0.364, 0.238, 0.123],
        [0.157, 0.086, 0.045],
        [0.088, 0.050, 0.029],
    ];
    let all: f64 = c.soil.iter().sum();
    let bare = if all > 0.02 { 0. } else { 1. };
    let wet = 1. - 0.5 * ((c.moisture - 0.2) / 0.5).clamp(0., 1.);
    std::array::from_fn(|i| {
        let soil: f64 = SOIL.iter().zip(c.soil).map(|(s, m)| s[i] * m).sum::<f64>() / all.max(1e-6);
        let ground = soil * wet * (1. - bare) + 0.15 * bare;
        (ground + (0.05 - ground) * c.asphalt.clamp(0., 1.)) as f32
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::Location;
    use std::f64::consts::TAU;

    #[test]
    fn the_sun_stands_over_the_lake_as_on_its_map() {
        let sun = maps::find("lake").unwrap().sun;
        let (planet, here) = (
            HOME.sky.owner(HOME.chart.id).unwrap(),
            Location::ZERO.on(HOME.chart.id),
        );
        let turn = HOME.sky.planet(planet).turn(HOME.morning, 0.);
        let ray = HOME
            .sky
            .sun(planet, turn * HOME.chart.point(here), HOME.morning);
        let seen = HOME.chart.axes(here).inverse() * (turn.inverse() * ray);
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

    #[test]
    fn the_map_goes_over_into_the_land_around_it() {
        let height = |x: f64| {
            HOME.skin
                .look(
                    HOME.chart.up(Location::new(x, 0., 0.).on(HOME.chart.id)),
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
