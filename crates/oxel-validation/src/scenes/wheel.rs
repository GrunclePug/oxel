//! One wheel of the pickup in a soil bin, read as the papers read theirs: pull,
//! torque and sinkage while it is towed, driven or braked. The carriage is the
//! engine's own, see [`Domain::new_box_with_wheel`]. To watch what the wheel does
//! to each cell use [`crate::scenes::soil_bin`].
use crate::scenes::tick;
use oxel_ground::{Column, Controls, Domain, Geology, GroundKind, Location, TyreKind};
use oxel_vehicle::rigid::{Carriage, Drive, RADIUS};

pub use oxel_vehicle::rigid::WIDTH;
pub const DIAMETER: f64 = 2. * RADIUS;
/// Height of the sidewall in m, all that the tyre can give.
pub const SECTION: f64 = 0.22;

/// A level bed of one soil on rock.
pub fn bed(depth: f64, share: [f64; 4], compaction: f64, moisture: f64) -> impl Geology {
    bed_ground(depth, share, compaction, moisture, GroundKind::Remoulded)
}

/// A level bed of one soil on rock with the published undisturbed firmness of `kind`.
pub fn bed_ground(
    depth: f64,
    share: [f64; 4],
    compaction: f64,
    moisture: f64,
    kind: GroundKind,
) -> impl Geology {
    let mut column = Column {
        soil: share.map(|s| s * depth),
        compaction,
        moisture,
        ..Column::default()
    };
    column.set_ground(kind);
    move |_: [f64; 2]| column
}

/// What the carriage reads, as means over the time it ran.
#[derive(Clone, Copy, Debug, Default)]
pub struct Pull {
    /// Force in N with which the wheel pulls the carriage along the bin.
    pub drawbar: f64,
    /// Torque of the motor in N m.
    pub torque: f64,
    /// How far the lowest point of the tyre is below the ground of the start, m.
    pub sinkage: f64,
}

pub struct Wheel {
    pub world: Domain,
    tyre: TyreKind,
    /// N on the ground.
    pub load: f64,
    /// Where the wheel is along the bin, in m.
    along: f64,
    /// Height of the hub over the bed when the tyre just touches it, m.
    hub: f64,
}

impl Wheel {
    /// The wheel on a bed whose surface is at zero, standing still under its load.
    /// The bin is 2 m wide and leaves room to go `run` metres.
    pub fn new(ground: impl Geology + 'static, run: f64, tyre: TyreKind, load: f64) -> Self {
        let corners = [[-1., -1.], [1., run + 1.]];
        let carriage = Carriage::held(load, 0., 0.);
        let mut world = Domain::new_box_with_wheel(ground, corners, carriage);
        world.set_imprints_enabled(false);
        let mut wheel = Self {
            hub: world.pose().wheels[0].position.local[1],
            world,
            tyre,
            load,
            along: 0.,
        };
        wheel.drive(0.5, 0., 0.);
        wheel
    }
    /// Move on for some seconds with the speed of the axle and of the tread in
    /// m/s. Slip is one less their ratio. The tread turns about the loaded
    /// radius, as in the reports of soil bins.
    pub fn drive(&mut self, seconds: f64, axle: f64, tread: f64) -> Pull {
        let radius = RADIUS - self.world.pose().wheels[0].compression;
        self.run(seconds, axle, Drive::Held(tread / radius))
    }
    /// Move on with this speed of the axle in m/s, the wheel rolling freely.
    pub fn tow(&mut self, seconds: f64, axle: f64) -> Pull {
        self.run(seconds, axle, Drive::Free(0.))
    }
    /// Roll freely to this place along the bin.
    pub fn roll(&mut self, to: f64, speed: f64) {
        let way = to - self.along;
        self.tow(way.abs() / speed, speed.copysign(way));
    }
    fn run(&mut self, seconds: f64, axle: f64, spin: Drive) -> Pull {
        let mut sum = Pull::default();
        let ticks = (seconds / tick()).round().max(1.);
        for _ in 0..ticks as usize {
            let carriage = self.world.carriage_mut().expect("a bin with a wheel");
            carriage.load = self.load;
            carriage.travel = Drive::Held(axle);
            carriage.spin = spin;
            let controls = Controls {
                tyre: self.tyre,
                ..Controls::default()
            };
            self.world.step(tick(), controls);
            let carriage = self.world.carriage().expect("a bin with a wheel");
            sum.drawbar += carriage.pull / ticks;
            sum.torque += carriage.torque / ticks;
            let w = &self.world.pose().wheels[0];
            sum.sinkage += (self.hub - w.position.local[1] - w.compression) / ticks;
            self.along += axle * tick();
        }
        sum
    }
    /// Height of the ground across the track, `along` the bin, at steps of 2 cm
    /// up to `reach` on both sides.
    pub fn across(&self, along: f64, reach: f64) -> Vec<[f64; 2]> {
        let n = (reach / 0.02).round() as i32;
        (-n..=n)
            .map(|i| 0.02 * f64::from(i))
            .map(|x| [x, self.world.sample(Location::new(x, 0., along)).height])
            .collect()
    }
}
