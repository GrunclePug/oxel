//! A stand-in's rotation is integrated about its own moving centre.
//! Inferring the two blows separately from the final rotations loses
//! part of the couple. Read the solved impulses at one common point.
use crate::guest::Guest;
use oxel_ground::Location;
use oxel_systems::{Six, Slot, math::*, pieces::Seen};
use rapier3d_f64::prelude as engine;
use std::collections::BTreeMap;

#[derive(Default)]
pub(super) struct Pairs(BTreeMap<(u32, u32), End>);
struct End {
    slot: Slot,
    at: Location,
    travel: Vec3,
    drift: Vec3,
    correction: Vec3,
    contacts: usize,
    push: [Six; 2],
    hit: bool,
}
impl End {
    // Move the contact now, then cancel the push at the end of the tick
    // where the moving pair has carried it.
    fn correct(&mut self, arm: Vec3, by: Vec3, drift: Vec3) {
        self.give(arm, by, [0.; 3], 1., [0.; 3]);
        self.give(arm, scale(by, -1.), [0.; 3], 0., drift);
    }
    fn give(&mut self, arm: Vec3, impulse: Vec3, couple: Vec3, left: f64, travel: Vec3) {
        // The mean kick moves the owners through this tick in their
        // moving frame. The complete moment is about their original
        // positions. Include common travel to the point of impact here,
        // before the outstanding impulse is shifted at the next tick.
        let turn = add(cross(arm, impulse), couple);
        let all = add(turn, cross(travel, impulse));
        let [mean, full] = &mut self.push;
        for k in 0..3 {
            mean[k] += left * impulse[k];
            mean[k + 3] += left * turn[k];
            full[k] += impulse[k];
            full[k + 3] += all[k];
        }
    }
}
impl Pairs {
    pub fn enter(&mut self, handle: engine::RigidBodyHandle, slot: Slot, at: Location) {
        self.0.insert(
            handle.into_raw_parts(),
            End {
                slot,
                at,
                travel: [0.; 3],
                drift: [0.; 3],
                correction: [0.; 3],
                contacts: 0,
                push: [[0.; 6]; 2],
                hit: false,
            },
        );
    }
    pub fn struck(&self, handle: engine::RigidBodyHandle) -> bool {
        self.0.get(&handle.into_raw_parts()).is_some_and(|c| c.hit)
    }
    pub fn deliver(&self, guests: &mut Seen<Guest>) {
        for c in self.0.values().filter(|c| c.hit) {
            guests
                .get_mut(c.slot)
                .expect("a guest in this bubble")
                .strike(c.at, c.push);
        }
    }
    pub fn before(&mut self, world: &engine::PhysicsWorld, origin: Location) {
        if self.0.len() < 2 {
            return;
        }
        for (&(i, generation), end) in &mut self.0 {
            let handle = engine::RigidBodyHandle::from_raw_parts(i, generation);
            end.travel = sub(
                world.bodies[handle].translation().to_array(),
                end.at.relative_to(origin),
            );
        }
    }
    pub fn collect(
        &mut self,
        world: &engine::PhysicsWorld,
        origin: Location,
        dt: f64,
        remaining: f64,
    ) {
        if self.0.len() < 2 {
            return;
        }
        // Include the solver's correction of overlap in this tick's
        // travel, without adding to the blow carried into the next tick.
        for (&(i, generation), end) in &mut self.0 {
            let handle = engine::RigidBodyHandle::from_raw_parts(i, generation);
            let body = &world.bodies[handle];
            let went = sub(body.translation().to_array(), end.at.relative_to(origin));
            let predicted = add(
                end.travel,
                scale(body.linvel().to_array(), world.integration_parameters.dt),
            );
            end.drift = scale(body.linvel().to_array(), dt);
            end.correction = scale(sub(went, predicted), body.mass() / dt);
            end.contacts = 0;
        }
        for pair in world.contact_pairs().filter(|p| p.has_any_active_contact()) {
            let n = pair
                .solver_manifolds()
                .iter()
                .map(|m| m.data.solver_contacts.len())
                .sum::<usize>();
            for collider in [pair.collider1, pair.collider2] {
                if let Some(h) = world.colliders[collider].parent()
                    && let Some(end) = self.0.get_mut(&h.into_raw_parts())
                {
                    end.contacts += n;
                }
            }
        }
        for pair in world.contact_pairs().filter(|p| p.has_any_active_contact()) {
            let handles =
                [pair.collider1, pair.collider2].map(|c| world.colliders.get(c)?.parent());
            let [a, b] = handles
                .map(|h| h.map(|handle| handle.into_raw_parts()))
                .map(|h| h.filter(|k| self.0.contains_key(k)));
            if a.is_none() && b.is_none()
                || handles
                    .into_iter()
                    .flatten()
                    .all(|h| world.bodies[h].is_sleeping())
            {
                continue;
            }
            // A guest can hit a third body in the same step. Keep its
            // impulse too, but use the ordinary stand-in path unless the
            // guest actually met another guest.
            // A separating contact may have zero impulse. Even then,
            // inferring a blow from the free rotation would add torque.
            let delta = a.zip(b).map(|(x, y)| {
                self.0.get_mut(&x).expect("first guest").hit = true;
                self.0.get_mut(&y).expect("second guest").hit = true;
                self.0[&y].at.relative_to(self.0[&x].at)
            });
            let travel = match (a, b) {
                (Some(x), Some(y)) => scale(add(self.0[&x].travel, self.0[&y].travel), 0.5),
                (Some(x), None) | (None, Some(x)) => self.0[&x].travel,
                _ => continue,
            };
            // Share each body's correction over its contacts. The two
            // ends must agree on one impulse and one moving point.
            let (correction, drift) = a.zip(b).map_or(([0.; 3], [0.; 3]), |(x, y)| {
                let share = |e: &End| scale(e.correction, 0.5 / e.contacts.max(1) as f64);
                let (l, r) = (&self.0[&x], &self.0[&y]);
                (sub(share(l), share(r)), scale(add(l.drift, r.drift), 0.5))
            });
            for m in pair.solver_manifolds() {
                let force = scale(m.data.normal.to_array(), -1.);
                // Only separate the surfaces. Friction and rebound change
                // the final velocity too, but must not pull them together.
                let correction = scale(force, dot(force, correction).max(0.));
                let points = &m.data.solver_contacts;
                let data =
                    |p: &engine::SolverContact| &m.points[p.contact_indices()[0] as usize].data;
                let Some(first) = points.first().map(data) else {
                    continue;
                };
                // Bubble takes one solver iteration per short step with
                // simplified friction. The tangent and twist are shared
                // by the whole patch at the mean of its anchors.
                let rub = first.warmstart_tangent_world.to_array();
                let twist = scale(force, first.warmstart_twist_impulse);
                let part = 1. / points.len() as f64;
                for p in points {
                    let d = data(p);
                    let impulse = add(scale(force, d.impulse), scale(rub, part));
                    let moment = scale(twist, part);
                    if impulse == [0.; 3] && moment == [0.; 3] && correction == [0.; 3] {
                        continue;
                    }
                    let [mut left, mut right] = [d.solver_dp1, d.solver_dp2].map(|v| v.to_array());
                    if let Some(span) = delta {
                        left = scale(add(left, add(span, right)), 0.5);
                        right = sub(left, span);
                    }
                    if let Some(x) = a {
                        let c = self.0.get_mut(&x).expect("first guest");
                        c.give(left, impulse, moment, remaining, travel);
                        c.correct(left, correction, drift);
                    }
                    if let Some(y) = b {
                        let c = self.0.get_mut(&y).expect("second guest");
                        c.correct(right, scale(correction, -1.), drift);
                        c.give(
                            right,
                            scale(impulse, -1.),
                            scale(moment, -1.),
                            remaining,
                            travel,
                        );
                    }
                }
            }
        }
    }
}

/// Sweep conservative boxes along the wider axis. Keep the cell numbers
/// integral even when two convoys are continents apart. Only overlapping
/// boxes pay for a relative position and the old reach test. A sorted list
/// keeps the broad phase from changing the order of the solver's islands.
pub(super) fn nearby(all: &[(Location, f64, f64)], gap: f64, mut visit: impl FnMut(usize, usize)) {
    if all.len() < 2 {
        return;
    }
    let span = [0, 1].map(|k| {
        let mut lo = all[0].0.cell[k];
        let mut hi = lo;
        for (at, _, _) in all {
            lo = lo.min(at.cell[k]);
            hi = hi.max(at.cell[k]);
        }
        hi.abs_diff(lo)
    });
    let axis = usize::from(span[1] > span[0]);
    let mut boxes: Vec<_> = all
        .iter()
        .enumerate()
        .map(|(i, (at, _, reach))| {
            let cells = ((reach + 0.5 * gap) / oxel_ground::CELL).ceil() as i128;
            let low = at.cell.map(|k| k.saturating_sub(cells));
            let high = at.cell.map(|k| k.saturating_add(cells));
            (low, high, i)
        })
        .collect();
    boxes.sort_unstable_by_key(|(lo, _, _)| lo[axis]);
    let mut pairs = Vec::new();
    for (n, &(low, high, i)) in boxes.iter().enumerate() {
        let (a, _, far) = all[i];
        for &(start, end, j) in &boxes[n + 1..] {
            if start[axis] > high[axis] {
                break;
            }
            if start[1 - axis] > high[1 - axis] || end[1 - axis] < low[1 - axis] {
                continue;
            }
            let (b, _, reach) = all[j];
            if a.chart == b.chart && norm(a.relative_to(b)) < far + reach + gap {
                pairs.push((i.min(j), i.max(j)));
            }
        }
    }
    pairs.sort_unstable();
    for (i, j) in pairs {
        visit(i, j);
    }
}

#[test]
fn swept_boxes_keep_exact_pairs_and_order_far_from_the_origin() {
    let base = Location::at_cell(1 << 80, -(1 << 85));
    for axis in [0, 2] {
        let mut fleet: Vec<_> = (0..1000)
            .map(|i| {
                let mut pos = [0.; 3];
                pos[axis] = f64::from(997 * i % 1000) * 9.;
                pos[2 - axis] = f64::from(i % 3) * 5.;
                (base.translated(pos), 2., if i % 11 == 0 { 15. } else { 2. })
            })
            .collect();
        fleet.push((base.translated([0., 20., 0.]), 3., 2.));
        let mut expect = vec![];
        for (i, &(a, _, r)) in fleet.iter().enumerate() {
            for (j, &(b, _, s)) in fleet.iter().enumerate().skip(i + 1) {
                if norm(a.relative_to(b)) < r + s + 1. {
                    expect.push((i, j));
                }
            }
        }
        let mut got = vec![];
        nearby(&fleet, 1., |i, j| got.push((i, j)));
        assert!(!expect.is_empty());
        assert_eq!(got, expect);
    }
}
