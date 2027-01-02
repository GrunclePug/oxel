//! The live simulation. Body addresses are independent of both the render
//! mesh and the moving rigid frame. Only the rig integrates in a local chart.
mod snapshot;
use crate::{
    Brush, Controls, Diagnostics, Geology, GroundCell, Location, Material, Particle, TerrainSample,
    TruckPose, TyreKind, WheelPose,
    atlas::{Atlas, Key, SIDE, leaf::Split, local, tile},
    contact::Coupling,
    dynamics::Dynamics,
    site::Site,
    tick::{self, Guest, Land, Orders, Tick, chart},
};
use oxel_hydro::Forcing;
use oxel_systems::ground::Ground;
use oxel_systems::{Air, Field, GRAVITY, Graph, Port, Ports, Slot, Time};
use oxel_vehicle::{self as rig, Detail, Vehicle};

fn base_cell([x, z]: Key, i: usize) -> Key {
    [
        x * SIDE as i128 + (i % SIDE) as i128,
        z * SIDE as i128 + (i / SIDE) as i128,
    ]
}

/// The longest step in seconds that a world takes in one tick. A longer one
/// becomes ticks of 1/60 s.
pub const LONGEST_TICK: f64 = 1. / 15.;

/// Which cells a closed box has.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Cells {
    /// As open ground: 0.14 m, and 70 mm where something touches it.
    #[default]
    Touched,
    /// All equally wide: 0.14 m, halved this often. Four times gives 9 mm.
    Halved(u32),
}

oxel_systems::params! {
    /// What moves the surface water of a world.
    #[derive(Debug, serde::Serialize, serde::Deserialize)]
    pub enum WaterDetail {
        /// Keep the water in its columns at rest. No flow, pressure or sea boundary.
        Off = "off",
        /// All waves travel at the speed of long ones.
        Shallow = "shallow",
        /// At sea, resolve the pressure that disperses and breaks short waves.
        Surf = "surf",
    }
}

oxel_systems::params! {
    /// Surface flow and the smallest currents worth following.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct WaterSettings {
        /// Surface flow, with optional dispersion at open sea boundaries.
        pub detail: WaterDetail = WaterDetail::Surf, "detail";
        /// Median size of loose sand carried along the bed.
        pub sand_mm: f64 = 0.25, "sand diameter" [0.063..=2.0, "mm", 0.01];
        /// Wait this long on either side of a wave's turn before calling it still.
        pub turn_s: f64 = 3., "wave turn" [1.0..=10.0, "s", 0.1];
        /// Far from activity, slower currents with no driving slope may rest after a full swing.
        pub drift_mps: f64 = 0.05, "visible drift" [0.0..=0.1, "m/s", 0.005];
    }
}

oxel_systems::params! {
    /// Tunable soil, bank, flow, underwater murk and wheel-throw parameters for a world.
    #[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
    pub struct SoilTuning {
        /// Underlying soil, pore, ploughing, fragmentation and snow material laws.
        pub soil: oxel_soil::SoilParams = oxel_soil::SoilParams::default(), "laws";
        /// Stability thresholds for cohesive banks, ridges and isolated peaks.
        pub bank: crate::BankParams = crate::BankParams::default(), "banks";
        /// Rest-arrest thresholds for sliding soil films and rubble creeps.
        pub flow: crate::SoilFlowParams = crate::SoilFlowParams::default(), "flow";
        /// Underwater silt suspension and bubble plume parameters.
        pub murk: crate::MurkParams = crate::MurkParams::default(), "murk";
        /// Wheel-throw clod, stone and dust launch parameters.
        pub roost: crate::RoostParams = crate::RoostParams::default(), "roost";
    }
}

/// Contacts of a vehicle that the project simulates itself, around a centre.
struct Contacts<F>(Location, F);
impl<F: FnMut(&mut dyn Ground, Location, f64)> Guest for Contacts<F> {
    fn at(&self) -> Location {
        self.0
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        (self.1)(ground, origin, dt)
    }
}

type Meet = dyn FnMut(&mut oxel_hydro::flow::Flow, f64) -> f64 + Send + Sync;
/// See [`Domain::open_to_sea`].
pub(crate) struct Sea(pub(crate) Box<Meet>);

/// A simulated piece of world: ground, water, snow and what flies over it.
pub struct Domain {
    pub(crate) id: u64,
    // Outside the bed that moves into the simulation graph at each step.
    #[cfg(feature = "store")]
    remote_prints: Option<std::sync::Arc<crate::Imprints>>,
    pub(crate) bed: Coupling,
    pub(crate) truck: Vehicle,
    pub(crate) tick: Tick,
    pub(crate) forcing: Forcing,
    /// The sun over a world without a sky of its own.
    pub(crate) sun: oxel_coat::Sunshine,
    /// The initial values captured by the current air law, before gusts drift.
    air_law: (crate::wind::Flow, f64, i64),
    tide: bool,
    /// The sky, once somebody put one over it.
    pub(crate) above: Option<crate::heaven::Overhead>,
    /// What the stations of the last one had counted when it was taken away.
    pub(crate) counted: Option<oxel_sky::Stations>,
    /// Snow on the pickup.
    pub(crate) laden: crate::falling::Laden,
    /// Whether the reference pickup is part of this world.
    pickup: bool,
    /// Where the ground is simulated in full when there is no pickup.
    centre: Location,
    /// Where it is simulated in full besides, with a pickup.
    focus: Option<Location>,
    placements: u64,
    /// Where the pickup was after the last tick, and where it looked.
    safe: Option<(Location, f64)>,
}

impl From<Controls> for rig::Controls {
    fn from(c: Controls) -> Self {
        let tyre = match c.tyre {
            TyreKind::Highway => rig::TyreKind::Highway,
            TyreKind::AllTerrain => rig::TyreKind::AllTerrain,
            TyreKind::OffRoad => rig::TyreKind::OffRoad,
            TyreKind::Mud => rig::TyreKind::Mud,
            TyreKind::Chains => rig::TyreKind::Chains,
        };
        Self {
            throttle: c.throttle,
            steer: c.steer,
            brake: c.brake,
            handbrake: c.handbrake,
            engine_off: c.engine_off,
            keys: c.keys,
            help: c.help,
            four_wheel_drive: c.four_wheel_drive,
            diff_lock: c.diff_lock,
            low_gear: c.low_gear,
            tyre,
        }
    }
}
impl Domain {
    /// Your own ground with the reference pickup.
    pub fn new_with_pickup(ground: impl Geology + 'static) -> Self {
        Self::build(Site::new(std::sync::Arc::new(ground)), true)
    }
    /// Your own ground without any vehicle. Step it with [`Self::step_empty`]
    /// or put your own vehicle on it with [`Self::step_with`].
    pub fn new_empty(ground: impl Geology + 'static) -> Self {
        Self::build(Site::new(std::sync::Arc::new(ground)), false)
    }
    /// Your own ground in a closed box between two corners in metres, like the
    /// tank or the soil bin of an experiment. Nothing streams in or out: all of
    /// its cells are there at the finest pitch from the start, and neither
    /// ground, snow nor water passes a wall. The corners go to the nearest
    /// border of a cell of [`crate::CELL`] metres.
    ///
    /// Unlike open ground it starts in motion. A pile steeper than it can rest
    /// falls on the first step. Keep what you put into it off the walls: thrown
    /// matter flies over them and is gone.
    ///
    /// ```
    /// use oxel_ground::{Column, Domain, Location};
    /// let tank = |[x, _z]: [f64; 2]| Column { water_level: Some(if x < 0. { 0.5 } else { 0.1 }), ..Column::default() };
    /// let mut world = Domain::new_box(tank, [[-3., -0.5], [3., 0.5]]);
    /// for _ in 0..30 {
    ///     world.step_empty(1. / 60., Location::ZERO);
    /// }
    /// assert!(world.sample(Location::new(0.5, 0., 0.)).water > 0.15);
    /// ```
    pub fn new_box(ground: impl Geology + 'static, corners: [[f64; 2]; 2]) -> Self {
        Self::new_box_of(Cells::Touched, ground, corners)
    }
    /// The same with a choice of its cells. The corners go to the nearest border
    /// of a cell of that size.
    pub fn new_box_of(
        cells: Cells,
        ground: impl Geology + 'static,
        corners: [[f64; 2]; 2],
    ) -> Self {
        Self::boxed(cells, ground, corners, false)
    }
    fn boxed(
        cells: Cells,
        ground: impl Geology + 'static,
        corners: [[f64; 2]; 2],
        pickup: bool,
    ) -> Self {
        let halvings = match cells {
            Cells::Touched => 0,
            Cells::Halved(n) => n,
        };
        assert!(
            halvings <= Split::FINEST,
            "a cell can be halved {} times, not {halvings}",
            Split::FINEST
        );
        let pitch = Split(halvings).pitch();
        let walls = corners.map(|c| {
            let [x, z] = c.map(|v| (v / pitch).round() as i128);
            // The centre of a cell is exact, and so is half a cell back.
            Split(halvings)
                .centre([x, z])
                .translated([-0.5 * pitch, 0., -0.5 * pitch])
        });
        let split = match cells {
            Cells::Touched => Split::usual(),
            Cells::Halved(n) => Split(n),
        };
        let site = Site::new(std::sync::Arc::new(ground)).within(walls, halvings > 0);
        Self::build_split(site, pickup, split)
    }
    /// The same box with one wheel of the pickup on a carriage above its
    /// middle, as in a soil bin. [`Self::carriage_mut`] sets the load, the speed
    /// and the turning, which hold through [`Self::step`]. The ground, the prints
    /// and whatever flies get the same from this wheel as from the pickup's.
    pub fn new_box_with_wheel(
        ground: impl Geology + 'static,
        corners: [[f64; 2]; 2],
        carriage: rig::rigid::Carriage,
    ) -> Self {
        let mut world = Self::boxed(Cells::Touched, ground, corners, true);
        let [x, _, z] = world.truck.position;
        world.truck = Vehicle::on_carriage(x, z, carriage, &world.bed);
        world.show_pickup();
        world
    }
    /// The carriage of [`Self::new_box_with_wheel`].
    pub fn carriage(&self) -> Option<&rig::rigid::Carriage> {
        self.truck.carriage.as_ref()
    }
    pub fn carriage_mut(&mut self) -> Option<&mut rig::rigid::Carriage> {
        self.truck.carriage.as_mut()
    }
    fn build(site: Site, pickup: bool) -> Self {
        Self::build_split(site, pickup, Split::usual())
    }
    pub(crate) fn next_id() -> u64 {
        use std::sync::atomic::{AtomicU64, Ordering};
        static NEXT: AtomicU64 = AtomicU64::new(1);
        NEXT.fetch_add(1, Ordering::Relaxed)
    }
    fn build_split(site: Site, pickup: bool, split: Split) -> Self {
        let p = site.spawn();
        let air = site.temperature();
        let tick = Tick::new(
            pickup,
            Coupling::new(Atlas::new(site.clone()), p),
            Vehicle::default(),
        );
        let mut map = Atlas::new(site);
        map.split = split;
        map.imprints.guest = !pickup;
        map.pickup = pickup;
        map.activate_around(p);
        let origin = chart(p);
        let bed = Coupling::new(map, origin);
        let [x, _, z] = p.relative_to(origin);
        let truck = if pickup {
            Vehicle::spawn(x, z, 0., &bed)
        } else {
            // The graph retains a slot for the optional pickup.
            Vehicle::default()
        };
        let mut world = Self {
            id: Self::next_id(),
            #[cfg(feature = "store")]
            remote_prints: None,
            bed,
            truck,
            tick,
            air_law: Default::default(),
            forcing: Forcing {
                air_temp_c: air,
                heat_transfer_wm2k: 10.,
                ..Default::default()
            },
            sun: oxel_coat::Sunshine::NONE,
            tide: false,
            above: None,
            counted: None,
            laden: Default::default(),
            pickup,
            centre: p,
            focus: None,
            placements: 0,
            safe: None,
        };
        world.show_pickup();
        world.show_air();
        world
    }
    /// Start over on other ground, or the same as before. A box keeps its walls, and
    /// systems of your own stay in the graph.
    pub fn reset(&mut self, ground: impl Geology + 'static) {
        let old = &self.bed.map.site;
        let mut site = Site::new(std::sync::Arc::new(ground));
        if let Some(walls) = old.corners() {
            site = site.within(walls, old.is_fine());
        }
        let (wind, above) = (self.wind(), self.above.take());
        let (marks, tuning) = (self.bed.marks, self.soil_tuning());
        // The outgoing atlas must publish the prints with their ground
        // before moving the renderer's revision history to the new map.
        #[cfg(feature = "store")]
        self.bed.map.finish_store();
        // Same store, so that a renderer sees the old prints being removed.
        let mut imprints = std::mem::take(&mut self.bed.map.imprints);
        let mut fresh = Self::build_split(site, self.pickup, self.bed.map.split);
        fresh.bed.map.water = self.bed.map.water;
        fresh.set_water_reach(self.bed.map.water_reach);
        fresh.set_sampling_seed(self.sampling_seed());
        fresh.set_resolution(self.resolution());
        fresh.set_resolution_zones(self.resolution_zones());
        std::mem::swap(&mut fresh.tick, &mut self.tick);
        *fresh.tick.graph.edit(&fresh.tick.dynamics) = tick::Held(Dynamics::default());
        *self = fresh;
        self.set_marks(marks);
        self.set_soil_tuning(tuning);
        imprints.clear();
        self.bed.map.imprints = imprints;
        self.bed.debris.flow.set(wind);
        self.above = above;
        self.count_anew();
        self.follow_sky();
        self.sync_wind_sea();
        self.show_air();
        self.show_pickup();
    }
    /// What moves dust, spray and snow. The air is still unless it is set.
    pub fn wind(&self) -> crate::Wind {
        self.bed.debris.flow.wind()
    }
    /// A change takes effect at once and leaves the gusts where they are.
    ///
    /// The law behind it holds up to 50 m/s and for a roughness of 0.01 mm to
    /// 0.5 m. Anything beyond counts as the limit.
    ///
    /// # Panics
    /// Where a number is not finite, the speed is negative or the land has no
    /// roughness.
    pub fn set_wind(&mut self, wind: crate::Wind) {
        if self.above.is_some() || wind == self.wind() {
            return;
        }
        self.bed.debris.flow.set(wind);
        self.sync_wind_sea();
        self.show_air();
    }
    /// Velocity of the air in m/s with its gusts, `above` metres over the
    /// ground, snow or water at a place.
    pub fn wind_at(&self, place: Location, above: f64) -> [f64; 3] {
        self.bed.debris.flow.at(place, above)
    }
    /// Let the sun shine from there, given as a vector of any length, with so many W/m² on a
    /// face that looks at it. It warms and dries what vehicles wear. Snow on the ground does
    /// not feel it. A world with a sky has the sun of that.
    pub fn set_sun(&mut self, toward: [f64; 3], beam: f64) {
        self.sun = crate::coats::sunshine(toward, beam);
    }
    pub fn set_weather(&mut self, rain_mps: f64, temp_c: f64, tide: bool) {
        self.tide = tide;
        let inlet = tide && self.bed.map.site.inlet().is_some();
        if self.bed.map.tide != inlet {
            self.bed.map.tide = inlet;
            self.bed.map.replan = true;
        }
        if self.above.is_some() {
            return;
        }
        let falls = rain_mps.max(0.);
        self.weather(Forcing {
            air_temp_c: temp_c,
            rain_mps: if temp_c > 0. { falls } else { 0. },
            snowfall_mps: if temp_c <= 0. { falls } else { 0. },
            ..self.forcing
        });
    }
    /// The ground hears of the weather.
    pub(crate) fn weather(&mut self, forcing: Forcing) {
        let temp_c = forcing.air_temp_c;
        let map = &mut self.bed.map;
        let changed = self.forcing.air_temp_c != temp_c;
        if changed {
            let heating =
                self.forcing.solar_wm2 + self.forcing.heat_transfer_wm2k.max(0.) * temp_c > 0.;
            map.temperature_changed(heating);
        }
        self.forcing = forcing;
        // Both archived and observer-retained packs must have their
        // physical pitch resolved before the API exposes the new weather.
        if changed && map.replan {
            self.activate();
        }
        if changed {
            self.show_air();
        }
    }
    /// Replace all camera caches. These places can be inspected without
    /// changing the resolution or extent of the physical simulation.
    pub fn set_observers(&mut self, targets: &[Location]) {
        self.bed.map.set_observers(targets);
        self.activate();
    }
    /// Retain a single camera cache.
    pub fn set_observer(&mut self, target: Location) {
        self.set_observers(&[target]);
    }
    /// Drop all additional camera caches.
    pub fn follow(&mut self) {
        self.set_observers(&[]);
    }
    /// Replace the additional places to simulate in full, e.g. the positions
    /// of other players. They persist across ticks until replaced, including
    /// in worlds without a pickup. An empty slice removes all of them.
    pub fn set_centres(&mut self, centres: &[Location]) {
        self.bed.map.set_centres(centres);
        self.activate();
    }
    /// What holds until the next change, for the time between two ticks.
    fn orders(&self) -> Orders {
        Orders {
            dt: 0.,
            controls: Default::default(),
            // A sleeper has not integrated since the last request.
            detail: self.tick.graph.look(&self.tick.orders).detail,
            centre: (!self.pickup).then_some(self.centre),
            focus: self.focus,
            forcing: self.forcing,
            tide: self.tide,
        }
    }
    fn activate(&mut self) {
        self.orders().activate(&mut self.bed, &self.truck);
    }
    /// Tell the systems of the project where the pickup was put.
    pub(crate) fn show_pickup(&mut self) {
        if !self.pickup {
            return;
        }
        let state = tick::body(&self.bed, &self.truck, self.tick.graph.ladder().tick());
        self.tick
            .graph
            .edit(&self.tick.ports.bodies)
            .set(Self::PICKUP, vec![state]);
    }
    /// Tell them what the air does from now on. The gusts travel on as they do
    /// for the dust.
    pub(crate) fn show_air(&mut self) {
        if self.above.is_some() {
            return;
        }
        self.air_law = (
            self.bed.debris.flow,
            self.forcing.air_temp_c,
            self.tick.graph.now().0,
        );
        *self.tick.graph.edit(&self.tick.ports.air) = Self::air_field(self.air_law);
    }

    fn air_field((flow, air_c, since): (crate::wind::Flow, f64, i64)) -> Field<Air> {
        let law = move |at: Location, above: f64, t: Time| {
            let mut flow = flow;
            flow.pass(Time(t.0 - since).seconds());
            let kelvin = 273.15 + air_c;
            // As much of it as rests on this height, all equally warm.
            let still = Air::earth(1., kelvin, 0.);
            let pressure = 101325. * (-GRAVITY * at.local[1] / (still.gas * kelvin)).exp();
            Air {
                pressure,
                wind: flow.at(at, above),
                ..still
            }
        };
        Field::new(law)
    }
    /// Sets the pickup on its wheels, out of the water if it lies in a lake.
    pub fn rescue(&mut self) {
        let [x, z] = self.truck.dry(&self.bed);
        let at = self.bed.origin.translated([x, 0., z]);
        self.relocate(at, self.truck.yaw());
    }
    /// The vehicle whose first wheel has this number is about to be set down somewhere
    /// else. The water closes where it was, and its wheels meet that of the new place as
    /// if they had never been in any.
    pub fn let_go(&mut self, first: usize) {
        self.bed.let_go(first);
    }
    /// The pickup drives on with other numbers, see
    /// [`Vehicle::rebuild`](rig::Vehicle::rebuild).
    pub fn rebuild(&mut self, build: std::sync::Arc<rig::Build>) {
        self.truck.rebuild(build);
    }
    /// The sprung body of the pickup wears a coat, see [`rig::Vehicle::body_wears`].
    pub fn body_wears(&mut self, coat: rig::CoatLoad) {
        self.truck.body_wears(coat);
    }
    /// The wheels of the pickup wear coats, see [`rig::Vehicle::wears`].
    pub fn wheel_wears(&mut self, wheel: usize, coat: rig::CoatLoad, full: f64) {
        self.truck.wears(wheel, coat, full);
    }
    /// Synchronously load exact saved ground for the immediate placement ring
    /// around `at`. Called only outside simulation steps (Rescue, spawning a
    /// craft or person) so nothing stands or falls on a coarse preview.
    pub fn load_ground_at(&mut self, at: Location) {
        #[cfg(feature = "store")]
        if let Err(error) = self.bed.map.load_exact_at(at) {
            eprintln!("Could not load placement ground: {error}");
        }
        #[cfg(not(feature = "store"))]
        let _ = at;
    }
    /// Relocation places the tyres on the current bed. It is never called by
    /// ordinary driving, collision response or chart changes.
    pub fn relocate(&mut self, at: Location, yaw: f64) {
        self.bed.map.serial += 1;
        self.placements += 1;
        self.bed.leave_water();
        self.bed.origin = chart(at);
        self.bed.map.activate_around(at);
        self.load_ground_at(at);
        let [x, _, z] = at.relative_to(self.bed.origin);
        self.truck.relocate(x, z, yaw, &self.bed);
        self.show_pickup();
    }
    /// Advance by `dt` seconds with the reference pickup under `controls`.
    /// The rigid solver further substeps at 240 Hz.
    pub fn step(&mut self, dt: f64, controls: Controls) {
        debug_assert!(
            self.pickup,
            "this world has no pickup, use step_with or step_empty"
        );
        self.focus = None;
        crate::workers::inside(|| {
            self.advance::<dyn Guest>(Detail::Full, dt, controls.into(), &mut [])
        });
    }
    /// Advance by `dt` seconds with a vehicle of your own, centred at `at`.
    /// `contact` runs once per tick, see [`LONGEST_TICK`]. It receives the ground,
    /// the origin of the ground's local coordinates and the tick length.
    /// Read heights and strength there, and give back every load with
    /// [`Ground::apply`], so that ruts, berms and spray follow from it. If it has
    /// treads to press in and to clog, it is a [`Guest`] of [`Self::step_among`],
    /// which gets the ground for tyres in its [`Guest::drive`].
    pub fn step_with(
        &mut self,
        dt: f64,
        at: Location,
        contact: impl FnMut(&mut dyn Ground, Location, f64),
    ) {
        debug_assert!(
            !self.pickup,
            "this world already has the reference pickup, use step_among"
        );
        self.centre = at;
        self.advance::<dyn Guest + '_>(
            Detail::Full,
            dt,
            Default::default(),
            &mut [&mut Contacts(at, contact)],
        );
    }
    /// Advance by `dt` seconds with the pickup, if this world has one, and with
    /// anything of your own beside it. The guests meet the ground once per tick,
    /// see [`LONGEST_TICK`], after the pickup. Consecutive vehicles that give
    /// a [first wheel](Guest::first_wheel) run in that order. All other
    /// guests retain their places in the supplied slice.
    ///
    /// The ground runs around the pickup and around `focus` (21 m by default)
    /// too, which is where the player is when they are not in the pickup. Other
    /// guests keep local patches around their [supports](Guest::supports).
    pub fn step_among(
        &mut self,
        dt: f64,
        controls: Controls,
        focus: Option<Location>,
        guests: &mut [&mut (dyn Guest + Send)],
    ) {
        self.step_among_at(Detail::Full, dt, controls, focus, guests);
    }
    /// As [`Self::step_among`], with a choice of wheel solver for an unattended
    /// pickup. A push or disturbance can still require full detail.
    pub fn step_among_at(
        &mut self,
        detail: Detail,
        dt: f64,
        controls: Controls,
        focus: Option<Location>,
        guests: &mut [&mut (dyn Guest + Send)],
    ) {
        if self.pickup {
            self.focus = focus;
        } else if let Some(at) = focus {
            self.centre = at;
        }
        crate::workers::inside(|| self.advance(detail, dt, controls.into(), guests));
    }
    /// Do two things between two steps at the same time: `aside` on a worker that solves
    /// the ground in a step, and `here` on this thread.
    pub fn meanwhile<A: Send, B>(
        aside: impl FnOnce() -> A + Send,
        here: impl FnOnce() -> B,
    ) -> (A, B) {
        crate::workers::meanwhile(aside, here)
    }
    /// Step independent regions on the same workers that solve their ground.
    /// Each region owns its domain and guests. This lets the workers move on
    /// to wheels or tiles in another region as soon as theirs finish, without
    /// starting an operating system thread per region on every tick.
    pub fn step_regions<R: Send>(regions: &mut [R], step: impl Fn(&mut R) + Sync) {
        crate::workers::each(regions, 1, |_, region| step(region));
    }
    /// Advance by `dt` seconds with nothing on the ground. Everything near
    /// `at` runs in full, and what is already moving elsewhere goes on.
    pub fn step_empty(&mut self, dt: f64, at: Location) {
        debug_assert!(!self.pickup, "use step for a world with a pickup");
        self.centre = at;
        self.advance::<dyn Guest>(Detail::Full, dt, Default::default(), &mut []);
    }
    fn advance<G: Guest + ?Sized>(
        &mut self,
        detail: Detail,
        dt: f64,
        controls: rig::Controls,
        guests: &mut [&mut G],
    ) {
        if !(dt > 0. && dt.is_finite()) {
            return;
        }
        let n = if dt < LONGEST_TICK * (1. + 1e-9) {
            1
        } else {
            (dt * 60. * (1. - 1e-9)).ceil() as usize
        };
        // To the nearest length that the graph can count, which is exact for all
        // usual rates. So all systems agree on the time.
        self.tick.graph.set_tick(dt / n as f64);
        let dt = self.tick.graph.ladder().tick();
        if !self.pickup {
            self.bed.origin = chart(self.centre);
        }
        self.follow_sky();
        let orders = Orders {
            detail,
            dt,
            controls,
            ..self.orders()
        };
        let visit = Visit::begin(self, orders);
        for _ in 0..n {
            visit.world.tick.visit(dt, guests);
        }
        drop(visit);
        if let Some(what) = self.keep_pickup() {
            crate::mend::wrong(format_args!("{what}"));
        }
        self.lade(n as f64 * dt);
    }
    /// Put a new pickup where the old one was if that is nowhere now, and tell it,
    /// see [`crate::mend`]. What stuck to its tyres is lost.
    pub(crate) fn keep_pickup(&mut self) -> Option<String> {
        if !self.pickup {
            return None;
        }
        if self.truck.is_sound() {
            self.safe = Some((
                self.bed.origin.translated(self.truck.position),
                self.truck.yaw(),
            ));
            return None;
        }
        let t = &self.truck;
        let what = format!(
            "the pickup is at {:?} with {:?} and turns with {:?}",
            t.position, t.velocity, t.angular_velocity
        );
        let (at, yaw) = self.safe?;
        self.truck = Vehicle {
            tyre: t.tyre,
            carriage: t.carriage,
            ..Vehicle::new(t.build.clone())
        };
        self.relocate(at, yaw);
        Some(what)
    }
    pub fn sample(&self, p: Location) -> TerrainSample {
        self.bed.map.look(p)
    }
    /// Height of the ground and depth of the water on it, the same as in [`Self::sample`] to
    /// the last bit and several times cheaper.
    pub fn surface(&self, p: Location) -> [f64; 2] {
        self.bed.map.surface(p)
    }
    /// One base-resolution physics cell, including dormant or generated ground.
    pub fn physics_cell(&self, cell: [i128; 2]) -> crate::GroundCell {
        self.bed.map.full(cell)
    }
    /// The base cell at generation, before edits.
    pub fn generated_cell(&self, cell: Key) -> GroundCell {
        self.bed.map.site.initial(cell)
    }
    /// Visit changed tiles between steps. A caller compares the cells against
    /// its previous view. The return value is the cursor for the next call.
    pub fn visit_edits(&self, since: u64, mut visit: impl FnMut(Key, GroundCell)) -> u64 {
        let map = &self.bed.map;
        for t in &map.patches {
            if t.altered && t.stamp > since {
                for i in 0..SIDE * SIDE {
                    visit(base_cell(t.key, i), t.fine(i));
                }
            }
        }
        map.serial
    }

    /// Drain the base cells written since the last call, once per cell even
    /// across several physics steps. One consumer per session. Call at setup
    /// (including after restore) to subscribe to tiles that leave memory.
    /// Neither these marks nor the subscription are part of a checkpoint.
    pub fn drain_edits(&mut self, mut visit: impl FnMut(&Self, Key, GroundCell)) {
        let retired = self.bed.map.unsent_tiles.replace(Default::default());
        if let Some(keys) = retired {
            for key in keys {
                if let Some(&i) = self.bed.map.ids.get(&key) {
                    // Left and came back in the same batch.
                    self.bed.map.patches[i].unsent = Default::default();
                }
                for i in 0..SIDE * SIDE {
                    let at = base_cell(key, i);
                    visit(self, at, self.physics_cell(at));
                }
            }
        }
        for slot in 0..self.bed.map.patches.len() {
            let tile = &mut self.bed.map.patches[slot];
            let cells = std::mem::take(&mut tile.unsent);
            if tile.altered && cells.any() {
                let tile = &self.bed.map.patches[slot];
                for i in cells.iter() {
                    visit(self, base_cell(tile.key, i), tile.fine(i));
                }
            }
        }
    }

    /// Validate the entire batch before exposing either side of a rut.
    pub fn replace_cells(&mut self, changes: &[(Key, GroundCell)]) -> bool {
        if !changes.iter().all(|(_, c)| c.is_sound()) {
            return false;
        }
        if changes.is_empty() {
            return true;
        }
        let map = &mut self.bed.map;
        map.serial += 1;
        for &(key, cell) in changes {
            let id = map.ensure(tile(key), 0);
            #[cfg(feature = "store")]
            map.note_replacement(key, changes[0].0);
            let t = &mut map.patches[id];
            let i = local(key);
            t.data[i] = cell;
            t.wet |= cell.env.water.depth > 0.;
            t.soil_active = true;
            // The solver may put still soil to rest immediately. Its stored
            // load must keep fading even when nothing moves in this tile.
            if cell.layer.confinement > 0. {
                t.loads.mark(i);
                t.fading = true;
            }
            t.touch_cell(map.serial, i);
        }
        map.hand_all_down();
        true
    }

    /// Keep wheel coordinates in the same chart while reconciling a prediction.
    pub fn correct_pickup(&mut self, correct: impl FnOnce(Location, &mut Vehicle)) {
        if self.has_pickup() {
            correct(self.bed.origin, &mut self.truck);
            self.show_pickup();
        }
    }
    /// Finest resident sheet under a contact, from its first cell centre.
    /// Rows run along +X. Borrow it only between solver steps.
    pub fn contact_patch(&self, p: Location) -> Option<(Location, f64, &[crate::GroundCell])> {
        let map = &self.bed.map;
        let t = map.sheet(map.spot(map.split.at(p))?.sheet);
        Some((t.point(0), t.spacing(), &t.data))
    }
    /// Width in metres of the finest cell at a place, whether it moves or not.
    pub fn pitch(&self, p: Location) -> f64 {
        let m = &self.bed.map;
        m.spot(m.split.at(p))
            .map_or(crate::CELL, |s| m.sheet(s.sheet).spacing())
    }
    /// The ground below a place, to ask for its strength at any depth. This is
    /// one column of [`crate::CELL`] metres, and depths count from the top of its soil.
    ///
    /// ```
    /// use oxel_ground::{Column, Domain, Location};
    /// let beach = |_: [f64; 2]| Column { soil: [0., 2., 0., 0.], moisture: 0.2, water_level: Some(-0.5), ..Column::default() };
    /// let world = Domain::new_empty(beach);
    /// let ground = world.soil_at(Location::ZERO);
    /// assert!(ground.at(0.3).cohesion > 400.); // damp sand
    /// assert_eq!(ground.at(0.8).cohesion, 0.); // below the water table
    /// ```
    pub fn soil_at(&self, p: Location) -> oxel_soil::Profile {
        self.bed.map.full(p.cell).profile()
    }
    /// The snow of that column as it is now: its kind, warmth and what pressed it.
    pub fn snow_at(&self, p: Location) -> oxel_soil::snow::Snow {
        let soil = &self.bed.soil;
        self.bed
            .map
            .full(p.cell)
            .env
            .snow_with(self.bed.map.now, &soil.snow_age, &soil.snow_bonds)
    }
    /// Finite-volume pitch in metres at a body address. None when the
    /// region has no active time integrator, even if it has stored edits.
    /// Finer cells where something touched the ground do not count here.
    pub fn active_pitch(&self, p: Location) -> Option<f64> {
        let (k, _) = self.bed.map.index(p.cell)?;
        let t = &self.bed.map.patches[k];
        t.active.then(|| t.spacing())
    }
    pub fn has_pickup(&self) -> bool {
        self.pickup
    }
    /// The current game, world or scene table for open ground.
    pub fn resolution(&self) -> crate::Resolution {
        self.bed.map.resolution.table
    }
    /// Change the step and extent in place between ticks. Contact and moving
    /// matter can require finer cells. A closed box retains its authored grid.
    /// Returns false without changing the world if a distance is out of range.
    pub fn set_resolution(&mut self, table: crate::Resolution) -> bool {
        if !table.valid() {
            return false;
        }
        if table != self.resolution() {
            self.bed.map.resolution.table = table;
            self.apply_resolution();
        }
        true
    }
    /// Local overrides in order of increasing priority.
    pub fn resolution_zones(&self) -> &[crate::ResolutionZone] {
        &self.bed.map.resolution.zones
    }
    /// Replace local tables. Each tests the tile centre at its authored ground
    /// elevation in chart 0. Pins keep a site fine even without a player.
    /// Reject invalid shapes, more than 64 zones or pinned search windows
    /// totalling more than 1024 tiles, leaving the previous settings intact.
    pub fn set_resolution_zones(&mut self, zones: &[crate::ResolutionZone]) -> bool {
        if !crate::resolution::Coverage::accepts(zones) {
            return false;
        }
        if zones != self.resolution_zones() {
            self.bed.map.resolution.zones = zones.to_vec();
            self.apply_resolution();
        }
        true
    }
    fn apply_resolution(&mut self) {
        // A reader may have drawn the old sheets already, even while paused.
        self.bed.map.serial += 1;
        self.bed.map.replan = true;
        self.activate();
    }
    /// Surface flow settings in effect in this world.
    pub fn water(&self) -> WaterSettings {
        self.bed.map.water
    }
    /// Apply the game's, world's or scene's choice of surface flow. Off drops the
    /// solver and stops currents immediately. Weather, infiltration and edits still act
    /// on the columns. Resume from their current contents, without catching up.
    pub fn set_water(&mut self, settings: WaterSettings) {
        let map = &mut self.bed.map;
        let on = settings.detail != WaterDetail::Off;
        let was_on = map.water.detail != WaterDetail::Off;
        if was_on != on {
            self.tick.flow(on);
            if !on {
                map.floats.stop();
                map.stop_currents();
                self.bed.foam.release();
                self.bed.swell.release();
            }
            let d = &mut self.bed.trace;
            d.pressure_impulse_ns = [0.; 3];
            d.pressure_couple_nms = [0.; 3];
            (d.substeps, d.water_cells) = (0, 0);
            for t in map.patches.iter_mut().chain(&mut map.leaves) {
                if !on {
                    t.halt_water(map.serial);
                    t.moored = Vec::new();
                } else if t.active && (t.wet || t.contacted) {
                    t.rouse();
                }
            }
            map.replan = true;
        }
        map.water = settings;
    }
    /// Keep wet tiles fine this far from each simulation centre, in metres.
    /// Beyond it a closed basin can use wider cells too. None restores the
    /// site's own plan. A camera alone never changes the water grid.
    pub fn set_water_reach(&mut self, metres: Option<f64>) {
        assert!(metres.is_none_or(|m| m.is_finite() && m >= 0.));
        let map = &mut self.bed.map;
        if map.water_reach != metres {
            map.water_reach = metres;
            map.replan = true;
        }
    }

    /// Let the water go on into a sea. After each tick `meet` leads the cells at the
    /// edge to what the sea does there, as `oxel_hydro::sea::rim` does it, for so many
    /// seconds. It gives the water that came in, m³, which adds up in
    /// [`crate::Diagnostics::tide_m3`]. With surf enabled, waves disperse and break.
    pub fn open_to_sea(
        &mut self,
        meet: impl FnMut(&mut oxel_hydro::flow::Flow, f64) -> f64 + Send + Sync + 'static,
    ) {
        self.bed.map.sea = Some(Sea(Box::new(meet)));
    }
    /// Step all water together, as fast as its fastest cell needs, and let none
    /// of it rest. Slow, and what rigs judge the usual way against.
    #[doc(hidden)]
    pub fn set_restless(&mut self, on: bool) {
        self.bed.map.restless = on;
    }
    /// The slot of the pickup in [`Self::ports`]. Nobody else ever gets it.
    pub const PICKUP: Slot = tick::PICKUP;
    /// Everything that acts in a tick, to look at: [`Graph::systems`] says what
    /// each part costs, [`Graph::dot`] draws them.
    pub fn graph(&self) -> &Graph {
        &self.tick.graph
    }
    /// Add systems of your own, each at a step of its own. That is the longest one
    /// its law allows, and a tick of the world times a power of two.
    /// They meet the world in [`Self::ports`] and share ports of their own. The
    /// [guide](oxel_systems::guide) shows how to write one that fits any
    /// world. A rope of 8 m from the pickup to a post:
    ///
    /// ```
    /// use oxel_ground::{systems::{Io, Next, Ports, Push, Span, Step, TICK}, Column, Controls, Domain};
    ///
    /// let mut world = Domain::new_with_pickup(|_: [f64; 2]| Column { soil: [0.2, 0., 0., 0.], ..Column::default() });
    /// let post = world.pose().position;
    /// let Ports { bodies, pushes, .. } = world.ports();
    /// world.graph_mut().add("rope", Step::within(TICK), |w| {
    ///     let (bodies, pushes) = (w.reads(&bodies), w.gives(&pushes));
    ///     move |io: &Io, over: Span| {
    ///         let (bodies, mut pushes) = (io.read(&bodies), io.give(&pushes));
    ///         let pickup = bodies.last(Domain::PICKUP).unwrap()[0];
    ///         let [x, y, z] = pickup.at.relative_to(post);
    ///         let length = (x * x + y * y + z * z).sqrt();
    ///         if length > 8. {
    ///             // How fast it leaves, others included, and the mass that answers.
    ///             let row = [x / length, y / length, z / length, 0., 0., 0.];
    ///             let end = pickup.side(&row, pushes.due(Domain::PICKUP, 0, over.to));
    ///             // A spring of 200 kN/m as long as it will be after this step.
    ///             let (h, k) = (over.dt(), 2e5 * over.dt());
    ///             let j = k * (length - 8. + h * end.level) / (1. + k * h / end.capacity);
    ///             let pull = Push { axes: pickup.at.chart, six: row.map(|v| -j.max(0.) * v) };
    ///             pushes.give(Domain::PICKUP, 0, pull, over);
    ///         }
    ///         Next::Again
    ///     }
    /// });
    /// for _ in 0..600 {
    ///     world.step(TICK, Controls { throttle: 1., ..Controls::default() });
    /// }
    /// let [x, _, z] = world.pose().position.relative_to(post);
    /// assert!((7.9..8.1).contains(&x.hypot(z)));
    /// ```
    ///
    /// Order: the longest step first, then the lowest rank, then the name. What
    /// is here already has the step of a tick and ranks from 10 to 120, so a
    /// system with that step and no rank goes first, and what it gives arrives
    /// in the same tick. That suits whatever is stiff. A faster one follows the
    /// pickup through the tick, and its pushes arrive in the next.
    ///
    /// A tick is as long as the world steps, up to [`LONGEST_TICK`], and it may
    /// change between two steps. Save the enclosing world with [`Self::checkpoint`].
    pub fn graph_mut(&mut self) -> &mut Graph {
        &mut self.tick.graph
    }
    /// Where systems of your own meet the world. The pickup is in `bodies` under
    /// [`Self::PICKUP`], placed at the centre of its body without the wheels. A
    /// body that you simulate gets a slot from `Look::enter`.
    ///
    /// The air has the wind of [`Self::set_wind`] and the temperature of
    /// [`Self::set_weather`], or those of [`Self::set_sky`]. The laws of the
    /// ground itself still use 9.81 m/s² and their own air, whatever you write to
    /// these ports.
    pub fn ports(&self) -> Ports {
        self.tick.ports.clone()
    }
    /// The rank for a system that meets the ground, right after the pickup and
    /// before the water of the tick.
    pub const MEET: i32 = tick::MEET;
    /// The rank for a system in which bodies run into each other. It is before the
    /// pickup and all guests, so that what it gives them, best with
    /// [`Giving::blow`](oxel_systems::Giving::blow), moves them in the same tick.
    pub const TOUCH: i32 = tick::TOUCH;
    /// The ground and its water, for a system of your own that presses on it,
    /// wades or only looks. A stone that weighs on the sand:
    ///
    /// ```
    /// use oxel_ground::{systems::{Io, Next, Span, Step}, Column, Contact, Domain, Location};
    ///
    /// let mut world = Domain::new_empty(|_: [f64; 2]| Column { soil: [0., 0.5, 0., 0.], ..Column::default() });
    /// let (ground, at) = (world.ground(), Location::new(2., 0., 3.));
    /// world.graph_mut().add("stone", Step::new(0), |w| {
    ///     w.rank(Domain::MEET);
    ///     let ground = w.writes(&ground);
    ///     move |io: &Io, over: Span| {
    ///         io.write(&ground).meet(at, |ground, origin| {
    ///             let [x, _, z] = at.relative_to(origin);
    ///             let (bed, load) = (ground.sample(x, z), 5000.);
    ///             ground.apply(Contact {
    ///                 point: [x, bed.height, z], normal: bed.normal, forward: [0., 0., 1.],
    ///                 impulse: [0., -load * over.dt(), 0.], normal_load: load, pressure: load / 0.09,
    ///                 length: 0.3, width: 0.3, dt: over.dt(), ..Contact::default()
    ///             });
    ///         });
    ///         Next::Again
    ///     }
    /// });
    /// world.step_empty(0.5, at);
    /// assert!(world.sample(at).height < -0.005);
    /// ```
    ///
    /// To look, open it with `w.senses` and say what you look at and how large a
    /// change must be to wake you. Between two ticks it holds a stand-in without any
    /// past: then ask [`Self::sample`] or [`Self::cover`].
    pub fn ground(&self) -> Port<Land> {
        self.tick.ground.clone()
    }
    /// Have the ground around a place in full from the next tick on, for something
    /// that you have just put there. A system that moves it holds it from then on with
    /// [`Land::hold`].
    pub fn hold(&mut self, at: Location) {
        self.bed.map.held.push(tile(at.cell));
        self.bed.map.replan = true;
    }
    /// How often the pickup was put somewhere, by a rescue or a relocation.
    /// It did not drive between two poses with different counts.
    pub fn placements(&self) -> u64 {
        self.placements
    }
    /// Pose of the reference pickup. A soil bin has only its first wheel.
    /// Empty worlds keep a vehicle for later use but expose no wheels.
    pub fn pose(&self) -> TruckPose {
        let origin = self.bed.origin;
        let t = &self.truck;
        TruckPose {
            position: origin.translated(t.position),
            orientation: t.orientation,
            velocity: t.velocity,
            angular_velocity: t.angular_velocity,
            wheels: std::array::from_fn(|i| {
                if !self.pickup || (i > 0 && t.carriage.is_some()) {
                    return WheelPose {
                        orientation: [0., 0., 0., 1.],
                        ..WheelPose::default()
                    };
                }
                let w = &t.wheels[i];
                WheelPose {
                    patches: w.patches.map(|p| crate::PatchPlane {
                        point: origin.translated(p.point),
                        normal: p.normal,
                        forward: p.forward,
                        length: p.length,
                        width: p.width,
                        centre_offset: p.centre_offset,
                        compression: p.compression,
                        load: p.load,
                    }),
                    position: origin.translated(w.position),
                    point: origin.translated(w.point),
                    velocity: w.velocity,
                    orientation: w.orientation,
                    normal: w.normal,
                    omega: w.omega,
                    spin: w.spin,
                    steering: w.steer,
                    travel: w.travel,
                    compression: w.deflection,
                    load: w.normal_load,
                    pressure: w.pressure,
                    slip: w.slip,
                    grounded: w.grounded,
                    radius: w.mount.tyre.radius,
                    width: w.mount.tyre.width,
                    tractive_force: w.tractive_force,
                    lateral_force: w.lateral_force,
                    torque: w.torque,
                    sinkage: w.sinkage,
                    coating: w.coverage,
                    material: match w.material {
                        0 => Material::Asphalt,
                        1 => Material::Gravel,
                        2 => Material::Sand,
                        3 => Material::Dirt,
                        5 => Material::Snow,
                        _ => Material::Mud,
                    },
                }
            }),
        }
    }
    /// Counts of hot patches, sparse dormant patches and their delta payload
    /// in bytes, excluding tree and allocator overhead.
    pub fn residency(&self) -> (usize, usize, usize) {
        let m = &self.bed.map;
        (
            m.patches.len(),
            m.dormant.len(),
            m.dormant.values().map(|a| a.bytes()).sum(),
        )
    }
    pub fn particles(&self) -> &[Particle] {
        &self.bed.debris.particles
    }
    /// Every side of the pickup's panels that water has wetted.
    pub fn wet(&self) -> &[crate::Wet] {
        self.bed.debris.wet()
    }
    /// The list of them itself, for a picture that outlives this moment.
    pub(crate) fn flying(&self) -> std::sync::Arc<Vec<Particle>> {
        self.bed.debris.particles.list()
    }
    /// Foam on the water and the fine air below it, whoever left it there with
    /// [`Ground::froth`](crate::Ground::froth).
    pub fn foam(&self) -> &oxel_hydro::sea::foam::Foam {
        &self.bed.foam
    }
    /// How tyres, boots and hulls shape the ground.
    pub fn marks(&self) -> &crate::Marks {
        &self.bed.marks
    }
    /// They do so from now on.
    pub fn set_marks(&mut self, marks: crate::Marks) {
        self.bed.marks = marks;
    }
    /// How spinning and rolling wheels throw stones, clods and dust.
    pub fn roost_params(&self) -> &crate::RoostParams {
        &self.bed.debris.roost
    }
    /// Apply wheel-throw parameters from now on.
    pub fn set_roost_params(&mut self, params: crate::RoostParams) {
        self.bed.debris.roost = params;
    }
    /// How underwater silt clouds and bubble plumes mix into the pool.
    pub fn murk_params(&self) -> &crate::MurkParams {
        &self.bed.murk.params
    }
    /// Apply underwater murk parameters from now on.
    pub fn set_murk_params(&mut self, params: crate::MurkParams) {
        self.bed.murk.params = params;
    }
    /// Stability thresholds for cohesive banks, ridges and isolated peaks.
    pub fn bank_params(&self) -> crate::BankParams {
        *self.tick.graph.look(&self.tick.dynamics).0.bank_params()
    }
    /// Apply cohesive bank stability parameters from now on.
    pub fn set_bank_params(&mut self, params: crate::BankParams) {
        self.tick
            .graph
            .edit(&self.tick.dynamics)
            .0
            .set_bank_params(params);
    }
    /// Rest-arrest thresholds for sliding soil films and rubble creeps.
    pub fn soil_flow_params(&self) -> crate::SoilFlowParams {
        *self
            .tick
            .graph
            .look(&self.tick.dynamics)
            .0
            .soil_flow_params()
    }
    /// Apply sliding soil rest-arrest parameters from now on.
    pub fn set_soil_flow_params(&mut self, params: crate::SoilFlowParams) {
        self.tick
            .graph
            .edit(&self.tick.dynamics)
            .0
            .set_soil_flow_params(params);
    }
    /// Underlying soil, pore, ploughing, fragmentation and snow law parameters.
    pub fn soil_params(&self) -> oxel_soil::SoilParams {
        self.bed.soil
    }
    /// Apply soil law parameters across contact, banks, debris, ploughing and jets from now on.
    pub fn set_soil_params(&mut self, params: oxel_soil::SoilParams) {
        self.bed.soil = params;
        self.bed.debris.soil = params;
        self.bed.map.soil = params;
        if let Some(w) = &mut self.bed.map.weather {
            w.soil = params;
        }
        self.tick
            .graph
            .edit(&self.tick.dynamics)
            .0
            .set_soil_params(params);
    }
    /// Combined soil, bank, flow, murk and wheel-throw parameters of this world.
    pub fn soil_tuning(&self) -> crate::SoilTuning {
        crate::SoilTuning {
            soil: self.soil_params(),
            bank: self.bank_params(),
            flow: self.soil_flow_params(),
            murk: *self.murk_params(),
            roost: *self.roost_params(),
        }
    }
    /// Apply all soil, bank, flow, murk and wheel-throw parameters from now on.
    pub fn set_soil_tuning(&mut self, tuning: crate::SoilTuning) {
        self.set_soil_params(tuning.soil);
        self.set_bank_params(tuning.bank);
        self.set_soil_flow_params(tuning.flow);
        self.set_murk_params(tuning.murk);
        self.set_roost_params(tuning.roost);
    }
    /// Waves that run on over the water when whoever made them has gone. Its
    /// [`wave`](Self::wave) lifts the water of a place over what the cells tell.
    pub fn swell(&self) -> &oxel_hydro::sea::swell::Swell {
        &self.bed.swell
    }
    /// Background fetch-limited wind waves shared between physics and rendering.
    pub fn wind_sea(&self) -> &oxel_hydro::sea::wind_sea::WindSea {
        &self.bed.wind_sea
    }
    /// The drifting wind field driving gusts on trees, dust, and wind waves.
    pub fn wind_flow(&self) -> oxel_sky::wind::Flow {
        self.bed.debris.flow
    }
    pub(crate) fn sync_wind_sea(&mut self) {
        let focus = self.focus.unwrap_or(self.centre);
        let g = self
            .graph()
            .look(&self.tick.ports.gravity)
            .down(focus, self.graph().now());
        self.bed.sync_wind_sea(focus, g);
    }
    /// Physical wheel frame. Row zero begins at the bottom, increasing
    /// around +X toward -Z. Columns run from -X to +X. Bins are centred.
    /// Use the wheel pose once, with no second spin or left-side mirror.
    pub fn tread(&self, wheel: usize) -> &rig::Tread {
        self.truck.tread(wheel)
    }
    /// The pickup and all its contacts, except in a world with only a test wheel.
    pub fn pickup(&self) -> Option<&Vehicle> {
        (self.has_pickup() && self.carriage().is_none()).then_some(&self.truck)
    }
    /// The engine of the pickup stands from now on, until somebody runs it.
    pub fn stop_engine(&mut self) {
        self.truck.power.stop();
    }
    /// Engine and gearbox of the reference pickup, for its dashboard.
    pub fn power(&self) -> &oxel_vehicle::rigid::Power {
        &self.truck.power
    }
    /// Engine, gearbox and tyres of the pickup after the last tick.
    pub fn vehicle_telemetry(&self) -> oxel_vehicle::rigid::Telemetry {
        self.truck.telemetry()
    }
    /// Rigid assembly including suspension, wheels and current wheel loads.
    /// World linear momentum (N s) and angular momentum (N m s) about
    /// the instantaneous system centre of mass. No chart offset is applied.
    pub fn truck_momenta(&self) -> ([f64; 3], [f64; 3]) {
        self.truck.momenta()
    }
    pub fn diagnostics(&self) -> Diagnostics {
        self.bed.trace
    }
    /// Calls to [`Guest::drive`] in the latest tick, excluding wake checks.
    /// This counts work in [`Self::step_among`] and [`Self::step_with`], not
    /// other systems that meet the ground through the graph.
    pub fn guest_steps(&self) -> usize {
        self.tick.guest_steps
    }
    /// Fine tread, slip and scrape prints for display. Never simulated.
    pub fn imprints(&self) -> &crate::Imprints {
        #[cfg(feature = "store")]
        if let Some(picture) = &self.remote_prints {
            return picture;
        }
        &self.bed.map.imprints
    }
    /// Substitute a remote display without changing local contacts, the
    /// terrain solver or the ground saved with this domain.
    #[cfg(feature = "store")]
    pub fn show_prints(&mut self, prints: Option<std::sync::Arc<crate::Imprints>>) {
        self.remote_prints = prints;
    }
    /// A live guest can predict the short track back to the last reply.
    /// Observe the local contacts without recording them in this world.
    #[cfg(feature = "store")]
    pub fn observe_print_contacts(&mut self) {
        self.bed.map.imprints.observe();
    }
    #[cfg(feature = "store")]
    pub(crate) fn local_contact_ends(&self) -> impl Iterator<Item = crate::ContactEnd> + '_ {
        self.bed.map.imprints.local_ends()
    }
    /// Recording is on by default. Off, existing prints stay unchanged.
    pub fn set_imprints_enabled(&mut self, enabled: bool) {
        self.bed.map.imprints.set_enabled(enabled);
    }
    pub fn brush(&mut self, center: Location, b: Brush, dt: f64) {
        self.brush_with_air(center, b, dt);
    }
    /// Apply the stroke and report fines (kg) and their upward impulse (N s)
    /// for shots that actually fired during this interval.
    pub fn brush_with_air(&mut self, center: Location, b: Brush, dt: f64) -> [f64; 2] {
        self.bed.paint(center, b, dt)
    }
    pub fn release_column(
        &mut self,
        at: Location,
        radius_m: f64,
        height_m: f64,
        material: Material,
    ) {
        self.bed.release(at, radius_m, height_m, material);
    }
}

/// The ground and the pickup while they are in the graph. They come back even
/// from a panic, so that whoever catches it still has a world.
struct Visit<'a> {
    world: &'a mut Domain,
    serial: bool,
}
impl<'a> Visit<'a> {
    fn begin(world: &'a mut Domain, orders: Orders) -> Self {
        let Domain {
            tick, bed, truck, ..
        } = &mut *world;
        // From outside the pool of the engine the graph would start another.
        let serial = tick.graph.serial;
        tick.graph.serial |= !crate::workers::employed();
        **tick.graph.edit(&tick.orders) = orders;
        tick.swap(bed, truck);
        Self { world, serial }
    }
}
impl Drop for Visit<'_> {
    fn drop(&mut self) {
        let Domain {
            tick, bed, truck, ..
        } = &mut *self.world;
        tick.swap(bed, truck);
        tick.graph.edit(&tick.orders).dt = 0.;
        tick.graph.serial = self.serial;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::CELL;
    use crate::divide::Scenario;
    #[test]
    fn water_detail_changes_without_losing_the_pool() {
        let slope = |[x, _]: [f64; 2]| crate::Column {
            water_level: Some(if x < 0. { 0.5 } else { 0.2 }),
            ..Default::default()
        };
        let mut world = Domain::new_box(slope, [[-1., -1.], [1., 1.]]);
        let step = |world: &mut Domain| world.step_empty(1. / 60., Location::ZERO);
        let level = |world: &Domain| world.sample(Location::new(-0.5 * CELL, 0., 0.)).liquid;
        let total = world.inventory().water_equivalent_m3();
        let mut calls = 0;
        world.open_to_sea(move |flow, _| {
            // The boundary runs only in the two enabled ticks.
            assert_eq!(flow.waves, calls == 0);
            assert!((flow.now().seconds() - f64::from(calls + 1) / 60.).abs() < 1e-9);
            calls += 1;
            0.
        });
        for detail in [WaterDetail::Surf, WaterDetail::Shallow] {
            world.set_water(WaterSettings {
                detail: WaterDetail::Off,
                ..Default::default()
            });
            assert!(
                !world
                    .graph()
                    .systems()
                    .iter()
                    .any(|s| matches!(s.name.as_ref(), "water" | "surface"))
            );
            assert!(
                world
                    .bed
                    .map
                    .patches
                    .iter()
                    .all(|t| t.moored.capacity() == 0)
            );
            assert!(world.swell().is_empty() && world.foam().is_empty());
            let held = level(&world);
            for _ in 0..10 {
                step(&mut world);
                let d = world.diagnostics();
                assert_eq!((d.substeps, d.water_cells), (0, 0));
                assert_eq!(held, level(&world));
                assert_eq!(world.sample(Location::ZERO).flow, [0.; 2]);
                assert_eq!(d.dynamic_tiles, 0);
            }
            world.set_water(WaterSettings {
                detail,
                ..Default::default()
            });
            step(&mut world);
            assert!(world.diagnostics().water_cells > 0);
            assert_ne!(level(&world), held);
            assert!((total - world.inventory().water_equivalent_m3()).abs() < 1e-10);
        }
    }

    #[test]
    fn a_push_with_flow_off_cannot_scour_the_bed() {
        let bed = |_: [f64; 2]| crate::Column {
            height: -0.2,
            soil: [0., 0.4, 0., 0.],
            water_level: Some(0.),
            ..Default::default()
        };
        let mut world = Domain::new_box(bed, [[-1., -1.], [1., 1.]]);
        world.set_water(WaterSettings {
            detail: WaterDetail::Off,
            ..Default::default()
        });
        world.reset(bed);
        assert_eq!(world.water().detail, WaterDetail::Off);
        let map = &mut world.bed.map;
        let (k, i) = map.index([0, 0]).expect("inside the pool");
        let t = &mut map.patches[k];
        t.data[i].env.water.vx = 2.;
        t.stir_cell(map.serial, i);
        t.wake_water();
        let sand = t.data[i].env.soil[1];
        world.step_empty(1. / 60., Location::ZERO);
        let c = world.bed.map.full([0, 0]).env;
        assert_eq!(c.soil[1], sand);
        assert_eq!(c.water.vx, 0.);
        assert_eq!(world.diagnostics().water_cells, 0);
    }

    #[test]
    fn a_box_that_starts_over_keeps_its_walls() {
        let pool = || crate::Column {
            soil: [0., 0.4, 0., 0.],
            water_level: Some(0.1),
            ..Default::default()
        };
        for cells in [Cells::Touched, Cells::Halved(1)] {
            let mut w =
                Domain::new_box_of(cells, move |_: [f64; 2]| pool(), [[-1., -1.], [1., 1.]]);
            let held = [
                w.sample(Location::ZERO).water,
                w.bed.map.patches.len() as f64,
            ];
            w.reset(move |_: [f64; 2]| pool());
            for _ in 0..60 {
                w.step_empty(1. / 60., Location::ZERO);
            }
            assert_eq!(
                [
                    w.sample(Location::ZERO).water,
                    w.bed.map.patches.len() as f64
                ],
                held
            );
        }
    }
    #[test]
    fn a_guest_machine_leaves_a_rut_and_a_print_on_custom_ground() {
        let sand = |_: [f64; 2]| crate::Column {
            soil: [0., 0.6, 0., 0.],
            ..Default::default()
        };
        let mut world = Domain::new_empty(sand);
        let mineral = |w: &Domain| w.inventory().minerals_m3.iter().sum::<f64>();
        let before = mineral(&world);
        let load = 30_000.;
        for i in 0..120 {
            let at = Location::new(40., 0., i as f64 * 0.02);
            world.step_with(1. / 60., at, |ground, origin, dt| {
                let [x, _, z] = at.relative_to(origin);
                let bed = ground.sample(x, z);
                ground.apply(crate::Contact {
                    wheel: Some(17),
                    point: [x, bed.height, z],
                    normal: bed.normal,
                    forward: [0., 0., 1.],
                    impulse: [0., -load * dt, 0.],
                    normal_load: load,
                    pressure: load / 0.6,
                    length: 0.4,
                    width: 1.5,
                    hub_speed: 1.2,
                    dt,
                    ..Default::default()
                });
            });
        }
        let rut = -world.sample(Location::new(40., 0., 1.2)).height;
        assert!((0.004..0.25).contains(&rut), "rut of {rut} m");
        assert!(world.sample(Location::new(46., 0., 1.2)).height.abs() < 1e-9);
        // The wheel prints below itself, all along its way.
        let (mut low, mut high) = ([f64::MAX; 2], [f64::MIN; 2]);
        let mut texels = vec![crate::Texel::default(); 1 << 16];
        for tile in world.imprints().changed_since(0) {
            world.imprints().read(tile, &mut texels);
            for (i, _) in texels.iter().enumerate().filter(|(_, t)| t.mark() > 0.) {
                for (a, texel) in [i % 256, i / 256].into_iter().enumerate() {
                    let at = (tile[a] as f64 * 16. + texel as f64 / 16.) * CELL;
                    (low[a], high[a]) = (low[a].min(at), high[a].max(at));
                }
            }
        }
        let half = 0.75 + 0.035;
        assert!(
            (low[0] - 40. + half).abs() < 0.02 && (high[0] - 40. - half).abs() < 0.02,
            "marks from {low:?} to {high:?}"
        );
        assert!(
            low[1] < 0.2 && high[1] > 2.1,
            "marks from {low:?} to {high:?}"
        );
        assert!(
            (mineral(&world) - before).abs() < 1e-9,
            "mineral volume changed"
        );
        assert!(!world.has_pickup());
    }
    #[test]
    fn relocation_keeps_all_attached_coat_state() {
        let mut d = crate::divide::open(Scenario::ProvingGround, 42);
        d.body_wears(rig::CoatLoad::mass(12.));
        for i in 0..4 {
            d.wheel_wears(i, rig::CoatLoad::mass(0.38), 0.11);
        }
        let inv = d.inventory();
        d.rescue();
        assert_eq!(d.inventory(), inv);
        d.relocate(Location::at_cell(-(1 << 96), 1 << 85), 0.6);
        assert_eq!(d.inventory(), inv);
        assert_eq!(d.truck.body_coat.kg, 12.);
        for w in &d.truck.wheels {
            assert_eq!(w.coating_kg, 0.38);
            assert_eq!(w.coverage, 0.11);
        }
    }
}

#[cfg(test)]
mod tread_tests {
    use super::*;
    use crate::CELL;
    use crate::divide::Scenario;
    #[test]
    fn finite_contact_planes_follow_the_truck_chart() {
        let mut d = crate::divide::open(Scenario::Rollover, 42);
        for _ in 0..18 {
            d.step(
                1. / 60.,
                Controls {
                    brake: true,
                    ..Default::default()
                },
            );
        }
        let witness = d.truck.wheels[0].patches[0];
        assert!(witness.load > 0. && witness.compression > 0.);
        // A second, oblique contact must not be replaced by the mean plane.
        d.truck.wheels[0].patches[1] = rig::rigid::PatchPlane {
            point: [0.003, 0.107, -1.123],
            normal: [0.6, 0.8, 0.],
            forward: [0., 0., 1.],
            centre_offset: -0.023,
            compression: 0.009,
            load: 120.,
            width: 0.125,
            length: 0.075,
        };
        d.bed.origin = Location::at_cell(-(1 << 100) + 1, (1 << 112) - 3);
        d.truck.translate([67.41, 0., -46.3]);
        let old = d.pose().wheels[0].patches;
        let base = d.bed.origin;
        tick::rebase(&mut d.bed, &mut d.truck);
        assert_ne!(base.cell, d.bed.origin.cell);
        for (a, b) in old.into_iter().zip(d.pose().wheels[0].patches) {
            assert!(a.point.relative_to(b.point).iter().all(|u| u.abs() < 1e-12));
            assert_eq!(
                (
                    a.normal,
                    a.forward,
                    a.length,
                    a.width,
                    a.load,
                    a.centre_offset,
                    a.compression
                ),
                (
                    b.normal,
                    b.forward,
                    b.length,
                    b.width,
                    b.load,
                    b.centre_offset,
                    b.compression
                )
            );
        }
        assert_eq!(old[1].centre_offset, -0.023);
        d.relocate(Location::ZERO, 0.4);
        assert!(
            d.pose()
                .wheels
                .iter()
                .flat_map(|w| w.patches)
                .all(|p| p.load == 0.)
        );
    }
    #[test]
    fn recovery_keeps_the_loaded_coat_and_wheel_phase() {
        use oxel_systems::math::{X, compose, turn};
        let mut w = crate::divide::open(Scenario::ProvingGround, 42);
        for i in 0..4 {
            let kg = 0.005 * (1. + i as f64);
            let coat = rig::CoatLoad::mass(kg);
            w.wheel_wears(i, coat, 0.4);
            w.truck.wheels[i].spin = 1.17 * (1. + i as f64);
        }
        w.truck.sync_wheels();
        let coats: Vec<_> = w
            .truck
            .wheels
            .iter()
            .map(|x| (x.coat, x.coverage))
            .collect();
        let spins: Vec<_> = w.truck.wheels.iter().map(|x| x.spin).collect();
        let inventory = w.inventory();
        for at in [
            Some(Location::at_cell(-(1 << 94), 1 << 99)),
            None,
            Some(Location::ZERO),
        ] {
            if let Some(p) = at {
                w.relocate(p, 0.41)
            } else {
                w.rescue()
            }
            let after = w.inventory();
            assert_eq!(inventory.water_equivalent_m3(), after.water_equivalent_m3());
            assert_eq!(inventory.minerals_m3, after.minerals_m3);
            for i in 0..4 {
                assert_eq!(
                    (w.truck.wheels[i].coat, w.truck.wheels[i].coverage),
                    coats[i]
                );
                assert_eq!(w.pose().wheels[i].spin, spins[i]);
                assert_eq!(
                    w.pose().wheels[i].orientation,
                    compose(w.truck.orientation, turn(X, spins[i]))
                );
            }
        }
    }
    /// A stone that is dragged over the bed and pushes the water beside it.
    struct Stone(Location, f64, [f64; 3]);
    impl Guest for Stone {
        fn at(&self) -> Location {
            self.0
        }
        fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
            let [x, _, z] = self.0.relative_to(origin);
            let bed = ground.sample(x, z);
            assert!(
                (bed.height - self.0.local[1]).abs() < 0.2,
                "{bed:?} is not where the stone lies"
            );
            if self.1 == 0. {
                return;
            }
            ground.apply(crate::Contact {
                wheel: Some(4),
                point: [x, bed.height, z],
                normal: bed.normal,
                forward: [0., 0., 1.],
                impulse: [0., -1e4 * dt, 0.],
                normal_load: 1e4,
                pressure: 1.1e5,
                length: 0.3,
                width: 0.3,
                hub_speed: 1.,
                dt,
                ..Default::default()
            });
            let got = ground.stir([x + 2., 0., z], [0., 0., self.1 * dt]);
            for k in 0..3 {
                self.2[k] += got[k];
            }
        }
    }
    #[test]
    fn settled_tiles_take_no_steps() {
        let mut world = Domain::new_empty(|_: [f64; 2]| crate::Column {
            water_level: Some(0.2),
            ..Default::default()
        });
        for _ in 0..60 {
            world.step_empty(1. / 60., Location::ZERO);
        }
        for dt in [1. / 240., 1. / 60., 1. / 15.] {
            world.step_empty(dt, Location::ZERO);
            let d = world.diagnostics();
            assert_eq!(world.guest_steps(), 0);
            assert_eq!(
                [d.soil_steps, d.snow_steps, d.substeps, d.water_cells],
                [0; 4]
            );
        }
    }
    #[test]
    fn distant_pickup_yields_the_ground_to_the_player_until_they_return() {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| crate::Column::default());
        let truck = world.pose().position;
        let player = truck.translated([100., 0., 0.]);
        let dt = 1. / 60.;
        let controls = Controls {
            brake: true,
            ..Default::default()
        };
        for _ in 0..3 {
            world.step_among_at(Detail::Far, dt, controls, Some(player), &mut []);
        }
        assert_eq!(world.truck.detail(), Detail::Far);
        assert_eq!(world.active_pitch(player), Some(CELL));
        assert_eq!(world.active_pitch(truck), None);
        // The lab refreshes its observer cache between ticks.
        world.follow();
        assert_eq!(world.active_pitch(truck), None);
        world.step_among(dt, controls, Some(truck), &mut []);
        assert_eq!(world.truck.detail(), Detail::Full);
        assert_eq!(world.active_pitch(truck), Some(CELL));
    }
    #[test]
    fn distant_sleeping_pickup_stays_unloaded_when_the_camera_moves() {
        let mut world = Domain::new_with_pickup(|_: [f64; 2]| crate::Column::default());
        let truck = world.pose().position;
        let controls = Controls {
            brake: true,
            ..Default::default()
        };
        let dt = 1. / 60.;
        for _ in 0..120 {
            world.step(dt, controls);
            if world.bed.trace.pickup_asleep {
                break;
            }
        }
        assert!(world.bed.trace.pickup_asleep);
        let player = truck.translated([100., 0., 0.]);
        world.step_among_at(Detail::Far, dt, controls, Some(player), &mut []);
        assert_eq!(world.truck.detail(), Detail::Full);
        assert!(world.bed.trace.pickup_asleep);
        world.set_observer(truck);
        assert_eq!(world.active_pitch(truck), None);
        assert!(!crate::parked::untouched(
            &world.bed,
            &world.truck,
            1.,
            u64::MAX
        ));
        world.follow();
        assert_eq!(world.active_pitch(truck), None);
        world.step_among(dt, controls, Some(truck), &mut []);
        assert!(world.bed.trace.pickup_asleep);
        assert_eq!(world.active_pitch(truck), Some(CELL));
    }

    #[test]
    fn guests_keep_only_the_ground_they_stand_on() {
        use std::sync::{
            Arc,
            atomic::{AtomicUsize, Ordering},
        };
        let reads = Arc::new(AtomicUsize::new(0));
        let count = reads.clone();
        let mut world = Domain::new_empty(move |_: [f64; 2]| {
            count.fetch_add(1, Ordering::Relaxed);
            crate::Column::default()
        });
        let mut a = Stone(Location::at_cell(-512, 512), 0., [0.; 3]);
        let mut b = Stone(Location::at_cell(512, 512), 0., [0.; 3]);
        let dt = 1. / 60.;
        world.step_among(dt, Controls::default(), None, &mut [&mut a, &mut b]);
        world.bed.map.site.forget();
        reads.store(0, Ordering::Relaxed);
        world.step_among(dt, Controls::default(), None, &mut [&mut a, &mut b]);
        assert_eq!(reads.load(Ordering::Relaxed), 0, "rebuilt distant ground");
        assert_eq!(world.active_pitch(a.0), Some(CELL));
        assert_eq!(world.active_pitch(b.0), Some(CELL));
        let old = a.0;
        a.0 = Location::at_cell(1024, 512);
        world.step_among(dt, Controls::default(), None, &mut [&mut a]);
        assert_eq!(world.active_pitch(old), None);
        assert_eq!(world.active_pitch(b.0), None);
        assert_eq!(world.active_pitch(a.0), Some(CELL));
        world.step_empty(dt, Location::ZERO);
        assert_eq!(world.active_pitch(a.0), None);
    }
    #[test]
    fn a_guest_beside_the_pickup_changes_nothing_about_it() {
        // Water east of 30 m, 0.4 m deep.
        let ground = |[x, _]: [f64; 2]| crate::Column {
            height: if x > 30. { -0.4 } else { 0. },
            soil: [0., 0.3, 0., 0.],
            water_level: Some(0.),
            ..Default::default()
        };
        let drive = |push: Option<f64>| {
            let mut w = Domain::new_with_pickup(ground);
            let start = w.pose().position;
            let mut stone = push.map(|push| {
                let mut at = Location::new(60., 0., start.relative_to(Location::ZERO)[2]);
                at.local[1] = w.sample(at).height;
                Stone(at, push, [0.; 3])
            });
            for _ in 0..90 {
                let controls = Controls {
                    throttle: 0.5,
                    ..Default::default()
                };
                match &mut stone {
                    None => w.step(1. / 60., controls),
                    Some(s) => {
                        let at = s.0;
                        w.step_among(1. / 60., controls, Some(at), &mut [s]);
                    }
                }
            }
            (w, stone)
        };
        let (alone, _) = drive(None);
        let (idle, _) = drive(Some(0.));
        assert_eq!(alone.pose().position, idle.pose().position);
        assert_eq!(alone.pose().orientation, idle.pose().orientation);
        let (both, stone) = drive(Some(30.));
        let stone = stone.unwrap();
        // All ground of a world shares its time steps, so the ridges beside the
        // tyres slide in other steps while the stone presses on the ground too.
        let apart = both.pose().position.relative_to(alone.pose().position);
        assert!(apart.iter().all(|v| v.abs() < 5e-3), "{apart:?}");
        // It pressed on ground that runs in full, and the water took its push.
        assert_eq!(both.active_pitch(stone.0), Some(CELL));
        assert!(both.sample(stone.0).height < alone.sample(stone.0).height - 1e-3);
        assert!(
            (stone.2[2] - 45.).abs() < 1e-9,
            "the water took {:?}",
            stone.2
        );
    }
    #[test]
    fn gusts_travel_with_the_air_of_every_wind_so_far() {
        let mut w = Domain::new_empty(|_: [f64; 2]| crate::Column::default());
        let swing = |w: &Domain, at| {
            let [x, _, z] = w.wind_at(at, 2.);
            (x, z)
        };
        let mut at = Location::at_cell(1 << 90, -(1 << 70));
        let calm = crate::Wind {
            speed: 4.,
            towards: 0.,
            roughness: 0.01,
        };
        w.set_wind(calm);
        let before = swing(&w, at);
        for (speed, towards) in [(8., 0.5 * std::f64::consts::PI), (3., 0.)] {
            w.set_wind(crate::Wind {
                speed,
                towards,
                ..calm
            });
            for _ in 0..30 {
                w.step_empty(1. / 60., Location::ZERO);
            }
            at = at.translated([towards.sin() * speed * 0.5, 0., towards.cos() * speed * 0.5]);
        }
        w.set_wind(calm);
        let after = swing(&w, at);
        assert!(
            (after.0 - before.0).hypot(after.1 - before.1) < 1e-6,
            "{before:?} became {after:?}"
        );
        w.reset(crate::divide::Divide::new(Scenario::ProvingGround, 42));
        assert_eq!(w.wind(), calm);
    }

    #[test]
    fn soil_tuning_layers_resolve_affect_world_and_survive_reset() {
        use oxel_systems::ground::Ground;
        use oxel_systems::params::{
            Configuration, Layer as ConfigLayer, Order, Scope, Tuned, Value,
        };
        let ground = |_: [f64; 2]| crate::Column {
            soil: [0., 0.8, 0., 0.],
            compaction: 0.6,
            ..Default::default()
        };
        let mut w = Domain::new_box(ground, [[-1., -1.], [1., 1.]]);
        let before = w.bed.strength(0., 0., 80e3, 0.27).unwrap();

        let mut cfg = Configuration::default();
        let beach = Scope {
            world: "island",
            scene: "beach",
        };
        let dune = Scope {
            world: "island",
            scene: "dune",
        };
        cfg.edit(
            beach,
            ConfigLayer::Game,
            &Order::Set(
                "laws/bearing/packed sand bearing".into(),
                Value::Number(10.0),
            ),
        );
        cfg.edit(
            beach,
            ConfigLayer::World,
            &Order::Set("banks/gentle slope cutoff".into(), Value::Number(0.32)),
        );
        cfg.edit(
            beach,
            ConfigLayer::Scene,
            &Order::Set(
                "laws/sand shear/sand shear length ratio".into(),
                Value::Number(0.96),
            ),
        );

        let mut tuned = Tuned::new(w.soil_tuning());
        assert_eq!(Order::Load(cfg.resolved(beach)).obey(&mut tuned), []);
        w.set_soil_tuning(*tuned);
        let after = w.bed.strength(0., 0., 80e3, 0.27).unwrap();
        assert!(
            after.sinkage < 0.8 * before.sinkage,
            "Game layer bearing override must reach Domain::bed.strength: before={}, after={}",
            before.sinkage,
            after.sinkage
        );
        let before_ratio = before.shear_length / before.sinkage;
        let after_ratio = after.shear_length / after.sinkage;
        assert!(
            after_ratio > 1.8 * before_ratio,
            "Scene layer sand shear override must reach Domain::bed.strength: before={before_ratio}, after={after_ratio}"
        );
        assert!((w.bank_params().gentle - 0.32).abs() < 1e-12);

        // Other scene in same world inherits Game + World but not beach's Scene override.
        let mut dune_tuned = Tuned::new(SoilTuning::default());
        assert_eq!(Order::Load(cfg.resolved(dune)).obey(&mut dune_tuned), []);
        assert_eq!(dune_tuned.soil.bearing.sand, 10.0);
        assert!((dune_tuned.bank.gentle - 0.32).abs() < 1e-12);
        assert_eq!(
            dune_tuned.soil.sand_shear.gives,
            oxel_soil::SandShearParams::default().gives
        );

        // Reset preserves tuned SoilTuning across a fresh ground.
        let expected = w.soil_tuning();
        w.reset(ground);
        assert_eq!(w.soil_tuning(), expected);
    }

    #[test]
    fn soil_tuning_reaches_infiltration_snow_ageing_and_snow_slides() {
        // 1. PoreParams::sand_suction_m changes wetting-front infiltration in Dynamics::sources.
        let measure_infiltration = |sand_suction_m: f64| {
            let ground = |_: [f64; 2]| crate::Column {
                height: 0.5,
                soil: [0., 0.5, 0., 0.],
                moisture: 0.05,
                water_level: None,
                ..Default::default()
            };
            let mut w = Domain::new_empty(ground);
            let mut soil = w.soil_params();
            soil.pores.sand_suction_m = sand_suction_m;
            w.set_soil_params(soil);
            let (k, i) = w.bed.map.index(Location::ZERO.cell).expect("origin cell");
            w.bed.map.patches[k].data[i].env.water.depth = 0.05;
            w.bed.map.patches[k].wet = true;
            w.bed.map.patches[k].awake = 1.;
            w.bed.map.patches[k].altered = true;
            w.step_empty(1. / 60., Location::ZERO);
            w.bed.map.patches[k].data[i].env.pore_water
        };
        let low_suction = measure_infiltration(0.01);
        let high_suction = measure_infiltration(0.25);
        assert!(
            high_suction > low_suction + 1e-6,
            "PoreParams::sand_suction_m did not affect infiltration: low={low_suction:.6}, high={high_suction:.6}"
        );

        // 2. SnowAgeParams::settles_pa_s changes aged snow depth observed via Domain::snow_at.
        let measure_aged_depth = |settles_pa_s: f64| {
            let ground = |_: [f64; 2]| crate::Column {
                height: 0.5,
                soil: [0., 0.5, 0., 0.],
                snow_depth: 0.4,
                snow_density: 120.,
                ..Default::default()
            };
            let mut w = Domain::new_empty(ground);
            let mut soil = w.soil_params();
            soil.snow_age.settles_pa_s = settles_pa_s;
            w.set_soil_params(soil);
            w.bed.map.now = 86_400.;
            w.snow_at(Location::ZERO).depth
        };
        let soft_snow = measure_aged_depth(0.1e6);
        let stiff_snow = measure_aged_depth(10e6);
        assert!(
            stiff_snow > soft_snow + 1e-3,
            "SnowAgeParams::settles_pa_s did not affect snow ageing: soft={soft_snow:.5}, stiff={stiff_snow:.5}"
        );

        // 3. SnowBondParams::wet changes wet snow sliding flux in Dynamics::slide_snow.
        let measure_snow_slide = |wet_decay: f64| {
            let ground = |[x, _]: [f64; 2]| crate::Column {
                height: 0.5,
                soil: [0., 0.5, 0., 0.],
                snow_depth: if x < 0. { 0.6 } else { 0. },
                snow_density: 300.,
                snow_bond: 0.85,
                snow_water: 0.06,
                ..Default::default()
            };
            let mut w = Domain::new_empty(ground);
            let mut soil = w.soil_params();
            soil.snow_bonds.wet = wet_decay;
            w.set_soil_params(soil);
            for t in &mut w.bed.map.patches {
                for i in 0..t.data.len() {
                    if t.data[i].env.snow_swe > 0. {
                        t.data[i].env.snow_bond = 0.85;
                        t.data[i].env.snow_liquid = 0.06 * t.data[i].env.snow_depth;
                        t.data[i].env.snow_temp_c = 0.;
                        t.disturb_snow(i);
                    }
                }
            }
            for _ in 0..20 {
                w.step_empty(1. / 60., Location::ZERO);
            }
            w.snow_at(Location::new(0.07, 0., 0.)).swe
        };
        let strong_wet = measure_snow_slide(0.05);
        let weak_wet = measure_snow_slide(0.95);
        assert!(
            weak_wet > strong_wet + 1e-4,
            "SnowBondParams::wet did not affect snow sliding: strong={strong_wet:.6}, weak={weak_wet:.6}"
        );
    }
}
