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

/// What comes in low leaves long marks along its way, in a long patch, and what comes
/// straight round ones.
#[test]
fn spatter_shows_where_it_came_from() {
    let mesh = Mesh::block([0.04, 1.6, 2.4], 0.4);
    let surface = Arc::new(Surface::new(&mesh.corners, &mesh.triangles, 0.01));
    for (velocity, long) in [([-6., 0., 0.], 0.8..1.25), ([-2., 0., 5.7], 1.8..4.)] {
        // How far the mud lies from its middle along the way and across, over many throws.
        let mut far = [0f64; 2];
        for n in 0..40 {
            let mut coat = Coat::new(surface.clone(), Base::PAINT);
            let one = Lump {
                at: [0.02, 0.01 * f64::from(n % 7), 0.013 * f64::from(n)],
                velocity,
                wide: 0.2,
                ..lump(Stuff::Mud, 0.45)
            };
            splash(&mut coat, &Motion::default(), &one, 0.1);
            let kg: Vec<_> = surface
                .spots
                .iter()
                .enumerate()
                .map(|(i, s)| (s, f64::from(coat.stock(i as u32).mass() * s.area)))
                .filter(|(_, kg)| *kg > 0.)
                .collect();
            let all: f64 = kg.iter().map(|(_, kg)| kg).sum();
            for (k, far) in far.iter_mut().enumerate() {
                let at = |s: &Spot| f64::from(s.at[2 - k]);
                let middle = kg.iter().map(|(s, kg)| kg * at(s)).sum::<f64>() / all;
                *far += kg
                    .iter()
                    .map(|(s, kg)| kg * (at(s) - middle).powi(2))
                    .sum::<f64>()
                    / all;
            }
        }
        let share = (far[0] / far[1]).sqrt();
        println!("{velocity:?} m/s: {share:.2} times as long as wide");
        assert!(long.contains(&share), "{share}");
    }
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

/// The same mud covers more if it comes as many small clods than as one large one.
#[test]
fn many_small_clods_cover_more_than_one() {
    let covers = |piece: f64| {
        let mut coat = door();
        let one = Lump {
            wide: 0.5,
            piece,
            at: [0.02, 0., 0.],
            velocity: [-8., 0., 0.],
            ..lump(Stuff::Mud, 0.45)
        };
        splash(&mut coat, &Motion::default(), &one, 0.1);
        hidden(&coat, |s| s.out[0] > 0.9)
    };
    let [one, many] = [0.03, 0.003].map(covers);
    println!("one hides {:.1} % and many {:.1}", 100. * one, 100. * many);
    assert!(many > 3. * one, "{many} against {one}");
}

/// Air goes round and round behind what drives. Dust that wheels raise low down comes to
/// all of the back, and hardly to the front.
#[test]
fn dust_from_below_comes_to_all_of_the_back() {
    let mesh = Mesh::block([1.8, 1.2, 4.], 0.4);
    let surface = Surface::new(&mesh.corners, &mesh.triangles, 0.04);
    let mut coat = Coat::new(Arc::new(surface), Base::PAINT);
    let drives = Motion {
        velocity: [0., 0., 13.],
        ..Motion::default()
    };
    let mut kg = [0.; STUFFS];
    kg[Stuff::Dirt as usize] = 0.02;
    let mut gone = vec![];
    for i in 0..1200 {
        let puff = Puff {
            at: [if i % 2 == 0 { 0.7 } else { -0.7 }, -0.8, -2.6],
            sigma: 0.25,
            kg,
            wind: [0.; 3],
        };
        settle(&mut coat, &drives, &puff, [0.002, 0., 0.002]);
        coat.step(&drives, &Air::default(), 1. / 60., &mut gone);
    }
    let on = |z: f32, y: [f32; 2]| {
        hidden(&coat, |s| {
            s.out[2] * z > 0.9 && (y[0]..y[1]).contains(&s.at[1])
        })
    };
    let [low, high, front] = [
        on(-1., [-0.6, -0.2]),
        on(-1., [0.2, 0.6]),
        on(1., [-0.6, 0.6]),
    ];
    println!("low {low:.3}, high {high:.3}, in front {front:.3}");
    assert!(high > 0.02 && high > 0.5 * low, "{high} above {low}");
    assert!(front < 0.1 * high, "{front} in front of {high}");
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
