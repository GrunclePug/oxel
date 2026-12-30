//! Track a narrow waterline on the Grounds through a pixel of camera motion.
use super::*;
use oxel_ground_render::{Sun, camera::FOV};
use std::f64::consts::FRAC_PI_2;

#[test]
fn the_flooded_strip_stays_visible_between_pixel_rows() -> Result<()> {
    // A native crop of the 1440-line view. The grazing angle and the pixel
    // footprint both matter, so keep the same focal length in pixels.
    let size = [384, 96];
    let fov = 2. * ((0.5 * FOV).tan() * f64::from(size[1]) / 1440.).atan();
    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let world = Domain::new_empty(oxel_server::grounds::Grounds);
    let mut studio = Studio::new(&gpu, "flooded strip", size);
    // The other passes in the depth style are grey. Read water coverage
    // straight from the render, without reflections or post-processing.
    let style = Style {
        water: "fn style_water(w:Water)->vec3f {return vec3f(0.,0.,1.);}".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..depth_style()
    };
    let mut renderer = Renderer::new(
        &gpu,
        size,
        studio.target.format(),
        style,
        Sun::default(),
        None,
    )?;
    let mut eye = Eye {
        renderer: &mut renderer,
        actors: &mut (),
    };
    // Include the coarser bank where the first wet normal has gone flat.
    for (distance, height) in [(138.75_f64, 1.35_f64), (108.75, 1.1), (145., 1.48)] {
        // The water lies 5 cm below the rim. Look across it, turning the
        // camera about a fixed eye by about a tenth of a pixel per frame.
        let from = Location::new(-37.5 + distance, height, 95.);
        for step in -5..=5 {
            let pitch = (height + 0.05).atan2(distance) + f64::from(step) * 0.000065;
            let target = from.translated([-8. * pitch.cos(), -8. * pitch.sin(), 0.]);
            let camera = Orbit {
                fov,
                ..orbit(target, -FRAC_PI_2, pitch, 8.)
            };
            world.mesh(target, 1800., 2, &mut studio.mesh);
            let lens = camera.lens(studio.mesh.anchor, size, world.sample(from).height);
            // Single-sample opaque targets and resolved multisample depth.
            for targets in [true, false] {
                let settings = Settings {
                    targets,
                    ..Settings::default()
                };
                let frame = studio.picture(&mut eye, (&world, (&[], &[]), settings), &[], &lens)?;
                let mut rows = vec![0; size[0] as usize];
                for (x, y, pixel) in frame.enumerate_pixels() {
                    if pixel[2].saturating_sub(pixel[0]) > 128 {
                        assert!(
                            y.abs_diff(size[1] / 2) <= 3,
                            "water over dry ground at {x},{y}"
                        );
                        rows[x as usize] += 1;
                    }
                }
                let visible = rows.iter().copied().filter(|n| (1..=2).contains(n)).count();
                assert!(
                    visible * 100 > rows.len() * 99,
                    "{visible} columns at {distance} m, step {step}, targets {targets}"
                );
            }
        }
    }
    Ok(())
}

#[test]
fn lifted_flooded_strip_reflects_dark_bank_not_sky() -> Result<()> {
    // At 138.75 m the coverage lift raises the water vertex above the rim; the mirror ray
    // must still start at the physical surface so it meets the dark far bank instead of sky.
    struct FlatPool;
    impl oxel_ground::Geology for FlatPool {
        fn column(&self, cell: [i128; 2]) -> oxel_ground::Column {
            let [x, z] = cell.map(|c| (c as f64 + 0.5) * oxel_ground::CELL);
            let mut col = oxel_ground::Column {
                height: if x <= -43.5 { 0. } else { -0.08 },
                soil: [0.04, 0.06, 0.25, 0.65].map(|m| m * 0.5),
                compaction: 0.6,
                moisture: 0.85,
                hardness: 0.95,
                ..oxel_ground::Column::default()
            };
            if (-43.5..=-37.5).contains(&x) && (15. ..=175.).contains(&z) {
                let inside = (x - -43.5).min(-37.5 - x).min(z - 15.).min(175. - z);
                let t = inside.clamp(0., 1.);
                let smooth = t * t * (3. - 2. * t);
                let rim = if x < -40.5 { 0. } else { -0.08 };
                col.height = rim + (-0.28 - rim) * smooth;
                col.water_level = Some(-0.08);
                col.moisture = 1.;
            }
            col
        }
        fn temperature(&self) -> f64 {
            oxel_server::grounds::AIR
        }
    }
    let size = [384, 96];
    let fov = 2. * ((0.5 * FOV).tan() * f64::from(size[1]) / 1440.).atan();
    let gpu = Gpu::new(&wgpu::Instance::default(), None)?;
    let world = Domain::new_empty(FlatPool);
    let mut studio = Studio::new(&gpu, "flooded strip mirror", size);
    let natural = Style::natural();
    let style = Style {
        sky: "fn style_sky(ray:vec3f)->vec3f {return vec3f(0.,0.,1.);}".into(),
        light: "fn style_light(m:Material,p:vec3f,n:vec3f,sun:f32,env:vec3f)->vec3f {return vec3f(0.02,0.02,0.02);}".into(),
        air: "fn style_air(p:vec3f,c:vec3f)->vec3f {return c;}".into(),
        finish: "fn style_finish(uv:vec2f)->vec3f {return behind_at(uv);}".into(),
        ..natural
    };
    let mut renderer = Renderer::new(
        &gpu,
        size,
        studio.target.format(),
        style,
        Sun::default(),
        None,
    )?;
    let mut eye = Eye {
        renderer: &mut renderer,
        actors: &mut (),
    };
    let (distance, height) = (138.75_f64, 1.35_f64);
    let from = Location::new(-40.5 + distance, height, 95.);
    let pitch = (height + 0.08).atan2(distance);
    let target = from.translated([-8. * pitch.cos(), -8. * pitch.sin(), 0.]);
    let camera = Orbit {
        fov,
        ..orbit(target, -FRAC_PI_2, pitch, 8.)
    };
    world.mesh(target, 1800., 2, &mut studio.mesh);
    let lens = camera.lens(studio.mesh.anchor, size, world.sample(from).height);
    let mut settings = Settings {
        targets: false,
        ..Settings::default()
    };
    settings.picture.water.ripples = 0.;
    let frame = studio.picture(&mut eye, (&world, (&[], &[]), settings), &[], &lens)?;
    let mut blue_cols = 0usize;
    let mut peak_blue = 0u8;
    for x in 0..size[0] {
        let max_blue = (size[1] / 2 - 3..=size[1] / 2 + 3)
            .map(|y| {
                let p = frame.get_pixel(x, y);
                p[2].saturating_sub(p[0].max(p[1]))
            })
            .max()
            .unwrap_or(0);
        peak_blue = peak_blue.max(max_blue);
        if max_blue > 60 {
            blue_cols += 1;
        }
    }
    assert!(
        blue_cols * 100 < size[0] as usize * 5,
        "lifted water cleared the dark far bank into bright sky on {blue_cols}/{} columns (peak_blue={peak_blue})",
        size[0]
    );
    Ok(())
}
