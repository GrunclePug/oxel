//! Path, tile, determinism and query tests on the test level.

use std::sync::OnceLock;

use oxel_core::Rng;
use oxel_core::glam::DVec3;

use crate::testlevel::{self as lvl, Rect};
use crate::{
    Area, Config, Filter, Geometry, NavMesh, OffMeshLink, TileCoord, WaypointKind, build_tile,
};

/// The four tiles the test level covers.
const TILES: [TileCoord; 4] = [
    TileCoord::new(0, 0),
    TileCoord::new(0, 1),
    TileCoord::new(1, 0),
    TileCoord::new(1, 1),
];

/// Pinned hash of the test level's four tiles. Changes only when the
/// build changes on purpose.
const PINNED: u64 = 0x996a_5f3d_a94e_0176;

fn build_all(g: &Geometry, cfg: &Config) -> NavMesh {
    let mut m = NavMesh::new(cfg);
    for c in TILES {
        m.add_tile(build_tile(&g.tile_input(c, cfg), cfg).expect("test level builds"));
    }
    m
}

fn level() -> &'static (Geometry, NavMesh) {
    static L: OnceLock<(Geometry, NavMesh)> = OnceLock::new();
    L.get_or_init(|| {
        let g = lvl::level();
        let m = build_all(&g, &Config::default());
        (g, m)
    })
}

fn combined_hash(m: &NavMesh) -> u64 {
    let mut bytes = Vec::new();
    for t in m.tiles() {
        bytes.extend(t.hash().to_le_bytes());
    }
    crate::tile::fnv(&bytes)
}

fn segments(w: &[crate::Waypoint]) -> impl Iterator<Item = (DVec3, DVec3)> + '_ {
    w.windows(2).map(|p| (p[0].pos, p[1].pos))
}

fn crosses_rect(a: DVec3, b: DVec3, r: Rect, shrink: f64) -> bool {
    let lo = DVec3::new(r.x0 + shrink, 0.0, r.z0 + shrink);
    let hi = DVec3::new(r.x1 - shrink, 0.0, r.z1 - shrink);
    lvl::seg_rect_dist(a, b, lo, hi) == 0.0
}

#[test]
fn level_path_uses_doorway_and_stairs_and_keeps_clear() {
    let (g, m) = level();
    let cfg = Config::default();
    let path = m
        .path(lvl::START, lvl::GOAL, &Filter::walking())
        .expect("start and goal are on the mesh");
    for w in &path.waypoints {
        eprintln!("{:?} {:.2} {:.2} {:.2}", w.kind, w.pos.x, w.pos.y, w.pos.z);
    }
    assert!(path.corridor.complete, "the goal is reachable");
    let w = &path.waypoints;
    let last = w.last().expect("path has waypoints");
    assert!(
        last.pos.distance(lvl::GOAL) < 0.3,
        "path ends at the goal: {:?}",
        last.pos
    );

    // Through the doorway: the path crosses the dividing wall once, inside
    // the door less the radius, under the lintel.
    let r = f64::from(cfg.radius);
    let mut crossings = 0;
    for (a, b) in segments(w) {
        if (a.x - lvl::DOOR_X) * (b.x - lvl::DOOR_X) < 0.0 {
            crossings += 1;
            let t = (lvl::DOOR_X - a.x) / (b.x - a.x);
            let z = a.z + (b.z - a.z) * t;
            let y = a.y + (b.y - a.y) * t;
            assert!(
                z > lvl::DOOR.0 + r - 0.05 && z < lvl::DOOR.1 - r + 0.05,
                "door crossing at z {z}"
            );
            assert!(
                y + f64::from(cfg.height) <= lvl::LINTEL + 0.5,
                "door crossing at height {y}"
            );
        }
    }
    assert_eq!(crossings, 1, "the path crosses the wall exactly once");

    // Climbs the stairs, never touches the ramp or the pool.
    assert!(
        segments(w).any(|(a, b)| crosses_rect(a, b, lvl::STAIRS, 0.0)),
        "the path climbs the stairs"
    );
    for (a, b) in segments(w) {
        assert!(
            !crosses_rect(a, b, lvl::RAMP, 0.0),
            "segment {a} - {b} crosses the steep ramp"
        );
        assert!(
            !crosses_rect(a, b, lvl::POOL, 0.05),
            "segment {a} - {b} crosses the pool"
        );
    }

    // Keeps the radius from every wall and the pillar.
    let mut clearance = f64::MAX;
    for (a, b) in segments(w) {
        for (lo, hi) in lvl::walls() {
            clearance = clearance.min(lvl::seg_rect_dist(a, b, lo, hi));
        }
    }
    eprintln!("least clearance {clearance:.3} m");
    assert!(
        clearance >= r - 0.05,
        "path comes within {clearance} m of a wall"
    );

    // Every waypoint lies on the surface under it.
    for p in w {
        let gy =
            lvl::ground(g, p.pos.x, p.pos.z, p.pos.y + 0.5).expect("ground under every waypoint");
        assert!(
            (p.pos.y - gy).abs() < 0.25,
            "waypoint {} is {} m off the ground",
            p.pos,
            p.pos.y - gy
        );
    }
}

/// Paths over open floor across a tile edge are one straight segment
/// whose corridor spans both tiles, and a raycast along it is unblocked.
#[test]
fn path_across_tile_edge_is_continuous() {
    let (_, m) = level();
    let cases = [
        (DVec3::new(57.0, 0.0, 47.0), DVec3::new(79.0, 0.0, 52.0), 2),
        (DVec3::new(37.0, 0.0, 50.0), DVec3::new(41.0, 0.0, 75.0), 2),
        // Diagonally across the tile corner, around the pool.
        (DVec3::new(58.0, 0.0, 50.0), DVec3::new(70.0, 0.0, 78.0), 4),
    ];
    for (a, b, tiles) in cases {
        let path = m
            .path(a, b, &Filter::walking())
            .expect("ends are on the mesh");
        assert!(path.corridor.complete, "{a} to {b} is reachable");
        let mut seen: Vec<TileCoord> = path.corridor.polys.iter().map(|r| r.tile).collect();
        seen.sort();
        seen.dedup();
        assert!(
            seen.len() >= tiles.min(2),
            "{a} to {b} corridor spans tiles {seen:?}"
        );
        let w = &path.waypoints;
        assert!(
            w.first().expect("start").pos.distance(a) < 0.2,
            "path starts at {a}"
        );
        assert!(
            w.last().expect("end").pos.distance(b) < 0.2,
            "path ends at {b}"
        );
        if tiles == 2 {
            assert_eq!(w.len(), 2, "{a} to {b} over open floor is straight: {w:?}");
            let (sr, sp) = m
                .nearest(a, DVec3::splat(1.0), &Filter::walking())
                .expect("start on mesh");
            let hit = m.raycast(sr, sp, b, &Filter::walking());
            assert_eq!(
                hit.t, None,
                "raycast {a} to {b} crosses the tile edge unblocked"
            );
        }
        // Consecutive corridor polygons share an edge: the path never jumps.
        for p in path.corridor.polys.windows(2) {
            let mut steps = Vec::new();
            m.steps(p[0], &mut steps);
            assert!(
                steps.iter().any(|s| s.0 == p[1]),
                "{:?} is not next to {:?}",
                p[0],
                p[1]
            );
        }
    }
}

/// Rebuilding one tile after its geometry changes leaves its neighbours'
/// bytes as they were, matches a fresh build and stays connected.
#[test]
fn rebuilding_one_tile_keeps_neighbours() {
    let (_, m) = level();
    let cfg = Config::default();
    let mut g2 = lvl::level();
    lvl::add_box(&mut g2, lvl::CRATE.0, lvl::CRATE.1);
    let changed = TileCoord::new(1, 1);
    let before: Vec<(TileCoord, Vec<u8>)> = m.tiles().map(|t| (t.coord, t.to_bytes())).collect();
    let mut m2 = m.clone();
    let rebuilt = build_tile(&g2.tile_input(changed, &cfg), &cfg).expect("rebuilt tile builds");
    let old = m2.add_tile(rebuilt).expect("tile (1, 1) was there");
    assert_ne!(
        old.to_bytes(),
        m2.tile(changed).expect("rebuilt").to_bytes(),
        "the crate changes the tile"
    );
    for (c, bytes) in &before {
        if *c != changed {
            assert_eq!(
                &m2.tile(*c).expect("neighbour kept").to_bytes(),
                bytes,
                "tile {c:?} bytes changed"
            );
        }
    }
    let fresh = build_all(&g2, &cfg);
    for t in fresh.tiles() {
        assert_eq!(
            t.to_bytes(),
            m2.tile(t.coord).expect("same tiles").to_bytes(),
            "tile {:?}",
            t.coord
        );
    }
    // Still connected to every neighbour, and the new crate is walked round.
    for (a, b) in [
        (DVec3::new(70.0, 0.0, 68.5), DVec3::new(90.0, 3.0, 70.0)),
        (DVec3::new(78.0, 0.0, 70.0), DVec3::new(70.0, 0.0, 50.0)),
        (DVec3::new(78.0, 0.0, 68.5), DVec3::new(40.0, 0.0, 75.0)),
        (lvl::START, lvl::GOAL),
    ] {
        let path = m2
            .path(a, b, &Filter::walking())
            .expect("ends are on the mesh");
        assert!(
            path.corridor.complete,
            "{a} to {b} is reachable after the rebuild"
        );
        let (lo, hi) = lvl::CRATE;
        for (p, q) in segments(&path.waypoints) {
            let d = lvl::seg_rect_dist(p, q, lo, hi);
            assert!(
                d >= f64::from(cfg.radius) - 0.05,
                "{p} - {q} passes {d} m from the crate"
            );
        }
    }
    // The crate was open floor before: the old mesh walks straight through it.
    let (a, b) = (DVec3::new(78.0, 0.0, 68.5), DVec3::new(83.0, 0.0, 68.5));
    assert_eq!(
        m.path(a, b, &Filter::walking())
            .expect("on mesh")
            .waypoints
            .len(),
        2
    );
    assert!(
        m2.path(a, b, &Filter::walking())
            .expect("on mesh")
            .waypoints
            .len()
            > 2
    );
}

/// The built tiles hash to a pinned constant, and two builds agree byte
/// for byte.
#[test]
fn tiles_hash_to_pinned_constant() {
    let (g, m) = level();
    let again = build_all(g, &Config::default());
    for (a, b) in m.tiles().zip(again.tiles()) {
        assert_eq!(
            a.to_bytes(),
            b.to_bytes(),
            "tile {:?} differs between builds",
            a.coord
        );
    }
    for t in m.tiles() {
        eprintln!(
            "tile {:?}: {} polys, hash {:#018x}",
            t.coord,
            t.polys.len(),
            t.hash()
        );
    }
    let h = combined_hash(m);
    assert_eq!(
        h, PINNED,
        "tile hash {h:#018x} differs from the pinned {PINNED:#018x}"
    );
}

/// Random points from one seed repeat; another seed gives others; every
/// point is on the mesh and reachable from where the search started.
#[test]
fn random_points_are_seeded_and_reachable() {
    let (_, m) = level();
    let f = Filter::walking();
    let (sr, sp) = m
        .nearest(lvl::START, DVec3::splat(1.0), &f)
        .expect("start on mesh");
    let draw = |seed: u64| {
        let mut rng = Rng::new(seed);
        let mut out = Vec::new();
        for _ in 0..20 {
            out.push(
                m.random_point_around(sr, sp, 30.0, &f, &mut rng)
                    .expect("a point"),
            );
        }
        for _ in 0..20 {
            out.push(m.random_point(&f, &mut rng).expect("a point"));
        }
        out
    };
    let a = draw(7);
    assert_eq!(a, draw(7), "same seed, same points");
    assert_ne!(a, draw(8), "another seed, other points");
    for (k, (r, p)) in a.iter().enumerate() {
        let (_, poly) = m.poly(*r).expect("point's polygon exists");
        assert!(f.passes(poly.area), "point {p} is on an excluded area");
        let on = m.closest_point_on_poly(*r, *p).expect("polygon exists").0;
        assert!(on.distance(*p) < 1e-6, "point {p} is on its polygon");
        let path = m.path(lvl::START, *p, &f).expect("ends on mesh");
        if !path.corridor.complete {
            let (t, poly) = m.poly(*r).expect("exists");
            let v: Vec<DVec3> = (0..usize::from(poly.count))
                .map(|i| t.vert_world(poly, i))
                .collect();
            eprintln!("{r:?} {:?} {v:?}", poly.neis);
        }
        assert!(path.corridor.complete, "point {k} at {p} is reachable");
        if k < 20 {
            // The point's polygon reaches into the circle (the point
            // itself may lie beyond it in a large polygon).
            let near = m.closest_point_on_poly(*r, sp).expect("polygon exists").0;
            assert!(
                (near - sp).with_y(0.0).length() <= 30.0 + 1e-6,
                "point {p} is on a polygon reaching into the radius"
            );
        }
    }
}

/// A ladder link up the platform's side is used when it is shorter, with
/// link waypoints at its ends, and not once removed from the filter.
#[test]
fn off_mesh_link_is_used() {
    let (_, m) = level();
    let mut m2 = m.clone();
    let ladder = OffMeshLink {
        start: DVec3::new(83.4, 0.0, 60.0),
        end: DVec3::new(84.6, 3.0, 60.0),
        radius: 0.5,
        bidirectional: true,
        area: Area::GAME,
        id: 42,
    };
    m2.add_link(ladder);
    let (a, b) = (DVec3::new(76.0, 0.0, 60.0), DVec3::new(90.0, 3.0, 60.0));
    let f = Filter::walking();
    let long = m.path(a, b, &f).expect("on mesh");
    let short = m2.path(a, b, &f).expect("on mesh");
    let kinds: Vec<WaypointKind> = short.waypoints.iter().map(|w| w.kind).collect();
    assert!(long.corridor.complete && short.corridor.complete);
    assert!(
        kinds.contains(&WaypointKind::LinkStart(42)) && kinds.contains(&WaypointKind::LinkEnd(42)),
        "{kinds:?}"
    );
    let len = |w: &[crate::Waypoint]| segments(w).map(|(p, q)| p.distance(q)).sum::<f64>();
    assert!(
        len(&short.waypoints) < 20.0 && len(&long.waypoints) > 30.0,
        "the ladder is a shortcut"
    );
    // Down again, the other way.
    let back = m2.path(b, a, &f).expect("on mesh");
    assert!(
        back.waypoints
            .iter()
            .any(|w| w.kind == WaypointKind::LinkStart(42)),
        "used in reverse"
    );
    // Excluding the link's area goes the long way round.
    let no = m2
        .path(a, b, &f.clone().excluding(Area::GAME))
        .expect("on mesh");
    assert!(no.waypoints.iter().all(|w| matches!(
        w.kind,
        WaypointKind::Start | WaypointKind::Corner | WaypointKind::End
    )));
}

/// Raycasts stop at the dividing wall less the radius and pass over open
/// floor.
#[test]
fn raycast_stops_at_walls() {
    let (_, m) = level();
    let f = Filter::walking();
    let s = DVec3::new(38.0, 0.0, 50.0);
    let (sr, sp) = m.nearest(s, DVec3::splat(1.0), &f).expect("on mesh");
    let e = DVec3::new(60.0, 0.0, 50.0);
    let hit = m.raycast(sr, sp, e, &f);
    let t = hit.t.expect("the wall blocks the ray");
    let x = sp.x + (e.x - sp.x) * t;
    let wall = 53.85 - f64::from(Config::default().radius);
    assert!(
        (x - wall).abs() < 0.3,
        "ray stops at x {x}, the wall less the radius is {wall}"
    );
    assert!(
        hit.normal.x < -0.9,
        "hit normal {} faces back along the ray",
        hit.normal
    );
    assert_eq!(m.raycast(sr, sp, DVec3::new(50.0, 0.0, 50.0), &f).t, None);
}

/// Water, the steep ramp and spots inside walls have no walkable mesh.
#[test]
fn nearest_avoids_water_ramp_and_walls() {
    let (_, m) = level();
    let pool = DVec3::new(64.0, -0.3, 65.0);
    let (r, p) = m
        .nearest(pool, DVec3::new(8.0, 1.0, 8.0), &Filter::walking())
        .expect("floor near the pool");
    assert!(m.poly(r).expect("exists").1.area == Area::WALK);
    assert!(
        !crosses_rect(p, p, lvl::POOL, 0.05),
        "nearest walkable point {p} is outside the pool"
    );
    let (r, _) = m
        .nearest(pool, DVec3::new(1.0, 1.0, 1.0), &Filter::all())
        .expect("water surface");
    assert_eq!(
        m.poly(r).expect("exists").1.area,
        Area::WATER,
        "the pool is meshed as water"
    );
    // The ramp's middle: no surface within 0.6 m of its height.
    assert!(
        m.nearest(
            DVec3::new(82.75, 1.5, 48.0),
            DVec3::new(0.5, 0.6, 0.5),
            &Filter::all()
        )
        .is_none()
    );
    // Inside the closed platform box there is no floor, only its top.
    assert!(
        m.nearest(
            DVec3::new(88.0, 0.0, 60.0),
            DVec3::new(0.5, 1.0, 0.5),
            &Filter::all()
        )
        .is_none()
    );
    assert!(
        m.nearest(
            DVec3::new(88.0, 3.0, 60.0),
            DVec3::new(0.5, 1.0, 0.5),
            &Filter::all()
        )
        .is_some()
    );
    // Inside the pillar, the nearest point is beyond its face plus the radius.
    let (_, p) = m
        .nearest(
            DVec3::new(44.0, 0.0, 63.0),
            DVec3::new(2.0, 1.0, 2.0),
            &Filter::walking(),
        )
        .expect("near");
    let d = lvl::seg_rect_dist(
        p,
        p,
        DVec3::new(43.5, 0.0, 62.5),
        DVec3::new(44.5, 0.0, 63.5),
    );
    assert!(d >= 0.35, "nearest point {p} is {d} m from the pillar");
}

#[test]
fn config_validation() {
    let ok = Config::default();
    assert!(ok.validate().is_ok());
    assert_eq!(ok.tile_cells(), 320);
    assert_eq!(ok.radius_cells(), 2);
    type Case = (&'static str, fn(&mut Config));
    let cases: [Case; 6] = [
        ("cell size not dividing the tile", |c| c.cell_size = 0.3),
        ("zero cell height", |c| c.cell_height = 0.0),
        ("negative radius", |c| c.radius = -0.1),
        ("vertical slope", |c| c.max_slope_deg = 90.0),
        ("height range upside down", |c| {
            c.max_height = c.min_height - 1.0
        }),
        ("zero detail error", |c| c.detail_max_error = 0.0),
    ];
    for (name, f) in cases {
        let mut c = Config::default();
        f(&mut c);
        assert!(c.validate().is_err(), "{name} is rejected");
        assert!(
            build_tile(&crate::TileInput::new(TileCoord::new(0, 0)), &c).is_err(),
            "{name} fails the build"
        );
    }
}

#[test]
fn roof_overlap_room_routes_and_loft_clearance() {
    let cfg = Config::default();
    for extra in [false, true] {
        let mut g = crate::heightfield::tests::roofs(extra);
        if extra {
            lvl::add_box(
                &mut g,
                DVec3::new(8.0, 3.0, 4.0),
                DVec3::new(16.0, 3.4, 20.0),
            );
            // A connected wing of the loft has a lower underside, while its
            // top remains level with the main deck.
            lvl::add_box(&mut g, DVec3::new(4.0, 1.4, 4.0), DVec3::new(8.5, 3.4, 8.0));
        }
        // Resolve independent building pieces through the runtime model path.
        let template = oxel_asset::MeshData::cuboid([1.0; 3], [1.0; 3]).vertices[0];
        let meshes = g
            .verts
            .as_chunks::<36>()
            .0
            .iter()
            .map(|piece| oxel_asset::MeshData {
                vertices: piece
                    .iter()
                    .map(|p| oxel_asset::Vertex {
                        pos: p.as_vec3().to_array(),
                        ..template
                    })
                    .collect(),
                indices: (0..36).collect(),
            })
            .collect();
        let assets = oxel_asset::AssetSet::from_meshes(meshes, Vec::new());
        let building = oxel_asset::building::BuildingData {
            name: "overlapping-roofs".into(),
            instances: (0..assets.models.len())
                .map(|i| oxel_asset::building::Instance {
                    model: oxel_asset::ModelId(u32::try_from(i).unwrap()),
                    pos: DVec3::ZERO,
                    turns: 0,
                })
                .collect(),
            collision: vec![oxel_asset::building::Collision::Model; assets.models.len()],
            rooms: Default::default(),
            doorways: Vec::new(),
            openings: Default::default(),
        };
        let mut g = Geometry::new();
        g.add_building(
            &building,
            &assets,
            oxel_asset::building::BuildingPose {
                origin: DVec3::ZERO,
                rotation: oxel_core::glam::DQuat::IDENTITY,
            },
        );
        let mut mesh = NavMesh::new(&cfg);
        mesh.add_tile(
            build_tile(&g.tile_input(TileCoord::new(0, 0), &cfg), &cfg).expect("room builds"),
        );
        let filter = Filter::walking();
        assert!(
            mesh.path(
                DVec3::new(5.0, 0.0, 12.0),
                DVec3::new(19.0, 0.0, 12.0),
                &filter
            )
            .unwrap()
            .corridor
            .complete
        );
        for x in 10..15 {
            for z in 10..15 {
                for y in if extra { vec![0.0, 3.4] } else { vec![0.0] } {
                    assert!(
                        mesh.nearest(
                            DVec3::new(f64::from(x), y, f64::from(z)),
                            DVec3::splat(0.25),
                            &filter
                        )
                        .is_some(),
                        "missing floor at {x},{y},{z}"
                    );
                    assert!(
                        mesh.path(
                            DVec3::new(12.0, y, 12.0),
                            DVec3::new(f64::from(x), y, f64::from(z)),
                            &filter
                        )
                        .unwrap()
                        .corridor
                        .complete
                    );
                }
            }
        }
        if extra {
            assert!(
                mesh.nearest(DVec3::new(5.5, 0.0, 6.0), DVec3::splat(0.25), &filter)
                    .is_none()
            );
            assert!(
                mesh.nearest(DVec3::new(12.0, 3.1, 12.0), DVec3::splat(0.1), &filter)
                    .is_none()
            );
        }
    }
}

#[test]
fn overlapping_plinth_and_block_stay_solid() {
    let cfg = Config::default();
    for top in [1.02, 1.05, 1.09, 1.15] {
        let mut g = Geometry::new();
        lvl::add_box(
            &mut g,
            DVec3::new(0.0, -0.5, 0.0),
            DVec3::new(20.0, 0.0, 20.0),
        );
        lvl::add_box(&mut g, DVec3::new(4.0, 0.0, 4.0), DVec3::new(8.0, top, 8.0));
        lvl::add_box(&mut g, DVec3::new(3.0, 1.0, 3.0), DVec3::new(9.0, 4.0, 9.0));
        let mut mesh = NavMesh::new(&cfg);
        mesh.add_tile(build_tile(&g.tile_input(TileCoord::new(0, 0), &cfg), &cfg).unwrap());
        assert!(
            mesh.nearest(
                DVec3::new(6.0, 1.1, 6.0),
                DVec3::splat(0.3),
                &Filter::walking()
            )
            .is_none(),
            "top={top}"
        );
    }
}

#[test]
fn open_surfaces_do_not_hollow_closed_solids() {
    let cfg = Config::default();
    for case in ['A', 'B', 'C', 'E', 'F'] {
        for top in [1.02, 1.05, 1.09] {
            for reverse in [false, true] {
                let mut g = Geometry::new();
                if case == 'E' || case == 'F' {
                    lvl::add_box(
                        &mut g,
                        DVec3::new(0.0, if case == 'E' { -2000.0 } else { -0.5 }, 0.0),
                        DVec3::new(20.0, 0.0, 20.0),
                    );
                } else {
                    lvl::quad(
                        &mut g,
                        [
                            DVec3::new(0.0, 0.0, 0.0),
                            DVec3::new(0.0, 0.0, 20.0),
                            DVec3::new(20.0, 0.0, 20.0),
                            DVec3::new(20.0, 0.0, 0.0),
                        ],
                        Area::WALK,
                    );
                }
                if case == 'F' {
                    lvl::quad(
                        &mut g,
                        [
                            DVec3::new(0.0, 0.5, 0.0),
                            DVec3::new(0.0, 0.5, 20.0),
                            DVec3::new(20.0, 0.5, 20.0),
                            DVec3::new(20.0, 0.5, 0.0),
                        ],
                        Area::WALK,
                    );
                }
                let plinth = case == 'B' || case == 'F';
                if plinth {
                    lvl::add_box(&mut g, DVec3::new(4.0, 0.0, 4.0), DVec3::new(8.0, top, 8.0));
                }
                let bottom = if plinth {
                    1.0
                } else if case == 'C' {
                    0.2
                } else {
                    0.0
                };
                let (lo, hi) = if plinth { (3.0, 9.0) } else { (4.0, 8.0) };
                lvl::add_box(
                    &mut g,
                    DVec3::new(lo, bottom, lo),
                    DVec3::new(hi, if plinth { 4.0 } else { 3.0 }, hi),
                );
                if reverse {
                    g.tris.reverse();
                }
                let mut mesh = NavMesh::new(&cfg);
                mesh.add_tile(build_tile(&g.tile_input(TileCoord::new(0, 0), &cfg), &cfg).unwrap());
                assert!(
                    mesh.nearest(
                        DVec3::new(6.0, if plinth { 1.1 } else { bottom + 0.1 }, 6.0),
                        DVec3::new(0.3, 0.5, 0.3),
                        &Filter::walking()
                    )
                    .is_none(),
                    "case={case} top={top} reverse={reverse}"
                );
            }
        }
    }
}

#[test]
fn shared_edge_open_surfaces_keep_boxes_solid() {
    // The box crosses tile edges at 5 m: shell recovery must precede culling.
    let cfg = Config {
        tile_size: 5.0,
        ..Config::default()
    };
    for variant in 0..5 {
        let grid = variant < 2;
        for top in [1.02, 1.05, 1.09] {
            for reverse in [false, true] {
                let mut g = Geometry::new();
                if grid {
                    for x in 0..5 {
                        for z in 0..5 {
                            let (x, z) = (f64::from(x * 4), f64::from(z * 4));
                            lvl::quad(
                                &mut g,
                                [
                                    DVec3::new(x, 0.0, z),
                                    DVec3::new(x, 0.0, z + 4.0),
                                    DVec3::new(x + 4.0, 0.0, z + 4.0),
                                    DVec3::new(x + 4.0, 0.0, z),
                                ],
                                Area::WALK,
                            );
                        }
                    }
                    lvl::add_box(&mut g, DVec3::new(4.0, 0.0, 4.0), DVec3::new(8.0, 3.0, 8.0));
                    if variant == 1 {
                        for v in &mut g.verts {
                            if v.x == 0.0 || v.x == 20.0 || v.z == 0.0 || v.z == 20.0 {
                                v.y = 1.0;
                            }
                        }
                    }
                } else if variant == 4 {
                    lvl::quad(
                        &mut g,
                        [
                            DVec3::ZERO,
                            DVec3::new(0.0, 0.0, 20.0),
                            DVec3::new(20.0, 0.0, 20.0),
                            DVec3::new(20.0, 0.0, 0.0),
                        ],
                        Area::WALK,
                    );
                    lvl::add_box(&mut g, DVec3::new(4.0, 0.0, 4.0), DVec3::new(8.0, 3.0, 8.0));
                    lvl::quad(
                        &mut g,
                        [
                            DVec3::new(8.0, 3.0, 4.0),
                            DVec3::new(8.0, 3.0, 8.0),
                            DVec3::new(12.0, 3.0, 8.0),
                            DVec3::new(12.0, 3.0, 4.0),
                        ],
                        Area::WALK,
                    );
                } else {
                    lvl::add_box(
                        &mut g,
                        DVec3::new(0.0, -0.5, 0.0),
                        DVec3::new(20.0, 0.0, 20.0),
                    );
                    lvl::add_box(&mut g, DVec3::new(4.0, 0.0, 4.0), DVec3::new(8.0, top, 8.0));
                    lvl::add_box(&mut g, DVec3::new(3.0, 1.0, 3.0), DVec3::new(9.0, 4.0, 9.0));
                    let start = g.verts.len();
                    lvl::quad(
                        &mut g,
                        [
                            DVec3::new(3.0, 4.0, 3.0),
                            DVec3::new(3.0, 4.0, 9.0),
                            DVec3::new(9.0, 4.0, 9.0),
                            DVec3::new(9.0, 4.0, 3.0),
                        ],
                        Area::WALK,
                    );
                    if variant == 3 {
                        g.verts.truncate(start);
                        g.tris.truncate(g.tris.len() - 2);
                        lvl::quad(
                            &mut g,
                            [
                                DVec3::new(3.0, 4.0, 9.0),
                                DVec3::new(9.0, 4.0, 9.0),
                                DVec3::new(9.0, 4.0, 3.0),
                                DVec3::new(3.0, 4.0, 3.0),
                            ],
                            Area::WALK,
                        );
                    }
                }
                if reverse {
                    let old = g;
                    g = Geometry::new();
                    for (t, area) in old.tris.iter().rev() {
                        let [a, b, c] = t.map(|i| old.verts[i as usize]);
                        g.add_triangle(a, b, c, *area);
                    }
                }
                let intervals = shell_column_intervals(&g, 6.13, 6.17);
                let mut without_sheet = Geometry::new();
                if grid || variant == 4 {
                    lvl::add_box(
                        &mut without_sheet,
                        DVec3::new(4.0, 0.0, 4.0),
                        DVec3::new(8.0, 3.0, 8.0),
                    );
                } else {
                    lvl::add_box(
                        &mut without_sheet,
                        DVec3::new(0.0, -0.5, 0.0),
                        DVec3::new(20.0, 0.0, 20.0),
                    );
                    lvl::add_box(
                        &mut without_sheet,
                        DVec3::new(4.0, 0.0, 4.0),
                        DVec3::new(8.0, top, 8.0),
                    );
                    lvl::add_box(
                        &mut without_sheet,
                        DVec3::new(3.0, 1.0, 3.0),
                        DVec3::new(9.0, 4.0, 9.0),
                    );
                }
                assert_eq!(
                    intervals,
                    shell_column_intervals(&without_sheet, 6.13, 6.17)
                );
                let expected = if grid || variant == 4 {
                    vec![(0.0, 3.0)]
                } else {
                    vec![(-0.5, 4.0)]
                };
                assert_eq!(intervals, expected, "variant={variant} reverse={reverse}");
                let mut mesh = NavMesh::new(&cfg);
                for tile in g.tiles(&cfg) {
                    mesh.add_tile(build_tile(&g.tile_input(tile, &cfg), &cfg).unwrap());
                }
                assert!(
                    mesh.nearest(
                        DVec3::new(6.0, if grid || variant == 4 { 0.1 } else { 1.1 }, 6.0),
                        DVec3::new(0.3, 0.5, 0.3),
                        &Filter::walking()
                    )
                    .is_none(),
                    "grid={grid} top={top} reverse={reverse}"
                );
                for p in [
                    DVec3::new(6.0, if grid || variant == 4 { 3.1 } else { 4.1 }, 6.0),
                    DVec3::new(14.0, 0.1, 10.0),
                ] {
                    assert!(
                        mesh.nearest(p, DVec3::new(0.3, 0.5, 0.3), &Filter::walking())
                            .is_some(),
                        "exposed {p:?} variant={variant}"
                    );
                }
                if variant == 4 {
                    assert!(
                        mesh.nearest(
                            DVec3::new(10.0, 3.1, 6.0),
                            DVec3::new(0.3, 0.5, 0.3),
                            &Filter::walking()
                        )
                        .is_some()
                    );
                }
            }
        }
    }
}

// Probe away from triangle diagonals; production half-open arithmetic has its
// own regression. This checks boundary recovery independently of voxel filling.
fn shell_column_intervals(g: &Geometry, x: f64, z: f64) -> Vec<(f64, f64)> {
    let closed = crate::geom::closed_faces(&g.verts, &g.tris);
    let mut crossings = Vec::new();
    for ((t, _), closed) in g.tris.iter().zip(closed) {
        if !closed {
            continue;
        }
        let [a, b, c] = t.map(|i| g.verts[i as usize]);
        let n = (b - a).cross(c - a);
        if n.y == 0.0 {
            continue;
        }
        let edge = |a: DVec3, b: DVec3| (b.x - a.x) * (z - a.z) - (b.z - a.z) * (x - a.x);
        let e = [edge(a, b), edge(b, c), edge(c, a)];
        if !(e.iter().all(|&v| v >= 0.0) || e.iter().all(|&v| v <= 0.0)) {
            continue;
        }
        let y = a.y - (n.x * (x - a.x) + n.z * (z - a.z)) / n.y;
        crossings.push((y, if n.y < 0.0 { 1 } else { -1 }));
    }
    crossings.sort_by(|a, b| a.0.total_cmp(&b.0).then(a.1.cmp(&b.1)));
    let mut depth = 0;
    let mut start = 0.0;
    let mut out = Vec::new();
    for (y, delta) in crossings {
        if depth == 0 && delta > 0 {
            start = y;
        }
        depth += delta;
        if depth == 0 && y > start {
            if let Some((_, hi)) = out.last_mut().filter(|(_, hi)| *hi == start) {
                *hi = y;
            } else {
                out.push((start, y));
            }
        }
    }
    out
}

#[test]
fn tilted_abutting_floor_seam() {
    use oxel_core::glam::DQuat;
    let pose = DQuat::from_xyzw(
        -0.0031141501739440696,
        0.7071032408362269,
        0.0005618420634875949,
        0.7071032408362269,
    );
    for max_height in [2.0, 8.0] {
        let mut cfg = Config {
            cell_height: 0.025,
            radius: 0.3,
            height: 1.75,
            min_height: -2.0,
            max_height,
            ..Config::default()
        };
        let mut g = Geometry::new();
        for z in [0.0, 8.0] {
            lvl::add_box(
                &mut g,
                DVec3::new(-4.0, -0.2, z - 4.0),
                DVec3::new(4.0, 0.0, z + 4.0),
            );
            lvl::add_box(
                &mut g,
                DVec3::new(-4.0, 3.04, z - 4.0),
                DVec3::new(4.0, 3.2, z + 4.0),
            );
            for x in [-3.0, 0.0, 3.0] {
                lvl::add_box(
                    &mut g,
                    DVec3::new(x - 0.09, 2.8, z - 4.0),
                    DVec3::new(x + 0.09, 3.08, z + 4.0),
                );
            }
            for (x, angle) in [(-2.18, -29.0_f64), (2.18, 29.0_f64)] {
                let start = g.verts.len();
                lvl::add_box(
                    &mut g,
                    DVec3::new(-2.625, -0.11, -4.4),
                    DVec3::new(2.625, 0.11, 4.4),
                );
                for v in &mut g.verts[start..] {
                    *v = DQuat::from_rotation_z(angle.to_radians()) * *v + DVec3::new(x, 4.3, z);
                }
            }
        }
        for v in &mut g.verts {
            *v = pose * *v;
        }
        if max_height == 8.0 {
            let (lo, hi) = g.bounds().expect("posed geometry");
            cfg.min_height = (lo.y - 2.0) as f32;
            cfg.max_height = (hi.y + 2.0) as f32;
        }
        eprintln!("range={max_height} bounds={:?}", g.bounds());
        let mut mesh = NavMesh::new(&cfg);
        for tile in g.tiles(&cfg) {
            mesh.add_tile(build_tile(&g.tile_input(tile, &cfg), &cfg).unwrap());
        }
        for x in [-2.0, 0.0, 2.0] {
            for i in 0..=10 {
                let p = pose * DVec3::new(x, 0.0, 3.5 + f64::from(i) * 0.1);
                assert!(
                    mesh.nearest(p, DVec3::splat(0.2), &Filter::walking())
                        .is_some(),
                    "range={max_height} x={x} i={i}"
                );
            }
            assert!(
                mesh.path(
                    pose * DVec3::new(x, 0.0, 3.0),
                    pose * DVec3::new(x, 0.0, 5.0),
                    &Filter::walking()
                )
                .expect("cross-seam route")
                .corridor
                .complete
            );
        }
    }
}
