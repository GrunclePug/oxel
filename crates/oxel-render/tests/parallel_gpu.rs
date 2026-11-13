//! Exercise concurrent Vulkan setup without restricting the installed drivers.

use std::sync::Barrier;
use std::thread;

use oxel_render::{AdapterChoice, Gpu};

#[test]
fn software_devices_open_in_parallel() {
    for _ in 0..8 {
        let start = Barrier::new(8);
        thread::scope(|scope| {
            let handles: Vec<_> = (0..8)
                .map(|_| {
                    let start = &start;
                    scope.spawn(move || {
                        start.wait();
                        let gpu = Gpu::new(&AdapterChoice::Software).expect("software GPU");
                        assert!(gpu.is_software());
                        gpu
                    })
                })
                .collect();
            // Keep all devices alive until every thread has opened one.
            let devices: Vec<_> = handles
                .into_iter()
                .map(|handle| handle.join().expect("GPU thread"))
                .collect();
            for gpu in &devices[1..] {
                assert_eq!(gpu.instance, devices[0].instance);
            }
        });
    }
}
