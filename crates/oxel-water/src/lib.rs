//! Water bodies the simulation can query: lakes and seas with a flat surface,
//! and river courses whose surface slopes along them and which carry a
//! current.
//!
//! The simulation's surface is a flat pool or a downhill ribbon. Waves are
//! for the renderer only, so queries stay cheap and deterministic. Terrain
//! fills these from its generator; tests place them by hand.

use glam::{DVec2, DVec3};
use serde::{Deserialize, Serialize};

mod waves;
pub use waves::{WaterWaveKind, WaterWaves};

/// Optical and wave settings of one water body. Colours are linear RGB.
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
    /// Visual waves. A missing value uses the field default for generated
    /// water and the original flat geometry for authored water.
    #[serde(default)]
    pub waves: Option<WaterWaves>,
}

impl Default for WaterLook {
    fn default() -> Self {
        Self {
            scatter: [0.004, 0.018, 0.028],
            absorption: [0.48, 0.095, 0.045],
            foam_depth: 0.3,
            foam_strength: 0.8,
            waves: None,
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
    /// Per-body rendering settings. Missing entries use the default.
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
    /// A simulation rectangle for a terrain lake or the sea. When the
    /// terrain supplies its own water geometry, it draws that surface.
    TerrainRect {
        /// The corner with the lowest x and z.
        min: DVec2,
        /// The corner with the highest x and z.
        max: DVec2,
    },
}

impl Area {
    /// Whether the (x, z) point `p` lies in the area.
    pub fn contains(&self, p: DVec2) -> bool {
        match self {
            Area::Rect { min, max } | Area::TerrainRect { min, max } => {
                p.x >= min.x && p.x <= max.x && p.y >= min.y && p.y <= max.y
            }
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

mod river;
pub use river::{River, RiverPoint, RiverSection, RiverVertex};

/// One body of water.
#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub enum WaterBody {
    /// Still water with a flat surface.
    Pool(Pool),
    /// A river course with a downhill surface and a current.
    River(River),
}

impl WaterBody {
    /// Visual surface height at `p`, in metres, at a fractional 60 Hz tick.
    /// `eye` is the xz point used for the rendering distance fade.
    pub fn visual_height(&self, p: DVec2, eye: DVec2, tick: f64, waves: WaterWaves) -> Option<f64> {
        let (height, uv, flow) = match self {
            Self::Pool(pool) => {
                if !pool.area.contains(p) {
                    return None;
                }
                (pool.surface, p, 0.0)
            }
            Self::River(river) => {
                let (height, _, uv) = river.surface_at(p)?;
                (height, uv, river.speed)
            }
        };
        Some(height + waves.displacement(uv, tick, (p - eye).length(), flow))
    }

    /// The surface height and current over the (x, z) point `p`, if this
    /// body covers it.
    pub fn over(&self, p: DVec2) -> Option<(f64, DVec3)> {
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
        w.add(WaterBody::River(River::straight(
            DVec3::new(0.0, 1.0, 0.0),
            DVec3::new(20.0, 0.0, 0.0),
            2.0,
            1.5,
        )));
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
        let diagonal = WaterBody::River(River::straight(
            DVec3::ZERO,
            DVec3::new(-3.0, 0.0, 4.0),
            1.0,
            2.0,
        ));
        let w = Water {
            bodies: vec![diagonal],
        };
        let c = w.current_at(DVec3::new(-1.5, -0.5, 2.0));
        assert!((c - DVec3::new(-1.2, 0.0, 1.6)).length() < 1e-12, "{c}");
    }

    #[test]
    fn where_bodies_overlap_the_highest_surface_wins_then_the_first() {
        let river = |surface: f64| {
            WaterBody::River(River::straight(
                DVec3::new(-20.0, surface, 0.0),
                DVec3::new(20.0, surface, 0.0),
                1.0,
                1.0,
            ))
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
                WaterBody::River(River::straight(
                    DVec3::new(1.0, 2.0, 3.0),
                    DVec3::new(4.0, 1.0, 6.0),
                    2.5,
                    0.75,
                )),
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

    #[test]
    fn wide_bends_keep_both_banks_wet_and_the_course_downhill() {
        for degrees in [30.0_f64, 60.0, 90.0, 135.0] {
            let angle = degrees.to_radians();
            let turn = DVec3::new(120.0 * libm::cos(angle), 4.0, 120.0 * libm::sin(angle));
            let points = [
                (DVec3::new(-120.0, 3.0, 0.0), 7.5),
                (DVec3::new(0.0, 2.0, 0.0), 9.0),
                (turn, 11.0),
                (
                    turn + DVec3::new(120.0 * libm::cos(angle), -3.0, 120.0 * libm::sin(angle)),
                    12.0,
                ),
            ];
            let river = River::new(
                points
                    .map(|(position, half_width)| RiverPoint {
                        position,
                        half_width,
                    })
                    .into(),
                1.2,
            );
            let water = Water {
                bodies: vec![WaterBody::River(river.clone())],
            };
            let mut previous = f64::INFINITY;
            assert!(river.sections().len() > 32);
            for section in river.sections() {
                let s = section.center;
                assert!(s.y <= previous + 1e-12, "uphill at {degrees} degrees");
                previous = s.y;
                let across = section.tangent.perp();
                for side in [-1.0, -0.5, 0.0, 0.5, 1.0] {
                    let offset = across * section.half_width * side;
                    let probe = s + DVec3::new(offset.x, -1.0, offset.y);
                    let hit = water
                        .at(probe)
                        .unwrap_or_else(|| panic!("dry at {degrees} degrees, {probe}"));
                    assert!((hit.surface - s.y).abs() < 1e-9);
                    let expected = DVec3::new(section.tangent.x, 0.0, section.tangent.y) * 1.2;
                    assert!(hit.current.distance(expected) < 1e-9);
                }
            }
        }
    }

    #[test]
    fn reads_legacy_straight_rivers() {
        let old = "(from:(0.,2.,0.),to:(10.,1.,0.),half_width:1.25,speed:0.5)";
        let river: River = ron::from_str(old).expect("legacy river");
        assert_eq!(
            river,
            River::straight(DVec3::Y * 2.0, DVec3::new(10.0, 1.0, 0.0), 1.25, 0.5)
        );
    }
}
