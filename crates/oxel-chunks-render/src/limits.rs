//! Measure the resident buffer's actual publication path before travel.
use crate::SurfaceBuffer;
use oxel_chunks::{horizon::Horizon, surface::Pages};
use std::{
    io,
    time::{Duration, Instant},
};

pub const CPU: Duration = Duration::from_micros(500);
pub const UPLOAD: Duration = Duration::from_micros(300);

pub struct Trial {
    /// A software adapter has no physical upload bus to measure.
    pub software: bool,
    pub pages: usize,
    pub bytes: usize,
    pub install: Duration,
    pub submit: Duration,
    pub drained: Duration,
}

/// Reuse one device and pipeline. Include directory invalidations on every
/// trial. Returning every observation lets the caller decide its percentile.
#[expect(
    clippy::disallowed_methods,
    reason = "measure host work and submission budgets"
)]
pub fn calibrate(mut record: impl FnMut(Trial)) -> io::Result<()> {
    let view = Horizon::new(
        [0; 2],
        1.,
        10,
        [0., 0., 2.],
        0.00001,
        |_, _| [0., 1.],
        |_, _| true,
    );
    let slots = 4096;
    let mut pages = Pages::with_prefixes(slots, &vec![16; view.tiles().len()], |_, _| Ok(()))?;
    let mut gpu = SurfaceBuffer::for_pages(&view, &pages)?;
    gpu.upload(&mut pages);
    let mut publisher = gpu.publisher(slots)?;
    let source = (0..slots).map(|i| [i as u32 + 1; 255]).collect::<Vec<_>>();
    let software = gpu.device.adapter_info().device_type == wgpu::DeviceType::Cpu;
    // Upload one leaf envelope per replacement. Travel also refits
    // changed ancestors and measures that extra CPU work on the tick.
    let mut leaves = vec![0; view.tiles().len()];
    for (i, node) in view.nodes().iter().enumerate() {
        if node[7] != 0 {
            leaves[node[7] as usize - 1] = i;
        }
    }
    let mut changed = Vec::with_capacity(slots);
    let mut head = 0;
    // Page IDs are permuted so the directory writes cannot collapse into
    // a single run. Once full, each allocation evicts another page.
    let ids = view.tiles().len();
    let mut run = |n: usize| -> io::Result<Trial> {
        let start = Instant::now();
        pages.begin();
        changed.clear();
        for page in &source[..n] {
            let id = (head * 4051) % ids;
            pages
                .install_detail(id as u32, page)
                .expect("space for batch");
            changed.push(leaves[id]);
            head += 1;
        }
        let bytes = publisher.stage_with_bounds(&mut pages, &view, &mut changed);
        let install = start.elapsed();
        let before = Instant::now();
        publisher.submit();
        let submit = before.elapsed();
        gpu.wait()?;
        let drained = before.elapsed();
        assert!(bytes >= n * 1020);
        Ok(Trial {
            software,
            pages: n,
            bytes,
            install,
            submit,
            drained,
        })
    };
    // Fill every slot and warm both the eviction and compute paths.
    for _ in 0..3 {
        run(slots)?;
    }
    for n in [1, 2, 4, 8, 16, 32, 64, 128, 256, 512, 1024, 2048, 4096] {
        run(n)?;
        for _ in 0..21 {
            record(run(n)?);
        }
    }
    Ok(())
}
