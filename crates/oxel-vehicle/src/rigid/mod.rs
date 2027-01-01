//! Native multi-body vehicle on any wheels of a [`Build`]. Body frame is right-handed,
//! nose +Z, axle +X, up +Y. Positions in metres are relative to the caller's signed
//! world tile.
pub mod bed;
mod carriage;
pub use carriage::{Carriage, Drive};
mod contact;
mod drag;
mod far;
pub use far::Detail;
pub(crate) use far::Reaction;
mod dynamics;
mod geometry;
pub use geometry::{Mould, tyre_distance, tyre_support};
mod help;
pub use help::{DrivingHelp, Pedal};
mod hull;
pub use hull::{HULL_BOXES, ROOFS, pieces};
mod planing;
pub use planing::{SLIDE, planing};
mod telemetry;
pub use telemetry::{PatchSpeed, Telemetry, WheelReading};
mod park;
pub use park::Parking;
mod power;
pub use power::Power;
mod rider;
pub(crate) use rider::Tenth;
pub use rider::{Feels, Foot, Stance};
mod road;
mod rubber;
pub use road::{Lent, Obstacles, PLATE_PRESSURES, Road, Rolling, SolidHit};
mod sizes;
mod step;
pub use step::{FullStep, Prepared, Solved};
mod tread;
pub use tread::{Tread, TreadCell};
mod water;
use crate::{
    build::{Build, Mount, Spring},
    fleet::pickup,
};
use oxel_systems::{
    Air,
    ground::{Contact, Ground, Immersion, Strength, Surface},
    math::*,
};
use std::sync::Arc;

// Of the pickup, for whoever measures it. The solver takes all of them from a build.
pub const RADIUS: f64 = 0.44;
pub const WIDTH: f64 = 0.34;
pub const HALF_TRACK: f64 = 0.84;
pub const HALF_WHEELBASE: f64 = 1.32;
pub const SPRUNG_MASS: f64 = 1490.;
pub const HUB_MASS: f64 = 40.;
pub const SPIN_INERTIA: f64 = 2.4;
pub const INERTIA: Vec3 = [2200., 2850., 950.];
pub use oxel_systems::GRAVITY;
use oxel_systems::STANDARD_GRAVITY;
pub const STATIC_TRAVEL: f64 = 0.28;
pub const MIN_TRAVEL: f64 = 0.10;
pub const MAX_TRAVEL: f64 = 0.48;
pub const TYRE_STIFFNESS: f64 = 210_000.;
pub const CORNER_WEIGHT: f64 = (SPRUNG_MASS / 4. + HUB_MASS) * STANDARD_GRAVITY;
/// Travel in m at which an unloaded wheel of the pickup hangs.
pub const FREE_TRAVEL: f64 = STATIC_TRAVEL + SPRUNG_MASS * STANDARD_GRAVITY / 4. / 24_000.;
/// J in one spring of the pickup.
pub fn spring_energy(travel: f64) -> f64 {
    pickup::SPRING.energy(travel)
}
/// Longest step in s of the solver.
pub const MAX_STEP: f64 = 1. / 240.;

#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Copy, Debug, PartialEq, Eq)]
pub enum TyreKind {
    Highway,
    AllTerrain,
    #[default]
    OffRoad,
    Mud,
    Chains,
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Controls {
    pub throttle: f64,
    pub steer: f64,
    pub brake: bool,
    /// Holds the rear axle alone.
    pub handbrake: bool,
    /// Nobody is there to run the engine. It turns until its friction stops it, and the
    /// starter brings it back.
    pub engine_off: bool,
    /// The pedals are keys, which know only the floor.
    pub keys: bool,
    pub help: DrivingHelp,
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
            help: DrivingHelp::Full,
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
#[derive(serde::Serialize, serde::Deserialize, Default, Clone, Copy, Debug, PartialEq)]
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
/// frame. An unused slot has zero load and zero compression. A rebase translates the point.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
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

/// Extra mass sticking to a body or wheel, about its origin and in its own axes.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, Default, PartialEq)]
pub struct CoatLoad {
    pub kg: f64,
    /// First moment in kg m, sum of `m r`.
    pub first: Vec3,
    /// Second moments in kg m², sums of `m (x², y², z², x y, y z, z x)`.
    pub second: [f64; 6],
}
impl CoatLoad {
    /// Mass centred at the origin, kg.
    pub fn mass(kg: f64) -> Self {
        Self {
            kg,
            ..Self::default()
        }
    }
    /// Inertia tensor about the origin, kg m².
    pub fn inertia(&self) -> [Vec3; 3] {
        let [xx, yy, zz, xy, yz, zx] = self.second;
        [
            [yy + zz, -xy, -zx],
            [-xy, zz + xx, -yz],
            [-zx, -yz, xx + yy],
        ]
    }
    /// Angular momentum `I ω` about the origin, kg m²/s.
    pub fn moment(&self, w: Vec3) -> Vec3 {
        self.inertia().map(|row| dot(row, w))
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Wheel {
    /// How it hangs on the body, as the build has it.
    pub mount: Mount,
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
    /// How far its rubber is bent along and across on a hard road, m.
    pub bent: [f64; 2],
    pub slip: f64,
    pub patch_speed: PatchSpeed,
    pub coating_kg: f64,
    pub coat: CoatLoad,
    pub coverage: f64,
    pub material: u32,
    pub moisture: f64,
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
        Self::on(pickup::MOUNT)
    }
}
impl Wheel {
    /// At rest where its spring stands.
    pub fn on(mount: Mount) -> Self {
        Self {
            mount,
            patches: [PatchPlane::default(); 2],
            position: [0.; 3],
            velocity: [0.; 3],
            orientation: IDENTITY,
            point: [0.; 3],
            normal: Y,
            spin: 0.,
            omega: 0.,
            steer: 0.,
            travel: mount.spring.stands,
            travel_rate: 0.,
            bent: [0.; 2],
            deflection: 0.,
            normal_load: 0.,
            slip: 0.,
            patch_speed: PatchSpeed::default(),
            coating_kg: 0.,
            coat: CoatLoad::default(),
            coverage: 0.,
            material: 0,
            moisture: 0.,
            grounded: false,
            tractive_force: 0.,
            lateral_force: 0.,
            torque: 0.,
            pressure: 0.,
            length: 0.,
            width: mount.tyre.width,
            sinkage: 0.,
            afloat: 0.,
        }
    }
    /// Whether it is on the right side of the vehicle.
    pub fn right(&self) -> bool {
        self.mount.at[0] < 0.
    }
    pub fn mass(&self) -> f64 {
        self.mount.mass + self.coating_kg
    }
    pub fn inertia(&self) -> f64 {
        let spin_extra = self.coat.second[1] + self.coat.second[2];
        let extra = if spin_extra > 0. {
            spin_extra
        } else {
            self.coating_kg * self.mount.tyre.radius.powi(2)
        };
        self.mount.inertia + extra
    }
    /// Its middle from the reference of the body.
    pub fn local_position(&self) -> Vec3 {
        let Mount { way, .. } = self.mount;
        add(self.mount.arm(self.steer), scale(way, self.travel))
    }
    pub fn local_axle(&self) -> Vec3 {
        self.mount.axle(self.steer)
    }
}

#[derive(serde::Serialize, serde::Deserialize, Clone, Debug, PartialEq)]
pub struct Vehicle {
    pub build: Arc<Build>,
    /// What the ground knows its first wheel by. The others count on from there. Two
    /// vehicles on one ground need numbers of their own, or their prints and what they
    /// throw get mixed up. The first is the pickup that belongs to a world.
    pub first: usize,
    pub position: Vec3,
    pub velocity: Vec3,
    pub orientation: Quat,
    pub angular_velocity: Vec3,
    pub wheels: Vec<Wheel>,
    /// The shapes of its tyres, one for each wheel, from the build.
    #[serde(skip)]
    pub moulds: Vec<Arc<Mould>>,
    /// Mass, first moment and second moments sticking to the sprung body, in body axes.
    pub body_coat: CoatLoad,
    pub chassis_grounded: bool,
    /// N that each point of the body bears along the normal, ahead and aside.
    pub leans: Vec<Vec3>,
    /// How far its brakes have taken hold, 0 to 1.
    pub braking: f64,
    /// A foot is on the pedal, whichever axles it brakes. The brake lights burn.
    pub pressed: bool,
    /// The pedal edges seen by this driver.
    pub pedal: Pedal,
    /// What a [`Rider`](crate::build::Rider) has felt so far.
    pub feels: Feels,
    /// A rider's current reach and motion. Rebuilt from the rig on load.
    #[serde(skip)]
    pub stance: Option<Box<Stance>>,
    /// It lies on its side and nobody holds it any more. Only a vehicle with a
    /// [`Rider`](crate::build::Rider) falls.
    pub fallen: bool,
    pub tyre: TyreKind,
    /// A soil bin drives the first wheel and there is no truck.
    pub carriage: Option<Carriage>,
    /// The engine with its gearbox.
    pub power: Power,
    /// The air around it, in which it burns its petrol and which holds it back.
    /// Whoever moves the pickup up a mountain or into the wind sets it.
    pub air: Air,
    /// How strongly the ground pulls on which it was last, m/s².
    pub gravity: f64,
    /// Whether the last advance used axle mechanics.
    pub distant: bool,
}
impl Default for Vehicle {
    fn default() -> Self {
        Self::new(pickup::pickup())
    }
}
impl Vehicle {
    /// One at rest over a level road at height 0.
    ///
    /// # Panics
    /// Where [`Build::check`] finds a fault.
    pub fn new(build: Arc<Build>) -> Self {
        if let Err(fault) = build.check() {
            panic!("{}: {fault}", build.name);
        }
        let air = Air::default();
        let mut v = Self {
            first: 0,
            position: [0., build.height(), 0.],
            velocity: [0.; 3],
            orientation: IDENTITY,
            angular_velocity: [0.; 3],
            wheels: build.mounts.iter().copied().map(Wheel::on).collect(),
            moulds: build.mounts.iter().map(|m| Mould::of(&m.tyre)).collect(),
            body_coat: CoatLoad::default(),
            chassis_grounded: false,
            leans: vec![[0.; 3]; build.body.points.len()],
            braking: 0.,
            pressed: false,
            pedal: help::Pedal::default(),
            feels: Feels::default(),
            stance: None,
            fallen: false,
            tyre: TyreKind::default(),
            carriage: None,
            power: Power::new(&build, air),
            air,
            gravity: GRAVITY,
            distant: false,
            build,
        };
        v.fit_rider();
        v.sync_wheels();
        v
    }
    /// Drive on with other numbers. Where it is, how it moves and what sticks to it
    /// stay, as long as it has as many wheels as before.
    ///
    /// # Panics
    /// Where [`Build::check`] finds a fault, or the number of wheels changes.
    pub fn rebuild(&mut self, build: Arc<Build>) {
        if let Err(fault) = build.check() {
            panic!("{}: {fault}", build.name);
        }
        assert_eq!(build.mounts.len(), self.wheels.len(), "wheels stay on");
        for (i, (w, mount)) in self.wheels.iter_mut().zip(&build.mounts).enumerate() {
            if w.mount.tyre != mount.tyre {
                self.moulds[i] = Mould::of(&mount.tyre);
            }
            w.mount = *mount;
            w.width = mount.tyre.width;
            let Spring {
                shortest, longest, ..
            } = mount.spring;
            w.travel = w.travel.clamp(shortest, longest);
        }
        self.leans = vec![[0.; 3]; build.body.points.len()];
        if build.rider.is_none() {
            self.fallen = false;
            self.feels = Feels::default();
        }
        self.power.refit(&build);
        self.build = build;
        self.fit_rider();
        self.sync_wheels();
    }
    pub fn spawn(x: f64, z: f64, yaw: f64, ground: &impl Road) -> Self {
        Self::default().put(x, z, yaw, ground)
    }
    /// Stand it on the ground of a place.
    pub fn put(mut self, x: f64, z: f64, yaw: f64, ground: &impl Road) -> Self {
        self.gravity = ground.gravity();
        self.position = [x, self.build.height(), z];
        self.orientation = turn(Y, yaw);
        self.sync_wheels();
        self.place_wheels(ground);
        // A mound between the wheels lifts it.
        let into = |p: &Vec3| {
            let [x, y, z] = add(self.position, rotate(self.orientation, *p));
            ground.sample(x, z).height - y
        };
        let deepest = self.build.body.points.iter().map(into).fold(0., f64::max);
        self.position[1] += deepest;
        self.sync_wheels();
        self
    }

    fn place_wheels(&mut self, ground: &impl Road) {
        let [x, height, z] = self.position;
        // A level truck set down on its highest wheel can drop more than a
        // metre onto its rear axle. Use the heights under the hubs, since a
        // road used for placement need not supply normals. Leave small bumps
        // to the suspension and keep a bike upright across a slope.
        let mut high = f64::NEG_INFINITY;
        let mut low = f64::INFINITY;
        let mut travel = 0_f64;
        let mut heights = [0.; crate::build::MOST_WHEELS];
        for (w, y) in self.wheels.iter().zip(&mut heights) {
            *y = ground.sample(w.position[0], w.position[2]).height;
            high = high.max(*y);
            low = low.min(*y);
            let spring = &w.mount.spring;
            travel = travel.max(spring.longest - spring.shortest);
        }
        if high - low > travel {
            let on = |i: usize| {
                let [x, _, z] = self.wheels[i].local_position();
                [x, heights[i], z]
            };
            let centre = |axle: &crate::build::Axle| {
                scale(
                    axle.all().map(on).fold([0.; 3], add),
                    1. / axle.wheels as f64,
                )
            };
            let [front, rear] = self.build.end_axles();
            let [_, rise, run] = sub(centre(front), centre(rear));
            let grade = if run.abs() > 0. { rise / run } else { 0. };
            let mut crossfall = 0.;
            if self.build.rider.is_none() {
                let (mut width, mut across) = (0., 0.);
                for a in self.build.axles.iter().filter(|a| a.wheels == 2) {
                    let [dx, dy, dz] = sub(on(a.first + 1), on(a.first));
                    width += dx.abs();
                    across += dx.signum() * (dy - dz * grade);
                }
                if width > 0. {
                    crossfall = across / width;
                }
            }
            let pitch = turn(X, -grade.atan());
            let roll = turn(Z, crossfall.atan2(1_f64.hypot(grade)));
            self.orientation = compose(self.orientation, compose(pitch, roll));
            high = f64::NEG_INFINITY;
            for w in &self.wheels {
                let [left, _, forward] = w.local_position();
                let [dx, dy, dz] = rotate(self.orientation, [left, -height, forward]);
                high = high.max(ground.sample(x + dx, z + dz).height - dy - height);
            }
        }
        self.position[1] += high;
    }
    /// Set it on its wheels, where it is or on the nearest dry ground.
    pub fn rescue(&mut self, ground: &impl Road) {
        let [x, z] = self.dry(ground);
        self.relocate(x, z, self.yaw(), ground);
    }
    /// The nearest place where it can stand without its hubs in the water, within
    /// [`FAR`]. The one where it is if there is none. One that lies on its side on a bank too
    /// steep for its stand would only fall again there.
    pub fn dry(&self, ground: &impl Road) -> [f64; 2] {
        const FAR: f64 = 150.;
        const WAYS: usize = 16;
        let here = [self.position[0], self.position[2]];
        let turn = turn(Y, self.yaw());
        let steep = self.build.rider.filter(|_| self.needs_lift());
        let level = steep.map_or(0., |r| r.ways.feet.steep.cos());
        let fits = |[x, z]: [f64; 2]| {
            ground.sample(x, z).normal[1] >= level
                && self.build.mounts.iter().all(|m| {
                    let at = rotate(turn, m.at);
                    ground.sample(x + at[0], z + at[2]).water_depth < m.tyre.radius
                })
        };
        if fits(here) {
            return here;
        }
        // Rings that are as far apart as it is long.
        let step = 2. * self.build.reach().max(1.);
        (1..=(FAR / step) as usize)
            .flat_map(|ring| (0..WAYS).map(move |way| (ring, way)))
            .map(|(ring, way)| {
                let (sin, cos) = (std::f64::consts::TAU * way as f64 / WAYS as f64).sin_cos();
                let far = ring as f64 * step;
                [here[0] + far * sin, here[1] + far * cos]
            })
            .find(|&at| fits(at))
            .unwrap_or(here)
    }
    /// What sticks to the sprung body: mass, first moment and second moments in body axes.
    pub fn body_wears(&mut self, coat: CoatLoad) {
        self.body_coat = if coat.kg > 0. {
            coat
        } else {
            CoatLoad::default()
        };
    }
    /// What sticks to a wheel: its mass distribution in wheel axes, and which share of the
    /// voids of its tread it fills.
    pub fn wears(&mut self, wheel: usize, coat: CoatLoad, full: f64) {
        let w = &mut self.wheels[wheel];
        w.coat = if coat.kg > 0. {
            coat
        } else {
            CoatLoad::default()
        };
        (w.coating_kg, w.coverage) = (w.coat.kg, full.clamp(0., 1.));
    }
    /// Explicit tow or rescue. Stop translation and angular velocity, but
    /// preserve tyre construction, material phase and all attached coat state.
    pub fn relocate(&mut self, x: f64, z: f64, yaw: f64, ground: &impl Road) {
        let mut v = match self.carriage {
            Some(carriage) => Self::on_carriage(x, z, carriage, ground),
            None => Self::new(self.build.clone()).put(x, z, yaw, ground),
        };
        if let (Some(new), Some(old)) = (&mut v.stance, &self.stance) {
            new.person = old.person;
        }
        v.first = self.first;
        v.tyre = self.tyre;
        v.body_coat = self.body_coat;
        v.power = self.power.clone();
        v.power.stands();
        v.air = self.air;
        for (w, old) in v.wheels.iter_mut().zip(&self.wheels) {
            w.coating_kg = old.coating_kg;
            w.coat = old.coat;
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
        if let Some(s) = &mut self.stance {
            s.steps.translate(offset);
        }
        for w in &mut self.wheels {
            w.position = add(w.position, offset);
            w.point = add(w.point, offset);
            for p in &mut w.patches {
                if p.load > 0. || p.compression > 0. {
                    p.point = add(p.point, offset);
                }
            }
        }
    }
    /// From now on it rolls straight ahead this fast, and whoever sits on it moves along. One
    /// that has stood there with them would leave them behind if only its velocity changed.
    pub fn roll_at(&mut self, speed: f64) {
        self.velocity = scale(self.forward(), speed);
        for w in &mut self.wheels {
            w.omega = speed / (w.mount.tyre.radius - w.deflection);
        }
        if let Some(s) = self.stance.as_deref_mut() {
            s.body.rest();
        }
        self.sync_wheels();
    }
    pub fn sync_wheels(&mut self) {
        for w in &mut self.wheels {
            let d = rotate(self.orientation, w.mount.way);
            let r = rotate(self.orientation, w.local_position());
            w.position = add(self.position, r);
            w.velocity = add(
                add(self.velocity, cross(self.angular_velocity, r)),
                scale(d, w.travel_rate),
            );
            w.orientation = compose(
                compose(self.orientation, turn(w.mount.kingpin, w.steer)),
                turn(X, w.spin),
            );
        }
        if let Some([hub, _]) = self.fork_motion(0) {
            let w = &mut self.wheels[0];
            w.velocity = add(w.velocity, rotate(self.orientation, hub));
        }
    }
}
