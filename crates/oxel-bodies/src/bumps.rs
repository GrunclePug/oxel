//! Moving bodies that another system owns. Join [`crate::Bodies`] once,
//! keep one registry per world, then call [`Bumps::meet`] before each
//! [`Domain::step_among`]. Lend [`Bumps::guest`] to the step so each
//! mover receives its impulses before it drives, even when parked.
use oxel_ground::{Domain, Ground, Guest, Location, Road};
use oxel_systems::{Body, Io, Linear, Next, Push, Slot, Span, Step, pieces::Pieces};
use oxel_vehicle::{Vehicle, rigid::Parking};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};

/// A craft that moves itself. It meets ground and water in [`Guest::meet`].
pub trait Mover: Guest {
    /// Its bodies, a ship may break into several, and what of each is solid. What pushes
    /// one of them knows it by its place in this list. As long as the pieces are the very
    /// same ones, nobody looks at them again.
    fn solid(&mut self) -> Vec<(Body, Pieces)>;
    /// Under which slot the world knows one of them, in every tick.
    fn known(&mut self, _which: usize, _slot: Slot) {}
    /// What others gave one of its bodies in this tick, about its centre of mass. It moves
    /// on from there in its [`Guest::meet`], which comes right after.
    fn shove(&mut self, which: usize, push: Push);
}

/// Persistent correspondence between an owner's key and its body slots.
pub struct Bumps<K> {
    known: BTreeMap<(K, usize), Slot>,
    given: Given,
    collects: bool,
}
impl<K> Default for Bumps<K> {
    fn default() -> Self {
        Self {
            known: BTreeMap::new(),
            given: Given::default(),
            collects: false,
        }
    }
}
type Given = Arc<Mutex<BTreeMap<Slot, Push>>>;

impl<K: Copy + Ord> Bumps<K> {
    /// Register the collector before saving or restoring a world timeline.
    /// Safe to call again. Worlds without saves can wait for the first body.
    pub fn attach(&mut self, world: &mut Domain) {
        if !self.collects {
            collect(world, self.given.clone());
            self.collects = true;
        }
    }

    /// Publish all movers present this tick. Keep the key for as long
    /// as the mover lives. Keys must be unique. Omitted movers leave the collision world.
    pub fn meet<'a>(
        &mut self,
        world: &mut Domain,
        movers: impl IntoIterator<Item = (K, &'a mut (dyn Mover + Send))>,
    ) {
        let mut away = std::mem::take(&mut self.known);
        // Collider insertion and the contact solver must see the same
        // order even when the caller lends the fleet in a different order.
        let mut movers: Vec<_> = movers.into_iter().collect();
        movers.sort_unstable_by_key(|m| m.0);
        for (key, mover) in movers {
            for (which, (body, pieces)) in mover.solid().into_iter().enumerate() {
                let slot = self.show(world, away.remove(&(key, which)), body, pieces);
                self.known.insert((key, which), slot);
                mover.known(which, slot);
            }
        }
        // Somebody got into another craft, or a ship left this ground.
        let ports = world.ports();
        for gone in away.into_values() {
            let graph = world.graph_mut();
            graph.edit(&ports.bodies).leave(gone);
            graph.edit(&ports.pushes).leave(gone);
            graph.edit(&ports.pieces).leave(gone);
            self.given
                .lock()
                .expect("no holder of the lock panicked")
                .remove(&gone);
        }
    }
    /// The slots of all its parts, in the order they were registered.
    pub fn slots(&self, key: K) -> impl Iterator<Item = (usize, Slot)> + '_ {
        self.known
            .range((key, 0)..=(key, usize::MAX))
            .map(|(&(_, which), &slot)| (which, slot))
    }
    /// Wrap a registered mover for the ground step.
    pub fn guest<'a>(&self, key: K, mover: &'a mut (dyn Mover + Send)) -> Met<'a> {
        Met {
            mover,
            pieces: self.slots(key).collect(),
            given: self.given.clone(),
        }
    }
    fn show(
        &mut self,
        world: &mut Domain,
        known: Option<Slot>,
        body: Body,
        pieces: Pieces,
    ) -> Slot {
        let ports = world.ports();
        let slot = known.unwrap_or_else(|| {
            self.attach(world);
            let slot = world.graph_mut().edit(&ports.bodies).enter(vec![body]);
            self.given
                .lock()
                .expect("no holder of the lock panicked")
                .insert(slot, Push::default());
            slot
        });
        // One that lies still changes nothing, and wakes nobody.
        if world.graph().look(&ports.bodies).last(slot) != Some(&[body]) {
            world.graph_mut().edit(&ports.bodies).set(slot, vec![body]);
        }
        if world.graph().look(&ports.pieces).get(slot) != Some(&pieces) {
            world.graph_mut().edit(&ports.pieces).set(slot, pieces);
        }
        slot
    }
}

/// A craft in the tick. It gets what it ran into, and goes on from there.
pub struct Met<'a> {
    mover: &'a mut (dyn Mover + Send),
    pieces: Vec<(usize, Slot)>,
    given: Given,
}
#[deny(clippy::missing_trait_methods)]
impl Guest for Met<'_> {
    fn at(&self) -> Location {
        self.mover.at()
    }
    fn first_wheel(&self) -> Option<usize> {
        self.mover.first_wheel()
    }
    fn supports(&self, hold: &mut dyn FnMut(Location)) {
        self.mover.supports(hold);
    }
    fn undisturbed(&mut self, road: &dyn Road, origin: Location) -> bool {
        if !self.mover.undisturbed(road, origin) {
            return false;
        }
        // A blow collected earlier in this tick still has to reach it.
        let given = self.given.lock().expect("no holder of the lock panicked");
        self.pieces
            .iter()
            .all(|(_, slot)| given.get(slot).is_none_or(|push| *push == Push::default()))
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.shove();
        self.mover.meet(ground, origin, dt);
    }
    fn vehicle(&mut self, origin: Location) -> Option<(&mut Vehicle, oxel_vehicle::Controls)> {
        self.shove();
        self.mover.vehicle(origin)
    }
    fn drive(&mut self, road: &mut dyn Road, origin: Location, dt: f64) {
        self.shove();
        self.mover.drive(road, origin, dt);
    }
}
impl Met<'_> {
    /// Give it what others gave its pieces in this tick.
    fn shove(&mut self) {
        for (piece, slot) in &self.pieces {
            let push = self
                .given
                .lock()
                .expect("no holder of the lock panicked")
                .get_mut(slot)
                .map(std::mem::take)
                .unwrap_or_default();
            if push != Push::default() {
                self.mover.shove(*piece, push);
            }
        }
    }
}

/// Takes in what those got that move themselves, after whoever ran into them.
fn collect(world: &mut Domain, given: Given) {
    let pushes = world.ports().pushes;
    world.graph_mut().add("crafts", Step::new(0), |w| {
        w.rank(Domain::TOUCH + 1);
        let pushes = w.takes(&pushes);
        move |io: &Io, over: Span| {
            let mut pushes = io.take(&pushes);
            for (slot, sum) in given
                .lock()
                .expect("no holder of the lock panicked")
                .iter_mut()
            {
                pushes.take(*slot, over, |_, more| *sum = sum.plus(more));
            }
            Next::Again
        }
    });
}

/// Chassis state at its absolute position, including free fall during this step.
pub fn vehicle_body(v: &Vehicle, at: Location, dt: f64) -> Body {
    let ([x, y, z], [a, b, c]) = (v.velocity, v.angular_velocity);
    let falls = !v.chassis_grounded && v.wheels.iter().all(|w| !w.grounded);
    Body {
        at,
        turn: v.orientation,
        twist: [x, y, z, a, b, c],
        mobility: v.mobility(),
        free: [0., if falls { -v.gravity * dt } else { 0. }, 0., 0., 0., 0.],
    }
}

/// Apply a chassis impulse, waking a parked vehicle before the road step.
/// A vehicle that was pushed must drive in full detail for this step.
pub fn shove_vehicle(v: &mut Vehicle, parking: &mut Parking, push: Push) -> bool {
    if push.six == [0.; 6] {
        return false;
    }
    parking.wake();
    let [x, y, z, a, b, c] = push.six;
    v.apply_wrench([x, y, z], [a, b, c]);
    true
}
