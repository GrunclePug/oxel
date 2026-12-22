//! The same doorway for link queries and walker traversal.

use oxel_core::glam::DVec3;
use oxel_nav::{Area, Config, Geometry, NavMesh, build_tile};
use oxel_world::{Door, Hinge};

#[path = "boxes.rs"]
mod boxes;
pub use boxes::add_box;

/// A yard 20 m across with a house in it: walls round x 6 to 14, z 6 to
/// 14, and a 1.4 m doorway in the south wall (z = 14) from x 9.3 to 10.7.
pub fn yard(leaf: bool) -> (Geometry, Door) {
    let mut g = Geometry::new();
    let b = |g: &mut Geometry, lo: [f64; 3], hi: [f64; 3]| {
        add_box(g, DVec3::from_array(lo), DVec3::from_array(hi));
    };
    b(&mut g, [0.0, -0.2, 0.0], [20.0, 0.0, 20.0]);
    b(&mut g, [5.9, 0.0, 5.9], [14.1, 3.0, 6.1]);
    b(&mut g, [5.9, 0.0, 5.9], [6.1, 3.0, 14.1]);
    b(&mut g, [13.9, 0.0, 5.9], [14.1, 3.0, 14.1]);
    b(&mut g, [5.9, 0.0, 13.9], [9.3, 3.0, 14.1]);
    b(&mut g, [10.7, 0.0, 13.9], [14.1, 3.0, 14.1]);
    let door = Door::new(
        Hinge {
            pos: DVec3::new(9.3, 0.0, 14.0),
            yaw: 0.0,
            swing: 90.0,
        },
        DVec3::new(1.4, 2.1, 0.06),
    );
    if leaf {
        b(&mut g, [9.3, 0.0, 13.97], [10.7, 2.1, 14.03]);
    }
    (g, door)
}

pub fn mesh(g: &Geometry) -> NavMesh {
    let cfg = Config::default();
    let mut m = NavMesh::new(&cfg);
    for c in g.tiles(&cfg) {
        m.add_tile(build_tile(&g.tile_input(c, &cfg), &cfg).expect("yard builds"));
    }
    m
}

pub const OUTSIDE: DVec3 = DVec3::new(10.0, 0.0, 18.0);
pub const INSIDE: DVec3 = DVec3::new(10.0, 0.0, 10.0);
