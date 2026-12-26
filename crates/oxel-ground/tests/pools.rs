//! Worlds that run inside a thread pool of the host.
#![cfg(not(target_arch = "wasm32"))]
use oxel_ground::{Column, Controls, Domain, Location, Mesh};
use std::{
    collections::BTreeSet,
    sync::{
        Arc, Mutex,
        atomic::{AtomicUsize, Ordering::Relaxed},
        mpsc,
    },
    time::Duration,
};

const DT: f64 = 1. / 60.;

/// Ends the test instead of hanging with it. Counts seconds in which this process
/// ran, since a machine that measures something else may stop it for minutes.
fn without_hanging(what: &str, body: impl FnOnce() + Send + 'static) {
    let (done, end) = mpsc::channel();
    let work = std::thread::spawn(move || {
        body();
        let _ = done.send(());
    });
    let late = |_| end.recv_timeout(Duration::from_secs(1)) == Err(mpsc::RecvTimeoutError::Timeout);
    assert!(!(0..180).all(late), "{what} hangs");
    work.join().expect("the body of the test failed");
}

fn hills(x: f64, z: f64) -> Column {
    Column {
        height: 0.1 * (x.sin() + z.cos()),
        soil: [0., 0.5, 0., 0.],
        ..Default::default()
    }
}

fn pool(count: usize) -> rayon::ThreadPool {
    rayon::ThreadPoolBuilder::new()
        .num_threads(count)
        .thread_name(|i| format!("host-{i}"))
        .build()
        .expect("the threads of the pool start")
}

/// A worker that waits for a part of the mesh may pick up the next tick.
#[test]
fn a_world_can_step_and_be_drawn_in_one_pool() {
    static ASKED: AtomicUsize = AtomicUsize::new(0);
    for count in [2, 3, 4, 8] {
        without_hanging(&format!("a pool of {count}"), move || {
            let pool = pool(count);
            let mut world = Domain::new_with_pickup(|[x, z]: [f64; 2]| {
                ASKED.fetch_add(1, Relaxed);
                hills(x, z)
            });
            for _ in 0..10 {
                let mut mesh = Mesh::default();
                world.look(world.pose().position, 400., 2, &mut mesh);
                let world = &mut world;
                let before = ASKED.load(Relaxed);
                pool.in_place_scope(|s| {
                    s.spawn(move |_| mesh.draw());
                    // The tick comes once everyone works on the mesh.
                    while ASKED.load(Relaxed) < before + 1000 {
                        std::hint::spin_loop();
                    }
                    s.spawn(move |_| {
                        world.step(DT, Controls::default());
                        let at = world.pose().position;
                        world.look(at, 400., 2, &mut Mesh::default());
                    });
                });
            }
        });
    }
}

/// A worker that waits for a part of one mesh may pick up the other.
#[test]
fn many_can_draw_one_world_at_once() {
    without_hanging("drawing for six", || {
        let mut world = Domain::new_with_pickup(|[x, z]: [f64; 2]| hills(x, z));
        let mut meshes: [Mesh; 6] = Default::default();
        for _ in 0..40 {
            world.step(DT, Controls::default());
            let world = &world;
            std::thread::scope(|s| {
                for (i, mesh) in meshes.iter_mut().enumerate() {
                    s.spawn(move || {
                        world.mesh(Location::new(40. * i as f64, 0., 0.), 400., 2, mesh)
                    });
                }
            });
        }
    });
}

/// The host has its own reasons for the number of workers it asked for.
#[test]
fn a_world_in_a_pool_of_the_host_keeps_to_its_own_workers() {
    // The first world of the process decides, and here another test may have.
    let _ = Domain::start_workers(2, |_| {});
    let seen = Arc::new(Mutex::new(BTreeSet::new()));
    let names = seen.clone();
    let ground = move |[x, z]: [f64; 2]| {
        let name = std::thread::current().name().unwrap_or("?").to_owned();
        names.lock().unwrap().insert(name);
        hills(x, z)
    };
    let caller = pool(8).install(|| {
        let mut world = Domain::new_with_pickup(ground);
        let mut mesh = Mesh::default();
        for i in 0..20 {
            let at = Location::new(9. * f64::from(i), 0., 0.);
            world.relocate(at, 0.);
            world.step(DT, Controls::default());
            world.mesh(at, 400., 2, &mut mesh);
        }
        std::thread::current().name().unwrap().to_owned()
    });
    let seen = seen.lock().unwrap();
    assert!(seen.iter().any(|n| n.starts_with("ground-")), "{seen:?}");
    let strangers: Vec<_> = seen
        .iter()
        .filter(|n| !n.starts_with("ground-") && **n != caller)
        .collect();
    assert!(
        strangers.is_empty(),
        "{strangers:?} worked besides {caller}"
    );
}
