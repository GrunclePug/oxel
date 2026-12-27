//! Eight real drivers. The host owns the solvers, immutable views and clock.
//! A stalled receiver can replace one pending view but cannot hold the tick.
mod peers;
use crate::{
    measure::{clock, percent},
    rig::{Car, DT, Patch, controls},
    strip::Strip,
};
use anyhow::{Result, ensure};
use oxel_ground::{
    CELL, LONGEST_TICK, Location,
    systems::{Ladder, Time},
};
use oxel_net::Pace;
use peers::{Frame, Peer};
use std::{collections::BTreeMap, sync::Arc, thread, time::Duration};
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

fn advance(patches: &mut [Patch], dt: f64) {
    if let [p] = patches {
        p.step_for(dt);
        return;
    }
    thread::scope(|scope| {
        for patch in patches {
            scope.spawn(|| patch.step_for(dt));
        }
    });
}

#[derive(Default)]
struct Passes {
    time: BTreeMap<String, f64>,
    seen: BTreeMap<(usize, String), u64>,
}

impl Passes {
    fn add(&mut self, pass: &str, ms: f64) {
        *self.time.entry(pass.into()).or_default() += ms;
    }

    fn record(&mut self, patches: &[Patch]) {
        for (i, p) in patches.iter().enumerate() {
            for system in p.world.graph().systems() {
                let seen = self.seen.entry((i, system.name.clone())).or_default();
                if *seen == system.steps {
                    continue;
                }
                *seen = system.steps;
                let category = match system.name.as_str() {
                    "guests" => "bodies",
                    "detail" | "detail for the pickup" | "detail for landings" => "detail",
                    "surface" | "water" | "pressure" | "murk" => "water",
                    other => other,
                };
                self.add(category, system.last_us / 1000.);
            }
            for car in &p.cars {
                let c = car.calls.expect("instrumented");
                self.add("support", c.support);
                self.add("press", c.press);
                self.add("fit", c.fit);
                self.add("settle", c.settle);
                self.add("coat exchange", c.cargo);
                self.add("water", c.water);
                self.add(
                    "bodies",
                    -(c.support + c.press + c.cargo + c.water + c.fit + c.settle),
                );
            }
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
enum Mode {
    Fixed,
    Profile,
    Adaptive,
    Stalled,
}

/// Keep exactly one wall interval. Time beyond the solver cap is spent in
/// slow motion by everyone, never placed on a queue of make-up steps.
fn interval(elapsed: f64) -> (f64, u32) {
    let wall = elapsed.max(DT);
    // Ground rounds each step onto its time ladder. Use that very same
    // interval for input sampling, snapshots and the next publication.
    let dt = Ladder::new(wall.min(LONGEST_TICK), Time(0)).tick();
    let measured = if wall > LONGEST_TICK { wall } else { dt };
    (dt, (measured * 1e6).round() as u32)
}

fn run(together: bool, mode: Mode) -> Result<()> {
    let adaptive = matches!(mode, Mode::Adaptive | Mode::Stalled);
    let mut patches = make(together);
    let mut peers = (0..N)
        .map(|seat| Peer::start(seat, together))
        .collect::<Result<Vec<_>>>()?;
    let mut passes = Passes::default();
    if mode == Mode::Profile {
        for car in patches.iter_mut().flat_map(|p| &mut p.cars) {
            car.calls = Some(Default::default());
        }
    }
    for _ in 0..6 {
        advance(&mut patches, DT)
    }
    let mut times = Vec::new();
    let mut frames = Vec::new();
    let mut commit = Vec::new();
    let mut late = 0;
    let mut slow = 0;
    let mut steps = Vec::new();
    let mut applied = [0; N];
    let mut simulated = 0.;
    let mut next_frame = 0.05;
    let begin = clock();
    let mut previous = begin;
    let mut frame_start = begin;
    let mut tick = 0;
    while tick < STEPS && simulated < 2. - 1e-8 {
        let start = clock();
        let (dt, wall_us) = interval(if adaptive {
            (start - previous).as_secs_f64()
        } else {
            DT
        });
        previous = start;
        let now = (simulated * 1000. + 1e-6) as u32;
        simulated += dt;
        tick += 1;
        let end = (simulated * 1000. + 1e-6) as u32;
        for (i, car) in patches.iter_mut().flat_map(|p| &mut p.cars).enumerate() {
            let paused = mode == Mode::Stalled && i == 0 && (500..1450).contains(&now);
            let d = peers[i].control(now, end, paused);
            applied[i] = d.seq;
            car.controls = controls(d);
        }
        advance(&mut patches, dt);
        times.push(start.elapsed().as_secs_f64() * 1000.);
        steps.push(dt * 1000.);
        if mode == Mode::Profile {
            passes.record(&patches)
        }
        let pace = Pace {
            time_us: (simulated * 1e6).round() as u64,
            step_us: (dt * 1e6).round() as u32,
            wall_us,
        };
        if simulated + 1e-8 >= next_frame || simulated >= 2. - 1e-8 {
            let stamp = clock();
            let mut cars = patches.iter().flat_map(|p| &p.cars);
            let poses = std::array::from_fn(|i| {
                cars.next()
                    .expect("eight cars")
                    .motion()
                    .snapshot(i, pace.time_us, applied[i])
            });
            let strips = (0..N)
                .map(|i| {
                    let region = if together { 0 } else { i };
                    Strip::sample_at(&patches[region].world, lane(i, together))
                })
                .collect::<Result<Vec<_>>>()?;
            let frame = Arc::new(Frame::new(
                frames.len() as u64 + 1,
                pace,
                poses,
                strips,
                together,
            ));
            for p in &peers {
                p.post(frame.clone())
            }
            slow += usize::from(pace.slow());
            commit.push(stamp.elapsed().as_secs_f64() * 1000.);
            frames.push(frame_start.elapsed().as_secs_f64() * 1000.);
            let due = begin + Duration::from_secs_f64(next_frame);
            late += usize::from(clock() > due);
            next_frame = ((simulated * 20. + 1e-7).floor() + 1.) / 20.;
            if !adaptive && let Some(wait) = due.checked_duration_since(clock()) {
                thread::sleep(wait)
            }
            frame_start = clock();
        }
        if adaptive && let Some(wait) = Duration::from_secs_f64(DT).checked_sub(start.elapsed()) {
            thread::sleep(wait)
        }
    }
    let wall = begin.elapsed().as_secs_f64();
    let brakes: Vec<_> = peers.iter().map(|p| p.brakes).collect();
    let stats = peers
        .into_iter()
        .map(Peer::finish)
        .collect::<Result<Vec<_>>>()?;
    let travel: Vec<_> = patches
        .iter()
        .flat_map(|p| &p.cars)
        .map(|c| c.motion().pos.z)
        .collect();
    ensure!(
        stats
            .iter()
            .all(|s| s.version == frames.len() as u64 && s.slices > 0),
        "a peer did not install the final frame"
    );
    ensure!(
        travel.iter().all(|&z| z > 0.1),
        "cars did not drive: {travel:.2?}"
    );
    if mode == Mode::Stalled {
        ensure!(
            brakes[0] > 0 && stats[0].gaps > 0,
            "missing stall or recovery"
        );
    }
    let counts = |get: fn(&peers::Stats) -> usize| stats.iter().map(get).collect::<Vec<_>>();
    let rates = |get: fn(&peers::Stats) -> u64| {
        stats
            .iter()
            .map(|s| (get(s) as f64 / simulated).round() as u64)
            .collect::<Vec<_>>()
    };
    let pair = |v: &[f64]| format!("{:.2}/{:.2}", percent(v, 50), percent(v, 99));
    println!(
        "{mode:?} {} patches | {tick} steps in {wall:.3} s for {simulated:.3} s | step {} ms | commit {} ms | frame {} ms | over 50 ms {}/{} | late {late} | dt {} ms | slow {slow} | travel {travel:.2?} m",
        patches.len(),
        pair(&times),
        pair(&commit),
        pair(&frames),
        frames.iter().filter(|&&v| v > 50.).count(),
        frames.len(),
        pair(&steps)
    );
    println!(
        "  checked {:?} | gaps {:?} | slow {:?} | brakes {brakes:?} | B/s up {:?} down {:?}",
        counts(|s| s.checked),
        counts(|s| s.gaps),
        counts(|s| s.slow),
        rates(|s| s.up),
        rates(|s| s.down)
    );
    if mode == Mode::Profile {
        passes.add("commit", commit.iter().sum());
        passes.add("client", stats.iter().map(|s| s.network_ms).sum());
        passes.add("physics wall", times.iter().sum());
        for (name, ms) in passes.time {
            println!("  {name} {:.4} ms/tick", ms / f64::from(tick))
        }
    }
    Ok(())
}

pub fn proof() -> Result<()> {
    for together in [true, false, false, true] {
        run(together, Mode::Fixed)?;
    }
    Ok(())
}

pub fn profile() -> Result<()> {
    for together in [true, false] {
        run(together, Mode::Profile)?;
    }
    Ok(())
}

pub fn late() -> Result<()> {
    for together in [true, false] {
        run(together, Mode::Adaptive)?;
        run(together, Mode::Stalled)?;
    }
    Ok(())
}

#[test]
fn long_wall_intervals_never_become_debt() {
    assert_eq!(interval(0.).0, DT);
    let (step, wall) = interval(0.040_001);
    assert!((step - 0.040_001).abs() < 0.000_004);
    assert_eq!((step * 1e6).round() as u32, wall);
    assert_eq!(interval(1.2), (LONGEST_TICK, 1_200_000));
    assert_eq!(interval(DT).0, DT);
}

#[test]
fn a_paused_seat_only_installs_the_current_pace() -> Result<()> {
    let mut peer = Peer::start(0, false)?;
    peer.control(0, 16, true);
    let motion = Car::new(0, 0., 0.).motion();
    for (number, time_us, step_us, wall_us) in
        [(1, 66_667, 66_667, 120_000), (2, 83_333, 16_667, 16_667)]
    {
        let pace = Pace {
            time_us,
            step_us,
            wall_us,
        };
        peer.post(Arc::new(Frame::new(
            number,
            pace,
            std::array::from_fn(|id| motion.snapshot(id, time_us, 1)),
            vec![Strip::default(); N],
            false,
        )));
    }
    let stats = peer.finish()?;
    assert_eq!(
        (stats.version, stats.checked, stats.gaps, stats.slow),
        (2, 1, 1, 0)
    );
    Ok(())
}

#[test]
fn profiling_keeps_the_same_wheel_work() -> Result<()> {
    let car = Car::new(0, 0., 0.);
    let mut direct = Patch::new(vec![car.clone()], Location::ZERO);
    let mut measured = Patch::new(vec![car], Location::ZERO);
    measured.cars[0].calls = Some(Default::default());
    for _ in 0..12 {
        direct.step();
        measured.step();
    }
    assert!(direct.cars[0].body == measured.cars[0].body);
    assert!(Strip::sample_at(&direct.world, 0)? == Strip::sample_at(&measured.world, 0)?);
    Ok(())
}
