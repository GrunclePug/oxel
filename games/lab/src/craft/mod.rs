//! What the player controls. A [`Craft`] steps with the world on the thread of
//! the clock, and says after each tick what frames show of it. Its [`Card`]
//! holds what never changes: its name, its keys, its camera and its shapes. A
//! new craft is one more card in [`FLEET`]. The panel, the start option, the
//! maps' berths and the replays read it from there.
mod boat;
mod bolts;
pub mod bumps;
mod cargo;
pub mod coats;
pub mod exhibit;
mod feet;
#[cfg(test)]
mod fitting;
mod hands;
pub mod person;
pub(crate) mod pickup;
pub mod poles;
pub mod ship;
pub mod wheels;

use bumps::Moves;
use egui::Key;
use glam::{DQuat, DVec3};
use oxel_boat::Wake;
use oxel_bodies::Bodies;
use oxel_ground::{
    Controls, Domain, Location, TruckPose,
    burn::blast::Blast,
    systems::{Look, Port, Slot, params::Params},
};
use oxel_ground_render::{Flame, Light, Part};
use oxel_validation_scenes::scene::Seen;
use oxel_walker::skeleton::{Placed, Pose};
use std::{collections::BTreeSet, sync::Arc};

/// The first one is in every world.
pub static FLEET: &[Card] = &[
    pickup::CARD,
    person::CARD,
    cargo::CARD,
    boat::CARD,
    wheels::MOTORCYCLE,
    wheels::BUGGY,
    wheels::SIXWHEELER,
    wheels::RALLY,
    wheels::SEDAN,
    ship::LANDER,
    ship::ROCKET,
    ship::ORBITER,
    bolts::WHEEL,
    bolts::FLANGE,
    boat::SKIFF,
];

pub struct Card {
    pub key: &'static str,
    pub label: &'static str,
    /// What W and S, A and D, and Space do in it.
    pub stick: [&'static str; 3],
    /// The keys it wants besides those. While the player is in it, the lab uses
    /// them for nothing else.
    pub keys: &'static [Key],
    /// Lines for the panel of controls: what, and with which key.
    pub help: &'static [(&'static str, &'static str)],
    pub camera: Camera,
    /// Where one can look out of it, in the order of the key C. The last one is the seat of
    /// the driver.
    pub eyes: &'static [Eye],
    /// Metres from its middle within which one can get in.
    pub reach: f64,
    /// The only map that it can be on, if there is one.
    pub only: Option<&'static str>,
    pub build: fn() -> Box<dyn Craft>,
    /// The coloured shapes that its parts name by their place in this list.
    pub shapes: fn() -> Vec<Shape>,
    /// Where a cable can hang on it, from its centre of mass.
    pub hooks: &'static [[f64; 3]],
    /// What of it the player can switch, on the dashboard and by key.
    pub switches: &'static [Switch],
    /// Nobody rides in it. They work at it, and it goes nowhere.
    pub bench: bool,
}
/// Each has the same key in every craft: F, L, X and T.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Switch {
    FourWheels,
    LowRange,
    Lock,
    Tyres,
}
impl Switch {
    pub fn key(self) -> Key {
        match self {
            Self::FourWheels => Key::F,
            Self::LowRange => Key::L,
            Self::Lock => Key::X,
            Self::Tyres => Key::T,
        }
    }
}
/// Where the camera stands behind it, in metres.
pub struct Camera {
    pub range: f64,
    /// Of the point it looks at, above the middle of the craft.
    pub lift: f64,
    /// Whether it turns behind a craft that moves.
    pub behind: bool,
}
/// Speed in m/s above which nobody gets out of a vehicle.
pub(crate) const STEP_OUT: f64 = 3.;

/// A place to look out from.
#[derive(Debug, PartialEq)]
pub struct Eye {
    /// As the panel of the camera and the scripts name it.
    pub name: &'static str,
    /// From the centre of mass in the craft's own axes: +Z ahead, +X to the left, +Y up.
    pub at: [f64; 3],
    /// How far down it looks by itself, rad, to have the instruments in view.
    pub down: f64,
}
pub use oxel_vehicle_render::Shape;

impl Card {
    pub fn find(key: &str) -> Option<&'static Card> {
        FLEET.iter().find(|c| c.key == key)
    }
    pub fn is_pickup(&self) -> bool {
        self == &FLEET[0]
    }
    pub fn is_person(&self) -> bool {
        self.key == person::CARD.key
    }
    /// Whether one of its switches has this key.
    pub fn switched_by(&self, key: Key) -> bool {
        self.switches.iter().any(|s| s.key() == key)
    }
}
impl PartialEq for Card {
    fn eq(&self, other: &Self) -> bool {
        self.key == other.key
    }
}
impl std::fmt::Debug for Card {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(self.key)
    }
}

/// Something the player can get into. It lives on the thread of the world.
pub trait Craft: Send {
    /// Apply a server pose without advancing another physics step.
    fn follow(&mut self, _pose: &oxel_server::Pose, _age: f64, _amount: f64) -> f64 {
        0.
    }
    /// Apply the motion of the people whose seats the host assigned.
    fn aboard(&mut self, _crew: oxel_server::Crew, _places: [bool; 3], _swimmer: Option<Location>) {
    }
    /// A craft that carries the walker can take them along and bring them back.
    fn walker(&mut self) -> Option<&mut oxel_walker::Person> {
        None
    }
    /// The same fit as on foot, even while the walker is away.
    fn rider(&mut self) -> Option<&mut oxel_walker::skeleton::Stature> {
        None
    }
    /// A two-wheeler needs a moment to deploy the side stand before leaving.
    fn leave_for(&mut self, _next: &'static Card) -> bool {
        true
    }
    fn dismount(&self) -> Option<&'static Card> {
        None
    }
    /// The side on which they get off, 1 for its left, if it matters.
    fn off(&self) -> Option<f64> {
        None
    }
    /// They got off on that side and have their hands on it.
    fn steps_off(&mut self, _side: f64) {}
    fn can_mount(&self) -> bool {
        true
    }
    /// Nobody can get to it or into it where it is, so that [`Self::recover`] has to.
    fn lost(&self, _world: &Domain) -> bool {
        false
    }
    /// A walker can put both hands on a stopped motorcycle.
    fn guide(&mut self, _who: Option<&mut oxel_walker::Person>, _helm: &Helm, _dt: f64) {}
    /// What they want to take hold of is this and no thing that is nearer.
    fn claims(&self, _who: &oxel_walker::Person) -> bool {
        false
    }
    /// Their hands leave the things around them alone.
    fn spare_things(&mut self, _spares: bool) {}
    /// Why that did not work, for the player.
    fn says(&self) -> Option<&'static str> {
        None
    }
    fn spill(&mut self) -> Option<oxel_walker::motorcycle::Spill> {
        None
    }
    /// Set the feet of a remote rider without stepping the bike again.
    fn seat_rider(&mut self, _world: &Domain, _dt: f64) {}
    fn exchange(&mut self, _who: &mut oxel_walker::Person, _entering: bool) {}
    /// Once in every world, before it is first there. For systems of its own in the
    /// graph of the world, and for the rigid bodies there.
    fn launch(&mut self, _world: &mut Domain, _bodies: &Bodies) {}
    /// Put it at rest above, on or in whatever is there. `heading` runs from +Z
    /// towards +X, in radians.
    fn place(&mut self, world: &mut Domain, at: Location, heading: f64);
    /// Tilt one that has just been placed: over to its left, then nose down, rad. It hangs
    /// so many metres higher and falls from there. `bars` is how far a handlebar is turned.
    fn lay(&mut self, _tilt: [f64; 2], _above: f64, _bars: f64) {}
    /// Set it upright where it is.
    fn recover(&mut self, world: &mut Domain, at: Location, heading: f64) {
        self.place(world, at, heading);
    }
    /// Before every tick of `dt` seconds. Nobody holds the helm of a craft the
    /// player has left.
    fn steer(&mut self, helm: Option<&Helm>, dt: f64);
    /// Player positions in the simulation, independent of the drawing camera.
    fn observe(&mut self, _players: &[Location], _tied: bool) {}
    /// Before every tick too: what its hands do to the world.
    fn act(&mut self, _world: &mut Domain, _dt: f64) {}
    /// Who moves it, and with that how all that is solid in the world runs into it.
    /// Every craft has to say so, or people would walk through the next one.
    fn moves(&mut self) -> Moves<'_>;
    /// Where the player is if the craft has no guest or the player has left its hull.
    fn here(&self, _world: &Domain) -> Option<Location> {
        None
    }
    /// Before the tick, for one that comes down where this world has no ground.
    fn change(&mut self) -> Option<ship::Move> {
        None
    }
    /// Instead of the tick, for one that is [`Moves::Away`].
    fn alone(&mut self, _dt: f64) {}
    /// Step the whole world by itself. Says whether time went on.
    fn run(&mut self, _world: &mut Domain, _dt: f64) -> Option<bool> {
        None
    }
    /// What sticks to its parts now, which it carries around.
    fn wears(&mut self, _world: &mut Domain, _coats: &[Option<Arc<coats::Coated>>]) {}
    /// Load both the machine and its rider before the next physical step.
    fn dressed(&mut self, world: &mut Domain, shown: &Shown) {
        if let Some(coats) = &shown.coats {
            self.wears(world, coats);
        }
    }
    /// Apply self-generated exhaust soot or thermal marks to live coats in the wardrobe.
    fn mark(&mut self, _coats: &mut [Option<&mut oxel_coat::Coat>]) {}
    /// An unattended wheeled guest whose solver the scene can choose.
    fn traffic(&mut self) -> Option<oxel_vehicle::traffic::Candidate<'_>> {
        None
    }
    /// What the pickup is told to do.
    fn drive(&self) -> Option<Controls> {
        None
    }
    /// What can be tuned on it, between two ticks.
    fn params(&mut self) -> Option<&mut dyn Params> {
        None
    }
    fn source<'a>(&'a self, _world: &'a Domain) -> Option<crate::sound::Source<'a>> {
        None
    }
    /// Where a person stands and grips when working at a bench.
    fn bench_worker(&self, _world: &Domain) -> Option<oxel_bolts::Worker> {
        None
    }
    /// Stand and grip at a bench while the player holds the bench's helm.
    fn attend(&mut self, _worker: Option<oxel_bolts::Worker>) {}
    /// Refresh rendered hand grips after the bench has stepped so they never lag one tick.
    fn refresh_attend(&mut self, _worker: Option<oxel_bolts::Worker>) {}
    /// Equip and step handheld tools (shovel, chainsaw, winch hook) on foot.
    /// Returns a shovel bite `(at, brush, duration)` when the blade bites ground,
    /// and whether a chainsaw cut finished this tick.
    fn use_tool(&mut self, _world: &Domain, _order: ToolOrder, _dt: f64) -> ToolOut {
        ToolOut::default()
    }
    /// Start a chainsaw cut at a trunk, or pick up / release a vehicle winch hook.
    fn tree_tool(&mut self, _action: TreeTool) {}
    /// Active winch hook carried on foot `(vehicle_slot, local_hook_offset)`, if any.
    fn carried_hook(&self) -> Option<(oxel_ground::systems::Slot, [f64; 3])> {
        None
    }
    /// Where this craft publishes its engine exhaust blasts, if it has any.
    fn blasts(&self) -> Option<(&Port<Look<Blast>>, Slot)> {
        None
    }
    /// After the tick.
    fn show(&self, world: &Domain) -> Shown;
    /// Exchanges with the air this tick, even when no frame is drawn.
    fn stir(&self, _world: &Domain, _dt: f64, _sources: &mut Vec<crate::weather::Source>) {}
    #[cfg(test)]
    fn set_ground_gate(&mut self, _gate: Option<GroundGate>) {}
    #[cfg(test)]
    fn ground_busy(&self) -> bool {
        false
    }
    #[cfg(test)]
    fn ground_ready(&self) -> bool {
        false
    }
}

#[cfg(test)]
pub(crate) type GroundGate = Arc<dyn Fn() + Send + Sync>;

/// Handheld tool state handed to a person each tick.
#[derive(Clone, Copy, Debug)]
pub struct ToolOrder {
    pub tool: oxel_ground::Tool,
    /// Active continuous stroke `(target, brush)` while button is held.
    pub stroke: Option<(Location, oxel_ground::Brush)>,
    /// Single click stroke `(target, brush)` to trigger one full shovel scoop.
    pub click: Option<(Location, oxel_ground::Brush)>,
}

/// What a person's handheld tool did in this tick.
#[derive(Clone, Copy, Debug, Default)]
pub struct ToolOut {
    /// Shovel blade bite: where the cutting edge is, which brush, and effective time.
    pub bite: Option<(Location, oxel_ground::Brush, f64)>,
    /// Chainsaw finished cutting through the trunk with the guide bar at this world point.
    pub sawed: Option<Location>,
    /// Active saw job was cancelled (walked away or out of reach).
    pub saw_cancelled: bool,
}

/// A tree or winch action requested on foot via G.
#[derive(Clone, Copy, Debug)]
pub enum TreeTool {
    /// Walk up to the trunk at `at` (radius `radius` m) and saw where the guide bar meets the bark.
    Saw { at: Location, radius: f64 },
    /// Pick up the winch hook from this vehicle body and its local hook offset.
    PickHook(oxel_ground::systems::Slot, [f64; 3]),
    /// Release the carried winch hook (after tying to a tree or dropping it).
    DropHook,
    /// Visibly put away a carried forestry tool (such as the chainsaw).
    Stow,
}

/// What the player's hands do.
#[derive(Clone, Copy, Debug, Default)]
pub struct Helm {
    /// Throttle, steering and brake mean the same in every craft: W and S, A
    /// and D, Space. They are analog in a replay. The switches are the pickup's.
    pub controls: Controls,
    /// Where the player looks: yaw and pitch of the camera.
    pub look: [f64; 2],
    /// They look out of the eyes of the person they are.
    pub own_eyes: bool,
    /// How far the stick shifts weight to port. Swimmers still use both axes.
    pub lean: f64,
    /// Those keys of the card that are down.
    pub held: Keys,
    /// Those that went down since the last tick, also when they are up again.
    pub tapped: Keys,
}

/// A set of keys.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Keys([u64; 3]);
impl Keys {
    pub fn has(&self, key: Key) -> bool {
        self.0[key as usize / 64] >> (key as usize % 64) & 1 == 1
    }
    pub fn with(self, others: Self) -> Self {
        Self(std::array::from_fn(|i| self.0[i] | others.0[i]))
    }
    pub fn shares(self, others: Self) -> bool {
        (0..self.0.len()).any(|i| self.0[i] & others.0[i] != 0)
    }
}
impl FromIterator<Key> for Keys {
    fn from_iter<I: IntoIterator<Item = Key>>(keys: I) -> Self {
        let mut set = Self::default();
        for key in keys {
            set.0[key as usize / 64] |= 1 << (key as usize % 64);
        }
        set
    }
}

/// An engine as the dashboard shows it.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Engine {
    /// Of the crank, rad/s, and the most that its controller allows.
    pub turns: f64,
    pub limit: f64,
    /// 0 in neutral, below it in reverse. `None` without a gearbox.
    pub gear: Option<i32>,
    pub stalled: bool,
}
/// One bolt of a bench as the player sees it.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Dot {
    /// To the right and up, in a circle of radius 1.
    pub at: [f32; 2],
    /// Its pull as a share of what it can bear.
    pub fill: f32,
    /// The one in hand.
    pub chosen: bool,
}

/// Liquid water that actually left a craft during one coat update.
#[derive(Clone, Copy, Debug)]
pub struct Runoff {
    /// Centre of the discharged mass in the world.
    pub at: Location,
    pub kg: f64,
    /// Representative drop diameter in metres.
    pub diameter: f64,
    /// Elapsed simulation time covered by this discharge.
    pub seconds: f64,
}

/// What frames see of a craft at a tick.
#[derive(Clone, Debug)]
pub struct Shown {
    pub card: &'static Card,
    /// Main body in this report's obstacles, even when another craft is driven.
    pub obstacle: Option<usize>,
    pub at: Location,
    pub turn: [f64; 4],
    pub velocity: [f64; 3],
    /// Goes up whenever it is put somewhere and did not move there.
    pub placed: u64,
    /// Their `shape` counts through the shapes of the card.
    pub parts: Vec<Part>,
    /// Loaded tyres by index into parts. The wheel and coat share the plane.
    pub contacts: Vec<oxel_vehicle_render::rig::Tread>,
    /// Its wheels, if they are drawn by somebody else.
    pub hubs: Vec<(Location, [f64; 4])>,
    /// Its own shapes in place of those of the card, as many as those, and a number that
    /// changes with them.
    pub fitted: Option<(u64, Arc<Vec<Shape>>)>,
    /// What to call it there, if not by the name of its card.
    pub title: Option<&'static str>,
    /// Short facts for the dashboard, three at most.
    pub gauges: Vec<(&'static str, String)>,
    /// What drives it.
    pub engine: Option<Engine>,
    /// Why the engine is off, in compact and full dashboard sizes.
    pub engine_note: Option<(&'static str, &'static str)>,
    /// It lies on its side, and has to be picked up before anybody gets on.
    pub down: bool,
    pub dots: Vec<Dot>,
    /// The experiment that this is.
    pub exhibit: Option<Arc<Seen>>,
    pub exhibit_from: Option<(Arc<Seen>, f32)>,
    /// Waves it makes, finer than the water of the world can carry.
    pub wake: Option<Wake>,
    /// Water that it stirs, finer still.
    pub churn: Option<oxel_whitewater::Shown>,
    /// The person that this is, to be blended whole.
    pub person: Option<oxel_walker::Shown>,
    /// People who sit in it.
    pub seated: Vec<Pose>,
    /// It rolls too fast for anybody to get out of it or into it.
    pub rolls: bool,
    /// What the panel of the ship that this is shows.
    pub flight: Option<Arc<ship::Dials>>,
    /// What burns behind its engines, and which of them each comes from.
    pub flames: Vec<(usize, Flame)>,
    /// Local lamps and floodlights carried by the craft.
    pub lights: Vec<Light>,
    /// How its engines blow at the air behind them.
    pub blasts: Vec<Blast>,
    /// The dry ground below them and its normal.
    pub ground: Option<(Location, [f64; 3])>,
    /// Rigid-body slot carried by a person's hands, if any.
    pub held: Option<oxel_ground::systems::Slot>,
    /// Rigid-body slots for crafts made of `oxel-bodies` (indexed by `parts`).
    pub slots: Vec<oxel_ground::systems::Slot>,
    /// What sticks to each part, or to the craft where it has none.
    pub coats: Option<coats::Parts>,
    /// The same live outfit follows the rider between saddle and ground.
    pub rider_coats: Option<coats::Parts>,
    pub rider_from: Option<(coats::Parts, f32)>,
    /// Only the current discharge, absent between coat updates.
    pub runoff: Option<Runoff>,
    /// The other end and fraction of the same blend as the parts.
    pub coat_from: Option<(coats::Parts, f32)>,
}

fn between(a: (Location, [f64; 4]), b: (Location, [f64; 4]), t: f64) -> (Location, [f64; 4]) {
    let step = a.0.relative_to(b.0).map(|d| d * (1. - t));
    let [p, q] = [a.1, b.1].map(DQuat::from_array);
    (b.0.translated(step), p.slerp(q, t).to_array())
}
impl Shown {
    /// Something without parts at rest.
    pub fn new(card: &'static Card, at: Location) -> Self {
        Self {
            card,
            obstacle: None,
            at,
            turn: [0., 0., 0., 1.],
            velocity: [0.; 3],
            placed: 0,
            parts: vec![],
            contacts: vec![],
            fitted: None,
            title: None,
            gauges: vec![],
            engine: None,
            engine_note: None,
            down: false,
            dots: vec![],
            exhibit: None,
            exhibit_from: None,
            wake: None,
            churn: None,
            person: None,
            seated: vec![],
            hubs: vec![],
            rolls: false,
            flight: None,
            flames: vec![],
            lights: vec![],
            blasts: vec![],
            ground: None,
            held: None,
            slots: vec![],
            coats: None,
            rider_coats: None,
            rider_from: None,
            runoff: None,
            coat_from: None,
        }
    }
    /// Where a part is, or the craft where it has none.
    pub fn place(&self, part: usize) -> (Location, [f64; 4]) {
        if let Some(person) = &self.person
            && let Some(&joint) = oxel_walker::draw::SEGMENTS.get(part)
        {
            let pose = person.pose();
            let placed = pose.joints[joint as usize];
            return (pose.place.translated(placed.at), placed.turn);
        }
        let hub = part.checked_sub(1).and_then(|i| self.hubs.get(i).copied());
        let part = self.parts.get(part).map(|p| (p.at, p.turn));
        part.or(hub).unwrap_or((self.at, self.turn))
    }
    /// Out of sight of the ground.
    pub fn away(&self) -> bool {
        self.flight.as_ref().is_some_and(|f| f.away)
    }
    /// Nobody gets out of a ship that does not stand on its own ground.
    pub fn sealed(&self) -> bool {
        self.flight
            .as_ref()
            .is_some_and(|f| !f.stands || f.away || f.waits)
    }
    /// The moment at `t` from the tick `self` to the tick `next`.
    pub fn towards(&self, next: &Self, t: f64) -> Self {
        let mut out = next.clone();
        // On another planet the same place is a place elsewhere.
        let chart = |s: &Self| {
            s.flight
                .as_ref()
                .map(|f| (f.chart, std::ptr::from_ref(f.home)))
        };
        // Changing passengers can change both the order of seats and the
        // point the hull counts from. The next picture already has both.
        if self.placed != next.placed
            || self.card != next.card
            || chart(self) != chart(next)
            || self.seated.len() != next.seated.len()
        {
            return out;
        }
        if let (Some(a), Some(b)) = (&self.exhibit, &next.exhibit)
            && t < 1.
            && !Arc::ptr_eq(a, b)
        {
            out.exhibit_from = Some((a.clone(), t as f32));
        }
        out.rider_from = self
            .rider_coats
            .as_ref()
            .map(|parts| (parts.clone(), t as f32));
        out.coat_from = self.coats.as_ref().map(|parts| (parts.clone(), t as f32));
        (out.at, out.turn) = between((self.at, self.turn), (next.at, next.turn), t);
        out.velocity = DVec3::from_array(self.velocity)
            .lerp(DVec3::from_array(next.velocity), t)
            .to_array();
        if let (Some(a), Some(b)) = (&self.person, &next.person) {
            out.person = Some(a.blend(b, t));
        }
        // Seen from the craft. Each on a way of its own, they would shift against each other
        // while it turns, and before an eye in there that shows.
        let turn = DQuat::from_array(out.turn);
        let within = |s: &Self, at: Location, turn: [f64; 4]| {
            let back = DQuat::from_array(s.turn).inverse();
            let at = back * DVec3::from_array(at.relative_to(s.at));
            (at, back * DQuat::from_array(turn))
        };
        // Contacts run in order of their drawn parts. Interpolate the
        // fork and the complete wheel turn separately, even when several
        // spokes have passed the same point between frames.
        let mut tyres = out.contacts.iter_mut().zip(&self.contacts).peekable();
        for (index, (part, was)) in out.parts.iter_mut().zip(&self.parts).enumerate() {
            let tyre = tyres.next_if(|(wheel, _)| wheel.part == index);
            if part.shape == was.shape {
                let (p, q) = within(self, was.at, was.turn);
                let (r, s) = within(next, part.at, part.turn);
                part.at = out.at.translated((turn * p.lerp(r, t)).to_array());
                let pose = if let Some((wheel, old)) = tyre
                    && wheel.part == old.part
                {
                    let sweep = wheel.spin - old.spin;
                    wheel.press = old.press.towards(wheel.press, t as f32);
                    wheel.spin = old.spin + t * sweep;
                    let fork = s * DQuat::from_rotation_x(-sweep);
                    q.slerp(fork, t) * DQuat::from_rotation_x(t * sweep)
                } else {
                    q.slerp(s, t)
                };
                part.turn = (turn * pose).normalize().to_array();
            }
        }
        for (now, was) in out.hubs.iter_mut().zip(&self.hubs) {
            *now = between(*was, *now, t);
        }
        for (now, was) in out.seated.iter_mut().zip(&self.seated) {
            let joints = std::array::from_fn(|i| {
                let [(p, q), (r, s)] = [(self, &*was), (next, &*now)].map(|(craft, pose)| {
                    let joint = pose.joints[i];
                    within(craft, pose.place.translated(joint.at), joint.turn)
                });
                Placed {
                    at: (turn * p.lerp(r, t)).to_array(),
                    turn: (turn * q.slerp(s, t)).normalize().to_array(),
                }
            });
            *now = Pose {
                place: out.at,
                joints,
            };
        }
        out.flames = self.burns(next, (out.at, out.turn), t);
        if self.lights.len() == next.lights.len() {
            let back_a = DQuat::from_array(self.turn).inverse();
            let back_b = DQuat::from_array(next.turn).inverse();
            let s = t as f32;
            for (now, was) in out.lights.iter_mut().zip(&self.lights) {
                let pa = back_a * DVec3::from_array(was.at.relative_to(self.at));
                let pb = back_b * DVec3::from_array(now.at.relative_to(next.at));
                now.at = out.at.translated((turn * pa.lerp(pb, t)).to_array());
                if now.cone > 0. && was.cone > 0. {
                    let wa = back_a * DVec3::from_array(was.way.map(f64::from));
                    let wb = back_b * DVec3::from_array(now.way.map(f64::from));
                    now.way = (turn * wa.lerp(wb, t).normalize_or_zero())
                        .as_vec3()
                        .to_array();
                }
                for k in 0..3 {
                    now.light[k] = was.light[k] + (now.light[k] - was.light[k]) * s;
                }
            }
        }
        out
    }
    /// Its flames on the way to `next`, once it is there. Each stays at its nozzle, and
    /// one that is out at one end lights up or goes out in between.
    fn burns(&self, next: &Self, (at, turn): (Location, [f64; 4]), t: f64) -> Vec<(usize, Flame)> {
        let engines: BTreeSet<usize> = self
            .flames
            .iter()
            .chain(&next.flames)
            .map(|f| f.0)
            .collect();
        let turn = DQuat::from_array(turn);
        let one = |engine: usize| {
            // Seen from the craft.
            let lit = |s: &Self| {
                let back = DQuat::from_array(s.turn).inverse();
                let (_, f) = s.flames.iter().find(|f| f.0 == engine)?;
                Some((
                    back * DVec3::from_array(f.at.relative_to(s.at)),
                    back * DVec3::from_array(f.way),
                    *f,
                ))
            };
            let (was, will) = (lit(self), lit(next));
            let share = was.map_or(0., |_| 1. - t) + will.map_or(0., |_| t);
            let ((p, u, a), (q, v, b)) = (was.or(will)?, will.or(was)?);
            Some((
                engine,
                Flame {
                    at: at.translated((turn * p.lerp(q, t)).to_array()),
                    way: (turn * u.lerp(v, t)).normalize().to_array(),
                    ..a.towards(&b, t as f32).dimmed(share as f32)
                },
            ))
        };
        engines.into_iter().filter_map(one).collect()
    }
    /// Radians from +Z towards +X.
    pub fn heading(&self) -> f64 {
        let front = DQuat::from_array(self.turn) * DVec3::Z;
        front.x.atan2(front.z)
    }
    pub fn speed(&self) -> f64 {
        DVec3::from_array(self.velocity).length()
    }
    /// The rower can turn, stand, leave the boat and swim. Follow the
    /// interpolated skeleton across all of those movements.
    pub fn rower_eye(&self) -> Option<(Location, DQuat)> {
        if self.card != &boat::SKIFF {
            return None;
        }
        let pose = self.seated.first()?;
        let head = pose.joints[oxel_walker::skeleton::Joint::Head as usize];
        let turn = DQuat::from_array(head.turn);
        let at = DVec3::from_array(head.at) + turn * DVec3::new(0., 0.043, 0.1);
        Some((pose.place.translated(at.to_array()), turn))
    }
    /// What the camera follows. It looks a little above the place it is given.
    pub fn subject(&self) -> TruckPose {
        const EYE: f64 = 0.38;
        TruckPose {
            position: self.rower_eye().map_or_else(
                || self.at.translated([0., self.card.camera.lift - EYE, 0.]),
                |(at, _)| at.translated([0., -EYE, 0.]),
            ),
            orientation: self.turn,
            velocity: self.velocity,
            ..Default::default()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_set_holds_the_keys_put_into_it_and_no_others() {
        let some = [
            Key::ArrowDown,
            Key::Q,
            Key::ShiftLeft,
            *Key::ALL.last().unwrap(),
        ];
        let set: Keys = some.into_iter().collect();
        for &key in Key::ALL {
            assert_eq!(set.has(key), some.contains(&key), "{key:?}");
        }
        assert_ne!(set, Keys::default());
    }

    #[test]
    fn a_craft_that_was_put_elsewhere_is_never_shown_on_the_way() {
        let one = |x: f64, placed: u64| Shown {
            turn: DQuat::from_rotation_y(x).to_array(),
            velocity: [0.; 3],
            placed,
            parts: vec![Part {
                key: 0,
                shape: 0,
                at: Location::new(x, 1., 0.),
                turn: [0., 0., 0., 1.],
            }],
            ..Shown::new(&FLEET[2], Location::new(x, 0., 0.))
        };
        let half = one(0., 1).towards(&one(1., 1), 0.5);
        assert!((half.at.relative_to(Location::ZERO)[0] - 0.5).abs() < 1e-12);
        assert!((half.parts[0].at.relative_to(Location::ZERO)[0] - 0.5).abs() < 1e-12);
        assert!((half.heading() - 0.5).abs() < 1e-9);
        assert_eq!(one(0., 1).towards(&one(1., 2), 0.5).at, one(1., 2).at);
    }

    /// A ship at a kilometre per second goes 17 m in a tick. One of its engines burns all
    /// the time, one starts and one stops.
    #[test]
    fn a_flame_stays_at_its_nozzle_in_every_frame() {
        let one = |x: f64, lit: &[usize]| {
            let turn = DQuat::from_rotation_z(0.1 * x);
            let at = Location::new(x, 0., 0.);
            let flame = |&k: &usize| {
                let nozzle = at.translated((turn * DVec3::new(k as f64, -3., 0.)).to_array());
                (
                    k,
                    Flame {
                        at: nozzle,
                        way: (turn * -DVec3::Y).to_array(),
                        mouth: [1.; 3],
                        length: 5.,
                        ..Flame::default()
                    },
                )
            };
            Shown {
                turn: turn.to_array(),
                flames: lit.iter().map(flame).collect(),
                ..Shown::new(&FLEET[2], at)
            }
        };
        for t in [0., 0.25, 0.9] {
            let shown = one(0., &[0, 1]).towards(&one(17., &[0, 2]), t);
            assert_eq!(
                shown.flames.iter().map(|f| f.0).collect::<Vec<_>>(),
                [0, 1, 2]
            );
            let light = [1., 1. - t, t];
            for (k, f) in &shown.flames {
                let from = DQuat::from_array(shown.turn).inverse()
                    * DVec3::from_array(f.at.relative_to(shown.at));
                assert!(
                    (from - DVec3::new(*k as f64, -3., 0.)).length() < 1e-9,
                    "{from}"
                );
                assert!((f64::from(f.mouth[0]) - light[*k]).abs() < 1e-6 && f.length == 5.);
            }
        }
    }
}
