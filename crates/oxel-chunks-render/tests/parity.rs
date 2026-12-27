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

#[test]
fn fallback_survives_fine_eviction_and_keeps_a_valid_hit() {
    use oxel_chunks::{
        horizon::{FALLBACK, Horizon},
        surface::Pages,
    };
    let view = Horizon::new(
        [0; 2],
        1.,
        5,
        [0., 0., 64.],
        0.0001,
        |_, _| [0., 32.],
        |lo, hi| lo[0] >= 0. || hi[0] > 0.,
    );
    let tiles = view.tiles();
    let read = |[x, y]: [i128; 2]| ((x % 16 + 1) as f32, y % 3 == 0);
    let mut pages = Pages::with_prefixes(1, &vec![4; tiles.len()], |i, out| {
        tiles[i].band(0, out, read);
        Ok(())
    })
    .unwrap();
    let gpu = oxel_chunks_render::SurfaceBuffer::for_pages(&view, &pages).unwrap();
    let mut publisher = gpu.publisher(1).unwrap();
    let rays = (0..32 * 16)
        .map(|i| {
            [
                (i % 32) as f32 + 0.25,
                (i / 32) as f32 + 0.25,
                64.,
                0.,
                0.,
                0.,
                -1.,
                80.,
            ]
        })
        .collect::<Vec<_>>();
    for x in [None, Some(0), Some(16)] {
        pages.begin();
        if let Some(i) = x {
            let id = (view.walk(&pages, rays[i])[0] - 1) as usize;
            let mut detail = [0; 240];
            tiles[id].band(16, &mut detail, read);
            pages.install_detail(id as u32, &detail).unwrap();
        }
        assert!(publisher.upload(&mut pages) > 0);
        assert_eq!(publisher.upload(&mut pages), 0);
        let run = gpu.first_hit(&rays, 0).unwrap();
        for (i, (g, &r)) in run.results.into_iter().zip(&rays).enumerate() {
            let h = view.walk(&pages, r);
            assert_eq!(h, g);
            let fine = x == Some((i % 32) / 16 * 16);
            let stride = if fine { 1 } else { 4 };
            assert_eq!(h[5], stride);
            assert_eq!(h[6], if fine { 0 } else { FALLBACK | h[0] });
            assert_eq!(h[1], (i as u32 % 16) / stride * stride);
            assert_eq!(f32::from_bits(h[4]), 63. - h[1] as f32);
            assert_ne!(h[0], 0);
        }
    }
    assert_eq!(pages.evictions(), 1);
}

#[test]
fn orbit_at_a_near_tangent_crossing_uses_the_inner_side_of_the_wall() {
    // Pixel (923, 747) at 2560 x 1440. A high cap on a different
    // face starts the walk outside the sea. The two directions are
    // the explicit ray and the same camera evaluated by basis vectors.
    let globe = orbit::Orbit::new(
        6_371_000.,
        8,
        |face, _, _| {
            if face == 3 { 8000f32.to_bits() } else { 1 }
        },
    );
    let mut rays = vec![];
    for (x, y) in [(0xbdc4052d, 0xbed256a9), (0xbdc40530, 0xbed256aa)] {
        for offset in -12i32..=12 {
            rays.push([
                4_787_820.,
                4_787_820.,
                0.,
                1.6 / 2560.,
                f32::from_bits(x),
                f32::from_bits(y),
                f32::from_bits(0x3f6f0e72_u32.wrapping_add_signed(offset)),
                5_000_000.,
            ]);
        }
    }
    let gpu = oxel_chunks_render::orbit(&globe, &rays, 0).unwrap();
    let edge = f64::from(f32::from_bits(globe.nodes()[1 + 183 / 8][183 % 8]));
    let mut sides = [0, 0];
    let sea = orbit::Orbit::new(6_371_000., 8, |_, _, _| 1);
    let plain = oxel_chunks_render::orbit(&sea, &rays, 0).unwrap();
    for ((r, got), uniform) in rays.iter().zip(&gpu.results).zip(&plain.results) {
        let [x, y, _, _, dx, dy, dz, _] = r.map(f64::from);
        let t = edge * x / (dz - edge * dx);
        let [a, b, c] = [x + t * dx, y + t * dy, t * dz];
        let height = (a * a + b * b + c * c).sqrt() - 6_371_000.;
        let j = 182 + u32::from(height >= 0.);
        sides[(j - 182) as usize] += 1;
        assert_eq!(sea.walk(*r)[2], j, "uniform sea, {r:?}");
        assert_eq!(uniform[2], j, "uniform sea on card, {r:?}");
        let cpu = globe.walk(*r);
        assert_eq!(&cpu[..4], &[1, 245, j, 255], "height {height}, ray {r:?}");
        assert_eq!((&got[..4], &got[5..]), (&cpu[..4], &cpu[5..]));
    }
    assert!(sides.into_iter().all(|n| n > 0));
}

#[test]
fn refitted_envelopes_travel_with_the_pages_and_survive_eviction() {
    use oxel_chunks::{horizon::Horizon, surface::Pages};
    let mut view = Horizon::new(
        [0; 2],
        1.,
        5,
        [0., 0., 2.],
        0.0001,
        |_, _| [0., 50.],
        |_, _| true,
    );
    let mut pages = Pages::with_prefixes(1, &vec![16; view.tiles().len()], |_, _| Ok(())).unwrap();
    let mut gpu = oxel_chunks_render::SurfaceBuffer::for_pages(&view, &pages).unwrap();
    gpu.upload(&mut pages);
    let mut publish = gpu.publisher(1).unwrap();
    let ray = [1., 1., 2., 0., 1., 0., 0., 12.];
    let old = view.walk(&pages, ray);
    assert_ne!(old[6], 0);
    let at = |xy| view.tiles().iter().position(|t| t.first == xy).unwrap() as u32;
    let ids = [at([0, 0]), at([16, 0])];
    for id in ids {
        pages.begin();
        pages.install_detail(id, &[0; 255]).unwrap();
        let mut changed = vec![];
        view.tighten_page(&pages, id, |n| changed.extend([n, n]));
        assert!(!changed.is_empty());
        assert!(publish.stage_with_bounds(&mut pages, &view, &mut changed) > 0);
        publish.submit();
        let expected = view.walk(&pages, ray);
        assert_eq!(expected[6], 0);
        assert!(expected[7] < old[7]);
        assert_eq!(gpu.first_hit(&[ray], 0).unwrap().results, [expected]);
    }
    assert_eq!(pages.evictions(), 1);
}

#[test]
fn a_shallow_wall_crossing_preserves_the_last_metre() {
    for (y, h) in [(-1., 1f32), (-1.0078125, -4f32)] {
        let view = orbit::Orbit::new(4_194_304., 1, |face, i, _| {
            (if face != 0 {
                2048f32
            } else if i == 0 {
                h
            } else {
                -100.
            })
            .to_bits()
        });
        let ray = [4_195_328., y, 0., 0., -1., 1. / 1024., 0., 1050.];
        let cpu = view.walk(ray);
        let gpu = oxel_chunks_render::orbit(&view, &[ray], 0).unwrap();
        assert_eq!(cpu[..4], [1, 0, 1, 1]);
        assert!((f32::from_bits(cpu[4]) - (1024. - h)).abs() < 0.1);
        assert_eq!(&gpu.results[0][..4], &cpu[..4]);
    }
}

#[test]
fn rising_ray_includes_the_top_at_a_refitted_tile_entry() {
    use oxel_chunks::{horizon::Horizon, surface::Pages};
    let mut view = Horizon::new(
        [0; 2],
        1.,
        4,
        [-1., 1., 0.],
        0.125,
        |_, _| [-10., 10.],
        |_, _| true,
    );
    let mut pages = Pages::with_limit(4, 4);
    for (i, tile) in view.tiles().iter().enumerate() {
        pages
            .install(
                i as u32,
                &tile.generate(|[x, _]| (if x < 0 { -1. } else { 1. }, false)),
            )
            .unwrap();
    }
    let ray = [-1., 1., 0., 0.125, 1., 0., 1., 8.];
    let hit = view.walk(&pages, ray);
    assert_ne!(hit[0], 0);
    view.tighten_page(&pages, hit[0] - 1, |_| {});
    assert_eq!(view.walk(&pages, ray)[..7], hit[..7]);
    let mut gpu = oxel_chunks_render::SurfaceBuffer::for_pages(&view, &pages).unwrap();
    gpu.upload(&mut pages);
    assert_eq!(gpu.first_hit(&[ray], 0).unwrap().results[0][..7], hit[..7]);
}
