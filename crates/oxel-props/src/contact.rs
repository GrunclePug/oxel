//! What of a thing others run into: its hulls, cut off where the ground begins. What is
//! below is weight that touches nothing.
use super::kinds::{Hold, Kind};
use glam::{DMat3, DQuat, DVec3, dvec3};
use oxel_bodies::{
    Part, Shape, Solid,
    rapier::{parry::transformation::try_convex_hull, prelude as engine},
};

/// The ground in the axes of a thing.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Cut {
    pub up: DVec3,
    /// How far the origin is below it, m.
    pub deep: f64,
}
impl Cut {
    fn over(&self, p: DVec3) -> f64 {
        self.up.dot(p) - self.deep
    }
    /// The parts of a hull above and below the ground. The one that a plane cuts out of a
    /// hull is the hull of all places where a line between two corners goes through it.
    fn halves(&self, hull: &[DVec3]) -> [Vec<DVec3>; 2] {
        let (above, below): (Vec<DVec3>, Vec<DVec3>) =
            hull.iter().partition(|p| self.over(**p) >= 0.);
        let through = above.iter().flat_map(|a| {
            below.iter().map(move |b| {
                let (high, low) = (self.over(*a), self.over(*b));
                a.lerp(*b, high / (high - low))
            })
        });
        let through: Vec<DVec3> = through.collect();
        [above, below].map(|half| tidy(half.into_iter().chain(through.iter().copied())))
    }
}
/// Only the corners of a hull, or nothing if it is thinner than a leaf.
fn tidy(points: impl Iterator<Item = DVec3>) -> Vec<DVec3> {
    let points: Vec<_> = points
        .map(|p| engine::Vector::from_array(p.to_array()))
        .collect();
    if points.len() < 4 {
        return vec![];
    }
    let Ok((corners, _)) = try_convex_hull(&points) else {
        return vec![];
    };
    let whole = engine::SharedShape::convex_hull(&corners)
        .is_some_and(|hull| hull.mass_properties(1.).mass() > 1e-6);
    if !whole {
        return vec![];
    }
    corners
        .iter()
        .map(|p| DVec3::from_array(p.to_array()))
        .collect()
}

/// A plate of concrete that shows over the ground, m. A body stands on what touches.
const RIM: f64 = 0.02;
const CONCRETE: f64 = 2400.;

impl Kind {
    /// One of a size as a body, whose origin is that of the file.
    pub fn solid(&self, scale: f64, hold: Hold, cut: Cut) -> Solid {
        let part = |points: Vec<DVec3>| {
            let points = points.iter().map(|p| p.to_array()).collect();
            Part::new(Shape::Hull { points }, self.matter.density)
        };
        let mut parts = vec![];
        for hull in &self.body().hulls {
            let hull: Vec<DVec3> = hull.iter().map(|p| *p * scale).collect();
            // What stands on nothing needs no foot.
            if hold == Hold::Built {
                parts.push(part(hull));
                continue;
            }
            let [above, below] = cut.halves(&hull);
            if !above.is_empty() {
                parts.push(part(above));
            }
            if !below.is_empty() {
                parts.push(part(below).ballast());
            }
        }
        if let Hold::Cast([radius, deep]) = hold {
            let turn = DQuat::from_rotation_arc(DVec3::Y, cut.up).to_array();
            let round = |from: f64, to: f64| {
                let shape = Shape::Cylinder {
                    radius,
                    half: 0.5 * (to - from),
                };
                let at = cut.up * (cut.deep + 0.5 * (from + to));
                Part::new(shape, CONCRETE).at(at.to_array()).turned(turn)
            };
            parts.extend([round(0., RIM), round(-deep, 0.).ballast()]);
        }
        assert!(
            parts.iter().any(|p| p.touches),
            "{} is all below the ground",
            self.name
        );
        Solid::of(parts).rubbing(self.matter.friction)
    }
}

/// A flat side of a hull, for feet.
#[derive(Clone, Debug)]
pub struct Side {
    /// Its middle in the axes of the hull, and the turn that lays Y along its normal.
    pub at: DVec3,
    pub turn: DQuat,
    /// It in strips, each from its lowest to its highest corner in those axes, below 0.
    pub boxes: Vec<[[f64; 3]; 2]>,
}
/// All sides of a hull. The feet of people know boxes, so each side is cut into strips
/// that are as wide as it is there.
pub fn sides(points: &[[f64; 3]]) -> Vec<Side> {
    const STRIPS: u32 = 6;
    let points: Vec<_> = points
        .iter()
        .map(|p| engine::Vector::from_array(*p))
        .collect();
    let Some(hull) = engine::SharedShape::convex_hull(&points) else {
        return vec![];
    };
    let hull = hull
        .as_convex_polyhedron()
        .expect("the hull of points is a polyhedron");
    let side = |k: usize| {
        let face = &hull.faces()[k];
        let first = face.first_vertex_or_edge as usize;
        let ends = first..first + face.num_vertices_or_edges as usize;
        let corners: Vec<DVec3> = hull.vertices_adj_to_face()[ends]
            .iter()
            .map(|&i| DVec3::from_array(hull.points()[i as usize].to_array()))
            .collect();
        let out = DVec3::from_array(face.normal.to_array());
        let at = corners.iter().sum::<DVec3>() / corners.len() as f64;
        let edges = || (0..corners.len()).map(|i| [corners[i], corners[(i + 1) % corners.len()]]);
        let along = edges()
            .map(|[a, b]| b - a)
            .max_by(|a, b| a.length_squared().total_cmp(&b.length_squared()))?
            .reject_from(out)
            .try_normalize()?;
        let across = along.cross(out);
        let turn = DQuat::from_mat3(&DMat3::from_cols(along, out, across));
        let flat = |p: DVec3| [(p - at).dot(along), (p - at).dot(across)];
        let span = |k: usize| {
            let all = || corners.iter().map(|c| flat(*c)[k]);
            [
                all().fold(f64::INFINITY, f64::min),
                all().fold(f64::NEG_INFINITY, f64::max),
            ]
        };
        let [low, high] = span(0);
        // A box has a useful underside as well as a top. Keep the full
        // thickness of a step or a lintel, and make it a single piece.
        if corners.len() == 4 && hull.points().len() == 8 {
            let [left, right] = span(1);
            let depth = hull
                .points()
                .iter()
                .map(|p| (at - DVec3::from_array(p.to_array())).dot(out))
                .fold(0., f64::max);
            let corner = |v: f64, a: f64, b: f64| (v - a).abs().min((v - b).abs()) < 1e-7;
            if hull.points().iter().all(|p| {
                let p = DVec3::from_array(p.to_array());
                let [x, z] = flat(p);
                corner(x, low, high)
                    && corner(z, left, right)
                    && corner((at - p).dot(out), 0., depth)
            }) {
                return Some(Side {
                    at,
                    turn,
                    boxes: vec![[[low, -depth, left], [high, 0., right]]],
                });
            }
        }
        let step = (high - low) / f64::from(STRIPS);
        let strip = |i: u32| {
            let from = low + step * f64::from(i);
            let middle = from + 0.5 * step;
            let hits = edges().filter_map(|[a, b]| {
                let ([u, v], [s, t]) = (flat(a), flat(b));
                ((u < middle) != (s < middle)).then_some(v + (t - v) * (middle - u) / (s - u))
            });
            let ends = hits.fold([f64::INFINITY, f64::NEG_INFINITY], |[a, b], v| {
                [a.min(v), b.max(v)]
            });
            (ends[0] < ends[1]).then(|| {
                let deep = dvec3(from, -0.2, ends[0]).to_array();
                [deep, [from + step, 0., ends[1]]]
            })
        };
        Some(Side {
            at,
            turn,
            boxes: (0..STRIPS).filter_map(strip).collect(),
        })
    };
    (0..hull.faces().len()).filter_map(side).collect()
}

#[test]
fn a_box_keeps_the_height_of_its_underside() {
    let points = [
        [-1., 1.38, -0.06],
        [-1., 1.38, 0.06],
        [-1., 1.5, -0.06],
        [-1., 1.5, 0.06],
        [1., 1.38, -0.06],
        [1., 1.38, 0.06],
        [1., 1.5, -0.06],
        [1., 1.5, 0.06],
    ];
    let top = sides(&points)
        .into_iter()
        .find(|s| (s.turn * DVec3::Y).y > 0.99)
        .unwrap();
    let low = top
        .boxes
        .iter()
        .map(|[lo, _]| top.at.y + lo[1])
        .fold(f64::INFINITY, f64::min);
    assert!((low - 1.38).abs() < 1e-6, "underside at {low} m");
}
