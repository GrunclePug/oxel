//! A door changes path availability without rebuilding the mesh.
#![cfg(feature = "doors")]

use oxel_nav::{Filter, OffMeshLink, WaypointKind};
use oxel_world::DoorState;

#[path = "support/yard.rs"]
mod testyard;
use testyard::{INSIDE, OUTSIDE, mesh, yard};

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
    let discovered = m
        .path_with_links(OUTSIDE, INSIDE, &f, &[link])
        .expect("on mesh");
    assert!(discovered.corridor.complete);
    assert!(
        discovered
            .waypoints
            .iter()
            .any(|w| w.kind == WaypointKind::LinkStart(5))
    );
    assert!(
        !m.link_enabled(link),
        "discovery must leave the shared mesh unchanged"
    );
    assert!(!m.path(OUTSIDE, INSIDE, &f).unwrap().corridor.complete);

    door.state = DoorState::Open;
    door.open = 1.0;
    assert!(m.sync_door(link, &door));
    assert!(m.link_enabled(link));
    let open = m.path(OUTSIDE, INSIDE, &f).expect("on mesh");
    assert!(open.corridor.complete, "an open door lets the path through");
    let kinds: Vec<WaypointKind> = open.waypoints.iter().map(|w| w.kind).collect();
    assert!(
        kinds.contains(&WaypointKind::LinkStart(5)) && kinds.contains(&WaypointKind::LinkEnd(5)),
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
