//! One answer for the strength at a depth, against what is known of it.
use terrain_soil::native::*;

fn deep(soil: [f64; 4], damp: f64) -> Profile {
    let layer = Layer {
        soil,
        moisture: damp,
        ..Layer::default()
    };
    Profile::new(layer)
}
const SAND: [f64; 4] = [0., 2., 0., 0.];

#[test]
fn weight_grows_with_depth_and_water_carries_its_part() {
    let dry = deep(SAND, 0.);
    for z in [0.1, 0.7, 1.9] {
        assert!((dry.at(z).stress - 1590. * G * z).abs() < 1e-6);
    }
    // Half of the weight is gone in flooded sand, and a pond on top changes
    // nothing for the grains.
    let flooded = Profile { table: 0., ..dry };
    let share = flooded.at(1.).stress / dry.at(1.).stress;
    assert!((0.58..0.66).contains(&share), "{share}");
    let pond = Profile { table: -3., ..dry };
    assert_eq!(pond.at(1.), flooded.at(1.));
    // A table halfway takes only what lies below it.
    let half = Profile { table: 0.5, ..dry };
    let expected = (1590. * 0.5 + (flooded.at(1.).density - 1000.) * 0.5) * G;
    assert!((half.at(1.).stress - expected).abs() < 1e-6);
}

#[test]
fn damp_sand_sticks_and_dry_and_soaked_sand_do_not() {
    let of = |damp| deep(SAND, damp).at(0.3).cohesion;
    assert!((450. ..750.).contains(&of(0.3)));
    assert_eq!((of(0.), of(1.)), (0., 0.));
    let rained = Profile {
        wetted: [0.2, 1.],
        ..deep(SAND, 0.3)
    };
    assert_eq!(rained.at(0.1).cohesion, 0.);
    assert!(rained.at(0.3).cohesion > 450.);
}

#[test]
fn a_dry_crust_lies_over_soft_mud() {
    let mud = Profile {
        table: 0.15,
        ..deep([0., 0., 0., 1.], 0.4)
    };
    let [crust, below] = [0.1, 0.2].map(|z| mud.at(z).shear());
    assert!(crust > 3. * below, "{crust} Pa over {below} Pa");
    assert!((2.5e3..3.5e3).contains(&below));
}

#[test]
fn frost_binds_wet_soil_and_not_dry() {
    for (soil, least) in [(SAND, 3e6), ([0., 0., 1., 0.], 1e6)] {
        let thawed = deep(soil, 0.9);
        let frozen = Profile {
            frost: [0.4, -4.],
            ..thawed
        };
        assert!(frozen.at(0.2).shear() > least);
        assert_eq!(frozen.at(0.5), thawed.at(0.5));
        let dry = Profile {
            frost: [0.4, -4.],
            ..deep(soil, 0.)
        };
        assert!(dry.at(0.2).cohesion < 1.);
    }
}

#[test]
fn rock_begins_where_the_soil_ends() {
    let thin = deep([0., 0.3, 0., 0.], 0.1);
    assert!(thin.at(0.31).cohesion > 1e5 && thin.at(0.29).cohesion < 1e3);
    let friable = Profile {
        rock: [0., 0.],
        ..thin
    };
    let sound = Profile {
        rock: [1., 0.],
        ..thin
    };
    assert!(sound.at(1.).cohesion > 50. * friable.at(1.).cohesion);
}

#[test]
fn soaked_clay_shears_as_in_its_plate_test() {
    // Wong, table 2.3: 2070 Pa and 10° for the clay at 55 % moisture, with the
    // whole weight on it.
    let clay = Profile {
        table: 0.,
        ..deep([0., 0., 0., 2.], 1.)
    };
    for z in [0.2, 1., 1.8] {
        let whole = clay.at(z).density * G * z;
        let measured = 2070. + whole * 10_f64.to_radians().tan();
        assert!((clay.at(z).shear() / measured - 1.).abs() < 0.03, "{z} m");
    }
}
