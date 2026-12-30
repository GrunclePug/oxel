//! Six-degree-of-freedom cylinder coupling. No globals and no observer
//! coordinates. All positions use the caller's current metric frame.
use crate::{Column, Form, SURFACE_TENSION, Spray, WATER_DENSITY, cylinder_law, submerged::deep};
use oxel_systems::GRAVITY;
pub use oxel_systems::ground::Immersion;
mod cache;
mod delivery;
mod groove;
pub use groove::TreadSurface;
mod launch;
mod pickup;
mod pressure;
use launch::eject_tread;
mod skin;
mod splash;
pub use splash::{dice, part_water};
mod tear;
use crate::spatial::*;
use delivery::{Kind, deliver};
use skin::tread;
use std::cell::Cell;
pub use tear::{Seam, Sheet, Wake, whole_drop};

/// Caller maps each coordinate to its true persistent cell and area [m²].
pub trait WaterDomain {
    fn water_cell(&mut self, x: f64, z: f64) -> Option<(&mut Column, f64)>;
    /// [x,z] of any local fine cell CENTER and the spacing in metres.
    /// Provide this whenever all contacts have a common fine lattice.
    fn water_lattice(&self) -> Option<[f64; 3]> {
        None
    }
    /// Queue a parcel without reading or mutating the in-flight grid.
    /// Returning false leaves the parcel in the donor cell.
    fn eject(&mut self, _drop: Spray) -> bool {
        false
    }
}
/// A domain with room for the waves that [`part_water`] throws.
pub trait SplashDomain: WaterDomain {
    /// Take a sheet of water that has left the grid.
    fn launch(&mut self, water: Spray, sheet: Sheet);
}

/// Friction of the tread in the water, see [`crate::drum_friction`].
fn friction(q: &Immersion) -> f64 {
    let spin = (q.omega + dot(q.angular_velocity, q.axle)) * q.radius;
    let open = (1. - q.coverage).clamp(0., 1.);
    let rough = crate::lug_roughness(open * q.lug_height, open * q.lug_front);
    crate::drum_friction(q.radius, spin.abs().max(norm(q.velocity)), rough)
}

/// Memory remains in world X,Z under a change of tile.
#[derive(Debug, Clone, Copy, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct WheelMemory {
    pub momentum_ns: [f64; 2],
    /// Advances only on actual discharge, independent of the camera
    /// and render rate. Used for stratified angular integration.
    pub discharge_index: u64,
    /// Rows of parted water launched, for the same purpose.
    pub waves: u64,
    /// Road in m, work in J and push in N s since the last one.
    pub owed: [f64; 3],
    /// Road in m behind the last one, and since the tyre met the water.
    pub road: f64,
    pub run: f64,
}

/// Equal and opposite impulse on the rigid body about its center.
/// Scalar diagnostics accumulate the magnitudes accepted at each strip.
#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct Reaction {
    pub impulse: V,
    pub moment: V,
    pub buoyancy_ns: f64,
    pub drag_ns: f64,
    pub entry_ns: f64,
    pub tread_ns: f64,
    pub displaced_m3: f64,
    pub spray_m3: f64,
    /// Air that open grooves take under in place of the water they threw.
    pub air_m3: f64,
    /// Air that the roll of water in front of a tyre folds in and leaves beside it.
    pub rolled_m3: f64,
    /// Push of the drag in N s that the few cells in the way could not take. What
    /// [`part_water`] throws takes it, or nobody does.
    pub refused: V,
}

impl Reaction {
    fn at(&mut self, r: V, j: V) {
        self.impulse = add(self.impulse, j);
        self.moment = add(self.moment, cross(r, j));
    }
}

const AXIAL: usize = 4;
const ACROSS: usize = 8;
const MOST_STRIPS: usize = 64;
#[derive(Clone, Copy, Default)]
struct Patch {
    site: V,
    lever: V,
    shaft: V,
    rel: V,
    side: V,
    vertical: V,
    volume: f64,
    axial: [f64; 2],
    bed: f64,
    head: f64,
    cap: V,
    mass: f64,
    lag_fraction: f64,
    measured_inflow: bool,
    grade: f64,
    drag: V,
    axial_drag: V,
    cap_area: f64,
    lo: f64,
    hi: f64,
    a: f64,
    b: f64,
    current: V,
}

#[derive(Clone, Copy)]
struct Incident {
    head: f64,
    flow: V,
    bed: f64,
    head_per_bed: f64,
    sampled_bed: [f64; 2],
    cross_grade: f64,
    origin: V,
    across: V,
}
impl Incident {
    /// At rest a lake has one horizontal head. In a uniform sheet the
    /// same normal depth follows the grade. A bounded reconstruction
    /// between those limits avoids translating an upstream elevation
    /// unchanged onto a bank below the wheel.
    fn head_at(self, bed: f64, point: V) -> f64 {
        // A local rut or bank can extend well outside both gauges. Never
        // extrapolate the slope of a near-flat gauge pair onto that step.
        let shift = self.cross_grade * dot(self.across, add(point, mul(self.origin, -1.)));
        let local = (bed - shift).clamp(self.sampled_bed[0], self.sampled_bed[1]);
        self.head + shift + self.head_per_bed * (local - self.bed)
    }
}

fn minmod(a: f64, b: f64) -> f64 {
    a.max(0.).min(b.max(0.)) + a.min(0.).max(b.min(0.))
}

/// What a gauge makes of water that a body held aside in the previous pass.
#[derive(Clone, Copy, PartialEq)]
enum Held {
    /// It reads the liquid alone, as under the body itself.
    Aside,
    /// It cannot read there.
    Blocks,
    /// The surface stands where liquid and body together reach.
    Counts,
}

/// Interpolate a complete wet stencil.
fn gauge(
    domain: &mut (impl WaterDomain + ?Sized),
    at: V,
    across: V,
    held: Held,
) -> Option<(f64, f64, V, f64)> {
    let grid = domain.water_lattice();
    let dx = grid.map_or(1., |g| g[2]);
    let mut bed = 0.;
    let mut depth = 0.;
    let mut flow = [0.; 3];
    let points = lattice(grid, at);
    let mut beds = [0.; 4];
    let mut heads = [0.; 4];
    for (i, [x, weight, z]) in points.into_iter().enumerate() {
        if grid.is_none() && weight <= 0. {
            continue;
        }
        let (c, _) = domain.water_cell(x, z)?;
        let w = &c.water;
        if w.depth <= 0. || (held == Held::Blocks && c.previous_displacement > 0.) {
            return None;
        }
        let stage = w.depth
            + if held == Held::Counts {
                c.previous_displacement
            } else {
                0.
            };
        bed += weight * w.bed;
        depth += weight * stage;
        flow[0] += weight * w.vx;
        flow[2] += weight * w.vz;
        beds[i] = w.bed;
        heads[i] = w.bed + stage;
    }
    // Use the slope common to both surfaces. A sheet follows the
    // road across a banked tyre, a level lake keeps zero gradient.
    let gradient = |h: [f64; 4]| {
        let x = points[1][1] + points[3][1];
        let z = points[2][1] + points[3][1];
        let gx = (1. - z) * (h[1] - h[0]) + z * (h[3] - h[2]);
        let gz = (1. - x) * (h[2] - h[0]) + x * (h[3] - h[1]);
        (gx * across[0] + gz * across[2]) / dx
    };
    let grade = if grid.is_some() {
        minmod(gradient(beds), gradient(heads))
    } else {
        0.
    };
    Some((bed, depth, flow, grade))
}

/// Depth [m] of the undisturbed water that a body runs into, and how fast [m/s] they
/// meet over the ground.
pub fn oncoming(q: &Immersion, domain: &mut impl WaterDomain) -> [f64; 2] {
    let flat = q.velocity[0].hypot(q.velocity[2]);
    if flat <= 0. {
        return [0.; 2];
    }
    let way = [q.velocity[0] / flat, 0., q.velocity[2] / flat];
    incident(q, [0.; 3], way, domain).map_or([0.; 2], |ahead| {
        let [x, z] = [0, 2].map(|i| q.velocity[i] - ahead.flow[i]);
        [(ahead.head - ahead.bed).max(0.), x.hypot(z)]
    })
}

/// Sample the incident state beyond the outer rim's bilinear stencil.
/// The pressure law was calibrated against incoming undisturbed water, not
/// the stagnation head or induced velocity under the moving contact itself.
/// Subcritical information arrives from both sides. A supercritical flow
/// has no downstream characteristic travelling back to the body.
fn incident(
    q: &Immersion,
    axis: V,
    t: V,
    domain: &mut (impl WaterDomain + ?Sized),
) -> Option<Incident> {
    let grid = domain.water_lattice();
    let dx = grid.map_or(q.radius * 0.5, |g| g[2]);
    // A donor and a receiver may each be a cell away from the sample.
    // Separate the gauges from the draining stencil on both diagonals.
    // A trailing gauge also has to clear the previous pose at the far
    // end of this packet's birth interval.
    let reach = q.radius + 2. * dx * (t[0].abs() + t[2].abs());
    let sweep = 1.5 * q.dt * dot(q.velocity, t);
    let across = [t[2], 0., -t[0]];
    // The belly of a car lies over one gauge of each tyre. A tyre that lost it as
    // soon as the belly got wet, and had it back when a wave let go, gave up half of
    // the water that it holds aside and took it again within a step. Parts of a hull
    // lie beside each other, and none may read what the next one lifts.
    let held = if q.wheel.is_some() {
        Held::Counts
    } else {
        Held::Blocks
    };
    let mut sample = |sign: f64| {
        let at = add(
            add(q.position, axis),
            mul(t, sign * (reach + (-sign * sweep).max(0.))),
        );
        gauge(domain, at, across, held)
    };
    let (lb, lh, left, lg) = sample(-1.)?;
    let (rb, rh, right, rg) = sample(1.)?;
    let grade = minmod(lg, rg);
    let wave = (GRAVITY * 0.5 * (lh + rh)).sqrt();
    let flow = mul(add(left, right), 0.5);
    let u = dot(add(q.velocity, mul(flow, -1.)), t);
    let a = (0.5 + 0.5 * u / wave).clamp(0., 1.);
    let dz = rb - lb;
    let dh = dz + (rh - lh);
    Some(Incident {
        origin: add(q.position, axis),
        across,
        cross_grade: if dot(across, q.axle) + grade * q.axle[1] > 1e-8 {
            grade
        } else {
            0.
        },
        head: lb + lh + dh * a,
        flow: add(mul(left, 1. - a), mul(right, a)),
        bed: lb + dz * a,
        sampled_bed: [lb.min(rb), lb.max(rb)],
        head_per_bed: if dz == 0. {
            0.
        } else {
            (dh / dz).clamp(0., 1.)
        },
    })
}

fn lattice(grid: Option<V>, p: V) -> [V; 4] {
    if let Some([ox, oz, d]) = grid {
        let u = (p[0] - ox) / d;
        let v = (p[2] - oz) / d;
        let i = u.floor();
        let j = v.floor();
        let x = ox + d * i;
        let z = oz + d * j;
        let a = u - i;
        let b = v - j;
        [
            [x, (1. - a) * (1. - b), z],
            [x + d, a * (1. - b), z],
            [x, (1. - a) * b, z + d],
            [x + d, a * b, z + d],
        ]
    } else {
        [[p[0], 1., p[2]], [0.; 3], [0.; 3], [0.; 3]]
    }
}

/// Use the same sub-cell location for both surfaces of a film. Even
/// a small grade can change bed elevation by more than the whole
/// water depth between a cell centre and a groove.
fn bed_at(terrain: &mut (impl WaterDomain + ?Sized), p: V) -> Option<f64> {
    let mut elevation = 0.;
    for [x, w, z] in lattice(terrain.water_lattice(), p) {
        if w <= 0. {
            continue;
        }
        let Some((c, _)) = terrain.water_cell(x, z) else {
            return terrain.water_cell(p[0], p[2]).map(|(c, _)| c.water.bed);
        };
        elevation += w * c.water.bed;
    }
    Some(elevation)
}

// A distant dry gauge need not imply a dry contact. Reconstruct both
// surfaces on the same stencil. At a gap the wet donor is authoritative.
fn local_film(
    terrain: &mut (impl WaterDomain + ?Sized),
    p: V,
    local: f64,
    depth: f64,
) -> (f64, f64) {
    let mut bed = 0.;
    let mut h = 0.;
    for [x, weight, z] in lattice(terrain.water_lattice(), p) {
        if weight <= 0. {
            continue;
        }
        let Some((c, _)) = terrain.water_cell(x, z) else {
            return (local, depth);
        };
        if c.water.depth <= 0. {
            return (local, depth);
        }
        bed += weight * c.water.bed;
        h += weight * c.water.depth;
    }
    (bed, h)
}
/// A body can have squeezed out the last drop below it. Its room
/// remains occupied while independent gauges still see water and
/// the clipped geometry still reaches this column. Without those
/// gauges, only actual liquid can establish new immersion.
fn submerged(c: &crate::Column, measured: bool) -> bool {
    c.water.depth > 0. || measured && c.previous_displacement > 0.
}

/// Split along the axle and horizontal disk tangent. Integrate the local
/// vertical clipping analytically, including a partially immersed end cap.
fn sample(
    q: &Immersion,
    terrain: &mut impl WaterDomain,
    patches: &mut [Patch],
    axial_count: usize,
    across_count: usize,
    radial_count: usize,
) -> usize {
    let r = q.radius;
    let ds = q.width / axial_count as f64;
    let slope = q.axle[0].hypot(q.axle[2]);
    let tangent = if slope > 1e-8 {
        [-q.axle[2] / slope, 0., q.axle[0] / slope]
    } else {
        q.forward
    };
    let vertical = cross(tangent, q.axle);
    let geom = crate::cylinder::Shape {
        r,
        width: q.width,
        up: q.axle[1],
        flat: slope,
    };
    // In deep water, across the rod and along it.
    let own = Form::Rod {
        radius: r,
        length: q.width,
    }
    .areas(1.);
    let [across_deep, along_deep] = [
        own[1] / (2. * r * q.width),
        own[0] / (std::f64::consts::PI * r * r),
    ]
    .map(|c| q.drag.unwrap_or(c));
    // Water levels and grades change along the axle, the boundaries
    // of each disk strip do not. Leave dry strips unevaluated.
    let edges = [const { std::cell::OnceCell::new() }; MOST_STRIPS + 1];
    let cut = |i: usize| r * (2. * i as f64 / across_count as f64 - 1.);
    let edge = |i: usize| edges[i].get_or_init(|| crate::cylinder::Edge::new(r, cut(i)));
    let mut count = 0;
    for j in 0..axial_count {
        let start = ds * j as f64 - q.width * 0.5;
        let end = start + ds;
        let offset = (start + end) * 0.5;
        let ambient = incident(q, mul(q.axle, offset), tangent, terrain);
        // Clip in the oblique height coordinate y - grade * lateral.
        // Projected volume and skin use the same plane. Geometry levers
        // and fluid velocities remain in the physical world frame.
        let grade = if let Some(s) = ambient {
            s.cross_grade
        } else {
            // A remote dry bank cannot change the clipping plane of a
            // locally continuous film. Estimate the same derivative at
            // the bottom of this strip, where thin films meet the rim.
            let bottom = add(q.position, add(mul(q.axle, offset), mul(vertical, -r)));
            let across = [tangent[2], 0., -tangent[0]];
            gauge(terrain, bottom, across, Held::Aside)
                .filter(|s| slope + s.3 * q.axle[1] > 1e-8)
                .map_or(0., |s| s.3)
        };
        let geom = crate::cylinder::Shape {
            up: geom.up - grade * geom.flat,
            flat: geom.flat + grade * geom.up,
            ..geom
        };
        let bound = geom.half_height();
        // When ambient gauges bracket the surface and even the highest possible
        // reconstructed head lies below the cylinder bottom, no strip in this
        // axial row can displace water; skipping avoids spurious `water_cell`
        // probes on elevated strips.
        if let Some(far) = ambient {
            let max_head = far.head
                + far.cross_grade.abs() * r
                + far.head_per_bed * (far.sampled_bed[1] - far.bed).max(0.)
                - q.position[1]
                + grade.abs() * (slope * offset.abs() + q.axle[1].abs() * r);
            if max_head < -bound - 1e-9 {
                continue;
            }
        }
        for i in 0..across_count {
            let (a, b) = (cut(i), cut(i + 1));
            for band in 0..radial_count {
                let y = [band, band + 1].map(|k| r * (2. * k as f64 / radial_count as f64 - 1.));
                let x_min = if a >= 0. { a } else { -b };
                let y_min = if y[0] >= 0. {
                    y[0]
                } else if y[1] <= 0. {
                    -y[1]
                } else {
                    0.
                };
                if x_min * x_min + y_min * y_min >= r * r {
                    continue;
                }
                let sensor = add(
                    q.position,
                    add(
                        mul(q.axle, offset),
                        add(
                            mul(tangent, (a + b) * 0.5),
                            mul(vertical, (y[0] + y[1]) * 0.5),
                        ),
                    ),
                );
                let Some((c, _)) = terrain.water_cell(sensor[0], sensor[2]) else {
                    continue;
                };
                let w = &c.water;
                if !submerged(c, ambient.is_some()) {
                    continue;
                }
                let local = w.bed;
                let depth = w.depth;
                let (elevation, depth) = if ambient.is_some() {
                    (bed_at(terrain, sensor).unwrap_or(local), depth)
                } else {
                    local_film(terrain, sensor, local, depth)
                };
                let bias = grade * (slope * offset - q.axle[1] * (y[0] + y[1]) * 0.5);
                let bed = elevation - q.position[1] - bias;
                let head = ambient.map_or(bed + depth, |far| {
                    far.head_at(elevation, sensor) - q.position[1] - bias
                });
                if head <= -bound || bed >= bound {
                    continue;
                }
                let strip = [edge(i), edge(i + 1)];
                let m = geom.band([start, end], strip, y, bed, head);
                let volume = m[0];
                if volume <= 1e-12 * r * r * ds {
                    continue;
                }
                let axial = (m[1] / volume).clamp(start, end);
                let shaft = mul(q.axle, axial);
                let lever = add(
                    shaft,
                    add(
                        mul(tangent, (m[2] / volume).clamp(a, b)),
                        mul(vertical, (m[3] / volume).clamp(-r, r)),
                    ),
                );
                let site = add(q.position, lever);
                let Some((touch, _)) = terrain.water_cell(site[0], site[2]) else {
                    continue;
                };
                if !submerged(touch, ambient.is_some()) {
                    continue;
                }
                let current = ambient.map_or([touch.water.vx, 0., touch.water.vz], |far| far.flow);
                let rel = add(
                    add(q.velocity, cross(q.angular_velocity, shaft)),
                    mul(current, -1.),
                );
                let cap_vel = add(q.velocity, cross(q.angular_velocity, lever));
                let speed = rel[0].hypot(rel[2]);
                let h = head.min(bound) - bed.max(-bound);
                let wet = geom.clip(
                    [-q.width * 0.5, q.width * 0.5],
                    [edge(0), edge(across_count)],
                    bed,
                    head,
                )[0];
                let share = volume / wet.max(volume);
                let frontal = geom.projected(bed, head) * share;

                let parallel = dot(add(cap_vel, mul(current, -1.)), q.axle);
                // Only the incoming end can oppose the axial component.
                // The wetted area and its moment are integrated on that
                // end plate, not distributed throughout the displaced volume.
                let mut face = 0.;
                let mut cap = lever;
                if (j == 0 && parallel < 0.) || (j + 1 == axial_count && parallel > 0.) {
                    let ax = parallel.signum() * q.width * 0.5;
                    let rim = add(
                        mul(q.axle, ax),
                        add(
                            mul(tangent, (a + b) * 0.5),
                            mul(vertical, (y[0] + y[1]) * 0.5),
                        ),
                    );
                    let center = add(q.position, rim);
                    if let Some((c, _)) = terrain.water_cell(center[0], center[2])
                        && c.water.depth > 0.
                    {
                        let h = c.water.depth;
                        let bed = c.water.bed;
                        let (floor, stage) = if let Some(far) = ambient {
                            let z = bed_at(terrain, center).unwrap_or(bed);
                            (z, far.head_at(z, center))
                        } else {
                            let (z, depth) = local_film(terrain, center, bed, h);
                            (z, z + depth)
                        };
                        let origin =
                            q.position[1] + grade * (slope * ax - q.axle[1] * (y[0] + y[1]) * 0.5);
                        let [area, px, py] = geom.cap(ax, strip, y, floor - origin, stage - origin);
                        if area > 1e-12 * r * r {
                            face = area;
                            cap = add(
                                mul(q.axle, ax),
                                add(
                                    mul(tangent, (px / area).clamp(a, b)),
                                    mul(vertical, (py / area).clamp(y[0], y[1])),
                                ),
                            );
                        }
                    }
                }
                let normal = add(rel, mul(q.axle, -dot(rel, q.axle)));
                let law = cylinder_law(2. * r, h, speed);
                let below = deep((head - bound) / (2. * r));
                let [flank, cap_drag] =
                    [across_deep, along_deep].map(|c| law.drag + below * (c - law.drag));
                let pressure = 0.5 * WATER_DENSITY * q.dt;
                // The law of a wheel in a pool holds for what runs along the
                // ground. A lying rod that rises or sinks passes its shadow on the
                // ground, at any depth as in deep water.
                let rise = dot(normal, vertical);
                let level = add(normal, mul(vertical, -rise));
                let reach = if h > r {
                    r
                } else {
                    (h * (2. * r - h)).max(0.).sqrt()
                };
                let shadow = 2. * reach * q.width * share;
                let lies = vertical[1] * vertical[1];
                let front = flank * frontal;
                let upward = front + lies * (across_deep * shadow - front);
                let drag = mul(
                    add(mul(level, front), mul(vertical, upward * rise)),
                    pressure * norm(normal),
                );
                let axial_drag = mul(
                    q.axle,
                    pressure * cap_drag * face * parallel.abs() * parallel,
                );
                patches[count] = Patch {
                    site,
                    lever,
                    shaft,
                    rel,
                    volume,
                    axial: [start, end],
                    bed,
                    head,
                    cap,
                    measured_inflow: ambient.is_some(),
                    grade,
                    drag,
                    axial_drag,
                    cap_area: face,
                    current,
                    side: tangent,
                    vertical,
                    mass: WATER_DENSITY * volume * law.entry_fraction,
                    lag_fraction: if law.lag_s > 0. {
                        -(-q.dt / law.lag_s).exp_m1()
                    } else {
                        0.
                    },
                    lo: y[0],
                    hi: y[1],
                    a,
                    b,
                };
                count += 1;
            }
        }
    }
    count
}

fn exchange(
    terrain: &mut impl WaterDomain,
    q: &Immersion,
    p: &Patch,
    d: V,
    cap_weight: f64,
    residual: f64,
    out: &mut Reaction,
) -> V {
    let mut entry = [0.; 3];
    // Resolve pressure normal to the axle on its axis. A smooth cylinder
    // spinning about its own axis cannot create a pressure couple.
    let vel = q.angular_velocity;
    if dot(d, p.rel) > 0. {
        let axis = mul(q.axle, dot(d, q.axle));
        let normal = add(d, mul(axis, -1.));
        let j = deliver(terrain, q, p.shaft, normal, vel, Kind::Barrel(p.site), out);
        let k = if p.cap_area > 0. && dot(axis, p.axial_drag) > 0. {
            deliver(
                terrain,
                q,
                p.cap,
                mul(axis, cap_weight),
                vel,
                Kind::Cap,
                out,
            )
        } else {
            [0.; 3]
        };
        entry = add(j, k);
        out.entry_ns += norm(entry);
    }
    let barrel = deliver(
        terrain,
        q,
        p.shaft,
        mul(p.drag, residual),
        vel,
        Kind::Barrel(p.site),
        out,
    );
    let end = deliver(
        terrain,
        q,
        p.cap,
        mul(p.axial_drag, residual),
        vel,
        Kind::Cap,
        out,
    );
    out.drag_ns += norm(barrel) + norm(end);
    let asked = mul(add(p.drag, p.axial_drag), residual);
    let left = add(asked, add(barrel, end));
    out.refused = add(out.refused, [left[0], 0., left[2]]);
    entry
}

/// Return the impulse and moment on a cylinder about its hub over q.dt.
pub fn immerse(q: Immersion, memory: &mut WheelMemory, terrain: &mut impl WaterDomain) -> Reaction {
    cache::run(q, memory, terrain, None)
}

/// Couple the wheel using its current local groove openings. Occupied
/// pockets cannot collect their full clean volume. Smooth cylinders
/// and hulls with no measured tread pattern use `immerse`.
pub fn immerse_tread(
    q: Immersion,
    memory: &mut WheelMemory,
    terrain: &mut impl WaterDomain,
    surface: TreadSurface<'_>,
) -> Reaction {
    cache::run(q, memory, terrain, Some(&surface))
}

/// A tyre on a wedge of water slides on it and ploughs through the rest.
fn ride(q: &Immersion, patches: &mut [Patch]) {
    let plough = norm(patches.iter().fold([0.; 3], |sum, p| add(sum, p.drag)));
    if plough > 0. {
        let left = 1. - q.beneath + q.slide * q.dt / plough;
        for p in patches {
            p.drag = mul(p.drag, left);
        }
    }
}

// Each thread keeps the room for the pieces of a rod, more than ever were in use.
thread_local!(static PIECES: Cell<Vec<Patch>> = const { Cell::new(Vec::new()) });

fn solve(
    q: Immersion,
    memory: &mut WheelMemory,
    terrain: &mut impl WaterDomain,
    surface: Option<&TreadSurface<'_>>,
) -> Reaction {
    let mut room = PIECES.take();
    let out = solve_in(&mut room, q, memory, terrain, surface);
    PIECES.set(room);
    out
}
fn solve_in(
    patches: &mut Vec<Patch>,
    q: Immersion,
    memory: &mut WheelMemory,
    terrain: &mut impl WaterDomain,
    surface: Option<&TreadSurface<'_>>,
) -> Reaction {
    let mut out = Reaction::default();
    if !(q.radius > 0. && q.width > 0. && q.dt > 0.) {
        return out;
    }
    let dx = terrain.water_lattice().map_or(f64::INFINITY, |p| p[2]);
    let count = |size: f64, min: usize| {
        (((size / (2. * dx) - 1e-10).ceil() as usize).clamp(min / 2, MOST_STRIPS / 2)) * 2
    };
    let nx = count(2. * q.radius, ACROSS);
    let ny = count(q.width, AXIAL);
    let nr = if q.axle[1].abs() * nx as f64 > 1. {
        (q.axle[1].abs() * nx as f64).ceil().min(12.) as usize
    } else {
        1
    };
    patches.resize(patches.len().max(nx * ny * nr), Patch::default());
    let n = sample(&q, terrain, patches, ny, nx, nr);
    if q.beneath > 0. {
        ride(&q, &mut patches[..n]);
    }
    let active = &patches[..n];
    let mut desired = [0.; 2];
    let mut alpha = 0.;
    let mut end_area = 0.;
    for p in active {
        out.displaced_m3 += p.volume;
        end_area += p.cap_area;
        desired[0] += p.mass * p.rel[0];
        desired[1] += p.mass * p.rel[2];
        alpha += p.lag_fraction * p.volume;
    }
    if active.is_empty() {
        memory.momentum_ns = [0.; 2];
        return out;
    }
    let v = out.displaced_m3;
    alpha /= v;
    let before = memory.momentum_ns;
    let p2 = before[0] * before[0] + before[1] * before[1];
    let keep = if p2 > 0. {
        ((before[0] * desired[0] + before[1] * desired[1]) / p2).clamp(0., 1.)
    } else {
        0.
    };
    memory.momentum_ns = before.map(|x| x * (1. - alpha * (1. - keep)));
    let change = [
        alpha * (desired[0] - keep * before[0]),
        0.,
        alpha * (desired[1] - keep * before[1]),
    ];
    let friction = friction(&q);
    let head = active.iter().map(|p| p.volume * p.head).sum::<f64>() / v;
    let top = q.radius * active[0].vertical[1].abs() + 0.5 * q.width * q.axle[1].abs();
    let out_of_it = crate::stands_out(top, head, friction);
    let friction = friction * (1. - crate::drum::AIRED * out_of_it);
    if q.wheel.is_some()
        && out_of_it > 0.
        && q.lug_height > 0.
        && q.omega + dot(q.angular_velocity, q.axle) != 0.
    {
        for j in 0..ny {
            let ds = q.width / ny as f64;
            let shaft = mul(q.axle, ds * (j as f64 + 0.5) - q.width * 0.5);
            eject_tread(
                &q,
                active[0].side,
                active[0].vertical,
                (shaft, ds, out_of_it),
                surface.map(|t| groove::Passage {
                    tread: t,
                    index: memory.discharge_index,
                    strip: j,
                    strips: ny,
                }),
                terrain,
                &mut out,
            );
        }
    }
    out.air_m3 = out.spray_m3;
    if surface.is_some() && out.spray_m3 > 0. {
        memory.discharge_index = memory.discharge_index.wrapping_add(1);
    }
    let residual = pressure::occupy(terrain, active, q.dt);
    // An entrained slug changes direction only by exchanging the complete
    // vector difference. Shedding a decelerating slug cannot provide thrust.
    for p in active {
        let cap_weight = if end_area > 0. {
            p.cap_area / end_area * (v / p.volume)
        } else {
            0.
        };
        let j = exchange(
            terrain,
            &q,
            p,
            mul(change, p.volume / v),
            cap_weight,
            residual,
            &mut out,
        );
        memory.momentum_ns[0] -= j[0];
        memory.momentum_ns[1] -= j[2];
        let lift = WATER_DENSITY * GRAVITY * p.volume * q.dt;
        out.at(p.lever, [0., lift, 0.]);
        out.buoyancy_ns += lift;
        if q.wheel.is_some() {
            tread(&q, p, [friction, out_of_it], terrain, &mut out);
        }
    }
    out
}
