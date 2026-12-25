//! Published dry-mass sieves, exposed-bed statistics and pebble count
//! quantiles are independent observations with different sampling frames.
use terrain_soil::native::{grading::*, BULK_DENSITY};

fn close(a: f64, b: f64) {
    assert!((a - b).abs() < 1e-12, "{a} vs {b}");
}

#[test]
fn loose_road_fractions_round_trip_to_measured_passing_mass() {
    for (bear, windrow, no4, no200) in [
        (0., 0., 0.613, 0.133),
        (1., 0., 0.509, 0.137),
        (0., 1., 0.561, 0.125),
        (1., 1., 0.561, 0.125),
    ] {
        let v = road(bear, windrow);
        close(v.iter().sum(), 1.);
        let m = std::array::from_fn::<_, 4, _>(|i| v[i] * BULK_DENSITY[i]);
        let t = m.iter().sum::<f64>();
        close((m[1] + m[2]) / t, no4);
        close(m[2] / t, no200);
        close(m[3], 0.);
    }
}

#[test]
fn gravel_patches_recover_size_sorting_and_height_scales() {
    for (t, expected, ratio) in [
        (0., [18.7, 25., 27.3, 4., 4.1], 1.28),
        (1., [47.2, 89., 104.7, 14.2, 12.], 1.47),
    ] {
        let field = gravel(t, 0.);
        for (v, e) in [
            field.d50,
            field.d84,
            field.d90,
            field.grain_rms,
            field.form_rms,
        ]
        .into_iter()
        .zip(expected)
        {
            close(v, e * 0.001);
        }
        close(gravel(t, 1.).d84 / gravel(t, -1.).d84, ratio);
        for (q, d) in [(0.5, field.d50), (0.84, field.d84), (0.9, field.d90)] {
            close(field.clast(q, 0.3).width, d);
        }
    }
}

#[test]
fn river_lune_count_quantiles_and_zingg_classes_are_preserved() {
    for (q, mm) in [
        (0.05, 8.),
        (0.16, 10.),
        (0.5, 17.),
        (0.84, 33.),
        (0.95, 57.),
    ] {
        close(lune(q, 0.5).width, mm * 0.001);
    }
    let mut counts = [0; 4];
    let (mut ba, mut cb) = (0., 0.);
    for i in 0..1000 {
        let v = lune(0.5, (i as f64 + 0.5) / 1000.);
        let a = v.width / v.length;
        let b = v.thickness / v.width;
        counts[usize::from(a < 2. / 3.) * 2 + usize::from(b >= 2. / 3.)] += 1;
        ba += a;
        cb += b;
        close(v.projected_area() * 2. * v.thickness / 3., v.volume());
    }
    assert_eq!(counts, [525, 111, 252, 112]);
    close(ba / 1000., 0.70);
    close(cb / 1000., 0.51);
}

#[test]
fn changes_in_grading_and_burial_are_continuous_and_bounded() {
    let mut prev = 0.;
    for i in 0..=2000 {
        let q = i as f64 / 2000.;
        let soil = [q, 1. - q, 0., 0.];
        let p = surface(soil);
        let rms = roughness(p, soil, 0.);
        assert!(rms >= prev && rms <= 0.0142 + 1e-15, "{q} {rms} {prev}");
        assert!(roughness(p, soil, 1.) <= rms);
        assert!(roughness(p, soil.map(|x| x * 1e-5), 0.) <= rms);
        assert!((rms - prev) < 0.0002);
        prev = rms;
    }
    for soil in [
        [0.; 4],
        [0., 1., 0., 0.],
        [0., 0., 1., 0.],
        [0., 0., 0., 1.],
    ] {
        assert_eq!(roughness(surface(soil), soil, 0.), 0.);
    }
}
