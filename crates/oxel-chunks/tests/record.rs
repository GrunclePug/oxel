use oxel_chunks::*;

fn header(version: Version) -> Header {
    Header {
        world: 13,
        generator: 7,
        address: Address::planet(4, 9, [128, 45, -2]).expect("valid planet address"),
        version,
        at: Time(-800),
    }
}

#[test]
fn eight_children_and_six_faces() {
    for parent in [Address::flat(0, [-9, 1 << 96, -1]), header(1).address] {
        for corner in 0..8 {
            assert_eq!(parent.child(corner).unwrap().parent(), Some(parent));
        }
    }
    for face in 0..6 {
        for i in 0..8 {
            for j in 0..8 {
                let a = Address::planet(face, 3, [i, j, -1]).unwrap();
                for s in [
                    Side::East,
                    Side::North,
                    Side::West,
                    Side::South,
                    Side::Down,
                    Side::Up,
                ] {
                    let n = a.neighbour(s).unwrap();
                    let back = n.address.neighbour(n.back).unwrap();
                    assert_eq!(
                        (back.address, back.back, (back.turns + n.turns) % 4),
                        (a, s, 0)
                    );
                }
            }
        }
    }
    assert_eq!(
        Address::planet(1, 3, [2, 7, 0])
            .unwrap()
            .neighbour(Side::North)
            .unwrap()
            .address,
        Address::planet(4, 3, [7, 2, 0]).unwrap()
    );
    assert!(
        Address::planet(0, 0, [0, 0, -1])
            .unwrap()
            .neighbour(Side::Down)
            .is_none()
    );
    assert!(
        Address::flat(0, [i128::MAX, 0, 0])
            .neighbour(Side::East)
            .is_none()
    );
}

fn checksum(bytes: &mut [u8]) {
    let (body, crc) = bytes.split_last_chunk_mut::<4>().expect("checksum slot");
    *crc = crc32fast::hash(body).to_le_bytes();
}

#[test]
fn record_is_borrowed_ordered_and_versioned() {
    let b = Brick {
        id: BrickId {
            quantity: 4,
            index: 81,
        },
        codec: 1,
        bytes: &[1, 3, 7],
    };
    let more = Brick {
        id: BrickId {
            quantity: u16::MAX,
            index: 0,
        },
        codec: 553,
        ..b
    };
    let mut bytes = vec![];
    assert_eq!(
        Record::encode(header(1), &[b, b], &mut bytes).unwrap_err(),
        Invalid::Order
    );
    let r = Record::encode(header(2), &[b, more], &mut bytes).unwrap();
    const V1: [u8; 118] = [
        79, 88, 67, 66, 1, 0, 4, 9, 128, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 45, 0, 0, 0,
        0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 254, 255, 255, 255, 255, 255, 255, 255, 255, 255, 255,
        255, 255, 255, 255, 255, 13, 0, 0, 0, 0, 0, 0, 0, 7, 0, 0, 0, 2, 0, 0, 0, 0, 0, 0, 0, 224,
        252, 255, 255, 255, 255, 255, 255, 4, 0, 1, 0, 81, 0, 0, 0, 3, 0, 0, 0, 1, 3, 7, 255, 255,
        41, 2, 0, 0, 0, 0, 3, 0, 0, 0, 1, 3, 7, 229, 173, 91, 45,
    ];
    assert_eq!(r.bytes(), V1);
    assert_eq!(Record::parse(&V1).unwrap().header(), header(2));
    bytes[5] += 1;
    checksum(&mut bytes);
    let r = Record::parse(&bytes).unwrap();
    assert_eq!(r.minor(), 1);
    assert_eq!(r.header(), header(2));
    assert_eq!(r.bricks().collect::<Vec<_>>(), [b, more]);
    assert_eq!(
        r.bricks().next().unwrap().bytes.as_ptr(),
        bytes[96..].as_ptr()
    );
    for i in 0..bytes.len() {
        assert!(Record::parse(&bytes[..i]).is_err());
        bytes[i] ^= 1;
        assert!(Record::parse(&bytes).is_err());
        bytes[i] ^= 1;
    }
    bytes[92..96].fill(255);
    checksum(&mut bytes);
    assert_eq!(Record::parse(&bytes).unwrap_err(), Invalid::Length);
    let reset = Record::encode(header(3), &[], &mut bytes).unwrap();
    assert_eq!(Record::parse(reset.bytes()).unwrap().bricks().count(), 0);
}

#[test]
fn client_and_saver_have_independent_cursors() {
    let mut journal = Changes::new(810, 3);
    for v in 811..=815 {
        journal.push(header(v)).unwrap();
    }
    assert!(journal.since(811).is_none());
    assert!(journal.since(816).is_none());
    assert_eq!(
        journal.since(812).unwrap().copied().collect::<Vec<_>>(),
        [header(813), header(814), header(815)]
    );
    assert_eq!(journal.since(814).unwrap().count(), 1);
    assert!(journal.push(header(812)).is_err());
    assert_eq!(journal.since(815).unwrap().count(), 0);
}

#[test]
fn a_missing_half_of_a_commit_requires_root_comparison() {
    let mut journal = Changes::new(0, 2);
    let b = Header {
        address: Address::flat(1, [1; 3]),
        ..header(1)
    };
    journal.publish(&[header(1), b]).unwrap();
    assert_eq!(journal.since(0).unwrap().count(), 2);
    journal.push(header(2)).unwrap();
    assert!(journal.since(0).is_none());
    assert_eq!(journal.since(1).unwrap().count(), 1);
}

#[test]
fn skipping_a_world_step_forces_old_readers_to_compare_roots() {
    let mut journal = Changes::new(0, 4);
    journal.push(header(1)).unwrap();
    journal.push(header(3)).unwrap();
    assert!(journal.since(1).is_none());
    assert_eq!(journal.since(2).unwrap().count(), 1);
}
