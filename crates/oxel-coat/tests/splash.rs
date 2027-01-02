//! What flies against a thing stays there if it holds, and nothing of it gets lost.
use oxel_coat::{shapes::Mesh, *};
use oxel_systems::math::{dot, inverse, norm, scale, sub, turn};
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
        // Only on the side that it hit, and no farther from its way than it was wide.
        let own = |v| inverse(motion.turn, v);
        let way = own(sub(one.velocity, motion.velocity));
        let way = scale(way, 1. / norm(way));
        let hit = own(sub(one.at, motion.at));
        let surface = coat.surface().clone();
        for (i, spot) in surface.spots.iter().enumerate() {
            if coat.stock(i as u32).mass() > 0. {
                let off = sub(spot.at.map(f64::from), hit);
                let off = norm(sub(off, scale(way, dot(off, way))));
                assert!(
                    spot.out[0] > 0.9 && off < one.wide + surface.pitch,
                    "{spot:?}"
                );
            }
        }
        // And there it holds, but for a few crumbs.
        let mut gone = vec![];
        (0..60).for_each(|_| coat.step(&motion, &Air::default(), 1. / 60., &mut gone));
        let after = coat.by_stuff()[stuff as usize];
        assert!(after >= 0.9 * has[stuff as usize], "{after} kg of {has:?}");
    }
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
        ..Puff::default()
    };
    let still = Motion::default();
    let had = settle(&mut coat, &still, &puff, [0.01, 0., 0.01]);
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
    // It is there at once and shows a little later, on both sides.
    let mut gone = vec![];
    let thick = Puff {
        kg: kg.map(|v| 100. * v),
        ..puff
    };
    let mut all = got;
    for i in 0..3000 {
        if !(30..60).contains(&i) {
            all += settle(&mut coat, &still, &thick, [0.1, 0., 0.1])[Stuff::Dirt as usize];
        }
        coat.step(&still, &Air::default(), 1. / 60., &mut gone);
        if i == 59 {
            let surface = coat.surface().clone();
            for side in [1., -1.] {
                let there = surface.spots.iter().enumerate();
                let there = there.filter(|(_, s)| s.out[0] * side > 0.9);
                let on: f32 = there
                    .map(|(i, s)| coat.stock(i as u32).kg[2] * s.area)
                    .sum();
                assert!(f64::from(on) > 0.4 * all, "{on} kg of {all} on side {side}");
            }
        }
    }
    let left = coat.by_stuff()[Stuff::Dirt as usize] + gone.iter().map(Piece::kg).sum::<f64>();
    assert!((left - all).abs() < 1e-12, "{left} kg of {all}");
    let layer = coat.by_stuff()[Stuff::Dirt as usize] / area;
    println!("{:.1} g/m² in the end", 1e3 * layer);
    let most = f64::from(Habits::default().dusty(9.81));
    assert!((0.9 * most..1.2 * most).contains(&layer));
    // None of that falls off a door at rest.
    gone.clear();
    (0..60).for_each(|_| coat.step(&still, &Air::default(), 1. / 60., &mut gone));
    assert!(gone.iter().map(Piece::kg).sum::<f64>() < 0.1 * layer * area);
}

/// How much of the paint one no longer sees, as a share of an area.
fn hidden(coat: &Coat, there: impl Fn(&Spot) -> bool) -> f32 {
    let mut sums = [0f32; 2];
    for (i, spot) in coat.surface().spots.iter().enumerate() {
        if spot.area > 0. && there(spot) {
            let depth: f32 = coat.stock(i as u32).hides().iter().sum();
            sums[0] += spot.area * (1. - (-depth).exp());
            sums[1] += spot.area;
        }
    }
    sums[0] / sums[1]
}

/// Each gram of dust on a m² of glass takes 4.1 % of the light (Boyle, Flinchpaugh and
/// Hannigan 2015).
#[test]
fn a_little_dust_shows() {
    for (grams, takes) in [(1., 0.04), (10., 0.33)] {
        let mut coat = door();
        coat.spread(Stuff::Dirt, 1e-3 * grams, 0.5, |_| true);
        let seen = hidden(&coat, |_| true);
        println!("{grams} g/m² hide {:.1} %", 100. * seen);
        assert!(
            (seen - takes).abs() < 0.1 * takes,
            "{seen} for {grams} g/m²"
        );
    }
}

/// A single drop hitting between texels spreads its exact mass over overlapping cells
/// according to its real elliptical outline (including diagonal corners, not a `+` cross).
#[test]
fn single_drop_spreads_by_real_footprint_and_conserves_mass() {
    let mut coat = door();
    let surface = coat.surface().clone();
    // Single 1.5 cm wet mud drop hitting halfway between four 2 cm cells at a grazing 45° streak.
    let mut kg = [0.; STUFFS];
    kg[Stuff::Mud as usize] = 0.002;
    kg[Stuff::Water as usize] = 0.0009;
    let one = Lump {
        at: [0.02, 0.01, 0.01],
        velocity: [-2., 4., 4.],
        wide: 0.02,
        piece: 0.015,
        kg,
    };
    let rest = splash(&mut coat, &Motion::default(), &one, 0.1);
    let has = coat.by_stuff();
    for k in 0..STUFFS {
        assert!(
            (has[k] + rest[k] - one.kg[k]).abs() < 1e-12,
            "mass conservation broken on slot {k}: has={} rest={} in={}",
            has[k],
            rest[k],
            one.kg[k]
        );
    }
    let hit: Vec<(f64, f64, f64)> = surface
        .spots
        .iter()
        .enumerate()
        .filter(|(_, s)| s.out[0] > 0.9)
        .filter_map(|(i, s)| {
            let m = f64::from(coat.stock(i as u32).kg[Stuff::Mud as usize] * s.area);
            (m > 0.).then_some((f64::from(s.at[1]), f64::from(s.at[2]), m))
        })
        .collect();
    assert!(
        hit.len() >= 4,
        "a drop straddling cells must spread over overlapping cells, got only {} cells",
        hit.len()
    );
    // Diagonal streak (vy = vz) must produce strong positive Y-Z covariance, not an axis-aligned cross.
    let total: f64 = hit.iter().map(|(_, _, m)| m).sum();
    let mean_y = hit.iter().map(|(y, _, m)| y * m).sum::<f64>() / total;
    let mean_z = hit.iter().map(|(_, z, m)| z * m).sum::<f64>() / total;
    let var_y = hit
        .iter()
        .map(|(y, _, m)| (y - mean_y).powi(2) * m)
        .sum::<f64>()
        / total;
    let var_z = hit
        .iter()
        .map(|(_, z, m)| (z - mean_z).powi(2) * m)
        .sum::<f64>()
        / total;
    let cov_yz = hit
        .iter()
        .map(|(y, z, m)| (y - mean_y) * (z - mean_z) * m)
        .sum::<f64>()
        / total;
    let corr = cov_yz / (var_y * var_z).sqrt().max(1e-12);
    assert!(
        corr > 0.35,
        "diagonal grazing streak should align along its flight vector, not the grid (corr={corr:.3}, cells={})",
        hit.len()
    );
}

#[test]
fn mist_reaches_only_the_exposed_side_within_the_cloud() {
    let mut coat = door();
    let mut kg = [0.; STUFFS];
    kg[Stuff::Water as usize] = 1e-4;
    let puff = Puff {
        at: [0.055, -0.21, 0.],
        sigma: 0.031,
        wind: [-2., 0., 0.],
        kg,
    };
    let motion = Motion::default();
    let kept = settle(&mut coat, &motion, &puff, [0.01, 0., 0.02])[Stuff::Water as usize];
    assert!(kept > 0. && kept <= kg[Stuff::Water as usize]);
    let air = Air {
        humidity: 1.,
        ..Air::default()
    };
    let mut gone = vec![];
    for _ in 0..60 {
        coat.step(&motion, &air, 1. / 60., &mut gone);
    }
    let mut seen = 0.;
    for (i, spot) in coat.surface().spots.iter().enumerate() {
        let amount = coat.stock(i as u32).kg[Stuff::Water as usize];
        if amount == 0. {
            continue;
        }
        seen += f64::from(spot.area * amount);
        assert!(
            spot.out[0] > 0.9 && norm(sub(puff.at, spot.at.map(f64::from))) <= 3. * puff.sigma,
            "mist at {:?} reached {:?}",
            puff.at,
            spot.at
        );
    }
    assert!((seen - kept).abs() < 1e-10, "{seen} of {kept} kg");
}

/// Overlapping impacts on the same small patch push loose paste aside.
/// Both the material left in flight and that on the door are counted.
#[test]
fn repeated_impacts_leave_a_finite_cake_of_mud() {
    let mut coat = door();
    let drop = Lump {
        at: [0.02, 0., 0.],
        velocity: [-8., 0., 0.],
        wide: 0.035,
        ..lump(Stuff::Mud, 0.45)
    };
    let mut missed = [0.; STUFFS];
    for _ in 0..80 {
        let rest = splash(&mut coat, &Motion::default(), &drop, 0.1);
        for (sum, kg) in missed.iter_mut().zip(rest) {
            *sum += kg;
        }
    }
    let has = coat.by_stuff();
    for k in 0..STUFFS {
        assert!((has[k] + missed[k] - 80. * drop.kg[k]).abs() < 1e-10);
    }
    let thickest = (0..coat.surface().spots.len())
        .map(|i| coat.stock(i as u32).soil)
        .fold(0., f32::max);
    println!("deepest mud on the door {:.2} mm", thickest * 1e3);
    assert!((0.001..0.010).contains(&thickest));
    let water_per_kg = has[Stuff::Water as usize] / has[Stuff::Mud as usize];
    assert!((water_per_kg - 0.45).abs() < 0.01);
}
