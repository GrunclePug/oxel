//! Everything solid runs into everything else: the pickup, a ship, a boat, people,
//! crates, trunks. A craft only says in [`Craft::moves`] who moves it, and if it does
//! so itself, what of it is solid. From there on all are the same: no two of them
//! have a line of their own here.
use super::{Card, Craft};
use crate::maps::things::{Side, sides};
use glam::{DQuat, DVec3};
pub use oxel_bodies::bumps::Mover;
use oxel_bodies::bumps::{self, Met};
use oxel_ground::{
    Domain, Location,
    systems::{
        Body, Push, Slot, Span, Time,
        pieces::{Piece, Pieces, Shape},
    },
};
use oxel_walker::Deck;
use std::{cell::RefCell, collections::BTreeMap};

/// Who moves a craft through the world.
pub enum Moves<'a> {
    /// The world does, as its pickup or among its rigid bodies.
    World,
    /// It does so itself, as a guest of the world.
    Itself(&'a mut (dyn OnDeck + Send)),
    /// It is out of reach of this ground and of everything on it.
    Away,
}
/// The lab also lets a walker stand on another craft.
pub trait OnDeck: Mover {
    /// What it carries in its hands. Nobody steps onto that while they hold it.
    fn holds(&self) -> Option<Slot> {
        None
    }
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
#[derive(Default)]
pub struct Bumps {
    bodies: bumps::Bumps<&'static str>,
    /// The sides of the hulls that somebody walked on, one list for each piece.
    hulls: RefCell<BTreeMap<Slot, Hulls>>,
}
type Hulls = (Pieces, Vec<Vec<Side>>);
impl Bumps {
    /// Before a tick: show the world where all of them are. The rest of it, whoever hits
    /// them or lies in their lee, goes on from there by itself.
    pub fn meet(&mut self, world: &mut Domain, crafts: &mut [(&'static Card, Box<dyn Craft>)]) {
        self.bodies.meet(
            world,
            crafts
                .iter_mut()
                .filter_map(|(card, craft)| match craft.moves() {
                    Moves::Itself(mover) => Some((card.key, mover as &mut (dyn Mover + Send))),
                    Moves::World | Moves::Away => None,
                }),
        );
        let ports = world.ports();
        for (card, craft) in crafts.iter_mut() {
            let Moves::Itself(mover) = craft.moves() else {
                continue;
            };
            let held = mover.holds();
            let gave = mover.stand(&|at| self.floors(world, (card, held), at));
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
    /// The bed can be deep under a jetty. Find the same planks a boot
    /// will meet, above the water and no more than a step up from the craft.
    pub fn landing(&self, world: &Domain, from: &Card, at: Location) -> Option<Location> {
        let bed = world.sample(at);
        if bed.water <= 0. {
            return None;
        }
        self.floors(world, (from, None), at)
            .into_iter()
            .filter_map(|floor| floor.deck.top([0., 0.7, 0.], at, 0.))
            .map(|(rise, _)| at.translated([0., rise, 0.]))
            .filter(|p| p.local[1] >= bed.height + bed.water)
            .max_by(|a, b| a.local[1].total_cmp(&b.local[1]))
    }
    /// What somebody at a place can stand on or walk against, but for themselves.
    fn floors(
        &self,
        world: &Domain,
        (own, held): (&Card, Option<Slot>),
        at: Location,
    ) -> Vec<Floor> {
        let ports = world.ports();
        let (bodies, solids) = (
            world.graph().look(&ports.bodies),
            world.graph().look(&ports.pieces),
        );
        let own: Vec<Slot> = self
            .bodies
            .slots(own.key)
            .map(|(_, slot)| slot)
            .chain(held)
            .collect();
        let others = solids.iter().filter(|(slot, _)| !own.contains(slot));
        let mut all = vec![];
        for (slot, pieces) in others {
            let Some(body) = bodies.last(slot).map(|b| b[0]) else {
                continue;
            };
            let away = DVec3::from_array(body.at.relative_to(at));
            let near = |p: &Piece| {
                let arm = DQuat::from_array(body.turn) * DVec3::from_array(p.at);
                p.meets.bodies && (away + arm).length() < p.shape.reach() + REACH
            };
            let near = pieces.iter().enumerate().filter(|(_, p)| near(p));
            for (i, piece) in near {
                if let Shape::Hull { .. } = piece.shape {
                    self.slopes((slot, i), &body, pieces, &mut all);
                } else {
                    all.extend(floor((slot, i), &body, piece, pieces.friction));
                }
            }
        }
        all
    }
    /// All sides of a hull that somebody can stand on.
    fn slopes(&self, (slot, i): (Slot, usize), body: &Body, pieces: &Pieces, all: &mut Vec<Floor>) {
        let mut hulls = self.hulls.borrow_mut();
        // It is cheap to make them again, and few are ever near.
        if hulls.len() > 64 {
            hulls.clear();
        }
        let known = hulls.get(&slot).is_some_and(|h| h.0 == *pieces);
        if !known {
            let of = |p: &Piece| match &p.shape {
                Shape::Hull { points } => sides(points),
                _ => vec![],
            };
            hulls.insert(slot, (pieces.clone(), pieces.iter().map(of).collect()));
        }
        let piece = pieces.iter().nth(i).expect("the caller has it from there");
        let ([x, y, z, a, b, c], turn) = (body.twist, DQuat::from_array(body.turn));
        let lies = turn * DQuat::from_array(piece.turn);
        for (k, side) in hulls[&slot].1[i].iter().enumerate() {
            let tips = lies * side.turn;
            // Boots slide off what is steeper.
            if (tips * DVec3::Y).y < 0.6 {
                continue;
            }
            let arm = turn * DVec3::from_array(piece.at) + lies * side.at;
            let spin = DVec3::new(a, b, c);
            all.push(Floor {
                on: (slot, i, k),
                arm,
                deck: Deck {
                    at: body.at.translated(arm.to_array()),
                    turn: tips.to_array(),
                    velocity: (DVec3::new(x, y, z) + spin.cross(arm)).to_array(),
                    spin: spin.to_array(),
                    boxes: side.boxes.clone(),
                    grip: pieces.friction,
                    sides: false,
                    ..Deck::default()
                },
            });
        }
    }
    /// Those that move themselves, for the tick.
    pub fn guests<'a>(&self, crafts: &'a mut [(&'static Card, Box<dyn Craft>)]) -> Vec<Met<'a>> {
        let met = |(card, craft): &'a mut (&'static Card, Box<dyn Craft>)| match craft.moves() {
            Moves::Itself(mover) => Some(self.bodies.guest(card.key, mover)),
            Moves::World | Moves::Away => None,
        };
        crafts.iter_mut().filter_map(met).collect()
    }
    pub fn slot(&self, card: &Card) -> Option<Slot> {
        self.bodies
            .slots(card.key)
            .find(|(which, _)| *which == 0)
            .map(|(_, slot)| slot)
    }
}

/// Whether somebody who needs `wide` m to each side can stand at a place without touching
/// anything solid.
pub fn is_free(world: &Domain, at: Location, wide: f64) -> bool {
    let ports = world.ports();
    let (bodies, solids) = (
        world.graph().look(&ports.bodies),
        world.graph().look(&ports.pieces),
    );
    let mut foot = at;
    foot.local[1] = world.sample(at).height;
    let spots = [0.3, 0.8, 1.3, 1.7].map(|up| foot.translated([0., up, 0.]));
    solids.iter().all(|(slot, pieces)| {
        let Some(body) = bodies.last(slot).map(|b| b[0]) else {
            return true;
        };
        let turn = DQuat::from_array(body.turn).inverse();
        let own = spots.map(|p| turn * DVec3::from_array(p.relative_to(body.at)));
        pieces.iter().filter(|p| p.meets.bodies).all(|piece| {
            let [low, high] = piece.shape.bounds().map(DVec3::from_array);
            let turn = DQuat::from_array(piece.turn).inverse();
            own.iter().all(|p| {
                let p = turn * (*p - DVec3::from_array(piece.at));
                p.distance(p.clamp(low, high)) > wide
            })
        })
    })
}

/// Somebody on foot knows of what is this close to them, m.
const REACH: f64 = 2.;
/// A box or an upright drum, turned so that Y points through the side that is up now.
fn floor((slot, i): (Slot, usize), body: &Body, piece: &Piece, grip: f64) -> Option<Floor> {
    let ([x, y, z, a, b, c], turn) = (body.twist, DQuat::from_array(body.turn));
    let (half, round) = match piece.shape {
        Shape::Cuboid { half } => (DVec3::from_array(half), false),
        Shape::Cylinder { radius, half } => (DVec3::new(radius, half, radius), true),
        _ => return None,
    };
    let lies = turn * DQuat::from_array(piece.turn);
    let up = lies.inverse() * DVec3::Y;
    let axis = up.abs().max_position();
    if round && axis != 1 {
        return None;
    }
    let side = DVec3::AXES[axis] * up[axis].signum();
    let tips = DQuat::from_rotation_arc(DVec3::Y, side);
    let (half, arm) = (
        (tips.inverse() * half).abs(),
        turn * DVec3::from_array(piece.at),
    );
    let spin = DVec3::new(a, b, c);
    let deck = Deck {
        at: body.at.translated(arm.to_array()),
        turn: (lies * tips).to_array(),
        velocity: (DVec3::new(x, y, z) + spin.cross(arm)).to_array(),
        spin: spin.to_array(),
        boxes: vec![[(-half).to_array(), half.to_array()]],
        grip,
        // They run into those as bodies do.
        sides: false,
        ..Deck::default()
    };
    Some(Floor {
        on: (slot, i, axis + 3 * usize::from(up[axis] < 0.)),
        arm,
        deck,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::craft::Helm;
    use oxel_bodies::{Bodies, Pose, Solid};
    use oxel_ground::{Column, Controls, Guest};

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
            self.bumps.meet(&mut self.world, &mut self.crafts);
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
    /// Between a block and a wall there is no place, beside it there is.
    #[test]
    fn a_gap_is_no_place_to_stand() {
        let mut walk = Walk::new(1.1, 60.);
        let solid = Solid::new(Shape::cuboid([1.5, 0.55, 2.5]), 500.);
        let at = Location::new(3.4, 0.55, 0.);
        walk.bodies.add(&mut walk.world, solid, Pose::at(at));
        let free = |x| is_free(&walk.world, Location::new(x, 0., 0.), 0.35);
        assert!(!free(1.7) && !free(0.) && free(-2.) && free(-1.9));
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
    /// They walk up a low boulder, and onto it.
    #[test]
    fn a_person_stands_on_a_boulder() {
        use oxel_ground::{Column, Controls, Guest};
        use oxel_props::{Thing, Things, kinds};
        let hard = |_: [f64; 2]| Column {
            hardness: 1.,
            joints: 0.,
            ..Column::default()
        };
        let mut world = Domain::new_box(hard, [[-6., -8.], [6., 8.]]);
        let bodies = Bodies::join(&mut world);
        let scale = 1.5 / kinds::BOULDER_A.body().wide;
        let top = kinds::BOULDER_A.body().high * scale;
        let rock = Thing::new(&kinds::BOULDER_A, [0., 0.], 0.)
            .scaled(scale)
            .sunk(top - 0.45);
        let mut things = Things::lay(&world, &bodies, &[rock]);
        let card = Card::find("person").unwrap();
        let mut crafts: Vec<(&'static Card, Box<dyn Craft>)> = vec![(card, (card.build)())];
        crafts[0]
            .1
            .place(&mut world, Location::new(0., 0., -4.), 0.);
        let mut bumps = Bumps::default();
        let at = |crafts: &mut Vec<(&'static Card, Box<dyn Craft>)>| {
            let Moves::Itself(who) = crafts[0].1.moves() else {
                unreachable!()
            };
            who.at().relative_to(Location::ZERO)
        };
        for _ in 0..480 {
            let controls = Controls {
                throttle: f64::from(u8::from(at(&mut crafts)[2] < -0.2)),
                ..Controls::default()
            };
            let helm = Helm {
                controls,
                ..Helm::default()
            };
            crafts[0].1.steer(Some(&helm), 1. / 60.);
            bumps.meet(&mut world, &mut crafts);
            let mut met = bumps.guests(&mut crafts);
            let focus = met[0].at();
            let mut guests: Vec<&mut (dyn Guest + Send)> = met.iter_mut().map(|m| m as _).collect();
            things.gather(&mut world);
            world.step_among(1. / 60., Controls::default(), Some(focus), &mut guests);
            things.follow(&mut world);
        }
        let [x, y, z] = at(&mut crafts);
        assert!(x.abs() < 0.5 && z.abs() < 0.8, "they stand at {x} {z}");
        assert!((0.30..0.55).contains(&y), "their soles are at {y}");
    }
}
