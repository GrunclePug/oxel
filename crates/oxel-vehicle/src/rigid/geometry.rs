//! Support geometry in the same local metric frame as the active bed.
//! The tyre and its rim are separate convex profiles. Finite axial extents keep the
//! witness continuous through a tip-over.
use super::*;
use crate::build::Tyre;
use std::sync::{LazyLock, Mutex, OnceLock, PoisonError, Weak};

#[derive(Clone, Copy)]
pub(super) struct Hit {
    pub wheel: Option<usize>,
    pub bed: Surface,
    pub point: Vec3,
    pub n: Vec3,
    pub f: Vec3,
    pub gap: f64,
    pub rim_gap: f64,
    /// A solid receives the reaction instead of the terrain under it.
    pub solid: bool,
    pub body: Option<usize>,
    pub body_vel: Vec3,
    pub body_drift: Vec3,
    pub body_spin: Vec3,
    pub body_mob: [Vec3; 3],
    pub friction: Option<f64>,
}
impl Hit {
    pub(super) fn on_solid(at: Vec3, hit: SolidHit, gap: f64) -> Self {
        Self {
            wheel: None,
            bed: Surface::default(),
            point: add(at, hit.arm),
            n: hit.normal,
            f: flat_forward(hit.normal),
            gap,
            rim_gap: f64::INFINITY,
            solid: true,
            body: hit.body,
            body_vel: hit.velocity,
            body_drift: hit.drift,
            body_spin: hit.spin,
            body_mob: hit.mobility,
            friction: hit.friction,
        }
    }
}
pub(super) fn normal(s: Surface) -> Vec3 {
    unit_or(s.normal, Y)
}
pub(super) fn flat_forward(n: Vec3) -> Vec3 {
    let reference = if n[2].abs() < 0.8 { Z } else { X };
    unit_or(sub(reference, scale(n, dot(n, reference))), X)
}

/// Radial and axial semi-axes (m) of two concentric ellipsoids summed to
/// form a convex support profile, of the rubber or of the rim.
type Profile = [(f64, f64); 2];

/// Steps of the table for places outside of a tyre, and of the one for its inside.
const LINES: usize = 512;
const RAYS: usize = 128;

/// The shape of a tyre, with what makes it quick to find the nearest place on it and
/// with its clean treads. All wheels with such a tyre share one.
pub struct Mould {
    tyre: Tyre,
    rubber: Profile,
    metal: Profile,
    /// The normal's parameter and its slope, evenly by the share of the axial
    /// part of the direction in both.
    lines: Box<[[f64; 2]]>,
    rays: Box<[Section]>,
    /// By kind and side, once somebody asks for one.
    treads: [[OnceLock<Tread>; 2]; 5],
}
impl PartialEq for Mould {
    fn eq(&self, o: &Self) -> bool {
        self.tyre == o.tyre
    }
}
impl std::fmt::Debug for Mould {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Mould of {:?}", self.tyre)
    }
}
impl Mould {
    /// The one that all such tyres share. It goes when the last of them does.
    pub fn of(tyre: &Tyre) -> Arc<Self> {
        static SHELF: Mutex<Vec<Weak<Mould>>> = Mutex::new(Vec::new());
        let mut shelf = SHELF.lock().unwrap_or_else(PoisonError::into_inner);
        shelf.retain(|m| m.strong_count() > 0);
        let there = shelf.iter().filter_map(Weak::upgrade);
        if let Some(one) = there.into_iter().find(|m| m.tyre == *tyre) {
            return one;
        }
        let one = Arc::new(Self::new(*tyre));
        shelf.push(Arc::downgrade(&one));
        one
    }
    /// That of the pickup, which is always there.
    pub(super) fn stock() -> &'static Arc<Self> {
        static ONE: LazyLock<Arc<Mould>> = LazyLock::new(|| Mould::of(&pickup::TYRE));
        &ONE
    }
    fn new(tyre: Tyre) -> Self {
        let mut one = Self {
            tyre,
            rubber: tyre.rubber(),
            metal: tyre.metal(),
            lines: Box::default(),
            rays: Box::default(),
            treads: Default::default(),
        };
        let line = |i: usize| {
            let a = i as f64 / LINES as f64;
            let (mut lo, mut hi) = (0., 1.);
            for _ in 0..60 {
                let t = 0.5 * (lo + hi);
                if one.section(t).0.along([1. - a, a]) > 0. {
                    lo = t
                } else {
                    hi = t
                }
            }
            let t = if i == 0 { 0. } else { hi };
            let (Section { rubber: [x, y], .. }, [k, _]) = one.section(t);
            [
                t,
                (x + y) / (k * ((1. - t) * (1. - a) + t * a)) / LINES as f64,
            ]
        };
        let ray = |i: usize| {
            let a = i as f64;
            let b = (RAYS - i) as f64;
            one.section(a * a / (a * a + b * b)).0
        };
        let (lines, rays) = (
            (0..=LINES).map(line).collect(),
            (0..=RAYS).map(ray).collect(),
        );
        (one.lines, one.rays) = (lines, rays);
        one
    }
    pub fn tyre(&self) -> &Tyre {
        &self.tyre
    }
    /// Its tread as it comes from the maker. The wheels to the right have the mirror
    /// image.
    pub(super) fn clean(&self, kind: TyreKind, right: bool) -> &Tread {
        self.treads[kind as usize][usize::from(right)]
            .get_or_init(|| Tread::from_asset(kind, right, &self.tyre))
    }
    fn offset(&self, axle: Vec3, n: Vec3) -> Vec3 {
        shape(axle, n, self.rubber)
    }
}

fn shape(axle: Vec3, n: Vec3, profile: Profile) -> Vec3 {
    let a = dot(axle, n);
    let radial = sub(n, scale(axle, a));
    let r2 = dot(radial, radial);
    let surface = |(r, b): (f64, f64)| {
        let den = ((b * a).powi(2) + r * r * r2).sqrt();
        scale(add(scale(axle, b * b * a), scale(radial, r * r)), -1. / den)
    };
    add(surface(profile[0]), surface(profile[1]))
}

/// Where rubber touches a plane whose normal leans by `lean` (its part along
/// the axle) once it dips `depth` metres into it: the middle of that strip and
/// its width, along the axle in metres. On level ground a loaded tyre stands on
/// all of its width, on the side of a hard rut on its shoulder.
pub(super) fn strip(tyre: &Tyre, lean: f64, depth: f64) -> [f64; 2] {
    let [(_, flat), (rise, half)] = tyre.rubber();
    let radial = (1. - lean * lean).max(0.).sqrt();
    let reach = (half * lean).hypot(rise * radial);
    // The plane cuts the ellipse of the tread at this share of its reach.
    let share = 1. - (depth / reach).clamp(0., 1.);
    let chord = half * rise / reach * (1. - share * share).sqrt() * radial;
    // Deeper than the shoulder is round, the tyre is as good as square.
    let wedge = (depth - rise).max(0.) * radial / lean.abs().max(1e-9);
    let width = (2. * (chord + flat)).max(wedge).min(tyre.width);
    let middle = -share * half * half * lean / reach;
    // Both ends stay on the tyre. A square one bears from its edge inwards.
    let room = 0.5 * (tyre.width - width);
    let edge = -room.copysign(lean);
    let square = if wedge >= width { 1. } else { 0. };
    [
        (middle + square * (edge - middle)).clamp(-room, room),
        width,
    ]
}

impl Rolling {
    /// Height of the lowest rubber over a place, m, of a tyre as round as it is
    /// made. Where it is pressed flat it springs back as the ground gives way, so
    /// it can follow down to here. `None` where nothing rolls and for a wheel that
    /// lies on its side.
    pub fn rubber(&self, x: f64, z: f64) -> Option<f64> {
        let level = self.axle[0].hypot(self.axle[2]);
        if level < 0.5 {
            return None;
        }
        let [sideways, tilt] = [
            [self.axle[0], self.axle[2]].map(|v| v / level),
            [level, self.axle[1]],
        ];
        let [dx, dz] = [x - self.hub[0], z - self.hub[2]];
        let across = dx * sideways[0] + dz * sideways[1];
        let along = dz * sideways[0] - dx * sideways[1];
        let Tyre { radius, width, .. } = self.size;
        let [(core, flat), (rise, half)] = self.size.rubber();
        let out = ((across - radius * tilt[1]) / tilt[0]).clamp(-0.5 * width, 0.5 * width);
        let round = ((out.abs() - flat).max(0.) / half).min(1.);
        let radius = core + rise * (1. - round * round).sqrt();
        let round = (radius * radius - along * along).max(0.).sqrt();
        Some(self.hub[1] + out * tilt[1] - round * tilt[0])
    }
}

/// Offset in metres from hub to unloaded rubber of the pickup for an outward
/// normal. The axle, normal and result are in the same orthogonal frame.
pub fn tyre_support(axle: Vec3, outward: Vec3) -> Vec3 {
    Mould::stock().support(axle, outward)
}
/// [`Mould::distance`] of the pickup's tyre.
pub fn tyre_distance(axle: Vec3, point: Vec3) -> (f64, Vec3) {
    Mould::stock().distance(axle, point)
}

impl Mould {
    /// Radius of a sphere about the hub enclosing the whole tyre.
    pub fn reach(&self) -> f64 {
        self.tyre.radius.hypot(0.5 * self.tyre.width)
    }

    /// Offset in metres from hub to unloaded rubber for an outward
    /// normal. The axle, normal and result are in the same orthogonal frame.
    pub fn support(&self, axle: Vec3, outward: Vec3) -> Vec3 {
        self.offset(unit_or(axle, X), scale(unit_or(outward, Y), -1.))
    }

    /// A round bar with its two ends measured from the hub. In the plane across
    /// it the two tyre profiles are convex again. Only beyond an end does the
    /// wheel meet a point instead. Return the witness on the bar and its normal.
    pub fn bar(&self, axle: Vec3, [a, b]: [Vec3; 2], radius: f64) -> (Vec3, Vec3, f64) {
        let way = sub(b, a);
        let len = norm(way);
        let axis = unit_or(way, axle);
        let d = sub(scale(axis, dot(axis, a)), a);
        let radial = unit_or(cross(axis, axle), unit_or(d, flat_forward(axis)));
        let facing = |u| scale(u, dot(u, d).signum());
        let mut n =
            self.separating_normal(axle, d, facing(radial), facing(cross(axis, radial)), radius);
        let arm = self
            .shell(axle, sub(d, scale(n, radius)), n, self.offset(axle, n))
            .1;
        let along = dot(axis, sub(arm, a));
        let foot = add(a, scale(axis, along.clamp(0., len)));
        if !(0. ..=len).contains(&along) {
            let d = scale(foot, -1.);
            let side = dot(axle, d);
            let u = unit_or(sub(d, scale(axle, side)), flat_forward(axle));
            n = self.separating_normal(axle, d, u, scale(axle, side.signum()), radius);
        }
        let point = add(foot, scale(n, radius));
        (point, n, dot(sub(self.offset(axle, n), point), n))
    }

    /// Signed support-plane gap in metres and outward normal at an offset
    /// from the hub. Positive is clear. Uses the same nested rubber and alloy
    /// meridians as wheel contact, without the height-field half-space rule.
    /// A gap inside the shoulder measures normal compression, not Euclidean
    /// distance to an arbitrary nearest point on the folded surface.
    pub fn distance(&self, axle: Vec3, point: Vec3) -> (f64, Vec3) {
        let a = unit_or(axle, X);
        self.outside(a, point).unwrap_or_else(|| {
            let n = self
                .shell_normal(a, point, f64::INFINITY)
                .expect("unbounded");
            (dot(add(point, self.offset(a, n)), n), n)
        })
    }

    /// The gap and normal at a point outside the rubber, by a table: there the normal
    /// is the same all along a line from the hub. `None` for a point inside.
    #[inline]
    fn outside(&self, axle: Vec3, d: Vec3) -> Option<(f64, Vec3)> {
        let axial = dot(d, axle);
        let radial = sub(d, scale(axle, axial));
        let (r, a) = (norm(radial), axial.abs());
        if r < 1e-9 {
            return None;
        }
        let place = a / (r + a) * LINES as f64;
        let cell = (place as usize).min(LINES - 1);
        let (s, [[from, rise], [to, end]]) = (
            place - cell as f64,
            [self.lines[cell], self.lines[cell + 1]],
        );
        let hermite = from
            + s * (rise
                + s * (3. * (to - from) - 2. * rise - end + s * (2. * (from - to) + rise + end)));
        let mut t = hermite.clamp(from, to);
        // Newton squares what the table is off by, at most 1e-4 at the shoulder.
        for _ in 0..8 {
            let (section, [k, _]) = self.section(t);
            let step = section.along([r, a]) / (k * ((1. - t) * r + t * a));
            if step.abs() > 1e-7 {
                t = (t + step).clamp(0., 1.);
                continue;
            }
            // Along so short a step the support stays where it is.
            let ([dr, da], next) = (
                [r - section.rubber[0], a - section.rubber[1]],
                (t + step).clamp(0., 1.),
            );
            let one = 1. / ((1. - next) * (1. - next) + next * next).sqrt();
            let gap = ((1. - next) * dr + next * da) * one;
            return (gap >= 0.).then(|| {
                (
                    gap,
                    add(
                        scale(radial, (1. - next) * one / r),
                        scale(axle, next * one * axial.signum()),
                    ),
                )
            });
        }
        None
    }

    fn shell_normal(&self, axle: Vec3, d: Vec3, limit: f64) -> Option<Vec3> {
        let t = dot(d, axle);
        let rad = sub(d, scale(axle, t));
        let dr = norm(rad);
        let u = if dr > 1e-15 {
            scale(rad, 1. / dr)
        } else {
            flat_forward(axle)
        };
        let v = scale(axle, t.signum());
        if t.abs() < 1e-12 {
            Some(u)
        } else {
            self.meridian_normal(dr, t.abs(), u, v, limit)
        }
    }

    /// Which nested convex envelope passes through the terrain point?
    /// Start at the rubber, compress each azimuth toward its own alloy
    /// witness, then continue with concentric copies outside both shells.
    /// A Euclidean nearest-skin normal is ambiguous inside the shoulder.
    /// Here the same shell parameter controls contact search and rim travel.
    fn shell(&self, a: Vec3, d: Vec3, n: Vec3, arm: Vec3) -> (f64, Vec3) {
        let r = -dot(arm, n);
        let c = dot(d, n);
        if c >= r {
            return ((c - r) / r, scale(arm, c / r));
        }
        let metal = shape(a, n, self.metal);
        let m = -dot(metal, n);
        if c < m {
            return (-1. + (c - m) / m, scale(metal, c / m));
        }
        let s = (r - c) / (r - m);
        (-s, add(arm, scale(sub(metal, arm), s)))
    }

    /// Evaluate one support profile (rubber or metal) at normal parameter `t`.
    #[inline]
    fn profile_at(pair: Profile, t: f64) -> ([f64; 2], f64) {
        let nr = 1. - t;
        let ellipse = |(r, b): (f64, f64)| {
            let rr = r * r;
            let bb = b * b;
            let den = rr * nr * nr + bb * t * t;
            let inv = 1. / den.sqrt();
            ([rr * nr * inv, bb * t * inv], rr * bb * inv / den)
        };
        let (p, k) = ellipse(pair[0]);
        let (q, l) = ellipse(pair[1]);
        ([p[0] + q[0], p[1] + q[1]], k + l)
    }

    /// The section whose normal has this parameter, and how fast it goes along with it.
    fn section(&self, t: f64) -> (Section, [f64; 2]) {
        let (rubber, kr) = Self::profile_at(self.rubber, t);
        let (alloy, km) = Self::profile_at(self.metal, t);
        (Section { t, rubber, alloy }, [kr, km])
    }

    /// Evaluate the meridian residual at `t`, computing the inner alloy profile
    /// only when the point actually lies inside the rubber envelope.
    #[inline]
    fn residual_at(&self, t: f64, r: f64, a: f64) -> (f64, f64) {
        let ([x, y], kr) = Self::profile_at(self.rubber, t);
        let radial = 1. - t;
        let outside = radial * (r - x) + t * (a - y);
        if outside >= 0. {
            return (a * x - r * y, kr * (radial * r + t * a));
        }
        #[cfg(test)]
        ALLOY_EVALS.with(|c| c.set(c.get() + 1));
        let ([u, v], km) = Self::profile_at(self.metal, t);
        let inner = radial * (r - u) + t * (a - v);
        if inner <= 0. {
            return (a * u - r * v, km * (radial * r + t * a));
        }
        (
            (a - y) * (x - u) - (r - x) * (y - v),
            kr * inner - km * outside,
        )
    }

    /// Invert the actual compressed support. A small table locates the
    /// bracket, never the returned normal. Each ellipse's support derivative
    /// is (-t,1-t) times r² b² / h³, where h is its unnormalised support.
    /// Differentiating the determinant above gives the exact Newton step.
    fn meridian_normal(&self, dr: f64, da: f64, u: Vec3, v: Vec3, limit: f64) -> Option<Vec3> {
        if dr <= 0. {
            return Some(v);
        }
        if da <= 0. {
            return Some(u);
        }
        // The first ray is the circular crown. Reject points beyond
        // it before even looking for the normal along the shoulder.
        if limit.is_finite() && u[1] > 0. && v[1] >= 0. && self.rays[0].outside(dr, da, limit) {
            return None;
        }
        let mut left = 0;
        let mut right = RAYS;
        while right > left + 1 {
            let mid = (left + right) / 2;
            if self.rays[mid].residual(dr, da, [0.; 2]).0 > 0. {
                left = mid
            } else {
                right = mid
            }
        }
        let mut lo = self.rays[left].t;
        let mut hi = self.rays[right].t;
        // Each end of the bracket supplies a supporting plane of the
        // best shell so far. Beyond either plane a sample cannot win.
        // Keep the full solve at a cliff where the unconstrained normal
        // could point down and the horizontal face has to be tested.
        let upward = |t: f64| (1. - t) * u[1] + t * v[1] > 1e-10;
        if limit.is_finite()
            && upward(lo)
            && upward(hi)
            && (self.rays[left].outside(dr, da, limit) || self.rays[right].outside(dr, da, limit))
        {
            return None;
        }
        let mut t = (lo + hi) * 0.5;
        for _ in 0..32 {
            #[cfg(feature = "work")]
            crate::work::NORMAL_STEPS.add(1);
            let (value, slope) = self.residual_at(t, dr, da);
            let step = value / slope;
            if step.abs() < 2e-13 || hi - lo < 2e-13 {
                break;
            }
            if value > 0. {
                lo = t
            } else {
                hi = t
            }
            let next = t + step;
            t = if next > lo && next < hi {
                next
            } else {
                0.5 * (hi + lo)
            };
        }
        Some(unit_or(add(scale(u, 1. - t), scale(v, t)), u))
    }

    /// In a meridian (or the plane perpendicular to an extruded edge)
    /// intersect the ray from the hub with the nested envelopes. Strict
    /// convexity gives one outward normal even well inside the empty tyre.
    fn separating_normal(&self, a: Vec3, d: Vec3, u: Vec3, v: Vec3, radius: f64) -> Vec3 {
        let eval = |t: f64| {
            let n = unit_or(add(scale(u, 1. - t), scale(v, t)), u);
            let d = sub(d, scale(n, radius));
            let res = add(d, self.shell(a, d, n, self.offset(a, n)).1);
            let tau = sub(scale(v, 1. - t), scale(u, t));
            (n, dot(res, tau))
        };
        let (nu, mut f_lo) = eval(0.);
        if f_lo <= 0. {
            return nu;
        }
        let (nv, mut f_hi) = eval(1.);
        if f_hi >= 0. {
            return nv;
        }
        let mut lo = 0.;
        let mut hi = 1.;
        let mut n = nu;
        let mut side = 0i8;
        for i in 0..24 {
            if hi - lo < 1e-9 {
                break;
            }
            let t = if i % 4 == 3 || (f_hi - f_lo).abs() < 1e-18 {
                0.5 * (lo + hi)
            } else {
                let sec = (lo * f_hi - hi * f_lo) / (f_hi - f_lo);
                let margin = 0.05 * (hi - lo);
                sec.clamp(lo + margin, hi - margin)
            };
            let (nm, fm) = eval(t);
            n = nm;
            if fm.abs() < 1e-12 {
                break;
            }
            if fm > 0. {
                lo = t;
                f_lo = fm;
                if side == -1 {
                    f_hi *= 0.5;
                }
                side = -1;
            } else {
                hi = t;
                f_hi = fm;
                if side == 1 {
                    f_lo *= 0.5;
                }
                side = 1;
            }
        }
        n
    }
}

/// A radial section of both support envelopes. The normal is proportional
/// to (1-t,t). Its scale cancels out of all four support coordinates.
#[derive(Clone, Copy)]
struct Section {
    t: f64,
    rubber: [f64; 2],
    alloy: [f64; 2],
}

impl Section {
    /// Projection onto the unnormalised normal (1-t,t). Leave a margin
    /// for roundoff and the tolerance of the normal solve.
    fn outside(self, r: f64, a: f64, level: f64) -> bool {
        let project = |[x, y]: [f64; 2]| (1. - self.t) * x + self.t * y;
        let skin = project(self.rubber);
        let rim = project(self.alloy);
        let reach = if level >= 0. {
            skin * (1. + level)
        } else if level >= -1. {
            skin + level * (skin - rim)
        } else {
            rim * (2. + level)
        };
        project([r, a]) > reach + 1e-9
    }

    /// On which side of the line from the hub through its rubber a point is.
    fn along(self, [r, a]: [f64; 2]) -> f64 {
        a * self.rubber[0] - r * self.rubber[1]
    }

    // For a given normal, points on this family of shells form a broken
    // line from the origin through the rim and rubber witnesses. Test
    // which side of the line (r,a) is on, in the relevant segment.
    #[inline]
    fn residual(self, r: f64, a: f64, [kr, km]: [f64; 2]) -> (f64, f64) {
        let [x, y] = self.rubber;
        let [u, v] = self.alloy;
        let radial = 1. - self.t;
        let outside = radial * (r - x) + self.t * (a - y);
        if outside >= 0. {
            return (a * x - r * y, kr * (radial * r + self.t * a));
        }
        let inner = radial * (r - u) + self.t * (a - v);
        if inner <= 0. {
            return (a * u - r * v, km * (radial * r + self.t * a));
        }
        (
            (a - y) * (x - u) - (r - x) * (y - v),
            kr * inner - km * outside,
        )
    }
}

#[derive(Clone, Copy)]
struct Feature {
    p: Vec3,
    arm: Vec3,
    n: Vec3,
    gap: f64,
}
struct WheelQuery<'a, G> {
    g: &'a G,
    mould: &'a Mould,
    c: Vec3,
    a: Vec3,
    id: usize,
    /// Nominal static tyre deflection sets the natural out-of-plane relief
    /// scale separating two genuinely distinct features from a nearly planar
    /// surface whose stiffness would otherwise be duplicated.
    relief: f64,
}
impl<G: Ground> WheelQuery<'_, G> {
    fn sample(&self, mut p: Vec3) -> Vec3 {
        p[1] = self.g.height(p[0], p[2]);
        p
    }
    fn witness(&self, n: Vec3, arm: Vec3, gap: f64) -> (Vec3, f64) {
        // Use the same nested envelope as the normal solve. Projecting a
        // saturated rim along n instead of following its support ray can
        // move the witness across a material boundary on a yielding bank.
        let metal = shape(self.a, n, self.mould.metal);
        let delta = sub(metal, arm);
        let sidewall = dot(delta, n);
        let deformed = if gap > 0. {
            scale(arm, 1. - gap / dot(arm, n))
        } else if gap < -sidewall {
            scale(metal, 1. - (gap + sidewall) / dot(metal, n))
        } else {
            add(arm, scale(delta, -gap / sidewall))
        };
        (add(self.c, deformed), sidewall)
    }
    fn hit_at(&self, q: Feature, point: Vec3, sidewall: f64, bed: Surface) -> Hit {
        let n = q.n;
        let loose_snow = if bed.snow_density >= 917. - 1e-6 {
            0.
        } else {
            bed.snow_depth
        };
        let soft = if bed.material == 0 {
            0.
        } else {
            bed.soil_depth
        };
        let rim_gap = q.gap + sidewall + (loose_snow + soft) * n[1];
        Hit {
            wheel: Some(self.id),
            bed,
            point,
            n,
            f: unit_or(cross(self.a, n), flat_forward(n)),
            gap: q.gap,
            rim_gap,
            solid: false,
            body: None,
            body_vel: [0.; 3],
            body_drift: [0.; 3],
            body_spin: [0.; 3],
            body_mob: [[0.; 3]; 3],
            friction: None,
        }
    }
    fn hit(&self, q: Feature, bed: Surface) -> Hit {
        let (point, sidewall) = self.witness(q.n, q.arm, q.gap);
        self.hit_at(q, point, sidewall, bed)
    }
    fn on_plane(&self, p: Vec3, n: Vec3) -> (Feature, f64) {
        let arm = self.mould.offset(self.a, n);
        let gap = dot(add(sub(self.c, p), arm), n);
        let (point, sidewall) = self.witness(n, arm, gap);
        (
            Feature {
                p: point,
                arm,
                n,
                gap,
            },
            sidewall,
        )
    }
    // Distance to a sample of the terrain. Circular symmetry reduces
    // the normal solve to the meridian through the sample and axle.
    fn distance(&self, p: Vec3) -> Feature {
        self.candidate(p, f64::INFINITY).expect("unbounded")
    }
    fn candidate(&self, p: Vec3, limit: f64) -> Option<Feature> {
        let d = sub(self.c, p);
        let mut n = self.mould.shell_normal(self.a, d, limit)?;
        if n[1] < 0. {
            // A height field occupies the entire half-line below its
            // surface. A point below the crest may only see its side.
            let b = unit_or([self.a[0], 0., self.a[2]], X);
            let f = cross(b, Y);
            n = self.mould.separating_normal(
                self.a,
                d,
                scale(f, dot(f, d).signum()),
                scale(b, dot(b, d).signum()),
                0.,
            );
        }
        let arm = self.mould.offset(self.a, n);
        Some(Feature {
            p,
            n,
            arm,
            gap: dot(add(d, arm), n),
        })
    }
    /// Two height discontinuities on a bounding octagon locate a hard
    /// step in any direction, even when the wheels are steered. Require
    /// two genuine jumps, not a steep continuous height gradient.
    fn terrace(&self, ring: &[Vec3; 8], base: f64, top: f64) -> Option<(Feature, f64, Vec3, Vec3)> {
        if top - base < 1e-5 {
            return None;
        }
        if ring
            .iter()
            .any(|p| (p[1] - base).abs().min((p[1] - top).abs()) > 1e-8)
        {
            return None;
        }
        let mut edges = [[0.; 3]; 2];
        let mut count = 0;
        for i in 0..8 {
            let (mut low, mut high) = (ring[i], ring[(i + 1) % 8]);
            if high[1] < low[1] {
                std::mem::swap(&mut low, &mut high);
            }
            if high[1] - low[1] < 1e-6 {
                continue;
            }
            if count == 2 {
                return None;
            }
            for _ in 0..22 {
                let p = self.sample(scale(add(low, high), 0.5));
                if (p[1] - base).abs() < 1e-8 {
                    low = p;
                } else if (p[1] - top).abs() < 1e-8 {
                    high = p;
                } else {
                    return None;
                }
            }
            edges[count] = high;
            count += 1;
        }
        if count != 2 {
            return None;
        }
        let d = sub(self.c, edges[0]);
        let mut inward = unit_or(cross(sub(edges[1], edges[0]), Y), X);
        if dot(d, inward) < 0. {
            inward = scale(inward, -1.);
        }
        // A line through two transitions can slice across a corner.
        // Confirm the proposed boundary inside the octagon as well.
        let middle = scale(add(edges[0], edges[1]), 0.5);
        if (self.sample(add(middle, scale(inward, 1e-5)))[1] - base).abs() > 1e-8
            || (self.sample(sub(middle, scale(inward, 1e-5)))[1] - top).abs() > 1e-8
        {
            return None;
        }
        let n = self.mould.separating_normal(self.a, d, inward, Y, 0.);
        let (edge, sidewall) = self.on_plane(edges[0], n);
        Some((edge, sidewall, inward, middle))
    }

    fn level(&self, q: Feature) -> f64 {
        self.mould.shell(self.a, sub(self.c, q.p), q.n, q.arm).0
    }

    fn is_distinct_feature(&self, primary: Feature, p: Vec3, q: Feature, score: f64) -> bool {
        let dp = sub(p, primary.p);
        let concavity = dot(dp, sub(primary.n, q.n));
        if concavity <= 0.35 * self.relief {
            return false;
        }
        let dh = dot(dp, primary.n);
        let rt = (dot(dp, dp) - dh * dh).max(0.).sqrt();
        if dh > 0.025 * rt.max(0.05) {
            return true;
        }
        score < 0. && (dh > 1e-4 || primary.n[1] < 0.92)
    }

    /// Minimize shell level locally in the horizontal plane using an adaptive
    /// orthonormal basis that rotates onto moves, smooth height contours,
    /// narrow ridge crests (2D Hessian), and cliff edges (arc bisection with
    /// perpendicular chord snap).
    fn refine(
        &self,
        mut best: Feature,
        mut lowest: f64,
        f: Vec3,
        b: Vec3,
        exclude: Option<Feature>,
    ) -> (Feature, f64) {
        let mut u = f;
        let mut v = b;
        let mut step = 0.064;
        let try_point = |best: &mut Feature, lowest: &mut f64, p: Vec3| {
            if dot(sub(best.p, p), best.n) < -1e-10
                && let Some(q) = self.candidate(p, *lowest)
            {
                let score = self.level(q);
                if score < *lowest
                    && exclude.is_none_or(|pri| self.is_distinct_feature(pri, p, q, score))
                {
                    *best = q;
                    *lowest = score;
                }
            }
        };
        let d = std::f64::consts::FRAC_1_SQRT_2;
        for _ in 0..24 {
            if step < 2e-4 {
                break;
            }
            let origin = best.p;
            let p0 = self.sample(add(origin, scale(u, step)));
            let p2 = self.sample(add(origin, scale(v, step)));
            let p4 = self.sample(sub(origin, scale(u, step)));
            let p6 = self.sample(sub(origin, scale(v, step)));
            for p in [p0, p2, p4, p6] {
                try_point(&mut best, &mut lowest, p);
            }
            if best.p != origin {
                let mv = [best.p[0] - origin[0], 0., best.p[2] - origin[2]];
                if dot(mv, mv) > 1e-16 {
                    u = unit_or(mv, u);
                    v = cross(Y, u);
                }
                continue;
            }
            // No need to chase sub-millimetre detail on a clearly separated
            // secondary feature once the coarse basin search has stalled.
            if exclude.is_some()
                && ((step <= 0.016 && best.gap > 0.10) || (step <= 0.004 && best.gap > 0.03))
            {
                break;
            }
            // Once already within 4 mm in an aligned basis, cardinal steps
            // suffice without re-running full 8-point + Hessian/cliff probes.
            if step >= 0.004 {
                let ds = d * step;
                let uv = add(u, v);
                let mv_uv = sub(v, u);
                let p1 = self.sample(add(origin, scale(uv, ds)));
                let p3 = self.sample(add(origin, scale(mv_uv, ds)));
                let p5 = self.sample(sub(origin, scale(uv, ds)));
                let p7 = self.sample(sub(origin, scale(mv_uv, ds)));
                for p in [p1, p3, p5, p7] {
                    try_point(&mut best, &mut lowest, p);
                }
                if best.p != origin {
                    let mv = [best.p[0] - origin[0], 0., best.p[2] - origin[2]];
                    if dot(mv, mv) > 1e-16 {
                        u = unit_or(mv, u);
                        v = cross(Y, u);
                    }
                    continue;
                }
                let hs = [p0[1], p1[1], p2[1], p3[1], p4[1], p5[1], p6[1], p7[1]];
                let hc = origin[1];
                let (mut h_min, mut h_max) = (hc, hc);
                let mut max_jump = 0.0_f64;
                for k in 0..8 {
                    h_min = h_min.min(hs[k]);
                    h_max = h_max.max(hs[k]);
                    max_jump = max_jump.max((hs[k] - hs[(k + 1) & 7]).abs());
                }
                let span = h_max - h_min;
                if span > 1e-6 {
                    let near_compass = |dir: Vec3| {
                        let cu = dot(dir, u).abs();
                        let cv = dot(dir, v).abs();
                        cu > 0.99 || cv > 0.99 || (cu - cv).abs() < 0.14
                    };
                    let mut tried_t = None;
                    let gu = (hs[0] - hs[4]) + d * ((hs[1] + hs[7]) - (hs[3] + hs[5]));
                    let gv = (hs[2] - hs[6]) + d * ((hs[1] + hs[3]) - (hs[5] + hs[7]));
                    if gu.hypot(gv) > 1e-6 {
                        let t = unit_or(sub(scale(v, gu), scale(u, gv)), u);
                        if !near_compass(t) {
                            tried_t = Some(t);
                            for sign in [-1., 1.] {
                                try_point(
                                    &mut best,
                                    &mut lowest,
                                    self.sample(add(origin, scale(t, sign * step))),
                                );
                            }
                            if best.p != origin {
                                u = t;
                                v = cross(Y, u);
                                continue;
                            }
                        }
                    }
                    let huu = hs[0] + hs[4] - 2. * hc;
                    let hvv = hs[2] + hs[6] - 2. * hc;
                    let huv = 0.5 * (hs[1] + hs[5] - hs[3] - hs[7]);
                    if (huu - hvv).hypot(2. * huv) > 1e-5 {
                        let phi = 0.5 * (2. * huv).atan2(huu - hvv);
                        let crest = add(scale(u, phi.cos()), scale(v, phi.sin()));
                        if !near_compass(crest)
                            && tried_t.is_none_or(|t| dot(crest, t).abs() < 0.99)
                        {
                            for sign in [-1., 1.] {
                                try_point(
                                    &mut best,
                                    &mut lowest,
                                    self.sample(add(origin, scale(crest, sign * step))),
                                );
                            }
                            if best.p != origin {
                                u = crest;
                                v = cross(Y, u);
                                continue;
                            }
                        }
                    }
                    if max_jump > 0.50 * span && span > 1e-4 {
                        let mid_h = 0.5 * (h_min + h_max);
                        let mut edges = [[0.; 3]; 2];
                        let mut transitions = 0usize;
                        for k in 0..8 {
                            let ha = hs[k];
                            let hb = hs[(k + 1) & 7];
                            if (ha >= mid_h) == (hb >= mid_h) {
                                continue;
                            }
                            let (mut a_lo, mut a_hi) = (
                                k as f64 * std::f64::consts::FRAC_PI_4,
                                (k + 1) as f64 * std::f64::consts::FRAC_PI_4,
                            );
                            let mut high_p = if ha >= mid_h {
                                [p0, p1, p2, p3, p4, p5, p6, p7][k]
                            } else {
                                [p0, p1, p2, p3, p4, p5, p6, p7][(k + 1) & 7]
                            };
                            let high_at_a = ha >= mid_h;
                            for _ in 0..4 {
                                let am = 0.5 * (a_lo + a_hi);
                                let dir = add(scale(u, am.cos()), scale(v, am.sin()));
                                let pm = self.sample(add(origin, scale(dir, step)));
                                if pm[1] >= mid_h {
                                    high_p = pm;
                                    if high_at_a {
                                        a_lo = am;
                                    } else {
                                        a_hi = am;
                                    }
                                } else if high_at_a {
                                    a_hi = am;
                                } else {
                                    a_lo = am;
                                }
                            }
                            edges[transitions] = high_p;
                            transitions += 1;
                            if transitions == 2 {
                                break;
                            }
                        }
                        if transitions == 2 {
                            // Snap perpendicularly onto the cliff chord first
                            // to avoid sideways drift along a flat tread.
                            let mid = self.sample(scale(add(edges[0], edges[1]), 0.5));
                            try_point(&mut best, &mut lowest, mid);
                            try_point(&mut best, &mut lowest, edges[0]);
                            try_point(&mut best, &mut lowest, edges[1]);
                            let edge_vec =
                                [edges[1][0] - edges[0][0], 0., edges[1][2] - edges[0][2]];
                            if dot(edge_vec, edge_vec) > 1e-12 {
                                u = unit_or(edge_vec, u);
                                v = cross(Y, u);
                            }
                            if best.p != origin {
                                continue;
                            }
                        } else if transitions == 1 {
                            try_point(&mut best, &mut lowest, edges[0]);
                            if best.p != origin {
                                let mv = [best.p[0] - origin[0], 0., best.p[2] - origin[2]];
                                if dot(mv, mv) > 1e-16 {
                                    u = unit_or(mv, u);
                                    v = cross(Y, u);
                                }
                                continue;
                            }
                        }
                    }
                }
            }
            step *= 0.5;
        }
        (best, lowest)
    }

    fn scan(&self) -> [Option<Hit>; 2] {
        let bed = self.g.sample(self.c[0], self.c[2]);
        let center = [self.c[0], bed.height, self.c[2]];
        let base = normal(bed);
        let (plane, plane_sidewall) = self.on_plane(center, base);
        let f = unit_or(cross(self.a, Y), Z);
        let b = cross(Y, f);
        // The inradius of this octagon exceeds the support of the whole
        // tyre at every angle. Check that an adjacent high terrace cannot
        // cut the tyre before discarding a wheel far above the centre bed.
        let d = std::f64::consts::FRAC_1_SQRT_2;
        let radius = self.mould.tyre.radius;
        let far = radius + 0.08;
        let ring = [
            [1., 0.],
            [d, d],
            [0., 1.],
            [-d, d],
            [-1., 0.],
            [-d, -d],
            [0., -1.],
            [d, -d],
        ]
        .map(|[u, v]| self.sample(add(center, add(scale(f, far * u), scale(b, far * v)))));
        let highest = ring.iter().map(|p| p[1]).fold(bed.height, f64::max);
        if base[1] > 1. - 1e-10
            && let Some((edge, edge_sidewall, inward, middle)) =
                self.terrace(&ring, bed.height, highest)
        {
            let floor = self.hit_at(plane, plane.p, plane_sidewall, bed);
            let mut top = self.g.sample(edge.p[0], edge.p[2]);
            if top.height < highest - 1e-5 {
                let along = unit_or(cross(Y, inward), X);
                let on_edge = add(middle, scale(along, dot(sub(edge.p, middle), along)));
                let p = sub(on_edge, scale(inward, 1e-5));
                top = self.g.sample(p[0], p[2]);
                if top.height < highest - 1e-5 {
                    let p = sub(middle, scale(inward, 1e-5));
                    top = self.g.sample(p[0], p[2]);
                }
            }
            let wall = self.hit_at(edge, edge.p, edge_sidewall, top);
            if edge.n[1] > 0.98 {
                return [Some(if edge.gap < plane.gap { wall } else { floor }), None];
            }
            return [Some(floor), Some(wall)];
        }
        // The exact answer for a plane needs no iteration. Sample the
        // horizontal footprint at roughly isotropic ~9 cm spacing across
        // both upright and rolled widths before checking planarity.
        let pole = self.sample(plane.p);
        let mut rough = (pole[1] - plane.p[1]).abs();
        let wide = -dot(self.mould.offset(self.a, b), b);
        let half_nx = (wide / 0.09).ceil().clamp(2., 5.) as i32;
        let half_nz = (radius / 0.09).ceil().clamp(4., 7.) as i32;
        let dx = wide / half_nx as f64;
        let dz = radius / half_nz as f64;
        let mut samples = [[0.; 3]; 176];
        let mut count = 0usize;
        samples[count] = pole;
        count += 1;
        samples[count] = center;
        count += 1;
        for iz in -half_nz..=half_nz {
            let vz = iz as f64 / half_nz as f64;
            let z = iz as f64 * dz;
            for ix in -half_nx..=half_nx {
                if ix == 0 && iz == 0 {
                    continue;
                }
                if half_nx >= 4 {
                    let vx = ix as f64 / half_nx as f64;
                    if vx * vx + vz * vz > 1.5 {
                        continue;
                    }
                }
                let x = ix as f64 * dx;
                let p = self.sample(add(center, add(scale(b, x), scale(f, z))));
                rough = rough.max(dot(sub(p, center), base));
                samples[count] = p;
                count += 1;
            }
        }
        for &p in &ring {
            rough = rough.max(dot(sub(p, center), base));
            samples[count] = p;
            count += 1;
        }
        if rough < 1e-6 {
            return [
                Some(self.hit_at(
                    plane,
                    plane.p,
                    plane_sidewall,
                    self.g.sample(pole[0], pole[2]),
                )),
                None,
            ];
        }
        let samples = &samples[..count];
        // Primary contact: unrestricted global minimum of shell level.
        let mut best = self.distance(pole);
        let mut lowest = self.level(best);
        for &p in &samples[1..] {
            if dot(sub(best.p, p), best.n) < -1e-10
                && let Some(q) = self.candidate(p, lowest)
            {
                let score = self.level(q);
                if score < lowest {
                    best = q;
                    lowest = score;
                }
            }
        }
        let (mut primary, mut primary_level) = self.refine(best, lowest, f, b, None);

        // Secondary contact: search independently for a distinct face (curb,
        // bank, bevel, ramp, ridge, or opposing wall) so a loaded concave road
        // or smooth approach foot cannot hide an approaching obstacle, while
        // avoiding stiffness duplication on nearly planar surfaces.
        let max_dh = samples
            .iter()
            .map(|&p| dot(sub(p, primary.p), primary.n))
            .fold(0.0_f64, f64::max);
        let seed_concavity = 0.35 * self.relief;
        let check_floor = primary.n[1] < 0.92;
        let mut s1: Option<(Feature, f64)> = None;
        let mut s2: Option<(Feature, f64)> = None;
        let mut s3: Option<(Feature, f64)> = None;
        if max_dh > 0.001 || check_floor {
            for &p in samples {
                let rel = sub(p, primary.p);
                let dh = dot(rel, primary.n);
                let rt = (dot(rel, rel) - dh * dh).max(0.).sqrt();
                let want_s1 = dh > 0.025 * rt.max(0.05);
                let want_s2 = max_dh > 0.004 && dh >= 0.5 * max_dh;
                let want_s3 = check_floor && !want_s1 && {
                    let d_hub = sub(self.c, p);
                    dot(d_hub, d_hub) < radius * radius
                };
                if !want_s1 && !want_s2 && !want_s3 {
                    continue;
                }
                let pass_s1 = want_s1 && s1.is_none_or(|(b1, _)| dot(sub(b1.p, p), b1.n) < -1e-10);
                let pass_s2 = want_s2 && s2.is_none_or(|(b2, _)| dot(sub(b2.p, p), b2.n) < -1e-10);
                let pass_s3 = want_s3 && s3.is_none_or(|(b3, _)| dot(sub(b3.p, p), b3.n) < -1e-10);
                if !pass_s1 && !pass_s2 && !pass_s3 {
                    continue;
                }
                let mut limit = f64::NEG_INFINITY;
                for (pass, seed) in [(pass_s1, s1), (pass_s2, s2), (pass_s3, s3)] {
                    if pass {
                        limit = limit.max(seed.map_or(f64::INFINITY, |(_, level)| level));
                    }
                }
                let Some(q) = self.candidate(p, limit) else {
                    continue;
                };
                if dot(rel, sub(primary.n, q.n)) <= seed_concavity {
                    continue;
                }
                let score = self.level(q);
                if pass_s1 && s1.is_none_or(|(_, l1)| score < l1) {
                    s1 = Some((q, score));
                }
                if pass_s2 && s2.is_none_or(|(_, l2)| score < l2) {
                    s2 = Some((q, score));
                }
                if pass_s3
                    && score < 0.
                    && q.n[1] > primary.n[1] + 0.05
                    && s3.is_none_or(|(_, l3)| score < l3)
                {
                    s3 = Some((q, score));
                }
            }
        }
        let mut secondary: Option<(Feature, f64)> = None;
        let mut w_pri = self.witness(primary.n, primary.arm, primary.gap).0;
        let mut consider = |seed: Option<(Feature, f64)>| {
            if let Some((q, l)) = seed {
                let (cand, cl) = self.refine(q, l, f, b, Some(primary));
                let w_cand = self.witness(cand.n, cand.arm, cand.gap).0;
                let dw = sub(w_cand, w_pri);
                let dp = sub(cand.p, primary.p);
                let dist = norm(dw).min(norm(dp));
                let h21 = dot(dw, primary.n);
                let h12 = -dot(dw, cand.n);
                let concavity = h21 + h12;
                let mut accept = false;
                if dist > 0.03 && concavity > self.relief {
                    // Reject artificial duplicates pinned against the exclusion
                    // boundary on primary's own continuous surface (e.g. smooth
                    // concave bowls or the tight 2 cm shoulder fillet).
                    let horiz = [dp[0], 0., dp[2]];
                    let hlen = norm(horiz);
                    let mut pinned = false;
                    if hlen > 1e-6 {
                        let eps = (0.002_f64).min(0.25 * hlen);
                        let dir = scale(horiz, -eps / hlen);
                        let probe = self.sample(add(cand.p, dir));
                        if norm(sub(probe, cand.p)) < 0.016 {
                            let pq = self.distance(probe);
                            let pl = self.level(pq);
                            if pl < cl - 1e-9 && !self.is_distinct_feature(primary, probe, pq, pl) {
                                pinned = true;
                            }
                        }
                    }
                    if !pinned {
                        // Confirm a genuine mountain-pass barrier in shell level
                        // between the two witnesses at the plane intersection.
                        let t_star = if h12 > 0. && h21 > 0. {
                            (h12 / (h12 + h21)).clamp(0.08, 0.92)
                        } else {
                            0.5
                        };
                        let p_bar = self.sample(add(primary.p, scale(dp, t_star)));
                        let mut bar_level = self.level(self.distance(p_bar));
                        if (t_star - 0.5).abs() > 0.20 {
                            let p_mid = self.sample(add(primary.p, scale(dp, 0.5)));
                            bar_level = bar_level.max(self.level(self.distance(p_mid)));
                        }
                        if bar_level > cl.max(primary_level) + 1e-6 {
                            accept = true;
                        }
                    }
                }
                if accept {
                    if secondary.is_none_or(|(_, sl)| cl < sl) {
                        secondary = Some((cand, cl));
                    }
                } else if cl < primary_level {
                    primary = cand;
                    primary_level = cl;
                    w_pri = w_cand;
                }
            }
        };
        consider(s1);
        if let Some((q2, l2)) = s2 {
            let distinct_seed = s1.is_none_or(|(q1, _)| norm(sub(q2.p, q1.p)) > 0.04);
            if distinct_seed {
                consider(Some((q2, l2)));
            }
        }
        if let Some((q3, l3)) = s3 {
            let distinct_seed = s1.is_none_or(|(q1, _)| norm(sub(q3.p, q1.p)) > 0.04)
                && s2.is_none_or(|(q2, _)| norm(sub(q3.p, q2.p)) > 0.04);
            if distinct_seed {
                consider(Some((q3, l3)));
            }
        }
        let first = self.hit(primary, self.g.sample(primary.p[0], primary.p[2]));
        if let Some((sec, _)) = secondary {
            let second = self.hit(sec, self.g.sample(sec.p[0], sec.p[2]));
            return [Some(first), Some(second)];
        }
        [Some(first), None]
    }
}
/// The bed as a rolling tyre meets it, with collapsible cover already
/// pressed down to where it carries the wheel. It is the pressure under the tyre at
/// rest, or the bed would move with every bounce of the load.
struct Pressed<'a, G>(&'a G, &'a Tyre);
impl<G: Ground> Ground for Pressed<'_, G> {
    fn height(&self, x: f64, z: f64) -> f64 {
        let presses = self.1.pressing(self.gravity());
        self.0.loaded(x, z, presses, self.1.width)
    }
    fn gravity(&self) -> f64 {
        self.0.gravity()
    }
    fn sample(&self, x: f64, z: f64) -> Surface {
        const STEP: f64 = 1e-4;
        let bed = self.0.sample(x, z);
        let height = self.height(x, z);
        if height == bed.height {
            return bed;
        }
        let slope = |dx: f64, dz: f64| {
            (self.height(x - dx, z - dz) - self.height(x + dx, z + dz)) / (2. * STEP)
        };
        Surface {
            height,
            normal: unit_or([slope(STEP, 0.), 1., slope(0., STEP)], Y),
            ..bed
        }
    }
}

/// A rescue can precede the first gathering of bodies at the new place.
/// Complete that placement on the first road step. An edge already under
/// a wheel must not start out as spring energy available for rebound.
pub(super) fn set_down(v: &mut Vehicle, g: &impl Road) {
    if g.obstacles().is_none()
        || v.velocity != [0.; 3]
        || v.angular_velocity != [0.; 3]
        || v.chassis_grounded
        || !v.wheels.iter().all(|w| {
            !w.grounded && w.omega == 0. && w.travel_rate == 0. && w.travel == w.mount.spring.stands
        })
    {
        return;
    }
    let mut lift = 0_f64;
    for (i, w) in v.wheels.iter().enumerate() {
        solid_hits(v, i, 0., g, |hit| {
            let depth = -hit.gap - w.mount.squeezed();
            // Only faces under the hub can be ridden up. The tangent
            // plane bounds the convex obstacle from above.
            if depth > 0. && depth <= hit.n[1] * w.mount.tyre.radius {
                lift = lift.max(depth / hit.n[1]);
            }
        });
    }
    v.position[1] += lift;
}

/// Convex pieces supply the supporting plane directly. Use the same two
/// meridians as on the road, so the rubber gives and the metal cannot.
pub(super) fn solid_hits(
    v: &Vehicle,
    i: usize,
    travel: f64,
    g: &impl Road,
    mut send: impl FnMut(Hit),
) {
    let Some((origin, obstacles)) = g.obstacles() else {
        return;
    };
    let w = &v.wheels[i];
    let mould = &v.moulds[i];
    let axle = rotate(v.orientation, w.local_axle());
    obstacles.contacts(
        origin.translated(w.position),
        mould,
        axle,
        travel,
        &mut |hit| {
            let n = hit.normal;
            let arm = hit.arm;
            let gap = |profile| dot(sub(shape(axle, n, profile), arm), n);
            send(Hit {
                wheel: Some(i),
                f: unit_or(cross(axle, n), flat_forward(n)),
                rim_gap: gap(mould.metal),
                ..Hit::on_solid(w.position, hit, gap(mould.rubber))
            });
        },
    );
}

pub(super) fn wheel_hits(v: &Vehicle, i: usize, g: &impl Road) -> [Option<Hit>; 2] {
    let w = &v.wheels[i];
    WheelQuery {
        g: &Pressed(g, &w.mount.tyre),
        mould: &v.moulds[i],
        c: w.position,
        a: rotate(v.orientation, w.local_axle()),
        id: i,
        relief: w.mount.squeezed(),
    }
    .scan()
}

#[cfg(test)]
thread_local! {
    static ALLOY_EVALS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn invert_both_measured_supports_at_glancing_angles_and_full_collapse() {
        let mut max = (0., 0., 0.);
        let mould = Mould::stock();
        for i in 0..=4096 {
            // Cluster around both axes, particularly the alloy lip.
            let s = i as f64 / 4096.;
            let n = unit_or([s * s, (1. - s) * (1. - s), 0.], Y);
            let r = scale(shape(X, n, mould.rubber), -1.);
            let m = scale(shape(X, n, mould.metal), -1.);
            for level in [
                -1.7, -1., -0.999999, -0.99, -0.7, -0.3, -0.2, -0.01, -1e-8, 0., 0.03, 0.4, 2.,
            ] {
                let p = if level >= 0. {
                    scale(r, 1. + level)
                } else if level < -1. {
                    scale(m, 2. + level)
                } else {
                    add(r, scale(sub(r, m), level))
                };
                let got = mould
                    .meridian_normal(p[1], p[0], Y, X, f64::INFINITY)
                    .expect("unbounded");
                // A tie and a winner must reach the very same solve,
                // including at the lip and inside the compressed rim.
                assert_eq!(mould.meridian_normal(p[1], p[0], Y, X, level), Some(got));
                let err = norm(sub(n, got));
                assert!(err.is_finite());
                if err > max.0 {
                    max = (err, s, level);
                }
                assert!((norm(got) - 1.).abs() < 1e-12);
                // The short way outside says the same.
                if level > 0. && s > 0. && s < 1. {
                    let (gap, short) = mould.outside(X, p).expect("a place outside");
                    assert!(norm(sub(short, got)) < 1e-9, "{s} {level}");
                    assert!((gap - dot(sub(p, r), n)).abs() < 1e-11, "{s} {level}");
                }
            }
        }
        assert!(
            max.0 < 1e-9,
            "worst normal error, parameter and level {max:?}"
        );
    }

    #[test]
    fn outside_meridian_residual_matches_full_section_and_skips_alloy() {
        let mould = Mould::stock();
        for (scale, expect_alloy) in [(1.15, false), (0.7, true)] {
            ALLOY_EVALS.with(|c| c.set(0));
            for i in 1..16 {
                let t = i as f64 / 16.;
                let (s, k) = mould.section(t);
                let (r, a) = (s.rubber[0] * scale, s.rubber[1] * scale);
                let (got, exp) = (mould.residual_at(t, r, a), s.residual(r, a, k));
                assert_eq!(
                    (got.0.to_bits(), got.1.to_bits()),
                    (exp.0.to_bits(), exp.1.to_bits())
                );
            }
            assert_eq!(ALLOY_EVALS.with(std::cell::Cell::get) > 0, expect_alloy);
        }
    }
}
