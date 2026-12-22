use std::sync::Arc;

use glam::{DVec2, DVec3};
use serde::{Deserialize, Deserializer, Serialize, Serializer};

/// A control point on a river, in downstream order.
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct RiverPoint {
    /// World position at the surface.
    pub position: DVec3,
    /// Distance from the centreline to either bank, in metres.
    pub half_width: f64,
}

/// A cross section of the shared river surface.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverSection {
    /// Nominal centre of the section before the bank joins are trimmed.
    pub center: DVec3,
    /// Downstream horizontal unit tangent, in xz.
    pub tangent: DVec2,
    /// Vertical fall per metre of horizontal arc length.
    pub grade: f64,
    /// Distance from the centreline to either bank, in metres.
    pub half_width: f64,
    /// Horizontal arc length from the start, in metres.
    pub distance: f64,
}

/// A vertex of the river ribbon, shared by queries and rendering.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct RiverVertex {
    /// World position on the surface.
    pub position: DVec3,
    /// Metres downstream and signed metres across the centreline.
    pub uv: DVec2,
    /// Downstream horizontal unit tangent, in xz.
    pub tangent: DVec2,
    /// Smoothed world normal across adjacent cross sections.
    pub normal: DVec3,
}

#[derive(Clone, Debug, PartialEq)]
struct Course {
    points: Vec<RiverPoint>,
    sections: Vec<RiverSection>,
    strips: Vec<Strip>,
    min: DVec2,
    max: DVec2,
}

#[derive(Clone, Debug, PartialEq)]
struct Strip {
    corners: [RiverVertex; 4],
    min: DVec2,
    max: DVec2,
}

impl Strip {
    fn triangles(&self) -> [[RiverVertex; 3]; 2] {
        let [a, b, c, d] = self.corners;
        [[a, c, b], [a, d, c]]
    }
}

/// A continuous downhill river ribbon with horizontal current.
#[derive(Clone, Debug, PartialEq)]
pub struct River {
    course: Arc<Course>,
    /// Horizontal current speed in m/s, directed downstream.
    pub speed: f64,
}

impl River {
    /// Builds a river from upstream to downstream. Quadratic joins are tangent
    /// to the incoming and outgoing legs. Tight turns join self-crossing inside
    /// bank edges. Uphill control heights are clamped to the preceding height.
    /// Fewer than two points, coincident consecutive
    /// xz positions, or invalid coordinates or widths yield an empty surface.
    pub fn new(points: Vec<RiverPoint>, speed: f64) -> Self {
        let sections = sections(&points);
        let mut min = DVec2::splat(f64::INFINITY);
        let mut max = DVec2::splat(f64::NEG_INFINITY);
        let mut banks: [Vec<_>; 2] = [-1.0, 1.0].map(|sign| {
            sections
                .iter()
                .map(|s| {
                    let across = s.tangent.perp() * (s.half_width * sign);
                    RiverVertex {
                        position: s.center + DVec3::new(across.x, 0.0, across.y),
                        uv: DVec2::new(s.distance, s.half_width * sign),
                        tangent: s.tangent,
                        normal: DVec3::new(s.tangent.x * s.grade, 1.0, s.tangent.y * s.grade)
                            .normalize(),
                    }
                })
                .collect()
        });
        let [right, left] = &mut banks;
        trim_bank_loops(&sections, right, left, true);
        trim_bank_loops(&sections, left, right, false);
        let strips = (0..sections.len().saturating_sub(1))
            .map(|i| {
                let corners = [banks[0][i], banks[0][i + 1], banks[1][i + 1], banks[1][i]];
                let strip_min = corners
                    .iter()
                    .fold(DVec2::splat(f64::INFINITY), |v, p| v.min(xz(p.position)));
                let strip_max = corners
                    .iter()
                    .fold(DVec2::splat(f64::NEG_INFINITY), |v, p| {
                        v.max(xz(p.position))
                    });
                min = min.min(strip_min);
                max = max.max(strip_max);
                Strip {
                    corners,
                    min: strip_min,
                    max: strip_max,
                }
            })
            .collect();
        Self {
            course: Arc::new(Course {
                points,
                sections,
                strips,
                min,
                max,
            }),
            speed,
        }
    }

    /// Builds a straight river of constant width, flowing from `from` to `to`.
    pub fn straight(from: DVec3, to: DVec3, half_width: f64, speed: f64) -> Self {
        Self::new(
            [from, to]
                .map(|position| RiverPoint {
                    position,
                    half_width,
                })
                .into(),
            speed,
        )
    }

    /// The authored centreline points, before curve sampling or height clamping.
    pub fn points(&self) -> &[RiverPoint] {
        &self.course.points
    }

    /// Whether two references share the same underlying ribbon.
    pub fn shares_course(&self, other: &Self) -> bool {
        Arc::ptr_eq(&self.course, &other.course)
    }

    /// Cross sections ordered downstream.
    pub fn sections(&self) -> &[RiverSection] {
        &self.course.sections
    }

    /// Triangles covering the river's surface, ordered by downstream strip.
    pub fn triangles(&self) -> impl Iterator<Item = [RiverVertex; 3]> + '_ {
        self.course.strips.iter().flat_map(Strip::triangles)
    }

    /// Whether any strip's bounds touch the given xz rectangle.
    pub fn touches(&self, min: DVec2, max: DVec2) -> bool {
        self.course.min.cmple(max).all()
            && self.course.max.cmpge(min).all()
            && self
                .course
                .strips
                .iter()
                .any(|s| s.min.cmple(max).all() && s.max.cmpge(min).all())
    }

    /// Surface height and horizontal current at an xz position in the ribbon.
    pub fn over(&self, p: DVec2) -> Option<(f64, DVec3)> {
        self.surface_at(p)
            .map(|(height, current, _)| (height, current))
    }

    pub(super) fn surface_at(&self, p: DVec2) -> Option<(f64, DVec3, DVec2)> {
        const EDGE: f64 = 1e-10;
        let mut best: Option<(f64, DVec3, DVec2)> = None;
        if !self.course.min.cmple(p + EDGE).all() || !self.course.max.cmpge(p - EDGE).all() {
            return None;
        }
        for s in &self.course.strips {
            if !s.min.cmple(p + EDGE).all() || !s.max.cmpge(p - EDGE).all() {
                continue;
            }
            for [a, b, c] in s.triangles() {
                let ab = xz(b.position - a.position);
                let ac = xz(c.position - a.position);
                let ap = p - xz(a.position);
                let det = ab.perp_dot(ac);
                if det == 0.0 {
                    continue;
                }
                let u = ap.perp_dot(ac) / det;
                let v = ab.perp_dot(ap) / det;
                if u < -EDGE || v < -EDGE || u + v > 1.0 + EDGE {
                    continue;
                }
                let height = a.position.y
                    + u * (b.position.y - a.position.y)
                    + v * (c.position.y - a.position.y);
                if best.is_none_or(|(h, _, _)| height > h) {
                    let dir =
                        (a.tangent + u * (b.tangent - a.tangent) + v * (c.tangent - a.tangent))
                            .normalize_or_zero();
                    let uv = a.uv + u * (b.uv - a.uv) + v * (c.uv - a.uv);
                    best = Some((height, DVec3::new(dir.x, 0.0, dir.y) * self.speed, uv));
                }
            }
        }
        best
    }
}

// On a turn tighter than the half width, the inside offset can double
// back over itself. Join the entering and leaving bank at their intersection
// and fan the intervening cross sections to that one shared vertex.
fn trim_bank_loops(
    sections: &[RiverSection],
    bank: &mut [RiverVertex],
    opposite: &mut [RiverVertex],
    right: bool,
) {
    let mut search_start = 0;
    for fold in 1..bank.len().saturating_sub(2) {
        if fold <= search_start {
            continue;
        }
        let tangent = sections[fold].tangent + sections[fold + 1].tangent;
        if xz(bank[fold + 1].position - bank[fold].position).dot(tangent) >= 0.0 {
            continue;
        }
        let distance = sections[fold].distance;
        // Search along the local turn, where the bank offset can reverse.
        let reach = 4.0 * sections[fold].half_width;
        let mut join = None;
        for entry in (search_start..fold).rev() {
            if distance - sections[entry + 1].distance > reach {
                break;
            }
            let a = xz(bank[entry].position);
            let ab = xz(bank[entry + 1].position) - a;
            for exit in fold + 1..bank.len() - 1 {
                if sections[exit].distance - distance > reach
                    || join.is_some_and(|(i, j, _)| exit - entry >= j - i)
                {
                    break;
                }
                let c = xz(bank[exit].position);
                let cd = xz(bank[exit + 1].position) - c;
                let det = ab.perp_dot(cd);
                if det.abs() < 1e-12 {
                    continue;
                }
                let t = (c - a).perp_dot(cd) / det;
                let u = (c - a).perp_dot(ab) / det;
                if (0.0..=1.0).contains(&t) && (0.0..=1.0).contains(&u) {
                    let before = interpolate_vertex(bank[entry], bank[entry + 1], t);
                    let after = interpolate_vertex(bank[exit], bank[exit + 1], u);
                    join = Some((entry, exit, (before, after)));
                    break;
                }
            }
        }
        if let Some((entry, exit, (before, after))) = join {
            let mut vertex = interpolate_vertex(before, after, 0.5);
            let (first, last) = if right {
                (entry + 1, exit + 1)
            } else {
                (entry, exit)
            };
            let edges = std::iter::once([bank[entry], opposite[first]])
                .chain(opposite[first..=last].windows(2).map(|v| [v[0], v[1]]))
                .chain(std::iter::once([opposite[last], bank[exit + 1]]));
            // Minimize squared slopes across the fan edges. Giving each
            // triangle equal weight keeps a thin triangle from pitching
            // almost edge-on. Bound the fit by the two crossing heights.
            let mut total = 0.0;
            let mut weight = 0.0;
            for [a, b] in edges {
                let axis = xz(b.position - a.position);
                let offset = xz(vertex.position - a.position);
                let area = offset.perp_dot(axis).abs();
                if area > 1e-12 {
                    let length_sq = axis.length_squared();
                    let w = length_sq / (area * area);
                    let t = offset.dot(axis) / length_sq;
                    total += w * (a.position.y + t * (b.position.y - a.position.y));
                    weight += w;
                }
            }
            if weight > 0.0 {
                vertex.position.y = (total / weight)
                    .max(after.position.y)
                    .min(before.position.y);
            }
            bank[entry + 1..=exit].fill(vertex);
            // Shading crosses narrow triangles with the join's common normal.
            // The adjacent strips interpolate back to their course normals.
            for v in bank[entry..=exit + 1]
                .iter_mut()
                .chain(&mut opposite[entry..=exit + 1])
            {
                v.normal = vertex.normal;
            }
            search_start = exit;
        }
    }
}

fn interpolate_vertex(a: RiverVertex, b: RiverVertex, t: f64) -> RiverVertex {
    RiverVertex {
        position: a.position.lerp(b.position, t),
        uv: a.uv.lerp(b.uv, t),
        tangent: a.tangent.lerp(b.tangent, t),
        normal: a.normal.lerp(b.normal, t),
    }
}

fn xz(p: DVec3) -> DVec2 {
    DVec2::new(p.x, p.z)
}

fn sections(points: &[RiverPoint]) -> Vec<RiverSection> {
    if points.len() < 2
        || points
            .iter()
            .any(|p| !p.position.is_finite() || !p.half_width.is_finite() || p.half_width <= 0.0)
        || points
            .windows(2)
            .any(|p| xz(p[0].position) == xz(p[1].position))
    {
        return Vec::new();
    }
    let mut height = points[0].position.y;
    let stations: Vec<_> = points
        .iter()
        .map(|p| {
            height = height.min(p.position.y);
            RiverPoint {
                position: DVec3::new(p.position.x, height, p.position.z),
                half_width: p.half_width,
            }
        })
        .collect();
    let middle = |a: RiverPoint, b: RiverPoint| RiverPoint {
        position: a.position.midpoint(b.position),
        half_width: f64::midpoint(a.half_width, b.half_width),
    };
    let mut out = Vec::<RiverSection>::new();
    let mut span = |a: RiverPoint, control: Option<DVec2>, b: RiverPoint| {
        let x0 = xz(a.position);
        let x1 = xz(b.position);
        let n = if let Some(c) = control {
            let alignment = (c - x0).normalize().dot((x1 - c).normalize());
            if alignment >= 0.9 && a.half_width == b.half_width {
                4
            } else if alignment >= 0.5 {
                8
            } else if alignment >= 0.0 {
                16
            } else {
                32
            }
        } else if a.half_width != b.half_width {
            16
        } else {
            1
        };
        let start = out.len().saturating_sub(1);
        let s0 = out.last().map_or(0.0, |s| s.distance);
        for k in u32::from(!out.is_empty())..=n {
            let t = f64::from(k) / f64::from(n);
            let (p, tangent) = if let Some(c) = control {
                let left = x0.lerp(c, t);
                let right = c.lerp(x1, t);
                (left.lerp(right, t), (right - left).normalize_or_zero())
            } else {
                (x0.lerp(x1, t), (x1 - x0).normalize())
            };
            let distance = out
                .last()
                .map_or(0.0, |s| s.distance + p.distance(xz(s.center)));
            out.push(RiverSection {
                center: DVec3::new(p.x, 0.0, p.y),
                tangent,
                grade: 0.0,
                half_width: 0.0,
                distance,
            });
        }
        let length = out.last().map_or(0.0, |s| s.distance - s0);
        for s in &mut out[start..] {
            let t = (s.distance - s0) / length;
            s.center.y = a.position.y + t * (b.position.y - a.position.y);
            let smooth = t * t * (3.0 - 2.0 * t);
            s.half_width = a.half_width + smooth * (b.half_width - a.half_width);
        }
    };
    let last = stations.len() - 1;
    if last == 1 {
        span(stations[0], None, stations[1]);
    } else {
        let mut a = middle(stations[0], stations[1]);
        span(stations[0], None, a);
        for p in stations.windows(3) {
            let b = middle(p[1], p[2]);
            span(a, Some(xz(p[1].position)), b);
            a = b;
        }
        span(a, None, stations[last]);
    }
    for i in 0..out.len() {
        let a = out[i.saturating_sub(1)];
        let b = out[(i + 1).min(out.len() - 1)];
        out[i].grade = (a.center.y - b.center.y) / (b.distance - a.distance);
    }
    out
}

impl Serialize for River {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(Serialize)]
        struct River<'a> {
            points: &'a [RiverPoint],
            speed: f64,
        }
        River {
            points: self.points(),
            speed: self.speed,
        }
        .serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for River {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        struct River {
            #[serde(default, deserialize_with = "present")]
            points: Option<Vec<RiverPoint>>,
            #[serde(default, deserialize_with = "present")]
            from: Option<DVec3>,
            #[serde(default, deserialize_with = "present")]
            to: Option<DVec3>,
            #[serde(default, deserialize_with = "present")]
            half_width: Option<f64>,
            speed: f64,
        }
        fn present<'de, T: Deserialize<'de>, D: Deserializer<'de>>(
            d: D,
        ) -> Result<Option<T>, D::Error> {
            T::deserialize(d).map(Some)
        }
        // Old saves give the endpoints and a constant width.
        let r = River::deserialize(deserializer)?;
        if let Some(points) = r.points {
            Ok(Self::new(points, r.speed))
        } else if let (Some(from), Some(to), Some(half_width)) = (r.from, r.to, r.half_width) {
            Ok(Self::straight(from, to, half_width, r.speed))
        } else {
            Err(serde::de::Error::missing_field("points"))
        }
    }
}
