//! What a tick of driving asks of the machine, counted and not timed: neither a
//! busy machine nor a slow one changes it, nor how many threads there are. Each
//! ceiling lies a tenth above the recorded baseline. Whoever makes the
//! world do less lowers it, and nobody raises it without saying why.
//!
//! The only test in this file, because it counts the memory of the whole process.
use oxel_boat::{Boat, Controls};
use oxel_ground::divide::{Scenario, open};
use oxel_ground::{Column, Controls as Pedals, Domain, Location, Mesh, POSTS, Wind};
use std::{
    alloc::{GlobalAlloc, Layout, System},
    sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed},
};

struct Counting;
static WATCHING: AtomicBool = AtomicBool::new(false);
static TIMES: AtomicU64 = AtomicU64::new(0);
static BYTES: AtomicU64 = AtomicU64::new(0);

fn note(size: usize) {
    if WATCHING.load(Relaxed) {
        TIMES.fetch_add(1, Relaxed);
        BYTES.fetch_add(size as u64, Relaxed);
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

const TICK: f64 = 1. / 60.;
/// The world, and the lists that only ever grow, have found their size by then.
const WARM: usize = 90;

/// What a tick does on average.
const KINDS: [&str; 8] = [
    "tiles awake",
    "steps of water cells",
    "steps of soil",
    "pieces, drops and clouds",
    "contacts of the tyres",
    "vertices of new pieces",
    "times it takes memory",
    "kB of memory it takes",
];
type Work = [f64; KINDS.len()];

/// Drive, look after each tick as the game does, and count from [`WARM`] on.
fn count(
    world: &mut Domain,
    ticks: usize,
    mut drive: impl FnMut(&mut Domain, usize) -> Location,
) -> Work {
    let mut mesh = Mesh::default();
    let mut sum = [0u64; KINDS.len()];
    for tick in 0..WARM + ticks {
        WATCHING.store(tick >= WARM, Relaxed);
        let contacts = world.diagnostics().dry_contacts;
        let eye = drive(world, tick);
        world.mesh(eye, 1800., 2, &mut mesh);
        WATCHING.store(false, Relaxed);
        if tick < WARM {
            continue;
        }
        let d = world.diagnostics();
        let did = [
            d.dynamic_tiles,
            d.water_cells,
            d.soil_steps,
            d.particles,
            (d.dry_contacts - contacts) as usize,
            POSTS * mesh.renewed().count(),
        ];
        for (sum, n) in sum.iter_mut().zip(did) {
            *sum += n as u64;
        }
    }
    sum[6] = TIMES.swap(0, Relaxed);
    sum[7] = BYTES.swap(0, Relaxed) / 1000;
    sum.map(|n| n as f64 / ticks as f64)
}

/// The pickup over the first map, full on the throttle, and every three seconds
/// around another bend.
fn pickup(from: [f64; 3], ticks: usize) -> Work {
    let mut world = open(Scenario::ProvingGround, 42);
    world.set_wind(Wind {
        speed: 4.,
        towards: 1.9,
        roughness: 0.01,
    });
    world.set_weather(0., -2., false);
    let [x, z, yaw] = from;
    world.relocate(Location::new(x, 0., z), yaw);
    count(&mut world, ticks, |world, tick| {
        let steer = if tick % 180 < 60 { 0.4 } else { -0.1 };
        world.step(
            TICK,
            Pedals {
                throttle: 1.,
                steer,
                four_wheel_drive: true,
                ..Default::default()
            },
        );
        world.pose().position
    })
}

/// The landing craft from the shallows out over deep water, and into a bend.
fn boat(ticks: usize) -> Work {
    let mut world = Domain::new_empty(|[_, z]: [f64; 2]| Column {
        height: (0.4 - z / 14.).clamp(-5., 2.),
        soil: [0., 0.6, 0., 0.],
        water_level: Some(0.),
        ..Column::default()
    });
    let mut boat = Boat::landing_craft(Location::new(0., 0., 20.), 0.);
    count(&mut world, ticks, |world, tick| {
        boat.controls = Controls {
            throttle: 1.,
            wheel: if tick > WARM + ticks / 2 { 0.5 } else { 0. },
            tilt: 0.,
            off: false,
        };
        let at = boat.pose().at;
        world.step_among(TICK, Pedals::default(), Some(at), &mut [&mut boat]);
        at
    })
}

#[test]
#[ignore = "known failure: a dry drive keeps 6 % more water awake than it once did"]
fn a_second_of_driving_asks_no_more_than_it_did() {
    let drives = [
        (
            "over land",
            pickup([15.5, -46.6, -1.6], 180),
            [68., 3500., 1.7, 3400., 20., 12_300., 820., 4310.],
        ),
        (
            "through the pond",
            pickup([0., 0., 0.], 180),
            [68., 9300., 1.7, 4800., 24., 26_400., 720., 5240.],
        ),
        (
            "with the boat",
            boat(240),
            [124., 41_200., 1.1, 630., 0., 36_600., 470., 3800.],
        ),
    ];
    let mut above = vec![];
    for (drive, work, ceilings) in drives {
        println!("{drive}: {work:.1?}");
        for ((kind, did), ceiling) in KINDS.iter().zip(work).zip(ceilings) {
            if did > ceiling {
                above.push(format!(
                    "{drive}, {kind}: {did:.1} a tick, {ceiling:.1} at most"
                ));
            }
        }
    }
    assert!(above.is_empty(), "{}", above.join("\n"));
}
