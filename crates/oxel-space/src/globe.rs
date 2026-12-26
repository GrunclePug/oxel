//! Places on a round planet. A globe is cut into charts, and each chart has the
//! endless square lattice of a [`Domain`](oxel_ground::Domain) around its centre.
//! The map keeps angles, so a square cell stays square everywhere, and a cell
//! counted in integers is as exact on the far side as below the feet.
use glam::{DMat3, DQuat, DVec2, DVec3, EulerRot};
use oxel_systems::{CELL, Location};
use std::f64::consts::{FRAC_PI_4, PI};

/// Room for the charts of one planet in the number of a chart. The first
/// 24,576 are its cube, the rest its sites.
const ROOM: u32 = 1 << 15;
/// Charts along one edge of a cube face, 156 km wide on the Earth.
const SIDE: u32 = 64;
/// rad from the point across the globe within which a chart tells no places apart.
const NEAREST: f64 = 1e-9;

/// An ellipsoid. Its axes are planet-fixed: Z is the north pole, X the prime
/// meridian.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Shape {
    /// At the equator, m.
    pub radius: f64,
    /// How much shorter the pole is, as a share of that.
    pub flat: f64,
}

impl Shape {
    fn e2(&self) -> f64 {
        self.flat * (2. - self.flat)
    }
    /// Radius of curvature across the meridian where `up` is the normal.
    fn across(&self, up: DVec3) -> f64 {
        self.radius / (1. - self.e2() * up.z * up.z).sqrt()
    }
    /// The point `height` metres above the ellipsoid where `up` is the normal.
    pub fn point(&self, up: DVec3, height: f64) -> DVec3 {
        let n = self.across(up);
        DVec3::new(up.x, up.y, up.z * (1. - self.e2())) * n + up * height
    }
    /// Normal and height of a point, after Bowring.
    pub fn normal(&self, p: DVec3) -> (DVec3, f64) {
        if self.flat == 0. {
            return (p.normalize_or(DVec3::X), p.length() - self.radius);
        }
        let across = p.truncate().length();
        let (b, e2) = (self.radius * (1. - self.flat), self.e2());
        let mut beta = DVec2::new(across * (1. - self.flat), p.z).normalize();
        let mut lat = beta;
        for _ in 0..4 {
            lat = DVec2::new(
                across - e2 * self.radius * beta.x.powi(3),
                p.z + e2 / (1. - e2) * b * beta.y.powi(3),
            )
            .normalize();
            beta = DVec2::new(lat.x, lat.y * (1. - self.flat)).normalize();
        }
        let level = self.radius * (1. - e2 * lat.y * lat.y).sqrt();
        let side = if across > 0. {
            p.truncate() / across
        } else {
            DVec2::X
        };
        let height = across * lat.x + p.z * lat.y - level;
        (side.extend(0.) * lat.x + DVec3::Z * lat.y, height)
    }
    fn sigma(&self, sin: f64) -> f64 {
        let e = self.e2().sqrt();
        (e * (e * sin).atanh()).sinh()
    }
    /// The normal, moved in its meridian plane so that the map to the unit
    /// sphere keeps all angles, and the metres per unit of that map.
    fn conformal(&self, up: DVec3) -> (DVec3, f64) {
        let s = self.sigma(up.z);
        let v = DVec3::new(up.x, up.y, up.z * (1. + s * s).sqrt() - s);
        let l = v.length();
        (v / l, l * self.across(up))
    }
    fn unconformal(&self, u: DVec3) -> DVec3 {
        if self.flat == 0. {
            return u;
        }
        let across = u.truncate().length();
        let (mut sin, mut cos) = (u.z, across);
        for _ in 0..8 {
            let s = self.sigma(sin);
            let (a, b) = ((1. + s * s).sqrt() * across, u.z);
            let r = a.hypot(b);
            let y = s * across / r;
            let x = (1. - y * y).sqrt();
            (sin, cos) = ((b * x + a * y) / r, (a * x - b * y) / r);
        }
        let side = if across > 0. {
            u.truncate() / across
        } else {
            DVec2::X
        };
        (side * cos).extend(sin)
    }
}

/// The normal at a latitude and a longitude in degrees, north and east positive.
pub fn direction(latitude: f64, longitude: f64) -> DVec3 {
    let (a, b) = (latitude.to_radians(), longitude.to_radians());
    DVec3::new(a.cos() * b.cos(), a.cos() * b.sin(), a.sin())
}
/// Latitude and longitude in degrees of a normal.
pub fn degrees(up: DVec3) -> [f64; 2] {
    [
        up.z.clamp(-1., 1.).asin().to_degrees(),
        up.y.atan2(up.x).to_degrees(),
    ]
}
/// The shortest turn from one direction to another. The one in `glam` gives
/// none at all below 2e-8 rad, and then two charts disagree. Between opposite
/// directions every way around is as short, and it takes one of them.
pub(crate) fn arc(from: DVec3, to: DVec3) -> DQuat {
    let along = 1. + from.dot(to);
    if along < 1e-12 {
        return DQuat::from_axis_angle(from.any_orthonormal_vector(), PI);
    }
    DQuat::from_vec4(from.cross(to).extend(along)).normalize()
}
/// The turn whose columns are three axes of a right-handed frame.
pub(crate) fn frame(x: DVec3, y: DVec3, z: DVec3) -> DQuat {
    DQuat::from_mat3(&DMat3::from_cols(x, y, z)).normalize()
}
/// North and the axes there: x east, y up, z south. The lattice of a chart
/// follows its cube face and not this, because the compass spins at a pole.
pub fn compass(up: DVec3) -> DQuat {
    let east = if up.z.abs() < 1. - 1e-15 {
        DVec3::Z.cross(up).normalize()
    } else {
        DVec3::Y
    };
    frame(east, up, east.cross(up))
}

/// The six faces of a cube around the unit sphere, with `x` and `y` from -1 to 1.
pub(crate) fn cube(face: u32, x: f64, y: f64) -> DVec3 {
    match face {
        0 => DVec3::new(1., x, y),
        1 => DVec3::new(-1., -x, y),
        2 => DVec3::new(-x, 1., y),
        3 => DVec3::new(x, -1., y),
        4 => DVec3::new(x, y, 1.),
        _ => DVec3::new(x, y, -1.),
    }
    .normalize()
}
/// The face that a direction meets and where, both from -1 to 1 in equal angles.
pub(crate) fn uncube(u: DVec3) -> (u32, f64, f64) {
    let a = u.abs();
    let (face, x, y) = if a.x >= a.y && a.x >= a.z {
        (if u.x > 0. { 0 } else { 1 }, u.y / u.x, u.z / a.x)
    } else if a.y >= a.z {
        (if u.y > 0. { 2 } else { 3 }, -u.x / u.y, u.z / a.y)
    } else {
        (if u.z > 0. { 4 } else { 5 }, u.x / a.z, u.y / a.z)
    };
    (face, x.atan() / FRAC_PI_4, y.atan() / FRAC_PI_4)
}

/// One flat lattice on the globe.
#[derive(Clone, Copy, Debug)]
pub struct Chart {
    pub id: u32,
    shape: Shape,
    /// Centre on the conformal sphere, and the axes of the lattice there.
    up: DVec3,
    x: DVec3,
    z: DVec3,
    /// Radius of the conformal sphere that makes the centre true to scale, m.
    size: f64,
}

impl Chart {
    fn new(id: u32, shape: Shape, up: DVec3, x: DVec3) -> Self {
        let (_, size) = shape.conformal(shape.unconformal(up));
        Self {
            id,
            shape,
            up,
            x,
            z: x.cross(up),
            size,
        }
    }
    /// Metres on the lattice. Stereographic, so squares stay squares. The point right
    /// across the globe is infinitely far away on it, so what lies within a centimetre of
    /// that counts as a centimetre from it.
    fn flat(&self, u: DVec3) -> DVec2 {
        let (side, along) = (DVec2::new(u.dot(self.x), u.dot(self.z)), u.dot(self.up));
        if along > 0. {
            return side * (2. * self.size / (1. + along));
        }
        // The same without a difference of nearly equal numbers.
        let far = side.length().max(NEAREST);
        side.normalize_or(DVec2::X) * (2. * self.size * (1. - along) / far)
    }
    fn round(&self, p: DVec2) -> DVec3 {
        let (w, q) = (
            p / self.size,
            p.length_squared() / (4. * self.size * self.size),
        );
        ((1. - q) * self.up + w.x * self.x + w.y * self.z) / (1. + q)
    }
    fn conformal_at(&self, at: Location) -> DVec3 {
        let p = |k: usize, l: usize| at.cell[k] as f64 * CELL + at.local[l];
        self.round(DVec2::new(p(0, 0), p(1, 2)))
    }
    fn address(&self, u: DVec3, height: f64) -> Location {
        let p = self.flat(u);
        let c = (p / CELL).floor();
        let l = (p - c * CELL).clamp(DVec2::ZERO, DVec2::splat(CELL.next_down()));
        Location {
            chart: self.id,
            cell: [c.x as i128, c.y as i128],
            local: [l.x, height, l.y],
        }
    }
    /// Metres on the lattice where this is the normal.
    pub fn find(&self, up: DVec3) -> DVec2 {
        self.flat(self.shape.conformal(up).0)
    }
    /// The normal of the globe at a place of this chart.
    pub fn up(&self, at: Location) -> DVec3 {
        debug_assert_eq!(at.chart, self.id);
        self.shape.unconformal(self.conformal_at(at))
    }
    /// The normal in the middle of a cell.
    pub fn cell(&self, [i, j]: [i128; 2]) -> DVec3 {
        self.shape
            .unconformal(self.round((DVec2::new(i as f64, j as f64) + 0.5) * CELL))
    }
    pub fn point(&self, at: Location) -> DVec3 {
        self.shape.point(self.up(at), at.local[1])
    }
    /// A point on the lattice of this chart, whoever owns the ground there.
    pub fn place(&self, point: DVec3) -> Location {
        let (up, height) = self.shape.normal(point);
        self.address(self.shape.conformal(up).0, height)
    }
    /// Turns the axes of the lattice at a place, y up, into planet-fixed ones.
    pub fn axes(&self, at: Location) -> DQuat {
        self.turn(self.conformal_at(at))
    }
    fn turn(&self, u: DVec3) -> DQuat {
        let lean = arc(u, self.shape.unconformal(u));
        (lean * arc(self.up, u) * frame(self.x, self.up, self.z)).normalize()
    }
    /// Lattice metres per metre on the ground at sea level.
    pub fn scale(&self, at: Location) -> f64 {
        let u = self.conformal_at(at);
        let (_, metres) = self.shape.conformal(self.shape.unconformal(u));
        2. / (1. + u.dot(self.up)).max(NEAREST * NEAREST) * self.size / metres
    }
}

/// An authored map that lies on the planet as a chart of its own.
#[derive(Clone, Copy, Debug)]
struct Site {
    chart: Chart,
    /// Of the disc that it owns, m.
    radius: f64,
}

/// All charts of a planet.
#[derive(Clone, Debug)]
pub struct Globe {
    pub shape: Shape,
    /// Number of its first chart. Chart 0 lies on no planet.
    first: u32,
    side: u32,
    sites: Vec<Site>,
}

impl Globe {
    /// The planet number `index` of a sky.
    pub fn new(index: usize, shape: Shape) -> Self {
        assert!(index < 1 << 16, "a sky has room for 65,536 planets");
        // Small moons get fewer charts, none narrower than 1 km.
        let mut side = SIDE;
        while side > 1 && FRAC_PI_4 * 2. * shape.radius / f64::from(side) < 1000. {
            side /= 2;
        }
        Self {
            shape,
            first: 1 + index as u32 * ROOM,
            side,
            sites: vec![],
        }
    }
    /// Which planet of the sky a chart belongs to.
    pub fn index(chart: u32) -> Option<usize> {
        (chart > 0 && chart != oxel_systems::ANY).then(|| ((chart - 1) / ROOM) as usize)
    }
    /// How many charts cover the globe.
    pub fn charts(&self) -> u32 {
        6 * self.side * self.side
    }
    /// Lays an authored map on the globe. Its origin comes to the given normal,
    /// its x axis points `heading` radians from east towards the south, and it
    /// owns the ground within `radius` metres. Returns the number of its chart.
    pub fn lay(&mut self, up: DVec3, heading: f64, radius: f64) -> u32 {
        let k = self.charts() + self.sites.len() as u32;
        assert!(k < ROOM, "too many sites on one planet");
        let u = self.shape.conformal(up).0;
        let axes = compass(u) * DQuat::from_euler(EulerRot::YXZ, -heading, 0., 0.);
        let chart = Chart::new(self.first + k, self.shape, u, axes * DVec3::X);
        self.sites.push(Site { chart, radius });
        chart.id
    }
    pub fn chart(&self, id: u32) -> Chart {
        let k = id.wrapping_sub(self.first);
        if k >= self.charts() {
            let site = self.sites.get(k.wrapping_sub(self.charts()) as usize);
            return site
                .unwrap_or_else(|| panic!("chart {id} is not on this planet"))
                .chart;
        }
        let (i, j, face) = (
            k % self.side,
            k / self.side % self.side,
            k / self.side / self.side,
        );
        let t =
            |k: u32| (((f64::from(k) + 0.5) / f64::from(self.side) * 2. - 1.) * FRAC_PI_4).tan();
        let (up, middle) = (cube(face, t(i), t(j)), cube(face, 0., 0.));
        // The axes of the middle of the face, carried along the shortest way.
        let along = cube(face, 1e-3, 0.) - cube(face, -1e-3, 0.);
        Chart::new(id, self.shape, up, (arc(middle, up) * along).normalize())
    }
    fn owner(&self, u: DVec3) -> u32 {
        for s in &self.sites {
            if u.dot(s.chart.up) > 0. && s.chart.flat(u).length() < s.radius {
                return s.chart.id;
            }
        }
        let (face, x, y) = uncube(u);
        let k = |v: f64| (((v + 1.) * 0.5 * f64::from(self.side)) as u32).min(self.side - 1);
        self.first + (face * self.side + k(y)) * self.side + k(x)
    }
    /// The chart that owns the ground where `up` is the normal.
    pub fn owner_at(&self, up: DVec3) -> Chart {
        self.chart(self.owner(self.shape.conformal(up).0))
    }
    /// The place of a planet-fixed point, in the chart that owns the ground.
    pub fn place(&self, point: DVec3) -> Location {
        let (up, height) = self.shape.normal(point);
        let u = self.shape.conformal(up).0;
        self.chart(self.owner(u)).address(u, height)
    }
    pub fn point(&self, at: Location) -> DVec3 {
        self.chart(at.chart).point(at)
    }
    pub fn axes(&self, at: Location) -> DQuat {
        self.chart(at.chart).axes(at)
    }
    /// The same place, in the chart that owns the ground there.
    pub fn home(&self, at: Location) -> Location {
        let u = self.chart(at.chart).conformal_at(at);
        let owner = self.owner(u);
        if owner == at.chart {
            at
        } else {
            self.chart(owner).address(u, at.local[1])
        }
    }
    /// The same place on the lattice of another chart.
    pub fn seen_from(&self, at: Location, chart: &Chart) -> Location {
        if at.chart == chart.id {
            return at;
        }
        chart.address(self.chart(at.chart).conformal_at(at), at.local[1])
    }
    /// Metres from `b` to `a`, planet-fixed axes, whatever their charts are.
    pub fn offset(&self, a: Location, b: Location) -> DVec3 {
        self.point(a) - self.point(b)
    }
    /// A point on the edge of a chart of the cube, `s` from 0 to 1 along one of
    /// its four sides, at sea level.
    pub fn edge(&self, k: u32, side: usize, s: f64) -> DVec3 {
        let (i, j) = (k % self.side, k / self.side % self.side);
        let (a, b) = [(s, 0.), (s, 1.), (0., s), (1., s)][side];
        let t = |k: u32, f: f64| {
            (((f64::from(k) + f) / f64::from(self.side) * 2. - 1.) * FRAC_PI_4).tan()
        };
        let u = cube(k / self.side / self.side, t(i, a), t(j, b));
        self.shape.point(self.shape.unconformal(u), 0.)
    }
    pub fn first(&self) -> u32 {
        self.first
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_turn_to_the_opposite_direction_is_half_a_turn() {
        for from in [
            DVec3::X,
            DVec3::NEG_Y,
            DVec3::new(0.3, -0.5, 0.8).normalize(),
        ] {
            for off in [0., 1e-9, 1e-7, 1e-5, 0.1] {
                let to = DQuat::from_axis_angle(from.any_orthonormal_vector(), off) * -from;
                let turn = arc(from, to);
                assert!(turn.is_finite() && turn.is_normalized(), "{turn}");
                assert!((turn * from).distance(to) < 3e-6, "{off} rad off {from}");
            }
        }
    }
    /// Right across the globe from its middle a chart divided by zero.
    #[test]
    fn a_chart_reaches_around_the_whole_globe() {
        let shape = Shape {
            radius: 6378137.,
            flat: 1. / 298.257223563,
        };
        let globe = Globe::new(2, shape);
        for chart in [0, 777, 24_000].map(|k| globe.chart(globe.first() + k)) {
            for off in [0., 1e-12, 1e-9, 1e-7, 1e-4, 0.1, 1., 1.57, 1.58] {
                let turn = DQuat::from_axis_angle(chart.up.any_orthonormal_vector(), off);
                let up = shape.unconformal(turn * -chart.up);
                let (point, flat) = (shape.point(up, 30.), chart.find(up));
                let place = chart.place(point);
                assert!(flat.is_finite() && chart.scale(place).is_finite(), "{flat}");
                assert!(chart.axes(place).is_finite(), "{off} rad off");
                let miss = chart.point(place).distance(point);
                assert!(miss < 0.05, "{miss} m at {off} rad from the other side");
            }
        }
    }
    /// The short way for a ball gives what the long way gives for one that is flatter by
    /// less than a number can tell.
    #[test]
    fn a_ball_has_the_normals_of_an_ellipsoid() {
        let shape = |flat| Shape {
            radius: 1737.4e3,
            flat,
        };
        let (ball, nearly) = (shape(0.), shape(1e-18));
        for k in 0..200 {
            let k = f64::from(k);
            let up = direction((k * 7.3).sin() * 90., k * 37.);
            let p = up * (1737.4e3 + (k * 1.7).sin() * 9e3);
            let ((a, high), (b, tall)) = (ball.normal(p), nearly.normal(p));
            assert!(a.distance(b) < 1e-14 && (high - tall).abs() < 1e-8);
        }
        assert!(ball.normal(DVec3::ZERO).0.is_normalized());
    }
}
