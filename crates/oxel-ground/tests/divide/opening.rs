//! What a player meets first on Divide: the track, the land beside it and the snow.
use oxel_ground::divide::{Divide, Scenario};
use oxel_ground::{CELL, Geology, GroundCell};

fn divide(seed: u32) -> Divide {
    Divide::new(Scenario::ProvingGround, seed)
}
fn cell(x: f64, z: f64) -> [i128; 2] {
    [x, z].map(|v| (v / CELL).floor() as i128)
}
fn ground(map: &Divide, c: [i128; 2]) -> GroundCell {
    map.ground(c, -2.).0
}
/// Height at so many metres to the side of the track, at a right angle to it.
fn beside(map: &Divide, z: f64, side: f64) -> f64 {
    let [x, _] = map.track_at(z).expect("a track");
    let [ahead, behind] = [z + 0.5, z - 0.5].map(|z| map.track_at(z).expect("a track")[0]);
    let lean = ahead - behind;
    let long = 1_f64.hypot(lean);
    ground(map, cell(x + side / long, z - side * lean / long))
        .layer
        .height()
}

/// Forest roads have ditches of a foot or so, and sides that a car gets down and up
/// again. A cutting took the view from the seat before.
#[test]
fn the_track_lies_on_the_land_between_shallow_ditches() {
    for seed in [42, 17, 311] {
        let map = divide(seed);
        let (mut deepest, mut wall, mut hides) = (0_f64, 0_f64, 0_f64);
        for k in -45..=70 {
            let z = f64::from(k);
            if (10.0..23.0).contains(&z) {
                continue; // The creek.
            }
            let [_, edge] = map.track_at(z).expect("a track");
            for way in [-1., 1.] {
                let height = |i: u32| beside(&map, z, way * (1.9 + 0.3 * f64::from(i)));
                for i in 0..14 {
                    let (a, b) = (height(i), height(i + 1));
                    wall = wall.max((a - b).abs() / 0.3);
                    // A ditch has land on both sides. Where a hill falls away there is none.
                    deepest = deepest.max(edge.min(height(i + 7)) - a);
                    if (-6.0..10.0).contains(&z) {
                        // The seat is 1.7 m above the track.
                        hides = hides.max(a - edge);
                    }
                }
            }
        }
        eprintln!("seed {seed}: ditch {deepest:.2} m, side {wall:.2}, land above {hides:.2} m");
        assert!((0.25..0.5).contains(&deepest), "ditch of {deepest} m");
        // The hill behind the ford is as steep as this without a track.
        assert!(wall < 0.62, "a side as steep as {wall}");
        assert!(hides < 0.8, "land {hides} m above the track hides the view");
    }
}

#[test]
fn the_track_goes_on_over_the_hills_both_ways() {
    let map = divide(42);
    let worn = |z: f64| beside(&map, z, 2.4) - beside(&map, z, 0.84);
    for z in [-250., 250.] {
        let [x, y] = map.track_at(z).expect("a track that far");
        assert!(x.is_finite() && y.is_finite());
    }
    // Far out only the paths of the wheels are left. The land there has humps of its own.
    let far = (100..200).map(|z| worn(f64::from(z))).sum::<f64>() / 100.;
    assert!(far > 0.02, "no wheel tracks on the far side, {far} m deep");
    let mut steepest = 0_f64;
    for z in -270..270 {
        let at = |z: i32| map.track_at(f64::from(z)).expect("a track");
        let (a, b) = (at(z), at(z + 1));
        steepest = steepest.max((b[1] - a[1]).abs() / (b[0] - a[0]).hypot(1.));
    }
    assert!(steepest < 0.16, "a grade of {steepest}");
}

/// Both wheels stand at one height, also where the track climbs a hill aslant.
#[test]
fn the_track_does_not_lean() {
    let map = divide(42);
    for z in (-60..70).filter(|z| !(9..24).contains(z)) {
        let z = f64::from(z);
        let lean = beside(&map, z, 0.84) - beside(&map, z, -0.84);
        assert!(lean.abs() < 0.12, "{lean} m at {z}");
    }
}

/// A patch of snow has no edge like a step, and none that follows the cells.
#[test]
fn snow_thins_out_towards_its_border() {
    let map = divide(42);
    let snow = |x: i128, z: i128| ground(&map, [x, z]).env.snow_depth;
    let (mut borders, mut steps, mut deep) = (0, 0, 0);
    for z in -240..440 {
        for x in -260..260 {
            let here = snow(x, z);
            deep += usize::from(here > 0.04);
            for near in [snow(x + 1, z), snow(x, z + 1)] {
                if (here > 0.) != (near > 0.) {
                    borders += 1;
                    steps += usize::from(here.max(near) > 0.02);
                }
            }
        }
    }
    eprintln!("{borders} borders, {steps} steps, {deep} cells of deep snow");
    assert!(borders > 2000 && deep > 20_000);
    assert!(
        steps * 200 < borders,
        "{steps} of {borders} borders are steps"
    );
}

/// None lies on the bed of the creek, and no trace that is less than a grain anywhere.
#[test]
fn no_snow_lies_under_water() {
    for seed in [42, 17, 311] {
        let map = divide(seed);
        let mut wet = 0;
        for z in 0..260 {
            for x in -300..300 {
                let e = map.flood([x, z], ground(&map, [x, z])).env;
                wet += usize::from(e.water.depth > 0.);
                assert!(
                    e.water.depth == 0. || e.snow_depth == 0.,
                    "{} m of snow under water at {x}, {z}",
                    e.snow_depth
                );
                assert!(e.snow_depth == 0. || e.snow_depth >= e.snow_grain_m);
            }
        }
        assert!(wet > 10_000, "{wet} cells of water");
    }
}

/// The engine does not look at the neighbours of a cell whose land says that it is
/// flat enough. So what it says must hold everywhere.
#[test]
fn no_land_is_steeper_than_it_says() {
    for seed in [42, 7] {
        let map = divide(seed);
        let (mut asked, mut told, mut close) = (0, 0, 0_f64);
        // The start, each ring of the survey, the joins between them and beyond.
        let radii = [
            0, 40, 200, 326, 327, 328, 329, 373, 378, 379, 500, 1100, 1260, 1262, 3000, 4100, 9000,
            16_300, 40_000, 64_500, 90_000,
        ];
        for (k, metres) in radii.into_iter().enumerate() {
            for turn in 0..64 {
                let angle = f64::from(turn) * 0.098 + 0.03 * k as f64;
                let far = f64::from(metres);
                let corner = cell(far * angle.cos(), 16.2 + far * angle.sin());
                for i in 0..64 {
                    let c = [corner[0] + i % 8, corner[1] + i / 8];
                    let (here, steepest) = map.ground(c, -2.);
                    let rise = |x: i128, z: i128| {
                        let near = ground(&map, [c[0] + x, c[1] + z]).layer.height();
                        (near - here.layer.height()).abs()
                    };
                    let slope = (rise(1, 0).max(rise(-1, 0))).hypot(rise(0, 1).max(rise(0, -1)));
                    let slope = slope / CELL;
                    assert!(
                        slope <= steepest,
                        "{c:?}, {metres} m out: {slope} is more than {steepest}"
                    );
                    asked += 1;
                    if steepest <= 0.55 {
                        told += 1;
                        close = close.max(slope / steepest);
                    }
                }
            }
        }
        eprintln!("{told} of {asked} cells need no look around, the closest at {close:.3}");
        assert!(2 * told > asked);
    }
}

/// The mat was laid to a line. Its edge is a cell wide, however it has crumbled.
#[test]
fn asphalt_ends_at_an_edge() {
    let map = Divide::new(Scenario::Rollover, 42);
    let (mut paved, mut partly) = (0, 0);
    for z in -300..500 {
        for x in -120..120 {
            let a = ground(&map, [x, z]).asphalt;
            paved += usize::from(a >= 1.);
            partly += usize::from(a > 0. && a < 1.);
        }
    }
    eprintln!("{paved} paved cells, {partly} at the edge");
    assert!(paved > 30_000 && partly * 20 < paved);
}

/// Whoever turns the measures to an end of their range gets ground, not holes.
#[test]
fn tracks_and_ramps_of_any_measure_are_ground() {
    use oxel_ground::divide::{Ramp, Track};
    let [low, high] = [
        (1.5, 0., 0., 0., 0.1, 0.1, 0.6, 6., 40., 20.),
        (4., 0.2, 0.15, 0.8, 0.7, 0.7, 1.2, 20., 250., 120.),
    ]
    .map(
        |(half, crown, worn, ditch, verge, slope, gauge, reach, graded, fades)| Track {
            half,
            crown,
            worn,
            ditch,
            verge,
            slope,
            gauge,
            reach,
            graded,
            fades,
            ..Track::default()
        },
    );
    let [small, large] = [
        (8., 30., 0., 0.6, 3., 4., 25., 0., 0., 0., 0.7),
        (14., 52., 2., 1.4, 6., 8.5, 45., 0.4, 0.2, 0.5, 4.),
    ]
    .map(
        |(wide, long, strays, rim, mat, landing, lane, crumbled, uneven, gravel, verge)| Ramp {
            wide,
            long,
            strays,
            rim,
            mat,
            landing,
            lane,
            crumbled,
            uneven,
            gravel,
            verge,
            ..Ramp::default()
        },
    );
    let ramp = Divide::new(Scenario::Rollover, 42);
    for map in [
        divide(42).with_track(low),
        divide(42).with_track(high),
        ramp.with_ramp(small),
        ramp.with_ramp(large),
    ] {
        for z in (-1900..1900).step_by(7) {
            for x in (-600..200).step_by(7) {
                let c = map.flood([x, z], ground(&map, [x, z]));
                let height = c.layer.height();
                assert!((-3.0..90.0).contains(&height), "{height} m at {x}, {z}");
                assert!(c.layer.soil.iter().all(|s| *s >= 0.) && c.env.snow_depth >= 0.);
                assert!((0.0..=1.0).contains(&c.asphalt) && c.env.water.depth >= 0.);
            }
        }
    }
}
