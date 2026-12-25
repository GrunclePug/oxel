//! Loose material that has left must not keep a slope or a tile awake.
use terrain_soil::native::*;

fn face(dx: f64) -> Face {
    Face {
        normal: [1., 0.],
        length: dx,
        distance: dx,
    }
}

/// One step of a donor on a 45 degree rock face into the cell below.
fn slide(film: f64) -> (Layer, Layer) {
    let (dt, dx) = (1. / 240., 0.140625);
    let mut cell = Layer {
        soil: [0., film, 0., 0.],
        velocity: [0.2, 0.],
        moisture: 0.9,
        ..Default::default()
    };
    let mut below = Layer {
        bed: -dx,
        ..Default::default()
    };
    let f = flux(&cell, &below, face(dx), dt);
    assert!(f.volume > 0.);
    let mut d = Change::default();
    d.outgoing = f.volume;
    let mut r = Change::default();
    let scale = d.factor(&cell, dx * dx);
    exchange(&cell, &below, f, scale, &mut d, &mut r);
    advance(&mut cell, dx * dx, dt, d);
    advance(&mut below, dx * dx, dt, r);
    (cell, below)
}

#[test]
fn a_dusting_lodges_in_the_hollows_of_a_steep_face() {
    for film in [1e-20, 1e-12, 1e-7, 5e-5] {
        let (cell, below) = slide(film);
        assert_eq!(cell.loose_depth(), film);
        assert_eq!(cell.velocity, [0.; 2]);
        assert_eq!(below.loose_depth(), 0.);
    }
}

#[test]
fn the_last_grain_above_the_dusting_leaves_in_one_step() {
    let film = 1.03e-4;
    let (cell, below) = slide(film);
    assert!((cell.loose_depth() - 1e-4).abs() < 1e-12, "{cell:?}");
    assert_eq!(cell.velocity, [0.; 2]);
    assert!((cell.loose_depth() + below.loose_depth() - film).abs() < 1e-15);
}

#[test]
fn a_real_layer_still_drains_only_through_its_face_flux() {
    let (cell, below) = slide(0.05);
    assert!(cell.loose_depth() > 0.04);
    assert!(below.loose_depth() > 0.);
    assert!((cell.loose_depth() + below.loose_depth() - 0.05).abs() < 1e-12);
}

#[test]
fn an_empty_cell_keeps_no_velocity() {
    let mut cell = Layer {
        velocity: [-3.9, 0.98],
        moisture: 0.89,
        ..Default::default()
    };
    advance(&mut cell, 0.02, 1. / 240., Change::default());
    assert_eq!(cell.velocity, [0.; 2]);
}
