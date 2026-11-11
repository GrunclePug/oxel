//! Doors on the navmesh (SPEC 5.22): a door is an off-mesh link through
//! its doorway, enabled while the door is open.
//!
//! Build the tiles with each door's leaf closed (its box among the
//! geometry), so the mesh stops either side of the doorway and the link is
//! the only way through. Toggling the link changes no tile, so a door
//! opening or closing costs nothing to rebuild.

use oxel_core::Door;

use crate::{Area, NavMesh, OffMeshLink};

/// How far, in metres, a door's link reaches out from the doorway's plane
/// on each side, beyond half the leaf's thickness: past the gap the
/// mesh's erosion leaves around the closed leaf (the character radius).
pub const DOOR_LINK_REACH: f64 = 1.0;

impl OffMeshLink {
    /// The link through `door`'s doorway, on its floor: from
    /// [`DOOR_LINK_REACH`] behind the closed leaf to as far in front, both
    /// ways, walkable ground, under the game's `id` (paths through it get
    /// `LinkStart(id)` and `LinkEnd(id)` waypoints, where a character opens
    /// the door or waits for it).
    pub fn through_door(door: &Door, id: u32) -> Self {
        let reach = DOOR_LINK_REACH + door.leaf.z / 2.0;
        let (mid, across) = (door.doorway(), door.across());
        Self {
            start: mid - across * reach,
            end: mid + across * reach,
            radius: DOOR_LINK_REACH / 2.0,
            bidirectional: true,
            area: Area::WALK,
            id,
        }
    }
}

impl NavMesh {
    /// Enables link `index` while `door` is open ([`Door::passable`]) and
    /// disables it otherwise. Returns false when there is no such link.
    pub fn sync_door(&mut self, index: usize, door: &Door) -> bool {
        self.set_link_enabled(index, door.passable())
    }
}

#[cfg(test)]
mod tests {
    use oxel_core::glam::DVec3;
    use oxel_core::{DoorState, Hinge};

    use super::*;
    use crate::testlevel::add_box;
    use crate::{Config, Filter, Geometry, WaypointKind, build_tile};

    /// A yard 20 m across with a house in it: walls round x 6 to 14, z 6 to
    /// 14, and a 1.4 m doorway in the south wall (z = 14) from x 9.3 to 10.7.
    fn yard(leaf: bool) -> (Geometry, Door) {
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

    fn mesh(g: &Geometry) -> NavMesh {
        let cfg = Config::default();
        let mut m = NavMesh::new(&cfg);
        for c in g.tiles(&cfg) {
            m.add_tile(build_tile(&g.tile_input(c, &cfg), &cfg).expect("yard builds"));
        }
        m
    }

    const OUTSIDE: DVec3 = DVec3::new(10.0, 0.0, 18.0);
    const INSIDE: DVec3 = DVec3::new(10.0, 0.0, 10.0);

    #[test]
    fn a_closed_door_blocks_paths_and_an_open_one_lets_them_through() {
        // Without the leaf, the doorway is wide enough to walk through.
        let (open_g, _) = yard(false);
        let f = Filter::walking();
        let bare = mesh(&open_g).path(OUTSIDE, INSIDE, &f).expect("on mesh");
        assert!(bare.corridor.complete, "the doorway is passable");

        let (g, mut door) = yard(true);
        let mut m = mesh(&g);
        // The closed leaf cuts the mesh: no way in.
        let walled = m.path(OUTSIDE, INSIDE, &f).expect("on mesh");
        assert!(!walled.corridor.complete, "the leaf seals the doorway");

        let link = m.add_link(OffMeshLink::through_door(&door, 5));
        assert!(m.sync_door(link, &door));
        assert!(!m.link_enabled(link));
        let closed = m.path(OUTSIDE, INSIDE, &f).expect("on mesh");
        assert!(!closed.corridor.complete, "a closed door blocks the path");

        door.state = DoorState::Open;
        door.open = 1.0;
        assert!(m.sync_door(link, &door));
        assert!(m.link_enabled(link));
        let open = m.path(OUTSIDE, INSIDE, &f).expect("on mesh");
        assert!(open.corridor.complete, "an open door lets the path through");
        let kinds: Vec<WaypointKind> = open.waypoints.iter().map(|w| w.kind).collect();
        assert!(
            kinds.contains(&WaypointKind::LinkStart(5))
                && kinds.contains(&WaypointKind::LinkEnd(5)),
            "{kinds:?}"
        );
        // And out again the other way.
        let back = m.path(INSIDE, OUTSIDE, &f).expect("on mesh");
        assert!(back.corridor.complete);

        // Closing it again (even partway) blocks it again.
        door.toggle();
        door.step();
        assert!(m.sync_door(link, &door));
        assert!(
            !m.path(OUTSIDE, INSIDE, &f)
                .expect("on mesh")
                .corridor
                .complete
        );
        assert!(!m.sync_door(link + 1, &door), "no such link");
    }
}
