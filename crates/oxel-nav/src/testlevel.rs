//! The test level: two rooms joined by a doorway, a pillar, a pool, stairs
//! up to a platform and a ramp too steep to walk. It straddles the corner
//! of tiles (0, 0), (1, 0), (0, 1) and (1, 1), with the pool on the corner.

use oxel_core::glam::DVec3;

use crate::{Area, Geometry};

/// An axis-aligned rectangle in plan.
#[derive(Clone, Copy, Debug)]
pub struct Rect {
    pub x0: f64,
    pub z0: f64,
    pub x1: f64,
    pub z1: f64,
}

const fn rect(x0: f64, z0: f64, x1: f64, z1: f64) -> Rect {
    Rect { x0, z0, x1, z1 }
}

/// The wall between the rooms.
pub const DOOR_X: f64 = 54.0;
/// The doorway's span along z.
pub const DOOR: (f64, f64) = (62.3, 63.7);
/// Height of the lintel's underside.
pub const LINTEL: f64 = 2.2;
pub const POOL: Rect = rect(60.0, 56.0, 68.0, 74.0);
pub const RAMP: Rect = rect(81.5, 46.0, 84.0, 50.0);
pub const STAIRS: Rect = rect(76.0, 78.0, 84.0, 82.0);
pub const PLATFORM: Rect = rect(84.0, 44.3, 93.7, 83.7);
pub const PLATFORM_Y: f64 = 3.0;
/// Start, in room A west of the pillar.
pub const START: DVec3 = DVec3::new(38.0, 0.0, 63.0);
/// Goal, on the platform just past the top of the ramp.
pub const GOAL: DVec3 = DVec3::new(89.0, 3.0, 48.0);
pub const CRATE: (DVec3, DVec3) = (DVec3::new(80.0, 0.0, 68.0), DVec3::new(81.0, 1.0, 69.0));

/// Boxes a character must keep its radius from at every height.
pub fn walls() -> Vec<(DVec3, DVec3)> {
    let b = |x0, z0, x1, z1| (DVec3::new(x0, 0.0, z0), DVec3::new(x1, 4.0, z1));
    vec![
        b(34.0, 44.0, 34.3, 84.0),
        b(93.7, 44.0, 94.0, 84.0),
        b(34.0, 44.0, 94.0, 44.3),
        b(34.0, 83.7, 94.0, 84.0),
        b(53.85, 44.3, 54.15, DOOR.0),
        b(53.85, DOOR.1, 54.15, 83.7),
        b(43.5, 62.5, 44.5, 63.5),
    ]
}

pub fn quad(g: &mut Geometry, v: [DVec3; 4], area: Area) {
    g.add_triangle(v[0], v[1], v[2], area);
    g.add_triangle(v[0], v[2], v[3], area);
}

/// A closed box with an upward-facing top.
pub fn add_box(g: &mut Geometry, lo: DVec3, hi: DVec3) {
    let p = |x: f64, y: f64, z: f64| DVec3::new(x, y, z);
    let (a, b) = (lo, hi);
    let area = Area::WALK;
    quad(
        g,
        [
            p(a.x, b.y, a.z),
            p(a.x, b.y, b.z),
            p(b.x, b.y, b.z),
            p(b.x, b.y, a.z),
        ],
        area,
    );
    quad(
        g,
        [
            p(a.x, a.y, a.z),
            p(b.x, a.y, a.z),
            p(b.x, a.y, b.z),
            p(a.x, a.y, b.z),
        ],
        area,
    );
    quad(
        g,
        [
            p(a.x, a.y, a.z),
            p(a.x, b.y, a.z),
            p(b.x, b.y, a.z),
            p(b.x, a.y, a.z),
        ],
        area,
    );
    quad(
        g,
        [
            p(a.x, a.y, b.z),
            p(b.x, a.y, b.z),
            p(b.x, b.y, b.z),
            p(a.x, b.y, b.z),
        ],
        area,
    );
    quad(
        g,
        [
            p(a.x, a.y, a.z),
            p(a.x, a.y, b.z),
            p(a.x, b.y, b.z),
            p(a.x, b.y, a.z),
        ],
        area,
    );
    quad(
        g,
        [
            p(b.x, a.y, a.z),
            p(b.x, b.y, a.z),
            p(b.x, b.y, b.z),
            p(b.x, a.y, b.z),
        ],
        area,
    );
}

pub fn level() -> Geometry {
    let mut g = Geometry::new();
    let p = DVec3::new;
    let bx = |g: &mut Geometry, x0, y0, z0, x1, y1, z1| add_box(g, p(x0, y0, z0), p(x1, y1, z1));
    // Floor slab around the pool.
    bx(&mut g, 34.0, -0.5, 44.0, POOL.x0, 0.0, 84.0);
    bx(&mut g, POOL.x1, -0.5, 44.0, 94.0, 0.0, 84.0);
    bx(&mut g, POOL.x0, -0.5, 44.0, POOL.x1, 0.0, POOL.z0);
    bx(&mut g, POOL.x0, -0.5, POOL.z1, POOL.x1, 0.0, 84.0);
    // Pool: a deep bottom and a water surface just below the floor.
    bx(&mut g, POOL.x0, -2.0, POOL.z0, POOL.x1, -1.5, POOL.z1);
    let wy = -0.3;
    quad(
        &mut g,
        [
            p(POOL.x0, wy, POOL.z0),
            p(POOL.x0, wy, POOL.z1),
            p(POOL.x1, wy, POOL.z1),
            p(POOL.x1, wy, POOL.z0),
        ],
        Area::WATER,
    );
    for (lo, hi) in walls() {
        add_box(&mut g, lo, hi);
    }
    // Lintel over the doorway.
    bx(&mut g, 53.85, LINTEL, DOOR.0, 54.15, 4.0, DOOR.1);
    // Stairs: ten 0.3 m steps with 0.8 m treads, up to the platform.
    for k in 0..10 {
        let k = f64::from(k);
        bx(
            &mut g,
            STAIRS.x0 + 0.8 * k,
            0.0,
            STAIRS.z0,
            STAIRS.x1,
            0.3 * (k + 1.0),
            STAIRS.z1,
        );
    }
    bx(
        &mut g,
        PLATFORM.x0,
        0.0,
        PLATFORM.z0,
        PLATFORM.x1,
        PLATFORM_Y,
        PLATFORM.z1,
    );
    // Ramp: rises 3 m over 2.5 m (50 degrees).
    let (r, top) = (RAMP, PLATFORM_Y);
    quad(
        &mut g,
        [
            p(r.x0, 0.0, r.z0),
            p(r.x0, 0.0, r.z1),
            p(r.x1, top, r.z1),
            p(r.x1, top, r.z0),
        ],
        Area::WALK,
    );
    g.add_triangle(
        p(r.x0, 0.0, r.z0),
        p(r.x1, 0.0, r.z0),
        p(r.x1, top, r.z0),
        Area::WALK,
    );
    g.add_triangle(
        p(r.x0, 0.0, r.z1),
        p(r.x1, top, r.z1),
        p(r.x1, 0.0, r.z1),
        Area::WALK,
    );
    g
}

/// Highest upward-facing surface at `(x, z)` no higher than `below`.
pub fn ground(g: &Geometry, x: f64, z: f64, below: f64) -> Option<f64> {
    let mut best: Option<f64> = None;
    for (t, _) in &g.tris {
        let [a, b, c] = t.map(|i| g.verts[i as usize]);
        if (b - a).cross(c - a).y <= 1e-9 {
            continue;
        }
        let o =
            |p: DVec3, q: DVec3, x: f64, z: f64| (q.x - p.x) * (z - p.z) - (q.z - p.z) * (x - p.x);
        let area = o(a, b, c.x, c.z);
        let (wa, wb) = (o(b, c, x, z) / area, o(c, a, x, z) / area);
        let wc = 1.0 - wa - wb;
        if wa < -1e-9 || wb < -1e-9 || wc < -1e-9 {
            continue;
        }
        let y = wa * a.y + wb * b.y + wc * c.y;
        if y <= below && best.is_none_or(|h| y > h) {
            best = Some(y);
        }
    }
    best
}

/// Distance in plan from segment `a`-`b` to rectangle `lo`-`hi`.
pub fn seg_rect_dist(a: DVec3, b: DVec3, lo: DVec3, hi: DVec3) -> f64 {
    // Sample densely; segments are at most a few tens of metres.
    let (ex, ez) = (b.x - a.x, b.z - a.z);
    let len = (ex * ex + ez * ez).sqrt();
    let n = (len / 0.01).ceil().max(1.0) as usize;
    let mut best = f64::MAX;
    for k in 0..=n {
        let t = k as f64 / n as f64;
        let (x, z) = (a.x + (b.x - a.x) * t, a.z + (b.z - a.z) * t);
        let dx = (lo.x - x).max(0.0).max(x - hi.x);
        let dz = (lo.z - z).max(0.0).max(z - hi.z);
        best = best.min((dx * dx + dz * dz).sqrt());
    }
    best
}
