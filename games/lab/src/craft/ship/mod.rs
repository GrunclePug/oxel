//! The ships of `oxel-space`: a lander that stands on a meadow, and the same
//! on the booster that lifts it into an orbit. Their flight is all there. Here
//! they get hands, a place on the map and dials.
mod aloft;
mod ground;
pub mod home;
mod hull;

use super::{
    Camera, Card, Craft, Helm, Shape, Shown,
    bumps::{Mover, Moves},
};
pub use aloft::Aloft;
use egui::Key;
use glam::{DQuat, DVec3};
pub use ground::Move;
use ground::{Below, Firm};
use home::Home;
pub use home::prepare;
use oxel_bodies::Bodies;
use oxel_ground::{
    Domain, Ground, Guest, Location,
    burn::{blast::Blast, plume::Plume},
    systems::{
        Body, Look, Port, Push, Slot, Time,
        params::{Params, Tuned},
        pieces::Pieces,
    },
};
use oxel_ground_render::{Flame, Light, Part, SolidVertex};
use oxel_scene_render::space::{Piece, lamps, pieces, places};
use oxel_space::{
    Auto, Bubble, CREEP, Controls, Design, Flight, Free, Instruments, Jet, Kind, Motion, News,
    Nose, PartsParams, Pose, Power, Set, Ship, SpaceParams, VACUUM, compass,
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
    Key::L,
    Key::Backspace,
];
const HELP: &[(&str, &str)] = &[
    ("Down / throttle down", "Shift"),
    ("Spin left, right", "Z    X"),
    ("Hover or rocket", "T"),
    ("Nose holds a marker", "N"),
    ("Autopilot: orbit, land", "Q"),
    ("Drop a stage, legs", "B    G"),
    ("Open, close ramp", "L"),
    ("Faster, slower time", ".    ,"),
    ("Fill tanks, engines off", "Y    Backspace"),
];
pub const LANDER: Card = Card {
    key: "lander",
    label: "Ship",
    stick: ["Lean ahead, back", "Lean aside", "Up / throttle"],
    keys: KEYS,
    help: HELP,
    camera: Camera {
        range: 24.,
        lift: 0.0,
        behind: false,
    },
    eyes: &[],
    reach: 10.5,
    only: Some("lake"),
    build: || Box::new(Vessel::new(&LANDER_MADE)),
    shapes: || shapes(&LANDER_MADE),
    hooks: &[],
    switches: &[],
    bench: false,
};
pub const ROCKET: Card = Card {
    key: "rocket",
    label: "Rocket",
    camera: Camera {
        range: 62.,
        lift: 0.0,
        behind: false,
    },
    eyes: &[],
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
const ORBIT: f64 = 210e3;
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
    let vertex = |c: &oxel_scene_render::space::Corner| SolidVertex {
        position: c.position,
        normal: c.normal,
        colour: c.colour,
        rough: c.rough,
        metal: c.metal,
        glow: c.glow,
        ..Default::default()
    };
    let shape = |p: &Piece| Shape {
        corners: p.shape.corners.iter().map(vertex).collect(),
        indices: p.shape.triangles.clone(),
        ..Default::default()
    };
    made.pieces.iter().map(shape).collect()
}

/// Everything that the panel and the picture want to know of a flight.
#[derive(Clone, Debug)]
pub struct Dials {
    pub i: Instruments,
    /// The planets that it flies between.
    pub home: &'static Home,
    /// The chart that it is shown on, and when that is.
    pub chart: u32,
    pub time: Time,
    /// The chart of the ground that everything stands on, and whether it is too
    /// far below to be seen.
    pub ground: u32,
    pub away: bool,
    /// The ground that belongs to this place is still being made. Far from the
    /// middle of a map that is another one on the same chart.
    pub waits: bool,
    /// From the middle of the planet to its sea, m.
    pub radius: f64,
    pub mass: f64,
    pub has_sea: bool,
    pub nose: Nose,
    pub auto: bool,
    pub auto_phase: Option<&'static str>,
    /// Commanded throttle fraction when in manual/rocket mode.
    pub throttle: Option<f64>,
    /// N now, and N of all engines that could push at once.
    pub thrust: [f64; 2],
    /// kg that those engines can burn, and the share of what they had when full.
    pub fuel: [f64; 2],
    pub tilt: f64,
    /// Ship forward (+Z) compass heading, radians clockwise from North.
    pub heading: f64,
    pub legs: bool,
    pub stages: usize,
    /// It stands with its engines off. Opening the door also requires `!away`
    /// and `!waits`.
    pub stands: bool,
    pub about: &'static str,
    pub warp: f64,
    /// True when ground contact clamped warp to ×1.
    pub ground_capped: bool,
    /// What happened last, newest at the end, and how long ago, s.
    pub said: Vec<(String, f64)>,
}

/// Share of the gas by weight that is soot. Pure methalox burns clean blue-violet.
const SOOT: f64 = 0.0;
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
/// Height over the sea where the air no longer matters, m (Kármán's line).
const ABOVE: f64 = 0.5 * ORBIT;

struct Vessel {
    made: &'static Made,
    home: &'static Home,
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
    /// Player seconds elapsed since launch/placement, for real-time toast aging.
    elapsed: f64,
    said: VecDeque<(String, f64)>,
    below: Below,
    /// Where the ground reads what its engines blow, on the map and elsewhere.
    blasts: Vec<(Port<Look<Blast>>, Slot)>,
    blasts_active: bool,
    wash: Vec<(Port<oxel_ground::Blown>, oxel_ground::Blown)>,
    ground_capped: bool,
    /// Tunable flight, autopilot and ship parameters.
    params: Tuned<SpaceParams>,
    applied_parts: PartsParams,
    fitted: u64,
    /// What is solid of it and of what fell off.
    hulls: Vec<hull::Kept>,
    /// Last flight clock time applied to hull coats, s.
    last_wear_s: Option<f64>,
}
const NOSES: [Nose; 5] = [Nose::Free, Nose::Ahead, Nose::Back, Nose::Up, Nose::Down];

fn current_throttle(f: &Flight, booster: bool, stands: bool) -> f64 {
    if stands {
        return 0.;
    }
    let set = if booster { Set::Booster } else { Set::Main };
    let now = f.ship.thrust();
    let most = f.ship.strength(set, f.ship.outside)[0];
    (now / most.max(1.)).min(1.)
}

fn combine_plume(a: Plume, b: Plume) -> Plume {
    let s = b.flow / (a.flow + b.flow).max(1e-12);
    let mix = |x: f64, y: f64| x + (y - x) * s;
    Plume {
        force: a.force + b.force,
        flow: a.flow + b.flow,
        t0: mix(a.t0, b.t0),
        r: mix(a.r, b.r),
        t: mix(a.t, b.t),
        mach: mix(a.mach, b.mach),
        exit: a.exit.hypot(b.exit),
        throat: a.throat.hypot(b.throat),
        pc: mix(a.pc, b.pc),
        gamma: mix(a.gamma, b.gamma),
    }
}

impl Vessel {
    fn new(made: &'static Made) -> Self {
        let home = home::home();
        Self {
            made,
            home,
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
            elapsed: 0.,
            said: VecDeque::new(),
            below: Below::home(home),
            blasts: vec![],
            blasts_active: false,
            wash: vec![],
            ground_capped: false,
            params: Tuned::new(SpaceParams::default()),
            applied_parts: PartsParams::default(),
            fitted: 0,
            hulls: vec![],
            last_wear_s: None,
        }
    }
    fn sync_params(&mut self) {
        let p = *self.params;
        if let Some(f) = &mut self.flight {
            f.pilot.params = p.pilot;
            f.ship.params = p.ship;
            if p.parts != self.applied_parts {
                f.retune(&self.made.design, p.parts);
                self.applied_parts = p.parts;
            }
        }
        if let Some(auto) = &mut self.auto {
            auto.params = p.auto;
        }
    }
    fn say(&mut self, what: impl Into<String>) {
        self.said.push_back((what.into(), self.elapsed));
        while self.said.len() > 4 {
            self.said.pop_front();
        }
    }
    /// Puts it on the map of a home, or into its orbit.
    fn settle(&mut self, home: &'static Home, world: &Domain, place: Location, heading: f64) {
        self.berth = (place, heading);
        (self.auto, self.assisted, self.aloft) = (None, !self.made.aloft, false);
        (self.throttle, self.climb, self.nose, self.warp) = (0., 0., 0, 0);
        self.elapsed = 0.;
        self.ground_capped = false;
        self.home = home;
        self.below.reset(home);
        self.said.clear();
        if home.rough {
            self.said.push_back((
                "The planet is still being made. Its coasts and mountains come in a moment".into(),
                self.elapsed,
            ));
        }
        self.placed += 1;
        self.applied_parts = PartsParams::default();
        if self.made.aloft {
            self.flight = Some(Box::new(orbiting(home, self.made.design.clone())));
            self.sync_params();
            return;
        }
        let mut f = Flight::standing(
            home.sky.clone(),
            self.made.design.clone(),
            home.morning,
            place.on(home.chart.id),
            heading,
        );
        let has_booster = has(&f.ship, Set::Booster);
        if has_booster {
            // Keep booster feet out and fold the upper lander's legs inside the interstage.
            for leg in &mut f.ship.legs {
                let is_booster_foot = f.ship.design.parts[leg.part].name == "foot";
                let state = f64::from(u8::from(is_booster_foot));
                (leg.out, leg.want) = (state, state);
            }
        } else {
            f.nose = Nose::Hover;
        }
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
        self.sync_params();
    }
    /// The real planet takes the place of the rough one as soon as it is made and
    /// nothing around the ship jumps: on the map, or when it coasts above the air. Else
    /// it waits for one of them. The map stays where it is seen from the ship. Whoever
    /// flies by itself is on its way to a place of the rough one, and counts its time.
    /// Who has left the map for land of the rough one has to come back to the map first.
    fn change_over(&mut self) {
        let waits = self.auto.is_some() || self.below.is_busy() || !self.below.here.map;
        if !self.home.rough || waits {
            return;
        }
        let (Some(real), Some(f)) = (home::real(), &self.flight) else {
            return;
        };
        let (before, over) = (self.home, real.over(self.home));
        let later = |t: Time| Time(real.morning.0 + (t.0 - before.morning.0));
        let time = later(f.time);
        let design = self.made.design.clone();
        let old = &f.ship.at;
        let (next, at) = match f.bubble() {
            _ if !f.others().is_empty() => return,
            Bubble::Ground { stand, .. } if self.is_near() => {
                let pose = f.pose();
                // From the old axes to those of the place where it is now.
                let turn = stand.chart.axes(pose.place).inverse() * stand.axes;
                let origin = DVec3::Y * pose.place.local[1];
                let at = Motion {
                    p: origin + turn * (old.p - f.ship.place(DVec3::ZERO)),
                    v: turn * old.v,
                    q: pose.turn,
                    w: turn * old.w,
                };
                let next = Flight::standing(
                    real.sky.clone(),
                    design,
                    time,
                    pose.place.on(real.chart.id),
                    0.,
                );
                (next, at)
            }
            Bubble::Free { about }
                if Some(about) == before.sky.owner(before.chart.id)
                    && f.instruments().altitude > ABOVE =>
            {
                let [then, now] = [(before, f.time), (real, time)]
                    .map(|(home, t)| home.sky.planet(about).turn(t, 0.));
                let turn = now * over * then.inverse();
                let at = Motion {
                    p: turn * old.p,
                    v: turn * old.v,
                    q: (turn * old.q).normalize(),
                    w: turn * old.w,
                };
                let (p, v) = (at.p, at.v);
                let next = Flight::flying(real.sky.clone(), design, time, Free { about, p, v });
                (next, at)
            }
            _ => return,
        };
        let mut next = next;
        next.go_on(f, at);
        self.flight = Some(Box::new(next));
        self.home = real;
        self.below.reset(real);
        self.sync_params();
        self.said.clear();
        self.say("The planet is made. These are its coasts and mountains");
    }
    /// Whether it is in reach of the ground of this world.
    fn is_near(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| self.below.holds(f))
    }
    /// Whether that was said a moment ago.
    fn touched(&self) -> bool {
        self.said
            .iter()
            .any(|(what, when)| what.starts_with(TOUCHED) && self.elapsed - when < 4.)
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
        let mut msg: Option<&'static str> = None;
        if tap(Key::T) {
            (self.assisted, self.aloft) = (!self.assisted, !stands);
            (self.climb, self.nose, self.auto) = (0., 0, None);
            self.throttle = current_throttle(f, booster, stands);
        }
        if tap(Key::N) {
            if self.assisted {
                self.throttle = current_throttle(f, booster, stands);
            }
            (self.nose, self.assisted, self.auto) = ((self.nose + 1) % NOSES.len(), false, None);
        }
        if tap(Key::G) {
            let out = f.ship.legs.iter().any(|l| l.want > 0.5);
            f.legs(!out);
        }
        if tap(Key::L) {
            let open = f.ship.ramp[1] > 0.5;
            f.ramp(!open);
            msg = Some(if open { "Ramp closing" } else { "Ramp opening" });
        }
        if tap(Key::B) {
            f.stage();
        }
        if tap(Key::Backspace) {
            (self.throttle, self.climb, self.auto, self.aloft) = (0., 0., None, false);
        }
        if tap(Key::Q) {
            match self.auto {
                Some(_) => {
                    self.auto = None;
                    (self.throttle, self.climb, self.nose) = (0., 0., 0);
                }
                None if booster => {
                    let mut auto = Auto::launch(90_f64.to_radians(), 180e3);
                    auto.params = self.params.auto;
                    self.auto = Some(auto);
                    (self.throttle, self.climb, self.nose) = (0., 0., 0);
                }
                None if !stands => {
                    let mut auto = Auto::land();
                    auto.params = self.params.auto;
                    self.auto = Some(auto);
                    (self.throttle, self.climb, self.nose) = (0., 0., 0);
                }
                None => {
                    msg = Some("Lift off first — Q lands in flight");
                }
            }
        }
        self.warp = (self.warp + usize::from(tap(Key::Period)))
            .min(WARPS.len() - 1)
            .saturating_sub(usize::from(tap(Key::Comma)));
        if tap(Key::Y) {
            let aloft = matches!(f.bubble(), Bubble::Free { .. });
            if stands || aloft {
                f.refill();
                let gravity = f.sky.planet(f.about()).weight(f.fixed().0).length();
                // On Earth's ground without a booster, keep tanks within leg limit.
                let capped = !aloft && !booster && gravity > 4.0;
                let base_leg = PartsParams::default().leg_strength;
                let most = if capped {
                    (0.15 * self.params.parts.leg_strength / base_leg).min(1.)
                } else {
                    1.
                };
                for (k, s) in f.ship.stores[..2].iter_mut().zip(&f.ship.design.stores) {
                    k.liquid = k.liquid.min(s.full * most);
                }
                msg = Some(if capped {
                    "Tanks filled (15% Earth leg limit)"
                } else {
                    "Tanks filled"
                });
            }
        }
        if let Some(m) = msg {
            self.say(m);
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
                let hover = !booster
                    && !matches!(f.bubble(), Bubble::Free { .. })
                    && f.instruments().speed < 80.;
                self.auto = None;
                self.nose = 0;
                if hover {
                    self.assisted = true;
                    self.aloft = !stands(f);
                    self.climb = 0.;
                } else {
                    self.throttle = current_throttle(f, booster, stands(f));
                    self.assisted = false;
                    self.aloft = false;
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
        let planet = f.sky.planet(f.about());
        let make_flame = |at: Location,
                          way: DVec3,
                          exit: f64,
                          over_land: bool,
                          light: oxel_ground::burn::flame::Flame| {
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
                disk: light.disk as f32,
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
                seed: 0,
            }
        };
        let mut all = Vec::new();
        for (piece_idx, ship) in f.pieces().enumerate() {
            let pose = f.pose_of(ship);
            let air = planet
                .air
                .as_ref()
                .map_or(VACUUM, |a| a.at(pose.place.local[1]));
            let over_land = pose.place.chart == self.below.here.chart;
            let place = |own: DVec3| pose.place.on(0).translated((pose.turn * own).to_array());
            for jet in ship.jets() {
                let Some(motor) = ship.motors.iter().find(|m| m.part == jet.part) else {
                    continue;
                };
                let light = jet.plume.flame(
                    &motor.engine.gas,
                    &air,
                    SOOT,
                    if air.pressure > 0. { 0.232 } else { 0. },
                );
                all.push((
                    piece_idx * 1024 + jet.part,
                    make_flame(
                        place(jet.at),
                        pose.turn * jet.way,
                        jet.plume.exit,
                        over_land,
                        light,
                    ),
                ));
            }
        }
        // The air that it pushes together glows before the side that comes first, over
        // which it stands by about a seventh of the width (a guess for a flat face).
        let pose = f.pose();
        let air = planet
            .air
            .as_ref()
            .map_or(VACUUM, |a| a.at(pose.place.local[1]));
        let speed = f.fixed().1.length();
        let width = f.ship.design.width;
        let light = oxel_ground::burn::flame::pushed(&air, speed, width);
        if light.length > 0. {
            let way = planet.globe.axes(pose.place).inverse() * f.fixed().1 / speed;
            let (own, middle) = (pose.turn.inverse() * way, f.ship.weighed.centre);
            let skin = f.ship.design.skin.iter().filter(|k| f.ship.has[k.part]);
            let front = skin.map(|k| (k.at - middle).dot(own)).fold(0., f64::max);
            let at = pose
                .place
                .on(0)
                .translated((pose.turn * (middle + own * (front + 0.15 * width))).to_array());
            all.push((SHOCK, make_flame(at, -way, width, false, light)));
        }
        // Whatever else burns, each keeps its eddies.
        for (part, flame) in &mut all {
            flame.seed = *part as u32;
        }
        all
    }
    fn lights(&self, f: &Flight, away: bool) -> Vec<Light> {
        let pose = f.pose();
        let origin = pose.place.on(0);
        lamps(&f.ship, f.instruments().height, away)
            .into_iter()
            .map(|l| {
                let at = origin.translated((pose.turn * l.at).to_array());
                if l.cone > 0. {
                    let way = (pose.turn * l.way).as_vec3().to_array();
                    Light::spot(at, l.light, l.reach, l.size, way, l.cone)
                } else {
                    Light::point(at, l.light, l.reach, l.size)
                }
            })
            .collect()
    }
    fn dials(&self, f: &Flight) -> Dials {
        let mut i = f.instruments();
        if self.ground_capped {
            i.warp = 1.;
            i.limit = oxel_space::Limit::Ground;
        }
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
        let pose = f.pose();
        let chart = pose.place.chart;
        let fixed_p = f.fixed().0;
        let local_r = fixed_p.length() - i.altitude;
        // Match the top compass strip's chart-axis bearing (-Z north, +X east).
        let front = pose.turn * DVec3::Z;
        let aim = if front.x.hypot(front.z) > 0.2 {
            front
        } else {
            pose.turn * DVec3::Y
        };
        let heading = aim.x.atan2(-aim.z).rem_euclid(std::f64::consts::TAU);
        let throttle =
            (self.auto.is_none() && (!self.assisted || booster)).then_some(self.throttle);
        Dials {
            home: self.home,
            chart,
            time: f.time,
            ground: self.below.here.chart,
            away: chart != self.below.here.chart || i.height > FAR,
            waits: self.below.waits(f),
            nose: f.nose,
            auto: self.auto.is_some(),
            auto_phase: self.auto.as_ref().map(Auto::phase),
            throttle,
            thrust: [f.ship.thrust(), most],
            fuel: [left, left / full.max(1.)],
            mass: f.ship.weighed.mass,
            has_sea: planet.relief.as_ref().is_some_and(|r| r.sea().is_some()),
            radius: local_r,
            tilt: i.up.y.clamp(-1., 1.).acos(),
            heading,
            legs: f
                .ship
                .legs
                .iter()
                .any(|l| f.ship.has[l.part] && l.out > 0.5),
            stages: f.ship.stages(),
            stands: stands(f),
            about: planet.name,
            warp: WARPS[self.warp],
            ground_capped: self.ground_capped,
            said: self
                .said
                .iter()
                .map(|(what, when)| (what.clone(), self.elapsed - when))
                .collect(),
            i,
        }
    }
}

/// On its way east towards the map.
fn orbiting(home: &Home, design: Arc<Design>) -> Flight {
    let sky = &home.sky;
    let about = sky.owner(home.chart.id).expect("the map lies on a planet");
    let planet = sky.planet(about);
    let (up, turn) = (home.chart.cell([0, 0]), planet.turn(home.morning, 0.));
    let p = turn * planet.shape().point(up, ORBIT);
    let v = turn * (compass(up) * DVec3::X) * (planet.gm / p.length()).sqrt();
    let back = DQuat::from_axis_angle(p.cross(v).normalize(), -BEFORE);
    Flight::flying(
        sky.clone(),
        design,
        home.morning,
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
        let raised = world.raise_dust(name, &port, slot);
        self.wash.truncate(1);
        self.wash.push((raised, oxel_ground::Blown::default()));
        // The last ground away from the map is gone.
        self.blasts.truncate(1);
        self.blasts.push((port, slot));
        self.blasts_active = false;
    }
    fn blasts(&self) -> Option<(&Port<Look<Blast>>, Slot)> {
        self.blasts.last().map(|(port, slot)| (port, *slot))
    }
    fn act(&mut self, world: &mut Domain, _: f64) {
        let near = self.is_near();
        let (Some((port, slot)), Some(f)) = (
            self.blasts.get(usize::from(!self.below.here.map)),
            &self.flight,
        ) else {
            return;
        };
        let mut combined: Option<(DVec3, DVec3, Plume, f64)> = None;
        if near && f.instruments().height < 90.0 {
            let pose = f.pose();
            for jet in f.ship.jets() {
                if jet.set == Set::Jets || (pose.turn * jet.way).y >= -0.15 {
                    continue;
                }
                let force = jet.plume.force;
                if force <= 0. {
                    continue;
                }
                combined = Some(match combined {
                    None => (jet.at * force, jet.way * force, jet.plume, force),
                    Some((pos_sum, way_sum, plume, total)) => (
                        pos_sum + jet.at * force,
                        way_sum + jet.way * force,
                        combine_plume(plume, jet.plume),
                        total + force,
                    ),
                });
            }
            if let Some((pos_sum, way_sum, plume, total)) = combined {
                let way = (pose.turn * way_sum).normalize_or_zero();
                let jets = vec![Blast {
                    from: pose
                        .place
                        .on(0)
                        .translated((pose.turn * (pos_sum / total)).to_array()),
                    way: way.to_array(),
                    plume,
                }];
                let (raised, before) = &mut self.wash[usize::from(!self.below.here.map)];
                *before = *world.graph().look(raised);
                self.blasts_active = true;
                if world.graph().look(port).last(*slot) != Some(&jets[..]) {
                    world.graph_mut().edit(port).set(*slot, jets);
                }
                return;
            }
        }
        if self.blasts_active {
            self.blasts_active = false;
            world
                .graph_mut()
                .edit(port)
                .set(*slot, vec![Blast::default()]);
        }
    }
    fn place(&mut self, world: &mut Domain, place: Location, heading: f64) {
        world.load_ground_at(place);
        self.settle(home::home(), world, place, heading);
    }
    /// A new one from the works stands where the first one stood.
    fn recover(&mut self, world: &mut Domain, _: Location, _: f64) {
        let (place, heading) = self.berth;
        self.place(world, place, heading);
    }
    fn steer(&mut self, helm: Option<&Helm>, dt: f64) {
        self.elapsed += dt;
        if self.params.news(&mut self.fitted) {
            self.sync_params();
        }
        if let Some(helm) = helm {
            self.press(helm);
        }
        self.change_over();
        self.pilot(helm, dt);
    }
    fn params(&mut self) -> Option<&mut dyn Params> {
        Some(&mut self.params)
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
        self.ground_capped = false;
        let hands = self.hands;
        if let Some(f) = &mut self.flight {
            // It may touch land whose world still comes.
            let mut firm = Firm::of(f);
            let news = f.steps(&hands, dt, |f, place, dt| {
                f.tick(&hands, firm.as_mut().map(|g| g.at(place)), dt)
            });
            self.hear(news);
        }
    }
    fn stir(&self, world: &Domain, dt: f64, sources: &mut Vec<crate::weather::Source>) {
        use crate::weather::Source;
        use oxel_ground::sky::billows::Cargo;
        let Some(f) = &self.flight else { return };
        let pose = f.pose();
        if pose.place.chart != self.below.here.chart {
            return;
        }
        sources.extend(
            f.ship
                .jets()
                .filter(|j| j.plume.force > 0.)
                .map(|jet| crate::weather::exhaust(&blast(&pose, jet))),
        );
        let at = pose
            .place
            .on(0)
            .translated((pose.turn * f.ship.weighed.centre).to_array());
        let radius = 0.5 * f.ship.design.width;
        // The aerodynamic reaction already includes lift and drag, even
        // with the engines off. Neither heat nor water is added by a hull.
        if !f.ship.afloat
            && !f.ship.asleep
            && !f.ship.lies()
            && f.ship.blown[0].length_squared() > 0.
            && (0. ..12_800.).contains(&at.local[1])
        {
            sources.push(Source {
                at,
                radius,
                force: (pose.turn * -f.ship.blown[0]).to_array(),
                heat: 0.,
                vapour: 0.,
                cargo: Cargo::Passage,
            });
        }
        if !self.blasts_active || !self.is_near() || dt <= 0. {
            return;
        }
        let index = usize::from(!self.below.here.map);
        let (raised, before) = &self.wash[index];
        let after = world.graph().look(raised);
        let dust = (after.dust - before.dust).max(0.) / dt;
        let shear = (after.dragged - before.dragged).max(0.) / dt;
        if shear <= 0. && dust <= 0. {
            return;
        }
        let (port, slot) = &self.blasts[index];
        let jets = world.graph().look(port);
        let Some(jet) = jets.last(*slot).and_then(|jets| jets.first()) else {
            return;
        };
        let ground = world.sample(jet.from);
        let height = (jet.from.local[1] - ground.height - ground.water).max(0.);
        let reach = height / (-jet.way[1]).max(0.15);
        let at = jet.from.translated(jet.way.map(|s| s * reach));
        // Only the returning wall flow acts here. The exhaust above
        // has already accounted for the heat and the downward jet.
        let radius = radius.max(jet.plume.exit + 0.15 * reach);
        sources.push(Source::dust(
            at.translated([0., radius, 0.]),
            radius,
            shear,
            dust,
        ));
    }
    fn mark(&mut self, coats: &mut [Option<&mut oxel_coat::Coat>]) {
        let Some(f) = &self.flight else { return };
        let now = f.time.seconds();
        let dt = self
            .last_wear_s
            .replace(now)
            .map_or(0., |prev| (now - prev).max(0.));
        if dt <= 0. {
            return;
        }
        let onset = f64::from(700u16);
        let mut idx = 0;
        for ship in std::iter::once(&f.ship).chain(f.others()) {
            let shown = ship.shown();
            let hot = shown.iter().map(|p| p.heat).fold(0f64, f64::max);
            let jets: Vec<_> = ship.jets().filter(|j| j.plume.force > 0.).collect();
            let pieces = places(&self.made.pieces, ship).count();
            if hot <= onset && jets.is_empty() {
                idx += pieces;
                continue;
            }
            let vel = ship.at.q.inverse() * ship.at.v;
            let windward = vel.normalize_or_zero().as_vec3();
            for (shape, at, turn) in places(&self.made.pieces, ship) {
                let Some(coat) = coats.get_mut(idx).and_then(Option::as_deref_mut) else {
                    idx += 1;
                    continue;
                };
                idx += 1;
                let part_heat = self
                    .made
                    .pieces
                    .get(shape)
                    .and_then(|p| shown.iter().find(|s| s.part == p.part))
                    .map_or(0., |p| p.heat);
                if part_heat > onset {
                    let back = turn.inverse();
                    let into = (back * windward.as_dvec3()).as_vec3().to_array();
                    let temp = part_heat as f32;
                    coat.sear(
                        |_, out| {
                            let face =
                                (out[0] * into[0] + out[1] * into[1] + out[2] * into[2]).max(0.);
                            // Windward faces take full stagnation heat; leeward stays cooler.
                            temp * (0.25 + (1. - 0.25) * face)
                        },
                        dt,
                    );
                }
                if !jets.is_empty() {
                    let back = turn.inverse();
                    let rest = oxel_coat::Motion::default();
                    for jet in &jets {
                        let local = (back * (jet.at - at)).to_array();
                        let mut kg = [0.; oxel_coat::STUFFS];
                        // Trace exhaust carbon proportional to thrust (kg/s * dt).
                        kg[oxel_coat::Stuff::Soot as usize] = 1e-9 * jet.plume.force * dt;
                        let puff = oxel_coat::Puff {
                            at: local,
                            sigma: (2. * jet.plume.exit).max(1.),
                            wind: [0.; 3],
                            kg,
                        };
                        oxel_coat::settle(coat, &rest, &puff, [1., 1., 1.]);
                    }
                }
            }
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
        let com = pose
            .place
            .on(0)
            .translated((pose.turn * f.ship.weighed.centre).to_array());
        let axes = f.sky.planet(f.about()).globe.axes(pose.place);
        let dials = self.dials(f);
        let lights = self.lights(f, dials.away);
        Shown {
            turn: pose.turn.to_array(),
            velocity: (axes.inverse() * f.fixed().1).to_array(),
            placed: self.placed,
            parts,
            flight: Some(Arc::new(dials)),
            flames: self.flames(f, world),
            lights,
            blasts: f.ship.jets().map(|jet| blast(&pose, jet)).collect(),
            ..Shown::new(card, com)
        }
    }
    #[cfg(test)]
    fn set_ground_gate(&mut self, gate: Option<crate::craft::GroundGate>) {
        self.below.gate = gate;
    }
    #[cfg(test)]
    fn ground_busy(&self) -> bool {
        self.below.is_busy()
    }
    #[cfg(test)]
    fn ground_ready(&self) -> bool {
        self.below.is_ready()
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
            self.ground_capped = true;
        } else {
            self.ground_capped = false;
        }
        let news = f.steps(&hands, dt, |f, _, dt| {
            f.tick(&hands, Some((&mut *ground, origin)), dt)
        });
        self.hear(news);
    }
}
impl crate::craft::bumps::OnDeck for Vessel {}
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
        dt: f64,
    }
    impl Hands {
        fn on(site: &str, craft: &str) -> Self {
            Self::on_rate(site, craft, 60)
        }
        fn on_rate(site: &str, craft: &str, hz: u32) -> Self {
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
                tool: oxel_ground::Tool::Drive,
                helm: Helm::default(),
                paused: false,
                tuning: false,
                radius_m: 300.,
                detail: 1,
            };
            Self {
                field,
                orders,
                dt: 1. / f64::from(hz),
            }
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
            (0..(seconds / self.dt).round() as usize)
                .for_each(|_| assert!(self.field.step(self.dt)));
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
            (0..(seconds / self.dt).round() as usize)
                .for_each(|_| assert!(self.field.step(self.dt)));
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
        let air = h.field.report.changes.as_ref().unwrap();
        assert!(
            air.wakes.puffs().any(|p| p.haze() < 0.),
            "no airborne landing dust"
        );
        assert!(
            !air.wakes
                .puffs()
                .any(|p| p.cargo == oxel_ground::sky::billows::Cargo::Passage),
            "the hull opened a lane below cloud base"
        );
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

    /// Far from its middle the map ends on the same chart, and the land of the planet
    /// takes over. Whoever got out before it was there stood on the wrong one.
    #[test]
    fn the_hatch_waits_for_the_ground_past_the_end_of_the_map() {
        let hands = Hands::on("meadow", "lander");
        let (world, meadow) = (&hands.field.world, hands.field.report.site.crafts().nth(1));
        for (out, waits) in [(0., false), (3500., true)] {
            let mut v = Vessel::new(&LANDER_MADE);
            let place = meadow.unwrap().1.translated([out, 0., 0.]);
            v.settle(home::home(), world, place, 0.);
            v.flight.as_mut().unwrap().ship.asleep = true;
            let shown = v.show(world);
            let dials = shown.flight.as_ref().unwrap();
            assert!(dials.stands && !dials.away, "{out} m: {dials:?}");
            assert_eq!((dials.waits, shown.sealed()), (waits, waits), "{out} m");
            v.below.here.map = !waits;
            assert!(
                !v.show(world).sealed(),
                "{out} m: the right ground is there"
            );
        }
    }

    /// It stayed rough until the next start of the game.
    #[test]
    fn a_ship_finds_the_real_planet_as_soon_as_it_is_made() {
        let hands = Hands::on("meadow", "lander");
        let (world, meadow) = (&hands.field.world, hands.field.report.site.crafts().nth(1));
        // The first time on a machine makes it.
        oxel_space::terrain::places::planet().unwrap();
        let real = home::home();
        assert!(!real.rough);
        let sun = |v: &Vessel| {
            let f = v.flight.as_ref().unwrap();
            let planet = f.sky.planet(f.about());
            let point = planet.turn(f.time, 0.) * f.fixed().0;
            let ray = planet.turn(f.time, 0.).inverse() * f.sky.sun(f.about(), point, f.time);
            v.home
                .chart
                .axes(Location::ZERO.on(v.home.chart.id))
                .inverse()
                * ray
        };
        // Neither the ground nor the menu is asked meanwhile.
        let fly = |v: &mut Vessel| (0..90).for_each(|_| v.alone(TICK));
        for (made, high, up) in [
            (&LANDER_MADE, 0., DVec3::ZERO),
            (&LANDER_MADE, 500., DVec3::new(3., 0.5, -2.)),
            (&ORBITER_MADE, 0., DVec3::ZERO),
        ] {
            let sleeps = high == 0. && !made.aloft;
            let start = || {
                let mut v = Vessel::new(made);
                v.settle(&home::ROUGH, world, meadow.unwrap().1, 0.7);
                let f = v.flight.as_mut().unwrap();
                f.ship.at.p.y += high;
                f.ship.at.v += up;
                f.ship.stores[0].liquid *= 0.5;
                if sleeps {
                    f.ship.sleep();
                } else {
                    if high > 0. {
                        f.pilot.power = Power::Climb(0.);
                    }
                    fly(&mut v);
                }
                v
            };
            let (mut v, mut stays) = (start(), start());
            let see = |v: &Vessel| {
                let f = v.flight.as_ref().unwrap();
                let home = v.home;
                let map = home.chart.axes(Location::ZERO.on(home.chart.id)).inverse();
                let way = f.fixed().0 - home.chart.point(Location::ZERO.on(home.chart.id));
                (f.instruments(), map * way, map * f.fixed().1, sun(v))
            };
            let before = see(&v);
            assert!(v.home.rough);
            v.change_over();
            assert!(!v.home.rough && std::ptr::eq(v.home, real));
            let after = see(&v);
            // The Earth is a little flatter there, for an orbit it is somewhat farther.
            let near = if made.aloft { 100. } else { 0.01 };
            assert!((after.1 - before.1).length() < near, "{before:?} {after:?}");
            assert!((after.2 - before.2).length() < if made.aloft { 2. } else { 0.01 });
            assert!((after.0.altitude - before.0.altitude).abs() < near);
            assert_eq!(after.0.fuel, before.0.fuel);
            assert!(after.3.angle_between(before.3) < 0.02, "the sun jumps");
            // It goes on as if nothing had happened.
            let ship = |v: &Vessel| v.flight.as_ref().unwrap().ship.clone();
            assert_eq!(ship(&v).asleep, sleeps);
            if sleeps {
                continue;
            }
            fly(&mut v);
            fly(&mut stays);
            let (there, here) = (ship(&v), ship(&stays));
            assert!(
                (there.at.w - here.at.w).length() < 1e-3,
                "it turns with {:?} instead of {:?}",
                there.at.w,
                here.at.w
            );
            for (a, b) in there.stores.iter().zip(&here.stores) {
                assert!((a.liquid - b.liquid).abs() < 1e-3 * b.liquid.max(1.));
            }
            let [a, b] = [&v, &stays].map(|v| see(v).0);
            assert!((a.climb - b.climb).abs() < if made.aloft { 2. } else { 0.01 });
            assert!((a.altitude - b.altitude).abs() < near.max(0.05));
        }
        // On the ground it asks for the same.
        let mut v = Vessel::new(&LANDER_MADE);
        v.settle(&home::ROUGH, world, meadow.unwrap().1, 0.);
        v.auto = Some(Auto::land());
        v.change_over();
        assert!(v.home.rough);
        // Not while it flies itself, because it is on its way to a place of the rough one.
        let mut v = Vessel::new(&ORBITER_MADE);
        v.settle(&home::ROUGH, world, meadow.unwrap().1, 0.);
        v.auto = Some(Auto::land());
        v.change_over();
        assert!(v.home.rough);
        // Nor when it has set down elsewhere and took off again: the map is put away, and
        // the ship would never find it again.
        v.settle(&home::ROUGH, world, meadow.unwrap().1, 0.);
        v.below.here.map = false;
        v.change_over();
        assert!(v.home.rough && !v.below.here.map);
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

    struct DelayGate {
        state: Arc<(std::sync::Mutex<(usize, bool)>, std::sync::Condvar)>,
    }
    impl DelayGate {
        fn new() -> Self {
            Self {
                state: Arc::new((std::sync::Mutex::new((0, false)), std::sync::Condvar::new())),
            }
        }
        fn hook(&self) -> crate::craft::GroundGate {
            let state = self.state.clone();
            Arc::new(move || {
                let (lock, cv) = &*state;
                let mut guard = lock.lock().unwrap();
                guard.0 += 1;
                cv.notify_all();
                while !guard.1 {
                    guard = cv.wait(guard).unwrap();
                }
            })
        }
        fn entered(&self) -> usize {
            self.state.0.lock().unwrap().0
        }
        fn release(&self) {
            let (lock, cv) = &*self.state;
            let mut guard = lock.lock().unwrap();
            guard.1 = true;
            cv.notify_all();
        }
    }
    impl Drop for DelayGate {
        fn drop(&mut self) {
            self.release();
        }
    }

    struct Handover {
        dials: Dials,
        sim_waited: f64,
        steps: usize,
        max_step: std::time::Duration,
    }

    /// De-orbit the orbiter over a dry stretch of the planet and step until it stands.
    /// When `wait_aloft` is true, once the ground worker starts below 6 km we pause the
    /// descent briefly so the worker finishes before touchdown (early-worker path).
    fn deorbit_to_touchdown(h: &mut Hands, wait_aloft: bool) -> Dials {
        // 1/6 s is an exact multiple of 1/30, 1/60 and 1/144 s.
        let start = h.hold(1. / 6., false, 0., &[]);
        assert!(
            start.away && start.i.orbit.low - start.radius > 150e3,
            "{start:?}"
        );
        // Where it comes down if it waits so many seconds, and whether that is dry
        // for some km around on the planet as it is made now.
        let planet = start.home.sky.planet(start.i.about);
        let (relief, up) = (
            planet.relief.as_ref().unwrap(),
            start.home.chart.cell([0, 0]),
        );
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
        let mut descent_s = 10.;
        while !down.stands && descent_s < 560. {
            if wait_aloft && down.i.height < 6000. && down.away && h.field.ground_busy() {
                let began = std::time::Instant::now();
                while h.field.ground_busy()
                    && !h.field.ground_ready()
                    && began.elapsed() < std::time::Duration::from_secs(120)
                {
                    std::thread::sleep(std::time::Duration::from_millis(5));
                }
                assert!(h.field.step(h.dt));
                descent_s += h.dt;
                down = h.dials();
                if down.stands {
                    break;
                }
            }
            let chunk = if wait_aloft && down.i.height < 12_000. {
                1.
            } else {
                5.
            };
            down = h.hold(chunk, false, 0., &[]);
            descent_s += chunk;
        }
        assert!(down.stands, "did not touch down: {down:?}");
        down
    }

    /// Continue stepping a landed orbiter by its elapsed step `dt` until the destination
    /// ground has handed over (`stands && !away && ground == chart`), or fail within
    /// bounded simulated and wall-clock time with full diagnostics.
    fn wait_for_handover(
        h: &mut Hands,
        sim_limit_s: f64,
        wall_limit: std::time::Duration,
    ) -> Result<Handover, String> {
        let wall_start = std::time::Instant::now();
        let mut sim_waited = 0.;
        let mut steps = 0usize;
        let mut max_step = std::time::Duration::ZERO;
        let mut down = h.dials();
        loop {
            if down.stands && !down.away && down.ground == down.chart {
                return Ok(Handover {
                    dials: down,
                    sim_waited,
                    steps,
                    max_step,
                });
            }
            let elapsed = wall_start.elapsed();
            if sim_waited >= sim_limit_s || elapsed >= wall_limit {
                let report = h.field.state();
                let sealed = report.crafts[report.helm].sealed();
                return Err(format!(
                    "landing ground did not hand over after {sim_waited:.2} s sim \
                     ({:.0} ms wall, {steps} steps): stands={} away={} chart={} ground={} \
                     height={:.4} climb={:.4} busy={} sealed={} said={:?}",
                    elapsed.as_secs_f64() * 1000.,
                    down.stands,
                    down.away,
                    down.chart,
                    down.ground,
                    down.i.height,
                    down.i.climb,
                    h.field.ground_busy(),
                    sealed,
                    down.said,
                ));
            }
            let began = std::time::Instant::now();
            assert!(h.field.step(h.dt));
            max_step = max_step.max(began.elapsed());
            sim_waited += h.dt;
            steps += 1;
            down = h.dials();
            if down.away {
                std::thread::sleep(std::time::Duration::from_secs_f64(h.dt.min(0.02)));
            }
        }
    }

    /// Step out of a landed orbiter, walk on the new chart, board again and return home.
    fn walk_and_return_home(h: &mut Hands) -> f64 {
        assert!(
            h.field.report.crafts.len() == 1,
            "everything else stays on the map"
        );
        let report = h.field.state();
        assert!(
            !report.crafts[report.helm].sealed(),
            "hatch must unlock once landing ground has handed over"
        );
        h.field.command(vec![Command::Enter(&FLEET[1])]);
        h.hold_on_foot(1., 0.);
        let from = h.on_foot();
        h.hold_on_foot(4., 1.);
        let to = h.on_foot();
        let [x, y, z] = to.relative_to(from);
        let walked = x.hypot(z);
        assert!(walked > 2. && y.abs() < 3., "walked {x:.1} {y:.1} {z:.1}");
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
        walked
    }

    fn assert_landed_on_chart(dials: &Dials, label: &str) {
        assert!(
            dials.stands
                && !dials.away
                && dials.ground == dials.chart
                && dials.tilt < 0.15
                && dials.i.climb.abs() < 0.1,
            "{label}: expected stationary ship on its chart: {dials:?}"
        );
    }

    #[test]
    fn from_orbit_it_lands_somewhere_else_and_somebody_walks_there() {
        let mut h = Hands::on("meadow", "orbiter");
        let down = deorbit_to_touchdown(&mut h, true);
        assert_landed_on_chart(&down, "early worker");
        let handover =
            wait_for_handover(&mut h, 180., std::time::Duration::from_secs(180)).unwrap();
        assert_eq!(handover.steps, 0);
        assert_eq!(handover.sim_waited, 0.);
        let _ = walk_and_return_home(&mut h);
    }

    /// Touchdown while the landing-ground worker is still busy must keep the flight
    /// loop free to advance, keep the hatch sealed until the chart arrives, and then
    /// complete handover, walk and return home consistently at 30, 60 and 144 Hz.
    #[test]
    fn delayed_landing_ground_hands_over_across_rates() {
        // The first time on a machine makes the planet. Else the first ship lands on
        // the rough one and the next on the real one.
        oxel_space::terrain::places::planet().unwrap();
        assert!(!home::home().rough);
        let mut spots = Vec::new();
        let mut heights = Vec::new();
        let mut walks = Vec::new();
        for hz in [30u32, 60, 144] {
            let mut h = Hands::on_rate("meadow", "orbiter", hz);
            let gate = DelayGate::new();
            h.field.set_ground_gate(Some(gate.hook()));

            let down = deorbit_to_touchdown(&mut h, false);
            assert!(
                down.stands && down.away && down.ground != down.chart && h.field.ground_busy(),
                "{hz} Hz: expected provisional touchdown while worker held: {down:?}"
            );
            assert!(
                gate.entered() >= 1,
                "{hz} Hz: ground worker should be waiting at the gate"
            );
            // The flight loop must stay free to advance while the worker is held, and
            // stepping out must stay refused while the hatch is sealed.
            let report = h.field.state();
            assert!(
                report.crafts[report.helm].sealed(),
                "{hz} Hz: hatch must stay sealed before handover"
            );
            h.field.command(vec![Command::Enter(&FLEET[1])]);
            let still = h.hold(0.5, false, 0., &[]);
            let after_try = h.field.state();
            assert!(
                !after_try.crafts[after_try.helm].card.is_person(),
                "{hz} Hz: pilot stepped out prematurely onto chart {} instead of {}",
                still.ground,
                still.chart
            );
            assert!(
                still.stands && still.away && still.ground != still.chart,
                "{hz} Hz: ship should still wait on provisional ground: {still:?}"
            );

            // Release the worker and verify bounded handover onto the expected chart.
            gate.release();
            let handover =
                wait_for_handover(&mut h, 180., std::time::Duration::from_secs(180)).unwrap();
            assert_landed_on_chart(&handover.dials, &format!("{hz} Hz delayed handover"));
            assert!(
                handover.steps > 0 && handover.sim_waited > 0.,
                "{hz} Hz: delayed worker should hand over after touchdown"
            );
            assert!(
                handover.max_step < std::time::Duration::from_secs(2),
                "{hz} Hz: flight loop stalled during handover: {:?}",
                handover.max_step
            );
            let globe = &handover.dials.home.sky.planet(handover.dials.i.about).globe;
            let report = h.field.state();
            let at = report.crafts[report.helm].at.on(handover.dials.chart);
            spots.push(globe.point(at));
            heights.push(handover.dials.i.height);
            let walked = walk_and_return_home(&mut h);
            walks.push(walked);
        }
        let apart = [0, 2].map(|k| spots[k].distance(spots[1]));
        eprintln!("{apart:?} m from where it lands at 60 Hz");
        // From an orbit all of them come down on the same land.
        assert!(apart.iter().all(|&m| m < 10e3), "{apart:?} m apart");
        for &height in &heights {
            assert!(
                (height - heights[1]).abs() < 0.5,
                "standing heights diverged across 30/60/144 Hz: {heights:?}"
            );
        }
        for &walk in &walks {
            assert!(
                walk > 2.,
                "walk distances across 30/60/144 Hz too short: {walks:?}"
            );
        }
    }

    /// A ground-preparation worker that never finishes must fail the handover check
    /// within a bounded time with actionable diagnostics.
    #[test]
    fn stalled_landing_ground_fails_within_bounded_time() {
        let mut h = Hands::on("meadow", "orbiter");
        let gate = DelayGate::new();
        h.field.set_ground_gate(Some(gate.hook()));

        let down = deorbit_to_touchdown(&mut h, false);
        assert!(
            down.stands && down.away && down.ground != down.chart && h.field.ground_busy(),
            "expected provisional touchdown while worker stalled: {down:?}"
        );

        let began = std::time::Instant::now();
        let err = wait_for_handover(&mut h, 2.0, std::time::Duration::from_secs(1))
            .err()
            .expect("stalled worker must fail handover within bounded time");
        let waited = began.elapsed();
        assert!(
            waited < std::time::Duration::from_secs(5),
            "timeout took too long: {waited:?}"
        );
        for needle in [
            "stands=true",
            "away=true",
            &format!("chart={}", down.chart),
            &format!("ground={}", down.ground),
            "busy=true",
            "sealed=true",
        ] {
            assert!(err.contains(needle), "diagnostic missing {needle:?}: {err}");
        }
        gate.release();
    }

    #[test]
    fn a_ship_is_only_where_a_planet_is() {
        let map = crate::maps::find("divide").unwrap();
        let mut field = Field::new(map, &map.sites[0], 42, Some(&LANDER));
        assert!(field.state().crafts.iter().all(|c| c.card != &LANDER));
    }

    #[test]
    fn plume_is_clean_methalox() {
        assert_eq!(SOOT, 0.0);
    }

    #[test]
    fn n_preserves_throttle_when_leaving_hover() {
        let mut h = Hands::on("meadow", "lander");
        let hovering = h.hold(5., true, 0., &[]);
        assert!(hovering.nose == Nose::Hover && hovering.thrust[0] > 0.);
        h.tap(Key::N);
        let after = h.hold(TICK, false, 0., &[]);
        assert!(after.throttle.is_some_and(|t| t > 0.05), "{after:?}");
        assert_eq!(after.nose, Nose::Ahead);
    }

    #[test]
    fn backspace_keeps_hover_mode() {
        let mut h = Hands::on("meadow", "lander");
        let hovering = h.hold(5., true, 0., &[]);
        assert_eq!(hovering.nose, Nose::Hover);
        h.tap(Key::Backspace);
        let after = h.hold(TICK, false, 0., &[]);
        assert_eq!(after.nose, Nose::Hover, "{after:?}");
        assert!(after.throttle.is_none(), "{after:?}");
    }

    #[test]
    fn refill_caps_earth_grounded_orbiter() {
        let mut v = Vessel::new(&ORBITER_MADE);
        let place = Location::ZERO.on(home::home().chart.id);
        let mut f = Flight::standing(
            home::home().sky.clone(),
            ORBITER_MADE.design.clone(),
            home::home().morning,
            place,
            0.,
        );
        f.ship.stores[0].liquid = 0.;
        f.ship.asleep = true;
        v.flight = Some(Box::new(f));
        let helm = Helm {
            tapped: [Key::Y].into_iter().collect(),
            ..Default::default()
        };
        v.press(&helm);
        let f = v.flight.as_ref().unwrap();
        let share = f.ship.stores[0].liquid / f.ship.design.stores[0].full;
        assert!(
            (share - 0.15).abs() < 1e-6,
            "expected 15% Earth leg limit, got {share}"
        );
        assert!(
            v.said
                .iter()
                .any(|(s, _)| s == "Tanks filled (15% Earth leg limit)"),
            "{:?}",
            v.said
        );
    }

    #[test]
    fn heading_matches_compass_strip() {
        let place = Location::ZERO.on(home::home().chart.id);
        for (yaw, want_deg) in [
            (0.0_f64, 180.0_f64),
            (std::f64::consts::FRAC_PI_2, 90.0),
            (std::f64::consts::PI, 0.0),
            (-std::f64::consts::FRAC_PI_2, 270.0),
        ] {
            let strip_deg = (180. - yaw.to_degrees()).rem_euclid(360.);
            assert!(
                ((strip_deg - want_deg + 180.).rem_euclid(360.) - 180.).abs() < 1e-6,
                "yaw {yaw}: strip {strip_deg} vs want {want_deg}"
            );
            let v = Vessel::new(&LANDER_MADE);
            let f = Flight::standing(
                home::home().sky.clone(),
                LANDER_MADE.design.clone(),
                home::home().morning,
                place,
                yaw,
            );
            let deg = v.dials(&f).heading.to_degrees();
            let err = ((deg - strip_deg + 180.).rem_euclid(360.) - 180.).abs();
            assert!(err < 1e-6, "yaw {yaw} -> {deg} deg, want {strip_deg} deg");
        }
    }

    #[test]
    fn auto_land_takeover_stays_in_hover() {
        let mut h = Hands::on("meadow", "lander");
        h.hold(5., true, 0., &[]);
        h.tap(Key::Q);
        let auto = h.hold(0.5, false, 0., &[]);
        assert!(auto.auto && auto.auto_phase.is_some(), "{auto:?}");
        let taken = h.hold(0.2, false, 1., &[]);
        assert!(!taken.auto, "{taken:?}");
        assert_eq!(taken.nose, Nose::Hover, "{taken:?}");
    }

    #[test]
    fn menu_can_double_ship_thrust_live() {
        use oxel_ground::systems::params::{Order, Value};
        let mut v = Vessel::new(&LANDER_MADE);
        let place = Location::ZERO.on(v.home.chart.id);
        let f = Flight::standing(
            v.home.sky.clone(),
            LANDER_MADE.design.clone(),
            v.home.morning,
            place,
            0.,
        );
        let base_thrust = v.dials(&f).thrust[1];
        v.flight = Some(Box::new(f));
        let faults =
            Order::Set("parts/main thrust".into(), Value::Number(500e3)).obey(&mut v.params);
        assert!(faults.is_empty(), "{faults:?}");
        v.sync_params();
        let after_thrust = v.dials(v.flight.as_ref().unwrap()).thrust[1];
        assert!(
            (after_thrust / base_thrust - 2.).abs() < 1e-6,
            "expected 2x thrust: {base_thrust} -> {after_thrust}"
        );
    }

    #[test]
    fn ship_emits_landing_and_cabin_lights_near_ground() {
        let h = Hands::on("meadow", "lander");
        let shown = &h.field.report.crafts[h.field.report.helm];
        assert_eq!(
            shown.lights.len(),
            3,
            "expected 2 landing spots + 1 cabin light"
        );
        let spots: Vec<_> = shown.lights.iter().filter(|l| l.cone > 0.).collect();
        let points: Vec<_> = shown.lights.iter().filter(|l| l.cone <= 0.).collect();
        assert_eq!(spots.len(), 2);
        assert_eq!(points.len(), 1);
        for s in spots {
            assert!(
                s.way[1] < -0.4,
                "landing lamp should aim downward: {:?}",
                s.way
            );
            assert!(s.light[0] > 100. && s.reach > 30.);
        }
        let mut f = Flight::standing(
            home::home().sky.clone(),
            LANDER_MADE.design.clone(),
            home::home().morning,
            Location::ZERO.on(home::home().chart.id),
            0.,
        );
        assert_eq!(lamps(&f.ship, 120., false).len(), 1);
        assert!(lamps(&f.ship, 0., true).is_empty());
        let cabin = f
            .ship
            .design
            .parts
            .iter()
            .position(|p| p.name == "cabin")
            .expect("lander has cabin");
        f.ship.has[cabin] = false;
        assert!(lamps(&f.ship, 0., false).is_empty());
    }
}
