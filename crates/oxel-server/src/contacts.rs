//! A host solves the interaction once. Clients only project their own pose
//! against a received partner. An estimate can never push the real body.
use crate::host::Wire;
use crate::measure::percent;
use crate::net::{Drive, Request, Snapshot, loopback::Conditions};
use crate::rig::{Car, DT, Motion, Patch, controls};
use anyhow::{Context, Result, ensure};
use glam::{DQuat, DVec3};
use oxel_boat::{
    body::{Sea, add, wrench},
    designs,
    vessel::Vessel,
};
use oxel_ground::{Brush, Contact, Ground, Location, Tool, systems::ground::Surface};
use oxel_vehicle::{Road, Vehicle};
use std::num::NonZeroU32;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Case {
    Push,
    Tow,
    Deck,
    Dig,
}
const BUMPER: f64 = 4.9;
const ROPE: f64 = 6.5;

impl Case {
    fn input(self, id: usize, tick: u32) -> Drive {
        let power = match self {
            Self::Push => id == 0,
            Self::Tow => id == 1,
            Self::Deck => id == 1,
            Self::Dig => id == 0 && tick > 95,
        };
        Drive {
            seq: tick + 1,
            throttle: if self == Self::Dig && id == 1 && (39..85).contains(&tick) {
                255
            } else if power && (16..145).contains(&tick) {
                175
            } else {
                0
            },
            brake: !(15..150).contains(&tick)
                || (self == Self::Deck && id == 0)
                || (self == Self::Dig && (id == 1 || tick <= 95)),
            steer: 0,
        }
    }

    fn limit(self, distance: f64) -> f64 {
        match self {
            Self::Push => distance.max(BUMPER),
            Self::Tow => distance.min(ROPE),
            _ => distance,
        }
    }
}

/// A straight lane and a single unilateral, longitudinal constraint.
/// Share the minimum correction according to each body's inverse mass.
pub(crate) fn couple(cars: &mut [Car], case: Case) -> bool {
    let gap = cars[1].motion().pos.z - cars[0].motion().pos.z;
    let correction = case.limit(gap) - gap;
    if correction == 0. {
        return false;
    }
    let relative = cars[1].body.velocity[2] - cars[0].body.velocity[2];
    let rates = [cars[0].body.mobility()[2][2], cars[1].body.mobility()[2][2]];
    let sum = rates[0] + rates[1];
    let impulse = if correction * relative < 0. {
        -relative / sum
    } else {
        0.
    };
    for (i, sign) in [-1., 1.].into_iter().enumerate() {
        cars[i]
            .body
            .translate([0., 0., sign * correction * rates[i] / sum]);
        cars[i].body.apply_wrench([0., 0., sign * impulse], [0.; 3]);
    }
    impulse != 0.
}

/// A flat deck at the pickup's berth. Pass wheel loads and their moments
/// back to the hull in world axes at each mechanical substep.
#[derive(Default)]
struct Deck(Vec<Contact>);
impl Ground for Deck {
    fn sample(&self, _: f64, _: f64) -> Surface {
        Surface::default()
    }
    fn apply(&mut self, c: Contact) {
        self.0.push(c);
    }
}
impl Road for Deck {}

struct Ferry {
    boat: Vessel,
    car: Vehicle,
    acceleration: DVec3,
}

impl Ferry {
    fn new() -> Self {
        let mut boat = designs::first(false);
        boat.body.velocity.z = 2.;
        Self {
            boat,
            car: Vehicle::default(),
            acceleration: DVec3::ZERO,
        }
    }

    fn step(&mut self, input: [Drive; 2]) -> ([Motion; 2], bool) {
        let mut deck = Deck::default();
        let berth = DVec3::new(0., 1.1, 5.) - self.boat.centre;
        for d in &mut self.boat.drives {
            d.throttle = f64::from(input[1].throttle) / 255.;
            d.gear = 1.;
        }
        for _ in 0..4 {
            let dt = DT / 4.;
            let hull = &self.boat.body;
            let velocity = hull.velocity;
            let gravity = -9.81 * DVec3::Y;
            let relative = hull.turn.inverse() * (gravity - self.acceleration) - gravity;
            self.car.velocity = (DVec3::from(self.car.velocity) + relative * dt).to_array();
            self.car.step(dt, controls(input[0]), &mut deck);
            self.boat.given = [0.; 6];
            for c in deck.0.drain(..) {
                let arm = hull.turn * (berth + DVec3::from(c.point));
                let impulse = hull.turn * DVec3::from(c.impulse);
                let mut load = wrench(arm, impulse);
                let moment = hull.turn * DVec3::from(c.moment);
                for i in 0..3 {
                    load[3 + i] += moment[i];
                }
                add(&mut self.boat.given, 1. / dt, &load);
            }
            self.boat.step(&Sea::default(), dt);
            self.acceleration = (self.boat.body.velocity - velocity) / dt;
        }
        let hull = &self.boat.body;
        let offset = hull.turn * (berth + DVec3::from(self.car.position));
        let car = Motion {
            pos: hull.at + offset,
            vel: hull.velocity
                + hull.spin.cross(offset)
                + hull.turn * DVec3::from(self.car.velocity),
            turn: (hull.turn * DQuat::from_array(self.car.orientation)).to_array(),
            spin: (hull.spin + hull.turn * DVec3::from(self.car.angular_velocity)).to_array(),
        };
        let boat = Motion {
            pos: hull.at,
            vel: hull.velocity,
            turn: hull.turn.to_array(),
            spin: hull.spin.to_array(),
        };
        ([car, boat], self.car.wheels.iter().any(|w| w.grounded))
    }
}

struct Pair {
    patch: Patch,
    case: Case,
}

impl Pair {
    fn new(case: Case) -> Self {
        let other = match case {
            Case::Push => Car::new(1, 0., BUMPER + 0.18),
            Case::Tow => Car::new(1, 0., ROPE - 0.3),
            _ => Car::new(1, 3.1, 0.),
        };
        Self {
            patch: Patch::new(vec![Car::new(0, 0., 0.), other], Location::ZERO),
            case,
        }
    }

    fn step(&mut self, input: [Drive; 2]) -> ([Motion; 2], bool) {
        let patch = &mut self.patch;
        for (car, d) in patch.cars.iter_mut().zip(input) {
            car.controls = controls(d);
        }
        let mut worked = false;
        if self.case == Case::Dig {
            patch.cars[1].controls.throttle = 0.;
        }
        if self.case == Case::Dig && input[1].throttle > 0 {
            let car = &patch.cars[0];
            let wheel = car.origin.translated(car.body.wheels[0].position);
            let before = patch.world.sample(wheel).height;
            patch.world.brush(
                wheel,
                Brush {
                    tool: Tool::Excavate,
                    radius: 0.65,
                    strength: 1.2,
                    ..Brush::default()
                },
                DT,
            );
            worked = patch.world.sample(wheel).height < before;
        }
        patch.step();
        worked |= couple(&mut patch.cars, self.case);
        ([patch.cars[0].motion(), patch.cars[1].motion()], worked)
    }
}

#[derive(Default)]
struct View {
    surface: [Option<(u32, f64)>; 2],
    poses: [Option<Snapshot>; 2],
}

fn extrapolate(s: Snapshot, now: u32) -> (DVec3, f64) {
    let time = (f64::from(now) * 0.001 - s.time_us as f64 * 1e-6).clamp(0., 0.2);
    let pos = DVec3::from(s.mover.position_mm.map(f64::from)) * 0.001;
    let vel = DVec3::from(s.mover.velocity_cm_s.map(f64::from)) * 0.01;
    (pos + vel * time, time)
}

impl View {
    fn receive(&mut self, wire: &mut Wire, now: u32) -> Result<()> {
        while let Some(packet) = wire.places.receive(now) {
            let raw: &[u8; 8] = packet.bytes().try_into()?;
            let [tick, mm] = raw.as_chunks::<4>().0 else {
                anyhow::bail!("invalid contact surface")
            };
            self.surface = [
                self.surface[1],
                Some((
                    u32::from_le_bytes(*tick),
                    f64::from(i32::from_le_bytes(*mm)) / 1000.,
                )),
            ];
        }
        while let Some(msg) = wire.down.receive(now) {
            let s = Snapshot::parse(msg.bytes()).context("bad pose")?;
            let current = self
                .poses
                .get_mut(s.mover.id as usize)
                .context("unknown mover")?;
            if current.is_none_or(|old| old.time_us < s.time_us) {
                *current = Some(s);
            }
        }
        Ok(())
    }

    fn estimate(&self, case: Case, own: usize, now: u32, command: Drive) -> Option<DVec3> {
        let mine = self.poses[own]?;
        let other = self.poses[1 - own]?;
        let (mut p, dt) = extrapolate(mine, now);
        let (ghost, _) = extrapolate(other, now);
        // Use held local input between corrections. The stand-in is kinematic.
        if case != Case::Deck && !(case == Case::Dig && own == 1) {
            let speed = f64::from(mine.mover.velocity_cm_s[2]) * 0.01;
            let accel = if command.brake {
                -(speed / dt.max(0.001)).clamp(-5., 5.)
            } else {
                3. * f64::from(command.throttle) / 255.
            };
            p.z += 0.5 * accel * dt * dt;
        }
        let sign = if own == 0 { -1. } else { 1. };
        p.z = ghost.z + sign * case.limit(sign * (p.z - ghost.z));
        if case == Case::Dig
            && own == 0
            && let [Some((t0, h0)), Some((t1, h1))] = self.surface
            && t1 > t0
            && now.saturating_sub(t1) <= 200
        {
            // One of four supports has receded. Project its last measured
            // recession, bounded by free fall over the unobserved interval.
            let drop = (h0 - h1).max(0.) * dt * 1000. / f64::from(t1 - t0);
            p.y -= 0.25 * drop.min(4.905 * dt * dt);
        }
        if case == Case::Deck && own == 0 {
            // Carry the car on its last witnessed berth with the stand-in
            // hull's translation and spin, preserving measured roll on deck.
            let (car, _) = extrapolate(mine, (mine.time_us / 1000) as u32);
            let boat_pos = DVec3::from(other.mover.position_mm.map(f64::from)) * 0.001;
            let arm = car - boat_pos;
            let spin = DVec3::from(other.mover.angular_mrad_s.map(f64::from)) * 0.001;
            let diff = (mine.time_us as f64 - other.time_us as f64) * 1e-6;
            let velocity = DVec3::from(other.mover.velocity_cm_s.map(f64::from)) * 0.01;
            let carried = ghost + DQuat::from_scaled_axis(spin * dt) * (arm - diff * velocity);
            p = p.lerp(carried, 0.5);
        }
        Some(p)
    }
}

fn run(case: Case, rtt: u32, out: &mut impl std::io::Write) -> Result<()> {
    let conditions = Conditions {
        one_way_ms: rtt / 2,
        lose_every: NonZeroU32::new(19),
    };
    let mut wires = [Wire::admit(conditions, 0)?, Wire::admit(conditions, 1)?];
    let mut views = [View::default(), View::default()];
    let mut active = 0;
    let mut errors = [Vec::new(), Vec::new()];
    let mut inputs = [Drive {
        brake: true,
        ..Drive::default()
    }; 2];
    let mut ferry = (case == Case::Deck).then(Ferry::new);
    let mut land = (case != Case::Deck).then(|| Pair::new(case));
    let mut first = None;
    let mut travel = [0.; 2];
    for tick in 0..180 {
        let start = tick * 1000 / 60;
        for (i, wire) in wires.iter_mut().enumerate() {
            wire.up.send(
                start,
                Request::Drive(case.input(i, tick)).encode(&mut [0; 8]),
            )?;
            while let Some(packet) = wire.up.receive(start) {
                if let Some(Request::Drive(d)) = Request::parse(packet.bytes())
                    && d.seq > inputs[i].seq
                {
                    inputs[i] = d;
                }
            }
        }
        let (truth, worked) = if let Some(ferry) = &mut ferry {
            ferry.step(inputs)
        } else {
            land.as_mut().expect("land scenario").step(inputs)
        };
        active += usize::from(worked);
        let at = *first.get_or_insert(truth.map(|m| m.pos));
        travel = std::array::from_fn(|i| truth[i].pos.distance(at[i]));
        let now = (tick + 1) * 1000 / 60;
        for (i, wire) in wires.iter_mut().enumerate() {
            if (tick + 1) % 3 == 0 {
                if case == Case::Dig {
                    let patch = &land.as_ref().expect("excavation is on land").patch;
                    let car = &patch.cars[0];
                    let at = car.origin.translated(car.body.wheels[0].position);
                    let mm = (patch.world.sample(at).height * 1000.).round() as i32;
                    wire.places
                        .ordered(now, [now.to_le_bytes(), mm.to_le_bytes()].as_flattened())?;
                }
                for id in [i, 1 - i] {
                    let snap = truth[id].snapshot(id, u64::from(now) * 1000, inputs[id].seq);
                    wire.down.send(now, &snap.encode())?;
                }
            }
            views[i].receive(wire, now)?;
            if let Some(predicted) = views[i].estimate(case, i, now, case.input(i, tick)) {
                let error = 100. * truth[i].pos.distance(predicted);
                ensure!(error.is_finite(), "nonfinite prediction");
                errors[i].push(error);
                writeln!(
                    out,
                    "{case:?},{rtt},{i},{now},{error:.5},{}",
                    u8::from(worked)
                )?;
            }
        }
    }
    ensure!(
        active > 0 && errors.iter().all(|v| v.len() > 160),
        "{case:?} missing interaction or poses"
    );
    let [a, b] = &errors;
    println!(
        "{case:?} {rtt} ms | interaction {active}/180 steps | travel {:.2}/{:.2} m | p95 {:.2}/{:.2} cm | max {:.2}/{:.2} cm",
        travel[0],
        travel[1],
        percent(a, 95),
        percent(b, 95),
        percent(a, 100),
        percent(b, 100)
    );
    Ok(())
}

pub fn proof(path: &std::path::Path) -> Result<()> {
    use std::io::Write;
    let mut out = std::io::BufWriter::new(std::fs::File::create_new(path)?);
    writeln!(out, "scenario,rtt_ms,player,time_ms,error_cm,contact")?;
    for case in [Case::Deck, Case::Push, Case::Tow, Case::Dig] {
        for rtt in [30, 80, 150] {
            run(case, rtt, &mut out)?;
            out.flush()?;
        }
    }
    Ok(())
}
