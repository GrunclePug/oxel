//! Native multi-body pickup. Body frame is right-handed, nose +Z, axle +X,
//! up +Y. Positions in metres are relative to the caller's signed world tile.
pub mod adhesion;
pub mod bed;
mod carriage;
pub use carriage::{Carriage, Drive};
mod contact;
mod drag;
mod dynamics;
mod geometry;
pub use geometry::{tyre_distance, tyre_support};
mod hull;
pub use hull::{pieces, HULL_BOXES, ROOFS};
mod planing;
pub use planing::{planing, SLIDE};
mod power;
pub use power::Power;
mod road;
use road::DEFAULT_GRAVEL_D50;
pub use road::{Road, Rolling, PLATE_PRESSURES};
mod step;
pub use step::{spring_energy, FREE_TRAVEL};
mod tread;
pub use tread::{Tread, TreadCell};
mod water;
use terrain_systems::{
    ground::{Contact, Ground, Immersion, Strength, Surface},
    math::*,
    Air,
};

pub const RADIUS: f64 = 0.44;
pub const WIDTH: f64 = 0.34;
pub const HALF_TRACK: f64 = 0.84;
pub const HALF_WHEELBASE: f64 = 1.32;
pub const SPRUNG_MASS: f64 = 1490.;
pub const HUB_MASS: f64 = 40.;
pub const SPIN_INERTIA: f64 = 2.4;
pub const INERTIA: Vec3 = [2200., 2850., 950.];
pub use terrain_systems::GRAVITY;
pub const STATIC_TRAVEL: f64 = 0.28;
pub const MIN_TRAVEL: f64 = 0.10;
pub const MAX_TRAVEL: f64 = 0.48;
pub const TYRE_STIFFNESS: f64 = 210_000.;
pub const CORNER_WEIGHT: f64 = (SPRUNG_MASS / 4. + HUB_MASS) * GRAVITY;
pub const MAX_STEP: f64 = 1. / 240.;

#[derive(Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TyreKind {
    Highway,
    AllTerrain,
    #[default]
    OffRoad,
    Mud,
    Chains,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub throttle: f64,
    pub steer: f64,
    pub brake: bool,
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
            four_wheel_drive: true,
            diff_lock: false,
            low_gear: false,
            tyre: TyreKind::OffRoad,
        }
    }
}

/// Requested or accepted material at a tyre. Masses are positive kg in
/// gravel, sand, dirt, mud order and water-equivalent snow mass. Taking
/// from the bed returns the source material's velocity and thermal state.
/// Returning from a wheel carries the actual release velocity in m/s.
#[derive(Default, Clone, Copy, Debug, PartialEq)]
pub struct Cargo {
    pub wheel: usize,
    pub point: Vec3,
    pub velocity: Vec3,
    pub mineral_kg: [f64; 4],
    pub snow_kg: f64,
    pub take: bool,
    /// Direct pressure transfer onto the supporting bed, never free flight.
    pub contact: bool,
    /// Free-flight source only. Absolute angular velocity about the axle
    /// in rad/s, outer radius in m and occupied arc by width in m.
    pub source_omega: f64,
    pub source_radius: f64,
    pub source_extent: [f64; 2],
    /// World unit vectors. The tangent points toward increasing phase.
    pub source_axle: Vec3,
    pub source_tangent: Vec3,
    /// Pre-split pull-off demand over the union of the occupied areas in Pa.
    pub source_stress_pa: f64,
    /// Outward acceleration in m/s² at pull-off, including effective gravity.
    pub source_acceleration: f64,
    /// Occupied area of this phase in m², measured separately for snow and minerals.
    /// This can be much smaller than the rectangle spanned by source_extent.
    pub source_area: f64,
    pub moisture: f64,
    pub snow_density: f64,
    pub snow_temperature: f64,
    /// Strength of the bonds in the snow before it was torn out, 0 to 1, and the
    /// diameter of its grains in m. Zero is fresh snow.
    pub snow_bond: f64,
    pub snow_grain: f64,
}

/// Finite contact at the last mechanical impulse in the truck's local world
/// frame. A zero load marks an unused slot. A rebase translates the point.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct PatchPlane {
    /// Compressed surface witness in metres before any pressure centre shift.
    pub point: Vec3,
    /// Unit outward bed normal and unit rolling tangent. Across is n × f.
    pub normal: Vec3,
    pub forward: Vec3,
    /// Full pressure footprint in metres along the rolling and across axes.
    /// The tangent plane is a local approximation on a curved bed.
    pub length: f64,
    pub width: f64,
    /// Signed displacement of the pressure centre along forward in metres.
    pub centre_offset: f64,
    /// Tyre indentation in metres and normal load in newtons.
    pub compression: f64,
    pub load: f64,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    /// Up to two simultaneous contacts, strongest first.
    pub patches: [PatchPlane; 2],
    pub position: Vec3,
    pub velocity: Vec3,
    /// Includes steering and roll, local +X axle. Flip the negative-X mesh
    /// in its own local coordinates if the asset faces the positive side.
    pub orientation: Quat,
    pub point: Vec3,
    pub normal: Vec3,
    pub spin: f64,
    /// Absolute axial angular speed in rad/s.
    pub omega: f64,
    pub steer: f64,
    pub travel: f64,
    pub travel_rate: f64,
    pub deflection: f64,
    pub normal_load: f64,
    pub slip: f64,
    pub coating_kg: f64,
    pub cargo: Cargo,
    pub coverage: f64,
    pub material: u32,
    pub grounded: bool,
    pub tractive_force: f64,
    pub lateral_force: f64,
    pub torque: f64,
    pub pressure: f64,
    pub length: f64,
    /// Of the whole tread. Each of the patches has its own.
    pub width: f64,
    pub sinkage: f64,
    /// Share of the load that water passes on to the ground, without grip.
    pub afloat: f64,
}
impl Default for Wheel {
    fn default() -> Self {
        Self {
            patches: [PatchPlane::default(); 2],
            position: [0.; 3],
            velocity: [0.; 3],
            orientation: IDENTITY,
            point: [0.; 3],
            normal: Y,
            spin: 0.,
            omega: 0.,
            steer: 0.,
            travel: STATIC_TRAVEL,
            travel_rate: 0.,
            deflection: 0.,
            normal_load: 0.,
            slip: 0.,
            coating_kg: 0.,
            cargo: Cargo::default(),
            coverage: 0.,
            material: 0,
            grounded: false,
            tractive_force: 0.,
            lateral_force: 0.,
            torque: 0.,
            pressure: 0.,
            length: 0.,
            width: WIDTH,
            sinkage: 0.,
            afloat: 0.,
        }
    }
}
impl Wheel {
    pub fn inventory(&self) -> Cargo {
        Cargo {
            point: self.position,
            velocity: self.velocity,
            take: false,
            ..self.cargo
        }
    }
    pub fn mass(&self) -> f64 {
        HUB_MASS + self.coating_kg
    }
    pub fn inertia(&self) -> f64 {
        SPIN_INERTIA + self.coating_kg * RADIUS.powi(2)
    }
    pub fn local_position(&self, i: usize) -> Vec3 {
        [
            if i.is_multiple_of(2) {
                -HALF_TRACK
            } else {
                HALF_TRACK
            },
            -self.travel,
            if i < 2 {
                HALF_WHEELBASE
            } else {
                -HALF_WHEELBASE
            },
        ]
    }
    pub fn local_axle(&self) -> Vec3 {
        let (s, c) = self.steer.sin_cos();
        [c, 0., -s]
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Vehicle {
    pub position: Vec3,
    pub velocity: Vec3,
    pub orientation: Quat,
    pub angular_velocity: Vec3,
    pub wheels: [Wheel; 4],
    /// Shared clean meshes are borrowed until a real deposit arrives.
    pub treads: [Option<Box<Tread>>; 4],
    pub chassis_grounded: bool,
    pub tyre: TyreKind,
    /// A soil bin drives the first wheel and there is no truck.
    pub carriage: Option<Carriage>,
    /// The engine with its gearbox.
    pub power: Power,
    /// The air around it, in which it burns its petrol and which holds it back.
    /// Whoever moves the pickup up a mountain or into the wind sets it.
    pub air: Air,
}
impl Default for Vehicle {
    fn default() -> Self {
        let mut v = Self {
            position: [
                0.,
                STATIC_TRAVEL + RADIUS - CORNER_WEIGHT / TYRE_STIFFNESS,
                0.,
            ],
            velocity: [0.; 3],
            orientation: IDENTITY,
            angular_velocity: [0.; 3],
            wheels: [Wheel::default(); 4],
            treads: Default::default(),
            chassis_grounded: false,
            tyre: TyreKind::default(),
            carriage: None,
            power: Power::new(Air::default()),
            air: Air::default(),
        };
        v.sync_wheels();
        v
    }
}
impl Vehicle {
    pub fn spawn(x: f64, z: f64, yaw: f64, ground: &impl Road) -> Self {
        let mut v = Self::default();
        let y = v.position[1];
        v.position = [x, y, z];
        v.orientation = turn(Y, yaw);
        v.sync_wheels();
        let mut bed = f64::NEG_INFINITY;
        for w in &v.wheels {
            bed = bed.max(ground.sample(w.position[0], w.position[2]).height);
        }
        v.position[1] += bed;
        v.sync_wheels();
        v
    }
    pub fn rescue(&mut self, ground: &impl Road) {
        self.relocate(self.position[0], self.position[2], self.yaw(), ground);
    }
    /// Explicit tow or rescue. Stop translation and angular velocity, but
    /// preserve tyre construction, material phase and all attached inventory.
    pub fn relocate(&mut self, x: f64, z: f64, yaw: f64, ground: &impl Road) {
        let mut v = match self.carriage {
            Some(carriage) => Self::on_carriage(x, z, carriage, ground),
            None => Self::spawn(x, z, yaw, ground),
        };
        v.tyre = self.tyre;
        v.treads = std::mem::take(&mut self.treads);
        v.power = self.power.clone();
        v.air = self.air;
        for (w, old) in v.wheels.iter_mut().zip(self.wheels) {
            w.coating_kg = old.coating_kg;
            w.cargo = old.cargo;
            w.coverage = old.coverage;
            w.spin = old.spin;
        }
        v.sync_wheels();
        *self = v;
    }
    /// Whether it is somewhere and moves by numbers.
    pub fn is_sound(&self) -> bool {
        let own = [self.position, self.velocity, self.angular_velocity];
        let wheels = self.wheels.iter().flat_map(|w| {
            let [p, v] = [w.position, w.velocity];
            [
                p[0],
                p[1],
                p[2],
                v[0],
                v[1],
                v[2],
                w.omega,
                w.spin,
                w.travel,
                w.travel_rate,
                w.coating_kg,
            ]
        });
        own.iter()
            .flatten()
            .chain(&self.orientation)
            .copied()
            .chain(wheels)
            .all(f64::is_finite)
    }
    pub fn yaw(&self) -> f64 {
        let f = self.forward();
        f[0].atan2(f[2])
    }
    pub fn forward(&self) -> Vec3 {
        rotate(self.orientation, Z)
    }
    pub fn up(&self) -> Vec3 {
        rotate(self.orientation, Y)
    }
    pub fn speed(&self) -> f64 {
        norm(self.velocity)
    }
    pub fn translate(&mut self, offset: Vec3) {
        self.position = add(self.position, offset);
        for w in &mut self.wheels {
            w.position = add(w.position, offset);
            w.point = add(w.point, offset);
            for p in &mut w.patches {
                if p.load > 0. {
                    p.point = add(p.point, offset);
                }
            }
        }
    }
    pub fn sync_wheels(&mut self) {
        let d = rotate(self.orientation, DOWN);
        for (i, w) in self.wheels.iter_mut().enumerate() {
            let r = rotate(self.orientation, w.local_position(i));
            w.position = add(self.position, r);
            w.velocity = add(
                add(self.velocity, cross(self.angular_velocity, r)),
                scale(d, w.travel_rate),
            );
            w.orientation = compose(compose(self.orientation, turn(Y, w.steer)), turn(X, w.spin));
        }
    }
}
