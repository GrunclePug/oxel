//! Independent wheel numbers keep thrown soil and tread cargo with their car.
use crate::strip;
use glam::DVec3;
use oxel_ground::{Domain, Ground, Guest, Location};
use oxel_net::{Drive, Mover, Snapshot};
use oxel_vehicle::{Controls, Road, Vehicle, rigid::Lent};

pub const DT: f64 = 1. / 60.;

pub struct Car {
    pub body: Vehicle,
    pub origin: Location,
    pub controls: Controls,
}

pub fn controls(d: Drive) -> Controls {
    Controls {
        throttle: f64::from(d.throttle) / 255.,
        brake: d.brake,
        steer: f64::from(d.steer) / 127.,
        tyre: oxel_vehicle::TyreKind::Mud,
        ..Controls::default()
    }
}

impl Car {
    pub fn new(i: usize, x: f64, z: f64) -> Self {
        let mut body = Vehicle {
            first: 4 + 4 * i,
            ..Vehicle::default()
        };
        body.translate([x, 0., z]);
        Self {
            body,
            origin: Location::ZERO,
            controls: Controls::default(),
        }
    }

    pub fn motion(&self) -> Motion {
        Motion {
            pos: DVec3::from(self.at().relative_to(Location::ZERO)),
            vel: DVec3::from(self.body.velocity),
            turn: self.body.orientation,
            spin: self.body.angular_velocity,
        }
    }
}

impl Guest for Car {
    fn at(&self) -> Location {
        self.origin.translated(self.body.position)
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!("cars drive on a Road")
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.body.translate(self.origin.relative_to(origin));
        self.origin = origin;
        self.body.step(dt, self.controls, &mut Lent(road));
    }
}

pub struct Patch {
    pub world: Domain,
    pub cars: Vec<Car>,
    pub focus: Location,
}

impl Patch {
    pub fn new(cars: Vec<Car>, focus: Location) -> Self {
        Self {
            world: Domain::new_empty(strip::bed()),
            cars,
            focus,
        }
    }
    pub fn step(&mut self) {
        let mut guests: Vec<_> = self
            .cars
            .iter_mut()
            .map(|c| c as &mut (dyn Guest + Send))
            .collect();
        self.world
            .step_among(DT, Default::default(), Some(self.focus), &mut guests);
    }
}

#[derive(Clone, Copy)]
pub struct Motion {
    pub pos: DVec3,
    pub vel: DVec3,
    pub turn: [f64; 4],
    pub spin: [f64; 3],
}

impl Motion {
    pub fn snapshot(self, id: usize, time: u32, applied: u32) -> Snapshot {
        Snapshot {
            time_us: u64::from(time) * 1000,
            applied,
            mover: Mover {
                id: id as u32,
                position_mm: (self.pos * 1000.).round().as_ivec3().to_array(),
                velocity_cm_s: self.vel.to_array().map(|v| (v * 100.).round() as i16),
                orientation: self.turn.map(|v| (v * 32767.).round() as i16),
                angular_mrad_s: self.spin.map(|v| (v * 1000.).round() as i16),
            },
        }
    }
}
