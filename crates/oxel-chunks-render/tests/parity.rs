use oxel_chunks::*;

fn a(x: i128, y: i128, z: i128) -> Address {
    Address::flat(4, [x, y, z])
}
fn solid(material: u16) -> Voxel {
    Voxel {
        material,
        density: 0,
    }
}

#[test]
fn shader_agrees_cell_by_cell() {
    let mut s = RayScene::new(a(0, 0, 0), 1., 12);
    s.insert(
        a(-1, 0, 0),
        RayBrick::volume(|[i, j, k]| solid((i + j * 16 + k * 256 + 1) as u16)),
    );
    s.insert(
        a(0, 0, 0),
        RayBrick::columns(|i, j| ColumnSample {
            material: 7,
            height: (i + j) as f32 / 2.,
            water: 6.5,
        }),
    );
    s.insert(
        a(0, 0, 1),
        RayBrick::volume(|[x, y, z]| Voxel {
            material: 0,
            density: ((x / 4 + y / 8 + z / 2) * 8) as u16,
        }),
    );
    s.insert(
        a(1, 0, 0),
        RayBrick::volume(|[i, j, k]| solid(u16::from(i == 12 || j == 4 || k == 4))).prefix(4),
    );
    let v = s.snapshot();
    let mut rays = Vec::new();
    for n in 0..4096 {
        let [i, j, k] = [(n % 16) as f32, (n / 16 % 16) as f32, (n / 256) as f32];
        rays.push(v.input([i - 15.5, j + 0.5, k + 0.5], [1., 0., 0.], 0., 1.));
        rays.push(v.input([i * 2. + 0.25, j + 0.25, k + 33.], [0., 0., -1.], 0., 55.));
        rays.push(v.input(
            [i * 2. + 0.1, j + 0.35, k + 20.],
            [0.13, -0.31, -1.],
            0.2,
            60.,
        ));
        rays.push(v.input([33., j, k], [-1., 0., 0.], 0., 100.));
    }
    let run = oxel_chunks_render::dispatch(v.nodes(), v.words(), &rays, 0).unwrap();
    println!("{} checked {} rays", run.adapter, rays.len());
    for (r, gpu) in rays.into_iter().zip(run.results) {
        let cpu = v.walk(r);
        assert_eq!((&cpu[..4], &cpu[6..]), (&gpu[..4], &gpu[6..]), "ray {r:?}");
        for k in [4, 5] {
            assert!(
                (f32::from_bits(cpu[k]) - f32::from_bits(gpu[k])).abs() < 0.0001,
                "ray {r:?} {cpu:?} {gpu:?}"
            );
        }
    }
}

#[test]
fn distant_fractional_surface_keeps_its_local_height() {
    let mut scene = RayScene::new(a(0, 0, 0), 1., 1);
    scene.insert(
        a(0, 0, -62500),
        RayBrick::columns(|_, _| ColumnSample {
            height: 1. / 128.,
            water: 0.,
            material: 9,
        }),
    );
    let view = scene.snapshot();
    let r = view.input([0.5, 0.5, 0.], [0., 0., -1.], 0., 1_000_001.);
    let answer = view.walk(r);
    let hit = view.decode(r, answer).hit.expect("thin remote surface");
    assert_eq!(
        (hit.cell, hit.material, hit.side),
        ([0; 3], 9, Some(Side::Up))
    );
    assert_eq!(
        oxel_chunks_render::dispatch(view.nodes(), view.words(), &[r], 0)
            .unwrap()
            .results[0],
        answer
    );
}

#[test]
fn shallow_column_tops_belong_to_the_cell_below_the_integer_level() {
    let mut scene = RayScene::new(a(0, 0, 0), 1., 1);
    scene.insert(
        a(0, 0, 0),
        RayBrick::columns(|_, j| ColumnSample {
            height: if j % 2 == 0 { (j + 1) as f32 } else { j as f32 },
            water: if j % 2 == 0 { 0. } else { (j + 1) as f32 },
            material: 8,
        }),
    );
    let view = scene.snapshot();
    let mut rays = vec![];
    let mut expected = vec![];
    for j in 0..16 {
        for n in 1..128 {
            let x = (n % 14) as f32 + 0.35;
            let slope = n as f32 / 4096. + 0.0123;
            let from = [
                -155.75,
                j as f32 + 0.5,
                (j + 1) as f32 + slope * (155.75 + x),
            ];
            rays.push(view.input(from, [1., 0., -slope], 0., 200.));
            expected.push([x as u32, j, j]);
        }
    }
    let gpu = oxel_chunks_render::dispatch(view.nodes(), view.words(), &rays, 0).unwrap();
    for ((r, card), target) in rays.into_iter().zip(gpu.results).zip(expected) {
        for packed in [view.walk(r), card] {
            let hit = view.decode(r, packed).hit.expect("column top");
            assert_eq!((hit.cell, hit.side), (target, Some(Side::Up)), "{r:?}");
        }
    }
}

#[test]
fn a_ray_can_cross_the_limb_and_the_seam_of_two_faces() {
    let view = orbit::Orbit::new(1000., 5, |face, i, j| {
        (((u32::from(face) + i + j) % 3) as f32 * 4.).to_bits() | (j & 1)
    });
    let mut rays = vec![];
    for i in 0..256 {
        let u = i as f32 / 128. - 1.;
        rays.push([1100., 0., 0., 0.01, -1., u * 3., 0.3, 3000.]);
        rays.push([1200., 1190., 0., 0.01, -1., -0.8, u, 3000.]);
    }
    let gpu = oxel_chunks_render::orbit(&view, &rays, 0).unwrap();
    let mut faces = std::collections::BTreeSet::new();
    for (ray, result) in rays.into_iter().zip(gpu.results) {
        let cpu = view.walk(ray);
        assert_eq!(&cpu[..4], &result[..4], "{ray:?}");
        assert!((f32::from_bits(cpu[4]) - f32::from_bits(result[4])).abs() < 0.05);
        faces.insert(cpu[0]);
    }
    assert!(faces.is_superset(&[0, 1, 2].into_iter().collect()));
}

#[test]
fn persistent_view_replaces_only_the_evicted_page() {
    use oxel_chunks::{horizon::Horizon, surface::Pages};
    let big = 1_i128 << 95;
    let view = Horizon::new(
        [big, -big],
        1.,
        8,
        [0., 0., 10.],
        0.125,
        |_, _| [-1., 6.],
        |_, _| true,
    );
    let rays = [
        [1., 2., 10., 0.01, 0., 0., -1., 20.],
        [190., 3., 10., 0.125, 0., 0., -1., 20.],
    ];
    let mut gpu = oxel_chunks_render::SurfaceBuffer::for_view(&view, 1).unwrap();
    let mut pages = Pages::with_limit(1, view.tiles().len());
    for (i, r) in rays.iter().enumerate() {
        pages.begin();
        let id = view.walk(&pages, *r)[6];
        let tile = view.tiles()[(id - 1) as usize];
        assert_eq!(tile.step == 1, i == 0);
        let page = tile.generate(|[x, y]| {
            assert!(x.abs_diff(big) < 256 && y.abs_diff(-big) < 256);
            (3., false)
        });
        pages.install(id - 1, &page).unwrap();
        assert_eq!(gpu.upload(&mut pages), 1028 + i * 4);
        let run = gpu.first_hit(&rays, 0).unwrap();
        for (r, g) in rays.iter().zip(run.results) {
            assert_eq!(view.walk(&pages, *r), g);
        }
        assert_eq!(gpu.upload(&mut pages), 0);
        assert_eq!(view.walk(&pages, *r)[0], id);
    }
}

#[test]
fn a_top_exactly_on_a_horizontal_exit_belongs_to_the_next_column() {
    for drop in [false, true] {
        let mut scene = RayScene::new(a(0, 0, 0), 1., 1);
        scene.insert(
            a(0, 0, 0),
            RayBrick::columns(|i, j| ColumnSample {
                height: if j > 0 {
                    16.
                } else if drop && i >= 5 {
                    0.
                } else {
                    1.
                },
                water: 0.,
                material: 8,
            }),
        );
        let view = scene.snapshot();
        let ray = view.input(
            [-155., 0.5, f32::from_bits(0x408acfca)],
            [1., 0., f32::from_bits(0xbcaae610)],
            0.,
            200.,
        );
        let gpu = oxel_chunks_render::dispatch(view.nodes(), view.words(), &[ray], 0).unwrap();
        for result in [view.walk(ray), gpu.results[0]] {
            assert_eq!(
                view.decode(ray, result).hit.map(|h| h.cell),
                (!drop).then_some([5, 0, 0])
            );
        }
    }
}

#[test]
fn vertical_rays_cannot_fall_between_decimal_tile_edges() {
    use oxel_chunks::{horizon::Horizon, surface::Pages};
    let view = Horizon::new(
        [0, 0],
        0.1,
        6,
        [0., 0., 2.],
        0.00001,
        |_, _| [1., 4.],
        |_, _| true,
    );
    let mut pages = Pages::with_limit(view.tiles().len(), view.tiles().len());
    for id in 0..view.tiles().len() {
        pages.install(id as u32, &[3_f32.to_bits(); 256]).unwrap();
    }
    let mut gpu = oxel_chunks_render::SurfaceBuffer::for_view(&view, view.tiles().len()).unwrap();
    gpu.upload(&mut pages);
    let rays = [[f32::from_bits(0xc04cccce), 0.5, 5., 0., 0., 0., -1., 10.]];
    let run = gpu.first_hit(&rays, 0).unwrap();
    for result in [view.walk(&pages, rays[0]), run.results[0]] {
        assert_ne!(result[0], 0);
        assert_eq!(result[1], 15);
    }
    let mut small = Pages::new(1);
    small.install(0, &[3_f32.to_bits(); 256]).unwrap();
    let tile = view.tiles()[16];
    let [x, y] = tile.first.map(|i| (i as f32 + 0.5) * 0.1);
    assert_eq!(view.walk(&small, [x, y, 5., 0., 0., 0., -1., 10.])[6], 17);
}

#[test]
fn width_changes_the_angular_stride_before_a_seam() {
    let g = orbit::Orbit::new(90., 3, |f, i, j| {
        if (f, i, j) == (0, 6, 4) {
            55f32.to_bits() | 1
        } else {
            0
        }
    });
    let rays = [0., 2., 8.].map(|w| [100., 120., 0., w, 0., -2., 0., 100.]);
    let gpu = oxel_chunks_render::orbit(&g, &rays, 0).unwrap();
    for (r, got) in rays.into_iter().zip(gpu.results) {
        let cpu = g.walk(r);
        assert_eq!((&cpu[..4], &cpu[5..]), (&got[..4], &got[5..]));
    }
    assert_eq!(
        g.walk(rays[1]),
        [1, 3, 2, 255, 20_f32.to_bits(), 2, 0, (3 << 16) | 3]
    );
    assert_eq!(g.walk(rays[0])[5], 3);
    assert_eq!(g.walk(rays[2])[0], 0);
}

#[test]
fn the_last_of_31_columns_in_a_page_can_stop_the_ray() {
    use oxel_chunks::{horizon::Horizon, surface::Pages};
    let view = Horizon::new(
        [0; 2],
        1.,
        4,
        [0.25, 0., 1.],
        0.001,
        |_, _| [0., 2.],
        |_, hi| hi[0] > 0. && hi[1] > 0.,
    );
    assert_eq!(view.tiles().len(), 1);
    let page = view.tiles()[0].generate(|ij| (if ij == [15, 15] { 2. } else { 0. }, false));
    let mut pages = Pages::with_limit(1, 1);
    pages.install(0, &page).unwrap();
    let mut gpu = oxel_chunks_render::SurfaceBuffer::for_view(&view, 1).unwrap();
    gpu.upload(&mut pages);
    // Offset the diagonal so it crosses each of 15 x and 15 y planes separately.
    let ray = [0.25, 0., 1., 0.001, 1., 1., 0., 24.];
    let run = gpu.first_hit(&[ray], 0).unwrap();
    for hit in [view.walk(&pages, ray), run.results[0]] {
        assert_eq!(hit[..4], [1, 15, 15, 1]);
        assert_eq!(hit[7] & 65535, 31);
    }
}
