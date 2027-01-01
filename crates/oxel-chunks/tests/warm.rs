//! Keep this binary to a single test. The counter includes all worker threads.
use oxel_chunks::*;
use stats_alloc::{INSTRUMENTED_SYSTEM, Region, StatsAlloc};
use std::{
    alloc::System,
    sync::{Arc, Barrier},
    thread,
};

#[global_allocator]
static ALLOCATOR: &StatsAlloc<System> = &INSTRUMENTED_SYSTEM;

type Sheet = [i64; 256];
type Work = Loader<usize, Sheet, usize>;

fn cycle(loader: &mut Work, published: &mut [i64; 128]) {
    for batch in 0..4 {
        for i in batch * 32..batch * 32 + 32 {
            loader.try_submit(i).expect("reserved page");
        }
        let mut arrived = 0;
        while arrived < 32 {
            let Some(job) = loader.poll() else {
                thread::yield_now();
                continue;
            };
            assert_eq!(job.result, job.page.as_ptr() as usize);
            published[job.request] = job.page.iter().sum();
            arrived += 1;
        }
    }
}

fn run(workers: usize) -> [i64; 128] {
    let start = Arc::new(Barrier::new(workers));
    let mut pool = Loader::new(
        workers,
        32,
        || [0; 256],
        move |i: &usize, p: &mut Sheet| {
            // A full first wave proves the requested number really run together.
            if *i < workers {
                start.wait();
            }
            for (k, v) in p.iter_mut().enumerate() {
                *v = (i * 256 + k) as i64;
            }
            p.as_ptr() as usize
        },
    )
    .expect("start workers");
    let mut out = [0; 128];
    for _ in 0..4 {
        cycle(&mut pool, &mut out);
    }
    let warm = Region::new(ALLOCATOR);
    for _ in 0..32 {
        cycle(&mut pool, &mut out);
    }
    let counts = warm.change();
    assert_eq!(
        (
            counts.allocations,
            counts.reallocations,
            counts.deallocations
        ),
        (0, 0, 0)
    );
    out
}

#[test]
fn workers_give_the_same_world_without_allocating() {
    let expected = std::array::from_fn(|i| 256 * (i as i64 * 256) + 255 * 128);
    assert_eq!(run(1), expected);
    assert_eq!(run(16), expected);

    let a = Address::flat(0, [0; 3]);
    let mut scene = RayScene::new(a, 1., 1);
    scene.insert(
        a,
        RayBrick::volume(|[_, _, h]| Voxel {
            material: u16::from(h == 0),
            density: 0,
        }),
    );
    scene.declare(Address::flat(0, [0, 0, 1]));
    let view = scene.snapshot();
    let warm = Region::new(ALLOCATOR);
    for i in 0..4096 {
        let x = (i % 16) as f32 + 0.5;
        let result = view.ray([x, 1., 40.], [0., 0., -1.], 0., 50.);
        assert!(result.feedback.is_some());
        assert_eq!(result.hit.unwrap().distance, 39.);
    }
    let counts = warm.change();
    assert_eq!(
        (
            counts.allocations,
            counts.reallocations,
            counts.deallocations
        ),
        (0, 0, 0)
    );
}
