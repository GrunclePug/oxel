//! Places on the planet of [`SEED`] that are worth a visit. They were found
//! there and not built, so whoever leaves one drives on into the same world.
use crate::terrain::land::Land;
use crate::terrain::sphere::RADIUS;
use crate::terrain::store::{Progress, Step};
use crate::terrain::tuning::Covering;
use glam::DVec3;
use oxel_ground::Location;
use crate::{Chart, ChartGround, Globe, Relief, Shape, direction};
use std::io;
use std::sync::{Arc, LazyLock, Mutex, Once, OnceLock, PoisonError};
use std::thread::available_parallelism;

/// The planet on which the places lie. Its coasts move whenever the laws of
/// the globe change, and then the places have to be looked up again.
pub const SEED: u64 = 7;

/// The ball that the planet is.
pub const SHAPE: Shape = Shape {
    radius: RADIUS,
    flat: 0.,
};

pub struct Place {
    pub key: &'static str,
    pub label: &'static str,
    /// Degrees north and east.
    pub at: [f64; 2],
    /// Where a car that starts there looks, in degrees from north over east.
    pub heading: f64,
    /// Why somebody should go there.
    pub why: &'static str,
}

pub const PLACES: [Place; 1] = [Place {
    key: "bay",
    label: "River bay",
    at: [27.462115, 140.40567],
    heading: 12.,
    why: "A river of 60 m³/s leaves its valley between green mountains and runs over a beach into a deep bay.",
}];

static MAKING: Progress = Progress::new();

/// What [`planet`] is doing now, and the share of its work that is done, from 0
/// to 1. For whoever shows it while others wait.
pub fn making() -> (Step, f32) {
    MAKING.now()
}

/// The planet of all places, made or read once in a program. The first time on
/// a machine takes seconds, see [`Land::open`]. Who asks meanwhile waits.
pub fn planet() -> io::Result<Arc<Land>> {
    static MAKER: Mutex<()> = Mutex::new(());
    if let Some(land) = kept() {
        return Ok(land);
    }
    let _alone = MAKER.lock().unwrap_or_else(PoisonError::into_inner);
    match MADE.get() {
        Some(land) => Ok(land.clone()),
        None => Land::open_and_tell(SEED, &MAKING).map(found),
    }
}
/// One of so many threads of the machine makes the planet beside a game. On 32
/// threads a quarter takes 9.4 s instead of 6.1 s, and hardly a tick comes late.
/// With half of them 6 to 8 of 100 ticks come too late for their frame.
const BESIDE: usize = 4;

/// The same as [`planet`] while somebody plays who does not wait for it.
pub fn planet_beside() -> io::Result<Arc<Land>> {
    beside(planet)
}
/// Runs on a few threads of its own, or on those of everybody where the system
/// gives no more.
fn beside<R: Send>(work: impl FnOnce() -> R + Send) -> R {
    let few = available_parallelism().map_or(1, |all| all.get().div_ceil(BESIDE));
    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(few)
        .thread_name(|i| format!("planet-{i}"));
    match pool.build() {
        Ok(pool) => pool.install(work),
        Err(_) => work(),
    }
}
/// The planet, if this program has it or this machine keeps it. That takes a moment and
/// never makes one, so whoever has to go on can ask for it.
pub fn kept() -> Option<Arc<Land>> {
    static READ: Once = Once::new();
    READ.call_once(|| {
        if let Some(land) = Land::kept(SEED) {
            found(land);
        }
    });
    MADE.get().cloned()
}
fn found(land: Land) -> Arc<Land> {
    let covering = COVERING.lock().unwrap_or_else(PoisonError::into_inner);
    land.cover(*covering);
    MADE.get_or_init(|| Arc::new(land)).clone()
}
/// Once it is there, for whoever does not want to wait for it.
static MADE: OnceLock<Arc<Land>> = OnceLock::new();
static COVERING: LazyLock<Mutex<Covering>> = LazyLock::new(Mutex::default);
/// Lets something else cover the planet of all places, also when it is not made yet. This
/// never waits for it.
pub fn cover(rule: Covering) {
    let mut covering = COVERING.lock().unwrap_or_else(PoisonError::into_inner);
    *covering = rule;
    if let Some(land) = MADE.get() {
        land.cover(rule);
    }
}
/// What covers it now, or will once it is made.
pub fn covering() -> Covering {
    *COVERING.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Place {
    pub fn find(key: &str) -> Option<&'static Self> {
        PLACES.iter().find(|p| p.key == key)
    }
    pub fn up(&self) -> DVec3 {
        direction(self.at[0], self.at[1])
    }
    /// Whether a car can begin here: no water and no slope above 5 degrees
    /// within 6 m.
    pub fn is_dry_and_level(&self, land: &Land) -> bool {
        let up = self.up();
        let [east, north] = [
            DVec3::Z.cross(up).normalize(),
            up.cross(DVec3::Z.cross(up).normalize()),
        ];
        let here = land.column(up).height;
        (0..8).all(|k| {
            let (s, c) = (f64::from(k) * std::f64::consts::FRAC_PI_4).sin_cos();
            let there = land.column((up + (east * s + north * c) * (6. / RADIUS)).normalize());
            there.water_level.is_none_or(|l| l < there.height) && (there.height - here).abs() < 0.5
        })
    }
    /// The planet as ground for a [`Domain`](oxel_ground::Domain). The place is its
    /// origin and +Z points along the heading. What lies near is made at once.
    pub fn ground(&self, land: &Arc<Land>) -> ChartGround {
        land.prepare(self.up(), 1500.);
        ChartGround::of(land.clone(), self.chart(), Location::new(0., 0., 0.))
    }
    /// The flat map around it, as [`Self::ground`] has it.
    pub fn chart(&self) -> Chart {
        let mut charts = Globe::new(0, SHAPE);
        // +Z looks south where X looks east.
        let id = charts.lay(self.up(), (self.heading - 180.).to_radians(), 2e4);
        charts.chart(id)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// It took all threads, and the ticks of a boat came late until it was made.
    #[test]
    fn a_game_keeps_most_threads_while_the_planet_is_made() {
        let all = available_parallelism().unwrap().get();
        let few = beside(rayon::current_num_threads);
        assert!(BESIDE * (few - 1) < all, "{few} of {all} threads");
    }

    #[test]
    fn a_car_looks_along_the_heading() {
        for place in &PLACES {
            assert_eq!(Place::find(place.key).unwrap().key, place.key);
            let (chart, up) = (place.chart(), place.up());
            let way = chart.up(Location::new(0., 0., 1000.).on(chart.id)) - up;
            let east = DVec3::Z.cross(up).normalize();
            let bearing = way.dot(east).atan2(way.dot(up.cross(east))).to_degrees();
            assert!(
                (bearing - place.heading).abs() < 0.1,
                "{} looks to {bearing}",
                place.key
            );
            assert!((way.length() * RADIUS - 1000.).abs() < 0.1);
        }
    }
}
