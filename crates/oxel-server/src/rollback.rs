//! Checkpoint handles follow delayed, lossy QUIC datagrams. The
//! predictor shares immutable pages in memory to avoid encoding each frame.
pub(crate) mod road;

use crate::{
    contacts::{Case, couple},
    host::Wire,
    measure::percent,
    rig::{Car, DT, Patch, controls},
};
use anyhow::{Context, Result, ensure};
use oxel_ground::Location;
use oxel_net::{Drive, Request, loopback::Conditions};
use road::Track;
use std::{collections::VecDeque, io::Write, num::NonZeroU32, path::Path, time::Instant};

const REWIND: u32 = 12;
const STEPS: u32 = 1800;

fn command(seat: usize, tick: u32) -> Drive {
    let phase = tick % 300;
    // The rear driver accelerates into the front one, which brakes several
    // times. Its pulses cannot be inferred from the other driver's input.
    let brake = !(12..267).contains(&phase) || seat == 1 && (151..171).contains(&phase);
    Drive {
        seq: tick + 1,
        brake,
        steer: 0,
        throttle: if seat == 0 && !brake { 180 } else { 0 },
    }
}

/// The bumper is a one-axis fixture. A straight guide reacts on the
/// chassis in X and yaw, leaving heave, pitch, roll and drive to the tyres.
/// Solve the two coupled impulse rows at the same centre as apply_wrench.
fn push_lane(cars: &mut [Car]) -> bool {
    for car in &mut *cars {
        let x = car.motion().pos.x;
        let body = &mut car.body;
        let response = body.mobility();
        let [a, b] = [response[0][0], response[0][4]];
        let [c, d] = [response[4][0], response[4][4]];
        let det = a * d - b * c;
        let lateral = -body.velocity[0] - 0.25 * x / DT;
        let yaw = -body.angular_velocity[1] - 0.25 * body.yaw() / DT;
        let impulse = (d * lateral - b * yaw) / det;
        let torque = (a * yaw - c * lateral) / det;
        body.apply_wrench([impulse, 0., 0.], [0., torque, 0.]);
    }
    couple(cars, Case::Push)
}

#[derive(Clone)]
struct Island {
    cars: Vec<Car>,
    track: Track,
    tick: u32,
}

impl Island {
    fn capture(patch: &Patch, tick: u32) -> Result<Self> {
        Ok(Self {
            cars: patch.cars.clone(),
            track: Track::capture(&patch.world, &patch.cars)?,
            tick,
        })
    }

    fn checkpoint(&self) -> Self {
        self.clone()
    }
    fn restore(&mut self, at: Self) {
        *self = at
    }

    fn step<const CACHE: bool>(&mut self, seat: usize, d: Drive) {
        self.cars[seat].controls = controls(d);
        for car in &mut self.cars {
            car.body
                .step(DT, car.controls, &mut self.track.road::<CACHE>(car.origin));
        }
        if self.cars.len() == 2 {
            push_lane(&mut self.cars);
        }
        self.tick += 1;
    }

    fn same(&self, other: &Self) -> bool {
        self.tick == other.tick
            && self.track == other.track
            && self.cars.len() == other.cars.len()
            && self
                .cars
                .iter()
                .zip(&other.cars)
                .all(|(a, b)| a.body == b.body && a.origin == b.origin && a.controls == b.controls)
    }
}

#[derive(Default)]
struct Timing {
    checkpoint: Vec<f64>,
    replay: Vec<f64>,
    reference: Vec<f64>,
    changed: usize,
}

fn ms(start: Instant) -> f64 {
    start.elapsed().as_secs_f64() * 1000.
}

impl Timing {
    /// Compare a restored rig with an uninterrupted one, including buried
    /// fields (engine, wheel impulses, tread contents and every ground row).
    fn single(&mut self, patch: &Patch, tick: u32) -> Result<()> {
        let mut one = Island {
            cars: vec![patch.cars[0].clone()],
            track: Track::capture(&patch.world, &patch.cars[..1])?,
            tick,
        };
        let start = crate::measure::clock();
        let saved = one.checkpoint();
        self.checkpoint.push(ms(start));
        let inputs: Vec<_> = (tick..tick + REWIND).map(|t| command(0, t)).collect();
        let start = crate::measure::clock();
        for &d in &inputs {
            one.step::<false>(0, d)
        }
        self.reference.push(ms(start));
        let uninterrupted = one.checkpoint();
        let original = saved.track.clone();
        let start = crate::measure::clock();
        one.restore(saved);
        // Track has no exchange with the treads. Keep all bins, mass and
        // inertia, but skip the unanswered trade requests. Verify this
        // against a complete, uninterrupted run at every sample.
        let coated = one.cars[0].body.coated;
        one.cars[0].body.coated = true;
        for d in inputs {
            one.step::<true>(0, d)
        }
        one.cars[0].body.coated = coated;
        self.replay.push(ms(start));
        ensure!(one.same(&uninterrupted), "rig rollback diverged at {tick}");
        self.changed += usize::from(original.changed(&one.track));
        for (before, after) in original.inventory().into_iter().zip(one.track.inventory()) {
            ensure!((before - after).abs() < 1e-8, "rollback lost soil");
        }
        Ok(())
    }
}

#[derive(Default)]
struct Driver {
    model: Option<Island>,
    confirmed: u32,
    history: VecDeque<Drive>,
    error: Vec<f64>,
    pushing: Vec<f64>,
    corrections: Vec<f64>,
    costs: Vec<f64>,
    horizon: u32,
}

impl Driver {
    fn predict(
        &mut self,
        seat: usize,
        tick: u32,
        cut: Option<&Island>,
    ) -> Result<Option<glam::DVec3>> {
        let start = crate::measure::clock();
        let Some(base) = cut.filter(|c| c.tick > self.confirmed) else {
            let Some(model) = self.model.as_mut() else {
                return Ok(None);
            };
            ensure!(model.tick + 1 == tick, "skipped prediction");
            model.step::<true>(seat, *self.history.back().context("empty controls")?);
            return Ok(Some(model.cars[seat].motion().pos));
        };
        self.confirmed = base.tick;
        self.horizon = self.horizon.max(tick - base.tick);
        let old = self.model.as_mut().map(|m| {
            m.step::<true>(seat, *self.history.back().expect("current control"));
            m.cars[seat].motion().pos
        });
        let model = self.model.insert(base.checkpoint());
        for &d in &self.history {
            if d.seq > base.tick {
                ensure!(d.seq == model.tick + 1, "missing replay input");
                model.step::<true>(seat, d);
            }
        }
        ensure!(model.tick == tick, "wrong tick after replay");
        let pos = model.cars[seat].motion().pos;
        self.costs.push(ms(start));
        if let Some(old) = old {
            self.corrections.push(pos.distance(old) * 100.)
        }
        Ok(Some(pos))
    }
}

fn summary(v: &[f64]) -> String {
    format!(
        "{:.3}/{:.3}/{:.3}",
        percent(v, 50),
        percent(v, 95),
        percent(v, 99)
    )
}

fn run(rtt: u32, steps: u32, out: &mut impl Write) -> Result<()> {
    let mut patch = Patch::new(
        vec![Car::new(0, 0., 0.), Car::new(1, 0., 5.08)],
        Location::ZERO,
    );
    let effects = Conditions {
        one_way_ms: rtt / 2,
        lose_every: NonZeroU32::new(19),
    };
    let mut wires = [Wire::admit(effects, 0)?, Wire::admit(effects, 1)?];
    let mut drivers = [Driver::default(), Driver::default()];
    let mut held = [Drive {
        brake: true,
        ..Drive::default()
    }; 2];
    let mut frames = VecDeque::<Island>::new();
    let mut impulses = 0;
    let mut lateral = 0_f64;
    let mut timing = Timing::default();
    let mut capture = Vec::new();
    let mut cells = 0;
    let mut flush = crate::measure::clock();
    for tick in 1..=steps {
        let now = (tick - 1) * 1000 / 60;
        for (i, wire) in wires.iter_mut().enumerate() {
            let d = command(i, tick - 1);
            let history = &mut drivers[i].history;
            if history.len() == 32 {
                history.pop_front();
            }
            history.push_back(d);
            wire.up.send(now, Request::Drive(d).encode(&mut [0; 8]))?;
            while let Some(packet) = wire.up.receive(now) {
                if let Some(Request::Drive(d)) = Request::parse(packet.bytes())
                    && d.seq > held[i].seq
                {
                    held[i] = d
                }
            }
            patch.cars[i].controls = controls(held[i]);
        }
        patch.focus = Location::new(0., 0., patch.cars[0].motion().pos.z);
        patch.step();
        let push = push_lane(&mut patch.cars);
        let offset = (patch.cars[0].motion().pos.x - patch.cars[1].motion().pos.x).abs();
        lateral = lateral.max(offset);
        ensure!(offset < 0.3, "bumpers out of lane at {tick}: {offset}");
        impulses += usize::from(push);
        let end = tick * 1000 / 60;
        if tick % 3 == 0 {
            if frames.len() == 12 {
                frames.pop_front();
            }
            let start = crate::measure::clock();
            let island = Island::capture(&patch, tick)?;
            capture.push(ms(start));
            cells = cells.max(island.track.cells());
            frames.push_back(island);
            for wire in &mut wires {
                wire.down.send(end, &tick.to_le_bytes())?;
            }
        }
        if tick % 60 == 0 {
            timing.single(&patch, tick)?
        }
        for (seat, driver) in drivers.iter_mut().enumerate() {
            let mut latest = 0;
            while let Some(msg) = wires[seat].down.receive(end) {
                latest = latest.max(u32::from_le_bytes(msg.bytes().try_into()?));
            }
            let cut = if latest > driver.confirmed {
                Some(
                    frames
                        .iter()
                        .find(|s| s.tick == latest)
                        .context("expired checkpoint")?,
                )
            } else {
                None
            };
            if let Some(estimate) = driver.predict(seat, tick, cut)? {
                let error = 100. * estimate.distance(patch.cars[seat].motion().pos);
                ensure!(error.is_finite(), "bad prediction");
                driver.error.push(error);
                if push {
                    driver.pushing.push(error)
                }
                writeln!(
                    out,
                    "{rtt},{end},{seat},{error:.5},{},{}",
                    u8::from(push),
                    driver.confirmed
                )?;
            }
        }
        if flush.elapsed().as_secs() >= 12 {
            out.flush()?;
            println!("progress {rtt} ms {tick}/{steps} pushes {impulses}");
            flush = crate::measure::clock();
        }
    }
    ensure!(
        timing.changed > 0 && impulses > 0,
        "missing wheel deformation or contact"
    );
    let travel = patch
        .cars
        .iter()
        .map(|c| c.motion().pos.z)
        .collect::<Vec<_>>();
    println!(
        "{rtt} ms {steps} ticks | impulses {impulses} | max lateral {lateral:.4} m | z {travel:.2?} m | capture {} ms | max {cells} cells",
        summary(&capture)
    );
    println!(
        "one rig | checkpoint {} ms | uninterrupted {} ms | restore + 200 ms {} ms | within 16.67 ms {}/{} | changed {}",
        summary(&timing.checkpoint),
        summary(&timing.reference),
        summary(&timing.replay),
        timing.replay.iter().filter(|&&v| v <= 1000. * DT).count(),
        timing.replay.len(),
        timing.changed
    );
    for (seat, d) in drivers.iter().enumerate() {
        ensure!(
            d.error.len() + 12 >= steps as usize && !d.pushing.is_empty(),
            "missing measurements"
        );
        println!(
            "seat {seat} | {} samples | error {} cm | peak {:.3} cm | contact {} cm | shift {} cm | {} updates, max rewind {} ticks | correction {} ms",
            d.error.len(),
            summary(&d.error),
            percent(&d.error, 100),
            summary(&d.pushing),
            summary(&d.corrections),
            d.costs.len(),
            d.horizon,
            summary(&d.costs)
        );
    }
    Ok(())
}

pub fn proof(path: &Path) -> Result<()> {
    let mut out = std::io::BufWriter::new(std::fs::File::create_new(path)?);
    writeln!(out, "rtt_ms,time_ms,seat,error_cm,push,base_tick")?;
    for rtt in [80, 150] {
        run(rtt, STEPS, &mut out)?;
        out.flush()?
    }
    Ok(())
}

#[test]
fn restore_wheels_engine_and_contact_rows() -> Result<()> {
    run(80, 120, &mut std::io::sink())
}
