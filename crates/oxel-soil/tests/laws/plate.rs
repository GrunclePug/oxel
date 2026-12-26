use oxel_soil::{Layer, Plate};

/// Asked from the depth, a plate gives back what the law says from the pressure: exactly at
/// both pressures at which it asked, and between them exactly for dirt and within a tenth
/// for a mix or sand, because the law reads dry sand from a table and no table is a power of
/// the depth. Soil that is thin is asked more gently.
#[test]
fn a_plate_turns_the_law_of_a_load_round() {
    for soil in [
        [0., 60., 0., 0.],
        [0., 0., 60., 0.],
        [10., 20., 20., 10.],
        [0., 3., 0., 0.],
    ] {
        let layer = Layer {
            soil,
            moisture: 0.3,
            ..Layer::default()
        };
        let sinks = |p: f64| layer.strength(p, 0.3).sinkage;
        let plate = Plate::of(3e5, layer.depth(), sinks).unwrap();
        let bends = soil[1] > 0.;
        for (share, off) in [
            (0.1, 1e-9),
            (0.3, if bends { 0.1 } else { 1e-9 }),
            (1., 1e-9),
        ] {
            let p = share * plate.most;
            let [asked, law] = [plate.depth(p), sinks(p)];
            assert!(
                (asked / law - 1.).abs() < off,
                "{soil:?} at {p} Pa: {asked} for {law} m"
            );
            assert!((plate.pressure(asked) / p - 1.).abs() < 1e-9);
        }
        assert!(sinks(plate.most) <= 0.9 * layer.depth());
    }
    assert!(Plate::of(3e5, 0., |_| 0.).is_none());
}

/// Boots of 80 kg, 295 by 105 mm. Whoever stands has half of the weight on one, who walks
/// 1.2 times and who runs 2.5 times all of it.
const WALKS: f64 = 60e3;
const RUNS: f64 = 127e3;
fn print(soil: [f64; 4], compaction: f64, moisture: f64, pressure: f64) -> f64 {
    let layer = Layer {
        soil: soil.map(|v| 0.6 * v),
        compaction,
        moisture,
        ..Layer::default()
    };
    1e3 * layer.strength(pressure, 0.105).sinkage
}

/// Packed ground hardly takes a print, and tilled dirt takes one of 1 to 2 cm.
#[test]
fn packed_ground_takes_shallower_prints() {
    for soil in [[0.06, 0.1, 0.84, 0.], [0.88, 0.1, 0.02, 0.]] {
        let deep = |packed, pressure| print(soil, packed, 0.12, pressure);
        assert!(
            (10.0..20.).contains(&deep(0., WALKS)),
            "{}",
            deep(0., WALKS)
        );
        assert!(deep(0.7, WALKS) < 4., "{} mm", deep(0.7, WALKS));
        // Ground that is half firm still shows one of nearly a centimetre.
        assert!(
            (7.0..15.).contains(&deep(0.4, WALKS)),
            "{}",
            deep(0.4, WALKS)
        );
        assert!(deep(0.7, RUNS) < 10., "{} mm", deep(0.7, RUNS));
        for k in 0..10 {
            let [less, more] = [k, k + 1].map(|k| deep(0.1 * f64::from(k), WALKS));
            assert!(more < less);
        }
    }
}

/// On a beach the print is shallower where it is damp. In loose sand a heel went in 27 mm
/// dry and 21 mm wet (Grant and others 2024).
#[test]
fn damp_sand_bears_more_than_dry_sand() {
    let sand = [0., 1., 0., 0.];
    for pressure in [30e3, WALKS, RUNS] {
        let dry = print(sand, 0., 0., pressure);
        for moisture in [0.1, 0.2, 0.3, 0.44, 0.6, 0.7, 0.85] {
            let damp = print(sand, 0., moisture, pressure);
            assert!(
                damp < 0.95 * dry,
                "{damp} mm at {moisture} and {dry} mm dry, {pressure} Pa"
            );
        }
    }
    // Full of water nothing pulls the grains together any more, and it is a little softer.
    let soaked = print(sand, 0., 1., WALKS) / print(sand, 0., 0., WALKS);
    assert!((1.0..1.4).contains(&soaked), "{soaked}");
    // Nor does a tyre dig deeper into it.
    for pressure in [1e5, 2e5, 4e5] {
        for moisture in [0.2, 0.5, 0.7, 0.9] {
            assert!(print(sand, 0.18, moisture, pressure) < print(sand, 0.18, 0.02, pressure));
        }
    }
    let ratio = print(sand, 0., 0.3, WALKS) / print(sand, 0., 0., WALKS);
    assert!((0.6..0.9).contains(&ratio), "{ratio}");
}

/// What a boot has pressed is no reason to go deeper or to stop halfway: the second one in
/// the same print finds the ground that was there before the first.
#[test]
fn a_print_does_not_deepen_itself() {
    use oxel_soil::Load;
    let dirt = [0., 0.1, 0.4, 0.];
    let sand = [0., 0.5, 0., 0.];
    for (soil, packed, moisture) in [
        (dirt, 0., 0.12),
        (dirt, 0.4, 0.12),
        (dirt, 0.8, 0.12),
        (dirt, 0.7, 0.8),
        (sand, 0., 0.),
        (sand, 0.7, 0.),
        (sand, 0.4, 0.3),
    ] {
        for pressure in [WALKS, RUNS] {
            for fraction in [1., 0.6] {
                let mut layer = Layer {
                    soil,
                    compaction: packed,
                    moisture,
                    ..Layer::default()
                };
                let whole = fraction * layer.strength(pressure, 0.105).sinkage;
                let load = Load {
                    pressure,
                    width: 0.105,
                    length: 0.295,
                    dt: 0.02,
                    ..Load::default()
                };
                for _ in 0..200 {
                    layer.press_covered(load, 0.03, f64::MAX, fraction);
                }
                assert!(
                    (layer.rut / whole - 1.).abs() < 0.15,
                    "{} for {whole} m, {soil:?} at {packed} and {moisture}, {pressure} Pa",
                    layer.rut
                );
            }
        }
    }
}
