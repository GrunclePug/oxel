//! Coats against published experiments and exact solutions.
use oxel_coat::{shapes::Mesh, *};
use oxel_soil::matter::coating::Stock;
use oxel_systems::math::{X, turn};
use std::{f64::consts::FRAC_PI_2, sync::Arc};

const G: f64 = 9.80665;
const MOON: f64 = 1.62;
/// Water at 15 °C as the laws have it, m²/s.
const THIN: f64 = 1.14e-6;
/// A surface that water wets all over, so that no drops hold on.
const WETTED: Base = Base {
    beads: 0.,
    ..Base::STEEL
};
const DAMP: Air = Air {
    wind: [0.; 3],
    celsius: 15.,
    humidity: 1.,
    sun: Sunshine::NONE,
    clouds: &[],
};

fn coat(mesh: &Mesh, pitch: f64, base: Base) -> Coat {
    Coat::new(
        Arc::new(Surface::new(&mesh.corners, &mesh.triangles, pitch)),
        base,
    )
}
/// Mean of something over the texels that are `there`, by their area.
fn mean(coat: &Coat, there: impl Fn([f32; 3]) -> bool, value: impl Fn(&Stock) -> f32) -> f64 {
    let (mut sum, mut area) = (0., 0.);
    for (i, spot) in coat.surface().spots.iter().enumerate() {
        if spot.area > 0. && there(spot.at) {
            sum += f64::from(spot.area * value(&coat.stock(i as u32)));
            area += f64::from(spot.area);
        }
    }
    sum / area
}
fn water(stock: &Stock) -> f32 {
    stock.kg[Stuff::Water as usize]
}

/// A film that drains off an upright plate is `sqrt(v z / (g t))` thick at a depth `z`
/// below the top after a time `t` (Jeffreys 1930, Proc. Camb. Phil. Soc. 26, 204).
#[test]
fn a_film_drains_as_jeffreys_has_it() {
    for (rate, gravity) in [(15., G), (60., G), (240., G), (60., MOON)] {
        // Its face looks along -Z and its long side stands upright.
        let mut c = coat(&Mesh::block([0.08, 0.02, 0.6], 0.1), 0.01, WETTED);
        c.spread(Stuff::Water, 0.4, 1., |p| p[1] > 0.009);
        let motion = Motion {
            turn: turn(X, FRAC_PI_2),
            pull: [0., -gravity, 0.],
            ..Motion::default()
        };
        let steps = (20. * rate) as usize;
        (0..steps).for_each(|_| c.step(&motion, &DAMP, 1. / rate, &mut vec![]));
        // Turned by a quarter, +Z looks down.
        for z in [0.15, 0.3, 0.45] {
            let there = |p: [f32; 3]| {
                p[1] > 0.009 && p[0].abs() < 0.02 && (f64::from(p[2]) + 0.3 - z).abs() < 0.02
            };
            let film = mean(&c, there, water) * 1e-3;
            let exact = (THIN * z / (gravity * 20.)).sqrt();
            println!(
                "{rate} Hz, {z} m down: {:.1} µm, exact {:.1}",
                film * 1e6,
                exact * 1e6
            );
            assert!(
                (film / exact - 1.).abs() < 0.12,
                "{film} m and not {exact} at {z} m, {rate} Hz"
            );
        }
    }
}

/// Tiles take turns with what flies through the air. A thing with fewer tiles than there
/// are turns gets as much for its size as a large one.
#[test]
fn rain_finds_the_smallest_thing() {
    let clouds = [Cloud {
        piece: 0.,
        ..Cloud::rain(20., [0.; 3], G)
    }];
    let air = Air {
        clouds: &clouds,
        ..DAMP
    };
    for rate in [15., 60., 240.] {
        let mut c = coat(&Mesh::block([0.04, 0.01, 0.04], 0.1), 0.01, Base::PAINT);
        let mut gone = vec![];
        let steps = (20. * rate) as usize;
        (0..steps).for_each(|_| c.step(&Motion::default(), &air, 1. / rate, &mut gone));
        let all = c.kg() + gone.iter().map(Piece::kg).sum::<f64>();
        let due = 20. / 3600. * 20. * 0.04 * 0.04;
        println!("{rate} Hz: {:.1} mg came, {:.1} due", 1e6 * all, 1e6 * due);
        assert!(
            (all / due - 1.).abs() < 0.1,
            "{all} and not {due} kg at {rate} Hz"
        );
    }
}

/// An even film on a turning disc stays even and thins as
/// `h0 / sqrt(1 + 4 w² h0² t / (3 v))` (Emslie, Bonner and Peck 1958, J. Appl. Phys.
/// 29, 858). The disc is the end of a drum, so nothing here knows about discs.
#[test]
fn a_film_spins_off_as_emslie_has_it() {
    for rate in [30., 240.] {
        let mut c = coat(&Mesh::drum(0.15, 0.02, 0.01), 0.01, WETTED);
        c.spread(Stuff::Water, 0.1, 1., |p| p[0] > 0.0099);
        let spin = 20.;
        let motion = Motion {
            spin: [spin, 0., 0.],
            pull: [0.; 3],
            ..Motion::default()
        };
        let steps = (4. * rate) as usize;
        (0..steps).for_each(|_| c.step(&motion, &DAMP, 1. / rate, &mut vec![]));
        let exact = 1e-4 / (1f64 + 4. * spin * spin * 1e-8 * 4. / (3. * THIN)).sqrt();
        for (from, to) in [(0.03, 0.06), (0.06, 0.09), (0.09, 0.12)] {
            let there = |p: [f32; 3]| p[0] > 0.0099 && (from..to).contains(&p[1].hypot(p[2]));
            let film = mean(&c, there, water) * 1e-3;
            println!(
                "{rate} Hz, {from} to {to} m: {:.1} µm, exact {:.1}",
                film * 1e6,
                exact * 1e6
            );
            assert!(
                (film / exact - 1.).abs() < 0.12,
                "{film} m and not {exact}, {rate} Hz"
            );
        }
    }
}

/// Mud flows down a slope until its weight along the slope is what it bears without
/// flowing: `h = strength / (density g sin)` (Coussot and others 1996, Phys. Rev. Lett.,
/// and long before them Bingham).
#[test]
fn mud_stops_on_a_slope_when_it_is_thin_enough() {
    let mut c = coat(&Mesh::block([0.1, 0.02, 0.6], 0.1), 0.01, Base::STEEL);
    // Slurry with 0.8 kg of water for each kg of soil, 20 mm thick.
    let there = |p: [f32; 3]| p[1] > 0.009;
    c.spread(Stuff::Mud, 17., 0.6, there);
    c.spread(Stuff::Water, 13.6, 1., there);
    let slope = 0.35;
    let motion = Motion {
        turn: turn(X, slope),
        ..Motion::default()
    };
    (0..60 * 60).for_each(|_| c.step(&motion, &DAMP, 1. / 60., &mut vec![]));
    let middle = |p: [f32; 3]| there(p) && p[2].abs() < 0.12 && p[0].abs() < 0.03;
    let mass = mean(&c, middle, Stock::mass);
    let bears = mean(&c, middle, |s| {
        s.state(&Base::STEEL, &Habits::default(), 15.).stays
    });
    let exact = bears / (G * slope.sin());
    println!("{mass:.2} kg/m² stay, {exact:.2} would just hold, {bears:.1} Pa");
    assert!(
        mass < 25. && mass / exact > 0.7 && mass / exact < 1.25,
        "{mass} and not {exact} kg/m²"
    );
}

/// What comes down on a plate is the rain rate times its area seen from above, and one
/// that drives through rain gets it from the front as well.
#[test]
fn rain_lands_on_what_faces_it() {
    let earth = Cloud::rain(20., [0.; 3], G);
    let falls = -earth.velocity[1];
    assert!((4.0..8.).contains(&falls), "rain falls at {falls} m/s");
    // As much comes down on the moon, but slower.
    let moon = Cloud::rain(20., [0.; 3], MOON);
    let slower = (MOON / G).sqrt();
    assert!((moon.velocity[1] / earth.velocity[1] - slower).abs() < 1e-9);
    assert!((moon.density * slower / earth.density - 1.).abs() < 1e-9);
    let clouds = [earth];
    let air = Air {
        clouds: &clouds,
        ..DAMP
    };
    let area = 0.5 * 0.4;
    let per_second = 20. / 3600. * area;
    for (velocity, front) in [(0., 0.), (20., 20. / falls * 0.02 / 0.4)] {
        // Held in place, so that nothing runs off while it is counted.
        let mut c = coat(&Mesh::block([0.5, 0.02, 0.4], 0.1), 0.01, Base::PAINT);
        let motion = Motion {
            velocity: [0., 0., velocity],
            ..Motion::default()
        };
        let mut gone = vec![];
        (0..600).for_each(|_| c.step(&motion, &air, 1. / 30., &mut gone));
        let all = c.kg() + gone.iter().map(Piece::kg).sum::<f64>();
        let due = 20. * per_second * (1. + front);
        println!("{velocity} m/s: {all:.4} kg came, {due:.4} due");
        assert!((all / due - 1.).abs() < 0.06, "{all} and not {due} kg");
    }
}
