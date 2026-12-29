//! Native surface, rigid-body and observer contract. SI units, right-handed,
//! Y up, +Z truck nose. Orientations are local-to-world [x,y,z,w].
use oxel_hydro::Seam;
pub use oxel_systems::Location;
use std::{
    ops::Range,
    sync::{Arc, atomic::AtomicBool},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[repr(u32)]
#[derive(serde::Serialize, serde::Deserialize)]
pub enum Material {
    Asphalt,
    Gravel,
    Sand,
    #[default]
    Dirt,
    Mud,
    Snow,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum Tool {
    #[default]
    Drive,
    Excavate,
    PourSoil,
    PourWater,
    Blast,
    Grade,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum TyreKind {
    Highway,
    #[default]
    AllTerrain,
    OffRoad,
    Mud,
    Chains,
}

#[derive(Clone, Copy, Debug)]
pub struct Controls {
    pub throttle: f64,
    pub steer: f64,
    pub brake: bool,
    /// Holds the rear axle alone.
    pub handbrake: bool,
    /// Nobody runs the engine.
    pub engine_off: bool,
    /// The pedals are keys, which know only the floor.
    pub keys: bool,
    pub help: oxel_vehicle::DrivingHelp,
    pub four_wheel_drive: bool,
    pub diff_lock: bool,
    pub low_gear: bool,
    pub tyre: TyreKind,
}
impl Default for Controls {
    fn default() -> Self {
        Self {
            throttle: 0.,
            steer: 0.,
            brake: false,
            handbrake: false,
            engine_off: false,
            keys: false,
            help: oxel_vehicle::DrivingHelp::Full,
            four_wheel_drive: true,
            diff_lock: false,
            low_gear: false,
            tyre: TyreKind::AllTerrain,
        }
    }
}
#[derive(Clone, Copy, Debug)]
pub struct Brush {
    pub tool: Tool,
    pub material: Material,
    pub radius: f64,
    pub strength: f64,
    pub moisture: f64,
}
impl Default for Brush {
    fn default() -> Self {
        Self {
            tool: Tool::Drive,
            material: Material::Sand,
            radius: 0.9,
            strength: 1.,
            moisture: 0.2,
        }
    }
}

/// Physical contact plane at the last mechanical impulse. Empty when load
/// and compression are zero. Forward and normal are world unit vectors, and the
/// across direction is normal × forward, including with steering and roll.
#[derive(Clone, Copy, Debug, Default)]
pub struct PatchPlane {
    /// Unshifted compressed surface witness in the absolute world chart.
    pub point: Location,
    pub normal: [f64; 3],
    pub forward: [f64; 3],
    /// Full footprint (m) about point + centre_offset * forward.
    pub length: f64,
    pub width: f64,
    pub centre_offset: f64,
    /// Radial indentation (m) and normal force (N) on this patch only.
    pub compression: f64,
    pub load: f64,
}

#[derive(Clone, Copy, Debug, Default)]
pub struct WheelPose {
    /// Simultaneous contacts ordered by descending load.
    pub patches: [PatchPlane; 2],
    pub tractive_force: f64,
    pub lateral_force: f64,
    pub torque: f64,
    pub sinkage: f64,
    pub velocity: [f64; 3],
    pub position: Location,
    pub orientation: [f64; 4],
    pub omega: f64,
    pub load: f64,
    pub slip: f64,
    pub grounded: bool,
    /// Unloaded radius in metres. Zero marks a vacant wheel slot.
    pub radius: f64,
    pub width: f64,
    /// Radial deflection in metres. Coating is area coverage in [0,1].
    pub compression: f64,
    pub coating: f64,
    pub point: Location,
    pub normal: [f64; 3],
    pub travel: f64,
    pub pressure: f64,
    pub material: Material,
    pub steering: f64,
    pub spin: f64,
}
#[derive(Clone, Copy, Debug, Default)]
pub struct TruckPose {
    pub position: Location,
    pub orientation: [f64; 4],
    pub velocity: [f64; 3],
    pub angular_velocity: [f64; 3],
    pub wheels: [WheelPose; 4],
}
/// What surrounds a parcel.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub enum Medium {
    #[default]
    Air,
    /// Then `water` stands for bubbles of air, as a swarm or as a `haze` too fine
    /// to tell apart, and everything else for a cloud of silt. `suspension` is the
    /// share of the volume in its middle. `over` are the metres of water over it. A
    /// cloud of air that has partly come up has its place in the middle of the rest,
    /// `dips` metres below that of the whole.
    Water { over: f32, dips: f32 },
}

/// A parcel of thrown matter. It is one of three things:
///
/// - **A piece or a crowd of pieces** of stone, soil or snow, with
///   `solid_radius > 0`. `solid_count` may be below 1: a parcel that weighs a
///   tenth of a stone stands for one stone in ten parcels. Draw
///   `(solid_count + dice).floor()` pieces, with a `dice` from 0 to 1 that
///   comes from `id`, so that a parcel shows the same number in every frame.
///   They cover `solid_count * PI * solid_radius²` square metres.
/// - **Drops of water**, with `water` and without `haze`. The parcel holds
///   `(2 * radius / drop_diameter)³` of them. Draw that number by chance too.
/// - **A haze** of dust, mist or powder snow too fine to tell apart, with
///   `haze`. `water` marks mist, `material` marks snow, all else is dust.
///
/// Drops and haze hold `V = 4/3 * PI * radius³` cubic metres of matter, and
/// their bodies cover `A = 1.5 * V / drop_diameter`, which is
/// `2 * PI * radius³ / drop_diameter` square metres. Light that only bends
/// around a body counts as light that passed. So a haze takes
/// `A / ((2 * PI)^1.5 * scatter³)` of the light per metre in its middle, and
/// `A / (2 * PI * scatter²) * exp(-0.5 * (r / scatter)²)` is the optical depth
/// of a ray that passes the middle at a distance `r`.
///
/// `position` is where the parcel is at the end of the latest tick. A frame
/// drawn `s` seconds before that shows it at `position - pace * s`, with the
/// drift `drift - breeze * s` and the scatter `scatter - widens * s`.
#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Particle {
    pub within: Medium,
    /// Radius of one piece in metres and how many of them the parcel stands
    /// for, which may be less than one. Zero for drops and haze.
    pub solid_radius: f32,
    pub solid_count: f32,
    /// Shares of gravel, sand, dirt and mud in the area that the parcel
    /// covers. Zero for water and snow.
    pub mineral_area: [f32; 4],
    /// World angular velocity (rad/s), including free spin of a clast.
    pub angular_velocity: [f64; 3],
    /// Sauter mean diameter in metres of the drops of water, the specks of dust
    /// or the grains of snow: the one with their ratio of volume to area. Zero
    /// for pieces.
    pub drop_diameter: f32,
    /// Sand, silt and clay in the water, as shares of its volume.
    pub suspension: [f32; 3],
    /// Bubbles in it, as a share of its volume.
    pub air: f32,
    /// How well thrown water still hangs together: 2 for a whole sheet, 1 once
    /// holes have left nothing but threads of it, 0 for drops. A sheet spans
    /// `strip` and `arc`, and `drop_diameter` is that of the drops it is about
    /// to become. `parts` is how fast that number fell over the latest tick, 1/s.
    pub joined: f32,
    pub parts: f32,
    /// Its place in the sheet or the splash it belongs to.
    pub seam: Seam,
    /// Stays the same from launch to landing.
    pub id: u32,
    /// Seconds since launch.
    pub age_s: f32,
    /// The box a crowd fills evenly, as three edges in world metres through
    /// `position`: across the tread, along the time it took to leave and along
    /// its range of launch speeds. Zero for a single piece and for haze.
    pub strip: [f32; 3],
    pub arc: [f32; 3],
    pub fan: [f32; 3],
    /// One standard deviation in metres of the random spread around that box,
    /// and of the round Gaussian cloud that a haze is.
    pub scatter: f32,
    /// Of a haze: how far the wind has carried the air it rides on, in metres.
    /// A pattern sampled at `place - drift` stays with the air. It leaves out
    /// whole laps of 2304 m, so patterns must repeat over 2304 m or a whole
    /// fraction of that.
    /// Of pieces and drops: how far drag has held the parcel back since launch
    /// or since it last struck the truck, at most as far as it flew through the
    /// air. Smaller bodies in it are held back more and larger ones less.
    pub drift: [f32; 3],
    /// Growth of `drift` and of `scatter` over the latest tick in m/s. Zero for
    /// all but haze.
    pub breeze: [f32; 3],
    pub widens: f32,
    /// Matter too fine to tell apart, as a cloud around `position`.
    pub haze: bool,
    pub position: Location,
    pub velocity: [f64; 3],
    /// Mean velocity over the latest tick. The parcel came to `position`
    /// along it, whatever drag, a blow or a landing did to `velocity`.
    pub pace: [f32; 3],
    /// Pose of a single piece.
    pub orientation: [f64; 4],
    /// Radius in metres of a ball with the volume of the whole parcel: water,
    /// ice or solid mineral in drops and haze, loose soil in pieces.
    pub radius: f32,
    pub material: Material,
    pub water: bool,
    /// Of pieces of soil, from 0 to 1.
    pub moisture: f32,
}

/// What has gone into the air since the start. None of it depends on how often a
/// second the world steps, which a rig compares.
#[derive(Clone, Copy, Debug, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Aloft {
    /// Soil and snow that slipping lugs flung, kg.
    pub flung_kg: [f64; 2],
    /// Soil and snow that hang in the air as dust and as powder, kg.
    pub hazed_kg: [f64; 2],
    /// Pieces, each a stone, a clod, a lump or a population of crumbs.
    pub pieces: u64,
    /// Clouds of dust, powder and mist, after those that began as one.
    pub puffs: u64,
}

/// Work done away from the hydraulic graph in the last simulation step.
#[derive(Clone, Copy, Debug, Default, serde::Serialize)]
pub struct GroundSampling {
    /// Snow packs whose water cannot yet run off.
    pub held: usize,
    /// Distinct rows serviced this step.
    pub sampled: usize,
    /// Longest elapsed interval covered by one of those rows, seconds.
    pub elapsed_s: f64,
    /// At capacity further packs keep their ordinary solver faces.
    pub full: bool,
}

#[derive(Clone, Copy, Debug, Default, serde::Serialize, serde::Deserialize)]
pub struct Diagnostics {
    /// The reference pickup is resting and needs no solver slot.
    pub pickup_asleep: bool,
    /// Cumulative solid impacts on the vehicle, including the subset on
    /// wheels. Signed total vehicle recoil, sprung-body recoil, and momentum
    /// transferred to air (N s).
    pub solid_hits: u64,
    pub wheel_hits: u64,
    pub solid_impulse_ns: [f64; 3],
    #[serde(skip)]
    pub body_solid_impulse_ns: [f64; 3],
    pub solid_air_ns: [f64; 3],
    /// Accumulated incident spray impacts and recoil on the hull (N s).
    pub spray_hits: u64,
    pub spray_impulse_ns: [f64; 3],
    /// Latest tick only. Horizontal pressure of the excluded water volume
    /// on the rig (N s) and angular impulse about the sprung centre (N m s).
    pub pressure_impulse_ns: [f64; 3],
    pub pressure_couple_nms: [f64; 3],
    /// Cumulative XZ ground impulse split between fixed support and
    /// mobile mineral grains. Includes projected normal forces.
    pub substrate_ns: [f64; 2],
    pub mobile_ns: [f64; 2],
    /// Cumulative contact impulse on the whole solid bed in world XYZ.
    pub ground_impulse_ns: [f64; 3],
    /// Portion of the solid impulse parallel to the local surface normal.
    pub ground_normal_ns: [f64; 3],
    /// Net momentum transferred by wheel mass exchange, positive on the
    /// receiving terrain or airborne particles. Separate from contact.
    pub cargo_impulse_ns: [f64; 3],
    /// Cumulative signed immersion reactions on the truck, including
    /// buoyancy, entry, shear and the reconciled hydraulic pressure.
    pub immersion_impulse_ns: [f64; 3],
    /// Net external edits in m³. Minerals are loose equivalents G/S/D/M.
    /// Water includes frozen SWE. Rock counts physical bed changes.
    pub edit_water_m3: f64,
    pub edit_minerals_m3: [f64; 4],
    pub edit_rock_m3: f64,
    /// Cumulative loose volume in m³ of soil that slipping lugs dug out and
    /// threw behind the wheels.
    pub dug_m3: f64,
    pub aloft: Aloft,
    /// Part of ground_impulse_ns that left the bed again with thrown soil
    /// and snow (N s).
    pub thrown_ns: [f64; 3],
    pub soil_steps: usize,
    /// Steps of all slides so far that something ran too fast for. More than none
    /// is a mistake: the ground did something that no ground does.
    pub cut_steps: usize,
    /// Last tick's snow substeps and cumulative internal geometric volume.
    pub snow_steps: usize,
    pub moved_snow_m3: f64,
    pub moved_soil_m3: f64,
    pub clipped_ns: f64,
    /// External water received from local precipitation and springs, m³.
    pub weather_m3: f64,
    pub tide_m3: f64,
    pub entry_ns: f64,
    pub drag_ns: f64,
    pub displaced_m3: f64,
    pub time: f64,
    pub speed: f64,
    pub crossings: u64,
    pub active_tiles: usize,
    pub active_cells: usize,
    pub particles: usize,
    pub water_m3: f64,
    pub snow_swe_m3: f64,
    pub sediment_m3: f64,
    pub dry_ns: f64,
    pub wet_ns: f64,
    pub offscreen_tiles: usize,
    pub dynamic_tiles: usize,
    pub substeps: usize,
    /// Cells whose water was solved in the latest tick, once for each step.
    pub water_cells: usize,
    pub tick: u64,
    pub tyre_work_j: f64,
    pub water_drag_ns: f64,
    pub dry_contacts: u64,
    pub immersed_contacts: u64,
    pub wet_contacts: u64,
    pub transferred_m3: f64,
    pub refreshed_cells: usize,
}

impl Diagnostics {
    /// Check physical telemetry before exporting or accumulating a replay.
    pub fn is_finite(&self) -> bool {
        [
            self.moved_soil_m3,
            self.clipped_ns,
            self.weather_m3,
            self.tide_m3,
            self.entry_ns,
            self.drag_ns,
            self.displaced_m3,
            self.time,
            self.speed,
            self.water_m3,
            self.snow_swe_m3,
            self.sediment_m3,
            self.dry_ns,
            self.wet_ns,
            self.tyre_work_j,
            self.water_drag_ns,
            self.transferred_m3,
            self.edit_water_m3,
            self.edit_rock_m3,
        ]
        .into_iter()
        .chain([self.moved_snow_m3])
        .chain(self.edit_minerals_m3)
        .chain(self.ground_impulse_ns)
        .chain(self.ground_normal_ns)
        .chain(self.substrate_ns)
        .chain(self.mobile_ns)
        .chain(self.spray_impulse_ns)
        .chain(self.cargo_impulse_ns)
        .chain(self.thrown_ns)
        .chain(self.solid_impulse_ns)
        .chain(self.body_solid_impulse_ns)
        .chain(self.solid_air_ns)
        .chain(self.immersion_impulse_ns)
        .chain(self.pressure_impulse_ns)
        .chain(self.pressure_couple_nms)
        .all(f64::is_finite)
    }
}

/// Ten vec4s with a Uint32 in the eighth, Uint32, Unorm16x2 and Float32x2. Along X and Z it stands relative to the corner of
/// its [`Piece`](crate::Piece), and along Y to the anchor of the mesh.
/// Water is the vertical head above the solid surface including snow.
/// A dry bank adjacent to water carries the nonpositive inundation margin.
/// Mineral lanes always follow Gravel, Sand, Dirt, Mud. All depths are metres.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default, PartialEq, bytemuck::Pod, bytemuck::Zeroable)]
pub struct Vertex {
    pub position: [f32; 3],
    pub water: f32,
    pub normal: [f32; 3],
    pub asphalt: f32,
    pub water_normal: [f32; 3],
    pub bedrock: f32,
    /// Projected mineral areas after local snow occlusion, summed before
    /// interpolation. Divide by the snow-free fraction only at the fragment.
    pub material: [f32; 4],
    /// Loose-equivalent depths. Overburden below is the packed mineral depth.
    pub soil: [f32; 4],
    /// Air, optical sand, silt, clay volume concentrations.
    pub sediment: [f32; 4],
    pub transport: [f32; 3],
    pub overburden: f32,
    pub snow: f32,
    /// Shares under grass, dry grass, moss, litter and crowns, 6 bits each from the lowest.
    pub plants: u32,
    pub snow_swe: f32,
    pub moisture: f32,
    pub flow: [f32; 2],
    pub compaction: f32,
    pub rut: f32,
    /// Body-fixed bed hardness and exposed joint fraction, each in 0..=1.
    pub substrate: [f32; 2],
    pub snow_transport: [f32; 2],
    /// Signed X11 Y10 Z11, low to high, denominators 1023, 511, 1023.
    /// Preserve length during interpolation, including complete cancellation.
    pub label_normal: u32,
    /// Unorm16x2. Projected area with positive frozen SWE and the
    /// area-averaged apparent albedo response on that same support.
    pub coverage: [u16; 2],
    /// Liquid volume per horizontal area (m), excluding solid
    /// displacement and signed bank margins. Support for sediment.
    pub liquid: f32,
    /// As in [`TerrainSample`].
    pub weather: f32,
}
const _: () = assert!(size_of::<Vertex>() == 176);
const _: () = assert!(std::mem::offset_of!(Vertex, weather) == 172);
const _: () = assert!(std::mem::offset_of!(Vertex, plants) == 116);
const _: () = assert!(std::mem::offset_of!(Vertex, liquid) == 168);
const _: () = assert!(std::mem::offset_of!(Vertex, coverage) == 164);
const _: () = assert!(std::mem::offset_of!(Vertex, label_normal) == 160);
const _: () = assert!(std::mem::offset_of!(Vertex, substrate) == 144);

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct TerrainSample {
    pub height: f64,
    pub water: f64,
    pub normal: [f64; 3],
    pub asphalt: f64,
    /// Shares of the area under grass, dry grass, moss and litter, and under crowns of trees.
    pub turf: [f64; 4],
    pub crowns: f64,
    pub water_normal: [f64; 3],
    pub bedrock: f64,
    /// Normalized loose mineral composition at the physical sample.
    pub material: [f64; 4],
    pub soil: [f64; 4],
    /// Liquid volume per horizontal area (m), before displacement.
    pub liquid: f64,
    pub sediment: [f64; 4],
    pub transport: [f64; 3],
    pub overburden: f64,
    pub snow: f64,
    pub snow_density: f64,
    pub snow_swe: f64,
    pub moisture: f64,
    pub flow: [f64; 2],
    pub compaction: f64,
    /// Additional 0–15 cm cone index above the mineral plate baseline, Pa.
    pub firmness: f64,
    /// Effective mineral loading cycles at the contact patch.
    pub passes: f64,
    pub rut: f64,
    pub phase: [f64; 2],
    /// Normalized bed hardness and exposed joint fraction before deposition.
    pub substrate: [f64; 2],
    pub snow_transport: [f64; 2],
    pub label_normal: [f64; 3],
    /// Until when the ground here knows the weather, in seconds that the stations
    /// of its sky had counted by then ([`Lately`](crate::sky::Lately)). Below zero
    /// where none comes, because something stands over it.
    pub weather: f64,
}

/// The ground as a picture shows it: pieces of several levels around an observer. A piece
/// lies still, and its vertices change only when the ground does. How far it has turned
/// into the next level is not in them, see [`Self::post`].
#[derive(Default)]
pub struct Mesh {
    pub(crate) stop: Option<Arc<AtomicBool>>,
    pub(crate) owner: u64,
    pub(crate) untouched: Option<crate::Untouched>,
    pub(crate) cache: crate::mesh::Cache,
    pub(crate) fresh: Option<Box<crate::shown::Fresh>>,
    /// Of what this is a copy, see [`Self::apply`].
    pub(crate) follows: u64,
    /// The vertices of all pieces, [`POSTS`](crate::POSTS) for each. Some belong to none now.
    pub vertices: Vec<Vertex>,
    /// The pieces that show, the finest first.
    pub pieces: Vec<crate::Piece>,
    pub anchor: Location,
    pub revision: u64,
    /// Which vertices the latest call has written, in order. It is what one has to upload,
    /// unless the revision went up by more than one.
    pub changed: Vec<Range<usize>>,
}

impl Mesh {
    /// A grid for a view that can close while it is being read. Once set,
    /// leave the flag set. The grid then discards any unfinished picture.
    pub fn until(stop: Arc<AtomicBool>) -> Self {
        Self {
            stop: Some(stop),
            ..Self::default()
        }
    }
    /// The world the samples came from, 0 before the first.
    pub fn owner(&self) -> u64 {
        self.owner
    }
    /// The land of that world before anything happened to it, if there is more of it to
    /// see than the vertices show.
    pub fn untouched(&self) -> Option<&crate::Untouched> {
        self.untouched.as_ref()
    }
    /// How many places the latest picture read in the world: new ones, and those where
    /// something has changed. The next tick waits for them, so this tells what a
    /// picture costs on any machine.
    pub fn places_read(&self) -> usize {
        self.cache.places()
    }
    /// Invalidate all CPU samples while retaining monotone GPU buffer
    /// revisions. Domain changes trigger this automatically.
    pub fn invalidate(&mut self) {
        self.owner = 0;
        self.untouched = None;
        self.cache = Default::default();
        self.fresh = None;
        self.pieces.clear();
    }
}
