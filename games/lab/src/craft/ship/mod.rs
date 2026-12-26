//! The ships of `oxel-space`: a lander that stands on a meadow, and the same
//! on the booster that lifts it into an orbit. Their flight is all there. Here
//! they get hands, a place on the map and dials.
mod aloft;
mod ground;
mod home;
mod hull;
mod look;

use super::{
    Camera, Card, Craft, Helm, Shape, Shown,
    bumps::{Mover, Moves},
};
pub use aloft::Aloft;
use egui::Key;
use glam::{DQuat, DVec3};
use ground::Below;
pub use ground::Move;
use home::HOME;
pub use home::prepare;
use look::{Piece, pieces, places};
use oxel_bodies::Bodies;
use oxel_ground::{
    Domain, Ground, Guest, Location,
    burn::blast::Blast,
    systems::{Body, Look, Port, Push, Slot, Time, pieces::Pieces},
};
use oxel_ground_render::{Flame, Part, SolidVertex};
use oxel_space::{
    Auto, Bubble, CREEP, Controls, Design, Flight, Free, Instruments, Jet, Kind, News, Nose, Pose,
    Power, Set, Ship, VACUUM, compass,
};
use std::{
    collections::VecDeque,
    sync::{Arc, LazyLock},
};

const KEYS: &[Key] = &[
    Key::ShiftLeft,
    Key::Z,
    Key::X,
    Key::T,
    Key::N,
    Key::G,
    Key::B,
    Key::Q,
    Key::Period,
    Key::Comma,
    Key::Y,
    Key::Backspace,
];
const HELP: &[(&str, &str)] = &[
    ("Up, down (or throttle)", "Space    Shift"),
    ("Spin left, right", "Z    X"),
    ("Hover or rocket", "T"),
    ("Nose holds a marker", "N"),
    ("Autopilot: orbit, land", "Q"),
    ("Drop a stage, legs", "B    G"),
    ("Faster, slower time", ".    ,"),
    ("Fill tanks, engines off", "Y    Back"),
];
pub const LANDER: Card = Card {
    key: "lander",
    label: "Ship",
    stick: ["Lean ahead, back", "Lean aside", "Up"],
    keys: KEYS,
    help: HELP,
    camera: Camera {
        range: 24.,
        lift: 3.6,
        behind: false,
    },
    reach: 10.5,
    only: Some("lake"),
    build: || Box::new(Vessel::new(&LANDER_MADE)),
    shapes: || shapes(&LANDER_MADE),
    hooks: &[],
};
pub const ROCKET: Card = Card {
    key: "rocket",
    label: "Rocket",
    camera: Camera {
        range: 62.,
        lift: -4.,
        behind: false,
    },
    build: || Box::new(Vessel::new(&ROCKET_MADE)),
    shapes: || shapes(&ROCKET_MADE),
    ..LANDER
};

/// In a round orbit with full tanks. Whoever has the autopilot land it at once
/// comes down in the desert 150 km before the map, and 7 km further on for each
/// second that they wait.
pub const ORBITER: Card = Card {
    key: "orbiter",
    label: "Ship in orbit",
    build: || Box::new(Vessel::new(&ORBITER_MADE)),
    shapes: || shapes(&ORBITER_MADE),
    ..LANDER
};
/// How high that is, m, and how far before the map, rad.
const ORBIT: f64 = 200e3;
const BEFORE: f64 = 0.3677;

/// A design with its picture.
struct Made {
    key: &'static str,
    /// It does not stand at its berth.
    aloft: bool,
    design: Arc<Design>,
    pieces: Vec<Piece>,
}
impl Made {
    fn new(key: &'static str, design: Design) -> Self {
        Self {
            key,
            aloft: false,
            pieces: pieces(&design),
            design: Arc::new(design),
        }
    }
}
static LANDER_MADE: LazyLock<Made> = LazyLock::new(|| {
    let mut d = Design::lander();
    // Its legs are made for the Moon. Here they bear 45 t of the 130 t when full.
    for s in &mut d.stores[..2] {
        s.begins = 0.15;
    }
    Made::new("lander", d)
});
static ORBITER_MADE: LazyLock<Made> = LazyLock::new(|| Made {
    aloft: true,
    ..Made::new("orbiter", Design::lander())
});
static ROCKET_MADE: LazyLock<Made> = LazyLock::new(|| Made::new("rocket", Design::on_booster()));

fn shapes(made: &Made) -> Vec<Shape> {
    let vertex = |c: &oxel_boat::look::Corner| SolidVertex {
        position: c.position,
        normal: c.normal,
        colour: c.colour,
        rough: c.rough,
        metal: c.metal,
        glow: c.glow,
    };
    let shape = |p: &Piece| Shape {
        corners: p.shape.corners.iter().map(vertex).collect(),
        indices: p.shape.triangles.clone(),
        lid: false,
    };
    made.pieces.iter().map(shape).collect()
}

/// Everything that the panel and the picture want to know of a flight.
#[derive(Clone, Debug)]
pub struct Dials {
    pub i: Instruments,
    /// The chart that it is shown on, and when that is.
    pub chart: u32,
    pub time: Time,
    /// The chart of the ground that everything stands on, and whether it is too
    /// far below to be seen.
    pub ground: u32,
    pub away: bool,
    /// From the middle of the planet to its sea, m, and its pull here, m/s².
    pub radius: f64,
    pub gravity: f64,
    pub nose: Nose,
    pub auto: bool,
    /// N now, and N of all engines that could push at once.
    pub thrust: [f64; 2],
    /// kg that those engines can burn, and the share of what they had when full.
    pub fuel: [f64; 2],
    /// Weight here, N.
    pub weight: f64,
    pub tilt: f64,
    pub legs: bool,
    pub stages: usize,
    /// It stands, and its door may open.
    pub stands: bool,
    pub about: &'static str,
    pub warp: f64,
    /// What happened last, newest at the end, and how long ago, s.
    pub said: Vec<(String, f64)>,
}

/// Share of the gas by weight that is soot. Methane burns nearly clean.
const SOOT: f64 = 0.02;
/// A jet of a ship that lies so, as others in the world meet it.
fn blast(pose: &Pose, jet: Jet) -> Blast {
    Blast {
        from: pose.place.on(0).translated((pose.turn * jet.at).to_array()),
        way: (pose.turn * jet.way).to_array(),
        plume: jet.plume,
    }
}
/// The number that the glow before it has among its flames, after all of its parts.
const SHOCK: usize = usize::MAX;
/// Metres over the land from which nobody sees what lies on it.
const FAR: f64 = 8000.;
const TOUCHED: &str = "Touched down";
/// How fast time may be asked to run.
const WARPS: [f64; 9] = [1., 2., 4., 10., 50., 100., 1_000., 10_000., 100_000.];
/// m/s with which the assistant climbs at most, and by how much more it does
/// for each second that the key is down.
const CLIMB: f64 = 60.;
const EAGER: f64 = 8.;

struct Vessel {
    made: &'static Made,
    flight: Option<Box<Flight>>,
    berth: (Location, f64),
    placed: u64,
    hands: Controls,
    assisted: bool,
    /// It has been told to leave the ground and has not come back yet.
    aloft: bool,
    throttle: f64,
    climb: f64,
    nose: usize,
    auto: Option<Auto>,
    warp: usize,
    said: VecDeque<(String, Time)>,
    below: Below,
    /// Where the ground reads what its engines blow, on the map and elsewhere.
    blasts: Vec<(Port<Look<Blast>>, Slot)>,
    /// What is solid of it and of what fell off.
    hulls: Vec<hull::Kept>,
}
const NOSES: [Nose; 5] = [Nose::Free, Nose::Ahead, Nose::Back, Nose::Up, Nose::Down];

impl Vessel {
    fn new(made: &'static Made) -> Self {
        Self {
            made,
            flight: None,
            berth: (Location::ZERO, 0.),
            placed: 0,
            hands: Controls::default(),
            assisted: true,
            aloft: false,
            throttle: 0.,
            climb: 0.,
            nose: 0,
            auto: None,
            warp: 0,
            said: VecDeque::new(),
            below: Below::home(),
            blasts: vec![],
            hulls: vec![],
        }
    }
    fn say(&mut self, what: impl Into<String>) {
        let now = self.flight.as_ref().map_or(Time(0), |f| f.time);
        self.said.push_back((what.into(), now));
        while self.said.len() > 4 {
            self.said.pop_front();
        }
    }
    /// Whether it is in reach of the ground of this world.
    fn is_near(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| self.below.holds(f))
    }
    /// Whether that was said a moment ago.
    fn touched(&self) -> bool {
        let now = self.flight.as_ref().map_or(Time(0), |f| f.time);
        self.said
            .iter()
            .any(|(what, when)| what.starts_with(TOUCHED) && Time(now.0 - when.0).seconds() < 4.)
    }
    fn hear(&mut self, news: Vec<News>) {
        let afloat = self.flight.as_ref().is_some_and(|f| f.ship.afloat);
        for n in news {
            self.say(match n {
                // Its feet as it settles, and those after the first.
                News::Touched { down, .. } if down < 0.3 || self.touched() => continue,
                News::Touched { down, .. } if afloat && down > 4. => {
                    format!("{TOUCHED} on water with {down:.1} m/s, as hard as ground")
                }
                News::Touched { down, along } => {
                    format!("{TOUCHED} with {down:.1} m/s, {along:.1} aside")
                }
                News::Landed => "Landed".into(),
                News::Lost(part) => format!("Lost: {part}"),
                News::Dropped(part) => format!("Dropped: {part}"),
                News::Fell(part) => format!("Out of sight: {part}"),
                News::Sank => "It sank. R brings a new one".into(),
                News::Around(planet) => format!("Around {planet}"),
            });
        }
    }
    /// The keys that act once.
    fn press(&mut self, helm: &Helm) {
        let tap = |k| helm.tapped.has(k);
        let Some(f) = &mut self.flight else { return };
        let (booster, stands) = (has(&f.ship, Set::Booster), stands(f));
        if tap(Key::T) {
            (self.assisted, self.aloft) = (!self.assisted, !stands);
            (self.climb, self.nose, self.auto) = (0., 0, None);
            let [now, most] = [
                f.ship.thrust(),
                f.ship.strength(
                    if booster { Set::Booster } else { Set::Main },
                    f.ship.outside,
                )[0],
            ];
            self.throttle = if stands {
                0.
            } else {
                (now / most.max(1.)).min(1.)
            };
        }
        if tap(Key::N) {
            (self.nose, self.assisted, self.auto) = ((self.nose + 1) % NOSES.len(), false, None);
        }
        if tap(Key::G) {
            let out = f.ship.legs.iter().any(|l| l.want > 0.5);
            f.legs(!out);
        }
        if tap(Key::B) {
            f.stage();
        }
        if tap(Key::Backspace) {
            (self.throttle, self.climb, self.auto, self.assisted) = (0., 0., None, false);
        }
        if tap(Key::Q) {
            self.auto = match self.auto {
                Some(_) => None,
                None if booster => Some(Auto::launch(90_f64.to_radians(), 180e3)),
                None if !stands => Some(Auto::land()),
                None => None,
            };
            (self.throttle, self.climb, self.nose) = (0., 0., 0);
        }
        self.warp = (self.warp + usize::from(tap(Key::Period)))
            .min(WARPS.len() - 1)
            .saturating_sub(usize::from(tap(Key::Comma)));
        if tap(Key::Y) {
            let aloft = matches!(f.bubble(), Bubble::Free { .. });
            if stands || aloft {
                f.refill();
                // On the ground no more than it can lift.
                let most = if aloft || booster {
                    1.
                } else {
                    self.made.design.stores[0].begins
                };
                for (k, s) in f.ship.stores[..2].iter_mut().zip(&f.ship.design.stores) {
                    k.liquid = k.liquid.min(s.full * most);
                }
                self.say("Tanks filled");
            }
        }
    }
    /// What the pilot asks for in this tick of `dt` seconds.
    fn pilot(&mut self, helm: Option<&Helm>, dt: f64) {
        let Some(f) = &mut self.flight else { return };
        f.warp = 1.;
        let Some(helm) = helm else {
            // Whoever gets out leaves it standing with all engines off.
            (self.hands, f.nose, f.pilot.power) = (Controls::default(), Nose::Hover, Power::Off);
            return;
        };
        let held = |k| f64::from(u8::from(helm.held.has(k)));
        let up = f64::from(u8::from(helm.controls.brake)) - held(Key::ShiftLeft);
        self.hands = Controls {
            turn: DVec3::new(
                helm.controls.throttle,
                held(Key::Z) - held(Key::X),
                -helm.controls.steer,
            ),
            shift: DVec3::ZERO,
        };
        let (height, booster) = (f.instruments().height, has(&f.ship, Set::Booster));
        let wish = WARPS[self.warp];
        if let Some(auto) = &mut self.auto {
            // A hand on the stick takes over.
            if self.hands != Controls::default() || up != 0. || auto.done() {
                let landed = auto.done() && !matches!(f.bubble(), Bubble::Free { .. });
                (self.auto, self.assisted, self.aloft) = (None, landed, false);
                if !landed {
                    self.nose = 1;
                }
            } else {
                auto.warp = wish;
                self.hands = auto.fly(f);
                if f.warp <= 1. && height > 500. {
                    f.warp = wish.min(4.);
                }
                return;
            }
        }
        f.warp = wish;
        if self.assisted && !booster {
            self.aloft = up > 0. || self.aloft && !stands(f);
            self.climb = if up > 0. {
                (self.climb + EAGER * dt).clamp(2., CLIMB)
            } else if up < 0. {
                (self.climb - EAGER * dt).clamp(-CLIMB, -1.2)
            } else {
                0.
            };
            // Five seconds above the ground, and gently at the end.
            let slow = (height / 4.).clamp(1.2, CLIMB);
            f.nose = Nose::Hover;
            f.pilot.creep = (0.15 * height).clamp(CREEP, 60.);
            f.pilot.power = if self.aloft {
                Power::Climb(self.climb.max(-slow))
            } else {
                Power::Off
            };
        } else {
            self.throttle = (self.throttle + 0.5 * up * dt).clamp(0., 1.);
            f.nose = NOSES[self.nose];
            let set = if booster { Set::Booster } else { Set::Main };
            f.pilot.power = if self.throttle > 0. {
                Power::Share(set, self.throttle)
            } else {
                Power::Off
            };
        }
    }
    fn flames(&self, f: &Flight, world: &Domain) -> Vec<(usize, Flame)> {
        let pose = f.pose();
        let planet = f.sky.planet(f.about());
        let air = planet
            .air
            .as_ref()
            .map_or(VACUUM, |a| a.at(pose.place.local[1]));
        let over_land = pose.place.chart == self.below.here.chart;
        let place = |own: DVec3| pose.place.on(0).translated((pose.turn * own).to_array());
        let flame =
            |at: Location, way: DVec3, exit: f64, light: oxel_ground::burn::flame::Flame| {
                let single = |v: [f64; 3]| v.map(|v| v as f32);
                let below = || {
                    let ground = world.sample(at);
                    ((at.local[1] - ground.height - ground.water).max(0.1) / -way.y) as f32
                };
                Flame {
                    at,
                    way: way.to_array(),
                    exit: exit as f32,
                    width: light.width as f32,
                    length: light.length as f32,
                    opens: light.opens as f32,
                    cell: light.cell as f32,
                    uneven: light.uneven.clamp(-2., 4.) as f32,
                    ground: if over_land && way.y < -0.5 && light.bow == 0. {
                        below()
                    } else {
                        0.
                    },
                    bow: light.bow as f32,
                    mouth: single(light.mouth),
                    body: single(light.body),
                    spots: single(light.spots),
                    tail: single(light.tail),
                }
            };
        let jet = |jet: Jet| {
            let motor = f
                .ship
                .motors
                .iter()
                .find(|m| m.part == jet.part)
                .expect("a jet has a motor");
            let light = jet.plume.flame(
                &motor.engine.gas,
                &air,
                SOOT,
                if air.pressure > 0. { 0.232 } else { 0. },
            );
            (
                jet.part,
                flame(place(jet.at), pose.turn * jet.way, jet.plume.exit, light),
            )
        };
        let mut all: Vec<_> = f.ship.jets().map(jet).collect();
        // The air that it pushes together glows before the side that comes first, over
        // which it stands by about a seventh of the width (a guess for a flat face).
        let speed = f.fixed().1.length();
        let width = f.ship.design.width;
        let light = oxel_ground::burn::flame::pushed(&air, speed, width);
        if light.length > 0. {
            let way = planet.globe.axes(pose.place).inverse() * f.fixed().1 / speed;
            let (own, middle) = (pose.turn.inverse() * way, f.ship.weighed.centre);
            let skin = f.ship.design.skin.iter().filter(|k| f.ship.has[k.part]);
            let front = skin.map(|k| (k.at - middle).dot(own)).fold(0., f64::max);
            all.push((
                SHOCK,
                flame(
                    place(middle + own * (front + 0.15 * width)),
                    -way,
                    width,
                    light,
                ),
            ));
        }
        all
    }
    fn dials(&self, f: &Flight) -> Dials {
        let i = f.instruments();
        let booster = has(&f.ship, Set::Booster);
        let set = if booster { Set::Booster } else { Set::Main };
        let most = f.ship.strength(set, f.ship.outside)[0];
        let from = f.ship.design.parts.iter().find_map(|p| match p.kind {
            Kind::Motor(m) if m.set == set => Some(m.from),
            _ => None,
        });
        let from = from.unwrap_or_default();
        let (left, full) = (
            f.ship.fuel(from),
            from.iter()
                .map(|&k| f.ship.design.stores[k].full)
                .sum::<f64>(),
        );
        let planet = f.sky.planet(i.about);
        let chart = f.pose().place.chart;
        let gravity = planet.weight(f.fixed().0).length();
        Dials {
            chart,
            time: f.time,
            ground: self.below.here.chart,
            away: chart != self.below.here.chart || i.height > FAR,
            nose: f.nose,
            auto: self.auto.is_some(),
            thrust: [f.ship.thrust(), most],
            fuel: [left, left / full.max(1.)],
            weight: f.ship.weighed.mass * gravity,
            gravity,
            radius: planet.globe.shape.point(DVec3::Y, 0.).length(),
            tilt: i.up.y.clamp(-1., 1.).acos(),
            legs: f
                .ship
                .legs
                .iter()
                .any(|l| f.ship.has[l.part] && l.want > 0.5),
            stages: f.ship.stages(),
            stands: stands(f),
            about: planet.name,
            warp: WARPS[self.warp],
            said: self
                .said
                .iter()
                .map(|(what, when)| (what.clone(), Time(f.time.0 - when.0).seconds()))
                .collect(),
            i,
        }
    }
}

/// On its way east towards the map.
fn orbiting(design: Arc<Design>) -> Flight {
    let sky = &HOME.sky;
    let about = sky.owner(HOME.chart.id).expect("the map lies on a planet");
    let planet = sky.planet(about);
    let (up, turn) = (HOME.chart.cell([0, 0]), planet.turn(HOME.morning, 0.));
    let p = turn * planet.shape().point(up, ORBIT);
    let v = turn * (compass(up) * DVec3::X) * (planet.gm / p.length()).sqrt();
    let back = DQuat::from_axis_angle(p.cross(v).normalize(), -BEFORE);
    Flight::flying(
        sky.clone(),
        design,
        HOME.morning,
        Free {
            about,
            p: back * p,
            v: back * v,
        },
    )
}
fn has(ship: &Ship, set: Set) -> bool {
    ship.motors.iter().any(|m| m.set == set && ship.has[m.part])
}
/// It stands on the ground with its engines off.
fn stands(f: &Flight) -> bool {
    !f.sunk()
        && (f.ship.asleep
            || (f.ship.afloat && f.fixed().1.length() < 2.
                || f.ship.legs.iter().any(|l| l.load > 0.)
                || f.ship.lies())
                && f.ship.thrust() < 1.)
}

impl Craft for Vessel {
    fn launch(&mut self, world: &mut Domain, _: &Bodies) {
        let mut look = Look::default();
        let slot = look.enter(vec![Blast::default()]);
        let name = self.made.key;
        let port = world.graph_mut().port(format!("{name} blasts"), "N", look);
        world.raise_dust(name, &port, slot);
        // The last ground away from the map is gone.
        self.blasts.truncate(1);
        self.blasts.push((port, slot));
    }
    fn act(&mut self, world: &mut Domain, _: f64) {
        let near = self.is_near();
        let (Some((port, slot)), Some(f)) = (
            self.blasts.get(usize::from(!self.below.here.map)),
            &self.flight,
        ) else {
            return;
        };
        let pose = f.pose();
        let blast = |jet| blast(&pose, jet);
        let mut jets: Vec<Blast> = f.ship.jets().filter(|_| near).map(blast).collect();
        if jets.is_empty() {
            jets.push(Blast::default());
        }
        if world.graph().look(port).last(*slot) != Some(&jets[..]) {
            world.graph_mut().edit(port).set(*slot, jets);
        }
    }
    fn place(&mut self, world: &mut Domain, place: Location, heading: f64) {
        self.berth = (place, heading);
        (self.auto, self.assisted, self.aloft) = (None, !self.made.aloft, false);
        (self.throttle, self.climb, self.nose, self.warp) = (0., 0., 0, 0);
        self.below = Below::home();
        self.said.clear();
        if HOME.rough {
            self.said.push_back((
                "The planet is still being made. Its coasts and mountains come with the next start"
                    .into(),
                HOME.morning,
            ));
        }
        self.placed += 1;
        if self.made.aloft {
            self.flight = Some(Box::new(orbiting(self.made.design.clone())));
            return;
        }
        let mut f = Flight::standing(
            HOME.sky.clone(),
            self.made.design.clone(),
            HOME.morning,
            place.on(HOME.chart.id),
            heading,
        );
        // As the ground is now, with what somebody dug or filled there.
        let q = DQuat::from_rotation_y(heading);
        let feet = f.ship.legs.iter().map(|l| {
            let foot = f.ship.foot(l);
            let [x, _, z] = (q * foot).to_array();
            world.sample(place.translated([x, 0., z])).height - foot.y
        });
        let height = feet.fold(f64::NEG_INFINITY, f64::max);
        f.ship.put(DVec3::ZERO, DVec3::Y * height, q);
        self.flight = Some(Box::new(f));
    }
    /// A new one from the works stands where the first one stood.
    fn recover(&mut self, world: &mut Domain, _: Location, _: f64) {
        let (place, heading) = self.berth;
        self.place(world, place, heading);
    }
    fn steer(&mut self, helm: Option<&Helm>, dt: f64) {
        if let Some(helm) = helm {
            self.press(helm);
        }
        self.pilot(helm, dt);
    }
    fn moves(&mut self) -> Moves<'_> {
        if self.is_near() {
            Moves::Itself(self)
        } else {
            Moves::Away
        }
    }
    fn change(&mut self) -> Option<Move> {
        self.below.change(self.flight.as_ref()?)
    }
    fn alone(&mut self, dt: f64) {
        let hands = self.hands;
        if let Some(f) = &mut self.flight {
            let news = f.steps(&hands, dt, |f, _, dt| f.tick(&hands, None, dt));
            self.hear(news);
        }
    }
    fn show(&self, world: &Domain) -> Shown {
        let card = Card::find(self.made.key).expect("in the fleet");
        let Some(f) = &self.flight else {
            return Shown::new(card, self.berth.0);
        };
        let mut parts = vec![];
        for ship in std::iter::once(&f.ship).chain(f.others()) {
            let pose = f.pose_of(ship);
            let origin = pose.place.on(0);
            parts.extend(
                places(&self.made.pieces, ship).map(|(shape, at, turn)| Part {
                    key: 0,
                    shape,
                    at: origin.translated((pose.turn * at).to_array()),
                    turn: (pose.turn * turn).to_array(),
                }),
            );
        }
        let pose = f.pose();
        let axes = f.sky.planet(f.about()).globe.axes(pose.place);
        Shown {
            turn: pose.turn.to_array(),
            velocity: (axes.inverse() * f.fixed().1).to_array(),
            placed: self.placed,
            parts,
            flight: Some(Arc::new(self.dials(f))),
            flames: self.flames(f, world),
            blasts: f.ship.jets().map(|jet| blast(&pose, jet)).collect(),
            ..Shown::new(card, pose.place.on(0))
        }
    }
}
impl Guest for Vessel {
    fn at(&self) -> Location {
        let mut place = self
            .flight
            .as_ref()
            .map_or(self.berth.0, |f| f.pose().place.on(0));
        place.local[1] = 0.;
        place
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        let hands = self.hands;
        let Some(f) = &mut self.flight else { return };
        // The ground goes on at its own pace, and whoever stands on it too.
        if f.floor().is_some() {
            f.warp = 1.;
        }
        let news = f.steps(&hands, dt, |f, _, dt| {
            f.tick(&hands, Some((&mut *ground, origin)), dt)
        });
        self.hear(news);
    }
}
impl Mover for Vessel {
    fn solid(&mut self) -> Vec<(Body, Pieces)> {
        let Some(f) = &self.flight else { return vec![] };
        self.hulls.resize_with(f.pieces().count(), Default::default);
        let one = |(ship, hull): (&Ship, &mut hull::Kept)| {
            // This world has one chart and does not name it.
            let body = f.body_of(ship);
            (
                Body {
                    at: body.at.on(0),
                    ..body
                },
                hull.of(ship),
            )
        };
        f.pieces().zip(&mut self.hulls).map(one).collect()
    }
    fn shove(&mut self, which: usize, push: Push) {
        if let Some(f) = &mut self.flight {
            f.shove(which, push.six);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{
        craft::FLEET,
        field::{Command, Field, Orders},
    };
    use oxel_ground::systems::TICK;
    use oxel_ground::{Wind, systems::clock::Simulation};

    struct Hands {
        field: Field,
        orders: Orders,
    }
    impl Hands {
        fn on(site: &str, craft: &str) -> Self {
            let map = crate::maps::find("lake").unwrap();
            let field = Field::new(map, map.site(Some(site)).unwrap(), 42, Card::find(craft));
            let orders = Orders {
                observer: None,
                rain: 0.,
                temperature: 17.,
                wind: Wind::default(),
                passes: None,
                tide: false,
                stroke: None,
                helm: Helm::default(),
                paused: false,
                tuning: false,
                radius_m: 300.,
                detail: 1,
            };
            Self { field, orders }
        }
        /// Hold these for so many seconds.
        fn hold(&mut self, seconds: f64, up: bool, ahead: f64, keys: &[Key]) -> Dials {
            self.orders.helm = Helm {
                held: keys.iter().copied().collect(),
                ..Default::default()
            };
            (
                self.orders.helm.controls.brake,
                self.orders.helm.controls.throttle,
            ) = (up, ahead);
            self.field.command(vec![Command::Orders(self.orders)]);
            (0..(seconds / TICK).round() as usize).for_each(|_| assert!(self.field.step(TICK)));
            self.dials()
        }
        fn tap(&mut self, key: Key) {
            let helm = Helm {
                tapped: [key].into_iter().collect(),
                ..Default::default()
            };
            self.field.command(vec![Command::Tap(helm)]);
        }
        fn hold_on_foot(&mut self, seconds: f64, ahead: f64) {
            self.orders.helm = Helm::default();
            self.orders.helm.controls.throttle = ahead;
            self.field.command(vec![Command::Orders(self.orders)]);
            (0..(seconds / TICK).round() as usize).for_each(|_| assert!(self.field.step(TICK)));
        }
        fn on_foot(&mut self) -> Location {
            let report = self.field.state();
            assert!(report.crafts[report.helm].card.is_person());
            report.crafts[report.helm].at
        }
        fn dials(&mut self) -> Dials {
            let report = self.field.state();
            Dials::clone(
                report.crafts[report.helm]
                    .flight
                    .as_ref()
                    .expect("in the ship"),
            )
        }
    }

    #[test]
    fn a_lander_stands_rises_hovers_moves_and_lands() {
        let mut h = Hands::on("meadow", "lander");
        let still = h.hold(4., false, 0., &[]);
        assert!(
            still.stands && still.i.height.abs() < 0.3 && still.tilt < 0.03,
            "{still:?}"
        );
        assert!(
            !still.said.iter().any(|s| s.0.starts_with("Lost")),
            "{:?}",
            still.said
        );
        let meadow = |h: &Hands| {
            h.field
                .world
                .sample(h.field.report.site.crafts().nth(1).unwrap().1)
                .height
        };
        let grass = meadow(&h);
        let up = h.hold(6., true, 0., &[]);
        assert!(meadow(&h) < grass, "its jets raise no dust");
        let haze = h
            .field
            .world
            .particles()
            .iter()
            .filter(|p| p.solid_count == 0.)
            .count();
        assert!(haze > 500, "{haze} clouds of dust");
        assert!(
            !up.stands
                && up.i.climb > 5.
                && !h.field.report.crafts[h.field.report.helm].flames.is_empty(),
            "{up:?}"
        );
        // Nobody gets out up there.
        h.field.command(vec![Command::Enter(&FLEET[1])]);
        let hangs = h.hold(12., false, 0., &[]);
        assert!(
            hangs.i.climb.abs() < 0.3 && hangs.i.height > 10.,
            "{hangs:?}"
        );
        let along = h.hold(5., false, 1., &[]);
        assert!(along.i.over[1] > 1.5, "{along:?}");
        h.hold(12., false, 0., &[]);
        let down = h.hold(40., false, 0., &[Key::ShiftLeft]);
        assert!(
            down.stands && down.tilt < 0.15 && down.i.climb.abs() < 0.1,
            "{down:?}"
        );
        assert!(
            !down.said.iter().any(|s| s.0.starts_with("Lost")),
            "{:?}",
            down.said
        );
        h.field.command(vec![Command::Enter(&FLEET[1])]);
        h.field.step(TICK);
        let report = h.field.state();
        assert!(report.crafts[report.helm].card.is_person());
    }

    #[test]
    fn the_rocket_flies_itself_into_an_orbit_and_the_land_stays_where_it_was() {
        let mut h = Hands::on("pad", "rocket");
        h.hold(2., false, 0., &[]);
        (0..2).for_each(|_| h.tap(Key::Period));
        h.tap(Key::Q);
        let up = h.hold(30., false, 0., &[]);
        assert!(up.auto && up.i.climb > 20. && up.i.height > 200., "{up:?}");
        for _ in 0..70 {
            let now = h.hold(10., false, 0., &[]);
            if !now.auto {
                assert!(now.i.orbit.low - now.radius > 100e3, "{now:?}");
                return;
            }
        }
        panic!("still climbing: {:?}", h.dials());
    }

    #[test]
    fn from_orbit_it_lands_somewhere_else_and_somebody_walks_there() {
        let mut h = Hands::on("meadow", "orbiter");
        let start = h.hold(0.1, false, 0., &[]);
        assert!(
            start.away && start.i.orbit.low - start.radius > 150e3,
            "{start:?}"
        );
        // Where it comes down if it waits so many seconds, and whether that is dry
        // for some km around on the planet as it is made now.
        let planet = HOME.sky.planet(start.i.about);
        let (relief, up) = (planet.relief.as_ref().unwrap(), HOME.chart.cell([0, 0]));
        let dry = |km: f64| {
            let land = relief
                .column((up + compass(up) * DVec3::X * (km * 1e3 / start.radius)).normalize());
            land.water_level.is_none_or(|l| l < land.height)
        };
        let after = (0..25)
            .map(f64::from)
            .find(|s| (-8..=8).all(|d| dry(-150. + 7.3 * s + f64::from(d))))
            .expect("a dry way to the map");
        h.hold(after, false, 0., &[]);
        (0..4).for_each(|_| h.tap(Key::Period));
        h.tap(Key::Q);
        let mut down = h.hold(10., false, 0., &[]);
        for _ in 0..110 {
            if down.stands {
                break;
            }
            down = h.hold(5., false, 0., &[]);
        }
        assert!(
            down.stands && !down.away && down.ground == down.chart,
            "{down:?}"
        );
        assert!(
            h.field.report.crafts.len() == 1,
            "everything else stays on the map"
        );
        h.field.command(vec![Command::Enter(&FLEET[1])]);
        h.hold_on_foot(1., 0.);
        let from = h.on_foot();
        h.hold_on_foot(4., 1.);
        let to = h.on_foot();
        let [x, y, z] = to.relative_to(from);
        assert!(
            x.hypot(z) > 2. && y.abs() < 3.,
            "walked {x:.1} {y:.1} {z:.1}"
        );
        assert!(
            (h.field.world.sample(to).height - to.local[1]).abs() < 1.5,
            "above {}",
            h.field.world.sample(to).height
        );
        // Home again, with everything as it was left.
        h.field.command(vec![Command::Enter(&ORBITER)]);
        h.hold(0.2, false, 0., &[]);
        h.field.command(vec![Command::Rescue]);
        h.hold(0.2, false, 0., &[]);
        assert!(h.field.world.has_pickup() && h.field.report.crafts.len() > 1);
    }

    #[test]
    fn a_ship_is_only_where_a_planet_is() {
        let map = crate::maps::find("divide").unwrap();
        let mut field = Field::new(map, &map.sites[0], 42, Some(&LANDER));
        assert!(field.state().crafts.iter().all(|c| c.card != &LANDER));
    }
}
