//! Closed-form integration of a horizontal fluid slab through any part
//! of an oriented cylinder. The cross-section is split into strips for
//! locally varying bed and free-surface elevations.

#[derive(Clone, Copy, Debug, Default)]
struct Moments {
    area: f64,
    x: f64,
    y: f64,
    xy: f64,
    yy: f64,
}

/// Where a strip ends. Both neighbouring strips use the same
/// antiderivatives along the entire length of the cylinder.
pub(crate) struct Edge {
    x: f64,
    integral: [f64; 3],
}

impl Edge {
    pub fn new(r: f64, x: f64) -> Self {
        let rr = r * r;
        let w = (rr - x * x).max(0.).sqrt();
        let phi = (x / r).clamp(-1., 1.).asin();
        let integral = [
            0.5 * (x * w + rr * phi),
            -w * w * w / 3.,
            (x * w * (5. * rr - 2. * x * x) + 3. * rr * rr * phi) / 24.,
        ];
        Self { x, integral }
    }
}

/// Disk strip a < x < b below ordinate h. Integrate first in y, then x.
fn below(r: f64, [left, right]: [&Edge; 2], h: f64) -> Moments {
    if h <= -r {
        return Moments::default();
    }
    let (a, b) = (left.x, right.x);
    let rr = r * r;
    let mut m = Moments::default();
    if h >= 0. {
        let (l, u) = (&left.integral, &right.integral);
        m.area = 2. * (u[0] - l[0]);
        m.x = 2. * (u[1] - l[1]);
        m.yy = 2. * (u[2] - l[2]);
    }
    let cut = (rr - h * h).max(0.).sqrt();
    let lo = a.max(-cut);
    let hi = b.min(cut);
    if hi <= lo {
        return m;
    }
    let clipped = |bound: &Edge, x| {
        if bound.x == x {
            bound.integral
        } else {
            Edge::new(r, x).integral
        }
    };
    let l = clipped(left, lo);
    let u = clipped(right, hi);
    let dx = hi - lo;
    let sign = if h >= 0. { -1. } else { 1. };
    let dh = h.abs() * dx;
    m.area += sign * (u[0] - l[0] - dh);
    m.x += sign * (u[1] - l[1] - dh * (hi + lo) * 0.5);
    m.y = 0.5 * dx * (h * h - rr + (hi * hi + hi * lo + lo * lo) / 3.);
    m.xy = 0.25 * dx * (hi + lo) * (h * h - rr + (hi * hi + lo * lo) * 0.5);
    m.yy += sign * (u[2] - l[2] - dh * h * h / 3.);
    m
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Shape {
    pub r: f64,
    pub width: f64,
    /// Vertical component of axis and length of horizontal projection.
    pub up: f64,
    pub flat: f64,
}

impl Shape {
    /// Volume and first moments (axial, tangent, radial ordinate) below
    /// world height h relative to the hub, in one finite cylinder patch.
    fn lower(self, ax: [f64; 2], x: [&Edge; 2], y: [f64; 2], h: f64) -> [f64; 4] {
        let sign = if self.up < 0. { -1. } else { 1. };
        let (lo, hi) = if sign < 0. {
            (-ax[1], -ax[0])
        } else {
            (ax[0], ax[1])
        };
        let u = self.up.abs();
        let s = self.flat;
        if h <= lo * u + y[0] * s {
            return [0.; 4];
        }
        let base = below(self.r, x, y[0]);
        let section = |h: f64| {
            let m = below(self.r, x, h.clamp(y[0], y[1]));
            Moments {
                area: m.area - base.area,
                x: m.x - base.x,
                y: m.y - base.y,
                xy: m.xy - base.xy,
                yy: m.yy - base.yy,
            }
        };
        let full = |m: Moments, l: f64, t: f64| {
            let d = t - l;
            [
                d * m.area,
                sign * 0.5 * (l + t) * d * m.area,
                d * m.x,
                d * m.y,
            ]
        };
        if h >= hi * u + y[1] * s {
            return full(section(self.r), lo, hi);
        }
        if s < 1e-9 {
            return full(section(self.r), lo, (h / u).clamp(lo, hi));
        }
        // Limiting form avoids subtracting neighbouring moments and dividing
        // their roundoff by up² when almost horizontal.
        if u < 1e-4 {
            return full(section((h - u * (lo + hi) * 0.5) / s), lo, hi);
        }
        // An ordinate below t sees the full axial interval. Between t
        // and r' the length is linear, so second moments suffice.
        let top = section((h - lo * u) / s);
        let bottom = section((h - hi * u) / s);
        let mut m = full(bottom, lo, hi);
        let f = h / u - lo;
        let k = s / u;
        let da = top.area - bottom.area;
        let dy = top.y - bottom.y;
        let dyy = top.yy - bottom.yy;
        let part = f * da - k * dy;
        m[0] += part;
        m[1] += sign * (lo * part + 0.5 * (f * f * da - 2. * f * k * dy + k * k * dyy));
        m[2] += f * (top.x - bottom.x) - k * (top.xy - bottom.xy);
        m[3] += f * dy - k * dyy;
        m
    }
    pub fn clip(self, ax: [f64; 2], x: [&Edge; 2], bed: f64, head: f64) -> [f64; 4] {
        self.band(ax, x, [-self.r, self.r], bed, head)
    }
    pub fn band(self, ax: [f64; 2], x: [&Edge; 2], y: [f64; 2], bed: f64, head: f64) -> [f64; 4] {
        let a = self.lower(ax, x, y, bed);
        let b = self.lower(ax, x, y, head);
        std::array::from_fn(|i| b[i] - a[i])
    }
    pub fn half_height(self) -> f64 {
        self.flat * self.r + self.up.abs() * self.width * 0.5
    }
    /// Project onto the plane perpendicular to the horizontal tangent.
    /// The vertical coordinate is the sum of two uniform coordinates.
    pub fn projected(self, bed: f64, head: f64) -> f64 {
        let a = self.width * self.up.abs();
        let b = 2. * self.r * self.flat;
        let cdf = |h: f64| {
            let y = (h + 0.5 * (a + b)).clamp(0., a + b);
            if a.min(b) < 1e-7 {
                return y / (a + b);
            }
            if y <= a.min(b) {
                0.5 * y * y / (a * b)
            } else if y >= a.max(b) {
                1. - 0.5 * (a + b - y).powi(2) / (a * b)
            } else {
                (y - 0.5 * a.min(b)) / a.max(b)
            }
        };
        2. * self.r * self.width * (cdf(head) - cdf(bed)).max(0.)
    }
    /// Area and first moments of the actual wetted end plate. Unlike
    /// projected area this surface lies at one fixed axial coordinate.
    pub fn cap(self, axial: f64, x: [&Edge; 2], y: [f64; 2], bed: f64, head: f64) -> [f64; 3] {
        let section = |h: f64| {
            let z = ((h - self.up * axial) / self.flat.max(1e-12)).clamp(y[0], y[1]);
            below(self.r, x, z)
        };
        let lo = section(bed);
        let hi = section(head);
        [(hi.area - lo.area).max(0.), hi.x - lo.x, hi.y - lo.y]
    }
}
