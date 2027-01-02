//! Offer the moving stems to the solver of the wheels, which knows hub, fork and rim. What it pushes
//! comes back to the wood.
use super::*;
use crate::{around::nearest, moving::Response};
use oxel_ground::{Mould, Obstacles, SolidHit};
use oxel_systems::{
    math::{Quat, Vec3},
    pieces::Gives,
};
use std::sync::Mutex;

/// Where the joints of a stem were, by their height on it: a break within the tick adds joints and
/// gives the top its own slot, and both parts ask for it.
#[derive(Clone)]
pub(super) struct Start {
    origin: Location,
    links: Vec<(f64, DVec3, DQuat)>,
}
impl Start {
    fn at(&self, height: f64) -> (DVec3, DQuat) {
        let mut below = self.links.iter().rev();
        let &(z, foot, q) = below.find(|l| l.0 <= height).expect("on this stem");
        (foot + q * ((height - z) * DVec3::Y), q)
    }
}

pub(super) struct Wheels {
    dt: f64,
    state: Mutex<(f64, Vec<StemMotion>)>,
}
struct StemMotion {
    slot: Slot,
    asleep: bool,
    origin: Location,
    answer: Response,
    foot: [DVec3; 2],
    links: Vec<Bar>,
    /// Fraction of the tick, change in speed of the foot and spins of the links.
    pushes: Vec<(f64, Vec<DVec3>)>,
}
struct Bar {
    /// Fractions of the link between which the wood still bears a load.
    solid: [f64; 2],
    reach: [DVec3; 2],
    roll: f64,
    radius: [f64; 2],
}
struct Part {
    solid: [f64; 2],
    ends: [DVec3; 2],
    arm: DVec3,
    speed: DVec3,
    delta: DVec3,
    spin: DVec3,
    radius: [f64; 2],
}
impl Part {
    /// The arm of a place and its speed, for the chain as it was factored: a push along a link that
    /// has swung since would give it a false roll.
    fn at(&self, point: DVec3) -> (DVec3, DVec3) {
        let [a, b] = self.ends;
        let way = b - a;
        let f = ((point - a).dot(way) / way.length_squared()).clamp(0., 1.);
        let across = point - a - f * way;
        // The lever starts at the joint, even when that end has split.
        let [low, high] = self.solid;
        let f = low + f * (high - low);
        (
            f * self.arm + across,
            self.speed + f * self.delta + self.spin.cross(across),
        )
    }
    fn travel(&self, dt: f64) -> f64 {
        dt * self.speed.length().max((self.speed + self.delta).length())
    }
    fn near(&self, reach: f64) -> Option<f64> {
        let [a, b] = self.ends;
        let way = b - a;
        let s = (-a.dot(way) / way.length_squared()).clamp(0., 1.);
        let [r, t] = self.radius;
        ((a + s * way).length_squared() <= (reach + r.max(t)).powi(2)).then_some(r + (t - r) * s)
    }
}
impl StemMotion {
    fn change(&self, i: usize, t: f64, dt: f64) -> [DVec3; 2] {
        let past = self.pushes.iter().filter(|(when, _)| *when <= t);
        past.fold([DVec3::ZERO; 2], |[d, v], (when, du)| {
            [d + du[i] * ((t - when) * dt), v + du[i]]
        })
    }
    fn parts(&self, origin: Location, t: f64, dt: f64) -> impl Iterator<Item = (usize, Part)> + '_ {
        let [d, v] = self.change(0, t, dt);
        let [a, b] = self.foot;
        let mut point = DVec3::from_array(self.origin.relative_to(origin)) + a.lerp(b, t) + d;
        let mut speed = (b - a) / dt + v;
        let parts = self.links.iter().enumerate().map(move |(i, link)| {
            // Between the joints: even a bar that rolls fast can have an end held by a line.
            let [a, b] = link.reach;
            let [d, w] = self.change(i + 1, t, dt);
            let drift = (b - a) / dt;
            let arm = a.lerp(b, t) + d.cross(b);
            let axis = b.normalize();
            let part = Part {
                ends: link.solid.map(|s| point + s * arm),
                solid: link.solid,
                arm: b,
                speed,
                delta: drift + w.cross(b),
                spin: axis * link.roll + axis.cross(drift) / b.length() + w,
                radius: link.radius,
            };
            point += arm;
            speed += part.delta;
            (i, part)
        });
        parts.filter(|(_, part)| part.ends[0] != part.ends[1])
    }
}

impl Woods {
    /// Where the loose stems are that a vehicle can reach in this tick.
    pub(super) fn before_wheels(&self, visitors: &[Visitor], dt: f64) -> BTreeMap<Slot, Start> {
        let mut starts = BTreeMap::new();
        if self.awake.is_empty() && self.asleep.is_empty() {
            return starts;
        }
        let wheeled = |v: &&Visitor| v.guest.name & Guest::WHEELS != 0;
        for v in visitors.iter().filter(wheeled) {
            let reach = v.guest.size + dt * v.guest.speed.length();
            let awake = self.awake.iter();
            let awake = awake.map(|&slot| (slot, self.pieces.get(slot).expect("a piece")));
            for (slot, p) in awake.chain(self.ends_near(v.origin, reach)) {
                let (trunk, here) = (&p.body, p.origin.chart == v.origin.chart);
                let free = !trunk.is_rooted() && !trunk.struck_by_vehicle();
                if !free || !here || starts.contains_key(&slot) {
                    continue;
                }
                let from = DVec3::from_array(v.origin.relative_to(p.origin));
                if trunk.nears(from, reach + trunk.tree.dbh + dt * trunk.speed.length()) {
                    let links = trunk.links.iter().zip(trunk.joints());
                    let links = links.map(|(l, at)| (l.from, at, l.turn)).collect();
                    let origin = p.origin;
                    starts.insert(slot, Start { origin, links });
                }
            }
        }
        starts
    }
    pub(super) fn offer(&mut self, out: &mut Outside) {
        let dt = out.over.dt();
        let mut stems = vec![];
        for (slot, start) in std::mem::take(&mut self.starts) {
            if self.pieces.get(slot).is_none() {
                continue;
            }
            let around = self.look(slot, out);
            let fixed =
                |r: &(Slot, &Rope)| r.1.on == Which::Piece(slot) && matches!(r.1.to, End::Place(_));
            let ropes: Vec<Slot> = self.ropes.iter().filter(fixed).map(|r| r.0).collect();
            let mut cables = self.cables(slot, &ropes, &[], &[]);
            let p = self.pieces.get(slot).expect("a piece");
            let body = &p.body;
            let Some(answer) = body.response(dt, &Met(&around, &mut [], &mut cables)) else {
                continue;
            };
            let bar = |(i, l): (usize, &Link)| {
                let span = body.sound_span(i);
                Bar {
                    solid: span.map(|s| s / l.long),
                    reach: [start.at(l.from).1, l.turn].map(|q| q * (l.long * DVec3::Y)),
                    roll: l.spin.dot(l.axis()),
                    radius: span.map(|s| 0.5 * body.tree.diameter(l.from + s)),
                }
            };
            let from = DVec3::from_array(start.origin.relative_to(p.origin));
            stems.push(StemMotion {
                slot,
                asleep: p.asleep,
                origin: p.origin,
                answer,
                foot: [from + start.at(body.span()[0]).0, body.at],
                links: body.links.iter().enumerate().map(bar).collect(),
                pushes: vec![],
            });
        }
        if !stems.is_empty() {
            let state = Mutex::new((0., stems));
            let wheels = Arc::new(Wheels { dt, state });
            out.land.add_obstacles(wheels.clone());
            self.wheels = Some(wheels);
        }
    }
    /// Move the stems by what the vehicles pushed.
    pub(in crate::forest) fn follow_wheels(&mut self) {
        let Some(wheels) = self.wheels.take() else {
            return;
        };
        let state = wheels.state.lock().expect("wheel pushes");
        for s in state.1.iter().filter(|s| !s.pushes.is_empty()) {
            self.wake(s.slot);
            let p = self.pieces.get_mut(s.slot).expect("a piece");
            (p.next, p.still) = (None, 0.);
            let body = &mut p.body;
            let [d, v] = s.change(0, 1., wheels.dt);
            body.at += d;
            body.speed += v;
            for (i, l) in body.links.iter_mut().enumerate() {
                let [d, w] = s.change(i + 1, 1., wheels.dt);
                l.turn = (DQuat::from_scaled_axis(d) * l.turn).normalize();
                l.spin += w;
            }
        }
    }
}
impl Wheels {
    fn reaches(&self, at: Location, reach: f64, moving_only: bool) -> bool {
        let state = self.state.lock().expect("wheel pushes");
        state.1.iter().any(|s| {
            s.origin.chart == at.chart
                && (!moving_only || !s.asleep || !s.pushes.is_empty())
                && s.parts(at, state.0, self.dt).any(|(_, p)| {
                    p.near(DVec3::splat(reach).length() + p.travel(self.dt))
                        .is_some()
                })
        })
    }
    fn hits(
        &self,
        at: Location,
        grip: f64,
        mut test: impl FnMut(&Part) -> Option<(DVec3, DVec3, f64)>,
        send: &mut dyn FnMut(SolidHit, f64),
    ) {
        let state = self.state.lock().expect("wheel pushes");
        let (t, stems) = &*state;
        let mut hits = vec![];
        let mut id = 0;
        for s in stems {
            let here = (s.origin.chart == at.chart).then(|| s.parts(at, *t, self.dt));
            let parts = here.into_iter().flatten();
            let contacts = parts.filter_map(|(i, p)| Some((i, test(&p)?, p)));
            // Neighbours share a joint, and a wheel bears on the one that stands out most.
            let best = contacts.min_by(|a, b| a.1.2.total_cmp(&b.1.2));
            if let Some((i, (point, n, gap), part)) = best {
                let (arm, velocity) = part.at(point);
                let velocity = velocity.to_array();
                let hit = SolidHit {
                    arm: point.to_array(),
                    normal: n.to_array(),
                    body: Some(id + i),
                    velocity,
                    drift: velocity,
                    spin: part.spin.to_array(),
                    mobility: s.answer.mobility(i, arm).to_cols_array_2d(),
                    friction: Some(grip),
                };
                hits.push((hit, gap));
            }
            id += s.links.len();
        }
        drop(state);
        for (hit, gap) in hits {
            send(hit, gap);
        }
    }
}
impl Obstacles for Wheels {
    fn moves(&self) -> bool {
        true
    }
    fn advance(&self, alpha: f64) {
        self.state.lock().expect("wheel pushes").0 = alpha;
    }
    fn near(&self, at: Location, reach: f64) -> bool {
        self.reaches(at, reach, false)
    }
    fn moving_near(&self, at: Location, reach: f64) -> bool {
        self.reaches(at, reach, true)
    }
    fn contacts(
        &self,
        hub: Location,
        tyre: &Mould,
        axle: Vec3,
        travel: f64,
        send: &mut dyn FnMut(SolidHit),
    ) {
        self.hits(
            hub,
            Gives::TYRE.grip,
            |p| {
                let travel = travel + p.travel(self.dt);
                let r = p.near(tyre.reach() + travel)?;
                let (arm, n, gap) = tyre.bar(axle, p.ends.map(|x| x.to_array()), r);
                (gap <= travel).then_some((DVec3::from_array(arm), DVec3::from_array(n), gap))
            },
            &mut |hit, _| send(hit),
        );
    }
    fn hull(
        &self,
        at: Location,
        turn: Quat,
        shell: &[[Vec3; 2]],
        travel: f64,
        send: &mut dyn FnMut(SolidHit, f64),
    ) {
        let turn = DQuat::from_array(turn);
        self.hits(
            at,
            Gives::SHEET.grip,
            |p| {
                let travel = travel + p.travel(self.dt);
                let [a, b] = p.ends.map(|end| turn.conjugate() * end);
                let hit = |bounds: &[Vec3; 2]| {
                    let [low, high] = bounds.map(DVec3::from_array);
                    let s = nearest(a, b, low, high);
                    let r = p.radius[0] + s * (p.radius[1] - p.radius[0]);
                    let axis = a.lerp(b, s);
                    let toward = axis.clamp(low, high) - axis;
                    let gap = toward.length() - r;
                    let inward = || (0.5 * (low + high) - axis).normalize_or(DVec3::Y);
                    let n = toward.try_normalize().unwrap_or_else(inward);
                    (gap <= travel).then_some((turn * (axis + r * n), turn * n, gap))
                };
                let hits = shell.iter().filter_map(hit);
                hits.min_by(|a, b| a.2.total_cmp(&b.2))
            },
            send,
        );
    }
    fn push(&self, mut body: usize, point: Location, _normal: Vec3, impulse: Vec3) -> Vec3 {
        let mut state = self.state.lock().expect("wheel pushes");
        let (t, stems) = &mut *state;
        for s in stems {
            if body >= s.links.len() {
                body -= s.links.len();
                continue;
            }
            let mut parts = s.parts(point, *t, self.dt);
            let (_, part) = parts.find(|(i, _)| *i == body).expect("the link");
            let (arm, _) = part.at(DVec3::ZERO);
            drop(parts);
            let push = DVec3::from_array(impulse);
            let du: Vec<DVec3> = s.answer.take(body, arm, push).collect();
            let dw = du[body + 1];
            s.pushes.push((*t, du));
            return dw.to_array();
        }
        unreachable!("a link met by a wheel")
    }
}
