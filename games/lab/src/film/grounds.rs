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
