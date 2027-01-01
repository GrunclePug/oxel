//! Loads that somebody puts on the ground by hand.
use crate::scenes::tick;
use oxel_ground::{Controls, Domain, Ground, Guest, Location, Road};

struct Hand<F>(Location, F);
impl<F: FnMut(&mut dyn Road, Location, f64)> Guest for Hand<F> {
    fn at(&self) -> Location {
        self.0
    }
    fn meet(&mut self, _: &mut dyn Ground, _: Location, _: f64) {}
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        (self.1)(road, origin, dt)
    }
}
/// A tick around a place, in which `load` meets the ground as something on tyres does.
pub fn drive_with(
    world: &mut Domain,
    at: Location,
    load: impl FnMut(&mut dyn Road, Location, f64) + Send,
) {
    world.step_among(
        tick(),
        Controls::default(),
        Some(at),
        &mut [&mut Hand(at, load)],
    );
}
