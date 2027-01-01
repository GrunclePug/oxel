//! Run with --features work --test pickup_work -- --nocapture. This
//! binary owns its counters, including the worker threads of the domain.
use oxel_ground::divide::{Divide, Scenario};
use oxel_ground::{Controls, Domain, Material, TestBed};
use oxel_vehicle::work::*;

fn take() -> [u64; 10] {
    [
        &HEIGHTS,
        &CELLS,
        &SAMPLES,
        &PLATES,
        &NORMAL_STEPS,
        &PATCH_STEPS,
        &STENCIL,
        &PRESS,
        &BEDS,
        &AIR_CORNERS,
    ]
    .map(Count::take)
}

#[test]
fn work_per_wheel() {
    println!(
        "per wheel per tick: heights, fresh cells, full surfaces, plates, normal iterations, patch passes, stencil cells, pressure visits, bed probes, airborne corners"
    );
    // Loose bounds allow for different cache slots, workers and maths
    // libraries. Both the normal solve and footprint bounds must hold.
    for (name, limits) in [
        (
            "road",
            [1850., 300., 32., 18., 1750., 110., 210., 175., 10., 80.],
        ),
        (
            "mud",
            [2100., 310., 39., 20., 1900., 130., 260., 210., 11., 80.],
        ),
        (
            "snow",
            [950., 300., 20., 0., 500., 80., 210., 190., 0., 80.],
        ),
        ("parked", [0.; 10]),
    ] {
        let mut world = match name {
            "road" => Domain::new_with_pickup(Divide::new(Scenario::ProvingGround, 42)),
            "mud" => Domain::on_test_bed(TestBed {
                material: Material::Mud,
                depth: 0.4,
                moisture: 0.7,
                ..Default::default()
            }),
            "snow" => Domain::on_test_bed(TestBed {
                material: Material::Snow,
                depth: 0.16,
                snow_density: 240.,
                ..Default::default()
            }),
            _ => Domain::on_test_bed(TestBed {
                material: Material::Asphalt,
                ..Default::default()
            }),
        };
        let parked = name == "parked";
        let start = world.pose().position;
        let input = Controls {
            throttle: if parked { 0. } else { 0.65 },
            brake: parked,
            ..Controls::default()
        };
        let warm = if parked { 120 } else { 60 };
        for tick in 0..warm + 180 {
            if tick == warm {
                take();
            }
            world.step(1. / 60., input);
        }
        let counts = take().map(|n| n as f64 / (4. * 180.));
        let distance = world.pose().position.relative_to(start)[2];
        println!("{name} {distance:.6} m {counts:.2?}");
        assert!(
            counts.iter().zip(limits).all(|(&n, cap)| n <= cap),
            "{name} {counts:?} exceeds {limits:?}"
        );
        assert_eq!(world.diagnostics().pickup_asleep, parked);
        if !parked {
            // Include a bogged truck spinning its wheels under load.
            assert!(distance > if name == "mud" { 0.1 } else { 10. });
            assert!(counts[1] > 0. && counts[4] > 0. && counts[5] > 0. && counts[7] > 0.);
        }
    }

    let mut world = Domain::on_test_bed(TestBed::default());
    world.roll_over(0., 3.);
    take();
    world.step(1. / 60., Controls::default());
    let counts = take();
    assert_eq!(counts[0], 0, "loaded queries in free fall: {counts:?}");
    assert_eq!(counts[5], 0);
    // Four substeps on each of four wheels. At this height and speed
    // the box with its bilinear halo fits inside 9 by 9 cell centres.
    println!("free fall, {} corners per wheel", counts[9] / 4);
    assert!((1..=4 * 4 * 9 * 9).contains(&counts[9]), "{counts:?}");
}
