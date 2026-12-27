//! The world sets one period for moving things. A stationary object is
//! captured once on entry to sleep, and again only if somebody disturbs it.
use super::{HZ, Rig, store::*};
use crate::{
    rig::{Car, Patch},
    save::Saves,
};
use anyhow::{Result, ensure};
use oxel_ground::{Location, systems::state};
use oxel_vehicle::Controls;
use serde::{Deserialize, Serialize};
use std::{num::NonZeroU32, sync::Arc};

#[derive(Clone, Copy, Serialize, Deserialize, PartialEq, Debug)]
pub struct Cadence {
    seconds: NonZeroU32,
}

impl Cadence {
    pub fn new(seconds: u32) -> Result<Self> {
        let Some(seconds) = NonZeroU32::new(seconds) else {
            anyhow::bail!("zero mover save interval")
        };
        Ok(Self { seconds })
    }

    pub fn due(self, tick: u64) -> bool {
        tick.is_multiple_of(u64::from(HZ) * u64::from(self.seconds.get()))
    }

    pub fn crossed(self, last: u64, tick: u64) -> bool {
        let period = u64::from(HZ) * u64::from(self.seconds.get());
        tick / period > last / period
    }

    pub fn capture(self, saves: &mut Saves, tick: u64, id: usize, rig: &mut Rig, stop: bool) {
        let force = rig.save_now() || stop;
        if !force && (rig.park.asleep() || !self.due(tick)) {
            return;
        }
        Self::stage(saves, tick, id, rig, rig.pending);
        if force {
            saves.flush_soon();
        }
    }

    pub fn stage(
        saves: &mut Saves,
        tick: u64,
        id: usize,
        rig: &Rig,
        pending: oxel_ground::systems::Push,
    ) {
        let ms = millis(tick);
        let mut rig = rig.clone();
        rig.pending = pending;
        let size = size_of_val(&rig)
            + rig
                .coats
                .iter()
                .map(|c| c.coat.stats().coated * size_of::<[u32; 64]>())
                .sum::<usize>();
        saves.row(ms, (RIG, id), size, move || rig.encode());
    }
}

pub fn millis(tick: u64) -> u32 {
    (tick.saturating_mul(1000) / u64::from(HZ)).min(u64::from(u32::MAX)) as u32
}

/// Run the tyres once. Each file gets the same physical samples, including
/// a ground probe every second. Wait for publication here, outside the tick,
/// so a faster-than-real-time replay cannot skip a measurement.
pub fn measure() -> Result<()> {
    const SECONDS: u32 = 20;
    let root = tempfile::tempdir()?;
    let mut files = vec![];
    for period in [2, 5, 10] {
        let db = Arc::new(open(&root.path().join(period.to_string()))?);
        files.push((Cadence::new(period)?, db, 0, 0, 0));
    }
    let cars = (0..8)
        .map(|id| {
            let mut car = Car::new(id, ((2 * id + 1) as f64 - 8.) * 16. * oxel_ground::CELL, 0.);
            car.controls = Controls {
                throttle: 0.65,
                tyre: oxel_vehicle::TyreKind::Mud,
                ..Controls::default()
            };
            car
        })
        .collect();
    let mut patch = Patch::new(cars, Location::ZERO);
    for sec in 0..=SECONDS {
        if sec != 0 {
            for _ in 0..HZ {
                patch.step();
            }
            ensure!(
                patch.cars.iter().all(|c| c
                    .coats
                    .iter()
                    .filter(|w| w.coat.revision() > 0 && w.coat.kg() > 0.)
                    .count()
                    == 4),
                "tyres stayed clean"
            );
        }
        let tick = u64::from(sec * HZ);
        let probes: Vec<_> = patch
            .cars
            .iter()
            .map(|c| {
                let cell = c.origin.translated(c.body.position).cell;
                (cell, patch.world.physics_cell(cell))
            })
            .collect();
        for (cadence, db, bytes, staged, count) in &mut files {
            let mut saves = Saves::new(db.clone())?;
            let setting = *cadence;
            saves.row(millis(tick), (CLOCK, 0), 16, move || {
                Ok(state::encode(*b"RATE", 1, &(tick, setting))?)
            });
            let sample = probes.clone();
            saves.row(
                millis(tick),
                (SOIL, 0),
                size_of_val(sample.as_slice()),
                move || Ok(state::encode(*b"LAND", 1, &sample)?),
            );
            if cadence.due(tick) {
                for (i, car) in patch.cars.iter().enumerate() {
                    let mut rig = Rig::from_car(i, car)?;
                    cadence.capture(&mut saves, tick, i, &mut rig, false);
                }
            }
            saves.tick(millis(tick));
            let (head, w) = saves.finish()?;
            ensure!(head.version == u64::from(sec) + 1);
            ensure!(read(db, head, SOIL, 0)? == state::encode(*b"LAND", 1, &probes)?);
            ensure!((w.movers > 0) == cadence.due(tick));
            if sec > 0 {
                *bytes += w.movers;
                *staged += w.staged;
                *count += usize::from(w.movers > 0);
            }
            if w.movers > 0 {
                for (i, c) in patch.cars.iter().enumerate() {
                    let saved = Rig::decode(&read(db, head, RIG, i)?)?;
                    ensure!(
                        state::encode(*b"FULL", 1, &saved.body)?
                            == state::encode(*b"FULL", 1, &c.body)?,
                        "vehicle mismatch"
                    );
                    ensure!(saved.coats.len() == c.coats.len(), "wheel coat count");
                    for (a, b) in saved.coats.iter().zip(&c.coats) {
                        ensure!(
                            a.coat.by_stuff() == b.coat.by_stuff(),
                            "wheel coat mass mismatch across save"
                        );
                    }
                }
            }
            println!("second {sec}, every {} s, {w:?}", cadence.seconds);
        }
    }
    for (cadence, _, bytes, staged, count) in files {
        ensure!(count == (SECONDS / cadence.seconds) as usize);
        println!(
            "every {} s: {count} mover saves, {bytes} B / {SECONDS} s = {} B/s, {staged} staged B with probes",
            cadence.seconds,
            bytes / SECONDS as usize
        );
    }
    Ok(())
}

#[test]
fn ground_moves_on_and_leaving_sleep_and_stop_flush_between_saves() -> Result<()> {
    use super::Keys;
    let root = tempfile::tempdir()?;
    let db = Arc::new(open(&root.path().join("world"))?);
    let cadence = Cadence::new(5)?;
    assert!(Cadence::new(0).is_err());
    let mut rig = Rig::new(0);
    rig.take(0, Keys::Owner)?;
    let mut saved = vec![];
    for tick in [0, 60, 120, 121, 122, 123] {
        let mut saves = Saves::new(db.clone())?;
        if tick == 121 {
            rig.leave(0);
        }
        if tick == 122 {
            rig.body = oxel_vehicle::Vehicle::default();
            for _ in 0..360 {
                rig.step(&mut super::Concrete);
                if rig.park.asleep() {
                    break;
                }
            }
            assert!(rig.park.asleep());
        }
        if tick == 123 {
            rig.take(0, Keys::Owner)?;
        }
        rig.body.velocity[0] = if tick == 122 { 0. } else { tick as f64 };
        let simulation = std::thread::current().id();
        saves.row(millis(tick), (SOIL, 0), 8, move || {
            ensure!(simulation != std::thread::current().id());
            Ok(tick.to_le_bytes().to_vec())
        });
        cadence.capture(&mut saves, tick, 0, &mut rig, tick == 123);
        saves.tick(millis(tick));
        let (head, w) = saves.finish()?;
        assert_eq!(read(&db, head, SOIL, 0)?, tick.to_le_bytes());
        if tick == 0 || tick >= 121 {
            saved = rig.encode()?;
            assert!(w.movers > 0);
        } else {
            assert_eq!(w.movers, 0);
        }
        assert_eq!(read(&db, head, RIG, 0)?, saved);
    }
    Ok(())
}
