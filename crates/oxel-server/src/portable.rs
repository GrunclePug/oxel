//! Test the public save and replica contracts from the consuming crate.
//! The codecs keep tests which require access to private wire types.
use oxel_ground::{Domain, Location, TestBed, systems::state};
use oxel_vehicle::{
    Vehicle, fleet,
    rigid::Parking,
    state::{decode, encode},
};
use std::io;

#[test]
fn exact_even_for_negative_zero_and_nan_payloads() -> io::Result<()> {
    let bits = [(-0_f64).to_bits(), 0x7ff8_0000_0000_0042];
    let mut row = state::encode(*b"TEST", 1, &bits.map(f64::from_bits))?;
    let read = |b: &[u8]| state::decode::<[f64; 2]>(*b"TEST", 1, b);
    assert_eq!(read(&row)?.map(f64::to_bits), bits);
    assert!(state::decode::<[f64; 2]>(*b"TEST", 2, &row).is_err());
    assert!(state::decode::<[f64; 2]>(*b"PEST", 1, &row).is_err());
    assert!((0..row.len()).all(|n| read(&row[..n]).is_err()));
    row.push(0);
    assert!(read(&row).is_err());
    row.pop();
    *row.last_mut().expect("payload") ^= 1;
    assert!(read(&row).is_err());
    Ok(())
}

#[test]
fn unknown_static_name_is_rejected_before_saving() {
    let mut build = fleet::pickup();
    std::sync::Arc::make_mut(&mut build).name = "Farm pickup";
    assert!(encode(&Vehicle::new(build), &Parking::default()).is_err());
}

#[test]
fn fleet_and_loaded_tread() -> io::Result<()> {
    let park = Parking::default();
    for build in fleet::all() {
        let mut v = Vehicle::new(build);
        v.velocity[0] = -0.;
        v.treads[0] = Some(Box::new(v.tread(0).clone()));
        let tread = v.treads[0].as_mut().unwrap();
        tread.cells[100].mineral_kg[2] = 0.03125;
        tread.cells[101].water_kg = -0.;
        tread.cells[101].depth_m = -0.;
        tread.cells[102].snow_kg = 0.5;
        tread.cells[102].snow_density = 350.;
        tread.cells[102].snow_temperature = -2.;
        tread.revision = 9;
        tread.sector_revision[0] = 9;
        v.wheels[0].cargo.mineral_kg[2] = 0.03125;
        let bytes = encode(&v, &park)?;
        let (w, parked) = decode(&bytes)?;
        assert_eq!(w.moulds, v.moulds);
        assert_eq!(
            state::encode(*b"FULL", 1, &v)?,
            state::encode(*b"FULL", 1, &w)?
        );
        assert_eq!(encode(&w, &parked)?, bytes);
        v.wheels.pop();
        assert!(encode(&v, &park).is_err());
    }
    Ok(())
}

#[test]
fn edits_across_a_tile_boundary_arrive_together() {
    let mut world = Domain::new_empty(TestBed::default());
    let keys = [[-1, 0], [0, 0]];
    let mut cells = keys.map(|k| (k, world.physics_cell(k)));
    cells[0].1.asphalt = 0.5;
    cells[1].1.asphalt = 1.;
    assert!(world.replace_cells(&cells));
    for &(k, c) in &cells {
        assert_eq!(world.physics_cell(k), c);
    }
    cells[0].1.asphalt = 0.;
    cells[1].1.env.water.depth = f64::NAN;
    assert!(!world.replace_cells(&cells));
    assert_eq!(world.physics_cell(keys[0]).asphalt, 0.5);
}

#[test]
fn imported_load_fades_without_another_wheel() {
    let mut world = Domain::new_empty(TestBed {
        material: oxel_ground::Material::Dirt,
        depth: 0.5,
        ..TestBed::default()
    });
    let at = Location::at_cell(0, 0);
    world.step_empty(1. / 60., at);
    let mut cell = world.physics_cell(at.cell);
    assert!(cell.layer.loose_depth() > 0.);
    cell.layer.confinement = 50_000.;
    assert!(world.replace_cells(&[(at.cell, cell)]));
    assert_eq!(world.physics_cell(at.cell), cell);
    for _ in 0..30 {
        world.step_empty(1. / 60., at);
    }
    let load = world.physics_cell(at.cell).layer.confinement;
    assert!((0.0..cell.layer.confinement).contains(&load), "{load}");
}
