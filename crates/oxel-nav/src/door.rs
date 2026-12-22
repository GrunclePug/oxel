//! Doors on the navmesh: a door is an off-mesh link through
//! its doorway, enabled while the door is open.
//!
//! Build the tiles with each door's leaf closed (its box among the
//! geometry), so the mesh stops either side of the doorway and the link is
//! the only way through. Toggling the link changes no tile, so a door
//! opening or closing costs nothing to rebuild.

use oxel_world::Door;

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
