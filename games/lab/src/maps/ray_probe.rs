//! Time the resident first-hit pass alone. Sampling the real generators,
//! producing camera rays, reading back and checking them are outside the pass.
mod bounds;
mod sides;
mod stream;
mod world;

use oxel_chunks::{Address, ColumnSample, RayBrick, RayScene};
use oxel_divide::{Divide, Scenario};
use oxel_ground::{CELL, Geology};
use oxel_planet::{
    globe::index,
    sphere::{RADIUS, unit},
    store::Globe,
};

#[test]
#[ignore = "explicit Vulkan first-hit measurement"]
fn first_hit() -> std::io::Result<()> {
    let check = std::env::var_os("OXEL_RAY_SMALL").is_some();
    let (width, height, repeats) = if check {
        (160, 90, 3)
    } else {
        (2560, 1440, 40)
    };
    let divide = Divide::new(Scenario::ProvingGround, 42);
    for name in ["Lake", "Divide", "Orbit"] {
        let orbit = name == "Orbit";
        let pitch = if orbit { 4000. } else { CELL };
        let planet = orbit.then(|| Globe::new(42, 8));
        let address = |x, y, z| {
            if orbit {
                Address::planet(0, 8, [128 + x, 128 + y, z]).expect("on one face")
            } else {
                Address::flat(8, [x, y, z])
            }
        };
        let mut scene = RayScene::new(address(0, 0, 0), pitch as f32, 0);
        for j in -8..8 {
            for i in -8..8 {
                let mut heights = [[0.; 2]; 256];
                for (k, v) in heights.iter_mut().enumerate() {
                    let ij = [i * 16 + (k % 16) as i128, j * 16 + (k / 16) as i128];
                    let [x, y] = ij.map(|n| (n as f64 + 0.5) * pitch);
                    *v = if let Some(g) = &planet {
                        // Nadir chart. Express the curved patch in the camera's tangent frame.
                        let z = (RADIUS * RADIUS - x * x - y * y).sqrt();
                        let id = g.sphere.cell(g.sphere.turned(unit([z, x, y])), g.level);
                        let land = f64::from(g.mean(index(id)));
                        [(z - RADIUS + land) / pitch, (z - RADIUS) / pitch]
                    } else {
                        let c = if name == "Lake" {
                            super::lake::column([x, y])
                        } else {
                            divide.column(ij)
                        };
                        [c.height / pitch, c.water_level.unwrap_or(c.height) / pitch]
                    };
                }
                let lo = heights
                    .iter()
                    .map(|v| (v[0] / 16.).floor() as i128)
                    .min()
                    .expect("land");
                let hi = heights
                    .iter()
                    .map(|v| (v[0].max(v[1]) / 16.).floor() as i128)
                    .max()
                    .expect("surface");
                for z in lo..=hi {
                    let b = RayBrick::columns(|x, y| {
                        let [height, water] =
                            heights[(x + y * 16) as usize].map(|v| (v - 16. * z as f64) as f32);
                        ColumnSample {
                            height,
                            water,
                            material: 1,
                        }
                    });
                    scene.insert(address(i, j, z), b);
                }
            }
        }
        let view = scene.snapshot();
        let mut rays = Vec::with_capacity(width * height);
        for y in 0..height {
            for x in 0..width {
                let u = (x as f32 + 0.5 - width as f32 * 0.5) * 1.6 / width as f32;
                let v = (y as f32 + 0.5 - height as f32 * 0.5) * 1.6 / width as f32;
                let (eye, dir, far) = if orbit {
                    ([0., 0., 400_000.], [u, v, -1.], 1_000_000.)
                } else {
                    ([-2., -7., 4.], [u, 1., -0.45 - v], 100.)
                };
                rays.push(view.input(eye, dir, 1.6 / width as f32, far));
            }
        }
        let mut run = oxel_chunks_render::dispatch(view.nodes(), view.words(), &rays, repeats)?;
        let mut hits = 0;
        for (i, r) in run.results.iter().enumerate() {
            hits += usize::from(r[0] != 0);
            if i % 997 == 0 {
                assert_eq!(r[..4], view.walk(rays[i])[..4], "pixel {i}");
            }
        }
        assert!(hits > 0);
        let t = &mut run.samples_ms;
        t.sort_by(f64::total_cmp);
        println!(
            "{} {name} {width}x{height} {hits}/{} hits, {repeats} passes, GPU ms min {:.3} median {:.3} p95 {:.3}",
            run.adapter,
            rays.len(),
            t[0],
            t[t.len() / 2],
            t[(t.len() * 95).div_ceil(100) - 1]
        );
    }
    Ok(())
}
