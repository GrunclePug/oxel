use super::{Area, Geometry};
use oxel_core::glam::DVec3;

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
