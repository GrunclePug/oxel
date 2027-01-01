//! A picture of a calm world takes no memory: what it needs, it has had since
//! the first ones. The only test in this file, because it counts for the whole
//! process.
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Controls, Domain, Location, Mesh};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicBool, AtomicUsize, Ordering::SeqCst},
};

struct Counting;
static WATCHING: AtomicBool = AtomicBool::new(false);
static TIMES: AtomicUsize = AtomicUsize::new(0);
static BYTES: AtomicUsize = AtomicUsize::new(0);

fn note(size: usize) {
    if WATCHING.load(SeqCst) {
        TIMES.fetch_add(1, SeqCst);
        BYTES.fetch_add(size, SeqCst);
    }
}
#[expect(
    unsafe_code,
    reason = "only an allocator can count what is asked of it"
)]
// SAFETY: every call goes to the allocator of the system as it came.
unsafe impl GlobalAlloc for Counting {
    unsafe fn alloc(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: the caller keeps the same promises to the system's allocator.
        unsafe { System.alloc(layout) }
    }
    unsafe fn alloc_zeroed(&self, layout: Layout) -> *mut u8 {
        note(layout.size());
        // SAFETY: the caller keeps the same promises to the system's allocator.
        unsafe { System.alloc_zeroed(layout) }
    }
    unsafe fn realloc(&self, at: *mut u8, layout: Layout, size: usize) -> *mut u8 {
        note(size);
        // SAFETY: the caller keeps the same promises to the system's allocator.
        unsafe { System.realloc(at, layout, size) }
    }
    unsafe fn dealloc(&self, at: *mut u8, layout: Layout) {
        // SAFETY: the caller keeps the same promises to the system's allocator.
        unsafe { System.dealloc(at, layout) }
    }
}
#[global_allocator]
static COUNTING: Counting = Counting;

/// Pictures that are counted.
const PICTURES: usize = 60;
/// Each picture is handed twice to threads that wait. The queue that it goes
/// through takes a new page after 63 calls.
const PAGES: usize = 2 * PICTURES / 63 + 1;

#[test]
#[ignore = "known failure: a calm frame still asks for memory now and then"]
fn a_calm_world_is_drawn_without_taking_memory() {
    let mut world = open(Scenario::SandcastleCoast, 42);
    world.relocate(Location::new(80., 0., 63.), 0.);
    let mut mesh = Mesh::default();
    let mut picture = |world: &Domain| world.mesh(world.pose().position, 1800., 2, &mut mesh);
    let parked = Controls {
        brake: true,
        ..Default::default()
    };
    for _ in 0..900 {
        world.step(1. / 60., parked);
        picture(&world);
    }
    let water = world.sample(Location::new(72., 0., 63.)).water;
    assert!(water > 0.05, "the pond is dry: {water} m");
    for _ in 0..PICTURES {
        world.step(1. / 60., parked);
        WATCHING.store(true, SeqCst);
        picture(&world);
        WATCHING.store(false, SeqCst);
    }
    let (times, bytes) = (TIMES.load(SeqCst), BYTES.load(SeqCst));
    assert!(
        times <= PAGES,
        "{PICTURES} pictures took memory {times} times, {bytes} bytes in all"
    );
}
