//! Trees of a [`Domain`]: a rule says where they stand, and whatever bumps,
//! blows, digs, soaks, saws or pulls meets the same roots and wood.
//!
//! ```
//! use oxel_ground::{Column, Domain, Location};
//! use oxel_plants::{forest::Forest, species::SPRUCE, Tree};
//!
//! let loam = |_: [f64; 2]| Column { soil: [0.1, 0.4, 0.7, 0.], ..Column::default() };
//! let mut world = Domain::new_empty(loam);
//! let forest = Forest::join(&mut world);
//! let at = Location::new(4., 0., 4.);
//! let tree = forest.plant(&mut world, Tree::new(&SPRUCE, 0.1, 7.), at, 0.);
//! forest.saw(&mut world, tree, 0.3, [1., 0., 0.]); // falls towards +X
//! for _ in 0..60 * 8 {
//!     world.step_empty(1. / 60., at);
//! }
//! let lies = &forest.moved(&world)[1];
//! assert!(lies.links[0].put([0., 6., 0.].into()).x > 5.);
//! ```
//!
//! A tree at rest is a place and a seed. It becomes a [`Moving`] body when
//! something touches it, when a gust comes near to what it stands, or when the
//! ground at its foot changes, and a stem again when it has stood through. What
//! fell sleeps until something stirs it.
//!
//! To draw a forest, go through the tiles in sight for what stands, and through
//! [`Forest::moved`] for the rest:
//!
//! ```
//! # use oxel_ground::{Column, Domain, Location};
//! # use oxel_plants::{forest::{Forest, looks}, grove::{Cover, Layer, tile_of}, math::*};
//! # use oxel_plants::{shape::{Detail, Dress, mesh}, species::*, sway::*};
//! # let loam = |_: [f64; 2]| Column { soil: [0.1, 0.4, 0.7, 0.], ..Column::default() };
//! # let mut world = Domain::new_empty(loam);
//! # let (eye, seconds) = (Location::ZERO, 3.);
//! let forest = Forest::join(&mut world);
//! forest.grow(&mut world, 7, |_: Location| {
//!     // None where there is a road, a lake or a meadow.
//!     Some(Cover::of([Layer::new(vec![(&SPRUCE, 0.8), (&BIRCH, 0.2)], 700., 45.)]))
//! });
//! let summer = Dress { leaves: 1., snow: 0. };
//! // Again when `forest.changes(&world, tile)` is another number.
//! for stem in forest.standing(&world, tile_of(eye)) {
//!     // Kept by whoever draws, one for each stem, or a few for each species.
//!     let parts = mesh(&stem.tree, looks(stem.seed), Detail::Middle, summer);
//!     let at = world.sample(stem.at);
//!     let ground = at.height - at.snow;
//!     let [x, _, z] = stem.at.relative_to(eye);
//!     // Kept for each stem from frame to frame, or its top would jump with each
//!     // change of the wind. In a shader: a share of `swing.at` for each vertex.
//!     let (sway, wind) = (Sway::of(&stem.tree, 9.81), DVec3::new(6., 0., 0.));
//!     let mut swing = Swing::new(&sway, wind, [x, z]);
//!     swing.go_on(&sway, wind, &Gusts::new(seconds, wind.length()), 1. / 60.);
//!     for v in parts.iter().flat_map(|p| &p.vertices) {
//!         let grew = DQuat::from_rotation_y(stem.yaw) * DVec3::from_array(v.position.map(f64::from));
//!         let share = sway.at(f64::from(v.hangs) / stem.tree.height);
//!         let _drawn = DVec3::new(x, ground - eye.local[1], z) + grew + share * swing.top(&sway);
//!     }
//! }
//! for tree in forest.moved(&world) {
//!     // The mesh again when `tree.form()` is another number, `pose` each frame.
//!     let parts = tree.mesh(Detail::Near, summer);
//!     let _drawn = parts.iter().flat_map(|p| &p.vertices).map(|v| tree.pose(v));
//!     let _from = tree.origin.relative_to(eye);
//! }
//! ```
mod cuts;
mod drawn;
mod piece;
pub mod saw;
mod site;
mod woods;
pub use cuts::{Cut, Cuts};
pub use drawn::{Bow, Break, Drawn, Edge, Held, Hinge, Root};
pub use piece::Canopy;
pub use woods::{BlastWave, Exhaust, Hold, Meet, saved::SavedCuts};
use woods::{Order, Outside, Woods, build_blasts};

use crate::{
    grove::{Cover, Grove, Lush, Name, Stem, Tile},
    math::*,
    species::Tree,
};
use oxel_ground::{Domain, Location, burn::blast::Blast};
use oxel_systems::{Io, Look, Next, Port, Ports, Slot, Span, Step};

/// The trees of one [`Domain`]. Clones speak of the same trees.
#[derive(Clone)]
pub struct Forest {
    woods: Port<Woods>,
    ports: Ports,
}
/// The far end of a cable.
#[derive(Clone, Copy, Debug)]
pub enum End {
    Place(Location),
    /// A body in [`Ports::bodies`], and a point in its own axes from its centre
    /// of mass.
    Body(Slot, [f64; 3]),
}
/// A tree to act on, whether it stands or lies about.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Which {
    Stem(Name),
    /// Something that moved, by its slot in [`Forest::moved`].
    Piece(Slot),
}
impl From<Name> for Which {
    fn from(name: Name) -> Self {
        Self::Stem(name)
    }
}
/// What a hand or a saw can reach.
#[derive(Clone, Copy, Debug)]
pub struct Found {
    pub which: Which,
    pub tree: Tree,
    /// Height on the tree, m, and how far its bark is from the place.
    pub height: f64,
    pub gap: f64,
}
/// So many trees of a size look unlike each other. A mesh takes milliseconds to
/// make, so whoever draws shares them.
pub const LOOKS: u32 = PLAIN + 2;
/// The first of them are of trees that grew straight on. One of the next is forked, the
/// other crooked. Few trees have those.
pub const PLAIN: u32 = 3;
/// Makes [`crate::shape::mesh`] draw this tree and no other of its size.
pub fn looks(seed: u64) -> u32 {
    (seed ^ (seed >> 32)) as u32 % LOOKS
}
/// The first seed from this one on that is of a plain tree, or of an odd one.
pub(crate) fn alike(seed: u64, odd: bool) -> u64 {
    (0..)
        .map(|i| seed.wrapping_add(i))
        .find(|&s| (looks(s) >= PLAIN) == odd)
        .expect("each of them comes up again")
}

impl Forest {
    /// Let a world have trees. Do it once. All that has something solid in
    /// [`Ports::pieces`] can hit them.
    ///
    /// # Panics
    /// If it has them already.
    pub fn join(world: &mut Domain) -> Self {
        let (ports, ground) = (world.ports(), world.ground());
        let graph = world.graph_mut();
        let woods = graph.port("woods", "", Woods::default());
        graph.add("trees", Step::new(0), |w| {
            // Before the bodies, which so get this in the same tick too.
            w.rank(Domain::TOUCH - 1);
            let (woods, land) = (w.writes(&woods), w.writes(&ground));
            let (air, gravity) = (w.reads(&ports.air), w.reads(&ports.gravity));
            let look = w.senses(&ports.bodies, |_| 0, |a, b| a != b);
            let (pushes, solids) = (w.gives(&ports.pushes), w.reads(&ports.pieces));
            move |io: &Io, over: Span| {
                io.write(&woods).tick(&mut Outside {
                    land: &mut io.write(&land),
                    air: &io.read(&air),
                    gravity: &io.read(&gravity),
                    look: &io.read(&look),
                    solids: &io.read(&solids),
                    pushes: &mut io.give(&pushes),
                    over,
                });
                Next::Again
            }
        });
        graph.add("wheels on wood", Step::new(0), |w| {
            w.rank(Domain::MEET + 1);
            let (woods, land) = (w.writes(&woods), w.writes(&ground));
            move |io: &Io, _: Span| {
                io.write(&woods).follow_wheels();
                io.write(&land).set_obstacles(None);
                Next::Again
            }
        });
        Self { woods, ports }
    }
    /// Let a forest grow. The rule says what grows at a place, and the seed makes
    /// one forest of it. Trees that were there leave.
    pub fn grow(
        &self,
        world: &mut Domain,
        seed: u64,
        rule: impl Fn(Location) -> Option<Cover> + Send + Sync + 'static,
    ) {
        self.settle(world, Grove::new(seed, rule));
    }
    /// The same with a grove that is there already.
    pub fn settle(&self, world: &mut Domain, grove: Grove) {
        world.graph_mut().edit(&self.woods).grow(grove);
    }
    /// Let more, older or fewer trees grow at the same places. Those that somebody moved or
    /// planted stay, and none comes where a body is.
    pub fn turn(&self, world: &mut Domain, lush: Lush) {
        world.graph_mut().edit(&self.woods).turn(lush);
    }
    /// Configure how falling trees meet neighbours and fallen logs.
    pub fn set_meet(&self, world: &mut Domain, meet: Meet) {
        world.graph_mut().edit(&self.woods).meet = meet;
    }
    /// Configure how rocket and lander exhaust acts on trees and floor cover.
    pub fn set_exhaust(&self, world: &mut Domain, exhaust: Exhaust) {
        world.graph_mut().edit(&self.woods).exhaust = exhaust;
    }
    /// Configure stem/limb breaking strength and root anchorage grip.
    pub fn set_hold(&self, world: &mut Domain, hold: Hold) {
        world.graph_mut().edit(&self.woods).set_hold(hold);
    }
    /// Let engine exhaust jets in `jets` bend, break and strip nearby trees and floor cover.
    /// Jets that are off sleep and cost nothing.
    pub fn blow(&self, world: &mut Domain, jets: &Port<Look<Blast>>, slot: Slot) {
        let source = world.graph_mut().edit(&self.woods).next_blast_source();
        let (ports, ground, woods) = (world.ports(), world.ground(), self.woods.clone());
        world
            .graph_mut()
            .add(format!("exhaust on trees {source}"), Step::new(0), |w| {
                // Before `trees`, so trees see current blasts in the same tick.
                w.rank(Domain::TOUCH - 2);
                let on = move |l: &Look<Blast>| {
                    l.last(slot)
                        .is_some_and(|list| list.iter().any(|j| j.plume.force > 0.))
                };
                let jets = w.senses(jets, on, |was, is| was != is);
                let air = w.senses(&ports.air, |_| 0u32, |_, _| false);
                let land = w.senses(&ground, |_| 0u32, |_, _| false);
                let woods = w.writes(&woods);
                move |io: &Io, over: Span| {
                    let jets = io.read(&jets);
                    if !on(&jets) {
                        io.write(&woods).set_blasts(source, Vec::new());
                        return Next::Sleep;
                    }
                    let list = jets.last(slot).unwrap_or_default();
                    if list.is_empty() {
                        io.write(&woods).set_blasts(source, Vec::new());
                        return Next::Sleep;
                    }
                    let air = io.read(&air).at(list[0].from, 0., over.from);
                    let land = io.read(&land);
                    let mut woods = io.write(&woods);
                    if !woods.exhaust.enabled {
                        woods.set_blasts(source, Vec::new());
                        return Next::Again;
                    }
                    let built = build_blasts(list, &air, &land, woods.exhaust.reach);
                    woods.set_blasts(source, built);
                    Next::Again
                }
            });
    }
    /// Active ground-impinging exhaust waves seen by trees, grass and flying debris.
    pub fn blasts(&self, world: &Domain) -> Vec<BlastWave> {
        world.graph().look(&self.woods).blasts()
    }
    /// Plant one tree. It stands on the ground whatever height is given.
    pub fn plant(&self, world: &mut Domain, tree: Tree, at: Location, yaw: f64) -> Name {
        world.graph_mut().edit(&self.woods).plant(tree, at, yaw)
    }
    /// Look after the trees around this place as well as those around the bodies:
    /// somebody digs there, or pours water. Not for a camera, or what falls would
    /// depend on who looks.
    pub fn watch(&self, world: &mut Domain, at: Option<Location>) {
        world.graph_mut().edit(&self.woods).watched = at;
    }
    /// Create two already severed pieces for a scene or fixture. For work
    /// with a chainsaw use [`Self::work`] instead.
    pub fn saw(&self, world: &mut Domain, tree: impl Into<Which>, height: f64, falls: [f64; 3]) {
        let falls = DVec3::from_array(falls).with_y(0.).normalize_or_zero();
        let order = Order::Sever(tree.into(), height, falls);
        world.graph_mut().edit(&self.woods).orders.push(order);
    }
    /// The most recent cut on this piece, including a kerf left by someone else.
    pub fn sawing(&self, world: &Domain, which: Which) -> Option<saw::Progress> {
        let woods = world.graph().look(&self.woods);
        let p = woods.pieces.get(woods.slot(which)?)?;
        let cut = p.body.remaining_cut()?;
        let angle = p.body.opening();
        Some(saw::Progress {
            work: **p.sawing.as_ref()?,
            angle,
            pinched: cut.pinched(angle),
            yielding: p.body.tipping(&cut),
        })
    }
    /// The chips that just left a working chain.
    pub fn cutting(&self, world: &Domain) -> Vec<saw::Cutting> {
        world.graph().look(&self.woods).cutting.clone()
    }
    /// Power actually applied in this tick. With the bar out (`pass == None`)
    /// the work goes into the wedge. Two requests cannot spend one tick twice.
    pub fn work(
        &self,
        world: &mut Domain,
        which: Which,
        operator: u64,
        work: &saw::Sawing,
        pass: Option<saw::Pass>,
        watts: f64,
    ) {
        if watts.is_finite() && watts > 0. {
            world
                .graph_mut()
                .edit(&self.woods)
                .orders
                .push(Order::Work {
                    which,
                    operator,
                    start: work.operator.is_none().then(|| Box::new(work.fresh())),
                    pass,
                    watts,
                });
        }
    }
    /// Tie a cable to a tree at a height. It is as long as the way is now.
    pub fn tie(&self, world: &mut Domain, tree: impl Into<Which>, height: f64, to: End) -> Slot {
        world
            .graph_mut()
            .edit(&self.woods)
            .tie(tree.into(), height, to)
    }
    /// Take a cable in at a speed in m/s with a winch that pulls so many N at
    /// most, or let it out with a negative one.
    pub fn wind(&self, world: &mut Domain, cable: Slot, speed: f64, most: f64) {
        world.graph_mut().edit(&self.woods).wind(cable, speed, most);
    }
    pub fn untie(&self, world: &mut Domain, cable: Slot) {
        world.graph_mut().edit(&self.woods).untie(cable);
    }
    /// Largest pull of a cable in the last tick and since it was tied, N, and both its
    /// ends, to draw it.
    pub fn cable(&self, world: &Domain, cable: Slot) -> Option<([f64; 2], [Location; 2])> {
        let look = world.graph().look(&self.ports.bodies);
        world.graph().look(&self.woods).cable(cable, &look)
    }
    /// The nearest tree whose bark is within `reach` of a place, standing or not.
    pub fn find(&self, world: &Domain, at: Location, reach: f64) -> Option<Found> {
        let height = |p: Location| site::soil(&world.sample(p));
        world.graph().look(&self.woods).find(at, reach, &height)
    }
    /// The trees of a tile that stand as they grew. Their heights are 0: put them
    /// on the ground. [`changes`](Self::changes) says when to ask again.
    pub fn standing(&self, world: &Domain, tile: Tile) -> Vec<Stem> {
        world.graph().look(&self.woods).standing(tile)
    }
    /// Rises whenever a tree of the tile stops or starts to stand as it grew.
    pub fn changes(&self, world: &Domain, tile: Tile) -> u64 {
        let woods = world.graph().look(&self.woods);
        woods.changes.get(&tile).copied().unwrap_or(0)
    }
    /// All tiles with [`changes`](Self::changes) and how many. Every other tile is
    /// as its [`Grove`] says.
    pub fn touched(&self, world: &Domain) -> Vec<(Tile, u64)> {
        let woods = world.graph().look(&self.woods);
        woods.changes.iter().map(|(t, n)| (*t, *n)).collect()
    }
    /// Everything that moved: to be drawn piece by piece.
    pub fn moved(&self, world: &Domain) -> Vec<Drawn> {
        let woods = world.graph().look(&self.woods);
        woods.pieces.iter().map(|(slot, p)| p.drawn(slot)).collect()
    }
    /// How many are awake and cost time.
    pub fn awake(&self, world: &Domain) -> usize {
        world.graph().look(&self.woods).awake.len()
    }
    /// Whether it has worked out what wind every tree around stands. In a wood that is new to
    /// it, it works on that in every tick for some seconds.
    pub fn knows(&self, world: &Domain) -> bool {
        world.graph().look(&self.woods).knows()
    }
    /// Number of distinct stem classes whose wind-felling strength has been solved.
    pub fn learned(&self, world: &Domain) -> usize {
        world.graph().look(&self.woods).learned()
    }
    /// Number of forest tile stands currently generated and cached in memory.
    pub fn stands(&self, world: &Domain) -> usize {
        world.graph().look(&self.woods).stands_count()
    }
    /// Impulse that the ground gave to trees since the world began, N s. The
    /// ground books the same the other way round.
    pub fn borne(&self, world: &Domain) -> [f64; 3] {
        world.graph().look(&self.woods).borne.to_array()
    }
    /// Soil and water that hang on roots, m³, as the inventory of the ground
    /// counts them: four minerals, then water.
    pub fn carried(&self, world: &Domain) -> [f64; 5] {
        let woods = world.graph().look(&self.woods);
        let clods = woods.pieces.iter().filter_map(|p| p.1.clod);
        clods.fold([0.; 5], |sum, c| {
            let [a, b, d, e] = c.soil;
            let one = [a, b, d, e, c.water];
            std::array::from_fn(|i| sum[i] + one[i])
        })
    }
}
