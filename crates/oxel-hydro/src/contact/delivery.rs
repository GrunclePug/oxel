//! Distribute a rigid impulse over the water and return its reaction.
//! Pressure needs one limiter for the whole stencil so that clipping a
//! single shallow cell cannot move the force off its line of action.
use super::*;

pub(super) enum Kind {
    Skin,
    Barrel(V),
    Cap,
}

#[derive(Clone, Copy, Default)]
struct Receiver {
    offset: V,
    weight: f64,
    kg: f64,
    velocity: V,
    impulse: V,
}

pub(super) fn deliver(
    terrain: &mut impl WaterDomain,
    q: &Immersion,
    lever: V,
    request: V,
    omega: V,
    kind: Kind,
    out: &mut Reaction,
) -> V {
    if dot(request, request) == 0. {
        return [0.; 3];
    }
    let site = add(q.position, lever);
    let grid = terrain.water_lattice().expect("resolved contact grid");
    let mut transfer = site;
    if let Kind::Barrel(patch) = kind {
        // Move the point toward the patch along the force line. This
        // spreads a bow wave over the wetted cylinder while leaving its
        // normal force on the axle. A dry projection falls back to the patch.
        let h = [request[0], 0., request[2]];
        let h2 = dot(h, h);
        if h2 > 0. {
            transfer = add(site, mul(h, dot(h, add(patch, mul(site, -1.))) / h2));
        }
        if !terrain
            .water_cell(transfer[0], transfer[2])
            .is_some_and(|(c, _)| c.water.depth > 0.)
        {
            transfer = patch;
        }
    }
    let mut receivers = [Receiver::default(); 4];
    let mut n = 0;
    let mut weight = 0.;
    let mut center = [0.; 3];
    for [x, w, z] in lattice(Some(grid), transfer) {
        if w <= 0. {
            continue;
        }
        let Some((c, area)) = terrain.water_cell(x, z) else {
            continue;
        };
        let kg = WATER_DENSITY * area * c.water.depth;
        if kg <= 1e-12 {
            continue;
        }
        let offset = [x - site[0], 0., z - site[2]];
        receivers[n] = Receiver {
            offset,
            weight: w,
            kg,
            velocity: [c.water.vx, 0., c.water.vz],
            impulse: [0.; 3],
        };
        n += 1;
        weight += w;
        center = add(center, mul(offset, w));
    }
    if n == 0 {
        return [0.; 3];
    }
    let receivers = &mut receivers[..n];
    center = mul(center, 1. / weight);
    // It has what the parts before this one gave to it.
    let yields = q.mobility.max(0.);
    let v = add(
        add(q.velocity, mul(out.impulse, yields)),
        cross(omega, lever),
    );
    let skin = matches!(kind, Kind::Skin);
    // A missing bilinear neighbour can shift the moment of a pressure
    // force. The smallest weighted correction is a zero-resultant couple.
    let mismatch = cross(center, request)[1];
    let mut rotation = 0.;
    if !skin && mismatch.abs() > 1e-12 * grid[2] * norm(request) {
        let mut inertia = 0.;
        for r in receivers.iter() {
            let dr = add(r.offset, mul(center, -1.));
            inertia += r.weight * dot(dr, dr);
        }
        if inertia <= 1e-16 * weight * grid[2] * grid[2] {
            // A single isolated wet centre cannot absorb a pressure
            // impulse with an independent torque. Keep it unspent.
            return [0.; 3];
        }
        rotation = -mismatch * weight / inertia;
    }
    let mut work = 0.;
    let mut mobility = 0.;
    let mut allowed: f64 = 1.;
    for r in receivers.iter_mut() {
        let [dx, _, dz] = add(r.offset, mul(center, -1.));
        let j = mul(
            add(request, [rotation * dz, 0., -rotation * dx]),
            r.weight / weight,
        );
        let mut relative = add(v, mul(r.velocity, -1.));
        // Only yaw is projected to cell centres. Other components act
        // at the 3D surface point, including vertical water reaction.
        relative[0] += omega[1] * r.offset[2];
        relative[2] -= omega[1] * r.offset[0];
        let power = dot(j, relative);
        let kinetic = dot(j, j) / r.kg + dot(j, request).abs() * yields;
        if skin {
            r.impulse = mul(
                j,
                if kinetic > 0. {
                    (power / kinetic).clamp(0., 1.)
                } else {
                    0.
                },
            );
        } else {
            r.impulse = j;
            work += power;
            mobility += kinetic;
            allowed = allowed.min(crate::column::impulse_fraction(
                r.kg,
                r.velocity[0],
                r.velocity[2],
                [j[0], j[2]],
            ));
        }
    }
    if !skin {
        if work <= 0. || mobility <= 0. {
            return [0.; 3];
        }
        allowed = allowed.min(work / mobility);
    }
    let mut total = [0.; 3];
    for r in receivers {
        let pos = add(site, r.offset);
        let (c, area) = terrain
            .water_cell(pos[0], pos[2])
            .expect("stable contact stencil");
        let j = mul(r.impulse, allowed);
        let scale = if skin {
            crate::column::impulse_fraction(r.kg, c.water.vx, c.water.vz, [j[0], j[2]])
        } else {
            1.
        };
        let [x, z] = c.add_impulse(area, [j[0], j[2]]);
        let reaction = [-x, -j[1] * scale, -z];
        total = add(total, reaction);
        out.at(lever, reaction);
        out.moment[1] += cross(r.offset, reaction)[1];
    }
    total
}
