//! Eight independent seats on the same mud as the two-peer drive. A patch
//! is one active domain. All motor and soil work runs before publication.
use crate::{
    host::Wire,
    join::{exchange, publication},
    measure::{clock, percent},
    rig::{Car, Patch, controls},
    strip::Strip,
};
use anyhow::{Context, Result, ensure};
use oxel_ground::{CELL, Location};
use oxel_net::{Request, Snapshot, loopback::Conditions};
use std::thread;

const N: usize = 8;
const STEPS: u32 = 120;

fn lane(id: usize, together: bool) -> i128 {
    if together {
        id as i128 * 2 - 7
    } else {
        id as i128 * 512
    }
}

fn x(id: usize, together: bool) -> f64 {
    lane(id, together) as f64 * 16. * CELL
}

fn make(together: bool) -> Vec<Patch> {
    let cars = (0..N).map(|i| Car::new(i, x(i, together), 0.));
    if together {
        vec![Patch::new(cars.collect(), Location::ZERO)]
    } else {
        cars.enumerate()
            .map(|(id, c)| Patch::new(vec![c], Location::at_cell(lane(id, false) * 16, 0)))
            .collect()
    }
}

fn advance(patches: &mut [Patch]) {
    if let [p] = patches {
        p.step();
        return;
    }
    thread::scope(|scope| {
        for patch in patches {
            scope.spawn(|| patch.step());
        }
    });
}

fn run(together: bool) -> Result<()> {
    let mut patches = make(together);
    let mut wires: Vec<_> = (0..N)
        .map(|i| {
            Wire::admit(
                Conditions {
                    one_way_ms: 0,
                    lose_every: None,
                },
                i as u8,
            )
        })
        .collect::<Result<_>>()?;
    let mut strips: Vec<_> = (0..N).map(|_| Strip::default()).collect();
    let checksum = |strips: &[Strip]| {
        oxel_chunks::digest(&strips.iter().flat_map(Strip::bytes).collect::<Vec<_>>())
    };
    let mut clients = vec![strips.clone(); N];
    let mut heads = [oxel_chunks::Commit {
        version: 0,
        parent: [0; 32],
        root: checksum(if together { &strips } else { &strips[..1] }),
    }; N];
    let mut times = Vec::new();
    let mut frames = Vec::new();
    let mut publish = Vec::new();
    let mut terrain = 0;
    for _ in 0..6 {
        advance(&mut patches);
    }
    let begin = clock();
    let mut late = 0;
    let mut start = begin;
    for tick in 0..STEPS {
        if tick % 3 == 0 {
            start = clock();
        }
        let step = clock();
        let now = (tick + 1) * 1000 / 60;
        let cars = patches.iter_mut().flat_map(|p| &mut p.cars);
        for (i, (car, wire)) in cars.zip(&mut wires).enumerate() {
            let input = Request::Drive(crate::script(now + 400));
            wire.up.send(now, input.encode(&mut [0; 8]))?;
            let packet = wire.up.receive(now).context("lost control")?;
            let Some(Request::Drive(d)) = Request::parse(packet.bytes()) else {
                anyhow::bail!("bad control")
            };
            ensure!(wire.seat as usize == i, "wrong driver");
            car.controls = controls(d);
        }
        advance(&mut patches);
        times.push(step.elapsed().as_secs_f64() * 1e3);
        if !(tick + 1).is_multiple_of(3) {
            continue;
        }
        let stamp = clock();
        let mut changes = Vec::new();
        for (i, car) in patches.iter().flat_map(|p| &p.cars).enumerate() {
            let pose = car.motion().snapshot(i, now, now + 401).encode();
            let region = if together { 0 } else { i };
            let next = Strip::sample_at(&patches[region].world, lane(i, together))?;
            let head = heads[i];
            let version = head.version + 1;
            let delta =
                next.changes_at(&strips[i], head.version, version, now, lane(i, together))?;
            terrain += delta.len();
            changes.extend(delta.into_iter().map(|(_, bytes)| (i, bytes)));
            for (seat, wire) in wires.iter_mut().enumerate() {
                if !together && seat != i {
                    continue;
                }
                wire.down.send(now, &pose)?;
                let msg = wire.down.receive(now).context("lost pose")?;
                ensure!(Snapshot::parse(msg.bytes()).is_some(), "bad pose");
            }
            strips[i] = next;
        }
        for (seat, wire) in wires.iter_mut().enumerate() {
            let range = if together { 0..N } else { seat..seat + 1 };
            let previous = heads[seat];
            let current = oxel_chunks::Commit {
                version: previous.version + 1,
                parent: previous.root,
                root: checksum(&strips[range.clone()]),
            };
            let visible = changes.iter().filter(|(i, _)| range.contains(i));
            let count = visible.clone().count();
            let header = exchange(&mut wire.places, &publication(current, count).encode())?;
            let frame = crate::join::read_head(&header, count as u32)?;
            ensure!(
                frame.parent == previous.root && frame.version == previous.version + 1,
                "gap"
            );
            let mut batches: [Vec<_>; N] = std::array::from_fn(|_| Vec::new());
            for (id, bytes) in visible {
                batches[*id].push(exchange(&mut wire.places, bytes)?);
            }
            let mut next = clients[seat].clone();
            for i in range.clone() {
                next[i] = next[i].apply_at(
                    previous.version,
                    frame.version,
                    batches[i].iter().map(|p| p.bytes()),
                    lane(i, together),
                )?;
            }
            ensure!(checksum(&next[range]) == frame.root, "incomplete live view");
            clients[seat] = next;
            heads[seat] = frame;
        }
        publish.push(stamp.elapsed().as_secs_f64() * 1e3);
        frames.push(start.elapsed().as_secs_f64() * 1e3);
        let deadline = begin + std::time::Duration::from_millis(u64::from(now));
        if let Some(wait) = deadline.checked_duration_since(clock()) {
            thread::sleep(wait);
        } else {
            late += 1;
        }
    }
    let travel: Vec<_> = patches
        .iter()
        .flat_map(|p| &p.cars)
        .map(|c| c.motion().pos.z)
        .collect();
    ensure!(
        terrain > 0 && travel.iter().all(|&z| z > 0.1),
        "cars did not drive: {travel:?}"
    );
    let seconds = u64::from(STEPS / 60);
    let down: Vec<_> = wires
        .iter()
        .map(|w| (w.down.traffic().bytes + w.places.traffic().bytes) / seconds)
        .collect();
    let up: Vec<_> = wires
        .iter()
        .map(|w| w.up.traffic().bytes / seconds)
        .collect();
    println!(
        "{} patches | step {:.2}/{:.2} ms | publish {:.2}/{:.2} ms | frame {:.2}/{:.2} ms | over 50 ms {}/{} | late {late} | {terrain} slices | travel {travel:.2?} m | B/s up {up:?} down {down:?}",
        patches.len(),
        percent(&times, 50),
        percent(&times, 99),
        percent(&publish, 50),
        percent(&publish, 99),
        percent(&frames, 50),
        percent(&frames, 99),
        frames.iter().filter(|&&v| v > 50.).count(),
        frames.len()
    );
    Ok(())
}

pub fn proof() -> Result<()> {
    for together in [true, false, false, true] {
        run(together)?;
    }
    Ok(())
}
