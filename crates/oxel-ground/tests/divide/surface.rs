use oxel_ground::CELL;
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

#[test]
fn no_discontinuity_at_drainage_or_track_sector_edges() {
    for scenario in [0, 2, 3] {
        let s = Surface::new(20261220, scenario);
        for j in (-4250..4250).step_by(17) {
            for (x, z) in [(2048, j), (-2048, j), (j, 4096), (j, -4096)] {
                let a = s.grid(x, z, -0.00001, -0.00001);
                let b = s.grid(x, z, 0.00001, 0.00001);
                for diff in [
                    a.elevation - b.elevation,
                    a.snow - b.snow,
                    a.moisture - b.moisture,
                    a.water - b.water,
                    a.gravel - b.gravel,
                    a.sand - b.sand,
                    a.mud - b.mud,
                ] {
                    assert!(
                        diff.abs() < 0.0001,
                        "scenario {scenario}, ({x},{z}), delta {diff}"
                    );
                }
            }
        }
    }
}

#[test]
fn driveable_ford_leads_into_and_out_of_continuous_open_water() {
    let s = Surface::new(20261220, 0);
    let mut max = 0.0_f32;
    for z in 80..230 {
        let x = ((-5.05 + 0.14 * z as f64 * CELL) / CELL).round() as i128;
        let sample = s.at(x, z);
        assert!(sample.track > 0.90);
        max = max.max(sample.water);
    }
    assert!((0.18..=0.35).contains(&max), "ford depth {max}");
    assert_eq!(s.at(-20, 77).water, 0.0);
    assert_eq!(s.at(-20, 240).water, 0.0);
    for x in (-450..450).step_by(5) {
        assert!(
            (55..205).any(|z| s.at(x, z).water > 0.03),
            "missing channel at {x}"
        );
    }
}

#[test]
fn signed_octaves_do_not_alias_across_the_origin_or_high_limbs() {
    let s = Surface::new(20261220, 0);
    assert_ne!(s.at(-2, 3000).elevation, s.at(0, 3000).elevation);
    for k in [12, 19, 24, 38] {
        let delta = (1_i128 << (64 + k)) + (1_i128 << (23 + k));
        for i in [4100, 8189, 22027, 109297] {
            assert_ne!(s.at(i, i), s.at(i + delta, i + delta));
            assert_ne!(s.at(-i, i), s.at(-i - delta, i));
        }
    }
}

#[test]
fn quarry_bench_materials_do_not_wrap_at_the_riser() {
    let s = Surface::new(20261220, 3);
    let mut a = s.at(85, 50);
    for i in 1..=36000 {
        let b = s.grid(85, 50, i as f64 / 100., 0.0);
        assert!(
            (a.gravel - b.gravel).abs() < 0.015 && (a.sand - b.sand).abs() < 0.015,
            "x={} sand {} -> {}",
            85. + i as f64 / 100.,
            a.sand,
            b.sand
        );
        a = b;
    }
}

#[test]
fn coastal_inlets_keep_their_river_upstream() {
    let dry = Surface::new(20261220, 0);
    let coast = Surface::new(20261220, 2);
    let mut wet = 0;
    for x in (-3900..3900).step_by(13) {
        for z in (-200..205).step_by(4) {
            let sample = dry.at(x, z);
            if sample.water > 0.01 {
                wet += 1;
                if z <= 0 {
                    assert_eq!(sample.water, coast.at(x, z).water);
                }
            }
        }
    }
    assert!(wet > 0, "no channel");
}

#[test]
fn divide_route_traverses_dry_and_wetted_sand_on_both_banks() {
    let s = Surface::new(20261220, 0);
    for x in [-26, -20, -13] {
        let row: Vec<_> = (86..185).map(|z| s.at(x, z)).collect();
        let wet = row.iter().position(|a| a.water > 0.01).expect("river");
        let far = row.iter().rposition(|a| a.water > 0.01).unwrap();
        let sand =
            |a: &&oxel_ground::divide::Sample| a.sand > 0.5 && a.moisture < 0.75 && a.water == 0.0;
        assert!(
            row[..wet].iter().filter(sand).count() >= 6,
            "upstream deposit at {x}"
        );
        assert!(
            row[far..].iter().filter(sand).count() >= 6,
            "downstream deposit at {x}"
        );
        assert!(
            row[wet..=far]
                .iter()
                .any(|a| a.sand > 0.45 && a.moisture > 0.9)
        );
    }
}
