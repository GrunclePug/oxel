#![cfg(feature = "disk")]
use oxel_chunks::*;
use std::{collections::BTreeSet, io, path::Path};

const Q: [Quantity; 2] = [
    Quantity {
        id: 2,
        merge: Merge::Add,
    },
    Quantity {
        id: 7,
        merge: Merge::Replace,
    },
];
const B: Band = Band {
    quantity: 2,
    step: 64,
};
fn open(path: &Path) -> WorldStore {
    WorldStore::open(path, 3, 42, 1, &Q).expect("open world")
}
fn edit(address: Address, data: &[u8]) -> Edit<'_> {
    Edit {
        address,
        band: B,
        values: Some(data),
    }
}

#[test]
fn live_and_durable_worlds_share_balanced_snapshots() -> io::Result<()> {
    let dir = tempfile::tempdir()?;
    let path = dir.path().join("world");
    let live = WorldStore::memory(3, 42, 1, &[Q[1], Q[0]])?;
    let disk = open(&path);
    let initial = disk.head()?;
    assert_eq!(live.head()?, initial);
    let a = Address::flat(0, [-1, 0, 0]);
    let b = Address::flat(0, [0; 3]);
    let debit = (-5i64).to_le_bytes();
    let credit = 5i64.to_le_bytes();
    let transfer = [edit(a, &debit), edit(b, &credit)];
    assert!(live.commit(initial, &transfer[..1], &[]).is_err());
    let next = live.commit(initial, &transfer, &[])?;
    assert_eq!(disk.head()?, initial);
    assert_eq!(live.read(initial.root, a, B)?, None);
    assert_eq!(
        live.read(next.root, a, B)?.as_deref(),
        Some(debit.as_slice())
    );
    assert_eq!(disk.commit(initial, &transfer, &[])?, next);
    drop(disk);
    let reopen = |seed| {
        let file = std::fs::File::options()
            .read(true)
            .write(true)
            .open(&path)?;
        WorldStore::open_with_backend(redb::backends::FileBackend::new(file), 3, seed, 1, &Q)
    };
    assert!(reopen(99).is_err());
    assert_eq!(reopen(42)?.head()?, next);
    Ok(())
}

#[test]
fn an_unbalanced_border_is_invisible_even_after_restart() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("data");
    let world = open(&path);
    let first = world.head().unwrap();
    let a = Address::planet(1, 3, [7, 1, 0]).unwrap();
    let b = a.neighbour(Side::East).unwrap().address;
    let positive = 7i64.to_le_bytes();
    let negative = (-7i64).to_le_bytes();
    let edits = [edit(a, &negative), edit(b, &positive)];
    assert!(world.commit(first, &edits[..1], &[]).is_err());
    assert_eq!(world.head().unwrap(), first);
    let staged = world.prepare(first, &edits, &[]).unwrap();
    let next = world.commit(first, &[edits[1], edits[0]], &[]).unwrap();
    assert_eq!(next, staged.result());
    assert!(world.publish(staged).is_err());
    assert!(
        world
            .commit(
                next,
                &edits[..1],
                &[Supply {
                    quantity: 2,
                    source: 9,
                    amount: -7
                }]
            )
            .is_err()
    );
    drop(world);
    assert!(WorldStore::open(&path, 3, 43, 1, &Q).is_err());
    let world = WorldStore::open_checked(&path, 3, 42, 1, &Q).unwrap();
    assert_eq!(world.at(1).unwrap(), Some(next));
    for e in edits {
        assert_eq!(world.read(first.root, e.address, B).unwrap(), None);
        assert_eq!(
            world.read(next.root, e.address, B).unwrap().as_deref(),
            e.values
        );
    }
    let clear = Edit {
        address: a,
        band: B,
        values: None,
    };
    let now = world
        .commit(
            next,
            &[clear],
            &[Supply {
                quantity: 2,
                source: 9,
                amount: 7,
            }],
        )
        .unwrap();
    let mut changed = vec![];
    world
        .walk(next.root, now.root, |x| {
            changed.push(x);
            Ok(())
        })
        .unwrap();
    assert_eq!(changed, [a]);
    world.collect(&[next]).unwrap();
    assert!(world.at(0).unwrap().is_none());
    assert_eq!(world.read(next.root, a, B).unwrap().unwrap(), negative);
    assert!(world.collect(&[]).unwrap() > 0);
    assert!(world.at(1).unwrap().is_none());
    assert_eq!(world.read(now.root, b, B).unwrap().unwrap(), positive);
}

#[test]
fn a_partial_cache_only_needs_the_missing_bands() {
    let dir = tempfile::tempdir().unwrap();
    let server = open(&dir.path().join("server"));
    let client = open(&dir.path().join("client"));
    let band = Band {
        quantity: 7,
        step: 64,
    };
    let fine = Band { step: 32, ..band };
    let address = Address::flat(0, [-40, 3, 0]);
    let c = server
        .commit(
            server.head().unwrap(),
            &[
                Edit {
                    address,
                    band,
                    values: Some(&[9]),
                },
                Edit {
                    address,
                    band: fine,
                    values: Some(&[1, 2, 3]),
                },
            ],
            &[],
        )
        .unwrap();
    let mut todo = vec![c.root];
    let mut missing = None;
    while let Some(id) = todo.pop() {
        let data = server.object(id).unwrap().unwrap();
        let obj = Object::decode(&data).unwrap();
        for next in obj.links() {
            if obj.bands().contains(&(fine, next)) {
                missing = Some(next);
            } else {
                todo.push(next);
            }
        }
        client.import(id, &data).unwrap();
    }
    client.adopt(c).unwrap();
    assert!(
        client
            .adopt(Commit {
                root: c.parent,
                ..c
            })
            .is_err()
    );
    assert_eq!(client.read(c.root, address, band).unwrap().unwrap(), [9]);
    assert_eq!(
        client.read_prefix(c.root, address, 64).unwrap(),
        [(band, vec![9])].into()
    );
    assert!(client.read_prefix(c.root, address, 128).unwrap().is_empty());
    assert!(client.read_prefix(c.root, address, 3).is_err());
    assert_eq!(
        client.read_prefix(c.root, address, 32).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    assert_eq!(
        client.read(c.root, address, fine).unwrap_err().kind(),
        io::ErrorKind::NotFound
    );
    let id = missing.unwrap();
    let bytes = server.object(id).unwrap().unwrap();
    assert!(client.import(id, &bytes[1..]).is_err());
    client.import(id, &bytes).unwrap();
    assert_eq!(
        client.read(c.root, address, fine).unwrap().unwrap(),
        [1, 2, 3]
    );
}

#[test]
fn splitting_and_collapsing_signed_paths_preserves_the_same_root() {
    let dir = tempfile::tempdir().unwrap();
    let world = open(&dir.path().join("world"));
    let addresses = [i128::MIN, -17, -16, -1, 0, 1, 2, 8, 14, 15, 16, i128::MAX]
        .map(|x| Address::flat(2, [x, 0, 1]));
    let edits = addresses.map(|address| Edit {
        address,
        band: Band {
            quantity: 7,
            step: 1,
        },
        values: Some(&[1]),
    });
    let first = world.head().unwrap();
    let all = world.prepare(first, &edits, &[]).unwrap().result();
    let half = world.commit(first, &edits[..5], &[]).unwrap();
    let both = world.commit(half, &edits[5..], &[]).unwrap();
    assert_eq!(all.root, both.root);
    let mut changed = BTreeSet::new();
    world
        .walk(half.root, both.root, |x| {
            assert!(changed.insert(x));
            Ok(())
        })
        .unwrap();
    assert_eq!(changed, addresses[5..].iter().copied().collect());
    let back = world
        .commit(
            both,
            &edits[5..]
                .iter()
                .map(|&e| Edit { values: None, ..e })
                .collect::<Vec<_>>(),
            &[],
        )
        .unwrap();
    assert_eq!(back.root, half.root);
}

#[test]
fn a_damaged_object_cannot_be_reused_by_a_new_commit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("fixture");
    let store = open(&path);
    let data = Object::Values(vec![42]).encode().unwrap();
    let id = digest(&data);
    store.import(id, &data).unwrap();
    drop(store);
    let db = redb::Database::open(&path).unwrap();
    let tx = db.begin_write().unwrap();
    let objects: redb::TableDefinition<&[u8], &[u8]> = redb::TableDefinition::new("objects-v1");
    tx.open_table(objects)
        .unwrap()
        .insert(id.as_slice(), b"broken".as_slice())
        .unwrap();
    tx.commit().unwrap();
    drop(db);
    assert!(WorldStore::open_checked(&path, 3, 42, 1, &Q).is_err());
    let store = open(&path);
    let e = Edit {
        address: Address::flat(0, [0; 3]),
        band: Band {
            quantity: 7,
            step: 1,
        },
        values: Some(&[42]),
    };
    assert!(store.commit(store.head().unwrap(), &[e], &[]).is_err());
    assert_eq!(store.head().unwrap().version, 0);
}

#[test]
fn saving_is_bounded_and_the_tick_never_waits_for_the_writer() {
    use std::{
        sync::{Arc, Barrier},
        thread,
        time::Duration,
    };
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("save");
    let db = Arc::new(open(&path));
    let gate = Arc::new(Barrier::new(2));
    let worker = gate.clone();
    let a = Address::flat(3, [0; 3]);
    let mut writer = Writer::new(db.clone(), Duration::from_secs(1), move |store, &c| {
        worker.wait();
        store.prepare(
            c,
            &[edit(a, &3i64.to_le_bytes())],
            &[Supply {
                quantity: 2,
                source: 1,
                amount: 3,
            }],
        )
    })
    .unwrap();
    let old = db.head().unwrap();
    writer.try_save(Duration::ZERO, old).unwrap();
    assert!(writer.poll().is_none());
    assert_eq!(writer.try_save(Duration::from_secs(2), old), Err(old));
    gate.wait();
    let (_, done) = loop {
        if let Some(v) = writer.poll() {
            break v;
        }
        thread::yield_now();
    };
    let c = done.result.unwrap();
    assert_eq!(writer.try_save(Duration::ZERO, c), Err(c));
    assert_eq!(
        db.receipt(c.version).unwrap(),
        Some(done.expected.unwrap().1)
    );
    drop(writer);
    drop(db);
    let db = open(&path);
    let mut upload = [0; 8];
    db.with_band(c.root, a, B, |data| upload.copy_from_slice(data))
        .unwrap()
        .unwrap();
    assert_eq!(i64::from_le_bytes(upload), 3);
}

#[test]
fn bands_partition_the_array_and_refinement_keeps_the_prefix() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir.path().join("bands"));
    let layout = Layout::new([8, 8, 1], 8, 1).unwrap();
    let a = Address::flat(4, [0; 3]);
    let mut field = [0u8; 64];
    for j in 0..8 {
        for i in 0..8 {
            field[layout.index([i, j, 0]).unwrap()] = (i + 8 * j) as u8;
        }
    }
    let edits = [8, 4, 2, 1].map(|step| Edit {
        address: a,
        band: Band { quantity: 7, step },
        values: Some(&field[layout.band_range(step).unwrap()]),
    });
    assert_eq!(
        edits.iter().map(|e| e.values.unwrap().len()).sum::<usize>(),
        field.len()
    );
    let c = db.commit(db.head().unwrap(), &edits, &[]).unwrap();
    let mut upload = [255; 64];
    drop(db);
    let db = open(&dir.path().join("bands"));
    let view = db.field(c.root, a, 7, layout);
    let area = Slice {
        start: [0; 3],
        end: [8, 8, 1],
        step: [4; 3],
    };
    assert_eq!(
        view.slice(area, &mut upload[..4], |_, _, _| panic!())
            .unwrap(),
        Order::Hierarchical
    );
    let mut odd = [0; 6];
    let clipped = Slice {
        start: [1, 2, 0],
        end: [8, 8, 1],
        step: [3, 4, 1],
    };
    assert_eq!(
        view.slice(clipped, &mut odd, |_, _, _| panic!()).unwrap(),
        Order::Rows
    );
    assert_eq!(odd, [17, 20, 23, 49, 52, 55]);
    for step in [2, 1] {
        db.with_band(c.root, a, Band { quantity: 7, step }, |b| {
            upload[layout.band_range(step).unwrap()].copy_from_slice(b)
        })
        .unwrap()
        .unwrap();
    }
    assert_eq!(upload, field);
    let next = db
        .commit(
            c,
            &[Edit {
                values: None,
                ..edits[3]
            }],
            &[],
        )
        .unwrap();
    let mut calls = 0;
    db.field(next.root, a, 7, layout)
        .slice(clipped, &mut odd, |_, step, out| {
            assert_eq!(step, clipped.step);
            calls += 1;
            out.fill(0);
            Ok(())
        })
        .unwrap();
    assert_eq!(calls, 4);
    assert_eq!(odd, [0, 20, 0, 0, 52, 0]);
}

#[test]
fn live_records_share_one_parent_and_survive_reopen_byte_for_byte() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("live");
    let db = open(&path);
    let first = db.head().unwrap();
    let a = Address::flat(2, [0; 3]);
    let b = Address::flat(2, [1, 0, 0]);
    let values = [3i64.to_le_bytes(), (-3i64).to_le_bytes()];
    let edits = [edit(a, &values[0]), edit(b, &values[1])];
    let records = edits.map(|e| {
        let mut payload = vec![];
        Diff {
            before: 0,
            slice: Slice {
                start: [0; 3],
                end: [1; 3],
                step: [64; 3],
            },
            merge: Merge::Add,
            values: e.values.unwrap(),
        }
        .encode(&mut payload)
        .expect("slice");
        let mut output = vec![];
        Record::encode(
            Header {
                world: 3,
                generator: 1,
                version: 1,
                address: e.address,
                at: Time(12),
            },
            &[Brick {
                id: BrickId {
                    quantity: 2,
                    index: 0,
                },
                codec: DIFF,
                bytes: &payload,
            }],
            &mut output,
        )
        .expect("valid frame");
        output
    });
    assert!(db.prepare_live(first, &edits, &[], &[&records[0]]).is_err());
    let p = db
        .prepare_live(first, &edits, &[], &[&records[0], &records[1]])
        .unwrap();
    let c = db.publish(p).unwrap();
    drop(db);
    let db = open(&path);
    let mut seen = vec![];
    assert!(
        db.live(c, |r| {
            seen.push(r.bytes().to_vec());
            Ok(())
        })
        .unwrap()
    );
    assert_eq!(seen, records);
    assert!(
        db.prepare_live(c, &edits, &[], &[&records[0], &records[1]])
            .is_err()
    );
}

#[test]
fn additive_fields_recover_generated_amounts_for_prefixes_and_clips() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir.path().join("field"));
    let a = Address::flat(1, [0; 3]);
    let layout = Layout::new([2, 2, 1], 2, 8).unwrap();
    let data = [3i64, -1, -2].map(i64::to_le_bytes);
    let mut e = edit(a, data.as_flattened());
    e.band.step = 1;
    let c = db.commit(db.head().unwrap(), &[e], &[]).unwrap();
    let field = db.field(c.root, a, 2, layout);
    let q = Slice {
        start: [0; 3],
        end: [2, 2, 1],
        step: [1; 3],
    };
    let generate = |_: [u32; 3], _: [u32; 3], out: &mut [u8]| {
        out.copy_from_slice(&10i64.to_le_bytes());
        Ok(())
    };
    let mut full = [0; 32];
    field.slice(q, &mut full, generate).unwrap();
    assert_eq!(
        &full,
        [10i64, 13, 9, 8].map(i64::to_le_bytes).as_flattened()
    );
    let mut clip = [0; 16];
    let q = Slice {
        start: [1, 0, 0],
        ..q
    };
    field.slice(q, &mut clip, generate).unwrap();
    assert_eq!(&clip, [13i64, 8].map(i64::to_le_bytes).as_flattened());
    assert!(
        field
            .slice(q, &mut clip, |_, _, out| {
                out.copy_from_slice(&i64::MAX.to_le_bytes());
                Ok(())
            })
            .is_err()
    );
}

#[test]
fn a_live_reset_must_remove_the_whole_cube() {
    let dir = tempfile::tempdir().unwrap();
    let db = open(&dir.path().join("reset"));
    let a = Address::flat(1, [0; 3]);
    let edits = [1, 2].map(|step| Edit {
        address: a,
        band: Band { quantity: 7, step },
        values: Some(&[3]),
    });
    let c = db.commit(db.head().unwrap(), &edits, &[]).unwrap();
    assert!(!db.live(c, |_| panic!()).unwrap());
    let mut bytes = vec![];
    Record::encode(
        Header {
            world: 3,
            generator: 1,
            version: 2,
            address: a,
            at: Time(26),
        },
        &[],
        &mut bytes,
    )
    .unwrap();
    let clear = edits.map(|e| Edit { values: None, ..e });
    assert!(db.prepare_live(c, &clear[..1], &[], &[&bytes]).is_err());
    assert!(db.prepare_live(c, &edits, &[], &[&bytes]).is_err());
    let p = db.prepare_live(c, &clear, &[], &[&bytes]).unwrap();
    let end = db.publish(p).unwrap();
    assert_eq!(end.root, c.parent);
    let mut n = 0;
    assert!(
        db.live(end, |r| {
            n += 1;
            assert_eq!(r.bytes(), bytes);
            Ok(())
        })
        .unwrap()
    );
    assert_eq!(n, 1);
}

#[test]
fn abrupt_exit_after_publication_keeps_the_acknowledged_root() {
    const KEY: &str = "OXEL_CHUNKS_EXIT_FIXTURE";
    let a = Address::flat(4, [2, 1, 1]);
    let band = Band {
        quantity: 7,
        step: 8,
    };
    if let Some(path) = std::env::var_os(KEY) {
        let db = open(Path::new(&path));
        db.commit(
            db.head().unwrap(),
            &[Edit {
                address: a,
                band,
                values: Some(&[17]),
            }],
            &[],
        )
        .unwrap();
        std::process::exit(37);
    }
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("abrupt");
    let status = std::process::Command::new(std::env::current_exe().unwrap())
        .args([
            "--exact",
            "abrupt_exit_after_publication_keeps_the_acknowledged_root",
        ])
        .env(KEY, &path)
        .status()
        .unwrap();
    assert_eq!(status.code(), Some(37));
    let db = open(&path);
    let head = db.head().unwrap();
    assert_eq!(head.version, 1);
    assert_eq!(db.read(head.root, a, band).unwrap().unwrap(), [17]);
}

#[test]
fn subscriptions_send_only_net_changes_in_the_box() -> io::Result<()> {
    let store = WorldStore::memory(3, 42, 1, &Q)?;
    let origin = store.head()?;
    let at = |x| Address::flat(1, [x, 2, -3]);
    let put = |address, step, values| Edit {
        address,
        band: Band { quantity: 7, step },
        values,
    };
    let a = store.commit(
        origin,
        &[
            put(at(-1), 4, Some(b"same")),
            put(at(-1), 2, Some(b"old")),
            put(at(-1), 1, Some(b"detail")),
            put(at(0), 4, Some(b"reset")),
        ],
        &[],
    )?;
    let b = store.commit(
        a,
        &[
            put(at(-1), 2, Some(b"new")),
            put(at(-1), 1, None),
            put(at(0), 4, None),
            put(at(1), 4, Some(b"arrived")),
            put(at(2), 4, Some(b"far")),
            put(at(i128::MIN), 4, Some(b"min")),
            put(at(i128::MAX), 4, Some(b"max")),
            put(Address::flat(1, [0, 3, -3]), 4, Some(b"north")),
            put(Address::flat(1, [0, 2, -2]), 4, Some(b"above")),
            put(Address::flat(2, [0, 2, -3]), 4, Some(b"finer")),
            put(
                Address::planet(0, 2, [0, 2, -3]).unwrap(),
                4,
                Some(b"planet"),
            ),
        ],
        &[],
    )?;
    let mut changes = vec![];
    store.changes(a.root, b.root, at(-1), at(1), |c| {
        changes.push(c);
        Ok(())
    })?;
    assert_eq!(changes.len(), 4);
    for change in &changes {
        for (root, id) in [(a.root, change.before), (b.root, change.after)] {
            let payload = store.read(root, change.address, change.band)?;
            assert_eq!(
                id,
                payload.map(|v| digest(&Object::Values(v).encode().unwrap()))
            );
        }
        assert_ne!(change.before, change.after);
    }
    assert_eq!(
        changes
            .iter()
            .map(|c| (c.address, c.band.step))
            .collect::<Vec<_>>(),
        [(at(0), 4), (at(1), 4), (at(-1), 2), (at(-1), 1)]
    );
    for edge in [i128::MIN, i128::MAX] {
        let mut count = 0;
        store.changes(b.root, origin.root, at(edge), at(edge), |c| {
            assert_eq!(c.address, at(edge));
            assert!(c.after.is_none());
            count += 1;
            Ok(())
        })?;
        assert_eq!(count, 1);
    }
    store.changes(a.root, a.root, at(-1), at(1), |_| panic!())?;
    assert!(
        store
            .changes(a.root, b.root, at(1), at(0), |_| Ok(()))
            .is_err()
    );
    assert!(
        store
            .changes(a.root, b.root, at(0), Address::flat(2, [0; 3]), |_| Ok(()))
            .is_err()
    );
    Ok(())
}

#[test]
fn missing_values_and_disjoint_branches_do_not_block_subscriptions() -> io::Result<()> {
    let source = WorldStore::memory(3, 42, 1, &Q)?;
    let cache = WorldStore::memory(3, 42, 1, &Q)?;
    let a = source.head()?;
    let near = Address::flat(1, [0; 3]);
    let b = source.commit(
        a,
        &[near, Address::flat(1, [-1; 3])].map(|address| Edit {
            address,
            band: Band {
                quantity: 7,
                step: 4,
            },
            values: Some(b"absent"),
        }),
        &[],
    )?;
    let mut path = vec![b.root];
    while let Some(id) = path.pop() {
        let data = source.object(id)?.unwrap();
        match Object::decode(&data)? {
            Object::Root { trees, .. } => path.extend(trees.into_values()),
            Object::Node { children, .. } => path.push(children[&0]),
            Object::Cube { address, .. } => assert_eq!(address, near),
            Object::Values(_) => panic!(),
        }
        cache.import(id, &data)?;
    }
    let mut count = 0;
    cache.changes(a.root, b.root, near, near, |c| {
        assert_eq!(c.address, near);
        assert_eq!(cache.object(c.after.unwrap())?, None);
        count += 1;
        Ok(())
    })?;
    assert_eq!(count, 1);
    assert!(cache.walk(a.root, b.root, |_| Ok(())).is_err());
    Ok(())
}
