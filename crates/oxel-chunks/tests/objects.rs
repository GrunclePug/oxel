#![cfg(feature = "disk")]
use oxel_chunks::*;
use std::collections::BTreeMap;

#[test]
fn every_object_has_one_encoding() {
    let value = Object::Values(vec![1, 2, 3]);
    assert_eq!(value.encode().unwrap(), b"OXO\x01\x03\x01\x02\x03");
    let id = digest(&value.encode().unwrap());
    let band = Band {
        quantity: 1,
        step: 4,
    };
    let address = Address::flat(7, [-400, 2, 3]);
    let cube = Object::Cube {
        address,
        bands: vec![(Band { step: 64, ..band }, id), (band, id)],
    };
    let node = Object::Node {
        prefix: [0; 3],
        bit: 127,
        children: BTreeMap::from([(0, id), (1, id)]),
    };
    let root = Object::Root {
        world: 1,
        seed: 2,
        generator: 3,
        schema: vec![Quantity {
            id: 1,
            merge: Merge::Add,
        }],
        trees: BTreeMap::from([([255, 7], id)]),
    };
    for object in [value, cube, node, root] {
        let bytes = object.encode().unwrap();
        assert_eq!(Object::decode(&bytes).unwrap(), object);
        for n in 0..bytes.len() {
            if let Ok(o) = Object::decode(&bytes[..n]) {
                assert_eq!(o.encode().unwrap(), &bytes[..n]);
            }
        }
    }
    assert!(
        Object::Cube {
            address,
            bands: vec![(band, id); 2]
        }
        .encode()
        .is_err()
    );
    assert!(Object::Values(vec![]).encode().is_err());
}

#[test]
fn live_slices_have_a_parent_and_an_agreed_rule() {
    let q = Quantity {
        id: 7,
        merge: Merge::Add,
    };
    let d = Diff {
        before: 13,
        merge: q.merge,
        slice: Slice {
            start: [1; 3],
            end: [3; 3],
            step: [2; 3],
        },
        values: &(-3i64).to_le_bytes(),
    };
    let mut payload = vec![];
    d.encode(&mut payload).unwrap();
    let brick = Brick {
        id: BrickId {
            quantity: 7,
            index: 0,
        },
        codec: DIFF,
        bytes: &payload,
    };
    assert_eq!(q.check(brick).unwrap(), d);
    assert!(
        Quantity {
            id: 7,
            merge: Merge::Replace
        }
        .check(brick)
        .is_err()
    );
    assert_eq!(Merge::Add.apply(i128::MAX, 1), None);
    let mut buf = vec![];
    let record = Record::encode(
        Header {
            address: Address::flat(1, [0; 3]),
            world: 4,
            generator: 5,
            version: 14,
            at: Time(0),
        },
        &[brick],
        &mut buf,
    )
    .unwrap();
    assert_eq!(base(record).unwrap(), 13);
}
