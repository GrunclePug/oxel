//! What bodies do to the ground they touch. The engine finds the impulses,
//! and the ground books their opposite as loads on patches.
use crate::{
    floor::Part,
    friction::Friction,
    seat::{Held, Rect, Seat, cover},
    yard::Entries,
};
use oxel_ground::{Land, Location};
use oxel_systems::ground::{Contact, Underside};
use oxel_systems::math::*;
use oxel_systems::{Air, Field, Time, params::unit};
use rapier3d_f64::prelude as engine;

/// How one body stood on the ground in its last tick.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub(crate) struct Footing {
    /// Depth in m to which its edges and curves sank.
    pub sunk: f64,
    /// Shear that the ground bears over the pressure on it.
    pub grip: f64,
    /// Load that the ground has felt of late, N.
    pub bears: f64,
    /// Depth to which the ground under it has given way, m.
    pub gave: f64,
    /// What it takes to roll there over the load.
    pub roll: f64,
    /// Where it stands flat.
    pub seat: Option<Seat>,
}
impl Default for Footing {
    fn default() -> Self {
        let m = crate::tuning::Motion::default();
        Self {
            sunk: m.init_sink,
            grip: m.init_grip,
            bears: 0.,
            gave: 0.,
            roll: 0.,
            seat: None,
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Touch {
    pub normal: Vec3,
    pub at: Vec3,
    /// On the body, in N s. 0 where it touches and another point bears.
    pub impulse: Vec3,
    /// Of the body there, in m/s.
    pub velocity: Vec3,
}

/// Puts those that share a plane with the first one in front, and says how many they are.
/// That is always the first at least, also where its normal is none.
pub(crate) fn alike<S>(touches: &mut [(S, Touch)], cos: f64) -> usize {
    let Some(&(_, Touch { normal, .. })) = touches.first() else {
        return 0;
    };
    let on = |t: &(S, Touch)| dot(t.1.normal, normal) >= cos;
    touches.sort_by_key(|t| !on(t));
    touches.partition_point(on).max(1)
}

/// No edge is sharper than this, m.
const EDGE: f64 = 0.01;

/// Points where one body touches one plane.
pub(crate) struct Patch<'a> {
    touches: &'a [Touch],
    /// Towards the body.
    normal: Vec3,
    total: Vec3,
    push: f64,
    /// Where the load stands.
    centre: Vec3,
    slip: Vec3,
    dt: f64,
}
impl<'a> Patch<'a> {
    pub fn new(touches: &'a [Touch], normal: Vec3, dt: f64) -> Option<Self> {
        let total = touches.iter().fold([0.; 3], |sum, t| add(sum, t.impulse));
        let push = dot(total, normal);
        if push <= 0. {
            return None;
        }
        let mean = |f: &dyn Fn(&Touch) -> Vec3| {
            scale(
                touches.iter().fold([0.; 3], |sum, t| {
                    add(sum, scale(f(t), dot(t.impulse, normal)))
                }),
                1. / push,
            )
        };
        let (centre, speed) = (mean(&|t| t.at), mean(&|t| t.velocity));
        let slip = sub(speed, scale(normal, dot(speed, normal)));
        Some(Self {
            touches,
            normal,
            total,
            push,
            centre,
            slip,
            dt,
        })
    }
    pub fn push(&self) -> f64 {
        self.push
    }
    /// The load of a side that lies flat.
    fn flat(&self, side: &Rect) -> Contact {
        let forward = unit_or(
            sub(side.along, scale(self.normal, dot(side.along, self.normal))),
            X,
        );
        let to = sub(side.middle, self.centre);
        let spans = [(forward, 0), (cross(self.normal, forward), 1)].map(|(axis, i)| {
            let middle = dot(to, axis);
            [middle - side.half[i], middle + side.half[i]]
        });
        self.contact(forward, spans, EDGE)
    }
    /// The load of an edge, a point or a curve, or of a side for a moment.
    fn sharp(&self, foot: &Footing, round: f64) -> Contact {
        let n = self.normal;
        let u = unit_or(self.slip, unit_or(cross(Z, n), X));
        let v = cross(n, u);
        let points = self
            .touches
            .iter()
            .map(|t| sub(t.at, self.centre))
            .map(|at| [dot(at, u), dot(at, v)]);
        let (way, spans) = outline(points.collect());
        // An edge or a curve that has sunk bears on this width.
        let edge = (2. * foot.sunk)
            .max(2. * (2. * round * foot.sunk).sqrt())
            .max(EDGE);
        self.contact(add(scale(u, way[0]), scale(v, way[1])), spans, edge)
    }
    /// One load for all of it. The soil that gives way then flows out from under
    /// the whole and not from one corner to the next. `spans` say from where to
    /// where it reaches from the load, forward and to the side.
    fn contact(&self, forward: Vec3, spans: [[f64; 2]; 2], edge: f64) -> Contact {
        // Under a rigid base the pressure falls in a line from one side to the
        // other. With the load within the middle third all of it bears,
        // otherwise three times the distance from the load to the nearer side.
        let [(a, length), (b, width)] = spans.map(|[low, high]| {
            let (middle, half) = (0.5 * (low + high), 0.5 * (high - low).max(edge));
            // The rectangle stands for a form that may have corners beyond it. A load on one
            // of those stands on the rim and not outside, where the width would be below 0.
            let (low, high) = ((middle - half).min(0.), (middle + half).max(0.));
            let (low, high) = (
                low.max(-2. * high.max(edge / 6.)),
                high.min(2. * (-low).max(edge / 6.)),
            );
            (0.5 * (low + high), high - low)
        });
        let side = cross(self.normal, forward);
        let point = add(self.centre, add(scale(forward, a), scale(side, b)));
        let moment = self.touches.iter().fold([0.; 3], |sum, t| {
            add(sum, cross(sub(t.at, point), t.impulse))
        });
        let force = self.push / self.dt;
        Contact {
            point,
            normal: self.normal,
            forward,
            impulse: scale(self.total, -1.),
            moment: scale(moment, -1.),
            normal_load: force,
            pressure: force / (length * width),
            slip_speed: dot(self.slip, forward),
            lateral_speed: dot(self.slip, side),
            hub_speed: norm(self.slip),
            length,
            width,
            dt: self.dt,
            ..Contact::default()
        }
    }
}

/// The ground around a bubble.
pub(crate) struct Bed<'a> {
    pub origin: Location,
    pub land: &'a mut Land,
    /// What it has felt of late over what it bears now.
    pub felt: f64,
    /// It gives way to this depth at most, m: no faster than the body can follow.
    pub most: f64,
}
impl Bed<'_> {
    pub fn sharp(&mut self, patch: &Patch, round: f64, foot: &mut Footing) {
        // The width follows from the depth and the depth from the pressure on that
        // width. A step of a third settles even for a point, where the pressure
        // falls with the square of the depth.
        for _ in 0..12 {
            let contact = patch.sharp(foot, round);
            let depth = (foot.sunk.powi(2) * self.strength(&contact).0.clamp(1e-4, 1.)).cbrt();
            let settles = (depth / foot.sunk - 1.).abs() < 0.02;
            foot.sunk = depth;
            if settles {
                break;
            }
        }
        foot.sunk = foot.sunk.min(self.most.max(1e-4));
        self.give(patch.sharp(foot, round), 0., foot);
    }
    /// How far the ground under a flat side goes down as a whole, in m.
    /// `borne` is the pressure that it has long given way to, Pa. What lies in a bed that
    /// old cannot dig itself in with an edge: the ground beside it holds it upright. So all
    /// of the side counts and not only what bears.
    pub fn flat(&mut self, patch: &Patch, side: &Rect, borne: f64, foot: &mut Footing) -> f64 {
        let contact = patch.flat(side);
        let area = (2. * side.half[0]) * (2. * side.half[1]);
        if self.felt * contact.normal_load <= borne * area {
            (_, foot.grip, foot.roll) = self.strength(&contact);
            return 0.;
        }
        let bears = Rect {
            middle: contact.point,
            half: [0.5 * contact.length, 0.5 * contact.width],
            along: contact.forward,
            out: scale(contact.normal, -1.),
        };
        let cells = cover(self.origin, &bears, 0.);
        let before: Vec<f64> = cells.iter().map(|c| self.land.bed(c.0)).collect();
        self.give(contact, borne, foot);
        // A cell goes down by its covered share of what the whole does.
        let [fell, all] =
            cells
                .iter()
                .zip(before)
                .fold([0.; 2], |[fell, all], ((cell, share), old)| {
                    [
                        fell + share * (old - self.land.bed(*cell)),
                        all + share * share,
                    ]
                });
        if all > 0. { (fell / all).max(0.) } else { 0. }
    }
    /// How deep a load goes, m, what shear its place bears over the pressure, and
    /// what it takes to roll there over the load.
    fn strength(&mut self, contact: &Contact) -> (f64, f64, f64) {
        let pressure = self.felt * contact.pressure;
        self.land
            .meet(self.origin.translated(contact.point), |ground, local| {
                let [x, _, z] = add(contact.point, self.origin.relative_to(local));
                let strength = ground.strength(x, z, pressure, contact.length.min(contact.width));
                strength.map_or((0., 0.6, 0.), |s| {
                    (s.sinkage, s.shear_pa / pressure, s.rolling)
                })
            })
    }
    /// `borne` as in `flat`. Whatever that made the ground go down is behind it.
    fn give(&mut self, contact: Contact, borne: f64, foot: &mut Footing) {
        let (sinkage, grip, roll) = self.strength(&contact);
        (foot.grip, foot.roll) = (grip, roll);
        let already = if borne > 0. {
            let pressure = borne / self.felt;
            self.strength(&Contact {
                pressure,
                ..contact
            })
            .0
        } else {
            0.
        };
        let sinkage = (sinkage - already).clamp(0., self.most);
        // What slides on comes to ground that has not given way yet.
        let stays =
            (1. - contact.hub_speed * contact.dt / contact.length.max(contact.width)).max(0.);
        foot.gave = foot.gave.max(sinkage * stays);
        let (normal_load, pressure) = (
            self.felt * contact.normal_load,
            self.felt * contact.pressure,
        );
        self.land
            .meet(self.origin.translated(contact.point), |ground, local| {
                let point = add(contact.point, self.origin.relative_to(local));
                let under = Underside::block(contact.length, contact.width);
                let goes = Contact {
                    target_sinkage: Some(sinkage),
                    ..contact
                };
                ground.apply_shape(
                    Contact {
                        point,
                        sinkage,
                        normal_load,
                        pressure,
                        ..goes
                    },
                    &under,
                );
            });
    }
}
/// The smallest rectangle around some points: the way along its first side, and
/// from where to where they reach along both.
pub(crate) fn outline(mut points: Vec<[f64; 2]>) -> ([f64; 2], [[f64; 2]; 2]) {
    let turns = |a: [f64; 2], b: [f64; 2], c: [f64; 2]| {
        (b[0] - a[0]) * (c[1] - a[1]) - (b[1] - a[1]) * (c[0] - a[0])
    };
    points.sort_by(|a, b| a[0].total_cmp(&b[0]).then(a[1].total_cmp(&b[1])));
    // Their hull, one side and then the other (Andrew 1979).
    let mut hull: Vec<[f64; 2]> = Vec::with_capacity(points.len() + 1);
    for back in [false, true] {
        let start = hull.len();
        for i in 0..points.len() {
            let p = points[if back { points.len() - 1 - i } else { i }];
            while hull.len() >= start + 2
                && turns(hull[hull.len() - 2], hull[hull.len() - 1], p) <= 0.
            {
                hull.pop();
            }
            hull.push(p);
        }
        hull.pop();
    }
    let spans = |[x, y]: [f64; 2]| {
        [[x, y], [-y, x]].map(|way| {
            let along = points.iter().map(|p| p[0] * way[0] + p[1] * way[1]);
            along.fold([f64::INFINITY, f64::NEG_INFINITY], |[low, high], a| {
                [low.min(a), high.max(a)]
            })
        })
    };
    let mut best = ([1., 0.], spans([1., 0.]));
    let area = |s: [[f64; 2]; 2]| (s[0][1] - s[0][0] + EDGE) * (s[1][1] - s[1][0] + EDGE);
    for (i, a) in hull.iter().enumerate() {
        let b = hull[(i + 1) % hull.len()];
        let far = (b[0] - a[0]).hypot(b[1] - a[1]);
        if far > EDGE {
            let way = [(b[0] - a[0]) / far, (b[1] - a[1]) / far];
            let here = spans(way);
            // A tie stays with the first, whatever the last bits say.
            if area(here) < area(best.1) - 1e-9 {
                best = (way, here);
            }
        }
    }
    best
}
/// How the ground holds one body in this tick.
#[derive(Clone, Copy, Debug, Default)]
pub(crate) struct Hold {
    /// Friction, which differs from place to place.
    pub grip: f64,
    /// The share of its speed with which the ground gives it back.
    pub bounce: f64,
    pub seat: Option<Held>,
    pub gone: Option<Gone>,
    /// Whether nothing around the seat stands higher than it.
    pub clear: bool,
}
/// Where a body does not meet the ground of the world, because it digs itself in
/// or stands in a pit of its own.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Gone {
    pub low: [f64; 2],
    pub high: [f64; 2],
    /// Ground that stands higher than this it does meet, m.
    pub top: f64,
}
impl Gone {
    fn has(&self, [x, y, z]: Vec3) -> bool {
        y < self.top + 0.05
            && x >= self.low[0]
            && x <= self.high[0]
            && z >= self.low[1]
            && z <= self.high[1]
    }
}
/// The ground as the engine asks for it, by the index of the body.
pub(crate) struct Holds<'a> {
    pub holds: &'a [Hold],
    pub entries: &'a Entries,
    pub law: &'a Friction,
    pub land: &'a Land,
    pub origin: Location,
    pub air: &'a Field<Air>,
    pub time: Time,
}
/// Marks a body that came in this tick and has no slot yet. It has the index of the one
/// that it was part of, and meets the ground of the world all the same.
pub(crate) const FRESH: u128 = 1 << 32;
impl Holds<'_> {
    fn of(&self, body: &engine::RigidBody) -> Option<Hold> {
        if body.user_data & FRESH != 0 {
            return Some(Hold {
                grip: Footing::default().grip,
                ..Hold::default()
            });
        }
        self.holds.get(body.user_data as u32 as usize).copied()
    }
    fn temperature(&self, at: Location) -> f64 {
        self.air.at(at, 0., self.time).temperature - unit::celsius(0.)
    }
    fn pair(
        &self,
        context: &mut engine::ContactModificationContext,
        bodies: [engine::RigidBodyHandle; 2],
    ) {
        // Guests have no slot in Entries. Only their sheet panels opt in.
        let [a, b] = [context.collider1, context.collider2].map(|c| {
            context.colliders[c]
                .active_hooks()
                .contains(engine::ActiveHooks::MODIFY_SOLVER_CONTACTS)
        });
        if !a || !b {
            return;
        }
        let guests = [context.collider1, context.collider2]
            .map(|c| context.colliders[c].collision_groups().memberships == crate::guest::THEIRS);
        if guests == [true, true]
            && let Some(m) = context.rigid_mut()
        {
            *m.restitution = self.law.panels;
        }
        if !self.law.enabled || guests.contains(&true) {
            return;
        }
        let [Some(a), Some(b)] =
            bodies.map(|h| self.entries.solid(context.bodies[h].user_data as u32))
        else {
            return;
        };
        let (Some(one), Some(two), Some(m)) = (a.surface, b.surface, context.rigid_mut()) else {
            return;
        };
        if let Some(c) = m.solver_contacts.first() {
            let at = self
                .origin
                .translated(((c.anchor1 + c.anchor2) * 0.5).to_array());
            *m.friction = self
                .law
                .pair(one, two, a.wet.max(b.wet), self.temperature(at));
        }
    }
}
impl engine::PhysicsHooks for Holds<'_> {
    /// Nobody else meets the pit or the plate of a body, and it meets the ground of
    /// the world only where it has none of its own.
    fn filter_contact_pair(&self, pair: &engine::PairFilterContext) -> Option<engine::SolverFlags> {
        // Two bodies enter this hook only for a tyre. Its own suspension
        // solver bears on rigid shapes except breakable rods and other guests.
        if let (Some(a), Some(b)) = (pair.rigid_body1, pair.rigid_body2) {
            let guest = |c: engine::ColliderHandle| {
                pair.colliders[c].collision_groups().memberships == crate::guest::THEIRS
            };
            let (g1, g2) = (guest(pair.collider1), guest(pair.collider2));
            if g1 == g2 {
                return Some(engine::SolverFlags::COMPUTE_RIGID_IMPULSES);
            }
            let own = if g1 { b } else { a };
            let frail = self
                .entries
                .get_by_index(pair.bodies[own].user_data as u32)
                .is_some_and(|e| e.frail.is_some());
            return frail.then_some(engine::SolverFlags::COMPUTE_RIGID_IMPULSES);
        }
        let first = pair.rigid_body1.is_some();
        let body = &pair.bodies[pair.rigid_body1.or(pair.rigid_body2)?];
        // A sleeping body is already watched by `Bubble::listen` for ground motion under it;
        // laying a floor tile for a neighbour must not wake untouched sleepers on the same tile.
        if body.is_sleeping() {
            return None;
        }
        let (index, hold) = (body.user_data as u32, self.of(body)?);
        let meets = match Part::of(
            pair.colliders[if first {
                pair.collider2
            } else {
                pair.collider1
            }]
            .user_data,
        ) {
            Part::World => !hold.clear,
            Part::Pit(owner) => owner == index && hold.seat.is_none(),
            Part::Plate(owner) => owner == index && hold.seat.is_some(),
        };
        meets.then_some(engine::SolverFlags::COMPUTE_RIGID_IMPULSES)
    }
    fn modify_solver_contacts(&self, context: &mut engine::ContactModificationContext) {
        if let (Some(a), Some(b)) = (context.rigid_body1, context.rigid_body2) {
            return self.pair(context, [a, b]);
        }
        let first = context.rigid_body1.is_some();
        let Some(body) = context
            .rigid_body1
            .or(context.rigid_body2)
            .and_then(|b| context.bodies.get(b))
        else {
            return;
        };
        let Some(hold) = self.of(body) else {
            return;
        };
        let part = Part::of(
            context.colliders[if first {
                context.collider2
            } else {
                context.collider1
            }]
            .user_data,
        );
        let solid = self.entries.solid(body.user_data as u32);
        let Some(manifold) = context.rigid_mut() else {
            return;
        };
        *manifold.restitution = 0.;
        if part == Part::World {
            *manifold.restitution = hold.bounce;
            let ends = |c: &engine::SolverContact| {
                if first {
                    [c.anchor1, c.anchor2]
                } else {
                    [c.anchor2, c.anchor1]
                }
                .map(|v| v.to_array())
            };
            manifold.solver_contacts.retain(|c| {
                let [own, ground] = ends(c);
                !hold.gone.as_ref().is_some_and(|g| g.has(ground))
                    && !hold.seat.as_ref().is_some_and(|s| s.covers(own, ground))
            });
        }
        // One coefficient serves the whole manifold. Sample its centre after
        // removing contacts that the body's own pit or plate replaces.
        let contacts = &manifold.solver_contacts;
        let mut interface = 2. * *manifold.friction;
        if self.law.enabled
            && !contacts.is_empty()
            && let Some(solid) = solid
            && let Some(face) = solid.surface
        {
            let sum = contacts.iter().fold(engine::Vector::ZERO, |sum, c| {
                sum + if first { c.anchor2 } else { c.anchor1 }
            });
            let at = self
                .origin
                .translated((sum / contacts.len() as f64).to_array());
            let (ground, wet, temp) = self.law.at(self.land, at, || self.temperature(at));
            interface = self.law.pair(face, ground, solid.wet.max(wet), temp);
        }
        // Either the two surfaces slip or the weaker bed shears first.
        *manifold.friction = hold.grip.min(interface);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A stone with many corners once stood on one beyond the rectangle of its foot. The
    /// ground bore it with a pressure below 0, so it had less than no friction and flew off.
    #[test]
    fn a_load_beyond_its_foot_has_a_pressure() {
        let side = Rect {
            middle: [0.; 3],
            out: [0., -1., 0.],
            along: X,
            half: [0.2, 0.1],
        };
        for at in [
            [0.3, 0., 0.],
            [0., 0., -0.15],
            [-0.25, 0., 0.13],
            [0.1, 0., 0.],
        ] {
            let touch = Touch {
                normal: Y,
                at,
                impulse: [0., 2., 0.],
                velocity: [0.; 3],
            };
            let touches = [touch];
            let patch = Patch::new(&touches, Y, 0.01).expect("it bears");
            let bears = patch.flat(&side);
            assert!(
                bears.length > 0. && bears.width > 0. && bears.pressure > 0.,
                "{} by {} m at {at:?}",
                bears.length,
                bears.width
            );
        }
    }
    /// All touches of a body are gone through plane by plane until none is left.
    #[test]
    fn every_touch_finds_a_plane() {
        let none = [0.; 3];
        for odd in [none, [f64::NAN; 3], [0.3, 0.3, 0.]] {
            let normals = [odd, [0., 1., 0.], [0.1, 0.99, 0.], odd, [1., 0., 0.]];
            let mut all = normals.map(|normal| {
                (
                    (),
                    Touch {
                        normal,
                        at: none,
                        impulse: none,
                        velocity: none,
                    },
                )
            });
            let (mut rest, mut turns) = (&mut all[..], 0);
            while !rest.is_empty() && turns < 9 {
                let count = alike(rest, crate::tuning::Motion::default().plane_cos);
                rest = &mut rest[count..];
                turns += 1;
            }
            assert!(turns < 9, "{odd:?} never comes to an end");
        }
    }
}
