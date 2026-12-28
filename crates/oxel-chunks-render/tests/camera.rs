use oxel_chunks::{horizon::Horizon, orbit::Orbit, surface::Pages};
use oxel_chunks_render::{
    SurfaceBuffer,
    camera::{self, Camera},
};
use std::io;

// Exercise partial workgroups and padded readback rows.
const W: usize = 17;
const H: usize = 11;

fn rays(cam: &Camera) -> Vec<[f32; 8]> {
    (0..W * H).map(|i| cam.ray(i, W, H)).collect()
}

#[test]
fn terrain_image_keeps_coarse_feedback_alongside_the_hit() -> io::Result<()> {
    let cam = Camera {
        eye: [0.25, 0.25, 4.],
        forward: [0., 0., -1.],
        right: [1., 0., 0.],
        down: [0., -1., 0.],
        cone: 0.125,
        far: 64.,
    };
    let view = Horizon::new(
        [0; 2],
        1.,
        4,
        cam.eye,
        cam.cone,
        |_, _| [-1., 1.],
        |_, _| true,
    );
    let mut pages = Pages::with_prefixes(1, &vec![2; view.tiles().len()], |i, band| {
        view.tiles()[i].band(0, band, |[x, _]| (0., x < 0));
        Ok(())
    })?;
    let mut gpu = SurfaceBuffer::for_pages(&view, &pages)?;
    gpu.upload(&mut pages);
    let image = gpu.camera(&cam, W, H, 1)?;
    assert_eq!(image.samples_ms.len(), 1);
    assert_eq!(image.results, gpu.first_hit(&rays(&cam), 0)?.results);
    assert!(
        image
            .results
            .iter()
            .all(|r| r[0] != 0 && r[5] == 2 && r[6] == (r[0] | 1 << 31))
    );
    assert!(image.results.iter().any(|r| r[3] == 255));
    assert!(image.results.iter().any(|r| r[3] == 1));
    Ok(())
}

#[test]
fn orbital_image_matches_explicit_rays_across_the_limb() -> io::Result<()> {
    let cam = Camera {
        eye: [150., 0., 0.],
        forward: [-1., 0., 0.],
        right: [0., 1., 0.],
        down: [0., 0., -1.],
        cone: 0.125,
        far: 500.,
    };
    let globe = Orbit::new(100., 5, |_, i, j| (i + j) & 1);
    let image = camera::orbit(&globe, &cam, W, H, 0)?;
    assert_eq!(
        image.results,
        oxel_chunks_render::orbit(&globe, &rays(&cam), 0)?.results
    );
    assert!(image.results.iter().any(|r| r[0] == 0));
    assert!(image.results.iter().any(|r| r[0] != 0));
    Ok(())
}
