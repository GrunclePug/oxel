//! Every map, with the places on it where a game can begin and the light and
//! weather it starts under. A new map is one more entry in [`MAPS`]: the panel,
//! the start options and the replays read it from there.
mod bay;
mod firs;
mod grounds;
pub mod lake;
pub(crate) mod lakeside;
use oxel_server::grounds::noise;
mod playground;
mod shore;
mod snow;
mod strips;
mod valley;

use crate::craft::Card;
pub use crate::craft::poles::Pole;
use anyhow::{Result, bail};
use egui::Color32;
use oxel_ground::divide::{Scenario, open, season};
use oxel_ground::{CELL, Column, Domain, Geology, Location, Wind};
use oxel_ground_render::{Mark, Sun, WaterKind};
use oxel_space::terrain::places::{PLACES, Place, planet};
use oxel_plants::woods::Plan;
pub use oxel_bodies::props as things;
pub use oxel_scene_render::roads as road;
use oxel_validation::scenes::{Show, scene::Stand};
use std::{f64::consts::FRAC_PI_2, sync::LazyLock};

pub struct Map {
    pub key: &'static str,
    pub label: &'static str,
    pub sites: Vec<Site>,
    pub sun: Sun,
    pub temperature: f64,
    pub wind: Wind,
    /// Where on Earth the weather passes that a player may ask for.
    pub climate: Climate,
    /// Optical body-of-water class for lakes, rivers, and coasts on this map.
    pub water: WaterKind,
    /// The pickup's paint, linear.
    pub paint: [f32; 3],
    /// Of the emblem in the panel.
    pub colour: Color32,
    build: fn(&Site, u32, oxel_space::terrain::tuning::Covering) -> Domain,
    /// What grows there.
    pub woods: fn(&Site) -> Option<&'static Plan>,
    /// Whether places have names to show, such as the kind of their snow.
    pub name: Option<fn(Location) -> &'static str>,
    pub poles: fn() -> Vec<Pole>,
    /// What is painted on its asphalt.
    pub marks: fn(&Site) -> Vec<Mark>,
    /// Rocks, signs, benches, and whatever else stands there.
    pub things: fn(&Site) -> Vec<things::Thing>,
}
/// A place on Earth with weather like that by hand on a map, in the season that fits.
#[derive(Clone, Copy, Debug)]
pub struct Climate {
    /// Degrees north and east, and metres over the sea at `y = 0`.
    latitude: f64,
    longitude: f64,
    height: f64,
    north: f64,
    /// Days since New Year.
    pub day: f64,
}
impl Climate {
    /// Even with the clock stopped, place the sun on its path for this day.
    fn sunlight(&self, local_seconds: f64) -> Sun {
        use oxel_ground::sky::planet::EARTH;
        let season = EARTH.season(self.day * EARTH.day);
        let sun = EARTH.stands(self.latitude, season, local_seconds / EARTH.day);
        let [x, up, z] = self.site().axes(sun.at);
        sky(
            x.atan2(z).to_degrees() as f32,
            up.asin().to_degrees() as f32,
        )
    }

    pub fn site(&self) -> oxel_ground::sky::Site {
        let Self {
            latitude,
            longitude,
            height,
            ..
        } = *self;
        oxel_ground::sky::Site {
            latitude,
            longitude,
            height,
            north: self.north,
        }
    }
}
/// Land that is a function of metres along +X and +Z, under air of so many °C.
struct Air(f64, fn([f64; 2]) -> Column);
impl Geology for Air {
    fn column(&self, cell: [i128; 2]) -> Column {
        self.1(cell.map(|c| (c as f64 + 0.5) * CELL))
    }
    fn temperature(&self) -> f64 {
        self.0
    }
}

/// Where a game begins.
pub struct Site {
    pub key: &'static str,
    pub label: &'static str,
    /// What Divide sets up there.
    scenario: Scenario,
    /// What stands where from the start. The pickup is in every world, and it
    /// starts at the map's own place without a berth.
    pub berths: &'static [Berth],
    /// The craft the player starts in, if it is not the pickup.
    pub helm: Option<&'static str>,
    /// The experiment that runs there, in a small world of its own.
    pub show: Option<&'static Show>,
}

#[derive(Clone, Copy)]
pub struct Berth {
    /// The key of a craft.
    pub craft: &'static str,
    /// Metres from the origin, along +X and +Z.
    pub at: [f64; 2],
    /// Radians from +Z towards +X.
    pub heading: f64,
}

/// Two entries of the tables here are the same when their keys are.
macro_rules! by_key {
    ($($table:ty),+) => {$(
        impl PartialEq for $table {
            fn eq(&self, other: &Self) -> bool {
                self.key == other.key
            }
        }
        impl std::fmt::Debug for $table {
            fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
                f.write_str(self.key)
            }
        }
    )+};
}
by_key!(Map, Site);

const DIVIDE: [Site; 6] = [
    site(
        "route",
        "Field route",
        // On level snow, where the first crate can slide towards the track.
        &[berth("crate", [-9.5, 4.], FRAC_PI_2)],
    ),
    survey("bog", "Mud bog", Scenario::MudBog),
    survey("coast", "Sandcastle coast", Scenario::SandcastleCoast),
    survey("quarry", "Quarry dig", Scenario::QuarryDig),
    survey("rollover", "Rollover ramp", Scenario::Rollover),
    survey("dam", "Dam break", Scenario::DamBreak),
];
const fn survey(key: &'static str, label: &'static str, scenario: Scenario) -> Site {
    Site {
        scenario,
        ..site(key, label, &[])
    }
}
/// Every scene, by the second half of the name of its rig.
fn fixtures() -> Vec<Site> {
    let shown = oxel_validation::scenes::SHOWS.iter();
    shown
        .map(|show| Site {
            show: Some(show),
            ..site(
                show.rig.rsplit('/').next().unwrap_or(show.rig),
                show.title,
                &[],
            )
        })
        .chain(BENCHES)
        .collect()
}
/// Those on a paved floor with the pickup, where the player has tools.
const BENCHES: [Site; 2] = [
    Site {
        helm: Some("wheel"),
        ..site(
            "wheel",
            "Wheel with five nuts",
            &[berth("wheel", [2.6, 1.4], 0.)],
        )
    },
    Site {
        helm: Some("flange"),
        ..site(
            "flange",
            "Pipe flange, eight bolts",
            &[berth("flange", [2.6, 1.4], 0.)],
        )
    },
];

const fn site(key: &'static str, label: &'static str, berths: &'static [Berth]) -> Site {
    Site {
        key,
        label,
        scenario: Scenario::ProvingGround,
        berths,
        helm: None,
        show: None,
    }
}
const fn berth(craft: &'static str, at: [f64; 2], heading: f64) -> Berth {
    Berth { craft, at, heading }
}

const fn sky(azimuth: f32, elevation: f32) -> Sun {
    Sun { azimuth, elevation }
}
const fn wind(speed: f64, towards: f64, roughness: f64) -> Wind {
    Wind {
        speed,
        towards,
        roughness,
    }
}
const fn climate([latitude, longitude, height]: [f64; 3], day: f64) -> Climate {
    Climate {
        latitude,
        longitude,
        height,
        north: std::f64::consts::PI,
        day,
    }
}
const LAKE_AIR: f64 = 17.;

/// Whoever left these in the car park has gone for a walk, with the keys in them.
const SEDAN: Berth = berth("sedan", [11.4, -9.7], 1.6);
const RALLY: Berth = berth("rally", [11.4, -12.6], 1.6);
const MOTORCYCLE: Berth = berth("motorcycle", [12., -15.2], 1.3);
const BUGGY: Berth = berth("buggy", [-11.4, -5.8], 1.54);
const SIXWHEELER: Berth = berth("sixwheeler", [-12.55, -15.3], 0.02);

const LAKE: [Site; 8] = [
    site(
        "slip",
        "Boat at the quay",
        &[
            berth("pickup", [-3.4, -2.7], 0.),
            // Allow for a six-engine refit in place. The outer cowling
            // reaches 2.05 m from centre and the timber face is at x = 1.5.
            berth("boat", [3.75, 8.], 0.),
            // At the deep end of the beach jetty, clear of the launch's way out.
            berth("skiff", [34.24, 37.], 0.),
            berth("crate", [-11., 21.], 0.5),
            RALLY,
            SEDAN,
            MOTORCYCLE,
            BUGGY,
            SIXWHEELER,
        ],
    ),
    site(
        "beach",
        "Beach",
        &[
            berth("pickup", [64., 2.], 0.),
            RALLY,
            SEDAN,
            MOTORCYCLE,
            BUGGY,
            SIXWHEELER,
        ],
    ),
    site(
        "trees",
        "Trees on three soils",
        &[
            berth("pickup", [2., -54.5], 1.57),
            RALLY,
            SEDAN,
            MOTORCYCLE,
            BUGGY,
            SIXWHEELER,
        ],
    ),
    site(
        "bar",
        "Sandbar and bay",
        &[
            berth("pickup", [-146., 12.], 0.28),
            berth("crate", [-141., 45.], 1.),
        ],
    ),
    site("island", "Island", &[berth("pickup", [57., 211.], 0.6)]),
    site(
        "ford",
        "Ford in the river",
        &[berth("pickup", [34., 347.], -1.57)],
    ),
    site(
        "meadow",
        "Ship on a meadow",
        &[
            berth("pickup", [-108., -52.], -2.49),
            berth("lander", lake::MEADOW, 0.),
        ],
    ),
    site(
        "pad",
        "Rocket on its pad",
        &[
            berth("pickup", [102., -68.], 1.94),
            berth("rocket", lake::PAD, 0.),
        ],
    ),
];

/// Each strip of snow from its near end, as they lie from left to right.
const SNOW: [Site; 9] = [
    site("start", "Start", &[berth("pickup", [0., 0.], 0.)]),
    site("powder", "New powder", &[berth("pickup", [37.5, 8.], 0.)]),
    site(
        "settled",
        "Settled snow",
        &[berth("pickup", [22.5, 8.], 0.)],
    ),
    site("old", "Old snow", &[berth("pickup", [7.5, 8.], 0.)]),
    site("slab", "Packed by wind", &[berth("pickup", [-7.5, 8.], 0.)]),
    site("wet", "Wet snow", &[berth("pickup", [-22.5, 8.], 0.)]),
    site("deep", "Deep powder", &[berth("pickup", [-37.5, 8.], 0.)]),
    site("slope", "Slope", &[berth("pickup", [-54., 45.], -1.57)]),
    site("bank", "Snow bank", &[berth("pickup", [-50., 115.], -1.57)]),
];

/// Each strip of ground from its near end, in the same way.
const GROUNDS: [Site; 6] = [
    site(
        "dirt",
        "Dry dirt",
        &[
            berth("pickup", [37.5, 8.], 0.),
            berth("crate", [43., 21.], FRAC_PI_2),
        ],
    ),
    site("gravel", "Gravel", &[berth("pickup", [22.5, 8.], 0.)]),
    site("sand", "Dry sand", &[berth("pickup", [7.5, 8.], 0.)]),
    site("wet-sand", "Wet sand", &[berth("pickup", [-7.5, 8.], 0.)]),
    site("mud", "Mud", &[berth("pickup", [-22.5, 8.], 0.)]),
    site(
        "flooded",
        "Flooded mud",
        &[berth("pickup", [-37.5, 8.], 0.)],
    ),
];

/// The first is where the lab starts. Each has a usual day there, and the wind
/// stands where it shows the dust.
pub static MAPS: LazyLock<Vec<Map>> = LazyLock::new(|| {
    let divide = Climate {
        north: 0.,
        ..climate(season::SITE, season::DAY)
    };
    vec![
        Map {
            key: "divide",
            label: "Divide",
            sites: Vec::from(DIVIDE),
            sun: divide.sunlight(17. * crate::tuning::HOUR.one),
            temperature: season::temperature(),
            wind: wind(4., 1.9, 0.01),
            climate: divide,
            water: WaterKind::Muddy,
            paint: [0.52, 0.075, 0.03],
            colour: Color32::from_rgb(139, 224, 193),
            build: |site, seed, _| match site.scenario {
                Scenario::ProvingGround => valley::world(seed),
                other => open(other, seed),
            },
            woods: |site| site.surveyed().then_some(&valley::PLAN),
            name: None,
            poles: Vec::new,
            marks: valley::to_the_ramp,
            things: |site| {
                if site.surveyed() {
                    valley::things()
                } else {
                    Vec::new()
                }
            },
        },
        Map {
            key: "lake",
            label: "Lake",
            sites: Vec::from(LAKE),
            sun: sky(128., 31.),
            temperature: LAKE_AIR,
            wind: wind(3., 0.9, 0.003),
            climate: climate([57., 14., 200.], 190.),
            water: WaterKind::HumicForest,
            paint: [0.62, 0.6, 0.52],
            colour: Color32::from_rgb(112, 169, 245),
            build: |site, seed, _| lake::world(site, seed),
            woods: |_| Some(&shore::PLAN),
            name: None,
            poles: Vec::new,
            marks: lake::marks,
            things: |_| lakeside::things(),
        },
        Map {
            key: "grounds",
            label: "Grounds",
            sites: Vec::from(GROUNDS),
            sun: sky(116., 24.),
            temperature: grounds::AIR,
            wind: wind(3., 1.2, 0.005),
            climate: climate([38., -110., 1500.], 130.),
            water: WaterKind::Muddy,
            paint: [0.093, 0.31, 0.342],
            colour: Color32::from_rgb(255, 151, 83),
            build: |site, seed, _| grounds::world(site, seed),
            woods: |_| Some(&grounds::PLAN),
            name: Some(grounds::name),
            poles: grounds::poles,
            marks: |_| Vec::new(),
            things: |_| grounds::things(),
        },
        playground::map(),
        Map {
            key: "snow",
            label: "Snowfield",
            sites: Vec::from(SNOW),
            sun: sky(106., 21.),
            temperature: snow::AIR,
            wind: wind(2.5, 1.2, 0.002),
            climate: climate([46., 8., 1800.], 20.),
            water: WaterKind::HumicForest,
            paint: [0.62, 0.17, 0.036],
            colour: Color32::from_rgb(204, 226, 240),
            build: |site, seed, _| snow::world(site, seed),
            woods: |_| Some(&firs::PLAN),
            name: Some(snow::name),
            poles: snow::poles,
            marks: |_| Vec::new(),
            things: |_| Vec::new(),
        },
        Map {
            key: "planet",
            label: "Planet",
            sites: PLACES.iter().map(|p| site(p.key, p.label, &[])).collect(),
            sun: sky(128., 34.),
            temperature: 21.,
            wind: wind(4., 2.6, 0.005),
            climate: climate([38., 14., 0.], 150.),
            water: WaterKind::ClearMountain,
            paint: [0.62, 0.6, 0.52],
            colour: Color32::from_rgb(126, 186, 160),
            // The first visit on a machine makes the planet, which takes seconds.
            build: |site, _, covering| {
                let place = Place::find(site.key).expect("a place of the planet");
                let local = planet().expect("a planet").with_covering(covering);
                Domain::new_with_pickup(place.ground(&std::sync::Arc::new(local)))
            },
            woods: |_| Some(&bay::PLAN),
            name: None,
            poles: Vec::new,
            marks: |_| Vec::new(),
            things: |_| Vec::new(),
        },
        Map {
            key: "hall",
            label: "Fixture hall",
            sites: fixtures(),
            // From behind the camera and beside it at nearly every experiment.
            sun: sky(165., 32.),
            temperature: 15.,
            wind: wind(0., 0., 0.01),
            climate: climate([48.4, 2.6, 100.], 150.),
            water: WaterKind::ClearMountain,
            paint: [0.52, 0.075, 0.03],
            colour: Color32::from_rgb(236, 226, 196),
            build: |site, _, _| {
                if let Some(show) = site.show {
                    return (show.begin)().world;
                }
                // The benches stand on the same yard as the experiments.
                let pad = |_: [f64; 2]| Column {
                    asphalt: 1.,
                    hardness: 1.,
                    joints: 0.,
                    ..Column::default()
                };
                Domain::new_with_pickup(Stand::new(pad, [[-1.5; 2], [1.5; 2]], 0.))
            },
            woods: |_| None,
            name: None,
            poles: Vec::new,
            marks: |_| Vec::new(),
            things: |_| Vec::new(),
        },
    ]
});

impl Site {
    /// Whether it lies on the measured land of Divide.
    fn surveyed(&self) -> bool {
        self.scenario == Scenario::ProvingGround
    }
    /// The crafts that stand here, with their places and headings.
    pub fn crafts(&self) -> impl Iterator<Item = (&'static Card, Location, f64)> {
        let known = self
            .berths
            .iter()
            .filter_map(|b| Some((Card::find(b.craft)?, b)));
        known.map(|(card, b)| (card, Location::new(b.at[0], 0., b.at[1]), b.heading))
    }
}
impl Map {
    pub fn scope(&self, site: &Site) -> oxel_ground::systems::params::Scope<'static> {
        oxel_ground::systems::params::Scope {
            world: self.key,
            scene: site.key,
        }
    }

    /// The way to the sun and its light on a face that looks at it, W/m², through clear air
    /// with 1.5 cm of water in it.
    pub fn sunbeam(&self) -> ([f64; 3], f64) {
        use oxel_ground::sky::light::{clear, straight};
        const ABOVE: f64 = 1361.;
        let [azimuth, high] =
            [self.sun.azimuth, self.sun.elevation].map(|v| f64::from(v).to_radians());
        let (up, level) = high.sin_cos();
        let falls = clear(ABOVE, up, 1.5, 0.1, 0.2, 1.);
        (
            [azimuth.sin() * level, up, azimuth.cos() * level],
            straight(ABOVE, up, 1.5, 0.1, 1., falls),
        )
    }

    /// Whether this craft can be here.
    pub fn takes(&self, card: &Card) -> bool {
        card.only.is_none_or(|key| key == self.key)
    }
    /// The land with the pickup in the middle of it, before the berths are filled.
    pub fn world(&self, site: &Site, seed: u32) -> Domain {
        self.world_with(site, seed, oxel_space::terrain::places::covering())
    }
    pub fn world_with(
        &self,
        site: &Site,
        seed: u32,
        covering: oxel_space::terrain::tuning::Covering,
    ) -> Domain {
        (self.build)(site, seed, covering)
    }
    /// Where a site lies on the generated planet, if it does.
    pub fn place(&self, site: &Site) -> Option<&'static Place> {
        Place::find(site.key).filter(|_| self.key == "planet")
    }
    /// The site with this key, or the first one without a key.
    pub fn site(&'static self, key: Option<&str>) -> Result<&'static Site> {
        let Some(key) = key else {
            return Ok(&self.sites[0]);
        };
        if let Some(site) = self.sites.iter().find(|s| s.key == key) {
            return Ok(site);
        }
        let known: Vec<_> = self.sites.iter().map(|s| s.key).collect();
        bail!(
            "{} has no site {key:?}. Choose one of {}",
            self.label,
            known.join(", ")
        )
    }
}
impl Site {
    /// The one before or after it in the hall, and around again at its ends.
    pub fn beside(&self, map: &'static Map, step: isize) -> &'static Site {
        let here = map.sites.iter().position(|s| s == self).unwrap_or(0) as isize;
        &map.sites[(here + step).rem_euclid(map.sites.len() as isize) as usize]
    }
}
/// The map with this key.
pub fn find(key: &str) -> Result<&'static Map> {
    if let Some(map) = MAPS.iter().find(|m| m.key == key) {
        return Ok(map);
    }
    let known: Vec<_> = MAPS.iter().map(|m| m.key).collect();
    bail!("Unknown map {key:?}. Choose one of {}", known.join(", "))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Whoever looks into the sun sees only outlines. A camera looks along `(sin, cos)` of its
    /// yaw, and the azimuth of the sun counts the same way.
    #[test]
    fn hardly_an_experiment_stands_against_the_sun() {
        let hall = find("hall").unwrap();
        let sun = f64::from(hall.sun.azimuth).to_radians();
        let against: Vec<_> = (hall.sites.iter().filter_map(|site| site.show))
            .filter(|show| {
                let look = (show.begin)().play.seen.view.yaw - sun;
                look.cos() > 0.5
            })
            .map(|show| show.title)
            .collect();
        assert!(against.len() <= 2, "{against:?}");
    }
    #[test]
    fn keys_are_unique_and_lead_back_to_their_entry() {
        for (i, map) in MAPS.iter().enumerate() {
            assert!(std::ptr::eq(find(map.key).unwrap(), &MAPS[i]));
            for site in &map.sites {
                assert_eq!(
                    site.crafts().count(),
                    site.berths.len(),
                    "{} {}",
                    map.key,
                    site.key
                );
                assert!(
                    std::ptr::eq(map.site(Some(site.key)).unwrap(), site),
                    "{} {}",
                    map.key,
                    site.key
                );
            }
        }
        assert!(find("nowhere").is_err() && MAPS[0].site(Some("slip")).is_err());
    }
}
