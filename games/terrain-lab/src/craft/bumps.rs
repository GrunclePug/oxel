//! Everything solid runs into everything else: the pickup, a ship, a boat, people,
//! crates, trunks. A craft only says in [`Craft::moves`] who moves it, and if it does
//! so itself, what of it is solid. From there on all are the same: no two of them
//! have a line of their own here.
use super::{Card, Craft};
use glam::{DQuat, DVec3};
use std::{
    collections::BTreeMap,
    sync::{Arc, Mutex},
};
use terrain::{
    Domain, Ground, Guest, Location, Road,
    systems::{Body, Io, Linear, Next, Push, Slot, Span, Step, Time},
};
use terrain_bodies::{Bodies, Shape, Solid};
use terrain_plants::{
    around::{Form, Shape as Bark},
    forest::Forest,
};
use terrain_walker::Deck;

/// Who moves a craft through the world.
pub enum Moves<'a> {
    /// The world does, as its pickup or among its rigid bodies.
    World,
    /// It does so itself, as a guest of the world.
    Itself(&'a mut (dyn Mover + Send)),
    /// It is out of reach of this ground and of everything on it.
    Away,
}
/// A craft that moves itself. It meets ground and water in [`Guest::meet`].
pub trait Mover: Guest {
    /// All that is solid of it, piece by piece. What pushes one of them knows it by
    /// its place in this list.
    fn pieces(&mut self) -> Vec<(Body, Arc<Hull>)>;
    /// What others gave a piece in this tick, about its centre of mass. It moves on
    /// from there in its [`Guest::meet`], which comes right after.
    fn shove(&mut self, piece: usize, push: Push);
    /// For somebody with feet, before the tick: `around` finds the tops of all that is
    /// solid within reach of a place. The answer is what their feet gave such things in
    /// the last tick, each about its centre of mass.
    fn stand(&mut self, _around: &dyn Fn(Location) -> Vec<Floor>) -> Vec<(Slot, Push)> {
        vec![]
    }
}
/// The top of one form of something that others move, and its sides.
pub struct Floor {
    /// The body, which of its forms, and which side of that is up. As long as this is
    /// the same, so is a place on it.
    pub on: (Slot, usize, usize),
    /// From the centre of mass of the body to the middle of the form, in world axes.
    pub arm: DVec3,
    pub deck: Deck,
}
/// The form of a piece. As long as it is the same one, nobody looks at it again.
pub struct Hull {
    /// About its centre of mass. What it weighs its [`Body`] says.
    pub solid: Solid,
    /// How trunks find it, about the same place.
    pub trunks: Vec<Bark>,
}
impl Hull {
    /// One that is the same for trunks, which find each form of it like that.
    pub fn new(solid: Solid, like: fn(Form) -> Bark) -> Self {
        let trunks = bark(&solid, [0.; 3], like);
        Self { solid, trunks }
    }
}

#[derive(Default)]
pub struct Bumps {
    known: Vec<Known>,
    /// Bodies that the world moves, and whether trees know them.
    loads: Vec<Slot>,
    /// What each got in this tick, until its turn comes.
    given: Given,
    collects: bool,
}
struct Known {
    card: &'static Card,
    piece: usize,
    slot: Slot,
    hull: Arc<Hull>,
}
type Given = Arc<Mutex<BTreeMap<Slot, Push>>>;

impl Bumps {
    /// Before a tick: show the world where all of them are.
    pub fn meet(
        &mut self,
        world: &mut Domain,
        bodies: &Bodies,
        forest: Option<&Forest>,
        crafts: &mut [(&'static Card, Box<dyn Craft>)],
    ) {
        let mut here = vec![];
        for (card, craft) in crafts.iter_mut() {
            let Moves::Itself(mover) = craft.moves() else {
                continue;
            };
            for (piece, (body, hull)) in mover.pieces().into_iter().enumerate() {
                here.push(self.show(world, bodies, forest, (*card, piece), body, hull));
            }
        }
        // Somebody got into another craft, or a ship left this ground.
        let ports = world.ports();
        for gone in self.known.extract_if(.., |k| !here.contains(&k.slot)) {
            let graph = world.graph_mut();
            graph.edit(&ports.bodies).leave(gone.slot);
            graph.edit(&ports.pushes).leave(gone.slot);
            self.given.lock().unwrap().remove(&gone.slot);
        }
        // Whatever the world moves runs into the others by itself, but for trees.
        let loads = bodies.slots(world);
        if let Some(forest) = forest {
            for &slot in loads.iter().filter(|s| !self.loads.contains(s)) {
                let solid = bodies.solid(world, slot).expect("it is there");
                forest.shape(
                    world,
                    slot,
                    bark(&solid, solid.centre_of_mass(), Bark::hard),
                );
            }
        }
        self.loads = loads;
        for (card, craft) in crafts.iter_mut() {
            let Moves::Itself(mover) = craft.moves() else {
                continue;
            };
            let gave = mover.stand(&|at| self.floors(world, bodies, card, at));
            let graph = world.graph_mut();
            let from = graph.now();
            for (slot, push) in gave {
                graph.edit(&ports.pushes).give(
                    slot,
                    0,
                    push,
                    Span {
                        from,
                        to: Time(from.0 + 1),
                    },
                );
            }
        }
    }
    /// What somebody at a place can stand on or walk against, but for themselves.
    fn floors(&self, world: &Domain, bodies: &Bodies, own: &Card, at: Location) -> Vec<Floor> {
        let port = world.ports().bodies;
        let look = world.graph().look(&port);
        let near = |slot: Slot, solid: &Solid, centre: [f64; 3], all: &mut Vec<Floor>| {
            if let Some(body) = look.last(slot).map(|b| b[0]) {
                let away = DVec3::from_array(body.at.relative_to(at));
                all.extend(floors(slot, &body, solid, centre).filter(|f| {
                    let half = DVec3::from_array(f.deck.boxes[0][1]);
                    (away + f.arm).length() < half.length() + REACH
                }));
            }
        };
        let mut all = vec![];
        for known in self.known.iter().filter(|k| k.card != own) {
            near(known.slot, &known.hull.solid, [0.; 3], &mut all);
        }
        if world.has_pickup() {
            near(Domain::PICKUP, &Bodies::pickup(), [0.; 3], &mut all);
        }
        for &slot in &self.loads {
            // A copy of a solid is not free, and most lie somewhere else.
            let close = look
                .last(slot)
                .is_some_and(|b| DVec3::from_array(b[0].at.relative_to(at)).length() < FAR);
            if let Some(solid) = bodies.solid(world, slot).filter(|_| close) {
                near(slot, &solid, solid.centre_of_mass(), &mut all);
            }
        }
        all
    }
    fn show(
        &mut self,
        world: &mut Domain,
        bodies: &Bodies,
        forest: Option<&Forest>,
        (card, piece): (&'static Card, usize),
        body: Body,
        hull: Arc<Hull>,
    ) -> Slot {
        let look = world.ports().bodies;
        let slot = if let Some(known) = self
            .known
            .iter_mut()
            .find(|k| k.card == card && k.piece == piece)
        {
            // One that lies still changes nothing, and wakes nobody.
            if world.graph().look(&look).last(known.slot) != Some(&[body]) {
                world.graph_mut().edit(&look).set(known.slot, vec![body]);
            }
            if Arc::ptr_eq(&known.hull, &hull) {
                return known.slot;
            }
            known.hull = hull.clone();
            known.slot
        } else {
            if !std::mem::replace(&mut self.collects, true) {
                collect(world, self.given.clone());
            }
            let slot = world.graph_mut().edit(&look).enter(vec![body]);
            self.given.lock().unwrap().insert(slot, Push::default());
            self.known.push(Known {
                card,
                piece,
                slot,
                hull: hull.clone(),
            });
            slot
        };
        if let Some(forest) = forest {
            forest.shape(world, slot, hull.trunks.clone());
        }
        bodies.meet(world, slot, hull.solid.clone());
        slot
    }
    /// Those that move themselves, for the tick.
    pub fn guests<'a>(&self, crafts: &'a mut [(&'static Card, Box<dyn Craft>)]) -> Vec<Met<'a>> {
        let met = |(card, craft): &'a mut (&'static Card, Box<dyn Craft>)| match craft.moves() {
            Moves::Itself(mover) => {
                let pieces = self
                    .known
                    .iter()
                    .filter(|k| k.card == *card)
                    .map(|k| (k.piece, k.slot));
                Some(Met {
                    mover,
                    pieces: pieces.collect(),
                    given: self.given.clone(),
                })
            }
            Moves::World | Moves::Away => None,
        };
        crafts.iter_mut().filter_map(met).collect()
    }
    /// Under which one of them goes, once it has met the world.
    pub fn slot(&self, card: &Card) -> Option<Slot> {
        self.known
            .iter()
            .find(|k| k.card == card && k.piece == 0)
            .map(|k| k.slot)
    }
}

/// A craft in the tick. It gets what it ran into, and goes on from there.
pub struct Met<'a> {
    mover: &'a mut (dyn Mover + Send),
    pieces: Vec<(usize, Slot)>,
    given: Given,
}
impl Guest for Met<'_> {
    fn at(&self) -> Location {
        self.mover.at()
    }
    fn meet(&mut self, ground: &mut dyn Ground, origin: Location, dt: f64) {
        self.shove();
        self.mover.meet(ground, origin, dt);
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
                .unwrap()
                .get_mut(slot)
                .map(std::mem::take)
                .unwrap_or_default();
            if push != Push::default() {
                self.mover.shove(*piece, push);
            }
        }
    }
}

/// Somebody on foot knows of what is this close to them, m, and of no load whose
/// middle is farther away than that.
const REACH: f64 = 2.;
const FAR: f64 = 10.;
/// The boxes and upright drums of a solid, each turned so that Y points through the
/// side that is up now.
fn floors(slot: Slot, body: &Body, solid: &Solid, centre: [f64; 3]) -> impl Iterator<Item = Floor> {
    let ([x, y, z, a, b, c], turn, at) = (body.twist, DQuat::from_array(body.turn), body.at);
    let floor = move |(i, part): (usize, &terrain_bodies::Part)| {
        let (half, round) = match part.shape {
            Shape::Cuboid { half } => (DVec3::from_array(half), false),
            Shape::Cylinder { radius, half } => (DVec3::new(radius, half, radius), true),
            _ => return None,
        };
        let lies = turn * DQuat::from_array(part.turn);
        let up = lies.inverse() * DVec3::Y;
        let axis = up.abs().max_position();
        if round && axis != 1 {
            return None;
        }
        let side = DVec3::AXES[axis] * up[axis].signum();
        let tips = DQuat::from_rotation_arc(DVec3::Y, side);
        let (half, arm) = (
            (tips.inverse() * half).abs(),
            turn * (DVec3::from_array(part.at) - DVec3::from_array(centre)),
        );
        let spin = DVec3::new(a, b, c);
        let deck = Deck {
            at: at.translated(arm.to_array()),
            turn: (lies * tips).to_array(),
            velocity: (DVec3::new(x, y, z) + spin.cross(arm)).to_array(),
            spin: spin.to_array(),
            boxes: vec![[(-half).to_array(), half.to_array()]],
            // They run into those as bodies do.
            sides: false,
            ..Deck::default()
        };
        Some(Floor {
            on: (slot, i, axis + 3 * usize::from(up[axis] < 0.)),
            arm,
            deck,
        })
    };
    let parts: Vec<Floor> = solid
        .parts
        .iter()
        .enumerate()
        .filter(|(_, p)| p.touches)
        .filter_map(floor)
        .collect();
    parts.into_iter()
}

/// Takes in what those got that move themselves, after whoever ran into them.
fn collect(world: &mut Domain, given: Given) {
    let pushes = world.ports().pushes;
    world.graph_mut().add("crafts", Step::new(0), |w| {
        w.rank(Domain::TOUCH + 1);
        let pushes = w.takes(&pushes);
        move |io: &Io, over: Span| {
            let mut pushes = io.take(&pushes);
            for (slot, sum) in given.lock().unwrap().iter_mut() {
                pushes.take(*slot, over, |_, more| *sum = sum.plus(more));
            }
            Next::Again
        }
    });
}

/// A solid as trunks meet it, from its centre of mass.
fn bark(solid: &Solid, centre: [f64; 3], like: fn(Form) -> Bark) -> Vec<Bark> {
    let one = |part: &terrain_bodies::Part| {
        let turn = DQuat::from_array(part.turn);
        let at = turn.inverse() * (DVec3::from_array(part.at) - DVec3::from_array(centre));
        let block = |half: DVec3| Form::Box {
            low: at - half,
            high: at + half,
        };
        let tube = |half: f64, radius: f64| Form::Round {
            low: at - half * DVec3::Y,
            high: at + half * DVec3::Y,
            radius,
        };
        let form = match &part.shape {
            Shape::Ball { radius } => Form::Ball {
                at,
                radius: *radius,
            },
            Shape::Cuboid { half } => block(DVec3::from_array(*half)),
            Shape::Capsule { radius, half } => tube(*half, *radius),
            // As long, with round ends. A flat one has none.
            Shape::Cylinder { radius, half } if half > radius => tube(half - radius, *radius),
            Shape::Cylinder { radius, half } => block(DVec3::new(*radius, *half, *radius)),
            Shape::Hull { points } => {
                let points = || points.iter().map(|p| DVec3::from_array(*p));
                let (low, high) = (points().reduce(DVec3::min), points().reduce(DVec3::max));
                Form::Box {
                    low: at + low.unwrap_or_default(),
                    high: at + high.unwrap_or_default(),
                }
            }
        };
        Bark { turn, ..like(form) }
    };
    solid.parts.iter().filter(|p| p.touches).map(one).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::Helm;
    use terrain::{Column, Controls};
    use terrain_bodies::Pose;

    /// Somebody walks along Z towards a block that is so high.
    struct Walk {
        world: Domain,
        bodies: Bodies,
        bumps: Bumps,
        crafts: Vec<(&'static Card, Box<dyn Craft>)>,
        block: Slot,
        top: f64,
        dt: f64,
    }
    impl Walk {
        fn new(top: f64, rate: f64) -> Self {
            let mut world = Domain::new_box(
                |_: [f64; 2]| Column {
                    hardness: 1.,
                    joints: 0.,
                    ..Column::default()
                },
                [[-4., -6.], [4., 20.]],
            );
            let bodies = Bodies::join(&mut world);
            let solid = Solid::new(Shape::cuboid([1.5, 0.5 * top, 2.5]), 500.);
            let block = bodies.add(
                &mut world,
                solid,
                Pose::at(Location::new(0., 0.5 * top, 0.)),
            );
            let card = Card::find("person").unwrap();
            let mut who = (card.build)();
            who.place(&mut world, Location::new(0., 0., -4.5), 0.);
            Self {
                world,
                bodies,
                bumps: Bumps::default(),
                crafts: vec![(card, who)],
                block,
                top,
                dt: 1. / rate,
            }
        }
        fn step(&mut self, throttle: f64) {
            let controls = Controls {
                throttle,
                ..Controls::default()
            };
            self.crafts[0].1.steer(
                Some(&Helm {
                    controls,
                    ..Helm::default()
                }),
                self.dt,
            );
            self.bumps
                .meet(&mut self.world, &self.bodies, None, &mut self.crafts);
            let mut met = self.bumps.guests(&mut self.crafts);
            let focus = met[0].at();
            let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
            self.world
                .step_among(self.dt, Controls::default(), Some(focus), &mut guests);
        }
        /// Where their soles are, from the middle of the top of the block.
        fn at(&mut self) -> [f64; 3] {
            let Moves::Itself(who) = self.crafts[0].1.moves() else {
                unreachable!()
            };
            let [x, y, z] = who
                .at()
                .relative_to(self.bodies.pose(&self.world, self.block).unwrap().at);
            [x, y - 0.5 * self.top, z]
        }
    }

    /// They step onto it, and go with it when it drives off.
    #[test]
    fn whoever_stands_on_something_is_carried_along() {
        for rate in [15., 60., 240.] {
            let mut walk = Walk::new(0.4, rate);
            for _ in 0..(8. * rate) as usize {
                let throttle = f64::from(u8::from(walk.at()[2] < -0.3));
                walk.step(throttle);
            }
            let [x, y, z] = walk.at();
            assert!(
                x.abs() < 0.3 && y.abs() < 0.05 && (-0.5..1.).contains(&z),
                "at {rate} Hz they stand at {x} {y} {z}"
            );
            // Off at 1.5 m/s² until it does 3 m/s.
            for tick in 0..(4. * rate) as usize {
                let v = (1.5 * tick as f64 * walk.dt).min(3.);
                walk.bodies
                    .lead(&mut walk.world, walk.block, Some([[0., 0., v], [0.; 3]]));
                walk.step(0.);
            }
            let after = walk.at();
            assert!(
                (after[2] - z).abs() < 0.5 && after[1].abs() < 0.05,
                "at {rate} Hz they went from {z} to {after:?}"
            );
        }
    }
    /// It is no step any more. They stay in front of it and on the ground.
    #[test]
    fn what_is_higher_than_a_step_stops_people() {
        for rate in [15., 60., 240.] {
            let mut walk = Walk::new(0.9, rate);
            for _ in 0..(6. * rate) as usize {
                walk.step(1.);
                let [_, y, z] = walk.at();
                assert!(z < -2.6 && y < -0.8, "at {rate} Hz they got to {y} {z}");
            }
            assert!(
                walk.at()[2] > -3.2,
                "at {rate} Hz they stopped at {}",
                walk.at()[2]
            );
        }
    }
}
