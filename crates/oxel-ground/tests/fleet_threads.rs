#![cfg(not(target_arch = "wasm32"))]
//! Verify that disjoint parallel guest solving produces bit-identical vehicle
//! states and world checkpoints across thread counts (1, 2, 6, 8) and caller
//! slice orderings, while keeping overlapping pickups in fixed wheel order.
use oxel_ground::{Controls, Domain, Guest, Location, Material, TestBed, VehicleControls};
use oxel_systems::ground::Ground;
use oxel_vehicle::Vehicle;
use std::process::Command;

#[derive(Clone)]
struct Driver {
    origin: Location,
    vehicle: Vehicle,
    controls: VehicleControls,
}

impl Guest for Driver {
    fn first_wheel(&self) -> Option<usize> {
        Some(self.vehicle.first)
    }
    fn at(&self) -> Location {
        self.origin.translated(self.vehicle.position)
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        for wheel in &self.vehicle.wheels {
            hold(self.origin.translated(wheel.position));
        }
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {
        unreachable!()
    }
    fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, VehicleControls)> {
        self.vehicle.translate(self.origin.relative_to(origin));
        self.origin = origin;
        Some((&mut self.vehicle, self.controls))
    }
}

fn fleet_hash(shuffle: bool) -> String {
    let mut world = Domain::new_empty(TestBed {
        material: Material::Mud,
        depth: 0.4,
        moisture: 0.85,
        ..Default::default()
    });
    // Match the 2x4 hosted mud traffic grid: adjacent lanes overlap laterally
    // while rows 8 m apart solve concurrently.
    let mut cars: Vec<Driver> = (0..8)
        .map(|i| {
            let x = if i % 2 == 0 { -1.8 } else { 1.8 };
            let z = 24. + (i / 2) as f64 * 8.;
            let origin = Location::new(x, 0., z);
            let vehicle = Vehicle {
                first: 4 + 4 * i,
                ..Vehicle::default()
            };
            Driver {
                origin,
                vehicle,
                controls: VehicleControls {
                    throttle: 0.65,
                    ..VehicleControls::default()
                },
            }
        })
        .collect();

    for tick in 0..30 {
        if shuffle {
            cars.rotate_left(1 + tick % 3);
        }
        let mut guests: Vec<&mut (dyn Guest + Send)> = cars
            .iter_mut()
            .map(|c| c as &mut (dyn Guest + Send))
            .collect();
        world.step_among(1. / 60., Controls::default(), None, &mut guests);
    }

    cars.sort_by_key(|c| c.vehicle.first);
    let mut digest = String::new();
    for car in &cars {
        let p = car.at();
        digest.push_str(&format!(
            "{}:{}:{}:{:x}:{:x}:{:x}:{:x}:{:x}:{:x}|",
            car.vehicle.first,
            p.cell[0],
            p.cell[1],
            p.local[0].to_bits(),
            p.local[1].to_bits(),
            p.local[2].to_bits(),
            car.vehicle.velocity[0].to_bits(),
            car.vehicle.velocity[1].to_bits(),
            car.vehicle.velocity[2].to_bits(),
        ));
    }
    let saved = world.checkpoint().expect("checkpoint");
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for byte in saved {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0100_0000_01b3);
    }
    digest.push_str(&format!("ckpt:{hash:016x}"));
    digest
}

#[test]
fn eight_drivers_match_to_the_bit_across_thread_counts() {
    if std::env::var_os("OXEL_FLEET_WORKER_CHILD").is_some() {
        let shuffle = std::env::var_os("OXEL_FLEET_SHUFFLE").is_some();
        println!("DIGEST={}", fleet_hash(shuffle));
        return;
    }

    let exe = std::env::current_exe().expect("test executable");
    let run = |workers: usize, shuffle: bool| -> String {
        let mut cmd = Command::new(&exe);
        cmd.arg("--exact")
            .arg("eight_drivers_match_to_the_bit_across_thread_counts")
            .arg("--nocapture")
            .env("OXEL_GROUND_WORKERS", workers.to_string())
            .env("OXEL_FLEET_WORKER_CHILD", "1");
        if shuffle {
            cmd.env("OXEL_FLEET_SHUFFLE", "1");
        }
        let out = cmd.output().expect("spawn worker check");
        assert!(
            out.status.success(),
            "workers={workers} shuffle={shuffle} failed: {}",
            String::from_utf8_lossy(&out.stderr)
        );
        let stdout = String::from_utf8(out.stdout).expect("utf8 stdout");
        stdout
            .lines()
            .find_map(|line| line.strip_prefix("DIGEST="))
            .expect("digest line")
            .to_owned()
    };

    let single = run(1, false);
    for (workers, shuffle) in [(1, true), (2, false), (6, false), (6, true), (8, false)] {
        let got = run(workers, shuffle);
        assert_eq!(
            got, single,
            "mismatch for workers={workers}, shuffle={shuffle}"
        );
    }
}
