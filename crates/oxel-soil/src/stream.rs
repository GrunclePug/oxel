//! Finite volumes on square cells of unequal size. Fluxes are computed on
//! the old state, then simultaneously limited, accumulated and applied.
//! A stationary solution is exactly stationary, including its material labels.
use super::{BULK_DENSITY, G, Grip, Layer, PACKING, dot, total, weighted};

#[derive(Default, Debug, Copy, Clone)]
pub struct Face {
    pub normal: [f64; 2],
    pub length: f64,
    pub distance: f64,
}
#[derive(Default, Debug, Copy, Clone)]
pub struct Flux {
    /// Positive A to B, integrated m³ (loose-equivalent for minerals,
    /// geometrical for snow).
    pub volume: f64,
    /// Pressure forces (N) on the dual half-cells at this face. On grids
    /// with different pitches the receiving control volume rescales these
    /// from half centre spacing to its own half width.
    pub force_a: [f64; 2],
    pub force_b: [f64; 2],
    pub face: Face,
    /// B centre minus A centre, including the tangential shift at 2:1 faces.
    pub center_delta: [f64; 2],
    pub open: [f64; 2],
}

// Keep the two subfaces at a refinement join distinct until after
// clipping each column at its own sill. A mean bed height loses the
// distinction between an open cliff and a submerged half-face.
#[derive(Debug, Default, Copy, Clone)]
struct Facet {
    span: f64,
    run: f64,
    skew: f64,
    rise: f64,
    depth: f64,
}

#[derive(Debug, Default, Copy, Clone)]
struct Stencil {
    // U is the first face normal. V is its perpendicular. The sides
    // are +U, -U, +V, -V, including for a rotated square.
    u: [f64; 2],
    sides: [[Facet; 2]; 4],
    skewed: bool,
}

#[derive(Default, Debug, Copy, Clone)]
pub struct Change {
    pub outgoing: f64,
    removed: f64,
    added: [f64; 4],
    incoming_momentum: [f64; 2],
    incoming_travel: [f64; 3],
    moisture_mass: f64,
    incoming_strain: f64,
    incoming_pressure: f64,
    stencil: Stencil,
    walls: [[f64; 2]; 4],
    wall_count: u8,
}

impl Change {
    #[inline]
    pub fn factor(&self, cell: &Layer, area: f64) -> f64 {
        if self.outgoing <= 0. {
            return 1.;
        }
        let mobile = cell.mobile_depth(area);
        if mobile <= 0. {
            return 0.;
        }
        let available = mobile * area;
        // Less than one grain left behind is not a granular layer that
        // can stay on a face it is already leaving through. Without this
        // a film on a slide thins geometrically and slides forever.
        let density = cell.mass_per_area() / cell.loose_depth();
        if (available - self.outgoing) * density < super::GRAIN_KG {
            available / self.outgoing
        } else {
            (available / self.outgoing).min(1.)
        }
    }
}

/// Use separately normalised weights. This keeps the operation symmetric,
/// even if one mass is far below the precision of the other column.
#[inline]
pub(super) fn contact_mean(a: f64, b: f64, m: f64, n: f64) -> f64 {
    if m + n > 0. {
        (m / (m + n)) * a + (n / (m + n)) * b
    } else {
        0.
    }
}

/// Fraction of the face through which the mobile layer can move.
#[inline]
fn opening(bed: f64, h: f64, other_bed: f64) -> f64 {
    if h <= 0. {
        0.
    } else {
        (1. + (bed - other_bed) / h).clamp(0., 1.)
    }
}

#[inline]
pub fn flux(a: &Layer, b: &Layer, face: Face, dt: f64) -> Flux {
    flux_between(a, b, face, face.normal.map(|n| n * face.distance), dt)
}

/// Use actual centre offset before evaluating the friction cone when a
/// coarse cell touches either half of a refined edge.
#[inline]
pub fn flux_between(a: &Layer, b: &Layer, face: Face, center_delta: [f64; 2], dt: f64) -> Flux {
    let grips = [Grip::dry(a), Grip::dry(b)];
    flux_held(a, b, [&grips[0], &grips[1]], face, center_delta, dt)
}

/// The same for soil of which you know better how it holds.
#[inline]
pub fn flux_held(
    a: &Layer,
    b: &Layer,
    grips: [&Grip; 2],
    face: Face,
    center_delta: [f64; 2],
    dt: f64,
) -> Flux {
    let mut out = Flux {
        face,
        center_delta,
        ..Default::default()
    };
    if dt <= 0. || face.length <= 0. || face.distance <= 0. {
        return out;
    }
    let (ha, hb) = (a.depth(), b.depth());
    let (oa, ob) = (opening(a.bed, ha, b.bed), opening(b.bed, hb, a.bed));
    // A flat empty receiver has no pressure or inventory. Its faces
    // nevertheless remain open to momentum arriving in this update.
    out.open = [
        if ha == 0. && b.bed <= a.bed { 1. } else { oa },
        if hb == 0. && a.bed <= b.bed { 1. } else { ob },
    ];
    if ha == 0. && hb == 0. {
        return out;
    }

    let u = dot(a.velocity, face.normal);
    let v = dot(b.velocity, face.normal);
    // The topographic source acts on each bed independently. Only loose
    // soil can exert a pressure gradient. A cliff beneath the unsupported
    // column has no hydrostatic head against its neighbour.
    let da = ha * oa;
    let db = hb * ob;
    let head = da - db;
    // Only the apertures above the common lip transmit a signal. The
    // velocity of a newly touching deposit enters with zero weight.
    let (ka, kb) = (a.lateral_ratio(), b.lateral_ratio());
    let ma = a.mass_per_area() * oa;
    let mb = b.mass_per_area() * ob;
    let k = contact_mean(ka, kb, ma, mb);
    let speed = contact_mean(u, v, ma, mb);
    // The ascending side knows the height of its rigid sill. From the
    // descending side, contact extends only to the depth above that sill.
    // Further slope continuity requires the opposite bed secant below.
    // K multiplies the thickness gradient, never gravity on an incline.
    let pressure = |fall: f64, ratio: f64| {
        let bed = if fall > 0. {
            fall.min(da.min(db))
        } else {
            fall
        };
        let local = head.abs().min(bed.abs());
        let gravity = if head * (a.bed - b.bed) > 0. {
            head.signum() * local
        } else {
            0.
        };
        0.5 * G * (gravity + ratio * (head - gravity)) * face.length
    };
    let fa = pressure(a.bed - b.bed, ka) * a.mass_per_area() * oa;
    let fb = pressure(b.bed - a.bed, kb) * b.mass_per_area() * ob;
    out.force_a = face.normal.map(|n| n * fa);
    out.force_b = face.normal.map(|n| n * fb);

    // Advect in the donor frame. The upwind wave speed at a dry toe is
    // one-sided. The excess-pressure term breaks a symmetric stationary
    // crest into two streams without subcritical numerical creep.
    let qa = a.loose_depth() * oa;
    let qb = b.loose_depth() * ob;
    let mut rate = if speed >= 0. { speed * qa } else { speed * qb };
    let (donor, grip) = if head > 0. {
        (a, grips[0])
    } else {
        (b, grips[1])
    };
    if head != 0. && !grip.stands {
        let way = dot(center_delta, center_delta).sqrt();
        let excess = (head.abs() - way * grip.repose()).max(0.);
        if excess > 0. {
            let excess_loose = excess * donor.loose_depth() / donor.depth();
            // Integrating the vertical kinetic energy of a linear
            // velocity profile gives a factor integral_0^1 z² dz=1/3.
            let grade = head / face.distance;
            let wave = (G * k * da.max(db) / (1. + grade * grade / 3.)).sqrt();
            rate += 0.5 * head.signum() * wave * excess_loose;
        }
    }
    out.volume = rate * face.length * dt;
    out
}

#[inline]
pub(super) fn add_force(d: &mut Change, f: Flux, first: bool, bed_delta: f64, other_depth: f64) {
    if f.face.distance <= 0. || f.face.length <= 0. {
        return;
    }
    let stencil = &mut d.stencil;
    if stencil.u == [0.; 2] {
        stencil.u = f.face.normal;
    }
    let [x, z] = stencil.u;
    let v = [-z, x];
    let sign = if first { 1. } else { -1. };
    let un = dot(stencil.u, f.face.normal);
    let (axis, normal, transverse) = if un.abs() > 0.5 {
        (0, un, v)
    } else {
        (2, dot(v, f.face.normal), stencil.u)
    };
    let skew = sign * dot(f.center_delta, transverse);
    let side = axis + usize::from(sign * normal < 0.);
    let halves = &mut stencil.sides[side];
    let skew = if skew.abs() <= 8. * f64::EPSILON * f.face.distance {
        0.
    } else {
        skew
    };
    stencil.skewed |= skew != 0.;
    let sample = Facet {
        span: f.face.length,
        run: f.face.distance,
        skew,
        rise: sign * bed_delta,
        depth: other_depth,
    };
    if halves[0].span == 0. {
        halves[0] = sample;
    } else if halves[1].span == 0. {
        halves[1] = sample;
    } else {
        // Beyond 2:1, retain a span-weighted quadrature point on each
        // half. Active world cells have a full-resolution first ring.
        let j = usize::from((skew < 0.) != (halves[0].skew < 0.));
        let a = &mut halves[j];
        let w = sample.span / (sample.span + a.span);
        a.span += sample.span;
        a.run += w * (sample.run - a.run);
        a.skew += w * (sample.skew - a.skew);
        a.rise += w * (sample.rise - a.rise);
        a.depth += w * (sample.depth - a.depth);
    }
}

pub(super) struct Source {
    pub force: [f64; 2],
    bed: [f64; 2],
    grade: [f64; 2],
}

#[inline]
fn minmod(a: f64, b: f64) -> f64 {
    if a.signum() != b.signum() {
        0.
    } else {
        a.abs().min(b.abs()).copysign(a)
    }
}

impl Stencil {
    /// Reconstruct bed and free surface at the tangential coordinate of the
    /// cell being updated. Use aligned neighbours when available. At a
    /// corner the two *other* faces give independent aligned secants.
    /// Opposing fine half-faces straddle the normal and cancel their skew.
    #[inline]
    fn deskew(&mut self, depth: f64) {
        let mut slope = [[0.; 2]; 2];
        for (axis, s) in slope.iter_mut().enumerate() {
            let mut have = false;
            for side in 0..2 {
                let [a, b] = self.sides[axis * 2 + side];
                if a.span == 0. {
                    continue;
                }
                let sign = if side == 0 { 1. } else { -1. };
                let sample = if a.skew == 0. {
                    [
                        sign * a.rise / a.run,
                        sign * (a.rise + a.depth - depth) / a.run,
                    ]
                } else if b.span > 0. && a.skew * b.skew < 0. {
                    let w = a.skew / (a.skew - b.skew);
                    let run = a.run + w * (b.run - a.run);
                    [
                        sign * (a.rise + w * (b.rise - a.rise)) / run,
                        sign * ((a.rise + a.depth - depth)
                            + w * ((b.rise + b.depth) - (a.rise + a.depth)))
                            / run,
                    ]
                } else {
                    continue;
                };
                if have {
                    s[0] = minmod(s[0], sample[0]);
                    s[1] = minmod(s[1], sample[1]);
                } else {
                    *s = sample;
                    have = true;
                }
            }
        }
        for (i, facets) in self.sides.iter_mut().enumerate() {
            let [db, ds] = slope[1 - i / 2];
            let dh = ds - db;
            for f in facets {
                if f.skew != 0. {
                    f.rise -= f.skew * db;
                    f.depth = (f.depth - f.skew * dh).max(0.);
                }
            }
        }
    }
}

/// Signed secants on the opposite side. Do not let a wall and a cliff
/// meeting on one side support each other's extrapolation.
#[inline]
fn back_slope([a, b]: [Facet; 2], h: f64) -> [f64; 2] {
    let slope = |v: Facet| {
        if v.span == 0. {
            [0.; 2]
        } else {
            [
                v.rise / v.run,
                if v.depth > 0. {
                    (v.depth - h) / v.run
                } else {
                    0.
                },
            ]
        }
    };
    let u = slope(a);
    if b.span == 0. {
        return u;
    }
    let v = slope(b);
    [minmod(u[0], v[0]), minmod(u[1], v[1])]
}

impl Change {
    /// Reconstruct the common old-state source on both grids. A gradient
    /// fitted independently on each normal line cannot amplify vanishing
    /// apertures through the inverse of a skew, nearly singular matrix.
    #[inline]
    pub(super) fn resolve(
        &mut self,
        area: f64,
        mass_per_area: f64,
        lateral_ratio: f64,
        depth: f64,
    ) -> Source {
        if self.stencil.skewed {
            self.stencil.deskew(depth);
        }
        let [x, z] = self.stencil.u;
        let mut source = Source {
            force: [0.; 2],
            bed: [0.; 2],
            grade: [0.; 2],
        };
        for (axis, n) in [[x, z], [-z, x]].into_iter().enumerate() {
            let (mut spacing, mut bed, mut surface, mut drive) = (0., 0., 0., 0.);
            for side in 0..2 {
                let sign = if side == 0 { 1. } else { -1. };
                let i = 2 * axis + side;
                let facets = &self.stencil.sides[i];
                if facets[0].span == 0. {
                    continue;
                }
                let [back, thickness] = back_slope(self.stencil.sides[i ^ 1], depth);
                let mut blocked = 0.;
                for f in facets {
                    if f.span == 0. {
                        break;
                    }
                    let rise = f.rise;
                    // A smooth continuation of a bare incline is not a
                    // vertical wall, even when its rise exceeds the film.
                    let sill = rise - (f.run * (-back).max(0.));
                    if sill > 0. {
                        blocked += f.span
                            * if depth > 0. {
                                (sill / depth).min(1.)
                            } else {
                                1.
                            };
                    }
                    if depth <= 0. || rise >= depth {
                        continue;
                    }
                    let aperture = if rise > 0. { 1. - rise / depth } else { 1. };
                    let weight = f.span * aperture;
                    let (base, head) = if rise < 0. {
                        let drop = -rise;
                        let above = (f.depth - drop).max(0.);
                        let supported = drop.min(f.run * back.max(0.));
                        // The lower stock supplies only pressure above
                        // the lip. Continue a demonstrable incline into
                        // the air gap, up to the first material contact.
                        let predicted_depth = (depth - f.run * thickness).max(0.);
                        let extra = (supported - predicted_depth)
                            .max(0.)
                            .min((drop - f.depth).max(0.));
                        let contact = above.min(drop).min(depth);
                        (supported.max(contact), depth - above + extra)
                    } else {
                        (-rise, depth - rise - f.depth)
                    };
                    // Level free surfaces balance exactly, even with a
                    // confined fabric. K acts only on pressure, not slope.
                    let gravity = if head * base > 0. {
                        head.abs().min(base.abs()).copysign(head)
                    } else {
                        0.
                    };
                    spacing += weight * f.run;
                    bed -= sign * weight * base;
                    surface -= sign * weight * head;
                    drive += sign * weight * (gravity + lateral_ratio * (head - gravity));
                }
                if blocked > 0. {
                    self.walls[self.wall_count as usize] = n.map(|q| q * sign * blocked);
                    self.wall_count += 1;
                }
            }
            if spacing > 0. && mass_per_area > 0. {
                for (k, q) in n.into_iter().enumerate() {
                    let a = q / spacing;
                    source.bed[k] += bed * a;
                    source.grade[k] += (surface - bed) * a;
                    source.force[k] += drive * a * G * mass_per_area * area;
                }
            }
        }
        self.constrain(&mut source.force, area.sqrt(), None);
        source
    }
    #[inline]
    pub(super) fn project(
        &self,
        source: &Source,
        velocity: [f64; 2],
        impulse: [f64; 2],
        arrest: f64,
        dx: f64,
        dt: f64,
    ) -> [f64; 2] {
        let Source { bed, grade, .. } = *source;
        // A streamline at fractional depth q has vertical speed
        // u·(grad B + q grad H). Integrate its kinetic energy over q.
        // Horizontal generalized momentum per unit mass is M u with
        // M = I + m m^T + grad H grad H^T/12, m = grad(B + H/2).
        let [x, z] = [bed[0] + 0.5 * grade[0], bed[1] + 0.5 * grade[1]];
        let a = 1. + x * x + grade[0] * grade[0] / 12.;
        let b = x * z + grade[0] * grade[1] / 12.;
        let c = 1. + z * z + grade[1] * grade[1] / 12.;
        let [u, v] = velocity;
        let [fx, fz] = impulse;
        let momentum = [a * u + b * v + fx, b * u + c * v + fz];
        let p2 = dot(momentum, momentum);
        if p2 <= arrest * arrest {
            return [0.; 2];
        }
        // Coulomb return acts in this same space. Clipping u+J first
        // and projecting its difference afterwards jumps through arrest.
        let scale = 1. - arrest / p2.sqrt();
        let det =
            1. + x * x + z * z + (dot(grade, grade) + (x * grade[1] - z * grade[0]).powi(2)) / 12.;
        let mut next = [
            (u + (c * fx - b * fz) / det) * scale,
            (v + (a * fz - b * fx) / det) * scale,
        ];
        self.constrain(&mut next, dx, Some(dt));
        next
    }

    #[inline]
    fn constrain(&self, v: &mut [f64; 2], dx: f64, step: Option<f64>) {
        for &wall in &self.walls[..self.wall_count as usize] {
            let length = dot(wall, wall).sqrt();
            let outward = dot(*v, wall);
            if outward <= 0. || length == 0. {
                continue;
            }
            let block = (length / dx).min(1.);
            let factor = if let Some(dt) = step {
                // A wall accepts the momentum incident on its blocked
                // length during dt. Integrate the quadratic resistance
                // across the available channel. A fully closed wall is
                // a geometric no-through constraint at every timestep.
                let arrival = block * (outward / length) * dt / dx;
                if block >= 1. - 8. * f64::EPSILON {
                    1.
                } else {
                    arrival / (1. - block + arrival)
                }
            } else {
                // Only open area transmits an outward force.
                block
            };
            let scale = factor * outward / (length * length);
            v[0] -= scale * wall[0];
            v[1] -= scale * wall[1];
        }
    }
}

/// Advective transfers carry identical momentum out of the donor and into
/// the recipient. Pressure, friction and bed reaction are external terms.
#[inline]
pub fn exchange(a: &Layer, b: &Layer, f: Flux, scale: f64, da: &mut Change, db: &mut Change) {
    let (ha, hb) = (a.depth(), b.depth());
    let bed_delta = b.bed - a.bed;
    add_force(da, f, true, bed_delta, hb);
    add_force(db, f, false, bed_delta, ha);
    if f.volume == 0. || scale <= 0. {
        return;
    }
    let (source, donor, receiver) = if f.volume > 0. {
        (a, da, db)
    } else {
        (b, db, da)
    };
    let h = source.loose_depth();
    if h <= 0. {
        return;
    }
    let volume = f.volume.abs() * scale;
    let ratio = volume / h;
    donor.removed += volume;
    let mass = source.mass_per_area() * ratio;
    for (d, q) in receiver.added.iter_mut().zip(source.soil) {
        *d += q * ratio;
    }
    for (p, v) in receiver.incoming_momentum.iter_mut().zip(source.velocity) {
        *p += mass * v;
    }
    for (s, v) in receiver.incoming_travel.iter_mut().zip(source.travel) {
        *s += mass * v;
    }
    // Transport X-D (the rest-frame label), not a second estimate of
    // velocity*dt. Includes pressure flux and the actual donor coordinate.
    let sign = f.volume.signum();
    receiver.incoming_travel[0] += mass * sign * f.center_delta[0];
    receiver.incoming_travel[2] += mass * sign * f.center_delta[1];
    receiver.incoming_travel[1] -= mass * source.height();
    receiver.incoming_strain += ratio * weighted(source.soil, PACKING) * source.compaction;
    receiver.moisture_mass += source.moisture * mass;
    receiver.incoming_pressure += source.confinement * mass;
}

/// Smooth static-to-sliding transition, see [`SLIPS_M`](super::contact::SLIPS_M).
#[inline]
pub(super) fn slows(rest: f64, sliding: f64, velocity: [f64; 2], depth: f64) -> f64 {
    let ratio2 = dot(velocity, velocity)
        / (G * depth.clamp(super::measured::DIAMETER_M, super::contact::SLIPS_M));
    if ratio2 >= 1. {
        return sliding;
    }
    rest + (sliding - rest) * ratio2 * (3. - 2. * ratio2.sqrt())
}

/// Integrate one cell. Returns whether it has come to rest: nothing but the
/// fading memory of a past load is left to change in it, and no later stage
/// of that memory can set it moving again. [`fade`] alone then carries it on,
/// until something disturbs it.
#[inline]
pub fn advance(cell: &mut Layer, area: f64, dt: f64, d: Change) -> bool {
    advance_held(cell, None, area, dt, d)
}

/// The same for soil of which you know better how it holds.
#[inline]
pub fn advance_held(
    cell: &mut Layer,
    grip: Option<&Grip>,
    area: f64,
    dt: f64,
    mut d: Change,
) -> bool {
    if area <= 0. || dt <= 0. {
        return false;
    }
    let h = cell.loose_depth();
    let start = cell.height();
    let moving = cell.velocity != [0.; 2];
    let incoming = total(d.added);
    let transported = d.removed > 0. || incoming > 0.;
    if !transported && h <= 0. {
        // No loose mass carries no momentum.
        cell.velocity = [0.; 2];
        return !moving;
    }
    let dx = area.sqrt();
    let old_mass = area * cell.mass_per_area();
    let unresolved = (cell.confinement > 0.).then_some(d);
    let source = d.resolve(
        area,
        cell.mass_per_area(),
        cell.lateral_ratio(),
        cell.depth(),
    );
    let force = source.force;
    fade(cell, dt);
    if !transported && cell.mobile_depth(area) <= 0. {
        cell.velocity = [0.; 2];
        return !moving;
    }
    // Whether it holds against a force. Where water carries some of the weight,
    // what it holds follows the force.
    let slope = |force: [f64; 2]| {
        if old_mass > 0. {
            dot(force, force).sqrt() / (old_mass * G)
        } else {
            0.
        }
    };
    let holds = |cell: &Layer, force: [f64; 2]| {
        let drive = slope(force);
        match grip {
            Some(g) => g.stands || drive <= g.at_rest(drive),
            None => drive <= cell.rest_slope(),
        }
    };
    if !transported && !moving && holds(cell, force) {
        // As the load fades, the lateral stress ratio drifts between 0
        // and 1. The driving force is linear in it, and walls only take
        // force away, so its size is largest at one of the two ends.
        return unresolved.is_none_or(|d| {
            [0., 1.].into_iter().all(|ratio| {
                let mass = cell.mass_per_area();
                holds(cell, { d }.resolve(area, mass, ratio, cell.depth()).force)
            })
        });
    }
    // Tiny thickness can be representable when area*h rounds to zero.
    // Retaining the whole source is exact if no volume left the cell.
    let available = area * h;
    // Exhausting fluxes sum to the content within rounding.
    let retained = if d.removed == 0. {
        1.
    } else if available <= d.removed * (1. + 8. * f64::EPSILON) {
        0.
    } else {
        (available - d.removed) / available
    };
    let remain = old_mass * retained;
    let added = weighted(d.added, BULK_DENSITY);
    let mass = remain + added;
    if mass <= 0. {
        *cell = Layer {
            bed: cell.bed,
            ..Default::default()
        };
        return false;
    }
    let mut velocity = cell.velocity;
    if transported {
        let compressed =
            cell.compaction * weighted(cell.soil, PACKING) * retained + d.incoming_strain / area;
        for (q, v) in cell.soil.iter_mut().zip(d.added) {
            *q = *q * retained + v / area;
        }
        let capacity = weighted(cell.soil, PACKING);
        cell.compaction = if capacity > 0. {
            (compressed / capacity).clamp(0., 1.)
        } else {
            0.
        };
        cell.moisture = (cell.moisture * remain + d.moisture_mass) / mass;
        cell.confinement = (cell.confinement * remain + d.incoming_pressure) / mass;
        cell.firmness = (cell.firmness * remain) / mass;
        if cell.firmness < 1. {
            cell.firmness = 0.;
        }
        // What creeps in under a load greater than its own weight bears it like the
        // rest and is not pressed down once more. Pushed out and running back, it
        // would never come to rest.
        let free = (1. - cell.confinement * area / (mass * G)).max(0.);
        cell.fill_rut((cell.height() - start) * free, added / mass * free);
        for (v, incoming) in velocity.iter_mut().zip(d.incoming_momentum) {
            *v = (*v * remain + incoming) / mass;
        }
        cell.travel[1] -= start;
        for (x, incoming) in cell.travel.iter_mut().zip(d.incoming_travel) {
            *x = (*x * remain + incoming) / mass;
        }
        cell.travel[1] += cell.height();
    }
    // A full pressure step on the old mass, diluted only by net ingress.
    let impulse = force.map(|f| dt * f / mass.max(old_mass));
    // A trace of incoming momentum cannot break the friction cone of the
    // retained material all at once. The smooth transition is a closure,
    // not a DEM-measured rate law.
    let mu = match grip {
        Some(g) => {
            let (drive, speed, depth) =
                (slope(force), dot(velocity, velocity).sqrt(), cell.depth());
            slows(
                g.at_rest(drive),
                g.running(drive, speed, depth),
                velocity,
                depth,
            )
        }
        None => cell.shear_resistance(velocity, 1., 0.),
    };
    let mut next = d.project(&source, velocity, impulse, G * dt * mu, dx, dt);
    // Sparse grains repeatedly hit asperities of the exposed substrate.
    // For a circular projection the average squared component of a unit
    // hemisphere normal along motion is 1/4. One encounter per diameter
    // removes (1-e^2)/4 of kinetic energy. Layer shielding follows the
    // same projected coverage as the tyre. Integrate dv/dt = -k|v|v
    // exactly over the substep. No mass is deleted or marked stationary.
    // Apply this source after conservative advection. The fraction
    // that crossed a face was removed from the donor before the source
    // step. It experiences drag here, even on previously bare paving.
    if next != [0.; 2] {
        let optical = mass / area * super::CROSS_SECTION;
        if optical < -f64::EPSILON.ln() {
            let e = cell.restitution(true, cell.moisture);
            let k = (1. - e * e) * (-optical).exp() / (8. * super::measured::DIAMETER_M);
            let f = 1. / (1. + dt * k * dot(next, next).sqrt());
            next = next.map(|u| u * f);
        }
    }
    if cell.mobile_depth(area) <= 0. {
        next = [0.; 2];
    }
    let mut distance2 = 0.;
    for axis in 0..2 {
        let ds = 0.5 * (velocity[axis] + next[axis]) * dt;
        distance2 += ds * ds;
    }
    if distance2 > 0. {
        let travel = distance2.sqrt();
        if cell.confinement > 0. {
            // Contact networks turn over with accumulated shear strain.
            cell.confinement *= (-travel / cell.depth().max(super::measured::DIAMETER_M)).exp();
        }
        cell.loosen(travel);
    }
    cell.velocity = next;
    // Held by a wall. The same state gives the same answer next time.
    let held = !transported && !moving && next == [0.; 2];
    held && cell.confinement <= 0.
}

/// A normal load is transient. Unload on the gravitational readjustment time
/// through the layer depth, even at zero speed.
#[inline]
pub fn fade(cell: &mut Layer, dt: f64) {
    if cell.confinement > 0. && cell.loose_depth() > 0. {
        cell.confinement *= (-dt * (G / cell.depth()).sqrt()).exp();
        // The contact network is indistinguishable from an unloaded
        // column once its stress rounds away against the overburden.
        let gravity = cell.mass_per_area() * G;
        if gravity + cell.confinement == gravity {
            cell.confinement = 0.;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn flooded_ramp_incoming_flux_with_subnormal_rest_layer() {
        // Regression state from a flooded ramp: a subnormal mineral remnant
        // receiving a tiny incoming flux against a walled face.
        let mut state = Layer {
            bed: -0.16964802069765028,
            soil: [0., 0., f64::from_bits(13), 0.],
            velocity: [0.06433830453571347, 0.],
            travel: [0.06879432624113475, -0.05271336187548564, 7.580851063829787],
            moisture: 1.,
            ..Default::default()
        };
        let delta = Change {
            added: [
                7.028666235954245e-173,
                5.771950732938472e-142,
                5.309268172746204e-141,
                2.5372847060672128e-141,
            ],
            incoming_momentum: [3.509125346740434e-138, 1.0038496474081296e-156],
            incoming_travel: [
                4.385060620169613e-145,
                1.9766591407464052e-138,
                2.293899011074669e-137,
            ],
            moisture_mass: 1.1651532713875396e-137,
            walls: [[-0.140625, 0.], [0.; 2], [0.; 2], [0.; 2]],
            wall_count: 1,
            ..Default::default()
        };
        let area = 0.019775390625;
        advance(&mut state, area, 1. / 60., delta);
        for (v, h) in delta.added.into_iter().zip(state.soil) {
            assert!((h * area / v - 1.).abs() < 1e-12, "{state:?}");
        }
        assert!(
            state
                .velocity
                .iter()
                .chain(&state.travel)
                .all(|v| v.is_finite())
        );
        assert!((state.moisture - 1.).abs() < 1e-12);
    }
}
