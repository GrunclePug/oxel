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
