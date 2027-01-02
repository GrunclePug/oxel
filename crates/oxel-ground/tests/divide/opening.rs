//! What a player meets first on Divide: the track, the land beside it and the snow.
use oxel_ground::divide::{Divide, Scenario};
use oxel_ground::{Geology, GroundCell};

fn divide(seed: u32) -> Divide {
    Divide::new(Scenario::ProvingGround, seed)
}
fn ground(map: &Divide, c: [i128; 2]) -> GroundCell {
    map.ground(c, -2.).0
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
