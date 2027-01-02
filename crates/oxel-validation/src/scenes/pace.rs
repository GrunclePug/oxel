//! The step of every rig, in one place. The simulation defaults to 60 steps a second,
//! and so do the rigs unless somebody asks for another one. A reading that changes
//! with it says that a law counts ticks instead of seconds.
use std::sync::OnceLock;

const USUAL: f64 = 1. / 60.;
static TICK: OnceLock<f64> = OnceLock::new();

/// Seconds in a tick. All worlds of a rig step by this. What the engine does
/// several times in a tick, a rig does at `tick() / 4.` for example.
pub fn tick() -> f64 {
    *TICK.get_or_init(|| USUAL)
}
/// How many of them come next to this time, at least one.
pub fn ticks(seconds: f64) -> i32 {
    (seconds / tick()).round().max(1.) as i32
}
/// The step of a law that has a tempo of its own, such as a minute for the heat
/// in the ground. It is longer or shorter by as much as the tick is.
pub fn scaled(step: f64) -> f64 {
    step * (tick() / USUAL)
}
/// Choose the tick for this process, before the first rig runs. Rigs share what
/// they have computed once, so a process has only one.
///
/// # Panics
/// If a rig has asked already.
pub fn set_tick(seconds: f64) {
    assert!(TICK.set(seconds).is_ok(), "the tick is chosen already");
}
/// Into how many equal parts a tick has to be cut so that none is longer than `most`, and
/// how long they are, s. What is longer by a rounding is not longer.
pub(crate) fn cut(dt: f64, most: f64) -> (usize, f64) {
    let parts = (dt / most - 1e-4).ceil().max(1.);
    (parts as usize, dt / parts)
}
