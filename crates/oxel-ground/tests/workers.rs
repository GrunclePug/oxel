#![cfg(not(target_arch = "wasm32"))]

use oxel_ground::Domain;
use std::sync::mpsc;
use std::time::Duration;

#[test]
fn a_host_can_configure_one_shared_pool_before_startup() {
    if std::thread::available_parallelism().map_or(true, |n| n.get() < 2) {
        return;
    }
    // No workers must start on unsupported requests. A later call cannot
    // replace a running pool or change its thread setup.
    assert!(!Domain::start_workers(1, |_| unreachable!()));
    assert!(!Domain::start_workers(9, |_| unreachable!()));
    let (sender, receiver) = mpsc::channel();
    assert!(Domain::start_workers(2, move |index| {
        let thread = std::thread::current();
        sender
            .send((index, thread.name().unwrap().to_owned()))
            .unwrap();
    }));
    let mut names: Vec<_> = (0..2)
        .map(|_| receiver.recv_timeout(Duration::from_secs(5)).unwrap())
        .collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [(0, "ground-0".to_owned()), (1, "ground-1".to_owned())]
    );
    assert!(!Domain::start_workers(2, |_| unreachable!()));
}
