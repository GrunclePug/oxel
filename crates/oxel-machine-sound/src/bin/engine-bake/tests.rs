use super::*;
use gas::{ATM, Gas};

#[test]
fn a_closed_pair_conserves_mass_and_energy_even_when_flow_reverses() {
    let mut a = Gas::new(0.0005, 4. * ATM, 900.);
    let mut b = Gas::new(0.001, ATM, 400.);
    let mass = a.mass + b.mass;
    let energy = a.energy + b.energy;
    let moved = b.flow(&mut a, 0.001, 1. / dyno::RATE as f64);
    assert!(moved < 0.);
    assert!(a.pressure() < 4. * ATM && b.pressure() > ATM);
    a.flow(&mut b, 0.001, 1.);
    assert!((a.pressure() - b.pressure()).abs() < 1e-8);
    assert!((a.mass + b.mass - mass).abs() < 1e-15);
    assert!((a.energy + b.energy - energy).abs() < 1e-10);
}
