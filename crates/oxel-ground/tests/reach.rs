//! A straight reach with reflecting banks. Each cross section holds eight
//! fine cells or their exact area in wider rows. The same Flow and the same
//! split faces advance these rows as in oxel-ground.
use oxel_ground::{CELL, systems::Time};
use oxel_hydro::flow::{Alone, Cargo, Crew, Flow, Place, SIDE, Water};
use rayon::prelude::*;

struct Team;
impl Crew for Team {
    fn each<T: Send>(&self, items: &mut [T], work: impl Fn(&mut T) + Sync) {
        if items.len() < 24 {
            items.iter_mut().for_each(work);
        } else {
            items.par_iter_mut().with_min_len(8).for_each(&work);
        }
    }
}

const WIDTH: usize = 8;
const GAUGE: f64 = 1000.;
const RISE: f64 = 0.05;

struct Row {
    z: f64,
    place: Place,
    first: usize,
    across: usize,
}

impl Row {
    fn water(&self, flow: &Flow) -> impl Iterator<Item = Water> {
        (self.first..self.first + self.across)
            .map(|i| flow.get(self.place, i).expect("the channel fills each row"))
    }

    fn depth(&self, flow: &Flow) -> f64 {
        self.water(flow).map(|w| w.depth).sum::<f64>() / self.across as f64
    }
}

/// Each pair gives the end of a reach (in 16-cell tiles) and its pitch.
/// Align the change to both grids, so every shared face is covered once.
fn channel(start: i128, reaches: &[(i128, u8)], at: impl Fn(f64) -> Water) -> (Flow, Vec<Row>) {
    let mut flow = Flow::new(CELL, Time(0));
    let mut rows = Vec::new();
    let mut low = start;
    for &(high, level) in reaches {
        let stride = 1 << level;
        assert_eq!((low % stride, high % stride), (0, 0));
        let across = WIDTH >> level;
        let dz = CELL * stride as f64;
        for k in low / stride..high / stride {
            let place = Place { key: [0, k], level };
            let mut cells = Vec::new();
            for j in 0..SIDE {
                let z = (k as f64 * SIDE as f64 + j as f64 + 0.5) * dz;
                let first = j * SIDE;
                rows.push(Row {
                    z,
                    place,
                    first,
                    across,
                });
                cells.extend((first..first + across).map(|i| (i, Some(at(z)))));
            }
            flow.set(place, cells);
        }
        low = high;
    }
    (flow, rows)
}

struct Flood {
    arrival: f64,
    error: f64,
    cells: u64,
}

fn release(coarse: bool) -> Flood {
    // Remove the gate at z = 0. A player at the gauge has at least 9 m of fine
    // water on either side, then two transition bands upstream.
    let bands = [(424, 3), (436, 2), (440, 1), (464, 0)];
    let (mut flow, rows) = channel(-64, if coarse { &bands } else { &[(464, 0)] }, |z| Water {
        depth: if z < 0. { 4. } else { 2. },
        rough: 0.0001,
        ..Water::default()
    });
    let gauge = &rows[rows.partition_point(|r| r.z < GAUGE)];
    let volume = flow.volume();
    println!("front,{coarse},0,0");
    let mut error = 0_f64;
    let mut before = gauge.depth(&flow);
    let target = before + RISE;
    for second in 1..=300 {
        flow.advance(flow.now().after(1.), &Team);
        error = error.max((flow.volume() / volume - 1.).abs());
        let time = f64::from(second);
        let head = rows
            .iter()
            .rev()
            .find(|r| r.depth(&flow) >= target)
            .expect("the reservoir still stands above the gauge threshold");
        println!("front,{coarse},{time},{}", head.z);
        let now = gauge.depth(&flow);
        if now >= target {
            return Flood {
                arrival: time - 1. + (target - before) / (now - before),
                error,
                cells: flow.done.cells,
            };
        }
        before = now;
    }
    panic!("the flood never reached the gauge");
}

#[test]
#[ignore = "full kilometre reference, use the play profile and eight Rayon threads"]
fn a_breach_one_km_from_the_gauge() {
    let fine = release(false);
    let wide = release(true);
    for (name, run) in [("fine", &fine), ("wide", &wide)] {
        println!(
            "{name},arrival={},volume_error={},cells={}",
            run.arrival, run.error, run.cells
        );
        assert!(run.error < 0.001);
    }
    assert!((wide.arrival / fine.arrival - 1.).abs() < 0.1);
    assert!(wide.cells < fine.cells);
}

/// A periodic reach isolates face transport from boundary forcing. No
/// bed drag: every section must pass the initial discharge indefinitely.
#[test]
fn a_steady_river_carries_silt_across_three_changes_of_pitch() {
    let depth = 1.25;
    let speed = 0.75;
    let (mut flow, rows) = channel(0, &[(8, 0), (16, 1), (24, 2), (32, 3)], |_| Water {
        depth,
        speed: [0., speed],
        ..Water::default()
    });
    // Tag just the upstream cross section so an impermeable seam fails.
    let mut load = Cargo::default();
    load[5] = 0.001;
    flow.load(rows[0].place, (0..WIDTH).map(|i| (i, load)));
    let amount = WIDTH as f64 * CELL.powi(2) * load[5];
    flow.endless(32 * SIDE as i128);
    flow.brakes = false;
    let volume = flow.volume();
    let target = depth * speed * (WIDTH as f64 * CELL);
    let mut worst = [0_f64; 4];
    let mut carried = [0_f64; 4];
    // A little more than one circuit (72 m at 0.75 m/s).
    for _ in 0..100 {
        flow.advance(flow.now().after(1.), &Alone);
        let mut stock = [0.; 4];
        for row in &rows {
            let dx = CELL * f64::from(1 << row.place.level);
            let chunk = flow.chunk(row.place).expect("the reach is resident");
            for i in row.first..row.first + row.across {
                if let Some(cargo) = chunk.cargo(i) {
                    stock[usize::from(row.place.level)] += dx * dx * cargo[5];
                }
            }
            let q = dx * row.water(&flow).map(|w| w.depth * w.speed[1]).sum::<f64>();
            let error = &mut worst[usize::from(row.place.level)];
            *error = error.max((q - target).abs());
        }
        assert!((stock.iter().sum::<f64>() - amount).abs() < 1e-12);
        for (peak, here) in carried.iter_mut().zip(stock) {
            *peak = peak.max(here);
        }
    }
    println!("Discharge errors in m³/s {worst:?}, peak silt volumes in m³ {carried:?}");
    assert!(worst.into_iter().all(|e| e < 1e-10));
    assert!(carried.into_iter().all(|x| x > 0.));
    assert!((flow.volume() - volume).abs() < 1e-10);
}
