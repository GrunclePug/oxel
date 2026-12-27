//! Independent wheel numbers keep thrown soil and tread cargo with their car.
use crate::strip;
use glam::DVec3;
use oxel_ground::{Domain, Ground, Guest, Location};
use oxel_net::{Drive, Mover, Snapshot};
use oxel_vehicle::{Controls, Road, Vehicle, rigid::Lent};

pub const DT: f64 = 1. / 60.;

#[derive(Clone)]
pub struct Car {
    pub calls: Option<crate::profile::Calls>,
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
            calls: None,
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
    fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, Controls)> {
        // The meter times individual callbacks on the serial borrowed road.
        // Only a profiled drive needs to take that path.
        if self.calls.is_some() {
            return None;
        }
        self.body.translate(self.origin.relative_to(origin));
        self.origin = origin;
        Some((&mut self.body, self.controls))
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.body.translate(self.origin.relative_to(origin));
        self.origin = origin;
        if let Some(calls) = &mut self.calls {
            let mut meter = crate::profile::Meter {
                road,
                calls: Default::default(),
                fitted: Default::default(),
            };
            self.body.step(dt, self.controls, &mut meter);
            *calls = meter.calls.into_inner();
        } else {
            self.body.step(dt, self.controls, &mut Lent(road));
        }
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
        self.step_for(DT);
    }
    pub fn step_for(&mut self, dt: f64) {
        let mut guests: Vec<_> = self
            .cars
            .iter_mut()
            .map(|c| c as &mut (dyn Guest + Send))
            .collect();
        self.world
            .step_among(dt, Default::default(), Some(self.focus), &mut guests);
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
    pub fn snapshot(self, id: usize, time_us: u64, applied: u32) -> Snapshot {
        Snapshot {
            time_us,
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

#[cfg(test)]
mod tests {
    use super::*;
    use oxel_ground::{CELL, IMPRINT_TEXELS, TestBed, Texel};

    struct Borrowed(Car);
    impl Guest for Borrowed {
        fn at(&self) -> Location {
            self.0.at()
        }
        fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
            unreachable!()
        }
        fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
            let (vehicle, controls) = self.0.vehicle(origin).expect("a car");
            vehicle.step(dt, controls, &mut Lent(road));
        }
    }

    #[test]
    fn profiling_still_counts_road_calls() {
        let mut car = Car::new(0, 0., 0.);
        car.calls = Some(Default::default());
        let mut patch = Patch::new(vec![car], Location::ZERO);
        patch.step();
        assert!(patch.cars[0].calls.unwrap().support > 0.);
    }

    #[test]
    fn cars_on_shared_and_separate_tiles_match_borrowed_roads() {
        compare(0., 32, false);
        compare(0.25, 6, false);
        compare(0.25, 6, true);
    }

    fn compare(water: f64, ticks: usize, mixed: bool) {
        let cars = || std::array::from_fn::<_, 3, _>(|i| Car::new(i, [0., 3., 64.][i] * CELL, 0.));
        let bed = TestBed {
            water,
            ..strip::bed()
        };
        let mut direct = Patch {
            world: Domain::new_empty(bed),
            cars: cars().into(),
            focus: Location::ZERO,
        };
        let mut serial = Domain::new_empty(bed);
        let mut borrowed = cars().map(Borrowed);
        for tick in 0..ticks {
            for (i, (car, old)) in direct.cars.iter_mut().zip(&mut borrowed).enumerate() {
                car.controls = Controls {
                    throttle: 0.6,
                    steer: i as f64 / 5.,
                    ..Controls::default()
                };
                old.0.controls = car.controls;
            }
            direct.step();
            // A custom driver between two ordinary cars ends a batch.
            let [a, b, c] = &mut borrowed;
            let mut guests: [&mut (dyn Guest + Send); 3] = if mixed {
                [&mut a.0, b, &mut c.0]
            } else {
                [a, b, c]
            };
            serial.step_among(DT, Default::default(), Some(Location::ZERO), &mut guests);
            for (car, old) in direct.cars.iter().zip(&borrowed) {
                assert!(car.body == old.0.body, "vehicle at {tick}");
                assert_eq!(car.origin, old.0.origin);
            }
            assert_eq!(serial.inventory(), direct.world.inventory());
            let paths = |p: &oxel_ground::Particle| (p.id, p.position, p.velocity);
            assert!(
                serial
                    .particles()
                    .iter()
                    .map(paths)
                    .eq(direct.world.particles().iter().map(paths)),
                "debris at {tick}"
            );
        }
        let (a, b) = (serial.imprints(), direct.world.imprints());
        assert_eq!(a.revision(), b.revision());
        assert!(a.changed_since(0).eq(b.changed_since(0)));
        let mut left = vec![Texel::default(); (16 * IMPRINT_TEXELS).pow(2)];
        let mut right = left.clone();
        for key in a.changed_since(0) {
            assert_eq!(a.read(key, &mut left), b.read(key, &mut right));
            assert!(left == right, "different tracks on {key:?}");
        }
    }
}
