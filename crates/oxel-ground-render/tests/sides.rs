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
fn invalid_cone_width_uses_the_hit() {
    let raw = coat(1., 0., 0.2);
    let face = sample(raw, [0; 3], 2, [0., 0., 1.], f32::NAN, |_, _| {
        panic!("read")
    });
    assert_eq!(face.colour, raw.colour);
}
