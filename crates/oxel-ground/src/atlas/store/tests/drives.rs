//! A drive takes the same path however the answers of the disk fall within the time for them.
use super::*;

/// What a run keeps of each step, as bits.
type Trace = Vec<Vec<u64>>;

/// Steps between the time a read has come from the disk and the step that sees it.
type Hold = fn(Key) -> usize;

/// Holds the answers of the disk back for a number of steps.
struct Timing {
    answers: mpsc::Receiver<Delivery>,
    held: Vec<(usize, Delivery)>,
    hold: Hold,
}

impl Timing {
    fn new(store: &Store, hold: Hold) -> Self {
        Self {
            answers: store.intercept(),
            held: Vec::new(),
            hold,
        }
    }

    /// Wait outside the step until each read that was sent has come from the disk, so that the
    /// load of the computer cannot move any.
    fn step(&mut self, store: &Store, tick: usize) {
        let waits_for = |held: &[(usize, Delivery)]| {
            let reads = store
                .reads
                .active
                .values()
                .chain(store.reads.preview.values());
            let mut open = reads.filter(|r| r.sent && r.reply.get().is_none());
            open.any(|r| !held.iter().any(|(_, d)| Arc::ptr_eq(&d.2, &r.reply)))
        };
        let start = Instant::now();
        while waits_for(&self.held) {
            assert!(start.elapsed() < TIMEOUT);
            if let Ok(answer) = self.answers.recv_timeout(Duration::from_millis(1)) {
                self.held.push((tick + (self.hold)(answer.0), answer));
            }
        }
        // Those that came last go first.
        for i in (0..self.held.len()).rev() {
            if self.held[i].0 <= tick {
                accept(self.held.remove(i).1);
            }
        }
    }

    fn release(&mut self, store: &Store) {
        self.step(store, usize::MAX - 64);
        self.held.drain(..).for_each(|(_, answer)| accept(answer));
    }
}

const TIMINGS: [(&str, Hold); 4] = [
    ("at once", |_| 0),
    ("delayed", |_| 3),
    ("reordered", |[x, z]| if (x + z) & 1 == 0 { 3 } else { 1 }),
    ("late", |_| 12),
];

/// Runs it with each timing. All but the late one must agree.
fn compare(run: impl Fn(Hold) -> (Trace, Loading)) {
    let [first, rest @ ..] = TIMINGS.map(|(name, hold)| (name, run(hold)));
    assert_eq!(first.1.1.late_reads, 0);
    for (name, (trace, stats)) in rest {
        assert_eq!(stats.late_reads > 0, name == "late", "{name}: {stats:?}");
        if name != "late" {
            let differs = trace.iter().zip(&first.1.0).position(|(a, b)| a != b);
            assert_eq!(differs, None, "{name} leaves the path at this step");
            assert_eq!(trace.len(), first.1.0.len());
        }
    }
}

fn motion(w: &Domain) -> Vec<u64> {
    let p = w.pose();
    let cell = p.position.cell.map(|x| x as u64);
    let loads = p.wheels.map(|wheel| wheel.load);
    let values = [
        &p.position.local[..],
        &p.orientation,
        &p.velocity,
        &p.angular_velocity,
        &loads,
    ];
    let bits = values.into_iter().flatten().map(|x| x.to_bits());
    cell.into_iter().chain(bits).collect()
}

fn balanced(before: &crate::Inventory, after: &crate::Inventory) {
    let water = after.water_equivalent_m3() - before.water_equivalent_m3();
    assert!(water.abs() < 1e-4, "{water} m³ of water");
    for (a, b) in after.minerals_m3.iter().zip(before.minerals_m3) {
        assert!((a - b).abs() < 1e-4, "{b} m³ of a mineral became {a}");
    }
}

/// Mud, snow and a puddle that the same car has been through. Somebody else looks ahead of it,
/// leaves, and comes back while it reverses over its own tracks.
#[test]
fn saved_drive_matches_across_reply_timing() {
    const TICK: f64 = 1. / 30.;
    let ground = |[x, z]: [f64; 2]| {
        let slope = 0.015 * z + 0.008 * x.sin();
        let puddle = (z - 12.).abs() < 6. && x.abs() < 8.;
        Column {
            height: slope,
            soil: [0., 0.15, 0.25, 0.],
            moisture: 0.25,
            water_level: puddle.then_some(slope + 0.04),
            snow_depth: if puddle { 0. } else { 0.10 },
            snow_density: 260.,
            steepest: 0.,
            ..Default::default()
        }
    };
    let drive = |throttle, brake| Controls {
        throttle,
        brake,
        four_wheel_drive: true,
        ..Default::default()
    };
    let (dir, path) = place();
    let open = |path: &Path| {
        let mut w = Domain::new_with_pickup(ground);
        w.open_store(path, 116, 42, 1).unwrap();
        w.set_weather(0., 3., false);
        w
    };
    let mut seed = open(&path);
    for tick in 0..75 {
        let on = tick < 65;
        seed.step(TICK, drive(if on { 0.85 } else { 0. }, !on));
    }
    seed.close_store().unwrap();
    drop(seed);
    compare(|hold| {
        let at_once = hold([0, 0]) == 0;
        let late = hold([0, 0]) > 8;
        let copy = dir
            .path()
            .join(format!("run-{}-{}", hold([0, 0]), hold([0, 1])));
        std::fs::copy(&path, &copy).unwrap();
        let mut w = open(&copy);
        let before = w.inventory();
        let mut timing = Timing::new(w.saved(), hold);
        let forget = |w: &Domain| {
            if !at_once {
                w.saved().state().recent.clear();
            }
        };
        forget(&w);
        let waits = w.loading().waits;
        let mut trace = Vec::new();
        for tick in 0..120 {
            timing.step(w.saved(), tick);
            let (ahead, controls) = match tick {
                0..55 => (10. + 0.45 * tick as f64, drive(0.8, false)),
                55..75 => (80., drive(0., true)),
                _ => (35. - 0.5 * (tick - 75) as f64, drive(-0.65, false)),
            };
            w.set_observers(&[Location::new(3.5, 0., ahead)]);
            w.step(TICK, controls);
            // Some of those that return come from the disk, and with
            // answers at once they are still in memory.
            if tick == 70 {
                if !late {
                    timing.release(w.saved());
                }
                forget(&w);
            }
            assert_eq!(w.loading().waits, waits, "step {tick} waited for the disk");
            let d = w.diagnostics();
            let counts = [
                d.active_tiles,
                d.dynamic_tiles,
                d.refreshed_cells,
                d.snow_steps,
            ];
            let stocks = [d.transferred_m3, d.moved_snow_m3, d.snow_swe_m3, d.water_m3];
            let mut state = motion(&w);
            state.extend(counts.map(|n| n as u64));
            state.extend(stocks.map(f64::to_bits));
            trace.push(state);
        }
        let stats = w.loading();
        timing.release(w.saved());
        w.saved().deliver();
        w.flush_store().unwrap();
        balanced(&before, &w.inventory());
        w.close_store().unwrap();
        let (saved, _) = w.bed.map.sleeping().unwrap();
        assert!(saved.iter().next().is_some());
        for ([x, z], a) in saved.iter() {
            let mut state = vec![x as u64, z as u64];
            for c in &a.sheet().data {
                let e = &c.env;
                let values = [c.layer.bed, e.water.depth, e.snow_swe, c.layer.rut];
                state.extend(values.map(f64::to_bits));
            }
            trace.push(state);
        }
        (trace, stats)
    });
}

fn road(_: [f64; 2]) -> Column {
    Column {
        asphalt: 1.,
        hardness: 1.,
        steepest: 0.,
        ..Default::default()
    }
}

/// At 20 m/s over two saved ridges, 28 cm wide and 12 cm high, which
/// the preview flattens to 3 cm. The wheels must feel them every time.
#[test]
fn on_time_replies_give_identical_wheel_loads_over_saved_ridges() {
    const RIDGES: [Key; 2] = [[-1, 10], [0, 10]];
    let (dir, path) = place();
    let mut seed = Domain::new_empty(road);
    seed.open_store(&path, 1, 42, 1).unwrap();
    for key in RIDGES {
        seed.bed.map.ensure(key, 0);
        for row in [3, 4, 11, 12] {
            for i in row * SIDE..(row + 1) * SIDE {
                seed.bed.map.alter(key, i, |c| c.layer.bed += 0.12);
            }
        }
    }
    seed.close_store().unwrap();
    drop(seed);
    compare(|hold| {
        let copy = dir
            .path()
            .join(format!("run-{}-{}", hold([0, 0]), hold([0, 1])));
        std::fs::copy(&path, &copy).unwrap();
        let mut w = Domain::new_with_pickup(road);
        w.open_store(&copy, 1, 42, 1).unwrap();
        assert!(RIDGES.iter().all(|k| !w.bed.map.ids.contains_key(k)));
        w.correct_pickup(|_, t| {
            t.velocity = [0., 0., 20.];
            for wheel in &mut t.wheels {
                wheel.omega = 20. / (wheel.mount.tyre.radius - wheel.deflection);
            }
            t.sync_wheels();
        });
        // The same times as on the mud, for these steps are half as long.
        let mut timing = Timing::new(w.saved(), hold);
        let (waits, before) = (w.loading().waits, w.inventory());
        let mut trace = Vec::new();
        for tick in 0..111 {
            timing.step(w.saved(), tick / 2);
            let throttle = 0.35;
            w.step(
                DT,
                Controls {
                    throttle,
                    ..Default::default()
                },
            );
            trace.push(motion(&w));
        }
        assert_eq!(w.loading().waits, waits);
        assert!(w.pose().position.relative_to(NOBODY)[2] > 11. * TILE);
        let counts = [&before, &w.inventory()].map(|i| balance::count(i).unwrap());
        assert_eq!(counts[0], counts[1]);
        let stats = w.loading();
        timing.release(w.saved());
        w.saved().deliver();
        w.flush_store().unwrap();
        (trace, stats)
    });
}

/// Water is poured onto a saved puddle while that is read.
#[test]
fn water_flow_repeats_on_time_and_balances_after_a_late_read() {
    let (dir, path) = place();
    let mut seed = Domain::new_empty(road);
    seed.open_store(&path, 1, 42, 1).unwrap();
    seed.bed.map.ensure(A, 0);
    seed.bed.map.alter(A, 51, |c| c.env.water.depth = 0.25);
    seed.close_store().unwrap();
    drop(seed);
    compare(|hold| {
        let copy = dir
            .path()
            .join(format!("run-{}-{}", hold([0, 0]), hold([0, 1])));
        std::fs::copy(&path, &copy).unwrap();
        let mut w = Domain::new_empty(road);
        w.open_store(&copy, 1, 42, 1).unwrap();
        let before = w.inventory().water_equivalent_m3();
        let mut timing = Timing::new(w.saved(), hold);
        let centre = add(at(A).cell, 5, 5);
        let centre = Location::at_cell(centre[0], centre[1]);
        w.set_centres(&[centre]);
        assert!(!w.saved().complete(A));
        let pour = Brush {
            tool: Tool::PourWater,
            radius: 0.35,
            strength: 1.,
            ..Default::default()
        };
        w.brush(centre, pour, 0.05);
        let added = w.diagnostics().edit_water_m3;
        assert!(added > 0.);
        let waits = w.loading().waits;
        let mut trace = Vec::new();
        for tick in 0..30 {
            timing.step(w.saved(), tick / 2);
            w.step_empty(DT, centre);
        }
        assert_eq!(w.loading().waits, waits);
        assert!(w.saved().complete(A));
        assert!(w.diagnostics().transferred_m3 > 0.);
        let more = w.inventory().water_equivalent_m3() - before - added;
        assert!(more.abs() < 1e-6, "{more} m³");
        trace.push(
            w.bed
                .map
                .patch(A)
                .data
                .iter()
                .map(|c| c.env.water.depth.to_bits())
                .collect(),
        );
        let stats = w.loading();
        timing.release(w.saved());
        w.saved().deliver();
        w.flush_store().unwrap();
        (trace, stats)
    });
}
