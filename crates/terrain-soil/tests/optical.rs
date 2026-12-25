//! Perovich (2007), Fig. 3. Approximate digitisation of the 550 nm curve,
//! black platform, apparent albedo. DOI 10.3189/172756507782202919.
//! Anchor fit: bare, 5 mm of snow, deep snow. Do not fit the other points.
use terrain_soil::native::snow::opacity;

#[test]
fn measured_albedo_with_depth_over_a_dark_platform() {
    let mut residual = 0.;
    let mut legacy = 0.;
    let test = [
        (2., 0.347),
        (15., 0.768),
        (30., 0.845),
        (47., 0.894),
        (80., 0.901),
        (100., 0.903),
        (125., 0.923),
    ];
    for (mm, measured) in test {
        let swe = mm * 0.001 * 160. / 1000.;
        let x = (swe * 1000_f64 / (0.029 * 150.)).clamp(0., 1.);
        let new = 0.165 + 0.769 * opacity(swe);
        let old = 0.165 + 0.769 * x * x * (3. - 2. * x);
        residual += (new - measured).abs();
        legacy += (old - measured).abs();
        println!("{mm} mm measured {measured} legacy {old:.5} model {new:.5}");
        if mm >= 15. {
            assert!((new - measured).abs() < 0.025);
        }
    }
    println!(
        "MAE {} legacy {}",
        residual / test.len() as f64,
        legacy / test.len() as f64
    );
    assert!(residual < 0.4 * legacy);
}
#[test]
fn cover_has_no_snowless_intercept_and_scales_with_solid_water_only() {
    assert_eq!(opacity(0.), 0.);
    assert_eq!(opacity(-0.01), 0.);
    assert_eq!(opacity(0.024), 1.);
    let mut previous = 0.;
    for i in 1..10001 {
        let current = opacity((i as f64) * 0.000003);
        assert!((previous..=1.).contains(&current));
        previous = current;
    }
    assert!((0.165 + 0.769 * opacity(0.0008) - 0.588).abs() < 1e-8);
}
