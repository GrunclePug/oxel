use oxel_ground_render::{crowd::SurfaceMean, sides::*};

fn coat(red: f32, tilt: f32, rough: f32) -> SurfaceMean {
    material(
        SurfaceMean {
            coverage: 1.,
            colour: [red, 0., 0.],
            slope: [tilt, 0.],
            square: tilt * tilt,
            shadow: 0.3,
            ..Default::default()
        },
        rough,
        1.,
    )
}

#[test]
fn unresolved_slopes_and_materials_both_widen_the_highlight() {
    let a = coat(1., 0.5, 0.25);
    let b = coat(0., -0.5, 0.75);
    let gap = SurfaceMean::default();
    let face = SurfaceMean::quarters([a, b, gap, gap]);
    assert_eq!(face.coverage, 0.5);
    assert_eq!(face.colour, [0.5, 0., 0.]);
    assert_eq!(face.shadow, 0.3);
    assert!((roughness(a) - 0.25).abs() < 1e-6);
    let expected = (0.25_f32.powi(4) + 0.75_f32.powi(4) + 0.25) * 0.5;
    assert!((roughness(face).powi(4) - expected).abs() < 1e-6);
}

#[test]
fn from_detail_to_a_whole_face_without_changing_the_hit() {
    let raw = coat(1., 0., 0.2);
    let mean = coat(0., 0., 0.8);
    let at = [7, 13, 15];
    let ray = [0., 0., -2.];
    let fine = sample(raw, at, 2, ray, 0.25, |_, _| panic!("resolved"));
    assert_eq!(fine.colour, raw.colour);
    let missing = sample(raw, at, 2, ray, 6., |p, edge| {
        assert_eq!((p, edge), ([4, 12, 12], 4));
        None
    });
    assert_eq!(missing.colour, raw.colour);
    for width in [16., 1e16] {
        let far = sample(raw, at, 2, ray, width, |p, edge| {
            assert_eq!((p, edge), ([0; 3], 16));
            Some(mean)
        });
        assert_eq!(far.colour, mean.colour);
        assert!((roughness(far) - 0.8).abs() < 1e-6);
    }
}

#[test]
fn grazing_ray_filters_only_along_its_slant() {
    let raw = coat(1., 0., 0.2);
    let mut taps = vec![];
    let mean = sample(
        raw,
        [8, 7, 5],
        1,
        [15_f32.sqrt(), -1., 0.],
        2.,
        |p, edge| {
            taps.push((p, edge));
            Some(if p[0] < 8 {
                raw
            } else {
                SurfaceMean::default()
            })
        },
    );
    assert_eq!(taps, [4, 6, 8, 10].map(|x| ([x, 6, 4], 2)));
    assert_eq!(mean.coverage, 0.5);
    assert_eq!(mean.colour, raw.colour);
}

#[test]
fn oblique_footprints_do_not_skip_the_hit_between_levels() {
    let raw = coat(1., 0., 0.2);
    let mut taps = vec![];
    sample(raw, [8, 7, 5], 1, [3., -1., 0.], 7.9, |p, edge| {
        taps.push((p[0], edge));
        Some(raw)
    });
    assert_eq!(taps, [(0, 4), (4, 4), (8, 4), (12, 4)]);
}

#[test]
fn invalid_cone_width_uses_the_hit() {
    let raw = coat(1., 0., 0.2);
    let face = sample(raw, [0; 3], 2, [0., 0., 1.], f32::NAN, |_, _| {
        panic!("read")
    });
    assert_eq!(face.colour, raw.colour);
}
