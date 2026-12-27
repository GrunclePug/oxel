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
