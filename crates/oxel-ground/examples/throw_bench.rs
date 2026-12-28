//! Drive the pickup over uniform beds and print what its tyres throw up, and
//! the trail of dust or powder snow that hangs behind it.
//! `cargo run --release -p oxel-ground --example throw_bench [bed filter]`
//! Keep a memory cap on it, as for `drive_bench`.
use oxel_ground::{Column, Controls, Domain, Material, TestBed};
use std::f64::consts::PI;

const DT: f64 = 1. / 60.;

/// What left the tyres in all, in litres, and moments of its directions. Up
/// is seen from the ground, outward from the truck, as films show them.
#[derive(Default)]
struct Thrown {
    litres: f64,
    fine: f64,
    up: f64,
    out: f64,
    speed: f64,
    top: f64,
    metres: f64,
}

fn forward([x, y, z, w]: [f64; 4]) -> [f64; 3] {
    [
        2. * (x * z + w * y),
        2. * (y * z - w * x),
        1. - 2. * (x * x + y * y),
    ]
}

/// Drive at `speed`, or flat out from rest without one, and add up every
/// parcel in the tick of its launch.
fn drive(bed: TestBed, speed: Option<f64>) -> Thrown {
    let mut d = Domain::on_test_bed(bed);
    let mut sum = Thrown::default();
    let warm = speed.map_or(60, |v| 240 + (60. * v) as usize);
    for t in 0..warm + 120 {
        let p = d.pose();
        let ahead = forward(p.orientation);
        let now: f64 = ahead.iter().zip(p.velocity).map(|(a, b)| a * b).sum();
        let throttle = match speed {
            Some(v) => (0.6 * (v - now) + 0.15).clamp(-1., 1.),
            None => f64::from(u8::from(t >= warm)),
        };
        d.step(
            DT,
            Controls {
                throttle,
                ..Default::default()
            },
        );
        if t < warm {
            continue;
        }
        sum.metres += now * DT;
        for q in d.particles() {
            if q.haze || f64::from(q.age_s) > DT * 1.001 {
                continue;
            }
            let litres = 4000. / 3. * PI * f64::from(q.radius).powi(3);
            let [x, y, z] = q.velocity;
            let flat = x.hypot(z);
            let size = if q.water {
                q.drop_diameter
            } else {
                2. * q.solid_radius
            };
            sum.litres += litres;
            sum.fine += litres * f64::from(u8::from(size < 0.001));
            sum.up += litres * y.atan2(flat).to_degrees();
            sum.out += litres * x.abs().atan2((z - now).abs()).to_degrees();
            sum.speed += litres * flat.hypot(y);
            sum.top = sum.top.max(y.max(0.).powi(2) / (2. * 9.81));
        }
    }
    sum
}

/// The trail 10 to 30 m behind a truck that drives at 16 m/s without wind.
fn trail(mut d: Domain) -> String {
    for _ in 0..720 {
        let throttle = (0.6 * (16. - d.pose().velocity[2]) + 0.15).clamp(-1., 1.);
        d.step(
            DT,
            Controls {
                throttle,
                ..Default::default()
            },
        );
    }
    let truck = d.pose().position;
    // Shade in m², and its first and second moments upward and across.
    let mut sum = [0.; 5];
    for q in d.particles().iter().filter(|q| q.haze) {
        let [x, y, z] = q.position.relative_to(truck);
        if !(-30. ..-10.).contains(&z) {
            continue;
        }
        let y = y + truck.local[1] - d.sample(q.position).height;
        let shade = 2. * PI * f64::from(q.radius).powi(3) / f64::from(q.drop_diameter);
        let s2 = f64::from(q.scatter).powi(2);
        for (s, v) in sum.iter_mut().zip([1., y, y * y + s2, x, x * x + s2]) {
            *s += shade * v;
        }
    }
    let [shade, y, yy, x, xx] = sum;
    let [high, wide] = [y / shade, x / shade];
    let [tall, broad] = [yy / shade - high * high, xx / shade - wide * wide].map(f64::sqrt);
    // A ray across the middle of the trail.
    let depth = shade / 20. / (tall * (2. * PI).sqrt());
    format!(
        "{:.2} | {:.1} | {:.1} | {depth:.2}",
        shade / 20.,
        high + 1.65 * tall,
        4.3 * broad
    )
}

/// Dry ground for `trail`: loose, or packed as a road.
fn ground(soil: [f64; 4], compaction: f64) -> Domain {
    Domain::new_with_pickup(move |_: [f64; 2]| Column {
        soil,
        compaction,
        moisture: 0.05,
        ..Default::default()
    })
}

fn main() {
    let filter = std::env::args().nth(1).unwrap_or_default();
    let bed = |material, depth, moisture, snow_density, water| TestBed {
        material,
        depth,
        moisture,
        snow_density,
        water,
        step_z: f64::INFINITY,
        ..Default::default()
    };
    let beds = [
        ("6 mm of water", bed(Material::Asphalt, 0., 0., 0., 0.006)),
        ("60 mm of water", bed(Material::Asphalt, 0., 0., 0., 0.06)),
        ("wet mud", bed(Material::Mud, 0.8, 0.9, 0., 0.)),
        ("moist dirt", bed(Material::Dirt, 0.5, 0.35, 0., 0.)),
        ("dry sand", bed(Material::Sand, 0.6, 0.03, 0., 0.)),
        ("gravel", bed(Material::Gravel, 0.25, 0.1, 0., 0.)),
        ("fresh snow", bed(Material::Snow, 0.3, 0., 100., 0.)),
    ];
    println!(
        "bed | drive | metres | litres per metre | below 1 mm | up deg | outward deg | m/s | highest m"
    );
    for (name, bed) in beds.into_iter().filter(|b| b.0.contains(&filter)) {
        for speed in [Some(0.7), Some(1.5), Some(5.), Some(10.), Some(20.), None] {
            let s = drive(bed, speed);
            let mean = |v: f64| v / s.litres.max(1e-12);
            let how = speed.map_or("flat out".to_owned(), |v| format!("{v} m/s"));
            println!(
                "{name} | {how} | {:.1} | {:.3} | {:.0} % | {:.0} | {:.0} | {:.1} | {:.1}",
                s.metres,
                s.litres / s.metres.max(0.1),
                100. * mean(s.fine),
                mean(s.up),
                mean(s.out),
                mean(s.speed),
                s.top,
            );
        }
    }
    println!("trail | shade in m2 per metre | m high | m wide | depth across");
    let snow = |depth| Domain::on_test_bed(bed(Material::Snow, depth, 0., 120., 0.));
    for (name, world) in [
        ("packed dirt", ground([0., 0., 0.5, 0.], 1.)),
        ("loose dirt", ground([0., 0., 0.5, 0.], 0.)),
        ("loose gravel", ground([0.5, 0., 0., 0.], 0.)),
        ("loose sand", ground([0., 0.5, 0., 0.], 0.)),
        ("3 cm of fresh snow", snow(0.03)),
        ("8 cm of fresh snow", snow(0.08)),
    ] {
        if name.contains(&filter) || filter == "trail" {
            println!("{name} | {}", trail(world));
        }
    }
}
