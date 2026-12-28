//! Timings of one pass on one domain. The vehicle runs the same sequential
//! wheel queries as Lent. Only the profiling run times individual calls.
use oxel_ground::{
    Contact, Ground, Immersion, Jet, Reaction, Road, Rolling, Tread, Underside,
    systems::{
        Body, Froth, Push,
        ground::{Strength, Surface, Wave, Waves},
        math::Vec3,
        skin::Skin,
    },
};
use oxel_vehicle::{Cargo, Vehicle, rigid::bed::Bed};
use std::cell::Cell;

#[derive(Clone, Copy, Default)]
pub struct Calls {
    pub support: f64,
    pub press: f64,
    pub water: f64,
    pub cargo: f64,
    pub fit: f64,
    pub settle: f64,
}

pub struct Meter<'a> {
    pub road: &'a mut dyn Road,
    pub calls: Cell<Calls>,
    pub fitted: Cell<bool>,
}

// Keep forwarding and measuring together so a pressure or cargo callback
// never falls back to the default hard, dry road during profiling.
macro_rules! read {
    ($column:ident, $name:ident($($param:ident:$ty:ty),*) -> $out:ty) => {
        fn $name(&self, $($param:$ty),*) -> $out {
            let start = crate::measure::clock();
            let value = self.road.$name($($param),*);
            let mut costs = self.calls.get();
            costs.$column += start.elapsed().as_secs_f64() * 1000.;
            self.calls.set(costs);
            value
        }
    };
}
macro_rules! write {
    ($column:ident, $name:ident($($param:ident:$ty:ty),*) $( -> $out:ty)?) => {
        fn $name(&mut self, $($param:$ty),*) $( -> $out)? {
            let start = crate::measure::clock();
            let value = self.road.$name($($param),*);
            self.calls.get_mut().$column += start.elapsed().as_secs_f64() * 1000.;
            value
        }
    };
}

impl Ground for Meter<'_> {
    read!(support, gravity() -> f64);
    read!(support, sample(x: f64, z: f64) -> Surface);
    read!(support, height(x: f64, z: f64) -> f64);
    read!(support, loaded(x: f64, z: f64, p: f64, w: f64) -> f64);
    read!(support, rut(x: f64, z: f64) -> f64);
    read!(
        support,
        strength(x: f64, z: f64, p: f64, w: f64) -> Option<Strength>
    );
    write!(press, apply(c: Contact));
    write!(press, apply_shape(c: Contact, shape: &Underside));
    write!(
        press,
        press(who: u64, skin: &Skin, bodies: &[Body], due: &[Push], dt: f64) -> Vec<Push>
    );
    write!(water, immerse(rod: Immersion) -> Reaction);
    write!(water, stir(point: Vec3, impulse: Vec3) -> Vec3);
    write!(water, peel(jet: &Jet) -> Vec3);
    write!(
        water,
        breathe(point: Vec3, velocity: Vec3, air_m3: f64, largest_m: f64)
    );
    write!(
        water,
        froth(from: Vec3, to: Vec3, radius: f64, froth: Froth)
    );
    read!(water, wave(x: f64, z: f64) -> Wave);
    fn waves(&mut self) -> Option<&mut dyn Waves> {
        self.road.waves()
    }
}
impl Road for Meter<'_> {
    read!(support, revision() -> u64);
    read!(
        support,
        unchanged(v: &Vehicle, reach: f64, since: u64) -> bool
    );
    fn turns(&mut self, vehicle: &Vehicle, dt: f64) {
        self.fitted.set(false);
        let start = crate::measure::clock();
        self.road.turns(vehicle, dt);
        self.calls.get_mut().press += start.elapsed().as_secs_f64() * 1000.;
    }
    // Vehicle::substep calls wheels first to find the supports, then
    // optionally to settle the loads on the treads. As on Lent, run the
    // wheels in order. Charge nested road queries only once.
    fn wheels<T: Send, const W: usize>(&self, find: impl Fn(&Self, usize) -> T + Sync) -> [T; W] {
        let before = self.calls.get();
        let start = crate::measure::clock();
        let results = std::array::from_fn(|i| find(self, i));
        let elapsed = start.elapsed().as_secs_f64() * 1000.;
        let mut after = self.calls.get();
        let nested = (after.support - before.support)
            + (after.cargo - before.cargo)
            + (after.water - before.water);
        if self.fitted.replace(true) {
            after.settle += elapsed - nested;
        } else {
            after.fit += elapsed - nested;
        }
        self.calls.set(after);
        results
    }
    write!(
        press,
        roll(contact: Contact, rolling: Rolling, tread: Option<&Tread>)
    );
    read!(support, loading(x: f64, z: f64, p: f64, w: f64) -> f64);
    read!(support, bed(x: f64, z: f64, width: f64) -> Option<Bed>);
    write!(cargo, exchange(request: Cargo) -> Cargo);
    read!(cargo, mineral_density() -> [f64; 4]);
    read!(cargo, mineral_fractions(x: f64, z: f64) -> Option<[f64; 4]>);
    read!(support, gravel_d50(x: f64, z: f64) -> f64);
    write!(water, oncoming_water(request: Immersion) -> [f64; 2]);
    write!(
        water,
        immerse_tread(request: Immersion, tread: &Tread, spin: f64) -> Reaction
    );
    write!(water, wades(first: usize, dt: f64));
    write!(
        water,
        finish_immersion(vehicle: &Vehicle, dt: f64) -> Reaction
    );
}
