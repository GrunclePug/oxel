use terrain_soil::native::{Layer, Plate};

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
