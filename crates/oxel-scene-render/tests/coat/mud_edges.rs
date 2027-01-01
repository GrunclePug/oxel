//! Splattered mud edges on a painted door must follow organic outlines, not the 0°/90° texel grid.
use oxel_coat::{Air, Base, Coat, Lump, Motion, STUFFS, Stuff, Surface, shapes::Mesh, splash};
use oxel_ground::{Column, Domain, Location};
use oxel_ground_render::{
    Actors, Gpu, Renderer, Scene, Settings, Style, Sun, camera::Orbit, offscreen,
};
use oxel_scene_render::coat::{Coats, Paint};
use std::{f64::consts::PI, sync::Arc};

/// Compute an 18-bin (10° per bin, mod 180°) edge-direction histogram weighted by isotropic
/// Gaussian-derivative gradient magnitude (`sigma = 1.6 px`, removing 1-pixel raster staircasing
/// while keeping texel-grid squares sharp) on a scalar field `mask` of dimensions `width x height`.
/// Returns `(bins, axial_mean, oblique_mean, max_axial, edge_pixels)`.
fn edge_angle_histogram(
    mask: &[f64],
    width: usize,
    height: usize,
    margin: usize,
    min_grad: f64,
) -> ([f64; 18], f64, f64, f64, usize) {
    const SIGMA: f64 = 1.6;
    const RAD: usize = 5;
    let mut g = [0.0f64; 2 * RAD + 1];
    let mut g_sum = 0.0;
    for (idx, slot) in g.iter_mut().enumerate() {
        let k = idx as f64 - RAD as f64;
        *slot = (-0.5 * (k / SIGMA).powi(2)).exp();
        g_sum += *slot;
    }
    for v in &mut g {
        *v /= g_sum;
    }
    let dg: [f64; 2 * RAD + 1] = std::array::from_fn(|idx| {
        let k = idx as f64 - RAD as f64;
        -(k / (SIGMA * SIGMA)) * g[idx]
    });
    let mut bx = vec![0.0f64; width * height];
    let mut dx = vec![0.0f64; width * height];
    for y in 0..height {
        let row = y * width;
        for x in RAD..(width - RAD) {
            let (mut sb, mut sd) = (0.0, 0.0);
            for idx in 0..(2 * RAD + 1) {
                let v = mask[row + x + idx - RAD];
                sb += v * g[idx];
                sd += v * dg[idx];
            }
            bx[row + x] = sb;
            dx[row + x] = sd;
        }
    }
    let mut bins = [0.0f64; 18];
    let mut edges = 0usize;
    let m = margin.max(RAD);
    for y in m..(height - m) {
        for x in m..(width - m) {
            let (mut gx, mut gy) = (0.0, 0.0);
            for idx in 0..(2 * RAD + 1) {
                let row = (y + idx - RAD) * width + x;
                gx += dx[row] * g[idx];
                gy += bx[row] * dg[idx];
            }
            let mag = gx.hypot(gy);
            if mag < min_grad {
                continue;
            }
            edges += 1;
            // Edge tangent angle in [0, 180) degrees (perpendicular to gradient).
            let mut deg = (gy.atan2(gx) * 180. / PI + 90.).rem_euclid(180.);
            if deg >= 180. {
                deg = 0.;
            }
            // Centre bin 0 at 0° (±5°) and bin 9 at 90° (±5°).
            let bin = (((deg + 5.).rem_euclid(180.)) / 10.).floor() as usize % 18;
            bins[bin] += mag;
        }
    }
    let total: f64 = bins.iter().sum();
    if total > 0. {
        for b in &mut bins {
            *b /= total;
        }
    }
    let axial_mean = 0.5 * (bins[0] + bins[9]);
    let max_axial = bins[0].max(bins[9]);
    let oblique: f64 = bins
        .iter()
        .enumerate()
        .filter(|&(i, _)| !matches!(i, 0 | 1 | 8 | 9 | 10 | 17))
        .map(|(_, &v)| v)
        .sum();
    let oblique_mean = oblique / 12.;
    (bins, axial_mean, oblique_mean, max_axial, edges)
}

#[test]
fn square_grid_splatter_fails_angle_histogram_check() {
    // Reproduces the legacy square-cell / '+'-cross pattern: axial bins spike far above oblique.
    let (w, h) = (256usize, 256usize);
    let mut mask = vec![0.0f64; w * h];
    let cell = 12usize;
    for cy in 2..(h / cell - 2) {
        for cx in 2..(w / cell - 2) {
            let hash = (cx * 73856093) ^ (cy * 19349663);
            if hash % 5 == 0 {
                // Draw a 1-cell square or '+' cross aligned with the grid.
                for (dx, dy) in [(0isize, 0isize), (1, 0), (-1, 0), (0, 1), (0, -1)] {
                    let nx = (cx as isize + dx) as usize;
                    let ny = (cy as isize + dy) as usize;
                    for py in (ny * cell)..((ny + 1) * cell) {
                        for px in (nx * cell)..((nx + 1) * cell) {
                            mask[py * w + px] = 1.0;
                        }
                    }
                }
            }
        }
    }
    let (_, axial, oblique, _, edges) = edge_angle_histogram(&mask, w, h, 8, 0.04);
    assert!(edges > 500, "too few edges: {edges}");
    let ratio = axial / oblique.max(1e-9);
    assert!(
        ratio > 5.0,
        "square-grid detector should flag grid-aligned crosses (axial/oblique={ratio:.2})"
    );
}

#[test]
fn splattered_door_has_no_axial_grid_peak() {
    const SIZE: u32 = 512;
    let gpu = Gpu::new(&wgpu::Instance::default(), None).expect("a graphics driver");
    let mut renderer = Renderer::new(
        &gpu,
        [SIZE; 2],
        wgpu::TextureFormat::Rgba8Unorm,
        Style::natural(),
        Sun {
            azimuth: 185.,
            elevation: 40.,
        },
        None,
    )
    .unwrap();
    let mut coats = Coats::default();
    coats.restyle(&renderer.kit(&gpu)).unwrap();

    // 1.2 m x 0.8 m door panel at the pickup body's 2 cm texel pitch.
    let pane = Mesh {
        corners: vec![
            [-0.6, -0.4, 0.],
            [-0.6, 0.4, 0.],
            [0.6, 0.4, 0.],
            [0.6, -0.4, 0.],
        ],
        normals: vec![[0., 0., -1.]; 4],
        triangles: vec![[0, 1, 2], [2, 3, 0]],
    };
    let surface = Arc::new(Surface::new(&pane.corners, &pane.triangles, 0.02));
    let shape = coats.shape(&gpu, &pane, &surface);
    let thing = coats.thing(
        &gpu,
        shape,
        Paint {
            colour: [0.65, 0.72, 0.78],
            rough: 0.3,
            metal: 0.,
        },
    );
    let mut coat = Coat::new(surface.clone(), Base::PAINT);
    let motion = Motion::default();

    // Throw realistic wet mud splashes from varied angles across the door.
    let throws = [
        ([-0.28, -0.16, -0.02], [1.4, 1.8, 5.5], 0.14, 0.011, 0.014),
        ([0.18, -0.14, -0.02], [-2.1, 1.4, 5.0], 0.16, 0.012, 0.016),
        ([-0.05, 0.04, -0.02], [0.8, 2.2, 4.8], 0.18, 0.010, 0.015),
        ([0.30, 0.08, -0.02], [-1.7, 0.9, 5.4], 0.12, 0.009, 0.010),
        ([-0.32, 0.12, -0.02], [2.4, -0.7, 4.6], 0.15, 0.013, 0.015),
        ([0.04, -0.22, -0.02], [-0.9, 2.6, 4.2], 0.16, 0.011, 0.018),
        ([-0.15, 0.18, -0.02], [1.1, 1.1, 5.8], 0.13, 0.008, 0.009),
        ([0.22, -0.02, -0.02], [-2.5, -1.2, 4.9], 0.14, 0.010, 0.012),
    ];
    let mut mud_total = 0.;
    for (at, velocity, wide, piece, mud_kg) in throws {
        let mut kg = [0.; STUFFS];
        kg[Stuff::Mud as usize] = mud_kg;
        kg[Stuff::Water as usize] = mud_kg * 0.48;
        let lump = Lump {
            at,
            velocity,
            wide,
            piece,
            kg,
        };
        let _ = splash(&mut coat, &motion, &lump, 0.1);
        mud_total += mud_kg;
    }
    let mut gone = vec![];
    coat.step(&motion, &Air::default(), 1. / 60., &mut gone);
    let stayed = coat.by_stuff()[Stuff::Mud as usize];
    assert!(
        stayed > 0.5 * mud_total,
        "expected mud to stick on door: stayed={stayed:.5} of {mud_total:.5}"
    );

    let world = Domain::new_empty(|_: [f64; 2]| Column::default());
    let mut mesh = oxel_ground::Mesh::default();
    let target_loc = Location::new(0., 3., 0.);
    let orbit = Orbit {
        target: target_loc,
        yaw: 0.,
        pitch: 0.,
        range: 1.0,
        ..Orbit::default()
    };
    world.mesh(orbit.target, 300., 2, &mut mesh);
    let lens = orbit.lens(mesh.anchor, [SIZE; 2], 0.);
    let target = offscreen(&gpu.device, [SIZE; 2]);
    let view = target.create_view(&Default::default());

    coats.show(&gpu, thing, &coat, target_loc, [0., 0., 0., 1.]);
    let mut cmd = gpu.device.create_command_encoder(&Default::default());
    renderer.draw(
        &gpu,
        &mut cmd,
        &view,
        Scene {
            mesh: &mesh,
            lens: &lens,
            settings: Settings {
                rays: false,
                ..Settings::default()
            },
            particles: &[],
            imprints: None,
            foam: &[],
            swell: None,
            wakes: &[],
            churns: &[],
            flames: &[],
            globe: None,
        },
        &mut coats,
    );
    gpu.queue.submit([cmd.finish()]);
    let rgba = gpu.read_pixels(&target).expect("read rendered door");

    let w = SIZE as usize;
    let h = SIZE as usize;
    // Extract mudness on the interior of the door pane: clean bright paint has high luminance,
    // while wet brown mud is dark.
    let mut mask = vec![0.0f64; w * h];
    let mut muddy_px = 0usize;
    let (mut min_l, mut max_l) = (1.0f64, 0.0f64);
    for y in 0..h {
        for x in 0..w {
            let i = y * w + x;
            let r = f64::from(rgba[i * 4]) / 255.;
            let g = f64::from(rgba[i * 4 + 1]) / 255.;
            let b = f64::from(rgba[i * 4 + 2]) / 255.;
            let luma = 0.2126 * r + 0.7152 * g + 0.0722 * b;
            let mud = (1. - luma).clamp(0., 1.);
            mask[i] = mud;
            if (80..(w - 80)).contains(&x) && (80..(h - 80)).contains(&y) {
                min_l = min_l.min(luma);
                max_l = max_l.max(luma);
                if mud > 0.45 {
                    muddy_px += 1;
                }
            }
        }
    }
    let (bins, axial, oblique, max_axial, edges) = edge_angle_histogram(&mask, w, h, 80, 0.03);
    let ratio = axial / oblique.max(1e-9);
    let max_ratio = max_axial / oblique.max(1e-9);
    println!(
        "stayed={stayed:.4} kg, luma=[{min_l:.3}, {max_l:.3}], muddy_px={muddy_px}, edges={edges}, axial={axial:.4}, max_axial={max_axial:.4}, oblique={oblique:.4}, axial/oblique={ratio:.2}, max_axial/oblique={max_ratio:.2}"
    );
    println!(
        "bins(0..170 by 10deg): {:?}",
        bins.map(|v| (v * 1000.).round() / 10.)
    );
    assert!(
        muddy_px > 2_000 && edges > 1_000,
        "door needs visible mud splatter for histogram check (muddy_px={muddy_px}, edges={edges})"
    );
    assert!(
        ratio < 1.25 && max_ratio < 1.35,
        "mud edges still peak along 0°/90° grid: axial/oblique={ratio:.2}, max_axial/oblique={max_ratio:.2}, bins={bins:?}"
    );
}
