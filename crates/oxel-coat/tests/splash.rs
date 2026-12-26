//! What flies against a thing stays there if it holds, and nothing of it gets lost.
use oxel_coat::{shapes::Mesh, *};
use oxel_systems::math::turn;
use std::sync::Arc;

fn door() -> Coat {
    let mesh = Mesh::block([0.04, 0.8, 1.2], 0.2);
    let surface = Surface::new(&mesh.corners, &mesh.triangles, 0.02);
    Coat::new(Arc::new(surface), Base::PAINT)
}
fn lump(stuff: Stuff, water: f64) -> Lump {
    let mut kg = [0.; STUFFS];
    kg[stuff as usize] = 0.02;
    kg[Stuff::Water as usize] = 0.02 * water;
    Lump {
        // A little inside, since the solid shape is coarser.
        at: [5.01, 1.1, 3.2],
        velocity: [-6., 2., 0.],
        wide: 0.12,
        piece: 0.01,
        kg,
    }
}

#[test]
fn wet_mud_stays_where_it_hits_and_dry_sand_does_not() {
    let motion = Motion {
        at: [5., 1., 3.],
        turn: turn([0., 1., 0.], 0.1),
        velocity: [0., 0., 8.],
        ..Motion::default()
    };
    for (stuff, water, stays) in [
        (Stuff::Mud, 0.45, 0.98..1.001),
        (Stuff::Dirt, 0., 0.0001..0.05),
        (Stuff::Sand, 0., 0.0..1e-9),
    ] {
        let mut coat = door();
        let one = lump(stuff, water);
        let rest = splash(&mut coat, &motion, &one, 0.1);
        let has = coat.by_stuff();
        for k in 0..STUFFS {
            assert!(
                (has[k] + rest[k] - one.kg[k]).abs() < 1e-12,
                "{stuff:?}: {} kg and {}",
                has[k],
                rest[k]
            );
        }
        let share = has[stuff as usize] / one.kg[stuff as usize];
        println!("{stuff:?}: {:.2} % stays", 100. * share);
        assert!(stays.contains(&share), "{share} of the {stuff:?}");
        // Only on the side that it hit, and near that place.
        let surface = coat.surface().clone();
        for (i, spot) in surface.spots.iter().enumerate() {
            if coat.stock(i as u32).mass() > 0. {
                let off = (spot.at[1] - 0.1).hypot(spot.at[2] - 0.2);
                assert!(spot.out[0] > 0.9 && off < 0.2, "{spot:?}");
            }
        }
        // And there it holds, but for a few crumbs.
        let mut gone = vec![];
        (0..60).for_each(|_| coat.step(&motion, &Air::default(), 1. / 60., &mut gone));
        let after = coat.by_stuff()[stuff as usize];
        assert!(after >= 0.9 * has[stuff as usize], "{after} kg of {has:?}");
    }
}

/// A crowd of crumbs leaves many splats with clean paint between them, thin ones, and
/// not one cake.
#[test]
fn crumbs_leave_spatter() {
    let mesh = Mesh::block([0.04, 0.8, 1.2], 0.2);
    let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.01));
    let mut coat = Coat::new(surface.clone(), Base::PAINT);
    let one = Lump {
        at: [0.02, 0., 0.],
        wide: 0.6,
        ..lump(Stuff::Mud, 0.45)
    };
    let rest = splash(&mut coat, &Motion::default(), &one, 0.1);
    assert!(rest.iter().sum::<f64>() < 0.1 * one.kg.iter().sum::<f64>());
    let (mut covers, mut thick, mut rows) = (0., 0f32, vec![[b'.'; 60]; 40]);
    for (i, s) in surface
        .spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.out[0] > 0.9)
    {
        let deep = coat.stock(i as u32).soil;
        if deep > 1e-5 {
            covers += s.area;
            thick = thick.max(deep);
            let [y, z] = [(s.at[1] + 0.2) / 0.01, (s.at[2] + 0.3) / 0.01];
            if (0. ..40.).contains(&y) && (0. ..60.).contains(&z) {
                rows[y as usize][z as usize] = b'#';
            }
        }
    }
    rows.iter()
        .for_each(|r| println!("{}", String::from_utf8_lossy(r)));
    println!(
        "{:.0} cm² covered, {:.1} mm at most",
        1e4 * covers,
        1e3 * thick
    );
    assert!((0.01..0.12).contains(&covers) && thick < 0.004);
}

/// A piece that a coarse box has stopped behind the back of the door does not come through.
#[test]
fn nothing_goes_through() {
    let mut coat = door();
    let behind = Lump {
        at: [-0.05, 0., 0.],
        velocity: [6., 0., 0.],
        ..lump(Stuff::Mud, 0.45)
    };
    let rest = splash(&mut coat, &Motion::default(), &behind, 0.1);
    assert!(rest[Stuff::Mud as usize] < 1e-6);
    let surface = coat.surface().clone();
    let front = surface.spots.iter().enumerate();
    let front = front.filter(|(_, s)| s.out[0] > 0.5);
    assert!(front.map(|(i, _)| coat.stock(i as u32).mass()).sum::<f32>() == 0.);
    // Far away it hits nothing.
    let far = Lump {
        at: [3., 0., 0.],
        ..behind
    };
    assert_eq!(splash(&mut coat, &Motion::default(), &far, 0.1), far.kg);
}

/// Driving in dust makes a thing dusty on all sides, by what floats close to it, until no
/// more clings. Mist wets it.
#[test]
fn dust_settles_on_all_sides() {
    let mut coat = door();
    let mut kg = [0.; STUFFS];
    kg[Stuff::Dirt as usize] = 1e-3;
    let puff = Puff {
        at: [0.2, 0., 0.],
        sigma: 1.,
        kg,
    };
    let still = Motion::default();
    let had = settle(&mut coat, &still, &puff, [0.01, 0.]);
    let area: f64 = coat.surface().spots.iter().map(|s| f64::from(s.area)).sum();
    // As much as is in the first centimetre of the air beside it.
    let due = 1e-3 * 0.01 * area / 15.75;
    let got = coat.by_stuff()[Stuff::Dirt as usize];
    println!(
        "{:.3} mg, at the middle of the cloud it would be {:.3}",
        1e6 * got,
        1e6 * due
    );
    assert!((0.75..1.).contains(&(got / due)) && (got - had[Stuff::Dirt as usize]).abs() < 1e-15);
    let surface = coat.surface().clone();
    for side in [1., -1.] {
        let there = surface.spots.iter().enumerate();
        let there = there.filter(|(_, s)| s.out[0] * side > 0.9);
        let on: f32 = there
            .map(|(i, s)| coat.stock(i as u32).kg[2] * s.area)
            .sum();
        assert!(f64::from(on) > 0.4 * got, "{on} kg on side {side}");
    }
    for _ in 0..3000 {
        settle(
            &mut coat,
            &still,
            &Puff {
                kg: kg.map(|v| 100. * v),
                ..puff
            },
            [0.1, 0.],
        );
    }
    let layer = coat.by_stuff()[Stuff::Dirt as usize] / area;
    println!("{:.1} g/m² in the end", 1e3 * layer);
    let most = f64::from(Habits::default().dusty());
    assert!((0.9 * most..1.2 * most).contains(&layer));
    // None of that falls off a door at rest.
    let mut gone = vec![];
    (0..60).for_each(|_| coat.step(&still, &Air::default(), 1. / 60., &mut gone));
    assert!(gone.iter().map(Piece::kg).sum::<f64>() < 0.1 * layer * area);
}
