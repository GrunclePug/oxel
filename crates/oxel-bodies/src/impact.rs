//! What hit what in the tick. A point can still bear a load long after the hit.
use crate::{
    Shape,
    guest::Guest,
    water::Motion,
    yard::{Entries, Entry},
};
use oxel_ground::Location;
use oxel_systems::{
    Six, Slot, Vec3,
    math::{add, cross, dot, scale, sub},
    pieces::{Gives, Seen},
};
use rapier3d_f64::prelude as engine;

/// What is known of the part that actually touched.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImpactMaterial {
    /// Density of the part, hollows included, kg/m³.
    Solid { density: f64 },
    /// How the piece of a body moved by another system gives way.
    Guest { gives: Gives },
    /// Sample the ground at [the hit](Impact::at) for the soil and its cover.
    Ground,
    /// First displacement on crossing the water surface.
    Water,
}

/// One blow per pair in the last tick, including hits that ended within it.
/// Solids come before guests and guests before ground, then in slot order.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Impact {
    pub at: Location,
    /// Ground and water have no slot.
    pub slots: [Option<Slot>; 2],
    pub material: [ImpactMaterial; 2],
    /// Reach from each part's own origin, m. Zero for ground.
    pub size: [f64; 2],
    /// Whole bodies, kg. A surface with no body has no mass here.
    pub mass: [Option<f64>; 2],
    /// Radius of a round part, m. Unknown for flat faces and hulls.
    pub radius: [Option<f64>; 2],
    /// Total normal impulse of the closing contacts, N s.
    pub impulse: f64,
    /// Closing speed along the normal, weighted by impulse, m/s.
    pub speed: f64,
}

impl Impact {
    pub(crate) fn strongest_first(&self, other: &Self) -> std::cmp::Ordering {
        let strength = |hit: &Self| hit.impulse * hit.speed;
        strength(other)
            .total_cmp(&strength(self))
            .then_with(|| self.slots.cmp(&other.slots))
    }
}

const LIMIT: usize = 32;

pub(crate) struct Impacts {
    pub min_speed: f64,
    pub all: Vec<Impact>,
}

impl Default for Impacts {
    fn default() -> Self {
        Self {
            min_speed: 0.,
            all: Vec::with_capacity(LIMIT),
        }
    }
}

impl Impacts {
    pub fn splash(&mut self, slot: Slot, entry: &Entry, at: Location, speed: f64) {
        if speed <= self.min_speed || entry.swim.holds.is_empty() {
            return;
        }
        let Some(part) = entry
            .solid
            .parts
            .iter()
            .filter(|p| p.touches)
            .max_by(|a, b| a.shape.reach().total_cmp(&b.shape.reach()))
        else {
            return;
        };
        let mass = entry.weight.mass();
        // Estimate the entry impulse from the volume displaced in this tick.
        // Unlike a solid contact, water has no single constraint impulse.
        let volume = entry.swim.holds.iter().map(|h| h.1).sum::<f64>()
            * oxel_ground::CELL
            * oxel_ground::CELL;
        self.add(Impact {
            at,
            slots: [Some(slot), None],
            material: [
                ImpactMaterial::Solid {
                    density: part.density,
                },
                ImpactMaterial::Water,
            ],
            size: [part.shape.reach(), 0.],
            radius: [radius(&part.shape), None],
            mass: [Some(mass), None],
            speed,
            impulse: (1000. * volume).min(mass) * speed,
        });
    }

    fn add(&mut self, hit: Impact) {
        if let Some(old) = self.all.iter_mut().find(|h| {
            h.slots == hit.slots
                && (h.material[1] == ImpactMaterial::Water)
                    == (hit.material[1] == ImpactMaterial::Water)
        }) {
            let total = old.impulse + hit.impulse;
            let part = hit.impulse / total;
            old.at = old.at.translated(scale(hit.at.relative_to(old.at), part));
            old.speed += (hit.speed - old.speed) * part;
            if hit.impulse > old.impulse {
                old.material = hit.material;
                old.size = hit.size;
                old.radius = hit.radius;
                old.mass = hit.mass;
            }
            old.impulse = total;
        } else if self.all.len() < LIMIT {
            self.all.push(hit);
        } else if let Some(least) = self.all.iter_mut().max_by(|a, b| a.strongest_first(b))
            && hit.strongest_first(least).is_lt()
        {
            *least = hit;
        }
    }
}

fn radius(shape: &Shape) -> Option<f64> {
    match *shape {
        Shape::Ball { radius } | Shape::Cylinder { radius, .. } | Shape::Capsule { radius, .. } => {
            Some(radius)
        }
        Shape::Cuboid { .. } | Shape::Hull { .. } => None,
    }
}

/// Keep the approach of each body by its index in the engine. Space grows only
/// when a new body arrives. A sleeper woken by a hit was at rest before it.
#[derive(Default)]
pub(crate) struct Before {
    step: u64,
    bodies: rapier3d_f64::data::Coarena<Incoming>,
}

#[derive(Clone, Copy, Default)]
struct Incoming {
    slot: Slot,
    step: u64,
    at: Vec3,
    twist: Six,
}

impl Incoming {
    fn velocity(&self, arm: Vec3) -> Vec3 {
        let [x, y, z, a, b, c] = self.twist;
        add([x, y, z], cross([a, b, c], arm))
    }
    fn part(
        &self,
        collider: &engine::Collider,
        entries: &Entries,
        guests: &Seen<Guest>,
    ) -> Option<(ImpactMaterial, f64, Option<f64>)> {
        let index = collider.user_data as usize;
        if let Some(entry) = entries.get(self.slot) {
            let p = entry.solid.parts.get(index)?;
            Some((
                ImpactMaterial::Solid { density: p.density },
                p.shape.reach(),
                radius(&p.shape),
            ))
        } else {
            let piece = guests.get(self.slot)?.pieces.iter().nth(index)?;
            Some((
                ImpactMaterial::Guest { gives: piece.gives },
                piece.shape.reach(),
                radius(&piece.shape),
            ))
        }
    }

    /// Add the points that actually closed, using the same arms as the solver.
    /// A cached manifold can still carry impulses on points it skipped.
    fn strike(
        &self,
        two: Option<&Self>,
        pair: &engine::ContactPair,
        first: bool,
        min_speed: f64,
    ) -> Option<(Vec3, f64, f64)> {
        let mut impulse = 0.;
        let mut work = 0.;
        let mut point = [0.; 3];
        for m in pair.solver_manifolds() {
            let normal = m.data.normal.to_array();
            for c in &m.data.solver_contacts {
                let data = &m.points[c.contact_indices()[0] as usize].data;
                if data.impulse <= 0. {
                    continue;
                }
                let [a, b] = [data.solver_dp1, data.solver_dp2].map(|v| v.to_array());
                let (arm, other_arm, n) = if first {
                    (a, b, normal)
                } else {
                    (b, a, scale(normal, -1.))
                };
                let v = two.map_or([0.; 3], |t| t.velocity(other_arm));
                let speed = dot(sub(self.velocity(arm), v), n);
                if speed <= min_speed {
                    continue;
                }
                impulse += data.impulse;
                work += data.impulse * speed;
                point = add(point, scale(add(self.at, arm), data.impulse));
            }
        }
        (impulse > 0.).then(|| (scale(point, 1. / impulse), impulse, work / impulse))
    }
}

impl Before {
    pub fn enter(&mut self, handle: engine::RigidBodyHandle, slot: Slot) {
        self.bodies.insert(
            handle.0,
            Incoming {
                slot,
                ..Incoming::default()
            },
        );
    }

    pub fn begin(&mut self) {
        self.step += 1;
    }

    pub fn moving(&mut self, handle: engine::RigidBodyHandle, rigid: &engine::RigidBody) {
        if let Some(body) = self.bodies.get_mut(handle.0) {
            let Motion { at, twist, .. } = Motion::of(rigid);
            (body.step, body.at, body.twist) = (self.step, at, twist);
        }
    }

    fn body(&self, handle: engine::RigidBodyHandle) -> Option<Incoming> {
        let mut body = *self.bodies.get(handle.0)?;
        if body.step != self.step {
            body.twist = [0.; 6];
        }
        Some(body)
    }

    pub fn report(
        &self,
        world: &engine::PhysicsWorld,
        origin: Location,
        entries: &Entries,
        guests: &Seen<Guest>,
        hits: &mut Impacts,
    ) {
        for (handle, body) in world.active_bodies() {
            let Some(one) = self.body(handle) else {
                continue;
            };
            if one.step != self.step {
                continue;
            }
            for &own in body.colliders() {
                for pair in world.contact_pairs_with(own) {
                    let first = pair.collider1 == own;
                    let other = if first {
                        pair.collider2
                    } else {
                        pair.collider1
                    };
                    let Some(other) = world.colliders.get(other) else {
                        continue;
                    };
                    let two = if let Some(handle) = other.parent() {
                        let Some(t) = self.body(handle) else { continue };
                        // Each awake end sees the same pair.
                        if !first && t.step == self.step {
                            continue;
                        }
                        Some(t)
                    } else {
                        None
                    };
                    let Some((point, impulse, speed)) =
                        one.strike(two.as_ref(), pair, first, hits.min_speed)
                    else {
                        continue;
                    };
                    let Some(a) = one.part(&world.colliders[own], entries, guests) else {
                        continue;
                    };
                    let b = match two {
                        Some(t) => {
                            let Some(b) = t.part(other, entries, guests) else {
                                continue;
                            };
                            b
                        }
                        None => (ImpactMaterial::Ground, 0., None),
                    };
                    let mut hit = Impact {
                        at: origin.translated(point),
                        slots: [Some(one.slot), two.map(|t| t.slot)],
                        material: [a.0, b.0],
                        size: [a.1, b.1],
                        mass: [
                            Some(body.mass()),
                            other.parent().map(|h| world.bodies[h].mass()),
                        ],
                        radius: [a.2, b.2],
                        impulse,
                        speed,
                    };
                    let order = |slot| (entries.get(slot).is_none(), slot);
                    if two.is_some_and(|t| order(t.slot) < order(one.slot)) {
                        hit.slots.reverse();
                        hit.material.reverse();
                        hit.size.reverse();
                        hit.mass.reverse();
                        hit.radius.reverse();
                    }
                    hits.add(hit);
                }
            }
        }
    }
}
