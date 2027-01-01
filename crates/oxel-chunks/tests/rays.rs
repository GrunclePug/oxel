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
fn heights_water_clouds_and_empty_space() {
    let mut s = RayScene::new(a(0, 0, 0), 0.5, 37);
    let empty = s.snapshot();
    let cast = |v: &RaySnapshot, x: f32| v.ray([x, 1., 24.], [0., 0., -4.], 0., 100.);
    assert_eq!(cast(&empty, 1.).nodes, 0);
    s.insert(
        a(0, 0, 0),
        RayBrick::columns(|x, _| ColumnSample {
            height: 3.25,
            material: 9,
            water: if x < 8 { 6.5 } else { 0. },
        }),
    );
    s.insert(
        a(0, 0, 1),
        RayBrick::volume(|_| Voxel {
            material: 0,
            density: 64,
        }),
    );
    let view = s.snapshot();
    for (x, material, distance, h) in [(1., WATER, 20.75, 6), (6., 9, 22.375, 3)] {
        let r = cast(&view, x);
        assert_eq!(r.optical_depth, 2.);
        assert_eq!(r.steps, 2);
        let hit = r.hit.unwrap();
        assert_eq!(hit.cell, [(2. * x) as u32, 2, h]);
        assert_eq!(
            (hit.distance, hit.material, hit.side, hit.version),
            (distance, material, Some(Side::Up), 37)
        );
    }
    assert!(cast(&view, 8.).hit.is_none());
    assert_eq!(
        view.ray([1., 1., 0.5], [0., 1., 0.], 0., 7.)
            .hit
            .unwrap()
            .side,
        None
    );
    assert!(view.ray([0., 1., 1.], [-1., 0., 0.], 0., 7.).hit.is_none());
    assert_eq!(cast(&empty, 1.).nodes, 0);
}

#[test]
fn no_marching_across_the_void_or_uniform_blocks() {
    let base = 1i128 << 100;
    let mut s = RayScene::new(a(base, 0, 0), 1., 12);
    s.insert(a(base + 62500, 0, 0), RayBrick::volume(|_| solid(11)));
    let v = s.snapshot();
    let r = v.ray([0., 1., 1.], [1., 0., 0.], 0., 1_000_001.);
    assert_eq!(
        (r.nodes, r.steps, r.hit.unwrap().distance),
        (1, 1, 1_000_000.)
    );
    let r = v.ray([0., 1., 1.], [1., 0., 0.], 0., 1_000_000.);
    assert!(r.hit.is_none());
    let mut s = RayScene::new(a(0, 0, 0), 1., 12);
    s.insert(
        a(0, 0, 0),
        RayBrick::volume(|[i, j, k]| solid(if j == 0 || i >= 8 && k > 1 { 2 } else { 0 })),
    );
    let r = s.snapshot().ray([-1., 10., 9.], [1., 0., 0.], 0., 24.);
    assert_eq!((r.steps, r.hit.unwrap().distance), (2, 9.));
}

#[test]
fn all_cells_and_faces_use_the_original_array() {
    let mut s = RayScene::new(a(0, 0, 0), 1., 1);
    s.insert(
        a(-1, 0, 0),
        RayBrick::volume(|[i, j, k]| solid((i + j * 16 + k * 256 + 1) as u16)),
    );
    let v = s.snapshot();
    for n in 0..4096 {
        let [i, j, k] = [n % 16, n / 16 % 16, n / 256];
        let r = v.ray(
            [i as f32 - 15.5, j as f32 + 0.5, k as f32 + 0.5],
            [1., 0., 0.],
            0.,
            1.,
        );
        let hit = r.hit.unwrap();
        assert_eq!(hit.cell, [i, j, k]);
        assert_eq!(u32::from(hit.material), n + 1);
    }
    for (axis, sign, side) in [
        (0, 1., Side::West),
        (1, 1., Side::South),
        (2, 1., Side::Down),
        (0, -1., Side::East),
        (1, -1., Side::North),
        (2, -1., Side::Up),
    ] {
        let mut from = [-8., 8., 8.];
        from[axis] -= sign * 12.;
        let mut dir = [0.; 3];
        dir[axis] = sign;
        let hit = v.ray(from, dir, 0., 20.).hit.unwrap();
        assert_eq!((hit.side, hit.distance), (Some(side), 4.));
    }
}

#[cfg(feature = "disk")]
#[test]
fn bounds_follow_the_commit_and_only_visible_bands_load() {
    let dir = tempfile::tempdir().unwrap();
    let schema = [Quantity {
        id: 11,
        merge: Merge::RayReplace,
    }];
    let path = dir.path().join("index");
    let db = WorldStore::open(&path, 2, 42, 9, &schema).unwrap();
    let start = db.head().unwrap();
    let location = a(-1, 0, 0);
    let base = RayBrick::columns(|i, _| ColumnSample {
        material: 8,
        height: if i == 1 { 10. } else { 2. },
        water: 0.,
    })
    .encode();
    let cover = RayBrick::volume(|_| solid(9)).encode();
    let mut edits = base.edits(location, 11).to_vec();
    edits.extend(cover.edits(a(-1, 0, -1), 11));
    edits.extend(cover.edits(a(0, 1, 0), 11));
    let first = db.commit(start, &edits, &[]).unwrap();
    drop(db);
    let db = WorldStore::open(&path, 2, 42, 9, &schema).unwrap();
    let mut cache = db.rays(first, a(0, 0, 0), [1, 1, 1], 1., 11).unwrap();
    let cast = |v: &RaySnapshot, width| v.ray([-14.5, 0.5, 20.], [0., 0., -1.], width, 60.);
    let near = cast(&cache.snapshot(), 0.5);
    assert_eq!(cache.loaded(), 0);
    let coarse = near.feedback.unwrap();
    assert_eq!((coarse.address, coarse.pixels), (location, 4));
    assert!(cache.fill(&db, coarse).unwrap() > 0);
    assert_eq!(cache.loaded(), 1);
    let v = cache.snapshot();
    assert!(cast(&v, 0.5).hit.unwrap().fine_enough);
    let early = cast(&v, 0.);
    let hit = early.hit.unwrap();
    assert_eq!((hit.step, hit.distance, hit.fine_enough), (4, 18., false));
    assert!(cache.fill(&db, early.feedback.unwrap()).unwrap() > 0);
    assert_eq!(cache.fill(&db, coarse).unwrap(), 0);
    let full = cache.snapshot();
    let r = cast(&full, 0.);
    assert_eq!(
        (r.hit.unwrap().distance, r.feedback, cache.loaded()),
        (10., None, 1)
    );
    assert_eq!(cast(&v, 0.).hit.unwrap().distance, 18.);

    let smaller = RayBrick::volume(|[_, _, z]| solid(u16::from(z == 0))).encode();
    let mut bad = smaller.edits(location, 11);
    bad[0] = edits[0];
    assert!(db.commit(first, &bad, &[]).is_err());
    assert!(db.commit(first, &bad[1..], &[]).is_err());
    let next = db.commit(first, &smaller.edits(location, 11), &[]).unwrap();
    cache.advance(&db, next).unwrap();
    assert_eq!(cache.fill(&db, coarse).unwrap(), 0);
    assert!(
        cache
            .snapshot()
            .ray([-17., 1., 5.], [1., 0., 0.], 0., 12.)
            .feedback
            .is_none()
    );
    let f = cast(&cache.snapshot(), 0.).feedback.unwrap();
    cache.fill(&db, f).unwrap();
    assert_eq!(cast(&cache.snapshot(), 0.).hit.unwrap().distance, 19.);
    let cleared = db
        .commit(next, &RayBands::reset(location, 11), &[])
        .unwrap();
    cache.advance(&db, cleared).unwrap();
    let f = cast(&cache.snapshot(), 0.).feedback.unwrap();
    assert_eq!(f.address, a(-1, 0, -1));
    assert_eq!(cache.fill(&db, f).unwrap(), 1, "a uniform cube is one byte");
    assert_eq!(cast(&cache.snapshot(), 0.).hit.unwrap().material, 9);
    assert_eq!(cast(&full, 0.).hit.unwrap().distance, 10.);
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
}

#[cfg(feature = "disk")]
#[test]
fn compressed_ray_bands_support_field_reads_and_whole_cube_resets() {
    let dir = tempfile::tempdir().unwrap();
    let db = WorldStore::open(
        dir.path().join("db"),
        12,
        1,
        4,
        &[Quantity {
            id: 18,
            merge: Merge::RayReplace,
        }],
    )
    .unwrap();
    let original = db.head().unwrap();
    let mut head = original;
    let address = a(0, 0, 0);
    for uniform in [false, true] {
        let brick =
            RayBrick::volume(|[i, _, _]| solid(if uniform || i < 8 { 13 } else { 29 })).encode();
        head = db.commit(head, &brick.edits(address, 18), &[]).unwrap();
        let layout = Layout::new([16; 3], 16, 4).unwrap();
        let mut out = [0; 8];
        db.field(head.root, address, 18, layout)
            .slice(
                Slice {
                    start: [1, 0, 0],
                    end: [16, 1, 1],
                    step: [8, 1, 1],
                },
                &mut out,
                |_, _, _| panic!("stored"),
            )
            .unwrap();
        assert_eq!(
            out,
            [13u32, if uniform { 13 } else { 29 }]
                .map(u32::to_le_bytes)
                .as_flattened()
        );
        let mut bytes = vec![];
        Record::encode(
            Header {
                address,
                at: Time(1),
                world: 12,
                generator: 4,
                version: head.version + 1,
            },
            &[],
            &mut bytes,
        )
        .unwrap();
        let step = db
            .prepare_live(head, &RayBands::reset(address, 18), &[], &[&bytes])
            .unwrap();
        head = db.publish(step).unwrap();
        assert_eq!(head.root, original.root);
    }
}

#[test]
fn tangents_and_subcell_layers() {
    let mut s = RayScene::new(a(0, 0, 0), 1., 2);
    s.insert(
        a(0, 0, 0),
        RayBrick::volume(|p| solid(u16::from(p == [0; 3]))),
    );
    let v = s.snapshot();
    assert!(v.ray([-1., -6., 0.5], [1., 7., 0.], 0., 64.).hit.is_none());
    let top = v.ray([0.5, 0.5, 1.], [0., 0., -1.], 0., 1.).hit.unwrap();
    assert_eq!((top.distance, top.side), (0., Some(Side::Up)));
    s.insert(
        a(0, 0, 0),
        RayBrick::columns(|i, j| ColumnSample {
            height: if i > 0 {
                0.
            } else if j == 0 {
                1.
            } else {
                2.
            },
            material: 7,
            water: 0.,
        }),
    );
    assert!(
        s.snapshot()
            .ray([-2.5, 0.5, 1.0000001], [1., 0., -3e-8], 0., 8.)
            .hit
            .is_none()
    );
    s.insert(
        a(0, 0, 8192),
        RayBrick::columns(|_, _| ColumnSample {
            height: 1.,
            water: 1. + 1. / 128.,
            material: 8,
        }),
    );
    let v = s.snapshot();
    let hit = v.ray([1., 1., 131074.], [0., 0., -1.], 0., 3.).hit.unwrap();
    assert_eq!((hit.material, hit.distance), (WATER, 1. - 1. / 128.));
}

#[cfg(feature = "disk")]
#[test]
fn excavated_air_masks_the_generator_and_unrelated_edits_keep_pages() {
    let dir = tempfile::tempdir().unwrap();
    let schema = [
        Quantity {
            id: 11,
            merge: Merge::RayReplace,
        },
        Quantity {
            id: 9,
            merge: Merge::Replace,
        },
    ];
    let db = WorldStore::open(dir.path().join("layers"), 22, 42, 1, &schema).unwrap();
    let first = db.head().unwrap();
    let address = a(0, 0, 0);
    let mut cache = db.rays(first, address, [1; 3], 1., 11).unwrap();
    let mut generated = RayScene::new(address, 1., 0);
    generated.insert(address, RayBrick::volume(|_| solid(17)));
    let cast = |cache: &RayCache| {
        cache
            .snapshot_over(&generated)
            .ray([1., 1., 20.], [0., 0., -1.], 0., 30.)
    };
    assert_eq!(cast(&cache).hit.unwrap().material, 17);
    let change = |c, material| {
        db.commit(
            c,
            &RayBrick::volume(|_| solid(material))
                .encode()
                .edits(address, 11),
            &[],
        )
        .unwrap()
    };
    let dug = change(first, 0);
    cache.advance(&db, dug).unwrap();
    assert!(cache.stored(address));
    assert!(cast(&cache).hit.is_none());
    let restored = change(dug, 19);
    cache.advance(&db, restored).unwrap();
    cache.fill(&db, cast(&cache).feedback.unwrap()).unwrap();
    let unrelated = db
        .commit(
            restored,
            &[Edit {
                address,
                band: Band {
                    quantity: 9,
                    step: 1,
                },
                values: Some(&[8]),
            }],
            &[],
        )
        .unwrap();
    cache.advance(&db, unrelated).unwrap();
    assert_eq!(cast(&cache).hit.unwrap().material, 19);
    let mut live = vec![];
    Record::encode(
        Header {
            address,
            at: Time(1),
            world: 22,
            generator: 1,
            version: unrelated.version + 1,
        },
        &[],
        &mut live,
    )
    .unwrap();
    let mut removals = RayBands::reset(address, 11).to_vec();
    removals.push(Edit {
        address,
        band: Band {
            quantity: 9,
            step: 1,
        },
        values: None,
    });
    assert!(db.prepare_live(unrelated, &removals, &[], &[&live]).is_ok());
    removals.push(Edit {
        address,
        band: Band {
            quantity: 9,
            step: 2,
        },
        values: None,
    });
    assert!(
        db.prepare_live(unrelated, &removals, &[], &[&live])
            .is_err()
    );
    let reset = db
        .commit(unrelated, &RayBands::reset(address, 11), &[])
        .unwrap();
    cache.advance(&db, reset).unwrap();
    assert_eq!(cast(&cache).hit.unwrap().material, 17);
}
