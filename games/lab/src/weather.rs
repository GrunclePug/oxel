//! Weather that passes over a map, instead of that by hand: what the player asks
//! of it, the sky that a thread makes ready meanwhile, and its light for the
//! picture.
use crate::maps::Climate;
use oxel_ground::{
    Domain, Location,
    sky::{Outlook, Passing, Sky, outlook::Clouds, passing, pattern::OCTAVES},
    systems::Time,
};
use oxel_ground_render::{Day, Skylight};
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
impl Passes {
    /// Noon in the season of a map.
    pub fn over(climate: &Climate) -> Self {
        Self {
            day: climate.day,
            hour: 12.,
            pace: PACES[0].0,
            turn: 0,
        }
    }
    pub fn turn_to(&mut self, day: f64, hour: f64) {
        (self.day, self.hour) = (day, hour);
        self.turn += 1;
    }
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
    /// Its light for somebody at a place.
    pub fn light(&self, eye: Location, lag: f64) -> Skylight {
        let t = self.at(lag);
        let now = self.sky.at(t);
        let day = Day {
            veil: now.veil,
            sun: self.sky.site().axes(now.light.sun),
        };
        Skylight {
            day: Some(day),
            clouds: self.sky.clouds(t),
            waves: waves(self.pace),
            eye,
            time: t.seconds(),
        }
    }
}
/// The clouds of weather that somebody set by hand, under the sun of the map.
pub fn by_hand(clouds: Clouds, eye: Location, time: f64) -> Skylight {
    Skylight {
        day: None,
        clouds,
        waves: waves(1.),
        eye,
        time,
    }
}
/// Clouds drift by at some 10 m/s. Those that would be gone within three seconds of the
/// game count as their mean, or the light would flicker.
fn waves(pace: f64) -> usize {
    let large = 64e3 / (3. * 10. * pace.max(1.));
    (1. + large.log2()).clamp(1., (OCTAVES - 1) as f64) as usize
}

/// The sky over the world of a [`Field`](crate::field::Field).
#[derive(Default)]
pub struct Overhead {
    /// What is there or on its way.
    asked: Option<Passes>,
    making: Option<JoinHandle<(Sky, Passing)>>,
    /// What is there.
    stands: Option<Passes>,
}
impl Overhead {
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
    fn small_clouds_do_not_rush_by() {
        assert_eq!([1., 60., 1000.].map(waves), [8, 6, 2]);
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
