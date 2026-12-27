//! What the ground and the water of a place offer to whoever touches them.
//!
//! A boot, a hull and a wheel all meet the world through [`Ground`]: they read
//! how high and how firm it is, work out their own forces, and hand back every
//! load, so that ruts, spray and currents follow from it. Positions are metres
//! from the origin that comes with the ground, with y up. Impulses are N s for
//! the whole step.
use crate::{
    Body, Froth, GRAVITY, Push,
    math::{Vec3, Y},
    skin::Skin,
};

mod underside;
pub use underside::{Under, Underside};

/// Sliding friction of a smooth skin against a hard bed and against sand.
/// Each pair gives the coefficient dry and under a film of water. The bed
/// still sets the normal load and the resistance to ploughing.
#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Sliding {
    pub hard: [f64; 2],
    pub sand: [f64; 2],
    /// Thickness of water for full lubrication, m.
    pub film: f64,
}

pub trait Ground {
    fn sample(&self, x: f64, z: f64) -> Surface;
    /// How strongly the place pulls down, m/s², and at least a millimetre per second squared.
    /// It is the same all over the ground that you meet, and may be another in the next step.
    /// Whoever implements this trait outside a test says it, or passes on what the ground below
    /// says. Without that it is the Earth.
    fn gravity(&self) -> f64 {
        GRAVITY
    }
    /// The height of [`Self::sample`] alone, which costs less.
    fn height(&self, x: f64, z: f64) -> f64 {
        self.sample(x, z).height
    }
    /// Height in m that is left under a load with this mean pressure in Pa and this
    /// width in m. Cover that collapses at once, such as fresh snow, gives way before
    /// it can stand as a step in front of whatever comes. All other ground only moves
    /// through [`Self::apply`].
    fn loaded(&self, x: f64, z: f64, _pressure: f64, _width: f64) -> f64 {
        self.height(x, z)
    }
    /// How far the ground at a place lies below where it lay untouched, m.
    fn rut(&self, _x: f64, _z: f64) -> f64 {
        0.
    }
    /// What the ground bears under a load with this mean pressure in Pa and this
    /// width in m. None where it does not give way.
    fn strength(&self, _x: f64, _z: f64, _pressure: f64, _width: f64) -> Option<Strength> {
        None
    }
    /// Takes a load of this step.
    fn apply(&mut self, _contact: Contact) {}
    /// The same for a shape. `point` lies on its lower side as deep as it has sunk,
    /// so that the ground can show its outline, which is finer than what the load
    /// alone tells.
    fn apply_shape(&mut self, contact: Contact, _shape: &Underside) {
        self.apply(contact)
    }
    /// Let the soil and the snow push a body by its [`Skin`], and give way to it, for
    /// `dt` seconds. `bodies` has one entry for each part, and `due` what others
    /// give them in that time. The answer is a push on each part about its centre of
    /// mass. Call it once a tick under a number of your own that nobody else here
    /// has, so that the ground knows where you stand. Then rest costs nothing.
    fn press(
        &mut self,
        _who: u64,
        _skin: &Skin,
        bodies: &[Body],
        _due: &[Push],
        _dt: f64,
    ) -> Vec<Push> {
        bodies
            .iter()
            .map(|b| Push {
                axes: b.at.chart,
                six: [0.; 6],
            })
            .collect()
    }
    /// Like [`Self::press`], with friction for a smooth skin against each
    /// material it touches. Grounds without those materials use ordinary contact.
    fn slide(
        &mut self,
        who: u64,
        skin: &Skin,
        bodies: &[Body],
        due: &[Push],
        dt: f64,
        _sliding: Sliding,
    ) -> Vec<Push> {
        self.press(who, skin, bodies, due, dt)
    }
    /// The water pushes a rod that goes through it, and gives way to it.
    fn immerse(&mut self, _rod: Immersion) -> Reaction {
        Reaction::default()
    }
    /// Hands a horizontal impulse in N s to the water at a place and returns
    /// what it took: nothing on dry land, and less than all where the water is
    /// too shallow to run any faster. Give your body the opposite of that.
    fn stir(&mut self, _point: Vec3, _impulse: Vec3) -> Vec3 {
        [0.; 3]
    }
    /// Throws water of the pool as a sheet. Returns the momentum in N s that
    /// the water took along. Whoever threw it has paid for that already, so it
    /// is no longer left for [`Self::stir`].
    fn peel(&mut self, _jet: &Jet) -> Vec3 {
        [0.; 3]
    }
    /// Lets go of air under water, in m³, which rises to the surface from there. Its
    /// largest bubbles have this diameter in m, or 0 for a plume as breaking water
    /// makes it.
    fn breathe(&mut self, _point: Vec3, _velocity: Vec3, _air_m3: f64, _largest_m: f64) {}
    /// Leaves foam, fine air and eddies to the water of the place: evenly over a
    /// disc of this radius in m that went from one point to the other meanwhile. A
    /// radius of 0 means the one cell of the ground that the point lies in, for
    /// water that comes from cells of its own. All of it adds up without a limit,
    /// drifts with the current and lives on when whoever made it is gone.
    fn froth(&mut self, _from: Vec3, _to: Vec3, _radius: f64, _froth: Froth) {}
    /// How far waves that run over the water lift it at a place, and how they move it.
    /// The depth in [`Self::sample`] does not know of them.
    fn wave(&self, _x: f64, _z: f64) -> Wave {
        Wave::default()
    }
    /// Background fetch-limited wind waves at a place, separate from transient
    /// propagated [`Self::waves`] so boats feel them without double-counting their wake.
    fn wind_wave(&self, _x: f64, _z: f64) -> Wave {
        Wave::default()
    }
    /// Those waves, for whoever follows a piece of the water by himself. None where
    /// waves end with whoever makes them.
    fn waves(&mut self) -> Option<&mut dyn Waves> {
        None
    }
}

/// The ground at a place. Its height has the snow in it and not the water.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Surface {
    pub height: f64,
    /// Away from the ground.
    pub normal: Vec3,
    /// What most of it is: 0 asphalt, 1 gravel, 2 sand, 3 dirt, 4 mud, 5 snow.
    pub material: u32,
    pub moisture: f64,
    pub compaction: f64,
    /// Metres.
    pub soil_depth: f64,
    pub snow_depth: f64,
    /// kg/m³.
    pub snow_density: f64,
    pub water_depth: f64,
    /// Along x and z, m/s.
    pub water_velocity: [f64; 2],
}
impl Default for Surface {
    fn default() -> Self {
        Self {
            height: 0.,
            normal: Y,
            material: 0,
            moisture: 0.,
            compaction: 0.,
            soil_depth: 0.,
            snow_depth: 0.,
            snow_density: 150.,
            water_depth: 0.,
            water_velocity: [0.; 2],
        }
    }
}

/// How ground that gives way answers a load.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Strength {
    /// Most shear that it bears, Pa.
    pub shear_pa: f64,
    /// Metres of slip after which most of that has built up.
    pub shear_length: f64,
    /// How deep the load goes, m.
    pub sinkage: f64,
    /// What it takes to roll there, over the load.
    pub rolling: f64,
}

/// A load on the ground, as the one who gives it feels it.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Contact {
    /// A number for a wheel or a sole that goes on from step to step, so that its
    /// prints join. None for anything else.
    pub wheel: Option<usize>,
    /// Where the load acts, and the axes of its footprint.
    pub point: Vec3,
    pub normal: Vec3,
    pub forward: Vec3,
    /// On the ground, N s, and what is left to turn it about `point`, N m s.
    pub impulse: Vec3,
    pub moment: Vec3,
    /// N, and Pa over the footprint.
    pub normal_load: f64,
    pub pressure: f64,
    /// Of the footprint along `forward` and across it, m.
    pub length: f64,
    pub width: f64,
    /// Of what touches the ground over that ground, along `forward` and across it, m/s.
    pub slip_speed: f64,
    pub lateral_speed: f64,
    /// How fast the footprint itself moves on, m/s.
    pub hub_speed: f64,
    /// How deep it stands in the ground, m.
    pub sinkage: f64,
    /// Depth in m to which this load presses ground that nobody has been on. None
    /// leaves it to the strength of the ground.
    pub target_sinkage: Option<f64>,
    /// What rubbing takes, J.
    pub work: f64,
    /// Seconds that it lasts.
    pub dt: f64,
}

/// A rod in the water, which may roll like a wheel and have lugs like one. Several
/// of them stand for a body. Velocities are those of the body in the axes of the place.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Immersion {
    /// Which wheel it is, so that the water knows it again. None for anything else.
    pub wheel: Option<usize>,
    pub position: Vec3,
    pub velocity: Vec3,
    pub axle: Vec3,
    pub forward: Vec3,
    pub up: Vec3,
    pub angular_velocity: Vec3,
    /// Spin about the axle on top of that, rad/s.
    pub omega: f64,
    pub radius: f64,
    pub width: f64,
    pub lug_height: f64,
    /// Share of the tread between its lugs, and how much of that is filled.
    pub void_fraction: f64,
    pub coverage: f64,
    /// What clean lugs turn against the water, m² for each m² of tread.
    pub lug_front: f64,
    /// 1 for a wheel under an arch, where the water goes along with the body, 0 for one
    /// in the open.
    pub arch: f64,
    /// Drag coefficient of the whole body on its shadow in deep water, where the
    /// rod is one of several that stand for it. Without one the rod is alone.
    pub drag: Option<f64>,
    /// How much faster the body gets by an impulse there, m/s for each N s, or 0
    /// for one that is much heavier than the water around it.
    pub mobility: f64,
    /// Share of the water in its way that gets beneath it at speed. It has that much
    /// less to plough through.
    pub beneath: f64,
    /// Drag in N of the wedge of water that carries it.
    pub slide: f64,
    pub dt: f64,
}
/// An impulse on a body in N s, and one that turns it about the middle in N m s.
#[derive(Default, Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Reaction {
    pub impulse: Vec3,
    pub moment: Vec3,
}

/// Water that a hull peels off a pool in one step. Where a bottom comes down
/// faster than waves run away from it, a thin jet shoots out along the bottom
/// and leaves at the chine as one joined sheet, in metres and m/s.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Jet {
    /// Middle of the edge it leaves from, and that edge from end to end, m.
    pub at: Vec3,
    pub edge: Vec3,
    /// How fast the edge moves itself, m/s.
    pub edge_velocity: Vec3,
    /// Velocity of the water over the ground, and how much faster it is at the
    /// far end of the edge than at the near one, m/s.
    pub velocity: Vec3,
    pub change: Vec3,
    pub volume: f64,
    /// Thickness of the jet, m.
    pub thick: f64,
    /// Middle and full width of the strip of the pool that it comes from, as
    /// long as the edge.
    pub from: Vec3,
    pub across: Vec3,
    pub dt: f64,
    pub seed: u32,
    /// Jets from the same lip hang together, one step after the other and with
    /// those of the stations next to them. A step counts from its first one.
    pub lip: u32,
    pub station: u32,
    pub step: u32,
}

/// How waves move the water at a place.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Wave {
    /// Over the water that lies there without waves, m.
    pub height: f64,
    /// Rise of the surface along x and z.
    pub slope: [f64; 2],
    /// Of the water at the surface, m/s.
    pub velocity: Vec3,
}
/// Waves that run on over the water of a place when whoever made them is gone. A
/// craft that follows its own water takes those that come near and gives back
/// those that leave.
pub trait Waves {
    /// Whether waves can go over into other hands and back right now.
    fn open(&mut self) -> bool;
    /// Takes waves out of a square of cells, the lowest one of which is `corner`: of
    /// each cell this share, which is the product of those of its column and its
    /// row. Gives what they were, along x first. Only while [`Self::open`].
    fn take(&mut self, chart: u32, corner: [i128; 2], shares: &[f32]) -> Vec<Pair>;
    /// Adds waves to the water.
    fn give(&mut self, gift: &Gift<'_>);
}
/// Height of the surface in m and its potential in m²/s.
pub type Pair = [f32; 2];
/// A block of cells full of waves, its lowest one counted from the corner of the
/// chart.
pub struct Gift<'a> {
    pub chart: u32,
    pub corner: [i128; 2],
    /// Cells along x and z.
    pub size: [usize; 2],
    /// Along x first.
    pub cells: &'a [Pair],
}
