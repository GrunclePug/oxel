//! What one wheel does to the ground: the pickup's wheel on a carriage with a
//! dead weight, in a closed box. Load, travel and turning are given, what the
//! lugs dig flies as it does under the pickup, and every cell is watched.
use crate::scenes::{tick, ticks};
use oxel_ground::{CELL, Column, Controls, Domain, Geology, Location};
use oxel_vehicle::rigid::Carriage;
use std::ops::Range;

/// The same column everywhere, under air of this temperature in °C.
pub struct Bed(pub Column, pub f64);
impl Bed {
    /// Loose soil in m of gravel, sand, dirt and mud over rock.
    pub fn soil(soil: [f64; 4], moisture: f64) -> Self {
        let column = Column {
            soil,
            moisture,
            ..Column::default()
        };
        Self(column, 15.)
    }
    /// Cold snow in m and kg/m³ over firm dirt.
    pub fn snow(depth: f64, density: f64) -> Self {
        let column = Column {
            soil: [0., 0., 0.05, 0.],
            compaction: 1.,
            snow_depth: depth,
            snow_density: density,
            ..Column::default()
        };
        Self(column, -8.)
    }
}
impl Geology for Bed {
    fn column(&self, _: [i128; 2]) -> Column {
        self.0
    }
    fn temperature(&self) -> f64 {
        self.1
    }
}

/// What the surface of one cell did, in m against the bed before the wheel.
#[derive(Clone, Copy, Debug, Default)]
pub struct Trace {
    /// Centre of the cell across the bin and along it, seen from where the
    /// wheel was put down, m.
    pub at: [f64; 2],
    before: f64,
    pub now: f64,
    pub lowest: f64,
    pub highest: f64,
    way: f64,
}
impl Trace {
    /// How far the cell went up and down beyond one rise and one fall, which the
    /// rim of a growing hole needs to pass it. One that bubbles has plenty.
    pub fn restless(&self) -> f64 {
        let span = self.highest - self.lowest;
        let up_first = self.highest + span + self.now - self.lowest;
        let down_first = -self.lowest + span + self.highest - self.now;
        self.way - up_first.min(down_first)
    }
}

pub struct SoilBin {
    pub world: Domain,
    pub cells: Vec<Trace>,
    /// Height of the hub over the bed when the tyre just touches it, m.
    hub: f64,
}

/// Slip is one minus axle speed over tread speed. Soil-bin protocols
/// differ in which rolling radius converts turns to metres.
#[derive(Clone, Copy)]
pub(crate) enum Slip {
    Nominal(f64),
    Loaded(f64),
}

/// The load cells drive a carriage towards 1 m/s and the requested slip.
/// Both motors have finite authority. Only the weight and soil contact
/// determine the vertical motion. Returns mean pull / load over this span.
pub(crate) fn drive_bin(world: &mut Domain, controls: Controls, slip: Slip, dt: f64) -> f64 {
    use oxel_vehicle::rigid::{Drive, GRAVITY, SPIN_INERTIA};
    let (steps, h) = crate::scenes::pace::cut(dt, 1. / 120.);
    let mut pull = 0.;
    for _ in 0..steps {
        let pose = world.pose();
        let wheel = pose.wheels[0];
        let cart = world.carriage_mut().expect("a wheel");
        let speed = pose.velocity[2];
        let (slip, radius) = match slip {
            Slip::Nominal(s) => (s, wheel.radius),
            Slip::Loaded(s) => (s, wheel.radius - wheel.compression),
        };
        let target = 1. / ((1. - slip) * radius);
        // Compensate the last measured ground reaction. Close the remaining
        // speed errors with separate motor time constants and finite torque.
        let approach = |tau: f64| -(-h / tau).exp_m1() / h;
        let force =
            cart.load / GRAVITY * ((1. - speed) * approach(0.04)).clamp(-5., 5.) - cart.pull;
        let torque = SPIN_INERTIA * ((target - wheel.omega) * approach(0.012)).clamp(-100., 100.)
            + cart.torque;
        cart.travel = Drive::Free(force.clamp(-cart.load, cart.load));
        let limit = cart.load * wheel.radius;
        cart.spin = Drive::Free(torque.clamp(-limit, limit));
        world.step(h, controls);
        let cart = world.carriage().expect("a carriage on the bin");
        pull += cart.pull / cart.load;
    }
    pull / steps as f64
}

/// Width in m of a cell under the tyre, the finest that the ground has there.
pub const PITCH: f64 = CELL / 2.;

impl SoilBin {
    /// A bin of this size across and along, m, with the wheel at zero of both.
    /// The wheel comes down on the bed under this load in N and stands there
    /// for a second.
    pub fn new(
        ground: impl Geology + 'static,
        [across, along]: [Range<f64>; 2],
        load: f64,
    ) -> Self {
        let corners = [[across.start, along.start], [across.end, along.end]];
        let wheel = Carriage::held(load, 0., 0.);
        let mut world = Domain::new_box_with_wheel(ground, corners, wheel);
        world.set_imprints_enabled(false);
        let [low, high] = corners.map(|c| c.map(|v| ((v / CELL).round() * CELL / PITCH) as i32));
        let cells = (low[1]..high[1])
            .flat_map(|z| (low[0]..high[0]).map(move |x| [x, z]))
            .map(|c| {
                let at = c.map(|k| (f64::from(k) + 0.5) * PITCH);
                let before = world.sample(Location::new(at[0], 0., at[1])).height;
                Trace {
                    at,
                    before,
                    ..Trace::default()
                }
            })
            .collect();
        let hub = world.pose().wheels[0].position.local[1];
        let mut bin = Self { world, cells, hub };
        bin.run(1.);
        bin
    }
    /// A bin settled for a second under `load`, without allocating or sampling
    /// surface traces.
    pub fn world_only(
        ground: impl Geology + 'static,
        [across, along]: [Range<f64>; 2],
        load: f64,
    ) -> Domain {
        let corners = [[across.start, along.start], [across.end, along.end]];
        let wheel = Carriage::held(load, 0., 0.);
        let mut world = Domain::new_box_with_wheel(ground, corners, wheel);
        world.set_imprints_enabled(false);
        for _ in 0..ticks(1.) {
            world.step(tick(), Controls::default());
        }
        world
    }
    pub fn drive(&mut self, carriage: Carriage) {
        *self
            .world
            .carriage_mut()
            .expect("a soil bin has a carriage") = carriage;
    }
    /// Go on for some seconds. Returns the mean pull of the wheel in N and the
    /// mean torque it takes in N m.
    pub fn run(&mut self, seconds: f64) -> [f64; 2] {
        let ticks = (seconds / tick()).round().max(1.) as usize;
        let mut sum = [0.; 2];
        for _ in 0..ticks {
            self.world.step(tick(), Controls::default());
            let c = self.world.carriage().expect("a soil bin has a carriage");
            sum = [sum[0] + c.pull, sum[1] + c.torque];
            for t in &mut self.cells {
                let height = self
                    .world
                    .sample(Location::new(t.at[0], 0., t.at[1]))
                    .height;
                let now = height - t.before;
                t.way += (now - t.now).abs();
                t.now = now;
                t.lowest = t.lowest.min(now);
                t.highest = t.highest.max(now);
            }
        }
        sum.map(|v| v / ticks as f64)
    }
    /// Depth of the lowest point of the wheel below the untouched bed, m,
    /// without what the tyre itself gives.
    pub fn sinkage(&self) -> f64 {
        let w = &self.world.pose().wheels[0];
        self.hub - w.position.local[1] - w.compression
    }
    /// Volume that stands above the untouched bed and volume missing below it,
    /// m³, over the cells that `pick` takes.
    pub fn moved(&self, pick: impl Fn([f64; 2]) -> bool) -> [f64; 2] {
        let mut sum = [0.; 2];
        for t in self.cells.iter().filter(|t| pick(t.at)) {
            sum[0] += t.now.max(0.) * PITCH * PITCH;
            sum[1] -= t.now.min(0.) * PITCH * PITCH;
        }
        sum
    }
    /// The cells of a line along the bin next to this place across it.
    pub fn along(&self, across: f64) -> impl Iterator<Item = &Trace> {
        self.cells
            .iter()
            .filter(move |t| (t.at[0] - across).abs() <= 0.5 * PITCH)
    }
}
