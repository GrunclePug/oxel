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
