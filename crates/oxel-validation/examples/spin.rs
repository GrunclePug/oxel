//! `spin <bed or all> [rim speed m/s] [slip] [seconds] [load N]` prints what one wheel
//! does to a level bed, second by second and cell by cell.
use oxel_ground::CELL;
use oxel_validation::soil_bin::{Bed, SoilBin};
use oxel_vehicle::rigid::{CORNER_WEIGHT, Carriage, WIDTH};
use std::collections::BTreeMap;

fn main() {
    let args: Vec<String> = std::env::args().skip(1).collect();
    let number = |k: usize, other: f64| {
        args.get(k).map_or(other, |s| {
            s.parse()
                .expect("speed, slip, seconds and load are numbers")
        })
    };
    let (speed, slip, seconds) = (number(1, 5.), number(2, 1.), number(3, 10.));
    let load = number(4, CORNER_WEIGHT);
    let beds = [
        ("snow", Bed::snow(0.4, 150.)),
        ("sand", Bed::soil([0., 0.6, 0., 0.], 0.02)),
        ("dirt", Bed::soil([0., 0., 0.6, 0.], 0.3)),
        ("mud", Bed::soil([0., 0., 0., 0.6], 0.85)),
        ("gravel", Bed::soil([0.6, 0., 0., 0.], 0.05)),
    ];
    let way = speed * (1. - slip.max(0.)) * seconds;
    for (name, bed) in beds {
        if args[0] != "all" && args[0] != name {
            continue;
        }
        let mut bin = SoilBin::new(bed, [-1.5..1.5, -3.5..1.5 + way], load);
        println!("== {name}, stands {:.3} m deep", bin.sinkage());
        bin.drive(Carriage::slipping(load, speed, slip));
        for s in 1..=10 {
            let [pull, torque] = bin.run(0.1 * seconds);
            let d = bin.world.diagnostics();
            for p in bin.world.pose().wheels[0]
                .patches
                .iter()
                .filter(|p| p.load > 0.)
            {
                println!(
                    "      patch {:6.0} N, normal {:.2?}, length {:.2}, at {:.2?}",
                    p.load, p.normal, p.length, p.point.local
                );
            }
            println!(
                "  {:5.1} s pull {:5.2} of the load, torque {torque:5.0} N m, {:.3} m deep, dug {:4.0} l, slid soil {:4.0} l snow {:4.0} l, {} pieces fly",
                0.1 * seconds * f64::from(s),
                pull / load,
                bin.sinkage(),
                1e3 * d.dug_m3,
                1e3 * d.moved_soil_m3,
                1e3 * d.moved_snow_m3,
                d.particles,
            );
        }
        println!("   m from tyre  lowest highest restless  heap l  hole l");
        let ring = |[x, z]: [f64; 2]| {
            let dx = (x.abs() - 0.5 * WIDTH).max(0.);
            let dz = (z.abs() - 0.15).max(0.);
            (dx.hypot(dz) / 0.25).ceil() as usize
        };
        let mut rings = BTreeMap::<usize, [f64; 3]>::new();
        for t in &bin.cells {
            let g = rings.entry(ring(t.at)).or_default();
            *g = [
                g[0].min(t.lowest),
                g[1].max(t.highest),
                g[2].max(t.restless()),
            ];
        }
        for (k, g) in rings {
            let [heap, hole] = bin.moved(|at| ring(at) == k);
            println!(
                "   {:11.2}  {:6.3}  {:6.3}   {:6.3}  {:6.1}  {:6.1}",
                0.25 * k as f64,
                g[0],
                g[1],
                g[2],
                1e3 * heap,
                1e3 * hole
            );
        }
        println!("   height now in cm, the wheel stands at 0 and drives up the page");
        let mut rows = BTreeMap::<i32, Vec<f64>>::new();
        for t in &bin.cells {
            rows.entry(-(t.at[1] / CELL).floor() as i32)
                .or_default()
                .push(t.now);
        }
        for (k, row) in rows {
            if row.iter().any(|h| h.abs() > 5e-3) {
                let line: String = row.iter().map(|h| format!("{:4.0}", 100. * h)).collect();
                println!("   {:6.2} {line}", (0.5 - f64::from(k)) * CELL);
            }
        }
    }
}
