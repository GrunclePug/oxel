//! When banks give way, against the textbook.
use oxel_soil::{G, Layer, Profile, Slice, wedge};

const CELL: f64 = 0.140625;
fn column(soil: [f64; 4], moisture: f64, compaction: f64) -> Profile {
    Profile::new(Layer {
        soil,
        moisture,
        compaction,
        ..Layer::default()
    })
}
/// The greatest height of a vertical cut that stands.
fn cut(soil: [f64; 4], moisture: f64, table: f64) -> f64 {
    let stands = |height: f64| {
        let share = |d: f64| soil.map(|s| s * d);
        let ground = Profile {
            table: height + table,
            ..column(share(height + 1.), moisture, 0.)
        }
        .strata();
        let slices = [Slice {
            top: height,
            depth: ground.depth(),
            load: 0.,
            stands: 0.,
        }; 40];
        wedge(&slices, |_| ground, 0., f64::NEG_INFINITY, CELL).is_none_or(|w| w.safety >= 1.)
    };
    let (mut low, mut high) = (0., 20.);
    while high - low > 1e-3 {
        let middle = 0.5 * (low + high);
        if stands(middle) {
            low = middle
        } else {
            high = middle
        }
    }
    low
}

#[test]
fn a_cut_stands_as_high_as_culmann_says() {
    // Loam and sand, damp all the way.
    for (soil, damp) in [([0., 0., 1., 0.], 0.5), ([0., 1., 0., 0.], 0.3)] {
        let at = column(soil.map(|s| 2. * s), damp, 0.).at(1.);
        let phi = at.friction.atan();
        let law = 4. * at.cohesion / (at.density * G) * phi.cos() / (1. - phi.sin());
        let got = cut(soil, damp, 10.);
        assert!(
            (got / law - 1.).abs() < 0.12,
            "{got} m where the law gives {law} m"
        );
    }
    // A lower step than this lies between two columns.
    assert!(cut([0., 1., 0., 0.], 0., 10.) < 0.06, "dry sand");
}

#[test]
fn ground_water_brings_a_cut_down() {
    let loam = [0., 0., 1., 0.];
    let (dry, wet) = (cut(loam, 0.5, 10.), cut(loam, 0.5, -1.));
    assert!(wet < 0.7 * dry, "{wet} m with water in it, {dry} m without");
}

#[test]
fn a_slab_slides_once_its_water_stands_as_high_as_the_infinite_slope_says() {
    // Loose sand on rock at 27 degrees, water running down along the slope.
    let slope = 0.5;
    let slides = |water: f64| {
        let sand = column([0., 1., 0., 0.], 1., 0.);
        Profile {
            table: 1. - water,
            ..sand
        }
        .strata()
        .slab(|_| [slope; 2])
        .is_some()
    };
    let at = column([0., 1., 0., 0.], 1., 0.).at(1.);
    let critical = (1. - slope / at.friction) * at.density / 1000.;
    assert!((0.2..0.8).contains(&critical));
    assert!(
        !slides(critical - 0.01) && slides(critical + 0.01),
        "{critical} m"
    );
    // Dense sand would have to swell first. Water that lies level pushes nothing.
    let dense = Profile {
        table: 0.,
        ..column([0., 1., 0., 0.], 1., 1.)
    };
    assert!(dense.strata().slab(|_| [slope; 2]).is_none());
    let pond = Profile {
        table: 0.,
        ..column([0., 1., 0., 0.], 1., 0.)
    };
    assert!(pond.strata().slab(|_| [slope, 0.]).is_none());
}

#[test]
fn a_top_put_back_changes_nothing() {
    let cell = Layer {
        bed: 1.,
        soil: [0.1, 0.4, 0.3, 0.2],
        velocity: [0.3, -0.1],
        travel: [0.2, -0.1, 0.4],
        moisture: 0.3,
        compaction: 0.6,
        rut: 0.02,
        ..Layer::default()
    };
    let top = cell.top(0.2);
    assert!((top.height() - cell.height()).abs() < 1e-12 && (top.depth() - 0.2).abs() < 1e-12);
    assert!((top.velocity[0] * top.mass_per_area() - 0.3 * cell.mass_per_area()).abs() < 1e-9);
    let mut same = cell;
    same.retop(&top, &top);
    assert_eq!(same, cell);
    // Taking half of the top away takes that mass, and the labels stay.
    let half = Layer {
        soil: top.soil.map(|s| 0.5 * s),
        ..top
    };
    let half = Layer {
        travel: [half.travel[0], half.travel[1] - 0.1, half.travel[2]],
        ..half
    };
    let mut less = cell;
    less.retop(&top, &half);
    assert!((cell.height() - less.height() - 0.1).abs() < 1e-12);
    let label = |l: &Layer| l.height() - l.travel[1];
    assert!((label(&less) - label(&cell)).abs() < 1e-12);
}

/// Damp sand and earth that were dug or poured lie at 40 to 48 degrees, a film of them as
/// well as a heap. A film that stood on any slope would leave needles.
#[test]
fn broken_soil_lies_no_steeper_than_heaps_do_however_thin_it_is() {
    for (soil, most) in [
        ([0., 1., 0., 0.], 42.5),
        ([0., 0., 1., 0.], 48.5),
        ([0., 0., 0., 1.], 40.5),
        ([0.05, 0.05, 0.3, 0.6], 45.),
    ] {
        for moisture in [0.03, 0.1, 0.3, 0.6, 0.8] {
            let layer = Layer {
                soil: soil.map(|v: f64| v * 0.5),
                moisture,
                ..Layer::default()
            };
            let ground = Profile::new(layer).strata();
            let lies = |depth| ground.grip(&layer, depth).rest.atan().to_degrees();
            for depth in [0.002, 0.01, 0.05, 0.2, 0.5] {
                assert!(
                    lies(depth) < most,
                    "{soil:?} at {moisture}: {depth} m at {} degrees",
                    lies(depth)
                );
            }
            assert!(lies(0.01) >= lies(0.5) && lies(0.5) > 19.);
        }
    }
}
/// Stirred mud flattens out the more water it holds, and next to full it hardly heaps up.
#[test]
fn stirred_mud_slumps_when_it_is_wet() {
    let lies = |soil: [f64; 4], moisture| {
        let layer = Layer {
            soil: soil.map(|v: f64| v * 0.3),
            moisture,
            ..Layer::default()
        };
        let grip = Profile::new(layer).strata().grip(&layer, 0.1);
        assert!(grip.flow <= grip.rest);
        // Water that lies level only makes it lighter.
        (grip.rest / (1. - grip.lift)).atan().to_degrees()
    };
    let mud = [0., 0., 0., 1.];
    assert!(lies(mud, 0.3) > 35.);
    assert!(lies(mud, 0.7) < 30.);
    assert!(lies(mud, 0.95) < 12., "{}", lies(mud, 0.95));
    assert!(lies([0., 0., 1., 0.], 0.98) < 27.);
    // Sand below water lies as steep as dry sand does.
    assert!((lies([0., 1., 0., 0.], 1.) - lies([0., 1., 0., 0.], 0.)).abs() < 1.);
}
