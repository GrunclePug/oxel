use super::*;

/// Trade winds near Barbados as measured in 1969: the case BOMEX, on which groups
/// compared their models (Siebesma and others 2003). The numbers are those of
/// AtmosphericProfilesLibrary.jl, which has them from there.
fn trades(shape: &Shape) -> Drive {
    let line = |points: &[(f64, f64)], z: f64| {
        let i = points
            .partition_point(|p| p.0 < z)
            .clamp(1, points.len() - 1);
        let ((a, x), (b, y)) = (points[i - 1], points[i]);
        x + (y - x) * ((z - a) / (b - a)).clamp(0., 1.)
    };
    let along = |points: &[(f64, f64)]| -> Vec<f64> {
        shape.middles().iter().map(|z| line(points, *z)).collect()
    };
    let day = 86_400.;
    let east = along(&[(0., -8.75), (700., -8.75), (3000., -4.61)]);
    let cools = along(&[(0., -2. / day), (1500., -2. / day), (3000., 0.), (9e3, 0.)]);
    let dries = along(&[(0., -1.2e-8), (300., -1.2e-8), (500., 0.), (9e3, 0.)]);
    Drive {
        pressure: 101_500.,
        gravity: STANDARD_GRAVITY,
        heat: along(&[
            (0., 298.7),
            (520., 298.7),
            (1480., 302.4),
            (2000., 308.2),
            (3000., 311.85),
        ]),
        water: along(&[
            (0., 17e-3),
            (520., 16.3e-3),
            (1480., 10.7e-3),
            (2000., 4.2e-3),
            (3000., 3e-3),
        ]),
        wind: east.into_iter().map(|u| [u + 8., 0.]).collect(),
        swing: vec![],
        showers: 0.,
        renews: f64::INFINITY,
        warms: 8e-3,
        wets: 5.2e-5,
        drag: 0.28 * 0.28 / (8.75 * 8.75),
        ground: [8., 0.],
        sinks: along(&[(0., 0.), (1500., -0.0065), (2100., 0.), (9e3, 0.)]),
        gains: cools.into_iter().zip(dries).map(|(a, b)| [a, b]).collect(),
        shines: false,
    }
}
fn even(shape: &Shape) -> Drive {
    Drive {
        pressure: 1e5,
        heat: shape.middles().iter().map(|z| 290. + 0.004 * z).collect(),
        water: shape
            .middles()
            .iter()
            .map(|z| 8e-3 * (-z / 2500.).exp())
            .collect(),
        renews: f64::INFINITY,
        ..Drive::default()
    }
}
const SMALL: Shape = Shape {
    side: 32,
    levels: 32,
    cell: 100.,
    first: 80.,
    grows: 1.,
};
fn all(air: &Billows, of: impl Fn(&Cell) -> f32) -> f64 {
    let area = air.shape.side * air.shape.side;
    let level = |(level, still): (&[Cell], &Still)| {
        let sum: f64 = level.iter().map(|c| f64::from(of(c))).sum();
        sum * f64::from(still.density * still.thick) / area as f64
    };
    air.air.chunks(area).zip(&air.still).map(level).sum()
}
/// A cloud of its own in calm air, 800 m wide, 1200 m up.
fn puff() -> Billows {
    let mut air = Billows::new(SMALL, even(&SMALL));
    for (i, cell) in air.air.iter_mut().enumerate() {
        let k = i / 1024;
        let at = [
            (i % 32) as f32 - 15.5,
            (i / 32 % 32) as f32 - 15.5,
            k as f32 - 15.,
        ];
        cell[HEAT] = 290. + 0.004 * 80. * (k as f32 + 0.5);
        if at.iter().map(|a| a * a).sum::<f32>() < 16. {
            cell[WATER] = air.still[k].full + 1e-3;
        }
        cell[DROPS] = air.still[k].drops(cell[HEAT], cell[WATER]);
    }
    air
}

#[test]
fn drops_leave_air_that_is_just_full() {
    let air = Billows::new(SMALL, even(&SMALL));
    for k in [0, 12, 31] {
        let still = &air.still[k];
        let heat = still.t / still.exner + 1.5;
        let drops = still.drops(heat, still.full + 3e-3);
        // Where the drops are, the air is warmer by what they gave off, and full.
        let pressure = 100. * f64::from(still.pressure);
        let t = (heat + still.warms * drops) * still.exner;
        let holds = saturated(f64::from(t), pressure);
        let left = f64::from(still.full + 3e-3 - drops);
        assert!(
            (left / holds - 1.).abs() < 0.02,
            "level {k}: {left} {holds}"
        );
    }
}

/// Rain falls as the root of gravity (as large drops do), and a warm place is pushed up
/// in proportion to it.
#[test]
fn a_smaller_planet_has_slower_rain_and_slower_clouds() {
    let after = |gravity: f64| {
        let drive = Drive {
            gravity,
            ..even(&SMALL)
        };
        let mut air = Billows::new(SMALL, drive);
        let (area, high) = (32 * 32, 20);
        for cell in &mut air.air[high * area..(high + 1) * area] {
            cell[RAIN] = 1e-3;
        }
        air.air[high * area][HEAT] += 1.;
        let mut lifted = Billows {
            air: air.air.clone(),
            ..Billows::new(SMALL, air.drive.clone())
        };
        lifted.lift(1.);
        // Nothing dries up on the way.
        let still = air.still[high];
        air.still
            .iter_mut()
            .for_each(|s| (s.full, s.steep) = (1e-9, 0.));
        air.air.iter_mut().for_each(|c| c[WATER] = 1e-9);
        air.fall(1.);
        let left = air.air[high * area + 1][RAIN];
        let speed = f64::from(1e-3 / left - 1.) * f64::from(still.thick);
        (speed, f64::from(lifted.air[high * area][UP]))
    };
    let ((earth, up), (moon, slowly)) = (after(STANDARD_GRAVITY), after(1.62));
    let share = 1.62 / STANDARD_GRAVITY;
    assert!((3.0..12.).contains(&earth), "{earth} m/s");
    assert!(
        (moon / earth / share.sqrt() - 1.).abs() < 0.05,
        "{moon} of {earth} m/s"
    );
    assert!(
        (slowly / up / share - 1.).abs() < 1e-3,
        "{slowly} of {up} m/s"
    );
}

/// As much air comes into each cell as goes out of it.
#[test]
fn nothing_piles_up() {
    let mut air = puff();
    (0..10).for_each(|_| air.step(10., &[]));
    let (n, flows) = (SMALL.side, &air.flows);
    let at = |i: usize, j: usize, k: usize| SMALL.index([i % n, j % n, k]);
    let (mut most, mut worst) = (0f32, 0f32);
    for (k, still) in air.still.iter().enumerate() {
        for (i, j) in (0..n).flat_map(|i| (0..n).map(move |j| (i, j))) {
            let here = at(i, j, k);
            let over = (k + 1 < SMALL.levels).then(|| flows.up[at(i, j, k + 1)]);
            let flat = flows.east[here] - flows.east[at(i + n - 1, j, k)] + flows.north[here]
                - flows.north[at(i, j + n - 1, k)];
            let up = over.unwrap_or(0.) - flows.up[here];
            worst = worst.max((flat / 100. + up / still.thick).abs());
            most = most.max(flows.up[here].abs() / still.thick);
        }
    }
    assert!(worst < 2e-3 * most, "{worst} of {most} kg/(m3 s)");
}

/// An hour of stirring loses no water and no heat.
#[test]
fn stirring_loses_nothing() {
    let mut air = puff();
    let of = |air: &Billows| {
        let heat = |c: &Cell| c[HEAT] - 290.;
        [all(air, |c| c[WATER] + c[RAIN]), all(air, heat)]
    };
    let before = of(&air);
    for _ in 0..180 {
        // Without rain and cooling, which both take some.
        air.carry(20.);
        air.lift(20.);
        air.press.level_out(&mut air.air, &mut air.flows);
    }
    let after = of(&air);
    for (was, is) in before.iter().zip(after) {
        assert!((is / was - 1.).abs() < 1e-3, "{before:?} became {after:?}");
    }
}

#[test]
fn a_cloud_rises_by_its_own_warmth_and_keeps_its_water() {
    let mut air = puff();
    let middle = |a: &Billows| {
        let area = 1024;
        let sums = a.air.chunks(area).enumerate().map(|(k, level)| {
            let w: f64 = level.iter().map(|c| f64::from(c[DROPS])).sum();
            [w, w * SMALL.height(k as f64 + 0.5)]
        });
        let [w, h] = sums.fold([0.; 2], |a, b| [a[0] + b[0], a[1] + b[1]]);
        h / w
    };
    let water = all(&air, |c| c[WATER] + c[RAIN]);
    let from = middle(&air);
    (0..20).for_each(|_| air.step(15., &[]));
    let (after, to) = (all(&air, |c| c[WATER] + c[RAIN]), middle(&air));
    assert!(to > from + 100., "from {from} to {to} m");
    assert!((after / water - 1.).abs() < 0.01, "{water} became {after}");
}

/// Blow at a cloud, and it gives way.
#[test]
fn a_cloud_gives_way_to_what_blows_at_it() {
    let blow = |force: f64, heat: f64| Blow {
        at: [1600., 1600., 1240.],
        wide: 100.,
        force: [force, 0., 0.],
        heat,
        vapour: 0.,
    };
    let after = |blows: &[Blow]| {
        let mut air = puff();
        (0..30).for_each(|_| air.step(2., blows));
        let sum = |of: &dyn Fn(usize) -> f64| -> f64 {
            let cells = air.air.iter().enumerate();
            cells.map(|(i, c)| f64::from(c[DROPS]) * of(i)).sum()
        };
        let whole = sum(&|_| 1.);
        (sum(&|i| ((i % 32) as f64 + 0.5) * 100.) / whole, whole)
    };
    let (calm, whole) = after(&[]);
    let (_, burnt) = after(&[blow(0., 5e9)]);
    // As much as all engines of a large rocket. The ball weighs 3e8 kg and takes half as
    // much of the air around it along.
    let force = 1e7;
    let (blown, _) = after(&[blow(force, 0.)]);
    let expected = force * 60. * 60. / (2. * 1.5 * 3e8);
    assert!((calm - 1600.).abs() < 5., "it went to {calm} m by itself");
    let moved = (blown - calm) / expected;
    assert!((0.5..2.).contains(&moved), "{moved} of {expected} m");
    assert!(
        burnt < 0.8 * whole,
        "{burnt} of {whole} is left in the heat"
    );
}

#[test]
fn threads_change_nothing() {
    let after = |threads: usize| {
        let pool = rayon::ThreadPoolBuilder::new().num_threads(threads);
        pool.build().unwrap().install(|| {
            let mut air = puff();
            (0..5).for_each(|_| air.step(15., &[]));
            air.air
        })
    };
    assert!(after(1) == after(5));
}

#[test]
fn any_step_makes_the_same_cloud() {
    let after = |dt: f64| {
        let mut air = puff();
        (0..(240. / dt) as usize).for_each(|_| air.step(dt, &[]));
        air.whole()
    };
    let fine = after(2.);
    for dt in [7.5, 20., 60.] {
        let coarse = after(dt);
        let differs = (coarse.water / fine.water - 1.).abs();
        assert!(differs < 0.12, "{dt} s: {coarse:?} against {fine:?}");
    }
}

/// No wind is too fast for it.
#[test]
fn a_storm_does_not_break_it() {
    let mut air = puff();
    let blow = Blow {
        at: [1600., 1600., 1240.],
        wide: 50.,
        force: [0., 0., -3e8],
        heat: 1e10,
        vapour: 1e3,
    };
    (0..20).for_each(|_| air.step(20., &[blow]));
    assert!(air.air.iter().flatten().all(|v| v.is_finite()));
}

/// Share of the columns that have a cloud, however thin.
fn any(air: &Billows) -> f64 {
    let area = air.shape.side * air.shape.side;
    let cloudy = |i: usize| air.air[i..].iter().step_by(area).any(|c| c[DROPS] > 1e-5);
    (0..area).filter(|i| cloudy(*i)).count() as f64 / area as f64
}
/// Six hours of the case, of which the last three count, as in the paper. Its own
/// results could not be read again, so the bounds are wide and from memory: a tenth
/// of the sky under heaps that begin near 550 m and end below the lid.
#[test]
#[ignore = "takes a minute"]
fn the_trades_have_a_few_heaps() {
    let shape = Shape {
        side: 64,
        levels: 64,
        cell: 100.,
        first: 47.,
        grows: 1.,
    };
    let mut air = Billows::new(shape, trades(&shape));
    let (mut sum, mut count) = (Whole::default(), 0.);
    for minute in 0..360 {
        air.step(60., &[]);
        let now = air.whole();
        if minute % 30 == 0 {
            let water = all(&air, |c| c[WATER] + c[RAIN]);
            println!("{minute:3} min {now:.4?}, {water:.3} kg/m2 of water");
        }
        if minute >= 180 {
            // Columns with any drops in them, as in the paper.
            sum.cover += any(&air);
            sum.water += now.water;
            sum.base += now.base;
            sum.top += now.top;
            count += 1.;
        }
    }
    let [cover, water, base, top] =
        [sum.cover, 1e3 * sum.water, sum.base, sum.top].map(|s| s / count);
    let area = shape.side * shape.side;
    for (k, level) in air.air.chunks(area).enumerate().step_by(4) {
        let [east, _, _, heat, water] = mean(level);
        let covers = level.iter().filter(|c| c[DROPS] > 0.).count() as f64 / area as f64;
        println!(
            "{:5.0} m: {heat:.2} K {:.2} g/kg {:.2} m/s, {covers:.3} cloudy",
            shape.height(k as f64 + 0.5),
            1e3 * water,
            east - 8.
        );
    }
    println!("cover {cover:.3}, {water:.1} g/m2, from {base:.0} to {top:.0} m");
    assert!((0.05..0.25).contains(&cover) && (2. ..15.).contains(&water));
    assert!((400. ..750.).contains(&base) && (1200. ..2100.).contains(&top));
}
