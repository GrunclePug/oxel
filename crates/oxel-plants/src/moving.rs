//! A tree, or a piece of one, that moves: stiff links with springs between them, solved in one
//! implicit go with all that holds, hits, floats or blows at them. The unknowns are the speed of
//! the lowest end and the spin of each link.
mod fronds;
pub(crate) mod motion;
use crate::{
    around::{Around, Flow, Form, Guest, Press},
    beam::{Chain, part},
    forest::saw::Section,
    limbs::{Limbs, RUNGS, WAYS, yielding},
    math::*,
    roots::{Roots, Stiffness, Strand},
    species::Tree,
    water,
};
use fronds::Crown;
pub use fronds::{Frond, Release};

/// A stem breaks at a joint that is as close as this, m.
const NATURAL: f64 = 0.15;
const MOST: usize = 12;
const SIZE: usize = 3 + 3 * MOST;
/// Share of the critical damping in the slowest sway, by wood and roots alone (Milne 1991).
pub(crate) const DAMPING: f64 = 0.03;
/// Green stems break at 2.4 times the strain at which they yield (Lundström 2009, 15 spruces).
const YIELDS: f64 = 1.4;
/// Time for which both parts of a broken stem need the steps of a blow, s.
const WHIPS: f64 = 0.3;
/// Wood sliding on a wet bed (Ishikawa 1989).
pub const SLIDES: f64 = 0.466;
/// Limbs hook into the ground. A guess.
const HOOKS: f64 = 0.7;
/// Damping over stiffness of the limbs that a tree lies on, s. A guess from how spruces bounce.
const TWIGS: f64 = 0.1;
/// Share of their push that they lose as they let go and take more as they bend. A guess: without
/// it a crown rocks for half a minute.
const CREAKS: f64 = 0.3;
/// Slower than this what creaks has no way to go, m/s.
const SLOW: f64 = 0.05;
/// Share of its strength that a broken stem keeps as it begins to fold. By eye, from films.
const FIBRES: f64 = 0.3;
/// Shear strength of green wood along its grain over its rupture stress (Wood Handbook 2010, 5-3).
const SHEARS: f64 = 0.13;
/// Crushing stress along the grain over rupture stress, spruce and pine (Wood Handbook 2010, 5–3).
const CRUSHES: f64 = 0.45;
/// Shear at which a stem splits along its rings over its rupture stress (Lundström 2009, table 1).
const SPLITS: f64 = 0.058 * 0.91;
/// Shear in the middle of a round stem over its mean, from the same.
const ROUND: f64 = 1.1;
/// Of the splinters of a break this share is too thin to carry anything.
const FRAYS: f64 = 0.5;
/// Leaning farther, a tree has broken the roots over the edge of its pit (Coutts 1986), rad.
const TIPS: f64 = 1.13;
/// Time in which limbs spring back that nothing holds any more, s.
const SPRINGS: f64 = 0.15;
/// One of eight sides of a root plate: stiffness, N/m, and the load that crumbles its soil, N.
const CLOD: [f64; 2] = [2e5, 1.5e4];
const SOIL: f64 = crate::roots::SOIL_PA_M;
/// Share of crown drag left on bare branches once leaves or needles are stripped.
const BARE_DRAG: f64 = 0.5;
/// Shorter limbs hold nothing, m.
const STUB: f64 = 0.05;
/// What lies as close to the height of a saw cut is at the cut, m.
pub(crate) const AT_CUT: f64 = 1e-5;

#[derive(Clone, Debug, Default)]
pub struct Link {
    /// Height on the tree at which it begins, and its length, m.
    pub from: f64,
    pub long: f64,
    pub mass: f64,
    /// Mass of its limbs and leaves alone.
    pub crown: f64,
    /// Its centre above its lower end, and the inertia about that, across and along the stem.
    centre: f64,
    inertia: [f64; 2],
    /// Spring in the joint below it, N m/rad, and the moment at which its wood yields.
    spring: f64,
    yields: f64,
    /// Turn that stays, in the axes of the link below, and the most of it so far.
    set: DVec3,
    bent: f64,
    /// The part of that which strains no fibre, as the stem split or broke somewhere else.
    spared: DVec3,
    pub turn: DQuat,
    pub spin: DVec3,
    pub limbs: Limbs,
    /// How far the tips of the limbs of each side are pushed aside, m.
    pub press: [DVec3; WAYS],
    /// Share of leaves and needle clusters left on this link, 0 to 1.
    pub leaves: f64,
    /// The joint below it has broken, and fibres still hold.
    pub tear: Option<Tear>,
    /// Contacts of the stem at its lower end and its middle, and of its limbs.
    touch: [Touch; 2],
    brush: Touch,
    /// How far the limbs of each side are pulled along the ground where they hook into it, m.
    hooks: [DVec3; WAYS],
    /// Impulse of the water on it since the last `begin`, N s.
    pub wet: DVec3,
}
/// A joint of a stem that has broken and folds until its last fibres part.
#[derive(serde::Serialize, serde::Deserialize, Clone, Copy, Debug)]
pub struct Tear {
    /// How far it is open now and was at most, and where it parts, rad.
    pub open: f64,
    pub most: f64,
    pub parts: f64,
    /// The axis about which it folds.
    pub way: DVec3,
    /// Work that was stored in the bent stem as it broke, J.
    pub energy: f64,
}
impl Tear {
    fn new(parts: f64, way: DVec3, energy: f64) -> Self {
        Self {
            open: 0.,
            most: 0.,
            parts,
            way,
            energy,
        }
    }
    /// Share of its strength that is left.
    fn holds(&self) -> f64 {
        FIBRES * (1. - self.most / self.parts).clamp(0., 1.)
    }
}
#[derive(Clone, Copy, Debug)]
enum Contact {
    Plate,
    Limbs([usize; 2]),
    Frond(usize),
}
/// Limbs of one height and side, or a side of the plate, that something presses for a step.
#[derive(Clone, Copy, Debug)]
struct Comb {
    link: usize,
    contact: Contact,
    /// From the lower end of the link.
    arm: DVec3,
    /// Out of the shape, how far they are in there, m, and how far they stand from that way.
    out: DVec3,
    deep: f64,
    across: f64,
    /// Distance from the stem axis where the load acts on the branch, m. 0 is its tip.
    lever: f64,
    /// Speed of the shape there, and whose it is.
    speed: DVec3,
    guest: usize,
}
/// What a contact with the ground remembers and what it gave.
#[derive(Clone, Copy, Debug, Default)]
pub struct Touch {
    /// Pressed in for good beyond what the ground shows, m.
    sunk: f64,
    /// Stretch of the grip, m.
    grip: DVec3,
    /// Impulse of the ground on the tree since the last `begin`, N s, and where.
    pub gave: DVec3,
    pub at: DVec3,
    /// Time in which it gave that, s.
    pub long: f64,
    /// Speed over the ground, m/s, and the length and width of the footprint.
    pub speed: DVec3,
    pub size: [f64; 2],
    /// Where that length points. 0 for a round one.
    pub along: DVec3,
}
/// Soil and roots at the foot.
#[derive(serde::Serialize, serde::Deserialize, Clone, Debug)]
pub struct Plate {
    /// None once it has left its pit.
    pub roots: Option<Roots>,
    /// Where the foot grew.
    pub home: DVec3,
    pub radius: f64,
    pub depth: f64,
    /// Soil with its water, and wood, kg.
    pub soil: f64,
    pub wood: f64,
    /// Its roots as they were when it left the pit.
    grew: Vec<Strand>,
    #[serde(skip)]
    rim: [Touch; RIM],
}
const RIM: usize = 9;
/// Rounding of its edge, m.
const EDGE: f64 = 0.02;
/// Shares of a plate in its pit that go along with the foot, and of its inertia. Its rim lags by
/// 0.3 of its volume (Lundström 2009), and the side to which it leans folds (Lundström 2007).
const FOLLOWS: [f64; 2] = [0.7 * 0.85, 0.55 * 0.67];
/// A tipped plate stays within a quarter of its radius. Farther than this it has left its pit.
const LEAVES: f64 = 0.4;

#[derive(Clone, Debug)]
pub struct Moving {
    pub tree: Tree,
    pub links: Vec<Link>,
    /// The lowest end, in metres from the origin of whoever holds it.
    pub at: DVec3,
    pub speed: DVec3,
    pub plate: Option<Plate>,
    /// How strongly the place pulls down, m/s².
    gravity: f64,
    /// Damping over stiffness of the wood, and the time of a slow sway, s.
    lag: f64,
    calming: bool,
    slow: f64,
    /// From the axis to where a sawn butt stands on its stump.
    pub stands: DVec3,
    /// Wood that still connects the two sides of a saw cut.
    pub(crate) sawn: Option<Section>,
    /// Strength of this one's wood over that of its species.
    pub tough: f64,
    /// Added up since the last `begin`.
    pub books: Books,
    /// Time for which it still whips about, s.
    whips: f64,
    top: Touch,
    bumps: Vec<Bump>,
    combs: Vec<Comb>,
    fronds: Option<Box<Crown>>,
    /// What others gave to each link since the last step, N s, and its moment about the middle.
    given: [[DVec3; 2]; MOST],
    /// How far the splinters of a break go into its lower and its upper end, m.
    pub splits: [f64; 2],
}
/// A part of a guest that touches the stem, and the deepest dent there.
#[derive(Clone, Copy, Debug)]
struct Bump {
    guest: u64,
    shape: usize,
    /// How far either of them gave way at most and how deep it is now, m.
    most: f64,
    deep: f64,
    /// How deep it is without the lag, and its stiffness, N/m.
    pressed: f64,
    hard: f64,
    /// The way out of that dent, in the axes of the shape.
    came: DVec3,
    /// The stem broke since, so its parts are less deep in there but as far out of the dent.
    parted: bool,
}
/// Impulses by who gave them, N s, and of the roots the moment about the home of the foot.
#[derive(Clone, Copy, Debug, Default)]
pub struct Books {
    pub roots: DVec3,
    pub roots_moment: DVec3,
    pub ground: DVec3,
    pub weight: DVec3,
    pub wind: DVec3,
    pub water: DVec3,
    pub guests: DVec3,
    pub cable: DVec3,
}

impl Books {
    /// All that came in from outside.
    pub fn sum(&self) -> DVec3 {
        self.roots + self.ground + self.weight + self.wind + self.water + self.guests + self.cable
    }
}

/// Damping over stiffness of a cable, s. A rope loses a few percent of its work.
const CABLE_LAG: f64 = 0.01;

/// A cable from a point of the stem to a fixed place or to a guest.
#[derive(Clone, Copy, Debug)]
pub struct Cable {
    /// Height on the tree.
    pub on: f64,
    /// The other end: metres from the origin, or in the axes of a guest.
    pub to: DVec3,
    pub guest: Option<usize>,
    pub long: f64,
    /// N per metre of stretch.
    pub stiff: f64,
    /// Speed at which a winch takes it in, m/s, and the largest pull.
    pub winds: f64,
    pub most: f64,
    /// Pull after the last step, N.
    pub pull: f64,
}

/// What lies around a tree, and the guests and the cables that it meets in a step.
pub(crate) struct Met<'a>(pub &'a Around, pub &'a mut [Guest], pub &'a mut [Cable]);

impl Link {
    fn new(tree: &Tree, from: f64, long: f64, spring: f64) -> Self {
        let (mass, crown, centre, inertia) = part(tree, from, from + long, 24);
        Self {
            from,
            long,
            mass,
            crown,
            centre,
            inertia,
            spring,
            yields: tree.breaks_at(from),
            limbs: Limbs::new(tree, from, long),
            leaves: 1.,
            ..Self::default()
        }
    }
    pub fn axis(&self) -> DVec3 {
        self.turn * DVec3::Y
    }
    /// How far the joint below it has come towards parting, 0 to 1.
    fn damage(&self) -> f64 {
        self.tear.map_or(0., |t| (t.most / t.parts).min(1.))
    }
    /// Take the plate in.
    fn joined(&mut self, mass: f64, centre: f64, inertia: [f64; 2]) {
        let all = self.mass + mass;
        let mid = (self.mass * self.centre + mass * centre) / all;
        let far = self.mass * (self.centre - mid).powi(2) + mass * (centre - mid).powi(2);
        let [across, along] = self.inertia;
        self.inertia = [across + inertia[0] + far, along + inertia[1]];
        (self.mass, self.centre) = (all, mid);
    }
}
impl Plate {
    /// Roots without soil that grew nowhere here, on a trunk that lies about.
    pub fn bare(radius: f64, depth: f64, wood: f64) -> Self {
        Self {
            roots: None,
            home: DVec3::ZERO,
            radius,
            depth,
            soil: 0.,
            wood,
            grew: vec![],
            rim: Default::default(),
        }
    }
    /// Mass, centre above the foot and inertia of a paraboloid, as far as it goes along.
    fn body(&self) -> (f64, f64, [f64; 2]) {
        let (m, r, h) = (self.soil + self.wood, self.radius, self.depth);
        let along = m * r * r / 3.;
        let across = 0.5 * along + m * h * h / 18.;
        let [goes, turns] = self.roots.as_ref().map_or([1.; 2], |_| FOLLOWS);
        (goes * m, -h / 3., [across, along].map(|i| turns * i))
    }
    /// The rest of it, kg, which weighs on the foot and does not go along.
    fn lags(&self) -> f64 {
        self.soil + self.wood - self.body().0
    }
}

/// The equations of one Newton step.
struct System {
    n: usize,
    a: [[f64; SIZE]; SIZE],
    b: [f64; SIZE],
    /// All forces on each link, until they go down the stem in one go.
    on: [Load; MOST],
}
/// Forces on a link, their moment about its lower end, and how both fall with speed and spin.
#[derive(Clone, Copy)]
struct Load {
    f: DVec3,
    moment: DVec3,
    moves: DMat3,
    across: DMat3,
    turns: DMat3,
}
impl Load {
    /// Not derived: the default matrix is the identity.
    const NONE: Self = Self {
        f: DVec3::ZERO,
        moment: DVec3::ZERO,
        moves: DMat3::ZERO,
        across: DMat3::ZERO,
        turns: DMat3::ZERO,
    };
}
impl System {
    fn new(links: usize) -> Self {
        Self {
            n: 3 + 3 * links,
            a: [[0.; SIZE]; SIZE],
            b: [0.; SIZE],
            on: [Load::NONE; MOST],
        }
    }
    /// Only the lower half is kept.
    fn add(&mut self, row: usize, col: usize, m: &DMat3) {
        for (c, column) in [m.x_axis, m.y_axis, m.z_axis].into_iter().enumerate() {
            for (r, v) in column.to_array().into_iter().enumerate() {
                self.a[row + r][col + c] += v;
            }
        }
    }
    fn push(&mut self, row: usize, v: DVec3) {
        for (r, v) in v.to_array().into_iter().enumerate() {
            self.b[row + r] += v;
        }
    }
    /// A joint resists the difference of the two spins.
    fn couple(&mut self, i: usize, falls: DMat3) {
        let (a, b) = (3 * i, 3 + 3 * i);
        self.add(a, a, &falls);
        self.add(b, b, &falls);
        self.add(b, a, &-falls);
    }
    /// Note a force on its link.
    fn put(&mut self, dt: f64, x: &Force) {
        let load = &mut self.on[x.link];
        let falls = dt * x.falls;
        let arm = crossing(x.arm);
        let across = arm * falls;
        load.f += dt * x.f;
        load.moment += dt * x.arm.cross(x.f);
        load.moves += falls;
        load.across += across;
        // The speed at the point falls by arm × spin, so columns are too.
        load.turns -= across * arm;
    }
    /// Cholesky. False where the matrix is not positive.
    fn factor(&mut self) -> bool {
        let (n, a) = (self.n, &mut self.a);
        for i in 0..n {
            let (upper, lower) = a.split_at_mut(i);
            let row = &mut lower[0];
            for (j, other) in upper.iter().enumerate() {
                let s: f64 = row[..j].iter().zip(&other[..j]).map(|(x, y)| x * y).sum();
                row[j] = (row[j] - s) / other[j];
            }
            let rest = row[i] - row[..i].iter().map(|x| x * x).sum::<f64>();
            if rest <= 0. || !rest.is_finite() {
                return false;
            }
            row[i] = rest.sqrt();
        }
        true
    }
    fn solve(&mut self) -> bool {
        let sound = self.factor();
        if sound {
            Self::answer(&self.a, &mut self.b[..self.n]);
        }
        sound
    }
    fn answer(a: &[[f64; SIZE]; SIZE], b: &mut [f64]) {
        let n = b.len();
        for i in 0..n {
            let s: f64 = (0..i).map(|j| a[i][j] * b[j]).sum();
            b[i] = (b[i] - s) / a[i][i];
        }
        for i in (0..n).rev() {
            let s: f64 = (i + 1..n).map(|j| a[j][i] * b[j]).sum();
            b[i] = (b[i] - s) / a[i][i];
        }
    }
}

/// Each wheel sees the inertia of the whole chain and what its joints and
/// supports bear. Factor the response once for all the pushes in a tick.
pub(crate) struct Response {
    system: Box<System>,
    arms: Vec<DVec3>,
}

impl Moving {
    pub(crate) fn response(&self, dt: f64, met: &Met) -> Option<Response> {
        let (u, n) = (self.unknowns(), self.links.len());
        let p = Pose { dt, ..self.now() };
        let mut system = Box::new(System::new(n));
        self.masses(&p, &u, &u, &mut system);
        // The wheel adds a turn without changing the permanent bend. It must pay for the elastic
        // energy of that turn, up to dt times the change in spin. Only the next stem solve can
        // let the joint yield and keep the part of the bend that stays.
        for (i, l) in self.links.iter().enumerate().skip(1) {
            system.couple(i, dt * dt.max(self.lag) * l.spring * DMat3::IDENTITY);
        }
        self.outside(&p, met, &mut system);
        let arms = p.reach[..n].to_vec();
        system.factor().then_some(Response { system, arms })
    }
}
impl Response {
    /// The way from the foot to a place on a link, joint by joint.
    fn way(&self, i: usize, arm: DVec3) -> impl Iterator<Item = DVec3> {
        self.arms[..i].iter().copied().chain([arm])
    }
    /// What a push on a link gives: the speed of the foot, and then the spins.
    pub(crate) fn take(&self, i: usize, arm: DVec3, push: DVec3) -> impl Iterator<Item = DVec3> {
        let (mut all, n) = ([0.; SIZE], self.system.n);
        push.write_to_slice(&mut all);
        // It also acts at the top of every link below.
        for (k, r) in self.way(i, arm).enumerate() {
            r.cross(push).write_to_slice(&mut all[3 + 3 * k..]);
        }
        System::answer(&self.system.a, &mut all[..n]);
        (0..n)
            .step_by(3)
            .map(move |row| DVec3::from_slice(&all[row..]))
    }
    pub(crate) fn mobility(&self, i: usize, arm: DVec3) -> DMat3 {
        let speed = |force| {
            let mut du = self.take(i, arm, force);
            let foot = du.next().expect("the speed of the foot");
            let turns = self.way(i, arm).zip(du);
            turns.fold(foot, |v, (r, w)| v + w.cross(r))
        };
        DMat3::from_cols(speed(DVec3::X), speed(DVec3::Y), speed(DVec3::Z))
    }
}

/// Where the links are at the end of a step of so many seconds.
struct Pose {
    dt: f64,
    turn: [DQuat; MOST],
    /// Lower end of each link and its upper end from there.
    foot: [DVec3; MOST + 1],
    reach: [DVec3; MOST],
    /// Speed of the lower ends.
    speed: [DVec3; MOST + 1],
    spin: [DVec3; MOST],
}
impl Pose {
    fn point(&self, link: usize, arm: DVec3) -> (DVec3, DVec3) {
        (
            self.foot[link] + arm,
            self.speed[link] + self.spin[link].cross(arm),
        )
    }
}
/// A force on a point of a link, and how it falls with the speed there.
struct Force {
    link: usize,
    arm: DVec3,
    f: DVec3,
    falls: DMat3,
}
impl Force {
    fn new(link: usize, arm: DVec3, f: DVec3, falls: DMat3) -> Self {
        Self {
            link,
            arm,
            f,
            falls,
        }
    }
}
/// A part of it that lies on the ground as a log does, and the footprint that it would have, m.
struct Round<'a> {
    from: From,
    touch: &'a Touch,
    link: usize,
    arm: DVec3,
    radius: f64,
    size: [f64; 2],
}

impl Moving {
    /// A whole tree at rest, held by its roots.
    pub fn whole(tree: &Tree, at: DVec3, roots: Roots) -> Self {
        Self::of(Chain::few(tree, 1e15), tree, at, roots)
    }
    /// The same for a tree that something is about to hit at a height.
    pub fn struck(tree: &Tree, at: DVec3, roots: Roots, height: f64) -> Self {
        Self::of(Chain::struck(tree, 1e15, height), tree, at, roots)
    }
    /// The same with other links, to compare.
    pub fn of(chain: Chain, tree: &Tree, at: DVec3, roots: Roots) -> Self {
        let mut moving = Self::loose(chain, tree, at, DQuat::IDENTITY, roots.gravity);
        moving.root(Plate {
            home: at,
            radius: roots.radius,
            depth: roots.depth,
            soil: roots.mass - roots.wood,
            wood: roots.wood,
            roots: Some(roots),
            grew: vec![],
            rim: Default::default(),
        });
        moving
    }
    /// A trunk that nothing holds, its thick end at a place, turned there from the vertical.
    pub fn trunk(tree: &Tree, at: DVec3, turn: DQuat) -> Self {
        Self::loose(Chain::few(tree, 1e15), tree, at, turn, STANDARD_GRAVITY)
    }
    /// Put roots and their soil on the thick end.
    pub fn root(&mut self, plate: Plate) {
        let (m, c, i) = plate.body();
        self.links[0].joined(m, c, i);
        self.plate = Some(plate);
    }
    fn loose(chain: Chain, tree: &Tree, at: DVec3, turn: DQuat, gravity: f64) -> Self {
        let slow = chain.period(gravity).min(10.);
        let links = chain.joints.windows(2).zip(chain.spring);
        let links = links.map(|(w, spring)| Link {
            turn,
            ..Link::new(tree, w[0], w[1] - w[0], spring)
        });
        Self {
            tree: *tree,
            links: links.collect(),
            at,
            speed: DVec3::ZERO,
            plate: None,
            gravity,
            lag: DAMPING * slow / PI,
            calming: false,
            slow,
            stands: DVec3::ZERO,
            sawn: None,
            tough: 1.,
            books: Books::default(),
            whips: 0.,
            top: Touch::default(),
            bumps: vec![],
            combs: vec![],
            fronds: None,
            given: [[DVec3::ZERO; 2]; MOST],
            splits: [0.; 2],
        }
    }
    /// Heights on the tree between which this piece lies.
    pub fn span(&self) -> [f64; 2] {
        let last = self.links.last().expect("a piece has links");
        [self.links[0].from, last.from + last.long]
    }
    /// All that weighs, kg.
    pub fn mass(&self) -> f64 {
        self.goes_along() + self.plate.as_ref().map_or(0., Plate::lags)
    }
    /// All that has to be set in motion with it, kg.
    fn goes_along(&self) -> f64 {
        self.links.iter().map(|l| l.mass).sum()
    }
    /// Weight of the part of the plate that lags, N, and where it hangs, from the foot.
    fn lags(&self, turn: DQuat) -> [DVec3; 2] {
        self.plate.as_ref().map_or([DVec3::ZERO; 2], |plate| {
            let arm = turn * dvec3(0., plate.body().1, 0.);
            [-plate.lags() * self.gravity * DVec3::Y, arm]
        })
    }
    fn pose(&self, u: &[f64; SIZE], dt: f64) -> Pose {
        let mut p = Pose {
            dt,
            turn: [DQuat::IDENTITY; MOST],
            foot: [DVec3::ZERO; MOST + 1],
            reach: [DVec3::ZERO; MOST],
            speed: [DVec3::ZERO; MOST + 1],
            spin: [DVec3::ZERO; MOST],
        };
        p.speed[0] = DVec3::from_slice(u);
        p.foot[0] = self.at + dt * p.speed[0];
        for (i, l) in self.links.iter().enumerate() {
            let w = DVec3::from_slice(&u[3 + 3 * i..]);
            p.spin[i] = w;
            p.turn[i] = (DQuat::from_scaled_axis(dt * w) * l.turn).normalize();
            p.reach[i] = p.turn[i] * dvec3(0., l.long, 0.);
            p.foot[i + 1] = p.foot[i] + p.reach[i];
            p.speed[i + 1] = p.speed[i] + w.cross(p.reach[i]);
        }
        p
    }
    fn unknowns(&self) -> [f64; SIZE] {
        let mut u = [0.; SIZE];
        self.speed.write_to_slice(&mut u);
        for (i, l) in self.links.iter().enumerate() {
            l.spin.write_to_slice(&mut u[3 + 3 * i..]);
        }
        u
    }
    /// Lower ends of the links and the top, from the origin.
    pub fn joints(&self) -> Vec<DVec3> {
        let mut at = self.at;
        let mut out = vec![at];
        for l in &self.links {
            at += l.long * l.axis();
            out.push(at);
        }
        out
    }
    /// How each link turned since it stood upright.
    pub fn turns(&self) -> Vec<DQuat> {
        self.links.iter().map(|l| l.turn).collect()
    }
    /// The link at a height on the tree, and how far up on it.
    fn link_at(&self, z: f64) -> (usize, f64) {
        let below = self.links.iter().rposition(|l| l.from <= z);
        let (i, l) = below.map_or((0, &self.links[0]), |i| (i, &self.links[i]));
        (i, (z - l.from).clamp(0., l.long))
    }
    /// How it moves now.
    fn now(&self) -> Pose {
        self.pose(&self.unknowns(), 0.)
    }
    /// Place and speed of a point of the stem.
    pub fn point(&self, z: f64) -> [DVec3; 2] {
        let (i, up) = self.link_at(z);
        self.now().point(i, up * self.links[i].axis()).into()
    }
    /// Momentum, and that of turning about a point.
    pub fn momentum(&self, about: DVec3) -> [DVec3; 2] {
        let (p, mut sum) = (self.now(), [DVec3::ZERO; 2]);
        for (i, l) in self.links.iter().enumerate() {
            let (at, v) = p.point(i, l.centre * l.axis());
            sum[0] += l.mass * v;
            sum[1] = sum[1] + (at - about).cross(l.mass * v) + self.inertia(i, l.turn) * l.spin;
        }
        sum
    }
    /// Energy of motion, of height and of the bent stem, J.
    pub fn energy(&self) -> [f64; 3] {
        let p = self.now();
        let [weight, arm] = self.lags(self.links[0].turn);
        let mut e = [0., -weight.y * (self.at + arm).y, 0.];
        for (i, l) in self.links.iter().enumerate() {
            let (at, _) = p.point(i, l.centre * l.axis());
            e[0] += self.goes(&p, i);
            e[1] += l.mass * self.gravity * at.y;
            if i > 0 {
                let turn = self.bend(i) - self.links[i - 1].turn * l.set;
                e[2] += 0.5 * l.spring * turn.length_squared();
            }
        }
        e
    }
    pub fn scale_limbs(&mut self, factor: f64) {
        for link in &mut self.links {
            link.limbs.scale_strength(factor);
        }
    }
    /// Energy of motion of the plate and the stub on it, J.
    pub fn foot_goes(&self) -> f64 {
        self.goes(&self.now(), 0)
    }
    /// The same of a link.
    fn goes(&self, p: &Pose, i: usize) -> f64 {
        let l = &self.links[i];
        let (_, v) = p.point(i, l.centre * l.axis());
        0.5 * l.mass * v.length_squared() + 0.5 * l.spin.dot(self.inertia(i, l.turn) * l.spin)
    }
    fn inertia(&self, i: usize, turn: DQuat) -> DMat3 {
        let [across, along] = self.links[i].inertia;
        let y = turn * DVec3::Y;
        across * DMat3::IDENTITY + (along - across) * outer(y)
    }
    /// How far the joint below a link is bent.
    fn bend(&self, i: usize) -> DVec3 {
        between(self.links[i - 1].turn, self.links[i].turn)
    }
    /// Lean of the lowest link from the vertical, rad.
    pub fn lean(&self) -> f64 {
        self.links[0].axis().y.clamp(-1., 1.).acos()
    }

    /// The joint that has yielded most: its height and the share of what breaks it.
    pub fn strain(&self) -> [f64; 2] {
        let used = |l: &Link| l.bent * l.spring / (YIELDS * self.tough * l.yields).max(1e-9);
        let whole = self.links[1..].iter().filter(|l| l.tear.is_none());
        whole
            .map(|l| [l.from, used(l)])
            .fold([0.; 2], |a, b| if b[1] > a[1] { b } else { a })
    }
    /// Part it at a height where it reaches that. This stays the lower part.
    pub fn part(&mut self, z: f64) -> Option<Self> {
        let i = if self.sawn.is_some_and(|c| (c.height - z).abs() < AT_CUT) {
            let at = |l: &Link| (l.from - z).abs() < AT_CUT;
            self.links.iter().position(at)?
        } else {
            self.insert_joint(z, NATURAL)?
        };
        self.free(i)
    }
    /// The same at just that height.
    pub(crate) fn sever(&mut self, z: f64) -> Option<Self> {
        let i = self.insert_joint(z, AT_CUT)?;
        self.free(i)
    }
    /// Put a joint just where the saw is.
    pub(crate) fn saw(&mut self, section: Section) -> bool {
        let fits = self.sawn.is_some() || self.insert_joint(section.height, AT_CUT).is_some();
        if fits {
            self.sawn = Some(section);
        }
        fits
    }
    /// What a saw has left of the joint below a link.
    pub(crate) fn sawn_at(&self, i: usize) -> Option<&Section> {
        let at = |c: &&Section| (c.height - self.links[i].from).abs() < AT_CUT;
        self.sawn.as_ref().filter(at)
    }
    /// The joint at the saw cut.
    fn cut(&self) -> Option<(usize, &Section)> {
        (0..self.links.len()).find_map(|i| Some((i, self.sawn_at(i)?)))
    }
    pub(crate) fn remaining_cut(&self) -> Option<Section> {
        let (i, cut) = self.cut()?;
        Some(cut.remaining(self.links[i].damage()))
    }
    /// Whether the crown's own weight will keep turning the hinge without gust or tool.
    pub(crate) fn tipping(&self, cut: &Section) -> bool {
        let Some((i, _)) = self.cut().filter(|(i, _)| *i > 0) else {
            return false;
        };
        let (bend, spin) = (self.bend(i), self.links[i].spin - self.links[i - 1].spin);
        if self.links[i].tear.is_none()
            || spin.dot(cut.axis) <= 0.
            || !cut.off_wedge(bend.dot(cut.axis))
        {
            return false;
        }
        let damage = self.links[i].damage();
        let (mut moment, _) = cut.answer(bend, DVec3::ZERO, 0., damage, self.gravity);
        let mut at = DVec3::ZERO;
        for link in &self.links[i..] {
            let axis = link.axis();
            moment += (at + link.centre * axis).cross(-self.gravity * link.mass * DVec3::Y);
            at += link.long * axis;
        }
        moment.dot(cut.axis) > 0.
    }
    pub(crate) fn opening(&self) -> f64 {
        self.cut().map_or(0., |(i, cut)| self.bend(i).dot(cut.axis))
    }
    /// The link that begins as close as `least` to a height, with a new joint if there is none.
    fn insert_joint(&mut self, z: f64, least: f64) -> Option<usize> {
        let [low, high] = self.span();
        if z < low + least || z > high - least {
            return None;
        }
        let (i, up) = self.link_at(z);
        let l = &self.links[i];
        if up < least && i > 0 {
            return Some(i);
        }
        if l.long - up < least && i + 1 < self.links.len() {
            return Some(i + 1);
        }
        if self.links.len() >= MOST {
            return None;
        }
        // The lowest one stands on the spring of the ground.
        let above = self.links.get(i + 1).filter(|_| i == 0);
        let spring = above.map_or(l.spring, |l| l.spring);
        let widest = l.limbs.widest.max(1e-9);
        let part = |from, long, spring| {
            let mut part = Link {
                turn: l.turn,
                spin: l.spin,
                press: l.press,
                leaves: l.leaves,
                ..Link::new(&self.tree, from, long, spring)
            };
            part.limbs.shorten(|way| l.limbs.reach[way] / widest);
            part
        };
        let mut lower = Link {
            yields: l.yields,
            set: l.set,
            bent: l.bent,
            spared: l.spared,
            tear: l.tear,
            ..part(l.from, up, l.spring)
        };
        let upper = part(z, l.long - up, spring);
        if let Some(plate) = self.plate.as_ref().filter(|_| i == 0) {
            let (m, c, inertia) = plate.body();
            lower.joined(m, c, inertia);
        }
        self.links.splice(i..=i, [lower, upper]);
        Some(i + 1)
    }
    /// Let everything from a link on go on by itself.
    fn free(&mut self, i: usize) -> Option<Self> {
        if i == 0 || i >= self.links.len() {
            return None;
        }
        self.bumps.iter_mut().for_each(|b| b.parted = true);
        self.combs.clear();
        let joint = self.now();
        let mut top = Self {
            links: self.links.split_off(i),
            at: joint.foot[i],
            speed: joint.speed[i],
            plate: None,
            books: Books::default(),
            stands: DVec3::ZERO,
            given: [[DVec3::ZERO; 2]; MOST],
            splits: [0., self.splits[1]],
            ..self.clone()
        };
        top.links[0].tear = None;
        let high = top.links[0].from;
        self.sawn = self.sawn.filter(|c| c.height < high - AT_CUT);
        top.sawn = top.sawn.filter(|c| c.height > high + AT_CUT);
        self.top = Touch::default();
        self.splits[1] = 0.;
        // Each sways faster than the whole.
        self.pace();
        top.pace();
        Some(top)
    }
    /// Find the time of its slowest sway, held at its lower end.
    fn pace(&mut self) {
        let mut joints = vec![self.links[0].from];
        joints.extend(self.links.iter().map(|l| l.from + l.long));
        let mut springs = vec![1e15];
        springs.extend(self.links[1..].iter().map(|l| l.spring));
        let chain = Chain::with(&self.tree, joints, springs);
        self.slow = chain.period(self.gravity).clamp(0.02, 10.);
        self.calm(1.);
    }
    pub fn gravity(&self) -> f64 {
        self.gravity
    }
    /// Something else pulls at it from now on, m/s². A step does this by itself.
    pub fn feel(&mut self, gravity: f64) {
        let calm = self.lag * PI / (DAMPING * self.slow);
        self.gravity = gravity;
        self.pace();
        self.calm(calm);
        if let Some(roots) = self.plate.as_mut().and_then(|p| p.roots.as_mut()) {
            roots.feel(gravity);
        }
    }
    /// The joint whose last fibres have parted.
    fn parted(&self) -> Option<usize> {
        let over = |l: &Link| l.tear.is_some_and(|t| t.most >= t.parts);
        self.links.iter().position(over)
    }
    /// Work that was stored in the stem as the break opened that is about to part, J.
    pub fn torn(&self) -> Option<f64> {
        self.links[self.parted()?].tear.map(|t| t.energy)
    }
    /// Whether the wood gives way somewhere, so that [`snap`](Self::snap) has work to do.
    pub fn gives(&self) -> bool {
        self.strain()[1] >= 1. || self.parted().is_some()
    }
    /// Break it where the wood gave way: first a joint that folds, and once its fibres part this
    /// returns the upper part. `place`, from 0 to 1, says where in the stretch of that joint.
    pub fn snap(&mut self, place: f64) -> Option<Self> {
        if let Some(i) = self.parted() {
            let long = match self.sawn_at(i) {
                Some(cut) if !cut.split => 0.,
                _ => self.tree.splits(self.tree.diameter(self.links[i].from)),
            };
            let mut top = self.free(i)?;
            (self.splits[1], top.splits[0]) = (long, long);
            return Some(top);
        }
        let [z, used] = self.strain();
        if used < 1. {
            return None;
        }
        let i = self.link_at(z + 1e-6).0;
        // The rest of the stem is spared from now on.
        let l = &mut self.links[i];
        (l.bent, l.spared) = (0., l.set);
        self.whips = WHIPS;
        let [low, high] = [i - 1, i].map(|i| self.links[i].from + 0.5 * self.links[i].long);
        let energy = self.energy()[2];
        let at = (self.links.len() < MOST).then_some(low + place * (high - low));
        let joint = at.and_then(|z| self.insert_joint(z, NATURAL));
        let i = joint.unwrap_or(i);
        let way = self.bend(i).normalize_or_zero();
        self.links[i].tear = Some(Tear::new(self.tree.folds(), way, energy));
        None
    }
    /// The strands of its roots, also once they hold no more.
    pub fn strands(&self) -> &[Strand] {
        let Some(plate) = &self.plate else { return &[] };
        plate.roots.as_ref().map_or(&plate.grew, |r| &r.strands)
    }
    /// Something was pressed into its stem in the last step.
    pub fn is_touched(&self) -> bool {
        !self.bumps.is_empty()
    }
    /// Something other than another tree was pressed into its stem in the last step.
    pub fn is_held(&self) -> bool {
        self.bumps.iter().any(|b| b.guest & Guest::TREE == 0)
    }
    /// Bodywork can still dent a stem that comes free, and then the blow ends on the same spring.
    pub(crate) fn struck_by_vehicle(&self) -> bool {
        self.bumps.iter().any(|b| b.guest & Guest::WHEELS != 0)
    }
    /// The guests by their place that its stem or its limbs touch.
    pub fn touched<'a>(&'a self, guests: &'a [Guest]) -> impl Iterator<Item = usize> + 'a {
        let own = |g: &Guest| self.bumps.iter().any(|b| b.guest == g.name);
        let combed = |i: usize| self.combs.iter().any(|c| c.guest == i && c.deep > 0.);
        (0..guests.len()).filter(move |&i| own(&guests[i]) || combed(i))
    }
    /// Another tree gives an impulse, with its moment about the middle of the link at a height.
    pub fn give(&mut self, height: f64, [push, moment]: [DVec3; 2]) {
        let (link, _) = self.link_at(height);
        let own = &mut self.given[link];
        *own = [own[0] + push, own[1] + moment];
    }
    /// The soil on its roots weighs something else now.
    pub fn weigh(&mut self, soil: f64) {
        let Some(plate) = &mut self.plate else { return };
        plate.soil = soil;
        let (m, c, inertia) = plate.body();
        let l = &self.links[0];
        let bare = Link::new(&self.tree, l.from, l.long, l.spring);
        let l = &mut self.links[0];
        (l.mass, l.centre, l.inertia) = (bare.mass, bare.centre, bare.inertia);
        l.joined(m, c, inertia);
    }
    /// Count metres from another origin, which lies at `by`.
    pub fn shift(&mut self, by: DVec3) {
        self.at -= by;
        if let Some(crown) = &mut self.fronds {
            crown.shift(by);
        }
        if let Some(plate) = &mut self.plate {
            plate.home -= by;
        }
        for l in &mut self.links {
            l.touch.iter_mut().for_each(|t| t.at -= by);
            l.brush.at -= by;
        }
        self.top.at -= by;
    }
    /// Whether its roots still hold it.
    pub fn is_rooted(&self) -> bool {
        self.held().is_some()
    }
    /// Whether it stands as it grew, whatever shook it.
    pub fn is_sound(&self) -> bool {
        let whole = |l: &Link| l.tear.is_none() && l.limbs.left() > 0.999;
        let fronds = self.fronds.as_ref();
        self.held().is_some_and(|(r, _)| r.loosened() < 2e-3)
            && self.strain()[1] == 0.
            && self.lean() < 1.5e-3
            && self.links.iter().all(whole)
            && fronds.is_none_or(|c| !c.damaged() && !c.moving())
    }
    /// Other soil around its roots than before. They keep what they went through.
    pub fn regrow(&mut self, now: Roots) {
        if let Some(roots) = self.plate.as_mut().and_then(|p| p.roots.as_mut()) {
            roots.replace(now);
        }
    }
    /// How far the plate is from its pit over its radius. 1 or more once it has left.
    pub fn strayed(&self) -> f64 {
        let Some((roots, plate)) = self.held() else {
            return 1.;
        };
        let turn = DMat3::from_quat(self.links[0].turn);
        roots.strayed(self.at - plate.home, &turn) / plate.radius
    }
    /// Give it more damping, or its own again with 1.
    pub fn calm(&mut self, times: f64) {
        self.lag = times * DAMPING * self.slow / PI;
        self.calming = times > 1.;
    }
    /// Push the whole of it, N s.
    pub fn push(&mut self, impulse: DVec3) {
        self.speed += impulse / self.goes_along();
    }
    /// The ground that its plate has raised by more than `by`: the way to its side, and how far
    /// from the home it begins against that way, m.
    pub fn raised(&self, by: f64) -> Option<(DVec3, f64)> {
        let plate = self.plate.as_ref()?;
        let turn = self.links[0].turn;
        // How much a point of the plate rises with each metre along X and Z.
        let rises = dvec3((turn * DVec3::X).y, 0., (turn * DVec3::Z).y);
        let steep = rises.length();
        (steep > 1e-3).then(|| {
            let up = self.at.y - plate.home.y;
            (rises / steep, (by - up) / steep)
        })
    }
    /// How far the edge of its plate rose above where it grew, m.
    pub fn plate_lift(&self) -> f64 {
        let Some(plate) = &self.plate else { return 0. };
        let side = (1. - self.links[0].axis().y.powi(2)).max(0.).sqrt();
        self.at.y - plate.home.y + plate.radius * side
    }
    /// Whether it lies or stands still: slower than a centimetre a second.
    pub fn still(&self) -> bool {
        self.slower(0.01)
    }
    /// Whether all of it together is slower than this, m/s.
    pub fn slower(&self, speed: f64) -> bool {
        self.energy()[0] < 0.5 * speed * speed * self.mass()
            && self.fronds.as_ref().is_none_or(|c| !c.moving())
    }

    /// Forget what was given so far.
    pub fn begin(&mut self) {
        self.books = Books::default();
        self.links.iter_mut().for_each(|l| l.wet = DVec3::ZERO);
        for t in self.contacts() {
            (t.gave, t.long) = (DVec3::ZERO, 0.);
        }
    }
    /// All contacts that gave something since `begin`, for whoever hands them on and clears them.
    pub fn touches_mut(&mut self) -> impl Iterator<Item = &mut Touch> {
        self.contacts().filter(|t| t.gave != DVec3::ZERO)
    }
    fn contacts(&mut self) -> impl Iterator<Item = &mut Touch> {
        let rim = self.plate.iter_mut().flat_map(|p| &mut p.rim);
        self.links
            .iter_mut()
            .flat_map(|l| l.touch.iter_mut().chain([&mut l.brush]))
            .chain([&mut self.top])
            .chain(rim)
    }

    /// The longest step within a few per cent of 1/480 s, and in a blow of 1/1920 s. The rig
    /// `plants/steps` watches over that.
    pub fn holds(&self, hit: bool) -> f64 {
        const HIT: f64 = 1. / 480.;
        const LANDS: f64 = 1. / 120.;
        const MOVES: f64 = 1. / 60.;
        // Of the time of its slowest sway.
        const SWAYS: f64 = 1. / 55.;
        // Where everything falls faster, steps are shorter.
        let falls = (STANDARD_GRAVITY / self.gravity).sqrt().min(1.);
        // Faster than 1 m/s as a whole: it falls, or whips back from a blow.
        let fast = self.energy()[0] > 0.5 * self.mass();
        let stands = self.is_rooted() && self.lean() < 0.3;
        let long = match (hit || self.whips > 0., stands, fast) {
            // The petiole is short: at 10 m/s this is less than half the depth of the stalk.
            (true, ..) if self.tree.kind.palm > 0. => 1. / 720.,
            (true, ..) => HIT,
            (_, true, false) => (SWAYS * self.slow).clamp(falls * MOVES, 0.05),
            (_, false, true) => falls * LANDS,
            _ => falls * MOVES,
        };
        // A splinter that whirls about turns by no more than this in a step, rad.
        let spins = self.links.iter().map(|l| l.spin.length());
        long.min((0.2 / spins.fold(0., f64::max)).max(1. / 1920.))
    }
    /// Move on by any time in as many steps as that takes, while what lies around it stays.
    pub fn step(&mut self, dt: f64, around: &Around, guests: &mut [Guest], cables: &mut [Cable]) {
        let mut left = dt;
        while left > 1e-9 * dt {
            // Even steps, so that no short one is left over.
            let parts = (left / self.holds(!guests.is_empty()) - 1e-6).ceil();
            let h = left / parts.max(1.);
            let met = &mut Met(around, guests, cables);
            self.advance(h, met, &mut |part, guests| {
                guests.iter_mut().for_each(|g| g.drift(part));
            });
            left -= h;
        }
    }
    /// The same in one step, no longer than it [holds](Self::holds), with guests that stay where
    /// they are until the caller lets them [drift](Guest::drift) on.
    pub fn once(&mut self, dt: f64, around: &Around, guests: &mut [Guest], cables: &mut [Cable]) {
        self.timed(dt, Met(around, guests, cables), |_, _, _| {});
    }
    /// As `once`, and tell which impulses arrived after the start, and how late.
    pub(crate) fn timed(
        &mut self,
        dt: f64,
        mut met: Met,
        mut later: impl FnMut(usize, f64, [DVec3; 2]),
    ) {
        let mut saved = Vec::new();
        let mut elapsed = 0.;
        self.advance(dt, &mut met, &mut |part, guests| {
            if part == dt {
                return;
            }
            // The first impulse acts for the whole step, later ones for its tail.
            if elapsed == 0. {
                saved.extend(guests.iter().map(|g| (g.at, g.turn, g.got)));
            } else {
                for (i, (g, (_, _, old))) in guests.iter().zip(&mut saved).enumerate() {
                    if !g.is_tree() && *old != g.got {
                        later(i, elapsed, [g.got[0] - old[0], g.got[1] - old[1]]);
                        *old = g.got;
                    }
                }
            }
            guests.iter_mut().for_each(|g| g.drift(part));
            elapsed += part;
        });
        for (g, (at, turn, _)) in met.1.iter_mut().zip(saved) {
            (g.at, g.turn) = (at, turn);
        }
    }
    /// Let guests move once for each accepted interval, however often that was split.
    fn advance(&mut self, dt: f64, met: &mut Met, accepted: &mut impl FnMut(f64, &mut [Guest])) {
        if self.try_once(dt, met) {
            accepted(dt, met.1);
        } else {
            let half = 0.5 * dt;
            self.advance(half, met, accepted);
            self.advance(half, met, accepted);
        }
    }
    /// Ask for a shorter interval before booking any impulses.
    fn try_once(&mut self, dt: f64, met: &mut Met) -> bool {
        let Met(around, guests, _) = met;
        if around.gravity != self.gravity {
            self.feel(around.gravity);
        }
        if self.tree.kind.palm > 0. {
            let near = |g: &Guest| !g.is_tree() && self.nears(g.at, g.size);
            if self.fronds.is_none() && guests.iter().any(near) {
                self.face_fronds(0, DQuat::IDENTITY);
            }
            if let Some(crown) = &mut self.fronds {
                crown.advance(dt, self.gravity);
            }
        }
        self.comb(guests);
        let start = self.unknowns();
        let n = self.links.len();
        let mut u = start;
        let mut last = f64::INFINITY;
        let mut ease = 1.;
        let mut settled = false;
        for turn in 0..12 {
            let p = self.pose(&u, dt);
            let mut s = System::new(n);
            self.masses(&p, &start, &u, &mut s);
            self.springs(&p, &mut s);
            self.outside(&p, met, &mut s);
            if !s.solve() {
                break;
            }
            // Steps shorten where a contact or a root jumps back and forth.
            let size = s.b[..s.n].iter().fold(0f64, |a, b| a.max(b.abs()));
            if size > 0.7 * last {
                ease = (0.5f64 * ease).max(0.1);
            }
            last = size;
            // Beyond one radian the forces from turning can outweigh the inertia in the solve.
            let mut by = ease;
            for &spin in s.b[3..s.n].as_chunks::<3>().0 {
                let [x, y, z] = spin.map(|w| dt * w);
                // The sum of the magnitudes bounds the length from above.
                if by * (x.abs() + y.abs() + z.abs()) > 1. {
                    by = by.min(x.hypot(y).hypot(z).recip());
                }
            }
            for (u, b) in u.iter_mut().zip(&s.b) {
                *u += by * b;
            }
            if size < 1e-7 || (turn > 5 && size < 1e-4) {
                settled = true;
                break;
            }
        }
        let p = self.pose(&u, dt);
        // A light loose piece can jump between missing a tyre and pressing deep into it, and that
        // last trial would give an impulse that its motion never answered.
        let loose = self.plate.is_none() && self.fronds.is_none();
        if !settled && loose && self.needs_shorter(&p, met) {
            return false;
        }
        let (had, before) = (self.momentum(self.at)[0], self.books.sum());
        self.keep(&p, met);
        self.at = p.foot[0];
        self.speed = p.speed[0];
        for (i, l) in self.links.iter_mut().enumerate() {
            (l.turn, l.spin) = (p.turn[i], p.spin[i]);
        }
        // Turning in circles is only right to the order of the step, but what came in is exact.
        let want = had + self.books.sum() - before;
        self.speed += (want - self.momentum(self.at)[0]) / self.goes_along();
        true
    }
    /// Whether a contact spring responds faster than this step. It unloads over only the part of
    /// the dent that springs back, so its stiffness is `hard / springs`.
    fn needs_shorter(&self, p: &Pose, Met(_, guests, cables): &Met) -> bool {
        let mobility = |i: usize, arm: DVec3| {
            let link = &self.links[i];
            let arm = arm - link.centre * (p.turn[i] * DVec3::Y);
            link.mass.recip() + arm.length_squared() / link.inertia[0]
        };
        // A cable can go from slack to the limit of the winch in one trial. That is too long where
        // the change of its pull can reverse the speed of the end that took up the slack.
        let jerks = |c: &Cable| {
            let (i, up) = self.link_at(c.on);
            let gives = mobility(i, p.turn[i] * (up * DVec3::Y));
            p.dt * (p.dt + CABLE_LAG) * c.stiff * gives > 1.
                && (c.pull > 0. || self.pulls(p, c, guests).is_some())
        };
        if cables.iter().any(jerks) {
            return true;
        }
        // A neighbouring stem takes its impulse on its own step.
        guests.iter().filter(|g| !g.is_tree()).any(|g| {
            let mut stiff = false;
            self.meets(p, g, &mut |x, _, bump| {
                let gives = mobility(x.link, x.arm);
                stiff |= bump.hard * p.dt * p.dt * gives > g.shapes[bump.shape].springs;
            });
            stiff
        })
    }
    /// Inertia, weight and what turning in circles asks for.
    fn masses(&self, p: &Pose, start: &[f64; SIZE], u: &[f64; SIZE], s: &mut System) {
        let (n, dt) = (self.links.len(), p.dt);
        // For each link: what hangs on its upper end, as mass and first moment.
        let mut above = 0.;
        let mut first = [DVec3::ZERO; MOST];
        let mut second = [DMat3::ZERO; MOST];
        for k in (0..n).rev() {
            let l = &self.links[k];
            let c = p.turn[k] * dvec3(0., l.centre, 0.);
            first[k] = above * p.reach[k] + l.mass * c;
            second[k] = self.inertia(k, p.turn[k]) + about(l.mass, c) + about(above, p.reach[k]);
            above += l.mass;
        }
        // Accelerations at the joints that come from turning alone, and gravity.
        let mut acc = [DVec3::ZERO; MOST];
        let mut now = dvec3(0., self.gravity, 0.);
        for i in 0..n {
            acc[i] = now;
            now += p.spin[i].cross(p.spin[i].cross(p.reach[i]));
        }
        let mut force = DVec3::ZERO;
        for k in (0..n).rev() {
            let l = &self.links[k];
            let c = p.turn[k] * dvec3(0., l.centre, 0.);
            let own = -l.mass * (acc[k] + p.spin[k].cross(p.spin[k].cross(c)));
            let spin = self.inertia(k, p.turn[k]) * p.spin[k];
            let moment = p.reach[k].cross(force) + c.cross(own) - p.spin[k].cross(spin);
            force += own;
            s.push(3 + 3 * k, dt * moment);
        }
        let [weight, arm] = self.lags(p.turn[0]);
        s.push(3, dt * arm.cross(weight));
        s.push(0, dt * (force + weight));
        s.add(0, 0, &(above * DMat3::IDENTITY));
        for k in 0..n {
            let row = 3 + 3 * k;
            s.add(row, 0, &crossing(first[k]));
            for (j, &reach) in p.reach[..k].iter().enumerate() {
                // (reach_j · first_k) I − reach_j ⊗ first_k, as seen from row k.
                let m = reach.dot(first[k]) * DMat3::IDENTITY - columns(reach, first[k]);
                s.add(row, 3 + 3 * j, &m);
            }
            s.add(row, row, &second[k]);
        }
        // Minus the mass times what changed so far.
        for r in 0..s.n {
            let mut sum = 0.;
            for c in 0..s.n {
                let m = if c <= r { s.a[r][c] } else { s.a[c][r] };
                sum += m * (u[c] - start[c]);
            }
            s.b[r] -= sum;
        }
    }
    /// The largest difference of the moments at both ends of a link, N m, before it splits.
    fn shears(&self, i: usize) -> f64 {
        let l = &self.links[i];
        let area = 0.25 * PI * self.tree.diameter(l.from + 0.5 * l.long).powi(2);
        let most = SPLITS * self.tree.kind.rupture * self.tree.sound();
        self.tough * most * area / ROUND * l.long
    }
    fn springs(&self, p: &Pose, s: &mut System) {
        let mut above = DVec3::ZERO;
        for i in (1..self.links.len()).rev() {
            let (moment, falls, ..) = self.joint(p, i, above);
            above = moment;
            s.push(3 + 3 * i, p.dt * moment);
            s.push(3 * i, -p.dt * moment);
            s.couple(i, falls);
        }
    }
    /// Moment of the joint below a link, how it falls with the spin of the link, times `dt`, the
    /// turn beyond what the wood bears, and whether it split by that. `above` is the moment at its
    /// other end.
    fn joint(&self, p: &Pose, i: usize, above: DVec3) -> (DVec3, DMat3, DVec3, bool) {
        let (l, dt) = (&self.links[i], p.dt);
        let turn = between(p.turn[i - 1], p.turn[i]) - p.turn[i - 1] * l.set;
        let (lag, spin) = (lag(self.lag, dt), p.spin[i] - p.spin[i - 1]);
        if let Some(cut) = self.sawn_at(i) {
            let (moment, rate) = cut.answer(turn, spin, lag, l.damage(), self.gravity);
            return (moment, dt * (dt + lag) * rate, DVec3::ZERO, false);
        }
        let want = l.spring * (turn + lag * spin);
        let left = l.tear.map_or(1., |t| t.holds());
        let (size, most) = (want.length(), left * self.tough * l.yields);
        let falls = dt * l.spring * (dt + lag);
        // As far as the wood bends, and as far from the moment above as it bears the shear.
        let bends = if size > most { most / size } else { 1. };
        let (held, room) = (-bends * want, self.shears(i));
        let off = held - above;
        let far = off.length();
        let split = above + room / far.max(room) * off;
        // That only takes from what the spring gives.
        let slips = far > room && split.length_squared() < held.length_squared();
        if bends == 1. && !slips {
            return (held, falls * DMat3::IDENTITY, DVec3::ZERO, false);
        }
        let (moment, share, way) = if !slips {
            (held, bends, want / size)
        } else if split.dot(held) > 0. {
            (split, bends * room / far, off / far)
        } else {
            (DVec3::ZERO, 0., off / far)
        };
        // A light last stub would jump straight into the opposite bend: the secant stiffness there
        // lets it unload in the same step.
        let falls = if i + 1 == self.links.len() && l.crown == 0. {
            falls * share * DMat3::IDENTITY
        } else {
            falls * share * (DMat3::IDENTITY - outer(way)) + 0.02 * falls * outer(way)
        };
        // Where only the speed of a swing asks for more the wood has not given way.
        let over = turn + moment / l.spring;
        let gives = over.dot(turn) > 0.;
        (moment, falls, if gives { over } else { DVec3::ZERO }, slips)
    }
    /// Hand all of them down the stem: what pushes a link pushes those below it.
    fn spread(&self, p: &Pose, s: &mut System) {
        let (mut force, mut moves) = (DVec3::ZERO, DMat3::ZERO);
        for k in (0..self.links.len()).rev() {
            let own = s.on[k];
            let reach = crossing(p.reach[k]);
            let above = reach * moves;
            let row = 3 + 3 * k;
            let left = own.across + above;
            s.push(row, own.moment + p.reach[k].cross(force));
            s.add(row, 0, &left);
            for (j, &arm) in p.reach[..k].iter().enumerate() {
                s.add(row, 3 + 3 * j, &-(left * crossing(arm)));
            }
            s.add(row, row, &(own.turns - above * reach));
            force += own.f;
            moves += own.moves;
        }
        s.push(0, force);
        s.add(0, 0, &moves);
    }
    fn outside(&self, p: &Pose, Met(around, guests, cables): &Met, s: &mut System) {
        let dt = p.dt;
        if let Some(([force, moment], k, extra)) = self.rooted(p) {
            s.push(0, dt * force);
            s.push(3, dt * moment);
            let h = dt * (dt + extra);
            s.add(0, 0, &(h * k.moves));
            s.add(3, 0, &(h * k.across.transpose()));
            s.add(3, 3, &(h * k.turns));
        }
        self.each(p, around, &mut |x, _| s.put(dt, &x));
        for (i, [push, moment]) in self.given[..self.links.len()].iter().enumerate() {
            s.on[i].f += *push;
            s.on[i].moment += 0.5 * p.reach[i].cross(*push) + *moment;
        }
        for g in guests.iter() {
            self.meets(p, g, &mut |x, _, _| s.put(dt, &x));
        }
        for c in &self.combs {
            s.put(dt, &self.combed(p, c).0);
        }
        for c in cables.iter() {
            if let Some((x, ..)) = self.pulls(p, c, guests) {
                s.put(dt, &x);
            }
        }
        self.spread(p, s);
    }
    /// Force and moment of the roots on the foot, how they fall, and the lag of their damping, s.
    fn rooted(&self, p: &Pose) -> Option<([DVec3; 2], Stiffness, f64)> {
        let (roots, plate) = self.held()?;
        let moved = p.foot[0] - plate.home;
        let (a, k) = roots.answer_and_slope(moved, &DMat3::from_quat(p.turn[0]));
        let extra = if self.calming {
            lag(self.lag, p.dt)
        } else {
            0.
        };
        let (v, w) = (p.speed[0], p.spin[0]);
        let force = a.force - extra * (k.moves * v + k.across * w);
        let moment = a.moment - extra * (k.across.transpose() * v + k.turns * w);
        Some(([force, moment], k, extra))
    }
    /// Where it wants to know the ground, and where the water and the wind.
    pub fn spots(&self) -> [Vec<DVec3>; 2] {
        let p = self.now();
        let n = self.links.len();
        let mids: Vec<_> = (0..n).map(|i| p.foot[i] + 0.5 * p.reach[i]).collect();
        let mut spots: Vec<_> = (0..n).flat_map(|i| [p.foot[i], mids[i]]).collect();
        spots.push(p.foot[n]);
        if let Some(plate) = &self.plate {
            spots.extend((0..RIM).map(|k| p.foot[0] + p.turn[0] * plate.corner(k)));
        }
        [spots, mids]
    }
    fn spot(&self, from: From) -> usize {
        let n = self.links.len();
        match from {
            From::Stem(i, k) => 2 * i + k,
            From::Limbs(i, _) => 2 * i + 1,
            From::Top => 2 * n,
            From::Rim(k) => 2 * n + 1 + k,
            From::Wind | From::Water => unreachable!("no ground there"),
        }
    }
    /// What the contact at a [spot](Self::spots) remembers.
    fn touch_mut(&mut self, spot: usize) -> Option<&mut Touch> {
        match spot.checked_sub(2 * self.links.len()) {
            None => Some(&mut self.links[spot / 2].touch[spot % 2]),
            Some(0) => Some(&mut self.top),
            Some(k) => Some(&mut self.plate.as_mut()?.rim[k - 1]),
        }
    }
    /// The ground under a [spot](Self::spots) shows more or less now of what the tree pressed into
    /// it, m, which must not throw a log up.
    pub fn lies_on(&mut self, spot: usize, rose: f64) {
        if let Some(touch) = self.touch_mut(spot).filter(|t| t.sunk > 0.) {
            touch.sunk = (touch.sunk + rose).max(0.);
        }
    }
    /// The roots that hold it, and their plate.
    fn held(&self) -> Option<(&Roots, &Plate)> {
        let plate = self.plate.as_ref()?;
        Some((plate.roots.as_ref()?, plate))
    }
    /// The foot, the middle and the top of a link, and after the last one the rim of a loose plate.
    fn round(&self, p: &Pose, i: usize, k: usize) -> Option<Round<'_>> {
        let n = self.links.len();
        if i == n {
            let plate = self.plate.as_ref().filter(|p| p.roots.is_none())?;
            return Some(Round {
                from: From::Rim(k),
                touch: &plate.rim[k],
                link: 0,
                arm: p.turn[0] * plate.corner(k),
                radius: EDGE,
                size: [0.7 * plate.radius, 0.5 * plate.depth],
            });
        }
        let (l, up) = (&self.links[i], 0.5 * k as f64);
        let (from, touch, long) = match k {
            0 if i == 0 && self.plate.is_some() => return None,
            0 | 1 => (From::Stem(i, k), &l.touch[k], 0.5),
            2 if i + 1 == n => (From::Top, &self.top, 0.25),
            _ => return None,
        };
        let d = self.tree.diameter(l.from + up * l.long).max(0.02);
        Some(Round {
            from,
            touch,
            link: i,
            arm: up * p.reach[i],
            radius: 0.5 * d,
            size: [long * l.long, d],
        })
    }

    /// Every force of ground, water and air, with who gives it.
    fn each(&self, p: &Pose, around: &Around, put: &mut impl FnMut(Force, From)) {
        let n = self.links.len();
        for i in 0..=n {
            for round in (0..RIM).filter_map(|k| self.round(p, i, k)) {
                if let Some(force) = self.stem(p, around, &round) {
                    put(force, round.from);
                }
            }
            if i < n {
                self.brush(p, around, i, put);
                self.fluids(p, around, i, put);
            }
        }
    }
    /// A round part against the ground.
    fn stem(&self, p: &Pose, around: &Around, r: &Round) -> Option<Force> {
        let (touch, link, radius) = (r.touch, r.link, r.radius);
        let stands = r.from == From::Stem(0, 0);
        let arm = if stands { r.arm + self.stands } else { r.arm };
        let (at, _) = p.point(link, arm);
        let bed = &around.beds[self.spot(r.from)];
        let deep = radius - (at - bed.at).dot(bed.normal);
        if deep <= 0. {
            return None;
        }
        let area = r.size[0] * r.size[1];
        let k = SOIL * area;
        let most = area * bed.bears(deep);
        let trial = k * (deep - touch.sunk).max(0.);
        let push = trial.min(most);
        // In a dent that it does not touch nothing holds it, and the solver has to know that.
        let hard = match trial {
            trial if trial <= 0. => 0.,
            trial if trial < most => k,
            _ => 0.7 * most / deep.max(1e-3),
        };
        // Soil or a stone piles up in front of a log that rolls, by up to half the footprint.
        let rolls = p.spin[link].cross(radius * bed.normal);
        let ahead = (0.5 * (2. * radius * (bed.rut + deep)).sqrt())
            .max(bed.rough)
            .min(0.5 * radius);
        let arm = arm - radius * bed.normal + ahead * rolls / (rolls.length() + 0.05);
        let (_, v) = p.point(link, arm);
        let (f, falls) = rub(p.dt, bed.normal, push, bed.grip, k, touch.grip, v);
        let falls = p.dt * hard * outer(bed.normal) + falls;
        Some(Force::new(link, arm, push * bed.normal + f, falls))
    }
    fn brush(&self, p: &Pose, around: &Around, i: usize, put: &mut impl FnMut(Force, From)) {
        let l = &self.links[i];
        if l.limbs.count == 0. {
            return;
        }
        let mid = 0.5 * p.reach[i];
        let (at, _) = p.point(i, mid);
        let bed = &around.beds[self.spot(From::Limbs(i, 0))];
        let high = (at - bed.at).dot(bed.normal);
        if high >= l.limbs.longest() {
            return;
        }
        for (k, way) in Limbs::ways().enumerate() {
            let way = p.turn[i] * way;
            let reach = l.limbs.reach[k];
            let deep = -(high + reach * way.dot(bed.normal));
            if deep <= 0. || reach <= 0. {
                continue;
            }
            // The tip on the ground: with a shorter arm its work would not be that of the spring.
            let arm = mid + reach * way + deep * bed.normal;
            let (_, v) = p.point(i, arm);
            let into = -v.dot(bed.normal);
            let lag = lag(TWIGS, p.dt);
            let felt = (deep - lag * v.dot(bed.normal)).max(0.);
            let [push, hard] = l.limbs.holds(k, felt, way.cross(bed.normal).length());
            let (push, creaks) = creaking(push, into);
            // What hooks in stays there until it is torn out, or a crown would creep down every
            // slope.
            let (f, falls) = rub(p.dt + lag, bed.normal, push, HOOKS, hard, l.hooks[k], v);
            let hard = if felt > 0. { (p.dt + lag) * hard } else { 0. };
            let falls = (hard + creaks) * outer(bed.normal) + falls;
            let force = Force::new(i, arm, push * bed.normal + f, falls);
            put(force, From::Limbs(i, k));
        }
    }
    fn fluids(&self, p: &Pose, around: &Around, i: usize, put: &mut impl FnMut(Force, From)) {
        let (l, dt) = (&self.links[i], p.dt);
        let along = p.turn[i] * DVec3::Y;
        // Wind on what is above the water, at the middle of the limbs.
        let mid = 0.5 * p.reach[i];
        let (at, v) = p.point(i, mid);
        let flow = around.water[i];
        // Share of the limbs below the water.
        let rises = l.limbs.widest * (1. - along.y * along.y).max(0.).sqrt();
        let half = (rises + 0.5 * l.long * along.y.abs()).max(0.05);
        let under = flow.map_or(0., |w| (0.5 + 0.5 * (w.level - at.y) / half).clamp(0., 1.));
        let foliage = BARE_DRAG + (1. - BARE_DRAG) * l.leaves;
        let area = self.tree.crown_side(l.from, l.from + l.long) * l.limbs.left() * foliage;
        let past = flow.map_or(DVec3::ZERO, |w| w.speed);
        for (share, fluid, dense, from) in [
            (1. - under, around.wind[i], AIR, From::Wind),
            (under, past, WATER, From::Water),
        ] {
            if area <= 0. || share <= 0. {
                continue;
            }
            let past = fluid - v;
            let size = past.length();
            let drag = 0.5 * dense * share * area * self.tree.drag(size, dense);
            let falls = 1.5 * drag * size * DMat3::IDENTITY;
            put(Force::new(i, mid, drag * size * past, falls), from);
        }
        let Some(flow) = flow else { return };
        let (up, heavy) = (outer(DVec3::Y), WATER * self.gravity);
        if under > 0. && l.crown > 0. {
            // Leaves and twigs weigh what the stem does per volume, and broken ones still hang on
            // it.
            let volume = l.crown / self.tree.kind.green;
            let f = heavy * volume * under * DVec3::Y;
            let falls = dt * WATER * self.gravity * volume * 0.5 / half * up;
            put(Force::new(i, mid, f, falls), From::Water);
        }
        for s in [0.25, 0.75] {
            self.wet(p, i, s, flow, put);
        }
        if let Some(plate) = self.plate.as_ref().filter(|p| i == 0 && p.roots.is_none()) {
            // Water fills the pores of the plate, so only grains and wood float.
            let arm = plate.body().1 * along;
            let (at, v) = p.point(0, arm);
            let deep = ((flow.level - at.y) / plate.radius + 0.5).clamp(0., 1.);
            let volume = plate.soil / 2650. + plate.wood / self.tree.kind.green;
            let area = PI * plate.radius * plate.radius * deep;
            let past = flow.speed - v;
            let drag = 0.5 * WATER * area * past.length();
            let f = heavy * volume * deep * DVec3::Y + drag * past;
            let lifts = dt * WATER * self.gravity * volume / plate.radius * up;
            let falls = 2. * drag * DMat3::IDENTITY + lifts;
            put(Force::new(0, arm, f, falls), From::Water);
        }
    }
    /// Half of a link in water, by its middle: lift, drag and the water it takes along.
    fn wet(&self, p: &Pose, i: usize, s: f64, flow: Flow, put: &mut impl FnMut(Force, From)) {
        let (l, dt) = (&self.links[i], p.dt);
        let (arm, long, along) = (s * p.reach[i], 0.5 * l.long, p.turn[i] * DVec3::Y);
        let (at, v) = p.point(i, arm);
        let d = self.tree.diameter(l.from + s * l.long).max(1e-3);
        // A leaning piece dips in over its length as well.
        let half = 0.5 * d + 0.5 * long * along.y.abs();
        let deep = flow.level - (at.y - half);
        if deep <= 0. {
            return;
        }
        let scale = half / (0.5 * d);
        let [area, wide] = water::section(d, (deep / scale).min(d));
        let (volume, wide) = (area * long, wide * long / scale);
        let wet = (deep / (2. * half)).min(1.);
        // Drag 0.9 across (Gippel 1996), a tenth of that along the bark.
        let past = flow.speed - v;
        let across = DMat3::IDENTITY - outer(along);
        let past = across * past + 0.1 * past.dot(along) * along;
        let drag = 0.5 * WATER * 0.9 * d * long * wet * past.length();
        let f = WATER * self.gravity * volume * DVec3::Y + drag * past;
        let falls = dt * WATER * self.gravity * wide * outer(DVec3::Y)
            + 2. * drag * across
            + 0.2 * drag * outer(along);
        put(Force::new(i, arm, f, falls), From::Water);
        // Water that has to move along only slows a change of speed.
        let taken = WATER * volume / dt;
        let f = taken * (across * (self.speed_before(i, arm) - v));
        put(Force::new(i, arm, f, taken * across), From::Water);
    }
    /// Speed of a point at the start of the step.
    fn speed_before(&self, link: usize, arm: DVec3) -> DVec3 {
        let mut v = self.speed;
        for l in &self.links[..link] {
            v += l.spin.cross(l.long * l.axis());
        }
        v + self.links[link].spin.cross(arm)
    }

    /// Whether its stem, limbs or plate may come as close as `size` to a place.
    pub fn nears(&self, at: DVec3, size: f64) -> bool {
        let mut foot = self.at;
        self.links.iter().enumerate().any(|(i, l)| {
            let way = l.long * l.axis();
            let s = ((at - foot).dot(way) / way.length_squared()).clamp(0., 1.);
            let gap = (foot + s * way - at).length();
            let plate = self.plate.as_ref().filter(|_| i == 0);
            let own = self
                .tree
                .frond_reach(l.from + l.long)
                .max(l.limbs.longest())
                .max(plate.map_or(0., |p| p.radius));
            foot += way;
            gap < size + own
        })
    }
    /// Find the limbs that stick in a guest, and the sides of a plate that is out of its pit.
    fn comb(&mut self, guests: &[Guest]) {
        let mut combs = std::mem::take(&mut self.combs);
        combs.clear();
        if let Some(crown) = self.fronds.as_ref().filter(|_| !guests.is_empty()) {
            crown.touch(self, guests, &mut combs);
        }
        let mut foot = self.at;
        for (i, l) in self.links.iter().enumerate() {
            let way = l.long * l.axis();
            let plate = self.plate.as_ref().filter(|p| {
                let out = p.roots.is_none() || self.plate_lift() > p.depth;
                i == 0 && out && p.radius > 0.
            });
            for (guest, g) in guests.iter().enumerate() {
                let near = |at: DVec3, own: f64| (at - g.at).length() < g.size + own;
                let hold = |combs: &mut Vec<Comb>, contact, start: DVec3, to: DVec3, reach: f64| {
                    let hit = |shape: &crate::around::Shape| shape.enters(g, start, to, reach);
                    let first = |a: (f64, DVec3), b: (f64, DVec3)| if b.0 < a.0 { b } else { a };
                    let hit = g.shapes.iter().filter_map(hit).reduce(first);
                    // What comes at it from behind has no way in there.
                    let Some((far, out)) = hit.filter(|(_, out)| -to.dot(*out) > 0.) else {
                        return;
                    };
                    let (arm, into) = (start + far * to - foot, -to.dot(out));
                    combs.push(Comb {
                        link: i,
                        contact,
                        arm,
                        out,
                        deep: (reach - far) * into,
                        across: (1. - into * into).max(0.).sqrt(),
                        lever: 0.,
                        speed: g.speed(foot + arm),
                        guest,
                    });
                };
                let longest = l.limbs.longest();
                if l.limbs.count > 0. && near(foot + 0.5 * way, 0.5 * l.long + longest) {
                    if g.is_tree() {
                        self.comb_tree(i, [foot, way], (guest, g), &mut combs);
                    } else if self.tree.kind.palm == 0. {
                        for rung in 0..RUNGS {
                            let at = foot + (rung as f64 + 0.5) / RUNGS as f64 * way;
                            if !near(at, longest) {
                                continue;
                            }
                            let limbs = l.limbs.rungs[rung].into_iter().zip(Limbs::ways());
                            for (k, (reach, out)) in limbs.enumerate() {
                                if reach > STUB {
                                    let contact = Contact::Limbs([rung, k]);
                                    hold(&mut combs, contact, at, l.turn * out, reach);
                                }
                            }
                        }
                    }
                }
                if let Some(plate) = plate.filter(|p| near(foot, p.radius.max(p.depth))) {
                    let middle = foot + l.turn * dvec3(0., -0.4 * plate.depth, 0.);
                    for k in 0..RIM - 1 {
                        let corner = foot + l.turn * plate.corner(k);
                        // While rooted, a side only meets what passes once it is clear of its pit.
                        if plate.roots.is_none() || corner.y > plate.home.y + plate.depth {
                            let to = corner - middle;
                            let way = to.normalize_or_zero();
                            hold(&mut combs, Contact::Plate, middle, way, to.length());
                        }
                    }
                }
            }
            foot += way;
        }
        self.combs = combs;
    }
    /// Catch another stem across the full whorls of a link, so that it does not slip between rays.
    fn comb_tree(
        &self,
        i: usize,
        [foot, way]: [DVec3; 2],
        (guest, g): (usize, &Guest),
        combs: &mut Vec<Comb>,
    ) {
        let l = &self.links[i];
        let Some((
            shape,
            Form::Round {
                low,
                high,
                radius: bar,
            },
        )) = g.shapes.first().map(|s| (s, s.form))
        else {
            return;
        };
        let turn = g.turn * shape.turn;
        let (a, b) = (g.at + turn * low, g.at + turn * high);
        let (seg, axis) = (b - a, l.axis());
        let seg_sq = seg.length_squared();
        let half = 0.5 * l.long / RUNGS as f64;
        let upright = axis.y > 0.5;
        for rung in 0..RUNGS {
            let at = foot + (rung as f64 + 0.5) / RUNGS as f64 * way;
            let (da, db) = ((a - at).dot(axis), (b - at).dot(axis));
            let s = if (db - da).abs() > 1e-6 {
                -da / (db - da)
            } else {
                (at - a).dot(seg) / seg_sq.max(1e-9)
            };
            let q = a + s.clamp(0., 1.) * seg;
            let dy = (q - at).dot(axis);
            let rel = (q - at) - dy * axis;
            let dist = rel.length();
            let local = l.turn.conjugate() * rel;
            let sector = (local.z.atan2(local.x) / (2. * PI) * WAYS as f64).round() as i32;
            let k = sector.rem_euclid(WAYS as i32) as usize;
            let reach = l.limbs.rungs[rung][k];
            if dy.abs() > half + bar || reach <= STUB || dist >= reach + bar {
                continue;
            }
            let (arm, speed) = (q - foot, g.speed(q));
            let before = (!upright).then(|| self.speed_before(i, arm));
            let past = before.map_or(DVec3::ZERO, |before| speed - before);
            let fast = past.length();
            let cover = ((reach + bar - dist) / (0.5 * reach).max(0.25)).clamp(0., 1.);
            let hit = (0.25 * (reach + bar - dist)).min(half);
            let (out, deep, across) = if upright {
                // Level limbs carry a falling stem from below, a flat one on more of them.
                let flat = (1. - (seg.y / seg_sq.sqrt().max(1e-9)).abs()).clamp(0., 1.);
                let under = (bar + 0.5 * half * flat - dy).clamp(0., half);
                (-DVec3::Y, cover * under, 1.)
            } else if (turn * DVec3::Y).y > 0.5 {
                // Those of a falling crown sweep an upright neighbour along, and hang down once it
                // slows.
                let sweep = (fast / 0.25).clamp(0., 1.);
                let way = (DVec3::Y + sweep * past.normalize_or_zero()).normalize_or(DVec3::Y);
                let rest = (0.25 * bar * cover).min(0.25 * half);
                (way, rest + sweep * (hit - rest), 0.5)
            } else if fast >= 0.25 {
                // They oppose their motion through a fallen log.
                (past / fast, hit, 0.5)
            } else {
                continue;
            };
            // Near the stem it loads the limbs beside them too.
            let sides = [k, (k + WAYS - 1) % WAYS, (k + 1) % WAYS];
            let many = if upright && dist < 0.5 * reach { 3 } else { 1 };
            for &side in sides[..many].iter().filter(|_| deep > 0.) {
                let reach = l.limbs.rungs[rung][side];
                if reach > STUB && dist < reach + bar {
                    combs.push(Comb {
                        link: i,
                        contact: Contact::Limbs([rung, side]),
                        arm,
                        out,
                        deep,
                        across,
                        lever: dist.min(reach),
                        speed,
                        guest,
                    });
                }
            }
        }
    }
    /// The force on limbs that a guest presses, and how deep they are in there after the step.
    fn combed(&self, p: &Pose, c: &Comb) -> (Force, f64) {
        let (_, v) = p.point(c.link, c.arm);
        let past = v - c.speed;
        let deep = (c.deep - p.dt * past.dot(c.out)).max(0.);
        // A clod is damped by the mass of the tree, or a light stump would meet a wall.
        let tau = match c.contact {
            Contact::Frond(_) => 0.02 + 0.016 * c.lever,
            Contact::Limbs(_) => TWIGS,
            Contact::Plate => 0.5 * (self.mass() / CLOD[0]).sqrt(),
        };
        let lag = lag(tau, p.dt);
        let felt = (deep - lag * past.dot(c.out)).max(0.);
        let crown = || self.fronds.as_ref().expect("a frond contact has a crown");
        let mut stretched = DVec3::ZERO;
        let ([push, hard], grip) = match c.contact {
            Contact::Frond(i) => {
                stretched = crown().drag(i, c);
                (crown().load(i, c, felt), 0.5 * HOOKS)
            }
            Contact::Limbs([rung, way]) => {
                let limbs = &self.links[c.link].limbs;
                let bears = limbs.bears(rung, way, c.lever, felt, c.across);
                (bears, if c.lever > 0. { 0.5 * HOOKS } else { HOOKS })
            }
            Contact::Plate => (yielding(CLOD[0] * felt, CLOD[0], CLOD[1]), SLIDES),
        };
        let (push, creaks) = match c.contact {
            Contact::Limbs(_) if c.lever > 0. => creaking(push, -past.dot(c.out)),
            _ => (push, 0.),
        };
        let (f, falls) = rub(p.dt, c.out, push, grip, hard, stretched, past);
        let hard = if felt > 0. { (p.dt + lag) * hard } else { 0. } + creaks;
        let falls = hard * outer(c.out) + falls;
        (Force::new(c.link, c.arm, push * c.out + f, falls), deep)
    }

    /// The ends of the sound wood on a link, m from its foot. Splinters of a break give way to
    /// anything.
    pub(crate) fn sound_span(&self, i: usize) -> [f64; 2] {
        let [low, high] = self.splits.map(|s| FRAYS * s);
        let (long, last) = (self.links[i].long, i + 1 == self.links.len());
        let from = if i == 0 { low.min(0.9 * long) } else { 0. };
        let to = if last { long - high } else { long };
        [from, if to - from > 0.02 { to } else { from }]
    }
    fn meets(&self, p: &Pose, g: &Guest, put: &mut impl FnMut(Force, DVec3, Bump)) {
        /// Speed at which a stem comes out of a shape in which it should not be, m/s.
        const EASES: f64 = 0.3;
        let dt = p.dt;
        if g.name & Guest::LIMBS != 0 {
            return;
        }
        let cut = |i| self.sound_span(i);
        let ends = |i: usize| cut(i).map(|up| p.foot[i] + up / self.links[i].long * p.reach[i]);
        let near = |i: usize| {
            let mid = 0.5 * (p.foot[i] + p.foot[i + 1]);
            let [from, to] = cut(i);
            to > from && (mid - g.at).length() <= 0.5 * self.links[i].long + g.size
        };
        for (index, shape) in g.shapes.iter().enumerate() {
            let same = |b: &&Bump| (b.guest, b.shape) == (g.name, index);
            let old = self.bumps.iter().find(same);
            let is_near = |&i: &usize| {
                let thick = 0.5 * self.tree.diameter(self.links[i].from);
                let [a, b] = ends(i);
                near(i) && shape.is_near(g, a, b, thick)
            };
            let links = (0..self.links.len()).filter(is_near);
            let mut touch =
                |i: usize, arm: DVec3, from: DVec3, out: DVec3, deep: f64, k: f64, holds: bool| {
                    let way = g.turn * shape.turn * out;
                    let (_, v) = p.point(i, arm);
                    let past = v - g.speed(from);
                    // The guest is where the step began and the stem where it ends, so that is
                    // moved back.
                    let own = 0.05 * (g.mass().min(self.mass()) / k).sqrt();
                    // Nothing gets deeper than it is pushed, or another way out of a box would give
                    // work that nobody has done. What is too deep comes out at a crawl.
                    let done = old.map_or(0., |b| b.pressed * (b.hard / k).sqrt());
                    let closing = EASES - past.dot(way);
                    let pressed = deep.min(done + dt * closing).max(0.);
                    let back = own - lag(own, dt);
                    let deep = (pressed + back * v.dot(way)).max(0.);
                    // A free piece can outrun the guest, and must not load a spring that it has
                    // left.
                    let deep = if self.plate.is_none() && !g.is_tree() {
                        deep.min((done + (dt - back) * closing).max(0.))
                    } else {
                        deep
                    };
                    // Metal and wood stay bent and let go over a shorter way. Bark between two
                    // stems crushes no deeper than it is thick.
                    let parted = |b: &Bump| deep + b.most - b.deep;
                    let dent = old.map_or(0., |b| if b.parted { parted(b) } else { b.most });
                    let dent = if g.is_tree() { dent.min(EDGE) } else { dent };
                    let most = old.map_or(0., |b| dent * (1.5 * b.came.dot(out)).clamp(0., 1.));
                    let (rests, hard) = if deep >= most {
                        (k * deep, k)
                    } else {
                        let hard = k / shape.springs;
                        (k * most - hard * (most - deep), hard)
                    };
                    let push = (rests - own * k * past.dot(way)).max(0.);
                    let hard = if push > 0. {
                        hard * (dt - own + lag(own, dt)) + own * k
                    } else {
                        0.
                    };
                    let last = old.filter(|_| holds || deep < most);
                    let bump = Bump {
                        guest: g.name,
                        shape: index,
                        most: if deep < most { dent } else { deep },
                        deep,
                        pressed,
                        hard: k,
                        came: last.map_or(out, |b| b.came),
                        parted: false,
                    };
                    let (f, falls) = rub(dt, way, push, shape.grip, k, DVec3::ZERO, past);
                    let falls = hard * outer(way) + falls;
                    put(Force::new(i, arm, push * way + f, falls), from, bump);
                };
            if let Form::Box { .. } = shape.form {
                // All links have one push of one box, by the way out from where they are nearest to
                // it.
                let ways = links.clone().map(|i| (i, shape.way_out(g, ends(i))));
                let Some((i, (far, out))) = ways.reduce(|a, b| if b.1.0 < a.1.0 { b } else { a })
                else {
                    continue;
                };
                // What is past the middle leaves by the way by which it came in.
                let mid = 0.5 * (p.foot[i] + p.foot[i + 1]);
                let past = g.speed(mid) - p.point(i, mid - p.foot[i]).1;
                let came = old.map(|b| b.came).or_else(|| {
                    let back = (g.turn * shape.turn).conjugate();
                    (past.length() * dt > 0.1).then(|| back * past.normalize())
                });
                let holds = far == 0. || came.is_some_and(|c| c.dot(out) < -0.5);
                let out = came.filter(|_| holds).unwrap_or(out);
                let mut sum = Press::default();
                for i in links {
                    let l = &self.links[i];
                    let radius = 0.5 * self.tree.diameter(l.from + 0.5 * l.long);
                    let low = l.from + cut(i)[0];
                    shape.press(g, ends(i), low, radius, (out, holds), &mut sum);
                }
                let Some([deep, share, height]) = sum.mean() else {
                    continue;
                };
                let (i, up) = self.link_at(height);
                let arm = up * (p.turn[i] * DVec3::Y);
                let (from, stiff) = (p.point(i, arm).0, share * shape.stiff);
                touch(i, arm, from, out, deep, stiff, holds);
                continue;
            }
            for i in links {
                let l = &self.links[i];
                let [a, b] = ends(i);
                let (s, from, way, gap) = shape.near(g, a, b);
                let [low, high] = cut(i);
                let up = low + s * (high - low);
                let deep = 0.5 * self.tree.diameter(l.from + up) - gap;
                if deep > 0. {
                    let out = (g.turn * shape.turn).conjugate() * way;
                    let arm = up / l.long * p.reach[i];
                    touch(i, arm, from, out, deep, shape.stiff, false);
                }
            }
        }
    }
    fn pulls(&self, p: &Pose, c: &Cable, guests: &[Guest]) -> Option<(Force, f64, DVec3)> {
        let (link, up) = self.link_at(c.on);
        let arm = p.turn[link] * dvec3(0., up, 0.);
        let (at, v) = p.point(link, arm);
        let (end, there) = match c.guest {
            Some(g) => {
                let g = guests.get(g)?;
                let end = g.at + g.turn * c.to;
                (end, g.speed(end))
            }
            None => (c.to, DVec3::ZERO),
        };
        let way = end - at;
        let far = way.length().max(1e-6);
        let way = way / far;
        let stretch = far - c.long;
        let pull = c.stiff * (stretch + CABLE_LAG * (there - v).dot(way));
        if stretch <= 0. || pull <= 0. {
            return None;
        }
        let hard = if pull > c.most {
            0.
        } else {
            c.stiff * (p.dt + CABLE_LAG)
        };
        let pull = pull.min(c.most);
        let falls = hard * outer(way) + pull / far * p.dt * (DMat3::IDENTITY - outer(way));
        Some((Force::new(link, arm, pull * way, falls), pull, end))
    }

    /// Book what was given and remember what gave way.
    fn keep(&mut self, p: &Pose, Met(around, guests, cables): &mut Met) {
        let (dt, mut books) = (p.dt, self.books);
        books.weight -= self.mass() * self.gravity * dt * DVec3::Y;
        let mut above = DVec3::ZERO;
        for i in (1..self.links.len()).rev() {
            let (moment, _, over, slips) = self.joint(p, i, above);
            above = moment;
            let (below, cut) = (p.turn[i - 1].conjugate(), self.sawn_at(i).copied());
            let bend = || between(p.turn[i - 1], p.turn[i]);
            let l = &mut self.links[i];
            l.set += below * over;
            // Split in two halves, a stem bends as far with half the strain in its fibres.
            if slips {
                l.spared += below * (0.5 * over);
            }
            l.bent = l.bent.max((l.set - l.spared).length());
            if let Some(cut) = cut.filter(|c| l.tear.is_none() && c.yields(bend())) {
                let energy = 0.5 * moment.length() * bend().length();
                l.tear = Some(Tear::new(cut.parts, cut.axis, energy));
            }
            if let Some(tear) = &mut l.tear {
                let bend = bend();
                tear.open = bend.length();
                tear.most = tear.most.max(tear.open);
                tear.way = bend.normalize_or(tear.way);
            }
        }
        self.whips = (self.whips - dt).max(0.);
        // What pushed each link from outside, N s, for the fibres of a break.
        let mut pushed = [DVec3::ZERO; MOST];
        let mut given: Vec<(From, DVec3, DVec3, DVec3)> = vec![];
        let mut wet = [DVec3::ZERO; MOST];
        self.each(p, around, &mut |x, from| {
            let (at, v) = p.point(x.link, x.arm);
            pushed[x.link] += dt * x.f;
            match from {
                From::Wind => books.wind += dt * x.f,
                From::Water => {
                    books.water += dt * x.f;
                    wet[x.link] += dt * x.f;
                }
                _ => {
                    books.ground += dt * x.f;
                    given.push((from, at, dt * x.f, v))
                }
            }
        });
        for (l, j) in self.links.iter_mut().zip(wet) {
            l.wet += j;
        }
        for (sum, given) in pushed.iter_mut().zip(&mut self.given) {
            let [push, _] = std::mem::take(given);
            *sum += push;
            books.guests += push;
        }
        let mut bumps: Vec<Bump> = vec![];
        for g in guests.iter_mut() {
            let mut sum = [DVec3::ZERO; 2];
            self.meets(p, g, &mut |x, from, bump| {
                let same = |b: &&mut Bump| (b.guest, b.shape) == (bump.guest, bump.shape);
                match bumps.iter_mut().find(same) {
                    Some(b) if b.most < bump.most => *b = bump,
                    Some(_) => {}
                    None => bumps.push(bump),
                }
                let j = dt * x.f;
                pushed[x.link] += j;
                books.guests += j;
                sum[0] -= j;
                sum[1] -= (from - g.at).cross(j);
            });
            g.take(sum);
        }
        self.bumps = bumps;
        let mut press = [[DVec3::ZERO; WAYS]; MOST];
        let mut hooks = [[DVec3::ZERO; WAYS]; MOST];
        let mut aside = |link: usize, way: usize, by: DVec3| {
            let old: &mut DVec3 = &mut press[link][way];
            if by.length_squared() > old.length_squared() {
                *old = by;
            }
        };
        for i in 0..self.combs.len() {
            let c = self.combs[i];
            let (x, deep) = self.combed(p, &c);
            let g = &mut guests[c.guest];
            let j = dt * x.f;
            pushed[c.link] += j;
            books.guests += j;
            let from = p.foot[c.link] + c.arm;
            g.take([-j, -(from - g.at).cross(j)]);
            let (bed, turn) = (self.spot(From::Limbs(c.link, 0)), p.turn[c.link]);
            let link = &mut self.links[c.link];
            if let (Contact::Frond(_), Some(crown)) = (c.contact, &mut self.fronds) {
                let relative = c.speed - p.point(c.link, c.arm).1;
                let at = p.foot[c.link] - turn * (link.from * DVec3::Y);
                let place = (at, turn, &around.beds[bed]);
                crown.press(&c, deep, x.f, relative, dt, place);
            }
            if let Contact::Limbs([rung, way]) = c.contact {
                link.limbs.bend(rung, way, c.lever, deep, c.across);
                aside(c.link, way, deep * c.out);
            }
        }
        for c in cables.iter_mut() {
            c.pull = 0.;
            let long = c.long - c.winds * dt;
            if let Some((x, pull, end)) = self.pulls(p, c, guests) {
                c.pull = pull;
                pushed[x.link] += dt * x.f;
                books.cable += dt * x.f;
                if let Some(g) = c.guest {
                    let g = &mut guests[g];
                    let j = -dt * x.f;
                    g.take([j, (end - g.at).cross(j)]);
                }
            }
            if c.pull < c.most {
                c.long = long.max(0.);
            }
        }
        for i in 1..self.links.len() {
            if self.sawn_at(i).is_some() {
                let reaction = self.dragged(p, i, &pushed);
                self.load_cut(i, p.turn[i - 1] * DVec3::Y, reaction);
            } else if let Some(mut tear) = self.links[i].tear
                && self.dragged(p, i, &pushed).length() > self.fibres(i, &tear)
            {
                tear.most = tear.parts;
                self.links[i].tear = Some(tear);
            }
        }
        if let Some(([f, m], ..)) = self.rooted(p)
            && let Some(plate) = &mut self.plate
            && let Some(roots) = &mut plate.roots
        {
            let (moved, turn) = (p.foot[0] - plate.home, DMat3::from_quat(p.turn[0]));
            books.roots += dt * f;
            books.roots_moment += dt * (m + moved.cross(f));
            roots.keep(moved, &turn);
            let left = roots.strayed(moved, &turn) > LEAVES * plate.radius;
            if left || p.turn[0].mul_vec3(DVec3::Y).y < TIPS.cos() {
                plate.grew = std::mem::take(&mut roots.strands);
                plate.roots = None;
                for k in 0..RIM {
                    // It lies as deep as it is, and nothing throws it out.
                    let bed = &around.beds[2 * self.links.len() + 1 + k];
                    let high = p.foot[0] + p.turn[0] * plate.corner(k) - bed.at;
                    plate.rim[k].sunk = (EDGE - high.dot(bed.normal)).max(0.);
                }
                let soil = plate.soil;
                self.weigh(soil);
            }
        }
        // What the ground remembers, contact by contact.
        for (from, at, j, v) in given {
            let spot = self.spot(from);
            let bed = &around.beds[spot];
            let push = j.dot(bed.normal) / dt;
            let along = match from {
                From::Stem(i, _) | From::Limbs(i, _) => p.turn[i] * DVec3::Y,
                From::Top => p.turn[self.links.len() - 1] * DVec3::Y,
                _ => DVec3::ZERO,
            };
            let touch = if let From::Limbs(i, k) = from {
                let l = &mut self.links[i];
                let way = p.turn[i] * Limbs::ways().nth(k).expect("a way");
                let (mid, _) = p.point(i, 0.5 * p.reach[i]);
                let high = (mid - bed.at).dot(bed.normal);
                let deep = -(high + l.limbs.reach[k] * way.dot(bed.normal));
                let across = way.cross(bed.normal).length();
                let hard = l.limbs.holds(k, deep, across)[1];
                if hard > 0. {
                    let far = (l.hooks[k] + dt * v).reject_from_normalized(bed.normal);
                    hooks[i][k] = far.clamp_length_max(HOOKS * push / hard);
                }
                l.limbs.keep(k, deep, across);
                aside(i, k, deep.max(0.) * bed.normal);
                l.brush.size = [l.long, l.limbs.widest];
                &mut l.brush
            } else {
                let touch = self.touch_mut(spot).expect("what gave it is there");
                touch.grip = -(j / dt - push * bed.normal);
                touch
            };
            touch.gave += j;
            touch.long += dt;
            (touch.at, touch.speed, touch.along) = (at, v, along);
        }
        for ((l, press), hooks) in self.links.iter_mut().zip(press).zip(hooks) {
            l.hooks = hooks;
            for (way, (is, to)) in l.press.iter_mut().zip(press).enumerate() {
                let back = *is * (-dt / SPRINGS).exp();
                let rests = back.length().max(l.limbs.stays(way).min(is.length()));
                let back = rests * is.normalize_or_zero();
                *is = if to.length() > rests { to } else { back };
            }
        }
        self.sink(p, around);
        self.books = books;
    }
    /// Force that the stem below a joint has on all above it, N, from how its speed changed.
    fn dragged(&self, p: &Pose, joint: usize, pushed: &[DVec3; MOST]) -> DVec3 {
        let all = self.links.iter().enumerate().skip(joint).map(|(k, l)| {
            let now = p.point(k, p.turn[k] * dvec3(0., l.centre, 0.)).1;
            let was = self.speed_before(k, l.centre * l.axis());
            l.mass * (now - was + p.dt * self.gravity * DVec3::Y) - pushed[k]
        });
        all.sum::<DVec3>() / p.dt
    }
    /// The most that the fibres of a break bear, N.
    fn fibres(&self, joint: usize, tear: &Tear) -> f64 {
        let area = 0.25 * PI * self.tree.diameter(self.links[joint].from).powi(2);
        let shear = SHEARS * self.tree.kind.rupture * self.tree.sound();
        self.tough * shear * area * tear.holds()
    }
    /// A reaction across can split the wood before the hinge yields, or tear what still holds.
    pub(crate) fn load_cut(&mut self, joint: usize, normal: DVec3, reaction: DVec3) {
        let damage = self.links[joint].damage();
        let cut = self.sawn.as_mut().expect("only at the cut");
        if damage >= 1. {
            return;
        }
        let area = cut.area(damage);
        let capacity = self.tough * self.tree.kind.rupture * self.tree.sound() * area;
        let across = reaction.reject_from_normalized(normal).length() * ROUND;
        let held = capacity * (1. - damage);
        let crushed = reaction.dot(normal).abs() > CRUSHES * held;
        if across > SPLITS * held || crushed {
            // A split must also overload the sound wood above.
            cut.split |= across > SPLITS * capacity;
            let energy = 0.5 * reaction.length() * self.tree.diameter(cut.height) * 0.01;
            let new = Tear::new(cut.parts, cut.axis, energy);
            let torn = self.links[joint].tear.get_or_insert(new);
            torn.most = torn.parts;
        }
    }
    fn sink(&mut self, p: &Pose, around: &Around) {
        for (i, k) in (0..=self.links.len()).flat_map(|i| (0..RIM).map(move |k| (i, k))) {
            let Some(round) = self.round(p, i, k) else {
                continue;
            };
            let (spot, size) = (self.spot(round.from), round.size);
            let bed = &around.beds[spot];
            let (at, _) = p.point(round.link, round.arm);
            let deep = round.radius - (at - bed.at).dot(bed.normal);
            let touch = self.touch_mut(spot).expect("it is round there");
            touch.size = size;
            if deep > 0. {
                touch.sunk = touch.sunk.max(deep - bed.bears(deep) / SOIL).min(deep);
                touch.grip /= SOIL * (size[0] * size[1]);
            } else {
                (touch.sunk, touch.grip) = (0., DVec3::ZERO);
            }
        }
    }
}
impl Plate {
    /// Points on its edge and its lowest one, from the foot.
    fn corner(&self, k: usize) -> DVec3 {
        if k + 1 == RIM {
            return dvec3(0., -self.depth, 0.);
        }
        let (s, c) = (2. * PI * k as f64 / (RIM - 1) as f64).sin_cos();
        self.radius * dvec3(c, -0.1 * self.depth / self.radius, s)
    }
}
/// Who gives a force.
#[derive(Clone, Copy, Debug, PartialEq)]
enum From {
    Stem(usize, usize),
    Top,
    Rim(usize),
    Limbs(usize, usize),
    Wind,
    Water,
}

/// A push of what goes in at a speed or lets go, and how it falls with that.
fn creaking(push: f64, into: f64) -> (f64, f64) {
    let slow = into.abs() + SLOW;
    let more = push * CREAKS * SLOW / (slow * slow);
    (push * (1. + CREAKS * into / slow), more)
}

/// Friction: a stiff grip that holds up to a share of the push, then slides.
fn rub(
    dt: f64,
    normal: DVec3,
    push: f64,
    grip: f64,
    stiff: f64,
    stretched: DVec3,
    v: DVec3,
) -> (DVec3, DMat3) {
    let flat = DMat3::IDENTITY - outer(normal);
    let want = stiff * (flat * (stretched + dt * v));
    let (size, most) = (want.length(), grip * push);
    if size <= most {
        (-want, stiff * dt * flat)
    } else {
        let share = most / size;
        (-share * want, share * stiff * dt * flat)
    }
}
/// Damping over stiffness that a spring still needs, as an implicit step damps like a lag of `dt`.
/// Up to half a step too much does not make stiff ones ring.
fn lag(own: f64, dt: f64) -> f64 {
    (own - dt).max(-0.5 * dt)
}
/// The turn that takes one link to the next, as a vector.
fn between(low: DQuat, high: DQuat) -> DVec3 {
    let q = high * low.conjugate();
    let q = if q.w < 0. { -q } else { q };
    q.to_scaled_axis()
}
/// Inertia of a mass at the end of an arm.
fn about(mass: f64, arm: DVec3) -> DMat3 {
    mass * (arm.length_squared() * DMat3::IDENTITY - outer(arm))
}
