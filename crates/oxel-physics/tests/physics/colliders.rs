use glam::{DQuat, DVec3};
use oxel_character::Character;
use oxel_chunks::Address;
use oxel_core::scene::EDGE;
use oxel_physics::*;

const SIDE: usize = 17;

/// A plane rising 0.3 m per metre along x, as chunk `(cx, cz)`'s samples.
fn ramp(cx: i32) -> Vec<f32> {
    let step = EDGE / 16.0;
    let mut h = Vec::new();
    for _row in 0..SIDE {
        for col in 0..SIDE {
            let x = f64::from(cx) * EDGE + step * f64::from(u8::try_from(col).expect("small"));
            #[expect(clippy::cast_possible_truncation, reason = "heights are f32")]
            h.push((0.3 * x) as f32);
        }
    }
    h
}

fn down(p: &mut Physics, x: f64, z: f64) -> Option<f64> {
    p.ray_cast(DVec3::new(x, 500.0, z), -DVec3::Y, 1000.0, HitFilter::WORLD)
        .map(|h| {
            assert_eq!(h.target, Target::World);
            h.point.y
        })
}

#[test]
fn sync_gives_the_same_colliders_in_any_order() {
    let coords = [(1, 0), (-1, 2), (0, 0), (1, 1), (0, 1)];
    let fields: Vec<(Address, Vec<f32>)> = coords
        .iter()
        .map(|&(x, z)| (oxel_core::scene::address(x, 3, z), ramp(x)))
        .collect();
    fn field((c, h): &(Address, Vec<f32>)) -> (Address, Heightfield<'_>) {
        (
            *c,
            Heightfield {
                side: SIDE,
                heights: h,
            },
        )
    }
    let mut a = Physics::new();
    let mut b = Physics::new();
    let sync = a.sync_terrain(fields.iter().map(field)).expect("valid");
    assert_eq!(
        sync,
        TerrainSync {
            added: 5,
            removed: 0
        }
    );
    b.sync_terrain(fields.iter().rev().map(field))
        .expect("valid");
    let listed: Vec<Address> = a.terrain_chunks().collect();
    assert_eq!(listed, b.terrain_chunks().collect::<Vec<_>>());
    // Ascending, as columns at y = 0.
    let mut want: Vec<Address> = coords
        .iter()
        .map(|&(x, z)| oxel_core::scene::address(x, 0, z))
        .collect();
    want.sort();
    assert_eq!(listed, want);
    // Dropping two and keeping the rest touches only those two.
    let sync = a
        .sync_terrain(fields[2..].iter().map(field))
        .expect("valid");
    assert_eq!(
        sync,
        TerrainSync {
            added: 0,
            removed: 2
        }
    );
    assert_eq!(a.terrain_chunks().count(), 3);
    assert!(a.remove_terrain(oxel_core::scene::address(0, 0, 0)));
    assert!(!a.remove_terrain(oxel_core::scene::address(0, 0, 0)));
}

#[test]
fn a_subdivided_heightfield_covers_just_its_column() {
    let mut p = Physics::new();
    let at = Address::flat(1, [1, 0, 2]);
    p.add_terrain(
        at,
        Heightfield {
            side: 2,
            heights: &[1.0; 4],
        },
    )
    .expect("valid");
    assert_eq!(p.terrain_chunks().next(), Some(at.surface()));
    assert_eq!(down(&mut p, 48.0, 16.0), Some(1.0));
    assert_eq!(down(&mut p, 80.0, 16.0), None);
    assert_eq!(down(&mut p, 48.0, 40.0), None);
}

#[test]
fn the_collider_lies_on_the_samples() {
    let mut p = Physics::new();
    for x in 0..2 {
        p.add_terrain(
            oxel_core::scene::address(x, 0, 0),
            Heightfield {
                side: SIDE,
                heights: &ramp(x),
            },
        )
        .expect("valid");
    }
    for (x, z) in [(1.0, 1.0), (31.5, 40.0), (64.0, 10.0), (100.0, 63.0)] {
        let y = down(&mut p, x, z).expect("ground");
        assert!((y - 0.3 * x).abs() < 1e-5, "({x}, {z}): {y}");
    }
    // Nothing past the chunks' edge.
    assert_eq!(down(&mut p, 130.0, 10.0), None);
}

#[test]
fn bad_heightfields_are_refused() {
    let mut p = Physics::new();
    let at = oxel_core::scene::address(0, 0, 0);
    for (side, heights) in [
        (1, vec![0.0]),
        (3, vec![0.0; 8]),
        (2, vec![0.0, f32::NAN, 0.0, 0.0]),
    ] {
        let field = Heightfield {
            side,
            heights: &heights,
        };
        assert!(
            matches!(p.add_terrain(at, field), Err(PhysicsError::Heightfield(_))),
            "{side} {heights:?}"
        );
    }
    assert_eq!(p.terrain_chunks().count(), 0);
}

#[test]
fn recentring_keeps_everything_where_it_was() {
    let mut p = Physics::new();
    p.add_box(
        DVec3::new(5.0, 3.0, 5.0),
        glam::DQuat::IDENTITY,
        DVec3::splat(0.5),
    );
    p.add_terrain(
        oxel_core::scene::address(0, 0, 0),
        Heightfield {
            side: SIDE,
            heights: &ramp(0),
        },
    )
    .expect("valid");
    let before = (down(&mut p, 5.0, 5.0), down(&mut p, 20.0, 30.0));
    // Near the origin nothing moves; far out the origin goes to the chunk corner.
    assert!(!p.follow(DVec3::new(1000.0, 0.0, -1000.0)));
    assert!(p.follow(DVec3::new(1100.0, 0.0, 30.0)));
    assert_eq!(p.origin(), DVec3::new(1088.0, 0.0, 0.0));
    let after = (down(&mut p, 5.0, 5.0), down(&mut p, 20.0, 30.0));
    assert_eq!(before.0, Some(3.5));
    for (a, b) in [(before.0, after.0), (before.1, after.1)] {
        let (a, b) = (a.expect("hit"), b.expect("hit"));
        assert!((a - b).abs() < 1e-9, "{a} then {b}");
    }
    // A character stands on the ramp the same way.
    let mut c = Character::new(
        Capsule {
            radius: 0.3,
            height: 1.8,
        },
        DVec3::new(20.0, 7.0, 30.0),
    );
    for _ in 0..30 {
        c.step(&mut p, DVec3::ZERO);
    }
    assert!(c.grounded && c.feet.y > 6.0 && c.feet.y < 6.2, "{}", c.feet);
}

#[test]
fn sliding_along_a_chunk_seam_never_catches() {
    // Two chunks whose shared edge is x = 64, on a slope across it.
    let mut p = Physics::new();
    for z in 0..2 {
        for x in 0..2 {
            p.add_terrain(
                oxel_core::scene::address(x, 0, z),
                Heightfield {
                    side: SIDE,
                    heights: &ramp(x),
                },
            )
            .expect("valid");
        }
    }
    // Walking along +Z with her centre on the seam.
    let mut c = Character::new(
        Capsule {
            radius: 0.3,
            height: 1.8,
        },
        DVec3::new(64.0, 19.3, 2.0),
    );
    let walk = DVec3::new(0.0, 0.0, 0.1);
    for tick in 0..1000 {
        let z = c.feet.z;
        c.step(&mut p, walk);
        if tick > 10 {
            assert!(c.grounded, "tick {tick}: airborne at {}", c.feet);
            assert!(c.feet.z - z > 0.099, "tick {tick}: caught at {}", c.feet);
            let rest = 0.3 * (oxel_core::libm::sqrt(1.0 + 0.09) - 1.0);
            let off = c.feet.y - 0.3 * c.feet.x - rest;
            assert!(
                off.abs() < 0.05,
                "tick {tick}: {off} m off the ground at {}",
                c.feet
            );
        }
    }
    assert!(c.feet.z > 100.0, "{}", c.feet);
}

#[test]
fn sync_chunk_boxes_adds_and_evicts_oriented_colliders() {
    let mut p = Physics::with_floating_origin();
    let deck = [(
        DVec3::new(10.0, 5.0, 10.0),
        glam::DQuat::IDENTITY,
        DVec3::new(4.0, 0.5, 4.0),
    )];
    let c0 = oxel_core::scene::address(0, 0, 0);
    let sync = p.sync_chunk_boxes([(c0, &deck[..])]);
    assert_eq!(
        sync,
        TerrainSync {
            added: 1,
            removed: 0
        }
    );
    assert_eq!(down(&mut p, 10.0, 10.0), Some(5.5));
    // Unchanging sync is a no-op.
    assert_eq!(
        p.sync_chunk_boxes([(c0, &deck[..])]),
        TerrainSync {
            added: 0,
            removed: 0
        }
    );
    // Evicting removes the collider cleanly.
    let sync = p.sync_chunk_boxes(std::iter::empty());
    assert_eq!(
        sync,
        TerrainSync {
            added: 0,
            removed: 1
        }
    );
    assert_eq!(down(&mut p, 10.0, 10.0), None);
}

#[test]
fn sync_chunk_shapes_scales_meshes_hulls_and_stops_characters() {
    // Concave gate-like wood mesh: a vertical pillar on x in [-0.5, 0.5], y in [0, 3], z in [-0.5, 0.5]
    // plus an overhead beam on x in [-0.5, 3.5], y in [2.5, 3.0], leaving x=2.0, y in [0, 2.5] open!
    let mut verts = Vec::new();
    let mut tris = Vec::new();
    let mut push_box = |lo: [f32; 3], hi: [f32; 3]| {
        let b = u32::try_from(verts.len()).unwrap();
        let pts = [
            [lo[0], lo[1], lo[2]],
            [hi[0], lo[1], lo[2]],
            [hi[0], hi[1], lo[2]],
            [lo[0], hi[1], lo[2]],
            [lo[0], lo[1], hi[2]],
            [hi[0], lo[1], hi[2]],
            [hi[0], hi[1], hi[2]],
            [lo[0], hi[1], hi[2]],
        ];
        for p in pts {
            verts.push(glam::Vec3::from_array(p));
        }
        for [i0, i1, i2, i3] in [
            [0, 3, 2, 1],
            [4, 5, 6, 7],
            [0, 1, 5, 4],
            [3, 7, 6, 2],
            [0, 4, 7, 3],
            [1, 2, 6, 5],
        ] {
            tris.push([b + i0, b + i1, b + i2]);
            tris.push([b + i0, b + i2, b + i3]);
        }
    };
    push_box([-0.5, 0.0, -0.5], [0.5, 3.0, 0.5]);
    push_box([-0.5, 2.5, -0.5], [3.5, 3.0, 0.5]);

    let mesh_col = oxel_asset::Collider::Mesh {
        vertices: verts,
        indices: tris,
    };
    let base_mesh = StaticShape::from_collider(&mesh_col).expect("valid trimesh");
    let scaled_mesh = base_mesh.scaled(1.5).expect("scaled trimesh");

    let hull_col = oxel_asset::Collider::Hull {
        points: [-0.5f32, 0.5]
            .iter()
            .flat_map(|&x| [0.0f32, 1.0].map(|y| (x, y)))
            .flat_map(|(x, y)| [-0.5f32, 0.5].map(|z| glam::Vec3::new(x, y, z)))
            .collect(),
    };
    let scaled_hull = StaticShape::from_collider(&hull_col)
        .expect("valid hull")
        .scaled(2.0)
        .expect("scaled hull");

    let mut p = Physics::with_floating_origin();
    p.add_box(
        DVec3::new(10.0, -0.5, 10.0),
        DQuat::IDENTITY,
        DVec3::new(30.0, 0.5, 30.0),
    );
    let c0 = oxel_core::scene::address(0, 0, 0);
    let placed = vec![
        PlacedShape {
            shape: scaled_mesh,
            pos: DVec3::new(10.0, 0.0, 10.0),
            rot: DQuat::IDENTITY,
        },
        PlacedShape {
            shape: scaled_hull,
            pos: DVec3::new(20.0, 0.0, 10.0),
            rot: DQuat::IDENTITY,
        },
    ];
    assert_eq!(
        p.sync_chunk_shapes([(c0, placed.as_slice())]),
        TerrainSync {
            added: 1,
            removed: 0
        }
    );
    // Same chunk again is a no-op.
    assert_eq!(
        p.sync_chunk_shapes([(c0, placed.as_slice())]),
        TerrainSync {
            added: 0,
            removed: 0
        }
    );

    let player = Capsule {
        radius: 0.3,
        height: 1.8,
    };
    // Walking straight at the scaled pillar (x=10, half-width 0.75, front face at z=10.75) stops!
    let mut hit_trunk = Character::new(player, DVec3::new(10.0, 0.05, 14.0));
    for _ in 0..120 {
        hit_trunk.step(&mut p, DVec3::new(0.0, 0.0, -0.06));
    }
    assert!(
        hit_trunk.feet.z > 10.9 && hit_trunk.feet.z < 11.4,
        "trunk stopped character: {}",
        hit_trunk.feet
    );

    // Walking under the scaled overhead beam (x=13.0, beam bottom at y=3.75 > 1.8) passes cleanly!
    let mut under_branch = Character::new(player, DVec3::new(13.0, 0.05, 14.0));
    for _ in 0..120 {
        under_branch.step(&mut p, DVec3::new(0.0, 0.0, -0.06));
    }
    assert!(
        under_branch.feet.z < 8.0,
        "open space under branch must stay passable: {}",
        under_branch.feet
    );

    // Scaled hull at x=20 (height 2.0, z in [9, 11]) stops the character too.
    let mut hit_rock = Character::new(player, DVec3::new(20.0, 0.05, 14.0));
    for _ in 0..120 {
        hit_rock.step(&mut p, DVec3::new(0.0, 0.0, -0.06));
    }
    assert!(
        hit_rock.feet.z > 11.1 && hit_rock.feet.z < 11.6,
        "rock hull stopped character: {}",
        hit_rock.feet
    );

    // Evicting removes all shapes cleanly.
    assert_eq!(
        p.sync_chunk_shapes(std::iter::empty()),
        TerrainSync {
            added: 0,
            removed: 1
        }
    );
    assert_eq!(down(&mut p, 10.0, 10.0), Some(0.0));
    assert_eq!(down(&mut p, 20.0, 10.0), Some(0.0));
}
