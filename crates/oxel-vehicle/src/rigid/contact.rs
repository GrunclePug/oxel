//! A wheel is a toroidal tread with a rounded shoulder. The body touches the ground
//! at the points that its build names.
use super::dynamics::*;
use super::geometry::*;
use super::rubber::Rubber;
use super::sizes::*;
use super::step::{BodyNormal, Guide};
use super::*;
use crate::build::{Grips, Tyre};
use oxel_systems::ground::Underside;

fn constraint<const W: usize>(v: &Vehicle, h: &Hit, dir: Vec3, at_hub: bool) -> Row<W> {
    let force = inverse(v.orientation, dir);
    if let Some(i) = h.wheel {
        let w = &v.wheels[i];
        let arm = inverse(v.orientation, sub(h.point, w.position));
        let moment = if at_hub { [0.; 3] } else { cross(arm, force) };
        hub_row(i, w, force, moment)
    } else {
        let arm = inverse(v.orientation, sub(h.point, v.position));
        body_row(force, cross(arm, force))
    }
}

/// Slip angles at which the rider feels the soil shear, rad.
pub(super) const SHEAR: [f64; 3] = [0.07, 0.15, 0.3];

fn is_snow(bed: &Surface) -> bool {
    bed.snow_depth > 0.001 || bed.material == 5
}
/// What a tyre holds on this ground at most and what its rolling takes, both over its
/// load. Where the ground says itself how much shear it bears, that counts instead.
pub(super) fn holds(
    grips: &Grips,
    kind: TyreKind,
    tyre: &Tyre,
    bed: &Surface,
    fill: f64,
) -> [f64; 2] {
    let tread = bite(grips, kind, bed, fill);
    if is_snow(bed) {
        let frozen = ((bed.snow_density - 550.) / 367.).clamp(0., 1.);
        let mu = if kind == TyreKind::Chains {
            grips.chains
        } else {
            (grips.snow - grips.ice * frozen) * tread
        };
        // What pressing it down takes comes on top, from the snow itself.
        return [mu.max(0.), grips.drag[4] + tyre.loss];
    }
    let (mu, rolling) = match bed.material {
        0 => (grips.road - grips.wet * bed.moisture, tyre.loss),
        1 => (grips.gravel, grips.drag[0]),
        2 => (grips.sand, grips.drag[1]),
        4 => (grips.mud, grips.drag[3]),
        _ => (grips.dirt, grips.drag[2]),
    };
    // Somebody may turn up what water or ice takes until nothing is left.
    [(mu * tread).max(0.), rolling]
}
/// Grip relative to the off-road tyre on the same ground, reduced when mud or snow fills
/// the grooves (`fill` in 0..=1).
pub(super) fn bite(grips: &Grips, tyre: TyreKind, bed: &Surface, fill: f64) -> f64 {
    let fill = if tyre == TyreKind::Chains {
        0.
    } else {
        fill.clamp(0., 1.)
    };
    let [road, dry, wet, snow] = grips.kind(tyre);
    if is_snow(bed) {
        return snow * (1. - 0.5 * fill);
    }
    if bed.material == 0 {
        return road * (1. - 0.5 * fill);
    }
    // In dry sand the grains shear first. Even smooth road tyres can
    // mobilise the full strength of the sand (Turnage 1972, TR 3-666).
    let dry = if bed.material == 2 { 1. } else { dry };
    // Clay smears the rubber even while the pores still drain.
    let t = if bed.material == 4 {
        bed.moisture.clamp(0., 1.)
    } else {
        ((bed.moisture - 0.44) / 0.56).clamp(0., 1.)
    };
    let bare = dry + (wet - dry) * t * t * (3. - 2. * t);
    let loss = if bed.material == 4 {
        0.5
    } else {
        0.25 + 0.25 * t
    };
    bare * (1. - loss * fill)
}

fn rotate_frame(n: Vec3, f: Vec3, omega: Vec3, dt: f64) -> (Vec3, Vec3) {
    let speed = norm(omega);
    let angle = dt * speed;
    if angle <= 1e-12 {
        return (n, f);
    }
    let q = turn(scale(omega, 1. / speed), angle);
    let n = rotate(q, n);
    let f = unit_or(sub(f, scale(n, dot(f, n))), f);
    (n, f)
}

struct Patch<const W: usize> {
    hit: Hit,
    /// Obstacle surface velocity along `(n, f, lat)` and symmetric mobility entries
    /// `[k_nn, k_ff, k_ll, k_fl, k_nf, k_nl]`.
    body_v: [f64; 3],
    /// Normal speed of the surface from one pose to the next.
    drift: f64,
    body_k: [f64; 6],
    /// Of the wheel that touches, and nothing of note for the body.
    tyre: Tyre,
    lat: Vec3,
    normal: Constraint<W>,
    track: Option<bed::Track>,
    long: Constraint<W>,
    side: Constraint<W>,
    hub: Constraint<W>,
    compliance: f64,
    rim_limit: f64,
    rolling_normal: Vec3,
    target: f64,
    cross_term: f64,
    /// Speed of the hub along the bed per N s of shear there.
    hub_term: f64,
    grip: f64,
    rolling: f64,
    /// Grip of this tyre on this kind of ground, 1 for the off-road tyre.
    tread: f64,
    /// Rolling resistance in N and depth in m of cover pressed down ahead.
    compaction_n: f64,
    sunk: f64,
    soil: Option<Strength>,
    footing: bed::Footing,
    /// Drag of the bed that the leaning normal of a rut has already charged.
    paid: f64,
    /// Share of that push that goes into the ground, since the hub does not rise.
    /// What it takes beyond the drag, as a share of the load, comes from the size
    /// of the cells and goes back.
    level: f64,
    spared: f64,
    /// Which point of the body it is, if it is one.
    spot: Option<usize>,
    /// How much deeper the rut is under the wheel than ahead of it, m.
    hole: f64,
    reference_pressure: f64,
    reference_width: f64,
    /// Share of the load with grip, the rest being afloat.
    dry: f64,
    /// Normal impulse of the same wheel where else it stands, N s. In a rut a tyre
    /// stands on both shoulders, and the bed under it bears the whole wheel.
    beside: f64,
    initial: [f64; 3],
    /// On hard ground, where the tyre is what gives way.
    rubber: Option<Rubber>,
    /// The load that it stands with, N.
    usual: f64,
    length: f64,
    width: f64,
    /// Middle of the rubber that bears, from the middle of the tyre, m.
    across: f64,
    /// Part of the normal along the axle.
    lean: f64,
    /// Whether the wheel stands on the other side of a rut as well.
    halved: bool,
}

// Footprint of the plate under the side stand, metres. Whoever leaves the road bolts a wide
// one on. The bare shoe of 65 by 45 mm goes 10 cm into dirt, and the bike falls over it.
pub(super) const SHOE_LENGTH: f64 = 0.1;
pub(super) const SHOE_WIDTH: f64 = 0.08;
/// How fast to come out of an overlap already there at the start, m/s.
const REBOUNDS: f64 = 0.3;

impl<const W: usize> Patch<W> {
    fn new(
        v: &Vehicle,
        hit: Hit,
        spot: Option<usize>,
        h: f64,
        m: &Motion<W>,
        incoming: &Row<W>,
        g: &impl Road,
    ) -> Option<Self> {
        let lat = cross(hit.n, hit.f);
        let grips = &v.build.grips;
        let mount = hit.wheel.map(|i| v.wheels[i].mount);
        let tyre = mount.map_or(pickup::TYRE, |m| m.tyre);
        let (radius, wide) = (tyre.radius, tyre.width);
        // A turn about the stem sweeps the contact back under
        // the rider. The rolling resistance acts at the hub instead.
        let (hub, patch) = match hit.wheel.and_then(|i| v.fork_motion(i)) {
            Some([sweep, turn]) => {
                let hub = rotate(v.orientation, sweep);
                let arm = sub(hit.point, v.wheels[0].position);
                (hub, add(hub, cross(rotate(v.orientation, turn), arm)))
            }
            None => ([0.; 3], [0.; 3]),
        };
        let row = constraint(v, &hit, hit.n, false);
        let body_v = [
            dot(hit.body_vel, hit.n),
            dot(hit.body_vel, hit.f),
            dot(hit.body_vel, lat),
        ];
        let mob = |a: Vec3, b: Vec3| {
            dot(
                a,
                [
                    dot(hit.body_mob[0], b),
                    dot(hit.body_mob[1], b),
                    dot(hit.body_mob[2], b),
                ],
            )
        };
        let body_k = [
            mob(hit.n, hit.n),
            mob(hit.f, hit.f),
            mob(lat, lat),
            mob(hit.f, lat),
            mob(hit.n, hit.f),
            mob(hit.n, lat),
        ];
        let swept = dot(patch, hit.n);
        let drift = dot(hit.body_drift, hit.n);
        if hit.gap > 0. && hit.gap + h * (product(&row, &m.q) + swept - body_v[0].max(drift)) > 0. {
            return None;
        }
        let mut normal = Constraint::new(m, row);
        let mut rolling_hub = Constraint::new(m, constraint(v, &hit, hit.f, true));
        let mut long = Constraint::new(m, constraint(v, &hit, hit.f, false));
        let mut side = Constraint::new(m, constraint(v, &hit, lat, false));
        normal.prescribed = swept;
        rolling_hub.prescribed = dot(hub, hit.f);
        long.prescribed = dot(patch, hit.f);
        side.prescribed = dot(patch, lat);
        let cross_term = product(&long.row, &side.delta);
        let wheel = hit.wheel.is_some();
        // The first half of the drift can already have closed some of
        // the gap. Recover that distance by the next midpoint. A rescue
        // or an old save may have started us deeper inside the surface.
        let closed = 0.5 * (drift - normal.at(incoming)).max(0.);
        let recover = |gap: f64| (-gap / h).min(closed + REBOUNDS);
        // The unforced interval up to the next contact evaluation
        // includes the suspension force. Project its average velocity
        // along the contact normal when predicting rim closure.
        let rim_limit = hit.wheel.map_or(f64::NEG_INFINITY, |i| {
            let w = &v.wheels[i];
            let a = if !v.hangs(i) || v.carriage.is_some() {
                0.
            } else {
                v.pushes::<W>()[i] * normal.row.guide[i] / w.mass()
            };
            let limit = if hit.body.is_some() {
                recover(hit.rim_gap)
            } else {
                -hit.rim_gap.max(0.) / h
            };
            limit - 0.5 * h * a.min(0.)
        });
        let shoe = !wheel && spot.is_none() && !hit.solid;
        let frame = spot
            .filter(|_| v.stance.is_some())
            .and_then(crate::fleet::motorcycle_guard);
        // A chassis query only needs the height, slope and snow. Once
        // a guard actually touches, sample the mineral bed as well. Its
        // strength sets the depth of the furrow under the sliding frame.
        let bearing = if frame.is_some() {
            g.sample(hit.point[0], hit.point[2])
        } else {
            hit.bed
        };
        let [length, width] = if wheel {
            [0., wide]
        } else if shoe {
            [SHOE_LENGTH, SHOE_WIDTH]
        } else {
            frame.unwrap_or([0.16; 2])
        };
        // Backward Euler spring and damper. Positive advance is speculative
        // and cannot push the body before it reaches the surface.
        let depth = (-hit.gap).max(0.);
        let (target, compliance) = match mount {
            None if (shoe || frame.is_some())
                && !is_snow(&bearing)
                && bearing.soil_depth > depth =>
            {
                // The shoe and the guards can dig in. Linearize the pressure
                // law around the load carried by one of two or three contacts.
                let support = 0.4 * v.mass() * g.gravity();
                let [x, _, z] = hit.point;
                let sink = oxel_systems::person::boot::sink(
                    g,
                    bearing,
                    x,
                    z,
                    support / (width * length),
                    width,
                );
                if sink > 0. {
                    let k = support / sink;
                    let damping = 1.4 * (k / normal.k).sqrt();
                    let d = damping + h * k;
                    (k * depth / d - hit.gap.max(0.) / h, 1. / (h * d))
                } else {
                    (-hit.gap.max(0.) / h, 0.)
                }
            }
            None if hit.solid => (recover(hit.gap), 0.),
            None => (-hit.gap.max(0.) / h, 0.),
            // A face already inside the rim has not done the work of
            // compressing a tyre that far. Bear on the metal until clear.
            Some(_) if hit.body.is_some() && hit.rim_gap < -h * closed => {
                (recover(hit.rim_gap), 0.)
            }
            Some(mount) => {
                let k = tyre.stiffness;
                let damping = 2. * (k * mount.mass).sqrt() * tyre.damping;
                let d = damping + h * k;
                // Free travel consumes part of the closure before the
                // dashpot touches. The tyre retains its finite stiffness
                // when the midpoint lies just above the surface.
                (k * depth / d - hit.gap.max(0.) / h, 1. / (h * d))
            }
        };
        let lean = hit.wheel.map_or(0., |i| {
            dot(hit.n, rotate(v.orientation, v.wheels[i].local_axle()))
        });
        let on_snow = is_snow(&hit.bed);
        // A chassis support receives the impulse of a rigid stop. Its peak
        // pressure is no measure of how deep it went into loose ground.
        // Pass the vertical part of its inward sweep, including any initial
        // overlap, to the soil contact just as the tyre supplies its shape.
        let mut sunk = if wheel {
            0.
        } else {
            let closing = (-normal.at(incoming)).max(0.);
            (h * closing - hit.gap).max(0.) * hit.n[1].max(0.)
        };
        // Collapsible cover is pressed down ahead of the tyre, where its
        // front meets the surface. The work done there is the resistance.
        let mut compaction_n = 0.;
        // A wheel at rest looks ahead of the truck, or the last bit of its speed would
        // choose between two places in every step.
        let speed = rolling_hub.speed(m);
        let going = (rolling_hub.at(incoming).abs() / REST).min(1.);
        let ahead = if going < 1. {
            radius
        } else {
            radius.copysign(speed)
        };
        let ahead = add(hit.point, scale(hit.f, ahead));
        if wheel && on_snow {
            let [x, _, z] = ahead;
            let presses = tyre.pressing(g.gravity());
            sunk = g.height(x, z) - g.loaded(x, z, presses, wide);
            compaction_n = g.loading(x, z, presses, wide) * wide;
        }
        let fill = hit.wheel.map_or(0., |i| v.wheels[i].coverage);
        let tread = if wheel {
            bite(grips, v.tyre, &hit.bed, fill)
        } else {
            1.
        };
        let [mut grip, rolling] = if wheel {
            holds(grips, v.tyre, &tyre, &hit.bed, fill)
        } else {
            [v.build.body.slides[usize::from(on_snow)], 0.]
        };
        if let Some(mu) = hit.friction {
            grip = grip.min(mu);
        }
        let (mut paid, mut hole, mut level) = (0., 0., 0.);
        let soft = wheel && !on_snow && hit.bed.material != 0;
        if soft {
            // Without a way to go there is no edge ahead of it.
            paid = resting_on_lip(&hit, g, speed, radius) * going;
            let lost = (paid * hit.n[1] * rolling_hub.at(incoming)).abs();
            if lost > 0. {
                level = (-normal.at(incoming) / lost).clamp(0., 1.);
            }
        }
        let track = soft
            .then(|| {
                // The ground that the wheel comes to, not yet pressed by it, or at
                // the end of the bed what is under it.
                let bed = [ahead, hit.point]
                    .into_iter()
                    .find_map(|p| g.bed(p[0], p[2], wide))?;
                hole = g.rut(hit.point[0], hit.point[2]) - bed.rut;
                Some(bed::Track::new(bed, speed, &tyre))
            })
            .flatten();
        let initial = [
            long.at(incoming),
            side.at(incoming),
            rolling_hub.at(incoming),
        ];
        let hub_term = product(&rolling_hub.row, &long.delta);
        // Soil and snow give way before the tyre bends much.
        let rubber = hit
            .wheel
            .filter(|_| grips.compliant && !soft && !on_snow)
            .map(|i| {
                let rolls = speed - long.speed(m);
                Rubber::new(&tyre, v.wheels[i].bent, rolls, lean, [g.gravity(), h])
            });
        Some(Self {
            rubber,
            usual: mount.map_or(1., |m| m.load()),
            initial,
            reference_pressure: -1.,
            reference_width: -1.,
            beside: 0.,
            dry: 1. - hit.wheel.map_or(0., |i| v.wheels[i].afloat),
            body_v,
            drift,
            body_k,
            hit,
            tyre,
            track,
            footing: bed::Footing::default(),
            paid,
            level,
            spared: 0.,
            spot,
            hole,
            hub_term,
            lat,
            normal,
            long,
            side,
            hub: rolling_hub,
            compliance,
            rim_limit,
            rolling_normal: inverse(v.orientation, hit.n),
            target,
            cross_term,
            grip,
            rolling,
            tread,
            compaction_n,
            sunk,
            soil: None,
            length,
            width,
            across: 0.,
            lean,
            halved: false,
        })
    }
    fn solve(&mut self, m: &mut Motion<W>, guides: &mut [Guide<W>; W], g: &impl Road, h: f64) {
        #[cfg(feature = "work")]
        crate::work::PATCH_STEPS.add(1);
        let Tyre {
            radius,
            width,
            stiffness,
            loss,
            ..
        } = self.tyre;
        if let Some(i) = self.hit.wheel {
            // Advancing the slider while the chassis rotates sweeps
            // the rim through the road by 2 ω × d × s' in acceleration.
            // Use the current iterate of the post-impact slider speed.
            let [_, _, _, a, b, c] = m.q.body;
            let swept = cross([a, b, c], guides[i].way);
            let transverse = dot(self.rolling_normal, swept) * guides[i].rate(m);
            let after_shear = |speed: f64| {
                speed
                    - self.body_k[4] * (self.long.impulse + self.hub.impulse)
                    - self.body_k[5] * self.side.impulse
            };
            guides[i].contact(
                m,
                &mut self.normal,
                self.target,
                self.compliance,
                BodyNormal {
                    vn: after_shear(self.body_v[0]),
                    drift: after_shear(self.drift),
                    extra_k: self.body_k[0],
                },
                self.rim_limit - h * transverse.min(0.),
            );
        } else if self.hit.solid {
            let vn = self.drift
                - self.body_k[4] * self.long.impulse
                - self.body_k[5] * self.side.impulse;
            self.normal
                .project(m, self.target + vn, self.body_k[0], 0., f64::INFINITY);
        } else {
            // The spring holds what rests on it, and what sank in too deep comes up slowly.
            let most = if self.target > REBOUNDS {
                let spare = (REBOUNDS - self.normal.speed(m)) / self.normal.k;
                (self.normal.impulse + spare).max(0.)
            } else {
                f64::INFINITY
            };
            self.normal
                .project(m, self.target, self.compliance, 0., most);
        }
        let j = self.normal.impulse;
        if self.hit.wheel.is_some() && j > 0. {
            // Normal load changes during coupling to the suspension. Use the
            // solved reaction in both the footprint and the shear bound.
            let load = j / h;
            let deflection = (-self.hit.gap)
                .max(load / stiffness)
                .min(self.tyre.deepest());
            self.length = 2. * (deflection * (2. * radius - deflection)).sqrt();
            // Soft ground closes around the tyre as far as it gives way.
            let gives = match self.track {
                Some(_) => self.footing.sinkage + self.footing.dragged,
                None => self.soil.map_or(self.sunk, |s| s.sinkage),
            };
            [self.across, self.width] = strip(&self.tyre, self.lean, deflection + gives);
            if self.halved {
                // Split the tread by normal-load share so a grazing second
                // rut-wall contact cannot halve the dominant patch's width.
                let share = j / (j + self.beside);
                [self.across, self.width] =
                    split_strip([self.across, self.width], self.lean, share);
            }
            // Only the dry share of the load bears on soft ground; the rest
            // rides on the planing water wedge, matching the tracked bed below.
            let pressure = (load * self.dry) / (self.length * self.width).max(f64::MIN_POSITIVE);
            if self.hit.bed.material != 0
                && self.hit.bed.snow_depth <= 0.001
                && self.hit.bed.material != 5
                && self.track.is_none()
                && ((self.reference_pressure - pressure).abs() > 1e-6 * pressure
                    || (self.reference_width - self.width).abs() > 1e-6 * self.width)
            {
                self.reference_pressure = pressure;
                self.reference_width = self.width;
                self.soil = g.strength(self.hit.point[0], self.hit.point[2], pressure, self.width);
                if let Some(s) = self.soil {
                    self.grip = (s.shear_pa / pressure.max(1.)).clamp(0., 1.5) * self.tread;
                    // The law divides by the strip width for the length of the
                    // patch, which does not shrink with the strip and is at least
                    // Bekker's parabolic front-arc support length.
                    let z = s.sinkage.min(radius);
                    let cap = if s.sinkage > radius {
                        radius / s.sinkage
                    } else {
                        1.
                    };
                    let length = ((2. / 3.) * (z * (2. * radius - z)).sqrt()).max(width);
                    self.resist(s.rolling * self.width * cap / length * self.dry, loss);
                }
            }
        }
        let hub = self.hub.speed(m);
        if let Some(track) = &mut self.track {
            let slip = [self.long.speed(m), self.side.speed(m)];
            let [digs, _, braked] = slipping(hub, slip);
            let load = (j + self.beside) * self.dry / h;
            self.footing = track.partly_braked(load, digs, braked);
            let drives = hub.abs() < (hub - slip[0]).abs();
            let drag = self.footing.resistance(self.hole, drives);
            self.resist(drag * self.dry, loss);
        }
        // Coupled maximum-dissipation disc at the current normal load.
        let obs_vf_other = self.body_v[1]
            - self.body_k[4] * self.normal.impulse
            - self.body_k[1] * self.hub.impulse;
        let obs_vl_other = self.body_v[2]
            - self.body_k[5] * self.normal.impulse
            - self.body_k[3] * self.hub.impulse;
        let a = self.long.k + self.body_k[1];
        let b = self.cross_term + self.body_k[3];
        let d = self.side.k + self.body_k[2];
        let u = self.long.speed(m)
            - self.long.k * self.long.impulse
            - self.cross_term * self.side.impulse
            - obs_vf_other;
        let v = self.side.speed(m)
            - self.side.k * self.side.impulse
            - self.cross_term * self.long.impulse
            - obs_vl_other;
        // Shear that the bed gives at this speed of the tread over it. Firm ground
        // gives all of it at any speed. Soil gives it by and by, as it is moved
        // along, and a wheel that leaves it soon moves it less.
        let hub = self.hub.speed(m) - self.hub_term * self.long.impulse;
        let (mut grip, tread, hub_term) = (self.grip, self.tread, self.hub_term);
        let borne = j * self.dry;
        let (mut a, mut d, mut u, mut v) = (a, d, u, v);
        if let Some(rubber) = &self.rubber {
            // It is the pressure that tires the rubber, so what floats counts as well. Below
            // half of its load it gains no more.
            grip *= (self.usual / (j / h).max(0.5 * self.usual)).powf(self.tyre.tires);
            let [soft, slips] = rubber.gives(borne / h, h);
            (a, d, u, v) = (a + soft[0], d + soft[1], u + slips[0], v + slips[1]);
        }
        let whole = (j + self.beside) * self.dry / h;
        let track = &mut self.track;
        let mut cap = |impulse: [f64; 2], slip: [f64; 2]| match track {
            Some(track) => {
                let [_, slip, braked] = slipping(hub + hub_term * impulse[0], slip);
                track.partly_braked(whole, slip, braked).grip * tread * borne
            }
            None => grip * borne,
        };
        let brake = self
            .hit
            .wheel
            .map(|i| &mut guides[i])
            .filter(|g| g.brake > 0.);
        let result = if let Some(g) = brake {
            // Eliminate the static brake in the same two-dimensional
            // projection. Iterating tyre then brake separately converges
            // at the reflected body-to-rotor mass ratio on a steep hill.
            let [lo, hi] = g.brake_range();
            let hold = g.hold;
            let shaft = &mut g.shaft;
            let e = product(&self.long.row, &shaft.delta);
            let f = product(&self.side.row, &shaft.delta);
            let k = shaft.k;
            let u = u - e * shaft.impulse;
            let v = v - f * shaft.impulse;
            let z = shaft.speed(m)
                - hold
                - k * shaft.impulse
                - e * self.long.impulse
                - f * self.side.impulse;
            let stick = friction(
                [a - e * e / k, b - e * f / k, d - f * f / k],
                [u - e * z / k, v - f * z / k],
                &mut cap,
            );
            let full = -(z + e * stick[0] + f * stick[1]) / k;
            let limited = full.clamp(lo, hi);
            shaft.set(m, limited);
            if full == limited {
                stick
            } else {
                friction([a, b, d], [u + e * limited, v + f * limited], &mut cap)
            }
        } else {
            friction([a, b, d], [u, v], &mut cap)
        };
        self.long.set(m, result[0]);
        self.side.set(m, result[1]);
        let obs_vf =
            obs_vf_other - self.body_k[1] * self.long.impulse - self.body_k[3] * self.side.impulse;
        let obs_vl =
            obs_vl_other - self.body_k[3] * self.long.impulse - self.body_k[2] * self.side.impulse;
        let slip = [self.long.speed(m) - obs_vf, self.side.speed(m) - obs_vl];
        if let Some(rubber) = &mut self.rubber {
            rubber.bends(slip, grip, h);
        }
        // The drag comes last. A wheel at rest is then held by its grip, and the two
        // do not push against each other.
        if self.rolling > 0. || self.compaction_n > 0. || self.hub.impulse != 0. {
            // An unloaded tyre does not press the cover down.
            let limit = self.rolling * j + (self.compaction_n * h).min(j);
            let back = self.spared * j * hub.signum();
            let obs_vf_hub = self.body_v[1]
                - self.body_k[4] * self.normal.impulse
                - self.body_k[1] * self.long.impulse
                - self.body_k[3] * self.side.impulse;
            self.hub
                .project(m, obs_vf_hub, self.body_k[1], back - limit, back + limit);
        }
    }
    /// Take this drag of the ground over the load, less what the wall of the wheel's
    /// own rut already holds it back with.
    fn resist(&mut self, drag: f64, loss: f64) {
        self.rolling = (drag - self.paid).max(0.) + loss;
        self.spared = (self.paid * self.level - drag).max(0.);
    }
    fn send(
        &mut self,
        m: &Motion<W>,
        v: &mut Vehicle,
        g: &mut impl Road,
        h: f64,
        reports: &mut [WheelReport; W],
    ) {
        let load = self.normal.impulse / h;
        let hit = &self.hit;
        if load <= 0. {
            if self.hit.solid
                && hit.gap < 0.
                && let Some(i) = hit.wheel
            {
                let report = &mut reports[i];
                let patches = &mut v.wheels[i].patches;
                let compression = (-hit.gap).min(self.tyre.deepest());
                let (surface_normal, surface_forward) =
                    rotate_frame(hit.n, hit.f, hit.body_spin, 0.5 * h);
                let cut = PatchPlane {
                    point: add(hit.point, scale(hit.body_drift, 0.5 * h)),
                    normal: surface_normal,
                    forward: surface_forward,
                    compression,
                    ..Default::default()
                };
                if patches[0].load == 0. && patches[0].compression == 0. {
                    // Rebound can unload the dashpot before the last of the
                    // rubber has cleared the edge. Keep the cut with no force.
                    patches[0] = cut;
                    report.first_solid = true;
                } else if !report.second_solid
                    || (patches[1].load == 0. && patches[1].compression < compression)
                {
                    patches[1] = cut;
                    report.second_solid = true;
                }
            }
            return;
        }
        let hub_ns = self.hub.impulse;
        let long = self.long.impulse + hub_ns;
        let lateral = self.side.impulse;
        let obs_vf = self.body_v[1]
            - self.body_k[4] * self.normal.impulse
            - self.body_k[1] * long
            - self.body_k[3] * lateral;
        let obs_vl = self.body_v[2]
            - self.body_k[5] * self.normal.impulse
            - self.body_k[3] * long
            - self.body_k[2] * lateral;
        let hub = self.hub.speed(m) - obs_vf;
        let side = self.side.speed(m) - obs_vl;
        let tread = self.hub.speed(m) - self.long.speed(m);
        let slip_speed = tread - hub;
        let slip = slip_speed / hub.abs().max(tread.abs()).max(0.01);
        let impulse = add(
            add(scale(hit.n, -self.normal.impulse), scale(hit.f, -long)),
            scale(self.lat, -lateral),
        );
        let mut moment = [0.; 3];
        let target_sinkage = self.track.map(|_| self.footing.first);
        let sinkage = match self.track {
            Some(_) => self.footing.sinkage + self.footing.dragged,
            None => self.soil.map_or(self.sunk, |s| s.sinkage),
        };
        let length = self.length.max(1e-5);
        let pressure = load / (length * self.width);
        let body_dw = if self.hit.solid
            && let Some(body) = hit.body
            && let Some((origin, obstacles)) = g.obstacles()
        {
            obstacles.push(body, origin.translated(hit.point), hit.n, impulse)
        } else {
            [0.; 3]
        };
        let (surface_point, surface_normal, surface_forward) = if hit.body.is_some() {
            let dv = [
                dot(hit.body_mob[0], impulse),
                dot(hit.body_mob[1], impulse),
                dot(hit.body_mob[2], impulse),
            ];
            let (n, f) = rotate_frame(hit.n, hit.f, add(hit.body_spin, body_dw), 0.5 * h);
            (
                add(hit.point, scale(add(hit.body_drift, dv), 0.5 * h)),
                n,
                f,
            )
        } else {
            (hit.point, hit.n, hit.f)
        };
        if let Some(i) = hit.wheel {
            let w = &mut v.wheels[i];
            w.grounded = true;
            w.normal_load += load;
            let report = &mut reports[i];
            report.shear = add(
                report.shear,
                add(scale(hit.f, long), scale(self.lat, lateral)),
            );
            let plane = PatchPlane {
                point: surface_point,
                normal: surface_normal,
                forward: surface_forward,
                length,
                width: self.width,
                centre_offset: 0.,
                compression: (-hit.gap).clamp(0., self.tyre.deepest()),
                load,
            };
            if load > report.load {
                if self.hit.solid || report.first_solid || !report.second_solid {
                    w.patches[1] = w.patches[0];
                    report.second_solid = report.first_solid;
                }
                w.patches[0] = plane;
                report.first_solid = self.hit.solid;
                report.load = load;
                report.forward = hit.f;
                // A rider feels the bed build up side force as a lug
                // moves through it. Read the same slip curve we just solved,
                // at the loads on the two tyres, before discarding the patch.
                if let Some(s) = v.stance.as_deref_mut()
                    && let Some(soil) = s.soil.get_mut(i)
                {
                    *soil = Some(if let Some(track) = self.track.as_mut() {
                        let held = (load + self.beside / h) * self.dry;
                        SHEAR.map(|slip| track.footing(held, slip).grip * self.tread * self.dry)
                    } else {
                        // No yield of the bed. The patch has a single friction
                        // limit and any compliance is in the tyre itself.
                        [self.grip * self.dry; 3]
                    });
                }
                w.deflection = plane.compression;
                w.normal = hit.n;
                w.point = hit.point;
                w.slip = slip;
                w.patch_speed = PatchSpeed {
                    hub,
                    slip: slip_speed,
                    lateral: side,
                };
                w.sinkage = sinkage;
                w.length = length;
                w.width = self.tyre.width;
                w.bent = self.rubber.map_or([0.; 2], |r| r.bent());
                w.pressure = pressure;
                w.material = hit.bed.material;
                w.moisture = hit.bed.moisture;
            } else if self.hit.solid {
                if !report.second_solid || load > w.patches[1].load {
                    w.patches[1] = plane;
                    report.second_solid = true;
                }
            } else if !report.second_solid && load > w.patches[1].load {
                w.patches[1] = plane;
            }
            let arm = sub(hit.point, w.position);
            let axle = rotate(v.orientation, w.local_axle());
            // The circumferential row is hub minus tread. Its force
            // pair has zero resultant and this residual bed moment.
            moment = cross(arm, scale(hit.f, hub_ns));
            w.torque += dot(axle, add(cross(arm, impulse), moment)) / h;
        } else if self.spot.is_some() || self.hit.solid {
            v.chassis_grounded = true;
        } else if let Some(s) = v.stance.as_deref_mut() {
            s.stand.load = load;
        }
        if self.hit.solid {
            return;
        }
        // The impulse acts over a velocity change. Midpoint work
        // includes a stop, where the terminal velocity alone is zero.
        let [u0, v0, hub0] = self.initial;
        let work = (-0.5
            * (self.long.impulse * (u0 + self.long.speed(m))
                + lateral * (v0 + side)
                + hub_ns * (hub0 + hub)))
            .max(0.);
        // Keep the residual couple, so that the wrench about the hub is unchanged.
        let mut point = hit.point;
        if let Some(i) = hit.wheel {
            // Across, it goes from where the shapes touch to the middle of the
            // strip that bears.
            let axle = rotate(v.orientation, v.wheels[i].local_axle());
            let witness = dot(axle, sub(hit.point, v.wheels[i].position));
            let radial = (1. - self.lean * self.lean).max(1e-6).sqrt();
            point = add(point, scale(self.lat, (self.across - witness) / radial));
        }
        moment = sub(moment, cross(sub(point, hit.point), impulse));
        let contact = Contact {
            wheel: hit.wheel.map(|i| v.first + i),
            point,
            normal: hit.n,
            forward: hit.f,
            impulse,
            moment,
            normal_load: load,
            pressure,
            slip_speed,
            lateral_speed: side,
            length,
            width: self.width,
            dt: h,
            sinkage,
            target_sinkage,
            work,
            hub_speed: hub,
        };
        let Some(i) = hit.wheel else {
            if self.spot.is_none() {
                let contact = Contact {
                    wheel: v.first.checked_add(v.wheels.len() + 4),
                    point: sub(point, scale(hit.n, sinkage)),
                    sinkage: sinkage + (hit.bed.height - point[1]).max(0.),
                    // The mean over the step, as below: it can stop inside it.
                    slip_speed: 0.5 * (hub0 + hub),
                    lateral_speed: 0.5 * (v0 + side),
                    ..contact
                };
                return g.apply_shape(contact, &Underside::block(length, self.width));
            }
            if v.stance.is_some() {
                // This is a sliding shape. It travels with the frame.
                // Wheel slip instead reports the opposite relative speed
                // of the tread passing through a contact patch.
                // Use the same mean velocity as the friction work,
                // including a slide that stops inside this step.
                let shift = scale(hit.n, sinkage);
                let scrape = Contact {
                    point: sub(point, shift),
                    moment: add(moment, cross(shift, impulse)),
                    slip_speed: 0.5 * (hub0 + hub),
                    lateral_speed: 0.5 * (v0 + side),
                    ..contact
                };
                return g.apply_shape(scrape, &Underside::block(length, self.width));
            }
            return g.apply(contact);
        };
        let w = &v.wheels[i];
        let down = inverse(w.orientation, sub(point, w.position));
        let rolling = Rolling {
            tyre: v.tyre,
            on_snow: is_snow(&hit.bed),
            size: self.tyre,
            hub: w.position,
            axle: rotate(v.orientation, w.local_axle()),
            across: self.across,
            slip,
            tread_speed: tread,
            rut: self.track.map_or(0., |track| track.bed().rut),
            dragged: self.footing.dragged,
            coverage: w.coverage,
            patch_angle: (-down[2]).atan2(-down[1]),
        };
        g.roll(contact, rolling, Some(v.tread(i)));
    }
}

/// A kerb and the road can share the load. Sum shear in world space
/// before expressing it in the tangent frame of the dominant patch.
#[derive(Clone, Copy, Default)]
struct WheelReport {
    load: f64,
    forward: Vec3,
    shear: Vec3,
    first_solid: bool,
    second_solid: bool,
}

pub(super) struct Contacts<const W: usize>(Vec<Patch<W>>);
impl<const W: usize> Contacts<W> {
    pub fn build(v: &Vehicle, m: &Motion<W>, incoming: &Row<W>, g: &impl Road, h: f64) -> Self {
        let mut patches = Vec::with_capacity(2 * W + 4);
        let bench = v.carriage.is_some();
        let wheels: [[_; 2]; W] = g.wheels(|g, i| {
            let w = &v.wheels[i];
            let clear = || {
                let [x, y, z, a, b, c] = m.q.body;
                let tyre = &w.mount.tyre;
                // The furthest rubber plus a whole step of hub and
                // suspension motion. Spin cannot extend the envelope.
                let reach = tyre.radius.hypot(0.5 * tyre.width);
                let speed = norm([x, y, z])
                    + m.q.guide[i].abs()
                    + norm([a, b, c]) * (norm(w.local_position()) + reach);
                g.in_air(w.position, reach + h * speed)
            };
            let hits = if (bench && i > 0) || (!w.grounded && clear()) {
                [None; 2]
            } else {
                wheel_hits(v, i, g)
            };
            hits.map(|hit| Patch::new(v, hit?, None, h, m, incoming, g))
        });
        patches.extend(wheels.into_iter().flatten().flatten());
        for k in 1..patches.len() {
            let [a, b] = [k - 1, k].map(|i| &patches[i]);
            if a.hit.wheel == b.hit.wheel && a.lean * b.lean < 0. {
                patches[k - 1].halved = true;
                patches[k].halved = true;
            }
        }
        if g.obstacles().is_some() {
            for (i, w) in v.wheels.iter().enumerate().take(if bench { 1 } else { W }) {
                let travel = h * (norm(w.velocity) + g.gravity() * h);
                solid_hits(v, i, travel, g, |hit| {
                    let Some(p) = Patch::new(v, hit, None, h, m, incoming, g) else {
                        return;
                    };
                    // Adjacent convex pieces may describe the same face. The
                    // outermost one carries this strip of rubber only once.
                    if let Some(other) = patches
                        .iter_mut()
                        .find(|q| q.hit.wheel == Some(i) && dot(q.hit.n, hit.n) > 1. - 1e-6)
                    {
                        if hit.gap < other.hit.gap {
                            *other = p;
                        }
                    } else {
                        patches.push(p);
                    }
                });
            }
        }
        if bench {
            return Self(patches);
        }
        if let Some((origin, solids)) = g.obstacles() {
            let at = origin.translated(v.position);
            let empty = v.stance.as_ref().is_some_and(|s| s.body.empty);
            let shell = v.build.shell(empty);
            let sweep = norm(v.angular_velocity) * v.build.reach();
            let travel = h * (norm(v.velocity) + sweep + g.gravity() * h);
            solids.hull(at, v.orientation, shell, travel, &mut |solid, gap| {
                let hit = Hit::on_solid(v.position, solid, gap);
                patches.extend(Patch::new(v, hit, None, h, m, incoming, g));
            });
        }
        let chassis = v
            .build
            .body
            .points
            .iter()
            .enumerate()
            .map(|(k, &at)| (Some(k), add(v.position, rotate(v.orientation, at))));
        let shoe = v.stand_shoe().map(|p| (None, p));
        for (spot, p) in chassis.chain(shoe) {
            let bed = if spot.is_some() {
                g.chassis(p[0], p[2])
            } else {
                g.sample(p[0], p[2])
            };
            let n = normal(bed);
            // Fresh snow gives way *before* providing support. A spring
            // measured from its untouched top would hold a shoe in mid-air.
            let floor = if spot.is_none() && is_snow(&bed) {
                let pressure = 0.4 * v.mass() * g.gravity() / (SHOE_WIDTH * SHOE_LENGTH);
                g.loaded(p[0], p[2], pressure, SHOE_WIDTH)
            } else {
                bed.height
            };
            let gap = (p[1] - floor) * n[1];
            let hit = Hit {
                wheel: None,
                rim_gap: f64::INFINITY,
                bed,
                point: sub(p, scale(n, gap)),
                n,
                f: if v.stance.is_some() {
                    let ahead = v.forward();
                    unit_or(sub(ahead, scale(n, dot(n, ahead))), flat_forward(n))
                } else {
                    flat_forward(n)
                },
                gap,
                solid: false,
                body: None,
                body_vel: [0.; 3],
                body_drift: [0.; 3],
                body_spin: [0.; 3],
                body_mob: [[0.; 3]; 3],
                friction: None,
            };
            patches.extend(Patch::new(v, hit, spot, h, m, incoming, g));
        }
        Self(patches)
    }
    /// Begin with what each place bore in the last step. The solver finds the rest in a
    /// few passes, and what lies still stays where it is.
    pub fn recall(&mut self, m: &mut Motion<W>, v: &Vehicle, h: f64) {
        for p in &mut self.0 {
            let Some(spot) = p.spot else { continue };
            let [normal, long, side] = v.leans[spot].map(|force| force * h);
            p.normal.set(m, normal);
            p.long.set(m, long);
            p.side.set(m, side);
        }
    }
    pub fn bottoming(&self, h: f64, m: &Motion<W>) -> bool {
        self.0.iter().any(|p| {
            let obs_vn = p.drift
                - p.body_k[0] * p.normal.impulse
                - p.body_k[4] * (p.long.impulse + p.hub.impulse)
                - p.body_k[5] * p.side.impulse;
            p.hit.rim_gap <= h * (p.normal.speed(m) - obs_vn).abs() + 0.005
        })
    }
    /// Whether wheels stand in ground that gives way, and lean on what is left of it.
    pub fn in_ruts(&self) -> bool {
        self.0.iter().any(|p| p.track.is_some())
    }
    pub fn supported(&self, i: usize) -> bool {
        self.0.iter().any(|p| p.hit.wheel == Some(i))
    }
    pub fn solve(
        &mut self,
        m: &mut Motion<W>,
        guides: &mut [Guide<W>; W],
        reverse: bool,
        g: &impl Road,
        h: f64,
    ) {
        let patches = self.0.len();
        for k in 0..patches {
            let k = if reverse { patches - 1 - k } else { k };
            let wheel = self.0[k].hit.wheel;
            let load = |i: usize, p: &Patch<W>| {
                let same = i != k && wheel.is_some() && p.hit.wheel == wheel;
                if same { p.normal.impulse } else { 0. }
            };
            let beside = self.0.iter().enumerate().map(|(i, p)| load(i, p)).sum();
            self.0[k].beside = beside;
            self.0[k].solve(m, guides, g, h);
        }
    }
    pub fn send(&mut self, m: &Motion<W>, v: &mut Vehicle, g: &mut impl Road, h: f64) {
        v.chassis_grounded = false;
        if let Some(s) = v.stance.as_deref_mut() {
            s.stand.load = 0.;
            s.soil = [None; 2];
        }
        for w in &mut v.wheels {
            w.patches = [PatchPlane::default(); 2];
            w.grounded = false;
            w.normal_load = 0.;
            w.deflection = 0.;
            w.tractive_force = 0.;
            w.lateral_force = 0.;
            w.slip = 0.;
            w.patch_speed = PatchSpeed::default();
            w.bent = [0.; 2];
            w.sinkage = 0.;
            w.length = 0.;
            w.pressure = 0.;
            w.torque = 0.;
        }
        let mut reports = [WheelReport::default(); W];
        v.leans.fill([0.; 3]);
        g.contacts(v, |v, g| {
            for p in &mut self.0 {
                if let Some(spot) = p.spot {
                    v.leans[spot] = [&p.normal, &p.long, &p.side].map(|c| c.impulse / h);
                }
                p.send(m, v, g, h, &mut reports);
            }
        });
        for (w, report) in v.wheels.iter_mut().zip(reports) {
            w.tractive_force = dot(report.shear, report.forward) / h;
            w.lateral_force = dot(report.shear, cross(w.normal, report.forward)) / h;
        }
    }
}

/// Partition a tyre contact strip across two opposing rut walls by normal-load
/// `share` in `(0, 1]`. At equal load (`share = 0.5`) each wall keeps its own
/// side of the centreline; as `share -> 1` the dominant wall smoothly reclaims
/// the full strip. The lightly loaded wall (`share <= 0.5`) stays on its own
/// half so its nominal pressure tends to zero with its load rather than
/// diverging as `load^(-1/2)`.
fn split_strip([across, width]: [f64; 2], lean: f64, share: f64) -> [f64; 2] {
    let end = across.abs() + 0.5 * width;
    let lo = across.abs() - 0.5 * width;
    let half = lo.max(0.);
    let reclaim = (2. * share - 1.).clamp(0., 1.);
    let start = half + reclaim * (lo - half);
    [0.5 * (start + end) * -lean.signum(), end - start]
}

/// Speed in m/s below which a wheel is at rest, all but the noise of the solver.
pub(super) const REST: f64 = 0.01;

/// Slip of a wheel whose hub moves along the bed at this speed and its tread over
/// the bed at `over`, in m/s: what digs and holds the wheel back, and what the bed
/// grips it with, and the share of it that is a brake's. Below `REST` the ratio of
/// the two speeds turns into the noise of a wheel at rest. That one digs no more and
/// has the full strength of the bed.
fn slipping(hub: f64, over: [f64; 2]) -> [f64; 3] {
    let pace = hub.abs().max((hub - over[0]).abs());
    let slip = over[0].hypot(over[1]) / pace.max(f64::MIN_POSITIVE);
    let moving = (pace / REST).min(1.);
    let going = (pace.max(over[1].abs()) / REST).min(1.);
    // It is a share of the way: sideways too, a wheel digs no more than one that
    // spins on the spot.
    let digs = slip.min(1.) * going * going;
    // A free wheel that slides sideways turns about as fast as it rolls, now a hair slower
    // and now faster, so nothing may jump between the two. A wheel at rest has no brake's
    // share at all, and gets all of it at twice that speed.
    let braked = if (hub - over[0]).abs() < hub.abs() {
        (pace / REST - 1.).clamp(0., 1.) * (over[0] / over[0].hypot(over[1])).powi(2)
    } else {
        0.
    };
    [digs, slip.max(1. - moving), braked]
}

/// Share of the load that already pushes the hub back because the tyre leans on
/// the edge of the rut it makes. The drag of the bed has that push in it. A
/// slope that was there before the wheel counts in full.
fn resting_on_lip(hit: &Hit, g: &impl Road, speed: f64, radius: f64) -> f64 {
    let rise = hit.f[1] * speed.signum();
    if rise <= 0. || hit.n[1] <= 0. {
        return 0.;
    }
    // Measure height and rut over the same chord. At a crease it can span a flat
    // cell while the contact is entirely on the lip, or the reverse.
    let half = scale(hit.f, 0.5 * radius.copysign(speed));
    let (front, back) = (add(hit.point, half), sub(hit.point, half));
    let cut = g.rut(back[0], back[2]) - g.rut(front[0], front[2]);
    let step = g.height(front[0], front[2]) - g.height(back[0], back[2]);
    if cut <= 0. || step <= 0. {
        return 0.;
    }
    rise * (cut / step).min(1.) / hit.n[1]
}

/// Minimise contact kinetic energy on the bounded 2D friction disc. The bound
/// is asked for with the impulse in N s and the speed of the slip in m/s that is
/// left after it, and it must not fall when the slip grows.
fn friction(
    [a, b, d]: [f64; 3],
    [u, v]: [f64; 2],
    cap: &mut impl FnMut([f64; 2], [f64; 2]) -> f64,
) -> [f64; 2] {
    let project = |r: f64| {
        let det = (a + r) * (d + r) - b * b;
        [(b * v - (d + r) * u) / det, (b * u - (a + r) * v) / det]
    };
    // An impulse p that leaves the slip -r p behind.
    let mut within = |r: f64, p: [f64; 2]| {
        let bound = cap(p, p.map(|p| -r * p));
        p[0] * p[0] + p[1] * p[1] <= bound * bound
    };
    let mut result = project(0.);
    if within(0., result) {
        return result;
    }
    let (mut lo, mut hi) = (0., a.max(d));
    for _ in 0..40 {
        result = project(hi);
        if within(hi, result) {
            break;
        }
        (lo, hi) = (hi, 4. * hi);
    }
    for _ in 0..14 {
        let mid = 0.5 * (lo + hi);
        let p = project(mid);
        if within(mid, p) {
            (hi, result) = (mid, p);
        } else {
            lo = mid;
        }
    }
    result
}

#[cfg(test)]
mod tests {
    use super::split_strip;

    #[test]
    fn shared_rut_width_is_continuous_in_load_share() {
        let full = [0., 0.28];
        assert_eq!(split_strip(full, 0.2, 1.), full);
        let [mid_a, mid_w] = split_strip(full, 0.2, 0.5);
        assert!((mid_a + 0.07).abs() < 1e-12);
        assert!((mid_w - 0.14).abs() < 1e-12);
        for k in 50..=100 {
            let share = f64::from(k) / 100.;
            let [_, w_a] = split_strip(full, 0.2, share);
            assert!((w_a - share * full[1]).abs() < 1e-12);
        }
        for k in 0..50 {
            let share = f64::from(k) / 100.;
            let [a_b, w_b] = split_strip(full, -0.2, share);
            assert!((a_b - 0.07).abs() < 1e-12 && (w_b - 0.14).abs() < 1e-12);
        }
        // Shallow shoulder contact crossing centreline stays continuous at 0.5 and 1.0.
        let partial = [-0.04, 0.16];
        let one = split_strip(partial, 0.3, 1.);
        assert!((one[0] - partial[0]).abs() < 1e-12 && (one[1] - partial[1]).abs() < 1e-12);
        let below = split_strip(partial, 0.3, 0.5 - 1e-7);
        let at = split_strip(partial, 0.3, 0.5);
        let above = split_strip(partial, 0.3, 0.5 + 1e-7);
        assert!((below[1] - at[1]).abs() < 1e-6);
        assert!((above[1] - at[1]).abs() < 1e-6);
        assert!((below[0] - at[0]).abs() < 1e-6);
        assert!((above[0] - at[0]).abs() < 1e-6);
    }

    #[test]
    fn a_rim_clears_a_face_that_came_to_rest() {
        use super::*;

        struct Flat;
        impl Ground for Flat {
            fn sample(&self, _: f64, _: f64) -> Surface {
                Surface::default()
            }
        }
        impl Road for Flat {}

        let v = Vehicle::default();
        let mut m = Motion::<4>::from_body(&v);
        let mut guides = std::array::from_fn(|i| Guide::loose(i, &v.wheels[i], &m));
        // A face at the rim advances 4 m/s across this step, then hits a stop.
        // Its final speed is zero. The wheel still owes it that distance.
        let mut hit = wheel_hits(&v, 0, &Flat)[0].unwrap();
        hit.point[1] += hit.rim_gap;
        hit.gap -= hit.rim_gap;
        hit.rim_gap = 0.;
        hit.body = Some(0);
        hit.body_drift = scale(Y, 4.);
        let mut p = Patch::new(&v, hit, None, MAX_STEP, &m, &m.q, &Flat).unwrap();
        p.solve(&mut m, &mut guides, &Flat, MAX_STEP);
        let speed = p.normal.speed(&m);
        assert!(
            speed >= hit.body_drift[1] - 1e-9,
            "rim moves at {speed} m/s"
        );
    }
}
