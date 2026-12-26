//! A ship among planets, from the stand to another ground and back: one state,
//! one clock, no loading screen.
//!
//! Near the ground it is simulated in axes that stand on that ground, in metres
//! from an anchor below it. Elsewhere the axes do not turn and lie in the middle
//! of the planet that pulls most. Both give the same flight, see the rig
//! `space/ascent-in-two-frames`, so the change may happen anywhere.
use crate::course::pulled;
use crate::{
    Around, Brake, Controls, Course, Design, End, Event, Footing, Free, Kind, Motion, Orbit, Pilot,
    Planet, Point, Power, Push, Sense, Set, Ship, Sky, Stand, VACUUM,
};
use glam::{DMat3, DQuat, DVec3};
use oxel_systems::ground::Ground;
use oxel_systems::{Air, Body, Location, STANDARD_GRAVITY, Six, Time};
use std::{hint::black_box, sync::Arc};

/// Longest step under power, in air and on the ground, s. Longer ones are split.
/// The valves and pumps of the engines set it. A coast and a sleep take any time
/// in one step, and contact splits its own, see [`Ship::tick`].
pub const LONGEST: f64 = 1. / 60.;
/// So far ahead of what a player sees the way is known, and so much of it has to
/// be there before time runs that fast, s of their time.
const AHEAD: [f64; 2] = [2., 1. / 6.];
/// Lower than the first above the land it is simulated on the ground, and
/// higher than the second no longer, m.
const CHANGE: [f64; 2] = [1500., 2500.];
/// So far from its anchor a stand moves on, m.
const FAR: f64 = 300.;
/// Things that fell off are simulated up to this distance, m.
const COMPANY: f64 = 5e3;
/// Further away than this, a piece that touches the ground stays there, m.
const CLOSE: f64 = 300.;
/// Height over all ground that a planned landing burn keeps, m.
const SPARE: f64 = 150.;
/// Seconds without a push after which the way ahead is worked out. While it
/// turns, its jets push now and then.
const QUIET: f64 = 0.25;
/// Land is worked out for where the ship will be after so many seconds of a
/// player's time, and looked for this often, s.
const SCOUT: [f64; 5] = [0., 3., 8., 15., 30.];
const SCOUTED: f64 = 0.5;
/// Waves of the land that are enough to tell that a ship is down, m.
const BROAD: f64 = 1e3;
/// So long before it is needed the ground of a landing is made, s.
const SOON: f64 = 15.;
/// The speed counts against the ground below this height, m, and against the
/// orbit above. A climb through the Earth's air is past its highest pressure by then.
const LOW: f64 = 35e3;
/// A ship does not stand on steeper land, rad. The sea is a better place then.
const STEEP: f64 = 20_f64.to_radians();

/// The axes in which a ship is simulated.
#[derive(Clone, Copy, Debug)]
#[expect(
    clippy::large_enum_variant,
    reason = "Bubble is Copy and stored once per Flight"
)]
pub enum Bubble {
    Ground {
        planet: usize,
        stand: Stand,
    },
    /// Axes of the sky, from the middle of a planet.
    Free {
        about: usize,
    },
}

/// What the nose follows.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Nose {
    /// The stick, and nothing when it is let go.
    #[default]
    Free,
    /// Stand still over the ground. The stick shifts the ship.
    Hover,
    /// Along the speed, or against it.
    Ahead,
    Back,
    /// Away from the planet, or towards it.
    Up,
    Down,
    /// Across the orbit, to its north or south.
    North,
    South,
    /// So high over the horizon, and that way over the ground from north through
    /// east, both rad. For a climb from the ground.
    Toward {
        rise: f64,
        heading: f64,
    },
}

/// What speed is counted against.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Against {
    Ground,
    Orbit,
}

/// Why time does not run any faster.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Limit {
    /// It runs as fast as was asked for.
    None,
    /// The ship touches or nearly touches the ground.
    Ground,
    Air,
    Engine,
    /// The ship turns.
    Turning,
    /// Something that fell off is near.
    Company,
    /// It has to brake soon.
    Brake,
    /// It comes into the air, or down to the ground, soon.
    Arrival,
    /// The way ahead is not worked out yet.
    Unknown,
}

/// What is so far below the water is gone from the simulation, m. Whoever
/// flies does not see it, and a landing on the floor of an ocean makes all of
/// its water run in fine steps.
const SUNK: f64 = 60.;

/// Something that a player should hear of.
#[derive(Clone, Debug, PartialEq)]
pub enum News {
    Touched {
        down: f64,
        along: f64,
    },
    Landed,
    /// A part tore off, with everything that hung on it.
    Lost(&'static str),
    Dropped(&'static str),
    /// Something that fell off is gone from the simulation: it burns up or hits
    /// the ground out of sight.
    Fell(&'static str),
    /// The ship itself went down in deep water, see [`Flight::sunk`].
    Sank,
    /// Another planet pulls most now.
    Around(&'static str),
}

/// Everything there is to know for a panel.
#[derive(Clone, Copy, Debug)]
pub struct Instruments {
    /// The planet that it is counted from.
    pub about: usize,
    /// m from the soles to the ground or the water below, and to sea level.
    pub height: f64,
    pub altitude: f64,
    /// m/s away from the ground, and over it: left and ahead of the pilot.
    pub climb: f64,
    pub over: [f64; 2],
    pub against: Against,
    /// m/s against that.
    pub speed: f64,
    /// Where that speed points, and where up is, in the axes of the ship.
    pub ahead: DVec3,
    pub up: DVec3,
    /// Which way its engines push, there. It is what follows a marker.
    pub push: DVec3,
    pub orbit: Orbit,
    /// Seconds until the coast ends in air or at the ground.
    pub arrival: Option<(f64, End)>,
    pub brake: Option<Brake>,
    /// kg that the large and the small engines can burn, and the share of what
    /// they had when full.
    pub fuel: [f64; 2],
    pub full: [f64; 2],
    /// m/s that all its engines still give, one stage after the other, and seconds of
    /// hovering here.
    pub reserve: f64,
    pub hover: f64,
    /// Weights that somebody on board feels.
    pub load: f64,
    pub mach: f64,
    /// Pa of the oncoming air, and K of the hottest skin over what it stands.
    pub press: f64,
    pub heat: f64,
    /// How fast time runs, and why no faster.
    pub warp: f64,
    pub limit: Limit,
}

/// Where the ship comes down if its pilot stops all sideways speed now, and what
/// the ground is like there.
#[derive(Clone, Copy, Debug)]
pub struct Mark {
    pub place: Location,
    /// Of the plane through its feet, rad, and which way is downhill on the
    /// lattice.
    pub slope: f64,
    pub downhill: [f64; 2],
    /// m by which one foot would hang while three stand.
    pub hang: f64,
    /// Water lies there, however flat it is.
    pub wet: bool,
}
impl Mark {
    /// About how far from upright it may stand there, rad. A foot that hangs lets it
    /// tip by as much over the ten metres between two feet.
    pub fn leans(&self) -> f64 {
        self.slope + 0.1 * self.hang
    }
    /// Whether a ship can stand there: on land, and not on a cliff.
    pub fn carries(&self) -> bool {
        !self.wet && self.leans() < STEEP
    }
    /// Whether to come down here and not there: where it can stand if there is such a
    /// place, and flatter by at least so many rad.
    pub fn beats(&self, there: &Self, by: f64) -> bool {
        if self.carries() == there.carries() {
            self.leans() < there.leans() - by
        } else {
            self.carries()
        }
    }
}

/// Where to draw a ship: exact at any distance from any origin.
#[derive(Clone, Copy, Debug)]
pub struct Pose {
    /// Its point of origin, which is on the ground when it stands there. The
    /// chart says which planet, and the height may be any.
    pub place: Location,
    /// From the axes of the ship to those of the lattice at that place.
    pub turn: DQuat,
}

pub struct Flight {
    pub sky: Arc<Sky>,
    pub time: Time,
    /// Seconds beyond that, less than its unit.
    rest: f64,
    pub ship: Ship,
    pub pilot: Pilot,
    /// What the hands do while somebody else steps the world, with this flight
    /// among its guests.
    pub controls: Controls,
    pub nose: Nose,
    /// Chosen by height if `None`.
    pub against: Option<Against>,
    /// How fast time should run.
    pub warp: f64,
    /// How many times its weight the planet pulls at everything here, near the ground and
    /// far above it. Whoever lets a player turn gravity sets it, and it may change between
    /// any two ticks. The planets themselves go on as before.
    pub pull: f64,
    ran: (f64, Limit),
    bubble: Bubble,
    sunk: bool,
    /// What fell off and is still near, in the same axes.
    others: Vec<Ship>,
    /// The way ahead while nothing pushes, and how long it has followed that.
    course: Option<Course>,
    gone: f64,
    /// Seconds since something pushed.
    quiet: f64,
    /// Soles over ground when that was last looked at.
    clear: f64,
    brake: Option<Brake>,
    /// Seconds since the last look for a brake, and whether it coasted then.
    looked: f64,
    coasted: bool,
    news: Vec<News>,
    /// Has the land ahead worked out beside the game, and how long ago it was sent.
    scout: (Option<std::thread::JoinHandle<()>>, f64),
}

impl Flight {
    /// On the ground of a planet, its nose up. `place` is on one of its charts, and
    /// its height does not count.
    ///
    /// # Panics
    /// If the chart is on no planet of this sky, or that has no ground.
    pub fn standing(
        sky: Arc<Sky>,
        design: Arc<Design>,
        time: Time,
        place: Location,
        heading: f64,
    ) -> Self {
        let planet = sky.owner(place.chart).expect("the chart lies on no planet");
        let globe = &sky.planet(planet).globe;
        let chart = globe.chart(place.chart);
        let relief = sky
            .planet(planet)
            .relief
            .as_ref()
            .expect("the planet has no ground");
        let mut anchor = place;
        anchor.local[1] = 0.;
        let mut ship = Ship::new(design);
        let low = ship
            .legs
            .iter()
            .map(|l| ship.foot(l).y)
            .fold(f64::INFINITY, f64::min);
        let height = relief.column(chart.up(place)).height;
        ship.put(
            DVec3::Y * low,
            DVec3::Y * height,
            DQuat::from_rotation_y(heading),
        );
        let stand = Stand::new(chart, anchor);
        let mut flight = Self::with(sky, time, ship, Bubble::Ground { planet, stand });
        // Its feet carry it from the first moment.
        let weight = flight.weight(flight.fixed().0);
        flight.ship.felt = (stand.axes * flight.ship.at.q).inverse() * -weight;
        flight
    }
    /// In free fall, at rest against the stars, its nose along the speed.
    pub fn flying(sky: Arc<Sky>, design: Arc<Design>, time: Time, at: Free) -> Self {
        let mut ship = Ship::new(design);
        ship.at = Motion {
            p: at.p,
            v: at.v,
            q: crate::globe::arc(DVec3::Y, at.v.normalize_or(DVec3::Y)),
            w: DVec3::ZERO,
        };
        for leg in &mut ship.legs {
            (leg.out, leg.want) = (0., 0.);
        }
        Self::with(sky, time, ship, Bubble::Free { about: at.about })
    }
    fn with(sky: Arc<Sky>, time: Time, ship: Ship, bubble: Bubble) -> Self {
        let mut flight = Self {
            sky,
            time,
            rest: 0.,
            ship,
            pilot: Pilot::default(),
            controls: Controls::default(),
            nose: Nose::Free,
            against: None,
            warp: 1.,
            pull: 1.,
            ran: (1., Limit::None),
            bubble,
            sunk: false,
            others: vec![],
            course: None,
            gone: 0.,
            quiet: QUIET,
            clear: 0.,
            brake: None,
            looked: f64::INFINITY,
            coasted: false,
            news: vec![],
            scout: (None, f64::INFINITY),
        };
        flight.clear = flight.above(6.);
        flight
    }

    /// Goes on with the ship, the pilot and the orders of another flight. For another
    /// sky in which all around the ship lies as before: `at` says where that is here.
    pub fn go_on(&mut self, from: &Self, at: Motion) {
        self.ship = from.ship.clone();
        self.ship.carry(at);
        self.pilot = from.pilot.clone();
        self.pilot.carry(at.q * from.ship.at.q.inverse());
        (self.controls, self.nose, self.sunk) = (from.controls, from.nose, from.sunk);
        (self.against, self.warp) = (from.against, from.warp);
        (self.clear, self.pull) = (from.clear, from.pull);
    }

    pub fn bubble(&self) -> Bubble {
        self.bubble
    }
    pub fn others(&self) -> &[Ship] {
        &self.others
    }
    /// The ship lies deep in the sea and moves no more.
    pub fn sunk(&self) -> bool {
        self.sunk
    }
    pub fn about(&self) -> usize {
        match self.bubble {
            Bubble::Ground { planet, .. } => planet,
            Bubble::Free { about } => about,
        }
    }
    fn planet(&self) -> &Planet {
        self.sky.planet(self.about())
    }
    /// m/s² that hold something down at a planet-fixed point, in the axes of the planet and
    /// with [`Self::pull`].
    pub fn weight(&self, fixed: DVec3) -> DVec3 {
        self.planet().weight(fixed) * self.pull
    }
    /// m/s² that hold the ship down where it is.
    pub fn gravity(&self) -> f64 {
        self.weight(self.fixed().0).length()
    }
    /// Its middle of mass and speed, from the middle of the planet in axes of the
    /// sky.
    pub fn free(&self) -> Free {
        let s = &self.ship.at;
        let (p, v) = match self.bubble {
            Bubble::Ground { stand, .. } => {
                let planet = self.planet();
                planet.to_free(
                    planet.turn(self.time, self.rest),
                    stand.out(s.p),
                    stand.axes * s.v,
                )
            }
            Bubble::Free { .. } => (s.p, s.v),
        };
        Free {
            about: self.about(),
            p,
            v,
        }
    }
    /// The same on the turning planet.
    pub fn fixed(&self) -> (DVec3, DVec3) {
        let s = &self.ship.at;
        match self.bubble {
            Bubble::Ground { stand, .. } => (stand.out(s.p), stand.axes * s.v),
            Bubble::Free { .. } => {
                self.planet()
                    .to_ground(self.planet().turn(self.time, self.rest), s.p, s.v)
            }
        }
    }
    /// Turns axes of simulation into those of the planet.
    fn axes(&self) -> DQuat {
        match self.bubble {
            Bubble::Ground { stand, .. } => stand.axes,
            Bubble::Free { .. } => self.planet().turn(self.time, self.rest).inverse(),
        }
    }
    /// A point of any ship in this bubble on the planet, from its middle.
    fn out(&self, p: DVec3) -> DVec3 {
        match self.bubble {
            Bubble::Ground { stand, .. } => stand.out(p),
            Bubble::Free { .. } => self.axes() * p,
        }
    }
    pub fn pose(&self) -> Pose {
        self.pose_of(&self.ship)
    }
    /// Where to draw the ship, or one of [`Self::others`].
    pub fn pose_of(&self, ship: &Ship) -> Pose {
        let point = self.out(ship.place(DVec3::ZERO));
        let globe = &self.planet().globe;
        let chart = match self.bubble {
            Bubble::Ground { stand, .. } => stand.chart,
            Bubble::Free { .. } => globe.owner_at(globe.shape.normal(point).0),
        };
        let place = chart.place(point);
        Pose {
            place,
            turn: (chart.axes(place).inverse() * self.axes() * ship.at.q).normalize(),
        }
    }

    /// The ship and all that fell off and is still near.
    pub fn pieces(&self) -> impl Iterator<Item = &Ship> {
        std::iter::once(&self.ship).chain(&self.others)
    }
    /// One of these near the ground, as whatever is solid there runs into it: its
    /// middle of mass and what a push does to it, in the axes of the lattice there.
    pub fn body_of(&self, ship: &Ship) -> Body {
        let pose = self.pose_of(ship);
        let here = pose.turn * ship.at.q.inverse();
        let ([x, y, z], [a, b, c]) = ((here * ship.at.v).to_array(), (here * ship.at.w).to_array());
        let r = DMat3::from_quat(pose.turn);
        let turns = r * ship.weighed.inverse * r.transpose();
        let mobility = std::array::from_fn(|i| {
            std::array::from_fn(|k| match (i < 3, k < 3) {
                (true, true) if i == k => 1. / ship.weighed.mass,
                (false, false) => turns.col(k - 3)[i - 3],
                _ => 0.,
            })
        });
        let at = pose
            .place
            .translated((pose.turn * ship.weighed.centre).to_array());
        Body {
            at,
            turn: pose.turn.to_array(),
            twist: [x, y, z, a, b, c],
            mobility,
            free: [0.; 6],
        }
    }
    /// What such a thing gave one of [`Self::pieces`], in the same axes. It has it at
    /// the start of its next step.
    pub fn shove(&mut self, piece: usize, [x, y, z, a, b, c]: Six) {
        let Some(ship) = self.pieces().nth(piece) else {
            return;
        };
        let there = ship.at.q * self.pose_of(ship).turn.inverse();
        let ship = if piece == 0 {
            &mut self.ship
        } else {
            &mut self.others[piece - 1]
        };
        ship.push[0] += there * DVec3::new(x, y, z);
        ship.push[1] += there * DVec3::new(a, b, c);
    }

    /// Height of a planet-fixed point over the land below, see [`Planet::land`].
    fn over(&self, p: DVec3, finest: f64) -> f64 {
        let planet = self.planet();
        let (up, height) = planet.shape().normal(p);
        height - planet.land(up, height, finest)
    }
    /// Waves of the land that count for a ship in free flight, m: a hundredth of
    /// its height over the sea, or a fast ship would have all the land that it
    /// passes made in every detail.
    fn coarse(&self) -> f64 {
        (0.01 * self.planet().shape().normal(self.fixed().0).1).max(30.)
    }
    /// Lowest end of the ship over the land below its middle.
    fn above(&self, finest: f64) -> f64 {
        let (p, _) = self.fixed();
        let up =
            self.ship.at.q.inverse() * (self.axes().inverse() * self.planet().shape().normal(p).0);
        let low = self
            .ship
            .ends()
            .map(|e| (e - self.ship.weighed.centre).dot(up))
            .fold(0., f64::min);
        self.over(p, finest) + low
    }
    /// Lower than this a ship needs ground, m from its middle.
    fn low(&self, s: &Ship) -> f64 {
        s.reach() + 30. + s.at.v.length() * 0.5
    }
    /// The place where it needs ground to stand on, or soon will. Whoever steps
    /// this flight gives it that ground. `None` while there is none within reach.
    pub fn floor(&self) -> Option<Location> {
        if self.sunk {
            return None;
        }
        let Bubble::Ground { stand, .. } = self.bubble else {
            return None;
        };
        let near = |s: &Ship| self.over(stand.out(s.at.p), 6.) < self.low(s);
        // A wreck that flies on does not take the ground away from what fell off.
        let ship = (self.ship.asleep || near(&self.ship)).then_some(&self.ship);
        ship.or_else(|| self.others.iter().filter(|s| !s.asleep).find(|s| near(s)))
            .map(|s| stand.place(s.at.p))
    }

    // Orders of the pilot.

    pub fn legs(&mut self, out: bool) {
        for leg in &mut self.ship.legs {
            leg.want = f64::from(u8::from(out));
        }
    }
    pub fn ramp(&mut self, open: bool) {
        self.ship.ramp[1] = f64::from(u8::from(open));
    }
    /// Applies player-tuned hardware parts live and clears any cached braking plan.
    pub fn retune(&mut self, base: &Design, p: crate::PartsParams) {
        self.ship.retune(base, p);
        self.brake = None;
    }
    /// Lets go of the stage below.
    pub fn stage(&mut self) {
        if let Some(other) = self.ship.drop_stage() {
            self.news.push(News::Dropped(other_name(&other)));
            self.others.push(other);
            self.course = None;
        }
    }
    /// Fills all tanks that are still there, as a depot would.
    pub fn refill(&mut self) {
        for i in 0..self.ship.stores.len() {
            // A store that lost some of its tanks holds as much less.
            let full = self.ship.design.stores[i].full * self.ship.shares(i);
            let k = &mut self.ship.stores[i];
            if k.volume > 1e-3 {
                k.liquid = full;
            }
        }
        self.ship.wake();
    }

    /// Up, weight and speed as the pilot knows them.
    fn sense(&self) -> Sense {
        let (p, v) = self.fixed();
        let planet = self.planet();
        let back = self.axes().inverse();
        let pull = self.weight(p);
        let stands = self.ship.legs.iter().filter(|l| l.load > 0.).count() > 1 || self.ship.afloat;
        let outside = self.air(p).pressure;
        let up = planet.shape().normal(p).0;
        Sense {
            up: back * up,
            weight: -pull.dot(up),
            v: back * v,
            outside,
            stands,
            clear: self.clear,
        }
    }
    fn air(&self, fixed: DVec3) -> Air {
        let planet = self.planet();
        planet
            .air
            .as_ref()
            .map_or(VACUUM, |a| a.at(planet.shape().normal(fixed).1))
    }
    pub fn counted_against(&self) -> Against {
        self.against.unwrap_or_else(|| {
            let height = self.planet().shape().normal(self.fixed().0).1;
            if height < LOW {
                Against::Ground
            } else {
                Against::Orbit
            }
        })
    }
    /// The speed that the markers show, in axes of simulation.
    fn marked(&self) -> DVec3 {
        let back = self.axes().inverse();
        match self.counted_against() {
            Against::Ground => back * self.fixed().1,
            Against::Orbit => {
                let turn = self.planet().turn(self.time, self.rest).inverse();
                back * (turn * self.free().v)
            }
        }
    }
    /// Where a marker is, in axes of simulation.
    fn marker(&self, nose: Nose) -> Option<DVec3> {
        let up = || self.axes().inverse() * self.planet().shape().normal(self.fixed().0).0;
        let across = || {
            let f = self.free();
            self.axes().inverse()
                * (self.planet().turn(self.time, self.rest).inverse() * f.p.cross(f.v))
        };
        let way = match nose {
            Nose::Free | Nose::Hover => return None,
            Nose::Ahead => self.marked(),
            Nose::Back => -self.marked(),
            Nose::Up => up(),
            Nose::Down => -up(),
            Nose::North => across(),
            Nose::South => -across(),
            Nose::Toward { rise, heading } => {
                let up = up();
                let east = (self.axes().inverse() * DVec3::Z)
                    .cross(up)
                    .normalize_or(DVec3::X);
                let north = up.cross(east);
                up * rise.sin() + (north * heading.cos() + east * heading.sin()) * rise.cos()
            }
        };
        way.try_normalize()
    }

    /// Moves on by any time, in steps of at most [`LONGEST`]. `ground` and the
    /// origin of its metres are needed where [`Self::floor`] asks for them.
    pub fn tick(
        &mut self,
        controls: &Controls,
        mut ground: Option<(&mut dyn Ground, oxel_ground::Location)>,
        dt: f64,
    ) {
        let n = parts(dt);
        for _ in 0..n {
            let ground: Option<(&mut dyn Ground, _)> = match &mut ground {
                Some((g, origin)) => Some((&mut **g, *origin)),
                None => None,
            };
            self.step(controls, ground, dt / n as f64);
        }
    }
    fn step(
        &mut self,
        controls: &Controls,
        mut ground: Option<(&mut dyn Ground, oxel_ground::Location)>,
        dt: f64,
    ) {
        if self.sunk {
            return self.pass(dt);
        }
        self.reweigh();
        // Nothing changes around a ship that sleeps but the ground it lies on.
        if self.ship.asleep
            && self.others.is_empty()
            && *controls == Controls::default()
            && self.pilot.power == Power::Off
            && let Bubble::Ground { stand, .. } = self.bubble
            && let Some((ground, origin)) = &mut ground
        {
            let pull = self.pulls(stand);
            let feet = Footing {
                ground: &mut **ground,
                stand,
                origin: *origin,
            };
            if !self.ship.disturbed(Some(&feet), pull) {
                // How it was held before it came down counts no more.
                self.pilot.freeze();
                return self.pass(dt);
            }
            self.ship.wake();
        }
        let sense = self.sense();
        self.pilot.point = match self.nose {
            Nose::Free => Point::Free,
            Nose::Hover => Point::Hover,
            // Without speed a marker means nothing.
            nose => self
                .marker(nose)
                .filter(|_| {
                    self.marked().length() > 0.5 || !matches!(nose, Nose::Ahead | Nose::Back)
                })
                .map_or(Point::Free, Point::Along),
        };
        self.pilot.steer(&mut self.ship, controls, &sense, dt);
        let sky = self.sky.clone();
        let (planet, by) = (sky.planet(self.about()), self.pull);
        let (p, _) = self.fixed();
        let air = self.air(p);
        let nose = planet.air.as_ref().map_or(0., |a| a.nose);
        let mut events = vec![];
        let mut torn: Vec<Vec<Event>> = vec![];
        match self.bubble {
            Bubble::Ground { stand, .. } => {
                let back = stand.axes.inverse();
                let pull = |p: DVec3| back * (planet.weight(stand.out(p)) * by);
                let around = Around {
                    pull: &pull,
                    spin: back * planet.spin(),
                    air,
                    nose,
                    wind: DVec3::ZERO,
                };
                let mut feet = ground.map(|(ground, origin)| Footing {
                    ground,
                    stand,
                    origin,
                });
                events = self.ship.tick(&around, feet.as_mut(), dt);
                let at = self.ship.at.p;
                for s in &mut self.others {
                    torn.push(s.tick(&around, feet.as_mut(), dt));
                    if s.lies() && s.at.p.distance(at) > CLOSE {
                        s.sleep();
                    }
                }
                self.clear = match &feet {
                    Some(feet) => self
                        .ship
                        .ends()
                        .map(|e| feet.over(self.ship.place(e)))
                        .fold(f64::INFINITY, f64::min),
                    None => self.above(6.),
                };
            }
            Bubble::Free { about } => {
                let (time, rest) = (self.time, self.rest);
                let pull = |p: DVec3| pulled(&sky, about, p, time, rest + dt / 2., by);
                let turn = planet.turn(time, rest);
                let wind = planet.to_free(turn, p, DVec3::ZERO).1;
                let around = Around {
                    pull: &pull,
                    spin: DVec3::ZERO,
                    air,
                    nose,
                    wind,
                };
                self.quiet = if self.drifts(&air) {
                    self.quiet + dt
                } else {
                    0.
                };
                if self.quiet <= 0. {
                    self.course = None;
                } else if self.course.is_none() && self.quiet > QUIET {
                    (self.course, self.gone) =
                        (Some(Course::under(sky.clone(), time, self.free(), by)), 0.);
                }
                events.extend(self.ship.tick(&around, None, dt));
                for s in &mut self.others {
                    torn.push(s.tick(&around, None, dt));
                }
            }
        }
        self.pass(dt);
        self.follow();
        if matches!(self.bubble, Bubble::Free { .. }) {
            self.clear = self.above(self.coarse());
        }
        self.hear(events);
        for (i, events) in torn.into_iter().enumerate() {
            for e in events {
                if let Event::Torn { part, .. } = e
                    && self.others.len() < 24
                    && let Some(s) = self.others[i].cut(part)
                {
                    self.others.push(s);
                }
            }
        }
        self.change();
        self.leave();
    }
    /// What pulls at the ship in the axes of its stand.
    fn pulls(&self, stand: Stand) -> DVec3 {
        stand.axes.inverse() * self.weight(stand.out(self.ship.at.p))
    }
    /// The way ahead is another one once somebody has turned gravity.
    fn reweigh(&mut self) {
        if self.course.as_ref().is_some_and(|c| c.pull() != self.pull) {
            (self.course, self.brake, self.looked) = (None, None, f64::INFINITY);
        }
    }
    /// Lets the clocks run, up to the last moment that the sky knows.
    fn pass(&mut self, dt: f64) {
        self.gone += dt;
        self.looked += dt;
        self.scout.1 += dt;
        self.rest += dt;
        let unit = Time(1).seconds();
        let whole = (self.rest / unit + 1e-6).floor();
        self.time = Time(self.time.0.saturating_add(whole as i64)).min(Sky::end());
        self.rest -= whole * unit;
    }
    /// Nothing but gravity acts on it.
    fn drifts(&self, air: &Air) -> bool {
        let s = &self.ship;
        air.pressure <= 0.
            && self.others.is_empty()
            && s.push == [DVec3::ZERO; 2]
            && s.motors.iter().all(|m| {
                m.order <= 0.
                    && (m.engine.flow == [0.; 2] && m.engine.open == [0.; 2] || !s.has[m.part])
            })
    }
    /// Reads the place from the stored way, if there is one.
    fn follow(&mut self) {
        let Some(course) = &mut self.course else {
            return;
        };
        let t = self.gone;
        course.reach(t);
        if t > course.known() {
            // It has arrived. From here on its shape matters.
            self.course = None;
            return;
        }
        let at = course.at(t);
        if let Bubble::Free { about } = &mut self.bubble {
            if *about != at.about {
                *about = at.about;
                self.news.push(News::Around(self.sky.planet(at.about).name));
            }
            (self.ship.at.p, self.ship.at.v) = (at.p, at.v);
        }
        course.forget(t);
    }
    fn hear(&mut self, events: Vec<Event>) {
        for e in events {
            match e {
                Event::Touched { down, along, .. } => self.news.push(News::Touched { down, along }),
                Event::Rests => self.news.push(News::Landed),
                // What the skin covered goes with it.
                Event::Torn { part, .. } | Event::Burnt { part } => {
                    if let Some(mut other) = self.ship.cut(part) {
                        // The pilot stays with the cabin.
                        let cabin = |s: &Ship| {
                            s.design
                                .parts
                                .iter()
                                .zip(&s.has)
                                .any(|(p, has)| *has && matches!(p.kind, Kind::Cabin { .. }))
                        };
                        if cabin(&other) && !cabin(&self.ship) {
                            std::mem::swap(&mut self.ship, &mut other);
                        }
                        self.news
                            .push(News::Lost(self.ship.design.parts[part].name));
                        self.others.push(other);
                        self.course = None;
                    }
                }
            }
        }
    }

    /// Changes the axes of simulation where the others suit better.
    fn change(&mut self) {
        let (p, _) = self.fixed();
        let above = self.clear;
        match self.bubble {
            Bubble::Free { about } => {
                let planet = self.sky.planet(about);
                if planet.relief.is_some() && above < CHANGE[0] {
                    let stand = Stand::below(planet.globe.owner_at(planet.shape().normal(p).0), p);
                    let turn = planet.turn(self.time, self.rest);
                    let axes = (stand.axes.inverse() * turn.inverse()).normalize();
                    let spin = planet.pole() * planet.turning.spin();
                    let planet = planet.clone();
                    self.all(|m, push| {
                        let (p, v) = planet.to_ground(turn, m.p, m.v);
                        *m = Motion {
                            p: stand.inside(p),
                            v: stand.axes.inverse() * v,
                            q: (axes * m.q).normalize(),
                            w: axes * (m.w - spin),
                        };
                        *push = push.map(|j| axes * j);
                    });
                    (self.bubble, self.course) = (
                        Bubble::Ground {
                            planet: about,
                            stand,
                        },
                        None,
                    );
                    self.pilot.freeze();
                } else if self.course.is_none() {
                    // Under power nobody works out ahead whose pull rules.
                    let ruler = self.sky.ruler(about, self.ship.at.p, self.time, self.rest);
                    if ruler != about {
                        let (p, v) = self.sky.between(about, ruler, self.time, self.rest);
                        self.all(|m, _| (m.p, m.v) = (m.p - p, m.v - v));
                        self.bubble = Bubble::Free { about: ruler };
                        self.news.push(News::Around(self.sky.planet(ruler).name));
                    }
                }
            }
            Bubble::Ground { planet, stand } => {
                if above > CHANGE[1] {
                    let body = self.sky.planet(planet).clone();
                    let turn = body.turn(self.time, self.rest);
                    let axes = (turn * stand.axes).normalize();
                    let spin = body.pole() * body.turning.spin();
                    self.all(|m, push| {
                        let (p, v) = body.to_free(turn, stand.out(m.p), stand.axes * m.v);
                        *m = Motion {
                            p,
                            v,
                            q: (axes * m.q).normalize(),
                            w: axes * m.w + spin,
                        };
                        *push = push.map(|j| axes * j);
                    });
                    self.bubble = Bubble::Free { about: planet };
                    self.pilot.freeze();
                } else if self.ship.at.p.x.hypot(self.ship.at.p.z) > FAR {
                    // On the chart it stands on it stays there. In the air it moves on.
                    let chart = if above < 100. {
                        stand.chart
                    } else {
                        let body = self.sky.planet(planet);
                        body.globe.owner_at(body.shape().normal(p).0)
                    };
                    let next = Stand::below(chart, p);
                    let turn = (next.axes.inverse() * stand.axes).normalize();
                    self.all(|m, push| {
                        (m.p, m.v, m.q, m.w) = stand.hand_over(&next, m.p, m.v, m.q, m.w);
                        *push = push.map(|j| turn * j);
                    });
                    self.bubble = Bubble::Ground {
                        planet,
                        stand: next,
                    };
                }
            }
        }
    }
    /// Moves all that is in this bubble, and what is on its way to it.
    fn all(&mut self, mut move_one: impl FnMut(&mut Motion, &mut [DVec3; 2])) {
        for s in std::iter::once(&mut self.ship).chain(&mut self.others) {
            let before = s.at.q;
            move_one(&mut s.at, &mut s.push);
            // Who sleeps on has the same weight in the new axes.
            s.slept_pull = s.at.q * (before.inverse() * s.slept_pull);
        }
    }
    /// What fell off and is far away, or deep in the sea, is let go.
    fn leave(&mut self) {
        let at = self.ship.at.p;
        let mut gone = vec![];
        let wet = self
            .sky
            .planet(self.about())
            .relief
            .as_ref()
            .is_some_and(|r| r.sea().is_some());
        let mut deep = vec![false; self.others.len()];
        if let Bubble::Ground { stand, .. } = self.bubble
            && wet
        {
            let sinks = |s: &Ship| !s.asleep && self.over(stand.out(s.at.p), 6.) < -SUNK;
            deep = self.others.iter().map(sinks).collect();
            if sinks(&self.ship) {
                (self.sunk, self.pilot.power) = (true, Power::Off);
                self.news.push(News::Sank);
            }
        }
        let mut deep = deep.into_iter();
        self.others.retain(|s| {
            let stays = s.at.p.distance(at) < COMPANY && !deep.next().unwrap_or(false);
            if !stays {
                gone.push(News::Fell(other_name(s)));
            }
            stays
        });
        self.news.append(&mut gone);
    }

    /// How fast time may run now.
    fn may(&mut self) -> (f64, Limit) {
        self.reweigh();
        let (p, _) = self.fixed();
        let turning = self.ship.at.w.length() > 0.02;
        // One that has another weight now has to wake up first.
        let same = |stand| !self.ship.weighs_else(self.pulls(stand));
        if self.ship.asleep
            && match self.bubble {
                Bubble::Ground { stand, .. } => same(stand),
                Bubble::Free { .. } => true,
            }
        {
            return (1e5, Limit::Ground);
        }
        if matches!(self.bubble, Bubble::Ground { .. }) {
            return (4., Limit::Ground);
        }
        let air = self.air(p);
        if air.pressure > 0. {
            // High up it hardly slows down.
            let press = 0.5 * air.density() * self.fixed().1.length_squared();
            return (
                if press > 100. || turning {
                    4.
                } else if press > 2. {
                    10.
                } else {
                    50.
                },
                Limit::Air,
            );
        }
        if !self.others.is_empty() {
            return (4., Limit::Company);
        }
        if self.pilot.power != Power::Off || !self.drifts(&air) {
            return if turning {
                (10., Limit::Turning)
            } else {
                (100., Limit::Engine)
            };
        }
        let off = |way: DVec3| (self.ship.at.q * self.pilot.line).angle_between(way) > 0.02;
        if turning || self.marker(self.nose).is_some_and(off) {
            return (10., Limit::Turning);
        }
        let Some(course) = &mut self.course else {
            return (10., Limit::Turning);
        };
        // It slows down before what comes, so that nobody flies past it. A frame
        // works out some of the way, and until it is known time runs slower.
        let t = self.gone;
        course.work(t + self.warp.min(1e6) * AHEAD[0], 60);
        let known = ((course.known() - t) / AHEAD[1]).clamp(1., 1e6);
        let mut may = (known, Limit::Unknown);
        if let Some((end, _)) = course.end()
            && end - t < may.0 * AHEAD[0]
        {
            may = ((end - t).clamp(1., 1e6), Limit::Arrival);
        }
        if let Some(b) = self.brake
            && b.wait > -30.
        {
            // It ends 10 s before the burn.
            let left = (b.wait - 10. - self.looked).clamp(1., 1e6);
            if left < may.0 {
                may = (left, Limit::Brake);
            }
        }
        may
    }
    /// Seconds until the coast ends, if it does so within `ahead` seconds.
    pub fn arrival(&mut self, ahead: f64) -> Option<(f64, End)> {
        let t = self.gone;
        let course = self.course.as_mut()?;
        course.reach(t + ahead);
        course
            .end()
            .map(|(end, why)| (end - t, why))
            .filter(|e| e.0 < ahead)
    }
    /// The stored way ahead, for a map. `None` while something pushes.
    pub fn course(&self) -> Option<&Course> {
        self.course.as_ref()
    }

    /// Moves on by `span` seconds of a player's time, whatever their frames take.
    /// `worlds` has the ground under it when it needs some.
    pub fn advance(
        &mut self,
        worlds: &mut crate::Worlds,
        controls: &Controls,
        span: f64,
    ) -> Vec<News> {
        if let Bubble::Ground { stand, .. } = self.bubble {
            // Where it will come down, some seconds before.
            let v = self.ship.at.v;
            let fast = v.length().max(10.);
            if self.clear < self.low(&self.ship) + SOON * fast {
                worlds.expect(stand.place(self.ship.at.p + v * (self.clear.max(0.) / fast)));
            }
        }
        self.steps(controls, span, |flight, place, dt| {
            worlds.at(place).step_among(
                dt,
                oxel_ground::Controls::default(),
                Some(place.on(0)),
                &mut [flight],
            );
        })
    }
    /// The same with ground of your own. `step` has to step a world that lies on
    /// the chart of the place by the seconds it is given, with the flight among its
    /// guests. These are `span`, or a whole part of it.
    pub fn steps(
        &mut self,
        controls: &Controls,
        span: f64,
        mut step: impl FnMut(&mut Self, Location, f64),
    ) -> Vec<News> {
        self.controls = *controls;
        let (may, limit) = self.may();
        let warp = self.warp.max(1.).min(may);
        self.ran = (warp, if self.warp > may { limit } else { Limit::None });
        let idle = *controls == Controls::default() && self.pilot.power == Power::Off;
        if warp > 100. && idle {
            self.jump(warp * span);
        } else {
            let n = parts(span);
            let part = span / n as f64;
            let mut left = warp.min(100.).round() as usize * n;
            while left > 0 {
                match self.floor() {
                    Some(place) => {
                        step(self, place, part);
                        left -= 1;
                    }
                    // Away from the ground as many at once as one step may take.
                    None => {
                        let many = ((LONGEST / part + 1e-6) as usize).clamp(1, left);
                        self.step(controls, None, part * many as f64);
                        left -= many;
                    }
                }
                // Something came up that has to be seen.
                if self.warp > 1. && !self.news.is_empty() {
                    break;
                }
            }
        }
        self.look();
        self.news()
    }
    /// What happened since somebody asked, for those who step the world
    /// themselves.
    pub fn news(&mut self) -> Vec<News> {
        std::mem::take(&mut self.news)
    }
    /// A coast or a sleep in one step.
    fn jump(&mut self, dt: f64) {
        self.pass(dt);
        if self.ship.asleep {
            return;
        }
        self.follow();
        self.clear = self.above(self.coarse());
        for (i, piece) in self.ship.design.clone().skin.iter().enumerate() {
            self.ship.hot[i] = crate::skin::cool(piece, self.ship.hot[i], dt);
        }
        for (k, s) in self.ship.stores.iter_mut().zip(&self.ship.design.stores) {
            if !s.screen {
                k.slosh(0., dt);
            }
        }
        // The wheels hold it, or turn it along with its marker.
        self.ship.at.w = DVec3::ZERO;
        if let Some(way) = self.marker(self.nose) {
            let line = self.ship.at.q * self.pilot.line;
            self.ship.at.q = (crate::globe::arc(line, way) * self.ship.at.q).normalize();
        }
    }
    /// Asks for the land that it will need soon, on a thread. A planet from a seed
    /// takes long to work out new hills. This changes no answer, only when it is
    /// there.
    fn scout(&mut self) {
        // The clock of the flight runs faster than that of the player.
        if self.scout.1 < SCOUTED * self.ran.0.max(1.)
            || self.ship.asleep
            || self.scout.0.as_ref().is_some_and(|s| !s.is_finished())
        {
            return;
        }
        let (sky, about, (p, v), warp) = (self.sky.clone(), self.about(), self.fixed(), self.ran.0);
        let soon = self.time.0.saturating_add(Sky::batch_length().0 / 2);
        let end = self.brake.map(|b| b.over);
        let work = move || {
            let planet = sky.planet(about);
            let (up, height) = planet.shape().normal(p);
            let climb = v.dot(up);
            // Along the curve of the planet: fast ones go a long way.
            let round = up.cross(v) / p.length();
            for t in SCOUT.map(|t| t * warp) {
                let up = DQuat::from_scaled_axis(round * t) * up;
                let high = height + climb * t;
                let ground = planet.land(up, high.max(0.), if high > 0. { 30. } else { BROAD });
                // By then it is down, and nobody sees the hills further on.
                if t > 0. && high < ground {
                    break;
                }
                black_box(planet.land(up, high, 6.));
            }
            if let Some(end) = end {
                let (up, height) = planet.shape().normal(end);
                black_box(planet.land(up, height, 30.));
            }
            // The paths of the planets as well, or a frame would stop to work them out.
            black_box(sky.path(about, Time(soon), 0.));
        };
        self.scout = (
            std::thread::Builder::new()
                .name("scout".into())
                .spawn(work)
                .ok(),
            0.,
        );
    }
    /// Once a second of flight it looks for the moment to brake.
    fn look(&mut self) {
        self.scout();
        let since = self.looked;
        // In air all changes fast, and it is cheap to say.
        let often = if self.course.is_some() { 1. } else { 0.1 };
        if since < often && self.coasted == self.course.is_some() {
            return;
        }
        self.brake = None;
        (self.looked, self.coasted) = (0., self.course.is_some());
        let push = {
            let set = self.ship.brakes();
            let [thrust, flow] = if self.ship.ready(set) {
                self.ship.strength(set, 0.)
            } else {
                [0.; 2]
            };
            Push {
                thrust,
                flow,
                mass: self.ship.weighed.mass,
                // Half of the start of the pumps, and what the liquid needs. The small
                // engines have only valves.
                lag: if set == Set::Main { 1.2 } else { 0.2 } + self.ship.settling(set),
                drag: 1.8 * self.ship.design.width.powi(2),
                fuel: self.ship.burnable(set),
                pull: self.pull,
            }
        };
        let Some(course) = &self.course else {
            self.brake = self.falls(push);
            return;
        };
        self.brake = Brake::plan(&self.sky, course, self.gone, push, SPARE);
    }

    /// When to brake in a fall through air, or close to the ground.
    fn falls(&self, push: Push) -> Option<Brake> {
        let (p, v) = self.fixed();
        let air = self.air(p);
        let down = -v.dot(self.planet().shape().normal(p).0);
        let press = 0.5 * air.density() * v.length_squared();
        if down < 20. || self.pilot.power != Power::Off || push.thrust <= 0. {
            return None;
        }
        let [thrust, flow] = self.ship.strength(self.ship.brakes(), air.pressure);
        let drag = if press > 20. {
            self.ship.blown[0].length() / press
        } else {
            push.drag
        };
        Brake::falling(
            &self.sky,
            self.free(),
            self.time,
            Push {
                thrust,
                flow,
                drag,
                ..push
            },
            SPARE,
        )
    }

    pub fn instruments(&self) -> Instruments {
        let s = &self.ship;
        let (p, v) = self.fixed();
        let planet = self.planet();
        let (up, altitude) = planet.shape().normal(p);
        let back = (self.axes() * s.at.q).inverse();
        let (own_up, own_v) = (back * up, back * v);
        let climb = v.dot(up);
        // Left and ahead lie on the ground, whichever way it leans.
        let ahead = (DVec3::Z - own_up * own_up.z).normalize_or(DVec3::Z);
        let left = own_up.cross(ahead);
        let speed = self.marked();
        let air = self.air(p);
        let weight = self.weight(p).length();
        let fuel = |ids: [usize; 2]| s.fuel(ids);
        let full = |ids: [usize; 2]| ids.iter().map(|&i| s.design.stores[i].full).sum::<f64>();
        let [_, small] = s.strength(Set::Landing, 0.);
        let small_thrust = s.strength(Set::Landing, 0.)[0];
        let main = fuel([0, 1]) * 0.98;
        let hottest = s
            .design
            .skin
            .iter()
            .zip(&s.hot)
            .filter(|(k, _)| s.has[k.part])
            .map(|(k, t)| t / k.cover.limit)
            .fold(0., f64::max);
        Instruments {
            about: self.about(),
            height: self.clear,
            altitude,
            climb,
            over: [own_v.dot(left), own_v.dot(ahead)],
            against: self.counted_against(),
            speed: speed.length(),
            ahead: s.at.q.inverse() * speed.normalize_or_zero(),
            up: own_up,
            push: self.pilot.line,
            orbit: Orbit::under(&self.sky, self.free(), self.pull),
            arrival: self
                .course
                .as_ref()
                .and_then(|c| c.end().map(|(end, why)| (end - self.gone, why))),
            brake: self.brake.map(|b| Brake {
                wait: b.wait - self.looked,
                ..b
            }),
            fuel: [fuel([0, 1]), fuel([2, 3])],
            full: [fuel([0, 1]) / full([0, 1]), fuel([2, 3]) / full([2, 3])],
            reserve: s.reserve(),
            hover: if small > 0. {
                (main + fuel([2, 3])) * small_thrust / small / (s.weighed.mass * weight)
            } else {
                0.
            },
            // In g of the Earth, as people count it anywhere.
            load: s.felt.length() / STANDARD_GRAVITY,
            mach: if air.pressure > 0. {
                v.length() / air.sound()
            } else {
                0.
            },
            press: 0.5 * air.density() * v.length_squared(),
            heat: hottest,
            warp: self.ran.0,
            limit: self.ran.1,
        }
    }
    /// Which ways are left and ahead of the pilot over the ground.
    fn sides(&self, q: DQuat, up: DVec3) -> [DVec3; 2] {
        let ahead = q * DVec3::Z;
        let ahead = (ahead - up * ahead.dot(up)).normalize_or(DVec3::Z);
        [up.cross(ahead), ahead]
    }
    /// The mark on the ground for a landing by hand. `None` high above it.
    pub fn mark(&self) -> Option<Mark> {
        self.mark_beside([0.; 2])
    }
    /// The best place to stand on within `reach` m of the mark, and dry if any is. What
    /// is farther away has to be flatter, by a degree for each ten metres.
    pub fn flattest(&self, reach: f64) -> Option<Mark> {
        const RINGS: u32 = 5;
        const AROUND: u32 = 12;
        let ring = |k: u32| {
            let far = reach * f64::from(k) / f64::from(RINGS);
            (0..if k == 0 { 1 } else { AROUND }).map(move |i| {
                // Every other ring lies between the places of the one before.
                let (sin, cos) = (std::f64::consts::TAU * (f64::from(i) + 0.5 * f64::from(k % 2))
                    / f64::from(AROUND))
                .sin_cos();
                (far, [far * sin, far * cos])
            })
        };
        let worth = |(far, by): (f64, [f64; 2])| {
            self.mark_beside(by)
                .map(|m| (m.leans() + far * 0.1_f64.to_radians(), m))
        };
        let mut all: Vec<(f64, Mark)> = (0..=RINGS).flat_map(ring).filter_map(worth).collect();
        all.sort_by(|a, b| a.0.total_cmp(&b.0));
        let planet = self.planet();
        let dry = |m: &Mark| {
            let relief = planet.relief.as_ref().expect("a mark lies on land");
            let land = relief.column(planet.shape().normal(planet.globe.point(m.place)).0);
            land.water_level.is_none_or(|level| level < land.height)
        };
        let land = all.iter().find(|(_, m)| m.carries() && dry(m));
        // Nothing but water or cliffs in reach.
        let best = land.or(all.first())?.1;
        Some(Mark {
            wet: best.wet || !dry(&best),
            ..best
        })
    }
    /// m from the mark to a place, left and ahead of the pilot. `None` where there is no
    /// mark, or on another chart.
    pub fn way_to(&self, place: Location) -> Option<[f64; 2]> {
        let mark = self.mark()?.place;
        let [x, _, z] = (place.chart == mark.chart).then(|| place.relative_to(mark))?;
        Some(
            self.sides(self.pose().turn, DVec3::Y)
                .map(|way| way.dot(DVec3::new(x, 0., z))),
        )
    }
    /// What the mark would be so many metres to its left and ahead of it.
    fn mark_beside(&self, by: [f64; 2]) -> Option<Mark> {
        let Bubble::Ground { stand, planet } = self.bubble else {
            return None;
        };
        let planet = self.sky.planet(planet);
        let s = &self.ship;
        let up = self.sense().up;
        let flat = s.at.v - up * s.at.v.dot(up);
        // It takes a moment to lean over, and then stops it at 15 degrees.
        let brake = self.gravity() * 15_f64.to_radians().tan();
        let [left, ahead] = self.sides(s.at.q, up);
        let there = s.place(DVec3::ZERO)
            + flat * (1.5 + flat.length() / (2. * brake))
            + left * by[0]
            + ahead * by[1];
        let q = crate::globe::arc(s.at.q * DVec3::Y, up) * s.at.q;
        let relief = planet.relief.as_ref()?;
        let sea = relief.sea().unwrap_or(f64::NEG_INFINITY);
        let mut feet: Vec<DVec3> = s
            .legs
            .iter()
            .filter(|l| s.has[l.part])
            .map(|l| {
                let p = there + q * s.foot(l);
                let p = p - up * p.dot(up);
                let height = relief.height(planet.shape().normal(stand.out(p)).0, 0.);
                DVec3::new(p.x, height, p.z)
            })
            .collect();
        // On the open sea it would swim. At the shore its feet go down to the bed, which
        // may be much steeper than the water over it.
        let wet = feet.iter().any(|f| f.y < sea);
        if feet.iter().all(|f| f.y < sea) {
            feet.iter_mut().for_each(|f| f.y = sea);
        }
        let n = feet.len() as f64;
        if feet.len() < 3 {
            return None;
        }
        // The plane through all feet, by least squares.
        let mid = feet.iter().sum::<DVec3>() / n;
        let (mut xx, mut xz, mut zz, mut xy, mut zy) = (0., 0., 0., 0., 0.);
        for f in feet.iter().map(|f| *f - mid) {
            (xx, xz, zz, xy, zy) = (
                xx + f.x * f.x,
                xz + f.x * f.z,
                zz + f.z * f.z,
                xy + f.x * f.y,
                zy + f.z * f.y,
            );
        }
        let det = xx * zz - xz * xz;
        let (a, b) = ((xy * zz - zy * xz) / det, (zy * xx - xy * xz) / det);
        let miss = feet
            .iter()
            .map(|f| (f.y - mid.y - a * (f.x - mid.x) - b * (f.z - mid.z)).abs())
            .fold(0., f64::max);
        let slope = a.hypot(b);
        let mut place = stand.place(DVec3::new(there.x, 0., there.z));
        place.local[1] = mid.y;
        Some(Mark {
            place,
            slope: slope.atan(),
            downhill: if slope > 0. {
                [-a / slope, -b / slope]
            } else {
                [0.; 2]
            },
            hang: 4. * miss,
            wet,
        })
    }
}

/// How many steps a time takes.
fn parts(dt: f64) -> usize {
    (dt / LONGEST - 1e-6).ceil().max(1.) as usize
}
fn other_name(s: &Ship) -> &'static str {
    s.has
        .iter()
        .position(|h| *h)
        .map_or("nothing", |i| s.design.parts[i].name)
}

/// In a world that somebody else steps, on the chart that the ship is on. It flies
/// on by [`Flight::controls`] in the time of that world, also when it has left
/// the ground far behind.
impl oxel_ground::Guest for Flight {
    fn at(&self) -> oxel_ground::Location {
        let mut at = self.floor().unwrap_or(self.pose().place);
        at.local[1] = 0.;
        at.on(0)
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: oxel_ground::Location, dt: f64) {
        let controls = self.controls;
        self.tick(&controls, Some((ground, origin)), dt);
        self.look();
    }
}
