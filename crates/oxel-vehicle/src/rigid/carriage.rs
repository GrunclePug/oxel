//! One wheel on the carriage of a soil bin instead of a truck. The carriage
//! carries a dead weight that is free to rise and sink, keeps the axle level
//! and across the bed, and either holds the travel and the turning of the
//! wheel or drives each with a given force.
use super::contact::Contacts;
use super::dynamics::*;
use super::step::Guide;
use super::*;

/// What one motion of the wheel follows.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub enum Drive {
    /// Held at this speed, whatever it takes.
    Held(f64),
    /// Free, under this force or torque.
    Free(f64),
}

/// The settings of a carriage, and what its load cells read in the last tick.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug, PartialEq)]
pub struct Carriage {
    /// Dead weight on the axle, the wheel included, N.
    pub load: f64,
    /// Along the bed, m/s or N.
    pub travel: Drive,
    /// About the axle, rad/s or N m. Positive rolls forward.
    pub spin: Drive,
    /// Mean pull of the wheel on the carriage along the bed, N.
    pub pull: f64,
    /// Mean torque about the axle that the ground asks of the motor, N m.
    pub torque: f64,
}

/// Mass in kg and inertia in kg m² of whatever is held. It gives way by less
/// than a thousandth of a metre per second in a tick.
const HELD: f64 = 1e7;
/// The rest of the truck hangs this far above the wheel, out of the way of
/// whatever flies.
const ALOFT: f64 = 1000.;

impl Carriage {
    /// A wheel that rolls with this slip, 1 when it turns on the spot and
    /// negative when it is braked, at a speed of the rim or of the travel in
    /// m/s, whichever is higher.
    pub fn slipping(load: f64, speed: f64, slip: f64) -> Self {
        Self::held(
            load,
            speed * (1. - slip.max(0.)),
            speed * (1. + slip.min(0.)) / RADIUS,
        )
    }
    pub fn held(load: f64, speed: f64, omega: f64) -> Self {
        Self {
            load,
            travel: Drive::Held(speed),
            spin: Drive::Held(omega),
            pull: 0.,
            torque: 0.,
        }
    }
    fn mass(&self) -> f64 {
        self.load / STANDARD_GRAVITY
    }
}

impl Drive {
    /// Inverse of the mass that answers, and the speed before the ground acts.
    fn begin(self, mass: f64, speed: f64, h: f64) -> (f64, f64) {
        match self {
            Self::Held(speed) => (1. / HELD, speed),
            Self::Free(force) => (1. / mass, speed + h * force / mass),
        }
    }
}

impl Vehicle {
    /// The wheel in the first slot on a carriage, standing on the ground.
    pub fn on_carriage(x: f64, z: f64, carriage: Carriage, ground: &impl Road) -> Self {
        let mut v = Self {
            carriage: Some(carriage),
            gravity: ground.gravity(),
            ..Self::default()
        };
        for (i, w) in v.wheels.iter_mut().enumerate() {
            w.travel = if i == 0 { ALOFT } else { 0. };
        }
        let first = v.wheels[0].mount;
        let hub = ground.sample(x, z).height + first.tyre.radius;
        v.position = [x - first.at[0], hub + ALOFT, z - first.at[2]];
        v.sync_wheels();
        v
    }

    /// The axle, the motor and the dead weight for `h` seconds. What sticks to
    /// the tread weighs nothing here. Returns the impulses along the bed, N s,
    /// and about the axle, N m s, that the load cells read.
    pub(super) fn carry<const W: usize>(&mut self, h: f64, ground: &mut impl Road) -> [f64; 2] {
        let c = self
            .carriage
            .expect("only a wheel on a carriage is carried");
        self.advance_carriage(0.5 * h);
        ground.turns(self, h);
        let w = &self.wheels[0];
        let (along, speed) = c.travel.begin(c.mass(), self.velocity[2], h);
        let (about, omega) = c.spin.begin(w.mount.inertia, w.omega, h);
        let mut motion = Motion::<W>::on_carriage(along, 1. / c.mass(), about);
        motion.q.body[2] = speed;
        motion.q.guide[0] = w.travel_rate;
        motion.q.spin[0] = omega;
        super::water::exchange_wheel(self, &mut motion, ground, h);
        let initial = motion.q;
        self.gravity = ground.gravity();
        motion.q.guide[0] += self.gravity * h;
        let mut contacts = Contacts::build(self, &motion, &initial, ground, h);
        let mut guides = std::array::from_fn(|i| Guide::loose(i, &self.wheels[i], &motion));
        for pass in 0..24 {
            contacts.solve(&mut motion, &mut guides, pass % 2 == 1, ground, h);
        }
        contacts.send(&motion, self, ground, h);
        let read = [
            (motion.q.body[2] - speed) / along,
            (omega - motion.q.spin[0]) / about,
        ];
        if let Drive::Held(speed) = c.travel {
            motion.q.body[2] = speed;
        }
        if let Drive::Held(omega) = c.spin {
            motion.q.spin[0] = omega;
        }
        motion.store(self);
        let turns: [_; W] =
            std::array::from_fn(|i| (self.wheels[i].omega, self.wheels[i].travel_rate));
        let still = (self.position, self.velocity, turns);
        self.exchange_stock::<W>(ground, h);
        (self.position, self.velocity, self.angular_velocity) = (still.0, still.1, [0.; 3]);
        for (w, (omega, rate)) in self.wheels.iter_mut().zip(still.2) {
            (w.omega, w.travel_rate) = (omega, rate);
        }
        self.advance_carriage(0.5 * h);
        read
    }

    fn advance_carriage(&mut self, h: f64) {
        self.position = add(self.position, scale(self.velocity, h));
        let w = &mut self.wheels[0];
        w.travel += h * w.travel_rate;
        w.spin += h * w.omega;
        self.sync_wheels();
    }
}
