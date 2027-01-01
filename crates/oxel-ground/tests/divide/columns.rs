//! Time the same columns as the ground images, around the ford and across the valley.
use oxel_ground::divide::{Divide, Scenario};
use oxel_ground::Geology;
use std::{hint::black_box, time::Instant};

#[test]
#[ignore = "manual timing in the play profile"]
fn columns() {
    let map = Divide::new(Scenario::ProvingGround, 42);
    black_box(map.column([0, 0]));
    for step in [3, 31] {
        let mut times = [0.; 7];
        for time in &mut times {
            let start = Instant::now();
            for z in -512..512 {
                for x in -512..512 {
                    black_box(map.column([x * step, z * step]));
                }
            }
            *time = start.elapsed().as_secs_f64() * 1e9 / 1024_f64.powi(2);
        }
        times.sort_by(f64::total_cmp);
        println!("step {step}, ns/column {times:.1?}");
    }
}
