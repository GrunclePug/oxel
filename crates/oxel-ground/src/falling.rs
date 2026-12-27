//! What falls on a world, what keeps it off the ground, and the snow that stays on
//! the pickup.
use crate::{Location, TruckPose};
use oxel_sky::lately::{Lately, Seen, Tracks};
use oxel_soil::throw_of_dice;
use oxel_systems::math::rotate;
use oxel_vehicle::rigid::ROOFS;

/// What falls on a world, whoever set its weather.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Falling {
    /// Rain, and the water of snow, kg/(m2 s). 1/3600 is a millimetre an hour.
    pub rain: f64,
    pub snow: f64,
    /// Velocity along X and Z of the air that carries it near the ground, without
    /// gusts, m/s.
    pub wind: [f64; 2],
    /// Height of the clouds that it comes from, m above `y = 0`.
    pub from: f64,
    /// What keeps it off, where there is something.
    pub roofs: [Option<Roof>; 2],
}
impl Falling {
    /// How fast most of it falls, m/s: drops of 1.5 mm, and flakes.
    const FALLS: [f64; 2] = [6., 1.];

    /// Whether a roof keeps it off a place. It comes with the wind, but no flatter
    /// than at 45 degrees: air goes around what stands in it and swirls behind.
    /// `falls.wgsl` asks the same for each drop.
    pub fn misses(&self, at: Location) -> bool {
        let speed = Self::FALLS[usize::from(self.snow > self.rain)];
        let [x, z] = self
            .wind
            .map(|v| -v / speed.max(self.wind[0].hypot(self.wind[1])));
        self.roofs
            .iter()
            .flatten()
            .any(|roof| roof.meets(at, [x, 1., z]))
    }
}

/// A box that lets no rain and no snow through.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Roof {
    /// Its middle, the turn of its axes, and half of its sides, m.
    pub at: Location,
    pub turn: [f64; 4],
    pub half: [f64; 3],
}
impl Roof {
    /// Those of a pickup.
    pub(crate) fn pickup(at: Location, turn: [f64; 4]) -> [Option<Self>; 2] {
        ROOFS.map(|[low, high]| {
            let middle = std::array::from_fn(|k| 0.5 * (low[k] + high[k]));
            let half = std::array::from_fn(|k| 0.5 * (high[k] - low[k]));
            Some(Self {
                at: at.translated(rotate(turn, middle)),
                turn,
                half,
            })
        })
    }
    /// Whether a line from a place on along `way` meets it.
    fn meets(&self, from: Location, way: [f64; 3]) -> bool {
        let [x, y, z, w] = self.turn;
        let back = |v| rotate([-x, -y, -z, w], v);
        let (p, v) = (back(from.relative_to(self.at)), back(way));
        let mut span = [0., f64::INFINITY];
        for k in 0..3 {
            // An axis across the way counts as a very long one along it.
            let v = if v[k].abs() < 1e-9 { 1e-9 } else { v[k] };
            let [a, b] = [-self.half[k], self.half[k]].map(|side| (side - p[k]) / v);
            span = [span[0].max(a.min(b)), span[1].min(a.max(b))];
        }
        span[0] <= span[1]
    }
}
impl TruckPose {
    /// What it keeps rain and snow off, see [`Falling::roofs`].
    pub fn roofs(&self) -> [Option<Roof>; 2] {
        Roof::pickup(self.position, self.orientation)
    }
}

/// What rain does to the top of all land.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Damp {
    /// Water in the top centimetre under weather that somebody makes by hand, 0 to 1.
    /// Under a sky its stations count that.
    pub holds: f64,
    /// Share that drops have hit and that is not dry again.
    pub spots: f64,
}
impl Damp {
    /// What the centimetre holds, kg/m2, as at the stations.
    const HOLDS: f64 = 3.;
    /// Whether so much of a cell is wet that its grains stick together. The first does so
    /// when a tenth of the land is wet and the last one when half of it is, by assumption:
    /// grains fly by hop after hop, and one hop onto a wet place ends that.
    pub fn sticks(&self, [x, z]: [i128; 2]) -> bool {
        self.spots > 0.3 + 0.2 * throw_of_dice(x as u32, z as u32)
    }
    /// What a mild day takes out of it, kg/(m2 s): 0.3 mm in an hour.
    const DRIES: f64 = 0.3 / 3600.;
    /// Drops flatten to four times their width where they hit. So a millimetre of rain,
    /// in the sizes of Marshall and Palmer at 5 to 20 mm/h, covers 20 times the land.
    const COVERS: f64 = 20.;
    /// A spot holds the twentieth of a millimetre that made it.
    const FILM: f64 = 1. / Self::COVERS;
    pub fn go_on(&mut self, rain: f64, celsius: f64, by_hand: bool, dt: f64) {
        let dries = if celsius > 0. { Self::DRIES } else { 0. };
        self.holds = if by_hand {
            (self.holds + (rain - dries) * dt / Self::HOLDS).clamp(0., 1.)
        } else {
            0.
        };
        // Exact for a step of any length: land gets hit and dries at the same time.
        let (hits, goes) = (Self::COVERS * rain, dries / Self::FILM);
        let ends = if hits > 0. { hits / (hits + goes) } else { 0. };
        self.spots = ends + (self.spots - ends) * (-(hits + goes) * dt).exp();
    }
}

/// Snow on whatever is open to the sky at the pickup.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct Laden {
    snow: Seen,
    /// What the stations said when it was last seen, and by which clock.
    then: Option<(f64, Tracks)>,
}
impl Laden {
    /// Air that is faster than this past it carries loose snow away, m/s. Li and
    /// Pomeroy 1997 found 7.7 on average for the onset over dry snow, from 4 to 11.
    const HOLDS: f64 = 7.7;
    /// kg/m2 that a day at one degree above freezing melts (Hock 2003).
    const MELTS: f64 = 4.5;

    /// kg/m2 of ice on a level top.
    pub fn ice(&self) -> f64 {
        self.snow.snow
    }
    /// So many seconds pass at a height, under a sky or with so much snowfall,
    /// kg/(m2 s), and so many degrees. `air` is its speed past the pickup.
    pub fn go_on(
        &mut self,
        sky: Option<&Lately>,
        height: f64,
        [snowfall, celsius]: [f64; 2],
        air: f64,
        dt: f64,
    ) {
        self.snow = Seen {
            firm: 1.,
            ..self.snow
        };
        // Until its stations speak, a sky is as good as none.
        if let Some(lately) = sky.filter(|l| !l.said.is_empty()) {
            if self.then.is_none_or(|(clock, _)| clock != lately.clock) {
                let now = lately.tracks_at([0.; 2], height);
                if let Some((_, then)) = self.then.filter(|(clock, _)| *clock < lately.clock) {
                    self.snow = then.bring(&now, self.snow);
                }
                self.then = Some((lately.clock, now));
            }
        } else {
            self.then = None;
            self.snow.snow += snowfall * dt;
            self.snow.snow -= (celsius.max(0.) * Self::MELTS / 86_400. * dt).min(self.snow.snow);
        }
        // A brisk drive bares it in seconds, a walking pace never.
        let gust = (air / Self::HOLDS).powi(3) - 1.;
        self.snow.snow *= (-gust.max(0.) * dt / 60.).exp();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Column, Domain};
    use oxel_sky::{Planet, Site, Sky, Spell};

    #[test]
    fn a_roof_keeps_off_what_comes_with_the_wind() {
        let half = [1., 0.1, 1.];
        let roof = Roof {
            at: Location::new(0., 2., 0.),
            turn: [0., 0., 0., 1.],
            half,
        };
        let still = Falling {
            rain: 1e-3,
            roofs: [Some(roof), None],
            ..Falling::default()
        };
        let windy = Falling {
            wind: [6., 0.],
            ..still
        };
        for (falling, x, dry) in [
            (still, 0., true),
            (still, 1.2, false),
            (windy, 1.8, true),
            (windy, -0.5, false),
            (windy, 3.2, false),
        ] {
            assert_eq!(
                falling.misses(Location::new(x, 0., 0.3)),
                dry,
                "{x} m in {:?} m/s",
                falling.wind
            );
        }
        // On its own top and above it all is open.
        assert!(!still.misses(Location::new(0., 2.11, 0.)));
        // However hard it blows, no drop comes flatter than 45 degrees.
        let storm = Falling {
            wind: [40., 0.],
            ..still
        };
        assert!(
            storm.misses(Location::new(1.9, 0., 0.)) && !storm.misses(Location::new(3.2, 0., 0.))
        );
    }

    /// Rain by hand left the ground light and dry. A minute of a storm darkens it.
    #[test]
    fn rain_by_hand_wets_the_land() {
        let mut world = Domain::new_empty(|_: [f64; 2]| Column {
            soil: [0.3, 0., 0., 0.],
            ..Column::default()
        });
        assert_eq!(world.lately().damp, 0.);
        world.set_weather(0.06 / 3600., 12., false);
        (0..3600).for_each(|_| world.step_empty(1. / 60., Location::ZERO));
        let wet = world.lately().damp;
        assert!((0.25..0.4).contains(&wet), "{wet}");
        world.set_weather(0., 12., false);
        (0..600).for_each(|_| world.step_empty(1. / 60., Location::ZERO));
        assert!(world.lately().damp < wet);
    }

    /// Rain fell on dry ground and on dry paint. The first drops show at once, and dry
    /// again within the hour, however long the steps are.
    #[test]
    fn drops_leave_spots_that_meet_and_dry() {
        let after = |mm_h: f64, seconds: f64, steps: u32, damp: Damp| {
            let mut damp = damp;
            let dt = seconds / f64::from(steps);
            (0..steps).for_each(|_| damp.go_on(mm_h / 3600., 15., true, dt));
            damp
        };
        let shower = |seconds| after(20., seconds, 60, Damp::default());
        assert!(shower(1.).spots > 0.05 && shower(1.).holds < 0.01);
        assert!(
            (0.5..0.8).contains(&shower(10.).spots),
            "{}",
            shower(10.).spots
        );
        assert!(shower(60.).spots > 0.95);
        for steps in [1, 7, 4000] {
            let spots = after(20., 10., steps, Damp::default()).spots;
            assert!(
                (spots - shower(10.).spots).abs() < 1e-9,
                "{steps} steps: {spots}"
            );
        }
        let dries = after(0., 3600., 1, shower(60.));
        assert!(dries.spots < 0.01, "{}", dries.spots);
    }

    /// The pickup stood bare in the snow, and the ground under it was as white as
    /// all around.
    #[test]
    fn snow_lies_on_the_parked_pickup_and_not_under_it() {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column {
            soil: [0.3, 0., 0., 0.],
            ..Column::default()
        });
        let snows = Spell {
            cloud: 1.,
            rain: 6. / 3600.,
            showers: 0.,
            wind: [2., 0.],
            ..Spell::fair(0., -7.)
        };
        world.set_sky(
            Sky::new(Planet::earth(), Site::default(), 15.4 * 86_400., snows),
            60.,
        );
        let run = |world: &mut Domain, seconds: f64| {
            (0..(60. * seconds) as usize).for_each(|_| world.step(1. / 60., Default::default()))
        };
        run(&mut world, 60.);
        let at = world.pose().position;
        let [under, beside] =
            [[0., 0., 0.], [5., 0., 0.]].map(|by| world.sample(at.translated(by)));
        println!(
            "{} and {} m of water, {} kg/m2 on it",
            under.snow_swe,
            beside.snow_swe,
            world.laden()
        );
        assert!(beside.snow_swe > 0.004 && under.snow_swe < 0.2 * beside.snow_swe);
        assert!((1000. * beside.snow_swe / world.laden() - 1.).abs() < 0.35);
        // Nothing comes there in a picture either, and nothing is lost.
        assert!(under.weather < 0. && beside.weather > 0.);
        let given = world.inventory().water_equivalent_m3();
        assert!(given.abs() < 1e-8, "{given} m3 appeared");
    }

    #[test]
    fn a_sky_that_says_nothing_yet_leaves_the_pickup_as_it_is() {
        let mut laden = Laden::default();
        laden.go_on(None, 0., [1e-3, -5.], 0., 100.);
        let lay = laden.ice();
        laden.go_on(Some(&Lately::default()), 0., [0., -5.], 0., 100.);
        assert!(lay > 0.05 && laden.ice() == lay);
    }
}
