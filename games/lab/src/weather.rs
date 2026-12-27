//! Weather that passes over a map, instead of that by hand: what the player asks
//! of it, the sky that a thread makes ready meanwhile, and its light for the
//! picture.
use crate::maps::Climate;
use oxel_ground::{
    Domain, Location,
    burn::blast::Blast,
    sky::{
        Outlook, Passing, Sky,
        billows::{Blow, Cargo, Habit},
        outlook::Clouds,
        passing,
    },
    systems::{Time, params, params::unit},
};
use oxel_ground_render::{CloudLook, Day, Skylight};
use std::thread::JoinHandle;

const DAY: f64 = 86_400.;
pub const YEAR: f64 = 365.25;
/// Seconds of the planet in one of the game, to pick from.
pub const PACES: [(f64, &str); 3] = [(1., "Real"), (60., "60 ×"), (1000., "1000 ×")];

/// What the player asks for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Passes {
    /// Days since New Year, and hours of the day by the sun.
    pub day: f64,
    pub hour: f64,
    pub pace: f64,
    /// Goes up with each other day or hour.
    pub turn: u32,
}
/// The weather as the instruments show it.
#[derive(Clone, Copy, Debug)]
pub struct Outside {
    /// See [`Passes`].
    pub turn: u32,
    pub day: f64,
    pub hour: f64,
    pub celsius: f64,
    /// m/s, and mm/h of rain and of melted snow.
    pub wind: f64,
    pub rain: f64,
    pub snow: f64,
    pub cloud: f64,
}

impl std::fmt::Display for Outside {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (what, falls) = if self.snow > self.rain {
            ("snow", self.snow)
        } else {
            ("rain", self.rain)
        };
        let sky = match self.cloud {
            _ if falls >= 0.05 => format!("{what} {falls:.1} mm/h"),
            ..0.25 => "clear".into(),
            ..0.75 => "clouds".into(),
            _ => "overcast".into(),
        };
        // Rounded first, since nobody reads a minus zero.
        write!(
            f,
            "{} °C, {sky}, wind {:.0} m/s",
            self.celsius.round() as i32,
            self.wind
        )
    }
}

params! {
    /// The clouds, whoever set the weather.
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Tuning {
        /// Share of the sky that they cover on a dry day by hand.
        pub cover: f64 = 0.25, "cover by hand" [0.0..=0.95, unit::PERCENT, 0.05];
        /// Share of the rain by hand that comes in showers, out of single clouds with sun
        /// and a rainbow between them.
        pub showers: f64 = 0., "showers by hand" [0.0..=1., unit::PERCENT, 0.05];
        /// Of the weather by hand, over the lowest land.
        pub base: f64 = 1000., "base by hand" [200.0..=4e3, "m", 50.];
        /// How they grow.
        pub habit: Habit = Habit::default(), "growth";
        /// How they are drawn.
        pub look: CloudLook = CloudLook::default(), "look";
    }
}

/// How much of the land around somebody is white. It looks at one place in each tick.
#[derive(Default)]
pub struct Whites {
    places: Vec<f64>,
    next: usize,
    /// What it tells, for where, and when it looked, s.
    now: f64,
    at: Location,
    since: f64,
}
impl Whites {
    const PLACES: usize = 48;
    /// Half of the places lie within half of this, m. The light that clouds send down
    /// again is from as far away as they are high.
    const REACH: f64 = 600.;
    /// Seconds in which it follows.
    const FOLLOWS: f64 = 2.;

    pub fn look(&mut self, world: &Domain, at: Location) -> f64 {
        let time = world.graph().now().seconds();
        let white = |k: usize| {
            const GOLDEN: f64 = 2.399_963_229_728_653;
            let far = Self::REACH * (k as f64 + 0.5) / Self::PLACES as f64;
            let (z, x) = (GOLDEN * k as f64).sin_cos();
            world.white(at.translated([far * x, 0., far * z]))
        };
        let mean = |places: &[f64]| places.iter().sum::<f64>() / Self::PLACES as f64;
        let [x, _, z] = at.relative_to(self.at);
        if self.places.is_empty() || x.hypot(z) > Self::REACH {
            self.places = (0..Self::PLACES).map(white).collect();
            self.now = mean(&self.places);
        } else {
            self.places[self.next] = white(self.next);
            self.next = (self.next + 1) % Self::PLACES;
            let part = (time - self.since) / Self::FOLLOWS;
            self.now += (mean(&self.places) - self.now) * part.clamp(0., 1.);
        }
        (self.at, self.since) = (at, time);
        self.now
    }
}

/// The sky of a tick, for the frames.
#[derive(Clone)]
pub struct Seen {
    pub sky: Outlook,
    now: Time,
    pace: f64,
    turn: u32,
}
impl Seen {
    /// `lag` seconds before that tick.
    fn at(&self, lag: f64) -> Time {
        self.now.after(-lag)
    }
    /// The clock of the planet, s, and which of the skies that the player asked for this is.
    pub fn clock(&self) -> (f64, u32) {
        (self.sky.at(self.now).clock, self.turn)
    }
    pub fn outside(&self) -> Outside {
        let now = self.sky.at(self.now);
        let days = now.clock / DAY + self.sky.site().longitude / 360.;
        Outside {
            turn: self.turn,
            day: days.floor().rem_euclid(YEAR),
            hour: 24. * days.rem_euclid(1.),
            celsius: now.t[0] - 273.15,
            wind: now.wind.speed,
            rain: 3600. * now.rain,
            snow: 3600. * now.snow,
            cloud: now.cloud,
        }
    }
    /// Its light for somebody at a place, in land of which so much is white.
    pub fn light(
        &self,
        (eye, snow): (Location, f64),
        lag: f64,
        tuned: &Tuning,
        clouds: bool,
    ) -> Skylight {
        let t = self.at(lag);
        let now = self.sky.at(t);
        let day = Day {
            veil: now.veil,
            sun: self.sky.site().axes(now.light.sun),
        };
        Skylight {
            day: Some(day),
            clouds: if clouds {
                self.sky.clouds(t)
            } else {
                Clouds::default()
            },
            pace: self.pace,
            blows: Vec::new(),
            changes: None,
            habit: tuned.habit,
            look: tuned.look,
            snow,
            shroud: None,
            eye,
            time: t.seconds(),
        }
    }
}
/// A local exchange in map axes, before the cloud clock is aligned.
/// Force is on air, in N. Heat is sensible power in W.
#[derive(Clone, Copy, Debug)]
pub struct Source {
    pub at: Location,
    pub radius: f64,
    pub force: [f64; 3],
    pub heat: f64,
    pub vapour: f64,
    pub cargo: Cargo,
}
impl Source {
    pub fn fire(at: Location, radius: f64, heat: f64, smoke: f64) -> Self {
        Self {
            at,
            radius,
            force: [0.; 3],
            heat,
            vapour: 0.,
            cargo: Cargo::Smoke(smoke),
        }
    }
    pub fn dust(at: Location, radius: f64, push: f64, kg: f64) -> Self {
        Self {
            at,
            radius,
            force: [0., push, 0.],
            heat: 0.,
            vapour: 0.,
            cargo: Cargo::Dust(kg),
        }
    }
    pub fn chart(&self, clouds: &Clouds) -> (Blow, Cargo) {
        (
            clouds.blow(self.at, self.force, self.radius, [self.heat, self.vapour]),
            self.cargo,
        )
    }
}
/// What the exhaust of an engine does to the air that the clouds are in. A third of it is
/// vapour, about as much as burnt kerosene makes.
pub fn exhaust(blast: &Blast) -> Source {
    const VAPOUR: f64 = 0.33;
    const AIR: f64 = 280.;
    let Blast { from, way, plume } = blast;
    let warmth = plume.gamma / (plume.gamma - 1.).max(0.1) * plume.r;
    let heat = plume.flow * warmth * (plume.t0 - AIR).max(0.);
    let force = way.map(|w| w * plume.force);
    // By here it has the pressure of the air. A jet gets wider by 0.15 m each metre.
    let far = 20. * plume.exit;
    let at = from.translated(way.map(|w| w * far));
    let wide = plume.exit + 0.15 * far;
    Source {
        at,
        force,
        radius: wide,
        heat,
        vapour: VAPOUR * plume.flow,
        cargo: Cargo::Exhaust,
    }
}
/// Wind chart for both the first restored sample and subsequent jet positions.
pub fn local(world: &Domain, climate: &Climate, tuned: &Tuning) -> Clouds {
    let clouds = world.clouds();
    if world.outlook().is_some() {
        clouds
    } else {
        by_hand(Some(clouds), climate, tuned, (Location::default(), 0.), 0.).clouds
    }
}

/// The clouds of weather that somebody set by hand, under the sun of the map, which lies
/// in such a `climate`.
pub fn by_hand(
    clouds: Option<Clouds>,
    climate: &Climate,
    tuned: &Tuning,
    (eye, snow): (Location, f64),
    time: f64,
) -> Skylight {
    let clouds = clouds.map(|mut clouds| {
        clouds.base = tuned.base;
        clouds.showers = tuned.showers;
        // It takes some clouds to rain.
        let cover = tuned.cover.max(0.4);
        clouds.cover = if clouds.cover < 1. {
            tuned.cover
        } else {
            1. + (cover - 1.) * tuned.showers
        };
        clouds.over_land_at(&climate.site())
    });
    Skylight {
        day: None,
        clouds: clouds.unwrap_or_default(),
        pace: 1.,
        blows: Vec::new(),
        changes: None,
        habit: tuned.habit,
        look: tuned.look,
        snow,
        shroud: None,
        eye,
        time,
    }
}
/// The sky over the world of a [`Field`](crate::field::Field).
#[derive(Default)]
pub struct Overhead {
    /// A restored trail is waiting for the first weather selection.
    pub restoring: bool,
    /// What is there or on its way.
    asked: Option<Passes>,
    making: Option<JoinHandle<(Sky, Passing)>>,
    /// What is there.
    stands: Option<Passes>,
}
impl Overhead {
    pub fn turn(&self) -> Option<u32> {
        self.stands.map(|p| p.turn)
    }
    /// Brings the sky over a world in line with what the player wants. It takes half
    /// a second and more until another day is there, on a thread, or here if this
    /// should `wait`.
    pub fn obey(
        &mut self,
        world: &mut Domain,
        climate: &Climate,
        wants: Option<Passes>,
        wait: bool,
    ) {
        let Some(wants) = wants else {
            if self.asked.is_some() {
                // A sky that is still on its way ends on its own.
                *self = Self::default();
                world.take_sky();
            }
            return;
        };
        if self.making.is_none() && self.asked.is_none_or(|a| a.turn != wants.turn) {
            let site = climate.site();
            let clock = (wants.day + wants.hour / 24. - site.longitude / 360.) * DAY;
            self.asked = Some(wants);
            self.making = Some(std::thread::spawn(move || passing::over(site, clock)));
        }
        if let Some(made) = self.making.take_if(|m| wait || m.is_finished()) {
            let (sky, passing) = made.join().expect("weather over the Earth");
            world.set_sky(sky, wants.pace);
            world.pass(passing);
            self.stands = self.asked.map(|a| Passes {
                pace: wants.pace,
                ..a
            });
        }
        if let Some(stands) = &mut self.stands
            && stands.pace != wants.pace
        {
            stands.pace = wants.pace;
            world.set_pace(wants.pace);
        }
    }
    pub fn see(&self, world: &Domain) -> Option<Seen> {
        let Passes { pace, turn, .. } = self.stands?;
        Some(Seen {
            sky: world.outlook()?,
            now: world.graph().now(),
            pace,
            turn,
        })
    }
}

/// A day of the year in words.
pub fn date(day: f64) -> String {
    const MONTHS: [(&str, u32); 12] = [
        ("Jan", 31),
        ("Feb", 28),
        ("Mar", 31),
        ("Apr", 30),
        ("May", 31),
        ("Jun", 30),
        ("Jul", 31),
        ("Aug", 31),
        ("Sep", 30),
        ("Oct", 31),
        ("Nov", 30),
        ("Dec", 31),
    ];
    let mut day = day.clamp(0., 364.) as u32;
    for (name, days) in MONTHS {
        if day < days {
            return format!("{} {name}", day + 1);
        }
        day -= days;
    }
    unreachable!("a year has 365 days")
}
/// Hours and minutes.
pub fn clock(hour: f64) -> String {
    let minutes = (hour.clamp(0., 24.) * 60.) as u32;
    format!("{:02}:{:02}", minutes / 60, minutes % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_weather_has_words() {
        let mild = Outside {
            turn: 0,
            day: 0.,
            hour: 0.,
            celsius: -0.3,
            wind: 4.4,
            rain: 0.,
            snow: 0.,
            cloud: 0.1,
        };
        assert_eq!(mild.to_string(), "0 °C, clear, wind 4 m/s");
        let snowy = Outside {
            celsius: -8.2,
            snow: 0.42,
            cloud: 1.,
            ..mild
        };
        assert_eq!(snowy.to_string(), "-8 °C, snow 0.4 mm/h, wind 4 m/s");
    }
    #[test]
    fn days_and_hours_have_names() {
        assert_eq!(
            [0., 30.9, 31., 58., 59., 364., 365.2].map(date),
            [
                "1 Jan", "31 Jan", "1 Feb", "28 Feb", "1 Mar", "31 Dec", "31 Dec"
            ]
        );
        assert_eq!([0., 6.5, 23.999].map(clock), ["00:00", "06:30", "23:59"]);
    }
}

#[cfg(test)]
mod plume_tests {
    use super::*;
    use oxel_ground::{burn::plume::Plume, sky::billows::bricks::Changes};

    #[test]
    fn a_high_jet_and_a_chimney_share_one_wind_chart() {
        let mut clouds = Clouds::default();
        clouds.pattern.drift([9., 4.], 1.);
        let chimney = Source::fire(Location::new(100., 25., 0.), 3., 2e6, 0.05);
        let jet = exhaust(&Blast {
            from: Location::new(100., 6520., 0.),
            way: [0., -1., 0.],
            plume: Plume {
                force: 5e4,
                flow: 20.,
                t0: 3000.,
                r: 350.,
                gamma: 1.3,
                exit: 1.,
                ..Plume::default()
            },
        });
        let mut air = Changes::new(0.);
        let inputs = [jet, chimney].into_iter().map(|s| s.chart(&clouds));
        air.stir(&clouds, &Habit::default(), 0.05, inputs);
        let mut jets = air.wakes.puffs().filter(|p| p.cargo == Cargo::Exhaust);
        assert!(jets.any(|p| p.at[2] > 6000. && p.dries[0] > 0.));
        assert!(air.wakes.puffs().any(|p| p.at[2] < 100. && p.haze() > 0.));
    }
}
