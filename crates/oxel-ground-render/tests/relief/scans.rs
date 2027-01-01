use super::*;

#[test]
fn ground_scans_use_the_output_pixel_footprint() {
    let mut stage = gravel();
    let grid = std::sync::Arc::new(image::RgbaImage::from_fn(256, 256, |x, y| {
        let tone = if (x / 2 + y / 2) % 2 == 0 { 42 } else { 194 };
        image::Rgba([tone, tone, tone, 128])
    }));
    let scans = include_str!("../../shaders/natural/scans.wgsl");
    let style = Style {
        ground: format!(
            "{scans}
            fn style_ground(g:Ground)->Material {{
                let sample=nat_scanned(0,g.p.xz,vec2f(0.037,0.),vec2f(0.,0.037),
                    NatPatch(vec2f(0.),vec2f(0.),0.));
                return material(sample.ratio,1.,0.,g.n);
            }}"
        )
        .into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f { return m.albedo; }"
            .into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f { return c; }".into(),
        finish: QUARTER.into(),
        maps: oxel_ground_render::Maps::Layers(
            (0..9)
                .map(|_| oxel_ground_render::Map {
                    image: grid.clone(),
                    roots: true,
                })
                .collect(),
        ),
        ..Style::natural()
    };
    stage
        .renderer
        .set_style(&stage.gpu, style, &mut ())
        .unwrap();
    let camera = Orbit {
        pitch: 1.4,
        ..close()
    };
    let contrast = |stage: &mut Stage, output_size| {
        let (picture, _) = draw_settings(
            stage,
            &camera,
            SIZE,
            Settings {
                output_size,
                ..Default::default()
            },
            &mut (),
        );
        let values = picture.pixels().map(|p| linear(p[1]));
        let n = f64::from(SIZE[0] * SIZE[1]);
        let mean = values.clone().sum::<f64>() / n;
        (values.map(|v| (v - mean).powi(2)).sum::<f64>() / n).sqrt()
    };
    let original = contrast(&mut stage, None);
    let scaled = contrast(&mut stage, Some(SIZE.map(|v| 2 * v)));
    eprintln!("linear luma contrast at 1× and 2× output: {original:.5}, {scaled:.5}");
    assert!(scaled > 1.3 * original && scaled > 0.005);
}
