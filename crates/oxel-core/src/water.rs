//! Water bodies the simulation can query: lakes and seas with a flat surface,
//! and river segments whose surface slopes along them and which carry a
//! current.
//!
//! The simulation's surface is flat (or the river's straight slope); waves are
//! for the renderer only, so queries stay cheap and deterministic. Terrain
//! fills these from its generator; tests place them by hand.

use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

/// Optical properties of one water body, in linear RGB.
/// These values affect rendering only.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct WaterLook {
    /// Deep-water scattering colour.
    pub scatter: [f32; 3],
    /// Beer-Lambert extinction per metre, by channel.
    pub absorption: [f32; 3],
    /// Contact depth in metres where foam disappears (greater than 0.03).
    pub foam_depth: f32,
    /// Fraction of the lit foam colour mixed over the surface.
    pub foam_strength: f32,
}

impl Default for WaterLook {
    fn default() -> Self {
        Self {
            scatter: [0.004, 0.018, 0.028],
            absorption: [0.48, 0.095, 0.045],
            foam_depth: 0.3,
            foam_strength: 0.8,
        }
    }
}

/// Exact resident water and optional looks, indexed in body order.
/// Missing look entries use [`WaterLook::default`]. Games can share this
/// through an `Arc` in snapshots until residency or a look changes.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct WaterScene {
    /// The same bodies used for simulation queries.
    pub water: Water,
    /// Per-body optical properties; missing entries use the default.
    #[serde(default)]
    pub looks: Vec<WaterLook>,
}

/// An area in the xz plane.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum Area {
    /// An axis-aligned rectangle from `min` to `max` (x, z), edges included.
    Rect {
        /// The corner with the lowest x and z.
        min: DVec2,
        /// The corner with the highest x and z.
        max: DVec2,
    },
    /// A simple polygon of (x, z) corners in order, either way round.
    /// A point on an edge may count as inside or outside.
    Polygon(Vec<DVec2>),
}

impl Area {
    /// Whether the (x, z) point `p` lies in the area.
    pub fn contains(&self, p: DVec2) -> bool {
        match self {
            Area::Rect { min, max } => p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y,
            Area::Polygon(corners) => {
                // Even-odd rule: count the edges a ray toward +x crosses.
                let mut inside = false;
                let mut j = corners.len().wrapping_sub(1);
                for (i, a) in corners.iter().enumerate() {
                    let b = corners[j];
                    if (a.y > p.y) != (b.y > p.y) {
                        let x = a.x + (p.y - a.y) * (b.x - a.x) / (b.y - a.y);
                        if p.x < x {
                            inside = !inside;
                        }
                    }
                    j = i;
                }
                inside
            }
        }
    }
}

/// A body of water with a flat surface over an area: a lake, a pond or the sea.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Pool {
    /// The surface's height (y) in metres.
    pub surface: f64,
    /// Where the water is, in xz.
    pub area: Area,
}

/// A straight stretch of river: a band of water around the line from `from`
/// to `to` (their x and z), whose surface runs straight from `from.y` to
/// `to.y`, flowing from `from` toward `to`.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct River {
    /// The upstream end of the centre line, at the surface.
    pub from: DVec3,
    /// The downstream end of the centre line, at the surface.
    pub to: DVec3,
    /// Half the river's width in metres.
    pub half_width: f64,
    /// The current's speed in m/s, horizontal, along the segment.
    pub speed: f64,
}

impl River {
    /// The surface height and current over the (x, z) point `p`, if the
    /// river covers it: within `half_width` of the centre line, between its ends.
    fn over(&self, p: DVec2) -> Option<(f64, DVec3)> {
        let a = DVec2::new(self.from.x, self.from.z);
        let b = DVec2::new(self.to.x, self.to.z);
        let ab = b - a;
        let len2 = ab.length_squared();
        if len2 <= 0.0 {
            return None;
        }
        let t = (p - a).dot(ab) / len2;
        if !(0.0..=1.0).contains(&t) {
            return None;
        }
        let across = (p - (a + ab * t)).length();
        if across > self.half_width {
            return None;
        }
        let surface = self.from.y + (self.to.y - self.from.y) * t;
        let dir = ab / len2.sqrt();
        Some((surface, DVec3::new(dir.x, 0.0, dir.y) * self.speed))
    }
}

/// One body of water.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum WaterBody {
    /// Still water with a flat surface.
    Pool(Pool),
    /// A river segment with a sloping surface and a current.
    River(River),
}

impl WaterBody {
    /// The surface height and current over the (x, z) point `p`, if this
    /// body covers it.
    fn over(&self, p: DVec2) -> Option<(f64, DVec3)> {
        match self {
            WaterBody::Pool(pool) => pool.area.contains(p).then_some((pool.surface, DVec3::ZERO)),
            WaterBody::River(river) => river.over(p),
        }
    }
}

/// The water at a point: its surface above the point and the current there.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct WaterAt {
    /// The surface's height (y) above the point.
    pub surface: f64,
    /// How far below the surface the point is, in metres (positive).
    pub depth: f64,
    /// The water's velocity in m/s.
    pub current: DVec3,
}

/// Every body of water the simulation knows, queried by point.
///
/// Where bodies overlap, a point belongs to the one whose surface is highest
/// above it; on a tie, the one added first. Water has no bottom here: the
/// ground is the physics world's, so a point under the ground of a lake still
/// reports a depth.
#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Water {
    /// The bodies, in the order they were added.
    pub bodies: Vec<WaterBody>,
}

impl Water {
    /// Probe vertically downward from `above`. Returns the body index and
    /// highest surface at or below it; ties select the first body.
    /// Games map the index to their own stable identity, independent of residency.
    pub fn cast_surface(&self, above: DVec3) -> Option<(usize, DVec3)> {
        if !above.is_finite() {
            return None;
        }
        let mut best: Option<(usize, DVec3)> = None;
        for (i, body) in self.bodies.iter().enumerate() {
            let Some((y, _)) = body.over(DVec2::new(above.x, above.z)) else {
                continue;
            };
            if y <= above.y && best.is_none_or(|(_, p)| y > p.y) {
                best = Some((i, DVec3::new(above.x, y, above.z)));
            }
        }
        best
    }
    /// No water anywhere.
    pub fn new() -> Self {
        Self::default()
    }

    /// Adds a body of water.
    pub fn add(&mut self, body: WaterBody) {
        self.bodies.push(body);
    }

    /// The water `point` is in, or `None` when it is dry: outside every body
    /// or not below its surface.
    pub fn at(&self, point: DVec3) -> Option<WaterAt> {
        let p = DVec2::new(point.x, point.z);
        let mut best: Option<WaterAt> = None;
        for body in &self.bodies {
            let Some((surface, current)) = body.over(p) else {
                continue;
            };
            let depth = surface - point.y;
            if depth > 0.0 && best.is_none_or(|b| depth > b.depth) {
                best = Some(WaterAt {
                    surface,
                    depth,
                    current,
                });
            }
        }
        best
    }

    /// How far below the water's surface `point` is, in metres; 0 when dry.
    pub fn depth_at(&self, point: DVec3) -> f64 {
        self.at(point).map_or(0.0, |w| w.depth)
    }

    /// The water's velocity at `point` in m/s; zero when dry or in still water.
    pub fn current_at(&self, point: DVec3) -> DVec3 {
        self.at(point).map_or(DVec3::ZERO, |w| w.current)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn lake() -> WaterBody {
        WaterBody::Pool(Pool {
            surface: 2.0,
            area: Area::Rect {
                min: DVec2::new(-10.0, -10.0),
                max: DVec2::new(10.0, 10.0),
            },
        })
    }

    #[test]
    fn a_lake_reports_depth_below_its_surface_inside_its_area() {
        let mut w = Water::new();
        w.add(lake());
        let cases = [
            ("centre, 3 m down", DVec3::new(0.0, -1.0, 0.0), 3.0),
            ("just under", DVec3::new(5.0, 1.75, -5.0), 0.25),
            ("at the surface is dry", DVec3::new(0.0, 2.0, 0.0), 0.0),
            ("above", DVec3::new(0.0, 5.0, 0.0), 0.0),
            ("on the edge", DVec3::new(10.0, 0.0, 10.0), 2.0),
            ("outside", DVec3::new(10.5, 0.0, 0.0), 0.0),
        ];
        for (name, p, depth) in cases {
            assert_eq!(w.depth_at(p), depth, "{name}");
            assert_eq!(w.current_at(p), DVec3::ZERO, "{name}");
        }
        assert_eq!(Water::new().depth_at(DVec3::NEG_Y * 100.0), 0.0);
    }

    #[test]
    fn polygons_hold_their_inside_either_way_round() {
        // An L shape: the notch at x > 2, z > 2 is outside.
        let l = vec![
            DVec2::new(0.0, 0.0),
            DVec2::new(4.0, 0.0),
            DVec2::new(4.0, 2.0),
            DVec2::new(2.0, 2.0),
            DVec2::new(2.0, 4.0),
            DVec2::new(0.0, 4.0),
        ];
        let reversed: Vec<DVec2> = l.iter().rev().copied().collect();
        let cases = [
            (DVec2::new(1.0, 1.0), true),
            (DVec2::new(3.0, 1.0), true),
            (DVec2::new(1.0, 3.0), true),
            (DVec2::new(3.0, 3.0), false),
            (DVec2::new(-1.0, 1.0), false),
            (DVec2::new(1.0, 5.0), false),
        ];
        for corners in [l, reversed] {
            let area = Area::Polygon(corners);
            for (p, inside) in cases {
                assert_eq!(area.contains(p), inside, "{p}");
            }
        }
        assert!(!Area::Polygon(Vec::new()).contains(DVec2::ZERO));
    }

    #[test]
    fn a_river_slopes_along_its_line_and_carries_its_current() {
        // 20 m along +x, falling 1 m, 4 m wide, flowing at 1.5 m/s.
        let mut w = Water::new();
        w.add(WaterBody::River(River {
            from: DVec3::new(0.0, 1.0, 0.0),
            to: DVec3::new(20.0, 0.0, 0.0),
            half_width: 2.0,
            speed: 1.5,
        }));
        let flow = DVec3::new(1.5, 0.0, 0.0);
        let cases = [
            ("upstream end", DVec3::new(0.0, -1.0, 0.0), 2.0, flow),
            ("halfway", DVec3::new(10.0, -1.0, 1.5), 1.5, flow),
            ("downstream end", DVec3::new(20.0, -1.0, -2.0), 1.0, flow),
            (
                "too far across",
                DVec3::new(10.0, -1.0, 2.5),
                0.0,
                DVec3::ZERO,
            ),
            (
                "before the start",
                DVec3::new(-0.5, -1.0, 0.0),
                0.0,
                DVec3::ZERO,
            ),
            (
                "past the end",
                DVec3::new(20.5, -1.0, 0.0),
                0.0,
                DVec3::ZERO,
            ),
            (
                "above the surface",
                DVec3::new(10.0, 0.6, 0.0),
                0.0,
                DVec3::ZERO,
            ),
        ];
        for (name, p, depth, current) in cases {
            assert!(
                (w.depth_at(p) - depth).abs() < 1e-12,
                "{name}: {}",
                w.depth_at(p)
            );
            assert_eq!(w.current_at(p), current, "{name}");
        }
        // A diagonal river flows along its own direction.
        let diagonal = WaterBody::River(River {
            from: DVec3::ZERO,
            to: DVec3::new(-3.0, 0.0, 4.0),
            half_width: 1.0,
            speed: 2.0,
        });
        let w = Water {
            bodies: vec![diagonal],
        };
        let c = w.current_at(DVec3::new(-1.5, -0.5, 2.0));
        assert!((c - DVec3::new(-1.2, 0.0, 1.6)).length() < 1e-12, "{c}");
    }

    #[test]
    fn where_bodies_overlap_the_highest_surface_wins_then_the_first() {
        let river = |surface: f64| {
            WaterBody::River(River {
                from: DVec3::new(-20.0, surface, 0.0),
                to: DVec3::new(20.0, surface, 0.0),
                half_width: 1.0,
                speed: 1.0,
            })
        };
        let p = DVec3::new(0.0, 0.0, 0.0);
        // The river is higher than the lake: its current applies.
        let w = Water {
            bodies: vec![lake(), river(3.0)],
        };
        assert_eq!(w.depth_at(p), 3.0);
        assert_eq!(w.current_at(p), DVec3::X);
        // Lower: the lake's still water.
        let w = Water {
            bodies: vec![lake(), river(1.0)],
        };
        assert_eq!(w.depth_at(p), 2.0);
        assert_eq!(w.current_at(p), DVec3::ZERO);
        // Level: the first added.
        for (bodies, current) in [
            (vec![lake(), river(2.0)], DVec3::ZERO),
            (vec![river(2.0), lake()], DVec3::X),
        ] {
            let w = Water { bodies };
            assert_eq!(w.current_at(p), current);
        }
    }

    #[test]
    fn water_round_trips_through_ron() {
        let w = Water {
            bodies: vec![
                lake(),
                WaterBody::River(River {
                    from: DVec3::new(1.0, 2.0, 3.0),
                    to: DVec3::new(4.0, 1.0, 6.0),
                    half_width: 2.5,
                    speed: 0.75,
                }),
                WaterBody::Pool(Pool {
                    surface: -1.0,
                    area: Area::Polygon(vec![DVec2::ZERO, DVec2::X, DVec2::Y]),
                }),
            ],
        };
        let text = ron::to_string(&w).expect("serializes");
        let back: Water = ron::from_str(&text).expect("parses");
        assert_eq!(back, w);
    }
}
