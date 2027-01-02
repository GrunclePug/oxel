use oxel_ground::divide::Surface;

#[test]
fn every_profile_preserves_mixture_and_nonnegative_layer_depths() {
    for scenario in [0, 2, 3] {
        let s = Surface::new(20261220, scenario);
        let mut snow = 0.0_f32;
        for x in -72..=72 {
            for z in -72..=72 {
                let v = s.at(x * 37, z * 59);
                assert!(v.elevation.is_finite());
                assert!(
                    v.gravel >= 0.0
                        && v.sand >= 0.0
                        && v.mud >= 0.0
                        && v.gravel + v.sand + v.mud <= 1.000001
                );
                assert!((0.0..=1.0).contains(&v.moisture));
                assert!(v.soil > 0.0 && v.water >= 0.0 && v.snow >= 0.0);
                snow = snow.max(v.snow);
            }
        }
        assert_eq!(snow > 0.0, scenario != 2);
        assert_ne!(s.at(1000, 1000), s.at(1000 + (1 << 76), 1000));
    }
}
