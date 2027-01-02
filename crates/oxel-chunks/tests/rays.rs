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
