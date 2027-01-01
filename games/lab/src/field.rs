//! The world and what acts on it each tick. The window runs it on its own
//! thread, and a replay runs it in step with its frames.
mod refine;
mod store;
use crate::{
    craft::{
        Card, Craft, FLEET, Helm, Shown,
        bumps::{Bumps, Moves},
        coats::{TrunkCoat, Wardrobe},
        exhibit::{self, Exhibit},
        poles::{self, Poles},
        ship::{self, Move},
    },
    drive::STEP,
    making::{Job, Land, Place},
    maps::{
        Map, Site,
        things::{self, Things},
    },
    sight::Obstacle,
    weather::{self, Overhead, Passes},
};
use glam::{DMat3, DQuat, DVec3};
use oxel_bodies::Bodies;
use oxel_ground::drift::Drifts;
use oxel_ground::{
    Brush, Domain, Falling, Guest, Location, Marks, SoilTuning, View, WaterSettings, Wind,
    sky::{billows::bricks::Changes, outlook::Clouds},
    systems::{
        self, Body,
        clock::Simulation,
        params,
        params::{Board, Configuration, Fault, Order, Params, Tuned, Walk, Why, unit},
        pieces::Pieces,
    },
};
use oxel_plants::woods::{self, Woods};
use oxel_space::terrain::{places, tuning::Covering};
use oxel_vehicle::{
    Detail,
    traffic::{Candidate, Traffic},
};
use oxel_walker::room;
use std::{
    collections::{BTreeMap, HashSet, VecDeque},
    f64::consts::PI,
    mem::replace,
    sync::{Arc, mpsc::Sender},
    time::Instant,
};
pub(crate) use store::{Files, LastSave};

fn landing_zone() -> oxel_ground::ResolutionZone {
    use crate::maps::lake::{APRON, PAD};
    let [x, z] = PAD;
    oxel_ground::ResolutionZone {
        centre: Location::new(x, 0., z),
        shape: oxel_ground::ResolutionShape::Box {
            half: [APRON, 100., APRON],
        },
        ..Default::default()
    }
}

params! {
    #[derive(Clone, Copy, Debug, PartialEq)]
    pub struct Features {
        /// Leave out solids beyond the camera or a shadow map.
        pub cull_view: bool = true, "view culling";
        /// Test opaque geometry against depth, rechecking it when the view changes.
        pub occlusion: bool = false, "occlusion culling";
        /// Skip triangles sealed inside a solid while the camera is outside.
        pub hidden_faces: bool = true, "hidden faces";
        /// Draw nearby opaque batches first to avoid shading what they hide.
        pub near_first: bool = false, "near first";
        /// Simulate and draw clouds and their shadows. Rain and daylight keep going.
        pub clouds: bool = true, "clouds";
        /// Grass, ferns and other small plants on the forest floor.
        pub undergrowth: bool = true, "undergrowth";
        /// Mud, water and snow sticking to moving things. Turning this off clears their coats.
        pub coats: bool = true, "coats";
        /// Ground simulation distances along each axis, from fine to coarse.
        pub resolution: oxel_ground::Resolution = oxel_ground::Resolution::default(), "resolution";
        /// Lake rocket pad. Pin to keep it fine even when the rocket has left.
        pub pad: oxel_ground::ResolutionZone = landing_zone(), "launch pad";
        /// Flow, breaking waves and transport over a sandy bed.
        pub water: WaterSettings = WaterSettings::default(), "water";
        /// Which unattended vehicles keep the full wheel solver.
        pub traffic: Traffic = Traffic::default(), "distant vehicles";
    }
}

params! {
    /// Where somebody gets out, or the next craft stands that comes out of the panel.
    #[derive(Clone, Debug)]
    struct Exit {
        /// Between the two, as a share of how far away one can still get back in.
        apart: f64 = 0.6, "distance" [0.6..=0.95, unit::PERCENT, 0.05];
        /// Somebody on foot takes a side where the water is shallower, if there is one.
        wades: f64 = 0.7, "deepest water" [0.05..=2., "m", 0.05];
    }
}
params! {
    /// What the whole place has.
    #[derive(Clone, Debug)]
    struct Nature {
        /// Of what the planet has. On the Moon it is 0.17 times that of the Earth, on Mars 0.38
        /// and on Jupiter 2.5.
        gravity: f64 = 1., "gravity" [0.05..=5., "×", 0.01];
    }
}
/// Not in the menu yet, because not everything follows them. A script or a configuration can
/// turn them, so that whoever works on that can look. Then the menu says so.
const UNFINISHED: &[&str] = &["world/gravity"];
/// What pulls at everything before anybody turned it.
type Pull = systems::Field<[f64; 3]>;

/// What holds until the next orders.
#[derive(Clone, Copy)]
pub struct Orders {
    /// Where a detached camera looks.
    pub observer: Option<Location>,
    /// Metres per second.
    pub rain: f64,
    pub temperature: f64,
    pub wind: Wind,
    /// Weather that passes, instead of the three above.
    pub passes: Option<Passes>,
    pub tide: bool,
    /// The brush while its button is down.
    pub stroke: Option<(Location, Brush)>,
    /// Currently selected brush tool (even before pressing the button).
    pub tool: oxel_ground::Tool,
    pub helm: Helm,
    pub paused: bool,
    pub radius_m: f64,
    pub detail: u8,
    /// Somebody looks at the parameters.
    pub tuning: bool,
}

/// Farther away than this nothing solid stands between the player and their view, m.
const AROUND: f64 = 60.;
/// A load lies no higher than this above a part of a craft, m.
const PILE: f64 = 2.;
/// Whether something lies on a part of a craft, as a load does.
fn carries(craft: &Body, form: &Pieces, at: Location) -> bool {
    let back = DQuat::from_array(craft.turn).inverse();
    let at = back * DVec3::from_array(at.relative_to(craft.at));
    form.iter().any(|piece| {
        let [low, high] = piece.shape.bounds().map(DVec3::from_array);
        let turn = DMat3::from_quat(DQuat::from_array(piece.turn)).abs();
        let [x, y, z] = (turn * (0.5 * (high - low))).to_array();
        let [a, up, b] = (at - DVec3::from_array(piece.at)).to_array();
        a.abs() < x && b.abs() < z && (0.0..y + PILE).contains(&up)
    })
}

/// From the middle of a body to the end of its last piece, m.
fn reach(form: &Pieces) -> f64 {
    let ends = form
        .iter()
        .map(|p| DVec3::from_array(p.at).length() + p.shape.reach());
    ends.fold(0., f64::max)
}

/// How long a press or a click lasts in the world that began and may have ended within
/// one frame, s. Nobody knows more of it than that, and a tick is no measure: at 240 a
/// second a tap would do a sixteenth of what it does at 15.
const BRIEF_S: f64 = STEP;

/// Presses or clicks in their order, each with the time in s that is left of it.
struct Brief<T>(VecDeque<(T, f64)>);
impl<T: Copy> Brief<T> {
    fn push(&mut self, what: T) {
        self.0.push_back((what, BRIEF_S));
    }
    /// The first one, with how much of `free` seconds it takes and whether it begins.
    fn take(&mut self, free: f64) -> Option<(T, f64, bool)> {
        let (what, left) = self.0.front_mut()?;
        let (what, takes, begins) = (*what, left.min(free), *left == BRIEF_S);
        *left -= takes;
        if *left < 1e-9 {
            self.0.pop_front();
        }
        Some((what, takes, begins))
    }
}

/// Everything but `Orders` happens exactly once, however frames and ticks fall.
pub enum Command {
    Orders(Orders),
    Sound(Option<crate::sound::Feed>),
    Listen(crate::sound::Ears),
    /// Keys pressed since the last frame, even if they are up again. They last for
    /// [`BRIEF_S`]. A pause forgets those that no tick has seen yet.
    Tap(Helm),
    /// Forget the taps that no tick has seen yet.
    Release,
    Stroke(Location, Brush),
    /// One tick during a pause.
    Step,
    Rescue,
    Together,
    /// Get into this craft. One that is not in the world yet is put beside the
    /// one the player leaves.
    Enter(&'static Card),
    /// Put a craft down in any attitude, for a replay. See [`Craft::lay`].
    Lay {
        card: &'static Card,
        at: Location,
        heading: f64,
        tilt: [f64; 2],
        above: f64,
        bars: f64,
    },
    Reset(&'static Map, &'static Site),
    /// The player confirmed this particular place, even if travel is in flight.
    Fresh(&'static Map, &'static Site),
    /// A prepared world may use its save once the old one lets go of it.
    Arrive(Files),
    /// Tie a cable from the craft to the tree on this line of sight, or to the
    /// nearest one, or let go of it. On foot, saw it through.
    Tree(Option<(Location, [f64; 3])>),
    /// Turn a parameter of something in the world.
    Tune(Order),
    /// Tell all that was tuned so far, for somebody who makes the next world.
    Pack(Sender<Configuration>),
}

/// What a frame needs to know of a tick besides the world.
#[derive(Clone)]
pub struct Report {
    pub remote: Option<Arc<crate::join::Remote>>,
    pub notice: Option<&'static str>,
    /// Why their motorcycle does not do what they want of it.
    pub says: Option<&'static str>,
    pub offline: bool,
    pub save_error: Option<Arc<str>>,
    pub features: Features,
    pub epoch: u64,
    pub map: &'static Map,
    pub site: &'static Site,
    /// The driving input of this tick, unless it was paused.
    pub applied: Option<Helm>,
    /// Wall milliseconds of this step, valid when there is an applied input.
    /// Unlike the simulation clock these do not shrink in slow motion.
    pub step_cpu_ms: f64,
    /// Wall milliseconds spent waiting on the ground store during this step.
    pub store_wait_ms: f64,
    pub crafts: Arc<[Shown]>,
    pub poles: Arc<[poles::Seen]>,
    /// Which of them the player is in.
    pub helm: usize,
    /// All of the pickup is there, and not only a wheel in a soil bin.
    pub pickup: bool,
    /// On a map with trees.
    pub woods: Option<woods::Seen>,
    /// Coats on moved or fallen tree trunks.
    pub tree_coats: Arc<[TrunkCoat]>,
    pub things: things::Seen,
    pub footing: Option<Footing>,
    /// Where weather passes.
    pub sky: Option<weather::Seen>,
    /// Rain and snow, and the clouds that they fall out of, whoever set the weather.
    pub falling: Falling,
    pub clouds: Clouds,
    pub changes: Option<Arc<Changes>>,
    pub heaven: weather::Tuning,
    /// Share of the land around the player that is white.
    pub white: f64,
    /// Snow on the pickup, kg/m2.
    pub laden: f64,
    /// Downward gravity at the player, m/s².
    pub gravity: f64,
    /// Whatever is solid around the player.
    pub obstacles: Arc<[Obstacle]>,
    /// Milliseconds of each system of this tick, where somebody [measures](Field::measured).
    pub took: Arc<BTreeMap<String, f64>>,
    /// All parameters of the world, while somebody looks at them.
    pub board: Option<Arc<Tunings>>,
}
/// Every parameter of the world, and what was asked of those that are not in it.
#[derive(Default)]
pub struct Tunings {
    pub board: Board,
    pub asked: Configuration,
}
/// The snow under the player, where the map names its places.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Footing {
    pub name: &'static str,
    /// Metres, kg/m³ and °C.
    pub depth: f64,
    pub density: f64,
    pub celsius: f64,
    /// Density of what the pickup's wheels stand on.
    pub track: Option<f64>,
}

type Crafts = Vec<(&'static Card, Box<dyn Craft>)>;
/// A map with everything on it, while the player is on other ground.
struct Left {
    fires: Vec<weather::Source>,
    changes: Option<Arc<Changes>>,
    world: Domain,
    pull: Pull,
    crafts: Crafts,
    woods: Option<Woods>,
    bumps: Bumps,
    drifts: Option<Drifts>,
    overhead: Overhead,
    bodies: Option<Bodies>,
    poles: Poles,
    things: Things,
}
/// The craft that somebody in this one starts in elsewhere, if that place has it.
pub fn stays(craft: &'static Card, site: &Site) -> Option<&'static Card> {
    (craft.is_person() || site.crafts().any(|(c, ..)| c == craft)).then_some(craft)
}
/// A new world and what is in it from the first moment, the pickup or an
/// experiment.
fn begin(
    (map, site): Place,
    seed: u32,
    progress: Option<&Land>,
    covering: Covering,
) -> (Domain, Crafts, Option<Woods>) {
    if let Some(show) = site.show {
        let scene = (show.begin)();
        return (
            scene.world,
            vec![(&exhibit::CARD, Box::new(Exhibit::new(scene.play)))],
            None,
        );
    }
    if map.takes(&ship::LANDER) {
        ship::prepare();
    }
    let mut world = map.world_with(site, seed, covering);
    world.set_sampling_seed(u64::from(seed));
    if let Some(land) = progress {
        land.begin(Job::Trees);
    }
    let woods = (map.woods)(site).map(|plan| Woods::new(&mut world, plan));
    (world, vec![(&FLEET[0], (FLEET[0].build)())], woods)
}

fn pull(world: &Domain) -> Pull {
    world.graph().look(&world.ports().gravity).clone()
}

/// A window can show the world before all of its surface maps are ready.
/// A shared game replaces the local berths before anybody sees them.
#[derive(Clone, Copy)]
pub enum Start<'a> {
    Replay,
    Local(&'a Land),
    Joining(&'a Land),
}

pub struct Field {
    pub link: Option<crate::join::Game>,
    features: Tuned<Features>,
    pub world: Domain,
    pull: Pull,
    pub report: Report,
    crafts: Crafts,
    helm: usize,
    pub woods: Option<Woods>,
    bumps: Bumps,
    orders: Option<Orders>,
    sound: crate::sound::Link,
    taps: Brief<Helm>,
    strokes: Brief<(Location, Brush)>,
    steps: u32,
    seed: u32,
    /// Snow and sand that the wind carries, but not in an experiment.
    drifts: Option<Drifts>,
    overhead: Overhead,
    whites: weather::Whites,
    /// Wait for whatever is made beside the ticks, so that each run goes the same way.
    pub patient: bool,
    /// Say in each report what the systems of the tick took.
    pub measured: bool,
    /// How far frames see and in which detail, until the first orders say so.
    pub sees: (f64, u8),
    /// The rigid bodies of this world. An experiment has its own.
    bodies: Option<Bodies>,
    poles: Poles,
    things: Things,
    /// The map, while a ship has the player elsewhere on the planet.
    home: Option<Left>,
    /// Where somebody last saw the ground.
    seen: Location,
    /// Everything that was tuned, for crafts that come later.
    tuned: Configuration,
    /// Crafts that are not in the world yet, so that they can be tuned before.
    yard: Crafts,
    /// Something was turned, or came or went, since the last look at the parameters.
    stale: bool,
    exit: Tuned<Exit>,
    /// The clouds of any world.
    heaven: Tuned<weather::Tuning>,
    pub(crate) fires: Vec<weather::Source>,
    sources: Vec<weather::Source>,
    blasts: Vec<weather::Source>,
    /// What covers the planet, and what of that it has been told.
    planet: Tuned<Covering>,
    terrain_cover: Covering,
    covered: u64,
    nature: Tuned<Nature>,
    marks: Tuned<Marks>,
    soil: Tuned<SoilTuning>,
    storage: Tuned<store::Storage>,
    files: Option<store::Files>,
    /// Which news of `nature`, `marks` and `soil` the worlds have.
    weighed: [u64; 3],
    /// What sticks to the crafts, and the time of a tick that has not acted on it yet, s.
    wardrobe: Option<Box<Wardrobe>>,
    habits: Tuned<oxel_coat::Habits>,
    due: Option<f64>,
    coats_ms: f64,
}

impl Field {
    /// The player starts in `craft`, or in the pickup.
    #[cfg(test)]
    pub fn new(
        map: &'static Map,
        site: &'static Site,
        seed: u32,
        craft: Option<&'static Card>,
    ) -> Self {
        Self::tuned(map, site, seed, craft, Configuration::default())
    }
    /// The same, with parameters that were tuned before.
    #[cfg(test)]
    pub fn tuned(
        map: &'static Map,
        site: &'static Site,
        seed: u32,
        craft: Option<&'static Card>,
        tuned: Configuration,
    ) -> Self {
        let mut field = Self::pending(map, site, seed, craft, tuned);
        field.arrive(Files::default());
        field
    }
    /// The window can still cancel this world or be playing the very same save.
    #[cfg(test)]
    pub fn pending(
        map: &'static Map,
        site: &'static Site,
        seed: u32,
        craft: Option<&'static Card>,
        tuned: Configuration,
    ) -> Self {
        Self::prepare((map, site), seed, craft, tuned, Start::Replay)
    }
    /// Only replays wait for every coat. The first report already dresses
    /// the crafts, before a window could change that choice.
    pub fn prepare(
        (map, site): Place,
        seed: u32,
        craft: Option<&'static Card>,
        tuned: Configuration,
        start: Start<'_>,
    ) -> Self {
        let progress = match start {
            Start::Replay => None,
            Start::Local(land) | Start::Joining(land) => Some(land),
        };
        // The land is made by it.
        let mut planet = Tuned::default();
        let _ = Order::Load(tuned.resolved(map.scope(site))).obey(&mut PlanetRef(&mut planet));
        places::cover(*planet);
        let (world, crafts, woods) = begin((map, site), seed, progress, *planet);
        let mut field = Self {
            link: None,
            pull: pull(&world),
            world,
            features: Tuned::default(),
            report: Report {
                remote: None,
                notice: None,
                says: None,
                offline: false,
                save_error: None,
                features: Features::default(),
                epoch: 0,
                map,
                site,
                applied: None,
                step_cpu_ms: 0.,
                store_wait_ms: 0.,
                crafts: Arc::new([]),
                poles: Arc::new([]),
                helm: 0,
                pickup: false,
                woods: None,
                tree_coats: Arc::new([]),
                things: Things::default().seen(),
                footing: None,
                sky: None,
                falling: Falling::default(),
                clouds: Clouds::default(),
                heaven: Default::default(),
                changes: None,
                white: 0.,
                laden: 0.,
                gravity: systems::STANDARD_GRAVITY,
                obstacles: Arc::default(),
                took: Arc::default(),
                board: None,
            },
            crafts,
            helm: 0,
            woods,
            bumps: Bumps::default(),
            orders: None,
            taps: Brief(VecDeque::new()),
            strokes: Brief(VecDeque::new()),
            steps: 0,
            seed,
            drifts: None,
            overhead: Overhead::default(),
            whites: weather::Whites::default(),
            patient: progress.is_none(),
            measured: false,
            sees: (1800., 2),
            bodies: None,
            poles: Poles::default(),
            things: Things::default(),
            home: None,
            seen: Location::ZERO,
            tuned,
            yard: vec![],
            stale: true,
            exit: Tuned::default(),
            heaven: Tuned::default(),
            fires: vec![],
            sources: vec![],
            blasts: vec![],
            terrain_cover: *planet,
            planet,
            covered: 0,
            nature: Tuned::default(),
            marks: Tuned::default(),
            soil: Tuned::default(),
            storage: Tuned::default(),
            files: None,
            weighed: [0; 3],
            wardrobe: None,
            habits: Tuned::default(),
            due: None,
            coats_ms: 0.,
            sound: Default::default(),
        };
        field.settle(site, craft, progress);
        if !matches!(start, Start::Joining(_)) {
            field.grow();
        }
        field
    }
    /// Wake contacts after the slot opens. The window can already show the
    /// opening mesh. A replay does without, or it would be a tick late.
    pub fn warm(&mut self) {
        // The first contact can dirty a tile and hide its saved copy.
        if self.files.is_none() {
            return;
        }
        if self.report.site.show.is_none() {
            let here = self.here().at;
            self.weigh();
            if let Err(error) =
                Self::step_with_cuts(&mut self.world, self.woods.as_ref(), |world| {
                    world.step_among(STEP, Default::default(), Some(here), &mut []);
                })
            {
                self.save_failed(error);
            }
            self.look();
        }
    }
    /// Enter with one predictive craft. Site props and the other local
    /// berths belong to single player and cannot enter the shared solver.
    pub fn join(&mut self, link: crate::join::Game) -> anyhow::Result<()> {
        self.wardrobe = None;
        self.mount(link)
    }
    fn mount(&mut self, mut link: crate::join::Game) -> anyhow::Result<()> {
        let card =
            Card::find(link.target.kind.key()).ok_or_else(|| anyhow::anyhow!("unknown craft"))?;
        self.world = link.world();
        self.crafts.clear();
        self.helm = 0;
        self.woods = None;
        self.home = None;
        self.yard.clear();
        self.strokes.0.clear();
        self.bumps = Bumps::default();
        self.overhead = Overhead::default();
        self.whites = weather::Whites::default();
        self.report.changes = None;
        self.report.epoch += 1;
        self.pull = pull(&self.world);
        self.weighed = [0; 3];
        self.drifts = Some(Drifts::join(&mut self.world));
        let bodies = Bodies::join(&mut self.world);
        let mut craft = (card.build)();
        craft.launch(&mut self.world, &bodies);
        self.bodies = Some(bodies);
        self.sound.change(&mut self.world, self.bodies.as_ref());
        self.poles = Poles::default();
        self.things = if self.report.map.key == "lake" {
            Things::lay(
                &self.world,
                self.bodies.as_ref().expect("joined"),
                &crate::maps::lakeside::beach(),
            )
        } else {
            Things::default()
        };
        self.report.remote = Some(link.install(&mut self.world, craft.as_mut())?);
        self.report.notice = None;
        self.report.offline = false;
        self.crafts.push((card, craft));
        self.link = Some(link);
        self.look();
        Ok(())
    }

    fn session(&mut self, helm: Option<Helm>, dt: f64) {
        let Some(link) = &mut self.link else {
            return;
        };
        let (card, craft) = &mut self.crafts[self.helm];
        let from = link.target.id;
        let shown = link.step(&mut self.world, craft.as_mut(), helm, dt);
        self.report.offline = link.offline();
        self.report.remote = (!self.report.offline).then_some(shown);
        self.report.notice = link
            .lagging
            .then_some("World saves are over five seconds behind");
        self.report.says = link.says.map(|why| why.line());
        if link.target.kind.key() != card.key {
            let link = self.link.take().expect("session");
            if let Some(wardrobe) = &mut self.wardrobe {
                wardrobe.switch_guest(from, link.target.id);
            }
            if let Err(error) = self.mount(link) {
                self.report.notice = Some("Could not change vehicle");
                eprintln!("Changing vehicle: {error}");
            }
        }
    }

    /// Start over somewhere.
    fn reset(&mut self, map: &'static Map, site: &'static Site) {
        self.fires.clear();
        self.sources.clear();
        self.blasts.clear();
        self.link = None;
        self.report.remote = None;
        self.report.notice = None;
        self.report.offline = false;
        let craft = stays(self.crafts[self.helm].0, site);
        let _ = Order::Load(self.tuned.resolved(map.scope(site)))
            .obey(&mut PlanetRef(&mut self.planet));
        self.cover();
        self.terrain_cover = *self.planet;
        (self.world, self.crafts, self.woods) =
            begin((map, site), self.seed, None, self.terrain_cover);
        (self.pull, self.weighed) = (pull(&self.world), [0; 3]);
        self.overhead = Overhead::default();
        self.report.changes = None;
        self.bumps = Bumps::default();
        self.home = None;
        self.strokes.0.clear();
        self.report.epoch += 1;
        (self.report.map, self.report.site) = (map, site);
        self.settle(site, craft, None);
        self.grow();
        self.keep_ground();
    }
    /// Fill the berths of a new world.
    fn settle(
        &mut self,
        site: &'static Site,
        craft: Option<&'static Card>,
        progress: Option<&Land>,
    ) {
        if let Some(land) = progress {
            land.begin(Job::Props);
        }
        self.weigh();
        self.drifts = site.show.is_none().then(|| Drifts::join(&mut self.world));
        self.bodies = site.show.is_none().then(|| Bodies::join(&mut self.world));
        self.sound.change(&mut self.world, self.bodies.as_ref());
        self.poles = (self.bodies.as_ref()).map_or_else(Poles::default, |bodies| {
            Poles::plant(&mut self.world, bodies, &(self.report.map.poles)())
        });
        let props = things::Settings::default();
        self.things = if props.enabled {
            (self.bodies.as_ref()).map_or_else(Things::default, |bodies| {
                let all = (self.report.map.things)(site);
                Things::lay_with(&self.world, bodies, &all, props)
            })
        } else {
            Things::default()
        };
        self.helm = 0;
        if let Some(land) = progress {
            land.begin(Job::Craft);
        }
        for (card, at, heading) in site.crafts() {
            self.put(card, at, heading);
        }
        self.retune();
        // An experiment is for the eyes only.
        if let Some(card) = craft.or(site.helm.and_then(Card::find))
            && site.show.is_none()
        {
            self.enter(card);
        }
        self.ensure_bench_worker();
    }
    /// Ensure a person is standing at the active bench so its tools are held in their hands.
    fn ensure_bench_worker(&mut self) {
        if self.crafts[self.helm].0.bench
            && self.crafts.iter().all(|(c, _)| !c.is_person())
            && let Some(worker) = self.crafts[self.helm].1.bench_worker(&self.world)
            && let Some(person) = Card::find("person")
        {
            let i = self.put(person, worker.stands, worker.heading);
            self.crafts[i].1.attend(Some(worker));
        }
    }
    /// Put the player's craft at a known position and heading for focused tests.
    #[cfg(test)]
    pub(crate) fn place_helm(&mut self, at: Location, yaw: f64) {
        self.crafts[self.helm].1.place(&mut self.world, at, yaw);
        self.look();
    }
    /// Lets the wood of a new world be as it is tuned from the first look on.
    pub fn grow(&mut self) {
        if let Some(woods) = &mut self.woods {
            woods.grow(&mut self.world);
        }
        self.look();
    }
    /// Set a craft upright where it is, or where it can stand.
    fn recover(&mut self, i: usize) {
        let craft = &mut self.crafts[i].1;
        let here = craft.show(&self.world);
        self.world.load_ground_at(here.at);
        craft.recover(&mut self.world, here.at, here.heading());
    }
    /// One that is not in the world yet.
    fn fetch(&mut self, card: &'static Card) -> Box<dyn Craft> {
        let waits = self.yard.iter().position(|(c, _)| *c == card);
        waits.map_or_else(|| (card.build)(), |i| self.yard.swap_remove(i).1)
    }
    /// Has one of each craft, if not in the world then beside it.
    fn stock(&mut self) {
        for card in FLEET {
            let away = self.home.iter().flat_map(|h| &h.crafts);
            let mut known = self.crafts.iter().chain(away).chain(&self.yard);
            if !known.any(|(c, _)| *c == card) {
                self.yard.push((card, (card.build)()));
            }
        }
        self.retune();
    }
    /// Looks at all parameters, also at those of crafts that wait elsewhere.
    fn tunings(&mut self) -> Tunings {
        self.stock();
        let mut board = Board::default();
        board.read(self);
        // One boat may wait on the map while the player sits in another one elsewhere. An
        // order goes to both, so one line is enough.
        let mut seen = HashSet::new();
        board.rows.retain(|r| {
            (r.differs() || !UNFINISHED.contains(&&*r.path)) && seen.insert(r.path.clone())
        });
        Tunings {
            board,
            asked: self.tuned.clone(),
        }
    }
    #[cfg(test)]
    pub fn bodies(&self) -> Option<&Bodies> {
        self.bodies.as_ref()
    }
    fn put(&mut self, card: &'static Card, at: Location, heading: f64) -> usize {
        let i = self
            .crafts
            .iter()
            .position(|(c, _)| *c == card)
            .unwrap_or_else(|| {
                let mut craft = self.fetch(card);
                if let Some(bodies) = &self.bodies {
                    craft.launch(&mut self.world, bodies);
                    if let (Some(woods), Some((port, slot))) = (&self.woods, craft.blasts()) {
                        woods.forest.blow(&mut self.world, port, slot);
                    }
                }
                self.crafts.push((card, craft));
                self.crafts.len() - 1
            });
        self.world.load_ground_at(at);
        self.crafts[i].1.place(&mut self.world, at, heading);
        self.retune();
        i
    }
    /// Turn parameters now, and on whatever comes into the world later.
    pub fn tune(&mut self, order: &Order) -> Vec<Fault> {
        let limit = self.storage.limit;
        let here = self.report.map.scope(self.report.site);
        let applied = match order {
            Order::Load(all) => Order::Load(all.resolved(here)),
            Order::Add(all) => Order::Add(all.resolved(here)),
            other => other.clone(),
        };
        let mut faults = applied.obey(self);
        if faults.iter().any(|f| f.why == Why::Unknown) {
            // Perhaps it is for a craft that nobody has fetched yet.
            self.stock();
            faults = applied.obey(self);
        }
        // A value that it cannot hold leaves it as it was.
        let refused = |f: &Fault| f.why == Why::Unfit && matches!(order, Order::Set(..));
        if !faults.iter().any(refused) {
            self.tuned.note(order);
        }
        self.stale = true;
        self.cover();
        self.features_changed();
        self.report.features = *self.features;
        if self.storage.limit != limit {
            self.change_limit();
        }
        faults
    }
    /// Before the next map begins, which may be the planet.
    fn cover(&mut self) {
        if self.planet.news(&mut self.covered) {
            places::cover(*self.planet);
        }
    }
    /// Whatever has just come gets what was tuned before.
    fn retune(&mut self) {
        let tuned = Order::Load(self.tuned.resolved(self.report.map.scope(self.report.site)));
        // The rest is for things that are not here.
        let _ = tuned.obey(self);
        self.stale = true;
        self.cover();
        self.features_changed();
        self.report.features = *self.features;
    }
    /// Tells the worlds how strongly they pull and how their ground gives way, if that has
    /// changed.
    fn weigh(&mut self) {
        let pulls = self.nature.news(&mut self.weighed[0]);
        let marks = self.marks.news(&mut self.weighed[1]);
        let soil = self.soil.news(&mut self.weighed[2]);
        // An experiment keeps the gravity and the ground that it was measured with.
        if !(marks || soil || pulls) || self.report.site.show.is_some() {
            return;
        }
        let home = self.home.iter_mut().map(|h| (&mut h.world, &h.pull));
        for (world, pull) in home.chain([(&mut self.world, &self.pull)]) {
            let port = world.ports().gravity;
            *world.graph_mut().edit(&port) = pull.times(self.nature.gravity);
            world.set_marks(*self.marks);
            world.set_soil_tuning(*self.soil);
        }
    }
    #[cfg(test)]
    pub(crate) fn set_ground_gate(&mut self, gate: Option<crate::craft::GroundGate>) {
        self.crafts[self.helm].1.set_ground_gate(gate);
    }
    #[cfg(test)]
    pub(crate) fn ground_busy(&self) -> bool {
        self.crafts[self.helm].1.ground_busy()
    }
    #[cfg(test)]
    pub(crate) fn ground_ready(&self) -> bool {
        self.crafts[self.helm].1.ground_ready()
    }
    /// The ship that the player flies has come to other ground. What is on the map
    /// waits there. What they leave elsewhere is gone.
    fn travel(&mut self, to: Move) {
        let on_map = self.home.is_none();
        let mut ship = self.crafts.remove(self.helm);
        let next = match to {
            Move::Home => self.home.take().expect("they left the map"),
            Move::To(mut world) => {
                let bodies = Bodies::join(&mut world);
                ship.1.launch(&mut world, &bodies);
                let drifts = Some(Drifts::join(&mut world));
                self.weighed = [0; 3];
                Left {
                    fires: vec![],
                    changes: None,
                    pull: pull(&world),
                    world: *world,
                    crafts: vec![],
                    woods: None,
                    bumps: Bumps::default(),
                    drifts,
                    overhead: Overhead::default(),
                    bodies: Some(bodies),
                    poles: Poles::default(),
                    things: Things::default(),
                }
            }
        };
        self.sources.clear();
        self.blasts.clear();
        let left = Left {
            fires: replace(&mut self.fires, next.fires),
            changes: replace(&mut self.report.changes, next.changes),
            world: replace(&mut self.world, next.world),
            pull: replace(&mut self.pull, next.pull),
            crafts: replace(&mut self.crafts, next.crafts),
            woods: replace(&mut self.woods, next.woods),
            bumps: replace(&mut self.bumps, next.bumps),
            drifts: replace(&mut self.drifts, next.drifts),
            overhead: replace(&mut self.overhead, next.overhead),
            bodies: replace(&mut self.bodies, next.bodies),
            poles: replace(&mut self.poles, next.poles),
            things: replace(&mut self.things, next.things),
        };
        if on_map {
            self.home = Some(left);
        }
        self.helm = self.crafts.len();
        self.crafts.push(ship);
        self.sound.change(&mut self.world, self.bodies.as_ref());
        self.weigh();
        self.retune();
        self.strokes.0.clear();
        self.whites = weather::Whites::default();
        self.look();
    }
    /// The key takes hold of whatever they can reach. A motorcycle that lies there comes before
    /// the wheel stop beside it, or they pull at that.
    fn choose_hold(&mut self) {
        let bike = self.crafts.iter().position(|(c, _)| c.key == "motorcycle");
        let claims = bike.is_some_and(|i| {
            let both = self.crafts.get_disjoint_mut([self.helm, i]);
            both.is_ok_and(|[(_, walker), (_, bike)]| {
                walker.walker().is_some_and(|who| bike.claims(who))
            })
        });
        self.crafts[self.helm].1.spare_things(claims);
    }
    fn enter(&mut self, card: &'static Card) {
        // The yard for new ships is on the map, and so is the pickup.
        if self.home.is_some()
            && (card.only.is_some() || card.is_pickup())
            && self.crafts.iter().all(|(c, _)| *c != card)
        {
            return;
        }
        let here = self.crafts[self.helm].1.show(&self.world);
        let jumps = here.rolls && card.is_person();
        if !self.report.map.takes(card) || here.sealed() || jumps {
            return;
        }
        if let Some(i) = self
            .crafts
            .iter()
            .position(|(c, craft)| *c == card && !craft.can_mount())
        {
            // It says why, or comes out of where nobody gets to it.
            self.recover(i);
            if !self.crafts[i].1.can_mount() {
                return;
            }
        }
        if self.crafts[self.helm].0 != card && !self.crafts[self.helm].1.leave_for(card) {
            return;
        }
        let leaving = self.helm;
        let stands = if card.is_person() {
            self.crafts[leaving].1.off()
        } else {
            None
        };
        let known = self.crafts.iter().position(|(c, _)| *c == card);
        let mut holds = None;
        self.helm = known.unwrap_or_else(|| {
            let (from, craft) = &self.crafts[self.helm];
            let here = craft.show(&self.world);
            // Clear of it to its left, or wherever else someone on foot stays dry.
            let away = self.exit.apart * (from.reach + card.reach);
            let beside = |turn: f64| {
                let (s, c) = (here.heading() + turn).sin_cos();
                here.at.translated([away * c, 0., -away * s])
            };
            let dry = |at: &Location| self.world.sample(*at).water < self.exit.wades;
            // Nor do they get out into the next crate, be it of these or of others.
            let free = |at: &Location| {
                let clear = |other: Location, by: f64| {
                    let [x, _, z] = other.relative_to(*at);
                    x.hypot(z) > by
                };
                self.report.crafts.iter().all(|c| {
                    if c.card == *from {
                        c.parts.iter().all(|p| clear(p.at, 1.2))
                    } else {
                        clear(c.at, 0.6 * (c.card.reach + card.reach))
                    }
                })
            };
            // And into no gap between two things, or they lie across both.
            let clear = |at: &Location| dry(at) && room::is_free(&self.world, *at, room::WIDE);
            // Step off beside the bar first, within reach to lead
            // the bike. Keep the usual dry, clear fallback positions.
            if from.key == "motorcycle" && card.is_person() {
                let left = DQuat::from_array(here.turn) * DVec3::X;
                let side = stands.unwrap_or(if left.y > 0.5 { -1. } else { 1. });
                // Nor among the other crafts.
                let space = |at: &Location| {
                    self.report.crafts.iter().all(|c| {
                        let [x, _, z] = c.at.relative_to(*at);
                        c.card == *from || x.hypot(z) > 0.6 * (c.card.reach + card.reach)
                    })
                };
                let (heading, wades) = (here.heading(), self.exit.wades);
                if let Some((side, at)) =
                    room::beside(&self.world, here.at, heading, side, wades, space)
                {
                    holds = stands.map(|_| side);
                    return self.put(card, at, heading - side * 0.5 * PI);
                }
            }
            let sides = [0., PI, 0.5 * PI, -0.5 * PI, 0.25 * PI, 0.75 * PI].map(beside);
            let find = |good: &dyn Fn(&Location) -> bool| sides.into_iter().find(good);
            if card.is_person()
                && let Some(deck) = sides
                    .into_iter()
                    .filter(&free)
                    .find_map(|at| self.bumps.landing(&self.world, from, at))
            {
                let i = self.put(card, deck, here.heading());
                if let Some(person) = self.crafts[i].1.walker() {
                    person.relocate(deck, here.heading());
                }
                return i;
            }
            let at = find(&|at| !card.is_person() || clear(at) && free(at))
                .or_else(|| find(&clear))
                .or_else(|| find(&dry))
                .unwrap_or(sides[0]);
            self.put(card, at, here.heading())
        });
        if let Some(side) = holds {
            self.crafts[leaving].1.steps_off(side);
        }
        if let Ok([(_, from), (_, into)]) = self.crafts.get_disjoint_mut([leaving, self.helm]) {
            if let Some(person) = from.walker() {
                into.exchange(person, true);
            } else if let Some(person) = into.walker() {
                from.exchange(person, false);
            }
        }
        // Nobody stays behind when the player gets into a vehicle,
        // but a person who steps up to a bench stays there and holds its tools.
        if !card.is_person()
            && !card.bench
            && let Some(i) = self.crafts.iter().position(|(c, _)| c.is_person())
        {
            self.crafts.remove(i);
            self.stale = true;
            self.helm -= usize::from(self.helm > i);
        }
        self.ensure_bench_worker();
        self.taps.0.clear();
    }
    /// Apply live switches also to the map a ship left behind.
    fn features_changed(&mut self) {
        self.world.set_water(self.features.water);
        self.world.set_resolution(self.features.resolution);
        if let Some(home) = &mut self.home {
            home.world.set_water(self.features.water);
            home.world.set_resolution(self.features.resolution);
        }
        if self.report.map.key == "lake" {
            let world = self.home.as_mut().map_or(&mut self.world, |h| &mut h.world);
            let pad = &self.features.pad;
            let zones = if *pad == landing_zone() {
                &[][..]
            } else {
                std::slice::from_ref(pad)
            };
            world.set_resolution_zones(zones);
        }
        if !(self.features.coats && self.habits.on) && self.wardrobe.take().is_some() {
            self.due = None;
            if let Some(link) = &mut self.link {
                link.clean();
            }
            self.coats_ms = 0.;
            let home = self.home.iter_mut().map(|h| (&mut h.world, &mut h.crafts));
            for (world, crafts) in home.chain([(&mut self.world, &mut self.crafts)]) {
                world.release_coat_scratch();
                for (_, craft) in crafts {
                    craft.wears(world, &[]);
                }
            }
        }
    }
    /// All exchanges change one wind chart once per tick, even with no observer.
    fn stir_clouds(&mut self, dt: f64) {
        // Keep the world edits while hidden. Changes::step catches up from
        // its weather clock when the store is shown again.
        if !self.features.clouds || self.heaven.look.mode != oxel_ground_render::CloudMode::Store {
            return;
        }
        self.sources.extend_from_slice(&self.fires);
        for (_, craft) in &self.crafts {
            craft.stir(&self.world, dt, &mut self.sources);
        }
        if let Some((at, radius, push, dust)) =
            self.drifts.as_ref().and_then(|d| d.storm(&self.world))
        {
            self.sources
                .push(weather::Source::dust(at, radius, push, dust));
        }
        if self.sources.is_empty() && self.blasts.is_empty() && self.report.changes.is_none() {
            return;
        }
        let mut clouds = weather::local(&self.world, &self.report.map.climate, &self.heaven);
        if let Some(air) = &self.report.changes {
            air.align(&mut clouds);
        }
        self.sources.retain(|s| {
            s.cargo != oxel_ground::sky::billows::Cargo::Passage
                || clouds.cover > 0. && s.at.local[1] + s.radius >= clouds.base
        });
        if self.sources.is_empty() && self.blasts.is_empty() && self.report.changes.is_none() {
            return;
        }
        let local = self
            .report
            .changes
            .get_or_insert_with(|| Arc::new(Changes::new(clouds.pattern.age() - dt)));
        self.world.update_clouds(local, |air| {
            for s in self.blasts.drain(..) {
                let (blow, cargo) = s.chart(&clouds);
                if let oxel_ground::sky::billows::Cargo::Dust(kg) = cargo {
                    air.blast_dust(&clouds, &self.heaven.habit, dt, blow, kg);
                }
            }
            let inputs = self.sources.drain(..).map(|s| s.chart(&clouds));
            air.stir(&clouds, &self.heaven.habit, dt, inputs);
        });
    }
    /// See what frames will see.
    fn look(&mut self) {
        let mut crafts: Vec<Shown> = self
            .crafts
            .iter()
            .map(|(_, craft)| craft.show(&self.world))
            .collect();
        if self
            .link
            .as_ref()
            .is_some_and(|link| link.target.aboard.is_some())
        {
            // The skiff already draws the person on their thwart.
            let here = &mut crafts[self.helm];
            here.person = None;
            here.parts.clear();
        }
        let cold = self.report.map.temperature < 1.;
        let woods = self.woods.as_mut().map(|w| w.see(&self.world, cold));
        if let (Some(trees), Some(seen), Some(person)) = (
            &self.woods,
            &woods,
            crafts.iter_mut().find(|c| c.card.is_person()),
        ) {
            person.parts.extend(seen.pieces.iter().filter_map(|piece| {
                crate::craft::person::SawJob::wedge(&trees.forest, &self.world, piece)
            }));
        }
        let due = self.due.take();
        let settings = oxel_coat::Settings {
            on: self.features.coats && self.habits.on,
            habits: *self.habits,
        };
        let mut tree_coats: Arc<[TrunkCoat]> = Arc::new([]);
        if settings.on {
            let start = Instant::now();
            let wardrobe = self.wardrobe.get_or_insert_default();
            wardrobe.dress(&mut self.world, &mut crafts, &settings, due, self.patient);
            for ((_, craft), shown) in self.crafts.iter_mut().zip(&mut crafts) {
                wardrobe.mark(shown, |coats| craft.mark(coats));
                craft.dressed(&mut self.world, shown);
            }
            if let Some(link) = &mut self.link
                && let Some(remote) = &mut self.report.remote
            {
                link.dress(
                    &crafts[self.helm],
                    wardrobe,
                    Arc::make_mut(remote),
                    self.patient,
                );
            }
            if let Some(woods) = &woods {
                tree_coats = wardrobe.dress_woods(&mut self.world, woods, &settings, due);
            }
            self.coats_ms = start.elapsed().as_secs_f64() * 1000.;
        } else {
            if self.wardrobe.take().is_some() {
                for (_, craft) in &mut self.crafts {
                    craft.wears(&mut self.world, &[]);
                }
            }
            if let Some(link) = &mut self.link {
                link.clean();
            }
            self.coats_ms = 0.;
        }
        self.report.obstacles = self.obstacles(&mut crafts);
        self.report.crafts = crafts.into();
        self.report.poles = self.poles.see(&self.world, self.bodies.as_ref());
        self.report.helm = self.helm;
        self.report.pickup = self.world.has_pickup() && self.world.carriage().is_none();
        self.report.woods = woods;
        self.report.tree_coats = tree_coats;
        self.report.things = self.things.seen();
        self.report.footing = self.footing();
        self.report.sky = self.overhead.see(&self.world);
        self.report.falling = self.world.falling();
        self.report.clouds = if self.features.clouds {
            self.world.clouds()
        } else {
            Clouds::default()
        };
        self.report.heaven = *self.heaven;
        self.report.heaven.look.world = self.report.map.key.bytes().fold(self.seed, |seed, b| {
            seed.wrapping_mul(16777619) ^ u32::from(b)
        });
        let here = self.report.crafts[self.helm].at;
        self.report.white = self.whites.look(&self.world, here);
        self.report.laden = self.world.laden();
        self.report.gravity = self
            .world
            .graph()
            .look(&self.world.ports().gravity)
            .down(here, self.world.graph().now());
        if !self.orders.is_some_and(|o| o.tuning) {
            (self.report.board, self.stale) = (None, true);
        } else if std::mem::take(&mut self.stale) {
            self.report.board = Some(Arc::new(self.tunings()));
            self.stale = false;
        }
        if self.measured {
            self.report.took = Arc::new(self.took());
        }
        // Nobody sees the ground from a ship that is far away.
        if !self.here().away() {
            self.seen = self.here().at;
        }
    }
    /// Whatever is solid within [`AROUND`] of the player, but for an experiment.
    fn obstacles(&self, crafts: &mut [Shown]) -> Arc<[Obstacle]> {
        let here = &crafts[self.helm];
        if here.away() || here.exhibit.is_some() {
            return Arc::default();
        }
        let ports = self.world.ports();
        let (bodies, solids) = (
            self.world.graph().look(&ports.bodies),
            self.world.graph().look(&ports.pieces),
        );
        let near: Vec<_> = solids
            .iter()
            .filter_map(|(k, pieces)| {
                let body = bodies.last(k)?[0];
                let way = DVec3::from_array(body.at.relative_to(here.at)).length();
                (way < AROUND).then_some((k, body, pieces, way))
            })
            .collect();
        // A mover's solid can still be at the start of the step. Match
        // its slot, even when it has travelled a body length since then.
        let chassis = |card: &Card| {
            if card.is_pickup() {
                Some(Domain::PICKUP)
            } else {
                self.bumps.slot(card)
            }
        };
        // One that is made of bodies of the world has its place from one of them.
        let slot = chassis(here.card).or_else(|| near.iter().find(|n| n.3 < 1e-3).map(|n| n.0));
        let own = near.iter().find(|n| Some(n.0) == slot);
        let all = near.iter().map(|&(k, body, pieces, way)| Obstacle {
            at: body.at,
            turn: body.turn,
            pieces: pieces.clone(),
            own: Some(k) == slot
                || own.is_some_and(|(_, craft, form, _)| carries(craft, form, body.at))
                // A bench is all that stands there.
                || here.card.bench && way + reach(pieces) < here.card.reach,
        });
        let obstacles = all.collect();
        for craft in crafts {
            craft.obstacle =
                chassis(craft.card).and_then(|slot| near.iter().position(|n| n.0 == slot));
        }
        obstacles
    }
    /// Milliseconds per system in the last ground tick, including the turn
    /// before sleep. A long replay step can span several ground ticks.
    pub fn took(&self) -> BTreeMap<String, f64> {
        let mut all = BTreeMap::new();
        for s in self.world.graph().systems() {
            if let Some(us) = s.advance_us {
                all.insert(s.name, us / 1000.);
            }
        }
        all.insert("coats".into(), self.coats_ms);
        all
    }
    fn footing(&self) -> Option<Footing> {
        let here = self.here();
        let name = self.report.map.name?(here.at);
        let snow = self.world.snow_at(here.at);
        let pose = here.card.is_pickup().then(|| self.world.pose());
        let under = pose.map_or(vec![], |p| {
            p.wheels
                .iter()
                .filter(|w| w.grounded)
                .map(|w| w.position)
                .collect()
        });
        let under: Vec<_> = under
            .into_iter()
            .map(|at| self.world.snow_at(at))
            .filter(|s| s.swe > 0.)
            .collect();
        let [ice, depth] = under
            .iter()
            .fold([0., 0.], |[ice, depth], s| [ice + s.swe, depth + s.depth]);
        Some(Footing {
            name,
            depth: snow.depth,
            density: snow.density(),
            celsius: snow.temperature,
            track: (depth > 0.).then_some(1000. * ice / depth),
        })
    }
    /// What the hands do in the mean of this tick. The keys that they hold count for as
    /// long as no tap does.
    fn hands(&mut self, holds: Helm, dt: f64) -> Helm {
        let mut mean = Helm {
            tapped: Default::default(),
            ..holds
        };
        let mut free = dt;
        while free > 1e-9 {
            // Two presses of one key are two, so the second one waits for a tick.
            let twice = |(tap, _): &(Helm, f64)| tap.tapped.shares(mean.tapped);
            if self.taps.0.front().is_some_and(twice) {
                break;
            }
            let Some((tap, time, begins)) = self.taps.take(free) else {
                break;
            };
            free -= time;
            let (share, now) = (time / dt, tap.controls);
            let c = &mut mean.controls;
            c.throttle += share * (now.throttle - holds.controls.throttle);
            c.steer += share * (now.steer - holds.controls.steer);
            c.brake |= now.brake;
            c.handbrake |= now.handbrake;
            mean.held = mean.held.with(tap.held);
            if begins {
                mean.tapped = mean.tapped.with(tap.tapped);
            }
        }
        mean
    }
    /// The craft the player is in.
    fn here(&self) -> &Shown {
        &self.report.crafts[self.report.helm]
    }
    /// Do it at once. Only an order that turns a parameter can fail.
    pub fn take(&mut self, command: Command) -> Vec<Fault> {
        match command {
            Command::Together => {
                if self.link.is_some() {
                    self.reset(self.report.map, self.report.site);
                } else {
                    let key = self.report.map.key;
                    let kind = oxel_server::Kind::craft(self.crafts[self.helm].0.key)
                        .unwrap_or(oxel_server::Kind::Pickup);
                    if let Err(error) =
                        crate::join::menu::enter(key, kind).and_then(|game| self.join(game))
                    {
                        self.report.notice = Some("Could not join the local game");
                        eprintln!("Local host: {error:#}");
                    }
                }
            }
            Command::Enter(card) if self.link.is_some() => self
                .link
                .as_mut()
                .expect("joined")
                .select(card, &self.report.crafts[self.helm]),
            Command::Rescue if self.link.is_some() => {
                self.link.as_mut().expect("joined").rescue();
            }
            Command::Orders(orders) => self.orders = Some(orders),
            Command::Sound(feed) => {
                self.sound.feed = feed;
                self.sound.change(&mut self.world, self.bodies.as_ref());
            }
            Command::Listen(ears) => self.sound.ears = Some(ears),
            Command::Tap(helm) => self.taps.push(helm),
            Command::Release => self.taps.0.clear(),
            Command::Stroke(at, brush) => self.strokes.push((at, brush)),
            Command::Step => self.steps += 1,
            Command::Rescue if self.report.site.show.is_some() => {
                self.reset(self.report.map, self.report.site)
            }
            Command::Rescue => {
                // A new ship stands where the first one stood.
                if self.home.is_some() && self.here().flight.is_some() {
                    self.travel(Move::Home);
                }
                self.recover(self.helm);
                if self.crafts[self.helm].0.is_person() {
                    for i in 0..self.crafts.len() {
                        if i != self.helm && self.crafts[i].1.lost(&self.world) {
                            self.recover(i);
                        }
                    }
                }
                self.strokes.0.clear();
            }
            Command::Enter(card) => {
                if self.report.site.show.is_none() {
                    self.enter(card);
                }
            }
            Command::Lay { .. } if self.link.is_some() => {}
            Command::Lay {
                card,
                at,
                heading,
                tilt,
                above,
                bars,
            } => {
                let i = self.put(card, at, heading);
                self.crafts[i].1.lay(tilt, above, bars);
            }
            Command::Reset(map, site) => self.reset(map, site),
            Command::Fresh(map, site) => {
                if (map, site) == (self.report.map, self.report.site) {
                    self.start_fresh();
                }
            }
            Command::Arrive(files) => self.finish_arrival(files),
            Command::Tune(order) => return self.tune(&order),
            // Perhaps they want to go somewhere else by now.
            Command::Pack(to) => drop(to.send(self.tuned.clone())),
            Command::Tree(aim) => {
                let card = self.crafts[self.helm].0;
                if card.is_person() {
                    let here = self.crafts[self.helm].1.show(&self.world);
                    // Carrying a vehicle winch hook: tie that exact hook to a nearby tree, or drop it.
                    if let Some((slot, hook)) = self.crafts[self.helm].1.carried_hook() {
                        if let Some(woods) = &mut self.woods {
                            let target_aim = aim.or_else(|| {
                                let head = here.heading();
                                Some((here.at, [head.sin(), 0., head.cos()]))
                            });
                            let hooks = [hook];
                            woods.cable(&mut self.world, slot, &hooks, target_aim);
                        }
                        self.crafts[self.helm]
                            .1
                            .tree_tool(crate::craft::TreeTool::DropHook);
                        return vec![];
                    }
                    if let Some(woods) = &self.woods
                        && let Some(target) = woods.find_saw(&self.world, here.at, aim)
                    {
                        let job = crate::craft::person::SawJob::begin(
                            &woods.forest,
                            &self.world,
                            target.which,
                            here.heading(),
                        );
                        self.crafts[self.helm]
                            .1
                            .tree_tool(crate::craft::TreeTool::Saw(job));
                        return vec![];
                    }
                    // Near a vehicle with winch hooks: pick up the winch hook and rope in both hands.
                    let found_hook = self.crafts.iter().find_map(|(c, _)| {
                        if c.hooks.is_empty() {
                            return None;
                        }
                        let slot = if c.is_pickup() {
                            Some(Domain::PICKUP)
                        } else {
                            self.bumps.slot(c)
                        }?;
                        let ports = self.world.ports();
                        let body = self.world.graph().look(&ports.bodies).last(slot)?[0];
                        let turn = DQuat::from_array(body.turn);
                        let best = c.hooks.iter().copied().min_by(|a, b| {
                            let da = body
                                .at
                                .translated((turn * DVec3::from_array(*a)).to_array())
                                .relative_to(here.at);
                            let db = body
                                .at
                                .translated((turn * DVec3::from_array(*b)).to_array())
                                .relative_to(here.at);
                            DVec3::from_array(da)
                                .length()
                                .total_cmp(&DVec3::from_array(db).length())
                        })?;
                        let at = body
                            .at
                            .translated((turn * DVec3::from_array(best)).to_array());
                        let dist = DVec3::from_array(at.relative_to(here.at)).length();
                        (dist < c.reach).then_some((slot, best))
                    });
                    if let Some((slot, best)) = found_hook {
                        self.crafts[self.helm]
                            .1
                            .tree_tool(crate::craft::TreeTool::PickHook(slot, best));
                    } else {
                        self.crafts[self.helm]
                            .1
                            .tree_tool(crate::craft::TreeTool::Stow);
                    }
                    return vec![];
                }
                let slot = if card.is_pickup() {
                    Some(Domain::PICKUP)
                } else {
                    self.bumps.slot(card)
                };
                if let (Some(woods), Some(slot)) = (&mut self.woods, slot) {
                    woods.cable(&mut self.world, slot, card.hooks, aim);
                }
            }
        }
        vec![]
    }
    /// Use the player and the bodies about to move, even with the camera detached.
    fn traffic(&mut self, focus: Option<Location>) -> Detail {
        let mut pickup = Detail::Full;
        if !self.features.traffic.enabled || self.crafts.len() < 2 {
            return pickup;
        }
        let card = self.crafts[self.helm].0;
        let ports = self.world.ports();
        let bodies = self.world.graph().look(&ports.bodies);
        let truck = bodies.last(Domain::PICKUP).and_then(|b| b.first());
        let driver = if card.is_pickup() {
            truck
        } else {
            self.bumps
                .slot(card)
                .and_then(|slot| bodies.last(slot)?.first())
        };
        let Some(at) = focus.or_else(|| driver.map(|b| b.at)) else {
            return pickup;
        };
        let velocity = driver.map_or([0.; 3], |b| b.speed([0.; 3]));
        let guests = self.crafts.iter_mut().filter_map(|(_, c)| c.traffic());
        let reference = if card.is_pickup() {
            None
        } else {
            self.world
                .pickup()
                .zip(truck)
                .map(|(vehicle, body)| Candidate {
                    at: body.at,
                    vehicle,
                    asleep: self.world.diagnostics().pickup_asleep,
                    next: &mut pickup,
                })
        };
        // One live craft per card, including the reference pickup.
        let mut live = reference.into_iter().chain(guests);
        let mut cars: [_; FLEET.len()] = std::array::from_fn(|_| live.next());
        self.features.traffic.choose(&[(at, velocity)], &mut cars);
        pickup
    }
    /// Pass the held orders on to the world.
    pub fn obey(&mut self) {
        self.cover();
        let Some(orders) = &self.orders else { return };
        // An experiment brings its own weather.
        if self.report.site.show.is_some() {
            return;
        }
        match orders.observer {
            Some(target) => self.world.set_observer(target),
            None => self.world.follow(),
        }
        // The weather is that of the map, wherever a ship takes the player.
        let passes = orders.passes.filter(|_| self.home.is_none());
        let before = self.overhead.turn();
        self.overhead.obey(
            &mut self.world,
            &self.report.map.climate,
            passes,
            self.patient,
        );
        // The first forecast can arrive after the saved world. Choosing
        // another sky later changes the origin and clock of the wind.
        if before != self.overhead.turn() {
            if self.overhead.restoring
                && let Some(air) = &mut self.report.changes
            {
                Arc::make_mut(air).anchor(&self.world.clouds());
            } else {
                self.report.changes = None;
                self.world.save_clouds(None);
            }
        }
        if passes.is_none() || self.overhead.turn().is_some() {
            self.overhead.restoring = false;
        }
        // Under a sky only the tide listens.
        self.world
            .set_weather(orders.rain, orders.temperature, orders.tide);
        self.world.set_wind(orders.wind);
        let (toward, beam) = self.report.map.sunbeam();
        let beam = if orders.rain > 0. { 0. } else { beam };
        self.world.set_sun(toward, beam);
    }
}

/// What the player has tuned of the planet, before there is a field.
struct PlanetRef<'a>(&'a mut Tuned<Covering>);
impl Params for PlanetRef<'_> {
    fn params(&mut self, to: &mut Walk<'_>) {
        to.group("planet", |to| self.0.params(to));
    }
}

/// Each craft under the name of its card, in the order of the fleet, wherever it is, and
/// then what the lab itself does.
impl Params for Field {
    fn params(&mut self, to: &mut Walk<'_>) {
        to.group("features", |to| self.features.params(to));
        if let Some(bodies) = &self.bodies {
            to.group("surface friction", |to| bodies.params(&mut self.world, to));
        }
        to.group("clouds", |to| self.heaven.params(to));
        to.group("ground", |to| {
            self.storage.params(to);
            to.group("ruts", |to| self.marks.params(to));
            to.group("soil", |to| self.soil.params(to));
        });
        for card in FLEET {
            let away = self.home.iter_mut().flat_map(|h| &mut h.crafts);
            let here = self.crafts.iter_mut().chain(away).chain(&mut self.yard);
            for (_, craft) in here.filter(|(c, _)| *c == card) {
                if let Some(craft) = craft.params() {
                    to.group(card.key, |to| craft.params(to));
                }
                if let Some(rider) = craft.rider() {
                    to.group("person", |to| rider.params(to));
                }
            }
        }
        if let Some(woods) = &mut self.woods {
            woods.params(to);
        }
        to.group("getting out", |to| self.exit.params(to));
        to.group("planet", |to| self.planet.params(to));
        to.group("world", |to| self.nature.params(to));
        to.group("dirt", |to| self.habits.params(to));
        to.group("things", |to| self.things.rules.params(to));
    }
}

impl Simulation for Field {
    /// All that one frame asks for. No tick starts between two parts of it.
    type Command = Vec<Command>;
    type State = Report;
    type Picture = refine::Landscape;

    fn command(&mut self, frame: Vec<Command>) {
        for command in frame {
            for fault in self.take(command) {
                eprintln!("{fault}");
            }
        }
    }

    fn step(&mut self, dt: f64) -> bool {
        let began = Instant::now();
        let mut store_wait = std::time::Duration::ZERO;
        let mut store_wait_before = self.world.store_wait_time();
        self.report.store_wait_ms = 0.;
        if self.files.is_none() {
            return false;
        }
        self.obey();
        self.weigh();
        self.report.applied = None;
        let Some(orders) = self.orders else {
            return false;
        };
        let single = self.steps > 0;
        self.steps = self.steps.saturating_sub(1);
        if orders.paused && !single {
            self.session(None, dt);
            self.taps.0.clear();
            return false;
        }
        self.sources.clear();
        self.blasts.clear();
        // Clicks first, and what is left of the tick for a button that is down.
        // An experiment is only for the eyes.
        let on_foot = self.crafts[self.helm].0.is_person();
        let shovel_brush = |b: Brush| {
            on_foot
                && matches!(
                    b.tool,
                    oxel_ground::Tool::Excavate
                        | oxel_ground::Tool::Grade
                        | oxel_ground::Tool::PourSoil
                )
        };
        let mut person_click = None;
        let mut free = if self.report.site.show.is_none() {
            dt
        } else {
            0.
        };
        while free > 1e-9
            && let Some(((at, brush), time)) = self
                .strokes
                .take(free)
                .map(|(s, time, _)| (s, time))
                .or(orders.stroke.map(|s| (s, free)))
        {
            free -= time;
            if shovel_brush(brush) {
                if person_click.is_none() {
                    person_click = Some((at, brush));
                }
                continue;
            }
            if let Some(link) = &mut self.link {
                link.stroke(at, brush.tool);
            } else {
                let [kg, push] = self.world.brush_with_air(at, brush, time);
                if kg > 0. {
                    let mut from = at;
                    from.local[1] = self.world.sample(at).height;
                    self.blasts.push(weather::Source::dust(
                        from,
                        brush.radius,
                        push / dt,
                        kg / dt,
                    ));
                }
            }
            self.sound.stroke(at, brush);
            // Roots notice a hole that is dug beside them.
            if let Some(woods) = &self.woods {
                woods.forest.watch(&mut self.world, Some(at));
            }
        }
        let worker = if self.crafts[self.helm].0.bench {
            self.crafts[self.helm].1.bench_worker(&self.world)
        } else {
            None
        };
        for (card, craft) in &mut self.crafts {
            if card.is_person() {
                craft.attend(worker);
            }
        }
        if on_foot && self.link.is_none() {
            self.choose_hold();
        }
        let helm = self.hands(orders.helm, dt);
        for (i, (_, craft)) in self.crafts.iter_mut().enumerate() {
            craft.steer((i == self.helm).then_some(&helm), dt);
        }
        let run = self
            .crafts
            .iter_mut()
            .find_map(|(_, craft)| craft.run(&mut self.world, dt));
        if let Some(goes_on) = run {
            self.report.applied = goes_on.then_some(helm);
            store_wait += self
                .world
                .store_wait_time()
                .saturating_sub(store_wait_before);
            self.report.store_wait_ms = store_wait.as_secs_f64() * 1000.;
            self.report.step_cpu_ms = began.elapsed().as_secs_f64() * 1000.;
            return goes_on;
        }
        if let Some(to) = self.crafts[self.helm].1.change() {
            store_wait += self
                .world
                .store_wait_time()
                .saturating_sub(store_wait_before);
            self.travel(to);
            store_wait_before = self.world.store_wait_time();
        }
        for (_, craft) in &mut self.crafts {
            craft.act(&mut self.world, dt);
        }
        if on_foot {
            let tool_order = crate::craft::ToolOrder {
                tool: orders.tool,
                stroke: orders.stroke.filter(|(_, b)| shovel_brush(*b)),
                click: person_click,
            };
            let out = self.crafts[self.helm]
                .1
                .use_tool(&mut self.world, tool_order, dt);
            if let Some((at, brush, time)) = out.bite {
                if let Some(link) = &mut self.link {
                    link.stroke(at, brush.tool);
                } else {
                    self.world.brush(at, brush, time);
                }
                self.sound.stroke(at, brush);
                if let Some(woods) = &self.woods {
                    woods.forest.watch(&mut self.world, Some(at));
                }
            }
        }
        if self.link.is_none() {
            let bike = self.crafts.iter().position(|(c, _)| c.key == "motorcycle");
            if let Some(i) = bike
                && let Ok([(_, walker), (_, bike)]) = self.crafts.get_disjoint_mut([self.helm, i])
            {
                let who = if on_foot { walker.walker() } else { None };
                bike.guide(who, &helm, dt);
            }
            // The way out for whoever is stuck comes before anything about the bike.
            let who = self.crafts[self.helm].1.says();
            self.report.says = who.or(bike.and_then(|i| self.crafts[i].1.says()));
        }
        self.bumps.meet(&mut self.world, &mut self.crafts);
        if let Some(woods) = &mut self.woods {
            woods.grow(&mut self.world);
            let held = |key| f64::from(self.helm == 0 && helm.held.has(key));
            woods.wind(&mut self.world, held(egui::Key::Q) - held(egui::Key::Z));
        }
        let drive = self
            .crafts
            .iter()
            .find_map(|(_, c)| c.drive())
            .unwrap_or_default();
        for (_, craft) in &mut self.crafts {
            if let Moves::Away = craft.moves() {
                craft.alone(dt);
            }
        }
        let helmed = &mut self.crafts[self.helm].1;
        let focus = helmed.here(&self.world).or_else(|| match helmed.moves() {
            Moves::Itself(craft) => Some(craft.at()),
            Moves::World | Moves::Away => None,
        });
        let player = focus.or_else(|| self.world.has_pickup().then(|| self.world.pose().position));
        let tied = self.woods.as_ref().and_then(|woods| woods.tied());
        for (card, craft) in &mut self.crafts {
            let on_line = tied.is_some() && self.bumps.slot(card) == tied;
            craft.observe(player.as_slice(), on_line);
        }
        let pickup = self.traffic(focus);
        self.things.gather(&mut self.world);
        let mut met = self.bumps.guests(&mut self.crafts);
        let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
        let result = Self::step_with_cuts(&mut self.world, self.woods.as_ref(), |world| {
            world.step_among_at(pickup, dt, drive, focus, &mut guests);
        });
        drop(guests);
        drop(met);
        if let Err(error) = result {
            self.save_failed(error);
        }
        if self.link.is_none()
            && let Some(release) = self.crafts[self.helm].1.spill()
        {
            let card = Card::find("person").expect("the rider can get off");
            self.helm = self.put(card, release.pose.place, 0.);
            let rider = self.crafts[self.helm]
                .1
                .walker()
                .expect("the walker just placed");
            release.land(rider);
            self.taps.0.clear();
        } else if let Some(next) = self.crafts[self.helm].1.dismount() {
            self.enter(next);
        }
        self.session(Some(helm), dt);
        // Refresh bench grips after the step so rendered hands never lag moving tools by one tick.
        if self.crafts[self.helm].0.bench {
            let fresh = self.crafts[self.helm].1.bench_worker(&self.world);
            for (card, craft) in &mut self.crafts {
                if card.is_person() {
                    craft.refresh_attend(fresh);
                }
            }
        }
        self.things.follow(&mut self.world);
        if let Some(drifts) = &self.drifts {
            let eye = orders
                .observer
                .or(focus)
                .unwrap_or(if self.world.has_pickup() {
                    self.world.pose().position
                } else {
                    self.seen
                });
            drifts.show(&mut self.world, eye);
        }
        self.stir_clouds(dt);
        self.report.applied = Some(helm);
        self.due = self.features.coats.then_some(dt);
        store_wait += self
            .world
            .store_wait_time()
            .saturating_sub(store_wait_before);
        self.report.store_wait_ms = store_wait.as_secs_f64() * 1000.;
        self.report.step_cpu_ms = began.elapsed().as_secs_f64() * 1000.;
        true
    }

    fn state(&mut self) -> Report {
        self.read(|_| ()).0
    }

    /// Both only read the finished step: the ears listen while a worker notes what changed on
    /// the ground.
    fn read<R: Send>(&mut self, take: impl FnOnce(View<'_>) -> R + Send) -> (Report, R) {
        self.check_store();
        self.look();
        let mut sound = std::mem::take(&mut self.sound);
        let view = self.view();
        let (taken, ()) = Domain::meanwhile(
            || take(view),
            || {
                sound.publish(
                    &self.world,
                    &self.crafts,
                    &self.report,
                    self.bodies.as_ref(),
                );
            },
        );
        self.sound = sound;
        (self.report.clone(), taken)
    }

    fn view(&self) -> View<'_> {
        let (world, here) = (&self.world, self.seen);
        self.orders.map_or(
            View {
                world,
                centre: here,
                radius_m: self.sees.0,
                // Before the first orders, cover the whole horizon with the
                // smallest grid. The first orders carry the chosen detail, and
                // untouched horizon tiles refine beside the first ticks even
                // with a store attached.
                detail: if self.patient { self.sees.1 } else { 0 },
            },
            |o| View {
                world,
                centre: o.observer.unwrap_or(here),
                radius_m: o.radius_m,
                detail: o.detail,
            },
        )
    }
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::craft::Keys;
    use oxel_ground::{
        Controls, Tool,
        systems::{
            params::Value,
            pieces::{Piece, Shape},
        },
    };
    use oxel_plants::forest::Drawn;

    const DT: f64 = 1. / 60.;

    #[test]
    fn a_blast_feeds_the_air_only_when_a_shot_leaves_the_ground() {
        let mut field = grounds();
        let at = field.world.pose().position.translated([6., 0., 6.]);
        let brush = Brush {
            tool: Tool::Blast,
            strength: 10.,
            ..Brush::default()
        };
        let Command::Orders(mut orders) = driving(field.report.map) else {
            unreachable!()
        };
        orders.stroke = Some((at, brush));
        field.command(vec![Command::Orders(orders)]);
        assert!(field.step(0.5 * DT));
        assert!(field.report.changes.is_none());
        assert!(field.step(0.5 * DT));
        let air = field.report.changes.as_ref().unwrap();
        assert!(air.wakes.puffs().any(|p| p.haze() < 0.));
        assert!(air.wakes.puffs().all(|p| p.haze() <= 0.));
    }

    #[test]
    fn blast_on_dry_ground_raises_a_rolling_dust_skirt() {
        let mut field = grounds();
        let at = field.world.pose().position.translated([6., 0., 6.]);
        let brush = Brush {
            tool: Tool::Blast,
            radius: 4.,
            strength: 12.,
            ..Brush::default()
        };
        let Command::Orders(mut orders) = driving(field.report.map) else {
            unreachable!()
        };
        orders.stroke = Some((at, brush));
        field.command(vec![Command::Orders(orders)]);
        assert!(field.step(DT));
        let Command::Orders(mut coast) = driving(field.report.map) else {
            unreachable!()
        };
        coast.stroke = None;
        field.command(vec![Command::Orders(coast)]);
        for _ in 0..60 {
            assert!(field.step(DT));
        }
        let air = field.report.changes.as_ref().unwrap();
        let puffs: Vec<_> = air.wakes.puffs().filter(|p| p.haze() < 0.).collect();
        let linked = puffs.iter().filter(|p| p.linked).count();
        assert!(linked >= 8, "expected linked skirt ring, got {linked}");
        let (x_lo, x_hi, y_lo, y_hi) = puffs.iter().fold(
            (
                f64::INFINITY,
                f64::NEG_INFINITY,
                f64::INFINITY,
                f64::NEG_INFINITY,
            ),
            |(xl, xh, yl, yh), p| {
                (
                    xl.min(p.at[0]),
                    xh.max(p.at[0]),
                    yl.min(p.at[1]),
                    yh.max(p.at[1]),
                )
            },
        );
        let (span_x, span_y) = (x_hi - x_lo, y_hi - y_lo);
        assert!(
            span_x > 8. && span_y > 8.,
            "dust skirt span ({span_x:.2}, {span_y:.2}) m too narrow"
        );
    }

    #[test]
    fn only_a_live_fire_adds_smoke_to_the_world() {
        let mut field = grounds();
        field.stir_clouds(DT);
        assert!(field.report.changes.is_none());
        let at = Location::new(20., 15., 0.);
        field.fires.push(weather::Source::fire(at, 3., 2e6, 0.2));
        field.command(vec![driving(field.report.map)]);
        assert!(field.step(DT));
        let smoked = |field: &Field| {
            field
                .report
                .changes
                .as_ref()
                .unwrap()
                .wakes
                .puffs()
                .filter_map(|p| {
                    if let oxel_ground::sky::billows::Cargo::Smoke(kg) = p.cargo {
                        Some(kg)
                    } else {
                        None
                    }
                })
                .sum::<f64>()
        };
        let kg = smoked(&field);
        assert!((kg - DT * 0.2).abs() < 1e-9);
        field.fires.clear();
        assert!(field.step(DT));
        assert_eq!(smoked(&field), kg);
    }

    #[test]
    fn cloud_store_belongs_to_one_world() {
        let mut field = grounds();
        field.report.changes = Some(Arc::new(Changes::new(0.)));
        field
            .fires
            .push(weather::Source::fire(Location::ZERO, 1., 1e5, 0.01));
        field.reset(field.report.map, field.report.site);
        assert!(field.fires.is_empty());
        assert!(field.report.changes.is_none());
    }

    #[test]
    fn the_window_never_waits_for_a_coat_to_be_cut() {
        use crate::{game::Game, options::Options, tuning::Habits};
        use clap::Parser;
        let dir = tempfile::tempdir().unwrap();
        let mut opts = Options::parse_from(["lab", "--map", "grounds"]);
        opts.store = Some(dir.path().to_owned());
        let (_, mut field) = Game::start(
            &opts,
            opts.site().unwrap(),
            Some((&Habits::default(), &Land::default())),
        )
        .unwrap();
        assert_eq!(field.wardrobe.as_ref().unwrap().blocking_cuts, 0);
        let view = field.view();
        let mut mesh = oxel_ground::Mesh::default();
        view.world
            .look(view.centre, view.radius_m, view.detail, &mut mesh);
        // 75,985 samples including the overlap between levels and the outer edges.
        let read = mesh.places_read();
        assert!(
            read > 0 && read <= 76_000,
            "{read} places in the first picture"
        );
        // Even with a real slot, the opening mesh needs neither a file
        // read nor a speculative tyre contact. Orders take effect on arrival.
        field.warm();
        assert!(!field.step(STEP));
        assert_eq!(field.world.diagnostics().time, 0.);
        assert!(dir.path().read_dir().unwrap().next().is_none());
        field.command(vec![Command::Arrive(Files::new(&opts, None)), orders(true)]);
        assert!(field.world.store_enabled());
        assert!(field.world.diagnostics().time > 0.);
        assert!(field.report.save_error.is_none());
        let chosen = field.view();
        assert_eq!((chosen.detail, chosen.radius_m), (1, 300.));
    }

    #[test]
    fn a_shared_game_does_not_start_coats_for_the_discarded_local_fleet() {
        let map = crate::maps::find("grounds").unwrap();
        let field = Field::prepare(
            (map, &map.sites[0]),
            42,
            None,
            Configuration::default(),
            Start::Joining(&Land::default()),
        );
        assert!(field.wardrobe.is_none());
    }

    fn grounds() -> Field {
        let map = crate::maps::find("grounds").unwrap();
        Field::new(map, &map.sites[0], 42, None)
    }

    #[test]
    fn a_pass_that_finishes_asleep_counts_once() {
        use systems::{Io, Next, Span, Step};
        let mut field = grounds();
        field
            .world
            .graph_mut()
            .add("once", Step::new(0), |_| |_: &Io, _: Span| Next::Sleep);
        field.command(vec![driving(field.report.map)]);
        assert!(field.step(DT));
        assert!(field.took().contains_key("once"));
        assert!(field.step(DT));
        assert!(!field.took().contains_key("once"));
    }

    #[test]
    fn distant_vehicles_follow_the_player_and_the_scene_budget() {
        use oxel_ground::systems::params::Layer;
        let mut field = grounds();
        let site = field.report.map.scope(field.report.site);
        let mut settings = Configuration::default();
        let enabled = |on| {
            Order::Set(
                "features/distant vehicles/enabled".into(),
                Value::Switch(on),
            )
        };
        settings.edit(site, Layer::Game, &enabled(true));
        settings.edit(site, Layer::World, &enabled(false));
        assert!(field.tune(&Order::Load(settings.clone())).is_empty());
        assert!(!field.features.traffic.enabled);
        settings.edit(site, Layer::Scene, &enabled(true));
        settings.edit(
            site,
            Layer::Scene,
            &Order::Set(
                "features/distant vehicles/extra full vehicles".into(),
                Value::Number(0.),
            ),
        );
        assert!(field.tune(&Order::Load(settings)).is_empty());
        let at = field.world.pose().position.translated([0., 0., 100.]);
        let sedan = Card::find("sedan").unwrap();
        let guest = field.put(sedan, at, 0.);
        let Command::Orders(mut held) = orders(false) else {
            unreachable!()
        };
        held.observer = Some(at);
        field.command(vec![Command::Orders(held)]);
        let details = |f: &mut Field| {
            for _ in 0..3 {
                assert!(f.step(DT));
            }
            let Some(crate::sound::Source::Road(car)) = f.crafts[guest].1.source(&f.world) else {
                unreachable!()
            };
            [f.world.pickup().unwrap().detail(), car.detail()]
        };
        use Detail::{Far, Full};
        assert_eq!(details(&mut field), [Full, Far]);
        field.enter(sedan);
        assert_eq!(details(&mut field), [Far, Full]);
        assert!(field.tune(&enabled(false)).is_empty());
        assert_eq!(details(&mut field), [Full, Full]);
    }

    #[test]
    fn launch_pad_can_stay_fine_from_the_beach() {
        let map = crate::maps::find("lake").unwrap();
        let mut field = Field::new(map, map.site(Some("beach")).unwrap(), 42, None);
        let pad = landing_zone().centre;
        assert_eq!(field.world.active_pitch(pad), None);
        assert!(
            field
                .tune(&Order::Set(
                    "features/launch pad/pin".into(),
                    Value::Switch(true)
                ))
                .is_empty()
        );
        assert_eq!(field.world.active_pitch(pad), Some(oxel_ground::CELL));
        assert!(
            field
                .tune(&Order::Reset("features/launch pad".into()))
                .is_empty()
        );
        assert_eq!(field.world.active_pitch(pad), None);
    }

    #[test]
    fn terrain_resolution_follows_local_settings_between_sites() {
        use oxel_ground::systems::params::Layer;
        let mut field = grounds();
        let (map, site) = (field.report.map, field.report.site);
        let mut settings = Configuration::default();
        settings.edit(
            map.scope(site),
            Layer::Scene,
            &Order::Set("features/resolution/fine/x".into(), Value::Number(9.)),
        );
        assert!(field.tune(&Order::Load(settings)).is_empty());
        assert_eq!(field.world.resolution().fine.x, 9.);
        field.reset(map, &map.sites[1]);
        assert_eq!(field.world.resolution(), oxel_ground::Resolution::default());
        field.reset(map, site);
        assert_eq!(field.world.resolution().fine.x, 9.);
    }

    #[test]
    fn turning_coats_off_releases_surfaces_and_removes_wheel_load() {
        let map = crate::maps::find("grounds").unwrap();
        let coats = |on| Order::Set("features/coats".into(), Value::Switch(on));
        let mut tuned = Configuration::default();
        tuned.note(&coats(false));
        let mut field = Field::tuned(map, &map.sites[0], 42, None, tuned);
        assert!(field.wardrobe.is_none());
        assert!(field.report.crafts.iter().all(|c| c.coats.is_none()));
        assert!(field.tune(&coats(true)).is_empty());
        field.look();
        let pickup = |field: &Field| {
            let shown = field
                .report
                .crafts
                .iter()
                .find(|c| c.card.is_pickup())
                .unwrap();
            let body = shown.coats.as_ref().unwrap()[0].as_ref().unwrap();
            Arc::downgrade(&body.cut)
        };
        let cut = pickup(&field);
        field.world.wheel_wears(
            0,
            oxel_vehicle::CoatLoad {
                kg: 1.,
                ..Default::default()
            },
            0.5,
        );
        assert!(field.tune(&coats(false)).is_empty());
        assert_eq!(field.world.pose().wheels[0].coating, 0.);
        field.command(vec![drives(0.)]);
        assert!(field.step(DT));
        let report = field.state();
        assert!(report.crafts.iter().all(|c| c.coats.is_none()));
        assert!(cut.upgrade().is_none());
        assert!(field.wardrobe.is_none());
        assert_eq!(field.coats_ms, 0.);
        assert!(field.tune(&coats(true)).is_empty());
        field.look();
        assert!(pickup(&field).upgrade().is_some());
    }

    impl Field {
        /// See [`crate::sound::Link::looked_at`].
        pub(crate) fn looked_at(&mut self) -> [bool; crate::craft::FLEET.len()] {
            self.sound.looked_at()
        }
        /// Leave a craft there without anybody in it.
        pub(crate) fn park(&mut self, card: &'static Card, at: Location) {
            self.put(card, at, 0.);
        }
        /// Every craft with wheels, and whether it makes a sound or holds the player.
        pub(crate) fn road_sounds(&self) -> Vec<(&'static Card, bool)> {
            let sounds = |(i, (card, craft)): (usize, &(&'static Card, Box<dyn Craft>))| {
                let Some(crate::sound::Source::Road(v)) = craft.source(&self.world) else {
                    return None;
                };
                let machine = oxel_machine_sound::Machine::vehicle(Default::default(), v);
                Some((*card, i == self.helm || !machine.is_silent()))
            };
            self.crafts.iter().enumerate().filter_map(sounds).collect()
        }
    }

    /// A world makes no tick before somebody plays. Here they do, and step on it this much.
    pub(crate) fn drives(throttle: f64) -> Command {
        let Command::Orders(mut o) = orders(false) else {
            unreachable!("they are orders")
        };
        o.helm.controls.throttle = throttle;
        Command::Orders(o)
    }
    pub(crate) fn orders(paused: bool) -> Command {
        Command::Orders(Orders {
            observer: None,
            rain: 0.,
            temperature: 10.,
            wind: Wind::default(),
            passes: None,
            tide: false,
            stroke: None,
            tool: oxel_ground::Tool::Drive,
            helm: Helm::default(),
            paused,
            radius_m: 300.,
            detail: 1,
            tuning: false,
        })
    }
    /// The usual day of a map, at full throttle.
    fn driving(map: &'static Map) -> Command {
        let Command::Orders(mut o) = orders(false) else {
            unreachable!()
        };
        (o.wind, o.temperature) = (map.wind, map.temperature);
        o.helm.controls.throttle = 1.;
        Command::Orders(o)
    }
    fn tap() -> Command {
        Command::Tap(Helm {
            controls: Controls {
                throttle: 1.,
                ..Default::default()
            },
            ..Default::default()
        })
    }
    /// Throttle in each tick, when these frames arrive before it.
    fn throttle(ticks: Vec<Vec<Vec<Command>>>) -> Vec<Option<f64>> {
        let mut field = grounds();
        field.command(vec![orders(false)]);
        field.step(DT);
        ticks
            .into_iter()
            .map(|frames| {
                frames.into_iter().for_each(|f| field.command(f));
                field.step(DT);
                field.report.applied.map(|h| h.controls.throttle)
            })
            .collect()
    }

    #[test]
    fn a_tap_lasts_one_tick_and_a_pause_forgets_it() {
        let seen = throttle(vec![
            vec![vec![tap(), orders(false)], vec![orders(false)]],
            vec![],
            vec![vec![tap(), orders(false)], vec![orders(true)]],
            vec![vec![orders(false)]],
        ]);
        assert_eq!(seen, [Some(1.), Some(0.), None, Some(0.)]);
    }

    /// A tap gives the same push and a click the same hole at any number of ticks, and
    /// a key that switches something does so once.
    #[test]
    fn taps_and_clicks_last_as_long_at_any_number_of_ticks() {
        let brush = Brush {
            tool: Tool::Excavate,
            ..Default::default()
        };
        let done = [15., 60., 144., 240.].map(|rate: f64| {
            let mut field = grounds();
            let at = field.world.pose().position.translated([6., 0., 6.]);
            let before = field.world.sample(at).height;
            let key: Keys = [egui::Key::B].into_iter().collect();
            let Command::Tap(helm) = tap() else {
                unreachable!()
            };
            field.command(vec![
                Command::Stroke(at, brush),
                Command::Tap(Helm {
                    tapped: key,
                    ..helm
                }),
                orders(false),
            ]);
            let (mut push, mut switched) = (0., 0);
            for _ in 0..(0.2 * rate) as u32 {
                field.step(1. / rate);
                let hands = field.report.applied.unwrap();
                push += hands.controls.throttle / rate;
                switched += u32::from(hands.tapped.has(egui::Key::B));
            }
            assert_eq!(switched, 1, "at {rate}");
            [push, before - field.world.sample(at).height]
        });
        for [push, hole] in done {
            assert!((push - BRIEF_S).abs() < 1e-9 && hole > 1e-4, "{done:?}");
            assert!((hole / done[1][1] - 1.).abs() < 0.03, "{done:?}");
        }
    }

    /// Also before the planet is made, and on maps without it.
    #[test]
    fn the_snow_line_of_the_menu_reaches_the_planet() {
        let mut field = grounds();
        let line = Order::Set("planet/snow line".into(), Value::Number(-1500.));
        assert_eq!(field.tune(&line), []);
        field.command(vec![orders(false)]);
        field.step(DT);
        assert_eq!(places::covering().snow, -1500.);
        assert_eq!(field.tune(&Order::Reset("planet".into())), []);
        field.step(DT);
        assert_eq!(places::covering(), Covering::default());
    }

    /// The land was made before anybody asked what the player had tuned.
    #[test]
    fn a_map_begins_on_the_planet_that_was_tuned() {
        let mut field = grounds();
        let sea = Order::Set("planet/sea level".into(), Value::Number(30.));
        assert_eq!(field.tune(&sea), []);
        assert_eq!(places::covering().sea, 30.);
        let kept = field.tuned.clone();
        assert_eq!(field.tune(&Order::Reset("planet".into())), []);
        assert_eq!(places::covering(), Covering::default());
        let map = field.report.map;
        let next = Field::tuned(map, &map.sites[0], 1, None, kept);
        assert_eq!((places::covering().sea, next.planet.sea), (30., 30.));
        places::cover(Covering::default());
    }

    /// Also in a boat that is built after the order, on another map.
    #[test]
    fn what_was_tuned_holds_for_crafts_that_come_later() {
        let mut field = grounds();
        let power = |f: &mut Field| {
            let all = Configuration::of("", f).values;
            all.get("boat/engine/total power").cloned()
        };
        let order = Order::Set("boat/engine/total power".into(), Value::Number(4e5));
        // There is no boat on land, but one waits in the yard.
        assert_eq!(field.tune(&order), []);
        assert_eq!(field.tune(&Order::Reset("bicycle".into())).len(), 1);
        let lake = crate::maps::find("lake").unwrap();
        field.command(vec![Command::Reset(lake, &lake.sites[0])]);
        field.command(vec![Command::Enter(Card::find("boat").unwrap())]);
        assert_eq!(power(&mut field), Some(Value::Number(4e5)));
        // What it cannot hold is not remembered either.
        let wrong = Order::Set("boat/engine/total power".into(), Value::Switch(true));
        assert_eq!(field.tune(&wrong).len(), 1);
        field.retune();
        assert_eq!(power(&mut field), Some(Value::Number(4e5)));
        field.command(vec![Command::Tune(Order::Reset("boat".into()))]);
        assert_eq!(power(&mut field), None);
    }

    /// One of them waits on the map while the player sits in the other elsewhere.
    #[test]
    fn two_boats_share_their_lines_and_both_obey() {
        let lake = crate::maps::find("lake").unwrap();
        let mut field = Field::new(lake, lake.site(Some("slip")).unwrap(), 42, None);
        let boat = Card::find("boat").unwrap();
        field.yard.push((boat, (boat.build)()));
        let path = "boat/engine/total power";
        assert_eq!(field.tune(&Order::Set(path.into(), Value::Number(3e5))), []);
        let lines = field.tunings().board.rows;
        assert_eq!(lines.iter().filter(|r| r.path == path).count(), 1);
        let mut all = Board::default();
        all.read(&mut field);
        let powers: Vec<_> = all.rows.iter().filter(|r| r.path == path).collect();
        assert_eq!(powers.len(), 2);
        assert!(powers.iter().all(|r| r.now == Value::Number(3e5)));
    }
    /// Both keys go down within one frame.
    #[test]
    fn who_gets_out_can_take_the_saw_at_once() {
        let lake = crate::maps::find("lake").unwrap();
        let mut field = Field::new(lake, lake.site(Some("beach")).unwrap(), 42, None);
        let person = Card::find("person").unwrap();
        field.command(vec![Command::Enter(person), Command::Tree(None)]);
        field.step(DT);
        field.look();
        assert!(field.here().card.is_person());
    }
    #[test]
    fn who_gets_out_stands_as_far_away_as_it_is_turned() {
        let lake = crate::maps::find("lake").unwrap();
        let [near, far] = [0.6, 0.9].map(|apart| {
            let mut field = Field::new(lake, lake.site(Some("beach")).unwrap(), 42, None);
            let from = field.here().at;
            get_out(&mut field, "distance", apart);
            let [x, _, z] = field.here().at.relative_to(from);
            x.hypot(z)
        });
        assert!((far / near - 1.5).abs() < 0.05, "{near} and {far} m");
    }
    /// The quay is on the right of the boat, and deep water on its left.
    #[test]
    fn who_gets_out_goes_into_the_water_only_as_deep_as_it_is_turned() {
        let lake = crate::maps::find("lake").unwrap();
        let [dry, wet] = [0.05, 2.].map(|deep| {
            let boat = Card::find("boat");
            let mut field = Field::new(lake, lake.site(Some("slip")).unwrap(), 42, boat);
            get_out(&mut field, "deepest water", deep);
            field.world.sample(field.here().at).water
        });
        assert!(dry < 0.05 && wet > 0.7, "{dry} and {wet} m");
    }
    /// Each new world has it too, but an experiment has the gravity that it was measured in.
    #[test]
    fn whoever_turns_gravity_turns_it_everywhere() {
        let find = |key| crate::maps::find(key).unwrap();
        let mut field = Field::new(find("lake"), &find("lake").sites[0], 42, None);
        let down = |field: &mut Field| {
            field.command(vec![orders(false)]);
            field.step(DT);
            pull(&field.world).down(field.here().at, systems::Time(0))
        };
        assert_eq!(down(&mut field), systems::GRAVITY);
        let path = "world/gravity";
        // The menu does not have it before everything follows, unless somebody turned it.
        let shows = |field: &mut Field| field.tunings().board.rows.iter().any(|r| r.path == path);
        assert!(!shows(&mut field));
        assert_eq!(
            field.tune(&Order::Set(path.into(), Value::Number(0.17))),
            []
        );
        assert!(shows(&mut field));
        // Twice, since it must not add up.
        for _ in 0..2 {
            assert_eq!(down(&mut field), 0.17 * systems::GRAVITY);
        }
        for (map, times) in [("hall", 1.), ("lake", 0.17)] {
            field.command(vec![Command::Reset(find(map), &find(map).sites[0])]);
            assert_eq!(down(&mut field), times * systems::GRAVITY, "{map}");
        }
        assert_eq!(field.tune(&Order::Reset(path.into())), []);
        assert_eq!(down(&mut field), systems::GRAVITY);
        assert!(!shows(&mut field));
    }
    /// Where a ship lands, the first tick already has it, and so has the map meanwhile.
    #[test]
    fn other_ground_has_the_gravity_that_was_turned() {
        let lake = crate::maps::find("lake").unwrap();
        let mut field = Field::new(lake, &lake.sites[0], 42, None);
        let turn = |field: &mut Field, by: f64| {
            let order = Order::Set("world/gravity".into(), Value::Number(by));
            assert_eq!(field.tune(&order), []);
        };
        let down = |world: &Domain| pull(world).down(Location::ZERO, systems::Time(0));
        turn(&mut field, 0.17);
        let other = Domain::new_empty(|_: [f64; 2]| oxel_ground::Column::default());
        field.travel(Move::To(Box::new(other)));
        assert_eq!(down(&field.world), 0.17 * systems::GRAVITY);
        turn(&mut field, 2.);
        field.weigh();
        let home = &field.home.as_ref().unwrap().world;
        assert_eq!([&field.world, home].map(down), [2. * systems::GRAVITY; 2]);
        field.travel(Move::Home);
        assert_eq!(down(&field.world), 2. * systems::GRAVITY);
    }
    /// Each new world gives way as it was turned, but an experiment as it was measured.
    #[test]
    fn ruts_that_were_turned_are_turned_in_each_world() {
        let find = |key| crate::maps::find(key).unwrap();
        let mut field = Field::new(find("lake"), &find("lake").sites[0], 42, None);
        let path = "ground/ruts/width of the sides";
        let order = Order::Set(path.into(), Value::Number(2.));
        assert_eq!(field.tune(&order), []);
        for (map, wide) in [("lake", 2.), ("hall", 5.), ("grounds", 2.)] {
            field.command(vec![Command::Reset(find(map), &find(map).sites[0])]);
            field.command(vec![orders(false)]);
            field.step(DT);
            assert_eq!(field.world.marks().spread, wide, "{map}");
        }
    }
    /// Soil, bank, flow, murk and roost tuning reaches each world and leaves experiments alone.
    #[test]
    fn soil_tuning_reaches_each_world_but_not_experiments() {
        let find = |key| crate::maps::find(key).unwrap();
        let mut field = Field::new(find("lake"), &find("lake").sites[0], 42, None);
        let default_gentle = oxel_ground::BankParams::default().gentle;
        let path = "ground/soil/banks/gentle slope cutoff";
        let order = Order::Set(path.into(), Value::Number(0.35));
        assert_eq!(field.tune(&order), []);
        for (map, gentle) in [("lake", 0.35), ("hall", default_gentle), ("grounds", 0.35)] {
            field.command(vec![Command::Reset(find(map), &find(map).sites[0])]);
            field.command(vec![orders(false)]);
            field.step(DT);
            assert_eq!(field.world.bank_params().gentle, gentle, "{map}");
        }
    }
    #[test]
    fn nobody_gets_out_of_a_crate_into_the_next() {
        let lake = crate::maps::find("lake").unwrap();
        for apart in [0.6, 0.95] {
            let crates = Card::find("crate");
            let mut field = Field::new(lake, lake.site(Some("beach")).unwrap(), 42, crates);
            let parts = field.here().parts.clone();
            assert_eq!(parts.len(), 8);
            get_out(&mut field, "distance", apart);
            for part in parts {
                let [x, _, z] = field.here().at.relative_to(part.at);
                assert!(x.hypot(z) > 1.2, "{} m at {apart}", x.hypot(z));
            }
        }
    }
    fn get_out(field: &mut Field, name: &str, value: f64) {
        let order = Order::Set(format!("getting out/{name}"), Value::Number(value));
        assert_eq!(field.tune(&order), []);
        field.command(vec![Command::Enter(Card::find("person").unwrap())]);
        field.look();
        assert!(field.here().card.is_person());
    }
    #[test]
    fn nobody_pours_water_into_an_experiment() {
        let hall = crate::maps::find("hall").unwrap();
        let site = hall.site(Some("dam-break-box")).unwrap();
        let water = |pour: bool| {
            let mut field = Field::new(hall, site, 42, None);
            field.command(vec![orders(false)]);
            if pour {
                let brush = Brush {
                    tool: Tool::PourWater,
                    ..Default::default()
                };
                field.command(vec![Command::Stroke(Location::ZERO, brush)]);
            }
            field.step(DT);
            field.world.inventory().water_m3
        };
        assert_eq!(water(true), water(false));
    }

    #[test]
    fn a_single_step_sees_the_tap_of_its_own_frame() {
        let seen = throttle(vec![
            vec![vec![orders(true)]],
            vec![vec![tap(), orders(true), Command::Step]],
            vec![vec![orders(true)]],
            vec![vec![orders(false)]],
        ]);
        assert_eq!(seen, [None, Some(1.), None, Some(0.)]);
    }

    #[test]
    fn a_stroke_right_before_a_pause_digs_once_after_it() {
        let mut field = grounds();
        let at = field.world.pose().position.translated([6., 0., 6.]);
        let height = |f: &Field| f.world.sample(at).height;
        let start = height(&field);
        let brush = Brush {
            tool: Tool::Excavate,
            ..Default::default()
        };
        field.command(vec![Command::Stroke(at, brush), orders(true)]);
        field.step(DT);
        assert_eq!(height(&field), start);
        field.command(vec![orders(false)]);
        field.step(DT);
        assert!(height(&field) < start - 1e-4);
    }

    #[test]
    fn an_experiment_runs_to_its_end_and_starts_again() {
        let map = crate::maps::find("hall").unwrap();
        let site = map.site(Some("dam-break-profile")).unwrap();
        let mut field = Field::new(map, site, 42, Card::find("crate"));
        field.command(vec![orders(false)]);
        let seen = |f: &mut Field| f.state().crafts[0].exhibit.clone().unwrap();
        let mut ticks = 0;
        while field.step(DT) {
            ticks += 1;
        }
        let end = seen(&mut field);
        assert!((f64::from(ticks) * DT - end.lasts).abs() < DT && end.time >= end.lasts - DT);
        let wet = |f: &Field| f.world.sample(Location::new(0., 0., 1.)).liquid;
        assert!(wet(&field) > 0.08, "{} m", wet(&field));
        field.command(vec![Command::Rescue]);
        assert!(seen(&mut field).time == 0. && wet(&field) < 0.05 && field.report.epoch == 1);
        // And from there to a map with a pickup.
        let grounds = crate::maps::find("grounds").unwrap();
        field.command(vec![Command::Reset(grounds, &grounds.sites[0])]);
        assert!(field.world.has_pickup() && field.step(DT));
    }

    /// The pickup has a slot even in an empty world. Only actual tyres can go
    /// to the renderer, including on the first picture after changing site.
    #[test]
    fn only_the_wheels_in_each_fixture_reach_the_picture() {
        let map = crate::maps::find("hall").unwrap();
        for site in &map.sites {
            let count = match site.key {
                "strapped-crate" | "wheel" | "flange" => 4,
                "rut-in-loose-sand"
                | "ruts-of-trucks"
                | "pull-and-tow-on-clay"
                | "days-of-thaw" => 1,
                _ => 0,
            };
            let mut field = Field::new(map, site, 42, None);
            for _ in 0..2 {
                assert_eq!(field.state().pickup, count == 4, "{}", site.key);
                let wheels = field.world.pose().wheels;
                assert_eq!(
                    wheels.map(|w| w.radius > 0.),
                    std::array::from_fn(|i| i < count),
                    "{}",
                    site.key
                );
                field.step(DT);
            }
        }
    }

    #[test]
    fn the_car_park_takes_no_steps_after_settling() {
        let lake = crate::maps::find("lake").unwrap();
        let mut field = Field::new(lake, lake.site(Some("trees")).unwrap(), 42, None);
        field.command(vec![orders(false)]);
        assert!(field.step(DT));
        // The pickup belongs to the ground. All the other parked cars are guests.
        let visitors = oxel_vehicle::fleet::all().len() - 1;
        assert_eq!(field.world.guest_steps(), visitors);
        for _ in 0..360 {
            assert!(field.step(DT));
        }
        for _ in 0..60 {
            assert!(field.step(DT));
            assert_eq!(field.world.guest_steps(), 0);
        }
    }

    /// Take the bar in the same field as loose props and other craft.
    /// The regular grab key must reach the bike after a normal dismount.
    #[test]
    fn the_walker_takes_hold_after_stepping_off_the_motorcycle() {
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let mut field = grounds();
            let machine = Card::find("motorcycle").unwrap();
            let walker = Card::find("person").unwrap();
            let start = Location::new(2., 0., -23.);
            field.put(machine, start, 0.);
            field.command(vec![Command::Enter(machine), drives(0.)]);
            for _ in 0..hz {
                assert!(field.step(dt));
            }
            let bike = field.helm;
            field.command(vec![Command::Enter(walker)]);
            for _ in 0..hz {
                assert!(field.step(dt));
            }
            assert_ne!(field.helm, bike);
            let Command::Orders(o) = drives(0.) else {
                unreachable!()
            };
            field.command(vec![Command::Tap(Helm {
                tapped: [egui::Key::F].into_iter().collect(),
                ..o.helm
            })]);
            let from = field.crafts[bike].1.show(&field.world).at;
            for k in 0..hz * 4 {
                if k == hz * 3 / 2 {
                    field.command(vec![drives(1.)]);
                }
                assert!(field.step(dt));
                if k >= hz * 3 / 2 && k % (hz / 5) == 0 {
                    let who = field.crafts[field.helm].1.walker().unwrap();
                    assert!(
                        who.hands.iter().all(Option::is_some),
                        "{hz} Hz at {k}, feet {:?}, hips {:?}, lying {}, swimming {}, tools {}",
                        who.footing(),
                        who.hips().relative_to(from),
                        who.lies(),
                        who.swims(),
                        who.shovel.is_some()
                    );
                    assert!(who.grounded());
                }
            }
            let after = field.crafts[bike].1.show(&field.world);
            let travel = after.at.relative_to(from);
            assert!(
                travel[2] > 0.9 && travel[0].abs() < 0.8,
                "{hz} Hz moved {travel:?}"
            );
            assert!(after.seated.is_empty());
        }
    }

    /// The picture of the player: they knelt at a wheel stop with both hands on it for good,
    /// and the motorcycle lay beside them.
    #[test]
    fn the_key_picks_up_the_motorcycle_and_not_the_wheel_stop() {
        let [machine, person] = ["motorcycle", "person"].map(|c| Card::find(c).unwrap());
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            let mut field = grounds();
            field.command(vec![Command::Enter(person), drives(0.)]);
            assert!(field.step(dt));
            let lays = |card, [x, z]: [f64; 2], heading, lean, above| Command::Lay {
                card,
                at: Location::new(x, 0., z),
                heading,
                tilt: [lean, 0.],
                above,
                bars: 0.,
            };
            field.command(vec![
                lays(machine, [38.8, -2.5], 0.1, -1.3, 0.05),
                lays(person, [36.74, -1.99], 1.81, 0., 0.),
            ]);
            for tick in 0..14 * hz {
                if tick == 3 * hz / 2 {
                    let Command::Orders(o) = drives(0.) else {
                        unreachable!()
                    };
                    field.command(vec![Command::Tap(Helm {
                        tapped: [egui::Key::F].into_iter().collect(),
                        ..o.helm
                    })]);
                }
                assert!(field.step(dt));
            }
            let bike = field.crafts.iter().find(|(c, _)| *c == machine).unwrap();
            let shown = bike.1.show(&field.world);
            let (turn, at) = (shown.turn, shown.at);
            let up = glam::DQuat::from_array(turn) * glam::DVec3::Y;
            let who = field.crafts[field.helm].1.walker().unwrap();
            let gap = who.hips().relative_to(at);
            assert!(up.y > 0.9, "{hz} Hz: up {up:.2}, they are at {gap:.1?}");
        }
    }

    #[test]
    fn a_walker_can_pick_up_the_bike_after_letting_go_in_motion() {
        let machine = Card::find("motorcycle").unwrap();
        let person = Card::find("person").unwrap();
        for hz in [30, 60, 144] {
            let mut field = grounds();
            let dt = 1. / f64::from(hz);
            let start = Location::new(43.5, 0., 8.);
            field.put(machine, start, 0.);
            field.command(vec![Command::Enter(machine), drives(0.)]);
            let bike = field.helm;
            let advance = |f: &mut Field, secs: f64| {
                for _ in 0..(secs / dt).round() as u32 {
                    assert!(f.step(dt));
                }
            };
            let grab = |f: &mut Field| {
                let Command::Orders(o) = drives(0.) else {
                    unreachable!()
                };
                f.command(vec![
                    Command::Tap(Helm {
                        tapped: [egui::Key::F].into_iter().collect(),
                        ..o.helm
                    }),
                    drives(0.),
                ]);
            };
            advance(&mut field, 1.);
            field.command(vec![Command::Enter(person)]);
            advance(&mut field, 1.);
            assert_ne!(field.helm, bike);
            grab(&mut field);
            advance(&mut field, 1.2);
            field.command(vec![drives(1.)]);
            advance(&mut field, 1.3);
            let rolls = field.crafts[bike].1.show(&field.world);
            assert!(
                glam::DVec3::from(rolls.velocity).length() > 0.8,
                "{hz} Hz {:?}",
                rolls.velocity
            );
            grab(&mut field);
            advance(&mut field, 2.4);
            let fallen = field.crafts[bike].1.show(&field.world);
            assert!(!field.crafts[bike].1.can_mount(), "{hz} Hz stayed up");
            grab(&mut field);
            advance(&mut field, 10.);
            let raised = field.crafts[bike].1.show(&field.world);
            let up = glam::DQuat::from_array(raised.turn) * glam::DVec3::Y;
            // The line on which the tyres stand. The rest of it comes up over that.
            let tyres = |s: &crate::craft::Shown| {
                let down = glam::DQuat::from_array(s.turn) * glam::DVec3::NEG_Y;
                s.at.translated((0.853 * down).to_array())
            };
            let [dx, _, dz] = tyres(&raised).relative_to(tyres(&fallen));
            let dragged = dx.hypot(dz);
            assert!(
                field.crafts[bike].1.can_mount() && up.y > 0.9 && dragged < 0.8,
                "{hz} Hz, up {up:?}, dragged {dragged} m"
            );
            let who = field.crafts[field.helm].1.walker().unwrap();
            assert!(who.grounded());
        }
    }

    #[test]
    fn the_rider_leaves_the_motorcycle_once_in_the_playing_field() {
        use oxel_bodies::{Pose, Shape as BodyShape, Solid};
        use oxel_walker::skeleton::Joint;
        for hz in [30, 60, 144] {
            let dt = 1. / f64::from(hz);
            for crash in [false, true] {
                let mut field = grounds();
                let machine = Card::find("motorcycle").unwrap();
                let walker = Card::find("person").unwrap();
                // A clear run on the rolled apron. Its first marker posts
                // and wheel stops are beyond the wall.
                let start = Location::new(2., 0., -23.);
                field.put(machine, start, 0.);
                if crash {
                    let wall = Solid::new(BodyShape::cuboid([4., 1., 0.35]), 2400.);
                    field.bodies.as_ref().unwrap().lay(
                        &mut field.world,
                        wall,
                        Pose::at(start.translated([0., 1., 14.])),
                        true,
                    );
                }
                field.command(vec![
                    Command::Enter(machine),
                    drives(if crash { 1. } else { 0. }),
                ]);
                for _ in 0..hz {
                    assert!(field.step(dt));
                }
                assert_eq!(field.crafts[field.helm].0.key, machine.key);
                if !crash {
                    field.command(vec![Command::Enter(walker)]);
                }
                let bike = field.helm;
                for _ in 0..6 * hz {
                    let before = field.crafts[bike].1.show(&field.world);
                    let seat = before.seated.first().expect("rider still in the saddle");
                    let hip = seat
                        .place
                        .translated(seat.joints[Joint::Pelvis as usize].at);
                    assert!(field.step(dt));
                    if field.helm == bike {
                        continue;
                    }
                    assert_eq!(field.crafts[field.helm].0.key, walker.key);
                    let who = field.crafts[field.helm]
                        .1
                        .walker()
                        .expect("released walker");
                    let gap = DVec3::from(who.hips().relative_to(hip)).length();
                    let speed = DVec3::from(who.velocity()).length();
                    let falls = who.books().falls;
                    eprintln!(
                        "{hz} Hz, crash={crash}, gap {gap} m, velocity {speed} m/s, incoming {:?}, falls {falls}",
                        before.velocity
                    );
                    assert_eq!(who.lies(), crash);
                    if crash {
                        let incoming = DVec3::from(before.velocity);
                        // A changing frame can carry the pelvis through
                        // one time step between the two displayed poses.
                        assert!(speed > 3. && who.velocity()[2] > 2.);
                        assert!(gap < dt * (incoming.length() + 2.) + 0.15);
                        assert_eq!(falls, 1);
                    } else {
                        assert!(speed < 0.1 && gap > 0.65);
                        assert_eq!(falls, 0);
                    }
                    let after = field.crafts[bike].1.show(&field.world);
                    assert!(after.seated.is_empty());
                    field.command(vec![drives(0.)]);
                    for _ in 0..hz / 4 {
                        assert!(field.step(dt));
                    }
                    assert_eq!(
                        field.crafts.iter().filter(|(c, _)| c.is_person()).count(),
                        1
                    );
                    assert_eq!(
                        field.crafts[field.helm].1.walker().unwrap().books().falls,
                        falls
                    );
                    break;
                }
                assert_ne!(
                    field.helm, bike,
                    "{hz} Hz, crash={crash}, rider stayed on board"
                );
            }
        }
    }

    /// Height belongs to the same person before and after mounting the
    /// motorcycle. The low boot reaches the ground by tipping, or lies flat.
    #[test]
    fn a_short_rider_leans_further_onto_the_ball_of_the_boot() {
        use oxel_walker::skeleton::Joint;
        let ride = |height| {
            let mut field = grounds();
            field.command(vec![
                orders(false),
                Command::Enter(Card::find("person").unwrap()),
            ]);
            let path = "person/body/height";
            assert_eq!(
                field.tune(&Order::Set(path.into(), Value::Number(height))),
                []
            );
            let Command::Orders(mut stop) = orders(false) else {
                unreachable!()
            };
            stop.helm.controls.brake = true;
            stop.helm.controls.handbrake = true;
            field.command(vec![
                Command::Enter(Card::find("motorcycle").unwrap()),
                Command::Orders(stop),
            ]);
            for _ in 0..180 {
                assert!(field.step(DT));
            }
            let state = field.state();
            let bike = &state.crafts[state.helm];
            let [x, y, z, w] = bike.turn;
            let lean = (-2. * (x * y + z * w))
                .atan2(1. - 2. * (x * x + z * z))
                .abs();
            let pose = &bike.seated[0];
            let low = [Joint::FootL, Joint::FootR]
                .map(|j| pose.joints[j as usize])
                .into_iter()
                .min_by(|a, b| a.at[1].total_cmp(&b.at[1]))
                .unwrap();
            let heel = pose.place.translated(low.at);
            (
                lean.to_degrees(),
                heel.local[1] - field.world.sample(heel).height,
            )
        };
        let (short, high) = ride(1.60);
        let (tall, flat) = ride(1.92);
        assert!(
            short > tall + 3. && short < 20.,
            "lean {short}° and {tall}°"
        );
        assert!(
            high > flat + 0.02 && (flat - 0.099).abs() < 0.02,
            "ankles {high} and {flat} m above ground"
        );
    }

    #[test]
    fn a_person_stands_beside_the_craft_walks_and_is_gone_inside_the_next() {
        let map = crate::maps::find("lake").unwrap();
        let mut field = Field::new(map, map.site(Some("slip")).unwrap(), 42, None);
        let names = |f: &Field| f.crafts.iter().map(|c| c.0.key).collect::<Vec<_>>();
        let all = names(&field);
        field.command(vec![
            orders(false),
            Command::Enter(Card::find("person").unwrap()),
        ]);
        (0..60).for_each(|_| assert!(field.step(DT)));
        let start = field.state();
        let from = start.crafts[start.helm].at;
        assert_eq!(
            (names(&field).len(), start.crafts[start.helm].card.key),
            (all.len() + 1, "person")
        );
        let apart = from.relative_to(start.crafts[0].at);
        assert!(
            (1.5..4.).contains(&apart[0].hypot(apart[2])),
            "{apart:?} from the pickup"
        );
        // Two seconds straight ahead, along +Z.
        let Command::Orders(mut walk) = orders(false) else {
            unreachable!()
        };
        walk.helm.controls.throttle = 1.;
        field.command(vec![Command::Orders(walk)]);
        (0..120).for_each(|_| assert!(field.step(DT)));
        let end = field.state();
        let way = end.crafts[end.helm].at.relative_to(from);
        assert!(
            (1.5..5.).contains(&way[2]) && way[0].abs() < 0.3,
            "walked {way:?}"
        );
        field.command(vec![Command::Enter(Card::find("boat").unwrap())]);
        assert_eq!(names(&field), all);
        assert_eq!(field.crafts[field.helm].0.key, "boat");
    }

    /// Pulled out by its roots, it still lies there after a trip that puts its
    /// ground away. A new start has it back.
    #[test]
    fn a_tree_stays_down_until_the_map_starts_over() {
        let map = crate::maps::find("lake").unwrap();
        let site = map.site(Some("trees")).unwrap();
        let mut field = Field::new(map, site, 42, None);
        let Command::Orders(mut held) = orders(false) else {
            unreachable!()
        };
        held.helm.controls.brake = true;
        field.command(vec![Command::Orders(held)]);
        (0..60).for_each(|_| assert!(field.step(DT)));
        field.command(vec![Command::Tree(None)]);
        let woods = |f: &mut Field| f.state().woods.expect("a map with trees");
        (0..10).for_each(|_| assert!(field.step(DT)));
        assert!(woods(&mut field).line.expect("a cable").pull < 1e3);
        held.helm.held = Keys::from_iter([egui::Key::Q]);
        field.command(vec![Command::Orders(held)]);
        (0..600).for_each(|_| assert!(field.step(DT)));
        let seen = woods(&mut field);
        let line = seen.line.expect("a cable");
        assert!(
            (line.state.starts_with("Torn out") || line.state.starts_with("Tips by"))
                && (2e3..20e3).contains(&line.most),
            "{line:?}"
        );
        let root = |pieces: &[Drawn]| {
            pieces[0]
                .origin
                .translated(pieces[0].links[0].at.to_array())
        };
        let here = root(&seen.pieces);
        // The cable does not reach that far.
        let start = field.world.pose().position;
        for away in [2500., 0.] {
            field.world.relocate(start.translated([away, 0., 30.]), 0.);
            (0..60).for_each(|_| assert!(field.step(DT)));
            assert!(woods(&mut field).line.is_none());
        }
        let moved = root(&woods(&mut field).pieces).relative_to(here);
        assert!(moved.iter().all(|v| v.abs() < 1.), "it went {moved:?}");
        field.command(vec![Command::Tree(None), Command::Reset(map, site)]);
        assert!(field.step(DT));
        let seen = woods(&mut field);
        assert!(seen.pieces.is_empty() && seen.line.is_none());
        let hall = crate::maps::find("hall").unwrap();
        field.command(vec![Command::Reset(hall, &hall.sites[0])]);
        assert!(field.step(DT) && field.state().woods.is_none());
    }

    /// Where the pickup and all that flies is.
    fn places(f: &Field) -> (Location, [f64; 4], Vec<Location>) {
        let pose = f.world.pose();
        (
            pose.position,
            pose.orientation,
            f.world.particles().iter().map(|p| p.position).collect(),
        )
    }
    #[test]
    fn dirt_drive_repeats_with_fresh_coats() {
        let map = crate::maps::find("grounds").unwrap();
        let [mut a, mut b] = [(); 2].map(|_| grounds());
        for tick in 0..50 {
            for field in [&mut a, &mut b] {
                field.command(vec![driving(map)]);
                assert!(field.step(DT));
            }
            assert_eq!(
                a.world.diagnostics().solid_air_ns,
                b.world.diagnostics().solid_air_ns,
                "drag at {tick}"
            );
            assert!(places(&a) == places(&b), "truck or debris at {tick}");
        }
        assert!(!a.world.particles().is_empty());
    }
    /// The view stays out of the pickup, but not out of what one drives oneself.
    #[test]
    fn whatever_is_solid_is_an_obstacle_and_only_the_own_craft_is_ones_own() {
        let map = crate::maps::find("lake").unwrap();
        let site = map.site(Some("slip")).unwrap();
        for key in ["pickup", "person", "boat", "crate"] {
            let mut field = Field::new(map, site, 1, Card::find(key));
            field.command(vec![orders(false)]);
            field.step(STEP);
            let report = field.state();
            let here = &report.crafts[report.helm];
            assert_eq!(here.card.key, key);
            let all = &report.obstacles;
            let own: Vec<_> = all.iter().filter(|o| o.own).collect();
            assert_eq!(own.len(), 1, "{key} of {}", all.len());
            let gap = DVec3::from_array(own[0].at.relative_to(here.at)).length();
            assert!(gap < 1.5, "{key} has something {gap} m away");
            // Those of the others that stand there.
            assert!(all.len() > 4, "{key} sees only {}", all.len());
        }
        // Not what stands beside it.
        let mut field = Field::new(map, site, 1, Card::find("crate"));
        field.command(vec![orders(false)]);
        let crate_at = field.here().at;
        let pickup = &mut field.crafts[0].1;
        pickup.place(&mut field.world, crate_at.translated([0., 0., 3.2]), 0.);
        field.step(STEP);
        let all = field.state().obstacles;
        assert_eq!(all.iter().filter(|o| o.own).count(), 1);
    }
    #[test]
    fn a_load_belongs_to_the_craft_below_it_and_not_to_one_high_above() {
        let form = Pieces::new([Piece::new(Shape::cuboid([1., 0.2, 2.]))]);
        let craft = Body {
            at: Location::new(500., 3., -20.),
            turn: DQuat::from_rotation_y(std::f64::consts::FRAC_PI_2).to_array(),
            ..Body::default()
        };
        for (way, wanted) in [
            ([1.8, 0.6, 0.], true),
            ([0., 0.6, 1.8], false),
            ([0., 30., 0.], false),
            ([0., -30., 0.], false),
        ] {
            let at = craft.at.translated(way);
            assert_eq!(carries(&craft, &form, at), wanted, "{way:?}");
        }
    }
    /// Ambient wind drift must not lift snow on a calm starting day.
    #[test]
    fn drifts_are_nothing_in_the_wind_that_a_map_starts_with() {
        for key in ["divide", "grounds", "snow"] {
            let map = crate::maps::find(key).unwrap();
            let [mut with, mut without] = [0; 2].map(|_| Field::new(map, &map.sites[0], 42, None));
            without.drifts = None;
            for _ in 0..180 {
                for f in [&mut with, &mut without] {
                    f.command(vec![driving(map)]);
                    f.step(DT);
                }
                assert!(places(&with) == places(&without), "{key}");
            }
            assert_eq!(with.world.inventory(), without.world.inventory(), "{key}");
        }
    }

    /// Hands on whatever the player is in, for so many ticks of a usual day.
    fn work(field: &mut Field, ticks: usize, throttle: f64, tapped: Option<egui::Key>) {
        let Command::Orders(mut o) = driving(field.report.map) else {
            unreachable!()
        };
        o.helm.controls.throttle = throttle;
        field.command(vec![Command::Orders(o)]);
        if let Some(key) = tapped {
            field.command(vec![Command::Tap(Helm {
                tapped: [key].into_iter().collect(),
                ..o.helm
            })]);
        }
        (0..ticks).for_each(|_| assert!(field.step(DT)));
    }
    #[test]
    fn a_bench_in_the_hall_has_tools_that_tighten_a_nut_and_take_it_off() {
        let map = crate::maps::find("hall").unwrap();
        let mut field = Field::new(map, map.site(Some("wheel")).unwrap(), 42, None);
        let seen = |f: &mut Field| {
            let report = f.state();
            report.crafts[report.helm].clone()
        };
        let pull = |f: &mut Field| {
            seen(f).gauges[0]
                .1
                .trim_end_matches(" kN")
                .parse::<f64>()
                .unwrap()
        };
        assert_eq!(seen(&mut field).card.key, "wheel");
        work(&mut field, 1, 0., Some(egui::Key::Q));
        work(&mut field, 1, 0., Some(egui::Key::Q));
        assert_eq!(seen(&mut field).title, Some("Impact driver"));
        // The hand fetches it first.
        work(&mut field, 90, 0., None);
        work(&mut field, 120, 1., None);
        assert!(pull(&mut field) > 20., "{} kN", pull(&mut field));
        work(&mut field, 240, -1., None);
        assert_eq!(pull(&mut field), 0.);
        // What fell off is a body of the world.
        assert_eq!(field.bodies.as_ref().unwrap().poses(&field.world).len(), 2);
    }
    #[test]
    #[ignore = "known failure: the bench creeps by 1 mm a second and stays awake"]
    fn the_bench_beside_the_parked_pickup_soon_sleeps() {
        let map = crate::maps::find("divide").unwrap();
        let mut field = Field::new(map, &map.sites[0], 42, None);
        assert!(field.state().crafts[field.helm].card.is_pickup());
        work(&mut field, 240, 0., None);
        let bodies = field.bodies.as_ref().unwrap();
        assert_eq!(
            (bodies.poses(&field.world).len(), bodies.awake(&field.world)),
            (1, 0)
        );
    }
    /// A boat tears a thin birch away from the shore, and tows it over the lake.
    #[test]
    fn a_boat_tows_a_tree_that_floats() {
        let map = crate::maps::find("lake").unwrap();
        let mut field = Field::new(map, map.site(Some("slip")).unwrap(), 42, Card::find("boat"));
        let Command::Orders(mut ahead) = orders(false) else {
            unreachable!()
        };
        ahead.helm.controls.throttle = 0.5;
        field.command(vec![Command::Orders(ahead)]);
        (0..150).for_each(|_| assert!(field.step(DT)));
        ahead.helm.controls.throttle = 1.;
        field.command(vec![Command::Orders(ahead), Command::Tree(None)]);
        let tied = field
            .woods
            .as_mut()
            .unwrap()
            .see(&field.world, false)
            .line
            .expect("a cable")
            .ends[0];
        (0..480).for_each(|_| assert!(field.step(DT)));
        let seen = field.state().woods.unwrap();
        let line = seen.line.expect("a cable");
        assert!(line.state != "Holds" && line.most > 1e3, "{line:?}");
        // The cable stays on the butt. The crown can break away and float
        // over the shallows, so its links do not measure how far we towed.
        let [x, _, z] = line.ends[0].relative_to(tied);
        let distance = x.hypot(z);
        assert!(distance > 40., "towed the birch only {distance} m");
        assert!(field.world.sample(line.ends[0]).water > 1.8, "{line:?}");
        assert!(!seen.pieces.is_empty());
        // Even a crown submerged by most of its width must clear the bed.
        for piece in seen.pieces.iter() {
            let mut afloat = false;
            for link in &piece.links {
                let at = piece.origin.translated(link.at.to_array());
                let here = field.world.sample(at);
                let above = at.local[1] - here.height - here.water;
                let near_surface = (-1.1..0.8).contains(&above);
                afloat |= here.water > 0. && near_surface;
                assert!(
                    at.local[1] > here.height && (here.water <= 1.8 || near_surface),
                    "{above} m above {} m of water",
                    here.water
                );
            }
            assert!(
                afloat,
                "piece {:?} has sunk or left the water",
                piece.span()
            );
        }
    }
    /// Sand that a blast throws at a boat and at a person ends at them. It used to fly
    /// through all but the pickup.
    #[test]
    fn thrown_sand_stays_out_of_a_boat_and_a_person() {
        use oxel_ground::Medium;
        // The planes through three corners that have all others behind them.
        let faces = |points: &[[f64; 3]]| {
            let at = |i: usize| DVec3::from_array(points[i]);
            let n = points.len();
            let mut faces: Vec<(DVec3, f64)> = vec![];
            for (i, j) in (0..n).flat_map(|i| (i + 1..n).map(move |j| (i, j))) {
                for k in j + 1..n {
                    let up = (at(j) - at(i)).cross(at(k) - at(i)).normalize_or_zero();
                    for up in [up, -up].into_iter().filter(|up| *up != DVec3::ZERO) {
                        let d = up.dot(at(i));
                        if (0..n).all(|m| up.dot(at(m)) < d + 1e-6) {
                            faces.push((up, d));
                        }
                    }
                }
            }
            assert!(faces.len() > 3, "a hull without faces");
            faces
        };
        type Face = (DVec3, f64);
        let mut hulls: Vec<(Vec<[f64; 3]>, Vec<Face>)> = vec![];
        let map = crate::maps::find("grounds").unwrap();
        for (kind, away) in [("boat", 4.5), ("person", 2.)] {
            let mut field = Field::new(map, map.site(Some("sand")).unwrap(), 42, Card::find(kind));
            work(&mut field, 60, 0., None);
            let ports = field.world.ports();
            let at = field.state().crafts[field.helm].at;
            let blast = Brush {
                tool: Tool::Blast,
                radius: 1.2,
                strength: 3.,
                ..Brush::default()
            };
            field.world.brush(at.translated([away, 0., 0.5]), blast, DT);
            let (mut inside, mut beside) = (0, 0);
            for _ in 0..90 {
                assert!(field.step(DT));
                let graph = field.world.graph();
                let (bodies, solids) = (graph.look(&ports.bodies), graph.look(&ports.pieces));
                for (slot, pieces) in solids.iter().filter(|s| s.0 != Domain::PICKUP) {
                    let body = bodies.last(slot).unwrap()[0];
                    let turn = |q: [f64; 4]| glam::DQuat::from_array(q).inverse();
                    for grain in field
                        .world
                        .particles()
                        .iter()
                        .filter(|p| p.within == Medium::Air && !p.haze)
                    {
                        let own = turn(body.turn)
                            * DVec3::from_array(grain.position.relative_to(body.at));
                        for piece in pieces.iter().filter(|p| p.meets.grains) {
                            let p =
                                (turn(piece.turn) * (own - DVec3::from_array(piece.at))).to_array();
                            let gap = match &piece.shape {
                                Shape::Cuboid { half } => (0..3)
                                    .map(|k| p[k].abs() - half[k])
                                    .fold(f64::MIN, f64::max),
                                Shape::Capsule { radius, half } => {
                                    DVec3::new(p[0], p[1] - p[1].clamp(-half, *half), p[2]).length()
                                        - radius
                                }
                                Shape::Ball { radius } => DVec3::from_array(p).length() - radius,
                                Shape::Cylinder { radius, half } => {
                                    (p[0].hypot(p[2]) - radius).max(p[1].abs() - half)
                                }
                                // Rocks and kerbs that stand about.
                                Shape::Hull { points } => {
                                    let known = hulls.iter().position(|(of, _)| of == points);
                                    let known = known.unwrap_or_else(|| {
                                        hulls.push((points.clone(), faces(points)));
                                        hulls.len() - 1
                                    });
                                    let p = DVec3::from_array(p);
                                    let over = hulls[known].1.iter().map(|(n, d)| n.dot(p) - d);
                                    over.fold(f64::MIN, f64::max)
                                }
                            };
                            inside += usize::from(gap < -2e-3);
                            beside += usize::from((-2e-3..0.05).contains(&gap));
                        }
                    }
                }
            }
            assert!(beside > 20, "only {beside} grains came to the {kind}");
            assert_eq!(inside, 0, "grains in the {kind}, and {beside} beside it");
        }
    }
    /// The first crate stands or floats in the way of the pickup and of the boat.
    #[test]
    fn the_pickup_and_the_boat_push_a_crate_along() {
        let crates = Card::find("crate").unwrap();
        for (map, site, craft, ahead) in [
            ("grounds", "sand", "pickup", 5.),
            ("lake", "slip", "boat", 11.),
        ] {
            let map = crate::maps::find(map).unwrap();
            let mut field = Field::new(map, map.site(Some(site)).unwrap(), 42, Card::find(craft));
            let crate_at = |f: &mut Field| {
                f.state()
                    .crafts
                    .iter()
                    .find(|c| c.card == crates)
                    .unwrap()
                    .at
            };
            let here = field.here().clone();
            let (sin, cos) = here.heading().sin_cos();
            field.put(
                crates,
                here.at.translated([ahead * sin, 0., ahead * cos]),
                here.heading(),
            );
            // Nothing moves it before.
            work(&mut field, 60, 0., None);
            let from = crate_at(&mut field);
            work(&mut field, 300, 1., None);
            let [x, _, z] = crate_at(&mut field).relative_to(from);
            assert!(x * sin + z * cos > 2., "{craft} moved it by {x} and {z} m");
        }
    }
    /// The pickup and somebody on foot make for a ship from its left. It stands in
    /// their way with its walls, and neither gets into them.
    #[test]
    fn nobody_gets_through_the_walls_of_a_ship() {
        let map = crate::maps::find("lake").unwrap();
        for (craft, from, front) in [("pickup", 20., 2.065), ("person", 10., 0.2)] {
            let card = Card::find(craft).unwrap();
            let mut field = Field::new(map, map.site(Some("meadow")).unwrap(), 42, Some(card));
            let place = |f: &mut Field, key: &str| {
                f.state()
                    .crafts
                    .iter()
                    .find(|c| c.card.key == key)
                    .unwrap()
                    .clone()
            };
            let ship = place(&mut field, "lander");
            let (sin, cos) = ship.heading().sin_cos();
            let way = ship.heading() - 0.5 * PI;
            field.put(card, ship.at.translated([from * cos, 0., -from * sin]), way);
            let Command::Orders(mut o) = driving(map) else {
                unreachable!()
            };
            o.helm.look = [way, 0.];
            field.command(vec![Command::Orders(o)]);
            let mut nearest = f64::INFINITY;
            for _ in 0..600 {
                assert!(field.step(DT));
                let [x, _, z] = place(&mut field, craft)
                    .at
                    .relative_to(place(&mut field, "lander").at);
                nearest = nearest.min(x * cos - z * sin - 3.9 - front);
            }
            assert!(
                (-0.1..0.6).contains(&nearest),
                "{craft} came to {nearest:.2} m from the walls"
            );
        }
    }

    /// A person who steps up to a bolt bench stays in the world, grips the spanner, and walks away after.
    #[test]
    fn a_person_stays_at_the_flange_and_holds_the_spanner() {
        let map = crate::maps::find("hall").unwrap();
        let flange = Card::find("flange").unwrap();
        let person = Card::find("person").unwrap();
        let mut field = Field::new(map, map.site(Some("flange")).unwrap(), 42, Some(flange));
        // Step away onto foot, then step back to the bench.
        field.command(vec![orders(false), Command::Enter(person)]);
        (0..30).for_each(|_| assert!(field.step(DT)));
        assert!(field.state().crafts[field.helm].card.is_person());
        field.command(vec![Command::Enter(flange)]);
        work(&mut field, 120, 1., None);
        assert_eq!(field.state().crafts[field.helm].card.key, "flange");
        let state = field.state();
        let worker = state
            .crafts
            .iter()
            .find(|c| c.card.is_person())
            .expect("person stays at the bench");
        let shown = worker.person.expect("person pose");
        // Verify right hand holds the spanner grip while working.
        let bench_worker = field.crafts[field.helm]
            .1
            .bench_worker(&field.world)
            .expect("worker pose");
        let grip = bench_worker.hands[1].expect("right hand grip");
        let pose = shown.pose();
        let wrist = pose.joints[oxel_walker::skeleton::Joint::HandR as usize].at;
        let knuck = pose.joints[oxel_walker::skeleton::Joint::finger(2, 0, true) as usize].at;
        let palm_at = [0, 1, 2].map(|k| 0.5 * (wrist[k] + knuck[k]));
        let palm = pose.place.translated(palm_at);
        let gap = DVec3::from_array(palm.relative_to(grip.at)).length();
        assert!(
            gap < 0.06,
            "right palm {gap:.3} m from spanner grip: person={:?} stands={:?} grip={:?} palm={:?} wrist={:?} hand={:?}",
            worker.at.relative_to(Location::ZERO),
            bench_worker.stands.relative_to(Location::ZERO),
            grip.at.relative_to(Location::ZERO),
            palm.relative_to(Location::ZERO),
            pose.place.translated(wrist).relative_to(Location::ZERO),
            pose.place.relative_to(Location::ZERO),
        );
        // Step back to person and walk off.
        field.command(vec![Command::Enter(person)]);
        let from = field.state().crafts[field.helm].at;
        work(&mut field, 90, 1., None);
        let gone = DVec3::from_array(field.state().crafts[field.helm].at.relative_to(from));
        assert!(
            gone.x.hypot(gone.z) > 0.5,
            "person did not walk off: {gone:?}"
        );
    }

    /// Both hands stay glued to the long ring spanner throughout a heavy flange pull.
    #[test]
    fn on_flange_both_hands_stay_on_the_long_spanner() {
        let map = crate::maps::find("hall").unwrap();
        let flange = Card::find("flange").unwrap();
        let mut field = Field::new(map, map.site(Some("flange")).unwrap(), 42, Some(flange));
        // Switch from open spanner to long ring spanner (Q), then tighten hard (Shift + throttle +1).
        let Command::Orders(mut o) = orders(false) else {
            unreachable!()
        };
        o.helm.tapped = Keys::from_iter([egui::Key::Q]);
        o.helm.held = Keys::from_iter([egui::Key::Q]);
        field.command(vec![Command::Orders(o)]);
        assert!(field.step(DT));
        o.helm.tapped = Keys::default();
        o.helm.held = Keys::from_iter([egui::Key::ShiftLeft]);
        o.helm.controls.throttle = 1.;
        field.command(vec![Command::Orders(o)]);
        let mut both_ticks = 0usize;
        let mut checked = 0usize;
        for tick in 0..100 {
            assert!(field.step(DT));
            let state = field.state();
            let worker = state
                .crafts
                .iter()
                .find(|c| c.card.is_person())
                .expect("person at flange");
            let shown = worker.person.expect("person pose");
            let bench_worker = field.crafts[field.helm]
                .1
                .bench_worker(&field.world)
                .expect("worker pose");
            if bench_worker.hands[0].is_some() && bench_worker.hands[1].is_some() {
                both_ticks += 1;
            } else {
                both_ticks = 0;
                continue;
            }
            // Allow the smooth arm-raise ramp (~0.3 s) to complete before checking grip lock.
            if both_ticks <= 20 {
                continue;
            }
            let pose = shown.pose();
            for (side, grip) in bench_worker.hands.into_iter().enumerate() {
                let Some(grip) = grip else { continue };
                let right = side == 1;
                let wrist_j = if right {
                    oxel_walker::skeleton::Joint::HandR
                } else {
                    oxel_walker::skeleton::Joint::HandL
                };
                let wrist = pose.joints[wrist_j as usize].at;
                let knuck =
                    pose.joints[oxel_walker::skeleton::Joint::finger(2, 0, right) as usize].at;
                let palm_at = [0, 1, 2].map(|k| 0.5 * (wrist[k] + knuck[k]));
                let palm = pose.place.translated(palm_at);
                let gap = DVec3::from_array(palm.relative_to(grip.at)).length();
                assert!(
                    gap < 0.08,
                    "tick {tick} side {side} palm {gap:.3} m from long spanner grip"
                );
                checked += 1;
            }
        }
        assert!(checked > 40, "expected two-handed ticks, checked {checked}");
    }

    /// Pulling hard on the long ring spanner makes the worker lean, bend knees, and step with torque.
    #[test]
    fn on_flange_the_worker_leans_and_steps_with_long_spanner_torque() {
        let map = crate::maps::find("hall").unwrap();
        let flange = Card::find("flange").unwrap();
        let mut field = Field::new(map, map.site(Some("flange")).unwrap(), 42, Some(flange));
        let Command::Orders(mut o) = orders(false) else {
            unreachable!()
        };
        o.helm.tapped = Keys::from_iter([egui::Key::Q]);
        o.helm.held = Keys::from_iter([egui::Key::Q]);
        field.command(vec![Command::Orders(o)]);
        assert!(field.step(DT));
        o.helm.tapped = Keys::default();
        o.helm.held = Keys::from_iter([egui::Key::ShiftLeft]);
        o.helm.controls.throttle = 1.;
        field.command(vec![Command::Orders(o)]);

        let pelvis_y = |shown: oxel_walker::Shown| {
            let pose = shown.pose();
            pose.place.local[1] + pose.joints[oxel_walker::skeleton::Joint::Pelvis as usize].at[1]
        };
        let start = field
            .state()
            .crafts
            .iter()
            .find(|c| c.card.is_person())
            .expect("person at flange")
            .at;
        let mut max_pull = 0.0_f64;
        let mut max_step = 0.0_f64;
        let mut max_knee_drop = 0.0_f64;
        let base_pelvis_y = pelvis_y(
            field
                .state()
                .crafts
                .iter()
                .find(|c| c.card.is_person())
                .expect("person at flange")
                .person
                .expect("person pose"),
        );
        for _ in 0..220 {
            assert!(field.step(DT));
            let state = field.state();
            let worker = state
                .crafts
                .iter()
                .find(|c| c.card.is_person())
                .expect("person at flange");
            let bench_worker = field.crafts[field.helm]
                .1
                .bench_worker(&field.world)
                .expect("worker pose");
            max_pull = max_pull.max(bench_worker.pull[0].hypot(bench_worker.pull[1]));
            let moved = worker.at.relative_to(start);
            max_step = max_step.max(moved[0].hypot(moved[2]));
            max_knee_drop =
                max_knee_drop.max(base_pelvis_y - pelvis_y(worker.person.expect("person pose")));
        }
        assert!(
            max_pull > 100.,
            "expected substantial spanner hand force from torque, got {max_pull:.1} N"
        );
        assert!(
            max_step > 0.06,
            "expected worker to step with long spanner pull, moved only {max_step:.3} m"
        );
        assert!(
            max_knee_drop > 0.02,
            "expected worker knees to bend under torque, dropped only {max_knee_drop:.3} m"
        );
    }

    /// On foot with Dig selected, the shovel sits in both hands and digs where its blade bites.
    #[test]
    fn on_foot_the_shovel_is_in_both_hands_and_bites_at_its_blade() {
        let map = crate::maps::find("grounds").unwrap();
        let person = Card::find("person").unwrap();
        let mut field = Field::new(map, map.site(Some("sand")).unwrap(), 42, Some(person));
        field.command(vec![orders(false)]);
        (0..20).for_each(|_| assert!(field.step(DT)));
        let state = field.state();
        let here = state.crafts[state.helm].clone();
        let (s, c) = here.heading().sin_cos();
        let ahead = here.at.translated([0.85 * s, 0., 0.85 * c]);
        let before = field.world.sample(ahead).height;
        let brush = Brush {
            tool: Tool::Excavate,
            radius: 0.45,
            strength: 4.,
            ..Brush::default()
        };
        let Command::Orders(mut o) = orders(false) else {
            unreachable!()
        };
        o.tool = Tool::Excavate;
        // Carry first: shovel is in hands, ground untouched.
        field.command(vec![Command::Orders(o)]);
        (0..15).for_each(|_| assert!(field.step(DT)));
        assert!(
            field.state().crafts[field.helm]
                .person
                .and_then(|p| p.shovel)
                .is_some(),
            "shovel missing from person's hands"
        );
        assert_eq!(field.world.sample(ahead).height, before);
        // Swing the shovel: blade bites into the ground at `ahead`.
        o.stroke = Some((ahead, brush));
        field.command(vec![Command::Orders(o)]);
        (0..75).for_each(|_| assert!(field.step(DT)));
        let after = field.world.sample(ahead).height;
        assert!(
            after < before - 1e-3,
            "shovel did not dig where its blade bit: {before:.4} -> {after:.4}"
        );
    }

    /// Sawing walks up until the guide bar lies on the bark, deepens through the trunk,
    /// and cuts nothing when out of reach.
    #[test]
    fn chainsaw_walks_up_to_bark_and_cuts_nothing_out_of_reach() {
        let map = crate::maps::find("lake").unwrap();
        let person = Card::find("person").unwrap();
        let mut field = Field::new(map, map.site(Some("trees")).unwrap(), 42, Some(person));
        // Out of reach in the open clearing: pressing Tree cuts nothing.
        field.put(person, Location::new(10., 0., -54.5), 0.);
        field.command(vec![orders(false), Command::Tree(None)]);
        for _ in 0..90 {
            assert!(field.step(DT));
        }
        let pieces_far = field.state().woods.map_or(0, |w| w.pieces.len());
        assert_eq!(pieces_far, 0, "out of reach should cut nothing");

        // Start 1.9 m west of the pine, out of reach of the bark.
        let trunk = Location::new(15., 0., -46.);
        field.put(person, Location::new(13.1, 0., -46.), 0.);
        field.command(vec![orders(false)]);
        (0..10).for_each(|_| assert!(field.step(DT)));
        field.command(vec![Command::Tree(None)]);
        let mut first = None;
        let mut paused = false;
        let mut parted = false;
        for frame in 0..60 * 60 {
            assert!(field.step(DT));
            let state = field.state();
            let here = &state.crafts[state.helm];
            let [dx, _, dz] = trunk.relative_to(here.at);
            let woods = state.woods.as_ref().expect("pine wood");
            if !woods.chains.is_empty() {
                assert!(dx.hypot(dz) < 1.15, "the bar worked out of reach");
                first.get_or_insert(frame);
            }
            if !paused && first.is_some_and(|start| frame - start >= 10) {
                let cuts = woods.pieces[0].cuts;
                assert!(cuts.notch[1].is_some() && !cuts.open);
                field.command(vec![drives(-1.)]);
                for _ in 0..12 {
                    assert!(field.step(DT));
                    let woods = field.state().woods.expect("pine wood");
                    assert!(woods.chains.is_empty());
                    assert_eq!(woods.pieces[0].cuts, cuts);
                }
                field.command(vec![orders(false), Command::Tree(None)]);
                paused = true;
            }
            if woods.pieces.len() >= 2 {
                let stump = &woods.pieces[0];
                assert!((0.149..0.21).contains(&stump.span()[1]));
                assert!(stump.end_cuts[1].open && stump.end_cuts[1].back.is_some());
                assert_eq!(stump.end_cuts[1], woods.pieces[1].end_cuts[0]);
                parted = true;
                break;
            }
        }
        assert!(paused && parted, "pine never fell after resuming the cut");
        // The worker still carries the saw after leaving the stump.
        for _ in 0..140 {
            assert!(field.step(DT));
        }
        let held_after = field.state().crafts[field.helm]
            .parts
            .iter()
            .any(|p| p.shape == 0);
        assert!(
            held_after,
            "chainsaw disappeared after cutting instead of staying in hand"
        );
        // Putting it away animates visibly over draw_time before emptying the hands.
        field.crafts[field.helm]
            .1
            .tree_tool(crate::craft::TreeTool::Stow);
        let mut stow_frames = 0;
        for _ in 0..40 {
            assert!(field.step(DT));
            if field.state().crafts[field.helm]
                .parts
                .iter()
                .any(|p| p.shape == 0)
            {
                stow_frames += 1;
            }
        }
        let still_held = field.state().crafts[field.helm]
            .parts
            .iter()
            .any(|p| p.shape == 0);
        assert!(
            stow_frames > 0 && !still_held,
            "saw should stow visibly then leave hands"
        );
    }
}
